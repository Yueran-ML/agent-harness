//! The regions of pictures (video spec §14, §16): Magic Mask and the parts of people, Depth Map
//! and Relight, Object Removal, Face Refinement, `IntelliTrack` and Audio Panning to Video. A parent
//! of the modules of later work packages, which holds their `pub mod` lines only.

pub mod depth;
pub mod face;
pub mod intellitrack;
pub mod magic_mask;
pub mod pan;
pub mod removal;
