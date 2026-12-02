use super::{Result, metadata::Value, score::Note};

pub(super) fn catalogue(root:&Value)->Result<Vec<(usize,u32,f32)>> {
    fn collect(value:&Value,out:&mut Vec<Vec<(usize,u32,f32)>>) {
        match value {
            Value::Map(map)=>for v in map.values(){collect(v,out)},
            Value::Array(array)=>{
                let Some(Value::Map(last))=array.last() else{return};
                if last.len()!=3{return;}
                let Some((id_key,_))=last.iter().find(|(_,v)|matches!(v,Value::Int(4294967295))) else{return};
                let Some((channel_key,_))=last.iter().find(|(_,v)|matches!(v,Value::Int(16))) else{return};
                let Some((value_key,_))=last.iter().find(|(_,v)|matches!(v,Value::Float(v) if *v==666.666)) else{return};
                let mut rows=Vec::new();
                for row in &array[..array.len()-1] {
                    let Value::Map(row)=row else{return};
                    let (Some(Value::Int(id)),Some(Value::Int(channel)),Some(Value::Float(value)))=
                        (row.get(id_key),row.get(channel_key),row.get(value_key)) else{return};
                    if !(0..16).contains(channel)||!(0..u32::MAX as i64).contains(id)||!value.is_finite(){return;}
                    rows.push((*channel as usize,*id as u32,*value as f32));
                }
                rows.sort_by_key(|v|(v.0,v.1));out.push(rows);
            },
            _=>{}
        }
    }
    let mut found=Vec::new();collect(root,&mut found);
    let first=found.first().ok_or("Instrument articulation vocabulary is absent")?;
    if first.is_empty()||found.iter().any(|row|row!=first){return Err("Instrument articulation vocabularies disagree".into());}
    for &(_,id,_) in first { name(id)?; }
    Ok(first.clone())
}

pub(super) fn name(id:u32)->Result<&'static str> {
    Ok(match id {
        0=>"Slur",2=>"Accent",4=>"Staccato",5=>"Tenuto",6=>"Fall",
        7|8=>"Arco",10=>"Stopped",11=>"Pizz.",15=>"Trill Major",16=>"Trill Minor",
        17=>"Tremolo",20=>"Portamento",21=>"Breath",22=>"Harmonics",
        23=>"Bridge",24=>"Fingerb.",25=>"Scoop",26=>"Doit",27=>"Straight",
        28=>"Cup",29=>"Stem",30=>"Con Sordino",31=>"C. Legno",
        _=>return Err(format!("Unknown model articulation identifier {id}")),
    })
}

pub(super) fn supported(root:&Value)->Result<Vec<String>> {
    let mut out=catalogue(root)?.into_iter().map(|(_,id,_)|name(id).map(str::to_owned)).collect::<Result<Vec<_>>>()?;
    out.sort_by_key(|name|super::super::articulation::NAMES.iter().position(|v|*v==name).unwrap_or(usize::MAX));
    out.dedup();Ok(out)
}

pub(super) fn encode(root:&Value,notes:&mut [Note])->Result<()> {
    let table=catalogue(root)?;
    for note in notes {
        let mut flags=[0.0;16];
        for requested in &note.articulations {
            if super::super::articulation::needs_technique_auxiliary(requested) {
                return Err(format!("A compatible instrument auxiliary is required for {requested}"));
            }
            let &(channel,_,value)=table.iter().find(|(_,id,_)|name(*id).is_ok_and(|n|n==requested))
                .ok_or_else(||format!("This instrument model does not support {requested}"))?;
            if flags[channel]!=0.0 && flags[channel]!=value {
                return Err(format!("Conflicting instrument articulations in lane {channel}"));
            }
            flags[channel]=value;
        }
        note.encoded_articulations=flags;
    }
    Ok(())
}
