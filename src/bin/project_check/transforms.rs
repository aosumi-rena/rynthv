use std::{ffi::OsString,path::PathBuf};
use serde_json::{Value,json};
pub fn run(args:&[OsString])->Result<Value,Box<dyn std::error::Error>> {
    if args.len()<4{return Err("Expected INPUT OUTPUT quantize SIMPLICITY | ornament MODEL FRONT BACK".into());}
    let input=PathBuf::from(&args[0]);let output=PathBuf::from(&args[1]);
    if output.exists(){return Err("Transformation output already exists".into());}
    let mut editor=crate::editor::Editor::new(rynthv::storage::load(&input)?);
    let target=editor.project.tracks.iter().flat_map(|t|t.references().map(move|r|(t.id,r)))
        .find(|(_,r)|editor.project.group(&r.group_id).is_some_and(|g|!g.notes.is_empty()))
        .map(|(t,r)|(t,r.id)).ok_or("No nonempty note group")?;
    editor.track=target.0;editor.reference=Some(target.1);editor.select_all_notes();
    if args[2]=="quantize"&&args.len()==4 {
        editor.smart_quantize(args[3].to_str().ok_or("Invalid simplicity")?.parse()?)?;
    }else if args[2]=="ornament"&&args.len()==6 {
        let inputs=editor.ornament_inputs()?;
        let predictions=rynthv::synthesis::ornament::predict(&PathBuf::from(&args[3]),
            &inputs.iter().map(|v|v.1).collect::<Vec<_>>(),
            args[4].to_str().ok_or("Invalid front adjustment")?.parse()?,args[5].to_str().ok_or("Invalid back adjustment")?.parse()?)?;
        editor.apply_ornaments(&inputs.iter().zip(&predictions).map(|((id,_),p)|(*id,*p)).collect::<Vec<_>>())?;
    }else{return Err("Invalid note transformation arguments".into());};
    rynthv::storage::save(&output,&editor.project)?;
    Ok(json!({"output":output,"noteCount":editor.notes().len()}))
}
