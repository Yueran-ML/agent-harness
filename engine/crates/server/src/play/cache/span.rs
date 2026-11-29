//! The render cache of spans as the timeline monitor reads and writes it (plan of phase 6, RC11;
//! `studio6-research-cache` §3.4 and §7.1): the picture of the timeline once every layer is on
//! it, before the grade of the timeline, the subtitles and the output transform, kept to the
//! bit ([`columbina_cache::Keys::span_frame`] is its key).
//!
//! - **Drawn from a span.** Where the store has a lossless entry of the span of the frame shown
//!   (as [`Reader::Player`] finds it), the frame is drawn by putting that canvas back
//!   (`Compositor::put_canvas`): none of its layers is read or drawn, and the grade of the
//!   timeline, the subtitles and the output transform are drawn over it as they are over the
//!   layers. The monitor draws from a span only where it shows the timeline as it is: not in the
//!   Fusion view, with Bypass Color, a Highlight or a Live Preview, nor while a colour management
//!   is being made (the research's list; the timeline monitor asks it, `spans_usable`). A wipe
//!   or a split screen compares the frame after its output transform and draws its references
//!   itself, so it takes the span as any frame does.
//! - **Not over camera raw.** A frame over which a clip of camera raw may be seen (on the
//!   timeline, or on a timeline that a clip of it is cut from), as far as a transition of its
//!   track reaches, is neither drawn from a span nor written ([`Spans`]): what develops camera
//!   raw is not in the keys yet, and the monitor develops it at the size that it shows.
//! - **Read ahead.** The entries of the spans of the frames about to be played are read into
//!   memory by a thread of their own, apart from the pictures of clips: at most [`SPAN_HELD`]
//!   canvases and [`SPAN_BYTES`] in all. The readers of the tracks read nothing of a frame whose
//!   span is in the store ([`Side::span_skip`]).
//! - **Written.** In Smart and in User mode alike, the frames that the clips marked Render Cache
//!   Color Output lie over (and in Smart mode the runs of frames drawn late while playing, which
//!   the monitor tells, [`Side::late_span`], and the renderer in the background makes): when
//!   playback stops, the frame shown, drawn exactly and of originals alone, as the timeline shows it,
//!   gives back its canvas, which the writer of the cache writes as an entry of
//!   [`columbina_cache::Kind::Span`], always lossless, since a canvas is put back only to the
//!   bit. Not of a frame that shows a clip cut from another timeline: the compositor of the
//!   monitor draws such a picture without waiting for its pipelines, and does not tell whether
//!   it drew its inside with stand-ins. The renderer in the background writes the rest
//!   (`crate::cache_render::span`).

use std::sync::{mpsc, Arc, Mutex};

use columbina_cache::{gate, Format, Index, Key, Keys, Reader, Store};
use columbina_compose::{LayerColor, Ready, Scene, SceneLayer, Source as LayerSource};
use columbina_model::footage::footage;
use columbina_model::keyframes::KeyClock;
use columbina_model::project::{Clip, Project, Source as ClipSource, Timeline, TrackKind};
use columbina_model::resolve;
use serde_json::json;

use super::{lock, lock_within_patience, read_entry, try_lock, Lookup, Mode, Side, Table};
use crate::log::log;
use crate::presentation::Origin;

/// How many canvases of spans are held in memory at most, read ahead of the frames that show
/// them: about 100 MB at 1080p (a canvas of half floats is 16.6 MB there).
pub(crate) const SPAN_HELD: usize = 6;

/// How many bytes of canvases of spans are held in memory at most: two canvases of UHD (66 MB
/// each), or [`SPAN_HELD`] of 1080p. The one read last is held whatever its size.
pub(crate) const SPAN_BYTES: usize = 160 * 1024 * 1024;

/// How deep the timelines that clips are cut from are looked into for camera raw: past it, a
/// clip is taken to be of camera raw.
const DEEPEST: usize = 8;

/// What the readers of the tracks ask of a frame: whether it is drawn from the render cache of
/// its span, so that none of its pictures is read.
pub type Spanned = Arc<dyn Fn(i64) -> bool + Send + Sync>;

/// The frames of a timeline as spans are kept of them, made with its table of keys: those that
/// the clips marked Render Cache Color Output lie over, and those over which a clip of camera
/// raw may be seen. Each is a run from its first frame to the one after its last, in no order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Spans {
    marked: Vec<(i64, i64)>,
    raw: Vec<(i64, i64)>,
}

/// Whether `frame` is in one of `runs`.
fn within(runs: &[(i64, i64)], frame: i64) -> bool {
    runs.iter().any(|&(from, to)| from <= frame && frame < to)
}

/// Whether `clip` of `project` shows camera raw: it is cut from media that a source of camera
/// raw read, or from a timeline on which such a clip is, to [`DEEPEST`] timelines deep.
fn is_raw(project: &Project, clip: &Clip, depth: usize) -> bool {
    match &clip.source {
        ClipSource::Media { media, .. } => project
            .media
            .iter()
            .any(|found| found.id == *media && found.read_by.is_some()),
        ClipSource::Nested { timeline, .. } => {
            depth >= DEEPEST
                || project
                    .timelines
                    .iter()
                    .filter(|inner| inner.id == *timeline)
                    .flat_map(|inner| &inner.tracks)
                    .filter(|track| track.kind == TrackKind::Video)
                    .flat_map(|track| &track.clips)
                    .any(|inner| is_raw(project, inner, depth + 1))
        }
        ClipSource::Title { .. } | ClipSource::Color { .. } => false,
    }
}

impl Spans {
    /// The spans of `timeline` of `project`, whose keys are `keys`.
    #[must_use]
    pub(crate) fn of(project: &Project, timeline: &Timeline, keys: &Keys) -> Spans {
        let mut spans = Spans::default();
        let tracks = timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video && track.enabled);
        for track in tracks {
            // A transition shows a clip beyond its ends, by as much as it lasts at most.
            let reach = track
                .transitions
                .iter()
                .map(|transition| transition.length.max(0))
                .max()
                .unwrap_or(0);
            for clip in track.clips.iter().filter(|clip| clip.enabled) {
                if clip.cache.color_output {
                    spans.marked.extend(keys.frames_of_clip(&clip.id));
                }
                if is_raw(project, clip, 0) {
                    let to = clip.start.saturating_add(clip.length);
                    spans
                        .raw
                        .push((clip.start.saturating_sub(reach), to.saturating_add(reach)));
                }
            }
        }
        spans
    }

    /// Whether a clip marked Render Cache Color Output lies over `frame`.
    #[must_use]
    pub(crate) fn is_marked(&self, frame: i64) -> bool {
        within(&self.marked, frame)
    }

    /// Whether a clip of camera raw may be seen at `frame`.
    #[must_use]
    pub(crate) fn is_raw(&self, frame: i64) -> bool {
        within(&self.raw, frame)
    }

    /// The frames that the clips marked Render Cache Color Output lie over.
    #[must_use]
    pub(crate) fn marked(&self) -> &[(i64, i64)] {
        &self.marked
    }
}

/// The key of the span of `frame` of the timeline of `table`, where a span may be drawn or
/// written there: none where a clip of camera raw may be seen.
#[must_use]
pub(crate) fn key_of(table: &Table, frame: i64) -> Option<Key> {
    (!table.spans.is_raw(frame)).then(|| table.keys.span_frame(frame))
}

/// The entry of the span whose key is `key` that the monitor may put back, where `index` has
/// one: lossless, of that one frame. Its key is the key of the frame.
#[must_use]
pub(crate) fn found(index: &Index, key: Key) -> Option<Key> {
    gate::found(index, key, Reader::Player)
        .filter(|found| found.at == 0 && found.format == Format::Lossless)
        .map(|found| found.entry)
}

/// Whether `ready` is a canvas of `size` that may be put back.
fn fits(ready: &Ready, size: (u32, u32)) -> bool {
    (ready.width, ready.height) == size && ready.holds_its_size()
}

/// The canvases of spans held in memory, the one read last last.
#[derive(Default)]
struct Held {
    canvases: Vec<(Key, Arc<Ready>)>,
}

impl Held {
    /// The canvas of the span `key`, where it is held.
    fn get(&self, key: Key) -> Option<Arc<Ready>> {
        self.canvases
            .iter()
            .find(|(held, _)| *held == key)
            .map(|(_, ready)| Arc::clone(ready))
    }

    /// How many bytes the canvases held take.
    fn bytes(&self) -> usize {
        self.canvases
            .iter()
            .map(|(_, ready)| ready.halves.len() * 2)
            .sum()
    }

    /// Whether more is held than [`SPAN_HELD`] and [`SPAN_BYTES`] let.
    fn over(&self) -> bool {
        self.canvases.len() > SPAN_HELD || self.bytes() > SPAN_BYTES
    }

    /// `ready`, the canvas of the span `key`, held; and as many let go as are beyond the bounds,
    /// but the last: those not `wanted` first, the oldest first, and then those wanted last.
    /// Whether it is held still (it is not where every other is wanted sooner).
    fn put(&mut self, key: Key, ready: Arc<Ready>, wanted: &[Key]) -> bool {
        self.canvases.retain(|(held, _)| *held != key);
        self.canvases.push((key, ready));
        while self.canvases.len() > 1 && self.over() {
            let rank = |held: &Key| wanted.iter().position(|want| want == held);
            let unwanted = self
                .canvases
                .iter()
                .position(|(held, _)| rank(held).is_none());
            let latest = self
                .canvases
                .iter()
                .enumerate()
                .max_by_key(|(_, (held, _))| rank(held))
                .map(|(at, _)| at);
            let at = unwanted.or(latest).unwrap_or(0);
            self.canvases.remove(at);
        }
        self.canvases.iter().any(|(held, _)| *held == key)
    }
}

/// The thread that reads the canvases of spans ahead, and what it was asked last.
struct Ahead {
    held: Arc<Mutex<Held>>,
    asks: mpsc::Sender<Vec<Key>>,
}

/// The spans of the cache of one monitor: the canvases read ahead, the canvas that the frame
/// being drawn is drawn from, and whether spans are refused for the frame being drawn again.
#[derive(Default)]
pub(crate) struct Spanning {
    ahead: Option<Ahead>,
    put: Option<Arc<Ready>>,
    refused: bool,
}

impl Spanning {
    /// The spans of the cache whose store is `store`, the thread that reads them ahead started:
    /// none read ahead where it cannot be.
    pub(crate) fn started(store: Arc<Mutex<Store>>) -> Spanning {
        let held = Arc::new(Mutex::new(Held::default()));
        let (asks, ask_box) = mpsc::channel::<Vec<Key>>();
        let started = std::thread::Builder::new()
            .name("columbina-cache-spans".into())
            .spawn({
                let held = Arc::clone(&held);
                move || read_ahead(&ask_box, &store, &held)
            });
        if let Err(error) = started {
            log(
                "cache_not_started",
                &json!({"monitor": "timeline", "spans": true, "error": error.to_string()}),
            );
            return Spanning::default();
        }
        Spanning {
            ahead: Some(Ahead { held, asks }),
            put: None,
            refused: false,
        }
    }

    /// The canvas of the span `key`, where it was read ahead.
    fn held(&self, key: Key) -> Option<Arc<Ready>> {
        self.ahead
            .as_ref()
            .and_then(|ahead| lock(&ahead.held).get(key))
    }
}

/// The thread that reads the canvases of spans ahead: those last asked for, the nearest first,
/// until holding one more would let go of one wanted sooner.
fn read_ahead(asks: &mpsc::Receiver<Vec<Key>>, store: &Mutex<Store>, held: &Mutex<Held>) {
    while let Ok(mut wanted) = asks.recv() {
        while let Ok(newer) = asks.try_recv() {
            wanted = newer;
        }
        for key in &wanted {
            if lock(held).get(*key).is_some() {
                continue;
            }
            let Some(ready) = read_entry(&mut lock(store), *key, Format::Lossless) else {
                continue;
            };
            if !lock(held).put(*key, ready, &wanted) {
                break;
            }
        }
    }
}

impl Side {
    /// What the readers of the tracks ask, of the table `table`: whether a frame is drawn from
    /// its span. None where no cache is given. A frame is told so where its canvas is held, or
    /// the store has its entry; not where the store is being written.
    pub(crate) fn span_skip(&self, table: Arc<Table>) -> Option<Spanned> {
        let store = Arc::clone(&self.on.as_ref()?.cache.store);
        let held = self
            .spans
            .ahead
            .as_ref()
            .map(|ahead| Arc::clone(&ahead.held));
        Some(Arc::new(move |frame: i64| {
            key_of(&table, frame).is_some_and(|key| {
                held.as_ref()
                    .is_some_and(|held| lock(held).get(key).is_some())
                    || try_lock(&store).is_some_and(|store| found(store.index(), key).is_some())
            })
        }))
    }

    /// The canvas of the span of `frame` of the timeline of `table`, of `size`, where the
    /// monitor may draw the frame from it: held, or read now. Absent where the store has none;
    /// and [`Lookup::Busy`] where it is being written, or had one that could not be put back,
    /// which is then deleted (the readers of the tracks may have been told not to read the
    /// frame: they are to be told again, and then read it).
    ///
    /// A `patient` look, of a frame drawn still, waits a little for the store while another holds
    /// it (a write of an entry is short; [`super::PATIENCE`]); one while playing does not. A
    /// look that gets no store draws the frame from its layers.
    pub(crate) fn span_hit(
        &self,
        table: &Table,
        frame: i64,
        size: (u32, u32),
        patient: bool,
    ) -> Lookup {
        let Some(on) = self.on.as_ref() else {
            return Lookup::Absent;
        };
        let Some(key) = key_of(table, frame) else {
            return Lookup::Absent;
        };
        if let Some(ready) = self.spans.held(key).filter(|ready| fits(ready, size)) {
            return Lookup::Made(ready);
        }
        let store = if patient {
            lock_within_patience(&on.cache.store)
        } else {
            try_lock(&on.cache.store)
        };
        let Some(mut store) = store else {
            return Lookup::Busy;
        };
        let Some(entry) = found(store.index(), key) else {
            return Lookup::Absent;
        };
        let read =
            read_entry(&mut store, entry, Format::Lossless).filter(|ready| fits(ready, size));
        if read.is_none() {
            // Its payload is not a canvas of this size (of another layout of payloads, say).
            let _ = store.delete(entry, Format::Lossless);
        }
        drop(store);
        read.map_or(Lookup::Busy, Lookup::Made)
    }

    /// Read ahead the canvases of the spans of `frames`, the frames about to be played, the
    /// nearest first, where the store has them.
    pub(crate) fn read_spans_ahead(&self, table: &Table, frames: impl Iterator<Item = i64>) {
        let (Some(on), Some(ahead)) = (self.on.as_ref(), self.spans.ahead.as_ref()) else {
            return;
        };
        let wanted: Vec<Key> = {
            let Some(store) = try_lock(&on.cache.store) else {
                return;
            };
            frames
                .filter_map(|frame| key_of(table, frame))
                .filter_map(|key| found(store.index(), key))
                .collect()
        };
        if !wanted.is_empty() {
            let _ = ahead.asks.send(wanted);
        }
    }

    /// The key of the span of `frame` of `project`, whose table is `table`, where the frame
    /// where playback stops is to give back its canvas: the cache has a mode, a clip marked
    /// Render Cache Color Output lies over the frame, no clip of camera raw may be seen there,
    /// and the store has no entry of it.
    pub(crate) fn span_wanted(&self, table: &Table, project: &Project, frame: i64) -> Option<Key> {
        let on = self.on.as_ref()?;
        if on.cache.marks.mode(project) == Mode::None || !table.spans.is_marked(frame) {
            return None;
        }
        let key = key_of(table, frame)?;
        let cached = self.spans.held(key).is_some()
            || try_lock(&on.cache.store).is_some_and(|store| found(store.index(), key).is_some());
        (!cached).then_some(key)
    }

    /// The frame `frame` of the timeline of `table` was drawn late while playing: its span is
    /// told slow, for Smart's rule, where it may be kept.
    pub(crate) fn late_span(&self, table: Option<&Table>, frame: i64) {
        let (Some(on), Some(table)) = (self.on.as_ref(), table) else {
            return;
        };
        if let (Some(hub), Some(key)) = (on.cache.hub.as_ref(), key_of(table, frame)) {
            hub.late_span(frame, key);
        }
    }

    /// Draw the next frame presented from `canvas`, the canvas of its span.
    pub(crate) fn put_span(&mut self, canvas: Arc<Ready>) {
        self.spans.put = Some(canvas);
    }

    /// The canvas that the frame being presented is drawn from, taken: none where it is drawn
    /// from its layers.
    pub(crate) fn take_span(&mut self) -> Option<Arc<Ready>> {
        self.spans.put.take()
    }

    /// Refuse spans to the frames drawn from now on, or no longer: the monitor draws a frame
    /// again from its layers where its colour management began to be made as it was drawn
    /// from its span.
    pub(crate) fn refuse_spans(&mut self, refused: bool) {
        self.spans.refused = refused;
    }

    /// Whether spans are refused to the frames drawn now.
    pub(crate) const fn spans_refused(&self) -> bool {
        self.spans.refused
    }
}

/// What a frame drawn from its span shows of its layers, for the viewer
/// (`crate::presentation::layers`): the layers that the frame would have drawn, each of the
/// size that its picture is shown at, none of them read. The scene is never drawn.
pub(crate) struct Shadow {
    pub(crate) scene: Scene,
    pub(crate) clips: Vec<String>,
    pub(crate) origins: Vec<(String, Origin, bool)>,
}

/// The [`Shadow`] of `layers`, what the timeline of `indexed` shows at `frame`. A layer of media
/// is of the size of its media as it is shown upright; one cut from another timeline of the
/// size of that timeline; a title and a colour of the size of the canvas: whether it comes out
/// of a composition or not (whose pictures are of the size of the source of its clip), as the
/// monitor tells them where it draws them (`crate::presentation::layers`, by the source of the
/// clip), and so a clip drawn through an intermediate picture of its source (RC16) as one drawn
/// directly. Each is as exact as the frame, which is drawn to the bit: it may be edited where
/// its clip is found.
pub(crate) fn shadow(indexed: &resolve::Snapshot, frame: i64, layers: &[resolve::Layer]) -> Shadow {
    let project = indexed.project();
    let timeline = indexed.timeline();
    let canvas = (timeline.width, timeline.height);
    let mut shadow = Shadow {
        scene: Scene {
            width: canvas.0,
            height: canvas.1,
            ..Scene::default()
        },
        clips: Vec::new(),
        origins: Vec::new(),
    };
    for layer in layers {
        let clip = indexed.clip(&layer.clip);
        let clock = clip.map(|clip| KeyClock::of(clip, project, timeline.rate));
        let shown = match &layer.content {
            resolve::Content::Nested(nested) => nested.size,
            resolve::Content::Media { .. } => clip
                .and_then(|clip| footage(project, clip))
                .and_then(|found| found.picture)
                .map_or(canvas, |picture| picture.size),
            resolve::Content::Title { .. } | resolve::Content::Color { .. } => canvas,
        };
        let sized = Ready {
            width: 0,
            height: 0,
            halves: Vec::new(),
            nominal: shown,
            early: false,
            media: false,
        };
        shadow.scene.layers.push(SceneLayer {
            source: LayerSource::Ready(Arc::new(sized)),
            transform: layer.transform.into(),
            opacity: layer.opacity,
            color: LayerColor::default(),
            crop: layer.crop.into(),
            composite: layer.composite,
        });
        let origin = Origin {
            clip: layer.clip.clone(),
            timeline_frame: frame,
            key_frame: clock.as_ref().map_or(0, |clock| clock.at(frame)),
            media: None,
        };
        shadow
            .origins
            .push((layer.clip.clone(), origin, clock.is_some()));
        shadow.clips.push(layer.clip.clone());
    }
    shadow
}

#[cfg(test)]
mod tests {
    use super::*;
    use columbina_model::project::{Track, Transition};
    use columbina_model::Rgba;

    /// A canvas of `width` × `height`, every half float `value`.
    fn canvas(width: u32, height: u32, value: u16) -> Arc<Ready> {
        Arc::new(Ready {
            width,
            height,
            halves: vec![value; width as usize * height as usize * 4],
            nominal: (width, height),
            early: false,
            media: false,
        })
    }

    fn key(byte: u8) -> Key {
        Key::from_bytes([byte; 16])
    }

    #[test]
    fn no_more_canvases_of_spans_are_held_than_their_bounds_let_those_not_wanted_going_first() {
        let mut held = Held::default();
        for byte in 0..8 {
            assert!(held.put(key(byte), canvas(4, 4, 0), &[]));
        }
        assert_eq!(held.canvases.len(), SPAN_HELD);
        // The oldest went first: 0 and 1.
        assert!(held.get(key(0)).is_none());
        assert!(held.get(key(1)).is_none());
        assert!(held.get(key(7)).is_some());
        // What is wanted stays while one that is not can go.
        let wanted = [key(2), key(8)];
        assert!(held.put(key(8), canvas(4, 4, 0), &wanted));
        assert!(held.get(key(2)).is_some());
        assert!(held.get(key(3)).is_none());
    }

    #[test]
    fn a_canvas_wanted_later_than_every_one_held_is_not_held_past_the_bytes() {
        // Canvases of 64 MB, more than a third of the bytes: two are held, not three.
        let (width, height) = (4000, 2000);
        let mut held = Held::default();
        let wanted = [key(1), key(2), key(3)];
        assert!(held.put(key(1), canvas(width, height, 0), &wanted));
        assert!(held.put(key(2), canvas(width, height, 0), &wanted));
        assert!(held.bytes() <= SPAN_BYTES);
        // The third is wanted last: it is the one let go, and the reading of this ask ends.
        assert!(!held.put(key(3), canvas(width, height, 0), &wanted));
        assert!(held.get(key(1)).is_some());
        assert!(held.get(key(2)).is_some());
        // The one read last is held whatever its size: here 192 MB.
        let mut alone = Held::default();
        assert!(alone.put(key(9), canvas(width + width / 2, height * 2, 0), &[]));
        assert!(alone.over());
    }

    /// t1: on V1, c1 of colour over 0 to 19 and c2 of m1 over 20 to 39, with a transition of 4
    /// frames at their cut; c1 marked Render Cache Color Output.
    fn marked_and_raw() -> Project {
        let mut project = Project::sample();
        let mut c1 = Clip::new(
            "c1",
            ClipSource::Color {
                color: Rgba([10, 20, 30, 255]),
            },
            0,
            20,
        );
        c1.cache.color_output = true;
        let mut c2 = Clip::clone(&project.timelines[0].tracks[0].clips[0]);
        c2.id = "c2".into();
        c2.start = 20;
        c2.length = 20;
        let mut track = Track::new("V1", TrackKind::Video).with_clips(vec![c1, c2]);
        track.transitions = vec![Transition {
            length: 4,
            ..crossfade()
        }];
        project.timelines[0].tracks = vec![track.into()];
        project
    }

    /// A transition from c1 to c2 as a project file writes it.
    fn crossfade() -> Transition {
        serde_json::from_value(json!({
            "id": "x1",
            "kind": "dissolve",
            "left": "c1",
            "right": "c2",
            "length": 2,
            "align": "center",
        }))
        .expect("a transition as it is written")
    }

    /// The settings of a project whose cache is in User mode.
    struct User;

    impl super::super::Marks for User {
        fn mode(&self, _project: &Project) -> Mode {
            Mode::User
        }
    }

    /// A volume that has room.
    struct Roomy;

    impl columbina_cache::Volume for Roomy {
        fn free_bytes(&self, _dir: &std::path::Path) -> std::io::Result<u64> {
            Ok(u64::MAX / 4)
        }
    }

    #[test]
    fn a_span_is_wanted_until_the_store_has_it_and_an_entry_that_is_no_canvas_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let opened = Store::open(dir.path(), columbina_cache::Budget::default()).unwrap();
        let store = Arc::new(Mutex::new(opened));
        let mut side = Side::default();
        side.attach(Some(super::super::Cache {
            store: Arc::clone(&store),
            marks: Arc::new(User),
            volume: Arc::new(Roomy),
            hub: None,
        }));
        let project = Arc::new(marked_and_raw());
        let roots = columbina_lut::Roots {
            project: None,
            library: Vec::new(),
        };
        let engine = columbina_cache::Engine::of_this_build(true);
        let mut memo = columbina_cache::key::Memo::default();
        let made = Table::of_timeline(&project, 0, (engine, 8192), &roots, &mut memo);
        let table = Arc::new(made.expect("the timeline is there"));
        let key = side
            .span_wanted(&table, &project, 5)
            .expect("marked and lacking");
        assert_eq!(key_of(&table, 5), Some(key));
        assert_eq!(side.span_wanted(&table, &project, 25), None, "not marked");
        let skip = side
            .span_skip(Arc::clone(&table))
            .expect("a cache is given");
        assert!(!skip(5));
        assert!(matches!(
            side.span_hit(&table, 5, (64, 36), false),
            Lookup::Absent
        ));

        // Written, it is no longer wanted, and the readers of the tracks skip the frame.
        let frames = [key];
        let entry = columbina_cache::Entry {
            key,
            kind: columbina_cache::Kind::Span,
            format: Format::Lossless,
            frames: &frames,
            payload: &[1, 2, 3],
        };
        store
            .lock()
            .unwrap()
            .write(&entry, &Roomy, &|_| true)
            .unwrap();
        assert_eq!(side.span_wanted(&table, &project, 5), None);
        assert!(skip(5));
        // Its payload is no canvas: the frame is not drawn from it, and it is deleted, so
        // that the readers read the frame again.
        assert!(matches!(
            side.span_hit(&table, 5, (64, 36), false),
            Lookup::Busy
        ));
        assert!(!skip(5));
        assert!(matches!(
            side.span_hit(&table, 5, (64, 36), false),
            Lookup::Absent
        ));
    }

    #[test]
    fn the_frames_of_spans_are_those_of_the_clips_marked_and_none_over_camera_raw() {
        let mut project = marked_and_raw();
        let timeline = project.timelines[0].clone();
        let engine = columbina_cache::Engine::of_this_build(true);
        let keys = Keys::of(
            &project,
            &timeline,
            engine,
            &columbina_cache::Outside::default(),
        );
        let spans = Spans::of(&project, &timeline, &keys);
        assert_eq!(spans.marked(), [(0, 20)]);
        assert!(spans.is_marked(0) && spans.is_marked(19) && !spans.is_marked(20));
        assert!(!spans.is_raw(10));

        // Read by a source of camera raw, the media makes the frames that c2 may be seen at
        // raw: its own, and as far as the transition of its track reaches.
        project.media[0].read_by = Some("fake".into());
        let spans = Spans::of(&project, &timeline, &keys);
        assert!(!spans.is_raw(15));
        assert!(spans.is_raw(16) && spans.is_raw(39) && spans.is_raw(43));
        assert!(!spans.is_raw(44));
    }
}
