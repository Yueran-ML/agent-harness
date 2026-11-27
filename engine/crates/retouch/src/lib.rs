//! The mathematics of retouching photographs, on the processor: what the healing, spot healing,
//! patch, content-aware fill and red eye tools of the Photo page do to pixels, what a smoothing
//! layer does, and the items of the beauty layer.
//!
//! Nothing here reads a file, draws on the card or knows a project. Every function takes planes
//! of samples ([`Plane`], the type of `columbina_pixels` that the server and the warping share)
//! and gives planes or changes one in place; every one is pure and deterministic: the same planes
//! and numbers give the same result to the bit, on one thread, in a fixed order.
//!
//! - [`oklab`]: linear Rec.2020 to `OKLab` and back, the space that smoothing and the beauty
//!   items work in.
//! - [`filter`]: the separable Gaussian, the box mean by summed areas, the guided filter, and
//!   bicubic resampling.
//! - [`smooth`]: frequency separation, of a smoothing layer and of the beauty layer's skin.
//!
//! # Conventions
//!
//! - Sample (x, y) of a plane is at index `y · width + x`, its centre at (x + ½, y + ½) in the
//!   plane's own pixels. The planes of one call are of one size and lie over the same pixels,
//!   unless a function says otherwise; a call given planes of different sizes does nothing (or
//!   gives what it says it gives then).
//! - Colours are linear Rec.2020 (1.0 the white of SDR, the engine's `photo::WORKING`) as
//!   premultiplied RGBA, unless a function says display values or `OKLab`.
//! - Masks of `f32` are 0..=1 and masks of `u8` 0..=255.
//! - Lengths (σ, radii, a face's width) are in the plane's own pixels: a caller that works at a
//!   level of the pyramid scales them to it.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "the numerical code counts samples in floats and steps to either side of them, and \
              names its quantities by the letters of their formulas"
)]

pub use columbina_pixels::Plane;

pub mod filter;
pub mod oklab;
pub mod smooth;

/// Whether two planes are of one size.
pub(crate) fn same_size<A, B>(a: &Plane<A>, b: &Plane<B>) -> bool {
    a.width == b.width && a.height == b.height
}

/// Channel `index` of a plane of three channels (L, a or b of `OKLab`), as a plane of its own.
pub(crate) fn channel(plane: &Plane<[f32; 3]>, index: usize) -> Plane<f32> {
    Plane {
        width: plane.width,
        height: plane.height,
        data: plane.data.iter().map(|pixel| pixel[index]).collect(),
    }
}

#[cfg(test)]
mod tests;
