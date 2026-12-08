use crate::{
    app::App,
    model::{GroupRef, PitchControl, PitchPoint, QUARTER},
    synthesis::{
        plan::{GlobalBlick, OwnerId},
        rendered::VisualPiece,
    },
};

const VERTICAL_TOLERANCE: f64 = 0.2;
const HORIZONTAL_TOLERANCE: i64 = QUARTER / 32;
const COMPARISON_STEP: i64 = QUARTER / 512;
const EXCLUSION_TIME: i64 = QUARTER / 16;

const SAMPLE_BATCH: usize = 8192;
const MAX_DEPTH: usize = 24;

#[derive(Clone, Copy)]
struct Sample {
    time: i64,
    pitch: f64,
}

#[derive(Clone, Copy)]
struct Bounds {
    time: (i64, i64),
    pitch: (f64, f64),
    tolerance: f64,
}

impl Bounds {
    fn contains(self, point: Sample) -> bool {
        point.time >= self.time.0
            && point.time <= self.time.1
            && point.pitch >= self.pitch.0
            && point.pitch <= self.pitch.1
    }
}

pub(super) fn extract(
    app: &App,
    reference: &GroupRef,
    time: (i64, i64),
    pitch: (f64, f64),
) -> Vec<PitchPoint> {
    let mut result = Vec::new();
    if time.0 > time.1 || !pitch.0.is_finite() || !pitch.1.is_finite() || pitch.0 > pitch.1 {
        return result;
    }
    if app.editor.current_track().is_instrument() {
        let bounds = Bounds {time,pitch,tolerance:VERTICAL_TOLERANCE};
        let exclusions:Vec<_>=super::controls(app).iter().filter_map(exclusion).collect();
        instrument_collect(app,reference,(time.0.saturating_add(reference.blick_offset),time.1.saturating_add(reference.blick_offset)),bounds,&exclusions,None,&mut result);
        return result;
    }
    let owner = OwnerId::new(reference.id);
    let Some(group) = app.editor.project.group(&reference.group_id) else {
        return result;
    };
    if app.editor.active_ref() != Some(reference) {
        return result;
    }
    let (Some(left), Some(right)) = (
        time.0.checked_add(reference.blick_offset),
        time.1.checked_add(reference.blick_offset),
    ) else {
        return result;
    };

    let read_time = (
        left.saturating_sub(QUARTER)
            .max(reference.blick_absolute_begin),
        right.saturating_add(QUARTER).min(reference.visible_end()),
    );
    let bounds = Bounds { time, pitch, tolerance: VERTICAL_TOLERANCE };
    let exclusions: Vec<_> = super::controls(app).iter().filter_map(exclusion).collect();
    for piece in app.synthesis.visuals(owner).flat_map(|v|v.pieces()) {

        if !app.synthesis.planner.plan().requests.iter().any(|(id,request)|
            id.0==owner.0 && *piece.snapshot.input==*request.input
                && request.input.matches_project(&app.editor.project,app.editor.current_track(),reference,group)) {
            continue;
        }
        let interval = (
            read_time.0.max(piece.range.start),
            read_time.1.min(piece.range.end),
        );
        if interval.0 >= interval.1 {
            continue;
        }
        collect(piece, interval, bounds, &exclusions, &mut result);
    }
    result.sort_unstable_by_key(|point| point.pos);
    result.dedup_by(|right, left| right.pos == left.pos);
    result
}

fn exclusion(control: &PitchControl) -> Option<Bounds> {
    let (time, pitch) = match control {
        PitchControl::Point(point) if point.valid() => {
            ((point.pos, point.pos), (point.pitch, point.pitch))
        }
        PitchControl::Curve(curve) if curve.valid() => {
            let range = curve.range()?;
            let pitches = curve.absolute_points().fold(
                (f64::INFINITY, f64::NEG_INFINITY),
                |(low, high), (_, pitch)| (low.min(pitch), high.max(pitch)),
            );
            (range, pitches)
        }
        _ => return None,
    };
    Some(Bounds {
        tolerance: VERTICAL_TOLERANCE,
        time: (
            time.0.saturating_sub(EXCLUSION_TIME),
            time.1.saturating_add(EXCLUSION_TIME),
        ),
        pitch: (pitch.0 - 0.25, pitch.1 + 0.25),
    })
}

pub(crate) fn trace_selection(app: &App, tolerance: f64) -> Result<Option<Vec<PitchPoint>>, String> {
    let reference = app.editor.active_ref().ok_or("No active note group")?;
    let group = app.editor.group().ok_or("No active note group")?;
    if app.editor.current_track().is_instrument() {
        if let Some(error)=app.synthesis.instruments.errors.get(&reference.id) {return Err(error.clone());}
        let Some(output)=app.synthesis.instruments.outputs.get(&reference.id) else {return Ok(None)};
        let exclusions:Vec<_>=group.pitch_controls.iter().filter_map(exclusion).collect();
        let mut result=Vec::new();
        for note in group.notes.iter().filter(|n|app.editor.selected.contains(&n.id)&&!n.muted()) {
            let Some(interval)=reference.note_range(note) else {continue};
            if !output.voices.iter().any(|voice|voice.notes.contains(&note.id)&&voice.players.first().is_some_and(|curve|!curve.is_empty())) {return Ok(None);}
            let bounds=Bounds {time:(interval.0.saturating_sub(reference.blick_offset),interval.1.saturating_sub(reference.blick_offset)),pitch:(f64::NEG_INFINITY,f64::INFINITY),tolerance};
            instrument_collect(app,reference,interval,bounds,&exclusions,Some(note.id),&mut result);
        }
        result.sort_by(|a,b|a.pos.cmp(&b.pos).then_with(||a.pitch.total_cmp(&b.pitch)));
        result.dedup_by(|a,b|a.pos==b.pos&&a.pitch==b.pitch);
        return Ok(Some(result));
    }
    let owner = OwnerId::new(reference.id);
    let requests = &app.synthesis.planner.plan().requests;
    let mut pieces: Vec<_> = app.synthesis.visuals(owner).flat_map(|v| v.pieces()).collect();
    pieces.sort_unstable_by_key(|p| p.range.start);
    let exclusions: Vec<_> = group.pitch_controls.iter().filter_map(exclusion).collect();
    let mut intervals = Vec::new();
    for (id, request) in requests.iter().filter(|(id, _)| id.0 == owner.0) {
        if let Some((_,error)) = app.synthesis.failures.iter().find(|(failed, _)| failed == id) {
            return Err(error.clone());
        }
        if !request.input.matches_project(&app.editor.project, app.editor.current_track(), reference, group) {
            return Ok(None);
        }
    }
    for note in group.notes.iter().filter(|note| app.editor.selected.contains(&note.id) && !note.muted()) {
        let Some((left, right)) = reference.note_range(note) else { continue };
        let mut cursor = left;
        for &piece in pieces.iter().filter(|p| p.range.start < right && p.range.end > left) {
            if !requests.iter().any(|(id, r)| id.0 == owner.0
                && (std::sync::Arc::ptr_eq(&piece.snapshot.input, &r.input) || piece.snapshot.input == r.input)) {
                continue;
            }
            if piece.range.end <= cursor { continue; }
            if piece.range.start > cursor { return Ok(None); }
            let end = right.min(piece.range.end);
            let input = &piece.snapshot.input;
            let (start_seconds, end_seconds) = (input.tempo.seconds_at(GlobalBlick(cursor)), input.tempo.seconds_at(GlobalBlick(end)));
            if let Some(error) = piece.snapshot.data.phonemes.0.iter()
                .filter(|p| p.start_seconds < end_seconds && p.end_seconds > start_seconds)
                .find_map(|p| p.error.as_ref()) {
                return Err(error.to_string());
            }
            let bounds = Bounds {
                time: (cursor.saturating_sub(reference.blick_offset), end.saturating_sub(reference.blick_offset)),
                pitch: (f64::NEG_INFINITY, f64::INFINITY),
                tolerance,
            };
            intervals.push((piece,(cursor,end),bounds));
            cursor = end;
            if cursor >= right { break; }
        }
        if cursor < right { return Ok(None); }
    }
    let mut result = Vec::new();
    for (piece, interval, bounds) in intervals {
        collect(piece, interval, bounds, &exclusions, &mut result);
    }
    result.sort_unstable_by_key(|point| point.pos);
    result.dedup_by_key(|point| point.pos);
    Ok(Some(result))
}

fn collect(
    piece: &VisualPiece,
    interval: (i64, i64),
    bounds: Bounds,
    exclusions: &[Bounds],
    output: &mut Vec<PitchPoint>,
) {
    let input = &piece.snapshot.input;
    let track = &piece.snapshot.data.pitch;
    if !track.start_seconds.is_finite()
        || !track.frame_seconds.is_finite()
        || track.frame_seconds <= 0.0
    {
        return;
    }
    let frame_at = |position| {
        ((input.tempo.seconds_at(GlobalBlick(position)) - track.start_seconds)
            / track.frame_seconds)
            .ceil()
            .max(0.0) as usize
    };
    let from = frame_at(interval.0).saturating_sub(1);
    let to = frame_at(interval.1)
        .saturating_add(1)
        .min(track.values.len());
    let mut samples = Vec::with_capacity(SAMPLE_BATCH.min(to.saturating_sub(from)));
    for segment in &track.segments {

        for index in from.max(segment.start)..to.min(segment.end) {
            let seconds = track.start_seconds + index as f64 * track.frame_seconds;
            let position = input.tempo.position_at(seconds).0;
            if position < interval.0 || position >= interval.1 {
                continue;
            }
            let pitch = f64::from(track.values[index]) - f64::from(input.pitch_offset);
            let Some(time) = position.checked_sub(input.content_offset.0) else {
                emit(&mut samples, bounds, exclusions, output);
                continue;
            };
            if !pitch.is_finite() {
                emit(&mut samples, bounds, exclusions, output);
                continue;
            }
            if samples.last().is_some_and(|last| time <= last.time) {
                continue;
            }
            samples.push(Sample { time, pitch });
            if samples.len() == SAMPLE_BATCH {
                let last = *samples.last().expect("nonempty sample batch");
                emit(&mut samples, bounds, exclusions, output);
                samples.push(last);
            }
        }
        emit(&mut samples, bounds, exclusions, output);
    }
}

fn emit(
    samples: &mut Vec<Sample>,
    bounds: Bounds,
    exclusions: &[Bounds],
    output: &mut Vec<PitchPoint>,
) {
    if samples.is_empty() {
        return;
    }
    let mut keep = vec![false; samples.len()];
    keep[0] = true;
    keep[samples.len() - 1] = true;
    let mut pending = vec![(0, samples.len() - 1, 0)];
    while let Some((first, last, depth)) = pending.pop() {
        if first + 1 >= last {
            continue;
        }
        let mut worst = None;
        let mut error = bounds.tolerance;
        for index in first + 1..last {
            let residual = residual(samples[first], samples[last], samples[index]);
            if residual > error {
                worst = Some(index);
                error = residual;
            }
        }
        if let Some(index) = worst {
            if depth == MAX_DEPTH {

                keep[first + 1..last].fill(true);
            } else {
                keep[index] = true;
                pending.push((index, last, depth + 1));
                pending.push((first, index, depth + 1));
            }
        }
    }
    for (sample, keep) in samples.iter().zip(keep) {
        if keep
            && bounds.contains(*sample)
            && !exclusions.iter().any(|excluded| excluded.contains(*sample))
        {
            output.push(PitchPoint::new(sample.time, sample.pitch));
        }
    }
    samples.clear();
}

fn residual(left: Sample, right: Sample, point: Sample) -> f64 {
    let span = (i128::from(right.time) - i128::from(left.time)) as f64;
    let point_time = (i128::from(point.time) - i128::from(left.time)) as f64;
    let slope = (right.pitch - left.pitch) / span;
    let at_point = left.pitch + slope * point_time;
    if slope.abs() < f64::EPSILON {
        return (at_point - point.pitch).abs();
    }
    let step_pitch = slope * COMPARISON_STEP as f64;
    let limit = (HORIZONTAL_TOLERANCE / COMPARISON_STEP) as f64;
    let offset = ((point.pitch - at_point) / step_pitch)
        .round()
        .clamp(-limit, limit);

    let time = (point_time + offset * COMPARISON_STEP as f64).clamp(0.0, span);
    (left.pitch + slope * time - point.pitch).abs()
}

fn instrument_collect(app:&App,reference:&GroupRef,interval:(i64,i64),bounds:Bounds,
    exclusions:&[Bounds],note:Option<u64>,result:&mut Vec<PitchPoint>) {
    let Some(output)=app.synthesis.instruments.outputs.get(&reference.id) else {return};
    let Ok(transpose)=crate::synthesis::instruments::tuning_transposition(reference) else {return};
    for voice in &output.voices {
        if note.is_some_and(|note|!voice.notes.contains(&note)) {continue;}
        let Some(curve)=voice.players.first() else {continue};
        let first=((app.editor.project.time.seconds_at(interval.0)-output.origin)*200.).ceil().max(0.) as usize;
        let end=((app.editor.project.time.seconds_at(interval.1)-output.origin)*200.).ceil().max(0.) as usize;
        let mut samples=Vec::new();
        for (frame,&hz) in curve.iter().enumerate().take(end).skip(first) {
            if !hz.is_finite()||hz<=0.0 {emit(&mut samples,bounds,exclusions,result);continue;}
            let time=app.editor.project.time.position_at(output.origin+frame as f64/200.).saturating_sub(reference.blick_offset);
            let pitch=69.+12.*(f64::from(hz)/440.).log2()-f64::from(reference.pitch_offset)-transpose;
            if samples.last().is_some_and(|last:&Sample|time<=last.time) {continue;}
            samples.push(Sample {time,pitch});
            if samples.len()==SAMPLE_BATCH {let last=*samples.last().unwrap();emit(&mut samples,bounds,exclusions,result);samples.push(last);}
        }
        emit(&mut samples,bounds,exclusions,result);
    }
}
