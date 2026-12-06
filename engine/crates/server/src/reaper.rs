//! What ends the processes that the engine started when the engine is killed, on macOS: the
//! `ffmpeg` of a proxy and the processes of plugins ([`crate::proxy::end_with_engine`]). On
//! Windows a job of the system ends them; macOS has no such job, so the engine starts a small
//! process for it, the reaper: the program of the engine again, with [`ARG`] alone.
//!
//! The engine tells the reaper of each process that it starts, as a line `+<pid>` on the stdin of
//! the reaper, which only the engine holds open. The reaper watches each of them with a kqueue
//! until it ends. Once its stdin closes, as it does however the engine ends, it kills with
//! SIGKILL those that are still there, and ends. A process is watched as itself and not by its
//! number, so that a number that the system has given again to another program is never killed.
//!
//! Each of them is started as the first of a process group of its own, whose number is its own
//! (`proxy::prepare_to_end_with_engine`, which the processes of plugins in `columbina-media` are
//! prepared with too), so that what it starts in turn is of that group too unless it leaves it,
//! as the helpers of a plugin: on Windows the job holds those as well. The reaper kills the group
//! with the process as the engine goes, and what is left of the group as the process ends,
//! however it ends, so that nothing that a plugin started and left behind goes on. The system
//! gives the number of a group to no new process while the group is there, and a group is killed
//! only while its first process runs or as its end is told: so it is the group that the process
//! made, or none. Ctrl+C in a terminal, or the desktop killing the group of the engine, reaches
//! them only through the engine, which stops them, or through the reaper.
//!
//! So a process is started in a group of its own only where the reaper runs ([`ready`]). The
//! reaper says that it runs with a line on its stdout ([`READY`]), which the engine waits for as
//! it starts it. Where no reaper can be started (the program of the engine cannot be run again,
//! or what runs is not the reaper, as in a test of the engine), that is logged (`reaper_failed`),
//! once, and none is started again: the processes are then left in the group of the engine, as
//! on Linux, so that Ctrl+C in a terminal, or the desktop killing that group, ends them with the
//! engine.
//!
//! The reaper is in a process group of its own: Ctrl+C in a terminal, or the desktop killing the
//! group of the engine, leaves it to end once the engine has ended, after what it watches.

use std::collections::HashSet;
use std::io::{ErrorKind, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::log::log;

/// What the program of the engine is started with, alone, to be the reaper.
pub const ARG: &str = "--reaper";

/// What the reaper writes on its stdout once it runs, and nothing else: a program that is not the
/// reaper does not write it.
const READY: &[u8] = b"reaping\n";

/// How long a reaper that was started is waited for to say that it runs.
const READY_WITHIN: Duration = Duration::from_secs(5);

/// The reaper of this engine, started with the first process that is to end with the engine.
static REAPER: Mutex<Reapers> = Mutex::new(Reapers {
    running: None,
    failed: false,
});

/// The reaper that runs, and whether one could not be started.
struct Reapers {
    running: Option<Reaper>,
    /// No reaper could be started, or told of a process: none is started again.
    failed: bool,
}

struct Reaper {
    child: Child,
    /// Its stdin: closed as the engine ends.
    told: ChildStdin,
}

fn lock() -> MutexGuard<'static, Reapers> {
    REAPER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the reaper runs, started here where it does not run yet: only then is a process that
/// is to end with the engine started as the first of a process group of its own
/// (`crate::proxy::prepare_to_end_with_engine`), since nothing else kills that group.
pub fn ready() -> bool {
    running(&mut lock())
}

/// Have `child` killed if the engine ends before it does. A reaper that has gone is started
/// again, once; where none runs, or none can be told of the process, the process ends only when
/// it is done, or with the group of the engine where it was left in it ([`ready`]).
pub fn watch(child: &Child) {
    let line = format!("+{}\n", child.id());
    let mut reapers = lock();
    for _ in 0..2 {
        if !running(&mut reapers) {
            return;
        }
        if let Some(started) = reapers.running.as_mut() {
            if started.told.write_all(line.as_bytes()).is_ok() {
                return;
            }
        }
        let_go(&mut reapers);
    }
    reapers.failed = true;
    log(
        "reaper_failed",
        &json!({ "message": "the reaper could not be told of a process" }),
    );
}

/// Whether a reaper runs: the one that was started, while it has not ended, or else one that is
/// started now, unless one could not be before. One that cannot be started is logged
/// (`reaper_failed`).
fn running(reapers: &mut Reapers) -> bool {
    if let Some(started) = reapers.running.as_mut() {
        if matches!(started.child.try_wait(), Ok(None)) {
            return true;
        }
        let_go(reapers);
    }
    if reapers.failed {
        return false;
    }
    match start(READY_WITHIN) {
        Ok(started) => {
            reapers.running = Some(started);
            true
        }
        Err(error) => {
            reapers.failed = true;
            log("reaper_failed", &json!({ "message": error.to_string() }));
            false
        }
    }
}

/// Let go of the reaper that was started, killed where it has not ended.
fn let_go(reapers: &mut Reapers) {
    if let Some(mut gone) = reapers.running.take() {
        let _ = gone.child.kill();
        let _ = gone.child.wait();
    }
}

/// Start the reaper, and wait no longer than `within` for it to say that it runs.
fn start(within: Duration) -> std::io::Result<Reaper> {
    use std::os::unix::process::CommandExt;

    let mut child = Command::new(std::env::current_exe()?)
        .arg(ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    let told = match (child.stdin.take(), child.stdout.take()) {
        (Some(told), Some(said)) => greeted(said, within).map(|()| told),
        _ => Err(std::io::Error::other(
            "the pipes of the reaper could not be made",
        )),
    };
    match told {
        Ok(told) => Ok(Reaper { child, told }),
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(error)
        }
    }
}

/// Wait no longer than `within` for a process to write [`READY`] on its stdout, `said`, as the
/// reaper does once it runs.
fn greeted(mut said: ChildStdout, within: Duration) -> std::io::Result<()> {
    use rustix::event::{poll, PollFd, PollFlags, Timespec};

    let until = Instant::now() + within;
    let mut heard = Vec::new();
    while heard.len() < READY.len() && !heard.contains(&b'\n') {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::Error::new(
                ErrorKind::TimedOut,
                "the reaper did not say that it runs",
            ));
        }
        let timeout = Timespec::try_from(left).map_err(std::io::Error::other)?;
        match poll(&mut [PollFd::new(&said, PollFlags::IN)], Some(&timeout)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => continue,
            Ok(_) => {}
            Err(error) => return Err(error.into()),
        }
        let mut chunk = [0_u8; 64];
        match said.read(&mut chunk) {
            Ok(0) => {
                return Err(std::io::Error::other(
                    "the reaper ended before it said that it runs",
                ))
            }
            Ok(count) => heard.extend_from_slice(&chunk[..count]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    if heard == READY {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "the reaper said {:?}, not that it runs",
            String::from_utf8_lossy(&heard)
        )))
    }
}

/// Be the reaper: watch the processes that stdin tells of until it closes, then kill those that
/// are still there, and end.
pub fn serve() -> ! {
    use std::os::fd::{AsFd, AsRawFd};

    use rustix::event::kqueue::{kevent, kqueue, Event, EventFilter, EventFlags, ProcessEvents};
    use rustix::io::Errno;

    let stdin = std::io::stdin();
    let input = stdin.as_fd();
    let Ok(queue) = kqueue() else {
        std::process::exit(1)
    };
    // It runs: the engine waits for this before it starts a process in a group of its own.
    let mut out = std::io::stdout();
    let _ = out.write_all(READY).and_then(|()| out.flush());
    let mut watched: HashSet<i32> = HashSet::new();
    let mut changes = vec![Event::new(
        EventFilter::Read(input.as_raw_fd()),
        EventFlags::ADD,
        std::ptr::null_mut(),
    )];
    let mut events: Vec<Event> = Vec::new();
    let mut said = Vec::new();
    loop {
        events.clear();
        // Room for an error of each change, as well as for what happened.
        events.reserve(changes.len() + 16);
        // SAFETY: the only descriptor that an event names is stdin, which is open for as long as
        // this process runs; the others name processes.
        #[allow(unsafe_code)]
        let waited = unsafe {
            kevent(
                &queue,
                &changes,
                rustix::buffer::spare_capacity(&mut events),
                None,
            )
        };
        changes.clear();
        match waited {
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            Err(_) => end(&watched),
        }
        for event in &events {
            match event.filter() {
                // A process that has ended, or that was gone already when it was told of (its
                // change failed, with ESRCH): and what is left of its group, but not where its
                // change failed otherwise, and it may run on.
                EventFilter::Proc { pid, .. } => {
                    watched.remove(&pid.as_raw_nonzero().get());
                    let failed = event.flags().contains(EventFlags::ERROR);
                    if !failed || event.data() == i64::from(Errno::SRCH.raw_os_error()) {
                        kill_group(pid);
                    }
                }
                EventFilter::Read(_) => {
                    let mut chunk = [0_u8; 4096];
                    let count = match rustix::io::read(input, &mut chunk) {
                        Ok(0) => end(&watched),
                        Ok(count) => count,
                        Err(Errno::INTR | Errno::AGAIN) => continue,
                        Err(_) => end(&watched),
                    };
                    said.extend_from_slice(&chunk[..count]);
                    while let Some(at) = said.iter().position(|byte| *byte == b'\n') {
                        let line: Vec<u8> = said.drain(..=at).collect();
                        let Some(pid) = told_pid(&line) else {
                            continue;
                        };
                        watched.insert(pid.as_raw_nonzero().get());
                        changes.push(Event::new(
                            EventFilter::Proc {
                                pid,
                                flags: ProcessEvents::EXIT,
                            },
                            EventFlags::ADD | EventFlags::ONESHOT,
                            std::ptr::null_mut(),
                        ));
                    }
                }
                _ => {}
            }
        }
    }
}

/// The process that a line `+<pid>` tells of; none for any other line.
fn told_pid(line: &[u8]) -> Option<rustix::process::Pid> {
    let text = std::str::from_utf8(line).ok()?.trim_end();
    let number: i32 = text.strip_prefix('+')?.parse().ok()?;
    // Never this process nor a group: only a process of a number above 1.
    if number <= 1 {
        return None;
    }
    rustix::process::Pid::from_raw(number)
}

/// Kill what is still watched, each with its group, and end.
fn end(watched: &HashSet<i32>) -> ! {
    for pid in watched {
        if let Some(pid) = rustix::process::Pid::from_raw(*pid) {
            kill_group(pid);
            // And the process itself, where it has left its group.
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
        }
    }
    std::process::exit(0)
}

/// Kill the process group of the number of a process that was watched, which that process made
/// as it was started. Where there is none (it was not started so, or nothing is left of it),
/// nothing is killed.
fn kill_group(pid: rustix::process::Pid) {
    let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The engine waits for the line that says that the reaper runs, and takes no other: a program
    /// that ends without it, as a test of the engine started with `--reaper` does, that says
    /// something else, or that says nothing for the time that it is waited for, is no reaper.
    #[test]
    fn a_reaper_runs_once_it_says_so_and_a_program_that_does_not_is_none() {
        let heard = |program: &str, args: &[&str], within: Duration| {
            let mut child = Command::new(program)
                .args(args)
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let heard = greeted(child.stdout.take().unwrap(), within);
            let _ = child.kill();
            let _ = child.wait();
            heard
        };
        let long = Duration::from_secs(5);
        assert!(heard("/bin/echo", &["reaping"], long).is_ok());
        for (program, args) in [
            ("/usr/bin/true", &[][..]),
            ("/bin/echo", &["reaped"][..]),
            ("/bin/echo", &["reaping and more"][..]),
        ] {
            assert!(heard(program, args, long).is_err(), "{program} {args:?}");
        }
        let waited = Instant::now();
        let silent = heard("/bin/sleep", &["30"], Duration::from_millis(200));
        assert_eq!(silent.unwrap_err().kind(), ErrorKind::TimedOut);
        assert!(waited.elapsed() < long, "{:?}", waited.elapsed());
    }

    #[test]
    fn a_line_tells_of_a_process_by_its_number_after_a_plus() {
        let pid = |line: &str| told_pid(line.as_bytes()).map(|pid| pid.as_raw_nonzero().get());
        assert_eq!(pid("+4242\n"), Some(4242));
        assert_eq!(pid("+4242"), Some(4242));
        for line in [
            "4242\n", "-4242\n", "+\n", "+abc\n", "+1\n", "+0\n", "+-5\n", "+ 7\n",
        ] {
            assert_eq!(pid(line), None, "{line:?}");
        }
    }
}
