//! Audio Panning to Video (video spec §14.7, D33; Reference Manual 20, pp. 3893, 3900–3903): the
//! job `audio_pan`, which follows a person or an object of the timeline's picture over a range of
//! frames and writes the pan of a track of sound from where it goes, as Fairlight's Automatic
//! tracking does.
//!
//! - **The pictures.** The frames of the timeline from `from` to `to` (`to` not among them, as
//!   the Out of the timeline's marks), as the viewer shows them without the Color Viewer LUT,
//!   drawn small by the engine's off-screen probe, their long side [`LONG_SIDE`] pixels
//!   ([`crate::probe::Probe::draw_luma`]), display R'G'B'.
//! - **The point** is given in shares of the timeline's picture at `from` (the Tracker Object, as
//!   the page placed it there), and followed from there frame by frame forward: by `IntelliTrack`
//!   (the predictor of [`super::intellitrack`], refined by `clavilux_track::run_intelli`) where
//!   one of its models is installed, else by the point tracker of `clavilux-track`.
//! - **The pan** of each frame is where the point is across the picture, `x` of 0 to 1 made
//!   `2x − 1` (left −1, right 1). A frame where the point is lost (hidden, or no longer found)
//!   keeps the pan of the frame before.
//! - **The lane** `pan.x` of the track: the pans at the samples where their frames start, of the
//!   lane's scale (the timeline's sample rate for a new lane), thinned as a drawing is (no point
//!   within 0.01 of the line through the points kept about it, C-A4), and put in place of the lane
//!   over the range as a Paste of the range puts its points
//!   (`clavilux_model::audio::automation::pasted`): joined over 10 ms at each end, within the
//!   range, to the lane as it was, or to the strip's pan where the track has no lane of it, so that
//!   nothing outside the range changes. One step: `set_lane` where the track had no lane of
//!   `pan.x`, else one `splice_lane` of the points that change.
//! - **Left–Right only** (`axis` `x`): Clavilux's panner has no height (Down–Up), and Front–Back
//!   is written by hand only, as in Resolve (the Manual mode of the page).
//! - **Without a range**, nothing is tracked (the manual's note): the reason is `no_range`.
//!
//! Its lane is the card where `IntelliTrack`'s model runs there, else the processor; the probe
//! draws the frames on the card either way. It makes no series: a track asked again is made
//! again.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clavilux_infer::{Cancel, Device, Runtime};
use clavilux_model::audio::automation::{pasted, point, thinned, tolerance_of, Shape};
use clavilux_model::resolve::samples_at;
use clavilux_model::{
    Id, Lane as AutomationLane, LaneKind, LanePoint, LaneScale, LanesOf, Op, Project, Rate,
    Timeline, Track, TrackKind,
};
use clavilux_pixels::Plane;
use clavilux_track::{
    run_intelli, run_watching, Coarse, Components, Direction, Job, Luma, PointOptions, Region,
    Step, TrackData, TrackError, Tracker,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::region::intellitrack::{Predictor, BOOTSTAPIR, VITTRACK};
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// The long side of the pictures that the point is followed in, in pixels (video spec §14.7).
pub const LONG_SIDE: u32 = 640;

/// The lane that the job writes: the pan across, from left (−1) to right (1).
pub const PATH: &str = "pan.x";

/// How the points of a lane of a pan are joined: on straight lines, in the pan's own units.
const SHAPE: Shape = Shape {
    kind: LaneKind::Continuous,
    scale: LaneScale::Linear,
};

/// Rec. 709's weights of R', G' and B' in the luma that the trackers follow.
const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// The stage of drawing the first frame, as `video.job.progress` tells it.
const READING: &str = "reading_frames";

/// The stage of following the point, frame by frame.
const TRACKING: &str = "tracking";

/// The stage of working out the lane.
const WRITING: &str = "writing";

/// What a model of points says of the frames that a point is followed through: `IntelliTrack`'s
/// predictor, or a fake of the tests.
trait Coarser {
    /// Where the points are at `frame`, of its picture `picture` (display R'G'B'), `points` being
    /// where they were at the frame before (or, where a way starts, where they are at `frame`); in
    /// pixels of the pictures. None where it cannot say.
    fn coarse(
        &mut self,
        frame: i64,
        picture: &Plane<[f32; 3]>,
        points: &[[f64; 2]],
    ) -> Option<Vec<Coarse>>;

    /// Why it failed, where it did: it says nothing since, and the track stops.
    fn failed(&self) -> Option<&str>;

    /// The model that it runs, as the result of the job names it.
    fn model(&self) -> &'static str;
}

impl Coarser for Predictor {
    fn coarse(
        &mut self,
        frame: i64,
        picture: &Plane<[f32; 3]>,
        points: &[[f64; 2]],
    ) -> Option<Vec<Coarse>> {
        Predictor::coarse(self, frame, picture, points)
    }

    fn failed(&self) -> Option<&str> {
        Predictor::failed(self)
    }

    fn model(&self) -> &'static str {
        Predictor::model(self)
    }
}

/// What draws a frame of a timeline of a project small, as the probe draws it for the tracker.
type Draw<'a> = dyn FnMut(&Arc<Project>, &str, i64) -> Result<Plane<[f32; 3]>, Fault> + 'a;

/// What gives the model of points of pictures of a size, its runs ended by a cancel; none for
/// the point tracker.
type Models<'a> = dyn Fn((u32, u32), Cancel) -> Option<Box<dyn Coarser>> + 'a;

/// The fields of a job `audio_pan` (video spec §7.2), but its `kind`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    /// The timeline whose picture is followed.
    timeline: Id,
    /// The track of sound whose pan is written.
    track: Id,
    /// The first frame of the range.
    #[serde(default)]
    from: Option<i64>,
    /// The frame after its last (the Out of the timeline's marks).
    #[serde(default)]
    to: Option<i64>,
    /// The pan that is written: `x`, Left–Right, the only one.
    #[serde(default)]
    axis: Option<String>,
    /// Where the point is at `from`, in shares of the timeline's picture (x right, y down).
    point: [f64; 2],
}

/// What a job read of the track whose pan it writes, which is to be as it was when its change is
/// applied: the rate and the sample rate of the timeline (the times of the points), whether the
/// track is locked, its lane of `pan.x` (what is spliced) and the pan of its strip across (what a
/// new lane is joined to).
#[derive(Clone, Debug, PartialEq)]
struct Read {
    rate: Rate,
    sample_rate: u32,
    locked: bool,
    lane: Option<AutomationLane>,
    fixed: f64,
}

impl Read {
    /// What there is to read of `track` of `timeline` now.
    fn of_track(timeline: &Timeline, track: &Track) -> Read {
        Read {
            rate: timeline.rate,
            sample_rate: timeline.sample_rate,
            locked: track.locked,
            lane: track.audio.lanes.get(PATH).cloned(),
            fixed: track.audio.strip.pan.x,
        }
    }

    /// What there is to read of track `track` of timeline `timeline` of `project` now; none where
    /// either is not there, or the track is not of sound.
    fn of(project: &Project, timeline: &str, track: &str) -> Option<Read> {
        let timeline = project
            .timelines
            .iter()
            .find(|found| found.id == timeline)?;
        let track = timeline.tracks.iter().find(|found| found.id == track)?;
        (track.kind == TrackKind::Audio).then(|| Read::of_track(timeline, track))
    }
}

/// What a job works on, its fields checked against the project: the timeline, the track, the
/// frames `from..to`, the point at `from` (shares), and what it read of the track.
#[derive(Clone, Debug, PartialEq)]
struct Target {
    timeline: Id,
    track: Id,
    from: i64,
    to: i64,
    point: [f64; 2],
    read: Read,
}

/// What a point is followed over: the frames from `from` to `to` (`to` not among them), of
/// pictures of `size`, from `start` (in their pixels) at `from`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    from: i64,
    to: i64,
    size: (u32, u32),
    start: [f64; 2],
}

/// Run the job `audio_pan` (see the head of this module): the frames drawn by the engine's
/// off-screen probe, the point followed by `IntelliTrack` where one of its models is installed,
/// else by the point tracker; one step of the lane `pan.x` of the track.
///
/// # Errors
/// Fields that it does not take or that are not as they should be (`job_fields`); no range
/// (`no_range`); a timeline or a track that is not there (`stale`); a track that is locked
/// (`locked`); a frame that cannot be drawn (`draw`); its model failing as it goes (`model`); it
/// was cancelled (`cancelled`).
pub fn run(context: &mut VideoJobContext<'_>, params: &Value) -> Result<JobOutcome, JobFailure> {
    let parts = Arc::clone(&context.parts);
    let mut draw = |project: &Arc<Project>, timeline: &str, frame: i64| {
        parts.probe.draw_luma(project, timeline, frame, LONG_SIDE)
    };
    let models = |size: (u32, u32), cancel: Cancel| predictor_of(&parts, size, cancel);
    job(context, params, &mut draw, &models)
}

/// The lane of a job of this module: the card where `IntelliTrack`'s model runs there (the one
/// that its predictor would run: `BootsTAPIR`, else `VitTrack`), else the processor, as for a
/// job that runs no model (the point tracker). The probe draws on the card either way.
#[must_use]
pub fn lane(parts: &VideoParts, _params: &Value) -> Lane {
    let model = [BOOTSTAPIR, VITTRACK]
        .into_iter()
        .find(|model| installed(&parts.ai, model));
    if model.is_some_and(|model| parts.ai.device_of(model) == Device::Gpu) {
        Lane::Gpu
    } else {
        Lane::Cpu
    }
}

/// The series that a job of `params` makes, by media id: none, as it writes a lane and keeps
/// nothing.
///
/// # Errors
/// None.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of the spec (§7.9), that of every kind's module"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

/// `IntelliTrack`'s predictor of the points of pictures of `size`, its runs ended by `cancel`:
/// `BootsTAPIR`, else `VitTrack`; none where neither is installed, for the point tracker.
fn predictor_of(parts: &VideoParts, size: (u32, u32), cancel: Cancel) -> Option<Box<dyn Coarser>> {
    let predictor = Predictor::open_with(parts, size, cancel).ok()?;
    Some(Box::new(predictor))
}

/// Whether `model` is installed or imported, its files checked.
fn installed(ai: &Runtime, model: &str) -> bool {
    ai.status(model)
        .is_some_and(|status| status.state.is_present())
}

/// The job `audio_pan` of `params`, its frames drawn by `draw` and its model given by `models`:
/// what [`run`] does, with what draws and what follows given, so that the tests can give their
/// own.
fn job(
    context: &mut VideoJobContext<'_>,
    params: &Value,
    draw: &mut Draw<'_>,
    models: &Models<'_>,
) -> Result<JobOutcome, JobFailure> {
    let fields = fields_of(params)?;
    let project = context.parts.state.blocking_lock().snapshot();
    let target = target_of(&project, &fields)?;
    told(context, READING, 0.0);
    let first = draw(&project, &target.timeline, target.from).map_err(|fault| unseen(&fault))?;
    let size = (first.width, first.height);
    let span = Span {
        from: target.from,
        to: target.to,
        size,
        start: pixels_of(target.point, size),
    };
    let mut model = models(size, context.cancel.clone());
    let cancel = context.cancel.clone();
    let mut first = Some(first);
    let mut fault: Option<Fault> = None;
    let mut pictures = |frame: i64| -> Option<Plane<[f32; 3]>> {
        if frame == span.from {
            if let Some(picture) = first.take() {
                return Some(picture);
            }
        }
        match draw(&project, &target.timeline, frame) {
            Ok(picture) => Some(picture),
            Err(error) => {
                fault = Some(error);
                None
            }
        }
    };
    let mut tell = |share: f64| {
        (context.progress)(Progress {
            stage: TRACKING,
            share,
            done: None,
            eta: None,
        });
    };
    let followed = follow(
        span,
        &mut pictures,
        model.as_deref_mut(),
        &cancel,
        &mut tell,
    );
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    let places = match followed {
        Ok(places) => places,
        Err(TrackError::MissingFrame(frame)) => {
            let message = fault.map_or_else(
                || format!("frame {frame} of the timeline could not be drawn"),
                |fault| fault.message,
            );
            return Err(JobFailure::new("draw", message));
        }
        Err(TrackError::NoPoints) => {
            return Err(refused(
                "the point is not on the picture of the timeline".to_owned(),
            ))
        }
        Err(error) => return Err(JobFailure::new("failed", error.to_string())),
    };
    if context.cancelled() {
        return Err(cancelled());
    }
    if let Some(why) = model.as_deref().and_then(Coarser::failed) {
        return Err(JobFailure::new(
            "model",
            format!("the model of IntelliTrack failed as it went: {why}"),
        ));
    }
    told(context, WRITING, 0.0);
    let pans = pans_of(&places, size.0, pan_of(target.point[0]));
    let lost = places.iter().filter(|place| place.is_none()).count();
    let model = model.as_deref().map(Coarser::model);
    outcome_of(target, &pans, json!({"lost": lost, "model": model}))
}

/// What the job changes, once it found the pans of the frames of the range of `target` (`pans`,
/// one a frame): the change of the lane, applied once `target` reads as it read; and its result,
/// `result` with the points that the lane keeps of the range (`points`).
///
/// # Errors
/// The change cannot be written (`failed`), which an operation of the model always can.
fn outcome_of(target: Target, pans: &[f64], mut result: Value) -> Result<JobOutcome, JobFailure> {
    let (op, kept) = lane_change(&target, pans);
    let changes = op
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<Value>, _>>()
        .map_err(|error| {
            JobFailure::new("failed", format!("the lane could not be written: {error}"))
        })?;
    result["points"] = json!(kept);
    let Target {
        timeline,
        track,
        read,
        ..
    } = target;
    Ok(JobOutcome {
        changes,
        check: Box::new(move |now: &Project| {
            Read::of(now, &timeline, &track).as_ref() == Some(&read)
        }),
        result,
        unrecorded: false,
    })
}

/// Tell how far the job has come: `share` of its stage `stage`.
fn told(context: &mut VideoJobContext<'_>, stage: &'static str, share: f64) {
    (context.progress)(Progress {
        stage,
        share,
        done: None,
        eta: None,
    });
}

/// The fields of the job of `params`, its `kind` left out.
///
/// # Errors
/// They are not an object of the fields of the kind (`job_fields`).
fn fields_of(params: &Value) -> Result<Fields, JobFailure> {
    let mut fields = params
        .as_object()
        .cloned()
        .ok_or_else(|| refused("a job is an object of its fields".to_owned()))?;
    fields.remove("kind");
    serde_json::from_value(Value::Object(fields)).map_err(|error| refused(error.to_string()))
}

/// The target of the job of `fields`, in `project` as it is.
///
/// # Errors
/// No range (`no_range`); a range from before the timeline, an axis other than `x`, a point off
/// the picture or a track that is not of sound (`job_fields`); a timeline or a track that is not
/// there (`stale`); a track that is locked (`locked`).
fn target_of(project: &Project, fields: &Fields) -> Result<Target, JobFailure> {
    let (Some(from), Some(to)) = (fields.from, fields.to) else {
        return Err(no_range());
    };
    if to <= from {
        return Err(no_range());
    }
    if from < 0 {
        return Err(refused(format!(
            "the range begins at frame {from}, before the start of the timeline"
        )));
    }
    if fields.axis.as_deref().is_some_and(|axis| axis != "x") {
        return Err(refused(
            "the pan that is tracked is x alone, Left–Right: the panner has no height, and \
             Front–Back is written by hand"
                .to_owned(),
        ));
    }
    let [x, y] = fields.point;
    if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return Err(refused(format!(
            "the point [{x}, {y}] is not on the picture: its shares are of 0 to 1"
        )));
    }
    let timeline = project
        .timelines
        .iter()
        .find(|found| found.id == fields.timeline)
        .ok_or_else(|| gone("timeline", &fields.timeline))?;
    let end = clavilux_model::resolve::duration(timeline);
    if to > end {
        return Err(refused(format!(
            "the range ends at {to}, past the timeline end {end}"
        )));
    }
    let track = timeline
        .tracks
        .iter()
        .find(|found| found.id == fields.track)
        .ok_or_else(|| gone("track", &fields.track))?;
    if track.kind != TrackKind::Audio {
        return Err(refused(format!(
            "track {} is not a track of sound: it has no pan to write",
            fields.track
        )));
    }
    if track.locked {
        return Err(JobFailure::new(
            "locked",
            format!("track {} is locked", fields.track),
        ));
    }
    Ok(Target {
        timeline: fields.timeline.clone(),
        track: fields.track.clone(),
        from,
        to,
        point: fields.point,
        read: Read::of_track(timeline, track),
    })
}

/// Follow the point of `span` through the pictures that `pictures` gives of its frames: by the
/// model `model` where one is given (`IntelliTrack`: `run_intelli`), else by the point tracker
/// (`run_watching` of `Tracker::Point`); `cancel` stops it before the next frame, as a model that
/// fails does, and `tell` hears the share of the frames done. Where the point is at each frame of
/// the range, from `from`, in pixels of the pictures; none where it was lost.
///
/// # Errors
/// What the tracker gives: a frame that could not be had, a point outside the picture.
fn follow(
    span: Span,
    pictures: &mut dyn FnMut(i64) -> Option<Plane<[f32; 3]>>,
    model: Option<&mut (dyn Coarser + 'static)>,
    cancel: &Cancel,
    tell: &mut dyn FnMut(f64),
) -> Result<Vec<Option<[f64; 2]>>, TrackError> {
    // The picture of the frame last given to the tracker, which the model is asked of next.
    let drawn: RefCell<Option<(i64, Plane<[f32; 3]>)>> = RefCell::new(None);
    let mut frames = |frame: i64| -> Option<Luma> {
        let picture = pictures(frame)?;
        let luma = luma_of(&picture);
        *drawn.borrow_mut() = Some((frame, picture));
        luma
    };
    let stop = AtomicBool::new(false);
    let mut progress = |frame: i64, _: &Step, _: &TrackData| {
        if cancel.is_cancelled() {
            stop.store(true, Ordering::Relaxed);
        }
        tell(share_of(frame - span.from + 1, span.to - span.from));
    };
    let mut data = TrackData::new(span.start, [0, 0]);
    let points = vec![span.start];
    let options = PointOptions::default();
    if let Some(model) = model {
        let mut coarse = |frame: i64, points: &[[f64; 2]]| -> Option<Vec<Coarse>> {
            let held = drawn.borrow();
            let (at, picture) = held.as_ref()?;
            if *at != frame {
                return None;
            }
            let said = model.coarse(frame, picture, points);
            if model.failed().is_some() {
                stop.store(true, Ordering::Relaxed);
            }
            said
        };
        let track = job_of(span, Tracker::Intelli { points, options });
        run_intelli(
            &track,
            &mut data,
            &mut frames,
            &mut coarse,
            &stop,
            &mut progress,
        )?;
    } else {
        let track = job_of(span, Tracker::Point { points, options });
        run_watching(&track, &mut data, &mut frames, &stop, &mut progress)?;
    }
    let path = data.points().first();
    Ok((span.from..span.to)
        .map(|frame| path.and_then(|path| path.get(&frame).copied()))
        .collect())
}

/// The track of the point of `span` by `tracker`, forward from its first frame to its last.
fn job_of(span: Span, tracker: Tracker) -> Job {
    let [x, y] = span.start;
    Job {
        tracker,
        components: Components::default(),
        // A window about the point: neither the point tracker nor `IntelliTrack` looks at it.
        region: Region::rect(x - 8.0, y - 8.0, x + 8.0, y + 8.0),
        start: span.from,
        first: span.from,
        last: span.to - 1,
        direction: Direction::Forward,
    }
}

/// `done` frames of `all` as a share of them, within 0 and 1.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of frames, far within 2^53"
)]
fn share_of(done: i64, all: i64) -> f64 {
    if all <= 0 {
        1.0
    } else {
        (done as f64 / all as f64).clamp(0.0, 1.0)
    }
}

/// The luma of a picture of display R'G'B', by Rec. 709's weights, 0 for black to 1 for white,
/// as the trackers follow it; none of a picture of no pixels.
fn luma_of(picture: &Plane<[f32; 3]>) -> Option<Luma> {
    let width = usize::try_from(picture.width).ok()?;
    let height = usize::try_from(picture.height).ok()?;
    let data = picture
        .data
        .iter()
        .map(|&[r, g, b]| LUMA[0].mul_add(r, LUMA[1].mul_add(g, LUMA[2] * b)))
        .collect();
    Luma::new(width, height, data).ok()
}

/// The place in the pixels of a picture of `size` of `share`, a share of it (the centre of the
/// pixel at column `i` being at `i`, as the trackers count, and at `(i + 0.5) / width` as a
/// share), held on the picture.
fn pixels_of(share: [f64; 2], size: (u32, u32)) -> [f64; 2] {
    let along = |share: f64, pixels: u32| {
        let pixels = f64::from(pixels.max(1));
        (share * pixels - 0.5).clamp(0.0, pixels - 1.0)
    };
    [along(share[0], size.0), along(share[1], size.1)]
}

/// The pan of a point at `share` of the way across the picture: `2x − 1`, within −1 and 1.
fn pan_of(share: f64) -> f64 {
    (2.0 * share - 1.0).clamp(-1.0, 1.0)
}

/// The pan of each frame of `places` (where the point is, in pixels of pictures `width` wide, or
/// none where it was lost): a frame where it is lost keeps the pan of the frame before, and the
/// first, where it is lost, `first`.
fn pans_of(places: &[Option<[f64; 2]>], width: u32, first: f64) -> Vec<f64> {
    let width = f64::from(width.max(1));
    let mut last = first;
    places
        .iter()
        .map(|place| {
            if let Some([x, _]) = place {
                last = pan_of((x + 0.5) / width);
            }
            last
        })
        .collect()
}

/// The change of the lane `pan.x` of the track of `target` that writes `pans` (one a frame of its
/// range) over its range, and how many points of the range it keeps: the pans at the samples
/// where their frames start, of the lane's scale (the timeline's sample rate for a new lane),
/// thinned within 0.01, and put in place of the lane over the range as a Paste puts its points
/// (joined over 10 ms at each end to the lane as it was, or to the strip's pan); `set_lane` of a
/// new lane, or one `splice_lane` of the points that change; none where nothing changes.
fn lane_change(target: &Target, pans: &[f64]) -> (Option<Op>, usize) {
    let read = &target.read;
    let scale = read
        .lane
        .as_ref()
        .and_then(|lane| lane.points.first())
        .map_or(read.sample_rate, |first| first.at.scale);
    let tick = |frame: i64| samples_at(frame, read.rate, scale);
    let tracked: Vec<LanePoint> = (target.from..)
        .zip(pans)
        .map(|(frame, &pan)| point(tick(frame), scale, pan))
        .collect();
    let kept = thinned(&tracked, SHAPE, tolerance_of(PATH, (-1.0, 1.0)));
    let old = read
        .lane
        .as_ref()
        .map_or(&[][..], |lane| lane.points.as_slice());
    let points = pasted(
        old,
        SHAPE,
        read.fixed,
        scale,
        (tick(target.from), tick(target.to)),
        &kept,
    );
    let of = LanesOf::Track(target.track.clone());
    let op = if let Some(lane) = &read.lane {
        spliced(&lane.points, &points).map(|(at, remove, points)| Op::SpliceLane {
            timeline: target.timeline.clone(),
            of,
            path: PATH.to_owned(),
            at,
            remove,
            points,
        })
    } else {
        Some(Op::SetLane {
            timeline: target.timeline.clone(),
            of,
            path: PATH.to_owned(),
            lane: Some(AutomationLane {
                points,
                kind: LaneKind::Continuous,
                scale: Some(LaneScale::Linear),
            }),
        })
    };
    (op, kept.len())
}

/// The splice that makes `old`, the points of a lane, `new`: where the points that change begin,
/// how many of the old ones go, and the new ones that are put there; none where the two are the
/// same.
fn spliced(old: &[LanePoint], new: &[LanePoint]) -> Option<(usize, usize, Vec<LanePoint>)> {
    let same =
        |a: &LanePoint, b: &LanePoint| a.at == b.at && a.value.to_bits() == b.value.to_bits();
    let most = old.len().min(new.len());
    let head = (0..most).take_while(|&i| same(&old[i], &new[i])).count();
    let tail = (0..most - head)
        .take_while(|&i| same(&old[old.len() - 1 - i], &new[new.len() - 1 - i]))
        .count();
    if head == old.len() && head == new.len() {
        return None;
    }
    Some((
        head,
        old.len() - head - tail,
        new[head..new.len() - tail].to_vec(),
    ))
}

/// The failure of fields that the job does not take, or that are not as they should be.
fn refused(message: String) -> JobFailure {
    JobFailure::new("job_fields", message)
}

/// The failure of a job asked without a range: nothing is tracked (p. 3902).
fn no_range() -> JobFailure {
    JobFailure::new(
        "no_range",
        "Audio Panning to Video tracks over a range of the timeline, from its In to its Out: \
         without one nothing is tracked",
    )
}

/// The failure of a job whose `what` `id` is not there.
fn gone(what: &str, id: &str) -> JobFailure {
    JobFailure::new("stale", format!("there is no {what} {id} in the project"))
}

/// The failure of a job whose first frame could not be drawn.
fn unseen(fault: &Fault) -> JobFailure {
    JobFailure::new("draw", fault.message.clone())
}

/// The failure of a job that was cancelled, which the queue tells as cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "it was cancelled")
}

#[cfg(test)]
mod tests {
    //! The job held to the video spec §14.7 over pictures that the tests make (a square moving
    //! right with a faintly textured ground) and fake models of points, in the sample project;
    //! and, where there is a graphics card, over a timeline of a moving square that the probe
    //! draws. Written without a build (2026-11-28) and not run yet. The bounds that are guesses
    //! until the tests run:
    //!
    //! | bound | value | of |
    //! |---|---|---|
    //! | [`NEAR`] | 0.25 pixel | how far the trackers put the square from where it is |
    //! | [`MOST_KEPT`] | 4 | the points that the thinning keeps of 31 pans of a square moving steadily, followed |
    //! | [`DRAWN_NEAR`] | 0.01 | how far the pan of a square that the probe drew is from where its clip puts it |
    //!
    //! The pans of places given exactly (not followed) are compared within 1e-12, and the times
    //! of the points of a lane to the tick: those are worked out by hand from the model's
    //! `pasted`.

    #![allow(
        clippy::float_cmp,
        reason = "values that the tests gave, or that a lane copies whole, compared as they are"
    )]

    use std::ffi::OsString;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    use clavilux_infer::paths::AI_HOME_VARIABLE;
    use clavilux_infer::{Paths, Registry};
    use clavilux_model::grade::{Interp, Key, Param};
    use clavilux_model::{Clip, Rgba, Source, Transform};

    use super::*;
    use crate::session::Kind;
    use crate::video_ai::jobs::VideoJobs;

    /// How far the trackers put the square from where it is, in pixels (a guess until the tests
    /// run).
    const NEAR: f64 = 0.25;

    /// The most points that the thinning keeps of the pans of a square moving steadily, followed
    /// over 31 frames (a guess until the tests run: a straight line keeps its two ends).
    const MOST_KEPT: u64 = 4;

    /// How far the pan of a square that the probe drew is from where its clip puts it (a guess
    /// until the tests run).
    const DRAWN_NEAR: f64 = 0.01;

    /// The pictures of the tests: 320 × 180.
    const WIDE: u32 = 320;
    const HIGH: u32 = 180;

    /// Half the side of the square, in pixels.
    const HALF: f64 = 8.0;

    /// The frames that the square moves over: 0 to 30, `TO` the frame after the last.
    const TO: i64 = 31;

    /// A frame of the tests as a number of floats.
    fn float(frame: i64) -> f64 {
        f64::from(i32::try_from(frame).unwrap())
    }

    /// How far the picture has moved at `frame`: 4 pixels right a frame.
    fn shift(frame: i64) -> f64 {
        4.0 * float(frame)
    }

    /// Where the middle of the square is at `frame`.
    fn truth(frame: i64) -> [f64; 2] {
        [48.0 + shift(frame), 90.0]
    }

    /// The share of the way across the picture of the square at `frame`.
    fn share_at(frame: i64) -> f64 {
        (truth(frame)[0] + 0.5) / f64::from(WIDE)
    }

    /// The pan of the square at `frame`.
    fn pan_at(frame: i64) -> f64 {
        2.0 * share_at(frame) - 1.0
    }

    /// How far a place `d` pixels within an edge of the square is in it: none a pixel and a half
    /// outside, all a pixel and a half within, and smoothly between.
    fn inside_by(d: f64) -> f64 {
        let t = ((d + 1.5) / 3.0).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// The picture of `frame`: a faintly textured ground with a bright square of 16 pixels a side
    /// on it, the two moving right together, 4 pixels a frame (the centre of the pixel at column
    /// `i` being at `i`).
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a grey of the tests, from 0 to 1"
    )]
    fn picture_at(frame: i64) -> Plane<[f32; 3]> {
        let at = truth(frame);
        let moved = shift(frame);
        let mut picture = Plane::new(WIDE, HIGH, [0.0_f32; 3]);
        for y in 0..HIGH {
            for x in 0..WIDE {
                let (across, down) = (f64::from(x), f64::from(y));
                let ground = 0.25 + 0.02 * ((across - moved) * 0.31).sin() * (down * 0.27).cos();
                let inside = inside_by(HALF - (across - at[0]).abs())
                    * inside_by(HALF - (down - at[1]).abs());
                let grey = (ground + 0.6 * inside) as f32;
                *picture.at_mut(x, y) = [grey; 3];
            }
        }
        picture
    }

    /// The span of the square, from where it is at frame 0.
    fn span() -> Span {
        Span {
            from: 0,
            to: TO,
            size: (WIDE, HIGH),
            start: truth(0),
        }
    }

    /// A fake model of points, of the one point on the square: it puts it a little off where the
    /// square is, says that it is hidden at the frames of `hidden`, and fails at `fails`, saying
    /// nothing from then on; and keeps the frames that it was asked of, in order.
    #[derive(Default)]
    struct Fake {
        hidden: Vec<i64>,
        fails: Option<i64>,
        failed: Option<String>,
        asked: Vec<i64>,
    }

    impl Coarser for Fake {
        fn coarse(
            &mut self,
            frame: i64,
            _picture: &Plane<[f32; 3]>,
            points: &[[f64; 2]],
        ) -> Option<Vec<Coarse>> {
            self.asked.push(frame);
            if self.failed.is_some() {
                return None;
            }
            if self.fails == Some(frame) {
                self.failed = Some("broken".to_owned());
                return None;
            }
            let at = truth(frame);
            let said = Coarse {
                at: [at[0] + 2.0, at[1] - 1.5],
                occluded: self.hidden.contains(&frame),
            };
            Some(vec![said; points.len()])
        }

        fn failed(&self) -> Option<&str> {
            self.failed.as_deref()
        }

        fn model(&self) -> &'static str {
            "fake"
        }
    }

    /// What the tests draw in place of the probe: the picture of each frame, whatever the
    /// timeline.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the signature of what draws, which the job takes"
    )]
    fn drawn_picture(_: &Arc<Project>, _: &str, frame: i64) -> Result<Plane<[f32; 3]>, Fault> {
        Ok(picture_at(frame))
    }

    /// What gives no model of points: the point tracker.
    fn no_model() -> impl Fn((u32, u32), Cancel) -> Option<Box<dyn Coarser>> {
        |_, _| None
    }

    /// The video parts of an engine of the sample project in `dir` (its track `A1` of sound, its
    /// timeline `t1` at 25 frames a second and 48 kHz), and the runtime that they are of.
    fn parts_of(dir: &Path) -> (Arc<VideoParts>, tokio::runtime::Runtime) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let playing = Arc::new(AtomicBool::new(false));
        let parts = VideoParts::for_tests(dir, Arc::new(VideoJobs::new()), &runtime, &playing);
        (parts, runtime)
    }

    /// A registry of the two models of `IntelliTrack`, which pins none of their files.
    fn registry() -> Registry {
        let file = |name: &str, model: &str| {
            json!({"name": name, "size": null, "sha256": null,
                "urls": [format!("<mirror>{model}-1-{name}")]})
        };
        let json = json!({
            "version": 1,
            "mirror": "https://mirror.test/",
            "runtimes": [],
            "models": [
                {"id": BOOTSTAPIR, "version": "1", "title": "BootsTAPIR", "licence": "Apache-2.0",
                 "purpose": ["video:intellitrack"],
                 "files": [file("bootstapir_query.onnx", BOOTSTAPIR),
                           file("bootstapir_step.onnx", BOOTSTAPIR)]},
                {"id": VITTRACK, "version": "1", "title": "VitTrack", "licence": "Apache-2.0",
                 "purpose": ["video:intellitrack"],
                 "files": [file("object_tracking_vittrack_2023sep.onnx", VITTRACK)]}
            ]
        });
        Registry::parse(&json.to_string()).unwrap()
    }

    /// The parts of [`parts_of`], but with a runtime of models of [`registry`] whose folder of AI
    /// is an empty folder of `dir`: no model of `IntelliTrack` is installed, whatever the machine
    /// has.
    fn without_models(dir: &Path, runtime: &tokio::runtime::Runtime) -> Arc<VideoParts> {
        let playing = Arc::new(AtomicBool::new(false));
        let made = VideoParts::for_tests(dir, Arc::new(VideoJobs::new()), runtime, &playing);
        let home: OsString = dir.join("ai").into_os_string();
        let lookup = move |name: &str| (name == AI_HOME_VARIABLE).then(|| home.clone());
        let ai = Arc::new(Runtime::with_registry(
            Paths::from_lookup(&lookup, None),
            registry(),
        ));
        Arc::new(VideoParts {
            state: Arc::clone(&made.state),
            pixels: Arc::clone(&made.pixels),
            ai,
            stores: Arc::clone(&made.stores),
            jobs: Arc::clone(&made.jobs),
            project: made.project.clone(),
            runtime: made.runtime.clone(),
            permit: made.permit.clone(),
            playing: Arc::clone(&made.playing),
            graphics: Arc::clone(&made.graphics),
            probe: Arc::clone(&made.probe),
        })
    }

    /// The fields of a job of the square over `from..to` on track `A1`, the point where the
    /// square is at `from`.
    fn asked(from: i64, to: i64) -> Value {
        let at = truth(from);
        let point = [
            (at[0] + 0.5) / f64::from(WIDE),
            (at[1] + 0.5) / f64::from(HIGH),
        ];
        json!({"kind": "audio_pan", "timeline": "t1", "track": "A1", "from": from, "to": to,
            "axis": "x", "point": point})
    }

    /// The target of track `A1` of `t1` over the square's frames, the track's lane of `pan.x`
    /// `lane` and its strip's pan across `fixed`.
    fn target_on(lane: Option<AutomationLane>, fixed: f64) -> Target {
        Target {
            timeline: "t1".into(),
            track: "A1".into(),
            from: 0,
            to: TO,
            point: [share_at(0), 0.5],
            read: Read {
                rate: Rate { num: 25, den: 1 },
                sample_rate: 48_000,
                locked: false,
                lane,
                fixed,
            },
        }
    }

    /// A lane of `pan.x` of `points`.
    fn lane_of(points: Vec<LanePoint>) -> AutomationLane {
        AutomationLane {
            points,
            kind: LaneKind::Continuous,
            scale: Some(LaneScale::Linear),
        }
    }

    /// The reason of the failure that `result` is to be.
    fn reason_of(result: Result<JobOutcome, JobFailure>) -> &'static str {
        match result {
            Ok(_) => panic!("the job was done"),
            Err(failure) => failure.reason,
        }
    }

    #[test]
    fn the_point_tracker_follows_a_square_moving_right_frame_by_frame() {
        let mut pictures = |frame: i64| Some(picture_at(frame));
        let mut shares = Vec::new();
        let places = follow(span(), &mut pictures, None, &Cancel::new(), &mut |share| {
            shares.push(share);
        })
        .unwrap();
        assert_eq!(places.len(), 31);
        for (frame, place) in (0..).zip(&places) {
            let at = place.expect("the square is not lost");
            let want = truth(frame);
            assert!(
                (at[0] - want[0]).hypot(at[1] - want[1]) < NEAR,
                "frame {frame}: {at:?}"
            );
        }
        // Each frame after the first is told, the last as all of them.
        assert_eq!(shares.len(), 30);
        assert_eq!(shares.last(), Some(&1.0));
    }

    #[test]
    fn intellitrack_puts_the_point_where_its_model_says_and_a_hidden_point_keeps_its_last_pan() {
        let mut fake = Fake {
            hidden: vec![10, 11, 12],
            ..Fake::default()
        };
        let mut pictures = |frame: i64| Some(picture_at(frame));
        let places = follow(
            span(),
            &mut pictures,
            Some(&mut fake),
            &Cancel::new(),
            &mut |_| {},
        )
        .unwrap();
        // Asked of the frame that the way starts from, then of each frame in turn.
        assert_eq!(fake.asked, (0..TO).collect::<Vec<i64>>());
        for (frame, place) in (0..).zip(&places) {
            if (10..=12).contains(&frame) {
                assert_eq!(*place, None, "frame {frame}");
                continue;
            }
            // Found by Lucas–Kanade within 8 pixels of where the model puts it: on the square.
            let at = place.expect("the square is seen");
            let want = truth(frame);
            assert!(
                (at[0] - want[0]).hypot(at[1] - want[1]) < NEAR,
                "frame {frame}: {at:?}"
            );
        }
        let pans = pans_of(&places, WIDE, pan_of(share_at(0)));
        for frame in 10..=12 {
            assert_eq!(pans[frame], pans[9], "frame {frame}");
        }
        assert!(pans[13] > pans[9]);
    }

    #[test]
    fn the_pans_of_a_square_moving_right_rise_and_make_a_new_lane_of_its_ends_joined_to_the_strip()
    {
        let places: Vec<Option<[f64; 2]>> = (0..TO).map(|frame| Some(truth(frame))).collect();
        let pans = pans_of(&places, WIDE, pan_of(share_at(0)));
        for (frame, pan) in (0..).zip(&pans) {
            assert!((pan - pan_at(frame)).abs() < 1e-12, "frame {frame}: {pan}");
        }
        let (op, kept) = lane_change(&target_on(None, 0.0), &pans);
        // A straight line keeps its two ends.
        assert_eq!(kept, 2);
        let Some(Op::SetLane {
            timeline,
            of,
            path,
            lane: Some(lane),
        }) = op
        else {
            panic!("no lane is set")
        };
        assert_eq!(
            (timeline.as_str(), of, path.as_str()),
            ("t1", LanesOf::Track("A1".into()), "pan.x")
        );
        assert_eq!(
            (lane.kind, lane.scale),
            (LaneKind::Continuous, Some(LaneScale::Linear))
        );
        // Frames of 1920 samples at 48 kHz: the range from 0 to 59 520, joined over 480 samples
        // at each end to the strip's pan in the middle.
        let ticks: Vec<i64> = lane.points.iter().map(|p| p.at.ticks).collect();
        assert_eq!(ticks, [0, 480, 57_600, 59_040, 59_520]);
        assert!(lane.points.iter().all(|p| p.at.scale == 48_000));
        let values: Vec<f64> = lane.points.iter().map(|p| p.value).collect();
        assert_eq!(values[0], 0.0);
        assert!((values[1] - (pan_at(0) + (pan_at(30) - pan_at(0)) / 120.0)).abs() < 1e-12);
        assert!((values[2] - pan_at(30)).abs() < 1e-12);
        assert_eq!(values[3], values[2]);
        assert_eq!(values[4], 0.0);
    }

    #[test]
    fn a_lane_that_the_track_has_is_spliced_over_the_range_and_left_as_it_was_outside_it() {
        // A lane from -0.5 at 0 to 0.5 at 2 s, and a range of frames 10 to 20 of it.
        let old = vec![point(0, 48_000, -0.5), point(96_000, 48_000, 0.5)];
        let target = Target {
            from: 10,
            to: 20,
            ..target_on(Some(lane_of(old.clone())), 0.0)
        };
        let pans: Vec<f64> = (0..10).map(|i| -0.2 + 0.05 * float(i)).collect();
        let (op, kept) = lane_change(&target, &pans);
        assert_eq!(kept, 2);
        let Some(Op::SpliceLane {
            at, remove, points, ..
        }) = op
        else {
            panic!("the lane is not spliced")
        };
        // Put after the first point, taking none away: the old points stay where they were.
        assert_eq!((at, remove), (1, 0));
        let ticks: Vec<i64> = points.iter().map(|p| p.at.ticks).collect();
        assert_eq!(ticks, [19_200, 19_680, 36_480, 37_920, 38_400]);
        // At each end of the range, the value that the lane had there.
        assert!((points[0].value - -0.3).abs() < 1e-12);
        assert!((points[4].value - -0.1).abs() < 1e-12);
        // Within, the pans: 10 ms in, a 36th of the way from the first to the last.
        assert!((points[1].value - (-0.2 + 0.45 / 36.0)).abs() < 1e-12);
        assert!((points[2].value - 0.25).abs() < 1e-12);
        assert_eq!(points[3].value, points[2].value);
        let mut spliced = old[..at].to_vec();
        spliced.extend(points);
        spliced.extend_from_slice(&old[at + remove..]);
        assert_eq!(spliced.first(), old.first());
        assert_eq!(spliced.last(), old.last());
        assert_eq!(spliced.len(), 7);
        // The same pans written again over the lane so made change nothing.
        let again = Target {
            from: 10,
            to: 20,
            ..target_on(Some(lane_of(spliced)), 0.0)
        };
        assert_eq!(lane_change(&again, &pans).0, None);
    }

    #[test]
    fn the_job_writes_the_rising_pan_of_a_square_moving_right_as_a_new_lane_of_pan_x_in_one_step() {
        let dir = tempfile::tempdir().unwrap();
        let (parts, _runtime) = parts_of(dir.path());
        let mut frames_drawn = Vec::new();
        let mut draw =
            |_: &Arc<Project>, timeline: &str, frame: i64| -> Result<Plane<[f32; 3]>, Fault> {
                assert_eq!(timeline, "t1");
                frames_drawn.push(frame);
                Ok(picture_at(frame))
            };
        let mut stages: Vec<&'static str> = Vec::new();
        let mut progress = |progress: Progress| stages.push(progress.stage);
        let never = || false;
        let mut context = VideoJobContext::for_tests(
            "vj1",
            "audio_pan",
            Arc::clone(&parts),
            &mut progress,
            &never,
        );
        let outcome = job(&mut context, &asked(0, TO), &mut draw, &no_model()).unwrap();
        drop(context);
        // Each frame of the range is drawn once, in order.
        assert_eq!(frames_drawn, (0..TO).collect::<Vec<i64>>());
        assert_eq!(stages.first(), Some(&"reading_frames"));
        assert!(stages.contains(&"tracking"));
        assert_eq!(stages.last(), Some(&"writing"));
        assert_eq!(outcome.result["lost"], 0);
        assert_eq!(outcome.result["model"], Value::Null);
        let kept = outcome.result["points"].as_u64().unwrap();
        assert!((2..=MOST_KEPT).contains(&kept), "{kept} points kept");
        assert!(!outcome.unrecorded);
        assert_eq!(outcome.changes.len(), 1);
        assert_eq!(outcome.changes[0]["op"], "set_lane");
        let mut state = parts.state.blocking_lock();
        assert!((outcome.check)(state.snapshot().as_ref()));
        state.apply_for(Kind::Desktop, outcome.changes).unwrap();
        let project = state.snapshot();
        drop(state);
        let lane = &project.timelines[0].tracks[1].audio.lanes[PATH];
        let values: Vec<f64> = lane.points.iter().map(|p| p.value).collect();
        // Joined to the strip's pan, in the middle, at each end of the range.
        assert_eq!(values.first(), Some(&0.0));
        assert_eq!(values.last(), Some(&0.0));
        let tracked = &values[1..values.len() - 1];
        assert!(
            tracked.windows(2).all(|pair| pair[0] <= pair[1]),
            "{values:?}"
        );
        assert!((tracked[0] - pan_at(0)).abs() < 0.01, "{values:?}");
        assert!(
            (tracked[tracked.len() - 1] - pan_at(30)).abs() < 0.01,
            "{values:?}"
        );
        // The project changed since: what was read is not as it was.
        assert!(!(outcome.check)(project.as_ref()));
    }

    #[test]
    fn a_job_without_a_range_is_refused_before_a_frame_is_drawn() {
        let dir = tempfile::tempdir().unwrap();
        let (parts, _runtime) = parts_of(dir.path());
        let mut frames_drawn = 0;
        let mut draw = |project: &Arc<Project>, timeline: &str, frame: i64| {
            frames_drawn += 1;
            drawn_picture(project, timeline, frame)
        };
        let mut progress = |_: Progress| {};
        let never = || false;
        let mut context = VideoJobContext::for_tests(
            "vj2",
            "audio_pan",
            Arc::clone(&parts),
            &mut progress,
            &never,
        );
        let point = json!([0.5, 0.5]);
        for params in [
            json!({"kind": "audio_pan", "timeline": "t1", "track": "A1", "point": point}),
            json!({"kind": "audio_pan", "timeline": "t1", "track": "A1", "from": 10,
                "point": point}),
            json!({"kind": "audio_pan", "timeline": "t1", "track": "A1", "from": null,
                "to": 20, "point": point}),
            json!({"kind": "audio_pan", "timeline": "t1", "track": "A1", "from": 20, "to": 20,
                "point": point}),
            json!({"kind": "audio_pan", "timeline": "t1", "track": "A1", "from": 30, "to": 20,
                "point": point}),
        ] {
            let failed = job(&mut context, &params, &mut draw, &no_model());
            assert_eq!(reason_of(failed), "no_range", "{params}");
        }
        drop(context);
        assert_eq!(frames_drawn, 0);
    }

    #[test]
    fn fields_that_are_not_the_job_s_or_not_of_a_track_of_sound_are_refused_before_anything_is_drawn(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (parts, _runtime) = parts_of(dir.path());
        let mut frames_drawn = 0;
        let mut draw = |project: &Arc<Project>, timeline: &str, frame: i64| {
            frames_drawn += 1;
            drawn_picture(project, timeline, frame)
        };
        let mut progress = |_: Progress| {};
        let never = || false;
        let mut context = VideoJobContext::for_tests(
            "vj3",
            "audio_pan",
            Arc::clone(&parts),
            &mut progress,
            &never,
        );
        let with = |field: &str, value: Value| {
            let mut params = asked(0, TO);
            params[field] = value;
            params
        };
        for (params, reason) in [
            (with("axis", json!("y")), "job_fields"),
            (with("point", json!([1.5, 0.5])), "job_fields"),
            (with("point", json!([0.5])), "job_fields"),
            (with("speed", json!(2)), "job_fields"),
            (with("from", json!(-5)), "job_fields"),
            (with("track", json!("V1")), "job_fields"),
            (with("track", json!("A9")), "stale"),
            (with("timeline", json!("t9")), "stale"),
        ] {
            let failed = job(&mut context, &params, &mut draw, &no_model());
            assert_eq!(reason_of(failed), reason, "{params}");
        }
        // A track that is locked is not written.
        parts
            .state
            .blocking_lock()
            .apply_for(
                Kind::Desktop,
                vec![json!({"op": "set_track", "timeline": "t1", "id": "A1", "locked": true})],
            )
            .unwrap();
        let failed = job(&mut context, &asked(0, TO), &mut draw, &no_model());
        assert_eq!(reason_of(failed), "locked");
        drop(context);
        assert_eq!(frames_drawn, 0);
    }

    #[test]
    fn the_point_tracker_is_used_where_no_model_of_intellitrack_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let parts = without_models(dir.path(), &runtime);
        assert!(predictor_of(&parts, (640, 360), Cancel::new()).is_none());
        // A job of no model runs on the processor.
        assert_eq!(lane(&parts, &asked(0, TO)), Lane::Cpu);
        // And the job is done by the point tracker, as `run` makes it, its model none.
        let models = |size: (u32, u32), cancel: Cancel| predictor_of(&parts, size, cancel);
        let mut draw = drawn_picture;
        let mut progress = |_: Progress| {};
        let never = || false;
        let mut context = VideoJobContext::for_tests(
            "vj5",
            "audio_pan",
            Arc::clone(&parts),
            &mut progress,
            &never,
        );
        let outcome = job(&mut context, &asked(0, TO), &mut draw, &models).unwrap();
        assert_eq!(outcome.result["model"], Value::Null);
        assert_eq!(outcome.result["lost"], 0);
    }

    #[test]
    fn a_model_that_fails_as_it_goes_ends_the_job_failed_with_the_reason_model() {
        let dir = tempfile::tempdir().unwrap();
        let (parts, _runtime) = parts_of(dir.path());
        let failing = |_: (u32, u32), _: Cancel| -> Option<Box<dyn Coarser>> {
            Some(Box::new(Fake {
                fails: Some(5),
                ..Fake::default()
            }))
        };
        let mut frames_drawn = Vec::new();
        let mut draw = |project: &Arc<Project>, timeline: &str, frame: i64| {
            frames_drawn.push(frame);
            drawn_picture(project, timeline, frame)
        };
        let mut progress = |_: Progress| {};
        let never = || false;
        let mut context = VideoJobContext::for_tests(
            "vj6",
            "audio_pan",
            Arc::clone(&parts),
            &mut progress,
            &never,
        );
        let failed = job(&mut context, &asked(0, TO), &mut draw, &failing);
        drop(context);
        assert_eq!(reason_of(failed), "model");
        // The track stops at the frame that the model failed at.
        assert_eq!(frames_drawn, (0..=5).collect::<Vec<i64>>());
    }

    #[test]
    fn a_job_that_is_cancelled_ends_cancelled_and_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (parts, _runtime) = parts_of(dir.path());
        let mut frames_drawn = Vec::new();
        let mut draw = |project: &Arc<Project>, timeline: &str, frame: i64| {
            frames_drawn.push(frame);
            drawn_picture(project, timeline, frame)
        };
        let mut progress = |_: Progress| {};
        let never = || false;
        let mut context = VideoJobContext::for_tests(
            "vj7",
            "audio_pan",
            Arc::clone(&parts),
            &mut progress,
            &never,
        );
        context.cancel.cancel();
        let failed = job(&mut context, &asked(0, TO), &mut draw, &no_model());
        drop(context);
        assert_eq!(reason_of(failed), "cancelled");
        // It stops after the frame that it heard of the cancel at.
        assert_eq!(frames_drawn, [0, 1]);
    }

    #[test]
    fn a_frame_that_cannot_be_drawn_ends_the_job_failed_with_the_reason_draw() {
        let dir = tempfile::tempdir().unwrap();
        let (parts, _runtime) = parts_of(dir.path());
        let mut draw = |project: &Arc<Project>, timeline: &str, frame: i64| {
            if frame == 7 {
                return Err(crate::probe::drawing("the card was lost"));
            }
            drawn_picture(project, timeline, frame)
        };
        let mut progress = |_: Progress| {};
        let never = || false;
        let mut context = VideoJobContext::for_tests(
            "vj8",
            "audio_pan",
            Arc::clone(&parts),
            &mut progress,
            &never,
        );
        let Err(failure) = job(&mut context, &asked(0, TO), &mut draw, &no_model()) else {
            panic!("a job of a frame that cannot be drawn was done")
        };
        assert_eq!(
            (failure.reason, failure.message.as_str()),
            ("draw", "the card was lost")
        );
    }

    #[test]
    fn a_frame_is_drawn_small_by_its_long_side_and_read_back_as_display_rgb() {
        use crate::probe::Probe;
        assert_eq!(Probe::small_size(1920, 1080, LONG_SIDE), (640, 360));
        assert_eq!(Probe::small_size(1080, 1920, LONG_SIDE), (360, 640));
        assert_eq!(Probe::small_size(3840, 1606, LONG_SIDE), (640, 268));
        // Never larger than the timeline, and never of no pixel.
        assert_eq!(Probe::small_size(320, 180, LONG_SIDE), (320, 180));
        assert_eq!(Probe::small_size(0, 0, LONG_SIDE), (1, 1));
        let floats = [0.5, 1.5, -0.25, 1.0, f32::NAN, 0.2, 0.75, 0.5];
        let picture = Probe::display_rgb(&floats, 2, 1);
        assert_eq!((picture.width, picture.height), (2, 1));
        assert_eq!(picture.data, [[0.5, 1.0, 0.0], [0.0, 0.2, 0.75]]);
    }

    #[test]
    fn a_square_moving_on_a_timeline_that_the_probe_draws_gives_a_rising_pan_x_lane() {
        // The probe draws on the card: without one (or the system's software adapter), skipped.
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (parts, _runtime) = parts_of(dir.path());
        // A white square, 4 % of the timeline, moving from 30 % to 60 % of the way across over
        // frames 0 to 24, in place of the clip of media of the track of picture.
        let key = |frame: i64, value: f64| Key {
            frame,
            value,
            interp: Interp::Linear,
        };
        let mut square = Clip::new(
            "",
            Source::Color {
                color: Rgba([255, 255, 255, 255]),
            },
            0,
            25,
        );
        square.transform = Transform {
            x: Param::Keys(vec![key(0, -0.2), key(24, 0.1)]),
            scale: Param::Fixed(0.04),
            ..Transform::NONE
        };
        let changes: Vec<Value> = [
            Op::RemoveClip {
                timeline: "t1".into(),
                id: "c1".into(),
            },
            Op::InsertClip {
                timeline: "t1".into(),
                track: "V1".into(),
                clip: square,
            },
        ]
        .iter()
        .map(|op| serde_json::to_value(op).unwrap())
        .collect();
        parts
            .state
            .blocking_lock()
            .apply_for(Kind::Desktop, changes)
            .unwrap();
        let probe = Arc::clone(&parts.probe);
        let mut draw = |project: &Arc<Project>, timeline: &str, frame: i64| {
            probe.draw_luma(project, timeline, frame, LONG_SIDE)
        };
        let mut progress = |_: Progress| {};
        let never = || false;
        let mut context = VideoJobContext::for_tests(
            "vj9",
            "audio_pan",
            Arc::clone(&parts),
            &mut progress,
            &never,
        );
        let params = json!({"kind": "audio_pan", "timeline": "t1", "track": "A1", "from": 0,
            "to": 25, "axis": "x", "point": [0.3, 0.5]});
        let outcome = job(&mut context, &params, &mut draw, &no_model()).unwrap();
        drop(context);
        assert_eq!(outcome.result["lost"], 0);
        let mut state = parts.state.blocking_lock();
        state.apply_for(Kind::Desktop, outcome.changes).unwrap();
        let project = state.snapshot();
        drop(state);
        let lane = &project.timelines[0].tracks[1].audio.lanes[PATH];
        let values: Vec<f64> = lane.points.iter().map(|p| p.value).collect();
        let tracked = &values[1..values.len() - 1];
        assert!(
            tracked.windows(2).all(|pair| pair[0] <= pair[1]),
            "{values:?}"
        );
        // From -0.4 to 0.2: 2x - 1 of 0.3 and of 0.6; the first a quarter of a frame in.
        let quarter = 0.025 / 4.0;
        assert!(
            (tracked[0] - -0.4).abs() < DRAWN_NEAR + quarter,
            "{values:?}"
        );
        assert!(
            (tracked[tracked.len() - 1] - 0.2).abs() < DRAWN_NEAR,
            "{values:?}"
        );
    }
}
