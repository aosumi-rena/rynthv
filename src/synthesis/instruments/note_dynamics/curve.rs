use crate::model::Automation;
use std::collections::BTreeMap;

pub(super) struct Curve<'a> {
    source: &'a Automation,
    handles: BTreeMap<i64, (f64, f64)>,
}

impl<'a> Curve<'a> {
    pub fn new(source: &'a Automation) -> Result<Self, String> {
        let mut curve = Self {
            source,
            handles: BTreeMap::new(),
        };
        let Some(raw) = source.extra.get("curveHandles") else {
            return Ok(curve);
        };
        let values = raw
            .as_array()
            .ok_or("Invalid instrument dynamics curve handles")?;
        let (triples, suffix) = values.as_chunks::<3>();
        if !suffix.is_empty() {
            return Err("Invalid instrument dynamics curve handles".into());
        }
        for [at, fraction, height] in triples {
            let time = at
                .as_i64()
                .ok_or("Invalid instrument dynamics handle time")?;
            let number = |v: &serde_json::Value| {
                v.as_f64()
                    .map(|n| n as f32)
                    .filter(|n| n.is_finite())
                    .map(f64::from)
            };
            let fraction = number(fraction).ok_or("Invalid instrument dynamics handle ratio")?;
            let height = number(height).ok_or("Invalid instrument dynamics handle offset")?;
            if height.abs() >= f64::from(0.0001f32) {
                curve.handles.insert(time, (fraction, height));
            }
        }
        Ok(curve)
    }

    pub fn sample(&self, position: i64, default: f32) -> f32 {
        let points = &self.source.points;
        let interpolate = || self.source.sample(position, default);
        if self.handles.is_empty()
            || self.source.mode == "cosine"
            || (self.source.mode == "cubic" && points.len() > 2)
        {
            return interpolate();
        }
        let right = match points.binary_search_by_key(&position, |p| p.0) {
            Err(i) if i > 0 && i < points.len() => i,
            _ => return interpolate(),
        };
        let (start, from) = points[right - 1];
        let Some(&(ratio, offset)) = self.handles.get(&start) else {
            return interpolate();
        };
        let (end, to) = points[right];
        let width = (i128::from(end) - i128::from(start)) as f64;
        let x = (i128::from(position) - i128::from(start)) as f64;
        let from = from as f32;
        let to = to as f32;
        let knot = width * ratio;
        let y = f64::from(from) + f64::from(to - from) * ratio + offset;
        let left = (y - f64::from(from)) / knot;
        let right = (f64::from(to) - y) / (width - knot);
        let tangent = if left * right > 0. {
            3. * width / ((2. * width - knot) / left + (width + knot) / right)
        } else {
            0.
        };
        if x <= knot {
            hermite(x, knot, f64::from(from), y, left, tangent)
        } else {
            hermite(x - knot, width - knot, y, f64::from(to), tangent, right)
        }
    }
}

fn hermite(x: f64, width: f64, from: f64, to: f64, left: f64, right: f64) -> f32 {
    let t = x / width;
    let s = 1. - t;
    (s * s * ((1. + 2. * t) * from + x * left) + t * t * ((3. - 2. * t) * to - s * width * right))
        as f32
}
