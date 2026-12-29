//! The `cuvv` box of a file of MP4 or `QuickTime` whose picture carries HDR Vivid (T/UWA
//! 005.2-1-2022, "HDR Video Technology, Part 2-1: Application Guide to System Integration", 7):
//! a `CUVVConfigurationBox` in the sample entry of its track of HEVC (`hvc1` or `hev1`), after
//! the boxes that the entry has, by which a player knows the film for HDR Vivid without reading
//! its stream.
//!
//! libavformat writes no such box and takes none to write, so it is put into the file once the
//! file is whole ([`patch`], [`patch_file`]): 30 bytes more in the sample entry, so 30 more in
//! every box around it (`stsd`, `stbl`, `minf`, `mdia`, `trak`, `moov`), and, where the data of
//! the samples lies after `moov` (as it does of a file whose index is moved before its data),
//! every chunk offset (`stco`, `co64`) of every track 30 more too. An offset of 32 bits that
//! would pass its most becomes one of 64 (`co64`), which makes `moov` longer again, and the
//! offsets are made by what `moov` grew in the end.
//!
//! [`patched_moov`] is all of it as a function of the bytes of `moov`; [`patch`] moves the
//! bytes of the file after `moov`, from the end backward, and writes the new `moov` in its
//! place.

use std::io::{Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::Path;

use crate::vivid::{ORIENTED_CODE, PROVIDER_CODE};

/// Why a file cannot be read as boxes, or cannot be given its `cuvv`.
#[derive(Debug, thiserror::Error)]
pub enum BoxError {
    /// The file cannot be read or written.
    #[error("the file cannot be read or written: {0}")]
    Io(#[from] std::io::Error),
    /// Its boxes are not laid out as ISO base media has them.
    #[error("the file is not laid out as the boxes of MP4 or QuickTime: {0}")]
    Malformed(String),
    /// It has no sample entry of HEVC.
    #[error("the file has no track of HEVC (hvc1 or hev1)")]
    NoHevc,
    /// Its sample entry of HEVC has a `cuvv` already.
    #[error("the file says HDR Vivid already (its track of HEVC has a cuvv box)")]
    Already,
    /// It is a file that is not patched: one in fragments.
    #[error("{0}")]
    Unsupported(String),
}

fn malformed<T>(why: impl Into<String>) -> Result<T, BoxError> {
    Err(BoxError::Malformed(why.into()))
}

/// What a `cuvv` box says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cuvv {
    /// `cuva_version_map`: a bit for each version of HDR Vivid that the stream carries, the
    /// lowest for version 1.0.
    pub version_map: u16,
    /// `terminal_provide_code`: 0x0004.
    pub provider_code: u16,
    /// `terminal_provide_oriented_code` of the highest version that the stream carries: 0x0005
    /// of version 1.0.
    pub oriented_code: u16,
}

impl Cuvv {
    /// The box of a stream that carries version 1.0 alone, as this crate writes it.
    pub const VERSION_1: Cuvv = Cuvv {
        version_map: 0x0001,
        provider_code: PROVIDER_CODE,
        oriented_code: ORIENTED_CODE,
    };

    /// The whole box: its size (30), `cuvv`, the three fields, and four reserved words of 0.
    #[must_use]
    pub fn bytes(&self) -> [u8; 30] {
        let mut bytes = [0u8; 30];
        bytes[..4].copy_from_slice(&30u32.to_be_bytes());
        bytes[4..8].copy_from_slice(b"cuvv");
        bytes[8..10].copy_from_slice(&self.version_map.to_be_bytes());
        bytes[10..12].copy_from_slice(&self.provider_code.to_be_bytes());
        bytes[12..14].copy_from_slice(&self.oriented_code.to_be_bytes());
        bytes
    }

    /// What the body of a `cuvv` box says (the bytes after its size and type); none where it
    /// is shorter than its three fields.
    #[must_use]
    pub fn of_body(body: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(u16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]));
        Some(Cuvv {
            version_map: word(0)?,
            provider_code: word(2)?,
            oriented_code: word(4)?,
        })
    }
}

/// A box within bytes: its type, where it begins, where its body begins (after its size and
/// type) and where it ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Atom {
    pub kind: [u8; 4],
    pub start: usize,
    pub body: usize,
    pub end: usize,
}

pub(crate) fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at + 4)?;
    Some(u32::from_be_bytes([four[0], four[1], four[2], four[3]]))
}

pub(crate) fn be64(bytes: &[u8], at: usize) -> Option<u64> {
    let high = u64::from(be32(bytes, at)?);
    let low = u64::from(be32(bytes, at + 4)?);
    Some((high << 32) | low)
}

/// The box that begins at `at` of `bytes` and ends at or before `limit`; none where there is no
/// whole box there.
fn atom_at(bytes: &[u8], at: usize, limit: usize) -> Option<Atom> {
    let size = be32(bytes, at)?;
    let kind = bytes.get(at + 4..at + 8)?;
    let (body, end) = match size {
        // To the end of what holds it.
        0 => (at + 8, limit),
        // A size of 64 bits follows the type.
        1 => {
            let large = usize::try_from(be64(bytes, at + 8)?).ok()?;
            (at + 16, at.checked_add(large)?)
        }
        size => (at + 8, at.checked_add(size as usize)?),
    };
    (body <= end && end <= limit).then(|| Atom {
        kind: [kind[0], kind[1], kind[2], kind[3]],
        start: at,
        body,
        end,
    })
}

/// The boxes that fill `within` of `bytes`, one after another.
pub(crate) fn atoms(bytes: &[u8], within: Range<usize>) -> Result<Vec<Atom>, BoxError> {
    let mut found = Vec::new();
    let mut at = within.start;
    while at < within.end {
        let Some(atom) = atom_at(bytes, at, within.end) else {
            return malformed(format!("no whole box at byte {at} of its parent"));
        };
        at = atom.end;
        found.push(atom);
    }
    Ok(found)
}

/// The boxes at the start of `within` of `bytes`, as far as whole boxes follow one another:
/// what a sample entry holds after its fields, which may end in bytes that are no box (the
/// four bytes of 0 that `QuickTime` allows there). The boxes, and where they end.
pub(crate) fn leading_atoms(bytes: &[u8], within: Range<usize>) -> (Vec<Atom>, usize) {
    let mut found = Vec::new();
    let mut at = within.start;
    while let Some(atom) = atom_at(bytes, at, within.end) {
        // A size of 0 would take what is left; an entry's boxes say their sizes.
        if be32(bytes, at) == Some(0) || atom.end == at {
            break;
        }
        at = atom.end;
        found.push(atom);
    }
    (found, at)
}

/// The first box of type `kind` among `atoms`.
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "the type of a box is written as a byte string, such as b\"moov\""
)]
pub(crate) fn find<'a>(atoms: &'a [Atom], kind: &[u8; 4]) -> Option<&'a Atom> {
    atoms.iter().find(|atom| &atom.kind == kind)
}

/// The bytes of a visual sample entry from its size to its own boxes: its size and type, and
/// the 78 bytes of its fields.
pub(crate) const VISUAL_ENTRY: usize = 86;

/// Whether a sample entry of this type holds HEVC.
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "the type of a box is written as a byte string, such as b\"moov\""
)]
pub(crate) fn is_hevc(kind: &[u8; 4]) -> bool {
    kind == b"hvc1" || kind == b"hev1"
}

/// A box of `kind` that holds `body`.
fn boxed(kind: [u8; 4], body: &[u8]) -> Result<Vec<u8>, BoxError> {
    let Ok(size) = u32::try_from(body.len() + 8) else {
        return malformed("a box of the index of the file would pass 4 GiB");
    };
    let mut bytes = Vec::with_capacity(body.len() + 8);
    bytes.extend_from_slice(&size.to_be_bytes());
    bytes.extend_from_slice(&kind);
    bytes.extend_from_slice(body);
    Ok(bytes)
}

/// What a `moov` is made again by.
struct Patch {
    /// Where the `moov` that is read ends in its file: a chunk at or after it is moved.
    moov_end: u64,
    /// How far such a chunk is moved: what `moov` grows by.
    shift: u64,
    /// How many sample entries were given a `cuvv`.
    entries: usize,
}

/// The sample description box made again: each entry of HEVC with a `cuvv` after its boxes.
fn stsd(bytes: &[u8], atom: &Atom, patch: &mut Patch) -> Result<Vec<u8>, BoxError> {
    // Its version and flags, and the number of its entries.
    if atom.body + 8 > atom.end {
        return malformed("a sample description box shorter than its fields");
    }
    let mut body = bytes[atom.body..atom.body + 8].to_vec();
    for entry in atoms(bytes, atom.body + 8..atom.end)? {
        if !is_hevc(&entry.kind) {
            body.extend_from_slice(&bytes[entry.start..entry.end]);
            continue;
        }
        let fields = entry.start + VISUAL_ENTRY;
        if fields > entry.end {
            return malformed("a sample entry of HEVC shorter than its fields");
        }
        let (held, at) = leading_atoms(bytes, fields..entry.end);
        if find(&held, b"cuvv").is_some() {
            return Err(BoxError::Already);
        }
        let mut inner = bytes[entry.body..at].to_vec();
        inner.extend_from_slice(&Cuvv::VERSION_1.bytes());
        inner.extend_from_slice(&bytes[at..entry.end]);
        body.extend_from_slice(&boxed(entry.kind, &inner)?);
        patch.entries += 1;
    }
    boxed(*b"stsd", &body)
}

/// A chunk offset box made again, of offsets of `width` bytes (4 of `stco`, 8 of `co64`): each
/// offset at or after the end of `moov` moved by the shift; as `co64` where an offset of 32
/// bits would pass its most.
fn offsets(bytes: &[u8], atom: &Atom, patch: &Patch, width: usize) -> Result<Vec<u8>, BoxError> {
    let short = || BoxError::Malformed("a chunk offset box shorter than its offsets".into());
    let head = bytes.get(atom.body..atom.body + 8).ok_or_else(short)?;
    let count = be32(bytes, atom.body + 4).ok_or_else(short)? as usize;
    let first = atom.body + 8;
    let end = count
        .checked_mul(width)
        .and_then(|length| first.checked_add(length))
        .filter(|end| *end <= atom.end)
        .ok_or_else(short)?;
    let mut moved = Vec::with_capacity(count);
    for at in (first..end).step_by(width) {
        let read = if width == 4 {
            be32(bytes, at).map(u64::from)
        } else {
            be64(bytes, at)
        };
        let offset = read.ok_or_else(short)?;
        moved.push(if offset >= patch.moov_end {
            offset + patch.shift
        } else {
            offset
        });
    }
    let wide = width == 8 || moved.iter().any(|offset| *offset > u64::from(u32::MAX));
    let mut body = head.to_vec();
    for offset in moved {
        if wide {
            body.extend_from_slice(&offset.to_be_bytes());
        } else {
            // No more than 32 bits, or the box would be wide.
            body.extend_from_slice(&u32::try_from(offset).unwrap_or(u32::MAX).to_be_bytes());
        }
    }
    // What follows the offsets, if anything, is kept.
    body.extend_from_slice(&bytes[end..atom.end]);
    boxed(if wide { *b"co64" } else { *b"stco" }, &body)
}

/// A box of `moov` made again: those that lead to the sample description and to the chunk
/// offsets from their boxes made again, those two as [`stsd`] and [`offsets`] make them, and
/// every other as it is.
fn rebuilt(bytes: &[u8], atom: &Atom, patch: &mut Patch) -> Result<Vec<u8>, BoxError> {
    match &atom.kind {
        b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" => {
            let mut body = Vec::with_capacity(atom.end - atom.body + 64);
            for child in atoms(bytes, atom.body..atom.end)? {
                body.extend_from_slice(&rebuilt(bytes, &child, patch)?);
            }
            boxed(atom.kind, &body)
        }
        b"stsd" => stsd(bytes, atom, patch),
        b"stco" => offsets(bytes, atom, patch, 4),
        b"co64" => offsets(bytes, atom, patch, 8),
        _ => Ok(bytes[atom.start..atom.end].to_vec()),
    }
}

/// The `moov` box of a file made again with a `cuvv` box in each sample entry of HEVC: `moov`
/// is the whole box as it is in the file, where it ends at byte `moov_end`. Every chunk offset
/// that is at or after `moov_end` is more by what the box grew, since what lies after it in
/// the file is moved by as much; the offsets before `moov` are as they were.
///
/// # Errors
/// The bytes are not one `moov` box whose boxes are whole; it has no sample entry of HEVC, or
/// one that has a `cuvv` already; or it is of a file in fragments (`mvex`), whose samples are
/// not found by chunk offsets.
pub fn patched_moov(moov: &[u8], moov_end: u64) -> Result<Vec<u8>, BoxError> {
    let whole = atoms(moov, 0..moov.len())?;
    let [atom] = whole.as_slice() else {
        return malformed("more than one box where moov is read");
    };
    if &atom.kind != b"moov" {
        return malformed("the box read as moov is another");
    }
    if find(&atoms(moov, atom.body..atom.end)?, b"mvex").is_some() {
        return Err(BoxError::Unsupported(
            "a file in fragments is not given a cuvv box".into(),
        ));
    }
    // What moov grows by is what the chunks after it are moved by, and an offset moved past
    // 32 bits makes it grow again: made until it grows by what the offsets were moved by.
    let mut shift = 0u64;
    for _ in 0..8 {
        let mut patch = Patch {
            moov_end,
            shift,
            entries: 0,
        };
        let made = rebuilt(moov, atom, &mut patch)?;
        if patch.entries == 0 {
            return Err(BoxError::NoHevc);
        }
        let grown = (made.len() - moov.len()) as u64;
        if grown == shift {
            return Ok(made);
        }
        shift = grown;
    }
    malformed("the chunk offsets of the file do not settle")
}

/// A box of a file, by its place in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Top {
    pub kind: [u8; 4],
    pub start: u64,
    pub end: u64,
}

/// The boxes of a file, one after another to its end, by their headers alone.
pub(crate) fn top_level<F: Read + Seek>(file: &mut F) -> Result<Vec<Top>, BoxError> {
    let length = file.seek(SeekFrom::End(0))?;
    let mut found = Vec::new();
    let mut at = 0u64;
    while at < length {
        let mut head = [0u8; 16];
        file.seek(SeekFrom::Start(at))?;
        if length - at < 8 {
            return malformed(format!("no whole box at byte {at} of the file"));
        }
        file.read_exact(&mut head[..8])?;
        let size = u64::from(be32(&head, 0).unwrap_or(0));
        let (header, size) = match size {
            0 => (8, length - at),
            1 => {
                if length - at < 16 {
                    return malformed(format!("no whole box at byte {at} of the file"));
                }
                file.read_exact(&mut head[8..])?;
                (16, be64(&head, 8).unwrap_or(0))
            }
            size => (8, size),
        };
        if !(header..=length - at).contains(&size) {
            return malformed(format!(
                "the box at byte {at} of the file does not end in it"
            ));
        }
        found.push(Top {
            kind: [head[4], head[5], head[6], head[7]],
            start: at,
            end: at + size,
        });
        at += size;
    }
    Ok(found)
}

/// The `moov` box of a file, whole, and where it lies: a file has one.
pub(crate) fn read_moov<F: Read + Seek>(file: &mut F) -> Result<(Top, Vec<u8>), BoxError> {
    let boxes = top_level(file)?;
    if boxes.iter().any(|top| &top.kind == b"moof") {
        return Err(BoxError::Unsupported(
            "a file in fragments is not read here".into(),
        ));
    }
    let mut moovs = boxes.iter().filter(|top| &top.kind == b"moov");
    let (Some(moov), None) = (moovs.next(), moovs.next()) else {
        return malformed("a file of MP4 or QuickTime has one moov box");
    };
    // The index of a film of hours is a few megabytes.
    let Ok(length) = usize::try_from(moov.end - moov.start) else {
        return malformed("a moov box too long to read");
    };
    if length > 1 << 30 {
        return malformed("a moov box of more than 1 GiB");
    }
    let mut bytes = vec![0u8; length];
    file.seek(SeekFrom::Start(moov.start))?;
    file.read_exact(&mut bytes)?;
    Ok((moov.clone(), bytes))
}

/// Give a whole file of MP4 or `QuickTime` its `cuvv` box, in place: `moov` made again
/// ([`patched_moov`]), what lies after it in the file moved by what it grew, from the end
/// backward, and the new `moov` written where the old was. How many bytes the file grew by.
///
/// A file that is cut short while this runs is not whole: it is run on the partial file of an
/// export, before the file is given its name.
///
/// # Errors
/// As [`patched_moov`]; or the file is not of boxes, has no `moov` or several; or it cannot be
/// read or written.
pub fn patch<F: Read + Write + Seek>(file: &mut F) -> Result<u64, BoxError> {
    patch_reporting(file, |_, _| Ok(()))
}

/// Patch a temporary file, reporting bytes moved and total bytes to move.
///
/// # Errors
/// As for [`patch`]. An interrupted copy leaves a partial file to discard.
pub fn patch_reporting<F: Read + Write + Seek>(
    file: &mut F,
    mut progress: impl FnMut(u64, u64) -> std::io::Result<()>,
) -> Result<u64, BoxError> {
    let (moov, bytes) = read_moov(file)?;
    let made = patched_moov(&bytes, moov.end)?;
    let grown = (made.len() - bytes.len()) as u64;
    let length = file.seek(SeekFrom::End(0))?;
    // From the end backward, so that nothing is written over before it is read.
    let mut buffer = vec![0u8; 4 << 20];
    let mut end = length;
    while end > moov.end {
        progress(length - end, length - moov.end)?;
        let run = usize::try_from(end - moov.end)
            .unwrap_or(buffer.len())
            .min(buffer.len());
        let from = end - run as u64;
        file.seek(SeekFrom::Start(from))?;
        file.read_exact(&mut buffer[..run])?;
        file.seek(SeekFrom::Start(from + grown))?;
        file.write_all(&buffer[..run])?;
        end = from;
    }
    progress(length - moov.end, length - moov.end)?;
    file.seek(SeekFrom::Start(moov.start))?;
    file.write_all(&made)?;
    file.flush()?;
    Ok(grown)
}

/// [`patch`] of the file at `path`.
///
/// # Errors
/// As [`patch`]; or the file cannot be opened to be read and written.
pub fn patch_file(path: &Path) -> Result<u64, BoxError> {
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?;
    let grown = patch(&mut file)?;
    file.sync_all()?;
    Ok(grown)
}

/// The sample entries of HEVC of a `moov` box (the whole box): each as the box that it is.
pub(crate) fn hevc_entries(moov: &[u8]) -> Result<Vec<(Vec<Atom>, Atom)>, BoxError> {
    let mut found = Vec::new();
    let inside = |atom: &Atom| atoms(moov, atom.body..atom.end);
    let Some(top) = atoms(moov, 0..moov.len())?.into_iter().next() else {
        return malformed("an empty moov box");
    };
    for trak in inside(&top)? {
        if &trak.kind != b"trak" {
            continue;
        }
        let Some(mdia) = find(&inside(&trak)?, b"mdia").cloned() else {
            continue;
        };
        let Some(minf) = find(&inside(&mdia)?, b"minf").cloned() else {
            continue;
        };
        let Some(stbl) = find(&inside(&minf)?, b"stbl").cloned() else {
            continue;
        };
        let tables = inside(&stbl)?;
        let Some(stsd) = find(&tables, b"stsd") else {
            continue;
        };
        if stsd.body + 8 > stsd.end {
            return malformed("a sample description box shorter than its fields");
        }
        for entry in atoms(moov, stsd.body + 8..stsd.end)? {
            if is_hevc(&entry.kind) {
                found.push((tables.clone(), entry));
            }
        }
    }
    Ok(found)
}

/// What the `cuvv` box of the sample entry `entry` of a `moov` box says; none where the entry
/// has no such box.
pub(crate) fn cuvv_of(moov: &[u8], entry: &Atom) -> Option<Cuvv> {
    let fields = entry.start + VISUAL_ENTRY;
    if fields > entry.end {
        return None;
    }
    let (held, _) = leading_atoms(moov, fields..entry.end);
    let found = find(&held, b"cuvv")?;
    Cuvv::of_body(&moov[found.body..found.end])
}

/// What the `cuvv` box of a file says, of its first track of HEVC; none where that track has
/// no such box.
///
/// # Errors
/// The file is not of boxes, or has no track of HEVC, or cannot be read.
pub fn said<F: Read + Seek>(file: &mut F) -> Result<Option<Cuvv>, BoxError> {
    let (_, moov) = read_moov(file)?;
    let entries = hevc_entries(&moov)?;
    let (_, entry) = entries.first().ok_or(BoxError::NoHevc)?;
    Ok(cuvv_of(&moov, entry))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Cursor;

    use super::*;

    /// A box of `kind` that holds `body`.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "the type of a box is written as a byte string, such as b\"moov\""
    )]
    pub(crate) fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        boxed(*kind, body).unwrap()
    }

    /// A box that holds boxes.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "the type of a box is written as a byte string, such as b\"moov\""
    )]
    pub(crate) fn parent(kind: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
        atom(kind, &children.concat())
    }

    /// A visual sample entry of `kind`: its 78 bytes of fields (the index of its data
    /// reference 1, 64 × 36, the rest as a file has them) and its boxes.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "the type of a box is written as a byte string, such as b\"moov\""
    )]
    pub(crate) fn entry(kind: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
        let mut body = vec![0u8; 78];
        body[7] = 1;
        body[24..26].copy_from_slice(&64u16.to_be_bytes());
        body[26..28].copy_from_slice(&36u16.to_be_bytes());
        body[28..32].copy_from_slice(&0x0048_0000u32.to_be_bytes());
        body[32..36].copy_from_slice(&0x0048_0000u32.to_be_bytes());
        body[41] = 1;
        body[74..76].copy_from_slice(&0x0018u16.to_be_bytes());
        body[76..78].copy_from_slice(&0xFFFFu16.to_be_bytes());
        body.extend_from_slice(&children.concat());
        atom(kind, &body)
    }

    /// A sample description box of `entries`.
    pub(crate) fn stsd_of(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut body = vec![0u8; 4];
        body.extend_from_slice(&u32::try_from(entries.len()).unwrap().to_be_bytes());
        body.extend_from_slice(&entries.concat());
        atom(b"stsd", &body)
    }

    /// A chunk offset box of 32 bits.
    pub(crate) fn stco(chunks: &[u32]) -> Vec<u8> {
        let mut body = vec![0u8; 4];
        body.extend_from_slice(&u32::try_from(chunks.len()).unwrap().to_be_bytes());
        for chunk in chunks {
            body.extend_from_slice(&chunk.to_be_bytes());
        }
        atom(b"stco", &body)
    }

    /// A chunk offset box of 64 bits.
    fn co64(chunks: &[u64]) -> Vec<u8> {
        let mut body = vec![0u8; 4];
        body.extend_from_slice(&u32::try_from(chunks.len()).unwrap().to_be_bytes());
        for chunk in chunks {
            body.extend_from_slice(&chunk.to_be_bytes());
        }
        atom(b"co64", &body)
    }

    /// A track of the sample description `stsd` and the chunk offsets `chunks`, with a box
    /// before and after each on the way down, as a file has them.
    pub(crate) fn trak(stsd: Vec<u8>, chunks: Vec<u8>, more: &[Vec<u8>]) -> Vec<u8> {
        let mut tables = vec![stsd, atom(b"stts", &[0; 8])];
        tables.extend_from_slice(more);
        tables.push(chunks);
        parent(
            b"trak",
            &[
                atom(b"tkhd", &[7; 84]),
                parent(
                    b"mdia",
                    &[
                        atom(b"mdhd", &[5; 24]),
                        atom(b"hdlr", &[3; 25]),
                        parent(
                            b"minf",
                            &[
                                atom(b"vmhd", &[1; 12]),
                                parent(b"stbl", &tables),
                                atom(b"dinf", &[2; 28]),
                            ],
                        ),
                    ],
                ),
                atom(b"udta", &[9; 5]),
            ],
        )
    }

    /// A sample entry of HEVC as libav writes it: `hvcC`, then the boxes of its colours.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "the type of a box is written as a byte string, such as b\"moov\""
    )]
    pub(crate) fn hevc_entry(kind: &[u8; 4]) -> Vec<u8> {
        let mut hvcc = vec![1u8; 23];
        // lengthSizeMinusOne 3, in the low bits of its byte; no arrays.
        hvcc[21] = 0xFF;
        hvcc[22] = 0;
        entry(
            kind,
            &[
                atom(b"hvcC", &hvcc),
                atom(b"colr", b"nclx\x00\x09\x00\x10\x00\x09\x00"),
                atom(b"pasp", &[0, 0, 0, 1, 0, 0, 0, 1]),
            ],
        )
    }

    /// Every box of `bytes` within `within` by its path (`moov/trak/mdia`), with its body, of
    /// those that hold no boxes that are looked into.
    fn leaves(bytes: &[u8], within: Range<usize>, path: &str, into: &mut Vec<(String, Vec<u8>)>) {
        for atom in atoms(bytes, within).unwrap() {
            let name = format!("{path}/{}", String::from_utf8_lossy(&atom.kind));
            if matches!(&atom.kind, b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl") {
                leaves(bytes, atom.body..atom.end, &name, into);
            } else {
                into.push((name, bytes[atom.body..atom.end].to_vec()));
            }
        }
    }

    fn offsets_of(leaves: &[(String, Vec<u8>)]) -> Vec<Vec<u64>> {
        leaves
            .iter()
            .filter_map(|(name, body)| {
                let width = if name.ends_with("/stco") {
                    4
                } else if name.ends_with("/co64") {
                    8
                } else {
                    return None;
                };
                let count = be32(body, 4).unwrap() as usize;
                assert_eq!(body.len(), 8 + count * width);
                Some(
                    (0..count)
                        .map(|at| {
                            if width == 4 {
                                u64::from(be32(body, 8 + at * 4).unwrap())
                            } else {
                                be64(body, 8 + at * 8).unwrap()
                            }
                        })
                        .collect(),
                )
            })
            .collect()
    }

    #[test]
    fn the_box_is_the_thirty_bytes_of_the_standard() {
        assert_eq!(
            Cuvv::VERSION_1.bytes(),
            [
                0, 0, 0, 30, b'c', b'u', b'v', b'v', 0x00, 0x01, 0x00, 0x04, 0x00, 0x05, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
            ]
        );
        assert_eq!(
            Cuvv::of_body(&Cuvv::VERSION_1.bytes()[8..]),
            Some(Cuvv::VERSION_1)
        );
        assert_eq!(Cuvv::of_body(&[0, 9, 0, 4, 0]), None);
    }

    /// A film whose index lies before its data, of a track of HEVC and a track of sound: the
    /// entry of HEVC has the box after its own, every box around it is 30 bytes longer, every
    /// chunk of both tracks is 30 bytes further, and nothing else is changed.
    #[test]
    fn a_moov_before_its_data_grows_by_the_box_and_moves_every_chunk_by_it() {
        let sound = entry(b"mp4a", &[atom(b"esds", &[4; 30])]);
        let moov = parent(
            b"moov",
            &[
                atom(b"mvhd", &[6; 100]),
                trak(stsd_of(&[hevc_entry(b"hvc1")]), stco(&[5000, 9000]), &[]),
                trak(stsd_of(&[sound]), stco(&[7000, 12000, 4_000_000_000]), &[]),
                atom(b"udta", &[8; 11]),
            ],
        );
        let made = patched_moov(&moov, 4096).unwrap();
        assert_eq!(made.len(), moov.len() + 30);
        let (mut before, mut after) = (Vec::new(), Vec::new());
        leaves(&moov, 0..moov.len(), "", &mut before);
        leaves(&made, 0..made.len(), "", &mut after);
        let names = |leaves: &[(String, Vec<u8>)]| -> Vec<String> {
            leaves.iter().map(|(name, _)| name.clone()).collect()
        };
        assert_eq!(names(&before), names(&after));
        assert_eq!(
            offsets_of(&after),
            [vec![5030, 9030], vec![7030, 12030, 4_000_000_030]]
        );
        for ((name, was), (_, is)) in before.iter().zip(&after) {
            if name.ends_with("/stco") {
                continue;
            }
            if name == "/moov/trak/mdia/minf/stbl/stsd" && was != is {
                // The entry of HEVC: as it was, then the box, and 30 more in its size.
                let (old, new) = (&was[8..], &is[8..]);
                assert_eq!(be32(new, 0).unwrap(), be32(old, 0).unwrap() + 30);
                assert_eq!(new[4..old.len()], old[4..]);
                assert_eq!(new[old.len()..], Cuvv::VERSION_1.bytes());
                assert_eq!(was[..8], is[..8]);
                continue;
            }
            assert_eq!(was, is, "{name}");
        }
        // What the file says now.
        let entries = hevc_entries(&made).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(cuvv_of(&made, &entries[0].1), Some(Cuvv::VERSION_1));
        assert_eq!(cuvv_of(&moov, &hevc_entries(&moov).unwrap()[0].1), None);
    }

    #[test]
    fn a_moov_after_its_data_grows_and_moves_no_chunk() {
        let moov = parent(
            b"moov",
            &[trak(
                stsd_of(&[hevc_entry(b"hev1")]),
                stco(&[48, 9000]),
                &[],
            )],
        );
        // The data lies before moov, which ends the file.
        let made = patched_moov(&moov, 20_000).unwrap();
        assert_eq!(made.len(), moov.len() + 30);
        let mut after = Vec::new();
        leaves(&made, 0..made.len(), "", &mut after);
        assert_eq!(offsets_of(&after), [vec![48, 9000]]);
    }

    /// An offset of 32 bits that the box would move past their most is written in 64, with
    /// its neighbours, and every chunk is moved by what moov grew by in the end: the box, and
    /// four bytes for each offset made wide.
    #[test]
    fn an_offset_that_would_pass_32_bits_becomes_one_of_64() {
        let moov = parent(
            b"moov",
            &[
                trak(
                    stsd_of(&[hevc_entry(b"hvc1")]),
                    stco(&[1000, u32::MAX - 10]),
                    &[],
                ),
                trak(
                    stsd_of(&[entry(b"mp4a", &[])]),
                    co64(&[2000, 5_000_000_000]),
                    &[],
                ),
            ],
        );
        let made = patched_moov(&moov, 500).unwrap();
        // 30 of the box, and 8 of two offsets made wide.
        assert_eq!(made.len(), moov.len() + 38);
        let mut after = Vec::new();
        leaves(&made, 0..made.len(), "", &mut after);
        assert_eq!(
            offsets_of(&after),
            [
                vec![1038, u64::from(u32::MAX) - 10 + 38],
                vec![2038, 5_000_000_038]
            ]
        );
        assert!(after.iter().all(|(name, _)| !name.ends_with("/stco")));
    }

    #[test]
    fn the_box_goes_after_the_boxes_of_the_entry_and_before_what_is_no_box() {
        // A sample entry of QuickTime may end in four bytes of 0.
        let mut ended = hevc_entry(b"hvc1");
        ended.extend_from_slice(&[0; 4]);
        let size = u32::try_from(ended.len()).unwrap();
        ended[..4].copy_from_slice(&size.to_be_bytes());
        let moov = parent(b"moov", &[trak(stsd_of(&[ended.clone()]), stco(&[9]), &[])]);
        let made = patched_moov(&moov, 0).unwrap();
        let entries = hevc_entries(&made).unwrap();
        let entry = &entries[0].1;
        let bytes = &made[entry.start..entry.end];
        assert_eq!(bytes.len(), ended.len() + 30);
        assert_eq!(
            bytes[bytes.len() - 34..bytes.len() - 4],
            Cuvv::VERSION_1.bytes()
        );
        assert_eq!(bytes[bytes.len() - 4..], [0; 4]);
        assert_eq!(bytes[4..ended.len() - 4], ended[4..ended.len() - 4]);
        assert_eq!(cuvv_of(&made, entry), Some(Cuvv::VERSION_1));
    }

    #[test]
    fn what_cannot_be_patched_is_refused() {
        let video = |entry: Vec<u8>| trak(stsd_of(&[entry]), stco(&[9]), &[]);
        // No HEVC.
        let avc = parent(b"moov", &[video(entry(b"avc1", &[atom(b"avcC", &[1; 8])]))]);
        assert!(matches!(patched_moov(&avc, 0), Err(BoxError::NoHevc)));
        // Said already.
        let moov = parent(b"moov", &[video(hevc_entry(b"hvc1"))]);
        let once = patched_moov(&moov, 0).unwrap();
        assert!(matches!(patched_moov(&once, 0), Err(BoxError::Already)));
        // In fragments.
        let fragments = parent(
            b"moov",
            &[video(hevc_entry(b"hvc1")), atom(b"mvex", &[0; 8])],
        );
        assert!(matches!(
            patched_moov(&fragments, 0),
            Err(BoxError::Unsupported(_))
        ));
        // Not a moov, more than one box, a box that passes its parent.
        let other = atom(b"free", &[0; 8]);
        assert!(matches!(
            patched_moov(&other, 0),
            Err(BoxError::Malformed(_))
        ));
        let two = [moov.clone(), moov.clone()].concat();
        assert!(matches!(patched_moov(&two, 0), Err(BoxError::Malformed(_))));
        let mut cut = moov.clone();
        cut.truncate(moov.len() - 3);
        assert!(matches!(patched_moov(&cut, 0), Err(BoxError::Malformed(_))));
        // A chunk offset box that says more offsets than it has.
        let mut lying = stco(&[9]);
        lying[15] = 2;
        let lying = parent(
            b"moov",
            &[trak(stsd_of(&[hevc_entry(b"hvc1")]), lying, &[])],
        );
        assert!(matches!(
            patched_moov(&lying, 0),
            Err(BoxError::Malformed(_))
        ));
    }

    /// A whole file, its index before its data: after it is patched every chunk offset still
    /// leads to the bytes that it led to, and the file is 30 bytes longer.
    #[test]
    fn a_file_is_patched_in_place_and_its_chunks_are_where_its_index_says() {
        let ftyp = atom(b"ftyp", b"isom\x00\x00\x02\x00isomiso2mp41");
        let chunks: Vec<Vec<u8>> = (0..5u8)
            .map(|at| vec![at + 1; 1000 + usize::from(at) * 777])
            .collect();
        let build = |offsets: &[u32]| {
            parent(
                b"moov",
                &[
                    atom(b"mvhd", &[6; 100]),
                    trak(stsd_of(&[hevc_entry(b"hvc1")]), stco(&offsets[..3]), &[]),
                    trak(stsd_of(&[entry(b"mp4a", &[])]), stco(&offsets[3..]), &[]),
                ],
            )
        };
        // Where the chunks lie: after ftyp, moov, a free box and the header of mdat.
        let free = atom(b"free", &[0; 8]);
        let length = build(&[0; 5]).len();
        let first = ftyp.len() + length + free.len() + 8;
        let mut offsets = Vec::new();
        let mut at = first;
        for chunk in &chunks {
            offsets.push(u32::try_from(at).unwrap());
            at += chunk.len();
        }
        let moov = build(&offsets);
        assert_eq!(moov.len(), length);
        let mdat = atom(b"mdat", &chunks.concat());
        let whole = [ftyp.clone(), moov, free, mdat].concat();

        let mut file = Cursor::new(whole.clone());
        assert_eq!(said(&mut file).unwrap(), None);
        assert_eq!(patch(&mut file).unwrap(), 30);
        let patched = file.into_inner();
        assert_eq!(patched.len(), whole.len() + 30);
        // What lies before moov is as it was, and what lay after it is 30 bytes further.
        assert_eq!(patched[..ftyp.len()], whole[..ftyp.len()]);
        assert_eq!(
            patched[ftyp.len() + length + 30..],
            whole[ftyp.len() + length..]
        );
        let mut file = Cursor::new(patched.clone());
        assert_eq!(said(&mut file).unwrap(), Some(Cuvv::VERSION_1));
        let (top, moov) = read_moov(&mut file).unwrap();
        assert_eq!(top.end - top.start, (length + 30) as u64);
        let mut leaves_now = Vec::new();
        leaves(&moov, 0..moov.len(), "", &mut leaves_now);
        let now: Vec<u64> = offsets_of(&leaves_now).concat();
        assert_eq!(now.len(), 5);
        for (offset, chunk) in now.iter().zip(&chunks) {
            let at = usize::try_from(*offset).unwrap();
            assert_eq!(patched[at..at + chunk.len()], chunk[..]);
        }
        // The boxes of the file still follow one another to its end.
        let kinds: Vec<[u8; 4]> = top_level(&mut file)
            .unwrap()
            .iter()
            .map(|top| top.kind)
            .collect();
        assert_eq!(kinds, [*b"ftyp", *b"moov", *b"free", *b"mdat"]);
        // A second time it is refused, and the file is as it was left.
        let mut file = Cursor::new(patched.clone());
        assert!(matches!(patch(&mut file), Err(BoxError::Already)));
        assert_eq!(file.into_inner(), patched);
    }

    /// A file whose index ends it: the index is written again where it was, 30 bytes longer,
    /// and its data, which lies before it, is not touched.
    #[test]
    fn a_file_whose_index_ends_it_keeps_its_data_where_it_is() {
        let ftyp = atom(b"ftyp", b"qt  \x00\x00\x02\x00qt  ");
        let data = vec![0xABu8; 3000];
        let mdat = atom(b"mdat", &data);
        let first = u32::try_from(ftyp.len() + 8).unwrap();
        let moov = parent(
            b"moov",
            &[trak(
                stsd_of(&[hevc_entry(b"hvc1")]),
                stco(&[first, first + 1500]),
                &[],
            )],
        );
        let whole = [ftyp, mdat, moov.clone()].concat();
        let mut file = Cursor::new(whole.clone());
        assert_eq!(patch(&mut file).unwrap(), 30);
        let patched = file.into_inner();
        let kept = whole.len() - moov.len();
        assert_eq!(patched[..kept], whole[..kept]);
        assert_eq!(
            patched[kept..],
            patched_moov(&moov, whole.len() as u64).unwrap()[..]
        );
        let mut after = Vec::new();
        leaves(&patched[kept..], 0..moov.len() + 30, "", &mut after);
        assert_eq!(
            offsets_of(&after),
            [vec![u64::from(first), u64::from(first) + 1500]]
        );
    }

    #[test]
    fn a_file_that_is_not_of_boxes_or_has_no_one_moov_is_refused_and_left_as_it_is() {
        for bytes in [
            Vec::new(),
            vec![1, 2, 3],
            atom(b"ftyp", b"isom"),
            [
                atom(b"ftyp", b"isom"),
                vec![0, 0, 0, 99, b'm', b'd', b'a', b't'],
            ]
            .concat(),
            [
                parent(b"moov", &[atom(b"mvhd", &[0; 4])]),
                parent(b"moov", &[atom(b"mvhd", &[0; 4])]),
            ]
            .concat(),
            [
                parent(b"moov", &[atom(b"mvhd", &[0; 4])]),
                atom(b"moof", &[0; 4]),
            ]
            .concat(),
        ] {
            let mut file = Cursor::new(bytes.clone());
            assert!(patch(&mut file).is_err(), "{bytes:?}");
            assert_eq!(file.into_inner(), bytes);
        }
    }

    /// A box may say its size in 64 bits, or that it runs to the end of the file.
    #[test]
    fn the_boxes_of_a_file_are_read_by_sizes_of_32_and_of_64_bits_and_to_its_end() {
        let ftyp = atom(b"ftyp", b"isom");
        let mut wide = vec![0, 0, 0, 1, b'f', b'r', b'e', b'e'];
        wide.extend_from_slice(&24u64.to_be_bytes());
        wide.extend_from_slice(&[7; 8]);
        let last = vec![0, 0, 0, 0, b'm', b'd', b'a', b't', 1, 2, 3];
        let whole = [ftyp.clone(), wide.clone(), last.clone()].concat();
        let found = top_level(&mut Cursor::new(whole.clone())).unwrap();
        let ends: Vec<(u64, u64)> = found.iter().map(|top| (top.start, top.end)).collect();
        assert_eq!(ends, [(0, 12), (12, 36), (36, 47)]);
        // Within bytes too.
        let found = atoms(&whole, 0..whole.len()).unwrap();
        assert_eq!(
            found
                .iter()
                .map(|atom| (atom.start, atom.body, atom.end))
                .collect::<Vec<_>>(),
            [(0, 8, 12), (12, 28, 36), (36, 44, 47)]
        );
    }
}
