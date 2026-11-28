// The planes of Face Refinement (video spec §11.4), which V2-11 adds to this file of V1-10 (this
// base has no video wave, so the file holds only them here: at the merge they go after V1-10's
// functions) and V4-03 rewrites whole. Until then a node's Face Refinement has no plane, and does
// nothing.

/// The regions (`ask.kind` `FaceRegions`) or the details (`FaceDetail`) of the face that `face`
/// chose, at the source frame that `ask` asks for (video spec §16.2). `Off` until V4-03 makes
/// them.
#[must_use]
pub fn plane(
    _hooks: &crate::video_ai::Hooks,
    _ask: &crate::video_ai::planes::PlaneAsk<'_>,
    _face: &columbina_model::grade::ai::FaceRefinement,
) -> crate::video_ai::draw::Found<std::sync::Arc<columbina_compose::plane::Plane>> {
    crate::video_ai::draw::Found::Off
}
