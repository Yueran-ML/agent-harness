//! The brush engine (spec §7.9a) that the painting tools use: the points of a stroke smoothed
//! and dabs placed along them ([`Dabber`]), each dab a round brush of a hardness ([`coverage`])
//! whose alpha accumulates, by its flow, in a stroke buffer, and the stroke laid once, at its
//! opacity, over the target as it was at the down ([`Stroke`]): Photoshop's model of flow and
//! opacity. A colour is laid Normal over a pixel layer's pixels, an eraser lowers them, and a
//! value (a colour's luma, or 0 for the eraser) is laid on a mask.
//!
//! The stroke buffer and the tiles that a stroke touched are kept in memory; at most every 16 ms
//! the tiles changed since are written into the target's set and staged in the pixel store
//! ([`Stroke::stage`]), the set staged too, and the pending look names it, so that the photo
//! monitor draws the stroke as it goes. What a stroke staged is held by a [`Staged`]: what an
//! update replaced is let go at once, the rest once nothing holds it any more (the stroke, the
//! tool while the look it shows may name it, the commit until it is persisted, and a stroke
//! begun on it before it landed).

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use columbina_model::layers::Affine;
use columbina_pixels::{
    read_r8, read_rgba, write_r8, write_rgba, Digest, Format, PixelsError, Placed, Plane, Rect,
    Store, TileSet, TILE,
};

/// The most samples on a side of a set, as the store takes them.
const MOST_SIDE: u32 = 1 << 20;

/// The samples of a tile.
const SAMPLES: usize = (TILE * TILE) as usize;

/// The most dabs that one point places: a jump of more steps than this is dabbed farther apart.
const MOST_DABS: f64 = 100_000.0;

/// The least distance between dabs, in the target's pixels.
pub const LEAST_STEP: f64 = 0.5;

/// The least share of its radius that a dab keeps at the lightest pressure.
pub const LEAST_PRESSURE: f64 = 0.05;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `value` as a float of single precision.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a share or a sample, held to the precision it is kept in"
)]
fn narrow(value: f64) -> f32 {
    value as f32
}

/// `value` rounded to the nearest byte, held to 0..=255 (a NaN: 0).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded and held to 0..=255 first"
)]
fn byte(value: f32) -> u8 {
    if value.is_nan() {
        0
    } else {
        value.round().clamp(0.0, 255.0) as u8
    }
}

/// `value` as a place among samples, held to `0..=most` (a NaN: 0).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to 0..=most first"
)]
fn place(value: f64, most: u32) -> u32 {
    if value.is_nan() {
        0
    } else {
        value.clamp(0.0, f64::from(most)) as u32
    }
}

/// How much of a dab of `radius` covers a sample `distance` from its centre: all of it within
/// `hardness` of the radius, nothing beyond the radius, and between them a smoothstep from 1 to
/// 0.
#[must_use]
pub fn coverage(distance: f64, radius: f64, hardness: f64) -> f64 {
    let inner = hardness.clamp(0.0, 1.0) * radius;
    if distance <= inner {
        1.0
    } else if distance >= radius {
        0.0
    } else {
        let t = ((distance - radius) / (inner - radius)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}

/// The tip of a brush: the radius of a dab at full pressure (the target's pixels), its hardness
/// and flow, and whether the pressure of a pen makes it smaller and lighter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tip {
    pub radius: f64,
    pub hardness: f64,
    pub flow: f64,
    pub pressure_size: bool,
    pub pressure_opacity: bool,
}

impl Tip {
    /// The radius and the alpha of a dab at `pressure` (0 to 1): the radius times the pressure
    /// (at least [`LEAST_PRESSURE`]) where the pressure sizes it, the flow times the pressure
    /// where it makes it lighter.
    #[must_use]
    pub fn at(&self, pressure: f64) -> (f64, f64) {
        let pressure = if pressure.is_finite() {
            pressure.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let radius = if self.pressure_size {
            self.radius * pressure.max(LEAST_PRESSURE)
        } else {
            self.radius
        };
        let alpha = if self.pressure_opacity {
            self.flow * pressure
        } else {
            self.flow
        };
        (radius, alpha)
    }
}

/// Where the dabs of a stroke go: its points smoothed by a moving average of weight
/// `1 − smoothing` per point (their pressure too), and dabs placed along the smoothed line every
/// `step` pixels (at least [`LEAST_STEP`]), each with the pressure there; the first at the first
/// point.
#[derive(Clone, Debug, PartialEq)]
pub struct Dabber {
    step: f64,
    weight: f64,
    /// The last smoothed point and its pressure; none before the first.
    last: Option<([f64; 2], f64)>,
    /// How far the line has gone since the last dab.
    since: f64,
}

impl Dabber {
    /// A dabber of dabs `step` pixels apart, of points smoothed by `smoothing` (0 to 1).
    #[must_use]
    pub fn new(step: f64, smoothing: f64) -> Dabber {
        let step = if step.is_finite() { step } else { LEAST_STEP };
        let smoothing = if smoothing.is_finite() {
            smoothing
        } else {
            0.0
        };
        Dabber {
            step: step.max(LEAST_STEP),
            weight: (1.0 - smoothing).clamp(0.05, 1.0),
            last: None,
            since: 0.0,
        }
    }

    /// The dabs that the point `point`, pressed at `pressure`, places, each its centre and its
    /// pressure: of the first point, one at it; of each after, those along the line from the
    /// last smoothed point to this one smoothed. A point or a pressure that is no number places
    /// none.
    pub fn add(&mut self, point: [f64; 2], pressure: f64) -> Vec<([f64; 2], f64)> {
        if !point.iter().all(|value| value.is_finite()) || !pressure.is_finite() {
            return Vec::new();
        }
        let Some((from, from_pressure)) = self.last else {
            self.last = Some((point, pressure));
            self.since = 0.0;
            return vec![(point, pressure)];
        };
        let weight = self.weight;
        let to = [
            from[0] + weight * (point[0] - from[0]),
            from[1] + weight * (point[1] - from[1]),
        ];
        let to_pressure = from_pressure + weight * (pressure - from_pressure);
        self.last = Some((to, to_pressure));
        let length = (to[0] - from[0]).hypot(to[1] - from[1]);
        if length <= 0.0 {
            return Vec::new();
        }
        let step = self.step.max(length / MOST_DABS);
        let mut dabs = Vec::new();
        let mut along = step - self.since;
        while along <= length {
            let t = along / length;
            dabs.push((
                [
                    from[0] + t * (to[0] - from[0]),
                    from[1] + t * (to[1] - from[1]),
                ],
                from_pressure + t * (to_pressure - from_pressure),
            ));
            along += step;
        }
        self.since = length - (along - step);
        dabs
    }
}

/// What a stroke lays on its target where its buffer is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lay {
    /// Pixels: this colour (linear Rec.2020, opaque) laid Normal over them.
    Colour([f32; 3]),
    /// Pixels: lowered, their alpha and their premultiplied colour alike.
    Erase,
    /// A mask: this value (0 to 255) laid on it.
    Value(f32),
}

/// What strokes staged in the pixel store: let go of (unstaged) as it is dropped, once nothing
/// holds it; and what the stroke began on, held as long as it is.
pub struct Staged {
    store: Arc<Store>,
    digests: Mutex<Vec<Digest>>,
    _before: Option<Arc<Staged>>,
}

impl Staged {
    /// What a stroke stages into `store`, begun on what `before` holds (a stroke not landed yet).
    #[must_use]
    pub fn new(store: Arc<Store>, before: Option<Arc<Staged>>) -> Arc<Staged> {
        Arc::new(Staged {
            store,
            digests: Mutex::new(Vec::new()),
            _before: before,
        })
    }

    /// `digest`, staged, held.
    fn add(&self, digest: Digest) {
        lock(&self.digests).push(digest);
    }

    /// `digest` let go of now: nothing names it any more.
    fn release(&self, digest: Digest) {
        lock(&self.digests).retain(|held| *held != digest);
        self.store.unstage(&[digest]);
    }

    /// What it holds now.
    #[must_use]
    pub fn digests(&self) -> Vec<Digest> {
        lock(&self.digests).clone()
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let digests = std::mem::take(
            self.digests
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner),
        );
        if !digests.is_empty() {
            self.store.unstage(&digests);
        }
    }
}

/// The samples of a tile as they were at the down.
enum Samples {
    Pixels(Vec<[f32; 4]>),
    Mask(Vec<u8>),
}

/// A tile that a stroke touched: its samples at the down and its stroke buffer.
struct Touched {
    base: Samples,
    buffer: Vec<f32>,
}

impl Touched {
    /// The tile at `(column, row)` of `base`, read; of a tile that cannot be read, its fill (as
    /// it is drawn).
    fn read(store: &Store, base: &TileSet, column: u32, row: u32) -> Touched {
        let rect = tile_rect(column, row);
        let samples = match base.format {
            Format::R8 => Samples::Mask(
                read_r8(store, base, rect, 0)
                    .map_or_else(|_| vec![base.fill; SAMPLES], |plane| plane.data),
            ),
            Format::Rgba16f | Format::Rg16f => Samples::Pixels(
                read_rgba(store, base, rect, 0)
                    .map_or_else(|_| vec![[0.0; 4]; SAMPLES], |plane| plane.data),
            ),
        };
        Touched {
            base: samples,
            buffer: vec![0.0; SAMPLES],
        }
    }
}

/// The samples of the tile at `(column, row)`.
fn tile_rect(column: u32, row: u32) -> Rect {
    let (left, top) = (i64::from(column * TILE), i64::from(row * TILE));
    let side = i64::from(TILE);
    Rect {
        x0: left,
        y0: top,
        x1: left + side,
        y1: top + side,
    }
}

/// The tile at `(column, row)` of `tiles`, read from `base` the first time.
fn touch<'t>(
    tiles: &'t mut HashMap<(u32, u32), Touched>,
    store: &Store,
    base: &TileSet,
    column: u32,
    row: u32,
) -> &'t mut Touched {
    tiles
        .entry((column, row))
        .or_insert_with(|| Touched::read(store, base, column, row))
}

/// The pixels of a tile with the stroke laid on them.
fn laid_pixels(base: &[[f32; 4]], buffer: &[f32], lay: Lay, opacity: f32) -> Vec<[f32; 4]> {
    base.iter()
        .zip(buffer)
        .map(|(below, stroke)| {
            let k = opacity * stroke;
            match lay {
                Lay::Colour(colour) => [
                    k * colour[0] + (1.0 - k) * below[0],
                    k * colour[1] + (1.0 - k) * below[1],
                    k * colour[2] + (1.0 - k) * below[2],
                    k + (1.0 - k) * below[3],
                ],
                Lay::Erase => below.map(|value| value * (1.0 - k)),
                Lay::Value(_) => *below,
            }
        })
        .collect()
}

/// The values of a tile of a mask with the stroke laid on them.
fn laid_mask(base: &[u8], buffer: &[f32], lay: Lay, opacity: f32) -> Vec<u8> {
    let Lay::Value(value) = lay else {
        return base.to_vec();
    };
    base.iter()
        .zip(buffer)
        .map(|(below, stroke)| {
            let k = opacity * stroke;
            let below = f32::from(*below);
            byte(below + k * (value - below))
        })
        .collect()
}

/// The smallest rectangle `[x0, y0, x1, y1]` that holds both.
fn union(a: Option<[f64; 4]>, b: [f64; 4]) -> [f64; 4] {
    a.map_or(b, |a| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    })
}

/// The rectangle `[x0, y0, x1, y1]` of a target's own pixels on the picture, through
/// `transform`: the box about its four corners, as left, top, width and height.
#[must_use]
pub fn on_picture(rect: [f64; 4], transform: &Affine) -> [f64; 4] {
    let corners = [
        (rect[0], rect[1]),
        (rect[2], rect[1]),
        (rect[0], rect[3]),
        (rect[2], rect[3]),
    ]
    .map(|corner| transform.apply(corner));
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for (x, y) in corners {
        low = [low[0].min(x), low[1].min(y)];
        high = [high[0].max(x), high[1].max(y)];
    }
    [low[0], low[1], high[0] - low[0], high[1] - low[1]]
}

/// The box `[x0, y0, x1, y1]` of a picture of `picture` pixels in the own pixels of a layer
/// placed on it by `transform`; none where the transform has no inverse.
#[must_use]
pub fn picture_on_layer(picture: (u32, u32), transform: &Affine) -> Option<[f64; 4]> {
    let inverse = transform.inverse()?;
    let (width, height) = (f64::from(picture.0), f64::from(picture.1));
    let [x, y, wide, high] = on_picture([0.0, 0.0, width, height], &inverse);
    Some([x, y, x + wide, y + high])
}

/// `set`, of a pixel layer placed on the picture by `transform`, grown where it does not hold
/// all of `wanted` (a rectangle `[x0, y0, x1, y1]` of the layer's own pixels): by whole tiles to
/// its left and its top, its tiles moved and its transform with them, so that nothing it holds
/// moves on the picture; and by samples to its right and its bottom; within the most samples a
/// side of a set takes. None where it holds `wanted` already.
#[must_use]
pub fn grown(set: &TileSet, transform: &Affine, wanted: [f64; 4]) -> Option<(TileSet, Affine)> {
    if !wanted.iter().all(|value| value.is_finite()) {
        return None;
    }
    let tile = f64::from(TILE);
    let most_before = |side: u32| MOST_SIDE.saturating_sub(side) / TILE;
    let before = |low: f64, side: u32| {
        if low < 0.0 {
            place((-low / tile).ceil(), most_before(side))
        } else {
            0
        }
    };
    let (left, top) = (before(wanted[0], set.width), before(wanted[1], set.height));
    let room = |side: u32, tiles: u32, high: f64| {
        let shifted = side.saturating_add(tiles * TILE);
        let needed = place((high + f64::from(tiles * TILE)).ceil(), MOST_SIDE);
        shifted.max(needed).min(MOST_SIDE)
    };
    let width = room(set.width, left, wanted[2]);
    let height = room(set.height, top, wanted[3]);
    if left == 0 && top == 0 && width == set.width && height == set.height {
        return None;
    }
    let tiles = set
        .tiles
        .iter()
        .map(|&Placed(column, row, digest)| Placed(column + left, row + top, digest))
        .collect();
    let shift = Affine([
        1.0,
        0.0,
        0.0,
        1.0,
        -f64::from(left * TILE),
        -f64::from(top * TILE),
    ]);
    Some((
        TileSet {
            format: set.format,
            width,
            height,
            cell: set.cell,
            fill: set.fill,
            tiles,
        },
        shift.then(transform),
    ))
}

/// What a stroke staged at an update: the set that the pending look names, and the rectangles
/// of the picture changed since the update before (left, top, width and height).
#[derive(Clone, Debug, PartialEq)]
pub struct Staging {
    pub set: Digest,
    pub dirty: Vec<[f64; 4]>,
}

/// What a stroke left as it ended.
pub struct Finished {
    /// The set staged last, the stroke's result; none where it staged nothing (it painted
    /// nothing).
    pub set: Option<Digest>,
    /// That set, as it is: the base of a stroke begun on it before it lands.
    pub working: TileSet,
    /// Where the target's pixels lie on the picture: the layer's transform, moved with its
    /// tiles where its set was grown.
    pub transform: Affine,
    /// What it staged, held.
    pub staged: Arc<Staged>,
    /// Every set that it staged, the last of them its result.
    pub sets: Vec<Digest>,
}

/// A stroke under way: dabs accumulated into its buffer over the tiles they touch, laid on the
/// target's set as it was at the down.
pub struct Stroke {
    store: Arc<Store>,
    lay: Lay,
    opacity: f32,
    /// The set as it was at the down.
    base: TileSet,
    /// It with what was staged so far.
    working: TileSet,
    transform: Affine,
    tiles: HashMap<(u32, u32), Touched>,
    /// The tiles changed since the last staging.
    dirty: BTreeSet<(u32, u32)>,
    /// What the dabs since the last staging covered, `[x0, y0, x1, y1]` of the target's pixels.
    changed: Option<[f64; 4]>,
    staged: Arc<Staged>,
    /// The tile staged last for each place, of those this stroke staged.
    own: HashMap<(u32, u32), Digest>,
    set: Option<Digest>,
    sets: Vec<Digest>,
}

impl Stroke {
    /// A stroke on `base` (the target's set as it is: a pixel layer's `rgba16f` set, or a mask's
    /// `r8` one), whose pixels lie on the picture by `transform` (the identity for a mask), laying
    /// `lay` at `opacity` (0 to 1); begun on what `before` holds where its base is a stroke not
    /// landed yet.
    #[must_use]
    pub fn new(
        store: Arc<Store>,
        base: TileSet,
        transform: Affine,
        lay: Lay,
        opacity: f64,
        before: Option<Arc<Staged>>,
    ) -> Stroke {
        let staged = Staged::new(Arc::clone(&store), before);
        Stroke {
            store,
            lay,
            opacity: narrow(opacity.clamp(0.0, 1.0)),
            working: base.clone(),
            base,
            transform,
            tiles: HashMap::new(),
            dirty: BTreeSet::new(),
            changed: None,
            staged,
            own: HashMap::new(),
            set: None,
            sets: Vec::new(),
        }
    }

    /// Where the target's pixels lie on the picture.
    #[must_use]
    pub fn transform(&self) -> &Affine {
        &self.transform
    }

    /// What it staged, held.
    #[must_use]
    pub fn staged(&self) -> &Arc<Staged> {
        &self.staged
    }

    /// A dab centred at `centre` (the target's pixels) of `radius`, `alpha` and `hardness`
    /// accumulated into the buffer: each sample whose centre it covers by `c` gets
    /// `S ← S + a·c·(1 − S)`. Samples outside the target's set are left.
    pub fn dab(&mut self, centre: [f64; 2], radius: f64, alpha: f64, hardness: f64) {
        let usable = centre.iter().all(|value| value.is_finite())
            && radius.is_finite()
            && radius > 0.0
            && alpha > 0.0;
        if !usable {
            return;
        }
        let (width, height) = (self.base.width, self.base.height);
        let x0 = place((centre[0] - radius - 0.5).floor(), width);
        let x1 = place((centre[0] + radius + 0.5).ceil(), width);
        let y0 = place((centre[1] - radius - 0.5).floor(), height);
        let y1 = place((centre[1] + radius + 0.5).ceil(), height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for row in y0 / TILE..=(y1 - 1) / TILE {
            for column in x0 / TILE..=(x1 - 1) / TILE {
                let (left, top) = (column * TILE, row * TILE);
                let touched = touch(&mut self.tiles, &self.store, &self.base, column, row);
                let mut any = false;
                for y in y0.max(top)..y1.min(top + TILE) {
                    let dy = f64::from(y) + 0.5 - centre[1];
                    for x in x0.max(left)..x1.min(left + TILE) {
                        let dx = f64::from(x) + 0.5 - centre[0];
                        let covered = coverage(dx.hypot(dy), radius, hardness);
                        if covered <= 0.0 {
                            continue;
                        }
                        let a = narrow((alpha * covered).min(1.0));
                        let at = ((y - top) * TILE + (x - left)) as usize;
                        let held = &mut touched.buffer[at];
                        *held += a * (1.0 - *held);
                        any = true;
                    }
                }
                if any {
                    self.dirty.insert((column, row));
                }
            }
        }
        self.changed = Some(union(
            self.changed,
            [
                centre[0] - radius,
                centre[1] - radius,
                centre[0] + radius,
                centre[1] + radius,
            ],
        ));
    }

    /// The tiles changed since the last staging written into its set and staged, the set staged
    /// (what they replace let go of); none where nothing changed.
    ///
    /// # Errors
    /// A tile of the set cannot be read, or the set is not of the stroke's format.
    pub fn stage(&mut self) -> Result<Option<Staging>, PixelsError> {
        if self.dirty.is_empty() {
            return Ok(None);
        }
        let dirty = std::mem::take(&mut self.dirty);
        let mut working = self.working.clone();
        for (column, row) in dirty {
            let Some(touched) = self.tiles.get(&(column, row)) else {
                continue;
            };
            let origin = (i64::from(column * TILE), i64::from(row * TILE));
            working = match &touched.base {
                Samples::Pixels(base) => {
                    let plane = Plane {
                        width: TILE,
                        height: TILE,
                        data: laid_pixels(base, &touched.buffer, self.lay, self.opacity),
                    };
                    write_rgba(&self.store, &working, origin, &plane, false)?
                }
                Samples::Mask(base) => {
                    let plane = Plane {
                        width: TILE,
                        height: TILE,
                        data: laid_mask(base, &touched.buffer, self.lay, self.opacity),
                    };
                    write_r8(&self.store, &working, origin, &plane, false)?
                }
            };
            self.owned(column, row, working.get(column, row));
        }
        let set = self.store.stage_set(working.clone());
        self.staged.add(set);
        if let Some(old) = self.set.replace(set) {
            self.staged.release(old);
        }
        self.sets.push(set);
        self.working = working;
        let dirty = self
            .changed
            .take()
            .map(|rect| on_picture(rect, &self.transform))
            .into_iter()
            .collect();
        Ok(Some(Staging { set, dirty }))
    }

    /// The tile at `(column, row)` is `now` in the set: of those this stroke staged, the one it
    /// replaced let go of, and `now` held where it is one this stroke staged.
    fn owned(&mut self, column: u32, row: u32, now: Option<Digest>) {
        let before = self.own.get(&(column, row)).copied();
        if before == now {
            return;
        }
        if let Some(old) = before {
            self.own.remove(&(column, row));
            self.staged.release(old);
        }
        let of_base = self.base.get(column, row);
        if let Some(new) = now.filter(|digest| digest.is_provisional() && Some(*digest) != of_base)
        {
            self.own.insert((column, row), new);
            self.staged.add(new);
        }
    }

    /// The stroke ended: what changed since the last staging staged, and what it left.
    ///
    /// # Errors
    /// As [`Stroke::stage`].
    pub fn finish(mut self) -> Result<Finished, PixelsError> {
        self.stage()?;
        Ok(Finished {
            set: self.set,
            working: self.working,
            transform: self.transform,
            staged: self.staged,
            sets: self.sets,
        })
    }
}
