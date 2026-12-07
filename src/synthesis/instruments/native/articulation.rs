use super::{Result, score::Note};
use super::super::articulation::{self, Vocabularies};

pub(super) fn encode(vocabulary: &Vocabularies, notes: &mut [Note]) -> Result<()> {
    let supported = vocabulary.supported();
    for note in notes {
        for name in &note.articulations {
            if name != "Arco" && !articulation::ids(name)?.is_empty() && !supported.contains(name) {
                return Err(format!("Instrument does not support articulation: {name}"));
            }
        }
        note.encoded_articulations = articulation::features(
            &note.articulations, &vocabulary.auxiliary, Vocabularies::AUXILIARY_CHANNELS,
        )?.try_into().map_err(|_| "Invalid auxiliary articulation width")?;
    }
    Ok(())
}
