//! Keep startup clients informed while a project and its journal are being read: every five
//! seconds a line on stderr, `{"event":"project_recovery","phase":"reading","progress":N}`,
//! where `N` is how far the reading has come ([`columbina_store::reading_progress`]: bytes read
//! and records done again). A client waits longer only while `N` grows, so that a read that
//! hangs (a share that does not answer) is not waited for without end.
//! Stdout remains the single, unchanged listening line understood by older clients.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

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
    use super::heartbeat;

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
