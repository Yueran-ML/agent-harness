//! A file written beside its place, put there unless another file is there.

use std::fs;
use std::io;
use std::path::Path;

use tempfile::{PathPersistError, TempPath};

/// The numbers of `ENOTSUP` and `EOPNOTSUPP` here, which the library of Rust counts with no kind
/// of its own (`Uncategorized`) on macOS.
#[cfg(target_os = "macos")]
const NOT_SUPPORTED: [i32; 2] = [45, 102];
#[cfg(all(unix, not(target_os = "macos")))]
const NOT_SUPPORTED: [i32; 2] = [95, 95];
#[cfg(not(unix))]
const NOT_SUPPORTED: [i32; 0] = [];

/// Whether the disk does not do what was asked of it, as an exFAT disk of macOS answers to
/// `renameatx_np` with `RENAME_EXCL` and to `link`.
fn unsupported(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::Unsupported
        || error
            .raw_os_error()
            .is_some_and(|code| NOT_SUPPORTED.contains(&code))
}

/// `temp` put at `target` unless a file is there, as [`TempPath::persist_noclobber`] puts it.
/// That takes `renameatx_np` with `RENAME_EXCL` on macOS, or `link` where that is refused, and an
/// exFAT disk on macOS refuses both (`ENOTSUP`), where Windows moves a file onto the same disk
/// without either. Then the name is first taken by a file that must be new (`O_EXCL`, which such
/// a disk keeps), and `temp` replaces that file: it is never put over a file of another.
///
/// # Errors
/// A file is at `target` (`AlreadyExists`), or `temp` cannot be put there; `temp` is given back
/// with the error, still where it was.
pub fn persist_new(temp: TempPath, target: &Path) -> Result<(), PathPersistError> {
    match temp.persist_noclobber(target) {
        Err(refused) if unsupported(&refused.error) => {
            let temp = refused.path;
            if let Err(error) = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(target)
            {
                return Err(PathPersistError { error, path: temp });
            }
            temp.persist(target).inspect_err(|_| {
                // The file that took the name is this one's own, and empty.
                let _ = fs::remove_file(target);
            })
        }
        put => put,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn written(folder: &Path, text: &str) -> TempPath {
        let mut file = tempfile::Builder::new()
            .prefix(".columbina-")
            .suffix(".part")
            .tempfile_in(folder)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
        file.into_temp_path()
    }

    fn put_new_and_keep_the_old(folder: &Path) {
        let target = folder.join("film.mov");
        persist_new(written(folder, "first"), &target).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "first");
        let refused = persist_new(written(folder, "second"), &target).unwrap_err();
        assert_eq!(refused.error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&target).unwrap(), "first");
        // The file that was refused is given back, still there, and goes when it is dropped.
        let kept = refused.path.to_path_buf();
        assert_eq!(fs::read_to_string(&kept).unwrap(), "second");
        drop(refused);
        assert!(!kept.exists());
        // Nothing else is left beside it, but what macOS writes itself on a disk that keeps no
        // extended attributes: their AppleDouble file, `._film.mov`.
        let names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| !name.starts_with("._"))
            .collect();
        assert_eq!(names, ["film.mov"]);
    }

    #[test]
    fn puts_a_file_where_none_is_and_never_over_another() {
        let folder = tempfile::tempdir().unwrap();
        put_new_and_keep_the_old(folder.path());
    }

    #[test]
    fn counts_as_unsupported_what_the_disk_does_not_do() {
        assert!(unsupported(&io::Error::from(io::ErrorKind::Unsupported)));
        for code in NOT_SUPPORTED {
            assert!(unsupported(&io::Error::from_raw_os_error(code)));
        }
        assert!(!unsupported(&io::Error::from(io::ErrorKind::AlreadyExists)));
        assert!(!unsupported(&io::Error::from(
            io::ErrorKind::PermissionDenied
        )));
    }

    /// On an exFAT disk of macOS, where `persist_noclobber` alone fails with `ENOTSUP`. The disk is
    /// an image made and mounted for the test, without showing it in the Finder; where `hdiutil`
    /// cannot make or mount one, there is nothing to try.
    #[cfg(target_os = "macos")]
    #[test]
    fn puts_a_file_on_an_exfat_disk_of_macos() {
        use std::process::Command;

        struct Detach<'a>(&'a Path);
        impl Drop for Detach<'_> {
            fn drop(&mut self) {
                let _ = Command::new("/usr/bin/hdiutil")
                    .args(["detach", "-quiet", "-force"])
                    .arg(self.0)
                    .status();
            }
        }

        let work = tempfile::tempdir().unwrap();
        let image = work.path().join("exfat.dmg");
        let mount = work.path().join("mounted");
        fs::create_dir(&mount).unwrap();
        let made = Command::new("/usr/bin/hdiutil")
            .args([
                "create",
                "-quiet",
                "-size",
                "40m",
                "-fs",
                "ExFAT",
                "-volname",
                "COLUMBINA",
            ])
            .arg(&image)
            .status();
        if !made.is_ok_and(|status| status.success()) {
            eprintln!("hdiutil made no exFAT image: not tried");
            return;
        }
        let attached = Command::new("/usr/bin/hdiutil")
            .args(["attach", "-quiet", "-nobrowse", "-mountpoint"])
            .arg(&mount)
            .arg(&image)
            .status();
        if !attached.is_ok_and(|status| status.success()) {
            eprintln!("hdiutil mounted no exFAT image: not tried");
            return;
        }
        let _detach = Detach(&mount);
        let folder = mount.join("export");
        fs::create_dir(&folder).unwrap();
        // That the disk refuses what tempfile does, so that the way round it is what is tried.
        let target = folder.join("plain.mov");
        let refused = written(&folder, "x")
            .persist_noclobber(&target)
            .unwrap_err();
        assert!(unsupported(&refused.error), "{}", refused.error);
        drop(refused);
        put_new_and_keep_the_old(&folder);
    }
}
