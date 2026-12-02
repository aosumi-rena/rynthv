use super::{Editor, tracks::renew_group};
use crate::model::{EntityId, GroupRef};
use std::collections::BTreeSet;

impl Editor {
    pub fn is_shared_group(&self, reference: &GroupRef) -> bool {
        self.project.tracks.iter().flat_map(|track| track.references())
            .filter(|other| other.group_id == reference.group_id).nth(1).is_some()
    }

    fn unlink_targets(&self) -> Vec<(EntityId, EntityId)> {
        let selected = if self.group_focus {
            self.selected_groups.clone()
        } else {
            self.reference.map(|id| BTreeSet::from([(self.track, id)])).unwrap_or_default()
        };
        selected.into_iter().filter(|(track, reference)| {
            self.project.tracks.iter().find(|t| t.id == *track)
                .and_then(|t| t.groups.iter().find(|r| r.id == *reference))
                .is_some_and(|r| self.is_shared_group(r))
        }).collect()
    }

    pub fn can_unlink_groups(&self) -> bool {
        !self.is_editing() && !self.unlink_targets().is_empty()
    }

    pub fn unlink_groups(&mut self) {
        let targets = self.unlink_targets();
        self.unlink_references(&targets);
    }

    pub fn unlink_references(&mut self, targets: &[(EntityId, EntityId)]) {
        if self.is_editing() || targets.is_empty() { return; }
        self.begin("解除组链接");
        for &(track, reference) in targets {
            let Some(original) = self.project.tracks.iter().find(|t|t.id == track)
                .and_then(|t|t.groups.iter().find(|r|r.id == reference))
                .and_then(|r|self.project.group(&r.group_id)) else { continue; };
            let mut group = original.clone();
            renew_group(&mut group);
            if self.track == track && self.reference == Some(reference) {
                self.selected = original.notes.iter().zip(&group.notes)
                    .filter(|(note,_)|self.selected.contains(&note.id))
                    .map(|(_,note)|note.id).collect();
            }
            let target = self.project.tracks.iter_mut().find(|t|t.id == track).unwrap()
                .groups.iter_mut().find(|r|r.id == reference).unwrap();
            target.group_id = group.uuid.clone();
            self.project.library.push(group);
        }
        self.finish();
    }
}
