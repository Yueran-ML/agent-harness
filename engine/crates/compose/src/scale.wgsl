// The canvas of an export made the size of its file (`compose.rs`, `Target::export_scaled`): a
// part of the canvas (`source`, in pixels of the canvas) drawn over a part of the picture of the
// file (`place`, in pixels of that picture), and nothing beside it: black, or nothing at all where
// the picture has alpha. The three ways to scale are three choices of the two parts: the whole
// canvas over the largest part of the picture of its shape (fit: bars beside it), the largest
// part of the canvas of the shape of the picture over the whole picture (fill: its sides cut
// away), or the whole over the whole (stretch).
//
// A pixel of the picture is the mean of what it covers of the canvas: where the canvas is made
// smaller, of as many samples across and down as it covers pixels (eight at the most), each read
// between the four pixels about it; where it is made larger, of the one sample between the four
// pixels about its place. The colours are weighed by their alpha, which a canvas that keeps its
// alpha holds apart from them (`straight.wgsl`); a canvas without alpha is opaque.

struct Scale {
    // The part of the canvas that is shown: its left, top, right and bottom, in its pixels.
    source: vec4<f32>,
    // Where it lies in the picture: its left, top, right and bottom, in pixels of the picture.
    place: vec4<f32>,
    // 1 where the picture has alpha (nothing beside the part), 0 where it has none (black).
    alpha: f32,
    pad0: f32,
    pad1: f32,
    pad2: f32,
};

@group(0) @binding(0) var canvas: texture_2d<f32>;
@group(0) @binding(1) var canvas_sampler: sampler;
@group(0) @binding(2) var<uniform> params: Scale;

// One triangle that covers the target.
@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let beside = vec4<f32>(0.0, 0.0, 0.0, 1.0 - params.alpha);
    let size = params.place.zw - params.place.xy;
    // How much of the pixel the part covers: all of it, but at an edge of the part that falls
    // within a pixel.
    let low = max(position.xy - vec2<f32>(0.5), params.place.xy);
    let high = min(position.xy + vec2<f32>(0.5), params.place.zw);
    let covered = max(high - low, vec2<f32>(0.0));
    let cover = covered.x * covered.y;
    if cover <= 0.0 || size.x <= 0.0 || size.y <= 0.0 {
        return beside;
    }
    // The pixels of the canvas to a pixel of the picture, across and down.
    let ratio = (params.source.zw - params.source.xy) / size;
    let taps = clamp(vec2<i32>(ceil(ratio)), vec2<i32>(1), vec2<i32>(8));
    let extent = vec2<f32>(textureDimensions(canvas));
    // The corner of the pixel on the canvas.
    let corner = params.source.xy + (position.xy - vec2<f32>(0.5) - params.place.xy) * ratio;
    var colour = vec3<f32>(0.0);
    var alpha = 0.0;
    for (var j = 0; j < taps.y; j++) {
        for (var i = 0; i < taps.x; i++) {
            let within = (vec2<f32>(f32(i), f32(j)) + vec2<f32>(0.5)) / vec2<f32>(taps);
            // Kept within the part, so that what is cut away is not read at its edge.
            let at = clamp(
                corner + within * ratio,
                params.source.xy + vec2<f32>(0.5),
                params.source.zw - vec2<f32>(0.5),
            );
            let texel = textureSampleLevel(canvas, canvas_sampler, at / extent, 0.0);
            let a = clamp(texel.a, 0.0, 1.0);
            colour += texel.rgb * a;
            alpha += a;
        }
    }
    let count = f32(taps.x * taps.y);
    var shown = vec4<f32>(0.0);
    if alpha > 0.0 {
        shown = vec4<f32>(colour / alpha, alpha / count);
    }
    if params.alpha > 0.5 {
        // Nothing beside the part: its alpha falls off over the pixel of its edge.
        return vec4<f32>(shown.rgb, shown.a * cover);
    }
    // Black beside the part.
    return vec4<f32>(shown.rgb * shown.a * cover, 1.0);
}
