use super::{PcmStore, PreparedRender, SingleRender};
use crate::synthesis::{
    engine::{
        PreparedModelFeatures, PreparedRenderAcoustics, RenderStage,
        incremental::{IncrementalEdit, acoustics},
        models, prepare_acoustics,
    },
    plan::OwnerInput,
    render_cache::CompletedOwner,
    score::{self, HOP_SAMPLES, LyricFrontend, SAMPLE_RATE},
    voice::{PreparedVoice, Result, VoiceError, VoiceFamily},
};

pub fn prepare(
    voice: &PreparedVoice,
    identity: Option<u64>,
    input: &OwnerInput,
    lexicon: &LyricFrontend,
    base: Option<&CompletedOwner>,
    mut checkpoint: impl FnMut(RenderStage) -> Result<()>,
) -> Result<PreparedRender> {
    voice.require_vocoder_override(input.experiments.settings.r2_vocoder)?;
    let mut phrase = score::prepare_owner(input, lexicon, voice.model("duration")?, voice.family)?;
    super::super::experimental::prepare_modes(voice,input,&mut phrase)?;
    let experimental=super::super::experimental::needs_complete(input,voice.family)?;
    if !experimental && (!voice.speakers.is_empty() || phrase.unison.requires_members()) {
        return super::ensemble::prepare(voice, identity, &phrase, checkpoint);
    }
    if experimental {
        let result = super::super::experimental::synthesize(voice,identity,input,&phrase,lexicon,checkpoint)?;
        let pcm = PcmStore::complete(&result.state.components)?;
        return Ok(PreparedRender::Single(SingleRender {
            acoustic: PreparedRenderAcoustics {
                family: voice.family,
                prepared: result.state.prepared,
                duration: result.state.duration,
                pitch: result.state.pitch,
                timings: result.timings,
            },
            pcm,
            pitch: result.visuals.pitch,
            timbre_frames: Default::default(),
        }));
    }

    let base = base.and_then(|base|base.clip.state.as_deref().map(|state|(&base.input,state))).filter(|(_,state)| {
        !experimental && voice.family == VoiceFamily::Sv2
            && !state.prepared.phrase.unison.requires_members()
            && matches!(
                state.prepared.features,
                PreparedModelFeatures::Sv2 { .. }
            )
    });
    let edit = base
        .map(|(previous_input,state)| {
            IncrementalEdit::between(
                previous_input,
                input,
                &state.prepared.phrase,
                &phrase,
            )
        })
        .transpose()?
        .flatten()
        .filter(|_| {
            let previous = base.expect("an edit requires a baseline").1;
            let pcm = &previous.components;
            previous.pitch.pitch.len().checked_mul(HOP_SAMPLES) == Some(pcm.primary.len())
                && pcm.primary.len() == pcm.secondary.len()
                && ((pcm.start_seconds - phrase.start_seconds) * f64::from(SAMPLE_RATE)).abs()
                    < 0.0001
        });
    let (acoustic, pcm) = if let Some(((_,previous), edit)) = base.zip(edit) {
        let updated = acoustics::recompute(
            voice,
            models::required_identity(identity)?,
            &phrase,
            previous,
            &edit,
            &mut checkpoint,
        )?;
        let pcm = PcmStore::from_existing(
            &previous.components,
            edit.first_block..edit.stop_block,
        )?;
        (
            PreparedRenderAcoustics {
                family: voice.family,
                prepared: updated.state.prepared,
                duration: updated.state.duration,
                pitch: updated.state.pitch,
                timings: updated.timings,
            },
            pcm,
        )
    } else {
        let acoustic = prepare_acoustics(voice, identity, &phrase, checkpoint)?;
        let samples = sample_count(&acoustic)?;
        let pcm = PcmStore::new(phrase.start_seconds, samples)?;
        (acoustic, pcm)
    };
    let pitch = models::pitch_track(voice, &acoustic.prepared.phrase, acoustic.pitch.clone())?;
    Ok(PreparedRender::Single(SingleRender {
        acoustic,
        pcm,
        pitch,
        timbre_frames: Default::default(),
    }))
}

pub(super) fn sample_count(acoustic:&PreparedRenderAcoustics)->Result<usize> {
        let frames = match acoustic.prepared.features {
            PreparedModelFeatures::Sv1Local => acoustic
                .prepared
                .phones
                .iter()
                .try_fold(0_usize, |total, phone| total.checked_add(phone.frames)),
            PreparedModelFeatures::Sv2 { .. } => Some(acoustic.pitch.pitch.len()),
        }
        .ok_or_else(|| VoiceError::new("Progressive acoustic frame count overflow"))?;
        let frames = if acoustic.family == VoiceFamily::Sv1 {
            frames.saturating_sub(crate::synthesis::stages::sv1_smoothing::LOOKAHEAD)
        } else { frames };
        frames
            .checked_mul(HOP_SAMPLES)
            .ok_or_else(|| VoiceError::new("Progressive PCM size overflow"))
}
