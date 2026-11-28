// The plane of Magic Mask (video spec §11.4), which V2-11 adds to this file of V1-10 (this base
// has no video wave, so the file holds only it here: at the merge it goes after V1-10's
// functions) and V3-07 rewrites whole. Until then a node's Magic Mask has no plane, and keys
// nothing.

/// The plane of `mask`, the Magic Mask of the node that `ask` names, at the source frame that
/// it asks for: the matte of its objects (video spec §14.1). `Off` until V3-07 makes it.
#[must_use]
pub fn plane(
    _hooks: &crate::video_ai::Hooks,
    _ask: &crate::video_ai::planes::PlaneAsk<'_>,
    _mask: &columbina_model::grade::ai::MagicMask,
) -> crate::video_ai::draw::Found<std::sync::Arc<columbina_compose::plane::Plane>> {
    crate::video_ai::draw::Found::Off
}
