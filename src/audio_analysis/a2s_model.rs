mod intervals;
mod phones;

pub use intervals::IntervalTrie;

use std::{fmt::Display, path::Path};

use crate::synthesis::{
    inference::{
        ModelRuntime, Sequence, UnaryOperator,
        ops::{
            range_normalizer::RangeNormalizer, softmax, standard_normalizer::StandardNormalizer,
        },
    },
    voice::{PhoneSet, PreparedModule, PreparedTree},
};

fn message(error: impl Display) -> String {
    error.to_string()
}

pub struct Audio2ScoreModel {
    graph: PreparedTree,
    layers: [usize; 16],
    languages: Vec<usize>,
    tables: [usize; 6],
    refinement: [usize; 3],
    pitch_stats: usize,
    pub trie: IntervalTrie,
    pub pool_factor: usize,
    pub frame_step_seconds: f64,
    pub stft_fft_size: usize,
    pub stft_win_size: usize,
    pub stft_hop_size: usize,
    pub stft_pad_left: usize,
    window_kind: u32,
}

#[derive(Default)]
pub struct AcousticOutputs {
    pub frames_5ms: usize,
    pub hidden: Vec<f32>,
    pub mean_mel_5ms: Vec<f32>,
    pub onset_prob: Vec<f32>,
    pub slur_prob: Vec<f32>,
    pub voicing_prob: Vec<f32>,
    pub lang_logits: Vec<f32>,
}

fn children<const N: usize>(tree: &PreparedTree, index: usize) -> Result<[usize; N], String> {
    tree.node(index)
        .map_err(message)?
        .children
        .as_slice()
        .try_into()
        .map_err(|_| "Unexpected audio score model layout".into())
}

impl Audio2ScoreModel {
    pub fn load(dnni_path: &Path) -> Result<Self, String> {
        let graph = PreparedTree::load_inline_model(dnni_path).map_err(message)?;
        let root = graph.root_index();
        let layers = children::<16>(&graph, root)?;
        let tables = children::<6>(&graph, layers[0])?;
        let refinement = children::<3>(&graph, layers[15])?;
        let [pitch_stats, _] = children::<2>(&graph, refinement[0])?;
        let bytes = |index| graph.payload(index).map_err(message);
        let scalar = |index| -> Result<[u8; 4], String> {
            bytes(index)?
                .as_ref()
                .try_into()
                .map_err(|_| "Invalid audio score model configuration".into())
        };
        let pool_factor = u32::from_le_bytes(scalar(root)?) as usize;
        let frame_step_seconds = f32::from_le_bytes(scalar(layers[0])?) as f64;
        let spec = bytes(tables[4])?;
        let spec: &[u8; 32] = spec
            .as_ref()
            .try_into()
            .map_err(|_| "Invalid audio score spectrum configuration")?;
        let [window_kind, fft, hop, win, left, _, _, _] =
            std::array::from_fn(|i| u32::from_le_bytes(spec[i * 4..i * 4 + 4].try_into().unwrap()));
        if pool_factor == 0
            || !(0.0..=1.).contains(&frame_step_seconds)
            || frame_step_seconds == 0.
            || hop == 0
            || win == 0
            || win > fft
            || !fft.is_power_of_two()
            || fft > 65536
        {
            return Err("Invalid audio score model geometry".into());
        }
        let projection = graph.affine(tables[5]).map_err(message)?;
        if projection.input_channels() != fft as usize / 2 + 1
            || projection.output_channels() != 72
            || graph
                .range_normalizer(tables[3])
                .map_err(message)?
                .channels()
                != 72
        {
            return Err("Incompatible audio score spectral projection".into());
        }
        let languages = graph.node(tables[0]).map_err(message)?.children.clone();
        let trie = IntervalTrie::load(&dnni_path.with_file_name("audio2score-b.bin"))?;
        let model = Self {
            graph,
            layers,
            tables,
            languages,
            refinement,
            pitch_stats,
            trie,
            pool_factor,
            frame_step_seconds,
            stft_fft_size: fft as usize,
            stft_hop_size: hop as usize,
            stft_win_size: win as usize,
            stft_pad_left: left as usize,
            window_kind,
        };
        model.multiphone_set()?;
        model.note_std_normalizer()?;
        Ok(model)
    }

    pub fn project_mel_frame(&self, spectrum: &[f32], bands: &mut [f32]) -> Result<(), String> {
        self.graph
            .affine(self.tables[5])
            .map_err(message)?
            .execute(spectrum, bands)
            .map_err(message)
    }

    pub fn stft_window_weights(&self) -> Result<Vec<f32>, String> {
        let size = self.stft_win_size;
        match self.window_kind {
            1 => Ok((0..size)
                .map(|i| {
                    (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / size as f64).cos()) as f32
                })
                .collect()),
            _ => Err("Unsupported audio score window".into()),
        }
    }

    pub fn note_std_normalizer(&self) -> Result<&StandardNormalizer, String> {
        self.graph
            .standard_normalizer(self.pitch_stats)
            .map_err(message)
    }
    pub fn acoustic_normalizer(&self) -> Result<&RangeNormalizer, String> {
        self.graph.range_normalizer(self.tables[3]).map_err(message)
    }
    fn phones(&self, index: usize) -> Option<&PhoneSet> {
        match &self.graph.node(index).ok()?.module {
            PreparedModule::PhoneSet(phones) => Some(phones),
            _ => None,
        }
    }
    pub fn multiphone_set(&self) -> Result<&PhoneSet, String> {
        self.phones(self.tables[1])
            .ok_or_else(|| "Missing audio score phone inventory".into())
    }
    pub fn language_phone_set(&self, lang_index: usize) -> Option<&PhoneSet> {
        self.phones(*self.languages.get(lang_index)?)
    }

    pub fn forward_acoustic(&self, features: &[f32]) -> Result<AcousticOutputs, String> {
        if features.is_empty() {
            return Ok(AcousticOutputs::default());
        }
        let mut normalized = vec![0.; features.len()];
        self.acoustic_normalizer()?
            .normalize(features, &mut normalized, true)
            .map_err(message)?;
        let mean = normalized
            .chunks_exact(72)
            .map(|frame| frame[..70].iter().sum::<f32>() / 70.)
            .collect();
        let input = Sequence::from_values(72, normalized).map_err(message)?;
        let mut runtime = ModelRuntime::new(&self.graph);
        let mut apply = |slot: usize, seq: &Sequence| {
            runtime
                .execute(self.layers[slot], seq, true)
                .map_err(message)
        };
        let mut representation = apply(1, &input)?;
        if representation.channels != 256 {
            return Err("Invalid score encoder width".into());
        }
        let width = representation.channels;
        let pool = self.pool_factor.min(representation.frames);
        let groups = representation.frames / pool;
        let mut pooled = Sequence::zeros(groups, width).map_err(message)?;
        for (group, dst) in representation
            .values
            .chunks_exact(pool * width)
            .zip(pooled.values.chunks_exact_mut(width))
        {
            for frame in group.chunks_exact(width) {
                for (total, &x) in dst.iter_mut().zip(frame) {
                    *total += x;
                }
            }
            for x in dst {
                *x /= pool as f32;
            }
        }
        let first = apply(2, &pooled)?;
        let detail = apply(3, &first)?;
        if detail.values.len() != pooled.values.len() {
            return Err("Invalid score encoder residual".into());
        }
        for (x, &delta) in pooled.values.iter_mut().zip(&detail.values) {
            *x += delta;
        }
        let second = apply(4, &pooled)?;
        let mut change = apply(5, &second)?;
        if change.values.len() != detail.values.len() {
            return Err("Invalid score encoder residual".into());
        }
        for (x, earlier) in change.values.iter_mut().zip(detail.values) {
            *x += earlier;
        }
        for (index, row) in representation.values.chunks_exact_mut(width).enumerate() {
            let offset = (index / pool).min(groups - 1) * width;
            for (x, delta) in row.iter_mut().zip(&change.values[offset..offset + width]) {
                *x += delta;
            }
        }
        let mut probabilities = |head| -> Result<Vec<f32>, String> {
            let output = apply(head, &representation)?;
            let mut values = vec![0.; output.frames];
            UnaryOperator::Sigmoid
                .execute(&output.values, &mut values)
                .map_err(message)?;
            Ok(values)
        };
        let onset_prob = probabilities(11)?;
        let slur_prob = probabilities(12)?;
        let voicing_prob = probabilities(13)?;
        let mut languages = apply(14, &representation)?;
        for frame in languages.values.chunks_exact_mut(languages.channels) {
            softmax::execute(frame).map_err(message)?;
        }
        Ok(AcousticOutputs {
            frames_5ms: representation.frames,
            hidden: representation.values,
            mean_mel_5ms: mean,
            onset_prob,
            slur_prob,
            voicing_prob,
            lang_logits: languages.values,
        })
    }

    pub fn forward_pitch_refinement(
        &self,
        context: &[f32],
        observations: &[f32],
    ) -> Result<(Vec<f32>, Vec<f32>), String> {
        if context.len() % 10 != 0 || observations.len() != context.len() / 5 {
            return Err("Invalid note refinement inputs".into());
        }
        let raw = self
            .graph
            .execute_node(self.refinement[1], context)
            .map_err(message)?;
        let confidence = raw
            .into_iter()
            .map(|x| 0.01 + 1.0 / (1.0 + (-x).exp()))
            .collect();
        let correction = self
            .graph
            .execute_node(self.refinement[2], observations)
            .map_err(message)?;
        Ok((confidence, correction))
    }
}
