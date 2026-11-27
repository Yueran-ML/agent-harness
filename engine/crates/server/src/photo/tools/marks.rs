//! What the view draws for a bound tool and for the selection of the photo shown (spec §7.5),
//! in the view's own picture: the grid of the photo.
//!
//! A tool says what it draws in picture pixels ([`super::ToolMarks`]); [`view_marks`] puts it on
//! the grid through the legs map and the framing of the look drawn, with the marching ants of the
//! selection, which [`ants_of`] traces: the outlines of the selection's mask where it is at least
//! half, at the level of its pyramid that the view draws (so that they are as fine as what is
//! seen), traced once for each mask and level and then only mapped, as the view moves, to the
//! grid. The photo monitor calls both on its ticks: on every move of the pointer (the ring of the
//! brush), every 120 ms while a selection is shown (the ants' phase), and on every change of a
//! preview.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use columbina_model::layers::Hash;
use columbina_pixels::{outline::outline, read_r8, Digest, Rect, Store};
use columbina_view::marks::{DotKind, Dots, Marks, Ring};

use super::input::Mapping;
use super::{ToolContext, ToolMarks};
use crate::photo::geometry;

/// How many traced selections are kept, the last asked for.
const KEPT: usize = 8;

/// How far the outlines of a selection are simplified, in samples of the level traced.
const TOLERANCE: f64 = 0.5;

/// Outlines in picture pixels, each a closed polyline.
type Outlines = Vec<Vec<[f64; 2]>>;

/// The outlines traced, by the hash of the mask and the level.
type Traced = Vec<(Hash, u32, Arc<Outlines>)>;

/// The outlines traced lately, shared by every view of the engine.
static TRACED: OnceLock<Mutex<Traced>> = OnceLock::new();

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The marks of the view while a tool is bound: what the tool draws (`tool`, picture pixels) on
/// the grid of the look that `context` draws, and `ants` (grid pixels, from [`ants_of`]) moved by
/// `phase` device pixels.
#[must_use]
pub fn view_marks(
    tool: &ToolMarks,
    ants: &[Vec<[f64; 2]>],
    phase: f32,
    context: &ToolContext<'_>,
) -> Marks {
    marks_on_grid(tool, ants, phase, &Mapping::of(context))
}

/// As [`view_marks`], of what `mapping` draws: for the monitor where it has no context of a tool
/// (no tool bound, a selection shown).
#[must_use]
pub fn marks_on_grid(
    tool: &ToolMarks,
    ants: &[Vec<[f64; 2]>],
    phase: f32,
    mapping: &Mapping<'_>,
) -> Marks {
    let scale = mapping.shown_scale();
    let on_grid = |point: &[f64; 2]| mapping.grid_point(*point, scale);
    let mut dots = Vec::new();
    if !tool.dots.is_empty() {
        dots.push(Dots {
            kind: DotKind::Key,
            at: tool.dots.iter().map(on_grid).collect(),
        });
    }
    if !tool.handles.is_empty() {
        dots.push(Dots {
            kind: DotKind::Active,
            at: tool.handles.iter().map(on_grid).collect(),
        });
    }
    Marks {
        picture: geometry::grid(mapping.framing.output, scale),
        lines: tool
            .lines
            .iter()
            .map(|line| line.iter().map(on_grid).collect())
            .collect(),
        dots,
        rings: tool
            .rings
            .iter()
            .map(|(centre, radius)| ring_on_grid(mapping, scale, *centre, *radius))
            .collect(),
        ants: ants.to_vec(),
        ants_phase: phase,
        ..Marks::default()
    }
}

/// A ring of `radius` picture pixels about `centre`, on the grid: its radius the mean of how far
/// a point that far across and one that far down are drawn from its centre.
fn ring_on_grid(mapping: &Mapping<'_>, scale: f64, centre: [f64; 2], radius: f64) -> Ring {
    let at = mapping.grid_point(centre, scale);
    let across = mapping.grid_point([centre[0] + radius, centre[1]], scale);
    let down = mapping.grid_point([centre[0], centre[1] + radius], scale);
    let far = |to: [f64; 2]| (to[0] - at[0]).hypot(to[1] - at[1]);
    Ring {
        centre: at,
        radius: f64::midpoint(far(across), far(down)),
    }
}

/// The marching ants of the selection `selection` (an `r8` mask of the picture, cell 1) as the
/// view draws the picture at `level` of its pyramid: the outlines of where it is at least half,
/// traced at that level (once for each mask and level), each point taken from picture pixels to
/// the view's grid by `map`. Nothing where the mask cannot be read.
#[must_use]
pub fn ants_of(
    store: &Store,
    selection: &Hash,
    level: u32,
    map: &dyn Fn([f64; 2]) -> [f64; 2],
) -> Vec<Vec<[f64; 2]>> {
    traced(store, selection, level).map_or_else(Vec::new, |outlines| {
        outlines
            .iter()
            .map(|outline| outline.iter().map(|point| map(*point)).collect())
            .collect()
    })
}

/// The outlines of the mask `selection` traced at `level`, in picture pixels: kept, or traced
/// and kept.
fn traced(store: &Store, selection: &Hash, level: u32) -> Option<Arc<Outlines>> {
    let level = level.min(24);
    let kept = TRACED.get_or_init(Mutex::default);
    let found = lock(kept)
        .iter()
        .find(|(hash, at, _)| hash == selection && *at == level)
        .map(|(_, _, outlines)| Arc::clone(outlines));
    if found.is_some() {
        return found;
    }
    let set = store.set(&Digest::parse(&selection.0)?).ok()?;
    let step = 1_u32 << level;
    let rect = Rect {
        x0: 0,
        y0: 0,
        x1: i64::from(set.width.div_ceil(step)),
        y1: i64::from(set.height.div_ceil(step)),
    };
    let mask = read_r8(store, &set, rect, level).ok()?;
    let factor = f64::from(step);
    let outlines: Outlines = outline(&mask, TOLERANCE)
        .into_iter()
        .map(|line| {
            line.into_iter()
                .map(|[x, y]| [x * factor, y * factor])
                .collect()
        })
        .collect();
    let made = Arc::new(outlines);
    let mut kept = lock(kept);
    kept.push((selection.clone(), level, Arc::clone(&made)));
    if kept.len() > KEPT {
        kept.remove(0);
    }
    Some(made)
}
