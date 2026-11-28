// The developing of a mosaic on the card: the stages of `develop.rs` and of `demosaic/`, each a
// pass that is drawn over the whole of its target, with the same arithmetic in the same order.
// Every texture is read by the places of its texels (`textureLoad`): nothing is filtered.
//
// A site beyond an edge is read as in a mirror laid on the outer row or column (`mirror`), as
// on the processor; the sums that decide the direction of Menon's demosaicing take what is
// beyond an edge as nothing (`work_within`), as there. Behind X-Trans, whose period a mirror
// does not keep, a site so read is of the colour of the site that is read (`channel_at`).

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
    // The width and the height of the plane (of the area), and whether it is behind X-Trans
    // (1) or a Bayer pattern (0).
    size: vec4<u32>,
    // Behind X-Trans, the colours of the 36 sites of the pattern of the plane, row after row,
    // two bits a site from the lowest, sixteen sites a word.
    xtrans: vec4<u32>,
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

// The colour of the filter over a site of the plane, which is within it: 0 red, 1 green,
// 2 blue.
fn channel(at: vec2<i32>) -> u32 {
    if (params.size.z == 1u) {
        let site = u32(at.y % 6) * 6u + u32(at.x % 6);
        return (params.xtrans[site / 16u] >> ((site % 16u) * 2u)) & 3u;
    }
    return params.sites[u32(at.y & 1) * 2u + u32(at.x & 1)];
}

// The colour of the site that `plane_at` reads for a place, which may be beyond the edges.
fn channel_at(at: vec2<i32>) -> u32 {
    return channel(mirrored(at));
}

// The linear value of a site of the plane, which is within it: black 0, white 1 and no more.
// A code at the white or above it is 1 exactly, as its quotient of 1 or more is made 1 on the
// processor: the card divides only to within a few units in the last place (2.5 by WGSL), so
// that a full site could come out a part in ten million below 1, which `fs_balance` would not
// take for full.
fn linear_at(at: vec2<i32>) -> f32 {
    let place = at + vec2<i32>(params.area.xy);
    let code = f32(textureLoad(mosaic, place, 0).r);
    if (code >= params.gains.w) {
        return 1.0;
    }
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

// ---------------------------------------------------------------------------------------------
// Behind X-Trans: `demosaic::cells` and `demosaic::xtrans`, step for step.

// The least change of a direction, in its weight (`xtrans::EVEN`).
const EVEN: f32 = 1e-4;

// The least difference of green between two sites, in the weight of one in the colour of the
// other (`xtrans::SIMILAR`).
const SIMILAR: f32 = 1e-2;

// `xtrans::cells`, and the matrix: the target is a third of the plane.
@fragment
fn fs_xtrans_cells(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let first = vec2<i32>(position.xy) * 3;
    var sums = array<f32, 3>(0.0, 0.0, 0.0);
    var counts = array<f32, 3>(0.0, 0.0, 0.0);
    for (var site = 0; site < 9; site++) {
        let at = first + vec2<i32>(site % 3, site / 3);
        let kind = channel(at);
        sums[kind] += textureLoad(plane, at, 0).r;
        counts[kind] += 1.0;
    }
    return to_working(vec3<f32>(
        sums[0] / max(counts[0], 1.0),
        sums[1] / max(counts[1], 1.0),
        sums[2] / max(counts[2], 1.0),
    ));
}

// `xtrans::nearest`: the nearest green along a step from a site, more than `after` steps
// away, its value in x and its steps in y; no steps (0) where there is none within six.
fn nearest_green(at: vec2<i32>, toward: vec2<i32>, after: i32) -> vec2<f32> {
    for (var steps = after + 1; steps <= 6; steps++) {
        let along = at + toward * steps;
        if (channel_at(along) == 1u) {
            return vec2<f32>(plane_at(along), f32(steps));
        }
    }
    return vec2<f32>(0.0, 0.0);
}

// `xtrans::texture`: the mean of the differences between the neighbouring sites along a step
// that are of one colour, both within two sites of a site.
fn xtrans_texture(at: vec2<i32>, toward: vec2<i32>) -> f32 {
    var sum = 0.0;
    var count = 0.0;
    for (var down = -2; down <= 2; down++) {
        for (var across = -2; across <= 2; across++) {
            let one = at + vec2<i32>(across, down);
            let two = one + toward;
            if (abs(two.x - at.x) > 2 || abs(two.y - at.y) > 2) {
                continue;
            }
            if (channel_at(one) == channel_at(two)) {
                sum += abs(plane_at(one) - plane_at(two));
                count += 1.0;
            }
        }
    }
    if (count > 0.0) {
        return sum / count;
    }
    return 0.0;
}

// `xtrans::cubic`: the value at 0 of the cubic through four points, their places in
// `places` and their values in `values`.
fn cubic(places: vec4<f32>, values: vec4<f32>) -> f32 {
    var place = places;
    var value = values;
    var sum = 0.0;
    for (var one = 0; one < 4; one++) {
        var term = value[one];
        for (var other = 0; other < 4; other++) {
            if (other != one) {
                term *= -place[other] / (place[one] - place[other]);
            }
        }
        sum += term;
    }
    return sum;
}

// `xtrans::toward` and the weight of `xtrans::green_at`: the estimate of green along a
// direction, times its weight, in x, and its weight in y; none (0) where a way of it has no
// green.
fn green_toward(at: vec2<i32>, toward: vec2<i32>) -> vec2<f32> {
    let ahead = nearest_green(at, toward, 0);
    let behind = nearest_green(at, -toward, 0);
    if (ahead.y == 0.0 || behind.y == 0.0) {
        return vec2<f32>(0.0, 0.0);
    }
    var change = abs(ahead.x - behind.x) + xtrans_texture(at, toward);
    let ahead_far = nearest_green(at, toward, i32(ahead.y));
    let behind_far = nearest_green(at, -toward, i32(behind.y));
    var estimate = (ahead.x * behind.y + behind.x * ahead.y) / (ahead.y + behind.y);
    if (ahead_far.y != 0.0 && behind_far.y != 0.0) {
        change += abs(ahead_far.x - ahead.x) + abs(behind_far.x - behind.x);
        estimate = cubic(
            vec4<f32>(ahead.y, ahead_far.y, -behind.y, -behind_far.y),
            vec4<f32>(ahead.x, ahead_far.x, behind.x, behind_far.x),
        );
    }
    let apart = EVEN + change;
    let weight = 1.0 / (apart * apart);
    return vec2<f32>(weight * estimate, weight);
}

// `xtrans::green`, in the red of the target.
@fragment
fn fs_xtrans_green(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let own = textureLoad(plane, at, 0).r;
    if (channel(at) == 1u) {
        return vec4<f32>(own, 0.0, 0.0, 1.0);
    }
    let across = green_toward(at, vec2<i32>(1, 0));
    let down = green_toward(at, vec2<i32>(0, 1));
    let falling = green_toward(at, vec2<i32>(1, 1));
    let rising = green_toward(at, vec2<i32>(1, -1));
    let sum = across.x + down.x + falling.x + rising.x;
    let weights = across.y + down.y + falling.y + rising.y;
    var green = own;
    if (weights > 0.0) {
        green = sum / weights;
    }
    return vec4<f32>(green, 0.0, 0.0, 1.0);
}

// `xtrans::above`: what a colour is above the green of `fs_xtrans_green` about a site, weighed.
fn xtrans_above(at: vec2<i32>, wanted: u32) -> f32 {
    let here = textureLoad(work, at, 0).r;
    var sum = 0.0;
    var weights = 0.0;
    for (var down = -2; down <= 2; down++) {
        for (var across = -2; across <= 2; across++) {
            let place = mirrored(at + vec2<i32>(across, down));
            if (channel(place) != wanted) {
                continue;
            }
            let green = textureLoad(work, place, 0).r;
            let apart = SIMILAR + abs(green - here);
            let near = f32(1 + across * across + down * down);
            let weight = 1.0 / (near * apart * apart);
            sum += weight * (textureLoad(plane, place, 0).r - green);
            weights += weight;
        }
    }
    if (weights > 0.0) {
        return sum / weights;
    }
    return 0.0;
}

// `demosaic::xtrans`, from the plane and the green of `fs_xtrans_green`, and the matrix.
@fragment
fn fs_xtrans(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let own = textureLoad(plane, at, 0).r;
    let green = textureLoad(work, at, 0).r;
    let kind = channel(at);
    var red = own;
    var blue = own;
    if (kind != 0u) {
        red = green + xtrans_above(at, 0u);
    }
    if (kind != 2u) {
        blue = green + xtrans_above(at, 2u);
    }
    return to_working(vec3<f32>(red, green, blue));
}
