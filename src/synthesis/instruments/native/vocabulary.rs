use super::super::articulation::{Row, Vocabularies};
use super::{
    Result,
    metadata::{Value, key},
};
use std::collections::BTreeMap;

const PITCH: &str = "05b00684ee99193d0277c67e2d9127d7";
const LATENT: &str = "a8d6181fbf323a1b94b5b2cd2b4786ff";
const AUX: &str = "e6db42f8367e8a8019d457fd12862774";

fn rows(value: &Value, width: usize) -> Option<Vec<Row>> {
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
    let channel = field(&|v| matches!(v, Value::Int(i) if *i == width as i64))?;
    let identifier = field(&|v| matches!(v, Value::Int(i) if *i == i64::from(u32::MAX)))?;
    let weight = field(&|v| matches!(v, Value::Float(x) if *x == 666.666))?;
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
    Some(result)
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
        let Some(pitch) = fields
            .get(&names[0])
            .and_then(|v| rows(v, Vocabularies::MAIN_CHANNELS))
        else {
            continue;
        };
        if selected.replace((fields, pitch)).is_some() {
            return Err("Ambiguous instrument articulation tables".into());
        }
    }
    let (fields, pitch): (&BTreeMap<_, _>, _) =
        selected.ok_or("Missing instrument articulation tables")?;
    let stage = |i: usize, width| fields.get(&names[i]).and_then(|v| rows(v, width));
    let latent =
        stage(1, Vocabularies::MAIN_CHANNELS).ok_or("Invalid latent articulation table")?;
    let auxiliary =
        stage(2, Vocabularies::AUXILIARY_CHANNELS).ok_or("Invalid auxiliary articulation table")?;
    if fields.iter().any(|(k, v)| {
        k != &names[2]
            && rows(v, Vocabularies::AUXILIARY_CHANNELS).is_some_and(|other| other != auxiliary)
    }) {
        return Err("Conflicting auxiliary articulation tables".into());
    }
    Ok(Vocabularies {
        pitch,
        latent,
        auxiliary,
    })
}
