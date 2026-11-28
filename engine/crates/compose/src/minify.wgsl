// Shared tent filter for decoded planes and premultiplied composition textures.
// Derivatives are taken by the caller before choosing a sampling path.
fn minified(shown: vec2<f32>, across: vec2<f32>, down: vec2<f32>, points: u32) -> vec4<f32> {
    var sum = vec4<f32>(0.0);
    var weights = 0.0;
    let count = f32(points);
    for (var i = 0u; i < points; i++) {
        let u = (f32(i) + 0.5) / count * 2.0 - 1.0;
        for (var j = 0u; j < points; j++) {
            let v = (f32(j) + 0.5) / count * 2.0 - 1.0;
            let weight = (1.0 - abs(u)) * (1.0 - abs(v));
            let at = clamp(shown + u * across + v * down, vec2<f32>(0.0), vec2<f32>(1.0));
            sum += sample_at(at) * weight;
            weights += weight;
        }
    }
    return sum / weights;
}
