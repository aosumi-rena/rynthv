mod instrumental;
mod clipboard;
mod recovery;
mod extract_notes;
mod export;
mod recording;
mod legacy_project;
mod midi;
mod project_import;
mod project_drop;
mod project_save;
mod transport_preferences;
mod voice;
pub use midi::{MidiImport, MidiImportMode, MidiImportPhase};

fn blank_project(instrument: bool)->Project {
    let mut project=Project::default();
    let track = &mut project.tracks[0];
    track.name = format!("{} 1", crate::i18n::t(if instrument { "乐器音轨" } else { "未命名音轨" }));
    if instrument {
        track.instrument = Some(Default::default());
        track.disp_color = TrackColor::from_rgb(72, 156, 229);
    }
    project.render_config.insert("filename".into(),crate::i18n::t("未命名").into());
    project
}

use crate::{
    editor::Editor,
    model::*,
    storage, synthesis,
    ui::{self, state::ViewState},
};
use eframe::egui::*;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Clone)]
pub enum FileAction {
    New,
    Open,
    ImportMidi,
    Close,
    OpenPath(PathBuf),
}
pub struct App {
    pub editor: Editor,
    pub recording: recording::Recording,
    legacy_project: Option<legacy_project::Pending>,
    pub synthesis: synthesis::runtime::Runtime,
    pub view: ViewState,
    pub preferences: ui::settings::Preferences,
    pub preset_library: ui::voice_library::PresetLibrary,
    pub control_presets:ui::presets::State,
    pub scripts:ui::scripts::State,
    pub path: Option<PathBuf>,
    pub error: Option<String>,
    pub settings: bool,
    pub voice_manager: bool,
    pub instrument_manager: bool,
    pub instrument_mixer:bool,
    pub resource_picker_requested: bool,
    pub unison_split: Option<ui::unison_split::Dialog>,
    pub smart_quantize: Option<ui::smart_quantize::Dialog>,
    pub trace_pitch: Option<ui::trace_pitch::Dialog>,
    pub ornament: Option<ui::ornament::Dialog>,
    recovery: recovery::Recovery,
    pub extract_notes: Option<extract_notes::Extraction>,
    pub tempo_analysis:Option<ui::instrumental::tempo::Job>,
    pub instrument_rewrite:Option<ui::instruments::rewrite::Job>,
    pub rocoflex: ui::rocoflex::Integration,
    pub voice_finetuning: ui::voice_finetuning::VoiceFinetuningState,
    pub about: bool,
    pub piano_tool: ui::piano::Tool,
    pub piano_anchor: ui::piano::AnchorSelection,
    pub parameter_lane: ui::lanes::ParameterSelection,
    pub phoneme_focus: Option<(EntityId, Option<EntityId>)>,
    pub show_pitch: bool,
    pub show_waveform: bool,
    pub show_retakes: bool,
    pub show_time_tracks: bool,
    pub piano_collapsed: bool,
    pub piano_audition: ui::piano::KeyboardAudition,
    pub view_pan: ui::view_pan::ViewPan,
    pub gesture: Option<ui::piano::Gesture>,
    pub group_gesture: Option<ui::group_edit::GroupGesture>,
    pub audio_drag: Option<ui::instrumental::AudioDrag>,
    pub audio_import: Option<instrumental::AudioImport>,
    pub midi_import: Option<MidiImport>,
    project_import: Option<project_import::Import>,
    dropped_project: Option<PathBuf>,
    pub rename: Option<ui::rename::Rename>,
    pub time_edit: Option<ui::time_edit::TimeEdit>,
    pub bpm_edit: Option<ui::tempo_input::BpmEdit>,
    pub lyric: Option<ui::piano::LyricEdit>,
    pub fill_lyrics: Option<ui::fill_lyrics::FillLyrics>,
    pub pending: Option<FileAction>,
    pub allow_close: bool,
    pub status: String,
    context: Context,
    bridge: crate::agent_bridge::Bridge,
    settings_path: Option<PathBuf>,
    last_layout: String,
    last_preferences: String,
    last_persist: Instant,
    window_title: String,
}
impl App {
    fn poll_agent_bridge(&mut self, ctx: &Context) {
        if let Err(e) = self.bridge.configure(self.preferences.agent_bridge, ctx) {
            self.error = Some(e);
        }
        if let Some(call) = self.bridge.next() {
            let busy = self.legacy_project.is_some() || self.recording.active() || self.recording.has_dialog() || self.editor.is_editing() || self.gesture.is_some() || self.group_gesture.is_some()
                || self.pending.is_some() || self.lyric.is_some() || self.fill_lyrics.is_some()
                || self.rename.is_some() || self.project_import.is_some() || self.midi_import.is_some()
                || self.audio_drag.is_some() || self.audio_import.is_some() || self.dropped_project.is_some()
                || self.bpm_edit.is_some() || self.time_edit.is_some() || self.settings || self.about
                || self.voice_manager || self.instrument_manager || self.instrument_mixer || self.unison_split.is_some() || self.smart_quantize.is_some() || self.ornament.is_some() || self.extract_notes.is_some() || self.trace_pitch.is_some()
                || self.control_presets.is_naming() || self.preset_library.is_naming()
                || self.synthesis.context_import.dialog.is_some() || self.rocoflex.owns_keyboard(ctx)
                || self.error.is_some() || self.scripts.has_dialog() || Popup::is_any_open(ctx);
            call.answer(&mut self.editor, &self.synthesis, busy);
        }
    }
    pub fn new(cc: &eframe::CreationContext<'_>, path: Option<PathBuf>) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        ui::theme::install(&cc.egui_ctx);
        let mut error = ui::theme::fonts(&cc.egui_ctx).err();
        let settings_path = match rynthv::platform::config_directory() {
            Ok(directory) => Some(directory.join("workspace.json")),
            Err(message) => {
                error = Some(message);
                None
            }
        };
        let mut view = ViewState::default();
        if let Some(path) = settings_path.as_ref().filter(|path| path.exists()) {
            match std::fs::read(path)
                .map_err(|e| e.to_string())
                .and_then(|b| serde_json::from_slice::<ViewState>(&b).map_err(|e| e.to_string()))
            {
                Ok(mut v) if v.valid() => {
                    for l in &mut v.lanes {
                        l.id = new_id();
                    }
                    v.instrument_lanes.curve.id = new_id();
                    view = v;
                }
                Ok(_) => error = Some(crate::i18n::t("保存的工作区尺寸或结构无效，已重置布局").into()),
                Err(e) => error = Some(crate::lformat!("无法读取工作区：{e}")),
            }
        }
        let preferences = match settings_path
            .as_ref()
            .map(|path| ui::settings::Preferences::load(&path.with_file_name("preferences.json")))
            .transpose()
        {
            Ok(preferences) => preferences.unwrap_or_default(),
            Err(message) => {
                error = Some(message);
                ui::settings::Preferences::default()
            }
        };
        preferences.apply(&cc.egui_ctx);
        cc.egui_ctx.options_mut(|options| {
            options.zoom_with_keyboard = false;
            #[cfg(not(target_os = "macos"))]
            options.quit_shortcuts.clear();
        });
        let last_preferences =
            serde_json::to_string_pretty(&preferences).expect("valid interface preferences");
        let mut app = Self {
            recording: Default::default(),
            legacy_project: None,
            editor: Editor::new(blank_project(preferences.default_instrument_track)),
            synthesis: synthesis::runtime::Runtime::new(cc.egui_ctx.clone()),
            view,
            preferences,
            preset_library: Default::default(),
            control_presets:Default::default(),
            scripts:Default::default(),
            path: None,
            error,
            settings: false,
            voice_manager: false,
            instrument_manager: false,
            instrument_mixer:false,
            resource_picker_requested:false,
            unison_split: None,
            smart_quantize: None,
            trace_pitch: None,
            ornament:None,
            recovery:Default::default(),
            extract_notes:None,
            tempo_analysis:None,
            instrument_rewrite:None,
            rocoflex: ui::rocoflex::Integration::new(cc.wgpu_render_state.clone()),
            voice_finetuning: Default::default(),
            about: false,
            piano_tool: ui::piano::Tool::NoteSelect,
            piano_anchor: ui::piano::AnchorSelection::default(),
            parameter_lane: Default::default(),
            phoneme_focus: None,
            show_pitch: true,
            show_waveform: true,
            show_retakes: true,
            show_time_tracks: true,
            piano_collapsed: false,
            piano_audition: ui::piano::KeyboardAudition::default(),
            view_pan: ui::view_pan::ViewPan::default(),
            gesture: None,
            group_gesture: None,
            audio_drag: None,
            audio_import: None,
            midi_import: None,
            project_import: None,
            dropped_project:None,
            rename: None,
            time_edit: None,
            bpm_edit: None,
            lyric: None,
            fill_lyrics: None,
            pending: None,
            allow_close: false,
            status: String::new(),
            context: cc.egui_ctx.clone(),
            bridge: Default::default(),
            settings_path,
            last_layout: String::new(),
            last_preferences,
            last_persist: Instant::now(),
            window_title: String::new(),
        };
        app.restore_transport_choices();
        if let Err(error) = app.synthesis.set_midi_input(&app.preferences.midi_input) {
            app.status = error;
        }
        app.synthesis.set_metronome(app.preferences.metronome);
        if let Some(path) = path {
            app.open_path(path);
        }
        app
    }
    pub fn open_path(&mut self, path: PathBuf) {
        self.stop_midi_recording(false);
        self.project_import=None;
        if storage::ProjectFormat::from_path(&path).is_none() {
            let ctx = self.context.clone();
            if rynthv::project_import::is_midi(&path) {
                self.begin_midi_path(path, MidiImportMode::NewProject, &ctx);
            } else if rynthv::project_import::supports(&path) {
                self.begin_project_import(path, MidiImportMode::NewProject, &ctx);
            } else {
                self.error = Some("PROJECT_UNSUPPORTED_FORMAT".into());
            }
            return;
        }
        ui::piano::cancel_audition(self);
        self.midi_import = None;
        self.open_native_project(path, MidiImportMode::NewProject);
    }

    fn install_open_project(&mut self, path: PathBuf, project: crate::model::Project) {
        self.preferences.remember_project(&path);
        self.scripts.stop();
        self.editor = Editor::new(project);
        self.restore_transport_choices();
        self.synthesis.reset_project();
        self.rocoflex.clear();
        self.path = Some(path);
        self.gesture = None;
        self.piano_anchor = ui::piano::AnchorSelection::default();
        self.parameter_lane = Default::default();
        self.phoneme_focus = None;
        self.group_gesture = None;
        self.audio_drag = None;
        self.audio_import = None;
        self.view_pan = ui::view_pan::ViewPan::default();
        self.rename = None;
        self.time_edit = None;
        self.bpm_edit = None;
        self.lyric = None;
        self.fill_lyrics = None;
        self.focus_group_start();
    }

    fn focus_group_start(&mut self) {
        self.view.sync_timeline_bounds(&self.editor);
        let reference = self.editor.active_ref();
        let first = reference.and_then(|r| {
            self.editor.notes().iter().filter_map(|n| {
                r.note_range(n)
                    .map(|(start, _)| (start, n.pitch + r.pitch_offset))
            }).min_by_key(|&(start, _)| start)
        });
        self.view.piano.start = beats(first.map_or_else(
            || reference.map_or_else(|| ticks(self.view.piano.min_start), |r| r.blick_absolute_begin),
            |(start, _)| start,
        ))
        .floor()
        .max(self.view.piano.min_start);
        self.view.arrangement.start = self.view.piano.start;
        if let Some((_, pitch)) = first {
            self.view.top_pitch = (pitch + 9).clamp(12, 127) as f32;
        }
    }
    pub fn request_file(&mut self, action: FileAction, ctx: &Context) {
        self.stop_midi_recording(false);
        ui::piano::cancel_audition(self);
        ui::tempo_input::finish(self);
        self.time_edit = None;
        self.commit_lyric();
        self.fill_lyrics = None;
        self.editor.finish();
        if self.editor.dirty() {
            self.pending = Some(action);
        } else {
            self.perform_file(action, ctx);
        }
    }
    fn perform_file(&mut self, action: FileAction, ctx: &Context) {
        self.scripts.stop();
        self.instrument_rewrite=None;
        self.project_import=None;
        self.midi_import = None;
        self.gesture = None;
        self.piano_anchor = ui::piano::AnchorSelection::default();
                self.parameter_lane = Default::default();
                self.phoneme_focus = None;
        self.group_gesture = None;
        self.audio_drag = None;
        self.audio_import = None;
        self.synthesis.instrumentals.finish_import();
        self.view_pan.cancel(ctx);
        self.rename = None;
        self.time_edit = None;
        self.lyric = None;
        self.fill_lyrics = None;
        self.bpm_edit = None;
        match action {
            FileAction::New => {
                self.editor = Editor::new(blank_project(self.preferences.default_instrument_track));
                self.restore_transport_choices();
                self.synthesis.reset_project();
                self.rocoflex.clear();
                self.path = None;
            }
            FileAction::Open => {
                let mut extensions = vec![storage::ProjectFormat::Rvp.extension()];
                extensions.extend_from_slice(rynthv::project_import::EXTENSIONS);
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter(crate::i18n::t("歌声工程"), &extensions)
                    .pick_file()
                {
                    self.open_path(path);
                }
            }
            FileAction::ImportMidi => self.begin_midi_import(MidiImportMode::NewProject, ctx),
            FileAction::OpenPath(path)=>self.open_path(path),
            FileAction::Close => {
                self.allow_close = true;
                self.persist_layout();
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
    pub fn edit_lyric(&mut self) {
        if self.editor.current_track().is_instrument(){return;}
        if let Some(note) = self
            .editor
            .notes()
            .iter()
            .find(|n| self.editor.selected.contains(&n.id))
        {
            self.lyric = Some(ui::piano::LyricEdit {
                id: note.id,
                text: note.lyrics.clone(),
                original: note.lyrics.clone(),
                focus: true,
                phonemes: false,
            });
        }
    }
    pub fn commit_lyric(&mut self) {
        if let Some(lyric) = self.lyric.take() {
            if lyric.text==lyric.original {return;}
            if lyric.phonemes {self.editor.set_phonemes(lyric.id,lyric.text);}
            else {self.editor.set_lyric(lyric.id, lyric.text);}
        }
    }
    fn persist_layout(&mut self) {
        self.last_persist = Instant::now();
        let Some(settings_path) = self.settings_path.as_ref() else {
            return;
        };
        if let Ok(json) = serde_json::to_string_pretty(&self.preferences)
            && json != self.last_preferences
        {
            let path = settings_path.with_file_name("preferences.json");
            let result = std::fs::create_dir_all(path.parent().unwrap())
                .map_err(|e| e.to_string())
                .and_then(|_| storage::atomic_write(&path, json.as_bytes()));
            match result {
                Ok(()) => self.last_preferences = json,
                Err(error) => self.error = Some(error),
            }
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.view)
            && json != self.last_layout
        {
            let result = std::fs::create_dir_all(settings_path.parent().unwrap())
                .map_err(|e| e.to_string())
                .and_then(|_| storage::atomic_write(settings_path, json.as_bytes()));
            match result {
                Ok(()) => self.last_layout = json,
                Err(e) => self.error = Some(e),
            }
        }
    }
    fn dialogs(&mut self, ctx: &Context) {
        self.poll_recovery(ctx);
        self.poll_extraction();
        ui::extract_notes::dialog(self,ctx);
        self.dropped_project_dialog(ctx);
        if let Some(action) = self.pending.clone() {
            let title=match &action {FileAction::New=>crate::i18n::t("新建..."),FileAction::Open|FileAction::OpenPath(_)=>crate::i18n::t("打开..."),FileAction::ImportMidi=>crate::i18n::t("导入..."),FileAction::Close=>crate::i18n::t("退出...")};
            match ui::prompt::unsaved(ctx,title) {
                Some(ui::prompt::Choice::Save) if self.save_project(false)=>{
                    self.pending=None;self.perform_file(action,ctx);
                }
                Some(ui::prompt::Choice::Discard)=>{self.pending=None;self.perform_file(action,ctx);}
                Some(ui::prompt::Choice::Cancel)=>{self.pending=None;}
                _=>{}
            }
        }
        if let Some(error) = self.error.clone() {
            if ui::prompt::error(ctx,&error){self.error=None;}
        }
        if self.about {
            Modal::new(Id::new("about")).show(ctx, |ui| {
                ui.heading(format!("RynthV {}", env!("CARGO_PKG_VERSION")));
                ui.label(crate::i18n::t("Rust + egui 歌声合成引擎"));
                ui.label(crate::i18n::t("多音轨编辑、歌词与音高调整、MIDI 导入和 WAV 导出。"));
                ui.label(crate::i18n::t("支持 Windows 和 Linux。"));
                if ui.button(crate::i18n::t("关闭")).clicked() {
                    self.about = false;
                }
            });
        }
        if self.settings {
            ui::settings::show(self, ctx);
        }
        ui::voice_library::dialogs(self, ctx);
        ui::instruments::dialog(self,ctx);
        ui::instruments::mixer_dialog(self,ctx);
        ui::presets::dialog(self,ctx);
        ui::recording::dialog(self, ctx);
        self.legacy_project_dialog(ctx);
    }
}
impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.view.sync_timeline_bounds(&self.editor);
        ui::theme::set_accent(ui, if self.editor.current_track().is_instrument() {
            self.preferences.instrument_accent
        } else {
            self.preferences.voice_accent
        });
        let ctx = ui.ctx().clone();
        self.poll_agent_bridge(&ctx);
        ui::instruments::rewrite::poll(self,&ctx);
        if let Some(provider) = self.rocoflex.poll(&self.preferences.rocoflex, &ctx) {
            self.synthesis.set_rocoflex_provider(provider);
        }
        ui::piano::begin_keyboard_frame(self, &ctx);
        self.synthesis.poll();
        self.poll_audio_import();
        self.poll_midi_import();
        self.poll_project_import(&ctx);
        let dropped=ctx.input(|i|i.raw.dropped_files.iter().map(|f|f.path().to_path_buf()).collect::<Vec<_>>());
        if !self.rocoflex.owns_drop(&ctx) && let Some(path)=dropped.first() {
            if dropped.len()!=1 {
                self.error=Some(crate::i18n::t("Please drop one file at a time.").into());
            } else if self.legacy_project.is_some() || self.project_import.is_some() || self.dropped_project.is_some() || self.midi_import.is_some() || self.audio_import.is_some() || self.pending.is_some() {
                self.error=Some(crate::i18n::t("已有工程正在导入。").into());
            } else if storage::ProjectFormat::from_path(path) == Some(storage::ProjectFormat::Rvp) {
                self.request_file(FileAction::OpenPath(path.clone()), &ctx);
            } else if rynthv::project_import::supports(path) {
                self.dropped_project = Some(path.clone());
            } else if instrumental::supports(path) {
                self.import_audio_path(None, path.clone(), &ctx);
            } else {
                self.error = Some("PROJECT_UNSUPPORTED_FORMAT".into());
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.request_file(FileAction::Close, &ctx);
        }
        let (play_until, clock) = match self.recording.active() {
            true => (i64::MAX, self.synthesis.recording_clock()),
            false => (self.editor.project.end().max(32 * QUARTER), self.synthesis.playback_clock(self.editor.transport.playing)),
        };
        let looped = self.editor.transport.update(&self.editor.project.time, play_until, clock);
        self.poll_midi_recording();
        let transport_position = self.editor.transport.position;
        ui::scripts::poll(self,&ctx);
        if self.editor.transport.playing {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        ui::transport::shortcuts(self, &ctx);
        if self.pending.is_none()
            && self.legacy_project.is_none()
            && !self.recording.has_dialog()
            && self.dropped_project.is_none()
            && !self.rocoflex.owns_keyboard(&ctx)
            && self.error.is_none()
            && !self.settings
            && !self.voice_manager
            && !self.instrument_manager
            && !self.instrument_mixer
            && self.unison_split.is_none()
            && self.smart_quantize.is_none() && self.ornament.is_none() && self.extract_notes.is_none() && self.trace_pitch.is_none()
            && self.synthesis.context_import.dialog.is_none()
            && !self.about
            && self.rename.is_none()
            && self.time_edit.is_none()
            && self.bpm_edit.is_none()
            && self.fill_lyrics.is_none()
            && !self.preset_library.is_naming()
            && !self.control_presets.is_naming()
            && !self.scripts.has_dialog()
            && self.midi_import.is_none()
            && !Popup::is_any_open(&ctx)
        {
            ui::chrome::shortcuts(self, &ctx);
        }
        let title = format!(
            "RynthV — {}{}",
            self.path
                .as_ref()
                .and_then(|p| p.file_stem())
                .and_then(|p| p.to_str())
                .unwrap_or(crate::i18n::t("未命名")),
            if self.editor.dirty() { " *" } else { "" }
        );
        if self.window_title != title {
            self.window_title.clone_from(&title);
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
        }
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0, ui::theme::BACKGROUND());
        let menu = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 27.0));
        ui::chrome::menus(self, &mut ui::child(ui, menu, "menu"));
        let transport = Rect::from_min_max(
            pos2(rect.left(), menu.bottom()),
            pos2(rect.right(), menu.bottom() + 44.0),
        );
        ui::transport::show(self, &mut ui::child(ui, transport, "transport"));
        let status_height = if self.preferences.show_status_bar {
            23.0
        } else {
            0.0
        };
        let status = Rect::from_min_max(pos2(rect.left(), rect.bottom() - status_height), rect.max);
        let work = Rect::from_min_max(
            pos2(rect.left() + 5.0, transport.bottom()),
            pos2(rect.right() - 5.0, status.top() - 4.0),
        );
        let seeked=transport_position!=self.editor.transport.position;
        ui::workspace::show(self, &mut ui::child(ui, work, "workspace"),seeked);
        ui::instrumental::update_drag(self, &ctx);
        if self.group_gesture.is_some()
            && ctx.input(|i| i.pointer.button_released(PointerButton::Primary))
        {
            ui::group_edit::finish(self);
        }
        if self.preferences.show_status_bar {
            let mut status_ui = ui::child(ui, status.shrink2(vec2(8.0, 1.0)), "status");
            status_ui.horizontal(|ui| {
                let hint = if self.status.is_empty() && self.piano_tool == ui::piano::Tool::PitchAnchor {
                    crate::i18n::t("双击创建控制点 · 拖动框选 / 移动 · 四边手柄缩放 · Delete 删除 · Esc 取消 · Ctrl+Z 撤销")
                } else if self.status.is_empty() && self.piano_tool == ui::piano::Tool::PitchDraw {
                    crate::i18n::t("左键拖动绘制音高 · 右键拖动擦除 · Esc 取消本次绘制 · Ctrl+Z 撤销 · 中键拖动视野")
                } else if self.status.is_empty() {
                    crate::i18n::t("双击创建音符 · 拖动框选 · 中键拖动视野 · Shift+滚轮水平移动 · Ctrl+滚轮缩放")
                } else {
                    &self.status
                };
                ui.label(RichText::new(crate::i18n::message(hint)).size(11.0).color(ui::theme::MUTED()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(crate::i18n::message(ui::synthesis::status(self)))
                            .size(11.0)
                            .color(ui::theme::MUTED()),
                    );
                });
            });
        }
        self.dialogs(&ctx);
        ui::rename::show(self, &ctx);
        if self.pending.is_none() && self.error.is_none() {
            ui::scripts::dialog(self,&ctx);
            ui::time_edit::show(self, &ctx);
            ui::fill_lyrics::show(self, &ctx);
            ui::unison_split::show(self, &ctx);
            ui::smart_quantize::show(self, &ctx);
            ui::trace_pitch::show(self, &ctx);
            ui::ornament::show(self,&ctx);
            ui::instrumental::tempo::poll(self,&ctx);
            ui::midi_import::show(self, &ctx);
        }
        self.view_pan.end_frame(&ctx);
        ui::piano::end_keyboard_frame(self, &ctx);
        ui::piano::end_pitch_frame(self, &ctx);
        ui::piano::end_anchor_frame(self, &ctx);
        ui::lanes::end_frame(self,&ctx);
        ui::phonemes::end_frame(self,&ctx);
        ui::panels::end_performance_frame(self, &ctx);
        ui::rocoflex::show(self, &ctx);
        if !self.editor.is_editing() {
            self.synthesis.set_auto_pronunciation_adjustments(self.preferences.auto_pronunciation_adjustments);
            self.synthesis
                .sync_project(&self.editor.project, self.editor.revision);
        }
        if self.editor.transport.playing {
            self.editor.transport.constrain_to_loop();
        }
        self.synthesis.set_loop_range(
            self.editor
                .transport
                .loop_seconds(&self.editor.project.time),
        );
        self.synthesis.sync_transport(
            self.editor.transport.playing,
            self.editor
                .project
                .time
                .seconds_at(self.editor.transport.position)
                .max(0.0),
            looped || self.editor.transport.position != transport_position,
        );
        if self.last_persist.elapsed() > Duration::from_secs(3) {
            self.persist_layout();
        }
    }
    fn on_exit(&mut self) {
        ui::piano::cancel_audition(self);
        self.persist_layout();
    }
}
