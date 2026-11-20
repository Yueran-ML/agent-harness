// The chroma and the alpha of an export whose chroma is not halved down (`Sampling` of
// `compose.rs`): the composed picture, R'G'B' of the output space, made Y'CbCr of limited range
// in 10 bits by the matrix of that space, as `convert.wgsl` makes it 4:2:0. Its luma is the
// plane that `convert.wgsl` writes for P010, by that shader; here are its Cb and Cr, at half the
// width and the full height (4:2:2, P210) or one of each a pixel (4:4:4, P410), each sample two
// little-endian words of 16 bits, Cb then Cr, with its 10 bits at the top; and its alpha, a
// word of 16 bits a pixel at full scale, laid out as luma is.
//
// Chroma of 4:2:2 is sited as that of 4:2:0 is across ("left"): a sample lies on the first luma
// column of its pair, so it is made of the pixels of three columns, weighed 1, 2, 1, of its own
// row. Chroma of 4:4:4 is that of its pixel.
//
// A canvas that keeps its alpha holds colours that are not multiplied by it (`straight.wgsl`),
// so they are made Y'CbCr as they are.

struct Convert {
    // The width and height of the picture.
    size: vec2<u32>,
    // The words of a row of luma (and of alpha), and of chroma.
    words: vec2<u32>,
    // 1: the codes are of 10 bits; and the rows of chroma.
    ten: u32,
    chroma_rows: u32,
    // The matrix: 0 BT.709, 1 BT.2020, 2 BT.601 (`Target::set_matrix`).
    matrix: u32,
    // How chroma is sampled: 1 for 4:2:2, 2 for 4:4:4 (0, 4:2:0, is made by `convert.wgsl`).
    sampling: u32,
};

@group(0) @binding(0) var canvas: texture_2d<f32>;
// The plane of alpha, where it is bound in the place of luma.
@group(0) @binding(1) var<storage, read_write> alpha: array<u32>;
@group(0) @binding(2) var<storage, read_write> chroma: array<u32>;
@group(0) @binding(3) var<uniform> params: Convert;

fn texel(x: i32, y: i32) -> vec4<f32> {
    let last = vec2<i32>(params.size) - vec2<i32>(1, 1);
    let at = clamp(vec2<i32>(x, y), vec2<i32>(0, 0), last);
    return clamp(textureLoad(canvas, at, 0), vec4<f32>(0.0), vec4<f32>(1.0));
}

fn pixel(x: i32, y: i32) -> vec3<f32> {
    return texel(x, y).rgb;
}

// BT.709: Kr = 0.2126, Kb = 0.0722; BT.2020: 0.2627, 0.0593; BT.601: 0.299, 0.114.
fn luma_of(rgb: vec3<f32>) -> f32 {
    if params.matrix == 1u {
        return dot(rgb, vec3<f32>(0.2627, 0.6780, 0.0593));
    }
    if params.matrix == 2u {
        return dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
    }
    return dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Cb and Cr of `rgb`, whose luma is `y`, as `convert.wgsl` makes them.
fn chroma_of(rgb: vec3<f32>, y: f32) -> vec2<f32> {
    if params.matrix == 1u {
        return vec2<f32>((rgb.b - y) / 1.8814, (rgb.r - y) / 1.4746);
    }
    if params.matrix == 2u {
        return vec2<f32>((rgb.b - y) / 1.772, (rgb.r - y) / 1.402);
    }
    return vec2<f32>((rgb.b - y) / 1.8556, (rgb.r - y) / 1.5748);
}

// The codes of Cb and Cr in 10 bits, rounded: no colour at 512.
fn chroma_codes(rgb: vec3<f32>) -> vec2<u32> {
    let c = chroma_of(rgb, luma_of(rgb));
    let v = clamp(round(vec2<f32>(512.0) + 896.0 * c), vec2<f32>(0.0), vec2<f32>(1023.0));
    return vec2<u32>(v);
}

// The colour of the chroma sample `i` of row `j`.
fn chroma_rgb(i: u32, j: u32) -> vec3<f32> {
    if params.sampling == 2u {
        return pixel(i32(i), i32(j));
    }
    let x = i32(i * 2u);
    let y = i32(j);
    return (pixel(x - 1, y) + 2.0 * pixel(x, y) + pixel(x + 1, y)) / 4.0;
}

// A word of chroma: one sample, Cb in its low 16 bits and Cr in its high ones.
@compute @workgroup_size(64, 1, 1)
fn chroma_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let word = id.x;
    let row = id.y;
    if word >= params.words.y || row >= params.chroma_rows {
        return;
    }
    var samples = (params.size.x + 1u) / 2u;
    if params.sampling == 2u {
        samples = params.size.x;
    }
    var packed = 0u;
    if word < samples {
        let codes = chroma_codes(chroma_rgb(word, row));
        packed = (codes.x << 6u) | ((codes.y << 6u) << 16u);
    }
    chroma[row * params.words.y + word] = packed;
}

// A word of alpha: two pixels, the first in the low bits, each from 0 (nothing) to 65535 (opaque).
@compute @workgroup_size(64, 1, 1)
fn alpha_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let word = id.x;
    let row = id.y;
    if word >= params.words.x || row >= params.size.y {
        return;
    }
    var packed = 0u;
    for (var k = 0u; k < 2u; k++) {
        let x = word * 2u + k;
        if x < params.size.x {
            packed |= u32(round(texel(i32(x), i32(row)).a * 65535.0)) << (16u * k);
        }
    }
    alpha[row * params.words.x + word] = packed;
}
