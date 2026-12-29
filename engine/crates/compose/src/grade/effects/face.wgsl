// The functions of the code of Face Refinement (`effects/face.rs`), named `face_…`: the regions
// of the face read from its two planes (laid as `clavilux_ai::vision::mesh` lays them), the
// skin told by its colours there, and each group of the effect's settings done within its
// regions. `face_refine` is what the code calls; it reads the effect's parameters from `base` on
// (`param`, the function of the program that holds the parameters).

// The share of the first region of a channel of two regions that never meet: 128 where neither
// is, down to 0 where the first is whole.
fn face_negative(value: f32) -> f32 {
    return clamp((128.0 - value * 255.0) / 128.0, 0.0, 1.0);
}

// The share of the second region of such a channel: up to 255 where it is whole.
fn face_positive(value: f32) -> f32 {
    return clamp((value * 255.0 - 128.0) / 127.0, 0.0, 1.0);
}

// The luma of a colour, by the weights of Rec. 709.
fn face_luma(colour: vec3<f32>) -> f32 {
    return dot(colour, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// `colour` made more vivid by `amount` (less where it is below 0): its distance from its luma
// times 1 + `amount`.
fn face_saturated(colour: vec3<f32>, amount: f32) -> vec3<f32> {
    let grey = vec3<f32>(face_luma(colour));
    return grey + (colour - grey) * (1.0 + amount);
}

// The hue of `colour` turned by `turn` of a whole turn about the line of greys.
fn face_turned(colour: vec3<f32>, turn: f32) -> vec3<f32> {
    let angle = turn * 6.2831853;
    let axis = vec3<f32>(0.57735027);
    let c = cos(angle);
    let s = sin(angle);
    return colour * c + cross(axis, colour) * s + axis * dot(axis, colour) * (1.0 - c);
}

// `colour` bent by a gamma whose exponent is `exponent`: below 1 brightens its middle tones.
fn face_bent(colour: vec3<f32>, exponent: f32) -> vec3<f32> {
    return pow(max(colour, vec3<f32>(0.0)), vec3<f32>(exponent));
}

// How much `value` lies within `low` to `high`, each edge softened over 0.06 either way.
fn face_band(value: f32, low: f32, high: f32) -> f32 {
    let soft = 0.06;
    let above = smoothstep(low - soft, low + soft, value);
    let below = 1.0 - smoothstep(high - soft, high + soft, value);
    return above * below;
}

// How much `colour` is of skin by the internal skin model: its luma within the Shadow Range,
// its tint (green against magenta) within the Tint Range and its warmth (red against blue)
// within the Temp Range, each range from 0 to 1 over the span of the skins of people, and
// colour enough to be skin at all. `ranges` holds the Shadow and Tint Ranges, `warm` the Temp
// Range.
fn face_skin(colour: vec3<f32>, ranges: vec4<f32>, warm: vec2<f32>) -> f32 {
    let c = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
    let total = c.r + c.g + c.b + 0.0001;
    let warmth = ((c.r - c.b) / total + 0.02) / 0.44;
    let tint = ((c.g - 0.5 * (c.r + c.b)) / total + 0.16) / 0.22;
    let chroma = max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
    return face_band(face_luma(c), ranges.x, ranges.y)
        * face_band(tint, ranges.z, ranges.w)
        * face_band(warmth, warm.x, warm.y)
        * smoothstep(0.02, 0.06, chroma);
}

// What side lighting adds to the light of a point `across` half widths of the face from the line
// down its nose: from the far side to the side lit (the side of the angle's sign), the step
// between them softened by its softness, times its amount and how far the angle is to the side.
fn face_side(across: f32, side: vec4<f32>) -> f32 {
    let width = 0.15 + 0.85 * side.z;
    let lit = 2.0 * smoothstep(-width, width, across) - 1.0;
    return 0.5 * side.x * side.y * lit;
}

// Color Grading's lift, gamma, gain and saturation (each from −1 to 1) of `colour`.
fn face_graded(colour: vec3<f32>, grading: vec4<f32>) -> vec3<f32> {
    let unit = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
    var graded = colour + (vec3<f32>(1.0) - unit) * (0.15 * grading.x);
    graded = face_bent(graded, exp2(-0.5 * grading.y));
    graded = graded * (1.0 + 0.3 * grading.z);
    return face_saturated(graded, 0.6 * grading.w);
}

// `colour` with its hue turned by `hue.x` of a turn and made more vivid by `hue.y`, mixed in by
// `weight`.
fn face_hued(colour: vec3<f32>, hue: vec2<f32>, weight: f32) -> vec3<f32> {
    let changed = face_saturated(face_turned(colour, hue.x), hue.y);
    return mix(colour, changed, weight);
}

// How much a pixel whose share of a region is `share` lies on the region's outline (where the
// share is a half), for Show overlay.
fn face_line(share: f32) -> f32 {
    return 1.0 - smoothstep(0.04, 0.12, abs(share - 0.5));
}

// What Face Refinement makes of `colour`, the node's input at the pixel: `regions` and `detail`
// its two planes sampled there, `smoothed` and `fine` the picture blurred widely and finely (its
// neighbourhoods), its parameters read from `base` on as `effects/face.rs` lays them. Its colour,
// with 1 in `a` where it shows a map in place of the picture (Show mask, Show overlay).
fn face_refine(
    colour: vec3<f32>,
    regions: vec4<f32>,
    detail: vec4<f32>,
    smoothed: vec3<f32>,
    fine: vec3<f32>,
    base: u32,
) -> vec4<f32> {
    let shown = param(base);
    let isolation = param(base + 1u);
    let ranges = param(base + 2u);
    let more = param(base + 3u);
    let skin_texture = param(base + 4u);
    let texture_detail = param(base + 5u);
    let grading = param(base + 6u);
    let side = param(base + 7u);
    let shadow_teeth = param(base + 8u);
    let eye = param(base + 9u);
    let lip = param(base + 10u);
    let blush_forehead = param(base + 11u);
    let cheeks_chin = param(base + 12u);

    let across = 2.0 * (face_positive(detail.a) - face_negative(detail.a));
    // Every region of a face lies well within two half widths of the line down its nose: beyond
    // them (where a stabilizer moved the planes away, and left every channel 0) none is.
    let near = 1.0 - step(1.9, abs(across));
    let face = regions.r;
    let eyes = regions.g;
    let lips = face_negative(regions.b) * near;
    let under = face_positive(regions.b) * near;
    let teeth = face_negative(regions.a) * near;
    let eyelids = face_positive(regions.a) * near;
    let forehead = face_negative(detail.r) * near;
    let nose = face_positive(detail.r) * near;
    let cheeks = detail.g;
    let chin = face_negative(detail.b) * near;
    let blush = face_positive(detail.b) * near;
    let sockets = max(eyes, max(eyelids, under));

    // The skin: of the internal skin model (of the picture made smoother by Denoise mask, its
    // gaps closed by Refine mask), else everywhere (Input Alpha: the node's key keys it; None);
    // limited to the face's region, and without the nose and the sockets of the eyes, or the
    // mouth, where asked.
    var skin = 1.0;
    if (isolation.x < 0.5) {
        let keyed = mix(colour, smoothed, more.z);
        let found = face_skin(keyed, ranges, more.xy);
        skin = smoothstep(0.0, max(1.0 - 0.85 * more.w, 0.05), found);
    }
    if (isolation.y > 0.5) {
        skin = skin * face;
    }
    if (isolation.x < 1.5) {
        if (isolation.z > 0.5) {
            skin = skin * (1.0 - max(nose, sockets));
        }
        if (isolation.w > 0.5) {
            skin = skin * (1.0 - max(lips, teeth));
        }
    }

    var refined = colour;
    // Skin Texture: smoothed towards the wide blur by Amount and Smoothing, its finest detail
    // put back by Detail.
    let smoothing = clamp(skin_texture.x + skin_texture.z, 0.0, 1.0) * skin;
    if (smoothing > 0.0) {
        refined = mix(refined, smoothed, smoothing);
    }
    if (texture_detail.x > 0.0) {
        refined = refined + (colour - fine) * (1.5 * texture_detail.x * skin);
    }
    // Color Grading of the skin, and side lighting across it.
    if (any(grading != vec4<f32>(0.0))) {
        refined = mix(refined, face_graded(refined, grading), skin);
    }
    if (side.x * side.y != 0.0) {
        refined = refined * (1.0 + face_side(across, side) * skin);
    }
    // Eye Shadow: the upper lids and the lids under the eyes darkened and made more vivid.
    let shadowed = max(shadow_teeth.x * eyelids, shadow_teeth.y * under);
    if (shadowed > 0.0) {
        refined = mix(refined, face_saturated(refined * 0.7, 0.4), shadowed);
    }
    // Eye: the eyes and their lashes sharpened, their whites brightened, the sockets lit, the
    // bags under them smoothed and lifted.
    if (eye.x > 0.0) {
        refined = refined + (colour - fine) * (2.0 * eye.x * max(eyes, 0.5 * eyelids));
    }
    if (eye.y > 0.0) {
        let lightness = face_luma(refined);
        let chroma = max(refined.r, max(refined.g, refined.b))
            - min(refined.r, min(refined.g, refined.b));
        let white = eye.y * eyes * smoothstep(0.3, 0.6, lightness)
            * (1.0 - smoothstep(0.06, 0.2, chroma));
        refined = mix(refined, face_saturated(refined, -0.7) * 1.2, white);
    }
    if (eye.z > 0.0) {
        refined = mix(refined, face_bent(refined, 0.6), eye.z * sockets);
    }
    if (eye.w > 0.0) {
        refined = mix(refined, smoothed * 1.08, 0.8 * eye.w * under);
    }
    // Lips: their hue turned, their colour made more vivid, brightened by gamma.
    if (lip.x + lip.y + lip.z > 0.0) {
        let changed = face_bent(face_saturated(face_turned(refined, lip.x), lip.y), 1.0 / (1.0 + lip.z));
        refined = mix(refined, changed, lips);
    }
    // Teeth: whitened (less yellow, a little blue) and brightened.
    if (shadow_teeth.z + shadow_teeth.w > 0.0) {
        var white_teeth = face_saturated(refined, -0.7 * shadow_teeth.z);
        white_teeth.b = white_teeth.b + 0.04 * shadow_teeth.z;
        white_teeth = face_bent(white_teeth, 1.0 / (1.0 + 0.6 * shadow_teeth.w));
        let bright = smoothstep(0.15, 0.35, face_luma(colour));
        let red = colour.r - max(colour.g, colour.b);
        let neutral = 1.0 - smoothstep(0.04, 0.18, red);
        refined = mix(refined, white_teeth, teeth * bright * neutral);
    }
    // Blush, forehead, cheeks and chin: the hue and the colour of each region of the skin.
    if (blush_forehead.x + blush_forehead.y > 0.0) {
        refined = face_hued(refined, blush_forehead.xy, blush * skin);
    }
    if (blush_forehead.z + blush_forehead.w > 0.0) {
        refined = face_hued(refined, blush_forehead.zw, forehead * skin);
    }
    if (cheeks_chin.x + cheeks_chin.y > 0.0) {
        refined = face_hued(refined, cheeks_chin.xy, cheeks * skin);
    }
    if (cheeks_chin.z + cheeks_chin.w > 0.0) {
        refined = face_hued(refined, cheeks_chin.zw, chin * skin);
    }

    // Effect Strength, then the maps shown in place of the picture.
    var made = mix(colour, refined, shown.x);
    var showing = 0.0;
    if (shown.z > 0.5) {
        made = vec3<f32>(skin);
        showing = 1.0;
    }
    if (shown.y > 0.5) {
        let line = max(max(face_line(face), face_line(eyes)), max(face_line(lips), face_line(eyelids)));
        let ink = select(vec3<f32>(0.25, 1.0, 0.45), vec3<f32>(0.3, 0.55, 1.0), shown.w > 0.5);
        made = mix(made, ink, line);
        showing = 1.0;
    }
    return vec4<f32>(made, showing);
}
