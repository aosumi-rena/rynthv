use super::{Result,archive::Archive,auxiliary,metadata,score::{self,Note,Record},tensor::Tensor};
use super::super::{Entry,InstrumentSettings};
use std::sync::{Arc,atomic::{AtomicBool,Ordering}};

#[derive(Clone,Debug,serde::Serialize)]
pub struct Prediction {pub index:usize,pub articulations:Option<Vec<String>>,pub dynamic:Option<f32>}

pub(super) fn articulate(main:&Archive,aux:&Arc<Archive>,notes:&mut [Note],records:&[Record],
    embedded:&Tensor,selected:&[bool],cancel:Arc<AtomicBool>)->Result<()> {
    let seeds=score::record_seeds(notes,records,0);
    let output=auxiliary::execute(aux,"707be5f834616c3a08bedbeaec271d29",
        vec![(600,embedded.clone()),(610,seeds)],620,cancel)?;
    if output.shape!=[1,records.len(),16]{return Err("Instrument articulation output shape".into());}
    let (root,nonce)=metadata::description(main)?;
    let table=super::vocabulary::read(&root, nonce)?.auxiliary;
    for (row,record) in records.iter().enumerate() {
        let Some(index)=record.note.filter(|i|selected[*i]) else{continue};
        let mut names=Vec::new();
        for &(channel,id,value) in &table {
            let prediction=output.get(row*16+channel);
            if !prediction.is_finite(){return Err("Nonfinite instrument articulation prediction".into());}
            if prediction.round()==value {
                let name=super::super::articulation::name(id)
                    .ok_or_else(|| format!("Unknown instrument articulation ID: {id}"))?.to_owned();
                if !names.contains(&name) { names.push(name); }
            }
        }
        notes[index].articulations=names;
    }
    Ok(())
}

pub fn predict(settings:&InstrumentSettings,entry:&Entry,mut notes:Vec<Note>,
    selected:&[bool],articulation:bool,dynamics:bool,cancel:Arc<AtomicBool>)->Result<Vec<Prediction>> {
    if selected.len()!=notes.len()||!selected.iter().any(|v|*v)||!(articulation||dynamics){return Err("No instrument notes selected for rewrite".into());}
    let main=Archive::open(&entry.main, settings.accept_any_v4_signature)?;
    let (description,nonce)=metadata::description(&main)?;
    let vocabulary=super::vocabulary::read(&description,nonce)?;
    let explicit=super::protocol::Protocol::from_main(&main)?.explicit_vibrato();
    let width=if explicit {5} else {2};
    let records=score::records(&notes)?;
    let aux=auxiliary::open(entry, settings.accept_any_v4_signature)?;
    let embedded=auxiliary::embedding(settings,entry,&aux,&notes,&records,cancel.clone())?;
    if articulation {
        let main = Archive::open(&entry.main, settings.accept_any_v4_signature)?;
        articulate(&main,&aux,&mut notes,&records,&embedded,selected,cancel.clone())?;
    }
    let timing=if dynamics {
        super::articulation::encode(&vocabulary,&mut notes)?;
        let input=auxiliary::timing_input(&notes,&records,&embedded)?;
        let seeds=score::timing_seeds(&notes,&records,explicit);
        let output=auxiliary::execute(&aux,"6d673c66a228e5d47c9a714619edef29",
            vec![(800,input),(810,seeds)],820,cancel.clone())?;
        if output.shape!=[1,records.len(),width]{return Err("Instrument dynamics output shape".into());}
        Some(output)
    }else{None};
    if cancel.load(Ordering::Relaxed){return Err("Instrument rewrite cancelled".into());}
    let mut result=Vec::new();
    for (row,record) in records.iter().enumerate() {
        let Some(index)=record.note.filter(|i|selected[*i]) else{continue};
        let dynamic=timing.as_ref().map(|t|t.get(row*width));
        if dynamic.is_some_and(|d|!d.is_finite()||!(0.0..=1.0).contains(&d)){return Err("Invalid instrument dynamics prediction".into());}
        result.push(Prediction {index,articulations:articulation.then(||notes[index].articulations.clone()),dynamic});
    }
    Ok(result)
}
