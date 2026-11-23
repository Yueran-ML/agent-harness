//! Submit one composition at a time, giving a waiting preview the next turn. An export
//! holds its turn through readback, so it cannot fill the GPU queue ahead of playback.

use std::sync::{Condvar, Mutex, PoisonError};

#[derive(Default)]
pub(super) struct Schedule {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    busy: bool,
    previews: usize,
    /// The turns of exports being waited for: work done in the background waits for them.
    exports: usize,
}

pub struct Turn<'a>(&'a Schedule);

impl Schedule {
    pub(super) fn turn(&self, preview: bool) -> Turn<'_> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.previews += usize::from(preview);
        state.exports += usize::from(!preview);
        while state.busy || !preview && state.previews > 0 {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.previews -= usize::from(preview);
        state.exports -= usize::from(!preview);
        state.busy = true;
        Turn(self)
    }

    /// A turn for work done in the background (the render cache): after every preview and
    /// every export that waits for one.
    pub(super) fn behind(&self) -> Turn<'_> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        while state.busy || state.previews > 0 || state.exports > 0 {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.busy = true;
        Turn(self)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .busy = false;
        self.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{mpsc, Arc};
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn a_waiting_preview_runs_before_the_next_export_frame() {
        let schedule = Arc::new(Schedule::default());
        let occupied = schedule.turn(false);
        let (tx, rx) = mpsc::channel();
        let threads: Vec<_> = [false, true]
            .into_iter()
            .map(|preview| {
                let schedule = Arc::clone(&schedule);
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let _turn = schedule.turn(preview);
                    tx.send(preview).unwrap();
                })
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(5);
        while schedule.state.lock().unwrap().previews == 0 {
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
        drop(occupied);
        assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap());
        assert!(!rx.recv_timeout(Duration::from_secs(5)).unwrap());
        for thread in threads {
            thread.join().unwrap();
        }
    }

    #[test]
    fn work_in_the_background_waits_for_a_waiting_preview_and_a_waiting_export() {
        let schedule = Arc::new(Schedule::default());
        let occupied = schedule.turn(false);
        let (tx, rx) = mpsc::channel();
        let behind = {
            let schedule = Arc::clone(&schedule);
            let tx = tx.clone();
            std::thread::spawn(move || {
                let _turn = schedule.behind();
                tx.send("behind").unwrap();
            })
        };
        let others: Vec<_> = [(true, "preview"), (false, "export")]
            .into_iter()
            .map(|(preview, name)| {
                let schedule = Arc::clone(&schedule);
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let _turn = schedule.turn(preview);
                    tx.send(name).unwrap();
                })
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let state = schedule.state.lock().unwrap();
            if state.previews == 1 && state.exports == 1 {
                break;
            }
            drop(state);
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
        drop(occupied);
        let order: Vec<&str> = (0..3)
            .map(|_| rx.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert_eq!(order, ["preview", "export", "behind"]);
        behind.join().unwrap();
        for thread in others {
            thread.join().unwrap();
        }
    }
}
