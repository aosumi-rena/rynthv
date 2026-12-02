use super::Editor;
use crate::{model::{EntityId,Note},synthesis::ornament::{Input,Prediction}};

impl Editor {
    pub fn ornament_inputs(&self)->Result<Vec<(EntityId,Input)>,String> {
        let offset=self.active_ref().ok_or("No active note group")?.blick_offset;
        let mut notes=self.notes().iter().filter(|n|self.selected.contains(&n.id)).collect::<Vec<_>>();
        notes.sort_by_key(|n|n.onset);
        notes.into_iter().map(|n| {
            let begin=n.onset.checked_add(offset).ok_or("Ornamentation time overflow")?;
            let end=begin.checked_add(n.duration).ok_or("Ornamentation time overflow")?;
            Ok((n.id,Input{duration:(self.project.time.seconds_at(end)-self.project.time.seconds_at(begin))as f32,
                pitch:n.pitch,kind:match n.lyrics.as_str(){"-"|"ー"=>1,"br"=>0,_=>2}}))
        }).collect()
    }
    pub fn apply_ornaments(&mut self,values:&[(EntityId,Prediction)])->Result<(),String> {
        if self.is_editing(){return Err("Cannot ornament notes during an edit".into());}
        let mut replacements=std::collections::BTreeMap::new();
        for &(id,p)in values {
            if !(-12..=12).contains(&p.front_pitch)||!(-12..=12).contains(&p.back_pitch)
                ||p.front_pitch!=0&&(!p.front_time.is_finite()||!(0.0..=1.0).contains(&p.front_time))
                ||p.back_pitch!=0&&(!p.back_time.is_finite()||!(0.0..=1.0).contains(&p.back_time)) {
                return Err("Invalid ornamentation prediction".into());
            }
            let original=self.notes().iter().find(|n|n.id==id).ok_or("Ornamentation note no longer exists")?;
            let mut center=original.clone();let mut notes=Vec::new();
            let mut remaining=original.duration;let duration=original.duration as f32;
            if p.front_pitch!=0 {
                let length=(duration*p.front_time)as i64;
                center.duration=length;center.pitch+=p.front_pitch;
                let mut next=continuation(original,original.onset.checked_add(length).ok_or("Ornamentation time overflow")?,remaining-length,original.pitch);
                notes.push(center);remaining-=length;next.duration=remaining;center=next;
            }
            if p.back_pitch!=0 {
                let length=(center.duration as f32-duration*p.back_time)as i64;
                center.duration=length;
                let tail=continuation(original,center.onset.checked_add(length).ok_or("Ornamentation time overflow")?,remaining-length,original.pitch+p.back_pitch);
                notes.push(center);notes.push(tail);
            }else{notes.push(center);}
            if notes.iter().any(|n|n.duration<=0||!(0..=127).contains(&n.pitch)) {
                return Err("Ornamentation produced an invalid note interval or pitch".into());
            }
            replacements.insert(id,notes);
        }
        self.begin("Ornament Selected Notes");let mut selected=std::collections::BTreeSet::new();
        if let Some(group)=self.group_mut() {
            let mut notes=Vec::new();
            for note in std::mem::take(&mut group.notes) {
                if let Some(parts)=replacements.remove(&note.id) {selected.extend(parts.iter().map(|n|n.id));notes.extend(parts);}
                else{notes.push(note);}
            }
            notes.sort_by_key(|n|n.onset);group.notes=notes;
        }
        self.selected=selected;self.finish();Ok(())
    }
}
fn continuation(source:&Note,onset:i64,duration:i64,pitch:i32)->Note {
    let mut note=Note::new(onset,duration,pitch);note.lyrics="-".into();note.musical_type=source.musical_type.clone();note
}
