//! A set: the tiles of a bitmap in their places (photo spec §5.1), written as compact JSON with
//! its fields in this order and no spaces. Its digest is the SHA-256 of those bytes, and its file
//! is them. A tile all of the set's fill (0 of rgba16f and rg16f) is never stored: the set leaves
//! it out.
//!
//! How its samples lie on the picture is told by its cell alone, whatever its format: of a set of
//! **cell 1** (pixel layers, masks, selections) sample `(i, j)` is the pixel whose centre is at
//! picture `(i + ½, j + ½)`; of a set of **cell > 1** (cell 4: liquify fields, freeze masks, the
//! masks of analyses) sample `(i, j)` is at picture `(i · cell, j · cell)`, on the corners of its
//! cells, so that a set over a picture of `W × H` has `ceil(W / cell) + 1 × ceil(H / cell) + 1`
//! samples, read bilinearly between them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Digest, Format, PixelsError, TILE};

/// The most samples that a set has on a side.
pub const MOST_SIDE: u32 = 1 << 20;

/// The largest cell of a set, in picture pixels.
pub const MOST_CELL: u32 = TILE;

/// A tile in its place: `[column, row, "hex"]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Placed(pub u32, pub u32, pub Digest);

/// The tiles of a bitmap in their places.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileSet {
    /// What its samples are.
    pub format: Format,
    /// How many samples it has across and down.
    pub width: u32,
    pub height: u32,
    /// How many picture pixels a sample is each way: 1, or a cell of corner samples (4).
    pub cell: u32,
    /// Of a set of r8, the value of a tile left out (and of every sample outside it); 0, and not
    /// written, unless set. Of the other formats 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fill: u8,
    /// Its tiles that are not all fill, in the order of their rows then of their columns, each
    /// once.
    pub tiles: Vec<Placed>,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
fn is_zero(value: &u8) -> bool {
    *value == 0
}

/// `side` halved `level` times, rounded up each time: of a side of at least 1, at least 1.
fn halved(side: u32, level: u32) -> u32 {
    match 1_u32.checked_shl(level) {
        Some(step) => side.div_ceil(step),
        None => u32::from(side > 0),
    }
}

impl TileSet {
    /// The set of `width × height` samples of `format` and `cell` with no tiles: all fill (0).
    #[must_use]
    pub fn new(format: Format, width: u32, height: u32, cell: u32) -> TileSet {
        TileSet {
            format,
            width,
            height,
            cell,
            fill: 0,
            tiles: vec![],
        }
    }

    /// How many samples a set of `cell` has over a picture of `picture` pixels (width, height):
    /// as many as its pixels of cell 1; `ceil(W / cell) + 1 × ceil(H / cell) + 1` corners of a
    /// larger cell.
    #[must_use]
    pub fn samples_over(picture: (u32, u32), cell: u32) -> (u32, u32) {
        if cell <= 1 {
            picture
        } else {
            (picture.0.div_ceil(cell) + 1, picture.1.div_ceil(cell) + 1)
        }
    }

    /// The set of `format` and `cell` over a picture of `picture` pixels, with no tiles.
    #[must_use]
    pub fn over_picture(format: Format, picture: (u32, u32), cell: u32) -> TileSet {
        let (width, height) = TileSet::samples_over(picture, cell);
        TileSet::new(format, width, height, cell)
    }

    /// How many tiles it has across.
    #[must_use]
    pub fn columns(&self) -> u32 {
        self.width.div_ceil(TILE)
    }

    /// How many tiles it has down.
    #[must_use]
    pub fn rows(&self) -> u32 {
        self.height.div_ceil(TILE)
    }

    /// The digest of the tile at `(column, row)`; none where it is left out (all fill).
    #[must_use]
    pub fn get(&self, column: u32, row: u32) -> Option<Digest> {
        self.tiles
            .binary_search_by_key(&(row, column), |placed| (placed.1, placed.0))
            .ok()
            .map(|at| self.tiles[at].2)
    }

    /// It with the tiles given put in their places (none: left out, as fill).
    #[must_use]
    pub fn with(&self, changed: impl IntoIterator<Item = (u32, u32, Option<Digest>)>) -> TileSet {
        let mut placed: BTreeMap<(u32, u32), Digest> = self
            .tiles
            .iter()
            .map(|tile| ((tile.1, tile.0), tile.2))
            .collect();
        for (column, row, digest) in changed {
            if let Some(digest) = digest {
                placed.insert((row, column), digest);
            } else {
                placed.remove(&(row, column));
            }
        }
        TileSet {
            format: self.format,
            width: self.width,
            height: self.height,
            cell: self.cell,
            fill: self.fill,
            tiles: placed
                .into_iter()
                .map(|((row, column), digest)| Placed(column, row, digest))
                .collect(),
        }
    }

    /// Its canonical bytes: compact JSON, its fields in their order.
    #[must_use]
    pub fn canonical(&self) -> Vec<u8> {
        // A set has no map and nothing that fails to be written.
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// The SHA-256 of its canonical bytes: its name.
    #[must_use]
    pub fn digest(&self) -> Digest {
        Digest::of(&self.canonical())
    }

    /// Check that it can be: each side of 1 to [`MOST_SIDE`] samples, a cell of 1 to
    /// [`MOST_CELL`], a fill only of r8, its tiles in their range, in order, each once.
    ///
    /// # Errors
    /// [`PixelsError::Format`], saying what is wrong.
    pub fn check(&self) -> Result<(), PixelsError> {
        if !(1..=MOST_SIDE).contains(&self.width) || !(1..=MOST_SIDE).contains(&self.height) {
            return Err(PixelsError::Format(format!(
                "a set of {} × {} samples: each side is of 1 to {MOST_SIDE}",
                self.width, self.height
            )));
        }
        if !(1..=MOST_CELL).contains(&self.cell) {
            return Err(PixelsError::Format(format!(
                "a set of a cell of {}: a cell is of 1 to {MOST_CELL} pixels",
                self.cell
            )));
        }
        if self.fill != 0 && self.format != Format::R8 {
            return Err(PixelsError::Format(format!(
                "a set of {} has a fill of {}: only one of r8 has a fill",
                self.format, self.fill
            )));
        }
        let (columns, rows) = (self.columns(), self.rows());
        let mut last: Option<(u32, u32)> = None;
        for Placed(column, row, _) in &self.tiles {
            if *column >= columns || *row >= rows {
                return Err(PixelsError::Format(format!(
                    "a set of {columns} × {rows} tiles places one at ({column}, {row})"
                )));
            }
            if last.is_some_and(|before| before >= (*row, *column)) {
                return Err(PixelsError::Format(
                    "the tiles of a set are in the order of their rows, then of their columns, \
                     each once"
                        .to_owned(),
                ));
            }
            last = Some((*row, *column));
        }
        Ok(())
    }

    /// Where its sample `(i, j)` is, in picture pixels: the centre of a pixel of cell 1, a
    /// corner of the cells of a larger cell.
    #[must_use]
    pub fn position(&self, i: u32, j: u32) -> [f64; 2] {
        if self.cell <= 1 {
            [f64::from(i) + 0.5, f64::from(j) + 0.5]
        } else {
            let cell = f64::from(self.cell);
            [f64::from(i) * cell, f64::from(j) * cell]
        }
    }

    /// The place of the picture point `point` among its samples (fractional, so that sample
    /// `(i, j)` is at `[i, j]`): what a bilinear read between its samples takes.
    #[must_use]
    pub fn at_picture(&self, point: [f64; 2]) -> [f64; 2] {
        if self.cell <= 1 {
            [point[0] - 0.5, point[1] - 0.5]
        } else {
            let cell = f64::from(self.cell);
            [point[0] / cell, point[1] / cell]
        }
    }

    /// How many samples it has across and down at level `level` of its pyramid: each side
    /// halved `level` times, rounded up each time.
    #[must_use]
    pub fn extent(&self, level: u32) -> (u32, u32) {
        (halved(self.width, level), halved(self.height, level))
    }

    /// How many of its samples lie in the tile at `(column, row)`, across and down (at level 0):
    /// 256 each way but in the last column and row; 0 of a tile outside it.
    #[must_use]
    pub fn inside(&self, column: u32, row: u32) -> (u32, u32) {
        let across = self
            .width
            .saturating_sub(column.saturating_mul(TILE))
            .min(TILE);
        let down = self
            .height
            .saturating_sub(row.saturating_mul(TILE))
            .min(TILE);
        (across, down)
    }

    /// The provisional digests of its tiles: what is staged of it.
    #[must_use]
    pub fn provisional(&self) -> Vec<Digest> {
        self.tiles
            .iter()
            .map(|placed| placed.2)
            .filter(Digest::is_provisional)
            .collect()
    }
}
