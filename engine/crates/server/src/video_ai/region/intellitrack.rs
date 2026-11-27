//! IntelliTrack's predictor (the video spec §14.6, D19; Reference Manual 20, p. 3234): where a
//! model of points puts the crosshairs of a track at each frame, coarsely, for
//! `columbina_track::run_intelli` (the crosshairs of a window of the Color page) and
//! `PatternTracker::step_near` (the patterns of a Tracker of a composition) to find to a
//! fraction of a pixel by Lucas–Kanade, and for Audio Panning to Video (§14.7).
//!
//! - **The models.** Causal BootsTAPIR (tapnet's online point tracker) where it is installed:
//!   the points queried at the frame that a way starts from, and stepped through each frame from
//!   there (the frame of the query too, which begins its state, as tapnet's online model is
//!   run). Else VitTrack, which follows a box of [`BOX`] pixels about each point from its template
//!   at the frame that the way starts from, the box about where the point was at the frame
//!   before searched for at each frame, and the point hidden where the box found scores below
//!   [`LEAST_SCORE`]. Neither installed: there is no predictor, and the reason is `model`, with
//!   the models that it needs (`{"model": "bootstapir_causal", "or": ["vittrack"]}`).
//! - **The pictures.** The caller gives each frame's picture, display RGB 0..1, of the frames
//!   whose pixels the points are in (`size`), or of their aspect: the models see it small, and
//!   every place goes to them and back as a share of the picture (x right, y down, 0..1 over its
//!   width and height), the centre of the pixel at column `i` being at `(i + 0.5) / width`.
//! - **A way.** The predictor starts anew where a call does not go on from the one before it:
//!   the first call, a call at a frame that is not the next one of the way going on (the frame
//!   after or before the last, as the second call of the way set it), or a call of another count
//!   of points. Where it starts it says that the points are where they were given. So the first
//!   call of each way of a track is at the frame that the way starts from, with the points there,
//!   as `run_intelli` asks.
//! - **A model that fails** says nothing from then on (`coarse` gives none) and keeps why
//!   ([`Predictor::failed`]); a run cancelled says nothing of that frame, and the way starts
//!   anew at the next call.
//!
//! The models run on the thread that calls: a track's, or a job's, never one that draws.

use std::sync::Arc;

use columbina_infer::models::region::{tapir, vittrack};
use columbina_infer::{Cancel, InferError, Input, Output, Runtime};
use columbina_pixels::Plane;
use columbina_track::Coarse;
use serde_json::json;

use crate::photo::jobs::JobFailure;
use crate::video_ai::VideoParts;

/// The model that the predictor runs where it is installed: causal BootsTAPIR.
pub const BOOTSTAPIR: &str = "bootstapir_causal";
/// BootsTAPIR's graph that takes the points at the frame that a way starts from.
const QUERY: &str = "bootstapir_query.onnx";
/// BootsTAPIR's graph that follows them through a frame.
const STEP: &str = "bootstapir_step.onnx";
/// The model that the predictor runs where BootsTAPIR is not installed: VitTrack.
pub const VITTRACK: &str = "vittrack";
/// VitTrack's one graph.
const VITTRACK_FILE: &str = "object_tracking_vittrack_2023sep.onnx";

/// The side of the box about each point that VitTrack follows, in pixels of the frames.
pub const BOX: f64 = 64.0;

/// The least score of the box that VitTrack finds for the point in it to be seen: OpenCV's
/// `TrackerVit` takes a target whose score is lower as lost.
pub const LEAST_SCORE: f32 = 0.2;

/// Which model a predictor runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Model {
    Tapir,
    Vit,
}

/// What a model keeps of the points between the frames of a way.
enum Kept {
    /// BootsTAPIR's features of the points, and its state.
    Tapir(tapir::Points),
    /// VitTrack's template of the box about each point.
    Vit(Vec<vittrack::Template>),
}

/// What runs the models of a predictor: the engine's runtime, and the cancel of its runs.
struct Runs<'a> {
    ai: &'a Runtime,
    cancel: &'a Cancel,
}

impl Runs<'_> {
    /// The graph `file` of `model` run on `inputs`.
    fn run(&self, model: &str, file: &str, inputs: Vec<Input>) -> Result<Vec<Output>, InferError> {
        self.ai.run(model, file, inputs, self.cancel)
    }
}

/// A way that a predictor goes: the frame at which it last said where the points are, which way
/// it goes (0 until its second frame), how many points it follows, and what the model keeps.
struct Way {
    frame: i64,
    heading: i64,
    count: usize,
    kept: Kept,
}

impl Way {
    /// Whether a call of `count` points at `frame` goes on along this way: at the frame after or
    /// before its last, the way that its second frame set.
    fn goes_on(&self, frame: i64, count: usize) -> bool {
        let next = if self.heading == 0 {
            (frame - self.frame).abs() == 1
        } else {
            frame == self.frame + self.heading
        };
        count == self.count && next
    }

    /// A way of `model` begun at `frame` from `points`, of the frames of `size`, in `picture`;
    /// and the points as they were given, which is what it says of that frame.
    fn begin(
        model: Model,
        frame: i64,
        picture: &Plane<[f32; 3]>,
        points: &[[f64; 2]],
        size: (u32, u32),
        runs: &Runs<'_>,
    ) -> Result<(Way, Vec<Coarse>), InferError> {
        let kept = match model {
            Model::Tapir => {
                let shares: Vec<[f32; 2]> = points.iter().map(|&p| share_of(p, size)).collect();
                let query = |inputs: Vec<Input>| runs.run(BOOTSTAPIR, QUERY, inputs);
                let step = |inputs: Vec<Input>| runs.run(BOOTSTAPIR, STEP, inputs);
                let mut kept = tapir::query(picture, &shares, &query)?;
                // The online model steps through the frame of its query too: its state begins
                // there.
                tapir::step(picture, &mut kept, &step)?;
                Kept::Tapir(kept)
            }
            Model::Vit => Kept::Vit(
                points
                    .iter()
                    .map(|&p| vittrack::template(picture, box_about(p, size)))
                    .collect(),
            ),
        };
        let way = Way {
            frame,
            heading: 0,
            count: points.len(),
            kept,
        };
        let said = points
            .iter()
            .map(|&at| Coarse {
                at,
                occluded: false,
            })
            .collect();
        Ok((way, said))
    }

    /// Where the points are at `frame`, the next frame of the way, in `picture`, `points` being
    /// where they were at the frame before.
    fn go_on(
        &mut self,
        frame: i64,
        picture: &Plane<[f32; 3]>,
        points: &[[f64; 2]],
        size: (u32, u32),
        runs: &Runs<'_>,
    ) -> Result<Vec<Coarse>, InferError> {
        let said: Vec<Coarse> = match &mut self.kept {
            Kept::Tapir(kept) => {
                let step = |inputs: Vec<Input>| runs.run(BOOTSTAPIR, STEP, inputs);
                let tracked = tapir::step(picture, kept, &step)?;
                if tracked.len() != points.len() {
                    return Err(InferError::Run(format!(
                        "{BOOTSTAPIR} gave {} points where it follows {}",
                        tracked.len(),
                        points.len()
                    )));
                }
                tracked
                    .iter()
                    .map(|point| Coarse {
                        at: pixels_of(point.at, size),
                        occluded: point.occluded,
                    })
                    .collect()
            }
            Kept::Vit(templates) => {
                let run = |inputs: Vec<Input>| runs.run(VITTRACK, VITTRACK_FILE, inputs);
                let mut said = Vec::with_capacity(templates.len());
                for (template, &at) in templates.iter().zip(points) {
                    let (rect, score) =
                        vittrack::track(picture, template, box_about(at, size), &run)?;
                    said.push(Coarse {
                        at: pixels_of(middle(rect), size),
                        occluded: score < LEAST_SCORE,
                    });
                }
                said
            }
        };
        self.heading = frame - self.frame;
        self.frame = frame;
        Ok(said)
    }
}

/// IntelliTrack's predictor of the places of points, frame by frame (see the module).
pub struct Predictor {
    ai: Arc<Runtime>,
    /// The frames whose pixels the points are in.
    size: (u32, u32),
    cancel: Cancel,
    model: Model,
    way: Option<Way>,
    failed: Option<String>,
}

impl Predictor {
    /// The predictor of the engine's models, of points in pixels of frames of `size`: BootsTAPIR
    /// where it is installed, else VitTrack.
    ///
    /// # Errors
    /// The reason `model`, with the models that it needs, where neither is installed.
    pub fn open(parts: &VideoParts, size: (u32, u32)) -> Result<Predictor, JobFailure> {
        Predictor::open_with(parts, size, Cancel::new())
    }

    /// As [`Predictor::open`], its runs ended by `cancel` (a job's).
    ///
    /// # Errors
    /// As [`Predictor::open`].
    pub fn open_with(
        parts: &VideoParts,
        size: (u32, u32),
        cancel: Cancel,
    ) -> Result<Predictor, JobFailure> {
        Predictor::of_runtime(Arc::clone(&parts.ai), size, cancel)
    }

    /// The predictor of the models of `ai`.
    fn of_runtime(
        ai: Arc<Runtime>,
        size: (u32, u32),
        cancel: Cancel,
    ) -> Result<Predictor, JobFailure> {
        let model = if installed(&ai, BOOTSTAPIR) {
            Model::Tapir
        } else if installed(&ai, VITTRACK) {
            Model::Vit
        } else {
            return Err(missing());
        };
        Ok(Predictor {
            ai,
            size,
            cancel,
            model,
            way: None,
            failed: None,
        })
    }

    /// The model that it runs.
    #[must_use]
    pub fn model(&self) -> &'static str {
        match self.model {
            Model::Tapir => BOOTSTAPIR,
            Model::Vit => VITTRACK,
        }
    }

    /// Why its model failed, where it did: it says nothing since.
    #[must_use]
    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Where the points are at `frame`, in pixels of the frames, and whether each is hidden
    /// there: of `picture`, that frame's, display RGB 0..1, `points` being where they were at
    /// the frame before (or, where a way starts, where they are at `frame`). None where the model
    /// cannot say: it failed, or its run was cancelled.
    pub fn coarse(
        &mut self,
        frame: i64,
        picture: &Plane<[f32; 3]>,
        points: &[[f64; 2]],
    ) -> Option<Vec<Coarse>> {
        if self.failed.is_some() || points.is_empty() {
            return None;
        }
        let going = self
            .way
            .take()
            .filter(|way| way.goes_on(frame, points.len()));
        let runs = Runs {
            ai: &self.ai,
            cancel: &self.cancel,
        };
        let said = if let Some(mut way) = going {
            way.go_on(frame, picture, points, self.size, &runs)
                .map(|said| (way, said))
        } else {
            Way::begin(self.model, frame, picture, points, self.size, &runs)
        };
        match said {
            Ok((way, said)) => {
                self.way = Some(way);
                Some(said)
            }
            Err(InferError::Cancelled) => None,
            Err(error) => {
                self.failed = Some(error.to_string());
                None
            }
        }
    }
}

/// Whether `model` is installed or imported, its files checked.
fn installed(ai: &Runtime, model: &str) -> bool {
    ai.status(model)
        .is_some_and(|status| status.state.is_present())
}

/// Why there is no predictor: neither model is installed.
fn missing() -> JobFailure {
    JobFailure {
        reason: "model",
        message: format!(
            "IntelliTrack runs {BOOTSTAPIR}, or {VITTRACK} where that is not installed, and \
             neither is installed"
        ),
        result: Some(json!({"model": BOOTSTAPIR, "or": [VITTRACK]})),
    }
}

/// The share of a picture of `size` at `point`, a place in its pixels: the centre of the pixel
/// at column `i` is at `(i + 0.5) / width`.
#[allow(clippy::cast_possible_truncation, reason = "a share of a picture")]
fn share_of(point: [f64; 2], size: (u32, u32)) -> [f32; 2] {
    let (width, height) = extent(size);
    [
        ((point[0] + 0.5) / width) as f32,
        ((point[1] + 0.5) / height) as f32,
    ]
}

/// The place in the pixels of a picture of `size` at the share `share`: the inverse of
/// [`share_of`].
fn pixels_of(share: [f32; 2], size: (u32, u32)) -> [f64; 2] {
    let (width, height) = extent(size);
    [
        f64::from(share[0]) * width - 0.5,
        f64::from(share[1]) * height - 0.5,
    ]
}

/// The box of [`BOX`] pixels a side about `point`, a place in the pixels of a picture of
/// `size`, in shares of the picture: `[x, y, width, height]`, from its left and top edges.
#[allow(clippy::cast_possible_truncation, reason = "shares of a picture")]
fn box_about(point: [f64; 2], size: (u32, u32)) -> [f32; 4] {
    let (width, height) = extent(size);
    let half = BOX / 2.0;
    [
        ((point[0] + 0.5 - half) / width) as f32,
        ((point[1] + 0.5 - half) / height) as f32,
        (BOX / width) as f32,
        (BOX / height) as f32,
    ]
}

/// The middle of a box `[x, y, width, height]`.
fn middle(rect: [f32; 4]) -> [f32; 2] {
    [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0]
}

/// The width and the height of a picture of `size`, at least a pixel each.
fn extent(size: (u32, u32)) -> (f64, f64) {
    (f64::from(size.0.max(1)), f64::from(size.1.max(1)))
}

#[cfg(test)]
mod tests {
    //! The predictor's choice of model, over a runtime of a registry of the tests whose folder of
    //! AI is a folder of the test (none loads a library of ONNX Runtime), and its ways and
    //! places. Written without a build (2026-11-28) and not run yet; no bound here is a guess:
    //! the shares and places compared are exact in floats.

    #![allow(
        clippy::float_cmp,
        reason = "shares and places that floats hold exactly, compared as they are"
    )]

    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use columbina_infer::paths::AI_HOME_VARIABLE;
    use columbina_infer::{Paths, Registry};

    use super::*;

    /// A registry of the two models of IntelliTrack, which pins none of their files: they are
    /// imported by hand.
    fn registry() -> Registry {
        let file = |name: &str, model: &str| {
            json!({"name": name, "size": null, "sha256": null,
                "urls": [format!("<mirror>{model}-1-{name}")]})
        };
        let json = json!({
            "version": 1,
            "mirror": "https://mirror.test/",
            "runtimes": [],
            "models": [
                {"id": BOOTSTAPIR, "version": "1", "title": "BootsTAPIR", "licence": "Apache-2.0",
                 "purpose": ["video:intellitrack"],
                 "files": [file(QUERY, BOOTSTAPIR), file(STEP, BOOTSTAPIR)]},
                {"id": VITTRACK, "version": "1", "title": "VitTrack", "licence": "Apache-2.0",
                 "purpose": ["video:intellitrack"], "files": [file(VITTRACK_FILE, VITTRACK)]}
            ]
        });
        Registry::parse(&json.to_string()).unwrap()
    }

    /// The runtime of [`registry`] whose folder of AI is `ai` in `dir`, as `COLUMBINA_AI_HOME`
    /// names it.
    fn runtime_in(dir: &Path) -> Arc<Runtime> {
        let home: OsString = dir.join("ai").into_os_string();
        let lookup = move |name: &str| (name == AI_HOME_VARIABLE).then(|| home.clone());
        Arc::new(Runtime::with_registry(
            Paths::from_lookup(&lookup, None),
            registry(),
        ))
    }

    /// A file named `name` that the user chose, which is no model but of known bytes.
    fn chosen(dir: &Path, name: &str) -> PathBuf {
        let folder = dir.join("chosen");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, format!("the bytes of a fake {name}")).unwrap();
        path
    }

    fn predictor(ai: &Arc<Runtime>) -> Result<Predictor, JobFailure> {
        Predictor::of_runtime(Arc::clone(ai), (1280, 720), Cancel::new())
    }

    #[test]
    fn the_predictor_is_refused_with_the_models_that_it_needs_where_neither_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        let Err(failure) = predictor(&runtime_in(dir.path())) else {
            panic!("a predictor of no model")
        };
        assert_eq!(failure.reason, "model");
        assert_eq!(
            failure.result,
            Some(json!({"model": "bootstapir_causal", "or": ["vittrack"]}))
        );
        // Half of BootsTAPIR is not BootsTAPIR.
        let ai = runtime_in(dir.path());
        ai.import(BOOTSTAPIR, &chosen(dir.path(), QUERY)).unwrap();
        assert_eq!(
            predictor(&ai).err().map(|failure| failure.reason),
            Some("model")
        );
    }

    #[test]
    fn the_predictor_runs_bootstapir_where_it_is_installed_and_else_vittrack() {
        let dir = tempfile::tempdir().unwrap();
        let ai = runtime_in(dir.path());
        ai.import(VITTRACK, &chosen(dir.path(), VITTRACK_FILE))
            .unwrap();
        let vit = predictor(&ai).unwrap();
        assert_eq!((vit.model(), vit.failed()), (VITTRACK, None));
        for name in [QUERY, STEP] {
            ai.import(BOOTSTAPIR, &chosen(dir.path(), name)).unwrap();
        }
        assert_eq!(predictor(&ai).unwrap().model(), BOOTSTAPIR);
    }

    #[test]
    fn a_way_goes_on_frame_after_frame_one_way_and_starts_anew_otherwise() {
        let way = Way {
            frame: 10,
            heading: 0,
            count: 2,
            kept: Kept::Vit(Vec::new()),
        };
        // Its second frame may be on either side of its first.
        assert!(way.goes_on(11, 2));
        assert!(way.goes_on(9, 2));
        assert!(!way.goes_on(10, 2));
        assert!(!way.goes_on(12, 2));
        assert!(!way.goes_on(11, 3));
        // Then on that side only: a way of a track forward and back starts anew where it turns.
        let forward = Way { heading: 1, ..way };
        assert!(forward.goes_on(11, 2));
        assert!(!forward.goes_on(9, 2));
        assert!(!forward.goes_on(10, 2));
        assert!(!forward.goes_on(11, 1));
    }

    #[test]
    fn a_place_goes_to_a_model_as_a_share_of_the_picture_and_comes_back() {
        let size = (1024, 512);
        // The centre of the first pixel, of the last, and of the middle of the picture.
        assert_eq!(share_of([0.0, 0.0], size), [0.5 / 1024.0, 0.5 / 512.0]);
        assert_eq!(
            share_of([1023.0, 511.0], size),
            [1023.5 / 1024.0, 511.5 / 512.0]
        );
        assert_eq!(share_of([511.5, 255.5], size), [0.5, 0.5]);
        assert_eq!(pixels_of([0.5, 0.5], size), [511.5, 255.5]);
        assert_eq!(pixels_of([0.0, 1.0], size), [-0.5, 511.5]);
        // The box about a point is 64 pixels a side, the point in its middle.
        let rect = box_about([511.5, 255.5], size);
        assert_eq!(rect, [0.468_75, 0.437_5, 0.062_5, 0.125]);
        assert_eq!(pixels_of(middle(rect), size), [511.5, 255.5]);
    }
}
