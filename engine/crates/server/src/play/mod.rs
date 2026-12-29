//! Timeline playback: independent track readers, composition and the monitor transport.

mod ahead;
pub(crate) mod audition;
pub(crate) mod cache;
pub(crate) mod camera_raw;
pub(crate) mod mix;
mod multicam;
pub(crate) mod raw_sound;
pub(crate) mod record;
mod sound;
pub(crate) mod sources;
pub(crate) mod timeline;

use std::path::PathBuf;
use std::sync::Arc;

use clavilux_compose::{Compositor, Scene, Target};
use clavilux_model::Project;
use serde::Deserialize;
use serde_json::{json, value::RawValue, Value};
use sha2::{Digest, Sha256};

use crate::gpu::Graphics;
use crate::grading::LutPlaces;
use crate::log::log;
use crate::rpc::{self, Fault};
use crate::scopes::{Scopes, Shown};
use crate::snapshot::Snapshot;
use crate::transport;
use crate::view::{Monitor, Viewer};

pub type Notify = Arc<dyn Fn(&Value) + Send + Sync>;

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Play {
        speed: i32,
    },
    Pause,
    Seek {
        frame: i64,
        scrubbing: bool,
    },
    Step {
        frames: i64,
    },
    Proxies {
        on: bool,
    },
    /// Whether dragging the playhead plays its sound (T18; Timeline › Audio Scrubbing).
    ScrubAudio {
        on: bool,
    },
    /// Whether playing goes round: at the end, or the end of a range, back to its start (Loop,
    /// Ctrl+/, Fairlight, Reference Manual 20, p. 3744).
    Loop {
        on: bool,
    },
    /// Play from `from` forward at speed 1 and stop at `to`, or go round there where Loop is on
    /// (Play In to Out, Alt+/, p. 3745).
    PlayRange {
        from: i64,
        to: i64,
    },
}

#[derive(Deserialize)]
#[serde(tag = "monitor", rename_all = "lowercase", deny_unknown_fields)]
enum Load {
    Source { media: String },
    Timeline { timeline: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Play {
    #[serde(default = "one")]
    speed: i32,
}
fn one() -> i32 {
    1
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Seek {
    frame: i64,
    #[serde(default)]
    scrubbing: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    frames: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proxies {
    on: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayRange {
    from: i64,
    to: i64,
}

/// Removing the required monitor leaves the strict method-specific parameter parser intact.
pub fn monitor_params(
    method: &str,
    params: Option<&RawValue>,
) -> Result<(Monitor, Box<RawValue>), Fault> {
    let mut params: serde_json::Map<String, Value> =
        rpc::params(method, r#"{"monitor":"source"|"timeline", ...}"#, params)?;
    let monitor = params
        .remove("monitor")
        .ok_or_else(|| Fault::params("monitor is required"))?;
    let monitor = serde_json::from_value(monitor)
        .map_err(|_| Fault::params("monitor must be source or timeline"))?;
    Ok((
        monitor,
        serde_json::value::to_raw_value(&params).expect("JSON parameters"),
    ))
}

fn action(method: &str, params: &RawValue) -> Result<Option<Action>, Fault> {
    let action = match method {
        "transport.state" => {
            rpc::no_params(method, Some(params))?;
            return Ok(None);
        }
        "transport.pause" => {
            rpc::no_params(method, Some(params))?;
            Action::Pause
        }
        "transport.play" => {
            let Play { speed } = rpc::params(method, r#"{"speed":1}"#, Some(params))?;
            if speed == 0 || !(-transport::FASTEST..=transport::FASTEST).contains(&speed) {
                return Err(Fault::params(
                    "speed must be a whole number from -8 to 8, other than 0",
                )
                .with_data(json!({"reason":"speed"})));
            }
            Action::Play { speed }
        }
        "transport.seek" => {
            let Seek { frame, scrubbing } =
                rpc::params(method, r#"{"frame":0,"scrubbing":false}"#, Some(params))?;
            Action::Seek { frame, scrubbing }
        }
        "transport.step" => {
            let Step { frames } = rpc::params(method, r#"{"frames":1}"#, Some(params))?;
            Action::Step { frames }
        }
        "transport.proxies" => {
            let Proxies { on } = rpc::params(method, r#"{"on":true}"#, Some(params))?;
            Action::Proxies { on }
        }
        "transport.scrub_audio" => {
            let Proxies { on } = rpc::params(method, r#"{"on":true}"#, Some(params))?;
            Action::ScrubAudio { on }
        }
        "transport.loop" => {
            let Proxies { on } = rpc::params(method, r#"{"on":true}"#, Some(params))?;
            Action::Loop { on }
        }
        "transport.play_range" => {
            let PlayRange { from, to } =
                rpc::params(method, r#"{"from":0,"to":100}"#, Some(params))?;
            if from < 0 || to <= from {
                return Err(Fault::params(
                    "the range of transport.play_range begins at 0 or later and ends after it begins",
                )
                .with_data(json!({"reason":"range"})));
            }
            Action::PlayRange { from, to }
        }
        _ => {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method}"),
            ))
        }
    };
    Ok(Some(action))
}

#[derive(Clone)]
pub struct Transport {
    source: transport::Transport,
    timeline: Option<timeline::Timeline>,
    /// What draws the photo that the timeline monitor shows in place of its timeline
    /// (`viewer.photo`, `crate::photo::monitor`).
    photo: Option<crate::photo::Monitor>,
    graphics: Arc<Graphics>,
    orders: Arc<tokio::sync::Mutex<()>>,
    test_hooks: bool,
    pub(crate) audition: audition::Audition,
    /// The view of the source monitor, where the Multicam Viewer is drawn in its place.
    multicam: multicam::Shown,
}

pub enum Loading {
    Source(transport::Loading),
    Timeline(timeline::Loading),
}

impl Loading {
    pub async fn done(self) -> Result<Value, Fault> {
        match self {
            Self::Source(loading) => Ok(source_status(&loading.done().await?)),
            Self::Timeline(loading) => loading.done().await,
        }
    }
}

fn source_status(status: &transport::Status) -> Value {
    let mut value = json!(status);
    value["monitor"] = json!("source");
    value
}

impl Transport {
    pub async fn window_turn(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.orders.lock().await
    }

    /// The selection of the windows bound on the view of the timeline monitor (`window.bind`):
    /// told to the photo monitor, which draws the controls of the windows of a photo's grade over
    /// the photo that it shows in place of the timeline, and to the timeline's worker. A selection
    /// of a photo's windows is drawn on no frame of the timeline: its worker is not told it, so
    /// that it does not draw its frame again, unseen, at each step of a drag on the photo.
    pub fn window(&self, update: crate::window::Update) {
        let of_photo = update
            .selection
            .as_ref()
            .is_some_and(|selection| selection.photo.is_some());
        if let Some(photo) = &self.photo {
            photo.window(update.clone());
        }
        if let (Some(timeline), false) = (&self.timeline, of_photo) {
            timeline.window(update);
        }
    }

    /// Enqueue synchronously while the caller holds the orders turn and has rechecked State.
    pub fn freeze_at(
        &self,
        timeline: String,
        revision: u64,
        frame: i64,
        capture: u64,
    ) -> Result<tokio::sync::oneshot::Receiver<Result<(), Fault>>, Fault> {
        self.timeline
            .as_ref()
            .ok_or_else(|| crate::window::refused("monitor"))?
            .freeze_at(timeline, revision, frame, capture)
    }

    /// As [`Transport::freeze_at`], of the photo that the timeline monitor shows in place of its
    /// timeline: a photo has no playhead, so its picture is presented again, frozen for capture
    /// `capture`, and the receiver is told once it is handed to the view.
    ///
    /// # Errors
    /// The engine has no photo monitor (headless), or it has stopped (`refused`, `monitor`).
    pub fn freeze_photo(
        &self,
        capture: u64,
    ) -> Result<tokio::sync::oneshot::Receiver<Result<(), Fault>>, Fault> {
        self.photo
            .as_ref()
            .ok_or_else(|| crate::window::refused("monitor"))?
            .freeze(capture)
            .map_err(|_| crate::window::refused("monitor"))
    }
    #[allow(
        clippy::too_many_arguments,
        reason = "what the two monitors are made of, each from the engine"
    )]
    pub fn new(
        headless: bool,
        setup: transport::Setup,
        viewer: &Viewer,
        graphics: Arc<Graphics>,
        luts: LutPlaces,
        notify: Notify,
        again: transport::Again,
        repair: transport::Again,
        scopes: &Scopes,
        photos: crate::photo::Library,
    ) -> Self {
        // A capture is of the timeline monitor's sound (T5, for T6): the source monitor plays
        // on an output of no device that writes nothing, so that it never makes the file anew.
        let source_setup = transport::Setup {
            sound: match &setup.sound {
                crate::audio::Kind::Capture(_) => crate::audio::Kind::Null,
                other => other.clone(),
            },
            ..setup.clone()
        };
        let test_hooks = setup.test_hooks;
        let audition = audition::Audition::new(setup.sound.clone());
        let source = transport::Transport::new(
            headless,
            source_setup,
            viewer.slot(Monitor::Source),
            {
                let notify = Arc::clone(&notify);
                Arc::new(move |status| notify(&source_status(status)))
            },
            again,
            scopes.clone(),
        );
        // Shared by the timeline's worker and the photo monitor: set while a photo is shown in
        // place of the timeline.
        let held = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let timeline = (!headless).then(|| {
            timeline::Timeline::new(
                Arc::clone(&graphics),
                viewer.slot(Monitor::Timeline),
                viewer.frames.clone(),
                notify,
                repair,
                setup.sound,
                luts.clone(),
                scopes.clone(),
                Arc::clone(&held),
            )
        });
        let photo = timeline.as_ref().map(|shown| {
            let shown = shown.clone();
            crate::photo::Monitor::new(crate::photo::monitor::Parts {
                graphics: Arc::clone(&graphics),
                library: photos,
                places: luts,
                view: viewer.slot(Monitor::Timeline),
                frames: viewer.frames.clone(),
                held,
                scopes: scopes.clone(),
                release: Arc::new(move || shown.redraw()),
                page_marks: viewer.page_marks(Monitor::Timeline),
            })
        });
        // A surface or a card lost forgets the frames that the view of the timeline monitor was
        // handed (`Registry::invalidate`): the timeline's frame and the photo shown in its place
        // are each handed to it again.
        if let (Some(shown), Some(photo)) = (&timeline, &photo) {
            let (shown, photo) = (shown.clone(), photo.clone());
            viewer.frames.redraw_on_invalidate(
                Monitor::Timeline,
                Arc::new(move || {
                    shown.redraw();
                    photo.redraw();
                }),
            );
        }
        let multicam = multicam::Shown {
            view: viewer.slot(Monitor::Source),
            held: source.view_held(),
        };
        Self {
            source,
            timeline,
            photo,
            graphics,
            orders: Arc::default(),
            test_hooks,
            audition,
            multicam,
        }
    }

    /// `multicam.viewer`: show the angles of the multicam clip under the playhead of the
    /// timeline monitor as a grid in the view of the source monitor, `side` cells a side, the
    /// page `page` of them, or no longer (`on: false`), and say what it shows (plan C5,
    /// `multicam`). The source monitor shows its own picture again once it is turned off.
    ///
    /// # Errors
    /// The engine is headless (`-32601`), or the params are not what the method takes or the
    /// grid is not of 1 to 3 cells a side, or 4 with `large` (`-32602`, `reason: side`).
    pub async fn multicam(&self, params: Option<&RawValue>) -> Result<Value, Fault> {
        let Some(timeline) = &self.timeline else {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                "there is no method multicam.viewer in a headless engine: it has no monitor",
            ));
        };
        let asked: multicam::Asked = rpc::params(
            "multicam.viewer",
            r#"{"on": true, "side"?: 2, "page"?: 0, "large"?: false}"#,
            params,
        )?;
        if !asked.valid() {
            return Err(Fault::params(
                "a grid is of 1, 2 or 3 cells a side, or 4 where large is true",
            )
            .with_data(serde_json::json!({ "reason": "side" })));
        }
        let told = timeline.multicam(asked, self.multicam.clone()).await?;
        if !asked.on {
            self.source.redraw();
        }
        Ok(json!({ "monitor": "timeline", "multicam": told }))
    }

    pub fn check(&self, method: &str) -> Result<(), Fault> {
        if method == "transport.frame_digest" && self.test_hooks && self.timeline.is_some() {
            Ok(())
        } else if matches!(
            method,
            "transport.scrub_audio" | "transport.loop" | "transport.play_range"
        ) {
            // A method of the timeline monitor (T18, T20b), where there is one.
            self.source.check("transport.state")
        } else {
            self.source.check(method)
        }
    }

    /// `transport.load`, begun: `held` is the project that the monitor is to play, which the
    /// timeline monitor keeps by the pointer that it is shared by, where it is given shared.
    pub fn begin_load(
        &self,
        held: &impl Snapshot,
        revision: u64,
        params: Option<&RawValue>,
    ) -> Result<Loading, Fault> {
        self.check("transport.load")?;
        let project = held.project();
        let load: Load = rpc::params(
            "transport.load",
            r#"{"monitor":"source","media":"m1"} or {"monitor":"timeline","timeline":"t1"}"#,
            params,
        )?;
        match load {
            Load::Source { media } => {
                let found = project
                    .media
                    .iter()
                    .find(|found| found.id == media)
                    .ok_or_else(|| {
                        Fault::params(format!("there is no media {media} in the project"))
                            .with_data(json!({"reason":"missing","media":media}))
                    })?;
                // Camera raw is developed with the settings in force of its media over those of
                // the project, at the size of the first timeline as the timeline monitor shows
                // its own; its proxy is read only where it was developed with those settings.
                let raw = crate::transport::RawLoad {
                    media: crate::raw_frames::settings_in_force(project, found, "")
                        .map(|_| Arc::new(crate::raw_frames::media_in_force(project, found, ""))),
                    shown: project
                        .timelines
                        .first()
                        .map(|timeline| (timeline.width, timeline.height)),
                };
                self.source
                    .begin_load(
                        found,
                        crate::proxy::usable(found)
                            .filter(|_| crate::proxy::current(Some(project), found))
                            .map(|proxy| PathBuf::from(&proxy.path)),
                        project.timelines.first().map(|timeline| timeline.rate),
                        raw,
                    )
                    .map(Loading::Source)
            }
            Load::Timeline { timeline } => {
                if !project.timelines.iter().any(|found| found.id == timeline) {
                    return Err(Fault::params(format!(
                        "there is no timeline {timeline} in the project"
                    ))
                    .with_data(json!({"reason":"missing","timeline":timeline})));
                }
                self.timeline
                    .as_ref()
                    .expect("not headless")
                    .begin_load(revision, held.shared(), timeline)
                    .map(Loading::Timeline)
            }
        }
    }

    pub fn prepare(
        &self,
        method: &str,
        params: Option<&RawValue>,
    ) -> Result<(Value, Order), Fault> {
        self.check(method)?;
        let (monitor, params) = monitor_params(method, params)?;
        let action = action(method, &params)?;
        let playing = matches!(action, Some(Action::Play { .. } | Action::PlayRange { .. }));
        let audible = matches!(
            action,
            Some(
                Action::Play { .. }
                    | Action::PlayRange { .. }
                    | Action::Seek { .. }
                    | Action::Step { .. }
            )
        );
        let (result, target) = match monitor {
            Monitor::Source if matches!(action, Some(Action::ScrubAudio { .. })) => {
                return Err(Fault::params(
                    "transport.scrub_audio is of the timeline monitor: the source monitor plays no sound \
                     while its playhead is dragged",
                )
                .with_data(json!({"reason":"monitor"})));
            }
            Monitor::Source
                if matches!(action, Some(Action::Loop { .. } | Action::PlayRange { .. })) =>
            {
                return Err(Fault::params(format!(
                    "{method} is of the timeline monitor: the source monitor neither loops nor plays a range"
                ))
                .with_data(json!({"reason":"monitor"})));
            }
            Monitor::Source => {
                let (mut result, order) = self.source.prepare(method, Some(&params))?;
                if method == "transport.state" {
                    result["monitor"] = json!("source");
                }
                (result, TargetOrder::Source(Box::new(order)))
            }
            Monitor::Timeline => {
                let timeline = self.timeline.as_ref().expect("not headless");
                if action.as_ref().is_some_and(|action| {
                    !matches!(
                        action,
                        Action::Proxies { .. } | Action::ScrubAudio { .. } | Action::Loop { .. }
                    )
                }) {
                    timeline.check_loaded()?;
                }
                let result = if action.is_none() {
                    timeline.status()
                } else {
                    json!({})
                };
                (result, TargetOrder::Timeline(action))
            }
        };
        Ok((
            result,
            Order {
                transport: self.clone(),
                target,
                playing,
                audible,
            },
        ))
    }

    /// The project changed, and is now `project` at `revision`: the monitors that keep a
    /// project are given the pointer that it is shared by, and none of them a copy of it. The
    /// photo monitor is told whether it shows a photo or not, so that it always knows the
    /// revision of what it has (a tool's commit is drawn once a project of its revision is).
    pub fn project_changed(&self, project: &Arc<Project>, revision: u64) {
        self.audition.project_changed(project);
        self.source.project_changed(project);
        if let Some(timeline) = &self.timeline {
            timeline.project_changed(revision, project);
        }
        if let Some(photo) = &self.photo {
            photo.project_changed(Arc::clone(project), revision);
        }
    }

    /// The pixel store of the project, which the photo monitor reads the marching ants of a
    /// selection from whether a tool is bound or not (photo spec §7.5): given once, as the
    /// engine opens the store.
    pub(crate) fn use_pixels(&self, store: &Arc<clavilux_pixels::Store>) {
        if let Some(photo) = &self.photo {
            photo.use_store(Arc::clone(store));
        }
    }
    /// The render cache that the timeline monitor draws from and writes into, or none
    /// (`cache::Cache`).
    pub(crate) fn use_cache(&self, cache: Option<cache::Cache>) {
        if let Some(timeline) = &self.timeline {
            timeline.use_cache(cache);
        }
    }
    /// The hooks of what models make of pictures and of sound (video spec §7.8), which the
    /// timeline monitor draws its frames, its comparisons and its sound with: given once, as the
    /// engine is made, before the parts are attached to them.
    pub(crate) fn use_video(&self, hooks: &crate::video_ai::Hooks) {
        if let Some(timeline) = &self.timeline {
            timeline.use_video(hooks.clone());
        }
    }
    pub fn proxy_ready(&self, media: &str, path: PathBuf) {
        self.source.proxy_ready(media, path);
        if let Some(timeline) = &self.timeline {
            timeline.proxy_ready(media);
        }
    }
    pub fn redraw(&self, monitor: Monitor) {
        match monitor {
            Monitor::Source => self.source.redraw(),
            Monitor::Timeline => {
                if let Some(timeline) = &self.timeline {
                    timeline.redraw();
                }
                if let Some(photo) = &self.photo {
                    photo.redraw();
                }
            }
        }
    }

    /// The view of the timeline monitor was zoomed, panned or placed: the photo that it shows,
    /// if it shows one, is drawn again as the view now shows it (a frame of the timeline is
    /// laid out by the view alone).
    pub fn view_changed(&self, monitor: Monitor) {
        if monitor == Monitor::Timeline {
            if let Some(photo) = &self.photo {
                photo.view_changed();
            }
        }
    }

    /// The photo that the timeline monitor shows in place of its timeline, if it shows one.
    #[must_use]
    pub fn photo_shown(&self) -> Option<String> {
        self.photo.as_ref().and_then(crate::photo::Monitor::showing)
    }

    /// The photo monitor, where the engine has one (not headless): what a tool of the Photo
    /// page is bound to, and given the pointer through (photo spec §7.9b).
    #[must_use]
    pub fn photo_monitor(&self) -> Option<crate::photo::Monitor> {
        self.photo.clone()
    }

    /// `viewer.photo`: show a photo of `project` on the timeline monitor in place of its
    /// timeline, as it is, uncropped or compared, or the timeline again (`null`); or, with no
    /// `photo`, say what it shows.
    ///
    /// # Errors
    /// The engine is headless (`-32601`), the params are not what the method takes or the photo
    /// is not there (`-32602`), or its picture cannot be read (`-32002`) or drawn (`-32004`).
    pub async fn photo(
        &self,
        project: &Arc<Project>,
        revision: u64,
        params: Option<&RawValue>,
    ) -> Result<Value, Fault> {
        let Some(photo) = &self.photo else {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                "there is no method viewer.photo in a headless engine: it has no monitor",
            ));
        };
        match crate::photo::calls::read_viewer_photo(params)? {
            None => Ok(photo.told()),
            Some((shown, mut how)) => {
                // A preset tried on the photo is read from the library first: one that is not
                // there is refused, and what is shown stays.
                if let Some(tried) = &mut how.tried {
                    let root = crate::photo_presets::root()?;
                    let id = tried.id.clone();
                    let preset =
                        tokio::task::spawn_blocking(move || crate::photo_presets::get(&root, &id))
                            .await
                            .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))??;
                    tried.preset = Some(Arc::new(preset));
                }
                photo
                    .show_revision(shown, Arc::clone(project), how, Some(revision))
                    .await
            }
        }
    }

    pub fn stop(&self) {
        self.audition.cancel(None);
        self.source.stop();
        if let Some(timeline) = &self.timeline {
            timeline.stop();
        }
        if let Some(photo) = &self.photo {
            photo.stop();
        }
    }

    /// Whether either monitor plays now, as its worker last told.
    pub(crate) fn monitors_playing(&self) -> bool {
        self.source.status().playing
            || self
                .timeline
                .as_ref()
                .is_some_and(|timeline| timeline.status()["playing"] == true)
    }

    /// Caller holds the orders turn. Both monitor workers acknowledge that output stopped.
    pub(crate) async fn pause_for_audition(&self) -> Result<(), Fault> {
        self.audition.stopped().await?;
        self.source.pause_for_switch().await?;
        if let Some(timeline) = &self.timeline {
            timeline.pause().await?;
        }
        Ok(())
    }

    /// Tells the timeline monitor an order of the recording of automation (T16).
    ///
    /// # Errors
    /// The engine is headless (`-32601`), or the monitor has stopped.
    pub(crate) fn automation(&self, order: record::Order) -> Result<(), Fault> {
        let Some(timeline) = &self.timeline else {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                "there is no recording of automation in a headless engine: it plays nothing",
            ));
        };
        timeline.automation(order)
    }

    /// What writes a pass of the recording of automation (T16) from now on.
    pub(crate) fn on_record(&self, hook: record::Hook) {
        if let Some(timeline) = &self.timeline {
            let _ = timeline.automation(record::Order::Hook(hook));
        }
    }

    /// Whether the timeline monitor records automation as it plays (T16).
    pub(crate) fn recording(&self) -> bool {
        self.timeline
            .as_ref()
            .is_some_and(|timeline| timeline.status()["recording"] == true)
    }

    /// The frame that the timeline monitor shows, if it shows one: where the render cache is
    /// filled from (`crate::cache_render`).
    pub(crate) fn timeline_frame(&self) -> Option<i64> {
        self.timeline.as_ref()?.status()["frame"].as_i64()
    }

    /// The timeline that the timeline monitor has loaded, if it has one.
    pub fn timeline_loaded(&self) -> Option<String> {
        let status = self.timeline.as_ref()?.status();
        status["timeline"].as_str().map(str::to_owned)
    }

    /// What a monitor shows now, for the scopes to measure.
    ///
    /// # Errors
    /// The engine is headless, or the monitor shows nothing.
    pub async fn shown(&self, monitor: Monitor) -> Result<Shown, Fault> {
        self.source.check("transport.state")?;
        match monitor {
            // The photo shown in place of the timeline, where there is one.
            Monitor::Timeline if self.photo_shown().is_some() => {
                self.photo.as_ref().expect("a photo is shown").shown().await
            }
            Monitor::Timeline => self.timeline.as_ref().expect("not headless").shown().await,
            Monitor::Source => {
                let snapshot = self.source.snapshot().await?;
                Ok(Shown::Picture {
                    picture: snapshot.picture,
                    rotation: snapshot.rotation,
                })
            }
        }
    }

    /// `viewer.wipe`, `viewer.split`: change what the timeline monitor compares its frame with.
    ///
    /// # Errors
    /// The engine is headless, the params are not what the method takes, or what they name
    /// cannot be found or read.
    pub async fn compare(&self, method: &str, params: Option<&RawValue>) -> Result<Value, Fault> {
        let Some(timeline) = &self.timeline else {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method} in a headless engine: it has no monitor"),
            ));
        };
        let change = crate::compare::Change::read(method, params)?;
        timeline.compare(change).await
    }

    /// `still.grab`: the frame that the timeline monitor shows, before it is compared with
    /// anything, and the project and timeline it is of.
    ///
    /// # Errors
    /// The engine is headless, or no timeline is loaded.
    pub async fn original(&self, method: &str) -> Result<crate::stills::Frame, Fault> {
        let Some(timeline) = &self.timeline else {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method} in a headless engine: it has no monitor"),
            ));
        };
        timeline.original().await
    }

    /// `viewer.highlight`: show a Highlight mode on the timeline monitor, or none.
    ///
    /// # Errors
    /// The engine is headless, or the params are not what the method takes.
    pub async fn highlight(&self, params: Option<&RawValue>) -> Result<Value, Fault> {
        let Some(timeline) = &self.timeline else {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                "there is no method viewer.highlight in a headless engine: it has no monitor",
            ));
        };
        let highlight = crate::highlight::Highlight::read(params)?;
        // A mode of a node of a photo's grade, or of the grade of an adjustment layer of it, is
        // the photo monitor's; turned off, it is off of both.
        let of_photo = highlight.as_ref().is_some_and(|highlight| {
            matches!(
                highlight.grade,
                clavilux_model::grade::Target::Photo { .. }
                    | clavilux_model::grade::Target::Layer { .. }
            )
        });
        match (&self.photo, of_photo) {
            (Some(photo), true) => photo.highlight(highlight).await,
            (Some(photo), false) if highlight.is_none() => {
                photo.highlight(None).await?;
                timeline.highlight(None).await
            }
            _ => timeline.highlight(highlight).await,
        }
    }

    /// `viewer.fusion`: show on the timeline monitor the picture of a node of the composition
    /// of a clip, alone (`crate::fusion_view`), or the frame of the timeline again.
    ///
    /// # Errors
    /// The engine is headless (`-32601`); the params are not what the method takes (`-32602`;
    /// of the source monitor, `reason: monitor`); or, of a view that is on, no timeline is
    /// loaded (`-32004`, `not_loaded`), the timeline shown has no such clip (`clip`), the clip
    /// is one of sound (`wrong_track`), or its composition has no such node (`node`).
    pub async fn fusion(&self, params: Option<&RawValue>) -> Result<Value, Fault> {
        let Some(timeline) = &self.timeline else {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                "there is no method viewer.fusion in a headless engine: it has no monitor",
            ));
        };
        let view = crate::fusion_view::View::read(params)?;
        timeline.fusion(view).await
    }

    /// `viewer.bypass`: show the timeline monitor's picture without its grades (Bypass Color,
    /// p. 2987; Shift-D, pp. 504, 550), or with them.
    ///
    /// # Errors
    /// The engine is headless, or the params are not what the method takes (`-32602`; of the
    /// source monitor, `reason: monitor`).
    pub async fn bypass(&self, params: Option<&RawValue>) -> Result<Value, Fault> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Asked {
            on: bool,
            #[serde(default)]
            monitor: Option<Monitor>,
        }
        let Some(timeline) = &self.timeline else {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                "there is no method viewer.bypass in a headless engine: it has no monitor",
            ));
        };
        let asked: Asked = rpc::params(
            "viewer.bypass",
            r#"{"on": true, "monitor"?: "timeline"}"#,
            params,
        )?;
        if asked.monitor == Some(Monitor::Source) {
            return Err(Fault::params(
                "the source monitor shows no grade: Bypass Color is of the timeline monitor",
            )
            .with_data(serde_json::json!({ "reason": "monitor" })));
        }
        // Of the monitor: of a photo that it shows too.
        if let Some(photo) = &self.photo {
            photo.bypass(asked.on);
        }
        timeline.bypass(asked.on).await
    }

    /// `viewer.preview` (a Live Preview of a LUT on a node, p. 3411) and `viewer.lut` (the Color
    /// Viewer LUT on the view or not, p. 672) of the timeline monitor (`crate::viewer_preview`).
    ///
    /// # Errors
    /// The engine is headless, or the params are not what the method takes (`-32602`).
    pub async fn viewer_preview(
        &self,
        method: &str,
        params: Option<&RawValue>,
    ) -> Result<Value, Fault> {
        let Some(timeline) = &self.timeline else {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method} in a headless engine: it has no monitor"),
            ));
        };
        if method == "viewer.lut" {
            let on = crate::viewer_preview::viewer_lut(params)?;
            if let Some(photo) = &self.photo {
                photo.viewer_lut(on);
            }
            return timeline.viewer_lut(on).await;
        }
        let preview = crate::viewer_preview::Preview::read(params)?;
        // A preview on a node of a photo's grade, or of the grade of an adjustment layer of it, is
        // the photo monitor's; turned off, it is off of both.
        let of_photo = preview.as_ref().is_some_and(|preview| {
            matches!(
                preview.grade,
                clavilux_model::grade::Target::Photo { .. }
                    | clavilux_model::grade::Target::Layer { .. }
            )
        });
        match (&self.photo, of_photo) {
            (Some(photo), true) => photo.preview(preview).await,
            (Some(photo), false) if preview.is_none() => {
                photo.preview(None).await?;
                timeline.preview(None).await
            }
            _ => timeline.preview(preview).await,
        }
    }

    pub async fn frame_digest(&self, params: Option<&RawValue>) -> Result<Value, Fault> {
        let method = "transport.frame_digest";
        self.check(method)?;
        let (monitor, params) = monitor_params(method, params)?;
        rpc::no_params(method, Some(&params))?;
        match monitor {
            Monitor::Timeline => self.timeline.as_ref().expect("not headless").digest().await,
            Monitor::Source => {
                let snapshot = self.source.snapshot().await?;
                let graphics = Arc::clone(&self.graphics);
                tokio::task::spawn_blocking(move || {
                    let frame = snapshot.picture.frame;
                    let (width, height) = clavilux_compose::geometry::shown_size(
                        (snapshot.picture.width, snapshot.picture.height),
                        snapshot.rotation,
                    );
                    let gpu = graphics
                        .gpu()
                        .map_err(|error| drawing(&error.to_string()))?;
                    let mut compositor = Compositor::new(Arc::clone(&gpu));
                    let target = Target::preview(&gpu, width, height)
                        .map_err(|error| drawing(&error.to_string()))?;
                    let scene = Scene {
                        width,
                        height,
                        layers: vec![crate::render::picture_layer(
                            snapshot.picture,
                            snapshot.rotation,
                        )],
                        ..Scene::default()
                    };
                    compositor
                        .render(&scene, &target)
                        .map_err(|error| drawing(&error.to_string()))?;
                    digest(&target, Some(frame), Monitor::Source)
                })
                .await
                .map_err(|error| drawing(&error.to_string()))?
            }
        }
    }
}

enum TargetOrder {
    Source(Box<transport::Order>),
    Timeline(Option<Action>),
}
pub struct Order {
    transport: Transport,
    target: TargetOrder,
    playing: bool,
    audible: bool,
}

impl Order {
    /// Serialized across connections. A play command is sent only after the other worker
    /// confirms its pause, including stopping its audio output.
    pub async fn send(self) {
        let _one = self.transport.orders.lock().await;
        if self.audible {
            if let Err(error) = self.transport.audition.stopped().await {
                log("transport_error", &json!({"message":error.message}));
                return;
            }
        }
        if self.playing {
            let paused = match &self.target {
                TargetOrder::Source(_) => {
                    self.transport
                        .timeline
                        .as_ref()
                        .expect("not headless")
                        .pause()
                        .await
                }
                TargetOrder::Timeline(_) => self.transport.source.pause_for_switch().await,
            };
            if let Err(error) = paused {
                log("transport_error", &json!({"message":error.message}));
                return;
            }
        }
        match self.target {
            TargetOrder::Source(order) => order.send(),
            TargetOrder::Timeline(action) => {
                if let Some(action) = action {
                    self.transport
                        .timeline
                        .as_ref()
                        .expect("not headless")
                        .act(action);
                }
            }
        }
    }
}

fn drawing(message: &str) -> Fault {
    Fault::new(rpc::TRANSPORT_FAILED, message).with_data(json!({"reason":"draw"}))
}

/// Only called by --test-hooks: a digest compares whole rendered frames in regression tests.
/// The four top-left RGBA pixels also make colour assertions independent of the digest.
fn digest(target: &Target, frame: Option<i64>, monitor: Monitor) -> Result<Value, Fault> {
    let pixels = target
        .read_rgba()
        .map_err(|error| drawing(&error.to_string()))?;
    let hash = format!("{:x}", Sha256::digest(&pixels));
    let corners: Vec<_> = pixels.as_chunks::<4>().0.iter().take(4).copied().collect();
    let (width, height) = target.size();
    Ok(
        json!({"monitor":monitor,"frame":frame,"width":width,"height":height,"hash":hash,"pixels":corners}),
    )
}
