//! Blemishes of the beauty layer (spec §13.5 item 6): spots of the skin found by band-passes of
//! the lightness and of a, and each repaired from the skin about it.
//!
//! # Finding
//!
//! The search is within the skin mask (where it is at least ½) shrunk by [`SHRINK`] F, F the
//! face's width; the face skin of §13.5 already leaves out the features grown by 0.02 F, so the
//! search keeps 0.04 F from them. There, for each σ of [`SCALES`] times F, the band-pass
//! `G(σ) * X − G(2σ) * X` is taken of the lightness L, where a dark spot is a local minimum,
//! and of a, where a red spot is a local maximum. The threshold of a band-pass is [`MADS`] times
//! its median absolute deviation (MAD) over the searched skin, and at least a floor ([`FLOOR_L`],
//! [`FLOOR_A`]), since the MAD of smooth skin is so small that the grain of the sensor would pass
//! it. The pixels beyond the threshold (below it in L, above it in a) make 8-connected regions,
//! each a candidate at its weighted centre: dropped where its area is over (0.04 F)²
//! ([`LARGEST`]: a birthmark, a tattoo, a shadow) or where it is more than [`ELONGATION`] times
//! as long as it is wide (a wrinkle, a hair, an edge). A candidate's radius is that of a disc of
//! its area, and at least 2σ.
//!
//! Candidates nearer each other than the larger of their radii are one spot, at the place and of
//! the radius of the strongest (its peak over its threshold), dark where one of them was dark
//! and red where one was red. A dark spot that is not red, of a radius of at least [`MOLE`] F
//! and round (as long as wide within [`ROUND`]) is a mole. Red spots are always kept,
//! `include_dark` keeps the other dark ones too (`red_and_dark` of the beauty layer), and moles
//! are kept only with `include_moles`.
//!
//! # Repairing
//!
//! Within [`REPAIRED`] times a spot's radius, each of L, a and b becomes the low band of the
//! skin about the spot plus the high band of the ring around it. The low band is B2, the
//! Gaussian of σ2 = [`LOW`] F, made of the skin about the disc alone (normalised convolution:
//! the disc's pixels weigh nothing), so that the spot leaves no shadow of itself; the high band
//! is the channel less its Gaussian of σ1 = max(1, [`FINE`] F), read from the ring by mirroring
//! each pixel of the disc across its edge. The change is feathered from the spot's radius, where
//! it is whole, to the edge of the disc, where it is none.

use std::f32::consts::PI;

use crate::{channel, distance_squared, filter, regions, same_size, smoothstep, unit, Plane};

/// The σ of the band-passes, in face widths.
pub const SCALES: [f32; 3] = [0.004, 0.008, 0.016];

/// How far the skin mask is shrunk for the search, in face widths.
pub const SHRINK: f32 = 0.02;

/// The threshold of a band-pass, in its median absolute deviations.
pub const MADS: f32 = 3.5;

/// The side, in face widths, of the square of the largest area of a spot.
pub const LARGEST: f32 = 0.04;

/// The most a spot may be longer than it is wide.
pub const ELONGATION: f32 = 3.0;

/// The least radius of a mole, in face widths. A guess of this round: about 1.8 mm on a face of
/// 150 mm.
pub const MOLE: f32 = 0.012;

/// The most a mole may be longer than it is wide.
pub const ROUND: f32 = 1.5;

/// The least threshold of the band-pass of the lightness. A guess of this round.
pub const FLOOR_L: f32 = 0.008;

/// The least threshold of the band-pass of a. A guess of this round.
pub const FLOOR_A: f32 = 0.004;

/// How far about a spot it is repaired, in its radii.
pub const REPAIRED: f32 = 1.5;

/// σ2 of the low band of a repair, in face widths.
pub const LOW: f32 = 0.015;

/// σ1 of the high band of a repair, in face widths (at least 1 pixel).
pub const FINE: f32 = 0.003;

/// A spot found, in the plane's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    /// Its centre, across.
    pub x: f32,
    /// Its centre, down.
    pub y: f32,
    /// Its radius.
    pub radius: f32,
    /// Whether it was found dark (a minimum of the lightness).
    pub dark: bool,
    /// Whether it is a mole: dark, not red, large and round.
    pub mole: bool,
}

/// The blemishes of a face (§13.5 item 6) in `lab` within `skin` (0..=1, of the size of `lab`),
/// F = `face_width` in the plane's pixels: the red spots, the dark ones too with
/// `include_dark`, and moles only with `include_moles`; strongest first. None where the two
/// planes are not of one size or no skin is left to search.
#[must_use]
pub fn find(
    lab: &Plane<[f32; 3]>,
    skin: &Plane<f32>,
    face_width: f32,
    include_dark: bool,
    include_moles: bool,
) -> Vec<Found> {
    if !same_size(lab, skin) || face_width.is_nan() || face_width <= 0.0 || lab.data.is_empty() {
        return Vec::new();
    }
    let searched = searched(skin, face_width);
    if !searched.contains(&true) {
        return Vec::new();
    }
    let size = (lab.width as usize, lab.height as usize);
    let mut candidates = Vec::new();
    for (index, dark) in [(0, true), (1, false)] {
        let plane = channel(lab, index);
        let (sign, floor) = if dark {
            (-1.0, FLOOR_L)
        } else {
            (1.0, FLOOR_A)
        };
        for &share in &SCALES {
            let sigma = share * face_width;
            let (fine, coarse) = (
                filter::gaussian(&plane, sigma),
                filter::gaussian(&plane, 2.0 * sigma),
            );
            let response: Vec<f32> = fine
                .data
                .iter()
                .zip(&coarse.data)
                .map(|(f, c)| sign * (f - c))
                .collect();
            let scale = Scale {
                sigma,
                face_width,
                dark,
                floor,
            };
            candidates.extend(candidates_of(&response, &searched, size, scale));
        }
    }
    merged(candidates, include_dark, include_moles, face_width)
}

/// A spot of `lab` repaired (§13.5 item 6): `spot` is its centre and radius (x, y, r) in the
/// plane's pixels, F = `face_width`. See the module's notes; nothing beyond [`REPAIRED`] r of
/// the centre changes.
pub fn repair(lab: &mut Plane<[f32; 3]>, spot: (f32, f32, f32), face_width: f32) {
    let (cx, cy, radius) = spot;
    if radius.is_nan() || radius <= 0.0 || face_width.is_nan() || face_width <= 0.0 {
        return;
    }
    let outer = REPAIRED * radius;
    let (sigma2, sigma1) = (
        (LOW * face_width).max(0.75 * radius),
        (FINE * face_width).max(1.0),
    );
    let margin = (2.0 * outer).max(outer + filter::gaussian_reach(sigma2) as f32)
        + filter::gaussian_reach(sigma1) as f32
        + 2.0;
    let span = |centre: f32, side: u32| {
        let side = i64::from(side);
        (
            ((centre - margin).floor() as i64).clamp(0, side) as usize,
            ((centre + margin).ceil() as i64).clamp(0, side) as usize,
        )
    };
    let ((x0, x1), (y0, y1)) = (span(cx, lab.width), span(cy, lab.height));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let (origin, size) = ((x0, y0), (x1 - x0, y1 - y0));
    // The skin about the disc: 1 outside it, 0 within.
    let about = Plane {
        width: size.0 as u32,
        height: size.1 as u32,
        data: (0..size.0 * size.1)
            .map(|i| {
                let (px, py) = place_of(i, origin, size.0);
                if (px - cx).hypot(py - cy) < outer {
                    0.0
                } else {
                    1.0
                }
            })
            .collect(),
    };
    let weights = filter::gaussian(&about, sigma2);
    let bands = [0, 1, 2].map(|index| {
        Bands::of(
            &part(lab, index, origin, size),
            &about,
            &weights,
            sigma1,
            sigma2,
        )
    });
    let stride = lab.width as usize;
    for i in 0..size.0 * size.1 {
        let (px, py) = place_of(i, origin, size.0);
        let rho = (px - cx).hypot(py - cy);
        let weight = 1.0 - smoothstep(radius, outer, rho);
        if rho >= outer || weight <= 0.0 {
            continue;
        }
        // The pixel's mirror across the edge of the disc, in the part's own pixels.
        let (mx, my) = if rho > 1e-3 {
            let k = (2.0 * outer - rho) / rho;
            (cx + (px - cx) * k, cy + (py - cy) * k)
        } else {
            (cx + 2.0 * outer, cy)
        };
        let (sx, sy) = (mx - origin.0 as f32, my - origin.1 as f32);
        let at = (origin.1 + i / size.0) * stride + origin.0 + i % size.0;
        for (value, band) in lab.data[at].iter_mut().zip(&bands) {
            let new = band.low[i] + sample(&band.high, sx, sy);
            *value = (1.0 - weight) * *value + weight * new;
        }
    }
}

/// What a band-pass is of: its σ, the face's width, whether it is of the lightness (dark spots)
/// or of a (red ones), and the floor of its threshold.
#[derive(Clone, Copy)]
struct Scale {
    sigma: f32,
    face_width: f32,
    dark: bool,
    floor: f32,
}

/// A spot before the spots are merged.
#[derive(Clone, Copy)]
struct Candidate {
    x: f32,
    y: f32,
    radius: f32,
    /// Its peak over its threshold.
    strength: f32,
    /// How much longer it is than it is wide.
    elongation: f32,
    dark: bool,
    red: bool,
}

/// The candidates of one band-pass (`response`, made positive where a spot is) over the
/// `searched` pixels of a plane of `size`.
fn candidates_of(
    response: &[f32],
    searched: &[bool],
    size: (usize, usize),
    scale: Scale,
) -> Vec<Candidate> {
    let threshold = threshold(response, searched, scale.floor);
    let over: Vec<bool> = response
        .iter()
        .zip(searched)
        .map(|(&value, &inside)| inside && value > threshold)
        .collect();
    let largest = (LARGEST * scale.face_width).powi(2);
    regions(&over, size.0, size.1)
        .into_iter()
        .filter_map(|region| {
            let area = region.len() as f32;
            if area > largest {
                return None;
            }
            let shape = Shape::of(&region, response, threshold, size.0);
            (shape.elongation <= ELONGATION).then_some(Candidate {
                x: shape.x,
                y: shape.y,
                radius: (area / PI).sqrt().max(2.0 * scale.sigma),
                strength: shape.peak / threshold,
                elongation: shape.elongation,
                dark: scale.dark,
                red: !scale.dark,
            })
        })
        .collect()
}

/// The threshold of a band-pass: [`MADS`] times its median absolute deviation over the searched
/// pixels, and at least `floor`.
fn threshold(response: &[f32], searched: &[bool], floor: f32) -> f32 {
    let mut values: Vec<f32> = response
        .iter()
        .zip(searched)
        .filter_map(|(&value, &inside)| inside.then_some(value))
        .collect();
    let median = middle(&mut values);
    let mut deviations: Vec<f32> = values.iter().map(|value| (value - median).abs()).collect();
    (MADS * middle(&mut deviations)).max(floor)
}

/// The median of `values` (of an even count, the upper of the two in the middle); 0 where there
/// are none. The values are reordered.
fn middle(values: &mut [f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let half = values.len() / 2;
    *values.select_nth_unstable_by(half, f32::total_cmp).1
}

/// The shape of a region of a band-pass.
struct Shape {
    /// Its centre weighed by how far each pixel is beyond the threshold.
    x: f32,
    y: f32,
    /// Its strongest response.
    peak: f32,
    /// The square root of the ratio of its moments along and across its axis, each with a pixel's
    /// own (1/12), so that a line one pixel wide has a width.
    elongation: f32,
}

impl Shape {
    fn of(region: &[usize], response: &[f32], threshold: f32, width: usize) -> Shape {
        let n = region.len() as f64;
        let centre = |p: usize| ((p % width) as f64 + 0.5, (p / width) as f64 + 0.5);
        let (mut weight, mut wx, mut wy, mut mx, mut my, mut peak) =
            (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64, 0.0_f32);
        for &p in region {
            let (x, y) = centre(p);
            let beyond = f64::from(response[p] - threshold);
            weight += beyond;
            wx += beyond * x;
            wy += beyond * y;
            mx += x / n;
            my += y / n;
            peak = peak.max(response[p]);
        }
        let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
        for &p in region {
            let (x, y) = centre(p);
            let (dx, dy) = (x - mx, y - my);
            xx += dx * dx / n;
            xy += dx * dy / n;
            yy += dy * dy / n;
        }
        let (xx, yy) = (xx + 1.0 / 12.0, yy + 1.0 / 12.0);
        let mean = f64::midpoint(xx, yy);
        let spread = (0.25 * (xx - yy).powi(2) + xy * xy).sqrt();
        let elongation = ((mean + spread) / (mean - spread).max(1e-12)).sqrt();
        let (x, y) = if weight > 0.0 {
            (wx / weight, wy / weight)
        } else {
            (mx, my)
        };
        Shape {
            x: x as f32,
            y: y as f32,
            peak,
            elongation: elongation as f32,
        }
    }
}

/// The candidates merged into spots, kinds told and kept as asked; strongest first.
fn merged(
    mut candidates: Vec<Candidate>,
    include_dark: bool,
    include_moles: bool,
    face_width: f32,
) -> Vec<Found> {
    candidates.sort_by(|a, b| b.strength.total_cmp(&a.strength));
    let mut spots: Vec<Candidate> = Vec::new();
    for candidate in candidates {
        let near = spots.iter_mut().find(|spot| {
            (spot.x - candidate.x).hypot(spot.y - candidate.y) < spot.radius.max(candidate.radius)
        });
        if let Some(spot) = near {
            spot.dark |= candidate.dark;
            // A weak, displaced chroma halo around a dominant dark peak
            // should not reclassify a brown mole as a red blemish.
            let aligned = (spot.x - candidate.x).hypot(spot.y - candidate.y)
                <= 0.5 * spot.radius.min(candidate.radius);
            let comparable = (0.6..=1.67).contains(&(candidate.radius / spot.radius));
            spot.red |=
                candidate.red && aligned && comparable && candidate.strength >= 0.7 * spot.strength;
        } else {
            spots.push(candidate);
        }
    }
    spots
        .into_iter()
        .filter_map(|spot| {
            let mole = spot.dark
                && !spot.red
                && spot.radius >= MOLE * face_width
                && spot.elongation <= ROUND;
            let kept = if mole {
                include_moles
            } else {
                spot.red || include_dark
            };
            kept.then_some(Found {
                x: spot.x,
                y: spot.y,
                radius: spot.radius,
                dark: spot.dark,
                mole,
            })
        })
        .collect()
}

/// Where blemishes are sought: within `skin` (at least ½), at least [`SHRINK`] F from what is
/// not skin and from beyond the plane's edges.
fn searched(skin: &Plane<f32>, face_width: f32) -> Vec<bool> {
    let (width, height) = (skin.width as usize, skin.height as usize);
    let outside: Vec<bool> = skin.data.iter().map(|&m| unit(m) < 0.5).collect();
    let distance = distance_squared(&outside, width, height);
    let shrink = SHRINK * face_width;
    let least = shrink * shrink;
    (0..width * height)
        .map(|i| {
            let (x, y) = (i % width, i / width);
            let edge = (x + 1).min(y + 1).min(width - x).min(height - y) as f32;
            !outside[i] && distance[i] >= least && edge * edge >= least
        })
        .collect()
}

/// The centre, in the plane's pixels, of sample `i` of a part `width` wide at `origin`.
fn place_of(i: usize, origin: (usize, usize), width: usize) -> (f32, f32) {
    (
        (origin.0 + i % width) as f32 + 0.5,
        (origin.1 + i / width) as f32 + 0.5,
    )
}

/// Channel `index` of the part of `lab` of `size` at `origin`.
fn part(
    lab: &Plane<[f32; 3]>,
    index: usize,
    origin: (usize, usize),
    size: (usize, usize),
) -> Plane<f32> {
    let stride = lab.width as usize;
    let mut data = Vec::with_capacity(size.0 * size.1);
    for y in origin.1..origin.1 + size.1 {
        data.extend(
            lab.data[y * stride + origin.0..][..size.0]
                .iter()
                .map(|pixel| pixel[index]),
        );
    }
    Plane {
        width: size.0 as u32,
        height: size.1 as u32,
        data,
    }
}

/// The two bands of a channel of a part that a repair takes.
struct Bands {
    /// The low band of the skin about the disc.
    low: Vec<f32>,
    /// The high band.
    high: Plane<f32>,
}

impl Bands {
    /// Of `channel`, with `about` (1 outside the disc) and its Gaussian `weights` of σ2.
    fn of(
        channel: &Plane<f32>,
        about: &Plane<f32>,
        weights: &Plane<f32>,
        sigma1: f32,
        sigma2: f32,
    ) -> Bands {
        let outside: Vec<f32> = channel
            .data
            .iter()
            .zip(&about.data)
            .map(|(value, keep)| value * keep)
            .collect();
        let count: f32 = about.data.iter().sum();
        let ring = if count > 0.0 {
            outside.iter().sum::<f32>() / count
        } else {
            0.0
        };
        let blurred = filter::gaussian(
            &Plane {
                width: channel.width,
                height: channel.height,
                data: outside,
            },
            sigma2,
        );
        let low = blurred
            .data
            .iter()
            .zip(&weights.data)
            .map(|(sum, weight)| if *weight > 1e-6 { sum / weight } else { ring })
            .collect();
        let smooth = filter::gaussian(channel, sigma1);
        let high = Plane {
            width: channel.width,
            height: channel.height,
            data: channel
                .data
                .iter()
                .zip(&smooth.data)
                .map(|(value, smooth)| value - smooth)
                .collect(),
        };
        Bands { low, high }
    }
}

/// A plane read bilinearly at (x, y) of its own pixels (pixel centres at i + ½), the nearest
/// edge sample beyond its edges.
fn sample(plane: &Plane<f32>, x: f32, y: f32) -> f32 {
    let (width, height) = (plane.width as usize, plane.height as usize);
    let fx = (x - 0.5).clamp(0.0, (width - 1) as f32);
    let fy = (y - 0.5).clamp(0.0, (height - 1) as f32);
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
    let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
    let at = |x: usize, y: usize| plane.data[y * width + x];
    (1.0 - ay) * ((1.0 - ax) * at(x0, y0) + ax * at(x1, y0))
        + ay * ((1.0 - ax) * at(x0, y1) + ax * at(x1, y1))
}
