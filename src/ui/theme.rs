use eframe::egui::*;
mod fonts;
pub mod library;
pub mod palette;
use palette::{Palette, tokens};
#[allow(non_snake_case)]
pub fn BACKGROUND() -> Color32 { tokens().background }
#[allow(non_snake_case)]
pub fn PANEL() -> Color32 { tokens().panel }
#[allow(non_snake_case)]
pub fn CANVAS() -> Color32 { tokens().canvas }
#[allow(non_snake_case)]
pub fn ROW() -> Color32 { tokens().row }
#[allow(non_snake_case)]
pub fn BLACK_ROW() -> Color32 { tokens().black_row }
#[allow(non_snake_case)]
pub fn GRID() -> Color32 { tokens().grid }
#[allow(non_snake_case)]
pub fn TEXT() -> Color32 { tokens().text }
#[allow(non_snake_case)]
pub fn MUTED() -> Color32 { tokens().muted }
#[allow(non_snake_case)]
pub fn EDGE() -> Color32 { tokens().edge }
#[allow(non_snake_case)]
pub fn BORDER() -> Color32 { tokens().border }
#[allow(non_snake_case)]
pub fn BUTTON() -> Color32 { tokens().button }
#[allow(non_snake_case)]
pub fn BUTTON_HOVER() -> Color32 { tokens().button_hover }
#[allow(non_snake_case)]
pub fn BUTTON_ACTIVE() -> Color32 { tokens().button_active }
#[allow(non_snake_case)]
pub fn ICON_TOOL() -> Color32 { tokens().icon_tool }

pub use fonts::install as fonts;
pub const GREEN: Color32 = Color32::from_rgb(125, 178, 53);
pub fn accent(ui: &Ui) -> Color32 {
    ui.visuals().selection.stroke.color
}
pub fn set_accent(ui: &mut Ui, rgb: [u8; 3]) {
    let color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    if ui.ctx().style_of(Theme::Dark).visuals.selection.stroke.color != color {
        ui.ctx().style_mut_of(Theme::Dark, |style| {
            style.visuals.selection.stroke = Stroke::new(1.0, color);
            style.visuals.selection.bg_fill = color.lerp_to_gamma(PANEL(), 0.7);
        });
    }
    ui.visuals_mut().selection.stroke = Stroke::new(1.0, color);
    ui.visuals_mut().selection.bg_fill = color.lerp_to_gamma(PANEL(), 0.7);
}

pub fn section_title_font() -> FontId {
    FontId::new(12.0, FontFamily::Name("SectionTitle".into()))
}

pub fn install(ctx: &Context) {
    let mut style = Style {
        visuals: Visuals::dark(),
        ..Default::default()
    };
    style.spacing.item_spacing = vec2(6.0, 6.0);
    style.spacing.button_padding = vec2(7.0, 4.0);
    style.spacing.interact_size.y = 24.0;
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(12.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(12.0));
    style.visuals.selection.stroke = Stroke::new(1.0, GREEN);
    ctx.set_theme(Theme::Dark);
    ctx.set_style_of(Theme::Dark, style);
    style_colors(ctx);
}

pub fn set_palette(ctx: &Context, palette: Palette) {
    if palette::set(palette) { style_colors(ctx); ctx.request_repaint(); }
}

fn style_colors(ctx: &Context) {
    ctx.style_mut_of(Theme::Dark, |style| {
        style.visuals.panel_fill = PANEL();
        style.visuals.window_fill = PANEL();
        style.visuals.extreme_bg_color = BACKGROUND();
        style.visuals.override_text_color = Some(TEXT());
        style.visuals.selection.bg_fill = style.visuals.selection.stroke.color.lerp_to_gamma(PANEL(), 0.7);
        style.visuals.widgets.noninteractive.fg_stroke.color = TEXT();
        style.visuals.widgets.inactive.fg_stroke.color = ICON_TOOL();
        style.visuals.widgets.hovered.fg_stroke.color = TEXT();
        style.visuals.widgets.active.fg_stroke.color = TEXT();
        style.visuals.widgets.inactive.bg_fill = BUTTON();
        style.visuals.widgets.inactive.weak_bg_fill = BUTTON();
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(0.5, BORDER());
        style.visuals.widgets.hovered.bg_fill = BUTTON_HOVER();
        style.visuals.widgets.hovered.weak_bg_fill = BUTTON_HOVER();
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(0.5, BORDER());
        style.visuals.widgets.active.bg_fill = BUTTON_ACTIVE();
        style.visuals.widgets.active.weak_bg_fill = BUTTON_ACTIVE();
        style.visuals.widgets.active.bg_stroke = Stroke::new(0.5, BORDER());
        style.visuals.widgets.inactive.corner_radius = CornerRadius::same(2);
        style.visuals.widgets.hovered.corner_radius = CornerRadius::same(2);
        style.visuals.widgets.active.corner_radius = CornerRadius::same(2);
    });
}
