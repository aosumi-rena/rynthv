use super::{GroupRef, Language, Project, Track};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PronunciationDictionary {
    pub language: Language,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_model: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub apply_suggested_singing: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub readings: BTreeMap<String,String>,
    pub entries: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub xsampa_entries: BTreeSet<String>,
}

impl PronunciationDictionary {
    pub fn target_model(&self) -> Option<&str> {
        self.target_model.as_deref()
    }

    pub fn matches_target(&self, id: &str, variety: &str) -> bool {
        self.target_model().is_some_and(|target| target == id || target == variety)
    }
}

fn reference_choice<'a>(settings: &'a super::Extra, database: &serde_json::Value) -> Option<Option<&'a str>> {
    if let Some(id) = settings.get("advancedDictionary").and_then(serde_json::Value::as_str) {
        return Some((!id.is_empty()).then_some(id));
    }
    database.get("languageOverride").and_then(serde_json::Value::as_str)
        .is_some_and(|id| !id.is_empty()).then_some(None)
}

pub fn effective_advanced_language<'a>(
    note: &'a super::Extra, instance: &'a super::Extra, instance_db: &serde_json::Value,
    track: &'a super::Extra, track_db: &serde_json::Value,
) -> Option<&'a str> {
    if let Some(id) = note.get("advancedDictionary").and_then(serde_json::Value::as_str).filter(|id| !id.is_empty()) {
        return Some(id);
    }
    if note.get("languageOverride").and_then(serde_json::Value::as_str).is_some_and(|id| !id.is_empty()) { return None; }
    reference_choice(instance, instance_db).or_else(|| reference_choice(track, track_db)).flatten()
}

pub fn reference_advanced_language<'a>(track: &'a Track, reference: &'a GroupRef) -> Option<&'a str> {
    reference_choice(&reference.extra, &reference.database)
        .or_else(|| reference_choice(&track.main_ref.extra, &track.main_ref.database)).flatten()
}

pub fn dictionary_name<'a>(track: &'a Track, reference: &'a GroupRef) -> &'a str {
    reference
        .extra
        .get("dictionary")
        .and_then(serde_json::Value::as_str)
        .filter(|name| !name.is_empty())
        .or_else(|| {
            track
                .main_ref
                .extra
                .get("dictionary")
                .and_then(serde_json::Value::as_str)
        })
        .unwrap_or("")
}

impl Project {
    pub fn normalize_advanced_dictionaries(&mut self) {
        let mut legacy = BTreeMap::new();
        for (name, dictionary) in &mut self.dictionaries {
            if let Some(id) = dictionary.model.take().filter(|id| !id.is_empty()) {
                dictionary.target_model.get_or_insert_with(|| id.clone());
                legacy.insert(name.as_str(), id);
            }
        }
        if legacy.is_empty() { return; }
        for track in &mut self.tracks {
            let main = &mut track.main_ref;
            let has_new_main = main.extra.contains_key("advancedDictionary");
            let main_legacy = main.extra.get("dictionary").and_then(serde_json::Value::as_str).and_then(|name| legacy.get(name));
            if !has_new_main && let Some(id) = main_legacy {
                main.extra.insert("advancedDictionary".into(), id.as_str().into());
            }
            let main_choice = reference_choice(&main.extra, &main.database).flatten();
            for group in &mut track.groups {
                if group.extra.contains_key("advancedDictionary") { continue; }
                let name = group.extra.get("dictionary").and_then(serde_json::Value::as_str).filter(|name| !name.is_empty());
                let old_choice = match name {
                    Some(name) => legacy.get(name),
                    None if !has_new_main => main_legacy,
                    None => continue,
                };
                let inherited = reference_choice(&group.extra, &group.database).unwrap_or(main_choice);
                if let Some(id) = old_choice {
                    if inherited != Some(id.as_str()) {
                        group.extra.insert("advancedDictionary".into(), id.as_str().into());
                    }
                } else if !has_new_main && main_legacy.is_some() && inherited.is_some() {
                    group.extra.insert("advancedDictionary".into(), "".into());
                }
            }
        }
    }

    pub fn note_advanced_language<'a>(&'a self, track: &'a Track, reference: &'a GroupRef, note: &'a super::Note) -> Option<&'a str> {
        effective_advanced_language(&note.attributes, &reference.extra, &reference.database,
            &track.main_ref.extra, &track.main_ref.database)
    }

    pub fn dictionary_for(
        &self,
        track: &Track,
        reference: &GroupRef,
    ) -> Option<&PronunciationDictionary> {
        self.dictionaries.get(dictionary_name(track, reference))
    }
}
