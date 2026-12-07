use crate::{
    app::App,
    model::{EntityId, Note},
    ui::theme::*,
};
use eframe::egui::*;
use std::collections::{BTreeMap, BTreeSet};

mod dock;
mod rules;
mod shortcuts;
pub use dock::toolbar;
pub use shortcuts::{shortcut_labels, shortcuts};
use rules::{BUTTONS, TECHNIQUES, Technique, incompatible, matches_button};

fn title(name: &str) -> String {
    super::native_label(&format!("Articulation_{name}")).to_owned()
}

struct Selection {
    available: BTreeSet<String>,
    notes: BTreeMap<EntityId, Vec<String>>,
    joined: BTreeSet<EntityId>,
    editable: bool,
}

impl Selection {
    fn read(app: &App) -> Self {
        let available = super::current(app)
            .map(|e| e.articulations.iter().cloned().collect())
            .unwrap_or_default();
        let notes = app.editor.notes();
        let mut selected = BTreeMap::new();
        let mut joined = BTreeSet::new();
        for (idx, note) in notes.iter().enumerate() {
            if !app.editor.selected.contains(&note.id) {
                continue;
            }
            if notes
                .get(idx + 1)
                .is_some_and(|next| note.onset.checked_add(note.duration) == Some(next.onset))
            {
                joined.insert(note.id);
            }
            selected.insert(
                note.id,
                super::smart::articulations(app, app.editor.reference.unwrap_or(0), note),
            );
        }
        let editable = (!app.editor.is_editing()
            || matches!(app.gesture, Some(crate::ui::piano::Gesture::Create { .. })))
            && !selected.is_empty();
        Self {
            available,
            notes: selected,
            joined,
            editable,
        }
    }

    fn shown(&self, name: &str) -> bool {
        self.available.iter().any(|a| matches_button(name, a))
    }

    fn on(&self, name: &str) -> bool {
        !self.notes.is_empty()
            && self
                .notes
                .values()
                .all(|values| values.iter().any(|v| matches_button(name, v)))
    }

    fn allowed(&self, name: &str) -> bool {
        self.editable
            && (self.on(name)
                || ((name != "Slur" || !self.joined.is_empty())
                    && self
                        .notes
                        .values()
                        .flatten()
                        .all(|v| !incompatible(name, v))))
    }

    fn techniques(&self) -> impl Iterator<Item = &'static Technique> + '_ {
        TECHNIQUES.iter().filter(|tech| {
            tech.choices
                .iter()
                .any(|&choice| choice != tech.default && self.shown(choice))
        })
    }

    fn edit(&self, app: &mut App, change: impl Fn(EntityId, &mut Vec<String>)) {
        let apply = |note: &mut Note| {
            let Some(old) = self.notes.get(&note.id) else {
                return;
            };
            let mut values = old.clone();
            change(note.id, &mut values);
            if values != *old {
                note.attributes
                    .insert("articulations".into(), serde_json::json!(values));
                note.attributes
                    .insert("articulationsFixed".into(), true.into());
            }
        };
        if let Some(crate::ui::piano::Gesture::Create { id, .. }) = app.gesture {
            if let Some(note) = app.editor.group_mut().and_then(|group| group.notes.iter_mut().find(|note| note.id == id)) {
                apply(note);
            }
        } else {
            super::controls::edit_notes(app, crate::i18n::t("Articulation"), apply);
        }
    }

    fn toggle(&self, app: &mut App, name: &str) {
        if !self.allowed(name) {
            return;
        }
        let clearing = self.on(name);
        let add = match name {
            "Trill" if self.available.contains("Trill Minor") => "Trill Minor",
            "Trill" => "Trill Major",
            value => value,
        };
        self.edit(app, |id, articulations| {
            if !clearing && name == "Slur" && !self.joined.contains(&id) {
                return;
            }
            if !clearing && articulations.iter().any(|v| matches_button(name, v)) {
                return;
            }
            articulations.retain(|v| !matches_button(name, v));
            if !clearing {
                if name == "Fall" && !articulations.iter().any(|v| v == "Accent") {
                    articulations.push("Accent".into());
                }
                articulations.push(add.into());
            }
        });
    }

    fn technique(&self, app: &mut App, ui: &mut Ui, tech: &Technique, width: f32) {
        let mut picked = self.notes.values().map(|names| {
            tech.choices
                .iter()
                .copied()
                .find(|value| names.iter().any(|n| n.as_str() == *value))
                .unwrap_or(tech.default)
        });
        let initial = picked.next().unwrap_or(tech.default);
        let label = if picked.all(|v| v == initial) {
            Some(initial)
        } else {
            None
        };
        let mut choice = label;
        ui.add_enabled_ui(self.editable, |ui| {
            ComboBox::from_id_salt(tech.default)
                .width(width)
                .selected_text(
                    label
                        .map(title)
                        .unwrap_or_else(|| crate::i18n::t("(multiple values)").to_owned()),
                )
                .show_ui(ui, |ui| {
                    for &value in tech.choices {
                        if value != tech.default && !self.shown(value) {
                            continue;
                        }
                        let allowed = self
                            .notes
                            .values()
                            .flatten()
                            .filter(|v| !tech.choices.contains(&v.as_str()))
                            .all(|v| !incompatible(value, v));
                        ui.add_enabled_ui(allowed, |ui| {
                            ui.selectable_value(&mut choice, Some(value), title(value))
                        });
                    }
                });
        })
        .response
        .on_hover_text(super::native_label(tech.caption));
        if choice != label
            && let Some(value) = choice
        {
            self.edit(app, |_, names| {
                names.retain(|n| !tech.choices.contains(&n.as_str()));
                if value != tech.default {
                    names.push(value.into());
                }
            });
        }
    }

    fn interval(&self, app: &mut App, ui: &mut Ui) {
        if !self.shown("Trill") {
            return;
        }
        let major = self.on("Trill Major");
        let mut selected = major;
        ui.add_enabled_ui(self.editable && self.on("Trill"), |ui| {
            let label = |major| {
                super::native_label(if major {
                    "Articulation_major"
                } else {
                    "Articulation_minor"
                })
            };
            ComboBox::from_id_salt("instrument-trill-interval")
                .width(72.0)
                .selected_text(label(major))
                .show_ui(ui, |ui| {
                    for (value, id) in [(false, "Trill Minor"), (true, "Trill Major")] {
                        if self.available.contains(id) {
                            ui.selectable_value(&mut selected, value, label(value));
                        }
                    }
                });
        });
        if selected != major {
            self.edit(app, |_, notes| {
                for item in notes.iter_mut().filter(|v| matches_button("Trill", v)) {
                    *item = if selected {
                        "Trill Major"
                    } else {
                        "Trill Minor"
                    }
                    .into();
                }
            });
        }
    }
}

pub(super) fn techniques(app: &mut App, ui: &mut Ui) {
    let selection = Selection::read(app);
    if selection.techniques().next().is_none() {
        return;
    }
    super::section(ui, crate::i18n::t("Technique"), |ui| {
        for tech in selection.techniques() {
            ui.label(super::native_label(tech.caption));
            selection.technique(app, ui, tech, ui.available_width());
        }
    });
}

pub(super) fn panel(app: &mut App, ui: &mut Ui) {
    let selection = Selection::read(app);
    let accent = crate::ui::track_color::TrackColors::new(app.editor.current_track()).accent;
    for item in BUTTONS.iter().filter(|item| selection.shown(item.name)) {
        let enabled = selection.allowed(item.name);
        let selected = selection.on(item.name);
        let response = ui
            .add_enabled_ui(enabled, |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 54.), Sense::click());
                if selected || response.hovered() {
                    ui.painter().rect_filled(rect, 3, BUTTON());
                }
                let tint = if enabled {
                    accent
                } else {
                    accent.gamma_multiply(0.35)
                };
                item.icon.paint(
                    ui,
                    Rect::from_center_size(rect.left_center() + vec2(16., 0.), vec2(24., 24.)),
                    tint,
                );
                let left = rect.min + vec2(45., 8.);
                ui.painter().text(
                    left,
                    Align2::LEFT_TOP,
                    super::native_label(item.label),
                    FontId::proportional(13.),
                    if enabled { TEXT() } else { MUTED() },
                );
                if !item.description.is_empty() {
                    ui.painter().text(
                        left + vec2(0., 21.),
                        Align2::LEFT_TOP,
                        crate::i18n::t(item.description),
                        FontId::proportional(12.),
                        MUTED(),
                    );
                }
                response
            })
            .inner;
        if response.clicked() {
            selection.toggle(app, item.name);
        }
    }
    selection.interval(app, ui);
}

pub fn note_symbols(
    app: &App,
    reference: u64,
    ui: &Ui,
    note: &Note,
    rect: Rect,
    clip: Rect,
    color: Color32,
) {
    let active = super::smart::articulations(app, reference, note);
    let mut left = rect.left() + 3.;
    for button in BUTTONS {
        if !active.iter().any(|name| matches_button(button.name, name)) {
            continue;
        }
        if left + 14. >= rect.right() {
            break;
        }
        let symbol = Rect::from_min_size(pos2(left, rect.center().y - 7.), vec2(14., 14.));
        if clip.contains_rect(symbol) {
            button.icon.paint(ui, symbol, color);
        }
        left += 16.;
    }
}
