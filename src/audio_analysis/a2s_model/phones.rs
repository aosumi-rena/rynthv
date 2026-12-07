use std::rc::Rc;

use super::{Audio2ScoreModel, message};
use crate::synthesis::{
    inference::{ops::softmax, recurrent::GruState},
    voice::PreparedModule,
};

impl Audio2ScoreModel {
    pub fn decode_phonemes(
        &self,
        hidden: &[f32],
        frames: usize,
        segments: &[(usize, usize, bool)],
        language: usize,
    ) -> Result<Vec<Vec<String>>, String> {
        if segments.is_empty() {
            return Ok(Vec::new());
        }
        let local = self
            .language_phone_set(language)
            .ok_or("Unsupported phone language")?;
        let shared = self.multiphone_set()?;
        let eos = shared.symbols.len();
        let mut tokens = vec![None; eos + 1];
        for (i, name) in local.mapped_symbols.iter().enumerate() {
            if let Some(phone) = shared.lookup(name) {
                tokens[phone.stored_index].get_or_insert(i);
            }
        }
        let PreparedModule::Gru(decoder) =
            &self.graph.node(self.layers[8]).map_err(message)?.module
        else {
            return Err("Missing phone decoder recurrence".into());
        };
        let width = decoder.input_channels() / 2;
        if frames.checked_mul(width) != Some(hidden.len())
            || segments.iter().any(|&(a, b, _)| a >= b || b > frames)
        {
            return Err("Invalid phone decoder interval".into());
        }
        let language_code = self
            .graph
            .execute_node(self.layers[7], &[language as f32])
            .map_err(message)?;
        let mut embeddings = Vec::with_capacity(tokens.len());
        for token in 0..=eos {
            let mut row = self
                .graph
                .execute_node(self.layers[6], &[token as f32])
                .map_err(message)?;
            row.extend_from_slice(&language_code);
            let conditioning = self
                .graph
                .execute_node(self.layers[9], &row)
                .map_err(message)?;
            if conditioning.len() != width * 2 {
                return Err("Invalid phone decoder input width".into());
            }
            embeddings.push(conditioning);
        }
        let mut live = vec![PhonePath {
            segment: 0,
            previous: eos,
            has_nucleus: false,
            phone_count: 0,
            score: 0.,
            history: None,
            state: Rc::new(decoder.new_state()),
        }];
        let mut history = Vec::new();
        let mut best: Option<(f64, usize)> = None;
        let mut input = vec![0.; width * 2];
        const BEAM: usize = 8;
        while !live.is_empty() {
            let mut proposals = Vec::new();
            let mut successors = Vec::with_capacity(live.len());
            for (rank, path) in live.iter().enumerate() {
                let (begin, end, sung) = segments[path.segment];
                let context = [begin, end.min(frames - 1)]
                    .into_iter()
                    .flat_map(|i| &hidden[i * width..(i + 1) * width]);
                for ((x, &embedding), &audio) in input
                    .iter_mut()
                    .zip(&embeddings[path.previous])
                    .zip(context)
                {
                    *x = embedding + audio;
                }
                let mut state = (*path.state).clone();
                decoder.step(&input, &mut state).map_err(message)?;
                let scores = self
                    .graph
                    .execute_node(self.layers[10], state.hidden())
                    .map_err(message)?;
                if scores.len() != tokens.len() {
                    return Err("Invalid phone decoder vocabulary".into());
                }
                successors.push(Rc::new(state));
                let enabled = |token: usize| {
                    if token == eos {
                        return path.phone_count > 0 || sung;
                    }
                    if tokens[token].is_none() || path.phone_count >= 12 {
                        return false;
                    }
                    let class = shared.classes_by_symbol[token].as_str();
                    if !sung && path.phone_count == 0 {
                        return matches!(class, "silence" | "breath");
                    }
                    !(path.has_nucleus && nucleus(class))
                };
                let mut ids: Vec<usize> = (0..scores.len()).filter(|&i| enabled(i)).collect();
                let mut mass: Vec<f32> = ids.iter().map(|&i| scores[i]).collect();
                softmax::execute(&mut mass).map_err(message)?;
                proposals.extend(
                    ids.drain(..)
                        .zip(mass)
                        .filter(|(_, p)| *p > 0.)
                        .map(|(token, p)| (path.score + f64::from(p).ln(), rank, token)),
                );
            }
            proposals.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut next = Vec::with_capacity(BEAM);
            for (score, rank, token) in proposals {
                if best.is_some_and(|(finished, _)| score <= finished) {
                    break;
                }
                let parent = &live[rank];
                let boundary = token == eos;
                let segment = parent.segment + usize::from(boundary);
                let id = history.len();
                history.push((parent.history, token));
                if segment == segments.len() {
                    best = Some((score, id));
                    break;
                }
                next.push(PhonePath {
                    segment,
                    previous: token,
                    has_nucleus: !boundary
                        && (parent.has_nucleus || nucleus(&shared.classes_by_symbol[token])),
                    phone_count: if boundary { 0 } else { parent.phone_count + 1 },
                    score,
                    history: Some(id),
                    state: Rc::clone(&successors[rank]),
                });
                if next.len() == BEAM {
                    break;
                }
            }
            live = next;
        }
        let (_, last) = best.ok_or("No supported pronunciation for the selected language")?;
        let mut cursor = Some(last);
        let mut path = Vec::new();
        while let Some(i) = cursor {
            let (prev, token) = history[i];
            path.push(token);
            cursor = prev;
        }
        let mut result = vec![Vec::new(); segments.len()];
        let mut index = 0;
        for token in path.into_iter().rev() {
            if token == eos {
                index += 1;
            } else if let Some(local_id) = tokens[token] {
                result[index].push(local.symbols[local_id].clone());
            }
        }
        Ok(result)
    }
}

fn nucleus(class: &str) -> bool {
    matches!(class, "vowel" | "diphthong" | "silence")
}

struct PhonePath {
    segment: usize,
    previous: usize,
    has_nucleus: bool,
    phone_count: usize,
    score: f64,
    history: Option<usize>,
    state: Rc<GruState>,
}
