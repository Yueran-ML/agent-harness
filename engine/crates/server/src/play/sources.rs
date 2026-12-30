//! Decoders borrowed by track readers without holding the pool lock during file I/O.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use clavilux_media::{Converter, Hardware, MediaError, NativePicture, VideoDecoder};
use clavilux_model::{Identity, Media, Project, Rate, Time};

use super::camera_raw::{RawRead, Raws};
use crate::transport::{Again, Source};
use crate::video_ai::draw::Wanted;
use crate::video_ai::Hooks;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Input {
    media: String,
    path: PathBuf,
    identity: Identity,
    source: Source,
    /// Whether it is the file that Super Scale made of the media, read in place of its own
    /// (video spec §10.4).
    scaled: bool,
    rate: Rate,
    still: bool,
    duration: Time,
    rotation: i16,
    /// Whether its pictures are mirrored before they are turned, as its facts say.
    mirror: bool,
    proxy_version: u64,
}

impl Input {
    fn of(media: &Media, proxy: bool) -> Option<Self> {
        let video = media.facts.video.as_ref()?;
        let path = if proxy {
            &crate::proxy::usable(media)?.path
        } else {
            &media.path
        };
        Some(Self {
            media: media.id.clone(),
            path: PathBuf::from(path),
            identity: media.identity.clone(),
            source: if proxy {
                Source::Proxy
            } else {
                Source::Original
            },
            scaled: false,
            rate: video.rate,
            still: video.still,
            duration: media.facts.duration,
            rotation: video.rotation,
            mirror: video.mirror,
            proxy_version: 0,
        })
    }

    /// This input of the media's own file, read from the file that Super Scale made of it at
    /// `path` in its place: the same frames, at the media's rate.
    fn scaled_from(self, path: &std::path::Path) -> Self {
        Self {
            path: path.to_path_buf(),
            scaled: true,
            ..self
        }
    }

    fn same_key(&self, other: &Self) -> bool {
        self.media == other.media && self.source == other.source
    }

    fn frame(&self, tick: i64) -> i64 {
        if self.still {
            return 0;
        }
        // Source frame n starts at floor(n * scale * den / num), as Rate::ticks_of and
        // span::source_tick do; the model inverts those integer boundaries, and the grades
        // count their keys by the same frames (span::media_frame). Flooring tick*num/per would
        // show frame 0 at the first frame's boundary (614 ticks for 25 fps in scale 15360).
        // This does not round fractional-speed positions up by half a frame: a tick before the
        // boundary still belongs to the preceding frame.
        clavilux_model::span::media_frame(tick, self.rate, self.duration)
    }
}

struct Reader {
    decoder: VideoDecoder,
    converter: Converter,
    // A single idle picture is enough: track queues own the read-ahead pictures. Reuse only
    // when no queue, compositor or view still holds it. Pictures keep the sampling of chroma of
    // their file, and say how their codes are made R'G'B' (their matrix and range).
    picture: Arc<NativePicture>,
    /// The session of the graphics card that the decoder may use, if it was given one.
    _session: Option<Session>,
}

/// The decoders that may use the graphics card at once, of every pool of the engine together:
/// those of the timeline monitor and those of an export. A card decodes a few streams at once
/// well, and fails or slows every one of them past that; a decoder opened beyond the limit
/// decodes on the processor.
pub struct Sessions {
    most: usize,
    open: std::sync::atomic::AtomicUsize,
}

/// The most decoders of all pools together that use the graphics card at once.
const MAX_HARDWARE: usize = 12;

impl Sessions {
    pub fn new(most: usize) -> Self {
        Self {
            most,
            open: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// The sessions shared by every pool of the engine.
    pub fn shared() -> Arc<Sessions> {
        static SHARED: std::sync::OnceLock<Arc<Sessions>> = std::sync::OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Sessions::new(MAX_HARDWARE))))
    }

    fn take(self: &Arc<Self>) -> Option<Session> {
        use std::sync::atomic::Ordering;
        self.open
            .try_update(Ordering::AcqRel, Ordering::Acquire, |open| {
                (open < self.most).then_some(open + 1)
            })
            .ok()?;
        Some(Session(Arc::clone(self)))
    }

    #[cfg(test)]
    fn open(&self) -> usize {
        self.open.load(std::sync::atomic::Ordering::Acquire)
    }
}

/// A decoder's leave to use the graphics card, given back when it is closed.
struct Session(Arc<Sessions>);

impl Drop for Session {
    fn drop(&mut self) {
        self.0
            .open
            .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

struct Slot {
    input: Input,
    clip: String,
    reader: Option<Reader>,
    id: u64,
    used: u64,
    busy: bool,
    retired: bool,
}

#[derive(Default)]
struct Pool {
    slots: Vec<Slot>,
    limit: usize,
    next: u64,
    clock: u64,
    failed: Vec<Input>,
    proxy_versions: Vec<(String, u64)>,
    /// How many tracks read each media at once, as the monitor tells.
    demand: std::collections::BTreeMap<String, usize>,
}

impl Pool {
    /// How many decoders one media may have: two for each track that reads it (a transition
    /// reads two places of a track at once), two at least, and never more than the pool. Three
    /// tracks of one media at one frame would otherwise take turns with two decoders, each
    /// turn opening a decoder and seeking again.
    fn per_key(&self, media: &str) -> usize {
        let tracks = self.demand.get(media).copied().unwrap_or(1);
        (2 * tracks).clamp(MAX_PER_KEY, self.limit)
    }

    fn proxy_version(&self, media: &str) -> u64 {
        self.proxy_versions
            .iter()
            .find(|(id, _)| id == media)
            .map_or(0, |(_, version)| *version)
    }
}

#[derive(Clone)]
pub struct Sources {
    shared: Arc<Mutex<Pool>>,
    grid: bool,
    hardware: Hardware,
    again: Again,
    sessions: Arc<Sessions>,
    /// The clips of camera raw that it reads, which libav never opens.
    raw: Raws,
    /// The hooks of what models make of the pictures that it reads (video spec §7.8): off until
    /// the path that draws with it is given them.
    video: Hooks,
    /// What that path wants of what models make: a stand-in where it is not made yet (a
    /// preview), or what is made there and then (an export).
    wanted: Wanted,
}

#[derive(Clone)]
pub struct Read {
    pub picture: Arc<NativePicture>,
    pub exact: bool,
    pub source: Source,
    pub rotation: i16,
    pub provenance: Provenance,
    /// The tier that it was developed at, of a picture of camera raw; none of any other.
    pub raw: Option<RawRead>,
    /// Whether Super Scale is in force for its media and this is the picture of the media's own
    /// file, read in place of the file of Super Scale that is not made (video spec §10.4): a
    /// stand-in, which the seam of models' pictures flags (`video_ai::draw::source`).
    pub scaled_pending: bool,
}

/// The input and actual decoded frame of this picture, independent of any later request.
/// Identity is the model's existing identity, not a new file digest, and stays server-side.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Provenance {
    pub clip: String,
    pub media: String,
    #[serde(skip)]
    pub identity: Identity,
    pub source: Source,
    pub proxy_version: u64,
    pub requested_tick: Time,
    pub requested_frame: i64,
    pub decoded_frame: i64,
    pub decoded_tick: Time,
}

struct Lease {
    sources: Sources,
    id: u64,
    reader: Option<Reader>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut pool = self.sources.lock();
        if let Some(index) = pool.slots.iter().position(|slot| slot.id == self.id) {
            if pool.slots[index].retired {
                pool.slots.remove(index);
            } else {
                let slot = &mut pool.slots[index];
                slot.reader = self.reader.take();
                slot.busy = false;
            }
        }
    }
}

impl Lease {
    fn read(
        &mut self,
        input: &Input,
        clip: &str,
        tick: i64,
        scrubbing: bool,
    ) -> Result<Read, MediaError> {
        if self.reader.is_none() {
            let session = (self.sources.hardware == Hardware::Auto)
                .then(|| self.sources.sessions.take())
                .flatten();
            let hardware = if session.is_some() {
                Hardware::Auto
            } else {
                Hardware::Off
            };
            // A proxy and a file of Super Scale are read at the rate of their media, so that
            // their frames are its frames.
            let rate = (input.source == Source::Proxy || input.scaled).then_some(input.rate);
            let mut decoder = if self.sources.grid {
                VideoDecoder::open_for_grid(&input.path, hardware, rate)?
            } else if let Some(rate) = rate {
                VideoDecoder::open_at_rate(&input.path, hardware, rate)?
            } else {
                VideoDecoder::open(&input.path, hardware)?
            };
            // Mirrored as its facts say, as it is turned by their rotation.
            decoder.set_mirrored(input.mirror);
            let accelerated = decoder.path_used() != clavilux_media::HardwarePath::Software;
            self.reader = Some(Reader {
                decoder,
                converter: Converter::new(),
                picture: Arc::default(),
                _session: session.filter(|_| accelerated),
            });
        }
        let reader = self.reader.as_mut().expect("opened above");
        let requested = input.frame(tick);
        let frame = if scrubbing {
            reader
                .decoder
                .keyframe_at_or_before(requested)
                .unwrap_or(requested)
        } else {
            requested
        };
        // Avoid a full copy when this buffer is still held by a ready frame or the view.
        if Arc::get_mut(&mut reader.picture).is_none() {
            reader.picture = Arc::default();
        }
        let picture = Arc::get_mut(&mut reader.picture).expect("the reader owns this buffer");
        let decoded = reader.decoder.decoded_at(frame)?;
        match reader.converter.native_into(&decoded, picture) {
            Err(MediaError::Device(why)) => {
                drop(decoded);
                reader.decoder.device_failed(&why);
                let decoded = reader.decoder.decoded_at(frame)?;
                reader.converter.native_into(&decoded, picture)?;
            }
            result => result?,
        }
        Ok(Read {
            picture: Arc::clone(&reader.picture),
            exact: frame == requested,
            source: input.source,
            rotation: input.rotation,
            provenance: Provenance {
                clip: clip.into(),
                media: input.media.clone(),
                identity: input.identity.clone(),
                source: input.source,
                proxy_version: input.proxy_version,
                requested_tick: Time {
                    ticks: tick,
                    scale: input.duration.scale,
                },
                requested_frame: requested,
                decoded_frame: reader.picture.frame,
                decoded_tick: Time {
                    ticks: input
                        .rate
                        .ticks_of(reader.picture.frame, input.duration.scale),
                    scale: input.duration.scale,
                },
            },
            raw: None,
            scaled_pending: false,
        })
    }
}

const MAX_DECODERS: usize = 12;
const MAX_PER_KEY: usize = 2;

impl Sources {
    pub fn new(hardware: Hardware, again: Again) -> Self {
        Self::with_sessions(hardware, again, Sessions::shared())
    }

    pub fn with_sessions(hardware: Hardware, again: Again, sessions: Arc<Sessions>) -> Self {
        Self::pool(hardware, again, sessions, false)
    }

    /// The optional 4×4 grid needs a persistent reader per angle. Its hardware sessions
    /// remain independent of the timeline and are still capped by `GRID_HARDWARE`.
    pub(super) fn for_grid(again: Again) -> Self {
        Self::pool(
            Hardware::Auto,
            again,
            Arc::new(Sessions::new(super::multicam::GRID_HARDWARE)),
            true,
        )
    }

    fn pool(hardware: Hardware, again: Again, sessions: Arc<Sessions>, grid: bool) -> Self {
        let limit = if grid {
            super::multicam::cells(4)
        } else {
            MAX_DECODERS
        };
        Self {
            grid,
            shared: Arc::new(Mutex::new(Pool {
                limit,
                ..Pool::default()
            })),
            hardware,
            again,
            sessions,
            raw: Raws::default(),
            video: Hooks::default(),
            wanted: Wanted::Preview,
        }
    }

    /// Draw what it reads with the hooks of what models make, as `wanted` wants it (video spec
    /// §7.8): what the seam of models' pictures reads of it (`video_ai::draw::source`).
    pub(crate) fn set_video(&mut self, hooks: Hooks, wanted: Wanted) {
        self.video = hooks;
        self.wanted = wanted;
    }

    /// The hooks of what models make of what it reads, and what its path wants of them.
    #[allow(
        dead_code,
        reason = "read by the seam of models' pictures, which V2-09 writes in wave 2"
    )]
    pub(crate) fn video(&self) -> (&Hooks, Wanted) {
        (&self.video, self.wanted)
    }

    /// This pool, reading camera raw by the sources of `raw` in place of those of the process.
    #[cfg(test)]
    pub(super) fn with_raws(mut self, raw: Raws) -> Self {
        self.raw = raw;
        self
    }

    /// Tell how many tracks read each media now, so that each may keep a decoder.
    pub fn demand(&self, demand: &std::collections::BTreeMap<String, usize>) {
        let mut pool = self.lock();
        pool.demand.clone_from(demand);
        pool.slots.retain_mut(|slot| {
            if !demand.contains_key(&slot.input.media) {
                slot.retired = true;
                return slot.busy;
            }
            true
        });
    }

    fn lock(&self) -> MutexGuard<'_, Pool> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // Reserve before opening. Even readers still opening count towards the limits. Busy
    // slots are never evicted and no decoder or file I/O happens with the pool locked.
    fn borrow(&self, input: &Input, clip: &str) -> Option<Lease> {
        let mut pool = self.lock();
        let same: Vec<_> = pool
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.input.same_key(input))
            .map(|(i, _)| i)
            .collect();
        let matching = same.iter().copied().find(|&i| {
            let slot = &pool.slots[i];
            !slot.busy && !slot.retired && slot.input == *input && slot.clip == clip
        });
        let index = if let Some(index) = matching {
            index
        } else {
            let replace = if same.len() >= pool.per_key(&input.media) {
                same.iter()
                    .copied()
                    .filter(|&i| !pool.slots[i].busy)
                    .min_by_key(|&i| pool.slots[i].used)
            } else if pool.slots.len() >= pool.limit {
                pool.slots
                    .iter()
                    .enumerate()
                    .filter(|(_, slot)| !slot.busy)
                    .min_by_key(|(_, slot)| slot.used)
                    .map(|(i, _)| i)
            } else {
                Some(pool.slots.len())
            }?;
            if replace < pool.slots.len() {
                // Same key and file, different clip: reuse the decoder at this position.
                // A changed path/identity must reopen, even though the key is unchanged.
                let slot = &mut pool.slots[replace];
                if slot.input != *input || slot.retired {
                    slot.reader = None;
                }
                slot.input = input.clone();
                slot.clip = clip.into();
                slot.retired = false;
            } else {
                let id = pool.next;
                pool.next += 1;
                pool.slots.push(Slot {
                    input: input.clone(),
                    clip: clip.into(),
                    reader: None,
                    id,
                    used: 0,
                    busy: false,
                    retired: false,
                });
            }
            replace
        };
        pool.clock += 1;
        let clock = pool.clock;
        let slot = &mut pool.slots[index];
        slot.used = clock;
        slot.busy = true;
        Some(Lease {
            sources: self.clone(),
            id: slot.id,
            reader: slot.reader.take(),
        })
    }

    /// As [`Sources::picture_of`], of media alone: with no project, and at its whole size.
    #[cfg(test)]
    pub fn picture(
        &self,
        media: &Media,
        clip: &str,
        tick: i64,
        proxies: bool,
        scrubbing: bool,
    ) -> Result<Option<Read>, MediaError> {
        self.picture_of(None, media, clip, tick, proxies, scrubbing, None)
    }

    /// Read the source tick resolved by the model. `None` means all suitable readers are
    /// temporarily borrowed: a track reader may retry, without blocking other tracks.
    ///
    /// Camera raw is developed as the clip `clip` of `project` has it set (as its media alone
    /// has, with no project), for a picture shown at `shown` pixels, or at its whole size
    /// where none is given (see [`super::camera_raw`]); neither says anything of other media.
    #[allow(
        clippy::too_many_arguments,
        reason = "what is read, and how camera raw is developed"
    )]
    pub fn picture_of(
        &self,
        project: Option<&Project>,
        media: &Media,
        clip: &str,
        tick: i64,
        proxies: bool,
        scrubbing: bool,
        shown: Option<(u32, u32)>,
    ) -> Result<Option<Read>, MediaError> {
        use crate::video_ai::made::super_scale::{self, Reading};
        let mut short_proxy = None;
        // A proxy of camera raw developed with settings that are no longer in force is not read.
        let proxies = proxies && crate::proxy::current(project, media);
        if let Some(mut input) = proxies.then(|| Input::of(media, true)).flatten() {
            let failed = {
                let pool = self.lock();
                input.proxy_version = pool.proxy_version(&input.media);
                pool.failed.contains(&input)
            };
            if !failed {
                let Some(mut lease) = self.borrow(&input, clip) else {
                    return Ok(None);
                };
                match lease.read(&input, clip, tick, scrubbing) {
                    Ok(read) => return Ok(Some(read)),
                    Err(MediaError::OutOfRange { .. }) => short_proxy = Some(input),
                    Err(_) => {
                        drop(lease);
                        self.failed_proxy(&input);
                    }
                }
            }
        }
        // Camera raw is read by its source and never by libav; nothing else is touched by it.
        if let Some(read) = self.raw.picture(project, media, clip, tick, shown) {
            return read.map(Some);
        }
        // Super Scale (video spec §10.4): the file that it made, in place of the media's own,
        // where it is in force, current and there; with no project, none is in force.
        let reading = project.map_or(Reading::Original, |project| {
            super_scale::reading(project, media)
        });
        if let Reading::Scaled(path) = &reading {
            let scaled = Input::of(media, false).map(|input| input.scaled_from(path));
            if let Some(input) = scaled.filter(|input| !self.lock().failed.contains(input)) {
                let Some(mut lease) = self.borrow(&input, clip) else {
                    return Ok(None);
                };
                match lease.read(&input, clip, tick, scrubbing) {
                    Ok(read) => return Ok(Some(read)),
                    // A frame past the end of the scaled file: the media's own stands in.
                    Err(MediaError::OutOfRange { .. }) => {}
                    Err(_) => {
                        drop(lease);
                        self.failed_scaled(&input);
                    }
                }
            }
        }
        let input = Input::of(media, false).ok_or(MediaError::NoVideo)?;
        let Some(mut lease) = self.borrow(&input, clip) else {
            return Ok(None);
        };
        let mut read = lease.read(&input, clip, tick, scrubbing)?;
        drop(lease);
        // Where Super Scale is in force and its file is not read, the media's own stands in.
        read.scaled_pending = reading != Reading::Original;
        // An ordinary end of video must not mark a proxy broken (audio may be longer).
        // It is truncated only if the original can actually supply the missing frame.
        if let Some(input) = short_proxy {
            self.failed_proxy(&input);
        }
        Ok(Some(read))
    }

    fn failed_proxy(&self, input: &Input) {
        // Close idle readers before repair. In-flight readers are retired on return. The
        // callback asks for regeneration without deleting by path: another track may still
        // read it, or a new proxy may already be replacing it at that same path.
        let repair = {
            let mut pool = self.lock();
            if pool.proxy_version(&input.media) != input.proxy_version {
                return;
            }
            let first = !pool.failed.contains(input);
            if first {
                pool.failed.push(input.clone());
            }
            for slot in &mut pool.slots {
                if slot.input == *input {
                    slot.retired = true;
                }
            }
            pool.slots.retain(|slot| !slot.retired || slot.busy);
            first
        };
        if repair {
            (self.again)(&input.media, None);
        }
    }

    /// A file of Super Scale that could not be read: not tried again, its readers closed, until
    /// another is recorded (another path or identity is another input). Nothing is asked to make
    /// it again, as of a proxy: the media's own is read in its place, a stand-in.
    fn failed_scaled(&self, input: &Input) {
        let mut pool = self.lock();
        if !pool.failed.contains(input) {
            pool.failed.push(input.clone());
        }
        for slot in &mut pool.slots {
            if slot.input == *input {
                slot.retired = true;
            }
        }
        pool.slots.retain(|slot| !slot.retired || slot.busy);
    }

    /// A freshly written proxy at the same path is a new input, not a cached failure or an
    /// already open old file. In-flight work is allowed to finish on its project snapshot.
    pub fn proxy_ready(&self, media: &str) {
        let mut pool = self.lock();
        if let Some((_, version)) = pool.proxy_versions.iter_mut().find(|(id, _)| id == media) {
            *version += 1;
        } else {
            pool.proxy_versions.push((media.into(), 1));
        }
        pool.failed.retain(|input| input.media != media);
        for slot in &mut pool.slots {
            if slot.input.media == media && slot.input.source == Source::Proxy {
                slot.retired = true;
            }
        }
        pool.slots.retain(|slot| !slot.retired || slot.busy);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::test_media::{media, number_in, Sample};
    use clavilux_model::Proxy;

    pub(in crate::play) fn sample() -> Option<Media> {
        sample_of(Sample::Fhd)
    }

    pub(in crate::play) fn sample_of(sample: Sample) -> Option<Media> {
        let made = media(sample)?;
        let facts = clavilux_media::probe(&made.path).unwrap();
        Some(Media {
            id: "m1".into(),
            path: made.path.to_string_lossy().into_owned(),
            // A mismatched original would disqualify the proxy before any decoder opened it.
            identity: clavilux_media::identity(&made.path).unwrap(),
            facts,
            proxy: None,
            name: "Numbered frames".into(),
            bin: None,
            mark_in: None,
            mark_out: None,
            color_override: clavilux_model::ColorOverride::default(),
            audio_config: None,
            slate: clavilux_model::Slate::default(),
            raw: None,
            read_by: None,
            ai: clavilux_model::ai::MediaAi::default(),
        })
    }

    fn ticks(media: &Media, frame: i64) -> i64 {
        let rate = media.facts.video.as_ref().unwrap().rate;
        i64::try_from(
            i128::from(frame) * i128::from(media.facts.duration.scale) * i128::from(rate.den)
                / i128::from(rate.num),
        )
        .unwrap()
    }

    fn assert_frame(read: &Read, frame: i64) {
        let picture = &read.picture;
        assert_eq!(picture.frame, frame);
        assert_eq!(
            number_in(&picture.luma, picture.luma_stride, picture.bits),
            Some(frame)
        );
    }

    #[test]
    fn source_frame_boundaries_use_the_models_quantized_ticks() {
        let Some(mut media) = sample() else { return };
        for (rate, scale) in [
            (Rate { num: 25, den: 1 }, 15360),
            (
                Rate {
                    num: 30000,
                    den: 1001,
                },
                1000,
            ),
            (
                Rate {
                    num: 24000,
                    den: 1001,
                },
                90000,
            ),
        ] {
            media.facts.video.as_mut().unwrap().rate = rate;
            media.facts.duration = Time {
                ticks: i64::from(scale) * 10,
                scale,
            };
            let input = Input::of(&media, false).unwrap();
            for frame in 1..200 {
                let boundary = rate.ticks_of(frame, scale);
                assert_eq!(
                    input.frame(boundary),
                    frame,
                    "{rate:?}, {scale}, {boundary}"
                );
                assert_eq!(input.frame(boundary - 1), frame - 1);
            }
        }
    }

    #[test]
    fn the_grid_can_keep_sixteen_angles_open_but_not_a_seventeenth() {
        let Some(mut media) = sample() else { return };
        let sources = Sources::for_grid(Arc::new(|_, _| {}));
        let mut held = Vec::new();
        for id in 0..16 {
            media.id = format!("angle{id}");
            let input = Input::of(&media, false).unwrap();
            held.push(sources.borrow(&input, "clip").unwrap());
        }
        media.id = "extra".into();
        let extra = Input::of(&media, false).unwrap();
        assert!(sources.borrow(&extra, "clip").is_none());
        held.pop();
        assert!(sources.borrow(&extra, "clip").is_some());
        assert_eq!(sources.lock().slots.len(), 16);
        assert_eq!(sources.sessions.most, 4);
    }

    #[test]
    fn all_twelve_borrowed_readers_block_a_thirteenth_and_a_failed_open_returns_its_slot() {
        let Some(mut media) = sample() else { return };
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        let mut held = Vec::new();
        for id in 0..12 {
            media.id = format!("m{id}");
            held.push(
                sources
                    .borrow(&Input::of(&media, false).unwrap(), "clip")
                    .unwrap(),
            );
        }
        media.id = "extra".into();
        let input = Input::of(&media, false).unwrap();
        assert!(sources.borrow(&input, "clip").is_none());
        held.pop();
        assert!(sources.borrow(&input, "clip").is_some());
        drop(held);
        media.path = "no-such-timeline-source.mp4".into();
        assert!(sources.picture(&media, "bad", 0, false, false).is_err());
        assert!(sources.lock().slots.iter().all(|slot| !slot.busy));
    }

    #[test]
    fn pictures_held_by_other_frames_are_never_overwritten() {
        let Some(media) = sample() else { return };
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        let first = sources
            .picture(&media, "clip", 0, false, false)
            .unwrap()
            .unwrap();
        for frame in 1..5 {
            let read = sources
                .picture(&media, "clip", ticks(&media, frame), false, false)
                .unwrap()
                .unwrap();
            assert_frame(&read, frame);
            assert_frame(&first, 0);
        }
    }

    #[test]
    fn a_source_is_read_at_its_own_rate_including_backward_and_repeated_frames() {
        let Some(media) = sample() else { return };
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        for frame in [0, 1, 17, 17, 73, 72, 71, 0, 99] {
            let read = sources
                .picture(&media, "clip", ticks(&media, frame), false, false)
                .unwrap()
                .unwrap();
            assert_frame(&read, frame);
            assert!(read.exact);
            assert_eq!(read.source, Source::Original);
        }
    }

    #[test]
    fn two_positions_of_one_source_keep_separate_decoders_for_a_transition() {
        let Some(media) = sample() else { return };
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        for offset in 0..4 {
            for (clip, frame) in [("left", 70 + offset), ("right", 10 + offset)] {
                assert_frame(
                    &sources
                        .picture(&media, clip, ticks(&media, frame), false, false)
                        .unwrap()
                        .unwrap(),
                    frame,
                );
            }
        }
        let pool = sources.lock();
        assert_eq!(pool.slots.len(), 2);
        assert!(pool
            .slots
            .iter()
            .all(|slot| slot.reader.as_ref().unwrap().decoder.seeks() <= 1));
    }

    #[test]
    fn three_tracks_of_one_media_keep_a_decoder_each_instead_of_taking_turns() {
        let Some(media) = sample() else { return };
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        sources.demand(&[("m1".to_owned(), 3)].into_iter().collect());
        for offset in 0..6 {
            for (clip, frame) in [
                ("v1", 10 + offset),
                ("v2", 40 + offset),
                ("v3", 70 + offset),
            ] {
                assert_frame(
                    &sources
                        .picture(&media, clip, ticks(&media, frame), false, false)
                        .unwrap()
                        .unwrap(),
                    frame,
                );
            }
        }
        let pool = sources.lock();
        assert_eq!(pool.slots.len(), 3);
        // Each decoder sought once, to its clip; none was closed and opened again.
        assert!(pool
            .slots
            .iter()
            .all(|slot| slot.reader.as_ref().unwrap().decoder.seeks() <= 1));
    }

    #[test]
    fn decoders_past_the_cards_sessions_decode_on_the_processor() {
        let Some(mut media) = sample() else { return };
        let sessions = Arc::new(Sessions::new(1));
        let sources =
            Sources::with_sessions(Hardware::Auto, Arc::new(|_, _| {}), Arc::clone(&sessions));
        // An export's pool shares the sessions of the monitor's.
        let export =
            Sources::with_sessions(Hardware::Auto, Arc::new(|_, _| {}), Arc::clone(&sessions));
        let first = sources
            .picture(&media, "a", 0, false, false)
            .unwrap()
            .unwrap();
        assert_frame(&first, 0);
        let path = sources.lock().slots[0]
            .reader
            .as_ref()
            .unwrap()
            .decoder
            .path_used();
        let software = path == clavilux_media::HardwarePath::Software;
        assert_eq!(sessions.open(), usize::from(!software));
        // A software decoder gives the session back immediately. On a machine without
        // acceleration, occupy it here so the export still faces a full pool.
        let reserved = software.then(|| sessions.take().unwrap());
        assert_eq!(sessions.open(), 1);
        media.id = "m2".into();
        let second = export.picture(&media, "b", ticks(&media, 3), false, false);
        assert_frame(&second.unwrap().unwrap(), 3);
        assert_eq!(sessions.open(), 1);
        let pool = export.lock();
        assert_eq!(
            pool.slots[0].reader.as_ref().unwrap().decoder.path_used(),
            clavilux_media::HardwarePath::Software
        );
        drop(pool);
        drop(sources);
        drop(reserved);
        assert_eq!(
            sessions.open(),
            0,
            "a closed decoder gives its session back"
        );
    }

    #[test]
    fn borrowing_is_bounded_and_an_idle_decoder_is_evicted_in_lru_order() {
        let Some(mut media) = sample() else { return };
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        let original = Input::of(&media, false).unwrap();
        let first = sources.borrow(&original, "first").unwrap();
        let second = sources.borrow(&original, "second").unwrap();
        assert!(sources.borrow(&original, "third").is_none());
        drop((first, second));
        for id in 2..=11 {
            media.id = format!("m{id}");
            drop(
                sources
                    .borrow(&Input::of(&media, false).unwrap(), "clip")
                    .unwrap(),
            );
        }
        assert_eq!(sources.lock().slots.len(), 12);
        // Touch the older of m1's two readers. The untouched second reader is evicted.
        drop(sources.borrow(&original, "first").unwrap());
        media.id = "m12".into();
        drop(
            sources
                .borrow(&Input::of(&media, false).unwrap(), "clip")
                .unwrap(),
        );
        let pool = sources.lock();
        assert_eq!(pool.slots.len(), 12);
        let kept: Vec<_> = pool
            .slots
            .iter()
            .filter(|slot| slot.input.media == "m1")
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].clip, "first");
    }

    #[test]
    fn scrubbing_reads_a_key_frame_and_an_exact_read_then_settles() {
        let Some(media) = sample() else { return };
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        let tick = ticks(&media, 73);
        let quick = sources
            .picture(&media, "clip", tick, false, true)
            .unwrap()
            .unwrap();
        assert_frame(&quick, 50);
        assert!(!quick.exact);
        assert_eq!(quick.provenance.clip, "clip");
        assert_eq!(quick.provenance.media, media.id);
        assert_eq!(quick.provenance.identity, media.identity);
        assert_eq!(quick.provenance.requested_frame, 73);
        assert_eq!(quick.provenance.decoded_frame, 50);
        assert_eq!(quick.provenance.requested_tick.ticks, tick);
        let exact = sources
            .picture(&media, "clip", tick, false, false)
            .unwrap()
            .unwrap();
        assert_frame(&exact, 73);
        assert!(exact.exact);
        assert_eq!(exact.provenance.decoded_frame, 73);
    }

    #[test]
    fn a_broken_proxy_falls_back_once_and_a_replaced_proxy_is_tried_again() {
        let Some(mut media) = sample() else { return };
        let dir = tempfile::tempdir().unwrap();
        let proxy = dir.path().join("proxy.mp4");
        std::fs::write(&proxy, b"broken proxy").unwrap();
        media.proxy = Some(Proxy {
            path: proxy.to_string_lossy().into_owned(),
            width: 1920,
            height: 1080,
            codec: "h264".into(),
            digest_of_source: media.identity.digest.clone(),
        });
        let failures = Arc::new(Mutex::new(Vec::new()));
        let sources = Sources::new(Hardware::Off, {
            let failures = Arc::clone(&failures);
            Arc::new(move |media, _| failures.lock().unwrap().push(media.to_owned()))
        });
        for frame in [1, 2] {
            let read = sources
                .picture(&media, "clip", ticks(&media, frame), true, false)
                .unwrap()
                .unwrap();
            assert_frame(&read, frame);
            assert_eq!(read.source, Source::Original);
        }
        assert_eq!(*failures.lock().unwrap(), ["m1"]);
        std::fs::copy(&media.path, &proxy).unwrap();
        sources.proxy_ready("m1");
        let read = sources
            .picture(&media, "clip", ticks(&media, 3), true, false)
            .unwrap()
            .unwrap();
        assert_frame(&read, 3);
        assert_eq!(read.source, Source::Proxy);
        assert_eq!(read.provenance.source, Source::Proxy);
        assert_eq!(read.provenance.proxy_version, 1);
        assert_eq!(read.provenance.requested_frame, 3);
        assert_eq!(read.provenance.decoded_frame, 3);
        assert_eq!(read.provenance.decoded_tick.ticks, ticks(&media, 3));
    }

    #[test]
    fn a_truncated_proxy_falls_back_if_the_original_still_has_the_frame() {
        let Some(mut media) = sample() else { return };
        let Some(shorter) = crate::test_media::media(Sample::Prores) else {
            return;
        };
        media.proxy = Some(Proxy {
            path: shorter.path.to_string_lossy().into_owned(),
            width: 1920,
            height: 1080,
            codec: "prores".into(),
            digest_of_source: media.identity.digest.clone(),
        });
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        let first = sources
            .picture(&media, "clip", 0, true, false)
            .unwrap()
            .unwrap();
        assert_eq!(first.source, Source::Proxy);
        let read = sources
            .picture(&media, "clip", ticks(&media, 73), true, false)
            .unwrap()
            .unwrap();
        assert_frame(&read, 73);
        assert_eq!(read.source, Source::Original);
    }

    #[test]
    fn an_old_failed_read_cannot_invalidate_a_replacement_at_the_same_proxy_path() {
        let Some(mut media) = sample() else { return };
        media.proxy = Some(Proxy {
            path: media.path.clone(),
            width: 1920,
            height: 1080,
            codec: "h264".into(),
            digest_of_source: media.identity.digest.clone(),
        });
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        let old = Input::of(&media, true).unwrap();
        let held = sources.borrow(&old, "old read").unwrap();
        sources.proxy_ready("m1");
        // The old decoder reports a failure after the replacement finished writing.
        sources.failed_proxy(&old);
        drop(held);
        let read = sources
            .picture(&media, "new read", 0, true, false)
            .unwrap()
            .unwrap();
        assert_eq!(read.source, Source::Proxy);
        assert_eq!(sources.lock().failed, []);
    }

    /// m1 of `Sample::Fhd10` with a Super Scale of 2 of its own, and its file of Super Scale in
    /// `dir`: a copy of `Sample::Fhd`, of 8 bits, so that what is read of it is told apart from
    /// the media's own, of 10, recorded as made of it where `current`, else of another source.
    fn scaled_media(dir: &std::path::Path, current: bool) -> Option<Media> {
        use crate::video_ai::made::super_scale::{file_name, settings_digest, MODEL, VERSION};
        use clavilux_model::super_scale::{Scaled, SuperScale};
        let other = crate::test_media::media(Sample::Fhd)?;
        let mut media = sample_of(Sample::Fhd10)?;
        let scale = SuperScale::new(2);
        let settings = settings_digest(&scale, MODEL, VERSION);
        let path = dir.join(file_name(&media.id, 2, &settings)?);
        std::fs::copy(&other.path, &path).unwrap();
        let digest_of_source = if current {
            media.identity.digest.clone()
        } else {
            "f".repeat(64)
        };
        media.ai.super_scale = Some(scale);
        media.ai.scaled = Some(Scaled {
            path: path.to_string_lossy().into_owned(),
            width: 3840,
            height: 2160,
            codec: "prores".into(),
            digest_of_source,
            settings,
        });
        Some(media)
    }

    /// What the sources read of frame `frame` of `media` for c1, of `project` where one is given.
    fn read_of(sources: &Sources, project: Option<&Project>, media: &Media, frame: i64) -> Read {
        sources
            .picture_of(
                project,
                media,
                "c1",
                ticks(media, frame),
                false,
                false,
                None,
            )
            .unwrap()
            .unwrap()
    }

    #[test]
    fn the_file_of_super_scale_is_read_in_place_of_the_media_s_where_it_is_current_and_there() {
        let dir = tempfile::tempdir().unwrap();
        let Some(media) = scaled_media(dir.path(), true) else {
            return;
        };
        let project = Project::sample();
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        for frame in [0, 7, 3, 20] {
            let read = read_of(&sources, Some(&project), &media, frame);
            // The copy of 8 bits, at the frames and the rate of the media.
            assert_eq!(read.picture.bits, 8);
            assert_frame(&read, frame);
            assert!(!read.scaled_pending);
            assert_eq!(read.source, Source::Original);
        }
        // With no project, none is in force: the media's own, of 10 bits.
        let own = read_of(&sources, None, &media, 5);
        assert_eq!(own.picture.bits, 10);
        assert_frame(&own, 5);
        assert!(!own.scaled_pending);
    }

    #[test]
    fn the_media_s_own_file_stands_in_where_its_super_scale_is_not_made() {
        let dir = tempfile::tempdir().unwrap();
        let Some(stale) = scaled_media(dir.path(), false) else {
            return;
        };
        let project = Project::sample();
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        // A file of another source: the media's own, flagged as a stand-in.
        let read = read_of(&sources, Some(&project), &stale, 4);
        assert_eq!(read.picture.bits, 10);
        assert_frame(&read, 4);
        assert!(read.scaled_pending);
        // Current, and its file gone: a stand-in too.
        let current = scaled_media(dir.path(), true).unwrap();
        let path = current.ai.scaled.as_ref().unwrap().path.clone();
        std::fs::remove_file(path).unwrap();
        let gone = read_of(&sources, Some(&project), &current, 6);
        assert_eq!(gone.picture.bits, 10);
        assert!(gone.scaled_pending);
        // No Super Scale in force: the media's own, as it always was.
        let mut plain = stale.clone();
        plain.ai.super_scale = None;
        let read = read_of(&sources, Some(&project), &plain, 6);
        assert_eq!(read.picture.bits, 10);
        assert!(!read.scaled_pending);
    }
}
