// The functions of the code of Object Removal (`effects/removal.rs`, video spec §16.1), named
// `removal_…`. Its plane is over the whole upright picture of the clip's source: alpha 1 within the
// hole (the fill, or grey where nothing was found), 0 about it as far as the fill's patch reaches
// (the picture that the fill was made of), and -1 beyond (nothing).

// How much of a pixel lies about the hole, of the alpha of the plane there: all of it where the
// alpha is 0, none within the hole or beyond what the plane holds, and between them where the
// alpha is read between texels.
fn removal_about(alpha: f32) -> f32 {
    return clamp(1.0 - abs(alpha), 0.0, 1.0);
}

// How much of a pixel is of the hole, of the alpha of the plane there.
fn removal_hole(alpha: f32) -> f32 {
    return clamp(alpha, 0.0, 1.0);
}

// The shift of the fill of Adaptive: the mean difference about the hole between what comes into
// the node and the picture that the fill was made of, as the quotient of the two neighbourhoods
// of the code (that difference weighed by `removal_about`, and that weight, each the mean over
// the picture); none where too little lies about the hole to tell.
fn removal_shift(difference: vec3<f32>, weight: vec3<f32>) -> vec3<f32> {
    if (weight.x <= 1e-6) {
        return vec3<f32>(0.0);
    }
    return difference / weight.x;
}

// What Show Mask shows of a pixel: what comes into the node, tinted half red as much as it is of
// the hole.
fn removal_shown(rgb: vec3<f32>, hole: f32) -> vec3<f32> {
    return mix(rgb, vec3<f32>(1.0, 0.0, 0.0), 0.5 * hole);
}
