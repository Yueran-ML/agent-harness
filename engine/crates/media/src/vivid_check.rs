//! What a finished file says of HDR Vivid, read without libav: the `cuvv` box of its track of
//! HEVC ([`crate::cuvv`]) and the dynamic metadata that each of its frames carries in an SEI
//! ([`crate::hevc_sei`], [`crate::vivid`]). An export reads its own file back with it before
//! it gives the file its name, and the tests hold the writers to it.
//!
//! - [`check_movie`] reads a file of MP4 or `QuickTime`: the sample entry of its first track
//!   of HEVC, where each sample lies (`stsz`, `stsc`, `stco` or `co64`), when each is shown
//!   (`stts`, `ctts`), and of each sample the NAL units before its first slice, which are all
//!   that is read of it.
//! - [`check_stream`] reads a stream of Annex B (an `.hevc` or `.h265`), parted into its
//!   access units; such a stream does not say when each is shown.
//! - [`Report::faults`] says what is wrong with what was found: a frame without the metadata,
//!   or with it twice, or with metadata that cannot be read, and a file without the box.
//!
//! It reads by the syntax that the writers write by, so it is no proof against a reading of
//! the standard that both share. The reader of FFmpeg is the other check: `ffprobe -show_frames`
//! prints the side data "HDR Dynamic Metadata CUVA 005.1 2021 (Vivid)" of each frame, field by
//! field, and each [`Frame`] here holds the same fields as their codes.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::cuvv::{self, be32, Atom, BoxError, Cuvv};
use crate::hevc_sei::{self, Unit};
use crate::vivid::{Metadata, VividError};

/// A frame of the stream, as it is coded: an access unit, or a sample of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Its place in the stream, in the order that it is decoded in, from 0.
    pub sample: usize,
    /// Its place among the frames in the order that they are shown in, from 0, where the file
    /// says when its samples are shown; none of a stream of Annex B.
    pub presentation: Option<usize>,
    /// The metadata of HDR Vivid, of version 1.0, that it carries: each as it is read, or why
    /// it cannot be. A frame of HDR Vivid carries one.
    pub metadata: Vec<Result<Metadata, VividError>>,
}

/// What a file says of HDR Vivid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The type of the sample entry of its track of HEVC (`hvc1` or `hev1`); none of a stream
    /// of Annex B, which has no such entry.
    pub entry: Option<[u8; 4]>,
    /// What its `cuvv` box says; none where it has no such box.
    pub cuvv: Option<Cuvv>,
    /// Its frames, in the order that they are decoded in.
    pub frames: Vec<Frame>,
}

impl Report {
    /// The frames in the order that they are shown in: that of the file where it says it,
    /// else as they are decoded.
    #[must_use]
    pub fn shown(&self) -> Vec<&Frame> {
        let mut frames: Vec<&Frame> = self.frames.iter().collect();
        frames.sort_by_key(|frame| frame.presentation.unwrap_or(frame.sample));
        frames
    }

    /// What is wrong with it, as a film of HDR Vivid of `frames` frames (where that is known):
    /// nothing, of a film whose every frame carries its metadata once and whose track says so.
    /// No more than the first few frames that are wrong are named, with how many there are.
    #[must_use]
    pub fn faults(&self, frames: Option<usize>) -> Vec<String> {
        let mut faults = Vec::new();
        if self.entry.is_some() {
            match self.cuvv {
                None => faults.push("the track of HEVC has no cuvv box".to_owned()),
                Some(said) if said != Cuvv::VERSION_1 => faults.push(format!(
                    "the cuvv box says version map {:#06x}, provider {:#06x} and code {:#06x}",
                    said.version_map, said.provider_code, said.oriented_code
                )),
                Some(_) => {}
            }
        }
        if let Some(frames) = frames.filter(|frames| *frames != self.frames.len()) {
            faults.push(format!(
                "the stream has {} frames, not {frames}",
                self.frames.len()
            ));
        }
        let wrong: Vec<String> = self
            .frames
            .iter()
            .filter_map(|frame| match frame.metadata.as_slice() {
                [Ok(_)] => None,
                [] => Some(format!("frame {} carries no metadata", frame.sample)),
                [Err(error)] => Some(format!("frame {}: {error}", frame.sample)),
                several => Some(format!(
                    "frame {} carries the metadata {} times",
                    frame.sample,
                    several.len()
                )),
            })
            .collect();
        if wrong.len() > 5 {
            faults.push(format!(
                "{} frames are wrong, the first of them: {}",
                wrong.len(),
                wrong[..5].join("; ")
            ));
        } else {
            faults.extend(wrong);
        }
        faults
    }
}

fn malformed(why: impl Into<String>) -> BoxError {
    BoxError::Malformed(why.into())
}

/// The fields of a box of the sample table after its version and flags: its count, and the
/// bytes of its `count` entries of `width` bytes, which begin `skip` bytes after the count.
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "the type of a box is written as a byte string, such as b\"moov\""
)]
fn table<'a>(
    moov: &'a [u8],
    tables: &[Atom],
    kind: &[u8; 4],
    skip: usize,
    width: usize,
) -> Result<Option<(usize, &'a [u8])>, BoxError> {
    let Some(atom) = cuvv::find(tables, kind) else {
        return Ok(None);
    };
    let name = String::from_utf8_lossy(kind).into_owned();
    let body = &moov[atom.body..atom.end];
    let count = be32(body, 4 + skip).ok_or_else(|| malformed(format!("a short {name} box")))?;
    let count = count as usize;
    let first = 8 + skip;
    let entries = count
        .checked_mul(width)
        .and_then(|length| body.get(first..first + length))
        .ok_or_else(|| malformed(format!("a {name} box shorter than its entries")))?;
    Ok(Some((count, entries)))
}

/// The words of 32 bits of `bytes`.
fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|four| u32::from_be_bytes(*four))
        .collect()
}

/// Where each sample of a track lies in the file, and how long it is, of the boxes of its
/// sample table.
fn places(moov: &[u8], tables: &[Atom]) -> Result<Vec<(u64, usize)>, BoxError> {
    // stsz: one size of every sample, or a size of each.
    let stsz = cuvv::find(tables, b"stsz").ok_or_else(|| malformed("a track without stsz"))?;
    let body = &moov[stsz.body..stsz.end];
    let every = be32(body, 4).ok_or_else(|| malformed("a short stsz box"))?;
    let sizes: Vec<u32> = if every == 0 {
        let (_, entries) =
            table(moov, tables, b"stsz", 4, 4)?.ok_or_else(|| malformed("a track without stsz"))?;
        words(entries)
    } else {
        let count = be32(body, 8).ok_or_else(|| malformed("a short stsz box"))?;
        vec![every; count as usize]
    };
    // stco or co64: where each chunk begins.
    let chunks: Vec<u64> = if let Some((_, entries)) = table(moov, tables, b"stco", 0, 4)? {
        words(entries).into_iter().map(u64::from).collect()
    } else if let Some((_, entries)) = table(moov, tables, b"co64", 0, 8)? {
        let halves = words(entries);
        halves
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| (u64::from(pair[0]) << 32) | u64::from(pair[1]))
            .collect()
    } else {
        return Err(malformed("a track without chunk offsets"));
    };
    // stsc: from which chunk on how many samples a chunk holds.
    let (_, entries) =
        table(moov, tables, b"stsc", 0, 12)?.ok_or_else(|| malformed("a track without stsc"))?;
    let runs: Vec<(usize, usize)> = words(entries)
        .as_chunks::<3>()
        .0
        .iter()
        .map(|run| (run[0] as usize, run[1] as usize))
        .collect();
    let mut found = Vec::with_capacity(sizes.len());
    let mut run = 0;
    for (index, offset) in chunks.iter().enumerate() {
        let chunk = index + 1;
        while runs.get(run + 1).is_some_and(|next| next.0 <= chunk) {
            run += 1;
        }
        let per = runs
            .get(run)
            .filter(|run| run.0 <= chunk)
            .map_or(0, |run| run.1);
        let mut at = *offset;
        for _ in 0..per {
            let Some(size) = sizes.get(found.len()) else {
                break;
            };
            found.push((at, *size as usize));
            at += u64::from(*size);
        }
    }
    if found.len() != sizes.len() {
        return Err(malformed(format!(
            "the chunks of the track hold {} samples, and it has {}",
            found.len(),
            sizes.len()
        )));
    }
    Ok(found)
}

/// The place of each of `count` samples among them in the order that they are shown in: by
/// the time that each is decoded at (`stts`) and how long after it is shown (`ctts`). Samples
/// that `stts` does not time are a tick apart, and those that `ctts` does not name are shown
/// when they are decoded.
fn shown_order(moov: &[u8], tables: &[Atom], count: usize) -> Result<Vec<usize>, BoxError> {
    let mut decoded = Vec::with_capacity(count);
    let mut time = 0i64;
    if let Some((_, entries)) = table(moov, tables, b"stts", 0, 8)? {
        for run in words(entries).as_chunks::<2>().0 {
            for _ in 0..run[0] {
                if decoded.len() == count {
                    break;
                }
                decoded.push(time);
                time += i64::from(run[1]);
            }
        }
    }
    while decoded.len() < count {
        decoded.push(time);
        time += 1;
    }
    let mut shown = decoded;
    if let Some((_, entries)) = table(moov, tables, b"ctts", 0, 8)? {
        let mut sample = 0;
        for run in words(entries).as_chunks::<2>().0 {
            // Read as signed whatever the version of the box says, as libavformat reads it.
            let offset = i64::from(i32::from_be_bytes(run[1].to_be_bytes()));
            for _ in 0..run[0] {
                let Some(time) = shown.get_mut(sample) else {
                    break;
                };
                *time += offset;
                sample += 1;
            }
        }
    }
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_key(|sample| shown[*sample]);
    let mut place = vec![0; count];
    for (rank, sample) in order.into_iter().enumerate() {
        place[sample] = rank;
    }
    Ok(place)
}

/// Read the bytes of a sample at `offset` of the file up to its byte `upto`, after those that
/// `have` holds already.
fn fill<F: Read + Seek>(
    file: &mut F,
    offset: u64,
    have: &mut Vec<u8>,
    upto: usize,
) -> Result<(), BoxError> {
    if have.len() >= upto {
        return Ok(());
    }
    let from = have.len();
    have.resize(upto, 0);
    file.seek(SeekFrom::Start(offset + from as u64))?;
    file.read_exact(&mut have[from..])?;
    Ok(())
}

/// The metadata of HDR Vivid of the sample of `size` bytes at `offset` of the file, its NAL
/// units behind lengths of `length_size` bytes: of the prefix SEIs before its first slice.
/// Nothing of the slices is read.
fn sample_metadata<F: Read + Seek>(
    file: &mut F,
    (offset, size): (u64, usize),
    length_size: usize,
) -> Result<Vec<Result<Metadata, VividError>>, BoxError> {
    let mut have = Vec::new();
    fill(file, offset, &mut have, size.min(4096))?;
    let mut found = Vec::new();
    let mut at = 0;
    while at + length_size + 2 <= size {
        fill(file, offset, &mut have, at + length_size + 2)?;
        let length = have[at..at + length_size]
            .iter()
            .fold(0usize, |sum, byte| (sum << 8) | usize::from(*byte));
        let begin = at + length_size;
        let end = begin
            .checked_add(length)
            .filter(|end| length >= 2 && *end <= size)
            .ok_or_else(|| malformed("a NAL unit that does not end in its sample"))?;
        let kind = hevc_sei::nal_type(have[begin]);
        if hevc_sei::is_slice(kind) {
            break;
        }
        if kind == hevc_sei::PREFIX_SEI {
            fill(file, offset, &mut have, end)?;
            let unit = Unit {
                start: at,
                nal: begin..end,
            };
            found.extend(hevc_sei::vivid_of(&have, std::slice::from_ref(&unit)));
        }
        at = end;
    }
    Ok(found)
}

/// What a file of MP4 or `QuickTime` says of HDR Vivid: of its first track of HEVC.
///
/// # Errors
/// The file is not of boxes, has no track of HEVC, or its sample table does not lead to its
/// samples; or it cannot be read.
pub fn check_movie<F: Read + Seek>(file: &mut F) -> Result<Report, BoxError> {
    check_reporting(file, |_, _| Ok(()))
}

/// Check a movie, reporting sample counts and allowing cancellation.
///
/// # Errors
/// As for [`check_movie`], or the callback interrupted the read.
pub fn check_reporting<F: Read + Seek>(
    file: &mut F,
    mut progress: impl FnMut(u64, u64) -> std::io::Result<()>,
) -> Result<Report, BoxError> {
    let (_, moov) = cuvv::read_moov(file)?;
    let entries = cuvv::hevc_entries(&moov)?;
    let (tables, entry) = entries.first().ok_or(BoxError::NoHevc)?;
    // hvcC: the bytes of the length of each NAL unit, less one, in the low bits of its 22nd
    // byte.
    let fields = entry.start + cuvv::VISUAL_ENTRY;
    if fields > entry.end {
        return Err(malformed("a sample entry of HEVC shorter than its fields"));
    }
    let (held, _) = cuvv::leading_atoms(&moov, fields..entry.end);
    let length_size = cuvv::find(&held, b"hvcC")
        .filter(|hvcc| hvcc.body + 22 <= hvcc.end)
        .and_then(|hvcc| moov.get(hvcc.body + 21))
        .map(|byte| usize::from(byte & 3) + 1)
        .ok_or_else(|| malformed("a sample entry of HEVC without its hvcC"))?;
    let places = places(&moov, tables)?;
    let shown = shown_order(&moov, tables, places.len())?;
    let mut frames = Vec::with_capacity(places.len());
    for (sample, place) in places.iter().enumerate() {
        progress(sample as u64, places.len() as u64)?;
        let metadata = sample_metadata(file, *place, length_size).map_err(|error| match error {
            BoxError::Malformed(why) => malformed(format!("sample {sample}: {why}")),
            other => other,
        })?;
        frames.push(Frame {
            sample,
            presentation: Some(shown[sample]),
            metadata,
        });
    }
    progress(places.len() as u64, places.len() as u64)?;
    Ok(Report {
        entry: Some(entry.kind),
        cuvv: cuvv::cuvv_of(&moov, entry),
        frames,
    })
}

/// What a stream of HEVC of Annex B says of HDR Vivid: of each of its access units.
///
/// # Errors
/// The bytes are no stream of Annex B.
pub fn check_stream(stream: &[u8]) -> Result<Report, BoxError> {
    let (framing, units) = hevc_sei::units(stream).map_err(|error| malformed(error.to_string()))?;
    if framing != hevc_sei::Framing::AnnexB {
        return Err(malformed("a stream of HEVC is read as Annex B"));
    }
    let frames = hevc_sei::access_units(stream, &units)
        .iter()
        .enumerate()
        .map(|(sample, picture)| Frame {
            sample,
            presentation: None,
            metadata: hevc_sei::vivid_of(stream, picture),
        })
        .collect();
    Ok(Report {
        entry: None,
        cuvv: None,
        frames,
    })
}

/// What the file at `path` says of HDR Vivid: a stream of Annex B where it begins with a start
/// code, read whole into memory; else a file of MP4 or `QuickTime`.
///
/// # Errors
/// As [`check_movie`] and [`check_stream`]; or the file cannot be opened or read.
pub fn check_file(path: &Path) -> Result<Report, BoxError> {
    let mut file = std::io::BufReader::new(std::fs::File::open(path)?);
    let mut head = [0u8; 4];
    let read = file.read(&mut head)?;
    let head = &head[..read];
    if head.starts_with(&[0, 0, 1]) || head.starts_with(&[0, 0, 0, 1]) {
        let mut stream = Vec::new();
        file.seek(SeekFrom::Start(0))?;
        file.read_to_end(&mut stream)?;
        check_stream(&stream)
    } else {
        check_movie(&mut file)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::cuvv::tests::{atom, entry, hevc_entry, parent, stco, stsd_of, trak};
    use crate::vivid::Statistics;

    fn metadata(average: u16) -> Metadata {
        Metadata::of_statistics(Statistics {
            minimum: 1,
            average,
            variance: 3,
            maximum: 4000,
        })
    }

    /// A box of the sample table: its version and flags of 0, then `words`.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "the type of a box is written as a byte string, such as b\"moov\""
    )]
    fn table_of(kind: &[u8; 4], words: &[u32]) -> Vec<u8> {
        let mut body = vec![0u8; 4];
        for word in words {
            body.extend_from_slice(&word.to_be_bytes());
        }
        atom(kind, &body)
    }

    /// A sample: its NAL units, each behind a length of four bytes.
    fn sample(nals: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for nal in nals {
            bytes.extend_from_slice(&u32::try_from(nal.len()).unwrap().to_be_bytes());
            bytes.extend_from_slice(nal);
        }
        bytes
    }

    /// A slice of 3000 bytes, longer than what is read of a sample at first.
    fn slice() -> Vec<u8> {
        let mut nal = vec![1 << 1, 1, 0x80];
        nal.resize(3000, 0x55);
        nal
    }

    /// A film of `samples`, two to a chunk, shown `later` ticks after each is decoded (a tick
    /// a frame), its index before its data, with a track of sound before its track of HEVC.
    fn movie(samples: &[Vec<u8>], later: &[i32]) -> Vec<u8> {
        let ftyp = atom(b"ftyp", b"isom\x00\x00\x02\x00isomiso2mp41");
        let count = u32::try_from(samples.len()).unwrap();
        let mut stsz = vec![0, count];
        stsz.extend(
            samples
                .iter()
                .map(|each| u32::try_from(each.len()).unwrap()),
        );
        let mut ctts = vec![count];
        for offset in later {
            ctts.extend_from_slice(&[1, u32::from_be_bytes(offset.to_be_bytes())]);
        }
        let build = |chunks: &[u32]| {
            parent(
                b"moov",
                &[
                    atom(b"mvhd", &[6; 100]),
                    trak(stsd_of(&[entry(b"mp4a", &[])]), stco(&[1]), &[]),
                    trak(
                        stsd_of(&[hevc_entry(b"hvc1")]),
                        stco(chunks),
                        &[
                            table_of(b"stts", &[1, count, 1]),
                            table_of(b"ctts", &ctts),
                            table_of(b"stsc", &[1, 1, 2, 1]),
                            table_of(b"stsz", &stsz),
                        ],
                    ),
                ],
            )
        };
        let chunk_count = samples.len().div_ceil(2);
        let length = build(&vec![0; chunk_count]).len();
        let mut chunks = Vec::new();
        let mut at = ftyp.len() + length + 8;
        for pair in samples.chunks(2) {
            chunks.push(u32::try_from(at).unwrap());
            at += pair.iter().map(Vec::len).sum::<usize>();
        }
        let mdat = atom(b"mdat", &samples.concat());
        [ftyp, build(&chunks), mdat].concat()
    }

    /// Four frames decoded as I P B B, so shown as the first, the fourth, the second and the
    /// third: each sample carries the metadata of the frame that it is shown as.
    fn film() -> Vec<u8> {
        let sei = |average: u16| hevc_sei::vivid_nal(&metadata(average), [1 << 1, 1]).unwrap();
        let other = hevc_sei::sei_nal(137, &[9; 24], [1 << 1, 1]);
        let samples = vec![
            sample(&[other, sei(100), slice()]),
            sample(&[sei(103), slice()]),
            sample(&[sei(101), slice()]),
            sample(&[sei(102), slice(), slice()]),
        ];
        // Decoded at 0, 1, 2, 3 and shown at 1, 4, 2, 3: each later by this much.
        movie(&samples, &[1, 3, 0, 0])
    }

    /// What is read of a frame: its number, where it is shown, and its metadata.
    type Read = (usize, Option<usize>, Vec<Result<Metadata, VividError>>);

    #[test]
    fn a_film_is_read_frame_by_frame_with_the_order_that_its_frames_are_shown_in() {
        let mut bytes = film();
        // The film without the box: its frames are right and the box is missed.
        let report = check_movie(&mut Cursor::new(bytes.clone())).unwrap();
        assert_eq!(report.entry, Some(*b"hvc1"));
        assert_eq!(report.cuvv, None);
        assert_eq!(
            report.faults(Some(4)),
            ["the track of HEVC has no cuvv box"]
        );
        // With the box, which moves every sample: nothing is wrong.
        let mut file = Cursor::new(bytes);
        assert_eq!(cuvv::patch(&mut file).unwrap(), 30);
        bytes = file.into_inner();
        let report = check_movie(&mut Cursor::new(bytes)).unwrap();
        assert_eq!(report.cuvv, Some(Cuvv::VERSION_1));
        assert_eq!(report.faults(Some(4)), Vec::<String>::new());
        assert_eq!(report.faults(None), Vec::<String>::new());
        let read: Vec<Read> = report
            .frames
            .iter()
            .map(|frame| (frame.sample, frame.presentation, frame.metadata.clone()))
            .collect();
        assert_eq!(
            read,
            [
                (0, Some(0), vec![Ok(metadata(100))]),
                (1, Some(3), vec![Ok(metadata(103))]),
                (2, Some(1), vec![Ok(metadata(101))]),
                (3, Some(2), vec![Ok(metadata(102))]),
            ]
        );
        // As they are shown, the metadata is that of the frames in their order.
        let shown: Vec<u16> = report
            .shown()
            .iter()
            .map(|frame| frame.metadata[0].as_ref().unwrap().statistics.average)
            .collect();
        assert_eq!(shown, [100, 101, 102, 103]);
        assert_eq!(report.faults(Some(5)), ["the stream has 4 frames, not 5"]);
    }

    #[test]
    fn a_frame_without_its_metadata_or_with_it_twice_or_broken_is_named() {
        let sei = |average: u16| hevc_sei::vivid_nal(&metadata(average), [1 << 1, 1]).unwrap();
        // Metadata cut short: the payload of T.35 of HDR Vivid with its start code alone.
        let broken = hevc_sei::sei_nal(4, &[0x26, 0x00, 0x04, 0x00, 0x05, 0x01], [1 << 1, 1]);
        // HDR10+ is another's, and no fault.
        let plus = hevc_sei::sei_nal(4, &[0xB5, 0x00, 0x3C, 0x00, 0x01, 0x04], [1 << 1, 1]);
        let samples = vec![
            sample(&[sei(1), slice()]),
            sample(&[slice()]),
            sample(&[sei(2), sei(2), slice()]),
            sample(&[broken, slice()]),
            sample(&[plus, sei(3), slice()]),
        ];
        let mut file = Cursor::new(movie(&samples, &[0, 0, 0, 0, 0]));
        cuvv::patch(&mut file).unwrap();
        let report = check_movie(&mut file).unwrap();
        let faults = report.faults(Some(5));
        assert_eq!(faults.len(), 3, "{faults:?}");
        assert_eq!(faults[0], "frame 1 carries no metadata");
        assert_eq!(faults[1], "frame 2 carries the metadata 2 times");
        assert!(faults[2].starts_with("frame 3: "), "{faults:?}");
        // Many frames that are wrong are counted, and the first five named.
        let bare: Vec<Vec<u8>> = (0..8).map(|_| sample(&[slice()])).collect();
        let mut file = Cursor::new(movie(&bare, &[0; 8]));
        cuvv::patch(&mut file).unwrap();
        let faults = check_movie(&mut file).unwrap().faults(None);
        assert_eq!(faults.len(), 1);
        assert!(faults[0].starts_with("8 frames are wrong"), "{faults:?}");
    }

    #[test]
    fn a_stream_of_annex_b_is_read_by_its_access_units() {
        let sei = |average: u16| hevc_sei::vivid_nal(&metadata(average), [1 << 1, 1]).unwrap();
        let mut stream = Vec::new();
        for nal in [
            vec![33 << 1, 1, 0x01],
            sei(7),
            vec![19 << 1, 1, 0x80, 0xAA],
            sei(8),
            vec![1 << 1, 1, 0x80, 0xBB],
            vec![1 << 1, 1, 0x80, 0xCC],
        ] {
            stream.extend_from_slice(&[0, 0, 0, 1]);
            stream.extend_from_slice(&nal);
        }
        let report = check_stream(&stream).unwrap();
        assert_eq!((report.entry, report.cuvv), (None, None));
        let read: Vec<Vec<Result<Metadata, VividError>>> = report
            .frames
            .iter()
            .map(|frame| frame.metadata.clone())
            .collect();
        assert_eq!(
            read,
            [vec![Ok(metadata(7))], vec![Ok(metadata(8))], Vec::new()]
        );
        assert!(report
            .frames
            .iter()
            .all(|frame| frame.presentation.is_none()));
        // A stream has no box to miss: the frame without metadata is its one fault.
        assert_eq!(report.faults(None), ["frame 2 carries no metadata"]);
        assert!(check_stream(&[1, 2, 3]).is_err());
    }

    #[test]
    fn a_file_whose_sample_table_does_not_lead_to_its_samples_is_refused() {
        let good = film();
        assert!(check_movie(&mut Cursor::new(good.clone())).is_ok());
        // Cut in the middle of its data: a sample cannot be read.
        let cut = &good[..good.len() - 4000];
        let mut short = cut.to_vec();
        // Its mdat still says its old size, which the file no longer has.
        assert!(check_movie(&mut Cursor::new(short.clone())).is_err());
        short.clear();
        assert!(check_movie(&mut Cursor::new(short)).is_err());
        // A film without HEVC.
        let avc = [
            atom(b"ftyp", b"isom"),
            parent(
                b"moov",
                &[trak(stsd_of(&[entry(b"avc1", &[])]), stco(&[1]), &[])],
            ),
        ]
        .concat();
        assert!(matches!(
            check_movie(&mut Cursor::new(avc)),
            Err(BoxError::NoHevc)
        ));
    }
}
