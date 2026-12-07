use super::{Command, Snapshot};
use crate::{
    midi::recording::{Event, Message},
    synthesis::audio::PianoControl,
};
use midir::{MidiInput, MidiInputConnection};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::Sender,
    },
    time::Instant,
};

pub fn ports() -> Result<Vec<String>, String> {
    let midi = MidiInput::new("RynthV").map_err(|error| error.to_string())?;
    midi.ports()
        .iter()
        .map(|p| midi.port_name(p).map_err(|e| e.to_string()))
        .collect()
}

#[derive(Default)]
struct Inbox {
    armed: bool,
    events: Vec<Event>,
}

#[derive(Default)]
struct KeyState {
    keys: Vec<(u8, u8, bool)>,
    pedal: [bool; 16],
}

impl KeyState {
    fn apply(&mut self, message: Message) {
        match message {
            Message::NoteOn { channel, note, .. } => {
                self.keys.retain(|&(c, n, _)| (c, n) != (channel, note));
                self.keys.push((channel, note, true));
            }
            Message::NoteOff { channel, note } => {
                for (c, n, down) in &mut self.keys {
                    if (*c, *n) == (channel, note) {
                        *down = false;
                    }
                }
            }
            Message::Sustain { channel, down } => self.pedal[channel as usize] = down,
            Message::AllNotesOff { channel } => {
                self.keys.retain(|k| k.0 != channel);
                self.pedal[channel as usize] = false;
            }
        }
        self.keys
            .retain(|&(c, _, down)| down || self.pedal[c as usize]);
    }

    fn latest(&self) -> Option<u8> {
        self.keys.last().map(|k| k.1)
    }
}

pub(super) struct Connection {
    pub name: String,
    keys: Arc<Mutex<KeyState>>,
    input: Arc<Mutex<Inbox>>,
    _port: MidiInputConnection<()>,
}

impl Connection {
    pub fn held_note(&self) -> Option<u8> {
        self.keys.lock().ok()?.latest()
    }

    pub fn held_notes(&self) -> [u64; 2] {
        let mut held = [0; 2];
        if let Ok(keys) = self.keys.lock() {
            for &(_, n, _) in &keys.keys {
                held[usize::from(n / 64)] |= 1u64 << (n % 64);
            }
        }
        held
    }

    pub fn arm(&self) -> Result<(), String> {
        let mut input = self.input.lock().map_err(|_| "MIDI input unavailable")?;
        input.events.clear();
        input.armed = true;
        Ok(())
    }

    pub fn stop(&self) {
        if let Ok(mut input) = self.input.lock() {
            input.armed = false;
        }
    }

    pub fn drain(&self) -> Vec<Event> {
        self.input
            .lock()
            .map(|mut input| std::mem::take(&mut input.events))
            .unwrap_or_default()
    }

    pub(super) fn open(
        name: &str,
        piano: PianoControl,
        audio: Arc<Mutex<Snapshot>>,
        serial: Arc<AtomicU64>,
        output: Sender<Command>,
        ctx: eframe::egui::Context,
    ) -> Result<Self, String> {
        let driver = MidiInput::new("RynthV").map_err(|e| e.to_string())?;
        let port = driver
            .ports()
            .into_iter()
            .find(|p| driver.port_name(p).is_ok_and(|n| n == name))
            .ok_or_else(|| format!("MIDI input unavailable: {name}"))?;
        let keys = Arc::new(Mutex::new(KeyState::default()));
        let input = Arc::new(Mutex::new(Inbox::default()));
        let pressed = Arc::clone(&keys);
        let queue = Arc::clone(&input);
        let connection = driver
            .connect(
                &port,
                "RynthV",
                move |_, bytes, _| {
                    let Some(message) = Message::parse(bytes) else {
                        return;
                    };
                    let at = Instant::now();
                    if let Ok(mut inbox) = queue.lock()
                        && inbox.armed
                    {
                        let seconds = audio.lock().ok().and_then(|state| {
                            let ctl = state.control.as_ref()?;
                            (state.serial == serial.load(Ordering::Acquire)
                                && state.ready
                                && state.error.is_none()
                                && ctl.is_playing()
                                && !ctl.buffering())
                            .then(|| ctl.position_seconds())
                        });
                        inbox.events.push(Event {
                            at,
                            seconds,
                            message,
                        });
                    }
                    if let Ok(mut state) = pressed.lock() {
                        let prior = state.latest();
                        state.apply(message);
                        let next = state.latest();
                        if prior != next || matches!(message, Message::NoteOn { .. }) {
                            piano.set_note(next);
                            if next.is_some() {
                                let _ = output.send(Command::Audition);
                            }
                        }
                    }
                    ctx.request_repaint();
                },
                (),
            )
            .map_err(|error| error.to_string())?;
        Ok(Self {
            name: name.to_owned(),
            keys,
            input,
            _port: connection,
        })
    }
}
