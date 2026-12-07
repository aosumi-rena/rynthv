#[derive(Clone, Copy)]
pub struct ManualPitchControl {
    pub key: &'static str,
    pub label: &'static str,
    pub initial: f64,
    pub min: f64,
    pub max: f64,
    pub unit: &'static str,
}

impl ManualPitchControl {
    pub fn supports_voice_default(&self) -> bool {
        !matches!(self.key, "tF0Offset" | "pF0Vbr")
    }
}

const fn control(
    key: &'static str,
    label: &'static str,
    initial: f64,
    min: f64,
    max: f64,
    unit: &'static str,
) -> ManualPitchControl {
    ManualPitchControl {
        key,
        label,
        initial,
        min,
        max,
        unit,
    }
}

pub const MANUAL_PITCH_CONTROLS: [ManualPitchControl; 11] = [
    control("tF0Offset", "Transition Offset", 0.0, -0.5, 0.5, "s"),
    control("tF0Left", "Left Duration", 0.07, 0.0, 0.5, "s"),
    control("tF0Right", "Right Duration", 0.07, 0.0, 0.5, "s"),
    control("dF0Left", "Left Depth", 0.15, -6.0, 6.0, "st"),
    control("dF0Right", "Right Depth", 0.15, -6.0, 6.0, "st"),
    control("tF0VbrStart", "Vibrato Onset", 0.25, 0.0, 1.0, "s"),
    control("tF0VbrLeft", "Fade In", 0.2, 0.02, 0.5, "s"),
    control("tF0VbrRight", "Fade Out", 0.2, 0.02, 0.5, "s"),
    control("dF0Vbr", "Depth", 1.0, 0.0, 2.0, "st"),
    control("fF0Vbr", "Frequency", 5.5, 1.0, 10.0, "Hz"),
    control(
        "pF0Vbr",
        "Phase",
        0.0,
        -std::f64::consts::PI,
        std::f64::consts::PI,
        "rad",
    ),
];

pub fn manual_pitch_default(key: &str) -> Option<f64> {
    MANUAL_PITCH_CONTROLS
        .iter()
        .find(|control| control.key == key)
        .map(|control| control.initial)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LegacyTone {
    start: i64,
    end: i64,
    pitch: f64,
    instant: bool,
    offset: f64,
    left: f64,
    right: f64,
    left_depth: f64,
    right_depth: f64,
    vibrato: Vibrato,
}

#[derive(Clone, Copy, Debug)]
struct Vibrato {
    start: i64,
    rise: f64,
    fall: f64,
    depth: f64,
    rate: f64,
    phase: f64,
    end: i64,
    // Largest release so far, including vibrato overlapping the following note.
    through: i64,
}

impl LegacyTone {
    pub(crate) fn new(
        start: i64,
        end: i64,
        pitch: f64,
        instant: bool,
        ticks_per_second: f64,
        controls: &[f64; 11],
    ) -> Self {
        let [
            offset,
            left,
            right,
            left_depth,
            right_depth,
            delay,
            attack,
            release,
            depth,
            frequency,
            phase,
        ] = *controls;
        let ticks = |s: f64| (s * ticks_per_second) as i64;
        let window = |s: f64| ((ticks(s) as f64 * 0.3) as i64).max(super::QUARTER / 256) as f64;
        let fade = |s: f64| ticks(s).max(super::QUARTER / 128) as f64;
        Self {
            start,
            end,
            pitch,
            instant,
            offset: ticks(offset) as f64,
            left: window(left),
            right: window(right),
            left_depth,
            right_depth,
            vibrato: Vibrato {
                start: start.saturating_add(ticks(delay.max(0.))),
                rise: fade(attack),
                fall: fade(release),
                depth,
                rate: frequency * std::f64::consts::TAU / ticks_per_second,
                phase,
                end,
                through: end,
            },
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct LegacyContour(Vec<LegacyTone>);

pub(crate) struct PitchFrame {
    pub base: f64,
    pub vibrato: f64,
    pub automatic: f64,
}

impl LegacyContour {
    pub(crate) fn new(mut notes: Vec<LegacyTone>) -> Self {
        notes.sort_by_key(|n| n.start);
        let mut horizon = i64::MIN;
        for i in 0..notes.len() {
            let adjustment = notes.get(i + 1).map_or(0, |next| next.offset as i64);
            let note = &mut notes[i];
            note.vibrato.end = note.end.saturating_add(adjustment);
            horizon = horizon.max(note.vibrato.end);
            note.vibrato.through = horizon;
        }
        Self(notes)
    }

    pub(crate) fn sample(&self, tick: i64) -> Option<PitchFrame> {
        let count = self.0.partition_point(|n| n.start <= tick);
        let index = count.saturating_sub(1);
        let note = self.0.get(index)?;
        let previous = index.checked_sub(1).and_then(|i| self.0.get(i));
        let next = self.0.get(index + 1);
        let connected_left = previous.filter(|n| n.end == note.start);
        let connected_right = next.filter(|n| n.start == note.end);
        let automatic = |n: &LegacyTone| f64::from(u8::from(n.instant));
        let mut base = note.pitch;
        let mut weight = automatic(note);
        if tick >= note.end
            && let Some(next) = next.filter(|n| n.start > tick)
        {
            base = transition(note, next, tick);
            weight = blend(
                weight,
                automatic(next),
                ease(distance(tick, note.end) / distance(next.start, note.end)),
            );
        } else if tick >= note.start && tick < note.end {
            let from = connected_left.map_or(base, |p| transition(p, note, tick));
            let to = connected_right.map_or(base, |n| transition(note, n, tick));
            base = if previous.is_none() && connected_right.is_some() {
                to
            } else {
                blend(
                    from,
                    to,
                    ease(distance(tick, note.start) / distance(note.end, note.start)),
                )
            };
            let attack = distance(tick, note.start);
            let release = distance(note.end, tick);
            let ramp = (distance(note.end, note.start) * 0.5).min(super::QUARTER as f64 / 8.);
            if ramp > 0.
                && attack < ramp
                && let Some(p) = connected_left
            {
                weight = blend(automatic(p), weight, ease(0.5 + attack * 0.5 / ramp));
            } else if ramp > 0.
                && release < ramp
                && let Some(n) = connected_right
            {
                weight = blend(weight, automatic(n), ease(0.5 - release * 0.5 / ramp));
            }
            let bell = |x: f64| (-0.5 * x * x).exp();
            if connected_left.is_none() && note.start > 0 {
                base -= note.left_depth * bell((attack - note.offset) / note.left);
            }
            if connected_right.is_none() {
                base -= note.right_depth * bell(release / note.right);
            }
        }
        let mut vibrato = 0.;
        for n in self.0[..count].iter().rev() {
            let v = n.vibrato;
            if v.through <= tick {
                break;
            }
            if v.start >= n.end || !(v.start..v.end).contains(&tick) {
                continue;
            }
            let elapsed = distance(tick, v.start);
            let gain = (elapsed / v.rise)
                .min(distance(v.end, tick) / v.fall)
                .min(1.);
            vibrato = 0.5 * v.depth * gain * (elapsed * v.rate + v.phase).sin();
            break;
        }
        Some(PitchFrame {
            base,
            vibrato,
            automatic: weight,
        })
    }
}
fn distance(a: i64, b: i64) -> f64 {
    (i128::from(a) - i128::from(b)) as f64
}
fn blend(a: f64, b: f64, weight: f64) -> f64 {
    a + (b - a) * weight
}
fn ease(value: f64) -> f64 {
    (1.0 - (std::f64::consts::PI * value.clamp(0.0, 1.0)).cos()) * 0.5
}

fn transition(left: &LegacyTone, right: &LegacyTone, tick: i64) -> f64 {
    let gap = distance(right.start, left.end);
    if gap > 0.0 {
        let phase = (distance(tick, left.end) / gap - 0.5) * 20.0;
        return blend(left.pitch, right.pitch, 1.0 / (1.0 + (-phase).exp()));
    }
    let t = distance(tick, left.end) - right.offset;
    let phase = t * 3.0 / (left.right + right.left);
    let base = blend(left.pitch, right.pitch, 1.0 / (1.0 + (-phase).exp()));
    let u = t / left.right + 1.5;
    let v = t / right.left - 1.5;
    let left_depth = if right.pitch > left.pitch {
        -left.right_depth
    } else {
        left.right_depth
    };
    let right_depth = if right.pitch > left.pitch {
        right.left_depth
    } else {
        -right.left_depth
    };
    base + (-0.5 * u * u).exp() * left_depth + (-0.5 * v * v).exp() * right_depth
}
