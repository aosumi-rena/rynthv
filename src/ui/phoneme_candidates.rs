use crate::{app::App, model::{Language, Note, PhonemeCatalog, database_language}};
use eframe::egui::{self, *};
use std::sync::Arc;

pub(super) fn standard_voice(app:&App)->bool {
    app.voice_selection().and_then(|key|app.synthesis.library.entry(&key))
        .and_then(|entry|entry.family).is_some_and(|family|family.is_standard())
}

pub(super) fn xsampa_enabled(app:&App)->bool {
    if standard_voice(app) {return false}
    resources(app).ok().and_then(|(path,format)|PhonemeCatalog::cached(path,format).ok())
        .is_some_and(|catalog|catalog.uses_system_symbols())
}

pub(super) fn resources(app:&App)->Result<(&std::path::Path,crate::model::PhonemeFormat),String> {
    let voice=app.voice_selection().ok_or(crate::i18n::t("PHONEME_DATA_REQUIRED"))?;
    let entry=app.synthesis.library.entry(&voice).ok_or("未加载歌声")?;
    let version=app.synthesis.library.settings.phoneme_version(entry).ok_or("未加载歌声")?;
    let path=app.synthesis.dictionaries_for(&voice).ok_or(crate::i18n::t("PHONEME_DATA_REQUIRED"))?;
    Ok((path,version.format()))
}

pub(super) fn catalog(app: &App, ctx: &Context) -> Result<Arc<PhonemeCatalog>, String> {
    let (path,format)=resources(app)?;
    let stamp = PhonemeCatalog::source_stamp(path,format)?;
    let inventory=app.voice_inventory().ok_or("未加载歌声")?;
    let converting = converting(app);
    let id = Id::new(("phoneme-table", path, format, stamp, &inventory.source_identity, converting));
    if let Some(value) = ctx.data(|data|data.get_temp::<Arc<PhonemeCatalog>>(id)) {return Ok(value);}
    let mut value = PhonemeCatalog::cached(path,format)?;
    // Include native aliases in the editor's copy so completion and alphabet
    // toggles agree. The original system entry wins reverse lookups.
    if !converting && value.uses_system_symbols() && let Ok(voice) = inventory.prepare()
        && let Ok(tree) = voice.model("duration") {
        for language in Language::ALL {
            let Ok(tokens) = tree.declared_phones(language.id()) else {continue};
            for raw in tokens {
                let Some(shown) = raw.strip_prefix("xsampa:") else {continue};
                let Ok(phone) = tree.resolve_phone(language.id(), raw) else {continue};
                if phone.used_silence_fallback || phone.unified_symbol != shown {continue;}
                Arc::make_mut(&mut value).entries.push(crate::model::PhonemeEntry {
                    language: Some(language), symbol: raw.clone(), xsampa: shown.to_owned(),
                    category: phone.source_class.unwrap_or_default().to_owned(), example: String::new(),
                });
            }
        }
    }
    ctx.data_mut(|data|data.insert_temp(id,value.clone()));
    Ok(value)
}

fn converting(app:&App) -> bool {
    app.voice_selection().and_then(|key| app.synthesis.library.entry(&key))
        .is_some_and(|entry| entry.family.is_some_and(|family| app.synthesis.library.settings.converts_phones(family, entry.revision)))
}

pub(super) fn inherited_language(app: &App) -> Option<Language> {
    let track = &app.editor.current_track().main_ref;
    let target=app.editor.active_ref().unwrap_or(track);
    let native=app.voice_inventory().and_then(|voice|voice.configuration.as_ref()).and_then(|config|Language::parse(&config.default_language))
        .or_else(||target.database.get("language").and_then(serde_json::Value::as_str).and_then(Language::parse))
        .or_else(||track.database.get("language").and_then(serde_json::Value::as_str).and_then(Language::parse))?;
    let inherited = database_language(&track.database, native).ok()?;
    let inherited = database_language(&app.editor.active_ref().unwrap_or(track).database, inherited).ok()?;
    Some(inherited)
}

pub(super) fn language(app: &App, note: &Note) -> Option<Language> {
    match note.attributes.get("languageOverride").and_then(serde_json::Value::as_str).filter(|s|!s.is_empty()) {
        Some(value)=>Language::parse(value),None=>inherited_language(app),
    }
}

#[derive(Clone, Default)]
struct Selection { query: String, start: usize, index: usize, dismissed: bool }

#[derive(Default)]
pub(super) struct Outcome { pub handled: bool, pub changed: bool, pub picked:Option<(usize,String)> }

/// Replace only the token under the caret; all other pronunciation tokens survive.
pub(super) fn show(app: &App, ui: &mut Ui, output: &egui::text_edit::TextEditOutput,
    text: &mut String, language: Option<Language>, xsampa: bool) -> Outcome {
    let mut result = Outcome::default();
    if standard_voice(app) {return result;}
    let xsampa=xsampa && xsampa_enabled(app);
    let Some(language) = language else { return result; };
    if !output.response.has_focus() && !output.response.lost_focus() { return result; }
    let Ok(catalog) = catalog(app, ui.ctx()) else { return result; };
    let caret = output.cursor_range.map_or(text.chars().count(), |range|range.primary.index.into());
    let byte = text.char_indices().nth(caret).map_or(text.len(), |(i,_)|i);
    let start = text[..byte].char_indices().rev().find(|(_,ch)|ch.is_whitespace()).map_or(0, |(i,ch)|i+ch.len_utf8());
    let end = text[byte..].find(char::is_whitespace).map_or(text.len(), |i|byte+i);
    let query = text[start..end].to_owned();
    if query.is_empty() { return result; }
    let symbol = |entry: &crate::model::PhonemeEntry| if xsampa {entry.xsampa.clone()} else {entry.symbol.clone()};
    let inventory=if xsampa {catalog.unified()} else {catalog.for_language(language).collect()};
    let voice=app.voice_inventory().and_then(|inventory|inventory.prepare().ok());
    let tree=voice.as_ref().and_then(|voice|voice.model("duration").ok());
    let local=!catalog.uses_system_symbols();
    let mut seen=std::collections::HashSet::new();
    let converting = converting(app);
    let mut entries: Vec<_> = inventory.into_iter().filter(|entry|seen.insert(symbol(entry)))
        .filter(|entry|xsampa || !entry.symbol.starts_with("xsampa:")
            || !catalog.system(language,&entry.xsampa).is_some_and(|other|other.xsampa==entry.xsampa))
        .filter(|entry|converting || tree.is_none_or(|tree|if xsampa {
            tree.resolve_phone_alphabet(language.id(), &entry.xsampa, true).is_ok()
        }else if local || entry.symbol.starts_with("xsampa:") {
            tree.native_phone_token(language.id(),&entry.symbol).is_ok()
        }else{tree.model_phone_token(language.id(),&entry.symbol,&entry.xsampa).is_ok()}))
        .filter(|entry| {
        let raw=symbol(entry);
        let value=super::phoneme_text::label(&raw);
        value.contains(&query) || near(value, &query)
            || entry.example.replace('*', "").to_lowercase().contains(&query.to_lowercase())
    }).collect();
    entries.sort_by_key(|entry| {
        let raw=symbol(entry);
        let value=super::phoneme_text::label(&raw);
        (if value == query {0} else if value.starts_with(&query) {1} else if value.contains(&query) {2} else {3}, value.len(), value.to_owned())
    });
    entries.truncate(8);
    if entries.is_empty() { return result; }
    let id = output.response.id.with("phone-candidates");
    let mut state = ui.ctx().data_mut(|data|data.get_temp::<Selection>(id).unwrap_or_default());
    if state.query != query || state.start != start { state = Selection {query, start, ..Default::default()}; }
    state.index = state.index.min(entries.len()-1);
    let focused = output.response.has_focus();
    if focused && ui.input_mut(|i|i.consume_key(Modifiers::NONE, Key::Escape)) && !state.dismissed {
        state.dismissed = true; result.handled = true; output.response.request_focus();
    }
    if state.dismissed {
        ui.ctx().data_mut(|data|data.insert_temp(id,state)); return result;
    }
    if focused && ui.input_mut(|i|i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
        state.index = (state.index+1)%entries.len(); result.handled = true;
    }
    if focused && ui.input_mut(|i|i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
        state.index = (state.index+entries.len()-1)%entries.len(); result.handled = true;
    }
    let accept = focused && ui.input_mut(|i|i.consume_key(Modifiers::NONE, Key::Tab) || i.consume_key(Modifiers::NONE, Key::Enter));
    let mut chosen = accept.then_some(state.index);
    let screen=ui.ctx().content_rect();
    let width = 262.0_f32.min(screen.width());
    let height = (entries.len() as f32*25.0+12.0).min(screen.height());
    let field = output.response.rect;
    let mut top = field.top().clamp(screen.top(),(screen.bottom()-height).max(screen.top()));
    let left = if field.right()+8.0+width <= screen.right() {
        field.right()+8.0
    } else if field.left()-8.0-width >= screen.left() {
        field.left()-8.0-width
    } else {
        top = if field.bottom()+8.0+height <= screen.bottom() {field.bottom()+8.0}
            else {(field.top()-8.0-height).max(screen.top())};
        field.left().clamp(screen.left(),screen.right()-width)
    };
    Area::new(id).order(Order::Foreground)
        // Screen-edge constraints must not slide the popup back over the editor.
        .constrain(false)
        .fixed_pos(pos2(left,top))
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width((width-12.0).max(1.0));
                ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                ScrollArea::vertical().max_height((height-12.0).max(1.0)).show(ui, |ui| {
                    for (index, entry) in entries.iter().enumerate() {
                        let raw=symbol(entry);
                        let shown=super::phoneme_text::label(&raw);
                        let annotation=if raw!=shown && entries.iter().any(|other|symbol(other)==shown) { " (X-SAMPA)" } else { "" };
                        let label = format!("{shown}{annotation}   {}   {}", category_label(entry), entry.example);
                        let row = ui.selectable_label(index == state.index, &label);
                        if result.handled && index == state.index {row.scroll_to_me(Some(Align::Center));}
                        if row.on_hover_text(label).clicked() { chosen = Some(index); }
                    }
                });
            });
        });
    if let Some(index) = chosen {
        let value = symbol(entries[index]);
        let shown=super::phoneme_text::label(&value);
        text.replace_range(start..end, shown);
        let caret = text[..start].chars().count()+shown.chars().count();
        result.picked=Some((start,value));
        if let Some(mut edit) = TextEdit::load_state(ui.ctx(),output.response.id) {
            edit.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(caret))));
            edit.store(ui.ctx(), output.response.id);
        }
        state.dismissed = true; result.handled = true; result.changed = true;
        output.response.request_focus();
    }
    ui.ctx().data_mut(|data|data.insert_temp(id,state));
    result
}

fn category_label(entry: &crate::model::PhonemeEntry) -> &str {
    let key = match entry.symbol.as_str() {
        "cl" => "Phoneme_Closure",
        "vf" => "Phoneme_Vocal Fry",
        "br" => "Phoneme_Breath",
        _ => match entry.category.as_str() {
            "vowel" => "Phoneme_Vowel",
            "semivowel" => "Phoneme_Semivowel",
            "diphthong" => "Phoneme_Diphthong",
            "stop" => "Phoneme_Stop",
            "fricative" => "Phoneme_Fricative",
            "affricate" => "Phoneme_Affricate",
            "nasal" => "Phoneme_Nasal",
            "liquid" => "Phoneme_Liquid",
            "coda" => "Phoneme_Coda",
            "silence" => "Phoneme_Silence",
            _ => return &entry.category,
        },
    };
    let translated = crate::i18n::t(key);
    translated.strip_prefix("Phoneme_").unwrap_or(translated)
}

fn near(left: &str, right: &str) -> bool {
    let a: Vec<_> = left.chars().collect(); let b: Vec<_> = right.chars().collect();
    if a.len().abs_diff(b.len()) > 1 { return false; }
    let (mut i,mut j,mut edits)=(0,0,0);
    while i<a.len() && j<b.len() {
        if a[i]==b[j] {i+=1;j+=1;continue;}
        edits+=1; if edits>1 {return false;}
        if a.len()>=b.len() {i+=1;} if b.len()>=a.len() {j+=1;}
    }
    edits+(a.len()-i)+(b.len()-j)<=1
}
