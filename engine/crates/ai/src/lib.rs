//! The algorithms of the video AI features that are not models (§3.12 of the video AI spec,
//! D24): what is made of what the models found, and what needs no model at all, each a pure
//! function of numbers and of the project's types, deterministic, and tested alone, without the
//! server or a runtime of models.
//!
//! - [`cluster`]: average-link agglomerative clustering of vectors by their cosine (voices and
//!   faces into speakers and people), centroids, the cosine.
//! - [`filter`]: the One Euro filter, forward and of zero phase, exponential and median
//!   smoothing (paths of Smart Reframe, tracks of faces).
//! - [`ranges`]: sets of whole numbers kept as their inclusive runs (what a series holds, what a
//!   job has done).
//! - [`speech`]: transcripts assembled, subtitles broken and read, the matching of
//!   `IntelliScript`, the cuts of text-based editing, silence and checkerboard plans.
//! - [`vision`]: tracks of faces, Smart Reframe, `SmartSwitch`, classic scene cuts, the
//!   refinement of mattes, the completion of holes by flow, regions of faces.
//! - [`sound`]: beats by signal processing, dereverberation, the mix of stems, the Dialogue
//!   Leveler and Matcher, the Music Editor's search.
//!
//! Nothing here reads a file, starts a thread, runs a model or looks at a clock.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::float_cmp,
    reason = "the numerical code counts samples, frames and items in floats and back, names \
              the quantities of its formulas by their letters and alike but for which they \
              are of, and tells values that floats hold exactly to the bit"
)]

pub mod cluster;
pub mod filter;
pub mod ranges;
pub mod sound;
pub mod speech;
pub mod vision;
