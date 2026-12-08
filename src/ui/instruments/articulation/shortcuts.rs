use super::Selection;
use crate::app::App;
use eframe::egui::{Context, Event, Key, Modifiers};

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
                super::super::bindings::ACTIONS.iter().find(|(name,_)|app.preferences.instrument_shortcuts.get(name).is_some_and(|binding|binding.matches(*key,*modifiers)))
                    .map(|&(name,_)| (*key,*modifiers,name)),
            _ => None,
        });
        if let Some((key, modifiers, _)) = chosen { input.consume_key(modifiers, key); }
        chosen
    });
    if let Some((_, _, name)) = chosen {
        let selection = Selection::read(app);
        if name=="Clear" && selection.editable {
            super::super::controls::edit_notes(app,crate::i18n::t("Articulation"),|note| {
                note.attributes.remove("articulations");
                note.attributes.insert("articulationsFixed".into(),true.into());
            });
        } else if selection.shown(name) {selection.toggle(app,name);}
        true
    } else {
        false
    }
}
