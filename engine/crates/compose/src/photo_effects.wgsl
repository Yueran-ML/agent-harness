// The effects of a photo as operations of colour (`photo_effects.rs`, which does the same on the
// processor, line for line): Lightroom's Detail (sharpening, and the noise reduction of luma and
// of colour), done before the grade, and its Effects (post-crop vignetting and grain), done after
// it. Every name is of `photo_effects_` (`PHOTO_EFFECTS_` of a constant), so as not to meet those
// of the shader that the operations are put into, of a grade, or of another library; the shader
// gives `colour_window_at`, which the bodies of the operations read and pass in. Channels are
// written out one by one: the compiler of Direct3D 12 crashes on vectors indexed in loops.

// How many steps of half floats a difference of a pixel and what is about it leaves out either way.
const PHOTO_EFFECTS_STEPS: f32 = 3.0;
// The detail of luma from which sharpening takes a pixel for one at an edge, and wholly so.
const PHOTO_EFFECTS_HALO_LOW: f32 = 0.02;
const PHOTO_EFFECTS_HALO_HIGH: f32 = 0.1;
// The difference of luma about a pixel from which Color Detail takes it for one at an edge.
const PHOTO_EFFECTS_EDGE_LOW: f32 = 0.02;
const PHOTO_EFFECTS_EDGE_HIGH: f32 = 0.08;
// The value from which a darkening vignette keeps the highlights, by its Highlights.
const PHOTO_EFFECTS_HIGHLIGHT_KNEE: f32 = 0.5;
// The styles of a vignette, the first (highlight priority) being every other number.
const PHOTO_EFFECTS_COLOUR_PRIORITY: u32 = 1u;
const PHOTO_EFFECTS_PAINT_OVERLAY: u32 = 2u;

// 0 below `low`, 1 from `high` on, smoothly between; a step at `low` where `high` is not above it.
fn photo_effects_ramp(low: f32, high: f32, v: f32) -> f32 {
    if high <= low {
        return select(0.0, 1.0, v >= low);
    }
    return smoothstep(low, high, v);
}

// `v` kept in a half float, to the nearest, half way to the even one, within the range of half
// floats (`neighbourhood.rs`, `half`), as the textures of neighbourhoods keep it. Not
// `pack2x16float`, which a card may round towards 0 where the processor rounds to the nearest.
fn photo_effects_half(v: f32) -> f32 {
    let size = min(abs(v), 65504.0);
    var rounded = 0.0;
    if size < 6.1035156e-5 {
        // Below the least normal half float, its steps are of 2^-24.
        let steps = size * 16777216.0;
        var whole = floor(steps);
        let left = steps - whole;
        if left > 0.5 || (left == 0.5 && fract(whole * 0.5) != 0.0) {
            whole = whole + 1.0;
        }
        rounded = whole / 16777216.0;
    } else {
        // Ten bits of the fraction kept of 23.
        let bits = bitcast<u32>(size);
        let odd = (bits >> 13u) & 1u;
        rounded = bitcast<f32>((bits + 0x0fffu + odd) & 0xffffe000u);
    }
    return select(rounded, -rounded, v < 0.0);
}

// A colour kept in half floats, as the textures of neighbourhoods keep it.
fn photo_effects_halves(x: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(photo_effects_half(x.x), photo_effects_half(x.y), photo_effects_half(x.z));
}

// The step between half floats about a value whose size is `v`.
fn photo_effects_half_step(v: f32) -> f32 {
    return max(bitcast<f32>(bitcast<u32>(v) & 0x7f800000u) * 0.0009765625, 5.9604645e-8);
}

// `first` less `second`, less three steps of half floats either way: none where the two are what
// half floats and their filters made of one value (a flat field, a slow gradient).
fn photo_effects_difference(first: f32, second: f32) -> f32 {
    let d = first - second;
    let steps = PHOTO_EFFECTS_STEPS * photo_effects_half_step(max(abs(first), abs(second)));
    return d - clamp(d, -steps, steps);
}

// The luma of `x` kept in half floats, by `weights`.
fn photo_effects_held_luma(weights: vec4<f32>, x: vec3<f32>) -> f32 {
    return dot(weights.xyz, photo_effects_halves(x));
}

// What takes `x` to `other`, channel by channel, each kept in half floats, less three steps of
// half floats either way.
fn photo_effects_toward(x: vec3<f32>, other: vec3<f32>) -> vec3<f32> {
    let mine = photo_effects_halves(x);
    let theirs = photo_effects_halves(other);
    return vec3<f32>(
        photo_effects_difference(theirs.x, mine.x),
        photo_effects_difference(theirs.y, mine.y),
        photo_effects_difference(theirs.z, mine.z),
    );
}

// Sharpening (`photo_effects.rs`, `sharpen`): `near` the colour about `x` through a Gaussian of
// the radius; `shape` the amount, the most of it at an edge, and the band of masking; `weights`
// those of luma.
fn photo_effects_sharpen(x: vec3<f32>, near: vec3<f32>, shape: vec4<f32>, weights: vec4<f32>) -> vec3<f32> {
    let e = photo_effects_difference(
        photo_effects_held_luma(weights, x),
        photo_effects_held_luma(weights, near),
    );
    let size = abs(e);
    let edge = photo_effects_ramp(PHOTO_EFFECTS_HALO_LOW, PHOTO_EFFECTS_HALO_HIGH, size);
    let gain = shape.x - max(shape.x - shape.y, 0.0) * edge;
    let masked = photo_effects_ramp(shape.z, shape.w, size);
    return x + vec3<f32>(gain * masked * e);
}

// The noise reduction of luma (`photo_effects.rs`, `luminance_noise`): `fine` and `coarse` the
// colour about `x` through the fine and the coarse Gaussian; `shape` the threshold of coring and
// twice it, and how much of the coarser detail cored is given back.
fn photo_effects_luminance_noise(
    x: vec3<f32>,
    fine: vec3<f32>,
    coarse: vec3<f32>,
    shape: vec4<f32>,
    weights: vec4<f32>,
) -> vec3<f32> {
    let held = photo_effects_held_luma(weights, fine);
    let finest = photo_effects_difference(photo_effects_held_luma(weights, x), held);
    let middle = photo_effects_difference(held, photo_effects_held_luma(weights, coarse));
    let finest_kept = photo_effects_ramp(shape.x, shape.y, abs(finest));
    let middle_kept = photo_effects_ramp(shape.x, shape.y, abs(middle));
    let removed = (1.0 - finest_kept) * finest + (1.0 - shape.z) * (1.0 - middle_kept) * middle;
    return x - vec3<f32>(removed);
}

// The noise reduction of colour (`photo_effects.rs`, `colour_noise`): `near` and `wide` the colour
// about `x` through the Gaussian of Color and the wider one of Smoothness; `shape` how much of the
// colour is replaced, Color Detail and Smoothness.
fn photo_effects_colour_noise(
    x: vec3<f32>,
    near: vec3<f32>,
    wide: vec3<f32>,
    shape: vec4<f32>,
    weights: vec4<f32>,
) -> vec3<f32> {
    let to_near = photo_effects_toward(x, near);
    let to_wide = photo_effects_toward(x, wide);
    let edge = photo_effects_ramp(
        PHOTO_EFFECTS_EDGE_LOW,
        PHOTO_EFFECTS_EDGE_HIGH,
        abs(dot(weights.xyz, to_near)),
    );
    let toward = mix(to_near, to_wide, shape.z);
    let chromatic = toward - vec3<f32>(dot(weights.xyz, toward));
    return x + chromatic * (shape.x * (1.0 - shape.y * edge));
}

// Where the point at `at` of the upright picture (0 to 1 across and down) is on the crop, from -1
// at its left and top to 1 at its right and bottom: by the rows `across` and `down` of an affine.
fn photo_effects_crop(at: vec2<f32>, across: vec4<f32>, down: vec4<f32>) -> vec2<f32> {
    let place = vec3<f32>(at, 1.0);
    return vec2<f32>(dot(across.xyz, place), dot(down.xyz, place));
}

// `v` to the power `n`, 0 where it is not more than 0.
fn photo_effects_power(v: f32, n: f32) -> f32 {
    if v <= 0.0 {
        return 0.0;
    }
    return pow(v, n);
}

// How far `c` of the crop is out from its middle by the shape of the vignette: `more.y` the power
// of its superellipse (2, an ellipse; more, towards the crop's rectangle) and `more.zw` its half
// axes, in the crop's units.
fn photo_effects_reach(c: vec2<f32>, more: vec4<f32>) -> f32 {
    let q = abs(c) / more.zw;
    let largest = max(q.x, q.y);
    if largest <= 0.0 {
        return 0.0;
    }
    let total = photo_effects_power(q.x / largest, more.y) + photo_effects_power(q.y / largest, more.y);
    return largest * pow(total, 1.0 / more.y);
}

// What a value `v` is multiplied by where the vignette is `e`: darkened (below 0), its highlights
// kept by `highlights`; lightened, white kept where it is.
fn photo_effects_gain(e: f32, v: f32, highlights: f32) -> f32 {
    if e < 0.0 {
        return 1.0 + e * (1.0 - highlights * photo_effects_ramp(PHOTO_EFFECTS_HIGHLIGHT_KNEE, 1.0, v));
    }
    return (1.0 + e) / (1.0 + e * clamp(v, 0.0, 1.0));
}

// Post-crop vignetting (`photo_effects.rs`, `vignette`) of `x` at `c` of the crop: `shape` its
// style, amount and the ends of its feather; `more` its Highlights, then its shape.
fn photo_effects_vignette(x: vec3<f32>, c: vec2<f32>, shape: vec4<f32>, more: vec4<f32>) -> vec3<f32> {
    let e = shape.y * photo_effects_ramp(shape.z, shape.w, photo_effects_reach(c, more));
    if e == 0.0 {
        return x;
    }
    let style = u32(shape.x + 0.5);
    if style == PHOTO_EFFECTS_PAINT_OVERLAY {
        return mix(x, vec3<f32>(select(0.0, 1.0, e > 0.0)), abs(e));
    }
    if style == PHOTO_EFFECTS_COLOUR_PRIORITY {
        return x * photo_effects_gain(e, max(x.x, max(x.y, x.z)), more.x);
    }
    return vec3<f32>(
        x.x * photo_effects_gain(e, x.x, more.x),
        x.y * photo_effects_gain(e, x.y, more.x),
        x.z * photo_effects_gain(e, x.z, more.x),
    );
}

// A hash of 32 bits (Wellons' "lowbias32").
fn photo_effects_hash(v: u32) -> u32 {
    var h = v;
    h = h ^ (h >> 16u);
    h = h * 0x7feb352du;
    h = h ^ (h >> 15u);
    h = h * 0x846ca68bu;
    h = h ^ (h >> 16u);
    return h;
}

// The value of the noise of octave `seed` at the corner of its cells at `column` and `row` (whole
// numbers): from -1 to 1.
fn photo_effects_lattice(column: f32, row: f32, seed: u32) -> f32 {
    let across = u32(i32(column));
    let down = u32(i32(row));
    let h = photo_effects_hash(across ^ photo_effects_hash(down ^ photo_effects_hash(seed)));
    return f32(h >> 8u) / 8388608.0 - 1.0;
}

// Value noise of octave `seed` at `p`, in its cells: the values of the corners about it, mixed
// smoothly.
fn photo_effects_value(p: vec2<f32>, seed: u32) -> f32 {
    let cell = floor(p);
    let t = p - cell;
    let s = t * t * (vec2<f32>(3.0) - 2.0 * t);
    let top = mix(
        photo_effects_lattice(cell.x, cell.y, seed),
        photo_effects_lattice(cell.x + 1.0, cell.y, seed),
        s.x,
    );
    let bottom = mix(
        photo_effects_lattice(cell.x, cell.y + 1.0, seed),
        photo_effects_lattice(cell.x + 1.0, cell.y + 1.0, seed),
        s.x,
    );
    return mix(top, bottom, s.y);
}

// Grain (`photo_effects.rs`, `grain`) of `x` at `c` of the crop: `sizes` the width and height of
// the output in its pixels, the cells of the noise to a pixel of it, and how far a grain moves
// luma; `more` the roughness, and what keeps the spread of two octaves that of one.
fn photo_effects_grain(x: vec3<f32>, c: vec2<f32>, sizes: vec4<f32>, more: vec4<f32>) -> vec3<f32> {
    let pixel = (c * 0.5 + vec2<f32>(0.5)) * sizes.xy;
    let p = pixel * sizes.z;
    let noise = (photo_effects_value(p, 0u) + more.x * photo_effects_value(p * 2.0, 1u)) * more.y;
    return x + vec3<f32>(sizes.w * noise);
}
