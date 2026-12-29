//! The free transform tool (photo spec §7.7): a box about a pixel layer (the rectangle of its
//! pixels that are not transparent, as its transform lays it on the picture) with handles at its
//! corners and at the middles of its edges. A handle dragged scales the layer about the handle
//! across from it (an edge's along one axis), Shift keeping its aspect (freeing it where
//! `keep_aspect` is set); a drag outside the box turns it about its middle (by 15 degrees with
//! Shift), and one inside moves it (along an axis with Shift). Each drag is shown through a
//! pending look; Enter applies the transform as one `set_layer` of the layer's content, one step,
//! and Esc puts the layer back as it was. The marks show the box and its handles.

use clavilux_model::layers::{Affine, LayerContent};
use clavilux_view::{Cursor, PointerKind};
use serde_json::Value;

use super::fill::{bad_option, entries, finite, flag_of, is_left, picture_box, refused};
use super::move_layer::{
    along_axis, dirty_of, pending_look, shown_layer, transform_of, with_transform, Boxes, Planned,
    Seen, Step,
};
use super::{Action, Changed, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec};

/// How near to a handle a pointer grabs it, in device pixels of the view.
const REACH: f64 = 8.0;

/// The least that a scale is, either way: a handle dragged onto the one across from it squashes
/// the layer to a hundredth, not to nothing.
const LEAST_SCALE: f64 = 1.0e-2;

/// The step that Shift turns a layer by, in degrees.
const TURN_STEP: f64 = 15.0;

/// The free transform of `spec`'s layer, a pixel layer.
///
/// # Errors
/// No layer is given, or there is none such (`layer`); it is not a pixel layer (`layer_kind`); it
/// is locked (`layer_locked`); its pixels cannot be read (`missing_pixels`, `pixels`); an option
/// is not one that it takes (`options`).
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    let layer = spec
        .layer
        .clone()
        .ok_or_else(|| refused("layer", "free transform works on a pixel layer: choose one"))?;
    let keep_aspect = keep_of(&spec.options, false)?;
    Ok(Box::new(Transform::new(
        layer,
        keep_aspect,
        &Seen::of(context),
    )?))
}

/// The free transform tool bound.
pub struct Transform {
    /// The layer it transforms.
    layer: String,
    /// Whether a handle keeps the aspect of the layer without Shift (and frees it with Shift).
    keep_aspect: bool,
    boxes: Boxes,
    /// What the transform starts from.
    base: Base,
    /// The transform as the tool would leave it.
    current: Affine,
    /// The drag, while there is one.
    grab: Option<Grab>,
    /// The rectangle of the picture that the layer covers in the last pending look; none while
    /// nothing is pending.
    shown: Option<[f64; 4]>,
}

/// The layer as a transform starts from it.
struct Base {
    /// The place of the current version, and the layer's content as it was shown.
    version: usize,
    content: LayerContent,
    /// Its transform, and the rectangle of its pixels that are not transparent (its own pixels).
    transform: Affine,
    bounds: [f64; 4],
}

/// A drag of the box.
struct Grab {
    grip: Grip,
    /// The transform at the down, and where the down was (picture pixels at the layer's place).
    start: Affine,
    down: [f64; 2],
}

/// What a drag of the box grabbed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grip {
    /// A corner: top left, top right, bottom right, bottom left.
    Corner(usize),
    /// The middle of an edge: top, right, bottom, left.
    Edge(usize),
    /// Inside the box: it moves.
    Inside,
    /// Outside the box: it turns.
    Outside,
}

impl Transform {
    /// The free transform of layer `layer` of the photo that `seen` shows.
    fn new(layer: String, keep_aspect: bool, seen: &Seen<'_>) -> Result<Transform, ToolRefusal> {
        let mut boxes = Boxes::default();
        let base = based(seen, &layer, &mut boxes)?;
        Ok(Transform {
            current: base.transform,
            layer,
            keep_aspect,
            boxes,
            base,
            grab: None,
            shown: None,
        })
    }

    /// The layer read again where nothing is pending or dragged: an undo or a change of the page
    /// moves the box with it.
    fn refresh(&mut self, seen: &Seen<'_>) -> Result<(), ToolRefusal> {
        if self.grab.is_some() || self.shown.is_some() {
            return Ok(());
        }
        self.base = based(seen, &self.layer, &mut self.boxes)?;
        self.current = self.base.transform;
        Ok(())
    }

    /// What a pointer does.
    fn pointed(&mut self, seen: &Seen<'_>, event: &ToolEvent) -> Result<Step, ToolRefusal> {
        match event.kind {
            PointerKind::Down => {
                self.refresh(seen)?;
                if !is_left(event) || !finite(event.at_target) {
                    return Ok(Step::Nothing);
                }
                let reach = REACH / per_picture(seen.device_per_picture);
                self.grab = Some(Grab {
                    grip: grip_at(&self.current, self.base.bounds, event.at_target, reach),
                    start: self.current,
                    down: event.at_target,
                });
                Ok(Step::Nothing)
            }
            PointerKind::Move => {
                // While nothing is held the box follows the layer as the pointer goes over it (an
                // undo moves it); a layer that cannot be read is refused at the next press.
                if self.grab.is_none() {
                    let _ = self.refresh(seen);
                }
                self.drag(seen, event)
            }
            PointerKind::Up | PointerKind::Cancel => {
                let step = self.drag(seen, event)?;
                let held = self.grab.take().is_some();
                Ok(match step {
                    Step::Nothing if held => Step::Marks,
                    other => other,
                })
            }
            PointerKind::Wheel | PointerKind::Leave | PointerKind::Discard => Ok(Step::Nothing),
        }
    }

    /// The drag gone on: the layer shown as the drag transforms it.
    fn drag(&mut self, seen: &Seen<'_>, event: &ToolEvent) -> Result<Step, ToolRefusal> {
        let Some(grab) = &self.grab else {
            return Ok(Step::Nothing);
        };
        if !finite(event.at_target) {
            return Ok(Step::Nothing);
        }
        let keep = self.keep_aspect != event.shift;
        let Some(transform) = dragged(
            grab.grip,
            &grab.start,
            self.base.bounds,
            [grab.down, event.at_target],
            keep,
            event.shift,
        ) else {
            return Ok(Step::Nothing);
        };
        if transform == self.current {
            return Ok(Step::Nothing);
        }
        let content = with_transform(&self.base.content, transform);
        let look = pending_look(seen, &self.layer, &content)?;
        let before = self
            .shown
            .unwrap_or_else(|| picture_box(&self.base.transform, self.base.bounds));
        let now = picture_box(&transform, self.base.bounds);
        self.current = transform;
        self.shown = Some(now);
        Ok(Step::Pending {
            look: Box::new(look),
            dirty: dirty_of(&[before, now]),
        })
    }

    /// What an action does: Enter applies, Esc puts back.
    fn acted(&mut self, seen: &Seen<'_>, action: Action) -> Step {
        match action {
            Action::Commit => self.commit(seen),
            Action::Cancel => {
                self.grab = None;
                if self.shown.take().is_none() {
                    return Step::Nothing;
                }
                self.current = self.base.transform;
                Step::Marks
            }
            Action::Reset => {
                self.keep_aspect = false;
                Step::Nothing
            }
            Action::ClearSource => Step::Nothing,
        }
    }

    /// The transform applied: one `set_layer` of the layer's content. The tool goes on from the
    /// layer as it leaves it.
    fn commit(&mut self, seen: &Seen<'_>) -> Step {
        self.grab = None;
        if self.shown.take().is_none() {
            return Step::Nothing;
        }
        if self.current == self.base.transform {
            return Step::Commit(Planned::nothing());
        }
        let after = with_transform(&self.base.content, self.current);
        let planned = Planned::set(
            seen.photo,
            self.base.version,
            &self.layer,
            &self.base.content,
            &after,
        );
        self.base.content = after;
        self.base.transform = self.current;
        Step::Commit(planned)
    }

    /// The box and its handles, in picture pixels.
    fn box_marks(&self) -> ToolMarks {
        let laid = |point: [f64; 2]| {
            let (across, down) = self.current.apply((point[0], point[1]));
            [across, down]
        };
        let at_corners = corners(self.base.bounds).map(laid);
        let at_middles = middles(self.base.bounds).map(laid);
        let mut outline = at_corners.to_vec();
        outline.push(at_corners[0]);
        let handles = at_corners
            .iter()
            .zip(&at_middles)
            .flat_map(|(corner, middle)| [*corner, *middle])
            .collect();
        ToolMarks {
            lines: vec![outline],
            handles,
            ..ToolMarks::default()
        }
    }
}

impl Tool for Transform {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        let step = self.pointed(&Seen::of(context), event)?;
        Ok(step.changed(context.serial))
    }

    fn options(
        &mut self,
        _context: &mut ToolContext<'_>,
        options: &Value,
    ) -> Result<Changed, ToolRefusal> {
        self.keep_aspect = keep_of(options, self.keep_aspect)?;
        Ok(Changed::Nothing)
    }

    fn action(
        &mut self,
        context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal> {
        let step = self.acted(&Seen::of(context), action);
        Ok(step.changed(context.serial))
    }

    fn marks(&self, _context: &ToolContext<'_>) -> ToolMarks {
        self.box_marks()
    }

    fn cursor(&self) -> Cursor {
        Cursor::Move
    }
}

/// The layer `layer` of the photo that `seen` shows as a transform starts from it.
fn based(seen: &Seen<'_>, layer: &str, boxes: &mut Boxes) -> Result<Base, ToolRefusal> {
    let (version, content) = shown_layer(seen, layer)?;
    let bounds = boxes.of(seen.store, &content)?;
    Ok(Base {
        version,
        transform: transform_of(&content),
        bounds,
        content,
    })
}

/// The option `keep_aspect` of `options`; `held` where it is not given.
fn keep_of(options: &Value, held: bool) -> Result<bool, ToolRefusal> {
    let mut keep = held;
    for (name, value) in entries(options)?.into_iter().flatten() {
        if name != "keep_aspect" {
            return Err(bad_option(name));
        }
        keep = flag_of(value, name)?;
    }
    Ok(keep)
}

/// Device pixels per picture pixel, 1 where the monitor tells none that can be used.
fn per_picture(device_per_picture: f64) -> f64 {
    if device_per_picture.is_finite() && device_per_picture > 0.0 {
        device_per_picture
    } else {
        1.0
    }
}

/// The corners of `bounds` (`[x0, y0, x1, y1]`): top left, top right, bottom right, bottom left.
fn corners(bounds: [f64; 4]) -> [[f64; 2]; 4] {
    [
        [bounds[0], bounds[1]],
        [bounds[2], bounds[1]],
        [bounds[2], bounds[3]],
        [bounds[0], bounds[3]],
    ]
}

/// The middles of the edges of `bounds`: top, right, bottom, left.
fn middles(bounds: [f64; 4]) -> [[f64; 2]; 4] {
    let across = f64::midpoint(bounds[0], bounds[2]);
    let down = f64::midpoint(bounds[1], bounds[3]);
    [
        [across, bounds[1]],
        [bounds[2], down],
        [across, bounds[3]],
        [bounds[0], down],
    ]
}

/// What a down at `point` (picture pixels) grabs of the box of `bounds` (the layer's own pixels)
/// laid by `transform`: the nearest corner within `reach` of it, else the nearest middle of an
/// edge within reach, else the inside or the outside of the box.
fn grip_at(transform: &Affine, bounds: [f64; 4], point: [f64; 2], reach: f64) -> Grip {
    if let Some(at) = nearest(corners(bounds), transform, point, reach) {
        return Grip::Corner(at);
    }
    if let Some(at) = nearest(middles(bounds), transform, point, reach) {
        return Grip::Edge(at);
    }
    let inside = transform.inverse().is_some_and(|back| {
        let (across, down) = back.apply((point[0], point[1]));
        (bounds[0]..=bounds[2]).contains(&across) && (bounds[1]..=bounds[3]).contains(&down)
    });
    if inside {
        Grip::Inside
    } else {
        Grip::Outside
    }
}

/// The place among `handles` (the layer's own pixels, laid by `transform`) of the one nearest to
/// `point` (picture pixels) within `reach` of it; none where none is.
fn nearest(
    handles: [[f64; 2]; 4],
    transform: &Affine,
    point: [f64; 2],
    reach: f64,
) -> Option<usize> {
    let mut found: Option<(usize, f64)> = None;
    for (at, handle) in handles.iter().enumerate() {
        let (across, down) = transform.apply((handle[0], handle[1]));
        let distance = (across - point[0]).hypot(down - point[1]);
        if distance <= reach && found.is_none_or(|(_, best)| distance < best) {
            found = Some((at, distance));
        }
    }
    found.map(|(at, _)| at)
}

/// The transform that a drag of `grip` along `way` (from its down to the pointer now, picture
/// pixels at the layer's place) makes of `start`, the box of the layer being `bounds` (its own
/// pixels): a corner scales about the corner across from it, an edge along its axis about the
/// middle of the edge across, `keep` keeping the aspect; the inside moves, `snap` along an axis;
/// the outside turns about the middle of the box, `snap` by 15 degrees. None where it would
/// squash the layer to nothing, or past what a transform may be.
fn dragged(
    grip: Grip,
    start: &Affine,
    bounds: [f64; 4],
    way: [[f64; 2]; 2],
    keep: bool,
    snap: bool,
) -> Option<Affine> {
    let [down, now] = way;
    let made = match grip {
        Grip::Inside => {
            let by = [now[0] - down[0], now[1] - down[1]];
            let by = if snap { along_axis(by) } else { by };
            start.then(&Affine([1.0, 0.0, 0.0, 1.0, by[0], by[1]]))
        }
        Grip::Outside => {
            let centre = start.apply((
                f64::midpoint(bounds[0], bounds[2]),
                f64::midpoint(bounds[1], bounds[3]),
            ));
            let mut angle = (now[1] - centre.1).atan2(now[0] - centre.0)
                - (down[1] - centre.1).atan2(down[0] - centre.0);
            if snap {
                let step = TURN_STEP.to_radians();
                angle = (angle / step).round() * step;
            }
            start.then(&turned(centre, angle))
        }
        Grip::Corner(at) => {
            let back = start.inverse()?;
            let handles = corners(bounds);
            let (grabbed, anchor) = (handles[at % 4], handles[(at + 2) % 4]);
            let moved = moved_on_layer(&back, grabbed, way);
            let mut scale = [
                ratio(moved[0] - anchor[0], grabbed[0] - anchor[0]),
                ratio(moved[1] - anchor[1], grabbed[1] - anchor[1]),
            ];
            if keep {
                let most = scale[0].abs().max(scale[1].abs());
                scale = [most.copysign(scale[0]), most.copysign(scale[1])];
            }
            scaled_about(anchor, scale).then(start)
        }
        Grip::Edge(at) => {
            let back = start.inverse()?;
            let handles = middles(bounds);
            let (grabbed, anchor) = (handles[at % 4], handles[(at + 2) % 4]);
            let moved = moved_on_layer(&back, grabbed, way);
            // The top and the bottom edges (0, 2) move along y, the right and the left along x.
            let axis = usize::from(at % 2 == 0);
            let along = ratio(moved[axis] - anchor[axis], grabbed[axis] - anchor[axis]);
            let mut scale = [1.0, 1.0];
            scale[axis] = along;
            if keep {
                scale[1 - axis] = along.abs();
            }
            scaled_about(anchor, scale).then(start)
        }
    };
    made.check().is_ok().then_some(made)
}

/// Where the handle at `grabbed` (the layer's own pixels) is taken by a drag along `way` (picture
/// pixels), in the layer's own pixels: it moves as the pointer does.
fn moved_on_layer(back: &Affine, grabbed: [f64; 2], way: [[f64; 2]; 2]) -> [f64; 2] {
    let from = back.apply((way[0][0], way[0][1]));
    let to = back.apply((way[1][0], way[1][1]));
    [grabbed[0] + to.0 - from.0, grabbed[1] + to.1 - from.1]
}

/// `part` over `whole`, a scale: 1 where `whole` is nothing, and [`LEAST_SCALE`] at least either
/// way.
fn ratio(part: f64, whole: f64) -> f64 {
    if whole.abs() < 1.0e-9 {
        return 1.0;
    }
    let scale = part / whole;
    if scale.abs() < LEAST_SCALE {
        LEAST_SCALE.copysign(scale)
    } else {
        scale
    }
}

/// The scale of `scale` (across, down) about `anchor`.
fn scaled_about(anchor: [f64; 2], scale: [f64; 2]) -> Affine {
    Affine([
        scale[0],
        0.0,
        0.0,
        scale[1],
        anchor[0] * (1.0 - scale[0]),
        anchor[1] * (1.0 - scale[1]),
    ])
}

/// The turn by `angle` (radians, clockwise on the picture, whose y is down) about `centre`.
fn turned(centre: (f64, f64), angle: f64) -> Affine {
    let (sin, cos) = angle.sin_cos();
    Affine([
        cos,
        sin,
        -sin,
        cos,
        centre.0 - (cos * centre.0 - sin * centre.1),
        centre.1 - (sin * centre.0 + cos * centre.1),
    ])
}

#[cfg(test)]
mod tests {
    //! Bounds guessed until the tests are run (spec §0.2), each with why:
    //!
    //! | bound | value | why |
    //! |---|---|---|
    //! | `CLOSE` | 1e-9 | the maps are of a few products and sums of numbers of a few digits |

    use clavilux_model::layers::{Affine, LayerContent};
    use clavilux_pixels::Store;
    use clavilux_view::PointerKind;

    use super::{dragged, grip_at, Grip, Transform};
    use crate::photo::tools::fill::tests::{applied, layer_of};
    use crate::photo::tools::move_layer::tests::{event, seen, square_project};
    use crate::photo::tools::move_layer::{with_transform, Step};
    use crate::photo::tools::Action;

    /// How near two coefficients of a map are taken to be the same (a guess: see the table).
    const CLOSE: f64 = 1.0e-9;

    /// A box of 100 × 50 pixels from the origin.
    const BOX: [f64; 4] = [0.0, 0.0, 100.0, 50.0];

    /// Whether `got` is `want`, coefficient by coefficient.
    fn same(got: Option<Affine>, want: Affine) -> bool {
        got.is_some_and(|got| {
            got.0
                .iter()
                .zip(want.0)
                .all(|(got, want)| (got - want).abs() < CLOSE)
        })
    }

    #[test]
    fn a_corner_dragged_scales_the_layer_about_the_corner_across_from_it() {
        let way = [[100.0, 50.0], [150.0, 100.0]];
        let free = dragged(Grip::Corner(2), &Affine::IDENTITY, BOX, way, false, false);
        assert!(
            same(free, Affine([1.5, 0.0, 0.0, 2.0, 0.0, 0.0])),
            "{free:?}"
        );
        // With Shift, the larger of the two scales both ways.
        let kept = dragged(Grip::Corner(2), &Affine::IDENTITY, BOX, way, true, false);
        assert!(
            same(kept, Affine([2.0, 0.0, 0.0, 2.0, 0.0, 0.0])),
            "{kept:?}"
        );
        // The top left corner, about the bottom right one; the box moved first by its transform.
        let moved = Affine([1.0, 0.0, 0.0, 1.0, 10.0, 20.0]);
        let left = dragged(
            Grip::Corner(0),
            &moved,
            BOX,
            [[10.0, 20.0], [60.0, 45.0]],
            false,
            false,
        );
        assert!(
            same(left, Affine([0.5, 0.0, 0.0, 0.5, 60.0, 45.0])),
            "{left:?}"
        );
    }

    #[test]
    fn an_edge_dragged_scales_the_layer_one_way_and_with_shift_both() {
        let way = [[100.0, 25.0], [200.0, 40.0]];
        let free = dragged(Grip::Edge(1), &Affine::IDENTITY, BOX, way, false, false);
        assert!(
            same(free, Affine([2.0, 0.0, 0.0, 1.0, 0.0, 0.0])),
            "{free:?}"
        );
        let kept = dragged(Grip::Edge(1), &Affine::IDENTITY, BOX, way, true, false);
        assert!(
            same(kept, Affine([2.0, 0.0, 0.0, 2.0, 0.0, -25.0])),
            "{kept:?}"
        );
    }

    #[test]
    fn a_drag_outside_turns_the_layer_about_its_middle_and_one_inside_moves_it() {
        // From right of the middle (50, 25) to below it: a quarter turn, clockwise on the picture.
        let turn = dragged(
            Grip::Outside,
            &Affine::IDENTITY,
            BOX,
            [[150.0, 25.0], [50.0, 125.0]],
            false,
            false,
        );
        assert!(
            same(turn, Affine([0.0, 1.0, -1.0, 0.0, 75.0, -25.0])),
            "{turn:?}"
        );
        // A little short of a quarter turn is one with Shift.
        let snapped = dragged(
            Grip::Outside,
            &Affine::IDENTITY,
            BOX,
            [[150.0, 25.0], [53.0, 125.0]],
            false,
            true,
        );
        assert!(
            same(snapped, Affine([0.0, 1.0, -1.0, 0.0, 75.0, -25.0])),
            "{snapped:?}"
        );
        let moved = dragged(
            Grip::Inside,
            &Affine::IDENTITY,
            BOX,
            [[40.0, 20.0], [47.0, 22.0]],
            false,
            true,
        );
        assert!(
            same(moved, Affine([1.0, 0.0, 0.0, 1.0, 7.0, 0.0])),
            "{moved:?}"
        );
        // A corner dragged onto the one across from it squashes the layer to a hundredth.
        let flat = dragged(
            Grip::Corner(2),
            &Affine::IDENTITY,
            BOX,
            [[100.0, 50.0], [0.0, 0.0]],
            false,
            false,
        );
        assert!(
            same(flat, Affine([1.0e-2, 0.0, 0.0, 1.0e-2, 0.0, 0.0])),
            "{flat:?}"
        );
    }

    #[test]
    fn keep_aspect_is_the_one_option_of_free_transform() {
        let kept = super::keep_of(&serde_json::json!({"keep_aspect": true}), false);
        assert_eq!(kept, Ok(true));
        assert_eq!(super::keep_of(&serde_json::Value::Null, true), Ok(true));
        let refused = super::keep_of(&serde_json::json!({"size": 40}), false).unwrap_err();
        assert_eq!(refused.reason, "options");
    }

    #[test]
    fn a_down_grabs_the_handle_it_is_near_or_the_inside_or_the_outside_of_the_box() {
        let doubled = Affine([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]);
        assert_eq!(grip_at(&doubled, BOX, [203.0, 98.0], 8.0), Grip::Corner(2));
        assert_eq!(grip_at(&doubled, BOX, [-4.0, 3.0], 8.0), Grip::Corner(0));
        assert_eq!(grip_at(&doubled, BOX, [100.0, 104.0], 8.0), Grip::Edge(2));
        assert_eq!(grip_at(&doubled, BOX, [195.0, 50.0], 8.0), Grip::Edge(1));
        assert_eq!(grip_at(&doubled, BOX, [60.0, 40.0], 8.0), Grip::Inside);
        assert_eq!(grip_at(&doubled, BOX, [260.0, 40.0], 8.0), Grip::Outside);
    }

    #[test]
    fn enter_applies_the_transform_as_one_set_layer_and_esc_puts_the_layer_back() {
        let store = Store::in_memory();
        let project = square_project(&store, Affine::IDENTITY);
        let shown = seen(&project, &store);
        let mut tool = Transform::new("y1".to_owned(), false, &shown).unwrap();
        // The box of the square at (8, 8): its corners and the middles of its edges.
        let marks = tool.box_marks();
        assert_eq!(marks.handles.len(), 8);
        assert_eq!(
            marks.lines,
            vec![vec![
                [8.0, 8.0],
                [12.0, 8.0],
                [12.0, 12.0],
                [8.0, 12.0],
                [8.0, 8.0]
            ]]
        );
        // The bottom right corner dragged from (12, 12) to (16, 16): twice the size about (8, 8).
        tool.pointed(&shown, &event(PointerKind::Down, [12.0, 12.0]))
            .unwrap();
        let Ok(Step::Pending { look, dirty }) =
            tool.pointed(&shown, &event(PointerKind::Move, [16.0, 16.0]))
        else {
            panic!("a pending look");
        };
        let doubled = Affine([2.0, 0.0, 0.0, 2.0, -8.0, -8.0]);
        let content = layer_of(&project, "y1").content.clone();
        assert_eq!(look.layers[0].content, with_transform(&content, doubled));
        assert_eq!(dirty, vec![[7.0, 7.0, 6.0, 6.0], [7.0, 7.0, 10.0, 10.0]]);
        assert!(matches!(
            tool.pointed(&shown, &event(PointerKind::Up, [16.0, 16.0])),
            Ok(Step::Marks)
        ));
        // Esc puts it back; Enter then applies nothing.
        assert!(matches!(tool.acted(&shown, Action::Cancel), Step::Marks));
        assert!(matches!(tool.acted(&shown, Action::Commit), Step::Nothing));
        assert_eq!(tool.current, Affine::IDENTITY);
        // Dragged again, Enter applies it: one operation, one step.
        tool.pointed(&shown, &event(PointerKind::Down, [12.0, 12.0]))
            .unwrap();
        tool.pointed(&shown, &event(PointerKind::Move, [16.0, 16.0]))
            .unwrap();
        tool.pointed(&shown, &event(PointerKind::Up, [16.0, 16.0]))
            .unwrap();
        let Step::Commit(planned) = tool.acted(&shown, Action::Commit) else {
            panic!("a commit");
        };
        assert!((planned.check)(&project));
        let ops = planned.ops;
        assert_eq!(ops.len(), 1, "{ops:?}");
        let history = applied(&project, &ops);
        assert_eq!(history.revision(), 1);
        let LayerContent::Pixel { transform, .. } = &layer_of(history.project(), "y1").content
        else {
            panic!("a pixel layer");
        };
        assert_eq!(*transform, doubled);
    }
}
