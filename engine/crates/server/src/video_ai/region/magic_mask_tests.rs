//! The tests of Magic Mask (video spec §14.1, §14.2): the targets of its jobs, the ways and
//! passes of tracking, priming and propagation with a fake predictor, the items of both series,
//! their keys and the series that each job names, the box of a face of a pose, and the plane of
//! a frame of what the derived cache holds, with no model, no media and no card.
//!
//! Guessed bounds (each a guess until the verification pass runs them):
//!
//! | test | bound | why |
//! |---|---|---|
//! | `better_mattes_are_the_size_of_the_picture_and_follow_it_by_the_guided_filter` | within 1e-3 of 1 | a guided filter of a constant input is that constant, but for the ε held back |
//! | the planes | exact 255 and 0 | pixels a quarter of the picture away from the matte's edge |

use std::sync::atomic::AtomicBool;

use clavilux_compose::grade::effects::PlaneKind;
use clavilux_model::grade::ai::{MaskClick, MaskObject, MaskStroke};
use clavilux_model::grade::{Grade, Link, Node, NodeKind, Port, OUTPUT, SOURCE};
use clavilux_model::Composition;

use super::*;
use crate::video_ai::jobs::VideoJobs;

/// A Magic Mask of one object `o1` clicked once at frame 0, of `generation`, so that each test
/// has series and planes of its own (the planes kept in memory are the whole process's).
fn mask_of(generation: u32) -> MagicMask {
    MagicMask {
        objects: vec![MaskObject {
            id: "o1".into(),
            clicks: vec![MaskClick {
                frame: 0,
                x: 0.25,
                y: 0.5,
                add: true,
            }],
            strokes: Vec::new(),
        }],
        generation,
        ..MagicMask::default()
    }
}

/// The sample's project, its clip `c1` graded by one corrector `n1` holding `mask`.
fn project_with(mask: MagicMask) -> Project {
    let mut node = Node::corrector("n1");
    if let NodeKind::Corrector(corrector) = &mut node.kind {
        corrector.magic_mask = Some(mask);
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
    project
}

/// The target of the corrector `n1` of clip `c1`.
fn grade_target() -> Value {
    json!({"grade": {"level": "clip", "timeline": "t1", "clip": "c1"}, "node": "n1"})
}

/// The parts of an engine for the tests, and the hooks attached to them.
struct Engine {
    _dir: tempfile::TempDir,
    _runtime: tokio::runtime::Runtime,
    parts: Arc<VideoParts>,
    hooks: Hooks,
}

/// An engine's parts for the tests: a derived cache in memory and a runtime of models that loads
/// nothing.
fn engine() -> Engine {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let playing = Arc::new(AtomicBool::new(false));
    let jobs = Arc::new(VideoJobs::new());
    let parts = VideoParts::for_tests(dir.path(), jobs, &runtime, &playing);
    let hooks = Hooks::default();
    hooks.attach(&parts);
    Engine {
        _dir: dir,
        _runtime: runtime,
        parts,
        hooks,
    }
}

/// What is asked of the plane of node `n1` of clip `c1` of `project` at `frame`.
fn ask_of(project: &Project, frame: i64, wanted: Wanted) -> PlaneAsk<'_> {
    PlaneAsk {
        project,
        timeline: "t1",
        clip: &project.timelines[0].tracks[0].clips[0],
        node: "n1",
        fusion: false,
        media: &project.media[0],
        frame,
        stabilize: None,
        kind: PlaneKind::Mask,
        wanted,
    }
}

/// An item of one object `o1` whose matte is `matte`.
fn item_of(matte: &Matte) -> Vec<u8> {
    let mut item = Vec::new();
    push_object(&mut item, "o1", matte);
    item
}

/// A matte of 2 × 2 whose left column is the object.
fn left_column() -> Matte {
    Matte {
        width: 2,
        height: 2,
        data: vec![1.0, 0.0, 1.0, 0.0],
    }
}

/// The value of pixel (`x`, `y`) of an `R8` plane.
fn byte_at(plane: &Bitmap, x: u32, y: u32) -> u8 {
    plane.bytes[(y * plane.width + x) as usize]
}

// ---------------------------------------------------------------------------------------------
// Targets and frames
// ---------------------------------------------------------------------------------------------

#[test]
fn a_target_names_a_corrector_of_a_clip_s_grade_or_a_node_of_its_composition() {
    assert_eq!(
        place_of(&grade_target()).unwrap(),
        Place {
            timeline: "t1".into(),
            clip: "c1".into(),
            node: "n1".into(),
            fusion: false,
        }
    );
    let fusion = json!({"fusion": {"timeline": "t1", "clip": "c1", "node": "n4"}});
    assert!(place_of(&fusion).unwrap().fusion);
    // A grade that is not a clip's is refused as of the wrong place; what is no target, as such.
    let timeline = json!({"grade": {"level": "timeline", "timeline": "t1"}, "node": "n1"});
    assert_eq!(place_of(&timeline).unwrap_err().reason, "params");
    for wrong in [
        json!({"grade": {"level": "clip", "timeline": "t1", "clip": "c1"}}),
        json!({"node": "n1", "fusion": {"timeline": "t1", "clip": "c1", "node": "n4"}}),
        json!({"grade": {"level": "clip", "timeline": "t1", "clip": "c1"}, "node": "n1", "x": 1}),
        json!("n1"),
    ] {
        assert_eq!(
            place_of(&wrong).unwrap_err().reason,
            "job_fields",
            "{wrong}"
        );
    }
}

#[test]
fn the_node_of_a_target_holds_the_magic_mask_of_the_job() {
    let project = project_with(mask_of(0));
    let place = place_of(&grade_target()).unwrap();
    let found = masked(&project, &place).unwrap();
    assert_eq!(found.mask, &mask_of(0));
    assert_eq!(found.media.id, "m1");
    let elsewhere = |node: &str| Place {
        node: node.into(),
        ..place.clone()
    };
    assert_eq!(
        masked(&project, &elsewhere("n9")).err().unwrap().reason,
        "missing"
    );
    let mut plain = project_with(mask_of(0));
    if let NodeKind::Corrector(corrector) =
        &mut plain.timelines[0].tracks[0].clips[0].grade.nodes[0].kind
    {
        corrector.magic_mask = None;
    }
    assert_eq!(masked(&plain, &place).err().unwrap().reason, "params");
    // Fusion's Magic Mask: the mask of the node of the clip's composition.
    let mut composed = project_with(mask_of(0));
    let mut composition = Composition::default();
    composition.nodes.push(clavilux_model::fusion::Node::new(
        "mm",
        clavilux_model::fusion::Kind::MagicMask,
    ));
    composed.timelines[0].tracks[0].clips[0].fusion = Some(composition);
    let fused = Place {
        node: "mm".into(),
        fusion: true,
        ..place.clone()
    };
    assert_eq!(
        masked(&composed, &fused).unwrap().mask,
        &MagicMask::default()
    );
}

#[test]
fn the_frames_the_clip_shows_are_those_of_its_media_and_those_asked_within_the_media() {
    let project = Project::sample();
    let timeline: &Timeline = &project.timelines[0];
    let clip: &Clip = &timeline.tracks[0].clips[0];
    let media: &Media = &project.media[0];
    // c1 shows frames 0 to 99 of m1, one a frame.
    assert_eq!(
        shown_frames(&project, timeline, clip, media).runs(),
        [[0, 99]]
    );
    // The media's 10 s at 25 frames a second are frames 0 to 249.
    assert_eq!(media_frames(media, [-5, 10]).runs(), [[0, 10]]);
    assert_eq!(media_frames(media, [240, 900]).runs(), [[240, 249]]);
}

// ---------------------------------------------------------------------------------------------
// Ways and passes
// ---------------------------------------------------------------------------------------------

#[test]
fn each_direction_tracks_from_its_frame_over_the_frames_the_clip_shows() {
    let shown = Ranges::from(vec![[0, 9]]);
    let ways = |direction| ways_of(&shown, 4, direction);
    assert_eq!(ways(Direction::Forward), [vec![4, 5, 6, 7, 8, 9]]);
    assert_eq!(ways(Direction::Reverse), [vec![4, 3, 2, 1, 0]]);
    assert_eq!(
        ways(Direction::Both),
        [vec![4, 5, 6, 7, 8, 9], vec![4, 3, 2, 1, 0]]
    );
    assert_eq!(ways(Direction::OneForward), [vec![4, 5]]);
    assert_eq!(ways(Direction::OneReverse), [vec![4, 3]]);
    assert_eq!(ways(Direction::Frame), [vec![4]]);
    // Over the frames shown only, from a frame that may be none of them.
    let gapped = Ranges::from(vec![[0, 2], [5, 6]]);
    assert_eq!(ways_of(&gapped, 1, Direction::Forward), [vec![1, 2, 5, 6]]);
    assert_eq!(ways_of(&gapped, 4, Direction::Reverse), [vec![4, 2, 1, 0]]);
    assert_eq!(ways_of(&shown, 9, Direction::OneForward), [vec![9]]);
}

#[test]
fn held_frames_are_passed_over_and_the_frames_before_a_gap_warm_the_tracks_up() {
    let way: Vec<i64> = (0..10).collect();
    let visit = |frame: i64, write: bool| Visit { frame, write };
    let held = Ranges::from(vec![[0, 5]]);
    assert_eq!(
        visits_of(&way, &held, 2),
        [
            visit(4, false),
            visit(5, false),
            visit(6, true),
            visit(7, true),
            visit(8, true),
            visit(9, true)
        ]
    );
    // A gap in the middle: the held frames before it warm up, as many as there are.
    let held = Ranges::from(vec![[3, 4]]);
    let visits = visits_of(&way, &held, 6);
    let warm: Vec<i64> = visits
        .iter()
        .filter(|v| !v.write)
        .map(|v| v.frame)
        .collect();
    let writes: Vec<i64> = visits.iter().filter(|v| v.write).map(|v| v.frame).collect();
    assert_eq!(warm, [3, 4]);
    assert_eq!(writes, [0, 1, 2, 5, 6, 7, 8, 9]);
    assert_eq!(visits[3], visit(3, false));
}

#[test]
fn both_ways_pass_back_over_what_the_first_wrote_and_a_way_that_writes_nothing_is_none() {
    let shown = Ranges::from(vec![[0, 9]]);
    let ways = ways_of(&shown, 4, Direction::Both);
    let passes = plan(&ways, &Ranges::new(), 6);
    assert_eq!(passes.len(), 2);
    assert!(passes[0].iter().all(|visit| visit.write));
    // Back from the frame, which the first way wrote: it warms the tracks up, and is not written
    // again.
    assert_eq!(
        passes[1],
        [
            Visit {
                frame: 4,
                write: false
            },
            Visit {
                frame: 3,
                write: true
            },
            Visit {
                frame: 2,
                write: true
            },
            Visit {
                frame: 1,
                write: true
            },
            Visit {
                frame: 0,
                write: true
            },
        ]
    );
    assert_eq!(
        plan(&ways, &Ranges::from(vec![[0, 9]]), 6),
        [] as [Vec<Visit>; 0]
    );
    assert_eq!(covered_by(&ways).runs(), [[0, 9]]);
}

// ---------------------------------------------------------------------------------------------
// Priming and propagation
// ---------------------------------------------------------------------------------------------

/// A predictor of the tests: its features are the frame of the picture, its masks those of an
/// object seen everywhere (an even one) or nowhere; it keeps what it was asked.
#[derive(Default)]
struct Fake {
    encoded: Vec<i64>,
    /// Each step: its frame, its object, and how many clicks it was given.
    steps: Vec<(i64, usize, usize)>,
}

impl Predictor for Fake {
    type Features = i64;

    fn encode(&mut self, picture: &Plane<[f32; 3]>) -> Result<i64, InferError> {
        let frame = picture.data[0][0] as i64;
        self.encoded.push(frame);
        Ok(frame)
    }

    fn step(
        &mut self,
        features: &i64,
        object: usize,
        frame: i64,
        clicks: &[([f32; 2], bool)],
    ) -> Result<(Vec<f32>, bool), InferError> {
        assert_eq!(
            *features, frame,
            "the features are those of the frame stepped"
        );
        self.steps.push((frame, object, clicks.len()));
        let seen = object.is_multiple_of(2);
        let logit = if seen { 10.0 } else { -10.0 };
        Ok((vec![logit; video_seg::MASK * video_seg::MASK], seen))
    }
}

/// What the loops of the tests read and keep: pictures of 2 × 2 whose red is their frame.
#[derive(Default)]
struct FakeIo {
    read: Vec<i64>,
    kept: BTreeMap<i64, Vec<u8>>,
    unreadable: Vec<i64>,
    /// Stop (cancelled) once this many items are kept.
    stop_after: Option<usize>,
    told: Vec<(usize, usize)>,
}

impl Tracking for FakeIo {
    fn picture(&mut self, frame: i64) -> Option<Plane<[f32; 3]>> {
        self.read.push(frame);
        (!self.unreadable.contains(&frame)).then(|| Plane {
            width: 2,
            height: 2,
            data: vec![[frame as f32, 0.0, 0.0]; 4],
        })
    }

    fn stop(&self) -> Option<JobFailure> {
        self.stop_after
            .filter(|&most| self.kept.len() >= most)
            .map(|_| cancelled())
    }

    fn keep(&mut self, frame: i64, item: &[u8]) -> Result<(), JobFailure> {
        self.kept.insert(frame, item.to_vec());
        Ok(())
    }

    fn told(&mut self, done: usize, count: usize) {
        self.told.push((done, count));
    }
}

/// The clicks of an object, one at each of `frames`.
fn clicks_at(frames: &[i64]) -> Clicks {
    frames
        .iter()
        .map(|&frame| (frame, vec![([0.5, 0.5], true)]))
        .collect()
}

/// The visits of a pass that writes each of `frames`.
fn written(frames: &[i64]) -> Vec<Visit> {
    frames
        .iter()
        .map(|&frame| Visit { frame, write: true })
        .collect()
}

/// What two objects `o1` and `o2` of Faster are tracked into.
const TWO: Tracked<'static> = Tracked {
    model: EDGETAM,
    ids: &["o1", "o2"],
    better: false,
};

#[test]
fn the_tracks_are_primed_with_every_frame_of_clicks_the_nearest_first_and_then_propagated() {
    let clicks = vec![clicks_at(&[2, 8]), clicks_at(&[5])];
    let passes = vec![written(&[6, 7])];
    let tracks = Tracks {
        clicked: &clicks,
        start: 6,
        alone: false,
        passes: &passes,
    };
    let (mut fake, mut io) = (Fake::default(), FakeIo::default());
    track(&mut fake, &tracks, &TWO, &mut io).unwrap();
    // Primed nearest first: 5 (one away), 8 (two), 2 (four), each object with its own clicks.
    assert_eq!(fake.encoded, [5, 8, 2, 6, 7]);
    assert_eq!(
        fake.steps,
        [
            (5, 1, 1),
            (8, 0, 1),
            (2, 0, 1),
            (6, 0, 0),
            (6, 1, 0),
            (7, 0, 0),
            (7, 1, 0)
        ]
    );
    assert_eq!(io.kept.keys().copied().collect::<Vec<_>>(), [6, 7]);
    assert_eq!(io.told.last(), Some(&(5, 5)));
}

#[test]
fn the_frame_alone_primes_only_the_objects_without_clicks_there_and_reads_it_once() {
    let clicks = vec![clicks_at(&[4, 9]), clicks_at(&[1])];
    let passes = vec![written(&[4])];
    let tracks = Tracks {
        clicked: &clicks,
        start: 4,
        alone: true,
        passes: &passes,
    };
    let (mut fake, mut io) = (Fake::default(), FakeIo::default());
    track(&mut fake, &tracks, &TWO, &mut io).unwrap();
    // The first object is clicked at 4: only the second is primed, by its click at 1.
    assert_eq!(fake.steps, [(1, 1, 1), (4, 0, 1), (4, 1, 0)]);
    assert_eq!(io.read, [1, 4]);
    // Not alone, the frame primed is the frame tracked first, read and encoded once.
    let tracks = Tracks {
        alone: false,
        ..tracks
    };
    let (mut fake, mut io) = (Fake::default(), FakeIo::default());
    track(&mut fake, &tracks, &TWO, &mut io).unwrap();
    assert_eq!(fake.encoded, [4, 1, 9]);
    assert_eq!(io.read, [4, 1, 9]);
    assert_eq!(fake.steps.last(), Some(&(4, 1, 0)));
}

#[test]
fn items_hold_every_object_by_its_id_in_the_mask_s_order() {
    let clicks = vec![clicks_at(&[0]), clicks_at(&[0])];
    let passes = vec![written(&[0, 1])];
    let tracks = Tracks {
        clicked: &clicks,
        start: 0,
        alone: false,
        passes: &passes,
    };
    let (mut fake, mut io) = (Fake::default(), FakeIo::default());
    track(&mut fake, &tracks, &TWO, &mut io).unwrap();
    let objects = objects_of(&io.kept[&1]).expect("an item");
    let ids: Vec<&str> = objects.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["o1", "o2"]);
    // Of Faster each is the 256² of the predictor; the first seen everywhere, the second nowhere.
    let (seen, unseen) = (&objects[0].1, &objects[1].1);
    assert_eq!((seen.width, seen.height), (256, 256));
    assert!(seen.to_bytes().iter().all(|&byte| byte == 255));
    assert!(unseen.to_bytes().iter().all(|&byte| byte == 0));
    // An empty item is one of no object; what is not an item is none.
    assert_eq!(objects_of(&[]), Some(Vec::new()));
    assert_eq!(objects_of(&[2, b'o']), None);
}

#[test]
fn an_unreadable_frame_leaves_a_gap_for_the_next_tracking_attempt() {
    let clicks = vec![clicks_at(&[5])];
    let passes = vec![written(&[5, 6, 7])];
    let tracks = Tracks {
        clicked: &clicks,
        start: 5,
        alone: false,
        passes: &passes,
    };
    let mut io = FakeIo {
        unreadable: vec![6],
        ..FakeIo::default()
    };
    let failure = track(&mut Fake::default(), &tracks, &TWO, &mut io).unwrap_err();
    assert_eq!(failure.reason, "unreadable");
    assert_eq!(failure.message, "cannot read mask frame 6");
    assert_eq!(io.read, [5, 6]);
    assert_eq!(io.kept.keys().copied().collect::<Vec<_>>(), [5]);
    io.unreadable.clear();
    track(&mut Fake::default(), &tracks, &TWO, &mut io).unwrap();
    for frame in [6, 7] {
        let objects = objects_of(&io.kept[&frame]).expect("a readable mask");
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].0, "o1");
    }
}

#[test]
fn an_unreadable_click_outside_the_pass_cannot_be_silently_ignored() {
    let clicks = vec![clicks_at(&[4]), clicks_at(&[5])];
    let passes = vec![written(&[5, 6])];
    let tracks = Tracks {
        clicked: &clicks,
        start: 5,
        alone: false,
        passes: &passes,
    };
    let mut io = FakeIo {
        unreadable: vec![4],
        ..FakeIo::default()
    };
    let failure = track(&mut Fake::default(), &tracks, &TWO, &mut io).unwrap_err();
    assert_eq!(failure.reason, "unreadable");
    assert_eq!(failure.message, "cannot read mask frame 4");
    assert_eq!(io.read, [5, 4]);
    assert!(io.kept.is_empty());
}

#[test]
fn a_job_told_to_stop_stops_at_the_next_frame_and_keeps_what_it_made() {
    let clicks = vec![clicks_at(&[0])];
    let passes = vec![written(&[0, 1, 2, 3])];
    let tracks = Tracks {
        clicked: &clicks,
        start: 0,
        alone: false,
        passes: &passes,
    };
    let mut io = FakeIo {
        stop_after: Some(2),
        ..FakeIo::default()
    };
    let stopped = track(&mut Fake::default(), &tracks, &TWO, &mut io).unwrap_err();
    assert_eq!(stopped.reason, "cancelled");
    assert_eq!(io.kept.keys().copied().collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn better_mattes_are_the_size_of_the_picture_and_follow_it_by_the_guided_filter() {
    let logits = vec![10.0; video_seg::MASK * video_seg::MASK];
    let guide = Plane {
        width: 8,
        height: 6,
        data: (0..48).map(|at| (at % 8) as f32 / 8.0).collect(),
    };
    let better = matte_of(&logits, true, Some(&guide));
    assert_eq!((better.width, better.height), (8, 6));
    assert!(
        better.data.iter().all(|&v| (v - 1.0).abs() <= 1e-3),
        "{:?}",
        better.data
    );
    let unseen = matte_of(&logits, false, Some(&guide));
    assert_eq!(unseen, Matte::new(8, 6, 0.0));
    let faster = matte_of(&logits, true, None);
    assert_eq!((faster.width, faster.height), (256, 256));
    // The guide is the luma of the picture.
    let picture = Plane {
        width: 1,
        height: 1,
        data: vec![[1.0, 1.0, 1.0]],
    };
    assert!((luma_of(&picture).data[0] - 1.0).abs() < 1e-6);
}

// ---------------------------------------------------------------------------------------------
// Keys and series
// ---------------------------------------------------------------------------------------------

#[test]
fn the_key_of_a_mask_changes_with_its_clicks_quality_and_generation_and_not_with_the_draw_s() {
    let engine = engine();
    let ai = &engine.parts.ai;
    let project = project_with(mask_of(0));
    let media = &project.media[0];
    let key = |mask: &MagicMask| mask_series(ai, &project, media, mask).key;
    let base = mask_of(0);
    let mut moved = base.clone();
    moved.objects[0].clicks[0].x = 0.3;
    let better = MagicMask {
        quality: MaskQuality::Better,
        ..base.clone()
    };
    let regenerated = MagicMask {
        generation: 1,
        ..base.clone()
    };
    for other in [&moved, &better, &regenerated] {
        assert_ne!(key(other), key(&base));
    }
    // What the draw does of the series is no part of its key.
    let mut drawn = base.clone();
    drawn.invert = true;
    drawn.finesse.blur = 20.0;
    drawn.parts = Some(vec![PersonPart::Face]);
    drawn.objects[0].strokes.push(MaskStroke {
        frame: 3,
        add: true,
        size: 0.1,
        points: vec![[0.5, 0.5]],
    });
    assert_eq!(key(&drawn), key(&base));
    // The series of parts is the media's, whatever the mask.
    assert_eq!(
        parts_series(ai, &project, media),
        parts_series(ai, &project_with(mask_of(9)), media)
    );
    assert_ne!(parts_series(ai, &project, media).key, key(&base));
}

#[test]
fn series_ids_name_the_series_that_each_job_writes() {
    let engine = engine();
    let parts = &engine.parts;
    let project = project_with(mask_of(0));
    let media = &project.media[0];
    let tracking =
        json!({"kind": "magic_mask", "target": grade_target(), "direction": "forward", "frame": 0});
    assert_eq!(
        series_ids(parts, &project, &tracking).unwrap(),
        [(
            "m1".to_owned(),
            mask_series(&parts.ai, &project, media, &mask_of(0))
        )]
    );
    // Asked by its target alone too, as `video.series` may be.
    let bare = json!({"kind": "magic_mask", "target": grade_target()});
    assert_eq!(series_ids(parts, &project, &bare).unwrap().len(), 1);
    let parted = json!({"kind": "parts", "target": grade_target(), "frames": [0, 9]});
    assert_eq!(
        series_ids(parts, &project, &parted).unwrap(),
        [("m1".to_owned(), parts_series(&parts.ai, &project, media))]
    );
    // A node that is not there is refused by its reason; a mask of no object makes none.
    let elsewhere = json!({"kind": "magic_mask", "target": {"grade": {"level": "clip", "timeline": "t1", "clip": "c1"}, "node": "n9"}});
    let refused = series_ids(parts, &project, &elsewhere).unwrap_err();
    assert_eq!(refused.data, Some(json!({"reason": "missing"})));
    let mut composed = project.clone();
    let mut composition = Composition::default();
    composition.nodes.push(clavilux_model::fusion::Node::new(
        "mm",
        clavilux_model::fusion::Kind::MagicMask,
    ));
    composed.timelines[0].tracks[0].clips[0].fusion = Some(composition);
    let fused = json!({"kind": "magic_mask", "target": {"fusion": {"timeline": "t1", "clip": "c1", "node": "mm"}}});
    assert_eq!(
        series_ids(parts, &composed, &fused).unwrap(),
        [] as [(Id, SeriesId); 0]
    );
}

// ---------------------------------------------------------------------------------------------
// Parts
// ---------------------------------------------------------------------------------------------

/// The parts of a frame of the tests: its classes each a share of 1/255 times its number, one
/// person with a face and one without.
fn parts_of_tests() -> mask::Parts {
    let side = CLASS_SIDE;
    let classes = (0..mask::CLASSES)
        .map(|class| Matte::new(side, side, class as f32 / 255.0))
        .collect();
    let body: Vec<[f32; 3]> = (0..mask::BODY_POINTS)
        .map(|at| [at as f32 / 64.0, 0.5, 1.0])
        .collect();
    let face: Vec<[f32; 2]> = (0..mask::MESH_POINTS)
        .map(|at| [at as f32 / 512.0, 0.25])
        .collect();
    mask::Parts {
        classes,
        people: vec![
            mask::Person {
                body: body.clone(),
                face: Some(face),
            },
            mask::Person { body, face: None },
        ],
    }
}

#[test]
fn parts_items_are_read_back_as_they_were_written() {
    let parts = parts_of_tests();
    let bytes = parts_bytes(&parts);
    assert_eq!(parts_of_bytes(&bytes), Some(parts));
    // An empty item, or one cut short, holds no parts.
    assert_eq!(parts_of_bytes(&[]), None);
    assert_eq!(parts_of_bytes(&bytes[..bytes.len() - 1]), None);
}

#[test]
fn the_box_of_a_face_lies_about_the_eyes_and_mouth_of_its_pose() {
    let mut points = vec![[0.0, 0.0, 0.0, 0.0]; mask::BODY_POINTS];
    let mut set = |index: usize, x: f32, y: f32| {
        points[index] = [x, y, 1.0, 1.0];
    };
    set(NOSE, 50.0, 50.0);
    set(EYES[0], 60.0, 40.0);
    set(EYES[1], 40.0, 40.0);
    set(EARS[0], 70.0, 45.0);
    set(EARS[1], 30.0, 45.0);
    set(MOUTH[0], 55.0, 65.0);
    set(MOUTH[1], 45.0, 65.0);
    let face = face_box(&points).expect("its eyes and nose are seen");
    // As wide as the most of its ears (40) and 2.2 times its eyes (44), about (50, 52.5).
    assert_eq!(face.rect, [28.0, 30.5, 44.0, 44.0]);
    assert_eq!(
        face.points,
        [
            [40.0, 40.0],
            [60.0, 40.0],
            [50.0, 50.0],
            [50.0, 65.0],
            [30.0, 45.0],
            [70.0, 45.0]
        ]
    );
    points[EYES[0]][2] = 0.0;
    assert_eq!(face_box(&points), None);
}

#[test]
fn parts_not_made_are_asked_in_a_preview_made_in_an_export_and_none_without_their_models() {
    assert_eq!(lacking(Wanted::Preview, true), Lacking::Ask);
    assert_eq!(lacking(Wanted::Export, true), Lacking::Make);
    assert_eq!(lacking(Wanted::Preview, false), Lacking::Off);
    assert_eq!(lacking(Wanted::Export, false), Lacking::Off);
}

// ---------------------------------------------------------------------------------------------
// The plane
// ---------------------------------------------------------------------------------------------

#[test]
fn the_plane_of_a_tracked_frame_is_its_matte_and_an_untracked_one_is_off() {
    let engine = engine();
    let mask = mask_of(101);
    let project = project_with(mask.clone());
    let id = mask_series(&engine.parts.ai, &project, &project.media[0], &mask);
    let series = Series::open(&engine.parts.stores, &id, CHUNK, ENCODING).unwrap();
    series.put(3, &item_of(&left_column())).unwrap();
    series.flush().unwrap();
    let Found::Ready(plane) =
        super::plane(&engine.hooks, &ask_of(&project, 3, Wanted::Preview), &mask)
    else {
        panic!("frame 3 is tracked");
    };
    // The picture's aspect at a long side of 1024, the object's left half.
    assert_eq!(
        (plane.width, plane.height, plane.format),
        (1024, 576, PlaneFormat::R8)
    );
    assert_eq!(byte_at(&plane, 100, 288), 255);
    assert_eq!(byte_at(&plane, 900, 288), 0);
    // Asked again, the plane kept.
    let Found::Ready(again) =
        super::plane(&engine.hooks, &ask_of(&project, 3, Wanted::Export), &mask)
    else {
        panic!("frame 3 is tracked");
    };
    assert!(Arc::ptr_eq(&plane, &again));
    // No automatic tracking: the preview watches a later manual write, while export is off.
    assert!(planes::watch_off(&ask_of(&project, 4, Wanted::Preview)));
    assert!(!planes::watch_off(&ask_of(&project, 4, Wanted::Export)));
    assert!(matches!(
        super::plane(&engine.hooks, &ask_of(&project, 4, Wanted::Preview), &mask),
        Found::Off
    ));
    assert!(matches!(
        super::plane(&engine.hooks, &ask_of(&project, 4, Wanted::Export), &mask),
        Found::Off
    ));
    // Invert is the code's: the plane is the same.
    let inverted = MagicMask {
        invert: true,
        ..mask.clone()
    };
    let Found::Ready(same) = super::plane(
        &engine.hooks,
        &ask_of(&project, 3, Wanted::Preview),
        &inverted,
    ) else {
        panic!("frame 3 is tracked");
    };
    assert!(Arc::ptr_eq(&plane, &same));
}

/// t1 of 64 × 36, its clip c1 six frames of the media at `path` from its frame 4, graded by a
/// corrector that raises red by 40 inside a Magic Mask (`mask_of(901)`); and t9, of the same
/// size, whose clip c9 is cut from t1's V1 from its frame 1. The mask's object is tracked at
/// source frame 5 alone, the left half of the picture: what frame 0 of t9 shows. The adjacent
/// frame is deliberately untracked: taking either timeline's frame for a source frame cannot
/// find it. For the tests of the export here and of playback (`play::timeline`).
pub(crate) fn nested_masked(parts: &VideoParts, path: &std::path::Path) -> Project {
    use clavilux_model::{Clip, Time, Timeline, Track, TrackKind};

    let mask = mask_of(901);
    let mut project = project_with(mask.clone());
    project.media[0].path = path.to_string_lossy().into_owned();
    project.media[0].identity = clavilux_media::identity(path).unwrap();
    project.media[0].facts = clavilux_media::probe(path).unwrap();
    let rate = project.media[0].facts.video.as_ref().unwrap().rate;
    // A clip of media counts its source in the media's scale; a nested clip in the container's
    // `rate.num × 1024`.
    let scale = project.media[0].facts.duration.scale;
    let media_time = |frame| Time {
        ticks: rate.ticks_of(frame, scale),
        scale,
    };
    let source_time = |frame| Time {
        ticks: rate.ticks_of(frame, rate.num * 1024),
        scale: rate.num * 1024,
    };
    let leaf = &mut project.timelines[0];
    (leaf.width, leaf.height, leaf.rate) = (64, 36, rate);
    leaf.tracks.retain(|track| track.kind == TrackKind::Video);
    let clip = &mut leaf.tracks[0].clips[0];
    clip.start = 0;
    clip.length = 6;
    *clip.source_in_mut().unwrap() = media_time(4);
    let NodeKind::Corrector(corrector) = &mut clip.grade.nodes[0].kind else {
        panic!("the masked corrector");
    };
    corrector.primaries.offset.r = 40.0.into();
    let mut outer = Timeline::new("t9", "Nested mask", rate);
    (outer.width, outer.height) = (64, 36);
    outer.tracks =
        clavilux_model::shared::shared(vec![Track::new("V9", TrackKind::Video).with_clips(vec![
            Clip::of_nested("c9", "t1", "V1", source_time(1), 0, 2),
        ])]);
    project.timelines.push(outer.into());
    let id = mask_series(&parts.ai, &project, &project.media[0], &mask);
    let series = Series::open(&parts.stores, &id, CHUNK, ENCODING).unwrap();
    // Outer frame 0 is inner frame 1, which reads source frame 5.
    series.put(5, &item_of(&left_column())).unwrap();
    series.flush().unwrap();
    project
}

/// How `graded` differs from `source`, pictures of RGBA8 `width` pixels wide: the red raised in
/// all over the left quarter, where the object of [`nested_masked`] is, at the pixels whose red
/// the source leaves room to raise (below 200), with how many those are; and the largest change
/// of a channel over the right quarter, where it is not.
pub(crate) fn graded_against(graded: &[u8], source: &[u8], width: usize) -> (i64, i64, i16) {
    let (mut raised, mut counted, mut most) = (0, 0, 0);
    let pixels = graded
        .as_chunks::<4>()
        .0
        .iter()
        .zip(source.as_chunks::<4>().0);
    for (at, (graded, source)) in pixels.enumerate() {
        let x = at % width;
        if x < width / 4 && source[0] < 200 {
            raised += i64::from(graded[0]) - i64::from(source[0]);
            counted += 1;
        } else if x >= width - width / 4 {
            most = most.max(most_apart(graded, source));
        }
    }
    (raised, counted, most)
}

/// The largest difference of a channel between the pictures (or pixels) `a` and `b`.
pub(crate) fn most_apart(a: &[u8], b: &[u8]) -> i16 {
    a.iter()
        .zip(b)
        .map(|(&a, &b)| (i16::from(a) - i16::from(b)).abs())
        .max()
        .unwrap_or(0)
}

/// A render request takes the nested source through decoding, grading, compositing and the
/// encoder. Only the model's tracked matte is supplied by the test; no scene or layer metadata
/// is passed to the grader. The preview uses the same project through the scene resolver.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one nested project and its real preview/export paths"
)]
fn a_nested_export_uses_its_inner_masks_and_an_untracked_preview_stays_provisional() {
    use clavilux_media::{Converter, Hardware, VideoDecoder};

    use crate::gpu::Graphics;
    use crate::grading::{Grading, LutPlaces};
    use crate::play::sources::Sources;
    use crate::render::{Renders, Request};
    use crate::test_media::{self, Sample};

    let Some(gpu) = clavilux_compose::gpu_for_tests() else {
        return;
    };
    let Some(media) = test_media::media(Sample::Fhd) else {
        return;
    };
    let engine = engine();
    let project = Arc::new(nested_masked(&engine.parts, &media.path));
    let output = tempfile::tempdir().unwrap();
    // The same project with the clip's grade taken away: what the source is, keyed or not.
    let mut plain = (*project).clone();
    plain.timelines[0].tracks[0].clips[0].grade = Grade::default();
    let plain = Arc::new(plain);
    let exported = |project: &Arc<Project>, timeline: &str, from: i64, name: &str| {
        let path = output.path().join(format!("{name}.mov"));
        let (send, receive) = std::sync::mpsc::channel();
        let renders = Renders::new(
            output.path(),
            Graphics::new(),
            LutPlaces::with_library(output.path(), vec![]),
            Arc::new(move |message| {
                let _ = send.send(message.clone());
            }),
        );
        renders.use_video(engine.hooks.clone());
        let request: Request = serde_json::from_value(json!({
            "timeline": timeline, "path": path, "codec": "prores", "quality": "high",
            "range": {"from": from, "to": from + 1}, "use_render_cache": false,
        }))
        .unwrap();
        let launch = renders.prepare(Arc::clone(project), request).unwrap();
        let job = launch.job.clone();
        launch.start();
        // What the renders tell is the progress of a job itself, `{job, state, ...}`.
        loop {
            let message = receive
                .recv_timeout(std::time::Duration::from_mins(2))
                .unwrap();
            if message["job"] == job.as_str()
                && message.get("state").is_some_and(|state| state != "running")
            {
                renders.stop();
                assert_eq!(message["state"], "done", "{message}");
                break;
            }
        }
        let mut decoder = VideoDecoder::open(&path, Hardware::Off).unwrap();
        Converter::new()
            .rgba_scaled(&decoder.decoded_at(0).unwrap(), 64, 36)
            .unwrap()
            .data
    };
    let direct = exported(&project, "t1", 1, "direct");
    let nested = exported(&project, "t9", 0, "nested");
    let source = exported(&plain, "t1", 1, "source");
    // Measured on the software adapter (2026-12-04): the nested picture, drawn into a canvas of
    // its own first, is within 4 code values of the direct one after ProRes, on 489 of 2304
    // pixels and on both halves alike; the bound keeps a margin. A grade lost on the keyed
    // side would differ by what it raises.
    let apart = most_apart(&nested, &direct);
    assert!(
        apart <= 6,
        "nesting preserves the masked grade in the encoded picture: {apart} apart"
    );
    // The source is not neutral (the sample's bars), so the grade is told by what it changed
    // (guessed until measured): red raised on the keyed left, the right as the source is.
    let (raised, counted, right) = graded_against(&direct, &source, 64);
    assert!(
        counted > 0 && raised >= 3 * counted,
        "red raised by {raised} over {counted} pixels"
    );
    assert!(right <= 6, "the unkeyed right changed by {right}");

    let mut sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
    sources.set_video(engine.hooks.clone(), Wanted::Preview);
    let mut grading = Grading::new(LutPlaces::with_library(output.path(), vec![]));
    grading.set_video(engine.hooks.clone(), Wanted::Preview);
    grading.update(&gpu, &project, 1);
    for (frame, pending) in [(0, false), (1, true)] {
        let mut told =
            crate::render::scene_told(&project, &project.timelines[1], frame, &sources).unwrap();
        assert_eq!(told.grade(&project, &grading, frame), pending);
    }
}

#[test]
fn a_stroke_of_the_frame_paints_its_plane_and_none_other() {
    let engine = engine();
    let mut mask = mask_of(102);
    mask.objects[0].strokes.push(MaskStroke {
        frame: 3,
        add: false,
        size: 0.2,
        points: vec![[0.1, 0.5]],
    });
    let project = project_with(mask.clone());
    let id = mask_series(&engine.parts.ai, &project, &project.media[0], &mask);
    let series = Series::open(&engine.parts.stores, &id, CHUNK, ENCODING).unwrap();
    // Keep x=300 in solid foreground after bilinear upsampling: a 2x2 matte's transition
    // already starts at x=256, while this 4x4 matte's starts at x=384.
    let matte = Matte {
        width: 4,
        height: 4,
        data: [1.0, 1.0, 0.0, 0.0].repeat(4),
    };
    for frame in [3, 4] {
        series.put(frame, &item_of(&matte)).unwrap();
    }
    series.flush().unwrap();
    let plane_at = |frame: i64| {
        let Found::Ready(plane) = super::plane(
            &engine.hooks,
            &ask_of(&project, frame, Wanted::Preview),
            &mask,
        ) else {
            panic!("frame {frame} is tracked");
        };
        plane
    };
    // A disc taken away about a tenth of the width, at frame 3 only.
    assert_eq!(byte_at(&plane_at(3), 102, 288), 0);
    assert_eq!(byte_at(&plane_at(3), 300, 288), 255);
    assert_eq!(byte_at(&plane_at(4), 102, 288), 255);
}

#[test]
fn a_mask_of_no_object_has_no_plane_and_one_asked_while_the_hooks_are_off_is_pending() {
    let engine = engine();
    let project = project_with(mask_of(103));
    let ask = ask_of(&project, 3, Wanted::Preview);
    assert!(matches!(
        super::plane(&engine.hooks, &ask, &MagicMask::default()),
        Found::Off
    ));
    assert!(matches!(
        super::plane(&Hooks::default(), &ask, &mask_of(103)),
        Found::Pending
    ));
}

#[test]
fn the_parts_asked_are_kept_within_the_matte_and_parts_not_made_without_models_are_off() {
    let engine = engine();
    let mut mask = mask_of(104);
    mask.parts = Some(vec![PersonPart::Hair]);
    let project = project_with(mask.clone());
    let media = &project.media[0];
    let id = mask_series(&engine.parts.ai, &project, media, &mask);
    let series = Series::open(&engine.parts.stores, &id, CHUNK, ENCODING).unwrap();
    for frame in [3, 5] {
        series.put(frame, &item_of(&left_column())).unwrap();
    }
    series.flush().unwrap();
    // Hair everywhere, and nothing else: no people.
    let mut classes = vec![Matte::new(CLASS_SIDE, CLASS_SIDE, 0.0); mask::CLASSES];
    classes[mask::HAIR] = Matte::new(CLASS_SIDE, CLASS_SIDE, 1.0);
    let parts_id = parts_series(&engine.parts.ai, &project, media);
    let parted = Series::open(&engine.parts.stores, &parts_id, CHUNK, ENCODING).unwrap();
    parted
        .put(
            3,
            &parts_bytes(&mask::Parts {
                classes,
                people: Vec::new(),
            }),
        )
        .unwrap();
    parted.flush().unwrap();
    let Found::Ready(hair) =
        super::plane(&engine.hooks, &ask_of(&project, 3, Wanted::Preview), &mask)
    else {
        panic!("frame 3 is tracked and parted");
    };
    assert_eq!(byte_at(&hair, 100, 288), 255);
    assert_eq!(byte_at(&hair, 900, 288), 0);
    // The face: no skin of a face, no mesh; nothing is kept.
    let face = MagicMask {
        parts: Some(vec![PersonPart::Face]),
        ..mask.clone()
    };
    let Found::Ready(nothing) =
        super::plane(&engine.hooks, &ask_of(&project, 3, Wanted::Preview), &face)
    else {
        panic!("frame 3 is tracked and parted");
    };
    assert!(nothing.bytes.iter().all(|&byte| byte == 0));
    // Frame 5 is tracked and not parted. Where the models of the parts are installed (the
    // computer's folder of AI), a preview asks their job as the engine's own and is pending;
    // without them it is off. An export cannot read the sample's media to make them: off.
    let ready = parts_ready(&engine.parts.ai);
    let preview = super::plane(&engine.hooks, &ask_of(&project, 5, Wanted::Preview), &mask);
    if ready {
        assert!(matches!(preview, Found::Pending));
        let listed = engine.parts.jobs.list();
        assert!(
            listed.iter().any(|job| job["kind"] == "parts"),
            "{listed:?}"
        );
    } else {
        assert!(matches!(preview, Found::Off));
    }
    assert!(matches!(
        super::plane(&engine.hooks, &ask_of(&project, 5, Wanted::Export), &mask),
        Found::Off
    ));
}

#[test]
fn the_settings_of_a_plane_change_with_what_makes_it_of_its_series() {
    let mut mask = mask_of(0);
    let size = (1024, 576);
    let before = plane_settings(&mask, 4, size, &[], None);
    mask.objects[0].strokes.push(MaskStroke {
        frame: 3,
        add: true,
        size: 0.1,
        points: vec![[0.5, 0.5]],
    });
    // A stroke of another frame changes nothing of frame 4's, and that of frame 3's.
    assert_eq!(plane_settings(&mask, 4, size, &[], None), before);
    assert_ne!(
        plane_settings(&mask, 3, size, &[], None),
        plane_settings(&mask_of(0), 3, size, &[], None)
    );
    // So do the frames about it that are held, the parts and Matte Finesse.
    assert_ne!(plane_settings(&mask, 4, size, &[-1, 1], None), before);
    assert_ne!(plane_settings(&mask, 4, size, &[], Some("0f")), before);
    mask.finesse.post_filter = 10.0;
    assert_ne!(plane_settings(&mask, 4, size, &[], None), before);
}
