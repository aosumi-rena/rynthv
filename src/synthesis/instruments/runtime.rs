use super::{Catalog, Entry, InstrumentSettings, WaveformSource, backend};
use crate::model::Project;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
};

pub struct Output {
    pub track: u64,
    pub source: super::mixing::Source,
    pub voices: Vec<super::PitchVoice>,
    pub origin: f64,
    pub controls: BTreeMap<u64, super::EffectiveNote>,
}
struct Request {
    hash: u64,
    entry: Entry,
    notes: Vec<Value>,
    ambient: u32,
    players: usize,
    pitch: super::PitchEdits,
    offset: i64,
    prepared: Option<Box<backend::EnsembleStream>>,
    waveform: Result<Option<WaveFile>, String>,
}

#[derive(Clone, serde::Serialize)]
pub(super) struct WaveFile {
    path: std::path::PathBuf,
    length: u64,
    modified: std::time::SystemTime,
}

impl WaveFile {
    pub(super) fn read(path: std::path::PathBuf) -> Result<Self, String> {
        if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dnni")) {
            return Err("Select a DNNI waveform file".into());
        }
        let metadata = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        if !metadata.is_file() {
            return Err("Select a DNNI waveform file".into());
        }
        Ok(Self { path, length: metadata.len(), modified: metadata.modified().map_err(|e| e.to_string())? })
    }
}
enum Update { Pitch(usize,usize,Vec<u64>,Vec<f32>), Prepared(Vec<super::EffectiveNote>), Source(usize, Arc<[f32]>), Yield(Request), Complete }
struct Job {
    reference: u64,
    hash: u64,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<Update, String>>,
}
struct Scan {
    rx: Receiver<Result<Catalog, String>>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

#[derive(Default)]
pub struct Instruments {
    pub catalog: Catalog,
    pub scan_error: Option<String>,
    pub errors: BTreeMap<u64, String>,
    pub outputs: BTreeMap<u64, Output>,
    pub mixer: super::mixing::Mixer,
    mix_errors: BTreeMap<u64,String>,
    settings: InstrumentSettings,
    zero_gru_weights: bool,
    hashes: BTreeMap<u64, u64>,
    requests: BTreeMap<u64, Request>,
    scan: Option<Scan>,
    scan_started: bool,
    job: Option<Job>,
    pub pending: BTreeMap<u64, std::ops::Range<usize>>,
}

impl Instruments {
    pub fn waveform_override_path(
        &self,
        source: Option<&WaveformSource>,
    ) -> Result<Option<std::path::PathBuf>, String> {
        match source {
            Some(WaveformSource::File(path)) => Ok(Some(path.clone())),
            Some(WaveformSource::Instrument(selection)) => self.entry(selection)
                .map(|entry| Some(entry.main.clone()))
                .ok_or_else(|| "Instrument is not installed or selected".into()),
            None => Ok(None),
        }
    }

    fn waveform_source(&self) -> Result<Option<WaveFile>, String> {
        if !self.settings.waveform_override_enabled {
            return Ok(None);
        }
        let path = self.waveform_override_path(self.settings.waveform_override.as_ref())?
            .ok_or("Select a waveform override source")?;
        WaveFile::read(path).map(Some)
    }

    pub fn deferred(settings: InstrumentSettings) -> Self {
        Self {
            settings,
            ..Default::default()
        }
    }
    pub fn ensure_scan(&mut self, ctx: &eframe::egui::Context) {
        if !self.scan_started {
            self.rescan(ctx);
        }
    }
    pub fn new(settings: InstrumentSettings, ctx: &eframe::egui::Context) -> Self {
        let mut s = Self {
            settings,
            ..Default::default()
        };
        s.rescan(ctx);
        s
    }
    pub fn entry(&self, selection: &crate::model::InstrumentSelection) -> Option<&Entry> {
        self.catalog
            .entries
            .iter()
            .find(|e| e.selection == *selection)
    }
    pub fn for_track(&self, track: &crate::model::Track) -> Option<&Entry> {
        let config = track.instrument.as_ref()?;
        if let Some(selected) = &config.selection {
            return self.entry(selected);
        }
        let name = track.main_ref.database.get("name")?.as_str()?;
        let revision = track.main_ref.database.get("version")?.as_str()?.parse().ok()?;
        self.catalog
            .entries
            .iter()
            .filter(|entry| entry.name == name && entry.selection.revision == revision)
            .min_by_key(|entry| entry.auxiliary.is_none())
    }

    pub fn requested_selection(&self, track: &crate::model::Track) -> Option<crate::model::InstrumentSelection> {
        if let Some(selection) = &track.instrument.as_ref()?.selection {
            return Some(selection.clone());
        }
        let name = track.main_ref.database.get("name")?.as_str()?;
        let revision = track.main_ref.database.get("version")?.as_str()?.parse().ok()?;
        let mut ids = self.catalog.entries.iter().filter(|entry| entry.name == name)
            .map(|entry| &entry.selection.database_id);
        let database_id = ids.next()?;
        ids.all(|id| id == database_id).then(|| crate::model::InstrumentSelection {
            database_id: database_id.clone(), revision,
        })
    }

    fn load_error(&self, selection: &crate::model::InstrumentSelection) -> Option<String> {
        let mut errors: Vec<_> = self.catalog.unavailable.iter()
            .filter(|failure| &failure.selection == selection)
            .flat_map(|failure| failure.errors.iter().map(String::as_str))
            .collect();
        errors.sort_unstable();
        errors.dedup();
        (!errors.is_empty()).then(|| errors.join("\n"))
    }
    pub fn is_scanning(&self) -> bool {
        self.scan.is_some()
    }
    pub fn busy(&self) -> bool {
        self.job.is_some() || !self.requests.is_empty() || self.mixer.busy()
    }
    pub fn ready(&self) -> bool {
        !self.busy() && self.pending.is_empty() && self.errors.is_empty()
    }
    pub fn reference_busy(&self, id: u64) -> bool {
        self.requests.contains_key(&id) || self.job.as_ref().is_some_and(|j| j.reference == id) || self.mixer.reference_busy(id)
    }
    pub fn reset(&mut self) {
        self.job = None;
        self.requests.clear();
        self.hashes.clear();
        self.outputs.clear();
        self.errors.clear();
        self.mix_errors.clear();
        self.pending.clear();
        self.mixer.clear();
    }
    pub fn retry_errors(&mut self) {
        for id in self.errors.keys() {
            self.hashes.remove(id);
        }
        self.errors.clear();
    }
    pub fn rescan(&mut self, ctx: &eframe::egui::Context) {
        self.scan = None;
        self.scan_started = true;
        self.reset();
        self.catalog = Catalog::default();
        self.scan_error = None;
        let settings = self.settings.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        thread::spawn(move || {
            let _ = tx.send(backend::scan(&settings, stop));
            ctx.request_repaint();
        });
        self.scan = Some(Scan { rx, cancel });
    }
    pub fn configure(&mut self, settings: InstrumentSettings, ctx: &eframe::egui::Context) {
        let scan = settings.sources != self.settings.sources
            || settings.accept_any_v4_signature != self.settings.accept_any_v4_signature;
        let waveform = settings.waveform_override_enabled != self.settings.waveform_override_enabled
            || settings.waveform_override != self.settings.waveform_override;
        if settings != self.settings {
            self.settings = settings;
            if scan {
                self.rescan(ctx);
            } else if waveform {
                self.reset();
            }
        }
    }
    pub fn poll(&mut self, ctx: &eframe::egui::Context) -> bool {
        let mut changed = false;
        if let Some(result) = self.scan.as_ref().and_then(|r| match r.rx.try_recv() {
            Ok(v) => Some(v),
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("Instrument scanner stopped".into())),
            _ => None,
        }) {
            self.scan = None;
            match result {
                Ok(c) => self.catalog = c,
                Err(e) => self.scan_error = Some(e),
            };
            changed = true;
        }
        while let Some(result) = self.job.as_ref().and_then(|j| match j.rx.try_recv() {
            Ok(v) => Some(v),
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("Instrument renderer stopped".into()))
            }
            _ => None,
        }) {
            let job = self.job.as_ref().unwrap();
            let reference=job.reference;
            if self.hashes.get(&job.reference) == Some(&job.hash) {
                match result {
                    Ok(Update::Pitch(voice,player,notes,pitch)) => {
                        if let Some(output)=self.outputs.get_mut(&reference) {
                            output.source.control_frames=output.source.control_frames.max(pitch.len());
                            output.voices.resize_with(voice+1,Default::default);
                            let target=&mut output.voices[voice];
                            target.notes=notes;target.players.resize_with(player+1,Vec::new);
                            target.players[player]=pitch;
                        }
                    }
                    Ok(Update::Prepared(controls)) => {
                        if let Some(output)=self.outputs.get_mut(&reference) {
                            output.controls=controls.into_iter().map(|c|(c.id,c)).collect();
                        }
                    }
                    Ok(Update::Source(at,audio)) => {
                        if let Some(output)=self.outputs.get_mut(&reference) {
                            if let Err(error)=output.source.append(at,audio) {self.errors.insert(reference,error);self.job=None;}
                        }
                    }
                    Ok(Update::Yield(request)) => {self.requests.insert(reference,request);self.job=None;}
                    Ok(Update::Complete) => {
                        if let Some(output)=self.outputs.get_mut(&reference){output.source.complete=true;}
                        self.pending.remove(&reference);self.errors.remove(&reference);self.job=None;
                    }
                    Err(e) => {
                        self.errors.insert(reference, e);self.outputs.remove(&reference);self.pending.remove(&reference);self.job=None;
                    }
                }
            } else {self.job=None;}
            changed = true;
        }
        if self.job.is_none()
            && let Some(reference) = self.requests.iter().min_by_key(|(_,r)|r.offset+r.prepared.as_ref().map_or(0,|s|s.ready() as i64)).map(|(id,_)|*id)
        {
            let mut request=self.requests.remove(&reference).unwrap();
            let settings = self.settings.clone();
            let zero = self.zero_gru_weights;
            let cancel = Arc::new(AtomicBool::new(false));
            let stop = Arc::clone(&cancel);
            let wake = ctx.clone();
            let (tx, rx) = mpsc::channel();
            let hash = request.hash;
            thread::spawn(move || {
                let result=crate::synthesis::execution::scope_gru_weights(zero, || -> Result<Update,String> {
                    if request.prepared.is_none(){
                        let waveform = request.waveform.as_ref().map_err(Clone::clone)?
                            .as_ref().map(|source| source.path.as_path());
                        let prepared=backend::prepare_with_pitch(&settings,&request.entry,std::mem::take(&mut request.notes),request.ambient,request.players,stop.clone(),waveform,Some(&request.pitch),
                            &mut |voice,player,notes,pitch| {
                                tx.send(Ok(Update::Pitch(voice,player,notes.to_vec(),pitch.to_vec()))).map_err(|_|"Instrument render cancelled")?;
                                wake.request_repaint();Ok(())
                            })?;
                        tx.send(Ok(Update::Prepared(prepared.controls.clone()))).map_err(|_|"Instrument render cancelled")?;wake.request_repaint();
                        request.prepared=Some(Box::new(prepared));
                    }
                    let prepared=request.prepared.as_mut().unwrap();
                    let finished=prepared.advance(stop,&mut |at,pcm|{
                        tx.send(Ok(Update::Source(at,Arc::from(pcm)))).map_err(|_|"Instrument render cancelled")?;wake.request_repaint();Ok(())
                    })?;
                    if finished {Ok(Update::Complete)}
                    else {Ok(Update::Yield(request))}
                });
                let _=tx.send(result);
                wake.request_repaint();
            });
            self.job = Some(Job {
                reference,
                hash,
                cancel,
                rx,
            });
        }
        changed |= self.mixer.poll(&self.outputs, ctx);
        for (id,error) in self.mixer.errors() {self.errors.insert(id,error.clone());self.mix_errors.insert(id,error.clone());}
        changed
    }
    pub fn sync(
        &mut self,
        project: &Project,
        settings: InstrumentSettings,
        zero_gru_weights: bool,
        ctx: &eframe::egui::Context,
    ) {
        self.configure(settings, ctx);
        if self.zero_gru_weights != zero_gru_weights {
            self.zero_gru_weights = zero_gru_weights;
            self.reset();
        }
        for (id,error) in std::mem::take(&mut self.mix_errors) {
            if self.errors.get(&id)==Some(&error){self.errors.remove(&id);}
        }
        if project.tracks.iter().any(|t| t.is_instrument()) {
            self.ensure_scan(ctx);
        }
        let waveform = self.waveform_source();
        let mut retain = std::collections::BTreeSet::new();
        for track in &project.tracks {
            let Some(config) = &track.instrument else {
                continue;
            };
            let Some(entry) = self.for_track(track).cloned() else {
                let load_error = self.requested_selection(track).as_ref()
                    .and_then(|selection| self.load_error(selection));
                for reference in track.references() {
                    self.outputs.remove(&reference.id);
                    self.hashes.remove(&reference.id);
                    self.requests.remove(&reference.id);
                    if self.job.as_ref().is_some_and(|j| j.reference == reference.id) {
                        self.job = None;
                    }
                    if config.selection.is_none() && track.main_ref.database.get("name").is_none() {
                        continue;
                    }
                    if reference.mute
                        || !project
                            .group(&reference.group_id)
                            .is_some_and(|g| g.notes.iter().any(|n| !n.muted()))
                    {
                        continue;
                    }
                    retain.insert(reference.id);
                    if self.is_scanning() {
                        self.pending.insert(reference.id, 0..1);
                    } else {
                        self.pending.remove(&reference.id);
                        self.errors.insert(
                            reference.id,
                            load_error.clone()
                                .or_else(|| self.scan_error.clone()).unwrap_or_else(|| {
                                "Instrument is not installed or selected".into()
                            }),
                        );
                    }
                }
                continue;
            };
            let selected = &entry.selection;
            for reference in track.references() {
                let id = reference.id;
                if reference.mute {
                    continue;
                }
                let Some(group) = project.group(&reference.group_id) else {
                    continue;
                };
                let (transpose,players)=match super::performance::transpose(reference).and_then(|t|super::players(reference).map(|n|(t,n))) {
                    Ok(value)=>value,
                    Err(error)=>{
                        retain.insert(id);self.outputs.remove(&id);self.pending.remove(&id);
                        self.hashes.remove(&id);self.requests.remove(&id);
                        if self.job.as_ref().is_some_and(|j|j.reference==id){self.job=None;}
                        self.errors.insert(id,error);continue;
                    }
                };
                let onsets:std::collections::BTreeSet<_>=group.notes.iter().filter(|n|!n.muted()).map(|n|n.onset).collect();
                let ends:std::collections::BTreeSet<_>=group.notes.iter().filter(|n|!n.muted()).map(|n|n.onset+n.duration).collect();
                let mut curve_error = None;
                let mut notes:Vec<_>=group.notes.iter().filter(|n|!n.muted()).filter_map(|n|{
                    let onset=n.onset+reference.blick_offset;let end=onset+n.duration;
                    if end<=reference.blick_absolute_begin||onset>=reference.visible_end(){return None}
                    let start=(project.time.seconds_at(onset)*200.0).round() as i64;
                    let length=(project.time.seconds_at(end)*200.0).round() as i64-start;
                    let dynamics_curve = match super::note_dynamics::frames(n, length.max(1) as usize) {
                        Ok(curve) => curve,
                        Err(error) => { curve_error = Some(error); return None; }
                    };
                    let takes=n.extra.get("takes");let active=takes.and_then(|v|v.get("activeTakeId")).and_then(Value::as_u64).unwrap_or(0);
                    let take=takes.and_then(|v|v.get("takes")).and_then(Value::as_array).and_then(|a|a.iter().find(|t|t.get("id").and_then(Value::as_u64)==Some(active)));
                    Some(json!({
                        "id":n.id,"start":start,"length":length.max(1),
                        "duration_ticks":n.duration,
                        "linked_before":ends.contains(&n.onset),
                        "linked_after":onsets.contains(&(n.onset+n.duration)),
                        "time_dispersion":n.attributes.get("cTimeDispersion").cloned().unwrap_or(json!(1.0)),
                        "pitch_dispersion":n.attributes.get("cPitchDispersion").cloned().unwrap_or(json!(0.0)),
                        "dynamic":n.attributes.get("dynamic").cloned().unwrap_or(json!(0.5)),
                        "dynamics_curve":dynamics_curve,
                        "automatic_dynamics":!n.attributes.get("dynamic").is_some_and(Value::is_number),
                        "automatic_articulations":n.attributes.get("articulationsFixed").and_then(Value::as_bool)==Some(false),
                        "direction":reference.extra.get("voice").and_then(|v|v.get("performanceDirection")).cloned().unwrap_or(json!("")),
                        "articulations":n.attributes.get("articulations").cloned().unwrap_or(json!([])),
                        "vibrato_depth":n.attributes.get("dF0VbrMod").cloned().unwrap_or(json!(1.0)),
                        "vibrato_frequency":n.attributes.get("fF0VbrMod").cloned().unwrap_or(json!(0.0)),
                        "vibrato_hz":n.attributes.get("fF0Vbr").cloned(),
                        "vibrato_phase":n.attributes.get("pF0Vbr").cloned(),
                        "vibrato_envelope":super::vibrato::envelope(group.parameters.get("vibratoEnv"),n,length.max(1) as usize),
                        "pitch":(n.pitch+reference.pitch_offset) as f64+n.extra.get("detune").and_then(Value::as_f64).unwrap_or(0.0)/100.0+transpose,
                        "pitch_seed":take.and_then(|t|t.get("seedPitch")).and_then(Value::as_u64).unwrap_or(0),
                        "timbre_seed":take.and_then(|t|t.get("seedTimbre")).and_then(Value::as_u64).unwrap_or(0)
                    }))
                }).collect();
                if let Some(error) = curve_error {
                    retain.insert(id); self.outputs.remove(&id); self.pending.remove(&id);
                    self.hashes.remove(&id); self.requests.remove(&id);
                    if self.job.as_ref().is_some_and(|j|j.reference==id) { self.job=None; }
                    self.errors.insert(id,error); continue;
                }
                notes.sort_by_key(|n| n["start"].as_i64().unwrap_or(0));
                if notes.is_empty() {
                    continue;
                }
                retain.insert(id);
                if entry.auxiliary.is_none(){
                    self.outputs.remove(&id);self.pending.remove(&id);self.requests.remove(&id);
                    let error = self.load_error(selected).unwrap_or_else(||
                        "Instrument auxiliary model is not installed in the selected version directory".into());
                    self.errors.insert(id, error);
                    continue;
                }
                let first = notes[0]["start"].as_i64().unwrap();
                let offset = (first - 100) * 240;
                for n in &mut notes {
                    n["start"] = json!(n["start"].as_i64().unwrap() - first + 100);
                }
                let pitch=super::PitchEdits {controls:group.pitch_controls.clone(),time:project.time.clone(),
                    offset:reference.blick_offset,origin:offset as f64/48000.,
                    transpose:f64::from(reference.pitch_offset)+transpose};
                let encoded = serde_json::to_vec(&(
                    selected,
                    offset,
                    &notes,
                    config.ambient_seed,
                    players,
                    self.settings.key(selected),
                    &entry.identity,
                    &waveform,
                    zero_gru_weights,
                    self.settings.trill_vibrato,
                    &pitch,
                    entry
                        .auxiliary
                        .as_ref()
                        ,
                    entry
                        .auxiliary
                        .as_ref()
                        .and_then(|p| std::fs::metadata(p).ok())
                        .map(|m| {
                            (
                                m.len(),
                                m.modified()
                                    .ok()
                                    .and_then(|d| d.duration_since(std::time::UNIX_EPOCH).ok())
                                    .map(|d| d.as_nanos()),
                            )
                        }),
                ))
                .unwrap();
                let hash = xxhash_rust::xxh3::xxh3_64(&encoded);
                if self.hashes.get(&id) == Some(&hash) {
                    continue;
                }
                self.hashes.insert(id, hash);
                self.outputs.remove(&id);
                self.errors.remove(&id);
                if self.job.as_ref().is_some_and(|j| j.reference == id) {
                    self.job = None;
                }
                let end=notes.iter().map(|note|(note["start"].as_i64().unwrap()+note["length"].as_i64().unwrap()+100)*240+offset)
                    .max().unwrap().max(0) as usize;
                self.pending.insert(id, offset.max(0) as usize..end);
                self.outputs.insert(id,Output {track:track.id,origin:offset as f64/48000.,voices:Vec::new(),controls:BTreeMap::new(),
                    source:super::mixing::Source {origin:offset,expected_end:end as i64,players,..Default::default()}});
                self.requests.insert(
                    id,
                    Request {
                        hash,
                        entry: entry.clone(),
                        notes,
                        pitch,
                        ambient: config.ambient_seed,
                        players,
                        offset,
                        prepared:None,
                        waveform: waveform.clone(),
                    },
                );
            }
        }
        self.pending.retain(|id, _| retain.contains(id));
        self.hashes.retain(|id, _| retain.contains(id));
        self.outputs.retain(|id, _| retain.contains(id));
        self.errors.retain(|id, _| retain.contains(id));
        self.requests.retain(|id, _| retain.contains(id));
        if self
            .job
            .as_ref()
            .is_some_and(|j| !retain.contains(&j.reference))
        {
            self.job = None;
        }
        let mut specifications=Vec::new();
        for track in &project.tracks {
            if track.instrument.is_none(){continue;}
            let Some(entry)=self.for_track(track).cloned() else {continue};
            let references:Vec<_>=track.references().filter(|r|!r.mute && self.outputs.contains_key(&r.id)).map(|r|r.id).collect();
            if references.is_empty(){continue;}
            let effects=match track.mixer.get("fxParams") {
                Some(value)=>crate::synthesis::effects::Configuration::read(value),None=>Ok(Default::default()),
            };
            let effects=match effects {Ok(v)=>v,Err(e)=>{for id in references {self.errors.insert(id,e.clone());self.mix_errors.insert(id,e.clone());}continue;}};
            let performance:Result<Vec<_>,String>=references.iter().map(|id| {
                let reference=track.references().find(|r|r.id==*id).ok_or("Instrument group reference missing")?;
                let group=project.group(&reference.group_id).ok_or("Instrument group missing")?;
                super::performance::Performance::read(&project.time,group,reference,entry.gain_db)
            }).collect();
            let performance=match performance {Ok(v)=>v,Err(e)=>{for id in references {self.errors.insert(id,e.clone());self.mix_errors.insert(id,e.clone());}continue;}};
            let microphones=super::microphones::Configuration::read(track.mixer.get("micParams"),&entry.microphones,entry.room.as_deref());
            let microphones=match microphones {Ok(v)=>v,Err(e)=>{for id in references {self.errors.insert(id,e.clone());self.mix_errors.insert(id,e.clone());}continue;}};
            let room=microphones.room.name.clone();
            let microphones=microphones.mix(&entry.microphones);
            let room_pack=self.settings.room_pack();
            let room_identity=room_pack.as_ref().and_then(|p|std::fs::metadata(p).ok())
                .map(|m|(m.len(),m.modified().ok()));
            let inputs:Vec<_>=references.iter().map(|id|(id,self.hashes.get(id))).collect();
            let hash=xxhash_rust::xxh3::xxh3_64(&serde_json::to_vec(&(&inputs,&microphones,&room,&room_pack,&room_identity,track.mixer.get("fxParams"),&performance)).unwrap());
            specifications.push(super::mixing::Specification {id:track.id,hash,references,entry,microphones,room,room_pack,effects,performance,
                accept_any_v4_signature: self.settings.accept_any_v4_signature});
        }
        self.mixer.sync(specifications,&self.outputs);
    }
}
