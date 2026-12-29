//! Red eye (photo spec §7.7 `red_eye`, §9.6): a click, or a box dragged over an eye.
//!
//! Within the box (the one dragged, or for a click a square of 3 % of the picture's short side
//! about it) the red pupil is found by its display colour: a pixel is red where its r is above
//! 0.1 and r / (g + b + ε) above 1.5, and the red region nearest the box's centre is the pupil
//! (`clavilux_retouch::redeye::correct`). It is grown by `pupil` times its radius, and within it
//! each pixel keeps its luma times `1 − darken` and loses its chroma, its edge feathered over a
//! pixel. The pixels are sampled "current and below" (§9.1) and made display values for the
//! finding (`photo::pictures::to_display`); what is corrected is written, opaque, into the
//! Retouch layer: one `set_layer` (or the `add_layer` of a new one, below the lowest warp), one
//! step. A box with no red pupil in it is refused (`red_eye`) and changes nothing.

use std::sync::Arc;

use clavilux_pixels::{Plane, Rect};
use clavilux_retouch::redeye;
use clavilux_view::{Cursor, PointerKind};
use serde_json::Value;

use super::heal::{
    above, at_retouch, below, clipped, commit, current, ends, float, grown, is_empty, name_of,
    picture_of, pixels_only, pressed, refusal, share_of, written, Job, Patch, Pixels, MARGIN,
};
use super::sample::Sample;
use super::{Action, Changed, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec};
use crate::photo::pictures;

/// How much the pupil is grown, of its radius, and how much it is darkened, unless set (§7.7).
const PUPIL: f32 = 0.5;
const DARKEN: f32 = 0.5;

/// A pointer that moved less than this between its down and its up, in picture pixels each way,
/// is a click.
const CLICK: f64 = 3.0;

/// The side of the square looked in about a click, of the picture's short side (§9.6), and the
/// least side of it, in pixels.
const CLICK_SIDE: f64 = 0.03;
const LEAST_SIDE: f64 = 4.0;

/// The box that red eye looks in (§9.6), from the down at `from` to the up at `to`: the box
/// dragged; or, where the pointer did not move (a click), the square of [`CLICK_SIDE`] of the
/// picture's short side about the up. Within the picture.
fn box_of(from: [f64; 2], to: [f64; 2], picture: (u32, u32)) -> Rect {
    let dragged = (to[0] - from[0]).abs() >= CLICK || (to[1] - from[1]).abs() >= CLICK;
    let rect = if dragged {
        Rect {
            x0: below(from[0].min(to[0])),
            y0: below(from[1].min(to[1])),
            x1: above(from[0].max(to[0])),
            y1: above(from[1].max(to[1])),
        }
    } else {
        let short = f64::from(picture.0.min(picture.1));
        let half = 0.5 * (CLICK_SIDE * short).max(LEAST_SIDE);
        Rect {
            x0: below(to[0] - half),
            y0: below(to[1] - half),
            x1: above(to[0] + half),
            y1: above(to[1] + half),
        }
    };
    clipped(rect, picture)
}

/// What red eye reads about its box: the pixels as far as the pupil can be grown beyond it, and
/// the box there (`[x0, y0, x1, y1]` of their pixels).
struct Eye {
    region: Rect,
    linear: Plane<[f32; 4]>,
    inside: [u32; 4],
}

/// The pixels about `eye` that red eye needs, the pupil being grown by `pupil` of its radius.
fn read_eye(pixels: &mut dyn Pixels, eye: Rect, pupil: f32) -> Result<Eye, ToolRefusal> {
    let picture = pixels.picture();
    let long = (eye.x1 - eye.x0).max(eye.y1 - eye.y0);
    let reach = above(f64::from(pupil.max(0.0)) * float(long)) + MARGIN + 1;
    let region = grown(eye, reach, picture);
    let linear = pixels.at(region)?;
    let inside = [
        eye.x0 - region.x0,
        eye.y0 - region.y0,
        eye.x1 - region.x0,
        eye.y1 - region.y0,
    ]
    .map(|side| u32::try_from(side).unwrap_or(0));
    Ok(Eye {
        region,
        linear,
        inside,
    })
}

/// The red pupil of `eye` corrected (§9.6): what is written, none where the box holds no red.
fn corrected(eye: Eye, pupil: f32, darken: f32) -> Option<Patch> {
    let display = Plane {
        width: eye.linear.width,
        height: eye.linear.height,
        data: eye
            .linear
            .data
            .iter()
            .map(|pixel| {
                let [red, green, blue] = pictures::to_display(*pixel);
                [red, green, blue, pixel[3]]
            })
            .collect(),
    };
    let mut linear = eye.linear;
    let mask = redeye::correct(&display, &mut linear, eye.inside, pupil, darken)?;
    Some(Patch {
        origin: (eye.region.x0, eye.region.y0),
        pixels: linear,
        mask: written(&mask),
    })
}

/// The refusal of a box that holds no red pupil.
fn no_pupil() -> ToolRefusal {
    ToolRefusal {
        reason: "red_eye",
        message: "there is no red pupil in the box".to_owned(),
    }
}

/// A box being dragged: its corners at the Retouch layer's place and as the view shows them.
struct Corners {
    from: [f64; 2],
    to: [f64; 2],
    from_shown: [f64; 2],
    to_shown: [f64; 2],
}

/// The red eye tool.
struct Pupils {
    pupil: f32,
    darken: f32,
    photo: String,
    chosen: Option<String>,
    name: String,
    drag: Option<Corners>,
}

impl Pupils {
    /// Its options changed by those that `options` gives, every one read before any is changed.
    fn set(&mut self, options: &Value) -> Result<(), ToolRefusal> {
        let pupil = share_of(options, "pupil")?;
        let darken = share_of(options, "darken")?;
        self.pupil = pupil.unwrap_or(self.pupil);
        self.darken = darken.unwrap_or(self.darken);
        Ok(())
    }

    /// The commit of the box of `corners` (§9.6).
    fn committed(
        &self,
        context: &ToolContext<'_>,
        corners: &Corners,
    ) -> Result<Changed, ToolRefusal> {
        let (_, version) =
            current(context.project, &self.photo).map_err(|fault| refusal(&fault))?;
        let picture = picture_of(context.drawer.library(), context.project, &self.photo)
            .map_err(|fault| refusal(&fault))?;
        let eye = box_of(corners.from, corners.to, picture);
        if is_empty(eye) {
            return Ok(Changed::Marks);
        }
        let job = Job {
            photo: self.photo.clone(),
            version,
            chosen: self.chosen.clone(),
            name: self.name.clone(),
            sample: Sample::CurrentAndBelow,
            gpu: Arc::clone(context.drawer.gpu()),
        };
        let (pupil, darken) = (self.pupil, self.darken);
        Ok(Changed::Commit(commit(
            job,
            vec![],
            move |pixels| read_eye(pixels, eye, pupil),
            move |read, _| corrected(read, pupil, darken).ok_or_else(no_pupil),
        )))
    }
}

impl Tool for Pupils {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        // The pointer at the Retouch layer's place, whether or not the page names that layer.
        let event = &ToolEvent {
            at_target: at_retouch(context, self.chosen.as_deref(), event),
            ..*event
        };
        match event.kind {
            PointerKind::Down if pressed(event) => {
                self.drag = Some(Corners {
                    from: event.at_target,
                    to: event.at_target,
                    from_shown: event.at,
                    to_shown: event.at,
                });
                Ok(Changed::Marks)
            }
            PointerKind::Move => {
                if let Some(corners) = self.drag.as_mut() {
                    corners.to = event.at_target;
                    corners.to_shown = event.at;
                }
                Ok(Changed::Marks)
            }
            PointerKind::Up | PointerKind::Cancel if ends(event) => {
                let Some(mut corners) = self.drag.take() else {
                    return Ok(Changed::Marks);
                };
                corners.to = event.at_target;
                self.committed(context, &corners)
            }
            PointerKind::Down
            | PointerKind::Up
            | PointerKind::Cancel
            | PointerKind::Wheel
            | PointerKind::Leave
            | PointerKind::Discard => Ok(Changed::Marks),
        }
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
            Action::Cancel | Action::Reset => {
                self.drag = None;
                Changed::Marks
            }
            Action::Commit | Action::ClearSource => Changed::Nothing,
        })
    }

    fn marks(&self, _context: &ToolContext<'_>) -> ToolMarks {
        let Some(corners) = &self.drag else {
            return ToolMarks::default();
        };
        let ([x0, y0], [x1, y1]) = (corners.from_shown, corners.to_shown);
        ToolMarks {
            lines: vec![vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]],
            ..ToolMarks::default()
        }
    }

    fn cursor(&self) -> Cursor {
        Cursor::Crosshair
    }
}

/// The red eye tool of `spec` (§7.7 `red_eye`).
///
/// # Errors
/// `spec` asks for a mask, or an option is not what it may be.
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    pixels_only(spec)?;
    let mut tool = Pupils {
        pupil: PUPIL,
        darken: DARKEN,
        photo: context.photo.to_owned(),
        chosen: spec.layer.clone(),
        name: name_of(spec),
        drag: None,
    };
    tool.set(&spec.options)?;
    Ok(Box::new(tool))
}

#[cfg(test)]
mod tests {
    //! The bounds that these tests hold pixels to, guessed before they were first run:
    //!
    //! | bound | what | guessed |
    //! |---|---|---|
    //! | `GREY` | the luma of a corrected pupil from half the luma of its red | 1e-3 |

    use super::super::heal::index_in;
    use super::super::heal::tests::Painted;
    use super::*;

    const GREY: f32 = 1e-3;

    /// The luma of a linear colour of Rec.2020.
    fn luma(pixel: [f32; 4]) -> f32 {
        0.2627 * pixel[0] + 0.6780 * pixel[1] + 0.0593 * pixel[2]
    }

    const SKIN: [f32; 4] = [0.8, 0.55, 0.45, 1.0];
    const RED: [f32; 4] = [0.6, 0.03, 0.03, 1.0];

    /// Skin with a red pupil at (20, 20) and a red spot at (34, 20), outside the box of the eye.
    fn face(x: f64, y: f64) -> [f32; 4] {
        if (x - 20.0).hypot(y - 20.0) < 4.0 || (x - 34.0).hypot(y - 20.0) < 3.0 {
            RED
        } else {
            SKIN
        }
    }

    #[test]
    fn red_eye_darkens_the_planted_pupil_only() {
        let picture = (64, 40);
        let mut pixels = Painted {
            picture,
            colour: face,
        };
        let eye = box_of([12.0, 12.0], [28.0, 28.0], picture);
        let read = read_eye(&mut pixels, eye, PUPIL).unwrap();
        let region = read.region;
        let patch = corrected(read, PUPIL, DARKEN).unwrap();
        let at = |x: i64, y: i64| index_in(region, x, y).unwrap();
        let centre = patch.pixels.data[at(20, 20)];
        assert_eq!(patch.mask.data[at(20, 20)], 255);
        assert!((centre[0] - centre[1]).abs() < GREY && (centre[1] - centre[2]).abs() < GREY);
        assert!((luma(centre) - 0.5 * luma(RED)).abs() < GREY, "{centre:?}");
        assert_eq!(centre[3], 1.0);
        // The red spot outside the box, and the skin, are left as they were.
        assert_eq!(patch.mask.data[at(34, 20)], 0);
        assert_eq!(patch.pixels.data[at(34, 20)], RED);
        assert_eq!(patch.mask.data[at(13, 35)], 0);
        assert_eq!(patch.pixels.data[at(13, 35)], SKIN);
    }

    #[test]
    fn a_box_with_no_red_pupil_in_it_corrects_nothing() {
        let picture = (64, 40);
        let mut pixels = Painted {
            picture,
            colour: |_: f64, _: f64| SKIN,
        };
        let eye = box_of([40.0, 10.0], [60.0, 30.0], picture);
        let read = read_eye(&mut pixels, eye, PUPIL).unwrap();
        assert!(corrected(read, PUPIL, DARKEN).is_none());
    }

    #[test]
    fn a_click_looks_in_a_square_of_3_percent_of_the_short_side_about_it() {
        let rect = box_of([101.0, 99.0], [100.0, 100.0], (4000, 3000));
        assert_eq!(
            rect,
            Rect {
                x0: 55,
                y0: 55,
                x1: 145,
                y1: 145
            }
        );
        let dragged = box_of([10.0, 30.0], [40.5, 12.0], (4000, 3000));
        assert_eq!(
            dragged,
            Rect {
                x0: 10,
                y0: 12,
                x1: 41,
                y1: 30
            }
        );
    }
}
