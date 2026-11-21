//! The messages of the protocol of plugins as bytes (`PROTOCOL.md`, The protocol of plugins).
//!
//! A message is a header of [`HEADER`] bytes, a body of JSON, and a payload of bytes that are
//! no JSON (the pixels of a frame, the samples of sound). Every number of the header is
//! little-endian:
//!
//! ```text
//! 0   4  "CLBP"
//! 4   1  the kind: 1 a request, 2 a reply, 3 an error, 4 an event
//! 5   1  flags: 0
//! 6   2  the length of the header: 28
//! 8   8  the id of the request that is made or answered; 0 of an event
//! 16  4  the length of the body
//! 20  8  the length of the payload
//! ```
//!
//! What a later version of the protocol adds is skipped by who does not know it: a header may
//! be longer than 28 bytes, and what is beyond them is read and let go; a message of a kind
//! that is not known is read whole and let go; flags that are not known are not looked at.
//!
//! Nothing here trusts the lengths that it reads: whoever reads says the most that a body and a
//! payload may be, before either is read.

use std::io::{self, Read, Write};

/// What every message begins with.
pub const MAGIC: [u8; 4] = *b"CLBP";

/// The length of the header that this version writes.
pub const HEADER: usize = 28;

/// The longest header that is read.
pub const LONGEST_HEADER: usize = 256;

/// The longest body that the engine reads: the JSON of what a plugin says of itself, with every
/// setting, is of some tens of thousands of bytes.
pub const LONGEST_BODY: u32 = 4 * 1024 * 1024;

/// What a message is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Something is asked, and is to be answered once, by a reply or an error of its id.
    Request,
    /// The answer to a request.
    Reply,
    /// The answer to a request that could not be done.
    Error,
    /// Something told that was not asked for, which may be ignored.
    Event,
}

impl Kind {
    /// The byte that it is written as.
    #[must_use]
    pub fn code(self) -> u8 {
        match self {
            Self::Request => 1,
            Self::Reply => 2,
            Self::Error => 3,
            Self::Event => 4,
        }
    }

    /// The kind that a byte is, if this version knows it.
    #[must_use]
    pub fn of(code: u8) -> Option<Kind> {
        match code {
            1 => Some(Self::Request),
            2 => Some(Self::Reply),
            3 => Some(Self::Error),
            4 => Some(Self::Event),
            _ => None,
        }
    }
}

/// The header of a message, as it was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Its kind; none of a kind of a later version, whose message is to be skipped.
    pub kind: Option<Kind>,
    /// The byte of its kind, as it was written.
    pub code: u8,
    /// Its flags.
    pub flags: u8,
    /// The id of the request that it makes or answers.
    pub id: u64,
    /// The length of its body.
    pub body: u32,
    /// The length of its payload.
    pub payload: u64,
}

/// A message, read whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// Its header.
    pub header: Header,
    /// Its body: JSON, which is not looked at here.
    pub body: Vec<u8>,
    /// Its payload.
    pub payload: Vec<u8>,
}

/// Why a message cannot be read or written.
#[derive(Debug, thiserror::Error)]
pub enum WireError {
    /// The other end closed before a message began: it ended, or was ended.
    #[error("the other end closed")]
    Closed,
    /// The other end closed in the middle of a message.
    #[error("a message was cut short")]
    Truncated,
    /// The pipe failed.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// What was read is no message: it does not begin as one.
    #[error("what was read is no message: it begins with {0:02x?}")]
    Magic([u8; 4]),
    /// Its header is shorter than a header, or longer than one may be.
    #[error("a header of {0} bytes")]
    HeaderLength(u16),
    /// Its body is longer than it may be.
    #[error("a body of {length} bytes, where {most} is the most")]
    Body {
        /// The length that the header says.
        length: u64,
        /// The most that it may be.
        most: u64,
    },
    /// Its payload is longer than it may be.
    #[error("a payload of {length} bytes, where {most} is the most")]
    Payload {
        /// The length that the header says.
        length: u64,
        /// The most that it may be.
        most: u64,
    },
}

/// The header of a message of `kind` with the id `id`, whose body and payload are of these
/// lengths.
///
/// # Errors
/// The body is longer than a header can say (4 GiB).
pub fn header(kind: Kind, id: u64, body: usize, payload: usize) -> Result<[u8; HEADER], WireError> {
    let most = u64::from(u32::MAX);
    let length = body as u64;
    let body = u32::try_from(body).map_err(|_| WireError::Body { length, most })?;
    let mut bytes = [0_u8; HEADER];
    bytes[..4].copy_from_slice(&MAGIC);
    bytes[4] = kind.code();
    bytes[6..8].copy_from_slice(&28_u16.to_le_bytes());
    bytes[8..16].copy_from_slice(&id.to_le_bytes());
    bytes[16..20].copy_from_slice(&body.to_le_bytes());
    bytes[20..28].copy_from_slice(&(payload as u64).to_le_bytes());
    Ok(bytes)
}

/// The bytes of a message: its header, its body and its payload.
///
/// # Errors
/// As [`header`].
pub fn encode(kind: Kind, id: u64, body: &[u8], payload: &[u8]) -> Result<Vec<u8>, WireError> {
    let header = header(kind, id, body.len(), payload.len())?;
    let mut bytes = Vec::with_capacity(HEADER + body.len() + payload.len());
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(body);
    bytes.extend_from_slice(payload);
    Ok(bytes)
}

/// Write a message, and see it on its way.
///
/// # Errors
/// As [`header`]; or it cannot be written.
pub fn write<W: Write>(
    out: &mut W,
    kind: Kind,
    id: u64,
    body: &[u8],
    payload: &[u8],
) -> Result<(), WireError> {
    let header = header(kind, id, body.len(), payload.len())?;
    out.write_all(&header)?;
    out.write_all(body)?;
    out.write_all(payload)?;
    out.flush()?;
    Ok(())
}

/// Read into `bytes` until it is full or there is no more; how many bytes were read.
fn fill<R: Read>(input: &mut R, bytes: &mut [u8]) -> io::Result<usize> {
    let mut read = 0;
    while read < bytes.len() {
        match input.read(&mut bytes[read..]) {
            Ok(0) => break,
            Ok(more) => read += more,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(read)
}

/// Read the header of the next message, and what a later version put after it.
///
/// # Errors
/// The other end closed, before the message ([`WireError::Closed`]) or within it; the pipe
/// failed; or what was read is no header.
pub fn read_header<R: Read>(input: &mut R) -> Result<Header, WireError> {
    let mut bytes = [0_u8; HEADER];
    match fill(input, &mut bytes)? {
        0 => return Err(WireError::Closed),
        HEADER => {}
        _ => return Err(WireError::Truncated),
    }
    let (magic, rest) = bytes.split_at(4);
    if magic != MAGIC {
        return Err(WireError::Magic([magic[0], magic[1], magic[2], magic[3]]));
    }
    let length = u16::from_le_bytes([rest[2], rest[3]]);
    if usize::from(length) < HEADER || usize::from(length) > LONGEST_HEADER {
        return Err(WireError::HeaderLength(length));
    }
    let mut id = [0_u8; 8];
    id.copy_from_slice(&rest[4..12]);
    let mut body = [0_u8; 4];
    body.copy_from_slice(&rest[12..16]);
    let mut payload = [0_u8; 8];
    payload.copy_from_slice(&rest[16..24]);
    skip(input, u64::from(length) - HEADER as u64)?;
    Ok(Header {
        kind: Kind::of(rest[0]),
        code: rest[0],
        flags: rest[1],
        id: u64::from_le_bytes(id),
        body: u32::from_le_bytes(body),
        payload: u64::from_le_bytes(payload),
    })
}

/// Read exactly `length` bytes.
///
/// # Errors
/// The other end closed before them all ([`WireError::Truncated`]); the pipe failed; or they
/// are more than this machine can hold at once.
pub fn read_exactly<R: Read>(input: &mut R, length: u64) -> Result<Vec<u8>, WireError> {
    let most = usize::MAX as u64;
    let size = usize::try_from(length).map_err(|_| WireError::Payload { length, most })?;
    let mut bytes = vec![0_u8; size];
    if fill(input, &mut bytes)? != size {
        return Err(WireError::Truncated);
    }
    Ok(bytes)
}

/// Read `length` bytes and let them go.
///
/// # Errors
/// The other end closed before them all; or the pipe failed.
pub fn skip<R: Read>(input: &mut R, length: u64) -> Result<(), WireError> {
    let mut left = length;
    let mut bytes = [0_u8; 4096];
    while left > 0 {
        let now = usize::try_from(left).map_or(bytes.len(), |left| left.min(bytes.len()));
        if fill(input, &mut bytes[..now])? != now {
            return Err(WireError::Truncated);
        }
        left -= now as u64;
    }
    Ok(())
}

/// Read the next message whole, whose body may be of `most_body` bytes at most and its payload
/// of `most_payload`. Neither is read where its header says more.
///
/// # Errors
/// As [`read_header`] and [`read_exactly`]; or its body or its payload is longer than it may
/// be.
pub fn read<R: Read>(
    input: &mut R,
    most_body: u32,
    most_payload: u64,
) -> Result<Message, WireError> {
    let header = read_header(input)?;
    if header.body > most_body {
        return Err(WireError::Body {
            length: u64::from(header.body),
            most: u64::from(most_body),
        });
    }
    if header.payload > most_payload {
        return Err(WireError::Payload {
            length: header.payload,
            most: most_payload,
        });
    }
    let body = read_exactly(input, u64::from(header.body))?;
    let payload = read_exactly(input, header.payload)?;
    Ok(Message {
        header,
        body,
        payload,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn message(kind: Kind, id: u64, body: &[u8], payload: &[u8]) -> Vec<u8> {
        encode(kind, id, body, payload).unwrap()
    }

    #[test]
    fn a_message_of_every_kind_is_read_as_it_was_written() {
        for kind in [Kind::Request, Kind::Reply, Kind::Error, Kind::Event] {
            assert_eq!(Kind::of(kind.code()), Some(kind));
            let body = br#"{"method": "frame"}"#;
            let payload: Vec<u8> = (0..=255).collect();
            let mut written = Vec::new();
            write(&mut written, kind, 0x0102_0304_0506_0708, body, &payload).unwrap();
            assert_eq!(
                written,
                message(kind, 0x0102_0304_0506_0708, body, &payload)
            );
            let got = read(&mut Cursor::new(&written), LONGEST_BODY, 256).unwrap();
            assert_eq!(got.header.kind, Some(kind));
            assert_eq!(got.header.id, 0x0102_0304_0506_0708);
            assert_eq!((got.body.as_slice(), &got.payload), (&body[..], &payload));
        }
        assert_eq!(Kind::of(0), None);
        assert_eq!(Kind::of(5), None);
    }

    #[test]
    fn the_header_is_laid_out_as_the_protocol_says() {
        let bytes = message(Kind::Reply, 7, b"{}", &[9, 9, 9]);
        assert_eq!(
            bytes,
            [
                b'C', b'L', b'B', b'P', 2, 0, 28, 0, 7, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0,
                0, 0, 0, 0, 0, b'{', b'}', 9, 9, 9
            ]
        );
    }

    #[test]
    fn messages_are_read_one_after_another_until_the_other_end_closes() {
        let mut bytes = message(Kind::Request, 1, b"{}", b"");
        bytes.extend(message(Kind::Event, 0, br#"{"event": "log"}"#, b""));
        let mut input = Cursor::new(&bytes);
        assert_eq!(read(&mut input, 64, 0).unwrap().header.id, 1);
        assert_eq!(
            read(&mut input, 64, 0).unwrap().header.kind,
            Some(Kind::Event)
        );
        assert!(matches!(read(&mut input, 64, 0), Err(WireError::Closed)));
    }

    #[test]
    fn a_message_cut_short_anywhere_is_named_so_and_nothing_panics() {
        let whole = message(
            Kind::Reply,
            3,
            br#"{"width": 2}"#,
            &[1, 2, 3, 4, 5, 6, 7, 8],
        );
        for length in 1..whole.len() {
            let cut = &whole[..length];
            assert!(
                matches!(
                    read(&mut Cursor::new(cut), 64, 64),
                    Err(WireError::Truncated)
                ),
                "cut to {length} bytes"
            );
        }
        assert!(matches!(
            read(&mut Cursor::new(&whole[..0]), 64, 64),
            Err(WireError::Closed)
        ));
    }

    #[test]
    fn what_does_not_begin_as_a_message_is_refused() {
        let mut bytes = message(Kind::Reply, 3, b"{}", b"");
        bytes[0] = b'{';
        assert!(matches!(
            read(&mut Cursor::new(&bytes), 64, 0),
            Err(WireError::Magic([b'{', b'L', b'B', b'P']))
        ));
        // A line of text that a library wrote to stdout, where messages are.
        let text = b"Blackmagic RAW SDK 6.0 initialised on CUDA\n";
        assert!(matches!(
            read(&mut Cursor::new(&text[..]), 64, 0),
            Err(WireError::Magic(_))
        ));
    }

    #[test]
    fn a_body_or_a_payload_over_what_was_asked_is_refused_before_it_is_read() {
        // A header that says 4 GiB of body and 1 EiB of payload, with nothing after it: were
        // either length believed, reading it would fail for want of memory, or of bytes.
        let mut lying = message(Kind::Reply, 3, b"", b"");
        lying[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        lying[20..28].copy_from_slice(&(1_u64 << 60).to_le_bytes());
        assert!(matches!(
            read(&mut Cursor::new(&lying), LONGEST_BODY, 1 << 20),
            Err(WireError::Body { length, most }) if length == u64::from(u32::MAX) && most == u64::from(LONGEST_BODY)
        ));
        lying[16..20].copy_from_slice(&0_u32.to_le_bytes());
        assert!(matches!(
            read(&mut Cursor::new(&lying), LONGEST_BODY, 1 << 20),
            Err(WireError::Payload { length, most }) if length == 1 << 60 && most == 1 << 20
        ));
        // One byte over is over.
        let over = message(Kind::Reply, 3, b"{}", &[0; 9]);
        assert!(matches!(
            read(&mut Cursor::new(&over), 2, 8),
            Err(WireError::Payload { length: 9, most: 8 })
        ));
        assert!(matches!(
            read(&mut Cursor::new(&over), 1, 9),
            Err(WireError::Body { length: 2, most: 1 })
        ));
        assert!(read(&mut Cursor::new(&over), 2, 9).is_ok());
    }

    #[test]
    fn a_longer_header_of_a_later_version_is_skipped_and_a_kind_that_is_not_known_is_kept_apart() {
        let mut bytes = message(Kind::Reply, 3, b"{}", &[5]);
        // 4 more bytes of header, and a kind of a later version.
        bytes[4] = 9;
        bytes[5] = 0x80;
        bytes[6..8].copy_from_slice(&32_u16.to_le_bytes());
        for (at, byte) in [0xaa, 0xbb, 0xcc, 0xdd].into_iter().enumerate() {
            bytes.insert(HEADER + at, byte);
        }
        let got = read(&mut Cursor::new(&bytes), 64, 64).unwrap();
        assert_eq!((got.header.kind, got.header.code), (None, 9));
        assert_eq!(got.header.flags, 0x80);
        assert_eq!(
            (got.body.as_slice(), got.payload.as_slice()),
            (&b"{}"[..], &[5_u8][..])
        );
        // A header shorter than a header, or longer than any may be, is none.
        for length in [0_u16, 27, 257, u16::MAX] {
            let mut bytes = message(Kind::Reply, 3, b"{}", b"");
            bytes[6..8].copy_from_slice(&length.to_le_bytes());
            assert!(
                matches!(
                    read_header(&mut Cursor::new(&bytes)),
                    Err(WireError::HeaderLength(found)) if found == length
                ),
                "{length}"
            );
        }
    }

    #[test]
    fn bytes_are_skipped_without_being_kept() {
        let bytes = vec![7_u8; 10_000];
        let mut input = Cursor::new(&bytes);
        skip(&mut input, 9_999).unwrap();
        assert_eq!(input.position(), 9_999);
        assert!(matches!(skip(&mut input, 2), Err(WireError::Truncated)));
    }
}
