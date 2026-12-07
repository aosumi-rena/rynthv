use super::{Preferences, widgets::{row, section}};
use crate::ui::theme::{library::{self, ThemeFile}, palette::{Palette, Slot}};
use eframe::egui::*;

fn select(preferences: &mut Preferences, name: String, palette: Palette) {
    if name != preferences.palette_name && preset(preferences, &preferences.palette_name).is_none() {
        preferences.user_palettes.insert(preferences.palette_name.clone(), preferences.palette);
    }
    if preferences.voice_accent == preferences.palette.voice_accent {
        preferences.voice_accent = palette.voice_accent;
    }
    if preferences.instrument_accent == preferences.palette.instrument_accent {
        preferences.instrument_accent = palette.instrument_accent;
    }
    preferences.palette = palette;
    preferences.palette_name = name;
}

fn preset(preferences: &Preferences, name: &str) -> Option<Palette> {
    if name == library::DEFAULT_PRESET {
        Some(Palette::default())
    } else {
        preferences.user_palettes.get(name).copied()
    }
}

fn remember(preferences: &mut Preferences, theme: ThemeFile) {
    let mut name = theme.name.clone();
    let mut suffix = 2;
    while let Some(previous) = preset(preferences, &name) {
        if previous == theme.palette { break; }
        name = format!("{} ({suffix})", theme.name.chars().take(55).collect::<String>());
        suffix += 1;
    }
    if preset(preferences, &name).is_none() {
        preferences.user_palettes.insert(name.clone(), theme.palette);
    }
    select(preferences, name, theme.palette);
}

fn file_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter(crate::i18n::t("外观"), &[library::EXTENSION])
}

pub(super) fn show(ui: &mut Ui, preferences: &mut Preferences) {
    let selected = preferences.palette_name.clone();
    section(ui, crate::i18n::t("预设"));
    let mut choice = None;
    ComboBox::from_id_salt("color-preset").selected_text(&selected)
        .width(ui.available_width()).show_ui(ui, |ui| {
        let presets = std::iter::once((library::DEFAULT_PRESET, Palette::default()))
            .chain(preferences.user_palettes.iter().map(|(name, palette)| (name.as_str(), *palette)));
        for (name, palette) in presets {
            if ui.selectable_label(name == selected, name).clicked() {
                choice = Some((name.to_owned(), palette));
            }
        }
    });
    if let Some((name, palette)) = choice { select(preferences, name, palette); }
    let error_id = ui.make_persistent_id("theme-file-error");
    ui.horizontal_wrapped(|ui| {
        if ui.button(crate::i18n::t("导入主题")).clicked()
            && let Some(path) = file_dialog().pick_file() {
            let error = match ThemeFile::read(&path) {
                Ok(theme) => { remember(preferences, theme); None }
                Err(error) => Some(error),
            };
            ui.data_mut(|data| data.insert_temp(error_id, error));
        }
        if ui.button(crate::i18n::t("导出主题")).clicked()
            && let Some(path) = file_dialog().set_file_name(format!("{}.{}", selected.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_"), library::EXTENSION)).save_file() {
            let palette = Palette {
                voice_accent: preferences.voice_accent,
                instrument_accent: preferences.instrument_accent,
                ..preferences.palette
            };
            let name = path.file_stem().and_then(|name| name.to_str()).unwrap_or(&selected).to_owned();
            let theme = ThemeFile { name, palette, thumbnail: None };
            let error = match theme.write(&path) {
                Ok(()) => { remember(preferences, theme); None }
                Err(error) => Some(error),
            };
            ui.data_mut(|data| data.insert_temp(error_id, error));
        }
    });
    if let Some(error) = ui.data(|data| data.get_temp::<Option<String>>(error_id)).flatten() {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    section(ui, crate::i18n::t("颜色"));
    let original = preset(preferences, &preferences.palette_name).unwrap_or_default();
    for slot in Slot::ALL {
        let color = match slot {
            Slot::VoiceAccent => &mut preferences.voice_accent,
            Slot::InstrumentAccent => &mut preferences.instrument_accent,
            _ => preferences.palette.slot_mut(slot),
        };
        row(ui, slot.label(), |ui| {
            ui.horizontal(|ui| {
                ui.color_edit_button_srgb(color);
                if ui.add_enabled(*color != original.get(slot), Button::new(crate::i18n::t("重置"))).clicked() {
                    *color = original.get(slot);
                }
            });
        });
    }
}
