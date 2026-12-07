use super::{
    Analysis, Audio2ScoreModel, ExtractLanguage, ExtractNotesOptions, ExtractedNote,
    ExtractedScore, Pitch, checkpoint,
};
use std::{ops::Range, sync::atomic::AtomicBool};

struct NoteSpan {
    frames: Range<usize>,
    slur: bool,
    estimate: f64,
    phones: Vec<String>,
}

fn segments(analysis: &Analysis, dt: f64, sensitivity: i32) -> Vec<NoteSpan> {
    let frames = &analysis.frames;
    let mut peaks = Vec::new();
    let mut active = Vec::new();
    let minimum_peak = (1. - f64::from(sensitivity.clamp(0, 100)) / 100.).clamp(0.01, 0.99) as f32;
    let distance = (0.1 / dt).round().max(1.) as usize;
    for (i, frame) in frames.iter().enumerate() {
        if frame.voice >= 0.6 {
            match active.last_mut() {
                Some(Range { end, .. }) if i.saturating_sub(*end) < distance => *end = i + 1,
                _ => active.push(i..i + 1),
            }
        }
        if frame.onset < minimum_peak {
            continue;
        }
        let lo = i.saturating_sub(distance);
        let hi = (i + distance + 1).min(frames.len());
        if frames[lo..i].iter().all(|v| v.onset < frame.onset)
            && frames[i + 1..hi].iter().all(|v| v.onset <= frame.onset)
        {
            peaks.push(i);
        }
    }

    let mut result = Vec::new();
    for region in active {
        if region.len() < (0.035 / dt).ceil() as usize {
            continue;
        }
        let mut cuts = Vec::new();
        for &peak in &peaks[peaks.partition_point(|&i| i + distance < region.start)..] {
            if peak >= region.end {
                break;
            }
            cuts.push(peak);
        }
        if cuts.first().is_none_or(|&p| p > region.start + distance) {
            cuts.insert(0, region.start);
        }
        cuts.push(region.end);
        for edges in cuts.windows(2) {
            let start = edges[0];
            let slur = !result.is_empty() && start > region.start && frames[start].slur > 0.5;
            result.push(NoteSpan {
                frames: start..edges[1],
                slur,
                estimate: 0.,
                phones: Vec::new(),
            });
        }
    }
    result
}

fn refine(
    model: &Audio2ScoreModel,
    analysis: &Analysis,
    pitches: &[Pitch],
    notes: &mut [NoteSpan],
    cancel: &AtomicBool,
) -> Result<(), String> {
    let norm = model.note_std_normalizer()?;
    let normalize = |channel, x| norm.normalize_scalar(channel, x).map_err(|e| e.to_string());
    let normalized = pitches
        .iter()
        .map(|p| normalize(2, p.midi))
        .collect::<Result<Vec<_>, _>>()?;
    let (sum, n) = normalized
        .iter()
        .zip(pitches)
        .filter(|(_, p)| p.voiced)
        .fold((0_f64, 0usize), |(total, n), (&value, _)| {
            (total + f64::from(value), n + 1)
        });
    let center = (sum / n.max(1) as f64) as f32;

    for note in notes {
        checkpoint(cancel)?;
        let frames = note.frames.clone();
        let length = frames.len();
        let duration = length as f64 * model.frame_step_seconds;
        let mut context = [0_f32; 4];
        norm.normalize(
            &[
                0.,
                u8::from(note.slur) as f32,
                0.,
                (duration + 0.001).ln() as f32,
            ],
            &mut context,
        )
        .map_err(|e| e.to_string())?;
        let mut confidence_input = Vec::with_capacity(length * 10);
        let mut pitch_input = Vec::with_capacity(length * 2);
        for (index, f) in frames.clone().enumerate() {
            let value = normalized[f] - center;
            let energy = analysis.frames[f].mel;
            let voiced = u8::from(pitches[f].voiced) as f32;
            confidence_input.extend([energy, context[0], context[1], context[3], voiced, value]);
            let phase = if length > 1 {
                index as f32 / (length - 1) as f32
            } else {
                0.5
            };
            for offset in [-0.25, 0., 0.25, 0.5] {
                confidence_input.push(0.5 + 0.5 * ((phase - offset) * std::f32::consts::TAU).cos());
            }
            pitch_input.extend([value, energy]);
        }
        let (weights, adjustments) =
            model.forward_pitch_refinement(&confidence_input, &pitch_input)?;
        if weights.len() != length || adjustments.len() != length {
            return Err("Incomplete note pitch prediction".into());
        }
        let mut numerator = 0.;
        let mut denominator = 0.;
        for ((&base, offset), weight) in normalized[frames].iter().zip(adjustments).zip(weights) {
            numerator += f64::from(weight) * f64::from(base + offset);
            denominator += f64::from(weight);
        }
        if !numerator.is_finite() || denominator <= 0. {
            return Err("Invalid note pitch prediction".into());
        }
        note.estimate = f64::from(
            norm.denormalize_scalar(2, (numerator / denominator) as f32)
                .map_err(|e| e.to_string())?,
        );
    }
    Ok(())
}

fn decode(
    model: &Audio2ScoreModel,
    analysis: &Analysis,
    lang: usize,
    notes: &mut [NoteSpan],
) -> Result<(), String> {
    let mut intervals = Vec::new();
    let mut owners = Vec::new();
    let mut end = 0;
    for (i, note) in notes.iter().enumerate() {
        if note.frames.start > end {
            intervals.push((end, note.frames.start, false));
            owners.push(None);
        }
        if note.slur && end == note.frames.start && intervals.last().is_some_and(|iv| iv.2) {
            intervals.last_mut().unwrap().1 = note.frames.end;
        } else {
            intervals.push((note.frames.start, note.frames.end, true));
            owners.push(Some(i));
        }
        end = note.frames.end;
    }
    if end < analysis.frames.len() {
        intervals.push((end, analysis.frames.len(), false));
        owners.push(None);
    }
    let phones =
        model.decode_phonemes(&analysis.hidden, analysis.frames.len(), &intervals, lang)?;
    if phones.len() != intervals.len() {
        return Err("Incomplete phoneme sequence".into());
    }
    let silent = |s: &str| matches!(s, "br" | "sil" | "pau" | "silence" | "breath");
    for (slot, (i, mut row)) in owners.iter().zip(phones).enumerate() {
        if let Some(i) = *i {
            row.retain(|phone| !silent(phone));
            notes[i].phones.extend(row);
        } else {
            let left = owners[..slot].iter().rev().flatten().next().copied();
            let right = owners[slot + 1..].iter().flatten().next().copied();
            let split = row.iter().position(|p| silent(p)).unwrap_or(row.len());
            for (n, p) in row.into_iter().enumerate() {
                if silent(&p) {
                    continue;
                }
                let target = if n < split {
                    left.or(right)
                } else {
                    right.or(left)
                };
                if let Some(i) = target {
                    notes[i].phones.push(p);
                }
            }
        }
    }
    if let Some(set) = model.language_phone_set(lang) {
        let vowel = |symbol: &str| {
            set.lookup(symbol)
                .and_then(|p| set.classes_by_symbol.get(p.stored_index))
                .is_some_and(|c| matches!(c.as_str(), "vowel" | "diphthong"))
        };
        for i in 1..notes.len() {
            if notes[i - 1].frames.end != notes[i].frames.start
                || !notes[i].phones.first().is_some_and(|p| vowel(p))
            {
                continue;
            }
            if let Some(last_vowel) = notes[i - 1].phones.iter().rposition(|p| vowel(p)) {
                let mut leading = notes[i - 1].phones.split_off(last_vowel + 1);
                leading.append(&mut notes[i].phones);
                notes[i].phones = leading;
            }
        }
    }
    Ok(())
}

fn write_curve(
    points: &mut Vec<(f64, f64)>,
    span: &NoteSpan,
    pitches: &[Pitch],
    start: f64,
    dt: f64,
    pitch: f64,
) {
    let contour = &pitches[span.frames.clone()];
    let mut keep = vec![false; contour.len()];
    let last = keep.len() - 1;
    keep[0] = true;
    keep[last] = true;
    let mut work = vec![(0, last)];
    while let Some((a, b)) = work.pop() {
        if a + 1 >= b {
            continue;
        }
        let from = contour[a].midi;
        let slope = (contour[b].midi - from) / (b - a) as f32;
        let deviation = (a + 1..b)
            .map(|i| (i, (contour[i].midi - (from + (i - a) as f32 * slope)).abs()))
            .max_by(|left, right| left.1.total_cmp(&right.1));
        if let Some((i, error)) = deviation
            && error > 0.2
        {
            keep[i] = true;
            work.extend([(a, i), (i, b)]);
        }
    }
    for (i, on) in keep.into_iter().enumerate() {
        let cents = (f64::from(contour[i].midi) - pitch) * 100.;
        if on && cents.abs() <= 1200. {
            points.push((start + dt * (span.frames.start + i) as f64, cents));
        }
    }
}

fn nearest_pitch(model: &Audio2ScoreModel, estimate: f64, recent: &[i32]) -> i32 {
    let center = estimate.round().clamp(0., 127.) as i32;
    let interval = |a: i32, b: i32| (24 + b - a).clamp(0, 47) as u8;
    let history: Vec<_> = recent.windows(2).map(|w| interval(w[0], w[1])).collect();
    let likelihood = |p: i32| {
        let prior = recent.last().map_or(0., |&last| {
            let mut key = history.clone();
            key.push(interval(last, p));
            model.trie.query_interval_log_prob(&key)
        });
        -4. * (f64::from(p) - estimate).powi(2) + prior
    };
    ((center - 1).max(0)..=(center + 1).min(127))
        .max_by(|&a, &b| likelihood(a).total_cmp(&likelihood(b)))
        .unwrap_or(center)
}

pub(super) fn assemble(
    model: &Audio2ScoreModel,
    analysis: &Analysis,
    pitches: &[Pitch],
    origin: f64,
    options: &ExtractNotesOptions,
    cancel: &AtomicBool,
) -> Result<ExtractedScore, String> {
    let dt = model.frame_step_seconds;
    let lang = options.language.model_index().unwrap_or_else(|| {
        analysis
            .language
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or(0, |(i, _)| i)
    });
    let mut spans = segments(analysis, dt, options.onset_sensitivity);
    if spans.is_empty() {
        return Err("No vocal notes were detected in the audio".into());
    }
    refine(model, analysis, pitches, &mut spans, cancel)?;
    if options.enable_lyrics {
        checkpoint(cancel)?;
        decode(model, analysis, lang, &mut spans)?;
    }
    let mut score = ExtractedScore {
        detected_language: ExtractLanguage::from_model_index(lang),
        notes: Vec::with_capacity(spans.len()),
        pitch_curve_cents: Vec::new(),
    };
    let mut recent = Vec::new();
    let mut end = 0;
    for span in spans {
        checkpoint(cancel)?;
        if span.frames.start > end {
            recent.clear();
        }
        let pitch = if options.pitch_correction {
            nearest_pitch(model, span.estimate, &recent)
        } else {
            span.estimate.round().clamp(0., 127.) as i32
        };
        let detune = if options.pitch_correction {
            0
        } else {
            (4. * (span.estimate - f64::from(pitch)))
                .round()
                .clamp(-2., 2.) as i32
                * 25
        };
        if options.transfer_pitch {
            write_curve(
                &mut score.pitch_curve_cents,
                &span,
                pitches,
                origin,
                dt,
                f64::from(pitch) + f64::from(detune) / 100.,
            );
        }
        score.notes.push(ExtractedNote {
            midi_pitch: pitch,
            detune_cents: detune,
            is_slur: span.slur,
            onset_seconds: origin + span.frames.start as f64 * dt,
            duration_seconds: span.frames.len() as f64 * dt,
            lyric: if span.slur {
                "-".to_owned()
            } else if span.phones.is_empty() {
                "la".to_owned()
            } else {
                format!(".{}", span.phones.join(" "))
            },
        });
        recent.push(pitch);
        if recent.len() > 4 {
            recent.remove(0);
        }
        end = span.frames.end;
    }
    Ok(score)
}
