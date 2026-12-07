use crate::{app::App, midi::recording::Quantization, model::beats};
use eframe::egui::*;

pub fn dialog(app: &mut App, ctx: &Context) {
    if !app.recording.has_dialog() {
        return;
    }
    let mut decision = None;
    let modal = Modal::new(Id::new("recorded-note-timing"))
        .frame(super::prompt::form_frame())
        .show(ctx, |ui| {
            ui.set_min_width(280.);
            ui.heading(crate::i18n::t("Quantize Recorded Notes"));
            ui.add_space(6.);
            for policy in [Quantization::None, Quantization::Grid, Quantization::Smart] {
                if ui
                    .add_sized(
                        [ui.available_width(), 28.],
                        Button::new(crate::i18n::t(policy.label())),
                    )
                    .clicked()
                {
                    decision = Some(policy);
                }
            }
        });
    if modal.is_top_modal
        && !modal.any_popup_open
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
    {
        decision = Some(Quantization::None);
    }
    if let Some(policy) = decision {
        app.finish_midi_take(policy);
    }
}

pub fn preview(app: &App, ui: &Ui, canvas: Rect) {
    if !app.recording.active() {
        return;
    }
    let painter = ui.painter().with_clip_rect(canvas);
    let fill = super::theme::accent(ui).gamma_multiply(0.75);
    for (at, duration, pitch) in app.recording.preview(app.editor.track) {
        let x = super::timeline::x_at(canvas, &app.view.piano, beats(at));
        let right = super::timeline::x_at(canvas, &app.view.piano, beats(at + duration));
        let y = canvas.top() + (app.view.top_pitch - pitch as f32) * app.view.row_height;
        let rect = Rect::from_min_size(
            pos2(x, y + 1.),
            vec2((right - x).max(1.), (app.view.row_height - 2.).max(1.)),
        );
        if rect.intersects(canvas) {
            painter.rect_filled(rect, 2, fill);
        }
    }
}
