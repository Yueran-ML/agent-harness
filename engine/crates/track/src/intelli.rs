//! `IntelliTrack` (Reference Manual 20, p. 3234; the video spec §14.6, D19): the crosshairs of the
//! point tracker, each placed at each frame where a model of points puts it and found there by the
//! point tracker's pyramidal Lucas–Kanade, and the motion of the window fitted to those found as
//! the point tracker fits it.
//!
//! - **The model** says at each frame where each crosshair is and whether it is hidden
//!   ([`Coarse`]), in pixels of the frames. It sees the frames small, so its places are coarse; it
//!   is the caller's ([`crate::run_intelli`]), and nothing of it is in this crate.
//! - **A crosshair that the model sees** is looked for by Lucas–Kanade first where the model puts
//!   it, with its window as it was where it was last found: at the frame before, or, after it was
//!   hidden, at the last frame that it was found at. It is found where it lies within [`NEAR`]
//!   pixels of the model's place, across and down, and where its windows correlate and it tracks
//!   back as a crosshair of the point tracker must ([`PointOptions`]).
//! - **A crosshair hidden, or not found**, has no place at the frame and is left out of the motion
//!   fitted there; a frame at which none is found is lost, and the curves bridge it. It is found
//!   again where the model sees it again.
//! - **A frame that the model says nothing of** (it gives no places, or not one for each
//!   crosshair): each crosshair found at the frame before is followed by Lucas–Kanade alone,
//!   looked for first where it would be if it went on as it went; one not found there stays so.

use std::sync::Arc;

use crate::cloud::MIN_EIGEN;
use crate::image::{Luma, Pyramid};
use crate::linalg::{Mat3, Point};
use crate::lk::{par_map, threads, track, Lk, Scratch};
use crate::point::{fit_crosshairs, PointOptions, PointStep};
use crate::{Step, TrackError};

/// How far from where the model puts a crosshair it may be found, across and down, in pixels of
/// the frames.
pub const NEAR: f64 = 8.0;

/// The levels of the pyramids that the crosshairs are found on where the settings say 0: two, so
/// that a crosshair [`NEAR`] pixels from where it is looked for first is half as far on the
/// coarser level, well within its window.
pub const LEVELS: usize = 2;

/// What a model says of a crosshair at a frame: where it is, in pixels of the frames (see the
/// coordinates of the crate), and whether it is hidden there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coarse {
    /// Where it is, `[x, y]`.
    pub at: [f64; 2],
    /// Whether it is hidden: behind something, or outside the picture.
    pub occluded: bool,
}

/// Where a crosshair is looked for in the next frame: its window that of `from` at `at`, looked
/// for first at `guess` and, where the model put it, found no further than [`NEAR`] from `near`.
struct Look<'a> {
    from: &'a Pyramid,
    at: Point,
    guess: Point,
    near: Option<Point>,
}

/// A follower of the crosshairs of `IntelliTrack` from the frame it was made on, one frame at a
/// time.
#[derive(Debug)]
pub(crate) struct IntelliTracker {
    options: PointOptions,
    /// The pyramid of the frame before.
    prev: Arc<Pyramid>,
    /// Where each was in the first frame.
    start: Vec<Point>,
    /// Where each was found in the frame before; `None` where it was not.
    now: Vec<Option<Point>>,
    /// The pyramid of the frame at which each was last found, and where it was found there: the
    /// window that it is looked for with.
    seen: Vec<(Arc<Pyramid>, Point)>,
    /// Where each is thought to be: where it was last found, or where the model last put it.
    thought: Vec<Point>,
    /// How far each moved from the frame before the last one to the last one, where it was found
    /// at both; none otherwise.
    velocity: Vec<Point>,
    /// The motion of the last frame at which one was found.
    motion: Mat3,
}

impl IntelliTracker {
    /// A follower of the crosshairs at `points` of `first`, on pyramids of [`LEVELS`] levels
    /// unless the settings give the levels.
    ///
    /// # Errors
    /// [`TrackError::NoPoints`] when there are none, or one lies outside the frame.
    pub(crate) fn new(
        first: &Luma,
        points: &[Point],
        options: PointOptions,
    ) -> Result<Self, TrackError> {
        #[allow(clippy::cast_precision_loss, reason = "sides of at most 2^24")]
        let (w, h) = (first.width() as f64, first.height() as f64);
        let inside = |p: &Point| p[0] >= 0.0 && p[1] >= 0.0 && p[0] <= w - 1.0 && p[1] <= h - 1.0;
        if points.is_empty() || !points.iter().all(inside) {
            return Err(TrackError::NoPoints);
        }
        let levels = if options.levels == 0 {
            LEVELS
        } else {
            options.levels
        };
        let prev = Arc::new(Pyramid::on_threads(
            first.clone(),
            levels,
            threads(options.threads),
        ));
        Ok(Self {
            seen: points.iter().map(|&p| (Arc::clone(&prev), p)).collect(),
            now: points.iter().map(|&p| Some(p)).collect(),
            thought: points.to_vec(),
            velocity: vec![[0.0; 2]; points.len()],
            start: points.to_vec(),
            motion: Mat3::IDENTITY,
            prev,
            options,
        })
    }

    /// Where each crosshair is thought to be in the last frame: where it was found there, or where
    /// the model last put it. What the model is given to say where they are in the next.
    pub(crate) fn points(&self) -> &[Point] {
        &self.thought
    }

    /// Follow the crosshairs into `next`, `coarse` being where the model puts them there (none
    /// where it said nothing). The step is [`Step::lost`] where none is found; the motion then
    /// stays.
    ///
    /// # Errors
    /// [`TrackError::FrameSize`] when `next` is not the size of the first frame.
    pub(crate) fn step_owned(
        &mut self,
        next: Luma,
        coarse: Option<&[Coarse]>,
    ) -> Result<PointStep, TrackError> {
        let base = self.prev.base();
        if (next.width(), next.height()) != (base.width(), base.height()) {
            return Err(TrackError::FrameSize {
                expected: [base.width(), base.height()],
                got: [next.width(), next.height()],
            });
        }
        let next = Arc::new(Pyramid::on_threads(
            next,
            self.prev.len(),
            threads(self.options.threads),
        ));
        // The model's places, where it gave one for each crosshair.
        let coarse = coarse.filter(|told| told.len() == self.start.len());
        let looks: Vec<Option<Look<'_>>> = (0..self.start.len())
            .map(|i| self.look(i, coarse))
            .collect();
        let options = &self.options;
        let found = par_map(
            &looks,
            threads(options.threads),
            |look, scratch| {
                look.as_ref()
                    .and_then(|look| find(look, &next, options, scratch))
            },
            options.radius,
        );
        drop(looks);
        for (i, point) in found.iter().enumerate() {
            if let Some(p) = *point {
                self.velocity[i] =
                    self.now[i].map_or([0.0; 2], |was| [p[0] - was[0], p[1] - was[1]]);
                self.seen[i] = (Arc::clone(&next), p);
                self.thought[i] = p;
            } else {
                self.velocity[i] = [0.0; 2];
                if let Some(told) = coarse {
                    self.thought[i] = told[i].at;
                }
            }
        }
        self.now = found;
        self.prev = next;
        let Some((matrix, count, rms)) =
            fit_crosshairs(&self.options, &self.start, &self.now, &self.motion)
        else {
            return Ok(PointStep {
                step: Step {
                    motion: self.motion,
                    confidence: 0.0,
                    features: 0,
                    lost: true,
                },
                points: self.now.clone(),
            });
        };
        self.motion = matrix;
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "small counts, and a share"
        )]
        let confidence = (count as f64 / self.start.len() as f64
            * (-(rms / self.options.threshold).powi(2)).exp()) as f32;
        Ok(PointStep {
            step: Step {
                motion: matrix,
                confidence,
                features: count,
                lost: false,
            },
            points: self.now.clone(),
        })
    }

    /// Where crosshair `i` is looked for in the next frame, `coarse` being the model's places
    /// there: none where the model says it is hidden, or, where the model said nothing, where it
    /// was not found at the frame before.
    fn look(&self, i: usize, coarse: Option<&[Coarse]>) -> Option<Look<'_>> {
        let (from, at) = (&*self.seen[i].0, self.seen[i].1);
        if let Some(told) = coarse {
            let told = told[i];
            (!told.occluded).then_some(Look {
                from,
                at,
                guess: told.at,
                near: Some(told.at),
            })
        } else {
            let was = self.now[i]?;
            let v = self.velocity[i];
            Some(Look {
                from,
                at,
                guess: [was[0] + v[0], was[1] + v[1]],
                near: None,
            })
        }
    }
}

/// Where the crosshair of `look` is in `next`, or none where it is not found there: its window
/// too flat or leaving the frame, its windows in the two frames correlating less than
/// [`PointOptions::min_ncc`], tracked back landing further than
/// [`PointOptions::forward_backward`] from where it was, or found further than [`NEAR`] from the
/// model's place.
fn find(
    look: &Look<'_>,
    next: &Pyramid,
    options: &PointOptions,
    scratch: &mut Scratch,
) -> Option<Point> {
    let lk = Lk {
        radius: options.radius,
        iterations: options.iterations,
        epsilon: 0.01,
        min_eigen: MIN_EIGEN,
    };
    #[allow(clippy::cast_possible_truncation, reason = "a point in a frame")]
    let to32 = |p: Point| [p[0] as f32, p[1] as f32];
    let start = to32(look.at);
    let ahead = track(look.from, next, start, to32(look.guess), &lk, scratch)?;
    if f64::from(ahead.ncc) < options.min_ncc {
        return None;
    }
    let back = track(next, look.from, ahead.pos, start, &lk, scratch)?;
    let off = f64::from(back.pos[0] - start[0]).hypot(f64::from(back.pos[1] - start[1]));
    if off > options.forward_backward {
        return None;
    }
    let found = [f64::from(ahead.pos[0]), f64::from(ahead.pos[1])];
    let near = look
        .near
        .is_none_or(|near| (0..2).all(|k| (found[k] - near[k]).abs() <= NEAR));
    near.then_some(found)
}
