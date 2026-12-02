use super::{SingleRender, SingleCursor, Network, ensemble::{EnsembleRender, EnsembleCursor}};
use crate::synthesis::{audio::RenderedAudio, rendered::{PitchTrack, PhonemeTrack},
    engine::{RenderResult, RenderStage}, voice::{PreparedVoice, Result}};
use std::ops::Range;

pub enum PreparedRender { Single(SingleRender), Ensemble(EnsembleRender) }
pub enum Cursor<'network,'tree> {
    Single(SingleCursor<'network,'tree>), Ensemble(EnsembleCursor<'network,'tree>),
}
impl Cursor<'_, '_> {
    pub fn is_finished(&self)->bool {match self {Self::Single(c)=>c.is_finished(),Self::Ensemble(c)=>c.is_finished()}}
    pub fn covers_demand(&self, seconds:f64)->bool {match self {Self::Single(c)=>c.covers_demand(seconds),Self::Ensemble(c)=>c.covers_demand(seconds)}}
}
impl PreparedRender {
    pub fn phoneme_track(&self)->PhonemeTrack {match self {Self::Single(r)=>r.phoneme_track(),Self::Ensemble(r)=>r.members[0].render.phoneme_track()}}
    pub fn pitch_track(&self)->Result<PitchTrack> {match self {Self::Single(r)=>r.pitch_track(),Self::Ensemble(r)=>Ok(r.pitch.clone())}}
    pub fn ready_audio(&self)->Result<Vec<RenderedAudio>> {match self {Self::Single(r)=>r.ready_audio(),Self::Ensemble(r)=>r.pcm.ready_audio()}}
    pub fn model_samples(&self)->Range<i64> {match self {Self::Single(r)=>r.model_samples(),Self::Ensemble(r)=>r.pcm.model_samples()}}
    pub fn needs_audio(&self, seconds:f64)->bool {match self {Self::Single(r)=>r.needs_audio(seconds),Self::Ensemble(r)=>r.pcm.needs(seconds)}}
    pub fn is_complete(&self)->bool {match self {Self::Single(r)=>r.is_complete(),Self::Ensemble(r)=>r.pcm.is_complete()}}
    pub fn finish(self)->Result<RenderResult> {match self {Self::Single(r)=>r.finish(),Self::Ensemble(r)=>r.finish()}}
    pub fn start<'network,'tree>(&self, network:&'network Network<'tree>, voice:&'tree PreparedVoice, seconds:f64)->Result<Option<Cursor<'network,'tree>>> {
        match self {Self::Single(r)=>r.start(network,voice,seconds).map(|c|c.map(Cursor::Single)),
            Self::Ensemble(r)=>r.start(network,voice,seconds).map(|c|c.map(Cursor::Ensemble))}
    }
    pub fn advance(&mut self, cursor:&mut Cursor<'_, '_>, max_frames:usize, checkpoint:impl FnMut(RenderStage)->Result<()>)->Result<Vec<RenderedAudio>> {
        match (self,cursor) {(Self::Single(r),Cursor::Single(c))=>r.advance(c,max_frames,checkpoint),
            (Self::Ensemble(r),Cursor::Ensemble(c))=>r.advance(c,max_frames,checkpoint),
            _=>Err(crate::synthesis::voice::VoiceError::new("Progressive cursor belongs to another render"))}
    }
}
