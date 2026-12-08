use crate::{
    app::App,
    i18n::{message, t},
};
use eframe::egui::{Button, Color32, Ui};
use std::path::{Path, PathBuf};

fn choose(folder: bool, current: Option<&Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new();
    if let Some(dir) = current.and_then(|p| if folder { Some(p) } else { p.parent() }) {
        dialog = dialog.set_directory(dir);
    }
    if folder {
        dialog.pick_folder()
    } else {
        dialog.add_filter("RNNI", &["rnni"]).pick_file()
    }
}

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    super::widgets::section(ui, t("Pronunciation models"));
    let mut change = None;
    match &app.synthesis.library.dictionary_sources {
        Ok(paths) => {
            for path in paths {
                ui.push_id(path, |ui| {
                    ui.horizontal(|ui| {
                        if ui.small_button(t("VOICE_SOURCE_CHANGE")).clicked() {
                            let folder = !path
                                .extension()
                                .is_some_and(|e| e.eq_ignore_ascii_case("rnni"));
                            if let Some(new) = choose(folder, Some(path)) {
                                change = Some((Some(path.clone()), Some(new)));
                            }
                        }
                        if ui.small_button("×").on_hover_text(t("移除")).clicked() {
                            change = Some((Some(path.clone()), None));
                        }
                        crate::ui::voice_library::path_label(ui, Some(path));
                    })
                });
            }
        }
        Err(e) => {
            ui.colored_label(Color32::LIGHT_RED, message(e));
        }
    }
    ui.horizontal_wrapped(|ui| {
        for (folder, label) in [(false, "Add File…"), (true, "Add Folder...")] {
            if ui.button(t(label)).clicked()
                && let Some(path) = choose(folder, None)
            {
                change = Some((None, Some(path)));
            }
        }
        if ui
            .add_enabled(
                !app.synthesis.library.scanning_dictionaries(),
                Button::new(t("VOICE_RESCAN")),
            )
            .clicked()
        {
            app.synthesis.rescan_dictionaries();
        }
    });
    if let Some((remove, add)) = change
        && let Err(error) = app
            .synthesis
            .set_dictionary_source(remove.as_deref(), add.as_deref())
    {
        app.error = Some(error);
    }
    if app.synthesis.library.scanning_dictionaries() {
        ui.spinner();
    }
    for error in app.synthesis.library.dictionary_errors() {
        ui.colored_label(Color32::LIGHT_RED, message(error));
    }
    for model in app.synthesis.library.dictionary_models() {
        ui.push_id(&model.id, |ui| {
            ui.collapsing(model.label(), |ui| {
                crate::ui::voice_library::path_label(ui, Some(&model.path));
                let languages: Vec<_> = model.required_languages().map(|l|t(l.label())).collect();
                ui.weak(format!("{} · {}",t("Required voice languages"),languages.join(" · ")));
            });
        });
    }
}
