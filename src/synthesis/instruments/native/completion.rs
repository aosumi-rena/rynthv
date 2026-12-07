pub(super) fn apply(samples: &mut [f32], first: usize, total: usize, channels: usize) {
    let begin_margin = (48000f64 * 0.03 + 0.5) as usize;
    let end_margin = (48000f64 * 0.02 + 0.5) as usize;
    let begin = total.saturating_sub(begin_margin);
    let end = total.saturating_sub(end_margin);
    let width = (begin_margin - end_margin) as f32;
    let skip = begin.saturating_sub(first).min(samples.len() / channels);
    for (index, frame) in samples[skip * channels..].chunks_exact_mut(channels).enumerate() {
        let position = first + skip + index;
        let gain = end.saturating_sub(position) as f32 / width;
        for sample in frame { *sample *= gain; }
    }
}
