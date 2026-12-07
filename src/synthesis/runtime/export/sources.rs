use super::{ExportRequest, Runtime, format::ComponentExport, mixer};
use crate::synthesis::{audio::{AudioLayer, ChannelLayout}, instruments::DryInstrumentMix, render_cache::PublishedOwner};
use std::collections::BTreeMap;

pub(super) struct ExportSources {
    pub owners: Vec<PublishedOwner>,
    pub recordings: Vec<AudioLayer>,
    instrument_mixes: BTreeMap<u64, (DryInstrumentMix, [f32; 2])>,
}

impl ExportSources {
    pub fn snapshot(runtime: &Runtime, request: &ExportRequest) -> Result<Self, String> {
        let included = |id| request.outputs.iter().any(|(_, track, _)| track.is_none() || *track == Some(id));
        let mut owners: Vec<_> = runtime.export_owners.iter()
            .filter(|owner| included(owner.controls.track_id) || request.labels.iter().any(|(_, track, _)| *track == owner.controls.track_id))
            .cloned().collect();
        if !request.component_refs.is_empty() {
            let ready: std::collections::BTreeSet<_> = owners.iter().map(|owner| owner.owner).collect();
            if request.component_refs.iter().any(|reference| !ready.iter().any(|id| id.0 == *reference))
                || runtime.planner.plan().requests.keys().any(|id| request.component_refs.contains(&id.0) && !ready.contains(id)) {
                return Err("A vocal group has no completed stems for export.".into());
            }
        }
        let mut recordings = Vec::new();
        let mut instrument_mixes = BTreeMap::new();
        if let Some(audio) = &request.audio {
            for owner in &mut owners { request.bypass.apply(&mut owner.controls.mixer); }
            if request.bypass.effects {
                let levels: BTreeMap<_, _> = runtime.recordings.layers.iter().filter(|layer| included(layer.track_id))
                    .map(|layer| (layer.track_id, layer.gains)).collect();
                for (&id, track) in &runtime.instruments.mixer.tracks {
                    if let Some(&gains) = levels.get(&id) && let Some(input) = track.dry_export(&runtime.instruments.outputs)? {
                        let gains = request.gains.get(&id).map_or(gains, |levels| levels[1]);
                        instrument_mixes.insert(id, (input, gains));
                    }
                }
            }
            recordings.extend(runtime.recordings.layers.iter()
                .filter(|layer| included(layer.track_id) && !instrument_mixes.contains_key(&layer.track_id))
                .cloned().map(|mut layer| {
                    if let Some(gains) = request.gains.get(&layer.track_id) {
                        layer.gains = gains[usize::from(layer.audio.layout() == ChannelLayout::Stereo)];
                    }
                    layer
                }));
            if audio.components == ComponentExport::Combined {
                let effects = runtime.effects.layers().filter(|_| !request.bypass.effects);
                recordings.extend(runtime.morph_layers().into_iter().chain(effects)
                    .filter(|layer| included(layer.track_id)).map(|mut layer| {
                        if let Some(gains) = request.gains.get(&layer.track_id) { layer.gains = gains[0]; }
                        layer
                    }));
            } else if owners.iter().any(|owner| included(owner.controls.track_id)
                && owner.controls.rocoflex && !owner.controls.reference_muted
                && mixer::morph_gains(&owner.controls.mixer, &runtime.solo_tracks).is_some()) {
                return Err("Rocoflex provides combined audio. Select combined output or turn off track morphing.".into());
            }
        }
        Ok(Self { owners, recordings, instrument_mixes })
    }

    pub fn prepare_instruments(&mut self) -> Result<(), String> {
        for (id, (input, gains)) in std::mem::take(&mut self.instrument_mixes) {
            input.render(&mut |audio| {
                self.recordings.push(mixer::morph_layer(id, gains, audio));
                Ok(())
            })?;
        }
        Ok(())
    }
}
