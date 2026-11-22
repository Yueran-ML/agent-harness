//! Whether work that nobody asked for may be done now: the proxies that the engine makes of
//! itself, and the frames that the render cache will be filled with.
//!
//! The computer may stand by the bed of its user, and its fans keep them awake: such work is
//! done only while the user is there and has stopped for a moment (plan of phase 6, Q34). The
//! engine cannot see that itself, so the desktop tells it ([`Presence::told`], `app.presence`):
//! whether the window of the studio is in front, and how long it has been since the user last
//! did something in it. The work may be done while all of these hold ([`Presence::allowed`]):
//!
//! - the desktop said so in the last [`STALE`] (an engine with no desktop, headless or with an
//!   agent alone, and one whose desktop is gone, does none);
//! - the window is in front;
//! - the user did something in the last [`AWAY`], and nothing in the last [`QUIET`];
//! - the work is not paused (the switch of the settings, [`Presence::set_paused`]).
//!
//! There is no hour of the night at which nothing is done: the user may be at work then.
//!
//! What is known is a state and a time, and every answer is given for a time that the caller
//! passes, so that the tests step a clock of their own. [`Permit`] is the state shared by the
//! engine's threads.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// How long the user has stopped before work may start.
pub const QUIET: Duration = Duration::from_secs(5);

/// How long the user may have done nothing and still be there.
pub const AWAY: Duration = Duration::from_mins(3);

/// How long what the desktop said holds: after it, the desktop is taken to be gone.
pub const STALE: Duration = Duration::from_mins(1);

/// Why work may not be done now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// No desktop has said anything.
    NotTold,
    /// The desktop said nothing for [`STALE`].
    Stale,
    /// The window of the studio is not in front.
    Behind,
    /// The user has done nothing for more than [`AWAY`].
    Away,
    /// The user did something less than [`QUIET`] ago.
    Busy,
    /// The work is paused.
    Paused,
}

/// Whether work may be done now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Allowed {
    /// It may.
    Yes,
    /// It may not, for this reason.
    No(Why),
}

impl Allowed {
    /// Whether work may be started now.
    #[must_use]
    pub const fn may_start(self) -> bool {
        matches!(self, Self::Yes)
    }

    /// Whether work under way is to be stopped now: for every reason but the user being at
    /// work in front of the window, which only keeps new work from starting.
    #[must_use]
    pub const fn must_stop(self) -> bool {
        !matches!(self, Self::Yes | Self::No(Why::Busy))
    }

    /// Why not, or none where it may.
    #[must_use]
    pub const fn why(self) -> Option<Why> {
        match self {
            Self::Yes => None,
            Self::No(why) => Some(why),
        }
    }
}

/// What the desktop said last.
#[derive(Clone, Copy, Debug)]
struct Told {
    /// When it said it.
    at: Instant,
    /// Whether the window was in front.
    front: bool,
    /// How long the user had done nothing, then.
    idle: Duration,
}

/// What is known of the user and of the switch.
#[derive(Clone, Copy, Debug, Default)]
pub struct Presence {
    told: Option<Told>,
    paused: bool,
}

impl Presence {
    /// The desktop says, at `now`, whether the window is in front and for how long the user has
    /// done nothing.
    pub fn told(&mut self, now: Instant, front: bool, idle: Duration) {
        self.told = Some(Told {
            at: now,
            front,
            idle,
        });
    }

    /// The work paused, or let go on.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Whether work may be done at `now`.
    #[must_use]
    pub fn allowed(&self, now: Instant) -> Allowed {
        if self.paused {
            return Allowed::No(Why::Paused);
        }
        let Some(told) = self.told else {
            return Allowed::No(Why::NotTold);
        };
        let since = now.saturating_duration_since(told.at);
        if since > STALE {
            return Allowed::No(Why::Stale);
        }
        if !told.front {
            return Allowed::No(Why::Behind);
        }
        let idle = told.idle.saturating_add(since);
        if idle > AWAY {
            Allowed::No(Why::Away)
        } else if idle < QUIET {
            Allowed::No(Why::Busy)
        } else {
            Allowed::Yes
        }
    }

    /// What `app.presence`, `background.pause` and `cache.status` answer of it at `now`.
    #[must_use]
    pub fn answer(&self, now: Instant) -> Value {
        let allowed = self.allowed(now);
        json!({
            "allowed": allowed.may_start(),
            "why": allowed.why(),
            "paused": self.paused,
        })
    }
}

/// What is known of the user, shared by the threads of the engine. It is cheap to clone.
#[derive(Clone, Debug, Default)]
pub struct Permit {
    presence: Arc<Mutex<Presence>>,
}

impl Permit {
    /// A permit that allows nothing until the desktop says the user is there.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut Presence) -> T) -> T {
        let mut presence = self.presence.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut *presence)
    }

    /// The desktop says, at `now`, whether the window is in front and for how long the user has
    /// done nothing.
    pub fn told(&self, now: Instant, front: bool, idle: Duration) {
        self.with(|presence| presence.told(now, front, idle));
    }

    /// The work paused, or let go on.
    pub fn set_paused(&self, paused: bool) {
        self.with(|presence| presence.set_paused(paused));
    }

    /// Whether work may be done at `now`.
    #[must_use]
    pub fn allowed(&self, now: Instant) -> Allowed {
        self.with(|presence| presence.allowed(now))
    }

    /// What is answered of it at `now`.
    #[must_use]
    pub fn answer(&self, now: Instant) -> Value {
        self.with(|presence| presence.answer(now))
    }
}

/// The params of `app.presence`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Said {
    /// Whether the window of the studio is in front.
    pub front: bool,
    /// How long, in milliseconds, since the user last did something in it.
    pub idle_ms: u64,
}

/// The params of `background.pause`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pause {
    /// Whether the work is paused.
    pub paused: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clock that the test steps: `at(s)` is `s` seconds after its start.
    fn clock() -> impl Fn(u64) -> Instant {
        let start = Instant::now();
        move |seconds| start + Duration::from_secs(seconds)
    }

    #[test]
    fn nothing_is_allowed_until_the_desktop_says_the_user_is_there() {
        let at = clock();
        let presence = Presence::default();
        assert_eq!(presence.allowed(at(0)), Allowed::No(Why::NotTold));
        assert_eq!(presence.allowed(at(600)), Allowed::No(Why::NotTold));
    }

    #[test]
    fn work_starts_five_seconds_after_the_user_stops_and_not_before() {
        let at = clock();
        let mut presence = Presence::default();
        presence.told(at(100), true, Duration::ZERO);
        assert_eq!(presence.allowed(at(100)), Allowed::No(Why::Busy));
        assert_eq!(presence.allowed(at(104)), Allowed::No(Why::Busy));
        assert_eq!(presence.allowed(at(105)), Allowed::Yes);
        assert_eq!(presence.allowed(at(130)), Allowed::Yes);
        // Told again with the user at work: it waits again.
        presence.told(at(131), true, Duration::from_millis(200));
        assert_eq!(presence.allowed(at(132)), Allowed::No(Why::Busy));
        assert_eq!(presence.allowed(at(137)), Allowed::Yes);
    }

    #[test]
    fn work_stops_when_the_user_is_away_three_minutes() {
        let at = clock();
        let mut presence = Presence::default();
        presence.told(at(0), true, Duration::from_secs(150));
        assert_eq!(presence.allowed(at(0)), Allowed::Yes);
        assert_eq!(presence.allowed(at(30)), Allowed::Yes);
        assert_eq!(presence.allowed(at(31)), Allowed::No(Why::Away));
        // As told so by the desktop, too.
        presence.told(at(40), true, Duration::from_secs(181));
        assert_eq!(presence.allowed(at(40)), Allowed::No(Why::Away));
        // The user comes back: five seconds later the work goes on.
        presence.told(at(50), true, Duration::ZERO);
        assert_eq!(presence.allowed(at(52)), Allowed::No(Why::Busy));
        assert_eq!(presence.allowed(at(55)), Allowed::Yes);
    }

    #[test]
    fn work_stops_when_the_window_leaves_the_front() {
        let at = clock();
        let mut presence = Presence::default();
        presence.told(at(0), true, Duration::from_secs(10));
        assert_eq!(presence.allowed(at(1)), Allowed::Yes);
        presence.told(at(2), false, Duration::from_secs(12));
        assert_eq!(presence.allowed(at(2)), Allowed::No(Why::Behind));
        assert!(presence.allowed(at(2)).must_stop());
    }

    #[test]
    fn what_the_desktop_said_holds_a_minute_and_then_nothing_is_allowed() {
        let at = clock();
        let mut presence = Presence::default();
        presence.told(at(0), true, Duration::from_secs(10));
        assert_eq!(presence.allowed(at(60)), Allowed::Yes);
        assert_eq!(presence.allowed(at(61)), Allowed::No(Why::Stale));
    }

    #[test]
    fn the_pause_switch_allows_nothing_until_it_is_let_go() {
        let at = clock();
        let mut presence = Presence::default();
        presence.told(at(0), true, Duration::from_secs(10));
        presence.set_paused(true);
        assert_eq!(presence.allowed(at(1)), Allowed::No(Why::Paused));
        assert!(presence.allowed(at(1)).must_stop());
        presence.set_paused(false);
        assert_eq!(presence.allowed(at(1)), Allowed::Yes);
    }

    #[test]
    fn a_user_at_work_keeps_new_work_from_starting_and_stops_none_under_way() {
        let busy = Allowed::No(Why::Busy);
        assert!(!busy.may_start());
        assert!(!busy.must_stop());
        assert!(Allowed::Yes.may_start());
        assert!(!Allowed::Yes.must_stop());
        for why in [
            Why::NotTold,
            Why::Stale,
            Why::Behind,
            Why::Away,
            Why::Paused,
        ] {
            assert!(Allowed::No(why).must_stop(), "{why:?}");
            assert!(!Allowed::No(why).may_start(), "{why:?}");
        }
    }

    #[test]
    fn the_answer_names_why_not_in_the_words_of_the_protocol() {
        let at = clock();
        let mut presence = Presence::default();
        assert_eq!(
            presence.answer(at(0)),
            json!({"allowed": false, "why": "not_told", "paused": false})
        );
        presence.told(at(0), true, Duration::from_secs(6));
        assert_eq!(
            presence.answer(at(0)),
            json!({"allowed": true, "why": null, "paused": false})
        );
    }
}
