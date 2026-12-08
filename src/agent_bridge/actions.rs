mod insights;

use super::{EXPIRED, Failure, INVALID, MISSING, Request, Result, capabilities};
use crate::{
    editor::Editor,
    model::{Group, GroupRef, Note, Project, QUARTER, Track},
    synthesis::runtime::Runtime,
};
use serde_json::{Value, json};

pub(super) fn revision(e: &Editor) -> String {
    format!("{}:{}", e.instance, e.revision)
}
fn bounded(s: &str) -> String {
    s.chars().take(256).collect()
}
fn index(q: &Request, k: &str) -> usize {
    q.args[k].as_u64().unwrap_or(1) as usize - 1
}
fn page(q: &Request, total: usize) -> std::ops::Range<usize> {
    let first = index(q, "start").min(total);
    first..(first + q.args["limit"].as_u64().unwrap_or(32) as usize).min(total)
}
fn reference(t: &Track, i: usize) -> Result<&GroupRef> {
    if i == 0 {
        Ok(&t.main_ref)
    } else {
        t.groups.get(i - 1).ok_or(MISSING)
    }
}
fn group<'a>(p: &'a Project, t: &'a Track, i: usize) -> Result<(&'a GroupRef, &'a Group)> {
    let r = reference(t, i)?;
    Ok((r, p.group(&r.group_id).ok_or(MISSING)?))
}
fn track_row(t: &Track, i: usize) -> Value {
    json!({"trackIndex":i+1,"name":bounded(&t.name),"kind":if t.is_instrument(){"instrument"}else if t.is_instrumental(){"audio"}else{"voice"},
        "groupCount":t.groups.len()+1})
}
fn note_row(n: &Note, r: &GroupRef, i: usize) -> Value {
    json!({"noteIndex":i+1,"pitch":n.pitch,"lyrics":bounded(&n.lyrics),"phonemes":bounded(&n.phonemes),
        "onset":n.onset.to_string(),"duration":n.duration.to_string(),"absoluteOnset":n.onset.checked_add(r.blick_offset).map(|v|v.to_string())})
}
fn mixer(t: &Track) -> Value {
    json!({"gainDecibel":t.mixer.get("gainDecibel").and_then(Value::as_f64).unwrap_or(0.),
        "pan":t.mixer.get("pan").and_then(Value::as_f64).unwrap_or(0.),
        "mute":t.mixer.get("mute").and_then(Value::as_bool).unwrap_or(false),
        "solo":t.mixer.get("solo").and_then(Value::as_bool).unwrap_or(false)})
}
fn instrument(t: &Track) -> Result<Value> {
    let v = t
        .instrument
        .as_ref()
        .ok_or(Failure("WRONG_TRACK_TYPE", "Instrument track required"))?;
    Ok(
        json!({"ambientSeed":v.ambient_seed,"selection":v.selection.as_ref().map(|s|json!({
        "databaseId":bounded(&s.database_id),"revision":s.revision.to_string()}))}),
    )
}
fn target(q: &Request, e: &Editor) -> Result<Option<String>> {
    let scope = match q.action.as_str() {
        "get_group" | "unlink_group" => "group",
        "get_track" | "rename_track" => "track",
        "get_track_mixer" | "set_track_mixer" => "mixer",
        "get_instrument" | "set_instrument_seed" => "instrument",
        "get_note" | "set_note" => "note",
        _ => return Ok(None),
    };
    let t = e
        .project
        .tracks
        .get(index(q, "trackIndex"))
        .ok_or(MISSING)?;
    let mut target = format!("{}:{scope}:{}", e.instance, t.id);
    if scope == "group" {
        let r = reference(t, index(q, "groupIndex"))?;
        target.push_str(&format!(":{}", r.id));
    }
    if scope == "note" {
        let (r, g) = group(&e.project, t, index(q, "groupIndex"))?;
        let n = g.notes.get(index(q, "noteIndex")).ok_or(MISSING)?;
        target.push_str(&format!(":{}:{}", r.id, n.id));
    }
    Ok(Some(target))
}
fn read(q: &Request, e: &Editor, s: &Runtime) -> Result<Value> {
    let p = &e.project;
    match q.action.as_str() {
        "ping" => return Ok(json!({"host":"rynthv","protocolVersion":3})),
        "get_project" => {
            return Ok(
                json!({"trackCount":p.tracks.len(),"quarter":QUARTER,"tempoCount":p.time.tempo.len(),
            "meterCount":p.time.meter.len(),"dirty":e.dirty(),"canUndo":e.can_undo(),"canRedo":e.can_redo()}),
            );
        }
        "list_tracks" => {
            return Ok(
                json!({"total":p.tracks.len(),"tracks":page(q,p.tracks.len()).map(|i|track_row(&p.tracks[i],i)).collect::<Vec<_>>()}),
            );
        }
        _ => (),
    }
    let ti = index(q, "trackIndex");
    let t = p.tracks.get(ti).ok_or(MISSING)?;
    Ok(match q.action.as_str() {
        "get_group" | "unlink_group" => {
            let i = index(q, "groupIndex");
            let (r, g) = group(p, t, i)?;
            let shared = e.is_shared_group(r);
            json!({"trackIndex":ti+1,"groupIndex":i+1,"name":bounded(&g.name),"noteCount":g.notes.len(),
                "offset":r.blick_offset.to_string(),"begin":r.blick_absolute_begin.to_string(),"end":r.blick_absolute_end.to_string(),
                "shared":shared,"canUnlink":i!=0 && shared})
        }
        "get_audio_tempo" => insights::audio_tempo(q, t)?,
        "get_instrument_articulations" => insights::articulations(q, t, s)?,
        "get_track" | "rename_track" => track_row(t, ti),
        "get_track_mixer" | "set_track_mixer" => mixer(t),
        "get_instrument" | "set_instrument_seed" => instrument(t)?,
        "list_groups" => {
            let total = t.groups.len() + 1;
            let mut rows = Vec::new();
            for i in page(q, total) {
                let (r, g) = group(p, t, i)?;
                rows.push(json!({"groupIndex":i+1,"name":bounded(&g.name),"noteCount":g.notes.len(),
                    "offset":r.blick_offset.to_string(),"begin":r.blick_absolute_begin.to_string(),"end":r.blick_absolute_end.to_string()}));
            }
            json!({"total":total,"groups":rows})
        }
        "get_group_notes" | "get_note" | "set_note" => {
            let (r, g) = group(p, t, index(q, "groupIndex"))?;
            if q.action == "get_group_notes" {
                json!({"total":g.notes.len(),"notes":page(q,g.notes.len()).map(|i|note_row(&g.notes[i],r,i)).collect::<Vec<_>>()})
            } else {
                let i = index(q, "noteIndex");
                note_row(g.notes.get(i).ok_or(MISSING)?, r, i)
            }
        }
        "get_rendered_instrument_pitch" => {
            if !t.is_instrument() {
                return Err(Failure("WRONG_TRACK_TYPE", "Instrument track required"));
            }
            let r = reference(t, index(q, "groupIndex"))?;
            let output = s.instruments.outputs.get(&r.id).filter(|o| o.track == t.id);
            let busy = s.instruments.reference_busy(r.id);
            let Some(o) = output else {
                return Ok(json!({"available":false,"busy":busy,"total":0,"valuesHz":[]}));
            };
            if o.voices.is_empty() {return Ok(json!({"available":false,"busy":busy,"total":0,"valuesHz":[]}));}
            let voice=o.voices.get(index(q,"voiceIndex")).ok_or(MISSING)?;
            let values=voice.players.get(index(q,"memberIndex")).ok_or(MISSING)?;
            let range = page(q, values.len());
            json!({"available":!values.is_empty(),"busy":busy,"total":values.len(),"memberCount":voice.players.len(),"voiceCount":o.voices.len(),"noteCount":voice.notes.len(),
                "start":range.start+1,"originSeconds":o.origin,"frameSeconds":0.005,"valuesHz":&values[range]})
        }
        _ => return Err(INVALID),
    })
}
pub(super) fn dispatch(
    q: &Request,
    e: &mut Editor,
    s: &Runtime,
    busy: bool,
) -> Result<(Value, Option<String>)> {
    capabilities::validate(q)?;
    let target = target(q, e)?;
    if q.kind == "query" {
        if q.expected_revision.is_some() || q.target.is_some() || q.expected_effect.is_some() {
            return Err(INVALID);
        }
        if e.is_editing() && target.is_some() {
            return Err(Failure("BUSY", "An edit is in progress"));
        }
        return Ok((read(q, e, s)?, target));
    }
    if busy {
        return Err(Failure(
            "BUSY",
            "Finish the active editor interaction first",
        ));
    }
    if q.expected_revision.as_deref() != Some(revision(e).as_str()) {
        return Err(Failure("STALE_REVISION", "Query the target again"));
    }
    if target.is_none() || q.target != target {
        return Err(Failure(
            "TARGET_MISMATCH",
            "Query the intended target again",
        ));
    }
    if !matches!(
        q.expected_effect.as_deref(),
        Some("mustChange" | "allowAlreadySatisfied")
    ) {
        return Err(INVALID);
    }
    let ti = index(q, "trackIndex");
    let t = &e.project.tracks[ti];
    let mut native_note = None;
    let changed = match q.action.as_str() {
        "unlink_group" => {
            let i = index(q, "groupIndex");
            if i == 0 {
                return Err(Failure(
                    "INVALID_TARGET",
                    "The main group cannot be unlinked",
                ));
            }
            e.is_shared_group(group(&e.project, t, i)?.0)
        }
        "rename_track" => t.name != q.args["name"].as_str().unwrap(),
        "set_instrument_seed" => {
            t.instrument
                .as_ref()
                .ok_or(Failure("WRONG_TRACK_TYPE", "Instrument track required"))?
                .ambient_seed
                != q.args["ambientSeed"].as_u64().unwrap() as u32
        }
        "set_track_mixer" => {
            let current = mixer(t);
            ["gainDecibel", "pan", "mute", "solo"].into_iter().any(|k| {
                q.args.get(k).is_some_and(|v| {
                    if v.is_number() {
                        v.as_f64() != current[k].as_f64()
                    } else {
                        v != &current[k]
                    }
                })
            })
        }
        "set_note" => {
            let (r, g) = group(&e.project, t, index(q, "groupIndex"))?;
            if e.is_shared_group(r) {
                return Err(Failure(
                    "SHARED_GROUP",
                    "This group has multiple references",
                ));
            }
            let ni = index(q, "noteIndex");
            let n = g.notes.get(ni).ok_or(MISSING)?;
            native_note = Some((g.uuid.clone(), ni));
            q.args["lyrics"].as_str().is_some_and(|v| v != n.lyrics)
                || q.args["pitch"]
                    .as_i64()
                    .is_some_and(|v| v != i64::from(n.pitch))
        }
        _ => return Err(INVALID),
    };
    if !q.live() {
        return Err(EXPIRED);
    }
    if !changed && q.expected_effect.as_deref() == Some("mustChange") {
        return Err(Failure("NO_CHANGE", "The requested values are already set"));
    }
    if changed {
        match q.action.as_str() {
            "unlink_group" => {
                let r = reference(t, index(q, "groupIndex"))?;
                e.unlink_references(&[(t.id, r.id)]);
            }
            "rename_track" => e.rename_track(t.id, q.args["name"].as_str().unwrap().to_owned()),
            "set_instrument_seed" => {
                e.begin("Agent bridge");
                e.project.tracks[ti]
                    .instrument
                    .as_mut()
                    .unwrap()
                    .ambient_seed = q.args["ambientSeed"].as_u64().unwrap() as u32;
                e.finish();
            }
            "set_track_mixer" => {
                e.begin("调整混音");
                let mixer = &mut e.project.tracks[ti].mixer;
                for k in ["gainDecibel", "pan", "mute", "solo"] {
                    if let Some(v) = q.args.get(k) {
                        mixer.insert(k.into(), v.clone());
                    }
                }
                e.finish();
            }
            "set_note" => {
                let (id, i) = native_note.unwrap();
                e.begin("Agent bridge");
                let n = &mut e.project.group_mut(&id).unwrap().notes[i];
                if let Some(v) = q.args["pitch"].as_i64() {
                    n.pitch = v as i32;
                }
                if let Some(v) = q.args["lyrics"].as_str().filter(|v| *v != n.lyrics) {
                    n.lyrics = v.into();
                    n.phonemes.clear();
                    n.attributes.remove("phonemes");
                }
                e.finish();
            }
            _ => unreachable!(),
        }
    }
    Ok((json!({"changed":changed,"readback":read(q,e,s)?}), target))
}
