// The canvas of an export that keeps its alpha (`compose.rs`), once its layers are on it: its
// colours, which the layers laid multiplied by their alpha, taken out of it (made straight), so
// that the stages of colour after it change the colours themselves and the picture is read back
// with its alpha apart, as a file with alpha keeps it. Where nothing lies there is nothing: no
// colour, and no alpha.

@group(0) @binding(0) var canvas: texture_2d<f32>;

// One triangle that covers the target.
@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = textureLoad(canvas, vec2<i32>(position.xy), 0);
    let alpha = clamp(texel.a, 0.0, 1.0);
    if alpha <= 0.0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(texel.rgb / alpha, alpha);
}
