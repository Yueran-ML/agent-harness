//! The tool `ai_select` (photo plan P19, P21; spec §7.7): the selection of what a model finds where
//! the photo is clicked, or in a box dragged over it. A click asks for the job `object` at its
//! point (`{points: [[x, y]]}`), or for the job `sky` at it (`{point}`) where the tool's `what` is
//! `sky`; a drag asks for the job `object` in its box (`{box: [x, y, width, height]}`), which is
//! drawn as lines while it is dragged. All are in output pixels, as the jobs take them (§11), and
//! the params are the job object of `photo.job`, its `kind` with them. The job is the binder's, as
//! if its page had asked for it, and lays its mask over the selection by the tool's `mode`, or, as
//! the marquee does, by the keys held at the down: Shift adds, Alt subtracts, both intersect.
//!
//! The tool runs no model itself (the job does, on a blocking thread), so that it never holds up
//! the photo monitor's thread.

use clavilux_view::{Button, Cursor, PointerKind};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{Action, Changed, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec};

/// How far the pointer must go from where it went down, in pixels of the view, for a click to be
/// a drag.
pub const DRAG: f64 = 4.0;

/// The points that each side of the box is drawn by, so that it follows a photo whose legs are
/// stretched (whose rows of the picture are not where a straight line of the photo puts them).
pub const SIDE_POINTS: usize = 16;

/// What a click selects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum What {
    /// The object under it.
    #[default]
    Object,
    /// The sky.
    Sky,
}

/// How the mask of the job is laid over the selection (§8.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Replace,
    Add,
    Subtract,
    Intersect,
}

impl Mode {
    /// Its name, as a job takes it.
    fn name(self) -> &'static str {
        match self {
            Mode::Replace => "replace",
            Mode::Add => "add",
            Mode::Subtract => "subtract",
            Mode::Intersect => "intersect",
        }
    }

    /// The mode of a down with these keys held, as the marquee takes them (§8.4): Shift adds,
    /// Alt subtracts, both intersect; with neither, this one.
    fn of_keys(self, shift: bool, alt: bool) -> Mode {
        match (shift, alt) {
            (true, true) => Mode::Intersect,
            (true, false) => Mode::Add,
            (false, true) => Mode::Subtract,
            (false, false) => self,
        }
    }
}

/// The options of the tool that are given: only those change.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Given {
    #[serde(default)]
    what: Option<What>,
    #[serde(default)]
    mode: Option<Mode>,
}

/// A press of the pointer, until it is let go.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Press {
    /// Where it went down and where it is, in output pixels.
    from: [f64; 2],
    to: [f64; 2],
    /// Where it went down, in picture pixels: what the distance of a drag is measured in.
    at: [f64; 2],
    /// The mode of the job, by the keys held at the down.
    mode: Mode,
    /// Whether it went far enough to be a drag.
    dragged: bool,
}

/// The tool.
struct Select {
    what: What,
    mode: Mode,
    press: Option<Press>,
}

/// The tool `ai_select` of `spec`.
///
/// # Errors
/// Its options are not the tool's (`options`).
pub fn make(spec: &ToolSpec, _context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    Ok(Box::new(Select::of(&spec.options)?))
}

impl Select {
    /// The tool with `options` (none: its defaults, the object, replacing).
    fn of(options: &Value) -> Result<Select, ToolRefusal> {
        let mut tool = Select {
            what: What::default(),
            mode: Mode::default(),
            press: None,
        };
        tool.set(options)?;
        Ok(tool)
    }

    /// The options given changed.
    fn set(&mut self, options: &Value) -> Result<(), ToolRefusal> {
        if options.is_null() {
            return Ok(());
        }
        let given = Given::deserialize(options).map_err(|error| ToolRefusal {
            reason: "options",
            message: format!("the options of the tool ai_select: {error}"),
        })?;
        if let Some(what) = given.what {
            self.what = what;
        }
        if let Some(mode) = given.mode {
            self.mode = mode;
        }
        Ok(())
    }

    /// What the tool does with `event`: `device_per_picture` the pixels of the view to a pixel of
    /// the picture at the pointer, `output` the size of the photo as it is framed.
    fn handle(
        &mut self,
        event: &ToolEvent,
        device_per_picture: f64,
        output: (u32, u32),
    ) -> Changed {
        match event.kind {
            PointerKind::Down => self.down(event),
            PointerKind::Move => self.moved(event, device_per_picture),
            // A press that the window lost ends where it was, as if it were let go.
            PointerKind::Up | PointerKind::Cancel => self.up(event, device_per_picture, output),
            PointerKind::Wheel | PointerKind::Leave | PointerKind::Discard => Changed::Nothing,
        }
    }

    fn down(&mut self, event: &ToolEvent) -> Changed {
        if event.button != Some(Button::Left) {
            return Changed::Nothing;
        }
        self.press = Some(Press {
            from: event.output,
            to: event.output,
            at: event.at,
            mode: self.mode.of_keys(event.shift, event.alt),
            dragged: false,
        });
        Changed::Nothing
    }

    fn moved(&mut self, event: &ToolEvent, device_per_picture: f64) -> Changed {
        let Some(press) = self.press.as_mut() else {
            return Changed::Nothing;
        };
        press.to = event.output;
        press.dragged |= far(press.at, event.at, device_per_picture);
        if press.dragged {
            Changed::Marks
        } else {
            Changed::Nothing
        }
    }

    fn up(&mut self, event: &ToolEvent, device_per_picture: f64, output: (u32, u32)) -> Changed {
        let Some(mut press) = self.press.take() else {
            return Changed::Nothing;
        };
        press.to = event.output;
        press.dragged |= far(press.at, event.at, device_per_picture);
        let mode = press.mode.name();
        let width = (press.at[0] - event.at[0]).abs() * device_per_picture;
        let height = (press.at[1] - event.at[1]).abs() * device_per_picture;
        if press.dragged
            && width >= 8.0
            && height >= 8.0
            && boxed(press.from, press.to, output).is_some()
        {
            // A box of nothing of the photo asks for nothing, and takes its lines away.
            return boxed(press.from, press.to, output).map_or(Changed::Marks, |rect| {
                job(
                    "object",
                    json!({ "kind": "object", "box": rect, "mode": mode }),
                )
            });
        }
        if !inside(press.from, output) {
            return Changed::Nothing;
        }
        match self.what {
            What::Object => job(
                "object",
                json!({ "kind": "object", "points": [press.from], "mode": mode }),
            ),
            What::Sky => job(
                "sky",
                json!({ "kind": "sky", "point": press.from, "mode": mode }),
            ),
        }
    }

    /// The press let go of without a job (Esc): whether there was one, whose box is taken away.
    fn cancel(&mut self) -> Changed {
        if self.press.take().is_some() {
            Changed::Marks
        } else {
            Changed::Nothing
        }
    }

    /// The tool as it was bound (`reset`): its options at their defaults, the object replacing,
    /// and a press let go of as Esc lets it go.
    fn reset(&mut self) -> Changed {
        self.what = What::default();
        self.mode = Mode::default();
        self.cancel()
    }

    /// The box of a drag as lines of picture pixels (`picture_of` taking a point of the photo as
    /// framed to the picture), held to the photo of `output`: one closed line, or none.
    fn lines(
        &self,
        picture_of: &dyn Fn([f64; 2]) -> [f64; 2],
        output: (u32, u32),
    ) -> Vec<Vec<[f64; 2]>> {
        let Some(press) = self.press.filter(|press| press.dragged) else {
            return Vec::new();
        };
        let Some([x, y, width, height]) = boxed(press.from, press.to, output) else {
            return Vec::new();
        };
        let corners = [
            [x, y],
            [x + width, y],
            [x + width, y + height],
            [x, y + height],
        ];
        let mut line = Vec::with_capacity(4 * SIDE_POINTS + 1);
        for (at, corner) in corners.iter().enumerate() {
            let next = corners[(at + 1) % corners.len()];
            for step in 0..SIDE_POINTS {
                let share = share_of(step);
                line.push(picture_of([
                    corner[0] + (next[0] - corner[0]) * share,
                    corner[1] + (next[1] - corner[1]) * share,
                ]));
            }
        }
        line.push(picture_of(corners[0]));
        vec![line]
    }
}

/// How far along a side its point `step` is (of [`SIDE_POINTS`]).
#[allow(
    clippy::cast_precision_loss,
    reason = "a count of points of a side, far below 2^52"
)]
fn share_of(step: usize) -> f64 {
    step as f64 / SIDE_POINTS as f64
}

/// Whether the pointer went from `from` to `to` (picture pixels) far enough to be a drag, at
/// `device_per_picture` pixels of the view to a pixel of the picture (1 where that is not known).
fn far(from: [f64; 2], to: [f64; 2], device_per_picture: f64) -> bool {
    let scale = if device_per_picture.is_finite() && device_per_picture > 0.0 {
        device_per_picture
    } else {
        1.0
    };
    (from[0] - to[0]).hypot(from[1] - to[1]) * scale > DRAG
}

/// The box from `from` to `to` (output pixels) held to the photo of `output`, as
/// `[x, y, width, height]`: none where less than a pixel of it is on the photo either way.
fn boxed(from: [f64; 2], to: [f64; 2], output: (u32, u32)) -> Option<[f64; 4]> {
    let (width, height) = (f64::from(output.0), f64::from(output.1));
    let x0 = from[0].min(to[0]).clamp(0.0, width);
    let x1 = from[0].max(to[0]).clamp(0.0, width);
    let y0 = from[1].min(to[1]).clamp(0.0, height);
    let y1 = from[1].max(to[1]).clamp(0.0, height);
    (x1 - x0 >= 1.0 && y1 - y0 >= 1.0).then_some([x0, y0, x1 - x0, y1 - y0])
}

/// Whether `point` (output pixels) is on the photo of `output`.
fn inside(point: [f64; 2], output: (u32, u32)) -> bool {
    (0.0..f64::from(output.0)).contains(&point[0]) && (0.0..f64::from(output.1)).contains(&point[1])
}

/// A job of `kind` asked with `params`, which makes no layer.
fn job(kind: &str, params: Value) -> Changed {
    Changed::Job {
        kind: kind.to_owned(),
        params,
        name: None,
    }
}

/// The point of the picture that a point of the photo as framed is drawn from: through the framing
/// (to the grown picture) and the legs map, where there is one.
fn picture_of(context: &ToolContext<'_>, point: [f64; 2]) -> [f64; 2] {
    let grown = context.framing.stored_of_output((point[0], point[1]));
    let (x, y) = context
        .legs
        .map_or(grown, |legs| legs.picture_of_grown(grown));
    [x, y]
}

impl Tool for Select {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        Ok(self.handle(event, context.device_per_picture, context.framing.output))
    }

    fn options(
        &mut self,
        _context: &mut ToolContext<'_>,
        options: &Value,
    ) -> Result<Changed, ToolRefusal> {
        self.set(options)?;
        Ok(Changed::Nothing)
    }

    fn action(
        &mut self,
        _context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal> {
        Ok(match action {
            Action::Cancel => self.cancel(),
            Action::Reset => self.reset(),
            Action::Commit | Action::ClearSource => Changed::Nothing,
        })
    }

    fn marks(&self, context: &ToolContext<'_>) -> ToolMarks {
        let on_picture = |point: [f64; 2]| picture_of(context, point);
        ToolMarks {
            lines: self.lines(&on_picture, context.framing.output),
            ..ToolMarks::default()
        }
    }

    fn cursor(&self) -> Cursor {
        Cursor::Crosshair
    }
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "the points of the box are corners given, compared to the bit"
)]
mod tests {
    use clavilux_view::{Button, PointerKind};
    use serde_json::{json, Value};

    use super::{Select, SIDE_POINTS};
    use crate::photo::tools::{Changed, ToolEvent};

    /// The size of the photo as it is framed, output pixels.
    const OUTPUT: (u32, u32) = (200, 100);

    fn event(kind: PointerKind, at: [f64; 2], shift: bool, alt: bool) -> ToolEvent {
        ToolEvent {
            kind,
            output: at,
            at,
            at_target: at,
            on_layer: at,
            pressure: 1.0,
            tilt: [0.0, 0.0],
            eraser: false,
            button: Some(Button::Left),
            shift,
            ctrl: false,
            alt,
            clicks: 1,
        }
    }

    /// The kind and the params of the job that `changed` asks for.
    fn job(changed: Changed) -> (String, Value) {
        match changed {
            Changed::Job { kind, params, name } => {
                assert!(name.is_none(), "the job makes no layer");
                (kind, params)
            }
            _ => panic!("the tool asked for no job"),
        }
    }

    /// A click at `at` with the keys held: its down asks for nothing, its up is what it answers.
    fn click(tool: &mut Select, at: [f64; 2], shift: bool, alt: bool) -> Changed {
        let down = tool.handle(&event(PointerKind::Down, at, shift, alt), 1.0, OUTPUT);
        assert!(matches!(down, Changed::Nothing));
        tool.handle(&event(PointerKind::Up, at, shift, alt), 1.0, OUTPUT)
    }

    #[test]
    fn a_click_asks_for_the_object_under_it_in_output_pixels() {
        let mut tool = Select::of(&json!({})).unwrap();
        let (kind, params) = job(click(&mut tool, [120.5, 40.25], false, false));
        assert_eq!(kind, "object");
        assert_eq!(
            params,
            json!({"kind": "object", "points": [[120.5, 40.25]], "mode": "replace"})
        );
    }

    #[test]
    fn a_click_with_the_sky_chosen_asks_for_the_sky_at_its_point() {
        let mut tool = Select::of(&json!({"what": "sky", "mode": "add"})).unwrap();
        let (kind, params) = job(click(&mut tool, [10.0, 5.0], false, false));
        assert_eq!(kind, "sky");
        assert_eq!(
            params,
            json!({"kind": "sky", "point": [10.0, 5.0], "mode": "add"})
        );
    }

    #[test]
    fn a_drag_asks_for_the_object_in_its_box_and_shows_the_box_while_it_lasts() {
        let mut tool = Select::of(&Value::Null).unwrap();
        let identity = |point: [f64; 2]| point;
        tool.handle(
            &event(PointerKind::Down, [10.0, 10.0], false, false),
            1.0,
            OUTPUT,
        );
        // Two pixels and a little: not yet a drag.
        let near = tool.handle(
            &event(PointerKind::Move, [12.0, 11.0], false, false),
            1.0,
            OUTPUT,
        );
        assert!(matches!(near, Changed::Nothing));
        assert_eq!(tool.lines(&identity, OUTPUT), Vec::<Vec<[f64; 2]>>::new());
        let far = tool.handle(
            &event(PointerKind::Move, [60.0, 40.0], false, false),
            1.0,
            OUTPUT,
        );
        assert!(matches!(far, Changed::Marks));
        let lines = tool.lines(&identity, OUTPUT);
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert_eq!(line.len(), 4 * SIDE_POINTS + 1);
        assert_eq!(line[0], [10.0, 10.0]);
        assert_eq!(line[SIDE_POINTS], [60.0, 10.0]);
        assert_eq!(line[2 * SIDE_POINTS], [60.0, 40.0]);
        assert_eq!(line[3 * SIDE_POINTS], [10.0, 40.0]);
        assert_eq!(line[4 * SIDE_POINTS], [10.0, 10.0]);
        let (kind, params) = job(tool.handle(
            &event(PointerKind::Up, [60.0, 40.0], false, false),
            1.0,
            OUTPUT,
        ));
        assert_eq!(kind, "object");
        assert_eq!(
            params,
            json!({"kind": "object", "box": [10.0, 10.0, 50.0, 30.0], "mode": "replace"})
        );
        assert_eq!(tool.lines(&identity, OUTPUT), Vec::<Vec<[f64; 2]>>::new());
    }

    #[test]
    fn the_keys_held_at_the_down_choose_the_mode_over_the_option() {
        let mut tool = Select::of(&json!({"mode": "subtract"})).unwrap();
        for (shift, alt, mode) in [
            (false, false, "subtract"),
            (true, false, "add"),
            (false, true, "subtract"),
            (true, true, "intersect"),
        ] {
            let (_, params) = job(click(&mut tool, [50.0, 50.0], shift, alt));
            assert_eq!(params["mode"], json!(mode), "shift {shift}, alt {alt}");
        }
        tool.set(&json!({"mode": "replace"})).unwrap();
        let (_, params) = job(click(&mut tool, [50.0, 50.0], false, false));
        assert_eq!(params["mode"], json!("replace"));
    }

    #[test]
    fn a_click_off_the_photo_asks_for_nothing() {
        let mut tool = Select::of(&Value::Null).unwrap();
        assert!(matches!(
            click(&mut tool, [250.0, 50.0], false, false),
            Changed::Nothing
        ));
        assert!(matches!(
            click(&mut tool, [-1.0, 50.0], false, false),
            Changed::Nothing
        ));
    }

    #[test]
    fn a_drag_past_the_photo_is_held_to_it() {
        let mut tool = Select::of(&Value::Null).unwrap();
        tool.handle(
            &event(PointerKind::Down, [150.0, 50.0], false, false),
            1.0,
            OUTPUT,
        );
        let (_, params) = job(tool.handle(
            &event(PointerKind::Up, [400.0, 300.0], false, false),
            1.0,
            OUTPUT,
        ));
        assert_eq!(params["box"], json!([150.0, 50.0, 50.0, 50.0]));
    }

    #[test]
    fn a_small_move_on_a_view_that_enlarges_the_photo_is_a_drag() {
        let mut tool = Select::of(&Value::Null).unwrap();
        // Eight pixels of the view to a pixel of the picture: a move of one pixel is eight.
        tool.handle(
            &event(PointerKind::Down, [20.0, 20.0], false, false),
            8.0,
            OUTPUT,
        );
        let (_, params) = job(tool.handle(
            &event(PointerKind::Up, [21.5, 21.5], false, false),
            8.0,
            OUTPUT,
        ));
        assert_eq!(params["box"], json!([20.0, 20.0, 1.5, 1.5]));
    }

    #[test]
    fn esc_drops_a_drag_and_its_box() {
        let mut tool = Select::of(&Value::Null).unwrap();
        tool.handle(
            &event(PointerKind::Down, [10.0, 10.0], false, false),
            1.0,
            OUTPUT,
        );
        tool.handle(
            &event(PointerKind::Move, [60.0, 40.0], false, false),
            1.0,
            OUTPUT,
        );
        assert!(matches!(tool.cancel(), Changed::Marks));
        let up = tool.handle(
            &event(PointerKind::Up, [60.0, 40.0], false, false),
            1.0,
            OUTPUT,
        );
        assert!(matches!(up, Changed::Nothing));
        assert!(matches!(tool.cancel(), Changed::Nothing));
    }

    #[test]
    fn a_reset_takes_the_options_back_to_the_object_replacing_and_drops_a_drag() {
        let mut tool = Select::of(&json!({"what": "sky", "mode": "add"})).unwrap();
        assert!(matches!(tool.reset(), Changed::Nothing));
        let (kind, params) = job(click(&mut tool, [10.0, 5.0], false, false));
        assert_eq!(kind, "object");
        assert_eq!(params["mode"], json!("replace"));
        tool.handle(
            &event(PointerKind::Down, [10.0, 10.0], false, false),
            1.0,
            OUTPUT,
        );
        tool.handle(
            &event(PointerKind::Move, [60.0, 40.0], false, false),
            1.0,
            OUTPUT,
        );
        assert!(matches!(tool.reset(), Changed::Marks));
        let up = tool.handle(
            &event(PointerKind::Up, [60.0, 40.0], false, false),
            1.0,
            OUTPUT,
        );
        assert!(matches!(up, Changed::Nothing));
    }

    #[test]
    fn a_press_of_another_button_asks_for_nothing() {
        let mut tool = Select::of(&Value::Null).unwrap();
        let mut down = event(PointerKind::Down, [10.0, 10.0], false, false);
        down.button = Some(Button::Right);
        assert!(matches!(tool.handle(&down, 1.0, OUTPUT), Changed::Nothing));
        let up = tool.handle(
            &event(PointerKind::Up, [10.0, 10.0], false, false),
            1.0,
            OUTPUT,
        );
        assert!(matches!(up, Changed::Nothing));
    }

    #[test]
    fn options_that_are_not_the_tools_are_refused() {
        for refused in [
            json!({"size": 4}),
            json!({"what": "person"}),
            json!({"mode": "exclude"}),
        ] {
            let Err(refusal) = Select::of(&refused) else {
                panic!("{refused} is taken");
            };
            assert_eq!(refusal.reason, "options", "{refused}");
        }
    }
}
