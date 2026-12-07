use crate::{
    model::Extra,
    synthesis::audio::{AudioFileFormat, ChannelLayout, WaveFormat},
};
use std::path::{Path, PathBuf};

pub(super) struct AudioExport {
    pub file_format: AudioFileFormat,
    pub format: WaveFormat,
    pub components: ComponentExport,
    pub converter: Option<PathBuf>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum AudioPart {
    Combined,
    Primary,
    Aspiration,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ComponentExport {
    Combined,
    Separate,
    Primary,
    Aspiration,
}

impl ComponentExport {
    pub fn outputs(self) -> impl Iterator<Item = (AudioPart, &'static str)> {
        let main = match self {
            Self::Combined => Some((AudioPart::Combined, "")),
            Self::Primary | Self::Separate => Some((AudioPart::Primary, "-primary")),
            Self::Aspiration => None,
        };
        let breath = matches!(self, Self::Separate | Self::Aspiration)
            .then_some((AudioPart::Aspiration, "-aspiration"));
        main.into_iter().chain(breath)
    }
}

impl AudioExport {
    pub fn read(config: &Extra, converter: Option<&Path>) -> Result<Self, String> {
        let file_format = AudioFileFormat::from_id(
            config
                .get("audioFormat")
                .and_then(|v| v.as_str())
                .unwrap_or("wav"),
        )?;
        let integer = |name: &str| {
            config
                .get(name)
                .and_then(|v| v.as_u64())
                .unwrap_or_default()
        };
        let sample_rate = integer("sampleRate");
        let bit_depth = integer("bitDepth");
        if ![44100, 48000, 96000].contains(&sample_rate) || ![16, 24, 32].contains(&bit_depth) {
            return Err("Select a valid sample rate and bit depth".into());
        }
        match file_format {
            AudioFileFormat::Flac if bit_depth == 32 => {
                return Err("Select 16-bit or 24-bit for FLAC".into());
            }
            AudioFileFormat::Opus if sample_rate != 48000 => {
                return Err("Select a sample rate supported by this file format".into());
            }
            AudioFileFormat::Mp3 if sample_rate > 48000 => {
                return Err("Select a sample rate supported by this file format".into());
            }
            _ => (),
        }
        let layout = match integer("numChannels") {
            2 => ChannelLayout::Stereo,
            1 => ChannelLayout::Mono,
            _ => return Err("Select a valid channel count".into()),
        };
        let components = match config.get("aspirationFormat").map(|v| v.as_str()) {
            None | Some(Some("noAspiration")) => ComponentExport::Combined,
            Some(Some("onlyAspiration")) => ComponentExport::Aspiration,
            Some(Some("onlyMain")) => ComponentExport::Primary,
            Some(Some("separateAspiration")) => ComponentExport::Separate,
            _ => return Err("Select a valid aspiration output mode".into()),
        };
        Ok(Self {
            converter: file_format.converter(converter)?,
            components,
            file_format,
            format: WaveFormat {
                sample_rate: sample_rate as u32,
                bit_depth: bit_depth as u16,
                layout,
            },
        })
    }
}
