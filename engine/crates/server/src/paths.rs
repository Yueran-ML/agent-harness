//! Paths written as other programs write them.

use std::path::PathBuf;

/// A path that Windows writes as `\\?\C:\…` or `\\?\UNC\server\…`, as `std::fs::canonicalize`
/// gives it, written as `C:\…` or `\\server\…`, as other programs write it. The directory of the
/// project is written so, and the address of the engine is made of that (`PROTOCOL.md`); and so
/// is a path that is told: Explorer opens none that begins with `\\?\`. A path that an export
/// compares, checks or writes to stays canonical.
#[must_use]
pub fn plain(path: PathBuf) -> PathBuf {
    if cfg!(windows) {
        if let Some(text) = path.to_str() {
            if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
                return PathBuf::from(format!(r"\\{rest}"));
            }
            if let Some(rest) = text.strip_prefix(r"\\?\") {
                if rest.as_bytes().get(1) == Some(&b':') {
                    return PathBuf::from(rest);
                }
            }
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_written_as_other_programs_write_it() {
        if cfg!(windows) {
            assert_eq!(plain(r"\\?\F:\a b\c".into()), PathBuf::from(r"F:\a b\c"));
            assert_eq!(
                plain(r"\\?\UNC\server\share\p".into()),
                PathBuf::from(r"\\server\share\p")
            );
            assert_eq!(
                plain(r"\\?\Volume{1}\p".into()),
                PathBuf::from(r"\\?\Volume{1}\p")
            );
        }
        assert_eq!(plain("/a/b".into()), PathBuf::from("/a/b"));
    }
}
