use eframe::egui::{Key, Modifiers};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ACTIONS: &[(&str, Option<(Key, bool)>)] = &[
    ("Staccato", Some((Key::S, false))),
    ("Tenuto", Some((Key::T, false))),
    ("Accent", Some((Key::A, false))),
    ("Slur", Some((Key::S, true))),
    ("Portamento", Some((Key::P, false))),
    ("Tremolo", Some((Key::M, false))),
    ("Breath", Some((Key::B, false))),
    ("Harmonics", Some((Key::H, false))),
    ("Scoop", Some((Key::C, false))),
    ("Doit", Some((Key::D, false))),
    ("Fall", Some((Key::F, false))),
    ("Stopped", Some((Key::G, false))),
    ("Trill", Some((Key::R, false))),
    ("Clear", None),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub key: String,
    pub command: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Binding {
    pub fn from_event(key: Key, modifiers: Modifiers) -> Option<Self> {
        if matches!(
            key,
            Key::ShiftLeft
                | Key::ShiftRight
                | Key::ControlLeft
                | Key::ControlRight
                | Key::AltLeft
                | Key::AltRight
                | Key::SuperLeft
                | Key::SuperRight
        ) {
            return None;
        }
        Some(Self {
            key: key.name().into(),
            command: modifiers.command || modifiers.ctrl,
            alt: modifiers.alt,
            shift: modifiers.shift,
        })
    }

    pub fn matches(&self, key: Key, modifiers: Modifiers) -> bool {
        Self::from_event(key, modifiers).as_ref() == Some(self)
    }

    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if self.command {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        parts.push(&self.key);
        parts.join("+")
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bindings(pub BTreeMap<String, Option<Binding>>);

impl Bindings {
    pub fn get(&self, action: &str) -> Option<Binding> {
        if let Some(binding) = self.0.get(action) {
            return binding.clone();
        }
        ACTIONS
            .iter()
            .find(|(name, _)| *name == action)?
            .1
            .map(|(key, shift)| Binding {
                key: key.name().into(),
                command: false,
                alt: false,
                shift,
            })
    }

    pub fn conflict(&self, action: &str, binding: &Binding) -> Option<String> {
        if let Some((name, _)) = ACTIONS
            .iter()
            .find(|(name, _)| *name != action && self.get(name).as_ref() == Some(binding))
        {
            return Some(super::articulation::title(name));
        }
        let key = Key::ALL
            .iter()
            .find(|key| key.name() == binding.key)
            .copied()?;
        let label = match (binding.command, binding.alt, binding.shift, key) {
            (true, false, false, Key::S) => "保存",
            (true, false, true, Key::S) => "另存为",
            (true, false, false, Key::N) => "新建",
            (true, false, false, Key::O) => "打开",
            (true, false, true, Key::I) => "导入",
            (true, false, false, Key::Z) => "撤销",
            (true, false, true, Key::Z) | (true, false, false, Key::Y) => "重做",
            (true, false, false, Key::C) => "复制",
            (true, false, false, Key::X) => "剪切",
            (true, false, false, Key::V) => "粘贴",
            (true, false, false, Key::A) => "全选音符",
            (true, false, false, Key::D) => "重复音符",
            (true, false, false, Key::B) => "音符面板",
            (true, false, false, Key::M) => "静音音符",
            (true, false, false, Key::Space) => "停止",
            (true, false, false, Key::End) => "跳到结尾",
            (true, false, false, Key::ArrowUp | Key::ArrowDown) => "升高 / 降低八度",
            (false, true, false, Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4) => {
                "选择 / 铅笔工具"
            }
            (false, true, false, Key::A) => "Add Anchor Points",
            (false, true, false, Key::S) => "Simplify Parameters",
            (false, true, false, Key::T) => "重录新的采样",
            (false, true, true, Key::T) => "裁剪保留使用采样",
            (false, false, false, Key::Space) => "播放 / 暂停",
            (false, false, false, Key::Escape) => "取消选择",
            (false, false, false, Key::Delete | Key::Backspace) => "删除音符",
            (
                false,
                false,
                false,
                Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight,
            ) => "按网格移动走带",
            _ => return None,
        };
        Some(crate::i18n::t(label).into())
    }
}
