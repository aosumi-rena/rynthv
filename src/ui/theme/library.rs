use super::palette::{Palette, Slot, parse_hex};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

pub const DEFAULT_PRESET: &str = "Default";
pub const EXTENSION: &str = "rvtheme";
const MAGIC: &[u8; 8] = b"RVTHEME\0";
const VERSION: u32 = 1;
const FILE_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
struct Manifest {
    name: String,
    palette: BTreeMap<String, String>,
}

pub struct ThemeFile {
    pub name: String,
    pub palette: Palette,
    pub thumbnail: Option<Vec<u8>>,
}

fn invalid() -> String {
    crate::i18n::t("不是有效的 主题文件。").to_owned()
}

fn too_large() -> String {
    crate::i18n::t("主题文件过大。").to_owned()
}

fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err(crate::i18n::t("请输入主题名称。").into());
    }
    if name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(crate::i18n::t("主题名称最多 64 个字符，且不能含控制字符。").into());
    }
    Ok(())
}

fn number(input: &mut &[u8]) -> Result<u32, String> {
    let (bytes, rest) = input.split_first_chunk::<4>().ok_or_else(invalid)?;
    *input = rest;
    Ok(u32::from_le_bytes(*bytes))
}

fn section<'a>(input: &mut &'a [u8]) -> Result<&'a [u8], String> {
    let len = number(input)? as usize;
    let (bytes, rest) = input.split_at_checked(len).ok_or_else(invalid)?;
    *input = rest;
    Ok(bytes)
}

impl ThemeFile {
    pub fn read(path: &Path) -> Result<Self, String> {
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|file| file.take(FILE_LIMIT as u64 + 1).read_to_end(&mut bytes))
            .map_err(|error| error.to_string())?;
        if bytes.len() > FILE_LIMIT {
            return Err(too_large());
        }
        let mut input = bytes.strip_prefix(MAGIC).ok_or_else(invalid)?;
        let version = number(&mut input)?;
        if version != VERSION {
            return Err(crate::lformat!("不支持的主题文件版本 {}。", version));
        }
        let manifest: Manifest =
            serde_json::from_slice(section(&mut input)?).map_err(|_| invalid())?;
        let image = section(&mut input)?;
        if !input.is_empty() {
            return Err(invalid());
        }
        check_name(&manifest.name)?;
        let mut palette = Palette::default();
        for slot in Slot::ALL {
            let text = manifest.palette.get(slot.key()).ok_or_else(invalid)?;
            *palette.slot_mut(slot) = parse_hex(text).ok_or_else(invalid)?;
        }
        Ok(Self {
            name: manifest.name,
            palette,
            thumbnail: (!image.is_empty()).then(|| image.to_vec()),
        })
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        check_name(&self.name)?;
        let colors = Slot::ALL.into_iter().map(|slot| {
            let [r, g, b] = self.palette.get(slot);
            (slot.key().to_owned(), format!("#{r:02X}{g:02X}{b:02X}"))
        });
        let manifest = Manifest {
            name: self.name.clone(),
            palette: colors.collect(),
        };
        let json = serde_json::to_vec(&manifest).map_err(|error| error.to_string())?;
        let image = self.thumbnail.as_deref().unwrap_or_default();
        let header_and_json = MAGIC.len() + 12 + json.len();
        if image.len() > FILE_LIMIT.saturating_sub(header_and_json) {
            return Err(too_large());
        }
        let mut bytes = Vec::with_capacity(header_and_json + image.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        for field in [&json[..], image] {
            bytes.extend_from_slice(&(field.len() as u32).to_le_bytes());
            bytes.extend_from_slice(field);
        }
        rynthv::storage::atomic_write(path, &bytes)
    }
}
