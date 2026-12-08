use super::native::score::Note;
use crate::model::{PitchControl, PitchCurve, TimeAxis};
use std::collections::BTreeMap;

#[derive(Clone, serde::Serialize)]
pub struct PitchEdits {
    pub controls: Vec<PitchControl>,
    pub time: TimeAxis,
    pub offset: i64,
    pub origin: f64,
    pub transpose: f64,
}

#[derive(Clone, Default)]
pub struct PitchVoice {
    pub notes: Vec<u64>,
    pub players: Vec<Vec<f32>>,
}

fn midi(hz: f32) -> Option<f64> {
    (hz.is_finite() && hz > 0.0).then(|| 69.0 + 12.0 * (f64::from(hz) / 440.0).log2())
}

impl PitchEdits {
    fn frame(&self, position: i64) -> f64 {
        (self.time.seconds_at(position.saturating_add(self.offset)) - self.origin) * 200.0
    }

    fn owner(&self, voices: &[Vec<Note>], position: i64, pitch: f64) -> Option<usize> {
        let frame = self.frame(position);
        voices
            .iter()
            .enumerate()
            .filter_map(|(index, notes)| {
                let next = notes.partition_point(|note| note.start as f64 <= frame);
                let distance = |note: &&Note| {
                    let time = (note.start as f64 - frame).max(0.0)
                        + (frame - (note.start + note.length) as f64).max(0.0);
                    (time, (note.pitch - pitch - self.transpose).abs())
                };
                let note = notes
                    .get(next.saturating_sub(1))
                    .into_iter()
                    .chain(notes.get(next))
                    .min_by(|a, b| {
                        let (at, ap) = distance(a);
                        let (bt, bp) = distance(b);
                        at.total_cmp(&bt).then_with(|| ap.total_cmp(&bp))
                    })?;
                let (time, pitch) = distance(&note);
                Some((index, time, pitch))
            })
            .min_by(|a, b| {
                a.1.total_cmp(&b.1)
                    .then_with(|| a.2.total_cmp(&b.2))
                    .then(a.0.cmp(&b.0))
            })
            .map(|(index, _, _)| index)
    }

    pub(super) fn for_voice(&self, voices: &[Vec<Note>], voice: usize) -> Self {
        if voices.len() == 1 {
            return self.clone();
        }
        let mut result = Self {
            controls: Vec::new(),
            time: self.time.clone(),
            offset: self.offset,
            origin: self.origin,
            transpose: self.transpose,
        };
        for control in &self.controls {
            match control {
                PitchControl::Point(point) if point.valid() => {
                    if self.owner(voices, point.pos, point.pitch) == Some(voice) {
                        result.controls.push(control.clone());
                    }
                }
                PitchControl::Curve(curve) if curve.valid() => {
                    // Route segments independently when a drawn curve crosses voices.
                    for pair in curve.points.windows(2) {
                        let position = i128::from(curve.pos)
                            + i128::from(pair[0].0)
                            + (i128::from(pair[1].0) - i128::from(pair[0].0)) / 2;
                        let Ok(position) = i64::try_from(position) else {
                            continue;
                        };
                        let pitch = curve.pitch + pair[0].1 * 0.5 + pair[1].1 * 0.5;
                        if self.owner(voices, position, pitch) == Some(voice) {
                            result.controls.push(PitchControl::Curve(PitchCurve {
                                points: pair.to_vec(),
                                ..curve.clone()
                            }));
                        }
                    }
                }
                _ => result.controls.push(control.clone()),
            }
        }
        result
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        if !self.origin.is_finite() || !self.transpose.is_finite() {
            return Err("Invalid instrument pitch clock or transposition".into());
        }
        let valid_pitch = |value: f64| {
            let value = value + self.transpose;
            value.is_finite() && (0.0..=127.0).contains(&value)
        };
        for control in &self.controls {
            let valid = match control {
                PitchControl::Point(point) => {
                    point.valid()
                        && point.pos.checked_add(self.offset).is_some()
                        && valid_pitch(point.pitch)
                }
                PitchControl::Curve(curve) => {
                    curve.valid()
                        && curve.range().is_some_and(|(a, b)| {
                            a.checked_add(self.offset).is_some()
                                && b.checked_add(self.offset).is_some()
                        })
                        && curve
                            .points
                            .iter()
                            .all(|point| valid_pitch(curve.pitch + point.1))
                }
                _ => false,
            };
            if !valid {
                return Err("Invalid or out-of-range instrument pitch control".into());
            }
        }
        Ok(())
    }

    pub(super) fn apply(&self, pitch: &mut [f32], notes: &[Note]) -> Result<(), String> {
        if self.controls.is_empty() || pitch.is_empty() {
            return Ok(());
        }
        self.validate()?;
        let positions: Vec<_> = (0..pitch.len())
            .map(|frame| {
                self.time
                    .position_at(self.origin + frame as f64 / 200.0)
                    .saturating_sub(self.offset)
            })
            .collect();
        let mut values = vec![None; pitch.len()];
        let mut anchors = BTreeMap::new();
        for control in &self.controls {
            if let PitchControl::Point(point) = control {
                let frame = self.frame(point.pos).round();
                if frame >= 0.0 && frame < pitch.len() as f64 {
                    anchors.insert(frame as usize, point.pitch + self.transpose);
                }
            }
        }
        for note in notes {
            let left = note.start.min(pitch.len() - 1);
            let right = (note.start + note.length).min(pitch.len() - 1);
            let edits: Vec<_> = anchors
                .range(left..=right)
                .map(|(&at, &value)| (at, value))
                .collect();
            if edits.is_empty() {
                continue;
            }
            let mut knots = BTreeMap::new();
            if let Some(value) = midi(pitch[left]) {
                knots.insert(left, value);
            }
            if let Some(value) = midi(pitch[right]) {
                knots.insert(right, value);
            }
            knots.extend(edits);
            let knots: Vec<_> = knots.into_iter().collect();
            for pair in knots.windows(2) {
                let ((begin, a), (end, b)) = (pair[0], pair[1]);
                for (frame, value) in values.iter_mut().enumerate().take(end + 1).skip(begin) {
                    let fraction = (frame - begin) as f64 / (end - begin) as f64;
                    *value = Some(a + (b - a) * fraction);
                }
            }
        }
        for (frame, value) in anchors {
            values[frame] = Some(value);
        }
        for control in &self.controls {
            let PitchControl::Curve(curve) = control else {
                continue;
            };
            let (begin, end) = curve.range().ok_or("Invalid instrument pitch curve")?;
            let first = positions.partition_point(|&position| position < begin);
            let stop = positions.partition_point(|&position| position <= end);
            let mut segment = 1;
            for frame in first..stop {
                let local = (i128::from(positions[frame]) - i128::from(curve.pos)) as f64;
                while segment + 1 < curve.points.len() && (curve.points[segment].0 as f64) < local {
                    segment += 1;
                }
                let (a, b) = (curve.points[segment - 1], curve.points[segment]);
                let fraction = ((local - a.0 as f64) / (i128::from(b.0) - i128::from(a.0)) as f64)
                    .clamp(0.0, 1.0);
                values[frame] = Some(curve.pitch + a.1 + (b.1 - a.1) * fraction + self.transpose);
            }
        }
        for (hz, value) in pitch.iter_mut().zip(values) {
            // Preserve the source model's silent and unvoiced frames.
            if midi(*hz).is_some()
                && let Some(value) = value
            {
                *hz = (440.0 * ((value - 69.0) / 12.0).exp2()) as f32;
            }
        }
        Ok(())
    }
}
