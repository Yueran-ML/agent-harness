//! The render cache made now, as the user asks for it (plan of phase 6, RC19; Resolve's Render
//! Cache for selected clips): of the clips chosen, or of the frames between the In and the Out
//! of the timeline, with its progress told and a cancel; or the spans of the frames between the
//! In and the Out, of the whole timeline where neither is set (`crate::cache_render::span::asked`).
//!
//! It is asked for, so it does not wait for the user to stop working (the permit's rule of work
//! done unasked), and it is not paused by the switch of the background work. Like a proxy that
//! is asked for, it goes on while the user works; unlike one, it waits while the window of the
//! studio is not in front ([`goes_on`]), so that nothing runs while the user is elsewhere (the
//! fans, plan Q34). Its entries are the user's ([`clavilux_cache::Kind::User`]), deleted for
//! room last. A clip marked Render Cache Fusion Output Off is never cached, even so.
//!
//! What models make of the pictures of its frames (Speed Warp's in-betweens, the morphs of
//! Smooth Cuts, `UltraNR`, the planes of grades) is made there and then, on the renderer's
//! thread, as an export makes it, and then written ([`WANTED`], video spec §10.6): it never
//! writes a stand-in.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::background::{Allowed, Why};
use crate::video_ai::draw::Wanted;

/// For whom a job asked for draws what models make (video spec §10.6): as an export, for the
/// length of the job; the work done unasked draws for a preview, and leaves its stand-ins
/// unwritten.
pub(crate) const WANTED: Wanted = Wanted::Export;

/// What `cache.render` is asked: the clips, or the frames of the timeline from `from` to the
/// one before `to`, or both (the frames of those clips between them); every clip that the cache
/// can keep where neither is given. With `span`, the spans of the frames from `from` to the one
/// before `to` instead (of every frame of the timeline where neither is given), and no clips.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ask {
    /// The clips, by their ids.
    #[serde(default)]
    pub(crate) clips: Option<Vec<String>>,
    /// The first frame of the timeline.
    #[serde(default)]
    pub(crate) from: Option<i64>,
    /// The frame after the last.
    #[serde(default)]
    pub(crate) to: Option<i64>,
    /// Whether the frames are cached as spans, the picture of the timeline once every layer is
    /// on it, in place of the pictures of clips.
    #[serde(default)]
    pub(crate) span: bool,
}

impl Ask {
    /// Whether the frame `frame` of the timeline, of the clip `clip`, is asked for.
    #[must_use]
    pub(crate) fn covers(&self, clip: &str, frame: i64) -> bool {
        self.clips
            .as_ref()
            .is_none_or(|clips| clips.iter().any(|each| each == clip))
            && self.from.is_none_or(|from| frame >= from)
            && self.to.is_none_or(|to| frame < to)
    }
}

/// Where a job is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    /// Its frames are being made.
    Running,
    /// It waits for the window of the studio to come to the front.
    Paused,
    /// Every frame of it is cached.
    Done,
    /// It was cancelled.
    Cancelled,
    /// It could not go on: the cache is full, or no picture could be drawn.
    Failed,
}

impl State {
    /// Whether it is over.
    #[must_use]
    pub(crate) const fn ended(self) -> bool {
        matches!(self, Self::Done | Self::Cancelled | Self::Failed)
    }
}

/// A job asked for, and how far it is.
#[derive(Clone, Debug)]
pub(crate) struct Job {
    /// What it is known by: `cache-` and a number.
    pub(crate) id: String,
    pub(crate) timeline: Option<String>,
    /// What was asked.
    pub(crate) ask: Ask,
    /// Where it is.
    pub(crate) state: State,
    /// How many of its frames were made, or found cached already.
    pub(crate) done: usize,
    pub(crate) failed: usize,
    /// How many frames it has: known once the keys of the timeline are made.
    pub(crate) total: Option<usize>,
    /// Why it failed.
    pub(crate) message: Option<String>,
}

impl Job {
    /// A job of `ask` known by the number `number`, not started.
    #[must_use]
    pub(crate) fn new(number: u64, ask: Ask) -> Self {
        Self {
            id: format!("cache-{number}"),
            ask,
            timeline: None,
            state: State::Running,
            done: 0,
            failed: 0,
            total: None,
            message: None,
        }
    }

    /// What `cache.progress` tells of it.
    #[must_use]
    pub(crate) fn note(&self) -> Value {
        let mut note = json!({
            "job": self.id,
            "state": self.state,
            "done": self.done,
            "total": self.total,
            "message": self.message,
        });
        if self.failed > 0 {
            note["failed"] = json!(self.failed);
        }
        note
    }
}

/// Whether a job asked for goes on while the permit says `allowed`: unless the window of the
/// studio is not in front.
#[must_use]
pub(crate) const fn goes_on(allowed: Allowed) -> bool {
    !matches!(allowed, Allowed::No(Why::Behind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ask_covers_the_clips_named_between_its_frames_and_everything_where_it_names_nothing() {
        let all = Ask::default();
        assert!(all.covers("c1", -5));
        assert!(all.covers("c9", 1_000_000));
        let some = Ask {
            clips: Some(vec!["c1".into()]),
            from: Some(10),
            to: Some(20),
            span: false,
        };
        assert!(some.covers("c1", 10));
        assert!(some.covers("c1", 19));
        assert!(!some.covers("c1", 20));
        assert!(!some.covers("c1", 9));
        assert!(!some.covers("c2", 15));
    }

    #[test]
    fn a_job_asked_for_makes_what_models_make_as_an_export_does() {
        assert_eq!(WANTED, Wanted::Export);
    }

    #[test]
    fn a_job_asked_for_waits_only_while_the_window_is_not_in_front() {
        assert!(goes_on(Allowed::Yes));
        for why in [Why::NotTold, Why::Stale, Why::Away, Why::Busy, Why::Paused] {
            assert!(goes_on(Allowed::No(why)), "{why:?}");
        }
        assert!(!goes_on(Allowed::No(Why::Behind)));
    }

    #[test]
    fn the_progress_of_a_job_names_it_its_state_and_its_frames() {
        let mut job = Job::new(3, Ask::default());
        assert_eq!(
            job.note(),
            json!({"job": "cache-3", "state": "running", "done": 0, "total": null, "message": null})
        );
        job.total = Some(40);
        job.done = 12;
        job.state = State::Paused;
        assert_eq!(job.note()["state"], "paused");
        assert_eq!(job.note()["done"], 12);
        assert_eq!(job.note()["total"], 40);
        assert!(!job.state.ended());
        assert!(State::Cancelled.ended());
    }
}
