use super::{Runtime, playback};
use crate::midi::recording::Event;

impl Runtime {
    pub fn midi_inputs() -> Result<Vec<String>, String> {
        playback::midi::ports()
    }

    pub fn set_midi_input(&mut self, port: &str) -> Result<(), String> {
        self.playback.set_midi_input(port)
    }

    pub fn midi_notes(&self) -> [u64; 2] {
        self.playback.midi_notes()
    }

    pub fn take_midi_events(&self) -> Vec<Event> {
        self.playback.take_midi_events()
    }

    pub fn start_midi_recording(&self) -> Result<(), String> {
        self.playback.start_midi_recording()
    }

    pub fn stop_midi_recording(&self) {
        self.playback.stop_midi_recording();
    }
}
