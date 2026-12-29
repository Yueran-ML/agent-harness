//! A timeline read from an `.otioz` file: a zip archive that holds the `.otio` of a timeline
//! as `content.otio`, beside a `version.txt` and, in `media/`, the files that it is cut from
//! (the bundle of the `OpenTimelineIO` library, which `DaVinci Resolve` writes and reads).
//!
//! The archive is read here, with no library of zip: its central directory, at its end, names
//! each file and says where it lies and how it is packed, stored as it is or deflated (which
//! `flate2` inflates). Nothing else is read: an archive of more than 65535 files or of 4 GiB
//! or more (zip64), one that is encrypted, and one packed otherwise are refused.
//!
//! The media stays in the archive. A file that the timeline names within it (`media/a.mov`)
//! is not unpacked: its media is told as offline, with a note that says where it is, so that
//! the one who imports it may unpack the archive and find it.

use std::io::{Read, Seek, SeekFrom};

use super::{import, OtioError};
use crate::ir::{Note, NoteKind, Place, Timeline};

/// The file of an archive that is the timeline.
const CONTENT: &str = "content.otio";

/// The most bytes that the timeline of an archive is inflated to: no `.otio` is near it, and
/// an archive that says otherwise is refused before it fills the memory.
const MOST: u64 = 256 * 1024 * 1024;

/// A file of an archive, as its central directory says it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    name: String,
    /// How it is packed: 0 as it is, 8 deflated.
    method: u16,
    /// The checksum of what it is, unpacked.
    crc: u32,
    /// How many bytes it takes in the archive.
    packed: usize,
    /// Where its header lies in the archive.
    at: usize,
}

/// The two bytes at `at`, the low one first.
fn short(bytes: &[u8], at: usize) -> Option<u16> {
    let two = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([two[0], two[1]]))
}

/// The four bytes at `at`, the lowest first.
fn long(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
}

/// The four bytes at `at`, as a place in the archive.
fn place(bytes: &[u8], at: usize) -> Option<usize> {
    usize::try_from(long(bytes, at)?).ok()
}

#[cfg(test)]
fn entries(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    directory(&mut std::io::Cursor::new(bytes))
}

fn directory(file: &mut (impl Read + Seek)) -> Result<Vec<Entry>, String> {
    let no_zip = || "it is no zip archive".to_owned();
    let length = file
        .seek(SeekFrom::End(0))
        .map_err(|error| error.to_string())?;
    if length >= 1 << 32 {
        return Err("it is a zip64 archive, which is not read".to_owned());
    }
    let first_byte = length.saturating_sub(65557);
    file.seek(SeekFrom::Start(first_byte))
        .map_err(|error| error.to_string())?;
    let mut tail = vec![0; usize::try_from(length - first_byte).map_err(|_| no_zip())?];
    file.read_exact(&mut tail).map_err(|_| no_zip())?;
    let bytes = tail.as_slice();
    let last = bytes.len().checked_sub(22).ok_or_else(no_zip)?;
    let first = last.saturating_sub(65535);
    let end = (first..=last)
        .rev()
        .find(|at| long(bytes, *at) == Some(0x0605_4b50))
        .ok_or_else(no_zip)?;
    let count = short(bytes, end + 10).ok_or_else(no_zip)?;
    let directory = long(bytes, end + 16).ok_or_else(no_zip)?;
    if count == u16::MAX || directory == u32::MAX {
        return Err("it is a zip64 archive, which is not read".to_owned());
    }
    file.seek(SeekFrom::Start(u64::from(directory)))
        .map_err(|_| no_zip())?;
    let mut entries = Vec::with_capacity(usize::from(count));
    let mut name_bytes = 0u64;
    for _ in 0..count {
        let broken = || "its central directory is cut short".to_owned();
        let mut header = [0u8; 46];
        file.read_exact(&mut header).map_err(|_| broken())?;
        let bytes = header.as_slice();
        let at = 0;
        if long(bytes, at) != Some(0x0201_4b50) {
            return Err(broken());
        }
        let flags = short(bytes, at + 8).ok_or_else(broken)?;
        let name_length = usize::from(short(bytes, at + 28).ok_or_else(broken)?);
        let extra = i64::from(short(bytes, at + 30).ok_or_else(broken)?);
        let comment = i64::from(short(bytes, at + 32).ok_or_else(broken)?);
        name_bytes += name_length as u64;
        if name_bytes > MOST {
            return Err("the archive directory is too large".into());
        }
        let mut name = vec![0u8; name_length];
        file.read_exact(&mut name).map_err(|_| broken())?;
        let name = String::from_utf8_lossy(&name).into_owned();
        if flags & 1 != 0 {
            return Err(format!("{name} is encrypted"));
        }
        entries.push(Entry {
            name,
            method: short(bytes, at + 10).ok_or_else(broken)?,
            crc: long(bytes, at + 16).ok_or_else(broken)?,
            packed: place(bytes, at + 20).ok_or_else(broken)?,
            at: place(bytes, at + 42).ok_or_else(broken)?,
        });
        file.seek(SeekFrom::Current(extra + comment))
            .map_err(|_| broken())?;
    }
    Ok(entries)
}

/// Read only content.otio. Media entries are never unpacked.
fn unpacked(file: &mut (impl Read + Seek), entry: &Entry) -> Result<Vec<u8>, String> {
    let broken = || format!("{} is cut short", entry.name);
    file.seek(SeekFrom::Start(entry.at as u64))
        .map_err(|_| broken())?;
    let mut header = [0u8; 30];
    file.read_exact(&mut header).map_err(|_| broken())?;
    if long(&header, 0) != Some(0x0403_4b50) {
        return Err(broken());
    }
    let name = short(&header, 26).ok_or_else(broken)?;
    let extra = short(&header, 28).ok_or_else(broken)?;
    file.seek(SeekFrom::Current(i64::from(name) + i64::from(extra)))
        .map_err(|_| broken())?;
    let packed = file.take(entry.packed as u64);
    let data = match entry.method {
        0 => {
            let mut data = vec![];
            packed
                .take(MOST + 1)
                .read_to_end(&mut data)
                .map_err(|_| broken())?;
            if data.len() != entry.packed {
                return Err(broken());
            }
            data
        }

        8 => {
            let mut data = vec![];
            let mut inflated = flate2::read::DeflateDecoder::new(packed).take(MOST + 1);
            inflated
                .read_to_end(&mut data)
                .map_err(|error| format!("{} cannot be inflated: {error}", entry.name))?;
            data
        }
        other => {
            return Err(format!(
                "{} is packed by method {other}, which is not read",
                entry.name
            ))
        }
    };
    if u64::try_from(data.len()).unwrap_or(u64::MAX) > MOST {
        return Err(format!("{} is too large", entry.name));
    }
    let mut sum = flate2::Crc::new();
    sum.update(&data);
    if sum.sum() != entry.crc {
        return Err(format!(
            "{} is damaged: its checksum is another",
            entry.name
        ));
    }
    Ok(data)
}

/// The timeline of the bytes of an `.otioz` file (see the module): that of its
/// `content.otio`, as [`import`] reads it, with the media that lies in the archive told as
/// offline.
///
/// # Errors
/// The bytes are no zip archive that is read here, it has no `content.otio`, or that is no
/// timeline.
pub fn import_archive(bytes: &[u8]) -> Result<Timeline, OtioError> {
    import_archive_reader(std::io::Cursor::new(bytes))
}

/// Read an OTIO archive without loading the media payloads.
///
/// # Errors
/// Refuses unsupported ZIP features, invalid central directories or a corrupt timeline.
pub fn import_archive_reader(mut file: impl Read + Seek) -> Result<Timeline, OtioError> {
    let files = directory(&mut file).map_err(OtioError::Archive)?;
    let content = files
        .iter()
        .find(|entry| entry.name == CONTENT)
        .ok_or_else(|| OtioError::Archive(format!("it has no {CONTENT}")))?;
    let text = unpacked(&mut file, content).map_err(OtioError::Archive)?;
    let text = String::from_utf8(text)
        .map_err(|_| OtioError::Archive(format!("its {CONTENT} is not text")))?;
    let mut timeline = import(&text)?;
    // A file that the timeline names by a place in the archive is in it, and stays there.
    for media in &mut timeline.media {
        let named = media.path.trim_start_matches("./");
        if named.is_empty() || !files.iter().any(|entry| entry.name == named) {
            continue;
        }
        media.offline = true;
        timeline.notes.push(Note {
            kind: NoteKind::Offline,
            place: Place::Media(media.id.clone()),
            reason: format!(
                "the file of {} is {named} inside the archive, which is not unpacked: unpack \
                 the archive, add this file to the media pool and re-import the timeline",
                media.name
            ),
        });
    }
    Ok(timeline)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use serde_json::json;

    use super::*;
    use crate::otio::export;
    use crate::otio::tests::demo;

    /// A file to put in an archive: its name, what it is, and whether it is deflated.
    type Packed<'a> = (&'a str, &'a [u8], bool);

    /// A zip archive of `files`, written by hand.
    fn archive(files: &[Packed<'_>]) -> Vec<u8> {
        let mut bytes = vec![];
        let mut directory = vec![];
        for (name, data, deflate) in files {
            let packed = if *deflate {
                let level = flate2::Compression::default();
                let mut deflated = flate2::write::DeflateEncoder::new(vec![], level);
                deflated.write_all(data).unwrap();
                deflated.finish().unwrap()
            } else {
                data.to_vec()
            };
            let mut sum = flate2::Crc::new();
            sum.update(data);
            let at = u32::try_from(bytes.len()).unwrap();
            // What the two headers of a file share: from the version needed to the lengths
            // of its name and of its extra field.
            let mut shared = vec![];
            shared.extend(20_u16.to_le_bytes());
            shared.extend(0_u16.to_le_bytes());
            let method: u16 = if *deflate { 8 } else { 0 };
            shared.extend(method.to_le_bytes());
            shared.extend(0_u32.to_le_bytes());
            shared.extend(sum.sum().to_le_bytes());
            shared.extend(u32::try_from(packed.len()).unwrap().to_le_bytes());
            shared.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
            shared.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
            shared.extend(0_u16.to_le_bytes());
            bytes.extend(0x0403_4b50_u32.to_le_bytes());
            bytes.extend(&shared);
            bytes.extend(name.as_bytes());
            bytes.extend(&packed);
            directory.extend(0x0201_4b50_u32.to_le_bytes());
            directory.extend(20_u16.to_le_bytes());
            directory.extend(&shared);
            // No comment, the first disk, no attributes, and where its header lies.
            directory.extend([0_u8; 10]);
            directory.extend(at.to_le_bytes());
            directory.extend(name.as_bytes());
        }
        let count = u16::try_from(files.len()).unwrap();
        let begins = u32::try_from(bytes.len()).unwrap();
        let size = u32::try_from(directory.len()).unwrap();
        bytes.extend(&directory);
        bytes.extend(0x0605_4b50_u32.to_le_bytes());
        bytes.extend([0_u8; 4]);
        bytes.extend(count.to_le_bytes());
        bytes.extend(count.to_le_bytes());
        bytes.extend(size.to_le_bytes());
        bytes.extend(begins.to_le_bytes());
        bytes.extend(0_u16.to_le_bytes());
        bytes
    }

    #[test]
    fn the_timeline_of_an_archive_is_that_of_its_content_stored_or_deflated() {
        let timeline = demo();
        let text = export(&timeline).text;
        let read = import(&text).unwrap();
        for deflate in [false, true] {
            let bytes = archive(&[
                ("version.txt", b"1.0.0", false),
                (CONTENT, text.as_bytes(), deflate),
            ]);
            assert_eq!(import_archive(&bytes).unwrap(), read, "{deflate}");
        }
        let names: Vec<_> = entries(&archive(&[("a", b"1", false), ("b/c", b"22", true)]))
            .unwrap()
            .into_iter()
            .map(|entry| (entry.name, entry.method))
            .collect();
        assert_eq!(names, [("a".to_owned(), 0), ("b/c".to_owned(), 8)]);
    }

    #[test]
    fn the_media_that_lies_in_an_archive_is_offline_and_said_to_be_there() {
        let clip = |name: &str, url: &str| {
            json!({
                "OTIO_SCHEMA": "Clip.1", "name": name,
                "source_range": {
                    "OTIO_SCHEMA": "TimeRange.1",
                    "start_time": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 0.0 },
                    "duration": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 24.0 },
                },
                "media_reference": { "OTIO_SCHEMA": "ExternalReference.1", "target_url": url },
            })
        };
        let content = json!({
            "OTIO_SCHEMA": "Timeline.1", "name": "Bundle",
            "tracks": { "OTIO_SCHEMA": "Stack.1", "children": [{
                "OTIO_SCHEMA": "Track.1", "kind": "Video", "children": [
                    clip("In", "media/a.mov"),
                    clip("Out", "file:///D:/elsewhere/b.mov"),
                ],
            }] },
        })
        .to_string();
        let bytes = archive(&[
            (CONTENT, content.as_bytes(), true),
            ("media/a.mov", b"not a film", false),
        ]);
        let timeline = import_archive(&bytes).unwrap();
        let media: Vec<_> = timeline
            .media
            .iter()
            .map(|media| (media.path.as_str(), media.offline))
            .collect();
        assert_eq!(
            media,
            [("media/a.mov", true), ("D:/elsewhere/b.mov", false)]
        );
        let told: Vec<_> = timeline
            .notes
            .iter()
            .filter(|note| note.kind == NoteKind::Offline)
            .map(|note| note.reason.as_str())
            .collect();
        assert_eq!(told.len(), 1);
        assert!(told[0].contains("media/a.mov inside the archive"));
    }

    #[test]
    fn what_is_no_archive_of_a_timeline_is_refused_with_why() {
        let why = |bytes: &[u8]| match import_archive(bytes) {
            Err(OtioError::Archive(why)) => why,
            other => panic!("{other:?}"),
        };
        assert_eq!(why(b"not a zip"), "it is no zip archive");
        assert_eq!(why(&[0; 64]), "it is no zip archive");
        let other = archive(&[("readme.txt", b"hello", false)]);
        assert_eq!(why(&other), "it has no content.otio");
        // One byte of the timeline changed: its checksum is another.
        let mut damaged = archive(&[(CONTENT, b"{}", false)]);
        let at = damaged.windows(2).position(|pair| pair == b"{}").unwrap();
        damaged[at] = b'[';
        assert_eq!(
            why(&damaged),
            "content.otio is damaged: its checksum is another"
        );
        // Its end says that it is of zip64.
        let mut large = archive(&[(CONTENT, b"{}", false)]);
        let end = large.len() - 22;
        large[end + 10] = 0xff;
        large[end + 11] = 0xff;
        assert_eq!(why(&large), "it is a zip64 archive, which is not read");
        // And what is in it is no timeline.
        let empty = archive(&[(CONTENT, b"{}", false)]);
        assert!(matches!(
            import_archive(&empty),
            Err(OtioError::NoTimeline(_))
        ));
    }
}
