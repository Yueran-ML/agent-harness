//! What a DNG holds of the corrections of its lens: the opcodes `WarpRectilinear` (distortion,
//! and lateral chromatic aberration where it has a plane for each colour) and
//! `FixVignetteRadial` of its lists `OpcodeList1`, `OpcodeList2` and `OpcodeList3` (tags 51008,
//! 51009, 51022), found in any of its directories (its first, those after it, and their
//! `SubIFDs`), as the DNG specification lays them out: a list is big-endian whatever the order
//! of the file, its count, then each opcode's id, the version of DNG, its flags, the bytes of
//! its parameters, and those.
//!
//! Of `OpcodeList3`, which is done to the picture after it is demosaiced, they are what the
//! picture that is drawn needs; one of the other lists is taken where the third has none. A
//! `GainMap` (opcode 9) is done to the mosaic before it is demosaiced, which the developing
//! does not do here: it is passed over, as every other opcode is.

use super::models::{VignetteRadial, Warp, WarpPlane};

/// What a DNG holds of the corrections of its lens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Embedded {
    pub warp: Option<Warp>,
    pub vignette: Option<VignetteRadial>,
}

impl Embedded {
    /// Whether it holds nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.warp.is_none() && self.vignette.is_none()
    }
}

/// The tags of the three lists of opcodes, the third first.
const LISTS: [u16; 3] = [51022, 51009, 51008];

/// The tag of the directories below a directory.
const SUB_IFDS: u16 = 330;

/// The most directories that are read of a file. Where as many wait to be read, what `SubIFDs`
/// names beyond them is passed over.
const MOST_DIRECTORIES: usize = 64;

/// The most entries of a directory that is read, as `LibRaw` has it: one that says more is passed
/// over.
const MOST_ENTRIES: u16 = 512;

/// A reader of the values of a TIFF, in its order of bytes.
struct Tiff<'a> {
    bytes: &'a [u8],
    little: bool,
}

impl Tiff<'_> {
    fn u16_at(&self, at: usize) -> Option<u16> {
        let two: [u8; 2] = self.bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little {
            u16::from_le_bytes(two)
        } else {
            u16::from_be_bytes(two)
        })
    }

    fn u32_at(&self, at: usize) -> Option<u32> {
        let four: [u8; 4] = self.bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.little {
            u32::from_le_bytes(four)
        } else {
            u32::from_be_bytes(four)
        })
    }
}

/// The bytes of each value of the lists of opcodes in the directories of the TIFF `bytes`, by
/// their tags; none where it is not a TIFF. Whatever the bytes, nothing panics, and no more is
/// kept than [`MOST_DIRECTORIES`] and [`MOST_ENTRIES`] let it be.
fn lists_of(bytes: &[u8]) -> Vec<(u16, &[u8])> {
    let little = match bytes.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        _ => return Vec::new(),
    };
    let tiff = Tiff { bytes, little };
    let mut found = Vec::new();
    let mut next: Vec<usize> = tiff.u32_at(4).map(|at| at as usize).into_iter().collect();
    let mut seen: Vec<usize> = Vec::new();
    while let Some(directory) = next.pop() {
        if directory == 0 || seen.contains(&directory) || seen.len() >= MOST_DIRECTORIES {
            continue;
        }
        seen.push(directory);
        let Some(count) = tiff
            .u16_at(directory)
            .filter(|count| *count <= MOST_ENTRIES)
        else {
            continue;
        };
        for index in 0..usize::from(count) {
            let entry = directory + 2 + index * 12;
            let (Some(tag), Some(kind), Some(many)) = (
                tiff.u16_at(entry),
                tiff.u16_at(entry + 2),
                tiff.u32_at(entry + 4),
            ) else {
                break;
            };
            let size = match kind {
                1 | 2 | 6 | 7 => 1_usize,
                3 | 8 => 2,
                4 | 9 | 11 | 13 => 4,
                5 | 10 | 12 => 8,
                _ => continue,
            };
            let Some(length) = (many as usize).checked_mul(size) else {
                continue;
            };
            let start = if length <= 4 {
                entry + 8
            } else {
                let Some(at) = tiff.u32_at(entry + 8) else {
                    continue;
                };
                at as usize
            };
            let Some(value) = start
                .checked_add(length)
                .and_then(|end| bytes.get(start..end))
            else {
                continue;
            };
            if LISTS.contains(&tag) {
                found.push((tag, value));
            } else if tag == SUB_IFDS && size == 4 {
                let reader = Tiff {
                    bytes: value,
                    little,
                };
                // Every entry may say that the same bytes are its pointers, so that the size of
                // the file does not bound how many they are together.
                let room = MOST_DIRECTORIES.saturating_sub(next.len());
                next.extend(
                    (0..many as usize)
                        .take(room)
                        .filter_map(|at| reader.u32_at(at * 4))
                        .map(|at| at as usize),
                );
            }
        }
        let after = directory + 2 + usize::from(count) * 12;
        if let Some(following) = tiff.u32_at(after) {
            next.push(following as usize);
        }
    }
    found
}

/// A big-endian word of `bytes` at `at`.
fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// A big-endian double of `bytes` at `at`, finite.
fn double(bytes: &[u8], at: usize) -> Option<f64> {
    let value = f64::from_be_bytes(bytes.get(at..at.checked_add(8)?)?.try_into().ok()?);
    value.is_finite().then_some(value)
}

/// The parameters of `WarpRectilinear`.
fn warp_of(parameters: &[u8]) -> Option<Warp> {
    let planes = word(parameters, 0)? as usize;
    if !(1..=4).contains(&planes) {
        return None;
    }
    let mut read = Vec::with_capacity(planes);
    for plane in 0..planes {
        let at = 4 + plane * 48;
        let term = |index: usize| double(parameters, at + index * 8);
        read.push(WarpPlane {
            radial: [term(0)?, term(1)?, term(2)?, term(3)?],
            tangential: [term(4)?, term(5)?],
        });
    }
    let at = 4 + planes * 48;
    Some(Warp {
        planes: read,
        center: (double(parameters, at)?, double(parameters, at + 8)?),
    })
}

/// The parameters of `FixVignetteRadial`.
fn vignette_of(parameters: &[u8]) -> Option<VignetteRadial> {
    let term = |index: usize| double(parameters, index * 8);
    Some(VignetteRadial {
        k: [term(0)?, term(1)?, term(2)?, term(3)?, term(4)?],
        center: (term(5)?, term(6)?),
    })
}

/// The opcodes of a list of opcodes, read.
fn opcodes_of(list: &[u8]) -> Embedded {
    let mut embedded = Embedded::default();
    let Some(count) = word(list, 0) else {
        return embedded;
    };
    let mut at = 4_usize;
    for _ in 0..count.min(256) {
        let (Some(id), Some(size)) = (word(list, at), word(list, at + 12)) else {
            break;
        };
        let start = at + 16;
        let Some(parameters) = start
            .checked_add(size as usize)
            .and_then(|end| list.get(start..end))
        else {
            break;
        };
        match id {
            1 if embedded.warp.is_none() => embedded.warp = warp_of(parameters),
            3 if embedded.vignette.is_none() => embedded.vignette = vignette_of(parameters),
            _ => {}
        }
        at = start + size as usize;
    }
    embedded
}

/// What the DNG of `bytes` holds of the corrections of its lens; nothing where it is not a TIFF
/// or holds none.
#[must_use]
pub fn embedded(bytes: &[u8]) -> Embedded {
    let lists = lists_of(bytes);
    let mut found = Embedded::default();
    for tag in LISTS {
        for (_, list) in lists.iter().filter(|(of, _)| *of == tag) {
            let read = opcodes_of(list);
            if found.warp.is_none() {
                found.warp = read.warp;
            }
            if found.vignette.is_none() {
                found.vignette = read.vignette;
            }
        }
    }
    found
}

/// What the DNG at `path` holds of the corrections of its lens; nothing where it cannot be read.
#[must_use]
pub fn embedded_of_file(path: &std::path::Path) -> Embedded {
    std::fs::read(path).map_or_else(|_| Embedded::default(), |bytes| embedded(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list of opcodes, big-endian: each its id and its parameters.
    fn list(opcodes: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut bytes = u32::try_from(opcodes.len())
            .expect("few")
            .to_be_bytes()
            .to_vec();
        for (id, parameters) in opcodes {
            bytes.extend_from_slice(&id.to_be_bytes());
            bytes.extend_from_slice(&0x0103_0000_u32.to_be_bytes());
            bytes.extend_from_slice(&1_u32.to_be_bytes());
            bytes.extend_from_slice(&u32::try_from(parameters.len()).expect("few").to_be_bytes());
            bytes.extend_from_slice(parameters);
        }
        bytes
    }

    fn doubles(values: &[f64]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect()
    }

    /// A little-endian TIFF whose first directory holds `OpcodeList3` of `opcodes` and points at
    /// a directory below it that holds nothing.
    fn dng(opcodes: &[u8]) -> Vec<u8> {
        let mut bytes = b"II*\0".to_vec();
        bytes.extend_from_slice(&8_u32.to_le_bytes());
        // Two entries: OpcodeList3 (UNDEFINED) and SubIFDs (LONG, one).
        let values = 8 + 2 + 24 + 4;
        let sub = u32::try_from(values + opcodes.len()).expect("small");
        bytes.extend_from_slice(&2_u16.to_le_bytes());
        for (tag, kind, count, value) in [
            (
                51022_u16,
                7_u16,
                u32::try_from(opcodes.len()).expect("small"),
                u32::try_from(values).expect("small"),
            ),
            (SUB_IFDS, 4, 1, sub),
        ] {
            bytes.extend_from_slice(&tag.to_le_bytes());
            bytes.extend_from_slice(&kind.to_le_bytes());
            bytes.extend_from_slice(&count.to_le_bytes());
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(opcodes);
        // The directory below: no entry, none after it.
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes
    }

    #[test]
    fn a_warp_and_a_vignette_of_opcode_list_3_are_read_and_a_gain_map_is_passed_over() {
        let mut warp = 3_u32.to_be_bytes().to_vec();
        for plane in 0..3 {
            let offset = f64::from(plane) * 0.25;
            warp.extend(doubles(&[1.0 + offset, -0.02, 0.003, 0.0, 0.0001, -0.0002]));
        }
        warp.extend(doubles(&[0.5, 0.48]));
        let vignette = doubles(&[0.2, -0.05, 0.01, 0.0, 0.0, 0.51, 0.5]);
        let opcodes = list(&[(9, vec![0; 20]), (1, warp), (3, vignette)]);
        let found = embedded(&dng(&opcodes));
        let warp = found.warp.expect("a warp");
        assert_eq!(warp.planes.len(), 3);
        assert_eq!(warp.planes[2].radial, [1.5, -0.02, 0.003, 0.0]);
        assert_eq!(warp.planes[0].tangential, [0.0001, -0.0002]);
        assert_eq!(warp.center, (0.5, 0.48));
        let vignette = found.vignette.expect("a vignette");
        assert_eq!(vignette.k, [0.2, -0.05, 0.01, 0.0, 0.0]);
        assert_eq!(vignette.center, (0.51, 0.5));
    }

    #[test]
    fn what_is_not_a_tiff_or_is_cut_short_holds_nothing() {
        assert_eq!(embedded(b"not a tiff"), Embedded::default());
        let opcodes = list(&[(1, 1_u32.to_be_bytes().to_vec())]);
        assert_eq!(embedded(&dng(&opcodes)), Embedded::default());
        let whole = dng(&list(&[(3, doubles(&[0.1; 7]))]));
        assert_eq!(embedded(&whole[..whole.len() / 2]), Embedded::default());
        assert_ne!(embedded(&whole), Embedded::default());
    }

    /// An entry of a little-endian directory: its tag, its kind, its count, and its value or
    /// where that is.
    fn entry(tag: u16, kind: u16, count: u32, value: u32) -> Vec<u8> {
        let mut bytes = tag.to_le_bytes().to_vec();
        bytes.extend_from_slice(&kind.to_le_bytes());
        bytes.extend_from_slice(&count.to_le_bytes());
        bytes.extend_from_slice(&value.to_le_bytes());
        bytes
    }

    /// A little-endian directory of `count` entries, which are `entries`, with none after it.
    fn directory(count: u16, entries: &[u8]) -> Vec<u8> {
        let mut bytes = count.to_le_bytes().to_vec();
        bytes.extend_from_slice(entries);
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes
    }

    /// A little-endian TIFF of `parts` one after another, the first of them its first directory,
    /// at its byte 8.
    fn tiff(parts: &[&[u8]]) -> Vec<u8> {
        let mut bytes = b"II*\0".to_vec();
        bytes.extend_from_slice(&8_u32.to_le_bytes());
        bytes.extend_from_slice(&parts.concat());
        bytes
    }

    /// A list of one opcode, a vignette, and how many bytes it is.
    fn vignette() -> (Vec<u8>, u32) {
        let opcodes = list(&[(3, doubles(&[0.1; 7]))]);
        let length = u32::try_from(opcodes.len()).expect("small");
        (opcodes, length)
    }

    #[test]
    fn a_directory_whose_65535_entries_each_point_over_the_whole_file_is_passed_over() {
        // Each entry says that all the words of the file are its pointers: 65,535 times 196,608
        // of them, which would take over 100 GB if they were kept, in a file of under a megabyte.
        let length = 8 + 2 + u32::from(u16::MAX) * 12 + 4;
        let words = length / 4;
        let entries = entry(SUB_IFDS, 4, words, 0).repeat(usize::from(u16::MAX));
        let file = tiff(&[&directory(u16::MAX, &entries)]);
        assert_eq!((file.len(), words), (786_434, 196_608));
        assert_eq!(embedded(&file), Embedded::default());
    }

    #[test]
    fn a_directory_of_512_entries_is_read_and_one_of_more_is_passed_over() {
        let (opcodes, length) = vignette();
        let read = |count: u16| {
            // The last entry is OpcodeList3, its list after the directory; each of those before
            // it is an ImageWidth of 1.
            let after = 8 + 2 + u32::from(count) * 12 + 4;
            let mut entries = entry(256, 4, 1, 1).repeat(usize::from(count) - 1);
            entries.extend_from_slice(&entry(51022, 7, length, after));
            embedded(&tiff(&[&directory(count, &entries), &opcodes]))
        };
        assert_ne!(read(512), Embedded::default());
        assert_eq!(read(513), Embedded::default());
    }

    #[test]
    fn of_the_directories_below_one_no_more_wait_than_are_read_of_a_file() {
        let (opcodes, length) = vignette();
        let read = |below: u32| {
            // The first directory points at `below` others: the last of them, which is read if it
            // waits, holds OpcodeList3, and those before it are one that holds nothing.
            let pointers = 8 + 2 + 12 + 4;
            let nothing = pointers + below * 4;
            let last = nothing + 2 + 4;
            let after = last + 2 + 12 + 4;
            let mut places = nothing.to_le_bytes().repeat(below as usize - 1);
            places.extend_from_slice(&last.to_le_bytes());
            embedded(&tiff(&[
                &directory(1, &entry(SUB_IFDS, 4, below, pointers)),
                &places,
                &directory(0, &[]),
                &directory(1, &entry(51022, 7, length, after)),
                &opcodes,
            ]))
        };
        assert_ne!(read(64), Embedded::default());
        assert_eq!(read(65), Embedded::default());
    }
}
