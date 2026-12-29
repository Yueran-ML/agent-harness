//! Publish a complete library or queue snapshot next to its previous version.

#[cfg(unix)]
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

/// Recover only a torn JSON file. A well-formed file in a later schema is
/// deliberately left to the caller's version check.
pub fn recover_json(path: &Path, bytes: Vec<u8>) -> Vec<u8> {
    if serde_json::from_slice::<serde_json::Value>(&bytes).is_ok() {
        return bytes;
    }
    let backup = path.with_extension("json.bak");
    let Ok(meta) = std::fs::symlink_metadata(&backup) else {
        return bytes;
    };
    if !meta.is_file() || meta.is_symlink() {
        return bytes;
    }
    std::fs::read(backup).unwrap_or(bytes)
}

/// Preserve the last readable index when replacing it under the caller's library lock.
pub fn write_index(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match std::fs::read(path) {
        Ok(previous) if serde_json::from_slice::<serde_json::Value>(&previous).is_ok() => {
            write(&path.with_extension("json.bak"), &previous)?;
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    write(path, bytes)
}

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut staged = tempfile::Builder::new().suffix(".part").tempfile_in(dir)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|failed| failed.error)?;
    // Once the rename succeeds the in-memory library must follow it, even
    // on filesystems where opening/syncing a directory is unsupported.
    #[cfg(unix)]
    let _ = File::open(dir).and_then(|file| file.sync_all());
    Ok(())
}
