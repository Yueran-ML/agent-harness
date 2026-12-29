//! The two colours that each site of a mosaic lacks, made in one of three ways. Each takes a
//! balanced plane ([`crate::develop::balanced`]) and gives the colours of the camera, a pixel
//! of three.
//!
//! - [`superpixel`]: a pixel of each period of the pattern, at half the size. Nothing is
//!   interpolated, so that there is no false colour; it is what a timeline plays at half size.
//! - [`directional`]: green along the direction that it changes least in, after Hamilton and
//!   Adams, and red and blue by their differences from green. The whole size, while a timeline
//!   plays.
//! - [`menon`]: the demosaicing of Menon, Andriani and Calvagno (2007), for what is rendered
//!   and for photographs.
//!
//! Behind the six by six pattern of X-Trans, two ways of the engine's own ([`xtrans`]'s
//! module): [`cells`], a pixel of each three by three sites, at a third of the size, in place
//! of the superpixels; and [`xtrans`], green weighed over four directions and red and blue by
//! their differences from it, at the whole size, in place of the other two.
//!
//! The filter of five by five of Malvar, He and Cutler is not among them: its patent
//! (US 7502505) runs until 2027.

mod directional;
mod menon;
mod superpixel;
mod xtrans;

pub use directional::directional;
pub use menon::menon;
pub use superpixel::superpixel;
pub use xtrans::{cells, xtrans};

/// Independent rows of an immutable input. Limit workers because several
/// readers can develop stills concurrently during a batch export.
fn bands<T: Default + Clone + Send>(
    width: usize,
    height: usize,
    make: impl Fn(usize, usize) -> T + Sync,
) -> Vec<T> {
    let mut output = vec![T::default(); width * height];
    if output.is_empty() {
        return output;
    }
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(8)
        .min(output.len().div_ceil(262_144));
    let rows = height.div_ceil(threads);
    let fill = |first: usize, band: &mut [T]| {
        for (row, line) in band.chunks_exact_mut(width).enumerate() {
            for (column, slot) in line.iter_mut().enumerate() {
                *slot = make(column, first + row);
            }
        }
    };
    if threads == 1 {
        fill(0, &mut output);
    } else {
        std::thread::scope(|scope| {
            for (index, band) in output.chunks_mut(rows * width).enumerate() {
                let fill = &fill;
                scope.spawn(move || fill(index * rows, band));
            }
        });
    }
    output
}
