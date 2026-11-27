//! The warps of photos (photo plan P15 and BE2): the displacement fields of the liquify layers
//! and of the reshape layers, the dabs that paint them, the check that keeps them from folding,
//! the drawing of a picture through one, and the straight lines that tell a warp what it should
//! not bend.
//!
//! Every field here is a backward map over the picture: the warped picture at `x` shows the
//! picture below it at `u(x) = x + D(x)`, `D` in picture pixels. A [`Field`] keeps `D` at the
//! corners of square cells of [`CELL`] picture pixels, as the `rg16f` sets of the pixel store
//! keep it, and is read bilinearly between them; a freeze mask has the same corners.
//!
//! - [`falloff`]: `w(ρ) = (1 − ρ²)²`, the falloff of every brush and kernel, and smooth steps.
//! - [`brush`]: the dabs of the liquify tools: forward, reconstruct, smooth, twirl either way,
//!   pucker, bloat, push left, and freeze and thaw on the freeze mask.
//! - [`jacobian`]: the determinant of the Jacobian of a warp on its cells, and a dab's change
//!   scaled down until it stays above a least one.
//! - [`sample`]: a picture drawn through a field, bicubic, at a level of the pyramid, the field
//!   scaled by the opacity and the mask of its layer.
//! - [`reshape`]: the fields of the automatic reshaping (eyes, face, chin, body) made from the
//!   points of an analysis, its protection of the background, and the rows of the longer legs.
//! - [`lines`]: the straight lines of a grey picture (Sobel, a Hough transform, segments), for
//!   the reshapers and for Upright.
//!
//! Nothing here reads a file, a set or a model: the server reads them and hands planes in.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::float_cmp,
    reason = "the numerical code counts samples and pixels in floats and back, names the two \
              axes and the corners of a cell alike but for which they are of, and tells values \
              that floats hold exactly to the bit"
)]

pub use columbina_pixels::Plane;

pub mod brush;
pub mod falloff;
mod field;
pub mod jacobian;
pub mod lines;
pub mod reshape;
pub mod sample;

pub use field::{samples, Field, Window};

/// The picture pixels of a cell of every field and freeze mask, each way (`FIELD_CELL` of the
/// model): their samples are on the corners of the cells.
pub const CELL: u32 = 4;

/// The least determinant of the Jacobian of a warp that a dab or a reshaper leaves (§10, §13.3).
pub const LEAST: f64 = 0.3;

#[cfg(test)]
mod tests;
