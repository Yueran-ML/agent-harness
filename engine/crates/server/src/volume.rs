//! How much of a volume is free, as the system says: what the room of the render cache keeps
//! free whatever the room of the project ([`columbina_cache::Volume`]).
//!
//! On Windows the system is asked by `GetDiskFreeSpaceExW`, the one call of this module that
//! the compiler cannot check, and the only reason that it may hold `unsafe`; elsewhere by
//! `statvfs`, through `rustix`. Both count what the user of the engine may write, which a quota
//! of the volume may make less than what is free on it.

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
#[cfg(unix)]
fn free_bytes(dir: &Path) -> io::Result<u64> {
    let stat = rustix::fs::statvfs(dir)?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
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

    #[test]
    fn a_folder_that_is_not_there_is_refused_rather_than_told_of_as_full() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("not-there").join("nor-this");
        assert_ne!(SystemVolume.free_bytes(&gone).map_err(|_| ()), Ok(0));
    }
}
