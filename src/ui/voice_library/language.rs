use super::{error_label};
use crate::ui::language_picker::{self, Choice};
use crate::{
    app::App,
    model::{Language, database_language},
    ui::theme::*,
};
use eframe::egui::*;

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let Some(config) = app
        .voice_inventory()
        .and_then(|voice| voice.configuration.as_ref())
    else {
        crate::ui::panels::controls::disabled_field(ui, crate::i18n::t("未加载歌声"), true, crate::i18n::t("加载声库后可选择其支持的语言"));
        return;
    };
    let Some(native) = Language::parse(&config.default_language) else {
        if config.family.is_standard() {
            ui.label(&config.default_language);
            return;
        }
        error_label(
            ui,
            crate::lformat!("无法识别声库默认语言：{}", config.default_language),
        );
        return;
    };
    let languages: Vec<_> = config
        .supported_languages
        .iter()
        .filter_map(|id| Language::parse(id))
        .collect();
    let family = config.family;
    let pronunciation_supported = family == crate::synthesis::voice::VoiceFamily::Sv2;
    let track = &app.editor.current_track().main_ref;
    let target = app.editor.active_ref().unwrap_or(track);
    let model = target.extra.get("advancedDictionary").and_then(serde_json::Value::as_str);
    let original = if model == Some("") {
        Choice::Native(native.id().to_owned())
    } else {
        Choice::read(target.database.get("languageOverride").and_then(serde_json::Value::as_str), model)
    };
    let mut selected = original.clone();
    let inherited_model = (target.id != track.id).then(|| track.extra.get("advancedDictionary"))
        .flatten().and_then(serde_json::Value::as_str).filter(|id| !id.is_empty());
    let inherited = if target.id != track.id {
        database_language(&track.database, native)
    } else {
        Ok(native)
    };
    let mut default_database = target.database.clone();
    if let Some(database) = default_database.as_object_mut() {
        database.insert("languageOverride".into(), "".into());
    }
    let default = inherited.and_then(|inherited| database_language(&default_database, inherited));
    let default_label = if let Some(model) = inherited_model {
        crate::lformat!("{} (默认)", Choice::Model(model.to_owned()).label(app, ""))
    } else {
        match &default {
            Ok(language) => crate::lformat!("{} (默认)", crate::i18n::t(language.label())),
            Err(_) => crate::i18n::t("默认语言不可用").into(),
        }
    };
    let inherited_model = inherited_model.map(str::to_owned);
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 28.0;
        ui.spacing_mut().button_padding = vec2(8.0, 5.0);
        ui.visuals_mut().widgets.inactive.bg_fill = BORDER();
        ui.visuals_mut().widgets.inactive.corner_radius = CornerRadius::same(4);
        let default_supported = inherited_model.is_some() || default.as_ref().is_ok_and(|lang| languages.contains(lang));
        language_picker::show(ui, app, "voice-language", &mut selected, false, &default_label, default_supported, Some(family), &languages);
    });
    if selected != original {
        app.commit_lyric();
        let result = match &selected {
            Choice::Model(id) => app.editor.set_voice_advanced_language(id),
            Choice::Native(id) => app.editor.set_voice_language(Language::parse(id)),
            Choice::Inherit => app.editor.set_voice_language(None),
        };
        if let Err(error) = result {
            app.error = Some(error);
        }
    }

    let effective = match &selected {
        Choice::Native(id) => Language::parse(id),
        Choice::Inherit if inherited_model.is_none() => default.ok(),
        _ => None,
    };
    let active_model = match &selected {
        Choice::Model(id) => Some(id.as_str()),
        Choice::Inherit => inherited_model.as_deref(),
        _ => None,
    };
    if let Some(id) = active_model {
        crate::ui::panels::advanced_reading(app, ui, id);
    }
    let pronunciation = match effective {
        Some(Language::English) => Some(("relaxedPronunciation", crate::i18n::t("使用松弛辅音"), true)),
        Some(Language::Spanish) => Some(("europeanPronunciation", crate::i18n::t("使用欧式发音"), false)),
        _ => None,
    };
    if pronunciation_supported && let Some((key,label,default)) = pronunciation {
        ui.add_space(6.0);
        match app.editor.pronunciation_option(key,default) {
            Ok((reference, mut enabled)) => {
                if ui.checkbox(&mut enabled, label).changed() {
                    app.commit_lyric();
                    if let Err(error) = app.editor.set_pronunciation_option(reference,key,enabled) {
                        app.error = Some(error);
                    }
                }
            }
            Err(error) => error_label(ui, error),
        }
    }
    ui.add_space(12.0);
    ui.label(RichText::new(crate::i18n::t("辅音")).color(TEXT()));
    ui.spacing_mut().item_spacing.y=0.0;
    for spec in crate::synthesis::parameters::CONSONANT_CONTROLS {
        super::parameters::control(app,ui,spec);
    }
}
