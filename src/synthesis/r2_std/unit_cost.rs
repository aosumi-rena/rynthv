// SPDX-License-Identifier: MIT
use super::{Error, Result, StdBank, archive::Reader};
use crate::synthesis::voice::standard::language::LanguagePack;
use std::{collections::HashMap, sync::{Arc, Mutex}};

pub(crate) fn embedding_name(selector: &[u8]) -> Vec<u8> {
    let mut name = vec![0x8d, 0xc6, 0x2b, 0x5b, 0x69];
    name.extend_from_slice(selector);
    name
}

const CATEGORIES: &[&str] = &[
    "vowel", "diphthong", "stop", "affricate", "fricative", "aspirate",
    "liquid", "nasal", "semivowel", "coda", "silence",
];
pub(crate) struct UnitCostModel {
    members: Vec<Member>,
    ids: HashMap<String, usize>,
    japanese: bool,
    categories: Vec<u8>,
    cache: Mutex<HashMap<[usize; 5], Arc<[f32]>>>,
    distances: Mutex<HashMap<([usize; 5], [usize; 5], bool), f64>>,
}
struct Tensor {
    rows: usize,
    columns: usize,
    weights: Vec<f32>,
    biases: Vec<f32>,
}
struct Member {
    parts: Vec<Tensor>,
}

impl UnitCostModel {
    pub fn open(bank: &StdBank, pack: &LanguagePack) -> Result<Self> {
        let japanese = pack.language == Some(crate::model::Language::Japanese);
        let base = pack.base_count;
        let mut ids = HashMap::with_capacity(base);
        let mut categories = Vec::with_capacity(base);
        for (index, (symbol, class)) in pack.phones[..base].iter().enumerate() {
            let kind = CATEGORIES.iter().position(|&name| name == class.as_str())
                .ok_or_else(|| Error::Text(format!("Unknown STD phone category: {class}")))?;
            ids.insert(symbol.clone(), index);
            categories.push(kind as u8);
        }
        if bank.configuration.single_text("ude_arch")? != "factorized" {
            return Err(Error::Unsupported("STD UDE architecture"));
        }
        let selectors = bank.configuration.strings("ude_ensemble")?;
        if selectors.len() != 5 {
            return Err(Error::Unsupported("five-member STD UDE ensemble"));
        }
        let mut members = Vec::with_capacity(5);
        for selector in selectors {
            if selector.is_empty() || selector.contains(&0) {
                return Err(Error::Format("UDE selector name"));
            }
            let name = embedding_name(selector);
            let mut reader = Reader::new(bank.archive.named(&name)?);
            let mut parts = Vec::with_capacity(7);
            for (i, (rows, columns)) in [
                (base, 32),
                (base, 16),
                (64, 48),
                (32, 64),
                (64, 48),
                (32, 64),
                (1, 96),
            ]
            .into_iter()
            .enumerate()
            {
                parts.push(Tensor::read(&mut reader, rows, columns, i >= 2)?);
            }
            reader.end()?;
            members.push(Member { parts });
        }
        Ok(Self {
            members,
            ids,
            japanese,
            categories,
            cache: Mutex::new(HashMap::new()),
            distances: Mutex::new(HashMap::new()),
        })
    }
    pub(super) fn phone_count(&self) -> usize {
        self.ids.len()
    }

    pub(super) fn silence(&self) -> usize {
        self.ids["sil"]
    }

    fn index(&self, label: &str) -> Option<usize> {
        self.ids.get(label).or_else(|| {
            if !self.japanese { return None; }
            self.ids.get(label.trim_end_matches(|c: char| c.is_ascii_digit()))
        }).copied()
    }

    pub(super) fn map(&self, context: [&str; 5]) -> Result<[usize; 5]> {
        let mut ids = [0; 5];
        for (i, label) in context.into_iter().enumerate() {
            ids[i] = self.index(label)
                .ok_or_else(|| Error::Text(format!("Phone absent from STD inventory: {label}")))?;
        }
        Ok(ids)
    }
    fn features(&self, context: [&str; 5]) -> Result<Arc<[f32]>> {
        let ids = self.map(context)?;
        let mut cache = self
            .cache
            .lock()
            .map_err(|_| Error::Format("UDE feature cache poisoned"))?;
        if let Some(value) = cache.get(&ids) {
            return Ok(Arc::clone(value));
        }
        let mut features = Vec::with_capacity(480);
        for member in &self.members {
            features.extend(member.parts[0].gather(ids[2])?);
            for side in 0..2 {
                let mut x = Vec::with_capacity(48);
                for j in 0..3 {
                    x.extend(member.parts[1].gather(ids[side * 2 + j])?);
                }
                let mut y = member.parts[2 + side * 2].affine(&x)?;
                for value in &mut y {
                    *value = value.tanh();
                }
                features.extend(member.parts[3 + side * 2].affine(&y)?);
            }
        }
        let features: Arc<[f32]> = features.into();
        if cache.len() < 4096 {
            cache.insert(ids, Arc::clone(&features));
        }
        Ok(features)
    }
    pub fn category_name(&self, phone: &str) -> Option<&'static str> {
        self.index(phone).map(|i| CATEGORIES[usize::from(self.categories[i])])
    }
    pub fn category(&self, phone: &str) -> u8 {
        self.index(phone).map_or(10, |i| self.categories[i])
    }
    pub fn cost(&self, target: [&str; 5], candidate: [&str; 5], silence: bool) -> Result<f64> {
        let equal = target[2] == candidate[2];
        if equal && silence {
            return Ok(0.0);
        }
        let key = (self.map(target)?, self.map(candidate)?, equal);
        if let Some(value) = self.distances.lock()
            .map_err(|_| Error::Format("UDE distance cache poisoned"))?.get(&key) {
            return Ok(*value);
        }
        let target_features = self.features(target)?;
        let source_features = self.features(candidate)?;
        let mut sum = 0.0;
        for (i, member) in self.members.iter().enumerate() {
            let squares: Vec<_> = source_features[i * 96..(i + 1) * 96]
                .iter()
                .zip(&target_features[i * 96..(i + 1) * 96])
                .map(|(a, b)| {
                    let d = a - b;
                    d * d
                })
                .collect();
            let reduced = member.parts[6].affine(&squares)?[0];
            sum += f64::from(if reduced > 0.0 { reduced } else { 0.0 });
        }
        let value = sum / (self.members.len() as f64) + if equal { 0.0 } else { 2.0 };
        let mut distances = self.distances.lock()
            .map_err(|_| Error::Format("UDE distance cache poisoned"))?;
        if distances.len() < 65536 { distances.insert(key, value); }
        Ok(value)
    }
}
impl Tensor {
    fn read(reader: &mut Reader<'_>, rows: usize, columns: usize, affine: bool) -> Result<Self> {
        if reader.f32()? != rows as f32
            || reader.f32()? != columns as f32
            || affine && reader.f32()? != rows as f32
        {
            return Err(Error::Unsupported("UDE tensor dimensions"));
        }
        let weights = (0..rows * columns)
            .map(|_| reader.f32())
            .collect::<Result<Vec<_>>>()?;
        let biases = if affine {
            (0..rows)
                .map(|_| reader.f32())
                .collect::<Result<Vec<_>>>()?
        } else {
            Vec::new()
        };
        if weights.iter().chain(&biases).any(|v| !v.is_finite()) {
            return Err(Error::Format("UDE finite weights"));
        }
        Ok(Self {
            rows,
            columns,
            weights,
            biases,
        })
    }
    fn gather(&self, index: usize) -> Result<Vec<f32>> {
        if index >= self.rows {
            return Err(Error::Format("UDE embedding index"));
        }
        Ok((0..self.columns)
            .map(|j| self.weights[j * self.rows + index])
            .collect())
    }
    fn affine(&self, input: &[f32]) -> Result<Vec<f32>> {
        if input.len() != self.columns || self.biases.len() != self.rows {
            return Err(Error::Format("UDE affine shape"));
        }
        let mut output = vec![0.0; self.rows];
        for (k, &value) in input.iter().enumerate() {
            for (i, target) in output.iter_mut().enumerate() {
                *target += self.weights[k * self.rows + i] * value;
            }
        }
        for (target, bias) in output.iter_mut().zip(&self.biases) {
            *target += bias;
        }
        if output.iter().any(|v| !v.is_finite()) {
            return Err(Error::Format("UDE affine nonfinite output"));
        }
        Ok(output)
    }
}
