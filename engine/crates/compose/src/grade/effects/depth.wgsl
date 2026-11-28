// The functions of the code of Depth Map (`effects/depth.rs`, video spec §14.3), named `depth_…`.
// A depth is read of its plane, 1 near and 0 far over the range of its frame; the map that the
// node shows and keys by is made of it here, as `depth::map` makes it on the processor.

// Adjust Map Levels: the depths from `far` to `near` made 0 to 1 and held there, then raised to
// 1 / `gamma`.
fn depth_levels(depth: f32, far: f32, near: f32, gamma: f32) -> f32 {
    let level = clamp((depth - far) / max(near - far, 1e-6), 0.0, 1.0);
    if (level <= 0.0) {
        return 0.0;
    }
    return pow(level, 1.0 / max(gamma, 1e-6));
}

// Isolate Specific Depth: 1 within `tolerance` of `aimed`, falling to 0 over `softness` beyond,
// by a smooth step.
fn depth_isolated(level: f32, aimed: f32, tolerance: f32, softness: f32) -> f32 {
    let away = abs(level - aimed);
    if (away <= tolerance) {
        return 1.0;
    }
    if (softness <= 0.0) {
        return 0.0;
    }
    let t = clamp((away - tolerance) / softness, 0.0, 1.0);
    return 1.0 - t * t * (3.0 - 2.0 * t);
}

// The map of a depth: its levels (`levels`: far, near, gamma, and 1 where it is inverted), the
// band of Isolate Specific Depth where `isolate.x` is 1 (its target, tolerance and softness
// after it), and inverted last.
fn depth_map(depth: f32, levels: vec4<f32>, isolate: vec4<f32>) -> f32 {
    var shown = depth_levels(depth, levels.x, levels.y, levels.z);
    if (isolate.x > 0.5) {
        shown = depth_isolated(shown, isolate.y, isolate.z, isolate.w);
    }
    if (levels.w > 0.5) {
        shown = 1.0 - shown;
    }
    return shown;
}
