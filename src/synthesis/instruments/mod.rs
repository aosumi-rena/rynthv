mod backend;
mod native;
mod runtime;
mod mixing;
pub(crate) use mixing::DryInstrumentMix;
mod performance;
mod pitch;
pub use pitch::{PitchEdits,PitchVoice};
mod note_dynamics;
pub use performance::transpose as tuning_transposition;
pub fn players(reference:&crate::model::GroupRef)->Result<usize,String> {
    reference.extra.get("voice").and_then(|v|v.get("choirNumStems"))
        .map_or(Ok(1),|v|v.as_u64().filter(|n|(1..=128).contains(n))
            .map(|n|n as usize).ok_or_else(||"Invalid instrument player count".into()))
}
pub mod microphones;
pub mod rooms;
pub mod direction;
pub mod rewrite;
mod settings;
use crate::model::InstrumentSelection;
pub use runtime::Instruments;
use serde::{Deserialize, Serialize};
pub use settings::*;
use std::path::PathBuf;

pub fn validate_waveform(path: &std::path::Path, accept_any_v4_signature: bool) -> Result<(), String> {
    runtime::WaveFile::read(path.to_path_buf())?;
    native::open_waveform(path, accept_any_v4_signature).map(|_| ())
}

pub fn scan_directory(root: PathBuf, accept_any_v4_signature: bool) -> Result<Catalog, String> {
    let settings = InstrumentSettings {sources:vec![root],accept_any_v4_signature,..Default::default()};
    native::scan(&settings,std::sync::Arc::default())
}

pub fn preview(
    entry: &Entry, notes: Vec<serde_json::Value>, accept_any_v4_signature: bool,
) -> Result<Vec<f32>,String> {
    let settings = InstrumentSettings {accept_any_v4_signature,..Default::default()};
    preview_with_mix(entry, notes, &settings, None, None)
}

pub struct InstrumentPreview {
    pub pcm: Vec<f32>,
    pub pitch_hz: Vec<f32>,
    pub controls: Vec<EffectiveNote>,
    pub preparation_seconds: f64,
    pub first_pcm_seconds: f64,
}

pub fn preview_with_mix(
    entry: &Entry, notes: Vec<serde_json::Value>, settings: &InstrumentSettings,
    room: Option<&str>, mic_params: Option<&serde_json::Value>,
) -> Result<Vec<f32>,String> {
    preview_with_pitch(entry, notes, settings, room, mic_params).map(|preview| preview.pcm)
}

pub fn preview_with_pitch(
    entry: &Entry, mut notes: Vec<serde_json::Value>, settings: &InstrumentSettings,
    room: Option<&str>, mic_params: Option<&serde_json::Value>,
) -> Result<InstrumentPreview,String> {
    let started = std::time::Instant::now();
    let cancel: std::sync::Arc<std::sync::atomic::AtomicBool> = std::sync::Arc::default();
    let onsets:std::collections::BTreeSet<_>=notes.iter().filter_map(|n|n.get("start").and_then(serde_json::Value::as_i64)).collect();
    let ends:std::collections::BTreeSet<_>=notes.iter().filter_map(|n|
        n.get("start")?.as_i64()?.checked_add(n.get("length")?.as_i64()?)).collect();
    for note in &mut notes {
        let start=note.get("start").and_then(serde_json::Value::as_i64);
        let end=start.and_then(|s|s.checked_add(note.get("length")?.as_i64()?));
        let object=note.as_object_mut().ok_or("Invalid instrument preview note")?;
        object.insert("linked_before".into(),serde_json::Value::Bool(start.is_some_and(|s|ends.contains(&s))));
        object.insert("linked_after".into(),serde_json::Value::Bool(end.is_some_and(|e|onsets.contains(&e))));
    }
    let config = microphones::Configuration::read(mic_params, &entry.microphones, entry.room.as_deref())?;
    let room = match room {
        Some(value) if value.trim().is_empty() => return Err("Expected a room name".into()),
        _ => room.unwrap_or(&config.room.name),
    };
    let mut microphones = native::room_stream::RoomStream::new(
        &entry.main, &config.mix(&entry.microphones), room, settings.room_pack().as_deref(),
        settings.accept_any_v4_signature, &[1],
    )?;
    let mut source = native::prepare(settings,entry,notes,0,1,cancel.clone(),None)?;
    let preparation_seconds = started.elapsed().as_secs_f64();
    let gain = 10f32.powf(0.45000001788139343);
    let model_gain = performance::model_gain(entry.gain_db);
    let mut pcm = Vec::new();
    let mut first_pcm_seconds = None;
    let mut collect = |_, mut audio: Vec<f32>| {
        if !audio.is_empty() && first_pcm_seconds.is_none() {
            first_pcm_seconds = Some(started.elapsed().as_secs_f64());
        }
        pcm.append(&mut audio);
        Ok(())
    };
    let mut mix = |_,audio: Vec<f32>| {
        let (input,_) = audio.as_chunks::<8>();
        let frames = input.iter().map(|channels| std::array::from_fn(|i| {
            let primary = channels[i]*gain;
            let aspiration = channels[4+i]*gain;
            primary*model_gain + aspiration*model_gain
        })).collect();
        microphones.feed(&[frames],input.len(),false,&cancel,&mut collect)
    };
    while !source.advance(cancel.clone(),&mut mix)? {}
    microphones.feed(&[Vec::new()],0,true,&cancel,&mut collect)?;
    Ok(InstrumentPreview {
        pcm,
        pitch_hz: source.pitch,
        controls: source.controls,
        preparation_seconds,
        first_pcm_seconds: first_pcm_seconds.unwrap_or_else(|| started.elapsed().as_secs_f64()),
    })
}

#[derive(Clone, Debug, Serialize)]
pub struct EffectiveNote {
    pub id: crate::model::EntityId,
    pub dynamic: f32,
    pub articulations: Vec<String>,
    pub vibrato_hz: Option<f32>,
    pub vibrato_phase: Option<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MicrophonePlacement {
    pub position: [f32; 3],
    pub kind: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub selection: InstrumentSelection,
    pub name: String,
    #[serde(default)]
    pub vendor: String,
    pub main: PathBuf,
    pub auxiliary: Option<PathBuf>,
    pub pitch_range: Option<[i32; 2]>,
    #[serde(default)]
    pub gain_db: f32,
    pub microphones: Vec<String>,
    #[serde(default)]
    pub close_microphones: std::collections::BTreeMap<String, MicrophonePlacement>,
    pub identity: String,
    #[serde(default)]
    pub room: Option<String>,
    #[serde(default)]
    pub artwork: Option<PathBuf>,
    #[serde(default)]
    pub explicit_vibrato: bool,
    #[serde(default)]
    pub articulations: Vec<String>,
    #[serde(default)]
    pub auxiliary_articulations: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnavailableRevision {
    pub selection: InstrumentSelection,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub entries: Vec<Entry>,
    pub warnings: Vec<String>,
    pub unavailable: Vec<UnavailableRevision>,
}
pub mod articulation;
mod vibrato;
