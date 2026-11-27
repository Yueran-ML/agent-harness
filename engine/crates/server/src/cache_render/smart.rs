//! Smart's rule (plan of phase 6, RC12; `studio6-research-cache` §6.1): which source sides of
//! clips Smart mode keeps.
//!
//! Resolve keeps by a list (some codecs, retimes, Fusion effects); here the list only names the
//! candidates, and what is measured decides:
//!
//! - **Candidates**, read from the model: a clip whose composition draws a picture of its own
//!   (not the one that a clip has at first, its `MediaIn` straight into its `MediaOut`), whose
//!   stabilizer has its analysis, or that is drawn through an intermediate picture of its source
//!   (RC16: Optical Flow and camera raw, `columbina_model::render_cache::held`) ([`candidate`]).
//! - **Measured by the renderer.** Before it stores a frame of a candidate, the renderer times
//!   how long the frame took to make. A frame made in less than [`SLOW_PART`] of the length of a
//!   frame of the timeline is not stored; after [`MEASURED`] frames of a source side, the side
//!   is judged: slow where at least half of them were, else fast, and none of a fast side is
//!   made again ([`Heavy::measured`]).
//! - **Seen by the monitor.** A frame that the monitor drew late while playing has its clips
//!   that the cache can keep judged slow at once ([`Heavy::slow`]).
//!
//! A verdict is of a source side as its digest has it: an edit of what decides its picture asks
//! again. What is found is of this session and this machine, and is never written.

use std::collections::HashMap;
use std::time::Duration;

use columbina_cache::Key;
use columbina_model::fusion::{Composition, Input, Kind};
use columbina_model::project::{Clip, Project};

/// How many frames of a source side are measured before it is judged.
pub(crate) const MEASURED: usize = 3;

/// The part of the length of a frame of the timeline that a frame must take to be made for
/// Smart mode to store it.
pub(crate) const SLOW_PART: f64 = 0.5;

/// The most source sides whose verdicts are kept: past it they are all forgotten, and measured
/// again when they are next met.
const MOST_KEPT: usize = 4096;

/// Whether the composition `composition` shows its source as it is: its `MediaOut` takes its
/// picture straight from a `MediaIn`, or it has no `MediaOut`.
fn passes_through(composition: &Composition) -> bool {
    let Some(out) = composition.media_out() else {
        return true;
    };
    composition
        .link_into(&out.id, Input::Input)
        .and_then(|link| composition.node(&link.from))
        .is_none_or(|from| from.kind.kind() == Kind::MediaIn)
}

/// Whether Smart mode may keep the source side of `clip` of `project`: it has a composition that
/// draws a picture of its own, a stabilizer with its analysis, or it is drawn through an
/// intermediate picture of its source (two pictures moved along their flows, or camera raw
/// developed), which is heavy as such a composition is.
#[must_use]
pub(crate) fn candidate(project: &Project, clip: &Clip) -> bool {
    let composed = clip
        .fusion
        .as_ref()
        .is_some_and(|composition| !passes_through(composition));
    let stabilized = clip
        .stabilize
        .as_ref()
        .is_some_and(|stabilize| stabilize.analysis.is_some());
    composed || stabilized || columbina_model::render_cache::held(project, clip)
}

/// What was found of a source side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Its frames take long to make: they are stored.
    Slow,
    /// They are made quickly: none is stored.
    Fast,
}

/// What Smart mode found of the source sides of clips, by their digests.
#[derive(Debug, Default)]
pub(crate) struct Heavy {
    /// How long each frame measured took, of the sides not judged yet.
    measured: HashMap<Key, Vec<Duration>>,
    /// The sides judged.
    verdicts: HashMap<Key, Verdict>,
    /// Goes up by one at each verdict: the indicator is made again when it moves.
    version: u64,
}

impl Heavy {
    /// Whether Smart mode keeps a source side whose digest is `source`, of a clip that is a
    /// [`candidate`] or not: a candidate that was not judged fast. One not measured yet is kept:
    /// the renderer measures it before it stores it.
    #[must_use]
    pub(crate) fn keeps(&self, candidate: bool, source: Option<Key>) -> bool {
        candidate && source.is_none_or(|source| self.verdict(source) != Some(Verdict::Fast))
    }

    /// What was found of `source`, if it was judged.
    #[must_use]
    pub(crate) fn verdict(&self, source: Key) -> Option<Verdict> {
        self.verdicts.get(&source).copied()
    }

    /// How many verdicts were given.
    #[must_use]
    pub(crate) const fn version(&self) -> u64 {
        self.version
    }

    fn judge(&mut self, source: Key, verdict: Verdict) {
        if self.verdicts.len() >= MOST_KEPT {
            self.verdicts.clear();
        }
        self.measured.remove(&source);
        if self.verdicts.insert(source, verdict) != Some(verdict) {
            self.version += 1;
        }
    }

    /// The monitor drew late, while playing, a frame of the source sides `sources`: each is
    /// slow.
    pub(crate) fn slow(&mut self, sources: &[Key]) {
        for source in sources {
            self.judge(*source, Verdict::Slow);
        }
    }

    /// A frame of the source side `source` took `took` to make, a frame of the timeline lasting
    /// `frame`: whether it is stored. A side judged slow has every frame stored, and one judged
    /// fast none; of one not judged, a frame is stored where it was slow itself, and the side is
    /// judged once [`MEASURED`] of its frames were measured.
    pub(crate) fn measured(&mut self, source: Key, took: Duration, frame: Duration) -> bool {
        if let Some(verdict) = self.verdict(source) {
            return verdict == Verdict::Slow;
        }
        let slow = took.as_secs_f64() >= frame.as_secs_f64() * SLOW_PART;
        if self.measured.len() >= MOST_KEPT {
            self.measured.clear();
        }
        let times = self.measured.entry(source).or_default();
        times.push(took);
        if times.len() >= MEASURED {
            let limit = frame.as_secs_f64() * SLOW_PART;
            let slow_ones = times
                .iter()
                .filter(|time| time.as_secs_f64() >= limit)
                .count();
            let verdict = if slow_ones * 2 >= times.len() {
                Verdict::Slow
            } else {
                Verdict::Fast
            };
            self.judge(source, verdict);
        }
        slow
    }
}
