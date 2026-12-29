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

use clavilux_view::{Cursor, PointerKind};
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

/// What a lasso under way draws, in output pixels: its line, and the first point of a polygon
/// (a named type, as clippy's `type_complexity` counts the whole of it as too much for a return
/// type).
type Drawn = (Vec<[f64; 2]>, Option<[f64; 2]>);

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
        if self.settings.polygon && self.trace.is_none() && event.clicks >= 2 {
            return None;
        }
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
    fn line(&self) -> Option<Drawn> {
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
            PointerKind::Wheel | PointerKind::Leave | PointerKind::Discard => Ok(Changed::Nothing),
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

#[cfg(test)]
mod tests {
    //! The lasso held to what it is: a polygon closes on a click on its first point, or by a
    //! double click or Enter, laid on the selection by the keys of its first press, its line drawn
    //! from its points on to the pointer and its first point marked; Esc drops it; a freehand
    //! lasso selects the polygon of the points dragged through, each a device pixel from the last;
    //! a click drops the selection where it replaces it, and a polygon closed on fewer than three
    //! points is one; the options merge and are refused out of their bounds; and, on a card, the
    //! polygon lasso bound marks its first point, commits as Enter closes it, and is dropped where
    //! it is made freehand.
    //!
    //! The test that binds the lasso needs a graphics card (or the software adapter of the
    //! system): without one it is skipped (`clavilux_compose::gpu_for_tests`).
    //!
    //! No bound of this file is a guess: its points are whole or halves, which the frame of no
    //! change takes back as they are.

    use clavilux_model::Frame;
    use clavilux_pixels::Digest;
    use serde_json::json;

    use super::*;
    use crate::photo::tools::marquee::tests::{begun, down, event, hash, moved, up, Fixture};
    use crate::photo::tools::Paint;

    /// A polygon lasso, none under way.
    fn polygon() -> Lasso {
        Lasso {
            settings: Settings {
                polygon: true,
                ..Settings::default()
            },
            trace: None,
        }
    }

    /// A freehand lasso, none under way.
    fn freehand() -> Lasso {
        Lasso {
            settings: Settings::default(),
            trace: None,
        }
    }

    #[test]
    fn a_polygon_lasso_closes_on_its_first_point() {
        let mut lasso = polygon();
        let device = 2.0;
        assert_eq!(lasso.press(begun(None), &down([10.0, 10.0]), device), None);
        assert!(lasso.follow(&moved([40.0, 12.0]), device));
        // Its line runs from its points on to the pointer, and its first point is marked.
        assert_eq!(
            lasso.line(),
            Some((vec![[10.0, 10.0], [40.0, 12.0]], Some([10.0, 10.0])))
        );
        assert_eq!(lasso.press(begun(None), &down([60.0, 12.0]), device), None);
        assert_eq!(lasso.press(begun(None), &down([40.0, 50.0]), device), None);
        assert_eq!(
            lasso.line(),
            Some((
                vec![[10.0, 10.0], [60.0, 12.0], [40.0, 50.0]],
                Some([10.0, 10.0])
            ))
        );
        // A click under three device pixels from its first point closes it, and is no point of
        // its own.
        let asked = lasso
            .press(begun(None), &down([11.0, 11.0]), device)
            .expect("closed");
        assert_eq!(
            asked.picked,
            Picked::Polygon(vec![[10.0, 10.0], [60.0, 12.0], [40.0, 50.0]])
        );
        assert_eq!(asked.mode, Mode::Replace);
        assert_eq!(lasso.line(), None);
        // A click farther from it is a point of the polygon.
        lasso.press(begun(None), &down([10.0, 10.0]), device);
        lasso.press(begun(None), &down([60.0, 12.0]), device);
        assert_eq!(lasso.press(begun(None), &down([14.0, 10.0]), device), None);
        assert_eq!(
            lasso.line(),
            Some((
                vec![[10.0, 10.0], [60.0, 12.0], [14.0, 10.0]],
                Some([10.0, 10.0])
            ))
        );
    }

    #[test]
    fn a_double_click_or_enter_closes_a_polygon_lasso_laid_by_the_keys_of_its_first_press() {
        let mut lasso = polygon();
        lasso.press(
            begun(None),
            &event(PointerKind::Down, [10.0, 10.0], true, false),
            1.0,
        );
        // The keys of a later click do not change how it is laid.
        lasso.press(
            begun(None),
            &event(PointerKind::Down, [80.0, 10.0], false, true),
            1.0,
        );
        lasso.press(begun(None), &down([80.0, 60.0]), 1.0);
        let double = ToolEvent {
            clicks: 2,
            ..down([80.0, 60.0])
        };
        let asked = lasso.press(begun(None), &double, 1.0).expect("closed");
        assert_eq!(
            asked.picked,
            Picked::Polygon(vec![[10.0, 10.0], [80.0, 10.0], [80.0, 60.0]])
        );
        assert_eq!(asked.mode, Mode::Add);
        assert_eq!(lasso.line(), None);
        // Enter closes one as well; with no polygon under way, there is nothing to close.
        for at in [[10.0, 10.0], [80.0, 10.0], [80.0, 60.0]] {
            lasso.press(begun(None), &down(at), 1.0);
        }
        assert_eq!(
            lasso.close().expect("closed").picked,
            Picked::Polygon(vec![[10.0, 10.0], [80.0, 10.0], [80.0, 60.0]])
        );
        assert_eq!(lasso.close(), None);
    }

    #[test]
    fn esc_drops_a_lasso_under_way_and_a_click_drops_the_selection_where_it_replaces_it() {
        let mut lasso = polygon();
        lasso.press(begun(None), &down([10.0, 10.0]), 1.0);
        lasso.press(begun(None), &down([80.0, 10.0]), 1.0);
        assert!(lasso.dropped());
        assert!(!lasso.dropped());
        assert_eq!(lasso.line(), None);
        // A polygon closed on fewer than three points is a click: it drops the selection.
        lasso.press(begun(Some(hash(3))), &down([10.0, 10.0]), 1.0);
        lasso.press(begun(Some(hash(3))), &down([80.0, 10.0]), 1.0);
        let dropped = lasso
            .press(begun(Some(hash(3))), &down([10.5, 10.0]), 1.0)
            .expect("closed");
        assert_eq!(dropped.picked, Picked::Nothing);
        // So is a freehand press let go before it went three device pixels; where it would take
        // from the selection, it asks nothing.
        let mut lasso = freehand();
        lasso.press(begun(Some(hash(3))), &down([10.0, 10.0]), 1.0);
        assert_eq!(
            lasso
                .release(&up([11.0, 10.0]), 1.0)
                .expect("dropped")
                .picked,
            Picked::Nothing
        );
        lasso.press(
            begun(Some(hash(3))),
            &event(PointerKind::Down, [10.0, 10.0], false, true),
            1.0,
        );
        assert_eq!(
            lasso.release(&event(PointerKind::Up, [10.0, 10.0], false, true), 1.0),
            None
        );
        // Only the commit can tell whether the selection is still empty.
        lasso.press(begun(None), &down([10.0, 10.0]), 1.0);
        let clear = lasso.release(&up([10.0, 10.0]), 1.0).expect("clear");
        assert_eq!(clear.mode, Mode::Replace);
        assert_eq!(clear.picked, Picked::Nothing);
    }

    #[test]
    fn a_freehand_lasso_selects_the_polygon_of_the_points_dragged_through() {
        let mut lasso = freehand();
        assert_eq!(lasso.press(begun(None), &down([10.0, 10.0]), 1.0), None);
        for at in [[10.5, 10.0], [30.0, 10.0], [30.0, 30.0], [10.0, 30.0]] {
            assert!(lasso.follow(&moved(at), 1.0));
        }
        // A point half a device pixel from the last is not taken; the line runs on to the pointer.
        assert_eq!(
            lasso.line(),
            Some((
                vec![[10.0, 10.0], [30.0, 10.0], [30.0, 30.0], [10.0, 30.0]],
                None
            ))
        );
        let asked = lasso
            .release(&up([10.0, 30.0]), 1.0)
            .expect("a drag selects");
        assert_eq!(
            asked.picked,
            Picked::Polygon(vec![[10.0, 10.0], [30.0, 10.0], [30.0, 30.0], [10.0, 30.0]])
        );
        assert_eq!(asked.mode, Mode::Replace);
        assert_eq!(lasso.line(), None);
        // At two device pixels to an output pixel, half an output pixel is a device pixel.
        lasso.press(begun(None), &down([10.0, 10.0]), 2.0);
        lasso.follow(&moved([10.5, 10.0]), 2.0);
        assert_eq!(lasso.line(), Some((vec![[10.0, 10.0], [10.5, 10.0]], None)));
    }

    #[test]
    fn the_options_of_the_lasso_are_merged_over_its_own_and_refused_out_of_their_bounds() {
        let settings = Settings::default()
            .merged(&json!({"polygon": true, "feather": 2.5}))
            .unwrap();
        assert_eq!(
            settings,
            Settings {
                polygon: true,
                mode: Mode::Replace,
                feather: 2.5,
            }
        );
        assert_eq!(
            settings.merged(&json!({"mode": "add"})).unwrap(),
            Settings {
                mode: Mode::Add,
                ..settings
            }
        );
        assert_eq!(settings.merged(&Value::Null).unwrap(), settings);
        for wrong in [
            json!({"polygon": "yes"}),
            json!({"feather": -0.5}),
            json!({"mode": "or"}),
            json!({"shape": "rect"}),
        ] {
            assert_eq!(
                settings.merged(&wrong).unwrap_err().reason,
                "options",
                "{wrong}"
            );
        }
    }

    #[test]
    fn the_polygon_lasso_bound_marks_its_first_point_and_commits_as_enter_closes_it() {
        let Some(mut fixture) = Fixture::new((120, 80), &Frame::default(), |_, _| [90, 90, 90])
        else {
            return;
        };
        let spec = ToolSpec {
            kind: "lasso".into(),
            layer: None,
            paint: Paint::Pixels,
            name: None,
            options: json!({"polygon": true}),
        };
        let mut tool = make(&spec, &mut fixture.context()).unwrap();
        assert_eq!(tool.cursor(), Cursor::Crosshair);
        for at in [[10.0, 10.0], [80.0, 10.0], [80.0, 60.0]] {
            let pressed = tool.pointer(&mut fixture.context(), &down(at)).unwrap();
            assert!(matches!(pressed, Changed::Marks));
            tool.pointer(&mut fixture.context(), &up(at)).unwrap();
        }
        tool.pointer(&mut fixture.context(), &moved([40.0, 70.0]))
            .unwrap();
        let marks = tool.marks(&fixture.context());
        assert_eq!(
            marks.lines,
            [vec![[10.0, 10.0], [80.0, 10.0], [80.0, 60.0], [40.0, 70.0]]]
        );
        assert_eq!(marks.dots, [[10.0, 10.0]]);
        let entered = tool.action(&mut fixture.context(), Action::Commit).unwrap();
        let Changed::Commit(commit) = entered else {
            panic!("Enter closes the polygon");
        };
        assert_eq!(commit.staged, [] as [Digest; 0]);
        assert_eq!(tool.marks(&fixture.context()), ToolMarks::default());
        // A polygon under way is dropped where the lasso is made freehand.
        tool.pointer(&mut fixture.context(), &down([10.0, 10.0]))
            .unwrap();
        let changed = tool
            .options(&mut fixture.context(), &json!({"polygon": false}))
            .unwrap();
        assert!(matches!(changed, Changed::Marks));
        assert_eq!(tool.marks(&fixture.context()), ToolMarks::default());
    }
}
