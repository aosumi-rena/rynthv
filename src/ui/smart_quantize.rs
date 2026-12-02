use crate::{app::App,model::EntityId};
use eframe::egui::*;
pub struct Dialog {instance:EntityId,track:EntityId,revision:u64,value:f32}
pub fn open(app:&mut App) {
    app.commit_lyric();super::tempo_input::finish(app);app.editor.finish();
    if app.editor.selected.is_empty(){return;}
    app.smart_quantize=Some(Dialog{instance:app.editor.instance,track:app.editor.track,
        revision:app.editor.revision,value:app.preferences.quantize_simplicity});
}
pub fn show(app:&mut App,ctx:&Context) {
    let Some(mut edit)=app.smart_quantize.take()else{return};
    if edit.instance!=app.editor.instance||edit.track!=app.editor.track||edit.revision!=app.editor.revision{return;}
    let mut confirm=false;let mut cancel=false;
    let modal=Modal::new(Id::new("smart-quantization")).frame(super::prompt::form_frame()).show(ctx,|ui|{
        ui.set_width(360.);ui.spacing_mut().item_spacing.y=12.;
        ui.label(RichText::new(crate::i18n::t("Smart Quantization")).font(super::theme::section_title_font()));
        if let Some(change)=super::slider::Slider::new(ui.make_persistent_id("rhythmic-simplicity"),
            crate::i18n::t("Rhythmic Simplification"),f64::from(edit.value),-5.,5.,0.).step(0.1).show(ui).change {edit.value=change.value as f32;}
        ui.horizontal(|ui|{ui.weak(crate::i18n::t("Conservative"));ui.with_layout(Layout::right_to_left(Align::Center),|ui|{ui.weak(crate::i18n::t("Aggressive"));});});
        ui.add_space(8.);
        ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
            let color=super::theme::accent(ui);
            confirm=super::prompt::action_button(ui,Button::new(crate::i18n::t("确定")),vec2(80.,28.),true,color).clicked();
            cancel=ui.add_sized(vec2(80.,28.),Button::new(crate::i18n::t("取消"))).clicked();
        });
    });
    if modal.is_top_modal&&!modal.any_popup_open&&ctx.input_mut(|i|i.consume_key(Modifiers::NONE,Key::Escape)){cancel=true;}
    if confirm {
        match app.editor.smart_quantize(edit.value) {Ok(())=>app.preferences.quantize_simplicity=edit.value,Err(e)=>app.error=Some(e)}
    }else if !cancel {app.smart_quantize=Some(edit);}
}
