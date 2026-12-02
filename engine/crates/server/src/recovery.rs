//! Keep startup clients informed while a project and its journal are being read.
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
                    eprintln!("{{\"event\":\"project_recovery\",\"phase\":\"reading\"}}");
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
