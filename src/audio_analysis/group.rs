use super::{ExtractLanguage, ExtractedScore};
use crate::model::{EntityId, Group, GroupRef, Note, Parameter, Project, QUARTER, TimeAxis};

fn beat_bound(time: &TimeAxis, tick: i64, upper: bool) -> i64 {
    let (bar, origin) = time.bar_at(tick);
    let beat = QUARTER * 4 / i64::from(time.meter_at(bar).denominator);
    let offset = tick - origin;
    let before = origin + offset.div_euclid(beat) * beat;
    if upper && before < tick {
        before + beat
    } else {
        before
    }
}

pub fn note_group(
    project: &Project,
    target: Option<EntityId>,
    name: &str,
    score: ExtractedScore,
) -> Result<(Group, GroupRef), String> {
    let time = &project.time;
    let mut group = Group::new(name);
    for item in score.notes {
        let left = time.position_at(item.onset_seconds);
        let right = time.position_at(item.onset_seconds + item.duration_seconds);
        if right <= left {
            continue;
        }
        let mut note = Note::new(left, right - left, item.midi_pitch);
        note.lyrics = item.lyric;
        if item.detune_cents != 0 {
            note.attributes
                .insert("detune".into(), item.detune_cents.into());
        }
        group.notes.push(note);
    }
    let first = group
        .notes
        .iter()
        .map(|n| n.onset)
        .min()
        .ok_or("No notes were detected.")?;
    let last = group
        .notes
        .iter()
        .map(|n| n.onset + n.duration)
        .max()
        .unwrap();
    let mut left = beat_bound(time, first, false);
    let mut right = beat_bound(time, last, true).max(0);
    if let Some(id) = target {
        let track = project
            .tracks
            .iter()
            .find(|t| t.id == id && !t.is_instrument() && !t.is_instrumental())
            .ok_or("The destination voice track is unavailable.")?;
        for reference in track.visible_references() {
            let bounds = if reference.id == track.main_ref.id {
                let mut intervals = track
                    .main_group
                    .notes
                    .iter()
                    .filter_map(|n| reference.note_range(n));
                intervals
                    .next()
                    .map(|r| intervals.fold(r, |(a, b), (c, d)| (a.min(c), b.max(d))))
            } else {
                Some((reference.blick_absolute_begin, reference.visible_end()))
            };
            if let Some((a, b)) = bounds {
                if a < last && first < b {
                    return Err(
                        "The destination already contains notes or a group in this range.".into(),
                    );
                }
                if b <= first && b > left {
                    left = beat_bound(time, b, true);
                }
                if a >= last && a < right {
                    right = beat_bound(time, a, false);
                }
            }
        }
    }
    if left > first || right < last || right < 0 {
        return Err("There is no room for this group on the destination track.".into());
    }
    for note in &mut group.notes {
        note.onset -= left;
    }
    for (seconds, cents) in score.pitch_curve_cents {
        let tick = time.position_at(seconds);
        if !(left..=right).contains(&tick) {
            continue;
        }
        let local = tick - left;
        let points = &mut group.automation_mut(&Parameter::Pitch).points;
        if points.last().is_none_or(|(t, _)| *t < local) {
            points.push((local, cents));
        }
    }
    let mut reference = GroupRef::new(&group, right);
    reference.blick_absolute_begin = left;
    reference.blick_offset = left;
    if score.detected_language != ExtractLanguage::Auto {
        let lang = score.detected_language.to_project_language();
        reference.database["language"] = lang.id().into();
        reference.database["phoneset"] = lang.phone_set().into();
    }
    Ok((group, reference))
}
