// The plane of Object Removal (video spec §11.4), which V2-11 adds to this file of V1-10 (this
// base has no video wave, so the file holds only it here: at the merge it goes after V1-10's
// functions) and V4-01 rewrites whole. Until then a node's Object Removal has no plane, and does
// nothing.

/// The fill of the hole of `removal` at the source frame that `ask` asks for (video spec §16.1).
/// `Off` until V4-01 makes it.
#[must_use]
pub fn plane(
    _hooks: &crate::video_ai::Hooks,
    _ask: &crate::video_ai::planes::PlaneAsk<'_>,
    _removal: &columbina_model::grade::ai::ObjectRemoval,
) -> crate::video_ai::draw::Found<std::sync::Arc<columbina_compose::plane::Plane>> {
    crate::video_ai::draw::Found::Off
}
