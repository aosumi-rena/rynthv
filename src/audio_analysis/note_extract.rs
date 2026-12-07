mod pitch;
mod score;

use super::a2s_model::Audio2ScoreModel;
use crate::{
    model::Language,
    synthesis::{
        audio::{AudioError, ChannelLayout, RenderedAudio, conversion},
        execution,
    },
};
use pitch::Pitch;
use rayon::prelude::*;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ExtractLanguage {
    Auto,
    English,
    Japanese,
    Cantonese,
    Mandarin,
    Spanish,
}

impl ExtractLanguage {
    pub const CHOICES: [Self; 6] = [
        Self::Auto,
        Self::Japanese,
        Self::Mandarin,
        Self::English,
        Self::Cantonese,
        Self::Spanish,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Japanese => "Japanese",
            Self::Mandarin => "Mandarin Chinese",
            Self::Cantonese => "Cantonese Chinese",
            Self::Spanish => "Spanish",
            Self::Auto => "Auto",
        }
    }

    pub fn model_index(self) -> Option<usize> {
        Self::CHOICES[1..].iter().position(|&lang| lang == self)
    }

    pub fn from_model_index(index: usize) -> Self {
        Self::CHOICES[1..]
            .get(index)
            .copied()
            .unwrap_or(Self::Japanese)
    }

    pub fn to_project_language(self) -> Language {
        match self {
            Self::Mandarin => Language::Mandarin,
            Self::Cantonese => Language::Cantonese,
            Self::English => Language::English,
            Self::Spanish => Language::Spanish,
            Self::Japanese | Self::Auto => Language::Japanese,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExtractNotesOptions {
    pub language: ExtractLanguage,
    pub enable_lyrics: bool,
    pub onset_sensitivity: i32,
    pub pitch_correction: bool,
    pub multithreaded: bool,
    pub transfer_pitch: bool,
}

impl Default for ExtractNotesOptions {
    fn default() -> Self {
        Self {
            language: ExtractLanguage::Auto,
            onset_sensitivity: 80,
            enable_lyrics: true,
            pitch_correction: true,
            multithreaded: true,
            transfer_pitch: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExtractedScore {
    pub detected_language: ExtractLanguage,
    pub notes: Vec<ExtractedNote>,
    pub pitch_curve_cents: Vec<(f64, f64)>,
}

#[derive(Debug, Clone)]
pub struct ExtractedNote {
    pub lyric: String,
    pub midi_pitch: i32,
    pub onset_seconds: f64,
    pub duration_seconds: f64,
    pub detune_cents: i32,
    pub is_slur: bool,
}

pub(super) fn checkpoint(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".to_owned())
    } else {
        Ok(())
    }
}

struct Frame {
    onset: f32,
    slur: f32,
    voice: f32,
    mel: f32,
}

struct Analysis {
    frames: Vec<Frame>,
    language: [f64; 5],
    hidden: Vec<f32>,
}

struct Spectrum<'a> {
    model: &'a Audio2ScoreModel,
    pcm: &'a [f32],
    window: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
}

struct Workspace {
    bins: Vec<Complex32>,
    scratch: Vec<Complex32>,
    power: Vec<f32>,
}

impl Spectrum<'_> {
    fn workspace(&self) -> Workspace {
        let n = self.fft.len();
        Workspace {
            bins: vec![Complex32::default(); n],
            scratch: vec![Complex32::default(); self.fft.get_inplace_scratch_len()],
            power: vec![0.; n / 2 + 1],
        }
    }

    fn frame(
        &self,
        frame: usize,
        pitch: Pitch,
        w: &mut Workspace,
        features: &mut [f32],
    ) -> Result<(), String> {
        w.bins.fill(Complex32::default());
        let padding = self.model.stft_pad_left;
        let base = frame * self.model.stft_hop_size;
        let offset = (w.bins.len() - self.window.len()) / 2;
        for (i, (bin, &window)) in w.bins[offset..].iter_mut().zip(&self.window).enumerate() {
            if let Some(&value) = (base + i)
                .checked_sub(padding)
                .and_then(|p| self.pcm.get(p))
            {
                bin.re = window * value;
            }
        }
        self.fft.process_with_scratch(&mut w.bins, &mut w.scratch);
        for (out, bin) in w.power.iter_mut().zip(&w.bins) {
            *out = bin.norm_sqr();
        }
        self.model.project_mel_frame(&w.power, features)?;
        let (pitch_channel, mel) = features.split_last_mut().ok_or("Empty feature row")?;
        for energy in mel {
            *energy = (energy.max(0.) + 1e-5).ln();
        }
        *pitch_channel = pitch.midi;
        Ok(())
    }

    fn analyze(
        &self,
        f0: &[Pitch],
        lyrics: bool,
        parallel: bool,
        cancel: &AtomicBool,
    ) -> Result<Analysis, String> {
        let model = self.model;
        let multiple = model.pool_factor.max(1);
        let frames_for = |seconds: f64| {
            ((seconds / model.frame_step_seconds).ceil() as usize).next_multiple_of(multiple)
        };
        let capacity = frames_for(20.);
        let overlap = frames_for(1.);
        let mut output = Analysis {
            frames: Vec::with_capacity(f0.len()),
            hidden: Vec::new(),
            language: [0.; 5],
        };
        for begin in (0..f0.len()).step_by(capacity) {
            checkpoint(cancel)?;
            let end = (begin + capacity).min(f0.len());
            let from = begin.saturating_sub(overlap);
            let until = (end + overlap).min(f0.len());
            let mut matrix = vec![0.; 72 * (until - from)];
            let fill = |w: &mut Workspace, (index, row): (usize, &mut [f32])| {
                checkpoint(cancel)?;
                self.frame(from + index, f0[from + index], w, row)
            };
            if parallel {
                matrix
                    .par_chunks_mut(72)
                    .enumerate()
                    .try_for_each_init(|| self.workspace(), fill)?;
            } else {
                let mut w = self.workspace();
                matrix
                    .chunks_mut(72)
                    .enumerate()
                    .try_for_each(|item| fill(&mut w, item))?;
            }
            let scores = model.forward_acoustic(&matrix)?;
            let first = begin - from;
            let stop = (end - from).min(scores.frames_5ms);
            if stop < first || stop - first != end - begin {
                return Err("Incomplete acoustic model frame sequence".into());
            }
            for i in first..stop {
                let voice = scores.voicing_prob[i];
                for (total, &weight) in output
                    .language
                    .iter_mut()
                    .zip(&scores.lang_logits[5 * i..5 * i + 5])
                {
                    *total += f64::from(voice) * f64::from(weight);
                }
                output.frames.push(Frame {
                    voice,
                    slur: scores.slur_prob[i],
                    onset: scores.onset_prob[i],
                    mel: scores.mean_mel_5ms[i],
                });
            }
            if lyrics {
                output
                    .hidden
                    .extend_from_slice(&scores.hidden[first * 256..stop * 256]);
            }
        }
        Ok(output)
    }
}

fn mono(audio: &RenderedAudio, rate: u32, cancel: &AtomicBool) -> Result<RenderedAudio, String> {
    if audio.sample_rate() == rate && audio.layout() == ChannelLayout::Mono {
        return Ok(audio.clone());
    }
    conversion::convert_with_checkpoint(audio, rate, ChannelLayout::Mono, || {
        if cancel.load(Ordering::Relaxed) {
            Err(AudioError::InvalidPcm("Cancelled".into()))
        } else {
            Ok(())
        }
    })
    .map_err(|e| {
        if cancel.load(Ordering::Relaxed) {
            "Cancelled".into()
        } else {
            e.to_string()
        }
    })
}

pub fn extract_notes_from_audio(
    audio: &RenderedAudio,
    options: &ExtractNotesOptions,
    model_path: &Path,
    cancel: &AtomicBool,
) -> Result<ExtractedScore, String> {
    execution::scope_parallelism(options.multithreaded, || {
        checkpoint(cancel)?;
        let model = Audio2ScoreModel::load(model_path)?;
        let rate = (model.stft_hop_size as f64 / model.frame_step_seconds).round() as u32;
        if rate == 0
            || model.stft_hop_size == 0
            || !model.frame_step_seconds.is_finite()
            || model.frame_step_seconds <= 0.
        {
            return Err("Invalid audio score model clock".into());
        }
        let signal = mono(audio, rate, cancel)?;
        let count = signal.frames() / model.stft_hop_size;
        if count < model.pool_factor.max(4) {
            return Err("Audio is too short to extract notes".into());
        }

        let tracking_signal = mono(&signal, 12000, cancel)?;
        let parallel = execution::parallel_enabled();
        let f0 = pitch::track(
            tracking_signal.samples(),
            12000,
            model.frame_step_seconds,
            count,
            parallel,
            cancel,
        )?;
        let peak = signal
            .samples()
            .iter()
            .map(|x| x.abs())
            .fold(0_f32, f32::max);
        let gain = 0.1 / peak.max(0.01);
        let pcm: Vec<_> = signal.samples().iter().map(|&x| x * gain).collect();
        let window = model.stft_window_weights()?;
        if window.is_empty() || window.len() > model.stft_fft_size {
            return Err("Invalid analysis window".into());
        }
        let spectrum = Spectrum {
            fft: FftPlanner::new().plan_fft_forward(model.stft_fft_size),
            model: &model,
            pcm: &pcm,
            window,
        };
        let heads = spectrum.analyze(&f0, options.enable_lyrics, parallel, cancel)?;
        score::assemble(&model, &heads, &f0, audio.start_seconds(), options, cancel)
    })
}
