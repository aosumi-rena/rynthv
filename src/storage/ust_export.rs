use crate::model::{GroupRef, Project, QUARTER, Track};
use std::{fmt::Write, path::Path};

fn inline(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

pub fn encode_group_ust(
    project: &Project,
    track: &Track,
    reference: &GroupRef,
) -> Result<String, String> {
    if track.is_instrumental()
        || track.is_instrument()
        || !track.references().any(|r| r.id == reference.id)
    {
        return Err("Select a vocal note group".into());
    }
    let group = project
        .group(&reference.group_id)
        .ok_or("Note group is unavailable")?;
    let mut notes: Vec<_> = group
        .notes
        .iter()
        .filter_map(|n| {
            let (start, end) = reference.note_range(n)?;
            Some((start, end, n))
        })
        .collect();
    notes.sort_by_key(|row| row.0);
    let Some(&(first, _, _)) = notes.first() else {
        return Err("The group contains no notes".into());
    };
    let origin = first.min(reference.blick_absolute_begin);
    let tick = |t: i64| {
        ((i128::from(t) - i128::from(origin)) * 480 + i128::from(QUARTER / 2)) / i128::from(QUARTER)
    };
    let mut output = String::new();
    let mut tempo = project.time.bpm_at(origin);
    write!(output, "[#VERSION]\r\nUST Version2.0\r\nCharset=UTF-8\r\n[#SETTING]\r\nTempo={tempo}\r\nTracks=1\r\nProjectName={}\r\nMode2=True\r\n", inline(&group.name)).unwrap();
    let mut index = 0;
    let mut event = |start, end, lyric: &str, pitch| {
        let length = tick(end) - tick(start);
        if length <= 0 {
            return;
        }
        write!(
            output,
            "[#{index:04}]\r\nLength={length}\r\nLyric={}\r\nNoteNum={pitch}\r\n",
            inline(lyric)
        )
        .unwrap();
        let bpm = project.time.bpm_at(start);
        if bpm != tempo {
            write!(output, "Tempo={bpm}\r\n").unwrap();
            tempo = bpm;
        }
        index += 1;
    };
    let mut cursor = origin;
    for (start, end, note) in notes {
        if start < cursor {
            return Err("UST cannot represent overlapping notes".into());
        }
        let pitch = note.pitch.saturating_add(reference.pitch_offset);
        if !(0..=127).contains(&pitch) {
            return Err("Note is outside the UST pitch range".into());
        }
        let start_index = project.time.tempo.partition_point(|t| t.position <= cursor);
        for t in project.time.tempo[start_index..]
            .iter()
            .map(|t| t.position)
            .take_while(|&t| t < start)
        {
            event(cursor, t, "R", 60);
            cursor = t;
        }
        event(cursor, start, "R", 60);
        if tick(start) == tick(end) {
            return Err("A note is shorter than one UST tick".into());
        }
        event(start, end, &note.lyrics, pitch);
        cursor = end;
    }
    output.push_str("[#TRACKEND]\r\n");
    Ok(output)
}

pub fn export_group_ust(
    path: &Path,
    project: &Project,
    track: &Track,
    reference: &GroupRef,
) -> Result<(), String> {
    crate::storage::atomic_write(
        path,
        encode_group_ust(project, track, reference)?.as_bytes(),
    )
}
