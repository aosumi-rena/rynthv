use super::{DictionaryModel, contour::Kind};

#[derive(Clone)]
pub struct ReadingGuidance {
    pub ipa: String,
    pub tone: Option<String>,
    pub tone_label: Option<&'static str>,
    pub accent: Option<String>,
    pub reference: Option<&'static str>,
    pub source: Option<String>,
    pub boundaries: Option<[f32; 2]>,
    pub f0_cents: Option<[f32; 5]>,
    pub timing_eligible: bool,
    pub pitch_eligible: bool,
}

#[derive(Clone)]
pub struct ReadingPreview {
    pub choices: Vec<(String, String)>,
    pub guidance: Result<Vec<ReadingGuidance>, String>,
}

impl DictionaryModel {
    pub fn preview_reading(&self, text: &str, selected: Option<&str>, voice: Option<&str>, apply_suggested_singing: bool) -> ReadingPreview {
        let choices = self.reading_indices(text).iter().map(|&i| {
            let entry = &self.entries[i];
            let ipa = entry.syllables.iter().map(|s| s.ipa.join(" ")).collect::<Vec<_>>().join(" · ");
            let mut label = entry.romanization.as_deref().filter(|r| !r.is_empty())
                .map_or_else(|| format!("/{ipa}/"), |r| format!("{r}  /{ipa}/"));
            let tones = entry.syllables.iter().filter_map(|s| s.tone.as_deref()).collect::<Vec<_>>();
            if !tones.is_empty() { label.push_str(" · "); label.push_str(&tones.join(" ")); }
            if let Some(accent) = &entry.accent { label.push_str(" · "); label.push_str(&accent.pattern); }
            (entry.reading_id.clone(), label)
        }).collect();
        let guidance = self.guidance(text, selected, voice, apply_suggested_singing);
        ReadingPreview { choices, guidance }
    }

    fn guidance(&self, text: &str, selected: Option<&str>, voice: Option<&str>, apply_suggested_singing: bool) -> Result<Vec<ReadingGuidance>, String> {
        let syllables = self.reading_for(text, selected)?
            .ok_or_else(|| format!("No dictionary reading for {text}"))?;
        let accent = self.reading_entry(text, selected)?.and_then(|entry| entry.accent.as_ref());
        Ok(syllables.iter().enumerate().map(|(i, s)| {
            let targets = self.targets(voice, s, apply_suggested_singing);
            let evidence = s.contour.as_ref();
            let (timing, pitch, mut sources) = self.singing_references.preview(s);
            let donor = !sources.is_empty();
            if let Some(c) = evidence {
                sources.insert(0, c.source.clone());
            }
            ReadingGuidance {
                ipa: s.ipa.join(" "),
                tone: s.tone.clone(),
                tone_label: match s.tone_kind.as_deref() {
                    Some("lexical_class") => Some("Tone class"),
                    Some("source_citation") => Some("Citation tone"),
                    Some("dictionary_phrase_contour") => Some("Phrase tone"),
                    _ => None,
                },
                accent: accent.filter(|_| i == 0).map(|a| a.pattern.clone()),
                reference: evidence.map(|c| match c.kind {
                    Kind::Linguistic => "Lexical reference",
                    Kind::MeasuredSpeech => "Speech reference",
                    Kind::MeasuredSinging => "Singing reference",
                    Kind::DonorSinging => "Donor singing reference",
                }).or(donor.then_some("Donor singing reference"))
                  .or(s.tone.as_ref().map(|_| "Lexical reference"))
                  .or(accent.map(|_| "Lexical reference")),
                source: (!sources.is_empty()).then(|| sources.join("\n")),
                boundaries: evidence.and_then(|c| c.boundaries).or(timing),
                f0_cents: evidence.and_then(|c| c.f0_cents).or(pitch),
                timing_eligible: targets.timing_active(),
                pitch_eligible: targets.pitch_active(),
            }
        }).collect())
    }
}
