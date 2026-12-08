use super::{Result, score::Note};
use std::{
    cmp::Reverse,
    collections::{BTreeSet, BinaryHeap},
};

pub(super) fn assign(mut notes: Vec<Note>) -> Result<Vec<Vec<Note>>> {
    if notes.is_empty() {
        return Err("Instrument score has no notes".into());
    }
    if notes
        .iter()
        .any(|n| n.length == 0 || !n.pitch.is_finite() || n.start.checked_add(n.length).is_none())
    {
        return Err("Invalid instrument note".into());
    }
    notes.sort_by_key(|n| n.start);
    if notes
        .windows(2)
        .all(|pair| pair[0].start + pair[0].length <= pair[1].start)
    {
        return Ok(vec![notes]);
    }
    notes.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then_with(|| a.pitch.total_cmp(&b.pitch))
            .then(a.id.cmp(&b.id))
    });
    let mut voices: Vec<Vec<Note>> = Vec::new();
    let mut free = BTreeSet::new();
    let mut busy = BinaryHeap::<Reverse<(usize, usize)>>::new();
    for note in notes {
        while busy
            .peek()
            .is_some_and(|Reverse((end, _))| *end <= note.start)
        {
            let Reverse((_, index)) = busy.pop().unwrap();
            free.insert(index);
        }
        let available = free
            .iter()
            .filter_map(|&index| voices[index].last().map(|last| (index, last)))
            .min_by(|(ai, a), (bi, b)| {
                (a.pitch - note.pitch)
                    .abs()
                    .total_cmp(&(b.pitch - note.pitch).abs())
                    .then_with(|| (b.start + b.length).cmp(&(a.start + a.length)))
                    .then(ai.cmp(bi))
            })
            .map(|(index, _)| index);
        let index = available.unwrap_or_else(|| {
            voices.push(Vec::new());
            voices.len() - 1
        });
        free.remove(&index);
        busy.push(Reverse((note.start + note.length, index)));
        voices[index].push(note);
    }
    for voice in &mut voices {
        for i in 0..voice.len() {
            voice[i].linked_before =
                i > 0 && voice[i - 1].start + voice[i - 1].length == voice[i].start;
            voice[i].linked_after =
                i + 1 < voice.len() && voice[i].start + voice[i].length == voice[i + 1].start;
        }
    }
    Ok(voices)
}
