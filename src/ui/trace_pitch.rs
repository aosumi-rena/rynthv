use super::{piano, prompt, theme};
use crate::{
    app::App,
    model::{EntityId, PitchControl},
    synthesis::{settings::VoiceSelection, voice::VoiceFamily},
};
use eframe::egui::*;
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

pub struct Dialog {
    project: EntityId,
    reference: EntityId,
    revision: u64,
    selection: BTreeSet<EntityId>,
    voice: Option<VoiceSelection>,
    instrument: Option<crate::model::InstrumentSelection>,
    sensitivity: f64,
    poll: Option<Instant>,
}

pub fn available(app: &App) -> bool {
    !app.editor.is_editing()
        && !app.editor.current_track().is_instrumental()
        && app.editor.active_ref().is_some_and(|reference| {
            !reference.mute
                && app.editor.notes().iter().any(|n| {
                    app.editor.selected.contains(&n.id)
                        && !n.muted()
                        && reference.note_range(n).is_some()
                })
        })
        && (app.editor.current_track().is_instrument() || app
            .voice_selection()
            .and_then(|key| app.synthesis.library.entry(&key).and_then(|e| e.family))
            == Some(VoiceFamily::Sv2))
}

pub fn open(app: &mut App) {
    app.commit_lyric();
    if !available(app) {
        return;
    }
    app.trace_pitch = Some(Dialog {
        project: app.editor.instance,
        reference: app.editor.active_ref().unwrap().id,
        revision: app.editor.revision,
        selection: app.editor.selected.clone(),
        voice: app.voice_selection(),
        instrument: app.synthesis.instruments.for_track(app.editor.current_track()).map(|entry|entry.selection.clone()),
        sensitivity: 0.5,
        poll: None,
    });
}

pub fn show(app: &mut App, ctx: &Context) {
    let Some(mut dialog) = app.trace_pitch.take() else {
        return;
    };
    if app.editor.instance != dialog.project
        || app.editor.revision != dialog.revision
        || app.editor.reference != Some(dialog.reference)
        || app.editor.selected != dialog.selection
        || app.voice_selection() != dialog.voice
        || app.synthesis.instruments.for_track(app.editor.current_track()).map(|entry|entry.selection.clone()) != dialog.instrument
        || !available(app)
    {
        return;
    }
    let mut cancel = false;
    let response = Modal::new(Id::new("trace-pitch"))
        .frame(prompt::form_frame())
        .show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label(
                RichText::new(crate::i18n::t("Trace Pitch into Control Points"))
                    .font(theme::section_title_font()),
            );
            ui.add_space(8.0);
            if dialog.poll.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(crate::i18n::t(if dialog.instrument.is_some() {
                        "Rendering Instrument"
                    } else {
                        "正在合成歌声"
                    }));
                });
            } else {
                ui.add(Slider::new(&mut dialog.sensitivity, 0.0..=1.0).show_value(false));
                ui.horizontal(|ui| {
                    ui.weak(crate::i18n::t("Fewer points"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.weak(crate::i18n::t("More points"));
                    });
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let enabled = dialog.poll.is_none();
                let accent = theme::accent(ui);
                if prompt::action_button(
                    ui,
                    Button::new(crate::i18n::t("确定")),
                    vec2(80., 28.),
                    enabled,
                    accent,
                )
                .clicked()
                {
                    dialog.poll = Some(Instant::now());
                }
                cancel = ui
                    .add_sized(vec2(80., 28.), Button::new(crate::i18n::t("取消")))
                    .clicked();
            });
        });
    if cancel
        || (response.is_top_modal
            && !response.any_popup_open
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)))
    {
        return;
    }
    if let Some(next) = dialog.poll {
        if Instant::now() >= next {
            let tolerance = 0.04 + 0.8 * (1.0 - dialog.sensitivity).powi(2);
            let rendering = if app.editor.current_track().is_instrument() {
                piano::trace_selection(app, tolerance)
            } else if let Some(error) =
                app.voice_error().or_else(|| app.synthesis.project_error())
            {
                Err(error.to_owned())
            } else if app
                .voice_selection()
                .is_some_and(|s| app.synthesis.needs_context_import(&s))
            {
                Err(crate::i18n::t("The selected notes have no rendered pitch curve yet").into())
            } else {
                piano::trace_selection(app, tolerance)
            };
            match rendering {
                Ok(Some(points)) => {
                    if points.is_empty() {
                        app.status = crate::i18n::t("No new pitch control points").into();
                    } else {
                        app.editor.begin("Trace Pitch into Control Points");
                        app.editor
                            .group_mut()
                            .unwrap()
                            .pitch_controls
                            .extend(points.into_iter().map(PitchControl::Point));
                        app.editor.finish();
                    }
                    return;
                }
                Err(error) => {
                    app.error = Some(error);
                    return;
                }
                Ok(None) if app.synthesis.is_busy() => {
                    dialog.poll = Some(Instant::now() + Duration::from_millis(200))
                }
                Ok(None) => {
                    app.status =
                        crate::i18n::t("The selected notes have no rendered pitch curve yet")
                            .into();
                    return;
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(200));
    }
    app.trace_pitch = Some(dialog);
}
