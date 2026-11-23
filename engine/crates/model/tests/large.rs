//! Large projects, counted: that the generator makes what each size is said to have, and what
//! the model does to edit one and to say what a frame shows, as numbers that do not depend on
//! how busy the machine is.
//!
//! The numbers of today are upper bounds, in the table [`Today`], each with the task of phase 6
//! that is to lower it and what it is to come to: a later batch tightens the bound that it has
//! lowered. Every test writes what it measured on stderr as one line of JSON before it refuses
//! anything, and names every number that is over its bound at once.
//!
//! The tests of the middle size run with the others. Those of a film (`L`) and of the largest
//! size (`XL`) are ignored, since today's model copies and checks a project of that size too
//! slowly for every run; they are run by name, in a release build:
//!
//! ```text
//! cargo test --release -p columbina-model --test large -- --include-ignored --nocapture
//! ```

use columbina_model::count;
use columbina_model::resolve::{cues_at, duration, video_at};
use columbina_model::samples::bounds::Bounds;
use columbina_model::samples::large::{large, written, Counts, Size, Spec, Unshared};
use columbina_model::samples::session::{session, Step, WHEEL};
use columbina_model::{Applied, Change, History, Op, Project};

/// The seed of the projects of the benchmarks.
const SEED: u64 = 6;

/// How many frames of the main timeline are asked what they show.
const FRAMES_ASKED: i64 = 240;

/// Today's numbers for one size: each the most that the test of its name may measure.
struct Today {
    /// Copies of the whole project for one transaction of one change (a trim, a ripple delete,
    /// a move, one turn of the wheel). P2 (snapshot sharing) keeps it at 1, the copy that the
    /// transaction can be taken back by; P7 (structure sharing) makes that copy share what
    /// did not change, and holds the share instead.
    copies_a_change: u64,
    /// Copies of the whole project for an undo or a redo. As `copies_a_change`.
    copies_a_step_back: u64,
    /// Bytes of what a trim did, as every client is told it. Small today: to be kept so.
    told_a_trim: u64,
    /// Bytes of what a ripple delete did: it carries each clip that it cuts in two. To be kept.
    told_a_ripple: u64,
    /// Bytes of what a move did. To be kept.
    told_a_move: u64,
    /// Bytes of what one turn of the wheel did. To be kept.
    told_a_turn: u64,
    /// Bytes of what the undo of the whole drag of the wheel did. To be kept.
    told_an_undo: u64,
    /// What `video_at` looks at for one frame, the most over the frames asked: for each
    /// transition of a track both its clips are sought from the start of the track, then the
    /// clip at the frame, then the media of each layer. P3 (lookups): at most 400 for a film.
    looks_a_frame: u64,
    /// What `cues_at` looks at for one frame: every subtitle. P3 (lookups): at most 32.
    looks_for_cues: u64,
    /// Timelines, tracks and clips of the project after a trim, a move, a turn of the wheel, an
    /// undo or a redo that are not those of the project before it, the same in memory (P7,
    /// structure sharing): only the path that the change took, the timeline, the track and the
    /// clip, so a handful whatever the size of the project. Before P7, every one.
    unshared_a_change: u64,
    /// As `unshared_a_change`, after the ripple delete: every clip after the cut moves, so it
    /// is most of the clips of the second half of the main timeline, and none of another.
    unshared_a_ripple: u64,
    /// Media and photos of the project after any step of the session that are not those of
    /// the project before it: none, since no step changes media or a photo.
    unshared_media: u64,
}

/// The middle size.
const M: Today = Today {
    copies_a_change: 1,       // from reading, to be set by the first run
    copies_a_step_back: 1,    // from reading, to be set by the first run
    told_a_trim: 2_000,       // from reading, to be set by the first run
    told_a_ripple: 500_000,   // from reading, to be set by the first run
    told_a_move: 6_000,       // 4553 at the first run (2026-11-21)
    told_a_turn: 1_000,       // from reading, to be set by the first run
    told_an_undo: 64_000,     // from reading, to be set by the first run
    looks_a_frame: 15_000,    // from reading, to be set by the first run
    looks_for_cues: 500,      // from reading, to be set by the first run
    unshared_a_change: 8,     // a guess from reading, to be set by the first run
    unshared_a_ripple: 1_600, // a guess from reading, to be set by the first run
    unshared_media: 0,        // a guess from reading, to be set by the first run
};

/// A film.
const L: Today = Today {
    copies_a_change: 1,       // from reading, to be set by the first run
    copies_a_step_back: 1,    // from reading, to be set by the first run
    told_a_trim: 2_000,       // from reading, to be set by the first run
    told_a_ripple: 1_500_000, // from reading, to be set by the first run
    told_a_move: 2_000,       // from reading, to be set by the first run
    told_a_turn: 1_000,       // from reading, to be set by the first run
    told_an_undo: 64_000,     // from reading, to be set by the first run
    looks_a_frame: 200_000,   // from reading, to be set by the first run
    looks_for_cues: 2000,     // from reading, to be set by the first run
    unshared_a_change: 8,     // a guess from reading, to be set by the first run
    unshared_a_ripple: 6_000, // a guess from reading, to be set by the first run
    unshared_media: 0,        // a guess from reading, to be set by the first run
};

/// The bytes of what a transaction did, as it is written for the clients.
fn told(applied: &Applied) -> u64 {
    let bytes = serde_json::to_vec(&applied.done).unwrap();
    u64::try_from(bytes.len()).unwrap()
}

/// A change of the session, read as the engine reads it.
fn read(change: &serde_json::Value) -> Change {
    serde_json::from_value(change.clone()).unwrap()
}

/// Do the session on a project of `size`, and hold each step to `today`.
#[allow(
    clippy::too_many_lines,
    reason = "one session of steps, each held to its bound"
)]
fn edit(size: Size, today: &Today) {
    let project = large(&Spec::of(size), SEED);
    let steps = session(&project);
    let mut history = History::new(project);
    let mut bounds = Bounds::of(format!("model: the session on {}", size.name()));
    let mut same = |change: Change, _: &[Op]| change;
    for step in &steps {
        // The project before the step, held so that what the step leaves shared with it can be
        // counted after: holding it adds no copy, since a transaction copies the project it
        // starts from once whoever else holds it.
        let earlier = history.snapshot();
        let before = count::here();
        match step {
            Step::Change { name, change } => {
                let done = history
                    .change(vec![read(change)], "desktop", |change, _| change)
                    .unwrap_or_else(|error| panic!("the {name} is refused: {error}"));
                let copies = count::here().since(before).copies;
                bounds.hold(format!("copies of a {name}"), copies, today.copies_a_change);
                let unshared = Unshared::of(&earlier, history.project());
                let most = if *name == "ripple" {
                    today.unshared_a_ripple
                } else {
                    today.unshared_a_change
                };
                hold_unshared(&mut bounds, &format!("a {name}"), unshared, most, today);
                let most = match *name {
                    "trim" => today.told_a_trim,
                    "ripple" => today.told_a_ripple,
                    _ => today.told_a_move,
                };
                bounds.hold(format!("bytes told of a {name}"), told(&done.applied), most);
            }
            Step::Gesture { name, changes } => {
                let mut most_told = 0;
                let mut most_unshared = Unshared::default();
                for (at, change) in changes.iter().enumerate() {
                    let end = at + 1 == changes.len();
                    let turned = history.snapshot();
                    let done = history
                        .change_in_gesture(vec![read(change)], "desktop", &mut same, name, end)
                        .unwrap_or_else(|error| {
                            panic!("turn {at} of the {name} is refused: {error}")
                        });
                    most_told = most_told.max(told(&done.applied));
                    let unshared = Unshared::of(&turned, history.project());
                    if unshared.of_timelines() > most_unshared.of_timelines() {
                        most_unshared = unshared;
                    }
                }
                hold_unshared(
                    &mut bounds,
                    &format!("a turn of the {name}"),
                    most_unshared,
                    today.unshared_a_change,
                    today,
                );
                // The whole drag changed one clip: everything else is shared with the
                // project before it.
                let unshared = Unshared::of(&earlier, history.project());
                hold_unshared(
                    &mut bounds,
                    &format!("the whole {name}"),
                    unshared,
                    today.unshared_a_change,
                    today,
                );
                let copies = count::here().since(before).copies;
                let turns = u64::from(WHEEL);
                bounds.hold(
                    format!("copies of the {name}"),
                    copies,
                    turns * today.copies_a_change,
                );
                bounds.hold(
                    format!("bytes told of a turn of the {name}"),
                    most_told,
                    today.told_a_turn,
                );
            }
            Step::Undo | Step::Redo => {
                let stepped = if *step == Step::Undo {
                    history.undo("desktop")
                } else {
                    history.redo("desktop")
                };
                let done = stepped.expect("a step to take").unwrap();
                let copies = count::here().since(before).copies;
                let name = step.name();
                let unshared = Unshared::of(&earlier, history.project());
                hold_unshared(
                    &mut bounds,
                    &format!("the {name}"),
                    unshared,
                    today.unshared_a_change,
                    today,
                );
                bounds.hold(
                    format!("copies of the {name}"),
                    copies,
                    today.copies_a_step_back,
                );
                bounds.hold(
                    format!("bytes told of the {name}"),
                    told(&done),
                    today.told_an_undo,
                );
            }
            // The model saves nothing: what a save writes is counted by the store.
            Step::Save => {}
        }
    }
    bounds.finish();
}

/// Hold what a step left unshared of the project before it ([`Unshared`]): its timelines,
/// tracks and clips together to `most`, its media and photos to `today.unshared_media`.
fn hold_unshared(bounds: &mut Bounds, after: &str, unshared: Unshared, most: u64, today: &Today) {
    bounds.hold(
        format!("timelines, tracks and clips not shared after {after}"),
        unshared.of_timelines(),
        most,
    );
    bounds.hold(
        format!("media and photos not shared after {after}"),
        unshared.media + unshared.photos,
        today.unshared_media,
    );
}

/// Ask what [`FRAMES_ASKED`] frames of the main timeline of a project of `size` show, and hold
/// what the searches look at to `today`.
fn resolve(size: Size, today: &Today) {
    let project = large(&Spec::of(size), SEED);
    let main = &project.timelines[0];
    let frames = duration(main);
    let (mut most, mut all, mut most_cues) = (0, 0, 0);
    for asked in 0..FRAMES_ASKED {
        let frame = frames * asked / FRAMES_ASKED;
        let before = count::here();
        let layers = video_at(main, &project, frame);
        let looks = count::here().since(before).looks;
        assert!(layers.len() <= 2 * main.tracks.len());
        most = most.max(looks);
        all += looks;
        let before = count::here();
        let _cues = cues_at(main, frame);
        most_cues = most_cues.max(count::here().since(before).looks);
    }
    let mut bounds = Bounds::of(format!("model: a frame of {}", size.name()));
    bounds.hold("most looks for a frame", most, today.looks_a_frame);
    bounds.hold(
        "mean looks for a frame",
        all / u64::try_from(FRAMES_ASKED).unwrap(),
        today.looks_a_frame,
    );
    bounds.hold(
        "looks for the subtitles of a frame",
        most_cues,
        today.looks_for_cues,
    );
    bounds.finish();
}

/// The clips of every timeline of a project.
fn clips_of(project: &Project) -> usize {
    project
        .timelines
        .iter()
        .flat_map(|timeline| &timeline.tracks)
        .map(|track| track.clips.len())
        .sum()
}

#[test]
fn the_session_on_a_project_of_the_middle_size_copies_and_tells_no_more_than_today() {
    edit(Size::M, &M);
}

#[test]
#[ignore = "a film is copied whole for every change today: run by name, in a release build"]
fn the_session_on_a_film_copies_and_tells_no_more_than_today() {
    edit(Size::L, &L);
}

#[test]
fn a_frame_of_a_project_of_the_middle_size_is_found_by_no_more_looks_than_today() {
    resolve(Size::M, &M);
}

#[test]
#[ignore = "a film is made and checked slowly today: run by name, in a release build"]
fn a_frame_of_a_film_is_found_by_no_more_looks_than_today() {
    resolve(Size::L, &L);
}

#[test]
#[ignore = "a film is made and checked slowly today: run by name, in a release build"]
fn a_film_has_what_its_size_says_and_the_same_seed_writes_the_same_bytes() {
    let spec = Spec::of(Size::L);
    let project = large(&spec, SEED);
    let main = Counts::of(&project.timelines[0]);
    assert_eq!(
        main,
        Counts {
            video_tracks: 8,
            audio_tracks: 24,
            video_clips: 3000,
            audio_clips: 5000,
            transitions: 300,
            cues: 2000,
            graded: 3000,
            nodes: 6000,
            keyframes: 50_000,
            markers: main.markers,
            frames: main.frames,
        }
    );
    assert!(main.frames <= 216_000 && main.frames > 210_000, "{main:?}");
    assert_eq!(project.media.len(), 5000);
    assert_eq!(project.photos.len(), 500);
    assert_eq!(project.timelines.len(), 30);
    for older in &project.timelines[1..=10] {
        let counts = Counts::of(older);
        assert!(counts.video_clips + counts.audio_clips > 7400, "{counts:?}");
        assert!(counts.keyframes > 45_000, "{counts:?}");
    }
    let clips = clips_of(&project);
    assert!((85_000..=90_000).contains(&clips), "{clips} clips");
    let first = written(&project);
    eprintln!(
        "{{\"size\":\"L\",\"clips\":{clips},\"bytes_of_the_file\":{}}}",
        first.0
    );
    let mut checked = project;
    assert!(checked.validate().is_ok());
    drop(checked);
    assert_eq!(written(&large(&spec, SEED)), first);
}

#[test]
#[ignore = "the largest project takes minutes and gigabytes today: run by name, in a release build"]
fn the_largest_project_has_what_its_size_says_and_the_same_seed_writes_the_same_bytes() {
    let spec = Spec::of(Size::Xl);
    let project = large(&spec, SEED);
    let main = Counts::of(&project.timelines[0]);
    assert_eq!(
        main,
        Counts {
            video_tracks: 20,
            audio_tracks: 40,
            video_clips: 8000,
            audio_clips: 12_000,
            transitions: 750,
            cues: 5000,
            graded: 8000,
            nodes: 24_000,
            keyframes: 100_000,
            markers: main.markers,
            frames: main.frames,
        }
    );
    assert_eq!(project.media.len(), 20_000);
    assert_eq!(project.photos.len(), 5000);
    assert_eq!(project.timelines.len(), 300);
    let clips = clips_of(&project);
    assert!((290_000..=305_000).contains(&clips), "{clips} clips");
    let first = written(&project);
    eprintln!(
        "{{\"size\":\"XL\",\"clips\":{clips},\"bytes_of_the_file\":{}}}",
        first.0
    );
    drop(project);
    assert_eq!(written(&large(&spec, SEED)), first);
}
