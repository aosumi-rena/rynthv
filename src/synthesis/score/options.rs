use serde_json::Value;

use crate::{
    model::{Extra, Language, NoteMode, NotePerformance, database_language, pitch::PitchControl},
    synthesis::{
        plan::{NoteInput, OwnerInput},
        voice::{Result, VoiceError, VoiceFamily},
    },
};

pub(super) fn validate_owner(input: &OwnerInput, family: VoiceFamily) -> Result<()> {
    for control in &input.pitch_controls {
        let valid = match control {
            PitchControl::Curve(curve) => curve.valid(),
            PitchControl::Point(point) => point.valid(),
            PitchControl::Unsupported(_) => true,
        };
        if !valid { return Err(VoiceError::new("Invalid pitch control")); }
    }
    for (label, values) in [
        ("instance", &input.voice.instance_options),
        ("track default", &input.voice.track_default_options),
    ] {
        for (key, value) in values {
            let supported = match key.as_str() {
                "isInstrumental" => value.as_bool() == Some(false),
                "dictionary" | "advancedDictionary" => value.is_string(),
                "voice" => {
                    validate_voice(value, label, family,input.experiments.settings.active(input.experiments.settings.dds_controls))?;
                    true
                }
                "takes" => {
                    super::retakes::validate_instance(value)?;
                    true
                }
                "pitchTakes" | "timbreTakes" => super::retakes::neutral_legacy(value),
                _ => true,
            };
            if !supported {
                return unsupported(format!("{label} option {key}"));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_note(note: &NoteInput, family: VoiceFamily) -> Result<()> {
    validate_performance(
        NotePerformance::from_parts(&note.musical_type, &note.attributes)
            .map_err(VoiceError::new)?,
        family,
    )?;
    for (key, value) in &note.attributes {
        let supported = match key.as_str() {
            "muted" => value.is_boolean(),
            "evenSyllableDuration" => value.is_boolean(),
            "languageOverride" => value
                .as_str()
                .is_some_and(|id| id.is_empty() || Language::parse(id).is_some()),

            "phoneset" | "advancedDictionary" => value.is_string(),
            "advancedDictionaryPronunciation" => value.is_object(),
            "advancedDictionarySinging" => value.is_boolean(),

            name if crate::model::manual_pitch_default(name).is_some() =>
                value.is_null() || value.as_f64().is_some_and(|v| (v as f32).is_finite()),
            "phonemes" => value.as_array().is_some_and(|rows| rows.iter().all(|row|
                row.as_object().is_some_and(|fields| ["leftOffset", "position", "activity", "strength"].iter().all(|key|
                    fields.get(*key).is_none_or(|v| v.is_null() || v.as_f64().is_some_and(|v| (v as f32).is_finite())))))),
            _ => true,
        };
        if !supported {
            return unsupported(format!("note {} attribute {key}", note.id));
        }
    }
    for (key, value) in &note.extensions {
        let supported = match key.as_str() {
            "accent" => matches!(value.as_str(), Some("" | "1" | "2" | "3" | "4" | "5")),
            "rynthvBlendWeights" => value.is_object(),
            "detune" => value.as_f64().is_some_and(|v| (v as f32).is_finite()),

            "instantMode" => value.is_boolean(),
            "systemAttributes" => value.as_object().is_some_and(|fields| fields.iter().all(|(key,v)|
                crate::model::manual_pitch_default(key).is_none() || v.is_null() || v.as_f64().is_some_and(|n| (n as f32).is_finite()))),
            "pitchTakes" | "timbreTakes" => super::retakes::neutral_legacy(value),
            "takes" => {
                super::retakes::validate(value, family)?;
                true
            }
            _ => true,
        };
        if !supported {
            return unsupported(format!("note {} option {key}", note.id));
        }
    }
    Ok(())
}

pub(super) fn validate_performance(value: NotePerformance, family: VoiceFamily) -> Result<()> {
    value.validate().map_err(VoiceError::new)?;
    if family == VoiceFamily::Sv1 && (value.expression_x != 0.0 || value.expression_y != 0.0) {
        return Err(VoiceError::new("原生一代歌声暂不支持二维演绎参数。"));
    }
    if family == VoiceFamily::Sv1 && value.mode == NoteMode::Rap {
        return Err(VoiceError::new("原生一代歌声暂不支持说唱合成。"));
    }
    Ok(())
}

pub(super) fn language(input: &OwnerInput, default: Language) -> Result<Language> {
    let mut selected = default;
    for database in [&input.voice.track_default_database, &input.voice.database] {
        selected = database_language(database, selected).map_err(VoiceError::new)?;
        validate_phone_set(database.get("phonesetOverride"), selected)?;
    }
    Ok(selected)
}

pub(super) fn note_language(note: &NoteInput, inherited: Language) -> Result<Language> {
    let language = match note.attributes.get("languageOverride") {
        None => inherited,
        Some(Value::String(id)) if id.is_empty() => inherited,
        Some(Value::String(id)) => Language::parse(id)
            .ok_or_else(|| VoiceError::new(format!("音符 {} 的语言无效：{id}", note.id)))?,
        Some(_) => return unsupported(format!("note {} non-string language override", note.id)),
    };
    validate_phone_set(note.attributes.get("phoneset"), language)?;
    Ok(language)
}

fn validate_phone_set(value: Option<&Value>, language: Language) -> Result<()> {
    match value {
        None => Ok(()),
        Some(Value::String(id)) if id.is_empty() || id == "system" || id == "xsampa" || id == language.phoneme_alphabet() => Ok(()),
        Some(value) => Err(VoiceError::new(format!(
            "{}的音素集应为 {}，当前为 {value}",
            language.label(),
            language.phoneme_alphabet()
        ))),
    }
}

pub(super) fn muted(attributes: &Extra) -> Result<bool> {
    match attributes.get("muted") {
        None => Ok(false),
        Some(Value::Bool(muted)) => Ok(*muted),
        _ => unsupported("non-boolean note mute"),
    }
}

fn validate_voice(value: &Value, scope: &str, family: VoiceFamily,dds:bool) -> Result<()> {
    let Some(object) = value.as_object() else {
        return unsupported(format!("{scope} non-object voice"));
    };
    if family == VoiceFamily::Sv2 { crate::synthesis::unison::UnisonSettings::from_voice(Some(value))?; }
    for (key, value) in object {
        let supported = match key.as_str() {

            "paramLoudness" if family == VoiceFamily::Sv2 || dds => value.as_f64()
                .is_some_and(|v| v.is_finite() && (-24.0..=24.0).contains(&v)),
            "paramToneShift" if family==VoiceFamily::Sv2 || dds => value.as_f64()
                .is_some_and(|v|v.is_finite()&&v.abs()<=800.0),
            "paramTension"|"paramBreathiness"|"paramGender" if family==VoiceFamily::Sv2 || dds => value.as_f64()
                .is_some_and(|v|v.is_finite()&&(-2.0..=2.0).contains(&v)),
            name if crate::model::manual_pitch_default(name).is_some() =>
                value.is_null() || value.as_f64().is_some_and(|v| (v as f32).is_finite()),
            "transposeCents" | "transposeSemitones" => value.as_f64()
                .is_some_and(|v|v.is_finite() && v.abs()<=1_000_000.0),
            "consonantStrength"|"consonantDuration" if family==VoiceFamily::Sv2 => value.as_f64()
                .is_some_and(|v|v.is_finite() && (-1.0..=1.0).contains(&v)),
            "relaxedPronunciation" | "europeanPronunciation" if family == VoiceFamily::Sv2 =>
                matches!(value.as_str(), Some("default" | "true" | "false")),
            "paramLoudness" | "paramTension" | "paramBreathiness" | "paramGender"
            | "paramToneShift" => {
                value.as_f64() == Some(0.0)
            }
            _ => true,
        };
        if !supported {
            return unsupported(format!("{scope} voice.{key} = {value}"));
        }
    }
    Ok(())
}

fn unsupported<T>(feature: impl std::fmt::Display) -> Result<T> {
    Err(VoiceError::new(format!(
        "Synthesis does not yet support {feature}"
    )))
}
