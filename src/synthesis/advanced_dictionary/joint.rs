use super::{DictionaryModel, schema::{ProductiveG2p, Syllable}};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;
use unicode_script::{Script, UnicodeScript};

pub(super) enum Frontend {
    Single(Reader),
    Scripts(BTreeMap<String, Reader>),
}

impl Frontend {
    pub(super) fn compile(provider: Option<&mut ProductiveG2p>, symbols: &BTreeMap<String, usize>)
        -> Result<Option<Self>, String>
    {
        let Some(g) = provider else { return Ok(None) };
        match g.id.as_str() {
            "rynthv.joint/1" => {
                let model = g.joint.take().ok_or("Missing joint pronunciation model")?;
                Ok(Some(Self::Single(model.compile(symbols)?)))
            }
            "rynthv.script-joint/1" => {
                let readers = std::mem::take(&mut g.scripts).into_iter()
                    .map(|(script, provider)| Ok((script, provider.joint.compile(symbols)?)))
                    .collect::<Result<_, String>>()?;
                Ok(Some(Self::Scripts(readers)))
            }
            _ => Ok(None),
        }
    }

    fn runs<'a>(&'a self, text: &'a str) -> Option<Vec<(&'a Reader, &'a str)>> {
        let readers = match self {
            Self::Single(reader) => return Some(text.split_whitespace().map(|s| (reader, s)).collect()),
            Self::Scripts(readers) => readers,
        };
        let mut runs = Vec::new();
        let mut start = 0;
        let mut current: Option<Script> = None;
        for (i, ch) in text.char_indices() {
            let script = match ch.script() {
                Script::Inherited if current.is_some() => continue,
                Script::Common if !ch.is_alphanumeric() => None,
                _ if ch.is_whitespace() || matches!(ch, '।' | '॥') => None,
                s if ch.is_numeric() || !readers.contains_key(s.short_name()) => return None,
                s => Some(s),
            };
            if script != current {
                if let Some(previous) = current {
                    runs.push((readers.get(previous.short_name())?, &text[start..i]));
                }
                start = i;
                current = script;
            }
        }
        if let Some(script) = current {
            runs.push((readers.get(script.short_name())?, &text[start..]));
        }
        Some(runs)
    }
}

#[derive(Deserialize)]
pub(super) struct JointModel {
    #[serde(default)]
    compose: bool,
    #[serde(default)]
    nodes: Vec<(String, Vec<String>, u32)>,
    #[serde(default)]
    arcs: Vec<(usize, usize, u32)>,
    #[serde(default)]
    vowels: BTreeSet<String>,
    #[serde(default)]
    nuclei: Option<Vec<usize>>,
}

struct Node {
    phones: Vec<String>,
    nucleus: Option<usize>,
    prior: f64,
    next: BTreeMap<usize, u32>,
    total: f64,
}

pub(super) struct Reader {
    compose: bool,
    keys: BTreeMap<String, Vec<usize>>,
    nodes: Vec<Node>,
    vowels: BTreeSet<String>,
}

impl JointModel {
    pub(super) fn compile(self, symbols: &BTreeMap<String, usize>) -> Result<Reader, String> {
        let invalid = || "Invalid joint pronunciation model".to_owned();
        if self.nodes.len() > 4096
            || self.arcs.len() > 32768
            || self.nodes.is_empty() && !self.compose
            || self
                .nuclei
                .as_ref()
                .is_some_and(|v| v.len() != self.nodes.len())
            || !self.nodes.is_empty() && self.nuclei.is_none() && self.vowels.is_empty()
            || self.vowels.iter().any(|p| !symbols.contains_key(p))
        {
            return Err(invalid());
        }
        let mut keys = BTreeMap::<String, Vec<usize>>::new();
        // Node zero is the boundary on both sides of a word.
        let mut nodes = vec![Node {
            phones: vec![],
            nucleus: None,
            prior: 1.,
            next: BTreeMap::new(),
            total: 0.,
        }];
        let total = 1.
            + self
                .nodes
                .iter()
                .map(|(_, _, n)| f64::from(*n))
                .sum::<f64>();
        for (i, (key, phones, n)) in self.nodes.into_iter().enumerate() {
            let nucleus = self.nuclei.as_ref().map(|v| v[i]);
            if n == 0
                || nucleus.is_some_and(|j| j >= phones.len())
                || !(1..=2).contains(&key.chars().count())
                || key.contains(char::is_whitespace)
                || phones.is_empty()
                || phones.len() > if nucleus.is_some() { 8 } else { 2 }
                || phones.iter().any(|p| !symbols.contains_key(p))
            {
                return Err(invalid());
            }
            keys.entry(key).or_default().push(nodes.len());
            nodes.push(Node {
                phones,
                nucleus,
                prior: f64::from(n) / total,
                next: BTreeMap::new(),
                total: 0.,
            });
        }
        for (from, to, n) in self.arcs {
            if n == 0 || to >= nodes.len() || (from == 0 && to == 0) {
                return Err(invalid());
            }
            let node = nodes.get_mut(from).ok_or_else(invalid)?;
            if node.next.insert(to, n).is_some() {
                return Err(invalid());
            }
            node.total += f64::from(n);
        }
        Ok(Reader {
            compose: self.compose,
            keys,
            nodes,
            vowels: self.vowels,
        })
    }
}

impl Reader {
    fn score(&self, from: usize, to: usize) -> f64 {
        let row = &self.nodes[from];
        let count = row.next.get(&to).copied().unwrap_or_default();
        ((f64::from(count) + self.nodes[to].prior) / (row.total + 1.)).ln()
    }

    fn predict(&self, text: &str) -> Option<Vec<Syllable>> {
        let offsets: Vec<_> = text
            .char_indices()
            .map(|(n, _)| n)
            .chain([text.len()])
            .collect();
        let end = offsets.len() - 1;
        let mut paths = vec![Vec::new(); end + 1];
        paths[0].push((0., 0, 0, 0));
        for i in 0..end {
            if paths[i].is_empty() {
                continue;
            }
            paths[i].sort_by(|a, b| f64::total_cmp(&b.0, &a.0));
            paths[i].truncate(16);
            for j in i + 1..=(i + 2).min(end) {
                let Some(ids) = self.keys.get(&text[offsets[i]..offsets[j]]) else {
                    continue;
                };
                for &id in ids {
                    let (value, prev) = paths[i]
                        .iter()
                        .enumerate()
                        .map(|(k, &(score, last, _, _))| (score + self.score(last, id), k))
                        .max_by(|a, b| a.0.total_cmp(&b.0))?;
                    paths[j].push((value, id, i, prev));
                }
            }
        }
        let mut slot = paths[end]
            .iter()
            .enumerate()
            .map(|(k, &(score, last, _, _))| (score + self.score(last, 0), k))
            .max_by(|a, b| a.0.total_cmp(&b.0))?
            .1;
        let mut pos = end;
        let mut chunks = Vec::new();
        while pos > 0 {
            let (_, id, prev, k) = paths[pos][slot];
            chunks.push(&self.nodes[id]);
            pos = prev;
            slot = k;
        }
        if chunks.first()?.nucleus.is_some() {
            return chunks
                .into_iter()
                .rev()
                .map(|node| {
                    Some(Syllable {
                        generated: true,
                        ipa: node.phones.clone(),
                        nucleus: node.nucleus?,
                        tone: None,
                        tone_kind: None,
                        contour: None,
                        dur_target_ms: None,
                        f0_target_projection_cents: None,
                    })
                })
                .collect();
        }
        let phones: Vec<_> = chunks
            .into_iter()
            .rev()
            .flat_map(|n| &n.phones)
            .cloned()
            .collect();
        let nuclei: Vec<_> = phones
            .iter()
            .enumerate()
            .filter_map(|(i, p)| self.vowels.contains(p).then_some(i))
            .collect();
        if nuclei.is_empty() {
            return None;
        }
        let mut start = 0;
        Some(
            nuclei
                .iter()
                .enumerate()
                .map(|(i, &center)| {
                    let stop = nuclei
                        .get(i + 1)
                        .map_or(phones.len(), |&next| (center + 1).max(next - 1));
                    let unit = Syllable {
                        generated: true,
                        ipa: phones[start..stop].to_vec(),
                        nucleus: center - start,
                        tone: None,
                        tone_kind: None,
                        contour: None,
                        dur_target_ms: None,
                        f0_target_projection_cents: None,
                    };
                    start = stop;
                    unit
                })
                .collect(),
        )
    }
}

impl DictionaryModel {
    // Prefer complete lexical coverage with as few boundaries as possible. Never
    // apply word-level accent or contour measurements to a newly composed word.
    fn compose(&self, text: &str) -> Option<Vec<Syllable>> {
        let offsets: Vec<_> = text
            .char_indices()
            .map(|(n, _)| n)
            .chain([text.len()])
            .collect();
        let end = offsets.len() - 1;
        let mut steps = vec![None; end + 1];
        steps[end] = Some((0, 0, 0));
        for i in (0..end).rev() {
            for j in (i + 1..=(i + 16).min(end)).rev() {
                let Some((count, _, _)) = steps[j] else {
                    continue;
                };
                if steps[i].is_some_and(|(best, _, _)| best <= count + 1) {
                    continue;
                }
                let part = &text[offsets[i]..offsets[j]];
                if let Some(&idx) = self.index.get(part).and_then(|ids| ids.first())
                    && self.entries[idx].text == part
                {
                    steps[i] = Some((count + 1, idx, j));
                }
            }
        }
        let mut out = Vec::new();
        let mut i = 0;
        while i < end {
            let (_, idx, j) = steps[i]?;
            if self.entries[idx].syllables.len() > 128 - out.len() {
                return None;
            }
            out.extend(self.entries[idx].syllables.iter().cloned().map(|mut unit| {
                unit.generated = true;
                unit.contour = None;
                unit
            }));
            i = j;
        }
        Some(out)
    }

    pub(super) fn joint_reading(&self, text: &str) -> Option<Vec<Syllable>> {
        let frontend = self.joint.as_ref()?;
        if text.is_empty() || text.chars().take(65).count() > 64 {
            return None;
        }
        let mut result = Vec::new();
        for (reader, run) in frontend.runs(text)? {
            let word: String = run.nfc().collect();
            let lower = word.to_lowercase();
            let units = if let Some(&idx) = self.reading_indices(&word).first() {
                self.entries[idx].syllables.clone()
            } else if reader.compose
                && let Some(units) = self.compose(&lower)
            {
                units
            } else {
                reader.predict(&lower)?
            };
            if result.len() + units.len() > 128 {
                return None;
            }
            result.extend(units);
        }
        (!result.is_empty()).then_some(result)
    }
}
