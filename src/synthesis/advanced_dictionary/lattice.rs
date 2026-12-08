use super::{DictionaryModel, schema::Syllable};
use std::collections::BTreeSet;

#[derive(Clone)]
pub(crate) struct Sound {
    pub language: String,
    pub symbol: String,
    pub ipa: Vec<String>,
    pub token: String,
    pub xsampa: bool,
    pub vowel: bool,
}
#[derive(Clone)]
struct Edge {
    consumed: usize,
    tokens: Vec<usize>,
    x: [f32; 6],
}
#[derive(Clone, Default)]
struct Path {
    score: f32,
    edges: Vec<(usize, usize, Vec<usize>)>,
}

impl DictionaryModel {
    fn distance(&self, a: &str, b: &str) -> f32 {
        if a == b {
            return 0.;
        }
        self.symbols
            .get(a)
            .zip(self.symbols.get(b))
            .map_or(1., |(&i, &j)| self.graph.distance[i][j])
    }
    fn mismatch(&self, target: &[String], real: &[&str]) -> f32 {
        let mut prev = (0..=real.len()).map(|i| i as f32).collect::<Vec<_>>();
        for (i, a) in target.iter().enumerate() {
            let mut next = vec![i as f32 + 1.];
            for (j, &b) in real.iter().enumerate() {
                next.push(
                    (prev[j + 1] + 1.)
                        .min(next[j] + 1.)
                        .min(prev[j] + self.distance(a, b)),
                );
            }
            prev = next;
        }
        prev[real.len()] / target.len().max(real.len()) as f32
    }
    fn edges(&self, rest: &[String], inventory: &[Sound]) -> Vec<Edge> {
        let mut seen = BTreeSet::new();
        let mut arcs = Vec::new();
        let mut add = |consumed: usize, tokens: Vec<usize>, expansion: bool| {
            if !seen.insert((consumed, tokens.clone())) {
                return;
            }
            let real: Vec<&str> = tokens
                .iter()
                .flat_map(|&r| inventory[r].ipa.iter().map(String::as_str))
                .collect();
            let target = &rest[..consumed];
            let mism = self.mismatch(target, &real);
            let x = [
                f32::from(self.graph.aspirated.contains(&target[0])),
                f32::from(
                    self.graph.aspirated.contains(real[0])
                        || self.graph.stop_like.contains(real[0]) && real.get(1) == Some(&"h"),
                ),
                if expansion { mism.min(0.5) } else { mism },
                tokens.len().saturating_sub(consumed) as f32,
                f32::from(target.iter().map(String::as_str).eq(real)),
                0.,
            ];
            arcs.push(Edge {
                consumed,
                tokens,
                x,
            });
        };
        for (i, phone) in inventory.iter().enumerate() {
            if let [atom] = phone.ipa.as_slice()
                && self.distance(&rest[0], atom) <= 0.55
            {
                add(1, vec![i], false);
            }
        }
        for length in 1..=4.min(rest.len()) {
            for (i, phone) in inventory.iter().enumerate() {
                if phone.ipa == rest[..length] {
                    add(length, vec![i], false);
                }
            }
        }
        for exp in self.graph.expansions.get(&rest[0]).into_iter().flatten() {
            let mut prefixes = vec![Vec::new()];
            for atom in exp {
                let options: Vec<_> = inventory
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.ipa.as_slice() == std::slice::from_ref(atom))
                    .take(2)
                    .map(|(i, _)| i)
                    .collect();
                prefixes = prefixes
                    .into_iter()
                    .flat_map(|p| {
                        options.iter().map(move |i| {
                            let mut q = p.clone();
                            q.push(*i);
                            q
                        })
                    })
                    .collect();
            }
            for row in prefixes {
                add(1, row, true);
            }
        }
        arcs
    }
    pub(crate) fn select(
        &self,
        syllable: &Syllable,
        inventory: &[Sound],
    ) -> Result<(Vec<usize>, Option<usize>, std::ops::Range<usize>), String> {
        let mut paths = vec![Vec::<Path>::new(); syllable.ipa.len() + 1];
        paths[0].push(Path::default());
        for pos in 0..syllable.ipa.len() {
            if paths[pos].is_empty() {
                continue;
            }
            let edges = self.edges(&syllable.ipa[pos..], inventory);
            if edges.is_empty() {
                continue;
            }
            let max = edges.iter().map(|e| e.x[4]).fold(0., f32::max);
            let mean = edges.iter().map(|e| e.x[1]).sum::<f32>() / edges.len() as f32;
            let prior = std::mem::take(&mut paths[pos]);
            let scores: Vec<_> = edges
                .iter()
                .map(|e| self.score(e.x, max, mean).map(|s| s * e.consumed as f32))
                .collect::<Result<_, _>>()?;
            for p in &prior {
                for (edge, score) in edges.iter().zip(&scores) {
                    let stop = pos + edge.consumed;
                    let value = p.score + score;
                    let bucket = &mut paths[stop];
                    let index = bucket.partition_point(|p| p.score >= value);
                    if index >= 8 {
                        continue;
                    }
                    let mut steps = p.edges.clone();
                    steps.push((pos, stop, edge.tokens.clone()));
                    bucket.insert(
                        index,
                        Path {
                            score: value,
                            edges: steps,
                        },
                    );
                    bucket.truncate(8);
                }
            }
        }
        let best = paths.last().and_then(|p| p.first()).ok_or_else(|| {
            format!(
                "No available phoneme sequence for {}",
                syllable.ipa.join(" ")
            )
        })?;
        let mut tokens = Vec::new();
        let mut nucleus = None;
        let mut onset = None;
        for (start, stop, edge) in &best.edges {
            if *stop <= syllable.nucleus {
                onset = Some(tokens.len() + edge.len() - 1);
            }
            if *start <= syllable.nucleus && syllable.nucleus < *stop {
                nucleus = Some(tokens.len()..tokens.len() + edge.len());
            }
            tokens.extend(edge);
        }
        Ok((
            tokens,
            onset,
            nucleus.ok_or("No nucleus in selected dictionary reading")?,
        ))
    }
}
