//! The renderer of the render cache: what it plans, the bands, the keys that the timelines ask
//! for, the jobs asked for (none of these needs a card); and, where there is an adapter, what it
//! writes and when (else those tests are skipped, unless `COLUMBINA_REQUIRE_GPU` is 1).
//!
//! Bounds that are guesses until run, in one place: how long the renderer is waited for
//! ([`WAITED`]) and how long it is watched doing nothing ([`IDLE`]).

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use columbina_cache::key::Memo;
use columbina_cache::{Budget, Engine as Card, Entry, Format, Key, Kind, Store, Volume};
use columbina_lut::Roots;
use columbina_model::fusion::{
    Composition, Input, Kind as NodeKind, Link, Node, NodeKind as Params,
};
use columbina_model::project::{Clip, Project, Source as ClipSource, Track, TrackKind};
use columbina_model::render_cache::{CacheMode, Mark as Marked};
use columbina_model::shared::shared;
use columbina_model::Rgba;
use serde_json::{json, Value};

use super::*;
use crate::cache_room::{Clean, Folder, ProjectMarks};
use crate::play::cache::Hub as _;

/// How long the renderer is waited for (a guess until run).
const WAITED: Duration = Duration::from_secs(30);

/// How long the renderer is watched doing nothing where it is to do nothing (a guess until
/// run).
const IDLE: Duration = Duration::from_millis(1500);

/// The largest side of a texture that the keys of these tests are made for.
const MOST: u32 = 8192;

/// A volume that has room.
struct Roomy;

impl Volume for Roomy {
    fn free_bytes(&self, _dir: &Path) -> std::io::Result<u64> {
        Ok(u64::MAX / 4)
    }
}

/// The composition of the tests: the picture of the clip laid over a blue Background by
/// `blend`, a picture of its own.
fn over_blue(blend: f64) -> Composition {
    let mut behind = Node::new("bg", NodeKind::Background);
    if let Params::Background(background) = &mut behind.kind {
        background.color.b = 1.0.into();
    }
    let mut over = Node::new("over", NodeKind::Merge);
    if let Params::Merge(merge) = &mut over.kind {
        merge.blend = blend.into();
    }
    let mut composition = Composition {
        nodes: vec![
            Node::new("in", NodeKind::MediaIn),
            behind,
            over,
            Node::new("out", NodeKind::MediaOut),
        ],
        links: vec![
            Link::new("bg", "over", Input::Background),
            Link::new("in", "over", Input::Foreground),
            Link::new("over", "out", Input::Input),
        ],
    };
    composition.sort_links();
    composition
}

/// A clip of orange from `start`, 20 frames long, made smaller, composed over blue by `blend`.
fn composed(id: &str, start: i64, blend: f64) -> Clip {
    let mut clip = Clip::new(
        id,
        ClipSource::Color {
            color: Rgba([200, 110, 40, 255]),
        },
        start,
        20,
    );
    clip.fusion = Some(over_blue(blend));
    clip.transform.scale = 0.5.into();
    clip
}

/// t1 of 64 × 36: c1 over the frames 0 to 19 and c2 over 20 to 39, each composed over blue;
/// the cache in `mode`.
fn project_of(mode: CacheMode) -> Project {
    let mut project = Project::sample();
    let timeline = &mut project.timelines[0];
    (timeline.width, timeline.height) = (64, 36);
    timeline.tracks = shared(vec![Track::new("V1", TrackKind::Video)
        .with_clips(vec![composed("c1", 0, 0.5), composed("c2", 20, 0.5)])]);
    project.cache.mode = mode;
    project
}

/// The clip `id` of the timeline of `project`.
fn clip_mut<'a>(project: &'a mut Project, id: &str) -> &'a mut Clip {
    project.timelines[0].tracks[0]
        .clips
        .iter_mut()
        .find(|clip| clip.id == id)
        .unwrap()
}

/// What the thread of the keys would hand on of `project`, drawn as on a software adapter.
fn made_of(project: &Project) -> Made {
    let project = Arc::new(project.clone());
    let roots = Roots {
        project: None,
        library: Vec::new(),
    };
    let engine = Card::of_this_build(true);
    let table = Table::of_timeline(&project, 0, (engine, MOST), &roots, &mut Memo::default())
        .expect("the timeline is there");
    Made {
        table: Arc::new(table),
        project,
        engine,
        most: MOST,
        roots,
    }
}

/// A store in `dir`.
fn store_in(dir: &Path) -> Arc<Mutex<Store>> {
    Arc::new(Mutex::new(Store::open(dir, Budget::default()).unwrap()))
}

/// An entry of a few bytes written for `key`.
fn put(store: &Mutex<Store>, key: Key) {
    let frames = [key];
    let entry = Entry {
        key,
        kind: Kind::User,
        format: Format::Lossless,
        frames: &frames,
        payload: &[1, 2, 3],
    };
    store
        .lock()
        .unwrap()
        .write(&entry, &Roomy, &|_| true)
        .unwrap();
}

/// The key of the frame `frame` of the clip `clip` in `made`.
fn key_of(made: &Made, clip: &str, frame: i64) -> Key {
    made.table.keys().clip_frame(clip, frame).unwrap()
}

/// The frames of `due`, in their order.
fn frames(due: &[Due]) -> Vec<i64> {
    due.iter().map(|due| due.frame).collect()
}

/// The frames planned of `project` for the work done unasked, as `heavy` found the clips,
/// with `store`, the playhead at `playhead`.
fn planned(project: &Project, heavy: &Heavy, store: &Mutex<Store>, playhead: i64) -> Vec<Due> {
    let made = made_of(project);
    let store = store.lock().unwrap();
    plan(
        &made.table,
        &made.project,
        &ProjectMarks,
        store.index(),
        playhead,
        &Wanting::Background(heavy),
    )
}

#[test]
fn the_renderer_plans_what_the_mode_wants_and_the_store_lacks_nearest_the_playhead_first() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let mut project = project_of(CacheMode::Smart);
    clip_mut(&mut project, "c2").cache.fusion_output = Marked::Off;
    let due = planned(&project, &Heavy::default(), &store, 10);
    assert_eq!(due.len(), 20);
    assert_eq!(frames(&due)[..5], [10, 9, 11, 8, 12]);
    let made = made_of(&project);
    assert!(due
        .iter()
        .all(|due| due.layers == [("c1".to_owned(), key_of(&made, "c1", due.frame), Kind::Smart)]));

    // What the store has is not made again.
    put(&store, key_of(&made, "c1", 10));
    put(&store, key_of(&made, "c1", 11));
    let due = planned(&project, &Heavy::default(), &store, 10);
    assert_eq!(due.len(), 18);
    assert_eq!(frames(&due)[..3], [9, 8, 12]);
}

#[test]
fn the_renderer_plans_nothing_with_the_cache_off_and_in_user_mode_only_what_is_marked() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let off = project_of(CacheMode::Off);
    assert_eq!(planned(&off, &Heavy::default(), &store, 0), [] as [Due; 0]);

    let mut user = project_of(CacheMode::User);
    user.cache.user_fusion_effects = false;
    assert_eq!(planned(&user, &Heavy::default(), &store, 0), [] as [Due; 0]);
    clip_mut(&mut user, "c2").cache.fusion_output = Marked::On;
    let due = planned(&user, &Heavy::default(), &store, 0);
    assert_eq!(frames(&due), (20..40).collect::<Vec<i64>>());
    assert!(due.iter().all(|due| due.layers.len() == 1
        && due.layers[0].0 == "c2"
        && due.layers[0].2 == Kind::User));
}

#[test]
fn smart_plans_no_clip_found_fast_and_no_clip_whose_composition_shows_its_source_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let mut project = project_of(CacheMode::Smart);
    clip_mut(&mut project, "c2").fusion = Some(Composition::default());
    let made = made_of(&project);
    let source = made.table.keys().clip("c1").unwrap().source();
    let mut heavy = Heavy::default();
    let frame = Duration::from_millis(40);
    for _ in 0..smart::MEASURED {
        heavy.measured(source, Duration::from_millis(2), frame);
    }
    assert_eq!(heavy.verdict(source), Some(smart::Verdict::Fast));
    assert_eq!(planned(&project, &heavy, &store, 0), [] as [Due; 0]);
}

#[test]
fn a_job_asks_for_its_frames_of_every_clip_not_marked_off_as_the_users() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let mut project = project_of(CacheMode::Off);
    let ask = Ask {
        clips: Some(vec!["c2".into()]),
        from: Some(25),
        to: Some(30),
        span: false,
    };
    let wanted = |project: &Project| {
        let made = made_of(project);
        let store = store.lock().unwrap();
        plan(
            &made.table,
            &made.project,
            &ProjectMarks,
            store.index(),
            0,
            &Wanting::Asked(&ask),
        )
    };
    let due = wanted(&project);
    assert_eq!(frames(&due), [25, 26, 27, 28, 29]);
    assert!(due.iter().all(|due| due.layers[0].2 == Kind::User));
    clip_mut(&mut project, "c2").cache.fusion_output = Marked::Off;
    assert_eq!(wanted(&project), [] as [Due; 0]);
}

#[test]
fn smart_keeps_only_the_source_sides_whose_frames_are_slow_to_make() {
    let project = Project::sample();
    let clip = composed("c1", 0, 0.5);
    assert!(smart::candidate(&project, &clip));
    let mut plain = clip.clone();
    plain.fusion = Some(Composition::default());
    assert!(!smart::candidate(&project, &plain));
    plain.fusion = None;
    assert!(!smart::candidate(&project, &plain));

    let frame = Duration::from_millis(40);
    let slow = Key::from_bytes([1; 16]);
    let fast = Key::from_bytes([2; 16]);
    let mut heavy = Heavy::default();
    assert!(heavy.keeps(true, Some(slow)));
    assert!(!heavy.keeps(false, Some(slow)));
    // A frame is stored only where it was slow itself, until the side is judged.
    assert!(heavy.measured(slow, Duration::from_millis(30), frame));
    assert!(!heavy.measured(slow, Duration::from_millis(5), frame));
    assert!(heavy.measured(slow, Duration::from_millis(25), frame));
    assert_eq!(heavy.verdict(slow), Some(smart::Verdict::Slow));
    assert!(heavy.measured(slow, Duration::from_millis(1), frame));
    for _ in 0..smart::MEASURED {
        assert!(!heavy.measured(fast, Duration::from_millis(3), frame));
    }
    assert_eq!(heavy.verdict(fast), Some(smart::Verdict::Fast));
    assert!(!heavy.keeps(true, Some(fast)));

    // The monitor found it late while playing: it is slow, whatever was measured.
    let version = heavy.version();
    heavy.slow(&[fast]);
    assert!(heavy.keeps(true, Some(fast)));
    assert!(heavy.measured(fast, Duration::from_millis(1), frame));
    assert_ne!(heavy.version(), version);
}

#[test]
fn a_clip_of_optical_flow_without_a_composition_is_a_candidate_whose_frames_are_planned() {
    // c1 of the sample, of media, retimed by Optical Flow: in Smart mode, as a project is at
    // first, it is drawn through an intermediate picture of its source (RC16), and kept.
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let mut project = Project::sample();
    project.timelines[0].tracks[0].clips[0].retime_process =
        columbina_model::retime::RetimeProcess::OpticalFlow;
    let clip = project.timelines[0].tracks[0].clips[0].clone();
    assert!(smart::candidate(&project, &clip));
    let due = planned(&project, &Heavy::default(), &store, 0);
    assert_eq!(due.len(), 100);
    let made = made_of(&project);
    assert!(due
        .iter()
        .all(|due| due.layers == [("c1".to_owned(), key_of(&made, "c1", due.frame), Kind::Smart)]));
    // With the cache off it is drawn directly, and nothing of it is kept.
    project.cache.mode = CacheMode::Off;
    assert!(!smart::candidate(&project, &clip));
    assert_eq!(
        planned(&project, &Heavy::default(), &store, 0),
        [] as [Due; 0]
    );
}

/// The bands of `project`, whose clips are both marked On in User mode, with `store`.
fn banded(project: &Project, store: &Mutex<Store>) -> Bands {
    let made = made_of(project);
    let store = store.lock().unwrap();
    bands_of(&made, &ProjectMarks, &Heavy::default(), store.index(), &[])
}

/// A band.
const fn band(from: i64, to: i64, cached: bool) -> bands::Band {
    bands::Band { from, to, cached }
}

#[test]
fn an_edit_turns_the_frames_of_the_clip_changed_red_and_leaves_the_others_blue() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(dir.path());
    let mut project = project_of(CacheMode::User);
    for id in ["c1", "c2"] {
        clip_mut(&mut project, id).cache.fusion_output = Marked::On;
    }
    assert_eq!(banded(&project, &store).clip, [band(0, 40, false)]);
    let made = made_of(&project);
    for (clip, from) in [("c1", 0), ("c2", 20)] {
        for frame in from..from + 20 {
            put(&store, key_of(&made, clip, frame));
        }
    }
    let bands = banded(&project, &store);
    assert_eq!(bands.timeline, project.timelines[0].id);
    assert_eq!(bands.clip, [band(0, 40, true)]);
    assert_eq!(bands.span, [] as [bands::Band; 0]);

    let mut edited = project.clone();
    clip_mut(&mut edited, "c1").fusion = Some(over_blue(0.25));
    assert_eq!(
        banded(&edited, &store).clip,
        [band(0, 20, false), band(20, 40, true)]
    );
    // An edit that decides no pixel of a clip (its name) leaves its frames blue.
    let mut renamed = project.clone();
    clip_mut(&mut renamed, "c2").name = Some("renamed".into());
    assert_eq!(banded(&renamed, &store).clip, [band(0, 40, true)]);
    // Undone, it is blue again.
    assert_eq!(banded(&project, &store).clip, [band(0, 40, true)]);
    // A clip marked Color Output asks for its frames after every layer, none of them cached.
    clip_mut(&mut project, "c2").cache.color_output = true;
    assert_eq!(banded(&project, &store).span, [band(20, 40, false)]);
}

#[test]
fn the_keys_that_the_timelines_ask_for_let_clean_delete_exactly_the_unused_entries() {
    let dir = tempfile::tempdir().unwrap();
    let project = project_of(CacheMode::Smart);
    let made = made_of(&project);
    let mut folder = Folder::open(dir.path(), Budget::default());
    let store = folder.store().unwrap();
    for frame in 0..20 {
        put(&store, key_of(&made, "c1", frame));
    }
    for byte in 1..=3 {
        put(&store, Key::from_bytes([byte; 16]));
    }
    // Until the keys are known, nothing is unused.
    assert_eq!(folder.clean(Clean::RenderUnused, &project).deleted, 0);

    let known = made.clone();
    folder.set_live(Arc::new(move |project: &Project| {
        Some(live_of(&known, &Arc::new(project.clone())))
    }));
    let cleaned = folder.clean(Clean::RenderUnused, &project);
    assert_eq!(cleaned.deleted, 3);
    assert_eq!(store.lock().unwrap().index().records().count(), 20);
    // The entries of a clip that another timeline shows are asked for too.
    let mut two = project.clone();
    let mut other = two.timelines[0].clone();
    other.id = "t2".into();
    two.timelines[0].tracks[0].clips.clear();
    two.timelines.push(other);
    assert_eq!(folder.clean(Clean::RenderUnused, &two).deleted, 0);
}

/// A hub, and what it told: each notification by its method and its parameters.
type Told = (Arc<Hub>, Arc<Mutex<Vec<(String, Value)>>>);

/// A hub whose notifications are kept in `told`.
fn hub_told() -> Told {
    let told = Arc::new(Mutex::new(Vec::new()));
    let hub = Hub::new(Arc::new(ProjectMarks), {
        let told = Arc::clone(&told);
        Arc::new(move |method: &str, params: &Value| {
            told.lock()
                .unwrap()
                .push((method.to_owned(), params.clone()));
        })
    });
    (hub, told)
}

#[test]
fn a_job_is_asked_for_one_at_a_time_and_cancelled_by_its_id() {
    let (hub, _) = hub_told();
    let raw = |text: &str| RawValue::from_string(text.to_owned()).unwrap();
    let asked = answer(
        &hub,
        true,
        "cache.render",
        Some(&*raw(r#"{"clips": ["c1"]}"#)),
    )
    .unwrap();
    assert_eq!(asked["job"], "cache-1");
    assert_eq!(asked["state"], "running");
    assert!(answer(&hub, true, "cache.render", Some(&*raw("{}"))).is_err());
    assert!(answer(
        &hub,
        true,
        "cache.cancel",
        Some(&*raw(r#"{"job": "cache-9"}"#))
    )
    .is_err());
    let cancelled = answer(
        &hub,
        true,
        "cache.cancel",
        Some(&*raw(r#"{"job": "cache-1"}"#)),
    )
    .unwrap();
    assert_eq!(cancelled["state"], "cancelled");
    assert!(hub.cancelled("cache-1"));
    // The renderer does not undo a cancel with what it had of the job.
    let mut stale = hub.job().unwrap();
    stale.state = JobState::Running;
    assert!(!hub.progress(&stale));
    assert_eq!(hub.job().unwrap().state, JobState::Cancelled);
    let again = answer(
        &hub,
        true,
        "cache.render",
        Some(&*raw(r#"{"from": 0, "to": 10}"#)),
    )
    .unwrap();
    assert_eq!(again["job"], "cache-2");
    // A range that ends before it starts, and a renderer that cannot run, are refused.
    let (other, _) = hub_told();
    assert!(answer(
        &other,
        true,
        "cache.render",
        Some(&*raw(r#"{"from": 5, "to": 5}"#))
    )
    .is_err());
    assert!(answer(&other, false, "cache.render", Some(&*raw("{}"))).is_err());
    assert_eq!(
        answer(&other, true, "cache.bands", None).unwrap(),
        Value::Null
    );
}

#[test]
fn a_job_asked_for_spans_takes_frames_and_no_clips() {
    let (hub, _) = hub_told();
    let raw = |text: &str| RawValue::from_string(text.to_owned()).unwrap();
    let both = answer(
        &hub,
        true,
        "cache.render",
        Some(&*raw(r#"{"span": true, "clips": ["c1"]}"#)),
    );
    assert_eq!(
        both.err().map(|fault| fault.code),
        Some(rpc::INVALID_PARAMS)
    );
    let asked = answer(
        &hub,
        true,
        "cache.render",
        Some(&*raw(r#"{"span": true, "from": 10}"#)),
    )
    .unwrap();
    assert_eq!(asked["job"], "cache-1");
    assert_eq!(
        hub.job().map(|job| job.ask),
        Some(Ask {
            clips: None,
            from: Some(10),
            to: None,
            span: true,
        })
    );
}

/// A renderer of `store`, its hub telling into `told`, allowed by `permit`, the playhead at 0
/// and nothing playing.
fn renderer(hub: &Arc<Hub>, store: &Arc<Mutex<Store>>, permit: &Permit, luts: &Path) -> Renderer {
    Renderer::start(Setup {
        hub: Arc::clone(hub),
        store: Arc::clone(store),
        volume: Arc::new(Roomy),
        permit: permit.clone(),
        graphics: Graphics::new(),
        luts: LutPlaces::with_library(luts, vec![]),
        video: crate::video_ai::Hooks::default(),
        looks: Looks {
            playhead: Box::new(|| Some(0)),
            busy: Box::new(|| false),
        },
    })
}

/// The keys of the entries of `store`, in the order they were written.
fn written(store: &Mutex<Store>) -> Vec<Key> {
    let store = store.lock().unwrap();
    let mut records: Vec<(u64, Key)> = store
        .index()
        .records()
        .map(|record| (record.last_used, record.key))
        .collect();
    records.sort_unstable();
    records.into_iter().map(|(_, key)| key).collect()
}

/// Wait until `store` has `count` entries.
fn until_written(store: &Mutex<Store>, count: usize) {
    let until = Instant::now() + WAITED;
    while store.lock().unwrap().index().records().count() < count {
        assert!(Instant::now() < until, "{count} entries written");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_renderer_writes_what_the_mode_wants_nearest_first_and_only_while_it_is_allowed() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(&dir.path().join("cache"));
    let (hub, _) = hub_told();
    let permit = Permit::new();
    let render = renderer(&hub, &store, &permit, dir.path());
    let mut project = project_of(CacheMode::User);
    project.cache.user_fusion_effects = false;
    clip_mut(&mut project, "c1").cache.fusion_output = Marked::On;
    let made = made_of(&project);
    hub.made(made.clone());

    // The desktop has not said that the user is there: nothing is made.
    std::thread::sleep(IDLE);
    assert_eq!(written(&store), [] as [Key; 0]);

    permit.told(Instant::now(), true, Duration::from_secs(10));
    until_written(&store, 20);
    let wanted: Vec<Key> = (0..20).map(|frame| key_of(&made, "c1", frame)).collect();
    assert_eq!(written(&store), wanted);
    // Nothing of c2, which the mode does not keep.
    std::thread::sleep(IDLE);
    assert_eq!(store.lock().unwrap().index().records().count(), 20);

    // Paused, the renderer makes nothing of an edit.
    permit.set_paused(true);
    let mut edited = project.clone();
    clip_mut(&mut edited, "c1").fusion = Some(over_blue(0.25));
    hub.made(made_of(&edited));
    std::thread::sleep(IDLE);
    assert_eq!(store.lock().unwrap().index().records().count(), 20);
    render.stop();
}

#[test]
fn a_frame_being_made_is_dropped_where_it_must_stop_and_nothing_is_drawn() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let project = project_of(CacheMode::User);
    let made = made_of(&project);
    let mut maker = Maker::new(Graphics::new(), LutPlaces::with_library(dir.path(), vec![]));
    let due = Due {
        frame: 3,
        layers: vec![("c1".into(), key_of(&made, "c1", 3), Kind::User)],
        span: None,
    };
    assert_eq!(maker.make(&made, &due, &|| true).err(), Some(Halt::Stopped));
    assert!(!maker.holds());
    let drawn = maker.make(&made, &due, &|| false).unwrap();
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].key, key_of(&made, "c1", 3));
    assert!(maker.holds());
    // Let go once it has been idle long enough.
    maker.release_idle(Instant::now() + RELEASE);
    assert!(!maker.holds());
}

#[test]
fn a_job_asked_for_reports_its_progress_to_the_end_and_its_entries_are_the_users() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(&dir.path().join("cache"));
    let (hub, told) = hub_told();
    // The window is in front; the user works: work unasked would wait, the job does not.
    let permit = Permit::new();
    permit.told(Instant::now(), true, Duration::ZERO);
    let render = renderer(&hub, &store, &permit, dir.path());
    let project = project_of(CacheMode::Off);
    hub.made(made_of(&project));
    hub.ask(Ask {
        clips: Some(vec!["c2".into()]),
        from: None,
        to: None,
        span: false,
    })
    .unwrap();
    let until = Instant::now() + WAITED;
    while hub.job().is_some_and(|job| !job.state.ended()) {
        assert!(Instant::now() < until, "the job ends");
        std::thread::sleep(Duration::from_millis(5));
    }
    let job = hub.job().unwrap();
    assert_eq!(
        (job.state, job.done, job.total),
        (JobState::Done, 20, Some(20))
    );
    let store_now = store.lock().unwrap();
    assert!(store_now
        .index()
        .records()
        .all(|record| record.kind == Kind::User));
    assert_eq!(store_now.index().records().count(), 20);
    drop(store_now);
    let notes: Vec<Value> = told
        .lock()
        .unwrap()
        .iter()
        .filter(|(method, _)| method == "cache.progress")
        .map(|(_, note)| note.clone())
        .collect();
    assert_eq!(
        notes.last(),
        Some(&json!({"job": "cache-1", "state": "done", "done": 20, "total": 20, "message": null}))
    );

    // One cancelled at once makes no more than the frame under way. The store is held until it
    // is cancelled: the renderer plans no frame meanwhile, however long this thread is held up.
    let held = store.lock().unwrap();
    hub.ask(Ask::default()).unwrap();
    hub.cancel("cache-2").unwrap();
    drop(held);
    std::thread::sleep(IDLE);
    assert_eq!(hub.job().unwrap().state, JobState::Cancelled);
    assert!(store.lock().unwrap().index().records().count() <= 21);
    render.stop();
}

#[test]
fn the_renderer_tells_the_bands_when_they_change() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let store = store_in(&dir.path().join("cache"));
    let (hub, told) = hub_told();
    let permit = Permit::new();
    let render = renderer(&hub, &store, &permit, dir.path());
    let mut project = project_of(CacheMode::User);
    clip_mut(&mut project, "c1").cache.fusion_output = Marked::On;
    project.cache.user_fusion_effects = false;
    hub.made(made_of(&project));
    let until = Instant::now() + WAITED;
    while told.lock().unwrap().is_empty() {
        assert!(Instant::now() < until, "the bands are told");
        std::thread::sleep(Duration::from_millis(5));
    }
    let (method, note) = told.lock().unwrap()[0].clone();
    assert_eq!(method, "cache.changed");
    assert_eq!(
        note["clip"],
        json!([{"from": 0, "to": 20, "cached": false}])
    );
    assert_eq!(hub.bands(), note);
    // Nothing changed: nothing more is told.
    std::thread::sleep(IDLE);
    assert_eq!(told.lock().unwrap().len(), 1);
    render.stop();
}
