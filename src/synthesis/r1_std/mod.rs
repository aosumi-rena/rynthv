pub(crate) mod pipeline;

pub(crate) fn bank_language(language: &str, phoneset: &str) -> Option<crate::model::Language> {
    use crate::model::Language::*;
    match (language, phoneset) {
        ("japanese", "romaji") => Some(Japanese),
        ("english", "arpabet") => Some(English),
        ("mandarin", "xsampa") => Some(Mandarin),
        ("spanish", "xsampa") => Some(Spanish),
        _ => None,
    }
}
