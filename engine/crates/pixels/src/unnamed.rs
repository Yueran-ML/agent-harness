//! The record of the files of the store that nothing named when the garbage looked at them
//! (`pixels/index/unnamed.json`, photo spec §5.6): when a collection first saw each so, and how
//! many collections have seen it so since. The garbage deletes a file only when an earlier
//! collection put it in the record at least [`UNNAMED_FOR`] before, by the clock, and it has
//! been unnamed at every collection since: a `project.json` that is older for a while (a copy put
//! back, a checkout, a sync that has not brought the newest one yet) names too little, and its
//! files must outlive it. The first collection that sees a file unnamed never deletes it.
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

/// The name of the record in the folder of the index of the store.
pub(crate) const UNNAMED_FILE: &str = "unnamed.json";

/// What the record holds of a file that nothing named.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unnamed {
    /// When a collection first saw it unnamed: seconds since 1970, by the clock of the machine
    /// that saw it.
    pub since: u64,
    /// How many collections have seen it unnamed since (for the log; it decides nothing).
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
        seen: 1,
    };
    match was {
        None => Verdict::Wait(first),
        // Seen first at a time still to come: nothing proves that it was unnamed before now.
        Some(was) if was.since > now => Verdict::Wait(first),
        Some(was) => {
            let seen = was.seen.saturating_add(1);
            if now - was.since >= UNNAMED_FOR.as_secs() {
                Verdict::Due
            } else {
                Verdict::Wait(Unnamed {
                    since: was.since,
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
    use super::{judged, parsed, seconds, Unnamed, Verdict, UNNAMED_FOR};
    use std::time::{Duration, SystemTime};

    const DAY: u64 = 24 * 60 * 60;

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
                seen: 1
            }
        );
        // Day 29: it waits, and is counted.
        let Verdict::Wait(again) = judged(Some(first), start + 29 * DAY) else {
            panic!("a file unnamed for 29 days is not due");
        };
        assert_eq!(
            again,
            Unnamed {
                since: start,
                seen: 2
            }
        );
        // Day 30, seen again: it is due.
        assert_eq!(judged(Some(again), start + 30 * DAY), Verdict::Due);
        assert_eq!(UNNAMED_FOR.as_secs(), 30 * DAY);
        // The first look never deletes, whatever the clock says.
        assert_ne!(judged(None, u64::MAX), Verdict::Due);
    }

    #[test]
    fn a_time_in_the_record_that_is_still_to_come_starts_the_clock_again() {
        let start = 1_000 * DAY;
        // A time still to come (a clock that went back, or another machine's that is ahead)
        // starts the clock again from now.
        let ahead = Unnamed {
            since: start + 400 * DAY,
            seen: 7,
        };
        assert_eq!(
            judged(Some(ahead), start),
            Verdict::Wait(Unnamed {
                since: start,
                seen: 1
            })
        );
    }

    #[test]
    fn a_record_that_is_not_one_is_none_and_a_time_before_1970_is_0() {
        assert_eq!(
            parsed(b"{\"tile/x\":{\"since\":1,\"seen\":1,\"more\":1}}"),
            None
        );
        assert_eq!(parsed(b"not json"), None);
        let read = parsed(b"{\"set/ab\":{\"since\":5,\"seen\":2}}").unwrap();
        assert_eq!(read["set/ab"], Unnamed { since: 5, seen: 2 });
        assert_eq!(seconds(SystemTime::UNIX_EPOCH - Duration::from_secs(5)), 0);
        assert_eq!(seconds(SystemTime::UNIX_EPOCH + Duration::from_secs(5)), 5);
    }
}
