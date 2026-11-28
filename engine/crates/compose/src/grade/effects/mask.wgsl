// The functions of the code of Magic Mask (`effects/mask.rs`), named `mask_…`.

// The key of the matte `matte` of a node at a pixel, from 0 to 1: the matte, or what it leaves
// out where `invert` (the parameter of Invert) is above a half.
fn mask_key(matte: f32, invert: f32) -> f32 {
    let held = clamp(matte, 0.0, 1.0);
    return select(held, 1.0 - held, invert > 0.5);
}
