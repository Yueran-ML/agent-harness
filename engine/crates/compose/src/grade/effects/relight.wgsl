// The functions of the code of Relight (`effects/relight.rs`, video spec §14.4), named
// `relight_…`. The light of a pixel is made of its normal (read of the plane of normals, n × 0.5 +
// 0.5, its alpha 1 where the picture is and 0 in its blanking) and, of a point source or a
// spotlight, of its depth (read of the plane of depth, 1 near and 0 far), as `relight::light`
// makes it on the processor.
//
// The axes: x to the right across the picture, y up, z towards the viewer, each in widths of the
// picture; the nearest surface lies at z = 0 and the farthest `surface.y` behind it.

// The normal of a texel of the plane of normals: unit, facing the viewer where it says none.
fn relight_normal(texel: vec4<f32>) -> vec3<f32> {
    let n = texel.xyz * 2.0 - vec3<f32>(1.0);
    let size = length(n);
    if (size < 1e-4) {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    return n / size;
}

// Where the pixel at `at` (shares of the picture, down from the top) of depth `depth` lies,
// `aspect` the picture's height over its width and `extent` how far the farthest surface lies
// behind the nearest.
fn relight_place(at: vec2<f32>, depth: f32, aspect: f32, extent: f32) -> vec3<f32> {
    return vec3<f32>(at.x, -at.y * aspect, (depth - 1.0) * extent);
}

// `x` raised to `e`; 0 where `x` is 0 or below.
fn relight_power(x: f32, e: f32) -> f32 {
    if (x <= 0.0) {
        return 0.0;
    }
    return pow(x, e);
}

// The light at the pixel at `at`, from 0 to 1, of a picture of `size` (in pixels of any scale):
// Lambert's diffuse term, wrapped by Shadow Softness and bent by Diffuse Softness, with
// Blinn-Phong's highlight of Glossiness and Specularity, of a light from a direction (`kind.x`
// 0, `light.xyz` the way to it), from a point (1, `light` its place: across and down in shares,
// before the picture in widths) or from a spotlight (2, also `spot`: its target in shares and the
// cosines of its cone's edge and of where its edge softens); a point's and a spot's dimmed by
// how far they are, the spot's held to its cone; its brightnesses, its contrast about a half, and
// its alpha. `params` of the code, in order: `kind`, `light`, `spot`, `diffuse` (brightness, the
// power of softness, falloff, the light's brightness), `shading` (the distance of reach,
// contrast, glossiness, the power of specularity) and `surface` (shadow softness, depth's
// extent). `depth` and `aim` are the depths at the pixel and at the spot's target (any of a
// directional light).
fn relight_light(texel: vec4<f32>, depth: f32, aim: f32, at: vec2<f32>, size: vec2<f32>,
                 kind: vec4<f32>, light: vec4<f32>, spot: vec4<f32>, diffuse: vec4<f32>,
                 shading: vec4<f32>, surface: vec4<f32>) -> f32 {
    let n = relight_normal(texel);
    let aspect = size.y / max(size.x, 1.0);
    var towards = light.xyz;
    var reached = 1.0;
    if (kind.x > 0.5) {
        let place = relight_place(at, depth, aspect, surface.y);
        let source = vec3<f32>(light.x, -light.y * aspect, light.z);
        let path = source - place;
        let apart = max(length(path), 1e-4);
        towards = path / apart;
        let scaled = apart / max(shading.x, 1e-4);
        reached = 1.0 / (1.0 + diffuse.z * scaled * scaled);
        if (kind.x > 1.5) {
            let aimed = relight_place(spot.xy, aim, aspect, surface.y);
            let beam = aimed - source;
            let axis = beam / max(length(beam), 1e-4);
            let along = dot(-towards, axis);
            let edge = clamp((along - spot.z) / max(spot.w - spot.z, 1e-4), 0.0, 1.0);
            reached = reached * edge * edge * (3.0 - 2.0 * edge);
        }
    }
    let facing = dot(n, towards);
    let wrapped = clamp((facing + surface.x) / (1.0 + surface.x), 0.0, 1.0);
    let lambert = relight_power(wrapped, diffuse.y) * diffuse.x;
    let halfway = towards + vec3<f32>(0.0, 0.0, 1.0);
    let halfway_size = length(halfway);
    var glint = 0.0;
    if (facing > 0.0 && halfway_size > 1e-4) {
        glint = relight_power(dot(n, halfway / halfway_size), shading.w) * shading.z;
    }
    let lit = (lambert + glint) * reached * diffuse.w;
    let shaped = (lit - 0.5) * shading.y + 0.5;
    return clamp(shaped, 0.0, 1.0) * texel.a;
}
