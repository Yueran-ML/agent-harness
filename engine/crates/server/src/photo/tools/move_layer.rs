//! The move tool (photo spec §7.7): a drag moves a pixel layer by whole pixels of the picture
//! (along an axis with Shift), shown as it goes through a pending look: the layer's transform
//! moved, and the rectangles of the picture that it leaves and covers given to be drawn again. On
//! up the move is applied as one `set_layer` of the layer's content: one step. Its mask stays
//! where it is, as masks are of the picture (§3.2). The arrow keys are the page's own
//! `set_layer`.
//!
//! It also holds what the move and the free transform tools share:
//!
//! - [`Seen`]: what they read of the monitor;
//! - [`shown_layer`]: the layer as the monitor shows it, so that a move begun while the last one
//!   is still being applied starts where that one left the layer (and is refused as stale where
//!   that one was refused);
//! - [`Boxes`]: the rectangle of a layer's pixels that are not transparent, kept by its hash;
//! - [`Step`] and [`Planned`]: what a pointer or an action changes, and the operations of a commit
//!   and its check, as plain values that the tests read.

use clavilux_model::layers::{self, Affine, Hash, LayerContent};
use clavilux_model::{Look, Project};
use clavilux_pixels::{read_rgba, Plane, Rect, Store};
use clavilux_view::{Cursor, PointerKind};
use serde_json::Value;

use super::fill::{
    bad_option, entries, finite, float, grown, is_left, joined, no_layer, picture_box, refused,
    set_of, store_refused, tile_rect, version_of, whole, Check,
};
use super::{
    ops, target, Action, Changed, Commit, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal,
    ToolSpec,
};
use crate::photo::jobs::EngineParts;

/// The move of `spec`'s layer, a pixel layer.
///
/// # Errors
/// No layer is given, or there is none such (`layer`); it is not a pixel layer (`layer_kind`); it
/// is locked (`layer_locked`); its pixels cannot be read (`missing_pixels`, `pixels`).
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    let layer = spec
        .layer
        .clone()
        .ok_or_else(|| refused("layer", "the move tool moves a pixel layer: choose one"))?;
    Ok(Box::new(Move::new(layer, &Seen::of(context))?))
}

/// The move tool bound.
pub struct Move {
    /// The layer it moves.
    layer: String,
    boxes: Boxes,
    /// The drag, while there is one.
    moving: Option<Moving>,
}

/// A drag of the move tool.
struct Moving {
    /// The place of the current version, and the layer's content as it was shown at the down.
    version: usize,
    content: LayerContent,
    /// Its transform then, and the rectangle of its pixels that are not transparent.
    transform: Affine,
    bounds: [f64; 4],
    /// Where the drag began (picture pixels at the layer's place).
    from: [f64; 2],
    /// How far the layer is moved as it was shown last, and the rectangle of the picture that it
    /// covered then.
    by: [i64; 2],
    shown: [f64; 4],
    /// Whether a pending look was given.
    pending: bool,
}

impl Move {
    /// The move of layer `layer` of the photo that `seen` shows.
    fn new(layer: String, seen: &Seen<'_>) -> Result<Move, ToolRefusal> {
        let (_, content) = shown_layer(seen, &layer)?;
        let mut boxes = Boxes::default();
        boxes.of(seen.store, &content)?;
        Ok(Move {
            layer,
            boxes,
            moving: None,
        })
    }

    /// What a pointer does.
    fn pointed(&mut self, seen: &Seen<'_>, event: &ToolEvent) -> Result<Step, ToolRefusal> {
        match event.kind {
            PointerKind::Down => self.down(seen, event),
            PointerKind::Move => self.drag(seen, event),
            PointerKind::Up if !is_left(event) => Ok(Step::Nothing),
            PointerKind::Up | PointerKind::Cancel => Ok(self.up(seen, event)),
            PointerKind::Wheel | PointerKind::Leave | PointerKind::Discard => Ok(Step::Nothing),
        }
    }

    /// A drag begun: the layer read as it is shown.
    fn down(&mut self, seen: &Seen<'_>, event: &ToolEvent) -> Result<Step, ToolRefusal> {
        if !is_left(event) || !finite(event.at_target) {
            return Ok(Step::Nothing);
        }
        let (version, content) = shown_layer(seen, &self.layer)?;
        let bounds = self.boxes.of(seen.store, &content)?;
        let transform = transform_of(&content);
        self.moving = Some(Moving {
            version,
            transform,
            bounds,
            from: event.at_target,
            by: [0, 0],
            shown: picture_box(&transform, bounds),
            pending: false,
            content,
        });
        Ok(Step::Nothing)
    }

    /// The drag gone on: the layer shown moved by the whole pixels nearest to the pointer's way.
    fn drag(&mut self, seen: &Seen<'_>, event: &ToolEvent) -> Result<Step, ToolRefusal> {
        let Some(moving) = self.moving.as_mut() else {
            return Ok(Step::Nothing);
        };
        if !finite(event.at_target) {
            return Ok(Step::Nothing);
        }
        let by = offset(moving.from, event.at_target, event.shift);
        if by == moving.by {
            return Ok(Step::Nothing);
        }
        let transform = moving.transform.then(&shift(by));
        let content = with_transform(&moving.content, transform);
        let look = pending_look(seen, &self.layer, &content)?;
        let now = picture_box(&transform, moving.bounds);
        let dirty = dirty_of(&[moving.shown, now]);
        moving.by = by;
        moving.shown = now;
        moving.pending = true;
        Ok(Step::Pending {
            look: Box::new(look),
            dirty,
        })
    }

    /// The drag ended where the pointer is: the one `set_layer` of the layer moved.
    fn up(&mut self, seen: &Seen<'_>, event: &ToolEvent) -> Step {
        let Some(moving) = self.moving.take() else {
            return Step::Nothing;
        };
        let by = if finite(event.at_target) {
            offset(moving.from, event.at_target, event.shift)
        } else {
            moving.by
        };
        if by == [0, 0] {
            // A pending look was shown of a layer moved and brought back: a commit that applies
            // nothing lets the monitor drop it.
            return if moving.pending {
                Step::Commit(Planned::nothing())
            } else {
                Step::Nothing
            };
        }
        let after = with_transform(&moving.content, moving.transform.then(&shift(by)));
        Step::Commit(Planned::set(
            seen.photo,
            moving.version,
            &self.layer,
            &moving.content,
            &after,
        ))
    }
}

impl Tool for Move {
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
        match entries(options)?.and_then(|given| given.keys().next()) {
            Some(name) => Err(bad_option(name)),
            None => Ok(Changed::Nothing),
        }
    }

    fn action(
        &mut self,
        _context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal> {
        if action == Action::Cancel && self.moving.take().is_some() {
            return Ok(Changed::Marks);
        }
        Ok(Changed::Nothing)
    }

    fn marks(&self, _context: &ToolContext<'_>) -> ToolMarks {
        ToolMarks::default()
    }

    fn cursor(&self) -> Cursor {
        Cursor::Move
    }
}

/// How far a drag from `from` to `to` moves a layer: the whole pixels nearest, along the longer
/// axis alone where `constrain`.
fn offset(from: [f64; 2], to: [f64; 2], constrain: bool) -> [i64; 2] {
    let by = [to[0] - from[0], to[1] - from[1]];
    let by = if constrain { along_axis(by) } else { by };
    [whole(by[0].round()), whole(by[1].round())]
}

/// The move of `by` whole pixels.
fn shift(by: [i64; 2]) -> Affine {
    Affine([1.0, 0.0, 0.0, 1.0, float(by[0]), float(by[1])])
}

/// `by` along its longer axis alone.
pub(super) fn along_axis(by: [f64; 2]) -> [f64; 2] {
    if by[0].abs() >= by[1].abs() {
        [by[0], 0.0]
    } else {
        [0.0, by[1]]
    }
}

/// What the move and free transform tools read of the monitor's state.
pub(super) struct Seen<'a> {
    pub photo: &'a str,
    /// The project as the monitor has it.
    pub project: &'a Project,
    /// The look that the monitor shows: the current version's, or a pending look of the tool's
    /// own that is not applied yet.
    pub look: &'a Look,
    pub store: &'a Store,
    /// Device pixels of the view per picture pixel at the pointer.
    pub device_per_picture: f64,
}

impl<'a> Seen<'a> {
    /// What `context` gives.
    pub(super) fn of(context: &'a ToolContext<'_>) -> Seen<'a> {
        Seen {
            photo: context.photo,
            project: context.project,
            look: context.look,
            store: context.store,
            device_per_picture: context.device_per_picture,
        }
    }
}

/// What a pointer or an action of the move or the transform tool changes.
pub(super) enum Step {
    Nothing,
    /// Only the marks.
    Marks,
    /// The look to show, and the rectangles of the picture to draw again (`[x, y, width,
    /// height]`, picture pixels).
    Pending {
        look: Box<Look>,
        dirty: Vec<[f64; 4]>,
    },
    /// A commit.
    Commit(Planned),
}

impl Step {
    /// What the monitor is told, `serial` grown where a pending look is made.
    pub(super) fn changed(self, serial: &mut u64) -> Changed {
        match self {
            Step::Nothing => Changed::Nothing,
            Step::Marks => Changed::Marks,
            Step::Pending { look, dirty } => {
                *serial = serial.wrapping_add(1);
                Changed::Pending {
                    look: *look,
                    dirty,
                    tint: None,
                }
            }
            Step::Commit(planned) => Changed::Commit(planned.commit()),
        }
    }
}

/// The commit of a move or a transform: its operations (none for a layer left where it was), and
/// what it checks under the lock.
pub(super) struct Planned {
    pub ops: Vec<Value>,
    pub check: Check,
}

impl Planned {
    /// The one `set_layer` that makes the content of layer `layer` of version `version` of
    /// `photo` `after`, checked to have been `before`.
    pub(super) fn set(
        photo: &str,
        version: usize,
        layer: &str,
        before: &LayerContent,
        after: &LayerContent,
    ) -> Planned {
        Planned {
            ops: vec![ops::set_content_json(photo, layer, after)],
            check: layer_unchanged(photo, version, layer, before),
        }
    }

    /// The commit of a layer that is where it was: no operation, which the session applies as no
    /// step, so that the monitor lets go of the look that it showed.
    pub(super) fn nothing() -> Planned {
        Planned {
            ops: vec![],
            check: Box::new(|_: &Project| true),
        }
    }

    /// It as the monitor hands it to the session.
    fn commit(self) -> Commit {
        let ops = self.ops;
        Commit {
            finish: Box::new(move |_parts: &EngineParts| Ok(ops)),
            check: self.check,
            staged: vec![],
        }
    }
}

/// The check that layer `layer` of version `version` of `photo` is still `content`, the version
/// still the current one, and the layer not locked.
fn layer_unchanged(photo: &str, version: usize, layer: &str, content: &LayerContent) -> Check {
    let (photo, layer, content) = (photo.to_owned(), layer.to_owned(), content.clone());
    Box::new(move |project: &Project| {
        version_of(project, &photo).is_ok_and(|(now, look)| {
            now == version
                && layers::find(&look.layers, &layer)
                    .is_some_and(|(_, found)| !found.locked && found.content == content)
        })
    })
}

/// The pixel layer `layer` of the photo that `seen` shows, with the place of its current version:
/// its content as the monitor shows it (a pending look of a commit not applied yet counts), the
/// layer of the project not locked.
///
/// # Errors
/// There is no such photo (`photo`) or layer (`layer`); it is locked (`layer_locked`); it is not
/// a pixel layer (`layer_kind`).
pub(super) fn shown_layer(
    seen: &Seen<'_>,
    layer: &str,
) -> Result<(usize, LayerContent), ToolRefusal> {
    let (version, look) = version_of(seen.project, seen.photo)?;
    let held = target::pixel_target_of(look, Some(layer))?
        .layer
        .ok_or_else(|| no_layer(layer))?;
    let shown = layers::find(&seen.look.layers, layer)
        .map(|(_, found)| &found.content)
        .filter(|content| matches!(content, LayerContent::Pixel { .. }))
        .unwrap_or(&held.content);
    Ok((version, shown.clone()))
}

/// The current version of the photo that `seen` shows with the content of layer `layer` made
/// `content`: what a move or a transform shows before it is applied.
///
/// # Errors
/// There is no such photo (`photo`) or layer (`layer`).
pub(super) fn pending_look(
    seen: &Seen<'_>,
    layer: &str,
    content: &LayerContent,
) -> Result<Look, ToolRefusal> {
    let (_, look) = version_of(seen.project, seen.photo)?;
    let mut pending = look.clone();
    let found = pending
        .layers
        .iter_mut()
        .find(|each| each.id == layer)
        .ok_or_else(|| no_layer(layer))?;
    found.content = content.clone();
    Ok(pending)
}

/// The transform of `content`, a pixel layer's (the identity of any other).
pub(super) fn transform_of(content: &LayerContent) -> Affine {
    match content {
        LayerContent::Pixel { transform, .. } => *transform,
        _ => Affine::IDENTITY,
    }
}

/// `content`, a pixel layer's, placed by `transform`.
pub(super) fn with_transform(content: &LayerContent, transform: Affine) -> LayerContent {
    let mut made = content.clone();
    if let LayerContent::Pixel {
        transform: held, ..
    } = &mut made
    {
        *held = transform;
    }
    made
}

/// The rectangles to draw again of `boxes` (`[x0, y0, x1, y1]`), each grown by a pixel for what
/// is read between pixels, as `[x, y, width, height]`.
pub(super) fn dirty_of(boxes: &[[f64; 4]]) -> Vec<[f64; 4]> {
    boxes
        .iter()
        .map(|area| {
            let area = grown(*area, 1.0);
            [area[0], area[1], area[2] - area[0], area[3] - area[1]]
        })
        .collect()
}

/// The rectangle of the pixels of a layer that are not transparent, kept by the hash of its
/// pixels so that it is read once a content.
#[derive(Default)]
pub(super) struct Boxes {
    held: Option<(Hash, [f64; 4])>,
}

impl Boxes {
    /// The rectangle (`[x0, y0, x1, y1]`, the layer's own pixels) of the pixels of `content` that
    /// are not transparent; the whole of its set where all are.
    ///
    /// # Errors
    /// It is not a pixel layer's (`layer_kind`); its pixels cannot be read (`missing_pixels`,
    /// `pixels`).
    pub(super) fn of(
        &mut self,
        store: &Store,
        content: &LayerContent,
    ) -> Result<[f64; 4], ToolRefusal> {
        let LayerContent::Pixel { pixels, .. } = content else {
            return Err(refused(
                "layer_kind",
                "only a pixel layer is moved or transformed",
            ));
        };
        if let Some((_, found)) = self.held.as_ref().filter(|(hash, _)| hash == pixels) {
            return Ok(*found);
        }
        let found = content_box(store, pixels)?;
        self.held = Some((pixels.clone(), found));
        Ok(found)
    }
}

/// The rectangle of the pixels of the set `pixels` that are not transparent; the whole set where
/// all are.
fn content_box(store: &Store, pixels: &Hash) -> Result<[f64; 4], ToolRefusal> {
    let set = set_of(store, pixels)?;
    let mut found: Option<[f64; 4]> = None;
    if set.tiles.len() > 16 {
        // A conservative dirty region avoids reading an entire large sparse layer on pointer down.
        for placed in &set.tiles {
            let rect = tile_rect(&set, placed.0, placed.1);
            let bounds = [
                float(rect.x0),
                float(rect.y0),
                float(rect.x1),
                float(rect.y1),
            ];
            found = Some(found.map_or(bounds, |before| joined(before, bounds)));
        }
        if let Some(bounds) = found {
            return Ok(bounds);
        }
    }
    for placed in &set.tiles {
        let rect = tile_rect(&set, placed.0, placed.1);
        let plane = read_rgba(store, &set, rect, 0).map_err(|error| store_refused(&error))?;
        if let Some(bounds) = shown_bounds(&plane, rect) {
            found = Some(found.map_or(bounds, |before| joined(before, bounds)));
        }
    }
    Ok(found.unwrap_or([0.0, 0.0, f64::from(set.width), f64::from(set.height)]))
}

/// The rectangle of the samples of `plane` (read over `rect`) whose alpha is more than 0, in the
/// set's samples; none where there is none.
fn shown_bounds(plane: &Plane<[f32; 4]>, rect: Rect) -> Option<[f64; 4]> {
    let mut found: Option<[u32; 4]> = None;
    for y in 0..plane.height {
        for x in 0..plane.width {
            if plane.at(x, y)[3] <= 0.0 {
                continue;
            }
            found = Some(found.map_or([x, y, x, y], |[left, top, right, bottom]| {
                [left.min(x), top.min(y), right.max(x), bottom.max(y)]
            }));
        }
    }
    found.map(|[left, top, right, bottom]| {
        [
            float(rect.x0 + i64::from(left)),
            float(rect.y0 + i64::from(top)),
            float(rect.x0 + i64::from(right) + 1),
            float(rect.y0 + i64::from(bottom) + 1),
        ]
    })
}

#[cfg(test)]
pub(super) mod tests {
    //! No bound of these tests is guessed: a move is by whole pixels, and its rectangles are of
    //! whole pixels.

    use std::path::Path;

    use clavilux_model::layers::{Affine, LayerContent};
    use clavilux_model::Project;
    use clavilux_pixels::Store;
    use clavilux_view::{Button, PointerKind};

    use super::{Move, Seen, Step};
    use crate::photo::tools::fill::tests::{
        applied, grade_layer, layer_of, photo_project, pixel_layer, pixels_with,
    };
    use crate::photo::tools::ToolEvent;

    /// A pointer of `kind` at `at` on the picture (and on the target, the layer and the output
    /// alike): the left button pressed or released for a down or an up, nothing held.
    pub(crate) fn event(kind: PointerKind, at: [f64; 2]) -> ToolEvent {
        ToolEvent {
            kind,
            output: at,
            at,
            at_target: at,
            on_layer: at,
            pressure: 1.0,
            tilt: [0.0; 2],
            eraser: false,
            button: matches!(kind, PointerKind::Down | PointerKind::Up).then_some(Button::Left),
            shift: false,
            ctrl: false,
            alt: false,
            clicks: u8::from(kind == PointerKind::Down),
        }
    }

    /// What the monitor of photo `p1` of `project` shows: its current version.
    pub(crate) fn seen<'a>(project: &'a Project, store: &'a Store) -> Seen<'a> {
        Seen {
            photo: "p1",
            project,
            look: project.photos[0].current().unwrap(),
            store,
            device_per_picture: 1.0,
        }
    }

    /// A project whose photo `p1` has the pixel layer `y1` of a 4 × 4 square at (8, 8) of a set
    /// of 32 × 32, placed by `transform`, below the grade layer.
    pub(crate) fn square_project(store: &Store, transform: Affine) -> Project {
        let pixels = pixels_with(store, (32, 32), [8, 8, 4, 4], [0.5, 0.5, 0.5, 1.0]);
        photo_project(
            Path::new("still.png"),
            (64, 32),
            vec![pixel_layer("y1", &pixels, transform), grade_layer()],
            None,
        )
    }

    /// `content` placed by `transform`.
    fn placed(content: &LayerContent, transform: Affine) -> LayerContent {
        super::with_transform(content, transform)
    }

    #[test]
    fn a_move_by_a_whole_pixel_changes_only_the_transform_in_one_step() {
        let store = Store::in_memory();
        let project = square_project(&store, Affine::IDENTITY);
        let shown = seen(&project, &store);
        let mut tool = Move::new("y1".to_owned(), &shown).unwrap();
        let down = tool.pointed(&shown, &event(PointerKind::Down, [10.5, 10.5]));
        assert!(matches!(down, Ok(Step::Nothing)));
        let Ok(Step::Pending { look, dirty }) =
            tool.pointed(&shown, &event(PointerKind::Move, [11.7, 10.4]))
        else {
            panic!("a pending look");
        };
        let moved = Affine([1.0, 0.0, 0.0, 1.0, 1.0, 0.0]);
        let mut want = shown.look.clone();
        want.layers[0].content = placed(&want.layers[0].content, moved);
        assert_eq!(*look, want);
        // Where the square was and where it is, each grown by a pixel: x, y, width, height.
        assert_eq!(dirty, vec![[7.0, 7.0, 6.0, 6.0], [8.0, 7.0, 6.0, 6.0]]);
        let Step::Commit(planned) = tool
            .pointed(&shown, &event(PointerKind::Up, [11.6, 10.6]))
            .unwrap()
        else {
            panic!("a commit");
        };
        assert!((planned.check)(&project));
        let ops = planned.ops;
        assert_eq!(ops.len(), 1, "{ops:?}");
        let mut names: Vec<&str> = ops[0]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["content", "layer", "op", "photo"]);
        let history = applied(&project, &ops);
        assert_eq!(history.revision(), 1);
        let after = layer_of(history.project(), "y1");
        assert_eq!(after.content, want.layers[0].content);
        assert_eq!(after.mask, None);
    }

    #[test]
    fn a_click_without_a_drag_moves_nothing_and_a_drag_brought_back_applies_nothing() {
        let store = Store::in_memory();
        let project = square_project(&store, Affine::IDENTITY);
        let shown = seen(&project, &store);
        let mut tool = Move::new("y1".to_owned(), &shown).unwrap();
        tool.pointed(&shown, &event(PointerKind::Down, [10.5, 10.5]))
            .unwrap();
        let up = tool.pointed(&shown, &event(PointerKind::Up, [10.6, 10.4]));
        assert!(matches!(up, Ok(Step::Nothing)));
        tool.pointed(&shown, &event(PointerKind::Down, [10.5, 10.5]))
            .unwrap();
        let away = tool.pointed(&shown, &event(PointerKind::Move, [14.5, 10.5]));
        assert!(matches!(away, Ok(Step::Pending { .. })));
        let back = tool.pointed(&shown, &event(PointerKind::Move, [10.5, 10.5]));
        assert!(matches!(back, Ok(Step::Pending { .. })));
        let Ok(Step::Commit(planned)) = tool.pointed(&shown, &event(PointerKind::Up, [10.5, 10.5]))
        else {
            panic!("a commit that applies nothing");
        };
        assert_eq!(planned.ops, [] as [serde_json::Value; 0]);
    }

    #[test]
    fn a_move_begun_while_the_last_is_applied_starts_where_it_left_the_layer() {
        let store = Store::in_memory();
        let project = square_project(&store, Affine::IDENTITY);
        let first = Affine([1.0, 0.0, 0.0, 1.0, 3.0, 0.0]);
        // The monitor still shows the pending look of the first move, not applied yet.
        let mut pending = project.photos[0].current().unwrap().clone();
        pending.layers[0].content = placed(&pending.layers[0].content, first);
        let shown = Seen {
            look: &pending,
            ..seen(&project, &store)
        };
        let mut tool = Move::new("y1".to_owned(), &shown).unwrap();
        tool.pointed(&shown, &event(PointerKind::Down, [13.5, 10.5]))
            .unwrap();
        let Ok(Step::Commit(planned)) = tool.pointed(&shown, &event(PointerKind::Up, [13.5, 12.5]))
        else {
            panic!("a commit");
        };
        // It is checked against the layer that the first move leaves, and moves it on from there.
        assert!(!(planned.check)(&project));
        let applied_first = applied(
            &project,
            &[crate::photo::tools::ops::set_content_json(
                "p1",
                "y1",
                &pending.layers[0].content,
            )],
        );
        assert!((planned.check)(applied_first.project()));
        let ops = planned.ops;
        let history = applied(applied_first.project(), &ops);
        let both = Affine([1.0, 0.0, 0.0, 1.0, 3.0, 2.0]);
        assert_eq!(
            layer_of(history.project(), "y1").content,
            placed(&pending.layers[0].content, both)
        );
    }

    #[test]
    fn a_locked_layer_is_not_moved() {
        let store = Store::in_memory();
        let mut project = square_project(&store, Affine::IDENTITY);
        project.photos[0].current_mut().unwrap().layers[0].locked = true;
        let refused = Move::new("y1".to_owned(), &seen(&project, &store))
            .err()
            .unwrap();
        assert_eq!(refused.reason, "layer_locked");
        let none = Move::new("y9".to_owned(), &seen(&project, &store))
            .err()
            .unwrap();
        assert_eq!(none.reason, "layer");
    }

    #[test]
    fn the_box_of_a_layer_is_the_rectangle_of_its_pixels_that_are_not_transparent() {
        let store = Store::in_memory();
        let project = square_project(&store, Affine::IDENTITY);
        let content = layer_of(&project, "y1").content.clone();
        let mut boxes = super::Boxes::default();
        assert_eq!(boxes.of(&store, &content).unwrap(), [8.0, 8.0, 12.0, 12.0]);
        let empty = crate::photo::tools::fill::tests::empty_pixels(&store, (20, 10));
        let nothing = pixel_layer("y2", &empty, Affine::IDENTITY).content;
        assert_eq!(boxes.of(&store, &nothing).unwrap(), [0.0, 0.0, 20.0, 10.0]);
    }

    #[test]
    fn shift_moves_a_layer_along_the_longer_axis_of_the_drag() {
        assert_eq!(super::offset([0.0, 0.0], [5.4, 2.0], true), [5, 0]);
        assert_eq!(super::offset([0.0, 0.0], [1.0, -6.6], true), [0, -7]);
        assert_eq!(super::offset([0.0, 0.0], [5.4, 2.0], false), [5, 2]);
    }
}
