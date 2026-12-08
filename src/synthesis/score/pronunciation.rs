use super::LyricFrontend;
mod advanced;
mod xsampa;
pub(in crate::synthesis) use xsampa::transcribe as dictionary_transcription;
mod relaxed;
mod hyphens;
mod incremental;
pub(super) use incremental::Cache;
pub(super) mod special;
use crate::{
    model::{Language, PronunciationDictionary},
    synthesis::{
        plan::NoteInput,
        voice::{PreparedTree, Result, VoiceError},
    },
};

fn dictionary_entry<'a>(note: &NoteInput, dictionary: Option<&'a PronunciationDictionary>)
    -> Option<(Language, &'a str, bool)> {
    let word = note.lyrics.trim();
    if !note.phonemes.trim().is_empty() || special::direct(word).is_some() || special::marker(word).is_some() {
        return None;
    }
    let d = dictionary?;
    Some((d.language, d.entries.get(word)?.as_str(), d.xsampa_entries.contains(word)))
}

fn native_note_language(note: &NoteInput, group: Language, frontend: &LyricFrontend,
    dictionary: Option<&PronunciationDictionary>) -> Result<Language> {
    match dictionary_entry(note, dictionary) {
        Some((language, _, _)) => Ok(language),
        None => frontend.note_language(note, group),
    }
}

fn automatic(note: &NoteInput, language: Language, frontend: &LyricFrontend, european: bool,tree:&PreparedTree)
    -> Result<Vec<Vec<String>>> {
    if special::marker(&note.lyrics).is_some() {
        return Ok(vec![vec!["sil".into()]]);
    }
    frontend.resolve_for_model(language, special::spelling(&note.lyrics), european,tree).map_err(|error| {
            VoiceError::new(format!("音符 {} · {}：{error}", note.id, language.label()))
        })
}

#[derive(Clone,Debug,PartialEq)]
pub(super) enum Phone { Stock(String), Selected(Box<super::ScorePhone>) }
impl From<&str> for Phone { fn from(s:&str)->Self { Self::Stock(s.into()) } }

#[derive(Clone,Debug,PartialEq)]
pub(super) struct ResolvedNote<T=Phone> {
    pub language: Language,
    pub placeholder_language: Option<Language>,
    pub syllables: Vec<Vec<T>>,
    pub kind: u32,
    pub xsampa: bool,
    pub dictionary_alphabet:Option<bool>,
    pub dictionary_fallback: bool,
    pub error: Option<String>,
}
impl ResolvedNote<String> {
    fn new(language: Language, result: Result<Vec<Vec<String>>>) -> Self {
        match result {
            Ok(syllables) => Self {language, placeholder_language: None, syllables, kind: 0, xsampa:false,dictionary_alphabet:None, dictionary_fallback:false, error: None},
            Err(error) => Self {language, placeholder_language: None, syllables: vec![vec!["sil".into()]], kind: 1, xsampa:false,dictionary_alphabet:None, dictionary_fallback:false, error: Some(error.to_string())},
        }
    }
}

impl<T> ResolvedNote<T> {
    fn map<U>(self,mut map:impl FnMut(T)->U)->ResolvedNote<U> {
        ResolvedNote {language:self.language,placeholder_language:self.placeholder_language,
            syllables:self.syllables.into_iter().map(|v|v.into_iter().map(&mut map).collect()).collect(),
            kind:self.kind,xsampa:self.xsampa,dictionary_alphabet:self.dictionary_alphabet,dictionary_fallback:self.dictionary_fallback,error:self.error}
    }
}
fn finish<T>(note: &NoteInput, syllables: Vec<Vec<T>>) -> Vec<Vec<T>> {
    if note
        .attributes
        .get("evenSyllableDuration")
        .and_then(serde_json::Value::as_bool)
        == Some(false)
    {
        vec![syllables.into_iter().flatten().collect()]
    } else {
        syllables
    }
}

pub(super) fn resolve_owner(notes: &[&NoteInput], inherited: Language,
    input: &crate::synthesis::plan::OwnerInput, frontend: &LyricFrontend,
    tree: &PreparedTree, family: crate::synthesis::voice::VoiceFamily)
    -> Result<Vec<ResolvedNote>> {
    if frontend.incremental && input.voice.dictionary.as_ref().is_none_or(|d| d.target_model().is_none())
        && notes.iter().all(|n| input.voice.advanced_language(&n.attributes).is_none()) {incremental::resolve(notes,inherited,input,frontend,tree,family)}
    else {resolve_uncached(notes,inherited,input,frontend,tree,family)}
}

fn resolve_uncached(notes: &[&NoteInput], inherited: Language,
    input: &crate::synthesis::plan::OwnerInput, frontend: &LyricFrontend,
    tree: &PreparedTree, family: crate::synthesis::voice::VoiceFamily)
    -> Result<Vec<ResolvedNote>> {
    let setting = |key, default| match input.voice.instance_options.get("voice")
        .and_then(|voice| voice.get(key)).and_then(serde_json::Value::as_str) {
        Some("true") => true, Some("false") => false, _ => default,
    };
    let enabled = setting("relaxedPronunciation", inherited == Language::English)
        && family == crate::synthesis::voice::VoiceFamily::Sv2;
    let european = setting("europeanPronunciation", false);
    let requested = super::options::language(input, frontend.default_language())?;
    let native_dictionary = input.voice.native_dictionary(requested);
    let routes = notes.iter().map(|n| input.voice.advanced_language(&n.attributes)).collect::<Vec<_>>();
    let resolved_languages:Vec<_> = notes.iter().zip(&routes).map(|(note, route)| native_note_language(note, requested,
        frontend, native_dictionary.filter(|_| route.is_none()))).collect();
    let mut languages:Vec<_>=resolved_languages.iter().map(|language|language.as_ref().copied().unwrap_or(inherited)).collect();
    let mut plan = advanced::plan(notes, &mut languages, &routes, input, frontend, tree, family, european);
    let mut joined = Vec::with_capacity(notes.len());
    let mut begin = 0;
    while begin < notes.len() {
        let mut end = begin + 1;
        while end < notes.len() && routes[end] == routes[begin] && plan[end].row.is_none() && plan[begin].row.is_none() {
            end += 1;
        }
        joined.extend(hyphens::join(&notes[begin..end], &languages[begin..end]));
        begin = end;
    }
    let notes=joined.iter().collect::<Vec<_>>();
    let mut output = Vec::with_capacity(notes.len());
    let mut start = 0;
    while start < notes.len() {
        let language = languages[start];
        if plan[start].row.is_some() {
            output.push(ResolvedNote::new(language, Ok(Vec::new())));
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < notes.len() && languages[end] == language && routes[end] == routes[start] && plan[end].row.is_none()
            && notes[end-1].onset.0.checked_add(notes[end-1].duration) == Some(notes[end].onset.0) {
            end += 1;
        }
        let block = &notes[start..end];
        if enabled && language == Language::English {
            let automatic = block.iter().map(|note| {
                if let Some(phones) = special::direct(&note.lyrics) {
                    split_syllables(phones, language, tree, frontend, note.attributes.get("phoneset").and_then(serde_json::Value::as_str)==Some("xsampa"))
                } else { automatic(note, language, frontend, european,tree) }
            }).collect::<Vec<_>>();
            let mut words = block.iter().zip(&automatic).map(|(note, syllables)| relaxed::Word {
                lyrics: note.lyrics.trim().to_lowercase(),
                beats: note.duration as f64 / crate::model::QUARTER as f64,
                syllables: syllables.as_ref().cloned().unwrap_or_else(|_| vec![vec!["sil".into()]]),
            }).collect::<Vec<_>>();
            relaxed::apply(&mut words, tree,frontend)?;
            for ((_note, word), original) in block.iter().zip(words).zip(automatic) {
                let syllables = original.map(|_| word.syllables);
                output.push(ResolvedNote::new(language, syllables));
            }
        } else {
            for note in block {

                let result = match special::direct(&note.lyrics) {
                    Some(phones) => split_syllables(phones, language, tree, frontend, note.attributes.get("phoneset").and_then(serde_json::Value::as_str)==Some("xsampa")),
                    None => automatic(note, language, frontend, european,tree),
                };
                output.push(ResolvedNote::new(language, result));
            }
            if matches!(language,Language::French|Language::Portuguese) {

                let indexes:Vec<_>=(start..end).filter(|&i|output[i].error.is_none()
                    && special::marker(&notes[i].lyrics).is_none()
                    && special::direct(&notes[i].lyrics).is_none()).collect();
                let lyrics:Vec<_>=indexes.iter().map(|&i|notes[i].lyrics.as_str()).collect();
                let mut words:Vec<_>=indexes.iter().map(|&i|output[i].syllables.clone()).collect();
                frontend.link_european_words(language,&lyrics,&mut words)?;
                for (index,syllables) in indexes.into_iter().zip(words) {output[index].syllables=syllables;}
            }
        }
        start = end;
    }
    for (i,(row,note)) in output.iter_mut().zip(&notes).enumerate() {
        if plan[i].row.is_some() { continue; }
        if row.error.is_none() && special::direct(&note.lyrics).is_none() {
            let normalized=row.syllables.iter().map(|syllable|syllable.iter().map(|token| {
                frontend.model_token(row.language,token,tree)
            }).collect::<Result<Vec<_>>>()).collect::<Result<Vec<_>>>();
            *row=ResolvedNote::new(row.language,normalized);
        }
        row.xsampa=frontend.xsampa(note.attributes.get("phoneset").and_then(serde_json::Value::as_str)==Some("xsampa"));
        let dictionary = if plan[i].manual { input.voice.dictionary.as_ref() }
            else { native_dictionary.filter(|_| routes[i].is_none()) };
        if let Some((language, phones, xsampa)) = dictionary_entry(note, dictionary) {
            let xsampa=frontend.xsampa(xsampa);
            *row=ResolvedNote::new(language,split_syllables(phones,language,tree,frontend,xsampa));
            row.xsampa=xsampa;
            row.dictionary_alphabet=Some(xsampa);
        }
    }
    let mut output = output.into_iter().zip(&mut plan).map(|(row, p)| {
        p.row.take().unwrap_or_else(|| {
            let mut row = row.map(Phone::Stock);
            row.dictionary_fallback = p.fallback;
            row
        })
    }).collect::<Vec<_>>();
    special::distribute(&notes, &mut output, tree, frontend, frontend.default_language())?;
    for (((note, row),language), route) in notes.iter().zip(&mut output).zip(resolved_languages).zip(routes) {

        if !note.phonemes.trim().is_empty() {
            let xsampa=frontend.xsampa(note.attributes.get("phoneset").and_then(serde_json::Value::as_str)==Some("xsampa"));
            *row=ResolvedNote::new(row.language,split_syllables(&note.phonemes,row.language,tree,frontend,xsampa)).map(Phone::Stock);
            row.xsampa=xsampa;
            special::validate(row,tree,frontend)?;
        }
        if route.is_none() && row.dictionary_alphabet.is_none() && let Err(error)=language {*row=ResolvedNote::new(inherited,Err(error)).map(Phone::Stock);}
        row.syllables = finish(note, std::mem::take(&mut row.syllables));
    }
    Ok(output)
}

fn split_syllables(
    phones: &str, language: Language, tree: &PreparedTree,
    frontend: &LyricFrontend, xsampa: bool,
) -> Result<Vec<Vec<String>>> {
    let xsampa=frontend.xsampa(xsampa);
    let tokens: Vec<String> = phones.split_whitespace().map(str::to_owned).collect();
    let normalize = |token: &str| frontend.input_token(language,token,xsampa,tree);
    let model_tokens=tokens.iter().map(|token|normalize(token)).collect::<Result<Vec<_>>>()?;
    let classes=model_tokens.iter().map(|token|frontend.phone_class(language,token,tree))
        .collect::<Result<Vec<_>>>()?;
    // Partition in the user's alphabet. Model aliases can spell a different sound.
    let nuclei=classes.iter().enumerate().filter_map(|(i,class)|
        matches!(class,Some("vowel"|"diphthong")).then_some(i)).collect::<Vec<_>>();
    let parts=if language==Language::English {
        super::lyrics::english::split(tokens,&classes)
    } else if !xsampa && matches!(language,Language::French|Language::German|Language::Portuguese|Language::Italian) {
        super::lyrics::european::split(tokens,&nuclei,language)
    } else {
        let mut parts=Vec::new();let mut start=0;
        for &end in nuclei.iter().take(nuclei.len().saturating_sub(1)) {
            parts.push(tokens[start..=end].to_vec());start=end+1;
        }
        parts.push(tokens[start..].to_vec());parts
    };
    parts.into_iter().map(|part|part.iter().map(|token|normalize(token)).collect()).collect()
}
