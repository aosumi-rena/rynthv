pub const NAMES: [&str; 26] = [
    "Staccato",
    "Tenuto",
    "Accent",
    "Slur",
    "Portamento",
    "Tremolo",
    "Breath",
    "Harmonics",
    "Scoop",
    "Doit",
    "Fall",
    "Open",
    "Stopped",
    "Straight",
    "Cup",
    "Stem",
    "Senza Sordino",
    "Con Sordino",
    "Arco",
    "C. Legno",
    "Pizz.",
    "Bridge",
    "Center",
    "Fingerb.",
    "Trill Major",
    "Trill Minor",
];

pub type Row = (usize, u32, f32);

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Vocabularies {
    pub pitch: Vec<Row>,
    pub latent: Vec<Row>,
    pub auxiliary: Vec<Row>,
    pub pitch_channels: usize,
    pub latent_channels: usize,
}

impl Vocabularies {
    pub const AUXILIARY_CHANNELS: usize = 16;

    fn names(&self, auxiliary_only: bool) -> Vec<String> {
        let has = |table: &[Row], label| {
            ids(label).is_ok_and(|codes| table.iter().any(|row| codes.contains(&row.1)))
        };
        NAMES
            .iter()
            .copied()
            .filter(|label| {
                let main = has(&self.pitch, *label) || has(&self.latent, *label);
                if auxiliary_only {
                    !main && has(&self.auxiliary, *label)
                } else {
                    main || has(&self.auxiliary, *label)
                }
            })
            .map(str::to_owned)
            .collect()
    }

    pub fn auxiliary_only(&self) -> Vec<String> {
        self.names(true)
    }
    pub fn supported(&self) -> Vec<String> {
        self.names(false)
    }
}

pub fn ids(name: &str) -> Result<&'static [u32], String> {
    Ok(match name {
        "Slur" => &[0],
        "Accent" => &[2],
        "Staccato" => &[4],
        "Tenuto" => &[5],
        "Fall" => &[6],
        "Arco" => &[8, 7],
        "Stopped" => &[10],
        "Pizz." => &[11],
        "Trill Major" => &[15],
        "Trill Minor" => &[16],
        "Tremolo" => &[17],
        "Portamento" => &[20],
        "Breath" => &[21],
        "Harmonics" => &[22],
        "Bridge" => &[23],
        "Fingerb." => &[24],
        "Scoop" => &[25],
        "Doit" => &[26],
        "Straight" => &[27],
        "Cup" => &[28],
        "Stem" => &[29],
        "Con Sordino" => &[30],
        "C. Legno" => &[31],
        "Open" | "Center" | "Senza Sordino" => &[],
        _ => return Err(format!("Unsupported instrument articulation: {name}")),
    })
}

pub fn name(id: u32) -> Option<&'static str> {
    NAMES
        .iter()
        .copied()
        .find(|label| ids(label).is_ok_and(|codes| codes.contains(&id)))
}

pub fn validate(names: &[String]) -> Result<(), String> {
    for name in names {
        if !NAMES.contains(&name.as_str()) {
            return Err(format!("Unknown instrument articulation: {name}"));
        }
    }
    Ok(())
}

pub fn features(names: &[String], vocabulary: &[Row], channels: usize) -> Result<Vec<f32>, String> {
    let mut features = vec![0.; channels];
    for label in names {
        for code in ids(label)? {
            for &(column, id, weight) in vocabulary {
                if id == *code {
                    *features
                        .get_mut(column)
                        .ok_or("Instrument articulation channel out of range")? = weight;
                }
            }
        }
    }
    Ok(features)
}
