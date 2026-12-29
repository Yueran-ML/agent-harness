//! The `remove` job (photo plan P20; spec §11, §12.6.5 and D24): what a hole of a photo's picture
//! covers made what is likely to be behind it by `MI-GAN`, and laid into the version's Retouch
//! layer.
//!
//! - **The hole** is the mask given (an `r8` set of the picture), else the version's selection,
//!   else the object under a point of the photo (output pixels) that `EfficientSAM` finds on the
//!   picture below the Retouch layer, grown by [`GROW`] pixels; each is taken where it is at least
//!   one half ([`HALF`]).
//! - **What fills it** is made of what the Retouch layer repairs: the zone-L composite of the
//!   background and the layers up to and including that layer ("current and below", §9.1), turned
//!   upright as the models are given pictures (§2) and made 8-bit display sRGB. The pipeline is
//!   given it with the hole and runs once for each part of the hole (its components, those nearer
//!   each other than 128 pixels together) on a crop about the part
//!   (`clavilux_infer::models::migan`); only those crops are drawn, the rest of the picture that
//!   it is given is never read.
//! - **The seam**: what the model made is made linear Rec.2020 again, laid into the hole, and its
//!   seam corrected by the Laplace correction of §9.2 (`retouch::seam_corrected`), so that what the
//!   8 bits clipped or rounded about the hole (highlights above white, colours beyond sRGB) meets
//!   the picture there.
//! - **The write**: each part into the Retouch layer of §7.7 (the one there, or a new one directly
//!   below the lowest warp, §3.11), marked `generated` (`retouch::write_patch`, its tiles stored
//!   before the change is applied), all in one change: one step.
//!
//! Every run of a model is given the job's cancel, and a model that cannot be run fails the job
//! before anything is read (`model`, with `{model}`). The helpers that the `upscale` job shares
//! with this one are here too ([`Source`], [`ready`] and the failures).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    reason = "places and sides of pixels counted in floats and back, far below 2^24, and shares \
              of the display made bytes once rounded and held to 0..=255"
)]

use std::sync::Arc;

use clavilux_compose::Gpu;
use clavilux_infer::models::{efficientsam, migan, Run};
use clavilux_infer::{InferError, Input, Runtime};
use clavilux_model::layers::{self, Affine, Layer, LayerContent};
use clavilux_model::{Look, Media, Photo, Project};
use clavilux_pixels::{raster, read_r8, Digest, Format, PixelsError, Plane, Rect, Store};
use serde_json::{json, Value};

use super::{EngineParts, JobContext, JobFailure, JobOutcome};
use crate::photo::draw::{self, upright_of};
use crate::photo::geometry::Dihedral;
use crate::photo::pictures::{self, Pictured};
use crate::photo::retouch::{self, RetouchWrite};
use crate::photo::select;
use crate::photo::stack::{self, StackParts};
use crate::photo::still::Wanted;
use crate::photo::Prober;
use crate::rpc::Fault;

/// The model that fills the hole, and its file (§12.6.5).
const MIGAN: &str = "migan";
const MIGAN_FILE: &str = "migan_pipeline_v2.onnx";

/// The model that finds the object under a point, and its two files (§12.6.6).
const SAM: &str = "efficientsam_ti";
const SAM_ENCODER: &str = "efficient_sam_vitt_encoder.onnx";
const SAM_DECODER: &str = "efficient_sam_vitt_decoder.onnx";

/// How far the object found under a point is grown, in picture pixels (§11).
pub const GROW: f64 = 4.0;

/// The longest side of the picture that the object under a point is looked for on (§12.6.6).
const SAM_LONGEST: u32 = 1024;

/// Where a mask is taken as the hole: at least one half.
pub const HALF: u8 = 128;

/// The name of a Retouch layer that the job makes where the asker gives none (§7.2).
const RETOUCH: &str = "Retouch";

/// What the change names a Retouch layer that it makes by (`$names`), which the job's result names
/// too: the jobs tell the id that the engine gave it in its place.
const MADE: &str = "$removed";

/// The reasons of the engine's faults that the page has words for (§17.3), kept as they are.
const WORDED: [&str; 6] = [
    "missing_pixels",
    "pixels_format",
    "pixels_size",
    "layer_locked",
    "stale",
    "cancelled",
];

/// Remove what a hole of the current version of `photo` covers (§11 `remove`: `mask?`, else the
/// selection, or `point?`), into its Retouch layer: one change, whose result names the layer.
///
/// # Errors
/// Params that it does not take (`params`); a model that cannot be run (`model`); a mask that is
/// not there, of another format or of another size than the picture (`missing_pixels`,
/// `pixels_format`, `pixels_size`); nothing to remove (`empty`); the job cancelled (`cancelled`);
/// and what the engine fails to draw or write (`failed`).
pub fn run(
    context: &mut JobContext<'_>,
    photo: &str,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked = asked(params)?;
    let project = snapshot(&context.parts);
    let source = source_of(&project, photo)?;
    if matches!(asked, Asked::Selection) {
        selection_of(source.look)?;
    }
    let mut missing = Vec::new();
    (context.progress)("model", 0.0);
    let mut missing_failure = None;
    for (model, files) in [
        (MIGAN, &[MIGAN_FILE][..]),
        (SAM, &[SAM_ENCODER, SAM_DECODER][..]),
    ] {
        if model == SAM && !matches!(asked, Asked::Point(_)) {
            continue;
        }
        if let Err(error) = ready(&context.parts.ai, model, files) {
            if error.reason != "model" {
                return Err(error);
            }
            missing.push(model);
            missing_failure.get_or_insert(error);
        }
    }
    if let Some(mut error) = missing_failure {
        error.result = Some(json!({"model": missing[0], "models": missing}));
        return Err(error);
    }
    (context.progress)("reading", 0.1);
    let size = picture_size(&context.parts.prober, &source)?;
    let (_, until) = retouch_of(&source.look.layers);
    let hole = match asked {
        Asked::Mask(digest) => hole_of_set(&context.parts.pixels, &digest, size)?,
        Asked::Selection => {
            let digest = selection_of(source.look)?;
            hole_of_set(&context.parts.pixels, &digest, size)?
        }
        Asked::Point(point) => {
            (context.progress)("model", 0.25);
            pointed(context, &source, point, size, until)?
        }
    };
    if context.cancelled() {
        return Err(cancelled());
    }
    let plan = Plan::of(&hole, upright_of(source.media), &context.cancel).ok_or_else(|| {
        if context.cancelled() {
            cancelled()
        } else {
            failure("empty", "there is nothing to remove")
        }
    })?;
    drop(hole);
    let (composites, gpu) = composites_of(&context.parts, &source, &plan, until)?;
    (context.progress)("filling", 0.55);
    let patches = filled(context, &plan, &composites, &gpu)?;
    drop(composites);
    (context.progress)("writing", 0.9);
    let name = context.name.clone().unwrap_or_else(|| RETOUCH.to_owned());
    let written = wrote(&context.parts.pixels, photo, source.look, &name, &patches)?;
    (context.progress)("writing", 1.0);
    Ok(outcome(&source, written))
}

/// What the job is asked to remove.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    /// The hole that this set makes: an `r8` mask of the picture.
    Mask(Digest),
    /// The version's selection.
    Selection,
    /// The object under this point of the photo, in output pixels.
    Point([f64; 2]),
}

/// What `params` ask: a mask, a point, or (neither given) the selection.
///
/// # Errors
/// Both a mask and a point, a mask that is not the hash of a stored set, or a point that is not
/// two finite numbers (`params`).
fn asked(params: &Value) -> Result<Asked, JobFailure> {
    if !params.as_object().is_some_and(|object| {
        object
            .keys()
            .all(|name| matches!(name.as_str(), "kind" | "point" | "mask"))
    }) {
        return Err(failure(
            "params",
            "remove accepts only kind and an optional mask or point",
        ));
    }
    let given = |name: &str| params.get(name).filter(|value| !value.is_null());
    match (given("mask"), given("point")) {
        (Some(_), Some(_)) => Err(failure(
            "params",
            "remove takes a mask or a point, not both",
        )),
        (Some(mask), None) => mask
            .as_str()
            .and_then(Digest::parse)
            .filter(|digest| !digest.is_provisional())
            .map(Asked::Mask)
            .ok_or_else(|| {
                failure(
                    "params",
                    "the mask of remove is the hash of a stored set: 64 hexadecimal digits",
                )
            }),
        (None, Some(point)) => point_of(point).map(Asked::Point).ok_or_else(|| {
            failure(
                "params",
                "the point of remove is [x, y], in pixels of the photo",
            )
        }),
        (None, None) => Ok(Asked::Selection),
    }
}

/// A point written `[x, y]`, of finite numbers.
fn point_of(value: &Value) -> Option<[f64; 2]> {
    let [x, y] = value.as_array()?.as_slice() else {
        return None;
    };
    let point = [x.as_f64()?, y.as_f64()?];
    point.iter().all(|value| value.is_finite()).then_some(point)
}

/// The digest of the version's selection.
///
/// # Errors
/// Nothing is selected (`empty`), or its hash is not one (`params`).
fn selection_of(look: &Look) -> Result<Digest, JobFailure> {
    let selection = look
        .selection
        .as_ref()
        .ok_or_else(|| failure("empty", "nothing is painted or selected to remove"))?;
    Digest::parse(&selection.mask.0)
        .ok_or_else(|| failure("params", "the selection is not the hash of a set"))
}

/// The photo that a job is of, as it read it: the project, the photo, its current version's look
/// and the media that the version starts from.
pub(super) struct Source<'p> {
    pub project: &'p Project,
    pub photo: &'p Photo,
    pub look: &'p Look,
    pub media: &'p Media,
}

/// The photo `photo` of `project`, as a job reads it.
///
/// # Errors
/// There is no such photo or media, or the photo has no current version (`failed`).
pub(super) fn source_of<'p>(project: &'p Project, photo: &str) -> Result<Source<'p>, JobFailure> {
    let (found, media) = draw::photo_of(project, photo).map_err(failure_of)?;
    let look = found.current().ok_or_else(|| {
        failure(
            "failed",
            format!("photo {photo} has no version {}", found.version),
        )
    })?;
    Ok(Source {
        project,
        photo: found,
        look,
        media,
    })
}

/// The project as the engine has it now, a snapshot that the job reads without the lock.
pub(super) fn snapshot(parts: &EngineParts) -> Arc<Project> {
    parts.state.blocking_lock().snapshot()
}

/// The size of the picture that the version starts from (§2: its still's size as it is stored,
/// which every mask and selection of it is of).
///
/// # Errors
/// Its picture cannot be read (`failed`).
pub(super) fn picture_size(prober: &Prober, source: &Source<'_>) -> Result<(u32, u32), JobFailure> {
    prober
        .library()
        .picture(&Wanted::any(source.media, source.look.raw.as_ref()))
        .map(|picture| picture.still.size())
        .map_err(failure_of)
}

/// That the files of `model` can be run, before the job reads anything (§11: a kind that needs a
/// model that is not installed fails at once): the session of each made now, which the runs then
/// take as it is.
///
/// # Errors
/// A file is not installed, cannot be trusted, or the runtime does not load (`model`, with
/// `{model}`).
pub(super) fn ready(ai: &Runtime, model: &str, files: &[&str]) -> Result<(), JobFailure> {
    for file in files {
        ai.session(model, file)
            .map_err(|error| inferred(model, &error))?;
    }
    Ok(())
}

/// The failure of a job: `reason`, and words for a person.
pub(super) fn failure(reason: &'static str, message: impl Into<String>) -> JobFailure {
    JobFailure {
        reason,
        message: message.into(),
        result: None,
    }
}

/// The failure of a job that was cancelled.
pub(super) fn cancelled() -> JobFailure {
    failure("cancelled", "the job was cancelled")
}

/// The failure of a job whose run of `model` met `error`: `cancelled` where the run was cancelled,
/// else `model` (a model that is missing or damaged, a runtime that does not load, a run that
/// failed), the model named in its result so that the page can say where to get it.
pub(super) fn inferred(model: &str, error: &InferError) -> JobFailure {
    if matches!(error, InferError::Cancelled) {
        return cancelled();
    }
    JobFailure {
        reason: error.reason(),
        message: format!("{model}: {error}"),
        result: Some(json!({ "model": model })),
    }
}

/// The failure of a job that the engine could not draw or read for: the fault's reason where the
/// page has words for it, else `failed`; its words, and its data as the result.
pub(super) fn failure_of(fault: Fault) -> JobFailure {
    let reason = fault
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str)
        .and_then(|reason| WORDED.iter().copied().find(|worded| *worded == reason))
        .unwrap_or("failed");
    JobFailure {
        reason,
        message: fault.message,
        result: fault.data,
    }
}

/// The failure of a job that the pixel store could not read or write for.
fn pixels_failure(error: &PixelsError) -> JobFailure {
    match error {
        PixelsError::Missing(digest) => JobFailure {
            reason: "missing_pixels",
            message: error.to_string(),
            result: Some(json!({ "hash": digest.hex() })),
        },
        PixelsError::Format(_) => failure("pixels_format", error.to_string()),
        _ => failure("pixels", format!("the pixel store: {error}")),
    }
}

/// The Retouch layer of `layers` as §7.7 finds it (the topmost pixel layer marked `retouch` below
/// the grade layer that is not locked), or none; and how many layers from the bottom what it
/// repairs is made of
/// (§9.1, "current and below"): up to and including it, or, where a new one is to be made, those
/// below the place that §3.11 gives it (directly below the lowest warp below the grade layer,
/// else directly below the grade layer).
fn retouch_of(layers: &[Layer]) -> (Option<usize>, usize) {
    let grade = layers::grade_index(layers).unwrap_or(layers.len());
    let below = &layers[..grade];
    let found = below.iter().rposition(|layer| {
        layer.visible
            && !layer.locked
            && matches!(layer.content, LayerContent::Pixel { retouch: true, .. })
    });
    if let Some(at) = found {
        return (Some(at), at + 1);
    }
    let place = below
        .iter()
        .position(|layer| {
            matches!(
                layer.content,
                LayerContent::Liquify { .. } | LayerContent::Reshape(_)
            )
        })
        .unwrap_or(grade);
    (None, place)
}

/// The hole that the `r8` set `digest` makes of a picture of `size`: where it is at least one
/// half.
///
/// # Errors
/// It is not there (`missing_pixels`), not a mask (`pixels_format`), not of the picture's size
/// (`pixels_size`), or cannot be read (`pixels`).
fn hole_of_set(store: &Store, digest: &Digest, size: (u32, u32)) -> Result<Plane<u8>, JobFailure> {
    let set = store.set(digest).map_err(|error| pixels_failure(&error))?;
    if set.format != Format::R8 || set.cell != 1 {
        return Err(failure(
            "pixels_format",
            "the hole of remove is a mask: an r8 set of cell 1",
        ));
    }
    if (set.width, set.height) != size {
        return Err(failure(
            "pixels_size",
            format!(
                "a mask of {} × {} for a picture of {} × {}",
                set.width, set.height, size.0, size.1
            ),
        ));
    }
    let mask = read_r8(store, &set, whole(size), 0).map_err(|error| pixels_failure(&error))?;
    Ok(taken(&mask))
}

/// The rectangle of the whole of a picture of `size`.
fn whole(size: (u32, u32)) -> Rect {
    Rect {
        x0: 0,
        y0: 0,
        x1: i64::from(size.0),
        y1: i64::from(size.1),
    }
}

/// `mask` taken where it is at least one half: 255 there, 0 elsewhere.
fn taken(mask: &Plane<u8>) -> Plane<u8> {
    Plane {
        width: mask.width,
        height: mask.height,
        data: mask
            .data
            .iter()
            .map(|&value| if value >= HALF { 255 } else { 0 })
            .collect(),
    }
}

/// The hole of the object under `point` (output pixels): the picture below the Retouch layer drawn
/// for `EfficientSAM` (at most [`SAM_LONGEST`] on its long side), the object that it finds there,
/// laid on the picture of `size` and grown by [`GROW`] pixels.
///
/// # Errors
/// The point is not on the photo (`params`); what the drawing and the runs fail with; nothing is
/// found there (`empty`).
fn pointed(
    context: &JobContext<'_>,
    source: &Source<'_>,
    point: [f64; 2],
    size: (u32, u32),
    until: usize,
) -> Result<Plane<u8>, JobFailure> {
    let parts = &context.parts;
    let (project, photo, look) = (source.project, source.photo.id.as_str(), source.look);
    let (at, pictured) = parts
        .prober
        .with(|drawer| {
            let at = select::picture_of_output(project, drawer, photo, point)?;
            let mut stack = StackParts {
                store: parts.pixels.as_ref(),
                drawer,
                project,
                photo,
                look,
            };
            let below = (until > 0).then_some(until);
            let pictured = pictures::display_plane(&mut stack, below, SAM_LONGEST)?;
            Ok((at, pictured))
        })
        .map_err(failure_of)?;
    let on = (0.0..f64::from(size.0)).contains(&at[0]) && (0.0..f64::from(size.1)).contains(&at[1]);
    if !on {
        return Err(failure("params", "the point of remove is not on the photo"));
    }
    let (ai, cancel) = (&parts.ai, &context.cancel);
    let embed = |inputs: Vec<Input>| ai.run(SAM, SAM_ENCODER, inputs, cancel);
    let segment = |inputs: Vec<Input>| ai.run(SAM, SAM_DECODER, inputs, cancel);
    object_hole(&pictured, at, size, &embed, &segment)
}

/// The hole of the object of `pictured` under `at` (picture pixels) that `EfficientSAM` finds
/// through the runs of its encoder (`embed`) and its decoder (`segment`), laid on the picture of
/// `size` through the plane's affine, and grown by [`GROW`] pixels.
///
/// # Errors
/// What the runs fail with (`cancelled`, `model`); the plane has no map back to the picture
/// (`failed`); nothing is found there (`empty`).
fn object_hole(
    pictured: &Pictured,
    at: [f64; 2],
    size: (u32, u32),
    embed: Run<'_>,
    segment: Run<'_>,
) -> Result<Plane<u8>, JobFailure> {
    let to_plane = pictured.to_picture.inverse().ok_or_else(|| {
        failure(
            "failed",
            "the picture given to the model is not mapped onto the photo's picture",
        )
    })?;
    let (x, y) = to_plane.apply((at[0], at[1]));
    let points = [([x as f32, y as f32], efficientsam::POINT)];
    let found = efficientsam::segment(&pictured.plane, &points, embed, segment)
        .map_err(|error| inferred(SAM, &error))?;
    let laid = laid_on(&found, &pictured.to_picture, size)
        .ok_or_else(|| failure("empty", "there is no object under the point"))?;
    Ok(taken(&raster::grow(&laid, GROW)))
}

/// `found` (1 inside, 0 outside, in the pixels of the plane that `to_picture` takes to the
/// picture's, centres at `+0.5` in both) laid on the picture of `size`: each pixel of the picture
/// read bilinearly where it is on the plane, 255 where that is at least one half; none where
/// nothing is inside.
fn laid_on(found: &Plane<f32>, to_picture: &Affine, size: (u32, u32)) -> Option<Plane<u8>> {
    let to_plane = to_picture.inverse()?;
    let inside = inside_of(found)?;
    let [x0, y0, x1, y1] = picture_bounds(inside, to_picture, size);
    let mut laid = Plane::new(size.0, size.1, 0_u8);
    let mut any = false;
    for y in y0..y1 {
        for x in x0..x1 {
            let (u, v) = to_plane.apply((f64::from(x) + 0.5, f64::from(y) + 0.5));
            if bilinear(found, u - 0.5, v - 0.5) >= 0.5 {
                *laid.at_mut(x, y) = 255;
                any = true;
            }
        }
    }
    any.then_some(laid)
}

/// The box of the pixels of `found` that are inside (above one half): x0, y0, x1, y1 of its
/// pixels, the ends left out; none where there is none.
fn inside_of(found: &Plane<f32>) -> Option<[u32; 4]> {
    let mut bounds: Option<[u32; 4]> = None;
    let width = found.width.max(1) as usize;
    for (index, value) in found.data.iter().enumerate() {
        if *value <= 0.5 {
            continue;
        }
        let (x, y) = ((index % width) as u32, (index / width) as u32);
        bounds = Some(
            bounds.map_or([x, y, x + 1, y + 1], |[left, top, right, bottom]| {
                [left.min(x), top.min(y), right.max(x + 1), bottom.max(y + 1)]
            }),
        );
    }
    bounds
}

/// The pixels of the picture of `size` (x0, y0, x1, y1, the ends left out) that the box `inside`
/// of the plane's pixels lies over through `to_picture`, a pixel more each way.
fn picture_bounds(inside: [u32; 4], to_picture: &Affine, size: (u32, u32)) -> [u32; 4] {
    let corners = [
        (inside[0], inside[1]),
        (inside[2], inside[1]),
        (inside[0], inside[3]),
        (inside[2], inside[3]),
    ]
    .map(|(x, y)| to_picture.apply((f64::from(x), f64::from(y))));
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for (x, y) in corners {
        low = [low[0].min(x), low[1].min(y)];
        high = [high[0].max(x), high[1].max(y)];
    }
    let held = |value: f64, side: u32| value.clamp(0.0, f64::from(side)) as u32;
    [
        held(low[0].floor() - 1.0, size.0),
        held(low[1].floor() - 1.0, size.1),
        held(high[0].ceil() + 1.0, size.0),
        held(high[1].ceil() + 1.0, size.1),
    ]
}

/// `plane` read at `(x, y)` of its pixels (the centre of pixel `i` at `i`), bilinearly, its edge
/// pixels beyond its edges.
fn bilinear(plane: &Plane<f32>, x: f64, y: f64) -> f32 {
    let (left, top) = (x.floor(), y.floor());
    let (across, down) = ((x - left) as f32, (y - top) as f32);
    let (left, top) = (left as i64, top as i64);
    let upper = plane.clamped(left, top) * (1.0 - across) + plane.clamped(left + 1, top) * across;
    let lower =
        plane.clamped(left, top + 1) * (1.0 - across) + plane.clamped(left + 1, top + 1) * across;
    upper * (1.0 - down) + lower * down
}

/// A hole made ready for the pipeline (§12.6.5): turned upright as the models are given pictures
/// (§2), with its parts and the crop that each is filled in.
struct Plan {
    /// How the picture is put upright.
    upright: Dihedral,
    /// The hole of the upright picture: 255 in it.
    hole: Plane<u8>,
    /// Its parts, in the order that the pipeline fills them.
    parts: Vec<Part>,
}

/// A part of a hole, which one run of the pipeline fills.
struct Part {
    /// Its pixels, by their places in the upright picture, row by row.
    pixels: Vec<usize>,
    /// The crop that it is filled in: x, y, width and height of the upright picture.
    crop: [u32; 4],
    /// That crop in the picture as it is stored.
    stored: Rect,
}

/// A part filled: what goes into the Retouch layer at `origin` (picture pixels, as stored), where
/// `mask` is.
struct Patch {
    origin: (i64, i64),
    pixels: Plane<[f32; 4]>,
    mask: Plane<u8>,
}

impl Plan {
    /// The plan of `hole` (255 in it, of the picture as it is stored), which `upright` puts
    /// upright; none where the hole is empty. Its parts and their crops are those that the
    /// pipeline finds itself (`migan::components`, `migan::crop_of`), so that the crops drawn for
    /// it are the ones that it reads.
    fn of(hole: &Plane<u8>, upright: Dihedral, cancel: &clavilux_infer::Cancel) -> Option<Plan> {
        let hole = turned(hole, upright);
        let (width, height) = (hole.width, hole.height);
        let parts: Vec<Part> = migan::planned(&hole, cancel)?
            .into_iter()
            .map(|component| {
                let crop = migan::crop_of(component.bounds, width, height);
                Part {
                    stored: stored_rect(crop, upright, (width, height)),
                    crop,
                    pixels: component.pixels,
                }
            })
            .collect();
        (!parts.is_empty()).then_some(Plan {
            upright,
            hole,
            parts,
        })
    }

    /// The crop of each part, of the picture as it is stored: what is drawn for it.
    fn rects(&self) -> impl Iterator<Item = Rect> + '_ {
        self.parts.iter().map(|part| part.stored)
    }

    /// The patches of the parts. `composites` are what lies below the Retouch layer over each
    /// part's stored crop (premultiplied linear Rec.2020, in the order of the parts): made display
    /// bytes, turned upright and laid into one picture, which the pipeline fills through `run`;
    /// each part's result turned back, made linear and laid into the hole, its seam corrected (on
    /// `gpu` where it is given).
    ///
    /// # Errors
    /// What the pipeline fails with.
    fn filled(
        &self,
        composites: &[Plane<[f32; 4]>],
        run: Run<'_>,
        gpu: Option<&Arc<Gpu>>,
    ) -> Result<Vec<Patch>, InferError> {
        let mut picture = Plane::new(self.hole.width, self.hole.height, [0_u8; 3]);
        for (part, composite) in self.parts.iter().zip(composites) {
            let shown = turned(&displayed(composite), self.upright);
            paste(&mut picture, &shown, (part.crop[0], part.crop[1]));
        }
        let crops = self
            .parts
            .iter()
            .map(|part| (part.crop, part.pixels.as_slice()));
        let made = migan::fill_parts(&picture, &self.hole, crops, run)?;
        drop(picture);
        Ok(self
            .parts
            .iter()
            .zip(composites)
            .map(|(part, composite)| self.patch(part, composite, &made, gpu))
            .collect())
    }

    /// The patch of `part`: what the pipeline `made` of its crop, turned back as the picture is
    /// stored and made linear, laid over `composite` in the part with its seam corrected.
    fn patch(
        &self,
        part: &Part,
        composite: &Plane<[f32; 4]>,
        made: &Plane<[u8; 3]>,
        gpu: Option<&Arc<Gpu>>,
    ) -> Patch {
        let source = linear(&turned(&cut(made, part.crop), self.upright.inverse()));
        let mask = self.mask_of(part);
        let pixels = retouch::seam_corrected(gpu, composite, &source, &mask);
        Patch {
            origin: (part.stored.x0, part.stored.y0),
            pixels,
            mask,
        }
    }

    /// The mask of `part` over its stored crop: 255 at its pixels.
    fn mask_of(&self, part: &Part) -> Plane<u8> {
        let (width, height) = size_of(part.stored);
        let mut mask = Plane::new(width, height, 0_u8);
        let back = self.upright.inverse();
        let size = (f64::from(self.hole.width), f64::from(self.hole.height));
        let across = self.hole.width.max(1) as usize;
        for &index in &part.pixels {
            let (column, row) = ((index % across) as u32, (index / across) as u32);
            let (x, y) = back.apply((f64::from(column) + 0.5, f64::from(row) + 0.5), size);
            let (x, y) = (
                x.floor() as i64 - part.stored.x0,
                y.floor() as i64 - part.stored.y0,
            );
            if let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) {
                if x < width && y < height {
                    *mask.at_mut(x, y) = 255;
                }
            }
        }
        mask
    }
}

/// The samples across and down of `rect`.
fn size_of(rect: Rect) -> (u32, u32) {
    (
        u32::try_from(rect.x1 - rect.x0).unwrap_or(0),
        u32::try_from(rect.y1 - rect.y0).unwrap_or(0),
    )
}

/// `plane` turned as `dihedral` turns a picture: each of its pixels where the turn takes it.
fn turned<T: Copy>(plane: &Plane<T>, dihedral: Dihedral) -> Plane<T> {
    if dihedral == Dihedral::IDENTITY || plane.data.is_empty() {
        return plane.clone();
    }
    let (width, height) = dihedral.size((plane.width, plane.height));
    let back = dihedral.inverse();
    let size = (f64::from(width), f64::from(height));
    let (last_x, last_y) = (plane.width - 1, plane.height - 1);
    let mut data = Vec::with_capacity(plane.data.len());
    for row in 0..height {
        for column in 0..width {
            let (x, y) = back.apply((f64::from(column) + 0.5, f64::from(row) + 0.5), size);
            let x = (x.floor().max(0.0) as u32).min(last_x);
            let y = (y.floor().max(0.0) as u32).min(last_y);
            data.push(plane.at(x, y));
        }
    }
    Plane {
        width,
        height,
        data,
    }
}

/// The rectangle of the picture as it is stored that `crop` (x, y, width and height of the upright
/// picture of `size`, which `upright` made) is of.
fn stored_rect(crop: [u32; 4], upright: Dihedral, size: (u32, u32)) -> Rect {
    let back = upright.inverse();
    let size = (f64::from(size.0), f64::from(size.1));
    let first = back.apply((f64::from(crop[0]), f64::from(crop[1])), size);
    let last = back.apply(
        (f64::from(crop[0] + crop[2]), f64::from(crop[1] + crop[3])),
        size,
    );
    Rect {
        x0: first.0.min(last.0).round() as i64,
        y0: first.1.min(last.1).round() as i64,
        x1: first.0.max(last.0).round() as i64,
        y1: first.1.max(last.1).round() as i64,
    }
}

/// `composite` (premultiplied linear Rec.2020, opaque) as display bytes, as the pipeline takes
/// pictures.
fn displayed(composite: &Plane<[f32; 4]>) -> Plane<[u8; 3]> {
    Plane {
        width: composite.width,
        height: composite.height,
        data: composite
            .data
            .iter()
            .map(|&pixel| pictures::to_display(pixel).map(byte))
            .collect(),
    }
}

/// A share of the display, 0..1, as a byte.
fn byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// What the pipeline made, display bytes, as opaque premultiplied linear Rec.2020.
fn linear(made: &Plane<[u8; 3]>) -> Plane<[f32; 4]> {
    Plane {
        width: made.width,
        height: made.height,
        data: made
            .data
            .iter()
            .map(|pixel| {
                let [r, g, b] = pictures::from_display(pixel.map(|value| f32::from(value) / 255.0));
                [r, g, b, 1.0]
            })
            .collect(),
    }
}

/// The pixels of `crop` (x, y, width and height, within `plane`) of `plane`.
fn cut<T: Copy>(plane: &Plane<T>, crop: [u32; 4]) -> Plane<T> {
    let [x, y, width, height] = crop;
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for row in y..y + height {
        let start = row as usize * plane.width as usize + x as usize;
        data.extend_from_slice(&plane.data[start..start + width as usize]);
    }
    Plane {
        width,
        height,
        data,
    }
}

/// `plane` put into `into` with its top left at `at`, within it.
fn paste<T: Copy>(into: &mut Plane<T>, plane: &Plane<T>, at: (u32, u32)) {
    let wide = plane.width as usize;
    for row in 0..plane.height {
        let from = row as usize * wide;
        let to = (at.1 + row) as usize * into.width as usize + at.0 as usize;
        into.data[to..to + wide].copy_from_slice(&plane.data[from..from + wide]);
    }
}

/// What lies below the Retouch layer over each crop of a plan, and the card that it was drawn
/// on: a named type, as clippy's `type_complexity` counts the whole of it as too much.
type Composites = (Vec<Plane<[f32; 4]>>, Arc<Gpu>);

/// What lies below the Retouch layer (`until` layers from the bottom) over each crop of `plan`,
/// drawn through the engine's prober in one turn; and the card that it was drawn on, which the
/// seams are corrected on.
///
/// # Errors
/// What the drawing fails with.
fn composites_of(
    parts: &EngineParts,
    source: &Source<'_>,
    plan: &Plan,
    until: usize,
) -> Result<Composites, JobFailure> {
    let (project, photo, look) = (source.project, source.photo.id.as_str(), source.look);
    parts
        .prober
        .with(|drawer| {
            let gpu = Arc::clone(drawer.gpu());
            let mut stack = StackParts {
                store: parts.pixels.as_ref(),
                drawer,
                project,
                photo,
                look,
            };
            let composites = plan
                .rects()
                .map(|rect| stack::composite_until(&mut stack, until, rect, 0))
                .collect::<Result<Vec<_>, Fault>>()?;
            Ok((composites, gpu))
        })
        .map_err(failure_of)
}

/// The patches of `plan`: the pipeline run through the engine's runtime with the job's cancel.
///
/// # Errors
/// What the pipeline fails with (`cancelled`, `model`).
fn filled(
    context: &JobContext<'_>,
    plan: &Plan,
    composites: &[Plane<[f32; 4]>],
    gpu: &Arc<Gpu>,
) -> Result<Vec<Patch>, JobFailure> {
    let (ai, cancel) = (&context.parts.ai, &context.cancel);
    let run = |inputs: Vec<Input>| ai.run(MIGAN, MIGAN_FILE, inputs, cancel);
    plan.filled(composites, &run, Some(gpu))
        .map_err(|error| inferred(MIGAN, &error))
}

/// What the job writes: the op that puts every patch into the Retouch layer (an `add_layer` of a
/// new one, or a `set_layer` of its content), and that layer's id where it was there.
struct Wrote {
    op: Value,
    layer: Option<String>,
}

/// `patches` written into the Retouch layer of `look`, the current version of `photo`
/// (`retouch::write_patch`, their tiles stored, the layer marked `generated`), one after another
/// into the layer as the one before left it, so that one op holds them all: a new layer named
/// [`MADE`] in it.
///
/// # Errors
/// What writing them fails with; there is no patch (`empty`).
fn wrote(
    store: &Store,
    photo: &str,
    look: &Look,
    name: &str,
    patches: &[Patch],
) -> Result<Wrote, JobFailure> {
    let mut running = look.clone();
    let mut target: Option<String> = None;
    let mut first: Option<RetouchWrite> = None;
    let mut content: Option<LayerContent> = None;
    for patch in patches {
        let write = retouch::write_patch(
            store,
            photo,
            &running,
            target.as_deref(),
            name,
            patch.origin,
            &patch.pixels,
            &patch.mask,
            true,
            true,
        )
        .map_err(failure_of)?;
        let id = match (&target, &write.layer) {
            (Some(id), _) | (None, Some(id)) => id.clone(),
            (None, None) => planned(&mut running, &write)?,
        };
        held(&mut running, &id, &write.content);
        target = Some(id);
        content = Some(write.content.clone());
        if first.is_none() {
            first = Some(write);
        }
    }
    let (Some(first), Some(content)) = (first, content) else {
        return Err(failure("empty", "there is nothing to remove"));
    };
    let made = first.layer.is_none().then_some(MADE);
    Ok(Wrote {
        op: finished(first.op, photo, &content, made)?,
        layer: first.layer,
    })
}

/// The new Retouch layer that `write` adds (in its `add_layer`) put into `running` where §3.11
/// puts it, under an id of its own, so that the next part is written into it: that id.
///
/// # Errors
/// Its op holds no layer (`failed`).
fn planned(running: &mut Look, write: &RetouchWrite) -> Result<String, JobFailure> {
    let mut layer: Layer = write
        .op
        .get("layer")
        .cloned()
        .and_then(|layer| serde_json::from_value(layer).ok())
        .ok_or_else(|| failure("failed", "the Retouch layer to be made is not a layer"))?;
    let id = unused(&running.layers);
    layer.id.clone_from(&id);
    if running.layers.is_empty() {
        running.layers.push(Layer::grade());
    }
    let (_, place) = retouch_of(&running.layers);
    running.layers.insert(place, layer);
    Ok(id)
}

/// An id that no layer of `layers` has, for the Retouch layer that the job plans.
fn unused(layers: &[Layer]) -> String {
    let used = |id: &str| layers.iter().any(|layer| layer.id == id);
    let mut id = "removing".to_owned();
    let mut number = 0_u32;
    while used(&id) {
        number += 1;
        id = format!("removing{number}");
    }
    id
}

/// The layer `id` of `running` given `content`.
fn held(running: &mut Look, id: &str, content: &LayerContent) {
    if let Some(layer) = running.layers.iter_mut().find(|layer| layer.id == id) {
        layer.content = content.clone();
    }
}

/// `op` (the `add_layer` or `set_layer` that the first patch made) of the photo `photo`, with the
/// content that the last patch left, and a layer that it adds named `made`.
///
/// # Errors
/// It holds no content (`failed`).
fn finished(
    mut op: Value,
    photo: &str,
    content: &LayerContent,
    made: Option<&str>,
) -> Result<Value, JobFailure> {
    let content =
        serde_json::to_value(content).map_err(|error| failure("failed", error.to_string()))?;
    let path = if op.pointer("/layer/content").is_some() {
        "/layer/content"
    } else {
        "/content"
    };
    let slot = op
        .pointer_mut(path)
        .ok_or_else(|| failure("failed", "the change of the Retouch layer holds no content"))?;
    *slot = content;
    if let Some(made) = made {
        if let Some(layer) = op.get_mut("layer").and_then(Value::as_object_mut) {
            layer.insert("id".to_owned(), json!(made));
        }
    }
    if let Some(fields) = op.as_object_mut() {
        fields.insert("photo".to_owned(), json!(photo));
    }
    Ok(op)
}

/// The outcome of the job: its one change, what it read held to be so when it is applied, and the
/// layer that it wrote into: the one there, or a new one by the name that the change gives it
/// ([`MADE`]), which the jobs tell as the id that the engine gave it.
fn outcome(source: &Source<'_>, wrote: Wrote) -> JobOutcome {
    let read = Read {
        photo: source.photo.id.clone(),
        version: source.photo.version,
        look: source.look.clone(),
    };
    let layer = wrote.layer.unwrap_or_else(|| MADE.to_owned());
    JobOutcome {
        changes: vec![wrote.op],
        check: Box::new(move |project: &Project| read.holds(project)),
        result: json!({ "layer": layer }),
        unrecorded: false,
    }
}

/// What the job read of the version, which must be as it was when its change is applied (§11),
/// else the job fails `stale`: the version, its layers, its selection and what its picture is
/// made of.
struct Read {
    photo: String,
    version: usize,
    look: Look,
}

impl Read {
    /// Whether `project` holds the version as it was read.
    fn holds(&self, project: &Project) -> bool {
        let Some(photo) = project
            .photos
            .iter()
            .find(|photo| photo.id == self.photo)
            .filter(|photo| photo.version == self.version)
        else {
            return false;
        };
        let Some(look) = photo.current() else {
            return false;
        };
        look.layers == self.look.layers
            && look.selection == self.look.selection
            && look.media == self.look.media
            && look.raw == self.look.raw
            && look.lens == self.look.lens
    }
}

#[cfg(test)]
mod tests {
    //! The bounds of these tests, guesses until they are run:
    //!
    //! | bound | value | what |
    //! |---|---|---|
    //! | `SEAM` | 0.05 | a hole's pixel against the picture beside it, its seam corrected |
    //! | `LIFTED` | 1.5 | the least red of a corrected fill where the picture about it is above 2 |

    use std::cell::Cell;

    use clavilux_infer::{InferError, Input, Output, OutputData};
    use clavilux_model::layers::{Affine, Hash, Layer, LayerContent, Selection};
    use clavilux_model::{Look, Project};
    use clavilux_pixels::{read_rgba, write_r8, Digest, Format, Plane, Rect, Store, TileSet};
    use serde_json::{json, Value};

    use super::{
        asked, hole_of_set, object_hole, retouch_of, wrote, Asked, Patch, Plan, Read, MADE,
    };
    use crate::photo::geometry::Dihedral;
    use crate::photo::pictures::Pictured;

    /// How far a pixel of the hole beside the picture may be from it once the seam is corrected
    /// (a guess until run).
    const SEAM: f32 = 0.05;
    /// The least red of a corrected fill where the picture about it is above 2 (a guess until
    /// run).
    const LIFTED: f32 = 1.5;

    /// A hole of `size`: 255 in the discs of `centres` of `radius`.
    fn discs(size: (u32, u32), centres: &[[f64; 2]], radius: f64) -> Plane<u8> {
        let mut hole = Plane::new(size.0, size.1, 0_u8);
        for y in 0..size.1 {
            for x in 0..size.0 {
                let inside = centres.iter().any(|centre| {
                    (f64::from(x) + 0.5 - centre[0]).hypot(f64::from(y) + 0.5 - centre[1]) <= radius
                });
                if inside {
                    *hole.at_mut(x, y) = 255;
                }
            }
        }
        hole
    }

    /// The picture below the Retouch layer over `rect`: a grey ramp from 2 to 3.2 across (above
    /// the white of SDR, so that its display bytes clip), dark where `hole` is (the object).
    fn composite(rect: Rect, hole: &Plane<u8>) -> Plane<[f32; 4]> {
        let width = u32::try_from(rect.x1 - rect.x0).unwrap();
        let height = u32::try_from(rect.y1 - rect.y0).unwrap();
        let mut plane = Plane::new(width, height, [0.0_f32; 4]);
        for y in 0..height {
            for x in 0..width {
                let (px, py) = (
                    u32::try_from(rect.x0).unwrap() + x,
                    u32::try_from(rect.y0).unwrap() + y,
                );
                *plane.at_mut(x, y) = if hole.get(i64::from(px), i64::from(py)) == Some(255) {
                    [0.02, 0.02, 0.02, 1.0]
                } else {
                    let grey = ramp(px);
                    [grey, grey, grey, 1.0]
                };
            }
        }
        plane
    }

    /// The grey of the ramp at column `x`.
    fn ramp(x: u32) -> f32 {
        2.0 + 0.002 * f32::from(u16::try_from(x).unwrap())
    }

    /// A pipeline that fills each pixel of the hole with the mean colour of the pixels known, and
    /// counts its runs.
    fn mean_fill(
        runs: &Cell<usize>,
    ) -> impl Fn(Vec<Input>) -> Result<Vec<Output>, InferError> + '_ {
        move |inputs: Vec<Input>| {
            runs.set(runs.get() + 1);
            let (Input::U8 { shape, data: image }, Input::U8 { data: mask, .. }) =
                (&inputs[0], &inputs[1])
            else {
                panic!("MI-GAN takes bytes");
            };
            let (rows, columns) = (shape[2], shape[3]);
            let pixels = rows * columns;
            let known: Vec<usize> = mask
                .iter()
                .enumerate()
                .filter(|(_, value)| **value == 255)
                .map(|(at, _)| at)
                .collect();
            let count = u64::try_from(known.len().max(1)).unwrap();
            let mean: [u8; 3] = std::array::from_fn(|channel| {
                let sum: u64 = known
                    .iter()
                    .map(|&at| u64::from(image[channel * pixels + at]))
                    .sum();
                u8::try_from(sum / count).unwrap()
            });
            let mut result = image.clone();
            for (at, value) in mask.iter().enumerate() {
                if *value == 0 {
                    for (channel, colour) in mean.iter().enumerate() {
                        result[channel * pixels + at] = *colour;
                    }
                }
            }
            Ok(vec![Output {
                name: "result".to_owned(),
                shape: vec![
                    1,
                    3,
                    i64::try_from(rows).unwrap(),
                    i64::try_from(columns).unwrap(),
                ],
                data: OutputData::U8(result),
            }])
        }
    }

    /// The patches of `hole` of the ramp, filled by the mean pipeline: and how many runs it took.
    fn patches(hole: &Plane<u8>, upright: Dihedral) -> (Vec<Patch>, usize) {
        let plan = Plan::of(hole, upright, &clavilux_infer::Cancel::new()).unwrap();
        let composites: Vec<Plane<[f32; 4]>> =
            plan.rects().map(|rect| composite(rect, hole)).collect();
        let runs = Cell::new(0);
        let fill = mean_fill(&runs);
        let patches = plan.filled(&composites, &fill, None).unwrap();
        (patches, runs.get())
    }

    /// The pixels of the layer that an op of the Retouch layer names, over the picture of `size`.
    fn layer_pixels(store: &Store, op: &Value, size: (u32, u32)) -> Plane<[f32; 4]> {
        let content = op
            .pointer("/layer/content")
            .or_else(|| op.pointer("/content"))
            .unwrap();
        let LayerContent::Pixel { pixels, .. } =
            serde_json::from_value::<LayerContent>(content.clone()).unwrap()
        else {
            panic!("the Retouch layer is a pixel layer");
        };
        let set = store.set(&Digest::parse(&pixels.0).unwrap()).unwrap();
        let whole = Rect {
            x0: 0,
            y0: 0,
            x1: i64::from(size.0),
            y1: i64::from(size.1),
        };
        read_rgba(store, &set, whole, 0).unwrap()
    }

    #[test]
    fn a_removal_fills_only_the_hole_and_its_seam_meets_the_picture() {
        let size = (600, 400);
        let hole = discs(size, &[[300.0, 200.0]], 30.0);
        let (patches, runs) = patches(&hole, Dihedral::IDENTITY);
        assert_eq!(runs, 1);
        let store = Store::in_memory();
        let made = wrote(&store, "p1", &Look::new("Version 1"), "Retouch", &patches).unwrap();
        assert_eq!(
            made.layer, None,
            "a version with no Retouch layer gets a new one"
        );
        assert_eq!(made.op["op"], "add_layer");
        assert_eq!(made.op["photo"], "p1");
        assert_eq!(
            made.op["layer"]["id"], MADE,
            "named for the result to name it"
        );
        assert_eq!(made.op["layer"]["content"]["generated"], true);
        let layer = layer_pixels(&store, &made.op, size);
        let mut seams = 0;
        for y in 0..size.1 {
            for x in 0..size.0 {
                let pixel = layer.at(x, y);
                if hole.at(x, y) == 0 {
                    assert!(pixel[3].abs() < 1e-6, "({x}, {y}) is outside the hole");
                    continue;
                }
                assert!(pixel[3] > 0.99, "({x}, {y}) of the hole is filled opaque");
                assert!(pixel[0] > LIFTED, "({x}, {y}) is filled, not left dark");
                if hole.at(x + 1, y) == 0 {
                    let beside = ramp(x + 1);
                    assert!(
                        (pixel[0] - beside).abs() < SEAM,
                        "the seam at ({x}, {y}): {} beside {beside}",
                        pixel[0]
                    );
                    seams += 1;
                }
            }
        }
        assert_ne!(seams, 0);
    }

    #[test]
    fn parts_of_a_hole_far_apart_are_filled_by_runs_of_their_own() {
        let size = (1600, 600);
        let far = discs(size, &[[200.0, 300.0], [1400.0, 300.0]], 20.0);
        assert_eq!(patches(&far, Dihedral::IDENTITY).1, 2);
        let near = discs(size, &[[200.0, 300.0], [280.0, 300.0]], 20.0);
        assert_eq!(patches(&near, Dihedral::IDENTITY).1, 1);
    }

    #[test]
    fn a_hole_of_a_turned_picture_is_filled_where_it_is_stored() {
        let size = (500, 300);
        let hole = discs(size, &[[120.0, 90.0]], 25.0);
        let (patches, _) = patches(&hole, Dihedral::turned(90, false));
        let store = Store::in_memory();
        let made = wrote(&store, "p1", &Look::new("Version 1"), "Retouch", &patches).unwrap();
        let layer = layer_pixels(&store, &made.op, size);
        for y in 0..size.1 {
            for x in 0..size.0 {
                let filled = layer.at(x, y)[3] > 0.5;
                assert_eq!(filled, hole.at(x, y) == 255, "at ({x}, {y})");
            }
        }
    }

    /// A picture for the model whose pixels are each two of the picture's of `size` each way.
    fn halved(size: (u32, u32)) -> Pictured {
        Pictured {
            plane: Plane::new(size.0 / 2, size.1 / 2, [0.5_f32; 3]),
            to_picture: Affine([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]),
            upright: Dihedral::IDENTITY,
        }
    }

    #[test]
    fn a_point_removes_the_object_that_the_model_finds_under_it_grown_by_four_pixels() {
        let size = (400, 300);
        let pictured = halved(size);
        let (width, height) = (pictured.plane.width, pictured.plane.height);
        let embed = |_: Vec<Input>| -> Result<Vec<Output>, InferError> {
            Ok(vec![Output {
                name: "image_embeddings".to_owned(),
                shape: vec![1, 256, 64, 64],
                data: OutputData::F32(vec![0.0; 256 * 64 * 64]),
            }])
        };
        let pixels = width as usize * height as usize;
        let segment = |_: Vec<Input>| -> Result<Vec<Output>, InferError> {
            let mut masks = vec![-1.0_f32; 3 * pixels];
            for y in 40..60 {
                for x in 50..70 {
                    masks[y * width as usize + x] = 1.0;
                }
            }
            Ok(vec![
                Output {
                    name: "output_masks".to_owned(),
                    shape: vec![1, 1, 3, i64::from(height), i64::from(width)],
                    data: OutputData::F32(masks),
                },
                Output {
                    name: "iou_predictions".to_owned(),
                    shape: vec![1, 1, 3],
                    data: OutputData::F32(vec![0.9, 0.1, 0.1]),
                },
            ])
        };
        let hole = object_hole(&pictured, [120.0, 100.0], size, &embed, &segment).unwrap();
        // The square of the plane, [50, 70) × [40, 60), is [100, 140) × [80, 120) of the picture.
        for (x, y, inside) in [
            (120, 100, true),
            (100, 80, true),
            (97, 100, true),
            (142, 100, true),
            (120, 77, true),
            (93, 100, false),
            (146, 100, false),
            (120, 73, false),
            (10, 10, false),
        ] {
            assert_eq!(hole.at(x, y) == 255, inside, "at ({x}, {y})");
        }
        let (patches, runs) = patches(&hole, Dihedral::IDENTITY);
        assert_eq!(runs, 1);
        let store = Store::in_memory();
        let made = wrote(&store, "p1", &Look::new("Version 1"), "Retouch", &patches).unwrap();
        let layer = layer_pixels(&store, &made.op, size);
        assert!(layer.at(98, 100)[3] > 0.99, "the object's edge is removed");
        assert!(layer.at(90, 100)[3] < 1e-6, "what is beyond it is not");
    }

    #[test]
    fn nothing_found_under_a_point_is_nothing_to_remove() {
        let size = (200, 100);
        let pictured = halved(size);
        let pixels = pictured.plane.data.len();
        let embed = |_: Vec<Input>| -> Result<Vec<Output>, InferError> {
            Ok(vec![Output {
                name: "image_embeddings".to_owned(),
                shape: vec![1, 256, 64, 64],
                data: OutputData::F32(vec![0.0; 256 * 64 * 64]),
            }])
        };
        let segment = |_: Vec<Input>| -> Result<Vec<Output>, InferError> {
            Ok(vec![
                Output {
                    name: "output_masks".to_owned(),
                    shape: vec![],
                    data: OutputData::F32(vec![-1.0; 3 * pixels]),
                },
                Output {
                    name: "iou_predictions".to_owned(),
                    shape: vec![1, 1, 3],
                    data: OutputData::F32(vec![0.5, 0.2, 0.1]),
                },
            ])
        };
        let Err(failed) = object_hole(&pictured, [50.0, 50.0], size, &embed, &segment) else {
            panic!("nothing is under the point");
        };
        assert_eq!(failed.reason, "empty");
        let cancelled =
            |_: Vec<Input>| -> Result<Vec<Output>, InferError> { Err(InferError::Cancelled) };
        let Err(failed) = object_hole(&pictured, [50.0, 50.0], size, &cancelled, &segment) else {
            panic!("the run was cancelled");
        };
        assert_eq!(failed.reason, "cancelled");
    }

    /// A mask of `size` stored in `store`, 200 in the rectangle given (x0, y0, x1, y1).
    fn stored_mask(store: &Store, size: (u32, u32), rect: [u32; 4]) -> Digest {
        let mut plane = Plane::new(size.0, size.1, 0_u8);
        for y in rect[1]..rect[3] {
            for x in rect[0]..rect[2] {
                *plane.at_mut(x, y) = 200;
            }
        }
        let empty = TileSet::new(Format::R8, size.0, size.1, 1);
        let set = write_r8(store, &empty, (0, 0), &plane, true).unwrap();
        store.put_set(&set).unwrap()
    }

    #[test]
    fn the_hole_of_a_mask_is_where_it_is_at_least_one_half() {
        let store = Store::in_memory();
        let digest = stored_mask(&store, (300, 200), [10, 20, 40, 60]);
        let hole = hole_of_set(&store, &digest, (300, 200)).unwrap();
        assert_eq!(hole.at(10, 20), 255);
        assert_eq!(hole.at(39, 59), 255);
        assert_eq!(hole.at(40, 59), 0);
        let Err(failed) = hole_of_set(&store, &digest, (301, 200)) else {
            panic!("a mask of another size is no hole of this picture");
        };
        assert_eq!(failed.reason, "pixels_size");
        let missing = Digest::parse(&"ab".repeat(32)).unwrap();
        let Err(failed) = hole_of_set(&store, &missing, (300, 200)) else {
            panic!("a mask that is not there is no hole");
        };
        assert_eq!(failed.reason, "missing_pixels");
        assert_eq!(failed.result, Some(json!({ "hash": "ab".repeat(32) })));
    }

    #[test]
    fn the_job_takes_a_mask_or_a_point_and_else_the_selection() {
        let hash = "0123456789abcdef".repeat(4);
        assert_eq!(
            asked(&json!({ "kind": "remove", "mask": hash })).unwrap(),
            Asked::Mask(Digest::parse(&hash).unwrap())
        );
        assert_eq!(
            asked(&json!({ "point": [12.5, 40.0] })).unwrap(),
            Asked::Point([12.5, 40.0])
        );
        assert_eq!(
            asked(&json!({ "kind": "remove" })).unwrap(),
            Asked::Selection
        );
        assert_eq!(
            asked(&json!({ "mask": null, "point": null })).unwrap(),
            Asked::Selection
        );
        for wrong in [
            json!({ "mask": hash, "point": [1.0, 2.0] }),
            json!({ "mask": "not a hash" }),
            json!({ "mask": "0".repeat(64) }),
            json!({ "point": [1.0] }),
            json!({ "point": "here" }),
        ] {
            let Err(failed) = asked(&wrong) else {
                panic!("{wrong} is not taken");
            };
            assert_eq!(failed.reason, "params", "{wrong}");
        }
    }

    /// A layer of the stack: `id` of `content` written as JSON.
    fn layer(id: &str, content: &Value) -> Layer {
        serde_json::from_value(json!({ "id": id, "content": content })).unwrap()
    }

    /// The content of a pixel layer, marked `retouch` or not.
    fn pixel(retouch: bool) -> Value {
        json!({ "kind": "pixel", "pixels": "1".repeat(64), "retouch": retouch })
    }

    #[test]
    fn the_retouch_layer_is_the_topmost_unlocked_marked_one_or_goes_below_the_lowest_warp() {
        let grade = json!({ "kind": "grade" });
        let liquify = json!({ "kind": "liquify", "field": "2".repeat(64) });
        assert_eq!(retouch_of(&[]), (None, 0));
        let plain = [layer("y1", &pixel(false)), layer("grade", &grade)];
        assert_eq!(retouch_of(&plain), (None, 1));
        let warped = [
            layer("y1", &pixel(false)),
            layer("y2", &liquify),
            layer("y3", &pixel(false)),
            layer("grade", &grade),
        ];
        assert_eq!(retouch_of(&warped), (None, 1));
        let marked = [
            layer("y1", &pixel(true)),
            layer("y2", &pixel(true)),
            layer("y3", &liquify),
            layer("grade", &grade),
            layer("y4", &pixel(true)),
        ];
        assert_eq!(retouch_of(&marked), (Some(1), 2));
        let mut locked = layer("y1", &pixel(true));
        locked.locked = true;
        assert_eq!(retouch_of(&[locked, layer("grade", &grade)]), (None, 1));
    }

    #[test]
    fn the_change_is_stale_once_the_layers_or_the_selection_change_but_not_the_frame() {
        let mut project = Project::sample();
        project
            .photos
            .push(clavilux_model::Photo::new("p1", "m1").into());
        let photo = project.photos.last().unwrap();
        let read = Read {
            photo: "p1".to_owned(),
            version: photo.version,
            look: photo.current().unwrap().clone(),
        };
        assert!(read.holds(&project));
        let mut framed = project.clone();
        framed
            .photos
            .last_mut()
            .unwrap()
            .current_mut()
            .unwrap()
            .frame
            .angle = 3.0;
        assert!(read.holds(&framed));
        let mut selected = project.clone();
        selected
            .photos
            .last_mut()
            .unwrap()
            .current_mut()
            .unwrap()
            .selection = Some(Selection {
            mask: Hash("3".repeat(64)),
        });
        assert!(!read.holds(&selected));
        let mut layered = project.clone();
        layered
            .photos
            .last_mut()
            .unwrap()
            .current_mut()
            .unwrap()
            .layers = vec![
            layer("y9", &pixel(true)),
            layer("grade", &json!({ "kind": "grade" })),
        ];
        assert!(!read.holds(&layered));
        let mut counted = project.clone();
        counted.next_id += 1;
        assert!(
            read.holds(&counted),
            "ids made elsewhere meanwhile change nothing of it"
        );
    }
}
