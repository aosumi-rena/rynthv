use crate::{
    i18n::t,
    ui::{prompt, theme},
};
use eframe::egui::{Align, Button, Context, Id, Key, Layout, Modal, Modifiers, RichText, Ui, vec2};
use rynthv::storage::sv1_migration::Sv1MigrationOptions;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConversionAction {
    Cancel,
    ImportWithoutChanges,
    ApplyChanges,
}

fn conversions(ui: &mut Ui, options: &mut Sv1MigrationOptions) {
    ui.checkbox(
        &mut options.convert_manual_mode,
        t("Convert Manual mode to Rigid/Stable mode"),
    );
    ui.checkbox(
        &mut options.convert_manual_pitch,
        t("Convert Manual mode pitch into Control Points"),
    );
    ui.checkbox(
        &mut options.convert_pitch_deviation,
        t("Convert Pitch Deviation into Control Curves"),
    );
    ui.checkbox(&mut options.reset_ai_retakes, t("Reset AI Retakes"));
    ui.checkbox(&mut options.remap_tension, t("Remap Tension parameters"));
    ui.checkbox(
        &mut options.reset_phoneme_strength,
        t("Reset Phoneme Strength"),
    );
}

pub fn dialog(ctx: &Context, options: &mut Sv1MigrationOptions) -> Option<ConversionAction> {
    let modal = Modal::new(Id::new("sv1-project-conversion")).frame(prompt::form_frame()).show(ctx, |ui| {
        ui.set_width(480.);
        ui.spacing_mut().item_spacing.y=10.;
        ui.heading(t("Project Conversion"));
        ui.label(t("This project was created with Synthesizer V Studio 1. If you plan to use R3 voice banks, you may want to update its pitch and expression settings."));
        ui.label(t("Choose which changes to apply:"));
        conversions(ui, options);
        ui.add_space(12.);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let cancel = ui.button(t("取消")).clicked();
            let apply = Button::new(RichText::new(t("Apply Changes")).color(theme::CANVAS())).corner_radius(4);
            let apply = prompt::action_button(ui,apply,vec2(128.,30.),true,theme::accent(ui)).clicked();
            let keep = Button::new(t("Import Without Changes")).corner_radius(4);
            let keep = prompt::action_button(ui,keep,vec2(180.,30.),true,theme::BUTTON()).clicked();
            if cancel {Some(ConversionAction::Cancel)} else if apply {Some(ConversionAction::ApplyChanges)}
            else if keep {Some(ConversionAction::ImportWithoutChanges)} else {None}
        }).inner
    });
    if modal.inner.is_some() || !modal.is_top_modal || modal.any_popup_open {
        return modal.inner;
    }
    ctx.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::Escape) {
            Some(ConversionAction::Cancel)
        } else if input.consume_key(Modifiers::NONE, Key::Enter) {
            Some(ConversionAction::ApplyChanges)
        } else {
            None
        }
    })
}
