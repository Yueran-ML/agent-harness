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
//! The filter of five by five of Malvar, He and Cutler is not among them: its patent
//! (US 7502505) runs until 2027.

mod directional;
mod menon;
mod superpixel;

pub use directional::directional;
pub use menon::menon;
pub use superpixel::superpixel;
