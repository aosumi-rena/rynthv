use super::{ScoreNote,ScorePhone};
mod cache;
pub(crate) use cache::publish;

pub(super) fn blocked(barriers:&[(f64,f64)],begin:f64,end:f64)->bool {
    let stop=barriers.partition_point(|&(start,_)|start<end);
    barriers[..stop].last().is_some_and(|&(_,stop)|stop>begin)
}

pub(super) fn merge_barriers(mut barriers:Vec<(f64,f64)>)->Vec<(f64,f64)> {
    barriers.sort_by(|a,b|a.0.total_cmp(&b.0));
    let mut result:Vec<(f64,f64)>=Vec::new();
    for (begin,end) in barriers {
        if let Some(last)=result.last_mut() && begin<=last.1 {last.1=last.1.max(end);}
        else {result.push((begin,end));}
    }
    result
}

pub(super) fn absorb(notes:&mut [ScoreNote],seconds:f64)->bool {
    if !(seconds>0.0 && seconds<0.2) {return false;}
    let Some(last)=notes.last() else{return false};
    let source=last.source_note_id;
    for note in notes.iter_mut().rev().take_while(|note|note.source_note_id==source) {
        note.duration_seconds+=seconds;
    }
    true
}

pub(super) fn separator(language:&str)->ScorePhone {
    ScorePhone {
        dictionary: None,
        separator:true,xsampa:false,language:language.into(),token:"sil".into(),
        display_token:None,vocoder_token:None,onset_offset_seconds:None,
    }
}
