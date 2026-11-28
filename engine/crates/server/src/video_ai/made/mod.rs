//! Pictures made by models of the pictures of media (video spec §10): Speed Warp's in-betweens,
//! the Smooth Cut's morphs and the denoised pictures of `UltraNR`, kept in the series of the
//! derived cache as [`Picture`]s and drawn as pictures of their file (`Source::Picture`), so that
//! the compositor draws them as it draws any picture. The jobs that make them, and the scaled
//! files of Super Scale, are the modules below.

pub mod speed_warp;
pub mod super_scale;
pub mod ultra_nr;

use columbina_media::photo::half;
use columbina_media::{NativePicture, PictureFormat};
use columbina_pixels::Plane;

/// What the bytes of a made picture begin with.
const MAGIC: &[u8; 8] = b"CLMBMADE";

/// The bytes before the halves: the magic, the width and the height.
const HEADER: usize = 16;

/// 1 as a half float: the alpha of every pixel of a made picture, which is opaque.
const ONE: u16 = 0x3c00;

/// A picture made by a model, as the series keep it: R'G'B' half floats of the source's coding
/// (three a pixel: it is opaque, and no alpha is kept), at the size and in the orientation of the
/// picture of its file.
#[allow(
    dead_code,
    reason = "made and drawn by Speed Warp, the Smooth Cut and UltraNR, which V2-09 and V2-10 \
              write in wave 2"
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// R, G and B of each pixel, row after row, each the bits of a half float (IEEE 754
    /// binary16).
    pub halves: Vec<u16>,
}

#[allow(
    dead_code,
    reason = "made and drawn by Speed Warp, the Smooth Cut and UltraNR, which V2-09 and V2-10 \
              write in wave 2"
)]
impl Picture {
    /// The picture of R'G'B'A from 0 to 1 (`media_io::coded`'s layout): its alpha is dropped.
    #[must_use]
    pub fn of(plane: &Plane<[f32; 4]>) -> Picture {
        let mut halves = Vec::with_capacity(plane.data.len() * 3);
        for &[red, green, blue, _] in &plane.data {
            halves.extend([half(red), half(green), half(blue)]);
        }
        Picture {
            width: plane.width,
            height: plane.height,
            halves,
        }
    }

    /// As the series keep it: `b"CLMBMADE"`, the width and the height as little-endian `u32`,
    /// then the halves, little-endian, R, G and B of each pixel.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEADER + 2 * self.halves.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&self.width.to_le_bytes());
        bytes.extend_from_slice(&self.height.to_le_bytes());
        for value in &self.halves {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    /// The picture that [`Picture::to_bytes`] wrote; none of bytes that are not one (another
    /// beginning, or not as many halves as its size says).
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Picture> {
        let (head, rest) = bytes.split_at_checked(HEADER)?;
        let (magic, size) = head.split_at(MAGIC.len());
        if magic != MAGIC {
            return None;
        }
        let (width, height) = size.split_at(4);
        let width = u32::from_le_bytes(width.try_into().ok()?);
        let height = u32::from_le_bytes(height.try_into().ok()?);
        let halves = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(3)?;
        if rest.len() != halves.checked_mul(2)? {
            return None;
        }
        let halves = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        Some(Picture {
            width,
            height,
            halves,
        })
    }

    /// As a picture of the file: [`PictureFormat::RgbaF16`], alpha 1 put back, of full range,
    /// with the frame and the mirroring of `like` (the picture of the file that it was made of),
    /// so that it is drawn where `like` is, by `Source::Picture` with the rotation of `like`'s
    /// layer. Pixels that its halves do not hold are black.
    #[must_use]
    pub fn native(&self, like: &NativePicture) -> NativePicture {
        let width = self.width as usize;
        let stride = (width * 8).next_multiple_of(64);
        let mut luma = vec![0_u8; stride * self.height as usize];
        let one = ONE.to_le_bytes();
        if width > 0 {
            let pixels = self.halves.as_chunks::<3>().0;
            for (row, line) in luma.chunks_mut(stride).zip(pixels.chunks(width)) {
                for (into, &[red, green, blue]) in row.as_chunks_mut::<8>().0.iter_mut().zip(line) {
                    let [red_low, red_high] = red.to_le_bytes();
                    let [green_low, green_high] = green.to_le_bytes();
                    let [blue_low, blue_high] = blue.to_le_bytes();
                    *into = [
                        red_low, red_high, green_low, green_high, blue_low, blue_high, one[0],
                        one[1],
                    ];
                }
            }
        }
        NativePicture {
            frame: like.frame,
            width: self.width,
            height: self.height,
            format: PictureFormat::RgbaF16,
            bits: 16,
            range: columbina_model::ColorRange::Full,
            luma,
            luma_stride: stride,
            mirrored: like.mirrored,
            ..NativePicture::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use columbina_media::{NativePicture, PictureFormat};
    use columbina_pixels::Plane;

    use super::Picture;

    /// A picture of two pixels in a row: R'G'B' of 0, ½, 1 and of 1, 1, 1.
    fn two() -> Picture {
        Picture::of(&Plane {
            width: 2,
            height: 1,
            data: vec![[0.0, 0.5, 1.0, 0.25], [1.0, 1.0, 1.0, 0.0]],
        })
    }

    #[test]
    fn a_made_picture_keeps_the_r_g_b_of_a_plane_as_half_floats_and_drops_its_alpha() {
        let made = two();
        assert_eq!((made.width, made.height), (2, 1));
        assert_eq!(made.halves, [0, 0x3800, 0x3c00, 0x3c00, 0x3c00, 0x3c00]);
    }

    #[test]
    fn a_made_picture_is_read_back_as_it_was_written_and_nothing_else_is_read_as_one() {
        let made = two();
        let bytes = made.to_bytes();
        assert_eq!(&bytes[..8], b"CLMBMADE");
        assert_eq!(bytes.len(), 16 + 2 * 6);
        assert_eq!(Picture::from_bytes(&bytes), Some(made));
        // Short of a half, or of another beginning, it is none.
        assert_eq!(Picture::from_bytes(&bytes[..bytes.len() - 1]), None);
        let mut other = bytes;
        other[0] = b'X';
        assert_eq!(Picture::from_bytes(&other), None);
        assert_eq!(Picture::from_bytes(b"CLMB"), None);
    }

    #[test]
    fn a_made_picture_is_drawn_as_an_opaque_picture_of_half_floats_where_its_file_is() {
        let like = NativePicture {
            frame: 41,
            width: 2,
            height: 1,
            mirrored: true,
            ..NativePicture::default()
        };
        let native = two().native(&like);
        assert_eq!(native.format, PictureFormat::RgbaF16);
        assert_eq!((native.width, native.height, native.bits), (2, 1, 16));
        assert_eq!((native.frame, native.mirrored), (41, true));
        assert_eq!(native.range, columbina_model::ColorRange::Full);
        assert_eq!(native.luma_stride, 64);
        assert_eq!(native.luma.len(), 64);
        // R, G, B and an alpha of 1, little-endian, a pixel after the other.
        assert_eq!(
            &native.luma[..16],
            &[0, 0, 0, 0x38, 0, 0x3c, 0, 0x3c, 0, 0x3c, 0, 0x3c, 0, 0x3c, 0, 0x3c]
        );
        assert_eq!(native.chroma, [] as [u8; 0]);
    }
}
