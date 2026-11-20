//! The light of the frames of a picture of PQ (SMPTE ST 2084), measured of each frame as it is
//! given to its encoder: Y'CbCr of 10 bits and limited range, made R'G'B' again by its matrix.
//!
//! A frame is counted once, into a [`Histogram`] of the greatest of the R', G' and B' of each of
//! its pixels (`maxRGB`), and everything else is read of that count: the light of the frame as
//! CTA-861.3 has it ([`Histogram::light`]), which [`ContentMeter`] gathers over a film into
//! `MaxCLL` and `MaxFALL`, and the statistics that the dynamic metadata of HDR Vivid carries
//! ([`crate::vivid::Statistics::of`]).
//!
//! # What is measured
//!
//! CTA-861.3 (Annex P) measures each pixel by the greatest of its linear R, G and B, in cd/m²,
//! not by its luminance: `MaxCLL` is the greatest of that over every pixel of every frame, and
//! `MaxFALL` the greatest over the frames of its mean over the pixels of a frame. So it is here.
//! The pixels are those of the whole frame that is encoded, bars and all, where the picture of
//! the timeline is fitted into a picture of another shape: the mean of such a frame is lower
//! than that of its picture alone.
//!
//! The frame is measured as the encoder is given it, after the output transform, at the size of
//! the file, with the chroma that the file has: each pixel takes the sample of chroma that it
//! lies in, none made of others. A code is counted to the 4095th of the range of PQ, the unit of
//! the statistics of HDR Vivid, which is a quarter of a code of 10 bits.

use crate::{ContentLight, NativePicture, Picture, PictureFormat, YuvMatrix};

/// How many codes a [`Histogram`] counts: those of 12 bits.
pub const BINS: usize = 4096;

/// The nits of a value of PQ (SMPTE ST 2084) from 0 to 1.
#[must_use]
pub fn pq_nits(value: f64) -> f64 {
    let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
    let (c1, c2, c3) = (
        3424.0 / 4096.0,
        2413.0 / 4096.0 * 32.0,
        2392.0 / 4096.0 * 32.0,
    );
    let p = value.clamp(0.0, 1.0).powf(1.0 / m2);
    10_000.0 * ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1)
}

/// The value of PQ, from 0 to 1, of `nits` (from 0 to 10000; what lies beyond is the nearest).
#[must_use]
pub fn pq_value(nits: f64) -> f64 {
    let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
    let (c1, c2, c3) = (
        3424.0 / 4096.0,
        2413.0 / 4096.0 * 32.0,
        2392.0 / 4096.0 * 32.0,
    );
    let y = (nits / 10_000.0).clamp(0.0, 1.0).powf(m1);
    ((c1 + c2 * y) / (1.0 + c3 * y)).powf(m2)
}

/// The light of one frame, in nits: the greatest of any channel of any of its pixels, and the
/// mean over its pixels of the greatest of their channels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameLight {
    pub most: f64,
    pub mean: f64,
}

/// The pixels of a frame of PQ, or of several, counted by the greatest of their R', G' and B':
/// `count(code)` pixels have it at `code / 4095` of the range of PQ.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histogram {
    counts: Vec<u64>,
    pixels: u64,
}

impl Default for Histogram {
    fn default() -> Self {
        Self::empty()
    }
}

/// A word of 10 bits at the top of 16, little-endian, at `at` of a plane.
fn word(plane: &[u8], at: usize) -> f64 {
    f64::from(u16::from_le_bytes([plane[at], plane[at + 1]]) >> 6)
}

/// The planes of a frame of Y'CbCr of 10 bits, as P010, P216 and P416 lay them out.
struct Planes<'a> {
    width: usize,
    height: usize,
    luma: &'a [u8],
    luma_stride: usize,
    chroma: &'a [u8],
    chroma_stride: usize,
    /// How far chroma is halved across and down, as powers of 2.
    shift: (u32, u32),
}

impl Planes<'_> {
    /// Whether the planes are as long as their size says, so that no pixel is read beyond them.
    fn whole(&self) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        let (across, down) = self.shift;
        let chroma_width = ((self.width - 1) >> across) + 1;
        let chroma_rows = ((self.height - 1) >> down) + 1;
        self.luma_stride >= self.width * 2
            && self.chroma_stride >= chroma_width * 4
            && self.luma.len() >= self.luma_stride * (self.height - 1) + self.width * 2
            && self.chroma.len() >= self.chroma_stride * (chroma_rows - 1) + chroma_width * 4
    }

    /// The count of rows `rows` of the frame.
    fn count(&self, rows: std::ops::Range<usize>, (kr, kb): (f64, f64)) -> Vec<u32> {
        let kg = 1.0 - kr - kb;
        let (across, down) = self.shift;
        let mut counts = vec![0u32; BINS];
        for y in rows {
            let row = (y >> down) * self.chroma_stride;
            let line = y * self.luma_stride;
            for x in 0..self.width {
                let at = row + (x >> across) * 4;
                let cb = (word(self.chroma, at) - 512.0) / 896.0;
                let cr = (word(self.chroma, at + 2) - 512.0) / 896.0;
                let luma = (word(self.luma, line + x * 2) - 64.0) / 876.0;
                let red = luma + 2.0 * (1.0 - kr) * cr;
                let blue = luma + 2.0 * (1.0 - kb) * cb;
                let green =
                    luma - 2.0 * kb * (1.0 - kb) / kg * cb - 2.0 * kr * (1.0 - kr) / kg * cr;
                let most = red.max(green).max(blue).clamp(0.0, 1.0);
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a code from 0 to 4095"
                )]
                let code = (most * 4095.0).round() as usize;
                counts[code] += 1;
            }
        }
        counts
    }

    /// The count of the whole frame, runs of its rows each on a thread of its own, at most
    /// eight; none where a thread fails.
    fn histogram(&self, matrix: YuvMatrix) -> Option<Histogram> {
        if !self.whole() {
            return None;
        }
        let coefficients = matrix.coefficients();
        let threads = 8.min(self.height);
        let per = self.height.div_ceil(threads);
        let parts: Vec<Option<Vec<u32>>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|part| {
                    let rows = part * per..((part + 1) * per).min(self.height);
                    scope.spawn(move || self.count(rows, coefficients))
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().ok())
                .collect()
        });
        let mut counts = vec![0u64; BINS];
        for part in parts {
            for (sum, count) in counts.iter_mut().zip(part?) {
                *sum += u64::from(count);
            }
        }
        Some(Histogram {
            pixels: counts.iter().sum(),
            counts,
        })
    }
}

impl Histogram {
    /// The count of no pixel.
    #[must_use]
    pub fn empty() -> Self {
        Histogram {
            counts: vec![0; BINS],
            pixels: 0,
        }
    }

    /// The count of a frame read back for an export as 4:2:0 of 10 bits (P010), its Y'CbCr of
    /// limited range made by `matrix`. None of a picture that is not of 10 bits, that is empty,
    /// or whose planes are shorter than its size.
    #[must_use]
    pub fn of(picture: &Picture, matrix: YuvMatrix) -> Option<Self> {
        if picture.bits != 10 {
            return None;
        }
        Planes {
            width: picture.width as usize,
            height: picture.height as usize,
            luma: &picture.luma,
            luma_stride: picture.luma_stride,
            chroma: &picture.chroma,
            chroma_stride: picture.chroma_stride,
            shift: (1, 1),
        }
        .histogram(matrix)
    }

    /// The count of a frame read back with its chroma kept (4:2:2 or 4:4:4 in 10 bits, as P216
    /// or P416), or of 4:2:0 as P010, its Y'CbCr of limited range made by `matrix`: each pixel
    /// by the sample of chroma that it lies in. None of a picture of another layout or of other
    /// bits, that is empty, or whose planes are shorter than its size.
    #[must_use]
    pub fn of_native(picture: &NativePicture, matrix: YuvMatrix) -> Option<Self> {
        let coded = matches!(
            picture.format,
            PictureFormat::P010 | PictureFormat::P216 | PictureFormat::P416
        );
        if !coded || picture.bits != 10 {
            return None;
        }
        Planes {
            width: picture.width as usize,
            height: picture.height as usize,
            luma: &picture.luma,
            luma_stride: picture.luma_stride,
            chroma: &picture.chroma,
            chroma_stride: picture.chroma_stride,
            shift: picture.format.chroma_shift(),
        }
        .histogram(matrix)
    }

    /// A count given as it is: `counts[code]` pixels at each code of 12 bits. None where it is
    /// not of [`BINS`] codes.
    #[must_use]
    pub fn from_counts(counts: &[u64]) -> Option<Self> {
        (counts.len() == BINS).then(|| Histogram {
            counts: counts.to_vec(),
            pixels: counts.iter().sum(),
        })
    }

    /// Count the pixels of `other` too: the count of several frames is that of a scene.
    pub fn add(&mut self, other: &Histogram) {
        for (sum, count) in self.counts.iter_mut().zip(&other.counts) {
            *sum += count;
        }
        self.pixels += other.pixels;
    }

    /// How many pixels are counted.
    #[must_use]
    pub fn pixels(&self) -> u64 {
        self.pixels
    }

    /// How many pixels are at `code` (0 beyond the codes of 12 bits).
    #[must_use]
    pub fn count(&self, code: u16) -> u64 {
        self.counts.get(usize::from(code)).copied().unwrap_or(0)
    }

    /// The least code that any pixel is at; none where no pixel is counted.
    #[must_use]
    pub fn least(&self) -> Option<u16> {
        let at = self.counts.iter().position(|&count| count > 0)?;
        u16::try_from(at).ok()
    }

    /// The greatest code that any pixel is at; none where no pixel is counted.
    #[must_use]
    pub fn most(&self) -> Option<u16> {
        let at = self.counts.iter().rposition(|&count| count > 0)?;
        u16::try_from(at).ok()
    }

    /// The least code that `fraction` (from 0 to 1) of the pixels are at or below; none where no
    /// pixel is counted.
    #[must_use]
    pub fn at_fraction(&self, fraction: f64) -> Option<u16> {
        if self.pixels == 0 {
            return None;
        }
        #[allow(clippy::cast_precision_loss, reason = "the pixels of frames")]
        let wanted = fraction.clamp(0.0, 1.0) * self.pixels as f64;
        let mut below = 0u64;
        for (code, count) in self.counts.iter().enumerate() {
            below += count;
            #[allow(clippy::cast_precision_loss, reason = "the pixels of frames")]
            let reached = below as f64 >= wanted;
            if *count > 0 && reached {
                return u16::try_from(code).ok();
            }
        }
        self.most()
    }

    /// The mean over the pixels of the nits of their codes; 0 where no pixel is counted.
    #[must_use]
    pub fn mean_nits(&self) -> f64 {
        if self.pixels == 0 {
            return 0.0;
        }
        let mut sum = 0.0f64;
        for (code, count) in self.counts.iter().enumerate() {
            if *count > 0 {
                #[allow(clippy::cast_precision_loss, reason = "a code of 12 bits and pixels")]
                let (value, count) = (code as f64 / 4095.0, *count as f64);
                sum += pq_nits(value) * count;
            }
        }
        #[allow(clippy::cast_precision_loss, reason = "the pixels of frames")]
        let pixels = self.pixels as f64;
        sum / pixels
    }

    /// The light of the frame that is counted, as CTA-861.3 measures a frame: the nits of its
    /// greatest code, and the mean of the nits of its pixels.
    #[must_use]
    pub fn light(&self) -> FrameLight {
        FrameLight {
            most: self
                .most()
                .map_or(0.0, |code| pq_nits(f64::from(code) / 4095.0)),
            mean: self.mean_nits(),
        }
    }
}

/// The light of the content of a film, gathered of its frames: `MaxCLL`, the greatest
/// [`FrameLight::most`], and `MaxFALL`, the greatest [`FrameLight::mean`] (CTA-861.3).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ContentMeter {
    most: f64,
    mean: f64,
    frames: u64,
}

impl ContentMeter {
    /// Count the light of the next frame.
    pub fn frame(&mut self, light: FrameLight) {
        self.most = self.most.max(light.most);
        self.mean = self.mean.max(light.mean);
        self.frames += 1;
    }

    /// How many frames were counted.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// `MaxCLL` and `MaxFALL` in whole nits, each rounded up, as a file says them: no more than
    /// 10000, the most of PQ.
    #[must_use]
    pub fn content_light(&self) -> ContentLight {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "nits of at most 10000"
        )]
        let whole = |nits: f64| nits.clamp(0.0, 10_000.0).ceil() as u32;
        ContentLight {
            max_cll: whole(self.most),
            max_fall: whole(self.mean),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A word of P010 of the code of 10 bits of `value` of the range of luma.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "codes"
    )]
    fn luma_word(value: f64) -> [u8; 2] {
        (((64.0 + 876.0 * value).round() as u16) << 6).to_le_bytes()
    }

    /// A picture of P010, 4 × 2, of the lumas `row` in each of its rows and no colour.
    fn grey(row: [f64; 4]) -> Picture {
        let mut luma = Vec::new();
        for _ in 0..2 {
            for value in row {
                luma.extend_from_slice(&luma_word(value));
            }
        }
        let mut chroma = Vec::new();
        for _ in 0..4 {
            chroma.extend_from_slice(&(512u16 << 6).to_le_bytes());
        }
        Picture {
            frame: 0,
            width: 4,
            height: 2,
            bits: 10,
            luma,
            chroma,
            luma_stride: 8,
            chroma_stride: 8,
        }
    }

    #[test]
    fn pq_is_its_own_inverse_and_has_the_nits_of_the_standard() {
        assert!((pq_nits(0.508_078) - 100.0).abs() < 0.1);
        assert!((pq_nits(0.751_827) - 1000.0).abs() < 1.0);
        assert!((pq_nits(1.0) - 10_000.0).abs() < 1e-6);
        assert!(pq_nits(0.0).abs() < 1e-9);
        for nits in [0.0, 0.005, 1.0, 100.0, 203.0, 1000.0, 4000.0, 10_000.0] {
            let back = pq_nits(pq_value(nits));
            assert!((back - nits).abs() <= nits * 1e-9 + 1e-9, "{nits}: {back}");
        }
        assert!((pq_value(100.0) - 0.508_078).abs() < 1e-5);
    }

    #[test]
    fn a_frame_is_counted_by_the_greatest_channel_of_each_pixel() {
        // Grey of 100 nits, but one column of 1000 nits: two of the eight pixels.
        let picture = grey([0.508_078, 0.751_827, 0.508_078, 0.508_078]);
        let histogram = Histogram::of(&picture, YuvMatrix::Bt2020).unwrap();
        assert_eq!(histogram.pixels(), 8);
        let (least, most) = (histogram.least().unwrap(), histogram.most().unwrap());
        // The codes of 10 bits of the two lumas, at the scale of 12.
        assert!((i32::from(least) - 2081).abs() <= 4, "{least}");
        assert!((i32::from(most) - 3079).abs() <= 4, "{most}");
        assert_eq!(histogram.count(least), 6);
        assert_eq!(histogram.count(most), 2);
        let light = histogram.light();
        assert!((light.most - 1000.0).abs() < 15.0, "{}", light.most);
        let mean = (6.0 * pq_nits(f64::from(least) / 4095.0) + 2.0 * light.most) / 8.0;
        assert!((light.mean - mean).abs() < 1e-9, "{}", light.mean);
    }

    #[test]
    fn a_colour_is_counted_by_its_brightest_channel_not_by_its_luma() {
        // A red of BT.2020: R' 0.75, G' and B' 0.25. Its luma is far below its red.
        let (kr, kb) = YuvMatrix::Bt2020.coefficients();
        let (red, green, blue) = (0.75, 0.25, 0.25);
        let luma = kr * red + (1.0 - kr - kb) * green + kb * blue;
        let cb = (blue - luma) / (2.0 * (1.0 - kb));
        let cr = (red - luma) / (2.0 * (1.0 - kr));
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "codes"
        )]
        let chroma_word =
            |value: f64| (((512.0 + 896.0 * value).round() as u16) << 6).to_le_bytes();
        let mut picture = grey([luma; 4]);
        picture.chroma.clear();
        for _ in 0..2 {
            picture.chroma.extend_from_slice(&chroma_word(cb));
            picture.chroma.extend_from_slice(&chroma_word(cr));
        }
        let histogram = Histogram::of(&picture, YuvMatrix::Bt2020).unwrap();
        let most = histogram.most().unwrap();
        assert_eq!(histogram.least(), Some(most));
        assert!((i32::from(most) - 3071).abs() <= 8, "{most}");
    }

    #[test]
    fn a_frame_that_keeps_its_chroma_is_counted_as_the_same_frame_of_420() {
        let picture = grey([0.2, 0.4, 0.6, 0.8]);
        let wanted = Histogram::of(&picture, YuvMatrix::Bt2020).unwrap();
        for (format, across, down) in [
            (PictureFormat::P010, 1u32, 1u32),
            (PictureFormat::P216, 1, 0),
            (PictureFormat::P416, 0, 0),
        ] {
            let (columns, rows) = (4usize >> across, 2usize >> down);
            let mut chroma = Vec::new();
            for _ in 0..columns * rows * 2 {
                chroma.extend_from_slice(&(512u16 << 6).to_le_bytes());
            }
            let native = NativePicture {
                width: 4,
                height: 2,
                format,
                bits: 10,
                luma: picture.luma.clone(),
                chroma,
                luma_stride: 8,
                chroma_stride: columns * 4,
                ..NativePicture::default()
            };
            let counted = Histogram::of_native(&native, YuvMatrix::Bt2020).unwrap();
            assert_eq!(counted, wanted, "{format:?}");
        }
    }

    #[test]
    fn a_picture_that_cannot_be_measured_is_none_and_never_read_beyond_its_planes() {
        let mut short = grey([0.5; 4]);
        short.luma.truncate(15);
        assert!(Histogram::of(&short, YuvMatrix::Bt2020).is_none());
        let mut narrow = grey([0.5; 4]);
        narrow.chroma.truncate(7);
        assert!(Histogram::of(&narrow, YuvMatrix::Bt2020).is_none());
        let mut eight = grey([0.5; 4]);
        eight.bits = 8;
        assert!(Histogram::of(&eight, YuvMatrix::Bt2020).is_none());
        assert!(Histogram::of(&Picture::default(), YuvMatrix::Bt2020).is_none());
        let rgba = NativePicture {
            format: PictureFormat::Rgba64,
            bits: 10,
            width: 4,
            height: 2,
            ..NativePicture::default()
        };
        assert!(Histogram::of_native(&rgba, YuvMatrix::Bt2020).is_none());
    }

    #[test]
    fn the_fractions_of_a_count_are_the_least_codes_that_hold_them() {
        let mut counts = vec![0u64; BINS];
        counts[100] = 10;
        counts[200] = 80;
        counts[4000] = 10;
        let histogram = Histogram::from_counts(&counts).unwrap();
        assert_eq!(histogram.pixels(), 100);
        assert_eq!(histogram.at_fraction(0.0), Some(100));
        assert_eq!(histogram.at_fraction(0.1), Some(100));
        assert_eq!(histogram.at_fraction(0.11), Some(200));
        assert_eq!(histogram.at_fraction(0.9), Some(200));
        assert_eq!(histogram.at_fraction(0.91), Some(4000));
        assert_eq!(histogram.at_fraction(1.0), Some(4000));
        assert_eq!(Histogram::empty().at_fraction(0.5), None);
        assert!(Histogram::from_counts(&counts[1..]).is_none());
        // Two frames counted together are a scene.
        let mut scene = histogram.clone();
        scene.add(&histogram);
        assert_eq!(scene.pixels(), 200);
        assert_eq!(scene.count(200), 160);
    }

    #[test]
    fn the_light_of_a_film_is_the_greatest_of_its_frames_rounded_up() {
        let mut meter = ContentMeter::default();
        assert_eq!(meter.content_light(), ContentLight::default());
        meter.frame(FrameLight {
            most: 999.2,
            mean: 80.0,
        });
        meter.frame(FrameLight {
            most: 400.0,
            mean: 120.5,
        });
        assert_eq!(meter.frames(), 2);
        assert_eq!(
            meter.content_light(),
            ContentLight {
                max_cll: 1000,
                max_fall: 121
            }
        );
    }
}
