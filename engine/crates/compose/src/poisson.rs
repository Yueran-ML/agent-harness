//! The Poisson pass of retouching (photo spec §9.7): the unknown samples of a [`Problem`] made
//! harmonic, the known ones fixed, so that the discrete Laplacian of the values is 0 at every
//! unknown sample. Healing, patching, filling and the seams of AI remove lay a source over a
//! destination and correct it by the harmonic `g` whose known samples are the difference of the
//! two about the seam (§9.2): the server's `photo/retouch.rs` solves it on the card with
//! [`PoissonPass::harmonic`], and with [`harmonic_cpu`] where there is no card or the card fails.
//! Both take the same steps on the same levels, so that the processor's is the reference that the
//! card is held to.
//!
//! The equation of an unknown sample is that of the five-point Laplacian: its value is the mean
//! of its neighbours across and down, known or not, of those that there are (a sample at the edge
//! of the problem has three, or two in a corner: the edge reflects, as Neumann's condition has
//! it). It is solved by multigrid:
//!
//! - **Levels.** The finest level is the problem. Each level after it has the samples of every
//!   second column and row of the one before it (half its width and height, rounded up), so that
//!   each of its samples lies on one of every finer level; the last is the first whose long side
//!   is 2 or less, or the one before a level that would have no unknown sample to sweep or nothing
//!   known to hold it. A coarse level holds corrections of the level finer than it.
//! - **What a coarse level knows.** A coarse sample is known where the sample of the finest level
//!   under it is. A known sample of the finest level that lies between a coarse sample and its
//!   neighbour along a row or a column (as the margin of a hole does at every place between two
//!   coarse samples) is a boundary of the coarse sample's equation where it lies, as Shortley and
//!   Weller have it: the neighbour beyond it is not read, and the sample's own value weighs as much
//!   more as the boundary is nearer (2 for one halfway, 4 for one a quarter of the way). So the
//!   boundary of a hole is where it is on every level, whatever the size of the problem and
//!   wherever the hole lies. And so that no coarse level holds the unknown samples less than the
//!   finest does, a piece of known samples that lies between the columns and rows of a level's
//!   samples, which those boundaries would not find (a lone known sample in a hole), is known at
//!   the level's sample nearest to it.
//! - **Where a solve begins.** Each unknown sample begins where the known samples nearest to it
//!   along its row and along its column put it: the two of a row (or of a column) read linearly
//!   between them, or the one alone where the edge of the problem comes first on the other side,
//!   the readings of the row and of the column weighed by how near their known samples lie; and
//!   at the mean of the known values where neither its row nor its column has a known sample. A
//!   linear function so begins as it is at every unknown sample whose row and column each have
//!   known samples on both sides of it, or none. The values that a problem gives its unknown
//!   samples are never read.
//! - **A V-cycle.** From the finest level to the one before the coarsest, three sweeps of
//!   red-black Gauss–Seidel, then its residuals made the right-hand sides of the next level by
//!   full weighting (1 2 1 across and down, over 16, about the finer sample under each, times 4,
//!   the square of how much farther apart the coarser samples lie); thirty-two sweeps of the
//!   coarsest level, which solve it; then, from the coarsest up, the corrections of the coarser
//!   level added to the unknown samples of the finer one, read between the coarse samples about
//!   each (bilinearly), and three sweeps.
//!
//! Four channels are solved at once, and apart.
//!
//! On the card ([`PoissonPass`]) the levels are made on the processor as they are for it, and the
//! values, the right-hand sides and the stencils of every level are storage buffers that the steps
//! read and write, each step a compute pass of `poisson.wgsl` over a level; the finest level is
//! read back at the end. What the card reports of the buffers and the passes it is given (a
//! buffer it cannot hold, a pass it refuses) is caught, and said as an error, so that the caller
//! solves on the processor in its place.

use std::sync::Arc;

use crate::compose::{wait_mapped, ComposeError};
use crate::gpu::Gpu;

/// The shader of the passes.
const SHADER: &str = include_str!("poisson.wgsl");

/// The V-cycles that retouching runs (§9.1).
pub const CYCLES: u32 = 6;

/// The sweeps of a level before its residuals are handed to the coarser one, and after its
/// correction comes back from it: each a sweep of its red samples, then of its black ones.
const PRE: u32 = 3;
const POST: u32 = 3;

/// The sweeps of the coarsest level in a V-cycle: enough to solve it, as it is of two by two
/// samples at most, or its unknown samples are no more than a few from a boundary.
const COARSEST: u32 = 32;

/// A level whose long side is this or less is the coarsest.
const LEAST: u32 = 2;

/// The most levels of a problem (one of 65536 samples on a side has sixteen).
const MOST_LEVELS: usize = 16;

/// The invocations of a group of a pass across and down, as `poisson.wgsl` has them.
const GROUP: u32 = 8;

/// The bytes of the uniform of a level (`Params` of `poisson.wgsl`).
const PARAMS_SIZE: u64 = 64;

/// How many samples are written to the card at once, so that what is copied for it is a
/// megabyte or so at a time, whatever the size of the problem.
const WRITTEN: usize = 1 << 16;

/// The entry points of the passes: the sweeps of red and of black samples, the restriction of
/// residuals and the correction.
const ENTRIES: [&str; 4] = ["red_main", "black_main", "restrict_main", "correct_main"];

/// The places of the passes among [`ENTRIES`].
const RED: usize = 0;
const BLACK: usize = 1;
const RESTRICT: usize = 2;
const CORRECT: usize = 3;

/// The bits of a stencil ([`Stencil::neighbours`]), as `poisson.wgsl` has them: the neighbours
/// whose values a sample takes, left, right, up and down; and that it is known.
const LEFT: u32 = 1;
const RIGHT: u32 = 2;
const UP: u32 = 4;
const DOWN: u32 = 8;
const KNOWN: u32 = 16;

/// A problem of the Poisson pass: `width` × `height` samples, row after row, each of four
/// channels, and whether each is known (not 0) or is to be made harmonic (0).
#[derive(Clone, Copy, Debug)]
pub struct Problem<'a> {
    pub width: u32,
    pub height: u32,
    pub values: &'a [[f32; 4]],
    pub known: &'a [u8],
}

/// The values of `problem` with every unknown sample made harmonic (the discrete Laplacian 0
/// there) and the known ones as they are, by `cycles` V-cycles on the processor (see the head of
/// this module); retouching runs [`CYCLES`]. A problem whose values or known flags are not one for
/// each of its samples, or that has no unknown sample or no known one, is given back as it is.
#[must_use]
pub fn harmonic_cpu(problem: &Problem<'_>, cycles: u32) -> Vec<[f32; 4]> {
    let Some(pyramid) = Pyramid::of(problem) else {
        return problem.values.to_vec();
    };
    let mut solver = Solver::new(pyramid);
    for step in schedule(solver.levels.len(), cycles) {
        solver.take(step);
    }
    solver.finest()
}

/// The pipelines of the Poisson pass on a card, made once ([`PoissonPass::new`]) and run on a
/// problem at a time ([`PoissonPass::harmonic`]).
#[derive(Debug)]
pub struct PoissonPass {
    /// Its pipelines, or why the card did not make them.
    made: Result<Pipelines, String>,
}

impl PoissonPass {
    /// Make the pipelines of the passes on `gpu`, side by side, each on a thread of its own (FXC
    /// takes a while over each). Where the card does not make them, the pass is made all the
    /// same, and [`PoissonPass::harmonic`] says why, so that its caller solves on the processor.
    #[must_use]
    pub fn new(gpu: &Gpu) -> PoissonPass {
        PoissonPass {
            made: Pipelines::new(gpu),
        }
    }

    /// The values of `problem` with every unknown sample made harmonic by `cycles` V-cycles on
    /// `gpu`, the card that the pass was made on: the steps of [`harmonic_cpu`] on the same levels,
    /// so the values that it makes within the rounding of the card. A problem that has no unknown
    /// sample or no known one is given back as it is, without the card.
    ///
    /// # Errors
    /// The card did not make the pipelines, the problem's values or known flags are not one for
    /// each of its samples, or its levels are more than the card holds or binds at once
    /// ([`ComposeError::Target`]); the card was lost ([`ComposeError::Lost`]); it found an error
    /// in what it was given or ran out of memory ([`ComposeError::Target`]), or did not give the
    /// values back ([`ComposeError::Read`]). Its caller then solves on the processor.
    pub fn harmonic(
        &self,
        gpu: &Arc<Gpu>,
        problem: &Problem<'_>,
        cycles: u32,
    ) -> Result<Vec<[f32; 4]>, ComposeError> {
        let pipelines = self
            .made
            .as_ref()
            .map_err(|why| ComposeError::Target(why.clone()))?;
        if samples_of(problem).is_none() {
            return Err(ComposeError::Target(format!(
                "a problem of {}×{} samples cannot be solved with {} values and {} known flags",
                problem.width,
                problem.height,
                problem.values.len(),
                problem.known.len()
            )));
        }
        if let Some(why) = gpu.lost_reason() {
            return Err(ComposeError::Lost(why));
        }
        let Some(pyramid) = Pyramid::of(problem) else {
            return Ok(problem.values.to_vec());
        };
        let steps = schedule(pyramid.levels.len(), cycles);
        pipelines.solve(gpu, &pyramid, &steps)
    }
}

/// A level of a problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Level {
    /// Its size in its samples.
    width: u32,
    height: u32,
    /// Where its samples begin among those of every level.
    at: usize,
    /// How many samples of the finest level apart its samples lie: 2 to the power of its place.
    spacing: u32,
}

impl Level {
    /// How many samples it has.
    fn samples(self) -> usize {
        self.width as usize * self.height as usize
    }
}

/// What the equation of a sample reads, as `Stencil` of `poisson.wgsl` has it: the neighbours
/// whose values it takes (the bits [`LEFT`], [`RIGHT`], [`UP`] and [`DOWN`]), or [`KNOWN`] for a
/// sample that is fixed; and what its own value is multiplied by, its diagonal: 1 for each
/// neighbour that it takes, and `s / d` for each way in which a known sample of the finest level
/// lies `d` samples of the finest level from it, nearer than its neighbour `s` of them away.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stencil {
    neighbours: u32,
    diagonal: f32,
}

impl Stencil {
    /// The stencil of a known sample.
    const FIXED: Stencil = Stencil {
        neighbours: KNOWN,
        diagonal: 0.0,
    };

    /// Whether the sample is known.
    fn is_known(self) -> bool {
        (self.neighbours & KNOWN) != 0
    }

    /// Whether the sample is swept: it is unknown, and its equation reads something.
    fn is_swept(self) -> bool {
        !self.is_known() && self.diagonal > 0.0
    }
}

/// A way from a sample to a neighbour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Toward {
    Left,
    Right,
    Up,
    Down,
}

impl Toward {
    /// The four ways, in the order in which a stencil takes its neighbours.
    const ALL: [Toward; 4] = [Toward::Left, Toward::Right, Toward::Up, Toward::Down];

    /// Its bit of a stencil.
    fn bit(self) -> u32 {
        match self {
            Toward::Left => LEFT,
            Toward::Right => RIGHT,
            Toward::Up => UP,
            Toward::Down => DOWN,
        }
    }

    /// The sample `distance` this way from `(x, y)` in a level of `size`; none outside it.
    fn step(self, (x, y): (u32, u32), distance: u32, size: (u32, u32)) -> Option<(u32, u32)> {
        match self {
            Toward::Left => x.checked_sub(distance).map(|x| (x, y)),
            Toward::Right => x
                .checked_add(distance)
                .filter(|x| *x < size.0)
                .map(|x| (x, y)),
            Toward::Up => y.checked_sub(distance).map(|y| (x, y)),
            Toward::Down => y
                .checked_add(distance)
                .filter(|y| *y < size.1)
                .map(|y| (x, y)),
        }
    }
}

/// A piece of the known samples of the finest level, those that are neighbours of one another
/// across or down: one of its samples, and the least and the greatest column and row of its
/// samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    sample: (u32, u32),
    least: (u32, u32),
    greatest: (u32, u32),
}

impl Piece {
    /// Whether it crosses a column or a row of the samples of a level whose samples lie `spacing`
    /// apart. It has a sample in every column and row between its least and its greatest, so it
    /// then has one on that column or row, which the boundaries of the level's samples find.
    fn crosses(self, spacing: u32) -> bool {
        self.greatest.0 / spacing * spacing >= self.least.0
            || self.greatest.1 / spacing * spacing >= self.least.1
    }
}

/// The finest level of a problem, of which the coarser levels are made: its size, and whether
/// each of its samples is known.
#[derive(Clone, Copy, Debug)]
struct Finest<'a> {
    width: u32,
    height: u32,
    known: &'a [u8],
}

impl Finest<'_> {
    /// Whether its sample `(x, y)` is known.
    fn is_known(self, (x, y): (u32, u32)) -> bool {
        self.known[y as usize * self.width as usize + x as usize] != 0
    }

    /// The stencils of its samples: an unknown one takes each neighbour that there is.
    fn stencils(self) -> Vec<Stencil> {
        let size = (self.width, self.height);
        let mut stencils = Vec::with_capacity(self.known.len());
        for row in 0..self.height {
            for column in 0..self.width {
                if self.is_known((column, row)) {
                    stencils.push(Stencil::FIXED);
                    continue;
                }
                let mut stencil = Stencil {
                    neighbours: 0,
                    diagonal: 0.0,
                };
                for toward in Toward::ALL {
                    if toward.step((column, row), 1, size).is_some() {
                        stencil.neighbours |= toward.bit();
                        stencil.diagonal += 1.0;
                    }
                }
                stencils.push(stencil);
            }
        }
        stencils
    }

    /// The stencil of sample `(column, row)` of `level`, a coarser one, and how many things hold
    /// it: it is known, holding once, where the sample of the finest level under it is; else each
    /// way it has a boundary, holding once, where the finest level has a known sample nearer than
    /// its neighbour, else it takes its neighbour where there is one.
    fn coarse_stencil(self, level: Level, (column, row): (u32, u32)) -> (Stencil, usize) {
        let spacing = level.spacing;
        let from = (column * spacing, row * spacing);
        if self.is_known(from) {
            return (Stencil::FIXED, 1);
        }
        let size = (level.width, level.height);
        let mut stencil = Stencil {
            neighbours: 0,
            diagonal: 0.0,
        };
        let mut boundaries = 0;
        for toward in Toward::ALL {
            if let Some(distance) = self.boundary(from, toward, spacing) {
                stencil.diagonal += nearness(spacing, distance);
                boundaries += 1;
            } else if toward.step((column, row), 1, size).is_some() {
                stencil.neighbours |= toward.bit();
                stencil.diagonal += 1.0;
            }
        }
        (stencil, boundaries)
    }

    /// How many of its samples from `from` toward `toward` its first known sample lies, within
    /// `spacing`; none where there is none so near, or where it ends first.
    fn boundary(self, from: (u32, u32), toward: Toward, spacing: u32) -> Option<u32> {
        let size = (self.width, self.height);
        for distance in 1..=spacing {
            if self.is_known(toward.step(from, distance, size)?) {
                return Some(distance);
            }
        }
        None
    }

    /// Its pieces of known samples.
    fn pieces(self) -> Vec<Piece> {
        let size = (self.width, self.height);
        let width = self.width as usize;
        let mut seen = vec![false; self.known.len()];
        let mut pieces = Vec::new();
        let mut stack = Vec::new();
        for row in 0..self.height {
            for column in 0..self.width {
                let start = row as usize * width + column as usize;
                if seen[start] || self.known[start] == 0 {
                    continue;
                }
                seen[start] = true;
                stack.push((column, row));
                let mut piece = Piece {
                    sample: (column, row),
                    least: (column, row),
                    greatest: (column, row),
                };
                while let Some(here) = stack.pop() {
                    piece.least = (piece.least.0.min(here.0), piece.least.1.min(here.1));
                    piece.greatest = (piece.greatest.0.max(here.0), piece.greatest.1.max(here.1));
                    for toward in Toward::ALL {
                        let Some(next) = toward.step(here, 1, size) else {
                            continue;
                        };
                        let at = next.1 as usize * width + next.0 as usize;
                        if !seen[at] && self.known[at] != 0 {
                            seen[at] = true;
                            stack.push(next);
                        }
                    }
                }
                pieces.push(piece);
            }
        }
        pieces
    }
}

/// How much a boundary `distance` samples of the finest level from a sample of a level whose
/// samples lie `spacing` apart weighs on its diagonal: the inverse of how far it lies toward the
/// neighbour.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a ratio of two spacings of 2^15 at most"
)]
fn nearness(spacing: u32, distance: u32) -> f32 {
    (f64::from(spacing) / f64::from(distance)) as f32
}

/// The samples of `level` that are known because a piece of known samples lies between its
/// columns and rows: for each piece that crosses none of them, the sample of the level nearest to
/// it.
fn pins(level: Level, pieces: &[Piece]) -> Vec<bool> {
    let mut pinned = vec![false; level.samples()];
    let half = level.spacing / 2;
    for piece in pieces.iter().filter(|piece| !piece.crosses(level.spacing)) {
        let column = (piece.sample.0.saturating_add(half) / level.spacing).min(level.width - 1);
        let row = (piece.sample.1.saturating_add(half) / level.spacing).min(level.height - 1);
        pinned[row as usize * level.width as usize + column as usize] = true;
    }
    pinned
}

/// The level after the last of `levels`, coarser than it, made of `finest` and its `pieces` of
/// known samples, with the stencils of its samples; none where the last is the coarsest: its long
/// side is [`LEAST`] or less, there are the most levels, or the next would have no sample to
/// sweep or nothing that holds its samples (no known sample and no boundary).
fn coarser(
    finest: Finest<'_>,
    levels: &[Level],
    pieces: &[Piece],
) -> Option<(Level, Vec<Stencil>)> {
    let fine = *levels.last()?;
    if fine.width.max(fine.height) <= LEAST || levels.len() >= MOST_LEVELS {
        return None;
    }
    let level = Level {
        width: fine.width.div_ceil(2),
        height: fine.height.div_ceil(2),
        at: fine.at + fine.samples(),
        spacing: fine.spacing * 2,
    };
    let pinned = pins(level, pieces);
    let mut stencils = Vec::with_capacity(level.samples());
    let (mut swept, mut held) = (0_usize, 0_usize);
    for row in 0..level.height {
        for column in 0..level.width {
            let index = row as usize * level.width as usize + column as usize;
            let (stencil, holds) = if pinned[index] {
                (Stencil::FIXED, 1)
            } else {
                finest.coarse_stencil(level, (column, row))
            };
            swept += usize::from(stencil.is_swept());
            held += holds;
            stencils.push(stencil);
        }
    }
    (swept > 0 && held > 0).then_some((level, stencils))
}

/// How many samples `problem` has, where its values and its known flags are one for each.
fn samples_of(problem: &Problem<'_>) -> Option<usize> {
    let samples = (problem.width as usize).checked_mul(problem.height as usize)?;
    (problem.values.len() == samples && problem.known.len() == samples).then_some(samples)
}

/// What the known samples along the row and the column of an unknown sample read of it: the sum
/// of the readings, each times its weight, and the sum of the weights.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Guess {
    sum: [f32; 4],
    weight: f32,
}

/// The samples of a row or a column of a problem: the first, how many samples of the problem
/// apart they lie, and how many there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line {
    first: usize,
    step: usize,
    count: usize,
}

/// What the known samples of `line` read of each of its unknown samples, added to its [`Guess`]:
/// of one between two known samples, their values read linearly between them, weighed by the
/// inverse of how far apart they lie; of one with a known sample on one side alone (the edge of
/// the problem coming first on the other), that sample's value, weighed by the inverse of twice
/// how far it lies.
#[allow(
    clippy::cast_precision_loss,
    reason = "places along a row or a column, of fewer than 2^24 samples"
)]
fn guess_line(problem: &Problem<'_>, line: Line, guesses: &mut [Guess]) {
    let index = |place: usize| line.first + place * line.step;
    let is_known = |place: usize| problem.known[index(place)] != 0;
    let value = |place: usize| problem.values[index(place)];
    let mut place = 0;
    while place < line.count {
        if is_known(place) {
            place += 1;
            continue;
        }
        let begin = place;
        while place < line.count && !is_known(place) {
            place += 1;
        }
        let before = begin.checked_sub(1);
        let after = (place < line.count).then_some(place);
        for unknown in begin..place {
            let reading = match (before, after) {
                (Some(left), Some(right)) => {
                    let span = (right - left) as f32;
                    let along = (unknown - left) as f32 / span;
                    let (from, to) = (value(left), value(right));
                    Some((plus(from, times(minus(to, from), along)), 1.0 / span))
                }
                (Some(side), None) => Some((value(side), 0.5 / (unknown - side) as f32)),
                (None, Some(side)) => Some((value(side), 0.5 / (side - unknown) as f32)),
                (None, None) => None,
            };
            if let Some((read, weight)) = reading {
                let guess = &mut guesses[index(unknown)];
                guess.sum = plus(guess.sum, times(read, weight));
                guess.weight += weight;
            }
        }
    }
}

/// The mean of the known values of `problem`; 0 where none is.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "a mean of floats of 32 bits, over fewer samples than 2^52"
)]
fn mean_known(problem: &Problem<'_>) -> [f32; 4] {
    let mut sum = [0.0_f64; 4];
    let mut count = 0_usize;
    for (value, known) in problem.values.iter().zip(problem.known) {
        if *known != 0 {
            for (total, channel) in sum.iter_mut().zip(value) {
                *total += f64::from(*channel);
            }
            count += 1;
        }
    }
    let count = count.max(1) as f64;
    sum.map(|total| (total / count) as f32)
}

/// The values of the finest level of `problem` that a solve begins at, `problem` being one whose
/// values and known flags are one for each of its samples: its known values as they are, and at
/// each unknown sample what its row and its column read of it ([`guess_line`]), or the mean of
/// the known values where neither has a known sample.
fn start(problem: &Problem<'_>) -> Vec<[f32; 4]> {
    let (width, height) = (problem.width as usize, problem.height as usize);
    let mut guesses = vec![Guess::default(); problem.known.len()];
    for row in 0..height {
        let line = Line {
            first: row * width,
            step: 1,
            count: width,
        };
        guess_line(problem, line, &mut guesses);
    }
    for column in 0..width {
        let line = Line {
            first: column,
            step: width,
            count: height,
        };
        guess_line(problem, line, &mut guesses);
    }
    let mean = mean_known(problem);
    problem
        .values
        .iter()
        .zip(problem.known)
        .zip(&guesses)
        .map(|((value, known), guess)| {
            if *known != 0 {
                *value
            } else if guess.weight > 0.0 {
                over(guess.sum, guess.weight)
            } else {
                mean
            }
        })
        .collect()
}

/// A problem made ready to solve: its levels, the stencil of every sample of each, and the values
/// of every level, those of the finest level the problem's but at its unknown samples, which begin
/// where [`start`] puts them, and those of the others 0.
#[derive(Clone, Debug, PartialEq)]
struct Pyramid {
    levels: Vec<Level>,
    stencils: Vec<Stencil>,
    values: Vec<[f32; 4]>,
}

impl Pyramid {
    /// The pyramid of `problem`; none where there is nothing to solve: its values or its known
    /// flags are not one for each of its samples, or none of its samples is unknown, or none
    /// known.
    fn of(problem: &Problem<'_>) -> Option<Pyramid> {
        let samples = samples_of(problem)?;
        let known = problem.known.iter().filter(|known| **known != 0).count();
        if known == 0 || known == samples {
            return None;
        }
        let finest = Finest {
            width: problem.width,
            height: problem.height,
            known: problem.known,
        };
        let mut levels = vec![Level {
            width: problem.width,
            height: problem.height,
            at: 0,
            spacing: 1,
        }];
        let mut stencils = finest.stencils();
        let pieces = finest.pieces();
        while let Some((level, made)) = coarser(finest, &levels, &pieces) {
            levels.push(level);
            stencils.extend(made);
        }
        let mut values = start(problem);
        values.resize(stencils.len(), [0.0; 4]);
        Some(Pyramid {
            levels,
            stencils,
            values,
        })
    }
}

/// A step of a solve, which the processor and the card take alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// A sweep of the unknown samples of a level: its red ones, then its black ones.
    Sweep(usize),
    /// The residuals of the level before this one made the right-hand sides of this one, and its
    /// values 0.
    Restrict(usize),
    /// The corrections of the level after this one added to the unknown samples of this one.
    Correct(usize),
}

/// The steps of `cycles` V-cycles over the `levels` levels of a problem.
fn schedule(levels: usize, cycles: u32) -> Vec<Step> {
    let coarsest = levels.saturating_sub(1);
    let mut steps = Vec::new();
    for _ in 0..cycles {
        for level in 0..coarsest {
            sweeps(&mut steps, level, PRE);
            steps.push(Step::Restrict(level + 1));
        }
        sweeps(&mut steps, coarsest, COARSEST);
        for level in (0..coarsest).rev() {
            steps.push(Step::Correct(level));
            sweeps(&mut steps, level, POST);
        }
    }
    steps
}

/// `count` sweeps of `level` after `steps`.
fn sweeps(steps: &mut Vec<Step>, level: usize, count: u32) {
    steps.extend(std::iter::repeat_n(Step::Sweep(level), count as usize));
}

/// The sum of the values of the neighbours that `stencil` takes, of the sample at `at` of a level
/// `width` samples wide, among `values`: left, right, up and down, as `poisson.wgsl` adds them.
fn gathered(values: &[[f32; 4]], at: usize, width: usize, stencil: Stencil) -> [f32; 4] {
    let mut sum = [0.0; 4];
    if (stencil.neighbours & LEFT) != 0 {
        sum = plus(sum, values[at - 1]);
    }
    if (stencil.neighbours & RIGHT) != 0 {
        sum = plus(sum, values[at + 1]);
    }
    if (stencil.neighbours & UP) != 0 {
        sum = plus(sum, values[at - width]);
    }
    if (stencil.neighbours & DOWN) != 0 {
        sum = plus(sum, values[at + width]);
    }
    sum
}

/// The places about `centre` along a row or a column of `size` samples, those that there are, with
/// their weights in full weighting: 2 at the centre, 1 on either side.
fn taps(centre: usize, size: usize) -> impl Iterator<Item = (usize, f32)> {
    let last = (centre + 1).min(size - 1);
    (centre.saturating_sub(1)..=last)
        .map(move |place| (place, if place == centre { 2.0 } else { 1.0 }))
}

/// The corrections of `coarse` at sample `(column, row)` of the level finer than it, read between
/// the coarse samples about it, as `poisson.wgsl` reads them: a sample of an even column (row) lies
/// on a coarse one, of an odd one halfway between two, the second held to the coarse level's edge.
fn coarse_at(values: &[[f32; 4]], coarse: Level, (column, row): (usize, usize)) -> [f32; 4] {
    let width = coarse.width as usize;
    let value = |x: usize, y: usize| values[coarse.at + y * width + x];
    let lower = (column / 2, row / 2);
    let upper = (
        column.div_ceil(2).min(width - 1),
        row.div_ceil(2).min(coarse.height as usize - 1),
    );
    let top = times(plus(value(lower.0, lower.1), value(upper.0, lower.1)), 0.5);
    let bottom = times(plus(value(lower.0, upper.1), value(upper.0, upper.1)), 0.5);
    times(plus(top, bottom), 0.5)
}

/// The sum of two values, channel by channel.
fn plus(left: [f32; 4], right: [f32; 4]) -> [f32; 4] {
    [
        left[0] + right[0],
        left[1] + right[1],
        left[2] + right[2],
        left[3] + right[3],
    ]
}

/// `left` less `right`, channel by channel.
fn minus(left: [f32; 4], right: [f32; 4]) -> [f32; 4] {
    [
        left[0] - right[0],
        left[1] - right[1],
        left[2] - right[2],
        left[3] - right[3],
    ]
}

/// A value times `factor`.
fn times(value: [f32; 4], factor: f32) -> [f32; 4] {
    value.map(|channel| channel * factor)
}

/// A value over `divisor`.
fn over(value: [f32; 4], divisor: f32) -> [f32; 4] {
    value.map(|channel| channel / divisor)
}

/// Where the right-hand sides of level `level` of `levels` begin among those of every level but
/// the finest; none for the finest, which has none.
fn sides_of(levels: &[Level], level: usize) -> Option<usize> {
    let first = levels.first().copied().map_or(0, Level::samples);
    (level > 0).then(|| levels[level].at - first)
}

/// The unknown samples of `level`, red (their column and row add up to an even number) then black:
/// their places in the level.
fn coloured(level: Level, stencils: &[Stencil]) -> [Vec<usize>; 2] {
    let mut colours = [Vec::new(), Vec::new()];
    let width = level.width as usize;
    for row in 0..level.height as usize {
        for column in 0..width {
            let index = row * width + column;
            if !stencils[level.at + index].is_known() {
                colours[(row + column) % 2].push(index);
            }
        }
    }
    colours
}

/// A level as the level after it reads it: its stencils and values among those of every level,
/// and its right-hand sides (none for the finest).
#[derive(Clone, Copy)]
struct View<'a> {
    level: Level,
    stencils: &'a [Stencil],
    values: &'a [[f32; 4]],
    sides: Option<&'a [[f32; 4]]>,
}

impl View<'_> {
    /// The residual of its sample `(column, row)`, as `poisson.wgsl` makes it: its right-hand side,
    /// and the sum of the neighbours that its stencil takes less its own value times its diagonal;
    /// 0 where it is known.
    fn residual(self, column: usize, row: usize) -> [f32; 4] {
        let width = self.level.width as usize;
        let index = row * width + column;
        let at = self.level.at + index;
        let stencil = self.stencils[at];
        if stencil.is_known() {
            return [0.0; 4];
        }
        let left = minus(
            gathered(self.values, at, width, stencil),
            times(self.values[at], stencil.diagonal),
        );
        self.sides.map_or(left, |sides| plus(left, sides[index]))
    }

    /// The right-hand side of sample `(column, row)` of the level after it: its residuals about
    /// the sample under that one, by full weighting, times 4.
    fn restricted(self, (column, row): (usize, usize)) -> [f32; 4] {
        let (width, height) = (self.level.width as usize, self.level.height as usize);
        let mut sum = [0.0; 4];
        for (y, down) in taps(row * 2, height) {
            for (x, across) in taps(column * 2, width) {
                sum = plus(sum, times(self.residual(x, y), across * down));
            }
        }
        times(sum, 0.25)
    }
}

/// What the processor solves a problem in.
struct Solver {
    levels: Vec<Level>,
    stencils: Vec<Stencil>,
    values: Vec<[f32; 4]>,
    /// The right-hand sides of every level but the finest, the second's first.
    sides: Vec<[f32; 4]>,
    /// The unknown samples of each level, red then black.
    colours: Vec<[Vec<usize>; 2]>,
}

impl Solver {
    fn new(pyramid: Pyramid) -> Solver {
        let Pyramid {
            levels,
            stencils,
            values,
        } = pyramid;
        let first = levels.first().copied().map_or(0, Level::samples);
        let sides = vec![[0.0; 4]; values.len() - first];
        let colours = levels
            .iter()
            .map(|level| coloured(*level, &stencils))
            .collect();
        Solver {
            levels,
            stencils,
            values,
            sides,
            colours,
        }
    }

    /// Take `step`.
    fn take(&mut self, step: Step) {
        match step {
            Step::Sweep(level) => {
                self.relax(level, 0);
                self.relax(level, 1);
            }
            Step::Restrict(level) => self.restrict(level),
            Step::Correct(level) => self.correct(level),
        }
    }

    /// A sweep of the unknown samples of `level` of `colour` (0 red, 1 black): each made the sum of
    /// the neighbours that its stencil takes and of its right-hand side, over its diagonal; as
    /// `sweep` of `poisson.wgsl` makes it.
    fn relax(&mut self, level: usize, colour: usize) {
        let Solver {
            levels,
            stencils,
            values,
            sides,
            colours,
        } = self;
        let shape = levels[level];
        let width = shape.width as usize;
        let begin = sides_of(levels, level);
        for &index in &colours[level][colour] {
            let at = shape.at + index;
            let stencil = stencils[at];
            if stencil.diagonal <= 0.0 {
                continue;
            }
            let mut sum = gathered(values, at, width, stencil);
            if let Some(begin) = begin {
                sum = plus(sum, sides[begin + index]);
            }
            values[at] = over(sum, stencil.diagonal);
        }
    }

    /// The residuals of the level before `level` made the right-hand sides of `level`, by full
    /// weighting times 4, and its values 0; as `restrict_main` of `poisson.wgsl` makes them.
    fn restrict(&mut self, level: usize) {
        let Solver {
            levels,
            stencils,
            values,
            sides,
            colours,
        } = self;
        let (fine, coarse) = (levels[level - 1], levels[level]);
        values[coarse.at..coarse.at + coarse.samples()].fill([0.0; 4]);
        let first = levels[0].samples();
        let (before, after) = sides.split_at_mut(coarse.at - first);
        let own = &mut after[..coarse.samples()];
        own.fill([0.0; 4]);
        let view = View {
            level: fine,
            stencils,
            values,
            sides: sides_of(levels, level - 1).map(|begin| &before[begin..begin + fine.samples()]),
        };
        let width = coarse.width as usize;
        for &index in colours[level].iter().flatten() {
            own[index] = view.restricted((index % width, index / width));
        }
    }

    /// The corrections of the level after `level` added to the unknown samples of `level`; as
    /// `correct_main` of `poisson.wgsl` adds them.
    fn correct(&mut self, level: usize) {
        let Solver {
            levels,
            values,
            colours,
            ..
        } = self;
        let (fine, coarse) = (levels[level], levels[level + 1]);
        let width = fine.width as usize;
        for &index in colours[level].iter().flatten() {
            let between = coarse_at(values, coarse, (index % width, index / width));
            let at = fine.at + index;
            values[at] = plus(values[at], between);
        }
    }

    /// The values of the finest level.
    fn finest(mut self) -> Vec<[f32; 4]> {
        let first = self.levels.first().copied().map_or(0, Level::samples);
        self.values.truncate(first);
        self.values
    }
}

/// The pipelines of the passes on a card, and what binds what they read and write.
#[derive(Debug)]
struct Pipelines {
    layout: wgpu::BindGroupLayout,
    /// The passes of [`ENTRIES`], in their order.
    passes: [wgpu::ComputePipeline; 4],
    /// The bytes of a slot of the uniform of a level: those of `Params`, up to the alignment of
    /// an offset of a uniform.
    slot: u32,
}

impl Pipelines {
    /// The pipelines of the passes on `gpu`, made side by side, each on a thread of its own: FXC
    /// takes a while over each.
    ///
    /// # Errors
    /// The shader or a pipeline cannot be made, as where the card does not take it.
    fn new(gpu: &Gpu) -> Result<Pipelines, String> {
        let device = gpu.device();
        let layout = layout(device);
        let module = module(device)?;
        let (shader, bindings) = (&module, &layout);
        let made = std::thread::scope(|scope| {
            let making =
                ENTRIES.map(|entry| scope.spawn(move || pipeline(device, shader, bindings, entry)));
            making.map(|made| {
                made.join()
                    .unwrap_or_else(|_| Err("a pipeline of the Poisson pass panicked".to_owned()))
            })
        });
        let [red, black, restrict, correct] = made;
        let alignment = device.limits().min_uniform_buffer_offset_alignment;
        let slot = u32::try_from(PARAMS_SIZE)
            .unwrap_or(256)
            .next_multiple_of(alignment);
        Ok(Pipelines {
            passes: [red?, black?, restrict?, correct?],
            layout,
            slot,
        })
    }

    /// The values of the finest level of `pyramid` once `steps` are taken on `gpu`, the card that
    /// the pipelines were made on: the values and the stencils written to it, the steps run, the
    /// values of the finest level read back.
    ///
    /// # Errors
    /// As [`PoissonPass::harmonic`].
    fn solve(
        &self,
        gpu: &Gpu,
        pyramid: &Pyramid,
        steps: &[Step],
    ) -> Result<Vec<[f32; 4]>, ComposeError> {
        let device = gpu.device();
        let sizes = Sizes::of(pyramid, self.slot);
        if let Some(why) = sizes.beyond(&device.limits(), &pyramid.levels) {
            return Err(ComposeError::Target(why));
        }
        let words = uniforms(&pyramid.levels, self.slot as usize).ok_or_else(|| {
            ComposeError::Target("the samples of the problem are more than the card counts".into())
        })?;
        let first = pyramid.levels.first().copied().map_or(0, Level::samples);
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let buffers = Buffers::new(device, sizes);
        write_in_parts(gpu, &buffers.values, &pyramid.values[..first], value_bytes);
        write_in_parts(gpu, &buffers.stencils, &pyramid.stencils, stencil_bytes);
        gpu.queue().write_buffer(&buffers.params, 0, &words);
        let bound = bind(device, &self.layout, &buffers);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("columbina poisson"),
        });
        self.encode(&mut encoder, &bound, &pyramid.levels, steps);
        encoder.copy_buffer_to_buffer(&buffers.values, 0, &buffers.read, 0, sizes.finest);
        gpu.queue().submit([encoder.finish()]);
        let invalid = pollster::block_on(validation.pop());
        let short = pollster::block_on(memory.pop());
        if let Some(error) = invalid.or(short) {
            return Err(ComposeError::Target(format!(
                "the card cannot solve the problem: {error}"
            )));
        }
        wait_mapped(gpu, &[&buffers.read])?;
        let mapped = buffers
            .read
            .slice(..)
            .get_mapped_range()
            .map_err(|error| ComposeError::Read(error.to_string()))?;
        let values = floats_of(&mapped);
        drop(mapped);
        buffers.read.unmap();
        Ok(values)
    }

    /// The passes of `steps` over `levels`, binding what `bound` binds, into `encoder`: one
    /// compute pass, a dispatch for each pass of each step over the level that it is of, the
    /// uniform of that level bound at its offset.
    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        bound: &wgpu::BindGroup,
        levels: &[Level],
        steps: &[Step],
    ) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("columbina poisson"),
            timestamp_writes: None,
        });
        for step in steps {
            let (level, passes) = passes_of(*step);
            let size = levels[level];
            let offset = u32::try_from(level).map_or(0, |level| self.slot * level);
            pass.set_bind_group(0, bound, &[offset]);
            for &each in passes {
                pass.set_pipeline(&self.passes[each]);
                pass.dispatch_workgroups(groups(size.width), groups(size.height), 1);
            }
        }
    }
}

/// The passes that `step` runs, by their places among [`ENTRIES`], and the level that they run
/// over: the uniform of that level says which levels they read beside it.
fn passes_of(step: Step) -> (usize, &'static [usize]) {
    match step {
        Step::Sweep(level) => (level, &[RED, BLACK]),
        Step::Restrict(level) => (level, &[RESTRICT]),
        Step::Correct(level) => (level, &[CORRECT]),
    }
}

/// The groups of a pass over `count` invocations across or down.
fn groups(count: u32) -> u32 {
    count.div_ceil(GROUP).max(1)
}

/// The bytes of the buffers that the card solves a pyramid in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sizes {
    /// The values of every level.
    values: u64,
    /// The right-hand sides of every level but the finest; of one sample where there is none, as
    /// what is bound holds one at least.
    sides: u64,
    stencils: u64,
    /// The values of the finest level, which are read back.
    finest: u64,
    /// The uniforms of the levels, a slot each.
    params: u64,
}

impl Sizes {
    /// Those of `pyramid`, the uniform of a level taking a slot of `slot` bytes.
    fn of(pyramid: &Pyramid, slot: u32) -> Sizes {
        let all = pyramid.stencils.len() as u64;
        let first = pyramid.levels.first().copied().map_or(0, Level::samples) as u64;
        Sizes {
            values: all.saturating_mul(16),
            sides: all.saturating_sub(first).max(1).saturating_mul(16),
            stencils: all.saturating_mul(8),
            finest: first.saturating_mul(16),
            params: u64::from(slot).saturating_mul(pyramid.levels.len() as u64),
        }
    }

    /// Why a card whose limits are `limits` cannot solve a pyramid of `levels` in them: a buffer
    /// larger than it holds or binds at once, or a level wider or taller than its dispatches
    /// reach; none where it can.
    fn beyond(self, limits: &wgpu::Limits, levels: &[Level]) -> Option<String> {
        let most = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let largest = self.values.max(self.sides).max(self.stencils);
        if largest > most {
            return Some(format!(
                "a buffer of {largest} bytes is more than the card binds at once ({most})"
            ));
        }
        let finest = levels.first()?;
        let reach = limits.max_compute_workgroups_per_dimension;
        (groups(finest.width).max(groups(finest.height)) > reach).then(|| {
            format!(
                "a level of {}×{} samples is more than a dispatch of the card reaches",
                finest.width, finest.height
            )
        })
    }
}

/// The buffers that the card solves a pyramid in.
struct Buffers {
    /// The values of every level, which the passes read and write.
    values: wgpu::Buffer,
    /// The right-hand sides of every level but the finest.
    sides: wgpu::Buffer,
    /// The stencils of every sample of every level.
    stencils: wgpu::Buffer,
    /// The uniforms of the levels.
    params: wgpu::Buffer,
    /// What the values of the finest level are copied into to be read back.
    read: wgpu::Buffer,
}

impl Buffers {
    /// Buffers of `sizes` on `device`.
    fn new(device: &wgpu::Device, sizes: Sizes) -> Buffers {
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let storage = wgpu::BufferUsages::STORAGE;
        let written = wgpu::BufferUsages::COPY_DST;
        Buffers {
            values: buffer(
                "columbina poisson values",
                sizes.values,
                storage | written | wgpu::BufferUsages::COPY_SRC,
            ),
            sides: buffer("columbina poisson sides", sizes.sides, storage),
            stencils: buffer(
                "columbina poisson stencils",
                sizes.stencils,
                storage | written,
            ),
            params: buffer(
                "columbina poisson levels",
                sizes.params,
                wgpu::BufferUsages::UNIFORM | written,
            ),
            read: buffer(
                "columbina poisson read",
                sizes.finest,
                wgpu::BufferUsages::MAP_READ | written,
            ),
        }
    }
}

/// What binds what every pass reads and writes, as `poisson.wgsl` binds it: the uniform of its
/// level, at the offset of the level's slot; the values and the right-hand sides of every level,
/// which it reads and writes; and their stencils, which it reads.
fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    };
    let storage = |read_only: bool| wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    let uniform = wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: true,
        min_binding_size: wgpu::BufferSize::new(PARAMS_SIZE),
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("columbina poisson"),
        entries: &[
            entry(0, uniform),
            entry(1, storage(false)),
            entry(2, storage(false)),
            entry(3, storage(true)),
        ],
    })
}

/// What binds `buffers` as [`layout`] lays them out.
fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffers: &Buffers,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("columbina poisson"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffers.params,
                    offset: 0,
                    size: wgpu::BufferSize::new(PARAMS_SIZE),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: buffers.values.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: buffers.sides.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: buffers.stencils.as_entire_binding(),
            },
        ],
    })
}

/// The module of the shader, its errors of validation caught.
fn module(device: &wgpu::Device) -> Result<wgpu::ShaderModule, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("columbina poisson"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    match pollster::block_on(scope.pop()) {
        Some(error) => Err(format!("the shader of the Poisson pass: {error}")),
        None => Ok(module),
    }
}

/// The pipeline of the pass `entry` of `module`, binding what `layout` lays out: made on the
/// thread that calls it, its errors of validation caught in a scope of that thread.
fn pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::BindGroupLayout,
    entry: &str,
) -> Result<wgpu::ComputePipeline, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("columbina poisson"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let made = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: Some(&pipeline_layout),
        module,
        entry_point: Some(entry),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    match pollster::block_on(scope.pop()) {
        Some(error) => Err(format!("the pass {entry} of the Poisson pass: {error}")),
        None => Ok(made),
    }
}

/// The words of `level` in its uniform, or in that of a level beside it: its width and height,
/// where its samples begin among those of every level, and where its right-hand sides begin among
/// those of every level but the finest, which has `first` samples (0 for the finest itself); none
/// where a place does not fit in 32 bits.
fn level_words(level: Level, first: usize) -> Option<[u32; 4]> {
    Some([
        level.width,
        level.height,
        u32::try_from(level.at).ok()?,
        u32::try_from(level.at.saturating_sub(first)).ok()?,
    ])
}

/// The uniforms of `levels`, a slot of `slot` bytes each, as `Params` of `poisson.wgsl` lays them
/// out: the words of each level, of the level coarser than it and of the one finer than it
/// (nothing where there is none), then whether it and the finer one have right-hand sides; none
/// where a place does not fit in 32 bits.
fn uniforms(levels: &[Level], slot: usize) -> Option<Vec<u8>> {
    let first = levels.first()?.samples();
    let words =
        |level: Option<&Level>| level.map_or(Some([0; 4]), |level| level_words(*level, first));
    let mut bytes = vec![0_u8; slot * levels.len()];
    for (index, room) in bytes.chunks_mut(slot).enumerate() {
        let finer = index.checked_sub(1).and_then(|at| levels.get(at));
        let all = [
            words(levels.get(index))?,
            words(levels.get(index + 1))?,
            words(finer)?,
            [u32::from(index > 0), u32::from(index > 1), 0, 0],
        ];
        for (word, at) in all.iter().flatten().zip(room.chunks_mut(4)) {
            at.copy_from_slice(&word.to_le_bytes());
        }
    }
    Some(bytes)
}

/// The bytes of `values` as the card holds them: four floats each, little end first.
fn value_bytes(values: &[[f32; 4]]) -> Vec<u8> {
    values
        .iter()
        .flatten()
        .flat_map(|channel| channel.to_le_bytes())
        .collect()
}

/// The bytes of `stencils` as `Stencil` of `poisson.wgsl` lays them out: its neighbours, then its
/// diagonal, little end first.
fn stencil_bytes(stencils: &[Stencil]) -> Vec<u8> {
    stencils
        .iter()
        .flat_map(|stencil| {
            let mut bytes = [0_u8; 8];
            bytes[..4].copy_from_slice(&stencil.neighbours.to_le_bytes());
            bytes[4..].copy_from_slice(&stencil.diagonal.to_le_bytes());
            bytes
        })
        .collect()
}

/// The values that `bytes` hold, as [`value_bytes`] lays them out.
fn floats_of(bytes: &[u8]) -> Vec<[f32; 4]> {
    bytes
        .as_chunks::<16>()
        .0
        .iter()
        .map(|sample| {
            let words = sample.as_chunks::<4>().0;
            [0, 1, 2, 3].map(|channel| f32::from_le_bytes(words[channel]))
        })
        .collect()
}

/// Write `items` into `buffer` from its start, [`WRITTEN`] of them at a time, each part made
/// bytes by `bytes`: before the commands that are next given to the card.
fn write_in_parts<T>(gpu: &Gpu, buffer: &wgpu::Buffer, items: &[T], bytes: fn(&[T]) -> Vec<u8>) {
    let mut offset = 0_u64;
    for part in items.chunks(WRITTEN) {
        let written = bytes(part);
        gpu.queue().write_buffer(buffer, offset, &written);
        offset += written.len() as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---------------------------------------------------------------------------------------------
    // The bounds of these tests. Those marked BRIEF are the ones that the brief of the pass names.
    // Those marked MEASURED were guesses until the first run of the tests (2026-11-28; those of
    // the card on a card through DX12), which gave what each says; each is kept, or set from what
    // it gave with a margin where the guess was too loose to tell a solve that converges from one
    // that does not.
    // ---------------------------------------------------------------------------------------------

    /// How far a linear function filled into a hole may be from itself after `CYCLES`. BRIEF (the
    /// first run: 1.8e-7).
    const LINEAR: f32 = 1e-4;

    /// How far a linear function may begin from itself at the unknown samples of a ring, whose
    /// rows and columns all meet known samples on both sides: the rounding of floats. MEASURED
    /// (1.2e-7), kept.
    const BEGUN: f32 = 1e-5;

    /// How far a hole whose boundary is of one colour may be from that colour after `CYCLES`.
    /// MEASURED (0, to the bit), kept for the rounding of floats.
    const ONE_COLOUR: f32 = 1e-5;

    /// What each of the first four cycles leaves of the error at most. MEASURED (0.036, 0.076,
    /// 0.091 and 0.091), kept.
    const EACH_CYCLE: f32 = 0.5;

    /// What `CYCLES` leave of the error at most. MEASURED (3.8e-7: 1.8e-7 of 0.47, the rounding of
    /// floats), set at some twenty-five times that; the guess was 1e-2.
    const AFTER_CYCLES: f32 = 1e-5;

    /// What `CYCLES` leave of the error at most where lone known samples hold the unknown ones,
    /// and how far beyond the known values the solved ones may lie. MEASURED (7.7e-6, and none
    /// beyond): the first set at some thirteen times that (the guess was 0.1), the second kept.
    const LONE: f32 = 1e-4;
    const BEYOND: f32 = 1e-4;

    /// How far the card's values may be from the processor's after `CYCLES`. BRIEF (the first
    /// run: 1.7e-6 on the problem of seven levels, 0 on the one of one level).
    const CARD: f32 = 1e-3;

    /// How far the unknown samples of the problem that the card solves must move from where they
    /// begin, for the test to say that the card did solve something. MEASURED (0.65), kept.
    const MOVED: f32 = 1e-3;

    /// A number from 0 to 1, the same for each `seed`: a hash of it.
    fn noise(seed: u32) -> f32 {
        let mut bits = seed.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
        bits ^= bits >> 15;
        bits = bits.wrapping_mul(0x2C1B_3C6D);
        bits ^= bits >> 12;
        bits = bits.wrapping_mul(0x297A_2D39);
        bits ^= bits >> 15;
        f32::from_bits(0x3F80_0000 | (bits >> 9)) - 1.0
    }

    /// A linear function of the place of a sample, another in each channel.
    fn linear(column: u16, row: u16) -> [f32; 4] {
        let (x, y) = (f32::from(column), f32::from(row));
        [
            0.1 + 0.004 * x - 0.003 * y,
            0.3 + 0.005 * x - 0.0025 * y,
            0.5 + 0.006 * x - 0.002 * y,
            0.7 + 0.007 * x - 0.0015 * y,
        ]
    }

    /// The values and known flags of a problem of `width` × `height` samples whose unknown samples
    /// are those of `hole`, the others of `value`; `unknown` is given to the unknown ones.
    fn made(
        width: u16,
        height: u16,
        hole: &dyn Fn(u16, u16) -> bool,
        value: &dyn Fn(u16, u16) -> [f32; 4],
        unknown: [f32; 4],
    ) -> (Vec<[f32; 4]>, Vec<u8>) {
        let mut values = Vec::new();
        let mut known = Vec::new();
        for row in 0..height {
            for column in 0..width {
                let inside = hole(column, row);
                known.push(u8::from(!inside));
                values.push(if inside { unknown } else { value(column, row) });
            }
        }
        (values, known)
    }

    /// Whether `(column, row)` lies within `radius` of `(x, y)`.
    fn in_disc(column: u16, row: u16, (x, y): (f32, f32), radius: f32) -> bool {
        (f32::from(column) - x).hypot(f32::from(row) - y) < radius
    }

    /// The farthest that `found` is from `wanted` at the unknown samples of `known`, in any
    /// channel.
    fn farthest(found: &[[f32; 4]], wanted: &[[f32; 4]], known: &[u8]) -> f32 {
        found
            .iter()
            .zip(wanted)
            .zip(known)
            .filter(|(_, known)| **known == 0)
            .flat_map(|((found, wanted), _)| {
                found
                    .iter()
                    .zip(wanted)
                    .map(|(found, wanted)| (found - wanted).abs())
            })
            .fold(0.0, f32::max)
    }

    /// The farthest that two solves of a problem are apart, in any channel of any sample.
    fn apart(one: &[[f32; 4]], other: &[[f32; 4]]) -> f32 {
        one.iter()
            .zip(other)
            .flat_map(|(one, other)| one.iter().zip(other).map(|(a, b)| (a - b).abs()))
            .fold(0.0, f32::max)
    }

    /// The sizes of the levels of `pyramid`.
    fn sizes(pyramid: &Pyramid) -> Vec<(u32, u32)> {
        pyramid
            .levels
            .iter()
            .map(|level| (level.width, level.height))
            .collect()
    }

    #[test]
    fn a_linear_function_is_harmonic_and_is_filled_into_a_hole_as_it_is() {
        // What the unknown samples are given is never read.
        let hole = |column, row| in_disc(column, row, (32.0, 30.0), 18.0);
        let (values, known) = made(64, 64, &hole, &linear, [f32::NAN; 4]);
        let problem = Problem {
            width: 64,
            height: 64,
            values: &values,
            known: &known,
        };
        let solved = harmonic_cpu(&problem, CYCLES);
        assert_eq!(solved.len(), values.len());
        for row in 0..64_u16 {
            for column in 0..64_u16 {
                let at = usize::from(row) * 64 + usize::from(column);
                if known[at] == 0 {
                    let expected = linear(column, row);
                    for (found, wanted) in solved[at].iter().zip(expected) {
                        assert!(
                            (found - wanted).abs() < LINEAR,
                            "({column}, {row}): {found} and {wanted}"
                        );
                    }
                } else {
                    assert_eq!(solved[at].map(f32::to_bits), values[at].map(f32::to_bits));
                }
            }
        }
    }

    #[test]
    fn an_unknown_sample_begins_where_the_known_ones_of_its_row_and_its_column_put_it() {
        // A ring about a known disc: every unknown sample has known ones on both sides along its
        // row and its column, so a linear function begins as it is.
        let ring = |column: u16, row: u16| {
            let distance = (f32::from(column) - 20.0).hypot(f32::from(row) - 18.0);
            (5.0..11.0).contains(&distance)
        };
        let (values, known) = made(40, 36, &ring, &linear, [f32::NAN; 4]);
        let problem = Problem {
            width: 40,
            height: 36,
            values: &values,
            known: &known,
        };
        let begun = start(&problem);
        for row in 0..36_u16 {
            for column in 0..40_u16 {
                let at = usize::from(row) * 40 + usize::from(column);
                for (found, wanted) in begun[at].iter().zip(linear(column, row)) {
                    assert!(
                        (found - wanted).abs() < BEGUN,
                        "({column}, {row}): {found} and {wanted}"
                    );
                }
            }
        }
        // Two known corners of three by three: where the edge comes first, the one known sample
        // that a row or a column has is read as it is; where neither has one, the mean of the
        // known values. What the unknown samples are given is never read.
        let values = [0.0_f32, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0, 1.0].map(|value| [value; 4]);
        let known = [1_u8, 0, 0, 0, 0, 0, 0, 0, 1];
        let corners = Problem {
            width: 3,
            height: 3,
            values: &values,
            known: &known,
        };
        assert_eq!(
            start(&corners),
            [0.0_f32, 0.0, 0.5, 0.0, 0.5, 1.0, 0.5, 1.0, 1.0].map(|value| [value; 4])
        );
    }

    #[test]
    fn a_hole_whose_boundary_is_of_one_colour_fills_with_that_colour() {
        let colour = [0.25, 0.5, 0.75, 1.0];
        // A disc, and a band that runs to the right edge of the problem, which reflects.
        let hole = |column: u16, row: u16| {
            in_disc(column, row, (14.0, 18.0), 10.0) || ((25..34).contains(&row) && column >= 20)
        };
        let (values, known) = made(48, 40, &hole, &|_, _| colour, [-7.0; 4]);
        let problem = Problem {
            width: 48,
            height: 40,
            values: &values,
            known: &known,
        };
        for value in harmonic_cpu(&problem, CYCLES) {
            for (found, wanted) in value.iter().zip(colour) {
                assert!((found - wanted).abs() < ONE_COLOUR, "{value:?}");
            }
        }
    }

    /// The values and known flags of an irregular problem of 96 × 80 samples: two discs, a wavy
    /// band and a part of the left edge unknown, the known samples noise in each channel.
    fn irregular() -> (Vec<[f32; 4]>, Vec<u8>) {
        let hole = |column: u16, row: u16| {
            let (x, y) = (f32::from(column), f32::from(row));
            in_disc(column, row, (30.0, 36.0), 17.0)
                || in_disc(column, row, (70.0, 28.0), 12.0)
                || (y - (60.0 + 6.0 * (x / 9.0).sin())).abs() < 4.0
                || (column < 10 && (20..45).contains(&row))
        };
        let value = |column: u16, row: u16| {
            let seed = (u32::from(row) * 96 + u32::from(column)) * 4;
            [0, 1, 2, 3].map(|channel| noise(seed + channel))
        };
        made(96, 80, &hole, &value, [3.0; 4])
    }

    #[test]
    fn each_cycle_brings_the_unknown_samples_nearer_to_harmonic() {
        let (values, known) = irregular();
        let problem = Problem {
            width: 96,
            height: 80,
            values: &values,
            known: &known,
        };
        let harmonic = harmonic_cpu(&problem, 40);
        let errors: Vec<f32> = (0..=CYCLES)
            .map(|cycles| farthest(&harmonic_cpu(&problem, cycles), &harmonic, &known))
            .collect();
        for pair in errors.windows(2).take(4) {
            assert!(pair[1] < pair[0] * EACH_CYCLE, "{errors:?}");
        }
        assert!(
            errors[CYCLES as usize] < errors[0] * AFTER_CYCLES,
            "{errors:?}"
        );
    }

    #[test]
    fn lone_known_samples_hold_the_unknown_ones_about_them_on_every_level() {
        // One known sample in every six by five, none a neighbour of another: each lies between
        // the columns and rows of some coarse level, where it is pinned to the nearest sample.
        let lone = |column: u16, row: u16| column % 6 == 2 && row % 5 == 3;
        let value = |column: u16, row: u16| [noise(u32::from(row) * 40 + u32::from(column)); 4];
        let (values, known) = made(40, 36, &|column, row| !lone(column, row), &value, [0.0; 4]);
        let problem = Problem {
            width: 40,
            height: 36,
            values: &values,
            known: &known,
        };
        let harmonic = harmonic_cpu(&problem, 80);
        let first = farthest(&harmonic_cpu(&problem, 0), &harmonic, &known);
        let solved = harmonic_cpu(&problem, CYCLES);
        assert!(farthest(&solved, &harmonic, &known) < first * LONE);
        // A harmonic function lies within the values of its boundary.
        let (least, most) = values
            .iter()
            .zip(&known)
            .filter(|(_, known)| **known != 0)
            .fold((f32::MAX, f32::MIN), |(least, most), (value, _)| {
                (least.min(value[0]), most.max(value[0]))
            });
        for value in &solved {
            assert!(
                ((least - BEYOND)..=(most + BEYOND)).contains(&value[0]),
                "{value:?} beyond {least} to {most}"
            );
        }
    }

    #[test]
    fn a_problem_with_nothing_unknown_or_nothing_known_or_not_of_its_size_is_given_back_as_it_is() {
        let values = vec![[0.5, 0.25, 0.125, 1.0]; 12];
        for known in [vec![1_u8; 12], vec![0_u8; 12]] {
            let problem = Problem {
                width: 4,
                height: 3,
                values: &values,
                known: &known,
            };
            assert_eq!(harmonic_cpu(&problem, CYCLES), values);
        }
        let short = Problem {
            width: 4,
            height: 3,
            values: &values[..11],
            known: &[0; 11],
        };
        assert_eq!(harmonic_cpu(&short, CYCLES), values[..11]);
    }

    #[test]
    fn the_levels_of_a_problem_halve_until_two_samples_or_none_to_sweep_is_left() {
        // All but a margin of one sample unknown: every level down to 2 × 2.
        let inner = |column: u16, row: u16| column > 0 && row > 0 && column < 255 && row < 199;
        let (values, known) = made(256, 200, &inner, &|_, _| [0.5; 4], [0.0; 4]);
        let problem = Problem {
            width: 256,
            height: 200,
            values: &values,
            known: &known,
        };
        let pyramid = Pyramid::of(&problem).expect("something to solve");
        assert_eq!(
            sizes(&pyramid),
            [
                (256, 200),
                (128, 100),
                (64, 50),
                (32, 25),
                (16, 13),
                (8, 7),
                (4, 4),
                (2, 2)
            ]
        );
        for pair in pyramid.levels.windows(2) {
            assert_eq!(pair[1].at, pair[0].at + pair[0].samples());
            assert_eq!(pair[1].spacing, pair[0].spacing * 2);
        }
        assert_eq!(pyramid.stencils.len(), pyramid.values.len());
        assert_eq!(pyramid.values.len(), pyramid.levels[7].at + 4);
        // One unknown sample at an odd place lies under no sample of a coarser level.
        let lone = |column: u16, row: u16| column == 5 && row == 5;
        let (values, known) = made(16, 16, &lone, &|_, _| [0.5; 4], [0.0; 4]);
        let problem = Problem {
            width: 16,
            height: 16,
            values: &values,
            known: &known,
        };
        let pyramid = Pyramid::of(&problem).expect("something to solve");
        assert_eq!(sizes(&pyramid), [(16, 16)]);
    }

    #[test]
    fn a_known_sample_between_a_coarse_sample_and_its_neighbour_is_a_boundary_as_near_as_it_lies() {
        // Columns 1 to 4 unknown, 0 and 5 to 8 known.
        let hole = |column: u16, _| (1..5).contains(&column);
        let (values, known) = made(9, 3, &hole, &|_, _| [1.0; 4], [0.0; 4]);
        let problem = Problem {
            width: 9,
            height: 3,
            values: &values,
            known: &known,
        };
        let pyramid = Pyramid::of(&problem).expect("something to solve");
        assert_eq!(sizes(&pyramid), [(9, 3), (5, 2), (3, 1)]);
        let second = pyramid.levels[1];
        let stencil = |column: usize, row: usize| pyramid.stencils[second.at + row * 5 + column];
        // Over column 4, the known column 5 is halfway to the right neighbour; above, the level
        // ends, and the edge reflects.
        let halfway = Stencil {
            neighbours: LEFT | DOWN,
            diagonal: 4.0,
        };
        assert_eq!(stencil(2, 0), halfway);
        // Over column 2, the known column 0 is where the left neighbour is.
        let whole = Stencil {
            neighbours: RIGHT | DOWN,
            diagonal: 3.0,
        };
        assert_eq!(stencil(1, 0), whole);
        let lower = Stencil {
            neighbours: LEFT | UP,
            diagonal: 4.0,
        };
        assert_eq!(stencil(2, 1), lower);
        assert_eq!(stencil(0, 0), Stencil::FIXED);
        assert_eq!(stencil(3, 0), Stencil::FIXED);
        // On the third, over column 4, a quarter of the way to the right and all of it to the
        // left, and nothing up or down.
        let third = pyramid.levels[2];
        let quarter = Stencil {
            neighbours: 0,
            diagonal: 5.0,
        };
        assert_eq!(pyramid.stencils[third.at + 1], quarter);
    }

    #[test]
    fn a_lone_piece_of_known_samples_is_known_at_the_nearest_sample_of_every_level() {
        // A margin of one known sample, and a lone known sample at (5, 3), which lies between the
        // columns and rows of the samples of every coarser level.
        let hole = |column: u16, row: u16| {
            let margin = column == 0 || row == 0 || column == 15 || row == 15;
            !margin && (column, row) != (5, 3)
        };
        let (values, known) = made(16, 16, &hole, &|_, _| [0.5; 4], [0.0; 4]);
        let problem = Problem {
            width: 16,
            height: 16,
            values: &values,
            known: &known,
        };
        let pyramid = Pyramid::of(&problem).expect("something to solve");
        assert_eq!(sizes(&pyramid), [(16, 16), (8, 8), (4, 4), (2, 2)]);
        // On the second level the sample nearest to it is (3, 2), over (6, 4); on the third (1, 1),
        // over (4, 4): neither is known on the finest level.
        assert_eq!((known[4 * 16 + 6], known[4 * 16 + 4]), (0, 0));
        let [_, second, third, _] = pyramid.levels[..] else {
            panic!("{:?}", pyramid.levels);
        };
        assert_eq!(pyramid.stencils[second.at + 2 * 8 + 3], Stencil::FIXED);
        assert_eq!(pyramid.stencils[third.at + 4 + 1], Stencil::FIXED);
        // Their neighbours are not.
        assert!(pyramid.stencils[second.at + 2 * 8 + 4].is_swept());
        assert!(pyramid.stencils[third.at + 4 + 2].is_swept());
    }

    #[test]
    fn a_v_cycle_sweeps_each_level_before_and_after_the_coarser_ones_and_solves_the_coarsest() {
        let many = |level: usize, count: u32| vec![Step::Sweep(level); count as usize];
        let mut cycle = Vec::new();
        cycle.extend(many(0, PRE));
        cycle.push(Step::Restrict(1));
        cycle.extend(many(1, PRE));
        cycle.push(Step::Restrict(2));
        cycle.extend(many(2, COARSEST));
        cycle.push(Step::Correct(1));
        cycle.extend(many(1, POST));
        cycle.push(Step::Correct(0));
        cycle.extend(many(0, POST));
        assert_eq!(schedule(3, 1), cycle);
        assert_eq!(schedule(3, 2), [cycle.clone(), cycle].concat());
        // A problem of one level is solved by the sweeps of the coarsest alone.
        assert_eq!(schedule(1, 2), many(0, COARSEST * 2));
        assert_eq!(schedule(3, 0), [] as [Step; 0]);
        // On the card, a sweep is a pass of its red samples, then one of its black ones.
        assert_eq!(passes_of(Step::Sweep(2)), (2, &[RED, BLACK][..]));
        assert_eq!(passes_of(Step::Restrict(1)), (1, &[RESTRICT][..]));
        assert_eq!(passes_of(Step::Correct(0)), (0, &[CORRECT][..]));
    }

    /// `code` parsed and validated by naga, as wgpu would.
    fn validated(code: &str) -> Result<(), String> {
        let module =
            naga::front::wgsl::parse_str(code).map_err(|error| error.emit_to_string(code))?;
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .map_err(|error| format!("{:?}", error.into_inner()))?;
        Ok(())
    }

    #[test]
    fn the_shader_of_the_passes_is_wgsl_that_the_card_takes_and_reads_what_the_passes_lay_out() {
        validated(SHADER).unwrap_or_else(|why| panic!("{why}"));
        let named = [
            (RED, "red_main"),
            (BLACK, "black_main"),
            (RESTRICT, "restrict_main"),
            (CORRECT, "correct_main"),
        ];
        for (place, entry) in named {
            assert_eq!(ENTRIES[place], entry);
            assert!(SHADER.contains(&format!("fn {entry}(")), "{entry}");
        }
        let bits = [
            ("LEFT", LEFT),
            ("RIGHT", RIGHT),
            ("UP", UP),
            ("DOWN", DOWN),
            ("KNOWN", KNOWN),
        ];
        for (name, bit) in bits {
            assert!(
                SHADER.contains(&format!("const {name}: u32 = {bit}u;")),
                "{name}"
            );
        }
        let group = format!("@workgroup_size({GROUP}, {GROUP}, 1)");
        assert_eq!(SHADER.matches(&group).count(), ENTRIES.len());
        let fields = SHADER.split("struct Params {").nth(1).unwrap();
        let fields = fields.split("};").next().unwrap();
        assert_eq!(fields.matches(": vec4<").count() as u64 * 16, PARAMS_SIZE);
        // A stencil is a word of its neighbours, then its diagonal, as `stencil_bytes` writes it.
        let stencil = SHADER.split("struct Stencil {").nth(1).unwrap();
        let stencil = stencil.split("};").next().unwrap();
        let neighbours = stencil.find("neighbours: u32,").unwrap();
        let diagonal = stencil.find("diagonal: f32,").unwrap();
        assert!(neighbours < diagonal);
    }

    #[test]
    fn the_uniform_of_a_level_says_where_it_and_the_levels_coarser_and_finer_than_it_lie() {
        let levels = [
            Level {
                width: 9,
                height: 3,
                at: 0,
                spacing: 1,
            },
            Level {
                width: 5,
                height: 2,
                at: 27,
                spacing: 2,
            },
            Level {
                width: 3,
                height: 1,
                at: 37,
                spacing: 4,
            },
        ];
        let bytes = uniforms(&levels, 256).expect("places of 32 bits");
        assert_eq!(bytes.len(), 256 * 3);
        let words = |slot: usize| -> Vec<u32> {
            (0..16)
                .map(|at| {
                    let start = slot * 256 + at * 4;
                    u32::from_le_bytes(bytes[start..start + 4].try_into().unwrap())
                })
                .collect()
        };
        // The finest: no right-hand sides, nothing finer.
        assert_eq!(words(0), [9, 3, 0, 0, 5, 2, 27, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        // The second: its right-hand sides the first of all, the finest without any.
        assert_eq!(
            words(1),
            [5, 2, 27, 0, 3, 1, 37, 10, 9, 3, 0, 0, 1, 0, 0, 0]
        );
        // The coarsest: nothing coarser, and the finer one with right-hand sides.
        assert_eq!(
            words(2),
            [3, 1, 37, 10, 0, 0, 0, 0, 5, 2, 27, 0, 1, 1, 0, 0]
        );
        // The rest of a slot is nothing.
        assert_eq!(bytes[64..256], [0_u8; 192]);
    }

    #[test]
    fn values_and_stencils_are_written_as_the_shader_reads_them_and_read_back_as_written() {
        let values = [[0.5, -1.0, 2.25, 1.0], [f32::MAX, 0.0, 1e-30, 3.5]];
        let bytes = value_bytes(&values);
        assert_eq!(bytes.len(), 32);
        assert_eq!(bytes[4..8], (-1.0_f32).to_le_bytes());
        assert_eq!(bytes[16..20], f32::MAX.to_le_bytes());
        assert_eq!(floats_of(&bytes), values);
        let stencils = [
            Stencil {
                neighbours: LEFT | DOWN,
                diagonal: 2.5,
            },
            Stencil::FIXED,
        ];
        let bytes = stencil_bytes(&stencils);
        assert_eq!(bytes.len(), 16);
        assert_eq!(bytes[..4], 9_u32.to_le_bytes());
        assert_eq!(bytes[4..8], 2.5_f32.to_le_bytes());
        assert_eq!(bytes[8..12], KNOWN.to_le_bytes());
        assert_eq!(bytes[12..], 0.0_f32.to_le_bytes());
    }

    #[test]
    fn a_pyramid_larger_than_the_card_binds_or_dispatches_is_refused_before_anything_is_made() {
        let (values, known) = irregular();
        let problem = Problem {
            width: 96,
            height: 80,
            values: &values,
            known: &known,
        };
        let pyramid = Pyramid::of(&problem).expect("something to solve");
        let sizes = Sizes::of(&pyramid, 256);
        assert_eq!(sizes.values, pyramid.values.len() as u64 * 16);
        assert_eq!(sizes.stencils, pyramid.stencils.len() as u64 * 8);
        assert_eq!(sizes.finest, 96 * 80 * 16);
        assert_eq!(sizes.sides, sizes.values - sizes.finest);
        assert_eq!(sizes.params, 256 * pyramid.levels.len() as u64);
        let limits = wgpu::Limits::default();
        assert_eq!(sizes.beyond(&limits, &pyramid.levels), None);
        let small = wgpu::Limits {
            max_storage_buffer_binding_size: sizes.values - 16,
            ..wgpu::Limits::default()
        };
        assert!(sizes.beyond(&small, &pyramid.levels).is_some());
        // 96 samples across are 12 groups of 8.
        let narrow = wgpu::Limits {
            max_compute_workgroups_per_dimension: 11,
            ..wgpu::Limits::default()
        };
        assert!(sizes.beyond(&narrow, &pyramid.levels).is_some());
        // A pyramid of one level has no right-hand sides, but binds one.
        let line = |column: u16, row: u16| column == 5 && (1..31).contains(&row);
        let (values, known) = made(12, 32, &line, &|_, _| [0.5; 4], [0.0; 4]);
        let one = Problem {
            width: 12,
            height: 32,
            values: &values,
            known: &known,
        };
        let pyramid = Pyramid::of(&one).expect("something to solve");
        assert_eq!(Sizes::of(&pyramid, 256).sides, 16);
    }

    /// The values and known flags of an irregular problem of 256 × 256 samples: a large disc with
    /// islands of known samples in it, a smaller disc, a ring, a wavy band, a part of the top edge
    /// and a corner unknown, the known samples noise in each channel.
    fn wide() -> (Vec<[f32; 4]>, Vec<u8>) {
        let hole = |column: u16, row: u16| {
            let (x, y) = (f32::from(column), f32::from(row));
            let island = column % 23 == 7 && row % 19 == 5;
            (in_disc(column, row, (90.0, 100.0), 60.0) && !island)
                || in_disc(column, row, (200.0, 60.0), 30.0)
                || ((x - 190.0).hypot(y - 185.0) - 40.0).abs() < 6.0
                || (y - (232.0 + 8.0 * (x / 17.0).sin())).abs() < 5.0
                || (row < 12 && (100..180).contains(&column))
                || (column > 240 && row > 240)
        };
        let value = |column: u16, row: u16| {
            let seed = (u32::from(row) * 256 + u32::from(column)) * 4;
            [0, 1, 2, 3].map(|channel| noise(seed + channel))
        };
        made(256, 256, &hole, &value, [3.0; 4])
    }

    #[test]
    fn the_card_solves_a_problem_of_many_levels_as_the_processor_does() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let (values, known) = wide();
        let problem = Problem {
            width: 256,
            height: 256,
            values: &values,
            known: &known,
        };
        let levels = Pyramid::of(&problem)
            .expect("something to solve")
            .levels
            .len();
        assert!(levels > 4, "{levels}");
        let pass = PoissonPass::new(&gpu);
        let card = pass
            .harmonic(&gpu, &problem, CYCLES)
            .expect("the card solves it");
        let processor = harmonic_cpu(&problem, CYCLES);
        assert_eq!(card.len(), processor.len());
        assert!(
            card.iter().flatten().all(|value| value.is_finite()),
            "a value that is not a number"
        );
        let distance = apart(&card, &processor);
        assert!(distance < CARD, "{distance}");
        for ((card, value), known) in card.iter().zip(&values).zip(&known) {
            if *known != 0 {
                assert_eq!(card.map(f32::to_bits), value.map(f32::to_bits));
            }
        }
        // It solved something: its unknown samples are not where they began.
        assert!(farthest(&card, &start(&problem), &known) > MOVED);
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }

    #[test]
    fn the_card_solves_a_problem_of_one_level_and_refuses_one_not_of_its_size() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let pass = PoissonPass::new(&gpu);
        // A line of unknown samples one wide, on an odd column: no coarser level has any.
        let line = |column: u16, row: u16| column == 5 && (1..31).contains(&row);
        let value = |column: u16, row: u16| [noise(u32::from(row) * 12 + u32::from(column)); 4];
        let (values, known) = made(12, 32, &line, &value, [0.0; 4]);
        let problem = Problem {
            width: 12,
            height: 32,
            values: &values,
            known: &known,
        };
        let pyramid = Pyramid::of(&problem).expect("something to solve");
        assert_eq!(sizes(&pyramid), [(12, 32)]);
        let card = pass
            .harmonic(&gpu, &problem, CYCLES)
            .expect("the card solves it");
        let distance = apart(&card, &harmonic_cpu(&problem, CYCLES));
        assert!(distance < CARD, "{distance}");
        // Nothing unknown: given back as it is, without the card.
        let all = vec![1_u8; values.len()];
        let given = Problem {
            known: &all,
            ..problem
        };
        assert_eq!(pass.harmonic(&gpu, &given, CYCLES), Ok(values.clone()));
        // Not of its size: refused, for the processor to answer.
        let short = Problem {
            values: &values[1..],
            ..problem
        };
        assert!(matches!(
            pass.harmonic(&gpu, &short, CYCLES),
            Err(ComposeError::Target(_))
        ));
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }
}
