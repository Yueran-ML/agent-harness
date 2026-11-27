//! The pyramid of one tile (photo spec §5.8, §6.3): level `k` is a square of `256 >> k` samples,
//! `k = 0..=8`, each sample the mean of the two by two samples of the level before it that lie
//! inside the set's extent: fewer at the set's right and bottom edges, as
//! `server/src/photo/still.rs` (`Level::halved`) makes the levels of the background, and the fill
//! where none does. So a layer's coarse levels meet the background's at the picture's edges as
//! they do inside. Half floats are averaged as `f32` and rounded to the nearest half; bytes are
//! averaged so and rounded to the nearest byte.

use crate::tile::Tile;
use crate::{byte_of, float_of_half, half_of, Format, TILE};

/// The pyramid of one tile: `levels[k]` holds the samples (bytes, in the tile's format) of a
/// square of side `256 >> k`, row after row, `k = 0..=8`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mips {
    pub format: Format,
    pub levels: Vec<Vec<u8>>,
}

impl Mips {
    /// The coarsest level of a tile's pyramid: one sample.
    pub const LAST: u32 = 8;

    /// The side of level `level` of a tile's pyramid, in its samples.
    #[must_use]
    pub const fn side(level: u32) -> u32 {
        TILE >> level
    }

    /// The bytes of the sample `(x, y)` of level `level`.
    ///
    /// # Panics
    /// The level or the sample is not of the pyramid.
    #[must_use]
    pub fn sample(&self, level: u32, x: u32, y: u32) -> &[u8] {
        let side = Mips::side(level) as usize;
        let each = self.format.bytes_per_sample();
        let at = (y as usize * side + x as usize) * each;
        &self.levels[level as usize][at..at + each]
    }

    /// How many bytes its levels take together.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.levels.iter().map(Vec::len).sum()
    }

    /// The pyramid of `tile`, of which `inside` samples across and down lie inside its set
    /// (`TileSet::inside`), the others being `fill` (a byte of r8; 0 of the others).
    pub(crate) fn of(tile: &Tile, inside: (u32, u32), fill: u8) -> Mips {
        let format = tile.format();
        let each = format.bytes_per_sample();
        let filler = fill_of(format, fill);
        let mut first = tile.bytes().to_vec();
        for y in 0..TILE {
            for x in 0..TILE {
                if x >= inside.0 || y >= inside.1 {
                    let at = (y as usize * TILE as usize + x as usize) * each;
                    first[at..at + each].copy_from_slice(&filler[..each]);
                }
            }
        }
        let mut levels = vec![first];
        let mut before = inside;
        for level in 1..=Mips::LAST {
            let now = (before.0.div_ceil(2), before.1.div_ceil(2));
            let halved = halve(
                format,
                &levels[levels.len() - 1],
                level,
                before,
                now,
                filler,
            );
            levels.push(halved);
            before = now;
        }
        Mips { format, levels }
    }

    /// The pyramid of a tile that is all `fill`, whatever lies inside its set: of a tile left
    /// out, which is fill everywhere.
    pub(crate) fn uniform(format: Format, fill: u8) -> Mips {
        let filler = fill_of(format, fill);
        let each = format.bytes_per_sample();
        let levels = (0..=Mips::LAST)
            .map(|level| {
                let side = Mips::side(level) as usize;
                filler[..each].repeat(side * side)
            })
            .collect();
        Mips { format, levels }
    }
}

/// The bytes of one sample of fill of `format` (the first `bytes_per_sample` of them).
pub(crate) fn fill_of(format: Format, fill: u8) -> [u8; 8] {
    match format {
        Format::R8 => [fill, 0, 0, 0, 0, 0, 0, 0],
        Format::Rgba16f | Format::Rg16f => [0; 8],
    }
}

/// Level `level` of a tile's pyramid made from the level before it, `previous`: each sample the
/// mean of the samples of `previous` under it that lie inside the set (`before` of them across
/// and down there), the samples of no such one (outside `extent`) the fill.
fn halve(
    format: Format,
    previous: &[u8],
    level: u32,
    before: (u32, u32),
    extent: (u32, u32),
    filler: [u8; 8],
) -> Vec<u8> {
    let each = format.bytes_per_sample();
    let side = Mips::side(level);
    let finer = Mips::side(level - 1) as usize;
    let mut halved = Vec::with_capacity(side as usize * side as usize * each);
    for y in 0..side {
        for x in 0..side {
            if x >= extent.0 || y >= extent.1 {
                halved.extend_from_slice(&filler[..each]);
                continue;
            }
            let mut sum = [0.0_f32; 4];
            let mut count = 0.0_f32;
            for row in 2 * y..(2 * y + 2).min(before.1) {
                for column in 2 * x..(2 * x + 2).min(before.0) {
                    let at = (row as usize * finer + column as usize) * each;
                    add(format, &previous[at..at + each], &mut sum);
                    count += 1.0;
                }
            }
            let mut sample = [0u8; 8];
            mean(format, sum, count, &mut sample);
            halved.extend_from_slice(&sample[..each]);
        }
    }
    halved
}

/// The channels of the sample `bytes` of `format` added to `sum`.
fn add(format: Format, bytes: &[u8], sum: &mut [f32; 4]) {
    match format {
        Format::R8 => sum[0] += f32::from(bytes[0]),
        Format::Rgba16f | Format::Rg16f => {
            for (total, pair) in sum.iter_mut().zip(bytes.as_chunks::<2>().0) {
                *total += float_of_half(u16::from_le_bytes(*pair));
            }
        }
    }
}

/// The mean of `count` samples whose channels add up to `sum`, written as a sample of `format`
/// into `sample`.
fn mean(format: Format, sum: [f32; 4], count: f32, sample: &mut [u8; 8]) {
    match format {
        Format::R8 => sample[0] = byte_of(f64::from(sum[0] / count)),
        Format::Rgba16f | Format::Rg16f => {
            let channels = format.bytes_per_sample() / 2;
            for (pair, total) in sample.as_chunks_mut::<2>().0[..channels]
                .iter_mut()
                .zip(sum)
            {
                *pair = half_of(total / count).to_le_bytes();
            }
        }
    }
}
