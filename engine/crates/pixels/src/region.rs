//! A rectangle of samples read from a set or written into one, across its tiles (photo spec
//! §5.8, §6.3).
//!
//! A rectangle is in the set's own samples at the level read: of a set of cell 1 those are
//! pixels, of a set of a larger cell its corner samples (§5.1); at level `n` the set's samples are
//! those of its pyramid, `ceil(W / 2^n) × ceil(H / 2^n)` of them, each made from the two by two of
//! the level before that lie inside the set. To level 8 they are the pyramids of its tiles
//! ([`Store::mips`]); past it, the level-8 samples of `2^(n−8) × 2^(n−8)` tiles halved by the same
//! rule. Outside the set a read gives its fill: transparent, the mask's fill, no displacement.
//!
//! A write replaces the samples of the set under the plane (what lies outside the set is left
//! out) and gives the set with the tiles that change staged, or stored where `persist`; a tile
//! that becomes all fill is left out of it, and its samples outside the set are made fill, so that
//! a tile of the same samples has the same digest whatever was beyond the set's edge before.

use std::ops::Range;
use std::sync::Arc;

use crate::mips::{fill_of, Mips};
use crate::tile::SAMPLES;
use crate::{
    byte_of, float_of_half, half_of, Digest, Format, PixelsError, Plane, Rect, Store, Tile,
    TileSet, TILE,
};

/// A sample of a plane as a format keeps it.
trait Sample: Copy {
    /// The format of the sets that it is read from and written into.
    const FORMAT: Format;

    /// The sample whose bytes are `bytes` (those of one sample).
    fn of_bytes(bytes: &[u8]) -> Self;

    /// It written into `bytes` (those of one sample).
    fn write(self, bytes: &mut [u8]);

    /// The fill of `set`: what a sample outside it, or of a tile left out of it, is.
    fn fill(set: &TileSet) -> Self;

    /// Its channels as floats (those it has first, the others 0).
    fn channels(self) -> [f32; 4];

    /// The sample of `channels`, rounded as the format keeps it.
    fn of_channels(channels: [f32; 4]) -> Self;
}

impl Sample for [f32; 4] {
    const FORMAT: Format = Format::Rgba16f;

    fn of_bytes(bytes: &[u8]) -> Self {
        let mut sample = [0.0; 4];
        for (value, pair) in sample.iter_mut().zip(bytes.as_chunks::<2>().0) {
            *value = float_of_half(u16::from_le_bytes(*pair));
        }
        sample
    }

    fn write(self, bytes: &mut [u8]) {
        for (pair, value) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(self) {
            *pair = half_of(value).to_le_bytes();
        }
    }

    fn fill(_set: &TileSet) -> Self {
        [0.0; 4]
    }

    fn channels(self) -> [f32; 4] {
        self
    }

    fn of_channels(channels: [f32; 4]) -> Self {
        channels.map(|value| float_of_half(half_of(value)))
    }
}

impl Sample for [f32; 2] {
    const FORMAT: Format = Format::Rg16f;

    fn of_bytes(bytes: &[u8]) -> Self {
        let mut sample = [0.0; 2];
        for (value, pair) in sample.iter_mut().zip(bytes.as_chunks::<2>().0) {
            *value = float_of_half(u16::from_le_bytes(*pair));
        }
        sample
    }

    fn write(self, bytes: &mut [u8]) {
        for (pair, value) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(self) {
            *pair = half_of(value).to_le_bytes();
        }
    }

    fn fill(_set: &TileSet) -> Self {
        [0.0; 2]
    }

    fn channels(self) -> [f32; 4] {
        [self[0], self[1], 0.0, 0.0]
    }

    fn of_channels(channels: [f32; 4]) -> Self {
        [
            float_of_half(half_of(channels[0])),
            float_of_half(half_of(channels[1])),
        ]
    }
}

impl Sample for u8 {
    const FORMAT: Format = Format::R8;

    fn of_bytes(bytes: &[u8]) -> Self {
        bytes[0]
    }

    fn write(self, bytes: &mut [u8]) {
        bytes[0] = self;
    }

    fn fill(set: &TileSet) -> Self {
        set.fill
    }

    fn channels(self) -> [f32; 4] {
        [f32::from(self), 0.0, 0.0, 0.0]
    }

    fn of_channels(channels: [f32; 4]) -> Self {
        byte_of(f64::from(channels[0]))
    }
}

/// The highest level that is not all one sample: a set has at most 2^20 samples on a side.
const HIGHEST: u32 = Mips::LAST + 21;

/// A place among samples as an index of `data` (0 for one before the first, which none is).
fn index(at: i64) -> usize {
    usize::try_from(at).unwrap_or(0)
}

/// A count of samples as a place among them.
fn place(at: usize) -> i64 {
    i64::try_from(at).unwrap_or(i64::MAX)
}

/// The tiles of `side` samples that the samples `from..to` (from 0 on) lie in.
fn tiles_over(from: i64, to: i64, side: i64) -> Range<u32> {
    let side = u64::try_from(side).unwrap_or(1).max(1);
    let first = u64::try_from(from).unwrap_or(0) / side;
    let end = u64::try_from(to).unwrap_or(0).div_ceil(side);
    u32::try_from(first).unwrap_or(u32::MAX)..u32::try_from(end).unwrap_or(u32::MAX)
}

/// Check that `set` is of `format` and passes its check.
fn expect(set: &TileSet, format: Format) -> Result<(), PixelsError> {
    if set.format != format {
        return Err(PixelsError::Format(format!(
            "a set of {} is not read or written as {format}",
            set.format
        )));
    }
    set.check()
}

/// The samples of a tile at a level: of level 0 the tile's own; past it, its pyramid's.
enum Source {
    Tile(Arc<Tile>),
    Mips(Arc<Mips>),
}

impl Source {
    /// The samples of the tile at `(column, row)` of `set`, whose digest is `digest`, at `level`
    /// (at most [`Mips::LAST`]).
    fn of(
        store: &Store,
        set: &TileSet,
        (column, row): (u32, u32),
        digest: &Digest,
        level: u32,
    ) -> Result<Source, PixelsError> {
        if level > 0 {
            return Ok(Source::Mips(store.mips(set, column, row)?));
        }
        let tile = store.tile(digest)?;
        if tile.format() != set.format {
            return Err(PixelsError::Format(format!(
                "the tile {digest} of a set of {} is of {}",
                set.format,
                tile.format()
            )));
        }
        Ok(Source::Tile(tile))
    }

    /// Its samples at `level`, row after row.
    fn bytes(&self, level: u32) -> &[u8] {
        match self {
            Source::Tile(tile) => tile.bytes(),
            Source::Mips(mips) => &mips.levels[level as usize],
        }
    }
}

/// The samples of `rect` of `set` at `level`, the fill outside it.
fn read<T: Sample>(
    store: &Store,
    set: &TileSet,
    rect: Rect,
    level: u32,
) -> Result<Plane<T>, PixelsError> {
    expect(set, T::FORMAT)?;
    let (width, height) = rect.size().ok_or(PixelsError::Outside)?;
    if (width as usize).checked_mul(height as usize).is_none() {
        return Err(PixelsError::Outside);
    }
    let mut plane = Plane::new(width, height, T::fill(set));
    if level > Mips::LAST {
        coarse(store, set, rect, level.min(HIGHEST), &mut plane)?;
        return Ok(plane);
    }
    let (across, down) = set.extent(level);
    let inside = rect.intersection(Rect::of_size(across, down));
    if inside.is_empty() {
        return Ok(plane);
    }
    let side = i64::from(Mips::side(level));
    let each = T::FORMAT.bytes_per_sample();
    let stride = i64::from(width);
    for row in tiles_over(inside.y0, inside.y1, side) {
        for column in tiles_over(inside.x0, inside.x1, side) {
            let Some(digest) = set.get(column, row) else {
                continue;
            };
            let source = Source::of(store, set, (column, row), &digest, level)?;
            let bytes = source.bytes(level);
            let (left, top) = (i64::from(column) * side, i64::from(row) * side);
            let block = inside.intersection(Rect::new(left, top, left + side, top + side));
            for y in block.y0..block.y1 {
                for x in block.x0..block.x1 {
                    let at = index((y - top) * side + (x - left)) * each;
                    plane.data[index((y - rect.y0) * stride + (x - rect.x0))] =
                        T::of_bytes(&bytes[at..at + each]);
                }
            }
        }
    }
    Ok(plane)
}

/// The samples of `rect` of `set` at `level`, past the levels of its tiles' pyramids: the
/// level-8 samples of the tiles under them halved again and again by the rule of the pyramids,
/// written into `plane` (the fill already).
fn coarse<T: Sample>(
    store: &Store,
    set: &TileSet,
    rect: Rect,
    level: u32,
    plane: &mut Plane<T>,
) -> Result<(), PixelsError> {
    let (across, down) = set.extent(level);
    let inside = rect.intersection(Rect::of_size(across, down));
    if inside.is_empty() {
        return Ok(());
    }
    let halvings = level - Mips::LAST;
    let step = 1_i64 << halvings;
    // The level-8 samples, one a tile, of the tiles under `inside`: from a corner of a block of
    // `step` tiles, so that each halving here is one of the whole set.
    let grid = Rect::new(
        inside.x0 * step,
        inside.y0 * step,
        (inside.x1 * step).min(i64::from(set.columns())),
        (inside.y1 * step).min(i64::from(set.rows())),
    );
    let (grid_width, grid_height) = grid.size().ok_or(PixelsError::Outside)?;
    let mut width = grid_width as usize;
    let mut height = grid_height as usize;
    let mut values = Vec::with_capacity(width * height);
    for row in tiles_over(grid.y0, grid.y1, 1) {
        for column in tiles_over(grid.x0, grid.x1, 1) {
            let value = if set.get(column, row).is_some() {
                let mips = store.mips(set, column, row)?;
                T::of_bytes(mips.sample(Mips::LAST, 0, 0)).channels()
            } else {
                T::fill(set).channels()
            };
            values.push(value);
        }
    }
    for _ in 0..halvings {
        let (next_width, next_height) = (width.div_ceil(2), height.div_ceil(2));
        let mut next = Vec::with_capacity(next_width * next_height);
        for y in 0..next_height {
            for x in 0..next_width {
                let mut sum = [0.0_f32; 4];
                let mut count = 0.0_f32;
                for row in 2 * y..(2 * y + 2).min(height) {
                    for column in 2 * x..(2 * x + 2).min(width) {
                        for (total, channel) in sum.iter_mut().zip(values[row * width + column]) {
                            *total += channel;
                        }
                        count += 1.0;
                    }
                }
                next.push(T::of_channels(sum.map(|total| total / count)).channels());
            }
        }
        values = next;
        width = next_width;
        height = next_height;
    }
    let wide = i64::from(plane.width);
    for y in 0..height {
        for x in 0..width {
            let (at_x, at_y) = (inside.x0 + place(x), inside.y0 + place(y));
            if inside.contains(at_x, at_y) {
                plane.data[index((at_y - rect.y0) * wide + (at_x - rect.x0))] =
                    T::of_channels(values[y * width + x]);
            }
        }
    }
    Ok(())
}

/// The samples of a tile outside its set (`inside` of them across and down lie in it) made the
/// fill, whose bytes of one sample are `filler`.
fn filled_outside(bytes: &mut [u8], inside: (u32, u32), filler: &[u8]) {
    if inside == (TILE, TILE) {
        return;
    }
    let size = filler.len();
    for y in 0..TILE {
        for x in 0..TILE {
            if x >= inside.0 || y >= inside.1 {
                let at = (y as usize * TILE as usize + x as usize) * size;
                bytes[at..at + size].copy_from_slice(filler);
            }
        }
    }
}

/// `base` with the samples of `plane` written at `origin`: the tiles that change staged, or
/// stored where `persist`, those that become all fill left out.
fn write<T: Sample>(
    store: &Store,
    base: &TileSet,
    origin: (i64, i64),
    plane: &Plane<T>,
    persist: bool,
) -> Result<TileSet, PixelsError> {
    expect(base, T::FORMAT)?;
    if plane.data.len() != plane.width as usize * plane.height as usize {
        return Err(PixelsError::Format(format!(
            "a plane of {} × {} holds {} samples",
            plane.width,
            plane.height,
            plane.data.len()
        )));
    }
    let written = Rect::new(
        origin.0,
        origin.1,
        origin.0.saturating_add(i64::from(plane.width)),
        origin.1.saturating_add(i64::from(plane.height)),
    );
    let area = written.intersection(Rect::of_size(base.width, base.height));
    if area.is_empty() {
        return Ok(base.clone());
    }
    let each = T::FORMAT.bytes_per_sample();
    let filler = fill_of(base.format, base.fill);
    let side = i64::from(TILE);
    let stride = i64::from(plane.width);
    let mut changed = vec![];
    for row in tiles_over(area.y0, area.y1, side) {
        for column in tiles_over(area.x0, area.x1, side) {
            let mut bytes = match base.get(column, row) {
                Some(digest) => {
                    let tile = Source::of(store, base, (column, row), &digest, 0)?;
                    tile.bytes(0).to_vec()
                }
                None => filler[..each].repeat(SAMPLES),
            };
            let (left, top) = (i64::from(column) * side, i64::from(row) * side);
            let block = area.intersection(Rect::new(left, top, left + side, top + side));
            let mut differs = false;
            let mut sample = [0u8; 8];
            for y in block.y0..block.y1 {
                for x in block.x0..block.x1 {
                    let value = plane.data[index((y - written.y0) * stride + (x - written.x0))];
                    value.write(&mut sample[..each]);
                    let at = index((y - top) * side + (x - left)) * each;
                    if bytes[at..at + each] != sample[..each] {
                        bytes[at..at + each].copy_from_slice(&sample[..each]);
                        differs = true;
                    }
                }
            }
            if !differs {
                continue;
            }
            filled_outside(&mut bytes, base.inside(column, row), &filler[..each]);
            let tile = Tile::new(base.format, bytes)?;
            let placed = if tile.is_uniform(filler[0]) {
                None
            } else if persist {
                Some(store.put_tile(&tile)?)
            } else {
                Some(store.stage_tile(tile))
            };
            changed.push((column, row, placed));
        }
    }
    Ok(base.with(changed))
}

/// The premultiplied RGBA of `rect` of `set` (rgba16f) at `level`, transparent outside it.
///
/// # Errors
/// [`PixelsError::Format`]: the set is of another format or fails its check, or a tile of it is
/// of another format; [`PixelsError::Outside`]: the rectangle ends before it starts;
/// [`PixelsError::Missing`] and [`PixelsError::Io`]: a tile of it cannot be read.
pub fn read_rgba(
    store: &Store,
    set: &TileSet,
    rect: Rect,
    level: u32,
) -> Result<Plane<[f32; 4]>, PixelsError> {
    read(store, set, rect, level)
}

/// The bytes of `rect` of `set` (r8) at `level`, its fill outside it.
///
/// # Errors
/// As [`read_rgba`].
pub fn read_r8(
    store: &Store,
    set: &TileSet,
    rect: Rect,
    level: u32,
) -> Result<Plane<u8>, PixelsError> {
    read(store, set, rect, level)
}

/// The displacements (dx, dy, picture pixels) of `rect` of `set` (rg16f), in its corner samples,
/// no displacement outside it.
///
/// # Errors
/// As [`read_rgba`].
pub fn read_field(
    store: &Store,
    set: &TileSet,
    rect: Rect,
) -> Result<Plane<[f32; 2]>, PixelsError> {
    read(store, set, rect, 0)
}

/// The set `base` (rgba16f) with the samples of `plane` written at `origin` (replacing): the
/// tiles that change staged, or stored where `persist`, those that become transparent left out.
///
/// # Errors
/// [`PixelsError::Format`]: the set is of another format or fails its check, or the plane does
/// not hold its samples; [`PixelsError::Missing`] and [`PixelsError::Io`]: a tile of it cannot
/// be read, or one cannot be stored.
pub fn write_rgba(
    store: &Store,
    base: &TileSet,
    origin: (i64, i64),
    plane: &Plane<[f32; 4]>,
    persist: bool,
) -> Result<TileSet, PixelsError> {
    write(store, base, origin, plane, persist)
}

/// The set `base` (r8) with the bytes of `plane` written at `origin` (replacing): the tiles that
/// change staged, or stored where `persist`, those that become all its fill left out.
///
/// # Errors
/// As [`write_rgba`].
pub fn write_r8(
    store: &Store,
    base: &TileSet,
    origin: (i64, i64),
    plane: &Plane<u8>,
    persist: bool,
) -> Result<TileSet, PixelsError> {
    write(store, base, origin, plane, persist)
}

/// The set `base` (rg16f) with the displacements of `plane` written at `origin` (replacing),
/// in its corner samples: the tiles that change staged, or stored where `persist`, those that
/// become no displacement left out.
///
/// # Errors
/// As [`write_rgba`].
pub fn write_field(
    store: &Store,
    base: &TileSet,
    origin: (i64, i64),
    plane: &Plane<[f32; 2]>,
    persist: bool,
) -> Result<TileSet, PixelsError> {
    write(store, base, origin, plane, persist)
}
