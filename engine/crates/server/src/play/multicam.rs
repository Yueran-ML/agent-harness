//! The Multicam Viewer (Reference Manual 20, pp. 896–898; plan C5): the angles of the multicam
//! clip under the playhead of the timeline monitor, drawn as a grid into the view of the source
//! monitor, at the frame of the multicam clip that the playhead maps to, by the thread of the
//! timeline monitor, under its one clock.
//!
//! - **What is shown.** The clip under the playhead is the topmost layer of the frame that is
//!   cut from a multicam clip (`resolve::Content::Nested` of a timeline that has a table of
//!   angles); the frame of the multicam clip is the one that layer shows. Each cell shows what
//!   the track of picture of one angle shows there, in the order of the table, with the name of
//!   the angle beneath it; the cell of the angle that the clip shows is outlined. Angles beyond
//!   the cells of the grid are on further pages. Nothing is under the playhead: the grid is
//!   black, and the state says so (`clip` null).
//! - **What reads it.** A reader of its own for each angle on the page shown (`ahead::TrackReader`,
//!   as the monitor reads a track), asking for proxies, where they are, as the research has the
//!   grid read them; of a pool of decoders of its own ([`GRID_HARDWARE`] of them on the card at
//!   most, the rest on the processor), so that the grid never takes a decoder from the picture
//!   of the timeline; and of [`GRID_BYTES`] of pictures in all, shared among the readers. So at
//!   most as many readers as the grid has cells: 9 at 3×3, 16 at 4×4, which is allowed only
//!   where it is asked with `large` (the author has it measured first, Q13).
//! - **Never in the way of the picture of the timeline.** The grid is drawn after the frame of the
//!   timeline is shown, and while playing or scrubbing never waits for a picture: a cell whose
//!   picture is not read yet keeps the one it showed, and is counted late. Paused, it waits for
//!   its pictures [`SETTLE`] at most, the frame of the timeline being shown already. Where it
//!   costs more than a share of a frame ([`SHARE_OF_A_FRAME`]), or more than half its cells are
//!   late, it steps down ([`Pace`]): drawn every second frame and read so, then at half its size,
//!   then every third frame; and back up once it has kept up for [`CALM`] draws.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use clavilux_compose::{
    Composite, Compositor, Crop, Inner as SceneInner, LayerColor, Scene, SceneLayer,
    Source as LayerSource, Target, Text, Transform,
};
#[cfg(test)]
use clavilux_media::Hardware;
use clavilux_model::multicam::Multicam;
use clavilux_model::project::{Rgba, Styled, TextAlign, TitleBackground, TrackKind};
use clavilux_model::{resolve, Project, Timeline};
use serde::{Deserialize, Serialize};

use super::ahead::{Request, TrackReader, Want};
use super::sources::Sources;
use crate::gpu::Graphics;
use crate::transport::Again;
use crate::view::ViewSlot;

/// The bytes of pictures that the readers of the grid hold at once, all together, shared
/// equally among them: some frames ahead of each cell of proxies of 1080p.
pub(crate) const GRID_BYTES: usize = 128 << 20;

/// The decoders of the grid that may use the graphics card at once: those beyond decode on the
/// processor. Its pool has one slot per cell of the largest grid.
pub(crate) const GRID_HARDWARE: usize = 4;

/// The longest side of the grid, in pixels, at its full size.
const GRID_LONGEST: u32 = 1920;

/// The longest that the grid waits for its pictures while paused, after the frame of the
/// timeline is shown.
const SETTLE: Duration = Duration::from_millis(250);

/// The share of the length of a frame that drawing the grid may take while playing before it
/// steps down.
const SHARE_OF_A_FRAME: f64 = 0.4;

/// How many draws in a row the grid must keep up for before it steps back up.
const CALM: u32 = 48;

/// The last of the steps down.
const LAST_LEVEL: u8 = 3;

/// The share of a cell that its picture takes, the rest a frame about it, where the outline of
/// the active angle shows.
const INSET: f64 = 0.94;

/// The outline of the angle that the clip under the playhead shows: red, as the active camera of
/// the Multi Viewer is (p. 573).
const ACTIVE: Rgba = Rgba([224, 48, 48, 255]);

/// The words of the names of the angles, and the box behind them.
const NAME: Rgba = Rgba([255, 255, 255, 255]);
const NAME_BOX: Rgba = Rgba([0, 0, 0, 160]);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What `multicam.viewer` asks: whether the grid is shown, how many cells a side, and which
/// page of the angles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Asked {
    pub on: bool,
    /// The cells of a side: 1, 2, 3, or 4 where `large`.
    #[serde(default = "two")]
    pub side: u8,
    /// The page of the angles shown, from 0; the last where there are fewer.
    #[serde(default)]
    pub page: usize,
    /// Whether a grid of 4×4 may be shown: the desktop says so where its setting allows it.
    #[serde(default)]
    pub large: bool,
}

fn two() -> u8 {
    2
}

impl Default for Asked {
    fn default() -> Self {
        Asked {
            on: false,
            side: 2,
            page: 0,
            large: false,
        }
    }
}

impl Asked {
    /// Whether it may be shown: 1 to 3 cells a side, or 4 where `large`.
    pub(crate) fn valid(self) -> bool {
        matches!(self.side, 1..=3) || (self.side == 4 && self.large)
    }
}

/// The view that the grid is drawn into, the source monitor's, and what tells its transport to
/// hand that view nothing while the grid is there.
#[derive(Clone)]
pub(crate) struct Shown {
    pub view: ViewSlot,
    pub held: Arc<AtomicBool>,
}

/// What the state of the timeline monitor tells of the grid (`multicam`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Told {
    pub side: u8,
    pub page: usize,
    pub pages: usize,
    pub large: bool,
    /// The clip under the playhead that is cut from a multicam clip, or none.
    pub clip: Option<String>,
    /// The multicam clip.
    pub timeline: Option<String>,
    /// The frame of the multicam clip shown.
    pub frame: Option<i64>,
    /// The names of all its angles, in order.
    pub angles: Vec<String>,
    /// The angle of each cell of the page shown, by its place in the table, in reading order.
    pub cells: Vec<usize>,
    /// The angle whose picture the clip shows.
    pub active: Option<usize>,
    /// The angle whose sound the clip linked to it plays.
    pub audio: Option<usize>,
    /// The size of the picture of the grid, in pixels: where `view.pointer` tells a point.
    pub width: u32,
    pub height: u32,
    /// How far it has stepped down: 0, all of it each frame; up to 3 ([`Pace`]).
    pub level: u8,
    /// The cells drawn last that show a picture of an earlier frame, or none.
    pub late: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<usize>,
}

/// The multicam clip under the playhead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Under {
    pub clip: String,
    pub timeline: String,
    /// Its place among the timelines of the project.
    pub place: usize,
    pub frame: i64,
    pub active: Option<usize>,
    pub audio: Option<usize>,
}

/// The multicam clip that `layers`, what `timeline` of `project` shows at a frame from the
/// bottom up, show on top, if any.
pub(crate) fn under(
    project: &Project,
    timeline: &Timeline,
    layers: &[resolve::Layer],
) -> Option<Under> {
    layers.iter().rev().find_map(|layer| {
        let resolve::Content::Nested(nested) = &layer.content else {
            return None;
        };
        let place = project
            .timelines
            .iter()
            .position(|other| other.id == nested.timeline)?;
        let multicam = project.timelines[place].multicam.as_ref()?;
        Some(Under {
            clip: layer.clip.clone(),
            timeline: nested.timeline.clone(),
            place,
            frame: nested.frame,
            active: multicam.angle_of(&nested.track),
            audio: audio_angle(timeline, &layer.clip, multicam),
        })
    })
}

/// The angle whose sound the clip of sound linked to `clip` plays, if there is one.
fn audio_angle(timeline: &Timeline, clip: &str, multicam: &Multicam) -> Option<usize> {
    let clips = || timeline.tracks.iter().flat_map(|track| &track.clips);
    let link = clips().find(|found| found.id == clip)?.link.as_ref()?;
    timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Audio)
        .flat_map(|track| &track.clips)
        .filter(|found| found.link.as_ref() == Some(link))
        .find_map(|found| {
            found
                .nested()
                .and_then(|(_, track)| multicam.angle_of(track))
        })
}

/// The cells of a grid of `side` cells a side.
pub(crate) fn cells(side: u8) -> usize {
    usize::from(side) * usize::from(side)
}

/// How many pages `angles` angles take, at least one.
pub(crate) fn pages(angles: usize, side: u8) -> usize {
    angles.div_ceil(cells(side).max(1)).max(1)
}

/// The angles on page `page` (the last where there are fewer pages), by their places.
pub(crate) fn on_page(angles: usize, side: u8, page: usize) -> Range<usize> {
    let per = cells(side).max(1);
    let page = page.min(pages(angles, side) - 1);
    let from = page * per;
    from.min(angles)..(from + per).min(angles)
}

/// The column and the row of cell `at` of a grid of `side` cells a side, and the side, as
/// numbers.
fn column_row(side: u8, at: usize) -> (f64, f64, f64) {
    let at = u32::try_from(at).unwrap_or(0);
    let side = u32::from(side.max(1));
    (f64::from(at % side), f64::from(at / side), f64::from(side))
}

/// Where the picture of cell `at` is put on the canvas of the grid: made `1 / side` as large,
/// a little less for the frame about it, and moved to the middle of its cell.
pub(crate) fn cell_transform(side: u8, at: usize) -> Transform {
    let (column, row, side) = column_row(side, at);
    Transform {
        x: (column + 0.5) / side - 0.5,
        y: (row + 0.5) / side - 0.5,
        scale: INSET / side,
        rotation: 0.0,
    }
}

/// The cell `at` itself, as a crop of the whole canvas: what a colour shows of it.
pub(crate) fn cell_crop(side: u8, at: usize) -> Crop {
    let (column, row, side) = column_row(side, at);
    Crop {
        left: column / side,
        right: 1.0 - (column + 1.0) / side,
        top: row / side,
        bottom: 1.0 - (row + 1.0) / side,
        softness: 0.0,
    }
}

/// The size of the picture of the grid of a multicam clip of `size`: as large as it is, its
/// longest side [`GRID_LONGEST`] at most, divided by `shrink`; each side even, and at least two.
pub(crate) fn grid_size(size: (u32, u32), shrink: u32) -> (u32, u32) {
    let (width, height) = (size.0.max(1), size.1.max(1));
    let longest = (GRID_LONGEST / shrink.max(1)).max(2);
    let (w, h) = if width >= height {
        let w = u64::from(width.min(longest));
        (w, u64::from(height) * w / u64::from(width))
    } else {
        let h = u64::from(height.min(longest));
        (u64::from(width) * h / u64::from(height), h)
    };
    let even = |side: u64| (u32::try_from(side).unwrap_or(u32::MAX) & !1).max(2);
    (even(w), even(h))
}

/// How far the grid has stepped down where it cannot keep up, and when it is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pace {
    pub level: u8,
    /// The draws in a row that kept up.
    calm: u32,
}

impl Pace {
    /// Every how many frames the grid is drawn and read, at this level.
    pub(crate) fn every(self) -> i64 {
        match self.level {
            0 => 1,
            1 | 2 => 2,
            _ => 3,
        }
    }

    /// How many times smaller each side of the grid is, at this level.
    pub(crate) fn shrink(self) -> u32 {
        if self.level >= 2 {
            2
        } else {
            1
        }
    }

    /// Whether the grid is drawn at `frame` of the timeline while playing.
    pub(crate) fn due(self, frame: i64) -> bool {
        frame.rem_euclid(self.every()) == 0
    }

    /// A draw while playing took `cost`, where a share of a frame is `budget`, with `late` of its
    /// `cells` showing a picture of an earlier frame: a step down where it did not keep up, a
    /// step up after [`CALM`] that did.
    pub(crate) fn after(&mut self, cost: Duration, budget: Duration, late: usize, cells: usize) {
        let behind = cost > budget || late * 2 > cells;
        if behind {
            self.level = (self.level + 1).min(LAST_LEVEL);
            self.calm = 0;
        } else {
            self.calm += 1;
            if self.calm >= CALM && self.level > 0 {
                self.level -= 1;
                self.calm = 0;
            }
        }
    }
}

/// The share of a frame of a timeline of `rate` played at `speed` that the grid may take.
pub(crate) fn budget(rate: clavilux_model::Rate, speed: i32) -> Duration {
    let frames = f64::from(rate.num.max(1)) * f64::from(speed.unsigned_abs().max(1));
    Duration::from_secs_f64(SHARE_OF_A_FRAME * f64::from(rate.den.max(1)) / frames)
}

/// The frame of the timeline monitor that the grid is drawn at, as it asks.
pub(crate) struct Moment<'a> {
    pub project: &'a Arc<Project>,
    /// The place of the timeline shown.
    pub timeline: usize,
    pub frame: i64,
    /// What it shows at that frame, from the bottom up.
    pub layers: Vec<resolve::Layer>,
    pub generation: u64,
    pub playing: bool,
    pub speed: i32,
    pub scrubbing: bool,
}

/// The grid laid out, before it is drawn.
pub(crate) struct Laid {
    pub scene: Scene,
    pub told: Told,
}

/// The Multicam Viewer of the timeline monitor.
pub(crate) struct Grid {
    asked: Asked,
    shown: Option<Shown>,
    sources: Sources,
    /// A reader for each angle on the page shown, by the id of its track of picture.
    readers: BTreeMap<String, TrackReader>,
    budget: usize,
    /// The index of the multicam clip shown.
    container: Option<Arc<resolve::Snapshot>>,
    /// The picture of each angle drawn last, by the id of its track: what its cell keeps while
    /// its next is not read.
    last: BTreeMap<String, SceneInner>,
    pace: Pace,
    compositor: Option<Compositor>,
    targets: Vec<Arc<Target>>,
    told: Option<Told>,
}

impl Grid {
    /// No grid, its readers to be of a pool of their own that is told of media again by `again`.
    pub(crate) fn new(again: Again) -> Self {
        Grid {
            asked: Asked::default(),
            shown: None,
            sources: Sources::for_grid(again),
            readers: BTreeMap::new(),
            budget: 0,
            container: None,
            last: BTreeMap::new(),
            pace: Pace::default(),
            compositor: None,
            targets: Vec::new(),
            told: None,
        }
    }

    /// Whether the grid is shown.
    pub(crate) fn on(&self) -> bool {
        self.asked.on && self.shown.is_some()
    }

    /// Show the grid as `asked`, into `shown`, or no longer: the view is then the source
    /// monitor's again, and the readers and the pictures kept are let go.
    pub(crate) fn ask(&mut self, asked: Asked, shown: Shown) {
        // The grid that was shown is taken off the view: the source monitor draws on it again
        // where it has a picture, and leaves it black where it has none.
        if self.asked.on && !asked.on {
            if let Some(view) = lock(&shown.view).as_ref() {
                view.clear();
            }
        }
        shown.held.store(asked.on, Ordering::SeqCst);
        if let Some(before) = self
            .shown
            .as_ref()
            .filter(|before| !Arc::ptr_eq(&before.held, &shown.held))
        {
            before.held.store(false, Ordering::SeqCst);
        }
        if asked.side != self.asked.side {
            self.readers.clear();
        }
        self.asked = asked;
        self.shown = Some(shown);
        if !asked.on {
            self.forget();
            self.told = None;
        }
    }

    /// Let go of the readers, the index of the multicam clip and the pictures kept: the timeline
    /// was unloaded, or the grid is no longer shown.
    pub(crate) fn forget(&mut self) {
        self.readers.clear();
        self.container = None;
        self.last.clear();
        self.pace = Pace::default();
    }

    /// What the state tells of the grid, where it is shown.
    pub(crate) fn told(&self) -> Option<Told> {
        if !self.on() {
            return None;
        }
        Some(self.told.clone().unwrap_or_else(|| Told {
            side: self.asked.side,
            page: self.asked.page,
            pages: 1,
            large: self.asked.large,
            clip: None,
            timeline: None,
            frame: None,
            angles: Vec::new(),
            cells: Vec::new(),
            active: None,
            audio: None,
            width: 0,
            height: 0,
            level: self.pace.level,
            late: 0,
            failed: Vec::new(),
        }))
    }

    /// The readers that the grid holds now.
    #[cfg(test)]
    pub(crate) fn readers(&self) -> usize {
        self.readers.len()
    }

    /// Draw the grid at `moment` into the source monitor's view, where it is shown: while
    /// playing, at the frames that its pace has it drawn at, and then waiting for no picture.
    /// What cannot be drawn is logged, and the timeline monitor goes on.
    pub(crate) fn draw(&mut self, graphics: &Graphics, moment: &Moment<'_>) {
        if !self.on() || (moment.playing && !self.pace.due(moment.frame)) {
            return;
        }
        let begun = Instant::now();
        let settle = !moment.playing && !moment.scrubbing;
        let laid = self.lay_out(moment, settle);
        let cells = laid.told.cells.len();
        let late = laid.told.late;
        if let Err(error) = self.present(graphics, &laid.scene) {
            crate::log::log(
                "transport_error",
                &serde_json::json!({"monitor": "multicam", "message": error}),
            );
        }
        self.told = Some(laid.told);
        if moment.playing {
            let rate = moment.project.timelines[moment.timeline].rate;
            self.pace
                .after(begun.elapsed(), budget(rate, moment.speed), late, cells);
            if let Some(told) = &mut self.told {
                told.level = self.pace.level;
            }
        }
    }

    /// The grid at `moment`, laid out: its readers asked for the pictures of the angles on the
    /// page, and each cell what its angle shows, or the picture it kept where the new one is not
    /// read (waited for where `settle`, [`SETTLE`] at most in all).
    #[allow(
        clippy::too_many_lines,
        reason = "the clip found, the readers kept and asked, then each cell, in order"
    )]
    pub(crate) fn lay_out(&mut self, moment: &Moment<'_>, settle: bool) -> Laid {
        let project = moment.project;
        let timeline = &project.timelines[moment.timeline];
        let side = self.asked.side;
        // The source timeline itself can be monitored without first cutting it
        // into another timeline. Its own clock addresses every angle directly.
        let found = if timeline.multicam.is_some() {
            Some(Under {
                clip: String::new(),
                timeline: timeline.id.clone(),
                place: moment.timeline,
                frame: moment.frame,
                active: None,
                audio: None,
            })
        } else {
            under(project, timeline, &moment.layers)
        };
        let extent = found
            .as_ref()
            .map_or((timeline.width, timeline.height), |found| {
                let container = &project.timelines[found.place];
                (container.width, container.height)
            });
        let (width, height) = grid_size(extent, if settle { 1 } else { self.pace.shrink() });
        let mut scene = Scene {
            width,
            height,
            ..Scene::default()
        };
        let mut told = Told {
            side,
            page: self.asked.page,
            pages: 1,
            large: self.asked.large,
            clip: None,
            timeline: None,
            frame: None,
            angles: Vec::new(),
            cells: Vec::new(),
            active: None,
            audio: None,
            width,
            height,
            level: self.pace.level,
            late: 0,
            failed: Vec::new(),
        };
        if self.told.as_ref().and_then(|told| told.clip.as_ref())
            != found.as_ref().map(|under| &under.clip)
        {
            self.last.clear();
        }
        let Some(found) = found else {
            self.readers.clear();
            return Laid { scene, told };
        };
        let container = match self.container.take() {
            Some(held) if held.is_of(project, found.place) => Some(held),
            _ => resolve::Snapshot::of(Arc::clone(project), found.place).map(Arc::new),
        };
        let Some(container) = container else {
            return Laid { scene, told };
        };
        self.container = Some(Arc::clone(&container));
        let Some(multicam) = container.timeline().multicam.clone() else {
            return Laid { scene, told };
        };
        let shown = on_page(multicam.angles.len(), side, self.asked.page);
        told.pages = pages(multicam.angles.len(), side);
        told.page = self.asked.page.min(told.pages - 1);
        told.angles = multicam
            .angles
            .iter()
            .map(|angle| angle.name.clone())
            .collect();
        told.cells = shown.clone().collect();
        told.clip = (found.place != moment.timeline).then(|| found.clip.clone());
        told.timeline = Some(found.timeline.clone());
        told.frame = Some(found.frame);
        told.active = found.active;
        told.audio = found.audio;
        // The tracks of picture of the angles on the page, each with its place.
        let tracks: Vec<(usize, Option<(usize, String)>)> = shown
            .clone()
            .map(|angle| {
                let track = multicam.angles[angle].video.as_ref().and_then(|id| {
                    let place = container
                        .timeline()
                        .tracks
                        .iter()
                        .position(|track| &track.id == id)?;
                    Some((place, id.clone()))
                });
                (angle, track)
            })
            .collect();
        // A reader for each, of an equal share of the bytes of the grid; none for any other.
        let budget = GRID_BYTES / cells(side).max(1);
        if budget != self.budget {
            self.readers.clear();
            self.budget = budget;
        }
        self.readers.retain(|id, _| {
            tracks
                .iter()
                .any(|(_, track)| track.as_ref().is_some_and(|(_, held)| held == id))
        });
        self.last.retain(|id, _| {
            tracks
                .iter()
                .any(|(_, track)| track.as_ref().is_some_and(|(_, held)| held == id))
        });
        let cell = (
            (width / u32::from(side.max(1))).max(2),
            (height / u32::from(side.max(1))).max(2),
        );
        let every = if moment.playing { self.pace.every() } else { 1 };
        for (_, track) in &tracks {
            let Some((place, id)) = track else {
                continue;
            };
            if !self.readers.contains_key(id) {
                match TrackReader::for_grid(self.sources.clone(), budget) {
                    Ok(reader) => {
                        self.readers.insert(id.clone(), reader);
                    }
                    Err(error) => crate::log::log(
                        "transport_error",
                        &serde_json::json!({"monitor": "multicam", "message": error.to_string()}),
                    ),
                }
            }
            if let Some(reader) = self.readers.get(id) {
                reader.request(Request {
                    project: Arc::clone(project),
                    timeline: found.place,
                    index: Some(Arc::clone(&container)),
                    track: *place,
                    frame: found.frame,
                    // Read at the frames that the grid is drawn at, as many apart as it skips.
                    speed: moment
                        .speed
                        .saturating_mul(i32::try_from(every).unwrap_or(1)),
                    proxies: true,
                    scrubbing: moment.scrubbing,
                    generation: moment.generation,
                    shown: Some(cell),
                    cached: None,
                    spanned: None,
                });
            }
        }
        let until = Instant::now() + SETTLE;
        let units = units_of(cell.0, extent.0);
        for (at, (angle, track)) in tracks.iter().enumerate() {
            if found.active == Some(*angle) {
                scene.layers.push(SceneLayer {
                    source: LayerSource::color(ACTIVE),
                    transform: Transform::NONE,
                    opacity: 1.0,
                    color: LayerColor::default(),
                    crop: cell_crop(side, at),
                    composite: Composite::Normal,
                });
            }
            let mut picture = None;
            if let Some((place, id)) = track {
                let wanted = Wanted {
                    frame: found.frame,
                    generation: moment.generation,
                    cell,
                    units,
                    until: settle.then_some(until),
                    exact: !moment.scrubbing,
                };
                match self.cell(&container, (*place, id), &wanted) {
                    Ok(Some(inner)) => {
                        self.last.insert(id.clone(), inner.clone());
                        picture = Some(inner);
                    }
                    Ok(None) => {
                        told.late += 1;
                        picture = self.last.get(id).cloned();
                    }
                    Err(()) => {
                        self.last.remove(id);
                        told.failed.push(*angle);
                    }
                }
            }
            if let Some(inner) = picture {
                scene.layers.push(SceneLayer {
                    source: LayerSource::Scene(Box::new(inner)),
                    transform: cell_transform(side, at),
                    opacity: 1.0,
                    color: LayerColor::default(),
                    crop: Crop::NONE,
                    composite: Composite::Normal,
                });
            }
            scene
                .layers
                .push(name_layer(&multicam.angles[*angle].name, side, at, height));
        }
        Laid { scene, told }
    }

    /// What track `track` (its place and id) of the multicam clip shows at the frame of it that
    /// is `wanted`, as a picture of the cell: none where a picture of it is not read, waiting
    /// for it until the instant `wanted` gives, where it gives one.
    fn cell(
        &self,
        container: &resolve::Snapshot,
        (place, id): (usize, &String),
        wanted: &Wanted,
    ) -> Result<Option<SceneInner>, ()> {
        let frame = wanted.frame;
        let reader = self.readers.get(id);
        let mut scene = Scene {
            width: wanted.cell.0,
            height: wanted.cell.1,
            units: wanted.units,
            ..Scene::default()
        };
        let mut clips = Vec::new();
        for layer in container.video_of_track_at(place, frame) {
            let (source, color) = match layer.content {
                resolve::Content::Color { rgba } => {
                    (LayerSource::color(rgba), LayerColor::default())
                }
                resolve::Content::Title { text, style } => (
                    LayerSource::Title(Text { text, style }),
                    LayerColor::default(),
                ),
                resolve::Content::Media { media, tick } => {
                    let want = Want {
                        clip: layer.clip.clone(),
                        media,
                        tick,
                        frame,
                    };
                    let reader = reader.ok_or(())?;
                    let read = match wanted.until {
                        Some(until) => reader.wait(
                            wanted.generation,
                            &want,
                            wanted.exact,
                            until.saturating_duration_since(Instant::now()),
                        ),
                        None => reader.ready(wanted.generation, &want, wanted.exact),
                    };
                    let read = match read {
                        Some(Ok(read)) => read,
                        Some(Err(_)) => return Err(()),
                        None => return Ok(None),
                    };
                    let color = crate::render::layer_color(&read.picture);
                    (
                        crate::render::picture_source(read.picture, None, read.rotation),
                        color,
                    )
                }
                // A multicam clip holds no clip of another timeline (one level only).
                resolve::Content::Nested(_) => continue,
            };
            scene.dissolve_after(clips.last(), layer.dissolve);
            scene.layers.push(SceneLayer {
                source,
                transform: layer.transform.into(),
                opacity: layer.opacity,
                color,
                crop: layer.crop.into(),
                composite: layer.composite,
            });
            clips.push(layer.clip);
        }
        Ok(Some(SceneInner {
            scene,
            // The angle grid deliberately uses no model planes; the full timeline does.
            sources: vec![None; clips.len()],
            stabilize: vec![None; clips.len()],
            clips,
            frame,
        }))
    }

    /// Draw `scene` and hand it to the view of the grid, where one is attached.
    fn present(&mut self, graphics: &Graphics, scene: &Scene) -> Result<(), String> {
        let Some(shown) = self.shown.clone() else {
            return Ok(());
        };
        let gpu = graphics.gpu().map_err(|error| error.to_string())?;
        if self
            .compositor
            .as_ref()
            .is_none_or(|compositor| !Arc::ptr_eq(compositor.gpu(), &gpu))
        {
            self.targets.clear();
            self.compositor = Some(Compositor::new(Arc::clone(&gpu)));
        }
        self.targets
            .retain(|target| target.size() == (scene.width, scene.height));
        let free = self
            .targets
            .iter()
            .find(|target| {
                Arc::strong_count(target) == 1 && Arc::strong_count(target.texture()) == 1
            })
            .cloned();
        let target = if let Some(target) = free {
            target
        } else {
            let target = Arc::new(
                Target::preview(&gpu, scene.width, scene.height)
                    .map_err(|error| error.to_string())?,
            );
            self.targets.push(Arc::clone(&target));
            target
        };
        {
            let _turn = graphics.draw_turn(true);
            let compositor = self.compositor.as_mut().expect("made above");
            compositor
                .render(scene, &target)
                .map_err(|error| error.to_string())?;
        }
        let slot = lock(&shown.view);
        if let Some(view) = slot.as_ref().filter(|_| shown.held.load(Ordering::SeqCst)) {
            view.set_content(clavilux_view::Content::Sdr);
            view.present_texture(Arc::clone(target.texture()), Arc::clone(&gpu))
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

/// What a cell of the grid is asked for: the frame of the multicam clip (each angle is read at
/// it: they are of one clock), of the generation of the project; the size of the cell and its
/// pixels to one of the multicam clip; and until when it is waited for, where it is.
struct Wanted {
    frame: i64,
    generation: u64,
    cell: (u32, u32),
    units: f32,
    until: Option<Instant>,
    exact: bool,
}

/// The pixels of a cell `cell` wide to one of a multicam clip `width` wide: what the titles of
/// its angles are drawn at.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a ratio of two sizes of pictures, well within an f32"
)]
fn units_of(cell: u32, width: u32) -> f32 {
    (f64::from(cell) / f64::from(width.max(1))) as f32
}

/// The name of an angle beneath its cell `at`, on a grid `height` pixels high.
fn name_layer(name: &str, side: u8, at: usize, height: u32) -> SceneLayer {
    let (column, row, side_f) = column_row(side, at);
    let cell_height = f64::from(height) / side_f;
    SceneLayer {
        source: LayerSource::Title(Text {
            text: name.to_owned(),
            style: Styled {
                font: String::new(),
                size: (cell_height * 0.075).max(9.0),
                color: NAME,
                x: (column + 0.5) / side_f,
                y: (row + 0.92) / side_f,
                align: TextAlign::Center,
                stroke: None,
                shadow: None,
                background: Some(TitleBackground {
                    color: NAME_BOX,
                    padding: (cell_height * 0.012).max(2.0),
                    radius: 2.0,
                }),
                spans: Vec::new(),
            },
        }),
        transform: Transform::NONE,
        opacity: 1.0,
        color: LayerColor::default(),
        crop: Crop::NONE,
        composite: Composite::Normal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clavilux_model::project::{Clip, Source, Track};
    use clavilux_model::{Angle, Rate, SyncBy, Time};

    /// The colour of angle `n` of the samples below.
    fn colour(n: u8) -> Rgba {
        Rgba([n * 20, 0, 255 - n * 20, 255])
    }

    /// A project of the sample with a multicam clip `mc` of `angles` angles, each a track of
    /// picture `V{n}` holding a colour of its own from frame `from` on (and another colour
    /// before), and a timeline `edit` holding a clip `cut` of it from frame 5 of `edit`, showing
    /// the angle `shown`.
    fn project(angles: u8, shown: usize) -> Arc<Project> {
        let mut project = Project::sample();
        let rate = Rate { num: 25, den: 1 };
        let mut container = Timeline::new("mc", "Multicam 1", rate);
        container.tracks = (0..angles)
            .map(|n| {
                let early = Clip::new(
                    format!("early{n}"),
                    Source::Color {
                        color: Rgba([0, 255, 0, 255]),
                    },
                    0,
                    20,
                );
                let late = Clip::new(
                    format!("late{n}"),
                    Source::Color { color: colour(n) },
                    20,
                    500,
                );
                clavilux_model::Shared::new(
                    Track::new(format!("V{n}"), TrackKind::Video).with_clips(vec![early, late]),
                )
            })
            .collect();
        container.multicam = Some(Multicam {
            angles: (0..angles)
                .map(|n| Angle {
                    name: format!("Cam {n}"),
                    video: Some(format!("V{n}")),
                    audio: None,
                })
                .collect(),
            sync: SyncBy::Timecode,
            bin: None,
        });
        let mut edit = Timeline::new("edit", "Edit", rate);
        let cut = Clip::of_nested(
            "cut",
            "mc",
            format!("V{shown}"),
            Time {
                ticks: 0,
                scale: 25 * 1024,
            },
            5,
            400,
        );
        edit.tracks = clavilux_model::shared::shared(vec![
            Track::new("E1", TrackKind::Video).with_clips(vec![cut])
        ]);
        project.timelines.push(container.into());
        project.timelines.push(edit.into());
        Arc::new(project)
    }

    fn moment(project: &Arc<Project>, frame: i64, playing: bool) -> Moment<'_> {
        let place = project.timelines.len() - 1;
        let layers = resolve::video_at(&project.timelines[place], project, frame);
        Moment {
            project,
            timeline: place,
            frame,
            layers,
            generation: 1,
            playing,
            speed: 1,
            scrubbing: false,
        }
    }

    fn grid(side: u8) -> Grid {
        let mut grid = Grid::new(Arc::new(|_, _| {}));
        let shown = Shown {
            view: Arc::default(),
            held: Arc::default(),
        };
        grid.ask(
            Asked {
                on: true,
                side,
                page: 0,
                large: side == 4,
            },
            shown,
        );
        grid
    }

    /// The colour that each cell of a grid shows, in order, where it shows one.
    fn colours(scene: &Scene) -> Vec<[f32; 4]> {
        scene
            .layers
            .iter()
            .filter_map(|layer| match &layer.source {
                LayerSource::Scene(inner) => {
                    inner
                        .scene
                        .layers
                        .iter()
                        .find_map(|inside| match inside.source {
                            LayerSource::Color(rgba) => Some(rgba),
                            _ => None,
                        })
                }
                _ => None,
            })
            .collect()
    }

    fn as_drawn(rgba: Rgba) -> [f32; 4] {
        match LayerSource::color(rgba) {
            LayerSource::Color(drawn) => drawn,
            _ => unreachable!("a colour"),
        }
    }

    #[test]
    fn the_cells_are_the_pictures_of_the_angles_at_the_mapped_frame_in_order_and_the_active_one_is_outlined(
    ) {
        let project = project(4, 2);
        let mut grid = grid(2);
        // Frame 30 of the timeline is frame 25 of the multicam clip: each angle's own colour.
        let laid = grid.lay_out(&moment(&project, 30, false), false);
        assert_eq!(laid.told.frame, Some(25));
        assert_eq!(laid.told.cells, [0, 1, 2, 3]);
        assert_eq!(laid.told.active, Some(2));
        assert_eq!(laid.told.clip.as_deref(), Some("cut"));
        assert_eq!(laid.told.angles, ["Cam 0", "Cam 1", "Cam 2", "Cam 3"]);
        let wanted: Vec<[f32; 4]> = (0..4).map(|n| as_drawn(colour(n))).collect();
        assert_eq!(colours(&laid.scene), wanted);
        // One outline, of the cell of the active angle, under its picture.
        let outlines: Vec<Crop> = laid
            .scene
            .layers
            .iter()
            .filter(|layer| matches!(layer.source, LayerSource::Color(_)))
            .map(|layer| layer.crop)
            .collect();
        assert_eq!(outlines, [cell_crop(2, 2)]);
        assert_eq!(laid.told.late, 0);
    }

    #[test]
    fn the_grid_follows_the_playhead_to_the_frame_of_the_multicam_clip_that_it_shows() {
        let project = project(2, 0);
        let mut grid = grid(2);
        let early = grid.lay_out(&moment(&project, 10, false), false);
        assert_eq!(early.told.frame, Some(5));
        let green = as_drawn(Rgba([0, 255, 0, 255]));
        assert_eq!(colours(&early.scene), [green, green]);
        let later = grid.lay_out(&moment(&project, 40, false), false);
        assert_eq!(later.told.frame, Some(35));
        assert_eq!(
            colours(&later.scene),
            [as_drawn(colour(0)), as_drawn(colour(1))]
        );
        // Before the clip, nothing is under the playhead: no cell.
        let before = grid.lay_out(&moment(&project, 2, false), false);
        assert_eq!(before.told.clip, None);
        assert_eq!(before.told.cells, [] as [usize; 0]);
    }

    #[test]
    fn the_angles_beyond_a_page_are_on_the_next_and_the_last_page_takes_a_page_too_far() {
        assert_eq!(pages(10, 3), 2);
        assert_eq!(on_page(10, 3, 0), 0..9);
        assert_eq!(on_page(10, 3, 1), 9..10);
        assert_eq!(on_page(10, 3, 7), 9..10);
        assert_eq!(on_page(3, 2, 0), 0..3);
        assert_eq!(pages(0, 2), 1);
        let project = project(10, 9);
        let mut grid = grid(3);
        grid.asked.page = 1;
        let laid = grid.lay_out(&moment(&project, 30, false), false);
        assert_eq!(laid.told.cells, [9]);
        assert_eq!((laid.told.page, laid.told.pages), (1, 2));
        assert_eq!(laid.told.active, Some(9));
    }

    #[test]
    fn the_readers_of_the_grid_are_those_of_the_angles_on_the_page_and_never_more_than_its_cells() {
        let mut project = (*project(12, 0)).clone();
        // Angles of media: each needs a reader of its own.
        let container_at = project.timelines.len() - 2;
        for track in &mut project.timelines[container_at].tracks {
            for clip in &mut track.clips {
                clip.source = Source::Media {
                    media: "m1".into(),
                    source_in: Time {
                        ticks: 0,
                        scale: 15360,
                    },
                };
            }
        }
        let project = Arc::new(project);
        let mut grid = grid(3);
        let _ = grid.lay_out(&moment(&project, 30, true), false);
        assert_eq!(grid.readers(), 9);
        grid.asked.page = 1;
        let _ = grid.lay_out(&moment(&project, 31, true), false);
        assert_eq!(grid.readers(), 3);
        let shown = grid.shown.clone().unwrap();
        grid.ask(
            Asked {
                on: true,
                side: 2,
                page: 0,
                large: false,
            },
            shown.clone(),
        );
        let _ = grid.lay_out(&moment(&project, 32, true), false);
        assert_eq!(grid.readers(), 4);
        // Turned off, it holds none, and the source monitor has its view again.
        grid.ask(Asked::default(), shown.clone());
        assert_eq!(grid.readers(), 0);
        assert!(!shown.held.load(Ordering::SeqCst));
        // A grid of 4×4 is shown only where it is asked with `large`.
        let large = Asked {
            on: true,
            side: 4,
            page: 0,
            large: false,
        };
        assert!(!large.valid());
        assert!(Asked {
            large: true,
            ..large
        }
        .valid());
        assert!(!Asked {
            side: 5,
            large: true,
            ..large
        }
        .valid());
    }

    #[test]
    fn a_slow_angle_is_not_waited_for_while_playing_and_the_grid_steps_down_where_it_cannot_keep_up(
    ) {
        // The clips of one angle are of media whose proxy cannot be read, and its reader is held
        // as it tells so: no picture of it comes before the grid is laid out, and a grid that
        // waited for one would take `SETTLE`. While playing it does not wait, and the cell is
        // counted late.
        let mut project = (*project(4, 0)).clone();
        let place = project.timelines.len() - 2;
        for clip in &mut project.timelines[place].tracks[1].clips {
            clip.source = Source::Media {
                media: "m1".into(),
                source_in: Time {
                    ticks: 0,
                    scale: 15360,
                },
            };
        }
        let media = &mut project.media[0];
        media.proxy = Some(clavilux_model::Proxy {
            path: "C:/media/no-such-proxy.mp4".into(),
            width: 1920,
            height: 1080,
            codec: "h264".into(),
            digest_of_source: media.identity.digest.clone(),
        });
        let project = Arc::new(project);
        let mut grid = grid(2);
        let telling = Arc::new(Mutex::new(()));
        grid.sources = Sources::new(Hardware::Off, {
            let telling = Arc::clone(&telling);
            Arc::new(move |_, _| drop(lock(&telling)))
        });
        let held = lock(&telling);
        let begun = Instant::now();
        let laid = grid.lay_out(&moment(&project, 30, true), false);
        assert!(begun.elapsed() < SETTLE, "took {:?}", begun.elapsed());
        drop(held);
        assert_eq!(laid.told.late, 1);
        // The three angles of colour are drawn; the slow one has no picture yet.
        assert_eq!(colours(&laid.scene).len(), 3);
        // A grid that costs more than its share of a frame steps down, one level a draw, and
        // is then drawn at fewer frames and smaller; it steps back up once it keeps up.
        let mut steps = Pace::default();
        let budget = budget(Rate { num: 25, den: 1 }, 1);
        assert!(budget > Duration::from_micros(15_900) && budget < Duration::from_micros(16_100));
        steps.after(Duration::from_millis(30), budget, 0, 4);
        assert_eq!((steps.level, steps.every(), steps.shrink()), (1, 2, 1));
        assert!(!steps.due(31));
        assert!(steps.due(32));
        steps.after(Duration::from_millis(1), budget, 3, 4);
        assert_eq!((steps.level, steps.shrink()), (2, 2));
        for _ in 0..5 {
            steps.after(Duration::from_millis(30), budget, 0, 4);
        }
        assert_eq!((steps.level, steps.every()), (LAST_LEVEL, 3));
        for _ in 0..CALM {
            steps.after(Duration::from_millis(1), budget, 0, 4);
        }
        assert_eq!(steps.level, LAST_LEVEL - 1);
        // Smaller: half as large each side.
        assert_eq!(grid_size((3840, 2160), 1), (1920, 1080));
        assert_eq!(grid_size((3840, 2160), 2), (960, 540));
        assert_eq!(grid_size((1080, 1920), 1), (1080, 1920));
    }

    #[test]
    fn a_grid_that_is_not_due_is_not_drawn_and_the_picture_of_the_timeline_is_not_waited_on() {
        let project = project(4, 0);
        let mut grid = grid(2);
        grid.pace.level = 1;
        // Frame 31 is not drawn at level 1 while playing: the grid does nothing, at once.
        let begun = Instant::now();
        grid.draw(&Graphics::new(), &moment(&project, 31, true));
        assert!(begun.elapsed() < SETTLE, "took {:?}", begun.elapsed());
        assert_eq!(grid.told, None);
    }

    /// A project of `angles` angles, each a track `V{n}` of a whole copy `{name}-{n}.mp4` in
    /// `dir` of the film `facts` tell of, and a timeline `edit` of the size and rate of the films
    /// holding a clip `cut` of the first angle along the whole of them.
    fn of_films(
        dir: &std::path::Path,
        name: &str,
        facts: &clavilux_model::project::Facts,
        angles: usize,
    ) -> Arc<Project> {
        let video = facts.video.as_ref().expect("a film of picture");
        let rate = video.rate;
        let frames = facts.duration.ticks * i64::from(rate.num)
            / (i64::from(facts.duration.scale) * i64::from(rate.den));
        let mut project = Project::sample();
        let template = (*project.media[0]).clone();
        project.media = (0..angles)
            .map(|n| {
                let mut media = template.clone();
                media.id = format!("m{n}");
                media.path = dir
                    .join(format!("{name}-{n}.mp4"))
                    .to_string_lossy()
                    .into_owned();
                media.name = format!("{name}-{n}.mp4");
                media.facts = facts.clone();
                media.proxy = None;
                clavilux_model::Shared::new(media)
            })
            .collect();
        let mut container = Timeline::new("mc", "Multicam 1", rate);
        (container.width, container.height) = (video.width, video.height);
        let from = Time {
            ticks: 0,
            scale: facts.duration.scale,
        };
        container.tracks = (0..angles)
            .map(|n| {
                let clip = Clip::of_media(format!("c{n}"), format!("m{n}"), from, 0, frames);
                clavilux_model::Shared::new(
                    Track::new(format!("V{n}"), TrackKind::Video).with_clips(vec![clip]),
                )
            })
            .collect();
        container.multicam = Some(Multicam {
            angles: (0..angles)
                .map(|n| Angle {
                    name: format!("Cam {n}"),
                    video: Some(format!("V{n}")),
                    audio: None,
                })
                .collect(),
            sync: SyncBy::Timecode,
            bin: None,
        });
        let mut edit = Timeline::new("edit", "Edit", rate);
        (edit.width, edit.height) = (video.width, video.height);
        let cut = Clip::of_nested(
            "cut",
            "mc",
            "V0",
            Time {
                ticks: 0,
                scale: clavilux_model::footage::nested_scale(rate).unwrap(),
            },
            0,
            frames,
        );
        edit.tracks = clavilux_model::shared::shared(vec![
            Track::new("E1", TrackKind::Video).with_clips(vec![cut])
        ]);
        project.timelines = vec![container.into(), edit.into()];
        Arc::new(project)
    }

    /// How the grid keeps up while the timeline plays at 2脳2, 3脳3 and 4脳4, each cell a film of
    /// 1080p at 30 frames a second: of intra frames of HEVC, as the proxies are, and of H.264 with
    /// a key frame every 2 s, as media that is given no proxy is. A measurement for Q13 (whether
    /// 4脳4 may be offered), not a test; the picture of the timeline is not drawn beside it. Run it
    /// alone, in release, under the lock of the card:
    /// `cargo test --release --package clavilux-server --bin clavilux-engine -- --ignored
    /// --nocapture how_the_grid_keeps_up`.
    #[test]
    #[ignore = "a measure of time: run it on its own, in release, under the lock of the card"]
    #[allow(
        clippy::too_many_lines,
        clippy::cast_precision_loss,
        reason = "a measurement, printed"
    )]
    fn how_the_grid_keeps_up_while_playing() {
        let Some(ffmpeg) = crate::test_media::ffmpeg_program() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let films: [(&str, &[&str]); 2] = [
            (
                "hevc-intra",
                &[
                    "-c:v",
                    "libx265",
                    "-preset",
                    "ultrafast",
                    "-x265-params",
                    "keyint=1:log-level=error",
                ],
            ),
            (
                "h264-gop60",
                &["-c:v", "libx264", "-preset", "veryfast", "-g", "60"],
            ),
        ];
        for (name, codec) in films {
            let first = dir.path().join(format!("{name}-0.mp4"));
            let made = std::process::Command::new(ffmpeg)
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                ])
                .arg("testsrc2=size=1920x1080:rate=30:duration=12")
                .args(codec)
                .args(["-pix_fmt", "yuv420p"])
                .arg(&first)
                .status()
                .unwrap();
            assert!(made.success(), "{name} was not made");
            for n in 1..16 {
                std::fs::copy(&first, dir.path().join(format!("{name}-{n}.mp4"))).unwrap();
            }
            let facts = clavilux_media::probe(&first).unwrap();
            for side in [2_u8, 3, 4] {
                let project = of_films(dir.path(), name, &facts, cells(side));
                // Both timelines have the same rate and origin. A rounded tick must
                // not repeat or skip an angle frame and be counted as decoder lag.
                for frame in 0..=300 {
                    let now = moment(&project, frame, true);
                    let timeline = &project.timelines[now.timeline];
                    let angle = under(&project, timeline, &now.layers).unwrap();
                    assert_eq!(angle.frame, frame);
                }
                let mut grid = grid(side);
                let graphics = Graphics::new();
                // Paused at the first frame, as the viewer is opened: every cell read.
                for _ in 0..4 {
                    grid.draw(&graphics, &moment(&project, 0, false));
                }
                let paused_late = grid.told.as_ref().map_or(usize::MAX, |told| told.late);
                let frames = 300_i64;
                let mut costs = Vec::new();
                let (mut late_cells, mut late_draws) = (0_usize, 0_usize);
                let mut levels = [0_usize; 4];
                let begun = Instant::now();
                for frame in 1..=frames {
                    let at = begun + Duration::from_secs_f64(frame as f64 / 30.0);
                    if let Some(wait) = at.checked_duration_since(Instant::now()) {
                        std::thread::sleep(wait);
                    }
                    let now = moment(&project, frame, true);
                    if !grid.pace.due(frame) {
                        continue;
                    }
                    let drawing = Instant::now();
                    grid.draw(&graphics, &now);
                    costs.push(drawing.elapsed().as_secs_f64() * 1000.0);
                    let told = grid.told.as_ref().expect("the grid tells");
                    late_cells += told.late;
                    late_draws += usize::from(told.late > 0);
                    levels[usize::from(told.level.min(3))] += 1;
                }
                let behind = begun.elapsed().as_secs_f64() - frames as f64 / 30.0;
                costs.sort_by(f64::total_cmp);
                let mean = costs.iter().sum::<f64>() / costs.len().max(1) as f64;
                let p95 = costs
                    .get((costs.len() * 95 / 100).min(costs.len().saturating_sub(1)))
                    .copied()
                    .unwrap_or(0.0);
                let max = costs.last().copied().unwrap_or(0.0);
                eprintln!(
                    "grid {{\"film\":\"{name}\",\"side\":{side},\"cells\":{},\"frames\":{frames},\
                     \"drawn\":{},\"draw_ms_mean\":{mean:.2},\"draw_ms_p95\":{p95:.2},\
                     \"draw_ms_max\":{max:.2},\"late_cells\":{late_cells},\
                     \"draws_with_late\":{late_draws},\"levels\":{levels:?},\
                     \"level_at_end\":{},\"paused_late\":{paused_late},\
                     \"behind_s\":{behind:.3}}}",
                    cells(side),
                    costs.len(),
                    grid.pace.level,
                );
            }
        }
    }
}
