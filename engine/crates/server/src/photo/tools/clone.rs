//! The clone stamp (photo spec §7.7 `clone`): the healing brush's source and stroke (`heal`),
//! with no correction.
//!
//! Alt+click sets the source point; aligned, the offset of the first stroke after it is kept, as
//! the healing brush keeps it. Each dab of a stroke (placed by the brush engine, §7.9a) is laid
//! into the stroke's buffer by the tool's flow (`S ← S + a·(1 − S)`, `a = flow · c`), and the
//! stroke's total is held to its opacity: the source, sampled as the tool samples (§9.1) and
//! shifted by the offset, is laid over the Retouch layer as it was at the down by `opacity · S`
//! (`retouch::write_patch` moves each pixel of the layer toward it by that share), a plain copy,
//! Photoshop's model of flow and opacity. What a stroke shows while it is drawn is what it
//! leaves; on up it is laid into the Retouch layer as one `set_layer` (or the `add_layer` of a new
//! one, below the lowest warp), one step.

use columbina_pixels::{Plane, Rect};

use super::heal::{byte, Coverage, Laying, Patch, Pixels, Sourced};
use super::{Tool, ToolContext, ToolRefusal, ToolSpec};

/// The clone stamp of `spec` (§7.7 `clone`): opaque and of full flow unless set.
///
/// # Errors
/// `spec` asks for a mask, or an option is not what it may be.
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    let laying = Laying::Copied {
        opacity: 1.0,
        flow: 1.0,
    };
    Ok(Box::new(Sourced::new(laying, spec, context)?))
}

/// What the clone stamp lays over `rect` of the picture: the source shifted by `offset` (the
/// destination less the source), by `opacity` times the stroke's buffer `coverage`.
///
/// # Errors
/// The pixels cannot be drawn or read.
pub(super) fn copied(
    pixels: &mut dyn Pixels,
    coverage: &Coverage,
    offset: (i64, i64),
    opacity: f32,
    rect: Rect,
) -> Result<Patch, ToolRefusal> {
    let source = pixels.shifted(rect, offset)?;
    Ok(laid(
        source,
        &coverage.plane(rect),
        opacity,
        (rect.x0, rect.y0),
    ))
}

/// `source`, at `origin` of the picture, laid by `opacity · buffer` at each pixel: wholly where
/// that is 1, not at all where it is 0.
#[must_use]
pub(super) fn laid(
    source: Plane<[f32; 4]>,
    buffer: &Plane<f32>,
    opacity: f32,
    origin: (i64, i64),
) -> Patch {
    let held = opacity.clamp(0.0, 1.0);
    let mask = Plane {
        width: buffer.width,
        height: buffer.height,
        data: buffer.data.iter().map(|value| byte(held * value)).collect(),
    };
    Patch {
        origin,
        pixels: source,
        mask,
    }
}

#[cfg(test)]
mod tests {
    use super::super::heal::tests::{rect, Painted};
    use super::super::heal::{float, index_in, single, Dab, Lay};
    use super::*;

    /// A picture whose colour tells where each of its pixels is.
    fn placed(x: f64, y: f64) -> [f32; 4] {
        [single(x / 100.0), single(y / 100.0), 0.5, 1.0]
    }

    #[test]
    fn the_clone_stamp_copies_exactly_at_opacity_1() {
        let picture = (80, 60);
        let mut pixels = Painted {
            picture,
            colour: placed,
        };
        let mut buffer = Coverage::default();
        buffer.lay(
            Dab {
                centre: [50.0, 30.0],
                radius: 8.0,
            },
            1.0,
            Lay::Flow(1.0),
            picture,
        );
        let around = rect(40, 20, 60, 40);
        let patch = copied(&mut pixels, &buffer, (30, 5), 1.0, around).unwrap();
        for y in 20..40_i64 {
            for x in 40..60_i64 {
                let at = index_in(around, x, y).unwrap();
                let centre = (float(x) + 0.5, float(y) + 0.5);
                let source = placed(centre.0 - 30.0, centre.1 - 5.0);
                assert_eq!(patch.pixels.data[at], source, "({x}, {y})");
                let inside = (centre.0 - 50.0).hypot(centre.1 - 30.0) < 8.0;
                let wanted = if inside { 255 } else { 0 };
                assert_eq!(patch.mask.data[at], wanted, "({x}, {y})");
            }
        }
    }

    #[test]
    fn flow_accumulates_within_a_stroke_and_opacity_holds_its_total() {
        let picture = (20, 20);
        let mut buffer = Coverage::default();
        let dab = Dab {
            centre: [10.0, 10.0],
            radius: 4.0,
        };
        buffer.lay(dab, 1.0, Lay::Flow(0.5), picture);
        buffer.lay(dab, 1.0, Lay::Flow(0.5), picture);
        let one = rect(10, 10, 11, 11);
        assert_eq!(buffer.plane(one).data, vec![0.75]);
        let source = Plane::new(1, 1, [1.0_f32, 1.0, 1.0, 1.0]);
        let patch = laid(source.clone(), &buffer.plane(one), 0.6, (10, 10));
        assert_eq!(patch.pixels, source);
        // 0.6 · 0.75 of 255.
        assert_eq!(patch.mask.data, vec![115]);
    }
}
