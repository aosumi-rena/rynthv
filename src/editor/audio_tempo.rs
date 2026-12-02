use super::Editor;
use crate::{model::EntityId,synthesis::instrumental::tempo::Analysis};
use serde_json::json;

impl Editor {
    pub fn apply_audio_tempo(&mut self,values:&[(EntityId,Analysis)])->Result<(),String> {
        if self.is_editing(){return Err("The editor has unfinished edits".into());}
        for (id,value)in values {
            let track=self.project.tracks.iter().find(|t|t.id==*id).ok_or("Audio track no longer exists")?;
            let clip=track.audio_clip().ok_or("Audio clip no longer exists")?;
            if !value.bpm.is_finite()||value.bpm<=0.||value.alternative_bpms.iter().any(|v|!v.is_finite()||*v<=0.)
                ||value.beat_locations.iter().any(|v|!v.is_finite()||*v<0.||*v>clip.duration_seconds)
                ||value.beat_locations.windows(2).any(|v|v[0]>=v[1]) {
                return Err("Invalid detected audio tempo".into());
            }
        }
        if values.is_empty(){return Ok(());}
        self.begin("Detect Tempo");
        for (id,value)in values {
            let track=self.project.tracks.iter_mut().find(|t|t.id==*id).unwrap();
            let audio=track.main_ref.extra.entry("audio".into()).or_insert_with(||json!({}));
            if !audio.is_object(){*audio=json!({});}
            audio["bpm"]=json!(value.bpm);audio["alternativeBPMs"]=json!(value.alternative_bpms);audio["beatLocations"]=json!(value.beat_locations);
        }
        self.finish();Ok(())
    }
}
