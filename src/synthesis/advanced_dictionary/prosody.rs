use crate::synthesis::{
    score::{FRAME_SECONDS, PhoneSource, PreparedPhrase},
    stages::{duration::DurationResult, f0::PitchResult},
    voice::Result,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Targets {
    pub contour: Option<super::contour::Adjustment>,
    pub duration_ms: f32,
    pub f0_cents: f32,
    pub duration_gain: f32,
    pub f0_gain: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mark {
    pub index: usize,
    pub count: usize,
    pub adjust: Option<usize>,
    pub nucleus: usize,
    pub nucleus_end: usize,
    pub voiced: Option<(usize, usize)>,
    pub targets: Targets,
}

fn syllables(phrase: &PreparedPhrase, duration: &DurationResult) -> Vec<(Mark, Vec<usize>)> {
    let mut groups = BTreeMap::<PhoneSource, Vec<(Mark, usize)>>::new();
    for (index, phone) in duration.durations.iter().enumerate() {
        let Some(source) = phrase.phone_sources[phone.record_index][phone.phone_index] else {
            continue;
        };
        let Some(&mark) = phrase.dictionary_marks.get(&source) else {
            continue;
        };
        let Some(start) = source.phone_index.checked_sub(mark.index) else {
            continue;
        };
        groups
            .entry(PhoneSource {
                phone_index: start,
                ..source
            })
            .or_default()
            .push((mark, index));
    }
    groups
        .into_iter()
        .filter_map(|(source, rows)| {
            let mark = rows.first()?.0;
            if rows.len() != mark.count
                || mark.nucleus >= mark.nucleus_end
                || mark.nucleus_end > rows.len()
                || rows.iter().enumerate().any(|(i, (m, p))| {
                    m.index != i
                        || m.count != mark.count
                        || m.nucleus != mark.nucleus
                        || m.adjust != mark.adjust
                        || m.nucleus_end != mark.nucleus_end
                        || m.voiced != mark.voiced
                        || m.targets != mark.targets
                        || (i > 0 && rows[i - 1].1 + 1 != *p)
                        || phrase
                            .phoneme_controls
                            .get(&PhoneSource {
                                phone_index: source.phone_index + i,
                                ..source
                            })
                            .is_some_and(|control| control.onset_seconds.is_some())
                })
            {
                return None;
            }
            Some((mark, rows.into_iter().map(|(_, p)| p).collect()))
        })
        .collect()
}

impl Targets {
    pub(crate) fn timing_active(self) -> bool {
        self.contour
            .map_or(self.duration_gain > 0., |c| c.timing_active())
    }
    pub(crate) fn pitch_active(self) -> bool {
        self.contour.map_or(self.f0_gain > 0., |c| c.pitch_active())
    }
}

pub(crate) fn duration(phrase: &mut PreparedPhrase, duration: &mut DurationResult) {
    if !phrase
        .dictionary_marks
        .values()
        .any(|m| m.targets.timing_active())
    {
        return;
    }
    for (mark, rows) in syllables(phrase, duration) {
        if let Some(c) = mark.targets.contour {
            if !c.timing_active() {
                continue;
            }
            let mut frames: Vec<_> = rows.iter().map(|&r| duration.durations[r].frames).collect();
            if !c.frames(&mut frames, mark.nucleus..mark.nucleus_end, FRAME_SECONDS) {
                continue;
            }
            if rows.iter().zip(&frames).any(|(&r, &n)| {
                let phone = &duration.durations[r];
                phone.duration_seconds + (n as f64 - phone.frames as f64) * FRAME_SECONDS <= 0.
            }) {
                continue;
            }
            for (&r, &n) in rows.iter().zip(&frames) {
                let phone = &mut duration.durations[r];
                if n != phone.frames
                    && let Some(s) = phrase.phone_sources[phone.record_index][phone.phone_index]
                {
                    phrase.dictionary_timing_changes.insert(s);
                }
                phone.duration_seconds += (n as f64 - phone.frames as f64) * FRAME_SECONDS;
                phone.frames = n;
            }
            continue;
        }
        let Some(i) = mark.adjust.filter(|i| *i < mark.nucleus) else {
            continue;
        };
        let t = mark.targets;
        if t.duration_gain <= 0. {
            continue;
        }
        let onset = &duration.durations[rows[i]];
        let nucleus = &duration.durations[rows[mark.nucleus]];
        if onset.frames == 0 || nucleus.frames == 0 {
            continue;
        }
        let seconds: f64 = rows[..=i]
            .iter()
            .map(|&r| duration.durations[r].duration_seconds)
            .sum();
        let delta = (f64::from(t.duration_gain) * (f64::from(t.duration_ms) * 0.001 - seconds))
            .clamp(-0.035, 0.035);
        let min = -((onset.frames - 1) as f64).min(
            (onset.duration_seconds / FRAME_SECONDS - 1.)
                .floor()
                .max(0.),
        );
        let max = ((nucleus.frames - 1) as f64).min(
            (nucleus.duration_seconds / FRAME_SECONDS - 1.)
                .floor()
                .max(0.),
        );
        let frames = (delta / FRAME_SECONDS).round().clamp(min, max) as isize;
        for (index, shift) in [(rows[i], frames), (rows[mark.nucleus], -frames)] {
            let phone = &mut duration.durations[index];
            if shift != 0
                && let Some(s) = phrase.phone_sources[phone.record_index][phone.phone_index]
            {
                phrase.dictionary_timing_changes.insert(s);
            }
            phone.frames = phone.frames.saturating_add_signed(shift);
            phone.duration_seconds += shift as f64 * FRAME_SECONDS;
        }
    }
}

pub(crate) fn pitch(
    phrase: &mut PreparedPhrase,
    duration: &DurationResult,
    pitch: &mut PitchResult,
) -> Result<()> {
    if !phrase
        .dictionary_marks
        .values()
        .any(|m| m.voiced.is_some() && m.targets.pitch_active())
        || !pitch.frame_seconds.is_finite()
        || pitch.frame_seconds <= 0.
    {
        return Ok(());
    }
    let manual_curves = phrase
        .automation
        .as_ref()
        .filter(|a| a.has("pitchDelta") || a.has("vibratoEnv"));
    let hop = pitch.frame_seconds;
    let protected = phrase
        .pitch_controls
        .as_ref()
        .map(|p| {
            p.sample_with_prediction(
                phrase.start_seconds,
                hop,
                pitch.pitch.len(),
                Some(&pitch.pitch),
            )
        })
        .transpose()?;
    let mut time = 0.;
    let bounds: Vec<_> = duration
        .durations
        .iter()
        .map(|p| {
            let start = time;
            time += p.duration_seconds;
            (
                (start / hop).round() as usize,
                (time / hop).round() as usize,
            )
        })
        .collect();
    for (mark, rows) in syllables(phrase, duration) {
        let Some((first, last)) = mark.voiced else {
            continue;
        };
        if !mark.targets.pitch_active() {
            continue;
        }
        let index = rows[first];
        let phone = &duration.durations[index];
        let note = &phrase.notes[phone.record_index];
        if note.kind != 0
            || note.performance.mode == crate::model::NoteMode::Rap
            || note.performance.vibrato != 1.
        {
            continue;
        }
        let start = bounds[index].0;
        let end = bounds[rows[last - 1]].1;
        let margin = (0.015 / hop).ceil() as usize;
        let start = start.saturating_add(margin);
        let end = end.min(pitch.pitch.len()).saturating_sub(margin);
        let valid = |i: usize| {
            let value = pitch.pitch[i];
            value.is_finite()
                && value > 0.
                && (value - note.pitch).abs() < 0.5
                && protected.as_ref().is_none_or(|v| !v[i].is_finite())
                && manual_curves.is_none_or(|a| {
                    let seconds = phrase.start_seconds + i as f64 * hop;
                    a.value("pitchDelta", seconds, 0.) == 0.
                        && a.value("vibratoEnv", seconds, 1.) == 1.
                })
        };
        let mut best = start..start;
        let mut begin = start;
        for i in start..end {
            if !valid(i) {
                begin = i + 1;
                continue;
            }
            if i > begin && (pitch.pitch[i] - pitch.pitch[i - 1]).abs() as f64 > hop * 12. {
                begin = i;
            }
            if i + 1 - begin > best.len() {
                best = begin..i + 1;
            }
        }
        if best.len() < 5 {
            continue;
        }
        let window_start = best.start;
        let slice = &mut pitch.pitch[best];
        if !mark.targets.contour.is_some_and(|c| c.uses_steady_window()) && has_vibrato(slice) {
            continue;
        }
        let before = slice.to_vec();
        let mut publish = |after: &[f32]| {
            for &r in &rows[mark.nucleus..mark.nucleus_end] {
                let (lo, hi) = bounds[r];
                let start = lo.saturating_sub(window_start).min(after.len());
                let end = hi.saturating_sub(window_start).min(after.len());
                if before[start..end] != after[start..end] {
                    let p = &duration.durations[r];
                    if let Some(s) = phrase.phone_sources[p.record_index][p.phone_index] {
                        phrase.dictionary_pitch_changes.insert(s);
                    }
                }
            }
        };
        if let Some(c) = mark.targets.contour {
            if c.pitch(slice, note.pitch, hop) {
                publish(slice);
            }
            continue;
        }
        let n = slice.len();
        let basis = |i: usize| {
            if i == 0 || i + 1 == n {
                0.
            } else {
                (std::f64::consts::TAU * i as f64 / (n - 1) as f64).sin()
            }
        };
        let mut dot = 0.;
        let mut norm = 0.;
        for (i, &value) in slice.iter().enumerate() {
            let b = basis(i);
            dot += 100. * f64::from(value - note.pitch) * b;
            norm += b * b;
        }
        let amplitude = (f64::from(mark.targets.f0_gain)
            * (f64::from(mark.targets.f0_cents) - dot / norm))
            .clamp(-12., 12.);
        if (1..n).any(|i| ((basis(i) - basis(i - 1)) * amplitude).abs() > 2. * hop * 1000.) {
            continue;
        }
        let mut applied = false;
        for (i, value) in slice.iter_mut().enumerate() {
            let next = *value + (basis(i) * amplitude / 100.) as f32;
            applied |= next != *value;
            *value = next;
        }
        if applied {
            publish(slice);
        }
    }
    Ok(())
}

fn has_vibrato(slice: &[f32]) -> bool {
    let mut turns = 0;
    let mut last = 0.;
    for pair in slice.windows(2) {
        let change = pair[1] - pair[0];
        if change.abs() > 0.015 {
            if last * change < 0. {
                turns += 1;
            }
            last = change;
        }
    }
    turns >= 2
}
