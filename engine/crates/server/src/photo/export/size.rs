//! The size that a photo is exported at, and the scale that it is drawn at to make it.
//!
//! A photo is exported at its own size (that of its frame), or made smaller (or larger, with
//! `enlarge`) so that its longer side, or its shorter side, is so many pixels, so that it fits
//! within a width and a height, or by a percentage. Without `enlarge`, a size larger than its
//! own is its own. The sides keep the photo's proportions, each to the nearest pixel, the side
//! asked for exactly.

use serde::Deserialize;
use serde_json::json;

use super::super::geometry;
use crate::rpc::Fault;

/// The most pixels on a side of an exported photo: what a JPEG holds, for every format.
pub const MOST_SIDE: u32 = 65_535;

/// The largest percentage that a photo is made.
pub const MOST_PERCENT: f64 = 1000.0;

/// The size that a photo is exported at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, serde::Serialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Size {
    /// Its own.
    #[default]
    Original,
    /// Its longer side `pixels` long.
    LongEdge { pixels: u32 },
    /// Its shorter side `pixels` long.
    ShortEdge { pixels: u32 },
    /// As large as fits within `width` × `height`.
    Fit { width: u32, height: u32 },
    /// `percent` of its own.
    Percent { percent: f64 },
}

impl Size {
    /// Check it before anything is written.
    ///
    /// # Errors
    /// A side is 0 or more than [`MOST_SIDE`], or a percentage is not more than 0 or is more
    /// than [`MOST_PERCENT`] (`-32602`, `size`).
    pub fn check(self) -> Result<(), Fault> {
        let side = |pixels: u32| (1..=MOST_SIDE).contains(&pixels);
        let fine = match self {
            Size::Original => true,
            Size::LongEdge { pixels } | Size::ShortEdge { pixels } => side(pixels),
            Size::Fit { width, height } => side(width) && side(height),
            Size::Percent { percent } => {
                percent.is_finite() && percent > 0.0 && percent <= MOST_PERCENT
            }
        };
        if fine {
            Ok(())
        } else {
            Err(Fault::params(format!(
                "a photo is exported at sides of 1 to {MOST_SIDE} pixels, or at more than 0 and \
                 at most {MOST_PERCENT} %, not {}",
                json!(self)
            ))
            .with_data(json!({"reason": "size"})))
        }
    }
}

/// What an export makes of a photo: the size it writes, and the scale and the size that the
/// photo is drawn at, from which that is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub size: (u32, u32),
    pub scale: f64,
    pub drawn: (u32, u32),
}

/// A side of `length` pixels, the nearest whole number of 1 or more.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to 1..=u32::MAX before it is made a whole number"
)]
fn side(length: f64) -> u32 {
    if length.is_finite() {
        length.round().clamp(1.0, f64::from(u32::MAX)) as u32
    } else {
        1
    }
}

/// What an export of a photo of `output` pixels (its own size) at `size` makes (see the
/// module). The photo is drawn at its own size where it is written at it, or larger; else at
/// the smallest scale of a power of 2 that is not less than the size written, so that what is
/// drawn is made smaller by at most half (`super::pixels`).
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "a number of halvings, from 0 to 30"
)]
pub fn shape(output: (u32, u32), size: Size, enlarge: bool) -> Shape {
    let (width, height) = (f64::from(output.0), f64::from(output.1));
    let (ratio, wanted) = match size {
        Size::Original => (1.0, output),
        Size::LongEdge { pixels } => {
            let ratio = f64::from(pixels) / width.max(height);
            if output.0 >= output.1 {
                (ratio, (pixels, side(height * ratio)))
            } else {
                (ratio, (side(width * ratio), pixels))
            }
        }
        Size::ShortEdge { pixels } => {
            let ratio = f64::from(pixels) / width.min(height);
            if output.0 <= output.1 {
                (ratio, (pixels, side(height * ratio)))
            } else {
                (ratio, (side(width * ratio), pixels))
            }
        }
        Size::Fit {
            width: most_width,
            height: most_height,
        } => {
            let ratio = (f64::from(most_width) / width).min(f64::from(most_height) / height);
            (
                ratio,
                (
                    side(width * ratio).min(most_width),
                    side(height * ratio).min(most_height),
                ),
            )
        }
        Size::Percent { percent } => {
            let ratio = percent / 100.0;
            (ratio, geometry::grid(output, ratio))
        }
    };
    if wanted == output || (!enlarge && ratio >= 1.0) {
        return Shape {
            size: output,
            scale: 1.0,
            drawn: output,
        };
    }
    let scale = if ratio >= 1.0 {
        1.0
    } else {
        let halvings = ((1.0 / ratio).log2() + 1e-9).floor().clamp(0.0, 30.0);
        0.5_f64.powi(halvings as i32)
    };
    Shape {
        size: wanted,
        scale,
        drawn: geometry::grid(output, scale),
    }
}
