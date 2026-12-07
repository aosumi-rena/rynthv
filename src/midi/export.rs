use crate::model::{GroupRef, Note, Project, QUARTER, Track};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};
use std::path::Path;

const PPQ: u16 = 480;
type Event<'a> = TrackEventKind<'a>;

fn notes<'a>(
    project: &'a Project,
    track: &'a Track,
) -> impl Iterator<Item = (&'a GroupRef, &'a Note, i64, i64)> {
    track
        .references()
        .filter_map(|r| Some((r, project.group(&r.group_id)?)))
        .flat_map(|(r, group)| {
            group.notes.iter().filter_map(move |n| {
                let (start, end) = r.note_range(n)?;
                Some((r, n, start, end))
            })
        })
}

fn tick(position: i64, origin: i64) -> u64 {
    let relative = i128::from(position) - i128::from(origin);
    ((relative.max(0) * i128::from(PPQ) + i128::from(QUARTER / 2)) / i128::from(QUARTER)) as u64
}

fn sequence(mut events: Vec<(u64, u8, Event<'_>)>) -> Result<Vec<TrackEvent<'_>>, String> {
    events.sort_by_key(|&(at, order, _)| (at, order));
    let mut previous = 0;
    let mut result = Vec::with_capacity(events.len() + 1);
    for (at, _, kind) in events {
        let delta = at - previous;
        if delta > 0x0fff_ffff {
            return Err("MIDI event interval is too long".into());
        }
        result.push(TrackEvent {
            delta: (delta as u32).into(),
            kind,
        });
        previous = at;
    }
    result.push(TrackEvent {
        delta: 0.into(),
        kind: Event::Meta(MetaMessage::EndOfTrack),
    });
    Ok(result)
}

pub fn encode_project(project: &Project) -> Result<Vec<u8>, String> {
    let tracks: Vec<_> = project
        .tracks
        .iter()
        .filter(|t| !t.is_instrumental())
        .collect();
    let origin = tracks
        .iter()
        .flat_map(|t| notes(project, t).map(|(_, _, start, _)| start))
        .min()
        .unwrap_or(0)
        .min(0);
    let mut conductor = Vec::new();
    for (index, tempo) in project.time.tempo.iter().enumerate() {
        let us = (60_000_000.0 / tempo.bpm).round();
        if !(1.0..=16_777_215.0).contains(&us) {
            return Err("Tempo is outside MIDI range".into());
        }
        let at = if index == 0 {
            0
        } else {
            tick(tempo.position, origin)
        };
        conductor.push((at, 0, Event::Meta(MetaMessage::Tempo((us as u32).into()))));
    }
    for (index, meter) in project.time.meter.iter().enumerate() {
        if !(1..=255).contains(&meter.numerator) || !meter.denominator.is_power_of_two() {
            return Err("Time signature is outside MIDI range".into());
        }
        let at = if index == 0 {
            0
        } else {
            tick(project.time.bar_position(meter.index), origin)
        };
        let meta = MetaMessage::TimeSignature(
            meter.numerator as u8,
            meter.denominator.ilog2() as u8,
            24,
            8,
        );
        conductor.push((at, 1, Event::Meta(meta)));
    }
    let mut smf = Smf::new(Header::new(Format::Parallel, Timing::Metrical(PPQ.into())));
    smf.tracks.push(sequence(conductor)?);
    for (index, track) in tracks.into_iter().enumerate() {
        let channel = ((index % 15 + usize::from(index % 15 >= 9)) as u8).into();
        let mut events = vec![(
            0,
            0,
            Event::Meta(MetaMessage::TrackName(track.name.as_bytes())),
        )];
        for (reference, note, start, end) in notes(project, track) {
            let pitch = note.pitch.saturating_add(reference.pitch_offset);
            if !(0..128).contains(&pitch) {
                return Err("Note is outside MIDI pitch range".into());
            }
            let key = (pitch as u8).into();
            let vel = (note
                .extra
                .get("midiVelocity")
                .and_then(|v| v.as_u64())
                .unwrap_or(100)
                .clamp(1, 127) as u8)
                .into();
            let begin = tick(start, origin);
            if !note.lyrics.is_empty() {
                events.push((
                    begin,
                    2,
                    Event::Meta(MetaMessage::Lyric(note.lyrics.as_bytes())),
                ));
            }
            events.push((
                begin,
                3,
                Event::Midi {
                    channel,
                    message: MidiMessage::NoteOn { key, vel },
                },
            ));
            events.push((
                tick(end, origin).max(begin + 1),
                1,
                Event::Midi {
                    channel,
                    message: MidiMessage::NoteOff { key, vel: 0.into() },
                },
            ));
        }
        smf.tracks.push(sequence(events)?);
    }
    let mut bytes = Vec::new();
    smf.write_std(&mut bytes)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

pub fn export_project(path: &Path, project: &Project) -> Result<(), String> {
    crate::storage::atomic_write(path, &encode_project(project)?)
}
