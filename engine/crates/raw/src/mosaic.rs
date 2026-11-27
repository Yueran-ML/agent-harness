//! The mosaic of a sensor and what its file says of its samples, and the pictures that the
//! stages of developing pass on: a [`Plane`] of floats, still a mosaic, and a [`Developed`]
//! picture of three colours a pixel.

use thiserror::Error;

/// Why a mosaic is not developed.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum RawError {
    /// It has not one whole period of its pattern (2 × 2 sites of a Bayer pattern, 6 × 6 of
    /// X-Trans).
    #[error("a mosaic of {width}×{height} sites has not one period of its pattern")]
    TooSmall {
        /// Its width, in sites.
        width: u32,
        /// Its height, in sites.
        height: u32,
    },
    /// It holds other than a sample a site.
    #[error("{samples} samples for a mosaic of {width}×{height} sites")]
    Samples {
        /// How many samples it holds.
        samples: usize,
        /// Its width, in sites.
        width: u32,
        /// Its height, in sites.
        height: u32,
    },
    /// Its white is not above the black of every site, or one of them is no number.
    #[error("the white of its sensor ({white}) is not above its black ({black})")]
    Levels {
        /// The black of the site that it fails by.
        black: f32,
        /// The white.
        white: f32,
    },
    /// The area that is cut out of it is not within it.
    #[error("the area {area:?} is not within a mosaic of {width}×{height} sites")]
    Area {
        /// The area.
        area: Area,
        /// The width of the mosaic, in sites.
        width: u32,
        /// Its height, in sites.
        height: u32,
    },
    /// It is wider or higher than a texture of the graphics card may be.
    #[error("a mosaic of {width}×{height} sites is more than the {most} that a texture may be")]
    TooLarge {
        /// Its width, in sites.
        width: u32,
        /// Its height, in sites.
        height: u32,
        /// The most that the width and the height of a texture may be.
        most: u32,
    },
    /// A matrix of the camera's colours has no inverse.
    #[error("a matrix of the colours of its camera has no inverse")]
    Singular,
}

/// One of the three colours of the filters of a sensor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    /// Red.
    Red,
    /// Green.
    Green,
    /// Blue.
    Blue,
}

impl Channel {
    /// Where it is among the three of a pixel: 0, 1 or 2.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Red => 0,
            Self::Green => 1,
            Self::Blue => 2,
        }
    }
}

/// The pattern of the filters of an X-Trans sensor (of Fujifilm's cameras): the colours of the
/// 36 sites of its period of six rows of six, row after row from its first site, which repeat
/// every six sites both ways. Every three by three sites of it, wherever they begin, hold all
/// three colours ([`XTrans::new`]); those of a third of its period hold two reds, two blues
/// and five greens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XTrans([[Channel; 6]; 6]);

impl XTrans {
    /// A pattern of six rows of six colours, where every three by three sites of it repeated
    /// (wherever they begin) hold red, green and blue; none else, since the ways of developing
    /// it look for each colour within three by three sites.
    #[must_use]
    pub fn new(rows: [[Channel; 6]; 6]) -> Option<XTrans> {
        let pattern = XTrans(rows);
        for top in 0..6 {
            for left in 0..6 {
                let mut seen = [false; 3];
                for site in 0..9 {
                    seen[pattern.channel(left + site % 3, top + site / 3).index()] = true;
                }
                if seen != [true; 3] {
                    return None;
                }
            }
        }
        Some(pattern)
    }

    /// Its colours, row after row.
    #[must_use]
    pub const fn rows(self) -> [[Channel; 6]; 6] {
        self.0
    }

    /// The colour of the filter over the site of column `x` and row `y`.
    #[must_use]
    pub const fn channel(self, x: usize, y: usize) -> Channel {
        self.0[y % 6][x % 6]
    }

    /// The pattern of the mosaic that begins `left` columns and `top` rows into one of this
    /// pattern.
    #[must_use]
    pub fn shifted(self, left: usize, top: usize) -> XTrans {
        let mut rows = self.0;
        for (row, colours) in rows.iter_mut().enumerate() {
            for (column, colour) in colours.iter_mut().enumerate() {
                *colour = self.channel(column + left, row + top);
            }
        }
        XTrans(rows)
    }
}

/// The pattern of the filters of a sensor. Of a Bayer pattern, the colours of its first two
/// sites of its first row and of its second, which repeat every two sites both ways, named as
/// libav names its formats of them (`bayer_rggb16`); or an X-Trans pattern of six by six.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cfa {
    /// Red and green, over green and blue.
    Rggb,
    /// Blue and green, over green and red.
    Bggr,
    /// Green and red, over blue and green.
    Grbg,
    /// Green and blue, over red and green.
    Gbrg,
    /// An X-Trans pattern, from the first site.
    XTrans(XTrans),
}

impl Cfa {
    /// The four Bayer patterns.
    pub const ALL: [Cfa; 4] = [Cfa::Rggb, Cfa::Bggr, Cfa::Grbg, Cfa::Gbrg];

    /// Its name: `rggb`, `bggr`, `grbg` or `gbrg`; `xtrans` of any X-Trans pattern.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rggb => "rggb",
            Self::Bggr => "bggr",
            Self::Grbg => "grbg",
            Self::Gbrg => "gbrg",
            Self::XTrans(_) => "xtrans",
        }
    }

    /// The Bayer pattern of a name, if it is one.
    #[must_use]
    pub fn parse(name: &str) -> Option<Cfa> {
        Self::ALL.into_iter().find(|cfa| cfa.name() == name)
    }

    /// The colours of the four sites of the period of a Bayer pattern: the two of the first
    /// row, then the two of the second ([`Cfa::site`]). Of an X-Trans pattern, the four of its
    /// first two rows and columns, which are not its period.
    #[must_use]
    pub const fn sites(self) -> [Channel; 4] {
        match self {
            Self::Rggb => [Channel::Red, Channel::Green, Channel::Green, Channel::Blue],
            Self::Bggr => [Channel::Blue, Channel::Green, Channel::Green, Channel::Red],
            Self::Grbg => [Channel::Green, Channel::Red, Channel::Blue, Channel::Green],
            Self::Gbrg => [Channel::Green, Channel::Blue, Channel::Red, Channel::Green],
            Self::XTrans(pattern) => [
                pattern.channel(0, 0),
                pattern.channel(1, 0),
                pattern.channel(0, 1),
                pattern.channel(1, 1),
            ],
        }
    }

    /// The sites of its period either way: 2 of a Bayer pattern, 6 of X-Trans.
    #[must_use]
    pub const fn period(self) -> u32 {
        match self {
            Self::XTrans(_) => 6,
            Self::Rggb | Self::Bggr | Self::Grbg | Self::Gbrg => 2,
        }
    }

    /// The X-Trans pattern that it is, if it is one.
    #[must_use]
    pub const fn xtrans(self) -> Option<XTrans> {
        match self {
            Self::XTrans(pattern) => Some(pattern),
            Self::Rggb | Self::Bggr | Self::Grbg | Self::Gbrg => None,
        }
    }

    /// Which of the four sites of a period of two by two the site of column `x` and row `y` is:
    /// 0 and 1 in the even rows, 2 and 3 in the odd ones. The black of a site is kept by it
    /// ([`SensorLevels::black`]), behind any pattern.
    #[must_use]
    pub const fn site(x: usize, y: usize) -> usize {
        (y & 1) * 2 + (x & 1)
    }

    /// The colour of the filter over the site of column `x` and row `y`.
    #[must_use]
    pub const fn channel(self, x: usize, y: usize) -> Channel {
        match self {
            Self::XTrans(pattern) => pattern.channel(x, y),
            Self::Rggb | Self::Bggr | Self::Grbg | Self::Gbrg => self.sites()[Self::site(x, y)],
        }
    }

    /// The pattern of the mosaic that begins `left` columns and `top` rows into one of this
    /// pattern: another where either is odd (of X-Trans, where either is not a multiple of
    /// six), as where an area that is cut out of a mosaic begins at such a site.
    #[must_use]
    pub fn shifted(self, left: usize, top: usize) -> Cfa {
        if let Self::XTrans(pattern) = self {
            return Self::XTrans(pattern.shifted(left, top));
        }
        match (self.channel(left, top), self.channel(left + 1, top)) {
            (Channel::Red, _) => Cfa::Rggb,
            (Channel::Blue, _) => Cfa::Bggr,
            (Channel::Green, Channel::Red) => Cfa::Grbg,
            (Channel::Green, _) => Cfa::Gbrg,
        }
    }
}

/// The samples of a sensor as a file holds them: one a site, row after row from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mosaic {
    /// How many sites a row has.
    pub width: u32,
    /// How many rows it has.
    pub height: u32,
    /// The pattern of its filters, from its first site.
    pub cfa: Cfa,
    /// The bits of each sample of the sensor (12 of a `ProRes` RAW of FFmpeg 8, 16 of one of
    /// FFmpeg 9): what is said of it, not what its samples are scaled by, which is the white
    /// of its [`SensorLevels`].
    pub bits: u8,
    /// Its samples: `width · height` of them.
    pub samples: Vec<u16>,
}

impl Mosaic {
    /// That it has a period of its pattern, and a sample a site.
    ///
    /// # Errors
    /// [`RawError::TooSmall`], [`RawError::Samples`].
    pub fn check(&self) -> Result<(), RawError> {
        let (width, height) = (self.width, self.height);
        let period = self.cfa.period();
        if width < period || height < period {
            return Err(RawError::TooSmall { width, height });
        }
        if self.samples.len() != width as usize * height as usize {
            return Err(RawError::Samples {
                samples: self.samples.len(),
                width,
                height,
            });
        }
        Ok(())
    }
}

/// The samples of a sensor that mean no light and all the light that it measures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SensorLevels {
    /// The black of each of the four sites of the period of the mosaic ([`Cfa::site`]), counted
    /// from the first site of the mosaic as it is held (not from that of its [`Area`]): the
    /// sample of a site that no light fell on. A file that says one black a colour, or one for
    /// all, says the same of several sites.
    pub black: [f32; 4],
    /// The white: the sample of a site that is full.
    pub white: f32,
}

impl SensorLevels {
    /// One black for every site.
    #[must_use]
    pub const fn uniform(black: f32, white: f32) -> SensorLevels {
        SensorLevels {
            black: [black; 4],
            white,
        }
    }

    /// A black for each colour (red, green, blue), under a Bayer pattern. The colours of X-Trans
    /// do not keep to the four sites of two by two that the levels hold: of an X-Trans pattern
    /// these are the blacks of the colours of its first four sites, and a reader of X-Trans whose
    /// colours have blacks of their own takes them from its samples instead (as
    /// `columbina_libraw` does).
    #[must_use]
    pub fn of_channels(cfa: Cfa, black: [f32; 3], white: f32) -> SensorLevels {
        SensorLevels {
            black: cfa.sites().map(|channel| black[channel.index()]),
            white,
        }
    }

    /// The levels of samples of so many bits that say nothing of them: 0 and the most that the
    /// bits hold.
    #[must_use]
    pub fn of_bits(bits: u8) -> SensorLevels {
        let most = (1_u32 << u32::from(bits.clamp(1, 16))) - 1;
        Self::uniform(0.0, most as f32)
    }
}

/// The table that the codes of a file are made linear by (the `LinearizationTable` of DNG): the
/// value of a code is the entry of that number, and of a code beyond the table, its last entry.
/// The curve of `ProRes` RAW is none of these: its decoder has applied it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Linearization(pub Vec<u16>);

impl Linearization {
    /// The value of a code; the code itself where the table is empty.
    #[must_use]
    pub fn value(&self, code: u16) -> u16 {
        self.0
            .get(usize::from(code))
            .or_else(|| self.0.last())
            .copied()
            .unwrap_or(code)
    }
}

/// A rectangle of the sites of a mosaic: what of it holds the picture (the `ActiveArea` of DNG
/// and its default crop, made one by the reader; the margins of a frame of `ProRes` RAW).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Area {
    /// Its first column.
    pub left: u32,
    /// Its first row.
    pub top: u32,
    /// How many columns it has.
    pub width: u32,
    /// How many rows it has.
    pub height: u32,
}

/// The place that a stage reads for a place beyond an edge, of `size` places (2 at least): as
/// in a mirror laid on the outer place, which is not itself repeated (−1 is 1, `size` is
/// `size − 2`). The place that is read is as many places from `at` as an even number, so that
/// in a mosaic it is a site of the same colour.
#[must_use]
pub fn mirror(at: isize, size: usize) -> usize {
    if size < 2 {
        return 0;
    }
    let period = 2 * (size as isize - 1);
    let folded = at.rem_euclid(period);
    if folded >= size as isize {
        (period - folded) as usize
    } else {
        folded as usize
    }
}

/// The value of a plane of `size.0` columns and `size.1` rows at a column and a row, which may
/// be beyond its edges ([`mirror`]).
#[must_use]
pub fn mirrored(values: &[f32], size: (usize, usize), x: isize, y: isize) -> f32 {
    values[mirror(y, size.1) * size.0 + mirror(x, size.0)]
}

/// A mosaic in floats: the samples of a sensor made linear and scaled so that black is 0 and
/// white is 1 ([`crate::develop::linear`]), and then balanced
/// ([`crate::develop::balanced`]); still one value a site.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    /// How many sites a row has.
    pub width: usize,
    /// How many rows it has.
    pub height: usize,
    /// The pattern of its filters, from its first site.
    pub cfa: Cfa,
    /// Its values: `width · height` of them, row after row.
    pub values: Vec<f32>,
}

impl Plane {
    /// Its width and its height.
    #[must_use]
    pub const fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// The colour of the filter over a site of it.
    #[must_use]
    pub const fn channel(&self, x: usize, y: usize) -> Channel {
        self.cfa.channel(x, y)
    }

    /// Its value at a column and a row, which may be beyond its edges ([`mirror`]).
    #[must_use]
    pub fn at(&self, x: isize, y: isize) -> f32 {
        mirrored(&self.values, self.size(), x, y)
    }

    /// The colour of the site that [`Plane::at`] reads for a column and a row. Behind a Bayer
    /// pattern it is that of the place itself; behind X-Trans, whose period a mirror does not
    /// keep, it may be another.
    #[must_use]
    pub fn channel_at(&self, x: isize, y: isize) -> Channel {
        self.cfa
            .channel(mirror(x, self.width), mirror(y, self.height))
    }
}

/// A developed picture: red, green and blue of each pixel in floats, row after row from the
/// top. After a demosaic they are the colours of the camera, balanced; after
/// [`Developed::transform`] with the matrix of [`crate::CameraColour::to_working`], linear
/// light in [`crate::WORKING`].
#[derive(Clone, Debug, PartialEq)]
pub struct Developed {
    /// How many pixels a row has.
    pub width: usize,
    /// How many rows it has.
    pub height: usize,
    /// Its pixels: `width · height` of them.
    pub pixels: Vec<[f32; 3]>,
}

impl Developed {
    /// Each pixel made the product of a matrix and itself.
    pub fn transform(&mut self, matrix: &[[f32; 3]; 3]) {
        for pixel in &mut self.pixels {
            let [red, green, blue] = *pixel;
            *pixel = matrix.map(|row| row[0] * red + row[1] * green + row[2] * blue);
        }
    }

    /// The picture at half its width and half its height (the halves rounded down): each
    /// pixel the mean of four. The superpixels halved once are a quarter of a mosaic, and
    /// halved twice an eighth, as the smaller tiers of a clip are developed.
    #[must_use]
    pub fn halved(&self) -> Developed {
        let (width, height) = (self.width / 2, self.height / 2);
        let mut pixels = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let first = self.pixels[y * 2 * self.width + x * 2];
                let beside = self.pixels[y * 2 * self.width + x * 2 + 1];
                let below = self.pixels[(y * 2 + 1) * self.width + x * 2];
                let across = self.pixels[(y * 2 + 1) * self.width + x * 2 + 1];
                let mut pixel = [0.0_f32; 3];
                for (channel, value) in pixel.iter_mut().enumerate() {
                    *value =
                        (first[channel] + beside[channel] + below[channel] + across[channel]) / 4.0;
                }
                pixels.push(pixel);
            }
        }
        Developed {
            width,
            height,
            pixels,
        }
    }

    /// Its pixels as a picture of the engine holds them before they are made half floats (as
    /// `columbina_media::photo::colour::working` gives those of a photograph): red, green,
    /// blue and alpha a pixel, alpha 1.
    #[must_use]
    pub fn rgba(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for pixel in &self.pixels {
            out.extend_from_slice(pixel);
            out.push(1.0);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_has_the_colour_that_the_name_of_its_pattern_spells() {
        for cfa in Cfa::ALL {
            let spelt: String = [(0, 0), (1, 0), (0, 1), (1, 1)]
                .into_iter()
                .map(|(x, y)| match cfa.channel(x, y) {
                    Channel::Red => 'r',
                    Channel::Green => 'g',
                    Channel::Blue => 'b',
                })
                .collect();
            assert_eq!(spelt, cfa.name());
            assert_eq!(cfa.channel(4, 6), cfa.channel(0, 0), "{cfa:?}");
            assert_eq!(cfa.channel(5, 3), cfa.channel(1, 1), "{cfa:?}");
            assert_eq!(Cfa::parse(cfa.name()), Some(cfa));
        }
        assert_eq!(Cfa::parse("xtrans"), None);
    }

    #[test]
    fn a_pattern_that_begins_at_an_odd_site_is_another_pattern() {
        assert_eq!(Cfa::Rggb.shifted(0, 0), Cfa::Rggb);
        assert_eq!(Cfa::Rggb.shifted(2, 4), Cfa::Rggb);
        assert_eq!(Cfa::Rggb.shifted(1, 0), Cfa::Grbg);
        assert_eq!(Cfa::Rggb.shifted(0, 1), Cfa::Gbrg);
        assert_eq!(Cfa::Rggb.shifted(1, 1), Cfa::Bggr);
        for cfa in Cfa::ALL {
            assert_eq!(cfa.shifted(1, 1).shifted(1, 1), cfa);
            for (left, top) in [(1, 0), (0, 1), (1, 1), (3, 2)] {
                let moved = cfa.shifted(left, top);
                for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    assert_eq!(moved.channel(x, y), cfa.channel(x + left, y + top));
                }
            }
        }
    }

    #[test]
    fn a_place_beyond_an_edge_is_read_in_a_mirror_that_keeps_its_colour() {
        assert_eq!(mirror(-1, 6), 1);
        assert_eq!(mirror(-2, 6), 2);
        assert_eq!(mirror(0, 6), 0);
        assert_eq!(mirror(5, 6), 5);
        assert_eq!(mirror(6, 6), 4);
        assert_eq!(mirror(7, 6), 3);
        for size in [2_usize, 3, 4, 5, 8] {
            for at in -6_isize..14 {
                let read = mirror(at, size);
                assert!(read < size, "{at} of {size}");
                assert_eq!((read as isize - at).rem_euclid(2), 0, "{at} of {size}");
            }
        }
    }

    #[test]
    fn a_code_beyond_a_table_of_linearization_takes_its_last_entry() {
        let table = Linearization(vec![0, 10, 20, 30]);
        assert_eq!(table.value(0), 0);
        assert_eq!(table.value(2), 20);
        assert_eq!(table.value(3), 30);
        assert_eq!(table.value(9), 30);
        assert_eq!(Linearization::default().value(9), 9);
    }

    #[test]
    fn the_black_of_a_colour_is_the_black_of_the_sites_of_that_colour() {
        let levels = SensorLevels::of_channels(Cfa::Grbg, [1.0, 2.0, 3.0], 100.0);
        assert_eq!(levels.black, [2.0, 1.0, 3.0, 2.0]);
        assert_eq!(
            SensorLevels::of_bits(12),
            SensorLevels::uniform(0.0, 4095.0)
        );
        assert_eq!(
            SensorLevels::of_bits(16),
            SensorLevels::uniform(0.0, 65535.0)
        );
    }

    #[test]
    fn a_mosaic_is_checked_for_a_period_and_a_sample_a_site() {
        let mosaic = |width, height, samples| Mosaic {
            width,
            height,
            cfa: Cfa::Rggb,
            bits: 12,
            samples: vec![0; samples],
        };
        assert_eq!(mosaic(4, 2, 8).check(), Ok(()));
        assert_eq!(
            mosaic(1, 4, 4).check(),
            Err(RawError::TooSmall {
                width: 1,
                height: 4
            })
        );
        assert_eq!(
            mosaic(4, 2, 7).check(),
            Err(RawError::Samples {
                samples: 7,
                width: 4,
                height: 2
            })
        );
    }

    #[test]
    fn a_picture_halved_is_the_means_of_its_pixels_four_at_a_time() {
        let picture = Developed {
            width: 5,
            height: 2,
            pixels: vec![
                [1.0, 0.0, 8.0],
                [2.0, 0.0, 8.0],
                [10.0, 4.0, 0.0],
                [20.0, 4.0, 0.0],
                [99.0, 99.0, 99.0],
                [3.0, 0.0, 8.0],
                [6.0, 4.0, 8.0],
                [30.0, 4.0, 0.0],
                [40.0, 8.0, 4.0],
                [99.0, 99.0, 99.0],
            ],
        };
        let half = picture.halved();
        assert_eq!((half.width, half.height), (2, 1));
        assert_eq!(half.pixels, [[3.0, 1.0, 8.0], [25.0, 5.0, 1.0]]);
        assert_eq!(half.halved().pixels, [] as [[f32; 3]; 0]);
    }

    #[test]
    fn a_developed_picture_is_given_with_an_alpha_of_one() {
        let mut picture = Developed {
            width: 2,
            height: 1,
            pixels: vec![[0.25, 0.5, 0.75], [1.0, 2.0, 4.0]],
        };
        assert_eq!(picture.rgba(), [0.25, 0.5, 0.75, 1.0, 1.0, 2.0, 4.0, 1.0]);
        picture.transform(&[[0.0, 1.0, 0.0], [2.0, 0.0, 0.0], [1.0, 1.0, 1.0]]);
        assert_eq!(picture.pixels, [[0.5, 0.5, 1.5], [2.0, 2.0, 7.0]]);
    }

    /// The layout of the X-Trans sensors from a site where a period begins, row after row.
    fn xtrans() -> XTrans {
        let letters = ["ggrggb", "ggbggr", "brgrbg", "ggbggr", "ggrggb", "rbgbrg"];
        let rows: [[Channel; 6]; 6] = letters.map(|row| {
            let bytes = row.as_bytes();
            std::array::from_fn(|at| match bytes[at] {
                b'r' => Channel::Red,
                b'g' => Channel::Green,
                _ => Channel::Blue,
            })
        });
        XTrans::new(rows).unwrap()
    }

    #[test]
    fn an_xtrans_pattern_repeats_every_six_sites_and_a_third_of_it_holds_each_colour() {
        let pattern = xtrans();
        let cfa = Cfa::XTrans(pattern);
        assert_eq!(cfa.period(), 6);
        assert_eq!(Cfa::Gbrg.period(), 2);
        assert_eq!(cfa.name(), "xtrans");
        assert_eq!(cfa.xtrans(), Some(pattern));
        assert_eq!(Cfa::Rggb.xtrans(), None);
        assert_eq!(cfa.channel(2, 0), Channel::Red);
        assert_eq!(cfa.channel(5, 0), Channel::Blue);
        assert_eq!(cfa.sites(), [Channel::Green; 4]);
        for (x, y) in [(0, 0), (2, 0), (5, 5), (1, 2), (4, 3)] {
            assert_eq!(cfa.channel(x + 6, y + 12), cfa.channel(x, y), "{x} {y}");
        }
        for (left, top) in [(0, 0), (3, 0), (0, 3), (3, 3)] {
            let mut counts = [0_u8; 3];
            for site in 0..9 {
                counts[cfa.channel(left + site % 3, top + site / 3).index()] += 1;
            }
            assert_eq!(counts, [2, 5, 2], "{left} {top}");
        }
    }

    #[test]
    fn an_xtrans_pattern_cut_out_anywhere_is_the_pattern_that_begins_there() {
        let cfa = Cfa::XTrans(xtrans());
        assert_eq!(cfa.shifted(0, 0), cfa);
        assert_eq!(cfa.shifted(6, 12), cfa);
        assert_ne!(cfa.shifted(3, 0), cfa);
        for (left, top) in [(1, 0), (0, 1), (5, 4), (7, 13), (3, 3)] {
            let moved = cfa.shifted(left, top);
            for y in 0..6 {
                for x in 0..6 {
                    assert_eq!(moved.channel(x, y), cfa.channel(x + left, y + top));
                }
            }
        }
    }

    #[test]
    fn six_by_six_colours_without_all_three_in_any_three_by_three_are_no_xtrans_pattern() {
        assert_eq!(XTrans::new([[Channel::Green; 6]; 6]), None);
        let mut rows = xtrans().rows();
        // The blues of the first three rows and columns made green: those nine sites have none.
        rows[1][2] = Channel::Green;
        rows[2][0] = Channel::Green;
        assert_eq!(XTrans::new(rows), None);
        assert_eq!(XTrans::new(xtrans().rows()), Some(xtrans()));
    }

    #[test]
    fn a_mosaic_behind_xtrans_has_a_period_of_six_by_six_sites_at_least() {
        let mosaic = |width, height| Mosaic {
            width,
            height,
            cfa: Cfa::XTrans(xtrans()),
            bits: 14,
            samples: vec![0; width as usize * height as usize],
        };
        assert_eq!(mosaic(6, 6).check(), Ok(()));
        assert_eq!(
            mosaic(5, 8).check(),
            Err(RawError::TooSmall {
                width: 5,
                height: 8
            })
        );
    }

    #[test]
    fn the_colour_of_a_site_read_in_a_mirror_is_that_of_the_site_that_is_read() {
        let plane = Plane {
            width: 7,
            height: 7,
            cfa: Cfa::XTrans(xtrans()),
            values: vec![0.0; 49],
        };
        // Column −1 is column 1, row 7 is row 5.
        assert_eq!(plane.channel_at(-1, 0), plane.channel(1, 0));
        assert_eq!(plane.channel_at(2, 7), plane.channel(2, 5));
        assert_eq!(plane.channel_at(3, 4), plane.channel(3, 4));
    }
}
