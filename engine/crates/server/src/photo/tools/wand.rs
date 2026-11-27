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
    fn merged(&self, given: &Value) -> Result<Settings, ToolRefusal> {
        if given.is_null() {
            return Ok(*self);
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
        let settings = self.settings;
        on.then(|| Selecting {
            begun,
            picked: Picked::Wand {
                at: event.output,
                tolerance: settings.tolerance,
                contiguous: settings.contiguous,
                all_layers: settings.all_layers,
                layer: if settings.all_layers {
                    None
                } else {
                    self.layer.clone()
                },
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
