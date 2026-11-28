//! Sets of whole numbers kept as their inclusive runs (§3.12 of the video AI spec): the items
//! that a series of the derived cache holds (§6.2), what a video job has made (§7.1, `done`).
//!
//! The runs are kept sorted, apart and merged: no two overlap or touch (`[0, 3]` and `[4, 9]`
//! are `[0, 9]`), so that two sets of the same numbers are equal. A set is written as JSON as
//! its runs, `[[first, last], …]`; one read from JSON is sorted and merged as it is read, and
//! a run whose first is after its last is left out.

use serde::{Deserialize, Serialize};

/// A set of whole numbers kept as its inclusive runs, `[first, last]`, sorted, apart and merged.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<[i64; 2]>")]
pub struct Ranges(Vec<[i64; 2]>);

impl Ranges {
    /// The empty set.
    #[must_use]
    pub fn new() -> Ranges {
        Ranges(Vec::new())
    }

    /// `first..=last` added (nothing where `first` is after `last`), merged with the runs it
    /// overlaps or touches.
    pub fn add(&mut self, first: i64, last: i64) {
        if first > last {
            return;
        }
        // The runs before `first` that do not touch it, then those that overlap or touch.
        let start = self
            .0
            .partition_point(|run| run[1].saturating_add(1) < first);
        let end = self
            .0
            .partition_point(|run| run[0] <= last.saturating_add(1));
        let mut merged = [first, last];
        if start < end {
            merged[0] = merged[0].min(self.0[start][0]);
            merged[1] = merged[1].max(self.0[end - 1][1]);
        }
        let after = self.0.split_off(end);
        self.0.truncate(start);
        self.0.push(merged);
        self.0.extend(after);
    }

    /// `first..=last` taken away (nothing where `first` is after `last`): runs within it go,
    /// runs across its ends are cut.
    pub fn remove(&mut self, first: i64, last: i64) {
        if first > last {
            return;
        }
        let mut kept = Vec::with_capacity(self.0.len() + 1);
        for &[run_first, run_last] in &self.0 {
            if run_last < first || run_first > last {
                kept.push([run_first, run_last]);
                continue;
            }
            // `first` is above the least i64 here, and `last` below the greatest.
            if run_first < first {
                kept.push([run_first, first - 1]);
            }
            if run_last > last {
                kept.push([last + 1, run_last]);
            }
        }
        self.0 = kept;
    }

    /// Whether `item` is in the set.
    #[must_use]
    pub fn contains(&self, item: i64) -> bool {
        let index = self.0.partition_point(|run| run[1] < item);
        self.0.get(index).is_some_and(|run| run[0] <= item)
    }

    /// The runs of `first..=last` that the set does not hold, in order (none where `first` is
    /// after `last`).
    #[must_use]
    pub fn gaps(&self, first: i64, last: i64) -> Vec<[i64; 2]> {
        let mut gaps = Vec::new();
        if first > last {
            return gaps;
        }
        let mut from = first;
        for &[run_first, run_last] in &self.0 {
            if run_last < from {
                continue;
            }
            if run_first > last {
                break;
            }
            if run_first > from {
                gaps.push([from, run_first - 1]);
            }
            if run_last >= last {
                return gaps;
            }
            from = run_last + 1;
        }
        gaps.push([from, last]);
        gaps
    }

    /// How many numbers the set holds (the greatest i64 where it holds more).
    #[must_use]
    pub fn len(&self) -> i64 {
        self.0.iter().fold(0_i64, |count, run| {
            count.saturating_add(run[1].saturating_sub(run[0]).saturating_add(1))
        })
    }

    /// Whether the set holds no number.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The runs of the set, `[first, last]`, in order.
    #[must_use]
    pub fn runs(&self) -> &[[i64; 2]] {
        &self.0
    }

    /// The set of the numbers that this set or `other` holds, their runs merged where they
    /// overlap or touch.
    #[must_use]
    pub fn merged(&self, other: &Ranges) -> Ranges {
        let mut runs = Vec::with_capacity(self.0.len() + other.0.len());
        runs.extend_from_slice(&self.0);
        runs.extend_from_slice(&other.0);
        Ranges::from(runs)
    }
}

impl From<Vec<[i64; 2]>> for Ranges {
    /// The set of the numbers of `runs`, in any order, overlapping or not; a run whose first is
    /// after its last holds none.
    fn from(runs: Vec<[i64; 2]>) -> Ranges {
        let mut runs: Vec<[i64; 2]> = runs.into_iter().filter(|run| run[0] <= run[1]).collect();
        runs.sort_unstable();
        let mut merged: Vec<[i64; 2]> = Vec::with_capacity(runs.len());
        for run in runs {
            let touches = merged
                .last()
                .is_some_and(|last| run[0] <= last[1].saturating_add(1));
            if touches {
                if let Some(last) = merged.last_mut() {
                    last[1] = last[1].max(run[1]);
                }
            } else {
                merged.push(run);
            }
        }
        Ranges(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The set of `runs`, each added in turn.
    fn of(runs: &[[i64; 2]]) -> Ranges {
        let mut ranges = Ranges::new();
        for &[first, last] in runs {
            ranges.add(first, last);
        }
        ranges
    }

    #[test]
    fn runs_added_are_kept_sorted_and_merged_where_they_overlap_or_touch() {
        let mut ranges = of(&[[5, 9], [0, 2], [3, 3]]);
        assert_eq!(ranges.runs(), [[0, 3], [5, 9]]);
        ranges.add(4, 4);
        assert_eq!(ranges.runs(), [[0, 9]]);
        ranges.add(20, 30);
        ranges.add(25, 40);
        ranges.add(12, 12);
        assert_eq!(ranges.runs(), [[0, 9], [12, 12], [20, 40]]);
        ranges.add(-5, 50);
        assert_eq!(ranges.runs(), [[-5, 50]]);
        ranges.add(7, 3);
        assert_eq!(ranges.runs(), [[-5, 50]]);
        assert_eq!(of(&[[0, 2], [3, 5]]), of(&[[0, 5]]));
    }

    #[test]
    fn runs_taken_away_cut_and_drop_what_they_cover() {
        let mut ranges = of(&[[0, 9], [20, 40]]);
        ranges.remove(3, 5);
        assert_eq!(ranges.runs(), [[0, 2], [6, 9], [20, 40]]);
        ranges.remove(8, 25);
        assert_eq!(ranges.runs(), [[0, 2], [6, 7], [26, 40]]);
        ranges.remove(9, 3);
        assert_eq!(ranges.runs(), [[0, 2], [6, 7], [26, 40]]);
        ranges.remove(-100, 100);
        assert_eq!(ranges.runs(), [] as [[i64; 2]; 0]);
        assert_eq!(ranges, Ranges::new());
    }

    #[test]
    fn a_set_tells_what_it_contains_and_how_many() {
        let ranges = of(&[[0, 2], [6, 9], [20, 40]]);
        for item in [0, 2, 6, 9, 20, 33, 40] {
            assert!(ranges.contains(item), "{item}");
        }
        for item in [-1, 3, 5, 10, 19, 41] {
            assert!(!ranges.contains(item), "{item}");
        }
        assert_eq!(ranges.len(), 3 + 4 + 21);
        assert_eq!((ranges.is_empty(), Ranges::new().is_empty()), (false, true));
        assert_eq!(Ranges::new().len(), 0);
        assert_eq!(of(&[[i64::MIN, i64::MAX]]).len(), i64::MAX);
    }

    #[test]
    fn the_gaps_of_a_span_are_what_the_set_does_not_hold_of_it() {
        let ranges = of(&[[0, 2], [6, 9], [20, 40]]);
        assert_eq!(ranges.gaps(-5, 25), [[-5, -1], [3, 5], [10, 19]]);
        assert_eq!(ranges.gaps(0, 2), [] as [[i64; 2]; 0]);
        assert_eq!(ranges.gaps(3, 5), [[3, 5]]);
        assert_eq!(ranges.gaps(30, 50), [[41, 50]]);
        assert_eq!(ranges.gaps(1, 7), [[3, 5]]);
        assert_eq!(ranges.gaps(5, 4), [] as [[i64; 2]; 0]);
        assert_eq!(Ranges::new().gaps(1, 3), [[1, 3]]);
    }

    #[test]
    fn two_sets_merged_hold_the_numbers_of_either() {
        let a = of(&[[0, 2], [10, 12], [30, 31]]);
        let b = of(&[[3, 5], [8, 9], [20, 20], [29, 40]]);
        assert_eq!(a.merged(&b).runs(), [[0, 5], [8, 12], [20, 20], [29, 40]]);
        assert_eq!(b.merged(&a), a.merged(&b));
        assert_eq!(a.merged(&Ranges::new()), a);
        assert_eq!(Ranges::new().merged(&Ranges::new()), Ranges::new());
        // What is merged is what adding each run of the other gives.
        let mut added = a.clone();
        for &[first, last] in b.runs() {
            added.add(first, last);
        }
        assert_eq!(a.merged(&b), added);
    }

    #[test]
    fn a_set_is_written_as_its_runs_and_read_back_sorted_and_merged() {
        let ranges = of(&[[0, 2], [6, 9], [20, 40]]);
        let json = serde_json::to_string(&ranges).expect("written");
        assert_eq!(json, "[[0,2],[6,9],[20,40]]");
        let read: Ranges = serde_json::from_str(&json).expect("read");
        assert_eq!(read, ranges);
        let untidy: Ranges =
            serde_json::from_str("[[5,9],[0,2],[3,3],[20,10],[8,12]]").expect("read untidy");
        assert_eq!(untidy.runs(), [[0, 3], [5, 12]]);
        assert_eq!(serde_json::to_string(&Ranges::new()).expect("empty"), "[]");
        assert!(serde_json::from_str::<Ranges>("[[1,2,3]]").is_err());
    }
}
