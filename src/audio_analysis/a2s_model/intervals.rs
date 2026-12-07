use std::{fs, path::Path};

use super::message;

struct Branch<'a> {
    count: u64,
    end: usize,
    edges: &'a [u8],
}

pub struct IntervalTrie(Vec<u8>);

impl IntervalTrie {
    pub fn load(path: &Path) -> Result<Self, String> {
        let table = Self(fs::read(path).map_err(message)?);
        let mut offset = 0;
        while offset < table.0.len() {
            let branch = table.at(offset).ok_or("Invalid pitch interval table")?;
            let end = branch.end;
            if branch.edges.chunks_exact(5).any(|edge| {
                let child = u32::from_le_bytes(edge[1..].try_into().unwrap()) as usize;
                child < end || child >= table.0.len()
            }) {
                return Err("Invalid pitch interval link".into());
            }
            offset = end;
        }
        table
            .at(0)
            .filter(|b| b.count > 0)
            .ok_or("Empty pitch interval table")?;
        Ok(table)
    }

    fn at(&self, offset: usize) -> Option<Branch<'_>> {
        let data = self.0.get(offset..)?;
        let entries = *data.first()? as usize;
        let width = match entries {
            0 => 2,
            1..=4 => 3,
            _ => 5,
        };
        let mut frequency = [0; 8];
        frequency[..width].copy_from_slice(data.get(1..1 + width)?);
        Some(Branch {
            count: u64::from_le_bytes(frequency),
            end: offset + 1 + width + entries * 5,
            edges: data.get(1 + width..1 + width + entries * 5)?,
        })
    }

    pub fn query_interval_log_prob(&self, keys: &[u8]) -> f64 {
        let Some((&target, history)) = keys.split_last() else {
            return 0.;
        };
        let lookup = |branch: &Branch<'_>, key: u8| -> Option<Branch<'_>> {
            let edge = branch.edges.chunks_exact(5).find(|e| e[0] == key)?;
            self.at(u32::from_le_bytes(edge[1..].try_into().unwrap()) as usize)
        };
        let root = self.at(0).unwrap();
        let base = lookup(&root, target).map_or(1, |b| b.count);
        let mut probability = base as f32 / root.count as f32;
        for start in (0..history.len()).rev() {
            let mut cursor = self.at(0).unwrap();
            let mut found = true;
            for &key in &history[start..] {
                if let Some(next) = lookup(&cursor, key) {
                    cursor = next;
                } else {
                    found = false;
                    break;
                }
            }
            if !found {
                break;
            }
            let count = cursor.count as f32;
            let observations = lookup(&cursor, target).map_or(0, |b| b.count) as f32;
            probability = (observations + 40. * probability) / (count + 40.);
        }
        (f64::from(probability) + 1e-10).ln()
    }
}
