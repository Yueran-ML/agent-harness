// The pass of a node of models of the composition of a clip (`fusion_ai.rs`): a Magic Mask, a
// Depth Map, a Relight or an Object Removal, each drawn from the plane of the node, a bitmap that a
// model made of the clip's source at the frame (`plane.rs`), held to the mathematics that
// `fusion_ai.rs` tells and its tests hold on the processor.
//
// A plane lies over the whole picture of the composition, as the source's picture does: the pixel
// (x, y) of a picture of w × h pixels reads it at ((x + ½) / w, (y + ½) / h) of its width and its
// height, between its four texels about that place, those beyond its edges being those at its
// edges, as `neighbourhood::sample` reads a texture. A plane of one channel is read as its red, as
// a texture of one channel is.
//
// The pictures hold R, G, B and A premultiplied by their alpha, in half floats. A matte that comes
// into the node, and its effect mask, are the alpha of a picture within 0 and 1. Where the effect
// mask is 0 the pixel is the picture as it came in, and where it is 1 what the node makes, both to
// the bit.
//
// Places are counted in floats, and what is counted in whole numbers in u32, as in
// `fusion_keyer.wgsl`: the compiler of Direct3D 12 crashes on some arithmetic of signed integers
// with constants (`neighbourhood.wgsl`).

struct Ai {
    // x: what the pass draws: 0 a Magic Mask, 1 a Depth Map, 2 a Relight, 3 an Object Removal.
    // y: a sum of what it reads and what it shows (`fusion_ai::READS_…` and the others, which the
    // constants below name). zw: of a Magic Mask, what its matte is raised to (1 over its Gamma)
    // and its lower threshold; of a Depth Map, its Far and Near Limits; of a Relight, the height
    // of the picture in its widths, and its light: 0 directional, 1 a point source, 2 a spotlight.
    kind: vec4<f32>,
    // Of a Magic Mask, x: its upper threshold. Of a Depth Map, x: what its map is raised to (1 over
    // its Gamma); yzw: the Target Depth, the Tolerance and the Softness that it isolates. Of a
    // Relight, xyz: the direction towards a directional light, or where a point source or a
    // spotlight is, in widths of the picture (x right, y up, z towards the viewer); w: what its
    // diffuse reflection is multiplied by.
    one: vec4<f32>,
    // Of a Relight, xyz: the axis of a spotlight, from it; w: what its specular reflection is
    // multiplied by.
    two: vec4<f32>,
    // Of a Relight, x and y: the cosines of half the beam of a spotlight and of where its edge
    // begins to soften; z: the power of its specular reflection; w: how far its light reaches
    // round into shadow.
    three: vec4<f32>,
    // Of a Relight, x: the power that its diffuse reflection is raised to; y: how its light falls
    // off with the square of its distance; z: its Contrast; w: how far behind the picture a depth
    // of 0 lies, in widths of the picture (`fusion_ai::DEPTH_SPAN`).
    four: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: Ai;
// The picture that the node is given, of the size of the picture that comes out.
@group(0) @binding(1) var source: texture_2d<f32>;
// The plane of the node; a texel of nothing, which is not read, of a Relight that reads its
// Normals input.
@group(0) @binding(2) var plane: texture_2d<f32>;
// Of a Magic Mask, the picture whose alpha is its garbage matte; of a Relight, its Normals input.
// Of the size of the picture that comes out; a texel of nothing, which is not read, where there is
// none.
@group(0) @binding(3) var second: texture_2d<f32>;
// Of a Magic Mask, the picture whose alpha is its solid matte.
@group(0) @binding(4) var third: texture_2d<f32>;
// The picture whose alpha is the effect mask of the node.
@group(0) @binding(5) var effect_mask: texture_2d<f32>;
// Of a Relight, the depth that its point source or its spotlight falls off by.
@group(0) @binding(6) var depth: texture_2d<f32>;

// What the pass reads and shows, as `fusion_ai.rs` sums them.
// Of a Magic Mask a garbage matte, of a Relight its Normals input.
const AI_READS_SECOND: u32 = 1u;
// Of a Magic Mask a solid matte.
const AI_READS_THIRD: u32 = 2u;
// An effect mask.
const AI_READS_MASK: u32 = 4u;
// Of a Relight, the depth that its light falls off by.
const AI_READS_DEPTH: u32 = 8u;
// Of a Magic Mask, Post-Multiply Image.
const AI_POST_MULTIPLY: u32 = 16u;
// Of a Magic Mask Invert Matte, of a Depth Map Invert.
const AI_INVERTED: u32 = 32u;
// Of a Depth Map and a Relight their maps shown, of an Object Removal Show Mask Overlay.
const AI_SHOWS_MAP: u32 = 64u;
// Of a Magic Mask Restore Fringe, of a Relight Output Surface Map.
const AI_SECOND_VIEW: u32 = 128u;
// Of a Depth Map, Isolate Specific Depth.
const AI_ISOLATED: u32 = 256u;
// The least that a length, or the span of a step, is taken to be.
const AI_LEAST: f32 = 0.000001;

// One triangle that covers the target.
@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

// A share as the maths reads it: within 0 and 1, and 0 where it is no number.
fn ai_unit(value: f32) -> f32 {
    if value > 0.0 {
        return min(value, 1.0);
    }
    return 0.0;
}

// The smooth step from 0 at `low` to 1 at `high`.
fn ai_smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = clamp((x - low) / (high - low), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

// Where the middle of the pixel `pixel` lies, in shares of the picture across and down.
fn ai_place(pixel: vec2<f32>) -> vec2<f32> {
    return (pixel + vec2<f32>(0.5)) / vec2<f32>(textureDimensions(source));
}

// The plane of the node at the place `at`, in shares of the picture: between its four texels
// about it.
fn ai_plane_at(at: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(plane));
    let place = at * size - vec2<f32>(0.5);
    let base = floor(place);
    let blend = place - base;
    let last = size - vec2<f32>(1.0);
    let low = vec2<i32>(clamp(base, vec2<f32>(0.0), last));
    let high = vec2<i32>(clamp(base + vec2<f32>(1.0), vec2<f32>(0.0), last));
    let upper_left = textureLoad(plane, low, 0);
    let upper_right = textureLoad(plane, vec2<i32>(high.x, low.y), 0);
    let lower_left = textureLoad(plane, vec2<i32>(low.x, high.y), 0);
    let lower_right = textureLoad(plane, high, 0);
    let top = upper_left + (upper_right - upper_left) * blend.x;
    let bottom = lower_left + (lower_right - lower_left) * blend.x;
    return top + (bottom - top) * blend.y;
}

// The depth plane of a Relight at the place `at`, read as the plane of the node is.
fn ai_depth_at(at: vec2<f32>) -> f32 {
    let size = vec2<f32>(textureDimensions(depth));
    let place = at * size - vec2<f32>(0.5);
    let base = floor(place);
    let blend = place - base;
    let last = size - vec2<f32>(1.0);
    let low = vec2<i32>(clamp(base, vec2<f32>(0.0), last));
    let high = vec2<i32>(clamp(base + vec2<f32>(1.0), vec2<f32>(0.0), last));
    let upper_left = textureLoad(depth, low, 0).r;
    let upper_right = textureLoad(depth, vec2<i32>(high.x, low.y), 0).r;
    let lower_left = textureLoad(depth, vec2<i32>(low.x, high.y), 0).r;
    let lower_right = textureLoad(depth, high, 0).r;
    let top = upper_left + (upper_right - upper_left) * blend.x;
    let bottom = lower_left + (lower_right - lower_left) * blend.x;
    return top + (bottom - top) * blend.y;
}

// The pixel at `at` of the second picture of the node, of its third, and the alpha of its effect
// mask within 0 and 1.
fn ai_second_at(at: vec2<i32>) -> vec4<f32> {
    let last = vec2<i32>(textureDimensions(second)) - vec2<i32>(1, 1);
    return textureLoad(second, clamp(at, vec2<i32>(0, 0), last), 0);
}

fn ai_third_at(at: vec2<i32>) -> vec4<f32> {
    let last = vec2<i32>(textureDimensions(third)) - vec2<i32>(1, 1);
    return textureLoad(third, clamp(at, vec2<i32>(0, 0), last), 0);
}

fn ai_mask_at(at: vec2<i32>) -> f32 {
    let last = vec2<i32>(textureDimensions(effect_mask)) - vec2<i32>(1, 1);
    return ai_unit(textureLoad(effect_mask, clamp(at, vec2<i32>(0, 0), last), 0).a);
}

// A matte through a threshold from `low` to `high`: as it is from 0 to 1; with the two alike, 1
// above them and 0 at and below.
fn ai_thresholds(level: f32, low: f32, high: f32) -> f32 {
    if low <= 0.0 && high >= 1.0 {
        return level;
    }
    if high <= low {
        return select(0.0, 1.0, level > low);
    }
    return clamp((level - low) / (high - low), 0.0, 1.0);
}

// What a Magic Mask makes of the pixel `first`, premultiplied, at `pixel`.
fn ai_magic_mask(first: vec4<f32>, pixel: vec2<f32>, flags: u32) -> vec4<f32> {
    let at = vec2<i32>(pixel);
    var raw = ai_unit(ai_plane_at(ai_place(pixel)).r);
    let power = params.kind.z;
    if power != 1.0 && raw > 0.0 {
        raw = pow(raw, power);
    }
    var matte = ai_thresholds(raw, params.kind.w, params.one.x);
    // Restore Fringe: the edge that the threshold took is given back.
    if (flags & AI_SECOND_VIEW) != 0u {
        matte = max(matte, raw);
    }
    if (flags & AI_INVERTED) != 0u {
        matte = 1.0 - matte;
    }
    // The solid matte and then the garbage matte, which wins where both are 1 (`keyer::met`).
    if (flags & AI_READS_THIRD) != 0u {
        let filled = ai_unit(ai_third_at(at).a);
        if filled >= 1.0 {
            matte = 1.0;
        } else if filled > 0.0 {
            matte = matte + (1.0 - matte) * filled;
        }
    }
    if (flags & AI_READS_SECOND) != 0u {
        let taken = ai_unit(ai_second_at(at).a);
        if taken >= 1.0 {
            matte = 0.0;
        } else if taken > 0.0 {
            matte = matte * (1.0 - taken);
        }
    }
    var colour = first.rgb;
    if (flags & AI_POST_MULTIPLY) != 0u {
        colour = colour * matte;
    }
    return vec4<f32>(colour, first.a * matte);
}

// What a Depth Map makes of the pixel `first`, premultiplied, at `pixel`.
fn ai_depth_map(first: vec4<f32>, pixel: vec2<f32>, flags: u32) -> vec4<f32> {
    let d = ai_plane_at(ai_place(pixel)).r;
    let far = params.kind.z;
    let near = params.kind.w;
    var level = ai_unit((d - far) / max(near - far, AI_LEAST));
    let power = params.one.x;
    if power != 1.0 && level > 0.0 {
        level = pow(level, power);
    }
    // Isolate Specific Depth: 1 within the Tolerance of the Target Depth, down to 0 over the
    // Softness beyond it.
    if (flags & AI_ISOLATED) != 0u {
        let off = abs(level - params.one.y);
        let tolerance = params.one.z;
        let softness = params.one.w;
        if off <= tolerance {
            level = 1.0;
        } else if softness <= 0.0 {
            level = 0.0;
        } else {
            level = 1.0 - ai_smoothstep(tolerance, tolerance + softness, off);
        }
    }
    if (flags & AI_INVERTED) != 0u {
        level = 1.0 - level;
    }
    if (flags & AI_SHOWS_MAP) != 0u {
        return vec4<f32>(vec3<f32>(level), 1.0);
    }
    return first * level;
}

// The light of a Relight on a surface of the colour of its map `colour` (a normal n as
// n × ½ + ½), at the place `at` of the picture.
fn ai_light(colour: vec3<f32>, at: vec2<f32>, flags: u32) -> f32 {
    var normal = colour * 2.0 - vec3<f32>(1.0);
    let size = length(normal);
    if size <= AI_LEAST {
        return 0.0;
    }
    normal = normal / size;
    let aspect = params.kind.z;
    let light = u32(params.kind.w + 0.5);
    var towards = params.one.xyz;
    var reached = 1.0;
    if light != 0u {
        // Where the surface is: on the picture where it is near, a width of the picture behind it
        // where it is far.
        var d = 1.0;
        if (flags & AI_READS_DEPTH) != 0u {
            d = ai_unit(ai_depth_at(at));
        }
        let point = vec3<f32>(at.x, (1.0 - at.y) * aspect, -(1.0 - d) * params.four.w);
        let between = params.one.xyz - point;
        let apart = length(between);
        towards = vec3<f32>(0.0, 0.0, 1.0);
        if apart > AI_LEAST {
            towards = between / apart;
        }
        reached = 1.0 / (1.0 + params.four.y * apart * apart);
        if light == 2u {
            let along = dot(-towards, params.two.xyz);
            let outer = params.three.x;
            let inner = params.three.y;
            var spot = 0.0;
            if inner - outer <= AI_LEAST {
                spot = select(0.0, 1.0, along >= outer);
            } else {
                spot = ai_smoothstep(outer, inner, along);
            }
            reached = reached * spot;
        }
    }
    // Lambert's, wrapped round into shadow by the Shadow Softness, and softened by a power.
    let wrap = params.three.w;
    var diffuse = max((dot(normal, towards) + wrap) / (1.0 + wrap), 0.0);
    if params.four.x != 1.0 && diffuse > 0.0 {
        diffuse = pow(diffuse, params.four.x);
    }
    // Blinn and Phong's, the viewer straight before the picture.
    var specular = 0.0;
    let halfway = towards + vec3<f32>(0.0, 0.0, 1.0);
    let across = length(halfway);
    let match_color = (flags & 512u) != 0u;
    if params.two.w > 0.0 && across > AI_LEAST &&
        (!match_color || (dot(normal, towards) > 0.0 && across > 1e-4)) {
        let facing = max(dot(normal, halfway / across), 0.0);
        if facing > 0.0 {
            specular = pow(facing, params.three.z);
        }
    }
    let raw = (params.one.w * diffuse + params.two.w * specular) * reached;
    let contrast = params.four.z;
    if match_color {
        return clamp((raw - 0.5) * contrast + 0.5, 0.0, 1.0);
    }
    var lit = clamp(raw, 0.0, 1.0);
    if contrast != 1.0 && lit > 0.0 {
        lit = pow(lit, contrast);
    }
    return lit;
}

// What a Relight makes of the pixel `first`, premultiplied, at `pixel`.
fn ai_relight(first: vec4<f32>, pixel: vec2<f32>, flags: u32) -> vec4<f32> {
    let at = ai_place(pixel);
    var colour = vec3<f32>(0.5, 0.5, 1.0);
    var surface = 1.0;
    if (flags & AI_READS_SECOND) != 0u {
        // The map that comes into its Normals input, its colour not premultiplied.
        let given = ai_second_at(vec2<i32>(pixel));
        surface = ai_unit(given.a);
        if given.a > 0.0 {
            colour = given.rgb / given.a;
        }
    } else {
        let given = ai_plane_at(at);
        surface = ai_unit(given.a);
        colour = given.rgb;
    }
    // Output Surface Map: the map itself, opaque, and no light.
    if (flags & AI_SECOND_VIEW) != 0u {
        return vec4<f32>(colour, 1.0);
    }
    let lit = ai_light(colour, at, flags) * surface;
    if (flags & AI_SHOWS_MAP) != 0u {
        return vec4<f32>(vec3<f32>(lit), 1.0);
    }
    return first * lit;
}

// What an Object Removal makes of the pixel `first`, premultiplied, at `pixel`: its fill laid
// where the alpha of the fill is, or, with Show Mask Overlay, that place tinted red.
fn ai_removal(first: vec4<f32>, pixel: vec2<f32>, flags: u32) -> vec4<f32> {
    let fill = ai_plane_at(ai_place(pixel));
    let hole = ai_unit(fill.a);
    if (flags & AI_SHOWS_MAP) != 0u {
        let red = vec3<f32>(first.a, 0.0, 0.0);
        return vec4<f32>(first.rgb + (red - first.rgb) * (0.5 * hole), first.a);
    }
    return vec4<f32>(first.rgb * (1.0 - hole) + fill.rgb * (hole * first.a), first.a);
}

@fragment
fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = floor(position.xy);
    let at = vec2<i32>(pixel);
    let first = textureLoad(source, at, 0);
    let kind = u32(params.kind.x + 0.5);
    let flags = u32(params.kind.y + 0.5);
    var own = first;
    if kind == 0u {
        own = ai_magic_mask(first, pixel, flags);
    } else if kind == 1u {
        own = ai_depth_map(first, pixel, flags);
    } else if kind == 2u {
        own = ai_relight(first, pixel, flags);
    } else if kind == 3u {
        own = ai_removal(first, pixel, flags);
    }
    if (flags & AI_READS_MASK) == 0u {
        return own;
    }
    // The effect mask: the pixel as it came in where it is 0, and what the node makes where it
    // is 1, both to the bit.
    let share = ai_mask_at(at);
    if share <= 0.0 {
        return first;
    }
    if share >= 1.0 {
        return own;
    }
    return first + (own - first) * share;
}
