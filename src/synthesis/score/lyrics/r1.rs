use super::{dictionary::{Dictionary,PhoneTable}, mandarin::MandarinLexicon, spanish::Spanish};
use crate::{model::{Language,PhonemeCatalog,PhonemeFormat}, synthesis::voice::{Result,VoiceError}};
use std::path::Path;

pub(crate) struct R1Lexicon(WordSource);

enum WordSource {
    Mandarin(MandarinLexicon),
    English { dictionary: Dictionary, coda_l: bool },
    Spanish { rules: Spanish, words: Option<PhoneTable> },
}

impl R1Lexicon {
    pub fn load(directory: &Path, language: Language, coda_l: bool) -> Result<Self> {
        let catalog = || PhonemeCatalog::load_format(directory, PhonemeFormat::Original).map_err(VoiceError::new);
        let source = match language {
            Language::Mandarin => WordSource::Mandarin(MandarinLexicon::load(directory, true)?),
            Language::English => WordSource::English {
                dictionary: Dictionary::load(directory, language, &catalog()?, true)?, coda_l,
            },
            Language::Spanish => {
                let path = directory.join("spanish-xsampa-dict.txt");
                WordSource::Spanish {
                    rules: Spanish::load(&catalog()?)?,
                    words: path.is_file().then(|| PhoneTable::load(&path, false)).transpose()?,
                }
            }
            _ => return Err(VoiceError::new("Unsupported R1 lyric processor")),
        };
        Ok(Self(source))
    }

    pub fn resolve(&self, text: &str) -> Result<Vec<Vec<String>>> {
        match &self.0 {
            WordSource::Mandarin(lexicon) => lexicon.resolve(text),
            WordSource::English {dictionary,coda_l} => dictionary.resolve_with_coda(text,*coda_l),
            WordSource::Spanish {rules,words} => {
                let mut result=Vec::new();
                for word in text.split_whitespace() {
                    let lower=word.to_lowercase();
                    if let Some(words)=words.as_ref().filter(|table|table.contains(&lower)) {
                        result.extend(rules.split(words.get(&lower)?));
                    } else {
                        result.extend(rules.resolve(&lower,false)?);
                    }
                }
                Ok(result)
            }
        }
    }
}
