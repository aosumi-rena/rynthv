use super::{Compatibility, schema::Header};
use crate::{model::Language, synthesis::voice::VoiceFamily};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Seek},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct ResourceModel {
    pub id: String,
    pub variety: String,
    pub path: PathBuf,
    pub compatibility: Compatibility,
    name: Option<String>,
    aliases: Vec<String>,
    script_languages: Vec<String>,
}

impl ResourceModel {
    pub fn matches_dictionary(&self, dictionary: &crate::model::PronunciationDictionary) -> bool {
        dictionary.target_model().is_some_and(|value| {
            value == self.id || value == self.variety
                || self.aliases.iter().chain(&self.script_languages).any(|v| v == value)
        })
    }

    pub fn label(&self) -> &str {
        let variety = self.variety.as_str();
        let base = variety
            .split_once('-')
            .filter(|(_, region)| {
                region.len() == 2 && region.bytes().all(|c| c.is_ascii_alphabetic())
            })
            .map_or(variety, |(lang, _)| lang);
        let label = self.name.as_deref().unwrap_or(match variety {
            "nan-TW" => "Taiwanese Hokkien",
            "wuu-CN-x-shanghai" => "Shanghainese",
            "cmn-CN-x-chengdu" => "Chengdu Sichuanese",
            "ja-JP-x-osaka" => "Osaka Japanese",
            _ => match base {
                "en" => Language::English.label(),
                "ja" => Language::Japanese.label(),
                "zh" | "cmn" => Language::Mandarin.label(),
                "yue" => Language::Cantonese.label(),
                "de" => Language::German.label(),
                "es" => Language::Spanish.label(),
                "fr" => Language::French.label(),
                "it" => Language::Italian.label(),
                "ko" => Language::Korean.label(),
                "pt" | "pt-BR" => Language::Portuguese.label(),
                _ => match Language::parse(variety) {
                    Some(language) => language.label(),
                    None => variety,
                },
            },
        });
        crate::i18n::t(label)
    }

    pub fn supports(&self, family: VoiceFamily, languages: &[Language]) -> bool {
        !family.is_standard() && self.compatibility.supports(languages)
    }

    pub fn required_languages(&self) -> impl Iterator<Item=Language> + '_ {
        self.compatibility.minimum_languages.iter()
            .map(|language|super::compatibility::donor_language(language).expect("validated language"))
    }

    fn inspect(path: &Path) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct ResourceHeader {
            #[serde(default)]
            display_name: Option<String>,
            #[serde(flatten)]
            header: Header,
        }
        let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        if len > 128 * 1024 * 1024 {
            return Err("Dictionary model too large".into());
        }
        let ResourceHeader {
            display_name,
            header,
        } = librnni::read_header(&mut file, 0x41445031).map_err(|e| e.to_string())?;
        header.validate()?;
        let offset = file.stream_position().map_err(|e| e.to_string())?;
        if offset + header.lexicon.offset as u64 + header.lexicon.bytes as u64 != len {
            return Err("Invalid dictionary lexicon extent".into());
        }
        Ok(Self {
            id: header.id,
            variety: header.variety,
            path: path.into(),
            compatibility: header.compatibility,
            name: display_name.filter(|s| !s.trim().is_empty()),
            aliases: header.id_aliases,
            script_languages: header.productive_g2p.into_iter()
                .flat_map(|g| g.scripts.into_values().map(|provider| provider.language)).collect(),
        })
    }
}

#[derive(Default)]
pub(crate) struct Catalog {
    pub models: BTreeMap<String, ResourceModel>,
    aliases: BTreeMap<String, String>,
    pub errors: Vec<String>,
}

impl Catalog {
    pub fn get(&self, id: &str) -> Option<&ResourceModel> {
        self.models.get(self.aliases.get(id).map_or(id, String::as_str))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Sources {
    sources: Vec<PathBuf>,
}

fn read_sources(file: &Path) -> Result<Vec<PathBuf>, String> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Sources(Sources),
        Files(BTreeMap<String, PathBuf>),
    }
    match fs::read(file) {
        Ok(data) => {
            match serde_json::from_slice(&data).map_err(|e| format!("{}: {e}", file.display()))? {
                Saved::Sources(paths) => Ok(paths.sources),
                Saved::Files(files) => Ok(files
                    .into_values()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect()),
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

pub(crate) fn sources() -> Result<Vec<PathBuf>, String> {
    read_sources(&crate::platform::config_directory()?.join("advanced-dictionaries.json"))
}

pub(crate) fn edit(remove: Option<&Path>, add: Option<&Path>) -> Result<Vec<PathBuf>, String> {
    let root = crate::platform::config_directory()?;
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("advanced-dictionaries.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let file = root.join("advanced-dictionaries.json");
    let mut paths = read_sources(&file)?;
    if let Some(remove) = remove {
        paths.retain(|p| p != remove);
    }
    if let Some(add) = add
        && !paths.iter().any(|p| p == add)
    {
        paths.push(add.to_owned());
    }
    let data = serde_json::to_vec_pretty(&Sources {
        sources: paths.clone(),
    })
    .map_err(|e| e.to_string())?;
    crate::storage::atomic_write(&file, &data)?;
    Ok(paths)
}

pub(crate) fn scan(paths: &[PathBuf]) -> Catalog {
    let mut catalog = Catalog::default();
    let mut pending: Vec<_> = paths.iter().cloned().map(|p| (p, true)).collect();
    let mut seen = BTreeSet::new();
    let mut duplicate = BTreeSet::new();
    while let Some((path, explicit)) = pending.pop() {
        let result = (|| -> Result<(), String> {
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if !explicit && meta.is_symlink() {
                return Ok(());
            }
            let key = fs::canonicalize(&path).map_err(|e| e.to_string())?;
            if !seen.insert(key.clone()) {
                return Ok(());
            }
            if key.is_dir() {
                for entry in fs::read_dir(&path).map_err(|e| e.to_string())? {
                    let entry = entry.map_err(|e| e.to_string())?;
                    let ty = entry.file_type().map_err(|e| e.to_string())?;
                    if ty.is_dir()
                        || (ty.is_file()
                            && entry
                                .path()
                                .extension()
                                .is_some_and(|s| s.eq_ignore_ascii_case("rnni")))
                    {
                        pending.push((entry.path(), false));
                    }
                }
                return Ok(());
            }
            let model = ResourceModel::inspect(&path)?;
            if duplicate.contains(&model.id) {
                return Err(format!("Duplicate dictionary model: {}", model.id));
            }
            if let Some(prior) = catalog.models.remove(&model.id) {
                duplicate.insert(model.id.clone());
                return Err(format!(
                    "Duplicate dictionary model: {} ({})",
                    model.id,
                    prior.path.display()
                ));
            }
            catalog.models.insert(model.id.clone(), model);
            Ok(())
        })();
        if let Err(error) = result {
            catalog.errors.push(format!("{}: {error}", path.display()));
        }
    }
    let mut conflicts = BTreeSet::new();
    for model in catalog.models.values() {
        for alias in &model.aliases {
            if catalog.models.contains_key(alias) || duplicate.contains(alias)
                || catalog.aliases.insert(alias.clone(), model.id.clone()).is_some()
            {
                conflicts.insert(alias.clone());
            }
        }
    }
    for id in conflicts {
        catalog.aliases.remove(&id);
        catalog.errors.push(format!("Duplicate pronunciation model alias: {id}"));
    }
    catalog.errors.sort();
    catalog
}
