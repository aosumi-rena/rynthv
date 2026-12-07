use super::App;
use crate::{
    midi::recording::{Capture, Quantization},
    model::{EntityId, Note, ticks},
};
use std::time::Instant;

struct Destination {
    instance: EntityId,
    track: EntityId,
    reference: Option<EntityId>,
    start: i64,
    overwrite: bool,
    quantize: Quantization,
}

struct Take {
    target: Destination,
    end: i64,
    notes: Vec<Note>,
}

#[derive(Default)]
pub struct Recording {
    active: Option<(Destination, Capture)>,
    pending: Option<Take>,
}

impl Recording {
    pub fn active(&self) -> bool {
        self.active.is_some()
    }
    pub fn has_dialog(&self) -> bool {
        self.pending.is_some()
    }

    pub fn preview(&self, track: EntityId) -> impl Iterator<Item = (i64, i64, i32)> + '_ {
        self.active
            .iter()
            .filter(move |(target, _)| target.track == track)
            .flat_map(|(_, capture)| capture.preview())
    }
}

impl App {
    pub fn can_toggle_midi_recording(&self) -> bool {
        self.recording.active()
            || (!self.recording.has_dialog()
                && !self.editor.is_editing()
                && !self.editor.current_track().is_instrumental())
    }

    pub fn toggle_midi_recording(&mut self) {
        if self.recording.active() {
            self.stop_midi_recording(true);
            if self.editor.transport.playing {
                self.editor.transport.toggle();
            }
            return;
        }
        if self.recording.has_dialog()
            || self.editor.is_editing()
            || self.editor.current_track().is_instrumental()
        {
            return;
        }
        if let Err(error) = self
            .synthesis
            .set_midi_input(&self.preferences.midi_input)
            .and_then(|_| self.synthesis.start_midi_recording())
        {
            self.error = Some(error);
            return;
        }
        let transport = &mut self.editor.transport;
        if !transport.playing {
            transport.toggle();
        }
        let at = Instant::now();
        let start = transport.position;
        let range = transport
            .looping
            .then(|| (transport.loop_region.start(), transport.loop_region.end()));
        let time = &self.editor.project.time;
        self.synthesis
            .sync_transport(true, time.seconds_at(start), true);
        let capture = Capture::new(time.clone(), start, range, at);
        let target = Destination {
            instance: self.editor.instance,
            track: self.editor.track,
            reference: self.editor.group_at(start).or(self.editor.reference),
            start,
            overwrite: self.preferences.recording_overwrite,
            quantize: self.preferences.recording_quantization,
        };
        self.recording.active = Some((target, capture));
        self.status = "Recording MIDI…".into();
    }

    pub fn poll_midi_recording(&mut self) {
        let Some((target, capture)) = &mut self.recording.active else {
            return;
        };
        if target.instance != self.editor.instance || !self.editor.transport.playing {
            self.stop_midi_recording(true);
            return;
        }
        for event in self.synthesis.take_midi_events() {
            capture.push(event);
        }
        capture.advance_clock(Instant::now(), self.synthesis.recording_clock());
    }

    pub fn stop_midi_recording(&mut self, ask: bool) {
        if let Some((target, mut capture)) = self.recording.active.take() {
            self.synthesis.stop_midi_recording();
            for event in self.synthesis.take_midi_events() {
                capture.push(event);
            }
            let end = capture.advance_clock(Instant::now(), self.synthesis.recording_clock());
            if target.instance != self.editor.instance {
                return;
            }
            let notes = capture.finish();
            if notes.is_empty() {
                self.status = "MIDI recording finished; no notes received.".into();
            } else {
                let policy = target.quantize;
                self.recording.pending = Some(Take { target, notes, end });
                if policy != Quantization::Ask {
                    self.finish_midi_take(policy);
                }
            }
        }
        if !ask {
            self.finish_midi_take(Quantization::None);
        }
    }

    pub fn finish_midi_take(&mut self, policy: Quantization) {
        let Some(mut take) = self.recording.pending.take() else {
            return;
        };
        if self.editor.instance != take.target.instance {
            return;
        }
        match policy {
            Quantization::Grid => {
                let step = ticks(self.view.step()).max(1);
                let snap = |t: i64| (t as f64 / step as f64).round() as i64 * step;
                for note in &mut take.notes {
                    let start = snap(note.onset);
                    note.duration = (snap(note.onset + note.duration) - start).max(step);
                    note.onset = start;
                }
            }
            Quantization::Smart => {
                if let Err(error) = self
                    .editor
                    .quantize_take(&mut take.notes, self.preferences.quantize_simplicity)
                {
                    self.recording.pending = Some(take);
                    self.error = Some(error);
                    return;
                }
            }
            _ => {}
        }
        let count = take.notes.len();
        match self.editor.insert_recording(
            take.target.track,
            take.target.reference,
            take.target.start,
            take.end,
            take.notes,
            take.target.overwrite,
        ) {
            Ok(()) => self.status = crate::lformat!("Recorded {} MIDI notes.", count),
            Err(error) => self.error = Some(error),
        }
    }
}
