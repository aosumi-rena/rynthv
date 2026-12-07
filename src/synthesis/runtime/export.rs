mod components;
mod format;
mod labels;
mod request;
mod sources;

pub use request::{ExportRequest, export_directory};

use super::{Runtime, events::WakeOnExit, mixer};
use std::{sync::mpsc, thread};

impl Runtime {
    pub fn export_ready(&self, revision: u64) -> bool {
        self.last_revision == Some(revision)
            && self.export.is_none()
            && self.recording_error.is_none()
            && self.morph_ready()
            && self.effects.ready()
            && self.instruments.ready()
            && self.recordings.pending.is_empty()
            && self.pending_voices.is_empty()
            && (self.planner.plan().requests.keys().all(|id| {
                !self.routes.contains_key(&id.reference())
                    && !self.binding_errors.contains_key(&id.reference())
            }) || (!self.is_busy() && self.stats.failed == 0 && self.error.is_none()))
            && (!self.export_owners.is_empty() || !self.recordings.layers.is_empty())
    }

    pub fn export_project(&mut self, request: ExportRequest, revision: u64) {
        if !self.export_ready(revision) {
            self.export_result = Some(Err(
                "Wait for the current project synthesis to finish before exporting".into(),
            ));
            return;
        }
        let sources = match sources::ExportSources::snapshot(self, &request) {
            Ok(sources) => sources,
            Err(e) => {
                self.export_result = Some(Err(e));
                return;
            }
        };
        let (send, receive) = mpsc::sync_channel(1);
        let solo = self.solo_tracks.clone();
        let repaint = self.repaint.clone();
        self.export_result = None;
        match thread::Builder::new()
            .name("audio-export".into())
            .spawn(move || {
                let _wake = WakeOnExit(repaint);
                let _ = send.send(write_outputs(request, sources, &solo));
            }) {
            Ok(_) => self.export = Some(receive),
            Err(e) => self.export_result = Some(Err(format!("Could not start audio export: {e}"))),
        }
    }
}

use crate::synthesis::audio::RenderedAudio;
use format::{AudioPart, ComponentExport};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};

enum ExportFile {
    Audio(Arc<RenderedAudio>),
    Labels(String),
}

fn write_outputs(
    request: ExportRequest,
    mut sources: sources::ExportSources,
    solo: &BTreeSet<u64>,
) -> Result<Vec<PathBuf>, String> {
    sources.prepare_instruments()?;
    let split = request
        .audio
        .as_ref()
        .is_some_and(|s| s.components != ComponentExport::Combined)
        .then(|| components::Components::prepare(&sources, solo))
        .transpose()?;
    let mut durations = BTreeMap::new();
    let mut files = Vec::with_capacity(request.outputs.len() + request.labels.len());
    for (file, track, part) in request.outputs {
        let (owners, layers) = match part {
            AudioPart::Combined => (&sources.owners, &sources.recordings),
            _ => {
                let part = split
                    .as_ref()
                    .ok_or("Component export sources are missing")?
                    .sources(part);
                (&part.owners, &part.recordings)
            }
        };
        let audio = match track {
            None => mixer::mix_with_recordings(owners,solo,layers)?,
            Some(id) => {
                let selected_owners: Vec<_>=owners.iter().filter(|o|o.controls.track_id==id).cloned().collect();
                let selected_layers: Vec<_>=layers.iter().filter(|l|l.track_id==id).cloned().collect();
                mixer::mix_with_recordings(&selected_owners,solo,&selected_layers)?
            }
        }.ok_or_else(||format!("{} has no audio to export; check whether the track is empty, muted, or excluded by solo",file.display()))?;
        durations
            .entry(track)
            .or_insert_with(|| audio.duration_seconds());
        files.push((file, ExportFile::Audio(audio)));
    }
    for (file, track, notes) in request.labels {
        let end = durations
            .get(&Some(track))
            .or_else(|| durations.get(&None))
            .copied()
            .unwrap_or_else(|| labels::duration(track, &sources.owners));
        let text = labels::render(track, &sources.owners, solo, end, &notes)
            .map_err(|e| format!("{}: {e}", file.display()))?;
        files.push((file, ExportFile::Labels(text)));
    }
    let mut saved = Vec::with_capacity(files.len());
    for (file, contents) in files {
        let result = match contents {
            ExportFile::Audio(audio) => {
                let settings = request
                    .audio
                    .as_ref()
                    .ok_or("Audio output has no format settings")?;
                settings
                    .file_format
                    .save(
                        &file,
                        &audio,
                        settings.format,
                        settings.converter.as_deref(),
                    )
                    .map_err(|e| e.to_string())
            }
            ExportFile::Labels(text) => std::fs::write(&file, text)
                .map_err(|e| format!("Could not write {}: {e}", file.display())),
        };
        result.map_err(|e| format!("{e} ({} files completed earlier)", saved.len()))?;
        saved.push(file);
    }
    Ok(saved)
}
