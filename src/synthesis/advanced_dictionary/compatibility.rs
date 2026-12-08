use crate::model::Language;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Compatibility {
    pub minimum_languages: Vec<String>,
}

impl Compatibility {
    pub fn validate(&self) -> Result<(), String> {
        if self.minimum_languages.is_empty() {
            return Err("Missing required source languages".into());
        }
        let mut seen = HashSet::new();
        for id in &self.minimum_languages {
            let language = donor_language(id).ok_or_else(|| format!("Unknown source language: {id}"))?;
            if !seen.insert(language) { return Err(format!("Duplicate source language: {id}")); }
        }
        Ok(())
    }

    pub fn supports(&self, available: &[Language]) -> bool {
        !self.minimum_languages.is_empty() && self.missing(available).next().is_none()
    }

    pub(crate) fn missing<'a>(&'a self, available: &'a [Language]) -> impl Iterator<Item = &'a str> {
        self.minimum_languages.iter().map(String::as_str).filter(move |id|
            donor_language(id).is_none_or(|lang| !available.contains(&lang)))
    }

}

pub(super) fn donor_language(id: &str) -> Option<Language> {
    match id {
        "ja" => Some(Language::Japanese),
        "zh" | "cmn" => Some(Language::Mandarin),
        "en" => Some(Language::English),
        "es" => Some(Language::Spanish),
        "yue" => Some(Language::Cantonese),
        "ko" => Some(Language::Korean),
        "fr" => Some(Language::French),
        "de" => Some(Language::German),
        "it" => Some(Language::Italian),
        "pt" | "pt-BR" | "pt-br" | "pt_BR" => Some(Language::Portuguese),
        _ => Language::parse(id),
    }
}
