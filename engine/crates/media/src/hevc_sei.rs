//! SEI messages of a stream of HEVC (Rec. ITU-T H.265), written and read without its encoder:
//! the dynamic metadata of HDR Vivid ([`crate::vivid`]) is an SEI of each access unit that no
//! encoder of libav writes, so it is put into each packet after it is encoded and before it is
//! written into the file.
//!
//! - [`sei_nal`] makes a NAL unit of one SEI message (7.3.1.1, 7.3.2.4, 7.3.5 of H.265): its
//!   header, the type and the size of its payload, the payload, the bit that ends it, and the
//!   emulation prevention bytes ([`escaped`]). [`vivid_nal`] is that of the metadata of a frame:
//!   a `user_data_registered_itu_t_t35` (payload type 4) in a prefix SEI (type 39).
//! - [`marked`] puts it into a packet, before the first slice of its access unit and after
//!   everything that precedes that slice (an access unit delimiter, parameter sets and the SEIs
//!   of the encoder itself), in either form that a packet has: Annex B (start codes), which
//!   every encoder of libav gives, or NAL units behind their lengths of four bytes (as `hvcC`
//!   has them). The SEI is of the temporal layer of the slice, as 7.4.2.2 asks.
//! - `Marks` keeps the metadata of each frame given to an encoder until its packet comes out,
//!   by its time: an encoder that reorders frames (B-frames) gives the packets in another order
//!   than it was given the frames, and each still gets the metadata of its own frame. It also
//!   gives each packet of a key frame the messages of HDR10 that its encoder does not write
//!   (the mastering display and the light of the content, of `VideoToolbox`), unless it holds
//!   one of their type already ([`holds`]).
//! - [`units`], [`messages`], [`vivid_of`] and [`access_units`] read them back, for the checker
//!   ([`crate::vivid_check`]) and the tests.

use std::collections::BTreeMap;
use std::ops::Range;

use ffmpeg_next as ff;

use crate::vivid::{self, Metadata, VividError};

/// The type of a NAL unit that is a prefix SEI.
pub const PREFIX_SEI: u8 = 39;
/// The payload type of `user_data_registered_itu_t_t35`.
pub const T35: u32 = 4;
/// The payload type of `mastering_display_colour_volume` (D.2.28 of H.265).
pub const MASTERING_DISPLAY: u32 = 137;
/// The payload type of `content_light_level_info` (D.2.35 of H.265).
pub const CONTENT_LIGHT: u32 = 144;

/// Why a packet cannot be read, or cannot be given its SEI.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NalError {
    /// It is neither of the two forms of a packet of HEVC.
    #[error("a packet of HEVC is neither Annex B nor NAL units behind their lengths")]
    Framing,
    /// It has no slice to put an SEI before.
    #[error("a packet of HEVC holds no slice")]
    NoSlice,
    /// No metadata was given for the frame of the packet.
    #[error("there is no HDR Vivid metadata for the frame of the packet at {0:?}")]
    NoMetadata(Option<i64>),
    /// libav has no memory for the packet with its SEI.
    #[error("no memory for a packet with its SEI")]
    Memory,
    #[error(transparent)]
    Vivid(#[from] VividError),
}

/// How the NAL units of a packet are parted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    /// Annex B of H.265: each after a start code, `00 00 01` or `00 00 00 01`.
    AnnexB,
    /// Each after its length, a big-endian number of this many bytes (4 of nearly every file).
    Lengths(usize),
}

/// A NAL unit of a packet: where what parts it from the unit before begins (its start code with
/// the zero bytes before it, or its length), and where its own bytes lie, header first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub start: usize,
    pub nal: Range<usize>,
}

/// The type of a NAL unit, of the first byte of its header.
#[must_use]
pub fn nal_type(first: u8) -> u8 {
    (first >> 1) & 0x3F
}

/// Whether a NAL unit of this type is a slice of a picture (a VCL NAL unit).
#[must_use]
pub fn is_slice(kind: u8) -> bool {
    kind < 32
}

/// The bytes of a NAL unit made of the bytes of its RBSP: an emulation prevention byte, 3, is
/// put after every two bytes of 0 that a byte of 0 to 3 follows, so that no start code is seen
/// in it (7.4.2 of H.265).
#[must_use]
pub fn escaped(rbsp: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(rbsp.len() + rbsp.len() / 64 + 1);
    let mut zeros = 0;
    for &byte in rbsp {
        if zeros >= 2 && byte <= 3 {
            bytes.push(3);
            zeros = 0;
        }
        bytes.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    bytes
}

/// The bytes of the RBSP of a NAL unit: its bytes without their emulation prevention bytes.
#[must_use]
pub fn unescaped(bytes: &[u8]) -> Vec<u8> {
    let mut rbsp = Vec::with_capacity(bytes.len());
    let mut zeros = 0;
    for &byte in bytes {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        rbsp.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    rbsp
}

/// A number as an SEI message says its payload type and its size: bytes of 255 that add up,
/// and a last byte below 255.
fn counted(mut value: usize, into: &mut Vec<u8>) {
    while value >= 255 {
        into.push(0xFF);
        value -= 255;
    }
    // Below 255.
    into.push(u8::try_from(value).unwrap_or(u8::MAX));
}

/// A NAL unit that is a prefix SEI of one message, of `payload_type` and `payload`. `slice` is
/// the header (its two bytes) of the slice that it precedes, whose layer and temporal layer it
/// is of.
#[must_use]
pub fn sei_nal(payload_type: u32, payload: &[u8], slice: [u8; 2]) -> Vec<u8> {
    let mut rbsp = Vec::with_capacity(payload.len() + 8);
    counted(payload_type as usize, &mut rbsp);
    counted(payload.len(), &mut rbsp);
    rbsp.extend_from_slice(payload);
    // rbsp_trailing_bits: a bit of 1, and bits of 0 to the byte.
    rbsp.push(0x80);
    // The header: the type, with the bit of the layer that lies beside it; then the rest of the
    // layer and the temporal layer, as the slice has them.
    let mut nal = vec![(PREFIX_SEI << 1) | (slice[0] & 1), slice[1]];
    nal.extend_from_slice(&escaped(&rbsp));
    nal
}

/// The prefix SEI that carries `metadata` of HDR Vivid, before a slice of header `slice`.
///
/// # Errors
/// The metadata cannot be written ([`Metadata::check`]).
pub fn vivid_nal(metadata: &Metadata, slice: [u8; 2]) -> Result<Vec<u8>, VividError> {
    Ok(sei_nal(T35, &vivid::t35(metadata)?, slice))
}

/// The NAL units of a packet behind lengths of `size` bytes, where the lengths lead from one to
/// the next and to the end of the packet, each unit has its header, and no header has the bit
/// that is forbidden.
fn length_units(packet: &[u8], size: usize) -> Option<Vec<Unit>> {
    let mut units = Vec::new();
    let mut at = 0;
    while at < packet.len() {
        let field = packet.get(at..at + size)?;
        let length = field
            .iter()
            .fold(0usize, |sum, byte| (sum << 8) | usize::from(*byte));
        let begin = at + size;
        let end = begin.checked_add(length)?;
        if length < 2 || end > packet.len() || packet[begin] & 0x80 != 0 {
            return None;
        }
        units.push(Unit {
            start: at,
            nal: begin..end,
        });
        at = end;
    }
    (!units.is_empty()).then_some(units)
}

/// The next start code (`00 00 01`) of a packet at or after `from`: where its first byte lies.
fn start_code(packet: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    while at + 3 <= packet.len() {
        // The byte after two that may be zeros decides how far to look on.
        match packet[at + 2] {
            1 if packet[at] == 0 && packet[at + 1] == 0 => return Some(at),
            0 => at += 1,
            _ => at += 3,
        }
    }
    None
}

/// The NAL units of a packet of Annex B from the start code at `code`: each ends before the
/// zero bytes that precede the next start code, which are part of that one.
struct AnnexB<'a> {
    packet: &'a [u8],
    /// The start code of the next unit, and where the unit before it ended.
    next: Option<(usize, usize)>,
}

impl<'a> AnnexB<'a> {
    fn new(packet: &'a [u8]) -> Self {
        AnnexB {
            packet,
            next: start_code(packet, 0).map(|code| (code, 0)),
        }
    }
}

impl Iterator for AnnexB<'_> {
    type Item = Unit;

    fn next(&mut self) -> Option<Unit> {
        let (code, floor) = self.next?;
        let begin = code + 3;
        let following = start_code(self.packet, begin);
        let mut end = following.unwrap_or(self.packet.len());
        while end > begin && self.packet[end - 1] == 0 {
            end -= 1;
        }
        let mut start = code;
        while start > floor && self.packet[start - 1] == 0 {
            start -= 1;
        }
        self.next = following.map(|code| (code, end));
        Some(Unit {
            start,
            nal: begin..end,
        })
    }
}

/// Which of the two forms a packet has: Annex B where it begins with a start code of four
/// bytes or more (which every access unit of Annex B does, and which no length is); else
/// lengths of four bytes where they lead through the whole packet; else Annex B where it begins
/// with a start code of three bytes.
fn framing(packet: &[u8]) -> Result<Framing, NalError> {
    let zeros = packet.iter().take_while(|byte| **byte == 0).count();
    let coded = packet.get(zeros) == Some(&1);
    if coded && zeros >= 3 {
        Ok(Framing::AnnexB)
    } else if length_units(packet, 4).is_some() {
        Ok(Framing::Lengths(4))
    } else if coded && zeros == 2 {
        Ok(Framing::AnnexB)
    } else {
        Err(NalError::Framing)
    }
}

/// The NAL units of a packet, in the form that it has ([`Framing`]): of Annex B, those that
/// have a header (a start code with fewer than two bytes after it is passed over).
///
/// # Errors
/// The packet is of neither form.
pub fn units(packet: &[u8]) -> Result<(Framing, Vec<Unit>), NalError> {
    let framing = framing(packet)?;
    let units = match framing {
        Framing::AnnexB => AnnexB::new(packet)
            .filter(|unit| unit.nal.len() >= 2)
            .collect(),
        Framing::Lengths(size) => length_units(packet, size).ok_or(NalError::Framing)?,
    };
    Ok((framing, units))
}

/// The NAL units of the sample of a file, each behind a length of `size` bytes (1 to 4, as its
/// `hvcC` says).
///
/// # Errors
/// The lengths do not lead through the sample.
pub fn sample_units(sample: &[u8], size: usize) -> Result<Vec<Unit>, NalError> {
    if !(1..=4).contains(&size) {
        return Err(NalError::Framing);
    }
    length_units(sample, size).ok_or(NalError::Framing)
}

/// The packet with `metadata` of HDR Vivid put into it as a prefix SEI: before its first slice,
/// after everything that precedes that slice, parted from its neighbours as the packet parts
/// its NAL units (a start code of four bytes, or a length of four).
///
/// # Errors
/// The packet is of neither form, or holds no slice; or the metadata cannot be written.
pub fn marked(packet: &[u8], metadata: &Metadata) -> Result<Vec<u8>, NalError> {
    marked_with(packet, |slice| vivid_nal(metadata, slice))
}

/// As [`marked`], of the payload of T.35 already made.
fn marked_with(
    packet: &[u8],
    make: impl FnOnce([u8; 2]) -> Result<Vec<u8>, VividError>,
) -> Result<Vec<u8>, NalError> {
    let framing = framing(packet)?;
    // The first slice: the units before it are few, and the slices after it are not looked at.
    let first = match framing {
        Framing::AnnexB => AnnexB::new(packet)
            .find(|unit| unit.nal.len() >= 2 && is_slice(nal_type(packet[unit.nal.start]))),
        Framing::Lengths(size) => length_units(packet, size)
            .ok_or(NalError::Framing)?
            .into_iter()
            .find(|unit| is_slice(nal_type(packet[unit.nal.start]))),
    };
    let slice = first.ok_or(NalError::NoSlice)?;
    let header = [packet[slice.nal.start], packet[slice.nal.start + 1]];
    let nal = make(header)?;
    let mut bytes = Vec::with_capacity(packet.len() + nal.len() + 4);
    bytes.extend_from_slice(&packet[..slice.start]);
    match framing {
        Framing::AnnexB => bytes.extend_from_slice(&[0, 0, 0, 1]),
        Framing::Lengths(_) => {
            let length = u32::try_from(nal.len()).map_err(|_| NalError::Memory)?;
            bytes.extend_from_slice(&length.to_be_bytes());
        }
    }
    bytes.extend_from_slice(&nal);
    bytes.extend_from_slice(&packet[slice.start..]);
    Ok(bytes)
}

/// The SEI messages of a NAL unit that is an SEI (`nal` its bytes, header first): the payload
/// type and the payload of each. What does not hold a whole message ends the list.
#[must_use]
pub fn messages(nal: &[u8]) -> Vec<(u32, Vec<u8>)> {
    let mut found = Vec::new();
    let Some(body) = nal.get(2..) else {
        return found;
    };
    let rbsp = unescaped(body);
    let mut at = 0;
    // A number of an SEI message: bytes of 255 that add up, and a last byte below.
    let number = |at: &mut usize| -> Option<u32> {
        let mut value = 0u32;
        loop {
            let byte = *rbsp.get(*at)?;
            *at += 1;
            value = value.checked_add(u32::from(byte))?;
            if byte != 0xFF {
                return Some(value);
            }
        }
    };
    // What is left after the last message is the bit that ends the RBSP: one byte of 0x80.
    while at + 2 < rbsp.len() {
        let Some(kind) = number(&mut at) else { break };
        let Some(size) = number(&mut at) else { break };
        let Some(payload) = rbsp.get(at..at + size as usize) else {
            break;
        };
        found.push((kind, payload.to_vec()));
        at += size as usize;
    }
    found
}

/// The metadata of HDR Vivid, of version 1.0, that the NAL units `units` of `bytes` carry in
/// prefix SEIs: each as it is read, or why it cannot be.
#[must_use]
pub fn vivid_of(bytes: &[u8], units: &[Unit]) -> Vec<Result<Metadata, VividError>> {
    let mut found = Vec::new();
    for unit in units {
        let nal = &bytes[unit.nal.clone()];
        if nal.len() < 2 || nal_type(nal[0]) != PREFIX_SEI {
            continue;
        }
        for (kind, payload) in messages(nal) {
            if kind != T35 {
                continue;
            }
            match vivid::from_t35(&payload) {
                Ok(Some(metadata)) => found.push(Ok(metadata)),
                Ok(None) => {}
                Err(error) => found.push(Err(error)),
            }
        }
    }
    found
}

/// The access units of a stream of Annex B, each the NAL units of one picture: a new one
/// begins, once the one before has a slice, at an access unit delimiter, a parameter set, a
/// prefix SEI or another unit that may only precede the slices of a picture (types 41 to 44
/// and 48 to 55), or at a slice that is the first of its picture (7.4.2.4.4 of H.265).
#[must_use]
pub fn access_units(stream: &[u8], units: &[Unit]) -> Vec<Vec<Unit>> {
    let mut pictures: Vec<Vec<Unit>> = Vec::new();
    let mut sliced = false;
    for unit in units {
        let nal = &stream[unit.nal.clone()];
        let kind = nal_type(nal[0]);
        // first_slice_segment_in_pic_flag: the first bit after the header of a slice.
        let first_slice = is_slice(kind) && nal.get(2).is_some_and(|byte| byte & 0x80 != 0);
        let precedes = matches!(kind, 32..=35 | 39 | 41..=44 | 48..=55);
        if pictures.is_empty() || (sliced && (precedes || first_slice)) {
            pictures.push(Vec::new());
            sliced = false;
        }
        sliced |= is_slice(kind);
        if let Some(picture) = pictures.last_mut() {
            picture.push(unit.clone());
        }
    }
    pictures
}

/// Whether a prefix SEI among the NAL units of `packet` holds a message of `payload_type`.
///
/// # Errors
/// The packet is of neither form.
pub fn holds(packet: &[u8], payload_type: u32) -> Result<bool, NalError> {
    let (_, units) = units(packet)?;
    Ok(units.iter().any(|unit| {
        let nal = &packet[unit.nal.clone()];
        nal_type(nal[0]) == PREFIX_SEI
            && messages(nal).iter().any(|(kind, _)| *kind == payload_type)
    }))
}

/// What is put into the packets that come out of an encoder: the metadata of HDR Vivid of the
/// frames given to it and not yet come out, as the payload of T.35 of each, by the time of the
/// frame in the time base of the encoder; and the SEI messages that each packet of a key frame
/// is given where its encoder wrote none of their type (those of HDR10 that the encoder of libav
/// does not write: [`crate::encode`]).
#[derive(Default)]
pub(crate) struct Marks {
    waiting: BTreeMap<i64, Vec<u8>>,
    marked: u64,
    /// Whether frames are given metadata of HDR Vivid: then the packet of each must have its own.
    vivid: bool,
    /// The payload type and the payload of each message for the key frames.
    keys: Vec<(u32, Vec<u8>)>,
}

impl Marks {
    /// Marks of no metadata of HDR Vivid (until it is [`Marks::add`]ed), that give each packet
    /// of a key frame the messages `keys`.
    pub(crate) fn with_keys(keys: Vec<(u32, Vec<u8>)>) -> Self {
        Self {
            keys,
            ..Self::default()
        }
    }

    /// Keep the metadata of the frame given to the encoder at `pts`.
    pub(crate) fn add(&mut self, pts: i64, metadata: &Metadata) -> Result<(), VividError> {
        self.waiting.insert(pts, vivid::t35(metadata)?);
        self.vivid = true;
        Ok(())
    }

    /// The bytes of a packet of a key frame with the messages for key frames in it that it does
    /// not hold, each in a prefix SEI of its own before its first slice.
    fn keyed(&self, mut packet: Vec<u8>) -> Result<Vec<u8>, NalError> {
        for (kind, payload) in &self.keys {
            if !holds(&packet, *kind)? {
                packet = marked_with(&packet, |slice| Ok(sei_nal(*kind, payload, slice)))?;
            }
        }
        Ok(packet)
    }

    /// The bytes of the packet of the frame at `pts` with the SEI of that frame in it.
    pub(crate) fn mark(&mut self, pts: Option<i64>, packet: &[u8]) -> Result<Vec<u8>, NalError> {
        let payload = pts
            .and_then(|pts| self.waiting.remove(&pts))
            .ok_or(NalError::NoMetadata(pts))?;
        let bytes = marked_with(packet, |slice| Ok(sei_nal(T35, &payload, slice)))?;
        self.marked += 1;
        Ok(bytes)
    }

    /// How many packets were given their SEI.
    pub(crate) fn marked(&self) -> u64 {
        self.marked
    }

    /// How many frames were given whose packet has not come out.
    pub(crate) fn waiting(&self) -> usize {
        self.waiting.len()
    }
}

/// Put the SEI of its frame into a packet that an encoder gave, before it is written, and into
/// that of a key frame the messages for key frames: the packet keeps its times, its flags and
/// its side data, and is as much longer as the SEIs are. A packet without data is left as it is.
pub(crate) fn mark_packet(marks: &mut Marks, packet: &mut ff::Packet) -> Result<(), NalError> {
    let keyed = packet.is_key() && !marks.keys.is_empty();
    if !marks.vivid && !keyed {
        return Ok(());
    }
    let Some(data) = packet.data() else {
        return Ok(());
    };
    let mut bytes = if marks.vivid {
        marks.mark(packet.pts(), data)?
    } else {
        data.to_vec()
    };
    if keyed {
        bytes = marks.keyed(bytes)?;
    }
    let more = bytes.len() - data.len();
    if more == 0 {
        return Ok(());
    }
    packet.grow(more);
    match packet.data_mut() {
        Some(into) if into.len() == bytes.len() => {
            into.copy_from_slice(&bytes);
            Ok(())
        }
        _ => Err(NalError::Memory),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vivid::Statistics;

    fn metadata(average: u16) -> Metadata {
        Metadata::of_statistics(Statistics {
            minimum: 0x000,
            average,
            variance: 0x456,
            maximum: 0xFFF,
        })
    }

    /// A slice of `kind`, the first of its picture or not, of temporal layer `layer`.
    fn slice(kind: u8, first: bool, layer: u8) -> Vec<u8> {
        vec![
            kind << 1,
            layer + 1,
            if first { 0x80 } else { 0x00 },
            0xAA,
            0xBB,
        ]
    }

    fn annex_b(nals: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (at, nal) in nals.iter().enumerate() {
            // The first of an access unit after four bytes, the others after three.
            bytes.extend_from_slice(if at == 0 { &[0, 0, 0, 1] } else { &[0, 0, 1] });
            bytes.extend_from_slice(nal);
        }
        bytes
    }

    fn lengths(nals: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for nal in nals {
            bytes.extend_from_slice(&u32::try_from(nal.len()).unwrap().to_be_bytes());
            bytes.extend_from_slice(nal);
        }
        bytes
    }

    #[test]
    fn two_zeros_before_a_byte_of_0_to_3_are_parted_and_read_back() {
        assert_eq!(escaped(&[0, 0, 0]), [0, 0, 3, 0]);
        assert_eq!(escaped(&[0, 0, 1]), [0, 0, 3, 1]);
        assert_eq!(escaped(&[0, 0, 2]), [0, 0, 3, 2]);
        assert_eq!(escaped(&[0, 0, 3]), [0, 0, 3, 3]);
        assert_eq!(escaped(&[0, 0, 4]), [0, 0, 4]);
        assert_eq!(escaped(&[0, 0, 0, 0, 0]), [0, 0, 3, 0, 0, 3, 0]);
        assert_eq!(escaped(&[1, 0, 0, 0, 0, 1]), [1, 0, 0, 3, 0, 0, 3, 1]);
        assert_eq!(escaped(&[0, 1, 0, 2, 0, 0]), [0, 1, 0, 2, 0, 0]);
        // Every run of bytes of 0 to 4 of five bytes is read back, and holds no start code.
        for number in 0..5u32.pow(5) {
            let rbsp: Vec<u8> = (0..5)
                .map(|at| u8::try_from(number / 5u32.pow(at) % 5).unwrap())
                .collect();
            let bytes = escaped(&rbsp);
            assert_eq!(unescaped(&bytes), rbsp);
            assert!(
                !bytes
                    .windows(3)
                    .any(|three| three[0] == 0 && three[1] == 0 && three[2] <= 2),
                "{rbsp:?}"
            );
        }
    }

    /// The SEI of the metadata of statistics alone, written out by hand: the header of a
    /// prefix SEI of temporal layer 0 (`4E 01`), payload type 4, 13 bytes of payload, and
    /// `80`. Its payload has `00 04 00 05`, two zeros before a byte of 4 only, so nothing is
    /// parted; of statistics that are zeros the zeros are parted.
    #[test]
    fn the_sei_of_hdr_vivid_is_the_bytes_that_h265_and_the_standard_say() {
        let nal = vivid_nal(&metadata(0x123), [0x02, 0x01]).unwrap();
        assert_eq!(
            nal,
            [
                0x4E, 0x01, 0x04, 0x0D, 0x26, 0x00, 0x04, 0x00, 0x05, 0x01, 0x00, 0x01, 0x23, 0x45,
                0x6F, 0xFF, 0x00, 0x80
            ]
        );
        assert_eq!(messages(&nal), [(4, vivid::t35(&metadata(0x123)).unwrap())]);
        // Black: the statistics are zeros, and the bytes of the stream hold no start code.
        let black = Metadata::of_statistics(Statistics::default());
        let nal = vivid_nal(&black, [0x02, 0x01]).unwrap();
        assert_eq!(
            nal,
            [
                0x4E, 0x01, 0x04, 0x0D, 0x26, 0x00, 0x04, 0x00, 0x05, 0x01, 0x00, 0x00, 0x03, 0x00,
                0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x80
            ]
        );
        assert_eq!(messages(&nal), [(4, vivid::t35(&black).unwrap())]);
        // The SEI is of the temporal layer of its slice.
        let layered = vivid_nal(&metadata(0x123), [0x02, 0x03]).unwrap();
        assert_eq!(layered[..2], [0x4E, 0x03]);
    }

    #[test]
    fn a_payload_of_255_bytes_or_more_says_its_size_in_bytes_that_add_up() {
        for size in [0usize, 1, 254, 255, 256, 509, 510, 600] {
            let payload: Vec<u8> = (0..size)
                .map(|at| u8::try_from(at % 251).unwrap() | 0x10)
                .collect();
            let nal = sei_nal(4, &payload, [0x02, 0x01]);
            let said: Vec<u8> = nal[3..]
                .iter()
                .copied()
                .take_while(|b| *b == 0xFF)
                .collect();
            assert_eq!(said.len(), size / 255, "{size}");
            assert_eq!(messages(&nal), [(4, payload)], "{size}");
        }
        // A payload type of 255 or more is said alike.
        let nal = sei_nal(300, &[1, 2, 3], [0x02, 0x01]);
        assert_eq!(nal[2..5], [0xFF, 45, 3]);
        assert_eq!(messages(&nal), [(300, vec![1, 2, 3])]);
    }

    #[test]
    fn the_sei_goes_before_the_first_slice_and_after_what_precedes_it() {
        let aud = vec![35 << 1, 1, 0x50];
        let vps = vec![32 << 1, 1, 0x0C];
        let sps = vec![33 << 1, 1, 0x01];
        let pps = vec![34 << 1, 1, 0xC1];
        let own = sei_nal(137, &[9; 24], [0x02, 0x01]);
        let first = slice(19, true, 0);
        let second = slice(19, false, 0);
        let nals = vec![aud, vps, sps, pps, own, first, second];
        let wanted = vivid_nal(&metadata(0x123), [19 << 1, 1]).unwrap();
        let mut with = nals.clone();
        with.insert(5, wanted.clone());

        // Annex B: the SEI after a start code of four bytes, before the start code of the
        // slice.
        let packet = annex_b(&nals);
        let marked_packet = marked(&packet, &metadata(0x123)).unwrap();
        let (framing, found) = units(&marked_packet).unwrap();
        assert_eq!(framing, Framing::AnnexB);
        let read: Vec<Vec<u8>> = found
            .iter()
            .map(|unit| marked_packet[unit.nal.clone()].to_vec())
            .collect();
        assert_eq!(read, with);
        assert_eq!(marked_packet.len(), packet.len() + 4 + wanted.len());
        assert_eq!(vivid_of(&marked_packet, &found), [Ok(metadata(0x123))]);

        // Lengths: the SEI behind its own length.
        let packet = lengths(&nals);
        let marked_packet = marked(&packet, &metadata(0x123)).unwrap();
        assert_eq!(marked_packet, lengths(&with));
        let (framing, found) = units(&marked_packet).unwrap();
        assert_eq!(framing, Framing::Lengths(4));
        assert_eq!(vivid_of(&marked_packet, &found), [Ok(metadata(0x123))]);
    }

    #[test]
    fn a_packet_of_one_slice_alone_gets_its_sei_first() {
        // A P-frame as an encoder of the card gives it: a slice and nothing else.
        let nals = vec![slice(1, true, 2)];
        let wanted = vivid_nal(&metadata(7), [1 << 1, 3]).unwrap();
        let packet = annex_b(&nals);
        let mut bytes = vec![0, 0, 0, 1];
        bytes.extend_from_slice(&wanted);
        bytes.extend_from_slice(&packet);
        assert_eq!(marked(&packet, &metadata(7)).unwrap(), bytes);
        // The zero bytes before a start code are part of it: the SEI goes before them.
        let mut padded = vec![0, 0];
        padded.extend_from_slice(&packet);
        let marked_packet = marked(&padded, &metadata(7)).unwrap();
        let (_, found) = units(&marked_packet).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(marked_packet[found[0].nal.clone()], wanted[..]);
        assert_eq!(marked_packet[found[1].nal.clone()], nals[0][..]);
    }

    #[test]
    fn a_packet_that_is_no_hevc_or_has_no_slice_is_refused() {
        assert_eq!(marked(&[], &metadata(1)), Err(NalError::Framing));
        assert_eq!(
            marked(&[1, 2, 3, 4, 5], &metadata(1)),
            Err(NalError::Framing)
        );
        let sei_alone = annex_b(&[sei_nal(137, &[9; 4], [0x02, 0x01])]);
        assert_eq!(marked(&sei_alone, &metadata(1)), Err(NalError::NoSlice));
        let sei_alone = lengths(&[sei_nal(137, &[9; 4], [0x02, 0x01])]);
        assert_eq!(marked(&sei_alone, &metadata(1)), Err(NalError::NoSlice));
        // Lengths that do not lead to the end of the packet are no lengths.
        let mut short = lengths(&[slice(1, true, 0)]);
        short.pop();
        assert_eq!(marked(&short, &metadata(1)), Err(NalError::Framing));
        // Metadata that cannot be written is refused, and the packet is not made.
        let mut wrong = metadata(1);
        wrong.statistics.maximum = 5000;
        assert!(matches!(
            marked(&annex_b(&[slice(1, true, 0)]), &wrong),
            Err(NalError::Vivid(_))
        ));
    }

    #[test]
    fn each_packet_gets_the_metadata_of_its_own_frame_whatever_order_it_comes_in() {
        // Frames 0 to 4 given in their order; the packets come as I P B B P: 0 3 1 2 4.
        let mut marks = Marks::default();
        for pts in 0..5u16 {
            marks.add(i64::from(pts), &metadata(pts + 100)).unwrap();
        }
        assert_eq!(marks.waiting(), 5);
        for pts in [0i64, 3, 1, 2, 4] {
            let packet = annex_b(&[slice(1, true, 0)]);
            let bytes = marks.mark(Some(pts), &packet).unwrap();
            let (_, found) = units(&bytes).unwrap();
            let read = vivid_of(&bytes, &found);
            let average = u16::try_from(pts).unwrap() + 100;
            assert_eq!(read, [Ok(metadata(average))]);
        }
        assert_eq!((marks.marked(), marks.waiting()), (5, 0));
        // A packet of a frame that was never given, or given once and come out, has none.
        let packet = annex_b(&[slice(1, true, 0)]);
        assert_eq!(
            marks.mark(Some(3), &packet),
            Err(NalError::NoMetadata(Some(3)))
        );
        assert_eq!(marks.mark(None, &packet), Err(NalError::NoMetadata(None)));
    }

    #[test]
    fn a_key_frame_gets_the_messages_for_key_frames_that_it_does_not_hold() {
        let mastering = [7u8; 24];
        let light = [0x03, 0x2C, 0x00, 0x7B];
        let mut marks = Marks::with_keys(vec![
            (MASTERING_DISPLAY, mastering.to_vec()),
            (CONTENT_LIGHT, light.to_vec()),
        ]);
        let read = |packet: &ff::Packet| -> Vec<Vec<u8>> {
            let bytes = packet.data().unwrap();
            let (_, found) = units(bytes).unwrap();
            found
                .iter()
                .map(|unit| bytes[unit.nal.clone()].to_vec())
                .collect()
        };
        let keyed = |nals: &[Vec<u8>]| {
            let mut packet = ff::Packet::copy(&annex_b(nals));
            packet.set_flags(ff::codec::packet::Flags::KEY);
            packet
        };
        let key_slice = slice(19, true, 0);
        let header = [19 << 1, 1];
        // Each message in a prefix SEI of its own, after the parameter sets, before the slice.
        let vps = vec![32 << 1, 1, 0x0C];
        let mut packet = keyed(&[vps.clone(), key_slice.clone()]);
        mark_packet(&mut marks, &mut packet).unwrap();
        assert_eq!(
            read(&packet),
            [
                vps,
                sei_nal(MASTERING_DISPLAY, &mastering, header),
                sei_nal(CONTENT_LIGHT, &light, header),
                key_slice.clone()
            ]
        );
        assert!(packet.is_key());
        // A key frame whose encoder wrote the mastering display itself gets the light alone.
        let own = sei_nal(MASTERING_DISPLAY, &[9; 24], [0x02, 0x01]);
        let mut packet = keyed(&[own.clone(), key_slice.clone()]);
        mark_packet(&mut marks, &mut packet).unwrap();
        assert_eq!(
            read(&packet),
            [own, sei_nal(CONTENT_LIGHT, &light, header), key_slice]
        );
        // Another frame is left as it is, and none is asked for metadata of HDR Vivid.
        let other = annex_b(&[slice(1, true, 0)]);
        let mut packet = ff::Packet::copy(&other);
        mark_packet(&mut marks, &mut packet).unwrap();
        assert_eq!(packet.data().unwrap(), &other[..]);
        assert_eq!((marks.marked(), marks.waiting()), (0, 0));
        // Once frames are given metadata of HDR Vivid, a key frame has both.
        marks.add(4, &metadata(9)).unwrap();
        let mut packet = keyed(&[slice(19, true, 0)]);
        packet.set_pts(Some(4));
        mark_packet(&mut marks, &mut packet).unwrap();
        let kinds: Vec<u32> = read(&packet)
            .iter()
            .filter(|nal| nal_type(nal[0]) == PREFIX_SEI)
            .flat_map(|nal| messages(nal).into_iter().map(|(kind, _)| kind))
            .collect();
        assert_eq!(kinds, [T35, MASTERING_DISPLAY, CONTENT_LIGHT]);
        assert_eq!((marks.marked(), marks.waiting()), (1, 0));
    }

    #[test]
    fn a_stream_is_parted_into_the_access_units_of_its_pictures() {
        let sps = vec![33 << 1, 1, 0x01];
        let sei = |average: u16| vivid_nal(&metadata(average), [0x02, 0x01]).unwrap();
        let suffix = vec![40 << 1, 1, 0x84, 0x00, 0x80];
        // Three pictures: parameter sets, an SEI and two slices with a suffix SEI; an SEI and a
        // slice; a slice alone, the first of its picture.
        let nals = vec![
            sps,
            sei(1),
            slice(19, true, 0),
            slice(19, false, 0),
            suffix,
            sei(2),
            slice(1, true, 0),
            slice(1, true, 0),
        ];
        let stream = annex_b(&nals);
        let (_, found) = units(&stream).unwrap();
        assert_eq!(found.len(), nals.len());
        let pictures = access_units(&stream, &found);
        let sizes: Vec<usize> = pictures.iter().map(Vec::len).collect();
        assert_eq!(sizes, [5, 2, 1]);
        assert_eq!(vivid_of(&stream, &pictures[0]), [Ok(metadata(1))]);
        assert_eq!(vivid_of(&stream, &pictures[1]), [Ok(metadata(2))]);
        assert_eq!(
            vivid_of(&stream, &pictures[2]),
            [] as [std::result::Result<vivid::Metadata, vivid::VividError>; 0]
        );
    }

    #[test]
    fn the_units_of_a_sample_are_read_behind_lengths_of_any_size() {
        let nals = [slice(1, true, 0), vec![39 << 1, 1, 4, 0, 0x80]];
        for size in 1..=4usize {
            let mut sample = Vec::new();
            for nal in &nals {
                sample.extend_from_slice(&nal.len().to_be_bytes()[8 - size..]);
                sample.extend_from_slice(nal);
            }
            let found = sample_units(&sample, size).unwrap();
            let read: Vec<&[u8]> = found.iter().map(|unit| &sample[unit.nal.clone()]).collect();
            assert_eq!(read, [&nals[0][..], &nals[1][..]]);
        }
        assert_eq!(sample_units(&[0, 0, 0, 9, 1, 2], 4), Err(NalError::Framing));
        assert_eq!(sample_units(&[1, 2, 3], 0), Err(NalError::Framing));
        assert_eq!(sample_units(&[1, 2, 3], 5), Err(NalError::Framing));
    }
}
