use super::{ExtractLanguage, ExtractedNote, ExtractedScore};
use crate::model::{TimeAxis, QUARTER};
use crate::synthesis::audio::{ChannelLayout, RenderedAudio, WaveFormat, save_wav_as};
use serde::{Deserialize, Serialize};
use std::{
    fs, path::{Path, PathBuf}, process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering}, thread, time::Duration,
};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tool {
    pub repository: PathBuf,
    pub model: PathBuf,
    pub python: PathBuf,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub game_executable: PathBuf,
    pub game: Tool,
    pub tifa: Tool,
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

impl Tool {
    fn validate(&self) -> Result<(), String> {
        if self.repository.as_os_str().is_empty() || !self.repository.join("infer.py").is_file() || !self.model.is_file() || !self.python.is_file() {
            return Err("Choose the repository, model and Python interpreter for each tool.".into());
        }
        Ok(())
    }

    fn run(&self, args: &[&std::ffi::OsStr], work: &Path, cancel: &AtomicBool) -> Result<(), String> {
        let mut command = Command::new(&self.python);
        command.current_dir(&self.repository).env("PYTHONUTF8", "1").args(args);
        run_tool(command, work, cancel)
    }
}

fn run_tool(mut command: Command, work: &Path, cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) { return Err("Cancelled".into()); }
    let log_path = work.join("tool.log");
    let log = fs::File::create(&log_path).map_err(|e| e.to_string())?;
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(log);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill(); let _ = child.wait(); return Err("Cancelled".into());
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if status.success() { return Ok(()); }
            use std::io::{Read, Seek, SeekFrom};
            let mut file = fs::File::open(&log_path).map_err(|e| e.to_string())?;
            let size = file.metadata().map_err(|e| e.to_string())?.len();
            file.seek(SeekFrom::Start(size.saturating_sub(2048))).map_err(|e| e.to_string())?;
            let mut tail = Vec::new(); file.read_to_end(&mut tail).map_err(|e| e.to_string())?;
            return Err(format!("{} ({status})\n{}", Path::new(command.get_program()).display(), String::from_utf8_lossy(&tail).trim()));
        }
        thread::sleep(Duration::from_millis(75));
    }
}

type Word = (f64, f64, String);

pub fn extract(settings: &Settings, audio: &RenderedAudio, origin: f64, language: ExtractLanguage, lyrics: &str,
    time: &TimeAxis, snap: bool, cancel: &AtomicBool) -> Result<ExtractedScore, String>
{
    if !settings.enabled { return Err("Enable TIFA + GAME in experimental settings.".into()); }
    let native = !settings.game_executable.as_os_str().is_empty();
    if native {
        if !settings.game_executable.is_file() || !settings.game.model.is_file() {
            return Err("Choose a GAME executable and model.".into());
        }
    } else { settings.game.validate()?; }
    let locale = if lyrics.trim().is_empty() {
        None
    } else {
        let locale = match language {
            ExtractLanguage::Japanese => "ja",
            ExtractLanguage::Mandarin => "zh",
            ExtractLanguage::English => "en",
            ExtractLanguage::Cantonese => "yue",
            ExtractLanguage::Spanish => "es",
            ExtractLanguage::Auto => return Err("Choose a language for the lyrics.".into()),
        };
        settings.tifa.validate()?;
        Some(locale)
    };
    let dir = std::env::temp_dir().join(format!("rynthv-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let work = Scratch(dir);
    let wav = work.0.join("clip.wav");
    save_wav_as(&wav, audio, WaveFormat {
        sample_rate: 44_100,
        layout: ChannelLayout::Mono,
        bit_depth: 32,
    }).map_err(|e| e.to_string())?;
    let game = &settings.game;
    let args: &[&std::ffi::OsStr] = &["extract".as_ref(), wav.as_os_str(), "-m".as_ref(), game.model.as_os_str(),
        "--output-formats".as_ref(), "csv".as_ref(), "--pitch-format".as_ref(), "number".as_ref(),
        "--output-dir".as_ref(), work.0.as_os_str()];
    let mut command = if native {
        let mut command = Command::new(&settings.game_executable);
        command.current_dir(&work.0);
        command
    } else {
        let mut command = Command::new(&game.python);
        command.current_dir(&game.repository).env("PYTHONUTF8", "1").arg("infer.py");
        command
    };
    command.args(args);
    run_tool(command, &work.0, cancel)?;
    let csv = fs::read_to_string(work.0.join("clip.csv")).map_err(|e| e.to_string())?;
    let mut words: Vec<Word> = Vec::new();
    if let Some(locale) = locale {
        fs::write(work.0.join("clip.txt"), lyrics.trim()).map_err(|e| e.to_string())?;
        let tifa = &settings.tifa;
        tifa.run(&["infer.py".as_ref(), wav.as_os_str(), "-m".as_ref(), tifa.model.as_os_str(),
            "-l".as_ref(), locale.as_ref()], &work.0, cancel)?;
        let grid = work.0.join("clip.TextGrid");
        let json = work.0.join("words.json");
        const READ_WORDS: &str = "import json,sys,textgrid\nfrom pathlib import Path\nt=textgrid.TextGrid.fromFile(sys.argv[1]).getFirst('texts')\nPath(sys.argv[2]).write_text(json.dumps([(x.minTime,x.maxTime,x.mark) for x in t if x.mark.strip() and x.mark not in ('SP','AP')],ensure_ascii=False),encoding='utf-8')";
        tifa.run(&["-c".as_ref(), READ_WORDS.as_ref(), grid.as_os_str(), json.as_os_str()], &work.0, cancel)?;
        words = serde_json::from_slice(&fs::read(json).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        if words.is_empty() { return Err("No aligned lyrics were found.".into()); }
    }
    assemble(&csv, &words, time, origin, audio.duration_seconds(), language, snap)
}

fn grid_edge(time: &TimeAxis, seconds: f64) -> f64 {
    let tick = time.position_at(seconds);
    let (bar, start) = time.bar_at(tick);
    let beat = QUARTER * 4 / i64::from(time.meter_at(bar).denominator);
    let grid = (beat / 32).max(1);
    let nearest = start + ((tick - start) as f64 / grid as f64).round() as i64 * grid;
    let snapped = time.seconds_at(nearest);
    if (snapped - seconds).abs() <= 0.012 { snapped } else { seconds }
}

#[derive(Clone, Copy)]
struct PitchedInterval {
    begin: f64,
    end: f64,
    pitch: i32,
    phrase: usize,
}

fn game_notes(csv: &str, duration: f64) -> Result<Vec<PitchedInterval>, String> {
    let mut lines = csv.trim_start_matches('\u{feff}').lines();
    let absolute_end = match lines.next().map(str::trim) {
        Some("onset,offset,pitch") => true,
        Some("offset,duration,pitch") => false,
        _ => return Err("Unknown GAME score format.".into()),
    };
    let number = |s: Option<&str>| s.and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite()).ok_or_else(|| "Invalid GAME score.".to_owned());
    let mut notes: Vec<PitchedInterval> = Vec::new();
    let mut last_start = 0.0;
    let mut phrase = 0;
    for line in lines.filter(|line| !line.trim().is_empty()) {
        let mut cells = line.trim().split(',');
        let begin = number(cells.next())?;
        let boundary = number(cells.next())?;
        let end = if absolute_end { boundary } else { begin + boundary };
        let value = cells.next().map(str::trim);
        if begin < last_start || end <= begin || cells.next().is_some() {
            return Err("Invalid GAME note.".into());
        }
        last_start = begin;
        if begin >= duration { continue; }
        if let Some(prev) = notes.last_mut() {
            if prev.end > begin || begin - prev.end < 1e-9 { prev.end = begin; }
            if prev.end <= prev.begin { return Err("Overlapping GAME note onsets.".into()); }
        }
        if value == Some("rest") { phrase += 1; continue; }
        let pitch = number(value)?;
        if !(0.0..=127.0).contains(&pitch) { return Err("Invalid GAME note.".into()); }
        let end = end.min(duration);
        if end <= begin { return Err("Invalid GAME note.".into()); }
        notes.push(PitchedInterval { begin, end, pitch: pitch.round() as i32, phrase });
    }
    if notes.is_empty() { return Err("No notes were detected.".into()); }
    Ok(notes)
}

fn align_lyrics(spans: &[PitchedInterval], notes: &mut [ExtractedNote], words: &[Word],
    language: ExtractLanguage) -> Result<(), String> {
    let mut last = 0;
    const SHORT_GAP: f64 = 0.030;
    for (a,b,label) in words {
        if !a.is_finite() || !b.is_finite() || b <= a { return Err("Invalid TIFA interval.".into()); }
        let first = spans.partition_point(|n| n.end <= *a + 1e-9).max(last);
        let after = spans.partition_point(|n| n.begin < *b - 1e-9).max(first);
        let score = |n: &PitchedInterval| {
            let overlap = n.end.min(*b) - n.begin.max(*a);
            overlap / (n.end - n.begin).min(b - a) - (n.begin - a).abs() / (b - a).max(SHORT_GAP)
        };
        let mut best = None;
        for i in first..after {
            let s = score(&spans[i]);
            if best.is_none_or(|(_, prev)| s > prev) { best = Some((i,s)); }
        }
        let idx = best.map(|(i,_)| i).or_else(|| {
            let right = spans.get(first).map(|n| (first,(n.begin-b).max(0.0)));
            let left = first.checked_sub(1).filter(|i| *i >= last).map(|i| (i,(a-spans[i].end).max(0.0)));
            right.into_iter().chain(left).filter(|(_,gap)| *gap <= SHORT_GAP)
                .min_by(|a,b| a.1.total_cmp(&b.1)).map(|(i,_)| i)
        });
        let Some(idx) = idx else { continue };
        last = idx;
        let note = &mut notes[idx];
        note.is_slur = false;
        if !note.lyric.is_empty() && matches!(language,ExtractLanguage::English|ExtractLanguage::Spanish) {
            note.lyric.push(' ');
        }
        note.lyric.push_str(label);
        for i in idx+1..after {
            let n = spans[i];
            if n.phrase != spans[idx].phrase || n.begin - spans[i-1].end > SHORT_GAP { break; }
            notes[i].is_slur = true;
        }
    }
    for n in notes {
        if n.lyric.is_empty() { n.lyric.push_str(if n.is_slur { "-" } else { "la" }); }
    }
    Ok(())
}

fn assemble(csv: &str, words: &[Word], time: &TimeAxis, start: f64, duration: f64,
    language: ExtractLanguage, snap: bool) -> Result<ExtractedScore, String> {
    let spans = game_notes(csv, duration)?;
    let mut edges = Vec::new();
    if snap {
        edges.extend([0.0, duration]);
        edges.extend(spans.iter().flat_map(|n| [n.begin,n.end]));
        edges.sort_unstable_by(f64::total_cmp);
        edges.dedup();
    }
    let edge = |v| {
        let original = start + v;
        if !snap || v == 0.0 || v == duration { return original; }
        let i = edges.binary_search_by(|x| x.total_cmp(&v)).unwrap();
        let snapped = grid_edge(time, original);
        let before = start + (edges[i-1] + v) * 0.5;
        let after = start + (edges[i+1] + v) * 0.5;
        if before < snapped && snapped < after { snapped } else { original }
    };
    let mut notes = spans.iter().map(|n| {
        let onset = edge(n.begin);
        ExtractedNote { onset_seconds: onset, duration_seconds: edge(n.end)-onset, midi_pitch: n.pitch,
            detune_cents: 0, lyric: String::new(), is_slur: false }
    }).collect::<Vec<_>>();
    align_lyrics(&spans, &mut notes, words, language)?;
    Ok(ExtractedScore { notes, pitch_curve_cents: Vec::new(), detected_language: language })
}
