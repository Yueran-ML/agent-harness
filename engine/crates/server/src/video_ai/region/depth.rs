// The planes of Depth Map and Relight (video spec §11.4), which V2-11 adds to this file of V1-10
// (this base has no video wave, so the file holds only them here: at the merge they go after
// V1-10's functions) and V3-09 rewrites whole. Until then a node's Depth Map or Relight has no
// plane, and does nothing.

/// The depth of the picture at the source frame that `ask` asks for, of `quality`: the plane of
/// Depth Map, and of Relight for the distance of its point and spot lights (video spec §14.3).
/// `Off` until V3-09 makes it.
#[must_use]
pub fn depth_plane(
    _hooks: &crate::video_ai::Hooks,
    _ask: &crate::video_ai::planes::PlaneAsk<'_>,
    _quality: columbina_model::grade::ai::Quality,
) -> crate::video_ai::draw::Found<std::sync::Arc<columbina_compose::plane::Plane>> {
    crate::video_ai::draw::Found::Off
}

/// The normals of the surfaces of the picture at the source frame that `ask` asks for, as
/// `relight` makes them: the plane of Relight (video spec §14.4). `Off` until V3-09 makes it.
#[must_use]
pub fn normals_plane(
    _hooks: &crate::video_ai::Hooks,
    _ask: &crate::video_ai::planes::PlaneAsk<'_>,
    _relight: &columbina_model::grade::ai::Relight,
) -> crate::video_ai::draw::Found<std::sync::Arc<columbina_compose::plane::Plane>> {
    crate::video_ai::draw::Found::Off
}
