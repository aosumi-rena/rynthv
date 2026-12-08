use crate::{
    app::App,
    ui::instruments::bindings::{ACTIONS, Binding},
};
use eframe::egui::*;

#[derive(Clone, Default)]
struct Capture {
    action: Option<String>,
    error: Option<String>,
}

pub(super) fn cancel(ctx: &Context) {
    ctx.data_mut(|data| data.remove::<Capture>(Id::new("instrument-shortcut-capture")));
}

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    super::widgets::section(ui, crate::i18n::t("Articulation"));
    let id = Id::new("instrument-shortcut-capture");
    let mut capture = ui
        .ctx()
        .data_mut(|data| data.get_temp::<Capture>(id).unwrap_or_default());
    if let Some(action) = capture.action.clone() {
        let event = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat: false,
                    ..
                } => {
                    Binding::from_event(*key, *modifiers).map(|binding| (*key, *modifiers, binding))
                }
                _ => None,
            })
        });
        if let Some((key, modifiers, binding)) = event {
            ui.ctx().input_mut(|input| {
                input.consume_key(modifiers, key);
            });
            capture.error = None;
            if key == Key::Escape {
                capture.action = None;
            } else if matches!(key, Key::Backspace | Key::Delete) {
                app.preferences.instrument_shortcuts.0.insert(action, None);
                capture.action = None;
            } else {
                if let Some(owner) = app
                    .preferences
                    .instrument_shortcuts
                    .conflict(&action, &binding)
                {
                    capture.error = Some(crate::lformat!(
                        "This key combination is already assigned to \"{owner}\""
                    ));
                } else {
                    app.preferences
                        .instrument_shortcuts
                        .0
                        .insert(action, Some(binding));
                    capture.action = None;
                }
            }
        }
    }
    for &(action, _) in ACTIONS {
        ui.push_id(action, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(28.0);
                ui.label(super::super::instruments::articulation::title(action));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button(crate::i18n::t("重置")).clicked() {
                        let default =
                            crate::ui::instruments::bindings::Bindings::default().get(action);
                        if let Some(owner) = default.as_ref().and_then(|binding| {
                            app.preferences
                                .instrument_shortcuts
                                .conflict(action, binding)
                        }) {
                            capture = Capture {
                                action: Some(action.into()),
                                error: Some(crate::lformat!(
                                    "This key combination is already assigned to \"{owner}\""
                                )),
                            };
                        } else {
                            app.preferences.instrument_shortcuts.0.remove(action);
                            capture = Capture::default();
                        }
                    }
                    let waiting = capture.action.as_deref() == Some(action);
                    let text = if waiting {
                        "…".into()
                    } else {
                        app.preferences
                            .instrument_shortcuts
                            .get(action)
                            .map(|binding| binding.label())
                            .unwrap_or_else(|| "—".into())
                    };
                    if ui
                        .add_sized(
                            vec2(122.0, 26.0),
                            Button::new(crate::ui::chrome::shortcut_text(&text)).selected(waiting),
                        )
                        .clicked()
                    {
                        capture = Capture {
                            action: Some(action.into()),
                            error: None,
                        };
                    }
                });
            });
            if capture.action.as_deref() == Some(action)
                && let Some(error) = &capture.error
            {
                ui.label(RichText::new(error).color(crate::ui::theme::MUTED()));
            }
        });
    }
    ui.ctx().data_mut(|data| data.insert_temp(id, capture));
}
