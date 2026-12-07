use super::App;
use std::path::{Path, PathBuf};

fn destination(
    project: Option<&Path>,
    label: &str,
    stem: &str,
    formats: &[&str],
) -> Option<PathBuf> {
    let safe: String = stem
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            other if other.is_control() => '_',
            other => other,
        })
        .collect();
    let mut picker = rfd::FileDialog::new()
        .set_title(label)
        .add_filter(formats[0].to_uppercase(), formats)
        .set_file_name(format!("{safe}.{}", formats[0]));
    if let Some(parent) = project.and_then(Path::parent) {
        picker = picker.set_directory(parent);
    }
    let mut file = picker.save_file()?;
    if file.extension().is_none() {
        file.set_extension(formats[0]);
    }
    Some(file)
}

impl App {
    pub fn export_midi(&mut self) {
        self.stop_midi_recording(false);
        let project = self.path.as_deref();
        let stem = project
            .and_then(Path::file_stem)
            .and_then(|s| s.to_str())
            .unwrap_or(crate::i18n::t("未命名"));
        if let Some(path) = destination(
            project,
            crate::i18n::t("Export as MIDI…"),
            stem,
            &["mid", "midi"],
        ) {
            match crate::midi::export::export_project(&path, &self.editor.project) {
                Ok(()) => self.status = crate::lformat!("Exported MIDI: {}", path.display()),
                Err(error) => self.error = Some(error),
            }
        }
    }

    pub fn can_export_current_group_ust(&self) -> bool {
        self.editor.exportable_group_ref().is_some()
    }

    pub fn export_current_group_ust(&mut self) {
        self.stop_midi_recording(false);
        let Some(reference) = self.editor.exportable_group_ref() else {
            return;
        };
        let track = self.editor.current_track();
        let group = self.editor.project.group(&reference.group_id).unwrap();
        let Some(path) = destination(
            self.path.as_deref(),
            crate::i18n::t("Export current group as UST..."),
            &group.name,
            &["ust"],
        ) else {
            return;
        };
        match rynthv::storage::ust_export::export_group_ust(
            &path,
            &self.editor.project,
            track,
            reference,
        ) {
            Ok(()) => self.status = crate::lformat!("Exported UST: {}", path.display()),
            Err(error) => self.error = Some(error),
        }
    }
}
