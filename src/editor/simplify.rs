use super::{Editor, clipboard::regions};
use crate::model::Parameter;

impl Editor {
    pub fn simplify_parameters(
        &mut self,
        targets: &[(Parameter, f64)],
        lane_range: Option<(i64, i64)>,
    ) {
        if self.is_editing() {
            return;
        }
        let (Some(reference), Some(group)) = (self.active_ref(), self.group()) else {
            return;
        };
        let bounds = (
            reference
                .blick_absolute_begin
                .saturating_sub(reference.blick_offset),
            reference
                .visible_end()
                .saturating_sub(reference.blick_offset),
        );
        let ranges = match lane_range {
            Some(range) => vec![range],
            None => regions::selected(
                group
                    .notes
                    .iter()
                    .filter(|note| reference.note_range(note).is_some())
                    .map(|note| (note.clone(), self.selected.contains(&note.id)))
                    .collect(),
            ),
        };
        let mut updates = Vec::new();
        for (target, tolerance) in targets {
            let Some(curve) = group.automation(target) else {
                continue;
            };
            let mut next = curve.points.clone();
            for &(left, right) in &ranges {
                let first = next.partition_point(|&(time, _)| time < left.max(bounds.0));
                let end = next.partition_point(|&(time, _)| time <= right.min(bounds.1));
                let first = first + usize::from(curve.mode == "cubic" && first > 0 && first < end);
                let end =
                    end.saturating_sub(usize::from(curve.mode == "cubic" && end < next.len()));
                if end > first + 2 {
                    let kept = reduce(&next[first..end], *tolerance);
                    next.splice(first..end, kept);
                }
            }
            if next != curve.points {
                updates.push((target, next));
            }
        }
        if updates.is_empty() {
            return;
        }
        self.begin("Simplify Parameters");
        let group = self.group_mut().unwrap();
        for (target, next) in updates {
            group.automation_mut(target).points = next;
        }
        self.finish();
    }
}

fn reduce(points: &[(i64, f64)], tolerance: f64) -> Vec<(i64, f64)> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    let last = points.len() - 1;
    keep[0] = true;
    keep[last] = true;
    let mut pending = vec![(0, last)];
    while let Some((left, right)) = pending.pop() {
        let (a, lo) = points[left];
        let (b, hi) = points[right];
        let width = (i128::from(b) - i128::from(a)) as f64;
        let mut worst = tolerance;
        let mut split = None;
        for i in left + 1..right {
            let (at, value) = points[i];
            let fraction = (i128::from(at) - i128::from(a)) as f64 / width;
            let difference = (value - (lo + (hi - lo) * fraction)).abs();
            if difference > worst {
                split = Some(i);
                worst = difference;
            }
        }
        if let Some(mid) = split {
            keep[mid] = true;
            pending.extend([(left, mid), (mid, right)]);
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(&point, keep)| keep.then_some(point))
        .collect()
}
