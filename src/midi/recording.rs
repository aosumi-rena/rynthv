use crate::model::{Note, TimeAxis};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Instant};

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quantization {
    #[default]
    Ask,
    None,
    Grid,
    Smart,
}

impl Quantization {
    pub const ALL: [Self; 4] = [Self::Ask, Self::None, Self::Grid, Self::Smart];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ask => "Ask me what to do",
            Self::None => "Do not quantize",
            Self::Grid => "Snap recorded notes to the grid",
            Self::Smart => "Run Smart Quantization on recorded notes",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Message {
    NoteOn { channel: u8, note: u8, velocity: u8 },
    NoteOff { channel: u8, note: u8 },
    Sustain { channel: u8, down: bool },
    AllNotesOff { channel: u8 },
}

impl Message {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let &[status, key @ 0..=127, value @ 0..=127] = bytes else {
            return None;
        };
        let channel = status & 15;
        match (status >> 4, key, value) {
            (8, note, _) | (9, note, 0) => Some(Self::NoteOff { channel, note }),
            (9, note, velocity) => Some(Self::NoteOn {
                channel,
                note,
                velocity,
            }),
            (11, 64, n) => Some(Self::Sustain {
                channel,
                down: n >= 64,
            }),
            (11, 120 | 123, _) => Some(Self::AllNotesOff { channel }),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Event {
    pub at: Instant,
    pub seconds: Option<f64>,
    pub message: Message,
}

struct Playing {
    note: Note,
    key_down: bool,
}

pub struct Capture {
    time: TimeAxis,
    anchor: (Instant, f64),
    position: i64,
    loop_range: Option<(i64, i64)>,
    pedal: [bool; 16],
    playing: BTreeMap<(u8, u8), Playing>,
    complete: Vec<Note>,
}

impl Capture {
    pub fn new(
        time: TimeAxis,
        start: i64,
        loop_range: Option<(i64, i64)>,
        started: Instant,
    ) -> Self {
        Self {
            anchor: (started, time.seconds_at(start)),
            time,
            position: start,
            loop_range: loop_range.filter(|&(a, b)| a < b),
            pedal: [false; 16],
            playing: BTreeMap::new(),
            complete: Vec::new(),
        }
    }

    pub fn push(&mut self, event: Event) {
        self.advance_clock(event.at, event.seconds);
        match event.message {
            Message::NoteOn {
                channel,
                note,
                velocity,
            } => {
                self.release((channel, note));
                let mut recorded = Note::new(self.position, 1, i32::from(note));
                recorded
                    .extra
                    .insert("midiVelocity".into(), velocity.into());
                self.playing.insert(
                    (channel, note),
                    Playing {
                        note: recorded,
                        key_down: true,
                    },
                );
            }
            Message::NoteOff { channel, note } => {
                if self.pedal[usize::from(channel)] {
                    if let Some(playing) = self.playing.get_mut(&(channel, note)) {
                        playing.key_down = false;
                    }
                } else {
                    self.release((channel, note));
                }
            }
            Message::Sustain { channel, down } => {
                self.pedal[usize::from(channel)] = down;
                if !down {
                    self.release_channel(channel, false);
                }
            }
            Message::AllNotesOff { channel } => {
                self.pedal[usize::from(channel)] = false;
                self.release_channel(channel, true);
            }
        }
    }

    fn release(&mut self, key: (u8, u8)) {
        if let Some(mut playing) = self.playing.remove(&key) {
            playing.note.duration = (self.position - playing.note.onset).max(1);
            self.complete.push(playing.note);
        }
    }

    fn release_channel(&mut self, channel: u8, all: bool) {
        let keys: Vec<_> = self
            .playing
            .range((channel, 0)..=(channel, 127))
            .filter(|(_, voice)| all || !voice.key_down)
            .map(|(&key, _)| key)
            .collect();
        for key in keys {
            self.release(key);
        }
    }

    pub fn advance(&mut self, position: i64) {
        if let Some((_, end)) = self.loop_range
            && position < self.position
        {
            self.position = end;
            for (_, mut playing) in std::mem::take(&mut self.playing) {
                playing.note.duration = (end - playing.note.onset).max(1);
                self.complete.push(playing.note);
            }
        }
        self.position = position;
    }

    pub fn advance_clock(&mut self, at: Instant, seconds: Option<f64>) -> i64 {
        let (anchor_at, anchor_seconds) = self.anchor;
        let mut seconds = if let Some(audio) = seconds.filter(|s| s.is_finite()) {
            self.anchor = (at, audio);
            audio
        } else if at >= anchor_at {
            anchor_seconds + (at - anchor_at).as_secs_f64()
        } else {
            anchor_seconds - (anchor_at - at).as_secs_f64()
        };
        if let Some((start, end)) = self.loop_range {
            let begin = self.time.seconds_at(start);
            let limit = self.time.seconds_at(end);
            if seconds >= limit {
                seconds = begin + (seconds - begin).rem_euclid(limit - begin);
            }
        }
        let position = self.time.position_at(seconds);
        self.advance(if self.loop_range.is_some() {
            position
        } else {
            self.position.max(position)
        });
        self.position
    }

    pub fn preview(&self) -> impl Iterator<Item = (i64, i64, i32)> + '_ {
        self.complete
            .iter()
            .map(|n| (n.onset, n.duration, n.pitch))
            .chain(self.playing.values().map(|p| {
                (
                    p.note.onset,
                    (self.position - p.note.onset).max(1),
                    p.note.pitch,
                )
            }))
    }

    pub fn finish(mut self) -> Vec<Note> {
        for (_, mut playing) in self.playing {
            playing.note.duration = (self.position - playing.note.onset).max(1);
            self.complete.push(playing.note);
        }
        self.complete.sort_by_key(|n| (n.onset, n.pitch));
        self.complete
    }
}
