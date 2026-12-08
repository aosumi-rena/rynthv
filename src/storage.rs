use crate::model::*;
use std::{collections::HashSet, fs, io::Write, path::Path};

pub mod sv1_migration;
pub mod ust_export;
mod identity;
mod audio;
mod instrument;
mod tunelab;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProjectFormat { Rvp, Svp, Ixp, Tlp, Tlpx }

impl ProjectFormat {
    pub const ALL: [Self; 5] = [Self::Rvp, Self::Svp, Self::Ixp, Self::Tlp, Self::Tlpx];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Rvp => "rvp",
            Self::Svp => "svp",
            Self::Ixp => "ixp",
            Self::Tlp => "tlp",
            Self::Tlpx => "tlpx",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Rvp => "RynthV (*.rvp)",
            Self::Svp => "Synthesizer V (*.svp)",
            Self::Ixp => "Instrument X (*.ixp)",
            Self::Tlp => "TuneLab JSON (*.tlp)",
            Self::Tlpx => "TuneLab (*.tlpx)",
        }
    }

    pub fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?;
        Self::ALL.into_iter().find(|format| extension.eq_ignore_ascii_case(format.extension()))
    }

    pub fn can_save(self, project: &Project) -> bool {
        if self == Self::Rvp {
            return true;
        }
        if requires_rvp(project) {
            return false;
        }
        match self {
            Self::Svp => !project.tracks.iter().any(Track::is_instrument),
            Self::Ixp => project.tracks.iter().all(|track| track.is_instrument() || track.is_instrumental()),
            Self::Rvp | Self::Tlp | Self::Tlpx => true,
        }
    }
}

fn requires_rvp(project: &Project) -> bool {
    project.tracks.iter().any(|track| track.rocoflex.is_some()
        || std::iter::once(&track.main_ref).chain(&track.groups)
            .any(|reference| reference.extra.contains_key("advancedDictionary")))
        || project.library.iter().chain(project.tracks.iter().map(|track| &track.main_group))
            .flat_map(|group| &group.notes).any(|note| note.attributes.contains_key("advancedDictionary")
                || note.attributes.contains_key("advancedDictionaryPronunciation"))
        || project.dictionaries.values().any(|dictionary| dictionary.target_model().is_some())
}

/// Update native audio-reference metadata in memory; never writes a file.
pub fn synchronize_audio_references(project: &mut Project) { audio::save(project); }

pub fn load(path: &Path) -> Result<Project, String> {
    load_versioned(path).map(|(project, _)| project)
}

pub fn load_versioned(path: &Path) -> Result<(Project, Option<i32>), String> {
    if fs::metadata(path).map_err(|e| e.to_string())?.len() > 64 * 1024 * 1024 {
        return Err("工程超过 64 MiB 读取上限".into());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let format = ProjectFormat::from_path(path).ok_or("PROJECT_UNSUPPORTED_FORMAT")?;
    decode_project(&bytes, path, format)
}

pub fn load_svp_bytes(bytes: &[u8], path: &Path) -> Result<Project, String> {
    decode_project(bytes, path, ProjectFormat::Svp).map(|(project, _)| project)
}

fn decode_project(bytes: &[u8], path: &Path, format: ProjectFormat) -> Result<(Project, Option<i32>), String> {
    let bytes = if format==ProjectFormat::Tlpx {bytes} else {
        let bytes=bytes.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(bytes);
        bytes.trim_ascii_end().strip_suffix(&[0]).unwrap_or(bytes).trim_ascii_end()
    };
    let mut project: Project = if matches!(format,ProjectFormat::Tlp|ProjectFormat::Tlpx) {tunelab::decode(bytes,format==ProjectFormat::Tlpx)?}
    else if format==ProjectFormat::Ixp {instrument::decode(bytes)?}else{
        serde_json::from_slice(bytes).map_err(|e| format!("工程解析失败：{e}"))?
    };
    match format {
        ProjectFormat::Rvp if project.version != RVP_VERSION => return Err("RVP_UNSUPPORTED_VERSION".into()),
        ProjectFormat::Svp if !(113..=SVP_VERSION).contains(&project.version) => {
            return Err(crate::lformat!("支持的 SVP 版本为 113 至 {}；文件版本为 {}。", SVP_VERSION, project.version));
        }
        ProjectFormat::Svp => {
            for track in &mut project.tracks { track.rocoflex = None; }
            for dictionary in project.dictionaries.values_mut() { dictionary.model = None; }
        }
        ProjectFormat::Rvp => project.normalize_advanced_dictionaries(),
        ProjectFormat::Ixp|ProjectFormat::Tlp|ProjectFormat::Tlpx => {}
    }
    let sv1 = (format == ProjectFormat::Svp && project.version <= sv1_migration::SV1_VERSION_MAX).then_some(project.version);
    if sv1.is_some_and(|version| version < 120) {
        project.extra.insert("instantModeEnabled".into(), serde_json::Value::Bool(false));
    }
    project.version = RVP_VERSION;
    audio::load(&mut project)?;
    validate(&project)?;
    let base = std::path::absolute(path).map_err(|e| e.to_string())?;
    for track in &mut project.tracks {
        if let Some(clip) = track.instrumental.as_mut().and_then(|t| t.clip.as_mut())
            && clip.path.is_relative()
        {
            clip.path = base.parent().unwrap().join(&clip.path);
        }
    }
    project.tracks.sort_by_key(|t| t.disp_order);
    for group in project
        .library
        .iter_mut()
        .chain(project.tracks.iter_mut().map(|t| &mut t.main_group))
    {
        group.notes.sort_by_key(|n| n.onset);
    }
    Ok((project, sv1))
}

pub fn save(path: &Path, project: &Project) -> Result<(), String> {
    let format = ProjectFormat::from_path(path).ok_or("PROJECT_UNSUPPORTED_FORMAT")?;
    if !format.can_save(project) {
        return Err(if requires_rvp(project) {
            "RVP_SAVE_REQUIRED"
        } else {
            "PROJECT_FORMAT_INCOMPATIBLE"
        }.into());
    }
    let mut ordered = project.clone();
    let base = std::path::absolute(path).map_err(|e| e.to_string())?;
    for track in &mut ordered.tracks {
        if let Some(clip) = track.instrumental.as_mut().and_then(|t| t.clip.as_mut())
            && let Ok(relative) = clip.path.strip_prefix(base.parent().unwrap())
        {
            clip.path = relative.to_owned();
        }
    }
    validate(&ordered)?;
    ordered.version = match format {
        ProjectFormat::Rvp | ProjectFormat::Tlp | ProjectFormat::Tlpx => RVP_VERSION,
        ProjectFormat::Svp => SVP_VERSION,
        ProjectFormat::Ixp => instrument::VERSION,
    };
    audio::save(&mut ordered);
    for group in ordered
        .library
        .iter_mut()
        .chain(ordered.tracks.iter_mut().map(|t| &mut t.main_group))
    {
        group.notes.sort_by_key(|n| n.onset);
    }
    if format == ProjectFormat::Ixp {
        instrument::prepare_save(&mut ordered);
    }
    let bytes = if matches!(format, ProjectFormat::Tlp | ProjectFormat::Tlpx) {
        tunelab::encode(&ordered, format == ProjectFormat::Tlpx)?
    } else {
        serde_json::to_vec_pretty(&ordered).map_err(|e| e.to_string())?
    };
    if bytes.len() > 64 * 1024 * 1024 {
        return Err("工程超过 64 MiB 读取上限".into());
    }
    atomic_write(path, &bytes)
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|e| format!("写入 {} 失败：{e}", path.display()))
}

pub(crate) fn validate(p: &Project) -> Result<(), String> {
    let bad = |s: &str| Err(format!("工程校验失败：{s}"));
    identity::validate(p)?;
    if p.tracks.is_empty() {
        return bad("至少需要一条音轨");
    }
    for (name, dictionary) in &p.dictionaries {
        if dictionary.xsampa_entries.iter().any(|word|!dictionary.entries.contains_key(word)) {
            return bad("发音词典的字词或音素无效");
        }
        if name.trim().is_empty() || name != name.trim() {
            return bad("发音词典名称不能为空或包含首尾空白");
        }
        if dictionary.entries.iter().any(|(word, phones)| {
            word.trim().is_empty()
                || word != word.trim()
                || phones.split_whitespace().next().is_none()
        }) {
            return bad("发音词典的字词或音素无效");
        }
    }
    if p.time.tempo.first().is_none_or(|t| t.position != 0)
        || p.time.meter.first().is_none_or(|m| m.index != 0)
    {
        return bad("时间轴必须从 0 开始");
    }
    if !p.time.start_time_seconds.is_finite()
        || p.time
            .tempo
            .iter()
            .any(|t| !t.bpm.is_finite() || t.bpm <= 0.0 || t.position < 0)
        || p.time
            .tempo
            .windows(2)
            .any(|a| a[0].position >= a[1].position)
    {
        return bad("曲速必须为正数，标记按时间严格递增");
    }
    if p.time.meter.iter().any(|m| {
        m.index < 0
            || m.numerator == 0
            || m.numerator > 64
            || !m.denominator.is_power_of_two()
            || m.denominator > 64
    }) || p.time.meter.windows(2).any(|a| a[0].index >= a[1].index)
    {
        return bad("拍号或拍号位置无效");
    }
    let mut ids = HashSet::new();
    for g in p
        .library
        .iter()
        .chain(p.tracks.iter().map(|t| &t.main_group))
    {
        if g.uuid.is_empty() || !ids.insert(g.uuid.as_str()) {
            return bad("音符组 UUID 缺失或重复");
        }
        if g.notes.iter().any(|n| {
            n.duration <= 0
                || n.onset.checked_add(n.duration).is_none()
                || !(0..=127).contains(&n.pitch)
        }) {
            return bad("音符时间或 MIDI 音高无效");
        }
        for note in &g.notes {
            NotePerformance::from_note(note)
                .map_err(|error| format!("工程校验失败：音符 {}：{error}", note.lyrics))?;
            TakeSet::from_extra(&note.extra)
                .map_err(|error| format!("工程校验失败：音符 {}：{error}", note.lyrics))?;
        }
        for (name,curve) in g.parameters.iter().chain(&g.vocal_modes) {
            if name.trim().is_empty() {return bad("参数名称不能为空");}
            curve.validate().map_err(|e|format!("工程校验失败：参数 {name}：{e}"))?;
        }
        for control in &g.pitch_controls {
            match control {
                PitchControl::Point(point) if !point.valid() => {
                    return bad("音高控制点的音高或标识无效");
                }
                PitchControl::Curve(curve) if !curve.valid() => {
                    return bad("手绘音高曲线必须包含至少两个按时间递增的有效控制点");
                }
                _ => {}
            }
        }
    }
    for track in &p.tracks {
        if let Some(rfx) = &track.rocoflex
            && (track.is_instrumental() || !rfx.preset.is_object()
                || !rfx.pregain_db.is_finite() || !rfx.pitch_semitones.is_finite())
        {
            return bad("Invalid Rocoflex preset");
        }
        if track.audio_clip().is_some_and(|c| !c.valid()) {
            return bad("伴奏文件路径或时间范围无效");
        }
        if track.is_instrumental()
            && (!track.groups.is_empty() || !track.main_group.notes.is_empty())
        {
            return bad("伴奏轨不能包含音符组");
        }
        if track.main_ref.group_id != track.main_group.uuid {
            return bad("主组引用不匹配");
        }
        for r in track.references() {
            TakeSet::from_extra(&r.extra)
                .map_err(|error| format!("工程校验失败：音轨 {}：{error}", track.name))?;
            let Some(group) = p.group(&r.group_id) else {
                return bad("存在悬空音符组引用");
            };

            if r.blick_absolute_end < -1
                || (r.blick_absolute_end != -1 && r.blick_absolute_end < r.blick_absolute_begin)
            {
                return bad("片段可见范围无效");
            }
            if group.notes.iter().any(|n| {
                n.onset.checked_add(r.blick_offset).is_none()
                    || (n.onset + n.duration).checked_add(r.blick_offset).is_none()
            }) {
                return bad("实例时间溢出");
            }
            if let Some(curve) = &r.system_pitch_delta {
                curve.validate()?;
            }
            if group.pitch_controls.iter().any(|control| match control {
                PitchControl::Point(point) => point.pos.checked_add(r.blick_offset).is_none(),
                PitchControl::Curve(curve) => curve
                    .absolute_points()
                    .any(|(time, _)| time.checked_add(r.blick_offset).is_none()),
                PitchControl::Unsupported(_) => false,
            }) {
                return bad("实例音高控制时间溢出");
            }
        }
    }
    Ok(())
}
