mod pages;
mod dictionaries;
mod appearance;
mod recording;
mod experiments;
mod override_controls;
mod vocoder;
mod waveform;
mod preferences;
mod shortcuts;
mod articulation_shortcuts;
mod widgets;

use crate::{
    app::App,
    ui::{
        child,
        icons::{Icon, IconButton},
        theme::*,
    },
};
use eframe::egui::*;
pub use preferences::Preferences;

pub(super) use override_controls::model_field;



use crate::ui::theme::palette::tokens;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Page {
    #[default]
    General,
    Appearance,
    Audio,
    Editing,
    Recording,
    Rendering,
    Shortcuts,
    Experiments,
    Resources,
}

impl Page {
    const ALL: [Self; 9] = [
        Self::General,
        Self::Appearance,
        Self::Audio,
        Self::Editing,
        Self::Recording,
        Self::Rendering,
        Self::Shortcuts,
        Self::Experiments,
        Self::Resources,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Resources=>crate::i18n::t("Manage Resources"),
            Self::General => crate::i18n::t("常规"),
            Self::Appearance => crate::i18n::t("外观"),
            Self::Audio => crate::i18n::t("音频与 MIDI"),
            Self::Editing => crate::i18n::t("编辑器"),
            Self::Recording => crate::i18n::t("录制"),
            Self::Rendering => crate::i18n::t("Rendering"),
            Self::Experiments => crate::i18n::t("实验功能"),
            Self::Shortcuts => crate::i18n::t("快捷键"),
        }
    }
}

pub fn show(app: &mut App, ctx: &Context) {
    let id = Id::new("settings-page");
    let mut page = ctx.data_mut(|data| data.get_temp::<Page>(id).unwrap_or_default());
    let previous_page = page;
    let size = (ctx.content_rect().size() - vec2(40.0, 48.0))
        .min(vec2(800.0, 610.0))
        .max(vec2(240.0, 240.0));
    let before = app.preferences.clone();
    let mut close = false;
    let modal = Modal::new(Id::new("settings"))
        .backdrop_color(Color32::from_black_alpha(115))
        .frame(
            Frame::new()
                .fill(tokens().surface)
                .corner_radius(4)
                .stroke(Stroke::new(1.0, tokens().divider)),
        )
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let header = Rect::from_min_size(rect.min, vec2(rect.width(), 50.0));
            let mut title = child(ui, header.shrink2(vec2(18.0, 10.0)), "settings-title");
            title.spacing_mut().interact_size.y = 30.0;
            title.horizontal(|ui| {
                let (icon, _) = ui.allocate_exact_size(Vec2::splat(17.0), Sense::hover());
                Icon::Settings.paint(ui, icon, MUTED());
                ui.label(RichText::new(crate::i18n::t("设置")).font(section_title_font()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui
                        .add(
                            IconButton::new(Icon::Close, crate::i18n::t("关闭设置"))
                                .size(Vec2::splat(24.0))
                                .icon_size(13.0),
                        )
                        .clicked();
                });
            });
            ui.painter().hline(
                header.x_range(),
                header.bottom(),
                Stroke::new(1.0, tokens().panel),
            );
            let nav_width = if size.x >= 680.0 { 188.0 } else { 148.0 };
            let split = rect.left() + nav_width;
            let nav_rect = Rect::from_min_max(
                pos2(rect.left() + 12.0, header.bottom() + 16.0),
                pos2(split - 16.0, rect.bottom() - 12.0),
            );
            let mut nav = child(ui, nav_rect, "settings-navigation");
            ScrollArea::vertical()
                .id_salt("settings-navigation-scroll")
                .show(&mut nav, |ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    for candidate in Page::ALL {
                        if navigation(ui, candidate, page == candidate).clicked() {
                            page = candidate;
                        }
                    }
                });
            ui.painter().vline(
                split,
                header.bottom() + 8.0..=rect.bottom() - 8.0,
                Stroke::new(1.0, tokens().divider),
            );
            let content_rect = Rect::from_min_max(
                pos2(split + 20.0, header.bottom() + 18.0),
                rect.max - vec2(20.0, 18.0),
            );
            let mut content = child(ui, content_rect, ("settings-content", page));
            content.spacing_mut().item_spacing.y = 8.0;
            content.spacing_mut().interact_size.y = 30.0;
            content.visuals_mut().widgets.inactive.bg_fill = tokens().button;
            content.visuals_mut().widgets.inactive.weak_bg_fill = tokens().button;
            content.visuals_mut().widgets.inactive.corner_radius = CornerRadius::same(4);
            ScrollArea::vertical()
                .id_salt(("settings-page-scroll", page))
                .show(&mut content, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(page.label())
                            .font(section_title_font())
                            .size(15.0),
                    );
                    ui.add_space(18.0);
                    match page {
                        Page::Resources=>{
                            ui.horizontal(|ui|{
                                if ui.button(crate::i18n::t("管理歌声")).clicked(){app.voice_manager=true;app.settings=false;}
                                if ui.button(crate::i18n::t("Manage Instruments")).clicked(){app.instrument_manager=true;app.settings=false;}
                            });
                            crate::ui::voice_library::settings(app,ui);ui.separator();crate::ui::instruments::settings(app,ui);
                            dictionaries::show(app,ui);
                            widgets::section(ui,crate::i18n::t("Audio to Notes"));
                            model_field(ui,"audio2score.dnni",&mut app.preferences.audio_score_model);
                        },
                        Page::General => pages::general(app, ui),
                        Page::Appearance => appearance::show(ui, &mut app.preferences),
                        Page::Audio => pages::audio(app, ui),
                        Page::Editing => pages::editing(app, ui),
                        Page::Recording => recording::show(app, ui),
                        Page::Rendering => pages::rendering(app, ui),
        Page::Experiments => experiments::show(app,ui),
                        Page::Shortcuts => shortcuts::show(app,ui),
                    }
                });
        });
    ctx.data_mut(|data| data.insert_temp(id, page));
    if app.preferences != before {
        app.preferences.apply(ctx);
    }
    if close || (modal.is_top_modal && !modal.any_popup_open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))) {
        app.settings = false;
    }
    if !app.settings || page != previous_page {
        articulation_shortcuts::cancel(ctx);
    }
}

fn navigation(ui: &mut Ui, page: Page, selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    if selected || response.hovered() {
        ui.painter()
            .rect_filled(rect, 4, if selected { BUTTON_ACTIVE() } else { BUTTON() });
    }
    let icon = Rect::from_center_size(rect.left_center() + vec2(19.0, 0.0), Vec2::splat(18.0));
    match page {
        Page::Resources=>Icon::Cloud.paint(ui,icon,MUTED()),
        Page::Experiments => Icon::Settings.paint(ui,icon,MUTED()),
        Page::General => Icon::Settings.paint(ui, icon, MUTED()),
        Page::Appearance => Icon::PitchDraw.paint(ui, icon, MUTED()),
        Page::Editing => Icon::Notes.paint(ui, icon, MUTED()),
        Page::Recording => {
            ui.painter()
                .circle_stroke(icon.center(), 7.0, Stroke::new(1.0, MUTED()));
        }
        Page::Rendering => Icon::Render.paint(ui, icon, MUTED()),
        Page::Audio => widgets::speaker(ui, icon),
        Page::Shortcuts => widgets::keyboard(ui, icon),
    }
    ui.painter().text(
        rect.left_center() + vec2(37.0, 0.0),
        Align2::LEFT_CENTER,
        page.label(),
        if selected {
            section_title_font()
        } else {
            FontId::proportional(12.0)
        },
        TEXT(),
    );
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, page.label())
    });
    response.on_hover_cursor(CursorIcon::PointingHand)
}
