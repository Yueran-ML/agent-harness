//! One background export of an immutable project snapshot, using original media and the
//! same compositor and graph of the sound as playback. Subtitles are sidecars, tracks of the
//! film, or burned into its picture. The sound may be exported alone (`"video": null`), and
//! each clip may be a film of its own (`"mode": "clips"`).

mod burn;
#[cfg(test)]
mod cache_tests;
mod clips;
#[cfg(test)]
mod colour;
#[cfg(test)]
mod fusion_ai_tests;
// HDR (studio5-vivid): the light of the content and HDR Vivid; `render.hdr.preview` is of it.
pub(crate) mod hdr;
pub(crate) mod output;
#[cfg(test)]
mod pictures;
mod sound;

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use clavilux_compose::flow::Pair;
use clavilux_compose::{
    Compositor, Fusion, Inner, LayerColor, Sampling, Scaling, Scene, SceneLayer, Source, Target,
    Text, Transform, YuvCoding,
};
use clavilux_media::{
    BitRate, Codec, ColorTags, DnxProfile, EncoderPath, Hardware, Mastering, MediaError,
    NativePicture, Picture, ProResProfile, Profile, Quality, SoundWriter, Timecode, Tracks,
    VideoOptions, VideoSettings, Writer,
};
use clavilux_model::fusion::{self, Fused};
use clavilux_model::{resolve, Project, TrackKind};
use serde::Deserialize;
use serde_json::json;

use crate::gpu::Graphics;
use crate::grading::{GradedLayer, Grading, LutPlaces, MissingLut};
use crate::managed::{self, Output};
use crate::play::{
    sources::{Read, Sources},
    Notify,
};
use crate::rpc::{self, Fault};
use crate::srt;
use crate::video_ai::draw::{self, Wanted};
use crate::video_ai::Hooks;

pub(crate) use clips::safe_name;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    timeline: String,
    path: PathBuf,
    /// The codec of the picture; none where there is no picture.
    #[serde(default)]
    codec: Option<VideoCodec>,
    #[serde(default)]
    quality: Option<VideoQuality>,
    /// The profile of the picture: of `ProRes`, one of its six; of H.264 and HEVC, one of
    /// theirs. Left out, that of the quality of `ProRes`, and High, Main or Main 10 of the
    /// others.
    #[serde(default)]
    profile: Option<VideoProfile>,
    /// Whether the picture has alpha, nothing where the timeline has nothing: of `ProRes` 4444
    /// and 4444 XQ alone.
    #[serde(default)]
    alpha: bool,
    /// The size of the picture of the file, and how the picture of the timeline is made that
    /// size. Left out, the size of the timeline.
    #[serde(default)]
    size: Option<SizeRequest>,
    /// The bits a second of the picture, a mean with a most. Left out, the rate is set by the
    /// quality.
    #[serde(default)]
    bitrate: Option<BitrateRequest>,
    /// The most frames from a key frame to the next. Left out, about 2 s of them.
    #[serde(default)]
    keyframe_interval: Option<u32>,
    /// The most B-frames between two frames that are not. Left out, as the encoder has it.
    #[serde(default)]
    b_frames: Option<u32>,
    /// The encoder, as libav names it (`hevc_nvenc`). Left out, the first that opens.
    #[serde(default)]
    encoder: Option<String>,
    /// The timecode of the first frame of the file (`01:00:00:00`). Left out, none is said.
    #[serde(default)]
    start_timecode: Option<String>,
    /// The frames a second of the film, where they are not the timeline's: the film lasts as
    /// long as the range does, and each of its frames shows the timeline at its own time.
    /// Left out, the rate of the timeline.
    #[serde(default)]
    rate: Option<clavilux_model::Rate>,
    /// How a frame of a film of another rate is made of the frames of the timeline about its
    /// time: the nearest, the two mixed, or the two moved along the motion between them and
    /// mixed. Left out, the nearest. It goes with `rate`.
    #[serde(default)]
    rate_conversion: Option<RateConversion>,
    /// Given as `null`, the sound is exported alone (`Some(())`); left out, with its picture.
    #[serde(default, deserialize_with = "given_as_null")]
    video: Option<()>,
    /// The sound: its bus, rate, codec and Audio Normalization (plan T6).
    #[serde(default)]
    audio: Option<sound::AudioRequest>,
    /// HDR (studio5-vivid): the light of the content known before the first frame, and HDR
    /// Vivid (`render/hdr.rs`).
    #[serde(default)]
    hdr: Option<hdr::Request>,
    range: Option<FrameRange>,
    /// The tracks of subtitles of the timeline that are written beside the film, each as an SRT,
    /// shown or hidden, as the Deliver page of `DaVinci` has a box to tick for each.
    #[serde(default)]
    subtitle_tracks: Vec<String>,
    /// How the tracks of `subtitle_tracks` are written: as SRT beside the film, as `WebVTT`
    /// beside it, as tracks of the film itself. Left out, as SRT beside the film.
    #[serde(default)]
    subtitle_formats: Option<Vec<SubtitleFormat>>,
    /// What is burned into the picture beside the subtitles: a watermark and a line of data.
    #[serde(default)]
    burn_in: Option<burn::BurnRequest>,
    /// Use render cached images (the Deliver page of `DaVinci Resolve`): whether the frames of
    /// the render cache whose keys are those of the frames of the export, kept lossless, may be
    /// read in place of drawing them. Left out, never: an export draws every frame, and it
    /// never writes the cache.
    #[serde(default)]
    use_render_cache: bool,
    /// Whether the range is rendered as one film, or each of its clips as a file of its own.
    /// Left out, as one film.
    #[serde(default)]
    mode: Option<RenderMode>,
    /// Of an export of each clip as a file of its own: which clips, their handles and the
    /// names of their files.
    #[serde(default)]
    clips: Option<clips::ClipsRequest>,
    #[serde(default)]
    replace: bool,
    /// The revision of the project that the client prepared the export by, as the names of its
    /// SRT files; refused as `stale_revision` where the project is not at it any more.
    #[serde(default)]
    pub revision: Option<u64>,
}

/// How the range of an export is rendered (`mode`).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum RenderMode {
    /// As one film.
    #[default]
    Single,
    /// Each clip as a file of its own (Individual Clips).
    Clips,
}

/// A way to write the subtitles of an export (`subtitle_formats`).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum SubtitleFormat {
    /// `SubRip`, beside the film.
    Srt,
    /// `WebVTT`, beside the film.
    Vtt,
    /// A track of the film, of MP4 or `QuickTime`.
    Embedded,
    /// Burned into the picture.
    Burned,
}

/// How the frames of a film of another rate than its timeline's are made (`rate_conversion`):
/// as the three ways to retime a clip (Retime Process) are.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum RateConversion {
    /// The frame of the timeline nearest in time.
    #[default]
    Nearest,
    /// The two frames of the timeline about the time, mixed by how near each is (Frame Blend).
    Blend,
    /// The two frames, each moved along the motion between them to where it would be at the
    /// time, and then mixed (Optical Flow).
    Flow,
}

/// The least and the most frames a second that a film is written at.
pub(crate) const HDR_CODECS: &str =
    "HDR (PQ or HLG) requires 10-bit HEVC, AV1, ProRes or DNxHR (HQX or 444)";
const FRAME_RATES: (u32, u32) = (1, 240);

/// The frames of a film that is written at another rate than its timeline's: `to` frames a
/// second, of a timeline of `from`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Retimed {
    from: clavilux_model::Rate,
    to: clavilux_model::Rate,
    conversion: RateConversion,
}

/// What a frame of a film shows: the frame of the timeline `frame`, and, of a film of another
/// rate whose frame lies between two of the timeline, the frame after it with how much of it
/// is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shown {
    pub(crate) frame: i64,
    pub(crate) next: Option<Next>,
}

/// The frame of the timeline after the one that a frame of a film shows, which it is mixed
/// with: its number, how much of it is shown (above 0, below 1), and whether the two are moved
/// along the motion between them first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Next {
    pub(crate) frame: i64,
    pub(crate) weight: f32,
    pub(crate) flow: bool,
}

impl Retimed {
    /// How many frames of the film last as long as `frames` of the timeline, to the nearest:
    /// `frames × to / from`, a half counted up.
    fn at_rate(&self, frames: i64) -> i64 {
        let above = i128::from(frames) * i128::from(self.to.num) * i128::from(self.from.den);
        let below = i128::from(self.to.den) * i128::from(self.from.num);
        i64::try_from((2 * above + below).div_euclid(2 * below)).unwrap_or(i64::MAX)
    }

    /// How many frames a film of `length` frames of the timeline has: as many as last as long,
    /// one at the least.
    fn frames(&self, length: i64) -> i64 {
        self.at_rate(length).max(1)
    }

    /// What frame `number` of the film shows of `length` frames of the timeline, counted from
    /// the first of them: the time of the frame is `number / to` seconds, which is
    /// `number × from / to` frames into the timeline. The nearest frame of the timeline (a
    /// half counted up); or the frame at or before the time, mixed with the one after it by
    /// how far the time lies beyond it. Never a frame beyond the last.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "a share of a frame, from 0 to 1"
    )]
    fn shown(&self, number: i64, length: i64) -> Shown {
        let above = i128::from(number) * i128::from(self.to.den) * i128::from(self.from.num);
        let below = i128::from(self.to.num) * i128::from(self.from.den);
        let last = (length - 1).max(0);
        let before = i64::try_from(above.div_euclid(below)).unwrap_or(i64::MAX);
        let beyond = above.rem_euclid(below);
        if self.conversion == RateConversion::Nearest {
            let nearest = before.saturating_add(i64::from(2 * beyond >= below));
            return Shown {
                frame: nearest.min(last),
                next: None,
            };
        }
        let frame = before.min(last);
        let weight = (beyond as f64 / below as f64) as f32;
        let next = (beyond > 0 && before < last).then(|| Next {
            frame: frame + 1,
            weight,
            flow: self.conversion == RateConversion::Flow,
        });
        Shown { frame, next }
    }
}

/// A field given as `null`: `Some(())`; anything else is refused.
fn given_as_null<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<()>, D::Error> {
    <()>::deserialize(deserializer).map(Some)
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum VideoCodec {
    H264,
    Hevc,
    Prores,
    Av1,
    Dnxhr,
}

impl From<VideoCodec> for Codec {
    fn from(value: VideoCodec) -> Self {
        match value {
            VideoCodec::H264 => Self::H264,
            VideoCodec::Hevc => Self::Hevc,
            VideoCodec::Prores => Self::ProRes,
            VideoCodec::Av1 => Self::Av1,
            VideoCodec::Dnxhr => Self::DnxHr,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum VideoQuality {
    High,
    Medium,
    Small,
}

impl From<VideoQuality> for Quality {
    fn from(value: VideoQuality) -> Self {
        match value {
            VideoQuality::High => Self::High,
            VideoQuality::Medium => Self::Medium,
            VideoQuality::Small => Self::Small,
        }
    }
}

/// The `profile` of `render.start`: the six of `ProRes`, by the names that follow "`ProRes`",
/// those of H.264 and HEVC, and the five of `DNxHR`, as libav names them.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
enum VideoProfile {
    #[serde(rename = "proxy")]
    Proxy,
    #[serde(rename = "lt")]
    Lt,
    #[serde(rename = "422")]
    Standard,
    #[serde(rename = "hq")]
    Hq,
    #[serde(rename = "4444")]
    P4444,
    #[serde(rename = "4444xq")]
    P4444Xq,
    #[serde(rename = "baseline")]
    Baseline,
    #[serde(rename = "main")]
    Main,
    #[serde(rename = "high")]
    High,
    #[serde(rename = "main10")]
    Main10,
    #[serde(rename = "dnxhr_lb")]
    DnxLb,
    #[serde(rename = "dnxhr_sq")]
    DnxSq,
    #[serde(rename = "dnxhr_hq")]
    DnxHq,
    #[serde(rename = "dnxhr_hqx")]
    DnxHqx,
    #[serde(rename = "dnxhr_444")]
    Dnx444,
}

impl VideoProfile {
    /// The profile of `ProRes` that it is, if it is one.
    fn prores(self) -> Option<ProResProfile> {
        Some(match self {
            Self::Proxy => ProResProfile::Proxy,
            Self::Lt => ProResProfile::Lt,
            Self::Standard => ProResProfile::Standard,
            Self::Hq => ProResProfile::Hq,
            Self::P4444 => ProResProfile::P4444,
            Self::P4444Xq => ProResProfile::P4444Xq,
            _ => return None,
        })
    }

    /// The profile of `DNxHR` that it is, if it is one.
    fn dnx(self) -> Option<DnxProfile> {
        Some(match self {
            Self::DnxLb => DnxProfile::Lb,
            Self::DnxSq => DnxProfile::Sq,
            Self::DnxHq => DnxProfile::Hq,
            Self::DnxHqx => DnxProfile::Hqx,
            Self::Dnx444 => DnxProfile::P444,
            _ => return None,
        })
    }

    /// The profile of H.264 or HEVC that it is, if it is one.
    fn coded(self) -> Option<Profile> {
        Some(match self {
            Self::Baseline => Profile::Baseline,
            Self::Main => Profile::Main,
            Self::High => Profile::High,
            Self::Main10 => Profile::Main10,
            _ => return None,
        })
    }
}

/// The `size` of `render.start`.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct SizeRequest {
    width: u32,
    height: u32,
    #[serde(default)]
    scaling: ScalingName,
}

/// How the picture of the timeline is made the size of the file: `fit` where it is left out.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum ScalingName {
    #[default]
    Fit,
    Fill,
    Stretch,
}

impl From<ScalingName> for Scaling {
    fn from(value: ScalingName) -> Self {
        match value {
            ScalingName::Fit => Self::Fit,
            ScalingName::Fill => Self::Fill,
            ScalingName::Stretch => Self::Stretch,
        }
    }
}

/// The `bitrate` of `render.start`: the mean bits a second, and the most (one and a half times
/// the mean where it is left out).
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct BitrateRequest {
    average: u64,
    #[serde(default)]
    max: Option<u64>,
}

/// The least and the most mean bits a second of a picture, and the most that its most may be.
const BIT_RATES: (u64, u64, u64) = (100_000, 800_000_000, 1_600_000_000);

/// The most frames from a key frame to the next that are asked for, and the most B-frames.
const MOST_KEY_INTERVAL: u32 = 6000;
const MOST_B_FRAMES: u32 = 7;

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameRange {
    from: i64,
    to: i64,
}

pub struct Renders {
    graphics: Arc<Graphics>,
    luts: LutPlaces,
    notify: Notify,
    project_dir: PathBuf,
    state: Mutex<State>,
    /// The store of the render cache of the project, where it could be opened: what an export
    /// that asks for it reads (`use_render_cache`).
    cache: Mutex<Option<Arc<Mutex<clavilux_cache::Store>>>>,
    /// The hooks of what models make (video spec §7.8), which each export draws its clips with:
    /// what is not made yet, an export makes there and then.
    video: Mutex<crate::video_ai::Hooks>,
}

#[derive(Default)]
struct State {
    next: u64,
    active: Option<Active>,
    stopped: bool,
}

struct Active {
    job: String,
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// What a job runs on its thread once it is started, given the flag to set when it is done
/// (before it tells its end).
type Run = Box<dyn FnOnce(&AtomicBool) + Send>;

/// The caller queues the job id before releasing its first notification.
pub struct Launch {
    pub job: String,
    go: mpsc::Sender<()>,
}

impl Launch {
    pub fn start(self) {
        let _ = self.go.send(());
    }
}

impl Renders {
    pub fn new(
        project_dir: &Path,
        graphics: Arc<Graphics>,
        luts: LutPlaces,
        notify: Notify,
    ) -> Self {
        Self {
            graphics,
            luts,
            notify,
            project_dir: project_dir.to_owned(),
            state: Mutex::default(),
            cache: Mutex::default(),
            video: Mutex::default(),
        }
    }

    /// The store of the render cache of the project, which the exports that ask for it read
    /// from now on; none where it could not be opened.
    pub(crate) fn use_cache(&self, store: Option<Arc<Mutex<clavilux_cache::Store>>>) {
        *self.cache.lock().unwrap_or_else(PoisonError::into_inner) = store;
    }

    /// The hooks of what models make (video spec §7.8), which the exports draw their clips with
    /// from now on: given once, as the engine is made.
    pub(crate) fn use_video(&self, hooks: crate::video_ai::Hooks) {
        *self.video.lock().unwrap_or_else(PoisonError::into_inner) = hooks;
    }

    /// The hooks that an export is given.
    fn video(&self) -> crate::video_ai::Hooks {
        self.video
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// What an export whose switch "use render cached images" is `use_cache` reads of the
    /// render cache.
    fn exporting(&self, use_cache: bool) -> crate::play::cache::Exporting {
        let store = self
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        crate::play::cache::Exporting::new(store, use_cache)
    }

    /// Check an export of a timeline of `project` and make it a job, started by its
    /// [`Launch`]. The project is a snapshot: given as the pointer that the engine shares it
    /// by, it is kept by that pointer for as long as the export lasts, and never copied.
    ///
    /// # Errors
    /// As [`Renders::launch`]; or the export cannot be (see `Plan::new`).
    pub fn prepare(
        &self,
        project: impl Into<Arc<Project>>,
        request: Request,
    ) -> Result<Launch, Fault> {
        let project: Arc<Project> = project.into();
        let use_cache = request.use_render_cache;
        self.launch("timeline-export", |job, cancel| {
            // Reject stopped or busy engines before looking up source files.
            let frames = request.range.as_ref().map(|range| (range.from, range.to));
            crate::raw_state::exportable(&project, &request.timeline, frames)?;
            let plan = Plan::new(project, request, &self.project_dir)?;
            plan.check_sources()?;
            let video = self.video().for_export(Arc::clone(&cancel));
            let mut worker = Worker {
                plan,
                graphics: Arc::clone(&self.graphics),
                luts: self.luts.clone(),
                missing: Vec::new(),
                flow_error: None,
                missing_fonts: Vec::new(),
                notify: Arc::clone(&self.notify),
                cancel,
                job,
                frame: 0,
                since: Instant::now(),
                told: None,
                encoder: None,
                message: None,
                fallback: false,
                films: Films::default(),
                restored: 0,
                normalization: None,
                measuring: None,
                cache: self.exporting(use_cache),
                video,
                #[cfg(test)]
                lose_at: None,
            };
            Ok(Box::new(move |completed: &AtomicBool| {
                worker.since = Instant::now();
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| worker.run_all()))
                        .unwrap_or_else(|_| {
                            Err("the export worker stopped unexpectedly".to_owned())
                        });
                let status = if result.is_ok() {
                    "done"
                } else if worker.cancel.load(Ordering::Acquire) {
                    "cancelled"
                } else {
                    "failed"
                };
                if let Err(error) = result {
                    worker.message = Some(error);
                }
                completed.store(true, Ordering::Release);
                worker.tell(status);
            }))
        })
    }

    /// The files that an export of a timeline of `project` would write, were it started: the
    /// film, or the film of each clip, and what is written beside it. Nothing is looked for
    /// where they would be written, and nothing is written or taken away.
    ///
    /// # Errors
    /// The export cannot be, for another reason than a file that is there (see `Plan::new`).
    pub fn files(
        &self,
        project: impl Into<Arc<Project>>,
        request: Request,
    ) -> Result<Vec<PathBuf>, Fault> {
        self.preview(project.into(), request)
            .map(|(paths, _, _)| paths)
    }

    pub(crate) fn preview(
        &self,
        project: Arc<Project>,
        request: Request,
    ) -> Result<(Vec<PathBuf>, u64, Option<u64>), Fault> {
        use clavilux_cache::Volume;
        let plan = Plan::made(project, request, &self.project_dir, true)?;
        plan.check_sources()?;
        let estimated = plan.estimated_bytes();
        let available = plan
            .path
            .parent()
            .and_then(|dir| crate::volume::SystemVolume.free_bytes(dir).ok());
        Ok((plan.written, estimated, available))
    }

    /// Check an export of photos of `project` (`photo.export`) and make it a job of the same
    /// queue, its pictures read through `library`, started by its [`Launch`].
    ///
    /// # Errors
    /// As [`Renders::launch`]; or the export cannot be (see
    /// [`crate::photo::export::Plan::new`]).
    pub fn prepare_photos(
        &self,
        project: impl Into<Arc<Project>>,
        request: &crate::photo::export::Request,
        library: crate::photo::Library,
    ) -> Result<Launch, Fault> {
        let project: Arc<Project> = project.into();
        self.launch("photo-export", |job, cancel| {
            let plan = crate::photo::export::Plan::new(&project, request, &self.project_dir)?;
            let work = crate::photo::export::Job::new(
                project,
                plan,
                Arc::clone(&self.graphics),
                library,
                self.luts.clone(),
                Arc::clone(&self.notify),
                cancel,
                job,
            );
            Ok(Box::new(move |completed: &AtomicBool| work.run(completed)))
        })
    }

    /// Make a job of what `make` makes of its id and its flag of cancellation, on a thread of
    /// its own named `thread`, which waits for its [`Launch`] to start: one job at a time, of
    /// timelines and of photos alike.
    ///
    /// # Errors
    /// The engine is stopping (`-32001`, `stopping`), a job is running (`-32001`, `busy`),
    /// `make` refuses (and no id is taken), or no thread can be made.
    fn launch(
        &self,
        thread: &str,
        make: impl FnOnce(String, Arc<AtomicBool>) -> Result<Run, Fault>,
    ) -> Result<Launch, Fault> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.stopped {
            return Err(Fault::new(rpc::REFUSED, "the engine is stopping")
                .with_data(json!({"reason":"stopping"})));
        }
        if state
            .active
            .as_ref()
            .is_some_and(|job| !job.done.load(Ordering::Acquire))
        {
            return Err(Fault::new(rpc::REFUSED, "an export is already running")
                .with_data(json!({"reason":"busy"})));
        }
        if let Some(old) = state.active.take() {
            let _ = old.thread.join();
        }
        let job = format!("render-{}", state.next + 1);
        let cancel = Arc::new(AtomicBool::new(false));
        let run = make(job.clone(), Arc::clone(&cancel))?;
        state.next += 1;
        let done = Arc::new(AtomicBool::new(false));
        let (go, ready) = mpsc::channel();
        let completed = Arc::clone(&done);
        let thread = std::thread::Builder::new()
            .name(thread.into())
            .spawn(move || {
                if ready.recv().is_ok() {
                    let _ =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&completed)));
                }
                completed.store(true, Ordering::Release);
            })
            .map_err(|error| Fault::new(rpc::REFUSED, error.to_string()))?;
        state.active = Some(Active {
            job: job.clone(),
            cancel,
            done,
            thread,
        });
        Ok(Launch { job, go })
    }

    /// Atomically stop accepting exports when the desktop takes the project.
    pub(crate) fn yield_if_idle(&self, force: bool) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !force
            && state
                .active
                .as_ref()
                .is_some_and(|job| !job.done.load(Ordering::Acquire))
        {
            return false;
        }
        state.stopped = true;
        true
    }

    pub fn cancel(&self, job: &str) -> Result<(), Fault> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let active = state
            .active
            .as_ref()
            .filter(|active| active.job == job)
            .ok_or_else(|| Fault::params(format!("there is no render job {job}")))?;
        active.cancel.store(true, Ordering::Release);
        Ok(())
    }

    pub fn stop(&self) {
        let active = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.stopped = true;
            state.active.take()
        };
        if let Some(active) = active {
            active.cancel.store(true, Ordering::Release);
            let _ = active.thread.join();
        }
    }
}

struct Plan {
    project: Arc<Project>,
    timeline: usize,
    path: PathBuf,
    range: Range<i64>,
    /// The picture; none where the sound is exported alone.
    video: Option<VideoSettings>,
    /// What else the picture is encoded by: nothing, of a request that asks for nothing more.
    options: VideoOptions,
    record_from_timeline: bool,
    /// The encoder that is asked for by its name, and no other; none, the first that opens.
    encoder: Option<EncoderPath>,
    /// How the picture of the timeline is made the size of the picture of the file, where that
    /// is another size.
    scaled: Option<Scaling>,
    /// How the frames of the film are taken from the timeline, where the film is written at
    /// another rate than the timeline's.
    retimed: Option<Retimed>,
    /// The sound; none for a film of a timeline without sound whose sound was not asked for.
    sound: Option<sound::SoundPlan>,
    /// What the frames are put out as, by the project's colour management: the tags of the
    /// file, the matrix of its Y'CbCr, and of HDR its mastering.
    output: Output,
    /// HDR (studio5-vivid): the light of the content and HDR Vivid, as they are asked for,
    /// measured and told.
    hdr: hdr::Metering,
    subtitle_tracks: Vec<String>,
    /// What is written beside the film for each of those tracks: SRT, where nothing else is
    /// asked for.
    sidecars: Vec<srt::Sidecar>,
    /// Whether those tracks are tracks of the film too.
    embed: bool,
    /// What is burned into the picture: the subtitles of those tracks, a watermark, a line of
    /// data. None of a film into which nothing is.
    burn: Option<burn::Burn>,
    /// Of an export of each clip as a file of its own, the film of each clip, in the order
    /// that they are written; none of an export of one film.
    films: Vec<clips::Film>,
    /// Every file that the export writes: the film or the films, and what is written beside.
    written: Vec<PathBuf>,
    replace: bool,
    project_dir: PathBuf,
}

impl Plan {
    /// Check originals, even when the monitor can read a proxy or a cached frame.
    fn check_sources(&self) -> Result<(), Fault> {
        use crate::play::mix::MissingMedia;
        let timeline = &self.project.timelines[self.timeline];
        let mut sources = std::collections::BTreeMap::new();
        if self.video.is_some() {
            for track in &timeline.tracks {
                picture_sources(
                    &self.project,
                    timeline,
                    track,
                    self.range.clone(),
                    &mut sources,
                );
            }
        }
        if self.sound.is_some() {
            let unplayable = resolve::unsupported_nested_audio(
                timeline,
                &self.project,
                self.range.start,
                self.range.end,
            );
            if !unplayable.is_empty() {
                let message = format!(
                    "Nested audio cannot be rendered at this speed or sample rate: {}",
                    unplayable.join(", ")
                );
                return Err(Fault::new(rpc::CANNOT_READ, message).with_data(json!({
                    "reason": "unplayable_audio", "clips": unplayable,
                })));
            }
            let sample = |frame| resolve::samples_at(frame, timeline.rate, timeline.sample_rate);
            for piece in resolve::audio_between(
                timeline,
                &self.project,
                sample(self.range.start),
                sample(self.range.end),
            ) {
                sources.entry(piece.media).or_insert(piece.clip);
            }
        }
        let mut missing = Vec::new();
        for media in &self.project.media {
            if let Some(clip) = sources.get(&media.id) {
                if crate::proxy::source_changed(media) {
                    missing.push(MissingMedia::new(
                        clip,
                        media,
                        "source file changed, refresh the media before exporting".into(),
                    ));
                } else if let Err(error) = clavilux_media::probe(std::path::Path::new(&media.path))
                {
                    missing.push(MissingMedia::new(clip, media, error.to_string()));
                }
            }
        }
        if let Some(first) = missing.first() {
            let message = missing
                .iter()
                .map(|m| format!("clip {} ({}): {}", m.clip, m.path, m.reason))
                .collect::<Vec<_>>()
                .join("\n");
            return Err(Fault::new(rpc::CANNOT_READ, message).with_data(json!({
                "reason": "missing_media", "path": first.path, "missing_media": missing,
            })));
        }
        Ok(())
    }

    fn new(project: impl Into<Arc<Project>>, request: Request, dir: &Path) -> Result<Self, Fault> {
        Self::made(project, request, dir, false)
    }

    /// The plan of an export, as [`Plan::new`] makes it; or, where `dry`, the plan that it
    /// would be: nothing is looked for where it would be written, nothing is refused for being
    /// there already, and no partial file is taken away (`render.files`).
    #[allow(
        clippy::too_many_lines,
        reason = "each check of the request in turn, then what it makes"
    )]
    fn made(
        project: impl Into<Arc<Project>>,
        mut request: Request,
        dir: &Path,
        dry: bool,
    ) -> Result<Self, Fault> {
        // The snapshot that the export keeps: the pointer that it was given, where it was
        // given one.
        let project: Arc<Project> = project.into();
        let index = project
            .timelines
            .iter()
            .position(|timeline| timeline.id == request.timeline)
            .ok_or_else(|| {
                Fault::params(format!(
                    "there is no timeline {} in the project",
                    request.timeline
                ))
                .with_data(json!({"reason": "missing", "timeline": request.timeline}))
            })?;
        let timeline = &project.timelines[index];
        let duration = resolve::duration(timeline);
        let range = request
            .range
            .map_or(0..duration, |range| range.from..range.to);
        if range.start < 0 || range.end > duration || range.start >= range.end {
            return Err(Fault::params(
                "the export range must be nonempty and inside the timeline",
            ));
        }
        // The rate of the film: the timeline's, or another, at which it lasts as long.
        let retimed = match (request.rate, request.rate_conversion) {
            (None, None) => None,
            (None, Some(_)) => {
                return Err(Fault::params(
                    "rate_conversion: how the frames of another rate are made goes with rate",
                )
                .with_data(json!({"reason": "frame_rate"})))
            }
            (Some(to), conversion) => {
                let (least, most) = FRAME_RATES;
                let (num, den) = (u64::from(to.num), u64::from(to.den));
                if num < u64::from(least) * den || num > u64::from(most) * den {
                    return Err(Fault::params(format!(
                        "rate: a film is written at {least} to {most} frames a second"
                    ))
                    .with_data(json!({"reason": "frame_rate"})));
                }
                let from = timeline.rate;
                // The rate of the timeline itself, however it is written, converts nothing.
                let same = num * u64::from(from.den) == u64::from(from.num) * den;
                (!same).then(|| Retimed {
                    from,
                    to,
                    conversion: conversion.unwrap_or_default(),
                })
            }
        };
        let rate = retimed.map_or(timeline.rate, |retimed| retimed.to);
        let extension = request
            .path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        let container = sound::Container::of(extension);
        let pictured = request.video.is_none();
        let codec = match (pictured, request.codec, request.quality) {
            (true, Some(codec), Some(_)) => Some(Codec::from(codec)),
            (true, ..) => return Err(Fault::params("a picture takes a codec and a quality")),
            (false, None, None) => None,
            (false, ..) => {
                return Err(Fault::params(
                    "the sound alone (video null) takes no codec or quality of picture",
                ))
            }
        };
        if !pictured && request.asks_of_picture() {
            return Err(Fault::params(
                "the sound alone (video null) takes nothing of a picture: no profile, alpha, \
                 size, bitrate, keyframe_interval, b_frames, encoder, start_timecode, rate, \
                 rate_conversion, burn_in or use_render_cache",
            ));
        }
        // QuickTime takes any codec but AV1, MP4 any but ProRes and DNxHR, and MXF DNxHR alone.
        let holds = |container: sound::Container, codec: Codec| match container {
            sound::Container::Mov => codec != Codec::Av1,
            sound::Container::Mp4 => !matches!(codec, Codec::ProRes | Codec::DnxHr),
            sound::Container::Mxf => codec == Codec::DnxHr,
            _ => false,
        };
        let container =
            match (container, codec) {
                (Some(container), Some(codec)) if holds(container, codec) => container,
                (Some(container), None) if !container.pictured() => container,
                (_, Some(_)) => return Err(Fault::params(
                    "export to .mp4 (h264, hevc, av1), .mov (h264, hevc, prores, dnxhr) or .mxf \
                     (dnxhr)",
                )),
                (_, None) => {
                    return Err(Fault::params(
                        "export the sound alone to .wav, .m4a, .flac, .mp3 or .opus",
                    ))
                }
            };
        // A film of a timeline without sound, its sound not asked for, needs no bus.
        let sound = if request.audio.is_none()
            && codec.is_some()
            && !has_sound(timeline)
            && request.mode != Some(RenderMode::Clips)
        {
            None
        } else {
            Some(sound::plan(request.audio.take(), timeline, container)?)
        };
        for (at, id) in request.subtitle_tracks.iter().enumerate() {
            let subtitles = timeline
                .tracks
                .iter()
                .any(|track| track.id == *id && track.kind == TrackKind::Subtitle);
            let why = if !subtitles {
                "is not a subtitle track of the timeline"
            } else if request.subtitle_tracks[..at].contains(id) {
                "is named twice"
            } else {
                continue;
            };
            return Err(Fault::params(format!("subtitle_tracks: track {id} {why}"))
                .with_data(json!({"reason": "subtitle_track", "track": id})));
        }
        // How they are written: each way once, and as tracks of a film of MP4 or QuickTime
        // alone.
        let formats = request
            .subtitle_formats
            .take()
            .unwrap_or_else(|| vec![SubtitleFormat::Srt]);
        let twice = (1..formats.len()).any(|at| formats[..at].contains(&formats[at]));
        let embed = formats.contains(&SubtitleFormat::Embedded);
        let held =
            codec.is_some() && matches!(container, sound::Container::Mp4 | sound::Container::Mov);
        let burned = formats.contains(&SubtitleFormat::Burned);
        if formats.is_empty() || twice || (embed && !held) || (burned && codec.is_none()) {
            return Err(Fault::params(
                "subtitle_formats: srt, vtt, embedded or burned, each once; subtitles are \
                 embedded in a film of .mp4 or .mov, and burned into a picture",
            )
            .with_data(json!({"reason": "subtitle_format"})));
        }
        let sidecars: Vec<srt::Sidecar> = formats
            .iter()
            .filter_map(|format| match format {
                SubtitleFormat::Srt => Some(srt::Sidecar::Srt),
                SubtitleFormat::Vtt => Some(srt::Sidecar::Vtt),
                SubtitleFormat::Embedded | SubtitleFormat::Burned => None,
            })
            .collect();
        // What is burned into the picture: of a film without alpha, whose picture is whole.
        let chosen = if burned {
            request.subtitle_tracks.clone()
        } else {
            Vec::new()
        };
        let burn = burn::Burn::new(request.burn_in.take(), chosen)?;
        if burn.is_some() && request.alpha {
            return Err(
                Fault::params("burn_in: nothing is burned into a picture with alpha")
                    .with_data(json!({"reason": "burn_in"})),
            );
        }
        // Each clip as a file of its own: of a film, and without subtitles, which are of the
        // timeline and not of a clip.
        let mode = request.mode.unwrap_or_default();
        if mode == RenderMode::Single && request.clips.is_some() {
            return Err(clips::refused(
                "clips: which clips are rendered goes with mode clips",
            ));
        }
        let films = if mode == RenderMode::Clips {
            if codec.is_none() || !request.subtitle_tracks.is_empty() {
                return Err(clips::refused(
                    "mode clips renders the picture of each clip, with the sound of the clips \
                     linked with it: not the sound alone, and no subtitles",
                ));
            }
            clips::films(&project, index, &range, &request.path, request.clips.take())?
        } else {
            Vec::new()
        };
        // Every file that the export writes: the film, or the film of each clip, and what is
        // written beside it.
        let mut written: Vec<PathBuf> = if films.is_empty() {
            vec![request.path.clone()]
        } else {
            films.iter().map(|film| film.path.clone()).collect()
        };
        written.extend(
            srt::sidecars(
                timeline,
                &request.subtitle_tracks,
                &request.path,
                range.clone(),
                &sidecars,
            )
            .into_iter()
            .map(|(path, _)| path),
        );
        // Every check first: a refused export takes no partial file away.
        let mut parts: Vec<PathBuf> = vec![];
        if !dry {
            let inputs = output::inputs(&project);
            for path in &written {
                parts.extend(output::check(path, dir, request.replace)?);
                output::check_input(path, &inputs)?;
            }
        }
        let output = managed::output_of_settings(&project.color).map_err(|message| {
            Fault::new(rpc::REFUSED, format!("colour management: {message}"))
                .with_data(json!({"reason": "color"}))
        })?;
        // HDR is written in 10 bits, as HEVC Main 10, AV1 or ProRes; H.264 is written in 8 only.
        if output.hdr.is_some() && codec == Some(Codec::H264) {
            return Err(Fault::params(HDR_CODECS).with_data(json!({"reason": "hdr_codec"})));
        }
        let used = crate::play::timeline::demand(&project, timeline);
        let bits = if output.hdr.is_none()
            && codec == Some(Codec::Hevc)
            && request.profile == Some(VideoProfile::Main)
        {
            8
        } else if matches!(codec, Some(Codec::ProRes | Codec::DnxHr))
            || (codec == Some(Codec::Hevc) && request.profile == Some(VideoProfile::Main10))
            || output.hdr.is_some()
            || matches!(codec, Some(Codec::Hevc | Codec::Av1))
                && project
                    .media
                    .iter()
                    .filter(|media| used.contains_key(&media.id))
                    .any(|media| {
                        media
                            .facts
                            .video
                            .as_ref()
                            .is_some_and(|video| video.bits > 8)
                    })
        {
            10
        } else {
            8
        };
        // The size of the picture of the file: that of the timeline, or the one asked for, the
        // picture of the timeline scaled to it where it is another.
        let (width, height, scaled) = match request.size {
            None => (timeline.width, timeline.height, None),
            Some(size) => {
                let even = |side: u32| (2..=16384).contains(&side) && side.is_multiple_of(2);
                if !even(size.width) || !even(size.height) {
                    return Err(Fault::params(
                        "size: a picture is written with an even width and height from 2 to 16384",
                    )
                    .with_data(json!({"reason": "size"})));
                }
                let same = (size.width, size.height) == (timeline.width, timeline.height);
                let scaled = (!same).then(|| Scaling::from(size.scaling));
                (size.width, size.height, scaled)
            }
        };
        let video = codec.map(|codec| VideoSettings {
            codec,
            width,
            height,
            rate,
            quality: request.quality.map_or(Quality::High, Quality::from),
            bits,
        });
        if codec == Some(Codec::DnxHr)
            && (width < clavilux_media::DNXHR_LEAST.0 || height < clavilux_media::DNXHR_LEAST.1)
        {
            return Err(Fault::params(
                "size: dnxhr is written at least 256 pixels wide and 120 high",
            )
            .with_data(json!({"reason": "size"})));
        }
        if container == sound::Container::Mxf && !clavilux_media::mxf_takes(rate) {
            return Err(Fault::params(
                "an .mxf is written at 24, 25, 30, 48, 50, 60, 72, 75, 90, 96, 100 or 120 frames \
                 a second, or at 1000/1001 of one of those but 25, 50, 75 and 100: the film \
                 has another rate (the timeline's, or the rate asked for)",
            )
            .with_data(json!({"reason": "frame_rate"})));
        }
        let mut options = options_of(&request, video.as_ref())?;
        let record_from_timeline = options.timecode.is_none();
        if record_from_timeline {
            options.timecode = video.and_then(|v| record_start(timeline, range.start, v.rate));
        }
        // HDR is written in 10 bits: of DNxHR, in HQX or 444.
        if output.hdr.is_some()
            && video.is_some_and(|video| {
                video.codec == Codec::DnxHr
                    && options
                        .dnx
                        .unwrap_or_else(|| DnxProfile::of(video.quality))
                        .bits()
                        < 10
            })
        {
            return Err(Fault::params(
                "an output of HDR (PQ or HLG) is exported as dnxhr of the profile dnxhr_hqx or \
                 dnxhr_444, in 10 bits",
            )
            .with_data(json!({"reason": "hdr_codec"})));
        }
        let encoder = match (&request.encoder, codec) {
            (Some(name), Some(codec)) => {
                Some(EncoderPath::named(name, codec).ok_or_else(|| {
                    Fault::params(format!(
                        "encoder: {name} is no encoder of {} that the engine writes with",
                        codec.name()
                    ))
                    .with_data(json!({"reason": "encoder", "encoder": name}))
                })?)
            }
            _ => None,
        };
        if let Some(video) = &video {
            b_frames_can_be(video, &options, encoder)?;
        }
        // HDR (studio5-vivid): the light of the content and HDR Vivid, checked as the rest is.
        let hdr = hdr::Metering::new(request.hdr.take(), &output, video.as_ref(), container)?;
        if !dry {
            output::remove_parts(&parts)?;
        }
        Ok(Self {
            project,
            timeline: index,
            path: request.path,
            range,
            video,
            options,
            record_from_timeline,
            encoder,
            scaled,
            retimed,
            sound,
            output,
            hdr,
            subtitle_tracks: request.subtitle_tracks,
            sidecars,
            embed,
            burn,
            films,
            written,
            replace: request.replace,
            project_dir: dir.to_owned(),
        })
    }
}

impl Plan {
    /// How many frames the film has: those of its range, or, of a film of another rate than
    /// its timeline's, as many as last as long.
    fn frames(&self) -> i64 {
        self.frames_of(&self.range)
    }

    /// Approximate variable-rate output using the nominal profile rate.
    /// A requested average takes precedence. Include each audio bus and
    /// allow for the container. Existing files stay until publication.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "nonnegative disk estimates round up to bytes and saturate at u64::MAX"
    )]
    fn estimated_bytes(&self) -> u64 {
        let timeline = &self.project.timelines[self.timeline];
        let rate = self.video.map_or(timeline.rate, |v| v.rate);
        let frames = if self.films.is_empty() {
            self.frames() as f64
        } else {
            self.films
                .iter()
                .map(|film| self.frames_of(&film.range) as f64)
                .sum()
        };
        let seconds = frames * f64::from(rate.den) / f64::from(rate.num);
        let picture = self.video.map_or(0.0, |video| {
            if let Some(bits) = self.options.bit_rate {
                return seconds * bits.mean as f64 / 8.0;
            }
            let bits_per_pixel = match (video.codec, video.quality) {
                (Codec::ProRes | Codec::DnxHr, Quality::High) => 2.4,
                (Codec::ProRes | Codec::DnxHr, Quality::Medium) => 1.65,
                (Codec::ProRes | Codec::DnxHr, Quality::Small) => 0.75,
                (_, Quality::High) => 0.25,
                (_, Quality::Medium) => 0.14,
                (_, Quality::Small) => 0.08,
            };
            frames * f64::from(video.width) * f64::from(video.height) * bits_per_pixel / 8.0
        });
        let sound = self.sound.as_ref().map_or(0.0, |audio| {
            std::iter::once(&audio.bus)
                .chain(&audio.more)
                .map(|id| {
                    let channels = timeline
                        .buses
                        .iter()
                        .find(|bus| bus.id == *id)
                        .map_or(2.0, |bus| f64::from(bus.format.channels()));
                    audio.codec.bit_rate().map_or(
                        seconds * f64::from(audio.rate) * 3.0 * channels,
                        |bps| {
                            seconds * f64::from(bps) / 8.0
                                * if audio.split { channels } else { 1.0 }
                        },
                    )
                })
                .sum::<f64>()
        });
        ((picture + sound) * 1.02).ceil() as u64
    }

    /// How many frames a film of the frames `range` of the timeline has.
    fn frames_of(&self, range: &Range<i64>) -> i64 {
        let length = range.end - range.start;
        self.retimed
            .map_or(length, |retimed| retimed.frames(length))
    }

    /// What frame `number` of the film shows, counted from 0: the frame of the range after as
    /// many, or, of a film of another rate, the frame or the two frames of the timeline about
    /// its time ([`Retimed::shown`]).
    fn shown(&self, number: i64) -> Shown {
        let Some(retimed) = self.retimed else {
            return Shown {
                frame: self.range.start + number,
                next: None,
            };
        };
        let within = retimed.shown(number, self.range.end - self.range.start);
        Shown {
            frame: self.range.start + within.frame,
            next: within.next.map(|next| Next {
                frame: self.range.start + next.frame,
                ..next
            }),
        }
    }

    /// The sample at `rate` that the sound has come to once `done` frames of the film are
    /// written. The sound is that of the range, untouched by the rate of the film: a film of
    /// another rate than its timeline's takes it by the time of its own frames, and all of it
    /// with its last.
    fn sample_after(
        &self,
        timeline: &clavilux_model::Timeline,
        done: i64,
        rate: u32,
    ) -> Result<i64, String> {
        let Some(retimed) = self.retimed else {
            return sample_at(timeline, done, rate);
        };
        let whole = sample_at(timeline, self.range.end - self.range.start, rate)?;
        if done >= self.frames() {
            return Ok(whole);
        }
        Ok(resolve::samples_at(done, retimed.to, rate).min(whole))
    }
}

/// Where an export of each clip as a file of its own has come to: how many films it writes,
/// the number of the one being written (from 1) and its clip, the frames of the films
/// written before it and of them all, and the files written so far.
#[derive(Default)]
struct Films {
    count: usize,
    index: usize,
    clip: String,
    before: i64,
    total: i64,
    written: Vec<PathBuf>,
}

struct Worker {
    plan: Plan,
    graphics: Arc<Graphics>,
    /// Where the LUTs of the grades are read from.
    luts: LutPlaces,
    /// The LUTs that the grades of the timeline name and that cannot be read.
    missing: Vec<MissingLut>,
    flow_error: Option<String>,
    missing_fonts: Vec<String>,
    notify: Notify,
    cancel: Arc<AtomicBool>,
    job: String,
    frame: i64,
    since: Instant,
    told: Option<Instant>,
    encoder: Option<String>,
    message: Option<String>,
    /// Whether the film was written by what writes it where no encoder of the card opens: Media
    /// Foundation, or `ProRes` in the place of the codec asked for.
    fallback: bool,
    /// How many times a card was made again for the export after one was lost.
    restored: u32,
    /// What Audio Normalization did, told with each `render.progress` once it is found.
    normalization: Option<serde_json::Value>,
    /// How far Audio Normalization has measured, told while it measures.
    measuring: Option<sound::Measuring>,
    /// Where an export of each clip as a file of its own has come to; nothing of one film.
    films: Films,
    /// What the export reads of the render cache: nothing, unless it is given the store and
    /// its switch is on ([`Renders::use_cache`], `use_render_cache`).
    cache: crate::play::cache::Exporting,
    /// The hooks of what models make (video spec §7.8, [`Renders::use_video`]), which the
    /// readers of its pictures are given ([`Worker::sources`]).
    video: crate::video_ai::Hooks,
    /// The frame, counted from the start of the export, at which a test loses the card.
    #[cfg(test)]
    lose_at: Option<i64>,
}

impl Worker {
    /// What reads the pictures of the export: decoders of its own, with the hooks of what models
    /// make, which an export makes where they are not made yet (video spec §7.8, §10.6).
    fn sources(&self) -> Sources {
        let mut sources = Sources::new(Hardware::Auto, Arc::new(|_, _| {}));
        sources.set_video(self.video.clone(), crate::video_ai::draw::Wanted::Export);
        sources.demand(&crate::play::timeline::demand(
            &self.plan.project,
            &self.plan.project.timelines[self.plan.timeline],
        ));
        sources
    }

    fn cancelled(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Acquire) {
            Err("the export was cancelled".into())
        } else {
            Ok(())
        }
    }

    fn tell(&mut self, state: &str) {
        self.tell_as(state, None);
    }

    /// Tell the state of the export, as [`Worker::tell`] does; with `stage`, what it waits for
    /// before its first frame (`super_scale`, `stems`: video spec §10.4, §15.1), told at once.
    fn tell_as(&mut self, status: &str, stage: Option<&str>) {
        if status == "running"
            && stage.is_none()
            && self
                .told
                .is_some_and(|at| at.elapsed() < Duration::from_millis(250))
        {
            return;
        }
        (self.notify)(&self.progress_note(status, stage));
        self.told = Some(Instant::now());
    }

    #[allow(clippy::cast_precision_loss, reason = "display-only export speed")]
    fn progress_note(&self, status: &str, stage: Option<&str>) -> serde_json::Value {
        let mut note = json!({"job":self.job, "state":status, "frame":self.frame,
            "frames":self.plan.frames(),
            "fps":self.frame as f64 / self.since.elapsed().as_secs_f64().max(0.001), "path":self.plan.path});
        if let Some(encoder) = &self.encoder {
            note["encoder"] = json!(encoder);
        }
        if let Some(message) = &self.message {
            note["message"] = json!(message);
        }
        if self.fallback {
            note["fallback"] = json!(true);
        }
        // Of an export of each clip as a file of its own: which film it is at, how far all of
        // them have come, and the files that are written.
        if self.films.count > 0 {
            note["clips"] = json!({"index": self.films.index, "count": self.films.count,
                "clip": self.films.clip, "frame": self.films.before + self.frame,
                "frames": self.films.total});
            note["written"] = json!(self.films.written);
        }
        let missing_fills = self.video.missing_fills();
        if !missing_fills.is_empty() {
            note["missing_fills"] = json!(missing_fills);
        }
        if !self.missing.is_empty() {
            note["missing_luts"] = json!(self.missing);
        }
        if let Some(error) = &self.flow_error {
            note["flow_error"] = json!(error);
        }
        if !self.missing_fonts.is_empty() {
            note["missing_fonts"] = json!(self.missing_fonts);
        }
        if let Some(normalization) = &self.normalization {
            note["normalization"] = normalization.clone();
        }
        if let Some(measuring) = &self.measuring {
            note["measuring"] = json!({"pass": measuring.pass, "passes": measuring.passes,
                "frame": measuring.done, "frames": measuring.frames});
        }
        if let Some(stage) = stage {
            note["stage"] = json!(stage);
        }
        // HDR (studio5-vivid): the light of the film and its HDR Vivid, once they are known.
        self.plan.hdr.tell(&mut note);
        note
    }

    /// Before the first frame of the export, and before its sound is measured: what models make
    /// that the export cannot make frame by frame, asked as the export's own and waited for
    /// (video spec §10.4, §15.1), each told as a stage of `render.progress`: the files of Super
    /// Scale of the media that the range shows (`super_scale`), then the stems and envelopes of
    /// the sound by models that it needs (`stems`). Through `hooks`, the hooks of the export's
    /// readers; nothing is asked where they are off.
    ///
    /// # Errors
    /// A job that was waited for failed (its reason and message said), or the export was
    /// cancelled meanwhile.
    fn ensure_models(&mut self, project: &Project, hooks: &Hooks) -> Result<(), String> {
        type Ensure = fn(
            &Hooks,
            &Project,
            &str,
            Option<(i64, i64)>,
            crate::session::Kind,
            &clavilux_infer::Cancel,
        ) -> Result<(), crate::photo::jobs::JobFailure>;
        let stages: [(&str, Ensure); 3] = [
            (
                "super_scale",
                crate::video_ai::made::super_scale::ensure_for_export,
            ),
            ("stems", crate::video_ai::sound::ensure_for_export),
            ("depth", crate::video_ai::region::depth::ensure_for_export),
        ];
        let timeline = project.timelines[self.plan.timeline].id.clone();
        let range = Some((self.plan.range.start, self.plan.range.end));
        // The client that asked for the export is not known here: it waits as the desktop's.
        let asker = crate::session::Kind::Desktop;
        // Of an export of sound alone, no file of Super Scale; of one without sound, no stems.
        let wanted = [
            self.plan.video.is_some(),
            self.plan.sound.is_some(),
            self.plan.video.is_some(),
        ];
        for ((stage, ensure), wanted) in stages.into_iter().zip(wanted) {
            if !wanted {
                continue;
            }
            self.tell_as("running", Some(stage));
            let cancel = Arc::clone(&self.cancel);
            let ensured = waiting(&cancel, |cancel| {
                ensure(hooks, project, &timeline, range, asker, cancel)
            });
            self.cancelled()?;
            ensured.map_err(|failure| {
                format!(
                    "the export could not have what it waits for made ({stage}, {}): {}",
                    failure.reason, failure.message
                )
            })?;
        }
        // The next progress is told at once, of no stage.
        self.told = None;
        Ok(())
    }

    fn writer(&mut self, outputs: &mut output::Files, tracks: &Tracks) -> Result<Writer, String> {
        let mut tags = tags_of(&self.plan.output);
        // HDR (studio5-vivid): the light of the content, where it is known before the first
        // frame is written.
        tags.light = self.plan.hdr.known_light();
        let (asked, codec) = (self.plan.options, self.plan.video.map(|video| video.codec));
        let named = self.plan.encoder;
        self.writer_with(outputs, tracks, |path, video, tracks| {
            // The ProRes written where no encoder of the card opens is what it always was: what
            // was asked of the codec that could not be written is not asked of it, but the
            // timecode of the file.
            if Some(video.codec) != codec {
                let options = fallen_back(&asked);
                return Writer::create_with_tracks(path, video, tracks, &tags, &options);
            }
            match named {
                // The encoder asked for by its name, and no other.
                Some(encoder) => {
                    Writer::create_on_with_tracks(path, encoder, video, tracks, &tags, &asked)
                }
                None => Writer::create_with_tracks(path, video, tracks, &tags, &asked),
            }
        })
    }

    fn writer_with(
        &mut self,
        outputs: &mut output::Files,
        tracks: &Tracks,
        mut open: impl FnMut(&Path, VideoSettings, &Tracks) -> Result<Writer, MediaError>,
    ) -> Result<Writer, String> {
        let mut movie = outputs
            .add(&self.plan.path)
            .map_err(|error| error.to_string())?;
        let mut video = self
            .plan
            .video
            .ok_or("an export of sound alone has no picture")?;
        let writer = match open(&movie, video, tracks) {
            Ok(writer) => writer,
            // Only a codec of the graphics card has ProRes written in its place.
            Err(MediaError::NoEncoder(why))
                if !matches!(video.codec, Codec::ProRes | Codec::DnxHr) =>
            {
                // Recheck the actual destination before creating a fallback. A requested MP4
                // does not authorize overwriting an unrelated existing MOV or subtitle file.
                let requested = self.plan.path.clone();
                self.plan.path.set_extension("mov");
                let replace = self.plan.replace && requested == self.plan.path;
                let part = output::check(&self.plan.path, &self.plan.project_dir, replace)
                    .map_err(|error| error.message)?;
                output::not_a_source(&self.plan.path, &self.plan.project)
                    .map_err(|error| error.message)?;
                output::remove_parts(part.as_slice()).map_err(|error| error.message)?;
                *outputs = output::Files::new(replace);
                movie = outputs
                    .add(&self.plan.path)
                    .map_err(|error| error.to_string())?;
                video.codec = Codec::ProRes;
                video.bits = 10;
                self.plan.video = Some(video);
                self.plan.options = fallen_back(&self.plan.options);
                self.plan.encoder = None;
                self.fallback = true;
                self.tell_too(&format!(
                    "hardware encoding is unavailable ({why}); writing ProRes to .mov"
                ));
                open(&movie, video, tracks).map_err(|error| error.to_string())?
            }
            Err(error) => return Err(error.to_string()),
        };
        // The encoder by the name that libav has for it, as it is asked for by.
        let used = writer.encoder();
        let name = used.encoder_name(video.codec).unwrap_or(used.name());
        self.encoder = Some(name.into());
        // Media Foundation wrote it on Windows, or VideoToolbox allowed the processor on macOS,
        // where it was not asked for by name: no encoder of the graphics card opened for this
        // picture.
        if used.is_fallback() && self.plan.encoder.is_none() {
            self.fallback = true;
            let by = if used == EncoderPath::MediaFoundation {
                format!("Windows Media Foundation ({name}), without what was asked of the profile")
            } else {
                format!("VideoToolbox of macOS, allowed to encode on the processor ({name})")
            };
            self.tell_too(&format!(
                "no hardware encoder of {} opens for this picture on this machine; it is \
                 encoded by {by}",
                video.codec.name()
            ));
        }
        Ok(writer)
    }

    /// The sound of the export: Audio Normalization found first where it is asked for, by
    /// measuring the bus over the whole range; then the bus started at the first sample of the
    /// range. None for a film whose timeline has no clip of sound that is on.
    fn mix(
        &mut self,
        project: &Arc<Project>,
        timeline: &clavilux_model::Timeline,
    ) -> Result<Option<sound::Mix>, String> {
        let Some(mut plan) = self.plan.sound.clone() else {
            return Ok(None);
        };
        if !has_sound(timeline) && plan.normalize.take().is_some() {
            self.tell_too("there is no sound to normalize: the film has no sound");
        }
        let at = sample_at(timeline, self.plan.range.start, timeline.sample_rate)?;
        let frames = sample_at(
            timeline,
            self.plan.range.end - self.plan.range.start,
            plan.rate,
        )?;
        let frames = usize::try_from(frames).map_err(|_| "export exceeds audio sample time")?;
        let video = self.video.clone();
        let found = sound::normalize(
            project,
            self.plan.timeline,
            &plan,
            (at, frames),
            &video,
            &mut |measuring| {
                // Each pass is told as it starts; within it, every 250 ms at the most.
                if self.measuring.is_none_or(|was| was.pass != measuring.pass) {
                    self.told = None;
                }
                self.measuring = Some(measuring);
                self.tell("running");
                self.cancelled()
            },
        );
        self.measuring = None;
        let found = found?;
        let finish = match &found {
            Some((normalizing, found)) => {
                if !found.met {
                    let why = if found.before.integrated.is_none() {
                        "the sound has no loudness to measure; it is left as it is"
                    } else {
                        "the sound could not be brought to the standard; it is as near as it came"
                    };
                    self.tell_too(why);
                }
                self.normalization = Some(sound::told(normalizing, found));
                found.finish
            }
            None => clavilux_audio::deliver::Finish::default(),
        };
        sound::Mix::start(project, self.plan.timeline, &plan, finish, at, &video).map(Some)
    }

    /// The sound of each bus of the export, in the order of its plan: the first as
    /// [`Worker::mix`] makes it, with its Audio Normalization, and each bus after it started at
    /// the same sample, by a graph of its own. None for a film without sound.
    fn mixes(
        &mut self,
        project: &Arc<Project>,
        timeline: &clavilux_model::Timeline,
    ) -> Result<Vec<sound::Mix>, String> {
        let Some(first) = self.mix(project, timeline)? else {
            return Ok(Vec::new());
        };
        let mut mixes = vec![first];
        if let Some(plan) = &self.plan.sound {
            let at = sample_at(timeline, self.plan.range.start, timeline.sample_rate)?;
            let index = self.plan.timeline;
            for bus in &plan.more {
                let finish = clavilux_audio::deliver::Finish::default();
                mixes.push(sound::Mix::of_bus(
                    project,
                    index,
                    plan,
                    bus,
                    finish,
                    at,
                    &self.video,
                )?);
            }
        }
        Ok(mixes)
    }

    /// Adds `why` to the message of the export.
    fn tell_too(&mut self, why: &str) {
        if self
            .message
            .as_deref()
            .is_some_and(|earlier| earlier.contains(why))
        {
            return;
        }
        self.message = Some(match self.message.take() {
            Some(earlier) => format!("{earlier}; {why}"),
            None => why.to_owned(),
        });
    }

    /// Run the export: its one film ([`Worker::run`]); or, of an export of each clip as a
    /// file of its own, the film of each clip, one after another, each rendered and published
    /// as a film is, of the project that shows its clip alone. An export that is cancelled or
    /// fails keeps the films that it finished, and takes away the one that it was at.
    fn run_all(&mut self) -> Result<(), String> {
        self.run_films(Self::run)
    }

    fn run_films(
        &mut self,
        mut write: impl FnMut(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.plan.video.is_some() {
            let project = &self.plan.project;
            self.missing_fonts = missing_fonts(project, &project.timelines[self.plan.timeline].id);
        }
        let films = std::mem::take(&mut self.plan.films);
        if films.is_empty() {
            return write(self);
        }
        self.films.count = films.len();
        self.films.total = films
            .iter()
            .map(|film| self.plan.frames_of(&film.range))
            .sum();
        let requested = (self.plan.video, self.plan.options, self.plan.encoder);
        for (index, film) in films.into_iter().enumerate() {
            (self.plan.video, self.plan.options, self.plan.encoder) = requested;
            self.restored = 0;
            self.encoder = None;
            self.normalization = None;
            self.cancelled()?;
            self.plan.project = film.project;
            self.plan.range = film.range;
            if self.plan.record_from_timeline {
                let timeline = &self.plan.project.timelines[self.plan.timeline];
                self.plan.options.timecode = self
                    .plan
                    .video
                    .and_then(|v| record_start(timeline, self.plan.range.start, v.rate));
            }
            self.plan.path = film.path;
            self.films.index = index + 1;
            self.films.clip = film.clip;
            // The frames of the films written before this one are counted apart from its own.
            self.films.before += self.frame;
            self.frame = 0;
            self.told = None;
            self.normalization = None;
            write(self)?;
            self.films.written.push(self.plan.path.clone());
        }
        Ok(())
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the files, then each frame and its sound, then the end, in order"
    )]
    fn run(&mut self) -> Result<(), String> {
        self.cancelled()?;
        let project = Arc::clone(&self.plan.project);
        let timeline = &project.timelines[self.plan.timeline];
        // The readers of the export's pictures, which hold the hooks of the engine's video
        // parts that it draws what models make through (video spec §7.8).
        let sources = self.sources();
        self.tell("running");
        let hooks = sources.video().0;
        self.ensure_models(&project, hooks)?;
        if self.plan.video.is_some() {
            let timeline = &timeline.id;
            let range = Some((self.plan.range.start, self.plan.range.end));
            crate::video_ai::made::super_scale::refresh_for_export(
                hooks,
                &mut self.plan.project,
                timeline,
                range,
            )?;
        }
        let project = Arc::clone(&self.plan.project);
        let timeline = &project.timelines[self.plan.timeline];
        if self.plan.hdr.wants_pass()
            || self
                .plan
                .sound
                .as_ref()
                .is_some_and(|sound| sound.normalize.is_some())
        {
            // Expensive measuring passes should start only after validating the destination and encoder.
            let mut probe = output::Files::new(false);
            probe.add(&self.plan.path).map_err(|err| err.to_string())?;
            if let Some(video) = self.plan.video {
                let encoders: &[clavilux_media::EncoderPath] = match self.plan.encoder.as_ref() {
                    Some(path) => std::slice::from_ref(path),
                    None => clavilux_media::EncoderPath::of(video.codec),
                };
                let opens = encoders
                    .iter()
                    .any(|&path| clavilux_media::opens(path, &video, &self.plan.options));
                if !opens {
                    let mut fallback = video;
                    fallback.codec = Codec::ProRes;
                    fallback.bits = 10;
                    if self.plan.encoder.is_some()
                        || self.plan.hdr.vivid()
                        || matches!(video.codec, Codec::ProRes | Codec::DnxHr)
                        || !clavilux_media::EncoderPath::of(Codec::ProRes)
                            .iter()
                            .any(|&path| {
                                clavilux_media::opens(
                                    path,
                                    &fallback,
                                    &fallen_back(&self.plan.options),
                                )
                            })
                    {
                        return Err("no encoder can open the requested video settings".into());
                    }
                }
            }
        }
        let mut mixes = self.mixes(&project, timeline)?;
        self.cancelled()?;
        // HDR (studio5-vivid): the film drawn once before it is written, where its light or the
        // statistics of its scenes are to be known before its first frame.
        self.light_pass(&project, timeline)?;
        // The frames a second are of the frames written, not of the measuring before them.
        self.since = Instant::now();
        // A track for each bus, or for each channel of each: one without a name, of a bus
        // asked for as it always was.
        let mut tracks = match &self.plan.sound {
            Some(plan) => sound::tracks(plan, &mixes),
            None => Tracks::default(),
        };
        // The tracks of subtitles that the film holds itself, where it is asked for.
        if self.plan.embed {
            tracks.subtitles =
                srt::embedded(timeline, &self.plan.subtitle_tracks, &self.plan.range);
            // Their cues are counted in frames of the film: at its own rate, where that is
            // another than the timeline's.
            if let Some(retimed) = self.plan.retimed {
                for cue in tracks
                    .subtitles
                    .iter_mut()
                    .flat_map(|track| &mut track.cues)
                {
                    let (start, end) = (cue.start, cue.start + cue.length);
                    cue.start = retimed.at_rate(start);
                    cue.length = (retimed.at_rate(end) - cue.start).max(1);
                }
            }
        }
        let mp4 = self
            .plan
            .path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("mp4"));
        for tag in tracks
            .subtitles
            .iter()
            .filter_map(|track| track.language.as_deref())
        {
            if !tag.is_empty() && tag != "und" && clavilux_media::language_code(tag, mp4).is_none()
            {
                self.tell_too(&format!("subtitle language {tag} is not supported by this container and will be marked und"));
            }
        }
        let split = self.plan.sound.as_ref().is_some_and(|plan| plan.split);
        let mut outputs = output::Files::new(self.plan.replace);
        let mut file = if self.plan.video.is_some() {
            File::Movie(self.writer(&mut outputs, &tracks)?)
        } else {
            let part = outputs
                .add(&self.plan.path)
                .map_err(|error| error.to_string())?;
            let settings = tracks
                .sounds
                .first()
                .map(|track| track.settings)
                .ok_or("an export of sound alone has sound")?;
            let writer = SoundWriter::create(&part, settings).map_err(|error| error.to_string())?;
            self.encoder = Some(writer.encoder().into());
            File::Sound(writer)
        };
        let sidecars = srt::sidecars(
            timeline,
            &self.plan.subtitle_tracks,
            &self.plan.path,
            self.plan.range.clone(),
            &self.plan.sidecars,
        );
        for (path, text) in sidecars {
            let stale = output::check(&path, &self.plan.project_dir, self.plan.replace)
                .map_err(|error| error.message)?;
            output::remove_parts(stale.as_slice()).map_err(|error| error.message)?;
            let part = outputs.add(&path).map_err(|error| error.to_string())?;
            std::fs::write(part, text).map_err(|error| error.to_string())?;
        }
        let mut drawing = match &file {
            File::Movie(_) => {
                let mut drawing = self.drawing(timeline)?;
                drawing
                    .grading
                    .update(&drawing.gpu, &project, self.plan.timeline);
                for item in drawing.grading.missing() {
                    self.tell_too(&format!("missing LUT: {}", item.name));
                    if !self.missing.iter().any(|old| old.name == item.name) {
                        self.missing.push(item.clone());
                    }
                }
                Some(drawing)
            }
            File::Sound(_) => None,
        };
        let mut samples = 0;
        let mut shot = Shot::default();
        // The index of the timeline, made once for all the frames of the film.
        let indexed = resolve::Indexed::of(timeline);
        self.tell("running");
        for number in 0..self.plan.frames() {
            self.cancelled()?;
            if let (File::Movie(writer), Some(drawing)) = (&mut file, &mut drawing) {
                // The frame as it goes to the encoder: a frame of 4:2:0 is a picture; one whose
                // chroma is kept is given as it is.
                let kept = self
                    .frame_of(drawing, &indexed, &sources, number, &mut shot)
                    .map_err(|why| format!("frame {number} of the export: {why}"))?;
                // HDR (studio5-vivid): the light of the frame of PQ, MaxCLL and MaxFALL, and
                // its HDR Vivid metadata, given to the writer before the frame.
                self.plan.hdr.frame(writer, &shot, kept)?;
                let encoder = self.encoder.clone().unwrap_or_default();
                let written = if kept {
                    writer.video_native(&shot.native)
                } else {
                    writer.video(&shot.picture)
                };
                written.map_err(|error| {
                    format!(
                        "the encoder {encoder} failed at frame {} of the export: {error}",
                        self.frame
                    )
                })?;
            }
            self.frame += 1;
            if !mixes.is_empty() {
                let rate = self.plan.sound.as_ref().map_or(48_000, |plan| plan.rate);
                let end = self.plan.sample_after(timeline, self.frame, rate)?;
                let needed = usize::try_from(end - samples).map_err(|_| "invalid audio block")?;
                let failed = |error: MediaError| format!("the sound encoder failed: {error}");
                // The tracks in the order of the buses; of a bus whose channels are each a
                // track, in the order that the file has its channels.
                let mut track = 0;
                for mix in &mut mixes {
                    let run = mix.take(needed)?;
                    if !split {
                        file.audio_of(track, &run).map_err(failed)?;
                        track += 1;
                        continue;
                    }
                    let channels = mix.channels();
                    for channel in 0..channels {
                        let one: Vec<f32> = run
                            .iter()
                            .skip(channel)
                            .step_by(channels)
                            .copied()
                            .collect();
                        file.audio_of(track, &one).map_err(failed)?;
                        track += 1;
                    }
                }
                samples = end;
            }
            self.tell("running");
            // Keep at most one export frame submitted; never queue an entire job on the GPU.
            std::thread::yield_now();
        }
        if self.restored > 0 {
            let restored = format!(
                "the graphics device was lost and made again {} time(s); the export went on",
                self.restored
            );
            self.tell_too(&restored);
        }
        self.cancelled()?;
        self.tell_as("running", Some("finishing"));
        match file {
            File::Movie(mut writer) => {
                // HDR (studio5-vivid): the light of the film said to its file; and, once the
                // file is whole, its cuvv box put in and its HDR Vivid metadata read back.
                self.plan.hdr.finish(&mut writer)?;
                writer
                    .finish()
                    .map_err(|error| format!("the movie could not be finished: {error}"))?;
                if self.plan.hdr.vivid() {
                    let mut note = self.progress_note("running", None);
                    let mut last = Instant::now();
                    let cancel = &self.cancel;
                    let notify = &self.notify;
                    let result = self.plan.hdr.close(
                        &output::part_of(&self.plan.path),
                        |stage, done, total| {
                            if cancel.load(Ordering::Acquire) {
                                return Err(std::io::ErrorKind::Interrupted.into());
                            }
                            if done == 0
                                || done == total
                                || last.elapsed() >= Duration::from_millis(250)
                            {
                                note["stage"] = json!(stage);
                                note["stage_done"] = json!(done);
                                note["stage_total"] = json!(total);
                                notify(&note);
                                last = Instant::now();
                            }
                            Ok(())
                        },
                    );
                    self.cancelled()?;
                    result?;
                }
            }
            File::Sound(writer) => writer
                .finish()
                .map_err(|error| format!("the sound could not be finished: {error}"))?,
        }
        self.cancelled()?;
        outputs.publish().map_err(|error| error.to_string())
    }

    /// The card, a compositor and a picture of the size of the timeline to draw on with them,
    /// its chroma sampled as the encoder of the film takes it ([`sampling_of`]).
    fn drawing(&self, timeline: &clavilux_model::Timeline) -> Result<Drawing, String> {
        let gpu = self.graphics.gpu().map_err(|error| error.to_string())?;
        let compositor = Compositor::new(Arc::clone(&gpu));
        let bits = self.plan.video.map_or(8, |video| video.bits);
        let sampling = self.plan.video.as_ref().map_or(Sampling::Yuv420, |video| {
            sampling_of(video, &self.plan.options)
        });
        let (width, height) = (timeline.width, timeline.height);
        let target = match (self.plan.scaled, &self.plan.video) {
            // The picture of the timeline made the size of the picture of the file on the card.
            (Some(scaling), Some(video)) => Target::export_scaled(
                &gpu,
                width,
                height,
                bits,
                sampling,
                (video.width, video.height),
                scaling,
            ),
            _ => Target::export_sampled(&gpu, width, height, bits, sampling),
        }
        .map_err(|error| error.to_string())?;
        target.set_matrix(self.plan.output.matrix);
        // What is burned in is drawn over the pictures of the file themselves, at their size.
        let over = match &self.plan.burn {
            Some(_) => {
                let over = Target::export_over(&target).map_err(|error| error.to_string())?;
                over.set_matrix(self.plan.output.matrix);
                Some(over)
            }
            None => None,
        };
        Ok(Drawing {
            flow_error: None,
            grading: Grading::new(self.luts.clone()),
            graded_for: None,
            gpu,
            compositor,
            target,
            over,
        })
    }

    /// Frame `number` of the film (from 0) as it goes to its encoder, read back into `shot`:
    /// the whole of what makes a frame of the film, and nothing of the encoder or of the file,
    /// so that whatever looks at the frames of a film before they are written (a pass that
    /// measures their light) is given the very frames that are written, by this one function.
    ///
    /// It is the scene of the frame of the timeline that the frame of the film shows, the
    /// next of the range; of a film of another rate than the timeline's, the frame at its own
    /// time, each layer of media shown between two pictures where the frames are blended or
    /// moved along the motion ([`Plan::shown`], [`scene_shown`]). The scene is graded and
    /// drawn, made the size of the picture of the file and put through its output transform,
    /// what is burned in is drawn over it, and it is read back ([`Worker::draw`]).
    ///
    /// Gives whether the chroma of the frame is kept: it is then `shot.native`, as the encoder
    /// takes it, and else `shot.picture`, of 4:2:0. `indexed` is the timeline of the export,
    /// of the project of the plan, with its index, which whoever asks for the frames of a film
    /// makes once for them all. It depends on `number` alone, not on how many frames were
    /// written: the same number gives the same frame, in whatever order frames are asked for.
    fn frame_of(
        &mut self,
        drawing: &mut Drawing,
        indexed: &resolve::Indexed<'_>,
        sources: &Sources,
        number: i64,
        shot: &mut Shot,
    ) -> Result<bool, String> {
        let project = Arc::clone(&self.plan.project);
        let timeline = indexed.timeline();
        // The frame of the timeline that this frame of the film shows.
        let shown = self.plan.shown(number);
        // Of a film of the rate of its timeline, the layers of compositions kept in the render
        // cache, where the export reads it, are drawn from it.
        let _ = draw::failure();
        let mut told = if shown.next.is_none() && self.cache.reads() {
            let at = project.timelines.iter().position(|t| t.id == timeline.id);
            if let Some(at) = at {
                self.cache
                    .prepare(&project, at, &drawing.gpu, &self.luts.roots);
            }
            let layers = indexed.video_at(&project, shown.frame);
            let cached = |layer: &resolve::Layer| self.cache.drawn(layer, shown.frame);
            scene_of_told(&project, timeline, layers, sources, &cached)?
        } else {
            scene_shown(&project, indexed, shown, sources)?
        };
        self.draw(
            drawing,
            timeline,
            (&mut told, shown.frame, number),
            sources.video(),
            shot,
        )?;
        Ok(drawing.target.sampling() != Some(Sampling::Yuv420))
    }

    /// The scene of what is burned into frame `number` of the film (the subtitles, the
    /// watermark, the line of data), coloured as titles are and through the output transform;
    /// none of a film into which nothing is burned. `clips` are those of the layers of the
    /// frame, and `frame` the frame of the timeline that it shows.
    fn burned(
        &self,
        drawing: &Drawing,
        timeline: &clavilux_model::Timeline,
        clips: &[String],
        (frame, number): (i64, i64),
    ) -> Option<Scene> {
        let burn = self.plan.burn.as_ref()?;
        let over = drawing.over.as_ref()?;
        let video = self.plan.video.as_ref()?;
        let mut scene = burn.scene(
            over.size(),
            &burn::Frame {
                project: &self.plan.project,
                timeline,
                clips,
                shown: frame,
                number,
                rate: video.rate,
                start: self.plan.options.timecode,
            },
        );
        drawing.grading.colour_over(&mut scene);
        Some(scene)
    }

    /// Draw frame `number` of the film, its scene graded as the clips of its layers and the
    /// timeline are at `frame` of the timeline, with what is burned in over it, and read it
    /// back. Where the card is lost, before or while it draws, a new card is made and the frame
    /// is drawn again with it (its grades made again on it): nothing of the frame was written
    /// yet, so the export goes on from the last frame that it wrote. The export fails, saying
    /// so, where no card can be made again within [`RESTORE`].
    ///
    /// Each layer is graded with the planes of its nodes at the source frame that it shows,
    /// through `video`, the hooks and what the export's readers draw for (video spec §11.5).
    /// An export never draws a stand-in for what a model makes (§2): a frame of which the draw
    /// or the grade says that one was drawn fails the export, saying why.
    fn draw(
        &mut self,
        drawing: &mut Drawing,
        timeline: &clavilux_model::Timeline,
        (told, frame, number): (&mut Told, i64, i64),
        (hooks, wanted): (&Hooks, Wanted),
        shot: &mut Shot,
    ) -> Result<(), String> {
        #[cfg(test)]
        if self.lose_at == Some(number) {
            drawing.gpu.mark_lost("lost by a test of the export");
        }
        let mut restored = 0;
        loop {
            if drawing.gpu.is_lost() {
                if restored == 3 {
                    return Err(format!(
                        "the graphics device was lost again and again at frame {number} of the \
                         export"
                    ));
                }
                *drawing = self.restore(timeline)?;
                restored += 1;
                self.restored += 1;
            }
            drawing
                .grading
                .update(&drawing.gpu, &self.plan.project, self.plan.timeline);
            if drawing.graded_for != Some(wanted) {
                drawing.grading.set_video(hooks.clone(), wanted);
                drawing.graded_for = Some(wanted);
            }
            let pending = told.grade(&self.plan.project, &drawing.grading, frame);
            if told.provisional || pending {
                let why = draw::failure()
                    .unwrap_or_else(|| "a result of a model is not made yet".to_owned());
                return Err(format!(
                    "frame {number} of the export could not have what models make of it: {why}"
                ));
            }
            let burned = self.burned(drawing, timeline, &told.clips, (frame, number));
            let drawn = {
                let _turn = self.graphics.draw_turn(false);
                self.cancelled()?;
                let mut draw = || {
                    let before = drawing.gpu.uncaught_errors().0;
                    let rendered = drawing.render(&told.scene, burned.as_ref(), shot);
                    let (after, message) = drawing.gpu.uncaught_errors();
                    (
                        rendered,
                        (after != before).then(|| message.unwrap_or_else(|| "GPU error".into())),
                    )
                };
                let (mut rendered, error) = draw();
                if let Some(first) = error {
                    let (again, repeated) = draw();
                    rendered = match repeated {
                        Some(last) => Err(format!("GPU draw failed: {first}, retry: {last}")),
                        None => again,
                    };
                }
                if self.flow_error.is_none() {
                    if let Some(error) = &drawing.flow_error {
                        crate::log::log("render_flow_failure", &json!({"message":error}));
                        self.flow_error = Some(error.clone());
                    }
                }
                rendered
            };
            match drawn {
                Ok(()) => return Ok(()),
                Err(_) if drawing.gpu.is_lost() => {}
                Err(error) => {
                    return Err(format!(
                        "frame {number} of the export could not be drawn: {error}"
                    ))
                }
            }
        }
    }

    /// A drawing on a card made in place of one that was lost, waited for until one can be made
    /// or the export is cancelled.
    fn restore(&mut self, timeline: &clavilux_model::Timeline) -> Result<Drawing, String> {
        let since = Instant::now();
        let mut why = String::from("every card made was lost at once");
        loop {
            self.cancelled()?;
            match self.drawing(timeline) {
                Ok(drawing) if !drawing.gpu.is_lost() => {
                    crate::log::log(
                        "render_gpu_restored",
                        &json!({"job":self.job, "frame":self.frame, "adapter":drawing.gpu.name()}),
                    );
                    return Ok(drawing);
                }
                Ok(_) => {}
                Err(error) => why = error,
            }
            if since.elapsed() >= RESTORE {
                return Err(format!(
                    "the graphics device was lost at frame {} of the export and could not be \
                     made again: {why}",
                    self.frame
                ));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

/// A frame of an export read back from the card: as a picture of 4:2:0, or, of an export
/// whose chroma is kept, as a picture that keeps it. Whichever the export reads its frames as
/// keeps its memory from frame to frame; the other stays empty.
#[derive(Default)]
struct Shot {
    picture: Picture,
    native: NativePicture,
}

/// How the chroma of the frames of an export of `video` is read back from the card: as its
/// encoder takes it, so that no sample of chroma is made of others on the way. `ProRes` 422
/// takes 4:2:2, and 4444 and 4444 XQ take 4:4:4, with alpha where the film has alpha; `DNxHR`
/// takes 4:2:2, and its 444 takes 4:4:4; the encoders of H.264, HEVC and AV1 take 4:2:0, as
/// they always were given it.
fn sampling_of(video: &VideoSettings, options: &VideoOptions) -> Sampling {
    if video.codec == Codec::DnxHr {
        let profile = options.dnx.unwrap_or_else(|| DnxProfile::of(video.quality));
        return if profile.is_444() {
            Sampling::Yuv444
        } else {
            Sampling::Yuv422
        };
    }
    if video.codec != Codec::ProRes {
        return Sampling::Yuv420;
    }
    let profile = options
        .prores
        .unwrap_or_else(|| ProResProfile::of(video.quality));
    match (profile.is_4444(), options.alpha) {
        (false, _) => Sampling::Yuv422,
        (true, false) => Sampling::Yuv444,
        (true, true) => Sampling::Yuva444,
    }
}

/// What is asked of the ProRes that is written where no encoder of the card opens for the codec
/// asked for: nothing of what was asked of that codec, but the timecode of the file.
fn fallen_back(asked: &VideoOptions) -> VideoOptions {
    VideoOptions {
        timecode: asked.timecode,
        ..VideoOptions::default()
    }
}

impl Request {
    /// Whether it asks anything of a picture beside its codec and quality.
    fn asks_of_picture(&self) -> bool {
        self.profile.is_some()
            || self.alpha
            || self.size.is_some()
            || self.bitrate.is_some()
            || self.keyframe_interval.is_some()
            || self.b_frames.is_some()
            || self.encoder.is_some()
            || self.start_timecode.is_some()
            || self.rate.is_some()
            || self.rate_conversion.is_some()
            || self.burn_in.is_some()
            || self.use_render_cache
    }
}

/// What else the picture of `request` is encoded by, checked against the picture `video` that
/// it makes: nothing where the request asks for nothing more than it always could.
#[allow(
    clippy::too_many_lines,
    reason = "each thing asked of the picture in turn"
)]
fn options_of(request: &Request, video: Option<&VideoSettings>) -> Result<VideoOptions, Fault> {
    let refused = |message: &str, reason: &str| {
        Err(Fault::params(message).with_data(json!({"reason": reason})))
    };
    let Some(video) = video else {
        return Ok(VideoOptions::default());
    };
    let prores_codec = video.codec == Codec::ProRes;
    let dnx_codec = video.codec == Codec::DnxHr;
    // ProRes and DNxHR are written at the rate of their profile, every frame a key frame.
    let intra = prores_codec || dnx_codec;
    // A profile of ProRes for ProRes, one of DNxHR for DNxHR, and one of H.264 or HEVC for
    // those, that its bits have.
    let (prores, dnx, profile) = match request.profile {
        None => (None, None, None),
        Some(profile) if prores_codec => {
            let Some(prores) = profile.prores() else {
                return refused(
                    "profile: prores is of the profile proxy, lt, 422, hq, 4444 or 4444xq",
                    "profile",
                );
            };
            (Some(prores), None, None)
        }
        Some(profile) if dnx_codec => {
            let Some(dnx) = profile.dnx() else {
                return refused(
                    "profile: dnxhr is of the profile dnxhr_lb, dnxhr_sq, dnxhr_hq, dnxhr_hqx or \
                     dnxhr_444",
                    "profile",
                );
            };
            (None, Some(dnx), None)
        }
        Some(profile) => {
            let fits = matches!(
                (video.codec, profile.coded(), video.bits),
                (
                    Codec::H264,
                    Some(Profile::Baseline | Profile::Main | Profile::High),
                    _
                ) | (Codec::Hevc, Some(Profile::Main), 8)
                    | (Codec::Hevc, Some(Profile::Main10), 10)
            );
            if !fits {
                return refused(
                    "profile: h264 is of the profile baseline, main or high; hevc of main in 8 \
                     bits and of main10 in 10; av1 has the one profile, and takes none",
                    "profile",
                );
            }
            (None, None, profile.coded())
        }
    };
    if request.alpha && !prores.is_some_and(ProResProfile::is_4444) {
        return refused(
            "alpha is exported as prores of the profile 4444 or 4444xq",
            "alpha",
        );
    }
    let bit_rate = match request.bitrate {
        None => None,
        Some(asked) => {
            let most = asked
                .max
                .unwrap_or_else(|| asked.average.saturating_add(asked.average / 2));
            let (least, mean_most, peak_most) = BIT_RATES;
            if intra
                || !(least..=mean_most).contains(&asked.average)
                || most < asked.average
                || most > peak_most
            {
                return refused(
                    "bitrate: h264, hevc and av1 take an average from 100000 to 800000000 bits \
                     a second and a max that is no less, to 1600000000; prores and dnxhr take \
                     none",
                    "video_bitrate",
                );
            }
            Some(BitRate {
                mean: asked.average,
                most,
            })
        }
    };
    if request
        .keyframe_interval
        .is_some_and(|frames| intra || frames == 0 || frames > MOST_KEY_INTERVAL)
    {
        return refused(
            "keyframe_interval: h264, hevc and av1 take 1 to 6000 frames; prores and dnxhr take \
             none",
            "keyframe_interval",
        );
    }
    if request
        .b_frames
        .is_some_and(|frames| intra || frames > MOST_B_FRAMES)
    {
        return refused(
            "b_frames: h264, hevc and av1 take 0 to 7; prores and dnxhr take none",
            "b_frames",
        );
    }
    if request
        .keyframe_interval
        .zip(request.b_frames)
        .is_some_and(|(gop, b)| b > gop.saturating_sub(2))
    {
        return refused("b_frames: too many for this keyframe_interval", "b_frames");
    }
    let timecode = match &request.start_timecode {
        None => None,
        Some(said) => {
            let Some(timecode) = timecode_of(said, video.rate) else {
                return refused(
                    "start_timecode: a timecode is HH:MM:SS:FF, hours to 23, the frame one of \
                     the second; HH:MM:SS;FF drops frames, at 29.97 and 59.94 frames a second \
                     alone, where the first two numbers (four at 59.94) of each minute but \
                     every tenth do not exist",
                    "start_timecode",
                );
            };
            Some(timecode)
        }
    };
    Ok(VideoOptions {
        prores,
        dnx,
        alpha: request.alpha,
        bit_rate,
        key_interval: request.keyframe_interval,
        b_frames: request
            .b_frames
            .and_then(|frames| u8::try_from(frames).ok()),
        profile,
        timecode,
    })
}

/// Refuse B-frames that are asked of an encoder that has none, before anything is written:
/// the encoder `named`, where it has none at all, or where it opens on this machine without
/// them and not with them; or, where none is named, every encoder of the codec that opens
/// here. Nothing is opened where no B-frames are asked for.
fn b_frames_can_be(
    video: &VideoSettings,
    options: &VideoOptions,
    named: Option<EncoderPath>,
) -> Result<(), Fault> {
    if options.b_frames.is_none_or(|most| most == 0) {
        return Ok(());
    }
    let codec = video.codec;
    let lacking = match named {
        Some(encoder) if !encoder.has_b_frames(codec) => Some(encoder),
        Some(encoder) => clavilux_media::lacks_b_frames(&[encoder], video, options),
        None => clavilux_media::lacks_b_frames(EncoderPath::of(codec), video, options),
    };
    match lacking {
        None => Ok(()),
        Some(encoder) => {
            let name = encoder.encoder_name(codec).unwrap_or(encoder.name());
            Err(Fault::params(format!(
                "b_frames: {name} has no B-frames on this machine; leave b_frames out, or ask \
                 for 0"
            ))
            .with_data(json!({"reason": "b_frames", "encoder": name})))
        }
    }
}

/// Keep the timeline clock at the in point, converting the fractional second
/// to a frame of the output. The timecode tag and burn-in share this value.
fn record_start(
    timeline: &clavilux_model::Timeline,
    frame: i64,
    rate: clavilux_model::Rate,
) -> Option<Timecode> {
    use clavilux_model::Timecode as Tc;
    if timeline.start_timecode.is_zero() && frame == 0 {
        return None;
    }
    let start = timeline.start_timecode.after(frame, timeline.rate);
    let text = start.text(timeline.rate);
    let frames =
        text.get(9..)?.parse::<i64>().ok()? * Tc::nominal(rate) / Tc::nominal(timeline.rate).max(1);
    let drop_frame = start.drop_frame && matches!((rate.num, rate.den), (30000 | 60000, 1001));
    let mut tc = Timecode {
        hours: text.get(..2)?.parse().ok()?,
        minutes: text.get(3..5)?.parse().ok()?,
        seconds: text.get(6..8)?.parse().ok()?,
        frames: u8::try_from(frames).ok()?,
        drop_frame,
    };
    if drop_frame && !tc.is_of(rate) {
        tc.frames = if rate.num == 30000 { 2 } else { 4 };
    }
    tc.is_of(rate).then_some(tc)
}

/// The timecode that `said` writes, `HH:MM:SS:FF` (or `HH:MM:SS;FF`, dropping frames), of a
/// picture of `rate` frames a second: none where it is not written so, names no time of the day
/// or no frame of the second, drops frames at a rate that drops none, or is one of the numbers
/// that are dropped (the first two of a minute that is not a tenth, four at 59.94).
fn timecode_of(said: &str, rate: clavilux_model::Rate) -> Option<Timecode> {
    let bytes = said.as_bytes();
    if bytes.len() != 11 || bytes[2] != b':' || bytes[5] != b':' {
        return None;
    }
    let drop_frame = match bytes[8] {
        b':' => false,
        b';' => true,
        _ => return None,
    };
    let two = |at: usize| -> Option<u8> {
        let digits = &bytes[at..at + 2];
        digits
            .iter()
            .all(u8::is_ascii_digit)
            .then(|| (digits[0] - b'0') * 10 + (digits[1] - b'0'))
    };
    let (hours, minutes, seconds, frames) = (two(0)?, two(3)?, two(6)?, two(9)?);
    let timecode = Timecode {
        hours,
        minutes,
        seconds,
        frames,
        drop_frame,
    };
    timecode.is_of(rate).then_some(timecode)
}

/// The file of an export: a film, or sound alone.
enum File {
    Movie(Writer),
    Sound(SoundWriter),
}

impl File {
    /// Encodes the next samples of track `track` of the sound: a film may have several, the
    /// sound alone has the one.
    fn audio_of(&mut self, track: usize, samples: &[f32]) -> Result<(), MediaError> {
        match self {
            File::Movie(writer) => writer.audio_of(track, samples),
            File::Sound(writer) => writer.audio(samples),
        }
    }
}

/// Whether `timeline` has a clip of sound that is on, on a track of sound that is on.
fn has_sound(timeline: &clavilux_model::Timeline) -> bool {
    timeline.tracks.iter().any(|track| {
        track.kind == TrackKind::Audio
            && track.enabled
            && track.clips.iter().any(|clip| clip.enabled)
    })
}

/// The sample at `rate` of the start of frame `frame` of `timeline` (counted from its start, or
/// from the start of the export), to the sample below.
fn sample_at(timeline: &clavilux_model::Timeline, frame: i64, rate: u32) -> Result<i64, String> {
    i64::try_from(
        i128::from(frame) * i128::from(rate) * i128::from(timeline.rate.den)
            / i128::from(timeline.rate.num),
    )
    .map_err(|_| "export exceeds audio sample time".to_owned())
}

/// The tags of a file whose frames are put out as `output`.
fn tags_of(output: &Output) -> ColorTags {
    ColorTags {
        primaries: output.primaries,
        transfer: output.transfer,
        matrix: output.matrix_code,
        full_range: false,
        // HDR10's static metadata, of PQ: HLG is relative to its display, and says none.
        mastering: output.hdr.filter(|hdr| hdr.pq).map(|hdr| Mastering {
            primaries: hdr.primaries,
            white: hdr.white,
            min_nits: hdr.min_nits,
            max_nits: hdr.peak,
        }),
        // HDR (studio5-vivid): said by the worker where it is known before the first frame.
        light: None,
    }
}

/// How long an export waits for a card to be made again after one was lost.
const RESTORE: Duration = Duration::from_secs(30);

/// How often the thread that watches an export waiting for jobs of models looks whether it was
/// cancelled.
const WAIT_LOOKS: Duration = Duration::from_millis(50);

/// What `wait` gives, which waits for jobs of models, given a cancel of the models' runtime that
/// is set as soon as `cancelled` is (the export cancelled meanwhile): a thread of its own looks
/// at it every [`WAIT_LOOKS`] while `wait` runs. Where no such thread can be made, the wait is
/// not cut short.
pub(crate) fn waiting<T>(
    cancelled: &AtomicBool,
    wait: impl FnOnce(&clavilux_infer::Cancel) -> T,
) -> T {
    let cancel = clavilux_infer::Cancel::new();
    let over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let _watcher = std::thread::Builder::new()
            .name("clavilux-export-wait".into())
            .spawn_scoped(scope, || {
                while !over.load(Ordering::Acquire) {
                    if cancelled.load(Ordering::Acquire) {
                        cancel.cancel();
                        return;
                    }
                    std::thread::sleep(WAIT_LOOKS);
                }
            });
        let waited = wait(&cancel);
        over.store(true, Ordering::Release);
        waited
    })
}

/// What an export draws its frames with.
struct Drawing {
    flow_error: Option<String>,
    /// The grades of the timeline, ready on the card.
    grading: Grading,
    /// For whom the grades were given the hooks that their planes are asked through (video
    /// spec §11.5), once; none until then.
    graded_for: Option<Wanted>,
    gpu: Arc<clavilux_compose::Gpu>,
    compositor: Compositor,
    target: Target,
    /// What is burned in is composed into this, over the pictures of `target`, and the frame
    /// is read back of it; none of a film into which nothing is burned.
    over: Option<Target>,
}

impl Drawing {
    /// Compose `scene` and read its picture back into `shot`; with `burned` composed over the
    /// picture first, where something is burned into the film: at the size of the picture of
    /// the file and after its output transform, the last thing done before it is read back.
    fn render(
        &mut self,
        scene: &Scene,
        burned: Option<&Scene>,
        shot: &mut Shot,
    ) -> Result<(), String> {
        self.compositor
            .render(scene, &self.target)
            .map_err(|error| error.to_string())?;
        if let Some(error) = self.compositor.flow_failure() {
            self.flow_error = Some(error.to_string());
        }
        let read = match (&self.over, burned) {
            (Some(over), Some(burned)) => {
                self.compositor
                    .render(burned, over)
                    .map_err(|error| error.to_string())?;
                over
            }
            _ => &self.target,
        };
        if read.sampling() == Some(Sampling::Yuv420) {
            read.read_picture(&mut shot.picture)
        } else {
            read.read_native(&mut shot.native)
        }
        .map_err(|error| error.to_string())
    }
}

/// Check the fonts named on this timeline, including enabled nested timelines.
pub(crate) fn missing_fonts(project: &Project, timeline: &str) -> Vec<String> {
    use clavilux_model::{fusion::NodeKind, Source as ClipSource};
    use std::collections::BTreeSet;
    let mut wanted = BTreeSet::new();
    let mut pending = vec![timeline.to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(t) = project.timelines.iter().find(|t| t.id == id) else {
            continue;
        };
        for track in t.tracks.iter().filter(|track| track.enabled) {
            if let Some(style) = &track.caption_style {
                wanted.insert(style.font.clone());
            }
            for clip in track.clips.iter().filter(|clip| clip.enabled) {
                match &clip.source {
                    ClipSource::Title { style, .. } => {
                        wanted.insert(style.font.clone());
                    }
                    ClipSource::Nested { timeline, .. } => pending.push(timeline.clone()),
                    _ => {}
                }
                if let Some(fusion) = &clip.fusion {
                    for node in &fusion.nodes {
                        if let NodeKind::TextPlus(text) = &node.kind {
                            wanted.insert(text.font.clone());
                        }
                    }
                }
            }
        }
    }
    wanted.remove("");
    clavilux_compose::missing_fonts(&wanted)
}

/// What an export shows at `frame` of the timeline, not yet graded, and the clip of each of its
/// layers (or the transition, for the colour of a dip), for [`Grading::grade`].
#[allow(
    dead_code,
    reason = "kept with its signature (video spec §10.1) for whoever grades without planes; the \
              tests call it, and the paths of this engine call `scene_told`"
)]
pub(crate) fn scene(
    project: &Project,
    timeline: &clavilux_model::Timeline,
    frame: i64,
    sources: &Sources,
) -> Result<(Scene, Vec<String>), String> {
    scene_told(project, timeline, frame, sources).map(|told| (told.scene, told.clips))
}

/// What [`scene`] makes of `frame` of the timeline, told as [`scene_of_told`] tells it: what
/// each layer shows of media, and whether a picture of it was a stand-in.
pub(crate) fn scene_told(
    project: &Project,
    timeline: &clavilux_model::Timeline,
    frame: i64,
    sources: &Sources,
) -> Result<Told, String> {
    let layers = resolve::video_at(timeline, project, frame);
    scene_of_told(project, timeline, layers, sources, &|_| None)
}

/// What a frame of a film shows ([`Shown`]): the scene of its frame of the timeline, as
/// [`scene_told`] makes it; and, of a film of another rate whose frame lies between two of the
/// timeline, each layer of media of it shown between the picture that its clip shows at that
/// frame and the one that it shows at the next, as a clip that is retimed by Frame Blend or by
/// Optical Flow shows two pictures of its media ([`towards`]): the one path that mixes two
/// pictures, and that finds the motion between them. The timeline is given with its index
/// (`indexed`), which finds what each frame shows without looking through its tracks.
pub(crate) fn scene_shown(
    project: &Project,
    indexed: &resolve::Indexed<'_>,
    shown: Shown,
    sources: &Sources,
) -> Result<Told, String> {
    let mut layers = indexed.video_at(project, shown.frame);
    if let Some(next) = shown.next {
        towards(&mut layers, &indexed.video_at(project, next.frame), next);
    }
    scene_of_told(project, indexed.timeline(), layers, sources, &|_| None)
}

/// Give each layer of media of `layers`, what a timeline shows at a frame, the picture that
/// the same clip shows at the next frame (`after`) as its second picture, `next.weight` of it
/// shown, the two moved along the motion between them where `next.flow` says so: what
/// [`resolve::Blend`] is of a clip that is retimed. A layer keeps its one picture where its
/// clip is not there at the next frame, shows the same picture there (a still, a freeze, media
/// of fewer frames a second), or shows two pictures of its own already (a clip retimed by
/// Frame Blend or Optical Flow, which is then shown as it is at the frame at or before the
/// time); a title and a colour are as they are at the frame at or before the time, as the
/// transform, the crop, the opacity, the composition and the grade of every layer are.
pub(crate) fn towards(layers: &mut [resolve::Layer], after: &[resolve::Layer], next: Next) {
    for layer in layers {
        // A layer of a Smooth Cut shows its morph, and mixes no second picture of its own.
        if layer.blend.is_some() || layer.morph.is_some() {
            continue;
        }
        if let resolve::Content::Nested(nested) = &mut layer.content {
            if let Some(other) = after.iter().find_map(|other| match &other.content {
                resolve::Content::Nested(inner)
                    if other.clip == layer.clip
                        && other.track == layer.track
                        && nested.timeline == inner.timeline
                        && nested.track == inner.track =>
                {
                    Some(inner)
                }
                _ => None,
            }) {
                towards(&mut nested.layers, &other.layers, next);
            }
            continue;
        }
        let resolve::Content::Media { media, tick } = &layer.content else {
            continue;
        };
        let second = after.iter().find_map(|other| match &other.content {
            resolve::Content::Media {
                media: its,
                tick: then,
            } if other.clip == layer.clip
                && other.track == layer.track
                && its == media
                && then != tick =>
            {
                Some(*then)
            }
            _ => None,
        });
        if let Some(tick) = second {
            layer.blend = Some(resolve::Blend {
                tick,
                weight: next.weight,
                flow: next.flow,
            });
        }
    }
}

/// The layers of clip `clip` at `frame` of a timeline of `project`, as its track shows them
/// were the track on: for a thumbnail of the clip (`timeline.thumbnail`), which shows it on a
/// track that is off too, and has nothing of the other tracks read. None where the clip is not
/// a clip of picture, is off, or is not seen at the frame.
pub(crate) fn clip_layers(
    project: &Project,
    timeline: &clavilux_model::Timeline,
    clip: &str,
    frame: i64,
) -> Vec<resolve::Layer> {
    let Some(track) = timeline.tracks.iter().find(|track| {
        track.kind == TrackKind::Video && track.clips.iter().any(|each| each.id == clip)
    }) else {
        return Vec::new();
    };
    let mut on = std::borrow::Cow::Borrowed(track);
    if !track.enabled {
        on.to_mut().enabled = true;
    }
    let mut layers = resolve::video_of_track_at(timeline, project, &on, frame);
    layers.retain(|layer| layer.clip == clip);
    layers
}

/// The scene of `layers` of a timeline, not yet graded, and the clip of each, as [`scene`]
/// makes it; each picture is read only here. A layer of a clip cut from a track of another
/// timeline ([`resolve::Nested`]) is a picture made of the scene of the layers of that track,
/// made here as this one is, of the size of that timeline, each picture read by the clip of
/// that timeline whose layer it is (its tier and its RAW settings are of that clip); it is
/// graded with this one ([`Grading::grade`]) and composed before it (`Source::Scene`).
#[allow(
    dead_code,
    reason = "kept with its signature for whoever draws without being told what each layer \
              shows; the paths of this engine call `scene_of_told`"
)]
pub(crate) fn scene_of(
    project: &Project,
    timeline: &clavilux_model::Timeline,
    layers: Vec<resolve::Layer>,
    sources: &Sources,
) -> Result<(Scene, Vec<String>), String> {
    scene_of_with(project, timeline, layers, sources, &|_| None)
}

/// What a layer of a composition kept in the render cache shows, where it is drawn from the
/// cache ([`crate::play::cache::Exporting::drawn`]).
type Cached<'a> = dyn Fn(&resolve::Layer) -> Option<Arc<clavilux_compose::Ready>> + 'a;

/// The scene of `layers`, as [`scene_of`] makes it, each layer that comes out of a composition
/// drawn from what `cached` gives of it, where it gives one: of that layer, nothing is read.
/// What [`scene_of_told`] tells beside, it leaves out.
#[allow(
    dead_code,
    reason = "kept with its signature (video spec §10.1); the paths of this engine call \
              `scene_of_told`"
)]
pub(crate) fn scene_of_with(
    project: &Project,
    timeline: &clavilux_model::Timeline,
    layers: Vec<resolve::Layer>,
    sources: &Sources,
    cached: &Cached<'_>,
) -> Result<(Scene, Vec<String>), String> {
    scene_of_told(project, timeline, layers, sources, cached).map(|told| (told.scene, told.clips))
}

/// A frame drawn of a timeline, and what is told of it (video spec §10.1, §11.5): its scene,
/// not yet graded; the clip of each of its layers (or the transition, for the colour of a dip);
/// the media and the source frame that each layer shows, of the nearer picture where it shows
/// two (none of a title, a colour or a picture made of another timeline); the stabilize matrix
/// of each layer, where its stabilizer moves its picture; and whether a picture of it was a
/// stand-in for what a model makes ([`draw::Drawn::stand_in`]): the frame is then provisional,
/// never written to the render cache, and an export never takes it.
pub(crate) struct Told {
    pub scene: Scene,
    pub clips: Vec<String>,
    pub sources: Vec<Option<(clavilux_model::Id, i64)>>,
    pub stabilize: Vec<Option<clavilux_model::stabilize::Matrix>>,
    pub provisional: bool,
}

impl Told {
    /// Grade the layers of its scene, and its timeline, at `frame` by `grading`, each layer
    /// given the planes of its nodes at the source frame that it shows, of the media of
    /// `project` (`Grading::grade_layers`, video spec §11.5). Whether a plane was pending: the
    /// frame is then provisional too.
    pub(crate) fn grade(&mut self, project: &Project, grading: &Grading, frame: i64) -> bool {
        let layers: Vec<GradedLayer<'_>> = self
            .clips
            .iter()
            .zip(&self.sources)
            .zip(&self.stabilize)
            .map(|((clip, shown), stabilize)| GradedLayer {
                clip: clip.as_str(),
                media: shown
                    .as_ref()
                    .and_then(|(media, at)| media_named(project, media).map(|media| (media, *at))),
                stabilize: *stabilize,
            })
            .collect();
        grading.grade_layers(&mut self.scene, &layers, frame)
    }

    /// Keep the layers of the clips that `keep` says, and those alone, each with what is told
    /// of it.
    pub(crate) fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        let kept: Vec<bool> = self.clips.iter().map(|clip| keep(clip)).collect();
        kept_of(&mut self.scene.layers, &kept);
        kept_of(&mut self.clips, &kept);
        kept_of(&mut self.sources, &kept);
        kept_of(&mut self.stabilize, &kept);
    }
}

/// `items` with those alone kept whose places `kept` says.
fn kept_of<T>(items: &mut Vec<T>, kept: &[bool]) {
    let mut at = kept.iter();
    items.retain(|_| at.next().copied().unwrap_or(false));
}

/// The media of id `media` of `project`: the first of its id.
fn media_named<'p>(project: &'p Project, media: &str) -> Option<&'p clavilux_model::Media> {
    project
        .media
        .iter()
        .find(|item| item.id == media)
        .map(|item| &**item)
}

/// The clip of id `clip` of the tracks of picture of `timeline`: the first in their order.
pub(crate) fn clip_in<'t>(
    timeline: &'t clavilux_model::Timeline,
    clip: &str,
) -> Option<&'t clavilux_model::Clip> {
    timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .flat_map(|track| &track.clips)
        .find(|each| each.id == clip)
        .map(|each| &**each)
}

/// The media and the source frame that `layer` shows, of the nearer picture where it shows two
/// (the second from halfway on), as its places in its media say: of a layer drawn from the
/// render cache, whose pictures are not read.
pub(crate) fn shown_by(
    project: &Project,
    layer: &resolve::Layer,
) -> Option<(clavilux_model::Id, i64)> {
    let resolve::Content::Media { media, tick } = &layer.content else {
        return None;
    };
    let found = media_named(project, media)?;
    let video = found.facts.video.as_ref()?;
    let tick = match layer.blend {
        Some(blend) if blend.weight >= 0.5 => blend.tick,
        _ => *tick,
    };
    let frame = clavilux_model::span::media_frame(tick, video.rate, found.facts.duration);
    Some((media.clone(), frame))
}

/// The scene of `layers`, as [`scene_of_with`] makes it, and what is told of it ([`Told`]):
/// each layer of media drawn through the seam of the pictures that models make
/// ([`draw::source`]), by the hooks and for whom the readers of `sources` were given them; a
/// layer of a Smooth Cut with the other side's picture read by its own clip.
#[allow(
    clippy::too_many_lines,
    reason = "one match over the kinds of a layer, each kind a few lines"
)]
pub(crate) fn scene_of_told(
    project: &Project,
    timeline: &clavilux_model::Timeline,
    layers: Vec<resolve::Layer>,
    sources: &Sources,
    cached: &Cached<'_>,
) -> Result<Told, String> {
    let (hooks, wanted) = sources.video();
    let mut told = Told {
        scene: Scene {
            width: timeline.width,
            height: timeline.height,
            ..Scene::default()
        },
        clips: Vec::new(),
        sources: Vec::new(),
        stabilize: Vec::new(),
        provisional: false,
    };
    for layer in layers {
        told.scene
            .dissolve_after(told.clips.last(), layer.dissolve.clone());
        told.clips.push(layer.clip.clone());
        told.stabilize.push(layer.stabilize);
        if let Some(made) = cached(&layer) {
            told.sources.push(shown_by(project, &layer));
            told.scene.layers.push(SceneLayer {
                source: Source::Ready(made),
                transform: layer.transform.into(),
                opacity: layer.opacity,
                color: LayerColor::default(),
                crop: layer.crop.into(),
                composite: layer.composite,
            });
            continue;
        }
        let (source, color, shown) = match layer.content {
            resolve::Content::Color { rgba } => (Source::color(rgba), LayerColor::default(), None),
            resolve::Content::Title { text, style } => (
                Source::Title(Text { text, style }),
                LayerColor::default(),
                None,
            ),
            resolve::Content::Media { media, tick } => {
                let media = media_named(project, &media).ok_or("export media is missing")?;
                let asked = (&*layer.clip, layer.blend, layer.morph.as_ref());
                let (drawn, shown) = media_layer(
                    project,
                    timeline,
                    (media, tick),
                    asked,
                    (sources, hooks, wanted),
                )?;
                told.provisional |= drawn.stand_in;
                (drawn.source, drawn.color, shown)
            }
            resolve::Content::Nested(nested) => {
                let resolve::Nested {
                    timeline: other,
                    frame,
                    layers,
                    ..
                } = *nested;
                let inside = project
                    .timelines
                    .iter()
                    .find(|each| each.id == other)
                    .ok_or("export timeline is missing")?;
                let within = scene_of_told(project, inside, layers, sources, &|_| None)?;
                told.provisional |= within.provisional;
                let inner = Inner {
                    scene: within.scene,
                    clips: within.clips,
                    sources: within.sources,
                    stabilize: within.stabilize,
                    frame,
                };
                (Source::Scene(Box::new(inner)), LayerColor::default(), None)
            }
        };
        told.sources.push(shown);
        // A clip that has a composition shows what comes out of it, made of its source; the
        // planes of its nodes of models are of the source at the frame that the layer shows
        // (video spec §14.5), and one that is pending makes the frame provisional.
        let source = match layer.fusion {
            Some(composition) => {
                let shown = told.sources.last().and_then(Option::as_ref);
                let at = shown.map_or(0, |(_, at)| *at);
                let clip = &layer.clip;
                let (source, pending) = composed(
                    project,
                    timeline,
                    clip,
                    source,
                    composition,
                    at,
                    hooks,
                    wanted,
                );
                told.provisional |= pending;
                source
            }
            None => source,
        };
        told.scene.layers.push(SceneLayer {
            source,
            transform: layer.transform.into(),
            opacity: layer.opacity,
            color,
            crop: layer.crop.into(),
            composite: layer.composite,
        });
    }
    Ok(told)
}

/// The picture of a layer of `media`, at its place `tick`, of the clip `clip` of `timeline`,
/// read by `sources` and drawn through the seam of the pictures that models make by `hooks`
/// for `wanted` ([`draw::source`]): with the second picture of a clip that shows two (Frame
/// Blend, Optical Flow, Speed Warp), at `blend`, read after the first by the same decoder,
/// which goes on from it; or, of a layer of a Smooth Cut, the other side's picture that `morph`
/// names, read by its own clip. A picture after the first that cannot be read, as where the
/// media says that it lasts longer than its picture does, is not mixed in: the first is shown
/// alone, as Nearest shows it. With it, the media and the source frame that the layer shows.
///
/// # Errors
/// A picture cannot be read, or the pool of decoders is busy.
fn picture_sources(
    project: &Project,
    timeline: &clavilux_model::Timeline,
    track: &clavilux_model::Track,
    range: Range<i64>,
    sources: &mut std::collections::BTreeMap<String, String>,
) {
    use clavilux_model::project::Source;
    if !track.enabled || track.kind != TrackKind::Video {
        return;
    }
    for clip in &track.clips {
        let start = range.start.max(clip.start);
        let end = range.end.min(clip.end());
        if !clip.enabled || start >= end {
            continue;
        }
        match &clip.source {
            Source::Media { media, .. } => {
                sources
                    .entry(media.clone())
                    .or_insert_with(|| clip.id.clone());
            }
            Source::Nested {
                timeline: inner,
                track: name,
                source_in,
            } => {
                let Some(child) = project.timelines.iter().find(|t| t.id == *inner) else {
                    continue;
                };
                let Some(lane) = child.tracks.iter().find(|t| t.id == *name) else {
                    continue;
                };
                let reading = clavilux_model::span::Reading::of(clip);
                let frame = |at| {
                    let tick = reading.tick(at - clip.start, timeline.rate, source_in.scale);
                    let units = i128::from(source_in.scale) * i128::from(child.rate.den);
                    i64::try_from((i128::from(tick) * i128::from(child.rate.num)).div_euclid(units))
                        .unwrap_or(i64::MAX)
                };
                let (a, b) = (frame(start), frame(end - 1));
                picture_sources(
                    project,
                    child,
                    lane,
                    a.min(b)..a.max(b).saturating_add(1),
                    sources,
                );
            }
            Source::Title { .. } | Source::Color { .. } => {}
        }
    }
}

fn media_layer(
    project: &Project,
    timeline: &clavilux_model::Timeline,
    (media, tick): (&clavilux_model::Media, i64),
    (clip, blend, morph): (&str, Option<resolve::Blend>, Option<&resolve::Morph>),
    (sources, hooks, wanted): (&Sources, &Hooks, Wanted),
) -> Result<(draw::Drawn, Option<(clavilux_model::Id, i64)>), String> {
    let busy = "the export decoder pool is busy";
    let read = sources
        .picture_of(Some(project), media, clip, tick, false, false, None)
        .map_err(|error| {
            format!(
                "clip {clip} ({}): {}",
                media.path,
                crate::raw_state::named(clip, media, &error)
            )
        })?
        .ok_or(busy)?;
    let second = match blend {
        Some(blend) => {
            match sources.picture_of(Some(project), media, clip, blend.tick, false, false, None) {
                Ok(Some(second)) => Some((second, blend)),
                Ok(None) => return Err(busy.into()),
                Err(_) => None,
            }
        }
        None => None,
    };
    let partner = match morph {
        Some(morph) => {
            let its = media_named(project, &morph.media).ok_or("export media is missing")?;
            let read_by = &morph.clip;
            match sources.picture_of(Some(project), its, read_by, morph.tick, false, false, None) {
                Ok(Some(partner)) => Some((partner, morph)),
                Ok(None) => return Err(busy.into()),
                Err(_) => None,
            }
        }
        None => None,
    };
    let shown = match &second {
        Some((second, blend)) if blend.weight >= 0.5 => second.provenance.decoded_frame,
        _ => read.provenance.decoded_frame,
    };
    let second = second.as_ref().map(|(second, blend)| (second, *blend));
    let partner = partner.as_ref().map(|(partner, morph)| (partner, *morph));
    let drawn = if let Some(found) = clip_in(timeline, clip) {
        draw::source(hooks, project, found, media, &read, second, partner, wanted)
    } else {
        // A layer of no clip of the timeline, drawn as it always was.
        let second = second.map(|(second, blend)| Second::of(&read, second.clone(), blend));
        draw::Drawn {
            color: layer_color(&read.picture),
            source: picture_source(Arc::clone(&read.picture), second, read.rotation),
            stand_in: false,
        }
    };
    Ok((drawn, Some((media.id.clone(), shown))))
}

/// What the picture of `read` is read from, as the flows between two pictures know it: its
/// media, the identity of the file, and its original or which proxy.
pub(crate) fn file_of(read: &Read) -> String {
    let of = &read.provenance;
    format!(
        "{} {} {:?} {}",
        of.media, of.identity.digest, of.source, of.proxy_version
    )
}

/// Whether a node of a composition whose kind the compositor does not draw was told of: it is
/// told once, the first time one is met.
static UNKNOWN_NODE_TOLD: AtomicBool = AtomicBool::new(false);

/// What the layer of clip `clip` of `timeline` shows where the clip has a composition, for the
/// preview and the export alike: what comes out of `composition`, the composition as it is at
/// the frame, made of `source`, what the clip shows without it; and whether a plane of one of its
/// nodes of models was pending, which makes the frame provisional as a stand-in does (video spec
/// §14.5). The pictures of the composition are of the size of the source of the clip
/// ([`fusion::size_of`]); of a clip that is not on the timeline, of the size of the timeline.
///
/// The planes of its nodes of models (a Magic Mask, a Depth Map, a Relight, an Object Removal)
/// are asked of the planes of video AI through `hooks`, as `wanted` wants them, as those of the
/// nodes of a grade are (video spec §11.4), with `fusion`: of the clip's source at `frame`, the
/// source frame that the layer shows, and never moved by its stabilizer, which is done to what
/// comes out of the composition. A node whose plane is off or pending hands its input on. The
/// matte of a Magic Mask goes through the Erode/Dilate and the Blur of its Matte tab here, on the
/// processor, and is kept in memory by an id of its own (`compose::fusion::refined_matte`). A
/// clip cut from no media asks none.
///
/// A node whose kind the compositor does not draw hands on the picture of its first input: the
/// first such node met is logged, once. Every kind that the model has now is drawn, the masks
/// and the nodes of models among them.
#[allow(
    clippy::too_many_arguments,
    reason = "the layer as the other paths give it, the source frame that it shows, and the \
              hooks of models with what is wanted of them"
)]
pub(crate) fn composed(
    project: &Project,
    timeline: &clavilux_model::Timeline,
    clip: &str,
    source: Source,
    composition: Fused,
    frame: i64,
    hooks: &crate::video_ai::Hooks,
    wanted: crate::video_ai::draw::Wanted,
) -> (Source, bool) {
    let found = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|found| found.id == clip);
    let size = found.map_or((timeline.width, timeline.height), |found| {
        fusion::size_of(found, project, timeline)
    });
    let (planes, pending) = match found {
        Some(found) => {
            composition_planes(project, timeline, found, &composition, frame, hooks, wanted)
        }
        None => (Planes::new(), false),
    };
    let fused = Fusion {
        source,
        composition,
        size,
        planes,
    };
    let unknown = fused.unknown();
    if !unknown.is_empty() && !UNKNOWN_NODE_TOLD.swap(true, Ordering::Relaxed) {
        crate::log::log(
            "fusion_node_not_drawn",
            &json!({"timeline": timeline.id, "clip": clip, "nodes": unknown}),
        );
    }
    (Source::Fused(Box::new(fused)), pending)
}

/// The planes of a composition at a frame, by the keys of `compose::Fusion::planes`.
type Planes = std::collections::BTreeMap<String, Arc<clavilux_compose::plane::Plane>>;

/// The planes of the nodes of models of `composition`, of the clip `clip` of `timeline` at its
/// source frame `frame`, as `hooks` give them for `wanted` (`video_ai::planes::plane`, with
/// `fusion`), each by the key that its node reads it by
/// (`clavilux_compose::fusion::planes_of`); and whether one was pending. None of a clip cut from
/// no media, whose nodes have no plane.
fn composition_planes(
    project: &Project,
    timeline: &clavilux_model::Timeline,
    clip: &clavilux_model::Clip,
    composition: &Fused,
    frame: i64,
    hooks: &crate::video_ai::Hooks,
    wanted: crate::video_ai::draw::Wanted,
) -> (Planes, bool) {
    use crate::video_ai::draw::Found;
    let mut planes = Planes::new();
    let mut pending = false;
    let media = clip.media().and_then(|id| {
        project
            .media
            .iter()
            .find(|media| media.id == *id)
            .map(|media| &**media)
    });
    let Some(media) = media else {
        return (planes, pending);
    };
    for node in &composition.nodes {
        for (kind, key) in clavilux_compose::fusion::planes_of(&node.kind, &node.id) {
            let ask = crate::video_ai::planes::PlaneAsk {
                project,
                timeline: &timeline.id,
                clip,
                node: &node.id,
                fusion: true,
                media,
                frame,
                stabilize: None,
                kind,
                wanted,
            };
            match crate::video_ai::planes::plane(hooks, &ask) {
                Found::Ready(plane) => {
                    planes.insert(key, matted(plane, &node.kind));
                }
                Found::Pending => pending = true,
                Found::Off => pending |= crate::video_ai::planes::watch_off(&ask),
            }
        }
    }
    (planes, pending)
}

/// The plane `plane` of a node of `kind` as its pass reads it: a Magic Mask's matte through the
/// Erode/Dilate and the Blur of its Matte tab (`clavilux_compose::fusion::refined_matte`), kept
/// in memory by its own id with the planes of video AI, so that a frame drawn again does not make
/// it again; any other as it is.
fn matted(
    plane: Arc<clavilux_compose::plane::Plane>,
    kind: &fusion::FusedKind,
) -> Arc<clavilux_compose::plane::Plane> {
    let fusion::FusedKind::MagicMask { settings, .. } = kind else {
        return plane;
    };
    let Some(id) = clavilux_compose::fusion::matte_id(plane.id, settings) else {
        return plane;
    };
    if let Some(kept) = crate::video_ai::planes::kept(id) {
        return kept;
    }
    let Some(refined) = clavilux_compose::fusion::refined_matte(&plane, settings) else {
        return plane;
    };
    let refined = Arc::new(refined);
    crate::video_ai::planes::keep(&refined);
    refined
}

/// The second picture of a layer of a clip that shows two of its media (Frame Blend, Optical
/// Flow) at a frame that lies between them: the picture, how much of it is shown, and, of
/// Optical Flow, what the two are known by, by which the flows between them are kept.
pub(crate) struct Second {
    pub(crate) picture: Arc<NativePicture>,
    pub(crate) weight: f32,
    pub(crate) flow: Option<Pair>,
}

impl Second {
    /// The picture `second` of a layer whose first picture is `first`, shown as `blend` says.
    /// The two are known, for the flows between them, by the file that each is read from (its
    /// media, the file of that, and its original or which proxy) and the frame of each there:
    /// what the reads decoded, so that flows found of a picture that stood in for another are
    /// not taken for those of the other.
    pub(crate) fn of(first: &Read, second: Read, blend: resolve::Blend) -> Second {
        let flow = blend.flow.then(|| Pair {
            media: format!("{} / {}", file_of(first), file_of(&second)),
            first: first.provenance.decoded_frame,
            second: second.provenance.decoded_frame,
        });
        Second {
            picture: second.picture,
            weight: blend.weight,
            flow,
        }
    }
}

/// What a layer of media shows, for the preview and the export alike: its picture, turned
/// `rotation` degrees; or, of a clip that shows two pictures of its media (Frame Blend,
/// Optical Flow) at a frame that lies between them, that picture and the `second` one, by the
/// weight beside it, moved along the flows between them where the second says what they are
/// known by. Two pictures that are not laid out alike are not mixed, and the first is shown
/// alone: a proxy that fails on the way is read on from its original, which is of another size.
pub(crate) fn picture_source(
    first: Arc<NativePicture>,
    second: Option<Second>,
    rotation: i16,
) -> Source {
    use clavilux_compose::yuv::Layout;
    match second {
        Some(second) if Layout::of(&second.picture) == Layout::of(&first) => Source::Between {
            first,
            second: second.picture,
            weight: second.weight,
            rotation,
            flow: second.flow,
        },
        _ => Source::Picture(first, rotation),
    }
}

/// The colour of a layer of a picture, for the preview and the export alike: how its codes are
/// made R'G'B', and its input transform (none yet). Its grade is that of its clip, which
/// [`Grading::grade`] puts in.
///
/// The matrix and the range are those that the picture says ([`YuvCoding::of_native`]): the
/// readers give pictures that keep the codes of their file, decoded on the card or on the
/// processor alike, whose matrix is the one that the frame says, or that players take where it
/// says none (BT.601 for SD, BT.709 else), and whose range is full where the frame says so; a
/// picture stored as R'G'B' (a still) is made Y'CbCr of BT.709 of limited range as it is read,
/// and says so. A picture of 4:2:2 or 4:4:4 keeps its chroma.
pub(crate) fn layer_color(picture: &NativePicture) -> LayerColor {
    LayerColor {
        coding: YuvCoding::of_native(picture),
        ..LayerColor::default()
    }
}

/// A layer that shows a picture by itself, as the source monitor shows it: fitted to the canvas,
/// unmoved, opaque, decoded as [`layer_color`] says, as a picture of a clip of a timeline is.
pub(crate) fn picture_layer(picture: Arc<NativePicture>, rotation: i16) -> SceneLayer {
    SceneLayer {
        color: layer_color(&picture),
        source: Source::Picture(picture, rotation),
        transform: Transform::NONE,
        opacity: 1.0,
        crop: clavilux_compose::Crop::NONE,
        composite: clavilux_compose::Composite::Normal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_media::{self, Sample};

    #[test]
    fn a_clip_alone_is_its_own_layers_on_a_track_that_is_off_too_and_no_other() {
        let mut project = Project::sample();
        let timeline = &mut project.timelines[0];
        // A second track of picture over the first, its clip seen at the same frames.
        let mut over = timeline.tracks[0].clone();
        over.id = "V2".into();
        over.clips[0].id = "c9".into();
        timeline.tracks.insert(1, over);
        let timeline = project.timelines[0].clone();
        let ids = |layers: Vec<resolve::Layer>| -> Vec<String> {
            layers.into_iter().map(|layer| layer.clip).collect()
        };
        assert_eq!(ids(clip_layers(&project, &timeline, "c1", 5)), ["c1"]);
        assert_eq!(ids(clip_layers(&project, &timeline, "c9", 5)), ["c9"]);
        // V1 off: the whole frame leaves c1 out, its thumbnail does not.
        project.timelines[0].tracks[0].enabled = false;
        let timeline = project.timelines[0].clone();
        assert_eq!(ids(resolve::video_at(&timeline, &project, 5)), ["c9"]);
        assert_eq!(ids(clip_layers(&project, &timeline, "c1", 5)), ["c1"]);
        // Not seen at the frame, not a clip of picture, or not there: nothing.
        assert_eq!(
            ids(clip_layers(&project, &timeline, "c1", 100)),
            Vec::<String>::new()
        );
        assert_eq!(
            ids(clip_layers(&project, &timeline, "c2", 5)),
            Vec::<String>::new()
        );
        assert_eq!(
            ids(clip_layers(&project, &timeline, "c404", 5)),
            Vec::<String>::new()
        );
        // A clip that is off is not seen.
        project.timelines[0].tracks[0].clips[0].enabled = false;
        let timeline = project.timelines[0].clone();
        assert_eq!(
            ids(clip_layers(&project, &timeline, "c1", 5)),
            Vec::<String>::new()
        );
    }

    pub(super) fn worker(dir: &Path) -> Worker {
        let mut project = Project::sample();
        project.timelines[0].width = 64;
        project.timelines[0].height = 36;
        let request = Request {
            timeline: project.timelines[0].id.clone(),
            path: dir.join("film.mp4"),
            codec: Some(VideoCodec::H264),
            quality: Some(VideoQuality::Medium),
            video: None,
            audio: None,
            range: None,
            subtitle_tracks: vec![],
            replace: false,
            revision: None,
            ..Request::default()
        };
        Worker {
            plan: Plan::new(project, request, dir).unwrap(),
            graphics: Graphics::new(),
            luts: LutPlaces::with_library(dir, vec![]),
            missing: Vec::new(),
            flow_error: None,
            missing_fonts: Vec::new(),
            notify: Arc::new(|_| {}),
            cancel: Arc::new(AtomicBool::new(false)),
            job: "test".into(),
            frame: 0,
            since: Instant::now(),
            told: None,
            encoder: None,
            message: None,
            fallback: false,
            films: Films::default(),
            restored: 0,
            normalization: None,
            measuring: None,
            cache: crate::play::cache::Exporting::default(),
            video: crate::video_ai::Hooks::default(),
            lose_at: None,
        }
    }

    #[test]
    fn yielding_needs_explicit_confirmation_while_an_export_is_in_flight() {
        let dir = tempfile::tempdir().unwrap();
        let renders = Renders::new(
            dir.path(),
            Graphics::new(),
            LutPlaces::with_library(dir.path(), vec![]),
            Arc::new(|_| {}),
        );
        let waiting = renders
            .launch("waiting-export", |_, _| Ok(Box::new(|_| {})))
            .unwrap();
        assert!(!renders.yield_if_idle(false));
        assert!(renders.yield_if_idle(true));
        waiting.start();
        renders.stop();
    }

    #[test]
    fn an_export_asked_for_while_the_engine_stops_is_refused_with_a_reason() {
        let dir = tempfile::tempdir().unwrap();
        let renders = Renders::new(
            dir.path(),
            Graphics::new(),
            LutPlaces::with_library(dir.path(), vec![]),
            Arc::new(|_| {}),
        );
        renders.stop();
        let project = Project::sample();
        let request = Request {
            timeline: project.timelines[0].id.clone(),
            path: dir.path().join("film.mov"),
            codec: Some(VideoCodec::Prores),
            quality: Some(VideoQuality::Medium),
            video: None,
            audio: None,
            range: None,
            subtitle_tracks: vec![],
            replace: false,
            revision: None,
            ..Request::default()
        };
        let Err(error) = renders.prepare(project, request) else {
            panic!("an export started while the engine stops");
        };
        assert_eq!(error.code, rpc::REFUSED);
        assert_eq!(error.data, Some(json!({"reason":"stopping"})));
    }

    #[test]
    fn an_export_goes_on_from_the_frame_it_was_at_with_a_new_card_when_the_card_is_lost() {
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::sample();
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = (64, 36);
        timeline
            .tracks
            .retain(|track| track.kind == TrackKind::Video);
        let picture = &mut timeline.tracks[0].clips[0];
        picture.source = clavilux_model::Source::Color {
            color: clavilux_model::Rgba([255, 0, 0, 255]),
        };
        picture.length = 12;
        let request = Request {
            timeline: timeline.id.clone(),
            path: dir.path().join("film.mov"),
            codec: Some(VideoCodec::Prores),
            quality: Some(VideoQuality::Medium),
            video: None,
            audio: None,
            range: None,
            subtitle_tracks: vec![],
            replace: false,
            revision: None,
            ..Request::default()
        };
        let mut worker = worker(dir.path());
        worker.plan = Plan::new(project, request, dir.path()).unwrap();
        worker.lose_at = Some(5);
        worker.run().unwrap();
        assert_eq!(worker.restored, 1);
        assert_eq!(worker.frame, 12);
        assert!(worker.message.unwrap().contains("made again 1 time(s)"));
        let mut decoder =
            clavilux_media::VideoDecoder::open(&worker.plan.path, Hardware::Off).unwrap();
        for frame in 0..12 {
            let raw = decoder.decoded_at(frame).unwrap();
            let rgba = clavilux_media::Converter::new()
                .rgba_scaled(&raw, 64, 36)
                .unwrap();
            let pixel = rgba.data.as_chunks::<4>().0[64 * 18 + 32];
            assert!(pixel[0] > 240 && pixel[1] < 12, "frame {frame}: {pixel:?}");
        }
        assert!(decoder.frame_at(12).is_err());
    }

    /// A grade of one corrector, set by `set`.
    fn corrector(set: impl FnOnce(&mut clavilux_model::Corrector)) -> clavilux_model::Grade {
        use clavilux_model::{Kind, Link, Node, NodeKind};
        let mut node = Node::new("n1", Kind::Corrector);
        let NodeKind::Corrector(settings) = &mut node.kind else {
            unreachable!("a corrector")
        };
        set(settings);
        clavilux_model::Grade {
            nodes: vec![node],
            links: vec![Link::rgb("source", "n1"), Link::rgb("n1", "output")],
        }
    }

    #[test]
    fn an_export_is_graded_as_the_monitor_grades_it() {
        use clavilux_compose::grade::{evaluate, GradeOptions};
        use clavilux_model::{Group, Interp, Key, Param};
        const ORANGE: [u8; 4] = [200, 110, 40, 255];
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::sample();
        let keyed = Param::Keys(vec![
            Key {
                frame: 0,
                value: 1.0,
                interp: Interp::Linear,
            },
            Key {
                frame: 8,
                value: 0.25,
                interp: Interp::Linear,
            },
        ]);
        let own = corrector(|settings| {
            let gain = &mut settings.primaries.gain;
            (gain.r, gain.g, gain.b) = (keyed.clone(), keyed.clone(), keyed);
        });
        let post = corrector(|settings| settings.primaries.saturation = Param::Fixed(0.0));
        let over = corrector(|settings| settings.primaries.gain.y = Param::Fixed(0.8));
        project.groups = vec![Group {
            post: post.clone(),
            ..Group::new("k1", "Look")
        }];
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = (64, 36);
        timeline.grade = over.clone();
        timeline
            .tracks
            .retain(|track| track.kind == TrackKind::Video);
        let clip = &mut timeline.tracks[0].clips[0];
        clip.source = clavilux_model::Source::Color {
            color: clavilux_model::Rgba(ORANGE),
        };
        (clip.start, clip.length) = (2, 10);
        clip.grade = own.clone();
        clip.group = Some("k1".into());
        let request = Request {
            timeline: timeline.id.clone(),
            path: dir.path().join("graded.mov"),
            codec: Some(VideoCodec::Prores),
            quality: Some(VideoQuality::High),
            video: None,
            audio: None,
            range: Some(FrameRange { from: 2, to: 12 }),
            subtitle_tracks: vec![],
            replace: false,
            revision: None,
            ..Request::default()
        };
        let mut worker = worker(dir.path());
        worker.plan = Plan::new(project, request, dir.path()).unwrap();
        worker.run().unwrap();
        assert_eq!(worker.missing, []);
        let mut decoder =
            clavilux_media::VideoDecoder::open(&worker.plan.path, Hardware::Off).unwrap();
        for frame in 0..10_u8 {
            let raw = decoder.decoded_at(i64::from(frame)).unwrap();
            let rgba = clavilux_media::Converter::new()
                .rgba_scaled(&raw, 64, 36)
                .unwrap();
            let got = rgba.data.as_chunks::<4>().0[64 * 18 + 32];
            let at = f64::from(frame);
            let mut rgb = [0, 1, 2].map(|i| f32::from(ORANGE[i]) / 255.0);
            for (grade, frame) in [(&own, at), (&post, at), (&over, at + 2.0)] {
                rgb = evaluate(grade, frame, &GradeOptions::default(), rgb);
            }
            for i in 0..3 {
                let wanted = rgb[i] * 255.0;
                assert!(
                    (f32::from(got[i]) - wanted).abs() <= 2.5,
                    "frame {frame}: {got:?}, and {rgb:?} was wanted"
                );
            }
        }
    }

    /// The frames of an export of `project`, of timeline t1 from frame 0 to `frames`, as R, G, B
    /// and A of 8 bits, each `width` × `height`.
    fn exported(project: &Project, frames: i64, width: u32, height: u32) -> Vec<Vec<u8>> {
        let dir = tempfile::tempdir().unwrap();
        let request = Request {
            timeline: "t1".into(),
            path: dir.path().join("graded.mov"),
            codec: Some(VideoCodec::Prores),
            quality: Some(VideoQuality::High),
            video: None,
            audio: None,
            range: Some(FrameRange {
                from: 0,
                to: frames,
            }),
            subtitle_tracks: vec![],
            replace: false,
            revision: None,
            ..Request::default()
        };
        let mut worker = worker(dir.path());
        worker.plan = Plan::new(project.clone(), request, dir.path()).unwrap();
        worker.run().unwrap();
        let mut decoder =
            clavilux_media::VideoDecoder::open(&worker.plan.path, Hardware::Off).unwrap();
        (0..frames)
            .map(|frame| {
                let raw = decoder.decoded_at(frame).unwrap();
                clavilux_media::Converter::new()
                    .rgba_scaled(&raw, width, height)
                    .unwrap()
                    .data
            })
            .collect()
    }

    #[test]
    fn an_export_grades_a_clip_of_media_at_the_frame_of_the_picture_it_shows() {
        use clavilux_compose::grade::{evaluate, GradeOptions};
        use clavilux_model::keyframes::KeyClock;
        use clavilux_model::{Clip, Interp, Key, Param, Speed, Time};
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let Some(made) = test_media::media(Sample::Fhd) else {
            return;
        };
        let facts = clavilux_media::probe(&made.path).unwrap();
        let (width, height) = (1920, 1080);
        let mut project = Project::sample();
        project.media[0].path = made.path.to_string_lossy().into_owned();
        project.media[0].facts = facts.clone();
        let keyed = Param::Keys(vec![
            Key {
                frame: 20,
                value: 1.0,
                interp: Interp::Linear,
            },
            Key {
                frame: 60,
                value: 0.2,
                interp: Interp::Linear,
            },
        ]);
        let fading = corrector(|settings| {
            let gain = &mut settings.primaries.gain;
            (gain.r, gain.g, gain.b) = (keyed.clone(), keyed.clone(), keyed);
        });
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = (width, height);
        timeline
            .tracks
            .retain(|track| track.kind == TrackKind::Video);
        // The numbered media from its frame 10, twice as fast and backward: the export's frame
        // k shows picture 10 + 2·(19 − k).
        let rate = facts.video.as_ref().unwrap().rate;
        let from = Time {
            ticks: rate.ticks_of(10, facts.duration.scale),
            scale: facts.duration.scale,
        };
        let mut clip = Clip::of_media("c1", "m1", from, 0, 20);
        clip.speed = Speed { num: 2, den: 1 };
        clip.reverse = true;
        timeline.tracks[0].clips = clavilux_model::shared::shared(vec![clip.clone()]);
        let ungraded = exported(&project, 20, width, height);
        project.timelines[0].tracks[0].clips[0].grade = fading.clone();
        let graded = exported(&project, 20, width, height);
        let clock = KeyClock::of(&clip, &project, project.timelines[0].rate);
        let at = |rgba: &[u8], x: u32, y: u32| rgba.as_chunks::<4>().0[(y * width + x) as usize];
        for frame in 0..20 {
            let (before, after) = (&ungraded[frame], &graded[frame]);
            let frame = i64::try_from(frame).unwrap();
            // The number of the picture shown, from its three blocks, as luma 16 + 14·d.
            let number = (0..3_u32).rev().fold(0, |number, block| {
                let [r, ..] = at(before, 64 * block + 32, 32);
                #[allow(clippy::cast_possible_truncation)]
                let digit = (f64::from(r) * 219.0 / 255.0 / 14.0).round() as i64;
                number * 16 + digit
            });
            assert_eq!(number, 10 + 2 * (19 - frame), "frame {frame}");
            assert_eq!(clock.at(frame), number);
            let mut checked = 0;
            let places =
                (1..12).flat_map(|y| (1..16).map(move |x| (x * width / 16, y * height / 12)));
            for (x, y) in places {
                // Means of a patch, as each frame was coded on its own, its colour at half the
                // resolution across.
                let mean = |rgba: &[u8]| {
                    let mut sum = [0.0_f32; 3];
                    for dy in 0..16 {
                        for dx in 0..16 {
                            let pixel = at(rgba, x - 8 + dx, y - 8 + dy);
                            for i in 0..3 {
                                sum[i] += f32::from(pixel[i]) / 256.0;
                            }
                        }
                    }
                    sum
                };
                let (from, got) = (mean(before), mean(after));
                // Away from the edges of the codes, where coding the colour again clips it.
                if from.iter().any(|&c| !(30.0..=225.0).contains(&c)) {
                    continue;
                }
                checked += 1;
                let rgb = from.map(|c| c / 255.0);
                #[allow(clippy::cast_precision_loss)]
                let wanted = evaluate(&fading, number as f64, &GradeOptions::default(), rgb);
                for i in 0..3 {
                    assert!(
                        (got[i] - wanted[i] * 255.0).abs() <= 2.5,
                        "frame {frame} (picture {number}) at {x}, {y}: {got:?} from {from:?}, \
                         and {wanted:?} was wanted"
                    );
                }
            }
            assert!(checked >= 3, "frame {frame}");
        }
    }

    /// A clip with speed points is exported along them: each frame of the export shows the
    /// picture of the media that the course of the clip gives there, forward, held through a
    /// freeze, and backward, as the timeline monitor shows it.
    #[test]
    fn an_export_shows_the_pictures_along_the_speed_points_of_a_clip() {
        use clavilux_model::keyframes::KeyClock;
        use clavilux_model::retime::{Retime, SignedSpeed, SpeedPoint};
        use clavilux_model::{span, Clip, Time};
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let Some(made) = test_media::media(Sample::Fhd) else {
            return;
        };
        let facts = clavilux_media::probe(&made.path).unwrap();
        let (width, height) = (1920, 1080);
        let mut project = Project::sample();
        project.media[0].path = made.path.to_string_lossy().into_owned();
        project.media[0].facts = facts.clone();
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = (width, height);
        timeline
            .tracks
            .retain(|track| track.kind == TrackKind::Video);
        // The numbered media: 8 frames forward, a picture held for 6, and 10 frames backward
        // at twice the speed, which end 12 pictures below where the clip started. The clip
        // begins in its media at the lowest of them, picture 10, so its first frame shows
        // picture 22, the freeze picture 30, and its last frame picture 10.
        let rate = facts.video.as_ref().unwrap().rate;
        let from = Time {
            ticks: rate.ticks_of(10, facts.duration.scale),
            scale: facts.duration.scale,
        };
        let mut clip = Clip::of_media("c1", "m1", from, 0, 24);
        clip.set_mapping(Some(Retime {
            points: [(0, 1), (8, 0), (14, -2)]
                .into_iter()
                .map(|(frame, num)| SpeedPoint {
                    frame,
                    speed: SignedSpeed { num, den: 1 },
                })
                .collect(),
        }));
        timeline.tracks[0].clips = clavilux_model::shared::shared(vec![clip.clone()]);
        let path: Vec<i64> = (22..30)
            .chain([30; 6])
            .chain((0..10).map(|k| 28 - 2 * k))
            .collect();
        let rate_of_timeline = project.timelines[0].rate;
        let clock = KeyClock::of(&clip, &project, rate_of_timeline);
        let frames = exported(&project, 24, width, height);
        let at = |rgba: &[u8], x: u32, y: u32| rgba.as_chunks::<4>().0[(y * width + x) as usize];
        for ((frame, rgba), wanted) in (0..).zip(&frames).zip(&path) {
            // The number of the picture shown, from its three blocks, as luma 16 + 14·d.
            let number = (0..3_u32).rev().fold(0, |number, block| {
                let [r, ..] = at(rgba, 64 * block + 32, 32);
                #[allow(clippy::cast_possible_truncation)]
                let digit = (f64::from(r) * 219.0 / 255.0 / 14.0).round() as i64;
                number * 16 + digit
            });
            // As the model reads the clip, and as it is written out above.
            let tick = span::source_tick(&clip, frame, rate_of_timeline, facts.duration.scale);
            assert_eq!(span::media_frame(tick, rate, facts.duration), number);
            assert_eq!(clock.at(frame), number, "frame {frame}");
            assert_eq!(number, *wanted, "frame {frame}");
        }
        assert_eq!(frames.len(), path.len());
    }

    /// A title whose anchor has keys is exported where its keys put it at each frame: one
    /// that goes down the picture is lower at a later frame, by as much as its keys say, as
    /// the timeline monitor shows it.
    #[test]
    fn an_export_shows_a_title_where_the_keys_of_its_style_put_it_at_each_frame() {
        use clavilux_model::project::{Rgba, TextAlign, TitleStyle};
        use clavilux_model::{Clip, Interp, Key, Param};
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let (width, height) = (640, 360);
        let mut project = Project::sample();
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = (width, height);
        timeline
            .tracks
            .retain(|track| track.kind == TrackKind::Video);
        // White letters 48 pixels high, anchored at their middle: a quarter of the way down
        // at the first frame of the title, three quarters at its fifth.
        let key = |frame, value| Key {
            frame,
            value,
            interp: Interp::Linear,
        };
        let title = clavilux_model::Source::Title {
            text: "Clavilux".into(),
            style: TitleStyle {
                font: String::new(),
                size: 48.0.into(),
                color: Rgba([255, 255, 255, 255]),
                x: 0.5.into(),
                y: Param::Keys(vec![key(0, 0.25), key(4, 0.75)]),
                align: TextAlign::Center,
                stroke: None,
                shadow: None,
                background: None,
                spans: Vec::new(),
            },
        };
        timeline.tracks[0].clips =
            clavilux_model::shared::shared(vec![Clip::new("c1", title, 0, 5)]);
        let frames = exported(&project, 5, width, height);
        // The row halfway between the first and the last that the letters light.
        let middle = |rgba: &[u8]| {
            let lit: Vec<u32> = (0..height)
                .filter(|y| {
                    let row = (y * width * 4) as usize..((y + 1) * width * 4) as usize;
                    let pixels = rgba[row].as_chunks::<4>().0;
                    pixels.iter().any(|pixel| pixel[0] > 128)
                })
                .collect();
            let (first, last) = lit
                .first()
                .zip(lit.last())
                .expect("the title lights no row");
            (first + last) / 2
        };
        let (top, between, bottom) = (middle(&frames[0]), middle(&frames[2]), middle(&frames[4]));
        // About its anchor at the first frame, and a quarter of the height lower at each of
        // the two after: the same letters, put elsewhere.
        assert!(top.abs_diff(height / 4) <= 24, "{top}");
        assert!(
            top < between && between < bottom,
            "{top}, {between}, {bottom}"
        );
        assert!(
            (between - top).abs_diff(height / 4) <= 3,
            "{top}, {between}"
        );
        assert!(
            (bottom - between).abs_diff(height / 4) <= 3,
            "{between}, {bottom}"
        );
    }

    /// A clip that has a composition is exported as what comes out of it, its settings as
    /// their keys make them at each frame: the white of a clip merged over a black Background
    /// by a Blend that goes from nothing at the first frame of the clip to all of it at its
    /// fifth is black, then grey, then white, lighter at each frame.
    #[test]
    fn an_export_draws_the_composition_of_a_clip_as_its_keys_make_it_at_each_frame() {
        use clavilux_model::fusion::{Composition, Input, Kind, Link, Node, NodeKind};
        use clavilux_model::project::Rgba;
        use clavilux_model::{Clip, Interp, Key, Param};
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let (width, height) = (640, 360);
        let mut project = Project::sample();
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = (width, height);
        timeline
            .tracks
            .retain(|track| track.kind == TrackKind::Video);
        let key = |frame, value| Key {
            frame,
            value,
            interp: Interp::Linear,
        };
        let mut over = Node::new("over", Kind::Merge);
        if let NodeKind::Merge(merge) = &mut over.kind {
            merge.blend = Param::Keys(vec![key(0, 0.0), key(4, 1.0)]);
        }
        let mut composition = Composition {
            nodes: vec![
                Node::new("in", Kind::MediaIn),
                Node::new("bg", Kind::Background),
                over,
                Node::new("out", Kind::MediaOut),
            ],
            links: vec![
                Link::new("bg", "over", Input::Background),
                Link::new("in", "over", Input::Foreground),
                Link::new("over", "out", Input::Input),
            ],
        };
        composition.sort_links();
        let white = clavilux_model::Source::Color {
            color: Rgba([255, 255, 255, 255]),
        };
        let mut clip = Clip::new("c1", white, 0, 5);
        clip.fusion = Some(composition);
        timeline.tracks[0].clips = clavilux_model::shared::shared(vec![clip]);
        let frames = exported(&project, 5, width, height);
        // The red of the pixel in the middle of each frame.
        let middle = ((height / 2 * width + width / 2) * 4) as usize;
        let shown: Vec<u8> = frames.iter().map(|rgba| rgba[middle]).collect();
        assert!(shown[0] <= 8, "{shown:?}");
        assert!(shown[2].abs_diff(128) <= 8, "{shown:?}");
        assert!(shown[4] >= 247, "{shown:?}");
        assert!(shown.windows(2).all(|pair| pair[0] < pair[1]), "{shown:?}");
        // Every pixel of a frame is of the one grey.
        for (frame, rgba) in frames.iter().enumerate() {
            for pixel in rgba.as_chunks::<4>().0 {
                assert!(
                    pixel[..3]
                        .iter()
                        .all(|value| value.abs_diff(shown[frame]) <= 3),
                    "frame {frame}: {pixel:?}, not {}",
                    shown[frame]
                );
            }
        }
    }

    /// A clip with the composition that a clip has at first, a `MediaIn` that the `MediaOut`
    /// shows, is exported as the clip without a composition is, frame for frame.
    #[test]
    fn an_export_of_a_clip_with_the_composition_that_it_has_at_first_is_that_of_the_clip() {
        use clavilux_model::fusion::Composition;
        use clavilux_model::project::{Rgba, TextAlign, TitleStyle};
        use clavilux_model::Clip;
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let (width, height) = (640, 360);
        let mut project = Project::sample();
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = (width, height);
        timeline
            .tracks
            .retain(|track| track.kind == TrackKind::Video);
        let title = clavilux_model::Source::Title {
            text: "Clavilux".into(),
            style: TitleStyle {
                font: String::new(),
                size: 48.0.into(),
                color: Rgba([255, 255, 255, 255]),
                x: 0.5.into(),
                y: 0.5.into(),
                align: TextAlign::Center,
                stroke: None,
                shadow: None,
                background: None,
                spans: Vec::new(),
            },
        };
        timeline.tracks[0].clips =
            clavilux_model::shared::shared(vec![Clip::new("c1", title, 0, 2)]);
        let plain = exported(&project, 2, width, height);
        // The title is seen.
        assert!(plain[0]
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[0] > 128));
        project.timelines[0].tracks[0].clips[0].fusion = Some(Composition::default());
        let composed = exported(&project, 2, width, height);
        assert!(composed == plain, "the frames are not those of the clip");
    }

    /// A clip at half its speed whose Retime Process is Frame Blend is exported so: a frame
    /// whose place is where a picture of the media begins shows that picture, to the bit as
    /// Nearest shows it, and a frame between two shows the two mixed by halves. With Nearest
    /// every frame shows one picture, as it always did.
    #[test]
    fn an_export_mixes_the_two_pictures_that_a_frame_of_a_clip_lies_between() {
        use clavilux_model::retime::RetimeProcess;
        use clavilux_model::{Clip, Speed, Time};
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let Some(made) = test_media::media(Sample::Fhd) else {
            return;
        };
        let facts = clavilux_media::probe(&made.path).unwrap();
        let (width, height) = (1920, 1080);
        let mut project = Project::sample();
        project.media[0].path = made.path.to_string_lossy().into_owned();
        project.media[0].facts = facts.clone();
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = (width, height);
        timeline
            .tracks
            .retain(|track| track.kind == TrackKind::Video);
        // The numbered media from picture 4, 12 frames at half the speed: the places 4, 4.5,
        // 5 and so on to 9.5, each picture numbered by one digit.
        let rate = facts.video.as_ref().unwrap().rate;
        let from = Time {
            ticks: rate.ticks_of(4, facts.duration.scale),
            scale: facts.duration.scale,
        };
        let mut clip = Clip::of_media("c1", "m1", from, 0, 12);
        clip.speed = Speed { num: 1, den: 2 };
        timeline.tracks[0].clips = clavilux_model::shared::shared(vec![clip]);
        let nearest = exported(&project, 12, width, height);
        project.timelines[0].tracks[0].clips[0].retime_process = RetimeProcess::FrameBlend;
        let mixed = exported(&project, 12, width, height);
        // The digit of a block of the number of a picture, from its luma 16 + 14·d: not a
        // whole one, of two pictures mixed.
        let digit = |rgba: &[u8], block: u32| {
            let [r, ..] = rgba.as_chunks::<4>().0[(32 * width + 64 * block + 32) as usize];
            f64::from(r) * 219.0 / 255.0 / 14.0
        };
        let near = |digit: f64, wanted: f64| (digit - wanted).abs() < 0.2;
        for (k, (was, now)) in (0_u32..).zip(nearest.iter().zip(&mixed)) {
            let picture = f64::from(4 + k / 2);
            assert!(near(digit(was, 0), picture), "frame {k} of Nearest");
            if k % 2 == 0 {
                assert!(now == was, "frame {k} is not as Nearest shows it");
            } else {
                let between = digit(now, 0);
                assert!(
                    near(between, picture + 0.5),
                    "frame {k} shows {between}, not halfway from {picture} to the next"
                );
            }
            // The digits above the first are 0 in every picture shown, mixed or not.
            assert!(near(digit(now, 1), 0.0) && near(digit(now, 2), 0.0));
        }
        assert_eq!((nearest.len(), mixed.len()), (12, 12));
    }

    /// The sample with the numbered media of `Sample::Fhd` from its picture 4, 12 frames of c1
    /// at half the speed on a timeline of 1920 × 1080 of picture alone, retimed by `process`:
    /// the places 4, 4.5, 5 and so on to 9.5. None where the media cannot be made.
    fn slowed(process: clavilux_model::retime::RetimeProcess) -> Option<Project> {
        use clavilux_model::{Clip, Speed, Time};
        let made = test_media::media(Sample::Fhd)?;
        let facts = clavilux_media::probe(&made.path).unwrap();
        let mut project = Project::sample();
        project.media[0].path = made.path.to_string_lossy().into_owned();
        project.media[0].facts = facts.clone();
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = (1920, 1080);
        timeline
            .tracks
            .retain(|track| track.kind == TrackKind::Video);
        let rate = facts.video.as_ref().unwrap().rate;
        let from = Time {
            ticks: rate.ticks_of(4, facts.duration.scale),
            scale: facts.duration.scale,
        };
        let mut clip = Clip::of_media("c1", "m1", from, 0, 12);
        clip.speed = Speed { num: 1, den: 2 };
        clip.retime_process = process;
        timeline.tracks[0].clips = clavilux_model::shared::shared(vec![clip]);
        Some(project)
    }

    /// A clip retimed by Optical Flow hands the compositor, at a frame between two pictures,
    /// the two with what they are known by, for the flows between them: the frames of the
    /// media decoded for them, of one file. With Frame Blend the same two are handed with
    /// nothing to know them by, and are mixed as they are; a frame on a picture is that picture
    /// alone either way.
    #[test]
    fn a_clip_retimed_by_optical_flow_hands_the_compositor_two_pictures_known_by_their_frames() {
        use clavilux_model::retime::RetimeProcess;
        let Some(mut project) = slowed(RetimeProcess::OpticalFlow) else {
            return;
        };
        // With the render cache off, as a clip of Optical Flow is drawn directly: else its
        // pictures are the source of the composition that holds them (RC16).
        project.cache.mode = clavilux_model::render_cache::CacheMode::Off;
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        let source_at = |project: &Project, frame: i64| {
            let (mut shown, _) = scene(project, &project.timelines[0], frame, &sources).unwrap();
            shown.layers.remove(0).source
        };
        // Halfway from picture 4 to picture 5.
        let Source::Between { weight, flow, .. } = source_at(&project, 1) else {
            panic!("one picture at a frame between two");
        };
        assert!((weight - 0.5).abs() < 1e-6, "{weight}");
        let pair = flow.expect("what the two pictures are known by");
        assert_eq!((pair.first, pair.second), (4, 5));
        assert!(pair.media.contains("m1"), "{}", pair.media);
        // The next frame between two: the next two pictures, of the same file.
        let Source::Between {
            flow: Some(next), ..
        } = source_at(&project, 3)
        else {
            panic!("no flow at the next frame between two pictures");
        };
        assert_eq!((next.first, next.second), (5, 6));
        assert_eq!(next.media, pair.media);
        // On a picture: that picture alone.
        assert!(matches!(source_at(&project, 2), Source::Picture(..)));
        // Frame Blend: the same two, mixed as they are.
        project.timelines[0].tracks[0].clips[0].retime_process = RetimeProcess::FrameBlend;
        let Source::Between { weight, flow, .. } = source_at(&project, 1) else {
            panic!("one picture at a frame between two, mixed");
        };
        assert!((weight - 0.5).abs() < 1e-6, "{weight}");
        assert_eq!(flow, None);
    }

    /// A clip cut from a track of another timeline hands the compositor a picture made of the
    /// scene of that track at the frame that it shows, of the size of that timeline, whose
    /// layers are of the clips of that timeline, by their own ids, each picture read as that
    /// clip reads it.
    #[test]
    fn a_clip_cut_from_another_timeline_hands_the_compositor_the_scene_of_its_track() {
        use clavilux_model::{Clip, Time, Timeline, Track};
        let Some(mut project) = slowed(clavilux_model::retime::RetimeProcess::Nearest) else {
            return;
        };
        // The clip of [`slowed`], its media from picture 4 at half its speed, moved to track
        // `V9` of `t9`, of 1280 × 720; and in its place `c4`, cut from that track from its
        // frame 2.
        let inner =
            clavilux_model::Shared::into_inner(project.timelines[0].tracks[0].clips.remove(0));
        let rate = project.timelines[0].rate;
        let mut other = Timeline::new("t9", "Angles", rate);
        (other.width, other.height) = (1280, 720);
        other.tracks = clavilux_model::shared::shared(vec![
            Track::new("V9", TrackKind::Video).with_clips(vec![inner])
        ]);
        project.timelines.push(other.into());
        let begins = Time {
            ticks: 2 * i64::from(rate.den) * 1024,
            scale: rate.num * 1024,
        };
        let nested = Clip::of_nested("c4", "t9", "V9", begins, 0, 10);
        project.timelines[0].tracks[0].clips = clavilux_model::shared::shared(vec![nested]);
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        // Frame 1 of the timeline is frame 3 of `t9`, where `c1` shows the place 5.5 of its
        // media: picture 5, by Nearest.
        let (scene, clips) = scene(&project, &project.timelines[0], 1, &sources).unwrap();
        assert_eq!(clips, ["c4"]);
        let Source::Scene(inner) = &scene.layers[0].source else {
            panic!("a picture made of the scene of the other timeline");
        };
        assert_eq!(
            (inner.frame, inner.clips.as_slice()),
            (3, ["c1".to_owned()].as_slice())
        );
        assert_eq!((inner.scene.width, inner.scene.height), (1280, 720));
        let Source::Picture(picture, _) = &inner.scene.layers[0].source else {
            panic!("the picture of the clip inside");
        };
        assert_eq!(picture.frame, 5);
    }

    /// A clip at half its speed whose Retime Process is Optical Flow is exported so: a frame
    /// whose place is where a picture begins shows that picture, to the bit as Nearest shows
    /// it, and a frame between two shows the two moved along the flows between them. The
    /// pictures of the numbered media differ in the brightness of their blocks alone, along
    /// which nothing moves: the frame between two is the two mixed by halves there.
    #[test]
    fn an_export_moves_the_two_pictures_that_a_frame_lies_between_along_their_flows() {
        use clavilux_model::retime::RetimeProcess;
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let Some(mut project) = slowed(RetimeProcess::Nearest) else {
            return;
        };
        // With the render cache off, as a clip of Optical Flow is drawn directly and its frames
        // on a picture are those of Nearest to the bit: else it is drawn through an intermediate
        // picture of its source (RC16).
        project.cache.mode = clavilux_model::render_cache::CacheMode::Off;
        let (width, height) = (1920, 1080);
        let nearest = exported(&project, 12, width, height);
        project.timelines[0].tracks[0].clips[0].retime_process = RetimeProcess::OpticalFlow;
        let flowed = exported(&project, 12, width, height);
        // The digit of a block of the number of a picture, from its luma 16 + 14·d.
        let digit = |rgba: &[u8], block: u32| {
            let [r, ..] = rgba.as_chunks::<4>().0[(32 * width + 64 * block + 32) as usize];
            f64::from(r) * 219.0 / 255.0 / 14.0
        };
        let near = |digit: f64, wanted: f64| (digit - wanted).abs() < 0.2;
        for (k, (was, now)) in (0_u32..).zip(nearest.iter().zip(&flowed)) {
            let picture = f64::from(4 + k / 2);
            if k % 2 == 0 {
                assert!(now == was, "frame {k} is not as Nearest shows it");
            } else {
                let between = digit(now, 0);
                assert!(
                    near(between, picture + 0.5),
                    "frame {k} shows {between}, not halfway from {picture} to the next"
                );
            }
            assert!(near(digit(now, 1), 0.0) && near(digit(now, 2), 0.0));
        }
        assert_eq!((nearest.len(), flowed.len()), (12, 12));
    }

    /// The frames of an export of `project`, of timeline t1 from frame 0 to `frames`, as
    /// `ProRes` of `profile` with alpha or without, each as the decoder of the processor reads
    /// it; and whether the file names each profile of `ProRes`.
    fn exported_prores(
        project: &Project,
        frames: i64,
        profile: Option<VideoProfile>,
        alpha: bool,
    ) -> (Vec<NativePicture>, Vec<ProResProfile>) {
        let dir = tempfile::tempdir().unwrap();
        let request = Request {
            timeline: "t1".into(),
            path: dir.path().join("film.mov"),
            codec: Some(VideoCodec::Prores),
            quality: Some(VideoQuality::High),
            profile,
            alpha,
            range: Some(FrameRange {
                from: 0,
                to: frames,
            }),
            ..Request::default()
        };
        let mut worker = worker(dir.path());
        worker.plan = Plan::new(project.clone(), request, dir.path()).unwrap();
        worker.run().unwrap();
        assert_eq!(worker.encoder.as_deref(), Some("prores_ks"));
        let bytes = std::fs::read(&worker.plan.path).unwrap();
        let named = ProResProfile::ALL
            .into_iter()
            .filter(|profile| {
                let tag = profile.tag();
                bytes.windows(4).any(|window| window == tag)
            })
            .collect();
        let mut decoder =
            clavilux_media::VideoDecoder::open(&worker.plan.path, Hardware::Off).unwrap();
        let pictures = (0..frames)
            .map(|frame| {
                let raw = decoder.decoded_at(frame).unwrap();
                clavilux_media::Converter::new().native(&raw).unwrap()
            })
            .collect();
        (pictures, named)
    }

    /// A timeline of 64 × 36 of picture alone: nothing for two frames, then four frames of an
    /// orange that lies over its left half.
    fn half_orange() -> Project {
        use clavilux_model::{Clip, Param};
        let mut project = Project::sample();
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = (64, 36);
        timeline
            .tracks
            .retain(|track| track.kind == TrackKind::Video);
        let orange = clavilux_model::Source::Color {
            color: clavilux_model::Rgba([200, 110, 40, 255]),
        };
        let mut clip = Clip::new("c1", orange, 2, 4);
        clip.crop.right = Param::Fixed(0.5);
        timeline.tracks[0].clips = clavilux_model::shared::shared(vec![clip]);
        project
    }

    /// The codes of 10 bits of the orange of [`half_orange`], by BT.709 of limited range, and
    /// those of black.
    const ORANGE: [u16; 3] = [490, 353, 681];
    const BLACK: [u16; 3] = [64, 512, 512];

    #[track_caller]
    fn assert_codes(picture: &NativePicture, (x, y): (u32, u32), wanted: [u16; 3], most: u16) {
        // The decoder gives 4444 in 12 bits.
        let shift = u32::from(picture.bits) - 10;
        let codes = picture.ycc(x, y).map(|code| code >> shift);
        assert!(
            (0..3).all(|part| codes[part].abs_diff(wanted[part]) <= most),
            "at ({x}, {y}): {codes:?}, not {wanted:?}"
        );
    }

    #[test]
    fn an_export_of_prores_4444_with_alpha_is_nothing_where_the_timeline_has_nothing() {
        use clavilux_media::{Alpha, PictureFormat};
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let project = half_orange();
        for profile in [VideoProfile::P4444, VideoProfile::P4444Xq] {
            let (frames, named) = exported_prores(&project, 6, Some(profile), true);
            assert_eq!(named, [profile.prores().unwrap()]);
            for (number, frame) in frames.iter().enumerate() {
                assert_eq!(
                    (frame.format, frame.alpha),
                    (PictureFormat::P416, Alpha::Straight)
                );
                for (x, y) in [(3, 3), (20, 18), (28, 33), (36, 3), (50, 18), (61, 33)] {
                    // No clip at the first two frames, and none ever over the right half.
                    let lies = number >= 2 && x < 32;
                    let alpha = frame.alpha_at(x, y);
                    let wanted = if lies { 1.0 } else { 0.0 };
                    assert!(
                        (alpha - wanted).abs() < 1e-9,
                        "{profile:?}, frame {number} at ({x}, {y}): alpha {alpha}"
                    );
                    if lies {
                        assert_codes(frame, (x, y), ORANGE, 12);
                    }
                }
            }
            // Without alpha the same film lies over black, as every export does.
            let (frames, named) = exported_prores(&project, 6, Some(profile), false);
            assert_eq!(named, [profile.prores().unwrap()]);
            for (number, frame) in frames.iter().enumerate() {
                assert_eq!(
                    (frame.format, frame.alpha),
                    (PictureFormat::P416, Alpha::Opaque)
                );
                let left = if number >= 2 { ORANGE } else { BLACK };
                assert_codes(frame, (20, 18), left, 12);
                assert_codes(frame, (50, 18), BLACK, 12);
            }
        }
    }

    #[test]
    fn an_export_of_prores_is_of_the_profile_asked_for_or_of_that_of_its_quality() {
        use clavilux_media::{Alpha, PictureFormat};
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let project = half_orange();
        for (profile, wanted) in [
            (VideoProfile::Proxy, ProResProfile::Proxy),
            (VideoProfile::Lt, ProResProfile::Lt),
            (VideoProfile::Standard, ProResProfile::Standard),
            (VideoProfile::Hq, ProResProfile::Hq),
        ] {
            let (frames, named) = exported_prores(&project, 4, Some(profile), false);
            assert_eq!(named, [wanted]);
            // 4:2:2, in 10 bits, opaque.
            let frame = &frames[3];
            assert_eq!(
                (frame.format, frame.bits, frame.alpha),
                (PictureFormat::P216, 10, Alpha::Opaque)
            );
            let most = if profile == VideoProfile::Proxy {
                24
            } else {
                12
            };
            assert_codes(frame, (16, 18), ORANGE, most);
        }
        // Without a profile, as it always was: the quality high is ProRes 422.
        let (_, named) = exported_prores(&project, 3, None, false);
        assert_eq!(named, [ProResProfile::Standard]);
    }

    #[test]
    fn a_profile_or_alpha_that_the_codec_cannot_have_is_refused_with_a_reason() {
        let dir = tempfile::tempdir().unwrap();
        let project = half_orange();
        let refused = |codec, leaf: &str, profile, alpha| {
            let request = Request {
                timeline: "t1".into(),
                path: dir.path().join(leaf),
                codec: Some(codec),
                quality: Some(VideoQuality::High),
                profile,
                alpha,
                ..Request::default()
            };
            let fault = Plan::new(project.clone(), request, dir.path())
                .err()
                .expect("it is refused");
            assert_eq!(fault.code, rpc::INVALID_PARAMS);
            fault.data.unwrap()["reason"].as_str().unwrap().to_owned()
        };
        // A profile of ProRes is of ProRes alone.
        for codec in [VideoCodec::H264, VideoCodec::Hevc] {
            assert_eq!(
                refused(codec, "film.mp4", Some(VideoProfile::Hq), false),
                "profile"
            );
            assert_eq!(refused(codec, "film.mp4", None, true), "alpha");
        }
        // Alpha is of 4444 and 4444 XQ alone, asked for by name.
        let prores = VideoCodec::Prores;
        assert_eq!(refused(prores, "film.mov", None, true), "alpha");
        for profile in [
            VideoProfile::Proxy,
            VideoProfile::Lt,
            VideoProfile::Standard,
            VideoProfile::Hq,
        ] {
            assert_eq!(refused(prores, "film.mov", Some(profile), true), "alpha");
        }
        // Nothing was written or taken away.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_request_without_the_fields_of_phase_5_is_read_as_it_always_was() {
        let old = json!({"timeline": "t1", "path": "C:/Exports/film.mov", "codec": "prores",
            "quality": "medium", "range": {"from": 0, "to": 5}, "subtitle_tracks": ["S1"],
            "replace": true, "revision": 7});
        let request: Request = serde_json::from_value(old.clone()).unwrap();
        assert_eq!((request.profile, request.alpha), (None, false));
        // Each profile by its name, and alpha.
        for (name, profile) in [
            ("proxy", VideoProfile::Proxy),
            ("lt", VideoProfile::Lt),
            ("422", VideoProfile::Standard),
            ("hq", VideoProfile::Hq),
            ("4444", VideoProfile::P4444),
            ("4444xq", VideoProfile::P4444Xq),
        ] {
            let mut asked = old.clone();
            asked["profile"] = json!(name);
            asked["alpha"] = json!(true);
            let request: Request = serde_json::from_value(asked).unwrap();
            assert_eq!((request.profile, request.alpha), (Some(profile), true));
        }
        // A profile that is none of them, or an alpha that is no yes or no, is not read.
        for (field, value) in [
            ("profile", json!("444")),
            ("profile", json!("HQ")),
            ("profile", json!(422)),
            ("alpha", json!("yes")),
            ("alpha", json!(1)),
        ] {
            let mut asked = old.clone();
            asked[field] = value;
            assert!(serde_json::from_value::<Request>(asked).is_err(), "{field}");
        }
    }

    /// A request for a film of timeline t1 of [`half_orange`] at `path`, of `codec` at the
    /// quality high, which asks nothing more.
    fn film(path: PathBuf, codec: VideoCodec) -> Request {
        Request {
            timeline: "t1".into(),
            path,
            codec: Some(codec),
            quality: Some(VideoQuality::High),
            ..Request::default()
        }
    }

    #[test]
    fn export_preflight_identifies_a_missing_original_before_creating_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::sample();
        let source = dir.path().join("missing.mp4");
        project.media[0].path = source.to_string_lossy().into_owned();
        let dest = dir.path().join("film.mp4");
        let plan = Plan::new(project, film(dest.clone(), VideoCodec::H264), dir.path()).unwrap();
        let error = plan.check_sources().unwrap_err();
        let data = error.data.unwrap();
        assert_eq!(data["reason"], "missing_media");
        assert_eq!(data["missing_media"][0]["clip"], "c1");
        assert_eq!(data["missing_media"][0]["path"], json!(source));
        assert!(!dest.exists());
    }

    #[test]
    fn a_request_that_asks_nothing_more_is_planned_as_it_always_was() {
        let dir = tempfile::tempdir().unwrap();
        let project = half_orange();
        for (codec, leaf, bits) in [
            (VideoCodec::H264, "film.mp4", 8),
            (VideoCodec::Hevc, "film.mp4", 8),
            (VideoCodec::Prores, "film.mov", 10),
        ] {
            let request = film(dir.path().join(leaf), codec);
            assert!(!request.asks_of_picture());
            let plan = Plan::new(project.clone(), request, dir.path()).unwrap();
            // The size and the rate of the timeline, the quality asked for, and nothing else.
            assert_eq!(
                plan.video,
                Some(VideoSettings {
                    codec: codec.into(),
                    width: 64,
                    height: 36,
                    rate: clavilux_model::Rate { num: 25, den: 1 },
                    bits,
                    quality: Quality::High,
                })
            );
            assert_eq!(plan.options, VideoOptions::default());
            assert_eq!((plan.encoder, plan.scaled), (None, None));
        }
        // The size of the timeline, asked for by name, is no other size: nothing is scaled.
        let mut request = film(dir.path().join("film.mov"), VideoCodec::Prores);
        request.size = Some(SizeRequest {
            width: 64,
            height: 36,
            scaling: ScalingName::Fill,
        });
        let plan = Plan::new(project, request, dir.path()).unwrap();
        assert_eq!(plan.scaled, None);
        assert_eq!(plan.options, VideoOptions::default());
    }

    #[test]
    fn what_is_asked_of_the_picture_is_planned_as_it_is_asked() {
        let dir = tempfile::tempdir().unwrap();
        let project = half_orange();
        let asked = json!({"timeline": "t1", "path": dir.path().join("film.mp4"), "codec": "hevc",
            "quality": "medium", "size": {"width": 1280, "height": 720, "scaling": "fill"},
            "bitrate": {"average": 8_000_000, "max": 12_000_000}, "keyframe_interval": 48,
            "b_frames": 2, "profile": "main", "encoder": "hevc_qsv",
            "start_timecode": "01:00:00:00"});
        let request: Request = serde_json::from_value(asked.clone()).unwrap();
        assert!(request.asks_of_picture());
        let plan = Plan::new(project.clone(), request, dir.path()).unwrap();
        let video = plan.video.unwrap();
        assert_eq!((video.width, video.height, video.bits), (1280, 720, 8));
        assert_eq!(plan.scaled, Some(Scaling::Fill));
        assert_eq!(plan.encoder, Some(EncoderPath::Qsv));
        assert_eq!(
            plan.options,
            VideoOptions {
                prores: None,
                dnx: None,
                alpha: false,
                bit_rate: Some(BitRate {
                    mean: 8_000_000,
                    most: 12_000_000
                }),
                key_interval: Some(48),
                b_frames: Some(2),
                profile: Some(Profile::Main),
                timecode: Some(Timecode {
                    hours: 1,
                    minutes: 0,
                    seconds: 0,
                    frames: 0,
                    drop_frame: false
                }),
            }
        );
        // The way to scale is to fit where it is not said; the most bits a second one and a
        // half times their mean.
        let mut some = asked.clone();
        some["size"] = json!({"width": 1280, "height": 720});
        some["bitrate"] = json!({"average": 8_000_000});
        let request: Request = serde_json::from_value(some).unwrap();
        let plan = Plan::new(project.clone(), request, dir.path()).unwrap();
        assert_eq!(plan.scaled, Some(Scaling::Fit));
        assert_eq!(plan.options.bit_rate.unwrap().most, 12_000_000);
        // What is not a field of the size or of the rate of bits is not read.
        for (field, value) in [
            (
                "size",
                json!({"width": 1280, "height": 720, "filter": "sharp"}),
            ),
            ("size", json!({"width": 1280})),
            (
                "size",
                json!({"width": 1280, "height": 720, "scaling": "crop"}),
            ),
            ("bitrate", json!({"average": 8_000_000, "min": 1})),
            ("bitrate", json!(8_000_000)),
            ("keyframe_interval", json!(-1)),
            ("b_frames", json!(1.5)),
            ("encoder", json!(7)),
            ("start_timecode", json!(3600)),
        ] {
            let mut wrong = asked.clone();
            wrong[field] = value;
            assert!(serde_json::from_value::<Request>(wrong).is_err(), "{field}");
        }
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "each refusal in turn")]
    fn what_cannot_be_asked_of_the_picture_is_refused_with_a_reason() {
        let dir = tempfile::tempdir().unwrap();
        let project = half_orange();
        let h264 = json!({"timeline": "t1", "path": dir.path().join("film.mp4"),
            "codec": "h264", "quality": "high"});
        let prores = json!({"timeline": "t1", "path": dir.path().join("film.mov"),
            "codec": "prores", "quality": "high"});
        let reason = |base: &serde_json::Value, field: &str, value: serde_json::Value| {
            let mut asked = base.clone();
            asked[field] = value;
            let request: Request = serde_json::from_value(asked).unwrap();
            match Plan::new(project.clone(), request, dir.path()) {
                Ok(_) => "taken".to_owned(),
                Err(fault) => {
                    assert_eq!(fault.code, rpc::INVALID_PARAMS);
                    fault.data.map_or_else(
                        || "refused".to_owned(),
                        |data| data["reason"].as_str().unwrap().to_owned(),
                    )
                }
            }
        };
        // A size is even, from 2 to 16384 each way.
        for size in [
            (63, 36),
            (64, 35),
            (0, 36),
            (64, 0),
            (16386, 36),
            (64, 16386),
        ] {
            let size = json!({"width": size.0, "height": size.1});
            assert_eq!(reason(&h264, "size", size), "size");
        }
        assert_eq!(
            reason(&h264, "size", json!({"width": 2, "height": 16384})),
            "taken"
        );
        // A rate of bits: of H.264 and HEVC, within its bounds, its most no less than its mean.
        for bitrate in [
            json!({"average": 99_999}),
            json!({"average": 800_000_001_u64}),
            json!({"average": 5_000_000, "max": 4_999_999}),
            json!({"average": 5_000_000, "max": 1_600_000_001_u64}),
        ] {
            assert_eq!(reason(&h264, "bitrate", bitrate), "video_bitrate");
        }
        let rate = json!({"average": 5_000_000, "max": 5_000_000});
        assert_eq!(reason(&h264, "bitrate", rate.clone()), "taken");
        assert_eq!(reason(&prores, "bitrate", rate), "video_bitrate");
        // Key frames and B-frames: of H.264 and HEVC, within their bounds.
        for frames in [0, 6001] {
            let frames = json!(frames);
            assert_eq!(
                reason(&h264, "keyframe_interval", frames),
                "keyframe_interval"
            );
        }
        assert_eq!(reason(&h264, "keyframe_interval", json!(6000)), "taken");
        assert_eq!(
            reason(&prores, "keyframe_interval", json!(12)),
            "keyframe_interval"
        );
        assert_eq!(reason(&h264, "b_frames", json!(8)), "b_frames");
        assert_eq!(reason(&h264, "b_frames", json!(0)), "taken");
        assert_eq!(reason(&prores, "b_frames", json!(0)), "b_frames");
        // HEVC can explicitly select Main10 even for 8-bit source material.
        for (base, profile, said) in [
            (&h264, "baseline", "taken"),
            (&h264, "main", "taken"),
            (&h264, "high", "taken"),
            (&h264, "main10", "profile"),
            (&h264, "hq", "profile"),
            (&prores, "main", "profile"),
            (&prores, "high", "profile"),
            (&prores, "4444", "taken"),
        ] {
            assert_eq!(reason(base, "profile", json!(profile)), said, "{profile}");
        }
        let mut hevc = h264.clone();
        hevc["codec"] = json!("hevc");
        assert_eq!(reason(&hevc, "profile", json!("main")), "taken");
        assert_eq!(reason(&hevc, "profile", json!("main10")), "taken");
        assert_eq!(reason(&hevc, "profile", json!("high")), "profile");
        // An encoder is one of the codec, by the name that libav has for it.
        for (base, encoder, said) in [
            (&h264, "h264_nvenc", "taken"),
            (&h264, "h264_qsv", "taken"),
            (&h264, "h264_amf", "taken"),
            (&h264, "hevc_nvenc", "encoder"),
            (&h264, "libx264", "encoder"),
            (&h264, "prores_ks", "encoder"),
            (&h264, "", "encoder"),
            (&prores, "prores_ks", "taken"),
            (&prores, "prores_aw", "encoder"),
        ] {
            assert_eq!(reason(base, "encoder", json!(encoder)), said, "{encoder}");
        }
        // A timecode is a time of the day and a frame of the second of the timeline (25 here),
        // which drops no frames.
        for (timecode, said) in [
            ("00:00:00:00", "taken"),
            ("23:59:59:24", "taken"),
            ("24:00:00:00", "start_timecode"),
            ("00:60:00:00", "start_timecode"),
            ("00:00:60:00", "start_timecode"),
            ("00:00:00:25", "start_timecode"),
            ("00:00:00;00", "start_timecode"),
            ("0:00:00:00", "start_timecode"),
            ("00:00:00.00", "start_timecode"),
            ("00-00-00-00", "start_timecode"),
            ("aa:bb:cc:dd", "start_timecode"),
            ("", "start_timecode"),
        ] {
            assert_eq!(
                reason(&h264, "start_timecode", json!(timecode)),
                said,
                "{timecode}"
            );
        }
        // At 29.97 frames a second frames may be dropped, and a second has 30.
        let ntsc = clavilux_model::Rate {
            num: 30000,
            den: 1001,
        };
        assert_eq!(
            timecode_of("01:00:00;02", ntsc),
            Some(Timecode {
                hours: 1,
                minutes: 0,
                seconds: 0,
                frames: 2,
                drop_frame: true
            })
        );
        assert!(timecode_of("00:00:00:29", ntsc).is_some());
        assert_eq!(timecode_of("00:00:00:30", ntsc), None);
        // The numbers that are dropped are no timecodes: the first two of a minute, but of
        // every tenth; counted without dropping, they are.
        for (said, counted) in [
            ("00:01:00;00", false),
            ("00:01:00;01", false),
            ("00:01:00;02", true),
            ("00:09:00;00", false),
            ("00:10:00;00", true),
            ("00:01:01;00", true),
            ("00:01:00:00", true),
        ] {
            assert_eq!(timecode_of(said, ntsc).is_some(), counted, "{said}");
        }
        let fast = clavilux_model::Rate {
            num: 60000,
            den: 1001,
        };
        assert_eq!(timecode_of("00:01:00;03", fast), None);
        assert!(timecode_of("00:01:00;04", fast).is_some());
        // B-frames asked of an encoder that has none at all are refused by its name, on any
        // machine, and none where none are asked for or none allowed.
        let mut amf = hevc.clone();
        amf["encoder"] = json!("hevc_amf");
        assert_eq!(reason(&amf, "b_frames", json!(2)), "b_frames");
        assert_eq!(reason(&amf, "b_frames", json!(0)), "taken");
        let fault = b_frames_can_be(
            &VideoSettings {
                codec: Codec::Hevc,
                width: 1280,
                height: 720,
                rate: ntsc,
                bits: 8,
                quality: Quality::High,
            },
            &VideoOptions {
                b_frames: Some(1),
                ..VideoOptions::default()
            },
            Some(EncoderPath::Amf),
        )
        .unwrap_err();
        assert!(
            fault.message.contains("hevc_amf has no B-frames"),
            "{}",
            fault.message
        );
        assert_eq!(fault.data.unwrap()["encoder"], "hevc_amf");
        // The sound alone takes nothing of a picture.
        let alone = json!({"timeline": "t1", "path": dir.path().join("sound.wav"), "video": null});
        for (field, value) in [
            ("profile", json!("high")),
            ("alpha", json!(true)),
            ("size", json!({"width": 64, "height": 36})),
            ("bitrate", json!({"average": 5_000_000})),
            ("keyframe_interval", json!(12)),
            ("b_frames", json!(0)),
            ("encoder", json!("h264_nvenc")),
            ("start_timecode", json!("01:00:00:00")),
        ] {
            assert_eq!(reason(&alone, field, value), "refused", "{field}");
        }
        // Nothing was written or taken away.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// The first frame of the film at `path` as the decoder of the processor reads it, and how
    /// many frames the film has.
    fn first_frame(path: &Path) -> (NativePicture, u64) {
        let mut decoder = clavilux_media::VideoDecoder::open(path, Hardware::Off).unwrap();
        let raw = decoder.decoded_at(0).unwrap();
        let picture = clavilux_media::Converter::new().native(&raw).unwrap();
        let frames = clavilux_media::frame_count(path).unwrap().unwrap();
        (picture, frames)
    }

    /// Export what `asked` asks of [`half_orange`], its clip from the first frame on and its
    /// timeline of `size`, and give the file.
    fn exported_at(dir: &Path, size: (u32, u32), asked: &serde_json::Value) -> PathBuf {
        let mut project = half_orange();
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = size;
        timeline.tracks[0].clips[0].start = 0;
        let request: Request = serde_json::from_value(asked.clone()).unwrap();
        let mut worker = worker(dir);
        worker.plan = Plan::new(project, request, dir).unwrap();
        worker.run().unwrap();
        worker.plan.path.clone()
    }

    /// [`exported_at`] the 64 × 36 of [`half_orange`].
    fn exported_as(dir: &Path, asked: &serde_json::Value) -> PathBuf {
        exported_at(dir, (64, 36), asked)
    }

    #[test]
    fn an_export_is_scaled_to_the_size_asked_for_as_it_is_asked() {
        use clavilux_media::Alpha;
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let film = |leaf: &str, size: serde_json::Value, more: serde_json::Value| {
            let mut asked = json!({"timeline": "t1", "path": dir.path().join(leaf),
                "codec": "prores", "quality": "high", "profile": "4444", "size": size});
            for (field, value) in more.as_object().unwrap() {
                asked[field] = value.clone();
            }
            first_frame(&exported_as(dir.path(), &asked))
        };
        let nothing = json!({});
        // Half the size: the orange over the left half, as it was.
        let (half, frames) = film(
            "half.mov",
            json!({"width": 32, "height": 18}),
            nothing.clone(),
        );
        assert_eq!((half.width, half.height, frames), (32, 18, 4));
        assert_codes(&half, (6, 9), ORANGE, 12);
        assert_codes(&half, (25, 9), BLACK, 12);
        // A square: fitted, the timeline lies across rows 8 to 27 with black above and below.
        let square = json!({"width": 36, "height": 36});
        let (fitted, _) = film("fit.mov", square.clone(), nothing.clone());
        assert_eq!((fitted.width, fitted.height), (36, 36));
        assert_codes(&fitted, (6, 18), ORANGE, 12);
        assert_codes(&fitted, (6, 3), BLACK, 12);
        assert_codes(&fitted, (6, 32), BLACK, 12);
        assert_codes(&fitted, (28, 18), BLACK, 12);
        // Filled: the middle of the timeline over all of it, the orange to the middle column.
        let covered = json!({"width": 36, "height": 36, "scaling": "fill"});
        let (filled, _) = film("fill.mov", covered, nothing.clone());
        for y in [3, 18, 32] {
            assert_codes(&filled, (6, y), ORANGE, 12);
            assert_codes(&filled, (28, y), BLACK, 12);
        }
        // Stretched: the whole timeline over all of it.
        let stretch = json!({"width": 36, "height": 36, "scaling": "stretch"});
        let (stretched, _) = film("stretch.mov", stretch, nothing);
        for y in [3, 18, 32] {
            assert_codes(&stretched, (6, y), ORANGE, 12);
            assert_codes(&stretched, (28, y), BLACK, 12);
        }
        // With alpha, the bars of what is fitted are nothing, as where the timeline has nothing.
        let (through, _) = film("alpha.mov", square, json!({"alpha": true}));
        assert_eq!(through.alpha, Alpha::Straight);
        for (x, y, alpha) in [(6, 18, 1.0), (6, 3, 0.0), (6, 32, 0.0), (28, 18, 0.0)] {
            assert!(
                (through.alpha_at(x, y) - alpha).abs() < 1e-9,
                "at ({x}, {y}): {}",
                through.alpha_at(x, y)
            );
        }
    }

    /// An export that names the size of its timeline, however it would be scaled, is the export
    /// that names no size, byte for byte: nothing is scaled, and the file is what it always was.
    #[test]
    fn an_export_at_the_size_of_its_timeline_is_the_export_that_names_no_size_to_the_byte() {
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut codecs = vec![("prores", "mov")];
        // H.264 and HEVC where an encoder of the card writes them. Media Foundation, which writes
        // them without one, is not known to write the same bytes each time; nor is VideoToolbox,
        // whose first frame carries an SEI of Apple's own with a number that changes from one
        // encoding to the next, though its pictures do not.
        for (codec, name) in [(Codec::H264, "h264"), (Codec::Hevc, "hevc")] {
            if clavilux_media::encoders_for(codec).iter().any(|encoder| {
                !encoder.is_fallback() && *encoder != clavilux_media::EncoderPath::VideoToolbox
            }) {
                codecs.push((name, "mp4"));
            }
        }
        for (codec, leaf) in codecs {
            let asked = |name: &str| {
                json!({"timeline": "t1", "path": dir.path().join(format!("{name}-{codec}.{leaf}")),
                    "codec": codec, "quality": "medium"})
            };
            // A timeline of 320 × 180, which the encoders of the card take.
            let exported = |asked: &serde_json::Value| {
                std::fs::read(exported_at(dir.path(), (320, 180), asked)).unwrap()
            };
            let plain = exported(&asked("plain"));
            for scaling in ["fit", "fill", "stretch"] {
                let mut sized = asked(scaling);
                sized["size"] = json!({"width": 320, "height": 180, "scaling": scaling});
                assert!(exported(&sized) == plain, "{codec}, {scaling}");
            }
            // And the export is the same each time it is made.
            assert!(exported(&asked("again")) == plain, "{codec}");
        }
    }

    /// AV1 is exported into MP4, by an encoder of the card or by SVT-AV1 on the processor,
    /// which every machine has; not into `QuickTime`, and with no profile to name.
    #[test]
    fn av1_is_exported_into_mp4_by_the_card_or_the_processor() {
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let asked = |leaf: &str| {
            json!({"timeline": "t1", "path": dir.path().join(leaf), "codec": "av1",
                "quality": "medium"})
        };
        let request =
            |asked: serde_json::Value| -> Request { serde_json::from_value(asked).unwrap() };
        let refused = |asked: serde_json::Value| {
            Plan::new(half_orange(), request(asked), dir.path())
                .err()
                .map(|fault| (fault.code, fault.data))
        };
        assert_eq!(
            refused(asked("film.mov")),
            Some((rpc::INVALID_PARAMS, None))
        );
        let mut profiled = asked("film.mp4");
        profiled["profile"] = json!("main");
        assert_eq!(
            refused(profiled),
            Some((rpc::INVALID_PARAMS, Some(json!({"reason": "profile"}))))
        );
        let plan = Plan::new(half_orange(), request(asked("film.mp4")), dir.path()).unwrap();
        assert_eq!(plan.video.unwrap().codec, Codec::Av1);
        assert_eq!(plan.video.unwrap().bits, 8);
        // The film: of the size of a timeline of 320 × 180, its four frames, coded as AV1.
        let path = exported_at(dir.path(), (320, 180), &asked("made.mp4"));
        assert_eq!(path.extension().unwrap(), "mp4");
        let facts = clavilux_media::probe(&path).unwrap();
        let video = facts.video.unwrap();
        assert_eq!(
            (video.codec.as_str(), video.width, video.height, video.bits),
            ("av1", 320, 180, 8)
        );
        assert_eq!(clavilux_media::frame_count(&path).unwrap(), Some(4));
        // Its first frame is the orange over the left half, black beside it.
        let mut decoder = clavilux_media::VideoDecoder::open(&path, Hardware::Off).unwrap();
        let raw = decoder.decoded_at(0).unwrap();
        let rgba = clavilux_media::Converter::new()
            .rgba_scaled(&raw, 320, 180)
            .unwrap();
        let pixel = |x: usize, y: usize| rgba.data.as_chunks::<4>().0[320 * y + x];
        let (left, right) = (pixel(60, 90), pixel(260, 90));
        assert!(
            left[0].abs_diff(200) <= 12
                && left[1].abs_diff(110) <= 12
                && left[2].abs_diff(40) <= 12,
            "{left:?}"
        );
        assert!(right[..3].iter().all(|value| *value <= 12), "{right:?}");
    }

    /// `DNxHR` is exported into `QuickTime` and MXF, in the profile asked for or in that of its
    /// quality, its frames read back from the card as 4:2:2 or 4:4:4 and written in the 8 or
    /// 10 bits of the profile; and what it cannot be is refused before anything is written.
    #[test]
    #[allow(clippy::too_many_lines, reason = "each profile, then each refusal")]
    fn dnxhr_is_exported_into_quicktime_and_mxf_in_the_profile_asked_for() {
        use clavilux_media::PictureFormat;
        let dir = tempfile::tempdir().unwrap();
        let asked = |leaf: &str, profile: Option<&str>| {
            let mut asked = json!({"timeline": "t1", "path": dir.path().join(leaf),
                "codec": "dnxhr", "quality": "high"});
            if let Some(profile) = profile {
                asked["profile"] = json!(profile);
            }
            asked
        };
        // What is refused, of a timeline of 320 × 180 at 25 frames a second.
        let sized = |size: (u32, u32), rate: u32| {
            let mut project = half_orange();
            let timeline = &mut project.timelines[0];
            (timeline.width, timeline.height) = size;
            timeline.rate = clavilux_model::Rate { num: rate, den: 1 };
            project
        };
        let reason = |project: Project, asked: serde_json::Value| {
            let request: Request = serde_json::from_value(asked).unwrap();
            match Plan::new(project, request, dir.path()) {
                Ok(_) => "taken".to_owned(),
                Err(fault) => {
                    assert_eq!(fault.code, rpc::INVALID_PARAMS);
                    fault.data.map_or_else(
                        || "refused".to_owned(),
                        |data| data["reason"].as_str().unwrap().to_owned(),
                    )
                }
            }
        };
        let film = || sized((320, 180), 25);
        assert_eq!(reason(film(), asked("a.mov", None)), "taken");
        assert_eq!(reason(film(), asked("a.mxf", None)), "taken");
        assert_eq!(reason(film(), asked("a.mp4", None)), "refused");
        // MXF holds no other picture.
        let mut h264 = asked("a.mxf", None);
        h264["codec"] = json!("h264");
        assert_eq!(reason(film(), h264), "refused");
        // Its profiles are its own, and no other codec's.
        for (profile, said) in [
            ("dnxhr_lb", "taken"),
            ("dnxhr_444", "taken"),
            ("hq", "profile"),
            ("high", "profile"),
        ] {
            assert_eq!(
                reason(film(), asked("a.mov", Some(profile))),
                said,
                "{profile}"
            );
        }
        let mut prores = asked("a.mov", Some("dnxhr_hq"));
        prores["codec"] = json!("prores");
        assert_eq!(reason(film(), prores), "profile");
        // It takes no rate of bits, key frames, B-frames or alpha.
        for (field, value, said) in [
            ("bitrate", json!({"average": 5_000_000}), "video_bitrate"),
            ("keyframe_interval", json!(12), "keyframe_interval"),
            ("b_frames", json!(0), "b_frames"),
            ("alpha", json!(true), "alpha"),
        ] {
            let mut asked = asked("a.mov", None);
            asked[field] = value;
            assert_eq!(reason(film(), asked), said, "{field}");
        }
        // No smaller than 256 × 120, of the timeline or of the size asked for; in MXF at a
        // rate that it has.
        assert_eq!(reason(sized((64, 36), 25), asked("a.mov", None)), "size");
        let mut small = asked("a.mov", None);
        small["size"] = json!({"width": 254, "height": 120});
        assert_eq!(reason(film(), small), "size");
        let mut large = asked("a.mov", None);
        large["size"] = json!({"width": 256, "height": 120});
        assert_eq!(reason(sized((64, 36), 25), large), "taken");
        assert_eq!(
            reason(sized((320, 180), 15), asked("a.mxf", None)),
            "frame_rate"
        );
        assert_eq!(reason(sized((320, 180), 15), asked("a.mov", None)), "taken");
        // Its picture is planned in 10 bits, which the card is read back in, whatever the
        // bits of its profile; its chroma as the profile has it.
        let plan = |profile| {
            let request: Request = serde_json::from_value(asked("a.mov", profile)).unwrap();
            Plan::new(film(), request, dir.path()).unwrap()
        };
        for (profile, dnx, sampling) in [
            (None, None, Sampling::Yuv422),
            (Some("dnxhr_sq"), Some(DnxProfile::Sq), Sampling::Yuv422),
            (Some("dnxhr_hqx"), Some(DnxProfile::Hqx), Sampling::Yuv422),
            (Some("dnxhr_444"), Some(DnxProfile::P444), Sampling::Yuv444),
        ] {
            let plan = plan(profile);
            let video = plan.video.unwrap();
            assert_eq!((video.codec, video.bits), (Codec::DnxHr, 10), "{profile:?}");
            assert_eq!(plan.options.dnx, dnx, "{profile:?}");
            assert_eq!(sampling_of(&video, &plan.options), sampling, "{profile:?}");
        }
        // Nothing was written or taken away.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        // The compression id that the first frame of a film of DNxHR names.
        let cid = |path: &Path| {
            let bytes = std::fs::read(path).unwrap();
            let at = bytes
                .windows(5)
                .position(|window| window == [0, 0, 2, 0x80, 3])
                .expect("a frame of DNxHR");
            u32::from_be_bytes([
                bytes[at + 40],
                bytes[at + 41],
                bytes[at + 42],
                bytes[at + 43],
            ])
        };
        for (profile, wanted, leaf) in [
            (Some("dnxhr_lb"), DnxProfile::Lb, "lb.mov"),
            (Some("dnxhr_sq"), DnxProfile::Sq, "sq.mxf"),
            (Some("dnxhr_hq"), DnxProfile::Hq, "hq.mov"),
            (Some("dnxhr_hqx"), DnxProfile::Hqx, "hqx.mxf"),
            (Some("dnxhr_444"), DnxProfile::P444, "444.mov"),
            (None, DnxProfile::Hq, "quality.mxf"),
        ] {
            let path = exported_at(dir.path(), (320, 180), &asked(leaf, profile));
            assert_eq!(path, dir.path().join(leaf));
            assert_eq!(cid(&path), wanted.cid(), "{leaf}");
            let facts = clavilux_media::probe(&path).unwrap();
            let video = facts.video.unwrap();
            assert_eq!(
                (video.codec.as_str(), video.width, video.height, video.bits),
                ("dnxhd", 320, 180, wanted.bits()),
                "{leaf}"
            );
            assert_eq!(
                clavilux_media::gop(&path, 1000).unwrap().packets,
                4,
                "{leaf}"
            );
            // Its first frame: the orange over the left half, black beside it, its chroma
            // kept as the profile has it.
            let mut decoder = clavilux_media::VideoDecoder::open(&path, Hardware::Off).unwrap();
            let raw = decoder.decoded_at(0).unwrap();
            let picture = clavilux_media::Converter::new().native(&raw).unwrap();
            let format = if wanted.is_444() {
                PictureFormat::P416
            } else {
                PictureFormat::P216
            };
            assert_eq!(
                (picture.format, picture.bits),
                (format, wanted.bits()),
                "{leaf}"
            );
            let ten = |code: u16| {
                if picture.bits >= 10 {
                    code >> (picture.bits - 10)
                } else {
                    code << (10 - picture.bits)
                }
            };
            let most = if wanted == DnxProfile::Lb { 24 } else { 12 };
            for ((x, y), colour) in [((60, 90), ORANGE), ((260, 90), BLACK)] {
                let codes = picture.ycc(x, y).map(ten);
                assert!(
                    (0..3).all(|part| codes[part].abs_diff(colour[part]) <= most),
                    "{leaf} at ({x}, {y}): {codes:?}, not {colour:?}"
                );
            }
        }
    }

    /// [`half_orange`] with a track of subtitles S1 in English, of two cues, the second
    /// running past the end of the clip.
    fn subtitled() -> Project {
        use clavilux_model::{Cue, Track};
        let mut project = half_orange();
        let mut track = Track::new("S1", TrackKind::Subtitle);
        track.language = "en".into();
        track.cues = vec![
            Cue {
                id: "q1".into(),
                start: 0,
                length: 2,
                text: "First & <foremost>".into(),
                words: Vec::new(),
            },
            Cue {
                id: "q2".into(),
                start: 3,
                length: 10,
                text: "Second\nline".into(),
                words: Vec::new(),
            },
        ];
        project.timelines[0].tracks.push(track.into());
        project
    }

    /// The subtitles of an export are written as they are asked for: as SRT beside the film
    /// where nothing is asked, as `WebVTT` beside it, as tracks of the film itself, or as all
    /// three; each way once, and as tracks of a film of MP4 or `QuickTime` alone.
    #[test]
    fn the_subtitles_of_an_export_are_written_in_the_formats_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let asked = |leaf: &str, formats: Option<serde_json::Value>| {
            let mut asked = json!({"timeline": "t1", "path": dir.path().join(leaf),
                "codec": "prores", "quality": "small", "subtitle_tracks": ["S1"],
                "range": {"from": 0, "to": 4}});
            if let Some(formats) = formats {
                asked["subtitle_formats"] = formats;
            }
            asked
        };
        let plan = |asked: serde_json::Value| {
            let request: Request = serde_json::from_value(asked).unwrap();
            Plan::new(subtitled(), request, dir.path())
        };
        // Left out, SRT beside the film, as it always was.
        let Ok(usual) = plan(asked("a.mov", None)) else {
            panic!("an export with its subtitles");
        };
        assert_eq!(
            (usual.sidecars.as_slice(), usual.embed),
            (&[srt::Sidecar::Srt][..], false)
        );
        let Ok(all) = plan(asked("a.mov", Some(json!(["embedded", "vtt", "srt"])))) else {
            panic!("an export with its subtitles in every way");
        };
        // Beside the film in the order asked for; in the film too.
        assert_eq!(
            (all.sidecars.as_slice(), all.embed),
            (&[srt::Sidecar::Vtt, srt::Sidecar::Srt][..], true)
        );
        let Ok(inside) = plan(asked("a.mov", Some(json!(["embedded"])))) else {
            panic!("an export with its subtitles in the film alone");
        };
        assert!(inside.sidecars.is_empty() && inside.embed);
        // No way, a way twice, a way that there is not; a film of MXF and the sound alone hold
        // no track of subtitles.
        let reason = |asked: serde_json::Value| match plan(asked) {
            Ok(_) => "taken".to_owned(),
            Err(fault) => {
                assert_eq!(fault.code, rpc::INVALID_PARAMS);
                fault.data.unwrap()["reason"].as_str().unwrap().to_owned()
            }
        };
        assert_eq!(reason(asked("a.mov", Some(json!([])))), "subtitle_format");
        assert_eq!(
            reason(asked("a.mov", Some(json!(["srt", "vtt", "srt"])))),
            "subtitle_format"
        );
        let mut alone = json!({"timeline": "t1", "path": dir.path().join("a.wav"), "video": null,
            "subtitle_tracks": ["S1"], "subtitle_formats": ["embedded"]});
        assert_eq!(reason(alone.clone()), "subtitle_format");
        // Beside the sound alone they are written as beside a film.
        alone["subtitle_formats"] = json!(["vtt"]);
        assert_eq!(reason(alone), "taken");
        assert!(serde_json::from_value::<Request>(asked("a.mov", Some(json!(["ass"])))).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        // The first four frames of the film, its clip from the first frame on.
        let export = |asked: serde_json::Value| {
            let mut project = subtitled();
            project.timelines[0].tracks[0].clips[0].start = 0;
            let request: Request = serde_json::from_value(asked).unwrap();
            let mut worker = worker(dir.path());
            worker.plan = Plan::new(project, request, dir.path()).unwrap();
            worker.run().unwrap();
            worker.plan.path.clone()
        };
        // With all three: the SRT and the WebVTT beside it, of the two cues, the second
        // clipped to the end of the range; and the cues in the film itself.
        let every = json!(["srt", "vtt", "embedded"]);
        let film = export(asked("all.mov", Some(every)));
        assert_eq!(film, dir.path().join("all.mov"));
        let subrip = std::fs::read_to_string(dir.path().join("all.srt")).unwrap();
        assert_eq!(
            subrip,
            "1\r\n00:00:00,000 --> 00:00:00,080\r\nFirst & <\u{2060}foremost>\r\n\r\n\
             2\r\n00:00:00,120 --> 00:00:00,160\r\nSecond\r\nline\r\n\r\n"
        );
        let webvtt = std::fs::read_to_string(dir.path().join("all.vtt")).unwrap();
        assert_eq!(
            webvtt,
            "WEBVTT\n\n1\n00:00:00.000 --> 00:00:00.080\nFirst &amp; &lt;foremost&gt;\n\n\
             2\n00:00:00.120 --> 00:00:00.160\nSecond\nline\n\n"
        );
        let has = |path: &Path, text: &str| {
            let bytes = std::fs::read(path).unwrap();
            bytes
                .windows(text.len())
                .any(|window| window == text.as_bytes())
        };
        assert!(has(&film, "First & <foremost>") && has(&film, "Second\nline"));
        // Its picture is the same film: four frames of 64 × 36.
        let (picture, frames) = first_frame(&film);
        assert_eq!((picture.width, picture.height, frames), (64, 36, 4));
        // Left out, the SRT alone, as it always was, and no cue in the film; with WebVTT
        // alone, no SRT.
        let film = export(asked("plain.mov", None));
        let beside = |leaf: &str| std::fs::read_to_string(dir.path().join(leaf)).unwrap();
        assert_eq!(beside("plain.srt"), subrip);
        assert!(!dir.path().join("plain.vtt").exists());
        assert!(!has(&film, "Second\nline"));
        export(asked("web.mov", Some(json!(["vtt"]))));
        assert_eq!(beside("web.vtt"), webvtt);
        assert!(!dir.path().join("web.srt").exists());
    }

    /// A film of another rate than its timeline's lasts as long: it has as many frames as
    /// last as long as the range, each showing the timeline at its own time, the nearest frame
    /// or the two about it; and its sound is that of the range, taken by the time of its frames.
    #[test]
    #[allow(clippy::too_many_lines, reason = "each rate, then each refusal")]
    fn a_film_of_another_rate_shows_the_timeline_at_the_time_of_each_of_its_frames() {
        let rate = |num, den| clavilux_model::Rate { num, den };
        let retimed = |from, to, conversion| Retimed {
            from,
            to,
            conversion,
        };
        let alone = |frame| Shown { frame, next: None };
        // 25 to 50: each frame of the timeline twice, or every other frame half way.
        let doubled = retimed(rate(25, 1), rate(50, 1), RateConversion::Nearest);
        assert_eq!(doubled.frames(100), 200);
        let nearest: Vec<i64> = (0..6).map(|n| doubled.shown(n, 100).frame).collect();
        assert_eq!(nearest, [0, 1, 1, 2, 2, 3]);
        assert_eq!(doubled.shown(199, 100), alone(99));
        let mixed = retimed(rate(25, 1), rate(50, 1), RateConversion::Blend);
        assert_eq!(mixed.shown(0, 100), alone(0));
        let between = |frame, weight, flow| Shown {
            frame,
            next: Some(Next {
                frame: frame + 1,
                weight,
                flow,
            }),
        };
        assert_eq!(mixed.shown(1, 100), between(0, 0.5, false));
        assert_eq!(mixed.shown(2, 100), alone(1));
        // Beyond the last frame there is none to mix with.
        assert_eq!(mixed.shown(199, 100), alone(99));
        let moved = retimed(rate(25, 1), rate(50, 1), RateConversion::Flow);
        assert_eq!(moved.shown(3, 100), between(1, 0.5, true));
        // 50 to 25: every other frame, whatever the way.
        for conversion in [RateConversion::Nearest, RateConversion::Blend] {
            let halved = retimed(rate(50, 1), rate(25, 1), conversion);
            assert_eq!(halved.frames(100), 50);
            assert_eq!(halved.shown(7, 100), alone(14), "{conversion:?}");
        }
        // 24 to 30000/1001: 5 seconds are 120 frames, and 150 of the film (149.85, to the
        // nearest); frame 5 of the film is 4.004 frames in.
        let ntsc = retimed(rate(24, 1), rate(30000, 1001), RateConversion::Blend);
        assert_eq!(ntsc.frames(120), 150);
        let fifth = ntsc.shown(5, 120);
        assert_eq!(fifth.frame, 4);
        let weight = fifth.next.unwrap().weight;
        assert!((weight - 0.004).abs() < 1e-6, "{weight}");
        // A film is a frame long at the least; cues and the like are counted to the nearest.
        assert_eq!(
            retimed(rate(60, 1), rate(1, 1), RateConversion::Nearest).frames(10),
            1
        );
        assert_eq!(doubled.at_rate(3), 6);
        assert_eq!(ntsc.at_rate(1), 1);

        // The plan: the rate of the film is the one asked for, and the range is the timeline's.
        let dir = tempfile::tempdir().unwrap();
        let asked = |leaf: &str, more: serde_json::Value| {
            let mut asked = json!({"timeline": "t1", "path": dir.path().join(leaf),
                "codec": "prores", "quality": "small"});
            for (field, value) in more.as_object().unwrap() {
                asked[field] = value.clone();
            }
            asked
        };
        let plan = |asked: serde_json::Value| {
            let request: Request = serde_json::from_value(asked).unwrap();
            Plan::new(half_orange(), request, dir.path())
        };
        let reason = |asked: serde_json::Value| match plan(asked) {
            Ok(_) => "taken".to_owned(),
            Err(fault) => {
                assert_eq!(fault.code, rpc::INVALID_PARAMS);
                fault.data.map_or_else(
                    || "refused".to_owned(),
                    |data| data["reason"].as_str().unwrap().to_owned(),
                )
            }
        };
        // The timeline of half_orange lasts 6 frames at 25 a second.
        let Ok(faster) = plan(asked(
            "a.mov",
            json!({"rate": {"num": 50, "den": 1}, "rate_conversion": "flow"}),
        )) else {
            panic!("a film at 50 frames a second");
        };
        assert_eq!(faster.video.unwrap().rate, rate(50, 1));
        assert_eq!((faster.range.clone(), faster.frames()), (0..6, 12));
        assert_eq!(
            faster.retimed,
            Some(retimed(rate(25, 1), rate(50, 1), RateConversion::Flow))
        );
        assert_eq!(faster.shown(3), between(1, 0.5, true));
        // Its sound: 48000 samples a second, 960 to a frame of the film, and all of the range
        // (6 frames of the timeline, 11520 samples) with its last.
        let timeline = &faster.project.timelines[faster.timeline];
        assert_eq!(faster.sample_after(timeline, 1, 48_000), Ok(960));
        assert_eq!(faster.sample_after(timeline, 11, 48_000), Ok(10_560));
        assert_eq!(faster.sample_after(timeline, 12, 48_000), Ok(11_520));
        // Left out, the nearest; the rate of the timeline itself converts nothing, however it
        // is written, and the film is planned as it always was.
        let Ok(slower) = plan(asked("a.mov", json!({"rate": {"num": 24000, "den": 1001}}))) else {
            panic!("a film at 23.976 frames a second");
        };
        assert_eq!(slower.retimed.unwrap().conversion, RateConversion::Nearest);
        let Ok(same) = plan(asked(
            "a.mov",
            json!({"rate": {"num": 50, "den": 2}, "rate_conversion": "blend"}),
        )) else {
            panic!("a film at the rate of its timeline");
        };
        assert_eq!((same.retimed, same.frames()), (None, 6));
        assert_eq!(same.video.unwrap().rate, rate(25, 1));
        assert_eq!(same.shown(4), alone(4));
        assert_eq!(same.sample_after(timeline, 3, 48_000), Ok(5760));
        // What cannot be: a way without a rate, a rate beyond 1 to 240, one that MXF has not;
        // and the sound alone has no frames to count.
        for (leaf, more, said) in [
            ("a.mov", json!({"rate_conversion": "blend"}), "frame_rate"),
            ("a.mov", json!({"rate": {"num": 1, "den": 2}}), "frame_rate"),
            (
                "a.mov",
                json!({"rate": {"num": 241, "den": 1}}),
                "frame_rate",
            ),
            ("a.mov", json!({"rate": {"num": 240, "den": 1}}), "taken"),
            (
                "a.mxf",
                json!({"codec": "dnxhr", "rate": {"num": 15, "den": 1},
                "size": {"width": 256, "height": 144}}),
                "frame_rate",
            ),
            (
                "a.mxf",
                json!({"codec": "dnxhr", "rate": {"num": 30, "den": 1},
                "size": {"width": 256, "height": 144}}),
                "taken",
            ),
        ] {
            assert_eq!(reason(asked(leaf, more.clone())), said, "{leaf}: {more}");
        }
        let unread = serde_json::from_value::<Request>(asked("a.mov", json!({"rate": 50})));
        assert!(unread.is_err());
        let zero = asked("a.mov", json!({"rate": {"num": 0, "den": 1}}));
        assert!(serde_json::from_value::<Request>(zero).is_err());
        let sound = json!({"timeline": "t1", "path": dir.path().join("a.wav"), "video": null,
            "rate": {"num": 50, "den": 1}});
        assert_eq!(reason(sound), "refused");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// A layer of media of a film of another rate is shown between the picture of its clip at
    /// a frame and the one at the next, as a clip retimed by Frame Blend or Optical Flow is;
    /// what is no media, or shows the same picture at both, keeps its one picture.
    #[test]
    fn a_layer_of_media_is_shown_towards_the_picture_of_its_clip_at_the_next_frame() {
        let project = Project::sample();
        let timeline = &project.timelines[0];
        let media = |layers: &[resolve::Layer]| -> Vec<(String, i64)> {
            layers
                .iter()
                .filter_map(|layer| match &layer.content {
                    resolve::Content::Media { tick, .. } => Some((layer.clip.clone(), *tick)),
                    _ => None,
                })
                .collect()
        };
        let frame = (0..resolve::duration(timeline))
            .find(|frame| {
                let here = media(&resolve::video_at(timeline, &project, *frame));
                let there = media(&resolve::video_at(timeline, &project, frame + 1));
                !here.is_empty()
                    && here
                        .iter()
                        .zip(&there)
                        .all(|(a, b)| a.0 == b.0 && a.1 != b.1)
            })
            .expect("a frame of media in the sample project");
        let mut layers = resolve::video_at(timeline, &project, frame);
        let after = resolve::video_at(timeline, &project, frame + 1);
        let next = Next {
            frame: frame + 1,
            weight: 0.25,
            flow: true,
        };
        towards(&mut layers, &after, next);
        let ticks = media(&after);
        let mut seen = 0;
        for layer in &layers {
            if let resolve::Content::Media { .. } = &layer.content {
                let then = ticks
                    .iter()
                    .find(|(clip, _)| *clip == layer.clip)
                    .unwrap()
                    .1;
                assert_eq!(
                    layer.blend,
                    Some(resolve::Blend {
                        tick: then,
                        weight: 0.25,
                        flow: true
                    })
                );
                seen += 1;
            } else {
                assert_eq!(layer.blend, None);
            }
        }
        assert!(seen > 0);
        // Towards the same frame, every layer shows the same picture there: none is mixed.
        let mut still = resolve::video_at(timeline, &project, frame);
        let same = still.clone();
        towards(&mut still, &same, next);
        assert!(still.iter().all(|layer| layer.blend.is_none()));
    }

    /// What is burned into the picture is drawn over it at the size that it is written at:
    /// the subtitles of the tracks chosen at the frames that their cues cover, a watermark and
    /// a line of data; of a film with a picture and without alpha.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "each refusal, then each thing burned in"
    )]
    fn what_is_burned_in_is_drawn_over_the_picture_at_the_size_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let asked = |leaf: &str, more: serde_json::Value| {
            let mut asked = json!({"timeline": "t1", "path": dir.path().join(leaf),
                "codec": "prores", "quality": "high", "range": {"from": 0, "to": 4},
                "size": {"width": 640, "height": 360}});
            for (field, value) in more.as_object().unwrap() {
                asked[field] = value.clone();
            }
            asked
        };
        let plan = |asked: serde_json::Value| {
            let request: Request = serde_json::from_value(asked).unwrap();
            Plan::new(subtitled(), request, dir.path())
        };
        let reason = |asked: serde_json::Value| match plan(asked) {
            Ok(made) if made.burn.is_some() => "burned".to_owned(),
            Ok(_) => "taken".to_owned(),
            Err(fault) => {
                assert_eq!(fault.code, rpc::INVALID_PARAMS);
                fault.data.map_or_else(
                    || "refused".to_owned(),
                    |data| data["reason"].as_str().unwrap().to_owned(),
                )
            }
        };
        let burned = json!({"subtitle_tracks": ["S1"], "subtitle_formats": ["burned"]});
        let marked = json!({"burn_in": {"watermark": {"text": "DRAFT", "anchor": "center",
            "size": 0.3}}});
        for (leaf, more, said) in [
            ("a.mov", json!({}), "taken"),
            ("a.mov", burned.clone(), "burned"),
            ("a.mov", marked.clone(), "burned"),
            (
                "a.mov",
                json!({"burn_in": {"data": {"timecode": true}}}),
                "burned",
            ),
            ("a.mov", json!({"burn_in": {}}), "taken"),
            ("a.mov", json!({"burn_in": {"data": {}}}), "burn_in"),
            // Nothing is burned into a picture with alpha, or into the sound alone.
            (
                "a.mov",
                json!({"profile": "4444", "alpha": true,
                "burn_in": {"data": {"frame": true}}}),
                "burn_in",
            ),
            (
                "a.mov",
                json!({"subtitle_tracks": ["S1"],
                "subtitle_formats": ["burned", "burned"]}),
                "subtitle_format",
            ),
        ] {
            assert_eq!(reason(asked(leaf, more.clone())), said, "{leaf}: {more}");
        }
        let sound = json!({"timeline": "t1", "path": dir.path().join("a.wav"), "video": null,
            "subtitle_tracks": ["S1"], "subtitle_formats": ["burned"]});
        assert_eq!(reason(sound), "subtitle_format");
        // Burned in, the subtitles are written beside the film only where that is asked too.
        let Ok(both) = plan(asked(
            "a.mov",
            json!({"subtitle_tracks": ["S1"], "subtitle_formats": ["burned", "srt"]}),
        )) else {
            panic!("subtitles burned in and beside the film");
        };
        assert_eq!(both.sidecars.as_slice(), &[srt::Sidecar::Srt][..]);
        assert!(both.burn.is_some() && !both.embed);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        // The pictures of a film of 640 × 360 of the timeline of 64 × 36, its clip from the
        // first frame on: the orange over the left half, black beside it.
        let export = |asked: serde_json::Value| {
            let mut project = subtitled();
            project.timelines[0].tracks[0].clips[0].start = 0;
            let request: Request = serde_json::from_value(asked).unwrap();
            let mut worker = worker(dir.path());
            worker.plan = Plan::new(project, request, dir.path()).unwrap();
            worker.run().unwrap();
            let mut decoder =
                clavilux_media::VideoDecoder::open(&worker.plan.path, Hardware::Off).unwrap();
            let mut pictures: Vec<NativePicture> = Vec::new();
            for frame in 0..4 {
                let raw = decoder.decoded_at(frame).unwrap();
                pictures.push(clavilux_media::Converter::new().native(&raw).unwrap());
            }
            pictures
        };
        // How many pixels of the rows `rows` are white (a luma above 800 of 1023): the orange
        // and the black of the film are neither.
        let white = |picture: &NativePicture, rows: std::ops::Range<u32>| {
            let mut count = 0;
            for y in rows {
                for x in 0..640 {
                    if picture.ycc(x, y)[0] > 800 {
                        count += 1;
                    }
                }
            }
            count
        };
        let unmarked = export(asked("plain.mov", json!({})));
        assert_eq!((unmarked[0].width, unmarked[0].height), (640, 360));
        assert!(unmarked.iter().all(|picture| white(picture, 0..360) == 0));
        // Subtitles: letters a twentieth of the height of the picture of the file (18 pixels,
        // not 2 of a timeline 36 high made larger), in the middle at the bottom, at the frames
        // that a cue covers (0 and 1; and 3), and at no other (2).
        let subtitles = export(asked("subtitles.mov", burned));
        for (number, picture) in subtitles.iter().enumerate() {
            let low = white(picture, 300..350);
            assert_eq!(low > 20, number != 2, "frame {number}: {low}");
            assert_eq!(white(picture, 0..280), 0, "frame {number}");
        }
        // A watermark: letters 0.3 of the height high, in the middle, on every frame.
        let watermark = export(asked("marked.mov", marked));
        for (number, picture) in watermark.iter().enumerate() {
            let middle = white(picture, 130..230);
            assert!(middle > 200, "frame {number}: {middle}");
            assert_eq!(white(picture, 300..360), 0, "frame {number}");
        }
        // The timecode from the start asked for, with its box, in the middle at the bottom;
        // each frame has another number, so the frames differ there.
        let timed = export(asked(
            "timed.mov",
            json!({"start_timecode": "01:00:00:00",
                "burn_in": {"data": {"timecode": true, "size": 0.08}}}),
        ));
        for (number, picture) in timed.iter().enumerate() {
            let low = white(picture, 300..355);
            assert!(low > 50, "frame {number}: {low}");
        }
    }

    /// [`subtitled`] with a clip of blue after the orange on its track (frames 6 to 8), and a
    /// second track of picture, V9, with a clip of white over both.
    fn two_clips_under_white() -> Project {
        use clavilux_model::{Clip, Rgba, Source, Track};
        let mut project = subtitled();
        let timeline = &mut project.timelines[0];
        let blue = Source::Color {
            color: Rgba([0, 0, 255, 255]),
        };
        timeline.tracks[0]
            .clips
            .push(Clip::new("c2", blue, 6, 3).into());
        let white = Source::Color {
            color: Rgba([255, 255, 255, 255]),
        };
        let mut over = Track::new("V9", TrackKind::Video);
        over.clips = clavilux_model::shared::shared(vec![Clip::new("c9", white, 0, 9)]);
        timeline.tracks.push(over.into());
        project
    }

    /// An export of each clip as a file of its own: a film for each clip of the lowest track
    /// of picture that the range reaches, named after the file asked for and numbered, each
    /// of its clip alone; `render.files` says the files before anything is written; and the
    /// progress says which film it is at, how far all have come, and the files written.
    #[test]
    #[allow(clippy::too_many_lines, reason = "the plan, the files, then the films")]
    fn each_clip_is_rendered_as_a_file_of_its_own_where_the_mode_is_clips() {
        let dir = tempfile::tempdir().unwrap();
        let asked = |leaf: &str, more: serde_json::Value| {
            let mut asked = json!({"timeline": "t1", "path": dir.path().join(leaf),
                "codec": "prores", "quality": "small"});
            for (field, value) in more.as_object().unwrap() {
                asked[field] = value.clone();
            }
            asked
        };
        let request =
            |asked: serde_json::Value| -> Request { serde_json::from_value(asked).unwrap() };
        let reason = |asked: serde_json::Value| match Plan::new(
            two_clips_under_white(),
            request(asked),
            dir.path(),
        ) {
            Ok(_) => "taken".to_owned(),
            Err(fault) => fault.data.map_or_else(
                || "refused".to_owned(),
                |data| data["reason"].as_str().unwrap().to_owned(),
            ),
        };
        let named = |leaves: &[&str]| -> Vec<PathBuf> {
            leaves.iter().map(|leaf| dir.path().join(leaf)).collect()
        };
        // One film, as it always was: the file itself, and the SRT beside it.
        let single = asked("film.mov", json!({"subtitle_tracks": ["S1"]}));
        let plan = Plan::new(two_clips_under_white(), request(single), dir.path()).unwrap();
        assert!(plan.films.is_empty());
        assert_eq!(plan.written, named(&["film.mov", "film.srt"]));
        // Each clip of the lowest track: the orange (frames 2 to 5) and the blue (6 to 8).
        let clips = asked("film.mov", json!({"mode": "clips"}));
        let plan = Plan::new(two_clips_under_white(), request(clips.clone()), dir.path()).unwrap();
        assert_eq!(plan.written, named(&["film_001.mov", "film_002.mov"]));
        let films: Vec<(&str, Range<i64>, &Path)> = plan
            .films
            .iter()
            .map(|film| (film.clip.as_str(), film.range.clone(), film.path.as_path()))
            .collect();
        assert_eq!(
            films,
            [
                ("c1", 2..6, plan.written[0].as_path()),
                ("c2", 6..9, plan.written[1].as_path())
            ]
        );
        // What cannot be: which clips without the mode, the sound alone, subtitles.
        for (more, said) in [
            (json!({"clips": {"handles": 2}}), "clips"),
            (json!({"mode": "single", "clips": {}}), "clips"),
            (json!({"mode": "clips", "subtitle_tracks": ["S1"]}), "clips"),
            (
                json!({"mode": "clips", "clips": {"tracks": ["V8"]}}),
                "clips",
            ),
            (
                json!({"mode": "clips", "clips": {"tracks": ["V9"], "name": "{clip}{index}"}}),
                "taken",
            ),
            (
                json!({"mode": "clips", "range": {"from": 0, "to": 2}}),
                "clips",
            ),
        ] {
            assert_eq!(reason(asked("film.mov", more.clone())), said, "{more}");
        }
        let alone = json!({"timeline": "t1", "path": dir.path().join("film.wav"), "video": null,
            "mode": "clips"});
        assert_eq!(reason(alone), "clips");
        assert!(
            serde_json::from_value::<Request>(asked("a.mov", json!({"mode": "each"}))).is_err()
        );
        // A film that is there is in the way of the export, and not of saying its files.
        std::fs::write(dir.path().join("film_002.mov"), b"kept").unwrap();
        let Err(fault) = Plan::new(two_clips_under_white(), request(clips.clone()), dir.path())
        else {
            panic!("a film in the way");
        };
        assert_eq!(fault.data.unwrap()["reason"], "exists");
        let said = Plan::made(
            two_clips_under_white(),
            request(clips.clone()),
            dir.path(),
            true,
        )
        .map(|plan| plan.written);
        assert_eq!(said.ok(), Some(named(&["film_001.mov", "film_002.mov"])));
        assert_eq!(
            std::fs::read(dir.path().join("film_002.mov")).unwrap(),
            b"kept"
        );
        std::fs::remove_file(dir.path().join("film_002.mov")).unwrap();

        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let told = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&told);
        let mut worker = worker(dir.path());
        worker.notify = Arc::new(move |note| seen.lock().unwrap().push(note.clone()));
        worker.plan = Plan::new(two_clips_under_white(), request(clips), dir.path()).unwrap();
        worker.run_all().unwrap();
        worker.tell("done");
        // The orange alone, its four frames, not the white that lies over it on the timeline;
        // and the blue alone, its three.
        let (orange, frames) = first_frame(&dir.path().join("film_001.mov"));
        assert_eq!(frames, 4);
        assert_codes(&orange, (16, 18), ORANGE, 24);
        assert_codes(&orange, (50, 18), BLACK, 24);
        let (blue, frames) = first_frame(&dir.path().join("film_002.mov"));
        assert_eq!(frames, 3);
        assert_codes(&blue, (16, 18), [127, 960, 471], 24);
        // The last telling: the second film of two, all seven frames, and both files.
        let notes = told.lock().unwrap();
        let last = notes.last().unwrap();
        assert_eq!(
            last["clips"],
            json!({"index": 2, "count": 2, "clip": "c2", "frame": 7,
            "frames": 7})
        );
        assert_eq!(
            last["written"],
            json!(named(&["film_001.mov", "film_002.mov"]))
        );
        assert_eq!(
            (last["frame"].as_i64(), last["frames"].as_i64()),
            (Some(3), Some(3))
        );
        // While the first was written, it was the first, and nothing was written yet.
        let first = notes
            .iter()
            .find(|note| note["clips"]["index"] == 1)
            .unwrap();
        assert_eq!(
            (
                first["clips"]["clip"].as_str(),
                first["written"].as_array().map(Vec::len)
            ),
            (Some("c1"), Some(0))
        );
    }

    #[test]
    fn an_export_says_the_timecode_of_its_first_frame_where_one_is_asked_for() {
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let tracked = |path: &Path| {
            let bytes = std::fs::read(path).unwrap();
            bytes.windows(4).any(|window| window == b"tmcd")
        };
        let mut asked = json!({"timeline": "t1", "path": dir.path().join("plain.mov"),
            "codec": "prores", "quality": "small"});
        // A film that asks for none has no track of timecode, as none ever had.
        assert!(!tracked(&exported_as(dir.path(), &asked)));
        asked["path"] = json!(dir.path().join("timed.mov"));
        asked["start_timecode"] = json!("01:00:00:00");
        let timed = exported_as(dir.path(), &asked);
        assert!(tracked(&timed));
        // Its picture is the same film.
        let (picture, frames) = first_frame(&timed);
        assert_eq!((picture.width, picture.height, frames), (64, 36, 4));
    }

    #[test]
    fn clip_mode_retries_the_requested_codec_and_extension_for_each_film() {
        let dir = tempfile::tempdir().unwrap();
        let mut job = worker(dir.path());
        let request: Request = serde_json::from_value(json!({
            "timeline":"t1", "mode":"clips", "codec":"h264", "quality":"high",
            "path":dir.path().join("cut.mp4"),
        }))
        .unwrap();
        job.plan = Plan::new(two_clips_under_white(), request, dir.path()).unwrap();
        let mut opens = Vec::new();
        job.run_films(|job| {
            let mut files = output::Files::new(false);
            let writer =
                job.writer_with(&mut files, &Tracks::default(), |path, video, tracks| {
                    opens.push(video.codec);
                    no_hardware(path, video, tracks)
                })?;
            drop(writer);
            Ok(())
        })
        .unwrap();
        assert_eq!(
            opens,
            [Codec::H264, Codec::ProRes, Codec::H264, Codec::ProRes]
        );
        assert_eq!(
            job.films.written,
            [
                dir.path().join("cut_001.mov"),
                dir.path().join("cut_002.mov")
            ]
        );
    }

    fn no_hardware(
        path: &Path,
        video: VideoSettings,
        tracks: &Tracks,
    ) -> Result<Writer, MediaError> {
        if video.codec == Codec::ProRes {
            let (tags, plain) = (ColorTags::default(), VideoOptions::default());
            Writer::create_with_tracks(path, video, tracks, &tags, &plain)
        } else {
            Err(MediaError::NoEncoder("no hardware in this test".into()))
        }
    }

    /// A film that the fallback of the system writes (Media Foundation on Windows, VideoToolbox
    /// allowed the processor on macOS), because no encoder of the card opened and none was asked
    /// for by name, says which encoder made it and that it was a fallback; one that an encoder of
    /// the card wrote says its name as libav has it, and no fallback.
    #[test]
    fn a_film_says_which_encoder_made_it_and_whether_it_was_a_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let Some(fallback) = EncoderPath::of(Codec::H264)
            .iter()
            .copied()
            .find(|encoder| encoder.is_fallback())
        else {
            return;
        };
        let name = fallback.encoder_name(Codec::H264).unwrap();
        let (by, what) = if cfg!(windows) {
            ("h264_mf", "Media Foundation (h264_mf)")
        } else {
            (
                "h264_videotoolbox",
                "VideoToolbox of macOS, allowed to encode on the processor (h264_videotoolbox)",
            )
        };
        assert_eq!(name, by);
        let picture = VideoSettings {
            codec: Codec::H264,
            width: 1280,
            height: 720,
            rate: clavilux_model::Rate { num: 25, den: 1 },
            bits: 8,
            quality: Quality::Medium,
        };
        if !clavilux_media::opens(fallback, &picture, &VideoOptions::default()) {
            return;
        }
        let told = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&told);
        let mut worker = worker(dir.path());
        worker.notify = Arc::new(move |note| seen.lock().unwrap().push(note.clone()));
        worker.plan.video = Some(picture);
        let by_the_fallback = |path: &Path, video: VideoSettings, tracks: &Tracks| {
            let (tags, plain) = (ColorTags::default(), VideoOptions::default());
            Writer::create_on_with_tracks(path, fallback, video, tracks, &tags, &plain)
        };
        let mut outputs = output::Files::new(false);
        let writer = worker
            .writer_with(&mut outputs, &Tracks::default(), by_the_fallback)
            .unwrap();
        assert_eq!(worker.encoder.as_deref(), Some(name));
        assert!(worker.fallback);
        let message = worker.message.clone().unwrap();
        assert!(
            message.contains(what) && message.contains("h264"),
            "{message}"
        );
        // The file is the one asked for, not a .mov in its place.
        assert_eq!(worker.plan.path, dir.path().join("film.mp4"));
        drop(writer);
        worker.tell("done");
        let last = told.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last["encoder"], name);
        assert_eq!(last["fallback"], true);
        // Asked for by its name, it is no fallback: it is what was asked for.
        drop(outputs);
        let mut worker = self::worker(dir.path());
        worker.plan.video = Some(picture);
        worker.plan.encoder = EncoderPath::named(name, Codec::H264);
        worker.plan.path = dir.path().join("named.mp4");
        let mut outputs = output::Files::new(false);
        let writer = worker
            .writer_with(&mut outputs, &Tracks::default(), by_the_fallback)
            .unwrap();
        assert_eq!(worker.encoder.as_deref(), Some(name));
        assert!(!worker.fallback && worker.message.is_none());
        drop(writer);
    }

    #[test]
    fn unavailable_hardware_falls_back_to_a_real_prores_mov_with_an_explanation() {
        let dir = tempfile::tempdir().unwrap();
        let mut worker = worker(dir.path());
        let mut outputs = output::Files::new(false);
        let mut writer = worker
            .writer_with(&mut outputs, &Tracks::default(), no_hardware)
            .unwrap();
        assert_eq!(worker.plan.path, dir.path().join("film.mov"));
        assert_eq!(worker.encoder.as_deref(), Some("prores_ks"));
        assert!(worker.fallback);
        assert!(worker.message.as_ref().unwrap().contains("ProRes"));
        assert!(!dir.path().join("film.mp4.part").exists());
        writer
            .video(&Picture {
                width: 64,
                height: 36,
                bits: 8,
                luma: vec![16; 64 * 36],
                chroma: vec![128; 64 * 18],
                luma_stride: 64,
                chroma_stride: 64,
                ..Picture::default()
            })
            .unwrap();
        writer.finish().unwrap();
        outputs.publish().unwrap();
        assert_eq!(
            clavilux_media::probe(&worker.plan.path)
                .unwrap()
                .video
                .unwrap()
                .codec,
            "prores"
        );
        assert!(!dir.path().join("film.mp4").exists());
    }

    #[test]
    fn fallback_does_not_overwrite_a_mov_that_was_not_the_requested_destination() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("film.mov");
        std::fs::write(&path, b"keep existing movie").unwrap();
        let mut worker = worker(dir.path());
        let mut outputs = output::Files::new(false);
        assert!(worker
            .writer_with(&mut outputs, &Tracks::default(), no_hardware)
            .is_err());
        drop(outputs);
        assert_eq!(std::fs::read(&path).unwrap(), b"keep existing movie");
        assert!(!dir.path().join("film.mp4.part").exists());
        assert!(!dir.path().join("film.mov.part").exists());
    }

    /// The parts of an engine of the tests in `dir`, their jobs never run, and hooks attached
    /// to them; with the runtime that the parts hand work to, kept as long as they are.
    fn attached(
        dir: &Path,
    ) -> (
        Arc<crate::video_ai::VideoParts>,
        Hooks,
        tokio::runtime::Runtime,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let playing = Arc::new(AtomicBool::new(false));
        let jobs = Arc::new(crate::video_ai::jobs::VideoJobs::new());
        let parts = crate::video_ai::VideoParts::for_tests(dir, jobs, &runtime, &playing);
        let hooks = Hooks::default();
        hooks.attach(&parts);
        (parts, hooks, runtime)
    }

    /// A grade whose source node has `UltraNR` (video spec §10.5).
    fn denoising() -> clavilux_model::Grade {
        use clavilux_model::grade::ai::{MotionEffects, NrRadius, SpatialMode, SpatialNr};
        corrector(|settings| {
            settings.motion = Some(MotionEffects {
                spatial: Some(SpatialNr {
                    mode: SpatialMode::Ultra,
                    radius: NrRadius::Medium,
                    luma: 40.0,
                    chroma: 40.0,
                    linked: true,
                    blend: 0.0,
                    patch: None,
                }),
            });
        })
    }

    /// A clip retimed by Optical Flow is exported to the bit as it always was, whatever motion
    /// estimation of Standard or Enhanced it has, of its own or of the project (video spec
    /// §0.10, D21): both are today's optical flow, the frame on a picture and the one between
    /// two alike.
    #[test]
    fn an_export_of_standard_or_enhanced_estimation_is_that_of_optical_flow_to_the_bit() {
        use std::hash::{DefaultHasher, Hash, Hasher};

        use clavilux_model::motion::{FrameInterpolation, Motion, MotionEstimation, MotionRange};
        use clavilux_model::retime::RetimeProcess;
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let Some(mut project) = slowed(RetimeProcess::OpticalFlow) else {
            return;
        };
        project.cache.mode = clavilux_model::render_cache::CacheMode::Off;
        let (width, height) = (1920, 1080);
        let hashes = |project: &Project| -> Vec<u64> {
            exported(project, 2, width, height)
                .iter()
                .map(|frame| {
                    let mut hasher = DefaultHasher::new();
                    frame.hash(&mut hasher);
                    hasher.finish()
                })
                .collect()
        };
        let today = hashes(&project);
        for estimation in [
            MotionEstimation::StandardFaster,
            MotionEstimation::StandardBetter,
            MotionEstimation::EnhancedFaster,
            MotionEstimation::EnhancedBetter,
        ] {
            let mut own = project.clone();
            own.timelines[0].tracks[0].clips[0].ai.motion = Some(Motion {
                estimation: Some(estimation),
                range: None,
            });
            assert_eq!(hashes(&own), today, "{estimation:?} of the clip");
            let mut of_project = project.clone();
            of_project.ai.frame_interpolation = FrameInterpolation {
                motion: estimation,
                range: MotionRange::Large,
            };
            assert_eq!(hashes(&of_project), today, "{estimation:?} of the project");
        }
    }

    /// An export draws what Speed Warp shows of a frame between two pictures by making it there
    /// and then (here by a fake run of RIFE, no file of a model) and keeps it in the derived
    /// cache, so that a preview of the frame draws it from there, with no stand-in; and the
    /// source frame that the layer is told to show is the nearer of the two.
    #[test]
    fn an_export_makes_the_in_between_of_speed_warp_there_and_then_and_keeps_it() {
        use clavilux_model::motion::{Motion, MotionEstimation};
        use clavilux_model::retime::RetimeProcess;

        use crate::video_ai::made::speed_warp;
        use crate::video_ai::store::Series;
        let Some(mut project) = slowed(RetimeProcess::OpticalFlow) else {
            return;
        };
        project.cache.mode = clavilux_model::render_cache::CacheMode::Off;
        project.timelines[0].tracks[0].clips[0].ai.motion = Some(Motion {
            estimation: Some(MotionEstimation::SpeedWarpBetter),
            range: None,
        });
        let dir = tempfile::tempdir().unwrap();
        let (parts, hooks, _runtime) = attached(dir.path());
        let _faked = speed_warp::fakes::set(&parts.ai, speed_warp::fakes::flat(0.25));
        let mut sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        sources.set_video(hooks.clone(), Wanted::Export);
        // Frame 1 shows the place 4.5: halfway from picture 4 to picture 5.
        let told = scene_told(&project, &project.timelines[0], 1, &sources).unwrap();
        assert!(!told.provisional);
        assert_eq!(told.sources, [Some(("m1".to_owned(), 5))]);
        let Source::Picture(made, _) = &told.scene.layers[0].source else {
            panic!("the in-between, made");
        };
        assert_eq!(made.format, clavilux_media::PictureFormat::RgbaF16);
        let clip = &project.timelines[0].tracks[0].clips[0];
        let device = parts.ai.device_of(speed_warp::MODEL);
        let id = speed_warp::warp_id(&project, clip, &project.media[0], device);
        let series =
            Series::open(&parts.stores, &id, speed_warp::CHUNK, speed_warp::ENCODING).unwrap();
        assert!(series.has(speed_warp::warp_item(4, 0.5)));
        // A preview of the frame finds it there.
        sources.set_video(hooks, Wanted::Preview);
        let again = scene_told(&project, &project.timelines[0], 1, &sources).unwrap();
        assert!(!again.provisional);
        assert!(matches!(again.scene.layers[0].source, Source::Picture(..)));
    }

    /// A clip cut from a track of another timeline draws the clips of that track through the
    /// seam of what models make: of one with `UltraNR` in force, drawn while the hooks are off,
    /// the picture inside is its stand-in, and the frame is provisional; of one without, it is
    /// drawn as it always was.
    #[test]
    fn a_clip_cut_from_another_timeline_draws_the_clips_inside_through_the_seam_of_models() {
        use clavilux_model::{Clip, Time, Timeline, Track};
        let Some(mut project) = slowed(clavilux_model::retime::RetimeProcess::Nearest) else {
            return;
        };
        let mut inner =
            clavilux_model::Shared::into_inner(project.timelines[0].tracks[0].clips.remove(0));
        inner.grade = denoising();
        let rate = project.timelines[0].rate;
        let mut other = Timeline::new("t9", "Angles", rate);
        (other.width, other.height) = (1280, 720);
        other.tracks = clavilux_model::shared::shared(vec![
            Track::new("V9", TrackKind::Video).with_clips(vec![inner])
        ]);
        project.timelines.push(other.into());
        let begins = Time {
            ticks: 2 * i64::from(rate.den) * 1024,
            scale: rate.num * 1024,
        };
        let nested = Clip::of_nested("c4", "t9", "V9", begins, 0, 10);
        project.timelines[0].tracks[0].clips = clavilux_model::shared::shared(vec![nested]);
        let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {}));
        let told = scene_told(&project, &project.timelines[0], 1, &sources).unwrap();
        assert_eq!(told.clips, ["c4"]);
        // Of a picture made of another timeline, no media and frame is told: its inside is
        // graded by its own clips.
        assert_eq!(told.sources, [None]);
        assert!(
            told.provisional,
            "the denoised picture inside is a stand-in"
        );
        // Without UltraNR inside: as it always was.
        let mut plain = project.clone();
        plain.timelines[1].tracks[0].clips[0].grade = clavilux_model::Grade::default();
        let told = scene_told(&plain, &plain.timelines[0], 1, &sources).unwrap();
        assert!(!told.provisional);
    }
}
