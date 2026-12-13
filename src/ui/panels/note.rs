mod performance;
mod retake_buttons;
mod retakes;
mod blend;
use super::controls::*;
use crate::ui::language_picker::{self, Choice};
use crate::{
    app::App,
    model::{Language, Note, database_language},
};
use eframe::egui::*;
pub(crate) use performance::end_frame as end_performance_frame;

#[derive(Clone, Default)]
struct PhonemeDraft {
    group: String,
    selection: Vec<u64>,
    reference: Option<u64>,
    source: Vec<String>,
    text: String,
    dirty: bool,
}

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    section(ui, crate::i18n::t("模式"), |ui| performance::mode(app, ui));
    performance::selection_controls(app, ui);
    if performance::spread::available(app) {
        section(ui, crate::i18n::t("合唱扩散"), |ui| performance::spread::show(app,ui));
    }
    section(ui, crate::i18n::t("演绎"), |ui| performance::expression(app, ui));
    section(ui, crate::i18n::t("AI 重录"), |ui| retakes::show(app, ui));
    if blend::available(app) {
        section(ui,crate::i18n::t("局部歌声混合"),|ui|blend::show(app,ui));
    }
    let notes: Vec<_> = app
        .editor
        .notes()
        .iter()
        .filter(|n| app.editor.selected.contains(&n.id))
        .cloned()
        .collect();
    section(ui, crate::i18n::t("语言"), |ui| {
        ui.add_enabled_ui(!notes.is_empty(), |ui| language(app, ui, &notes));
    });
    section(ui, crate::i18n::t("音素"), |ui| {
        ui.add_enabled_ui(!notes.is_empty(), |ui| phonemes(app, ui));
        if notes.is_empty() {
            ui.weak(crate::i18n::t("在钢琴卷帘中选择音符"));
        }
    });
}

fn language(app: &mut App, ui: &mut Ui, notes: &[Note]) {
    let config = app
        .voice_inventory()
        .and_then(|voice| voice.configuration.as_ref());
    let languages: Vec<_> = config
        .map(|config| {
            config
                .supported_languages
                .iter()
                .filter_map(|s| Language::parse(s))
                .collect()
        })
        .unwrap_or_default();
    let native = config.and_then(|c| Language::parse(&c.default_language));
    let inherited = native.and_then(|native| {
        let track = &app.editor.current_track().main_ref;
        let language = database_language(&track.database, native).ok()?;
        database_language(&app.editor.active_ref().unwrap_or(track).database, language).ok()
    });
    let family = config.map(|config| config.family);
    let track = app.editor.current_track();
    let inherited_model = crate::model::reference_advanced_language(track, app.editor.active_ref().unwrap_or(&track.main_ref))
        .map(str::to_owned);
    let override_value = |note: &Note| Choice::read(
        note.attributes.get("languageOverride").and_then(serde_json::Value::as_str),
        note.attributes.get("advancedDictionary").and_then(serde_json::Value::as_str),
    );
    let original = notes.first().map(override_value).unwrap_or_default();
    let mixed = notes.iter().any(|n| override_value(n) != original);
    let mut selected = original.clone();
    let default_label = if let Some(id) = &inherited_model {
        crate::lformat!("{}（继承歌声）", Choice::Model(id.clone()).label(app, ""))
    } else {
        inherited.map_or_else(
            || crate::i18n::t("继承歌声语言").into(),
            |lang| crate::lformat!("{}（继承歌声）", crate::i18n::t(lang.label())),
        )
    };
    let clicked = language_picker::show(ui, app, "note-language", &mut selected, mixed, &default_label, true, family, &languages);
    if clicked && (mixed || selected != original) {
        app.commit_lyric();
        match &selected {
            Choice::Model(id) => app.editor.set_note_advanced_language(id),
            Choice::Native(id) => app.editor.set_note_language(Language::parse(id)),
            Choice::Inherit => app.editor.set_note_language(None),
        }
    }
    if !mixed || clicked {
        let model = match &selected {
            Choice::Model(id) => Some(id.as_str()),
            Choice::Inherit => inherited_model.as_deref(),
            _ => None,
        };
        if let Some(id) = model {
            super::advanced_reading(app, ui, id);
        }
    }
}

fn phonemes(app: &mut App, ui: &mut Ui) {
    let id = ui.make_persistent_id("phoneme-draft");
    let mut draft = ui
        .ctx()
        .data_mut(|d| d.get_temp::<PhonemeDraft>(id).unwrap_or_default());
    let selection_changed = draft.reference != app.editor.reference
        || draft
            .selection
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            != app.editor.selected;
    if selection_changed && draft.dirty {

        let still_current = app.editor.project.group(&draft.group).is_some_and(|group| {
            draft
                .selection
                .iter()
                .zip(&draft.source)
                .all(|(id, source)| {
                    group
                        .notes
                        .iter()
                        .any(|n| n.id == *id && n.phonemes == *source)
                })
        });
        if still_current && !app.editor.is_editing() {
            app.commit_lyric();
            app.editor
                .set_note_phonemes(&draft.group, &draft.selection, &draft.text);
        }
    }
    let notes: Vec<_> = app
        .editor
        .notes()
        .iter()
        .filter(|n| app.editor.selected.contains(&n.id))
        .cloned()
        .collect();
    let selection: Vec<_> = notes.iter().map(|n| n.id).collect();
    let source: Vec<_> = notes.iter().map(|n| n.phonemes.clone()).collect();
    if draft.selection != selection
        || draft.reference != app.editor.reference
        || draft.source != source
    {
        draft = PhonemeDraft {
            group: app
                .editor
                .group()
                .map(|g| g.uuid.clone())
                .unwrap_or_default(),
            selection,
            reference: app.editor.reference,
            text: if source.windows(2).any(|pair| pair[0] != pair[1]) {
                String::new()
            } else {
                source.first().cloned().unwrap_or_default()
            },
            source,
            dirty: false,
        };
    }
    let mixed = draft.source.windows(2).any(|pair| pair[0] != pair[1]);
    ui.weak(crate::i18n::t("音素"));
    let mut visible = crate::ui::phoneme_text::display(&draft.text).into_owned();
    let output = TextEdit::singleline(&mut visible)
            .id(id.with("input"))
            .hint_text(if mixed { crate::i18n::t("多个值") } else { crate::i18n::t("自动") })
            .vertical_align(Align::Center)
            .margin(vec2(7.0, 5.0))
            .background_color(crate::ui::theme::BORDER()).desired_width(ui.available_width()).show(ui);
    let language=notes.first().and_then(|note|crate::ui::phoneme_candidates::language(app,note));
    let xsampa=crate::ui::phoneme_candidates::xsampa_enabled(app) && notes.first().is_some_and(|note|note.attributes.get("phoneset").and_then(serde_json::Value::as_str)==Some("xsampa"));
    let mut candidates=crate::ui::phoneme_candidates::show(app,ui,&output,&mut visible,language,xsampa);
    if output.response.changed() || candidates.changed {
        let caret=output.cursor_range.map_or(usize::MAX,|r|r.primary.index.into());
        crate::ui::phoneme_text::update(&mut draft.text,&visible,caret,candidates.picked.take());
    }
    let response=(*output.response).clone();
    draft.dirty |= candidates.changed;
    draft.dirty |= response.changed();
    if candidates.handled {
        // Candidate acceptance edits the draft; Enter afterwards commits it.
    } else if (response.has_focus() || response.lost_focus()) && ui.input(|i| i.key_pressed(Key::Escape)) {
        draft.text = if mixed {
            String::new()
        } else {
            draft.source.first().cloned().unwrap_or_default()
        };
        draft.dirty = false;
        response.surrender_focus();
    } else if draft.dirty
        && (response.lost_focus()
            || response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
    {
        app.commit_lyric();
        app.editor
            .set_note_phonemes(&draft.group, &draft.selection, &draft.text);
        draft.dirty = false;
        response.surrender_focus();
    }
    let mut use_xsampa=xsampa;
    let mixed_alphabet=notes.iter().any(|note|(note.attributes.get("phoneset").and_then(serde_json::Value::as_str)==Some("xsampa"))!=xsampa);
    if ui.add_enabled(crate::ui::phoneme_candidates::xsampa_enabled(app),Checkbox::new(&mut use_xsampa,crate::i18n::t("使用 X-SAMPA 音素符号")).indeterminate(mixed_alphabet && crate::ui::phoneme_candidates::xsampa_enabled(app))).changed() {
        if let (Some(language),Ok(catalog))=(crate::ui::phoneme_candidates::inherited_language(app),crate::ui::phoneme_candidates::catalog(app,ui.ctx())) {
            app.commit_lyric();
            if let Err(error)=app.editor.set_note_phoneme_alphabet(use_xsampa,&catalog,language) {app.error=Some(error);}
        }
    }
    let even = |note: &Note| {
        note.attributes
            .get("evenSyllableDuration")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true)
    };
    let mut value = notes.first().is_none_or(even);
    let mixed = notes.iter().any(|note| even(note) != value);
    if ui
        .add(Checkbox::new(&mut value, crate::i18n::t("按音符时值均匀分配音节")).indeterminate(mixed))
        .changed()
    {
        app.commit_lyric();
        app.editor.set_even_syllables(value);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, draft));
}
