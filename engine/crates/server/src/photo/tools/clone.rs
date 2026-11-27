//! The clone stamp (photo spec §7.7 `clone`): the healing brush's source and stroke (`heal`),
//! with no correction.
//!
//! Alt+click sets the source point; aligned, the offset of the first stroke after it is kept, as
//! the healing brush keeps it. Each dab of a stroke is laid into the stroke's buffer by the
//! tool's flow (`S ← S + a·(1 − S)`, `a = flow · c`, §7.9a), and the stroke's total is held to its
//! opacity: the source, sampled as the tool samples (§9.1) and shifted by the offset, is laid
//! over the destination by `opacity · S`, a plain copy. What a stroke shows while it is drawn is
//! what it leaves; on up it is written, opaque where the buffer is not 0, into the Retouch layer
//! as one `set_layer` (or the `add_layer` of a new one, below the lowest warp), one step.

use columbina_pixels::{Plane, Rect};

use super::heal::{mixed, Coverage, Laying, Patch, Pixels, Sourced};
use super::{Tool, ToolContext, ToolRefusal, ToolSpec};
use crate::rpc::Fault;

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

/// What the clone stamp leaves over `rect` of the picture: the source shifted by `offset` (the
/// destination less the source) laid over the destination by `opacity` times the stroke's
/// buffer `coverage`, written where that is not 0.
///
/// # Errors
/// The pixels cannot be drawn or read.
pub(super) fn copied(
    pixels: &mut dyn Pixels,
    coverage: &Coverage,
    offset: (i64, i64),
    opacity: f32,
    rect: Rect,
) -> Result<Patch, Fault> {
    let dest = pixels.at(rect)?;
    let source = pixels.shifted(rect, offset)?;
    Ok(laid(
        &dest,
        &source,
        &coverage.plane(rect),
        opacity,
        (rect.x0, rect.y0),
    ))
}

/// `source` laid over `dest` by `opacity · buffer` at each pixel, at `origin` of the picture: the
/// source itself where that is 1, written where it is not 0.
#[must_use]
pub(super) fn laid(
    dest: &Plane<[f32; 4]>,
    source: &Plane<[f32; 4]>,
    buffer: &Plane<f32>,
    opacity: f32,
    origin: (i64, i64),
) -> Patch {
    let held = opacity.clamp(0.0, 1.0);
    let weight = Plane {
        width: buffer.width,
        height: buffer.height,
        data: buffer.data.iter().map(|value| held * value).collect(),
    };
    let mask = Plane {
        width: buffer.width,
        height: buffer.height,
        data: weight
            .data
            .iter()
            .map(|value| if *value > 0.0 { 255 } else { 0 })
            .collect(),
    };
    Patch {
        origin,
        pixels: mixed(dest, source, &weight),
        mask,
    }
}

#[cfg(test)]
mod tests {
    use super::super::heal::tests::{rect, Painted};
    use super::super::heal::{Dab, Lay};
    use super::*;

    /// A picture whose colour tells where each of its pixels is.
    fn placed(x: f64, y: f64) -> [f32; 4] {
        [
            super::super::heal::single(x / 100.0),
            super::super::heal::single(y / 100.0),
            0.5,
            1.0,
        ]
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
        for y in 20..40 {
            for x in 40..60 {
                let at = usize::try_from((y - 20) * 20 + (x - 40)).unwrap();
                let inside = (f64::from(x) + 0.5 - 50.0).hypot(f64::from(y) + 0.5 - 30.0) < 8.0;
                if inside {
                    let source = placed(f64::from(x - 30) + 0.5, f64::from(y - 5) + 0.5);
                    assert_eq!(patch.pixels.data[at], source, "({x}, {y})");
                    assert_eq!(patch.mask.data[at], 255);
                } else {
                    assert_eq!(patch.mask.data[at], 0, "({x}, {y})");
                    assert_eq!(
                        patch.pixels.data[at],
                        placed(f64::from(x) + 0.5, f64::from(y) + 0.5)
                    );
                }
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
        let dest = Plane::new(1, 1, [0.0_f32, 0.0, 0.0, 1.0]);
        let source = Plane::new(1, 1, [1.0_f32, 1.0, 1.0, 1.0]);
        let patch = laid(&dest, &source, &buffer.plane(one), 0.6, (10, 10));
        let got = patch.pixels.data[0];
        for channel in 0..3 {
            assert!((got[channel] - 0.45).abs() < 1e-6, "{got:?}");
        }
        assert_eq!(got[3], 1.0);
        assert_eq!(patch.mask.data, vec![255]);
    }
}
