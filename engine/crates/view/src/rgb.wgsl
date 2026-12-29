// The compositor has already produced gamma-encoded Rec.709 RGB. Present it unchanged.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;
@group(0) @binding(2) var<uniform> dest: vec4<f32>;

struct Vertex { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }

@vertex fn vs(@builtin(vertex_index) index: u32) -> Vertex {
    let positions = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    let p = positions[index];
    return Vertex(vec4(p, 0.0, 1.0), vec2((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5));
}

fn sample_at(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(picture, filtering, uv, 0.0);
}

fn rgb_at(uv: vec2<f32>) -> vec4<f32> {
    let stride = vec2<f32>(1.0) / max(dest.zw, vec2<f32>(1.0));
    let span = vec2<f32>(textureDimensions(picture, 0)) * stride;
    let factor = max(span.x, span.y);
    if factor > 1.000001 {
        let points = u32(clamp(ceil(2.0 * factor), 2.0, 8.0));
        let filtered = minified(uv, vec2<f32>(stride.x, 0.0), vec2<f32>(0.0, stride.y), points);
        return vec4(filtered.rgb, 1.0);
    }
    return vec4(sample_at(uv).rgb, 1.0);
}

@fragment fn fs(vertex: Vertex) -> @location(0) vec4<f32> {
    return rgb_at(vertex.uv);
}

@fragment fn fs_viewport(vertex: Vertex) -> @location(0) vec4<f32> {
    let relative = vertex.position.xy - dest.xy;
    if any(relative < vec2(0.0)) || any(relative >= dest.zw) {
        return vec4(0.0, 0.0, 0.0, 1.0);
    }
    let uv = relative / dest.zw;
    return rgb_at(uv);
}
