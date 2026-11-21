// The developing of a mosaic on the card: the stages of `develop.rs` and of `demosaic/`, each a
// pass that is drawn over the whole of its target, with the same arithmetic in the same order.
// Every texture is read by the places of its texels (`textureLoad`): nothing is filtered.
//
// A site beyond an edge is read as in a mirror laid on the outer row or column (`mirror`), as
// on the processor; the sums that decide the direction of Menon's demosaicing take what is
// beyond an edge as nothing (`work_within`), as there.

struct Develop {
    // The black of the four sites of the period of the mosaic, counted from its first site.
    black: vec4<f32>,
    // The gains of red, green and blue, and the white of the sensor.
    gains: vec4<f32>,
    // The rows of the matrix from the balanced colours of the camera to the working space.
    row0: vec4<f32>,
    row1: vec4<f32>,
    row2: vec4<f32>,
    // The colour (0 red, 1 green, 2 blue) of the four sites of the period of the plane: the
    // pattern of the mosaic from where its area begins.
    sites: vec4<u32>,
    // The first column and the first row of the area in the mosaic, and whether the
    // highlights are recovered (1) or cut (0).
    area: vec4<u32>,
    // The width and the height of the plane (of the area).
    size: vec4<u32>,
}

@group(0) @binding(0) var<uniform> params: Develop;
// The mosaic: a code a site, through the table of its file already.
@group(0) @binding(1) var mosaic: texture_2d<u32>;
// The balanced plane, in its red.
@group(0) @binding(2) var plane: texture_2d<f32>;
// What the pass before this one made.
@group(0) @binding(3) var work: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle over the whole target.
    let x = f32(i32(index & 1u) * 4 - 1);
    let y = f32(i32(index >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

// The place that is read for a place beyond an edge, of `size` places.
fn mirror(at: i32, size: i32) -> i32 {
    if (size < 2) {
        return 0;
    }
    let period = 2 * (size - 1);
    var folded = at % period;
    if (folded < 0) {
        folded += period;
    }
    if (folded >= size) {
        return period - folded;
    }
    return folded;
}

fn mirrored(at: vec2<i32>) -> vec2<i32> {
    return vec2<i32>(mirror(at.x, i32(params.size.x)), mirror(at.y, i32(params.size.y)));
}

// The colour of the filter over a site of the plane: 0 red, 1 green, 2 blue.
fn channel(at: vec2<i32>) -> u32 {
    return params.sites[u32(at.y & 1) * 2u + u32(at.x & 1)];
}

// The linear value of a site of the plane, which is within it: black 0, white 1 and no more.
fn linear_at(at: vec2<i32>) -> f32 {
    let place = at + vec2<i32>(params.area.xy);
    let code = f32(textureLoad(mosaic, place, 0).r);
    let black = params.black[u32(place.y & 1) * 2u + u32(place.x & 1)];
    return min((code - black) / (params.gains.w - black), 1.0);
}

fn plane_at(at: vec2<i32>) -> f32 {
    return textureLoad(plane, mirrored(at), 0).r;
}

fn work_at(at: vec2<i32>) -> vec4<f32> {
    return textureLoad(work, mirrored(at), 0);
}

// What the pass before made at a place, or nothing beyond the edges.
fn work_within(at: vec2<i32>) -> vec4<f32> {
    if (at.x < 0 || at.y < 0 || at.x >= i32(params.size.x) || at.y >= i32(params.size.y)) {
        return vec4<f32>(0.0);
    }
    return textureLoad(work, at, 0);
}

// The step to the next site along a direction: across (along the row) or down.
fn step_of(across: bool) -> vec2<i32> {
    return select(vec2<i32>(0, 1), vec2<i32>(1, 0), across);
}

// Whether the red sites beside a green site are in its row.
fn red_across(at: vec2<i32>) -> bool {
    return channel(vec2<i32>(at.x ^ 1, at.y)) == 0u;
}

fn to_working(colour: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(
        dot(params.row0.xyz, colour),
        dot(params.row1.xyz, colour),
        dot(params.row2.xyz, colour),
        1.0,
    );
}

// `develop::linear` (but for the table) and `develop::balanced`: the mosaic into the plane.
@fragment
fn fs_balance(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let value = linear_at(at);
    let gain = params.gains[channel(at)];
    let least = min(params.gains.x, min(params.gains.y, params.gains.z));
    let most = max(params.gains.x, max(params.gains.y, params.gains.z));
    var balanced = min(value * gain, least);
    if (params.area.z == 1u) {
        balanced = value * gain;
        if (value >= 1.0) {
            var sum = 0.0;
            var count = 0.0;
            for (var down = -1; down <= 1; down++) {
                for (var across = -1; across <= 1; across++) {
                    if (across == 0 && down == 0) {
                        continue;
                    }
                    let beside = mirrored(at + vec2<i32>(across, down));
                    let other = linear_at(beside);
                    if (other < 1.0) {
                        sum += other * params.gains[channel(beside)];
                        count += 1.0;
                    }
                }
            }
            if (count > 0.0) {
                balanced = max(sum / count, gain);
            } else {
                balanced = most;
            }
        }
    }
    return vec4<f32>(balanced, 0.0, 0.0, 1.0);
}

// `demosaic::superpixel`, and the matrix: the target is half the plane.
@fragment
fn fs_superpixel(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let first = vec2<i32>(position.xy) * 2;
    var sums = array<f32, 3>(0.0, 0.0, 0.0);
    for (var site = 0u; site < 4u; site++) {
        let at = first + vec2<i32>(i32(site % 2u), i32(site / 2u));
        sums[params.sites[site]] += textureLoad(plane, at, 0).r;
    }
    return to_working(vec3<f32>(sums[0], sums[1] / 2.0, sums[2]));
}

// The green of `demosaic::directional`, in the red of the target.
@fragment
fn fs_green(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let own = plane_at(at);
    if (channel(at) == 1u) {
        return vec4<f32>(own, 0.0, 0.0, 1.0);
    }
    let west = plane_at(at + vec2<i32>(-1, 0));
    let east = plane_at(at + vec2<i32>(1, 0));
    let north = plane_at(at + vec2<i32>(0, -1));
    let south = plane_at(at + vec2<i32>(0, 1));
    let curve_across = 2.0 * own - plane_at(at + vec2<i32>(-2, 0)) - plane_at(at + vec2<i32>(2, 0));
    let curve_down = 2.0 * own - plane_at(at + vec2<i32>(0, -2)) - plane_at(at + vec2<i32>(0, 2));
    let change_across = abs(west - east) + abs(curve_across);
    let change_down = abs(north - south) + abs(curve_down);
    let across = (west + east) / 2.0 + curve_across / 4.0;
    let down = (north + south) / 2.0 + curve_down / 4.0;
    var green = (across + down) / 2.0;
    if (change_across < change_down) {
        green = across;
    } else if (change_down < change_across) {
        green = down;
    }
    return vec4<f32>(green, 0.0, 0.0, 1.0);
}

// What the colour of a red or a blue site is above its green, of `fs_green`.
fn above(at: vec2<i32>) -> f32 {
    return plane_at(at) - work_at(at).r;
}

// `demosaic::directional`, from the plane and the green of `fs_green`, and the matrix.
@fragment
fn fs_directional(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let own = plane_at(at);
    let green = work_at(at).r;
    let kind = channel(at);
    if (kind == 1u) {
        let across = (above(at + vec2<i32>(-1, 0)) + above(at + vec2<i32>(1, 0))) / 2.0;
        let down = (above(at + vec2<i32>(0, -1)) + above(at + vec2<i32>(0, 1))) / 2.0;
        if (red_across(at)) {
            return to_working(vec3<f32>(own + across, own, own + down));
        }
        return to_working(vec3<f32>(own + down, own, own + across));
    }
    let corners = (above(at + vec2<i32>(-1, -1)) + above(at + vec2<i32>(1, -1))
        + above(at + vec2<i32>(-1, 1)) + above(at + vec2<i32>(1, 1))) / 4.0;
    if (kind == 0u) {
        return to_working(vec3<f32>(own, green, green + corners));
    }
    return to_working(vec3<f32>(green + corners, green, own));
}

// `menon::greens` and the chrominance of `menon::decide`: the green across, the green down,
// and what the site's colour is above each (nothing at a green site).
@fragment
fn fs_menon_greens(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let own = plane_at(at);
    if (channel(at) == 1u) {
        return vec4<f32>(own, own, 0.0, 0.0);
    }
    let across = (plane_at(at + vec2<i32>(-1, 0)) + plane_at(at + vec2<i32>(1, 0))) / 2.0
        + (2.0 * own - plane_at(at + vec2<i32>(-2, 0)) - plane_at(at + vec2<i32>(2, 0))) / 4.0;
    let down = (plane_at(at + vec2<i32>(0, -1)) + plane_at(at + vec2<i32>(0, 1))) / 2.0
        + (2.0 * own - plane_at(at + vec2<i32>(0, -2)) - plane_at(at + vec2<i32>(0, 2))) / 4.0;
    return vec4<f32>(across, down, own - across, own - down);
}

// The gradient of the chrominance across at a place, of `fs_menon_greens`: nothing beyond the
// edges.
fn gradient_across(at: vec2<i32>) -> f32 {
    if (at.x < 0 || at.y < 0 || at.x >= i32(params.size.x) || at.y >= i32(params.size.y)) {
        return 0.0;
    }
    return abs(work_within(at).z - work_at(at + vec2<i32>(2, 0)).z);
}

fn gradient_down(at: vec2<i32>) -> f32 {
    if (at.x < 0 || at.y < 0 || at.x >= i32(params.size.x) || at.y >= i32(params.size.y)) {
        return 0.0;
    }
    return abs(work_within(at).w - work_at(at + vec2<i32>(0, 2)).w);
}

// `menon::decide`: the green that is kept, in the red, and whether it is the one across, in
// the alpha.
@fragment
fn fs_menon_decide(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let sum_across = 3.0 * (gradient_across(at) + gradient_across(at + vec2<i32>(-2, 0)))
        + gradient_across(at + vec2<i32>(0, -2))
        + gradient_across(at + vec2<i32>(-2, -2))
        + gradient_across(at + vec2<i32>(0, 2))
        + gradient_across(at + vec2<i32>(-2, 2))
        + gradient_across(at + vec2<i32>(-1, -1))
        + gradient_across(at + vec2<i32>(-1, 1));
    let sum_down = 3.0 * (gradient_down(at) + gradient_down(at + vec2<i32>(0, -2)))
        + gradient_down(at + vec2<i32>(-2, 0))
        + gradient_down(at + vec2<i32>(-2, -2))
        + gradient_down(at + vec2<i32>(2, 0))
        + gradient_down(at + vec2<i32>(2, -2))
        + gradient_down(at + vec2<i32>(-1, -1))
        + gradient_down(at + vec2<i32>(1, -1));
    let greens = work_within(at);
    if (sum_down >= sum_across) {
        return vec4<f32>(greens.x, 0.0, 0.0, 1.0);
    }
    return vec4<f32>(greens.y, 0.0, 0.0, 0.0);
}

// The first half of `menon::chroma`, from the plane and the green of `fs_menon_decide`: red,
// green and blue, the red and the blue of the green sites made; the direction in the alpha.
@fragment
fn fs_menon_sites(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let own = plane_at(at);
    let decided = work_at(at);
    let green = decided.r;
    let kind = channel(at);
    if (kind == 0u) {
        return vec4<f32>(own, green, 0.0, decided.a);
    }
    if (kind == 2u) {
        return vec4<f32>(0.0, green, own, decided.a);
    }
    // The red sites beside this one are along one direction, the blue ones along the other.
    let to_red = step_of(red_across(at));
    let to_blue = step_of(!red_across(at));
    let red_above = (above(at - to_red) + above(at + to_red)) / 2.0;
    let blue_above = (above(at - to_blue) + above(at + to_blue)) / 2.0;
    return vec4<f32>(green + red_above, green, green + blue_above, decided.a);
}

// What red is above blue at a place, of the pass before.
fn red_above_blue(at: vec2<i32>) -> f32 {
    let colours = work_at(at);
    return colours.r - colours.b;
}

// The second half of `menon::chroma`: the red of the blue sites and the blue of the red ones,
// along the direction that was decided there.
@fragment
fn fs_menon_others(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let colours = work_at(at);
    let kind = channel(at);
    if (kind == 1u) {
        return colours;
    }
    let along = step_of(colours.a > 0.5);
    let mean = (red_above_blue(at - along) + red_above_blue(at + along)) / 2.0;
    if (kind == 2u) {
        return vec4<f32>(colours.b + mean, colours.g, colours.b, colours.a);
    }
    return vec4<f32>(colours.r, colours.g, colours.r - mean, colours.a);
}

// The first step of `menon::refine`: the green of the red and the blue sites.
@fragment
fn fs_refine_green(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let colours = work_at(at);
    let kind = channel(at);
    if (kind == 1u) {
        return colours;
    }
    let along = step_of(colours.a > 0.5);
    let before = work_at(at - along);
    let after = work_at(at + along);
    if (kind == 0u) {
        let mean = ((before.r - before.g) + (colours.r - colours.g) + (after.r - after.g)) / 3.0;
        return vec4<f32>(colours.r, colours.r - mean, colours.b, colours.a);
    }
    let mean = ((before.b - before.g) + (colours.b - colours.g) + (after.b - after.g)) / 3.0;
    return vec4<f32>(colours.r, colours.b - mean, colours.b, colours.a);
}

// The second step: the red and the blue of the green sites, from the refined green.
@fragment
fn fs_refine_sites(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let colours = work_at(at);
    if (channel(at) != 1u) {
        return colours;
    }
    let to_red = step_of(red_across(at));
    let to_blue = step_of(!red_across(at));
    let red_before = work_at(at - to_red);
    let red_after = work_at(at + to_red);
    let blue_before = work_at(at - to_blue);
    let blue_after = work_at(at + to_blue);
    let red_above = ((red_before.r - red_before.g) + (red_after.r - red_after.g)) / 2.0;
    let blue_above = ((blue_before.b - blue_before.g) + (blue_after.b - blue_after.g)) / 2.0;
    return vec4<f32>(colours.g + red_above, colours.g, colours.g + blue_above, colours.a);
}

// The third step, and the matrix: the red of the blue sites and the blue of the red ones.
@fragment
fn fs_refine_others(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let colours = work_at(at);
    let kind = channel(at);
    if (kind == 1u) {
        return to_working(colours.rgb);
    }
    let along = step_of(colours.a > 0.5);
    let mean = (red_above_blue(at - along) + (colours.r - colours.b) + red_above_blue(at + along))
        / 3.0;
    if (kind == 2u) {
        return to_working(vec3<f32>(colours.b + mean, colours.g, colours.b));
    }
    return to_working(vec3<f32>(colours.r, colours.g, colours.r - mean));
}
