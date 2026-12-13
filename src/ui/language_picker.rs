use crate::{app::App, model::Language, synthesis::voice::VoiceFamily};
use eframe::egui::{ComboBox, Ui};

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Choice {
    #[default]
    Inherit,
    Native(String),
    Model(String),
}

impl Choice {
    pub(super) fn read(native: Option<&str>, model: Option<&str>) -> Self {
        if let Some(id) = model.filter(|id| !id.is_empty()) {
            Self::Model(id.to_owned())
        } else if let Some(id) = native.filter(|id| !id.is_empty()) {
            Self::Native(id.to_owned())
        } else {
            Self::Inherit
        }
    }

    pub(super) fn label(&self, app: &App, inherited: &str) -> String {
        match self {
            Self::Inherit => inherited.to_owned(),
            Self::Native(id) => Language::parse(id)
                .map_or_else(|| id.clone(), |lang| crate::i18n::t(lang.label()).to_owned()),
            Self::Model(id) => {
                let name = app.synthesis.library.dictionary_model(id)
                    .map_or(id.as_str(), |row| row.label());
                format!("{name} (RNNI)")
            }
        }
    }
}

pub(super) fn show(ui: &mut Ui, app: &App, key: &str, choice: &mut Choice, mixed: bool,
    inherited: &str, default_enabled: bool, family: Option<VoiceFamily>, languages: &[Language]) -> bool {
    let label = if mixed { crate::i18n::t("多个值").to_owned() } else { choice.label(app, inherited) };
    let mut clicked = false;
    ComboBox::from_id_salt(key).width(ui.available_width()).selected_text(label).show_ui(ui, |ui| {
        ui.add_enabled_ui(default_enabled, |ui| {
            clicked |= ui.selectable_value(choice, Choice::Inherit, inherited).clicked();
        });
        for lang in languages {
            clicked |= ui.selectable_value(choice, Choice::Native(lang.id().to_owned()), crate::i18n::t(lang.label())).clicked();
        }
        if let Some(family) = family {
            for model in app.synthesis.library.dictionary_models().filter(|row| row.supports(family, languages)) {
                let selected = matches!(choice, Choice::Model(id) if app.synthesis.library.dictionary_model(id)
                    .is_some_and(|current| current.id == model.id));
                if ui.selectable_label(selected, format!("{} (RNNI)", model.label())).clicked() {
                    if !selected { *choice = Choice::Model(model.id.clone()); }
                    clicked = true;
                }
            }
        }
    });
    if let Choice::Model(id) = choice && let Some(family) = family {
        if family.is_standard() {
            ui.weak(crate::i18n::t("RNNI pronunciation is unavailable for this voice."));
        } else if let Some(model) = app.synthesis.library.dictionary_model(id) {
            if !model.supports(family,languages) {
                let missing:Vec<_> = model.required_languages().filter(|lang|!languages.contains(lang))
                    .map(|lang|crate::i18n::t(lang.label())).collect();
                ui.weak(format!("{} · {}",crate::i18n::t("Missing voice languages"),missing.join(" · ")));
            }
        } else if !app.synthesis.library.scanning_dictionaries() {
            ui.weak(crate::i18n::t("Pronunciation model unavailable. Check its path in Resources."));
        }
    }
    clicked
}
