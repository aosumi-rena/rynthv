use std::{f64::consts::TAU, ops::Range};

use super::{
    Result,
    archive::Archive,
    fail,
    metadata::{self, Value},
    oscillators::remainder,
    random::{M, pcg},
    tensor::Tensor,
};

const SAMPLE_RATE: u64 = 48_000;
const HOP: u64 = 240;
const BASE: &str = "0092cc2fc61e60ca59d9fe86898ca0f7";
const TUNING: &str = "c82b8554550a7cc565c96d436d94afc1";
const CENTS: &str = "4b277445fca24083a117a4a77177f819";
const SIGMA: &str = "85cda92e99f059563accaa1333481786";

struct Sequence {
    state: u64,
    increment: u64,
}

impl Sequence {
    fn seeded(seed: u32, offset: u64, increment: u64) -> Self {
        Self {
            state: M.wrapping_mul(seed.into()).wrapping_add(offset),
            increment,
        }
    }

    fn word(&mut self) -> u64 {
        let old = self.state;
        self.state = old.wrapping_mul(M).wrapping_add(self.increment);
        pcg(old).into()
    }

    fn fraction(&mut self) -> f64 {
        let low = self.word();
        let bits = low | self.word() << 32;
        bits as f64 * 2f64.powi(-64)
    }

    fn gaussian(&mut self, spare: &mut Option<f64>) -> f64 {
        if let Some(x) = spare.take() {
            return x;
        }
        loop {
            let x = 2. * self.fraction() - 1.;
            let y = 2. * self.fraction() - 1.;
            let q = x * x + y * y;
            if x != 0. && y != 0. && q < 1. {
                let scale = (-2. * q.ln() / q).sqrt();
                *spare = Some(y * scale);
                return x * scale;
            }
        }
    }
}

pub(super) struct Resonance(Vec<(f32, f64)>);

impl Resonance {
    pub fn read(main: &Archive, seed: u32) -> Result<Self> {
        let (description, nonce) = metadata::description(main)?;
        let Value::Map(fields) = description else {
            return fail("Invalid instrument description");
        };
        let lookup = |field| fields.get(&metadata::key(field, nonce));
        let (base, tuning) = match (lookup(BASE), lookup(TUNING)) {
            (None, None) => return Ok(Self(Vec::new())),
            (Some(Value::Array(a)), Some(Value::Array(b))) if a.len() == b.len() => (a, b),
            _ => return fail("Invalid instrument resonance settings"),
        };
        let mean = metadata::key(CENTS, nonce);
        let sigma = metadata::key(SIGMA, nonce);
        let mut pitch = Sequence::seeded(seed, 0xa4b715db881dd192, 0xa48aa69f);
        let mut phase = Sequence::seeded(seed, 0x582f678a01cfd702, 0xa4a090a7);
        let mut spare = None;
        let mut channels = Vec::with_capacity(base.len());
        for (hz, spread) in base.iter().zip(tuning) {
            let frequency = scalar(Some(hz))?;
            let Value::Map(parameters) = spread else {
                return fail("Invalid instrument resonance spread");
            };
            let offset = scalar(parameters.get(&mean))?;
            let deviation = scalar(parameters.get(&sigma))?;
            if frequency < 0. {
                return fail("Invalid instrument resonance frequency");
            }
            let base_hz = frequency as f32;
            if base_hz == 0. {
                channels.push((0., 0.));
                continue;
            }
            let cents = offset + deviation * pitch.gaussian(&mut spare);
            let hz = (f64::from(base_hz) * (cents / 1200.).exp2()) as f32;
            if !(hz > 0. && hz < SAMPLE_RATE as f32 / 2.) {
                return fail("Instrument resonance frequency out of range");
            }
            channels.push((hz, phase.fraction()));
        }
        Ok(Self(channels))
    }

    pub fn width(&self) -> usize {
        2 * self.0.len()
    }

    pub fn block(&self, frames: Range<usize>) -> Tensor {
        let shape = vec![1, frames.len(), self.width()];
        let mut samples = Vec::with_capacity(frames.len() * self.width());
        for i in frames {
            for &(hz, start) in &self.0 {
                let phase = fractional_cycles(hz, i as u64 * HOP) + start;
                samples.push((TAU * remainder(phase, 1.)) as f32);
            }
            samples.extend(self.0.iter().map(|&(hz, _)| hz));
        }
        Tensor::new(shape, samples)
    }
}

fn scalar(value: Option<&Value>) -> Result<f64> {
    match value {
        Some(Value::Float(x)) if x.is_finite() => Ok(*x),
        Some(Value::Int(x)) => Ok(*x as f64),
        _ => fail("Invalid instrument resonance parameter"),
    }
}

fn fractional_cycles(hz: f32, sample: u64) -> f64 {
    let word = hz.to_bits();
    let exponent = word >> 23;
    let fraction = word & 0x7fffff;
    let significand = if exponent == 0 {
        fraction
    } else {
        fraction | 1 << 23
    };
    let numerator = u128::from(significand) * u128::from(sample);
    let shift = 150 - exponent.max(1);
    // For very small frequencies even the largest sample index is in the first cycle.
    if shift >= u128::BITS - u64::BITS + SAMPLE_RATE.leading_zeros() {
        return f64::from(hz) * sample as f64 / SAMPLE_RATE as f64;
    }
    let period = u128::from(SAMPLE_RATE) << shift;
    (numerator % period) as f64 / period as f64
}
