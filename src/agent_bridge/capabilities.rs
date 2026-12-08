use super::{Failure, INVALID, Request, Result};
use serde_json::{Map, Value, json};

struct Action {
    kind: &'static str,
    name: &'static str,
    description: &'static str,
    required: &'static [&'static str],
    optional: &'static [&'static str],
    context_for: &'static [&'static str],
}
const TRACK: &[&str] = &["trackIndex"];
const GROUP: &[&str] = &["trackIndex", "groupIndex"];
const NOTE: &[&str] = &["trackIndex", "groupIndex", "noteIndex"];
const PAGE: &[&str] = &["start", "limit"];
const fn action(
    kind: &'static str,
    name: &'static str,
    description: &'static str,
    required: &'static [&'static str],
    optional: &'static [&'static str],
    context_for: &'static [&'static str],
) -> Action {
    Action {
        kind,
        name,
        description,
        required,
        optional,
        context_for,
    }
}
const ACTIONS: &[Action] = &[
    action(
        "query",
        "get_audio_tempo",
        "Read saved audio tempo and page through beat positions in source seconds.",
        TRACK,
        PAGE,
        &[],
    ),
    action(
        "query",
        "get_instrument_articulations",
        "Page through articulations declared by the selected instrument.",
        TRACK,
        PAGE,
        &[],
    ),
    action(
        "query",
        "get_group",
        "Inspect a group reference and its sharing status.",
        GROUP,
        &[],
        &["unlink_group"],
    ),
    action(
        "command",
        "unlink_group",
        "Make one shared group reference independent.",
        GROUP,
        &[],
        &[],
    ),
    action("query", "ping", "Check the running editor.", &[], &[], &[]),
    action(
        "query",
        "get_project",
        "Read the current project summary.",
        &[],
        &[],
        &[],
    ),
    action(
        "query",
        "list_tracks",
        "Page through project tracks.",
        &[],
        PAGE,
        &[],
    ),
    action(
        "query",
        "get_track",
        "Inspect one track.",
        TRACK,
        &[],
        &["rename_track"],
    ),
    action(
        "query",
        "list_groups",
        "Page through group references, including the main group at index 1.",
        TRACK,
        PAGE,
        &[],
    ),
    action(
        "query",
        "get_group_notes",
        "Page through notes in one group reference.",
        GROUP,
        PAGE,
        &[],
    ),
    action(
        "query",
        "get_note",
        "Inspect one note.",
        NOTE,
        &[],
        &["set_note"],
    ),
    action(
        "query",
        "get_track_mixer",
        "Inspect the track mixer.",
        TRACK,
        &[],
        &["set_track_mixer"],
    ),
    action(
        "query",
        "get_instrument",
        "Inspect an instrument track and its ambient seed.",
        TRACK,
        &[],
        &["set_instrument_seed"],
    ),
    action(
        "query",
        "get_rendered_instrument_pitch",
        "Read published instrument pitch frames in Hz at 200 Hz.",
        GROUP,
        &["start", "limit", "memberIndex", "voiceIndex"],
        &[],
    ),
    action(
        "command",
        "rename_track",
        "Rename one track.",
        &["trackIndex", "name"],
        &[],
        &[],
    ),
    action(
        "command",
        "set_note",
        "Set pitch or lyrics on a uniquely referenced note.",
        NOTE,
        &["pitch", "lyrics"],
        &[],
    ),
    action(
        "command",
        "set_track_mixer",
        "Set one or more mixer controls.",
        TRACK,
        &["gainDecibel", "pan", "mute", "solo"],
        &[],
    ),
    action(
        "command",
        "set_instrument_seed",
        "Set the instrument track's ambient seed.",
        &["trackIndex", "ambientSeed"],
        &[],
        &[],
    ),
];

enum Field {
    Integer(u64, u64),
    Number(f64, f64),
    Text(usize, usize),
    Bool,
}
fn field(name: &str) -> Field {
    match name {
        "gainDecibel" => Field::Number(-48., 12.),
        "pan" => Field::Number(-1., 1.),
        "pitch" => Field::Integer(0, 127),
        "ambientSeed" => Field::Integer(0, u32::MAX.into()),
        "limit" => Field::Integer(1, 128),
        "lyrics" => Field::Text(0, 256),
        "name" => Field::Text(1, 128),
        "mute" | "solo" => Field::Bool,
        _ => Field::Integer(1, i32::MAX as u64),
    }
}
impl Field {
    fn schema(&self) -> Value {
        match self {
            Self::Integer(lo, hi) => json!({"type":"integer","minimum":lo,"maximum":hi}),
            Self::Number(lo, hi) => json!({"type":"number","minimum":lo,"maximum":hi}),
            Self::Text(lo, hi) => json!({"type":"string","minLength":lo,"maxLength":hi}),
            Self::Bool => json!({"type":"boolean"}),
        }
    }
    fn accepts(&self, v: &Value) -> bool {
        match *self {
            Self::Integer(lo, hi) => v.as_u64().is_some_and(|n| (lo..=hi).contains(&n)),
            Self::Number(lo, hi) => v.as_f64().is_some_and(|n| (lo..=hi).contains(&n)),
            Self::Text(lo, hi) => v.as_str().is_some_and(|s| {
                (lo..=hi).contains(&s.chars().count()) && !s.chars().any(char::is_control)
            }),
            Self::Bool => v.is_boolean(),
        }
    }
}
impl Action {
    fn minimum(&self) -> usize {
        self.required.len() + usize::from(matches!(self.name, "set_note" | "set_track_mixer"))
    }
}
pub fn manifest() -> Value {
    Value::Array(ACTIONS.iter().map(|a|{
        let props:Map<_,_>=a.required.iter().chain(a.optional).map(|&k|(k.into(),field(k).schema())).collect();
        json!({"kind":a.kind,"action":a.name,"description":a.description,"writes":a.kind=="command","contextFor":a.context_for,
            "schema":{"type":"object","properties":props,"required":a.required,"additionalProperties":false,"minProperties":a.minimum()}})
    }).collect())
}
pub fn validate(q: &Request) -> Result<()> {
    let a = ACTIONS
        .iter()
        .find(|a| a.kind == q.kind && a.name == q.action)
        .ok_or(Failure("UNSUPPORTED_ACTION", "Unknown bridge action"))?;
    let args = q.args.as_object().ok_or(INVALID)?;
    if args.len() < a.minimum()
        || a.required.iter().any(|&k| !args.contains_key(k))
        || args.iter().any(|(k, v)| {
            !(a.required.contains(&k.as_str()) || a.optional.contains(&k.as_str()))
                || !field(k).accepts(v)
        })
    {
        return Err(INVALID);
    }
    Ok(())
}
