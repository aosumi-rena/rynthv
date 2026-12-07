use super::{Editor, clipboard::curves::shift_control, tracks::renew_group};
use crate::model::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

struct Clip<'a> {
    reference: &'a GroupRef,
    source: &'a Group,
    start: i64,
    end: i64,
}

impl<'a> Clip<'a> {
    fn read(project: &'a Project, reference: &'a GroupRef) -> Option<Self> {
        let source = project.group(&reference.group_id)?;
        let start = reference.blick_absolute_begin;
        let end = if reference.blick_absolute_end < 0 {
            source
                .notes
                .iter()
                .filter_map(|n| reference.note_range(n))
                .map(|(_, end)| end)
                .max()?
        } else {
            reference.blick_absolute_end
        };
        (end > start).then_some(Self {
            reference,
            source,
            start,
            end,
        })
    }

    fn with_origin(&self, start: i64, end: i64, transpose: bool) -> Option<(GroupRef, Group)> {
        let mut reference = self.reference.clone();
        let mut group = self.source.clone();
        let shift = reference.blick_offset.checked_sub(start)?;
        let semitones = if transpose { reference.pitch_offset } else { 0 };
        for note in &mut group.notes {
            note.onset = note.onset.checked_add(shift)?;
            note.pitch = note.pitch.checked_add(semitones)?;
            if !(0..=127).contains(&note.pitch) {
                return None;
            }
        }
        for curve in group
            .parameters
            .values_mut()
            .chain(group.vocal_modes.values_mut())
        {
            translate_curve(curve, shift)?;
        }
        if let Some(curve) = &mut reference.system_pitch_delta {
            translate_curve(Arc::make_mut(curve), shift)?;
        }
        if shift != 0 || semitones != 0 {
            for control in &mut group.pitch_controls {
                shift_control(control, shift, semitones, false).ok()?;
            }
        }
        reference.blick_offset = start;
        reference.blick_absolute_begin = start;
        reference.blick_absolute_end = end;
        reference.pitch_offset -= semitones;
        Some((reference, group))
    }
}

fn translate_curve(curve: &mut Automation, shift: i64) -> Option<()> {
    for (time, _) in &mut curve.points {
        *time = time.checked_add(shift)?;
    }
    Some(())
}

fn combine_curves(
    existing: &mut BTreeMap<String, Automation>,
    incoming: BTreeMap<String, Automation>,
) -> Option<()> {
    for (key, mut addition) in incoming {
        let Some(curve) = existing.get_mut(&key) else {
            existing.insert(key, addition);
            continue;
        };
        if curve.mode != addition.mode || curve.extra != addition.extra {
            return None;
        }
        curve.points.append(&mut addition.points);
        curve.points.sort_by_key(|point| point.0);
        if curve
            .points
            .windows(2)
            .any(|pair| pair[0].0 == pair[1].0 && pair[0].1 != pair[1].1)
        {
            return None;
        }
        curve.points.dedup();
    }
    Some(())
}

impl Editor {
    pub fn reference_by_id(&self, id: EntityId) -> Option<(&Track, &GroupRef)> {
        self.project.tracks.iter().find_map(|track| {
            Some((
                track,
                track.references().find(|reference| reference.id == id)?,
            ))
        })
    }

    pub fn is_editable_group(&self, id: EntityId) -> bool {
        self.reference_by_id(id).is_some_and(|(track, r)| {
            !track.is_instrumental()
                && track.visible_references().any(|item| item.id == id)
                && self.project.group(&r.group_id).is_some()
        })
    }

    pub fn group_targets(&self, track: EntityId, id: EntityId) -> Vec<EntityId> {
        match self.selected_groups.contains(&(track, id)) {
            true => self.selected_groups.iter().map(|entry| entry.1).collect(),
            false => vec![id],
        }
    }

    fn beat_limits(&self, at: i64) -> (i64, i64) {
        let time = &self.project.time;
        let (bar, downbeat) = time.bar_at(at);
        let width = (4 * QUARTER / i64::from(time.meter_at(bar).denominator.max(1))).max(1);
        let offset = at.saturating_sub(downbeat).rem_euclid(width);
        let floor = at.saturating_sub(offset);
        (
            floor,
            if offset == 0 {
                at
            } else {
                floor.saturating_add(width)
            },
        )
    }

    fn clip_envelope(&self, track: &Track, clips: &[Clip<'_>]) -> Option<(i64, i64)> {
        let first = clips.first()?;
        let last = clips.last()?;
        let begin = self.beat_limits(first.start).0;
        let end = self.beat_limits(last.end).1;
        for other in track.visible_references() {
            if clips.iter().any(|c| c.reference.id == other.id) {
                continue;
            }
            if let Some(other) = Clip::read(&self.project, other) {
                if other.start < end && other.end > begin {
                    return None;
                }
            }
        }
        Some((begin, end))
    }

    fn split_location(&self, id: EntityId, at: i64) -> Option<(i64, i64, i64)> {
        let (track, reference) = self.reference_by_id(id)?;
        if !self.is_editable_group(id) {
            return None;
        }
        let clip = Clip::read(&self.project, reference)?;
        if at <= clip.start || at >= clip.end {
            return None;
        }
        let (begin, end) = self.clip_envelope(track, std::slice::from_ref(&clip))?;
        let mut expanded = reference.clone();
        expanded.blick_absolute_begin = begin;
        expanded.blick_absolute_end = end;
        if clip
            .source
            .notes
            .iter()
            .any(|n| expanded.note_range(n) != reference.note_range(n))
        {
            return None;
        }
        let mut ranges: Vec<_> = clip
            .source
            .notes
            .iter()
            .filter_map(|n| reference.note_range(n))
            .collect();
        ranges.sort_unstable();
        let mut gaps = Vec::new();
        let mut occupied_until = None;
        for (onset, release) in ranges {
            if let Some(previous) = occupied_until {
                if onset >= previous {
                    gaps.push((previous, onset));
                }
            }
            occupied_until = Some(occupied_until.unwrap_or(release).max(release));
        }
        let nearest = gaps
            .into_iter()
            .filter_map(|(lo, hi)| {
                let first = self.beat_limits(lo).1;
                let last = self.beat_limits(hi).0;
                if first > last {
                    return None;
                }
                let (down, up) = self.beat_limits(at.clamp(first, last));
                [down, up]
                    .into_iter()
                    .filter(|&tick| tick >= first && tick <= last)
                    .min_by_key(|tick| (tick.abs_diff(at), *tick))
            })
            .min_by_key(|tick| (tick.abs_diff(at), *tick))?;
        Some((begin, nearest, end))
    }

    pub fn can_split_group(&self, id: EntityId, at: i64) -> bool {
        self.split_location(id, at).is_some()
    }

    pub fn selected_note_split(&self) -> Option<(EntityId, i64)> {
        let reference = self.active_ref()?;
        let group = self.group()?;
        let first_selected = group
            .notes
            .iter()
            .filter(|n| self.selected.contains(&n.id))
            .filter_map(|n| reference.note_range(n))
            .map(|span| span.0)
            .min()?;
        let (_, beat, _) = self.split_location(reference.id, first_selected)?;
        if beat > first_selected
            || group
                .notes
                .iter()
                .filter_map(|n| reference.note_range(n))
                .any(|(start, end)| start < first_selected && end > beat)
        {
            return None;
        }
        Some((reference.id, beat))
    }

    pub fn split_group(&mut self, id: EntityId, at: i64) {
        let Some((begin, cut, end)) = self.split_location(id, at) else {
            return;
        };
        let Some((track, source)) = self.reference_by_id(id) else {
            return;
        };
        let track_id = track.id;
        let Some(clip) = Clip::read(&self.project, source) else {
            return;
        };
        let mut pieces = Vec::new();
        for (left, right) in [(begin, cut), (cut, end)] {
            let Some((r, mut g)) = clip.with_origin(left, right, false) else {
                return;
            };
            let Some(local_cut) = cut.checked_sub(left) else {
                return;
            };
            g.notes.retain(|n| (n.onset < local_cut) == (left == begin));
            pieces.push((r, g));
        }
        self.replace_clips(track_id, &[id], pieces, "Split Group");
    }

    fn merged_clip(&self) -> Option<(EntityId, Vec<EntityId>, GroupRef, Group)> {
        let &(track_id, _) = self.selected_groups.first()?;
        if self.selected_groups.len() < 2
            || self.selected_groups.iter().any(|(t, _)| *t != track_id)
        {
            return None;
        }
        let track = self
            .project
            .tracks
            .iter()
            .find(|t| t.id == track_id && !t.is_instrumental())?;
        let mut clips = Vec::new();
        for (_, id) in &self.selected_groups {
            let r = track.visible_references().find(|r| r.id == *id)?;
            clips.push(Clip::read(&self.project, r)?);
        }
        clips.sort_by_key(|item| item.start);
        if clips.windows(2).any(|pair| pair[1].start < pair[0].end) {
            return None;
        }
        let (begin, end) = self.clip_envelope(track, &clips)?;
        let first = &clips[0];
        let (mut result, mut merged) = first.with_origin(begin, end, true)?;
        let ids = clips.iter().map(|clip| clip.reference.id).collect();
        for clip in &clips {
            let reference = clip.reference;
            if reference.extra != result.extra
                || reference.database != result.database
                || reference.mute != result.mute
                || clip.source.extra != merged.extra
                || reference
                    .system_pitch_delta
                    .as_ref()
                    .is_some_and(|c| !c.points.is_empty())
            {
                return None;
            }
            // A merge must not discard notes hidden by an existing reference.
            for note in &clip.source.notes {
                let start = reference.blick_offset.checked_add(note.onset)?;
                let stop = start.checked_add(note.duration)?;
                if reference.note_range(note) != Some((start, stop)) {
                    return None;
                }
            }
        }
        for clip in clips.iter().skip(1) {
            let (_, mut next) = clip.with_origin(begin, end, true)?;
            merged.notes.append(&mut next.notes);
            combine_curves(&mut merged.parameters, next.parameters)?;
            combine_curves(&mut merged.vocal_modes, next.vocal_modes)?;
            for control in next.pitch_controls {
                if !merged.pitch_controls.contains(&control) {
                    merged.pitch_controls.push(control)
                }
            }
        }
        merged.notes.sort_by_key(|n| (n.onset, n.pitch));
        result.blick_absolute_end = end;
        Some((track_id, ids, result, merged))
    }

    pub fn can_merge_groups(&self) -> bool {
        self.merged_clip().is_some()
    }

    pub fn merge_selected_groups(&mut self) {
        if let Some((track, ids, clip, data)) = self.merged_clip() {
            self.replace_clips(track, &ids, vec![(clip, data)], "Merge Groups");
        }
    }

    fn replace_clips(
        &mut self,
        track_id: EntityId,
        removed: &[EntityId],
        pieces: Vec<(GroupRef, Group)>,
        label: &str,
    ) {
        let Some(index) = self.project.tracks.iter().position(|t| t.id == track_id) else {
            return;
        };
        let remove: BTreeSet<_> = removed.iter().copied().collect();
        let previous = self.project.tracks[index]
            .references()
            .filter(|r| remove.contains(&r.id))
            .map(|r| r.group_id.clone())
            .collect::<Vec<_>>();
        self.begin(label);
        let track = &mut self.project.tracks[index];
        if remove.contains(&track.main_ref.id) {
            let empty = Group::new("main");
            let mut replacement = GroupRef::new(&empty, -1);
            replacement.database = track.main_ref.database.clone();
            replacement.extra = track.main_ref.extra.clone();
            replacement
                .extra
                .insert("takes".into(), TakeSet::default().to_value());
            track.main_ref = replacement;
            self.project
                .library
                .push(std::mem::replace(&mut track.main_group, empty));
        }
        let insertion = track
            .groups
            .iter()
            .position(|r| remove.contains(&r.id))
            .unwrap_or(track.groups.len());
        track.groups.retain(|r| !remove.contains(&r.id));
        let mut references = Vec::new();
        for (mut reference, mut group) in pieces {
            renew_group(&mut group);
            reference.group_id.clone_from(&group.uuid);
            reference.renew_identity();
            self.project.library.push(group);
            references.push(reference);
        }
        self.reference = references.first().map(|r| r.id);
        self.selected_groups = references.iter().map(|r| (track_id, r.id)).collect();
        track.groups.splice(insertion..insertion, references);
        self.remove_unreferenced_groups(&previous);
        self.selected.clear();
        self.track = track_id;
        self.group_focus = true;
        self.finish();
    }

    pub fn groups_muted(&self, ids: &[EntityId]) -> bool {
        !ids.is_empty()
            && ids
                .iter()
                .all(|&id| matches!(self.reference_by_id(id),Some((_,r)) if r.mute))
    }

    pub fn toggle_group_mute(&mut self, ids: &[EntityId]) {
        let selected: BTreeSet<_> = ids.iter().copied().collect();
        let mute = {
            let mut states = self
                .project
                .tracks
                .iter()
                .flat_map(|t| t.references())
                .filter(|r| selected.contains(&r.id))
                .map(|r| r.mute);
            let Some(first) = states.next() else { return };
            !(first && states.all(|state| state))
        };
        self.begin(if mute { "Mute Group" } else { "Unmute Group" });
        for t in &mut self.project.tracks {
            for r in std::iter::once(&mut t.main_ref).chain(t.groups.iter_mut()) {
                if selected.contains(&r.id) {
                    r.mute = mute
                }
            }
        }
        self.finish();
    }
}
