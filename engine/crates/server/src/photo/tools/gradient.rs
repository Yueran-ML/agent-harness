//! The gradient tool (photo spec §7.7): a drag lays a gradient from its start to its end, linear
//! or radial, from one colour to another or to transparent, at an opacity, within the selection:
//! over the pixels of a pixel layer, or over the mask of any layer that is not the grade layer,
//! where the lumas of its colours are laid (a layer without a mask is painted from Reveal All, and
//! the drag sets its mask). While it is dragged the line and its two ends are drawn as marks; on
//! up the gradient is laid off the monitor's thread, in the commit, as one `set_layer`: one step.
//! Shift turns the line to a multiple of 45 degrees.
//!
//! The colours are mixed as they are shown (display sRGB, as a gradient of Photoshop is mixed in
//! the colours of its document), each made linear Rec.2020 by
//! [`crate::photo::pictures::from_display`]; a gradient to transparent keeps its first colour and
//! lets its alpha go from 1 to 0. Before its start a gradient is its first colour, past its end
//! its last.

use clavilux_model::layers::Selection;
use clavilux_pixels::Store;
use clavilux_view::{Cursor, PointerKind};
use serde_json::Value;

use super::fill::{
    bad_option, colour_of, entries, finite, is_left, luma, painting_commit, set_of, share_of,
    version_of, within_of, Laying, Painted,
};
use super::input::Mapping;
use super::{
    ops, Action, Changed, Commit, Paint, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal,
    ToolSpec,
};
use crate::photo::jobs::EngineParts;
use crate::photo::pictures::from_display;

/// How many colours of a gradient are worked out from its start to its end, each pixel taking the
/// nearest: finer than a step of a byte.
const STEPS: usize = 4096;

/// The shortest drag, in pixels of the picture, that lays a gradient: a click lays none.
const LEAST_DRAG: f64 = 0.5;

/// The gradient of `spec`: the layer whose pixels (or mask) it paints, and its options.
///
/// # Errors
/// No layer is given, or there is none such (`layer`); it is not one that the gradient paints
/// (`layer_kind`); it is locked (`layer_locked`); an option is not one that it takes (`options`).
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    let settings = Settings::default().merged(&spec.options)?;
    let (_, look) = version_of(context.project, context.photo)?;
    Painted::of(look, spec.layer.as_deref(), spec.paint)?;
    Ok(Box::new(Gradient {
        layer: spec.layer.clone(),
        paint: spec.paint,
        settings,
        drag: None,
    }))
}

/// The gradient tool bound.
pub struct Gradient {
    /// The layer it paints.
    layer: Option<String>,
    /// Whether it paints the layer's pixels or its mask.
    paint: Paint,
    settings: Settings,
    /// The line being dragged, while it is.
    drag: Option<Drag>,
}

impl Tool for Gradient {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        match event.kind {
            PointerKind::Down => {
                if !is_left(event) || !finite(event.at_target) || !finite(event.at) {
                    return Ok(Changed::Nothing);
                }
                let (_, look) = version_of(context.project, context.photo)?;
                Painted::of(look, self.layer.as_deref(), self.paint)?;
                self.drag = Some(Drag {
                    from: event.at_target,
                    to: event.at_target,
                    from_shown: event.at,
                    to_shown: event.at,
                });
                Ok(Changed::Marks)
            }
            PointerKind::Move => match self.drag.as_mut() {
                Some(drag) => {
                    drag.reach(event, context, self.layer.as_deref());
                    Ok(Changed::Marks)
                }
                None => Ok(Changed::Nothing),
            },
            PointerKind::Up if !super::marquee::released(event) => Ok(Changed::Nothing),
            PointerKind::Up | PointerKind::Cancel => {
                let Some(mut drag) = self.drag.take() else {
                    return Ok(Changed::Nothing);
                };
                drag.reach(event, context, self.layer.as_deref());
                let dx = drag.from_shown[0] - drag.to_shown[0];
                let dy = drag.from_shown[1] - drag.to_shown[1];
                if drag.length() < LEAST_DRAG
                    || dx.hypot(dy) * super::marquee::device(context) < 4.0
                {
                    return Ok(Changed::Marks);
                }
                let (version, look) = version_of(context.project, context.photo)?;
                let painted = Painted::of(look, self.layer.as_deref(), self.paint)?;
                let plan = Plan {
                    photo: context.photo.to_owned(),
                    version,
                    selection: look.selection.clone(),
                    picture: Mapping::of(context).picture_size(),
                    from: drag.from,
                    to: drag.to,
                    settings: self.settings,
                    painted,
                };
                Ok(Changed::Commit(plan.commit()))
            }
            PointerKind::Wheel | PointerKind::Leave | PointerKind::Discard => Ok(Changed::Nothing),
        }
    }

    fn options(
        &mut self,
        _context: &mut ToolContext<'_>,
        options: &Value,
    ) -> Result<Changed, ToolRefusal> {
        self.settings = self.settings.merged(options)?;
        Ok(Changed::Nothing)
    }

    fn action(
        &mut self,
        _context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal> {
        match action {
            Action::Cancel if self.drag.take().is_some() => Ok(Changed::Marks),
            Action::Reset => {
                self.settings = Settings::default();
                Ok(Changed::Nothing)
            }
            Action::Cancel | Action::Commit | Action::ClearSource => Ok(Changed::Nothing),
        }
    }

    fn marks(&self, _context: &ToolContext<'_>) -> ToolMarks {
        self.drag.map_or_else(ToolMarks::default, |drag| ToolMarks {
            lines: vec![vec![drag.from_shown, drag.to_shown]],
            dots: vec![drag.from_shown, drag.to_shown],
            ..ToolMarks::default()
        })
    }

    fn cursor(&self) -> Cursor {
        Cursor::Crosshair
    }
}

/// How a gradient spreads from its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// Along the line, in bands across it.
    Linear,
    /// Out from its start, in rings of the line's length.
    Radial,
}

/// The options of the gradient (§7.7).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Settings {
    form: Form,
    /// Its first colour: display sRGB, each channel 0 to 1.
    from: [f32; 3],
    /// Its last colour; none for transparent.
    to: Option<[f32; 3]>,
    /// How much of it is laid, 0 to 1.
    opacity: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            form: Form::Linear,
            from: [0.0; 3],
            to: Some([1.0; 3]),
            opacity: 1.0,
        }
    }
}

impl Settings {
    /// It with the options of `options` that are given; the others as they are.
    fn merged(mut self, options: &Value) -> Result<Settings, ToolRefusal> {
        for (name, value) in entries(options)?.into_iter().flatten() {
            match name.as_str() {
                "shape" => self.form = form_of(value, name)?,
                "from" => self.from = colour_of(value, name)?,
                "to" => {
                    self.to = if value.is_null() {
                        None
                    } else {
                        Some(colour_of(value, name)?)
                    };
                }
                "opacity" => self.opacity = share_of(value, name)?,
                _ => return Err(bad_option(name)),
            }
        }
        Ok(self)
    }

    /// The colour (display sRGB) and the alpha of the gradient at `share` of the way from its
    /// start (0) to its end (1).
    fn at(&self, share: f32) -> ([f32; 3], f32) {
        match self.to {
            Some(to) => (
                [0, 1, 2]
                    .map(|channel| self.from[channel] + share * (to[channel] - self.from[channel])),
                1.0,
            ),
            None => (self.from, 1.0 - share),
        }
    }
}

/// The option `name`, the shape of a gradient: `linear` or `radial`.
fn form_of(value: &Value, name: &str) -> Result<Form, ToolRefusal> {
    match value.as_str() {
        Some("linear") => Ok(Form::Linear),
        Some("radial") => Ok(Form::Radial),
        _ => Err(bad_option(name)),
    }
}

/// The line of a gradient being dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    /// Its start and its end on the target (picture pixels at the target's place in the stack),
    /// which the gradient is laid by.
    from: [f64; 2],
    to: [f64; 2],
    /// The same as the picture is drawn, where the marks show them.
    from_shown: [f64; 2],
    to_shown: [f64; 2],
}

impl Drag {
    /// Its end taken to where `event` is (turned to a multiple of 45 degrees with Shift); as it was
    /// where the pointer is on no picture.
    fn reach(&mut self, event: &ToolEvent, context: &ToolContext<'_>, layer: Option<&str>) {
        if !finite(event.at_target) || !finite(event.at) {
            return;
        }
        if event.shift {
            let mapping = Mapping::of(context);
            let from = mapping.output_of_picture(self.from_shown);
            self.to_shown = mapping.picture_of_output(snapped(from, event.output));
            let found = layer.and_then(|id| clavilux_model::layers::find(&context.look.layers, id));
            self.to = found.map_or(self.to_shown, |(index, _)| {
                mapping.through_warps(self.to_shown, index + 1)
            });
        } else {
            self.to = event.at_target;
            self.to_shown = event.at;
        }
    }

    /// How long it is, in pixels of the picture.
    fn length(&self) -> f64 {
        (self.to[0] - self.from[0]).hypot(self.to[1] - self.from[1])
    }
}

/// `to` turned about `from` to the nearest multiple of 45 degrees, as far from it as it was.
fn snapped(from: [f64; 2], to: [f64; 2]) -> [f64; 2] {
    let (across, down) = (to[0] - from[0], to[1] - from[1]);
    let step = std::f64::consts::FRAC_PI_4;
    let angle = (down.atan2(across) / step).round() * step;
    let length = across.hypot(down);
    [
        from[0] + length * angle.cos(),
        from[1] + length * angle.sin(),
    ]
}

/// A gradient dragged, worked out in its commit.
struct Plan {
    photo: String,
    /// The place of the current version that the drag saw.
    version: usize,
    painted: Painted,
    selection: Option<Selection>,
    /// The size of the picture: of a mask that is painted from Reveal All.
    picture: (u32, u32),
    /// Its start and its end, picture pixels at the target's place.
    from: [f64; 2],
    to: [f64; 2],
    settings: Settings,
}

impl Plan {
    /// The commit of the drag: the gradient laid into the layer as it is when the commit runs,
    /// and the one operation of its step.
    fn commit(self) -> Commit {
        let (photo, version) = (self.photo.clone(), self.version);
        let (painted, selection) = (self.painted.clone(), self.selection.clone());
        painting_commit(
            photo,
            version,
            painted,
            selection,
            Box::new(move |parts: &EngineParts, now: &Painted| self.ops(&parts.pixels, now)),
        )
    }

    /// Where `point` (picture pixels) lies along the gradient: 0 at its start and before it, 1 at
    /// its end and past it.
    fn share_at(&self, point: [f64; 2]) -> f64 {
        let along = [self.to[0] - self.from[0], self.to[1] - self.from[1]];
        let offset = [point[0] - self.from[0], point[1] - self.from[1]];
        let length = along[0].hypot(along[1]);
        let share = match self.settings.form {
            Form::Linear => (offset[0] * along[0] + offset[1] * along[1]) / (length * length),
            Form::Radial => offset[0].hypot(offset[1]) / length,
        };
        if share.is_nan() {
            0.0
        } else {
            share.clamp(0.0, 1.0)
        }
    }

    /// The one `set_layer` that lays the gradient within the selection into `painted`: of the
    /// layer's content, or of its mask; none where nothing is selected or nothing would change,
    /// which the commit applies as no step.
    ///
    /// # Errors
    /// A set cannot be read or written (`missing_pixels`, `pixels`).
    fn ops(&self, store: &Store, painted: &Painted) -> Result<Vec<Value>, ToolRefusal> {
        let covers = self
            .selection
            .iter()
            .map(|selection| set_of(store, &selection.mask))
            .collect::<Result<Vec<_>, _>>()?;
        let within = if covers.is_empty() {
            None
        } else {
            let Some(selected) = within_of(store, &covers)? else {
                return Ok(vec![]);
            };
            Some(selected)
        };
        let laying = Laying {
            store,
            covers,
            opacity: self.settings.opacity,
            within,
            picture: self.picture,
        };
        let op = match painted {
            Painted::Pixels { layer, content } => {
                let colours = colours(&self.settings);
                laying
                    .on_pixels(content, &|point| colours[step_of(self.share_at(point))])?
                    .map(|laid| ops::set_content_json(&self.photo, layer, &laid))
            }
            Painted::Mask { layer, mask, .. } => {
                let values = values(&self.settings);
                laying
                    .on_mask(mask.as_ref(), &|point| {
                        values[step_of(self.share_at(point))]
                    })?
                    .map(|laid| ops::set_mask_json(&self.photo, layer, Some(&laid)))
            }
        };
        Ok(op.into_iter().collect())
    }
}

/// The colours of the gradient of `settings` at [`STEPS`] places from its start to its end:
/// premultiplied linear Rec.2020.
fn colours(settings: &Settings) -> Vec<[f32; 4]> {
    (0..STEPS)
        .map(|step| {
            let (shown, alpha) = settings.at(share_of_step(step));
            let [red, green, blue] = from_display(shown);
            [red * alpha, green * alpha, blue * alpha, alpha]
        })
        .collect()
}

/// What the gradient of `settings` lays into a mask at [`STEPS`] places from its start to its
/// end: the luma of its colour, and how much of it.
fn values(settings: &Settings) -> Vec<[f32; 2]> {
    (0..STEPS)
        .map(|step| {
            let (shown, alpha) = settings.at(share_of_step(step));
            [luma(shown), alpha]
        })
        .collect()
}

/// The share of the way from the start of a gradient to its end of the place `step` of its table.
#[allow(
    clippy::cast_precision_loss,
    reason = "a place of a table of 4096 colours"
)]
fn share_of_step(step: usize) -> f32 {
    step as f32 / (STEPS - 1) as f32
}

/// The place of the table of a gradient nearest `share` (0 to 1) of the way from its start.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a share of 0 to 1 made a place of a table of 4096 colours"
)]
fn step_of(share: f64) -> usize {
    ((share.clamp(0.0, 1.0) * (STEPS - 1) as f64).round() as usize).min(STEPS - 1)
}

#[cfg(test)]
mod tests {
    //! Bounds guessed until the tests are run (spec §0.2), each with why:
    //!
    //! | bound | value | why |
    //! |---|---|---|
    //! | `HALF` (fill's tests) | 2e-3 | a half float holds a value of 0 to 1 to within 2^-11 of it |
    //! | `BYTE` | 1 | a value of a mask is rounded to a byte once |

    use std::path::Path;

    use clavilux_model::layers::{Affine, LayerContent, Mask, Selection};
    use clavilux_pixels::{Digest, Store};

    use super::{Form, Plan, Settings};
    use crate::photo::pictures::from_display;
    use crate::photo::tools::fill::tests::{
        applied, empty_pixels, grade_layer, layer_of, mask_with, near, photo_project, pixel_layer,
        pixel_of, value_of,
    };
    use crate::photo::tools::fill::Painted;
    use crate::photo::tools::Paint;

    /// How far a value of a mask may be from the one worked out (a guess: see the table).
    const BYTE: i32 = 1;

    /// A gradient of `settings` from `from` to `to` on `painted` of photo `p1` of `project`.
    fn plan(
        project: &clavilux_model::Project,
        painted: Painted,
        ends: [[f64; 2]; 2],
        settings: Settings,
    ) -> Plan {
        let look = project.photos[0].current().unwrap();
        Plan {
            photo: "p1".to_owned(),
            version: 0,
            selection: look.selection.clone(),
            picture: (64, 32),
            from: ends[0],
            to: ends[1],
            settings,
            painted,
        }
    }

    /// What is painted of layer `y1` of `project`.
    fn painted(project: &clavilux_model::Project, paint: Paint) -> Painted {
        Painted::of(project.photos[0].current().unwrap(), Some("y1"), paint).unwrap()
    }

    /// The colour `shown` (display sRGB) as a layer holds it, opaque.
    fn linear(shown: [f32; 3]) -> [f32; 4] {
        let [red, green, blue] = from_display(shown);
        [red, green, blue, 1.0]
    }

    #[test]
    fn the_ends_of_a_linear_gradient_have_its_two_colours_in_one_step() {
        let store = Store::in_memory();
        let pixels = empty_pixels(&store, (64, 32));
        let project = photo_project(
            Path::new("still.png"),
            (64, 32),
            vec![pixel_layer("y1", &pixels, Affine::IDENTITY), grade_layer()],
            None,
        );
        let settings = Settings {
            from: [1.0, 0.0, 0.0],
            to: Some([0.0, 0.0, 1.0]),
            ..Settings::default()
        };
        let gradient = plan(
            &project,
            painted(&project, Paint::Pixels),
            [[8.5, 16.5], [56.5, 16.5]],
            settings,
        );
        let ops = gradient.ops(&store, &gradient.painted).unwrap();
        assert_eq!(ops.len(), 1, "{ops:?}");
        assert_eq!(ops[0]["op"], "set_layer");
        let history = applied(&project, &ops);
        assert_eq!(history.revision(), 1);
        let LayerContent::Pixel { pixels: laid, .. } = &layer_of(history.project(), "y1").content
        else {
            panic!("a pixel layer");
        };
        // At and before its start, at and past its end, on every row.
        for at in [(8, 16), (2, 3), (0, 31)] {
            assert!(
                near(pixel_of(&store, laid, at), linear([1.0, 0.0, 0.0])),
                "{at:?}"
            );
        }
        for at in [(56, 16), (60, 3), (63, 31)] {
            assert!(
                near(pixel_of(&store, laid, at), linear([0.0, 0.0, 1.0])),
                "{at:?}"
            );
        }
        // Half the way, the colours half mixed as they are shown.
        assert!(near(
            pixel_of(&store, laid, (32, 16)),
            linear([0.5, 0.0, 0.5])
        ));
    }

    #[test]
    fn a_gradient_to_transparent_lays_less_and_less_of_its_colour() {
        let store = Store::in_memory();
        let pixels = empty_pixels(&store, (64, 32));
        let project = photo_project(
            Path::new("still.png"),
            (64, 32),
            vec![pixel_layer("y1", &pixels, Affine::IDENTITY), grade_layer()],
            None,
        );
        let settings = Settings {
            from: [0.0, 1.0, 0.0],
            to: None,
            ..Settings::default()
        };
        let gradient = plan(
            &project,
            painted(&project, Paint::Pixels),
            [[0.5, 0.5], [60.5, 0.5]],
            settings,
        );
        let history = applied(&project, &gradient.ops(&store, &gradient.painted).unwrap());
        let LayerContent::Pixel { pixels: laid, .. } = &layer_of(history.project(), "y1").content
        else {
            panic!("a pixel layer");
        };
        assert!(near(
            pixel_of(&store, laid, (0, 5)),
            linear([0.0, 1.0, 0.0])
        ));
        assert_eq!(pixel_of(&store, laid, (62, 5)), [0.0; 4]);
        let half = pixel_of(&store, laid, (30, 5));
        let [red, green, blue, _] = linear([0.0, 1.0, 0.0]);
        assert!(
            near(half, [0.5 * red, 0.5 * green, 0.5 * blue, 0.5]),
            "{half:?}"
        );
    }

    #[test]
    fn a_radial_gradient_on_a_mask_lays_its_lumas_out_from_its_centre_into_reveal_all() {
        let store = Store::in_memory();
        let pixels = empty_pixels(&store, (64, 32));
        let project = photo_project(
            Path::new("still.png"),
            (64, 32),
            vec![pixel_layer("y1", &pixels, Affine::IDENTITY), grade_layer()],
            None,
        );
        let settings = Settings {
            form: Form::Radial,
            from: [1.0; 3],
            to: Some([0.0; 3]),
            ..Settings::default()
        };
        let gradient = plan(
            &project,
            painted(&project, Paint::Mask),
            [[16.5, 16.5], [24.5, 16.5]],
            settings,
        );
        let ops = gradient.ops(&store, &gradient.painted).unwrap();
        assert_eq!(ops.len(), 1, "{ops:?}");
        let history = applied(&project, &ops);
        let layer = layer_of(history.project(), "y1");
        let Some(Mask { pixels: mask, .. }) = &layer.mask else {
            panic!("a mask set: {:?}", layer.mask);
        };
        assert_eq!(value_of(&store, mask, (16, 16)), 255);
        assert_eq!(value_of(&store, mask, (16, 4)), 0);
        assert_eq!(value_of(&store, mask, (60, 16)), 0);
        // Half the radius out, half the way from white to black.
        let half = i32::from(value_of(&store, mask, (20, 16)));
        assert!((half - 128).abs() <= BYTE, "{half}");
        assert_eq!(layer.content, layer_of(&project, "y1").content);
    }

    #[test]
    fn a_gradient_lays_nothing_outside_the_selection() {
        let store = Store::in_memory();
        let pixels = empty_pixels(&store, (64, 32));
        let selection = Selection {
            mask: mask_with(&store, (64, 32), [0, 0, 32, 32]),
        };
        let project = photo_project(
            Path::new("still.png"),
            (64, 32),
            vec![pixel_layer("y1", &pixels, Affine::IDENTITY), grade_layer()],
            Some(selection),
        );
        let gradient = plan(
            &project,
            painted(&project, Paint::Pixels),
            [[0.5, 0.5], [63.5, 0.5]],
            Settings::default(),
        );
        let history = applied(&project, &gradient.ops(&store, &gradient.painted).unwrap());
        let LayerContent::Pixel { pixels: laid, .. } = &layer_of(history.project(), "y1").content
        else {
            panic!("a pixel layer");
        };
        assert_eq!(pixel_of(&store, laid, (10, 10))[3], 1.0);
        assert_eq!(pixel_of(&store, laid, (31, 31))[3], 1.0);
        assert_eq!(pixel_of(&store, laid, (32, 10)), [0.0; 4]);
        assert_eq!(pixel_of(&store, laid, (50, 20)), [0.0; 4]);
    }

    #[test]
    fn a_gradient_grows_a_layer_smaller_than_the_picture_to_hold_the_picture() {
        let store = Store::in_memory();
        let pixels = empty_pixels(&store, (16, 16));
        let project = photo_project(
            Path::new("still.png"),
            (64, 32),
            vec![pixel_layer("y1", &pixels, Affine::IDENTITY), grade_layer()],
            None,
        );
        let gradient = plan(
            &project,
            painted(&project, Paint::Pixels),
            [[0.5, 0.5], [63.5, 0.5]],
            Settings::default(),
        );
        let history = applied(&project, &gradient.ops(&store, &gradient.painted).unwrap());
        let LayerContent::Pixel {
            pixels: laid,
            transform,
            ..
        } = &layer_of(history.project(), "y1").content
        else {
            panic!("a pixel layer");
        };
        assert_eq!(*transform, Affine::IDENTITY);
        let set = store.set(&Digest::parse(&laid.0).unwrap()).unwrap();
        assert_eq!((set.width, set.height), (64, 32));
        assert_eq!(pixel_of(&store, laid, (60, 20))[3], 1.0);
        assert_eq!(pixel_of(&store, laid, (2, 30))[3], 1.0);
    }

    #[test]
    fn the_options_of_the_gradient_are_merged_and_a_transparent_end_is_null() {
        let merged = Settings::default()
            .merged(&serde_json::json!({"shape": "radial", "to": null, "opacity": 0.25}))
            .unwrap();
        assert_eq!(merged.form, Form::Radial);
        assert_eq!(merged.to, None);
        assert_eq!(merged.from, [0.0; 3]);
        let refusal = Settings::default()
            .merged(&serde_json::json!({"shape": "diamond"}))
            .unwrap_err();
        assert_eq!(refusal.reason, "options");
    }

    #[test]
    fn a_line_turned_with_shift_keeps_its_length_on_a_multiple_of_45_degrees() {
        let turned = super::snapped([0.0, 0.0], [10.0, 1.0]);
        assert!(
            (turned[0] - 10.05).abs() < 0.01 && turned[1].abs() < 1e-9,
            "{turned:?}"
        );
        let diagonal = super::snapped([0.0, 0.0], [5.0, 4.0]);
        assert!((diagonal[0] - diagonal[1]).abs() < 1e-9, "{diagonal:?}");
    }
}
