mod rap;

use super::{Editor, SelectionState};
use crate::model::{EntityId, Note, NoteMode, NotePerformance};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PerformanceParameter {
    Expression,
    Vibrato,
    Manual(&'static str),
    RapTone,
    RapIntonation,
    ChoirOnset,
    ChoirTail,
    ChoirPitch,
}

pub struct PerformanceSelection {
    pub mode: Option<NoteMode>,
    pub manual_pitch: Option<bool>,
    pub expression_x: Option<f64>,
    pub expression_y: Option<f64>,
    pub vibrato: Option<f64>,
    pub choir_spread: [Option<f64>; 3],

    pub r_tone: Option<Option<f32>>,
    pub r_intonation: Option<Option<f32>>,

    pub accent: Option<String>,
}

pub(super) struct PerformanceEdit {
    parameter: PerformanceParameter,
    selection: SelectionState,
    group: String,
    notes: BTreeSet<EntityId>,
}

impl Editor {
    pub fn performance_selection(&self) -> Result<Option<PerformanceSelection>, String> {
        let notes = self.performance_notes();
        let values = notes
            .iter()
            .map(|note| NotePerformance::from_note(note))
            .collect::<Result<Vec<_>, _>>()?;
        let Some(first) = values.first() else {
            return Ok(None);
        };
        let project_manual = self.project.extra.get("instantModeEnabled").and_then(serde_json::Value::as_bool) == Some(false);
        let manual = |note: &Note| note.extra.get("instantMode").and_then(serde_json::Value::as_bool).map_or(project_manual, |v| !v);
        let first_manual = manual(notes[0]);
        Ok(Some(PerformanceSelection {
            manual_pitch: notes.iter().all(|n| manual(n) == first_manual).then_some(first_manual),
            mode: values
                .iter()
                .all(|value| value.mode == first.mode)
                .then_some(first.mode),
            expression_x: common_value(&values, |value| value.expression_x),
            expression_y: common_value(&values, |value| value.expression_y),
            vibrato: common_value(&values, |value| value.vibrato),
            choir_spread: [
                common_value(&values, |v| f64::from(v.choir_onset)),
                common_value(&values, |v| f64::from(v.choir_tail)),
                common_value(&values, |v| f64::from(v.choir_pitch)),
            ],
            r_tone: common_optional(&values, |value| value.r_tone),
            r_intonation: common_optional(&values, |value| value.r_intonation),
            accent: rap::common_accent(&notes),
        }))
    }

    pub fn manual_pitch_selection(&self) -> [(Option<f64>, f64); 11] {
        let notes = self.performance_notes();
        let group = self.active_ref().and_then(|r| r.extra.get("voice"));
        let track = self.current_track().main_ref.extra.get("voice");
        crate::model::MANUAL_PITCH_CONTROLS.map(|control| {
            let read = |value: &serde_json::Value| value.as_f64().filter(|v| v.is_finite());
            let inherited = if control.supports_voice_default() {
                [group, track].into_iter().flatten().find_map(|v| v.get(control.key).and_then(read)).unwrap_or(control.initial)
            } else { control.initial };
            let mut values = notes.iter().map(|n| n.attributes.get(control.key).and_then(read).unwrap_or(inherited));
            let first = values.next();
            (first.filter(|v| values.all(|value| value == *v)), inherited)
        })
    }

    pub fn update_manual_pitch(&mut self, key: &'static str, value: Option<f64>) -> bool {
        self.update_performance(PerformanceParameter::Manual(key), |note| {
            if let Some(value) = value {
                note.attributes.insert(key.into(), value.into());
            } else {
                note.attributes.remove(key);
            }
        })
    }

    pub fn set_note_mode(&mut self, mode: NoteMode, manual_pitch: Option<bool>) -> bool {
        if self.is_editing() {
            return false;
        }
        let Some(group) = self
            .active_ref()
            .map(|reference| reference.group_id.clone())
        else {
            return false;
        };
        let notes: BTreeSet<_> = self
            .performance_notes()
            .iter()
            .map(|note| note.id)
            .collect();
        if notes.is_empty() {
            return false;
        }
        self.begin("切换音符模式");
        if let Some(group) = self.project.group_mut(&group) {
            for note in &mut group.notes {
                if notes.contains(&note.id) {
                    note.musical_type = mode.id().into();
                    if let Some(manual) = manual_pitch {
                        note.extra.insert("instantMode".into(), (!manual).into());
                    }
                }
            }
        }
        self.finish();
        true
    }

    pub fn begin_performance_edit(&mut self, parameter: PerformanceParameter) -> bool {
        if self.is_editing() {
            return false;
        }
        let Some(group) = self
            .active_ref()
            .map(|reference| reference.group_id.clone())
        else {
            return false;
        };
        let notes = self
            .performance_notes()
            .iter()
            .map(|note| note.id)
            .collect::<BTreeSet<_>>();
        if notes.is_empty() || self.performance_selection().is_err() {
            return false;
        }
        self.begin(match parameter {
            PerformanceParameter::Expression => "调整音符演绎",
            PerformanceParameter::Vibrato => "调整颤音调制",
            PerformanceParameter::Manual(_) => "Manual",
            PerformanceParameter::RapTone => "调整说唱音调",
            PerformanceParameter::RapIntonation => "调整说唱语调",
            PerformanceParameter::ChoirOnset => "调整合唱音符开头扩散",
            PerformanceParameter::ChoirTail => "调整合唱乐句结尾扩散",
            PerformanceParameter::ChoirPitch => "调整合唱音高扩散",
        });
        self.performance_edit = Some(PerformanceEdit {
            parameter,
            selection: self.selection(),
            group,
            notes,
        });
        true
    }

    pub fn update_performance_expression(&mut self, x: f64, y: f64) -> bool {
        if !NotePerformance::valid_expression(x, y) {
            return false;
        }
        self.update_performance(PerformanceParameter::Expression, |note| {
            NotePerformance::write_expression(note, x, y);
        })
    }

    pub fn update_performance_vibrato(&mut self, value: f64) -> bool {
        if !NotePerformance::valid_vibrato(value) {
            return false;
        }
        self.update_performance(PerformanceParameter::Vibrato, |note| {
            NotePerformance::write_vibrato(note, value);
        })
    }

    pub fn has_performance_edit(&self) -> bool {
        self.performance_edit.is_some()
    }

    pub fn update_choir_spread(&mut self, parameter: PerformanceParameter, value: f64) -> bool {
        if !value.is_finite() || !(0.0..=2.0).contains(&value) { return false; }
        let key = match parameter {
            PerformanceParameter::ChoirOnset => "cTimeDispersion",
            PerformanceParameter::ChoirTail => "cPhraseTailDispersion",
            PerformanceParameter::ChoirPitch => "cPitchDispersion",
            _ => return false,
        };
        self.update_performance(parameter, |note| NotePerformance::write_choir_spread(note, key, value as f32))
    }

    pub fn performance_edit_matches_selection(&self) -> bool {
        self.performance_edit.as_ref().is_some_and(|edit| {
            self.is_editing()
                && self.track == edit.selection.track
                && self.reference == edit.selection.reference
                && self.selected == edit.selection.notes
                && self
                    .active_ref()
                    .is_some_and(|reference| reference.group_id == edit.group)
                && self.project.group(&edit.group).is_some_and(|group| {
                    group
                        .notes
                        .iter()
                        .filter(|note| edit.notes.contains(&note.id))
                        .count()
                        == edit.notes.len()
                })
        })
    }

    pub fn finish_performance_edit(&mut self) {
        if self.has_performance_edit() {
            self.finish();
        }
    }

    pub fn cancel_performance_edit(&mut self) {
        if self.has_performance_edit() {
            self.cancel();
        }
    }

    fn performance_notes(&self) -> Vec<&Note> {
        let Some(reference) = self.active_ref() else {
            return Vec::new();
        };
        self.notes()
            .iter()
            .filter(|note| self.selected.contains(&note.id) && reference.note_range(note).is_some())
            .collect()
    }

    fn update_performance(
        &mut self,
        parameter: PerformanceParameter,
        mut update: impl FnMut(&mut Note),
    ) -> bool {
        if !self.performance_edit_matches_selection() {
            self.finish_performance_edit();
            return false;
        }
        let edit = self.performance_edit.as_ref().unwrap();
        if edit.parameter != parameter {
            return false;
        }
        if let Some(group) = self.project.group_mut(&edit.group) {
            for note in &mut group.notes {
                if edit.notes.contains(&note.id) {
                    update(note);
                }
            }
        }
        true
    }
}

fn common_value(
    values: &[NotePerformance],
    value: impl Fn(&NotePerformance) -> f64,
) -> Option<f64> {
    let first = value(&values[0]);
    values
        .iter()
        .all(|item| (value(item) - first).abs() < 1e-6)
        .then_some(first)
}

fn common_optional(
    values: &[NotePerformance],
    value: impl Fn(&NotePerformance) -> Option<f32>,
) -> Option<Option<f32>> {
    let first = value(&values[0]);
    values
        .iter()
        .all(|item| value(item) == first)
        .then_some(first)
}
