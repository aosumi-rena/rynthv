use crate::model::{Automation, Note};
#[path = "note_dynamics/curve.rs"]
mod curve;

pub(super) fn frames(note: &Note, frames: usize) -> Result<Vec<f32>, String> {
    let Some(value) = note.extra.get("dynamics") else {
        return Ok(Vec::new());
    };
    let curve: Automation = serde_json::from_value(value.clone())
        .map_err(|e| format!("Invalid instrument note dynamics curve: {e}"))?;
    curve.validate()?;
    if curve.points.len() < 2 {
        return Ok(Vec::new());
    }
    if frames == 0 || frames > 120_000 {
        return Err("Invalid instrument note curve length".into());
    }
    let sampler = curve::Curve::new(&curve)?;
    let samples: Vec<f32> = (0..frames)
        .map(|frame| {
            let offset = (frame as f64 / frames as f64 * note.duration as f64).round() as i64;
            sampler.sample(offset, 0.) * 0.25
        })
        .collect();
    if samples.iter().any(|v| !v.is_finite()) {
        return Err("Nonfinite instrument note dynamics curve".into());
    }
    Ok(samples)
}
