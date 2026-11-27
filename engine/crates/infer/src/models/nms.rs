//! Weighted non-maximum suppression, as `MediaPipe`'s detectors suppress (`WEIGHTED`, overlap by
//! intersection over union): the boxes that overlap the best one left by more than the
//! threshold are one box, the mean of them weighed by their scores, with the best one's score;
//! with no limit on how many boxes are kept.

use super::Detection;

/// The overlap above which two boxes are one (§12.6.1, §12.6.3).
pub const IOU: f32 = 0.3;

/// The intersection over the union of two rectangles (x, y, width, height); 0 where they do
/// not meet or have no area.
#[must_use]
pub fn iou(a: [f32; 4], b: [f32; 4]) -> f32 {
    let left = a[0].max(b[0]);
    let top = a[1].max(b[1]);
    let right = (a[0] + a[2]).min(b[0] + b[2]);
    let bottom = (a[1] + a[3]).min(b[1] + b[3]);
    let intersection = (right - left).max(0.0) * (bottom - top).max(0.0);
    let union = a[2] * a[3] + b[2] * b[3] - intersection;
    if union > 0.0 {
        intersection / union
    } else {
        0.0
    }
}

/// `detections` suppressed: the best left (by score) and every other left that overlaps it by
/// more than `threshold` ([`iou`]) made one detection, its box and points the mean of theirs
/// weighed by their scores, its score the best one's; then the same of what is left, until
/// nothing is. The best come first.
#[must_use]
pub fn weighted<const N: usize>(detections: &[Detection<N>], threshold: f32) -> Vec<Detection<N>> {
    let mut left: Vec<&Detection<N>> = detections.iter().collect();
    left.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept = Vec::new();
    while let Some((&best, others)) = left.split_first() {
        let (same, rest): (Vec<&Detection<N>>, Vec<&Detection<N>>) = others
            .iter()
            .copied()
            .partition(|other| iou(other.rect, best.rect) > threshold);
        kept.push(blended(best, &same));
        left = rest;
    }
    kept
}

/// `best` and `same` made one detection: the mean of their boxes and points weighed by their
/// scores, with the score of `best`.
fn blended<const N: usize>(best: &Detection<N>, same: &[&Detection<N>]) -> Detection<N> {
    if same.is_empty() {
        return *best;
    }
    let mut total = best.score;
    let mut rect = best.rect.map(|value| value * best.score);
    let mut points = best.points.map(|[x, y]| [x * best.score, y * best.score]);
    for other in same {
        total += other.score;
        for (sum, value) in rect.iter_mut().zip(other.rect) {
            *sum += value * other.score;
        }
        for (sum, [x, y]) in points.iter_mut().zip(other.points) {
            sum[0] += x * other.score;
            sum[1] += y * other.score;
        }
    }
    if total <= 0.0 {
        return *best;
    }
    Detection {
        rect: rect.map(|value| value / total),
        score: best.score,
        points: points.map(|[x, y]| [x / total, y / total]),
    }
}
