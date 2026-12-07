use crate::ui::pitch_pixels::{PixelBucket, flush};
use crate::{app::App, model::ticks, ui::timeline};
use eframe::egui::*;

pub(super) fn draw(app: &App, painter: &Painter, canvas: Rect, origin: f64, curves: &[&[f32]]) {
    let clip = canvas.intersect(painter.clip_rect());
    if !clip.is_positive() { return; }
    let seconds_at = |px| app.editor.project.time.seconds_at(ticks(
        timeline::beat_at(canvas, &app.view.piano, px)));
    let first = (((seconds_at(clip.left()) - origin) * 200.).floor().max(0.) as usize)
        .saturating_sub(1);
    let last = (((seconds_at(clip.right()) - origin) * 200.).ceil().max(0.) as usize)
        .saturating_add(2).min(curves.iter().map(|curve| curve.len()).max().unwrap_or(0));
    let coordinates: Vec<_> = (first..last)
        .map(|i| super::x(app, canvas, origin + i as f64 / 200.))
        .collect();
    let pixels_per_point = painter.ctx().pixels_per_point();
    let stroke = Stroke::new(1., Color32::from_rgba_unmultiplied(215, 213, 220, 170));
    for curve in curves {
        let mut line = Vec::with_capacity((last.saturating_sub(first))
            .min((clip.width() * pixels_per_point).ceil() as usize * 4 + 8));
        let mut bucket: Option<PixelBucket> = None;
        for (i, &px) in (first..last.min(curve.len())).zip(&coordinates) {
            if px < clip.left() - 2. || px > clip.right() + 2. { continue; }
            let midi = 69. + 12. * (curve[i] / 440.).log2();
            if !midi.is_finite() {
                flush(&mut bucket, &mut line);
                paint(painter, &mut line, stroke);
                continue;
            }
            let point = pos2(px, canvas.top() + (app.view.top_pitch - midi + 0.5) * app.view.row_height);
            let pixel = (px * pixels_per_point).floor() as i64;
            PixelBucket::sample(&mut bucket, &mut line, pixel, i, point);
        }
        flush(&mut bucket, &mut line);
        paint(painter, &mut line, stroke);
    }
}

fn paint(painter: &Painter, points: &mut Vec<Pos2>, stroke: Stroke) {
    if points.len() > 1 { painter.add(Shape::line(std::mem::take(points), stroke)); }
    else { points.clear(); }
}
