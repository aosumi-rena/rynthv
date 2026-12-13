use serde::Deserialize;
use std::{collections::BTreeMap, ops::Range};
use super::schema::Syllable;

#[derive(Default, Deserialize)]
pub(super) struct References {
    timing: BTreeMap<String, BTreeMap<String, Timing>>,
    pitch: BTreeMap<String, Pitch>,
}

#[derive(Deserialize)]
struct Timing {
    source: String,
    boundaries: [f32; 2],
    span_ms: [f32; 2],
    gain: f32,
}

#[derive(Deserialize)]
struct Pitch {
    source: String,
    cents: [f32; 5],
    register: [f32; 2],
    gain: f32,
}

impl References {
    pub(super) fn validate(&self) -> Result<(), String> {
        for timing in self.timing.values().flat_map(|rows| rows.values()) {
            let [a, b] = timing.boundaries;
            let [lo, hi] = timing.span_ms;
            if timing.source.is_empty() || !(0.0..b).contains(&a) || b > 1.0
                || !(0.0 < lo && lo <= hi && hi.is_finite()) || !(0.0..=1.0).contains(&timing.gain)
            {
                return Err("Invalid singing timing reference".into());
            }
        }
        for pitch in self.pitch.values() {
            let [low, high] = pitch.register;
            if pitch.source.is_empty() || !(0.0 <= low && low <= high && high <= 127.0)
                || !pitch.cents.iter().all(|v| v.is_finite() && v.abs() <= 1200.0)
                || !(0.0..=1.0).contains(&pitch.gain)
            {
                return Err("Invalid singing pitch reference".into());
            }
        }
        Ok(())
    }

    fn matching(&self, s: &Syllable) -> (Option<&Timing>, Option<&Pitch>) {
        let vowel = &s.ipa[s.nucleus];
        let timing = match s.ipa.as_slice() {
            [onset, _] if s.nucleus == 1 => self.timing.get(onset).and_then(|r| r.get(vowel)),
            _ => None,
        };
        (timing, self.pitch.get(vowel))
    }

    pub(super) fn for_syllable(&self, s: &Syllable, direct: Option<Adjustment>) -> Option<Adjustment> {
        let (timing, pitch) = self.matching(s);
        let mut work = direct.unwrap_or_default();
        let donor = s.contour.as_ref().is_some_and(|c| c.kind == Kind::DonorSinging);
        if let Some(t) = timing.filter(|_| donor || !work.timing_active()) {
            work.boundaries = Some(t.boundaries);
            work.duration_gain = t.gain;
            work.span_ms = Some(t.span_ms);
        }
        if let Some(p) = pitch.filter(|_| donor || !work.pitch_active()) {
            work.f0_cents = Some(p.cents);
            work.f0_gain = p.gain;
            work.register = Some(p.register);
        }
        (work.timing_active() || work.pitch_active()).then_some(work)
    }

    pub(super) fn preview(&self, s: &Syllable) -> (Option<[f32; 2]>, Option<[f32; 5]>, Vec<String>) {
        let (timing, pitch) = self.matching(s);
        let mut sources = Vec::new();
        if let Some(t) = timing { sources.push(format!("{} · {:.0}%", t.source, 100.0 * t.gain)); }
        if let Some(p) = pitch { sources.push(format!("{} · {:.0}%", p.source, 100.0 * p.gain)); }
        (timing.map(|r| r.boundaries), pitch.map(|r| r.cents), sources)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    DonorSinging,
    MeasuredSinging,
    MeasuredSpeech,
    Linguistic,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub(crate) struct Evidence {
    pub kind: Kind,
    pub source: String,
    pub confidence: f32,
    pub boundaries: Option<[f32; 2]>,
    pub f0_cents: Option<[f32; 5]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Adjustment {
    boundaries: Option<[f32; 2]>,
    f0_cents: Option<[f32; 5]>,
    duration_gain: f32,
    f0_gain: f32,
    span_ms: Option<[f32; 2]>,
    register: Option<[f32; 2]>,
}

impl Evidence {
    pub(crate) fn valid(&self) -> bool {
        !self.source.trim().is_empty() && (0.0..=1.0).contains(&self.confidence)
            && self.boundaries.is_none_or(|[onset, nucleus]| (0.0..nucleus).contains(&onset) && nucleus <= 1.0)
            && self.f0_cents.is_none_or(|pitch| pitch.iter().all(|c| c.is_finite() && c.abs() <= 1200.0))
    }

    pub(crate) fn adjustment(&self, profile: Option<(f32, f32, bool)>, apply_suggested_singing: bool) -> Option<Adjustment> {
        let audition = apply_suggested_singing && self.kind == Kind::DonorSinging;
        if !self.valid() || self.confidence == 0.0 || (self.confidence < 0.8 && !audition) { return None; }
        let (dur, f0, qualified_speech) = profile.unwrap_or((1.0, 1.0, false));
        if self.kind == Kind::Linguistic || (self.kind == Kind::MeasuredSpeech && !qualified_speech) {
            return None;
        }
        if !(0.0..=1.0).contains(&dur) || !(0.0..=1.0).contains(&f0) { return None; }
        let adjustment = Adjustment {
            boundaries: self.boundaries,
            f0_cents: self.f0_cents,
            duration_gain: dur * self.confidence,
            f0_gain: f0 * self.confidence,
            ..Default::default()
        };
        (adjustment.timing_active() || adjustment.pitch_active()).then_some(adjustment)
    }
}

impl Adjustment {
    pub(crate) fn match_rendered(&mut self, exact_nucleus: bool, exact_cv: bool) {
        if self.register.is_some() && !exact_nucleus { self.f0_gain = 0.0; }
        if self.span_ms.is_some() && !exact_cv { self.duration_gain = 0.0; }
    }

    pub(crate) fn timing_active(&self) -> bool { self.boundaries.is_some() && self.duration_gain > 0.0 }
    pub(crate) fn pitch_active(&self) -> bool { self.f0_cents.is_some() && self.f0_gain > 0.0 }

    pub(crate) fn uses_steady_window(&self) -> bool { self.register.is_some() }

    fn steady_window(&self, midi: &[f32], note: f32, hop: f64) -> Option<Range<usize>> {
        let Some([low, high]) = self.register else {
            return Some(0..midi.len());
        };
        if !(low..=high).contains(&note) { return None; }
        let margin = (0.150 / hop).ceil() as usize;
        let length = (0.300 / hop).round() as usize;
        let span = length.checked_add(margin.checked_mul(2)?)?;
        if length < 5 || span > midi.len() { return None; }

        // Reject slides and vibrato on the time scale of the measured contour.
        let step = (0.030 / hop).round().max(1.0) as usize;
        let mut best = None;
        let mut spread = f32::INFINITY;
        for start in (0..=midi.len() - span).step_by(step) {
            let context = &midi[start..start + span];
            let mut min = f32::INFINITY;
            let mut max = f32::NEG_INFINITY;
            for chunk in context.chunks(step) {
                let average = chunk.iter().sum::<f32>() / chunk.len() as f32;
                min = min.min(average);
                max = max.max(average);
            }
            if max - min <= 0.12 && max - min < spread {
                spread = max - min;
                best = Some(start + margin..start + margin + length);
            }
        }
        best
    }

    pub(crate) fn frames(&self, frames: &mut [usize], nucleus: Range<usize>, frame_seconds: f64) -> bool {
        let Some(boundaries) = self.boundaries else { return false };
        if !self.timing_active() || !frame_seconds.is_finite() || frame_seconds <= 0.0
            || nucleus.is_empty() || nucleus.end > frames.len() || frames.contains(&0) { return false; }
        let Some(total) = frames.iter().try_fold(0usize, |sum, &f| sum.checked_add(f)) else { return false; };
        if let Some([lo, hi]) = self.span_ms {
            let ms = total as f64 * frame_seconds * 1000.0;
            if !(f64::from(lo)..=f64::from(hi)).contains(&ms) { return false; }
        }
        let cap = (0.035 / frame_seconds).floor();
        let move_to = |at: usize, fraction: f32| {
            let change = (f64::from(fraction) * total as f64 - at as f64) * f64::from(self.duration_gain);
            (at as f64 + change.round().clamp(-cap, cap)) as usize
        };
        let start = frames[..nucleus.start].iter().sum::<usize>();
        let end = start + frames[nucleus.clone()].iter().sum::<usize>();
        let new_start = if nucleus.start == 0 { 0 } else {
            move_to(start, boundaries[0]).clamp(nucleus.start, total - (frames.len() - nucleus.start))
        };
        let new_end = if nucleus.end == frames.len() { total } else {
            move_to(end, boundaries[1]).clamp(new_start + nucleus.len(), total - (frames.len() - nucleus.end))
        };
        if (start, end) == (new_start, new_end) { return false; }
        distribute(&mut frames[..nucleus.start], new_start);
        distribute(&mut frames[nucleus.clone()], new_end - new_start);
        distribute(&mut frames[nucleus.end..], total - new_end);
        true
    }

    pub(crate) fn pitch(&self, midi: &mut [f32], note: f32, hop: f64) -> bool {
        let Some(target) = self.f0_cents else { return false };
        if !self.pitch_active() || midi.len() < 5 || !hop.is_finite() || hop <= 0.0
            || !note.is_finite() || midi.iter().any(|&f| !f.is_finite() || f <= 0.0 || (f - note).abs() > 0.5)
        { return false; }
        let Some(window) = self.steady_window(midi, note, hop) else { return false };
        let midi = &mut midi[window];
        let last = midi.len() - 1;
        let radius = last / 12;
        let residual: [f64; 5] = std::array::from_fn(|i| {
            let center = if self.register.is_some() { (i as f64 + 0.5) / 5.0 } else { i as f64 / 4.0 };
            let mid = (last as f64 * center).round() as usize;
            let range = &midi[mid.saturating_sub(radius)..=mid.saturating_add(radius).min(last)];
            f64::from(target[i]) - range.iter().map(|f| 100.0 * f64::from(*f - note)).sum::<f64>() / range.len() as f64
        });
        let point = |i: usize| {
            let t = i as f64 / last as f64;
            let x = if self.register.is_some() { (5.0 * t - 0.5).clamp(0.0, 4.0) } else { 4.0 * t };
            let k = (x as usize).min(3);
            let value = residual[k] + (x - k as f64) * (residual[k + 1] - residual[k]);
            (value, (4.0 * t * (1.0 - t)).powi(2))
        };
        let (sum, weight) = (0..=last).map(point).fold((0.0, 0.0), |(s, w), (v, a)| (s + a * v, w + a));
        let mean = sum / weight;
        let delta = |i| { let (v, w) = point(i); w * (v - mean) * f64::from(self.f0_gain) };
        let (mut peak, mut rate, mut prev) = (0.0f64, 0.0f64, 0.0f64);
        for i in 0..=last {
            let d = delta(i);
            peak = peak.max(d.abs());
            rate = rate.max((d - prev).abs());
            prev = d;
        }
        if peak <= f64::from(f32::EPSILON) { return false; }
        let scale = (12.0 / peak).min(2000.0 * hop / rate).min(1.0);
        let mut changed = false;
        for (i, f) in midi.iter_mut().enumerate() {
            let next = *f + (delta(i) * scale / 100.0) as f32;
            changed |= next != *f;
            *f = next;
        }
        changed
    }
}

fn distribute(frames: &mut [usize], total: usize) {
    let original = frames.iter().sum::<usize>();
    if original == total || frames.is_empty() { return; }
    let count = frames.len();
    let weights = if original > count { original - count } else { count } as u128;
    let mut accumulated = 0u128;
    let mut previous = 0;
    for f in frames {
        accumulated += if original > count { *f - 1 } else { 1 } as u128;
        let current = ((accumulated * (total - count) as u128 + weights / 2) / weights) as usize;
        *f = 1 + current - previous;
        previous = current;
    }
}
