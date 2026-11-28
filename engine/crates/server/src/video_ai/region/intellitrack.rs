//! `IntelliTrack`'s predictor (the video spec §14.6, D19; Reference Manual 20, pp. 2770, 3234):
//! where a model of points puts the points of a track at each frame, coarsely, for
//! `columbina_track::run_intelli` (the crosshairs of a window of the Color page) and
//! `PatternTracker::step_near` (the patterns of a Tracker of a composition) to find to a
//! fraction of a pixel by Lucas–Kanade, and for Audio Panning to Video (§14.7).
//!
//! - **The models.** Causal `BootsTAPIR` (tapnet's online point tracker) where it is installed:
//!   the points queried at the frame that a way starts from, and stepped through each frame from
//!   there (the frame of the query too, which begins its state, as tapnet's online model is
//!   run). Else `VitTrack`, which follows a box of [`BOX`] pixels about each point from its
//!   template at the frame that the way starts from, the box about where the point was at the
//!   frame before searched for at each frame, and the point hidden where the box found scores
//!   below [`LEAST_SCORE`]. Neither installed: there is no predictor, and the reason is `model`,
//!   with the models that it needs (`{"model": "bootstapir_causal", "or": ["vittrack"]}`).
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

/// The model that the predictor runs where it is installed: causal `BootsTAPIR`.
pub const BOOTSTAPIR: &str = "bootstapir_causal";
/// `BootsTAPIR`'s graph that takes the points at the frame that a way starts from.
const QUERY: &str = "bootstapir_query.onnx";
/// `BootsTAPIR`'s graph that follows them through a frame.
const STEP: &str = "bootstapir_step.onnx";
/// The model that the predictor runs where `BootsTAPIR` is not installed: `VitTrack`.
pub const VITTRACK: &str = "vittrack";
/// `VitTrack`'s one graph.
const VITTRACK_FILE: &str = "object_tracking_vittrack_2023sep.onnx";

/// The side of the box about each point that `VitTrack` follows, in pixels of the frames.
pub const BOX: f64 = 64.0;

/// The least score of the box that `VitTrack` finds for the point in it to be seen: `OpenCV`'s
/// `TrackerVit` takes a target whose score is lower as lost.
pub const LEAST_SCORE: f32 = 0.2;

/// A graph (by its file) of a model run on its inputs: the runtime's run with the predictor's
/// cancel, or a fake in the tests.
type Runs = Box<dyn Fn(&str, &str, Vec<Input>) -> Result<Vec<Output>, InferError> + Send>;

/// Which model a predictor runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Model {
    Tapir,
    Vit,
}

/// What a model keeps of the points between the frames of a way.
enum Kept {
    /// `BootsTAPIR`'s features of the points, and its state.
    Tapir(tapir::Points),
    /// `VitTrack`'s template of the box about each point.
    Vit(Vec<vittrack::Template>),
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
        runs: &Runs,
    ) -> Result<(Way, Vec<Coarse>), InferError> {
        let kept = match model {
            Model::Tapir => {
                let shares: Vec<[f32; 2]> = points.iter().map(|&p| share_of(p, size)).collect();
                let query = |inputs: Vec<Input>| runs(BOOTSTAPIR, QUERY, inputs);
                let step = |inputs: Vec<Input>| runs(BOOTSTAPIR, STEP, inputs);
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
        runs: &Runs,
    ) -> Result<Vec<Coarse>, InferError> {
        let said: Vec<Coarse> = match &mut self.kept {
            Kept::Tapir(kept) => {
                let step = |inputs: Vec<Input>| runs(BOOTSTAPIR, STEP, inputs);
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
                let run = |inputs: Vec<Input>| runs(VITTRACK, VITTRACK_FILE, inputs);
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

/// `IntelliTrack`'s predictor of the places of points, frame by frame (see the module).
pub struct Predictor {
    runs: Runs,
    /// The frames whose pixels the points are in.
    size: (u32, u32),
    model: Model,
    way: Option<Way>,
    failed: Option<String>,
}

impl Predictor {
    /// The predictor of the engine's models, of points in pixels of frames of `size`: `BootsTAPIR`
    /// where it is installed, else `VitTrack`.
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

    /// The predictor of the models of `ai`, its runs ended by `cancel`.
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
        let runs: Runs = Box::new(move |id: &str, graph: &str, inputs: Vec<Input>| {
            ai.run(id, graph, inputs, &cancel)
        });
        Ok(Predictor::with_runs(model, size, runs))
    }

    /// The predictor of `model`, of points in pixels of frames of `size`, its graphs run by
    /// `runs`.
    fn with_runs(model: Model, size: (u32, u32), runs: Runs) -> Predictor {
        Predictor {
            runs,
            size,
            model,
            way: None,
            failed: None,
        }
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
    /// the frame before (or, where a way starts, where they are at `frame`). None where the
    /// model cannot say: it failed, or its run was cancelled.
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
        let said = if let Some(mut way) = going {
            way.go_on(frame, picture, points, self.size, &self.runs)
                .map(|said| (way, said))
        } else {
            Way::begin(self.model, frame, picture, points, self.size, &self.runs)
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
    //! AI is a folder of the test (none loads a library of ONNX Runtime); its ways and places,
    //! over fake runs of the two models' graphs as the video spec §8.2 gives their inputs and
    //! outputs. Written without a build (2026-11-28) and not run yet. The places of `BootsTAPIR`
    //! compared are exact in floats; one bound is a guess until the tests run:
    //!
    //! | bound | value | of |
    //! |---|---|---|
    //! | [`ROUNDING`] | 0.001 pixel | how far a box of `VitTrack` that did not move puts its point |

    #![allow(
        clippy::float_cmp,
        reason = "shares and places that floats hold exactly, compared as they are"
    )]

    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    use columbina_infer::paths::AI_HOME_VARIABLE;
    use columbina_infer::{OutputData, Paths, Registry};

    use super::*;

    /// How far `VitTrack`'s box about a point that did not move puts it from where it was (a
    /// guess until the tests run).
    const ROUNDING: f64 = 0.001;

    /// A registry of the two models of `IntelliTrack`, which pins none of their files: they are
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

    /// The frames of the fakes' pictures: each picture is all of one grey, frame / 100, which a
    /// fake of `BootsTAPIR` reads back from what it is given.
    const SIZE: (u32, u32) = (1024, 512);

    /// The picture of frame `frame` (0 to 100) of [`SIZE`].
    fn picture_of(frame: i64) -> Plane<[f32; 3]> {
        let grey = f32::from(u8::try_from(frame).unwrap()) / 100.0;
        Plane::new(SIZE.0, SIZE.1, [grey; 3])
    }

    /// The frame that a picture given to `BootsTAPIR` (`[1, 256, 256, 3]` of −1..1) tells.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a frame of the tests, from 0 to 100"
    )]
    fn frame_told(frame: &Input) -> i64 {
        let Input::F32 { data, .. } = frame else {
            panic!("a frame of floats")
        };
        (f32::midpoint(data[0], 1.0) * 100.0).round() as i64
    }

    /// The floats and the second dimension (the points) of an input.
    fn floats_of(input: &Input) -> (usize, Vec<f32>) {
        let Input::F32 { shape, data } = input else {
            panic!("an input of floats")
        };
        (shape[1], data.clone())
    }

    /// An output of floats named `name`.
    fn output(name: &str, shape: &[i64], data: Vec<f32>) -> Output {
        Output {
            name: name.to_owned(),
            shape: shape.to_vec(),
            data: OutputData::F32(data),
        }
    }

    /// What a fake was asked, in order: the graph, and the frame that its picture told (none
    /// where it does not tell one).
    type Asked = Arc<Mutex<Vec<(String, Option<i64>)>>>;

    /// What a fake of `BootsTAPIR` gives: point `i` at frame `f` at `[10 + 2f + 40i, 20 + f]` in
    /// pixels of 256, point 1 hidden at frame 13; its run at frame `fails` failed and at frame
    /// `cancelled` cancelled.
    struct TapirFake {
        asked: Asked,
        /// The points that each query was given, in pixels of 256.
        queried: Arc<Mutex<Vec<Vec<f32>>>>,
        fails: Option<i64>,
        cancelled: Option<i64>,
    }

    impl TapirFake {
        fn new() -> TapirFake {
            TapirFake {
                asked: Arc::default(),
                queried: Arc::default(),
                fails: None,
                cancelled: None,
            }
        }

        /// Its runs.
        fn runs(&self) -> Runs {
            let (asked, queried) = (Arc::clone(&self.asked), Arc::clone(&self.queried));
            let (fails, cancelled) = (self.fails, self.cancelled);
            Box::new(move |model: &str, graph: &str, inputs: Vec<Input>| {
                assert_eq!(model, BOOTSTAPIR);
                let frame = frame_told(&inputs[0]);
                asked.lock().unwrap().push((graph.to_owned(), Some(frame)));
                if fails == Some(frame) {
                    return Err(InferError::Run("broken".into()));
                }
                if cancelled == Some(frame) {
                    return Err(InferError::Cancelled);
                }
                let (count, given) = floats_of(&inputs[1]);
                let points = i64::try_from(count).unwrap();
                if graph == QUERY {
                    queried.lock().unwrap().push(given);
                    return Ok(vec![output(
                        "features",
                        &[1, points, 256],
                        vec![0.0; count * 256],
                    )]);
                }
                assert_eq!(graph, STEP);
                let at = |i: usize| {
                    let i = f32::from(u8::try_from(i).unwrap());
                    let f = f32::from(u8::try_from(frame).unwrap());
                    [10.0 + 2.0 * f + 40.0 * i, 20.0 + f]
                };
                let tracks: Vec<f32> = (0..count).flat_map(at).collect();
                let hidden = |i: usize| {
                    if frame == 13 && i == 1 {
                        20.0_f32
                    } else {
                        -20.0
                    }
                };
                Ok(vec![
                    output("tracks", &[1, points, 2], tracks),
                    output("occlusion", &[1, points], (0..count).map(hidden).collect()),
                    output("uncertainty", &[1, points], vec![-20.0; count]),
                    output("state", &[1, points, 512], vec![0.0; count * 512]),
                ])
            })
        }

        /// What it was asked, in order.
        fn asked(&self) -> Vec<(String, Option<i64>)> {
            self.asked.lock().unwrap().clone()
        }
    }

    /// `graph` asked at `frame`, as [`TapirFake::asked`] has it.
    fn ask(graph: &str, frame: i64) -> (String, Option<i64>) {
        (graph.to_owned(), Some(frame))
    }

    /// Where the fake of `BootsTAPIR` puts point `i` at `frame`, in pixels of [`SIZE`]: `[x, y]` of
    /// 256 made shares and those made pixels of 1024 × 512.
    fn tapir_at(i: u8, frame: u8) -> [f64; 2] {
        let (i, f) = (f64::from(i), f64::from(frame));
        let (x, y) = (10.0 + 2.0 * f + 40.0 * i, 20.0 + f);
        [x / 256.0 * 1024.0 - 0.5, y / 256.0 * 512.0 - 0.5]
    }

    #[test]
    fn bootstapir_is_queried_where_a_way_starts_and_stepped_through_each_frame_after() {
        let fake = TapirFake::new();
        let mut predictor = Predictor::with_runs(Model::Tapir, SIZE, fake.runs());
        // Points at the middles of pixels, which are whole pixels of 256.
        let points = [[39.5, 79.5], [199.5, 79.5]];
        let said = predictor.coarse(10, &picture_of(10), &points).unwrap();
        // Where a way starts, the points are where they were given.
        let given: Vec<Coarse> = points
            .iter()
            .map(|&at| Coarse {
                at,
                occluded: false,
            })
            .collect();
        assert_eq!(said, given);
        assert_eq!(fake.asked(), [ask(QUERY, 10), ask(STEP, 10)]);
        assert_eq!(
            *fake.queried.lock().unwrap(),
            [vec![10.0, 40.0, 50.0, 40.0]]
        );
        // Each frame after, a step, its places in pixels of the frames.
        for frame in [11, 12] {
            let said = predictor
                .coarse(i64::from(frame), &picture_of(i64::from(frame)), &points)
                .unwrap();
            let wanted: Vec<Coarse> = [0, 1]
                .map(|i| Coarse {
                    at: tapir_at(i, frame),
                    occluded: false,
                })
                .to_vec();
            assert_eq!(said, wanted, "frame {frame}");
        }
        // A point that the model does not see is hidden.
        let said = predictor.coarse(13, &picture_of(13), &points).unwrap();
        assert_eq!(
            said.iter().map(|c| c.occluded).collect::<Vec<_>>(),
            [false, true]
        );
        assert_eq!(said[1].at, tapir_at(1, 13));
        assert_eq!(
            fake.asked()[2..],
            [ask(STEP, 11), ask(STEP, 12), ask(STEP, 13)]
        );
        // A frame that is not the next one starts a way anew, which may then go back.
        let said = predictor.coarse(20, &picture_of(20), &points).unwrap();
        assert_eq!(said, given);
        let said = predictor.coarse(19, &picture_of(19), &points).unwrap();
        assert_eq!(said[0].at, tapir_at(0, 19));
        assert_eq!(
            fake.asked()[5..],
            [ask(QUERY, 20), ask(STEP, 20), ask(STEP, 19)]
        );
        // So does a call of another count of points.
        let one = [[39.5, 79.5]];
        assert_eq!(
            predictor.coarse(18, &picture_of(18), &one).unwrap()[0].at,
            one[0]
        );
        assert_eq!(fake.asked()[8..], [ask(QUERY, 18), ask(STEP, 18)]);
        assert_eq!(predictor.failed(), None);
        assert_eq!(predictor.model(), BOOTSTAPIR);
    }

    #[test]
    fn a_model_that_fails_says_nothing_from_then_on_and_one_cancelled_starts_its_way_anew() {
        let points = [[39.5, 79.5]];
        let cancelled = TapirFake {
            cancelled: Some(11),
            ..TapirFake::new()
        };
        let mut predictor = Predictor::with_runs(Model::Tapir, SIZE, cancelled.runs());
        assert!(predictor.coarse(10, &picture_of(10), &points).is_some());
        assert_eq!(predictor.coarse(11, &picture_of(11), &points), None);
        assert_eq!(predictor.failed(), None);
        // The way starts anew at the next call, from the points given there.
        let said = predictor.coarse(12, &picture_of(12), &points).unwrap();
        assert_eq!(said[0].at, points[0]);
        assert_eq!(
            cancelled.asked()[2..],
            [ask(STEP, 11), ask(QUERY, 12), ask(STEP, 12)]
        );
        let failing = TapirFake {
            fails: Some(11),
            ..TapirFake::new()
        };
        let mut predictor = Predictor::with_runs(Model::Tapir, SIZE, failing.runs());
        assert!(predictor.coarse(10, &picture_of(10), &points).is_some());
        assert_eq!(predictor.coarse(11, &picture_of(11), &points), None);
        assert_eq!(predictor.failed(), Some("the model failed: broken"));
        // Nothing is asked of it again.
        assert_eq!(predictor.coarse(12, &picture_of(12), &points), None);
        assert_eq!(failing.asked().len(), 3);
        // No points, nothing asked.
        let fake = TapirFake::new();
        let mut predictor = Predictor::with_runs(Model::Tapir, SIZE, fake.runs());
        assert_eq!(predictor.coarse(10, &picture_of(10), &[]), None);
        assert_eq!(fake.asked(), [] as [(String, Option<i64>); 0]);
    }

    /// The runs of a fake of `VitTrack` that finds each box where it was: its score map 1 at the
    /// middle cell of the search (the cell of row 8 and column 8 of 16), nothing elsewhere, with
    /// no offset and the box a quarter of the search's side (64 of 256); but 0.1 at its fourth
    /// run (the second point at the second frame after the first). It keeps how many times it
    /// ran.
    fn vit_fake(asked: &Asked) -> Runs {
        let asked = Arc::clone(asked);
        Box::new(move |model: &str, graph: &str, inputs: Vec<Input>| {
            assert_eq!((model, graph), (VITTRACK, VITTRACK_FILE));
            assert_eq!(inputs.len(), 2, "the template and the search");
            let mut runs = asked.lock().unwrap();
            runs.push((graph.to_owned(), None));
            let cells = 16 * 16;
            let middle = 8 * 16 + 8;
            let mut scores = vec![0.0_f32; cells];
            scores[middle] = if runs.len() == 4 { 0.1 } else { 1.0 };
            let mut sizes = vec![0.0_f32; 2 * cells];
            sizes[middle] = 0.25;
            sizes[cells + middle] = 0.25;
            Ok(vec![
                output("score_map", &[1, 1, 16, 16], scores),
                output("size_map", &[1, 2, 16, 16], sizes),
                output("offset_map", &[1, 2, 16, 16], vec![0.0; 2 * cells]),
            ])
        })
    }

    #[test]
    fn vittrack_follows_a_box_of_64_pixels_about_each_point_and_hides_one_that_it_scores_low() {
        let asked = Asked::default();
        let mut predictor = Predictor::with_runs(Model::Vit, SIZE, vit_fake(&asked));
        assert_eq!(predictor.model(), VITTRACK);
        let points = [[300.0, 200.0], [700.0, 300.0]];
        // The templates are made where the way starts: nothing runs there.
        let said = predictor.coarse(0, &picture_of(0), &points).unwrap();
        assert_eq!(said.iter().map(|c| c.at).collect::<Vec<_>>(), points);
        assert_eq!(*asked.lock().unwrap(), [] as [(String, Option<i64>); 0]);
        // Each frame after, one run a point, the box found where it was.
        for frame in [1, 2] {
            let said = predictor
                .coarse(frame, &picture_of(frame), &points)
                .unwrap();
            for (found, was) in said.iter().zip(points) {
                let off = (found.at[0] - was[0]).hypot(found.at[1] - was[1]);
                assert!(off < ROUNDING, "frame {frame}: {found:?}");
            }
            // The second point's box scores low at the second frame: it is hidden there.
            let hidden: Vec<bool> = said.iter().map(|c| c.occluded).collect();
            assert_eq!(hidden, [false, frame == 2], "frame {frame}");
        }
        assert_eq!(asked.lock().unwrap().len(), 4);
    }
}
