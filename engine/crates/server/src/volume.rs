//! How much of a volume is free, as the system says: what the room of the render cache keeps
//! free whatever the room of the project ([`columbina_cache::Volume`]).
//!
//! On Windows the system is asked by `GetDiskFreeSpaceExW`; elsewhere by `statvfs`, through
//! `rustix`. Both count what the user of the engine may write, which a quota of the volume may
//! make less than what is free on it.
//!
//! On macOS `statvfs` leaves out what APFS purges when a file that the user wants needs the room
//! (caches, local snapshots, the copies of files that iCloud keeps elsewhere), which the Finder
//! counts as available. There Core Foundation is asked too, for the capacity of the volume for
//! important usage (`kCFURLVolumeAvailableCapacityForImportantUsageKey`), and the larger of the
//! two is taken, as the worktrees of the agent (`_room` of `columbina/worktrees.py`) and the
//! downloads of models (`checkRoom` of `desktop/electron/models.cjs`) take it. Asking takes some
//! milliseconds and writers ask before each chunk, so what it says beyond `statvfs` is kept for
//! two seconds for each volume, and added to what `statvfs` says at each call. Where Core
//! Foundation does not say, `statvfs` is all.
//!
//! The calls of the system that the compiler cannot check (`GetDiskFreeSpaceExW`, and those of
//! Core Foundation on macOS) are the only reason that this module may hold `unsafe`.

use std::io;
use std::path::Path;

/// The volumes of this computer, as the system tells of them.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemVolume;

impl columbina_cache::Volume for SystemVolume {
    fn free_bytes(&self, dir: &Path) -> io::Result<u64> {
        free_bytes(dir)
    }
}

/// The bytes that the user of the engine may write on the volume of `dir`, which is there.
#[cfg(windows)]
fn free_bytes(dir: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut available: u64 = 0;
    // SAFETY: the name is a path ended by a zero, which lives until the call returns; the one
    // count asked for is written into a u64 of this frame, and the other two are not asked for.
    #[allow(unsafe_code)]
    let asked =
        unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&raw mut available), None, None) };
    asked.map_err(|error| io::Error::other(error.to_string()))?;
    Ok(available)
}

/// The bytes that the user of the engine may write on the volume of `dir`, which is there.
#[cfg(all(unix, not(target_os = "macos")))]
fn free_bytes(dir: &Path) -> io::Result<u64> {
    let stat = rustix::fs::statvfs(dir)?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// The bytes that the user of the engine may write on the volume of `dir`, which is there: what
/// `statvfs` counts, and what APFS would purge to make room for them besides.
#[cfg(target_os = "macos")]
fn free_bytes(dir: &Path) -> io::Result<u64> {
    let stat = rustix::fs::statvfs(dir)?;
    let free = stat.f_bavail.saturating_mul(stat.f_frsize);
    Ok(important::with_purgeable(dir, stat.f_fsid, free))
}

/// The capacity of a volume of macOS for important usage, as Core Foundation tells it, and what
/// it adds to the free space that `statvfs` counts, kept for each volume a short while.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod important {
    use std::collections::BTreeMap;
    use std::ffi::c_void;
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::Path;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// How long what Core Foundation said of a volume is kept before it is asked again.
    pub(super) const KEPT: Duration = Duration::from_secs(2);

    /// `kCFNumberSInt64Type`: a number read as a signed integer of 64 bits.
    const SINT64: isize = 4;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFURLVolumeAvailableCapacityForImportantUsageKey: *const c_void;
        fn CFURLCreateFromFileSystemRepresentation(
            allocator: *const c_void,
            buffer: *const u8,
            length: isize,
            is_directory: u8,
        ) -> *const c_void;
        fn CFURLCopyResourcePropertyForKey(
            url: *const c_void,
            key: *const c_void,
            value: *mut *const c_void,
            error: *mut *const c_void,
        ) -> u8;
        fn CFGetTypeID(object: *const c_void) -> usize;
        fn CFNumberGetTypeID() -> usize;
        fn CFNumberGetValue(number: *const c_void, kind: isize, value: *mut c_void) -> u8;
        fn CFRelease(object: *const c_void);
    }

    /// An object of Core Foundation that this module made or was given to own, released when
    /// it is dropped.
    struct Owned(*const c_void);

    impl Owned {
        /// The object, where there is one.
        fn of(object: *const c_void) -> Option<Self> {
            (!object.is_null()).then_some(Self(object))
        }
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the object is not null, and this module owns it (it was made by a call
            // named `Create` or `Copy`); it is released once, here.
            unsafe { CFRelease(self.0) };
        }
    }

    /// What was last said beyond `statvfs` of each volume (by its `f_fsid`), and when: none
    /// where Core Foundation did not say.
    static SAID: Mutex<BTreeMap<u64, (Instant, Option<u64>)>> = Mutex::new(BTreeMap::new());

    /// `free`, what `statvfs` counts free on the volume `volume` of `dir`, with what APFS would
    /// purge besides: what Core Foundation last said beyond `statvfs` of the volume, asked again
    /// where that is older than [`KEPT`]. Writes since then are in `free`, and are not counted
    /// twice; what APFS purged since may be, until it is asked again. Where it does not say,
    /// `free` is all.
    pub(super) fn with_purgeable(dir: &Path, volume: u64, free: u64) -> u64 {
        free.saturating_add(beyond(dir, volume, free).unwrap_or(0))
    }

    /// What Core Foundation says of the volume `volume` of `dir` beyond the `free` bytes that
    /// `statvfs` counts on it, kept for [`KEPT`].
    fn beyond(dir: &Path, volume: u64, free: u64) -> Option<u64> {
        let now = Instant::now();
        let kept = SAID.lock().ok().and_then(|said| said.get(&volume).copied());
        if let Some((at, beyond)) = kept {
            if now.duration_since(at) < KEPT {
                return beyond;
            }
        }
        let beyond = capacity(dir).map(|capacity| capacity.saturating_sub(free));
        if let Ok(mut said) = SAID.lock() {
            said.insert(volume, (now, beyond));
        }
        beyond
    }

    /// The bytes that the volume of `dir` has for files that the user wants, as Core Foundation
    /// tells it (`kCFURLVolumeAvailableCapacityForImportantUsageKey`); none where it does not.
    pub(super) fn capacity(dir: &Path) -> Option<u64> {
        let bytes = dir.as_os_str().as_bytes();
        let length = isize::try_from(bytes.len()).ok()?;
        // SAFETY: the buffer is the path's bytes, of `length` bytes, alive for the call; the
        // default allocator is asked for by none. The URL that is made is owned and released.
        let url = Owned::of(unsafe {
            CFURLCreateFromFileSystemRepresentation(std::ptr::null(), bytes.as_ptr(), length, 1)
        })?;
        let mut value: *const c_void = std::ptr::null();
        // SAFETY: the URL is alive; the key is a constant of Core Foundation; the value is
        // written into a pointer of this frame, and no error is asked for. A value that is
        // given is owned (the call is named `Copy`) and released.
        let found = unsafe {
            CFURLCopyResourcePropertyForKey(
                url.0,
                kCFURLVolumeAvailableCapacityForImportantUsageKey,
                &raw mut value,
                std::ptr::null_mut(),
            )
        };
        let value = Owned::of(value);
        if found == 0 {
            return None;
        }
        let value = value?;
        // SAFETY: the value is an object of Core Foundation, alive; its type is asked before
        // it is read as a number, which is written into an i64 of this frame.
        let mut number: i64 = 0;
        let read = unsafe {
            CFGetTypeID(value.0) == CFNumberGetTypeID()
                && CFNumberGetValue(value.0, SINT64, (&raw mut number).cast()) != 0
        };
        read.then(|| u64::try_from(number).ok()).flatten()
    }
}

/// Elsewhere the system is not asked: nothing is written for the cache, as where it does not say.
#[cfg(not(any(windows, unix)))]
fn free_bytes(_dir: &Path) -> io::Result<u64> {
    Err(io::Error::other(
        "the free space of a volume is not known here",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use columbina_cache::Volume as _;

    #[test]
    fn the_volume_of_a_folder_that_is_there_says_how_much_of_it_is_free() {
        let dir = tempfile::tempdir().unwrap();
        let free = SystemVolume.free_bytes(dir.path()).unwrap();
        // The folder of the tests is on a volume that a test may write on.
        assert_ne!(free, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_counts_at_least_what_statvfs_counts_free_and_what_it_would_purge_besides() {
        let dir = tempfile::tempdir().unwrap();
        let stat = rustix::fs::statvfs(dir.path()).unwrap();
        let free = stat.f_bavail.saturating_mul(stat.f_frsize);
        // The capacity for important usage is told of the volume of the tests, whatever it is.
        assert!(important::capacity(dir.path()).is_some_and(|capacity| capacity > 0));
        let counted = important::with_purgeable(dir.path(), stat.f_fsid, free);
        assert!(counted >= free, "{counted} counted, {free} free by statvfs");
        // What the volume says is told beside what statvfs counts after it, less what others
        // may have written in between.
        let told = SystemVolume.free_bytes(dir.path()).unwrap();
        let stat = rustix::fs::statvfs(dir.path()).unwrap();
        let after = stat.f_bavail.saturating_mul(stat.f_frsize);
        assert!(
            told.saturating_add(1 << 30) >= after,
            "{told} told, {after} free by statvfs"
        );
    }

    #[test]
    fn a_folder_that_is_not_there_is_refused_rather_than_told_of_as_full() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("not-there").join("nor-this");
        assert_ne!(SystemVolume.free_bytes(&gone).map_err(|_| ()), Ok(0));
    }
}
