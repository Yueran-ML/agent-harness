// The lens corrections of a photo on the card (`lens.rs`): each pixel of a part of the corrected
// picture read from a window of a level of the picture taken, where
// `clavilux_media::lens::Correction::lookup` says that its red, green and blue come from, times
// their gains. It is that function, step for step, in floats of 32 bits; the tests of `lens.rs`
// hold it to it.

struct Lens {
    // The picture at its own size: its width, its height, half its shorter side, half its
    // diagonal.
    size: vec4<f32>,
    // How many pixels of the picture at its own size a pixel of the level is, across and down;
    // and where the window read begins in the level.
    scale: vec4<f32>,
    // Where the part drawn begins in the level; the size of the level.
    part: vec4<f32>,
    // The rows of the inverse of the Transform's homography.
    inverse0: vec4<f32>,
    inverse1: vec4<f32>,
    inverse2: vec4<f32>,
    // The amounts of distortion, TCA and vignetting, and of one's own distortion.
    amounts: vec4<f32>,
    // One's own vignetting; whether there is a Transform (1) or not (0); the scales of the
    // radius of the profile's distortion and of its vignetting.
    flags: vec4<f32>,
    // The profile's distortion: its model (0 none, 1 poly3, 2 poly5, 3 ptlens) and its terms.
    distortion: vec4<f32>,
    // The profile's TCA: its model (0 none, 1 linear, 2 poly3) and the terms v, c, b of red;
    // then those of blue.
    tca_red: vec4<f32>,
    tca_blue: vec4<f32>,
    // The vignetting: its model (0 none, 1 the profile's pa, 2 the DNG's) and k1..k3 of pa, or
    // k0..k2 of the DNG's; then k3, k4 of the DNG's and its centre.
    vignetting: vec4<f32>,
    vignetting_dng: vec4<f32>,
    // The DNG's warp: whether there is one (1), how many planes, its centre; then of each of
    // three planes its radial terms and its tangential.
    warp: vec4<f32>,
    planes: array<vec4<f32>, 6>,
};

@group(0) @binding(0) var<uniform> lens: Lens;
@group(0) @binding(1) var picture: texture_2d<f32>;

// One's own distortion of 1, and the least falloff of a profile's vignetting, as `lens.rs` of
// the media crate has them.
const MANUAL_DISTORTION: f32 = 0.1;
const LEAST_FALLOFF: f32 = 0.05;

@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle over the whole target.
    let x = f32(i32(index & 1u) * 4 - 1);
    let y = f32(i32(index >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn distortion_factor(r: f32) -> f32 {
    let model = lens.distortion.x;
    let r2 = r * r;
    if (model == 1.0) {
        let k1 = lens.distortion.y;
        return 1.0 - k1 + k1 * r2;
    }
    if (model == 2.0) {
        return 1.0 + lens.distortion.y * r2 + lens.distortion.z * r2 * r2;
    }
    if (model == 3.0) {
        let a = lens.distortion.y;
        let b = lens.distortion.z;
        let c = lens.distortion.w;
        return a * r2 * r + b * r2 + c * r + 1.0 - a - b - c;
    }
    return 1.0;
}

// Of red (`terms` of red) or blue.
fn tca_factor(terms: vec3<f32>, r: f32) -> f32 {
    if (lens.tca_red.x == 1.0) {
        return terms.x;
    }
    return terms.z * r * r + terms.y * r + terms.x;
}

// Where the point `at` of the corrected picture comes from of a plane of the DNG's warp.
fn warp_source(plane: i32, at: vec2<f32>) -> vec2<f32> {
    let size = lens.size.xy;
    let centre = lens.warp.zw * size;
    let far = max(length(max(centre, size - centre)), 1.0);
    let d = (at - centre) / far;
    let r2 = dot(d, d);
    let k = lens.planes[plane * 2];
    let t = lens.planes[plane * 2 + 1];
    let f = k.x + r2 * (k.y + r2 * (k.z + r2 * k.w));
    let tx = t.x * 2.0 * d.x * d.y + t.y * (r2 + 2.0 * d.x * d.x);
    let ty = t.y * 2.0 * d.x * d.y + t.x * (r2 + 2.0 * d.y * d.y);
    return centre + far * (f * d + vec2<f32>(tx, ty));
}

fn gain_at(source: vec2<f32>) -> f32 {
    let middle = lens.size.xy * 0.5;
    let radius = length(source - middle) / lens.size.w;
    var gain = 1.0;
    let model = lens.vignetting.x;
    let amount = lens.amounts.z;
    if (amount != 0.0) {
        if (model == 1.0) {
            let r = radius * lens.flags.w;
            let r2 = r * r;
            let k = lens.vignetting.yzw;
            let falloff = 1.0 + k.x * r2 + k.y * r2 * r2 + k.z * r2 * r2 * r2;
            gain = gain / max(1.0 + amount * (falloff - 1.0), LEAST_FALLOFF);
        } else if (model == 2.0) {
            let size = lens.size.xy;
            let centre = lens.vignetting_dng.zw * size;
            let far = max(length(max(centre, size - centre)), 1.0);
            let d = (source - centre) / far;
            let r2 = dot(d, d);
            let k = lens.vignetting.yzw;
            let fix = 1.0 + r2 * (k.x + r2 * (k.y + r2 * (k.z + r2 * (lens.vignetting_dng.x + r2 * lens.vignetting_dng.y))));
            gain = gain * (1.0 + amount * (fix - 1.0));
        }
    }
    let manual = lens.flags.x;
    if (manual != 0.0) {
        gain = gain * max(1.0 + manual * radius * radius, 0.0);
    }
    return gain;
}

// The value of a channel of the level at `at` (in its pixels, their centres at n + 0.5), read
// from the window by the two by two pixels about it; -1 in `w` where it is outside the level.
fn read_level(at: vec2<f32>) -> vec4<f32> {
    let level = lens.part.zw;
    let p = at - vec2<f32>(0.5, 0.5);
    if (p.x < -0.5 || p.y < -0.5 || p.x > level.x - 0.5 || p.y > level.y - 0.5) {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }
    let base = floor(p);
    let t = p - base;
    let dimensions = vec2<f32>(textureDimensions(picture));
    let origin = lens.scale.zw;
    let first = texel_at(base, level, origin, dimensions);
    let right = texel_at(base + vec2<f32>(1.0, 0.0), level, origin, dimensions);
    let below = texel_at(base + vec2<f32>(0.0, 1.0), level, origin, dimensions);
    let both = texel_at(base + vec2<f32>(1.0, 1.0), level, origin, dimensions);
    let top = first * (1.0 - t.x) + right * t.x;
    let bottom = below * (1.0 - t.x) + both * t.x;
    return top * (1.0 - t.y) + bottom * t.y;
}

// The pixel of the level at `at`, held within the level and then within the window.
fn texel_at(at: vec2<f32>, level: vec2<f32>, origin: vec2<f32>, dimensions: vec2<f32>) -> vec4<f32> {
    let held = clamp(at, vec2<f32>(0.0), level - vec2<f32>(1.0)) - origin;
    let inside = clamp(held, vec2<f32>(0.0), dimensions - vec2<f32>(1.0));
    return textureLoad(picture, vec2<i32>(inside), 0);
}

@fragment
fn fs_lens(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    // The centre of the pixel of the level, then of the picture at its own size.
    let centre = lens.part.xy + position.xy;
    let scale = lens.scale.xy;
    let point = centre * scale;
    let half = lens.size.z;
    let middle = lens.size.xy * 0.5;
    var n = (point - middle) / half;
    if (lens.flags.y == 1.0) {
        let h = vec3<f32>(n, 1.0);
        let depth = dot(lens.inverse2.xyz, h);
        if (depth <= 1e-6) {
            return vec4<f32>(0.0);
        }
        n = vec2<f32>(dot(lens.inverse0.xyz, h), dot(lens.inverse1.xyz, h)) / depth;
    }
    let manual = lens.amounts.w;
    if (manual != 0.0) {
        if (3.0 * MANUAL_DISTORTION * manual * dot(n, n) >= 1.0) {
            return vec4<f32>(0.0);
        }
        n = n * (1.0 - MANUAL_DISTORTION * manual * dot(n, n));
    }
    let distortion = lens.amounts.x;
    let tca = lens.amounts.y;
    if (lens.distortion.x != 0.0 && distortion != 0.0) {
        n = n * (1.0 + distortion * (distortion_factor(length(n) * lens.flags.z) - 1.0));
    }
    let green = n * half + middle;
    var red = green;
    var blue = green;
    if (lens.tca_red.x != 0.0 && tca != 0.0) {
        let r = length(n) * lens.flags.z;
        red = n * (1.0 + tca * (tca_factor(lens.tca_red.yzw, r) - 1.0)) * half + middle;
        blue = n * (1.0 + tca * (tca_factor(lens.tca_blue.xyz, r) - 1.0)) * half + middle;
    }
    var green_at = green;
    if (lens.warp.x == 1.0 && lens.distortion.x == 0.0 && (distortion != 0.0 || tca != 0.0)) {
        var planes = array<i32, 3>(0, 1, 2);
        if (tca == 0.0) {
            planes = array<i32, 3>(1, 1, 1);
        }
        let count = i32(lens.warp.y);
        let r = warp_source(min(planes[0], count - 1), green);
        let g = warp_source(min(planes[1], count - 1), green);
        let b = warp_source(min(planes[2], count - 1), green);
        green_at = green + distortion * (g - green);
        red = green_at + tca * (r - g);
        blue = green_at + tca * (b - g);
    }
    let alpha = read_level(green_at / scale);
    if (alpha.w < 0.0) {
        return vec4<f32>(0.0);
    }
    let r = read_level(red / scale);
    let b = read_level(blue / scale);
    let red_value = select(r.x * gain_at(red), alpha.x * gain_at(green_at), r.w < 0.0);
    let blue_value = select(b.z * gain_at(blue), alpha.z * gain_at(green_at), b.w < 0.0);
    return vec4<f32>(red_value, alpha.y * gain_at(green_at), blue_value, alpha.w);
}
