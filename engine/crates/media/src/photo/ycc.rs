//! A picture of Y'CbCr made R'G'B', on the processor, as the compositor makes it on the card
//! (`compose/src/yuv.wgsl`): each sample of chroma where its siting says it lies, blended between
//! the four about a pixel, and Y'CbCr made R'G'B' by the matrix and the range of the picture.

use columbina_model::ColorRange;

use crate::native::float_of_half;
use crate::{NativePicture, PictureFormat};

/// The R', G' and B' of each pixel of a picture, from 0 to 1 as words of 16 bits at full scale
/// (what is beyond 0..1 is held to it), row by row from the top: three words a pixel.
#[allow(
    clippy::similar_names,
    reason = "the coefficients that take green from Cb and from Cr"
)]
pub(crate) fn rgb16(picture: &NativePicture) -> Vec<u16> {
    let (width, height) = (picture.width as usize, picture.height as usize);
    let mut rgb = Vec::with_capacity(width * height * 3);
    let word = |value: f64| {
        // From 0 to 65535, so that it fits.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "held to 0..1 first"
        )]
        let word = (value.clamp(0.0, 1.0) * 65535.0).round() as u16;
        word
    };
    if picture.format.is_rgb() {
        let [black, range] = rgb_levels(picture);
        for y in 0..picture.height {
            for x in 0..picture.width {
                let values = picture.rgba(x, y);
                for value in &values[..3] {
                    let unit = if picture.format == PictureFormat::RgbaF16 {
                        f64::from(float_of_half(*value))
                    } else {
                        (f64::from(*value) / 65535.0 - black) / range
                    };
                    rgb.push(word(unit));
                }
            }
        }
        return rgb;
    }
    let reader = Reader::of(picture);
    let [to_r, from_cb_g, from_cr_g, to_b] = coefficients(picture);
    for y in 0..height {
        for x in 0..width {
            let (luma, cb, cr) = reader.at(x, y);
            rgb.push(word(luma + to_r * cr));
            rgb.push(word(luma - from_cb_g * cb - from_cr_g * cr));
            rgb.push(word(luma + to_b * cb));
        }
    }
    rgb
}

/// What Cr and Cb (from -0.5 to 0.5) are multiplied by for R', G' and B': R' from Cr, G' from
/// Cb, G' from Cr (both taken away), B' from Cb.
fn coefficients(picture: &NativePicture) -> [f64; 4] {
    let (kr, kb) = picture.matrix.coefficients();
    let kg = 1.0 - kr - kb;
    [
        2.0 * (1.0 - kr),
        2.0 * kb * (1.0 - kb) / kg,
        2.0 * kr * (1.0 - kr) / kg,
        2.0 * (1.0 - kb),
    ]
}

/// Of R'G'B'A of integers, the code of black and the range of codes to white, as fractions of
/// the most: 0 and 1 of full range; `16 · 2^(bits − 8)` and `219 · 2^(bits − 8)` of limited.
fn rgb_levels(picture: &NativePicture) -> [f64; 2] {
    if picture.range == ColorRange::Full || picture.format == PictureFormat::RgbaF16 {
        return [0.0, 1.0];
    }
    let [black, range, _, _] = levels(picture.range, picture.bits);
    let most = 2f64.powi(i32::from(picture.bits)) - 1.0;
    [black / most, range / most]
}

/// The codes of black, of the range of luma from black to white, of no colour, and of the range
/// of chroma, in codes of `bits` bits.
fn levels(range: ColorRange, bits: u8) -> [f64; 4] {
    let scale = 2f64.powi(i32::from(bits) - 8);
    if range == ColorRange::Full {
        let most = 2f64.powi(i32::from(bits)) - 1.0;
        [0.0, most, 128.0 * scale, most]
    } else {
        [16.0 * scale, 219.0 * scale, 128.0 * scale, 224.0 * scale]
    }
}

/// Reads the Y', Cb and Cr of a picture at each pixel, chroma blended where it lies.
struct Reader<'a> {
    picture: &'a NativePicture,
    /// How far chroma is halved across and down, as powers of 2.
    shift: (u32, u32),
    /// Where the first sample of chroma lies, in pixels of luma: across and down.
    siting: (f64, f64),
    levels: [f64; 4],
}

impl<'a> Reader<'a> {
    fn of(picture: &'a NativePicture) -> Self {
        let shift = picture.format.chroma_shift();
        // As `compose::yuv::siting`: of 4:2:0 "left" (and what says nothing) on the first column
        // of its pair and halfway down, "center" halfway across too, the "top" and "bottom" ones
        // on the first or the second row; of 4:2:2 only across; of 4:4:4 nothing.
        let centred = matches!(picture.chroma_location, 2 | 4 | 6);
        let across = if shift.0 > 0 && centred { 0.5 } else { 0.0 };
        let down = if shift.1 == 0 {
            0.0
        } else {
            match picture.chroma_location {
                3 | 4 => 0.0,
                5 | 6 => 1.0,
                _ => 0.5,
            }
        };
        Self {
            picture,
            shift,
            siting: (across, down),
            levels: levels(picture.range, picture.bits),
        }
    }

    /// The code of a sample of a plane, at sample `at` of it.
    fn code(&self, plane: &[u8], at: usize) -> f64 {
        if self.picture.format == PictureFormat::Nv12 {
            f64::from(plane[at])
        } else {
            let word = u16::from_le_bytes([plane[2 * at], plane[2 * at + 1]]);
            f64::from(word >> (16 - u32::from(self.picture.bits)))
        }
    }

    /// Cb and Cr of the sample of chroma at column `x` and row `y` of its plane, held to it.
    fn chroma_at(&self, x: i64, y: i64) -> (f64, f64) {
        let (columns, rows) = self.picture.chroma_size();
        let x = usize::try_from(x.clamp(0, i64::from(columns) - 1)).unwrap_or(0);
        let y = usize::try_from(y.clamp(0, i64::from(rows) - 1)).unwrap_or(0);
        let row = y * self.picture.chroma_stride / self.picture.format.bytes();
        (
            self.code(&self.picture.chroma, row + 2 * x),
            self.code(&self.picture.chroma, row + 2 * x + 1),
        )
    }

    /// Y' from 0 to 1, and Cb and Cr about 0, at pixel `(x, y)`.
    fn at(&self, x: usize, y: usize) -> (f64, f64, f64) {
        let [black, luma_range, middle, chroma_range] = self.levels;
        let luma = self.code(
            &self.picture.luma,
            y * self.picture.luma_stride / self.picture.format.bytes() + x,
        );
        // Where the pixel is in the plane of chroma, in its samples.
        #[allow(clippy::cast_precision_loss, reason = "sizes of pictures")]
        let place =
            |at: usize, shift: u32, siting: f64| (at as f64 - siting) / f64::from(1_u32 << shift);
        let across = place(x, self.shift.0, self.siting.0);
        let down = place(y, self.shift.1, self.siting.1);
        let (left, top) = (across.floor(), down.floor());
        let (right_share, bottom_share) = (across - left, down - top);
        #[allow(clippy::cast_possible_truncation, reason = "places within a picture")]
        let (left, top) = (left as i64, top as i64);
        let mix = |a: (f64, f64), b: (f64, f64), share: f64| {
            (a.0 + (b.0 - a.0) * share, a.1 + (b.1 - a.1) * share)
        };
        let upper = mix(
            self.chroma_at(left, top),
            self.chroma_at(left + 1, top),
            right_share,
        );
        let lower = mix(
            self.chroma_at(left, top + 1),
            self.chroma_at(left + 1, top + 1),
            right_share,
        );
        let (cb, cr) = mix(upper, lower, bottom_share);
        (
            (luma - black) / luma_range,
            (cb - middle) / chroma_range,
            (cr - middle) / chroma_range,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::YuvMatrix;

    /// A picture of NV12 of `width` × `height`, every sample of luma `luma` and of chroma `cb`
    /// and `cr`, of the range and matrix given.
    fn flat(width: u32, height: u32, codes: [u8; 3], range: ColorRange) -> NativePicture {
        let (columns, rows) = (width.div_ceil(2) as usize, height.div_ceil(2) as usize);
        let stride = columns * 2;
        let mut chroma = Vec::new();
        for _ in 0..columns * rows {
            chroma.extend_from_slice(&[codes[1], codes[2]]);
        }
        NativePicture {
            width,
            height,
            format: PictureFormat::Nv12,
            bits: 8,
            matrix: YuvMatrix::Bt601,
            range,
            chroma_location: 1,
            luma: vec![codes[0]; stride * height as usize],
            chroma,
            luma_stride: stride,
            chroma_stride: stride,
            ..NativePicture::default()
        }
    }

    #[test]
    fn white_black_and_grey_of_either_range_are_made_r_g_b_exactly() {
        let one = |codes, range| {
            let rgb = rgb16(&flat(2, 2, codes, range));
            assert_eq!(rgb.len(), 12);
            [rgb[0], rgb[1], rgb[2]]
        };
        assert_eq!(one([235, 128, 128], ColorRange::Limited), [65535; 3]);
        assert_eq!(one([16, 128, 128], ColorRange::Limited), [0; 3]);
        assert_eq!(one([255, 128, 128], ColorRange::Full), [65535; 3]);
        assert_eq!(one([0, 128, 128], ColorRange::Full), [0; 3]);
        // Beyond white and black is held to them.
        assert_eq!(one([250, 128, 128], ColorRange::Limited), [65535; 3]);
    }

    #[test]
    fn red_of_bt_601_of_full_range_is_red() {
        // R' = 1, G' = B' = 0 by BT.601: Y' = 0.299, Cb = −0.1687, Cr = 0.5.
        let codes = [76, 85, 255];
        let rgb = rgb16(&flat(4, 4, codes, ColorRange::Full));
        let near = |value: u16, wanted: u16| value.abs_diff(wanted) <= 600;
        assert!(
            near(rgb[0], 65535) && near(rgb[1], 0) && near(rgb[2], 0),
            "{:?}",
            &rgb[..3]
        );
    }

    #[test]
    fn chroma_is_blended_between_its_samples_where_it_lies() {
        // Two samples of chroma across (4:2:0 of 4 × 2, sited left): Cr from 128 to 228. A pixel
        // on the first sample takes it; the one between the two takes their mean.
        let mut picture = flat(4, 2, [128, 128, 128], ColorRange::Full);
        picture.chroma[3] = 228;
        let reader = Reader::of(&picture);
        let (_, _, first) = reader.at(0, 0);
        let (_, _, between) = reader.at(1, 0);
        let (_, _, second) = reader.at(2, 0);
        let unit = |code: f64| (code - 128.0) / 255.0;
        assert!((first - unit(128.0)).abs() < 1e-12);
        assert!((between - unit(178.0)).abs() < 1e-12);
        assert!((second - unit(228.0)).abs() < 1e-12);
    }
}
