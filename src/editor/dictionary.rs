use super::Editor;
use crate::model::{Language, PronunciationDictionary};
use std::collections::{BTreeMap, BTreeSet};

impl Editor {
    pub fn select_dictionary(&mut self, name: &str) {
        if !name.is_empty() && !self.project.dictionaries.contains_key(name) {
            return;
        }
        self.begin("选择发音词典");
        self.assign_dictionary(name);
        self.finish();
    }

    fn assign_dictionary(&mut self, name: &str) {
        let id = self
            .active_ref()
            .unwrap_or(&self.current_track().main_ref)
            .id;
        let track = self
            .project
            .tracks
            .iter_mut()
            .find(|track| track.id == self.track)
            .expect("selected track");
        if let Some(reference) = std::iter::once(&mut track.main_ref)
            .chain(&mut track.groups)
            .find(|r| r.id == id)
        {
            reference.extra.insert("dictionary".into(), name.into());
        }
    }

    pub fn create_dictionary(&mut self, name: &str, language: Language) -> Result<(), String> {
        self.create_target_dictionary(name, language, None)
    }

    pub fn create_target_dictionary(&mut self, name: &str, language: Language, target: Option<&str>) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("请输入词典名称".into());
        }
        if self.project.dictionaries.contains_key(name) {
            return Err("已有同名词典".into());
        }
        self.begin("新建发音词典");
        self.project.dictionaries.insert(
            name.into(),
            PronunciationDictionary {
                language,
                model: None,
                target_model: target.map(str::to_owned),
                apply_suggested_singing:false,
                readings:Default::default(),
                entries: BTreeMap::new(),
                xsampa_entries: Default::default(),
            },
        );
        self.assign_dictionary(name);
        self.finish();
        Ok(())
    }

    pub fn set_advanced_note_pronunciation(&mut self, note_id:u64, model:&str, word:&str, reading:Option<String>, singing:Option<bool>) -> Result<(),String> {
        let track = self.current_track();
        let reference = self.active_ref().unwrap_or(&track.main_ref);
        let note = self.group().and_then(|g| g.notes.iter().find(|n| n.id == note_id)).ok_or("Select a note to inspect its pronunciation.")?;
        if self.project.note_advanced_language(track, reference, note) != Some(model)
            || crate::synthesis::score::dictionary_spelling(&note.lyrics) != word {
            return Err("Select a note using this language.".into());
        }
        let detail = reading.map(|id| serde_json::json!({"model":model, "word":word, "reading":id}));
        let key = "advancedDictionaryPronunciation";
        let singing_key = "advancedDictionarySinging";
        let singing = singing.map(serde_json::Value::Bool);
        if note.attributes.get(key) == detail.as_ref() && note.attributes.get(singing_key) == singing.as_ref() { return Ok(()) }
        self.begin("Choose dictionary reading");
        let note = self.group_mut().and_then(|g| g.notes.iter_mut().find(|n| n.id == note_id)).expect("selected note");
        match detail {
            Some(value) => { note.attributes.insert(key.into(),value); }
            None => { note.attributes.remove(key); }
        }
        match singing {
            Some(value) => { note.attributes.insert(singing_key.into(), value); }
            None => { note.attributes.remove(singing_key); }
        }
        self.finish();
        Ok(())
    }

    pub(crate) fn pronunciation_selection(&self) -> impl Iterator<Item = (&crate::model::Track, &crate::model::GroupRef, &crate::model::Note)> {
        let groups = self.group_focus && !self.selected_groups.is_empty();
        let active = self.active_ref().map(|r| (self.current_track(), r));
        let refs = self.project.tracks.iter().flat_map(|t| t.visible_references().map(move |r| (t, r)));
        active.into_iter().chain(refs).filter(move |(t, r)| {
            !t.is_instrument() && !t.is_instrumental() && (!groups || self.selected_groups.contains(&(t.id, r.id)))
        }).filter_map(move |(t, r)| self.project.group(&r.group_id).map(|g| (t, r, g)))
            .flat_map(move |(t, r, g)| g.notes.iter().filter_map(move |n| {
                let selected = if groups { r.note_range(n).is_some() } else { self.selected.contains(&n.id) };
                selected.then_some((t, r, n))
            }))
    }

    pub fn set_selected_pronunciation_adjustments(&mut self, setting: Option<bool>) {
        let ids = if self.group_focus && !self.selected_groups.is_empty() {
            self.pronunciation_selection().map(|(_, _, n)| n.id).collect::<BTreeSet<_>>()
        } else {
            self.selected.clone()
        };
        if ids.is_empty() { return }
        let key = "advancedDictionarySinging";
        let old_key = "advancedDictionaryPronunciation";
        let value = setting.map(serde_json::Value::Bool);
        let changes = |note: &crate::model::Note| note.attributes.get(key) != value.as_ref()
            || note.attributes.get(old_key).is_some_and(|v| v.get("singing").is_some());
        let groups = self.project.library.iter().chain(self.project.tracks.iter().map(|t| &t.main_group));
        if !groups.flat_map(|g| &g.notes).any(|n| ids.contains(&n.id) && changes(n)) { return }
        self.begin("Singing adjustments");
        for group in self.project.library.iter_mut().chain(self.project.tracks.iter_mut().map(|t| &mut t.main_group)) {
            for note in group.notes.iter_mut().filter(|n| ids.contains(&n.id) && changes(n)) {
                if let Some(value) = &value {
                    note.attributes.insert(key.into(), value.clone());
                } else {
                    note.attributes.remove(key);
                }
                if let Some(detail) = note.attributes.get_mut(old_key).and_then(|v| v.as_object_mut())
                    && detail.remove("singing").is_some()
                    && detail.keys().all(|key| matches!(key.as_str(), "word" | "model"))
                {
                    note.attributes.remove(old_key);
                }
            }
        }
        self.finish();
    }

    pub fn remove_dictionary(&mut self, name: &str) {
        self.begin("移除发音词典");
        self.project.dictionaries.remove(name);
        for track in &mut self.project.tracks {
            for reference in std::iter::once(&mut track.main_ref).chain(&mut track.groups) {
                if reference
                    .extra
                    .get("dictionary")
                    .and_then(serde_json::Value::as_str)
                    == Some(name)
                {
                    reference.extra.insert("dictionary".into(), "".into());
                }
            }
        }
        self.finish();
    }

    pub fn set_dictionary_entry(
        &mut self,
        name: &str,
        word: &str,
        phones: Option<&str>,
        xsampa: bool,
    ) -> Result<(), String> {
        let word = word.trim();
        if word.is_empty() {
            return Err("请输入字词".into());
        }
        let phones = phones.map(|value| value.split_whitespace().collect::<Vec<_>>().join(" "));
        if phones.as_ref().is_some_and(String::is_empty) {
            return Err("请输入音素，以空格分隔".into());
        }
        if !self.project.dictionaries.contains_key(name) {
            return Err("请先新建或选择词典".into());
        }
        self.begin("编辑发音词典");
        let dictionary = self
            .project
            .dictionaries
            .get_mut(name)
            .expect("checked dictionary");
        if let Some(phones) = phones {
            dictionary.entries.insert(word.into(), phones);
            if xsampa {dictionary.xsampa_entries.insert(word.into());}
            else {dictionary.xsampa_entries.remove(word);}
        } else {
            dictionary.entries.remove(word);
            dictionary.xsampa_entries.remove(word);
        }
        self.finish();
        Ok(())
    }
}
