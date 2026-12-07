use crate::{app::App, i18n::t};
use eframe::egui::*;
use rynthv::audio_analysis::ExtractLanguage;

pub fn dialog(app: &mut App, ctx: &Context) {
    let Some(mut state) = app.extract_notes.take() else {
        return;
    };
    let running = state.result.is_some();
    let mut needs_language = false;
    let mut cancel = false;
    let mut submit = false;
    let modal = Modal::new(Id::new("extract-notes"))
        .frame(super::prompt::form_frame())
        .show(ctx, |ui| {
            ui.set_width(340.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new(t("Extract Notes from Audio")).font(super::theme::section_title_font()));
            ui.add_enabled_ui(!running, |ui| {
                if state.external {
                    let label = ui.label(t("Lyrics (optional)"));
                    ui.add(TextEdit::multiline(&mut state.lyrics).desired_width(f32::INFINITY).desired_rows(2)).labelled_by(label.id);
                    ui.checkbox(&mut state.snap, t("Snap nearby note boundaries to 1/32 beat"));
                } else {
                    let label = ui.label(t("Note Detection Sensitivity"));
                    ui.spacing_mut().slider_width = ui.available_width();
                    ui.add(Slider::new(&mut state.options.onset_sensitivity, 0..=100).show_value(false)).labelled_by(label.id);
                    ui.checkbox(&mut state.options.pitch_correction, t("Round pitch to the nearest semitone"));
                    ui.checkbox(&mut state.options.enable_lyrics, t("Phonetic lyrics transcription"));
                    ui.checkbox(&mut state.options.transfer_pitch, t("Transfer pitch onto converted notes"));
                }
                if !state.external || !state.lyrics.trim().is_empty() {
                    let label = ui.label(t("Language"));
                    needs_language = state.external && state.options.language == ExtractLanguage::Auto;
                    ComboBox::from_id_salt("transcription-language")
                        .width(ui.available_width())
                        .selected_text(if needs_language { t("尚未指定") } else { t(state.options.language.label()) })
                        .show_ui(ui, |ui| {
                            for lang in ExtractLanguage::CHOICES {
                                if !state.external || lang != ExtractLanguage::Auto {
                                    ui.selectable_value(&mut state.options.language, lang, t(lang.label()));
                                }
                            }
                        }).response.labelled_by(label.id);
                }
                if !state.external {
                    ui.checkbox(&mut state.options.multithreaded, t("Multithreaded analysis"));
                    if app.preferences.audio_score_model.is_none() {
                        super::settings::model_field(ui, "audio2score.dnni", &mut app.preferences.audio_score_model);
                    }
                }
                let mut tracks = app.editor.project.tracks.iter()
                    .filter(|track| !track.is_instrument() && !track.is_instrumental()).peekable();
                if tracks.peek().is_some() {
                    let label = ui.label(t("Destination track"));
                    let destination = tracks.clone().find(|track| Some(track.id) == state.destination);
                    ComboBox::from_id_salt("transcription-destination")
                        .width(ui.available_width())
                        .selected_text(destination.map_or(t("New voice track"), |track| track.name.as_str()))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut state.destination, None, t("New voice track"));
                            for track in tracks {
                                ui.selectable_value(&mut state.destination, Some(track.id), &track.name);
                            }
                        }).response.labelled_by(label.id);
                }
            });
            if needs_language && state.error.is_none() {
                ui.weak(t("Choose a language for the lyrics."));
            }
            if let Some(err) = &state.error {
                ui.colored_label(Color32::LIGHT_RED, crate::i18n::message(err));
            }
            if running {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t("Extracting notes from audio..."));
                });
            }
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let size = vec2((ui.available_width() - ui.spacing().item_spacing.x) * 0.5, 28.0);
                let accent = super::theme::accent(ui);
                let confirm = Button::new(RichText::new(t("确定")).color(super::theme::CANVAS()));
                submit = super::prompt::action_button(ui, confirm, size, !running && !needs_language, accent).clicked();
                cancel = ui.add_sized(size, Button::new(t("取消"))).clicked();
            });
        });
    if modal.is_top_modal && !modal.any_popup_open {
        cancel |= ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    }
    if cancel {
        return;
    }
    app.extract_notes = Some(state);
    if submit {
        app.start_extraction(ctx);
    }
}
