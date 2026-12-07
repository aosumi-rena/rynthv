use super::App;
use crate::model::EntityId;
use std::{
    path::PathBuf,
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub(super) struct Recovery {
    path: Option<PathBuf>,
    instance: Option<EntityId>,
    revision: Option<u64>,
    next: Instant,
    worker: Option<JoinHandle<Result<(), String>>>,
}

impl Default for Recovery {
    fn default() -> Self {
        Self {
            path: None,
            instance: None,
            revision: None,
            next: Instant::now() + Duration::from_secs(60),
            worker: None,
        }
    }
}

fn directory() -> Result<PathBuf, String> {
    rynthv::platform::config_directory().map(|p| p.join("recovery"))
}

impl Recovery {
    fn clear(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
        self.revision = None;
    }
}

impl Drop for Recovery {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.clear();
    }
}

impl App {
    pub(super) fn poll_recovery(&mut self, ctx: &eframe::egui::Context) {
        let state = &mut self.recovery;
        if let Some(worker) = &state.worker {
            if !worker.is_finished() {
                return;
            }
            if let Some(Err(error)) = state.worker.take().and_then(|w| w.join().ok()) {
                state.revision = None;
                self.status = crate::i18n::message(&error);
            }
        }
        if state.instance != Some(self.editor.instance) {
            state.clear();
            state.instance = Some(self.editor.instance);
        }
        if self.editor.is_editing() { return; }
        if !self.editor.dirty() {
            state.clear();
            return;
        }
        if state.revision == Some(self.editor.revision) { return; }
        let now = Instant::now();
        if now < state.next {
            ctx.request_repaint_after(state.next - now);
            return;
        }
        state.next = now + Duration::from_secs(60);
        let path = match &state.path {
            Some(path) => path.clone(),
            None => match directory().and_then(|dir| {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                Ok(dir.join(format!("{}.rvp", uuid::Uuid::new_v4())))
            }) {
                Ok(path) => {
                    state.path = Some(path.clone());
                    path
                }
                Err(error) => {
                    self.status = error;
                    return;
                }
            },
        };
        state.revision = Some(self.editor.revision);
        let project = self.project_for_save();
        let wake = ctx.clone();
        self.recovery.worker = Some(std::thread::spawn(move || {
            let result = rynthv::storage::save(&path, &project);
            wake.request_repaint();
            result
        }));
    }

    pub fn show_recovery_folder(&mut self) {
        let result = directory().and_then(|dir| {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let executable = if cfg!(windows) {
                "explorer.exe"
            } else if cfg!(target_os = "macos") {
                "open"
            } else {
                "xdg-open"
            };
            std::process::Command::new(executable)
                .arg(dir)
                .spawn()
                .map(|_| ())
                .map_err(|e| e.to_string())
        });
        if let Err(error) = result {
            self.error = Some(error);
        }
    }
}
