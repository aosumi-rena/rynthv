use super::Selection;
use crate::app::App;
use eframe::egui::{Context, Event, Key, Modifiers};

const BINDINGS: &[(Key, Modifiers, &str, &str)] = &[
    (Key::S, Modifiers::NONE, "Staccato", "S"),
    (Key::T, Modifiers::NONE, "Tenuto", "T"),
    (Key::A, Modifiers::NONE, "Accent", "A"),
    (Key::S, Modifiers::SHIFT, "Slur", "Shift+S"),
    (Key::P, Modifiers::NONE, "Portamento", "P"),
    (Key::M, Modifiers::NONE, "Tremolo", "M"),
    (Key::B, Modifiers::NONE, "Breath", "B"),
    (Key::H, Modifiers::NONE, "Harmonics", "H"),
    (Key::C, Modifiers::NONE, "Scoop", "C"),
    (Key::D, Modifiers::NONE, "Doit", "D"),
    (Key::F, Modifiers::NONE, "Fall", "F"),
    (Key::G, Modifiers::NONE, "Stopped", "G"),
    (Key::R, Modifiers::NONE, "Trill", "R"),
];

pub fn shortcut_labels() -> impl Iterator<Item = (String, &'static str)> {
    BINDINGS.iter().map(|&(_, _, name, binding)| (super::title(name), binding))
}

pub fn shortcuts(app: &mut App, ctx: &Context) -> bool {
    if !app.editor.current_track().is_instrument() {
        return false;
    }
    let recording = ctx.input_mut(|input| {
        let recording = input.events.iter().any(|event| matches!(event, Event::Text(text) if text == "*"));
        if recording {
            input.events.retain(|event| !matches!(event, Event::Text(text) if text == "*"));
        }
        recording
    });
    if recording {
        app.toggle_midi_recording();
        return true;
    }
    if app.recording.active() {
        return ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::R));
    }
    let chosen = ctx.input_mut(|input| {
        let chosen = input.events.iter().find_map(|event| match event {
            Event::Key { key, modifiers, pressed: true, repeat: false, .. } =>
                BINDINGS.iter().find(|(bound, required, _, _)| key == bound && modifiers.matches_exact(*required))
                    .map(|&(key, modifiers, name, _)| (key, modifiers, name)),
            _ => None,
        });
        if let Some((key, modifiers, _)) = chosen { input.consume_key(modifiers, key); }
        chosen
    });
    if let Some((_, _, name)) = chosen {
        let selection = Selection::read(app);
        if selection.shown(name) { selection.toggle(app, name); }
        true
    } else {
        false
    }
}
