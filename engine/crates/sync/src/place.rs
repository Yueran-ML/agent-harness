//! Many recordings laid on one timeline, from what was found of pairs of them.
//!
//! Of `n` recordings there are `n · (n − 1) / 2` pairs, and each pair that could be aligned
//! says where one of the two lies against the other. Those say more than is needed, and need
//! not agree: the clips of one camera share no sound with each other, a pair may have been
//! found wrongly, and three lags round a triangle seldom sum to nothing to the sample.
//!
//! So the recordings are joined by a tree: the pairs are taken from the surest down, and a pair
//! joins its two recordings unless they are joined already by surer ones. Each recording then
//! lies where the path of the tree from the first of them puts it, by the surest evidence there
//! is for it. A pair that was left out because its two were joined already is a check: how far
//! its own lag is from where the tree put the two is told as a [`Residual`].
//!
//! The recordings that the tree does not reach from the one that the timeline is built about
//! are not laid: each is listed with why ([`Unplaced`]).

use columbina_model::Time;
use serde::{Deserialize, Serialize};

use crate::align::{Method, Outcome, Reason};
use crate::clock::{flicks_of, FLICKS};
use crate::coarse::ACCEPTED;

/// What came of aligning two of the recordings, named by their places in the list.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pair {
    /// The first of the two.
    pub first: usize,
    /// The second, whose lag is counted from the first.
    pub second: usize,
    /// What came of it.
    pub outcome: Outcome,
}

/// How the recordings are laid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceOptions {
    /// The least confidence of a pair that may join two recordings.
    pub min_confidence: f64,
    /// The recording that the timeline is built about: those joined to it are laid. Where
    /// none is given, the timeline is that of the most recordings that are joined to each
    /// other, the one of the earliest in the list where two are of as many.
    pub about: Option<usize>,
}

impl Default for PlaceOptions {
    fn default() -> Self {
        PlaceOptions {
            min_confidence: ACCEPTED,
            about: None,
        }
    }
}

/// What joined a recording to the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    /// The recording that it was aligned with, which is laid nearer the one that the timeline
    /// is built about.
    pub to: usize,
    /// What the two were aligned by.
    pub method: Method,
    /// How surely.
    pub confidence: f64,
}

/// A recording laid on the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    /// Its place in the list.
    pub index: usize,
    /// Where it starts, in [`FLICKS`], from the start of the earliest of those laid.
    pub at: Time,
    /// What joined it; none of the recording that the timeline is built about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Link>,
}

/// A recording that is not laid, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unplaced {
    /// Its place in the list.
    pub index: usize,
    /// Why: [`Reason::LowConfidence`] where a lag against one of those laid stood out but
    /// was not sure enough to take; [`Reason::Silent`] where every pair of it failed for
    /// silence; else [`Reason::NoOverlap`], nothing of it was found in any of those laid.
    pub reason: Reason,
}

/// A pair that did not join its recordings, since surer ones had: how far its own lag is from
/// where they were laid.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Residual {
    /// The first of the pair.
    pub first: usize,
    /// The second.
    pub second: usize,
    /// How much later the second was laid against the first than the pair itself says, in
    /// [`FLICKS`].
    pub off: Time,
    /// How surely the pair was aligned.
    pub confidence: f64,
}

/// The recordings on one timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    /// The recording that the timeline was built about; none where there are no recordings.
    pub about: Option<usize>,
    /// Those laid, in the order of the list.
    pub placed: Vec<Placed>,
    /// Those not laid, in the order of the list.
    pub unplaced: Vec<Unplaced>,
    /// The checks: the pairs between recordings laid that did not join them, the furthest
    /// off first.
    pub residuals: Vec<Residual>,
}

impl Placement {
    /// The furthest that any check is off, in [`FLICKS`]: nothing where there are none.
    #[must_use]
    pub fn worst(&self) -> Time {
        Time {
            ticks: self
                .residuals
                .iter()
                .map(|residual| residual.off.ticks.saturating_abs())
                .max()
                .unwrap_or(0),
            scale: FLICKS,
        }
    }
}

/// Where a recording is laid, before the earliest of them is known, and what joined it; none
/// of one that is not laid.
type Laid = Option<(i64, Option<Link>)>;

/// A pair that may join two recordings.
#[derive(Clone, Copy)]
struct Edge {
    first: usize,
    second: usize,
    /// Where the second starts after the first, in [`FLICKS`].
    lag: i64,
    method: Method,
    confidence: f64,
}

/// The set that `one` is in, among sets kept as each member's way to the one that names it.
fn named(sets: &mut [usize], one: usize) -> usize {
    let mut name = one;
    while sets[name] != name {
        name = sets[name];
    }
    // The way of each on the path is made short.
    let mut at = one;
    while sets[at] != name {
        at = std::mem::replace(&mut sets[at], name);
    }
    name
}

/// `count` recordings laid on one timeline from what came of aligning `pairs` of them (see the
/// module's doc). A pair that names a recording beyond the list, or one against itself, is
/// passed over.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "the tree is grown, then what is left of the pairs is said, in turn"
)]
pub fn place(count: usize, pairs: &[Pair], options: &PlaceOptions) -> Placement {
    let within =
        |pair: &&Pair| pair.first < count && pair.second < count && pair.first != pair.second;
    let mut edges: Vec<Edge> = pairs
        .iter()
        .filter(within)
        .filter_map(|pair| match pair.outcome {
            Outcome::Aligned(aligned) if aligned.confidence >= options.min_confidence => {
                Some(Edge {
                    first: pair.first,
                    second: pair.second,
                    lag: flicks_of(aligned.lag),
                    method: aligned.method,
                    confidence: aligned.confidence,
                })
            }
            _ => None,
        })
        .collect();
    // The surest first; of two as sure, the earlier in the list of pairs.
    edges.sort_by(|one, other| other.confidence.total_cmp(&one.confidence));
    let mut sets: Vec<usize> = (0..count).collect();
    let mut joins: Vec<Vec<Edge>> = vec![Vec::new(); count];
    let mut checks = Vec::new();
    for edge in edges {
        let (ours, theirs) = (named(&mut sets, edge.first), named(&mut sets, edge.second));
        if ours == theirs {
            checks.push(edge);
        } else {
            sets[theirs] = ours;
            joins[edge.first].push(edge);
            joins[edge.second].push(edge);
        }
    }
    let names: Vec<usize> = (0..count).map(|one| named(&mut sets, one)).collect();
    let about = options
        .about
        .filter(|&about| about < count)
        .or_else(|| largest(&names));
    let Some(about) = about else {
        return Placement {
            about: None,
            placed: Vec::new(),
            unplaced: Vec::new(),
            residuals: Vec::new(),
        };
    };
    // From the one that the timeline is built about, outwards along the tree.
    let mut at: Vec<Laid> = vec![None; count];
    at[about] = Some((0, None));
    let mut reached = vec![about];
    while let Some(one) = reached.pop() {
        let Some((here, _)) = at[one] else { continue };
        for edge in &joins[one] {
            let (other, there) = if edge.first == one {
                (edge.second, here.saturating_add(edge.lag))
            } else {
                (edge.first, here.saturating_sub(edge.lag))
            };
            if at[other].is_none() {
                let by = Link {
                    to: one,
                    method: edge.method,
                    confidence: edge.confidence,
                };
                at[other] = Some((there, Some(by)));
                reached.push(other);
            }
        }
    }
    let earliest = at
        .iter()
        .flatten()
        .map(|&(place, _)| place)
        .min()
        .unwrap_or(0);
    let flicks = |ticks: i64| Time {
        ticks,
        scale: FLICKS,
    };
    let placed: Vec<Placed> = at
        .iter()
        .enumerate()
        .filter_map(|(index, laid)| {
            let (place, by) = (*laid)?;
            Some(Placed {
                index,
                at: flicks(place.saturating_sub(earliest)),
                by,
            })
        })
        .collect();
    let place_of = |one: usize| at[one].map(|(place, _)| place);
    let mut residuals: Vec<Residual> = checks
        .iter()
        .filter_map(|edge| {
            let apart = place_of(edge.second)?.saturating_sub(place_of(edge.first)?);
            Some(Residual {
                first: edge.first,
                second: edge.second,
                off: flicks(apart.saturating_sub(edge.lag)),
                confidence: edge.confidence,
            })
        })
        .collect();
    residuals.sort_by_key(|residual| std::cmp::Reverse(residual.off.ticks.saturating_abs()));
    let unplaced = (0..count)
        .filter(|&one| at[one].is_none())
        .map(|index| Unplaced {
            index,
            reason: reason_of(index, pairs, options.min_confidence, |other| {
                at.get(other).is_some_and(Option::is_some)
            }),
        })
        .collect();
    Placement {
        about: Some(about),
        placed,
        unplaced,
        residuals,
    }
}

/// The earliest member of the largest of the sets that `names` says each recording is in,
/// the set of the earliest recording where two are as large. None of no recordings.
fn largest(names: &[usize]) -> Option<usize> {
    let mut sizes = vec![0_usize; names.len()];
    for &name in names {
        sizes[name] += 1;
    }
    let most = sizes.iter().copied().max()?;
    names.iter().position(|&name| sizes[name] == most)
}

/// Why the recording `one` is not laid, from the pairs that it is in (see [`Unplaced`]).
fn reason_of(
    one: usize,
    pairs: &[Pair],
    min_confidence: f64,
    laid: impl Fn(usize) -> bool,
) -> Reason {
    let mut of_it = pairs
        .iter()
        .filter(|pair| pair.first != pair.second && (pair.first == one || pair.second == one))
        .peekable();
    if of_it.peek().is_none() {
        return Reason::NoOverlap;
    }
    let mut all_silent = true;
    for pair in of_it {
        let other = if pair.first == one {
            pair.second
        } else {
            pair.first
        };
        let stood_out = match pair.outcome {
            Outcome::Aligned(aligned) => aligned.confidence < min_confidence,
            Outcome::Failed(reason) => reason == Reason::LowConfidence,
        };
        if stood_out && laid(other) {
            return Reason::LowConfidence;
        }
        all_silent &= pair.outcome == Outcome::Failed(Reason::Silent);
    }
    if all_silent {
        Reason::Silent
    } else {
        Reason::NoOverlap
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::align::Alignment;

    const SECOND: i64 = 705_600_000;

    /// A pair aligned by sound at 48000 samples a second.
    fn aligned(first: usize, second: usize, samples: i64, confidence: f64) -> Pair {
        Pair {
            first,
            second,
            outcome: Outcome::Aligned(Alignment {
                method: Method::Sound,
                lag: Time {
                    ticks: samples,
                    scale: 48000,
                },
                confidence,
                sound: None,
            }),
        }
    }

    fn failed(first: usize, second: usize, reason: Reason) -> Pair {
        Pair {
            first,
            second,
            outcome: Outcome::Failed(reason),
        }
    }

    fn starts(placement: &Placement) -> Vec<(usize, i64)> {
        placement
            .placed
            .iter()
            .map(|placed| (placed.index, placed.at.ticks))
            .collect()
    }

    #[test]
    fn three_recordings_are_laid_from_the_earliest_by_their_surest_pairs() {
        // 1 starts 2 s after 0, and 2 starts 3 s before 0; the pair of 1 and 2 agrees but
        // for 48 samples, and is the least sure.
        let pairs = [
            aligned(0, 1, 96_000, 0.9),
            aligned(2, 0, 144_000, 0.8),
            aligned(1, 2, -240_048, 0.6),
        ];
        let placement = place(3, &pairs, &PlaceOptions::default());
        assert_eq!(placement.about, Some(0));
        assert_eq!(
            starts(&placement),
            [(0, 3 * SECOND), (1, 5 * SECOND), (2, 0)]
        );
        assert_eq!(placement.unplaced, [] as [Unplaced; 0]);
        assert_eq!(placement.placed[0].by, None);
        assert_eq!(
            placement.placed[2].by,
            Some(Link {
                to: 0,
                method: Method::Sound,
                confidence: 0.8
            })
        );
        // The pair left out is the check: it says 48 samples more than the tree does.
        assert_eq!(placement.residuals.len(), 1);
        let check = placement.residuals[0];
        assert_eq!((check.first, check.second), (1, 2));
        assert_eq!(check.off.ticks, 48 * SECOND / 48000);
        assert_eq!(placement.worst().ticks, 48 * SECOND / 48000);
    }

    #[test]
    fn a_recording_that_no_sure_pair_reaches_is_listed_with_the_reason() {
        // Of four, 3 shares nothing with the others, and 2 only stood out against 1.
        let pairs = [
            aligned(0, 1, 48_000, 0.95),
            failed(0, 2, Reason::NoOverlap),
            aligned(1, 2, 1000, 0.3),
            failed(0, 3, Reason::NoOverlap),
            failed(1, 3, Reason::NoOverlap),
            failed(2, 3, Reason::LowConfidence),
        ];
        let placement = place(4, &pairs, &PlaceOptions::default());
        assert_eq!(starts(&placement), [(0, 0), (1, SECOND)]);
        assert_eq!(
            placement.unplaced,
            [
                Unplaced {
                    index: 2,
                    reason: Reason::LowConfidence
                },
                // What 3 stood out against is not laid itself.
                Unplaced {
                    index: 3,
                    reason: Reason::NoOverlap
                },
            ]
        );
        assert_eq!(placement.residuals, [] as [Residual; 0]);
        assert_eq!(placement.worst().ticks, 0);
    }

    #[test]
    fn a_silent_recording_is_told_as_silent_and_one_never_tried_as_sharing_nothing() {
        let pairs = [
            aligned(0, 1, -480, 0.7),
            failed(0, 2, Reason::Silent),
            failed(1, 2, Reason::Silent),
        ];
        let placement = place(4, &pairs, &PlaceOptions::default());
        assert_eq!(starts(&placement), [(0, SECOND / 100), (1, 0)]);
        assert_eq!(
            placement.unplaced,
            [
                Unplaced {
                    index: 2,
                    reason: Reason::Silent
                },
                Unplaced {
                    index: 3,
                    reason: Reason::NoOverlap
                },
            ]
        );
    }

    #[test]
    fn the_timeline_is_that_of_the_most_recordings_joined_unless_one_is_named() {
        // 0 and 1 are joined, and so are 2, 3 and 4.
        let pairs = [
            aligned(0, 1, 100, 0.9),
            aligned(2, 3, 200, 0.9),
            aligned(4, 3, 300, 0.9),
            failed(0, 2, Reason::NoOverlap),
        ];
        let most = place(5, &pairs, &PlaceOptions::default());
        assert_eq!(most.about, Some(2));
        assert_eq!(
            most.placed
                .iter()
                .map(|placed| placed.index)
                .collect::<Vec<_>>(),
            [2, 3, 4]
        );
        // 4 starts 300 samples before 3, which starts 200 after 2: 100 before 2.
        assert_eq!(
            starts(&most),
            [(2, 100 * SECOND / 48000), (3, 300 * SECOND / 48000), (4, 0)]
        );
        let named = place(
            5,
            &pairs,
            &PlaceOptions {
                about: Some(1),
                ..PlaceOptions::default()
            },
        );
        assert_eq!(named.about, Some(1));
        assert_eq!(starts(&named), [(0, 0), (1, 100 * SECOND / 48000)]);
        assert_eq!(named.unplaced.len(), 3);
        // No recordings, no timeline; and one alone lies at its start.
        assert_eq!(place(0, &[], &PlaceOptions::default()).about, None);
        let alone = place(1, &[], &PlaceOptions::default());
        assert_eq!((alone.about, starts(&alone)), (Some(0), vec![(0, 0)]));
    }

    #[test]
    fn a_pair_of_a_recording_beyond_the_list_or_against_itself_is_passed_over() {
        let pairs = [
            aligned(0, 7, 100, 0.9),
            aligned(1, 1, 100, 0.9),
            aligned(0, 1, 4800, 0.9),
        ];
        let placement = place(2, &pairs, &PlaceOptions::default());
        assert_eq!(starts(&placement), [(0, 0), (1, SECOND / 10)]);
    }

    #[test]
    fn recordings_aligned_by_other_means_and_of_other_rates_share_the_timeline() {
        // A recorder by timecode, in flicks, and a camera by sound, in samples of 44100.
        let by_timecode = Pair {
            first: 0,
            second: 1,
            outcome: Outcome::Aligned(Alignment {
                method: Method::Timecode,
                lag: Time {
                    ticks: SECOND / 2,
                    scale: FLICKS,
                },
                confidence: 1.0,
                sound: None,
            }),
        };
        let by_sound = Pair {
            first: 1,
            second: 2,
            outcome: Outcome::Aligned(Alignment {
                method: Method::Sound,
                lag: Time {
                    ticks: -44_100,
                    scale: 44100,
                },
                confidence: 0.8,
                sound: None,
            }),
        };
        let placement = place(3, &[by_timecode, by_sound], &PlaceOptions::default());
        assert_eq!(starts(&placement), [(0, SECOND / 2), (1, SECOND), (2, 0)]);
        assert_eq!(
            placement.placed[1].by.map(|by| by.method),
            Some(Method::Timecode)
        );
        assert_eq!(placement.placed[2].by.map(|by| by.to), Some(1));
    }
}
