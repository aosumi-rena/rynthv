use super::Extra;

pub fn advanced_note_options<'a>(
    attributes: &'a Extra,
    model: &str,
    word: &str,
) -> (Option<&'a str>, Option<bool>) {
    let detail = attributes
        .get("advancedDictionaryPronunciation")
        .filter(|v| v["model"].as_str() == Some(model) && v["word"].as_str() == Some(word));
    let reading = detail.and_then(|v| v["reading"].as_str());
    let singing = attributes.get("advancedDictionarySinging").and_then(|v| v.as_bool())
        .or_else(|| detail.and_then(|v| v["singing"].as_bool()));
    (reading, singing)
}
