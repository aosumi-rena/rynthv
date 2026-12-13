use crate::{app::App,model::{Note,GroupRef,PronunciationDictionary,Language},synthesis::plan::{NoteInput,VoiceInput}};

fn applicable<'a>(app: &App, reference: &GroupRef, dictionary: Option<&'a PronunciationDictionary>,
    group: Option<&str>, target: Option<&str>) -> Option<&'a PronunciationDictionary> {
    let d=dictionary?;
    let matches_model = |id:&str| app.synthesis.library.dictionary_model(id)
        .is_some_and(|resource| resource.matches_dictionary(d));
    if let Some(id)=group {
        return (matches_model(id) && target.is_none_or(matches_model)).then_some(d);
    }
    if target.is_some() || d.target_model().is_some() {return None;}
    let track=app.editor.current_track();
    let native=[&reference.database,&track.main_ref.database].into_iter().find_map(|db|
        ["languageOverride","language"].into_iter().find_map(|key| db.get(key).and_then(serde_json::Value::as_str).filter(|s|!s.is_empty())))
        .and_then(Language::parse).or_else(||{
            let key=app.synthesis.resolve_voice(track,reference).ok().flatten()?;
            let config=app.synthesis.inventory(&key)?.configuration.as_ref()?;
            Language::parse(&config.default_language)
        })?;
    (native==d.language).then_some(d)
}

pub(super) fn matches(app:&App, reference:&GroupRef, note:&Note, source:&NoteInput, voice:&VoiceInput)->bool {
    if note.id != source.id || note.onset != source.onset.0 || note.duration != source.duration
        || note.lyrics != source.lyrics || note.phonemes != source.phonemes
        || ["languageOverride", "advancedDictionary", "advancedDictionaryPronunciation", "advancedDictionarySinging"].iter().any(|key| note.attributes.get(*key) != source.attributes.get(*key))
    { return false; }
    let track=app.editor.current_track();
    let project=&app.editor.project;
    let model=project.note_advanced_language(track,reference,note);
    if model != voice.advanced_language(&source.attributes) { return false; }
    if model.is_some() && voice.auto_pronunciation_adjustments != app.preferences.auto_pronunciation_adjustments {
        return false;
    }
    let group=crate::model::reference_advanced_language(track,reference);
    if group!=voice.group_advanced_language() || ["languageOverride","language"].iter().any(|key|
        reference.database.get(*key)!=voice.database.get(*key) || track.main_ref.database.get(*key)!=voice.track_default_database.get(*key))
    {return false;}
    let current=applicable(app,reference,project.dictionary_for(track,reference),group,model);
    let previous=applicable(app,reference,voice.dictionary.as_ref(),group,model);
    let raw=note.lyrics.trim();
    let word=crate::synthesis::score::dictionary_spelling(raw);
    current.and_then(|d| d.entries.get(raw).map(|p|(d.language,p))) ==
        previous.and_then(|d| d.entries.get(raw).map(|p|(d.language,p)))
        && current.and_then(|d|d.readings.get(word)) == previous.and_then(|d|d.readings.get(word))
        && current.is_some_and(|d|d.apply_suggested_singing)==previous.is_some_and(|d|d.apply_suggested_singing)
}

fn alphabet(lyrics:&str,phonemes:&str,attributes:&crate::model::Extra,
    dictionary:Option<&PronunciationDictionary>,language:Option<Language>)->bool {
    let note=attributes.get("phoneset").and_then(serde_json::Value::as_str)==Some("xsampa");
    if !phonemes.trim().is_empty(){return note;}
    dictionary.filter(|d|Some(d.language)==language && d.entries.contains_key(lyrics.trim()))
        .map_or(note,|d|d.xsampa_entries.contains(lyrics.trim()))
}

pub(super) fn label(app:&App,reference:&GroupRef,note:&Note,source:&NoteInput,
    source_dictionary:Option<&PronunciationDictionary>,phone:&crate::synthesis::rendered::RenderedPhone)->Result<String,String> {
    let token=phone.token.as_str();
    if !super::phoneme_candidates::xsampa_enabled(app) {return Ok(token.to_owned())}
    if app.synthesis.resolve_voice(app.editor.current_track(),reference).ok().flatten()
        .and_then(|key|app.synthesis.library.entry(&key)).and_then(|entry|entry.family)
        .is_some_and(|family|family.is_standard()) {return Ok(token.to_owned());}
    let language=Language::parse(&phone.language).or_else(||super::phoneme_candidates::language(app,note));
    let track=app.editor.current_track();
    let target=app.editor.project.note_advanced_language(track,reference,note);
    let group=crate::model::reference_advanced_language(track,reference);
    let dictionary=applicable(app,reference,app.editor.project.dictionary_for(track,reference),group,target);
    let source_dictionary=applicable(app,reference,source_dictionary,group,target);
    let xsampa=alphabet(&note.lyrics,&note.phonemes,&note.attributes,dictionary,language);
    let previous=alphabet(&source.lyrics,&source.phonemes,&source.attributes,source_dictionary,language);
    if previous==xsampa {return Ok(token.to_owned());}
    if xsampa && let Some(shown)=token.strip_prefix("xsampa:") {return Ok(shown.to_owned());}
    let language=language.ok_or_else(||"未设置音素语言".to_owned())?;
    let (path,format)=super::phoneme_candidates::resources(app)?;
    crate::model::PhonemeCatalog::cached(path,format)?.convert(language,token,xsampa)
}
