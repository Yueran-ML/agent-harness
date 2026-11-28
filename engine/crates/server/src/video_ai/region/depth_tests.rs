//! The tests of the engine of Depth Map and Relight (video spec §14.3, §14.4): the depth of DA2-S
//! made to agree with the frame before and smoothed, the windows of VDA-S, the items of the two
//! series and their planes, the bars of a frame and Blanking Regions, Map Finesse, the series that
//! the jobs write and `series_ids` names, what the project wants, the lanes, and what a draw
//! finds; with fake models and synthetic pictures, never a model file nor a card.
//!
//! Guessed bounds (each a guess until the verification pass runs them):
//!
//! | test | bound | why |
//! |---|---|---|
//! | `the_depth_of_each_frame_is_aligned_to_the_one_before_it_by_scale_and_shift` | 1e-4 | a fit of least squares in `f64` of two depths resized alike, held in `f32` |
//! | the items | 1 / 65535 | what a `u16` keeps of 0..1 |
//! | the planes of depth | 1e-3 | what a half float keeps of 0..1 |
//! | `contract_and_expand_…`, the post filter | 0.05 of a step of 1 | a smoothing whose spatial sigma is 2 pixels across an edge 10 times its range sigma |

#![allow(
    clippy::float_cmp,
    reason = "depths that the formulas give exactly are compared to the bit"
)]

use std::cell::Cell;
use std::sync::atomic::AtomicBool;

use columbina_compose::grade::effects::PlaneKind;
use columbina_infer::OutputData;
use columbina_media::photo::float_of_half;
use columbina_model::grade::ai::{LightKind, ObjectRemoval};
use columbina_model::grade::{Grade, Link, Node, NodeKind, Port, OUTPUT, SOURCE};
use columbina_model::Composition;

use super::*;
use crate::video_ai::jobs::VideoJobs;

/// How far the depth of a frame made to agree with the one before may be from it.
const ALIGNED: f32 = 1e-4;

/// How far a depth of an item may be from what it was made of.
const KEPT: f32 = 1.0 / 65535.0;

/// How far a depth of a plane may be from its item's.
const HALF: f32 = 1e-3;

/// How far Map Finesse may leave a value from what it is to be.
const FINESSE: f32 = 0.05;

/// A job of this module, as the tests run it.
type Job = fn(
    &mut VideoJobContext<'_>,
    &Project,
    &Value,
    &dyn Models,
    &mut Opener<'_>,
) -> Result<JobOutcome, JobFailure>;

/// The models of the tests: which run on the card, which are installed, and the depth that
/// DA2-S gives at its `n`th run at each place across (a share); `MoGe`-2 finds a surface facing
/// the viewer everywhere.
struct Fakes {
    card: Vec<&'static str>,
    present: Vec<&'static str>,
    da2: fn(usize, f32) -> f32,
    runs: Cell<usize>,
}

impl Fakes {
    /// Every model installed, none on the card, DA2-S giving `da2`.
    fn with(da2: fn(usize, f32) -> f32) -> Fakes {
        Fakes {
            card: Vec::new(),
            present: vec![DA2_MODEL, VDA_MODEL, MOGE_MODEL],
            da2,
            runs: Cell::new(0),
        }
    }
}

/// An output of the fakes, of `name`, `shape` and `data`.
fn output(name: &str, shape: &[usize], data: Vec<f32>) -> Output {
    Output {
        name: name.to_owned(),
        shape: shape.iter().map(|side| *side as i64).collect(),
        data: OutputData::F32(data),
    }
}

impl Models for Fakes {
    fn device(&self, model: &str) -> Device {
        if self.card.iter().any(|each| *each == model) {
            Device::Gpu
        } else {
            Device::Cpu
        }
    }

    fn installed(&self, model: &str) -> bool {
        self.present.iter().any(|each| *each == model)
    }

    fn infer(
        &self,
        model: &str,
        _graph: &str,
        inputs: Vec<Input>,
        _cancel: &Cancel,
    ) -> Result<Vec<Output>, InferError> {
        let shape = inputs
            .first()
            .map(|input| input.shape().to_vec())
            .unwrap_or_default();
        let &[_, _, height, width] = shape.as_slice() else {
            return Err(InferError::Run(format!("no picture was given to {model}")));
        };
        let pixels = width * height;
        match model {
            DA2_MODEL => {
                let run = self.runs.get();
                self.runs.set(run + 1);
                let depth = self.da2;
                let data = (0..pixels)
                    .map(|at| depth(run, (at % width) as f32 / width as f32))
                    .collect();
                Ok(vec![output("predicted_depth", &[1, height, width], data)])
            }
            MOGE_MODEL => {
                // MoGe's own axes: a surface that faces the camera points back at it.
                let normal = (0..pixels).flat_map(|_| [0.0, 0.0, -1.0]).collect();
                Ok(vec![
                    output("points", &[1, height, width, 3], vec![0.0; 3 * pixels]),
                    output("normal", &[1, height, width, 3], normal),
                    output("mask", &[1, height, width], vec![1.0; pixels]),
                    output("metric_scale", &[1], vec![1.0]),
                ])
            }
            other => Err(InferError::Missing(other.to_owned())),
        }
    }
}

/// A picture of `width` × `height` whose pixel at `(x, y)` is `at(x, y)`.
fn picture(width: u32, height: u32, at: impl Fn(u32, u32) -> [f32; 3]) -> Plane<[f32; 3]> {
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            data.push(at(x, y));
        }
    }
    Plane {
        width,
        height,
        data,
    }
}

/// The picture of every frame of the tests: 32 × 18 of greys that rise across.
fn still_frame(_frame: i64) -> Plane<[f32; 3]> {
    picture(32, 18, |x, _| [0.3 + 0.4 * x as f32 / 31.0; 3])
}

/// The pictures of a media of the tests: `count` frames, each made by `of`.
struct Synthetic {
    count: i64,
    of: fn(i64) -> Plane<[f32; 3]>,
}

impl Pictures for Synthetic {
    fn at(&mut self, frame: i64) -> Option<Plane<[f32; 3]>> {
        (0..self.count).contains(&frame).then(|| (self.of)(frame))
    }
}

/// The parts of an engine of the tests, its derived cache in memory, and what they live by.
fn test_parts() -> (tempfile::TempDir, tokio::runtime::Runtime, Arc<VideoParts>) {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let playing = Arc::new(AtomicBool::new(false));
    let parts = VideoParts::for_tests(dir.path(), Arc::new(VideoJobs::new()), &runtime, &playing);
    (dir, runtime, parts)
}

/// The sample project, the grade of its clip `c1` one corrector `n1` whose effect is `effect`,
/// its media of the identity `digest` (each test its own, as planes are kept for every engine).
fn project_with(effect: NodeEffect, digest: &str) -> Project {
    let mut node = Node::corrector("n1");
    if let NodeKind::Corrector(corrector) = &mut node.kind {
        corrector.effect = Some(effect);
    }
    let link = |from: &str, to: &str| Link {
        from: from.into(),
        to: to.into(),
        kind: Port::Rgb,
        input: 0,
    };
    let mut project = Project::sample();
    project.timelines[0].tracks[0].clips[0].grade = Grade {
        nodes: vec![node],
        links: vec![link(SOURCE, "n1"), link("n1", OUTPUT)],
    };
    digest.clone_into(&mut project.media[0].identity.digest);
    project
}

/// The target of node `n1` of the grade of clip `c1`.
fn grade_target() -> Value {
    json!({"grade": {"level": "clip", "timeline": "t1", "clip": "c1"}, "node": "n1"})
}

/// `job` of `params` run on `project` by `models`, the pictures of its media still frames.
fn run_job(
    parts: &Arc<VideoParts>,
    job: Job,
    project: &Project,
    params: &Value,
    models: &dyn Models,
) -> Result<JobOutcome, JobFailure> {
    let mut told = |_: Progress| {};
    let never = || false;
    let mut context =
        VideoJobContext::for_tests("vj1", DEPTH, Arc::clone(parts), &mut told, &never);
    let mut open = |_: &Project, _: &Media| -> Result<Box<dyn Pictures>, JobFailure> {
        Ok(Box::new(Synthetic {
            count: 250,
            of: still_frame,
        }))
    };
    job(&mut context, project, params, models, &mut open)
}

/// That `named` names, in order, series of media `m1` of the kinds of `wanted`, each holding
/// the frames of its run.
#[track_caller]
fn assert_held(parts: &VideoParts, named: &[(Id, SeriesId)], wanted: &[(&str, [i64; 2])]) {
    assert_eq!(named.len(), wanted.len(), "{named:?}");
    for ((media, id), (kind, run)) in named.iter().zip(wanted) {
        assert_eq!((media.as_str(), id.kind), ("m1", *kind));
        let series = Series::open(&parts.stores, id, CHUNK, ENCODING).unwrap();
        assert_eq!(series.done().runs(), [*run]);
    }
}

/// What is asked of node `n1` of clip `c1` of `project`, of `kind` at source frame `frame`.
fn ask_of(project: &Project, kind: PlaneKind, frame: i64, wanted: Wanted) -> PlaneAsk<'_> {
    PlaneAsk {
        project,
        timeline: "t1",
        clip: &project.timelines[0].tracks[0].clips[0],
        node: "n1",
        fusion: false,
        media: &project.media[0],
        frame,
        stabilize: None,
        kind,
        wanted,
    }
}

#[test]
fn the_depth_of_each_frame_is_aligned_to_the_one_before_it_by_scale_and_shift() {
    // The second run gives twice the depth and a half more: of a scale and a shift of its own.
    let fakes = Fakes::with(
        |run, across| {
            if run == 0 {
                across
            } else {
                2.0 * across + 0.5
            }
        },
    );
    let cancel = Cancel::new();
    let run = |inputs: Vec<Input>| fakes.infer(DA2_MODEL, DA2_FILE, inputs, &cancel);
    let still = still_frame(0);
    let mut chain = Chain::default();
    let first = chain.next(models_depth::da2(&still, &run).unwrap(), luma_of(&still));
    let raw = models_depth::da2(&still, &run).unwrap();
    assert!(raw
        .data
        .iter()
        .zip(&first.data)
        .all(|(a, b)| (a - b).abs() > 0.4));
    // Nothing moved: the fit undoes the scale and the shift, and the smoothing keeps it.
    let second = chain.next(raw, luma_of(&still));
    let worst = first
        .data
        .iter()
        .zip(&second.data)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < ALIGNED, "{worst}");
    // A frame of another size begins again.
    let small = picture(16, 9, |_, _| [0.5; 3]);
    let other = models_depth::da2(&small, &run).unwrap();
    assert_eq!(chain.next(other.clone(), luma_of(&small)), other);
}

#[test]
fn still_pixels_are_smoothed_as_filter_ema_smooths_and_moved_ones_take_their_new_depth() {
    let plane = |data: Vec<f32>| Plane {
        width: 3,
        height: 1,
        data,
    };
    // The luma of a pixel still, of one moved half way, and of one moved.
    let moved = moved_of(&plane(vec![0.5, 0.55, 0.9]), &plane(vec![0.5, 0.5, 0.5]));
    assert_eq!(moved.data[0], 0.0);
    assert!((moved.data[1] - 0.5).abs() < 1e-5);
    assert_eq!(moved.data[2], 1.0);
    let smoothed = smoothed_of(
        &plane(vec![0.6, 0.6, 0.6]),
        &plane(vec![0.2, 0.2, 0.2]),
        &moved,
    );
    let ema = columbina_ai::filter::ema(&[0.2, 0.6], f64::from(SMOOTHING));
    assert!((f64::from(smoothed.data[0]) - ema[1]).abs() < 1e-6);
    let share = own_share(moved.data[1]);
    assert!((smoothed.data[1] - (share * 0.6 + (1.0 - share) * 0.2)).abs() < 1e-6);
    assert!((smoothed.data[2] - 0.6).abs() < 1e-6);
    // Normals are smoothed alike, and made unit again.
    let facing = Plane {
        width: 1,
        height: 1,
        data: vec![[0.0, 0.0, 1.0]],
    };
    let turned = Plane {
        width: 1,
        height: 1,
        data: vec![[1.0, 0.0, 0.0]],
    };
    let still = Plane {
        width: 1,
        height: 1,
        data: vec![0.0],
    };
    let [x, y, z] = smoothed_normals(&turned, &facing, &still).data[0];
    assert!(((x * x + y * y + z * z).sqrt() - 1.0).abs() < 1e-5);
    assert!((x / z - SMOOTHING / (1.0 - SMOOTHING)).abs() < 1e-5);
}

#[test]
fn the_job_of_depth_makes_each_frame_once_and_goes_on_from_what_its_series_holds() {
    let (_dir, _runtime, parts) = test_parts();
    let fakes = Fakes::with(|run, across| across + run as f32 * 0.01);
    let project = project_with(
        NodeEffect::DepthMap(DepthMap {
            quality: Quality::Faster,
            ..DepthMap::default()
        }),
        &"7".repeat(64),
    );
    let first = json!({"kind": DEPTH, "target": grade_target(), "frames": [0, 5]});
    let made = run_job(&parts, depth_job, &project, &first, &fakes).unwrap();
    assert_eq!(made.result, json!({"done": [[0, 5]]}));
    assert_eq!(fakes.runs.get(), 6);
    // Asked again, nothing is made; asked further, only what it lacks.
    run_job(&parts, depth_job, &project, &first, &fakes).unwrap();
    assert_eq!(fakes.runs.get(), 6);
    let further = json!({"kind": DEPTH, "target": grade_target(), "frames": [0, 9]});
    let made = run_job(&parts, depth_job, &project, &further, &fakes).unwrap();
    assert_eq!(made.result, json!({"done": [[0, 9]]}));
    assert_eq!(fakes.runs.get(), 10);
    assert_eq!(made.changes, [] as [Value; 0]);
}

#[test]
fn windows_of_vda_hold_32_frames_each_sharing_10_with_the_one_before() {
    let window = |start: i64, end: i64, shared: usize| Window { start, end, shared };
    assert_eq!(
        windows_of(0, 99, 0),
        [
            window(0, 31, 0),
            window(22, 53, 10),
            window(44, 75, 10),
            window(66, 97, 10),
            window(88, 99, 10)
        ]
    );
    // A run after frames that the series holds shares them with its first window.
    assert_eq!(windows_of(40, 49, 10), [window(30, 49, 10)]);
    assert_eq!(windows_of(40, 49, 3), [window(37, 49, 3)]);
    assert_eq!(windows_of(5, 5, 0), [window(5, 5, 0)]);
    assert_eq!(windows_of(5, 4, 0), [] as [Window; 0]);
}

#[test]
fn each_window_of_vda_is_given_the_depths_of_the_frames_it_shares_and_writes_them_again() {
    let (_dir, _runtime, parts) = test_parts();
    let id = SeriesId::new(DEPTH, &"6".repeat(64), json!({"test": "windows"}));
    let series = Series::open(&parts.stores, &id, CHUNK, ENCODING).unwrap();
    let mut pictures = Synthetic {
        count: 250,
        of: still_frame,
    };
    // Of each window: how many pictures it was given, and the first depth of each it shares.
    let mut given: Vec<(usize, Vec<f32>)> = Vec::new();
    let mut windows = 0_usize;
    // Each window's depths a ramp across, rising in the first and falling in the second, of a
    // level of its number and of the place of the frame in it.
    let mut depth_of = |window: &[Plane<[f32; 3]>],
                        shared: &[Plane<f32>]|
     -> Result<Vec<Plane<f32>>, InferError> {
        given.push((
            window.len(),
            shared.iter().map(|depth| depth.data[0]).collect(),
        ));
        let rising = windows % 2 == 0;
        let made = window
            .iter()
            .enumerate()
            .map(|(offset, frame)| {
                let level = (windows * 100 + offset) as f32;
                let data = (0..frame.width * frame.height)
                    .map(|at| {
                        let across = (at % frame.width) as f32 / frame.width as f32;
                        if rising {
                            level + across
                        } else {
                            level - across
                        }
                    })
                    .collect();
                Plane {
                    width: frame.width,
                    height: frame.height,
                    data,
                }
            })
            .collect();
        windows += 1;
        Ok(made)
    };
    let mut held = Ranges::new();
    let mut told = |_: Progress| {};
    let never = || false;
    let mut context =
        VideoJobContext::for_tests("vj2", DEPTH, Arc::clone(&parts), &mut told, &never);
    better(
        &mut context,
        &mut pictures,
        &series,
        &[[0, 49]],
        &mut held,
        &mut depth_of,
    )
    .unwrap();
    assert_eq!(held.runs(), [[0, 49]]);
    // Two windows, 0 to 31 and 22 to 49: the second given the depths of 22 to 31 of the first.
    assert_eq!(given.len(), 2);
    assert_eq!(given[0], (32, Vec::new()));
    let shared: Vec<f32> = (22..32).map(|offset| offset as f32).collect();
    assert_eq!(given[1], (28, shared));
    // A frame shared is written as the second window made it (falling: near at the left), one of
    // the first alone as the first did.
    let first_pixel = |frame: i64| {
        let bytes = series.get(frame).unwrap().unwrap();
        depth_item(&bytes).unwrap().values[0]
    };
    assert!(first_pixel(25) > 0.9, "{}", first_pixel(25));
    assert!(first_pixel(10) < 0.1, "{}", first_pixel(10));
}

#[test]
fn an_item_of_depth_spans_the_range_of_its_frame_from_far_at_0_to_near_at_1_and_keeps_its_bars() {
    let depth = Plane {
        width: 100,
        height: 1,
        data: (0..100).map(|x| x as f32).collect(),
    };
    let item = depth_item(&depth_bytes(&depth, Bars::default())).unwrap();
    assert_eq!(
        (item.width, item.height, item.bars),
        (100, 1, Bars::default())
    );
    // Its 1st hundredth (1) is 0 and its 99th (98) is 1; those beyond are held there.
    for (x, wanted) in [(0, 0.0), (1, 0.0), (50, 49.0 / 97.0), (98, 1.0), (99, 1.0)] {
        assert!(
            (item.values[x] - wanted).abs() <= KEPT,
            "{x}: {}",
            item.values[x]
        );
    }
    // The bars are kept, and left out of the range: of 10 to 99, its hundredths are 11 and 98.
    let barred = Bars {
        left: 10,
        ..Bars::default()
    };
    let item = depth_item(&depth_bytes(&depth, barred)).unwrap();
    assert_eq!(item.bars, barred);
    assert!(item.values[11].abs() <= KEPT);
    assert!((item.values[98] - 1.0).abs() <= KEPT);
    // Its plane: as half floats, its bars 0 where they are handled automatically.
    let plane = depth_bitmap(&item, &Finish::LIGHT, 3);
    assert_eq!(
        (plane.width, plane.height, plane.format),
        (100, 1, PlaneFormat::R16Float)
    );
    let at = |x: usize| {
        float_of_half(u16::from_le_bytes([
            plane.bytes[2 * x],
            plane.bytes[2 * x + 1],
        ]))
    };
    assert_eq!(at(5), 0.0);
    assert!((at(98) - 1.0).abs() <= HALF);
    assert!((at(50) - item.values[50]).abs() <= HALF);
    // A flat depth spans nothing: far everywhere. An empty item is no item.
    let flat = Plane {
        width: 4,
        height: 1,
        data: vec![0.5; 4],
    };
    assert_eq!(
        depth_item(&depth_bytes(&flat, Bars::default()))
            .unwrap()
            .values,
        [0.0; 4]
    );
    assert!(depth_item(&[]).is_none());
}

#[test]
fn an_item_of_normals_keeps_them_facing_the_viewer_and_its_plane_is_their_colour() {
    let normals = Plane {
        width: 3,
        height: 1,
        data: vec![[0.0, 0.0, 1.0], [0.6, 0.0, 0.8], [0.0, 0.6, -0.8]],
    };
    let bars = Bars {
        right: 1,
        ..Bars::default()
    };
    let item = normals_item(&normals_bytes(&normals, bars)).unwrap();
    assert_eq!(item.bars, bars);
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4);
    assert!(near(item.normals[0], [0.0, 0.0, 1.0]));
    assert!(near(item.normals[1], [0.6, 0.0, 0.8]));
    // One turned away from the viewer is laid on the edge of facing it.
    assert!(near(item.normals[2], [0.0, 1.0, 0.0]));
    let plane = normals_bitmap(&item, 9);
    assert_eq!(plane.format, PlaneFormat::Rgba8);
    assert_eq!(&plane.bytes[..4], &[128, 128, 255, 255]);
    assert_eq!(&plane.bytes[4..8], &[204, 128, 230, 255]);
    // In the bar, no alpha.
    assert_eq!(plane.bytes[11], 0);
}

#[test]
fn bars_of_black_at_the_edges_of_a_frame_are_found_and_a_black_frame_has_none() {
    // The top 2 rows and the bottom 3 black but for a speck, the rest grey.
    let letterboxed = picture(200, 10, |x, y| {
        if (2..7).contains(&y) {
            [0.4; 3]
        } else if (x, y) == (5, 0) {
            [0.5; 3]
        } else {
            [0.01; 3]
        }
    });
    assert_eq!(
        bars_of(&letterboxed),
        Bars {
            top: 2,
            bottom: 3,
            ..Bars::default()
        }
    );
    let pillarboxed = picture(200, 10, |x, _| {
        if (30..170).contains(&x) {
            [0.4; 3]
        } else {
            [0.0; 3]
        }
    });
    assert_eq!(
        bars_of(&pillarboxed),
        Bars {
            left: 30,
            right: 30,
            ..Bars::default()
        }
    );
    // Black through: no bars. A bar takes at most four tenths of its side.
    assert_eq!(bars_of(&picture(200, 10, |_, _| [0.0; 3])), Bars::default());
    let mostly = picture(200, 10, |_, y| if y < 9 { [0.0; 3] } else { [0.4; 3] });
    assert_eq!(bars_of(&mostly).top, 4);
}

#[test]
fn blanking_regions_make_the_bars_the_crop_within_them_or_the_crop_0_on_the_plane() {
    // A depth of 1 everywhere of 10 × 10, its top 2 rows a bar.
    let item = DepthItem {
        width: 10,
        height: 10,
        values: vec![1.0; 100],
        bars: Bars {
            top: 2,
            ..Bars::default()
        },
    };
    let zeros = |blanking: Blanking, crop: [f64; 4]| -> Vec<(usize, usize)> {
        let finish = Finish {
            blanking,
            crop,
            ..Finish::LIGHT
        };
        let plane = depth_bitmap(&item, &finish, 1);
        (0..100_usize)
            .filter(|at| plane.bytes[2 * at..2 * at + 2] == [0, 0])
            .map(|at| (at % 10, at / 10))
            .collect()
    };
    assert_eq!(zeros(Blanking::Entire, [0.0; 4]), [] as [(usize, usize); 0]);
    let automatic = zeros(Blanking::Automatic, [0.25; 4]);
    assert_eq!(automatic.len(), 20);
    assert!(automatic.iter().all(|&(_, y)| y < 2));
    // Manual Cropping: the crop alone, whatever the bars.
    let manual = zeros(Blanking::Manual, [0.2, 0.0, 0.0, 0.0]);
    assert_eq!(manual.len(), 20);
    assert!(manual.iter().all(|&(x, _)| x < 2));
    // Auto + Extra Crop: the bars, and the crop of what is within them.
    let both = zeros(Blanking::AutomaticCrop, [0.0, 0.0, 0.0, 0.25]);
    assert_eq!(both.len(), 40);
    assert!(both.iter().all(|&(_, y)| y < 2 || y >= 8));
}

#[test]
fn contract_and_expand_erode_and_dilate_a_map_and_blur_and_the_post_filter_smooth_it() {
    // 100 × 100: 0 left of the middle and 1 from it, so that 100 of a control reaches 2 pixels.
    let step = |x: usize| if x < 50 { 0.0 } else { 1.0 };
    let finished_by = |finish: Finish, left: &dyn Fn(usize) -> f32| -> Vec<f32> {
        let mut values: Vec<f32> = (0..100 * 100)
            .map(|at| {
                let x = at % 100;
                if x < 50 {
                    left(x)
                } else {
                    1.0
                }
            })
            .collect();
        finished(&mut values, 100, 100, &finish);
        values[50 * 100..51 * 100].to_vec()
    };
    let none = Finish {
        blanking: Blanking::Entire,
        ..Finish::LIGHT
    };
    let flat = |_: usize| 0.0;
    let row = finished_by(none, &flat);
    assert!((0..100).all(|x| row[x] == step(x)));
    // Expand: the near side grows by two pixels; Contract: it shrinks by two.
    let grown = finished_by(
        Finish {
            contract: 100.0,
            ..none
        },
        &flat,
    );
    assert_eq!((grown[47], grown[48]), (0.0, 1.0));
    let shrunk = finished_by(
        Finish {
            contract: -100.0,
            ..none
        },
        &flat,
    );
    assert_eq!((shrunk[51], shrunk[52]), (0.0, 1.0));
    // Blur: the step is softened near the edge, and left far from it.
    let blurred = finished_by(
        Finish {
            blur: 100.0,
            ..none
        },
        &flat,
    );
    assert!(blurred[49] > FINESSE && blurred[49] < 1.0 - FINESSE);
    assert!(blurred[10].abs() < 1e-5 && (blurred[90] - 1.0).abs() < 1e-5);
    // Post Filter: noise within the far side is smoothed, the edge between the sides kept.
    let noisy = |x: usize| if x % 2 == 0 { 0.22 } else { 0.18 };
    let posted = finished_by(
        Finish {
            post_filter: 100.0,
            ..none
        },
        &noisy,
    );
    assert!((posted[20] - 0.2).abs() < 0.02 - 1e-3, "{}", posted[20]);
    assert!(posted[48] < 0.2 + FINESSE && posted[51] > 1.0 - FINESSE);
}

#[test]
fn the_series_that_series_ids_names_are_those_that_the_jobs_write() {
    let (_dir, _runtime, parts) = test_parts();
    let fakes = Fakes::with(|_, across| across);
    // The depth of Faster.
    let deep = project_with(
        NodeEffect::DepthMap(DepthMap {
            quality: Quality::Faster,
            ..DepthMap::default()
        }),
        &"1".repeat(64),
    );
    let params = json!({"kind": DEPTH, "target": grade_target(), "frames": [0, 3]});
    let made = run_job(&parts, depth_job, &deep, &params, &fakes).unwrap();
    assert_eq!(made.result, json!({"done": [[0, 3]]}));
    let named = series_ids_with(&fakes, &deep, &params).unwrap();
    assert_held(&parts, &named, &[(DEPTH, [0, 3])]);
    // The surfaces of the depth of a Relight of Faster: the depth is made too.
    let relit = project_with(
        NodeEffect::Relight(Box::new(Relight {
            quality: Quality::Faster,
            ..Relight::default()
        })),
        &"2".repeat(64),
    );
    let params = json!({"kind": NORMALS, "target": grade_target(), "frames": [2, 4]});
    let made = run_job(&parts, normals_job, &relit, &params, &fakes).unwrap();
    assert_eq!(made.result, json!({"done": [[2, 4]]}));
    let named = series_ids_with(&fakes, &relit, &params).unwrap();
    assert_held(&parts, &named, &[(NORMALS, [2, 4]), (DEPTH, [2, 4])]);
    // By MoGe-2, of Better with Use Internal: its series alone.
    let internal = project_with(
        NodeEffect::Relight(Box::new(Relight {
            quality: Quality::Better,
            surface: SurfaceSource::Internal,
            ..Relight::default()
        })),
        &"3".repeat(64),
    );
    let made = run_job(&parts, normals_job, &internal, &params, &fakes).unwrap();
    assert_eq!(made.result, json!({"done": [[2, 4]]}));
    let named = series_ids_with(&fakes, &internal, &params).unwrap();
    assert_held(&parts, &named, &[(NORMALS, [2, 4])]);
    assert_eq!(named[0].1.settings["model"], json!(MOGE_MODEL));
    // A job of the surfaces of a Depth Map is refused.
    let refused = series_ids_with(&fakes, &deep, &params).unwrap_err();
    assert_eq!(refused.data, Some(json!({"reason": "params"})));
}

#[test]
fn better_on_the_processor_is_made_by_the_model_of_faster_and_says_vda_cpu() {
    let (_dir, _runtime, parts) = test_parts();
    let mut fakes = Fakes::with(|_, across| across);
    let best = project_with(NodeEffect::DepthMap(DepthMap::default()), &"8".repeat(64));
    let params = json!({"kind": DEPTH, "target": grade_target(), "frames": [0, 1]});
    let made = run_job(&parts, depth_job, &best, &params, &fakes).unwrap();
    assert_eq!(made.result, json!({"done": [[0, 1]], "reason": "vda_cpu"}));
    let named = series_ids_with(&fakes, &best, &params).unwrap();
    let settings = &named[0].1.settings;
    assert_eq!(
        (
            &settings["model"],
            &settings["quality"],
            &settings["device"]
        ),
        (&json!(DA2_MODEL), &json!("faster"), &json!("cpu"))
    );
    // Where VDA-S runs on the card, Better is its own.
    fakes.card = vec![VDA_MODEL];
    let named = series_ids_with(&fakes, &best, &params).unwrap();
    let settings = &named[0].1.settings;
    assert_eq!(
        (
            &settings["model"],
            &settings["quality"],
            &settings["device"]
        ),
        (&json!(VDA_MODEL), &json!("better"), &json!("gpu"))
    );
    // A model that is not installed fails the job at once, naming it.
    fakes.card.clear();
    fakes.present.clear();
    let fresh = json!({"kind": DEPTH, "target": grade_target(), "frames": [5, 6]});
    let failure = run_job(&parts, depth_job, &best, &fresh, &fakes)
        .err()
        .unwrap();
    assert_eq!(
        (failure.reason, failure.result),
        ("model", Some(json!({"model": DA2_MODEL})))
    );
}

#[test]
fn the_project_wants_a_job_of_each_node_of_depth_or_light_on_a_clip_of_a_track_that_is_on() {
    assert_eq!(wanted(&Project::sample()), [] as [Value; 0]);
    let of_depth = json!({"kind": DEPTH, "target": grade_target()});
    let of_normals = json!({"kind": NORMALS, "target": grade_target()});
    let deep = project_with(NodeEffect::DepthMap(DepthMap::default()), &"9".repeat(64));
    assert_eq!(wanted(&deep), std::slice::from_ref(&of_depth));
    // A directional light wants its surfaces; a spotlight its depth too.
    let lit = project_with(NodeEffect::Relight(Box::default()), &"9".repeat(64));
    assert_eq!(wanted(&lit), std::slice::from_ref(&of_normals));
    let spot = project_with(
        NodeEffect::Relight(Box::new(Relight {
            light: LightKind::Spot,
            ..Relight::default()
        })),
        &"9".repeat(64),
    );
    assert_eq!(wanted(&spot), [of_normals, of_depth]);
    // A track that is off, a clip that is off, or a node that is off, wants none.
    let mut off = deep.clone();
    off.timelines[0].tracks[0].enabled = false;
    assert_eq!(wanted(&off), [] as [Value; 0]);
    let mut off = deep.clone();
    off.timelines[0].tracks[0].clips[0].enabled = false;
    assert_eq!(wanted(&off), [] as [Value; 0]);
    let mut off = deep.clone();
    off.timelines[0].tracks[0].clips[0].grade.nodes[0].enabled = false;
    assert_eq!(wanted(&off), [] as [Value; 0]);
    // A node of a composition, by its target; the grade of a clip with a composition wants none.
    let mut fused = deep;
    let mut composition = Composition::default();
    composition.nodes.push(columbina_model::fusion::Node::new(
        "d1",
        columbina_model::fusion::Kind::DepthMap,
    ));
    fused.timelines[0].tracks[0].clips[0].fusion = Some(composition);
    assert_eq!(
        wanted(&fused),
        [
            json!({"kind": DEPTH, "target": {"fusion": {"timeline": "t1", "clip": "c1", "node": "d1"}}})
        ]
    );
}

#[test]
fn a_job_runs_on_the_card_where_a_model_that_it_may_run_runs_there() {
    let depth = json!({"kind": DEPTH});
    let normals = json!({"kind": NORMALS});
    let mut fakes = Fakes::with(|_, across| across);
    assert_eq!(
        (lane_with(&fakes, &depth), lane_with(&fakes, &normals)),
        (Lane::Cpu, Lane::Cpu)
    );
    fakes.card = vec![MOGE_MODEL];
    assert_eq!(
        (lane_with(&fakes, &depth), lane_with(&fakes, &normals)),
        (Lane::Cpu, Lane::Gpu)
    );
    fakes.card = vec![DA2_MODEL];
    assert_eq!(
        (lane_with(&fakes, &depth), lane_with(&fakes, &normals)),
        (Lane::Gpu, Lane::Gpu)
    );
}

#[test]
fn a_plane_is_pending_while_the_hooks_are_off_ready_where_its_frame_is_held_and_asks_where_not() {
    let (_dir, _runtime, parts) = test_parts();
    let project = project_with(
        NodeEffect::DepthMap(DepthMap {
            quality: Quality::Faster,
            ..DepthMap::default()
        }),
        &"4".repeat(64),
    );
    let ask = ask_of(&project, PlaneKind::Depth, 7, Wanted::Preview);
    assert!(matches!(
        depth_plane(&Hooks::default(), &ask, Quality::Faster),
        Found::Pending
    ));
    let hooks = Hooks::default();
    hooks.attach(&parts);
    // Not held: pending, and its job asked as the engine's own.
    assert!(matches!(
        depth_plane(&hooks, &ask, Quality::Faster),
        Found::Pending
    ));
    let listed = parts.jobs.list();
    assert!(listed.iter().any(|job| job["kind"] == DEPTH), "{listed:?}");
    // Held: the plane of its item, kept by its id.
    let way = DepthWay::of(parts.ai.as_ref(), Quality::Faster);
    let id = depth_id(&project, &project.media[0], way);
    let series = Series::open(&parts.stores, &id, CHUNK, ENCODING).unwrap();
    let depth = Plane {
        width: 8,
        height: 4,
        data: (0..32).map(|at| (at % 8) as f32).collect(),
    };
    series
        .put(7, &depth_bytes(&depth, Bars::default()))
        .unwrap();
    series.flush().unwrap();
    let Found::Ready(plane) = depth_plane(&hooks, &ask, Quality::Faster) else {
        panic!("the frame is held");
    };
    assert_eq!(
        (plane.width, plane.height, plane.format),
        (8, 4, PlaneFormat::R16Float)
    );
    let Found::Ready(again) = depth_plane(&hooks, &ask, Quality::Faster) else {
        panic!("the frame is held");
    };
    assert!(Arc::ptr_eq(&plane, &again));
    // A frame whose picture could not be read has no plane.
    series.put(8, &[]).unwrap();
    series.flush().unwrap();
    let empty = ask_of(&project, PlaneKind::Depth, 8, Wanted::Preview);
    assert!(matches!(
        depth_plane(&hooks, &empty, Quality::Faster),
        Found::Off
    ));
    // The surfaces of a Relight, held: their plane of normals.
    let relit = project_with(NodeEffect::Relight(Box::default()), &"4".repeat(64));
    let relight = Relight::default();
    let normals_series = Series::open(
        &parts.stores,
        &normals_id(
            &relit,
            &relit.media[0],
            NormalsWay::of(parts.ai.as_ref(), &relight),
        ),
        CHUNK,
        ENCODING,
    )
    .unwrap();
    let facing = Plane {
        width: 2,
        height: 2,
        data: vec![[0.0, 0.0, 1.0]; 4],
    };
    normals_series
        .put(7, &normals_bytes(&facing, Bars::default()))
        .unwrap();
    normals_series.flush().unwrap();
    let ask = ask_of(&relit, PlaneKind::Normals, 7, Wanted::Preview);
    let Found::Ready(plane) = normals_plane(&hooks, &ask, &relight) else {
        panic!("the frame is held");
    };
    assert_eq!(plane.format, PlaneFormat::Rgba8);
    assert_eq!(&plane.bytes[..4], &[128, 128, 255, 255]);
}

#[test]
fn a_preview_asks_for_what_is_not_made_and_an_export_waits_for_it() {
    let asked = Cell::new(false);
    let item = decided(
        Item::Missing,
        Wanted::Preview,
        || asked.set(true),
        || panic!("a preview waits for nothing"),
    );
    assert!(matches!(item, Item::Missing) && asked.get());
    let waited = decided(
        Item::Missing,
        Wanted::Export,
        || panic!("an export asks nothing of its own"),
        || Item::Empty,
    );
    assert!(matches!(waited, Item::Empty));
    // What is held is taken as it is, by either.
    let held = decided(
        Item::Held(Arc::new(vec![1])),
        Wanted::Export,
        || panic!("nothing is asked"),
        || panic!("nothing is waited for"),
    );
    assert!(matches!(held, Item::Held(_)));
}

#[test]
fn a_target_is_of_a_node_of_a_clip_s_grade_or_of_its_composition() {
    let graded = target_of(Some(&grade_target())).unwrap();
    assert_eq!(
        graded,
        Target {
            timeline: "t1".into(),
            clip: "c1".into(),
            node: "n1".into(),
            fusion: false,
        }
    );
    let fused = target_of(Some(
        &json!({"fusion": {"timeline": "t1", "clip": "c1", "node": "d1"}}),
    ))
    .unwrap();
    assert!(fused.fusion);
    // As the queue and the planes write them.
    assert_eq!(target_json("t1", "c1", "n1", false), grade_target());
    // The grade of a timeline holds no effect; a target that is no object is refused.
    let timeline = json!({"grade": {"level": "timeline", "timeline": "t1"}, "node": "n1"});
    assert_eq!(target_of(Some(&timeline)).unwrap_err().reason, "params");
    assert_eq!(target_of(None).unwrap_err().reason, "job_fields");
    // A node that is not there, and one that holds no effect of these.
    let project = project_with(NodeEffect::DepthMap(DepthMap::default()), &"5".repeat(64));
    let elsewhere = Target {
        node: "n9".into(),
        ..graded.clone()
    };
    assert_eq!(
        aimed(&project, &elsewhere)
            .err()
            .map(|failure| failure.reason),
        Some("missing")
    );
    let removal = project_with(
        NodeEffect::ObjectRemoval(ObjectRemoval::default()),
        &"5".repeat(64),
    );
    assert_eq!(
        aimed(&removal, &graded).err().map(|failure| failure.reason),
        Some("params")
    );
    // Frames asked are read, and frames of another kind refused.
    let asked = asked_of(&json!({"target": grade_target(), "frames": [3, 9]})).unwrap();
    assert_eq!(asked.frames, Some([3, 9]));
    let refused = asked_of(&json!({"target": grade_target(), "frames": "all"}));
    assert_eq!(
        refused.err().map(|failure| failure.reason),
        Some("job_fields")
    );
}
