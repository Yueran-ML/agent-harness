//! The job `upright` (photo spec §11, §14.4.2): the Transform of the lens corrections of the
//! current version of a photo set from the lines of its picture, as Lightroom's Upright sets it.
//!
//! It reads the picture that the version starts from (its camera raw developed as the version
//! develops it) at the level of its pyramid whose long side is at most
//! [`clavilux_media::lens::upright::LONGEST`] pixels, corrected by the version's lens with its
//! Transform at rest and its crop not constrained (`crate::photo::lens::correction`); finds the
//! lines of its grey, leaving out those along an edge of nothing that the corrections leave, and
//! takes them into the orientation that the Transform is made in
//! (`crate::photo::lens::shown_matrix`); and solves for the Transform of the mode asked
//! (`clavilux_media::lens::upright::solve`).
//!
//! Its change is one `set_photo_lens` of the version's lens with that Transform, whose values are
//! within the model's bounds and whose `upright` is the mode: one step. A version without lens
//! corrections is given those that a first change of the Lens section makes (`Lens::default()`,
//! the profile found whole) with it; a lens that is so already makes no change. Before its change
//! is applied, the photo, its current version, the still that it starts from and how that is put
//! upright, its camera raw, its lens and the turns and flips of its frame are to be as they were
//! read (else the job fails as `stale`): a change of anything else (its grade, its layers) leaves
//! the lines where they were.

use clavilux_media::lens::upright::{self, Line, LONGEST};
use clavilux_media::lens::Correction;
use clavilux_media::photo::float_of_half;
use clavilux_model::lens::{Lens, Transform, Upright};
use clavilux_model::raw::CameraRaw;
use clavilux_model::{Look, Media, Op, Project};
use clavilux_warp::Plane;
use serde_json::{json, Value};

use super::{JobContext, JobFailure, JobOutcome};
use crate::photo::draw::{photo_of, upright_of};
use crate::photo::geometry::Dihedral;
use crate::photo::lens;
use crate::photo::still::{Still, Wanted};

/// The stage of reading the picture and finding its lines, as `photo.job.progress` tells it.
const READING: &str = "reading";

/// The stage of making the change.
const WRITING: &str = "writing";

/// Rec.2020's weights of red, green and blue in its luma.
const LUMA: [f32; 3] = [0.2627, 0.678, 0.0593];

/// The least alpha of a pixel of the corrected picture that is all of the picture taken: one of
/// less reads some of it from beyond the edge of the picture.
const OPAQUE: f32 = 0.999;

/// `photo.job {"kind": "upright", "mode"}` of photo `photo` (see the head of this module).
///
/// # Errors
/// The job names no mode (`params`); the photo or its current version is not there (`stale`);
/// its picture cannot be read (`unreadable`); it was cancelled (`cancelled`).
pub fn run(
    context: &mut JobContext<'_>,
    photo: &str,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let mode = mode_of(params)?;
    (context.progress)(READING, 0.0);
    let project = context.parts.state.blocking_lock().snapshot();
    let read = Read::of(&project, photo).ok_or_else(|| gone(photo))?;
    let (found, media) = photo_of(&project, photo).map_err(|_| gone(photo))?;
    let look = found.current().ok_or_else(|| gone(photo))?;
    let base = look.lens.clone().unwrap_or_default();
    let wanted = Wanted {
        media,
        raw: look.raw.as_ref(),
        level: level_of(stored_size(media)),
        draft: false,
    };
    let picture = context
        .parts
        .prober
        .library()
        .picture(&wanted)
        .map_err(|fault| JobFailure::new("unreadable", fault.message))?;
    if context.cancelled() {
        return Err(cancelled());
    }
    (context.progress)(READING, 0.5);
    let lines = lines_of_look(media, &picture.still, look, &base);
    if context.cancelled() {
        return Err(cancelled());
    }
    (context.progress)(WRITING, 0.9);
    let (changes, result) = outcome(photo, look, &base, &lines, mode)?;
    let id = photo.to_owned();
    Ok(JobOutcome {
        changes,
        check: Box::new(move |project: &Project| Read::of(project, &id).as_ref() == Some(&read)),
        result,
        unrecorded: false,
    })
}

/// The mode that the job's `params` name (`{"mode"}`, or the whole of `photo.job`'s
/// `{"job": {"mode"}}`).
///
/// # Errors
/// They name none of the four (`params`).
fn mode_of(params: &Value) -> Result<Upright, JobFailure> {
    params
        .get("mode")
        .or_else(|| params.get("job").and_then(|job| job.get("mode")))
        .and_then(|mode| serde_json::from_value::<Upright>(mode.clone()).ok())
        .ok_or_else(|| {
            JobFailure::new(
                "params",
                "an upright job names its mode: auto, level, vertical or full",
            )
        })
}

/// What the job read of a photo, which is to be as it was when its change is applied: what
/// changes the lines of its picture or the orientation that its Transform is made in.
#[derive(Clone, Debug, PartialEq)]
struct Read {
    version: usize,
    media: String,
    upright: Dihedral,
    raw: Option<CameraRaw>,
    lens: Option<Lens>,
    turns: u8,
    angle: f64,
    flips: [bool; 2],
}

impl Read {
    /// What there is to read of photo `id` of `project` now; none where it is not there or has
    /// no current version.
    fn of(project: &Project, id: &str) -> Option<Read> {
        let (photo, media) = photo_of(project, id).ok()?;
        let look = photo.current()?;
        Some(Read {
            version: photo.version,
            media: media.id.clone(),
            upright: upright_of(media),
            raw: look.raw.clone(),
            lens: look.lens.clone(),
            turns: look.frame.turns,
            angle: look.frame.angle,
            flips: [look.frame.flip_horizontal, look.frame.flip_vertical],
        })
    }
}

/// The size of the picture of `media` as it is stored, as its facts say; none known, 0 by 0.
fn stored_size(media: &Media) -> (u32, u32) {
    media
        .facts
        .video
        .as_ref()
        .map_or((0, 0), |video| (video.width, video.height))
}

/// The level of the pyramid of a picture of `size` (as it is stored) whose long side is at most
/// [`LONGEST`] pixels: each level is half as long as the one before, rounded up.
fn level_of(size: (u32, u32)) -> u32 {
    let long = size.0.max(size.1).max(1);
    let mut level = 0;
    while level < 16 && long.div_ceil(1 << level) > LONGEST {
        level += 1;
    }
    level
}

/// The lines of the picture `still` of `media` that Upright weighs for `look`, whose lens is
/// `base` (its own, or the one that a first change makes): found in the picture corrected by that
/// lens with its Transform at rest and its crop not constrained, at the level of its pyramid at
/// most [`LONGEST`] long, and taken into the orientation that `look` shows it in.
fn lines_of_look(media: &Media, still: &Still, look: &Look, base: &Lens) -> Vec<Line> {
    let flat = Look {
        lens: Some(Lens {
            transform: Transform::default(),
            constrain: false,
            ..base.clone()
        }),
        ..look.clone()
    };
    let correction = lens::correction(media, still, &flat);
    let (grey, opaque) = grey_of(still, level_of(still.size()), correction.as_ref());
    let segments = upright::lines_of(&grey, opaque.as_ref());
    upright::shown_lines(
        &segments,
        (grey.width, grey.height),
        lens::shown_matrix(media, look),
    )
}

/// The grey of a pixel of linear light (R, G, B), 0 to 1: its luma made as a display shows it
/// (a power of 1/2.2), so that a step of grey is as large in the shadows as in the lights.
fn grey(pixel: [f32; 4]) -> f32 {
    let luma = LUMA[0].mul_add(pixel[0], LUMA[1].mul_add(pixel[1], LUMA[2] * pixel[2]));
    luma.clamp(0.0, 1.0).powf(1.0 / 2.2)
}

/// The grey of level `level` of `still`, corrected by `correction` where it has one; and then
/// which of its pixels are all of the picture taken (255) and which read some of it from beyond
/// its edges (0), whose edge is no line of the scene.
fn grey_of(
    still: &Still,
    level: u32,
    correction: Option<&Correction>,
) -> (Plane<f32>, Option<Plane<u8>>) {
    let of = still.level(level);
    let Some(correction) = correction else {
        let mut plane = Plane::new(of.width, of.height, 0.0_f32);
        for (value, pixel) in plane.data.iter_mut().zip(of.halves().as_chunks::<4>().0) {
            *value = grey(pixel.map(float_of_half));
        }
        return (plane, None);
    };
    let part = lens::corrected_part(still, level, [0, 0, of.width, of.height], false, correction);
    let mut plane = Plane::new(part.width, part.height, 0.0_f32);
    let mut opaque = Plane::new(part.width, part.height, 0_u8);
    for y in 0..part.height as usize {
        let row = &part.luma[y * part.luma_stride..];
        for (x, bytes) in row
            .as_chunks::<8>()
            .0
            .iter()
            .take(part.width as usize)
            .enumerate()
        {
            let pixel: [f32; 4] = std::array::from_fn(|channel| {
                float_of_half(u16::from_le_bytes([
                    bytes[channel * 2],
                    bytes[channel * 2 + 1],
                ]))
            });
            let at = y * part.width as usize + x;
            plane.data[at] = grey(pixel);
            opaque.data[at] = if pixel[3] >= OPAQUE { 255 } else { 0 };
        }
    }
    (plane, Some(opaque))
}

/// The change and the result of Upright `mode` on `look`, the current version of photo `photo`,
/// whose lens is `base` (its own, or the one that a first change makes) and whose picture's lines
/// are `lines`: one `set_photo_lens` of `base` with the Transform found, none where the lens is so
/// already; and `{"transform"}`.
///
/// # Errors
/// The operation cannot be written (`write`), which a lens of the model always can.
fn outcome(
    photo: &str,
    look: &Look,
    base: &Lens,
    lines: &[Line],
    mode: Upright,
) -> Result<(Vec<Value>, Value), JobFailure> {
    if lines.is_empty() {
        return Err(JobFailure::new(
            "no_lines",
            "no lines found for Upright".to_owned(),
        ));
    }
    let transform = upright::solve(lines, mode, &base.transform);
    let lens = Lens {
        transform,
        ..base.clone()
    };
    let result = json!({ "transform": transform });
    // The solver saw the picture before the manual straightening rotation.
    // Replace that rotation in this same undo step instead of applying it twice.
    let mut changes = Vec::new();
    if look.frame.angle != 0.0 {
        let mut frame = look.frame.clone();
        frame.angle = 0.0;
        changes.push(
            serde_json::to_value(Op::SetPhotoFrame {
                photo: photo.to_owned(),
                frame,
            })
            .map_err(|error| JobFailure::new("write", error.to_string()))?,
        );
    }
    if look.lens.as_ref() == Some(&lens) {
        return Ok((changes, result));
    }
    let change = serde_json::to_value(Op::SetPhotoLens {
        photo: photo.to_owned(),
        lens: Some(lens),
    })
    .map_err(|error| JobFailure::new("write", error.to_string()))?;
    changes.push(change);
    Ok((changes, result))
}

/// The failure of a job whose photo, or whose photo's current version, is not there any more.
fn gone(photo: &str) -> JobFailure {
    JobFailure::new(
        "stale",
        format!("photo {photo} has no current version to set upright"),
    )
}

/// The failure of a job that was cancelled, which the queue tells as cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "it was cancelled")
}

#[cfg(test)]
mod tests {
    //! Bounds of these tests, guessed until they are run:
    //!
    //! | test | bound |
    //! |---|---|
    //! | the horizon of a picture levelled | 0.5° |

    use std::path::Path;

    use clavilux_model::lens::LensProfile;
    use clavilux_model::Shared;

    use super::*;

    /// A still of `width` × `height`, dark above the line through its middle that falls `tilt`
    /// degrees clockwise and light below it, opaque.
    fn horizon(width: u32, height: u32, tilt: f64) -> Still {
        let slope = tilt.to_radians().tan();
        let mut halves = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                let line = slope.mul_add(
                    f64::from(x) + 0.5 - f64::from(width) / 2.0,
                    f64::from(height) / 2.0,
                );
                let value = if f64::from(y) + 0.5 < line {
                    0.04_f32
                } else {
                    0.6_f32
                };
                halves.extend([value, value, value, 1.0].map(clavilux_media::photo::half));
            }
        }
        Still::new(width, height, false, halves)
    }

    /// The media of the sample project, a picture turned no way.
    fn media() -> Media {
        Shared::into_inner(Project::sample().media.remove(0))
    }

    /// A lens of no profile: of nothing to read of a file.
    fn unprofiled() -> Lens {
        Lens {
            profile: LensProfile::None,
            ..Lens::default()
        }
    }

    /// The lens that `changes` set, of the one `set_photo_lens` of photo `p1` that they are.
    fn lens_set(changes: &[Value]) -> Lens {
        assert_eq!(changes.len(), 1, "{changes:?}");
        let op: Op = serde_json::from_value(changes[0].clone()).expect("an operation");
        let Op::SetPhotoLens {
            photo,
            lens: Some(lens),
        } = op
        else {
            panic!("not a set_photo_lens of a lens");
        };
        assert_eq!(photo, "p1");
        lens
    }

    #[test]
    fn its_mode_is_read_from_the_job() {
        let mode = |params: Value| mode_of(&params).ok();
        assert_eq!(
            mode(json!({"kind": "upright", "mode": "vertical"})),
            Some(Upright::Vertical)
        );
        assert_eq!(mode(json!({"job": {"mode": "full"}})), Some(Upright::Full));
        for wrong in [json!({"mode": "sideways"}), json!({}), json!({"mode": 1})] {
            assert_eq!(
                mode_of(&wrong).err().map(|failure| failure.reason),
                Some("params")
            );
        }
    }

    #[test]
    fn its_lines_are_found_at_the_level_at_most_1024_long() {
        assert_eq!(level_of((1024, 768)), 0);
        assert_eq!(level_of((1025, 10)), 1);
        assert_eq!(level_of((6000, 4000)), 3);
        assert_eq!(level_of((0, 0)), 0);
    }

    #[test]
    fn level_sets_one_set_photo_lens_that_turns_the_horizon_of_the_picture_level() {
        let still = horizon(400, 300, 3.0);
        let look = Look::new("Version 1");
        let base = unprofiled();
        let lines = lines_of_look(&media(), &still, &look, &base);
        let (changes, result) =
            outcome("p1", &look, &base, &lines, Upright::Level).expect("an outcome");
        let lens = lens_set(&changes);
        assert!((lens.transform.rotate + 3.0).abs() < 0.5, "{lens:?}");
        assert_eq!(lens.transform.upright, Some(Upright::Level));
        assert_eq!(
            lens,
            Lens {
                transform: lens.transform,
                ..unprofiled()
            }
        );
        assert_eq!(
            result,
            json!({"transform": serde_json::to_value(lens.transform).expect("written")})
        );
        // Asked again of the version with the lens that it set, it changes nothing.
        let set = Look {
            lens: Some(lens),
            ..look
        };
        let base = set.lens.clone().unwrap_or_default();
        let (none, _) = outcome("p1", &set, &base, &lines, Upright::Level).expect("an outcome");
        assert_eq!(none, Vec::<Value>::new());
    }

    #[test]
    fn a_version_without_lens_corrections_is_given_those_that_a_first_change_makes() {
        // Horizons tilted 2° clockwise, as the picture shows them.
        let tilt = 2_f64.to_radians().tan();
        let lines: Vec<Line> = [-0.4, 0.3]
            .iter()
            .map(|&y| Line {
                from: [-1.0, y],
                to: [1.0, 2.0_f64.mul_add(tilt, y)],
                weight: 400.0,
            })
            .collect();
        let look = Look::new("Version 1");
        let base = look.lens.clone().unwrap_or_default();
        let (changes, _) = outcome("p1", &look, &base, &lines, Upright::Auto).expect("an outcome");
        let lens = lens_set(&changes);
        assert_eq!(
            lens,
            Lens {
                transform: lens.transform,
                ..Lens::default()
            }
        );
        assert!((lens.transform.rotate + 2.0).abs() < 1e-2, "{lens:?}");
        assert_eq!(lens.transform.upright, Some(Upright::Auto));
        assert_eq!(lens.check(), Ok(()));
    }

    #[test]
    fn the_grey_of_a_corrected_picture_tells_what_it_reads_from_beyond_the_picture_taken() {
        let still = horizon(64, 48, 0.0);
        let (plain, none) = grey_of(&still, 0, None);
        assert_eq!(none, None);
        assert!((plain.at(10, 40) - grey([0.6, 0.6, 0.6, 1.0])).abs() < 1e-3);
        assert!(plain.at(10, 4) < plain.at(10, 40));
        // Made half as large, the picture leaves nothing about it.
        let halved = Lens {
            transform: Transform {
                scale: 0.5,
                ..Transform::default()
            },
            ..unprofiled()
        };
        let correction =
            Correction::new(&halved, still.size(), None, None, [[1.0, 0.0], [0.0, 1.0]]);
        let (_, opaque) = grey_of(&still, 0, Some(&correction));
        let opaque = opaque.expect("of a corrected picture");
        assert_eq!((opaque.width, opaque.height), (64, 48));
        assert_eq!(opaque.at(0, 0), 0);
        assert_eq!(opaque.at(63, 47), 0);
        assert_eq!(opaque.at(32, 24), 255);
    }

    #[test]
    fn what_it_read_is_as_it_was_but_where_the_lines_or_their_orientation_change() {
        let project = crate::photo::tests::project(Path::new("still.png"), (64, 48), 0, false);
        let read = Read::of(&project, "p1").expect("photo p1");
        let mut graded = project.clone();
        graded.photos[0]
            .current_mut()
            .expect("a version")
            .grade
            .nodes
            .clear();
        assert_eq!(Read::of(&graded, "p1"), Some(read.clone()));
        let mut lensed = project.clone();
        lensed.photos[0].current_mut().expect("a version").lens = Some(unprofiled());
        assert_ne!(Read::of(&lensed, "p1"), Some(read.clone()));
        let mut turned = project.clone();
        turned.photos[0]
            .current_mut()
            .expect("a version")
            .frame
            .turns = 1;
        assert_ne!(Read::of(&turned, "p1"), Some(read.clone()));
        let mut emptied = project.clone();
        emptied.photos.clear();
        assert_eq!(Read::of(&emptied, "p1"), None);
    }
}
