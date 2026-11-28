//! The completion of a hole's optical flow and the propagation of pixels along it, for Object
//! Removal (§16.1 of the video AI spec, the research §3.17): no model of video inpainting is
//! licensed for this use, so the hole of each frame is filled with what the frames about it show
//! there, carried along the motion of the picture, as pure functions of numbers. The server draws
//! the holes and the pictures, finds the flows between frames on the card and keeps what is filled
//! (`server/src/video_ai/region/removal.rs`).
//!
//! Everything here is over a [`Grid`], the cells of the upright picture of a clip's source at the
//! size of the analysis, row after row from the top. A hole is a mask of the grid (true within
//! it); a flow is a move of each cell, `[x, y]` in cells, from one frame to another.
//!
//! - **Holes**: [`grown`] by a disc (the hole grown by `grow`), what lies [`about`] one (the ring
//!   whose colours the seam is corrected by), and their [`bounds`].
//! - **Completion** ([`completed`]): the flow measured within a hole is that of the object that
//!   covers it, not of what lies behind it, so it is made again from the flow about the hole, as
//!   the Scene Mode says ([`Completion`]): the motion of the whole picture but the hole fitted as
//!   an affine map ([`affine`]) and what is left of it about the hole made harmonic across the
//!   hole (Background); the flow itself made harmonic (Boundary); or kept as it was measured,
//!   for an object that moves with what is behind it (Object). The harmonic solve is the
//!   caller's ([`Harmonic`]): the multigrid Poisson of the compositor in the server.
//! - **Propagation** ([`Sweep`]): the frames are taken one after another, forward or backward,
//!   and each pixel of a frame's hole takes what the frame before it in the sweep held where the
//!   flow from this frame to that one leads, read between the four cells about it, where the way
//!   back from there ends within [`TRUSTED`] cells (and [`TRUSTED_SHARE`] of the move) of where
//!   it began: the forward–backward check. What a frame holds is its own picture but in its
//!   hole, and in its hole what was carried into it, each with the frames it came across (its
//!   `age`): a pixel is carried no farther than the Search Range, so what is found is of the
//!   nearest frames within it that show it. What the model of inpainting made at a key frame
//!   ([`Sweep::made`], [`is_key`]) is carried along the same way, at most [`KEY_EVERY`] frames.
//! - **Combination** ([`combined`]): of what a forward and a backward sweep found of a pixel,
//!   what was seen before what was made, and of two seen, each weighed by how near it was.
//! - **The clean plate** of a still camera ([`median_plate`]): the median, channel by channel, of
//!   the colours of the frames whose hole does not cover a cell.
//!
//! Nothing here reads a file, starts a thread or looks at a clock.

/// How many frames apart the key frames are, where what no frame shows is made by the model of
/// inpainting, and how far what it made is carried from one.
pub const KEY_EVERY: u32 = 8;

/// How far the way back of a pixel carried along a flow may end from where its way there began,
/// in cells, before it is not trusted: what lies about an edge of motion, where one picture shows
/// what the other hides, fails it.
pub const TRUSTED: f32 = 1.0;

/// How much more the way back may be off, of the length of the move: a long move is measured
/// less closely.
pub const TRUSTED_SHARE: f32 = 0.05;

/// How much of the four cells about the place a pixel is carried from must hold something, of
/// the weights of reading between them, for it to be carried.
pub const HELD: f32 = 0.5;

/// Every how many cells, across and down, the flow is sampled where its affine map is fitted.
pub const AFFINE_STEP: usize = 4;

/// The cells of the upright picture of a clip's source at the size of the analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Grid {
    pub width: u32,
    pub height: u32,
}

impl Grid {
    /// How many cells it has.
    #[must_use]
    pub fn len(self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Whether it has none.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Where the cell `(x, y)` is, row after row.
    #[must_use]
    pub fn at(self, x: u32, y: u32) -> usize {
        y as usize * self.width as usize + x as usize
    }
}

/// A rectangle of cells of a grid: its left and top cell, and how many across and down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    /// How many cells it has.
    #[must_use]
    pub fn len(self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Whether it has none.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Whether the cell `(x, y)` is within it.
    #[must_use]
    pub fn contains(self, x: u32, y: u32) -> bool {
        x >= self.x && y >= self.y && x - self.x < self.width && y - self.y < self.height
    }

    /// Where the cell `(x, y)` of the grid is among its own, row after row; none outside it.
    #[must_use]
    pub fn index(self, x: u32, y: u32) -> Option<usize> {
        self.contains(x, y)
            .then(|| (y - self.y) as usize * self.width as usize + (x - self.x) as usize)
    }

    /// It grown by `by` cells on each side, within `grid`.
    #[must_use]
    pub fn grown(self, by: u32, grid: Grid) -> Rect {
        let x = self.x.saturating_sub(by);
        let y = self.y.saturating_sub(by);
        let right = self
            .x
            .saturating_add(self.width)
            .saturating_add(by)
            .min(grid.width);
        let bottom = self
            .y
            .saturating_add(self.height)
            .saturating_add(by)
            .min(grid.height);
        Rect {
            x,
            y,
            width: right.saturating_sub(x),
            height: bottom.saturating_sub(y),
        }
    }

    /// Its cells, row after row: their places in the grid.
    pub fn cells(self) -> impl Iterator<Item = (u32, u32)> {
        (self.y..self.y + self.height)
            .flat_map(move |y| (self.x..self.x + self.width).map(move |x| (x, y)))
    }
}

/// The bounds of the cells of `mask` (true) over `grid`; none where it has none, or is not of the
/// grid's size.
#[must_use]
pub fn bounds(mask: &[bool], grid: Grid) -> Option<Rect> {
    if mask.len() != grid.len() {
        return None;
    }
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    let mut any = false;
    for y in 0..grid.height {
        for x in 0..grid.width {
            if mask[grid.at(x, y)] {
                any = true;
                left = left.min(x);
                top = top.min(y);
                right = right.max(x);
                bottom = bottom.max(y);
            }
        }
    }
    any.then(|| Rect {
        x: left,
        y: top,
        width: right - left + 1,
        height: bottom - top + 1,
    })
}

/// `mask` grown by a disc of `radius` cells: every cell whose centre is within `radius` of the
/// centre of a cell of it, by the exact distance (a squared distance transform). As it is where
/// `radius` is not above 0, the mask is empty, or it is not of the grid's size.
#[must_use]
pub fn grown(mask: &[bool], grid: Grid, radius: f32) -> Vec<bool> {
    if mask.len() != grid.len() || radius.is_nan() || radius <= 0.0 || !mask.contains(&true) {
        return mask.to_vec();
    }
    let most = f64::from(radius) * f64::from(radius);
    squared_distances(mask, grid)
        .into_iter()
        .map(|distance| distance <= most)
        .collect()
}

/// The cells within `width` cells of `mask` that are not of it: the ring about a hole.
#[must_use]
pub fn about(mask: &[bool], grid: Grid, width: f32) -> Vec<bool> {
    grown(mask, grid, width)
        .into_iter()
        .zip(mask)
        .map(|(near, &inside)| near && !inside)
        .collect()
}

/// The squared distance of the centre of each cell of `grid` to the centre of the nearest cell
/// of `mask`: 0 within it, and more than any distance in the grid where it is empty. By the
/// distance transform of sampled functions of Felzenszwalb and Huttenlocher (Theory of
/// Computing, 2012), down the columns and then along the rows.
fn squared_distances(mask: &[bool], grid: Grid) -> Vec<f64> {
    let (width, height) = (grid.width as usize, grid.height as usize);
    // More than any squared distance within the grid, and small enough that the sums of the
    // transform keep their units.
    let far = (width * width + height * height + 1) as f64;
    let mut field: Vec<f64> = mask
        .iter()
        .map(|&inside| if inside { 0.0 } else { far })
        .collect();
    let longest = width.max(height);
    let mut line = vec![0.0; longest];
    let mut out = vec![0.0; longest];
    let mut parabolas = vec![0_usize; longest];
    let mut edges = vec![0.0; longest + 1];
    for x in 0..width {
        for (y, cell) in line.iter_mut().enumerate().take(height) {
            *cell = field[y * width + x];
        }
        transform(
            &line[..height],
            &mut out[..height],
            &mut parabolas,
            &mut edges,
        );
        for (y, cell) in out.iter().enumerate().take(height) {
            field[y * width + x] = *cell;
        }
    }
    for y in 0..height {
        let row = y * width..(y + 1) * width;
        line[..width].copy_from_slice(&field[row.clone()]);
        transform(
            &line[..width],
            &mut out[..width],
            &mut parabolas,
            &mut edges,
        );
        field[row].copy_from_slice(&out[..width]);
    }
    field
}

/// The squared distance transform of the samples `values` into `out`, of one line: at each place
/// `q`, the least of `(q − p)² + values[p]` over every `p`, by the lower envelope of the parabolas
/// of the samples. `parabolas` and `edges` are room for the envelope, as long as the line and one
/// more.
fn transform(values: &[f64], out: &mut [f64], parabolas: &mut [usize], edges: &mut [f64]) {
    let count = values.len();
    if count == 0 {
        return;
    }
    let crossing = |q: usize, p: usize| {
        let (q_at, p_at) = (q as f64, p as f64);
        ((values[q] + q_at * q_at) - (values[p] + p_at * p_at)) / (2.0 * q_at - 2.0 * p_at)
    };
    let mut k = 0_usize;
    parabolas[0] = 0;
    edges[0] = f64::NEG_INFINITY;
    edges[1] = f64::INFINITY;
    for q in 1..count {
        // Two parabolas of a line cross at a finite place, never at the first edge, which is
        // below every place: so `k` never goes below 0.
        let mut s = crossing(q, parabolas[k]);
        while k > 0 && s <= edges[k] {
            k -= 1;
            s = crossing(q, parabolas[k]);
        }
        k += 1;
        parabolas[k] = q;
        edges[k] = s;
        edges[k + 1] = f64::INFINITY;
    }
    let mut k = 0_usize;
    for (q, cell) in out.iter_mut().enumerate().take(count) {
        while edges[k + 1] < q as f64 {
            k += 1;
        }
        let apart = q as f64 - parabolas[k] as f64;
        *cell = apart * apart + values[parabolas[k]];
    }
}

/// How the flow within a hole is made again of the flow about it: the Scene Mode of Object
/// Removal (p. 3568).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Completion {
    /// Background: the motion of the whole picture but the hole, fitted as an affine map
    /// ([`affine`]), and what is left of the flow about the hole made harmonic across the hole.
    #[default]
    Background,
    /// Boundary: the flow about the hole made harmonic across it.
    Boundary,
    /// Object: kept as it was measured, of an object that moves with what is behind it.
    Measured,
}

/// The harmonic solve that a completion is made by: of a problem of `width` × `height` samples of
/// four channels, row after row, whether each is known (not 0) or is to be made harmonic (0), the
/// values with every unknown one made harmonic and the known as they are, one for each sample
/// (as `columbina_compose::poisson::Problem` takes it). Fewer or more values than samples are
/// taken for a solve that could not be made.
pub type Harmonic<'a> = &'a dyn Fn(u32, u32, &[[f32; 4]], &[u8]) -> Vec<[f32; 4]>;

/// The affine map of the motion of `field` about `hole` (and outside it everywhere): the flow
/// `[u, v]` at the cell `(x, y)` as `[a0 + a1 x + a2 y, b0 + b1 x + b2 y]` by least squares, of a
/// sample every [`AFFINE_STEP`] cells across and down. None where too few cells are outside the
/// hole to fix it, or the field and the hole are not of the grid's size.
#[must_use]
pub fn affine(field: &[[f32; 2]], hole: &[bool], grid: Grid) -> Option<[[f64; 3]; 2]> {
    if field.len() != grid.len() || hole.len() != grid.len() {
        return None;
    }
    let mut normal = [[0.0_f64; 3]; 3];
    let mut across = [0.0_f64; 3];
    let mut down = [0.0_f64; 3];
    for y in (0..grid.height).step_by(AFFINE_STEP) {
        for x in (0..grid.width).step_by(AFFINE_STEP) {
            let at = grid.at(x, y);
            let flow = field[at];
            if hole[at] || !flow[0].is_finite() || !flow[1].is_finite() {
                continue;
            }
            let row = [1.0, f64::from(x), f64::from(y)];
            for (r, line) in normal.iter_mut().enumerate() {
                for (c, cell) in line.iter_mut().enumerate() {
                    *cell += row[r] * row[c];
                }
                across[r] += row[r] * f64::from(flow[0]);
                down[r] += row[r] * f64::from(flow[1]);
            }
        }
    }
    Some([solved(&normal, &across)?, solved(&normal, &down)?])
}

/// The solution of `a · x = b` of three unknowns, by Cramer's rule; none where `a` is singular.
fn solved(a: &[[f64; 3]; 3], b: &[f64; 3]) -> Option<[f64; 3]> {
    let determinant = |m: &[[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let whole = determinant(a);
    let scale = a
        .iter()
        .flatten()
        .fold(0.0_f64, |most, cell| most.max(cell.abs()));
    if !whole.is_finite() || whole.abs() <= 1e-12 * scale.powi(3).max(1e-300) {
        return None;
    }
    let mut x = [0.0; 3];
    for (column, value) in x.iter_mut().enumerate() {
        let mut m = *a;
        for (row, line) in m.iter_mut().enumerate() {
            line[column] = b[row];
        }
        *value = determinant(&m) / whole;
    }
    x.iter().all(|value| value.is_finite()).then_some(x)
}

/// The move that an affine map of motion gives the cell `(x, y)`.
fn moved_by(map: &[[f64; 3]; 2], x: u32, y: u32) -> [f32; 2] {
    let (x, y) = (f64::from(x), f64::from(y));
    map.map(|[a, b, c]| (a + b * x + c * y) as f32)
}

/// `field`, a flow over `grid`, with what it is within `hole` made again of what it is about the
/// hole, as `completion` says, by the harmonic solve `harmonic` over the bounds of the hole grown
/// by a cell (every sample outside the hole known). As it is outside the hole, and wholly as it is
/// where the completion keeps it as measured, or the field and the hole are not of the grid's
/// size. Where the solve could not be made, the hole has the affine map's motion of Background, or
/// none.
#[must_use]
pub fn completed(
    field: &[[f32; 2]],
    hole: &[bool],
    grid: Grid,
    completion: Completion,
    harmonic: Harmonic<'_>,
) -> Vec<[f32; 2]> {
    let mut out = field.to_vec();
    if completion == Completion::Measured || field.len() != grid.len() || hole.len() != grid.len() {
        return out;
    }
    let Some(inside) = bounds(hole, grid) else {
        return out;
    };
    let map = match completion {
        Completion::Background => affine(field, hole, grid),
        Completion::Boundary | Completion::Measured => None,
    };
    let base = |x: u32, y: u32| map.as_ref().map_or([0.0; 2], |map| moved_by(map, x, y));
    let problem = inside.grown(1, grid);
    let mut values = Vec::with_capacity(problem.len());
    let mut known = Vec::with_capacity(problem.len());
    for (x, y) in problem.cells() {
        let at = grid.at(x, y);
        if hole[at] {
            values.push([0.0; 4]);
            known.push(0);
        } else {
            let [u, v] = field[at];
            let [bu, bv] = base(x, y);
            values.push([u - bu, v - bv, 0.0, 0.0]);
            known.push(1);
        }
    }
    let solved = harmonic(problem.width, problem.height, &values, &known);
    let whole = solved.len() == values.len();
    for ((x, y), made) in problem.cells().zip(0..) {
        let at = grid.at(x, y);
        if !hole[at] {
            continue;
        }
        let [bu, bv] = base(x, y);
        out[at] = match solved.get(made).filter(|_| whole) {
            Some(rest) => [bu + rest[0], bv + rest[1]],
            None => [bu, bv],
        };
    }
    out
}

/// What fills a pixel of a hole: its colour, how many frames away it was seen (0: it is the
/// frame's own picture), and whether the model of inpainting made it rather than a frame showed
/// it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub colour: [f32; 3],
    pub age: u32,
    pub made: bool,
}

/// A frame as a sweep takes it: its picture over the grid (R'G'B', row after row), its hole, and
/// the cells whose fill is asked for (the hole and the ring about it, whose fill the seam is
/// corrected by).
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    pub picture: &'a [[f32; 3]],
    pub hole: &'a [bool],
    pub asked: &'a [bool],
}

/// The flows between a frame and the one that a sweep took before it, over the grid, in cells:
/// from this frame to that one (`back`, along which pixels are carried), and from that one to
/// this (`there`, by which the way back of each is checked).
#[derive(Clone, Copy, Debug)]
pub struct Between<'a> {
    pub back: &'a [[f32; 2]],
    pub there: &'a [[f32; 2]],
}

/// What a sweep found of the cells asked of a frame: of each cell of `rect` (the bounds of those
/// asked), row after row, what fills it; none where nothing was found, or it was not asked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub rect: Rect,
    pub seen: Vec<Option<Seen>>,
}

impl Found {
    /// What was found of the cell `(x, y)` of the grid; none outside the rectangle.
    #[must_use]
    pub fn at(&self, x: u32, y: u32) -> Option<Seen> {
        self.rect
            .index(x, y)
            .and_then(|at| self.seen.get(at).copied().flatten())
    }
}

/// Frames taken one after another in one direction, each hole filled with what the frames
/// before it in the sweep show, carried along the flows (see the module).
#[derive(Clone, Debug)]
pub struct Sweep {
    grid: Grid,
    search: u32,
    /// What the frame taken last holds of each cell: its picture, and in its hole what was
    /// carried into it; empty before the first frame.
    last: Vec<Option<Seen>>,
}

impl Sweep {
    /// A sweep over `grid` that carries what it sees no more than `search` frames (the Search
    /// Range).
    #[must_use]
    pub fn new(grid: Grid, search: u32) -> Sweep {
        Sweep {
            grid,
            search,
            last: Vec::new(),
        }
    }

    /// Take the next frame of the sweep, `between` the flows between it and the frame taken
    /// before it (none: nothing is carried into it, as at the first frame or where they could not
    /// be found): what it finds of the cells asked of it. A frame whose picture, hole and cells
    /// asked are not of the grid's size finds nothing and carries nothing on.
    pub fn step(&mut self, frame: &Frame<'_>, between: Option<&Between<'_>>) -> Found {
        let count = self.grid.len();
        let whole =
            frame.picture.len() == count && frame.hole.len() == count && frame.asked.len() == count;
        if !whole {
            self.last.clear();
            return Found::default();
        }
        let flows = between.filter(|between| {
            between.back.len() == count && between.there.len() == count && self.last.len() == count
        });
        let rect = bounds(frame.asked, self.grid).unwrap_or_default();
        let mut seen = vec![None; rect.len()];
        if let Some(flows) = flows {
            for ((x, y), found) in rect.cells().zip(seen.iter_mut()) {
                if frame.asked[self.grid.at(x, y)] {
                    *found = self.carried(x, y, flows);
                }
            }
        }
        let mut held: Vec<Option<Seen>> = frame
            .picture
            .iter()
            .zip(frame.hole)
            .map(|(colour, &hole)| {
                (!hole).then_some(Seen {
                    colour: *colour,
                    age: 0,
                    made: false,
                })
            })
            .collect();
        for ((x, y), found) in rect.cells().zip(&seen) {
            let at = self.grid.at(x, y);
            if frame.hole[at] {
                held[at] = *found;
            }
        }
        self.last = held;
        Found { rect, seen }
    }

    /// Put what the model of inpainting made into the frame taken last, each pixel by its place in
    /// the grid and its colour: made, and carried on from there as what is seen is, at most
    /// [`KEY_EVERY`] frames. A place beyond the grid, or before any frame, is passed over.
    pub fn made(&mut self, pixels: &[(usize, [f32; 3])]) {
        for &(at, colour) in pixels {
            if let Some(cell) = self.last.get_mut(at) {
                *cell = Some(Seen {
                    colour,
                    age: 0,
                    made: true,
                });
            }
        }
    }

    /// What is carried into the cell `(x, y)` of a frame along `flows` from the frame taken last:
    /// none where the flow leads off the grid, its way back is not trusted, too little is held
    /// about where it leads, or what is held there came from too far.
    fn carried(&self, x: u32, y: u32, flows: &Between<'_>) -> Option<Seen> {
        let at = self.grid.at(x, y);
        let back = flows.back[at];
        let to = [x as f32 + back[0], y as f32 + back[1]];
        let (right, bottom) = (
            self.grid.width.saturating_sub(1) as f32,
            self.grid.height.saturating_sub(1) as f32,
        );
        let within = to[0] >= 0.0 && to[1] >= 0.0 && to[0] <= right && to[1] <= bottom;
        if !within {
            return None;
        }
        let there = read_flow(flows.there, self.grid, to);
        let off = (back[0] + there[0]).hypot(back[1] + there[1]);
        let allowed = TRUSTED + TRUSTED_SHARE * back[0].hypot(back[1]);
        if off.is_nan() || off > allowed {
            return None;
        }
        let found = self.held_at(to)?;
        let limit = if found.made { KEY_EVERY } else { self.search };
        (found.age < limit).then_some(Seen {
            age: found.age + 1,
            ..found
        })
    }

    /// What the frame taken last holds at the place `at` (in cells, within the grid), read between
    /// the four cells about it: the colours of those that hold something, weighed, the farthest
    /// age of them, and made where any is; none where those hold less than [`HELD`] of the weight.
    fn held_at(&self, at: [f32; 2]) -> Option<Seen> {
        let (corners, weights) = corners(self.grid, at);
        let mut weight = 0.0;
        let mut colour = [0.0_f32; 3];
        let mut age = 0;
        let mut made = false;
        for (corner, share) in corners.into_iter().zip(weights) {
            if share <= 0.0 {
                continue;
            }
            let Some(seen) = self.last[corner] else {
                continue;
            };
            weight += share;
            for (sum, value) in colour.iter_mut().zip(seen.colour) {
                *sum += share * value;
            }
            age = age.max(seen.age);
            made |= seen.made;
        }
        if weight < HELD {
            return None;
        }
        Some(Seen {
            colour: colour.map(|sum| sum / weight),
            age,
            made,
        })
    }
}

/// The four cells about the place `at` (in cells, within the grid), top left, top right, bottom
/// left and bottom right, and the weight of each where the place is read between them.
fn corners(grid: Grid, at: [f32; 2]) -> ([usize; 4], [f32; 4]) {
    let (left, top) = (at[0].floor(), at[1].floor());
    let (across, down) = (at[0] - left, at[1] - top);
    let (x0, y0) = (left.max(0.0) as u32, top.max(0.0) as u32);
    let x0 = x0.min(grid.width.saturating_sub(1));
    let y0 = y0.min(grid.height.saturating_sub(1));
    let x1 = (x0 + 1).min(grid.width.saturating_sub(1));
    let y1 = (y0 + 1).min(grid.height.saturating_sub(1));
    (
        [
            grid.at(x0, y0),
            grid.at(x1, y0),
            grid.at(x0, y1),
            grid.at(x1, y1),
        ],
        [
            (1.0 - across) * (1.0 - down),
            across * (1.0 - down),
            (1.0 - across) * down,
            across * down,
        ],
    )
}

/// The flow `field` at the place `at` (in cells, within the grid), read between the four cells
/// about it.
fn read_flow(field: &[[f32; 2]], grid: Grid, at: [f32; 2]) -> [f32; 2] {
    let (corners, weights) = corners(grid, at);
    let mut flow = [0.0_f32; 2];
    for (corner, share) in corners.into_iter().zip(weights) {
        flow[0] += share * field[corner][0];
        flow[1] += share * field[corner][1];
    }
    flow
}

/// What fills a pixel, of what a forward sweep and a backward sweep found of it: what was seen
/// before what was made; of two seen, their colours each weighed by how near its frame was (one
/// over its age), the nearer age kept; of two made, the nearer.
#[must_use]
pub fn combined(forward: Option<Seen>, backward: Option<Seen>) -> Option<Seen> {
    let (Some(ahead), Some(behind)) = (forward, backward) else {
        return forward.or(backward);
    };
    if ahead.made != behind.made {
        return Some(if ahead.made { behind } else { ahead });
    }
    if ahead.made {
        return Some(if ahead.age <= behind.age {
            ahead
        } else {
            behind
        });
    }
    let near = |seen: &Seen| 1.0 / seen.age.max(1) as f32;
    let (first, second) = (near(&ahead), near(&behind));
    let colour = std::array::from_fn(|channel| {
        (ahead.colour[channel] * first + behind.colour[channel] * second) / (first + second)
    });
    Some(Seen {
        colour,
        age: ahead.age.min(behind.age),
        made: false,
    })
}

/// Whether the `index`th frame that a fill takes (from 0) is a key frame, where what no frame
/// shows is made by the model of inpainting: every [`KEY_EVERY`]th, from the first.
#[must_use]
pub fn is_key(index: usize) -> bool {
    index.is_multiple_of(KEY_EVERY as usize)
}

/// The clean plate of frames of a still camera (Assume No Motion): at each cell of `rect`, row
/// after row, the median, channel by channel, of the colours of the frames whose hole does not
/// cover it (the mean of the two in the middle of an even count); none where the hole of every
/// frame covers it. A frame whose picture or hole is not of the grid's size counts for nothing.
#[must_use]
pub fn median_plate(frames: &[Frame<'_>], grid: Grid, rect: Rect) -> Vec<Option<[f32; 3]>> {
    let count = grid.len();
    let whole: Vec<&Frame<'_>> = frames
        .iter()
        .filter(|frame| frame.picture.len() == count && frame.hole.len() == count)
        .collect();
    let mut channels: [Vec<f32>; 3] = std::array::from_fn(|_| Vec::with_capacity(whole.len()));
    let mut plate = Vec::with_capacity(rect.len());
    for (x, y) in rect.cells() {
        if x >= grid.width || y >= grid.height {
            plate.push(None);
            continue;
        }
        let at = grid.at(x, y);
        for channel in &mut channels {
            channel.clear();
        }
        for frame in &whole {
            if frame.hole[at] {
                continue;
            }
            for (channel, value) in channels.iter_mut().zip(frame.picture[at]) {
                channel.push(value);
            }
        }
        plate.push(medians(&mut channels));
    }
    plate
}

/// The median of each of three lists of values; none where they are empty.
fn medians(channels: &mut [Vec<f32>; 3]) -> Option<[f32; 3]> {
    if channels[0].is_empty() {
        return None;
    }
    let mut out = [0.0_f32; 3];
    for (median, values) in out.iter_mut().zip(channels.iter_mut()) {
        values.sort_unstable_by(f32::total_cmp);
        let count = values.len();
        *median = if count.is_multiple_of(2) {
            f32::midpoint(values[count / 2 - 1], values[count / 2])
        } else {
            values[count / 2]
        };
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    //! Bounds of these tests (guesses until they are run):
    //!
    //! | what | bound |
    //! |---|---|
    //! | a colour carried along a flow of a smooth texture against the texture there | 0.03 |
    //! | a flow completed in a hole against the field that it was cut from | 1e-3 |
    //! | the sweeps of the test's harmonic solve before it is taken as solved | 2000 |

    use super::*;

    /// How far a colour carried may be from the texture (see the table above).
    const CARRIED: f32 = 0.03;

    /// How far a completed flow may be from its field.
    const COMPLETED: f32 = 1e-3;

    /// The sweeps of Gauss–Seidel of the test's harmonic solve.
    const SWEEPS: usize = 2000;

    /// The grid of the frames of the tests.
    const GRID: Grid = Grid {
        width: 48,
        height: 32,
    };

    /// How far the background moves from a frame to the next, in cells: a camera that pans.
    const PAN: [f32; 2] = [1.0, 0.5];

    /// The side of the square that moves over the background, and how far it moves across from
    /// a frame to the next.
    const SQUARE: u32 = 6;
    const SQUARE_MOVE: u32 = 3;

    /// The test's harmonic solve: Gauss–Seidel over the unknown samples, each the mean of its
    /// neighbours across and down that there are, [`SWEEPS`] times.
    fn harmonic(width: u32, height: u32, values: &[[f32; 4]], known: &[u8]) -> Vec<[f32; 4]> {
        let (width, height) = (width as usize, height as usize);
        let mut out = values.to_vec();
        for _ in 0..SWEEPS {
            for y in 0..height {
                for x in 0..width {
                    let at = y * width + x;
                    if known[at] != 0 {
                        continue;
                    }
                    let mut sum = [0.0_f32; 4];
                    let mut count = 0.0;
                    let neighbours = [
                        at.checked_sub(1).filter(|_| x > 0),
                        (x + 1 < width).then_some(at + 1),
                        at.checked_sub(width).filter(|_| y > 0),
                        (y + 1 < height).then_some(at + width),
                    ];
                    for near in neighbours.into_iter().flatten() {
                        for (total, value) in sum.iter_mut().zip(out[near]) {
                            *total += value;
                        }
                        count += 1.0;
                    }
                    out[at] = sum.map(|total| total / count);
                }
            }
        }
        out
    }

    /// The colour of the background at `(x, y)` of its own: a texture smooth enough that what is
    /// read between cells is within [`CARRIED`] of it.
    fn background(x: f32, y: f32) -> [f32; 3] {
        [
            0.5 + 0.3 * (x / 9.0).sin(),
            0.5 + 0.3 * (y / 8.0).cos(),
            0.5 + 0.2 * ((x + y) / 12.0).sin(),
        ]
    }

    /// The colour that frame `t` shows of the background at the cell `(x, y)`, the camera having
    /// panned `t` times.
    fn behind(t: u32, x: u32, y: u32) -> [f32; 3] {
        background(x as f32 - t as f32 * PAN[0], y as f32 - t as f32 * PAN[1])
    }

    /// Whether the cell `(x, y)` is of the square at frame `t` (it moves across, over a band of
    /// rows).
    fn in_square(t: u32, x: u32, y: u32) -> bool {
        let left = 8 + SQUARE_MOVE * t;
        (left..left + SQUARE).contains(&x) && (12..12 + SQUARE).contains(&y)
    }

    /// Frame `t`: its picture (the background, and the square red over it) and its hole (the
    /// square grown by a cell).
    fn frame(t: u32) -> (Vec<[f32; 3]>, Vec<bool>) {
        let mut picture = Vec::with_capacity(GRID.len());
        let mut square = Vec::with_capacity(GRID.len());
        for y in 0..GRID.height {
            for x in 0..GRID.width {
                let inside = in_square(t, x, y);
                picture.push(if inside {
                    [1.0, 0.0, 0.0]
                } else {
                    behind(t, x, y)
                });
                square.push(inside);
            }
        }
        let hole = grown(&square, GRID, 1.0);
        (picture, hole)
    }

    /// The flows between frames `t` and `t + 1` as a measure finds them: the pan everywhere but
    /// where the square is, which moves its own way; forward (from `t`) and backward (from
    /// `t + 1`).
    type FlowPair = (Vec<[f32; 2]>, Vec<[f32; 2]>);

    fn measured(t: u32) -> FlowPair {
        let mut forward = Vec::with_capacity(GRID.len());
        let mut backward = Vec::with_capacity(GRID.len());
        let object = SQUARE_MOVE as f32;
        for y in 0..GRID.height {
            for x in 0..GRID.width {
                forward.push(if in_square(t, x, y) {
                    [object, 0.0]
                } else {
                    PAN
                });
                backward.push(if in_square(t + 1, x, y) {
                    [-object, 0.0]
                } else {
                    [-PAN[0], -PAN[1]]
                });
            }
        }
        (forward, backward)
    }

    /// What the forward and the backward sweeps of `count` frames find of each frame's hole and
    /// its ring, with the Search Range `search` and the flows completed as `completion` says,
    /// combined, by frame.
    fn filled(count: u32, search: u32, completion: Completion) -> Vec<Found> {
        let frames: Vec<(Vec<[f32; 3]>, Vec<bool>)> = (0..count).map(frame).collect();
        let asked: Vec<Vec<bool>> = frames
            .iter()
            .map(|(_, hole)| grown(hole, GRID, 2.0))
            .collect();
        // The flows of each pair, completed: forward within the first's hole, backward within
        // the second's.
        let pairs: Vec<FlowPair> = (0..count.saturating_sub(1))
            .map(|t| {
                let (forward, backward) = measured(t);
                let at = t as usize;
                (
                    completed(&forward, &frames[at].1, GRID, completion, &harmonic),
                    completed(&backward, &frames[at + 1].1, GRID, completion, &harmonic),
                )
            })
            .collect();
        let take = |t: usize| Frame {
            picture: &frames[t].0,
            hole: &frames[t].1,
            asked: &asked[t],
        };
        let mut ahead = Sweep::new(GRID, search);
        let mut forward_found = Vec::new();
        for t in 0..count as usize {
            let between = t.checked_sub(1).map(|before| Between {
                back: &pairs[before].1,
                there: &pairs[before].0,
            });
            forward_found.push(ahead.step(&take(t), between.as_ref()));
        }
        let mut back_sweep = Sweep::new(GRID, search);
        let mut backward_found = vec![Found::default(); count as usize];
        for t in (0..count as usize).rev() {
            let between = pairs.get(t).map(|(forward, backward)| Between {
                back: forward,
                there: backward,
            });
            backward_found[t] = back_sweep.step(&take(t), between.as_ref());
        }
        forward_found
            .into_iter()
            .zip(backward_found)
            .map(|(ahead, behind)| {
                let seen = ahead
                    .rect
                    .cells()
                    .map(|(x, y)| combined(ahead.at(x, y), behind.at(x, y)))
                    .collect();
                Found {
                    rect: ahead.rect,
                    seen,
                }
            })
            .collect()
    }

    /// The cells of the hole of frame `t`.
    fn hole_cells(t: u32) -> Vec<(u32, u32)> {
        let (_, hole) = frame(t);
        (0..GRID.height)
            .flat_map(|y| (0..GRID.width).map(move |x| (x, y)))
            .filter(|&(x, y)| hole[GRID.at(x, y)])
            .collect()
    }

    #[test]
    fn a_moving_square_s_hole_is_filled_from_the_frames_about_it_with_what_lies_behind_it() {
        for completion in [Completion::Background, Completion::Boundary] {
            let found = filled(9, 10, completion);
            let middle = 4;
            let cells = hole_cells(middle);
            assert_ne!(cells, [] as [(u32, u32); 0]);
            for (x, y) in cells {
                let seen = found[middle as usize]
                    .at(x, y)
                    .unwrap_or_else(|| panic!("{completion:?}: ({x}, {y}) is not filled"));
                assert!(!seen.made && seen.age >= 1, "{completion:?}: {seen:?}");
                let wanted = behind(middle, x, y);
                for (got, want) in seen.colour.iter().zip(wanted) {
                    assert!(
                        (got - want).abs() <= CARRIED,
                        "{completion:?}: ({x}, {y}) is {:?}, not {wanted:?}",
                        seen.colour
                    );
                }
            }
        }
    }

    #[test]
    fn the_search_range_bounds_how_many_frames_a_pixel_is_carried_across() {
        let near = filled(9, 1, Completion::Background);
        let unfilled = hole_cells(4)
            .into_iter()
            .filter(|&(x, y)| near[4].at(x, y).is_none())
            .count();
        assert_ne!(unfilled, 0);
        let far = filled(9, 10, Completion::Background);
        let unfilled = hole_cells(4)
            .into_iter()
            .filter(|&(x, y)| far[4].at(x, y).is_none())
            .count();
        assert_eq!(unfilled, 0);
    }

    #[test]
    fn pixels_that_no_frame_shows_are_found_in_none_and_so_flagged_unfilled() {
        // A still camera and a hole that never moves: what lies behind it is in no frame.
        let mut square = vec![false; GRID.len()];
        for y in 10..16 {
            for x in 20..28 {
                square[GRID.at(x, y)] = true;
            }
        }
        let picture: Vec<[f32; 3]> = (0..GRID.height)
            .flat_map(|y| (0..GRID.width).map(move |x| background(x as f32, y as f32)))
            .collect();
        let still = vec![[0.0_f32; 2]; GRID.len()];
        let take = Frame {
            picture: &picture,
            hole: &square,
            asked: &square,
        };
        let between = Between {
            back: &still,
            there: &still,
        };
        let mut sweep = Sweep::new(GRID, 120);
        let first = sweep.step(&take, None);
        assert_eq!(first.rect, bounds(&square, GRID).unwrap());
        assert_eq!(first.seen, vec![None; first.rect.len()]);
        for _ in 0..5 {
            let found = sweep.step(&take, Some(&between));
            let unfilled = found.seen.iter().filter(|seen| seen.is_none()).count();
            assert_eq!(unfilled, 6 * 8);
        }
        // Of the ring about the hole, what the frames show is found: the still picture itself.
        let ring = about(&square, GRID, 1.0);
        let asked: Vec<bool> = ring.iter().zip(&square).map(|(r, s)| *r || *s).collect();
        let mut sweep = Sweep::new(GRID, 120);
        let take = Frame {
            picture: &picture,
            hole: &square,
            asked: &asked,
        };
        sweep.step(&take, None);
        let found = sweep.step(&take, Some(&between));
        for (x, y) in found.rect.cells() {
            let at = GRID.at(x, y);
            match (ring[at], square[at], found.at(x, y)) {
                (true, _, Some(seen)) => assert_eq!(seen.colour, picture[at]),
                (_, true, None) | (false, false, _) => {}
                other => panic!("({x}, {y}): {other:?}"),
            }
        }
    }

    #[test]
    fn what_the_model_made_is_carried_as_far_as_the_next_key_frame_and_no_farther() {
        let square: Vec<bool> = (0..GRID.len()).map(|at| at % 48 > 30).collect();
        let picture = vec![[0.2_f32; 3]; GRID.len()];
        let still = vec![[0.0_f32; 2]; GRID.len()];
        let take = Frame {
            picture: &picture,
            hole: &square,
            asked: &square,
        };
        let between = Between {
            back: &still,
            there: &still,
        };
        let mut sweep = Sweep::new(GRID, 120);
        sweep.step(&take, None);
        let made: Vec<(usize, [f32; 3])> = (0..GRID.len())
            .filter(|&at| square[at])
            .map(|at| (at, [0.7, 0.6, 0.5]))
            .collect();
        sweep.made(&made);
        for step in 1..=KEY_EVERY + 1 {
            let found = sweep.step(&take, Some(&between));
            let seen = found.at(40, 5);
            if step <= KEY_EVERY {
                let seen = seen.unwrap_or_else(|| panic!("not carried at step {step}"));
                assert!(seen.made);
                assert_eq!(seen.colour, [0.7, 0.6, 0.5]);
                assert_eq!(seen.age, step);
            } else {
                assert_eq!(seen, None);
            }
        }
    }

    #[test]
    fn a_flow_within_a_hole_is_made_again_of_the_flow_about_it() {
        let mut hole = vec![false; GRID.len()];
        for y in 8..20 {
            for x in 10..22 {
                hole[GRID.at(x, y)] = true;
            }
        }
        // An affine motion, the hole filled with the motion of something else.
        let truth: Vec<[f32; 2]> = (0..GRID.height)
            .flat_map(|y| {
                (0..GRID.width).map(move |x| [1.0 + 0.1 * x as f32, 2.0 - 0.05 * y as f32])
            })
            .collect();
        let measured: Vec<[f32; 2]> = truth
            .iter()
            .zip(&hole)
            .map(|(flow, &inside)| if inside { [9.0, -9.0] } else { *flow })
            .collect();
        let background = completed(&measured, &hole, GRID, Completion::Background, &harmonic);
        for (at, (got, want)) in background.iter().zip(&truth).enumerate() {
            for (got, want) in got.iter().zip(want) {
                assert!((got - want).abs() <= COMPLETED, "{at}: {got} for {want}");
            }
        }
        // A uniform flow is made again by the harmonic solve alone.
        let uniform = vec![[2.0_f32, -1.0]; GRID.len()];
        let cut: Vec<[f32; 2]> = uniform
            .iter()
            .zip(&hole)
            .map(|(flow, &inside)| if inside { [0.0, 7.0] } else { *flow })
            .collect();
        let boundary = completed(&cut, &hole, GRID, Completion::Boundary, &harmonic);
        for flow in &boundary {
            assert!((flow[0] - 2.0).abs() <= COMPLETED && (flow[1] + 1.0).abs() <= COMPLETED);
        }
        // Object: kept as it was measured.
        let kept = completed(&cut, &hole, GRID, Completion::Measured, &harmonic);
        assert_eq!(kept, cut);
        // A solve that could not be made leaves the affine map's motion of Background.
        let refused = |_: u32, _: u32, _: &[[f32; 4]], _: &[u8]| Vec::new();
        let fallen = completed(&measured, &hole, GRID, Completion::Background, &refused);
        let at = GRID.at(15, 12);
        assert!((fallen[at][0] - truth[at][0]).abs() <= COMPLETED);
    }

    #[test]
    fn an_affine_motion_is_fitted_exactly_and_a_singular_one_is_none() {
        let hole = vec![false; GRID.len()];
        let field: Vec<[f32; 2]> = (0..GRID.height)
            .flat_map(|y| (0..GRID.width).map(move |x| [0.5 * x as f32 - 3.0, 0.25 * y as f32]))
            .collect();
        let [across, down] = affine(&field, &hole, GRID).unwrap();
        for (got, want) in across.iter().zip([-3.0, 0.5, 0.0]) {
            assert!((got - want).abs() < 1e-6, "{across:?}");
        }
        for (got, want) in down.iter().zip([0.0, 0.0, 0.25]) {
            assert!((got - want).abs() < 1e-6, "{down:?}");
        }
        // Every cell in the hole: nothing to fit.
        assert_eq!(affine(&field, &vec![true; GRID.len()], GRID), None);
        assert_eq!(affine(&field[1..], &hole, GRID), None);
    }

    #[test]
    fn a_hole_is_grown_by_a_disc_and_bounded_by_its_cells() {
        let grid = Grid {
            width: 9,
            height: 7,
        };
        let mut one = vec![false; grid.len()];
        one[grid.at(4, 3)] = true;
        let disc = grown(&one, grid, 2.0);
        // The cells within 2 of the centre: 1 + 4 + 4 + 4.
        assert_eq!(disc.iter().filter(|&&inside| inside).count(), 13);
        assert!(disc[grid.at(4, 1)] && disc[grid.at(6, 3)] && disc[grid.at(5, 4)]);
        assert!(!disc[grid.at(6, 5)] && !disc[grid.at(2, 1)]);
        assert_eq!(grown(&one, grid, 0.0), one);
        assert_eq!(
            bounds(&disc, grid),
            Some(Rect {
                x: 2,
                y: 1,
                width: 5,
                height: 5
            })
        );
        assert_eq!(bounds(&vec![false; grid.len()], grid), None);
        // Nothing grows of an empty mask.
        assert_eq!(
            grown(&vec![false; grid.len()], grid, 3.0),
            vec![false; grid.len()]
        );
        // The ring about a cell is the disc without it.
        let ring = about(&one, grid, 1.0);
        assert_eq!(ring.iter().filter(|&&inside| inside).count(), 4);
        assert!(!ring[grid.at(4, 3)]);
        // A rectangle grown stays within the grid.
        let rect = Rect {
            x: 1,
            y: 0,
            width: 3,
            height: 2,
        };
        assert_eq!(
            rect.grown(2, grid),
            Rect {
                x: 0,
                y: 0,
                width: 6,
                height: 4
            }
        );
        assert_eq!(rect.index(2, 1), Some(4));
        assert_eq!(rect.index(4, 1), None);
    }

    #[test]
    fn what_was_seen_is_taken_before_what_was_made_and_the_nearer_frame_weighs_more() {
        let seen = |value: f32, age: u32, made: bool| Seen {
            colour: [value; 3],
            age,
            made,
        };
        let near = seen(1.0, 1, false);
        let far = seen(0.0, 3, false);
        let mixed = combined(Some(near), Some(far)).unwrap();
        assert!((mixed.colour[0] - 0.75).abs() < 1e-6, "{mixed:?}");
        assert_eq!(mixed.age, 1);
        assert!(!mixed.made);
        let made = seen(0.5, 1, true);
        assert_eq!(combined(Some(made), Some(far)), Some(far));
        assert_eq!(combined(Some(far), Some(made)), Some(far));
        let older = seen(0.2, 4, true);
        assert_eq!(combined(Some(older), Some(made)), Some(made));
        assert_eq!(combined(None, Some(made)), Some(made));
        assert_eq!(combined(Some(near), None), Some(near));
        assert_eq!(combined(None, None), None);
        assert!(is_key(0) && is_key(8) && is_key(16));
        assert!(!is_key(1) && !is_key(7));
    }

    #[test]
    fn the_clean_plate_is_the_median_of_what_the_frames_show_about_their_holes() {
        let grid = Grid {
            width: 8,
            height: 4,
        };
        let colour = |x: u32, y: u32| [x as f32 / 8.0, y as f32 / 4.0, 0.5];
        // Seven frames, each brighter or darker by a step, its hole over a column of its own and
        // over the last column in every frame; the object in its hole is red.
        let frames: Vec<(Vec<[f32; 3]>, Vec<bool>)> = (0..7_u32)
            .map(|k| {
                let shift = (k as f32 - 3.0) * 0.01;
                let mut picture = Vec::new();
                let mut hole = Vec::new();
                for y in 0..grid.height {
                    for x in 0..grid.width {
                        let covered = x == k || x == 7;
                        hole.push(covered);
                        picture.push(if covered {
                            [1.0, 0.0, 0.0]
                        } else {
                            colour(x, y).map(|value| value + shift)
                        });
                    }
                }
                (picture, hole)
            })
            .collect();
        let taken: Vec<Frame<'_>> = frames
            .iter()
            .map(|(picture, hole)| Frame {
                picture,
                hole,
                asked: hole,
            })
            .collect();
        let whole = Rect {
            x: 0,
            y: 0,
            width: grid.width,
            height: grid.height,
        };
        let plate = median_plate(&taken, grid, whole);
        assert_eq!(plate.len(), grid.len());
        for (x, y) in whole.cells() {
            let at = grid.at(x, y);
            if x == 7 {
                assert_eq!(plate[at], None);
                continue;
            }
            let got = plate[at].unwrap();
            // Six frames show a column but the 7th: the median of six of the shifts.
            let shifts: Vec<f32> = (0..7_u32)
                .filter(|k| *k != x)
                .map(|k| (k as f32 - 3.0) * 0.01)
                .collect();
            let middle = f32::midpoint(shifts[2], shifts[3]);
            for (got, want) in got.iter().zip(colour(x, y)) {
                assert!((got - (want + middle)).abs() < 1e-6, "({x}, {y}): {got}");
            }
        }
    }
}
