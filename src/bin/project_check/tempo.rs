use std::path::Path;
use serde_json::{Value,json};
pub fn run(input:&Path,output:&Path)->Result<Value,Box<dyn std::error::Error>> {
    if output.exists(){return Err("Tempo analysis output already exists".into());}
    let mut editor=crate::editor::Editor::new(rynthv::storage::load(input)?);
    let mut values=Vec::new();
    for track in &editor.project.tracks {
        let Some(clip)=track.audio_clip()else{continue};
        let (begin,end)=clip.window();
        values.push((track.id,rynthv::synthesis::instrumental::tempo::analyze_file_range(&clip.path,begin-clip.onset_seconds,end-clip.onset_seconds)?));
    }
    if values.is_empty(){return Err("No audio clips in the project".into());}
    editor.apply_audio_tempo(&values)?;
    rynthv::storage::save(output,&editor.project)?;
    Ok(json!({"output":output,"tracks":values.len()}))
}
