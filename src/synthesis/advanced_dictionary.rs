use serde::Deserialize;
use std::{
    collections::{BTreeMap, VecDeque},
    fs::File,
    io::Read,
    path::Path,
    sync::{Arc, LazyLock, Mutex, Weak},
};

mod compatibility;
pub use compatibility::Compatibility;
pub(crate) mod contour;
mod joint;
mod lattice;
pub(crate) mod prosody;
mod reading;
pub(crate) mod registry;
mod schema;
pub(crate) use lattice::Sound;
pub use reading::{ReadingGuidance, ReadingPreview};
pub use registry::ResourceModel;
use schema::Header;
pub(crate) use schema::Syllable;
use schema::Profile;

#[derive(Clone, Debug)]
pub struct ModelInfo {
    pub id: String,
    pub variety: String,
    pub compatibility: Compatibility,
    pub words: usize,
}

pub struct DictionaryModel {
    file: ModelFile,
    info: ModelInfo,
    productive_g2p: Option<schema::ProductiveG2p>,
    joint: Option<joint::Frontend>,
    graph: schema::Graph,
    target_phones: BTreeMap<String, usize>,
    symbols: BTreeMap<String, usize>,
    entries: Vec<schema::Entry>,
    index: BTreeMap<String, Vec<usize>>,
    profiles: Vec<Profile>,
    singing_references: contour::References,
    w1: Vec<f32>,
    b1: Vec<f32>,
    w2: Vec<f32>,
    b2: f32,
    duration_ms: [f32; 2],
    f0_cents: [f32; 2],
}

#[derive(Clone, PartialEq, Eq)]
struct ModelFile {
    path: std::path::PathBuf,
    size: u64,
    modified: Option<std::time::SystemTime>,
}

impl ModelFile {
    fn new(path: &Path, meta: std::fs::Metadata) -> Self {
        Self {
            path: path.to_owned(),
            size: meta.len(),
            modified: meta.modified().ok(),
        }
    }
}

type Loaded = Result<Arc<DictionaryModel>, String>;
struct Slot {
    file: ModelFile,
    value: Mutex<Result<Weak<DictionaryModel>, String>>,
}
#[derive(Default)]
struct ModelCache {
    catalog: Option<Arc<registry::Catalog>>,
    slots: BTreeMap<String, Arc<Slot>>,
    recent: VecDeque<Arc<DictionaryModel>>,
}

impl ModelCache {
    fn retain(&mut self, model: &Arc<DictionaryModel>) -> Option<Arc<DictionaryModel>> {
        const CAPACITY: usize = 3;
        if self.recent.front().is_some_and(|current| Arc::ptr_eq(current, model)) {
            return None;
        }
        let retired = if let Some(index) = self.recent.iter().position(|m| m.info.id == model.info.id) {
            self.recent.remove(index)
        } else if self.recent.len() == CAPACITY {
            self.recent.pop_back()
        } else {
            None
        };
        self.recent.push_front(model.clone());
        retired
    }
}

static MODELS: LazyLock<Mutex<ModelCache>> = LazyLock::new(|| Mutex::new(ModelCache::default()));

pub(crate) fn current_catalog() -> Result<Arc<registry::Catalog>, String> {
    if let Some(catalog) = &MODELS.lock().map_err(|_| "Dictionary library unavailable")?.catalog {
        return Ok(catalog.clone());
    }
    let snapshot = Arc::new(registry::scan(&registry::sources()?));
    Ok(MODELS.lock().map_err(|_| "Dictionary library unavailable")?.catalog.get_or_insert(snapshot).clone())
}

pub(crate) fn publish_catalog(catalog: Arc<registry::Catalog>) {
    let mut cache = MODELS.lock().unwrap_or_else(|e|e.into_inner());
    cache.catalog = Some(catalog);
    cache.slots.clear();
    let retired = std::mem::take(&mut cache.recent);
    drop(cache);
    if !retired.is_empty() {
        let _ = std::thread::Builder::new().name("dictionary-release".into()).spawn(move || drop(retired));
    }
}

pub fn registered(id: &str) -> Loaded {
    let (slot, canonical_id) = loop {
        let catalog = current_catalog()?;
        let resource = catalog.get(id).ok_or_else(|| format!("Missing advanced dictionary: {id}"))?;
        let path = &resource.path;
        let id = resource.id.as_str();
        let file = ModelFile::new(path, std::fs::metadata(path).map_err(|e| e.to_string())?);
        let mut cache = MODELS
            .lock()
            .map_err(|_| "Dictionary library unavailable")?;
        if cache.catalog.as_ref().is_none_or(|c| !Arc::ptr_eq(c, &catalog)) { continue; }
        let slot = match cache.slots.get(id) {
            Some(s) if s.file == file => {
                s.clone()
            }
            _ => {
                let slot = Arc::new(Slot {
                    file,
                    value: Mutex::new(Ok(Weak::new())),
                });
                cache.slots.insert(id.to_owned(), slot.clone());
                slot
            }
        };
        break (slot, resource.id.clone());
    };
    let id = canonical_id.as_str();
    let model = {
        let mut value = slot.value.lock().map_err(|_| "Dictionary library unavailable")?;
        if let Some(model) = value.as_ref().map_err(Clone::clone)?.upgrade() {
            model
        } else {
            let result = DictionaryModel::load(&slot.file.path).and_then(|model| {
                if model.info.id != id { return Err(format!("Dictionary model ID differs: {id}")); }
                if model.file != slot.file { return Err("Dictionary file changed while loading".into()); }
                Ok(Arc::new(model))
            });
            *value = result.as_ref().map(Arc::downgrade).map_err(Clone::clone);
            result?
        }
    };
    let retired = {
        let mut cache = MODELS.lock().map_err(|_| "Dictionary library unavailable")?;
        if cache.slots.get(id).is_some_and(|current| Arc::ptr_eq(current, &slot)) {
            cache.retain(&model)
        } else { None }
    };
    drop(retired);
    Ok(model)
}

impl DictionaryModel {
    pub fn info(&self) -> &ModelInfo {
        &self.info
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        const MAX: usize = 128 * 1024 * 1024;
        let file = File::open(path).map_err(|e| e.to_string())?;
        let stamp = ModelFile::new(path, file.metadata().map_err(|e| e.to_string())?);
        if stamp.size > MAX as u64 {
            return Err("Dictionary model too large".into());
        }
        let mut bytes = Vec::new();
        file.take(MAX as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        let (mut header, mut weights) =
            librnni::open::<Header>(&bytes, 0x41445031, MAX).map_err(|e| e.to_string())?;
        header.validate()?;
        let mut tensors = BTreeMap::new();
        let mut descriptors: Vec<_> = header.tensors.iter().collect();
        descriptors.sort_by_key(|(_, spec)| spec.offset);
        let mut offset = 0;
        for (name, spec) in descriptors {
            if spec.offset != offset {
                return Err("Invalid dictionary tensor offset".into());
            }
            let data = weights
                .tensor(&spec.shape, librnni::DType::F32)
                .map_err(|e| e.to_string())?;
            let values = data
                .chunks_exact(4)
                .map(|v| f32::from_le_bytes(v.try_into().unwrap()))
                .collect::<Vec<_>>();
            if values.iter().any(|v| !v.is_finite()) {
                return Err("Invalid dictionary model weights".into());
            }
            offset += data.len();
            tensors.insert(name.as_str(), values);
        }
        if offset != header.lexicon.offset {
            return Err("Invalid dictionary lexicon offset".into());
        }
        let compressed = weights
            .take(header.lexicon.bytes)
            .map_err(|e| e.to_string())?;
        weights.finish().map_err(|e| e.to_string())?;
        let entries = read_lexicon(compressed, header.lexicon.decoded_bytes)?;
        let mut index = BTreeMap::<String, Vec<usize>>::new();
        let spellings: std::collections::BTreeSet<_> = entries.iter().map(|e| e.text.as_str()).collect();
        let mut reading_ids = BTreeMap::<&str, usize>::new();
        for (i, e) in entries.iter().enumerate() {
            let canonical = *reading_ids.entry(e.reading_id.as_str()).or_insert(i);
            if entries[canonical].syllables != e.syllables || entries[canonical].accent != e.accent
            {
                return Err(format!(
                    "Conflicting dictionary reading ID: {}",
                    e.reading_id
                ));
            }
            let written = index.entry(e.text.clone()).or_default();
            if !written.iter().any(|&row| entries[row].reading_id == e.reading_id) {
                written.push(i);
            }
            for key in [
                e.romanization.as_ref().filter(|r| !r.is_empty()),
                Some(&e.reading_id),
            ]
            .into_iter()
            .flatten()
            .filter(|key| !spellings.contains(key.as_str()))
            {
                let indices = index.entry(key.clone()).or_default();
                if !indices.contains(&canonical) {
                    indices.push(canonical);
                }
            }
        }
        let info = ModelInfo {
            id: header.id,
            variety: header.variety,
            compatibility: header.compatibility,
            words: spellings.len(),
        };
        let w1 = tensors.remove("rank_w1").unwrap();
        let b1 = tensors.remove("rank_b1").unwrap();
        let w2 = tensors.remove("rank_w2").unwrap();
        let b2 = tensors["rank_b2"][0];
        let symbols = header
            .graph
            .ipa_symbols
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        let joint = joint::Frontend::compile(header.productive_g2p.as_mut(), &symbols)?;
        let mut target_phones = BTreeMap::<String, usize>::new();
        if header.productive_g2p.as_ref().is_some_and(|g| g.id == "rynthv.spanish/1" && g.language == "es") {
            let language = crate::model::Language::Spanish.id();
            for (i, h) in header.graph.hints.iter().enumerate() {
                if h.lang != language || h.phoneset != language {
                    continue;
                }
                if h.ipa.is_empty() || h.ipa.iter().any(String::is_empty) {
                    return Err(format!("Missing dictionary target transcription: {}", h.symbol));
                }
                if let Some(old) = target_phones.insert(h.symbol.clone(), i)
                    && header.graph.hints[old].ipa != h.ipa
                {
                    return Err(format!("Conflicting dictionary target transcription: {}", h.symbol));
                }
            }
        }
        Ok(Self {
            target_phones,
            joint,
            productive_g2p: header.productive_g2p,
            file: stamp,
            info,
            symbols,
            graph: header.graph,
            entries,
            index,
            profiles: header.profiles,
            singing_references: header.singing_references,
            w1,
            b1,
            w2,
            b2,
            duration_ms: [tensors["dur_ms"][0], tensors["dur_ms"][1]],
            f0_cents: [tensors["f0_shape_cents"][0], tensors["f0_shape_cents"][1]],
        })
    }

    fn reading_indices(&self, text: &str) -> &[usize] {
        if let Some(rows) = self.index.get(text) { return rows; }
        if self.joint.is_some() && text.len() <= 256 && text.chars().any(char::is_uppercase) {
            let lower = text.to_lowercase();
            if let Some(rows) = self.index.get(&lower)
                && rows.first().is_some_and(|&i| self.entries[i].text == lower) {
                return rows;
            }
        }
        &[]
    }

    fn reading_entry(&self, text: &str, selected: Option<&str>) -> Result<Option<&schema::Entry>, String> {
        let rows = self.reading_indices(text);
        if let Some(id) = selected {
            return rows.iter().map(|&i| &self.entries[i]).find(|entry| entry.reading_id == id)
                .map(Some).ok_or_else(|| "The saved pronunciation is unavailable. Choose another pronunciation.".to_owned());
        }
        Ok(rows.first().map(|&i| &self.entries[i]))
    }

    pub(crate) fn target_language(&self) -> Option<crate::model::Language> {
        compatibility::donor_language(self.info.variety.split(['-', '_']).next()?)
    }

    pub fn validate_reading(&self, word: &str, id: &str) -> Result<(), String> {
        self.reading_entry(word, Some(id)).map(|_| ())
    }

    pub(crate) fn reading_for(
        &self,
        text: &str,
        selected: Option<&str>,
    ) -> Result<Option<std::borrow::Cow<'_, [Syllable]>>, String> {
        match self.reading_entry(text, selected)? {
            Some(entry) => Ok(Some(std::borrow::Cow::Borrowed(&entry.syllables))),
            None if let Some(rule) = &self.productive_g2p
                && rule.id == "rynthv.spanish/1"
                && rule.language == "es" && crate::synthesis::score::spanish_spelling(text) =>
            {
                let syllables = crate::synthesis::score::dictionary_syllables(text, rule.european, |symbol| {
                    self.target_phones.get(symbol).map(|&i| self.graph.hints[i].ipa.as_slice())
                })?;
                Ok(Some(std::borrow::Cow::Owned(
                    syllables
                        .into_iter()
                        .map(|(ipa, nucleus)| schema::Syllable {
                            generated: true,
                            ipa,
                            nucleus,
                            tone: None,
                            tone_kind: None,
                            contour: None,
                            dur_target_ms: None,
                            f0_target_projection_cents: None,
                        })
                        .collect(),
                )))
            }
            None => Ok(self.joint_reading(text).map(std::borrow::Cow::Owned)),
        }
    }

    pub(crate) fn hints(&self) -> impl Iterator<Item = (&str, &str, &str, &[String])> {
        self.graph.hints.iter().map(|h| {
            (
                h.lang.as_str(),
                h.phoneset.as_str(),
                h.symbol.as_str(),
                h.ipa.as_slice(),
            )
        })
    }

    fn score(&self, x: [f32; 6], max: f32, mean: f32) -> Result<f32, String> {
        let x = [x[0], x[1], x[2], x[3], x[4], x[5], max, mean];
        let mut score = self.b2;
        for (i, row) in self.w1.chunks_exact(8).enumerate() {
            let h = row
                .iter()
                .zip(x)
                .fold(self.b1[i], |sum, (&w, v)| sum + w * v)
                .tanh();
            score += self.w2[i] * h;
        }
        if !score.is_finite() {
            return Err("Invalid pronunciation model score".into());
        }
        Ok(score)
    }

    pub(crate) fn targets(&self, voice: Option<&str>, s: &schema::Syllable,allow_suggested_singing:bool) -> prosody::Targets {
        if !allow_suggested_singing {
            return prosody::Targets::default();
        }
        let profile = self
            .profiles
            .iter()
            .filter(|p| !s.generated && p.mode == "singing" && p.variety == self.info.variety)
            .find(|p| Some(p.id.as_str()) == voice);
        let mut contour = s.contour.as_ref().and_then(|c| {
            c.adjustment(profile.map(|p| (p.duration_gain, p.f0_gain, p.speech_contour_calibrated)),allow_suggested_singing)
        });
        if profile.is_none() {
            contour = self.singing_references.for_syllable(s, contour);
        }
        let class = match s.ipa.first().map(String::as_str) {
            Some("p") => Some(0),
            Some("p\u{02b0}") => Some(1),
            _ => None,
        };
        let dur = s.dur_target_ms.or(class.map(|i| self.duration_ms[i]));
        let f0 = s
            .f0_target_projection_cents
            .or(class.map(|i| self.f0_cents[i]));
        let profile = profile.filter(|_| s.contour.is_none());
        prosody::Targets {
            contour,
            duration_ms: dur.unwrap_or_default(),
            f0_cents: f0.unwrap_or_default(),
            duration_gain: profile
                .filter(|_| dur.is_some())
                .map_or(0., |p| p.duration_gain),
            f0_gain: profile.filter(|_| f0.is_some()).map_or(0., |p| p.f0_gain),
        }
    }
}

fn read_lexicon(compressed: &[u8], expected: usize) -> Result<Vec<schema::Entry>, String> {
    use std::io::{BufRead, BufReader};
    let mut decoder = flate2::bufread::GzDecoder::new(compressed);
    let mut reader = BufReader::new((&mut decoder).take(expected as u64 + 1));
    let mut entries = Vec::new();
    let mut line = Vec::new();
    let mut total = 0;
    loop {
        line.clear();
        let size = (&mut reader)
            .take(2 * 1024 * 1024 + 1)
            .read_until(b'\n', &mut line)
            .map_err(|e| e.to_string())?;
        if size == 0 {
            break;
        }
        total += size;
        if entries.len() >= 500_000 || size > 2 * 1024 * 1024 || total > expected {
            return Err("Invalid dictionary lexicon extent".into());
        }
        let entry: schema::Entry = serde_json::from_slice(&line).map_err(|e| e.to_string())?;
        entry.validate()?;
        entries.push(entry);
    }
    if total != expected || !decoder.into_inner().is_empty() || entries.is_empty() {
        return Err("Incomplete dictionary lexicon".into());
    }
    Ok(entries)
}
