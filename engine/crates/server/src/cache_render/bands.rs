//! The indicator of the render cache (plan of phase 6, RC9; `studio6-research-cache` §4.2): the
//! two bands that the desktop draws under the ruler of the timeline, as Resolve does, blue over
//! the frames whose pictures are cached and red over those that the cache wants and lacks; no
//! band over a frame that it does not want.
//!
//! - **Clip** (Resolve's Source and Clip bands): the pictures of the source sides of the clips
//!   that the mode wants cached, as [`gate::presence_of_clip`] finds them. A frame over which
//!   two such clips lie is red where either lacks its picture.
//! - **Span** (Resolve's Sequence band): the pictures after every layer, over the frames of the
//!   clips marked Render Cache Color Output, as [`gate::presence_of_span`] finds them.
//!
//! The bands are made from the key table and the index alone, which are in memory: no file is
//! read, and the engine's lock is not taken. They are told as runs of frames
//! (`cache.changed`), whole, and only when they changed.

use columbina_cache::{gate, Index, Keys, Presence, Reader};
use serde::Serialize;

/// The most frames of a timeline that the bands are made over: past it, no band is drawn.
pub(crate) const MOST_FRAMES: i64 = 1 << 24;

/// Frames of a timeline that follow each other and are all cached, or all lack their pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Band {
    /// The first of them.
    pub(crate) from: i64,
    /// The one after the last.
    pub(crate) to: i64,
    /// Whether each is cached: blue; else red.
    pub(crate) cached: bool,
}

/// The bands of a timeline, as `cache.changed` tells them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Bands {
    /// The timeline, by its id.
    pub(crate) timeline: String,
    /// The pictures of the source sides of its clips.
    pub(crate) clip: Vec<Band>,
    /// The pictures after every layer.
    pub(crate) span: Vec<Band>,
}

/// What is known of a frame: nothing wanted, cached, or wanted and lacking. A frame takes the
/// last of these that any of its pictures is.
const NOTHING: u8 = 0;
const CACHED: u8 = 1;
const LACKING: u8 = 2;

/// `presence`, the runs of some frames, laid on `states`, the frames of the timeline from 0.
fn lay(states: &mut [u8], presence: &Presence) {
    let length = i64::try_from(states.len()).unwrap_or(i64::MAX);
    for run in &presence.runs {
        let state = if run.cached { CACHED } else { LACKING };
        for frame in run.from.max(0)..run.to.min(length) {
            if let Some(at) = usize::try_from(frame)
                .ok()
                .and_then(|at| states.get_mut(at))
            {
                *at = (*at).max(state);
            }
        }
    }
}

/// The runs of `states`, the frames of which something is wanted.
fn runs_of(states: &[u8]) -> Vec<Band> {
    let mut bands: Vec<Band> = Vec::new();
    for (at, state) in states.iter().enumerate() {
        let frame = i64::try_from(at).unwrap_or(i64::MAX);
        if *state == NOTHING {
            continue;
        }
        let cached = *state == CACHED;
        if let Some(last) = bands
            .last_mut()
            .filter(|last| last.to == frame && last.cached == cached)
        {
            last.to = frame + 1;
        } else {
            bands.push(Band {
                from: frame,
                to: frame + 1,
                cached,
            });
        }
    }
    bands
}

/// The frames from 0 to `end`, none of them wanted; none past [`MOST_FRAMES`].
fn frames(end: i64) -> Vec<u8> {
    let end = end.clamp(0, MOST_FRAMES);
    vec![NOTHING; usize::try_from(end).unwrap_or(0)]
}

/// The bands of the timeline `timeline`, whose keys are `keys`, as `index` has its entries: of
/// the clips `wanted`, whose source sides the mode wants cached, and of the frames that the
/// clips `spans` lie over, which are marked to be cached after every layer, and of the runs of
/// frames `slow` (from the first to the one after the last), which Smart caches so, or which jobs
/// asked to cache as spans.
#[must_use]
pub(crate) fn bands(
    timeline: &str,
    keys: &Keys,
    index: &Index,
    wanted: &[&str],
    spans: &[&str],
    slow: &[(i64, i64)],
) -> Bands {
    let end = keys.end();
    let mut clip = frames(end);
    for id in wanted {
        if let Some(presence) = gate::presence_of_clip(keys, index, id, Reader::Player) {
            lay(&mut clip, &presence);
        }
    }
    let mut span = frames(end);
    let marked = spans.iter().filter_map(|id| keys.frames_of_clip(id));
    for (from, to) in marked.chain(slow.iter().copied()) {
        let (from, to) = (from.max(0), to.min(end.min(MOST_FRAMES)));
        let presence = gate::presence_of_span(keys, index, from, to, Reader::Player);
        lay(&mut span, &presence);
    }
    Bands {
        timeline: timeline.to_owned(),
        clip: runs_of(&clip),
        span: runs_of(&span),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use columbina_cache::Run;

    fn presence(runs: &[(i64, i64, bool)]) -> Presence {
        Presence {
            runs: runs
                .iter()
                .map(|&(from, to, cached)| Run { from, to, cached })
                .collect(),
        }
    }

    #[test]
    fn a_frame_two_clips_lie_over_is_red_where_either_lacks_its_picture() {
        let mut states = frames(10);
        lay(&mut states, &presence(&[(0, 6, true)]));
        lay(&mut states, &presence(&[(4, 5, false), (5, 8, true)]));
        assert_eq!(
            runs_of(&states),
            [
                Band {
                    from: 0,
                    to: 4,
                    cached: true,
                },
                Band {
                    from: 4,
                    to: 5,
                    cached: false,
                },
                Band {
                    from: 5,
                    to: 8,
                    cached: true,
                },
            ]
        );
    }

    #[test]
    fn frames_that_nothing_wants_have_no_band_and_runs_beyond_the_timeline_are_cut() {
        let mut states = frames(6);
        lay(&mut states, &presence(&[(-3, 2, false), (4, 20, true)]));
        assert_eq!(
            runs_of(&states),
            [
                Band {
                    from: 0,
                    to: 2,
                    cached: false,
                },
                Band {
                    from: 4,
                    to: 6,
                    cached: true,
                },
            ]
        );
        assert_eq!(runs_of(&frames(0)), [] as [Band; 0]);
    }
}
