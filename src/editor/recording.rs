use super::Editor;
use crate::model::{EntityId, Note, QUARTER, TimeAxis};
use std::collections::BTreeMap;

fn beat_edge(time: &TimeAxis, at: i64, upper: bool) -> i64 {
    let (bar, begin) = time.bar_at(at);
    let step = 4 * QUARTER / i64::from(time.meter_at(bar).denominator);
    let offset = at - begin;
    let beats = offset.div_euclid(step) + i64::from(upper && offset.rem_euclid(step) != 0);
    begin + beats * step
}

impl Editor {
    pub fn quantize_take(&self, notes: &mut [Note], simplicity: f32) -> Result<(), String> {
        if notes.is_empty() {
            return Ok(());
        }
        let mut bounds: Vec<_> = notes
            .iter()
            .flat_map(|n| [n.onset, n.onset + n.duration])
            .collect();
        bounds.sort_unstable();
        bounds.dedup();
        let mut intervals = Vec::with_capacity(bounds.len() + 1);
        let first = bounds[0];
        let last = *bounds.last().unwrap();
        intervals.push((first.saturating_sub(QUARTER), first));
        intervals.extend(bounds.windows(2).map(|w| (w[0], w[1])));
        intervals.push((last, last.saturating_add(QUARTER)));
        super::quantize::quantize_intervals(&mut intervals, 10_f32.powf(simplicity / 5.0))?;
        let adjusted: BTreeMap<_, _> = bounds
            .into_iter()
            .zip(intervals[1..].iter().map(|&(a, _)| a))
            .collect();
        for note in notes {
            let start = adjusted[&note.onset];
            note.duration = (adjusted[&(note.onset + note.duration)] - start).max(1);
            note.onset = start;
        }
        Ok(())
    }

    pub fn insert_recording(
        &mut self,
        track: EntityId,
        reference: Option<EntityId>,
        start: i64,
        end: i64,
        mut notes: Vec<Note>,
        overwrite: bool,
    ) -> Result<(), String> {
        if notes.is_empty() {
            return Ok(());
        }
        let owner = self
            .project
            .tracks
            .iter()
            .find(|t| t.id == track && !t.is_instrumental())
            .ok_or("The MIDI recording track is no longer available")?;
        let existing = match reference {
            Some(id) => {
                let r = owner
                    .references()
                    .find(|r| r.id == id)
                    .filter(|r| self.project.group(&r.group_id).is_some())
                    .ok_or("The MIDI recording group is no longer available")?;
                Some(r.clone())
            }
            None => None,
        };
        if self.is_editing() {
            return Err("Finish the current edit before recording notes".into());
        }
        let first = notes.iter().map(|n| n.onset).min().unwrap();
        let last = notes.iter().map(|n| n.onset + n.duration).max().unwrap();
        let left = beat_edge(&self.project.time, first, false);
        let right = beat_edge(&self.project.time, last, true);
        self.begin("Record MIDI");
        let (target, group_id, offset, transpose) = if let Some(r) = existing {
            let owner = self
                .project
                .tracks
                .iter_mut()
                .find(|t| t.id == track)
                .unwrap();
            let clip = std::iter::once(&mut owner.main_ref)
                .chain(&mut owner.groups)
                .find(|c| c.id == r.id)
                .unwrap();
            clip.blick_absolute_begin = clip.blick_absolute_begin.min(left);
            if clip.blick_absolute_end >= 0 {
                clip.blick_absolute_end = clip.blick_absolute_end.max(right);
            }
            (r.id, r.group_id, r.blick_offset, r.pitch_offset)
        } else {
            let target = self.insert_group(track, left, right - left);
            let clip = self.active_ref().unwrap();
            (
                target,
                clip.group_id.clone(),
                clip.blick_offset,
                clip.pitch_offset,
            )
        };
        self.track = track;
        self.reference = Some(target);
        self.track_focus = false;
        self.group_focus = false;
        self.selected_groups.clear();
        self.selected = notes.iter().map(|n| n.id).collect();
        for note in &mut notes {
            note.onset -= offset;
            note.pitch -= transpose;
        }
        let group = self.project.group_mut(&group_id).unwrap();
        if overwrite {
            let lo = start.min(first) - offset;
            let hi = end.max(last) - offset;
            group
                .notes
                .retain(|n| n.onset + n.duration <= lo || n.onset >= hi);
        }
        group.notes.append(&mut notes);
        group.notes.sort_by_key(|n| (n.onset, n.pitch));
        self.finish();
        Ok(())
    }
}
