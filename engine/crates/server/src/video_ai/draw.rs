//! The seam through which every path that draws a clip draws what models make of its picture
//! (video spec §10.1, §10.6): the timeline monitor, an export, the render cache's renderer, the
//! probe and the comparisons, each with the hooks and the [`Wanted`] that its readers were given
//! (`play::sources::Sources::set_video`). Its types alone in wave 1: V2-09 adds `source`,
//! `models_make_source`, `models_grade` and `ahead`.

/// What a path that draws wants of what models make: a preview draws a stand-in where a result
/// is not cached yet (and asks the job that makes it as the engine's own), an export makes it
/// there and then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// The timeline monitor, the render cache's renderer unasked, the probe, the comparisons.
    Preview,
    /// An export, and the render cache's renderer where a client asked it to render.
    Export,
}

/// What a lookup of what a model makes found: the result, one that is not made yet (a preview
/// draws a stand-in, and the frame is provisional), or nothing there (no model is in force, or a
/// frame that a track did not reach).
#[allow(
    dead_code,
    reason = "made and read by the seam of models' pictures and the planes of grades, which V2-09 \
              and V2-11 write in wave 2"
)]
#[derive(Clone, Debug)]
pub enum Found<T> {
    Ready(T),
    Pending,
    Off,
}

/// What a layer of media shows: its source and how its colour is made, and whether that is a
/// stand-in for what a model makes, which makes the frame provisional (never written to the
/// render cache, and drawn again once the result is there).
#[allow(
    dead_code,
    reason = "made by the seam of models' pictures, which V2-09 writes in wave 2"
)]
pub struct Drawn {
    pub source: columbina_compose::Source,
    pub color: columbina_compose::LayerColor,
    pub stand_in: bool,
}
