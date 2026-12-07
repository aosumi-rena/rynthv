mod group;
pub use group::note_group;
mod a2s_model;
pub mod alignment;
mod note_extract;

pub use note_extract::{
    ExtractLanguage, ExtractNotesOptions, ExtractedNote, ExtractedScore, extract_notes_from_audio,
};
