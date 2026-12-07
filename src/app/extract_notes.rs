use super::App;
use crate::model::{AudioClip, EntityId};
use eframe::egui::Context;
use rynthv::{
    audio_analysis::{self, ExtractNotesOptions, ExtractedScore},
    synthesis::audio::RenderedAudio,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

pub struct Extraction {
    pub source: EntityId,
    pub clip: AudioClip,
    pub destination: Option<EntityId>,
    pub options: ExtractNotesOptions,
    pub external: bool,
    pub lyrics: String,
    pub snap: bool,
    pub error: Option<String>,
    instance: EntityId,
    score_time: Option<crate::model::TimeAxis>,
    pub result: Option<mpsc::Receiver<Result<ExtractedScore, String>>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Extraction {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl App {
    pub fn open_extraction(&mut self, source: EntityId, clip: &AudioClip) {
        self.extract_notes = Some(Extraction {
            source,
            clip: clip.clone(),
            destination: None,
            options: Default::default(),
            external: self.preferences.alignment.enabled
                && self.synthesis.library.settings.experiments.enabled,
            lyrics: String::new(),
            snap: true,
            error: None,
            instance: self.editor.instance,
            score_time: None,
            result: None,
            cancel: Arc::new(AtomicBool::new(false)),
        });
    }

    pub fn start_extraction(&mut self, ctx: &Context) {
        let Some(state) = self.extract_notes.as_mut() else {
            return;
        };
        if state.result.is_some() {
            return;
        }
        let Some(asset) = self.synthesis.instrumentals.asset(&state.clip.path) else {
            state.error = Some("The audio clip is unavailable.".into());
            return;
        };
        let model = self.preferences.audio_score_model.clone();
        let settings = self.preferences.alignment.clone();
        if state.external
            && !(settings.enabled && self.synthesis.library.settings.experiments.enabled)
        {
            state.error = Some("Enable TIFA + GAME in experimental settings.".into());
            return;
        }
        if !state.external && model.is_none() {
            state.error = Some("Choose audio2score.dnni.".into());
            return;
        }
        let clip = state.clip.clone();
        let source = asset.audio.clone();
        let options = state.options.clone();
        let external = state.external;
        let lyrics = state.lyrics.clone();
        let snap = state.snap;
        let time = self.editor.project.time.clone();
        let cancel = Arc::clone(&state.cancel);
        let wake = ctx.clone();
        let (tx, rx) = mpsc::channel();
        state.error = None;
        state.result = Some(rx);
        state.score_time = Some(time.clone());
        std::thread::spawn(move || {
            let result = (|| {
                let (begin, end) = clip.window();

                let rate = f64::from(source.sample_rate());
                let frame = |s: f64| {
                    (((s - clip.onset_seconds) * rate).round().max(0.) as usize)
                        .min(source.frames())
                };
                let a = frame(begin);
                let b = frame(end);
                if b <= a {
                    return Err("The audio selection is empty.".into());
                }
                let channels = source.layout().channels();
                let pcm = RenderedAudio::new(
                    source.sample_rate(),
                    begin.max(0.),
                    source.layout(),
                    source.samples()[a * channels..b * channels].to_vec(),
                )
                .map_err(|e| e.to_string())?;
                let mut score = if external {
                    audio_analysis::alignment::extract(
                        &settings,
                        &pcm,
                        begin,
                        options.language,
                        &lyrics,
                        &time,
                        snap,
                        &cancel,
                    )
                } else {
                    audio_analysis::extract_notes_from_audio(
                        &pcm,
                        &options,
                        model.as_deref().ok_or("Choose audio2score.dnni.")?,
                        &cancel,
                    )
                }?;
                let shift = if external { 0.0 } else { begin.min(0.0) };
                for note in &mut score.notes {
                    note.onset_seconds += shift;
                }
                for (seconds, _) in &mut score.pitch_curve_cents {
                    *seconds += shift;
                }
                Ok(score)
            })();
            let _ = tx.send(result);
            wake.request_repaint();
        });
    }

    pub fn poll_extraction(&mut self) {
        let Some(state) = self.extract_notes.as_mut() else {
            return;
        };
        if self.editor.instance != state.instance
            || !self
                .editor
                .project
                .tracks
                .iter()
                .any(|t| t.id == state.source && t.audio_clip() == Some(&state.clip))
        {
            self.extract_notes = None;
            return;
        }
        let Some(rx) = state.result.as_ref() else {
            return;
        };
        if self.editor.is_editing() {
            return;
        }
        let result = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Note extraction stopped unexpectedly.".into())
            }
            Ok(score) => score,
        };
        state.result = None;
        if state.score_time.take().is_some_and(|time| time != self.editor.project.time) {
            state.error = Some("The tempo or meter changed. Run the extraction again.".into());
            return;
        }
        match result.and_then(|score| {
            self.editor
                .insert_extracted_notes(state.destination, state.clip.name(), score)
        }) {
            Ok(()) => {
                self.extract_notes = None;
                self.focus_group_start();
            }
            Err(error) => state.error = Some(error),
        }
    }
}
