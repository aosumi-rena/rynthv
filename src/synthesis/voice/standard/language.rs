use super::{configuration::require, discovery::read_bounded};
use crate::{
    model::Language,
    synthesis::voice::{Result, VoiceError, VoiceFamily},
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

pub(crate) struct LanguagePack {
    pub directory: PathBuf,
    pub language: Option<Language>,
    pub dictionary: Option<PathBuf>,
    pub phones: Vec<(String, String)>,
    pub base_count: usize,
}

impl LanguagePack {
    pub fn load(root: &Path, language: &str, phoneset: &str, family: VoiceFamily) -> Result<Self> {
        for part in [language, phoneset] {
            require(
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_')),
                "Invalid STD language or phone set",
            )?;
        }
        let stem = format!("{language}-{phoneset}");
        let kind = Language::parse(&stem);
        let table = format!("{stem}-phones.txt");
        let legacy = format!("{stem}.txt");
        let r1 = family == VoiceFamily::R1Std;
        let (directory, path) = [
            root.to_owned(),
            root.join("custom-clf-data"),
            root.join("clf-data"),
        ]
        .into_iter()
        .find_map(|dir| {
            let file = dir.join(&table);
            let old = dir.join(&legacy);
            if r1 && old.is_file() && (kind == Some(Language::Japanese) || !file.is_file()) {
                Some((dir, old))
            } else {
                file.is_file().then_some((dir, file))
            }
        })
        .ok_or_else(|| VoiceError::new(format!("Missing STD phone table: {table}")))?;
        let source = String::from_utf8(read_bounded(&path, 1_048_576)?)
            .map_err(|_| VoiceError::new("Invalid STD phone table encoding"))?;
        let mut phones = Vec::new();
        let mut names = HashSet::new();
        for line in source.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.is_empty() || line.starts_with(['#', ';']) {
                continue;
            }
            let mut parts = line.split_whitespace();
            let name = parts.next().unwrap();
            let class = parts
                .next()
                .ok_or_else(|| VoiceError::new("Missing STD phone category"))?;
            require(names.insert(name), "Duplicate STD phone")?;
            require(
                !matches!(name, "sil" | "pau") || class == "silence",
                "Invalid STD silence category",
            )?;
            phones.push((name.to_owned(), class.to_owned()));
        }
        if !names.contains("sil") {
            if !names.contains("pau") {
                phones.push(("pau".into(), "silence".into()));
            }
            phones.push(("sil".into(), "silence".into()));
        }
        let base_count = phones.iter().position(|(name, _)| name == "sil").unwrap() + 1;
        require(
            phones.len() <= 1024
                && phones[..base_count]
                    .iter()
                    .any(|(_, class)| matches!(class.as_str(), "vowel" | "diphthong")),
            "Invalid STD phone inventory",
        )?;

        let mut dict = directory.join(format!("{stem}-dict.txt"));
        if !dict.is_file() {
            match kind {
                Some(Language::English) => dict = directory.join("cmudict-07b.txt"),
                Some(Language::Portuguese) => dict = directory.join("portuguese-brazil-xsampa-dict.txt"),
                _ => {}
            }
        }
        let dictionary = dict.is_file().then_some(dict);
        if let Some(file) = &dictionary {
            require(
                (1..=32 * 1024 * 1024).contains(&file.metadata()?.len()),
                "Invalid STD dictionary size",
            )?;
        }
        Ok(Self {
            directory,
            language: kind,
            dictionary,
            phones,
            base_count,
        })
    }

    pub fn default_vowel(&self) -> &str {
        let preferred = if self.language == Some(Language::English) {
            "aa"
        } else {
            "a"
        };
        self.phones[..self.base_count]
            .iter()
            .filter(|(_, class)| matches!(class.as_str(), "vowel" | "diphthong"))
            .min_by_key(|(phone, _)| phone != preferred)
            .map(|(phone, _)| phone.as_str())
            .expect("validated STD vowel")
    }

    pub fn has_kana(&self) -> bool {
        self.language == Some(Language::Japanese)
            && self.dictionary.is_some()
            && [
                "japanese-hira2romaji-dict.txt",
                "japanese-kata2romaji-dict.txt",
                "japanese-sute2romaji-dict.txt",
                "edict.txt",
            ]
            .iter()
            .all(|file| self.directory.join(file).is_file())
    }

    pub fn has_pinyin(&self) -> bool {
        self.language == Some(Language::Mandarin)
            && self.dictionary.is_some()
            && self.directory.join("cedict.txt").is_file()
    }
}
