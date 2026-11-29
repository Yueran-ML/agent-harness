//! An export that reads the render cache gives the frames of the same export that does not, to
//! the bit (plan of phase 6, RC15; `studio6-research-cache` §7.2): what it reads is only what it
//! would draw. The frames compared are those that go to the encoder ([`Worker::frame_of`]), of
//! two exports of one project, one given the store of the cache and its switch on, the other
//! not; the cache is filled as the renderer of the cache fills it ([`Maker`]), on the same card.
//!
//! So that an equality does not hold only because nothing was read, each case also says how
//! many pictures the export drew from the cache ([`Exporting::read`]), and one case fills the
//! cache with pictures that are wrong, under the right keys, and finds the export changed.
//!
//! Without a card the tests are skipped, unless `COLUMBINA_REQUIRE_GPU` is 1; the one of a clip
//! of media also without ffmpeg (`COLUMBINA_REQUIRE_FFMPEG`).
//!
//! The clips of Optical Flow and of camera raw that have no composition are drawn through an
//! intermediate picture of their source where the cache may keep them (RC16), and their exports
//! too read what they would draw; one marked Off is drawn directly, as before. How far that
//! route moves their pixels from the same drawn directly is measured and printed, for the
//! author (studio6 plan §9 Q35).
//!
//! Bounds, in one place: how long an export through [`Renders`] is waited for ([`WAITED`], a
//! guess until run); how far apart a clip drawn through an intermediate picture may be from the
//! same drawn directly, in any channel of any pixel, where the clip is shown at the size it is
//! fitted to ([`MOST_APART`], and [`MOST_APART_IN_SOFTWARE`] on the software adapter), and where
//! it is shown at half that size, in any pixel and in the mean ([`MOST_APART_SMALLER`],
//! [`MEAN_APART_SMALLER`]), measured by the route test below.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use columbina_cache::key::Memo;
use columbina_cache::payload::{self, Picture as Payload};
use columbina_cache::{gate, Budget, Engine, Entry, Format, Key, Kind, Reader, Store, Volume};
use columbina_compose::{Compositor, Target};
use columbina_media::columbina_libraw::synthetic::Dng;
use columbina_media::Hardware;
use columbina_model::fusion::{
    Composition, Input, Kind as NodeKind, Link, Node, NodeKind as Params,
};
use columbina_model::project::{
    Clip, Source as ClipSource, TextAlign, TitleStyle, Track, TrackKind,
};
use columbina_model::render_cache::{CacheMode, Mark};
use columbina_model::retime::RetimeProcess;
use columbina_model::shared::shared;
use columbina_model::stabilize::{numbers_of, Analysis, Method, Stabilize};
use columbina_model::{resolve, Project, Rgba, Time};
use columbina_track::Motion;
use serde_json::Value;

use super::{Plan, Renders, Request, Shot, VideoCodec, VideoQuality, Worker};
use crate::cache_render::{Due, Maker};
use crate::gallery::half_to_f32;
use crate::gpu::Graphics;
use crate::grading::{Grading, LutPlaces};
use crate::play::cache::{picture_of, span, Exporting, Made, Table};
use crate::play::sources::Sources;
use crate::test_media::{self, Sample};

/// How long an export through [`Renders`] is waited for (a guess until run).
const WAITED: Duration = Duration::from_mins(1);

/// How far apart, in any channel of any pixel of its canvas, a clip drawn through an
/// intermediate picture of its source may be from the same clip drawn directly, where it is
/// shown at the size it is fitted to. Measured at the first run (the test prints it): a step of
/// a half float below 1, 1/2048, of camera raw and of Optical Flow alike.
const MOST_APART: f32 = 2.0 / 1024.0;

/// The same on the software adapter of the system, whose sampler blends a texel that is sampled
/// at its centre with those beside it by a step of its weights, which are of 8 bits: up to a
/// 256th of what the texels differ by, across and down. The intermediate picture is laid on the
/// canvas by that sampler, and the picture drawn directly is not. Measured with WARP
/// (`d3d10warp.dll` 10.0.26100.9818): 0.0034179688 of Optical Flow, which is 1.08 such steps to
/// the texel on the left, and 0.001953125 of camera raw, where a card gives 1/2048 of both; the
/// means are at most 2.4e-4. At half the size the two adapters are nearly alike: 0.15820313 at
/// most on both, the means of red 0.00640297 in software and 0.00640514 on a card.
const MOST_APART_IN_SOFTWARE: f32 = 2.0 / 256.0;

/// The same of a clip shown at half the size it is fitted to. Both paths now use the picture
/// tent filter, but the composition is first drawn at its fitted size and filtered again when
/// laid smaller. That resampling and the earlier conversion/clamp to RGB are not equivalent
/// to filtering the source once. Direct drawing is deliberately unchanged. Measured with
/// 1920 × 1080 testsrc2 on a 64 × 36 canvas: 0.15820313 at most (previously 0.14208984 with the
/// aliased single-sample composition). The bound leaves a margin without claiming half-float
/// agreement, which needs a separate design for the two paths.
const MOST_APART_SMALLER: f32 = 0.18;

/// The most that the mean of a channel of such a clip may move. Measured after the composition
/// gained the shared tent filter: 0.00640514, of red (previously 0.00512967).
const MEAN_APART_SMALLER: f64 = 0.008;

/// The value of a half float of 1: a picture of halves all of it is white and opaque.
const ONE: u16 = 0x3C00;

/// A volume that has room.
struct Roomy;

impl Volume for Roomy {
    fn free_bytes(&self, _dir: &Path) -> std::io::Result<u64> {
        Ok(u64::MAX / 4)
    }
}

/// The composition of the tests: the picture of the clip laid over a blue Background by
/// `blend`, a picture of its own.
fn over_blue(blend: f64) -> Composition {
    let mut behind = Node::new("bg", NodeKind::Background);
    if let Params::Background(background) = &mut behind.kind {
        background.color.b = 1.0.into();
    }
    let mut over = Node::new("over", NodeKind::Merge);
    if let Params::Merge(merge) = &mut over.kind {
        merge.blend = blend.into();
    }
    let mut composition = Composition {
        nodes: vec![
            Node::new("in", NodeKind::MediaIn),
            behind,
            over,
            Node::new("out", NodeKind::MediaOut),
        ],
        links: vec![
            Link::new("bg", "over", Input::Background),
            Link::new("in", "over", Input::Foreground),
            Link::new("over", "out", Input::Input),
        ],
    };
    composition.sort_links();
    composition
}

/// A clip of `rgba` from `start`, 20 frames long, made smaller, composed over blue.
fn composed(id: &str, rgba: [u8; 4], start: i64) -> Clip {
    let mut clip = Clip::new(id, ClipSource::Color { color: Rgba(rgba) }, start, 20);
    clip.fusion = Some(over_blue(0.5));
    clip.transform.scale = 0.5.into();
    clip
}

/// A title that says `text` over the whole of the picture.
fn title(id: &str, text: &str, start: i64, length: i64) -> Clip {
    let source = ClipSource::Title {
        text: text.into(),
        style: TitleStyle {
            font: String::new(),
            size: 12.0.into(),
            color: Rgba([255, 255, 255, 255]),
            x: 0.5.into(),
            y: 0.7.into(),
            align: TextAlign::Center,
            stroke: None,
            shadow: None,
            background: None,
            spans: Vec::new(),
        },
    };
    Clip::new(id, source, start, length)
}

/// A grade of one corrector, set by `set`.
fn corrector(set: impl FnOnce(&mut columbina_model::Corrector)) -> columbina_model::Grade {
    use columbina_model::{Kind, Link, Node, NodeKind};
    let mut node = Node::new("n1", Kind::Corrector);
    let NodeKind::Corrector(settings) = &mut node.kind else {
        unreachable!("a corrector")
    };
    set(settings);
    columbina_model::Grade {
        nodes: vec![node],
        links: vec![Link::rgb("source", "n1"), Link::rgb("n1", "output")],
    }
}

/// t1 of 64 × 36 and of picture alone: on V1, c1 orange over the frames 0 to 19 and c2 teal
/// over 20 to 39, each made smaller and composed over blue. The cache has its settings at first:
/// the marks decide no pixel, and an export reads whatever it finds.
fn project_of() -> Project {
    let mut project = Project::sample();
    let timeline = &mut project.timelines[0];
    (timeline.width, timeline.height) = (64, 36);
    timeline.tracks = shared(vec![Track::new("V1", TrackKind::Video).with_clips(vec![
        composed("c1", [200, 110, 40, 255], 0),
        composed("c2", [40, 150, 170, 255], 20),
    ])]);
    project
}

/// The clip `id` of the timeline of `project`, on whichever track it is.
fn clip_mut<'a>(project: &'a mut Project, id: &str) -> &'a mut Clip {
    project.timelines[0]
        .tracks
        .iter_mut()
        .flat_map(|track| track.clips.iter_mut())
        .map(|clip| &mut **clip)
        .find(|clip| clip.id == id)
        .unwrap()
}

/// What the renderer of the cache works from, of `project`: its keys as the export draws them,
/// on the card of `graphics`, its LUTs found in `luts`.
fn made_of(graphics: &Graphics, luts: &LutPlaces, project: &Project) -> Made {
    let gpu = graphics.gpu().unwrap();
    let engine = Engine::of_this_build(gpu.is_software());
    let most = gpu.device().limits().max_texture_dimension_2d;
    let project = Arc::new(project.clone());
    let roots = luts.roots.clone();
    let table = Table::of_timeline(&project, 0, (engine, most), &roots, &mut Memo::default())
        .expect("the timeline is there");
    Made {
        table: Arc::new(table),
        project,
        engine,
        most,
        roots,
    }
}

/// A store in `dir`.
fn store_in(dir: &Path) -> Arc<Mutex<Store>> {
    Arc::new(Mutex::new(Store::open(dir, Budget::default()).unwrap()))
}

/// `payload` written into `store` as the entry of the frame whose key is `key`.
fn put(store: &Mutex<Store>, key: Key, (kind, format): (Kind, Format), payload: &[u8]) {
    let frames = [key];
    let entry = Entry {
        key,
        kind,
        format,
        frames: &frames,
        payload,
    };
    store
        .lock()
        .unwrap()
        .write(&entry, &Roomy, &|_| true)
        .unwrap();
}

/// What the cache is filled with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fill {
    /// The pictures of the clips that come out of compositions, as they are made.
    Clips,
    /// The canvases of the frames once every layer is on them, as they are made.
    Spans,
    /// The pictures of the clips, each made white: what an export must not show unless it
    /// reads them.
    WrongClips,
    /// The canvases of the frames, each made white.
    WrongSpans,
}

/// `picture` made white and opaque: of its size, so that it would be drawn were it read.
fn whitened(mut picture: Payload) -> Payload {
    picture.halves.fill(ONE);
    picture
}

/// The frames `frames` of the timeline of `project` made as the renderer of the cache makes
/// them, on the card of `graphics`, and written into `store` as `fill` says, lossless: how many
/// entries were written.
fn fill(
    (graphics, luts): (&Arc<Graphics>, &LutPlaces),
    project: &Project,
    store: &Mutex<Store>,
    frames: std::ops::Range<i64>,
    fill: Fill,
) -> usize {
    let made = made_of(graphics, luts, project);
    let mut maker = Maker::new(Arc::clone(graphics), luts.clone());
    let keys = made.table.keys();
    let mut kept: Vec<&str> = made.table.kept().collect();
    kept.sort_unstable();
    let mut written = 0;
    for frame in frames {
        let due = if matches!(fill, Fill::Spans | Fill::WrongSpans) {
            let Some(key) = span::key_of(&made.table, frame) else {
                continue;
            };
            Due {
                frame,
                layers: Vec::new(),
                span: Some(key),
            }
        } else {
            let layers: Vec<(String, Key, Kind)> = kept
                .iter()
                .filter(|id| {
                    keys.frames_of_clip(id)
                        .is_some_and(|(from, to)| from <= frame && frame < to)
                })
                .filter_map(|id| {
                    let key = keys.clip_frame(id, frame)?;
                    Some(((*id).to_owned(), key, Kind::User))
                })
                .collect();
            if layers.is_empty() {
                continue;
            }
            Due {
                frame,
                layers,
                span: None,
            }
        };
        for drawn in maker.make(&made, &due, &|| false).unwrap() {
            let picture = picture_of(drawn.ready);
            let picture = if matches!(fill, Fill::WrongClips | Fill::WrongSpans) {
                whitened(picture)
            } else {
                picture
            };
            let bytes = payload::encode(&picture, Format::Lossless).unwrap();
            put(store, drawn.key, (drawn.kind, Format::Lossless), &bytes);
            written += 1;
        }
    }
    written
}

/// An export of the whole of t1 of `project` into `dir` as `ProRes`, reading the cache where
/// `use_render_cache`.
fn request(dir: &Path, use_render_cache: bool) -> Request {
    Request {
        timeline: "t1".into(),
        path: dir.join("film.mov"),
        codec: Some(VideoCodec::Prores),
        quality: Some(VideoQuality::High),
        video: None,
        audio: None,
        range: None,
        subtitle_tracks: vec![],
        replace: true,
        revision: None,
        use_render_cache,
        ..Request::default()
    }
}

/// The bytes of the frame in `shot`, as it goes to the encoder: its chroma kept where `kept`.
fn bytes_of(shot: &Shot, kept: bool) -> Vec<u8> {
    if kept {
        [shot.native.luma.as_slice(), shot.native.chroma.as_slice()].concat()
    } else {
        [shot.picture.luma.as_slice(), shot.picture.chroma.as_slice()].concat()
    }
}

/// Every frame of `worker`'s export as it goes to the encoder, drawn as the export draws it,
/// and none written.
fn frames_of(worker: &mut Worker) -> Vec<Vec<u8>> {
    let project = Arc::clone(&worker.plan.project);
    let timeline: &columbina_model::Timeline = &project.timelines[worker.plan.timeline];
    let mut drawing = worker.drawing(timeline).unwrap();
    let sources = Sources::new(Hardware::Auto, Arc::new(|_, _| {}));
    let indexed = resolve::Indexed::of(timeline);
    let mut shot = Shot::default();
    (0..worker.plan.frames())
        .map(|number| {
            let kept = worker
                .frame_of(&mut drawing, &indexed, &sources, number, &mut shot)
                .unwrap();
            bytes_of(&shot, kept)
        })
        .collect()
}

/// The two exports compared: one of a project, one of it with the store of a cache.
struct Exports {
    dir: tempfile::TempDir,
    graphics: Arc<Graphics>,
    luts: LutPlaces,
    store: Arc<Mutex<Store>>,
}

impl Exports {
    /// Exports into a folder of their own, with an empty store, on the card that the renderer
    /// of the cache draws on too.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(&dir.path().join("cache"));
        Self {
            luts: LutPlaces::with_library(dir.path(), vec![]),
            graphics: Graphics::new(),
            store,
            dir,
        }
    }

    /// The frames `frames` of `project` put into the cache as `how` says: how many entries.
    fn fill(&self, project: &Project, frames: std::ops::Range<i64>, how: Fill) -> usize {
        fill(
            (&self.graphics, &self.luts),
            project,
            &self.store,
            frames,
            how,
        )
    }

    /// The frames of an export of `project` as `request` asks for it, reading the cache where
    /// `reads`; and how many pictures it drew from the cache.
    fn frames(&self, project: &Project, request: Request, reads: bool) -> (Vec<Vec<u8>>, usize) {
        let dir = self.dir.path();
        let mut worker = super::tests::worker(dir);
        worker.graphics = Arc::clone(&self.graphics);
        worker.luts = self.luts.clone();
        worker.plan = Plan::new(project.clone(), request, dir).unwrap();
        worker.cache = Exporting::new(Some(Arc::clone(&self.store)), reads);
        let frames = frames_of(&mut worker);
        (frames, worker.cache.read())
    }

    /// The frames of an export of the whole of `project` that does not read the cache, and of
    /// one that does: the frames that differ (none where it reads only what it would draw), and
    /// how many pictures the second drew from the cache.
    fn compared(&self, project: &Project) -> (Vec<usize>, usize) {
        let dir = self.dir.path();
        let (drawn, none) = self.frames(project, request(dir, false), false);
        assert_eq!(none, 0, "an export whose switch is off reads nothing");
        let (read, count) = self.frames(project, request(dir, true), true);
        assert_eq!(drawn.len(), read.len());
        assert_ne!(drawn.len(), 0);
        (differing(&drawn, &read), count)
    }

    /// The keys and formats of the entries of the store, and the bytes that they take.
    fn entries(&self) -> (BTreeSet<([u8; 16], String)>, u64) {
        let store = self.store.lock().unwrap();
        let entries = store
            .index()
            .records()
            .map(|record| (record.key.bytes(), format!("{:?}", record.format)))
            .collect();
        (entries, store.index().bytes())
    }

    /// Whether the store has an entry that the player would take for the frame `key`.
    fn has(&self, key: Key) -> bool {
        gate::cached(self.store.lock().unwrap().index(), key, Reader::Player)
    }

    /// The key of the picture of the clip `clip` at the frame `frame` of `project`.
    fn clip_key(&self, project: &Project, clip: &str, frame: i64) -> Key {
        let made = made_of(&self.graphics, &self.luts, project);
        made.table.keys().clip_frame(clip, frame).unwrap()
    }

    /// The key of the span of the frame `frame` of `project`.
    fn span_key(&self, project: &Project, frame: i64) -> Key {
        let made = made_of(&self.graphics, &self.luts, project);
        span::key_of(&made.table, frame).unwrap()
    }
}

/// The places of the frames of `one` and `other` that differ.
fn differing(one: &[Vec<u8>], other: &[Vec<u8>]) -> Vec<usize> {
    one.iter()
        .zip(other)
        .enumerate()
        .filter(|(_, (one, other))| one != other)
        .map(|(at, _)| at)
        .collect()
}

/// No frame differs.
const SAME: [usize; 0] = [];

/// Whether there is a card; where there is none, a test is skipped.
fn card() -> bool {
    columbina_compose::gpu_for_tests().is_some()
}

#[test]
fn an_export_that_reads_wrong_pictures_under_the_right_keys_shows_them() {
    // That the comparisons below mean something: an export that reads the cache draws what the
    // cache holds, in place of what it would draw.
    if !card() {
        return;
    }
    let exports = Exports::new();
    let project = project_of();
    assert_eq!(exports.fill(&project, 0..40, Fill::WrongClips), 40);
    let (differ, read) = exports.compared(&project);
    assert_eq!(read, 40);
    assert_eq!(differ, (0..40).collect::<Vec<usize>>());
}

#[test]
fn an_export_that_reads_the_pictures_of_compositions_gives_the_frames_that_it_would_draw() {
    if !card() {
        return;
    }
    let exports = Exports::new();
    let project = project_of();
    assert_eq!(exports.fill(&project, 0..40, Fill::Clips), 40);
    let (differ, read) = exports.compared(&project);
    assert_eq!(differ, SAME);
    assert_eq!(read, 40);
}

/// t1 of [`project_of`] with c1 alone, 6 frames of the sample of 1080p from its first, made
/// smaller and composed over blue, the colour of the project as `color` says; none without the
/// sample.
fn media_composed(color: columbina_model::ColorSettings) -> Option<Project> {
    let sample = test_media::media(Sample::Fhd)?;
    let mut project = project_of();
    let facts = columbina_media::probe(&sample.path).unwrap();
    let scale = facts.duration.scale;
    project.media[0].path = sample.path.to_string_lossy().into_owned();
    project.media[0].facts = facts;
    let mut clip = Clip::of_media("c1", "m1", Time { ticks: 0, scale }, 0, 6);
    clip.fusion = Some(over_blue(0.5));
    clip.transform.scale = 0.5.into();
    project.timelines[0].tracks = shared(vec![
        Track::new("V1", TrackKind::Video).with_clips(vec![clip])
    ]);
    project.color = color;
    Some(project)
}

#[test]
fn an_export_of_a_clip_of_media_composed_reads_its_pictures_and_gives_the_same_frames() {
    if !card() {
        return;
    }
    let Some(project) = media_composed(columbina_model::ColorSettings::default()) else {
        return;
    };
    let exports = Exports::new();
    assert_eq!(exports.fill(&project, 0..6, Fill::Clips), 6);
    let (differ, read) = exports.compared(&project);
    assert_eq!(differ, SAME);
    assert_eq!(read, 6);
}

#[test]
fn under_colour_management_an_export_that_reads_the_pictures_of_media_gives_the_same_frames() {
    // The input transform of the media is done before its composition, so the picture kept is
    // laid with the grade alone, as the composition is.
    if !card() {
        return;
    }
    let managed = columbina_model::ColorSettings {
        science: columbina_model::Science::YrgbManaged,
        ..columbina_model::ColorSettings::default()
    };
    let Some(project) = media_composed(managed) else {
        return;
    };
    let exports = Exports::new();
    assert_eq!(exports.fill(&project, 0..6, Fill::Clips), 6);
    let (differ, read) = exports.compared(&project);
    assert_eq!(differ, SAME);
    assert_eq!(read, 6);
}

/// A camera that drifts right and shakes over the frames 0 to 9 of a source of 640 × 360: a
/// shift, a small turn and a breath of zoom.
fn shaking() -> std::collections::BTreeMap<i64, [f64; 8]> {
    (0..10)
        .map(|frame| {
            let t = f64::from(i32::try_from(frame).unwrap());
            let motion = Motion {
                pan: 1.5 * t + 5.0 * (t * 1.7).sin(),
                tilt: 3.0 * (t * 2.3).cos() - 3.0,
                zoom: 1.0 + 0.008 * (t * 0.9).sin(),
                rotate: 0.006 * (t * 1.3).sin(),
                ..Motion::IDENTITY
            };
            (frame, numbers_of(&motion))
        })
        .collect()
}

#[test]
fn an_export_that_reads_the_pictures_of_a_stabilized_clip_of_media_gives_the_same_frames() {
    // A stabilizer with its analysis draws a picture of its own, after the composition that the
    // clip has at first: the cache keeps it, and an export reads it.
    if !card() {
        return;
    }
    let Some(mut project) = media_composed(columbina_model::ColorSettings::default()) else {
        return;
    };
    let clip = clip_mut(&mut project, "c1");
    clip.fusion = None;
    clip.stabilize = Some(Stabilize {
        method: Method::Similarity,
        smooth: 0.5,
        analysis: Some(Analysis::new(Method::Similarity, [640, 360], shaking())),
        ..Stabilize::default()
    });
    let exports = Exports::new();
    assert_eq!(exports.fill(&project, 0..6, Fill::Clips), 6);
    let (differ, read) = exports.compared(&project);
    assert_eq!(differ, SAME);
    assert_eq!(read, 6);
}

#[test]
fn a_stabilizer_that_measured_nothing_draws_no_picture_of_its_own_and_none_is_read() {
    // The keys of such a clip are made (it has a stabilizer), but its layer comes out of no
    // composition: not even a wrong picture under its keys is drawn.
    if !card() {
        return;
    }
    let exports = Exports::new();
    let mut project = project_of();
    let mut steady = Clip::new(
        "c3",
        ClipSource::Color {
            color: Rgba([90, 90, 90, 255]),
        },
        0,
        40,
    );
    steady.stabilize = Some(Stabilize::default());
    steady.transform.scale = 0.5.into();
    project.timelines[0].tracks.push(
        Track::new("V2", TrackKind::Video)
            .with_clips(vec![steady])
            .into(),
    );
    let white = whitened(Payload {
        width: 32,
        height: 18,
        halves: vec![0; 32 * 18 * 4],
        nominal: (64, 36),
        early: false,
        media: false,
    });
    let bytes = payload::encode(&white, Format::Lossless).unwrap();
    for frame in 0..40 {
        let key = exports.clip_key(&project, "c3", frame);
        put(&exports.store, key, (Kind::User, Format::Lossless), &bytes);
    }
    // c1 and c2 are composed and are not in the cache: nothing is read.
    let (differ, read) = exports.compared(&project);
    assert_eq!(differ, SAME);
    assert_eq!(read, 0);
}

#[test]
fn spans_in_the_cache_leave_an_export_as_it_would_draw_itself() {
    // An export reads no span: neither those made as they are nor wrong ones change a frame.
    if !card() {
        return;
    }
    let exports = Exports::new();
    let mut project = project_of();
    clip_mut(&mut project, "c2").cache.color_output = true;
    assert_eq!(exports.fill(&project, 0..40, Fill::Spans), 40);
    let (differ, read) = exports.compared(&project);
    assert_eq!(differ, SAME);
    assert_eq!(read, 0);

    let wrong = Exports::new();
    assert_eq!(wrong.fill(&project, 0..40, Fill::WrongSpans), 40);
    let (differ, read) = wrong.compared(&project);
    assert_eq!(differ, SAME);
    assert_eq!(read, 0);
}

#[test]
fn after_a_ripple_edit_an_export_reads_the_pictures_that_moved_and_gives_the_same_frames() {
    if !card() {
        return;
    }
    let exports = Exports::new();
    let project = project_of();
    assert_eq!(exports.fill(&project, 0..40, Fill::Clips), 40);
    // A clip of five frames put in at the start, and the rest moved on by as much.
    let mut rippled = project.clone();
    let track = &mut rippled.timelines[0].tracks[0];
    for clip in &mut track.clips {
        clip.start += 5;
    }
    let first = Clip::new(
        "c9",
        ClipSource::Color {
            color: Rgba([10, 200, 10, 255]),
        },
        0,
        5,
    );
    track.clips.insert(0, first.into());
    // The keys follow what the clips show, not where they are.
    assert_eq!(
        exports.clip_key(&rippled, "c1", 5),
        exports.clip_key(&project, "c1", 0)
    );
    let (differ, read) = exports.compared(&rippled);
    assert_eq!(differ, SAME);
    assert_eq!(read, 40);
}

#[test]
fn after_an_edit_is_undone_an_export_reads_the_pictures_of_before_and_gives_the_same_frames() {
    if !card() {
        return;
    }
    let exports = Exports::new();
    let project = project_of();
    assert_eq!(exports.fill(&project, 0..40, Fill::Clips), 40);
    // The composition of c1 changed: its old pictures are under keys that are no longer asked
    // for (stale), and are not read.
    let mut edited = project.clone();
    clip_mut(&mut edited, "c1").fusion = Some(over_blue(0.25));
    let (differ, read) = exports.compared(&edited);
    assert_eq!(differ, SAME);
    assert_eq!(read, 20);
    assert_eq!(exports.fill(&edited, 0..20, Fill::Clips), 20);
    // Undone, the project is as it was, and so are its keys: the pictures of before are read.
    let (differ, read) = exports.compared(&project);
    assert_eq!(differ, SAME);
    assert_eq!(read, 40);
}

#[test]
fn a_stale_entry_under_an_old_key_is_not_read_even_where_it_is_wrong() {
    if !card() {
        return;
    }
    let exports = Exports::new();
    let project = project_of();
    assert_eq!(exports.fill(&project, 0..40, Fill::WrongClips), 40);
    let mut edited = project.clone();
    for id in ["c1", "c2"] {
        clip_mut(&mut edited, id).fusion = Some(over_blue(0.75));
    }
    let (differ, read) = exports.compared(&edited);
    assert_eq!(differ, SAME);
    assert_eq!(read, 0);
}

#[test]
fn after_the_grade_of_the_timeline_changes_the_pictures_of_clips_are_read_and_the_frames_hold() {
    // The pictures of clips are cut before every grade, and spans before the grade of the
    // timeline: neither key changes with it.
    if !card() {
        return;
    }
    let exports = Exports::new();
    let mut project = project_of();
    clip_mut(&mut project, "c1").cache.color_output = true;
    assert_eq!(exports.fill(&project, 0..40, Fill::Clips), 40);
    assert_eq!(exports.fill(&project, 0..20, Fill::Spans), 20);
    let mut graded = project.clone();
    graded.timelines[0].grade = corrector(|settings| {
        settings.primaries.gain.y = columbina_model::Param::Fixed(0.8);
    });
    assert_eq!(exports.span_key(&graded, 5), exports.span_key(&project, 5));
    let (differ, read) = exports.compared(&graded);
    assert_eq!(differ, SAME);
    assert_eq!(read, 40);
}

#[test]
fn after_the_grade_of_a_clip_changes_its_pictures_are_read_its_spans_are_not_and_frames_hold() {
    if !card() {
        return;
    }
    let exports = Exports::new();
    let mut project = project_of();
    clip_mut(&mut project, "c1").cache.color_output = true;
    assert_eq!(exports.fill(&project, 0..40, Fill::Clips), 40);
    assert_eq!(exports.fill(&project, 0..20, Fill::Spans), 20);
    let mut graded = project.clone();
    clip_mut(&mut graded, "c1").grade = corrector(|settings| {
        settings.primaries.saturation = columbina_model::Param::Fixed(0.0);
    });
    // The span of a frame of c1 is cut after its grade: its key is another.
    assert_ne!(exports.span_key(&graded, 5), exports.span_key(&project, 5));
    assert_eq!(
        exports.clip_key(&graded, "c1", 5),
        exports.clip_key(&project, "c1", 5)
    );
    let (differ, read) = exports.compared(&graded);
    assert_eq!(differ, SAME);
    assert_eq!(read, 40);
}

#[test]
fn a_title_over_layers_read_from_the_cache_is_drawn_over_them_as_it_would_be() {
    if !card() {
        return;
    }
    let exports = Exports::new();
    let mut project = project_of();
    project.timelines[0].tracks.push(
        Track::new("V2", TrackKind::Video)
            .with_clips(vec![title("c5", "Over", 0, 40)])
            .into(),
    );
    assert_eq!(exports.fill(&project, 0..40, Fill::Clips), 40);
    let (differ, read) = exports.compared(&project);
    assert_eq!(differ, SAME);
    assert_eq!(read, 40);
}

#[test]
fn lossy_entries_are_never_read_by_an_export() {
    if !card() {
        return;
    }
    let exports = Exports::new();
    let project = project_of();
    // Wrong pictures, written as entries that are not kept to the bit.
    let made = made_of(&exports.graphics, &exports.luts, &project);
    let mut maker = Maker::new(Arc::clone(&exports.graphics), exports.luts.clone());
    let mut keys = Vec::new();
    for frame in 0..20 {
        let key = exports.clip_key(&project, "c1", frame);
        let due = Due {
            frame,
            layers: vec![("c1".into(), key, Kind::User)],
            span: None,
        };
        for drawn in maker.make(&made, &due, &|| false).unwrap() {
            let bytes =
                payload::encode(&whitened(picture_of(drawn.ready)), Format::Lossless).unwrap();
            put(
                &exports.store,
                drawn.key,
                (Kind::User, Format::Lossy),
                &bytes,
            );
            keys.push(drawn.key);
        }
    }
    assert_eq!(keys.len(), 20);
    let (differ, read) = exports.compared(&project);
    assert_eq!(differ, SAME);
    assert_eq!(read, 0);
    // Not read at all: an entry read and found wanting would have gone.
    assert!(keys.iter().all(|key| exports.has(*key)));
}

#[test]
fn an_entry_that_cannot_be_read_is_drawn_by_the_export_itself_which_goes_on() {
    if !card() {
        return;
    }
    let exports = Exports::new();
    let project = project_of();
    // Bytes that are no picture, under the keys of c1; a picture of another size under those of
    // c2.
    let mut broken = Vec::new();
    for frame in 0..20 {
        let key = exports.clip_key(&project, "c1", frame);
        put(
            &exports.store,
            key,
            (Kind::User, Format::Lossless),
            &[1, 2, 3],
        );
        broken.push(key);
    }
    let small = whitened(Payload {
        width: 2,
        height: 2,
        halves: vec![0; 2 * 2 * 4],
        nominal: (2, 2),
        early: false,
        media: false,
    });
    let bytes = payload::encode(&small, Format::Lossless).unwrap();
    for frame in 20..40 {
        let key = exports.clip_key(&project, "c2", frame);
        put(&exports.store, key, (Kind::User, Format::Lossless), &bytes);
    }
    let (differ, read) = exports.compared(&project);
    assert_eq!(differ, SAME);
    assert_eq!(read, 0);
    // What held no picture is gone.
    assert!(broken.iter().all(|key| !exports.has(*key)));
}

#[test]
fn an_export_of_another_rate_than_its_timeline_gives_the_same_frames_reading_the_cache() {
    // Of a film whose frames are blended or moved between two of the timeline, no picture is
    // read; of one whose frames are each a frame of the timeline, those are: either way, the
    // frames are those that it would draw.
    if !card() {
        return;
    }
    let exports = Exports::new();
    let project = project_of();
    assert_eq!(exports.fill(&project, 0..40, Fill::Clips), 40);
    let retimed = |reads: bool| -> Request {
        let mut request = request(exports.dir.path(), reads);
        request.rate = Some(columbina_model::Rate { num: 30, den: 1 });
        request
    };
    let (drawn, _) = exports.frames(&project, retimed(false), false);
    let (read, _) = exports.frames(&project, retimed(true), true);
    assert_eq!(drawn.len(), read.len());
    assert_eq!(differing(&drawn, &read), SAME);
}

/// The notes that the exports tell, and what tells them.
fn told() -> (Arc<Mutex<Vec<Value>>>, crate::play::Notify) {
    let notes = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&notes);
    let notify: crate::play::Notify = Arc::new(move |note: &Value| {
        kept.lock().unwrap().push(note.clone());
    });
    (notes, notify)
}

/// The last note of the job `job`, once it has ended.
fn ended(notes: &Mutex<Vec<Value>>, job: &str) -> Value {
    let since = Instant::now();
    loop {
        if let Some(note) = notes
            .lock()
            .unwrap()
            .iter()
            .find(|note| note["job"] == job && note["state"] != "running")
        {
            return note.clone();
        }
        assert!(since.elapsed() < WAITED, "job {job} did not end");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The frames of the film at `path`, of 64 × 36, as RGBA.
fn decoded(path: &Path, frames: i64) -> Vec<Vec<u8>> {
    let mut decoder = columbina_media::VideoDecoder::open(path, Hardware::Off).unwrap();
    let mut converter = columbina_media::Converter::new();
    (0..frames)
        .map(|frame| {
            let raw = decoder.decoded_at(frame).unwrap();
            converter.rgba_scaled(&raw, 64, 36).unwrap().data
        })
        .collect()
}

/// The film that `renders` writes of `project` as `request` asks for it: its frames.
fn exported_by(
    renders: &Renders,
    notes: &Mutex<Vec<Value>>,
    project: &Project,
    request: Request,
) -> Vec<Vec<u8>> {
    let path = request.path.clone();
    let launch = renders.prepare(project.clone(), request).unwrap();
    let job = launch.job.clone();
    launch.start();
    let last = ended(notes, &job);
    assert_eq!(last["state"], "done", "{last}");
    decoded(&path, 40)
}

#[test]
fn an_export_started_with_its_switch_on_reads_the_cache_of_the_project_and_never_writes_it() {
    if !card() {
        return;
    }
    let exports = Exports::new();
    let project = project_of();
    // Wrong pictures under the right keys: whether the export read them shows in the film.
    assert_eq!(exports.fill(&project, 0..40, Fill::WrongClips), 40);
    let before = exports.entries();
    let (notes, notify) = told();
    let renders = Renders::new(
        exports.dir.path(),
        Arc::clone(&exports.graphics),
        exports.luts.clone(),
        notify,
    );
    renders.use_cache(Some(Arc::clone(&exports.store)));
    let dir = exports.dir.path();
    let mut off = request(dir, false);
    off.path = dir.join("off.mov");
    let mut on = request(dir, true);
    on.path = dir.join("on.mov");
    let drawn = exported_by(&renders, &notes, &project, off);
    let read = exported_by(&renders, &notes, &project, on);
    assert_eq!(differing(&drawn, &read), (0..40).collect::<Vec<usize>>());
    // Nothing was written into the cache, and nothing taken out.
    assert_eq!(exports.entries(), before);

    // Without a store, the switch reads nothing.
    renders.use_cache(None);
    let mut none = request(dir, true);
    none.path = dir.join("none.mov");
    let alone = exported_by(&renders, &notes, &project, none);
    assert_eq!(differing(&drawn, &alone), SAME);
    renders.stop();
}

#[test]
fn an_export_reads_the_cache_without_writing_into_it_or_taking_from_it() {
    if !card() {
        return;
    }
    let exports = Exports::new();
    let project = project_of();
    assert_eq!(exports.fill(&project, 0..40, Fill::Clips), 40);
    // And an entry under a key that no frame asks for.
    put(
        &exports.store,
        Key::from_bytes([7; 16]),
        (Kind::User, Format::Lossless),
        &[1, 2, 3],
    );
    let before = exports.entries();
    let (differ, read) = exports.compared(&project);
    assert_eq!((differ, read), (SAME.to_vec(), 40));
    assert_eq!(exports.entries(), before);
}

/// t1 of [`project_of`] with c1 alone, 6 frames of the sample of 1080p from its first picture at
/// half its speed, retimed by Optical Flow, made smaller and with no composition: a frame
/// between two pictures at every second. The cache is as it is at first (Smart mode, no mark),
/// so that the clip is drawn through an intermediate picture of its source. None without the
/// sample.
fn flowing() -> Option<Project> {
    let mut project = media_composed(columbina_model::ColorSettings::default())?;
    let clip = clip_mut(&mut project, "c1");
    clip.fusion = None;
    clip.speed = columbina_model::Speed { num: 1, den: 2 };
    clip.retime_process = RetimeProcess::OpticalFlow;
    Some(project)
}

/// The sample of 12 bits of the site at `x`, `y` of the mosaic of [`camera_raw`]: a ramp across
/// and down, and a bright block in the middle, so that its pictures have edges.
fn site(x: u32, y: u32) -> u16 {
    let bright = (24..40).contains(&x) && (12..24).contains(&y);
    let sample = if bright { 3900 } else { 40 * x + 30 * y };
    u16::try_from(sample).unwrap_or(4095)
}

/// t1 of [`project_of`] with c1 alone, its 3 frames those of a sequence of `CinemaDNG` of
/// 64 × 36 sites that the test writes into `folder` ([`site`]), as its source says them: camera
/// raw that `LibRaw` develops, drawn through an intermediate picture of its source as the cache
/// is at first.
fn camera_raw(folder: &Path) -> Project {
    let (width, height) = (64_u32, 36_u32);
    let mut dng = Dng::plain(width, height);
    dng.frame_rate = Some((25, 1));
    dng.samples = (0..height)
        .flat_map(|y| (0..width).map(move |x| site(x, y)))
        .collect();
    let bytes = dng.bytes();
    for number in 1..=3 {
        std::fs::write(folder.join(format!("A001_{number:06}.dng")), &bytes).unwrap();
    }
    let first = folder.join("A001_000001.dng");
    let probed = columbina_media::cinema_dng::probe(&first, None).unwrap();
    let mut project = project_of();
    let media = &mut project.media[0];
    media.path = first.to_string_lossy().into_owned();
    media.facts = probed.facts;
    media.read_by = Some(columbina_media::cinema_dng::ID.into());
    let scale = media.facts.duration.scale;
    let clip = Clip::of_media("c1", "m1", Time { ticks: 0, scale }, 0, 3);
    project.timelines[0].tracks = shared(vec![
        Track::new("V1", TrackKind::Video).with_clips(vec![clip])
    ]);
    project
}

/// The layer of t1 of `project` at `frame`: the one that it shows there.
fn layer_at(project: &Project, frame: i64) -> resolve::Layer {
    let mut layers = resolve::video_at(&project.timelines[0], project, frame);
    assert_eq!(layers.len(), 1, "{layers:?}");
    layers.remove(0)
}

/// The clips of the tests of the route, held as the cache of their projects is at first, and the
/// frames of each: of camera raw, written into `folder`; and of Optical Flow, where there is the
/// sample.
fn routed(folder: &Path) -> Vec<(&'static str, Project, std::ops::Range<i64>)> {
    let mut cases = vec![("camera raw", camera_raw(folder), 0..3)];
    if let Some(flow) = flowing() {
        cases.push(("Optical Flow", flow, 0..6));
    }
    cases
}

#[test]
fn with_the_route_an_export_that_reads_the_pictures_of_optical_flow_and_camera_raw_is_the_same() {
    if !card() {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    for (what, project, frames) in routed(folder.path()) {
        assert!(layer_at(&project, 0).fusion.is_some(), "{what}");
        let exports = Exports::new();
        let count = usize::try_from(frames.end - frames.start).unwrap();
        assert_eq!(exports.fill(&project, frames, Fill::Clips), count, "{what}");
        let (differ, read) = exports.compared(&project);
        assert_eq!(differ, SAME, "{what}");
        assert_eq!(read, count, "{what}");
    }
}

#[test]
fn a_clip_marked_off_is_drawn_directly_as_before_and_nothing_of_it_is_read() {
    if !card() {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    for (what, routed, frames) in routed(folder.path()) {
        let exports = Exports::new();
        // Wrong pictures under the keys of the clip as it is drawn through the route.
        let count = usize::try_from(frames.end - frames.start).unwrap();
        assert_eq!(
            exports.fill(&routed, frames.clone(), Fill::WrongClips),
            count,
            "{what}"
        );
        let mut marked = routed.clone();
        clip_mut(&mut marked, "c1").cache.fusion_output = Mark::Off;
        let mut off = routed.clone();
        off.cache.mode = CacheMode::Off;
        // Marked Off, it comes out of no composition, as with the cache off.
        for frame in frames {
            let (kept, direct) = (layer_at(&marked, frame), layer_at(&off, frame));
            assert_eq!(kept.fusion, None, "{what} at {frame}");
            assert_eq!(kept, direct, "{what} at {frame}");
        }
        let dir = exports.dir.path();
        let (direct, _) = exports.frames(&off, request(dir, false), false);
        let (kept, read) = exports.frames(&marked, request(dir, true), true);
        assert_eq!(read, 0, "{what}");
        assert_eq!(differing(&direct, &kept), SAME, "{what}");
    }
}

/// The canvases of the frames `frames` of t1 of `project`, on the card of `graphics`, its LUTs
/// found in `luts`: drawn and graded as an export draws a frame, before its output transform,
/// as half floats, four to a pixel.
fn canvases_of(
    (graphics, luts): (&Arc<Graphics>, &LutPlaces),
    project: &Project,
    frames: std::ops::Range<i64>,
) -> Vec<Vec<u16>> {
    let gpu = graphics.gpu().unwrap();
    let project = Arc::new(project.clone());
    let timeline = &project.timelines[0];
    let sources = Sources::new(Hardware::Auto, Arc::new(|_, _| {}));
    let mut grading = Grading::new(luts.clone());
    grading.update(&gpu, &project, 0);
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let target = Target::preview(&gpu, timeline.width, timeline.height).unwrap();
    frames
        .map(|frame| {
            let (mut scene, clips) = super::scene(&project, timeline, frame, &sources).unwrap();
            grading.grade(&mut scene, &clips, frame);
            compositor.render(&scene, &target).unwrap();
            target.read_halves().unwrap()
        })
        .collect()
}

/// How far apart two sets of canvases are in each channel (R, G, B and A), over all their
/// pixels: the largest difference of the values of a channel, and the mean.
#[derive(Clone, Copy, Debug)]
struct Apart {
    largest: [f32; 4],
    mean: [f64; 4],
}

/// How far apart the canvases `one` and `other` are, each to the one at its place.
fn apart_of(one: &[Vec<u16>], other: &[Vec<u16>]) -> Apart {
    let mut largest = [0.0_f32; 4];
    let mut sums = [0.0_f64; 4];
    let mut pixels = 0.0_f64;
    for (one, other) in one.iter().zip(other) {
        assert_eq!(one.len(), other.len());
        let pairs = one.as_chunks::<4>().0.iter().zip(other.as_chunks::<4>().0);
        for (this_pixel, that_pixel) in pairs {
            for (channel, (this, that)) in this_pixel.iter().zip(that_pixel).enumerate() {
                let distance = (half_to_f32(*this) - half_to_f32(*that)).abs();
                largest[channel] = largest[channel].max(distance);
                sums[channel] += f64::from(distance);
            }
            pixels += 1.0;
        }
    }
    Apart {
        largest,
        mean: sums.map(|sum| sum / pixels.max(1.0)),
    }
}

/// A clip drawn both ways for the measure of the route, and how far apart the two may be: in
/// any channel of any pixel, and in the mean of a channel where that is held to anything.
struct Measured {
    what: &'static str,
    project: Project,
    frames: std::ops::Range<i64>,
    most: f32,
    mean: Option<f64>,
}

#[test]
fn the_route_through_an_intermediate_picture_moves_the_pixels_of_a_clip_little_as_measured() {
    // What the author asked to be measured (studio6 plan §9 Q35): a clip of Optical Flow and one
    // of camera raw, each drawn through an intermediate picture of its source and directly (the
    // cache off), their canvases compared channel by channel. The numbers are printed for the
    // report of the verification. The clip of Optical Flow is drawn at the size it is fitted to,
    // and at half of it as `routed` has it, where its composition is made smaller once more.
    if !card() {
        return;
    }
    let exports = Exports::new();
    let fitted_most = if exports.graphics.gpu().unwrap().is_software() {
        MOST_APART_IN_SOFTWARE
    } else {
        MOST_APART
    };
    let folder = tempfile::tempdir().unwrap();
    let mut cases = vec![Measured {
        what: "camera raw",
        project: camera_raw(folder.path()),
        frames: 0..3,
        most: fitted_most,
        mean: None,
    }];
    if let Some(flow) = flowing() {
        let mut fitted = flow.clone();
        clip_mut(&mut fitted, "c1").transform.scale = 1.0.into();
        cases.push(Measured {
            what: "Optical Flow at the size it is fitted to",
            project: fitted,
            frames: 0..6,
            most: fitted_most,
            mean: None,
        });
        cases.push(Measured {
            what: "Optical Flow at half that size",
            project: flow,
            frames: 0..6,
            most: MOST_APART_SMALLER,
            mean: Some(MEAN_APART_SMALLER),
        });
    }
    for case in cases {
        let Measured {
            what,
            project: routed,
            frames,
            most,
            mean: most_mean,
        } = case;
        let mut direct = routed.clone();
        direct.cache.mode = CacheMode::Off;
        assert!(layer_at(&routed, frames.start).fusion.is_some(), "{what}");
        assert_eq!(layer_at(&direct, frames.start).fusion, None, "{what}");
        let drawn_as = (&exports.graphics, &exports.luts);
        let through = canvases_of(drawn_as, &routed, frames.clone());
        let alone = canvases_of(drawn_as, &direct, frames);
        let measured = apart_of(&through, &alone);
        let Apart { largest, mean } = measured;
        println!(
            "{what}: drawn through an intermediate picture and directly, the largest difference \
             of R, G, B and A is {largest:?}, the mean {mean:?}"
        );
        assert!(
            largest.iter().all(|channel| *channel <= most),
            "{what}: {measured:?}, beyond {most}"
        );
        if let Some(most_mean) = most_mean {
            assert!(
                mean.iter().all(|channel| *channel <= most_mean),
                "{what}: {measured:?}, a mean beyond {most_mean}"
            );
        }
    }
}

#[test]
fn the_codecs_that_tell_camera_raw_are_those_of_the_formats_that_the_engine_develops() {
    // The model tells camera raw by what the project holds alone, never by the sources there are
    // (`columbina_model::render_cache::is_camera_raw`): its list is the codecs of these.
    assert_eq!(
        columbina_model::color::DEVELOPED_RAW_CODECS,
        [
            columbina_media::prores_raw::CODEC,
            columbina_media::cinema_dng::CODEC,
            columbina_media::raw_still::CODEC,
        ]
    );
}
