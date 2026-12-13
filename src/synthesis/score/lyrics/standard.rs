use super::{
    dictionary::{Dictionary, PhoneTable, split_nuclei, unknown},
    korean::Korean,
    mandarin::MandarinLexicon,
    spanish::Spanish,
};
use crate::{
    model::{Language, PhonemeCatalog},
    synthesis::voice::{Result, standard::language::LanguagePack},
};
use std::collections::HashSet;

pub(crate) struct StandardLexicon(WordSource);

enum WordSource {
    Mandarin(MandarinLexicon),
    Dictionary {
        dictionary: Dictionary,
        coda_l: bool,
    },
    Spanish {
        rules: Spanish,
        words: Option<PhoneTable>,
        symbols: HashSet<String>,
    },
    Korean(Korean),
    Direct {
        words: Option<PhoneTable>,
        symbols: HashSet<String>,
        nuclei: Vec<String>,
    },
}

impl StandardLexicon {
    pub fn load(pack: &LanguagePack, coda_l: bool) -> Result<Self> {
        let directory = &pack.directory;
        let words = || {
            pack.dictionary
                .as_ref()
                .map(|p| PhoneTable::load(p, false))
                .transpose()
        };
        let symbols = || {
            pack.phones[..pack.base_count]
                .iter()
                .map(|(phone, _)| phone.clone())
                .collect()
        };
        let source = match pack.language {
            Some(Language::Mandarin) if pack.has_pinyin() => {
                WordSource::Mandarin(MandarinLexicon::load(directory, true)?)
            }
            Some(language @ (Language::English | Language::Cantonese))
                if pack.dictionary.is_some()
                    && (language == Language::English || directory.join("cedict-canto.txt").is_file()) =>
            {
                let catalog = PhonemeCatalog::from_inventory(language, &pack.phones);
                WordSource::Dictionary {
                    dictionary: Dictionary::load(directory, language, &catalog, true)?,
                    coda_l,
                }
            }
            Some(Language::Spanish) => WordSource::Spanish {
                rules: Spanish::load(&PhonemeCatalog::from_inventory(Language::Spanish, &pack.phones))?,
                words: words()?,
                symbols: symbols(),
            },
            Some(Language::Korean) if pack.dictionary.is_some() => {
                WordSource::Korean(Korean::load(directory, true)?)
            }
            _ => WordSource::Direct {
                words: words()?,
                symbols: symbols(),
                nuclei: pack
                    .phones
                    .iter()
                    .filter(|(_, category)| matches!(category.as_str(), "vowel" | "diphthong"))
                    .map(|(phone, _)| phone.clone())
                    .collect(),
            },
        };
        Ok(Self(source))
    }

    pub fn resolve(&self, text: &str) -> Result<Vec<Vec<String>>> {
        match &self.0 {
            WordSource::Mandarin(lexicon) => lexicon.resolve(text),
            WordSource::Dictionary { dictionary, coda_l } => dictionary.resolve_with_coda(text, *coda_l),
            WordSource::Korean(frontend) => frontend.resolve(text),
            WordSource::Direct {
                words,
                symbols,
                nuclei,
            } => {
                let mut result = Vec::new();
                for token in text.split_whitespace() {
                    let key = token.to_lowercase();
                    if let Some(table) = words.as_ref().filter(|t| t.contains(&key)) {
                        result.extend(split_nuclei(table.get(&key)?, nuclei));
                    } else if symbols.contains(token) {
                        result.push(vec![token.to_owned()]);
                    } else if let Some(table) = words {
                        for part in table.segment(&key)? {
                            result.extend(split_nuclei(part, nuclei));
                        }
                    } else {
                        return Err(unknown(token));
                    }
                }
                Ok(result)
            }
            WordSource::Spanish {
                rules,
                words,
                symbols,
            } => {
                let mut result = Vec::new();
                for word in text.split_whitespace() {
                    let lower = word.to_lowercase();
                    let reading = words
                        .as_ref()
                        .filter(|table| table.contains(&lower))
                        .map(|table| table.get(&lower))
                        .transpose()?;
                    if let Some(phones) =
                        reading.filter(|row| !row.is_empty() && row.iter().all(|p| symbols.contains(p)))
                    {
                        result.extend(rules.split(phones));
                    } else {
                        result.extend(rules.resolve(&lower, false)?);
                    }
                }
                Ok(result)
            }
        }
    }
}
