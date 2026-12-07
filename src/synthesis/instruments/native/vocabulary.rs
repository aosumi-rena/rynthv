use super::super::articulation::{Row, Vocabularies};
use super::{
    Result,
    metadata::{Value, key},
};
use std::collections::BTreeMap;

const PITCH: &str = "05b00684ee99193d0277c67e2d9127d7";
const LATENT: &str = "a8d6181fbf323a1b94b5b2cd2b4786ff";
const AUX: &str = "e6db42f8367e8a8019d457fd12862774";

fn rows(value: &Value) -> Option<(Vec<Row>, usize)> {
    let Value::Array(items) = value else {
        return None;
    };
    let (Value::Map(layout), entries) = items.split_last()? else {
        return None;
    };
    if layout.len() != 3 || entries.is_empty() {
        return None;
    }
    let field = |test: &dyn Fn(&Value) -> bool| {
        layout
            .iter()
            .find_map(|(name, value)| test(value).then_some(name))
    };
    let identifier = field(&|v| matches!(v, Value::Int(i) if *i == i64::from(u32::MAX)))?;
    let weight = field(&|v| matches!(v, Value::Float(x) if *x == 666.666))?;
    let (channel, width) = layout.iter().find_map(|(name, value)| {
        let Value::Int(value) = value else { return None };
        let width = usize::try_from(*value).ok()?;
        (name != identifier && (1..=4096).contains(&width)).then_some((name, width))
    })?;
    let mut result = Vec::with_capacity(entries.len());
    for entry in entries {
        let Value::Map(fields) = entry else {
            return None;
        };
        let Value::Int(lane) = fields.get(channel)? else {
            return None;
        };
        let Value::Int(code) = fields.get(identifier)? else {
            return None;
        };
        let Value::Float(amount) = fields.get(weight)? else {
            return None;
        };
        let lane = usize::try_from(*lane).ok()?;
        let code = u32::try_from(*code).ok()?;
        if lane >= width || code == u32::MAX || !amount.is_finite() {
            return None;
        }
        result.push((lane, code, *amount as f32));
    }
    result.sort_by_key(|&(lane, code, _)| (lane, code));
    Some((result, width))
}

pub fn read(root: &Value, nonce: u64) -> Result<Vocabularies> {
    let names = [PITCH, LATENT, AUX].map(|id| key(id, nonce));
    let mut pending = vec![root];
    let mut selected = None;
    while let Some(node) = pending.pop() {
        let Value::Map(fields) = node else {
            continue;
        };
        pending.extend(fields.values());
        let Some(pitch) = fields.get(&names[0]).and_then(rows) else {
            continue;
        };
        if selected.replace((fields, pitch)).is_some() {
            return Err("Ambiguous instrument articulation tables".into());
        }
    }
    let (fields, (pitch, pitch_channels)): (&BTreeMap<_, _>, _) =
        selected.ok_or("Missing instrument articulation tables")?;
    let stage = |i: usize| fields.get(&names[i]).and_then(rows);
    let (latent, latent_channels) = stage(1).ok_or("Invalid latent articulation table")?;
    let (auxiliary, auxiliary_channels) = stage(2).ok_or("Invalid auxiliary articulation table")?;
    if auxiliary_channels != Vocabularies::AUXILIARY_CHANNELS {
        return Err("Invalid auxiliary articulation table".into());
    }
    if fields.iter().any(|(k, v)| {
        !names.contains(k)
            && rows(v).is_some_and(|(other, width)| width == auxiliary_channels && other != auxiliary)
    }) {
        return Err("Conflicting auxiliary articulation tables".into());
    }
    Ok(Vocabularies {
        pitch,
        latent,
        auxiliary,
        pitch_channels,
        latent_channels,
    })
}
