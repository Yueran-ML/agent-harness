//! One read-ahead worker per video track. Requests replace older requests; stale work is
//! never published into a newer project generation.
//!
//! A clip that shows two pictures of its media (Frame Blend, Optical Flow) reads a second place
//! at each frame that lies between two: it is planned, read ahead and kept as the first is, a
//! want of its own for the same frame, so that the frames to come have both pictures ready. A
//! second picture is as a rule the first of a frame soon after, and is read once for both.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use clavilux_model::project::TrackKind;
use clavilux_model::resolve::{self, Content};
use clavilux_model::Project;

use super::sources::{Read, Sources};

#[derive(Clone)]
pub struct Request {
    pub project: Arc<Project>,
    pub timeline: usize,
    /// The index of that timeline, where whoever asks holds one: the monitor makes one of each
    /// project that it is given, and the readers of all its tracks ask that one. It is asked
    /// only where it is of this very project and timeline; with none, or with another's, the
    /// plan makes its own.
    pub index: Option<Arc<resolve::Snapshot>>,
    pub track: usize,
    pub frame: i64,
    pub speed: i32,
    pub proxies: bool,
    pub scrubbing: bool,
    /// Changes on a project edit, load or proxy replacement, not on each playhead movement.
    pub generation: u64,
    /// The size in pixels that the pictures are shown at, where it is known: camera raw is
    /// developed at the smallest tier that covers it, and at its whole size where none is
    /// given. It says nothing of other media.
    pub shown: Option<(u32, u32)>,
    /// Whether a frame of a clip whose layer, as large as it says, comes out of a composition
    /// is drawn from the render cache (`super::cache::Side::skip`): its source is then not
    /// read. None where there is no cache.
    pub cached: Option<super::cache::Skip>,
    /// Whether a frame is drawn from the render cache of its span
    /// (`super::cache::Side::span_skip`): none of its pictures is then read. None where there is
    /// no cache, or where the monitor shows the timeline otherwise than it is.
    pub spanned: Option<super::cache::span::Spanned>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Want {
    pub clip: String,
    pub media: String,
    pub tick: i64,
    pub frame: i64,
}

#[allow(
    clippy::too_many_lines,
    reason = "the frames ahead, each of the clips and the spans that the caches hold"
)]
fn plan(request: &Request) -> Vec<Want> {
    let made;
    let held = request
        .index
        .as_deref()
        .filter(|held| held.is_of(&request.project, request.timeline));
    let snapshot = if let Some(held) = held {
        held
    } else {
        let project = Arc::clone(&request.project);
        let Some(new) = resolve::Snapshot::of(project, request.timeline) else {
            return Vec::new();
        };
        made = new;
        &made
    };
    let timeline = snapshot.timeline();
    let Some(track) = timeline.tracks.get(request.track) else {
        return Vec::new();
    };
    if !track.enabled || track.kind != TrackKind::Video {
        return Vec::new();
    }
    let speed = i64::from(request.speed);
    let direction = if speed < 0 { -1 } else { 1 };
    let reach = i64::from(timeline.rate.num.div_ceil(timeline.rate.den)) * speed.abs().max(1);
    let ahead = |frame: i64| {
        frame >= 0
            && if direction > 0 {
                frame >= request.frame && frame <= request.frame.saturating_add(reach)
            } else {
                frame <= request.frame && frame >= request.frame.saturating_sub(reach)
            }
    };
    let mut frames = vec![request.frame];
    // Decode a few imminent frames, and the first two at every cut/transition in the next
    // second. A long clip does not fill memory with a whole second of uncompressed 4K.
    if !request.scrubbing {
        for step in 1..4 {
            frames.push(request.frame.saturating_add(speed * step));
        }
        // The clips whose first frame, as they are played, may be within reach: those that
        // begin there, or, played backward, those that end there, found among the clips of the
        // track where they are in order. Each is then looked at as every clip was.
        let near = if direction > 0 {
            let to = request.frame.saturating_add(reach);
            snapshot.clips_starting(request.track, request.frame, to)
        } else {
            let from = request.frame.saturating_sub(reach);
            snapshot.clips_ending(request.track, from, request.frame.saturating_add(1))
        };
        for clip in near.iter().filter(|clip| clip.enabled) {
            let first = if direction > 0 {
                clip.start
            } else {
                clip.end() - 1
            };
            if ahead(first) {
                frames.extend([first, first.saturating_add(direction)]);
            }
        }
        for (at, transition) in track.transitions.iter().enumerate() {
            if let Some(right) = snapshot.right_of(request.track, at) {
                let (after, before) = transition.handles();
                let first = if direction > 0 {
                    right.start - before
                } else {
                    right.start + after - 1
                };
                if ahead(first) {
                    frames.extend([first, first.saturating_add(direction)]);
                }
            }
        }
        // Within a run of frames drawn from the render cache of their spans, the first frame
        // after it that is drawn from its pictures is read ahead, and the one after.
        let spanned = request.spanned.as_ref();
        if let Some(spanned) = spanned.filter(|spanned| spanned(request.frame)) {
            let after = (1..=reach)
                .map(|step| request.frame.saturating_add(direction.saturating_mul(step)))
                .find(|frame| !spanned(*frame));
            if let Some(first) = after {
                frames.extend([first, first.saturating_add(direction)]);
            }
        }
    }
    frames.retain(|&frame| ahead(frame));
    frames.sort_unstable_by_key(|frame| frame.abs_diff(request.frame));
    frames.dedup();
    let mut wanted: Vec<Want> = Vec::new();
    for frame in frames {
        // A frame drawn from the render cache of its span reads nothing.
        if request
            .spanned
            .as_ref()
            .is_some_and(|spanned| spanned(frame))
        {
            continue;
        }
        let layers = snapshot
            .video_of_track_at(request.track, frame)
            .into_iter()
            // A frame of a clip that is drawn from the render cache is not read.
            .filter(|layer| {
                layer.fusion.is_none()
                    || !request
                        .cached
                        .as_ref()
                        .is_some_and(|cached| cached(&layer.clip, frame, layer.transform.scale))
            })
            .collect();
        want_all(layers, frame, request.scrubbing, &mut wanted);
    }
    wanted
}

/// Put into `wanted`, each once, the pictures of media that `layers` are made of, what a track
/// shows at `frame`: those of its layers of media, each with the picture that a clip which
/// mixes two shows with the first (not while `scrubbing`, which shows the nearest picture that
/// is quick to read); and those of the layers of a picture made of what a track of another
/// timeline shows ([`resolve::Nested`]), each by the clip of that timeline whose layer it is,
/// which the reader of this track reads as it reads its own.
fn want_all(layers: Vec<resolve::Layer>, frame: i64, scrubbing: bool, wanted: &mut Vec<Want>) {
    for layer in layers {
        match layer.content {
            Content::Media { media, tick } => {
                let want = Want {
                    clip: layer.clip,
                    media,
                    tick,
                    frame,
                };
                let second = layer
                    .blend
                    .filter(|_| !scrubbing)
                    .map(|blend| want.second(blend.tick));
                for want in std::iter::once(want).chain(second) {
                    if !wanted.iter().any(|old| old.same_source(&want)) {
                        wanted.push(want);
                    }
                }
            }
            Content::Nested(nested) => {
                let nested = *nested;
                want_all(nested.layers, frame, scrubbing, wanted);
            }
            Content::Title { .. } | Content::Color { .. } => {}
        }
    }
}

impl Want {
    /// The second picture of the same clip at the same frame, at `tick` of its media: what a
    /// clip that mixes two pictures shows with the first.
    pub fn second(&self, tick: i64) -> Want {
        Want {
            tick,
            ..self.clone()
        }
    }

    fn same_source(&self, other: &Self) -> bool {
        self.clip == other.clip && self.media == other.media && self.tick == other.tick
    }
}

struct Cached {
    want: Want,
    result: Result<Read, String>,
}

#[derive(Default)]
struct State {
    request: Option<Request>,
    serial: u64,
    ready: Vec<Cached>,
    stopped: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    available: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct TrackReader {
    shared: Arc<Shared>,
}

impl Drop for TrackReader {
    fn drop(&mut self) {
        self.shared.lock().stopped = true;
        self.shared.changed.notify_all();
        self.shared.available.notify_all();
    }
}

// A worker that ends unexpectedly wakes a synchronous seek rather than leaving it waiting.
struct WorkerGuard(Arc<Shared>);

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        self.0.lock().stopped = true;
        self.0.available.notify_all();
    }
}

fn cached(
    state: &State,
    generation: u64,
    want: &Want,
    exact: bool,
) -> Option<Result<Read, String>> {
    let request = state.request.as_ref()?;
    if request.generation != generation {
        return None;
    }
    // A picture of camera raw is of the tier that it is shown at now, or is read again.
    let fits = |read: &Read| read.raw.as_ref().is_none_or(|raw| raw.fits(request.shown));
    state
        .ready
        .iter()
        .find(|cached| {
            cached.want.same_source(want)
                && (!exact || cached.result.as_ref().map_or(true, |read| read.exact))
                && cached.result.as_ref().map_or(true, fits)
        })
        .map(|cached| cached.result.clone())
}

impl TrackReader {
    pub fn new(sources: Sources, budget: usize) -> std::io::Result<Self> {
        Self::start(sources, budget, true)
    }

    /// The grid keeps the last scene of each cell itself. At a reduced draw rate the
    /// reader must leave room for the next frame, even if only two pictures fit.
    pub(super) fn for_grid(sources: Sources, budget: usize) -> std::io::Result<Self> {
        Self::start(sources, budget, false)
    }

    fn start(sources: Sources, budget: usize, keep_recent: bool) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        std::thread::Builder::new()
            .name("clavilux-track-read".into())
            .spawn({
                let shared = Arc::clone(&shared);
                move || {
                    let _guard = WorkerGuard(Arc::clone(&shared));
                    run(&shared, &sources, budget, keep_recent);
                }
            })?;
        Ok(Self { shared })
    }

    pub fn request(&self, request: Request) {
        let mut state = self.shared.lock();
        if state.request.as_ref().is_none_or(|old| {
            old.generation != request.generation || old.proxies != request.proxies
        }) {
            state.ready.clear();
        }
        state.request = Some(request);
        state.serial += 1;
        drop(state);
        self.shared.changed.notify_one();
        self.shared.available.notify_all();
    }

    pub fn ready(&self, generation: u64, want: &Want, exact: bool) -> Option<Result<Read, String>> {
        cached(&self.shared.lock(), generation, want, exact)
    }

    /// Most recently reached picture of this clip, never a future frame or a different cut.
    pub fn recent(&self, generation: u64, want: &Want) -> Option<Read> {
        let state = self.shared.lock();
        let request = state.request.as_ref()?;
        if generation != request.generation || request.speed.unsigned_abs() <= 1 {
            return None;
        }
        state
            .ready
            .iter()
            .filter(|cached| {
                let old = &cached.want;
                old.clip == want.clip
                    && old.media == want.media
                    && cached.result.is_ok()
                    && if request.speed > 0 {
                        old.frame < want.frame
                    } else {
                        old.frame > want.frame
                    }
            })
            .min_by_key(|cached| cached.want.frame.abs_diff(want.frame))?
            .result
            .as_ref()
            .ok()
            .cloned()
    }

    pub fn wait(
        &self,
        generation: u64,
        want: &Want,
        exact: bool,
        timeout: Duration,
    ) -> Option<Result<Read, String>> {
        let until = Instant::now() + timeout;
        let mut state = self.shared.lock();
        loop {
            if let Some(result) = cached(&state, generation, want, exact) {
                return Some(result);
            }
            if state.stopped || state.request.as_ref()?.generation != generation {
                return None;
            }
            let remaining = until.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            state = self
                .shared
                .available
                .wait_timeout(state, remaining)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one loop: what is asked, what is kept of it, and what is read next"
)]
fn run(shared: &Shared, sources: &Sources, budget: usize, keep_recent: bool) {
    let mut done = 0;
    loop {
        let (request, serial) = {
            let mut state = shared.lock();
            while !state.stopped && state.serial == done {
                state = shared
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            if state.stopped {
                return;
            }
            let Some(request) = state.request.clone() else {
                continue;
            };
            (request, state.serial)
        };
        let wanted = plan(&request);
        {
            let mut state = shared.lock();
            if state.serial != serial {
                continue;
            }
            state.ready.retain_mut(|cached| {
                if let Some(want) = wanted.iter().find(|want| want.same_source(&cached.want)) {
                    cached.want = want.clone();
                    true
                } else if keep_recent {
                    // Keep a recently decoded picture available if the playhead overtook
                    // the reader. The existing byte budget still limits the ready list.
                    let speed = i64::from(request.speed);
                    let age = request.frame.saturating_sub(cached.want.frame) * speed.signum();
                    speed.abs() > 1 && (1..=speed.abs() * 3).contains(&age) && cached.result.is_ok()
                } else {
                    false
                }
            });
        }
        let mut busy = false;
        for want in wanted {
            {
                let state = shared.lock();
                if state.stopped {
                    return;
                }
                if state.serial != serial {
                    break;
                }
                if cached(&state, request.generation, &want, !request.scrubbing).is_some() {
                    continue;
                }
                if want.frame != request.frame && state.ready.len() >= 2 {
                    let mut used = 0usize;
                    let mut estimate = 0;
                    for cached in &state.ready {
                        if let Ok(read) = &cached.result {
                            let bytes = read.picture.bytes();
                            used = used.saturating_add(bytes);
                            if cached.want.media == want.media {
                                estimate = bytes;
                            }
                        }
                    }
                    if used.saturating_add(estimate) > budget {
                        continue;
                    }
                }
            }
            let result = request
                .project
                .media
                .iter()
                .find(|media| media.id == want.media)
                .ok_or_else(|| format!("media {} is no longer in the project", want.media))
                .and_then(|media| {
                    sources
                        .picture_of(
                            Some(&request.project),
                            media,
                            &want.clip,
                            want.tick,
                            request.proxies,
                            request.scrubbing,
                            request.shown,
                        )
                        .map_err(|error| error.to_string())
                });
            let result = match result {
                Ok(Some(read)) => Ok(read),
                Ok(None) => {
                    busy = true;
                    continue;
                }
                Err(error) => Err(error),
            };
            let mut state = shared.lock();
            if state.stopped {
                return;
            }
            // A later playhead on the same project can reuse this frame. A different project
            // or proxy preference cannot; in particular an undo must not publish old pictures.
            if state.request.as_ref().is_some_and(|latest| {
                latest.generation == request.generation && latest.proxies == request.proxies
            }) {
                state.ready.retain(|cached| !cached.want.same_source(&want));
                state.ready.push(Cached { want, result });
                trim(&mut state, budget);
                shared.available.notify_all();
            }
        }
        if busy {
            let state = shared.lock();
            if state.serial == serial && !state.stopped {
                // The pool is full. Let the other track readers return their leases
                // before retrying, and wake immediately for a newer seek or stop.
                drop(
                    shared
                        .changed
                        .wait_timeout(state, Duration::from_millis(2))
                        .unwrap_or_else(PoisonError::into_inner),
                );
            }
        } else {
            done = serial;
        }
    }
}

fn trim(state: &mut State, budget: usize) {
    let frame = state.request.as_ref().map_or(0, |request| request.frame);
    let bytes = |cached: &Cached| {
        cached
            .result
            .as_ref()
            .map_or(0, |read| read.picture.bytes())
    };
    let mut total: usize = state.ready.iter().map(bytes).sum();
    // Keep at least the two layers of the current dissolve, even when one frame alone is
    // larger than the per-track budget. Extra future frames are discarded furthest first.
    // Layers that show two pictures each (Frame Blend, Optical Flow) need up to four at the
    // current frame: all that are read for it are kept.
    let current = state
        .ready
        .iter()
        .filter(|cached| cached.want.frame == frame)
        .count();
    let kept = current.max(2);
    while (total > budget && state.ready.len() > kept) || state.ready.len() > 32 {
        let Some((furthest, _)) = state
            .ready
            .iter()
            .enumerate()
            .max_by_key(|(_, cached)| cached.want.frame.abs_diff(frame))
        else {
            break;
        };
        total -= bytes(&state.ready.remove(furthest));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::sources::tests::sample;
    use crate::test_media::number_in;
    use clavilux_media::Hardware;
    use clavilux_model::project::{
        Alignment, Clip, Timeline, Track, TrackKind, Transition, TransitionKind,
    };
    use clavilux_model::{Rate, Time};

    fn project() -> Option<Arc<Project>> {
        let media = sample()?;
        let scale = media.facts.duration.scale;
        let rate = Rate { num: 25, den: 1 };
        let clip = |id, start, length, source| {
            Clip::of_media(
                id,
                "m1",
                Time {
                    ticks: rate.ticks_of(source, scale),
                    scale,
                },
                start,
                length,
            )
        };
        Some(Arc::new(Project {
            schema: clavilux_model::SCHEMA,
            next_id: 20,
            bins: Vec::new(),
            media: vec![media.into()],
            timelines: clavilux_model::shared::shared(vec![Timeline {
                id: "t1".into(),
                name: "Timeline".into(),
                width: 1920,
                height: 1080,
                rate,
                sample_rate: 48000,
                tracks: clavilux_model::shared::shared(vec![Track {
                    color: None,
                    id: "V1".into(),
                    name: "Picture".into(),
                    kind: TrackKind::Video,
                    enabled: true,
                    locked: false,
                    language: String::new(),
                    cues: Vec::new(),
                    clips: clavilux_model::shared::shared(vec![
                        clip("c1", 0, 25, 0),
                        clip("c2", 25, 25, 60),
                        clip("c3", 100, 20, 0),
                    ]),
                    transitions: vec![Transition {
                        id: "x1".into(),
                        left: "c1".into(),
                        right: "c2".into(),
                        length: 4,
                        kind: TransitionKind::Dissolve,
                        align: Alignment::Center,
                        fade_in_level_db: clavilux_model::CrossfadeLevel::Zero,
                        fade_out_level_db: clavilux_model::CrossfadeLevel::Zero,
                        smooth: None,
                    }],
                    audio: clavilux_model::TrackAudio::default(),
                    caption_style: None,
                    category: None,
                }]),
                grade: clavilux_model::Grade::default(),
                buses: clavilux_model::audio::first_buses(),
                vcas: Vec::new(),
                track_groups: Vec::new(),
                audio: clavilux_model::TimelineAudio::default(),
                start_timecode: clavilux_model::Timecode::ZERO,
                markers: Vec::new(),
                multicam: None,
            }]),
            groups: Vec::new(),
            color: clavilux_model::ColorSettings::default(),
            photos: Vec::new(),
            albums: Vec::new(),
            raw: std::collections::BTreeMap::new(),
            cache: clavilux_model::render_cache::CacheSettings::default(),
            ai: clavilux_model::ai::ProjectAi::default(),
        }))
    }

    fn request(project: Arc<Project>, frame: i64) -> Request {
        Request {
            project,
            timeline: 0,
            index: None,
            track: 0,
            frame,
            speed: 1,
            proxies: false,
            scrubbing: false,
            generation: 1,
            shown: None,
            cached: None,
            spanned: None,
        }
    }

    #[test]
    fn prefetch_crosses_the_next_cut_and_includes_both_transition_handles() {
        let Some(project) = project() else { return };
        let request = request(project, 10);
        let wanted = plan(&request);
        assert_eq!(wanted[0].frame, 10);
        for frame in [23, 24] {
            let clips: Vec<_> = wanted
                .iter()
                .filter(|want| want.frame == frame)
                .map(|want| want.clip.as_str())
                .collect();
            assert!(clips.contains(&"c1") && clips.contains(&"c2"), "{wanted:?}");
        }
        assert!(
            !wanted.iter().any(|want| want.clip == "c3"),
            "not within the next second"
        );
    }

    #[test]
    fn reverse_prefetch_is_prepared_before_the_cut_and_disabled_tracks_do_no_work() {
        let Some(project) = project() else { return };
        let mut request = request(project, 35);
        request.speed = -1;
        let wanted = plan(&request);
        assert_eq!(wanted[0].frame, 35);
        assert!(
            wanted
                .iter()
                .any(|want| want.clip == "c1" && want.frame == 26),
            "{wanted:?}"
        );
        Arc::make_mut(&mut request.project).timelines[0].tracks[0].enabled = false;
        assert_eq!(plan(&request), []);
    }

    #[test]
    fn a_track_reads_upcoming_frames_and_replaces_old_project_work() {
        let Some(project) = project() else { return };
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        let reader = TrackReader::new(sources, 64 * 1024 * 1024).unwrap();
        let mut request = request(project, 10);
        let wanted = plan(&request);
        reader.request(request.clone());
        for want in &wanted {
            let read = reader
                .wait(1, want, true, Duration::from_secs(5))
                .expect("prefetched")
                .unwrap();
            let expected = if want.clip == "c1" {
                want.frame
            } else {
                60 + want.frame - 25
            };
            assert_eq!(
                number_in(
                    &read.picture.luma,
                    read.picture.luma_stride,
                    read.picture.bits
                ),
                Some(expected)
            );
        }
        request.frame = 74; // A gap; no stale frame from c1/c2 should appear here.
        request.generation = 2;
        reader.request(request);
        assert!(reader.ready(1, &wanted[0], true).is_none());
        assert!(reader.ready(2, &wanted[0], true).is_none());
    }

    #[test]
    fn an_edit_while_a_source_is_opening_does_not_publish_the_old_generation() {
        let Some(mut project) = project() else { return };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken-proxy.mp4");
        std::fs::write(&path, b"broken").unwrap();
        let media = &mut Arc::make_mut(&mut project).media[0];
        media.proxy = Some(clavilux_model::Proxy {
            path: path.to_string_lossy().into_owned(),
            width: 1920,
            height: 1080,
            codec: "h264".into(),
            digest_of_source: media.identity.digest.clone(),
        });
        let (entered, waiting) = std::sync::mpsc::channel();
        let (resume, resumed) = std::sync::mpsc::channel();
        let resumed = Mutex::new(resumed);
        let sources = Sources::new(
            Hardware::Off,
            Arc::new(move |_, _| {
                entered.send(()).unwrap();
                resumed
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
            }),
        );
        let reader = TrackReader::new(sources, 64 * 1024 * 1024).unwrap();
        let mut old = request(project, 10);
        old.proxies = true;
        let old_want = plan(&old).remove(0);
        reader.request(old.clone());
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut changed = old;
        changed.generation = 2;
        changed.proxies = false;
        let timeline = &mut *Arc::make_mut(&mut changed.project).timelines[0];
        if let clavilux_model::project::Source::Media { source_in, .. } =
            &mut timeline.tracks[0].clips[0].source
        {
            source_in.ticks = timeline.rate.ticks_of(20, source_in.scale);
        }
        let new_want = plan(&changed).remove(0);
        reader.request(changed);
        resume.send(()).unwrap();
        let read = reader
            .wait(2, &new_want, true, Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(
            number_in(
                &read.picture.luma,
                read.picture.luma_stride,
                read.picture.bits
            ),
            Some(30)
        );
        assert!(reader.ready(2, &old_want, true).is_none());
    }

    #[test]
    fn a_read_of_an_older_generation_is_not_published_into_a_newer_one() {
        // Only the generation changes: the same clips, frames and proxy preference, as when
        // the engine makes a proxy of the media. A frame read for the old generation (from the
        // old proxy) must not be taken for the new one.
        let Some(mut project) = project() else { return };
        let dir = tempfile::tempdir().unwrap();
        let digest = project.media[0].identity.digest.clone();
        let proxy = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, b"broken").unwrap();
            clavilux_model::Proxy {
                path: path.to_string_lossy().into_owned(),
                width: 1920,
                height: 1080,
                codec: "h264".into(),
                digest_of_source: digest.clone(),
            }
        };
        Arc::make_mut(&mut project).media[0].proxy = Some(proxy("old-proxy.mp4"));
        let (entered, waiting) = std::sync::mpsc::channel();
        let (resume, resumed) = std::sync::mpsc::channel::<()>();
        let resumed = Mutex::new(resumed);
        // Each broken proxy, the first time it fails, holds its reader until resumed.
        let sources = Sources::new(
            Hardware::Off,
            Arc::new(move |_, _| {
                let _ = entered.send(());
                let _ = resumed.lock().unwrap().recv_timeout(Duration::from_secs(5));
            }),
        );
        let reader = TrackReader::new(sources, 64 * 1024 * 1024).unwrap();
        let mut old = request(project, 10);
        old.proxies = true;
        let want = plan(&old).remove(0);
        reader.request(old.clone());
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut newer = old;
        newer.generation = 2;
        Arc::make_mut(&mut newer.project).media[0].proxy = Some(proxy("new-proxy.mp4"));
        assert_eq!(plan(&newer)[0], want);
        reader.request(newer);
        resume.send(()).unwrap();
        // The new generation's first read now waits on its own broken proxy: nothing has been
        // read for it yet, and the old read must not stand in for it.
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(reader.ready(2, &want, false).is_none());
        resume.send(()).unwrap();
        let read = reader
            .wait(2, &want, true, Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(
            number_in(
                &read.picture.luma,
                read.picture.luma_stride,
                read.picture.bits
            ),
            Some(10)
        );
    }

    /// The project with c1 at half its speed, and mixing two pictures where `blend`.
    fn slowed(blend: bool) -> Option<Arc<Project>> {
        let mut project = project()?;
        let clip = &mut Arc::make_mut(&mut project).timelines[0].tracks[0].clips[0];
        clip.speed = clavilux_model::Speed { num: 1, den: 2 };
        if blend {
            clip.retime_process = clavilux_model::retime::RetimeProcess::FrameBlend;
        }
        Some(project)
    }

    /// The frames of the media that the wants of `clip` at `frame` of the timeline read.
    fn pictures(project: &Project, wanted: &[Want], clip: &str, frame: i64) -> Vec<i64> {
        let media = &project.media[0];
        let rate = media.facts.video.as_ref().unwrap().rate;
        wanted
            .iter()
            .filter(|want| want.clip == clip && want.frame == frame)
            .map(|want| clavilux_model::span::media_frame(want.tick, rate, media.facts.duration))
            .collect()
    }

    #[test]
    fn a_clip_that_mixes_two_pictures_has_both_read_ahead_and_one_that_does_not_has_one() {
        let (Some(nearest), Some(mixed)) = (slowed(false), slowed(true)) else {
            return;
        };
        // The pictures read for each of the frames 4 to 7 of c1, which show the places 2, 2.5,
        // 3 and 3.5 of its media.
        let read = |project: &Arc<Project>, wanted: &[Want]| -> Vec<Vec<i64>> {
            (4..8)
                .map(|frame| pictures(project, wanted, "c1", frame))
                .collect()
        };
        let plain = plan(&request(Arc::clone(&nearest), 4));
        assert_eq!(read(&nearest, &plain), [vec![2], vec![2], vec![3], vec![3]]);
        // Mixing two, a frame between two reads the picture that it shows alone and the one
        // after it; and that one is not read again for the frame after, which shows it alone.
        let both = plan(&request(Arc::clone(&mixed), 4));
        assert_eq!(
            read(&mixed, &both),
            [vec![2], vec![2, 3], vec![], vec![3, 4]]
        );
        // What the clip reads where it mixes nothing is what it reads with Nearest.
        for want in both.iter().filter(|want| want.frame == 4) {
            assert!(plain.contains(want), "{want:?}");
        }
        // Optical Flow reads the two pictures that Frame Blend reads, at the same frames.
        let mut flowing = Arc::clone(&mixed);
        Arc::make_mut(&mut flowing).timelines[0].tracks[0].clips[0].retime_process =
            clavilux_model::retime::RetimeProcess::OpticalFlow;
        assert_eq!(plan(&request(Arc::clone(&flowing), 4)), both);
        // Scrubbing reads the one picture, as it does with Nearest.
        let scrubbing = |project: Arc<Project>| {
            let mut request = request(project, 5);
            request.scrubbing = true;
            plan(&request)
        };
        let quick = scrubbing(mixed);
        assert_eq!(quick.len(), 1, "{quick:?}");
        assert_eq!(quick, scrubbing(nearest));
    }

    #[test]
    fn both_pictures_of_a_frame_between_two_are_read_and_kept_within_a_small_budget() {
        let Some(project) = slowed(true) else { return };
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        let reader = TrackReader::new(sources, 1).unwrap();
        let request = request(Arc::clone(&project), 5);
        let wanted = plan(&request);
        let current: Vec<_> = wanted.iter().filter(|want| want.frame == 5).collect();
        assert_eq!(current.len(), 2);
        reader.request(request);
        for (want, picture) in current.iter().zip([2, 3]) {
            let read = reader
                .wait(1, want, true, Duration::from_secs(5))
                .expect("read ahead")
                .unwrap();
            assert_eq!(
                number_in(
                    &read.picture.luma,
                    read.picture.luma_stride,
                    read.picture.bits
                ),
                Some(picture)
            );
        }
        // Let the worker read and discard the frames to come, then check the current pair.
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(reader.shared.lock().ready.len(), 2);
        assert!(current
            .iter()
            .all(|want| reader.ready(1, want, true).is_some()));
    }

    #[test]
    fn a_grid_cell_prefetches_again_when_only_two_pictures_fit() {
        let Some(project) = project() else { return };
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        // A reader always retains at least two pictures, even below the size of one.
        let reader = TrackReader::for_grid(sources, 1).unwrap();
        // At the cut the plan explicitly reads frames 0 and 1. Then the grid slows
        // down, drawing every third frame while the clip keeps playing.
        for frame in [0, 1, 4, 7] {
            let mut next = request(Arc::clone(&project), frame);
            if frame != 0 {
                next.speed = 3;
            }
            let expected = frame + i64::from(next.speed);
            let wanted = plan(&next);
            let ahead = wanted.iter().find(|w| w.frame == expected).unwrap();
            reader.request(next);
            let read = reader
                .wait(1, ahead, true, Duration::from_secs(5))
                .expect("the previous picture must not displace the upcoming one")
                .unwrap();
            assert_eq!(
                number_in(
                    &read.picture.luma,
                    read.picture.luma_stride,
                    read.picture.bits
                ),
                Some(expected)
            );
        }
    }

    #[test]
    fn a_small_budget_keeps_both_current_transition_layers_and_the_worker_stops_on_drop() {
        let Some(project) = project() else { return };
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        let reader = TrackReader::new(sources, 1).unwrap();
        let request = request(project, 24);
        let wanted = plan(&request);
        let current: Vec<_> = wanted.iter().filter(|want| want.frame == 24).collect();
        assert_eq!(current.len(), 2);
        reader.request(request);
        for want in &current {
            reader
                .wait(1, want, true, Duration::from_secs(5))
                .unwrap()
                .unwrap();
        }
        // Let the worker read and discard the larger future frames, then check the current pair.
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(reader.shared.lock().ready.len(), 2);
        assert!(current
            .iter()
            .all(|want| reader.ready(1, want, true).is_some()));
        let shared = Arc::downgrade(&reader.shared);
        drop(reader);
        let until = Instant::now() + Duration::from_secs(5);
        while shared.upgrade().is_some() {
            assert!(
                Instant::now() < until,
                "track reader still alive after drop"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The plan of a request as it was made before the timeline had an index: every clip of
    /// the track is looked at for one that begins within reach, the right clip of every
    /// transition is looked for among them all, and each frame is asked of the timeline.
    fn plan_looked_through(request: &Request) -> Vec<Want> {
        let Some(timeline) = request.project.timelines.get(request.timeline) else {
            return Vec::new();
        };
        let Some(track) = timeline.tracks.get(request.track) else {
            return Vec::new();
        };
        if !track.enabled || track.kind != TrackKind::Video {
            return Vec::new();
        }
        let speed = i64::from(request.speed);
        let direction = if speed < 0 { -1 } else { 1 };
        let reach = i64::from(timeline.rate.num.div_ceil(timeline.rate.den)) * speed.abs().max(1);
        let ahead = |frame: i64| {
            frame >= 0
                && if direction > 0 {
                    frame >= request.frame && frame <= request.frame.saturating_add(reach)
                } else {
                    frame <= request.frame && frame >= request.frame.saturating_sub(reach)
                }
        };
        let mut frames = vec![request.frame];
        if !request.scrubbing {
            for step in 1..4 {
                frames.push(request.frame.saturating_add(speed * step));
            }
            for clip in track.clips.iter().filter(|clip| clip.enabled) {
                let first = if direction > 0 {
                    clip.start
                } else {
                    clip.end() - 1
                };
                if ahead(first) {
                    frames.extend([first, first.saturating_add(direction)]);
                }
            }
            for transition in &track.transitions {
                if let Some(right) = track.clips.iter().find(|clip| clip.id == transition.right) {
                    let (after, before) = transition.handles();
                    let first = if direction > 0 {
                        right.start - before
                    } else {
                        right.start + after - 1
                    };
                    if ahead(first) {
                        frames.extend([first, first.saturating_add(direction)]);
                    }
                }
            }
        }
        frames.retain(|&frame| ahead(frame));
        frames.sort_unstable_by_key(|frame| frame.abs_diff(request.frame));
        frames.dedup();
        let mut wanted: Vec<Want> = Vec::new();
        for frame in frames {
            for layer in resolve::video_of_track_at(timeline, &request.project, track, frame) {
                if let Content::Media { media, tick } = layer.content {
                    let want = Want {
                        clip: layer.clip,
                        media,
                        tick,
                        frame,
                    };
                    let second = layer
                        .blend
                        .filter(|_| !request.scrubbing)
                        .map(|blend| want.second(blend.tick));
                    for want in std::iter::once(want).chain(second) {
                        if !wanted.iter().any(|old| old.same_source(&want)) {
                            wanted.push(want);
                        }
                    }
                }
            }
        }
        wanted
    }

    /// The project with 40 clips more on its track, of 3, 5, 8 and 13 frames in turn, the first
    /// at frame 200 and each beginning where the one before it ends but every seventh, which
    /// begins 4 frames on; every third of them is off, and every fourth mixes two pictures at
    /// half its speed. There is a transition of 2 or 3 frames about every second cut, of each
    /// kind and alignment in turn, and one that names a clip that the track has not.
    fn crowded() -> Option<Arc<Project>> {
        let mut project = project()?;
        let track = &mut Arc::make_mut(&mut project).timelines[0].tracks[0];
        let pattern = track.clips[0].clone();
        let mut start = 200;
        for (k, length) in [3_i64, 5, 8, 13].into_iter().cycle().take(40).enumerate() {
            if k % 7 == 6 {
                start += 4;
            }
            let mut clip = pattern.clone();
            clip.id = format!("k{k}");
            (clip.start, clip.length) = (start, length);
            clip.enabled = k % 3 != 2;
            if k % 4 == 1 {
                clip.speed = clavilux_model::Speed { num: 1, den: 2 };
                clip.retime_process = clavilux_model::retime::RetimeProcess::FrameBlend;
            }
            let meets = track.clips.last().is_some_and(|last| last.end() == start);
            if k % 2 == 1 && meets {
                track.transitions.push(Transition {
                    id: format!("y{k}"),
                    left: format!("k{}", k - 1),
                    right: clip.id.clone(),
                    length: 2 + i64::from(k % 4 == 3),
                    kind: [TransitionKind::Dissolve, TransitionKind::DipBlack][k / 2 % 2],
                    align: [Alignment::Center, Alignment::Start, Alignment::End][k / 2 % 3],
                    fade_in_level_db: clavilux_model::CrossfadeLevel::Zero,
                    fade_out_level_db: clavilux_model::CrossfadeLevel::Zero,
                    smooth: None,
                });
            }
            start += length;
            track.clips.push(clip);
        }
        let mut loose = track.transitions[0].clone();
        loose.id = "loose".into();
        loose.right = "gone".into();
        track.transitions.push(loose);
        Some(project)
    }

    /// Check that the plans of `project` at each of some frames, played forward and backward
    /// at two speeds and scrubbed, are those made by looking through its track: without an
    /// index in the request, and with the one of the project.
    fn plans_agree(project: &Arc<Project>) {
        let index = Arc::new(resolve::Snapshot::of(Arc::clone(project), 0).unwrap());
        let ways = [(1, false), (-1, false), (2, false), (-4, false), (1, true)];
        for frame in (-2..130).chain(190..520).step_by(3) {
            for (speed, scrubbing) in ways {
                let mut request = request(Arc::clone(project), frame);
                (request.speed, request.scrubbing) = (speed, scrubbing);
                let looked = plan_looked_through(&request);
                assert_eq!(plan(&request), looked, "frame {frame} at {speed}");
                request.index = Some(Arc::clone(&index));
                assert_eq!(plan(&request), looked, "frame {frame} at {speed}");
            }
        }
    }

    #[test]
    fn a_plan_made_with_the_index_of_the_timeline_is_the_plan_made_by_looking_through_its_track() {
        let Some(project) = crowded() else { return };
        plans_agree(&project);
        // And of a track as no operation leaves it: its clips out of order, two of one id.
        let mut swapped = Arc::clone(&project);
        Arc::make_mut(&mut swapped).timelines[0].tracks[0]
            .clips
            .swap(4, 30);
        plans_agree(&swapped);
        let mut twice = Arc::clone(&project);
        let clips = &mut Arc::make_mut(&mut twice).timelines[0].tracks[0].clips;
        clips[20].id = clips[9].id.clone();
        plans_agree(&twice);
    }

    #[test]
    fn an_index_of_another_project_than_the_one_of_the_request_is_not_asked() {
        let Some(project) = project() else { return };
        // The index is of the project as it was; the request is of one whose first clip is
        // read from another place, the same but for that.
        let index = Arc::new(resolve::Snapshot::of(Arc::clone(&project), 0).unwrap());
        let mut changed = Arc::clone(&project);
        let timeline = &mut *Arc::make_mut(&mut changed).timelines[0];
        if let clavilux_model::project::Source::Media { source_in, .. } =
            &mut timeline.tracks[0].clips[0].source
        {
            source_in.ticks = timeline.rate.ticks_of(20, source_in.scale);
        }
        let was = plan(&request(Arc::clone(&project), 10));
        let mut asked = request(Arc::clone(&changed), 10);
        let alone = plan(&asked);
        assert_ne!(alone, was);
        asked.index = Some(Arc::clone(&index));
        assert_eq!(plan(&asked), alone);
        // Nor is it asked of a timeline that the project has not.
        asked.timeline = 3;
        assert_eq!(plan(&asked), []);
    }

    #[test]
    fn the_frames_of_a_clip_that_are_drawn_from_the_render_cache_are_not_read_ahead() {
        let Some(project) = project() else { return };
        let mut composed = (*project).clone();
        for clip in &mut composed.timelines[0].tracks[0].clips {
            clip.fusion = Some(clavilux_model::fusion::Composition::default());
        }
        let composed = Arc::new(composed);
        let read = plan(&request(Arc::clone(&composed), 10));
        assert!(read.iter().any(|want| want.clip == "c1"), "{read:?}");
        // The frames of c1 from 11 on are in the cache: of c1, the frame 10 alone is read.
        let cached: super::super::cache::Skip =
            Arc::new(|clip: &str, frame: i64, _: f64| clip == "c1" && frame > 10);
        let skipping = Request {
            cached: Some(cached),
            ..request(Arc::clone(&composed), 10)
        };
        let frames: Vec<i64> = plan(&skipping)
            .iter()
            .filter(|want| want.clip == "c1")
            .map(|want| want.frame)
            .collect();
        assert_eq!(frames, [10]);
        // A clip without a composition is read whatever the cache says: it is never drawn
        // from it.
        let plain = Request {
            cached: Some(Arc::new(|_: &str, _: i64, _: f64| true)),
            ..request(project, 10)
        };
        assert_eq!(plan(&plain), plan(&request(plain.project.clone(), 10)));
    }

    #[test]
    fn the_frames_drawn_from_the_render_cache_of_their_spans_read_nothing_ahead() {
        let Some(project) = project() else { return };
        let read = plan(&request(Arc::clone(&project), 10));
        assert!(read.iter().any(|want| want.frame > 10), "{read:?}");
        // The frames from 11 on are drawn from their spans: of every clip, the frame 10 alone
        // is read.
        let spanned: super::super::cache::span::Spanned = Arc::new(|frame: i64| frame > 10);
        let skipping = Request {
            spanned: Some(spanned),
            ..request(Arc::clone(&project), 10)
        };
        let frames: Vec<i64> = plan(&skipping).iter().map(|want| want.frame).collect();
        assert_ne!(frames, [] as [i64; 0]);
        assert!(frames.iter().all(|frame| *frame == 10), "{frames:?}");
        // Within a run of spans, the frame after it is read before it is come to.
        let run: super::super::cache::span::Spanned =
            Arc::new(|frame: i64| (10..20).contains(&frame));
        let within = Request {
            spanned: Some(run),
            ..request(Arc::clone(&project), 10)
        };
        let frames: Vec<i64> = plan(&within).iter().map(|want| want.frame).collect();
        assert!(frames.contains(&20), "{frames:?}");
        assert!(frames.iter().all(|frame| *frame >= 20), "{frames:?}");
        // Every frame drawn from its span: nothing is read.
        let all = Request {
            spanned: Some(Arc::new(|_: i64| true)),
            ..request(project, 10)
        };
        assert_eq!(plan(&all), [] as [Want; 0]);
    }
}
