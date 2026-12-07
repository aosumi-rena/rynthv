use super::{App, MidiImportMode};
use crate::{model::Project, ui::sv1_migration::{self, ConversionAction}};
use rynthv::storage::{self, sv1_migration::{Sv1MigrationOptions, apply_sv1_migration}};
use std::path::PathBuf;

pub(super) struct Pending {
    project: Project,
    path: PathBuf,
    mode: MidiImportMode,
    version: i32,
    options: Sv1MigrationOptions,
}

impl App {
    pub(crate) fn project_conversion_open(&self) -> bool {
        self.legacy_project.is_some()
    }


    pub(super) fn open_native_project(&mut self, path: PathBuf, mode: MidiImportMode) {
        match storage::load_versioned(&path) {
            Ok((project, Some(version))) => {
                self.legacy_project = Some(Pending { project, path, mode, version, options: Default::default() });
            }
            Ok((project, None)) => self.accept_native_project(project, path, mode, false),
            Err(error) => self.error = Some(error),
        }
    }

    pub(super) fn legacy_project_dialog(&mut self, ctx: &eframe::egui::Context) {
        let Some(pending) = self.legacy_project.as_mut() else { return };
        let Some(action) = sv1_migration::dialog(ctx, &mut pending.options) else { return };
        let Some(mut pending) = self.legacy_project.take() else { return };
        if action == ConversionAction::Cancel { return }
        let converted = action == ConversionAction::ApplyChanges;
        if converted {
            apply_sv1_migration(&mut pending.project, pending.version, pending.options);
        }
        self.accept_native_project(pending.project, pending.path, pending.mode, converted);
    }

    fn accept_native_project(&mut self, project: Project, path: PathBuf, mode: MidiImportMode, converted: bool) {
        match mode {
            MidiImportMode::Tracks => self.editor.import_project_tracks(project),
            MidiImportMode::NewProject => {
                self.install_open_project(path, project);
                if converted {
                    self.editor.mark_imported();
                    self.path = None;
                }
            }
        }
    }
}
