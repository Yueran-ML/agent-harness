//! What a tool shows before it commits (spec §6.8, §7.6): the current version of a photo as the
//! tool would leave it, its hashes perhaps provisional (staged in the store), drawn by
//! `Drawer::draw` in place of the version's look; and a tint over the picture (the freeze mask of
//! liquify, the mask of a remove stroke), display only, drawn after the output transform as the
//! last colour operation of the scene. A pending look is never kept as a thumbnail.

use std::sync::Arc;

use columbina_compose::yuv::{self, Texel};
use columbina_compose::{ColorOp, Gpu, OpTexture, TextureKind};
use columbina_media::{photo, ColorRange, NativePicture, PictureFormat};
use columbina_pixels::{read_r8, Digest, Format, Plane, Rect, Store, TileSet};

use super::geometry::{Area, Framing};
use super::stack::LegsMap;

/// The current version of a photo as a tool would leave it. Both it and [`Tint`] derive `Clone`,
/// `Debug` and `PartialEq`, as `Request` (which holds an `Arc<Pending>`) derives them.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub photo: String,
    pub version: usize,
    /// The current version as the tool would leave it: hashes may be provisional (§5.3).
    pub look: columbina_model::Look,
    /// Changes on every update.
    pub serial: u64,
    /// Rectangles of the picture (picture pixels) changed since the update before; none:
    /// everything.
    pub dirty: Option<Vec<[f64; 4]>>,
    /// A tint shown over the picture: an r8 set (of its cell) drawn in `colour` at `alpha` where
    /// 255 (the freeze mask of liquify, the mask of a remove stroke), display only.
    pub tint: Option<Tint>,
}

/// A tint shown over the picture: the `r8` set `mask`, drawn in `colour` (R'G'B' of the output, 0
/// to 1) at `alpha` where it is 255.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "made by the tools of the next wave (the freeze mask of liquify, a remove stroke)"
    )
)]
pub struct Tint {
    pub mask: columbina_model::layers::Hash,
    pub colour: [f32; 3],
    pub alpha: f32,
}

/// The most samples on the longer side of the texture that a tint is drawn from: it is display
/// only, read between its samples.
const MOST_TINT: u32 = 1024;

/// The code of the operation of a tint: the colour mixed in by the coverage of the tint where the
/// pixel lies on the canvas.
const TINT_BODY: &str =
    "let tint = clamp(textureSampleLevel($T0, $S, colour_at, 0.0).r, 0.0, 1.0);\n\
                         rgb = mix(rgb, param($P).rgb, tint);";

/// The pending look of `pending` where it is of photo `photo` at version `version`.
#[must_use]
pub fn of<'a>(pending: Option<&'a Pending>, photo: &str, version: usize) -> Option<&'a Pending> {
    pending.filter(|pending| pending.photo == photo && pending.version == version)
}

/// What a canvas drawn shows of a photo: the area of the grid of `scale` of the photo framed by
/// `framing` (over its grown picture, `legs` its legs map).
#[derive(Clone, Copy)]
pub struct Canvas<'a> {
    pub framing: &'a Framing,
    pub legs: Option<&'a LegsMap>,
    pub scale: f64,
    pub area: Area,
}

impl Canvas<'_> {
    /// Where point `point` of the canvas (its own pixels) lies in the picture.
    fn picture_of(&self, point: (f64, f64)) -> (f64, f64) {
        let grid = (
            point.0 + f64::from(self.area.x),
            point.1 + f64::from(self.area.y),
        );
        let output = (grid.0 / self.scale, grid.1 / self.scale);
        let grown = self.framing.stored_of_output(output);
        self.legs.map_or(grown, |legs| legs.picture_of_grown(grown))
    }

    /// The rectangle of the picture that the canvas shows: its lowest and highest points.
    fn bounds(&self) -> ((f64, f64), (f64, f64)) {
        let (width, height) = (f64::from(self.area.width), f64::from(self.area.height));
        let corners = [(0.0, 0.0), (width, 0.0), (0.0, height), (width, height)]
            .map(|corner| self.picture_of(corner));
        let low = corners
            .iter()
            .fold((f64::INFINITY, f64::INFINITY), |low, point| {
                (low.0.min(point.0), low.1.min(point.1))
            });
        let high = corners
            .iter()
            .fold((f64::NEG_INFINITY, f64::NEG_INFINITY), |high, point| {
                (high.0.max(point.0), high.1.max(point.1))
            });
        (low, high)
    }
}

/// The mask of a tint read over the part of the picture that a canvas shows: its samples, the
/// picture pixels of a sample, and where its first sample is.
struct Read {
    plane: Plane<u8>,
    /// Picture pixels to a sample, each way.
    unit: f64,
    /// Whether the samples are on the corners of cells (a set of a cell larger than 1) rather
    /// than at the centres of pixels.
    corners: bool,
    origin: (i64, i64),
}

impl Read {
    /// The mask of `set` read over the picture rectangle `low`..`high`, at the level whose
    /// samples are about as many as `samples` across it.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a level of a pyramid and samples of a set, far below 2^52"
    )]
    fn of(
        store: &Store,
        set: &TileSet,
        (low, high): ((f64, f64), (f64, f64)),
        samples: u32,
    ) -> Option<Read> {
        let corners = set.cell > 1;
        let span = (high.0 - low.0).max(high.1 - low.1).max(1.0);
        let level = if corners {
            0
        } else {
            (span / f64::from(samples.max(1)))
                .log2()
                .floor()
                .clamp(0.0, 8.0) as u32
        };
        let unit = if corners {
            f64::from(set.cell)
        } else {
            f64::from(level).exp2()
        };
        let whole = |value: f64| {
            if value.is_finite() {
                value as i64
            } else {
                0
            }
        };
        let rect = Rect {
            x0: whole((low.0 / unit).floor()) - 1,
            y0: whole((low.1 / unit).floor()) - 1,
            x1: whole((high.0 / unit).ceil()) + 2,
            y1: whole((high.1 / unit).ceil()) + 2,
        };
        let plane = read_r8(store, set, rect, level).ok()?;
        Some(Read {
            plane,
            unit,
            corners,
            origin: (rect.x0, rect.y0),
        })
    }

    /// The share of the tint at `point` of the picture, 0 to 1: the four samples about it.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "a sample of a plane, held to it"
    )]
    fn at(&self, point: (f64, f64)) -> f32 {
        if self.plane.width == 0 || self.plane.height == 0 {
            return 0.0;
        }
        let shift = if self.corners { 0.0 } else { 0.5 };
        let x = point.0 / self.unit - shift - self.origin.0 as f64;
        let y = point.1 / self.unit - shift - self.origin.1 as f64;
        if !x.is_finite() || !y.is_finite() {
            return 0.0;
        }
        let (left, top) = (x.floor(), y.floor());
        let (tx, ty) = ((x - left) as f32, (y - top) as f32);
        let (left, top) = (left as i64, top as i64);
        let sample = |column: i64, row: i64| f32::from(self.plane.clamped(column, row)) / 255.0;
        let upper = sample(left, top) + (sample(left + 1, top) - sample(left, top)) * tx;
        let lower =
            sample(left, top + 1) + (sample(left + 1, top + 1) - sample(left, top + 1)) * tx;
        upper + (lower - upper) * ty
    }
}

/// The coverage of a tint of `mask` at `alpha` over `canvas`, as a picture of `size` samples (R,
/// G and B the coverage, opaque) laid over the whole canvas.
fn coverage(mask: &Read, alpha: f32, canvas: &Canvas<'_>, size: (u32, u32)) -> NativePicture {
    let (width, height) = size;
    let across = (f64::from(canvas.area.width), f64::from(canvas.area.height));
    let stride = (width as usize * 8).next_multiple_of(64);
    let mut luma = vec![0_u8; stride * height as usize];
    let one = photo::half(1.0).to_le_bytes();
    for (row, line) in (0_u32..).zip(luma.chunks_exact_mut(stride)) {
        let y = (f64::from(row) + 0.5) / f64::from(height) * across.1;
        for (column, bytes) in
            (0_u32..).zip(line.as_chunks_mut::<8>().0.iter_mut().take(width as usize))
        {
            let x = (f64::from(column) + 0.5) / f64::from(width) * across.0;
            let share = alpha * mask.at(canvas.picture_of((x, y)));
            let covered = photo::half(share).to_le_bytes();
            bytes[0..2].copy_from_slice(&covered);
            bytes[2..4].copy_from_slice(&covered);
            bytes[4..6].copy_from_slice(&covered);
            bytes[6..8].copy_from_slice(&one);
        }
    }
    NativePicture {
        frame: 0,
        width,
        height,
        format: PictureFormat::RgbaF16,
        bits: 16,
        range: ColorRange::Full,
        luma,
        luma_stride: stride,
        ..NativePicture::default()
    }
}

/// The colour operation that draws `tint` over what `canvas` shows of the photo: the last of the
/// scene's output stage, mixing `tint.colour` in by the tint's coverage where each pixel lies.
/// The coverage is worked out on the processor, a texture of at most [`MOST_TINT`] samples a side
/// over the canvas, read between its samples. None where the mask cannot be read or the texture
/// cannot be made.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sides of a texture, from 1 to 1024"
)]
pub fn tint_op(gpu: &Arc<Gpu>, store: &Store, tint: &Tint, canvas: &Canvas<'_>) -> Option<ColorOp> {
    let digest = Digest::parse(&tint.mask.0)?;
    let set = store.set(&digest).ok()?;
    let area = canvas.area;
    if set.format != Format::R8 || area.width == 0 || area.height == 0 || canvas.scale <= 0.0 {
        return None;
    }
    let long = f64::from(area.width.max(area.height));
    let shrink = (long / f64::from(MOST_TINT)).max(1.0);
    let width = (f64::from(area.width) / shrink).ceil().max(1.0) as u32;
    let height = (f64::from(area.height) / shrink).ceil().max(1.0) as u32;
    let mask = Read::of(store, &set, canvas.bounds(), width.max(height))?;
    let alpha = if tint.alpha.is_finite() {
        tint.alpha.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let picture = coverage(&mask, alpha, canvas, (width, height));
    yuv::check(&picture).ok()?;
    let textures = yuv::plane_textures(
        gpu.device(),
        width,
        height,
        PictureFormat::RgbaF16,
        false,
        Texel::Float,
    );
    yuv::upload(gpu.queue(), &textures, &picture).ok()?;
    let [view, _, _] = textures.views();
    Some(ColorOp {
        body: TINT_BODY.into(),
        params: vec![[tint.colour[0], tint.colour[1], tint.colour[2], 0.0]],
        textures: vec![OpTexture {
            kind: TextureKind::D2,
            view,
        }],
        spatial: true,
        ..ColorOp::default()
    })
}
