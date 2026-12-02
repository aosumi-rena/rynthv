use crate::{app::App,model::{AudioClip,EntityId},synthesis::instrumental::tempo::{self,Analysis}};
use eframe::egui::Context;
use std::sync::{Arc,atomic::{AtomicBool,Ordering},mpsc::{self,Receiver}};

pub struct Job {instance:u64,clips:Vec<(EntityId,AudioClip)>,rx:Receiver<Result<Vec<Analysis>,String>>,cancel:Arc<AtomicBool>}
impl Drop for Job {fn drop(&mut self){self.cancel.store(true,Ordering::Relaxed);}}
fn selected(app:&App)->Vec<(EntityId,AudioClip)> {
    app.editor.project.tracks.iter().filter(|t|app.editor.selected_groups.contains(&(t.id,t.main_ref.id)))
        .filter_map(|t|t.audio_clip().cloned().map(|c|(t.id,c))).collect()
}
pub fn enabled(app:&App)->bool {app.tempo_analysis.is_none()&&!app.editor.is_editing()&&!selected(app).is_empty()}
pub fn start(app:&mut App,ctx:&Context) {
    if !enabled(app){return;}
    let clips=selected(app);let mut inputs=Vec::new();
    for (_,clip)in &clips {
        let Some(asset)=app.synthesis.instrumentals.asset(&clip.path)else {
            app.error=Some(app.synthesis.instrumentals.error(&clip.path).unwrap_or("Audio is still loading").into());return;
        };
        let (begin,end)=clip.window();
        inputs.push((asset.audio.clone(),(begin-clip.onset_seconds).max(0.),(end-clip.onset_seconds).min(asset.audio.duration_seconds())));
    }
    let (tx,rx)=mpsc::channel();let cancel=Arc::new(AtomicBool::new(false));let stop=cancel.clone();let ctx=ctx.clone();
    app.tempo_analysis=Some(Job{instance:app.editor.instance,clips,rx,cancel});
    std::thread::spawn(move||{
        let result=inputs.into_iter().map(|(audio,a,b)|tempo::analyze(&audio,a,b,&stop)).collect();let _=tx.send(result);ctx.request_repaint();
    });
}
pub fn poll(app:&mut App,ctx:&Context) {
    let Some(job)=app.tempo_analysis.as_ref()else{return;};
    if job.instance!=app.editor.instance||job.clips.iter().any(|(id,clip)|
        app.editor.project.tracks.iter().find(|t|t.id==*id).and_then(|t|t.audio_clip())!=Some(clip)){
        app.tempo_analysis=None;return;
    }
    if app.editor.is_editing(){return;}
    let result=match job.rx.try_recv(){
        Ok(v)=>v,Err(mpsc::TryRecvError::Empty)=>{ctx.request_repaint_after(std::time::Duration::from_millis(100));return;},
        Err(_)=>Err("Tempo analysis worker stopped".into()),
    };
    let job=app.tempo_analysis.take().unwrap();
    let values=match result{Ok(v)=>v,Err(e)=>{app.error=Some(e);return;}};
    let updates=job.clips.iter().zip(values).map(|((id,_),value)|(*id,value)).collect::<Vec<_>>();
    if let Err(e)=app.editor.apply_audio_tempo(&updates){app.error=Some(e);}
}
