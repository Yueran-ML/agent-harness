//! The developing of camera raw that the engine does itself: from the mosaic of a sensor (one
//! sample a site, behind a pattern of red, green and blue filters) to a picture of linear light
//! in the primaries of BT.2020, which is the space that photographs come into the engine in
//! (`columbina_media::photo::colour::WORKING`, here [`WORKING`]).
//!
//! Nothing here reads a file. A reader (of `ProRes` RAW through libav, of `CinemaDNG` and of
//! the raw files of photographs through `LibRaw`) gives a [`Mosaic`] and what its file says of
//! it (a [`Sensor`]); this crate makes the pixels. BRAW is not developed here: its plugin
//! gives pictures that its maker's library has developed.
//!
//! # The stages, in their order
//!
//! 1. [`develop::linear`]: each sample through the table of its file ([`Linearization`]), less
//!    the black of its site, over what is between that black and the white
//!    ([`SensorLevels`]); what is above the white is 1 (the sensor says no more there), what
//!    is below the black stays below 0 (it is noise about the black, whose mean is to stay
//!    0); and the area of the file cut out ([`Area`]), the pattern following where it starts.
//! 2. [`develop::balanced`]: each site times the gain of its colour (the white balance), and
//!    the highlights ([`Highlights`]): cut to where the first colour is full, so that what is
//!    burnt out is white and not magenta, or the full sites made up from those about them that
//!    are not.
//! 3. A [`Demosaic`]: the two colours that each site lacks, in one of three ways
//!    ([`demosaic::superpixel`], [`demosaic::directional`], [`demosaic::menon`]).
//! 4. [`Developed::transform`]: the matrix from the camera's colours, balanced, to [`WORKING`],
//!    with the exposure in it ([`CameraColour::to_working`], [`colour::scaled`]).
//!
//! [`develop()`] does the four in turn. It is the engine's reference of them: plain loops over
//! floats on the processor, which the thumbnails and the analyses that read pixels there are to
//! use, and which the shaders of the card are to be held to.
//!
//! [`card::Developer`] does the same on the graphics card, for the frames of a timeline: the
//! mosaic is uploaded as it is and developed there, into a texture of half floats.
//!
//! # At the edges
//!
//! Every stage that reads about a site reads beyond the edge as in a mirror laid on the outer
//! row or column, which is not itself repeated ([`mosaic::mirror`]: column −1 is column 1,
//! column `width` is column `width − 2`). A site so read is of the same colour as the site
//! that it stands for, since the two are an even number of columns apart. One sum is the
//! exception, as in the reference implementation that its numbers are to be compared with: see
//! [`demosaic::menon`]. The superpixels read nothing about them.
//!
//! # The three ways of [`Demosaic`], and the tiers of `columbina_media::raw::Tier`
//!
//! The codes of these two formats cannot be decoded at less than their size, so that a tier
//! of a clip is a way of developing it: `Half` is [`Demosaic::Superpixel`], `Quarter` and
//! `Eighth` are that, halved again ([`Developed::halved`]); `Full` is [`Demosaic::Directional`]
//! while a timeline plays and [`Demosaic::Menon`] for a render and for a photograph.
//!
//! # Behind X-Trans
//!
//! A mosaic behind the six by six pattern of Fujifilm's X-Trans sensors ([`Cfa::XTrans`]) goes
//! through the same stages, the black of a site still that of its place in a period of two by
//! two; its demosaic is one of two ways of the engine's own, on the processor and on the card
//! alike: [`Demosaic::Superpixel`] is a pixel of each three by three sites, at a third of the
//! size ([`demosaic::cells`]), and the other two are [`demosaic::xtrans`], at the whole size.
//! A site read beyond an edge, in the mirror, is of the colour of the site that is read, since
//! the mirror does not keep a period of six.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::float_cmp,
    reason = "the numerical code counts sites in floats and steps to either side of them, \
              names the planes of the three colours and the two directions alike but for \
              which they are of, and tells values that floats hold exactly to the bit"
)]

pub mod card;
pub mod colour;
pub mod demosaic;
pub mod develop;
pub mod mosaic;

pub use card::Developer;
pub use colour::{Calibration, CameraColour, Illuminant, Matrix, WORKING};
pub use develop::{develop, Demosaic, Develop, Highlights, Sensor};
pub use mosaic::{
    Area, Cfa, Channel, Developed, Linearization, Mosaic, Plane, RawError, SensorLevels, XTrans,
};
