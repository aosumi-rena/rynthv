use serde::Deserialize;
use std::ops::Range;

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Adjustment {
    boundaries: Option<[f32; 2]>,
    f0_cents: Option<[f32; 5]>,
    duration_gain: f32,
    f0_gain: f32,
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
        };
        (adjustment.timing_active() || adjustment.pitch_active()).then_some(adjustment)
    }
}

impl Adjustment {
    pub(crate) fn timing_active(&self) -> bool { self.boundaries.is_some() && self.duration_gain > 0.0 }
    pub(crate) fn pitch_active(&self) -> bool { self.f0_cents.is_some() && self.f0_gain > 0.0 }

    pub(crate) fn frames(&self, frames: &mut [usize], nucleus: Range<usize>, frame_seconds: f64) -> bool {
        let Some(boundaries) = self.boundaries else { return false };
        if !self.timing_active() || !frame_seconds.is_finite() || frame_seconds <= 0.0
            || nucleus.is_empty() || nucleus.end > frames.len() || frames.contains(&0) { return false; }
        let Some(total) = frames.iter().try_fold(0usize, |sum, &f| sum.checked_add(f)) else { return false; };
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
        let mut previous = 0.0;
        let mut extrema = 0;
        for pair in midi.windows(2) {
            let change = f64::from(pair[1] - pair[0]);
            if change.abs() > 12.0 * hop { return false; }
            if change.abs() > 0.015 {
                if previous * change < 0.0 { extrema += 1; }
                previous = change;
            }
        }
        if extrema >= 2 { return false; }
        let last = midi.len() - 1;
        let radius = last / 12;
        let residual: [f64; 5] = std::array::from_fn(|i| {
            let mid = (last as f64 * i as f64 / 4.0).round() as usize;
            let range = &midi[mid.saturating_sub(radius)..=mid.saturating_add(radius).min(last)];
            f64::from(target[i]) - range.iter().map(|f| 100.0 * f64::from(*f - note)).sum::<f64>() / range.len() as f64
        });
        let point = |i: usize| {
            let t = i as f64 / last as f64;
            let x = 4.0 * t;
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
