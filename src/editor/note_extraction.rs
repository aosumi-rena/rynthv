use super::Editor;
use crate::model::{EntityId, Track};
use rynthv::audio_analysis::{ExtractedScore, note_group};

impl Editor {
    pub fn insert_extracted_notes(
        &mut self,
        target: Option<EntityId>,
        name: &str,
        score: ExtractedScore,
    ) -> Result<(), String> {
        let (group, reference) = note_group(&self.project, target, name, score)?;
        let index = match target {
            Some(id) => self
                .project
                .tracks
                .iter()
                .position(|track| track.id == id)
                .ok_or("Track no longer exists")?,
            None => self.project.tracks.len(),
        };
        self.begin(crate::i18n::t("Extract Notes from Audio"));
        if index == self.project.tracks.len() {
            let mut voice = Track::new(index);
            voice.name = name.into();
            voice.disp_color = self.project.next_track_color();
            self.project.tracks.push(voice);
        }
        let track = &mut self.project.tracks[index];
        let selection = (track.id, reference.id);
        track.groups.push(reference);
        self.project.library.push(group);
        self.selected_groups.clear();
        self.selected_groups.insert(selection);
        self.select_reference(selection.0, selection.1);
        self.finish();
        Ok(())
    }
}
