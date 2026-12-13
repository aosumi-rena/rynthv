use super::*;
use std::collections::BTreeSet;
#[derive(Deserialize)]
pub(super) struct Header {
    #[serde(rename = "minimum_languages")]
    pub compatibility: Compatibility,
    #[serde(default)]
    pub productive_g2p: Option<ProductiveG2p>,
    pub schema: String,
    pub id: String,
    #[serde(default)]
    pub id_aliases: Vec<String>,
    pub variety: String,
    pub lexicon: Lexicon,
    #[serde(default)]
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub singing_references: contour::References,
    pub tensors: BTreeMap<String, Tensor>,
    #[serde(flatten)]
    pub graph: Graph,
}
#[derive(Deserialize)]
pub(super) struct ProductiveG2p {
    pub id: String,
    pub language: String,
    #[serde(default)]
    pub european: bool,
    #[serde(default)]
    pub joint: Option<super::joint::JointModel>,
    #[serde(default)]
    pub segmentation: Option<String>,
    #[serde(default)]
    pub scripts: BTreeMap<String, ScriptProvider>,
}

#[derive(Deserialize)]
pub(super) struct ScriptProvider {
    pub id: String,
    pub language: String,
    pub joint: super::joint::JointModel,
}
#[derive(Deserialize)]
pub(super) struct Lexicon {
    pub offset: usize,
    pub bytes: usize,
    pub decoded_bytes: usize,
    pub codec: String,
}
#[derive(Deserialize)]
pub(super) struct Tensor {
    pub offset: usize,
    pub shape: Vec<usize>,
}
#[derive(Deserialize)]
pub(crate) struct Entry {
    pub text: String,
    pub reading_id: String,
    pub romanization: Option<String>,
    #[serde(default)]
    pub accent: Option<Accent>,
    pub syllables: Vec<Syllable>,
}
#[derive(Deserialize, PartialEq)]
pub(crate) struct Accent {
    pub pattern: String,
}
#[derive(Deserialize, Clone, PartialEq)]
pub(crate) struct Syllable {
    #[serde(skip)]
    pub generated: bool,
    pub ipa: Vec<String>,
    pub nucleus: usize,
    pub tone: Option<String>,
    #[serde(default)]
    pub tone_kind: Option<String>,
    #[serde(default)]
    pub contour: Option<super::contour::Evidence>,
    #[serde(default)]
    pub dur_target_ms: Option<f32>,
    #[serde(default)]
    pub f0_target_projection_cents: Option<f32>,
}
#[derive(Deserialize)]
pub(crate) struct Hint {
    pub lang: String,
    pub phoneset: String,
    pub symbol: String,
    pub ipa: Vec<String>,
}
#[derive(Deserialize)]
pub(crate) struct Graph {
    pub hints: Vec<Hint>,
    pub ipa_symbols: Vec<String>,
    pub distance: Vec<Vec<f32>>,
    pub expansions: BTreeMap<String, Vec<Vec<String>>>,
    pub aspirated: BTreeSet<String>,
    pub stop_like: BTreeSet<String>,
}
#[derive(Deserialize)]
pub(crate) struct Profile {
    pub id: String,
    pub mode: String,
    pub variety: String,
    pub duration_gain: f32,
    pub f0_gain: f32,
    #[serde(default)]
    pub speech_contour_calibrated: bool,
}
impl Header {
    pub fn validate(&self) -> Result<(), String> {
        self.compatibility.validate()?;
        self.singing_references.validate()?;
        let mut ids = BTreeSet::from([&self.id]);
        if self.id_aliases.iter().any(|alias| alias.trim().is_empty() || !ids.insert(alias)) {
            return Err("Invalid pronunciation model alias".into());
        }
        if let Some(g) = &self.productive_g2p {
            let valid = match g.id.as_str() {
                "rynthv.script-joint/1" => g.language == self.variety && g.joint.is_none()
                    && g.segmentation.as_deref() == Some("icpt.script-runs/1")
                    && !g.scripts.is_empty() && g.scripts.iter().all(|(tag, provider)| {
                        unicode_script::Script::from_short_name(tag).is_some()
                            && provider.id == "rynthv.joint/1"
                            && provider.language == format!("{}-{tag}", self.variety)
                    }),
                "rynthv.joint/1" => g.language == self.variety && g.joint.is_some() && g.scripts.is_empty(),
                _ => g.scripts.is_empty(),
            };
            if !valid { return Err("Invalid pronunciation model language or script".into()); }
        }
        if self.schema != "icpt.adp-lattice/1"
            || self.id.trim().is_empty()
            || self.variety.trim().is_empty()
            || self.lexicon.codec != "gzip-jsonl"
            || self.lexicon.offset != 340
            || !(1..=64 * 1024 * 1024).contains(&self.lexicon.bytes)
            || self.lexicon.decoded_bytes > 256 * 1024 * 1024
            || self.lexicon.decoded_bytes == 0
        {
            return Err("Invalid advanced dictionary header".into());
        }
        let expected: &[(&str, &[usize])] = &[
            ("rank_w1", &[8, 8]),
            ("rank_b1", &[8]),
            ("rank_w2", &[8]),
            ("rank_b2", &[1]),
            ("dur_ms", &[2]),
            ("f0_shape_cents", &[2]),
        ];
        if self.tensors.len() != expected.len()
            || expected
                .iter()
                .any(|&(k, s)| self.tensors.get(k).is_none_or(|t| t.shape.as_slice() != s))
        {
            return Err("Invalid advanced dictionary tensor layout".into());
        }
        let mut ids = BTreeSet::new();
        for p in &self.profiles {
            if p.id.is_empty()
                || !ids.insert((&p.id, &p.mode, &p.variety))
                || !(0.0..=1.0).contains(&p.duration_gain)
                || !(0.0..=1.0).contains(&p.f0_gain)
            {
                return Err("Invalid dictionary calibration".into());
            }
        }
        let g = &self.graph;
        let n = g.ipa_symbols.len();
        if n == 0
            || g.distance.len() != n
            || g.ipa_symbols.iter().collect::<BTreeSet<_>>().len() != n
            || g.distance
                .iter()
                .any(|r| r.len() != n || r.iter().any(|x| !x.is_finite() || *x < 0.))
        {
            return Err("Invalid dictionary segment distances".into());
        }
        for expansions in g.expansions.values() {
            if expansions.iter().any(|x| !(2..=3).contains(&x.len())) {
                return Err("Invalid dictionary segment expansion".into());
            }
        }
        Ok(())
    }
}
impl Entry {
    pub(super) fn validate(&self) -> Result<(), String> {
        let e = self;
        if e.text.trim().is_empty()
            || e.reading_id.is_empty()
            || e.syllables.is_empty()
            || e.syllables.iter().any(|s| {
                s.contour.as_ref().is_some_and(|c| !c.valid())
                    || s.ipa.is_empty()
                    || s.ipa.len() > 128
                    || s.nucleus >= s.ipa.len()
                    || s.dur_target_ms.is_some_and(|x| !x.is_finite() || x < 0.)
                    || s.f0_target_projection_cents.is_some_and(|x| !x.is_finite())
            })
        {
            return Err("Invalid dictionary reading".into());
        }
        Ok(())
    }
}
