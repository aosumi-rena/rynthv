use super::{SingleRender, SingleCursor, Network, PreparedRender, PcmStore};
use crate::synthesis::{
    audio::RenderedAudio,
    engine::{prepare_acoustics, models, RenderResult, RenderStage, StageTimings, ensemble_pitch::EnsemblePitch},
    score::{PreparedPhrase, SAMPLE_RATE},
    rendered::{PitchTrack, Waveform},
    voice::{PreparedVoice, Result, VoiceError},
};

pub struct Member {
    pub(super) render: SingleRender,
    speaker: Option<usize>,
    gain: f32,
}
pub struct EnsembleRender {
    pub(super) members: Vec<Member>,
    pub(super) pcm: PcmStore,
    pub(super) pitch: PitchTrack,
}
pub struct EnsembleCursor<'network,'tree> {
    members: Vec<Option<SingleCursor<'network,'tree>>>,
    next: usize,
}

pub(super) fn prepare(voice:&PreparedVoice, identity:Option<u64>, phrase:&PreparedPhrase,
    mut checkpoint:impl FnMut(RenderStage)->Result<()>)->Result<PreparedRender> {
    let seating=phrase.unison.seating(&voice.speakers)?;
    let phrases=crate::synthesis::unison::prepare_members(voice,phrase,&seating)?;
    let normalization=(1.0/seating.count as f32).sqrt();
    let mut members=Vec::with_capacity(seating.count);
    let mut pitches=EnsemblePitch::default();
    for (index, phrase) in phrases.iter().enumerate() {
        crate::synthesis::execution::checkpoint()?;
        let speaker=seating.speakers[seating.first+index].map(|id|&voice.speakers[id]);
        let selected=speaker.map(|s|voice.member(s)).transpose()?;
        let member=selected.as_ref().unwrap_or(voice);
        let acoustic=prepare_acoustics(member,identity,phrase,&mut checkpoint)?;
        let pitch=models::pitch_track(member,&acoustic.prepared.phrase,acoustic.pitch.clone())?;
        if seating.count>1 { pitches.add(&pitch)?; }
        let samples=super::prepare::sample_count(&acoustic)?;
        let pcm=PcmStore::new(phrase.start_seconds,samples)?;
        members.push(Member {
            render: SingleRender {acoustic,pcm,pitch,timbre_frames:Default::default()},
            speaker:speaker.map(|s|s.id),
            gain:normalization*10.0_f32.powf(speaker.map_or(0.0,|s|s.gain_db)/20.0),
        });
    }
    let first=members.iter().map(|m|m.render.model_samples().start).min()
        .ok_or_else(||VoiceError::new("Ensemble produced no members"))?;
    let end=members.iter().map(|m|m.render.model_samples().end).max().unwrap();
    let samples=usize::try_from(end-first).map_err(|_|VoiceError::new("Ensemble PCM clock overflow"))?;
    let pcm=PcmStore::new(first as f64/f64::from(SAMPLE_RATE),samples)?;
    let mut pitch=members[0].render.pitch.clone();
    if seating.count>1 {pitches.finish(&mut pitch);}
    Ok(PreparedRender::Ensemble(EnsembleRender{members,pcm,pitch}))
}

impl EnsembleCursor<'_, '_> {
    pub fn is_finished(&self)->bool {self.members.iter().all(|m|m.as_ref().is_none_or(SingleCursor::is_finished))}
    pub fn covers_demand(&self, seconds:f64)->bool {
        self.members.iter().filter_map(Option::as_ref).all(|m|m.is_finished() || m.covers_demand(seconds))
    }
}
impl EnsembleRender {
    pub fn start<'network,'tree>(&self, network:&'network Network<'tree>, voice:&'tree PreparedVoice,
        seconds:f64)->Result<Option<EnsembleCursor<'network,'tree>>> {
        if self.pcm.is_complete() {return Ok(None);}
        let members=self.members.iter().map(|m|m.render.start(network.member(m.speaker)?,voice,seconds))
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(EnsembleCursor{members,next:0}))
    }
    pub fn advance(&mut self, cursor:&mut EnsembleCursor<'_, '_>, max_frames:usize,
        mut checkpoint:impl FnMut(RenderStage)->Result<()>)->Result<Vec<RenderedAudio>> {
        let n=self.members.len();
        for _ in 0..n {
            let i=cursor.next;cursor.next=(i+1)%n;
            if let Some(c)=cursor.members[i].as_mut() && !c.is_finished() {
                self.members[i].render.advance(c,max_frames,&mut checkpoint)?;
                break;
            }
        }
        self.pcm.mix_ready(&self.members.iter().map(|m|(&m.render.pcm,m.gain)).collect::<Vec<_>>())
    }
    pub fn finish(self)->Result<RenderResult> {
        let components=self.pcm.into_components()?;
        let mut timings=StageTimings::default();
        for member in &self.members {
            let t=&member.render.acoustic.timings;
            timings.duration_ms+=t.duration_ms;timings.pitch_ms+=t.pitch_ms;
            timings.timbre_ms+=t.timbre_ms;timings.vocoder_ms+=t.vocoder_ms;
            timings.visuals_ms+=t.visuals_ms;
        }
        let mut result=self.members.into_iter().next().unwrap().render.finish()?;
        let phrase=&result.state.prepared.phrase;
        result.audio=components.publish(phrase.visible_begin_seconds,phrase.visible_end_seconds)?;
        result.state.components=components;
        result.visuals.pitch=self.pitch;
        result.visuals.waveform=Waveform::new(&result.audio);
        result.timings=timings;
        Ok(result)
    }
}
