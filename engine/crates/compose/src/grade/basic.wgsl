// The node of the Photo tab of a photo (`grade/basic.rs` says what each step is and why), as
// `basic.rs` does it on the processor, line for line: its block at `at` (`basic.rs`, `BLOCK`),
// and its neighbourhoods about the pixel. It reads `grade_luma`, `grade_sat` and
// `grade_s_contrast` of the maths of the nodes (`corrector.wgsl`), which every grade has.

// Which steps are on (`basic.rs`, `FEATURES`).
fn photo_features(at: u32) -> u32 {
    return u32(param(at).x);
}

fn photo_least(x: vec3<f32>) -> f32 {
    return min(x.r, min(x.g, x.b));
}

// Temperature, Tint and Exposure.
fn photo_lit(x: vec3<f32>, at: u32) -> vec3<f32> {
    if ((photo_features(at) & 1u) == 0u) {
        return x;
    }
    let g = param(at + 1u);
    return vec3<f32>(x.r * g.x, x.g * g.y, x.b * g.z);
}

// Dehaze, `haze` the neighbourhood of the haze about the pixel.
fn photo_dehazed(x: vec3<f32>, at: u32, haze: f32) -> vec3<f32> {
    if ((photo_features(at) & 2u) == 0u) {
        return x;
    }
    let shape = param(at + 2u);
    let colour = param(at + 6u);
    let air = colour.z;
    if (shape.z > 0.0) {
        let dark = clamp(min(haze, photo_least(x)), 0.0, 1.0);
        let t = max(1.0 - shape.z * dark / air, colour.w);
        return vec3<f32>(air + (x.r - air) / t, air + (x.g - air) / t, air + (x.b - air) / t);
    }
    return vec3<f32>(x.r + (air - x.r) * shape.w, x.g + (air - x.g) * shape.w, x.b + (air - x.b) * shape.w);
}

// Contrast.
fn photo_contrasted(x: vec3<f32>, at: u32) -> vec3<f32> {
    if ((photo_features(at) & 4u) == 0u) {
        return x;
    }
    let shape = param(at + 2u);
    return vec3<f32>(
        grade_s_contrast(x.r, shape.x, shape.y),
        grade_s_contrast(x.g, shape.x, shape.y),
        grade_s_contrast(x.b, shape.x, shape.y),
    );
}

// Temperature, Tint and Exposure, Dehaze and Contrast.
fn photo_toned(x: vec3<f32>, at: u32, haze: f32) -> vec3<f32> {
    return photo_contrasted(photo_dehazed(photo_lit(x, at), at, haze), at);
}

// What the neighbourhood of the haze filters: the least of R, G and B, through Temperature,
// Tint and Exposure.
fn photo_haze_source(x: vec3<f32>, at: u32) -> vec3<f32> {
    return vec3<f32>(photo_least(photo_lit(x, at)), 0.0, 0.0);
}

// What the neighbourhoods of the tones, of clarity and of texture filter: the luma through
// Contrast less a half, and the square of that.
fn photo_luma_source(x: vec3<f32>, at: u32, haze: vec3<f32>) -> vec3<f32> {
    let y = grade_luma(photo_toned(x, at, haze.x)) - 0.5;
    return vec3<f32>(y, y * y, 0.0);
}

// Highlights or Shadows of a base `b`, `r` their reach.
fn photo_zone(b: f32, r: f32) -> f32 {
    if (b <= 0.0 || b >= r) {
        return 0.0;
    }
    let t = 1.0 - b / r;
    return b * t * t;
}

// Whites or Blacks of `t`, how far into its end a luma is.
fn photo_end(t: f32) -> f32 {
    if (t <= 0.0) {
        return 0.0;
    }
    if (t <= 1.0) {
        return t * t;
    }
    return 2.0 * t - 1.0;
}

// The node: `x0` its input, and its neighbourhoods about the pixel (those it does not read are
// left unread).
fn photo_basic(
    x0: vec3<f32>,
    at: u32,
    haze: vec3<f32>,
    tones: vec3<f32>,
    clear: vec3<f32>,
    fine: vec3<f32>,
    wide: vec3<f32>,
) -> vec3<f32> {
    let features = photo_features(at);
    var x = photo_toned(x0, at, haze.x);
    let y0 = grade_luma(x);
    var y = y0;
    let tone = param(at + 3u);
    let reach = param(at + 4u);
    let detail = param(at + 5u);
    if ((features & 8u) != 0u) {
        let mean = tones.x + 0.5;
        let spread = max(tones.y - tones.x * tones.x, 0.0);
        let a = spread / (spread + reach.w);
        let base = mean + a * (y0 - mean);
        y = y + tone.x * photo_zone(base, reach.x) + tone.y * photo_zone(1.0 - base, reach.x);
    }
    if ((features & 16u) != 0u) {
        let whites = photo_end((y - reach.y) / (1.0 - reach.y));
        let blacks = photo_end((reach.z - y) / reach.z);
        y = y + tone.z * whites + tone.w * blacks;
    }
    if ((features & 32u) != 0u) {
        let mean = clear.x + 0.5;
        let spread = max(clear.y - clear.x * clear.x, 0.0);
        let t = clamp(y0, 0.0, 1.0);
        let midtones = 4.0 * t * (1.0 - t);
        y = y + detail.x * midtones * (y0 - mean) * (detail.z / (spread + detail.z));
    }
    if ((features & 64u) != 0u) {
        y = y + detail.y * (fine.x - wide.x);
    }
    if ((features & 120u) != 0u) {
        let change = y - y0;
        x = vec3<f32>(x.r + change, x.g + change, x.b + change);
    }
    let colour = param(at + 6u);
    if ((features & 128u) != 0u) {
        let grey = grade_luma(x);
        let k = colour.x * (1.0 - grade_sat(x));
        x = vec3<f32>(x.r + (x.r - grey) * k, x.g + (x.g - grey) * k, x.b + (x.b - grey) * k);
    }
    if ((features & 256u) != 0u) {
        let grey = grade_luma(x);
        let k = colour.y - 1.0;
        x = vec3<f32>(x.r + (x.r - grey) * k, x.g + (x.g - grey) * k, x.b + (x.b - grey) * k);
    }
    return x;
}
