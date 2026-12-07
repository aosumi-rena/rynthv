use eframe::egui::Color32;
use serde::{Deserialize, Deserializer, Serialize};
use std::cell::Cell;

type Rgb = [u8; 3];

pub(super) fn parse_hex(value: &str) -> Option<Rgb> {
    let digits = value.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let [_, red, green, blue] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some([red, green, blue])
}

fn read_rgb<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Rgb, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum ColorValue {
        Channels(Rgb),
        Hex(String),
    }
    match ColorValue::deserialize(deserializer)? {
        ColorValue::Channels(rgb) => Ok(rgb),
        ColorValue::Hex(text) => {
            parse_hex(&text).ok_or_else(|| serde::de::Error::custom("invalid RGB color"))
        }
    }
}

macro_rules! palette_slots {
    ($( $slot:ident $field:ident $default:expr => $label:literal ),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct Palette {
            $( #[serde(deserialize_with = "read_rgb")] pub $field: Rgb, )+
        }

        impl Default for Palette {
            fn default() -> Self {
                Self { $( $field: $default, )+ }
            }
        }

        #[derive(Clone, Copy)]
        pub enum Slot { $( $slot, )+ }

        impl Slot {
            pub const ALL: [Self; 11] = [$( Self::$slot, )+];

            pub(super) fn key(self) -> &'static str {
                match self { $( Self::$slot => stringify!($field), )+ }
            }

            pub fn label(self) -> &'static str {
                match self { $( Self::$slot => crate::i18n::t($label), )+ }
            }
        }

        impl Palette {
            pub fn get(&self, slot: Slot) -> Rgb {
                match slot { $( Slot::$slot => self.$field, )+ }
            }

            pub fn slot_mut(&mut self, slot: Slot) -> &mut Rgb {
                match slot { $( Slot::$slot => &mut self.$field, )+ }
            }
        }
    }
}

palette_slots! {
    Panels panels [45, 43, 46] => "主面板",
    Controls controls [68, 66, 71] => "按钮 / 控件",
    VoiceAccent voice_accent [125, 178, 53] => "歌声强调色",
    InstrumentAccent instrument_accent [72, 156, 229] => "乐器强调色",
    GridLight grid_light [39, 39, 41] => "网格（浅色行）",
    GridDark grid_dark [31, 31, 33] => "网格（深色行）",
    PianoLight piano_light [147, 145, 155] => "钢琴（白键）",
    PianoDark piano_dark [31, 31, 33] => "钢琴（黑键）",
    Text text [201, 199, 204] => "文字",
    GridLines grid_lines [105, 102, 108] => "网格线",
    Chrome chrome [27, 27, 29] => "标签页 / 菜单栏",
}

#[derive(Clone, Copy)]
pub struct Tokens {
    palette: Palette,
    pub background: Color32,
    pub panel: Color32,
    pub canvas: Color32,
    pub row: Color32,
    pub black_row: Color32,
    pub grid: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub edge: Color32,
    pub border: Color32,
    pub button: Color32,
    pub button_hover: Color32,
    pub button_active: Color32,
    pub icon_tool: Color32,
    pub surface: Color32,
    pub divider: Color32,
    pub row_line: Color32,
    pub bar_line: Color32,
    pub beat_line: Color32,
    pub subdivision_line: Color32,
    pub white_key: Color32,
    pub black_key: Color32,
    pub white_key_edge: Color32,
    pub white_key_label: Color32,
}

fn color([r, g, b]: Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

impl From<Palette> for Tokens {
    fn from(palette: Palette) -> Self {
        use Slot::*;
        let original = Palette::default();
        let shade = |low: Option<Slot>, high: Slot, native: Rgb| {
            let from = low.map(|slot| palette.get(slot)).unwrap_or([0; 3]);
            let to = palette.get(high);
            let old_from = low.map(|slot| original.get(slot)).unwrap_or([0; 3]);
            let old_to = original.get(high);
            color(std::array::from_fn(|i| {
                let weight = (f32::from(native[i]) - f32::from(old_from[i]))
                    / (f32::from(old_to[i]) - f32::from(old_from[i]));
                (f32::from(from[i]) + weight * (f32::from(to[i]) - f32::from(from[i]))).round()
                    as u8
            }))
        };
        Self {
            palette,
            background: color(palette.chrome),
            panel: color(palette.panels),
            canvas: shade(Some(GridDark), GridLight, [35, 35, 37]),
            row: color(palette.grid_light),
            black_row: color(palette.grid_dark),
            grid: shade(Some(GridDark), GridLines, [58, 57, 60]),
            text: color(palette.text),
            muted: shade(Some(Panels), Text, [135, 133, 139]),
            edge: shade(None, Chrome, [21, 21, 23]),
            border: shade(Some(Panels), Controls, [57, 55, 58]),
            button: color(palette.controls),
            button_hover: shade(Some(Controls), Text, [78, 76, 81]),
            button_active: shade(Some(Controls), Text, [83, 81, 87]),
            icon_tool: shade(Some(Controls), Text, [181, 179, 186]),
            surface: shade(Some(Panels), Controls, [61, 59, 63]),
            divider: shade(Some(Controls), Text, [76, 74, 78]),
            row_line: shade(Some(GridLight), GridLines, [43, 42, 45]),
            bar_line: color(palette.grid_lines),
            beat_line: shade(Some(GridDark), GridLines, [70, 68, 73]),
            subdivision_line: shade(Some(GridDark), GridLines, [53, 52, 55]),
            white_key: color(palette.piano_light),
            black_key: color(palette.piano_dark),
            white_key_edge: shade(Some(PianoDark), PianoLight, [79, 77, 84]),
            white_key_label: shade(Some(PianoDark), PianoLight, [68, 66, 72]),
        }
    }
}

thread_local! {
    static CURRENT: Cell<Tokens> = Cell::new(Palette::default().into());
}

pub fn tokens() -> Tokens {
    CURRENT.get()
}

pub fn set(palette: Palette) -> bool {
    if CURRENT.get().palette == palette {
        return false;
    }
    CURRENT.set(palette.into());
    true
}
