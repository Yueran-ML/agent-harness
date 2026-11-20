//! How a photograph is turned and mirrored to be shown upright: the eight orientations of EXIF,
//! and the pixels of a still put upright by one of them.

use super::{Pixels, Samples};

/// How the pixels of a still, as they are stored, are shown upright: mirrored left to right or
/// not, and then turned clockwise by a quarter turn or more. These are the eight orientations of
/// EXIF (tag 274) and of TIFF, which [`Orientation::from_exif`] reads and [`Orientation::exif`]
/// writes:
///
/// | EXIF | as stored, the first row is shown | the first column is shown | here |
/// |---|---|---|---|
/// | 1 | at the top | on the left | as it is |
/// | 2 | at the top | on the right | mirrored |
/// | 3 | at the bottom | on the right | turned 180° |
/// | 4 | at the bottom | on the left | mirrored, turned 180° (upside down) |
/// | 5 | on the left | at the top | mirrored, turned 270° (across its diagonal) |
/// | 6 | on the right | at the top | turned 90° |
/// | 7 | on the right | at the bottom | mirrored, turned 90° |
/// | 8 | on the left | at the bottom | turned 270° |
///
/// The turn is that of [`columbina_model::VideoFacts::rotation`], and the mirror that of
/// [`columbina_model::VideoFacts::mirror`], which comes first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Orientation {
    /// Quarter turns clockwise, from 0 to 3.
    quarters: u8,
    mirror: bool,
}

impl Orientation {
    /// As it is stored (EXIF 1).
    pub const UPRIGHT: Self = Self {
        quarters: 0,
        mirror: false,
    };

    /// The orientation that EXIF numbers `value`, from 1 to 8; none for another number.
    #[must_use]
    pub fn from_exif(value: u32) -> Option<Self> {
        let (quarters, mirror) = match value {
            1 => (0, false),
            2 => (0, true),
            3 => (2, false),
            4 => (2, true),
            5 => (3, true),
            6 => (1, false),
            7 => (1, true),
            8 => (3, false),
            _ => return None,
        };
        Some(Self { quarters, mirror })
    }

    /// Its number in EXIF, from 1 to 8.
    #[must_use]
    pub fn exif(self) -> u16 {
        match (self.quarters, self.mirror) {
            (0, false) => 1,
            (0, true) => 2,
            (2, false) => 3,
            (2, true) => 4,
            (3, true) => 5,
            (1, false) => 6,
            (1, true) => 7,
            _ => 8,
        }
    }

    /// Turned `degrees` clockwise (a multiple of 90, taken modulo 360; another is taken as the
    /// quarter turns below it), after it is mirrored left to right where `mirror` is.
    #[must_use]
    pub fn turned(degrees: i16, mirror: bool) -> Self {
        let quarters = u8::try_from(degrees.rem_euclid(360) / 90).unwrap_or(0);
        Self { quarters, mirror }
    }

    /// How far it is turned clockwise, in degrees: 0, 90, 180 or 270.
    #[must_use]
    pub fn rotation(self) -> i16 {
        i16::from(self.quarters) * 90
    }

    /// Whether it is mirrored left to right, before it is turned.
    #[must_use]
    pub fn mirror(self) -> bool {
        self.mirror
    }

    /// The orientation that a display matrix of libav says (as `AV_PKT_DATA_DISPLAYMATRIX` lays
    /// it out, nine words), to the nearest quarter turn: libav makes one of the orientation of
    /// EXIF, and of the `irot` and `imir` of HEIF. None for a matrix that turns nothing.
    #[must_use]
    pub fn of_display_matrix(matrix: &[i32; 9]) -> Option<Self> {
        // The matrix is a turn, then a mirror left to right where it mirrors at all
        // (`crate::probe`): mirrored first, the same picture is turned the other way.
        let turn = crate::probe::clockwise(matrix)?;
        let mirror = i64::from(matrix[0]) * i64::from(matrix[4])
            - i64::from(matrix[1]) * i64::from(matrix[3])
            < 0;
        Some(if mirror {
            Self::turned(360 - turn, true)
        } else {
            Self::turned(turn, false)
        })
    }

    /// The width and height of a picture of `stored` pixels, as it is shown.
    #[must_use]
    pub fn shown_size(self, stored: (u32, u32)) -> (u32, u32) {
        if self.quarters % 2 == 1 {
            (stored.1, stored.0)
        } else {
            stored
        }
    }

    /// The pixel of a picture of `stored` pixels that is shown at `(x, y)` of the picture as it
    /// is shown.
    #[must_use]
    pub fn stored_at(self, stored: (u32, u32), x: u32, y: u32) -> (u32, u32) {
        let (width, height) = stored;
        // Turned back, into the picture as it is mirrored.
        let (x, y) = match self.quarters {
            1 => (y, height - 1 - x),
            2 => (width - 1 - x, height - 1 - y),
            3 => (width - 1 - y, x),
            _ => (x, y),
        };
        if self.mirror {
            (width - 1 - x, y)
        } else {
            (x, y)
        }
    }

    /// The pixels shown upright: moved as this orientation says, every sample kept as it is.
    #[must_use]
    pub fn apply(self, pixels: &Pixels) -> Pixels {
        let channels = pixels.channels.count();
        let samples = match &pixels.samples {
            Samples::U8(stored) => Samples::U8(self.moved(stored, pixels, channels)),
            Samples::U16(stored) => Samples::U16(self.moved(stored, pixels, channels)),
            Samples::F32(stored) => Samples::F32(self.moved(stored, pixels, channels)),
        };
        let (width, height) = self.shown_size((pixels.width, pixels.height));
        Pixels {
            width,
            height,
            channels: pixels.channels,
            samples,
        }
    }

    /// The samples of `stored`, `channels` a pixel, laid out as the picture is shown.
    fn moved<T: Copy>(self, stored: &[T], pixels: &Pixels, channels: usize) -> Vec<T> {
        if self == Self::UPRIGHT {
            return stored.to_vec();
        }
        let size = (pixels.width, pixels.height);
        let (width, height) = self.shown_size(size);
        let mut shown = Vec::with_capacity(stored.len());
        for y in 0..height {
            for x in 0..width {
                let (from_x, from_y) = self.stored_at(size, x, y);
                let at = (from_y as usize * pixels.width as usize + from_x as usize) * channels;
                shown.extend_from_slice(&stored[at..at + channels]);
            }
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photo::Channels;

    /// A picture of 3 × 2 whose pixels are numbered from 0, row by row.
    fn numbered() -> Pixels {
        Pixels {
            width: 3,
            height: 2,
            channels: Channels::Gray,
            samples: Samples::U8((0..6).collect()),
        }
    }

    fn shown(orientation: u32) -> (u32, u32, Vec<u8>) {
        let pixels = Orientation::from_exif(orientation)
            .unwrap()
            .apply(&numbered());
        let Samples::U8(samples) = pixels.samples else {
            unreachable!()
        };
        (pixels.width, pixels.height, samples)
    }

    #[test]
    fn each_orientation_of_exif_shows_the_first_row_and_column_where_exif_says() {
        // As stored:  0 1 2
        //             3 4 5
        assert_eq!(shown(1), (3, 2, vec![0, 1, 2, 3, 4, 5]));
        // The first column on the right.
        assert_eq!(shown(2), (3, 2, vec![2, 1, 0, 5, 4, 3]));
        // The first row at the bottom, the first column on the right.
        assert_eq!(shown(3), (3, 2, vec![5, 4, 3, 2, 1, 0]));
        // The first row at the bottom, the first column on the left.
        assert_eq!(shown(4), (3, 2, vec![3, 4, 5, 0, 1, 2]));
        // The first row on the left, the first column at the top: across the diagonal.
        assert_eq!(shown(5), (2, 3, vec![0, 3, 1, 4, 2, 5]));
        // The first row on the right, the first column at the top.
        assert_eq!(shown(6), (2, 3, vec![3, 0, 4, 1, 5, 2]));
        // The first row on the right, the first column at the bottom.
        assert_eq!(shown(7), (2, 3, vec![5, 2, 4, 1, 3, 0]));
        // The first row on the left, the first column at the bottom.
        assert_eq!(shown(8), (2, 3, vec![2, 5, 1, 4, 0, 3]));
    }

    #[test]
    fn every_orientation_is_read_and_written_as_its_number_and_only_those_are() {
        for value in 1..=8 {
            assert_eq!(
                u32::from(Orientation::from_exif(value).unwrap().exif()),
                value
            );
        }
        assert_eq!(Orientation::from_exif(0), None);
        assert_eq!(Orientation::from_exif(9), None);
        assert_eq!(Orientation::default(), Orientation::UPRIGHT);
        assert_eq!(Orientation::UPRIGHT.exif(), 1);
    }

    #[test]
    fn the_turn_and_the_mirror_are_those_of_the_facts_of_a_picture() {
        let of = |value| {
            let orientation = Orientation::from_exif(value).unwrap();
            (orientation.rotation(), orientation.mirror())
        };
        assert_eq!(of(1), (0, false));
        assert_eq!(of(6), (90, false));
        assert_eq!(of(3), (180, false));
        assert_eq!(of(8), (270, false));
        assert_eq!(of(2), (0, true));
        assert_eq!(of(7), (90, true));
        assert_eq!(of(4), (180, true));
        assert_eq!(of(5), (270, true));
        assert_eq!(
            Orientation::turned(-90, false),
            Orientation::from_exif(8).unwrap()
        );
        assert_eq!(
            Orientation::turned(450, true),
            Orientation::from_exif(7).unwrap()
        );
    }

    #[test]
    fn samples_of_every_kind_and_every_channel_move_together() {
        let pixels = Pixels {
            width: 2,
            height: 1,
            channels: Channels::Rgba,
            samples: Samples::F32(vec![0.0, 0.1, 0.2, 0.3, 1.0, 1.1, 1.2, 1.3]),
        };
        let turned = Orientation::from_exif(6).unwrap().apply(&pixels);
        assert_eq!((turned.width, turned.height), (1, 2));
        assert_eq!(
            turned.samples,
            Samples::F32(vec![0.0, 0.1, 0.2, 0.3, 1.0, 1.1, 1.2, 1.3])
        );
        let mirrored = Orientation::from_exif(2).unwrap().apply(&Pixels {
            samples: Samples::U16(vec![1, 2, 3, 4, 5, 6, 7, 8]),
            ..pixels
        });
        assert_eq!(mirrored.samples, Samples::U16(vec![5, 6, 7, 8, 1, 2, 3, 4]));
    }

    #[test]
    fn the_matrices_that_libav_makes_of_each_orientation_of_exif_are_read_back() {
        const ONE: i32 = 1 << 16;
        const W: i32 = 1 << 30;
        // As libav 8.1 exports the orientation of EXIF of a JPEG, for each number from 1 to 8
        // (read with `ffprobe -show_frames`).
        let matrices: [[i32; 9]; 8] = [
            [ONE, 0, 0, 0, ONE, 0, 0, 0, W],
            [-ONE, 0, 0, 0, ONE, 0, 0, 0, W],
            [-ONE, 0, 0, 0, -ONE, 0, 0, 0, W],
            [ONE, 0, 0, 0, -ONE, 0, 0, 0, W],
            [0, ONE, 0, ONE, 0, 0, 0, 0, W],
            [0, ONE, 0, -ONE, 0, 0, 0, 0, W],
            [0, -ONE, 0, -ONE, 0, 0, 0, 0, W],
            [0, -ONE, 0, ONE, 0, 0, 0, 0, W],
        ];
        for (matrix, value) in matrices.iter().zip(1..) {
            assert_eq!(
                Orientation::of_display_matrix(matrix),
                Orientation::from_exif(value),
                "{value}"
            );
        }
        assert_eq!(Orientation::of_display_matrix(&[0; 9]), None);
    }
}
