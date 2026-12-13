use super::super::{Result, VoiceError, VoiceFamily};
use super::{StdResources, configuration::require, discovery::Discovered, language::LanguagePack};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

#[cfg(windows)]
const RENDERER_MAGIC: [u8; 2] = *b"MZ";
#[cfg(target_os = "linux")]
const RENDERER_MAGIC: [u8; 4] = *b"\x7fELF";
#[cfg(target_os = "macos")]
const RENDERER_MAGIC: [u8; 4] = [0xcf, 0xfa, 0xed, 0xfe];

fn file(path: &Path) -> Result<PathBuf> {
    if !path.is_file() {
        return Err(VoiceError::new(format!(
            "STD resource missing: {}. Install the matching std-resources bundle beside the RynthV executable, then rescan voices.",
            path.display()
        )));
    }
    Ok(path.canonicalize()?)
}
pub(super) fn resolve(bank: &Discovered) -> Result<StdResources> {
    let exe = std::env::current_exe()?;
    let root = exe
        .parent()
        .ok_or_else(|| VoiceError::new("RynthV executable has no resource directory"))?
        .join("std-resources");
    let settings = crate::synthesis::settings::SynthesisSettings::load().map_err(VoiceError::new)?;
    use crate::synthesis::settings::PhonemeVersion;
    let version = if bank.family == VoiceFamily::R1Std {
        PhonemeVersion::R1Std
    } else {
        PhonemeVersion::R2Std
    };
    let directory = settings
        .require_phoneme_directory(version)
        .map_err(VoiceError::new)?;
    let pack = LanguagePack::load(directory, &bank.language, &bank.phoneset, bank.family)?;
    if let Some(expected) = bank.embedding_count {
        require(
            expected == pack.base_count,
            "STD phone table and bank embedding sizes differ",
        )?;
    }
    let directory = pack.directory;
    if bank.family == VoiceFamily::R1Std {
        let renderer = file(&root.join(format!(
            "r1/{}r1_llsm2{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_SUFFIX
        )))?;
        let mut input = File::open(&renderer)?;
        let mut magic = [0; RENDERER_MAGIC.len()];
        input.read_exact(&mut magic)?;
        require(
            magic == RENDERER_MAGIC,
            "Invalid R1 renderer library in std-resources",
        )?;
        return Ok(StdResources::R1 {
            metadata: bank.path.clone(),
            data: file(
                bank.data
                    .as_ref()
                    .ok_or_else(|| VoiceError::new("R1 data path missing"))?,
            )?,
            language_directory: directory.canonicalize()?,
            renderer_library: renderer,
        });
    }
    let f0 = file(&root.join("r2/f0.dnni"))?;
    let mut input = File::open(&f0)?;
    require(
        (8..=32 * 1024 * 1024).contains(&input.metadata()?.len()),
        "Invalid shared STD F0 model extent",
    )?;
    let mut head = [0; 8];
    input.read_exact(&mut head)?;
    require(
        head == [0xff, 0x00, 0xca, 0x7f, 1, 0, 0, 0],
        "Unsupported shared STD F0 model header",
    )?;
    Ok(StdResources::R2 {
        bank: bank.path.clone(),
        classifier_directory: directory.canonicalize()?,
        f0_model: f0,
    })
}
