//! The spans that the renderer of the cache makes (plan of phase 6, RC11;
//! `studio6-research-cache` §3.4 and §6.3): the canvas of a frame once every layer is on it,
//! before the grade of the timeline, the subtitles and the output transform, as the monitor puts
//! it back (`crate::play::cache::span`).
//!
//! - **What.** In Smart and in User mode alike, the frames that the clips marked Render Cache
//!   Color Output lie over and whose spans the store lacks, none where a clip of camera raw may
//!   be seen: after the pictures of clips, the nearest the playhead first. A job asked for
//!   (`cache.render`) makes the pictures of clips; asked with `span`, the spans of the frames
//!   between its In and its Out, or of the whole timeline, whatever the mode and the marks
//!   ([`asked`]).
//! - **How.** The whole frame as an export draws it (`crate::render::scene_told`), with the
//!   renderer's own compositor, which waits for its pipelines: a picture cut from another
//!   timeline is so drawn as it should be, inside too, where the monitor does not write it. Its
//!   canvas is read back once every layer is on it, and written lossless, as [`Kind::Span`]; a
//!   frame drawn with a stand-in for what a model makes is dropped first, never written.
//! - **Kept.** The keys of those frames are among those that the timelines ask for ([`live`]):
//!   `cache.clean` does not delete them, and room is made of others first.
//! - **Slow runs** ([`Slow`], Smart's rule of the research's §6.1). In Smart mode, besides, the
//!   runs of frames that the timeline monitor drew late while playing, [`SLOW_RUN`] and more of
//!   them close together, each still showing what it showed then: after everything else. A
//!   frame drawn late was slow by itself, so it is not measured again (as a clip drawn late is
//!   taken as heavy at once). They are kept for the session, and banded as the frames marked.
//! - **Asked for** ([`Asked`]). The frames that jobs asked to cache as spans are wanted for the
//!   session as the frames marked are: banded, made again in the background where an edit
//!   changed them (after the slow runs, where the mode is not off), and kept from cleaning.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use columbina_cache::{gate, Index, Key, Kind, Reader};
use columbina_compose::{Read as Given, ReadBack};
use columbina_model::project::TrackKind;
use columbina_model::Project;

use super::bands::Band;
use super::job::Ask;
use super::{Drawn, Due, Halt, Maker};
use crate::play::cache::span::key_of;
use crate::play::cache::{Made, Marks, Mode, Table};
use crate::video_ai::draw::Wanted;

/// The frames of the spans of the timeline of `table`, of `project` whose settings `marks` reads,
/// that the work done unasked makes and `index` lacks: the nearest the frame `playhead` first,
/// of two as near the earlier first. Each is a [`Due`] of no layers and of the key of its span.
#[must_use]
pub(crate) fn plan(
    table: &Table,
    project: &Project,
    marks: &dyn Marks,
    index: &Index,
    playhead: i64,
) -> Vec<Due> {
    if marks.mode(project) == Mode::None {
        return Vec::new();
    }
    let mut frames: Vec<(i64, Key)> = Vec::new();
    for &(from, to) in table.spans().marked() {
        for frame in from.max(0)..to {
            let Some(key) = key_of(table, frame) else {
                continue;
            };
            if !gate::cached(index, key, Reader::Player) {
                frames.push((frame, key));
            }
        }
    }
    frames.sort_by_key(|&(frame, _)| (frame.abs_diff(playhead), frame));
    // A frame that two clips marked lie over is made once.
    frames.dedup();
    frames
        .into_iter()
        .map(|(frame, key)| Due {
            frame,
            layers: Vec::new(),
            span: Some(key),
        })
        .collect()
}

/// The frames from `from` to the one before `to` (from the first frame, and to the last, where
/// either is none) of the timeline of `table`, of `project`, that a clip of picture of a track
/// that is on lies over: as runs from the first of them to the one after the last, in order,
/// none lying over another.
#[must_use]
pub(crate) fn covered(
    table: &Table,
    project: &Project,
    from: Option<i64>,
    to: Option<i64>,
) -> Vec<(i64, i64)> {
    let Some(timeline) = project.timelines.get(table.timeline()) else {
        return Vec::new();
    };
    let mut clips: Vec<(i64, i64)> = timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video && track.enabled)
        .flat_map(|track| &track.clips)
        .filter(|clip| clip.enabled)
        .map(|clip| (clip.start, clip.start.saturating_add(clip.length)))
        .collect();
    clips.sort_unstable();
    let first = from.unwrap_or(0).max(0);
    let mut runs: Vec<(i64, i64)> = Vec::new();
    for (start, end) in clips {
        let start = start.max(first);
        let end = to.map_or(end, |to| end.min(to));
        if start >= end {
            continue;
        }
        if let Some(last) = runs.last_mut().filter(|last| start <= last.1) {
            last.1 = last.1.max(end);
        } else {
            runs.push((start, end));
        }
    }
    runs
}

/// The frames of the spans of the timeline of `table`, of `project`, that a job asked with
/// `span` makes, and `index` lacks: those from the frame `ask.from` to the one before `ask.to`
/// that a clip of picture lies over ([`covered`]), and over which no clip of camera raw may be
/// seen; in the order of the timeline. Each is a [`Due`] of no layers and of the key of its span.
/// The mode of the cache and the marks of the clips have no say: the user asked for them.
#[must_use]
pub(crate) fn asked(table: &Table, project: &Project, index: &Index, ask: &Ask) -> Vec<Due> {
    covered(table, project, ask.from, ask.to)
        .into_iter()
        .flat_map(|(from, to)| from..to)
        .filter_map(|frame| key_of(table, frame).map(|key| (frame, key)))
        .filter(|(_, key)| !gate::cached(index, *key, Reader::Player))
        .map(|(frame, key)| Due {
            frame,
            layers: Vec::new(),
            span: Some(key),
        })
        .collect()
}

/// The most asks of spans that are kept ([`Asked`]): past it, the first asked are let go.
pub(crate) const MOST_ASKED: usize = 256;

/// The frames that jobs asked to cache as spans (`cache.render` with `span`), of each timeline by
/// its id, kept for the session: what the cache wants besides the frames of the clips marked
/// Render Cache Color Output, and as those are, banded, made again in the background where an
/// edit changed them (where the mode is not off), and kept from cleaning.
#[derive(Debug, Default)]
pub(crate) struct Asked {
    /// Each ask: the id of its timeline, and the frames of it from `from` to the one before `to`,
    /// as [`covered`] takes them.
    asks: Vec<(String, Option<i64>, Option<i64>)>,
    version: u64,
}

impl Asked {
    /// The frames from `from` to the one before `to` of the timeline `timeline` were asked for.
    pub(crate) fn add(&mut self, timeline: &str, from: Option<i64>, to: Option<i64>) {
        self.asks.push((timeline.to_owned(), from, to));
        if self.asks.len() > MOST_ASKED {
            self.asks.remove(0);
        }
        self.version += 1;
    }

    /// What changes whenever frames are asked for anew.
    #[must_use]
    pub(crate) const fn version(&self) -> u64 {
        self.version
    }

    /// The frames asked for of the timeline of `table`, of `project`, that a clip of picture lies
    /// over, as runs from the first of them to the one after the last.
    #[must_use]
    pub(crate) fn runs(&self, table: &Table, project: &Project) -> Vec<(i64, i64)> {
        let Some(timeline) = project.timelines.get(table.timeline()) else {
            return Vec::new();
        };
        self.asks
            .iter()
            .filter(|(id, _, _)| *id == timeline.id)
            .flat_map(|&(_, from, to)| covered(table, project, from, to))
            .collect()
    }
}

/// The keys of the spans of the timeline of `table` that the clips marked Render Cache Color
/// Output ask for: what that timeline asks of the cache besides the pictures of clips.
#[must_use]
pub(crate) fn live(table: &Table) -> Vec<Key> {
    table
        .spans()
        .marked()
        .iter()
        .flat_map(|&(from, to)| from.max(0)..to)
        .filter_map(|frame| key_of(table, frame))
        .collect()
}

/// How far apart two frames that the monitor drew late may be and still be of one slow run: a
/// monitor that plays late shows frames apart.
pub(crate) const GAP: i64 = 4;

/// How many frames drawn late close together make a run slow: the research's "several frames"
/// (§6.1), a guess until it is measured on a quiet machine.
pub(crate) const SLOW_RUN: usize = 3;

/// The most frames drawn late that are kept: past it, those first on the timeline are let go.
pub(crate) const MOST_SLOW: usize = 1 << 16;

/// The frames of the timeline shown that the monitor drew late while playing, each with the key
/// of its span as it was then (`crate::play::cache::Hub::late_span`): what Smart keeps as spans
/// besides the frames marked. Kept for the session.
#[derive(Debug, Default)]
pub(crate) struct Slow {
    frames: BTreeMap<i64, Key>,
    version: u64,
}

impl Slow {
    /// The frame `frame`, whose span has the key `key`, was drawn late while playing.
    pub(crate) fn late(&mut self, frame: i64, key: Key) {
        if self.frames.insert(frame, key) != Some(key) {
            self.version += 1;
        }
        while self.frames.len() > MOST_SLOW {
            self.frames.pop_first();
        }
    }

    /// What changes whenever a frame is told late anew.
    #[must_use]
    pub(crate) const fn version(&self) -> u64 {
        self.version
    }

    /// The slow runs of the timeline of `table`: of [`SLOW_RUN`] frames drawn late and more,
    /// each less than [`GAP`] after the one before and still showing what it showed then (the
    /// key of its span is the same); from the first of them to the one after the last, the
    /// frames between them too.
    #[must_use]
    pub(crate) fn runs(&self, table: &Table) -> Vec<(i64, i64)> {
        let mut runs = Vec::new();
        // The run being made: its first frame, its last, and how many were drawn late.
        let mut run: Option<(i64, i64, usize)> = None;
        for (&frame, &key) in &self.frames {
            let same = key_of(table, frame) == Some(key);
            let goes_on = run.is_some_and(|(_, last, _)| same && frame - last < GAP);
            if goes_on {
                run = run.map(|(from, _, count)| (from, frame, count + 1));
            } else {
                closed(run.take(), &mut runs);
                run = same.then_some((frame, frame, 1));
            }
        }
        closed(run, &mut runs);
        runs
    }
}

/// `run`, a run of frames drawn late (its first, its last, how many), put among `runs` where it
/// has [`SLOW_RUN`] of them.
fn closed(run: Option<(i64, i64, usize)>, runs: &mut Vec<(i64, i64)>) {
    if let Some((from, last, _)) = run.filter(|&(_, _, count)| count >= SLOW_RUN) {
        runs.push((from, last + 1));
    }
}

/// The keys of the spans of the frames of `runs`, slow runs of the timeline of `table`.
#[must_use]
pub(crate) fn keys_of_runs(table: &Table, runs: &[(i64, i64)]) -> Vec<Key> {
    runs.iter()
        .flat_map(|&(from, to)| from.max(0)..to)
        .filter_map(|frame| key_of(table, frame))
        .collect()
}

/// `due` with, after what it has, the frames of `runs`, the slow runs of the timeline of
/// `table`, that `index` lacks and `due` does not have, the nearest the frame `playhead` first:
/// only in Smart mode of `project`, whose settings `marks` reads.
pub(crate) fn add_slow(
    due: &mut Vec<Due>,
    table: &Table,
    project: &Project,
    marks: &dyn Marks,
    index: &Index,
    playhead: i64,
    runs: &[(i64, i64)],
) {
    if marks.mode(project) != Mode::Smart {
        return;
    }
    add_runs(due, table, index, playhead, runs);
}

/// `due` with, after what it has, the frames of `runs`, the frames of the timeline of `table`
/// that jobs asked to cache as spans ([`Asked::runs`]), that `index` lacks and `due` does not
/// have, the nearest the frame `playhead` first: where the mode of `project`, whose settings
/// `marks` reads, is not off. So what the user asked for is made again where an edit changed it.
pub(crate) fn add_asked(
    due: &mut Vec<Due>,
    table: &Table,
    project: &Project,
    marks: &dyn Marks,
    index: &Index,
    playhead: i64,
    runs: &[(i64, i64)],
) {
    if marks.mode(project) == Mode::None {
        return;
    }
    add_runs(due, table, index, playhead, runs);
}

/// `due` with, after what it has, the frames of `runs` of the timeline of `table` that `index`
/// lacks and `due` does not have, the nearest the frame `playhead` first.
fn add_runs(due: &mut Vec<Due>, table: &Table, index: &Index, playhead: i64, runs: &[(i64, i64)]) {
    let planned: HashSet<Key> = due.iter().filter_map(|due| due.span).collect();
    let mut frames: Vec<(i64, Key)> = runs
        .iter()
        .flat_map(|&(from, to)| from.max(0)..to)
        .filter_map(|frame| key_of(table, frame).map(|key| (frame, key)))
        .filter(|(_, key)| !planned.contains(key) && !gate::cached(index, *key, Reader::Player))
        .collect();
    frames.sort_by_key(|&(frame, _)| (frame.abs_diff(playhead), frame));
    frames.dedup();
    due.extend(frames.into_iter().map(|(frame, key)| Due {
        frame,
        layers: Vec::new(),
        span: Some(key),
    }));
}

/// `bands`, the runs of the band of spans of the timeline of `table`, without the frames where a
/// clip of camera raw may be seen: they are never kept as spans, and no band is drawn over them.
#[must_use]
pub(crate) fn without_raw(bands: Vec<Band>, table: &Table) -> Vec<Band> {
    let spans = table.spans();
    let mut kept = Vec::new();
    for band in bands {
        let mut from = band.from;
        for frame in band.from..band.to {
            if spans.is_raw(frame) {
                if from < frame {
                    kept.push(Band {
                        from,
                        to: frame,
                        cached: band.cached,
                    });
                }
                from = frame + 1;
            }
        }
        if from < band.to {
            kept.push(Band {
                from,
                to: band.to,
                cached: band.cached,
            });
        }
    }
    kept
}

impl Maker {
    /// The canvas of the frame `frame` of the timeline of `made` once every layer is on it, made
    /// of its project and read back, as the span whose key is `key`. `stop` is asked before the
    /// pictures are read, before the frame is drawn, and before the canvas is copied off the
    /// card: where it says so, the frame is dropped. Nothing is made where the key of the span
    /// of the frame is no longer `key`. What models make is drawn for `wanted` (video spec
    /// §10.6): a frame of a stand-in is dropped before its canvas is read back.
    ///
    /// # Errors
    /// [`Halt::Stopped`] where `stop` said so; [`Halt::Failed`] where the frame could not be
    /// drawn; [`Halt::Provisional`] where it was drawn with a stand-in for what a model makes.
    pub(crate) fn make_span(
        &mut self,
        made: &Made,
        frame: i64,
        key: Key,
        stop: &dyn Fn() -> bool,
        wanted: Wanted,
    ) -> Result<Vec<Drawn>, Halt> {
        let started = Instant::now();
        let project = &made.project;
        let at = made.table.timeline();
        let timeline = project
            .timelines
            .get(at)
            .ok_or_else(|| Halt::Failed("the timeline is gone".into()))?;
        if key_of(&made.table, frame) != Some(key) {
            return Ok(Vec::new());
        }
        if stop() {
            return Err(Halt::Stopped);
        }
        let graphics = Arc::clone(&self.graphics);
        let drawing = self.drawing((timeline.width, timeline.height))?;
        drawing.drawing_for(wanted);
        let mut told = crate::render::scene_told(project, timeline, frame, &drawing.sources)
            .map_err(Halt::Failed)?;
        drawing.grading.update(&drawing.gpu, project, at);
        let pending = told.grade(project, &drawing.grading, frame);
        if told.provisional || pending {
            return Err(Halt::Provisional);
        }
        {
            let _turn = graphics.background_turn();
            if stop() {
                return Err(Halt::Stopped);
            }
            drawing.compositor.read_back(ReadBack {
                layers: Vec::new(),
                canvas: true,
            });
            drawing
                .compositor
                .render(&told.scene, &drawing.target)
                .map_err(|error| Halt::Failed(error.to_string()))?;
        }
        let mut drawn = Vec::new();
        for reading in drawing.compositor.readings() {
            if !matches!(reading.read, Given::Canvas) {
                continue;
            }
            if stop() {
                return Err(Halt::Stopped);
            }
            let ready = reading
                .wait()
                .map_err(|error| Halt::Failed(error.to_string()))?;
            drawn.push(Drawn {
                clip: String::new(),
                key,
                kind: Kind::Span,
                ready,
                took: started.elapsed(),
            });
        }
        Ok(drawn)
    }
}

#[cfg(test)]
mod tests {
    //! What the renderer plans and writes of spans, the band of spans, and the keys of spans
    //! that the timelines ask for (none of these needs a card); and, where there is an adapter,
    //! what it makes and writes (else those tests are skipped, unless `COLUMBINA_REQUIRE_GPU`
    //! is 1).
    //!
    //! Bounds that are guesses until run: how long the renderer is waited for ([`WAITED`]) and
    //! watched doing nothing ([`IDLE`]).

    use std::path::Path;
    use std::sync::Mutex;
    use std::time::Duration;

    use columbina_cache::key::Memo;
    use columbina_cache::{Budget, Engine as Card, Entry, Format, Store, Volume};
    use columbina_lut::Roots;
    use columbina_model::fusion::{
        Composition, Input, Kind as NodeKind, Link, Node, NodeKind as Params,
    };
    use columbina_model::project::{Clip, Source as ClipSource, Track, TrackKind};
    use columbina_model::render_cache::{CacheMode, Mark as Marked};
    use columbina_model::{Rgba, Time};
    use serde_json::Value;

    use super::*;
    use crate::background::Permit;
    use crate::cache_render::smart::Heavy;
    use crate::cache_render::{
        bands_of, live_of, plan as plan_all, Hub, Looks, Renderer, Setup, Wanting,
    };
    use crate::cache_room::ProjectMarks;
    use crate::gpu::Graphics;
    use crate::grading::LutPlaces;
    use crate::play::cache::Hub as _;

    /// How long the renderer is waited for (a guess until run).
    const WAITED: Duration = Duration::from_secs(30);

    /// How long the renderer is watched doing nothing where it is to do nothing (a guess until
    /// run).
    const IDLE: Duration = Duration::from_millis(1500);

    /// The largest side of a texture that the keys of these tests are made for.
    const MOST: u32 = 8192;

    /// A volume that has room.
    struct Roomy;

    impl Volume for Roomy {
        fn free_bytes(&self, _dir: &Path) -> std::io::Result<u64> {
            Ok(u64::MAX / 4)
        }
    }

    /// A clip of `rgba` from `start`, 20 frames long.
    fn coloured(id: &str, rgba: [u8; 4], start: i64) -> Clip {
        Clip::new(id, ClipSource::Color { color: Rgba(rgba) }, start, 20)
    }

    /// A composition that lays the picture of its clip over a blue Background by half.
    fn over_blue() -> Composition {
        let mut behind = Node::new("bg", NodeKind::Background);
        if let Params::Background(background) = &mut behind.kind {
            background.color.b = 1.0.into();
        }
        let mut over = Node::new("over", NodeKind::Merge);
        if let Params::Merge(merge) = &mut over.kind {
            merge.blend = 0.5.into();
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

    /// t1 of 64 × 36: on V1, c1 orange over the frames 0 to 19 and c2 teal over 20 to 39, c2
    /// marked Render Cache Color Output; on V2, c3 over 10 to 29, made smaller, composed over
    /// blue and marked Render Cache Fusion Output On. The cache in User mode, which caches no
    /// composition of itself.
    fn project_of() -> Project {
        let mut project = Project::sample();
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = (64, 36);
        let mut c2 = coloured("c2", [40, 150, 170, 255], 20);
        c2.cache.color_output = true;
        let mut c3 = coloured("c3", [90, 90, 90, 255], 10);
        c3.fusion = Some(over_blue());
        c3.transform.scale = 0.5.into();
        c3.cache.fusion_output = Marked::On;
        timeline.tracks = columbina_model::shared::shared(vec![
            Track::new("V1", TrackKind::Video)
                .with_clips(vec![coloured("c1", [200, 110, 40, 255], 0), c2]),
            Track::new("V2", TrackKind::Video).with_clips(vec![c3]),
        ]);
        project.cache.mode = CacheMode::User;
        project.cache.user_fusion_effects = false;
        project
    }

    /// The clip `id` of the timeline of `project`.
    fn clip_mut<'a>(project: &'a mut Project, id: &str) -> &'a mut Clip {
        project.timelines[0]
            .tracks
            .iter_mut()
            .flat_map(|track| track.clips.iter_mut())
            .find(|clip| clip.id == id)
            .unwrap()
    }

    /// What the thread of the keys would hand on of `project`, drawn as on a software adapter.
    fn made_of(project: &Project) -> Made {
        let project = Arc::new(project.clone());
        let roots = Roots {
            project: None,
            library: Vec::new(),
        };
        let engine = Card::of_this_build(true);
        let table = Table::of_timeline(&project, 0, (engine, MOST), &roots, &mut Memo::default())
            .expect("the timeline is there");
        Made {
            table: Arc::new(table),
            project,
            engine,
            most: MOST,
            roots,
        }
    }

    /// A store in `dir`.
    fn store_in(dir: &Path) -> Arc<Mutex<Store>> {
        Arc::new(Mutex::new(Store::open(dir, Budget::default()).unwrap()))
    }

    /// An entry of a few bytes written for the span `key`.
    fn put(store: &Mutex<Store>, key: Key) {
        let frames = [key];
        let entry = Entry {
            key,
            kind: Kind::Span,
            format: Format::Lossless,
            frames: &frames,
            payload: &[1, 2, 3],
        };
        store
            .lock()
            .unwrap()
            .write(&entry, &Roomy, &|_| true)
            .unwrap();
    }

    /// The key of the span of `frame` in `made`.
    fn span_of(made: &Made, frame: i64) -> Key {
        key_of(&made.table, frame).unwrap()
    }

    /// What the work done unasked plans of `project` with `store`, the playhead at `playhead`.
    fn planned(project: &Project, store: &Mutex<Store>, playhead: i64) -> Vec<Due> {
        let made = made_of(project);
        let store = store.lock().unwrap();
        let heavy = Heavy::default();
        plan_all(
            &made.table,
            &made.project,
            &ProjectMarks,
            store.index(),
            playhead,
            &Wanting::Background(&heavy),
        )
    }

    #[test]
    fn the_renderer_plans_the_spans_of_the_clips_marked_after_the_pictures_of_clips() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        let project = project_of();
        let made = made_of(&project);
        let due = planned(&project, &store, 25);
        assert_eq!(due.len(), 40);
        // The pictures of c3 first, the nearest the playhead first.
        assert!(due[..20]
            .iter()
            .all(|due| due.span.is_none() && due.layers.len() == 1 && due.layers[0].0 == "c3"));
        assert_eq!(due[0].frame, 25);
        // Then the spans of the frames that c2 lies over, and of none of those of c1.
        let spans: Vec<i64> = due[20..].iter().map(|due| due.frame).collect();
        assert_eq!(spans[..5], [25, 24, 26, 23, 27]);
        let mut sorted = spans.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (20..40).collect::<Vec<i64>>());
        assert!(due[20..]
            .iter()
            .all(|due| due.layers.is_empty() && due.span == Some(span_of(&made, due.frame))));

        // What the store has is not made again.
        put(&store, span_of(&made, 25));
        let due = planned(&project, &store, 25);
        assert_eq!(due.iter().filter(|due| due.span.is_some()).count(), 19);
    }

    #[test]
    fn the_renderer_plans_spans_only_of_clips_marked_and_none_with_the_cache_off() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        let mut unmarked = project_of();
        clip_mut(&mut unmarked, "c2").cache.color_output = false;
        assert!(planned(&unmarked, &store, 0)
            .iter()
            .all(|due| due.span.is_none()));
        // In Smart mode as in User mode.
        let mut smart = project_of();
        smart.cache.mode = CacheMode::Smart;
        let spans = planned(&smart, &store, 0)
            .iter()
            .filter(|due| due.span.is_some())
            .count();
        assert_eq!(spans, 20);
        let mut off = project_of();
        off.cache.mode = CacheMode::Off;
        assert_eq!(planned(&off, &store, 0), [] as [Due; 0]);
    }

    #[test]
    fn the_span_band_turns_blue_where_the_spans_are_in_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        let project = project_of();
        let made = made_of(&project);
        let banded = |store: &Mutex<Store>| {
            let store = store.lock().unwrap();
            bands_of(&made, &ProjectMarks, &Heavy::default(), store.index(), &[]).span
        };
        let band = |from, to, cached| Band { from, to, cached };
        assert_eq!(banded(&store), [band(20, 40, false)]);
        for frame in 20..30 {
            put(&store, span_of(&made, frame));
        }
        assert_eq!(banded(&store), [band(20, 30, true), band(30, 40, false)]);
        // An edit of a layer of those frames turns them red; undone, blue again.
        let mut edited = project.clone();
        clip_mut(&mut edited, "c3").fusion = None;
        let edited = made_of(&edited);
        let red = bands_of(
            &edited,
            &ProjectMarks,
            &Heavy::default(),
            store.lock().unwrap().index(),
            &[],
        );
        assert_eq!(red.span, [band(20, 40, false)]);
        assert_eq!(banded(&store), [band(20, 30, true), band(30, 40, false)]);
    }

    #[test]
    fn no_span_is_planned_nor_banded_where_a_clip_of_camera_raw_may_be_seen() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        let mut project = project_of();
        // c4, of media that a source of camera raw read, over the frames 40 to 49, marked.
        project.media[0].read_by = Some("fake".into());
        let start = Time {
            ticks: 0,
            scale: project.media[0].facts.duration.scale,
        };
        let mut raw = Clip::of_media("c4", "m1", start, 40, 10);
        raw.cache.color_output = true;
        project.timelines[0].tracks[0].clips.push(raw.into());
        let spans: Vec<i64> = planned(&project, &store, 0)
            .iter()
            .filter(|due| due.span.is_some())
            .map(|due| due.frame)
            .collect();
        let mut sorted = spans.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (20..40).collect::<Vec<i64>>());
        let made = made_of(&project);
        let bands = bands_of(
            &made,
            &ProjectMarks,
            &Heavy::default(),
            store.lock().unwrap().index(),
            &[],
        );
        assert_eq!(
            bands.span,
            [Band {
                from: 20,
                to: 40,
                cached: false
            }]
        );
        assert_eq!(live(&made.table).len(), 20);
    }

    #[test]
    fn frames_drawn_late_close_together_and_unchanged_make_a_slow_run() {
        let project = project_of();
        let made = made_of(&project);
        let mut slow = Slow::default();
        // 5, 6 and 9 close together; 30 and 31 too few; 50 to 52 shown otherwise since.
        for frame in [5, 6, 9, 30, 31] {
            slow.late(frame, span_of(&made, frame));
        }
        for frame in [50, 51, 52] {
            slow.late(frame, Key::from_bytes([7; 16]));
        }
        assert_eq!(slow.runs(&made.table), [(5, 10)]);
        // A frame of the run that shows something else since breaks it.
        let mut edited = project.clone();
        clip_mut(&mut edited, "c1").fusion = Some(over_blue());
        assert_eq!(slow.runs(&made_of(&edited).table), [] as [(i64, i64); 0]);
        // Told again as it was, nothing changes.
        let version = slow.version();
        slow.late(5, span_of(&made, 5));
        assert_eq!(slow.version(), version);
    }

    #[test]
    fn smart_plans_and_bands_the_slow_runs_after_everything_else_and_user_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        let mut project = project_of();
        project.cache.mode = CacheMode::Smart;
        let made = made_of(&project);
        let runs = [(2, 6)];
        let mut due = planned(&project, &store, 0);
        let before = due.len();
        span_add(&mut due, &made, &store, &runs);
        let added: Vec<i64> = due[before..].iter().map(|due| due.frame).collect();
        assert_eq!(added, [2, 3, 4, 5]);
        assert!(due[before..]
            .iter()
            .all(|due| due.span == Some(span_of(&made, due.frame))));
        let banded = bands_of(
            &made,
            &ProjectMarks,
            &Heavy::default(),
            store.lock().unwrap().index(),
            &runs,
        );
        assert_eq!(
            banded.span,
            [
                Band {
                    from: 2,
                    to: 6,
                    cached: false
                },
                Band {
                    from: 20,
                    to: 40,
                    cached: false
                }
            ]
        );
        // In User mode, the frames marked alone.
        let user = made_of(&project_of());
        let mut due = Vec::new();
        span_add(&mut due, &user, &store, &runs);
        assert_eq!(due, [] as [Due; 0]);
    }

    /// `due` with the slow runs `runs` of `made` added, as the renderer adds them.
    fn span_add(due: &mut Vec<Due>, made: &Made, store: &Mutex<Store>, runs: &[(i64, i64)]) {
        let store = store.lock().unwrap();
        add_slow(
            due,
            &made.table,
            &made.project,
            &ProjectMarks,
            store.index(),
            0,
            runs,
        );
    }

    #[test]
    fn the_keys_of_the_spans_marked_are_among_those_that_the_timelines_ask_for() {
        let project = project_of();
        let made = made_of(&project);
        let asked = live_of(&made, &made.project);
        assert!((20..40).all(|frame| asked.contains(&span_of(&made, frame))));
        assert!((0..20).all(|frame| !asked.contains(&span_of(&made, frame))));
    }

    #[test]
    fn a_span_is_made_as_the_canvas_of_its_frame_and_dropped_where_it_must_stop() {
        if columbina_compose::gpu_for_tests().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let made = made_of(&project_of());
        let mut maker = Maker::new(Graphics::new(), LutPlaces::with_library(dir.path(), vec![]));
        let due = Due {
            frame: 25,
            layers: Vec::new(),
            span: Some(span_of(&made, 25)),
        };
        assert_eq!(maker.make(&made, &due, &|| true).err(), Some(Halt::Stopped));
        let drawn = maker.make(&made, &due, &|| false).unwrap();
        let Ok([canvas]) = <[Drawn; 1]>::try_from(drawn) else {
            panic!("one canvas is made");
        };
        assert_eq!(canvas.key, span_of(&made, 25));
        assert_eq!(canvas.kind, Kind::Span);
        assert_eq!((canvas.ready.width, canvas.ready.height), (64, 36));
        assert!(canvas.ready.is_opaque());
        // A key that the frame no longer has is not made.
        let stale = Due {
            span: Some(span_of(&made, 26)),
            ..due
        };
        assert_eq!(maker.make(&made, &stale, &|| false).unwrap().len(), 0);
    }

    #[test]
    fn the_renderer_writes_spans_only_of_the_frames_of_clips_marked_in_user_mode() {
        if columbina_compose::gpu_for_tests().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(&dir.path().join("cache"));
        let hub = Hub::new(Arc::new(ProjectMarks), Arc::new(|_: &str, _: &Value| {}));
        let permit = Permit::new();
        let render = Renderer::start(Setup {
            hub: Arc::clone(&hub),
            store: Arc::clone(&store),
            volume: Arc::new(Roomy),
            permit: permit.clone(),
            graphics: Graphics::new(),
            luts: LutPlaces::with_library(dir.path(), vec![]),
            video: crate::video_ai::Hooks::default(),
            looks: Looks {
                playhead: Box::new(|| Some(0)),
                busy: Box::new(|| false),
            },
        });
        // c3 is not marked: the spans of c2 alone are made.
        let mut project = project_of();
        clip_mut(&mut project, "c3").cache.fusion_output = Marked::Auto;
        let made = made_of(&project);
        hub.made(made.clone());
        permit.told(Instant::now(), true, Duration::from_secs(10));
        let until = Instant::now() + WAITED;
        while store.lock().unwrap().index().records().count() < 20 {
            assert!(Instant::now() < until, "20 spans written");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(IDLE);
        let held = store.lock().unwrap();
        let mut written: Vec<Key> = held.index().records().map(|record| record.key).collect();
        assert!(held
            .index()
            .records()
            .all(|record| record.kind == Kind::Span && record.format == Format::Lossless));
        drop(held);
        let mut wanted: Vec<Key> = (20..40).map(|frame| span_of(&made, frame)).collect();
        written.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(written, wanted);
        render.stop();
    }

    /// What a job asked with `span` plans of `project` with `store`: the frames of its spans.
    fn asked_of(project: &Project, store: &Mutex<Store>, ask: &Ask) -> Vec<Due> {
        let made = made_of(project);
        let store = store.lock().unwrap();
        plan_all(
            &made.table,
            &made.project,
            &ProjectMarks,
            store.index(),
            0,
            &Wanting::Asked(ask),
        )
    }

    /// The frames of `due`, in their order.
    fn frames_of(due: &[Due]) -> Vec<i64> {
        due.iter().map(|due| due.frame).collect()
    }

    /// A job that asks for the spans of the frames from `from` to the one before `to`.
    fn spans_between(from: Option<i64>, to: Option<i64>) -> Ask {
        Ask {
            clips: None,
            from,
            to,
            span: true,
        }
    }

    #[test]
    fn a_job_asked_for_spans_plans_the_frames_between_in_and_out_that_a_clip_lies_over_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        // The cache off, and no clip marked: what the user asks for is made all the same.
        let mut project = project_of();
        project.cache.mode = CacheMode::Off;
        clip_mut(&mut project, "c2").cache.color_output = false;
        // c2 from 45 on: nothing lies over the frames 30 to 44.
        clip_mut(&mut project, "c2").start = 45;
        let made = made_of(&project);

        let due = asked_of(&project, &store, &spans_between(Some(5), Some(50)));
        let wanted: Vec<i64> = (5..30).chain(45..50).collect();
        assert_eq!(frames_of(&due), wanted);
        assert!(due
            .iter()
            .all(|due| due.layers.is_empty() && due.span == Some(span_of(&made, due.frame))));

        // Neither In nor Out: the whole timeline; an In alone: from it to the end.
        let whole: Vec<i64> = (0..30).chain(45..65).collect();
        assert_eq!(
            frames_of(&asked_of(&project, &store, &spans_between(None, None))),
            whole
        );
        let from_in: Vec<i64> = (50..65).collect();
        assert_eq!(
            frames_of(&asked_of(&project, &store, &spans_between(Some(50), None))),
            from_in
        );

        // What the store has is not made again.
        put(&store, span_of(&made, 6));
        let due = asked_of(&project, &store, &spans_between(Some(5), Some(10)));
        assert_eq!(frames_of(&due), [5, 7, 8, 9]);

        // A track that is off shows nothing: the frames that only its clips lie over are left.
        project.timelines[0].tracks[1].enabled = false;
        let due = asked_of(&project, &store, &spans_between(Some(15), Some(30)));
        assert_eq!(frames_of(&due), [15, 16, 17, 18, 19]);
    }

    #[test]
    fn a_job_asked_for_spans_leaves_out_the_frames_where_camera_raw_may_be_seen() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        let mut project = project_of();
        project.media[0].read_by = Some("fake".into());
        let start = Time {
            ticks: 0,
            scale: project.media[0].facts.duration.scale,
        };
        project.timelines[0].tracks[0]
            .clips
            .push(Clip::of_media("c4", "m1", start, 40, 10).into());
        let due = asked_of(&project, &store, &spans_between(Some(35), None));
        assert_eq!(frames_of(&due), [35, 36, 37, 38, 39]);
    }

    #[test]
    fn a_job_asked_for_spans_writes_them_lossless_as_the_users_while_the_user_works() {
        if columbina_compose::gpu_for_tests().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(&dir.path().join("cache"));
        let told: Arc<Mutex<Vec<Value>>> = Arc::default();
        let hub = Hub::new(Arc::new(ProjectMarks), {
            let told = Arc::clone(&told);
            Arc::new(move |method: &str, params: &Value| {
                if method == "cache.progress" {
                    told.lock().unwrap().push(params.clone());
                }
            })
        });
        // The window is in front and the user works: work unasked would wait, a job does not.
        let permit = Permit::new();
        permit.told(Instant::now(), true, Duration::ZERO);
        let render = Renderer::start(Setup {
            hub: Arc::clone(&hub),
            store: Arc::clone(&store),
            volume: Arc::new(Roomy),
            permit: permit.clone(),
            graphics: Graphics::new(),
            luts: LutPlaces::with_library(dir.path(), vec![]),
            video: crate::video_ai::Hooks::default(),
            looks: Looks {
                playhead: Box::new(|| Some(0)),
                busy: Box::new(|| false),
            },
        });
        let mut project = project_of();
        project.cache.mode = CacheMode::Off;
        let made = made_of(&project);
        hub.made(made.clone());
        hub.ask(spans_between(Some(15), Some(25))).unwrap();
        let until = Instant::now() + WAITED;
        while hub.job().is_some_and(|job| !job.state.ended()) {
            assert!(Instant::now() < until, "the job ends");
            std::thread::sleep(Duration::from_millis(5));
        }
        let job = hub.job().unwrap();
        assert_eq!(
            (job.state, job.done, job.total),
            (super::super::job::State::Done, 10, Some(10))
        );
        let held = store.lock().unwrap();
        assert!(held
            .index()
            .records()
            .all(|record| record.kind == Kind::User && record.format == Format::Lossless));
        let mut written: Vec<Key> = held.index().records().map(|record| record.key).collect();
        drop(held);
        let mut wanted: Vec<Key> = (15..25).map(|frame| span_of(&made, frame)).collect();
        written.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(written, wanted);
        let last = told.lock().unwrap().last().cloned();
        assert_eq!(
            last,
            Some(
                serde_json::json!({"job": "cache-1", "state": "done", "done": 10, "total": 10, "message": null})
            )
        );
        render.stop();
    }

    #[test]
    fn the_frames_that_clips_lie_over_are_runs_cut_to_in_and_out() {
        let mut project = project_of();
        // On V1 c1 over 0 to 19 and c2 over 45 to 64; on V2 c3 over 10 to 29.
        clip_mut(&mut project, "c2").start = 45;
        let made = made_of(&project);
        let table = &made.table;
        assert_eq!(
            covered(table, &made.project, None, None),
            [(0, 30), (45, 65)]
        );
        assert_eq!(
            covered(table, &made.project, Some(25), Some(50)),
            [(25, 30), (45, 50)]
        );
        assert_eq!(
            covered(table, &made.project, Some(30), Some(45)),
            [] as [(i64, i64); 0]
        );
    }

    #[test]
    fn spans_asked_for_are_banded_kept_and_made_again_as_the_frames_marked_are() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        // No clip marked: only what is asked for is wanted of spans.
        let mut project = project_of();
        clip_mut(&mut project, "c2").cache.color_output = false;
        let made = made_of(&project);
        let hub = Hub::new(Arc::new(ProjectMarks), Arc::new(|_: &str, _: &Value| {}));
        // Asked before the keys of a timeline are known: of no timeline, so not kept.
        hub.ask(spans_between(Some(0), Some(5))).unwrap();
        assert_eq!(
            hub.asked_runs(&made.table, &made.project).0,
            [] as [(i64, i64); 0]
        );
        hub.cancel("cache-1").unwrap();
        hub.made(made.clone());
        let before = hub.asked_version();
        hub.ask(spans_between(Some(5), Some(15))).unwrap();
        let (runs, version) = hub.asked_runs(&made.table, &made.project);
        assert_eq!(runs, [(5, 15)]);
        assert_ne!(version, before);

        // Banded: blue where the store has them, red where it lacks them; nothing with the cache
        // off.
        put(&store, span_of(&made, 5));
        let band = |from, to, cached| Band { from, to, cached };
        let banded = |project: &Project| {
            let made = made_of(project);
            let store = store.lock().unwrap();
            let heavy = Heavy::default();
            crate::cache_render::bands_asked(
                &made,
                &ProjectMarks,
                &heavy,
                store.index(),
                &[],
                &runs,
            )
            .span
        };
        assert_eq!(banded(&project), [band(5, 6, true), band(6, 15, false)]);
        let mut off = project.clone();
        off.cache.mode = CacheMode::Off;
        assert_eq!(banded(&off), [] as [Band; 0]);

        // Kept from cleaning: among the keys that the timelines ask for.
        let live = hub.live(&project).unwrap();
        assert!((5..15).all(|frame| live.contains(&span_of(&made, frame))));

        // Made again in the background, the nearest the playhead first; not with the cache off.
        let mut due = Vec::new();
        let index = store.lock().unwrap();
        add_asked(
            &mut due,
            &made.table,
            &made.project,
            &ProjectMarks,
            index.index(),
            10,
            &runs,
        );
        assert_eq!(frames_of(&due)[..4], [10, 9, 11, 8]);
        assert_eq!(due.len(), 9);
        let mut none = Vec::new();
        let made_off = made_of(&off);
        add_asked(
            &mut none,
            &made_off.table,
            &made_off.project,
            &ProjectMarks,
            index.index(),
            10,
            &runs,
        );
        assert_eq!(none, [] as [Due; 0]);
    }

    #[test]
    fn no_more_asks_of_spans_are_kept_than_the_most() {
        let project = project_of();
        let made = made_of(&project);
        let mut asked = Asked::default();
        for at in 0..=i64::try_from(MOST_ASKED).unwrap() {
            asked.add("t1", Some(at % 30), Some(at % 30 + 1));
        }
        assert_eq!(asked.runs(&made.table, &made.project).len(), MOST_ASKED);
        asked.add("t2", Some(0), Some(10));
        assert_eq!(asked.runs(&made.table, &made.project).len(), MOST_ASKED - 1);
    }
}
