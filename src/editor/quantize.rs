mod rhythm;
pub use rhythm::optimize as quantize_intervals;
use super::Editor;
use crate::model::{EntityId,QUARTER};

impl Editor {
    pub fn smart_quantize(&mut self,simplicity:f32)->Result<(),String> {
        if self.is_editing()||self.selected.is_empty(){return Ok(());}
        if !simplicity.is_finite()||!(-5.0..=5.0).contains(&simplicity){return Err("Invalid rhythmic simplification".into());}
        let offset=self.active_ref().ok_or("No active note group")?.blick_offset;
        let mut notes=self.notes().iter().filter(|n|self.selected.contains(&n.id))
            .map(|n|(n.id,n.onset.saturating_add(offset),n.onset.saturating_add(n.duration).saturating_add(offset))).collect::<Vec<_>>();
        notes.sort_by_key(|n|(n.1,n.2));
        let Some(first)=notes.first()else{return Ok(())};let last_end=notes.last().unwrap().2;
        let mut intervals=vec![(first.1.saturating_sub(QUARTER),first.1)];
        let mut owners:Vec<Option<EntityId>>=vec![None];
        for (id,begin,end)in notes {
            let prior=intervals.last_mut().unwrap();let prior_end=prior.1;
            if begin>prior_end {intervals.push((prior_end,begin));owners.push(None);}
            else if begin>prior.0&&begin<prior.1 {prior.1=begin;}
            intervals.push((begin,end));owners.push(Some(id));
        }
        let end=last_end;intervals.push((end,end.saturating_add(QUARTER)));owners.push(None);
        rhythm::optimize(&mut intervals,10f64.powf(f64::from(simplicity/5.0))as f32)?;
        let updates=owners.into_iter().zip(intervals).filter_map(|(id,(a,b))|id.map(|id|(id,(a-offset,b-a))))
            .collect::<std::collections::BTreeMap<_,_>>();
        self.begin("Smart Quantization");
        if let Some(group)=self.group_mut() {
            for note in &mut group.notes {
                if let Some(&(onset,duration))=updates.get(&note.id) {note.onset=onset;note.duration=duration;}
            }
            group.notes.sort_by_key(|n|n.onset);
        }
        self.finish();Ok(())
    }
}
