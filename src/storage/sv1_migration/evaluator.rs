use crate::model::{
    Automation, Group, GroupRef, QUARTER, TimeAxis,
    manual_pitch::{LegacyContour, LegacyTone, MANUAL_PITCH_CONTROLS},
};
use serde_json::{Map, Value};

#[derive(Clone, Default)]
pub(super) struct ReferencePitch {
    voice: Option<Map<String, Value>>,
    track_voice: Option<Map<String, Value>>,
    origin: i64,
    track_origin: i64,
    track_delta: Option<Automation>,
    track_env: Option<Automation>,
}

impl ReferencePitch {
    pub fn for_ref(reference: &GroupRef, track: Option<(&GroupRef, &Group)>) -> Self {
        let voice = |r: &GroupRef| r.extra.get("voice").and_then(Value::as_object).cloned();
        Self {
            voice: voice(reference),
            track_voice: track.and_then(|(r, _)| voice(r)),
            origin: reference.blick_offset,
            track_origin: track.map_or(0, |(r, _)| r.blick_offset),
            track_delta: track.and_then(|(_, g)| g.parameters.get("pitchDelta").cloned()),
            track_env: track.and_then(|(_, g)| g.parameters.get("vibratoEnv").cloned()),
        }
    }

    pub fn contour(&self, group: &Group, time: &TimeAxis) -> LegacyContour {
        let mut tones = Vec::new();
        for n in group
            .notes
            .iter()
            .filter(|n| !n.muted() && n.lyrics != "br")
        {
            let Some(end) = n.onset.checked_add(n.duration) else {
                continue;
            };
            let at = n.onset.saturating_add(self.origin);
            let j = time.tempo.partition_point(|tempo| tempo.position <= at);
            let bpm = time
                .tempo
                .get(j.saturating_sub(1))
                .map_or(120., |tempo| tempo.bpm);
            if !bpm.is_finite() || bpm <= 0. {
                continue;
            }
            let generated = n.extra.get("systemAttributes").and_then(Value::as_object);
            let mut controls = [0.; 11];
            for (i, spec) in MANUAL_PITCH_CONTROLS.iter().enumerate() {
                let from = |v: Option<&Value>| {
                    v.and_then(Value::as_f64)
                        .map(|v| f64::from(v as f32))
                        .filter(|v| v.is_finite())
                };
                let local = from(n.attributes.get(spec.key))
                    .or_else(|| from(generated.and_then(|g| g.get(spec.key))));
                let inherited = || {
                    if !spec.supports_voice_default() {
                        return None;
                    }
                    [&self.voice, &self.track_voice]
                        .into_iter()
                        .flatten()
                        .find_map(|v| from(v.get(spec.key)))
                };
                controls[i] = local.or_else(inherited).unwrap_or(spec.initial);
            }
            let pitch = f64::from(n.pitch)
                + n.extra.get("detune").and_then(Value::as_f64).unwrap_or(0.) / 100.;
            tones.push(LegacyTone::new(
                n.onset,
                end,
                pitch,
                false,
                bpm * QUARTER as f64 / 60.,
                &controls,
            ));
        }
        LegacyContour::new(tones)
    }

    pub fn sample(&self, contour: &LegacyContour, group: &Group, tick: i64) -> Option<f64> {
        let base = contour.sample(tick)?;
        let at = tick
            .saturating_add(self.origin)
            .saturating_sub(self.track_origin);
        let local = |name, default| {
            group
                .parameters
                .get(name)
                .map_or(default, |p| p.sample(tick, default))
        };
        let track = |curve: &Option<Automation>, default| {
            curve.as_ref().map_or(default, |p| p.sample(at, default))
        };
        let cents = f64::from(local("pitchDelta", 0.)) + f64::from(track(&self.track_delta, 0.));
        let env = f64::from(local("vibratoEnv", 1.)) * f64::from(track(&self.track_env, 1.));
        Some(base.base + cents / 100. + env * base.vibrato)
    }
}
