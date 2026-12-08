use crate::ui::{state::Viewport, theme::*};
use eframe::egui::*;

pub fn horizontal(
    ui: &mut Ui,
    id: &'static str,
    rect: Rect,
    view: &mut Viewport,
    project_end: f64,
) {
    if !rect.is_positive() {
        return;
    }
    let visible = rect.width() as f64 / view.beat_width as f64;
    let total = project_end.max(128.0).max(view.start + visible) - view.min_start;
    let width = (rect.width() * (visible / total) as f32).max(16.0).min(rect.width());
    let span = (rect.width() - width).max(1.0);
    let max_start = (total - visible).max(0.0);
    let x = rect.left()
        + if max_start > 0.0 {
            ((view.start - view.min_start) / max_start) as f32 * span
        } else {
            0.0
        };
    let handle = Rect::from_min_size(pos2(x, rect.center().y - 1.5), vec2(width, 3.0));
    let response = ui
        .interact(rect, Id::new(id), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    ui.painter().rect_filled(
        handle,
        1,
        if response.hovered() || response.dragged_by(PointerButton::Primary) {
            TEXT()
        } else {
            MUTED()
        },
    );
    if response.dragged_by(PointerButton::Primary) {
        view.start = (view.start + response.drag_delta().x as f64 / span as f64 * max_start)
            .clamp(view.min_start, view.min_start + max_start);
    } else if response.clicked()
        && let Some(p) = response.interact_pointer_pos()
    {
        view.start = (view.min_start + (p.x - rect.left() - width / 2.0) as f64 / span as f64 * max_start)
            .clamp(view.min_start, view.min_start + max_start);
    }
}

pub fn vertical(ui: &mut Ui, rect: Rect, top_pitch: &mut f32, row_height: f32) {
    if !rect.is_positive() {
        return;
    }
    let visible = rect.height() / row_height;
    let height = (rect.height() * visible / 128.0).max(18.0).min(rect.height());
    let span = (rect.height() - height).max(1.0);
    let y = rect.top() + (127.0 - *top_pitch) / 115.0 * span;
    let handle = Rect::from_min_size(pos2(rect.center().x - 1.5, y), vec2(3.0, height));
    let response = ui
        .interact(rect, Id::new("pitch-scrollbar"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    ui.painter().rect_filled(
        handle,
        1,
        if response.hovered() || response.dragged_by(PointerButton::Primary) {
            TEXT()
        } else {
            MUTED()
        },
    );
    if response.dragged_by(PointerButton::Primary) {
        *top_pitch = (*top_pitch - response.drag_delta().y / span * 115.0).clamp(12.0, 127.0);
    } else if response.clicked()
        && let Some(p) = response.interact_pointer_pos()
    {
        *top_pitch = (127.0 - (p.y - rect.top() - height / 2.0) / span * 115.0).clamp(12.0, 127.0);
    }
}
