//! Zone L put together (spec §6.2): the background and the layers below the grade layer, bottom
//! up, in linear Rec.2020, premultiplied RGBA of `f32`, in picture space at the level drawn; and
//! the composite made the picture of the photo's layer of the scene, cut to what is drawn and
//! stretched by the legs (§6.7).
//!
//! Each layer is done to `C`, the composite below it, at the share `k(x) = opacity · mask(x)`:
//!
//! - a **pixel** layer `L` is laid over `C` by its blend: with `αs = L.a · k`, `f` and `b` the
//!   straight colours of `L` and `C`, and `B` the blend of `f` over `b`
//!   (`clavilux_compose::grade::maths::composite`, luma of Rec.2020, no S-curve),
//!   `C.rgb ← αs·((1 − C.a)·f + C.a·B) + (1 − αs)·C.rgb` and `C.a ← αs + C.a·(1 − αs)`; Normal is
//!   the plain premultiplied over, `C ← k·L + (1 − αs)·C`;
//! - an **adjustment**, **smoothing** or **beauty** layer makes `A` of `C`, and `C` is taken
//!   towards the blend of `A` over it by `k`, each channel, its alpha kept (Normal: `C + k·(A − C)`);
//! - a **liquify** or **reshape** layer warps `C` by its field scaled by `k`: `C ← C(x + k·D(x))`.
//!
//! The arithmetic is done in a fixed order, its rows split over up to eight threads, so that a
//! part of the picture is the same part of the whole, to the bit where nothing reads beyond the
//! part, and within the tolerance of the tiles where a neighbourhood does.

use std::sync::Arc;

use clavilux_compose::grade::layout;
use clavilux_compose::grade::maths::{self, Constants};
use clavilux_compose::scopes::REC2020_LUMA;
use clavilux_media::{photo, Alpha, ColorRange, NativePicture, PictureFormat};
use clavilux_model::beauty::{Beauty, Reshape};
use clavilux_model::grade::Grade;
use clavilux_model::layers::{Hash, Layer, LayerContent};
use clavilux_pixels::{Format, Plane, Rect, Store, TileSet};
use clavilux_warp::Field;

use super::cache::{self, size_of, StackCache};
use super::masks::{self, Shares};
use super::reshape::ReshapeField;
use super::{pixel, smooth, warp, LegsMap, Shape, Zone};
use crate::rpc::Fault;

/// The fewest samples for which rows are shared out over threads.
const SHARED: usize = 1 << 15;

/// The most threads that rows are shared out over.
const MOST_THREADS: usize = 8;

/// Where zone L is made: a rectangle of the picture, in its pixels at a level of its pyramid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub rect: Rect,
    pub level: u32,
}

/// What the loop of zone L asks of its caller beyond the store: what needs a drawer, or the
/// project. [`super::StackParts`] does it; the tests do without.
pub(super) trait Doing {
    /// What adjustment layer `layer` of grade `grade` (which has nodes) makes of `c` over
    /// `place`, premultiplied, of its size; none where its grade changes nothing.
    fn adjust(
        &mut self,
        layer: &str,
        grade: &Grade,
        c: &Plane<[f32; 4]>,
        place: Place,
        shape: Shape,
    ) -> Result<Option<Plane<[f32; 4]>>, Fault>;

    /// Do beauty layer `beauty` to `c` over `place`; whether it changed anything. `missing` is set
    /// where it puts the layers below it together again and something of them cannot be read.
    fn beauty(
        &mut self,
        beauty: &Beauty,
        c: &mut Plane<[f32; 4]>,
        place: Place,
        missing: &mut bool,
    ) -> Result<bool, Fault>;

    /// The field of reshape layer `reshape` over the whole picture, where it moves anything.
    fn reshape(&mut self, reshape: &Reshape) -> Result<Option<Arc<ReshapeField>>, Fault>;

    /// The key of the picture of the version drawn as it is now (§13.2.4).
    fn picture_key(&mut self) -> Option<String>;
}

/// One putting together of zone L: what it reads with, and what it found that it could not
/// read.
pub(super) struct Run<'s> {
    pub store: &'s Store,
    pub cache: &'s mut StackCache,
    pub shape: Shape,
    /// Whether a tile, a set or an analysis could not be read.
    pub missing: bool,
    pub problem: Option<Fault>,
    requested: Option<(&'static str, Hash)>,
    /// Whether the key of the picture now was asked for, and what it was.
    asked: bool,
    key: Option<String>,
}

impl<'s> Run<'s> {
    pub(super) fn new(store: &'s Store, cache: &'s mut StackCache, shape: Shape) -> Run<'s> {
        Run {
            store,
            cache,
            shape,
            missing: false,
            problem: None,
            requested: None,
            asked: false,
            key: None,
        }
    }

    /// The set of `hash`, of `format`, where it can be read.
    pub(super) fn set(&mut self, hash: &Hash, format: Format) -> Option<Arc<TileSet>> {
        if !self.missing {
            self.requested = Some((
                if format == Format::R8 {
                    "mask"
                } else {
                    "pixels"
                },
                hash.clone(),
            ));
        }
        self.cache.set(self.store, hash, format, &mut self.missing)
    }

    /// The samples of `rect` of `set` (`rgba16f`) at `level`.
    pub(super) fn rgba(&mut self, set: &TileSet, rect: Rect, level: u32) -> Plane<[f32; 4]> {
        self.cache
            .rgba(self.store, set, rect, level, &mut self.missing)
    }

    /// The bytes of `rect` of `set` (`r8`) at `level`, where they can be read.
    pub(super) fn r8(&mut self, set: &TileSet, rect: Rect, level: u32) -> Option<Plane<u8>> {
        self.cache
            .r8(self.store, set, rect, level, &mut self.missing)
    }

    /// The field of a liquify layer, where it can be read.
    pub(super) fn field(&mut self, hash: &Hash) -> Option<Arc<Field>> {
        if !self.missing {
            self.requested = Some(("warp field", hash.clone()));
        }
        self.cache.field(self.store, hash, &mut self.missing)
    }

    /// Whether `analysis`, of a beauty or a reshape layer, is of the picture of the version as it
    /// is now (§6.4 item 6): none, one that cannot be read and one of another key are not.
    pub(super) fn fits(&mut self, doing: &mut dyn Doing, analysis: Option<&Hash>) -> bool {
        let Some(hash) = analysis else {
            return false;
        };
        if !self.missing {
            self.requested = Some(("analysis", hash.clone()));
        }
        let Some(key) = self.cache.analysis_key(self.store, hash, &mut self.missing) else {
            return false;
        };
        if !self.asked {
            self.key = doing.picture_key();
            self.asked = true;
        }
        self.key.as_deref() == Some(key.as_str())
    }
}

/// How many threads rows of `samples` samples in all are shared out over.
fn threads_for(samples: usize) -> usize {
    if samples < SHARED {
        1
    } else {
        std::thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get)
            .clamp(1, MOST_THREADS)
    }
}

/// `make` done to each row of `data` (rows of `width` items, `make` given the row's place and
/// its items), the rows shared out over as many threads as the processor has, up to eight, where
/// there are many.
pub(super) fn by_rows<T: Send>(
    data: &mut [T],
    width: usize,
    make: impl Fn(usize, &mut [T]) + Sync,
) {
    if width == 0 || data.is_empty() {
        return;
    }
    let rows = data.len() / width;
    let threads = threads_for(data.len());
    if threads == 1 {
        for (row, line) in data.chunks_mut(width).enumerate() {
            make(row, line);
        }
        return;
    }
    let rows_each = rows.div_ceil(threads).max(1);
    let make = &make;
    std::thread::scope(|scope| {
        for (band, lines) in data.chunks_mut(width * rows_each).enumerate() {
            scope.spawn(move || {
                for (row, line) in lines.chunks_mut(width).enumerate() {
                    make(band * rows_each + row, line);
                }
            });
        }
    });
}

/// The constants of the blends of zone L: luma of Rec.2020, no S-curve.
fn constants() -> Constants {
    Constants {
        luma: REC2020_LUMA,
        s_curve: false,
    }
}

/// The straight colour of a premultiplied sample: none (black) where it is transparent.
fn straight(sample: [f32; 4]) -> [f32; 3] {
    if sample[3] > 0.0 {
        [
            sample[0] / sample[3],
            sample[1] / sample[3],
            sample[2] / sample[3],
        ]
    } else {
        [0.0; 3]
    }
}

/// `l` (premultiplied) laid over `c` (premultiplied) at the share `k` in the composite mode
/// numbered `mode` (`grade::layout::composite`), as §6.2 says.
#[must_use]
#[allow(
    clippy::many_single_char_names,
    reason = "the names of the formulas of the spec"
)]
pub(super) fn laid(c: [f32; 4], l: [f32; 4], k: f32, mode: u32) -> [f32; 4] {
    let alpha = l[3] * k;
    let rest = 1.0 - alpha;
    if mode == 0 {
        return [
            k * l[0] + rest * c[0],
            k * l[1] + rest * c[1],
            k * l[2] + rest * c[2],
            alpha + c[3] * rest,
        ];
    }
    let f = straight(l);
    let b = straight(c);
    let blended = maths::composite(&constants(), mode, b, f);
    let under = 1.0 - c[3];
    let channel = |at: usize| alpha * (under * f[at] + c[3] * blended[at]) + rest * c[at];
    [channel(0), channel(1), channel(2), alpha + c[3] * rest]
}

/// `c` taken towards the blend of `a` (the layer's result of `c`, premultiplied, of its alpha)
/// over it, at the share `k` in the composite mode numbered `mode`, each channel, its alpha kept.
#[must_use]
#[allow(
    clippy::many_single_char_names,
    reason = "the names of the formulas of the spec"
)]
pub(super) fn mixed(c: [f32; 4], a: [f32; 4], k: f32, mode: u32) -> [f32; 4] {
    if mode == 0 {
        return [
            c[0] + k * (a[0] - c[0]),
            c[1] + k * (a[1] - c[1]),
            c[2] + k * (a[2] - c[2]),
            c[3],
        ];
    }
    let b = straight(c);
    let f = straight(a);
    let blended = maths::composite(&constants(), mode, b, f);
    let channel = |at: usize| (b[at] + k * (blended[at] - b[at])) * c[3];
    [channel(0), channel(1), channel(2), c[3]]
}

/// `layer`'s samples `samples` laid over `c`, each at its share.
fn lay(c: &mut Plane<[f32; 4]>, samples: &Plane<[f32; 4]>, shares: &Shares, mode: u32) {
    let width = c.width as usize;
    by_rows(&mut c.data, width, |row, line| {
        for (column, pixel) in line.iter_mut().enumerate() {
            let at = row * width + column;
            let sample = samples.data.get(at).copied().unwrap_or([0.0; 4]);
            *pixel = laid(*pixel, sample, shares.at(at), mode);
        }
    });
}

/// `c` taken towards `a`, the layer's result of it, each pixel at its share.
fn mix(c: &mut Plane<[f32; 4]>, a: &Plane<[f32; 4]>, shares: &Shares, mode: u32) {
    let width = c.width as usize;
    by_rows(&mut c.data, width, |row, line| {
        for (column, pixel) in line.iter_mut().enumerate() {
            let at = row * width + column;
            if let Some(result) = a.data.get(at) {
                *pixel = mixed(*pixel, *result, shares.at(at), mode);
            }
        }
    });
}

/// `layers` done in order to `c`, the composite below them over `place` (§6.2): each as its
/// kind says, whatever its visibility (the callers leave out what they do not draw), the grade
/// layer passed over.
///
/// # Errors
/// An adjustment, beauty or reshape layer cannot be done (the card was lost).
pub(super) fn layers(
    run: &mut Run<'_>,
    doing: &mut dyn Doing,
    layers: &[&Layer],
    mut c: Plane<[f32; 4]>,
    place: Place,
) -> Result<Plane<[f32; 4]>, Fault> {
    for layer in layers {
        run.requested = None;
        c = done(run, doing, layer, c, place)?;
        if run.missing && run.problem.is_none() {
            run.problem = Some(
                run.requested
                    .take()
                    .map_or_else(super::unread, |(what, hash)| {
                        super::unread_of(layer, what, &hash)
                    }),
            );
        }
    }
    Ok(c)
}

/// `layer` done to `c` over `place`.
fn done(
    run: &mut Run<'_>,
    doing: &mut dyn Doing,
    layer: &Layer,
    mut c: Plane<[f32; 4]>,
    place: Place,
) -> Result<Plane<[f32; 4]>, Fault> {
    let mode = layout::composite(layer.blend);
    match &layer.content {
        LayerContent::Grade => Ok(c),
        LayerContent::Pixel {
            pixels, transform, ..
        } => {
            let shares = masks::shares(run, layer, place);
            if shares.is_nothing() {
                return Ok(c);
            }
            let samples = pixel::samples(run, pixels, transform, place);
            lay(&mut c, &samples, &shares, mode);
            Ok(c)
        }
        LayerContent::Adjust { grade } => {
            if grade.nodes.is_empty() {
                return Ok(c);
            }
            let shares = masks::shares(run, layer, place);
            if shares.is_nothing() {
                return Ok(c);
            }
            if let Some(result) = doing.adjust(&layer.id, grade, &c, place, run.shape)? {
                mix(&mut c, &result, &shares, mode);
            }
            Ok(c)
        }
        LayerContent::Smooth(settings) => {
            let shares = masks::shares(run, layer, place);
            if shares.is_nothing() {
                return Ok(c);
            }
            let result = smooth::smoothed(&c, settings, place.level);
            mix(&mut c, &result, &shares, mode);
            Ok(c)
        }
        LayerContent::Liquify { field, .. } => {
            let shares = masks::shares(run, layer, place);
            if shares.is_nothing() {
                return Ok(c);
            }
            Ok(match run.field(field) {
                Some(field) => warp::warped(&c, &field, &shares, place),
                None => c,
            })
        }
        LayerContent::Beauty(beauty) => {
            if !run.fits(doing, beauty.analysis.as_ref()) {
                return Ok(c);
            }
            let shares = masks::shares(run, layer, place);
            if shares.is_nothing() {
                return Ok(c);
            }
            let mut result = c.clone();
            if doing.beauty(beauty, &mut result, place, &mut run.missing)? {
                mix(&mut c, &result, &shares, mode);
            }
            Ok(c)
        }
        LayerContent::Reshape(reshape) => {
            let key = cache::reshape_key(reshape);
            let fits = run.fits(doing, reshape.analysis.as_ref());
            let reshaped = if fits { doing.reshape(reshape)? } else { None };
            let Some(reshaped) = reshaped else {
                // One that does not fit here may fit for another drawer or another version, whose
                // warp reaches as far as was found.
                if fits || reshape.analysis.is_none() {
                    cache::remember_reach(&key, 0.0);
                }
                return Ok(c);
            };
            cache::remember_reach(&key, cache::largest(&reshaped.field));
            let shares = masks::shares(run, layer, place);
            if shares.is_nothing() {
                return Ok(c);
            }
            Ok(warp::warped(&c, &reshaped.field, &shares, place))
        }
    }
}

/// The plane of a picture of R'G'B'A of half floats (its alpha straight, or none), premultiplied:
/// the background of zone L as a layer of a photo would draw it.
#[must_use]
pub fn plane_of(picture: &NativePicture) -> Plane<[f32; 4]> {
    let (width, height) = (picture.width, picture.height);
    let mut plane = Plane::new(width, height, [0.0_f32; 4]);
    if picture.format != PictureFormat::RgbaF16 || width == 0 || height == 0 {
        return plane;
    }
    let opaque = picture.alpha == Alpha::Opaque;
    let stride = picture.luma_stride;
    let across = width as usize;
    by_rows(&mut plane.data, across, |row, line| {
        let start = row * stride;
        let Some(bytes) = picture.luma.get(start..start + across * 8) else {
            return;
        };
        for (pixel, read) in line.iter_mut().zip(bytes.as_chunks::<8>().0) {
            let value =
                |at: usize| photo::float_of_half(u16::from_le_bytes([read[at], read[at + 1]]));
            let alpha = if opaque { 1.0 } else { value(6) };
            *pixel = [value(0) * alpha, value(2) * alpha, value(4) * alpha, alpha];
        }
    });
    plane
}

/// The half floats of a premultiplied sample made straight, its alpha held to 0..1.
fn halves_of(sample: [f32; 4]) -> [u16; 4] {
    let alpha = sample[3].clamp(0.0, 1.0);
    let [r, g, b] = straight([sample[0], sample[1], sample[2], alpha]);
    [
        photo::half(r),
        photo::half(g),
        photo::half(b),
        photo::half(alpha),
    ]
}

/// Where position `at` of the grown picture at its own size, along its columns (`across`) or its
/// rows, falls in the picture, through `legs`.
fn picture_along(legs: &LegsMap, across: bool, at: f64) -> f64 {
    let grown = legs.grown();
    if across {
        legs.picture_of_grown((at, f64::from(grown.1) / 2.0)).0
    } else {
        legs.picture_of_grown((f64::from(grown.0) / 2.0, at)).1
    }
}

/// Where the centres of the pixels `from..to` of the grown picture at a level fall in a plane of
/// the picture whose first pixel is at `origin` of that level, in the plane's own pixels (`n` for
/// the centre of its pixel `n`): through the legs map `along` (and whether it is the axis of the
/// columns), where the legs stretch this axis; else as they are.
fn sources(
    from: u32,
    to: u32,
    origin: i64,
    level: u32,
    along: Option<(&LegsMap, bool)>,
) -> Vec<f64> {
    let factor = f64::from(1_u32 << level.min(30));
    #[allow(
        clippy::cast_precision_loss,
        reason = "a pixel of a level, far below 2^52"
    )]
    let origin = origin as f64;
    (from..to)
        .map(|at| {
            let centre = f64::from(at) + 0.5;
            let on = along.map_or(centre, |(legs, across)| {
                picture_along(legs, across, centre * factor) / factor
            });
            on - 0.5 - origin
        })
        .collect()
}

/// The two pixels about `at` of an axis of `count` pixels, and how far it is from the first to
/// the second: the edge pixels repeated beyond the axis.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a pixel of a plane, held within it"
)]
fn between(at: f64, count: u32) -> (usize, usize, f32) {
    let last = f64::from(count.max(1) - 1);
    let held = if at.is_finite() {
        at.clamp(0.0, last)
    } else {
        0.0
    };
    let first = held.floor();
    let share = (held - first) as f32;
    let first = first as usize;
    let second = (first + 1).min(last as usize);
    (first, second, share)
}

/// The sample of `plane` at `(x, y)` of its pixels, between the four about it.
fn bilinear(plane: &Plane<[f32; 4]>, x: (usize, usize, f32), y: (usize, usize, f32)) -> [f32; 4] {
    let width = plane.width as usize;
    let at = |column: usize, row: usize| {
        plane
            .data
            .get(row * width + column)
            .copied()
            .unwrap_or([0.0; 4])
    };
    let (top_left, top_right) = (at(x.0, y.0), at(x.1, y.0));
    let (bottom_left, bottom_right) = (at(x.0, y.1), at(x.1, y.1));
    let lerp = |from: f32, to: f32, share: f32| from + (to - from) * share;
    std::array::from_fn(|channel| {
        let top = lerp(top_left[channel], top_right[channel], x.2);
        let bottom = lerp(bottom_left[channel], bottom_right[channel], x.2);
        lerp(top, bottom, y.2)
    })
}

/// The picture that a layer of the scene draws of `c` (premultiplied, over `zone.rect`): cut to
/// `zone.source` of the grown picture at `level`, through the legs map where there is one (§6.7:
/// the legs stretch rows of the upright picture, which are rows or columns of the picture as it
/// is stored, by its dihedral), R'G'B'A of half floats, its alpha straight (none where every pixel
/// is opaque), mirrored before it is turned where `zone.mirror` is, as the pictures of a photo's
/// layer are.
#[must_use]
pub(super) fn finish(c: &Plane<[f32; 4]>, zone: &Zone, level: u32) -> NativePicture {
    let [x0, y0, x1, y1] = zone.source;
    let width = x1.saturating_sub(x0).max(1);
    let height = y1.saturating_sub(y0).max(1);
    let stride = (width as usize * 8).next_multiple_of(64);
    let mut luma = vec![0_u8; stride * height as usize];
    let legs = zone.legs.as_deref();
    let across = legs
        .filter(|legs| legs.stretches_columns())
        .map(|legs| (legs, true));
    let down = legs
        .filter(|legs| !legs.stretches_columns())
        .map(|legs| (legs, false));
    let columns = sources(x0, x0 + width, zone.rect.x0, level, across);
    let rows = sources(y0, y0 + height, zone.rect.y0, level, down);
    let columns: Vec<(usize, usize, f32)> =
        columns.into_iter().map(|at| between(at, c.width)).collect();
    let rows: Vec<(usize, usize, f32)> = rows.into_iter().map(|at| between(at, c.height)).collect();
    let plain = zone.legs.is_none();
    by_rows(&mut luma, stride, |row, line| {
        let Some(&down) = rows.get(row) else {
            return;
        };
        for (bytes, across) in line.as_chunks_mut::<8>().0.iter_mut().zip(&columns) {
            let sample = if plain {
                c.data
                    .get(down.0 * c.width as usize + across.0)
                    .copied()
                    .unwrap_or([0.0; 4])
            } else {
                bilinear(c, *across, down)
            };
            for (pair, half) in bytes
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(halves_of(sample))
            {
                *pair = half.to_le_bytes();
            }
        }
    });
    let one = photo::half(1.0).to_le_bytes();
    let opaque = luma.chunks(stride).all(|line| {
        line[..width as usize * 8]
            .as_chunks::<8>()
            .0
            .iter()
            .all(|pixel| pixel[6..8] == one)
    });
    NativePicture {
        frame: 0,
        width,
        height,
        format: PictureFormat::RgbaF16,
        bits: 16,
        range: ColorRange::Full,
        alpha: if opaque {
            Alpha::Opaque
        } else {
            Alpha::Straight
        },
        luma,
        luma_stride: stride,
        mirrored: zone.mirror,
        ..NativePicture::default()
    }
}

/// The plane of `rect` (picture pixels at a level) of `plane`, which is of `from`: where `rect`
/// lies beyond `from`, the pixels of the edge of `from` repeated.
#[must_use]
pub(super) fn cut(plane: &Plane<[f32; 4]>, from: Rect, rect: Rect) -> Plane<[f32; 4]> {
    let (width, height) = size_of(rect);
    let mut out = Plane::new(width, height, [0.0_f32; 4]);
    if plane.width == 0 || plane.height == 0 {
        return out;
    }
    let across = width as usize;
    by_rows(&mut out.data, across, |row, line| {
        let y = rect.y0 + i64::try_from(row).unwrap_or(0) - from.y0;
        for (column, pixel) in line.iter_mut().enumerate() {
            let x = rect.x0 + i64::try_from(column).unwrap_or(0) - from.x0;
            *pixel = plane.clamped(x, y);
        }
    });
    out
}
