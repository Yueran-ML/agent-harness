//! The record of the files of the store that nothing named when the garbage looked at them
//! (`pixels/index/unnamed.json`, photo spec §5.6): when a collection first saw each so, when one
//! last did, and how many collections have seen it so since. The garbage deletes a file only
//! when an earlier collection put it in the record at least [`UNNAMED_FOR`] before, by the
//! clock, it has been unnamed at every collection since, and the one before this one saw it so
//! no more than [`SEEN_WITHIN`] before: a `project.json` that is older for a while (a copy put
//! back, a checkout, a sync that has not brought the newest one yet) names too little, and its
//! files must outlive it. The first collection that sees a file unnamed never deletes it.
//!
//! - Between two collections that are far apart, a file may have been named again and unnamed
//!   once more, with no collection to see it named: such a gap starts its clock again.
//!
//! - A file that is named again leaves the record: the next collection writes the record
//!   without it, and its clock starts again from nothing should it be unnamed later.
//! - A record that is lost, or cannot be read as one, is an empty record: every clock starts
//!   again, and nothing is deleted for 30 days more.
//! - A time in the record that is still to come (a clock that went back, or the clock of another
//!   machine that shares the folder and is ahead) proves nothing: the file is taken as first
//!   seen now.
//! - Two machines that share the folder write the same record, whole, each in turn: what one
//!   names, it takes out of the record, and the other cannot delete it for 30 days after that.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// How long a file must have been unnamed, by the record, before the garbage deletes it.
pub const UNNAMED_FOR: Duration = Duration::from_hours(30 * 24);

/// The longest gap between two collections that see a file unnamed, for the clock of the file
/// to go on: after a longer one, nothing proves that it stayed unnamed between them.
pub const SEEN_WITHIN: Duration = Duration::from_hours(7 * 24);

/// The name of the record in the folder of the index of the store.
pub(crate) const UNNAMED_FILE: &str = "unnamed.json";

/// What the record holds of a file that nothing named.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unnamed {
    /// When a collection first saw it unnamed: seconds since 1970, by the clock of the machine
    /// that saw it.
    pub since: u64,
    /// When a collection last saw it unnamed, by the same clock; 0 in a record written before
    /// this was kept, which starts its clock again.
    #[serde(default)]
    pub last: u64,
    /// How many collections have seen it unnamed since.
    pub seen: u32,
}

/// The record: what it holds of each file, by the kind and the digest of the file
/// (`tile/<hash>`, `set/<hash>`, `analysis/<hash>`).
pub type Record = BTreeMap<String, Unnamed>;

/// What a collection makes of a file that nothing names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// It stays, and the record holds this of it next.
    Wait(Unnamed),
    /// Its time has come: it is deleted.
    Due,
}

/// `time` in seconds since 1970; 0 for a time before.
#[must_use]
pub fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// What a collection at `now` (seconds since 1970) makes of a file that nothing names, of which
/// the record held `was`.
#[must_use]
pub fn judged(was: Option<Unnamed>, now: u64) -> Verdict {
    let first = Unnamed {
        since: now,
        last: now,
        seen: 1,
    };
    match was {
        None => Verdict::Wait(first),
        // Seen at a time still to come: nothing proves that it was unnamed before now. Seen
        // last long ago: it may have been named meanwhile, with no collection to see it.
        Some(was)
            if was.since > now || was.last > now || now - was.last > SEEN_WITHIN.as_secs() =>
        {
            Verdict::Wait(first)
        }
        Some(was) => {
            let seen = was.seen.saturating_add(1);
            if now - was.since >= UNNAMED_FOR.as_secs() && seen >= 2 {
                Verdict::Due
            } else {
                Verdict::Wait(Unnamed {
                    since: was.since,
                    last: now,
                    seen,
                })
            }
        }
    }
}

/// The record that `bytes` hold; none where they are not one.
#[must_use]
pub fn parsed(bytes: &[u8]) -> Option<Record> {
    serde_json::from_slice(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::{judged, parsed, seconds, Unnamed, Verdict, SEEN_WITHIN, UNNAMED_FOR};
    use std::time::{Duration, SystemTime};

    const DAY: u64 = 24 * 60 * 60;

    /// What the record holds of a file after collections at each of `days` after `start`, of
    /// which none deleted it.
    fn seen_on(start: u64, days: &[u64]) -> Unnamed {
        let mut was = None;
        for day in days {
            let Verdict::Wait(next) = judged(was, start + day * DAY) else {
                panic!("not due on day {day}");
            };
            was = Some(next);
        }
        was.unwrap()
    }

    #[test]
    fn a_file_is_due_only_once_an_earlier_collection_saw_it_unnamed_thirty_days_before() {
        let start = 1_000 * DAY;
        let Verdict::Wait(first) = judged(None, start) else {
            panic!("a file seen first is never due");
        };
        assert_eq!(
            first,
            Unnamed {
                since: start,
                last: start,
                seen: 1
            }
        );
        // Seen every five days: on day 29 it waits, and is counted.
        let again = seen_on(start, &[0, 5, 10, 15, 20, 25, 29]);
        assert_eq!(
            again,
            Unnamed {
                since: start,
                last: start + 29 * DAY,
                seen: 7
            }
        );
        // Day 30, seen again: it is due.
        assert_eq!(judged(Some(again), start + 30 * DAY), Verdict::Due);
        assert_eq!(UNNAMED_FOR.as_secs(), 30 * DAY);
        assert_eq!(SEEN_WITHIN.as_secs(), 7 * DAY);
        // The first look never deletes, whatever the clock says.
        assert_ne!(judged(None, u64::MAX), Verdict::Due);
    }

    #[test]
    fn a_file_named_again_between_two_sightings_far_apart_is_never_deleted() {
        // Unnamed on day 0 and on day 31, with no collection between: it may have been named
        // for a month, as a project.json put back and replaced again leaves it. Its clock starts
        // again, and it is not due until thirty days after day 31.
        let start = 1_000 * DAY;
        let first = seen_on(start, &[0]);
        let Verdict::Wait(restarted) = judged(Some(first), start + 31 * DAY) else {
            panic!("a file seen again after a long gap is not due");
        };
        assert_eq!(
            restarted,
            Unnamed {
                since: start + 31 * DAY,
                last: start + 31 * DAY,
                seen: 1
            }
        );
        // Eight days between two sightings is too long too, and seven is not.
        let week = seen_on(start, &[0, 7, 14, 21, 28]);
        assert_eq!(week.since, start);
        let Verdict::Wait(late) = judged(Some(week), start + 36 * DAY) else {
            panic!("eight days after the last sighting");
        };
        assert_eq!(late.since, start + 36 * DAY);
        assert_eq!(judged(Some(week), start + 35 * DAY), Verdict::Due);
        // A record of before `last` was kept says 0 for it: the clock starts again.
        let old = Unnamed {
            since: start,
            last: 0,
            seen: 9,
        };
        assert_eq!(
            judged(Some(old), start + 40 * DAY),
            Verdict::Wait(Unnamed {
                since: start + 40 * DAY,
                last: start + 40 * DAY,
                seen: 1
            })
        );
    }

    #[test]
    fn a_time_in_the_record_that_is_still_to_come_starts_the_clock_again() {
        let start = 1_000 * DAY;
        // A time still to come (a clock that went back, or another machine's that is ahead)
        // starts the clock again from now.
        let ahead = Unnamed {
            since: start + 400 * DAY,
            last: start + 400 * DAY,
            seen: 7,
        };
        let first = Verdict::Wait(Unnamed {
            since: start,
            last: start,
            seen: 1,
        });
        assert_eq!(judged(Some(ahead), start), first);
        let last_ahead = Unnamed {
            since: start - 40 * DAY,
            last: start + DAY,
            seen: 7,
        };
        assert_eq!(judged(Some(last_ahead), start), first);
    }

    #[test]
    fn a_record_that_is_not_one_is_none_and_a_time_before_1970_is_0() {
        assert_eq!(
            parsed(b"{\"tile/x\":{\"since\":1,\"seen\":1,\"more\":1}}"),
            None
        );
        assert_eq!(parsed(b"not json"), None);
        let read = parsed(b"{\"set/ab\":{\"since\":5,\"last\":6,\"seen\":2}}").unwrap();
        assert_eq!(
            read["set/ab"],
            Unnamed {
                since: 5,
                last: 6,
                seen: 2
            }
        );
        // A record written before `last` was kept is read, with 0 for it.
        let older = parsed(b"{\"set/ab\":{\"since\":5,\"seen\":2}}").unwrap();
        assert_eq!(older["set/ab"].last, 0);
        assert_eq!(seconds(SystemTime::UNIX_EPOCH - Duration::from_secs(5)), 0);
        assert_eq!(seconds(SystemTime::UNIX_EPOCH + Duration::from_secs(5)), 5);
    }
}
