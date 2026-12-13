use super::{editable, segments};
use crate::{app::App, editor::Editor, i18n::t, model::EntityId};
use eframe::egui::Ui;
use std::{collections::BTreeSet, sync::Arc};

struct Selection {
    revision: u64,
    reference: Option<EntityId>,
    track: EntityId,
    notes: BTreeSet<EntityId>,
    groups: BTreeSet<(EntityId, EntityId)>,
    count: usize,
    visible: bool,
    setting: Option<bool>,
    mixed: bool,
    dictionary_default: bool,
}

impl Selection {
    fn read(editor: &Editor) -> Self {
        let mut seen = BTreeSet::new();
        let mut visible = false;
        let mut first = None;
        let mut mixed = false;
        let mut dictionary_default = false;
        let project = &editor.project;
        let groups = if editor.group_focus { editor.selected_groups.clone() } else { BTreeSet::new() };
        for (track, reference, note) in editor.pronunciation_selection() {
            if !seen.insert(note.id) && groups.is_empty() { continue }
            let model = project.note_advanced_language(track, reference, note);
            let setting = if let Some(id) = model {
                dictionary_default |= project.dictionary_for(track, reference).is_some_and(|d| d.apply_suggested_singing);
                let word = crate::synthesis::score::dictionary_spelling(&note.lyrics);
                crate::model::advanced_note_options(&note.attributes, id, word).1
            } else {
                note.attributes.get("advancedDictionarySinging").and_then(|v| v.as_bool())
            };
            visible |= model.is_some() || setting.is_some();
            mixed |= first.is_some_and(|value| value != setting);
            first.get_or_insert(setting);
            if groups.is_empty() && seen.len() == editor.selected.len() { break }
        }
        Self {
            revision: editor.revision, reference: editor.reference, track: editor.track,
            notes: editor.selected.clone(), groups, count: seen.len(), visible,
            setting: first.flatten(), mixed, dictionary_default,
        }
    }
}

pub(in crate::ui::panels::note) fn selection_controls(app: &mut App, ui: &mut Ui) {
    if app.editor.selected.is_empty() && !(app.editor.group_focus && !app.editor.selected_groups.is_empty()) { return }
    let key = ui.make_persistent_id(("singing-adjustments", app.editor.instance));
    let selected = ui.data_mut(|d| d.get_temp::<Arc<Selection>>(key)).filter(|s| {
        s.revision == app.editor.revision && s.track == app.editor.track
            && s.reference == app.editor.reference && s.notes == app.editor.selected
            && if app.editor.group_focus { s.groups == app.editor.selected_groups } else { s.groups.is_empty() }
    }).unwrap_or_else(|| {
        let value = Arc::new(Selection::read(&app.editor));
        ui.data_mut(|d| d.insert_temp(key, value.clone()));
        value
    });
    if !selected.visible { return }
    crate::ui::panels::controls::section(ui, t("Singing adjustments"), |ui| {
        if !selected.groups.is_empty() {
            ui.weak(crate::lformat!("Notes in selected groups: {}", selected.count));
        }
        let auto = if !app.preferences.auto_pronunciation_adjustments && selected.dictionary_default {
            t("Automatic").to_owned()
        } else {
            format!("{} ({})", t("Automatic"), t(if app.preferences.auto_pronunciation_adjustments { "On" } else { "关闭" }))
        };
        let modes = [(None, auto.as_str()), (Some(true), t("On")), (Some(false), t("关闭"))];
        let buttons = modes.map(|(value, label)| (label, !selected.mixed && selected.setting == value, None));
        let response = ui.add_enabled_ui(editable(app, ui), |ui| segments(ui, "singing", &buttons)).inner;
        if let Some(index) = response {
            app.commit_lyric();
            app.editor.set_selected_pronunciation_adjustments(modes[index].0);
        }
        if selected.mixed { ui.weak(t("多个值")); }
    });
}
