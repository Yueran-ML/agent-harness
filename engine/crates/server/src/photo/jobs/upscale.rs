//! The `upscale` job, Super Resolution (photo plan P21; spec §11 `upscale`, §12.6.9 and D20): the
//! version's background made twice or four times as large by Real-ESRGAN, written as a new still,
//! taken in as media, and a new version of the photo that starts from it, made current.
//!
//! - **What is enlarged** is the version's background: its picture with camera raw developed and
//!   the lens corrected, without its layers, its grade or its frame, which the new version keeps
//!   and so are not done twice; turned upright and made display sRGB, as the models take pictures
//!   (`photo::pictures`).
//! - **Its size** is held to [`MOST_SIDE`] on a side (the interactive limit of the photo plan's
//!   Q14): a result that would be longer is refused before anything is read or run, with the
//!   largest factor that fits (`too_large`, `{most_factor}`).
//! - **The file**: the result is written as it is made, a row of the model's tiles at a time, into
//!   a PNG of 16 bits with an sRGB chunk, upright (`png`'s stream writer), so that the whole of it
//!   is never in memory; it is named by its photo, its factor and the start of the SHA-256 of its
//!   bytes, `<project>/generated/<photo>-x<factor>-<hash>.png`, and a file of the same bytes there
//!   already is taken as it is. Highlights above the white of SDR are clipped by the sRGB still.
//! - **The change**, one step: the file as media, read as `media.import` reads a still
//!   (`session::read_as`); a version of the photo that starts from it, with the old version's
//!   grade, effects, live video and name (and ` ×<factor>`), its frame with the crop scaled by the
//!   factor (its straightening, turns and flips kept), marked `generated`, and none of its camera
//!   raw or lens settings (done into the new still), layers (of the old picture's size), selection
//!   or preset; then made current. The result names the version and the media.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "shares of the display 0..1 made samples of 16 bits once rounded and held"
)]

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clavilux_cache::Volume;
use clavilux_infer::models::{esrgan, Run};
use clavilux_infer::{Cancel, InferError, Input};
use clavilux_model::grade::LONGEST_LABEL;
use clavilux_model::{Frame, Look, Media, Project, Rect as PhotoRect};
use clavilux_pixels::Plane;
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use super::remove::{
    cancelled, failure, failure_of, inferred, picture_size, ready, snapshot, source_of, Source,
};
use super::{EngineParts, JobContext, JobFailure, JobOutcome};
use crate::photo::draw::upright_of;
use crate::photo::pictures;
use crate::photo::stack::StackParts;

/// The longest side of a picture that the job makes, in pixels.
pub const MOST_SIDE: u32 = 16_384;

/// The factors that the job enlarges by, the largest first.
const FACTORS: [u32; 2] = [4, 2];

/// The name that the change gives the new media for the version to name it by (`$names`), which
/// the job's result names too: the jobs tell the id that the engine gave it in its place.
const MEDIA: &str = "$upscaled";

/// The folder of the project that the stills that the job makes are written into.
const FOLDER: &str = "generated";

/// How many hexadecimal digits of the SHA-256 of a still's bytes name it.
const HASHED: usize = 16;

/// Enlarge the background of the current version of `photo` by `factor` (§11 `upscale`: 2 or 4)
/// into a new still, media and version of it, made current: one change, whose result names the
/// version and the media.
///
/// # Errors
/// Params that it does not take (`params`); a result longer than [`MOST_SIDE`] on a side
/// (`too_large`, before anything is read or run); the model cannot be run (`model`); the job
/// cancelled (`cancelled`); and what the engine fails to draw, write or read (`failed`).
pub fn run(
    context: &mut JobContext<'_>,
    photo: &str,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let factor = factor_of(params)?;
    let project = snapshot(&context.parts);
    let source = source_of(&project, photo)?;
    if params
        .get("_source_version")
        .is_some_and(|value| *value != json!(source.photo.version))
        || params
            .get("_source_media")
            .is_some_and(|value| *value != json!(source.media.id))
    {
        return Err(failure(
            "stale",
            "the version changed while the enlargement was queued",
        ));
    }
    let size = upright_of(source.media).size(picture_size(&context.parts.prober, &source)?);
    checked(size, factor)?;
    let (model, file) = model_of(factor);
    ready(&context.parts.ai, model, &[file])?;
    let folder = folder_of(&context.parts.project)?;
    // The destination is a 16-bit RGB PNG. Use its uncompressed size for preflight.
    let needed = u64::from(size.0) * u64::from(size.1) * u64::from(factor).pow(2) * 6;
    if crate::volume::SystemVolume
        .free_bytes(&folder)
        .is_ok_and(|free| free < needed)
    {
        return Err(failure(
            "disk_space",
            format!("the enlarged picture may need {needed} bytes"),
        ));
    }
    (context.progress)("reading", 0.0);
    let picture = background_of(&context.parts, &source, size)?;
    if context.cancelled() {
        return Err(cancelled());
    }
    let into = Writing {
        folder: &folder,
        stem: &stem_of(photo),
        factor,
        model,
    };
    let made = {
        let ai = Arc::clone(&context.parts.ai);
        let cancel = context.cancel.clone();
        let run = |inputs: Vec<Input>| ai.run(model, file, inputs, &cancel);
        let progress = &mut *context.progress;
        enlarged(
            &into,
            &picture,
            &run,
            &mut |share: f64| progress("model", share),
            &context.cancel,
        )?
    };
    drop(picture);
    (context.progress)("writing", 1.0);
    let media = taken_in(&made.path)?;
    let current = snapshot(&context.parts);
    let latest = source_of(&current, photo)?;
    if latest.photo.version != source.photo.version
        || latest.media.id != source.media.id
        || latest.media.identity != source.media.identity
        || latest.look.raw != source.look.raw
        || latest.look.lens != source.look.lens
    {
        return Err(failure(
            "stale",
            "the source picture changed during enlargement",
        ));
    }
    let look = version_of(latest.look, made.size, factor);
    outcome(&latest, media, &look)
}

/// The factor that `params` ask for.
///
/// # Errors
/// It is neither 2 nor 4 (`params`).
fn factor_of(params: &Value) -> Result<u32, JobFailure> {
    params
        .get("factor")
        .and_then(Value::as_u64)
        .and_then(|factor| u32::try_from(factor).ok())
        .filter(|factor| FACTORS.contains(factor))
        .ok_or_else(|| failure("params", "upscale takes a factor of 2 or 4"))
}

/// The model of `factor` and the name of its file in the registry: `x2plus` for 2, `x4plus` for 4
/// (§12.6.9).
fn model_of(factor: u32) -> (&'static str, &'static str) {
    if factor == 4 {
        ("realesrgan_x4plus", "realesrgan_x4plus.onnx")
    } else {
        ("realesrgan_x2plus", "realesrgan_x2plus.onnx")
    }
}

/// That `factor` times a picture of `size` is at most [`MOST_SIDE`] on a side.
///
/// # Errors
/// It is not (`too_large`), with `{most_factor}`: the largest factor that fits, or none.
fn checked(size: (u32, u32), factor: u32) -> Result<(), JobFailure> {
    let long = u64::from(size.0.max(size.1));
    let fits = |factor: u32| long * u64::from(factor) <= u64::from(MOST_SIDE);
    if fits(factor) {
        return Ok(());
    }
    let most = FACTORS.iter().copied().find(|factor| fits(*factor));
    Err(JobFailure {
        reason: "too_large",
        message: format!(
            "{} × {} made {factor} times as large is longer than {MOST_SIDE} pixels on a side",
            size.0, size.1
        ),
        result: Some(json!({ "most_factor": most })),
    })
}

/// The folder of `project` that the job writes its stills into, made where it is not there.
///
/// # Errors
/// The engine has no folder of the project, or the folder cannot be made (`failed`).
fn folder_of(project: &Path) -> Result<PathBuf, JobFailure> {
    if project.as_os_str().is_empty() {
        return Err(failure(
            "write",
            "the project has no folder to write the enlarged picture into",
        ));
    }
    let folder = project.join(FOLDER);
    std::fs::create_dir_all(&folder)
        .map_err(|error| failure("write", format!("{}: {error}", folder.display())))?;
    Ok(folder)
}

/// The name that the stills of `photo` start with: its id, of the letters, digits, `-` and `_`
/// that a file's name may hold anywhere (any other made `_`).
fn stem_of(photo: &str) -> String {
    photo
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() || letter == '-' || letter == '_' {
                letter
            } else {
                '_'
            }
        })
        .collect()
}

/// The background of the version of `source`, upright, in display sRGB, at its whole size (the
/// upright picture is `size`).
///
/// # Errors
/// What drawing it fails with.
fn background_of(
    parts: &EngineParts,
    source: &Source<'_>,
    size: (u32, u32),
) -> Result<Plane<[f32; 3]>, JobFailure> {
    let (project, photo, look) = (source.project, source.photo.id.as_str(), source.look);
    let pictured = parts
        .prober
        .with(|drawer| {
            let mut stack = StackParts {
                store: parts.pixels.as_ref(),
                drawer,
                project,
                photo,
                look,
            };
            pictures::display_plane(&mut stack, None, size.0.max(size.1))
        })
        .map_err(failure_of)?;
    Ok(pictured.plane)
}

/// Where and as what an enlarged still is written.
struct Writing<'a> {
    /// The folder of the project's generated stills.
    folder: &'a Path,
    /// What its name starts with: its photo.
    stem: &'a str,
    /// How many times as large it is.
    factor: u32,
    /// The model that makes it, named where its run fails.
    model: &'a str,
}

/// A still written: where, and its size.
struct Made {
    path: PathBuf,
    size: (u32, u32),
}

/// `picture` (upright display sRGB) made `into.factor` times as large by `run` and written into
/// `into.folder` as a PNG, `progress` told the share of the model's tiles done: refused first
/// where it would be too large, so that nothing runs; written to a file of its own and named by
/// its bytes once whole, or let go where it fails.
///
/// # Errors
/// The result would be too large (`too_large`); what the run fails with (`cancelled`, `model`);
/// what writing the file fails with (`failed`).
fn enlarged(
    into: &Writing<'_>,
    picture: &Plane<[f32; 3]>,
    run: Run<'_>,
    progress: &mut dyn FnMut(f64),
    cancel: &Cancel,
) -> Result<Made, JobFailure> {
    checked((picture.width, picture.height), into.factor)?;
    let part = tempfile::Builder::new()
        .prefix(".upscale-")
        .suffix(".part")
        .tempfile_in(into.folder)
        .map_err(|error| io_failure(&error))?;
    let (size, hash) = written(part.as_file(), picture, into, run, progress, cancel)?;
    let name = format!(
        "{}-x{}-{}.png",
        into.stem,
        into.factor,
        &hash[..HASHED.min(hash.len())]
    );
    let path = into.folder.join(name);
    if !path.exists() {
        part.persist(&path)
            .map_err(|error| io_failure(&error.error))?;
    }
    Ok(Made { path, size })
}

/// What goes through it, written into `inner` and hashed.
struct Hashed<W> {
    inner: W,
    hash: Sha256,
}

impl<W: Write> Write for Hashed<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(bytes)?;
        self.hash.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// `picture` made `into.factor` times as large by `run`, written into `file` as a PNG of 16 bits
/// of RGB with an sRGB chunk, the model's rows of tiles one after another as they are made: the
/// size of the result, and the SHA-256 of the file's bytes in hexadecimal.
///
/// # Errors
/// What the run fails with (`cancelled`, `model`); what writing fails with (`failed`).
fn written(
    file: &File,
    picture: &Plane<[f32; 3]>,
    into: &Writing<'_>,
    run: Run<'_>,
    progress: &mut dyn FnMut(f64),
    cancel: &Cancel,
) -> Result<((u32, u32), String), JobFailure> {
    let (width, height) = (picture.width * into.factor, picture.height * into.factor);
    let mut out = Hashed {
        inner: BufWriter::new(file),
        hash: Sha256::new(),
    };
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Sixteen);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = encoder
        .write_header()
        .map_err(|error| png_failure(&error))?;
    let mut stream = writer
        .stream_writer()
        .map_err(|error| png_failure(&error))?;
    let mut broke: Option<std::io::Error> = None;
    let mut row = vec![0_u8; width as usize * 6];
    let made = esrgan::upscale(
        picture,
        into.factor,
        run,
        &mut |_first: u32, strip: &Plane<[f32; 3]>| -> Result<(), InferError> {
            if cancel.is_cancelled() {
                return Err(InferError::Cancelled);
            }
            for line in strip.data.chunks_exact(strip.width.max(1) as usize) {
                for (bytes, pixel) in row.as_chunks_mut::<6>().0.iter_mut().zip(line) {
                    *bytes = sixteen(*pixel);
                }
                if let Err(error) = stream.write_all(&row) {
                    let message = error.to_string();
                    broke = Some(error);
                    return Err(InferError::Io(message));
                }
            }
            Ok(())
        },
        progress,
    );
    if let Some(error) = broke {
        return Err(io_failure(&error));
    }
    let made = made.map_err(|error| inferred(into.model, &error))?;
    stream.finish().map_err(|error| png_failure(&error))?;
    writer.finish().map_err(|error| png_failure(&error))?;
    let Hashed { inner, hash } = out;
    let file = inner
        .into_inner()
        .map_err(|error| io_failure(error.error()))?;
    file.sync_all().map_err(|error| io_failure(&error))?;
    Ok((made, format!("{:x}", hash.finalize())))
}

/// A pixel of display values 0..1 as the six bytes of three samples of 16 bits, most significant
/// first, as a PNG holds them.
fn sixteen(pixel: [f32; 3]) -> [u8; 6] {
    let [red, green, blue] =
        pixel.map(|value| ((value.clamp(0.0, 1.0) * 65_535.0).round() as u16).to_be_bytes());
    [red[0], red[1], green[0], green[1], blue[0], blue[1]]
}

/// The failure of a job that could not write its file.
fn io_failure(error: &std::io::Error) -> JobFailure {
    failure("write", format!("the enlarged picture: {error}"))
}

/// The failure of a job that could not write its PNG.
fn png_failure(error: &png::EncodingError) -> JobFailure {
    failure("write", format!("the PNG of the enlarged picture: {error}"))
}

/// The still at `path` as media, read as `media.import` reads a still.
///
/// # Errors
/// It cannot be read (`failed`).
fn taken_in(path: &Path) -> Result<Media, JobFailure> {
    let path = path
        .to_str()
        .ok_or_else(|| failure("failed", "the path of the enlarged picture is not UTF-8"))?;
    crate::session::read_as(path, None, true)
        .map_err(|error| failure("unreadable", format!("{path}: {error}")))
}

/// The look of the new version: `old` (its grade, effects and live video) named after it with
/// ` ×<factor>`, of the new still, its frame's crop scaled by `factor` within the new picture of
/// `picture` pixels, upright; generated; and none of camera raw, lens, layers, selection or
/// preset.
fn version_of(old: &Look, picture: (u32, u32), factor: u32) -> Look {
    let mut look = old.clone();
    look.name = named(&old.name, factor);
    look.media = Some(MEDIA.to_owned());
    look.frame = framed(&old.frame, f64::from(factor), picture);
    look.raw = None;
    look.lens = None;
    look.layers = Vec::new();
    look.selection = None;
    look.preset = None;
    look.generated = true;
    look
}

/// `name` with ` ×<factor>` after it, cut so that the whole is at most the longest label.
fn named(name: &str, factor: u32) -> String {
    let after = format!(" ×{factor}");
    let room = LONGEST_LABEL.saturating_sub(after.chars().count());
    let kept: String = name.chars().take(room).collect();
    format!("{kept}{after}")
}

/// `frame` of a picture made `factor` times as large, of `picture` pixels upright: its crop
/// scaled and held within the new canvas (none where nothing of it is left), the rest kept.
fn framed(frame: &Frame, factor: f64, picture: (u32, u32)) -> Frame {
    let (wide, high) = frame.canvas(picture.0, picture.1);
    let crop = frame.crop.and_then(|crop| {
        let x = (crop.x * factor).clamp(0.0, (wide - 1.0).max(0.0));
        let y = (crop.y * factor).clamp(0.0, (high - 1.0).max(0.0));
        let width = (crop.width * factor).min(wide - x);
        let height = (crop.height * factor).min(high - y);
        (width >= 1.0 && height >= 1.0).then_some(PhotoRect {
            x,
            y,
            width,
            height,
        })
    });
    Frame {
        crop,
        ..frame.clone()
    }
}

/// The outcome of the job: the media, the version of `look` that starts from it, and the choice
/// of that version, in one change; what it read held to be so when it is applied; and the
/// version's place and the media by the name that the change gives it ([`MEDIA`]), which the jobs
/// tell as the id that the engine gave it.
///
/// # Errors
/// The media or the look cannot be written (`failed`).
fn outcome(source: &Source<'_>, media: Media, look: &Look) -> Result<JobOutcome, JobFailure> {
    let versions = source.photo.versions.len();
    let media = Media {
        id: MEDIA.to_owned(),
        ..media
    };
    let media =
        serde_json::to_value(media).map_err(|error| failure("failed", error.to_string()))?;
    let look = serde_json::to_value(look).map_err(|error| failure("failed", error.to_string()))?;
    let photo = &source.photo.id;
    let read = Read {
        photo: photo.clone(),
        version: source.photo.version,
        versions,
        look: source.look.clone(),
    };
    Ok(JobOutcome {
        changes: vec![
            json!({ "op": "add_media", "media": media }),
            json!({ "op": "add_version", "photo": photo, "look": look }),
            json!({ "op": "choose_version", "photo": photo, "index": versions }),
        ],
        check: Box::new(move |project: &Project| read.holds(project)),
        result: json!({
            "version": versions, "media": MEDIA,
            "omitted_layers": source.look.layers.iter()
                .filter(|l| !matches!(l.content, clavilux_model::layers::LayerContent::Grade))
                .count(),
        }),
        unrecorded: false,
    })
}

/// What the job read of the photo, which must be as it was when its change is applied (§11),
/// else the job fails `stale`: its current version, how many versions it has, and what of the
/// version's look its picture is made of and the new version keeps.
struct Read {
    photo: String,
    version: usize,
    versions: usize,
    look: Look,
}

impl Read {
    /// Whether `project` holds the photo as it was read.
    fn holds(&self, project: &Project) -> bool {
        let Some(photo) = project.photos.iter().find(|photo| photo.id == self.photo) else {
            return false;
        };
        let Some(look) = photo.current() else {
            return false;
        };
        photo.version == self.version
            && photo.versions.len() == self.versions
            && look.name == self.look.name
            && look.media == self.look.media
            && look.grade == self.look.grade
            && look.frame == self.look.frame
            && look.live_video == self.look.live_video
            && look.raw == self.look.raw
            && look.lens == self.look.lens
            && look.effects == self.look.effects
    }
}

#[cfg(test)]
mod tests {
    //! The bounds of these tests, guesses until they are run:
    //!
    //! | bound | value | what |
    //! |---|---|---|
    //! | `SAMPLE` | 1 | how far a sample of the PNG may be from the fake model's, in 16-bit codes |

    use std::cell::Cell;
    use std::path::Path;

    use clavilux_infer::{Cancel, InferError, Input, Output, OutputData};
    use clavilux_model::layers::{Hash, Layer, Selection};
    use clavilux_model::{Frame, Look, Op, Rect as PhotoRect};
    use clavilux_pixels::Plane;
    use serde_json::json;

    use super::{checked, enlarged, framed, named, outcome, taken_in, version_of, Writing, MEDIA};
    use crate::photo::jobs::remove::source_of;

    /// How far a sample of the PNG may be from what the fake model made, in codes of 16 bits (a
    /// guess until run).
    const SAMPLE: i32 = 1;

    /// A picture of `width` × `height` whose pixels tell where they are.
    fn picture(width: u32, height: u32) -> Plane<[f32; 3]> {
        let mut plane = Plane::new(width, height, [0.0_f32; 3]);
        for y in 0..height {
            for x in 0..width {
                *plane.at_mut(x, y) = shade(x, y, width, height);
            }
        }
        plane
    }

    /// The colour of pixel `(x, y)` of a picture of `width` × `height`.
    fn shade(x: u32, y: u32, width: u32, height: u32) -> [f32; 3] {
        let share = |at: u32, side: u32| {
            f32::from(u16::try_from(at).unwrap()) / f32::from(u16::try_from(side).unwrap())
        };
        [share(x, width), share(y, height), 0.25]
    }

    /// A model that makes its input `factor` times as large by repeating each pixel, and counts
    /// its runs.
    fn repeating(
        factor: usize,
        runs: &Cell<usize>,
    ) -> impl Fn(Vec<Input>) -> Result<Vec<Output>, InferError> + '_ {
        move |inputs: Vec<Input>| {
            runs.set(runs.get() + 1);
            let Input::F32 { shape, data } = &inputs[0] else {
                panic!("Real-ESRGAN takes floats");
            };
            let (height, width) = (shape[2], shape[3]);
            let (high, wide) = (height * factor, width * factor);
            let mut made = vec![0.0_f32; 3 * high * wide];
            for channel in 0..3 {
                for y in 0..high {
                    for x in 0..wide {
                        made[channel * high * wide + y * wide + x] =
                            data[channel * height * width + (y / factor) * width + x / factor];
                    }
                }
            }
            Ok(vec![Output {
                name: "output".to_owned(),
                shape: vec![
                    1,
                    3,
                    i64::try_from(high).unwrap(),
                    i64::try_from(wide).unwrap(),
                ],
                data: OutputData::F32(made),
            }])
        }
    }

    /// The names of the files in `folder`.
    fn files(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_result_longer_than_16384_on_a_side_is_refused_with_the_largest_factor_that_fits() {
        let Err(failed) = checked((6000, 4000), 4) else {
            panic!("24000 pixels is too long");
        };
        assert_eq!(failed.reason, "too_large");
        assert_eq!(failed.result, Some(json!({ "most_factor": 2 })));
        let Err(failed) = checked((100, 9000), 2) else {
            panic!("18000 pixels is too long");
        };
        assert_eq!(failed.result, Some(json!({ "most_factor": null })));
        assert!(checked((4096, 3000), 4).is_ok());
        assert!(checked((8192, 100), 2).is_ok());
    }

    #[test]
    fn a_result_too_large_is_refused_before_any_run_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let runs = Cell::new(0);
        let model = repeating(2, &runs);
        let into = Writing {
            folder: dir.path(),
            stem: "p1",
            factor: 2,
            model: "realesrgan_x2plus",
        };
        let Err(failed) = enlarged(
            &into,
            &picture(8193, 2),
            &model,
            &mut |_: f64| {},
            &Cancel::new(),
        ) else {
            panic!("16386 pixels is too long");
        };
        assert_eq!(failed.reason, "too_large");
        assert_eq!(runs.get(), 0);
        assert_eq!(files(dir.path()), [] as [String; 0]);
    }

    #[test]
    fn the_picture_is_written_as_a_png_of_16_bits_with_an_srgb_chunk_of_twice_its_size() {
        let dir = tempfile::tempdir().unwrap();
        let runs = Cell::new(0);
        let model = repeating(2, &runs);
        let writing = Writing {
            folder: dir.path(),
            stem: "p1",
            factor: 2,
            model: "realesrgan_x2plus",
        };
        let shares = std::cell::RefCell::new(Vec::new());
        let made = enlarged(
            &writing,
            &picture(301, 201),
            &model,
            &mut |share: f64| shares.borrow_mut().push(share),
            &Cancel::new(),
        )
        .unwrap();
        assert_eq!(made.size, (602, 402));
        assert_ne!(runs.get(), 0);
        let shares = shares.into_inner();
        assert!(shares.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!((shares.last().copied().unwrap() - 1.0).abs() < 1e-9);
        let name = made
            .path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(
            name.starts_with("p1-x2-")
                && made
                    .path
                    .extension()
                    .is_some_and(|extension| extension == "png"),
            "{name}"
        );
        assert_eq!(name.len(), "p1-x2-".len() + 16 + ".png".len());
        assert_eq!(files(dir.path()), [name]);
        let decoder = png::Decoder::new(std::io::BufReader::new(
            std::fs::File::open(made.path.as_path()).unwrap(),
        ));
        let mut reader = decoder.read_info().unwrap();
        let info = reader.info();
        assert_eq!((info.width, info.height), (602, 402));
        assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert!(info.srgb.is_some(), "it says that it is sRGB");
        let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut bytes).unwrap();
        for (x, y) in [(0, 0), (1, 1), (300, 200), (601, 401), (420, 17)] {
            let at = (y * 602 + x) * 6;
            let sample = |channel: usize| {
                i32::from(u16::from_be_bytes([
                    bytes[at + 2 * channel],
                    bytes[at + 2 * channel + 1],
                ]))
            };
            let wanted = shade(
                u32::try_from(x / 2).unwrap(),
                u32::try_from(y / 2).unwrap(),
                301,
                201,
            );
            for (channel, value) in wanted.iter().enumerate() {
                let code = (f64::from(*value) * 65_535.0).round();
                let code = i32::try_from(code as i64).unwrap();
                assert!(
                    (sample(channel) - code).abs() <= SAMPLE,
                    "({x}, {y}) channel {channel}: {} for {code}",
                    sample(channel)
                );
            }
        }
    }

    #[test]
    fn a_picture_enlarged_again_to_the_same_bytes_is_the_same_file() {
        let dir = tempfile::tempdir().unwrap();
        let runs = Cell::new(0);
        let model = repeating(4, &runs);
        let into = Writing {
            folder: dir.path(),
            stem: "p7",
            factor: 4,
            model: "realesrgan_x4plus",
        };
        let first = enlarged(&into, &picture(40, 30), &model, &mut |_| {}, &Cancel::new()).unwrap();
        let again = enlarged(&into, &picture(40, 30), &model, &mut |_| {}, &Cancel::new()).unwrap();
        assert_eq!(first.path, again.path);
        assert_eq!(first.size, (160, 120));
        assert_eq!(files(dir.path()).len(), 1);
    }

    #[test]
    fn a_cancelled_run_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let into = Writing {
            folder: dir.path(),
            stem: "p1",
            factor: 2,
            model: "realesrgan_x2plus",
        };
        let cancelled =
            |_: Vec<Input>| -> Result<Vec<Output>, InferError> { Err(InferError::Cancelled) };
        let Err(failed) = enlarged(
            &into,
            &picture(64, 64),
            &cancelled,
            &mut |_| {},
            &Cancel::new(),
        ) else {
            panic!("the run was cancelled");
        };
        assert_eq!(failed.reason, "cancelled");
        assert_eq!(files(dir.path()), [] as [String; 0]);
    }

    #[test]
    fn the_new_version_keeps_the_grade_and_effects_scales_the_crop_and_is_generated_without_lens() {
        let mut old = Look::new("Version 1");
        old.frame = Frame {
            crop: Some(PhotoRect {
                x: 10.0,
                y: 20.0,
                width: 100.0,
                height: 50.0,
            }),
            angle: 3.5,
            turns: 1,
            flip_horizontal: true,
            flip_vertical: false,
        };
        old.lens = Some(clavilux_model::lens::Lens::default());
        old.raw = Some(clavilux_model::raw::CameraRaw::default());
        old.selection = Some(Selection {
            mask: Hash("4".repeat(64)),
        });
        old.layers = vec![
            serde_json::from_value(json!({
                "id": "y3",
                "content": { "kind": "pixel", "pixels": "5".repeat(64) }
            }))
            .unwrap(),
            serde_json::from_value(json!({ "id": "grade", "content": { "kind": "grade" } }))
                .unwrap(),
        ];
        old.effects = Some(
            serde_json::from_value(json!({
                "grain": { "amount": 0.5, "size": 0.25, "roughness": 0.5 }
            }))
            .unwrap(),
        );
        // A picture of 300 × 200, made 600 × 400.
        let made = version_of(&old, (600, 400), 2);
        assert_eq!(made.name, "Version 1 ×2");
        assert_eq!(made.media.as_deref(), Some(MEDIA));
        assert_eq!(made.grade, old.grade);
        assert_eq!(made.effects, old.effects);
        assert_eq!(
            made.frame.crop,
            Some(PhotoRect {
                x: 20.0,
                y: 40.0,
                width: 200.0,
                height: 100.0,
            })
        );
        assert_eq!(
            (
                made.frame.turns,
                made.frame.flip_horizontal,
                made.frame.flip_vertical
            ),
            (1, true, false)
        );
        assert!((made.frame.angle - 3.5).abs() < 1e-12);
        assert!(made.generated);
        assert_eq!(made.lens, None);
        assert_eq!(made.raw, None);
        assert_eq!(made.selection, None);
        assert_eq!(made.preset, None);
        assert_eq!(made.layers, [] as [Layer; 0]);
    }

    #[test]
    fn a_crop_is_held_within_the_new_picture_and_a_long_name_is_cut_to_a_label() {
        let frame = Frame {
            crop: Some(PhotoRect {
                x: 250.0,
                y: 150.0,
                width: 100.0,
                height: 80.0,
            }),
            ..Frame::default()
        };
        let held = framed(&frame, 2.0, (600, 400)).crop.unwrap();
        assert!(held.x + held.width <= 600.0 && held.y + held.height <= 400.0);
        assert!((held.x - 500.0).abs() < 1e-9 && (held.width - 100.0).abs() < 1e-9);
        let long = "v".repeat(200);
        let name = named(&long, 4);
        assert_eq!(name.chars().count(), clavilux_model::grade::LONGEST_LABEL);
        assert!(name.ends_with(" ×4"));
    }

    #[test]
    fn the_enlarged_still_is_taken_in_as_media_and_its_version_made_current() {
        let dir = tempfile::tempdir().unwrap();
        let mut project =
            crate::photo::tests::project(&dir.path().join("still.png"), (40, 30), 0, false);
        project.next_id = 100;
        project.photos[0].current_mut().unwrap().frame.crop = Some(PhotoRect {
            x: 4.0,
            y: 6.0,
            width: 20.0,
            height: 10.0,
        });
        let runs = Cell::new(0);
        let model = repeating(2, &runs);
        let into = Writing {
            folder: dir.path(),
            stem: "p1",
            factor: 2,
            model: "realesrgan_x2plus",
        };
        let made = enlarged(&into, &picture(40, 30), &model, &mut |_| {}, &Cancel::new()).unwrap();
        let source = source_of(&project, "p1").unwrap();
        let look = version_of(source.look, made.size, 2);
        let media = taken_in(&made.path).unwrap();
        let done = outcome(&source, media, &look).unwrap();
        assert_eq!(
            done.result,
            json!({ "version": 1, "media": MEDIA, "omitted_layers": 0 })
        );
        assert!((done.check)(&project), "the photo is as the job read it");
        let kinds: Vec<&str> = done
            .changes
            .iter()
            .map(|change| change["op"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["add_media", "add_version", "choose_version"]);
        // The names of the change given ids, as the transaction gives them.
        let mut applied = project.clone();
        for change in &done.changes {
            let named = serde_json::to_string(change).unwrap().replace(MEDIA, "m50");
            let op: Op = serde_json::from_str(&named).unwrap();
            clavilux_model::apply(&mut applied, op).unwrap();
        }
        let photo = &applied.photos[0];
        assert_eq!((photo.versions.len(), photo.version), (2, 1));
        let current = photo.current().unwrap();
        assert_eq!(current.media.as_deref(), Some("m50"));
        assert!(current.generated);
        assert_eq!(current.lens, None);
        assert_eq!(
            current.frame.crop,
            Some(PhotoRect {
                x: 8.0,
                y: 12.0,
                width: 40.0,
                height: 20.0,
            })
        );
        let still = applied
            .media
            .iter()
            .find(|media| media.id == "m50")
            .unwrap();
        let video = still.facts.video.as_ref().unwrap();
        assert!(video.still);
        assert_eq!((video.width, video.height), (80, 60));
        let mut renamed = project.clone();
        "Renamed".clone_into(&mut renamed.photos[0].current_mut().unwrap().name);
        assert!(
            !(done.check)(&renamed),
            "a version changed meanwhile is stale"
        );
    }
}
