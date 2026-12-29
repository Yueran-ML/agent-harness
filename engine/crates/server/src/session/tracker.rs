//! `track.*`: the window tracker of the Color page (T24; Reference Manual of Resolve 20,
//! chapter 140, pp. 3229–3255) run on the frames of a clip, and the edits of the Tracker palette.
//!
//! # A track
//!
//! `track.start` checks the request against the project as it is, reserves a native gesture of
//! the connection that asked, answers at once, and tracks on a thread of its own, off the
//! engine's tasks and the playback:
//!
//! - The frames are those of the clip's media, as the keys of its grade count them (its source
//!   frames, T3c), decoded on the processor (its proxy where it has a usable one), turned upright,
//!   and scaled to [`analysis_size`]: the frames the window's track data is in pixels of. A track goes no further than the frames that the clip
//!   shows: a clip played backward is tracked forward in time on the timeline (p. 3231).
//! - The track so far is written into the window as the next change of the same gesture, every
//!   [`COMMIT_EVERY`] while it is short and further apart as it grows ([`commit_interval`]), as
//!   each write sends every client the window's whole track: the viewer shows the window
//!   following and the palette its curves, and the whole track is one step to undo.
//!   `track.progress` tells the frame reached.
//! - Stop (`track.stop`, Ctrl+Alt+T) ends it between frames; what was tracked stays, as does
//!   the part of a track that ended at a frame that could not be decoded (p. 3231 says a new
//!   track overwrites the frames it reaches; nothing says a stopped track is taken back).
//!   A change of the project by anyone else, Undo or Redo, or the connection going, ends it
//!   too, as a change of the project ends a drag; what it wrote before stays in the history as
//!   its own step, under what was done after it.
//! - `track.state` tells how it ended.
//!
//! Frames the tracker lost the subject at are taken off the curves, which a line bridges
//! (the core's behaviour). A clip's transition handles, timeline and group grades, and titles
//! or colours, which have no frames of a source to track, are not tracked.
//!
//! `track.start` with `fusion` in the place of a window follows the patterns of a Tracker of a
//! composition through the frames of its clip instead (T17b): the same job, gesture, writes,
//! events and endings (see `fusion`). With `planar`, it follows the region of a Planar Tracker
//! as a plane and writes its path (T19, see `planar`).
//!
//! `IntelliTrack` (V4.7, the video spec §14.6) follows the crosshairs of a window (`tracker:
//! "intelli"`) or the patterns of a Tracker (`fusion.intelli`) where its model puts them at each
//! frame: the model and the pictures it is given are made on the track's thread (see `intelli`).
//!
//! `track.stabilize` measures the motion of the whole picture of a clip, frame by frame, for
//! its stabilizer (T18a): a job of the same kind, which `track.stop` stops and whose events are
//! the same, but which goes over every frame that the clip shows whatever the playhead, and
//! writes what it measured once, at its end (see `stabilize`).

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;

use clavilux_media::{Converter, Hardware, MediaError, VideoDecoder};
use clavilux_model::grade::window::tracking::{Mode, WindowTracking};
use clavilux_model::grade::window::{bounds, DEFAULT_EXTENT};
use clavilux_model::grade::{
    Bounds, Corrector, NodeKind, Param, Target, Window, WindowPoint, WindowShape,
};
use clavilux_model::keyframes::KeyClock;
use clavilux_model::span::Reading;
use clavilux_model::{Clip, Media, Source, Timeline, VideoFacts};
use clavilux_track::{
    CloudOptions, Component, Components, Direction, Job, Luma, PointOptions, Region, Step,
    TrackData, TrackError, Tracker,
};

use crate::tracking::{analysis_of, analysis_size, key_points, unkey_points, untracked};

use super::{
    json, rpc, Arc, AtomicBool, Connection, Deserialize, Engine, Fault, Instant, Kind, Mutex,
    Ordering, OwnedGesture, RawValue, Reply, State, Value,
};
use crate::proxy;

mod fusion;
mod intelli;
mod planar;
mod stabilize;

/// How often the track so far is written into the window while it goes on, while it is short.
pub const COMMIT_EVERY: std::time::Duration = std::time::Duration::from_millis(150);

/// The longest time between two writes of a track, however long: the viewer still follows it.
pub const COMMIT_MOST: std::time::Duration = std::time::Duration::from_secs(1);

/// The bytes of writes a track sends each client in a second, at most, below [`COMMIT_MOST`].
const COMMIT_BYTES_PER_SECOND: u64 = 2_000_000;

/// The time from a write of a track of `bytes` (its operation as written, which every client is
/// sent, parses and draws) that held the engine for `took` to the next: [`COMMIT_EVERY`], or
/// longer as the track grows, so that no more than [`COMMIT_BYTES_PER_SECOND`] are sent and the
/// writes hold the engine no more than a fifth of the time, but never more than [`COMMIT_MOST`].
#[must_use]
pub fn commit_interval(bytes: usize, took: std::time::Duration) -> std::time::Duration {
    let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
    let millis = bytes.saturating_mul(1000) / COMMIT_BYTES_PER_SECOND;
    std::time::Duration::from_millis(millis)
        .max(took.saturating_mul(5))
        .clamp(COMMIT_EVERY, COMMIT_MOST)
}

/// Frames decoded at once to track backward, from the earliest of them, so that a reverse track
/// does not seek for every frame.
const REVERSE_BLOCK: i64 = 12;

/// The one track of the engine that is going on.
#[derive(Default)]
pub(super) struct Tracks {
    next: u64,
    running: Option<Running>,
}

struct Running {
    job: String,
    owner: u64,
    stop: Arc<AtomicBool>,
}

fn refused(reason: &str, message: &str) -> Fault {
    Fault::new(rpc::REFUSED, message.to_owned()).with_data(json!({"reason":reason}))
}

/// A track of a window, as `track.start` asks for it, but for the revision that it was asked
/// at.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    grade: Target,
    node: String,
    window: String,
    /// The playhead, as the keys of the grade count frames.
    frame: i64,
    direction: Direction,
    #[serde(default)]
    tracker: TrackerKind,
    #[serde(default)]
    components: Components,
}

/// What `track.start` takes, as it is written.
const START_TAKES: &str = "{grade,node,window,revision,frame,direction,tracker?,components?} \
     or {fusion:{timeline,clip,node,trackers?,intelli?},revision,frame,direction} \
     or {planar:{timeline,clip,node},revision,frame,direction}";

/// `track.start` as it is written: a window (`grade`, `node` and `window`, with the settings of
/// its tracker), the patterns of a Tracker of a composition (`fusion`) or the region of a Planar
/// Tracker (`planar`), one of the three.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    #[serde(default)]
    grade: Option<Target>,
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    window: Option<String>,
    #[serde(default)]
    fusion: Option<fusion::Aim>,
    #[serde(default)]
    planar: Option<planar::Aim>,
    revision: u64,
    frame: i64,
    direction: Direction,
    #[serde(default)]
    tracker: Option<TrackerKind>,
    #[serde(default)]
    components: Option<Components>,
}

/// What a `track.start` asks to track.
enum Asked {
    Window(Start),
    Fusion(fusion::Start),
    Planar(planar::Start),
}

impl Asked {
    /// Whether it asks for `IntelliTrack`, whose model runs with the video parts of the engine.
    fn asks_intelli(&self) -> bool {
        match self {
            Asked::Window(start) => start.tracker == TrackerKind::Intelli,
            Asked::Fusion(start) => start.asks_intelli(),
            Asked::Planar(_) => false,
        }
    }
}

/// A track checked against the project, to be started: the plan of a window, of a Tracker or of
/// a Planar Tracker.
enum Launch {
    Window(Box<Plan>),
    Fusion(Box<fusion::Plan>),
    Planar(Box<planar::Plan>),
}

impl Request {
    /// The revision that it was asked at, and what it asks to track; refused where it gives
    /// more than one of a window, `fusion` and `planar`, none of them whole, or the settings of
    /// the tracker of a window with `fusion` or `planar`.
    fn asked(self) -> Result<(u64, Asked), Fault> {
        let Request {
            grade,
            node,
            window,
            fusion,
            planar,
            revision,
            frame,
            direction,
            tracker,
            components,
        } = self;
        let of_a_window = tracker.is_some() || components.is_some();
        let asked = match (fusion, planar, grade, node, window) {
            (None, None, Some(grade), Some(node), Some(window)) => Asked::Window(Start {
                grade,
                node,
                window,
                frame,
                direction,
                tracker: tracker.unwrap_or_default(),
                components: components.unwrap_or_default(),
            }),
            (Some(aim), None, None, None, None) if !of_a_window => Asked::Fusion(fusion::Start {
                aim,
                frame,
                direction,
            }),
            (None, Some(aim), None, None, None) if !of_a_window => Asked::Planar(planar::Start {
                aim,
                frame,
                direction,
            }),
            _ => {
                return Err(Fault::params(
                    "track.start tracks a window, given by grade, node and window, the patterns \
                     of a Tracker, given by fusion, or the region of a Planar Tracker, given by \
                     planar: one of the three, and tracker and components with a window alone",
                )
                .with_data(json!({"reason": "fusion"})));
            }
        };
        Ok((revision, asked))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TrackerKind {
    #[default]
    Cloud,
    Point,
    /// `IntelliTrack`: the point tracker's crosshairs where its model puts them.
    Intelli,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stop {
    job: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditRequest {
    grade: Target,
    node: String,
    window: String,
    revision: Option<u64>,
    edit: Edit,
}

/// An edit of the Tracker palette, each one step to undo.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Edit {
    /// Clear Selected Track Data (p. 3238): the samples from `from` to `to` of `components`
    /// (all where left out) taken away, a line bridging them.
    Clear {
        from: i64,
        to: i64,
        #[serde(default)]
        components: Option<Vec<Component>>,
    },
    /// The samples between `from` and `to` made the line between their values there.
    Interpolate {
        from: i64,
        to: i64,
        #[serde(default)]
        components: Option<Vec<Component>>,
    },
    /// Reset Track Data on Active Window (p. 3238). Frame mode's keyframes stay.
    Reset,
    /// Clip or Frame (p. 3236).
    Mode { mode: Mode },
    /// A keyframe of Frame mode at `frame`, at the motion and shape there (p. 3251), the window's
    /// tracker set up on frames of its clip first where it was never tracked (p. 3250).
    AddKey { frame: i64 },
    /// Delete Keyframe (pp. 3238, 3251): the tracker's keyframe and the points' keys at `frame`.
    DeleteKey { frame: i64 },
    /// The crosshairs of the point tracker, in normalized picture coordinates (Add Tracker
    /// puts one at the centre of the frame, Delete Tracker takes one away, p. 3238).
    Crosshairs { points: Vec<[f64; 2]> },
    /// Paste Track Data (p. 3233) of the window `from` of the same node.
    Paste { from: String },
}

/// The corrector of `target`'s grade with the node `node`.
fn corrector<'a>(
    project: &'a clavilux_model::Project,
    target: &Target,
    node: &str,
) -> Option<&'a Corrector> {
    let grade = match target {
        Target::Clip { timeline, clip } => &clip_of(project, timeline, clip)?.1.grade,
        Target::Timeline { timeline } => {
            &project.timelines.iter().find(|t| &t.id == timeline)?.grade
        }
        Target::PreClip { .. }
        | Target::PostClip { .. }
        | Target::Photo { .. }
        | Target::Layer { .. } => return None,
    };
    match &grade.nodes.iter().find(|n| n.id == node)?.kind {
        NodeKind::Corrector(c) => Some(c),
        _ => None,
    }
}

fn clip_of<'a>(
    project: &'a clavilux_model::Project,
    timeline: &str,
    clip: &str,
) -> Option<(&'a clavilux_model::Timeline, &'a Clip)> {
    let timeline = project.timelines.iter().find(|t| t.id == timeline)?;
    let clip = timeline
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .find(|c| c.id == clip)?;
    Some((&**timeline, &**clip))
}

/// The windows of the node with `window` made `change` of, as an operation: it is given the
/// window, with its tracking (none made one), and the windows as they were.
fn set_tracking(
    project: &clavilux_model::Project,
    target: &Target,
    node: &str,
    window: &str,
    change: impl FnOnce(&mut Window, &[Window]) -> Result<(), Fault>,
) -> Result<Value, Fault> {
    if matches!(target, Target::Photo { .. } | Target::Layer { .. }) {
        return Err(refused(
            "untrackable",
            "a photo has no frames: no window of its grade, or of the grade of an adjustment layer \
             of it, is tracked",
        ));
    }
    let c = corrector(project, target, node).ok_or_else(|| refused("target", "no such node"))?;
    let mut windows = c.windows.clone();
    let index = windows
        .iter()
        .position(|w| w.id == window)
        .ok_or_else(|| refused("window", "no such window"))?;
    windows[index]
        .tracking
        .get_or_insert_with(WindowTracking::default);
    change(&mut windows[index], &c.windows)?;
    Ok(json!({"op":"set_node","grade":target,"id":node,"params":{"windows":windows}}))
}

/// The tracking of a window that [`set_tracking`] gives.
fn tracking_of(window: &mut Window) -> &mut WindowTracking {
    window.tracking.get_or_insert_with(WindowTracking::default)
}

/// What a track reads and where it writes, fixed when it starts.
struct Plan {
    job: String,
    owner: u64,
    kind: Kind,
    target: Target,
    node: String,
    window: String,
    media: Media,
    /// The upright frames' analysis size.
    size: [usize; 2],
    first: i64,
    last: i64,
    /// Where each source frame is on the timeline, to show it there.
    timeline: BTreeMap<i64, i64>,
    track: Job,
    data: TrackData,
    /// Of `IntelliTrack`, what its model is made with: given as the track is asked, none for the
    /// other trackers.
    intelli: Option<intelli::Aid>,
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    clippy::too_many_lines,
    reason = "sizes of pictures within 16384, frames within the model's; one check of a request"
)]
fn plan(
    project: &clavilux_model::Project,
    request: &Start,
    owner: u64,
    kind: Kind,
    job: String,
) -> Result<Plan, Fault> {
    let untrackable = |why: &str| {
        refused(
            "untrackable",
            &format!("this window cannot be tracked: {why}"),
        )
    };
    let Target::Clip { timeline, clip } = &request.grade else {
        return Err(untrackable(
            "only a clip's grade has frames of a source to track",
        ));
    };
    let (timeline, clip) =
        clip_of(project, timeline, clip).ok_or_else(|| refused("target", "no such clip"))?;
    let (media, video) = picture_of(project, clip, &untrackable)?;
    let c = corrector(project, &request.grade, &request.node)
        .ok_or_else(|| refused("target", "no such corrector"))?;
    let window = c
        .windows
        .iter()
        .find(|w| w.id == request.window)
        .ok_or_else(|| refused("window", "no such window"))?;
    if !window.enabled || window.shape.is_draft() {
        return Err(if window.enabled {
            refused("draft", "finish the window curve before tracking")
        } else {
            refused("window_off", "enable the window before tracking")
        });
    }
    let Shown { map, first, last } = shown_frames(
        project,
        timeline,
        clip,
        (media, video),
        request.frame,
        &untrackable,
    )?;
    // The upright analysis size, at the picture's aspect.
    let size = analysis_size(video);
    let (wf, hf) = (size[0] as f64, size[1] as f64);
    let at = request.frame as f64;
    // Where the window is at the playhead, as it is seen: its own placement, then its track.
    let own = window
        .transform
        .affine_at(at, wf / hf)
        .ok_or_else(|| untrackable("its transform collapses it"))?;
    let tracking = window.tracking.clone().unwrap_or_default();
    let shown = tracking.picture_matrix(at);
    let to_pixels = |local: [f64; 2]| {
        let [a, b, cc, d, tx, ty] = own;
        let mut uv = [
            a * local[0] + cc * local[1] + tx,
            b * local[0] + d * local[1] + ty,
        ];
        if let Some(m) = shown {
            let z = m[2][0] * uv[0] + m[2][1] * uv[1] + m[2][2];
            uv = [
                (m[0][0] * uv[0] + m[0][1] * uv[1] + m[0][2]) / z,
                (m[1][0] * uv[0] + m[1][1] * uv[1] + m[1][2]) / z,
            ];
        }
        [uv[0] * wf - 0.5, uv[1] * hf - 0.5]
    };
    let region = Region::Polygon(
        outline(&window.shape, at)
            .into_iter()
            .map(to_pixels)
            .collect(),
    );
    let mut data = tracking.data;
    if data.frame_size != size {
        if data.is_empty() && data.keys().is_empty() {
            data = untracked(window, request.frame, size)
                .ok_or_else(|| untrackable("its transform collapses it"))?;
        } else {
            return Err(refused(
                "frame_size",
                "reset tracking data made at a different frame size",
            ));
        }
    }
    let perspective = request.components.perspective;
    let tracker = match request.tracker {
        TrackerKind::Cloud => Tracker::Cloud(CloudOptions {
            perspective,
            ..CloudOptions::default()
        }),
        TrackerKind::Point | TrackerKind::Intelli => {
            // A crosshair is where its path is at the playhead, or where it was put.
            let points: Vec<[f64; 2]> = tracking
                .crosshairs
                .iter()
                .enumerate()
                .map(|(i, uv)| {
                    data.points()
                        .get(i)
                        .and_then(|path| path.get(&request.frame).copied())
                        .unwrap_or([uv[0] * wf - 0.5, uv[1] * hf - 0.5])
                })
                .collect();
            if points.is_empty() {
                return Err(refused("no_points", "the point tracker has no crosshair"));
            }
            let options = PointOptions {
                perspective,
                ..PointOptions::default()
            };
            // IntelliTrack follows the crosshairs of the point tracker where its model puts them.
            if request.tracker == TrackerKind::Intelli {
                Tracker::Intelli { points, options }
            } else {
                Tracker::Point { points, options }
            }
        }
    };
    let direction = on_source(&map, clip, request.frame, request.direction);
    Ok(Plan {
        job,
        owner,
        kind,
        target: request.grade.clone(),
        node: request.node.clone(),
        window: request.window.clone(),
        // Its camera raw is developed with the settings in force of the clip.
        media: crate::raw_frames::media_in_force(project, media, &clip.id),
        size,
        first,
        last,
        timeline: map,
        track: Job {
            tracker,
            components: request.components,
            region,
            start: request.frame,
            first,
            last,
            direction,
        },
        data,
        intelli: None,
    })
}

/// Whether a clip plays its source backward at its frame `k`: as the segment of its speed points
/// that the frame is in goes, or as the clip of one speed does. A freeze goes neither way: the
/// pictures after it come as the next segment that plays goes, or, where none does, as the last
/// one before it went.
fn backward_at(clip: &Clip, k: i64) -> bool {
    let reading = Reading::of(clip);
    let Some(course) = reading.course() else {
        return clip.reverse;
    };
    let segments = course.segments();
    let at = segments
        .partition_point(|segment| segment.from <= k)
        .saturating_sub(1);
    segments[at..]
        .iter()
        .chain(segments[..at].iter().rev())
        .find(|segment| !segment.speed.is_freeze())
        .is_some_and(|segment| segment.speed.is_backward())
}

/// The media of `clip` and its moving picture, which a track reads; or, by `untrackable`, why
/// it has none: a title or a colour, media that the project has not, or a still.
fn picture_of<'a>(
    project: &'a clavilux_model::Project,
    clip: &Clip,
    untrackable: &dyn Fn(&str) -> Fault,
) -> Result<(&'a Media, &'a VideoFacts), Fault> {
    let media = match &clip.source {
        Source::Media { media, .. } => media,
        Source::Title { .. } | Source::Color { .. } => {
            return Err(untrackable("a title or a colour has no frames to track"));
        }
        Source::Nested { .. } => {
            return Err(untrackable(
                "a clip of a track of another timeline is not tracked yet",
            ));
        }
    };
    let media = project
        .media
        .iter()
        .find(|m| &m.id == media)
        .map(|m| &**m)
        .ok_or_else(|| untrackable("its media is not in the project"))?;
    let video = media
        .facts
        .video
        .as_ref()
        .filter(|v| !v.still)
        .ok_or_else(|| untrackable("a still has no motion"))?;
    Ok((media, video))
}

/// The frames that a track of a clip goes over, as the keys of the clip count them (its source
/// frames).
struct Shown {
    /// Each frame that the clip shows, with the first frame of its timeline that shows it.
    map: BTreeMap<i64, i64>,
    /// The first of them within the media.
    first: i64,
    /// The last of them within the media.
    last: i64,
}

/// The frames that a track of `clip` of `timeline` goes over, of `picture`, its media and the
/// facts of its picture: those of the media that the clip shows, within the media. Refused
/// where `frame`, the playhead as the keys count frames, is not among them (`frame`), and, by
/// `untrackable`, where the clip shows none.
fn shown_frames(
    project: &clavilux_model::Project,
    timeline: &Timeline,
    clip: &Clip,
    picture: (&Media, &VideoFacts),
    frame: i64,
    untrackable: &dyn Fn(&str) -> Fault,
) -> Result<Shown, Fault> {
    let shown = shown_of(project, timeline, clip, picture, untrackable)?;
    let (first, last) = (shown.first, shown.last);
    if frame < first || frame > last {
        return Err(refused(
            "frame",
            &format!("frame {frame} is outside the clip, from {first} to {last}"),
        ));
    }
    Ok(shown)
}

/// The frames of `picture` that `clip` of `timeline` shows, as [`shown_frames`] has them,
/// wherever the playhead is; refused by `untrackable` where the clip shows none.
#[allow(
    clippy::many_single_char_names,
    reason = "the frames of a sum of ticks and rates"
)]
fn shown_of(
    project: &clavilux_model::Project,
    timeline: &Timeline,
    clip: &Clip,
    picture: (&Media, &VideoFacts),
    untrackable: &dyn Fn(&str) -> Fault,
) -> Result<Shown, Fault> {
    let (media, video) = picture;
    let clock = KeyClock::of(clip, project, timeline.rate);
    let mut map = BTreeMap::new();
    for t in clip.start..clip.start + clip.length.max(1) {
        map.entry(clock.at(t)).or_insert(t);
    }
    let count = {
        let d = media.facts.duration;
        let n = i128::from(d.ticks) * i128::from(video.rate.num);
        let s = i128::from(d.scale) * i128::from(video.rate.den);
        i64::try_from((n + s - 1) / s.max(1)).unwrap_or(i64::MAX)
    };
    let (Some(&lo), Some(&hi)) = (map.keys().next(), map.keys().next_back()) else {
        return Err(untrackable("the clip has no frames"));
    };
    let (first, last) = (lo.max(0), hi.min(count - 1));
    Ok(Shown { map, first, last })
}

/// `direction`, forward being forward on the timeline, as a track of `clip` goes in its source
/// from `frame`, the playhead as its keys count frames: the other way where the clip plays its
/// source backward at the frame that first shows the picture of the playhead (`map`, as
/// [`Shown`] has it).
fn on_source(map: &BTreeMap<i64, i64>, clip: &Clip, frame: i64, direction: Direction) -> Direction {
    let shown_at = map
        .range(..=frame)
        .next_back()
        .map_or(clip.start, |(_, at)| *at);
    if !backward_at(clip, shown_at - clip.start) {
        return direction;
    }
    match direction {
        Direction::Forward => Direction::Reverse,
        Direction::Reverse => Direction::Forward,
        Direction::OneForward => Direction::OneReverse,
        Direction::OneReverse => Direction::OneForward,
        Direction::ForwardAndBack => Direction::ForwardAndBack,
    }
}

/// The window's outline in its local coordinates at `at`, for the tracker to look within.
#[allow(clippy::many_single_char_names, reason = "the points of a cubic")]
fn outline(shape: &WindowShape, at: f64) -> Vec<[f64; 2]> {
    let value = |p: &Param, b: Bounds| p.value_at(at).clamp(b.low, b.high);
    let point = |p: &WindowPoint| {
        [
            value(&p.x, bounds::COORDINATE),
            value(&p.y, bounds::COORDINATE),
        ]
    };
    match shape {
        WindowShape::Circular { .. } => (0..48)
            .map(|i| {
                let a = f64::from(i) * std::f64::consts::TAU / 48.0;
                [DEFAULT_EXTENT * a.cos(), DEFAULT_EXTENT * a.sin()]
            })
            .collect(),
        // The white side of the boundary, as far as any picture goes.
        WindowShape::Gradient { .. } => vec![[-8.0, -8.0], [8.0, -8.0], [8.0, 0.0], [-8.0, 0.0]],
        WindowShape::Linear { points, .. } => points.iter().map(point).collect(),
        WindowShape::Polygon { points, .. } => points.iter().map(point).collect(),
        WindowShape::Curve { points, .. } => {
            let mut out = Vec::new();
            for (i, a) in points.iter().enumerate() {
                let b = &points[(i + 1) % points.len()];
                let p0 = point(&a.position);
                let p3 = point(&b.position);
                let (o, n) = (point(&a.out), point(&b.into));
                let p1 = [p0[0] + o[0], p0[1] + o[1]];
                let p2 = [p3[0] + n[0], p3[1] + n[1]];
                for k in 0..8 {
                    let t = f64::from(k) / 8.0;
                    let u = 1.0 - t;
                    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                    out.push([
                        w[0] * p0[0] + w[1] * p1[0] + w[2] * p2[0] + w[3] * p3[0],
                        w[0] * p0[1] + w[1] * p1[1] + w[2] * p2[1] + w[3] * p3[1],
                    ]);
                }
            }
            out
        }
    }
}

/// What the frames of a media file are read with: libav (of the media, or of its proxy), or,
/// of camera raw, the source that reads its file ([`crate::raw_frames`]), at the whole size,
/// with the settings in force that the plan's copy of the media holds as its own.
enum Reader {
    Libav(Box<VideoDecoder>, Converter),
    Raw(crate::raw_frames::RawFrames),
}

/// Frames of a media file as the tracker reads them: luma of the upright picture, at the
/// analysis size, at a fixed scale (no frame is normalized on its own).
struct Frames {
    reader: Reader,
    /// The size decoded at, before it is turned upright.
    decoded: (u32, u32),
    rotation: i16,
    first: i64,
    cache: VecDeque<(i64, Luma)>,
}

impl Frames {
    fn open(media: &Media, size: [usize; 2], first: i64) -> Result<Self, Fault> {
        let video = media.facts.video.as_ref().expect("a picture, checked");
        let open = |path: &Path, is_proxy: bool| {
            if is_proxy {
                VideoDecoder::open_at_rate(path, Hardware::Off, video.rate)
            } else {
                VideoDecoder::open(path, Hardware::Off)
            }
        };
        let unread =
            |error: MediaError| super::cannot_read(&media.path, error.reason(), &error.to_string());
        // A proxy of camera raw is read only where it was developed with the settings in force,
        // which the media holds as its own here.
        let proxied = proxy::usable(media)
            .filter(|_| proxy::current(None, media))
            .and_then(|p| open(Path::new(&p.path), true).ok());
        let reader = if let Some(decoder) = proxied {
            Reader::Libav(Box::new(decoder), Converter::new())
        } else if let Some(raw) =
            crate::raw_frames::RawFrames::of_media(None, media, "", None, false)
        {
            Reader::Raw(raw.map_err(unread)?)
        } else {
            let decoder = open(Path::new(&media.path), false).map_err(unread)?;
            Reader::Libav(Box::new(decoder), Converter::new())
        };
        #[allow(clippy::cast_possible_truncation, reason = "within 16384")]
        let (w, h) = (size[0] as u32, size[1] as u32);
        Ok(Self {
            reader,
            decoded: if video.rotation % 180 != 0 {
                (h, w)
            } else {
                (w, h)
            },
            rotation: video.rotation,
            first,
            cache: VecDeque::new(),
        })
    }

    fn decode(&mut self, frame: i64) -> Option<Luma> {
        let (width, height) = self.decoded;
        let rgba = match &mut self.reader {
            Reader::Libav(decoder, converter) => {
                let picture = match decoder.decoded_at(frame) {
                    Ok(picture) => picture,
                    Err(MediaError::OutOfRange {
                        last: Some(last), ..
                    }) if last >= 0 && frame > last => decoder.decoded_at(last).ok()?,
                    Err(_) => return None,
                };
                converter.rgba_scaled(&picture, width, height).ok()?
            }
            Reader::Raw(frames) => frames.rgba(frame, width, height).ok()?,
        };
        let (w, h) = (rgba.width as usize, rgba.height as usize);
        let luma: Vec<f32> = rgba
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                (0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]))
                    / 255.0
            })
            .collect();
        let (width, height, data) = match self.rotation {
            90 | 180 | 270 => {
                let (uw, uh) = if self.rotation == 180 { (w, h) } else { (h, w) };
                let mut out = vec![0.0; w * h];
                for y in 0..h {
                    for x in 0..w {
                        let (dx, dy) = match self.rotation {
                            90 => (h - 1 - y, x),
                            180 => (w - 1 - x, h - 1 - y),
                            _ => (y, w - 1 - x),
                        };
                        out[dy * uw + dx] = luma[y * w + x];
                    }
                }
                (uw, uh, out)
            }
            _ => (w, h, luma),
        };
        Luma::new(width, height, data).ok()
    }

    /// The frame `frame`; going backward, the frames before it are decoded with it.
    fn get(&mut self, frame: i64) -> Option<Luma> {
        if let Some((_, luma)) = self.cache.iter().find(|(f, _)| *f == frame) {
            return Some(luma.clone());
        }
        let backward = self.cache.front().is_some_and(|(f, _)| *f == frame + 1);
        if !backward {
            let luma = self.decode(frame)?;
            self.cache.clear();
            self.cache.push_back((frame, luma.clone()));
            return Some(luma);
        }
        self.cache.clear();
        let from = (frame - REVERSE_BLOCK + 1).max(self.first);
        for f in from..=frame {
            let luma = self.decode(f)?;
            self.cache.push_back((f, luma));
        }
        self.cache.back().map(|(_, l)| l.clone())
    }
}

impl State {
    fn track_tell(&self, owner: u64, method: &str, value: &Value) {
        for (&id, peer) in &self.peers {
            if id != owner && peer.kind != Kind::Desktop {
                continue;
            }
            let mut told = value.clone();
            if id != owner {
                told["external"] = json!(true);
            }
            if peer
                .queue
                .push(rpc::notification_line(method, &told))
                .is_err()
            {
                let _ = peer.stop.send(true);
            }
        }
    }

    /// Write `data` into the tracked window as the next change of the track's gesture. Gives the
    /// revision and the size of the operation as it is sent.
    fn track_commit(
        &mut self,
        plan: &Plan,
        gesture: &mut OwnedGesture,
        data: &TrackData,
    ) -> Result<(u64, usize), Fault> {
        self.track_write(plan.owner, plan.kind, gesture, |project| {
            set_tracking(
                project,
                &plan.target,
                &plan.node,
                &plan.window,
                |window, _| {
                    tracking_of(window).data = data.clone();
                    Ok(())
                },
            )
        })
    }

    /// Apply the operation that `work` makes of the project as it is, as the next change of
    /// `gesture`, the gesture of a track of the connection `owner` of `kind`. Gives the revision
    /// and the size of the operation as it is sent.
    fn track_write(
        &mut self,
        owner: u64,
        kind: Kind,
        gesture: &mut OwnedGesture,
        work: impl FnOnce(&clavilux_model::Project) -> Result<Value, Fault>,
    ) -> Result<(u64, usize), Fault> {
        let now = Instant::now();
        // Only a gesture that is still the track's own is kept from going idle by its write (a
        // frame may take long to decode); a refused write refreshes no one's.
        self.check_owned_gesture(owner, gesture)?;
        if gesture.matches_open(self.history.gesture()) {
            self.gesture_last = Some(now);
        }
        let result = self
            .apply_worked_out_locked(kind, None, Some((owner, gesture)), now, |project| {
                Ok(vec![work(project)?])
            })
            .map_err(|error| match error {
                super::WorkedOutError::Input(fault) | super::WorkedOutError::Apply(fault) => fault,
            })?;
        if self.tell_at.is_some_and(|due| due <= Instant::now()) {
            self.flush();
        }
        Ok((result.revision, result.done.get().len()))
    }

    /// End the track's gesture, as a drag's ends: its own if it is still current, or, where
    /// the project was changed under it, the history's gesture if it is still the track's.
    fn track_finish(&mut self, owner: u64, gesture: OwnedGesture) {
        if self.check_owned_gesture(owner, &gesture).is_ok() {
            let _ = self.finish_owned_gesture(owner, gesture);
        } else if gesture.matches_open(self.history.gesture()) {
            self.finish_gesture();
        }
    }

    /// End the track `job` of the connection `owner`: its gesture ended
    /// ([`State::track_finish`]), the engine left free for another track, and `track.state`
    /// told it, `state`.
    fn track_end(&mut self, owner: u64, job: &str, gesture: OwnedGesture, state: &Value) {
        self.track_finish(owner, gesture);
        if self.tracks.running.as_ref().is_some_and(|r| r.job == job) {
            self.tracks.running = None;
        }
        self.track_tell(owner, "track.state", state);
    }
}

/// The phase a track ended in, and why.
fn ended(phase: &str, reason: Option<&str>, report: &Value) -> Value {
    let mut out = report.clone();
    out["phase"] = json!(phase);
    out["reason"] = json!(reason);
    out
}

/// Why a write of a track was refused, which ends it: the reason of the refusal, or
/// `project_changed` where it gives none.
fn reason_of(fault: &Fault) -> String {
    fault
        .data
        .as_ref()
        .and_then(|d| d["reason"].as_str())
        .unwrap_or("project_changed")
        .to_owned()
}

/// `track.state` of a track that told `report` as it ended: stopped for `stopped_by` (a write
/// refused, the connection gone) or by Stop (`user_stop`); failed for `error`, which media
/// that could not be opened (`unreadable`, its message) makes `cannot_read`; and done.
fn end_of(
    error: Option<&TrackError>,
    stopped_by: Option<&str>,
    user_stop: bool,
    unreadable: Option<&str>,
    report: &Value,
) -> Value {
    match (error, stopped_by) {
        (_, Some(reason)) => ended("stopped", Some(reason), report),
        (None, None) if user_stop => ended("stopped", Some("stop"), report),
        (None, None) => ended("done", None, report),
        (Some(TrackError::MissingFrame(_)), None) if user_stop => {
            ended("stopped", Some("stop"), report)
        }
        (Some(error), None) => {
            let reason = match error {
                TrackError::NoFeatures | TrackError::EmptyRegion => "no_features",
                TrackError::NoPoints => "no_points",
                TrackError::MissingFrame(_) => "missing_frame",
                _ => "failed",
            };
            let reason = if unreadable.is_some() {
                "cannot_read"
            } else {
                reason
            };
            let mut v = ended("failed", Some(reason), report);
            v["message"] = json!(unreadable.map_or_else(|| error.to_string(), str::to_owned));
            v
        }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one track from its frames to its end"
)]
fn run(state: &Arc<Mutex<State>>, plan: &Plan, mut gesture: OwnedGesture, stop: &Arc<AtomicBool>) {
    // IntelliTrack's model and the pictures that it is given, made here, on the track's thread;
    // a track that cannot have them ends at once, having written nothing.
    let mut sight = match intelli::sight_of(plan.intelli.as_ref(), &plan.media, plan.size) {
        Ok(sight) => sight,
        Err(blind) => {
            let mut locked = state.blocking_lock();
            let report = json!({"job":plan.job,"frames":0,"lost":0,"frame":plan.track.start,
                "revision":locked.history.revision(),"tracked":plan.data.tracked_range()});
            let told = intelli::blind_end(&blind, &report);
            locked.track_end(plan.owner, &plan.job, gesture, &told);
            return;
        }
    };
    let opened = Frames::open(&plan.media, plan.size, plan.first);
    let unreadable = opened.as_ref().err().map(|fault| fault.message.clone());
    let mut frames = opened.ok();
    let total = match plan.track.direction {
        Direction::Forward => plan.last - plan.track.start,
        Direction::Reverse => plan.track.start - plan.first,
        Direction::ForwardAndBack => plan.last - plan.first,
        Direction::OneForward | Direction::OneReverse => 1,
    }
    .max(0);
    let mut data = plan.data.clone();
    let mut done = 0_i64;
    let mut written = None::<u64>;
    let mut stopped_by: Option<String> = None;
    let mut last_commit = Instant::now();
    let mut interval = COMMIT_EVERY;
    let mut reached = plan.track.start;
    let mut lost = 0_usize;
    let tell = |state: &mut State,
                gesture: &mut OwnedGesture,
                data: &TrackData,
                reached: i64,
                done: i64,
                lost: usize|
     -> Result<(u64, usize), Fault> {
        let (revision, bytes) = state.track_commit(plan, gesture, data)?;
        let timeline = plan
            .timeline
            .range(..=reached)
            .next_back()
            .or_else(|| plan.timeline.range(reached..).next())
            .map(|(_, &t)| t);
        state.track_tell(
            plan.owner,
            "track.progress",
            &json!({"job":plan.job,"frame":reached,"timeline_frame":timeline,"done":done,
                "total":total,"lost":lost,"revision":revision, "track_kind":"window", "grade":plan.target, "node":plan.node, "window":plan.window}),
        );
        Ok((revision, bytes))
    };
    let outcome = match frames.as_mut() {
        None => Err(TrackError::MissingFrame(plan.track.start)),
        Some(frames) => {
            let mut read = |f: i64| {
                if stop.load(Ordering::Relaxed) {
                    return None;
                }
                frames.get(f)
            };
            let mut watch = |frame: i64, step: &Step, now: &TrackData| {
                done += 1;
                reached = frame;
                if step.lost {
                    lost += 1;
                }
                if last_commit.elapsed() < interval {
                    return;
                }
                last_commit = Instant::now();
                let mut locked = state.blocking_lock();
                let held = Instant::now();
                let gone = !locked.peers.contains_key(&plan.owner);
                let result = if gone {
                    Err(refused(
                        "disconnected",
                        "the connection that asked has gone",
                    ))
                } else {
                    tell(&mut locked, &mut gesture, now, frame, done, lost)
                };
                match result {
                    Ok((revision, bytes)) => {
                        written = Some(revision);
                        interval = commit_interval(bytes, held.elapsed());
                    }
                    Err(fault) => {
                        stopped_by = Some(reason_of(&fault));
                        stop.store(true, Ordering::Relaxed);
                    }
                }
            };
            if let Some(sight) = sight.as_mut() {
                // Each frame's picture read and the model asked where the crosshairs are; a model
                // that fails stops the track.
                let mut coarse = |frame: i64, points: &[[f64; 2]]| sight.asked(frame, points, stop);
                clavilux_track::run_intelli(
                    &plan.track,
                    &mut data,
                    &mut read,
                    &mut coarse,
                    stop,
                    &mut watch,
                )
            } else {
                clavilux_track::run_watching(&plan.track, &mut data, &mut read, stop, &mut watch)
            }
        }
    };
    let mut locked = state.blocking_lock();
    // The rest of the track, unless the project was changed under it or nothing was tracked.
    if stopped_by.is_none() && done > 0 && data != plan.data {
        match tell(&mut locked, &mut gesture, &data, reached, done, lost) {
            Ok((revision, _)) => written = Some(revision),
            Err(fault) => stopped_by = Some(reason_of(&fault)),
        }
    }
    let user_stop = stop.load(Ordering::Relaxed) && stopped_by.is_none();
    let mut report = json!({"job":plan.job,"frames":done,"lost":lost,"frame":reached,
        "revision":written.unwrap_or(locked.history.revision()),"tracked":data.tracked_range()});
    // Of IntelliTrack, the model that ran, and the end that its failure makes.
    let by_model = sight
        .as_ref()
        .and_then(|sight| sight.ended(&mut report, stopped_by.as_deref()));
    let state_value = by_model.unwrap_or_else(|| {
        end_of(
            outcome.as_ref().err(),
            stopped_by.as_deref(),
            user_stop,
            unreadable.as_deref(),
            &report,
        )
    });
    locked.track_end(plan.owner, &plan.job, gesture, &state_value);
}

#[allow(
    clippy::too_many_lines,
    reason = "four RPC routes with their State lock boundaries"
)]
pub(super) async fn call(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let result = match method {
        "track.start" => {
            let request: Request = rpc::params(method, START_TAKES, params)?;
            let (revision, asked) = request.asked()?;
            // IntelliTrack's model runs with the video parts of the engine, made within its
            // runtime, before the state is taken, as the jobs' parts are.
            let video = asked.asks_intelli().then(|| engine.video_parts());
            let mut state = engine.state.lock().await;
            if state.tracks.running.is_some() {
                return Err(refused("busy", "a track is going on").into());
            }
            if revision != state.history.revision() {
                return Err(super::stale_revision(revision, state.history.revision()).into());
            }
            state.tracks.next += 1;
            let job = format!("track-{}", state.tracks.next);
            let project = state.history.project();
            let (answer, launch) = match asked {
                Asked::Window(request) => {
                    let mut plan = plan(project, &request, connection.id, kind, job.clone())?;
                    plan.intelli = video.map(|parts| intelli::Aid {
                        parts,
                        project: state.history.snapshot(),
                    });
                    let answer = json!({"job":job,"first":plan.first,"last":plan.last,
                        "frame_size":plan.size,"direction":plan.track.direction});
                    (answer, Launch::Window(Box::new(plan)))
                }
                Asked::Fusion(request) => {
                    let mut plan =
                        fusion::plan(project, &request, connection.id, kind, job.clone())?;
                    plan.intelli = video.map(|parts| intelli::Aid {
                        parts,
                        project: state.history.snapshot(),
                    });
                    let answer = json!({"job":job,"first":plan.first,"last":plan.last,
                        "frame_size":plan.size,"direction":plan.direction,
                        "trackers":plan.followed});
                    (answer, Launch::Fusion(Box::new(plan)))
                }
                Asked::Planar(request) => {
                    let plan = planar::plan(project, &request, connection.id, kind, job.clone())?;
                    (planar::answer(&plan), Launch::Planar(Box::new(plan)))
                }
            };
            let gesture = state.begin_owned_gesture(connection.id, revision)?;
            let stop = Arc::new(AtomicBool::new(false));
            state.tracks.running = Some(Running {
                job: job.clone(),
                owner: connection.id,
                stop: Arc::clone(&stop),
            });
            drop(state);
            let shared = Arc::clone(&engine.state);
            spawn_guarded(shared, job, gesture, move |state, gesture| match launch {
                Launch::Window(plan) => run(state, &plan, gesture, &stop),
                Launch::Fusion(plan) => fusion::run(state, &plan, gesture, &stop),
                Launch::Planar(plan) => planar::run(state, &plan, gesture, &stop),
            });
            answer
        }
        "track.stabilize" => {
            let request: stabilize::Request = rpc::params(method, stabilize::TAKES, params)?;
            let mut state = engine.state.lock().await;
            if state.tracks.running.is_some() {
                return Err(refused("busy", "a track is going on").into());
            }
            if request.revision != state.history.revision() {
                let actual = state.history.revision();
                return Err(super::stale_revision(request.revision, actual).into());
            }
            state.tracks.next += 1;
            let job = format!("track-{}", state.tracks.next);
            let project = state.history.project();
            let plan = stabilize::plan(project, &request, connection.id, kind, job.clone())?;
            let answer = stabilize::answer(&plan);
            let gesture = state.begin_owned_gesture(connection.id, request.revision)?;
            let stop = Arc::new(AtomicBool::new(false));
            state.tracks.running = Some(Running {
                job: job.clone(),
                owner: connection.id,
                stop: Arc::clone(&stop),
            });
            drop(state);
            let shared = Arc::clone(&engine.state);
            spawn_guarded(shared, job, gesture, move |state, gesture| {
                stabilize::run(state, &plan, gesture, &stop);
            });
            answer
        }
        "track.stop" => {
            let request: Stop = rpc::params(method, "{job}", params)?;
            let state = engine.state.lock().await;
            let running = state
                .tracks
                .running
                .as_ref()
                .filter(|r| {
                    r.job == request.job && (r.owner == connection.id || kind == Kind::Desktop)
                })
                .ok_or_else(|| refused("job", "no such track is going on"))?;
            running.stop.store(true, Ordering::Relaxed);
            json!({})
        }
        "track.edit" => {
            let request: EditRequest = rpc::params(
                method,
                "{grade,node,window,revision?,edit:{kind,...}}",
                params,
            )?;
            let mut state = engine.state.lock().await;
            let applied = state.apply_worked_out_locked(
                kind,
                request.revision,
                None,
                Instant::now(),
                |project| Ok(vec![edit(project, &request)?]),
            );
            let result = match applied {
                Ok(result) => result,
                Err(super::WorkedOutError::Input(fault) | super::WorkedOutError::Apply(fault)) => {
                    return Err(fault.into());
                }
            };
            let line = rpc::result_line(id, &json!({"revision":result.revision}));
            return Ok(engine.finish(state, connection, line));
        }
        _ => unreachable!("track routes"),
    };
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

fn spawn_guarded(
    state: Arc<Mutex<State>>,
    job: String,
    gesture: OwnedGesture,
    task: impl FnOnce(&Arc<Mutex<State>>, OwnedGesture) + Send + 'static,
) {
    tokio::task::spawn_blocking(move || {
        let owner = gesture.owner;
        let key = gesture.key.clone();
        let base = gesture.base;
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task(&state, gesture))).is_err()
        {
            let mut state = state.blocking_lock();
            if state
                .tracks
                .running
                .as_ref()
                .is_some_and(|running| running.job == job)
            {
                state.tracks.running = None;
                if state
                    .history
                    .gesture()
                    .is_some_and(|(active, opened)| active == key && opened >= base)
                {
                    state.finish_gesture();
                }
                state.track_tell(
                    owner,
                    "track.state",
                    &json!({
                        "job": job, "phase": "failed", "reason": "failed",
                        "frames": 0, "lost": 0, "frame": 0, "revision": state.history.revision(),
                        "message": "tracking ended unexpectedly"
                    }),
                );
            }
        }
    });
}

fn components(which: Option<&Vec<Component>>) -> Vec<Component> {
    which.map_or_else(|| Component::ALL.to_vec(), Clone::clone)
}

fn edit(project: &clavilux_model::Project, request: &EditRequest) -> Result<Value, Fault> {
    let analysis = analysis_of(project, &request.grade);
    set_tracking(
        project,
        &request.grade,
        &request.node,
        &request.window,
        |window, windows| {
            let shaped = window.clone();
            if let Edit::AddKey { frame } = &request.edit {
                key_points(window, *frame);
            }
            if let Edit::DeleteKey { frame } = &request.edit {
                unkey_points(window, *frame);
            }
            let tracking = tracking_of(window);
            let data = &mut tracking.data;
            match &request.edit {
                Edit::Clear {
                    from,
                    to,
                    components: which,
                } => data.clear_range(*from, *to, &components(which.as_ref())),
                Edit::Interpolate {
                    from,
                    to,
                    components: which,
                } => data.interpolate_range(*from, *to, &components(which.as_ref())),
                Edit::Reset => data.reset(),
                Edit::Mode { mode } => tracking.mode = *mode,
                Edit::AddKey { frame } => {
                    if data.frame_size.contains(&0) {
                        // Keyed without a track (p. 3250), on the frames a track would have.
                        *data = analysis
                            .and_then(|size| untracked(&shaped, *frame, size))
                            .ok_or_else(|| {
                                refused(
                                    "untracked",
                                    "only a window of a clip of moving pictures is keyed here",
                                )
                            })?;
                    }
                    let here = data.key_at(*frame);
                    data.set_key(*frame, here);
                }
                Edit::DeleteKey { frame } => {
                    data.delete_key(*frame);
                }
                Edit::Crosshairs { points } => {
                    data.remap_points(&tracking.crosshairs, points);
                    tracking.crosshairs.clone_from(points);
                }
                Edit::Paste { from } => {
                    let source = windows
                        .iter()
                        .find(|w| &w.id == from)
                        .and_then(|w| w.tracking.as_ref())
                        .filter(|t| !t.data.is_empty())
                        .ok_or_else(|| refused("nothing_to_paste", "that window has no track"))?;
                    if data.frame_size.contains(&0) {
                        // A window never tracked takes the source's frames and its own centre.
                        let frame = source.data.tracked_range().map_or(0, |(first, _)| first);
                        *data =
                            untracked(&shaped, frame, source.data.frame_size).ok_or_else(|| {
                                refused("untracked", "the target window has no centre")
                            })?;
                    }
                    data.paste(&source.data);
                }
            }
            Ok(())
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clavilux_model::grade::{Link, Node};
    use clavilux_model::History;

    fn project(window: Window) -> clavilux_model::Project {
        let mut project = clavilux_model::Project::sample();
        let mut node = Node::corrector("n1");
        let NodeKind::Corrector(c) = &mut node.kind else {
            unreachable!()
        };
        c.windows = vec![window];
        let grade = &mut project.timelines[0].tracks[0].clips[0].grade;
        grade.nodes.push(node);
        grade.links = vec![Link::rgb("source", "n1"), Link::rgb("n1", "output")];
        project
    }

    fn clip() -> Target {
        Target::Clip {
            timeline: "t1".into(),
            clip: "c1".into(),
        }
    }

    /// The window `w1` as `edit` writes it, or why it is refused.
    fn edited(project: &clavilux_model::Project, edit: &Value) -> Result<Window, Fault> {
        let request: EditRequest =
            serde_json::from_value(json!({"grade":clip(),"node":"n1","window":"w1","edit":edit}))
                .unwrap();
        let op = super::edit(project, &request)?;
        Ok(serde_json::from_value(op["params"]["windows"][0].clone()).unwrap())
    }

    fn reason(fault: &Fault) -> &str {
        fault.data.as_ref().unwrap()["reason"].as_str().unwrap()
    }

    /// Add Keyframe needs no track (p. 3250): a window never tracked is set up on the frames a
    /// track of its clip would have, anchored at its centre there, and keyed with its points;
    /// Delete Keyframe takes the keyframe and the points' keys away again.
    #[test]
    fn add_keyframe_keys_a_window_never_tracked_and_delete_keyframe_unkeys_it() {
        let mut window = Window::new("w1", WindowShape::polygon());
        window.transform.pan = 40.0.into();
        let mut project = project(window.clone());
        let keyed = edited(&project, &json!({"kind":"add_key","frame":12})).unwrap();
        let data = &keyed.tracking.as_ref().unwrap().data;
        assert_eq!(data.frame_size, [1280, 720]);
        assert_eq!(
            data.anchor,
            untracked(&window, 12, [1280, 720]).unwrap().anchor
        );
        assert_eq!(data.keys().keys().copied().collect::<Vec<_>>(), vec![12]);
        let WindowShape::Polygon { points, .. } = &keyed.shape else {
            panic!("a polygon")
        };
        assert!(points
            .iter()
            .all(|p| matches!(&p.x, Param::Keys(k) if k.len() == 1 && k[0].frame == 12)));
        let NodeKind::Corrector(c) =
            &mut project.timelines[0].tracks[0].clips[0].grade.nodes[0].kind
        else {
            unreachable!()
        };
        c.windows = vec![keyed];
        let unkeyed = edited(&project, &json!({"kind":"delete_key","frame":12})).unwrap();
        assert_eq!(unkeyed.shape, window.shape);
        assert!(unkeyed.tracking.unwrap().data.keys().is_empty());
        // A still has no frames to be tracked on.
        project.media[0].facts.video.as_mut().unwrap().still = true;
        let NodeKind::Corrector(c) =
            &mut project.timelines[0].tracks[0].clips[0].grade.nodes[0].kind
        else {
            unreachable!()
        };
        c.windows = vec![window];
        let fault = edited(&project, &json!({"kind":"add_key","frame":12})).unwrap_err();
        assert_eq!(reason(&fault), "untracked");
    }

    #[test]
    fn a_window_of_the_grade_of_a_photo_or_of_an_adjustment_layer_of_one_is_untrackable() {
        let project = project(Window::new("w1", WindowShape::circular()));
        for grade in [
            json!({"level": "photo", "photo": "p1"}),
            json!({"level": "layer", "photo": "p1", "layer": "y5"}),
        ] {
            let request: EditRequest = serde_json::from_value(
                json!({"grade": grade, "node": "n1", "window": "w1", "edit": {"kind": "reset"}}),
            )
            .unwrap();
            let fault = super::edit(&project, &request).unwrap_err();
            assert_eq!(reason(&fault), "untrackable", "{grade}");
        }
    }

    fn start(window: &str) -> Start {
        serde_json::from_value(json!({"grade":clip(),"node":"n1","window":window,
            "frame":12,"direction":"forward"}))
        .unwrap()
    }

    /// Track data of `frames` frames, every curve and the confidence at each.
    #[allow(clippy::cast_precision_loss)]
    fn long(frames: i64) -> TrackData {
        let mut data = TrackData::new([639.5, 359.5], [1280, 720]);
        for f in 0..frames {
            let t = f as f64;
            let motion = clavilux_track::Motion {
                pan: (t / 37.0).sin() * 41.3,
                tilt: (t / 53.0).cos() * 17.9,
                zoom: 1.0 + (t / 91.0).sin() * 0.031,
                rotate: (t / 71.0).sin() * 0.0123,
                ..clavilux_track::Motion::IDENTITY
            };
            data.set_sample(f, motion, 0.97);
        }
        data
    }

    /// The writes of a track are as often as `COMMIT_EVERY` while its data is small, and further
    /// apart as it grows, never more than `COMMIT_MOST` apart: what every client is sent each
    /// time grows with the track.
    #[test]
    fn a_long_track_is_written_less_often() {
        let zero = std::time::Duration::ZERO;
        assert_eq!(commit_interval(0, zero), COMMIT_EVERY);
        assert_eq!(commit_interval(50_000, zero), COMMIT_EVERY);
        let bytes = |frames| {
            serde_json::to_string(&json!({"windows":[{"tracking":{"data":long(frames)}}]}))
                .unwrap()
                .len()
        };
        let (short, long, longest) = (bytes(300), bytes(10_000), bytes(20_000));
        assert_eq!(commit_interval(short, zero), COMMIT_EVERY);
        let ten_thousand = commit_interval(long, zero);
        assert!(
            ten_thousand > COMMIT_EVERY * 5 && ten_thousand < COMMIT_MOST,
            "{ten_thousand:?}"
        );
        assert_eq!(commit_interval(longest, zero), COMMIT_MOST);
        assert_eq!(commit_interval(usize::MAX, zero), COMMIT_MOST);
        assert!(commit_interval(long, zero) <= commit_interval(long + 1, zero));
        // A write that held the engine long waits five times as long, within the most.
        let took = std::time::Duration::from_millis(100);
        assert_eq!(commit_interval(short, took), took * 5);
        assert_eq!(commit_interval(short, COMMIT_MOST), COMMIT_MOST);
    }

    /// A write of a track that is no longer the project's (another change came first) refreshes
    /// no gesture: the one going on stays as idle as it was.
    #[test]
    fn a_refused_write_of_a_track_keeps_the_idle_time_of_the_gesture_going_on() {
        let mut state = crate::session::tests::state();
        state.history = History::new(project(Window::new("w1", WindowShape::circular())));
        let plan = plan(
            state.history.project(),
            &start("w1"),
            7,
            Kind::Desktop,
            "track-1".into(),
        )
        .unwrap();
        let mut gesture = state.begin_owned_gesture(7, 0).unwrap();
        // Another connection's gesture changes the project first, and is left idle.
        let idle = Instant::now()
            .checked_sub(crate::session::GESTURE_IDLE / 2)
            .unwrap();
        let mut other = state.begin_owned_gesture(8, 0).unwrap();
        state
            .apply_worked_out_locked(Kind::Desktop, None, Some((8, &mut other)), idle, |_| {
                Ok(vec![
                    json!({"op":"set_track","timeline":"t1","id":"V1","name":"x"}),
                ])
            })
            .unwrap();
        assert_eq!(state.gesture_last, Some(idle));
        let fault = state
            .track_commit(&plan, &mut gesture, &long(3))
            .unwrap_err();
        assert_eq!(fault.data.unwrap()["reason"], "stale_revision");
        assert_eq!(state.gesture_last, Some(idle));
        // Its own write refreshes its own gesture.
        let mut gesture = state
            .begin_owned_gesture(7, state.history.revision())
            .unwrap();
        let (_, bytes) = state.track_commit(&plan, &mut gesture, &long(3)).unwrap();
        assert!(bytes > 0);
        assert!(state.gesture_last.is_some_and(|last| last > idle));
    }

    /// Forward is forward on the timeline: a track goes backward in the source where the clip
    /// plays it backward at the frame that first shows the picture of the playhead, picture 12,
    /// which a clip with speed points does segment by segment.
    #[test]
    fn a_track_goes_the_way_that_the_clip_plays_where_it_shows_the_picture() {
        use clavilux_model::retime::{Retime, SignedSpeed, SpeedPoint};
        let direction = |length: i64, points: &[(i64, i64)]| {
            let mut project = project(Window::new("w1", WindowShape::circular()));
            let clip = &mut project.timelines[0].tracks[0].clips[0];
            clip.length = length;
            clip.set_mapping(Some(Retime {
                points: points
                    .iter()
                    .map(|&(frame, num)| SpeedPoint {
                        frame,
                        speed: SignedSpeed { num, den: 1 },
                    })
                    .collect(),
            }));
            plan(&project, &start("w1"), 7, Kind::Desktop, "track-1".into())
                .unwrap()
                .track
                .direction
        };
        // A clip of one speed, forward and backward.
        assert_eq!(direction(100, &[(0, 1)]), Direction::Forward);
        assert_eq!(direction(100, &[(0, -1)]), Direction::Reverse);
        // Up 50 frames and down again, picture 12 is first shown on the way up; down 50 and up
        // again, on the way down.
        assert_eq!(direction(100, &[(0, 1), (50, -1)]), Direction::Forward);
        assert_eq!(direction(100, &[(0, -1), (50, 1)]), Direction::Reverse);
        // Picture 12 held from frame 12: what follows it is the way back, or nothing, and then
        // the way that led to it.
        assert_eq!(
            direction(42, &[(0, 1), (12, 0), (30, -1)]),
            Direction::Reverse
        );
        assert_eq!(direction(42, &[(0, 1), (12, 0)]), Direction::Forward);
    }

    /// `IntelliTrack` follows the crosshairs of the point tracker (p. 3234) where its model puts
    /// them: a window tracked by it is planned as one that the point tracker tracks, from the
    /// same crosshairs with the same settings, and refused as that is where it has none.
    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "the middles of pixels, which floats hold whole"
    )]
    fn a_window_tracked_by_intellitrack_is_planned_with_the_crosshairs_of_the_point_tracker() {
        let mut window = Window::new("w1", WindowShape::circular());
        window.tracking = Some(WindowTracking {
            crosshairs: vec![[0.25, 0.5]],
            ..WindowTracking::default()
        });
        let project = project(window);
        let asked = |tracker: &str| -> Start {
            serde_json::from_value(json!({"grade":clip(),"node":"n1","window":"w1",
                "frame":12,"direction":"forward","tracker":tracker}))
            .unwrap()
        };
        let planned = |project: &clavilux_model::Project, tracker: &str| {
            plan(project, &asked(tracker), 7, Kind::Desktop, "track-1".into())
        };
        let intelli = planned(&project, "intelli").unwrap();
        let Tracker::Intelli { points, options } = &intelli.track.tracker else {
            panic!("a track of IntelliTrack")
        };
        // The crosshair at a quarter across and half down frames of 1280 × 720.
        assert_eq!(points, &[[319.5, 359.5]]);
        let point = planned(&project, "point").unwrap();
        let Tracker::Point {
            points: crosshairs,
            options: settings,
        } = &point.track.tracker
        else {
            panic!("a track of the point tracker")
        };
        assert_eq!((points, options), (crosshairs, settings));
        // The parts of the engine that its model runs with are given as the track is asked.
        assert!(intelli.intelli.is_none());
        // Without a crosshair, it is refused as the point tracker is.
        let bare = self::project(Window::new("w1", WindowShape::circular()));
        let fault = planned(&bare, "intelli").err().unwrap();
        assert_eq!(reason(&fault), "no_points");
    }

    /// `tracker: "intelli"` asks for `IntelliTrack`, whose model runs with the video parts of the
    /// engine; no other tracker does, and one that the engine does not know is refused.
    #[test]
    fn intellitrack_is_asked_for_a_window_by_its_tracker() {
        let request = |tracker: Option<&str>| {
            let mut asked = json!({"grade":clip(),"node":"n1","window":"w1","revision":3,
                "frame":12,"direction":"forward"});
            if let Some(tracker) = tracker {
                asked["tracker"] = json!(tracker);
            }
            serde_json::from_value::<Request>(asked)
        };
        let asks = |tracker: Option<&str>| request(tracker).unwrap().asked().unwrap().1;
        assert!(asks(Some("intelli")).asks_intelli());
        for other in [None, Some("cloud"), Some("point")] {
            assert!(!asks(other).asks_intelli(), "{other:?}");
        }
        assert!(request(Some("magic")).is_err());
    }

    /// The cost of writing a track of 10 000 frames into its window, as a track does: the
    /// operation's size and the time the engine is held for it (no saver and no transport here).
    #[test]
    #[ignore = "a measurement: cargo test --bin clavilux-engine -- --ignored --nocapture write_of_a_long_track"]
    fn the_cost_of_a_write_of_a_long_track() {
        let mut state = crate::session::tests::state();
        state.history = History::new(project(Window::new("w1", WindowShape::circular())));
        let plan = plan(
            state.history.project(),
            &start("w1"),
            7,
            Kind::Desktop,
            "track-1".into(),
        )
        .unwrap();
        let mut gesture = state.begin_owned_gesture(7, 0).unwrap();
        let data = long(10_000);
        let serialized = std::time::Instant::now();
        let text = serde_json::to_string(&data).unwrap();
        let serialized = serialized.elapsed();
        let parsed = std::time::Instant::now();
        let _: TrackData = serde_json::from_str(&text).unwrap();
        let parsed = parsed.elapsed();
        let mut times = Vec::new();
        let mut bytes = 0;
        for _ in 0..5 {
            let at = std::time::Instant::now();
            bytes = state.track_commit(&plan, &mut gesture, &data).unwrap().1;
            times.push(at.elapsed());
        }
        println!(
            "10000 frames: op {bytes} bytes, interval {:?}; serialize {serialized:?}, parse              {parsed:?}; commits {times:?}",
            commit_interval(bytes, times[times.len() - 1])
        );
    }
}
