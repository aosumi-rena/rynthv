use super::{LyricFrontend, NoteInput, Phone, ResolvedNote};
use crate::{
    model::Language,
    synthesis::{
        advanced_dictionary::{self, DictionaryModel, Sound, prosody::Mark},
        plan::OwnerInput,
        score::ScorePhone,
        voice::{PreparedTree, Result, VoiceError},
    },
};
use std::collections::{BTreeMap, BTreeSet};

fn tag(language: Language) -> &'static str {
    match language {
        Language::Japanese => "ja",
        Language::Mandarin => "zh",
        Language::English => "en",
        Language::Cantonese => "yue",
        Language::Spanish => "es",
        Language::Korean => "ko",
        Language::German => "de",
        Language::French => "fr",
        Language::Portuguese => "pt",
        Language::Italian => "it",
    }
}

fn inventory(
    frontend: &LyricFrontend,
    tree: &PreparedTree,
    model: &DictionaryModel,
    preferred: Language,
    available: &[Language],
) -> Result<Vec<Sound>> {
    let hints: BTreeMap<_, _> = model
        .hints()
        .map(|(lang, set, symbol, ipa)| ((lang, set, symbol), ipa))
        .collect();
    let mut sounds = Vec::new();
    for lang in std::iter::once(preferred).filter(|l| available.contains(l))
        .chain(available.iter().copied().filter(|l| *l != preferred)) {
        let table = tree.declared_phones(lang.id())?;
        if table.is_empty() {
            continue;
        }
        let mut seen = BTreeSet::new();
        let raw = table.iter().map(|s| (s.as_str(), Some(s.clone()), None));
        let resources = frontend.catalog.for_language(lang).map(|entry| {
            (
                entry.symbol.as_str(),
                tree.model_phone_token(lang.id(), &entry.symbol, &entry.xsampa)
                    .ok(),
                Some(entry),
            )
        });
        for (symbol, token, entry) in resources.chain(raw) {
            let Some(token) = token else {
                continue;
            };
            if seen.contains(symbol) {
                continue;
            }
            let Ok(resolved) = tree.resolve_phone(lang.id(), &token) else {
                continue;
            };
            if resolved.used_silence_fallback
                || matches!(resolved.source_class, None | Some("silence" | "breath"))
            {
                continue;
            }
            let class = resolved.source_class.unwrap_or_default();
            let system = entry.is_some() && frontend.catalog.uses_system_symbols();
            let legacy = !frontend.catalog.uses_system_symbols()
                || resolved.selected_phone_set.ends_with("-phones");
            let mut tags = vec![tag(lang), lang.id()];
            if lang == Language::Portuguese {
                tags.extend(["pt-br", "pt_BR"]);
            }
            let find_hint = |name: &str| {
                tags.iter()
                    .find_map(|t| hints.get(&(*t, name, symbol)).copied())
                    .map(<[String]>::to_vec)
            };
            let trusted = entry
                .filter(|_| system)
                .and_then(|e| super::xsampa::transcribe(&e.xsampa, class));
            let mapped = resolved
                .local_stored_index
                .and_then(|_| super::xsampa::transcribe(resolved.unified_symbol, class));
            let specific = find_hint(resolved.selected_phone_set);
            let named = if system {
                find_hint("synthv-system")
            } else if legacy {
                find_hint(lang.phone_set()).or_else(|| {
                    find_hint(if lang == Language::English {
                        "synthv-arpabet"
                    } else {
                        "synthv-legacy"
                    })
                })
            } else {
                None
            };
            let native = (legacy && !system && lang.phone_set().ends_with("-xsampa"))
                .then(|| super::xsampa::transcribe(symbol, class))
                .flatten();
            let ipa = trusted
                .or(specific)
                .or(named)
                .or(mapped)
                .or(native)
                .unwrap_or_default();
            seen.insert(symbol);
            sounds.push(Sound {
                language: lang.id().into(),
                symbol: symbol.to_owned(),
                ipa,
                vowel: matches!(class, "vowel" | "diphthong"),
                token,
                xsampa: false,
            });
        }
    }
    Ok(sounds)
}

#[derive(Clone, Default)]
pub(super) struct Plan {
    pub row: Option<ResolvedNote>,
    pub fallback: bool,
    pub manual: bool,
}

pub(super) fn plan(
    notes: &[&NoteInput], languages: &mut [Language], routes: &[Option<&str>],
    input: &OwnerInput, frontend: &LyricFrontend, tree: &PreparedTree,
    family: crate::synthesis::voice::VoiceFamily, european: bool,
) -> Vec<Plan> {
    use std::collections::HashMap;
    let mut rows = vec![Plan::default(); notes.len()];
    let mut models = HashMap::new();
    let mut words = HashMap::new();
    let mut inventories = HashMap::new();
    let group_model = input.voice.group_advanced_language();
    let attached = input.voice.dictionary.as_ref();
    if !routes.iter().any(Option::is_some) && (group_model.is_none() || attached.is_none()) { return rows; }
    let available = Language::ALL.into_iter().filter(|&lang| frontend.supports_language(lang) && tree.declared_phones(lang.id()).is_ok_and(|table| !table.is_empty())).collect::<Vec<_>>();
    let catalog = attached.and_then(|_| advanced_dictionary::current_catalog().ok());
    let group_dictionary = attached.and_then(|dictionary| {
        let id = group_model?;
        let resource = catalog.as_ref()?.get(id)?;
        (resource.supports(family, &available) && resource.matches_dictionary(dictionary))
            .then_some(dictionary)
    });
    for (index, note) in notes.iter().enumerate() {
        let id = routes[index].or_else(|| super::dictionary_entry(note, group_dictionary).and(group_model));
        let Some(id) = id else { continue };
        let text = super::special::spelling(&note.lyrics);
        let preferred = languages[index];
        if !note.phonemes.trim().is_empty() || super::special::direct(text).is_some() || text.is_empty() { continue; }
        if super::special::marker(text).is_some() {
            if index > 0 && routes[index-1] == Some(id) { languages[index] = languages[index-1]; }
            continue;
        }
        let result = (|| -> std::result::Result<Option<Vec<Vec<Phone>>>, String> {
            let model = models.entry(id).or_insert_with(|| advanced_dictionary::registered(id)).as_ref().map_err(Clone::clone)?;
            if !model.info().compatibility.supports(&available) {
                return Err(format!("Missing required source languages: {}", model.info().compatibility.missing(&available).collect::<Vec<_>>().join(", ")));
            }
            let dictionary = group_dictionary.filter(|d| catalog.as_ref()
                .and_then(|c| c.get(id)).is_some_and(|resource| resource.matches_dictionary(d)));
            if let Some(d) = dictionary && d.entries.contains_key(note.lyrics.trim()) {
                if !available.contains(&d.language) {
                    return Err(format!("当前声库不支持{}", d.language.label()));
                }
                languages[index] = d.language;
                rows[index].manual = true;
                return Ok(None);
            }
            let (reading, singing) = crate::model::advanced_note_options(&note.attributes, id, text);
            let reading = reading.or_else(|| dictionary.and_then(|d| d.readings.get(text).map(String::as_str)));
            let singing = singing.unwrap_or_else(|| input.voice.auto_pronunciation_adjustments
                || dictionary.is_some_and(|d| d.apply_suggested_singing));
            let display_xsampa = frontend.xsampa(note.attributes.get("phoneset").and_then(|v| v.as_str()) == Some("xsampa"));
            let picked = words.entry((id, preferred, text, reading, singing, display_xsampa)).or_insert_with(|| {
                let Some(units) = model.reading_for(text, reading)? else { return Ok(None) };
                let sounds = inventories.entry((id, preferred)).or_insert_with(|| inventory(frontend, tree, model, preferred, &available))
                    .as_ref().map_err(ToString::to_string)?;
                select_word(model, &units, singing, sounds, frontend, tree, display_xsampa).map(Some)
            });
            if matches!(picked, Ok(None)) {
                if let Some(lang) = model.target_language().filter(|&l| l != preferred
                    && available.contains(&l)
                    && frontend.resolve_for_model(l, text, european, tree).is_ok()) {
                    languages[index] = lang;
                }
            }
            picked.clone()
        })();
        rows[index].row = match result {
            Ok(None) => { rows[index].fallback = !rows[index].manual; None },
            Ok(Some(syllables)) => {
                let mut row=ResolvedNote::new(preferred, Ok(Vec::new())).map(Phone::Stock);
                row.syllables=syllables;
                Some(row)
            }
            Err(error) => Some(ResolvedNote::new(preferred, Err(VoiceError::new(error))).map(Phone::Stock)),
        };
    }
    rows
}

fn select_word(
    model: &DictionaryModel, units: &[advanced_dictionary::Syllable], singing: bool, sounds: &[Sound],
    frontend: &LyricFrontend, tree: &PreparedTree, display_xsampa: bool,
) -> std::result::Result<Vec<Vec<Phone>>,String> {
    let mut syllables = Vec::new();
    for syllable in units {
        let (tokens, adjust, nucleus) = model.select(syllable, sounds)?;
        let mut targets = model.targets(
            frontend.dictionary_voice.as_deref(),
            syllable,
            singing,
        );
        if let Some(curve) = &mut targets.contour {
            let exact_vowel = nucleus.len() == 1
                && sounds[tokens[nucleus.start]].ipa.as_slice() == &syllable.ipa[syllable.nucleus..=syllable.nucleus];
            let exact_cv = exact_vowel && nucleus == (1..2) && tokens.len() == 2
                && sounds[tokens[0]].ipa.as_slice() == &syllable.ipa[..syllable.nucleus];
            curve.match_rendered(exact_vowel, exact_cv);
        }
        let count = tokens.len();
        let voiced = nucleus
            .clone()
            .find(|&i| sounds[tokens[i]].vowel)
            .map(|start| {
                let stop = (start..nucleus.end)
                    .find(|&i| !sounds[tokens[i]].vowel)
                    .unwrap_or(nucleus.end);
                (start, stop)
            });
        let phones = tokens
            .into_iter()
            .enumerate()
            .map(|(index, which)| {
                let sound = &sounds[which];
                let display = if display_xsampa {
                    let lang = Language::parse(&sound.language).ok_or("Invalid selected phone language")?;
                    if let Some(entry) = frontend.catalog.system(lang, &sound.symbol) {
                        entry.xsampa.clone()
                    } else {
                        tree.resolve_phone_alphabet(&sound.language, &sound.token, sound.xsampa)
                            .map_err(|e|e.to_string())?.unified_symbol.to_owned()
                    }
                } else { sound.symbol.clone() };
                Ok::<_, String>(Phone::Selected(Box::new(ScorePhone {
                    separator: false,
                    xsampa: sound.xsampa,
                    language: sound.language.clone(),
                    token: sound.token.clone(),
                    display_token: Some(display),
                    vocoder_token: Some(sound.symbol.clone()),
                    onset_offset_seconds: None,
                    dictionary: Some(Mark {
                        index,
                        count,
                        adjust,
                        nucleus: nucleus.start,
                        nucleus_end: nucleus.end,
                        voiced,
                        targets,
                    }),
                })))
            })
            .collect::<std::result::Result<Vec<_>,_>>()?;
        syllables.push(phones);
    }
    Ok(syllables)
}
