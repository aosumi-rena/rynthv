use crate::ui::icons::Icon;

pub(super) struct Toggle {
    pub name: &'static str,
    pub icon: Icon,
    pub label: &'static str,
    pub description: &'static str,
}

macro_rules! toggle {
    ($icon:ident, $tip:literal) => {
        Toggle {
            name: stringify!($icon),
            icon: Icon::$icon,
            label: concat!("Articulation_", stringify!($icon)),
            description: $tip,
        }
    };
}

pub(super) const BUTTONS: &[Toggle] = &[
    toggle!(Staccato, "Short, detached"),
    toggle!(Tenuto, "Held full length"),
    toggle!(Accent, "Strong attack"),
    toggle!(Slur, "Smooth, connected"),
    toggle!(Portamento, ""),
    toggle!(Tremolo, "Rapid repeats"),
    toggle!(Breath, "Long rest before note"),
    toggle!(Harmonics, "Harmonic overtone"),
    toggle!(Scoop, ""),
    toggle!(Doit, ""),
    toggle!(Fall, ""),
    toggle!(Stopped, ""),
    toggle!(Trill, ""),
];

pub(super) struct Technique {
    pub caption: &'static str,
    pub choices: &'static [&'static str],
    pub default: &'static str,
}

pub(super) const TECHNIQUES: &[Technique] = &[
    Technique {
        caption: "Technique_Style",
        choices: &["Arco", "C. Legno", "Pizz."],
        default: "Arco",
    },
    Technique {
        caption: "Technique_Position",
        choices: &["Fingerb.", "Center", "Bridge"],
        default: "Center",
    },
    Technique {
        caption: "Technique_Mute",
        choices: &["Open", "Straight", "Cup", "Stem"],
        default: "Open",
    },
    Technique {
        caption: "Technique_Mute",
        choices: &["Senza Sordino", "Con Sordino"],
        default: "Senza Sordino",
    },
];

pub(super) fn matches_button(button: &str, stored: &str) -> bool {
    button == stored || (button == "Trill" && matches!(stored, "Trill Minor" | "Trill Major"))
}

fn family(name: &str) -> &str {
    match name {
        "Trill Minor" | "Trill Major" => "Trill",
        other => other,
    }
}

pub(super) fn incompatible(a: &str, b: &str) -> bool {
    let a = family(a);
    let b = family(b);
    if a == b {
        return false;
    }
    fn excludes(a: &str, b: &str) -> bool {
        match a {
            "C. Legno" => matches!(
                b,
                "Slur"
                    | "Staccato"
                    | "Tenuto"
                    | "Trill"
                    | "Portamento"
                    | "Fall"
                    | "Doit"
                    | "Scoop"
                    | "Tremolo"
                    | "Harmonics"
                    | "Fingerb."
                    | "Bridge"
            ),
            "Pizz." => matches!(
                b,
                "Slur" | "Trill" | "Tremolo" | "Harmonics" | "Fingerb." | "Bridge"
            ),
            "Tremolo" => matches!(b, "Slur" | "Staccato" | "Trill" | "Portamento"),
            "Staccato" => b == "Trill",
            "Bridge" | "Fingerb." => b == "Harmonics",
            "Fall" | "Doit" | "Scoop" => matches!(b, "Fall" | "Doit" | "Scoop"),
            _ => false,
        }
    }
    excludes(a, b) || excludes(b, a)
}
