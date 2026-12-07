mod evaluator;
use crate::model::{
    Automation, Group, Note, PitchControl, PitchCurve, PitchPoint, Project, QUARTER, TakeSet,
    TimeAxis,
};
use evaluator::ReferencePitch;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const SV1_VERSION_MAX: i32 = 179;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sv1MigrationOptions {
    pub convert_manual_mode: bool,
    pub convert_manual_pitch: bool,
    pub convert_pitch_deviation: bool,
    pub reset_ai_retakes: bool,
    pub remap_tension: bool,
    pub reset_phoneme_strength: bool,
}

impl Default for Sv1MigrationOptions {
    fn default() -> Self {
        Self {
            convert_manual_mode: true,
            convert_manual_pitch: true,
            convert_pitch_deviation: true,
            reset_ai_retakes: true,
            remap_tension: true,
            reset_phoneme_strength: true,
        }
    }
}

pub fn apply_sv1_migration(
    project: &mut Project,
    source_version: i32,
    options: Sv1MigrationOptions,
) {
    if source_version > SV1_VERSION_MAX {
        return;
    }
    let global_manual = source_version < 120
        || project
            .extra
            .get("instantModeEnabled")
            .and_then(Value::as_bool)
            == Some(false);
    if options.convert_manual_mode {
        project.extra.remove("instantModeEnabled");
    }
    let mut instances = BTreeMap::new();
    for track in &mut project.tracks {
        for r in &track.groups {
            instances.entry(r.group_id.clone()).or_insert_with(|| {
                ReferencePitch::for_ref(r, Some((&track.main_ref, &track.main_group)))
            });
        }
        if options.reset_ai_retakes {
            for reference in std::iter::once(&mut track.main_ref).chain(&mut track.groups) {
                reference.extra.remove("pitchTakes");
                reference.extra.remove("timbreTakes");
            }
        }
        let context = ReferencePitch::for_ref(&track.main_ref, None);
        convert(
            &mut track.main_group,
            &project.time,
            &context,
            global_manual,
            options,
        );
    }
    for group in &mut project.library {
        if let Some(context) = instances.get(&group.uuid) {
            convert(group, &project.time, context, global_manual, options);
        }
    }
}

fn manual(note: &Note, fallback: bool) -> bool {
    note.lyrics != "br"
        && !note
            .extra
            .get("instantMode")
            .and_then(Value::as_bool)
            .unwrap_or(!fallback)
}

fn convert(
    group: &mut Group,
    time: &TimeAxis,
    context: &ReferencePitch,
    default_manual: bool,
    options: Sv1MigrationOptions,
) {
    if options.convert_manual_pitch || options.convert_pitch_deviation {
        convert_controls(group, time, context, default_manual, options);
    }
    if options.remap_tension
        && let Some(tension) = group.parameters.get_mut("tension")
    {
        for (_, amount) in &mut tension.points {
            *amount *= if *amount <= 0. { 0.8 } else { 0.5 };
        }
    }
    if options.reset_ai_retakes {
        group.extra.remove("pitchTakes");
        group.extra.remove("timbreTakes");
    }
    for n in &mut group.notes {
        if options.convert_manual_mode {
            if default_manual || manual(n, false) {
                for key in ["expValueX", "expValueY"] {
                    n.attributes.insert(key.into(), Value::from(-1.));
                }
            }
            n.extra.remove("instantMode");
        }
        if options.reset_ai_retakes {
            n.extra.remove("pitchTakes");
            n.extra.remove("timbreTakes");
            n.extra
                .insert("takes".into(), TakeSet::default().to_value());
        }
        if options.reset_phoneme_strength {
            n.attributes.remove("strength");
            if let Some(values) = n
                .attributes
                .get_mut("phonemes")
                .and_then(Value::as_array_mut)
            {
                for row in values.iter_mut().filter_map(Value::as_object_mut) {
                    row.remove("strength");
                }
            }
        }
    }
}

type Span = (i64, i64);

fn union(mut events: Vec<Span>) -> Vec<Span> {
    events.sort_unstable();
    let mut out = Vec::<Span>::new();
    for (left, right) in events {
        if right <= left {
            continue;
        }
        if let Some(last) = out.last_mut().filter(|last| last.1 >= left) {
            last.1 = last.1.max(right);
        } else {
            out.push((left, right));
        }
    }
    out
}

fn contains(sorted: &[Span], tick: i64) -> bool {
    sorted
        .get(sorted.partition_point(|&(_, end)| end < tick))
        .is_some_and(|&(start, _)| start <= tick)
}

fn curve_regions(delta: &Automation, manual: &[Span], group: &Group) -> Vec<Span> {
    let changes = union(
        delta
            .points
            .windows(2)
            .filter(|p| p[0].1.abs() > 1. || p[1].1.abs() > 1.)
            .map(|p| (p[0].0, p[1].0))
            .collect(),
    );
    let mut boundaries = BTreeSet::new();
    for note in group.notes.iter().filter(|n| n.lyrics != "br") {
        boundaries.insert(note.onset);
        if let Some(end) = note.onset.checked_add(note.duration) {
            boundaries.insert(end);
        }
    }
    for &(a, b) in manual {
        boundaries.extend([a, b]);
    }
    let mut spans = Vec::new();
    for (a, b) in changes {
        let mut left = a;
        for right in boundaries
            .range((std::ops::Bound::Excluded(a), std::ops::Bound::Excluded(b)))
            .copied()
            .chain([b])
        {
            let i = manual.partition_point(|&(_, end)| end <= left);
            if manual.get(i).is_none_or(|&(start, _)| start >= right) {
                spans.push((left, right));
            }
            left = right;
        }
    }
    spans
}

fn reduce(points: &[(i64, f64)]) -> Vec<PitchControl> {
    let Some(last) = points.len().checked_sub(1) else {
        return Vec::new();
    };
    let mut retained = BTreeSet::from([0, last]);
    let mut ranges = vec![(0, last)];
    while let Some((first, last)) = ranges.pop() {
        let (x, p) = points[first];
        let (y, q) = points[last];
        let dt = (i128::from(y) - i128::from(x)) as f64;
        let mut largest = 0.1;
        let mut pivot = None;
        for (i, &(time, value)) in points.iter().enumerate().take(last).skip(first + 1) {
            let t = (i128::from(time) - i128::from(x)) as f64 / dt;
            let error = (p + t * (q - p) - value).abs();
            if error > largest {
                largest = error;
                pivot = Some(i);
            }
        }
        if let Some(i) = pivot {
            retained.insert(i);
            ranges.extend([(first, i), (i, last)]);
        }
    }
    retained
        .into_iter()
        .map(|i| PitchControl::Point(PitchPoint::new(points[i].0, points[i].1)))
        .collect()
}

fn clear_converted(delta: &mut Automation, ranges: Vec<Span>) {
    if delta.points.is_empty() {
        return;
    }
    let ranges = union(ranges);
    let mut untouched: BTreeMap<_, _> = delta
        .points
        .iter()
        .copied()
        .filter(|&(tick, _)| !contains(&ranges, tick))
        .collect();
    for (start, end) in ranges {
        for (edge, outside) in [(start, start.checked_sub(1)), (end, end.checked_add(1))] {
            if let Some(tick) = outside {
                let value = f64::from(delta.sample(tick, 0.));
                if value != 0. {
                    untouched.entry(tick).or_insert(value);
                }
            }
            untouched.insert(edge, 0.);
        }
    }
    delta.points = untouched.into_iter().collect();
}

fn convert_controls(
    group: &mut Group,
    time: &TimeAxis,
    context: &ReferencePitch,
    global_manual: bool,
    options: Sv1MigrationOptions,
) {
    let note_regions = if options.convert_manual_pitch {
        union(
            group
                .notes
                .iter()
                .filter(|n| !n.muted() && manual(n, global_manual))
                .filter_map(|n| Some((n.onset, n.onset.checked_add(n.duration)?)))
                .collect(),
        )
    } else {
        Vec::new()
    };
    let delta = group.parameters.get("pitchDelta");
    let deviation = delta
        .filter(|_| options.convert_pitch_deviation)
        .map(|d| curve_regions(d, &note_regions, group))
        .unwrap_or_default();
    if note_regions.is_empty() && deviation.is_empty() {
        return;
    }
    let music = context.contour(group, time);
    let sample = |tick| {
        context
            .sample(&music, group, tick)
            .map(|pitch| (tick, pitch))
    };
    let grid = |(from, to): Span| (from..to).step_by((QUARTER / 64) as usize);
    let mut additions = Vec::new();
    let mut converted = Vec::new();
    for span in note_regions {
        let values = grid(span).filter_map(sample).collect::<Vec<_>>();
        if !values.is_empty() {
            converted.push(span);
            additions.extend(reduce(&values));
        }
    }
    for (from, to) in deviation {
        let mut times = grid((from, to)).collect::<BTreeSet<_>>();
        if let Some(d) = delta {
            let a = d.points.partition_point(|p| p.0 <= from);
            let b = d.points.partition_point(|p| p.0 < to);
            times.extend(d.points[a..b].iter().map(|p| p.0));
        }
        let values: Vec<_> = times.into_iter().filter_map(sample).collect();
        if values.len() < 2 {
            continue;
        }
        let origin = values[0].0;
        let mean = values.iter().map(|p| p.1).sum::<f64>() / values.len() as f64;
        let curve = PitchCurve {
            pos: origin,
            pitch: mean,
            id: (uuid::Uuid::new_v4().as_u128() as u64).to_string(),
            points: values
                .into_iter()
                .map(|(at, p)| (at - origin, p - mean))
                .collect(),
            extra: Default::default(),
        };
        if curve.valid() {
            converted.push((from, to));
            additions.push(PitchControl::Curve(curve));
        }
    }
    if !additions.is_empty() {
        group.pitch_controls.extend(additions);
        group.pitch_controls.sort_by_key(|c| match c {
            PitchControl::Point(p) => p.pos,
            PitchControl::Curve(p) => p.pos,
            PitchControl::Unsupported(_) => i64::MAX,
        });
        if let Some(d) = group.parameters.get_mut("pitchDelta") {
            clear_converted(d, converted);
        }
    }
}
