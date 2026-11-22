//! What an entry holds: the picture of a frame, as [`crate::Entry::payload`] takes it and
//! [`crate::Store::read`] gives it back. The store checks the whole of it against its header
//! (its length and its CRC) and knows nothing of what is in it; this is what is in it.
//!
//! A picture is what the compositor gave back of a frame (`columbina_compose::Ready`): half
//! floats of R, G, B and A, premultiplied, as the card stores them, nothing clamped or
//! rounded; and, of the picture of the source side of a clip, the size of the composition that
//! it is fitted by and two things that it says of its source.
//!
//! [`Format::Lossless`] keeps them to the bit: a small header, then the half floats, R, G and B
//! of each pixel and its A where the picture is not wholly opaque (an opaque one is kept
//! without its alphas, which are all 1 and are given back so). Nothing is compressed: whether
//! it pays is to be measured first (the research, Q2). [`Format::Lossy`] is the 10-bit format
//! of the settings (ProRes or `DNxHR` through the encoder of the engine), which is not made yet:
//! asked for, it is refused as such ([`PayloadError::NotYet`]).
//!
//! The header, little end first:
//!
//! | bytes | what |
//! |---|---|
//! | 8 | `CLMBPICT` |
//! | 4 | the version of the layout, [`LAYOUT`] |
//! | 4, 4 | the width and the height |
//! | 1 | the channels kept: 3 (R, G, B) or 4 (R, G, B, A) |
//! | 1 | the compression: 0, none |
//! | 1 | what the picture says of its source: 1 where its input transform was done before its composition, 2 where its source is a picture of media |
//! | 1 | 0 |
//! | 4, 4 | the size that it is fitted by |
//!
//! and then `width × height × channels` half floats, row after row from the top.

use crate::store::Format;

/// What the payload of a picture begins with.
const MAGIC: &[u8; 8] = b"CLMBPICT";

/// The version of the layout of a payload: raised whenever it changes, and a payload of
/// another is not read.
pub const LAYOUT: u32 = 1;

/// How long the header of a payload is.
const HEADER: usize = 32;

/// A half float of 1: the alpha of an opaque pixel.
const OPAQUE_ALPHA: u16 = 0x3C00;

/// The flag of a picture whose input transform was done before its composition.
const EARLY: u8 = 1;

/// The flag of a picture whose source is a picture of media.
const MEDIA: u8 = 2;

/// The picture of a frame of an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its size in pixels.
    pub width: u32,
    pub height: u32,
    /// R, G, B and A of each pixel, `width × 4` a row, rows from the top down: IEEE 754
    /// binary16, premultiplied, as the card stores them.
    pub halves: Vec<u16>,
    /// The size that it is fitted to the canvas by: of the picture of the source side of a
    /// clip, the size of its composition; of a span, the size of the timeline.
    pub nominal: (u32, u32),
    /// Of the picture of the source side of a clip, whether the input transform of the layer
    /// was done to its source before its composition.
    pub early: bool,
    /// Of the picture of the source side of a clip, whether its source is a picture of media
    /// (else a title or a colour).
    pub media: bool,
}

impl Picture {
    /// Whether it holds four half floats for each of its pixels.
    #[must_use]
    pub fn holds_its_size(&self) -> bool {
        u64::from(self.width) * u64::from(self.height) * 4 == self.halves.len() as u64
    }

    /// Whether every pixel of it is opaque.
    #[must_use]
    pub fn is_opaque(&self) -> bool {
        self.halves
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == OPAQUE_ALPHA)
    }
}

/// Why a picture cannot be made a payload, or a payload a picture.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PayloadError {
    /// The format is not made yet.
    #[error("pictures are not kept in the {0:?} format yet")]
    NotYet(Format),
    /// The picture does not hold four half floats for each of its pixels, or has none.
    #[error("a picture of {width}×{height} holds {halves} half floats")]
    Size {
        width: u32,
        height: u32,
        halves: usize,
    },
    /// The payload is not that of a picture of this layout: too short, another beginning,
    /// another version, channels or a compression that there are not.
    #[error("the payload is not that of a picture: {0}")]
    Layout(&'static str),
    /// The payload does not hold what its header says.
    #[error("the payload holds {held} bytes of pixels, and its header says {said}")]
    Length { held: u64, said: u64 },
}

/// `picture` as an entry in `format` holds it.
///
/// # Errors
/// The format is not made yet, or the picture does not hold its size.
pub fn encode(picture: &Picture, format: Format) -> Result<Vec<u8>, PayloadError> {
    if format != Format::Lossless {
        return Err(PayloadError::NotYet(format));
    }
    if picture.width == 0 || picture.height == 0 || !picture.holds_its_size() {
        return Err(PayloadError::Size {
            width: picture.width,
            height: picture.height,
            halves: picture.halves.len(),
        });
    }
    let opaque = picture.is_opaque();
    let channels: u8 = if opaque { 3 } else { 4 };
    let kept = picture.halves.len() / 4 * usize::from(channels);
    let mut bytes = Vec::with_capacity(HEADER + kept * 2);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&LAYOUT.to_le_bytes());
    bytes.extend_from_slice(&picture.width.to_le_bytes());
    bytes.extend_from_slice(&picture.height.to_le_bytes());
    bytes.push(channels);
    bytes.push(0);
    bytes.push((u8::from(picture.early) * EARLY) | (u8::from(picture.media) * MEDIA));
    bytes.push(0);
    bytes.extend_from_slice(&picture.nominal.0.to_le_bytes());
    bytes.extend_from_slice(&picture.nominal.1.to_le_bytes());
    for pixel in picture.halves.as_chunks::<4>().0 {
        let shown = if opaque { &pixel[..3] } else { &pixel[..] };
        for half in shown {
            bytes.extend_from_slice(&half.to_le_bytes());
        }
    }
    Ok(bytes)
}

/// The number of 4 bytes at `at` of `bytes`, which are long enough.
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let mut word = [0u8; 4];
    word.copy_from_slice(&bytes[at..at + 4]);
    u32::from_le_bytes(word)
}

/// The picture that `bytes`, what an entry in `format` holds, is.
///
/// # Errors
/// The format is not made yet; the payload is not that of a picture of this layout, or does
/// not hold what its header says.
pub fn decode(bytes: &[u8], format: Format) -> Result<Picture, PayloadError> {
    if format != Format::Lossless {
        return Err(PayloadError::NotYet(format));
    }
    if bytes.len() < HEADER {
        return Err(PayloadError::Layout("it is shorter than its header"));
    }
    if &bytes[..8] != MAGIC {
        return Err(PayloadError::Layout("it begins otherwise"));
    }
    if u32_at(bytes, 8) != LAYOUT {
        return Err(PayloadError::Layout("it is of another version"));
    }
    let width = u32_at(bytes, 12);
    let height = u32_at(bytes, 16);
    let channels = bytes[20];
    if channels != 3 && channels != 4 {
        return Err(PayloadError::Layout("its channels are neither 3 nor 4"));
    }
    if bytes[21] != 0 {
        return Err(PayloadError::Layout(
            "it is compressed in a way there is not",
        ));
    }
    let flags = bytes[22];
    let nominal = (u32_at(bytes, 24), u32_at(bytes, 28));
    let pixels = &bytes[HEADER..];
    let said = u64::from(width) * u64::from(height) * u64::from(channels) * 2;
    if width == 0 || height == 0 || said != pixels.len() as u64 {
        return Err(PayloadError::Length {
            held: pixels.len() as u64,
            said,
        });
    }
    let mut halves = Vec::with_capacity(pixels.len() / usize::from(channels) * 2);
    for pixel in pixels.chunks_exact(usize::from(channels) * 2) {
        for half in pixel.as_chunks::<2>().0 {
            halves.push(u16::from_le_bytes(*half));
        }
        if channels == 3 {
            halves.push(OPAQUE_ALPHA);
        }
    }
    Ok(Picture {
        width,
        height,
        halves,
        nominal,
        early: flags & EARLY != 0,
        media: flags & MEDIA != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Half floats that are each kept as they are: 0 and its negative, the least and the
    /// greatest finite, a value below the least normal, infinities, numbers that are none
    /// (quiet and signalling), and values beyond 1.
    const SPECIAL: [u16; 12] = [
        0x0000, 0x8000, 0x0001, 0x03FF, 0x7BFF, 0xFBFF, 0x7C00, 0xFC00, 0x7E00, 0x7C01, 0x4400,
        0xC400,
    ];

    /// A picture of `width` × `height` whose colours run through [`SPECIAL`] and every other
    /// value, its alphas `alpha` of each pixel.
    fn picture(width: u32, height: u32, alpha: impl Fn(usize) -> u16) -> Picture {
        let pixels = (width * height) as usize;
        let mut halves = Vec::with_capacity(pixels * 4);
        for at in 0..pixels {
            for channel in 0..3 {
                let n = at * 3 + channel;
                let half = SPECIAL
                    .get(n)
                    .copied()
                    .unwrap_or_else(|| u16::try_from((n * 2_654_435_761) % 65_536).unwrap());
                halves.push(half);
            }
            halves.push(alpha(at));
        }
        Picture {
            width,
            height,
            halves,
            nominal: (width * 2, height * 2),
            early: true,
            media: false,
        }
    }

    #[test]
    fn an_opaque_picture_is_kept_without_its_alphas_and_given_back_to_the_bit() {
        let opaque = picture(7, 5, |_| OPAQUE_ALPHA);
        let bytes = encode(&opaque, Format::Lossless).unwrap();
        assert_eq!(bytes.len(), HEADER + 7 * 5 * 3 * 2);
        assert_eq!(decode(&bytes, Format::Lossless).unwrap(), opaque);
    }

    #[test]
    fn a_picture_with_alpha_is_kept_whole_and_given_back_to_the_bit() {
        let alphas = picture(6, 4, |at| [0x0000, 0x3800, 0x3C00, 0x3BFF][at % 4]);
        let bytes = encode(&alphas, Format::Lossless).unwrap();
        assert_eq!(bytes.len(), HEADER + 6 * 4 * 4 * 2);
        assert_eq!(decode(&bytes, Format::Lossless).unwrap(), alphas);
    }

    #[test]
    fn what_a_picture_says_of_its_source_is_given_back() {
        for (early, media) in [(false, false), (true, false), (false, true), (true, true)] {
            let said = Picture {
                early,
                media,
                nominal: (1920, 1080),
                ..picture(2, 2, |_| OPAQUE_ALPHA)
            };
            let bytes = encode(&said, Format::Lossless).unwrap();
            let back = decode(&bytes, Format::Lossless).unwrap();
            assert_eq!(
                (back.early, back.media, back.nominal),
                (early, media, (1920, 1080))
            );
        }
    }

    #[test]
    fn the_lossy_format_is_not_made_yet() {
        let opaque = picture(2, 2, |_| OPAQUE_ALPHA);
        assert_eq!(
            encode(&opaque, Format::Lossy),
            Err(PayloadError::NotYet(Format::Lossy))
        );
        let bytes = encode(&opaque, Format::Lossless).unwrap();
        assert_eq!(
            decode(&bytes, Format::Lossy),
            Err(PayloadError::NotYet(Format::Lossy))
        );
    }

    #[test]
    fn a_picture_that_does_not_hold_its_size_is_not_written() {
        let mut short = picture(3, 3, |_| OPAQUE_ALPHA);
        short.halves.pop();
        assert!(matches!(
            encode(&short, Format::Lossless),
            Err(PayloadError::Size { .. })
        ));
        let empty = Picture {
            width: 0,
            height: 0,
            halves: Vec::new(),
            nominal: (0, 0),
            early: false,
            media: false,
        };
        assert!(matches!(
            encode(&empty, Format::Lossless),
            Err(PayloadError::Size { .. })
        ));
    }

    #[test]
    fn a_payload_cut_short_or_changed_in_its_header_is_refused() {
        let bytes = encode(&picture(4, 3, |_| OPAQUE_ALPHA), Format::Lossless).unwrap();
        let refused = |bytes: &[u8]| decode(bytes, Format::Lossless).is_err();
        assert!(refused(&bytes[..HEADER - 1]));
        assert!(refused(&bytes[..bytes.len() - 1]));
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(refused(&longer));
        for (at, value) in [(0, b'X'), (8, 2), (20, 5), (21, 1), (12, 5)] {
            let mut changed = bytes.clone();
            changed[at] = value;
            assert!(refused(&changed), "byte {at} made {value}");
        }
    }
}
