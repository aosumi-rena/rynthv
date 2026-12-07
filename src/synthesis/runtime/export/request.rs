use super::{
    format::{AudioExport, AudioPart, ComponentExport},
    labels::{self, ExpectedNote},
    mixer,
};
use crate::{
    model::{Extra, Project},
    synthesis::{
        audio::AudioFileFormat,
        mixing_options::{self, ExportBypass},
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub struct ExportRequest {
    pub(super) bypass: ExportBypass,
    pub(super) gains: BTreeMap<u64, [[f32; 2]; 2]>,
    pub(super) component_refs: BTreeSet<u64>,
    pub(super) labels: Vec<(PathBuf, u64, Vec<ExpectedNote>)>,
    pub(super) audio: Option<AudioExport>,
    pub(super) outputs: Vec<(PathBuf, Option<u64>, AudioPart)>,
}

fn flag(config: &Extra, key: &str) -> bool {
    config
        .get(key)
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

fn unsafe_character(c: char) -> bool {
    c.is_control() || "<>:\"/\\|?*".contains(c)
}

fn output_stem(filename: &str) -> Result<&str, String> {
    let name = filename.trim();
    if name.is_empty() || name.ends_with('.') || name.contains(unsafe_character) {
        return Err("The file name is empty or contains invalid characters".into());
    }
    let stem = name
        .rsplit_once('.')
        .filter(|(_, ext)| {
            ext.eq_ignore_ascii_case("lab")
                || ext.eq_ignore_ascii_case("aif")
                || AudioFileFormat::ALL
                    .iter()
                    .any(|f| ext.eq_ignore_ascii_case(f.id()))
        })
        .map_or(name, |(stem, _)| stem);
    if stem.is_empty() || reserved_name(stem) {
        return Err("Use a valid file name".into());
    }
    Ok(stem)
}

impl ExportRequest {
    pub fn from_project(
        project: &Project,
        project_path: Option<&Path>,
        converter: Option<&Path>,
    ) -> Result<Self, String> {
        let settings = &project.render_config;
        let text = |field| {
            settings
                .get(field)
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
        };
        let directory = export_directory(text("destination"), project_path)?;
        if !directory.is_dir() {
            return Err("Select a valid destination folder".into());
        }
        let base = output_stem(text("filename"))?;
        let lab_mode = text("labExport");
        let want_labels = match lab_mode {
            "withAudio" | "labelsOnly" => true,
            "none" | "" => false,
            _ => return Err("Select a valid phoneme label export mode".into()),
        };
        let audio = (lab_mode != "labelsOnly")
            .then(|| AudioExport::read(settings, converter))
            .transpose()?;
        let parts = audio.as_ref().map(|a| a.components);
        let mut result = Self {
            gains: BTreeMap::new(),
            labels: Vec::new(),
            outputs: Vec::new(),
            component_refs: BTreeSet::new(),
            audio,
            bypass: ExportBypass::read(settings)?,
        };
        mixing_options::validate_project_mixer(project.extra.get("projectMixer"))?;
        let mix = flag(settings, "exportMixDown");
        if mix {
            result.queue_audio(&directory, base, None, true)?;
        }
        let solo = project
            .tracks
            .iter()
            .any(|track| flag(&track.mixer, "solo"));
        for (index, track) in project.tracks.iter().enumerate() {
            mixing_options::validate_track_mixer(track)
                .map_err(|e| format!("Track {}: {e}", track.name))?;
            if result.bypass.pan || result.bypass.gain {
                result
                    .gains
                    .insert(track.id, mixer::export_gains(track, result.bypass)?);
            }
            let selected = flag(&track.extra, "renderEnabled");
            if !mix && !selected {
                continue;
            }
            let voice = !track.is_instrument() && !track.is_instrumental();
            let safe_name = track.name.replace(unsafe_character, "_");
            let stem = format!(
                "{base}-{:02}-{}",
                index + 1,
                safe_name.trim_end_matches(['.', ' '])
            );
            if selected {
                result.queue_audio(&directory, &stem, Some(track.id), voice)?;
            }
            if !voice || flag(&track.mixer, "mute") || (solo && !flag(&track.mixer, "solo")) {
                continue;
            }
            let split = parts.is_some_and(|p| p != ComponentExport::Combined);
            if split {
                result.component_refs.extend(
                    track
                        .visible_references()
                        .filter(|r| {
                            !r.mute
                                && project.group(&r.group_id).is_some_and(|g| {
                                    g.notes.iter().any(|n| {
                                        !flag(&n.attributes, "muted") && r.note_range(n).is_some()
                                    })
                                })
                        })
                        .map(|r| r.id),
                );
            }
            if want_labels {
                let notes = labels::expected(project, track);
                if !notes.is_empty() {
                    result
                        .labels
                        .push((directory.join(format!("{stem}.lab")), track.id, notes));
                }
            }
        }
        if result.component_refs.is_empty() {
            if mix && parts == Some(ComponentExport::Aspiration) {
                return Err("Aspiration export requires a vocal track.".into());
            }
            result
                .outputs
                .retain(|(_, _, part)| *part != AudioPart::Aspiration);
        }
        if result.labels.is_empty() && result.outputs.is_empty() {
            return Err(if result.audio.is_none() {
                "Select at least one audible vocal track, or enable All vocal tracks"
            } else {
                "Select mixdown export or at least one track"
            }
            .into());
        }
        Ok(result)
    }

    fn queue_audio(
        &mut self,
        directory: &Path,
        name: &str,
        track: Option<u64>,
        vocal: bool,
    ) -> Result<(), String> {
        let Some(audio) = &self.audio else {
            return Ok(());
        };
        for (part, suffix) in audio.components.outputs() {
            if part == AudioPart::Aspiration && !vocal {
                if audio.components == ComponentExport::Aspiration {
                    return Err("Aspiration export requires a vocal track.".into());
                }
                continue;
            }
            let file = format!("{name}{suffix}.{}", audio.file_format.id());
            self.outputs.push((directory.join(file), track, part));
        }
        Ok(())
    }

    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.outputs
            .iter()
            .map(|output| output.0.as_path())
            .chain(self.labels.iter().map(|label| label.0.as_path()))
    }
}

pub fn export_directory(destination: &str, project_path: Option<&Path>) -> Result<PathBuf, String> {
    let dest = Path::new(if destination.is_empty() {
        "."
    } else {
        destination
    });
    if dest.is_absolute() {
        return Ok(dest.into());
    }
    let file =
        project_path.ok_or("Save the project first, or choose an absolute export folder path.")?;
    let full = std::path::absolute(file).map_err(|e| e.to_string())?;
    Ok(full
        .parent()
        .ok_or("Cannot determine the project folder")?
        .join(dest))
}

fn reserved_name(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (1..=9).any(|n| base == format!("COM{n}") || base == format!("LPT{n}"))
}
