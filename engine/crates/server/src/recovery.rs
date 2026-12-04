//! Keep startup clients informed while a project and its journal are being read: every five
//! seconds a line on stderr, `{"event":"project_recovery","phase":"reading","progress":N}`,
//! where `N` is how far the reading has come ([`columbina_store::reading_progress`]: bytes read
//! and records done again). A client waits longer only while `N` grows, so that a read that
//! hangs (a share that does not answer) is not waited for without end.
//! Stdout remains the single, unchanged listening line understood by older clients.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// How long opening may take before a whole snapshot is queued once the project is open, so that
/// the next start need not replay the journal again: the budget of an opening (5 s). As the
/// store's measurement of a journal at its limit found it on 2026-12-04, in release, a project of
/// size L opens in 3.7 s from its snapshot and in 16.0 s with the journal, which a bound of 20 s
/// left to be replayed at every start until the project was edited.
pub const SNAPSHOT_AFTER: Duration = Duration::from_secs(5);

/// Whether an opening that took `took` queues a whole snapshot ([`SNAPSHOT_AFTER`]).
#[must_use]
pub fn snapshot_after_opening(took: Duration) -> bool {
    took >= SNAPSHOT_AFTER
}

pub struct Reading {
    stopped: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl Reading {
    pub fn start() -> Self {
        let stopped = Arc::new((Mutex::new(false), Condvar::new()));
        let watch = Arc::clone(&stopped);
        let thread = thread::Builder::new()
            .name("project-recovery".into())
            .spawn(move || {
                let (lock, changed) = &*watch;
                let mut stop = lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                while !*stop {
                    eprintln!("{}", heartbeat(columbina_store::reading_progress()));
                    stop = changed
                        .wait_timeout(stop, Duration::from_secs(5))
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .0;
                }
            })
            .ok();
        Self { stopped, thread }
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        let (lock, changed) = &*self.stopped;
        *lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        changed.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The line that says that the project is being read, and how far that has come.
fn heartbeat(progress: u64) -> String {
    serde_json::json!({"event": "project_recovery", "phase": "reading", "progress": progress})
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::{heartbeat, snapshot_after_opening};
    use std::time::Duration;

    #[test]
    fn an_opening_longer_than_its_budget_queues_a_snapshot_and_one_within_it_does_not() {
        // The crash recovery of size L, as measured (16 030 ms): snapshotted, so that it is not
        // replayed again at the next start.
        assert!(snapshot_after_opening(Duration::from_millis(16_030)));
        assert!(snapshot_after_opening(Duration::from_secs(5)));
        // Its opening from a snapshot (3 694 ms), within the budget of 5 s: nothing more written.
        assert!(!snapshot_after_opening(Duration::from_millis(3_694)));
        assert!(!snapshot_after_opening(Duration::from_millis(4_999)));
    }

    #[test]
    fn the_line_of_reading_says_how_far_the_reading_has_come() {
        let said: serde_json::Value = serde_json::from_str(&heartbeat(1234)).unwrap();
        assert_eq!(
            said,
            serde_json::json!({"event": "project_recovery", "phase": "reading", "progress": 1234})
        );
        assert!(!heartbeat(5).contains('\n'));
    }
}
