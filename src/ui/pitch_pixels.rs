use eframe::egui::Pos2;

pub(super) struct PixelBucket {
    pixel: i64,
    first: (usize, Pos2),
    minimum: (usize, Pos2),
    maximum: (usize, Pos2),
    last: (usize, Pos2),
}
impl PixelBucket {
    pub(super) fn sample(bucket: &mut Option<Self>, points: &mut Vec<Pos2>, pixel: i64, index: usize, point: Pos2) {
        if bucket.as_ref().is_some_and(|b| b.pixel != pixel) {
            flush(bucket, points);
        }
        if let Some(b) = bucket {
            b.push(index, point);
        } else {
            *bucket = Some(Self::new(pixel, index, point));
        }
    }
    fn new(pixel: i64, index: usize, point: Pos2) -> Self {
        Self {
            pixel,
            first: (index, point),
            minimum: (index, point),
            maximum: (index, point),
            last: (index, point),
        }
    }
    fn push(&mut self, index: usize, point: Pos2) {
        if point.y < self.minimum.1.y {
            self.minimum = (index, point);
        }
        if point.y > self.maximum.1.y {
            self.maximum = (index, point);
        }
        self.last = (index, point);
    }
}
pub(super) fn flush(bucket: &mut Option<PixelBucket>, points: &mut Vec<Pos2>) {
    if let Some(bucket) = bucket.take() {
        let mut ordered = [bucket.first, bucket.minimum, bucket.maximum, bucket.last];
        ordered.sort_by_key(|point| point.0);
        let mut previous = None;
        for (index, point) in ordered {
            if previous != Some(index) {
                points.push(point);
                previous = Some(index);
            }
        }
    }
}
