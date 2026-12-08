use crate::{app::App, model::ticks};
use eframe::egui::{text::{CCursor, CCursorRange}, *};

pub(super) fn time(app: &App, beat: f64) -> i64 {
    let step = app.view.step();
    ticks(if app.preferences.snap_graph_points { (beat / step).round() * step } else { beat })
}

#[derive(Clone)]
struct Entry<K> {
    key: K,
    at: Pos2,
    source: [f64; 2],
    text: [String; 2],
    panel: Rect,
    edited: bool,
    invalid: bool,
    focus: Option<usize>,
    frame: u64,
}

fn number(value: f64) -> String {
    if f64::from(value as f32) == value { return (value as f32).to_string(); }
    format!("{value:.9}").trim_end_matches('0').trim_end_matches('.').into()
}

pub(super) fn edit<K: Clone + PartialEq + Send + Sync + 'static>(
    ui: &Ui, scope: Id, hit: Option<(K, Pos2, [f64; 2])>, labels: [&str; 2], x_editable: bool,
    mut apply: impl FnMut(&K, [f64; 2], [f64; 2]) -> bool,
) {
    let ctx = ui.ctx();
    let frame = ctx.cumulative_frame_nr();
    let fields = [scope.with("x"), scope.with("y")];
    let close = || {
        ctx.memory_mut(|m| { for id in fields { m.surrender_focus(id); } });
        ctx.data_mut(|d| d.remove::<Entry<K>>(scope));
    };
    let Some(pointer) = ctx.pointer_hover_pos() else { close(); return; };
    let dismissed = Id::new("dismissed-point-position");
    if ctx.data(|d| d.get_temp::<Pos2>(dismissed)).is_some_and(|p| p.distance_sq(pointer) <= 16.) {
        return;
    }
    ctx.data_mut(|d| d.remove::<Pos2>(dismissed));
    let area = scope.with("coordinate-entry");
    let over_graph = ctx.layer_id_at(pointer) == Some(ui.layer_id());
    let mut entry = ctx.data(|d| d.get_temp::<Entry<K>>(scope))
        .filter(|e| e.frame + 1 >= frame);
    let panel = entry.as_ref().map_or(Rect::NOTHING, |e| e.panel);
    if !ui.is_enabled() || !ctx.memory(|m| m.allows_interaction(ui.layer_id()))
        || !ctx.input(|i| i.focused) || Popup::is_any_open(ctx)
        || ctx.input(|i| i.pointer.any_down()) && !panel.contains(pointer)
        || ctx.text_edit_focused() && !ctx.memory(|m| m.focused().is_some_and(|id| fields.contains(&id)))
    {
        close();
        return;
    }
    let hit = hit.filter(|_| over_graph);
    if let Some((key, at, source)) = hit {
        if entry.as_ref().is_none_or(|e| e.key != key && !e.edited) {
            entry = Some(Entry {
                key, at, source, text: source.map(number),
                panel: Rect::NOTHING, edited: false, invalid: false, focus: Some(if x_editable { 0 } else { 1 }), frame,
            });
        } else if let Some(e) = &mut entry && e.key == key {
            e.at = at;
            if e.source != source { close(); return; }
        }
    } else if entry.as_ref().is_none_or(|e| !e.edited
        && !e.panel.union(Rect::from_center_size(e.at, Vec2::splat(12.))).contains(pointer)) {
        close();
        return;
    }
    let Some(mut e) = entry else { return; };
    let owned = ctx.memory(|m| fields.iter().position(|id| m.has_focus(*id)));
    let escape = owned.is_some() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    let enter = owned.is_some() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    if let Some(index) = owned && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)
        || i.consume_key(Modifiers::SHIFT, Key::Tab)) {
        e.focus = Some(if x_editable { 1 - index } else { 1 });
    }
    let response = Area::new(area).order(Order::Foreground).movable(false)
        .fixed_pos(e.at + vec2(9., 9.)).show(ctx, |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (index, label) in labels.iter().enumerate() {
                        ui.small(*label);
                        if index == 0 && !x_editable {
                            ui.weak(&e.text[index]);
                            continue;
                        }
                        let field = fields[index];
                        let edit = ui.add(TextEdit::singleline(&mut e.text[index]).id(field)
                            .desired_width(74.).char_limit(32));
                        if e.focus == Some(index) && edit.enabled() {
                            edit.request_focus();
                            let mut state = TextEdit::load_state(ctx, field).unwrap_or_default();
                            state.cursor.set_char_range(Some(CCursorRange::two(
                                CCursor::new(0), CCursor::new(e.text[index].chars().count()),
                            )));
                            state.store(ctx, field);
                            e.focus = None;
                            ctx.request_repaint();
                        }
                        if edit.changed() { e.edited = true; e.invalid = false; }
                        if edit.has_focus() {
                            ctx.memory_mut(|m| m.set_focus_lock_filter(field, EventFilter {
                                tab: true, escape: true, horizontal_arrows: true, ..Default::default()
                            }));
                        }
                    }
                });
                if e.invalid { ui.colored_label(ui.visuals().error_fg_color, crate::i18n::t("Invalid point coordinates")); }
            });
        });
    let mut done = escape;
    if enter {
        let parsed = [0, 1].map(|i| {
            let s = e.text[i].trim();
            if s == number(e.source[i]) { Some(e.source[i]) }
            else { s.replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite()) }
        });
        if let [Some(x), Some(y)] = parsed && apply(&e.key, e.source, [x, y]) {
            done = true;
        } else {
            e.invalid = true;
            ctx.request_repaint();
        }
    }
    if done {
        ctx.data_mut(|d| d.insert_temp(dismissed, pointer));
        close();
    } else {
        e.frame = frame;
        e.panel = response.response.rect;
        ctx.data_mut(|d| d.insert_temp(scope, e));
    }
}
