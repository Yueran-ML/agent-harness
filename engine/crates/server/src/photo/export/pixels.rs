//! The pixels of a photo as it is exported, a row at a time from the top: R, G and B floats of
//! linear BT.2020 ([`super::super::draw::Output::Working`]), at the size that it is written.
//!
//! # Bands and tiles
//!
//! The photo is drawn at the scale that the size of the export asks for ([`super::size`]) in
//! bands of rows across its whole width, each band in tiles of at most [`TILE`] pixels across
//! ([`Bands`]): what is held at once is a band, not the photo. Each tile is an area of the
//! photo drawn as a part of the whole (`Drawer::draw_area`): its windows are placed on the
//! whole and its neighbourhoods (a blur, Midtone Detail) reach across into the pixels about
//! it, so that a band put together from its tiles is that band of the photo drawn whole.
//!
//! # Made smaller or larger
//!
//! Where the size written is not that drawn, the rows are resampled by a filter of Lanczos of 3
//! lobes, in linear light, first across each row and then down the rows ([`Resampler`]). The
//! filter is made wider by as much as the photo is made smaller, so that every pixel drawn
//! weighs in what is written; and it is run over whole rows, put together from their tiles,
//! and over a window of rows that runs across the ends of the bands: a pixel at the edge of a
//! tile or a band is filtered with the pixels that are next to it in the photo, not with the
//! edge of its tile. No seam is made where the tiles meet, as none is drawn there. At the edges
//! of the photo the filter takes the pixel at the edge again for those beyond it.
//!
//! The photo is drawn at the smallest scale of a power of 2 that is not less than the size
//! written (the level of its pyramid that is read at one pixel for one, where it is not
//! turned by a fraction of a turn), and the filter makes it smaller by at most half: what was
//! made smaller by more than half was so by the pyramid's means of 2 × 2 pixels, which do not
//! alias.

use std::collections::VecDeque;
use std::f64::consts::PI;
use std::sync::atomic::{AtomicBool, Ordering};

use columbina_model::Project;
use serde_json::json;

use super::super::draw::{Drawer, Output};
use super::super::geometry::{Area, TILE};
use crate::gpu::Graphics;
use crate::rpc::{self, Fault};

/// The most bytes of the floats of a band, as they are read back from the card (4 floats a
/// pixel): a band of a wide photo has fewer rows.
const BAND_BYTES: u64 = 64 << 20;

/// How a photo is drawn for an export: in tiles of at most `width` pixels across, in bands of
/// at most `rows` rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tiling {
    pub width: u32,
    pub rows: u32,
}

impl Default for Tiling {
    fn default() -> Tiling {
        Tiling {
            width: TILE,
            rows: 512,
        }
    }
}

impl Tiling {
    /// The rows of a band of a photo drawn `width` pixels wide.
    fn rows_for(self, width: u32) -> u32 {
        let fits = BAND_BYTES / (u64::from(width.max(1)) * 16);
        u32::try_from(fits)
            .unwrap_or(u32::MAX)
            .clamp(1, self.rows.max(1))
    }
}

/// The refusal that a cancelled export stops with.
#[must_use]
pub fn cancelled() -> Fault {
    Fault::new(rpc::REFUSED, "the export was cancelled")
}

/// The rows of a photo drawn at a scale, a band at a time.
pub struct Bands<'a> {
    drawer: &'a mut Drawer,
    /// Whose turns the drawing takes, beside the monitors' (none in the tests).
    graphics: Option<&'a Graphics>,
    project: &'a Project,
    photo: &'a str,
    scale: f64,
    size: (u32, u32),
    tiling: Tiling,
    cancel: &'a AtomicBool,
    /// The first row of the next band.
    next: u32,
    rows: VecDeque<Vec<f32>>,
}

impl<'a> Bands<'a> {
    /// The rows of photo `photo` of `project` drawn `scale` times as large, `size` the size
    /// that makes it.
    #[allow(
        clippy::too_many_arguments,
        reason = "what is drawn, where, at what size, how, and when to stop"
    )]
    #[must_use]
    pub fn new(
        drawer: &'a mut Drawer,
        graphics: Option<&'a Graphics>,
        project: &'a Project,
        photo: &'a str,
        scale: f64,
        size: (u32, u32),
        tiling: Tiling,
        cancel: &'a AtomicBool,
    ) -> Bands<'a> {
        Bands {
            drawer,
            graphics,
            project,
            photo,
            scale,
            size,
            tiling,
            cancel,
            next: 0,
            rows: VecDeque::new(),
        }
    }

    /// The size of what it draws.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The next row: R, G and B a pixel, as wide as the photo drawn.
    ///
    /// # Errors
    /// The export was cancelled, or a tile cannot be drawn (as `Drawer::draw`).
    pub fn row(&mut self) -> Result<Vec<f32>, Fault> {
        if self.rows.is_empty() {
            self.band()?;
        }
        self.rows.pop_front().ok_or_else(|| {
            Fault::new(rpc::REFUSED, "a row was asked for below the photo")
                .with_data(json!({"reason": "write"}))
        })
    }

    /// Draw the next band, tile by tile from the left.
    fn band(&mut self) -> Result<(), Fault> {
        let (width, height) = self.size;
        if self.next >= height {
            return Ok(());
        }
        let rows = self.tiling.rows_for(width).min(height - self.next);
        let row_length = width as usize * 3;
        let mut band = vec![0.0_f32; row_length * rows as usize];
        let mut x = 0;
        while x < width {
            if self.cancel.load(Ordering::Acquire) {
                return Err(cancelled());
            }
            let area = Area {
                x,
                y: self.next,
                width: self.tiling.width.max(1).min(width - x),
                height: rows,
            };
            let floats = {
                let _turn = self.graphics.map(|graphics| graphics.draw_turn(false));
                self.drawer.draw_area(
                    self.project,
                    self.photo,
                    self.scale,
                    Output::Working,
                    area,
                )?
            };
            let across = area.width as usize;
            if floats.len() < across * area.height as usize * 4 {
                return Err(crate::probe::drawing(&format!(
                    "{} floats were read back of an area of {}×{}",
                    floats.len(),
                    area.width,
                    area.height
                )));
            }
            for (read, row) in floats
                .chunks_exact(across * 4)
                .zip(band.chunks_exact_mut(row_length))
            {
                let into = &mut row[x as usize * 3..(x as usize + across) * 3];
                for (pixel, rgb) in read
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(into.as_chunks_mut::<3>().0.iter_mut())
                {
                    rgb.copy_from_slice(&pixel[..3]);
                }
            }
            x += area.width;
        }
        self.next += rows;
        self.rows
            .extend(band.chunks_exact(row_length).map(<[f32]>::to_vec));
        Ok(())
    }
}

/// The weights of the pixels of a row (or of the rows) that make one pixel (or row) resampled:
/// those of the pixels from `start` on, as many as there are weights, which add up to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Taps {
    pub start: usize,
    pub weights: Vec<f32>,
}

/// The filter of Lanczos of 3 lobes at `x`.
fn lanczos3(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else if x.abs() >= 3.0 {
        0.0
    } else {
        let at = PI * x;
        3.0 * at.sin() * (at / 3.0).sin() / (at * at)
    }
}

/// The taps that make `from` samples `to`, the centres of both spread evenly over the same
/// length: the filter made wider by as much as they are made fewer, and the samples beyond the
/// ends taken as those at the ends.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "places of samples, of at most 65535 and some more each side"
)]
pub fn taps(from: u32, to: u32) -> Vec<Taps> {
    let from = from.max(1);
    let ratio = f64::from(to.max(1)) / f64::from(from);
    let stretch = (1.0 / ratio).max(1.0);
    let support = 3.0 * stretch;
    let last = i64::from(from) - 1;
    (0..to)
        .map(|at| {
            let centre = (f64::from(at) + 0.5) / ratio - 0.5;
            let left = (centre - support).ceil() as i64;
            let right = ((centre + support).floor() as i64).max(left);
            let start = left.clamp(0, last);
            let end = right.clamp(0, last);
            let mut weights = vec![0.0_f64; (end - start + 1) as usize];
            for place in left..=right {
                let weight = lanczos3((place as f64 - centre) / stretch);
                weights[(place.clamp(0, last) - start) as usize] += weight;
            }
            let sum: f64 = weights.iter().sum();
            let sum = if sum.abs() < 1e-9 { 1.0 } else { sum };
            Taps {
                start: start as usize,
                weights: weights.iter().map(|weight| (weight / sum) as f32).collect(),
            }
        })
        .collect()
}

/// What makes rows of one size rows of another, a row at a time (see the module).
pub struct Resampler {
    /// The width of what it makes, in pixels.
    width: usize,
    columns: Vec<Taps>,
    rows: Vec<Taps>,
    /// The rows read that the rows still to be made take, each resampled across already, by
    /// the place of the row read.
    window: VecDeque<(usize, Vec<f32>)>,
    /// How many rows it has read.
    read: usize,
    /// How many rows it has made.
    made: usize,
}

impl Resampler {
    /// What makes rows of `from` pixels rows of `to`.
    #[must_use]
    pub fn new(from: (u32, u32), to: (u32, u32)) -> Resampler {
        Resampler {
            width: to.0 as usize,
            columns: taps(from.0, to.0),
            rows: taps(from.1, to.1),
            window: VecDeque::new(),
            read: 0,
            made: 0,
        }
    }

    /// The next row made, reading the rows that it takes from `read`, in order.
    ///
    /// # Errors
    /// `read` fails, or every row has been made.
    pub fn row(
        &mut self,
        mut read: impl FnMut() -> Result<Vec<f32>, Fault>,
    ) -> Result<Vec<f32>, Fault> {
        let Some(taps) = self.rows.get(self.made) else {
            return Err(
                Fault::new(rpc::REFUSED, "a row was asked for below the photo")
                    .with_data(json!({"reason": "write"})),
            );
        };
        let (start, end) = (taps.start, taps.start + taps.weights.len());
        while self.read < end {
            let source = read()?;
            let across = self.across(&source);
            self.window.push_back((self.read, across));
            self.read += 1;
        }
        while self.window.front().is_some_and(|(at, _)| *at < start) {
            self.window.pop_front();
        }
        let mut out = vec![0.0_f32; self.width * 3];
        for (weight, (_, row)) in self.rows[self.made].weights.iter().zip(&self.window) {
            for (value, from) in out.iter_mut().zip(row) {
                *value += weight * from;
            }
        }
        self.made += 1;
        Ok(out)
    }

    /// `source` resampled across.
    fn across(&self, source: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0_f32; self.width * 3];
        for (taps, pixel) in self
            .columns
            .iter()
            .zip(out.as_chunks_mut::<3>().0.iter_mut())
        {
            for (offset, weight) in taps.weights.iter().enumerate() {
                let at = (taps.start + offset) * 3;
                if let Some(read) = source.get(at..at + 3) {
                    for (value, from) in pixel.iter_mut().zip(read) {
                        *value += weight * from;
                    }
                }
            }
        }
        out
    }
}

/// The rows of a photo as it is written: those drawn, resampled where the size written is not
/// that drawn.
pub struct Pixels<'a> {
    bands: Bands<'a>,
    resampler: Option<Resampler>,
    size: (u32, u32),
    made: u32,
}

impl<'a> Pixels<'a> {
    /// The rows of what `bands` draws made `size`.
    #[must_use]
    pub fn new(bands: Bands<'a>, size: (u32, u32)) -> Pixels<'a> {
        let resampler = (bands.size() != size).then(|| Resampler::new(bands.size(), size));
        Pixels {
            bands,
            resampler,
            size,
            made: 0,
        }
    }

    /// The size of what it makes.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// How much of the photo it has made, from 0 to 1.
    #[must_use]
    pub fn done(&self) -> f64 {
        f64::from(self.made) / f64::from(self.size.1.max(1))
    }

    /// The next row: R, G and B a pixel of linear BT.2020, as wide as the size written.
    ///
    /// # Errors
    /// The export was cancelled, or a tile cannot be drawn.
    pub fn row(&mut self) -> Result<Vec<f32>, Fault> {
        let Pixels {
            bands, resampler, ..
        } = self;
        let row = if let Some(resampler) = resampler {
            resampler.row(|| bands.row())?
        } else {
            bands.row()?
        };
        self.made += 1;
        Ok(row)
    }
}
