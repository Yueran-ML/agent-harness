//! Directories of TIFF written out (TIFF 6.0, section 2; Exif 2.32, section 4.6): what a TIFF
//! that an export writes holds of its picture, and the EXIF that a JPEG, a PNG and a TIFF hold,
//! which is a TIFF without a picture.
//!
//! A [`Tree`] is the main directory and the three that it points at, those of Exif, GPS and
//! interoperability; [`Tree::write`] lays them out one after another from a place in the file,
//! each followed by the values of its entries that do not fit in an entry, and gives the
//! pointers between them where they are. The entries of a directory are in the order of their
//! tags, as TIFF has them, and every directory and value starts on an even byte.

use exif::{Context, Field, Value};

/// The byte order of a file: little-endian (`II`) or big-endian (`MM`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Little,
    Big,
}

impl Order {
    /// The order whose mark the first two bytes of a TIFF are.
    #[must_use]
    pub fn of(little_endian: bool) -> Order {
        if little_endian {
            Order::Little
        } else {
            Order::Big
        }
    }

    /// The first 4 bytes of a TIFF of this order: its mark and 42.
    #[must_use]
    pub fn header(self) -> [u8; 4] {
        match self {
            Order::Little => *b"II*\0",
            Order::Big => *b"MM\0*",
        }
    }

    #[must_use]
    pub fn u16(self, value: u16) -> [u8; 2] {
        match self {
            Order::Little => value.to_le_bytes(),
            Order::Big => value.to_be_bytes(),
        }
    }

    #[must_use]
    pub fn u32(self, value: u32) -> [u8; 4] {
        match self {
            Order::Little => value.to_le_bytes(),
            Order::Big => value.to_be_bytes(),
        }
    }

    #[must_use]
    pub fn u64(self, value: u64) -> [u8; 8] {
        match self {
            Order::Little => value.to_le_bytes(),
            Order::Big => value.to_be_bytes(),
        }
    }
}

/// The types of the values of entries (TIFF 6.0, section 2; Exif 2.32, 4.6.2).
pub mod kind {
    pub const BYTE: u16 = 1;
    pub const ASCII: u16 = 2;
    pub const SHORT: u16 = 3;
    pub const LONG: u16 = 4;
    pub const RATIONAL: u16 = 5;
    pub const SBYTE: u16 = 6;
    pub const UNDEFINED: u16 = 7;
    pub const SSHORT: u16 = 8;
    pub const SLONG: u16 = 9;
    pub const SRATIONAL: u16 = 10;
    pub const FLOAT: u16 = 11;
    pub const DOUBLE: u16 = 12;
}

/// The tags that point at the directories of Exif, GPS and interoperability.
pub const EXIF_POINTER: u16 = 34665;
pub const GPS_POINTER: u16 = 34853;
pub const INTEROP_POINTER: u16 = 40965;

/// An entry of a directory: its tag, the type of its values, how many there are, and their
/// bytes, in the order of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub tag: u16,
    pub kind: u16,
    pub count: u32,
    pub data: Vec<u8>,
}

impl Entry {
    /// An entry of `values` of SHORT.
    #[must_use]
    pub fn shorts(order: Order, tag: u16, values: &[u16]) -> Entry {
        Entry {
            tag,
            kind: kind::SHORT,
            count: count(values.len()),
            data: values.iter().flat_map(|value| order.u16(*value)).collect(),
        }
    }

    /// An entry of `values` of LONG.
    #[must_use]
    pub fn longs(order: Order, tag: u16, values: &[u32]) -> Entry {
        Entry {
            tag,
            kind: kind::LONG,
            count: count(values.len()),
            data: values.iter().flat_map(|value| order.u32(*value)).collect(),
        }
    }

    /// An entry of `values` of RATIONAL, each a numerator and a denominator.
    #[must_use]
    pub fn rationals(order: Order, tag: u16, values: &[(u32, u32)]) -> Entry {
        Entry {
            tag,
            kind: kind::RATIONAL,
            count: count(values.len()),
            data: values
                .iter()
                .flat_map(|(num, denom)| [order.u32(*num), order.u32(*denom)])
                .flatten()
                .collect(),
        }
    }

    /// An entry of ASCII of `text`, ended by a NUL as TIFF has it. Text that is not ASCII is
    /// written in UTF-8, as most programs write it and read it; a NUL within it ends it there.
    #[must_use]
    pub fn ascii(tag: u16, text: &str) -> Entry {
        let mut data: Vec<u8> = text.bytes().take_while(|byte| *byte != 0).collect();
        data.push(0);
        Entry {
            tag,
            kind: kind::ASCII,
            count: count(data.len()),
            data,
        }
    }

    /// An entry of `bytes` of BYTE, or of UNDEFINED where `undefined`.
    #[must_use]
    pub fn bytes(tag: u16, bytes: &[u8], undefined: bool) -> Entry {
        Entry {
            tag,
            kind: if undefined {
                kind::UNDEFINED
            } else {
                kind::BYTE
            },
            count: count(bytes.len()),
            data: bytes.to_vec(),
        }
    }

    /// The entry of `field`, read from a file of any order, in `order`; none of a value of a
    /// type that the reader did not know.
    #[must_use]
    pub fn of(order: Order, field: &Field) -> Option<Entry> {
        let tag = field.tag.number();
        let entry = match &field.value {
            Value::Byte(bytes) => Entry::bytes(tag, bytes, false),
            Value::Undefined(bytes, _) => Entry::bytes(tag, bytes, true),
            Value::Ascii(texts) => {
                let data: Vec<u8> = texts
                    .iter()
                    .flat_map(|text| text.iter().copied().chain([0]))
                    .collect();
                Entry {
                    tag,
                    kind: kind::ASCII,
                    count: count(data.len()),
                    data,
                }
            }
            Value::Short(values) => Entry::shorts(order, tag, values),
            Value::Long(values) => Entry::longs(order, tag, values),
            Value::Rational(values) => Entry::rationals(
                order,
                tag,
                &values
                    .iter()
                    .map(|value| (value.num, value.denom))
                    .collect::<Vec<_>>(),
            ),
            Value::SByte(values) => Entry {
                tag,
                kind: kind::SBYTE,
                count: count(values.len()),
                data: values.iter().map(|value| value.to_ne_bytes()[0]).collect(),
            },
            Value::SShort(values) => Entry {
                tag,
                kind: kind::SSHORT,
                count: count(values.len()),
                data: values
                    .iter()
                    .flat_map(|value| order.u16(u16::from_ne_bytes(value.to_ne_bytes())))
                    .collect(),
            },
            Value::SLong(values) => Entry {
                tag,
                kind: kind::SLONG,
                count: count(values.len()),
                data: values
                    .iter()
                    .flat_map(|value| order.u32(u32::from_ne_bytes(value.to_ne_bytes())))
                    .collect(),
            },
            Value::SRational(values) => Entry {
                tag,
                kind: kind::SRATIONAL,
                count: count(values.len()),
                data: values
                    .iter()
                    .flat_map(|value| {
                        [
                            order.u32(u32::from_ne_bytes(value.num.to_ne_bytes())),
                            order.u32(u32::from_ne_bytes(value.denom.to_ne_bytes())),
                        ]
                    })
                    .flatten()
                    .collect(),
            },
            Value::Float(values) => Entry {
                tag,
                kind: kind::FLOAT,
                count: count(values.len()),
                data: values
                    .iter()
                    .flat_map(|value| order.u32(value.to_bits()))
                    .collect(),
            },
            Value::Double(values) => Entry {
                tag,
                kind: kind::DOUBLE,
                count: count(values.len()),
                data: values
                    .iter()
                    .flat_map(|value| order.u64(value.to_bits()))
                    .collect(),
            },
            Value::Unknown(..) => return None,
        };
        Some(entry)
    }

    /// The bytes that it takes beyond its place in the directory: none where its values fit in
    /// the 4 bytes of the entry, else its values made even.
    fn beyond(&self) -> u32 {
        let length = count(self.data.len());
        if length <= 4 {
            0
        } else {
            length + length % 2
        }
    }
}

/// How many of something there are, as TIFF counts them: held to `u32`, which a value of TIFF
/// never reaches (a directory is written within a file of at most 4 GiB).
fn count(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}

/// A directory: its entries, each tag once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Directory {
    pub entries: Vec<Entry>,
}

impl Directory {
    /// Put `entry` in it, in place of the entry of its tag where there is one.
    pub fn set(&mut self, entry: Entry) {
        self.remove(entry.tag);
        self.entries.push(entry);
    }

    /// Take the entry of `tag` away, where there is one.
    pub fn remove(&mut self, tag: u16) {
        self.entries.retain(|entry| entry.tag != tag);
    }

    /// Whether it has an entry of `tag`.
    #[must_use]
    pub fn has(&self, tag: u16) -> bool {
        self.entries.iter().any(|entry| entry.tag == tag)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The bytes that it takes written, with the values beyond its entries.
    #[must_use]
    pub fn size(&self) -> u64 {
        let entries = u64::try_from(self.entries.len()).unwrap_or(u64::MAX);
        2 + 12 * entries
            + 4
            + self
                .entries
                .iter()
                .map(|entry| u64::from(entry.beyond()))
                .sum::<u64>()
    }

    /// Write it at `at` in the file (an even place) into `out`, whose end that is, `next` the
    /// place of the directory after it (0 for none).
    fn write(&self, order: Order, at: u32, next: u32, out: &mut Vec<u8>) {
        let mut entries: Vec<&Entry> = self.entries.iter().collect();
        entries.sort_by_key(|entry| entry.tag);
        let mut values = at + 2 + 12 * count(entries.len()) + 4;
        let mut beyond = Vec::new();
        out.extend(order.u16(u16::try_from(entries.len()).unwrap_or(u16::MAX)));
        for entry in &entries {
            out.extend(order.u16(entry.tag));
            out.extend(order.u16(entry.kind));
            out.extend(order.u32(entry.count));
            if entry.data.len() <= 4 {
                let mut inline = [0_u8; 4];
                inline[..entry.data.len()].copy_from_slice(&entry.data);
                out.extend(inline);
            } else {
                out.extend(order.u32(values));
                beyond.extend(&entry.data);
                if entry.data.len() % 2 == 1 {
                    beyond.push(0);
                }
                values += entry.beyond();
            }
        }
        out.extend(order.u32(next));
        out.extend(beyond);
    }
}

/// The directories of a TIFF or of EXIF: the main one, and those of Exif, GPS and
/// interoperability that it points at where they have entries (that of interoperability by way
/// of that of Exif).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    pub main: Directory,
    pub exif: Directory,
    pub gps: Directory,
    pub interop: Directory,
}

impl Tree {
    /// The directory that a field of `context` is in.
    pub fn of(&mut self, context: Context) -> Option<&mut Directory> {
        match context {
            Context::Tiff => Some(&mut self.main),
            Context::Exif => Some(&mut self.exif),
            Context::Gps => Some(&mut self.gps),
            Context::Interop => Some(&mut self.interop),
            _ => None,
        }
    }

    /// The directories as they are written: the pointers between them given (with any value),
    /// and those with no entry left out.
    fn linked(&self, order: Order) -> Tree {
        let mut tree = self.clone();
        for directory in [&mut tree.main, &mut tree.exif] {
            for tag in [EXIF_POINTER, GPS_POINTER, INTEROP_POINTER] {
                directory.remove(tag);
            }
        }
        if !tree.interop.is_empty() {
            tree.exif.set(Entry::longs(order, INTEROP_POINTER, &[0]));
        }
        if !tree.exif.is_empty() {
            tree.main.set(Entry::longs(order, EXIF_POINTER, &[0]));
        }
        if !tree.gps.is_empty() {
            tree.main.set(Entry::longs(order, GPS_POINTER, &[0]));
        }
        tree
    }

    /// The bytes that it takes written.
    #[must_use]
    pub fn size(&self) -> u64 {
        let tree = self.linked(Order::Little);
        [&tree.main, &tree.exif, &tree.interop, &tree.gps]
            .iter()
            .filter(|directory| !directory.is_empty())
            .map(|directory| directory.size())
            .sum()
    }

    /// Its bytes, written at `at` in the file (an even place): the main directory first, then
    /// those of Exif, interoperability and GPS, each pointed at where it is.
    ///
    /// # Panics
    /// Where it would end beyond 4 GiB, which the callers check first ([`Tree::size`]).
    #[must_use]
    pub fn write(&self, order: Order, at: u32) -> Vec<u8> {
        let mut tree = self.linked(order);
        let size = |directory: &Directory| {
            u32::try_from(directory.size()).expect("a directory within 4 GiB")
        };
        let exif_at = at + size(&tree.main);
        let interop_at = exif_at
            + if tree.exif.is_empty() {
                0
            } else {
                size(&tree.exif)
            };
        let gps_at = interop_at
            + if tree.interop.is_empty() {
                0
            } else {
                size(&tree.interop)
            };
        if tree.exif.has(INTEROP_POINTER) {
            tree.exif
                .set(Entry::longs(order, INTEROP_POINTER, &[interop_at]));
        }
        if tree.main.has(EXIF_POINTER) {
            tree.main.set(Entry::longs(order, EXIF_POINTER, &[exif_at]));
        }
        if tree.main.has(GPS_POINTER) {
            tree.main.set(Entry::longs(order, GPS_POINTER, &[gps_at]));
        }
        let mut out = Vec::new();
        tree.main.write(order, at, 0, &mut out);
        for (directory, place) in [
            (&tree.exif, exif_at),
            (&tree.interop, interop_at),
            (&tree.gps, gps_at),
        ] {
            if !directory.is_empty() {
                directory.write(order, place, 0, &mut out);
            }
        }
        out
    }
}

/// EXIF as a JPEG's APP1 (after `Exif\0\0`) and a PNG's `eXIf` hold it: a TIFF of `tree` and no
/// picture.
#[must_use]
pub fn exif_bytes(tree: &Tree, order: Order) -> Vec<u8> {
    let mut out = order.header().to_vec();
    out.extend(order.u32(8));
    out.extend(tree.write(order, 8));
    out
}
