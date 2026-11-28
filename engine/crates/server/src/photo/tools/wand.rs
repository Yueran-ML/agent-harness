//! The magic wand (photo spec §7.7, §8.3, §8.4): a click selects what is like the pixel clicked.
//!
//! As Photoshop's Magic Wand: a pixel is like the one clicked where none of its values is more
//! than `tolerance` (0 to 255) from it; `contiguous`, only what is joined to it side by side
//! through such pixels; `all_layers`, of the photo as it is shown, else of the own pixels of the
//! pixel layer that the tool is bound with (of the background where none is); `antialias`, the
//! edge of what it finds a ramp of a pixel. The keys held at the click choose how it is laid on
//! the selection, over the option `mode`: Shift adds, Alt subtracts, both intersect. A click off
//! the photo asks nothing.
//!
//! The click answers a commit (`super::marquee::commit_of`) whose `finish`, off the monitor's
//! thread, draws the photo and floods it with `select::selected` inside `parts.prober.with`, and
//! returns the one `set_photo_selection` of what it found: one step. Nothing of it is worked out
//! on the monitor's thread, and it draws nothing there.

use columbina_view::{Cursor, PointerKind};
use serde::Deserialize;
use serde_json::Value;

use super::marquee::{committed, pressed, refused_options, within, Begun, Mode, Picked, Selecting};
use super::{Action, Changed, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec};

/// The tolerance where none is given: Photoshop's.
const TOLERANCE: u8 = 32;

/// The options of the magic wand (spec §7.7).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Settings {
    /// How far, in display values of 0 to 255, each value of a pixel like the one clicked is at
    /// most from it.
    tolerance: u8,
    /// Whether only what is joined to the pixel clicked is found.
    contiguous: bool,
    /// Whether the photo as it is shown is compared, or the pixels of the layer bound alone.
    all_layers: bool,
    /// How what it finds is laid on the selection.
    mode: Mode,
    /// Whether the edge of what it finds is a ramp of a pixel.
    antialias: bool,
}

impl Default for Settings {
    /// Photoshop's: a tolerance of 32, contiguous, of all layers, in place of the selection,
    /// anti-aliased.
    fn default() -> Self {
        Settings {
            tolerance: TOLERANCE,
            contiguous: true,
            all_layers: true,
            mode: Mode::Replace,
            antialias: true,
        }
    }
}

/// The options given (`photo.tool`, `photo.tool.set`), each where it is.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Given {
    #[serde(default)]
    tolerance: Option<f64>,
    #[serde(default)]
    contiguous: Option<bool>,
    #[serde(default)]
    all_layers: Option<bool>,
    #[serde(default)]
    mode: Option<Mode>,
    #[serde(default)]
    antialias: Option<bool>,
}

impl Settings {
    /// These, with the options of `given` (an object; null for none) in place of theirs.
    ///
    /// # Errors
    /// `given` is not an object of options of the magic wand, or one of them is out of its bounds
    /// (`options`).
    fn merged(self, given: &Value) -> Result<Settings, ToolRefusal> {
        if given.is_null() {
            return Ok(self);
        }
        let given = Given::deserialize(given)
            .map_err(|error| refused_options(format!("the options of the magic wand: {error}")))?;
        let tolerance = given
            .tolerance
            .map(|tolerance| within("magic wand", "tolerance", tolerance, 0.0, 255.0).map(byte_of))
            .transpose()?;
        Ok(Settings {
            tolerance: tolerance.unwrap_or(self.tolerance),
            contiguous: given.contiguous.unwrap_or(self.contiguous),
            all_layers: given.all_layers.unwrap_or(self.all_layers),
            mode: given.mode.unwrap_or(self.mode),
            antialias: given.antialias.unwrap_or(self.antialias),
        })
    }
}

/// `value`, from 0 to 255, rounded to a byte.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded and held to a byte first"
)]
fn byte_of(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

/// The magic wand bound (see the module): its options, and the pixel layer whose own pixels it
/// compares where it does not compare all layers.
struct Wand {
    settings: Settings,
    layer: Option<String>,
}

impl Wand {
    /// A click at `event` (the left button) on the photo as `begun` holds it, of an output of
    /// `output` pixels: what it asks; none off the photo.
    fn click(&self, begun: Begun, event: &ToolEvent, output: (u32, u32)) -> Option<Selecting> {
        let [x, y] = event.output;
        let on = (0.0..f64::from(output.0)).contains(&x) && (0.0..f64::from(output.1)).contains(&y);
        if !on {
            return None;
        }
        let settings = self.settings;
        let layer = if settings.all_layers {
            None
        } else {
            self.layer.clone()
        };
        Some(Selecting {
            begun,
            picked: Picked::Wand {
                at: event.output,
                tolerance: settings.tolerance,
                contiguous: settings.contiguous,
                all_layers: settings.all_layers,
                layer,
            },
            mode: Mode::held(event.shift, event.alt, settings.mode),
            feather: 0.0,
            antialias: settings.antialias,
        })
    }
}

impl Tool for Wand {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        if event.kind != PointerKind::Down || !pressed(event) {
            return Ok(Changed::Nothing);
        }
        let begun = Begun::of(context)?;
        Ok(self
            .click(begun, event, context.framing.output)
            .map_or(Changed::Nothing, committed))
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
        if action == Action::Reset {
            self.settings = Settings::default();
        }
        Ok(Changed::Nothing)
    }

    fn marks(&self, _context: &ToolContext<'_>) -> ToolMarks {
        ToolMarks::default()
    }

    fn cursor(&self) -> Cursor {
        Cursor::Crosshair
    }
}

/// The magic wand of `spec`, its options merged over its defaults (spec §7.7), comparing the own
/// pixels of `spec.layer` where it does not compare all layers.
///
/// # Errors
/// An option is not one of the magic wand's, or is out of its bounds (`options`).
pub fn make(spec: &ToolSpec, _context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    Ok(Box::new(Wand {
        settings: Settings::default().merged(&spec.options)?,
        layer: spec.layer.clone(),
    }))
}

#[cfg(test)]
mod tests {
    //! The magic wand held to what it is: a click with Shift adds what it finds, with Alt
    //! subtracts and with both intersects, over the option; a click off the photo asks nothing; of
    //! its own pixels it names the layer bound, of all layers none; the options merge and are
    //! refused out of their bounds; and, on a card, a click with Shift adds the region it finds to
    //! the selection that a click before made, where a click without it replaces that, and the
    //! wand bound commits as it is pressed and draws nothing.
    //!
    //! The tests that draw need a graphics card (or the software adapter of the system): without
    //! one they are skipped (`columbina_compose::gpu_for_tests`).
    //!
    //! Bounds of this file that are guesses until the tests run:
    //!
    //! | bound | test | why it is a guess |
    //! |---|---|---|
    //! | 255 and 0 four pixels within and beyond the edges of what is found | `a_wand_click_with_shift_adds_what_it_finds_to_the_selection` | the ramp of a pixel at an anti-aliased edge (a feather of σ ½) reaches no farther |

    use columbina_model::layers::Hash;
    use columbina_model::Frame;
    use columbina_pixels::Digest;
    use serde_json::json;

    use super::*;
    use crate::photo::tools::marquee::tests::{begun, down, event, up, Fixture};
    use crate::photo::tools::Paint;

    /// A wand of `settings`, bound with the layer `layer`, or none.
    fn wand(settings: Settings, layer: Option<&str>) -> Wand {
        Wand {
            settings,
            layer: layer.map(str::to_owned),
        }
    }

    #[test]
    fn a_wand_click_with_shift_adds_with_alt_subtracts_and_with_both_intersects_over_the_option() {
        let tool = wand(
            Settings {
                mode: Mode::Intersect,
                ..Settings::default()
            },
            None,
        );
        let click = |shift: bool, alt: bool| {
            tool.click(
                begun(None),
                &event(PointerKind::Down, [5.0, 6.0], shift, alt),
                (64, 32),
            )
            .expect("on the photo")
        };
        assert_eq!(
            click(true, false),
            Selecting {
                begun: begun(None),
                picked: Picked::Wand {
                    at: [5.0, 6.0],
                    tolerance: TOLERANCE,
                    contiguous: true,
                    all_layers: true,
                    layer: None,
                },
                mode: Mode::Add,
                feather: 0.0,
                antialias: true,
            }
        );
        assert_eq!(click(false, true).mode, Mode::Subtract);
        assert_eq!(click(true, true).mode, Mode::Intersect);
        assert_eq!(click(false, false).mode, Mode::Intersect);
    }

    #[test]
    fn a_click_off_the_photo_asks_nothing_and_one_of_its_own_pixels_names_the_layer_bound() {
        let shown = wand(Settings::default(), Some("y2"));
        for off in [[-0.5, 5.0], [64.0, 5.0], [5.0, 32.0], [f64::NAN, 5.0]] {
            assert_eq!(
                shown.click(begun(None), &down(off), (64, 32)),
                None,
                "{off:?}"
            );
        }
        // Of all layers, the layer bound is not named; of its own pixels, it is.
        let corner = [63.5, 31.5];
        let all = shown.click(begun(None), &down(corner), (64, 32)).unwrap();
        assert!(matches!(all.picked, Picked::Wand { layer: None, .. }));
        let own = wand(
            Settings {
                all_layers: false,
                contiguous: false,
                tolerance: 0,
                antialias: false,
                ..Settings::default()
            },
            Some("y2"),
        );
        let found = own.click(begun(None), &down(corner), (64, 32)).unwrap();
        assert_eq!(
            found.picked,
            Picked::Wand {
                at: corner,
                tolerance: 0,
                contiguous: false,
                all_layers: false,
                layer: Some("y2".into()),
            }
        );
        assert!(!found.antialias);
    }

    #[test]
    fn the_options_of_the_wand_are_merged_over_its_own_and_refused_out_of_their_bounds() {
        let settings = Settings::default()
            .merged(&json!({"tolerance": 10.4, "contiguous": false, "mode": "subtract"}))
            .unwrap();
        assert_eq!(
            settings,
            Settings {
                tolerance: 10,
                contiguous: false,
                mode: Mode::Subtract,
                ..Settings::default()
            }
        );
        assert_eq!(
            settings
                .merged(&json!({"antialias": false, "all_layers": false}))
                .unwrap(),
            Settings {
                antialias: false,
                all_layers: false,
                ..settings
            }
        );
        assert_eq!(settings.merged(&Value::Null).unwrap(), settings);
        for wrong in [
            json!({"tolerance": 256}),
            json!({"tolerance": -1}),
            json!({"all_layers": 1}),
            json!({"feather": 2}),
            json!("wand"),
        ] {
            assert_eq!(
                settings.merged(&wrong).unwrap_err().reason,
                "options",
                "{wrong}"
            );
        }
    }

    #[test]
    fn a_wand_click_with_shift_adds_what_it_finds_to_the_selection() {
        let two_reds = |x: u32, _: u32| {
            if (20..28).contains(&x) {
                [20, 30, 200]
            } else {
                [200, 30, 30]
            }
        };
        let Some(mut fixture) = Fixture::new((64, 32), &Frame::default(), two_reds) else {
            return;
        };
        let tool = wand(Settings::default(), None);
        let across = |mask: &columbina_pixels::Plane<u8>| {
            [mask.at(10, 16), mask.at(24, 16), mask.at(40, 16)]
        };
        // A click finds the red that it is on, which the blue keeps from the other red.
        let left = tool
            .click(fixture.begun(), &down([5.0, 5.0]), (64, 32))
            .expect("on the photo");
        let ops = fixture.ops_of(&left);
        assert_eq!(ops.len(), 1);
        assert_eq!(across(&fixture.mask_of(&ops[0])), [255, 0, 0]);
        let made = ops[0]["selection"]["mask"].as_str().unwrap().to_owned();
        fixture.select(Hash(made));
        // With Shift, a click on the other red adds it.
        let added = tool
            .click(
                fixture.begun(),
                &event(PointerKind::Down, [40.0, 5.0], true, false),
                (64, 32),
            )
            .unwrap();
        assert_eq!(added.mode, Mode::Add);
        let ops = fixture.ops_of(&added);
        assert_eq!(across(&fixture.mask_of(&ops[0])), [255, 0, 255]);
        // Without it, the click replaces the selection.
        let replaced = tool
            .click(fixture.begun(), &down([40.0, 5.0]), (64, 32))
            .unwrap();
        let ops = fixture.ops_of(&replaced);
        assert_eq!(across(&fixture.mask_of(&ops[0])), [0, 0, 255]);
    }

    #[test]
    fn the_wand_bound_commits_as_it_is_pressed_and_draws_nothing() {
        let Some(mut fixture) = Fixture::new((64, 32), &Frame::default(), |_, _| [90, 90, 90])
        else {
            return;
        };
        let spec = ToolSpec {
            kind: "wand".into(),
            layer: Some("y2".into()),
            paint: Paint::Pixels,
            name: None,
            options: json!({"tolerance": 12, "all_layers": false}),
        };
        let mut tool = make(&spec, &mut fixture.context()).unwrap();
        assert_eq!(tool.cursor(), Cursor::Crosshair);
        let pressed = tool
            .pointer(&mut fixture.context(), &down([5.0, 5.0]))
            .unwrap();
        let Changed::Commit(commit) = pressed else {
            panic!("a click commits as it is pressed");
        };
        assert_eq!(commit.staged, [] as [Digest; 0]);
        let released = tool
            .pointer(&mut fixture.context(), &up([5.0, 5.0]))
            .unwrap();
        assert!(matches!(released, Changed::Nothing));
        // Off the photo, a press asks nothing.
        let off = tool
            .pointer(&mut fixture.context(), &down([70.0, 5.0]))
            .unwrap();
        assert!(matches!(off, Changed::Nothing));
        assert_eq!(tool.marks(&fixture.context()), ToolMarks::default());
    }
}
