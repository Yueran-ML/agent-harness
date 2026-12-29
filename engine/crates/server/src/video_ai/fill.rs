//! The engine's own video jobs (video spec §7.6): what the project asks of models that is not made
//! yet, asked of the video jobs as the engine's own, so that it is made while the user is there and
//! does nothing else (Speed Warp's in-betweens and the Smooth Cut's morphs, `UltraNR`'s denoised
//! pictures, Depth Map and Relight, the scaled files of Super Scale, the stems and the Dialogue
//! Leveler's envelopes).
//!
//! Every revision that is told hands its project to [`after`] (`State::publish`, undo and redo
//! among them, and `State::publish_in_gesture` for the transaction that ends a gesture), which
//! never waits and never takes the state: it hands the snapshot to the thread of the fill
//! (`clavilux-video-fill`, made by `VideoJobs::attach`), which keeps only the latest and looks at
//! one at most every [`EVERY`]. A look asks the `wanted` of each kind that the engine fills of the
//! project, and asks each job that it gives as the engine's own: one of the same fields that waits
//! or runs is not asked again, and one whose series is complete costs one look at what its series
//! holds when it runs. The own jobs wait for the background permit and for the monitors to stop
//! playing (`queue.rs`); the pause of the background work pauses them as it pauses the render
//! cache.

use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use clavilux_model::Project;
use serde_json::Value;

use crate::video_ai::jobs::VideoJobs;
use crate::video_ai::{made, region, sound, Hooks, VideoParts};

/// The least time between two looks of the fill at a project.
pub(crate) const EVERY: Duration = Duration::from_millis(500);

/// How long the thread of the fill waits for a project before it looks again whether the engine
/// is still there.
const IDLE: Duration = Duration::from_millis(500);

/// What a look asks of a project: the fields of the jobs wanted, each with its `kind`
/// ([`wanted_all`]); the tests give their own.
pub(crate) type Wants = Arc<dyn Fn(&Project) -> Vec<Value> + Send + Sync>;

/// Hand `project`, the project as a revision left it, to the fill of the engine's own jobs. It
/// never waits and never takes the state, so it may be called while the state is held; it does
/// nothing while the hooks are off.
pub fn after(hooks: &Hooks, project: &Arc<Project>) {
    if let Some(parts) = hooks.parts() {
        parts.jobs.fill(project);
    }
}

/// The jobs that `project` asks of the kinds that the engine fills (video spec §7.6), each with
/// its `kind`: of each kind's module's `wanted`, in the order of the kinds.
pub(crate) fn wanted_all(project: &Project) -> Vec<Value> {
    let mut wanted = Vec::new();
    of_kind(&mut wanted, "speed_warp", made::speed_warp::wanted(project));
    of_kind(
        &mut wanted,
        "super_scale",
        made::super_scale::wanted(project),
    );
    of_kind(&mut wanted, "ultra_nr", made::ultra_nr::wanted(project));
    of_kind(&mut wanted, "depth", region::depth::wanted(project));
    of_kind(&mut wanted, "stems", sound::stems::wanted(project));
    of_kind(&mut wanted, "leveler", sound::dialogue::wanted(project));
    wanted
}

/// `jobs` put into `into`, each with its `kind`: `kind` where it names none (a module that makes
/// one kind may leave it out). What is no object is no job, and is left out.
fn of_kind(into: &mut Vec<Value>, kind: &str, jobs: Vec<Value>) {
    for job in jobs {
        let Value::Object(mut fields) = job else {
            continue;
        };
        fields
            .entry("kind")
            .or_insert_with(|| Value::String(kind.to_owned()));
        into.push(Value::Object(fields));
    }
}

/// The project that the fill is to look at next, the latest handed; and whether the engine ends.
#[derive(Default)]
pub(crate) struct Slot {
    latest: Mutex<Latest>,
    models_changed: std::sync::atomic::AtomicBool,
    /// Told when a project is handed, and as the engine ends.
    wake: Condvar,
}

#[derive(Default)]
struct Latest {
    project: Option<Arc<Project>>,
    stopped: bool,
}

impl Slot {
    fn lock(&self) -> MutexGuard<'_, Latest> {
        self.latest.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `project` to be looked at next, in place of any handed before that was not looked at yet.
    pub(crate) fn hand(&self, project: &Arc<Project>) {
        self.lock().project = Some(Arc::clone(project));
        self.wake.notify_all();
    }

    pub(crate) fn models_changed(&self, project: &Arc<Project>) {
        self.models_changed
            .store(true, std::sync::atomic::Ordering::Release);
        self.hand(project);
    }

    /// The fill ends: as the engine ends.
    pub(crate) fn stop(&self) {
        self.lock().stopped = true;
        self.wake.notify_all();
    }

    /// The next project to look at, once one is handed; none once the engine ends or is gone.
    fn next(&self, parts: &Weak<VideoParts>) -> Option<Arc<Project>> {
        let mut latest = self.lock();
        loop {
            if latest.stopped || parts.strong_count() == 0 {
                return None;
            }
            if let Some(project) = latest.project.take() {
                return Some(project);
            }
            latest = self
                .wake
                .wait_timeout(latest, IDLE)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Wait `time`, or until the engine ends: what is handed meanwhile waits, the latest kept.
    fn rest(&self, time: Duration) {
        let until = Instant::now() + time;
        let mut latest = self.lock();
        while !latest.stopped {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            latest = self
                .wake
                .wait_timeout(latest, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// A media ID can be relinked and a node can change without a change to
/// its job's fields. Compare the source and effective settings alongside those
/// fields, leaving out unrelated edits and generated proxy records.
fn inputs(project: &Project, fields: &Value) -> String {
    let target = fields.get("target").unwrap_or(fields);
    let target = target
        .get("grade")
        .or_else(|| target.get("fusion"))
        .unwrap_or(target);
    let tl = target["timeline"]
        .as_str()
        .and_then(|id| project.timelines.iter().find(|t| t.id == id));
    let clip = target["clip"].as_str().and_then(|id| {
        tl?.tracks
            .iter()
            .flat_map(|track| &track.clips)
            .find(|c| c.id == id)
    });
    let transition = fields["transition"].as_str().and_then(|id| {
        tl?.tracks
            .iter()
            .find(|t| t.transitions.iter().any(|item| item.id == id))
    });
    let media = fields["media"]
        .as_str()
        .or_else(|| clip?.media().map(String::as_str))
        .and_then(|id| project.media.iter().find(|m| m.id == id));
    let source = media.map(|m| (&m.identity, &m.raw, &m.ai.super_scale));
    let picture = clip.map(|c| {
        (
            &c.source,
            c.length,
            c.speed,
            c.reverse,
            &c.retime,
            &c.retime_process,
            &c.grade,
            &c.fusion,
            &c.raw,
        )
    });
    let output = (fields["kind"] == "super_scale").then_some(&project.ai.output_super_scale);
    serde_json::json!([
        fields,
        source,
        picture,
        transition,
        output,
        tl.map(|t| t.rate)
    ])
    .to_string()
}

/// The thread of the fill: each project handed, the latest, looked at with `wants` and the jobs
/// that it wants asked of `jobs` as the engine's own, at most every [`EVERY`], while the engine is
/// there.
pub(crate) fn serve(jobs: &VideoJobs, parts: &Weak<VideoParts>, wants: &Wants) {
    let slot = jobs.filling();
    let mut previous = BTreeSet::new();
    while let Some(project) = slot.next(parts) {
        let began = Instant::now();
        if slot
            .models_changed
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            previous.clear();
        }
        let mut requested = BTreeSet::new();
        for params in wants(&project) {
            let input = inputs(&project, &params);
            // Removing then re-enabling an effect, a model change or an
            // explicit client request can retry a cancelled or failed job.
            if !previous.contains(&input) && !requested.contains(&input) {
                jobs.changed_inputs(&params);
                jobs.ask_own(params);
            }
            requested.insert(input);
        }
        previous = requested;
        drop(project);
        slot.rest(EVERY.saturating_sub(began.elapsed()));
    }
}
