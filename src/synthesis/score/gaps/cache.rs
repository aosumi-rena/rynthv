use super::super::{PreparedPhrase,FRAME_SECONDS};
use crate::synthesis::{stages::duration::DurationResult,voice::{PreparedTree,Result,VoiceError}};

fn trim(values:&mut [f64],amount:f64)->f64 {
    let total=values.iter().sum::<f64>();
    let amount=(amount/FRAME_SECONDS).round()*FRAME_SECONDS;
    let removed=(total-values.len() as f64*FRAME_SECONDS).max(0.0).min(amount);
    if removed<=0.0 {return 0.0;}
    let target=total-removed;let scale=target/total;
    let mut natural=0.0;let mut previous=0.0;
    let count=values.len();
    for (index,value) in values.iter_mut().enumerate() {
        natural+=*value;
        let end=((natural*scale/FRAME_SECONDS).round()*FRAME_SECONDS)
            .max(previous+FRAME_SECONDS)
            .min(target-(count-index-1) as f64*FRAME_SECONDS);
        *value=end-previous;previous=end;
    }
    removed
}

pub(crate) fn publish(phrase:&PreparedPhrase,duration:&mut DurationResult,tree:&PreparedTree)->Result<()> {
    if !phrase.unison_notes.iter().any(|n|n.leading_gap_seconds>0.0) {return Ok(());}
    let rows=phrase.records.iter().flat_map(|r|&r.phones).collect::<Vec<_>>();
    if rows.len()!=duration.durations.len() {return Err(VoiceError::new("Gap cache phone correspondence changed"));}
    let mut seconds=duration.durations.iter().map(|p|p.duration_seconds).collect::<Vec<_>>();
    let mut groups=Vec::new();let mut cursor=0;let mut phone_clock=0.0;let mut note_clock=0.0;
    let mut note_index=0;
    while note_index<phrase.unison_notes.len() {
        let source=phrase.source_note_ids[note_index];
        let mut note_end=note_index+1;
        if source.is_some() {
            while note_end<phrase.unison_notes.len() && phrase.source_note_ids[note_end]==source {note_end+=1;}
        }
        let note=&phrase.unison_notes[note_index];
        let end=cursor+phrase.unison_notes[note_index..note_end].iter().map(|n|n.phones.len()).sum::<usize>();
        if end>rows.len(){return Err(VoiceError::new("Gap cache source phone extent changed"));}
        let real=(cursor..end).filter(|&i|!rows[i].separator).collect::<Vec<_>>();
        let mut core=0;
        for (position,&index) in real.iter().enumerate() {
            let p=rows[index];
            if matches!(tree.resolve_phone_alphabet(&p.language,&p.token,p.xsampa)?.source_class,Some("vowel"|"diphthong")) {core=position;break;}
        }
        groups.push((real,core,phone_clock-note_clock,note_clock,cursor,source,note.leading_gap_seconds));
        phone_clock+=seconds[cursor..end].iter().sum::<f64>();
        note_clock+=note.duration_seconds;
        cursor=end;note_index=note_end;
    }
    if cursor!=rows.len(){return Err(VoiceError::new("Excess gap cache source phones"));}
    let mut previous:Option<usize>=None;
    for (index,group) in groups.iter().enumerate() {
        let (indices,core,origin,start,separator,source,gap)=group;
        if source.is_none(){previous=None;continue;}
        let gap=*gap;
        if !gap.is_finite()||gap<0.0 {return Err(VoiceError::new("Invalid cached note gap"));}
        if gap>0.0 && let Some(previous_index)=previous {
            let (prior,prior_core,_,prior_start,_,_,_)=&groups[previous_index];
            let lead=(-origin).max(0.0);let fraction=gap/0.2;let half=lead*0.5;
            let remainder=(1.0-(half*fraction)/0.2)*gap;
            let mut prefix=indices[..*core].iter().map(|&i|seconds[i]).collect::<Vec<_>>();
            let front=trim(&mut prefix,(lead-half)*fraction);
            for (&i,value) in indices[..*core].iter().zip(prefix){seconds[i]=value;}
            let blend=((start-gap-prior_start)*4.0).clamp(0.0,1.0);
            let requested=((gap+origin)/FRAME_SECONDS).ceil()*FRAME_SECONDS;
            let mut suffix=prior[*prior_core..].iter().map(|&i|seconds[i]).collect::<Vec<_>>();
            let back=trim(&mut suffix,requested.max((remainder-front)*blend));
            for (&i,value) in prior[*prior_core..].iter().zip(suffix){seconds[i]=value;}
            if !rows[*separator].separator {return Err(VoiceError::new("Cached note gap lacks its source separator"));}
            seconds[*separator]=front+back;
        }
        if !indices.is_empty(){previous=Some(index);}
    }
    let mut clock=0.0;let mut previous=0;
    for (index,(phone,seconds)) in duration.durations.iter_mut().zip(seconds).enumerate() {
        clock+=seconds;
        let rounded=(clock/FRAME_SECONDS+f64::from_bits(0x3fdf_ffff_ffff_ffff)).trunc() as usize;
        let end=rounded.max(previous+usize::from(index>0&&!rows[index].separator));
        phone.frames=end-previous;phone.duration_seconds=phone.frames as f64*FRAME_SECONDS;previous=end;
    }
    Ok(())
}
