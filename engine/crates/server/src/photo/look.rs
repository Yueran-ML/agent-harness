//! `photo.look` (`PROTOCOL.md`, The agent's look at photos): a part of a photo as the Photo page
//! shows it, for the agent to see, at its own pixels where it asks.
//!
//! The part is drawn apart from the monitors by the prober's drawer ([`super::Prober`]), through
//! the output transform of the project (`Output::Shown`), and answered as a PNG of R'G'B' of 16
//! bits a channel (8 where it is asked), with what its values are, channel by channel: the least,
//! the mean and the most of them, and the shares of its pixels clipped to black and to white.
//!
//! - **The area** is in pixels of the output, the photo as its version frames it (what a 1:1 view
//!   and an export show): the whole photo where none is asked, and within the photo where one
//!   reaches past its edges.
//! - **The scale** is pixels drawn to a pixel of the output: 1 where an area is asked, else the
//!   whole photo fitted to [`FITTED`] on its longer side (never made larger), at most
//!   [`MOST_SCALE`]. What is drawn is at most [`MOST_SIDE`] pixels on a side: a scale that would
//!   draw more is made smaller until it fits, and the answer says the scale drawn.
//! - **The version** is the current one, or the one asked (a place in its versions), drawn as the
//!   project would draw it were it current; nothing of the project is changed.
//!
//! The drawing and the reading back hold the card; the PNG is made after it is let go. All of it
//! is done off the async thread.

use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use columbina_model::Project;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::draw::{photo_of, Output, Request};
use super::geometry::{self, Area};
use super::Prober;
use crate::probe::drawing;
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};

/// The most pixels on a side of what `photo.look` draws.
pub const MOST_SIDE: u32 = 2048;

/// The longer side that the whole of a photo is fitted to where no scale is asked.
pub const FITTED: u32 = 1024;

/// The most pixels drawn to a pixel of the output.
pub const MOST_SCALE: f64 = 8.0;

/// What `photo.look` takes, as its params show it in a refusal.
const TAKES: &str = r#"{"photo": "p1", "area"?: {"x": 0, "y": 0, "width": 512, "height": 512}, "scale"?: 1, "bits"?: 16 | 8, "version"?: 0}"#;

/// Half a code of 16 bits: a value nearer 0 than this is written 0; such a value is clipped at
/// black.
const HALF_CODE: f64 = 0.5 / 65535.0;

/// The least value clipped at white: a step of a half float below 1. The part is drawn in half
/// floats, which a card may round towards 0 as it writes them, so that a white comes back a step
/// below 1 where its arithmetic lands a hair below (written 65503 at 16 bits, not 65535).
const WHITE: f64 = 1.0 - 1.0 / 2048.0;

/// An area of the output asked for, in whole pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaAsked {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The params of `photo.look`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    pub photo: String,
    #[serde(default)]
    pub area: Option<AreaAsked>,
    #[serde(default)]
    pub scale: Option<f64>,
    #[serde(default = "sixteen")]
    pub bits: u8,
    #[serde(default)]
    pub version: Option<usize>,
}

fn sixteen() -> u8 {
    16
}

/// A refusal of params of `photo.look`, for `reason`.
fn refused(reason: &str, message: String) -> Fault {
    Fault::params(message).with_data(json!({ "reason": reason }))
}

impl Asked {
    /// The params of `photo.look`.
    ///
    /// # Errors
    /// They are not what it takes (`-32602`): bits that are neither 16 nor 8 (`bits`), a scale
    /// that is not more than 0 and at most [`MOST_SCALE`] (`scale`), or an area of no width or
    /// no height (`area`).
    pub fn read(params: Option<&RawValue>) -> Result<Asked, Fault> {
        let asked: Asked = rpc::params("photo.look", TAKES, params)?;
        if !matches!(asked.bits, 8 | 16) {
            return Err(refused(
                "bits",
                format!("a look is of 16 or 8 bits a channel, not {}", asked.bits),
            ));
        }
        if let Some(scale) = asked.scale {
            if !(scale.is_finite() && scale > 0.0 && scale <= MOST_SCALE) {
                return Err(refused(
                    "scale",
                    format!(
                        "a look is drawn at a scale above 0, at most {MOST_SCALE}, not {scale}"
                    ),
                ));
            }
        }
        if let Some(area) = asked.area {
            if area.width == 0 || area.height == 0 {
                return Err(refused(
                    "area",
                    "an area of a look is a pixel wide and high at least".to_owned(),
                ));
            }
        }
        Ok(asked)
    }
}

/// What is drawn of a photo: the area of its output, the scale, and the area of the grid (the
/// output made `scale` times as large, [`geometry::grid`]) that is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub area: Area,
    pub scale: f64,
    pub drawn: Area,
}

/// `value` as a whole number from 0 to `most`; 0 where it is not a number.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held within 0 and a u32 above"
)]
fn whole(value: f64, most: u32) -> u32 {
    if value.is_finite() {
        value.clamp(0.0, f64::from(most)) as u32
    } else {
        0
    }
}

/// The pixels of the grid of `grid` pixels that `area` of the output covers at `scale`: from the
/// pixel that its left and top edges fall in to the one that its right and bottom edges fall in,
/// a pixel each way at least and at most [`MOST_SIDE`].
fn scaled(area: Area, scale: f64, grid: (u32, u32)) -> Area {
    let low = |at: u32| (f64::from(at) * scale).floor();
    let high = |at: u32| (f64::from(at) * scale).ceil();
    let x = whole(low(area.x), grid.0.saturating_sub(1));
    let y = whole(low(area.y), grid.1.saturating_sub(1));
    let right = whole(high(area.x.saturating_add(area.width)), grid.0).max(x + 1);
    let bottom = whole(high(area.y.saturating_add(area.height)), grid.1).max(y + 1);
    Area {
        x,
        y,
        width: (right - x).min(MOST_SIDE),
        height: (bottom - y).min(MOST_SIDE),
    }
}

/// What `asked` draws of a photo of `output` pixels.
///
/// # Errors
/// The area asked is not on the photo (`-32602`, `area`).
pub fn planned(output: (u32, u32), asked: &Asked) -> Result<Plan, Fault> {
    let output = (output.0.max(1), output.1.max(1));
    let area = match asked.area {
        Some(given) => Area {
            x: given.x,
            y: given.y,
            width: given.width,
            height: given.height,
        }
        .within(output)
        .ok_or_else(|| {
            refused(
                "area",
                format!(
                    "the area {}×{} at {}, {} is not on the photo, of {}×{} pixels",
                    given.width, given.height, given.x, given.y, output.0, output.1
                ),
            )
        })?,
        None => Area::whole(output),
    };
    let asked_scale = asked.scale.unwrap_or_else(|| {
        if asked.area.is_some() {
            1.0
        } else {
            (f64::from(FITTED) / f64::from(output.0.max(output.1))).min(1.0)
        }
    });
    let most = f64::from(MOST_SIDE);
    let scale = asked_scale
        .min(most / f64::from(area.width))
        .min(most / f64::from(area.height));
    let drawn = scaled(area, scale, geometry::grid(output, scale));
    Ok(Plan { area, scale, drawn })
}

/// The shares of the pixels of a picture whose values are clipped, channel by channel.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Clipped {
    /// At black: written 0.
    pub shadows: [f64; 3],
    /// At white: within a step of a half float of 1 ([`WHITE`]).
    pub highlights: [f64; 3],
}

/// What the values of a picture are, channel by channel (R, G, B), each held to 0..1 as its PNG
/// holds it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Stats {
    pub min: [f64; 3],
    pub mean: [f64; 3],
    pub max: [f64; 3],
    pub clipped: Clipped,
}

/// `value` to a millionth.
fn rounded(value: f64) -> f64 {
    (value * 1e6).round() / 1e6
}

/// The stats of a picture of `rgba`: R, G, B and alpha in floats, pixel after pixel (the alpha
/// left out). A value that is not a number is taken as 0. A value is clipped at black where it is
/// written 0 at 16 bits, and at white where it is within a step of a half float of 1
/// ([`WHITE`]).
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    reason = "a count of pixels, at most 2048 × 2048"
)]
pub fn stats_of(rgba: &[f32]) -> Stats {
    let pixels = rgba.as_chunks::<4>().0;
    let mut least = [f64::INFINITY; 3];
    let mut most = [f64::NEG_INFINITY; 3];
    let mut sum = [0.0_f64; 3];
    let mut black = [0_u64; 3];
    let mut white = [0_u64; 3];
    for pixel in pixels {
        for (channel, raw) in pixel[..3].iter().enumerate() {
            let raw = f64::from(*raw);
            let value = if raw.is_nan() {
                0.0
            } else {
                raw.clamp(0.0, 1.0)
            };
            least[channel] = least[channel].min(value);
            most[channel] = most[channel].max(value);
            sum[channel] += value;
            if value < HALF_CODE {
                black[channel] += 1;
            }
            if value >= WHITE {
                white[channel] += 1;
            }
        }
    }
    let count = pixels.len().max(1) as f64;
    let of =
        |values: [f64; 3]| values.map(|value| rounded(if value.is_finite() { value } else { 0.0 }));
    let share = |counts: [u64; 3]| counts.map(|n| rounded(n as f64 / count));
    Stats {
        min: of(least),
        mean: of(sum.map(|total| total / count)),
        max: of(most),
        clipped: Clipped {
            shadows: share(black),
            highlights: share(white),
        },
    }
}

/// `value` as the nearest code of `most`, held to 0..1; 0 where it is not a number.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to 0..most, at most 65535"
)]
fn code(value: f32, most: f32) -> u16 {
    if value.is_nan() {
        0
    } else {
        (value.clamp(0.0, 1.0) * most).round() as u16
    }
}

/// A PNG of R'G'B' of `bits` (16 or 8) a channel, `width` × `height` pixels of `rgba` (R, G, B
/// and alpha in floats, row after row; the alpha left out, each value held to 0..1 and made the
/// nearest code; the samples of 16 bits big-endian, as a PNG holds them).
///
/// # Errors
/// The PNG cannot be made (`-32004`, `draw`), as of pixels that are not `width` × `height`.
pub fn png_of(width: u32, height: u32, rgba: &[f32], bits: u8) -> Result<Vec<u8>, Fault> {
    let pixels = rgba.as_chunks::<4>().0;
    let (depth, most) = if bits == 8 {
        (png::BitDepth::Eight, 255.0)
    } else {
        (png::BitDepth::Sixteen, 65535.0)
    };
    let mut samples = Vec::with_capacity(pixels.len() * if bits == 8 { 3 } else { 6 });
    for pixel in pixels {
        for value in &pixel[..3] {
            let written = code(*value, most);
            if bits == 8 {
                samples.push(u8::try_from(written).unwrap_or(u8::MAX));
            } else {
                samples.extend_from_slice(&written.to_be_bytes());
            }
        }
    }
    let cannot = |error: png::EncodingError| drawing(&format!("cannot make a PNG: {error}"));
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(depth);
    let mut writer = encoder.write_header().map_err(cannot)?;
    writer.write_image_data(&samples).map_err(cannot)?;
    writer.finish().map_err(cannot)?;
    Ok(png)
}

/// `project` as it draws version `version` of photo `photo` (its current version where none is
/// asked, or that one), and the place of that version.
///
/// # Errors
/// There is no such photo (`-32602`, `missing`), or no such version (`version`).
fn of_version(
    project: &Arc<Project>,
    photo: &str,
    version: Option<usize>,
) -> Result<(Arc<Project>, usize), Fault> {
    let (found, _) = photo_of(project, photo)?;
    let Some(asked) = version.filter(|asked| *asked != found.version) else {
        return Ok((Arc::clone(project), found.version));
    };
    if asked >= found.versions.len() {
        return Err(refused(
            "version",
            format!(
                "photo {photo} has {} versions, numbered from 0: there is no version {asked}",
                found.versions.len()
            ),
        ));
    }
    let mut chosen = Project::clone(project);
    let at = chosen
        .photos
        .iter()
        .position(|candidate| candidate.id == found.id)
        .expect("found above");
    chosen.photos[at].version = asked;
    Ok((Arc::new(chosen), asked))
}

/// What `photo.look` answers of `project`: the part of photo `asked.photo` that `asked` names,
/// drawn by `prober` as the Photo page shows it, `{"photo", "version", "width", "height", "area",
/// "scale", "bits", "png", "stats"}`. This blocks.
///
/// # Errors
/// There is no such photo or version (`-32602`, `missing`, `version`), the area is not on the
/// photo (`area`), its picture cannot be read (`-32002`), or the card cannot draw it or make its
/// PNG (`-32004`, `draw`).
pub fn looked(prober: &Prober, project: &Arc<Project>, asked: &Asked) -> Result<Value, Fault> {
    let (drawn_project, version) = of_version(project, &asked.photo, asked.version)?;
    prober.read(&drawn_project, &asked.photo)?;
    let (plan, size, rgba) = prober.with(|drawer| {
        let output = drawer.output_size(&drawn_project, &asked.photo)?;
        let plan = planned(output, asked)?;
        let drawn = drawer.draw(
            &drawn_project,
            &Request {
                area: Some(plan.drawn),
                output: Output::Shown,
                ..Request::whole(&asked.photo, plan.scale)
            },
        )?;
        let size = drawn.target.size();
        let rgba = drawn
            .target
            .read_floats()
            .map_err(|error| drawing(&error.to_string()))?;
        Ok((plan, size, rgba))
    })?;
    let png = png_of(size.0, size.1, &rgba, asked.bits)?;
    Ok(json!({
        "photo": asked.photo,
        "version": version,
        "width": size.0,
        "height": size.1,
        "area": plan.area,
        "scale": plan.scale,
        "bits": asked.bits,
        "png": STANDARD.encode(png),
        "stats": stats_of(&rgba),
    }))
}

/// Whether `method` is this module's: `photo.look`.
#[must_use]
pub fn is_method(method: &str) -> bool {
    method == "photo.look"
}

/// `photo.look`, of the project as it is now, drawn on a blocking thread.
///
/// # Errors
/// As [`Asked::read`] and [`looked`] refuse it.
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    _kind: Kind,
    id: &RawValue,
    _method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked = Asked::read(params)?;
    let project = crate::session::snapshot(engine).await;
    let prober = Arc::clone(engine.prober());
    let result = tokio::task::spawn_blocking(move || looked(&prober, &project, &asked))
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))??;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

#[cfg(test)]
mod tests {
    //! Bounds that were guesses until the tests ran, all here:
    //!
    //! | bound | what |
    //! |---|---|
    //! | `0.02` | how far the mean and the clipped shares of a picture half black and half white, drawn through the output transform of a project of `DaVinci YRGB`, are from a half (measured at the first run: a mean of 0.499756 and a share of 0.5 at black; at white 0, its white drawn a step of a half float below 1, until such a white was taken as clipped) |
    //! | `0.01` | how far its darkest value is from 0, and its brightest from 1 (measured: 0, and 0.999512, a step of a half float below 1) |

    use super::*;
    use crate::grading::LutPlaces;

    /// The tolerance of the halves of a picture half black and half white (measured).
    const HALVES: f64 = 0.02;
    /// The tolerance of its ends (measured).
    const ENDS: f64 = 0.01;

    fn raw(params: &Value) -> Box<RawValue> {
        RawValue::from_string(params.to_string()).unwrap()
    }

    fn asked(params: &Value) -> Asked {
        Asked::read(Some(&raw(params))).unwrap()
    }

    fn reason(params: &Value) -> Value {
        Asked::read(Some(&raw(params))).unwrap_err().data.unwrap()["reason"].clone()
    }

    fn area(x: u32, y: u32, width: u32, height: u32) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    /// What a PNG says of itself and its samples: its size, its bit depth, its colour type and
    /// its bytes.
    fn decoded(png: &[u8]) -> ((u32, u32), png::BitDepth, png::ColorType, Vec<u8>) {
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder.read_info().unwrap();
        let mut samples = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut samples).unwrap();
        let info = reader.info();
        (
            (info.width, info.height),
            info.bit_depth,
            info.color_type,
            samples,
        )
    }

    #[test]
    fn a_look_is_asked_at_16_bits_unless_8_are_asked_and_refused_otherwise() {
        let plain = asked(&json!({"photo": "p1"}));
        assert_eq!(
            plain,
            Asked {
                photo: "p1".into(),
                area: None,
                scale: None,
                bits: 16,
                version: None,
            }
        );
        let given = asked(&json!({
            "photo": "p1", "area": {"x": 10, "y": 20, "width": 30, "height": 40},
            "scale": 2, "bits": 8, "version": 1,
        }));
        assert_eq!(
            given.area,
            Some(AreaAsked {
                x: 10,
                y: 20,
                width: 30,
                height: 40
            })
        );
        assert_eq!((given.bits, given.version), (8, Some(1)));
        assert_eq!(reason(&json!({"photo": "p1", "bits": 12})), "bits");
        assert_eq!(reason(&json!({"photo": "p1", "scale": 0})), "scale");
        assert_eq!(reason(&json!({"photo": "p1", "scale": 9})), "scale");
        assert_eq!(
            reason(&json!({"photo": "p1", "area": {"x": 0, "y": 0, "width": 0, "height": 5}})),
            "area"
        );
        for wrong in [
            json!({}),
            json!({"photo": "p1", "colour": true}),
            json!({"photo": "p1", "area": {"x": -1, "y": 0, "width": 5, "height": 5}}),
        ] {
            let fault = Asked::read(Some(&raw(&wrong))).unwrap_err();
            assert_eq!(fault.code, rpc::INVALID_PARAMS, "{wrong}");
        }
    }

    #[test]
    fn a_whole_photo_is_fitted_to_1024_and_an_area_is_drawn_at_its_pixels() {
        // Fitted, never made larger.
        let whole = planned((4096, 2048), &asked(&json!({"photo": "p1"}))).unwrap();
        assert_eq!(
            (whole.area, whole.drawn),
            (area(0, 0, 4096, 2048), area(0, 0, 1024, 512))
        );
        assert!((whole.scale - 0.25).abs() < 1e-12);
        let small = planned((800, 600), &asked(&json!({"photo": "p1"}))).unwrap();
        assert_eq!(small.drawn, area(0, 0, 800, 600));
        assert!((small.scale - 1.0).abs() < 1e-12);
        // An area at 1, or at the scale asked, its edges where they fall on the grid.
        let part = json!({"photo": "p1", "area": {"x": 100, "y": 50, "width": 300, "height": 200}});
        let at_one = planned((4096, 2048), &asked(&part)).unwrap();
        assert_eq!(at_one.drawn, area(100, 50, 300, 200));
        assert!((at_one.scale - 1.0).abs() < 1e-12);
        let mut halved = part.clone();
        halved["scale"] = json!(0.5);
        let at_half = planned((4096, 2048), &asked(&halved)).unwrap();
        assert_eq!(at_half.drawn, area(50, 25, 150, 100));
        assert_eq!(at_half.area, area(100, 50, 300, 200));
    }

    #[test]
    fn an_area_past_the_edges_is_cut_to_the_photo_and_one_off_it_is_refused() {
        let past = asked(
            &json!({"photo": "p1", "area": {"x": 700, "y": 500, "width": 300, "height": 300}}),
        );
        let plan = planned((800, 600), &past).unwrap();
        assert_eq!(
            (plan.area, plan.drawn),
            (area(700, 500, 100, 100), area(700, 500, 100, 100))
        );
        let off =
            asked(&json!({"photo": "p1", "area": {"x": 800, "y": 0, "width": 10, "height": 10}}));
        let fault = planned((800, 600), &off).unwrap_err();
        assert_eq!(fault.data.unwrap()["reason"], "area");
    }

    #[test]
    fn a_look_larger_than_2048_on_a_side_is_drawn_smaller_until_it_fits() {
        let wide =
            asked(&json!({"photo": "p1", "area": {"x": 0, "y": 0, "width": 4096, "height": 1024}}));
        let plan = planned((8192, 4096), &wide).unwrap();
        assert!((plan.scale - 0.5).abs() < 1e-12);
        assert_eq!(plan.drawn, area(0, 0, 2048, 512));
        let enlarged = asked(&json!({
            "photo": "p1", "area": {"x": 0, "y": 0, "width": 512, "height": 256}, "scale": 8,
        }));
        let plan = planned((8192, 4096), &enlarged).unwrap();
        assert!((plan.scale - 4.0).abs() < 1e-12);
        assert_eq!(plan.drawn, area(0, 0, 2048, 1024));
        for side in [plan.drawn.width, plan.drawn.height] {
            assert!(side <= MOST_SIDE);
        }
    }

    #[test]
    fn the_stats_of_a_picture_are_its_least_mean_and_most_and_its_clipped_shares() {
        let rgba = [
            0.0, 0.5, 1.0, 1.0, 1.0, 0.5, 0.0, 1.0, 0.25, 0.5, 2.0, 1.0, 0.75, 0.5, -1.0, 0.0,
        ];
        let stats = stats_of(&rgba);
        assert_eq!(
            stats,
            Stats {
                min: [0.0, 0.5, 0.0],
                mean: [0.5, 0.5, 0.5],
                max: [1.0, 0.5, 1.0],
                clipped: Clipped {
                    shadows: [0.25, 0.0, 0.5],
                    highlights: [0.25, 0.0, 0.5],
                },
            }
        );
        // A white that a card wrote a step of a half float below 1 is clipped; a value below
        // that is not.
        let below = stats_of(&[1.0 - 1.0 / 2048.0, 1.0 - 1.0 / 1024.0, 1.0, 1.0]);
        assert_eq!(below.clipped.highlights, [1.0, 0.0, 1.0]);
        // No pixel: nothing, rather than what is not a number.
        let none = stats_of(&[]);
        assert_eq!(none.min, [0.0; 3]);
        assert_eq!(none.clipped.highlights, [0.0; 3]);
    }

    #[test]
    fn a_png_is_of_rgb_of_16_bits_big_endian_or_of_8_bits() {
        let rgba = [0.5, 0.0, 1.0, 1.0, 2.0, -1.0, 0.25, 0.0];
        let (size, depth, colour, samples) = decoded(&png_of(2, 1, &rgba, 16).unwrap());
        assert_eq!(
            (size, depth, colour),
            ((2, 1), png::BitDepth::Sixteen, png::ColorType::Rgb)
        );
        assert_eq!(
            samples,
            [0x80, 0x00, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0x40, 0x00]
        );
        let (size, depth, colour, samples) = decoded(&png_of(2, 1, &rgba, 8).unwrap());
        assert_eq!(
            (size, depth, colour),
            ((2, 1), png::BitDepth::Eight, png::ColorType::Rgb)
        );
        assert_eq!(samples, [128, 0, 255, 255, 0, 64]);
        // Pixels that are not of the size are refused, not written short.
        let fault = png_of(3, 1, &rgba, 8).unwrap_err();
        assert_eq!(fault.data.unwrap()["reason"], "draw");
    }

    #[test]
    fn a_look_is_drawn_at_its_size_and_its_bits_with_the_stats_of_its_values() {
        let Some(_gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        // Black on the left half, white on the right.
        super::super::tests::png(&path, 300, 200, |x, _| {
            if x < 150 {
                [0, 0, 0]
            } else {
                [255, 255, 255]
            }
        });
        let mut project = super::super::tests::project(&path, (300, 200), 0, false);
        // A second version, turned a quarter: 200 wide and 300 high.
        let mut turned = project.photos[0].versions[0].clone();
        turned.frame.turns = 1;
        project.photos[0].versions.push(turned);
        let project = Arc::new(project);
        let prober = Prober::new(
            crate::gpu::Graphics::new(),
            super::super::Library::default(),
            LutPlaces::with_library(dir.path(), vec![]),
        );
        let whole = looked(&prober, &project, &asked(&json!({"photo": "p1"}))).unwrap();
        assert_eq!(
            (whole["width"].clone(), whole["height"].clone()),
            (json!(300), json!(200))
        );
        assert_eq!(
            (whole["version"].clone(), whole["bits"].clone()),
            (json!(0), json!(16))
        );
        assert_eq!(
            whole["area"],
            json!({"x": 0, "y": 0, "width": 300, "height": 200})
        );
        let png = STANDARD.decode(whole["png"].as_str().unwrap()).unwrap();
        let (size, depth, colour, _) = decoded(&png);
        assert_eq!(
            (size, depth, colour),
            ((300, 200), png::BitDepth::Sixteen, png::ColorType::Rgb)
        );
        let stats: Value = whole["stats"].clone();
        for channel in 0..3 {
            let of = |key: &str| stats[key][channel].as_f64().unwrap();
            assert!((of("mean") - 0.5).abs() < HALVES, "{stats}");
            assert!(of("min") < ENDS && of("max") > 1.0 - ENDS, "{stats}");
            let clipped = |key: &str| stats["clipped"][key][channel].as_f64().unwrap();
            assert!((clipped("shadows") - 0.5).abs() < HALVES, "{stats}");
            assert!((clipped("highlights") - 0.5).abs() < HALVES, "{stats}");
        }
        // A part at its own pixels, at twice as many, and at 8 bits.
        let part = json!({"photo": "p1", "area": {"x": 140, "y": 10, "width": 20, "height": 10}});
        let at_one = looked(&prober, &project, &asked(&part)).unwrap();
        assert_eq!(
            (at_one["width"].clone(), at_one["height"].clone()),
            (json!(20), json!(10))
        );
        let mut twice = part.clone();
        twice["scale"] = json!(2);
        twice["bits"] = json!(8);
        let at_two = looked(&prober, &project, &asked(&twice)).unwrap();
        assert_eq!(
            (at_two["width"].clone(), at_two["height"].clone()),
            (json!(40), json!(20))
        );
        let png = STANDARD.decode(at_two["png"].as_str().unwrap()).unwrap();
        assert_eq!(decoded(&png).1, png::BitDepth::Eight);
        // Another version, as it would be drawn were it current; the project is not changed.
        let other = looked(
            &prober,
            &project,
            &asked(&json!({"photo": "p1", "version": 1})),
        )
        .unwrap();
        assert_eq!(
            (other["width"].clone(), other["height"].clone()),
            (json!(200), json!(300))
        );
        assert_eq!(other["version"], json!(1));
        assert_eq!(project.photos[0].version, 0);
        let none = looked(
            &prober,
            &project,
            &asked(&json!({"photo": "p1", "version": 2})),
        );
        assert_eq!(none.unwrap_err().data.unwrap()["reason"], "version");
        let missing = looked(&prober, &project, &asked(&json!({"photo": "p9"})));
        assert_eq!(missing.unwrap_err().data.unwrap()["reason"], "missing");
    }
}
