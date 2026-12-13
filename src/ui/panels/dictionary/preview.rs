use super::{App, Job, Ui, advanced_dictionary, message, poll, start, t};
use crate::synthesis::{
    advanced_dictionary::ReadingPreview,
    plan::{OwnerId, OwnerInput},
    score::dictionary_spelling,
};
use eframe::egui::ComboBox;
use std::sync::Arc;

#[derive(Clone, PartialEq)]
struct Query {
    resources: u64,
    model: String,
    word: String,
    voice: Option<String>,
    reading: Option<String>,
    singing: bool,
}

#[derive(Clone, Default)]
pub(super) struct State {
    key: Option<Query>,
    job: Option<Job<ReadingPreview>>,
    result: Option<Result<Arc<ReadingPreview>, String>>,
    checked: Option<(Arc<OwnerInput>, u64, bool)>,
}

impl State {
    pub(super) fn show(
        &mut self,
        app: &App,
        ui: &mut Ui,
        id: &str,
    ) -> Option<(u64, String, Option<String>, Option<bool>)> {
        if app.editor.selected.len() > 1 || (app.editor.group_focus && !app.editor.selected_groups.is_empty()) {
            ui.weak(t("Select one note to inspect its pronunciation."));
            return None;
        }
        let group = app.editor.group()?;
        let Some(note) = group
            .notes
            .iter()
            .find(|n| app.editor.selected.contains(&n.id))
        else {
            ui.weak(t("Select a note to inspect its pronunciation."));
            return None;
        };
        let track = app.editor.current_track();
        let reference = app.editor.active_ref().unwrap_or(&track.main_ref);
        if app
            .editor
            .project
            .note_advanced_language(track, reference, note)
            != Some(id)
        {
            ui.weak(t("Select a note using this language."));
            return None;
        }
        let voice = app
            .synthesis
            .resolve_voice(track, reference)
            .ok()
            .flatten()
            .map(|v| format!("{}@{}", v.database_id, v.revision));
        let word = dictionary_spelling(&note.lyrics);
        let resource = app.synthesis.library.dictionary_model(id);
        let group_model = crate::model::reference_advanced_language(track,reference);
        let dict = app
            .editor
            .project
            .dictionary_for(track, reference)
            .filter(|d| resource.is_some_and(|r| r.matches_dictionary(d))
                && group_model.and_then(|id| app.synthesis.library.dictionary_model(id))
                    .is_some_and(|r| r.matches_dictionary(d)));
        let (note_reading, note_singing) =
            crate::model::advanced_note_options(&note.attributes, id, word);
        let inherited = dict.and_then(|d| d.readings.get(word)).map(String::as_str);
        let chosen = note_reading.or(inherited).map(str::to_owned);
        let inherited_singing = app.preferences.auto_pronunciation_adjustments || dict.is_some_and(|d| d.apply_suggested_singing);
        let apply_suggested_singing = note_singing.unwrap_or(inherited_singing);
        let key = Query {
            resources: app.synthesis.library.dictionary_revision,
            model: id.into(),
            word: word.into(),
            voice,
            reading: chosen.clone(),
            singing: apply_suggested_singing,
        };
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key.clone());
            self.checked = None;
            self.result = None;
            self.job = match start(ui.ctx(), move || {
                let model = advanced_dictionary::registered(&key.model)?;
                Ok(model.preview_reading(
                    &key.word,
                    key.reading.as_deref(),
                    key.voice.as_deref(),
                    key.singing,
                ))
            }) {
                Ok(job) => Some(job),
                Err(err) => {
                    self.result = Some(Err(err));
                    None
                }
            };
        }
        if let Some(result) = self.job.as_ref().and_then(poll) {
            self.result = Some(result.map(Arc::new));
            self.job = None;
        }
        ui.strong(&note.lyrics);
        let mut selected = note_reading.map(str::to_owned);
        if let Some(Ok(preview)) = &self.result
            && (preview.choices.len() > 1 || chosen.is_some())
        {
            ComboBox::from_id_salt("dictionary-word-reading")
                .width(ui.available_width())
                .selected_text(if let Some(selected) = &chosen {
                    preview
                        .choices
                        .iter()
                        .find(|(id, _)| id == selected)
                        .map_or(t("Choose a pronunciation…"), |(_, label)| label.as_str())
                        .to_owned()
                } else {
                    preview.choices.first().map_or_else(
                        || t("Choose a pronunciation…").to_owned(),
                        |(_, label)| format!("{} · {label}", t("默认")),
                    )
                })
                .show_ui(ui, |ui| {
                    if note_reading.is_some() {
                        ui.selectable_value(&mut selected, None, t("Clear pronunciation choice"));
                    }
                    for (id, label) in &preview.choices {
                        ui.selectable_value(&mut selected, Some(id.clone()), label.as_str());
                    }
                });
        }
        match &self.result {
            Some(Ok(preview)) => match &preview.guidance {
                Ok(syllables) => {
                    for s in syllables {
                        let mut summary = s.ipa.clone();
                        if let Some(value) = &s.tone {
                            summary.push_str(" · ");
                            if let Some(label) = s.tone_label {
                                summary.push_str(t(label));
                                summary.push(' ');
                                summary
                                    .push_str(value.strip_prefix(['L', 'D', 'C']).unwrap_or(value));
                            } else {
                                summary.push_str(value);
                            }
                        }
                        if let Some(accent) = &s.accent {
                            summary.push_str(" · ");
                            summary.push_str(t("Pitch accent"));
                            summary.push(' ');
                            summary.push_str(accent);
                        }
                        ui.label(summary);
                        if let Some(label) = s.reference {
                            let suggestion = !s.timing_eligible && !s.pitch_eligible;
                            let desc = if suggestion {
                                format!("{} · {}", t(label), t("Suggestion only"))
                            } else {
                                t(label).into()
                            };
                            let response = ui.weak(desc);
                            if let Some(source) = &s.source {
                                response.on_hover_text(source);
                            }
                        }
                        if s.timing_eligible || s.pitch_eligible {
                            let available = [(s.timing_eligible, t("时值")), (s.pitch_eligible, t("音高"))]
                                .into_iter().filter_map(|(enabled, label)| enabled.then_some(label)).collect::<Vec<_>>();
                            ui.weak(format!("{} · {}", t("Eligible adjustments"), available.join(" / ")));
                        }
                        if let Some([onset, end]) = s.boundaries {
                            ui.weak(format!(
                                "{}  {:.0}% – {:.0}%",
                                t("Vowel span"),
                                onset * 100.0,
                                end * 100.0
                            ));
                        }
                        if let Some(pitch) = s.f0_cents {
                            let cents = pitch.map(|v| format!("{v:+.0}")).join(" / ");
                            ui.weak(format!("F0  {cents} ct"));
                        }
                    }
                }
                Err(reason) => {
                    ui.weak(message(reason));
                }
            },
            Some(Err(reason)) => {
                ui.weak(message(reason));
            }
            None => {
                ui.spinner();
            }
        }
        for snapshot in app.synthesis.phonemes(OwnerId::new(reference.id)) {
            if snapshot.input.voice.auto_pronunciation_adjustments != app.preferences.auto_pronunciation_adjustments {
                continue;
            }
            if !snapshot.input.notes.iter().any(|n| n.id == note.id) {
                continue;
            }
            let revision = app.editor.revision;
            if self
                .checked
                .as_ref()
                .is_none_or(|(old, rev, _)| *rev != revision || !Arc::ptr_eq(old, &snapshot.input))
            {
                self.checked = Some((
                    snapshot.input.clone(),
                    revision,
                    snapshot
                        .input
                        .matches_project(&app.editor.project, track, reference, group),
                ));
            }
            if self.checked.as_ref().is_none_or(|(_, _, valid)| !valid) {
                continue;
            }
            let mut phones = snapshot.phones.for_note(note.id).peekable();
            if phones.peek().is_none() {
                continue;
            }
            ui.weak(t("Rendered phones"));
            for phone in phones {
                let duration = (phone.end_seconds - phone.start_seconds) * 1000.0;
                let mut label = format!("{} [{}] · {duration:.0} ms", crate::ui::phoneme_text::label(&phone.token), phone.language);
                if phone.dictionary_fallback {
                    label.push_str(" · ");
                    label.push_str(t("Voice pronunciation"));
                }
                if phone.dictionary_selected {
                    label.push_str(" · RNNI");
                }
                if phone.dictionary_timing {
                    label.push_str(" · ");
                    label.push_str(t("Timing applied"));
                }
                if phone.dictionary_pitch {
                    label.push_str(" · ");
                    label.push_str(t("Pitch applied"));
                }
                ui.label(label);
            }
        }
        (selected.as_deref() != note_reading).then(|| (note.id, word.into(), selected, note_singing))
    }
}
