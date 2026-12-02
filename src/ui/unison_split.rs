use crate::{app::App, model::EntityId};
use eframe::egui::*;

pub struct Dialog {
    instance: EntityId,
    revision: u64,
    track: EntityId,
    total: usize,
    per_track: usize,
    unload: bool,
}

pub fn open(app: &mut App) {
    app.commit_lyric();
    super::tempo_input::finish(app);
    app.editor.finish();
    if let Ok(total) = app.editor.unison_split_count() {
        if total < 2 { return; }
        app.unison_split = Some(Dialog {
            instance: app.editor.instance,
            revision: app.editor.revision,
            track: app.editor.track,
            total,
            per_track: (total / 2).clamp(1, 4),
            unload: false,
        });
    }
}

pub fn show(app: &mut App, ctx: &Context) {
    let Some(mut edit) = app.unison_split.take() else { return; };
    if edit.instance != app.editor.instance || edit.revision != app.editor.revision
        || edit.track != app.editor.track { return; }
    let mut confirm = false;
    let mut cancel = false;
    let modal = Modal::new(Id::new("split-unison"))
        .frame(super::prompt::form_frame())
        .show(ctx, |ui| {
            ui.set_width(360.);
            ui.spacing_mut().item_spacing.y = 12.;
            ui.label(RichText::new(crate::i18n::t("Split Unison into Tracks"))
                .font(super::theme::section_title_font()));
            if let Some(change) = super::slider::Slider::new(
                ui.make_persistent_id(("split-unison-count",edit.track)),
                crate::i18n::t("Number of Voices per Track"),
                edit.per_track as f64, 1., (edit.total - 1) as f64,
                (edit.total / 2).clamp(1, 4) as f64,
            ).step(1.).show(ui).change {
                edit.per_track = change.value as usize;
            }
            ui.checkbox(&mut edit.unload, crate::i18n::t("Unload voices on new tracks"));
            ui.label(crate::lformat!("{} new tracks will be created.", edit.total.div_ceil(edit.per_track)));
            ui.add_space(8.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let color = super::theme::accent(ui);
                if super::prompt::action_button(ui, Button::new(crate::i18n::t("确定")),
                    vec2(80.,28.),true,color).clicked() { confirm = true; }
                if ui.add_sized(vec2(80.,28.), Button::new(crate::i18n::t("取消"))).clicked() {cancel = true;}
            });
        });
    if modal.is_top_modal && !modal.any_popup_open
        && ctx.input_mut(|i|i.consume_key(Modifiers::NONE,Key::Escape)) {cancel = true;}
    if confirm {
        if let Err(error) = app.editor.split_unison_tracks(edit.per_track, edit.unload) {
            app.error = Some(error);
        }
    } else if !cancel { app.unison_split = Some(edit); }
}
