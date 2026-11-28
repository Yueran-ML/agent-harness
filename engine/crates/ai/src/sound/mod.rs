//! The algorithms of sound that are not models (§13.5 and §15 of the video AI spec): beats found
//! by signal processing and made of Beat This's logits, dereverberation, the mix of stems, the
//! Dialogue Leveler and the Dialogue Matcher, and the search of the Music Editor. Each module is
//! written whole by the work package that its own text names.

pub mod beats;
pub mod leveler;
pub mod matcher;
pub mod mix;
pub mod music;
pub mod wpe;
