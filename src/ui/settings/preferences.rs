use eframe::egui::Context;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub language: crate::i18n::Language,
    pub zoom: f32,
    pub default_instrument_track: bool,
    pub agent_bridge: bool,
    pub show_status_bar: bool,
    pub control_hints: bool,
    pub voice_accent: [u8; 3],
    pub instrument_accent: [u8; 3],
    pub display_background_image: bool,
    pub background_transparency: f32,
    pub metronome: bool,
    pub return_on_pause: bool,
    pub looping: bool,
    pub sync_note_parameters: bool,
    pub quantize_simplicity:f32,
    pub ornament_model:Option<std::path::PathBuf>,
    pub ornament_front:f64,
    pub ornament_back:f64,
    pub rocoflex: crate::synthesis::rocoflex::Settings,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: Default::default(),
            zoom: 1.0,
            default_instrument_track: false,
            agent_bridge: false,
            show_status_bar: true,
            control_hints: false,
            voice_accent: [125, 178, 53],
            instrument_accent: [72, 156, 229],
            display_background_image: true,
            background_transparency: 0.5,
            metronome: false,
            return_on_pause: true,
            looping: false,
            sync_note_parameters: false,
            quantize_simplicity:0.,
            ornament_model:None,ornament_front:0.8,ornament_back:0.8,
            rocoflex: Default::default(),
        }
    }
}

impl Preferences {
    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(crate::lformat!("无法读取界面设置：{error}")),
        };
        let value: Self =
            serde_json::from_slice(&bytes).map_err(|e| crate::lformat!("无法读取界面设置：{e}"))?;
        if !value.zoom.is_finite() || !(0.25..=2.0).contains(&value.zoom) {
            return Err(crate::i18n::t("界面缩放必须为 25% 至 200%").into());
        }
        if !value.background_transparency.is_finite() || !(0.0..=1.0).contains(&value.background_transparency) {
            return Err(crate::i18n::t("图像透明度必须为 0% 至 100%").into());
        }
        if !value.quantize_simplicity.is_finite()||!(-5.0..=5.0).contains(&value.quantize_simplicity)
            ||[value.ornament_front,value.ornament_back].iter().any(|v|!v.is_finite()||!(0.5..=1.5).contains(v)) {
            return Err("Invalid note processing preferences".into());
        }
        Ok(value)
    }

    pub fn apply(&self, ctx: &Context) {
        crate::i18n::set_language(self.language);
        ctx.set_zoom_factor(self.zoom);
        ctx.style_mut_of(eframe::egui::Theme::Dark, |style| {
            style.explanation_tooltips = self.control_hints
        });
    }
}
