use super::widgets::{row, toggle};
use crate::{app::App, midi::recording::Quantization, synthesis::runtime::Runtime};
use eframe::egui::*;

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    midi_input(app, ui);
    row(ui, crate::i18n::t("Quantize Recorded Notes"), |ui| {
        let policy = &mut app.preferences.recording_quantization;
        ComboBox::from_id_salt("recording-timing")
            .selected_text(crate::i18n::t(policy.label()))
            .show_ui(ui, |ui| {
                for value in Quantization::ALL {
                    ui.selectable_value(policy, value, crate::i18n::t(value.label()));
                }
            });
    });
    toggle(
        ui,
        crate::i18n::t("Overwrite Existing Notes"),
        &mut app.preferences.recording_overwrite,
    );
}

pub(super) fn midi_input(app: &mut App, ui: &mut Ui) {
    let cache = ui.make_persistent_id("recording-midi-port-list");
    let current = &app.preferences.midi_input;
    let mut choice = None;
    row(ui, crate::i18n::t("MIDI Input Device"), |ui| {
        ui.add_enabled_ui(!app.recording.active(), |ui| {
            let none = crate::i18n::t("无");
            let label = if current.is_empty() {
                none
            } else {
                current.as_str()
            };
            ComboBox::from_id_salt("recording-midi-port")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    let ports = ui.data_mut(|d| {
                        d.get_temp_mut_or_insert_with(cache, Runtime::midi_inputs)
                            .clone()
                    });
                    if ui.selectable_label(current.is_empty(), none).clicked() {
                        choice = Some(String::new());
                    }
                    match ports {
                        Ok(names) => {
                            for name in names {
                                if ui.selectable_label(current == &name, &name).clicked() {
                                    choice = Some(name);
                                }
                            }
                        }
                        Err(error) => {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                    }
                    ui.separator();
                    if ui.button(crate::i18n::t("Refresh MIDI Devices")).clicked() {
                        ui.data_mut(|d| d.remove::<Result<Vec<String>, String>>(cache));
                        ui.ctx().request_repaint();
                    }
                });
        });
    });
    if let Some(name) = choice {
        match app.synthesis.set_midi_input(&name) {
            Ok(()) => app.preferences.midi_input = name,
            Err(error) => app.error = Some(error),
        }
    }
}
