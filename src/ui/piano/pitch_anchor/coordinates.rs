use super::{blocked, geometry, id};
use crate::{app::App, model::{GroupRef, PitchControl, beats, ticks}, ui::{graph_points, group_geometry::clip_rect}};
use eframe::egui::*;

pub(in crate::ui::piano) fn show(app: &mut App, ui: &Ui, canvas: Rect) {
    if app.gesture.is_some() || app.editor.is_editing() || blocked(app, ui.ctx()) { return; }
    let Some(reference) = app.editor.active_ref().cloned() else { return; };
    let clip = clip_rect(&reference, canvas, &app.view.piano).intersect(ui.clip_rect());
    let mut nearest = None;
    if let Some(pointer) = ui.ctx().pointer_hover_pos().filter(|p| clip.contains(*p)) {
        let mut distance = 7.;
        let mut offer = |key: &str, knot: Option<usize>, t: i64, y: f64| {
            let at = geometry::screen(app, canvas, &reference, t, y);
            let d = at.distance(pointer);
            if d < distance && clip.contains(at) {
                distance = d;
                nearest = Some(((key.to_owned(), knot), at,
                    [beats(t.saturating_add(reference.blick_offset)), y + f64::from(reference.pitch_offset)]));
            }
        };
        if let Some(group) = app.editor.group() {
            let left = ticks(crate::ui::timeline::beat_at(canvas, &app.view.piano, pointer.x - 7.))
                .saturating_sub(reference.blick_offset);
            let right = ticks(crate::ui::timeline::beat_at(canvas, &app.view.piano, pointer.x + 7.))
                .saturating_sub(reference.blick_offset);
            for control in &group.pitch_controls {
                match control {
                    PitchControl::Point(p) => offer(&p.id, None, p.pos, p.pitch),
                    PitchControl::Curve(c) => {
                        let start = c.points.partition_point(|p| p.0 < left.saturating_sub(c.pos));
                        for (i, &(t, y)) in c.points.iter().enumerate().skip(start)
                            .take_while(|(_, p)| p.0 <= right.saturating_sub(c.pos)) {
                            offer(&c.id, Some(i), c.pos.saturating_add(t), c.pitch + y);
                        }
                    }
                    PitchControl::Unsupported(_) => {}
                }
            }
        }
        for p in &app.piano_anchor.candidates { offer(&p.id, None, p.pos, p.pitch); }
    }
    if let Some((_, at, _)) = &nearest {
        ui.painter().circle_stroke(*at, 5., Stroke::new(1., crate::ui::theme::accent(ui)));
    }
    let scope = ui.make_persistent_id(("pitch-coordinates", reference.id, &reference.group_id, app.editor.revision));
    graph_points::edit(ui, scope, nearest, [crate::i18n::t("Beat"), "MIDI"], true, |(key, knot), old, new| {
        update(app, &reference, key, *knot, old, new)
    });
}

fn update(app: &mut App, reference: &GroupRef, key: &str, knot: Option<usize>, old: [f64; 2], new: [f64; 2]) -> bool {
    if !(beats(reference.blick_absolute_begin)..=beats(reference.visible_end())).contains(&new[0])
        || !(0.0..=127.).contains(&new[1]) { return false; }
    if old == new { return true; }
    let Some(time) = ticks(new[0]).checked_sub(reference.blick_offset) else { return false; };
    let pitch = new[1] - f64::from(reference.pitch_offset);
    let Some(group) = app.editor.group() else { return false; };
    let stored = group.pitch_controls.iter().position(|c| id(c) == Some(key));
    let candidate = app.piano_anchor.candidates.iter().find(|p| p.id == key);
    let mut next = match stored {
        Some(i) => group.pitch_controls[i].clone(),
        None => match candidate { Some(p) => PitchControl::Point(p.clone()), None => return false },
    };
    match (&mut next, knot) {
        (PitchControl::Point(p), None) => { p.pos = time; p.pitch = pitch; }
        (PitchControl::Curve(c), Some(i)) if i < c.points.len() => {
            let Some(offset) = time.checked_sub(c.pos) else { return false; };
            if i > 0 && c.points[i - 1].0 >= offset || c.points.get(i + 1).is_some_and(|p| p.0 <= offset) { return false; }
            c.points[i] = (offset, pitch - c.pitch);
        }
        _ => return false,
    }
    app.editor.begin(crate::i18n::t("移动参数控制点"));
    let controls = &mut app.editor.group_mut().unwrap().pitch_controls;
    if let Some(i) = stored { controls[i] = next; } else { controls.push(next); }
    app.editor.finish();
    app.piano_anchor.candidates.retain(|p| p.id != key);
    true
}
