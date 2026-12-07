use crate::app::App;
use eframe::egui::{Context, Event, Key, Modifiers};

#[derive(Clone, Copy)]
enum Action {
    Toggle,
    Record,
    Stop,
    End,
}

fn action(key: Key, modifiers: Modifiers) -> Option<Action> {
    match key {
        Key::Space if modifiers.matches_exact(Modifiers::COMMAND) => Some(Action::Stop),
        Key::Space if modifiers.matches_exact(Modifiers::NONE) => Some(Action::Toggle),
        Key::End if modifiers.matches_exact(Modifiers::COMMAND) => Some(Action::End),
        Key::R if modifiers.matches_exact(Modifiers::NONE) => Some(Action::Record),
        _ => None,
    }
}

pub fn shortcuts(app: &mut App, ctx: &Context) {
    if app.settings || app.project_conversion_open() || app.recording.has_dialog() || app.about || app.voice_manager || app.instrument_manager || app.pending.is_some() || app.error.is_some() || eframe::egui::Popup::is_any_open(ctx) || !ctx.input(|input| input.focused)
        || ctx.text_edit_focused() || app.lyric.is_some() || app.rocoflex.text_edit_focused(ctx)
    {
        return;
    }
    if crate::ui::instruments::articulation::shortcuts(app, ctx) {
        return;
    }
    let actions = ctx.input_mut(|input| {
        let mut actions = Vec::new();
        let mut space = false;
        input.events.retain(|event| {
            if let Event::Key { key, modifiers, pressed, repeat, .. } = event
                && let Some(action) = action(*key, *modifiers)
            {
                space |= *key == Key::Space;
                if *pressed && !*repeat {
                    actions.push(action);
                }
                return false;
            }
            true
        });
        if space {
            input.events.retain(|event| !matches!(event, Event::Text(text) if text == " "));
        }
        actions
    });
    for action in actions {
        match action {
            Action::Toggle => { app.stop_midi_recording(true); app.editor.transport.toggle(); }
            Action::Stop => { app.stop_midi_recording(true); app.editor.transport.stop(); }
            Action::Record => app.toggle_midi_recording(),
            Action::End => app.editor.transport.position = app.editor.project.end(),
        }
    }
}
