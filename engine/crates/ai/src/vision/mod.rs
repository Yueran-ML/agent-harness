//! The algorithms of pictures that are not models (§13, §14 and §16 of the video AI spec): the
//! tracks of faces and the people of them, Smart Reframe, `SmartSwitch`, classic scene cuts, the
//! refinement of mattes, the completion of holes by optical flow, and the regions of faces. Each
//! module is written whole by the work package that its own text names.

pub mod faces;
pub mod flow;
pub mod mask;
pub mod mesh;
pub mod reframe;
pub mod scenes;
pub mod switch;
