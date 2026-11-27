// The Poisson pass of retouching (`poisson.rs`): the unknown samples of a problem made harmonic by
// V-cycles of multigrid over a pyramid of levels, which `poisson.rs` lays out, with the stencil of
// every sample of every level, and runs pass by pass. Each entry point is a pass over one level:
// - `red_main` and `black_main` sweep the unknown samples of the level whose column and row add
//   up to an even (red) or an odd (black) number, by Gauss-Seidel: each becomes what its stencil
//   makes of its neighbours and its right-hand side, the neighbours all of the other colour;
// - `restrict_main` makes the residuals of the level finer than it the right-hand sides of the
//   level, by full weighting, and its values, which are corrections, 0;
// - `correct_main` adds the corrections of the level coarser than it to the unknown samples of the
//   level, read between the coarse samples about each.
// Every sample holds four channels, which are solved at once and apart.

// The bits of a stencil: the neighbours whose values a sample takes, and whether it is known.
const LEFT: u32 = 1u;
const RIGHT: u32 = 2u;
const UP: u32 = 4u;
const DOWN: u32 = 8u;
const KNOWN: u32 = 16u;

struct Params {
    // This level: its width and height in its samples, where its samples begin among those of
    // every level, and where its right-hand sides begin in `rhs` (0 at the finest, which has
    // none).
    level: vec4<u32>,
    // The level coarser than it, as the above (nothing at the coarsest).
    coarse: vec4<u32>,
    // The level finer than it, as the above (nothing at the finest).
    finer: vec4<u32>,
    // 1 where this level has right-hand sides (every level but the finest), and 1 where the finer
    // one has; then nothing.
    sides: vec4<u32>,
};

// What the equation of a sample reads: the neighbours that it takes (the bits above, or KNOWN
// for a sample that is fixed), and what its own value is multiplied by.
struct Stencil {
    neighbours: u32,
    diagonal: f32,
};

@group(0) @binding(0) var<uniform> params: Params;
// The values of every level, the finest first, each row after row: the finest's are the
// problem's, the others' corrections.
@group(0) @binding(1) var<storage, read_write> values: array<vec4<f32>>;
// The right-hand sides of every level but the finest, the second first, each row after row.
@group(0) @binding(2) var<storage, read_write> rhs: array<vec4<f32>>;
// The stencils of every sample of every level, as `values` holds them.
@group(0) @binding(3) var<storage, read> stencils: array<Stencil>;

// The sum of the values of the neighbours that `stencil` takes, of the sample at `at` of a level
// `width` samples wide: left, right, up and down, in that order.
fn gathered(at: u32, width: u32, stencil: Stencil) -> vec4<f32> {
    var sum = vec4<f32>(0.0);
    if (stencil.neighbours & LEFT) != 0u {
        sum += values[at - 1u];
    }
    if (stencil.neighbours & RIGHT) != 0u {
        sum += values[at + 1u];
    }
    if (stencil.neighbours & UP) != 0u {
        sum += values[at - width];
    }
    if (stencil.neighbours & DOWN) != 0u {
        sum += values[at + width];
    }
    return sum;
}

// The unknown samples of this level whose column and row add up to `parity` (0 red, 1 black),
// each made the sum of its neighbours and its right-hand side over its diagonal.
fn sweep(id: vec3<u32>, parity: u32) {
    let size = params.level.xy;
    if id.x >= size.x || id.y >= size.y || ((id.x + id.y) & 1u) != parity {
        return;
    }
    let index = id.y * size.x + id.x;
    let at = params.level.z + index;
    let stencil = stencils[at];
    if (stencil.neighbours & KNOWN) != 0u || stencil.diagonal <= 0.0 {
        return;
    }
    var sum = gathered(at, size.x, stencil);
    if params.sides.x != 0u {
        sum += rhs[params.level.w + index];
    }
    values[at] = sum / stencil.diagonal;
}

@compute @workgroup_size(8, 8, 1)
fn red_main(@builtin(global_invocation_id) id: vec3<u32>) {
    sweep(id, 0u);
}

@compute @workgroup_size(8, 8, 1)
fn black_main(@builtin(global_invocation_id) id: vec3<u32>) {
    sweep(id, 1u);
}

// The residual of sample `p` of the finer level: its right-hand side, and the sum of the
// neighbours that its stencil takes less its own value times its diagonal; 0 where it is known.
fn residual(p: vec2<u32>) -> vec4<f32> {
    let width = params.finer.x;
    let index = p.y * width + p.x;
    let at = params.finer.z + index;
    let stencil = stencils[at];
    if (stencil.neighbours & KNOWN) != 0u {
        return vec4<f32>(0.0);
    }
    var left = gathered(at, width, stencil) - values[at] * stencil.diagonal;
    if params.sides.y != 0u {
        left += rhs[params.finer.w + index];
    }
    return left;
}

// The right-hand sides of this level: the residuals of the finer level about each of its samples
// (the finer sample under it and its eight neighbours, those that there are), by full weighting
// (1 2 1 across and down, over 16), times 4, the square of how much farther apart its samples
// are; 0 where it is known. Its values are made 0, as a correction begins.
@compute @workgroup_size(8, 8, 1)
fn restrict_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = params.level.xy;
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    let index = id.y * size.x + id.x;
    let at = params.level.z + index;
    values[at] = vec4<f32>(0.0);
    if (stencils[at].neighbours & KNOWN) != 0u {
        rhs[params.level.w + index] = vec4<f32>(0.0);
        return;
    }
    let finer = vec2<i32>(params.finer.xy);
    let centre = vec2<i32>(id.xy) * 2;
    var sum = vec4<f32>(0.0);
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let p = centre + vec2<i32>(dx, dy);
            if p.x < 0 || p.y < 0 || p.x >= finer.x || p.y >= finer.y {
                continue;
            }
            let weight = f32((2 - abs(dx)) * (2 - abs(dy)));
            sum += residual(vec2<u32>(p)) * weight;
        }
    }
    rhs[params.level.w + index] = sum * 0.25;
}

// The correction of the coarser level at its sample `p`.
fn coarse_value(p: vec2<u32>) -> vec4<f32> {
    return values[params.coarse.z + p.y * params.coarse.x + p.x];
}

// The corrections of the coarser level at sample `p` of this one, read between the coarse
// samples about it: a sample of an even column (row) lies on a coarse one, of an odd one halfway
// between two, the second held to the coarser level's edge.
fn coarse_at(p: vec2<u32>) -> vec4<f32> {
    let low = p / 2u;
    let high = min((p + vec2<u32>(1u)) / 2u, params.coarse.xy - vec2<u32>(1u));
    let top = (coarse_value(low) + coarse_value(vec2<u32>(high.x, low.y))) * 0.5;
    let bottom = (coarse_value(vec2<u32>(low.x, high.y)) + coarse_value(high)) * 0.5;
    return (top + bottom) * 0.5;
}

// The corrections of the coarser level added to the unknown samples of this one.
@compute @workgroup_size(8, 8, 1)
fn correct_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = params.level.xy;
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    let at = params.level.z + id.y * size.x + id.x;
    if (stencils[at].neighbours & KNOWN) != 0u {
        return;
    }
    values[at] += coarse_at(id.xy);
}
