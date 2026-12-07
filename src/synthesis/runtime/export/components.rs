use super::{format::AudioPart, sources::ExportSources};
use crate::synthesis::{
    audio::{AudioLayer, ChannelLayout, RenderedAudio},
    effects::{Configuration, voice::VoiceProcessor},
    render_cache::PublishedOwner,
    runtime::{
        effects::export_tail,
        mixer::{self, live::spans::ReadySpans},
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct PartSources {
    pub owners: Vec<PublishedOwner>,
    pub recordings: Vec<AudioLayer>,
}

pub(super) struct Components([PartSources; 2]);

impl Components {
    pub fn sources(&self, part: AudioPart) -> &PartSources {
        &self.0[match part {
            AudioPart::Primary => 0,
            AudioPart::Aspiration => 1,
            AudioPart::Combined => unreachable!(),
        }]
    }

    pub fn prepare(sources: &ExportSources, solo: &BTreeSet<u64>) -> Result<Self, String> {
        let mut parts = Self(Default::default());
        parts.0[0].recordings.clone_from(&sources.recordings);
        parts.0[1]
            .recordings
            .extend(sources.recordings.iter().cloned().map(|mut layer| {
                layer.gains = [0.; 2];
                layer
            }));
        let mut effects = BTreeMap::new();
        for owner in &sources.owners {
            let controls = &owner.controls;
            if controls.reference_muted || mixer::morph_gains(&controls.mixer, solo).is_none() {
                continue;
            }
            if !owner.audio.has_voice_components() {
                return Err("This voice provides combined audio only.".into());
            }
            if mixer::has_effects(&controls.mixer) {
                effects
                    .entry(controls.track_id)
                    .or_insert_with(Vec::new)
                    .push(owner);
                continue;
            }
            let audio = &owner.audio;
            for (channel, dest) in parts.0.iter_mut().enumerate() {
                let samples = (0..audio.frames())
                    .map(|i| audio.voice_sample(i)[channel])
                    .collect();
                let mut stem = owner.clone();
                stem.audio = RenderedAudio::new(
                    audio.sample_rate(),
                    audio.start_seconds(),
                    ChannelLayout::Mono,
                    samples,
                )
                .map(Arc::new)
                .map_err(|e| e.to_string())?;
                dest.owners.push(stem);
            }
        }
        for (track, voices) in effects {
            parts.add_processed_track(track, voices, solo)?;
        }
        Ok(parts)
    }

    fn add_processed_track(
        &mut self,
        track: u64,
        voices: Vec<&PublishedOwner>,
        solo: &BTreeSet<u64>,
    ) -> Result<(), String> {
        let mix = &voices[0].controls.mixer;
        let settings = Configuration::read(&mix["fxParams"])?;
        let gains = mixer::morph_gains(mix, solo).ok_or("Invalid vocal track gain")?;
        let mut spans = Vec::new();
        for voice in voices {
            let range = mixer::morph_range(voice.coverage)?;
            if !range.is_empty() {
                let mut ready = ReadySpans::default();
                ready.insert_audio(voice.audio.clone(), &range)?;
                spans.push((range, ready));
            }
        }
        let Some(start) = spans.iter().map(|(r, _)| r.start).min() else {
            return Ok(());
        };
        let last = spans.iter().map(|(r, _)| r.end).max().unwrap_or(start);
        let end = last
            .checked_add(export_tail(&settings))
            .ok_or("Effect export length overflow")?;
        let mut processor = VoiceProcessor::new(&settings);
        for first in (start..end).step_by(4096) {
            let block = first..first.saturating_add(4096).min(end);
            let [mut tone, mut breath] = std::array::from_fn(|_| vec![[0.; 4]; block.len()]);
            for (_, ready) in &spans {
                ready.mix_stems(&block, &mut tone, &mut breath);
            }
            processor.process_encoded(&mut tone, &mut breath);
            for (i, encoded) in [tone, breath].into_iter().enumerate() {
                let pcm = encoded
                    .into_iter()
                    .flat_map(|frame| {
                        if i == 0 {
                            processor.decode(frame, [0.; 4])
                        } else {
                            processor.decode([0.; 4], frame)
                        }
                    })
                    .collect();
                let stereo =
                    RenderedAudio::new(48000, first as f64 / 48000., ChannelLayout::Stereo, pcm)
                        .map_err(|e| e.to_string())?;
                self.0[i]
                    .recordings
                    .push(mixer::morph_layer(track, gains, Arc::new(stereo)));
            }
        }
        Ok(())
    }
}
