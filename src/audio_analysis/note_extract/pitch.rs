use rayon::prelude::*;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{
    ops::RangeInclusive,
    sync::{Arc, atomic::AtomicBool},
};

use super::checkpoint;

#[derive(Clone, Copy)]
pub(super) struct Pitch {
    pub midi: f32,
    pub voiced: bool,
}

#[derive(Clone, Copy)]
struct Candidate {
    midi: Option<f32>,
    mass: f32,
}

struct Detector<'a> {
    pcm: &'a [f32],
    rate: u32,
    lags: RangeInclusive<usize>,
    window: usize,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
}

struct Work {
    spectrum: Vec<Complex32>,
    scratch: Vec<Complex32>,
    energy: Vec<f64>,
    difference: Vec<f32>,
}

impl Detector<'_> {
    fn workspace(&self) -> Work {
        Work {
            spectrum: vec![Complex32::default(); self.forward.len()],
            scratch: vec![
                Complex32::default();
                self.forward
                    .get_inplace_scratch_len()
                    .max(self.inverse.get_inplace_scratch_len())
            ],
            energy: vec![0.; self.window + 1],
            difference: vec![1.; self.lags.end() + 2],
        }
    }

    fn candidates(&self, work: &mut Work, center: usize) -> Vec<Candidate> {
        let spectrum = &mut work.spectrum;
        spectrum.fill(Complex32::default());
        let half = self.window / 2;
        for (i, x) in spectrum[..self.window].iter_mut().enumerate() {
            let s = (center + i)
                .checked_sub(half)
                .and_then(|j| self.pcm.get(j))
                .copied()
                .unwrap_or_default();
            x.re = s;
            work.energy[i + 1] = f64::from(s).mul_add(f64::from(s), work.energy[i]);
        }
        let power = work.energy[self.window];
        if power <= f64::from(f32::EPSILON) {
            return vec![Candidate {
                midi: None,
                mass: 1.,
            }];
        }

        self.forward
            .process_with_scratch(spectrum, &mut work.scratch);
        for value in &mut *spectrum {
            *value = Complex32::new(value.norm_sqr(), 0.);
        }
        self.inverse
            .process_with_scratch(spectrum, &mut work.scratch);
        let fft_size = spectrum.len() as f64;
        let curve = &mut work.difference;
        let mut cumulative = 0.;
        for lag in 1..curve.len() {
            let overlap = self.window - lag;
            let correlation = f64::from(spectrum[lag].re) / fft_size;
            let difference = ((work.energy[overlap] + power - work.energy[lag] - 2. * correlation)
                / overlap as f64)
                .max(0.);
            cumulative += difference;
            curve[lag] = if cumulative > 0. {
                (lag as f64 * difference / cumulative) as f32
            } else {
                1.
            };
        }
        let mut choices = Vec::new();
        let mut assigned = 0.;
        for lag in self.lags.clone() {
            let (before, trough, after) = (curve[lag - 1], curve[lag], curve[lag + 1]);
            if trough > before || trough >= after {
                continue;
            }
            let threshold = trough.clamp(0., 1.);
            let probability = (1. - threshold).powi(18) * (1. + 18. * threshold);
            if probability <= assigned + 1e-6 {
                continue;
            }
            let curvature = before + after - 2. * trough;
            let delta = if curvature > 0. {
                ((before - after) / (2. * curvature)).clamp(-0.5, 0.5)
            } else {
                0.
            };
            let hz = self.rate as f32 / (lag as f32 + delta);
            choices.push(Candidate {
                midi: Some(69. + 12. * (hz / 440.).log2()),
                mass: probability - assigned,
            });
            assigned = probability;
        }
        choices.push(Candidate {
            midi: None,
            mass: (1. - assigned).max(1e-6),
        });
        choices
    }
}

fn transition(a: Option<f32>, b: Option<f32>) -> f32 {
    match (a, b) {
        (Some(a), Some(b)) => 0.65 * (a - b).abs().min(12.),
        (None, None) => 0.,
        _ => 2.75,
    }
}

pub(super) fn track(
    pcm: &[f32],
    rate: u32,
    seconds_per_frame: f64,
    frames: usize,
    parallel: bool,
    cancel: &AtomicBool,
) -> Result<Vec<Pitch>, String> {
    checkpoint(cancel)?;
    let low = (rate as f64 / 1100.).floor().max(2.) as usize;
    let high = (rate as f64 / 40.).ceil() as usize;
    let window = high * 3;
    let nfft = (window * 2).next_power_of_two();
    let mut fft = FftPlanner::new();
    let detector = Detector {
        pcm,
        rate,
        lags: low..=high,
        window,
        forward: fft.plan_fft_forward(nfft),
        inverse: fft.plan_fft_inverse(nfft),
    };
    let observe = |w: &mut Work, frame: usize| {
        checkpoint(cancel)?;
        let center = (frame as f64 * seconds_per_frame * f64::from(rate)).round() as usize;
        Ok(detector.candidates(w, center))
    };
    let rows = if parallel {
        (0..frames)
            .into_par_iter()
            .map_init(|| detector.workspace(), observe)
            .collect::<Result<Vec<_>, String>>()?
    } else {
        let mut work = detector.workspace();
        (0..frames)
            .map(|frame| observe(&mut work, frame))
            .collect::<Result<Vec<_>, String>>()?
    };

    let mut back = Vec::with_capacity(rows.len());
    let mut costs: Vec<f32> = Vec::new();
    for (frame, row) in rows.iter().enumerate() {
        checkpoint(cancel)?;
        let mut next = Vec::with_capacity(row.len());
        let mut predecessors = Vec::with_capacity(row.len());
        for candidate in row {
            let (index, cost) = if frame == 0 {
                (0, 0.)
            } else {
                rows[frame - 1]
                    .iter()
                    .zip(&costs)
                    .enumerate()
                    .map(|(i, (previous, &c))| (i, c + transition(previous.midi, candidate.midi)))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap()
            };
            next.push(cost - candidate.mass.ln());
            predecessors.push(index);
        }
        costs = next;
        back.push(predecessors);
    }

    let mut path = vec![
        Pitch {
            midi: 60.,
            voiced: false
        };
        frames
    ];
    if let Some((mut state, _)) = costs.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)) {
        for frame in (0..frames).rev() {
            if let Some(midi) = rows[frame][state].midi {
                path[frame] = Pitch { midi, voiced: true };
            }
            state = back[frame][state];
        }
    }
    let mut previous: Option<usize> = None;
    for i in 0..path.len() {
        if !path[i].voiced {
            continue;
        }
        let right = path[i].midi;
        let start = previous.map_or(0, |p| p + 1);
        let left = previous.map_or(right, |p| path[p].midi);
        let length = (i + 1 - start) as f32;
        for (k, p) in path[start..i].iter_mut().enumerate() {
            p.midi = left + (right - left) * ((k + 1) as f32 / length);
        }
        previous = Some(i);
    }
    if let Some(p) = previous {
        let last = path[p].midi;
        for value in &mut path[p + 1..] {
            value.midi = last;
        }
    }
    Ok(path)
}
