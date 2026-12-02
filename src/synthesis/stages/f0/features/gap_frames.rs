use super::{FeatureNetwork,ExpandedFeatures};
use crate::synthesis::{stages::f0::frontend::{FrontendNote,NoteFrontend,gap_parts},voice::{Result,VoiceError}};

impl FeatureNetwork<'_> {
    pub(super) fn restore_gap_frames(&self,expanded:&mut ExpandedFeatures,notes:&[FrontendNote],frontend:&NoteFrontend)->Result<()> {
        let Some(parts)=gap_parts::prepare(notes)? else{return Ok(())};
        let note_width=self.configuration.note_channels;
        let raw_width=self.note_input_channels;
        let position_width=self.configuration.position_channels;
        let normalizer=self.tree.range_normalizer(frontend.normalizer_node)?;
        let mut frame=0;
        for part in parts {
            let raw=frontend.encode(std::slice::from_ref(&part.note))?;
            let mut normalized=vec![0.0;raw.values.len()];
            normalizer.normalize(&raw.values,&mut normalized,true).map_err(|e|VoiceError::new(e.to_string()))?;
            if normalized.len()!=raw_width||frame+part.frames>expanded.frames {
                return Err(VoiceError::new("Cached frame note features differ from model dimensions"));
            }
            for position in 0..part.frames {
                let row=&mut expanded.full[frame*expanded.full_width..(frame+1)*expanded.full_width];
                row[note_width..note_width+raw_width].copy_from_slice(&normalized);
                super::expand::fill_position(&mut row[note_width+raw_width..note_width+raw_width+position_width],position as u32,part.frames as u32);
                frame+=1;
            }
        }
        if frame!=expanded.frames{return Err(VoiceError::new("Cached frame notes do not cover model clock"));}
        Ok(())
    }
}
