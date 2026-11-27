//! The lasso (photo spec §7.7, §8.4): a freehand outline dragged over the photo or, with the
//! option `polygon`, a polygon placed click by click; its line drawn while it is made, and
//! selected as it closes.
//!
//! As Photoshop's Lasso and Polygonal Lasso tools. Freehand, the points of the drag are taken,
//! each at least [`STEP`] device pixels from the one before it, and the release closes the
//! outline back to its first point. A polygon takes a point at each click, its line drawn on from
//! the last point to the pointer; a double click, a click within [`CLOSE`] device pixels of its
//! first point, or Enter closes it; Esc drops it. The keys held at the first press choose how it
//! is laid on the selection, over the option `mode` (Shift adds, Alt subtracts, both intersect).
//! A freehand press let go before it went `DRAG` device pixels, or a polygon closed on fewer than
//! three points, is a click: it drops the selection where it would replace it, and asks nothing
//! else.
//!
//! As it closes the tool answers a commit of the polygon (`super::marquee::commit_of`), its points
//! in output pixels (at most [`MOST_POINTS`], as `photo.select` takes them: more are thinned),
//! which its `finish` lays on the selection off the monitor's thread: one step.

use columbina_view::{Cursor, PointerKind};
use serde::Deserialize;
use serde_json::Value;

use super::marquee::{
    committed, device, ended, far, feathered, finite, on_picture, picture_of_output, pressed,
    redrawn, refused_options, released, thinned, Begun, Mode, Picked, Selecting, DRAG,
};
use super::{Action, Changed, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec};

/// How far, in device pixels, a point of a freehand lasso is at least from the one before it.
const STEP: f64 = 1.0;

/// How near, in device pixels, a click must be to the first point of a polygon to close it.
const CLOSE: f64 = 6.0;

/// How near, in device pixels, a click of a polygon is to its last point to be that point again,
/// not one of its own.
const SAME: f64 = 0.5;

/// How near, in output pixels, two points of a lasso are to be one.
const ONE: f64 = 1e-3;

/// The most points of a polygon of `photo.select`.
const MOST_POINTS: usize = 100_000;

/// The options of the lasso (spec §7.7): click by click or freehand, how it lays what it closes on
/// the selection, and how many pixels it feathers it by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Settings {
    polygon: bool,
    mode: Mode,
    feather: f64,
}

/// The options given (`photo.tool`, `photo.tool.set`), each where it is.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Given {
    #[serde(default)]
    polygon: Option<bool>,
    #[serde(default)]
    mode: Option<Mode>,
    #[serde(default)]
    feather: Option<f64>,
}

impl Settings {
    /// These, with the options of `given` (an object; null for none) in place of theirs.
    ///
    /// # Errors
    /// `given` is not an object of options of the lasso, or one of them is out of its bounds
    /// (`options`).
    fn merged(&self, given: &Value) -> Result<Settings, ToolRefusal> {
        if given.is_null() {
            return Ok(*self);
        }
        let given = Given::deserialize(given)
            .map_err(|error| refused_options(format!("the options of the lasso: {error}")))?;
        Ok(Settings {
            polygon: given.polygon.unwrap_or(self.polygon),
            mode: given.mode.unwrap_or(self.mode),
            feather: given
                .feather
                .map(|feather| feathered("lasso", feather))
                .transpose()?
                .unwrap_or(self.feather),
        })
    }
}

/// A lasso under way.
struct Trace {
    begun: Begun,
    /// How what it closes is laid on the selection, as the keys held at its first press chose it.
    mode: Mode,
    /// Its points, in output pixels: followed (freehand) or placed (a polygon).
    points: Vec<[f64; 2]>,
    /// Where the pointer is now.
    at: [f64; 2],
    /// Freehand, whether it went [`DRAG`] device pixels from its first point.
    moved: bool,
}

impl Trace {
    /// `at` taken as the next point of a freehand lasso, where it is [`STEP`] device pixels from
    /// the last (at `device` device pixels to an output pixel).
    fn through(&mut self, at: [f64; 2], device: f64) {
        if self
            .points
            .last()
            .is_none_or(|last| far(*last, at) * device >= STEP)
        {
            self.points.push(at);
        }
        if let Some(first) = self.points.first() {
            self.moved |= far(*first, at) * device >= DRAG;
        }
    }
}

/// The lasso bound (see the module).
struct Lasso {
    settings: Settings,
    trace: Option<Trace>,
}

impl Lasso {
    /// A press at `event` (the left button, on the photo as `begun` holds it), at `device` device
    /// pixels to an output pixel: a freehand lasso begins; a polygon begins, takes a point, or
    /// closes, asking what it closes on, if anything.
    fn press(&mut self, begun: Begun, event: &ToolEvent, device: f64) -> Option<Selecting> {
        let at = event.output;
        if !self.settings.polygon || self.trace.is_none() {
            self.trace = Some(Trace {
                begun,
                mode: Mode::held(event.shift, event.alt, self.settings.mode),
                points: vec![at],
                at,
                moved: false,
            });
            return None;
        }
        let trace = self.trace.as_mut()?;
        let first = trace.points.first().copied().unwrap_or(at);
        if event.clicks >= 2 || far(first, at) * device <= CLOSE {
            return self.close();
        }
        trace.at = at;
        if trace
            .points
            .last()
            .is_none_or(|last| far(*last, at) * device > SAME)
        {
            trace.points.push(at);
        }
        None
    }

    /// The pointer moved to `event`: a freehand lasso takes its point, a polygon's line follows
    /// it. Whether a lasso is under way.
    fn follow(&mut self, event: &ToolEvent, device: f64) -> bool {
        let polygon = self.settings.polygon;
        let Some(trace) = self.trace.as_mut() else {
            return false;
        };
        if finite(event.output) {
            trace.at = event.output;
            if !polygon {
                trace.through(event.output, device);
            }
        }
        true
    }

    /// A release at `event` (or the view losing the pointer): a freehand lasso closes, asking what
    /// it closes on, if anything; a polygon goes on.
    fn release(&mut self, event: &ToolEvent, device: f64) -> Option<Selecting> {
        if self.settings.polygon {
            return None;
        }
        let mut trace = self.trace.take()?;
        if finite(event.output) {
            trace.through(event.output, device);
        }
        let points = distinct(&trace.points);
        let picked = if trace.moved && points.len() >= 3 {
            Picked::Polygon(thinned(&points, MOST_POINTS))
        } else {
            Picked::Nothing
        };
        ended(trace.begun, picked, trace.mode, self.settings.feather, true)
    }

    /// The polygon under way closed (a double click, a click on its first point, Enter): what it
    /// asks, if anything.
    fn close(&mut self) -> Option<Selecting> {
        let trace = self.trace.take()?;
        let points = distinct(&trace.points);
        let picked = if points.len() >= 3 {
            Picked::Polygon(thinned(&points, MOST_POINTS))
        } else {
            Picked::Nothing
        };
        ended(trace.begun, picked, trace.mode, self.settings.feather, true)
    }

    /// Esc: the lasso under way dropped. Whether there was one.
    fn dropped(&mut self) -> bool {
        self.trace.take().is_some()
    }

    /// What it draws, in output pixels: its line, through its points on to the pointer, and the
    /// first point of a polygon, where a click closes it.
    fn line(&self) -> Option<(Vec<[f64; 2]>, Option<[f64; 2]>)> {
        let trace = self.trace.as_ref()?;
        let mut line = trace.points.clone();
        if line.last().is_some_and(|last| far(*last, trace.at) > ONE) {
            line.push(trace.at);
        }
        let first = if self.settings.polygon {
            trace.points.first().copied()
        } else {
            None
        };
        Some((line, first))
    }
}

/// `points` without a point where the one before it is, nor a last one where the first is.
fn distinct(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut kept: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for point in points {
        if kept.last().is_none_or(|last| far(*last, *point) > ONE) {
            kept.push(*point);
        }
    }
    let closed = kept.len() > 1
        && kept
            .first()
            .zip(kept.last())
            .is_some_and(|(first, last)| far(*first, *last) <= ONE);
    if closed {
        kept.pop();
    }
    kept
}

impl Tool for Lasso {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        let density = device(context);
        match event.kind {
            PointerKind::Down => {
                if !pressed(event) {
                    return Ok(Changed::Nothing);
                }
                let begun = Begun::of(context)?;
                Ok(self
                    .press(begun, event, density)
                    .map_or(Changed::Marks, committed))
            }
            PointerKind::Move => Ok(redrawn(self.follow(event, density))),
            PointerKind::Up | PointerKind::Cancel => Ok(if released(event) {
                self.release(event, density)
                    .map_or(Changed::Marks, committed)
            } else {
                Changed::Nothing
            }),
            PointerKind::Wheel => Ok(Changed::Nothing),
        }
    }

    fn options(
        &mut self,
        _context: &mut ToolContext<'_>,
        options: &Value,
    ) -> Result<Changed, ToolRefusal> {
        let settings = self.settings.merged(options)?;
        // A lasso under way is of one kind: changing the kind drops it.
        let dropped = settings.polygon != self.settings.polygon && self.dropped();
        self.settings = settings;
        Ok(redrawn(dropped || self.trace.is_some()))
    }

    fn action(
        &mut self,
        _context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal> {
        Ok(match action {
            Action::Cancel => redrawn(self.dropped()),
            Action::Commit if self.settings.polygon && self.trace.is_some() => {
                self.close().map_or(Changed::Marks, committed)
            }
            Action::Reset => {
                self.settings = Settings::default();
                redrawn(self.dropped())
            }
            Action::Commit | Action::ClearSource => Changed::Nothing,
        })
    }

    fn marks(&self, context: &ToolContext<'_>) -> ToolMarks {
        let Some((line, first)) = self.line() else {
            return ToolMarks::default();
        };
        ToolMarks {
            lines: vec![on_picture(&line, context.framing, context.legs)],
            dots: first.map_or_else(Vec::new, |first| {
                vec![picture_of_output(first, context.framing, context.legs)]
            }),
            ..ToolMarks::default()
        }
    }

    fn cursor(&self) -> Cursor {
        Cursor::Crosshair
    }
}

/// The lasso of `spec`, its options merged over its defaults (spec §7.7).
///
/// # Errors
/// An option is not one of the lasso's, or is out of its bounds (`options`).
pub fn make(spec: &ToolSpec, _context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    Ok(Box::new(Lasso {
        settings: Settings::default().merged(&spec.options)?,
        trace: None,
    }))
}
