use crate::{
    model::{Project, Track},
    synthesis::{plan::OwnerId, render_cache::PublishedOwner, score::PhoneSource},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    ops::Range,
};

pub(super) fn duration(track: u64, owners: &[PublishedOwner]) -> f64 {
    owners
        .iter()
        .filter(|o| o.controls.track_id == track)
        .map(|o| {
            o.audio
                .end_seconds()
                .min(o.coverage.sample_end.0 as f64 / o.coverage.sample_rate as f64)
        })
        .fold(0., f64::max)
}

pub(super) struct ExpectedNote {
    reference: u64,
    note: u64,
    time: Range<f64>,
    continuation: bool,
}

pub(super) fn expected(project: &Project, track: &Track) -> Vec<ExpectedNote> {
    let mut result = Vec::new();
    for r in track.visible_references().filter(|r| !r.mute) {
        let Some(group) = project.group(&r.group_id) else {
            continue;
        };
        for n in &group.notes {
            if n.attributes.get("muted").and_then(|v| v.as_bool()) == Some(true) {
                continue;
            }
            let Some((a, b)) = r.note_range(n) else {
                continue;
            };
            let end = project.time.seconds_at(b);
            if end > 0. {
                result.push(ExpectedNote {
                    reference: r.id,
                    note: n.id,
                    time: project.time.seconds_at(a).max(0.)..end,
                    continuation: matches!(n.lyrics.trim(), "+" | "-"),
                });
            }
        }
    }
    result
}

struct Phone<'a> {
    time: Range<i64>,
    token: &'a str,
    source: Option<(OwnerId, PhoneSource)>,
}

fn tick(seconds: f64) -> Result<i64, String> {
    let tick = (10_000_000. * seconds).round();
    if !(0.0..i64::MAX as f64).contains(&tick) {
        return Err("Phoneme timing exceeds the .lab timestamp range".into());
    }
    Ok(tick as i64)
}

pub(super) fn render(
    track: u64,
    owners: &[PublishedOwner],
    solo: &BTreeSet<u64>,
    seconds: f64,
    notes: &[ExpectedNote],
) -> Result<String, String> {
    let end = tick(seconds)?;
    let mut events = Vec::new();
    let mut sourced = BTreeSet::new();
    let mut voiced = BTreeMap::<u64, Vec<(Range<f64>, bool)>>::new();
    let mut audible = false;
    for owner in owners {
        let c = &owner.controls;
        if c.track_id != track
            || c.reference_muted
            || (!solo.is_empty() && !solo.contains(&track))
            || c.mixer.get("mute").and_then(|x| x.as_bool()) == Some(true)
        {
            continue;
        }
        let range = owner.coverage;
        if range.sample_rate == 0 || range.sample_start.0 > range.sample_end.0 {
            return Err("Invalid vocal render coverage for phoneme timing export".into());
        }
        let left = owner
            .audio
            .start_seconds()
            .max(0.)
            .max(range.sample_start.0 as f64 / range.sample_rate as f64);
        let right = seconds
            .min(owner.audio.end_seconds())
            .min(range.sample_end.0 as f64 / range.sample_rate as f64);
        if left >= right {
            continue;
        }
        audible = true;
        let phones = &owner.visuals.phonemes.0;
        if phones.is_empty() {
            return Err("The vocal render has no phoneme timing data. Render the track again before exporting labels.".into());
        }
        for phone in phones.iter() {
            if !phone.start_seconds.is_finite()
                || !phone.end_seconds.is_finite()
                || phone.start_seconds > phone.end_seconds
            {
                return Err("Invalid rendered phoneme timing".into());
            }
            if phone.start_seconds >= right || phone.end_seconds <= left {
                continue;
            }
            if let Some(e) = &phone.error {
                return Err(format!(
                    "Cannot export a phoneme with a pronunciation error: {e}"
                ));
            }
            let token = phone.token.as_str();
            if token.is_empty() || token.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err("Phoneme labels must be nonempty and contain no whitespace or control characters".into());
            }
            let span = left.max(phone.start_seconds)..right.min(phone.end_seconds);
            let time = tick(span.start)?..tick(span.end)?;
            if time.is_empty() {
                continue;
            }
            let reference = owner.owner.0;
            if let Some(id) = phone.source {
                sourced.insert((reference, id.note_id));
            }
            if token != "sil" {
                voiced
                    .entry(reference)
                    .or_default()
                    .push((span, phone.source.is_none()));
                events.push(Phone {
                    time,
                    token,
                    source: phone.source.map(|id| (owner.owner.reference(), id)),
                });
            }
        }
    }
    if !audible {
        return Err("No rendered vocal audio is available for phoneme timing export".into());
    }
    let accounted = |n: &ExpectedNote| {
        sourced.contains(&(n.reference, n.note))
            || voiced.get(&n.reference).is_some_and(|spans| {
                spans.iter().any(|(t, unassigned)| {
                    (*unassigned || n.continuation) && n.time.start < t.end && t.start < n.time.end
                })
            })
    };
    if notes.is_empty() || !notes.iter().all(accounted) {
        return Err("The vocal render has incomplete phoneme timing data. Render the track again before exporting labels.".into());
    }
    events.sort_by_key(|p| (p.time.start, p.time.end));
    let mut timeline = events.into_iter().peekable();
    let mut text = String::new();
    let mut cursor = 0;
    while let Some(mut p) = timeline.next() {
        while let Some(next) = timeline.next_if(|n| {
            p.source.is_some()
                && p.source == n.source
                && p.token == n.token
                && n.time.start <= p.time.end
        }) {
            p.time.end = p.time.end.max(next.time.end);
        }
        if p.time.start < cursor {
            return Err("Overlapping vocal groups cannot share one .lab phoneme sequence. Move overlapping groups to separate tracks before exporting labels.".into());
        }
        if cursor < p.time.start {
            writeln!(text, "{cursor} {} sil", p.time.start).unwrap();
        }
        writeln!(text, "{} {} {}", p.time.start, p.time.end, p.token).unwrap();
        cursor = p.time.end;
    }
    if cursor < end {
        writeln!(text, "{cursor} {end} sil").unwrap();
    }
    Ok(text)
}
