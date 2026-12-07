use super::{Result, archive::Archive, program::Program, tensor::Tensor};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const MAX_ENTRIES: usize = 12;
const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(PartialEq, Eq)]
struct Input {
    tag: u32,
    shape: Vec<usize>,
    strides: Vec<isize>,
    offset: isize,
    real: Vec<u32>,
    imaginary: Option<Vec<u32>>,
}
#[derive(PartialEq, Eq)]
struct Key {
    program: [u8; 16],
    zero_gru: bool,
    bound: Vec<u32>,
    inputs: Vec<Input>,
}
struct Entry {
    key: Key,
    outputs: HashMap<u32, Tensor>,
    bytes: usize,
}
#[derive(Default)]
pub(super) struct Cache {
    entries: VecDeque<Entry>,
    bytes: usize,
}

impl Cache {

    fn get(&mut self, key: &Key) -> Option<HashMap<u32, Tensor>> {
        let index = self.entries.iter().position(|entry| &entry.key == key)?;
        let entry = self.entries.remove(index)?;
        let result = entry.outputs.clone();
        self.entries.push_back(entry);
        Some(result)
    }
    fn insert(&mut self, key: Key, outputs: HashMap<u32, Tensor>) {
        let bytes = key
            .inputs
            .iter()
            .map(|input| {
                input.real.len() * 4
                    + input.imaginary.as_ref().map_or(0, |v| v.len() * 4)
                    + input.shape.len() * 8
                    + input.strides.len() * 8
            })
            .sum::<usize>()
            + outputs
                .values()
                .map(|tensor| {
                    tensor.data.len() * 4 + tensor.imag.as_ref().map_or(0, |v| v.len() * 4)
                })
                .sum::<usize>();
        if bytes > MAX_BYTES {
            return;
        }
        while self.entries.len() >= MAX_ENTRIES || self.bytes + bytes > MAX_BYTES {
            let Some(entry) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= entry.bytes;
        }
        self.bytes += bytes;
        self.entries.push_back(Entry {
            key,
            outputs,
            bytes,
        });
    }
}

pub(super) fn run(
    archive: &Arc<Archive>,
    program: [u8; 16],
    inputs: Vec<(u32, Tensor)>,
    bound: &[u32],
    cancel: Arc<AtomicBool>,
) -> Result<HashMap<u32, Tensor>> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Instrument render cancelled".into());
    }
    let remaining = inputs.iter().try_fold(MAX_BYTES / size_of::<f32>(), |budget, (_, tensor)| {
        budget.checked_sub(tensor.data.len())?
            .checked_sub(tensor.imag.as_ref().map_or(0, |imag| imag.len()))
    });
    if remaining.is_none() {
        return Program::new(archive.clone(), program, cancel)?.run(inputs, bound);
    }
    let key = Key {
        program,
        zero_gru: crate::synthesis::execution::zero_gru_weights(),
        bound: bound.to_vec(),
        inputs: inputs
            .iter()
            .map(|(tag, tensor)| Input {
                tag: *tag,
                shape: tensor.shape.clone(),
                strides: tensor.strides.clone(),
                offset: tensor.offset,
                real: tensor.data.iter().map(|v| v.to_bits()).collect(),
                imaginary: tensor
                    .imag
                    .as_ref()
                    .map(|v| v.iter().map(|v| v.to_bits()).collect()),
            })
            .collect(),
    };
    if let Some(output) = archive
        .stages
        .lock()
        .ok()
        .and_then(|mut cache| cache.get(&key))
    {
        return Ok(output);
    }
    let result = Program::new(archive.clone(), program, cancel.clone())?.run(inputs, bound)?;
    if !cancel.load(Ordering::Relaxed)
        && let Ok(mut cache) = archive.stages.lock()
    {
        cache.insert(key, result.clone());
    }
    Ok(result)
}
