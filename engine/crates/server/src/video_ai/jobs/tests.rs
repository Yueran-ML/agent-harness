//! The video jobs held to video spec §7, with kinds, lanes and an end of each job of the tests'
//! own (`VideoJobs::with_runner`), and a teller that keeps what is told (`attach_with`); and what
//! `video_ai` itself says of operations (`unseen`, §7.5) and of the files of Super Scale that a
//! transaction names (`check_transaction`, §7.8), and the hooks of the draw paths.
//!
//! The waits are bounds, not measures. Each is a guess:
//!
//! | bound | value | what it bounds (a guess) |
//! |---|---|---|
//! | [`WAIT`] | 20 s | the most that a job of a few milliseconds takes to be run and told on a busy machine |
//! | [`PAUSE`] | 300 ms | how long a test looks that a job does not start: longer than a lane that is woken takes to start one that may start |
//! | the permit told "idle for 10 s" | allows for 60 s | longer than any of these tests takes |

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use columbina_ai::ranges::Ranges;
use columbina_infer::Cancel;
use columbina_model::{Op, Project};
use serde_json::{json, Value};

use super::queue::{LaneOf, Note, Runner, Trim};
use super::{
    checked, lane_of, run_kind, series_of_kind, subject_of, Lane, Progress, VideoJobContext,
    VideoJobs, KINDS,
};
use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::session::Kind;
use crate::video_ai::{check_scaled, fill, scaled_name, Hooks, VideoParts};

/// The most that a test waits for what it waits for (a guess).
const WAIT: Duration = Duration::from_secs(20);

/// How long a test looks that something does not happen (a guess).
const PAUSE: Duration = Duration::from_millis(300);

/// The notes that the tests' teller was told, in their order.
#[derive(Default)]
struct Told {
    notes: Mutex<Vec<Note>>,
    more: Condvar,
}

impl Told {
    fn keep(&self, note: &Note) {
        self.notes.lock().unwrap().push(note.clone());
        self.more.notify_all();
    }

    /// The params of every note `method` told so far.
    fn of(&self, method: &str) -> Vec<Value> {
        self.notes
            .lock()
            .unwrap()
            .iter()
            .filter(|note| note.method == method)
            .map(|note| note.params.clone())
            .collect()
    }

    /// The params of every `video.job.finished`, once at least `count` are told.
    fn finished(&self, count: usize) -> Vec<Value> {
        let deadline = Instant::now() + WAIT;
        let mut notes = self.notes.lock().unwrap();
        loop {
            let ended: Vec<Value> = notes
                .iter()
                .filter(|note| note.method == "video.job.finished")
                .map(|note| note.params.clone())
                .collect();
            if ended.len() >= count {
                return ended;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert_ne!(
                left,
                Duration::ZERO,
                "{} jobs ended: {:?}",
                ended.len(),
                *notes
            );
            notes = self.more.wait_timeout(notes, left).unwrap().0;
        }
    }

    /// The params of every `video.job.progress` of `job` told so far.
    fn progress_of(&self, job: &str) -> Vec<Value> {
        self.of("video.job.progress")
            .into_iter()
            .filter(|params| params["job"] == job)
            .collect()
    }
}

/// What jobs of a test wait on until it is opened, or they are cancelled.
#[derive(Default)]
struct Gate(AtomicBool);

impl Gate {
    fn open(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Wait until it is opened, the job is cancelled, or [`WAIT`] has gone by.
    fn wait(&self, context: &VideoJobContext<'_>) {
        let deadline = Instant::now() + WAIT;
        while !self.0.load(Ordering::SeqCst) && !context.cancelled() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// The video jobs of an engine of the sample project, run by the test's kinds, with what they
/// told.
struct Bench {
    jobs: Arc<VideoJobs>,
    parts: Arc<VideoParts>,
    told: Arc<Told>,
    /// Whether a monitor plays.
    playing: Arc<AtomicBool>,
    _runtime: tokio::runtime::Runtime,
    _dir: tempfile::TempDir,
}

impl Bench {
    /// A job asked by the desktop: its id.
    fn ask(&self, params: Value) -> String {
        self.jobs.ask(Kind::Desktop, params).unwrap()
    }

    /// A job asked by the desktop that is refused: why.
    fn ask_refused(&self, params: Value) -> crate::rpc::Fault {
        self.jobs.ask(Kind::Desktop, params).unwrap_err()
    }

    /// The permit allows the engine's own jobs from now on (for a minute).
    fn allow(&self) {
        self.parts
            .permit
            .told(Instant::now(), true, Duration::from_secs(10));
    }

    /// The revision that the project is at.
    fn revision(&self) -> u64 {
        self.parts.state.blocking_lock().revision()
    }
}

/// Video jobs whose jobs `run` runs in the lanes that `lane` gives, `trim` done after each, and
/// whose fill looks at a project with `wants`; what they tell kept.
fn bench(run: Runner, lane: LaneOf, trim: Trim, wants: fill::Wants) -> Bench {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let jobs = Arc::new(VideoJobs::with_runner(run, lane, trim));
    let playing = Arc::new(AtomicBool::new(false));
    let parts = VideoParts::for_tests(dir.path(), Arc::clone(&jobs), &runtime, &playing);
    let told = Arc::new(Told::default());
    let keeping = Arc::clone(&told);
    VideoJobs::attach_with(
        &jobs,
        &parts,
        Box::new(move |_: &VideoParts, note: &Note| {
            keeping.keep(note);
        }),
        wants,
    );
    Bench {
        jobs,
        parts,
        told,
        playing,
        _runtime: runtime,
        _dir: dir,
    }
}

/// A kind of the tests' own.
fn runner(
    run: impl Fn(&mut VideoJobContext<'_>, &Value) -> Result<JobOutcome, JobFailure>
        + Send
        + Sync
        + 'static,
) -> Runner {
    Arc::new(run)
}

/// A kind that does nothing.
fn idle() -> Runner {
    runner(|_: &mut VideoJobContext<'_>, _: &Value| Ok(nothing()))
}

/// Every job in the lane of the processor.
fn cpu() -> LaneOf {
    Arc::new(|_: &VideoParts, _: &Value| Lane::Cpu)
}

/// Jobs of `depth` in the lane of the card, the others in the lane of the processor.
fn by_kind() -> LaneOf {
    Arc::new(|_: &VideoParts, params: &Value| {
        if params["kind"] == "depth" {
            Lane::Gpu
        } else {
            Lane::Cpu
        }
    })
}

/// Nothing done after a job.
fn no_trim() -> Trim {
    Arc::new(|_: &VideoParts| {})
}

/// A project that asks nothing of models.
fn no_wants() -> fill::Wants {
    Arc::new(|_: &Project| Vec::new())
}

/// What changes nothing and reads nothing.
fn nothing() -> JobOutcome {
    JobOutcome {
        changes: vec![],
        check: Box::new(|_: &Project| true),
        result: Value::Null,
        unrecorded: false,
    }
}

/// A real audio-assistant queue on a two-second WAV. Only Silero's probabilities are fake;
/// the Leveler envelope, bus measurement and transaction all use the production paths.
fn assistant_bench(speech_ready: bool, existing_leveler: bool) -> Option<Bench> {
    use crate::test_media::{self, Sample};
    use crate::video_ai::speech::transcribe::vad_id;
    use crate::video_ai::store::{Encoding, Series};

    let media = test_media::media(Sample::Wav)?;
    let bench = bench(runner(run_kind), cpu(), no_trim(), no_wants());
    let mut project = Project::sample();
    project.media[0].path = media.path.to_string_lossy().into_owned();
    project.media[0].facts = columbina_media::probe(&media.path).unwrap();
    let timeline = &mut project.timelines[0];
    timeline
        .tracks
        .retain(|track| track.kind == columbina_model::TrackKind::Audio);
    let track = &mut timeline.tracks[0];
    track.category = Some(columbina_model::audio::sound_ai::TrackCategory::Dialogue);
    track.clips[0].start = 0;
    track.clips[0].length = 50;
    *track.clips[0].source_in_mut().unwrap() = columbina_model::Time {
        ticks: 0,
        scale: 25,
    };
    if existing_leveler {
        track.audio.strip.sound_ai = Some(
            serde_json::from_value(json!({
                "dialogue_leveler": {"on": true, "output_gain_db": 6.0},
            }))
            .unwrap(),
        );
    }
    if speech_ready {
        let vad = Series::open(
            &bench.parts.stores,
            &vad_id(&project.media[0]),
            4096,
            Encoding::Packed,
        )
        .unwrap();
        // 63 blocks of 32 ms cover the whole two-second WAV; every block is speech.
        for block in 0..63 {
            vad.put(block, &[255]).unwrap();
        }
        vad.flush().unwrap();
    }
    *bench.parts.state.blocking_lock() = crate::session::State::with_project_for_tests(project);
    Some(bench)
}

#[test]
fn an_audio_assistant_request_measures_its_completed_processing_in_a_cold_or_warm_cache() {
    use crate::video_ai::sound::plan::{leveler_id, leveler_job, ENCODING, LEVELER_CHUNK, RATE};
    use crate::video_ai::store::Series;
    use columbina_model::audio::sound_ai::DialogueLeveler;

    for existing in [false, true] {
        let mut answers = Vec::new();
        for warm in [false, true] {
            let Some(bench) = assistant_bench(true, existing) else {
                return;
            };
            let leveler = DialogueLeveler {
                output_gain_db: if existing { 6.0 } else { 0.0 },
                ..DialogueLeveler::default()
            };
            if warm {
                bench.ask(leveler_job("m1", &leveler));
                assert_eq!(bench.told.finished(1)[0]["outcome"], "done");
            }
            let job = bench
                .ask(json!({"kind": "audio_assistant", "timeline": "t1", "standard": "streaming"}));
            let notes = bench.told.finished(if warm { 2 } else { 1 });
            let ended = notes.iter().find(|note| note["job"] == job).unwrap();
            assert_eq!(ended["outcome"], "done", "{ended}");
            let project = bench.parts.state.blocking_lock().snapshot();
            let series = Series::open(
                &bench.parts.stores,
                &leveler_id(&project.media[0], &leveler, RATE),
                LEVELER_CHUNK,
                ENCODING,
            )
            .unwrap();
            assert!(
                series.has(0),
                "the new mix was measured only after its envelope existed"
            );
            assert_eq!(
                bench.revision(),
                1,
                "all assistant changes form one transaction"
            );
            let hooks = Hooks::default();
            hooks.attach(&bench.parts);
            crate::video_ai::sound::ensure_for_export(
                &hooks,
                &project,
                "t1",
                None,
                Kind::Desktop,
                &Cancel::new(),
            )
            .unwrap();
            let loudness = crate::session::bus_loudness(
                &project,
                0,
                &project.timelines[0].buses[0].id,
                None,
                &hooks,
                &AtomicBool::new(false),
            )
            .unwrap();
            // Guessed until measured: mastering a steady tone should finish within 0.5 LU.
            assert!(
                (loudness + 14.0).abs() < 0.5,
                "{loudness} LUFS, warm={warm}, existing={existing}"
            );
            answers.push(ended["result"]["bus"].clone());
            bench.jobs.stop();
        }
        assert_eq!(
            answers[0], answers[1],
            "cache warmth cannot alter the mastering decision"
        );
    }
}

#[test]
fn an_audio_assistant_request_with_missing_processing_changes_no_project_settings() {
    let Some(bench) = assistant_bench(false, false) else {
        return;
    };
    let before = bench.parts.state.blocking_lock().snapshot();
    bench.ask(json!({"kind": "audio_assistant", "timeline": "t1", "standard": "streaming"}));
    let ended = bench.told.finished(1);
    assert_eq!(ended[0]["outcome"], "failed", "{ended:?}");
    assert_eq!(ended[0]["reason"], "model");
    assert_eq!(bench.revision(), 0);
    assert_eq!(*bench.parts.state.blocking_lock().snapshot(), *before);
    bench.jobs.stop();
}

/// The renaming of track `V1` of the sample project to `name`.
fn renamed(name: &str) -> Value {
    json!({"op": "set_track", "timeline": "t1", "id": "V1", "name": name})
}

/// The job of the scene cuts of `media`.
fn scene(media: &str) -> Value {
    json!({"kind": "scene_cuts", "media": media})
}

/// The job of the depth of the first `last` + 1 frames under node `n1` of clip `c1`'s grade.
fn depth(last: i64) -> Value {
    json!({
        "kind": "depth",
        "target": {"grade": {"level": "clip", "timeline": "t1", "clip": "c1"}, "node": "n1"},
        "frames": [0, last],
    })
}

/// The sample project, its `next_id` set to `number`: what tells one handed to the fill from
/// another.
fn numbered(number: u64) -> Arc<Project> {
    let mut project = Project::sample();
    project.next_id = number;
    Arc::new(project)
}

/// Wait until `done` holds.
fn until(done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "it did not come");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn clients_jobs_run_before_the_engines_own_each_in_the_order_asked() {
    let gate = Arc::new(Gate::default());
    let taken = Arc::new(Mutex::new(Vec::new()));
    let run = runner({
        let (gate, taken) = (Arc::clone(&gate), Arc::clone(&taken));
        move |context: &mut VideoJobContext<'_>, params: &Value| {
            taken.lock().unwrap().push(params["media"].clone());
            if params["media"] == "first" {
                gate.wait(context);
            }
            Ok(nothing())
        }
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    bench.allow();
    bench.ask(scene("first"));
    until(|| taken.lock().unwrap().len() == 1);
    bench.jobs.ask_own(scene("own1"));
    bench.jobs.ask_own(scene("own2"));
    bench.ask(scene("c2"));
    bench.ask(scene("c3"));
    gate.open();
    bench.told.finished(5);
    assert_eq!(
        *taken.lock().unwrap(),
        [
            json!("first"),
            json!("c2"),
            json!("c3"),
            json!("own1"),
            json!("own2")
        ]
    );
}

/// How many jobs of each lane run at once and the most that ever did, and whether each lane
/// saw the other run: the card's first, then the processor's.
#[derive(Default)]
struct Counts {
    now: [AtomicUsize; 2],
    most: [AtomicUsize; 2],
    started: [AtomicBool; 2],
    saw_other: [AtomicBool; 2],
}

#[test]
fn each_lane_runs_one_job_at_a_time_and_the_two_lanes_run_side_by_side() {
    let counts = Arc::new(Counts::default());
    let run = runner({
        let counts = Arc::clone(&counts);
        move |_: &mut VideoJobContext<'_>, params: &Value| {
            let (mine, other) = if params["kind"] == "depth" {
                (0, 1)
            } else {
                (1, 0)
            };
            let now = counts.now[mine].fetch_add(1, Ordering::SeqCst) + 1;
            counts.most[mine].fetch_max(now, Ordering::SeqCst);
            counts.started[mine].store(true, Ordering::SeqCst);
            // Each waits for the other lane to start one: they meet only where both run at once.
            let deadline = Instant::now() + WAIT;
            while !counts.started[other].load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(2));
            }
            if counts.started[other].load(Ordering::SeqCst) {
                counts.saw_other[mine].store(true, Ordering::SeqCst);
            }
            std::thread::sleep(Duration::from_millis(10));
            counts.now[mine].fetch_sub(1, Ordering::SeqCst);
            Ok(nothing())
        }
    });
    let bench = bench(run, by_kind(), no_trim(), no_wants());
    for last in [9, 19] {
        bench.ask(depth(last));
    }
    for media in ["m1", "m2"] {
        bench.ask(scene(media));
    }
    bench.told.finished(4);
    for (lane, (most, saw)) in counts.most.iter().zip(&counts.saw_other).enumerate() {
        assert_eq!(most.load(Ordering::SeqCst), 1, "lane {lane}");
        assert!(saw.load(Ordering::SeqCst), "lane {lane}");
    }
}

#[test]
fn the_same_job_asked_again_while_it_waits_or_runs_is_answered_with_its_id() {
    let gate = Arc::new(Gate::default());
    let started = Arc::new(AtomicUsize::new(0));
    let run = runner({
        let (gate, started) = (Arc::clone(&gate), Arc::clone(&started));
        move |context: &mut VideoJobContext<'_>, _: &Value| {
            started.fetch_add(1, Ordering::SeqCst);
            gate.wait(context);
            Ok(nothing())
        }
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    let first = bench.ask(scene("m1"));
    until(|| started.load(Ordering::SeqCst) == 1);
    assert_eq!(bench.ask(scene("m1")), first);
    let second = bench.ask(scene("m2"));
    assert_ne!(second, first);
    assert_eq!(bench.ask(scene("m2")), second);
    // The engine's own of the same fields is the client's that waits.
    assert_eq!(bench.jobs.ask_own(scene("m2")), second);
    // Fields that differ are another job.
    let third = bench.ask(json!({"kind": "scene_cuts", "media": "m2", "method": "classic"}));
    assert_ne!(third, second);
    gate.open();
    let ended = bench.told.finished(3);
    assert_eq!(ended.len(), 3);
    assert_eq!(started.load(Ordering::SeqCst), 3);
    // Once it has ended, the same fields are a new job.
    assert_ne!(bench.ask(scene("m1")), first);
}

#[test]
fn cancel_ends_a_job_that_waits_at_once_and_sets_the_cancel_that_a_running_job_reads() {
    let started = Arc::new(AtomicBool::new(false));
    let taken = Arc::new(Mutex::new(Vec::new()));
    let run = runner({
        let (started, taken) = (Arc::clone(&started), Arc::clone(&taken));
        move |context: &mut VideoJobContext<'_>, params: &Value| {
            taken.lock().unwrap().push(params["media"].clone());
            started.store(true, Ordering::SeqCst);
            let deadline = Instant::now() + WAIT;
            while !context.cancelled() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(2));
            }
            Ok(JobOutcome {
                changes: vec![renamed("Cancelled")],
                ..nothing()
            })
        }
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    let before = bench.revision();
    let running = bench.ask(scene("m1"));
    until(|| started.load(Ordering::SeqCst));
    let waiting = bench.ask(scene("m2"));
    bench.jobs.cancel(&waiting).unwrap();
    let ended = bench.told.finished(1);
    assert_eq!(ended[0]["job"], json!(waiting));
    assert_eq!(ended[0]["outcome"], "cancelled");
    bench.jobs.cancel(&running).unwrap();
    let ended = bench.told.finished(2);
    assert_eq!(ended[1]["job"], json!(running));
    assert_eq!(ended[1]["outcome"], "cancelled");
    assert_eq!(bench.revision(), before);
    assert_eq!(*taken.lock().unwrap(), [json!("m1")]);
    // Cancelled again once it has ended, it is left as it ended; one never asked is refused.
    assert_eq!(bench.jobs.cancel(&running), Ok(()));
    let refused = bench.jobs.cancel("vj99").unwrap_err();
    assert_eq!(refused.data.unwrap()["reason"], "missing");
}

#[test]
fn an_engines_own_job_gives_way_while_a_monitor_plays_and_goes_back_to_the_end_of_its_lane() {
    let runs = Arc::new(AtomicUsize::new(0));
    let run = runner({
        let runs = Arc::clone(&runs);
        move |context: &mut VideoJobContext<'_>, _: &Value| {
            if runs.fetch_add(1, Ordering::SeqCst) == 0 {
                let deadline = Instant::now() + WAIT;
                while !context.should_yield() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(2));
                }
                return Err(JobFailure::new("yielded", "a monitor plays"));
            }
            Ok(nothing())
        }
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    bench.allow();
    let job = bench.jobs.ask_own(scene("m1"));
    until(|| runs.load(Ordering::SeqCst) == 1);
    bench.playing.store(true, Ordering::SeqCst);
    // Back in its lane, told `queued` again and nothing else, and not started while it plays.
    until(|| bench.told.progress_of(&job).len() == 2);
    std::thread::sleep(PAUSE);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert_eq!(bench.told.of("video.job.finished"), [] as [Value; 0]);
    let queued = bench.told.progress_of(&job);
    assert_eq!(queued[1]["stage"], "queued");
    assert_eq!(queued[1]["own"], true);
    bench.playing.store(false, Ordering::SeqCst);
    let ended = bench.told.finished(1);
    assert_eq!(ended[0]["job"], json!(job));
    assert_eq!(ended[0]["outcome"], "done");
    assert_eq!(ended[0]["own"], true);
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}

#[test]
fn a_clients_job_is_never_asked_to_give_way() {
    let asked = Arc::new(AtomicBool::new(false));
    let run = runner({
        let asked = Arc::clone(&asked);
        move |context: &mut VideoJobContext<'_>, _: &Value| {
            for _ in 0..10 {
                if context.should_yield() {
                    asked.store(true, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Ok(nothing())
        }
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    // A monitor plays and the background work is paused: a client's job starts and goes on.
    bench.playing.store(true, Ordering::SeqCst);
    bench.parts.permit.set_paused(true);
    bench.ask(scene("m1"));
    let ended = bench.told.finished(1);
    assert_eq!(ended[0]["outcome"], "done");
    assert!(!asked.load(Ordering::SeqCst));
}

#[test]
fn a_client_that_asks_an_engines_own_job_that_waits_takes_it_over_at_its_own_priority() {
    let bench = bench(idle(), cpu(), no_trim(), no_wants());
    // The permit allows no work of the engine's own: its jobs wait.
    let own = bench.jobs.ask_own(scene("m1"));
    let other = bench.jobs.ask_own(scene("m2"));
    assert_eq!(bench.ask(scene("m1")), own);
    let ended = bench.told.finished(1);
    assert_eq!(ended[0]["job"], json!(own));
    assert_eq!(ended[0]["outcome"], "done");
    assert_eq!(ended[0].get("own"), None);
    // Told `queued` as the engine's own, then again as the client's.
    let queued = bench.told.progress_of(&own);
    assert_eq!(queued[0]["own"], true);
    assert_eq!(queued[1]["stage"], "queued");
    assert_eq!(queued[1].get("own"), None);
    // The other waits still, as the engine's own.
    let listed = bench.jobs.list();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["job"], json!(other));
    assert_eq!(listed[0]["own"], true);
}

#[test]
fn a_client_that_asks_an_engines_own_job_that_runs_takes_it_over_and_it_never_gives_way() {
    let gate = Arc::new(Gate::default());
    let started = Arc::new(AtomicBool::new(false));
    let asked = Arc::new(AtomicBool::new(false));
    let run = runner({
        let (gate, started, asked) = (Arc::clone(&gate), Arc::clone(&started), Arc::clone(&asked));
        move |context: &mut VideoJobContext<'_>, _: &Value| {
            started.store(true, Ordering::SeqCst);
            let deadline = Instant::now() + WAIT;
            while !gate.0.load(Ordering::SeqCst) && Instant::now() < deadline {
                if context.should_yield() {
                    asked.store(true, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Ok(nothing())
        }
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    bench.allow();
    let own = bench.jobs.ask_own(scene("m1"));
    until(|| started.load(Ordering::SeqCst));
    assert_eq!(bench.ask(scene("m1")), own);
    // Played meanwhile, it is the client's and goes on.
    bench.playing.store(true, Ordering::SeqCst);
    std::thread::sleep(PAUSE);
    gate.open();
    let ended = bench.told.finished(1);
    assert_eq!(ended[0]["job"], json!(own));
    assert_eq!(ended[0]["outcome"], "done");
    assert_eq!(ended[0].get("own"), None);
    assert!(!asked.load(Ordering::SeqCst));
}

#[test]
fn what_a_job_changes_is_committed_as_one_step_of_the_client_that_asked() {
    let run = runner(|_: &mut VideoJobContext<'_>, _: &Value| {
        Ok(JobOutcome {
            changes: vec![renamed("Found")],
            result: json!({"cuts": 3}),
            ..nothing()
        })
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    let before = bench.revision();
    let job = bench.jobs.ask(Kind::Agent, scene("m1")).unwrap();
    let ended = bench.told.finished(1);
    assert_eq!(
        ended[0],
        json!({"job": job, "kind": "scene_cuts", "subject": {"media": "m1"}, "outcome": "done",
            "revision": before + 1, "result": {"cuts": 3}})
    );
    let state = bench.parts.state.blocking_lock();
    assert!(state.history_for_tests().can_undo());
    assert_eq!(state.snapshot().timelines[0].tracks[0].name, "Found");
}

#[test]
fn a_completed_job_preserves_its_fallback_reason_in_the_notification() {
    let run = runner(|_: &mut VideoJobContext<'_>, _: &Value| {
        Ok(JobOutcome {
            result: json!({"reason": "vda_cpu", "done": [[0, 4]]}),
            ..nothing()
        })
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    bench.ask(scene("m1"));
    let ended = bench.told.finished(1);
    assert_eq!(ended[0]["outcome"], "done");
    assert_eq!(ended[0]["reason"], "vda_cpu");
    assert_eq!(
        ended[0]["result"],
        json!({"reason": "vda_cpu", "done": [[0, 4]]})
    );
}

#[test]
fn what_an_engines_own_job_changes_is_committed_as_a_step_of_the_desktop() {
    let run = runner(|_: &mut VideoJobContext<'_>, _: &Value| {
        Ok(JobOutcome {
            changes: vec![renamed("Filled")],
            ..nothing()
        })
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    bench.allow();
    let before = bench.revision();
    let job = bench.jobs.ask_own(scene("m1"));
    let ended = bench.told.finished(1);
    assert_eq!(ended[0]["job"], json!(job));
    assert_eq!(ended[0]["revision"], json!(before + 1));
    assert_eq!(ended[0]["own"], true);
    assert!(bench
        .parts
        .state
        .blocking_lock()
        .history_for_tests()
        .can_undo());
}

#[test]
fn a_job_whose_check_fails_is_told_stale_and_changes_nothing() {
    let run = runner(|_: &mut VideoJobContext<'_>, _: &Value| {
        Ok(JobOutcome {
            changes: vec![renamed("Stale")],
            check: Box::new(|_: &Project| false),
            ..nothing()
        })
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    let before = bench.revision();
    bench.ask(scene("m1"));
    let ended = bench.told.finished(1);
    assert_eq!(ended[0]["outcome"], "failed");
    assert_eq!(ended[0]["reason"], "stale");
    let state = bench.parts.state.blocking_lock();
    assert_eq!(state.revision(), before);
    assert!(!state.history_for_tests().can_undo());
}

#[test]
fn an_unrecorded_outcome_is_the_engines_own_change_and_makes_no_step() {
    let run = runner(|_: &mut VideoJobContext<'_>, _: &Value| {
        Ok(JobOutcome {
            changes: vec![renamed("Scaled")],
            unrecorded: true,
            ..nothing()
        })
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    let before = bench.revision();
    bench.ask(scene("m1"));
    let ended = bench.told.finished(1);
    assert_eq!(ended[0]["outcome"], "done");
    assert_eq!(ended[0]["revision"], json!(before + 1));
    let state = bench.parts.state.blocking_lock();
    assert!(!state.history_for_tests().can_undo());
    assert_eq!(state.snapshot().timelines[0].tracks[0].name, "Scaled");
}

/// What `receiver` is sent, up to and with the first notification `last`.
fn told_on(receiver: &mut crate::queue::Receiver, last: &str) -> Vec<Value> {
    let deadline = Instant::now() + WAIT;
    let mut told = Vec::new();
    loop {
        while let Some(line) = receiver.try_recv() {
            let note: Value = serde_json::from_slice(&line).unwrap();
            let done = note["method"] == last;
            told.push(note);
            if done {
                return told;
            }
        }
        assert!(Instant::now() < deadline, "{last} was not told: {told:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn what_a_job_tells_is_told_to_every_connection_that_said_hello() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let jobs = Arc::new(VideoJobs::with_runner(idle(), cpu(), no_trim()));
    let playing = Arc::new(AtomicBool::new(false));
    let parts = VideoParts::for_tests(dir.path(), Arc::clone(&jobs), &runtime, &playing);
    let mut first = parts.state.blocking_lock().listen_for_tests(1);
    let mut second = parts.state.blocking_lock().listen_for_tests(2);
    VideoJobs::attach(&jobs, &parts);
    let job = jobs.ask(Kind::Agent, scene("m1")).unwrap();
    for receiver in [&mut first, &mut second] {
        let told = told_on(receiver, "video.job.finished");
        let methods: Vec<&Value> = told.iter().map(|note| &note["method"]).collect();
        assert_eq!(
            methods,
            [&json!("video.job.progress"), &json!("video.job.finished")]
        );
        assert_eq!(told[0]["params"]["stage"], "queued");
        assert_eq!(told[1]["params"]["job"], json!(job));
    }
}

#[test]
fn the_fill_asks_each_job_that_the_project_wants_once_and_looks_only_at_the_latest_project() {
    let looked = Arc::new(Mutex::new(Vec::new()));
    let handed = Arc::new(AtomicBool::new(false));
    let wants: fill::Wants = Arc::new({
        let (looked, handed) = (Arc::clone(&looked), Arc::clone(&handed));
        move |project: &Project| {
            looked.lock().unwrap().push(project.next_id);
            until(|| handed.load(Ordering::SeqCst));
            vec![scene("m1"), scene("m2")]
        }
    });
    let bench = bench(idle(), cpu(), no_trim(), wants);
    // Through hooks that are off, nothing reaches the fill.
    fill::after(&Hooks::default(), &numbered(1000));
    let hooks = Hooks::default();
    hooks.attach(&bench.parts);
    let began = Instant::now();
    fill::after(&hooks, &numbered(1001));
    until(|| looked.lock().unwrap().len() == 1);
    // Both handed before the first look ends: only the latest is looked at, after a rest.
    fill::after(&hooks, &numbered(1002));
    fill::after(&hooks, &numbered(1003));
    handed.store(true, Ordering::SeqCst);
    until(|| looked.lock().unwrap().len() == 2);
    assert!(began.elapsed() >= fill::EVERY, "{:?}", began.elapsed());
    // The second look ends at once, and the fill rests: one handed meanwhile does not cut the
    // rest short, and is looked at once it is over.
    std::thread::sleep(fill::EVERY / 5);
    fill::after(&hooks, &numbered(1004));
    until(|| looked.lock().unwrap().len() == 3);
    assert!(began.elapsed() >= fill::EVERY * 2, "{:?}", began.elapsed());
    assert_eq!(*looked.lock().unwrap(), [1001, 1003, 1004]);
    // Wanted by each look, each job waits once, as the engine's own (the permit allows none).
    let listed = bench.jobs.list();
    let media: Vec<&Value> = listed.iter().map(|job| &job["subject"]["media"]).collect();
    assert_eq!(media, [&json!("m1"), &json!("m2")]);
    assert!(listed
        .iter()
        .all(|job| job["own"] == true && job["state"] == "queued"));
}

#[test]
fn a_job_of_a_kind_that_there_is_not_or_of_fields_that_its_kind_does_not_take_is_refused() {
    let bench = bench(idle(), cpu(), no_trim(), no_wants());
    let unknown = bench
        .jobs
        .ask(Kind::Agent, json!({"kind": "paint"}))
        .unwrap_err();
    assert_eq!(unknown.code, crate::rpc::INVALID_PARAMS);
    assert_eq!(unknown.data.unwrap()["reason"], "job_kind");
    let no_object = bench
        .jobs
        .ask(Kind::Agent, json!(["scene_cuts"]))
        .unwrap_err();
    assert_eq!(no_object.data.unwrap()["reason"], "job_kind");
    let fields = bench
        .jobs
        .ask(
            Kind::Agent,
            json!({"kind": "scene_cuts", "media": "m1", "colour": "red"}),
        )
        .unwrap_err();
    assert_eq!(fields.code, crate::rpc::INVALID_PARAMS);
    let data = fields.data.unwrap();
    assert_eq!(data["reason"], "job_fields");
    assert_eq!(data["fields"], json!(["colour"]));
    // Refused alike when it is waited for, and when the engine asks it of itself.
    let waited = bench
        .jobs
        .ask_and_wait(Kind::Desktop, json!({"kind": "paint"}), &Cancel::new())
        .unwrap_err();
    assert_eq!(waited.reason, "job_kind");
    assert_eq!(bench.jobs.ask_own(json!({"kind": "paint"})), "");
    assert_eq!(bench.jobs.list(), [] as [Value; 0]);
}

#[test]
fn every_kind_takes_its_own_fields_and_keeps_its_kind() {
    for kind in KINDS {
        assert!(checked(json!({"kind": kind})).is_ok(), "{kind}");
    }
    let (kind, params) = checked(json!({"kind": "stems", "media": "m1", "process": "voice",
        "rate": 48000, "layout": "stereo"}))
    .map_err(|refusal| refusal.reason())
    .unwrap();
    assert_eq!(kind, "stems");
    assert_eq!(params["kind"], "stems");
    assert_eq!(params["process"], "voice");
}

#[test]
fn what_a_job_is_of_is_told_by_its_media_its_timeline_and_what_of_it_or_its_node() {
    let cases = [
        (
            json!({"kind": "transcribe", "media": "m1", "language": "en"}),
            json!({"media": "m1"}),
        ),
        (
            json!({"kind": "people", "media": ["m1", "m2"]}),
            json!({"media": ["m1", "m2"]}),
        ),
        (
            json!({"kind": "speed_warp", "timeline": "t1", "clip": "c3", "frames": [0, 9]}),
            json!({"timeline": "t1", "clip": "c3"}),
        ),
        (
            json!({"kind": "smooth_cut", "timeline": "t1", "transition": "x2"}),
            json!({"timeline": "t1", "transition": "x2"}),
        ),
        (
            json!({"kind": "magic_mask", "direction": "forward", "frame": 4, "target":
                {"grade": {"level": "clip", "timeline": "t1", "clip": "c3"}, "node": "n2"}}),
            json!({"timeline": "t1", "clip": "c3", "node": "n2"}),
        ),
        (
            json!({"kind": "depth", "target": {"fusion": {"timeline": "t1", "clip": "c3",
                "node": "d1"}}}),
            json!({"timeline": "t1", "clip": "c3", "node": "d1"}),
        ),
        (
            json!({"kind": "audio_assistant", "timeline": "t1", "standard": "ebu_r128"}),
            json!({"timeline": "t1"}),
        ),
    ];
    for (params, subject) in cases {
        assert_eq!(subject_of(&params), subject, "{params}");
    }
}

#[test]
fn a_kind_that_there_is_not_runs_nowhere_and_a_context_tells_whether_to_give_way() {
    let bench = bench(idle(), cpu(), no_trim(), no_wants());
    let unknown = json!({"kind": "paint"});
    assert_eq!(lane_of(&bench.parts, &unknown), Lane::Cpu);
    let refused = series_of_kind(&bench.parts, &Project::sample(), &unknown).unwrap_err();
    assert_eq!(refused.data.unwrap()["reason"], "job_kind");
    let mut stages = Vec::new();
    let mut progress = |progress: Progress| stages.push(progress.stage);
    let yes = || true;
    let mut context = VideoJobContext::for_tests(
        "vj1",
        "paint",
        Arc::clone(&bench.parts),
        &mut progress,
        &yes,
    );
    assert!(context.should_yield());
    assert!(!context.cancelled());
    let Err(failed) = run_kind(&mut context, &unknown) else {
        panic!("a kind that there is not ran");
    };
    assert_eq!(failed.reason, "job_kind");
    (context.progress)(Progress {
        stage: "reading",
        share: 0.0,
        done: None,
        eta: None,
    });
    drop(context);
    assert_eq!(stages, ["reading"]);
}

#[test]
fn progress_is_told_as_each_stage_begins_and_at_most_every_quarter_second_within_one() {
    // How long the hundred calls took.
    let took = Arc::new(Mutex::new(Duration::ZERO));
    let timed = Arc::clone(&took);
    let run = runner(move |context: &mut VideoJobContext<'_>, _: &Value| {
        let began = Instant::now();
        for step in 0..100_u8 {
            (context.progress)(Progress {
                stage: "reading",
                share: f64::from(step) / 100.0,
                done: None,
                eta: None,
            });
        }
        *timed.lock().unwrap() = began.elapsed();
        let mut done = Ranges::default();
        done.add(0, 9);
        (context.progress)(Progress {
            stage: "writing",
            share: 2.0,
            done: Some(done),
            eta: Some(12.0),
        });
        Ok(nothing())
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    let job = bench.ask(scene("m1"));
    bench.told.finished(1);
    let told = bench.told.progress_of(&job);
    let mut stages: Vec<&Value> = told.iter().map(|note| &note["stage"]).collect();
    stages.dedup();
    assert_eq!(
        stages,
        [&json!("queued"), &json!("reading"), &json!("writing")]
    );
    // A stage is told again only once a quarter of a second has gone by: never here, unless the
    // machine holds the hundred calls up that long.
    let again = u32::try_from(told.len() - stages.len()).unwrap();
    let took = *took.lock().unwrap();
    assert!(
        Duration::from_millis(250) * again <= took,
        "told again {again} times in {took:?}"
    );
    assert_eq!(
        told[0],
        json!({"job": job, "kind": "scene_cuts", "subject": {"media": "m1"}, "stage": "queued",
            "share": 0.0})
    );
    // A share is held to 0..1; what is made is told as runs, and the time left as it is.
    let writing = told.last().unwrap();
    assert_eq!(writing["share"], json!(1.0));
    assert_eq!(writing["done"], json!([[0, 9]]));
    assert_eq!(writing["eta"], json!(12.0));
}

#[test]
fn video_jobs_lists_the_jobs_that_run_then_those_that_wait_with_their_lanes_and_owners() {
    let gate = Arc::new(Gate::default());
    let reading = Arc::new(AtomicUsize::new(0));
    let run = runner({
        let (gate, reading) = (Arc::clone(&gate), Arc::clone(&reading));
        move |context: &mut VideoJobContext<'_>, _: &Value| {
            (context.progress)(Progress {
                stage: "reading",
                share: 0.5,
                done: None,
                eta: None,
            });
            reading.fetch_add(1, Ordering::SeqCst);
            gate.wait(context);
            Ok(nothing())
        }
    });
    let bench = bench(run, by_kind(), no_trim(), no_wants());
    let card = bench.ask(depth(9));
    let processor = bench.ask(scene("m1"));
    until(|| reading.load(Ordering::SeqCst) == 2);
    let waiting = bench.ask(scene("m2"));
    let own = bench.jobs.ask_own(scene("m3"));
    assert_eq!(
        bench.jobs.list(),
        [
            json!({"job": card, "kind": "depth", "lane": "gpu", "state": "running",
                "subject": {"timeline": "t1", "clip": "c1", "node": "n1"},
                "stage": "reading", "share": 0.5, "own": false, "asker": "desktop"}),
            json!({"job": processor, "kind": "scene_cuts", "lane": "cpu", "state": "running",
                "subject": {"media": "m1"}, "stage": "reading", "share": 0.5, "own": false,
                "asker": "desktop"}),
            json!({"job": waiting, "kind": "scene_cuts", "lane": "cpu", "state": "queued",
                "subject": {"media": "m2"}, "stage": "queued", "share": 0.0, "own": false,
                "asker": "desktop"}),
            json!({"job": own, "kind": "scene_cuts", "lane": "cpu", "state": "queued",
                "subject": {"media": "m3"}, "stage": "queued", "share": 0.0, "own": true}),
        ]
    );
    gate.open();
    bench.told.finished(3);
}

#[test]
fn a_lane_lets_go_of_idle_sessions_after_each_job() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let run = runner({
        let log = Arc::clone(&log);
        move |_: &mut VideoJobContext<'_>, params: &Value| {
            let media = params["media"].as_str().unwrap_or_default();
            log.lock().unwrap().push(format!("run {media}"));
            Ok(nothing())
        }
    });
    let trim: Trim = Arc::new({
        let log = Arc::clone(&log);
        move |_: &VideoParts| {
            log.lock().unwrap().push("trim".to_owned());
        }
    });
    let bench = bench(run, cpu(), trim, no_wants());
    for media in ["a", "b", "c"] {
        bench.ask(scene(media));
    }
    until(|| log.lock().unwrap().len() == 6);
    assert_eq!(
        *log.lock().unwrap(),
        ["run a", "trim", "run b", "trim", "run c", "trim"]
    );
}

#[test]
fn a_job_waited_for_gives_its_result_or_why_it_failed_and_a_wait_cancelled_cancels_it() {
    let started = Arc::new(AtomicBool::new(false));
    let run = runner({
        let started = Arc::clone(&started);
        move |context: &mut VideoJobContext<'_>, params: &Value| {
            if params["media"] == "bad" {
                return Err(JobFailure::new("model", "the model is not installed"));
            }
            if params["media"] == "slow" {
                started.store(true, Ordering::SeqCst);
                let deadline = Instant::now() + WAIT;
                while !context.cancelled() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            Ok(JobOutcome {
                result: json!({"made": params["media"]}),
                ..nothing()
            })
        }
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    let made = bench
        .jobs
        .ask_and_wait(Kind::Desktop, scene("ok"), &Cancel::new());
    assert_eq!(made, Ok(json!({"made": "ok"})));
    let failed = bench
        .jobs
        .ask_and_wait(Kind::Desktop, scene("bad"), &Cancel::new())
        .unwrap_err();
    assert_eq!(failed.reason, "model");
    let cancel = Cancel::new();
    let canceller = std::thread::spawn({
        let (cancel, started) = (cancel.clone(), Arc::clone(&started));
        move || {
            until(|| started.load(Ordering::SeqCst));
            cancel.cancel();
        }
    });
    let waited = bench
        .jobs
        .ask_and_wait(Kind::Desktop, scene("slow"), &cancel)
        .unwrap_err();
    canceller.join().unwrap();
    assert_eq!(waited.reason, "cancelled");
    let ended = bench.told.finished(3);
    assert_eq!(ended[2]["outcome"], "cancelled");
}

#[test]
fn stop_cancels_the_job_that_runs_lets_go_of_those_that_wait_and_takes_no_more() {
    let started = Arc::new(AtomicBool::new(false));
    let run = runner({
        let started = Arc::clone(&started);
        move |context: &mut VideoJobContext<'_>, _: &Value| {
            started.store(true, Ordering::SeqCst);
            let deadline = Instant::now() + WAIT;
            while !context.cancelled() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(2));
            }
            Ok(nothing())
        }
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    let running = bench.ask(scene("m1"));
    until(|| started.load(Ordering::SeqCst));
    let waiting = bench.ask(scene("m2"));
    let waiter = std::thread::spawn({
        let jobs = Arc::clone(&bench.jobs);
        move || jobs.ask_and_wait(Kind::Desktop, scene("m3"), &Cancel::new())
    });
    until(|| bench.jobs.list().len() == 3);
    bench.jobs.stop();
    let ended = bench.told.finished(1);
    assert_eq!(ended[0]["job"], json!(running));
    assert_eq!(ended[0]["outcome"], "cancelled");
    assert_eq!(waiter.join().unwrap().unwrap_err().reason, "cancelled");
    until(|| bench.jobs.list().is_empty());
    let after = bench.ask_refused(scene("m4"));
    assert_eq!(after.code, crate::rpc::REFUSED);
    assert_eq!(after.data.unwrap()["reason"], "stopping");
    std::thread::sleep(PAUSE);
    let told_of_waiting = bench
        .told
        .of("video.job.finished")
        .into_iter()
        .filter(|ended| ended["job"] == waiting)
        .count();
    assert_eq!(told_of_waiting, 0);
}

#[test]
fn a_job_that_panics_fails_and_its_lane_goes_on() {
    let run = runner(|_: &mut VideoJobContext<'_>, params: &Value| {
        assert_ne!(params["media"], "boom", "a model broke");
        Ok(nothing())
    });
    let bench = bench(run, cpu(), no_trim(), no_wants());
    let boom = bench.ask(scene("boom"));
    let next = bench.ask(scene("m1"));
    let ended = bench.told.finished(2);
    assert_eq!(ended[0]["job"], json!(boom));
    assert_eq!(ended[0]["outcome"], "failed");
    assert_eq!(ended[0]["reason"], "failed");
    let message = ended[0]["message"].as_str().unwrap_or_default();
    assert!(message.contains("a model broke"), "{message}");
    assert_eq!(ended[1]["job"], json!(next));
    assert_eq!(ended[1]["outcome"], "done");
}

#[test]
fn the_hooks_answer_off_until_the_parts_are_attached_and_again_once_they_are_gone() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let playing = Arc::new(AtomicBool::new(false));
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let made =
        |dir: &Path| VideoParts::for_tests(dir, Arc::new(VideoJobs::new()), &runtime, &playing);
    let project_of = |hooks: &Hooks| hooks.parts().map(|parts| parts.project.clone());
    let hooks = Hooks::default();
    let given = hooks.clone();
    assert_eq!(project_of(&hooks), None);
    let parts = made(first.path());
    given.attach(&parts);
    assert_eq!(project_of(&hooks), Some(first.path().to_path_buf()));
    // Attached once: other parts are not taken.
    let other = made(second.path());
    hooks.attach(&other);
    assert_eq!(project_of(&given), Some(first.path().to_path_buf()));
    drop(parts);
    assert_eq!(project_of(&hooks), None);
}

/// Inputs of a transaction, read as `transaction.apply` reads them.
fn inputs(changes: Vec<Value>) -> Vec<crate::names::Input> {
    changes
        .into_iter()
        .map(|change| serde_json::from_value(change).unwrap())
        .collect()
}

/// A file of Super Scale at `path`, as `set_media_ai` and media write it.
fn scaled(path: &Path) -> Value {
    json!({"path": path, "width": 3840, "height": 2160, "codec": "prores",
        "digest_of_source": "0".repeat(64), "settings": "0123456789abcdef0123456789abcdef"})
}

/// What a refusal of a transaction says: its reason, what was out of range, and the index of
/// the operation.
fn refusal(fault: crate::rpc::Fault) -> (Value, Value, Value) {
    let data = fault.data.unwrap_or_default();
    (
        data["reason"].clone(),
        data["what"].clone(),
        data["index"].clone(),
    )
}

#[test]
fn a_file_of_super_scale_is_named_by_its_media_its_factor_and_twelve_hexadecimal_digits() {
    assert!(scaled_name("m1-ss2-0123456789ab.mov", Some("m1")));
    assert!(scaled_name("m12-ss4-abcdefabcdef.mov", None));
    for name in [
        "m1-ss5-0123456789ab.mov",
        "m1-ss2-0123456789AB.mov",
        "m1-ss2-0123456789a.mov",
        "m1-ss2-0123456789ab.mp4",
        "m1-0123456789ab.mov",
    ] {
        assert!(!scaled_name(name, Some("m1")), "{name}");
    }
    assert!(!scaled_name("m1-ss2-0123456789ab.mov", Some("m2")));
    assert!(!scaled_name("-ss2-0123456789ab.mov", None));
    assert!(!scaled_name("m/1-ss2-0123456789ab.mov", None));
}

#[test]
fn a_file_of_super_scale_is_taken_only_from_the_projects_generated_folder() {
    let dir = tempfile::tempdir().unwrap();
    let generated = dir.path().join("generated");
    let other = dir.path().join("other");
    let name = "m1-ss2-0123456789ab.mov";
    for folder in [&generated, &other] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join(name), b"").unwrap();
    }
    std::fs::write(generated.join("m2-ss2-0123456789ab.mov"), b"").unwrap();
    let set = |path: &Path| {
        inputs(vec![
            renamed("A"),
            json!({"op": "set_media_ai", "id": "m1", "scaled": scaled(path)}),
        ])
    };
    assert_eq!(
        check_scaled(&set(&generated.join(name)), dir.path()),
        Ok(())
    );
    let refused: [PathBuf; 6] = [
        other.join(name),
        generated.join("..").join("other").join(name),
        generated.join("m2-ss2-0123456789ab.mov"),
        generated.join("m1-ss2-ffffffffffff.mov"),
        PathBuf::from("generated").join(name),
        // Windows leaves the last dot out, and finds the file by another name than its own.
        generated.join(format!("{name}.")),
    ];
    for path in refused {
        let fault = check_scaled(&set(&path), dir.path()).unwrap_err();
        assert_eq!(
            refusal(fault),
            (json!("out_of_range"), json!("scaled"), json!(1)),
            "{path:?}"
        );
    }
    // Taken away, a file is always taken.
    let away = inputs(vec![
        json!({"op": "set_media_ai", "id": "m1", "scaled": null}),
    ]);
    assert_eq!(check_scaled(&away, dir.path()), Ok(()));
}

#[test]
fn media_added_with_a_file_of_super_scale_is_refused_unless_the_file_is_one_of_generated() {
    let dir = tempfile::tempdir().unwrap();
    let generated = dir.path().join("generated");
    let other = dir.path().join("other");
    for folder in [&generated, &other] {
        std::fs::create_dir_all(folder).unwrap();
        for name in ["m9-ss3-0123456789ab.mov", "m5-ss3-0123456789ab.mov"] {
            std::fs::write(folder.join(name), b"").unwrap();
        }
    }
    let added = |id: &str, path: &Path| {
        let mut media = serde_json::to_value(&*Project::sample().media[0]).unwrap();
        media["id"] = json!(id);
        media["ai"] = json!({"scaled": scaled(path)});
        inputs(vec![json!({"op": "add_media", "media": media})])
    };
    let mine = generated.join("m9-ss3-0123456789ab.mov");
    let another = generated.join("m5-ss3-0123456789ab.mov");
    assert_eq!(check_scaled(&added("m9", &mine), dir.path()), Ok(()));
    // Of media that the engine gives its id, the file of any media of generated/ is taken.
    assert_eq!(check_scaled(&added("", &another), dir.path()), Ok(()));
    for (id, path) in [
        ("m9", other.join("m9-ss3-0123456789ab.mov")),
        ("m9", another),
        ("", other.join("m5-ss3-0123456789ab.mov")),
    ] {
        let fault = check_scaled(&added(id, &path), dir.path()).unwrap_err();
        assert_eq!(
            refusal(fault),
            (json!("out_of_range"), json!("scaled"), json!(0)),
            "{id} {path:?}"
        );
    }
}

/// The file that the jobs of [`scaler`] put in place.
const SCALED: &str = "m1-ss2-0123456789ab.mov";

/// A job `super_scale` that puts [`SCALED`] in place in the `generated/` of its project, whole,
/// and gives its record for the media `media`: what it read is as it was where `fits`, and it is
/// cancelled as it ends where `cancelled`.
fn scaler(media: &'static str, fits: bool, cancelled: bool) -> Runner {
    runner(move |context: &mut VideoJobContext<'_>, _: &Value| {
        let generated = context.parts.project.join("generated");
        let path = generated.join(SCALED);
        std::fs::create_dir_all(&generated).unwrap();
        std::fs::write(&path, b"made").unwrap();
        if cancelled {
            context.cancel.cancel();
        }
        Ok(JobOutcome {
            changes: vec![json!({"op": "set_media_ai", "id": media, "scaled": scaled(&path)})],
            check: Box::new(move |_: &Project| fits),
            result: json!({ "path": path }),
            unrecorded: true,
        })
    })
}

#[test]
fn a_finished_super_scale_file_stays_when_cancelled_stale_refused_or_recorded() {
    for (run, outcome, reason) in [
        // The project changed meanwhile; it has no such media; the job was cancelled once the
        // file was whole; and the record is the project's.
        (scaler("m1", false, false), "failed", json!("stale")),
        (scaler("gone", true, false), "failed", json!("refused")),
        (scaler("m1", true, true), "cancelled", json!("cancelled")),
        (scaler("m1", true, false), "done", Value::Null),
    ] {
        let bench = bench(run, cpu(), no_trim(), no_wants());
        let file = bench.parts.project.join("generated").join(SCALED);
        bench.ask(json!({"kind": "super_scale", "media": "m1"}));
        let ended = bench.told.finished(1);
        assert_eq!(ended[0]["outcome"], outcome);
        assert_eq!(ended[0]["reason"], reason);
        assert!(file.is_file(), "{outcome} {reason}");
    }
}

#[test]
fn a_file_of_super_scale_that_a_record_names_or_an_undo_may_name_stays_though_not_applied() {
    for run in [scaler("m1", false, false), scaler("m1", true, true)] {
        let bench = bench(run, cpu(), no_trim(), no_wants());
        let file = bench.parts.project.join("generated").join(SCALED);
        // Recorded by a step; then no longer, by another, which an undo takes back.
        for (count, record) in [(1, scaled(&file)), (2, Value::Null)] {
            bench
                .parts
                .state
                .blocking_lock()
                .apply_for(
                    Kind::Agent,
                    vec![json!({"op": "set_media_ai", "id": "m1", "scaled": record})],
                )
                .unwrap();
            bench.ask(json!({"kind": "super_scale", "media": "m1"}));
            let ended = bench.told.finished(count);
            assert_ne!(ended[count - 1]["outcome"], "done");
            assert!(file.is_file(), "{count}");
        }
    }
}

/// `written` read as an operation.
fn op(written: &Value) -> Op {
    serde_json::from_value(written.clone()).unwrap()
}

#[test]
fn what_the_ai_features_find_that_nothing_draws_is_unseen_and_super_scale_is_not() {
    let draws_nothing = [
        json!({"op": "set_media_ai", "id": "m1", "transcript": null}),
        json!({"op": "set_media_ai", "id": "m1", "people": [], "sound": null, "beats": null}),
        json!({"op": "set_project_ai", "speakers": [], "voices": null, "people": [],
            "faces": null, "subtitles": {}, "speaker_detection": true,
            "auto_bins": {"people": true}}),
        json!({"op": "set_speaker", "id": "sp-0a1b2c3d", "name": "Ann"}),
        json!({"op": "set_person", "id": "pe-0a1b2c3d", "name": "Ann"}),
        json!({"op": "add_smart_bin", "bin": {"id": "", "name": "Talks",
            "rules": [{"field": "name", "test": "contains", "value": "talk"}]}}),
        json!({"op": "remove_smart_bin", "id": "f1"}),
        json!({"op": "set_smart_bin", "id": "f1", "name": "Interviews"}),
    ];
    for written in &draws_nothing {
        assert!(crate::video_ai::unseen(&op(written)), "{written}");
    }
    let draws = [
        json!({"op": "set_media_ai", "id": "m1", "super_scale": null}),
        json!({"op": "set_media_ai", "id": "m1", "transcript": null, "super_scale": null}),
        json!({"op": "set_media_ai", "id": "m1", "scaled": null}),
        json!({"op": "set_project_ai", "frame_interpolation": {}}),
        json!({"op": "set_project_ai", "speakers": [], "output_super_scale": null}),
        json!({"op": "set_clip_ai", "timeline": "t1", "clip": "c1", "motion": null}),
        json!({"op": "set_track_ai", "timeline": "t1", "track": "V1", "category": null}),
        renamed("A"),
    ];
    for written in &draws {
        assert!(!crate::video_ai::unseen(&op(written)), "{written}");
    }
}
