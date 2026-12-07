use crate::model::{EntityId, Note, QUARTER};
use std::collections::{BTreeMap, BTreeSet};

pub const MIN_OVERLAPLESS_DURATION: i64 = QUARTER / 16;

#[derive(Clone, Copy)]
pub struct Neighbor {
    id: EntityId,
    pitch: i32,
    first: i64,
    last: i64,
}

impl From<&Note> for Neighbor {
    fn from(note: &Note) -> Self {
        Self {
            id: note.id,
            pitch: note.pitch,
            first: note.onset,
            last: note.onset.saturating_add(note.duration),
        }
    }
}

impl Neighbor {
    fn minimum(self) -> i64 {
        self.last
            .saturating_sub(self.first)
            .clamp(0, MIN_OVERLAPLESS_DURATION)
    }

    fn meets(self, pitch: i32, independent_keys: bool) -> bool {
        !independent_keys || self.pitch == pitch
    }
}

fn leave_room(
    notes: &mut [Note],
    neighbors: &[Neighbor],
    edited: &[Neighbor],
    towards_end: bool,
    independent_keys: bool,
) {
    let originals: BTreeMap<_, _> = neighbors.iter().map(|note| (note.id, *note)).collect();
    let mut order = edited.to_vec();
    order.sort_unstable_by_key(|note| (note.first, note.last));
    for note in notes {
        let Some(original) = originals.get(&note.id) else {
            continue;
        };
        let mut best = (original.first, original.first);
        let mut cursor = original.first;
        let mut consider = |first: i64, last: i64| {
            let size = last.saturating_sub(first);
            let longest = best.1.saturating_sub(best.0);
            if size > longest || (towards_end && size == longest) {
                best = (first, last);
            }
        };
        for edit in &order {
            if edit.first >= original.last {
                break;
            }
            if edit.id == original.id
                || edit.last <= cursor
                || !original.meets(edit.pitch, independent_keys)
            {
                continue;
            }
            if edit.first > cursor {
                consider(cursor, edit.first);
            }
            cursor = edit.last.min(original.last);
        }
        consider(cursor, original.last);
        let minimum = original.minimum();
        if best.1 - best.0 < minimum {
            if towards_end {
                best = (original.last - minimum, original.last);
            } else {
                best = (original.first, original.first + minimum);
            }
        }
        note.onset = best.0;
        note.duration = best.1 - best.0;
    }
}

pub fn resolve_move(
    notes: &mut [Note],
    neighbors: &[Neighbor],
    selected: &[Note],
    delta: i64,
    independent_keys: bool,
) {
    let ids: BTreeSet<_> = selected.iter().map(|note| note.id).collect();
    let mut edits: Vec<_> = notes
        .iter()
        .filter(|n| ids.contains(&n.id))
        .map(Neighbor::from)
        .collect();
    if delta == 0
        && edits.iter().all(|edit| {
            selected
                .iter()
                .any(|n| n.id == edit.id && n.pitch == edit.pitch && n.onset == edit.first)
        })
    {
        leave_room(notes, neighbors, &[], false, independent_keys);
        return;
    }
    // Moving across a note only affects it when the drop would cover its last playable piece.
    let mut forbidden = Vec::new();
    for edit in &edits {
        for other in neighbors
            .iter()
            .filter(|n| n.meets(edit.pitch, independent_keys))
        {
            let reserve = other.minimum();
            let begin = (other.last - reserve).saturating_sub(edit.last);
            let end = (other.first + reserve).saturating_sub(edit.first);
            if begin < end {
                forbidden.push((begin, end));
            }
        }
    }
    forbidden.sort_unstable();
    let mut blocked: Option<(i64, i64)> = None;
    let mut correction = 0;
    for (start, end) in forbidden {
        if let Some((a, b)) = blocked {
            if start < b {
                blocked = Some((a, b.max(end)));
                continue;
            }
            if a < 0 && b > 0 {
                break;
            }
        }
        if start >= 0 {
            break;
        }
        blocked = Some((start, end));
    }
    if let Some((a, b)) = blocked {
        if a < 0 && b > 0 {
            correction = if delta > 0 || (delta == 0 && a.unsigned_abs() <= b.unsigned_abs()) {
                a
            } else {
                b
            };
        }
    }
    if correction != 0 {
        for note in notes.iter_mut().filter(|n| ids.contains(&n.id)) {
            note.onset = note.onset.saturating_add(correction);
        }
        for edit in &mut edits {
            edit.first = edit.first.saturating_add(correction);
            edit.last = edit.last.saturating_add(correction);
        }
    }
    leave_room(notes, neighbors, &edits, delta >= 0, independent_keys);
}

pub fn resolve_resize(
    notes: &mut [Note],
    neighbors: &[Neighbor],
    selected: &[Note],
    left: bool,
    min_len: i64,
    independent_keys: bool,
) {
    let mut edits = Vec::new();
    let originals: BTreeMap<_, _> = selected
        .iter()
        .map(|note| (note.id, Neighbor::from(note)))
        .collect();
    for note in notes.iter_mut() {
        let Some(original) = originals.get(&note.id) else {
            continue;
        };
        let latest = Neighbor::from(&*note);
        let minimum = min_len.max(1);
        if left {
            let latest_start = original.last.saturating_sub(minimum);
            let boundary = neighbors
                .iter()
                .filter(|n| n.meets(note.pitch, independent_keys) && n.first < original.first)
                .map(|n| n.first + n.minimum())
                .max()
                .unwrap_or(i64::MIN);
            note.onset = latest.first.max(boundary).min(latest_start);
            note.duration = original.last.saturating_sub(note.onset);
        } else {
            let earliest_end = original.first.saturating_add(minimum);
            let boundary = neighbors
                .iter()
                .filter(|n| {
                    n.meets(note.pitch, independent_keys)
                        && (n.first, n.id) > (original.first, original.id)
                })
                .map(|n| n.last - n.minimum())
                .min()
                .unwrap_or(i64::MAX);
            note.onset = original.first;
            note.duration = latest
                .last
                .min(boundary)
                .max(earliest_end)
                .saturating_sub(note.onset);
        }
        edits.push(Neighbor::from(&*note));
    }
    leave_room(notes, neighbors, &edits, !left, independent_keys);
}

pub fn resolve_create(
    notes: &mut [Note],
    neighbors: &[Neighbor],
    id: EntityId,
    min_len: i64,
    independent_keys: bool,
) {
    let Some(note) = notes.iter_mut().find(|n| n.id == id) else {
        return;
    };
    let requested = Neighbor::from(&*note);
    let minimum = min_len.max(1);
    let mut first = requested.first;
    let mut end = requested.last.max(first.saturating_add(minimum));
    for other in neighbors
        .iter()
        .filter(|n| n.meets(note.pitch, independent_keys))
    {
        if other.first < requested.first && requested.first < other.last {
            first = first.max(other.first + other.minimum());
        }
    }
    if let Some(next) = neighbors
        .iter()
        .filter(|n| n.meets(note.pitch, independent_keys) && n.first >= requested.first)
        .min_by_key(|n| (n.first, n.last))
    {
        let limit = if next.first == requested.first {
            next.last - next.minimum()
        } else {
            next.first
        };
        end = end.min(limit);
        first = first.min(end.saturating_sub(minimum));
    }
    note.onset = first;
    note.duration = end.saturating_sub(first).max(minimum);
    let edit = Neighbor::from(&*note);
    leave_room(notes, neighbors, &[edit], true, independent_keys);
}
