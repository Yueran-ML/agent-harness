//! How much of the EXIF of a file from outside may be made into values at once.
//!
//! `kamadak-exif` reads the entries of a TIFF structure as it opens it, and makes the value of
//! each only when it is asked for: one by one with `get_field`, which is bounded by the size of
//! the structure, or all at once with `fields()`. Every entry may say that its value is the whole
//! structure, so that `fields()` on a crafted file of a megabyte, of tens of thousands of such
//! entries, makes tens of gigabytes of values. So `fields()` is called only on EXIF that is
//! [`bounded`]: of at most [`MOST_ENTRIES`] entries, whose values take together at most twice the
//! bytes of the structure and [`SLACK`] more (the values of a photo lie side by side in it, each
//! once), of which at most [`MOST_ASCII`] are text (each piece of text is a value of its own).

use std::collections::HashSet;

/// The most entries of EXIF that are made into values together: a photo has a few hundred.
pub const MOST_ENTRIES: usize = 4096;

/// What the values of the entries may take beyond twice the bytes of the structure.
pub const SLACK: u64 = 1 << 20;

/// The most bytes of text (ASCII) of the values together: each NUL in them begins another piece,
/// which takes far more memory than its byte.
pub const MOST_ASCII: u64 = 1 << 20;

/// The tags of an entry that points to a directory of its own: of EXIF, of GPS and of
/// interoperability.
const POINTERS: [u16; 3] = [0x8769, 0x8825, 0xa005];

/// How many directories of the first chain `kamadak-exif` reads.
const MOST_CHAINED: usize = 8;

/// The type of text in a TIFF.
const ASCII: u16 = 2;

/// Whether all the entries of `read` may be made into values at once (`fields()`): see the head
/// of this module. Its directories are walked as `kamadak-exif` walks them, and further: those of
/// the first chain, and every directory that a pointer of EXIF, GPS or interoperability names in
/// any of them.
#[must_use]
pub fn bounded(read: &exif::Exif) -> bool {
    if read.fields().len() > MOST_ENTRIES {
        return false;
    }
    let data = read.buf();
    let most = (data.len() as u64).saturating_mul(2).saturating_add(SLACK);
    let mut walk = Walk {
        data,
        little: read.little_endian(),
        seen: HashSet::new(),
        bytes: 0,
        ascii: 0,
        children: vec![],
    };
    walk.all(most);
    walk.bytes <= most && walk.ascii <= MOST_ASCII
}

/// A walk over the directories of a TIFF structure, adding up the bytes of the values of their
/// entries.
struct Walk<'a> {
    data: &'a [u8],
    little: bool,
    /// The directories walked, by where they are.
    seen: HashSet<usize>,
    /// The bytes of the values so far.
    bytes: u64,
    /// The bytes of the values of text so far.
    ascii: u64,
    /// The directories that pointers name, still to be walked.
    children: Vec<usize>,
}

impl Walk<'_> {
    fn u16_at(&self, at: usize) -> Option<u16> {
        let bytes: [u8; 2] = self.data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    }

    fn u32_at(&self, at: usize) -> Option<u32> {
        let bytes: [u8; 4] = self.data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    }

    /// Every directory walked, until the values are more than `most` bytes or than
    /// [`MOST_ASCII`] of text, when it stops.
    fn all(&mut self, most: u64) {
        let over = |walk: &Walk<'_>| walk.bytes > most || walk.ascii > MOST_ASCII;
        let mut next = self.u32_at(4).filter(|at| *at != 0);
        let mut chained = 0;
        while let Some(at) = next {
            if chained == MOST_CHAINED || over(self) {
                break;
            }
            chained += 1;
            next = self.directory(at as usize);
        }
        while let Some(at) = self.children.pop() {
            if over(self) {
                break;
            }
            self.directory(at);
        }
    }

    /// The directory at `at` walked, once: the bytes of the values of its entries added up, and
    /// the directories that its pointers name kept to be walked. Where the next directory of its
    /// chain is, where it says one.
    fn directory(&mut self, at: usize) -> Option<u32> {
        if !self.seen.insert(at) {
            return None;
        }
        let count = usize::from(self.u16_at(at)?);
        for index in 0..count {
            let entry = at.checked_add(2 + index * 12)?;
            let (tag, kind, many) = (
                self.u16_at(entry)?,
                self.u16_at(entry + 2)?,
                self.u32_at(entry + 4)?,
            );
            let bytes = unit(kind).saturating_mul(u64::from(many));
            self.bytes = self.bytes.saturating_add(bytes);
            if kind == ASCII {
                self.ascii = self.ascii.saturating_add(bytes);
            }
            if POINTERS.contains(&tag) {
                if let Some(child) = self.u32_at(entry + 8) {
                    self.children.push(child as usize);
                }
            }
        }
        self.u32_at(at.checked_add(2 + count * 12)?)
            .filter(|next| *next != 0)
    }
}

/// The bytes of one value of the TIFF type `kind`, as `kamadak-exif` reads it: 0 of a type that
/// it does not read.
const fn unit(kind: u16) -> u64 {
    match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 => 8,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    //! No bound here is a guess: the files are made to be on either side of them.

    use super::{bounded, MOST_ENTRIES};

    /// A little-endian TIFF structure of `entries` entries in one directory, each of the type
    /// `kind` and `many` values at the start of the structure, padded to `length` bytes: tags
    /// from 0x2000 up, which point nowhere.
    fn tiff(entries: u16, kind: u16, many: u32, length: usize) -> Vec<u8> {
        let mut bytes = b"II*\0".to_vec();
        bytes.extend_from_slice(&8_u32.to_le_bytes());
        bytes.extend_from_slice(&entries.to_le_bytes());
        for index in 0..entries {
            bytes.extend_from_slice(&(0x2000 + index).to_le_bytes());
            bytes.extend_from_slice(&kind.to_le_bytes());
            bytes.extend_from_slice(&many.to_le_bytes());
            bytes.extend_from_slice(&0_u32.to_le_bytes());
        }
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.resize(bytes.len().max(length), 0);
        bytes
    }

    fn read(bytes: Vec<u8>) -> exif::Exif {
        exif::Reader::new().read_raw(bytes).unwrap()
    }

    #[test]
    fn entries_that_all_say_the_whole_file_are_not_made_into_values() {
        // 4000 entries, each the 4 KiB at the start of a file of 8 KiB as words: 16 MiB of
        // values, were they made (as a file of a megabyte makes tens of gigabytes so).
        let crafted = tiff(4000, 4, 1024, 8 * 1024);
        assert!(!bounded(&read(crafted.clone())));
        // And the EXIF of a raw file of a camera is not read from it at all.
        assert_eq!(super::super::raster::exif_of_raw(&crafted), None);
    }

    #[test]
    fn too_many_entries_or_too_much_text_are_not_made_into_values() {
        let entries = u16::try_from(MOST_ENTRIES + 1).unwrap();
        assert!(!bounded(&read(tiff(entries, 3, 1, 0))));
        // 2 MiB of text, each byte a NUL: a piece of text of its own.
        assert!(!bounded(&read(tiff(1, 2, 2 << 20, 2 << 20))));
    }

    #[test]
    fn the_exif_of_a_photo_is_made_into_values_as_before() {
        // A few entries whose values take far less than the file, as a photo's do.
        let photo = tiff(40, 3, 64, 64 * 1024);
        let exif = read(photo);
        assert!(bounded(&exif));
        assert_eq!(exif.fields().len(), 40);
        let entries = u16::try_from(MOST_ENTRIES).unwrap();
        assert!(bounded(&read(tiff(entries, 3, 1, 0))));
    }
}
