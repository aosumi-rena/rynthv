use crate::{app::App,model::EntityId,synthesis::{execution,ornament::{self,Prediction}}};
use eframe::egui::*;
use std::{path::PathBuf,sync::{Arc,atomic::{AtomicBool,Ordering},mpsc::{self,Receiver}}};
pub struct Dialog {
    instance:EntityId,track:EntityId,revision:u64,front:f64,back:f64,model:Option<PathBuf>,
    job:Option<Receiver<Result<Vec<(EntityId,Prediction)>,String>>>,cancel:Arc<AtomicBool>,
}
impl Drop for Dialog {fn drop(&mut self){self.cancel.store(true,Ordering::Release);}}
pub fn open(app:&mut App) {
    app.commit_lyric();super::tempo_input::finish(app);app.editor.finish();
    if app.editor.selected.is_empty()||app.editor.current_track().is_instrument(){return;}
    let model=app.preferences.ornament_model.clone().or_else(|| {
        app.synthesis.library.settings.phoneme_data.r3_ai_2.as_deref()?.parent()
            .map(|p|p.join("ornamentation.dnni")).filter(|p|p.is_file())
    });
    app.ornament=Some(Dialog{instance:app.editor.instance,track:app.editor.track,revision:app.editor.revision,
        front:app.preferences.ornament_front,back:app.preferences.ornament_back,model,job:None,cancel:Arc::new(AtomicBool::new(false))});
}
pub fn show(app:&mut App,ctx:&Context) {
    let Some(mut edit)=app.ornament.take()else{return};
    if edit.instance!=app.editor.instance||edit.track!=app.editor.track||edit.revision!=app.editor.revision{return;}
    if let Some(rx)=&edit.job {
        match rx.try_recv() {
            Ok(Ok(values))=>{if let Err(e)=app.editor.apply_ornaments(&values){app.error=Some(e);}return;},
            Ok(Err(e))=>{app.error=Some(e);return;},
            Err(mpsc::TryRecvError::Disconnected)=>{app.error=Some("Ornamentation worker stopped".into());return;},
            Err(mpsc::TryRecvError::Empty)=>ctx.request_repaint_after(std::time::Duration::from_millis(100)),
        }
    }
    let mut confirm=false;let mut cancel=false;let busy=edit.job.is_some();
    let modal=Modal::new(Id::new("ornament-notes")).frame(super::prompt::form_frame()).show(ctx,|ui| {
        ui.set_width(380.);ui.spacing_mut().item_spacing.y=14.;
        ui.label(RichText::new(crate::i18n::t("Ornament Selected Notes")).font(super::theme::section_title_font()));
        ui.add_enabled_ui(!busy,|ui| {
            for (key,label,value)in[("front","Note Beginning",&mut edit.front),("back","Note Ending",&mut edit.back)] {
                if let Some(v)=super::slider::Slider::new(ui.make_persistent_id(key),crate::i18n::t(label),*value,0.5,1.5,0.8).step(0.01).show(ui).change {*value=v.value;}
            }
            ui.horizontal(|ui| {
                let name=edit.model.as_ref().and_then(|p|p.file_name()).map(|s|s.to_string_lossy().into_owned()).unwrap_or_else(||crate::i18n::t("Select Model...").into());
                let response=ui.button(name);
                if let Some(path)=&edit.model {response.clone().on_hover_text(path.display().to_string());}
                if response.clicked()&&let Some(path)=rfd::FileDialog::new().add_filter("DNNI",&["dnni"]).pick_file(){edit.model=Some(path);}
            });
        });
        if busy{ui.spinner();}
        ui.with_layout(Layout::right_to_left(Align::Center),|ui| {
            let accent=super::theme::accent(ui);
            ui.add_enabled_ui(!busy&&edit.model.as_ref().is_some_and(|p|p.is_file()),|ui| {
                confirm=super::prompt::action_button(ui,Button::new(crate::i18n::t("确定")),vec2(80.,28.),true,accent).clicked();
            });
            cancel=ui.add_sized(vec2(80.,28.),Button::new(crate::i18n::t("取消"))).clicked();
        });
    });
    if modal.is_top_modal&&!modal.any_popup_open&&ctx.input_mut(|i|i.consume_key(Modifiers::NONE,Key::Escape)){cancel=true;}
    if cancel{return;}
    if confirm {
        let inputs=match app.editor.ornament_inputs(){Ok(v)=>v,Err(e)=>{app.error=Some(e);return;}};
        let path=edit.model.clone().unwrap();let front=edit.front;let back=edit.back;
        app.preferences.ornament_model=Some(path.clone());app.preferences.ornament_front=front;app.preferences.ornament_back=back;
        let cancel=execution::Cancellation::from_flag(edit.cancel.clone());let (tx,rx)=mpsc::channel();let ctx=ctx.clone();
        edit.job=Some(rx);
        std::thread::spawn(move|| {
            let notes=inputs.iter().map(|n|n.1).collect::<Vec<_>>();
            let result=execution::scope(cancel,||ornament::predict(&path,&notes,front,back))
                .map(|values|inputs.into_iter().zip(values).map(|((id,_),v)|(id,v)).collect()).map_err(|e|e.to_string());
            let _=tx.send(result);ctx.request_repaint();
        });
    }
    app.ornament=Some(edit);
}
