use super::Extra;

pub fn advanced_note_options<'a>(
    attributes: &'a Extra,
    model: &str,
    word: &str,
) -> (Option<&'a str>, Option<bool>) {
    let Some(detail) = attributes
        .get("advancedDictionaryPronunciation")
        .filter(|v| v["model"].as_str() == Some(model) && v["word"].as_str() == Some(word))
    else {
        return (None, None);
    };
    (detail["reading"].as_str(), detail["singing"].as_bool())
}
