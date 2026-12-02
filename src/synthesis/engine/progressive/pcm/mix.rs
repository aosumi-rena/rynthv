use super::{PcmStore, BLOCK, Result, VoiceError, RenderedAudio};

impl PcmStore {
    pub(in crate::synthesis::engine::progressive) fn mix_ready(&mut self, members:&[(&Self,f32)])->Result<Vec<RenderedAudio>> {
        let mut updates=Vec::new();
        for index in 0..self.ready.len() {
            if self.ready[index] {continue;}
            crate::synthesis::execution::checkpoint()?;
            let block=self.first_block+index as i64;
            let begin=(block*BLOCK).max(self.clock.origin);
            let end=((block+1)*BLOCK).min(self.clock.end);
            if members.iter().any(|(m,_)| {
                let first=begin.max(m.clock.origin);let last=end.min(m.clock.end);
                first<last && (first.div_euclid(BLOCK)..=(last-1).div_euclid(BLOCK)).any(|b|!m.block_ready(b))
            }) {continue;}
            let mut channels=[vec![0.0; (end-begin) as usize],vec![0.0; (end-begin) as usize]];
            for (m,gain) in members {
                let first=begin.max(m.clock.origin);let last=end.min(m.clock.end);
                if first>=last {continue;}
                let range=m.clock.range(first..last)?;
                let offset=(first-begin) as usize;
                for (out,source) in channels.iter_mut().zip(&m.samples) {
                    for (value,input) in out[offset..offset+range.len()].iter_mut().zip(&source[range.clone()]) {
                        *value+=*gain*input;
                        if !value.is_finite() {return Err(VoiceError::new("Ensemble PCM contains nonfinite samples"));}
                    }
                }
            }
            if let Some(audio)=self.write(begin..end,[&channels[0],&channels[1]])? {updates.push(audio);}
        }
        Ok(updates)
    }
}
