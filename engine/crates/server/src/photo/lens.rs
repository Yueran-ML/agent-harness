//! The lens corrections of photos drawn (photo plan P10): the correction of the current version
//! of a photo ([`correction`]), found from its lens settings (`clavilux_model::lens`), the
//! database of Lensfun that is installed ([`database`]) and what the photo's file says of its
//! lens (`clavilux_media::lens::facts`, and the opcodes of a DNG); the part of a level of its
//! pyramid that a layer draws, corrected ([`corrected_part`]); and `photo.lens`, what is known of
//! the lens of a photo for its Lens section ([`info`]).
//!
//! A version without lens settings, or whose settings change nothing, is drawn from
//! [`super::still::Still::part`] as it was before lens settings were known: no pixel of it
//! changes. One with a correction is drawn from the part corrected, on the card
//! ([`corrected_on_card`], `lens.wgsl` of the compositor, from the window of the level that the
//! part reads), or on the processor where the card cannot ([`corrected_part`], which the tests
//! hold the card to): each of its pixels is the
//! point of the corrected picture at its centre, whose red, green and blue are read from the
//! level by the two by two pixels about where the correction says they come from
//! ([`clavilux_media::lens::Correction::lookup`]), times their gains. The whole level is in
//! memory, so whatever part of the picture taken a part of the corrected picture comes from is
//! read, however far the correction moves it (on the card, the window that it reads is found
//! by the correction: `clavilux_compose::lens::window_of`); a point that comes from outside
//! the picture taken is transparent.
//!
//! The database is read once, from the folders that `clavilux_media::lens::lensfun::folders`
//! names, the first time that it is wanted; what a file says of its lens is kept by its path and
//! its stamp.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use clavilux_compose::lens::{window_of, LensPass, Part, Window};
use clavilux_compose::{ComposeError, Gpu};
use clavilux_media::lens::{self, lensfun, Correction, Embedded, Facts, Profiled};
use clavilux_media::{photo, Alpha, ColorRange, NativePicture, PictureFormat};
use clavilux_model::lens::{Lens as Settings, LensProfile, Transform};
use clavilux_model::{Look, Media, Project};
use serde::Deserialize;
use serde_json::{json, Value};

use super::geometry::Dihedral;
use super::still::{Stamp, Still};
use crate::rpc::{self, Fault};

/// The most profiles that `photo.lens` lists.
pub const MOST_PROFILES: usize = 500;

/// How many files' facts are kept.
const FILES_KEPT: usize = 256;

/// The database of Lensfun that is installed, read the first time that it is wanted.
#[must_use]
pub fn database() -> &'static lensfun::Database {
    static DATABASE: OnceLock<lensfun::Database> = OnceLock::new();
    DATABASE.get_or_init(|| {
        let home = crate::gallery::clavilux_home();
        lensfun::Database::load(&lensfun::folders(home.as_deref()))
    })
}

/// What the file of a photo says of its lens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileLens {
    pub facts: Facts,
    /// Of a DNG, what its opcodes hold.
    pub embedded: Embedded,
}

/// A file's facts, kept by its path.
type Kept = HashMap<PathBuf, (Option<Stamp>, Arc<FileLens>)>;

/// What the file at `path` says of its lens, read where it is not kept or its file was written
/// again.
#[must_use]
pub fn file_lens(path: &Path) -> Arc<FileLens> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    let kept = KEPT.get_or_init(Mutex::default);
    let stamp = Stamp::of(path).ok();
    if let Some((was, read)) = kept
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(path)
    {
        if stamp.is_some() && *was == stamp {
            return Arc::clone(read);
        }
    }
    let embedded = if clavilux_media::cinema_dng::is_dng(path) {
        lens::dng::embedded_of_file(path)
    } else {
        Embedded::default()
    };
    let read = Arc::new(FileLens {
        facts: lens::facts::facts_of_file(path),
        embedded,
    });
    let mut locked = kept.lock().unwrap_or_else(PoisonError::into_inner);
    if locked.len() >= FILES_KEPT {
        locked.clear();
    }
    locked.insert(path.to_path_buf(), (stamp, Arc::clone(&read)));
    read
}

/// The camera of the database that `facts` names.
fn camera_of<'d>(database: &'d lensfun::Database, facts: &Facts) -> Option<&'d lensfun::Camera> {
    database.camera(facts.maker.as_deref()?, facts.model.as_deref()?)
}

/// The profile that a lens set to [`LensProfile::Auto`] takes: the lens with a calibration that
/// matches best.
fn automatic<'d>(
    database: &'d lensfun::Database,
    camera: Option<&lensfun::Camera>,
    facts: &Facts,
) -> Option<&'d lensfun::Lens> {
    let mut matches = database.matches(camera, facts.lens.as_deref());
    matches.retain(|(lens, _)| lens.calibrated());
    let maker = facts.lens_maker.as_deref().filter(|s| !s.trim().is_empty());
    let same_maker = |lens: &lensfun::Lens| {
        maker.is_some_and(|s| s.trim().eq_ignore_ascii_case(lens.maker.trim()))
    };
    // Stable sort preserves the database's native-mount and crop-factor tie breakers.
    matches.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| same_maker(b.0).cmp(&same_maker(a.0)))
    });
    let (best, _) = *matches.first()?;
    let generic = facts.lens.as_deref().is_some_and(|name| {
        name.split(|c: char| !c.is_alphabetic())
            .all(|word| matches!(word.to_ascii_lowercase().as_str(), "" | "mm" | "f"))
    });
    if generic
        && !same_maker(best)
        && matches
            .iter()
            .any(|(lens, _)| !lens.maker.eq_ignore_ascii_case(&best.maker))
    {
        return None;
    }
    Some(best)
}

/// The matrix that takes a direction of the picture as it is stored to the one shown, as
/// `clavilux_media::lens::transform_inverse` takes it, of `dihedral`.
fn upright_matrix(dihedral: Dihedral) -> [[f64; 2]; 2] {
    let column = |x: f64, y: f64| {
        let (a, b) = dihedral.apply((x + 1.0, y + 1.0), (2.0, 2.0));
        (a - 1.0, b - 1.0)
    };
    let (first, second) = (column(1.0, 0.0), column(0.0, 1.0));
    [[first.0, second.0], [first.1, second.1]]
}

/// The matrix that takes a direction of the stored picture of `media` to the one that `look`
/// shows, as `clavilux_media::lens::transform_inverse` takes it: the turn and the mirror of its
/// media, then the turns and the flips of its frame. The Transform is made in this orientation.
#[must_use]
pub fn shown_matrix(media: &Media, look: &Look) -> [[f64; 2]; 2] {
    let frame = &look.frame;
    upright_matrix(super::draw::upright_of(media).then(Dihedral::of_frame(
        frame.turns,
        frame.flip_horizontal,
        frame.flip_vertical,
    )))
}

/// The correction of `still`, the picture of `media`, by the lens settings of `look`; none where
/// it has none, or they change nothing. Where they constrain the crop, the picture corrected is
/// enlarged about its middle until no edge of nothing shows
/// (`clavilux_media::lens::Correction::constrain_scale`): a scale folded into the Transform's.
#[must_use]
pub fn correction(media: &Media, still: &Still, look: &Look) -> Option<Correction> {
    let settings = look.lens.as_ref()?;
    if settings.is_identity() {
        return None;
    }
    let size = still.size();
    let profiled = settings.profile != LensProfile::None
        && (settings.distortion != 0.0 || settings.tca != 0.0 || settings.vignetting != 0.0);
    let (profile, embedded) = if profiled {
        let file = file_lens(Path::new(&media.path));
        let database = database();
        let camera = camera_of(database, &file.facts);
        let lens = match &settings.profile {
            LensProfile::Auto => automatic(database, camera, &file.facts),
            LensProfile::Named { maker, model } => {
                database.named(maker, model, camera.map(|camera| camera.crop_factor))
            }
            LensProfile::None => None,
        };
        let profile = lens.map(|lens| {
            Profiled::of(
                lens,
                &file.facts,
                camera.map(|camera| camera.crop_factor),
                size,
            )
        });
        let embedded = (settings.profile == LensProfile::Auto).then(|| file.embedded.clone());
        (profile, embedded)
    } else {
        (None, None)
    };
    let upright = shown_matrix(media, look);
    if !settings.constrain {
        let correction = Correction::new(settings, size, profile, embedded, upright);
        return (!correction.is_identity()).then_some(correction);
    }
    let correction = Correction::new(settings, size, profile, embedded.clone(), upright);
    if correction.is_identity() {
        return None;
    }
    let factor = correction.constrain_scale();
    if factor <= 1.0 {
        return Some(correction);
    }
    let constrained = Settings {
        transform: Transform {
            scale: settings.transform.scale * factor,
            ..settings.transform
        },
        ..settings.clone()
    };
    Some(Correction::new(
        &constrained,
        size,
        profile,
        embedded,
        upright,
    ))
}

/// The value of channel `channel` of level `of` (of `width` × `height`) at `(x, y)` in its
/// pixels (their centres at `n + 0.5`), by the two by two pixels about it; none outside it.
fn sample(halves: &[u16], width: u32, height: u32, at: (f64, f64), channel: usize) -> Option<f32> {
    let (x, y) = (at.0 - 0.5, at.1 - 0.5);
    let (w, h) = (f64::from(width), f64::from(height));
    if !(x.is_finite() && y.is_finite()) || x < -0.5 || y < -0.5 || x > w - 0.5 || y > h - 0.5 {
        return None;
    }
    let (fx, fy) = (x.floor(), y.floor());
    let (tx, ty) = (x - fx, y - fy);
    let texel = |column: f64, row: f64| -> f64 {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "held within the level"
        )]
        let (column, row) = (
            column.clamp(0.0, w - 1.0) as usize,
            row.clamp(0.0, h - 1.0) as usize,
        );
        let at = (row * width as usize + column) * 4 + channel;
        f64::from(photo::float_of_half(halves[at]))
    };
    let top = texel(fx, fy) * (1.0 - tx) + texel(fx + 1.0, fy) * tx;
    let bottom = texel(fx, fy + 1.0) * (1.0 - tx) + texel(fx + 1.0, fy + 1.0) * tx;
    #[allow(clippy::cast_possible_truncation, reason = "a value of a half float")]
    let value = (top * (1.0 - ty) + bottom * ty) as f32;
    Some(value)
}

/// The R, G, B and alpha of the pixel of the corrected picture whose centre is at `point` of
/// the picture at its own size, read from a level `scale` times smaller (its width and height
/// over the level's).
fn corrected_pixel(
    correction: &Correction,
    level: (&[u16], u32, u32),
    scale: (f64, f64),
    point: (f64, f64),
) -> [f32; 4] {
    let Some(lookup) = correction.lookup(point) else {
        return [0.0; 4];
    };
    let (halves, width, height) = level;
    let at = |channel: usize| {
        (
            lookup.at[channel].0 / scale.0,
            lookup.at[channel].1 / scale.1,
        )
    };
    let Some(alpha) = sample(halves, width, height, at(1), 3) else {
        return [0.0; 4];
    };
    let mut pixel = [0.0, 0.0, 0.0, alpha];
    for (channel, value) in pixel.iter_mut().take(3).enumerate() {
        #[allow(clippy::cast_possible_truncation, reason = "a gain, near 1")]
        let gain = lookup.gain[channel] as f32;
        #[allow(clippy::cast_possible_truncation, reason = "a gain, near 1")]
        let neutral = lookup.gain[1] as f32;
        *value = sample(halves, width, height, at(channel), channel).map_or_else(
            || sample(halves, width, height, at(1), channel).unwrap_or(0.0) * neutral,
            |sample| sample * gain,
        );
    }
    pixel
}

/// The pixels from (x0, y0) to (x1, y1) of level `level` of `still` (`source`, held within it)
/// of the picture corrected by `correction`, as [`Still::part`] gives them of the picture as it
/// is: R'G'B'A of half floats, mirrored left to right where `mirrored` is, before it is turned;
/// its alpha straight, transparent where the correction takes a point from outside the picture.
/// The rows are made on as many threads as the processor has, up to eight.
#[must_use]
pub fn corrected_part(
    still: &Still,
    level: u32,
    source: [u32; 4],
    mirrored: bool,
    correction: &Correction,
) -> NativePicture {
    let of = still.level(level);
    let x1 = source[2].min(of.width);
    let y1 = source[3].min(of.height);
    let x0 = source[0].min(x1.saturating_sub(1));
    let y0 = source[1].min(y1.saturating_sub(1));
    let (width, height) = ((x1 - x0).max(1), (y1 - y0).max(1));
    let stride = (width as usize * 8).next_multiple_of(64);
    let mut luma = vec![0_u8; stride * height as usize];
    let full = still.size();
    let scale = (
        f64::from(full.0) / f64::from(of.width),
        f64::from(full.1) / f64::from(of.height),
    );
    let read = (of.halves(), of.width, of.height);
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .clamp(1, 8);
    let rows_each = (height as usize).div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (band, rows) in luma.chunks_mut(stride * rows_each).enumerate() {
            scope.spawn(move || {
                for (row, into) in rows.chunks_exact_mut(stride).enumerate() {
                    #[allow(clippy::cast_possible_truncation, reason = "a row of a texture")]
                    let y = y0 + (band * rows_each + row) as u32;
                    for (column, bytes) in into
                        .as_chunks_mut::<8>()
                        .0
                        .iter_mut()
                        .take(width as usize)
                        .enumerate()
                    {
                        #[allow(clippy::cast_possible_truncation, reason = "a column of a texture")]
                        let x = x0 + column as u32;
                        let point = (
                            (f64::from(x) + 0.5) * scale.0,
                            (f64::from(y) + 0.5) * scale.1,
                        );
                        let pixel = corrected_pixel(correction, read, scale, point);
                        for (at, value) in pixel.into_iter().enumerate() {
                            bytes[at * 2..at * 2 + 2]
                                .copy_from_slice(&photo::half(value).to_le_bytes());
                        }
                    }
                }
            });
        }
    });
    NativePicture {
        frame: 0,
        width,
        height,
        format: PictureFormat::RgbaF16,
        bits: 16,
        range: ColorRange::Full,
        alpha: Alpha::Straight,
        luma,
        luma_stride: stride,
        mirrored,
        ..NativePicture::default()
    }
}

/// [`corrected_part`] drawn on the card by `pass` (`clavilux_compose::lens`): the window of
/// the level that the part reads uploaded, the part drawn by `lens.wgsl` and read back.
///
/// # Errors
/// The card cannot draw it (a window larger than it takes, a card lost): draw it on the
/// processor then.
pub fn corrected_on_card(
    gpu: &Arc<Gpu>,
    pass: &LensPass,
    still: &Still,
    level: u32,
    source: [u32; 4],
    mirrored: bool,
    correction: &Correction,
) -> Result<NativePicture, ComposeError> {
    let of = still.level(level);
    let x1 = source[2].min(of.width);
    let y1 = source[3].min(of.height);
    let x0 = source[0].min(x1.saturating_sub(1));
    let y0 = source[1].min(y1.saturating_sub(1));
    let (width, height) = ((x1 - x0).max(1), (y1 - y0).max(1));
    let full = still.size();
    let part = Part {
        level: (of.width, of.height),
        scale: (
            f64::from(full.0) / f64::from(of.width),
            f64::from(full.1) / f64::from(of.height),
        ),
        area: [x0, y0, x0 + width, y0 + height],
    };
    let [left, top, right, bottom] = window_of(correction, &part);
    let halves = of.halves();
    let mut read = Vec::with_capacity((right - left) as usize * (bottom - top) as usize * 4);
    for y in top..bottom {
        let first = (y as usize * of.width as usize + left as usize) * 4;
        read.extend_from_slice(&halves[first..first + (right - left) as usize * 4]);
    }
    let window = Window {
        origin: (left, top),
        width: right - left,
        height: bottom - top,
        halves: read,
    };
    let floats = pass.draw(gpu, correction, &part, &window)?;
    let stride = (width as usize * 8).next_multiple_of(64);
    let mut luma = vec![0_u8; stride * height as usize];
    for (row, into) in luma.chunks_exact_mut(stride).enumerate() {
        let from = &floats[row * width as usize * 4..(row + 1) * width as usize * 4];
        for (bytes, value) in into.as_chunks_mut::<2>().0.iter_mut().zip(from) {
            bytes.copy_from_slice(&photo::half(*value).to_le_bytes());
        }
    }
    Ok(NativePicture {
        frame: 0,
        width,
        height,
        format: PictureFormat::RgbaF16,
        bits: 16,
        range: ColorRange::Full,
        alpha: Alpha::Straight,
        luma,
        luma_stride: stride,
        mirrored,
        ..NativePicture::default()
    })
}

/// The params of `photo.lens`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    pub photo: String,
}

impl Asked {
    /// The params of `photo.lens`.
    ///
    /// # Errors
    /// They are not `{"photo": "p1"}` (`-32602`).
    pub fn read(params: Option<&serde_json::value::RawValue>) -> Result<Asked, Fault> {
        rpc::params("photo.lens", r#"{"photo": "p1"}"#, params)
    }
}

/// A profile as `photo.lens` lists it.
fn listed(lens: &lensfun::Lens) -> Value {
    json!({
        "maker": lens.maker,
        "model": lens.model,
        "distortion": !lens.distortion.is_empty(),
        "tca": !lens.tca.is_empty(),
        "vignetting": !lens.vignetting.is_empty(),
    })
}

/// `photo.lens`: what is known of the lens of photo `asked.photo` of `project` (see
/// `PROTOCOL.md`, Lens corrections), of the media that its current version is drawn from.
///
/// # Errors
/// There is no such photo (`-32602`, `missing`).
pub fn info(project: &Project, asked: &Asked) -> Result<Value, Fault> {
    let (photo, media) = super::draw::photo_of(project, &asked.photo)?;
    std::fs::File::open(&media.path).map_err(|error| {
        Fault::new(
            rpc::CANNOT_READ,
            format!("cannot read lens information: {error}"),
        )
        .with_data(json!({"reason":"unreadable"}))
    })?;
    let file = file_lens(Path::new(&media.path));
    let facts = &file.facts;
    let database = database();
    let camera = camera_of(database, facts);
    let found = automatic(database, camera, facts);
    let mut profiles: Vec<&lensfun::Lens> = database
        .matches(camera, facts.lens.as_deref())
        .into_iter()
        .map(|(lens, _)| lens)
        .filter(|lens| lens.calibrated())
        .collect();
    if let Some(camera) = camera {
        let mounts = database.mounts_of(&camera.mount);
        for lens in &database.lenses {
            if lens.calibrated()
                && lens.mounts.iter().any(|mount| mounts.contains(mount))
                && !profiles
                    .iter()
                    .any(|known| known.maker == lens.maker && known.model == lens.model)
            {
                profiles.push(lens);
            }
        }
    }
    // A lens measured on several crop factors is listed once, by its best match.
    let selected = photo
        .current()
        .and_then(|look| look.lens.as_ref())
        .and_then(|settings| {
            if let LensProfile::Named { maker, model } = &settings.profile {
                Some(
                    database
                        .named(maker, model, camera.map(|cam| cam.crop_factor))
                        .is_some_and(lensfun::Lens::calibrated),
                )
            } else {
                None
            }
        });
    if profiles.is_empty() {
        profiles.extend(
            database
                .lenses
                .iter()
                .filter(|lens| lens.calibrated())
                .take(MOST_PROFILES),
        );
    }
    let mut seen: Vec<(&str, &str)> = Vec::new();
    profiles.retain(|lens| {
        let key = (lens.maker.as_str(), lens.model.as_str());
        let new = !seen.contains(&key);
        seen.push(key);
        new
    });
    profiles.truncate(MOST_PROFILES);
    let camera_said = match (&facts.maker, &facts.model) {
        (Some(maker), Some(model)) => json!({"maker": maker, "model": model}),
        _ => Value::Null,
    };
    let embedded = &file.embedded;
    Ok(json!({
        "photo": asked.photo,
        "database": !database.is_empty(),
        "selected_available": selected,
        "camera": camera_said,
        "lens": facts.lens,
        "focal_length": facts.focal_length,
        "aperture": facts.aperture,
        "distance": facts.distance,
        "missing": facts.missing(),
        "found": found.map(|lens| json!({"maker": lens.maker, "model": lens.model})),
        "embedded": (!embedded.is_empty()).then(|| json!({
            "distortion": embedded.warp.is_some(),
            "tca": embedded.warp.as_ref().is_some_and(|warp| warp.planes.len() > 1),
            "vignetting": embedded.vignette.is_some(),
        })),
        "profiles": profiles.into_iter().map(listed).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clavilux_model::lens::{Lens as Settings, Transform};

    /// A still of `width` × `height` whose red is its column, green its row and blue 1, opaque.
    fn ramp(width: u32, height: u32) -> Still {
        let mut halves = Vec::new();
        for y in 0..height {
            for x in 0..width {
                #[allow(clippy::cast_precision_loss, reason = "small numbers")]
                let pixel = [x as f32, y as f32, 1.0, 1.0];
                halves.extend(pixel.map(photo::half));
            }
        }
        Still::new(width, height, false, halves)
    }

    /// The pixel at `(x, y)` of a part, in floats.
    fn pixel_of(part: &NativePicture, x: usize, y: usize) -> [f32; 4] {
        let at = y * part.luma_stride + x * 8;
        std::array::from_fn(|channel| {
            let bytes = [part.luma[at + channel * 2], part.luma[at + channel * 2 + 1]];
            photo::float_of_half(u16::from_le_bytes(bytes))
        })
    }

    #[test]
    fn the_columns_of_a_matrix_of_a_quarter_turn_take_right_to_down() {
        let quarter = Dihedral {
            quarters: 1,
            mirror: false,
        };
        assert_eq!(upright_matrix(quarter), [[0.0, -1.0], [1.0, 0.0]]);
        assert_eq!(upright_matrix(Dihedral::IDENTITY), [[1.0, 0.0], [0.0, 1.0]]);
    }

    #[test]
    fn a_correction_that_moves_nothing_gives_the_part_as_it_is_but_for_its_alpha() {
        let still = ramp(40, 30);
        let settings = Settings {
            profile: LensProfile::None,
            manual_vignetting: 0.0,
            ..Settings::default()
        };
        let correction = Correction::new(
            &settings,
            still.size(),
            None,
            None,
            [[1.0, 0.0], [0.0, 1.0]],
        );
        let part = corrected_part(&still, 0, [5, 4, 25, 20], false, &correction);
        let plain = still.part(0, [5, 4, 25, 20], false);
        assert_eq!((part.width, part.height), (plain.width, plain.height));
        assert_eq!(part.luma, plain.luma);
        assert_eq!(part.alpha, Alpha::Straight);
    }

    #[test]
    fn a_transform_reads_the_pixels_that_it_moves_from() {
        let still = ramp(64, 64);
        let settings = Settings {
            profile: LensProfile::None,
            transform: Transform {
                scale: 0.5,
                ..Transform::default()
            },
            ..Settings::default()
        };
        let correction = Correction::new(
            &settings,
            still.size(),
            None,
            None,
            [[1.0, 0.0], [0.0, 1.0]],
        );
        // Made half as large about the middle: the centre of the pixel 40 (40.5) comes from
        // 49, between the columns 48 and 49, and that of the row 32 from 33; the centre of
        // the column 63 from 95, beyond the picture, so it is transparent.
        let part = corrected_part(&still, 0, [0, 0, 64, 64], false, &correction);
        let [red, green, _, alpha] = pixel_of(&part, 40, 32);
        assert!(
            (red - 48.5).abs() < 1e-2 && (green - 32.5).abs() < 1e-2,
            "{red} {green}"
        );
        assert!((alpha - 1.0).abs() < 1e-6);
        assert_eq!(pixel_of(&part, 63, 32)[3], 0.0);
    }

    #[test]
    fn a_level_of_the_pyramid_is_read_in_the_units_of_the_picture_at_its_own_size() {
        let still = ramp(128, 64);
        let settings = Settings {
            profile: LensProfile::None,
            manual_vignetting: 1.0,
            ..Settings::default()
        };
        let correction = Correction::new(
            &settings,
            still.size(),
            None,
            None,
            [[1.0, 0.0], [0.0, 1.0]],
        );
        // Level 1, 64 × 32: its middle pixel is the middle of the picture, of a gain of about 1.
        let part = corrected_part(&still, 1, [0, 0, 64, 32], false, &correction);
        let [_, _, blue, _] = pixel_of(&part, 32, 16);
        assert!((blue - 1.0).abs() < 1e-2, "{blue}");
        // Its corner pixel is near the corner: a gain of nearly 2.
        let [_, _, corner, _] = pixel_of(&part, 0, 0);
        assert!(corner > 1.9, "{corner}");
    }

    #[test]
    fn a_look_without_lens_settings_or_with_none_that_change_anything_has_no_correction() {
        let still = ramp(8, 8);
        let media = clavilux_model::Shared::into_inner(Project::sample().media.remove(0));
        let mut look = Look::new("Version 1");
        assert_eq!(correction(&media, &still, &look), None);
        look.lens = Some(Settings {
            profile: LensProfile::None,
            ..Settings::default()
        });
        assert_eq!(correction(&media, &still, &look), None);
        // Constraining a crop of nothing changes nothing either.
        look.lens = Some(Settings {
            profile: LensProfile::None,
            constrain: true,
            ..Settings::default()
        });
        assert_eq!(correction(&media, &still, &look), None);
    }

    #[test]
    fn a_lens_that_constrains_its_crop_is_corrected_enlarged_until_no_edge_of_nothing_shows() {
        let still = ramp(60, 40);
        let media = clavilux_model::Shared::into_inner(Project::sample().media.remove(0));
        let turned = Settings {
            profile: LensProfile::None,
            transform: Transform {
                rotate: 5.0,
                ..Transform::default()
            },
            ..Settings::default()
        };
        let mut look = Look::new("Version 1");
        look.lens = Some(turned.clone());
        let loose = correction(&media, &still, &look).expect("a correction");
        look.lens = Some(Settings {
            constrain: true,
            ..turned.clone()
        });
        let constrained = correction(&media, &still, &look).expect("a correction");
        // Turned, a corner of the picture shows nothing; constrained, every pixel shows the
        // picture, the Transform's scale made cos 5° + 1.5 sin 5° times as large.
        let whole =
            |correction: &Correction| corrected_part(&still, 0, [0, 0, 60, 40], false, correction);
        assert!(pixel_of(&whole(&loose), 0, 0)[3].abs() < 1e-6);
        let part = whole(&constrained);
        for y in 0..40 {
            for x in 0..60 {
                let alpha = pixel_of(&part, x, y)[3];
                assert!((alpha - 1.0).abs() < 1e-3, "{x} {y} {alpha}");
            }
        }
        let factor = Correction::new(&turned, still.size(), None, None, [[1.0, 0.0], [0.0, 1.0]])
            .constrain_scale();
        let folded = Settings {
            transform: Transform {
                scale: factor,
                ..turned.transform
            },
            ..turned
        };
        let expected = Correction::new(
            &folded,
            still.size(),
            None,
            None,
            shown_matrix(&media, &look),
        );
        assert_eq!(constrained, expected);
    }

    #[test]
    fn constraining_a_correction_that_leaves_no_edge_of_nothing_changes_nothing() {
        let still = ramp(40, 30);
        let media = clavilux_model::Shared::into_inner(Project::sample().media.remove(0));
        let vignetted = Settings {
            profile: LensProfile::None,
            manual_vignetting: 0.5,
            ..Settings::default()
        };
        let mut look = Look::new("Version 1");
        look.lens = Some(vignetted.clone());
        let loose = correction(&media, &still, &look);
        look.lens = Some(Settings {
            constrain: true,
            ..vignetted
        });
        assert_ne!(loose, None);
        assert_eq!(correction(&media, &still, &look), loose);
    }

    #[test]
    fn the_transform_is_made_in_the_picture_as_the_frame_turns_and_flips_it() {
        let media = clavilux_model::Shared::into_inner(Project::sample().media.remove(0));
        let mut look = Look::new("Version 1");
        assert_eq!(shown_matrix(&media, &look), [[1.0, 0.0], [0.0, 1.0]]);
        look.frame.turns = 1;
        assert_eq!(shown_matrix(&media, &look), [[0.0, -1.0], [1.0, 0.0]]);
    }
}
