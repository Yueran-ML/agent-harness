//! The photo that the timeline monitor shows in place of its timeline (`viewer.photo`): on the
//! Photo page, and on the Color page as it grades a photo.
//!
//! A thread of its own draws the photo as the view of the monitor shows it
//! ([`super::geometry::seen`]): the whole photo, at up to twice the size it is seen at, or, where
//! that would be more than twice the view each way (zoomed in), the part of it that is seen and
//! half as much again about it; and hands the view that part of the picture of the photo
//! ([`clavilux_view::View::present_texture_region`]), so that the view lays it out, zooms, pans
//! and maps the pointer by the photo's pixels (or, of a photo longer than 16384 pixels, by those
//! of the photo made 16384 long, [`super::geometry::shown_scale`]). It draws again as the view is
//! zoomed, panned, placed or attached, as the photo or the project changes, and as the card is
//! made again.
//!
//! While a setting is dragged (a change of the project, or of the view, after a picture of the
//! same photo), it draws a draft, from a coarser level of the pyramid of the photo, and the
//! sharp picture once nothing has changed for [`SHARP_AFTER`].
//!
//! While it shows a photo, the timeline monitor hands its view nothing and tells its scopes
//! nothing (the photo monitor is told what the timeline's worker shares, `held`): the scopes
//! measure the photo, drawn whole as the view would show it fitted, and `view.sample` and
//! `scopes.statistics` of the monitor are of it. Once it shows no photo, the view is cleared and
//! the timeline's worker draws its frame again.
//!
//! What a Highlight mode, a Live Preview, Bypass Color and the Color Viewer LUT show of a photo
//! is told to it as to the timeline's worker: a Highlight mode or a Live Preview of a node of the
//! grade of the photo shown, and Bypass Color and the Color Viewer LUT, which are of the monitor.
//!
//! It shows the photo otherwise where it is asked to ([`super::compare`]): uncropped, while the
//! Photo page crops it, so that the page draws the crop box over the whole canvas
//! (`view.overlay`); or compared with a look before it, the two drawn whole and fitted to the
//! view, which is then handed a picture of its own size, and the scopes the photo alone.
//!
//! A tool of the Photo page that is bound on the photo shown (`photo.tool`, photo spec §7) runs
//! on its thread too: the pointer of the view comes to it from the tap of the pointer's sink
//! ([`Monitor::pointer`]), with no round trip through the page; what the tool changes is shown
//! before it is applied, as a pending look that is drawn in place of the version's
//! (`super::pending`); while a stroke goes on, only the parts of the picture that it changed are
//! drawn again, at most every [`STROKE_EVERY`], into a copy of the picture that the view holds
//! (never into that picture itself), and the scopes keep the picture they had until the sharp
//! one. The commit of a stroke is handed to the tool session, which applies it as one step; its
//! pending look goes once a project of that revision is drawn. While a tool is bound, or the
//! photo shown as it is has a selection, the monitor draws the marks of the view itself, the
//! tool's rings and previews and the marching ants of the selection, and gives the view back the
//! page's own marks once it no longer does.
//!
//! Each picture of the photo shown as it is is handed to the view tagged with the frame that it
//! is (`crate::presentation`), as the timeline's worker hands its frames, and with the controls
//! of the windows of the photo's grade that are bound on the view (`window.bind`) drawn over it
//! ([`frames`]): the Window controls of the Color page are drawn and edited on photos as on
//! clips.

mod frames;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use clavilux_compose::grade::{GradeOptions, Look as NodeLook, NoLuts, Prepared, Show};
use clavilux_compose::wipe::Wiper;
use clavilux_compose::{overlay, Gpu, Stage, Target};
use clavilux_model::grade::{Grade, Target as GradeTarget};
use clavilux_model::{Look, Project};
use clavilux_pixels::Store;
use clavilux_view::marks::Marks;
use clavilux_view::{Cursor, Pointer, PointerKind, Region, Viewport};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::oneshot;

use super::compare::{self, Before, Compare, Layout, Made, Shows};
use super::draw::{Drawer, Quality, Request, Showing};
use super::geometry::{self, Area, Framing, Seen};
use super::pending::{Pending, Tint};
use super::stack::{self, LegsMap};
use super::still::{Library, Wanted};
use super::tools::{
    self, Action, Changed, Commit, Tool, ToolContext, ToolRefusal, ToolSink, ToolSpec,
};
use crate::gpu::{Graphics, Subscription};
use crate::grading::LutPlaces;
use crate::highlight::{Highlight, Mode};
use crate::log::log;
use crate::photo::jobs::EngineParts;
use crate::rpc::{self, Fault};
use crate::scopes::{Scopes, Shown};
use crate::view::{Monitor as ViewMonitor, ViewSlot};
use crate::viewer_preview::Preview;

/// How long nothing changes before the sharp picture of a photo is drawn in place of a draft.
pub const SHARP_AFTER: Duration = Duration::from_millis(150);

/// The size that a photo is drawn at for the scopes where no view is attached: as a view of
/// 1920 × 1080 shows it fitted.
const NO_VIEW: (u32, u32) = (1920, 1080);

/// How often at most the changes of a stroke are drawn while it goes on (photo spec §7.6).
pub const STROKE_EVERY: Duration = Duration::from_millis(16);

/// How often the marching ants of a selection move (photo spec §7.5), how far each time in
/// device pixels, and after how far they are where they began: a dash of the view's ants is
/// [`clavilux_view::marks::DASH`] long, light and dark in turn.
const ANTS_EVERY: Duration = Duration::from_millis(120);
const ANTS_STEP: f32 = 1.0;
const ANTS_ROUND: f32 = 8.0;

/// The coarsest level of the pyramid of a selection that the outlines of its ants are found at,
/// however small the photo is seen: the last level of the mips of a tile of the pixel store.
const ANTS_COARSEST: u32 = 8;

/// The most parts of the picture that a partial redraw draws apart: more are drawn as one.
const PARTS_MOST: usize = 8;

/// How many pixels of the level drawn the parts of a partial redraw reach beyond what the stack
/// and the grade of the photo read about each pixel: for the effects of the photo, whose
/// neighbourhoods neither counts here, and the points that each pixel is made of.
const PARTS_MARGIN: u32 = 16;

/// What the monitor shows of a photo, as `viewer.photo` answers it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Told {
    /// The photo shown, or none.
    pub photo: Option<String>,
    /// Of the photo shown: the place of its current version, and its size, in its pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// The pixels of the picture that the view shows, and that the pointer and the viewport are
    /// in, to a pixel of the photo: 1, unless the photo is longer than 16384 pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Whether the picture shown is a draft, the sharp one to follow.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    /// The LUTs that the grade of the photo and the project's Lookup Tables name and that cannot
    /// be read, as the state of the timeline monitor tells those of its timeline (left out where
    /// there are none).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing_luts: Vec<crate::grading::MissingLut>,
    /// Whether the photo is shown uncropped, for the crop tool: its width and height are then
    /// those of the canvas that its crop is a rectangle of (left out where it is not).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub uncropped: bool,
    /// The comparison shown, or none (left out). The view then shows a picture of its own size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compare: Option<Compare>,
    /// The preset of the Photo page tried on the photo, or none (left out).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// Whether some pixels of the layers of the photo cannot be read, and are drawn as their
    /// fill (photo spec §6.4): left out where all can.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub missing_pixels: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Told {
    /// As `viewer.photo` answers it.
    #[must_use]
    pub fn written(&self) -> Value {
        let mut value = json!(self);
        value["monitor"] = json!("timeline");
        value
    }
}

enum Order {
    Show {
        photo: Option<String>,
        project: Arc<Project>,
        shows: Shows,
        revision: Option<u64>,
        reply: oneshot::Sender<Result<Value, Fault>>,
    },
    /// The project changed: the project now, and its revision.
    Project(Arc<Project>, u64),
    /// The view was zoomed, panned, placed or attached: drawn as a draft, then sharp.
    View,
    /// Draw again, sharp: the card was made again.
    Redraw,
    Bypass(bool),
    ViewerLut(bool),
    Highlight(Option<Highlight>, oneshot::Sender<Value>),
    Preview(Option<Preview>, oneshot::Sender<Value>),
    Shown(oneshot::Sender<Result<Shown, Fault>>),
    /// An order of the tool session about the tool bound on the photo shown.
    Tool(ToolOrder),
    /// A pointer of the view, from the tap of the tool bound: the instance of the view, and it.
    Pointer(u64, Pointer),
    /// The pixel store of the project, which the layers drawn and the ants of a selection are
    /// read from.
    Store(Arc<Store>),
    /// The selection of the windows bound on the view (`window.bind`), or none: the controls
    /// drawn over the photo follow it, handed to the view again without a new picture of the
    /// photo where the selection alone changed.
    Window(crate::window::Update),
    /// Hand the view the picture shown again, frozen for capture `capture` of a window control
    /// (a photo has no playhead to freeze), and say so once it is handed.
    Freeze {
        capture: u64,
        reply: oneshot::Sender<Result<(), Fault>>,
    },
    Stop,
}

/// What the tool session asks of the tool bound on the photo shown (photo spec §7.9b). Each reply
/// is what the session answers its method with: `photo.tool` `{binding, kind}`, `photo.tool.set`
/// `{}`, `photo.tool.action` `{phase}`; or the tool's refusal.
pub enum ToolOrder {
    /// Bind the tool of `spec` on photo `photo` as `binding`, in place of the one bound, if any,
    /// telling `sink` what becomes of it; `parts` gives the monitor the store (`parts.pixels`, the
    /// `ToolContext::store`) for the binding.
    Bind {
        binding: u64,
        photo: String,
        spec: ToolSpec,
        sink: Arc<dyn ToolSink>,
        parts: Arc<EngineParts>,
        reply: oneshot::Sender<Result<Value, ToolRefusal>>,
    },
    /// Change the options of the tool bound: only those given change.
    Set {
        binding: u64,
        options: Value,
        reply: oneshot::Sender<Result<Value, ToolRefusal>>,
    },
    /// Do an action of the tool bound: cancel, commit, clear its source or reset.
    Action {
        binding: u64,
        action: Action,
        reply: oneshot::Sender<Result<Value, ToolRefusal>>,
    },
    /// None: whatever is bound. Says `ended` with `reason` through the sink.
    Unbind {
        binding: Option<u64>,
        reason: &'static str,
    },
    /// The commit of a stroke was applied at `revision`, or refused (none).
    Committed { binding: u64, revision: Option<u64> },
}

/// What gives the marks that a page has the view of the timeline monitor draw over its picture
/// (`view.overlay`), as the viewer keeps them ([`crate::view::Viewer::page_marks`]): what the
/// monitor gives the view back once the marks of a tool and the ants of a selection are no
/// longer drawn there. It locks what the viewer keeps them in, which the viewer locks before the
/// view's slot: it is never called while the slot is locked.
pub type PageMarks = Arc<dyn Fn() -> Option<Arc<Marks>> + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn stopped() -> Fault {
    Fault::new(rpc::TRANSPORT_FAILED, "the photo monitor has stopped")
        .with_data(json!({"reason": "failed"}))
}

/// The refusal of what is of a photo while the monitor shows none.
fn no_photo() -> Fault {
    Fault::new(rpc::TRANSPORT_FAILED, "the timeline monitor shows no photo")
        .with_data(json!({"reason": "not_loaded"}))
}

struct Inner {
    inbox: mpsc::Sender<Order>,
    told: Arc<Mutex<Told>>,
    _graphics: Subscription,
}

/// The photo monitor: what draws the photo that the timeline monitor shows.
#[derive(Clone)]
pub struct Monitor(Arc<Inner>);

/// What the photo monitor is made of.
pub struct Parts {
    pub graphics: Arc<Graphics>,
    pub library: Library,
    pub places: LutPlaces,
    /// The view of the timeline monitor.
    pub view: ViewSlot,
    /// Where the frames handed to that view are registered, shared with the timeline's worker
    /// (`viewer.frames`).
    pub frames: crate::presentation::Registry,
    /// Shared with the timeline's worker: set while a photo is shown, when it hands its view
    /// nothing and tells its scopes nothing.
    pub held: Arc<AtomicBool>,
    pub scopes: Scopes,
    /// Told once no photo is shown, for the timeline's worker to draw its frame again.
    pub release: Arc<dyn Fn() + Send + Sync>,
    /// The marks that a page has the view draw, given back to it once those of a tool are done.
    pub page_marks: PageMarks,
}

impl Monitor {
    /// The photo monitor, its thread started.
    #[must_use]
    pub fn new(parts: Parts) -> Monitor {
        let (inbox, received) = mpsc::channel();
        let subscription = parts.graphics.subscribe({
            let inbox = Mutex::new(inbox.clone());
            move |_| {
                let _ = lock(&inbox).send(Order::Redraw);
            }
        });
        let told = Arc::new(Mutex::new(Told::default()));
        let worker = Worker::new(parts, received, Arc::clone(&told));
        if let Err(error) = std::thread::Builder::new()
            .name("clavilux-photo".into())
            .spawn(move || worker.run())
        {
            log(
                "transport_error",
                &json!({"monitor": "photo", "message": error.to_string()}),
            );
        }
        Monitor(Arc::new(Inner {
            inbox,
            told,
            _graphics: subscription,
        }))
    }

    fn send(&self, order: Order) -> Result<(), Fault> {
        self.0.inbox.send(order).map_err(|_| stopped())
    }

    /// The photo shown, if one is.
    #[must_use]
    pub fn showing(&self) -> Option<String> {
        lock(&self.0.told).photo.clone()
    }

    /// What it shows, as `viewer.photo` answers it.
    #[must_use]
    pub fn told(&self) -> Value {
        lock(&self.0.told).written()
    }

    /// As [`Self::show_as`], the photo shown as it is. The server asks through
    /// [`Self::show_as`]; the tests here.
    ///
    /// # Errors
    /// As [`Self::show_as`].
    #[cfg(test)]
    pub async fn show(&self, photo: Option<String>, project: Arc<Project>) -> Result<Value, Fault> {
        self.show_as(photo, project, Shows::default()).await
    }

    /// Show photo `photo` of `project` (none: no photo, the timeline again) as `shows` asks,
    /// uncropped or compared, and give what it shows then, once it is drawn.
    ///
    /// # Errors
    /// The photo is not there (`-32602`), or has no version to compare with (`-32602`,
    /// `version`): the request is refused and the photo shown before stays. Its picture
    /// cannot be read (`-32002`) or drawn (`-32004`): nothing is shown then; or the monitor
    /// has stopped.
    #[cfg(test)]
    pub async fn show_as(
        &self,
        photo: Option<String>,
        project: Arc<Project>,
        shows: Shows,
    ) -> Result<Value, Fault> {
        self.show_revision(photo, project, shows, None).await
    }

    pub async fn show_revision(
        &self,
        photo: Option<String>,
        project: Arc<Project>,
        shows: Shows,
        revision: Option<u64>,
    ) -> Result<Value, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Order::Show {
            revision,
            photo,
            project,
            shows,
            reply,
        })?;
        receiver.await.map_err(|_| stopped())?
    }

    /// The project changed, and is now `project` at `revision`: told whether a photo is shown or
    /// not, so that the monitor always knows the revision of the project that it has.
    pub fn project_changed(&self, project: Arc<Project>, revision: u64) {
        let _ = self.send(Order::Project(project, revision));
    }

    /// An order of the tool session about the tool bound on the photo shown (photo spec §7.9b).
    ///
    /// # Errors
    /// The monitor has stopped.
    pub fn tool(&self, order: ToolOrder) -> Result<(), Fault> {
        self.send(Order::Tool(order))
    }

    /// A pointer of the view of the timeline monitor, of its view `instance`: from the tap of the
    /// pointer's sink (photo spec §7.3), for the tool bound. It never blocks.
    pub fn pointer(&self, instance: u64, pointer: &Pointer) {
        let _ = self.send(Order::Pointer(instance, *pointer));
    }

    /// The pixel store of the project, which the layers of its photos and the marching ants of a
    /// selection are read from whether a tool is bound or not (a binding gives it too).
    pub fn use_store(&self, store: Arc<Store>) {
        let _ = self.send(Order::Store(store));
    }

    /// The view was zoomed, panned, placed or attached.
    pub fn view_changed(&self) {
        let _ = self.send(Order::View);
    }

    /// Draw again, sharp.
    pub fn redraw(&self) {
        let _ = self.send(Order::Redraw);
    }

    /// Show the photo without its grade (Bypass Color), or with it.
    pub fn bypass(&self, on: bool) {
        let _ = self.send(Order::Bypass(on));
    }

    /// Show the photo through the Color Viewer LUT, or not.
    pub fn viewer_lut(&self, on: bool) {
        let _ = self.send(Order::ViewerLut(on));
    }

    /// Show a Highlight mode of a node of the grade of the photo, or none; give the mode shown.
    ///
    /// # Errors
    /// The monitor has stopped.
    pub async fn highlight(&self, highlight: Option<Highlight>) -> Result<Value, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Order::Highlight(highlight, reply))?;
        receiver.await.map_err(|_| stopped())
    }

    /// Show a Live Preview of a LUT on a node of the grade of the photo, or none; give the
    /// preview shown.
    ///
    /// # Errors
    /// The monitor has stopped.
    pub async fn preview(&self, preview: Option<Preview>) -> Result<Value, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Order::Preview(preview, reply))?;
        receiver.await.map_err(|_| stopped())
    }

    /// The photo as the scopes measure it: drawn whole.
    ///
    /// # Errors
    /// No photo is shown, or the monitor has stopped.
    pub async fn shown(&self) -> Result<Shown, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Order::Shown(reply))?;
        receiver.await.map_err(|_| stopped())?
    }

    /// The selection of the windows bound on the view changed (`window.bind`, a drag, a project
    /// change, `window.unbind`): the controls drawn over the photo follow it. It never blocks.
    pub fn window(&self, update: crate::window::Update) {
        let _ = self.send(Order::Window(update));
    }

    /// Hand the view the picture of the photo shown again, frozen for capture `capture` of a
    /// window control (`window.input` down on a photo arms so); the receiver is told once it is
    /// handed to the view, or why it is not. It never blocks.
    ///
    /// # Errors
    /// The monitor has stopped.
    pub fn freeze(&self, capture: u64) -> Result<oneshot::Receiver<Result<(), Fault>>, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Order::Freeze { capture, reply })?;
        Ok(receiver)
    }

    /// End its thread.
    pub fn stop(&self) {
        let _ = self.send(Order::Stop);
    }
}

struct Worker {
    inbox: mpsc::Receiver<Order>,
    told: Arc<Mutex<Told>>,
    graphics: Arc<Graphics>,
    library: Library,
    places: LutPlaces,
    view: ViewSlot,
    /// The frames handed to the view and the controls of the windows drawn over them.
    windows: frames::Windows,
    held: Arc<AtomicBool>,
    scopes: Scopes,
    release: Arc<dyn Fn() + Send + Sync>,
    drawer: Option<Drawer>,
    photo: Option<String>,
    project: Option<Arc<Project>>,
    bypass: bool,
    viewer_lut: bool,
    highlight: Option<Highlight>,
    preview: Option<Preview>,
    /// When the sharp picture is drawn in place of the draft shown.
    sharp_at: Option<Instant>,
    full_preview: super::still::FullPreview,
    /// The photo drawn whole, as the scopes measure it.
    current: Option<(Arc<Gpu>, Arc<Target>)>,
    /// The pictures that the Color Viewer LUT is done into for the view.
    viewed: Vec<Arc<Target>>,
    /// The photo whose picture the view shows: a change of it is drawn as a draft.
    shown_photo: Option<String>,
    /// How the photo is shown: as it is, uncropped or compared.
    shows: Shows,
    /// The project with the current version of the photo uncropped, as the look before it, and
    /// with the preset tried on it (by the photo, the preset and the bits of the amount).
    uncropped: Made<String>,
    before: Made<(String, Before)>,
    tried: Made<(String, String, u64)>,
    /// What draws a comparison, and the canvases that it is drawn into.
    wiper: Option<Wiper>,
    compared: Vec<Arc<Target>>,
    /// The revision of the project that it has, as the transport told it (0 until it did).
    revision: u64,
    /// The tool bound on the photo shown, if one is (photo spec §7.9b).
    bound: Option<Bound>,
    /// The staging budget checked between pointer samples; tests use a small value.
    most_staged: u64,
    /// The pending look of a tool, while it shows one (photo spec §6.8, §7.6).
    pended: Option<Pended>,
    /// What the binding displays between strokes, never an edit or a staged set.
    tool_tint: Option<Tint>,
    /// A number that grows with every pending look made (`ToolContext::serial`).
    serial: u64,
    /// The pixel store of the project, which the layers drawn and the ants of a selection are
    /// read from.
    store: Option<Arc<Store>>,
    /// The picture handed to the view last, and what it was drawn of: what a partial redraw
    /// copies and draws over (photo spec §7.6 step 2).
    presented: Option<Presented>,
    /// The targets that the parts of a partial redraw are seen through the Viewer LUT into.
    parts: Vec<Arc<Target>>,
    /// When the changes of a stroke that were held back are drawn, and when they were last.
    stroke_at: Option<Instant>,
    stroked: Option<Instant>,
    /// The marks set on the view last; whether the monitor owns the view's marks (a tool bound,
    /// or the ants of a selection); how far the ants have moved, and when they move next.
    marks: Option<Arc<Marks>>,
    owns_marks: bool,
    ants_phase: f32,
    ants_at: Option<Instant>,
    /// What gives the view back the page's own marks.
    page_marks: PageMarks,
    /// The grade whose neighbourhoods were worked out last, as a stage of its operations.
    graded: Option<(Grade, Stage)>,
}

/// Where a tool is between its strokes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Bound, no stroke under way.
    Idle,
    /// A stroke under way, whose pending look is shown.
    Stroke,
    /// A stroke handed to the tool session to be applied, until it is told that it was applied
    /// or refused; a stroke begun meanwhile is under way all the same (the tool lays it on the
    /// result of the one before).
    Committing,
}

impl Phase {
    /// Its name, as `photo.tool.action` and `photo.tool.state` say it.
    fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Stroke => "stroke",
            Self::Committing => "committing",
        }
    }
}

/// A tool bound on the photo shown (photo spec §7.9b), and where its strokes are.
struct Bound {
    binding: u64,
    photo: String,
    spec: ToolSpec,
    tool: Box<dyn Tool>,
    sink: Arc<dyn ToolSink>,
    /// The pixel store of the project (`EngineParts::pixels`): the tool's `ToolContext::store`.
    store: Arc<Store>,
    phase: Phase,
    /// The revision of the project at the first press of the stroke under way.
    down: Option<u64>,
    /// How many strokes were handed on to be applied, and how many of them the session told
    /// were applied or refused: those are told in the order they were handed on.
    handed: u64,
    landed: u64,
    /// The cursor last shown over the view for it.
    cursor: Option<Cursor>,
    /// A budget commit must land before more pixels are staged. Pointer samples wait here.
    continuation: Option<Continuation>,
    /// A job-ended stroke (Remove) ignores further dragging until the button is released.
    ended_at_budget: bool,
}

/// The boundary of a stroke split by the staging budget, and the input received while it lands.
struct Continuation {
    instance: u64,
    boundary: Pointer,
    handed: u64,
    revision: Option<u64>,
    pointers: VecDeque<(u64, Pointer)>,
}

/// The pending look of a tool (photo spec §6.8), and what of it is yet to be drawn.
struct Pended {
    binding: u64,
    pending: Arc<Pending>,
    /// The rectangles of the picture (picture pixels) that it changed since the picture handed to
    /// the view last; none for all of it.
    dirty: Option<Vec<[f64; 4]>>,
    /// Which of the binding's strokes handed on it is the last look of (its count among them),
    /// once it is: none while its stroke is under way.
    commit: Option<u64>,
    /// The revision that its stroke was applied at: it goes once a project of that revision, or
    /// of a later one, is drawn.
    until: Option<u64>,
}

/// What a picture handed to the view was drawn of, beside the pending look: a partial redraw is
/// made over it only where all of it is as it is now (photo spec §7.6 step 2).
#[derive(Clone, Debug, PartialEq)]
struct Drew {
    photo: String,
    revision: u64,
    viewport: Viewport,
    surface: (u32, u32),
    quality: Quality,
    showing: Showing,
    viewer_lut: bool,
}

/// The picture handed to the view last, and how it was drawn.
struct Presented {
    drew: Drew,
    gpu: Arc<Gpu>,
    /// What the view was handed: it holds it, unchanged, until it is handed another.
    target: Arc<Target>,
    /// The project that it was drawn of, before a preview or a preset tried made another of it.
    project: Arc<Project>,
    /// Pixels of what is drawn to a pixel of the photo, the grid of that size, the area of it
    /// that the picture holds, and where the view lays it.
    scale: f64,
    grid: (u32, u32),
    area: Area,
    region: Region,
    /// Pixels of what is drawn to a pixel of the grid that the view shows.
    seen: f64,
}

/// How the look drawn of a photo is framed, over its grown picture (photo spec §2, §6.1): what a
/// tool's events and marks and the changes of its strokes are mapped by.
struct Framed {
    framing: Framing,
    legs: Option<Arc<LegsMap>>,
    /// The finest and the coarsest levels of the pyramid of its picture.
    finest: u32,
    coarsest: u32,
}

impl Framed {
    /// Where a point of the picture (as it is stored) is on the photo: through the legs map,
    /// then the framing.
    fn output_of_picture(&self, point: (f64, f64)) -> (f64, f64) {
        let grown = self
            .legs
            .as_ref()
            .map_or(point, |legs| legs.grown_of_picture(point));
        self.framing
            .output_of_shown(self.framing.shown_of_stored(grown))
    }

    /// Where a point of the picture is on the grid that the view shows, of a photo shown
    /// `shown_scale` times as large.
    fn grid_of_picture(&self, point: [f64; 2], shown_scale: f64) -> [f64; 2] {
        let (x, y) = self.output_of_picture((point[0], point[1]));
        [x * shown_scale, y * shown_scale]
    }
}

/// What a turn of the worker draws once its orders are taken.
#[derive(Debug, Default)]
struct Turn {
    /// The whole of what the view is shown, at the quality asked: sharp where any asked so.
    whole: Option<Quality>,
    /// Only what the pending look changed, where nothing asks for the whole (§7.6 step 2).
    parts: bool,
    /// The marks of the view made again: the ring moved, a preview changed, the ants marched.
    marks: bool,
    /// The controls of the windows bound to be handed to the view again, and the freezes asked
    /// for captures of window controls, answered once the turn has drawn ([`frames`]).
    overlaid: bool,
    frozen: Vec<oneshot::Sender<Result<(), Fault>>>,
}

impl Turn {
    /// The whole drawn at `quality`, or sharp where it was asked so already.
    fn draw_whole(&mut self, quality: Quality) {
        self.whole = Some(match (self.whole, quality) {
            (Some(Quality::Sharp), _) | (_, Quality::Sharp) => Quality::Sharp,
            _ => Quality::Draft,
        });
    }
}

impl Worker {
    /// What draws for a monitor made of `parts`, taking its orders from `inbox` and saying what
    /// it shows in `told`.
    fn new(parts: Parts, inbox: mpsc::Receiver<Order>, told: Arc<Mutex<Told>>) -> Worker {
        Worker {
            inbox,
            told,
            graphics: parts.graphics,
            library: parts.library,
            places: parts.places,
            view: parts.view,
            windows: frames::Windows::new(parts.frames),
            held: parts.held,
            scopes: parts.scopes,
            release: parts.release,
            drawer: None,
            photo: None,
            project: None,
            bypass: false,
            viewer_lut: true,
            highlight: None,
            preview: None,
            sharp_at: None,
            full_preview: super::still::FullPreview::default(),
            current: None,
            viewed: Vec::new(),
            shown_photo: None,
            shows: Shows::default(),
            uncropped: Made::default(),
            before: Made::default(),
            tried: Made::default(),
            wiper: None,
            compared: Vec::new(),
            revision: 0,
            bound: None,
            most_staged: clavilux_pixels::MOST_STAGED,
            pended: None,
            tool_tint: None,
            serial: 0,
            store: None,
            presented: None,
            parts: Vec::new(),
            stroke_at: None,
            stroked: None,
            marks: None,
            owns_marks: false,
            ants_phase: 0.0,
            ants_at: None,
            page_marks: parts.page_marks,
            graded: None,
        }
    }

    fn run(mut self) {
        loop {
            let first = match self.next_wake() {
                Some(at) => {
                    match self
                        .inbox
                        .recv_timeout(at.saturating_duration_since(Instant::now()))
                    {
                        Ok(order) => Some(order),
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
                None => match self.inbox.recv() {
                    Ok(order) => Some(order),
                    Err(_) => return,
                },
            };
            let mut orders: Vec<Order> = first.into_iter().collect();
            orders.extend(self.inbox.try_iter());
            let mut turn = Turn::default();
            for order in orders {
                if !self.take(order, &mut turn) {
                    return;
                }
            }
            self.due(&mut turn);
            self.finish(turn);
        }
    }

    /// When the worker wakes with no order: to draw the sharp picture in place of a draft, the
    /// changes of a stroke held back, the next step of the ants.
    fn next_wake(&self) -> Option<Instant> {
        let repeat = self
            .bound
            .as_ref()
            .filter(|b| b.down.is_some() && b.continuation.is_none())
            .and_then(|b| b.tool.repeat_at());
        [self.sharp_at, self.stroke_at, self.ants_at, repeat]
            .into_iter()
            .flatten()
            .min()
    }

    /// Take `order`, noting in `turn` what is to be drawn of it: false once the monitor stops.
    #[allow(clippy::too_many_lines, reason = "the orders taken, an arm each")]
    fn take(&mut self, order: Order, turn: &mut Turn) -> bool {
        match order {
            Order::Stop => {
                self.unbind(None, "stopped", turn);
                self.let_go();
                return false;
            }
            Order::Show {
                revision,
                photo,
                project,
                shows,
                reply,
            } => {
                let project = if revision.is_some_and(|rev| rev < self.revision) {
                    self.project.clone().unwrap_or(project)
                } else {
                    if let Some(rev) = revision {
                        self.revision = rev;
                    }
                    project
                };
                let shown = self.show(photo, project, shows, turn);
                let _ = reply.send(shown);
                turn.marks = true;
            }
            Order::Project(project, revision) => {
                if revision < self.revision {
                    return true;
                }
                let gone = self
                    .photo
                    .as_ref()
                    .is_some_and(|photo| !project.photos.iter().any(|found| found.id == *photo));
                // A comparison with a version that is gone ends: the photo as it is.
                if let (Some(photo), Some(compared)) = (&self.photo, self.shows.compare) {
                    if !compare::has(&project, photo, compared.before) {
                        self.shows.compare = None;
                    }
                }
                if let (Some(bound), Some(pending)) = (&self.bound, &mut self.pended) {
                    if bound.spec.kind == "transform" && pending.commit.is_none() {
                        let layer = bound.spec.layer.as_deref().unwrap_or_default();
                        let prior = &pending.pending.look;
                        let fresh = project
                            .photos
                            .iter()
                            .find(|p| p.id == bound.photo)
                            .filter(|p| p.version == pending.pending.version)
                            .and_then(|p| p.current());
                        if let Some(mut look) = fresh.cloned() {
                            let next = look.layers.iter_mut().find(|item| item.id == layer);
                            let shown = prior.layers.iter().find(|item| item.id == layer);
                            if let (Some(next), Some(shown)) = (next, shown) {
                                if let (
                                    clavilux_model::layers::LayerContent::Pixel {
                                        transform, ..
                                    },
                                    clavilux_model::layers::LayerContent::Pixel {
                                        transform: held,
                                        ..
                                    },
                                ) = (&mut next.content, &shown.content)
                                {
                                    *transform = *held;
                                    let copy = Arc::make_mut(&mut pending.pending);
                                    copy.look = look;
                                    self.serial += 1;
                                    copy.serial = self.serial;
                                    copy.dirty = None;
                                    pending.dirty = None;
                                }
                            }
                        }
                    }
                }
                self.project = Some(project);
                self.revision = revision;
                if gone {
                    // The photo shown was taken away: the timeline again.
                    self.let_go();
                } else if self.photo.is_some() {
                    turn.draw_whole(self.interactive());
                }
            }
            Order::View => {
                if self.photo.is_some() {
                    turn.draw_whole(self.interactive());
                }
            }
            Order::Redraw => {
                if self.photo.is_some() {
                    turn.draw_whole(Quality::Sharp);
                }
            }
            Order::Bypass(on) => {
                if self.bypass != on {
                    self.bypass = on;
                    turn.draw_whole(Quality::Sharp);
                }
            }
            Order::ViewerLut(on) => {
                if self.viewer_lut != on {
                    self.viewer_lut = on;
                    turn.draw_whole(Quality::Sharp);
                }
            }
            Order::Highlight(highlight, reply) => {
                if self.highlight != highlight {
                    self.highlight = highlight;
                    turn.draw_whole(Quality::Sharp);
                }
                let _ = reply.send(Highlight::written(self.highlight.as_ref()));
            }
            Order::Preview(preview, reply) => {
                if self.preview != preview {
                    self.preview = preview;
                    turn.draw_whole(Quality::Sharp);
                }
                let _ = reply.send(Preview::written(self.preview.as_ref()));
            }
            Order::Shown(reply) => {
                let _ = reply.send(self.shown());
            }
            Order::Tool(order) => self.tool(order, turn),
            Order::Pointer(instance, pointer) => self.pointer(instance, pointer, turn),
            Order::Store(store) => self.use_store(&store, turn),
            Order::Window(update) => turn.overlaid |= self.take_window(update),
            Order::Freeze { capture, reply } => {
                self.windows.freeze(capture);
                turn.frozen.push(reply);
            }
        }
        self.continue_stroke(turn);
        true
    }

    /// What comes due with no order: the sharp picture in place of a draft, the changes of a
    /// stroke that were held back, the next step of the ants.
    fn due(&mut self, turn: &mut Turn) {
        let now = Instant::now();
        if self
            .bound
            .as_ref()
            .filter(|b| b.down.is_some() && b.continuation.is_none())
            .and_then(|b| b.tool.repeat_at())
            .is_some_and(|at| now >= at)
        {
            match self.with_tool(None, |tool, context| tool.repeat(context)) {
                Ok(Ok(changed)) => self.changed(changed, turn),
                Ok(Err(refused)) => self.refused(&refused, turn),
                Err(_) => self.unbind(None, "tool_unavailable", turn),
            }
        }
        if turn.whole.is_none() && self.sharp_at.is_some_and(|at| now >= at) {
            turn.draw_whole(Quality::Sharp);
        }
        if self.stroke_at.is_some_and(|at| now >= at) {
            self.stroke_at = None;
            turn.parts = true;
        }
        if self.ants_at.is_some_and(|at| now >= at) {
            self.ants_at = None;
            self.ants_phase = (self.ants_phase + ANTS_STEP) % ANTS_ROUND;
            turn.marks = true;
        }
    }

    /// Draw what `turn` asks for, then the marks of the view and the cursor of the tool bound;
    /// and where it handed the view no picture tagged, the controls of the windows taken and the
    /// freezes asked with the one handed last ([`Worker::answer_window`]).
    fn finish(&mut self, mut turn: Turn) {
        self.settle_pending();
        self.refresh_tool_tint(&mut turn);
        let presents = self.windows.presents();
        if self.photo.is_none() {
            self.sharp_at = None;
            self.stroke_at = None;
        } else if let Some(quality) = turn.whole {
            if let Err(error) = self.draw(quality) {
                lock(&self.told).error = Some(error.message.clone());
                log(
                    "transport_error",
                    &json!({"monitor": "photo", "message": error.message}),
                );
                self.sharp_at = None;
            }
        } else if turn.parts {
            self.stroke();
        }
        if turn.marks || turn.parts || turn.whole.is_some() {
            self.mark();
        }
        self.show_cursor();
        self.answer_window(presents, turn.overlaid, turn.frozen);
    }

    /// Draw the changes of a stroke, at most every [`STROKE_EVERY`] (those that come sooner are
    /// held back until then): only the parts of the picture that they changed where that can be,
    /// else the whole, as a draft.
    fn stroke(&mut self) {
        let now = Instant::now();
        if let Some(due) = self
            .stroked
            .map(|at| at + STROKE_EVERY)
            .filter(|due| now < *due)
        {
            if self.stroke_at.is_none() {
                self.stroke_at = Some(due);
            }
            return;
        }
        self.stroked = Some(now);
        self.stroke_at = None;
        let drawn = match self.draw_parts() {
            Ok(true) => Ok(()),
            Ok(false) => self.draw(Quality::Draft),
            Err(error) => {
                log(
                    "transport_error",
                    &json!({"monitor": "photo", "message": error.message}),
                );
                // What the view holds may not be what was handed to it last: all of it again.
                self.presented = None;
                self.draw(Quality::Draft)
            }
        };
        if let Err(error) = drawn {
            lock(&self.told).error = Some(error.message.clone());
            log(
                "transport_error",
                &json!({"monitor": "photo", "message": error.message}),
            );
            self.sharp_at = None;
        }
    }

    /// How a change is drawn: as a draft where the view shows the photo already, so that a
    /// setting dragged follows the pointer; sharp where it shows another.
    fn interactive(&self) -> Quality {
        if self.shown_photo.is_some() && self.shown_photo == self.photo {
            Quality::Draft
        } else {
            Quality::Sharp
        }
    }

    /// Show `photo` of `project` as `shows` asks, or none. A tool bound on another photo ends
    /// (photo spec §7.2: `ended`, reason `photo`).
    fn show(
        &mut self,
        photo: Option<String>,
        project: Arc<Project>,
        shows: Shows,
        turn: &mut Turn,
    ) -> Result<Value, Fault> {
        let there = photo.as_ref().map(|photo| -> Result<(), Fault> {
            super::draw::photo_of(&project, photo)?;
            match shows.compare {
                Some(compared) if !compare::has(&project, photo, compared.before) => {
                    Err(Fault::params(format!(
                        "photo {photo} cannot be compared with {}",
                        match compared.before {
                            Before::Original => "the original image".to_owned(),
                            Before::Version(number) => format!("version {number}"),
                        }
                    ))
                    .with_data(json!({"reason": "version"})))
                }
                _ => Ok(()),
            }
        });
        self.project = Some(project);
        let Some(photo) = photo else {
            self.let_go();
            return Ok(lock(&self.told).written());
        };
        there.unwrap_or(Ok(()))?;
        if self.photo.as_deref() != Some(photo.as_str()) {
            // The tool bound on the photo shown before ends with it.
            self.unbind(None, "photo", turn);
            // What is shown of the grade of another photo is not of this one.
            self.highlight = self
                .highlight
                .take()
                .filter(|highlight| of_photo(&highlight.grade, &photo));
            self.preview = self
                .preview
                .take()
                .filter(|preview| of_photo(&preview.grade, &photo));
        }
        self.photo = Some(photo);
        self.shows = shows;
        self.refresh_tool_tint(turn);
        {
            // Held while the view is locked: the timeline's worker looks under the same lock
            // before it hands the view a frame.
            let _slot = lock(&self.view);
            self.held.store(true, Ordering::SeqCst);
        }
        if let Err(error) = self.draw(Quality::Sharp) {
            self.let_go();
            return Err(error);
        }
        Ok(lock(&self.told).written())
    }

    /// Show no photo: the view cleared, the scopes told nothing, and the timeline's worker told
    /// to draw its frame again. The tool bound on the photo ends (`ended`, reason `photo`), and
    /// the view is given back the page's own marks.
    fn let_go(&mut self) {
        self.unbind(None, "photo", &mut Turn::default());
        self.pended = None;
        self.presented = None;
        self.stroke_at = None;
        let was = self.photo.take().is_some();
        self.mark();
        self.sharp_at = None;
        self.current = None;
        self.shown_photo = None;
        self.windows.forget();
        self.viewed.clear();
        self.shows = Shows::default();
        self.compared.clear();
        *lock(&self.told) = Told::default();
        if !was && !self.held.load(Ordering::SeqCst) {
            return;
        }
        {
            let slot = lock(&self.view);
            if let Some(view) = slot.as_ref() {
                view.clear();
            }
            self.held.store(false, Ordering::SeqCst);
        }
        self.scopes.cleared(ViewMonitor::Timeline);
        (self.release)();
    }

    /// What the scopes measure: the photo drawn whole.
    fn shown(&self) -> Result<Shown, Fault> {
        match (&self.photo, &self.current) {
            (Some(_), Some((gpu, target))) => Ok(Shown::Target {
                gpu: Arc::clone(gpu),
                target: Arc::clone(target),
                frame: 0,
            }),
            _ => Err(no_photo()),
        }
    }

    /// What is shown of the grade of the photo.
    fn showing(&self) -> Showing {
        if self.bypass {
            return Showing::Bypass;
        }
        match &self.highlight {
            Some(highlight) => Showing::Look(NodeLook {
                node: highlight.node.clone(),
                show: if highlight.mode == Mode::Bw {
                    Show::Matte
                } else {
                    Show::Highlight
                },
            }),
            None => Showing::Graded,
        }
    }

    /// Draw the photo shown as the view shows it, hand the view what it shows, and tell the
    /// scopes.
    #[allow(
        clippy::too_many_lines,
        reason = "what the view shows drawn, then the scopes' picture, the view and the state"
    )]
    fn draw(&mut self, quality: Quality) -> Result<(), Fault> {
        let (Some(photo), Some(project)) = (self.photo.clone(), self.project.clone()) else {
            return Ok(());
        };
        let gpu = self.gpu()?;
        self.ensure_drawer_on(&gpu);
        // The pending look of a stroke applied goes as a project of its revision is drawn.
        self.settle_pending();
        // The project as the session holds it, which the frame presented is of, before a Live
        // Preview, the crop tool or a preset tried changes what is drawn.
        let base = Arc::clone(&project);
        // The project as a Live Preview of a node of the photo's grade shows it.
        let project = match &self.preview {
            Some(preview) if of_photo(&preview.grade, &photo) => {
                preview.of(&project).map_or(project, Arc::new)
            }
            _ => project,
        };
        // Uncropped for the crop tool: the whole canvas that the crop is a rectangle of.
        let project = if self.shows.uncropped {
            self.uncropped
                .of(&project, &photo, |made| compare::uncropped(made, &photo))
        } else {
            project
        };
        // With a preset of the Photo page tried on it: as applying it would make it.
        let project = match &self.shows.tried {
            Some(compare::Tried {
                id,
                amount,
                preset: Some(preset),
            }) => self.tried.of(
                &project,
                &(photo.clone(), id.clone(), amount.to_bits()),
                |made| super::calls::previewed(made, &photo, preset, *amount).ok(),
            ),
            _ => project,
        };
        let showing = self.showing();
        let asked = {
            let slot = lock(&self.view);
            slot.as_ref().map(|view| view.geometry())
        };
        if let Some(compared) = self.shows.compare {
            // A comparison is no picture that a partial redraw could draw over.
            self.presented = None;
            let surface = asked.map_or(NO_VIEW, |(_, surface)| surface);
            let surface = (surface.0.max(1), surface.1.max(1));
            return self.draw_compared(&gpu, &project, &photo, compared, quality, showing, surface);
        }
        // The pending look of a tool is drawn in place of the version's, of the photo shown as
        // it is.
        let pending = if self.shows == Shows::default() {
            self.pending_of(&photo)
        } else {
            None
        };
        let drawer = self.drawer.as_mut().expect("made above");
        let output = drawer.output_size(&project, &photo)?;
        let scale = geometry::shown_scale(output);
        let picture = geometry::grid(output, scale);
        let (viewport, surface) = asked.unwrap_or((Viewport::Fit, NO_VIEW));
        let surface = (surface.0.max(1), surface.1.max(1));
        let whole = Seen {
            scale: 1.0,
            area: Area::whole(picture),
        };
        let seen = geometry::seen(picture, surface, viewport).unwrap_or(whole);
        let fitted = geometry::seen(picture, surface, Viewport::Fit).unwrap_or(whole);
        let quality = if quality == Quality::Sharp
            && !drawer.full_ready(
                &mut self.full_preview,
                &project,
                &photo,
                pending.as_deref(),
                scale * seen.scale.max(fitted.scale),
            )? {
            Quality::Draft
        } else {
            quality
        };
        let _turn = self.graphics.draw_turn(true);
        let request = Request {
            photo: photo.clone(),
            scale: scale * seen.scale,
            area: Some(seen.area),
            quality,
            output: super::draw::Output::Shown,
            showing: showing.clone(),
            pending: pending.clone(),
            tint: self.tool_tint.clone(),
        };
        let drawn = drawer.draw(&project, &request)?;
        // The scopes measure the photo whole, as the view shows it fitted; while a stroke is
        // drawn as a draft, they keep the picture they had, to be given one with the sharp
        // picture after it (photo spec §7.6 step 2).
        let stroke = pending.is_some() && quality == Quality::Draft;
        let measured = if stroke {
            None
        } else if drawn.area == Area::whole(drawn.grid) {
            Some(Arc::clone(&drawn.target))
        } else {
            Some(
                drawer
                    .draw(
                        &project,
                        &Request {
                            scale: scale * fitted.scale,
                            area: None,
                            ..request.clone()
                        },
                    )?
                    .target,
            )
        };
        let colour = Arc::clone(drawer.colouring().colour());
        // The Color Viewer LUT, over what the view shows alone.
        let stage = colour.viewer();
        let viewed = if self.viewer_lut && !stage.is_identity() {
            let into = pooled(&mut self.viewed, &gpu, drawn.target.size())?;
            let done = drawer
                .compositor()
                .apply(&stage, &drawn.target, &into)
                .map_err(|error| crate::probe::drawing(&error.to_string()))?;
            if done {
                into
            } else {
                Arc::clone(&drawn.target)
            }
        } else {
            Arc::clone(&drawn.target)
        };
        let output_colour = colour.output();
        let area = drawn.area;
        let per = seen.scale;
        let region = Region {
            picture,
            rect: [
                f64::from(area.x) / per,
                f64::from(area.y) / per,
                f64::from(area.width) / per,
                f64::from(area.height) / per,
            ],
        };
        {
            let slot = lock(&self.view);
            if let Some(view) = slot.as_ref() {
                view.set_content(crate::managed::content(&output_colour));
            }
        }
        // Tagged with the frame that it is, where the photo is shown as it is, and with the
        // controls of the windows bound drawn over it.
        let frame = self.photo_frame(&base, &photo, picture, scale, region.rect);
        if let Err(error) = self
            .windows
            .present(&self.view, &gpu, &viewed, region, frame)
        {
            log(
                "transport_error",
                &json!({"monitor": "photo", "message": error.message}),
            );
        }
        if let Some(measured) = measured {
            self.scopes.signal(ViewMonitor::Timeline, drawn.signal);
            self.scopes.shown(
                ViewMonitor::Timeline,
                Shown::Target {
                    gpu: Arc::clone(&gpu),
                    target: Arc::clone(&measured),
                    frame: 0,
                },
            );
            self.current = Some((Arc::clone(&gpu), measured));
        }
        self.presented = Some(Presented {
            drew: Drew {
                photo: photo.clone(),
                revision: self.revision,
                viewport,
                surface,
                quality,
                showing,
                viewer_lut: self.viewer_lut,
            },
            gpu,
            target: viewed,
            project: base,
            scale: request.scale,
            grid: drawn.grid,
            area,
            region,
            seen: per,
        });
        // What the pending look changed is drawn now: what it changes from here on is drawn
        // next; of a picture drawn without it, all of it.
        if let Some(pended) = &mut self.pended {
            pended.dirty = pending.is_some().then(Vec::new);
        }
        self.shown_photo = Some(photo.clone());
        self.sharp_at = (quality == Quality::Draft).then(|| Instant::now() + SHARP_AFTER);
        self.tell(
            photo,
            &project,
            output,
            picture,
            quality,
            drawn.missing_pixels,
        );
        Ok(())
    }

    /// Draw the photo shown compared with a look before it: the two drawn whole, each fitted
    /// to the view by its own shape, and laid out as asked into a picture of the size of the
    /// view (`surface`), which the view is handed; the scopes measure the photo alone, as
    /// [`Worker::draw`] has them.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "the two pictures drawn, laid out, seen through the Viewer LUT and told, in order"
    )]
    fn draw_compared(
        &mut self,
        gpu: &Arc<Gpu>,
        project: &Arc<Project>,
        photo: &str,
        compared: Compare,
        quality: Quality,
        showing: Showing,
        surface: (u32, u32),
    ) -> Result<(), Fault> {
        let key = (photo.to_owned(), compared.before);
        let before = self.before.of(project, &key, |made| {
            compare::before(made, photo, compared.before)
        });
        // The look before is graded as it is, unless Bypass Color shows no grade of anything.
        let before_showing = if self.bypass {
            Showing::Bypass
        } else {
            Showing::Graded
        };
        let drawer = self.drawer.as_mut().expect("made before");
        let mut quality = quality;
        if quality == Quality::Sharp {
            for side in [project.as_ref(), before.as_ref()] {
                let output = drawer.output_size(side, photo)?;
                let scale = geometry::shown_scale(output);
                let picture = geometry::grid(output, scale);
                let fitted =
                    geometry::seen(picture, surface, Viewport::Fit).map_or(1.0, |seen| seen.scale);
                if !drawer.full_ready(&mut self.full_preview, side, photo, None, scale * fitted)? {
                    quality = Quality::Draft;
                    break;
                }
            }
        }
        let _turn = self.graphics.draw_turn(true);
        // Each drawn whole, at the size that the view fits it at.
        let mut whole = |project: &Project, showing: Showing| {
            let output = drawer.output_size(project, photo)?;
            let scale = geometry::shown_scale(output);
            let picture = geometry::grid(output, scale);
            let fitted =
                geometry::seen(picture, surface, Viewport::Fit).map_or(1.0, |seen| seen.scale);
            let drawn = drawer.draw(
                project,
                &Request {
                    photo: photo.to_owned(),
                    scale: scale * fitted,
                    area: None,
                    quality,
                    output: super::draw::Output::Shown,
                    showing,
                    pending: None,
                    tint: None,
                },
            )?;
            Ok::<_, Fault>((drawn, output, picture))
        };
        let (after, output, picture) = whole(project, showing)?;
        let (earlier, _, _) = whole(&before, before_showing)?;
        let colour = Arc::clone(drawer.colouring().colour());
        if self
            .wiper
            .as_ref()
            .is_none_or(|wiper| !Arc::ptr_eq(wiper.gpu(), gpu))
        {
            self.wiper = Some(Wiper::new(Arc::clone(gpu)));
            self.compared.clear();
        }
        let out = pooled(&mut self.compared, gpu, surface)?;
        let canvases = if compared.layout == Layout::Split {
            [
                pooled(&mut self.compared, gpu, surface)?,
                pooled(&mut self.compared, gpu, surface)?,
            ]
        } else {
            [Arc::clone(&out), Arc::clone(&out)]
        };
        let wiper = self.wiper.as_ref().expect("made above");
        compare::compose(
            wiper,
            compared.layout,
            &earlier.target,
            &after.target,
            [&*canvases[0], &*canvases[1]],
            &out,
        )
        .map_err(|error| crate::probe::drawing(&error.to_string()))?;
        // The Color Viewer LUT, over what the view shows alone.
        let stage = colour.viewer();
        let shown = if self.viewer_lut && !stage.is_identity() {
            let into = pooled(&mut self.viewed, gpu, surface)?;
            let drawer = self.drawer.as_mut().expect("made before");
            let done = drawer
                .compositor()
                .apply(&stage, &out, &into)
                .map_err(|error| crate::probe::drawing(&error.to_string()))?;
            if done {
                into
            } else {
                out
            }
        } else {
            out
        };
        let output_colour = colour.output();
        // A comparison is no frame of the photo: it is handed to the view untagged, and no window
        // is drawn or edited on it.
        self.windows.forget();
        {
            let slot = lock(&self.view);
            if let Some(view) = slot.as_ref() {
                view.set_content(crate::managed::content(&output_colour));
                let region = Region {
                    picture: surface,
                    rect: [0.0, 0.0, f64::from(surface.0), f64::from(surface.1)],
                };
                if let Err(error) = view.present_texture_region(
                    Arc::clone(shown.texture()),
                    Arc::clone(gpu),
                    None,
                    region,
                ) {
                    log(
                        "transport_error",
                        &json!({"monitor": "photo", "message": error.to_string()}),
                    );
                }
            }
        }
        self.scopes.signal(ViewMonitor::Timeline, after.signal);
        self.scopes.shown(
            ViewMonitor::Timeline,
            Shown::Target {
                gpu: Arc::clone(gpu),
                target: Arc::clone(&after.target),
                frame: 0,
            },
        );
        self.current = Some((Arc::clone(gpu), Arc::clone(&after.target)));
        self.shown_photo = Some(photo.to_owned());
        self.sharp_at = (quality == Quality::Draft).then(|| Instant::now() + SHARP_AFTER);
        self.tell(
            photo.to_owned(),
            project,
            output,
            picture,
            quality,
            after.missing_pixels || earlier.missing_pixels,
        );
        Ok(())
    }

    /// Say what is shown of `photo` of `project`, drawn at `output` pixels as a picture of
    /// `picture`, as `viewer.photo` answers it; and whether some of the pixels of its layers could
    /// not be read (`missing_pixels`).
    fn tell(
        &self,
        photo: String,
        project: &Project,
        output: (u32, u32),
        picture: (u32, u32),
        quality: Quality,
        missing_pixels: bool,
    ) {
        let version = project
            .photos
            .iter()
            .find(|found| found.id == photo)
            .map(|found| found.version);
        let missing_luts = self
            .drawer
            .as_ref()
            .map_or_else(Vec::new, |drawer| drawer.colouring().missing());
        *lock(&self.told) = Told {
            photo: Some(photo),
            version,
            width: Some(output.0),
            height: Some(output.1),
            scale: Some(f64::from(picture.0) / f64::from(output.0)),
            draft: quality == Quality::Draft,
            missing_luts,
            uncropped: self.shows.uncropped,
            compare: self.shows.compare,
            preset: self.shows.tried.as_ref().map(|tried| tried.id.clone()),
            missing_pixels,
            error: None,
        };
    }
}

/// The tools of the Photo page (photo spec §7): what the tool session asks, the pointer given to
/// the tool, its pending look and the partial redraws of its strokes, and the marks of the view.
impl Worker {
    /// The card, or why there is none.
    fn gpu(&self) -> Result<Arc<Gpu>, Fault> {
        self.graphics
            .gpu()
            .map_err(|error| crate::probe::drawing(&error.to_string()))
    }

    /// The drawer made where there is none, or where it is of another card than `gpu`: what
    /// was drawn with the other card goes with it.
    fn ensure_drawer_on(&mut self, gpu: &Arc<Gpu>) {
        if self
            .drawer
            .as_ref()
            .is_none_or(|drawer| !Arc::ptr_eq(drawer.gpu(), gpu))
        {
            let mut drawer =
                Drawer::new(Arc::clone(gpu), self.library.clone(), self.places.clone());
            // The layers of the photos that it draws, and the pending looks of the tools, are
            // read from the pixel store of the project.
            if let Some(store) = &self.store {
                drawer.set_pixels(Arc::clone(store));
            }
            self.drawer = Some(drawer);
            self.viewed.clear();
            self.parts.clear();
            self.current = None;
            self.presented = None;
        }
    }

    /// The pixel store of the project from now on: what the ants of a selection are read from,
    /// and the layers of the photos that the drawer draws and the sets that a tool stages
    /// (`Drawer::set_pixels`). A photo shown is drawn again where it is another store than the
    /// one before.
    fn use_store(&mut self, store: &Arc<Store>, turn: &mut Turn) {
        if self
            .store
            .as_ref()
            .is_some_and(|kept| Arc::ptr_eq(kept, store))
        {
            return;
        }
        self.store = Some(Arc::clone(store));
        if let Some(drawer) = &mut self.drawer {
            drawer.set_pixels(Arc::clone(store));
        }
        if self.photo.is_some() {
            turn.draw_whole(Quality::Sharp);
        }
        turn.marks = true;
    }

    /// Whether the photo is shown as it is: neither uncropped nor compared (photo spec §7.5).
    fn as_it_is(&self) -> bool {
        !self.shows.uncropped && self.shows.compare.is_none()
    }

    /// The pending look shown of photo `photo`, if there is one.
    fn pending_of(&self, photo: &str) -> Option<Arc<Pending>> {
        self.pended
            .as_ref()
            .filter(|pended| pended.pending.photo == photo)
            .map(|pended| Arc::clone(&pended.pending))
    }

    /// Whether the look drawn of the photo shown, its pending look or else its version's, has a
    /// selection.
    fn has_selection(&self) -> bool {
        if self.shows.hide_ants {
            return false;
        }
        let (Some(photo), Some(project)) = (&self.photo, &self.project) else {
            return false;
        };
        if let Some(pending) = self.pending_of(photo) {
            return pending.look.selection.is_some();
        }
        current_look(project, photo).is_ok_and(|look| look.selection.is_some())
    }

    /// Whether a pointer of the view of `instance` is of the view attached now (of any, where
    /// none is attached, as in the tests).
    fn of_view(&self, instance: u64) -> bool {
        lock(&self.view)
            .as_ref()
            .is_none_or(|view| view.instance == instance)
    }

    /// Do `work` with what a tool works with (photo spec §7.9b `ToolContext`): the project that
    /// the monitor has and its revision; the look that the tool works on, its pending look while
    /// it shows one, else the version's; the pixel store; the monitor's drawer; how that look is
    /// framed, and its legs map; and the device pixels of the view per picture pixel, by the map
    /// of the presentation that `pointer` was on where one is given.
    ///
    /// # Errors
    /// The monitor has no project, the photo or its version is not there, its picture cannot be
    /// read, or there is no card.
    fn in_context<T>(
        &mut self,
        photo: &str,
        store: &Arc<Store>,
        pointer: Option<&Pointer>,
        work: impl FnOnce(&mut ToolContext<'_>) -> T,
    ) -> Result<T, Fault> {
        let project = self.project.clone().ok_or_else(no_photo)?;
        let pending = self.pending_of(photo);
        let look = match &pending {
            Some(pending) => &pending.look,
            None => current_look(&project, photo)?,
        };
        let framed = framed_of(&self.library, &project, photo, look)?;
        let device_per_picture = self.device_per_picture(pointer, &framed);
        let gpu = self.gpu()?;
        self.ensure_drawer_on(&gpu);
        let drawer = self.drawer.as_mut().expect("made above");
        let mut context = ToolContext {
            photo,
            project: &project,
            revision: self.revision,
            look,
            store,
            drawer,
            framing: &framed.framing,
            legs: framed.legs.as_deref(),
            device_per_picture,
            serial: &mut self.serial,
        };
        Ok(work(&mut context))
    }

    /// Do `work` with the tool bound and what it works with ([`Worker::in_context`]).
    ///
    /// # Errors
    /// No tool is bound, or as [`Worker::in_context`].
    fn with_tool<T>(
        &mut self,
        pointer: Option<&Pointer>,
        work: impl FnOnce(&mut dyn Tool, &mut ToolContext<'_>) -> T,
    ) -> Result<T, Fault> {
        let Some(mut bound) = self.bound.take() else {
            return Err(no_tool());
        };
        let done = self.in_context(&bound.photo, &bound.store, pointer, |context| {
            work(bound.tool.as_mut(), context)
        });
        self.bound = Some(bound);
        done
    }

    /// Refresh the binding's overlay independently of its pending look and undo state.
    fn refresh_tool_tint(&mut self, turn: &mut Turn) {
        let tint = if self.bound.is_some() && self.as_it_is() {
            self.with_tool(None, |tool, context| tool.tint(context))
                .ok()
                .flatten()
        } else {
            None
        };
        if tint != self.tool_tint {
            self.tool_tint = tint;
            if self.photo.is_some() {
                turn.draw_whole(self.interactive());
            }
        }
    }

    /// Device pixels of the view per picture pixel (photo spec §7.4): by the map of the
    /// presentation that `pointer` was on, else of the view's last presentation, else as the
    /// picture handed to the view was drawn; a picture pixel being a pixel of the photo, which
    /// is `shown_scale` pixels of the grid.
    fn device_per_picture(&self, pointer: Option<&Pointer>, framed: &Framed) -> f64 {
        let map = pointer
            .and_then(|pointer| pointer.presentation)
            .and_then(|shown| shown.map)
            .or_else(|| {
                let slot = lock(&self.view);
                slot.as_ref()
                    .and_then(|view| view.presentation())
                    .and_then(|shown| shown.map)
            });
        let per_grid = map.filter(|map| map.picture.0 > 0).map_or_else(
            || self.presented.as_ref().map_or(1.0, |shown| shown.seen),
            |map| f64::from(map.dest[2]) / f64::from(map.picture.0),
        );
        per_grid * geometry::shown_scale(framed.framing.output)
    }

    /// An order of the tool session (photo spec §7.9b).
    fn tool(&mut self, order: ToolOrder, turn: &mut Turn) {
        match order {
            ToolOrder::Bind {
                binding,
                photo,
                spec,
                sink,
                parts,
                reply,
            } => {
                let bound = self.bind(binding, &photo, spec, sink, Arc::clone(&parts.pixels), turn);
                let _ = reply.send(bound);
            }
            ToolOrder::Set {
                binding,
                options,
                reply,
            } => {
                let done = self.ask(binding, turn, |tool, context| {
                    tool.options(context, &options)
                });
                let _ = reply.send(done.map(|()| json!({})));
            }
            ToolOrder::Action {
                binding,
                action,
                reply,
            } => {
                let done = self.ask(binding, turn, |tool, context| tool.action(context, action));
                if done.is_ok() && action == Action::Cancel {
                    self.cancelled(turn);
                }
                let phase = self
                    .bound
                    .as_ref()
                    .map_or("ended", |bound| bound.phase.name());
                let _ = reply.send(done.map(|()| json!({ "phase": phase })));
            }
            ToolOrder::Unbind { binding, reason } => self.unbind(binding, reason, turn),
            ToolOrder::Committed { binding, revision } => {
                self.committed(binding, revision, turn);
            }
        }
    }

    /// Bind the tool of `spec` on photo `photo` as `binding`, telling `sink` what becomes of it,
    /// its pixels in `store`, in place of the tool bound before (which ends: `ended`, reason
    /// `tool`): what `photo.tool` answers, `{binding, kind}`, or why it is not bound.
    fn bind(
        &mut self,
        binding: u64,
        photo: &str,
        spec: ToolSpec,
        sink: Arc<dyn ToolSink>,
        store: Arc<Store>,
        turn: &mut Turn,
    ) -> Result<Value, ToolRefusal> {
        self.unbind(None, "tool", turn);
        if self.photo.as_deref() != Some(photo) {
            return Err(ToolRefusal {
                reason: "photo",
                message: format!("the timeline monitor does not show photo {photo}"),
            });
        }
        self.use_store(&store, turn);
        let tool = self
            .in_context(photo, &store, None, |context| tools::make(&spec, context))
            .map_err(|fault| refusal(&fault))??;
        let kind = spec.kind.clone();
        self.bound = Some(Bound {
            binding,
            photo: photo.to_owned(),
            spec,
            tool,
            sink,
            store,
            phase: Phase::Idle,
            down: None,
            handed: 0,
            landed: 0,
            cursor: None,
            continuation: None,
            ended_at_budget: false,
        });
        turn.marks = true;
        Ok(json!({ "binding": binding, "kind": kind }))
    }

    /// Give the tool bound as `binding` an order of the session (`photo.tool.set`,
    /// `photo.tool.action`): `work` with it and what it works with, and what that changed taken
    /// in.
    fn ask(
        &mut self,
        binding: u64,
        turn: &mut Turn,
        work: impl FnOnce(&mut dyn Tool, &mut ToolContext<'_>) -> Result<Changed, ToolRefusal>,
    ) -> Result<(), ToolRefusal> {
        if self
            .bound
            .as_ref()
            .is_none_or(|bound| bound.binding != binding)
        {
            return Err(ToolRefusal {
                reason: "binding",
                message: format!("no tool is bound as binding {binding}"),
            });
        }
        let changed = self
            .with_tool(None, work)
            .map_err(|fault| refusal(&fault))??;
        self.changed(changed, turn);
        turn.marks = true;
        Ok(())
    }

    /// A pointer of the view of `instance`, from the tap: mapped as the tool bound takes it
    /// (photo spec §7.4) and given to it, on the photo shown as it is. A stroke begun while the
    /// one before is applied is the tool's at once: it lays it on that one's result.
    fn pointer(&mut self, instance: u64, pointer: Pointer, turn: &mut Turn) {
        self.pointer_sample(instance, pointer, turn, true);
    }

    /// Deliver a sample. The synthetic down at a split is checked with the next real sample,
    /// so a budget smaller than one dab cannot repeatedly commit that same boundary forever.
    fn pointer_sample(&mut self, instance: u64, pointer: Pointer, turn: &mut Turn, budget: bool) {
        let given = self.as_it_is()
            && pointer.picture.is_some()
            && pointer.kind != PointerKind::Wheel
            && self.of_view(instance);
        let revision = self.revision;
        let Some(bound) = self.bound.as_mut().filter(|_| given) else {
            return;
        };
        if let Some(continuation) = &mut bound.continuation {
            continuation.pointers.push_back((instance, pointer));
            self.continue_stroke(turn);
            return;
        }
        if pointer.kind == PointerKind::Discard {
            // A stylus replaced a palm contact. A normal Cancel would commit this stroke.
            match self.with_tool(None, |tool, context| tool.action(context, Action::Cancel)) {
                Ok(Ok(changed)) => {
                    self.changed(changed, turn);
                    self.cancelled(turn);
                }
                Ok(Err(why)) => self.refused(&why, turn),
                Err(error) => self.refused(&refusal(&error), turn),
            }
            self.released();
            return;
        }
        if pointer.kind == PointerKind::Down
            && bound.phase == Phase::Committing
            && bound.handed > bound.landed
            && matches!(
                bound.spec.kind.as_str(),
                "heal" | "clone" | "spot_heal" | "blemish"
            )
        {
            bound.continuation = Some(Continuation {
                instance,
                boundary: pointer,
                handed: bound.handed,
                revision: None,
                pointers: VecDeque::from([(instance, pointer)]),
            });
            bound.sink.state(bound.binding, json!({"phase": "stroke"}));
            return;
        }
        if bound.ended_at_budget {
            if matches!(
                pointer.kind,
                PointerKind::Up | PointerKind::Cancel | PointerKind::Down
            ) {
                bound.ended_at_budget = false;
            }
            if pointer.kind != PointerKind::Down {
                return;
            }
        }
        if pointer.kind == PointerKind::Down && bound.down.is_none() {
            bound.down = Some(revision);
            if matches!(bound.spec.kind.as_str(), "marquee" | "lasso" | "patch") {
                bound.phase = Phase::Stroke;
                bound.sink.state(bound.binding, json!({"phase": "stroke"}));
            }
        }
        let target = bound.spec.layer.clone();
        let changed = self.with_tool(Some(&pointer), |tool, context| {
            let event = tools::input::event_of(&pointer, context, target.as_deref());
            tool.pointer(context, &event)
        });
        // The ring of the tool follows the pointer.
        turn.marks = true;
        match changed {
            Ok(Ok(changed)) => self.changed(changed, turn),
            Ok(Err(refused)) => self.refused(&refused, turn),
            Err(error) => self.refused(&refusal(&error), turn),
        }
        if matches!(pointer.kind, PointerKind::Up | PointerKind::Cancel) {
            self.released();
        } else if budget {
            self.limit_stroke(instance, pointer, turn);
        }
    }

    /// End the current stroke once its staged pixels reach the budget. No tool implements its
    /// own limit: lifting the pen produces either a commit, or a single job that ends the drag.
    fn limit_stroke(&mut self, instance: u64, pointer: Pointer, turn: &mut Turn) {
        let over = self.bound.as_ref().is_some_and(|bound| {
            bound.phase == Phase::Stroke && bound.store.staged_bytes() >= self.most_staged
        });
        if !over {
            return;
        }
        let target = self
            .bound
            .as_ref()
            .and_then(|bound| bound.spec.layer.clone());
        let up = Pointer {
            kind: PointerKind::Up,
            button: Some(clavilux_view::Button::Left),
            buttons: 0,
            ..pointer
        };
        let changed = self.with_tool(Some(&up), |tool, context| {
            let event = tools::input::event_of(&up, context, target.as_deref());
            tool.pointer(context, &event)
        });
        match changed {
            Ok(Ok(changed)) => {
                if let Some(bound) = &mut self.bound {
                    if matches!(changed, Changed::Commit(_)) {
                        bound.continuation = Some(Continuation {
                            instance,
                            boundary: pointer,
                            handed: bound.handed + 1,
                            revision: None,
                            pointers: VecDeque::new(),
                        });
                    } else {
                        bound.ended_at_budget = true;
                    }
                }
                self.changed(changed, turn);
            }
            Ok(Err(refused)) => self.refused(&refused, turn),
            Err(error) => self.refused(&refusal(&error), turn),
        }
    }

    /// Resume only after both persistence and the corresponding project have arrived. The
    /// queued pointers retain their pressure and path while the old staged pixels are freed.
    fn continue_stroke(&mut self, turn: &mut Turn) {
        let ready = self.bound.as_ref().is_some_and(|bound| {
            bound.continuation.as_ref().is_some_and(|next| {
                next.revision
                    .is_some_and(|revision| self.revision >= revision)
                    && !next.pointers.is_empty()
            })
        });
        if !ready {
            return;
        }
        self.settle_pending();
        if self
            .bound
            .as_ref()
            .is_some_and(|bound| bound.store.staged_bytes() >= self.most_staged)
        {
            return;
        }
        let mut next = self
            .bound
            .as_mut()
            .and_then(|bound| bound.continuation.take())
            .expect("ready above");
        let first = next.pointers.front().expect("not empty above").1;
        let released_here = matches!(first.kind, PointerKind::Up | PointerKind::Cancel)
            && first.picture == next.boundary.picture;
        if released_here {
            next.pointers.pop_front();
        } else if first.kind != PointerKind::Down {
            let down = Pointer {
                kind: PointerKind::Down,
                button: Some(clavilux_view::Button::Left),
                buttons: 1,
                ..next.boundary
            };
            self.pointer_sample(next.instance, down, turn, false);
        }
        for (instance, pointer) in next.pointers {
            self.pointer(instance, pointer, turn);
        }
    }

    /// After a release: a stroke that left no look of its own under way (a click that changed
    /// nothing, or whose stroke was handed on) is over, and the revision of its press forgotten.
    fn released(&mut self) {
        let under_way = self
            .pended
            .as_ref()
            .filter(|pended| pended.commit.is_none())
            .map(|pended| pended.binding);
        if let Some(bound) = self
            .bound
            .as_mut()
            .filter(|bound| under_way != Some(bound.binding))
        {
            bound.down = None;
            if bound.phase == Phase::Stroke {
                bound.phase = Phase::Idle;
                bound.sink.state(bound.binding, json!({"phase": "idle"}));
            }
        }
    }

    /// What the tool bound changed, taken in.
    fn changed(&mut self, changed: Changed, turn: &mut Turn) {
        match changed {
            Changed::Nothing => {}
            Changed::Marks => turn.marks = true,
            Changed::Source(source) => {
                if let Some(bound) = &self.bound {
                    bound.sink.state(
                        bound.binding,
                        json!({"phase": bound.phase.name(), "source": source}),
                    );
                }
                turn.marks = true;
            }
            Changed::Face(face) => {
                if let Some(bound) = &self.bound {
                    bound.sink.state(
                        bound.binding,
                        json!({"phase": bound.phase.name(), "face": face}),
                    );
                }
                turn.marks = true;
            }
            Changed::Pending { look, dirty, tint } => self.pend(look, dirty, tint, turn),
            Changed::Commit(commit) => self.commit(commit, turn),
            Changed::Job { kind, params, name } => self.job(kind, params, name, turn),
        }
    }

    /// The tool shows `look` in place of the version's, the picture rectangles `dirty` changed
    /// since it showed one last: a pending look (photo spec §6.8) of the photo and version shown,
    /// drawn in part at the end of the turn. A stroke is under way from its first look, also one
    /// begun while the one before is applied.
    fn pend(&mut self, look: Look, dirty: Vec<[f64; 4]>, tint: Option<Tint>, turn: &mut Turn) {
        let Some(bound) = self.bound.as_mut() else {
            return;
        };
        if bound.phase != Phase::Stroke {
            bound.phase = Phase::Stroke;
            bound.sink.state(bound.binding, json!({"phase": "stroke"}));
        }
        let binding = bound.binding;
        let photo = bound.photo.clone();
        let version = self
            .project
            .as_deref()
            .and_then(|project| super::draw::photo_of(project, &photo).ok())
            .map_or(0, |(found, _)| found.version);
        // What changed since the picture handed to the view last, of this binding's looks.
        let dirty = match self.pended.take() {
            Some(before) if before.binding == binding => before.dirty.map(|mut changed| {
                changed.extend(dirty);
                changed
            }),
            _ => Some(dirty),
        };
        self.serial += 1;
        let pending = Pending {
            photo,
            version,
            look,
            serial: self.serial,
            dirty: dirty.clone(),
            tint,
        };
        self.pended = Some(Pended {
            binding,
            pending: Arc::new(pending),
            dirty,
            commit: None,
            until: None,
        });
        turn.parts = true;
        turn.marks = true;
    }

    /// The stroke is done: handed to the tool session to be applied as one step, with the
    /// revision of its first press (photo spec §7.6 step 3; the session tells the binder that it
    /// is committing, then done or refused). Its pending look stays until it is applied, as the
    /// last look of that stroke.
    fn commit(&mut self, commit: Commit, turn: &mut Turn) {
        let revision = self.revision;
        let Some(bound) = self.bound.as_mut() else {
            return;
        };
        let down = bound.down.take().unwrap_or(revision);
        bound.phase = Phase::Committing;
        bound.handed += 1;
        let (binding, handed) = (bound.binding, bound.handed);
        bound.sink.commit(binding, commit, down);
        if let Some(pended) = self
            .pended
            .as_mut()
            .filter(|pended| pended.binding == binding && pended.commit.is_none())
        {
            pended.commit = Some(handed);
        }
        turn.marks = true;
    }

    /// The tool starts a job of the binder's (photo spec §11): the stroke ends with it, and its
    /// pending look goes.
    fn job(&mut self, kind: String, params: Value, name: Option<String>, turn: &mut Turn) {
        let Some(bound) = self.bound.as_mut() else {
            return;
        };
        bound.phase = Phase::Idle;
        bound.down = None;
        let binding = bound.binding;
        bound.sink.job(binding, kind, params, name);
        if self
            .pended
            .as_ref()
            .is_some_and(|pended| pended.binding == binding)
        {
            self.drop_pending(turn);
        }
    }

    /// The tool refused what it was given: the binder is told, and a stroke under way ends with
    /// its pending look.
    fn refused(&mut self, refused: &ToolRefusal, turn: &mut Turn) {
        let Some(bound) = self.bound.as_mut() else {
            return;
        };
        bound.sink.state(
            bound.binding,
            json!({"phase": "refused", "reason": refused.reason, "message": refused.message}),
        );
        if bound.phase != Phase::Stroke {
            return;
        }
        bound.phase = Phase::Idle;
        bound.down = None;
        let binding = bound.binding;
        if self
            .pended
            .as_ref()
            .is_some_and(|pended| pended.binding == binding)
        {
            self.drop_pending(turn);
        }
    }

    /// Esc: the stroke under way and its pending look are let go, and nothing is applied (photo
    /// spec §7.6 step 4; the tool let go of what it staged).
    fn cancelled(&mut self, turn: &mut Turn) {
        if let Some(bound) = &mut self.bound {
            bound.continuation = None;
            bound.ended_at_budget = false;
        }
        let Some(bound) = self
            .bound
            .as_mut()
            .filter(|bound| bound.phase != Phase::Committing)
        else {
            return;
        };
        bound.phase = Phase::Idle;
        bound.down = None;
        let binding = bound.binding;
        if self
            .pended
            .as_ref()
            .is_some_and(|pended| pended.binding == binding)
        {
            self.drop_pending(turn);
        }
    }

    /// The pending look goes at once: the version is drawn as it is.
    fn drop_pending(&mut self, turn: &mut Turn) {
        if self.pended.take().is_some() && self.photo.is_some() {
            turn.draw_whole(self.interactive());
        }
    }

    /// The next stroke of `binding` handed on was applied at `revision`, or refused (none): the
    /// session tells the binder so. Where the pending look shown is the last of that stroke, it
    /// goes once a project of that revision is drawn, or at once where it was refused; a look of
    /// a stroke begun since stays, as it holds the one before. A binding that ended has no stroke
    /// since: its look goes so whatever stroke it was of.
    fn committed(&mut self, binding: u64, revision: Option<u64>, turn: &mut Turn) {
        let quality = self.interactive();
        let had = self.revision;
        let landed = self
            .bound
            .as_mut()
            .filter(|bound| bound.binding == binding)
            .map(|bound| {
                bound.landed += 1;
                if let Some(next) = &mut bound.continuation {
                    if next.handed == bound.landed {
                        if let Some(revision) = revision {
                            next.revision = Some(revision);
                        } else {
                            bound.continuation = None;
                        }
                    }
                }
                if bound.phase == Phase::Committing && bound.landed >= bound.handed {
                    bound.phase = Phase::Idle;
                }
                bound.landed
            });
        let ours = self.pended.as_ref().is_some_and(|pended| {
            pended.binding == binding
                && pended.commit.is_some()
                && (landed.is_none() || pended.commit == landed)
        });
        if !ours {
            return;
        }
        match revision {
            Some(revision) => {
                if let Some(pended) = self.pended.as_mut() {
                    pended.until = Some(revision);
                }
                if had >= revision {
                    turn.draw_whole(quality);
                }
            }
            None => self.drop_pending(turn),
        }
    }

    /// The pending look of a stroke applied goes as a project of its revision, or of a later one,
    /// is drawn: before the one about to be drawn, where it is such.
    fn settle_pending(&mut self) {
        let revision = self.revision;
        if self
            .pended
            .as_ref()
            .is_some_and(|pended| pended.until.is_some_and(|until| revision >= until))
        {
            self.pended = None;
            if self.bound.is_some() {
                let _ = self.with_tool(None, |tool, context| tool.settled(context));
            }
        }
    }

    /// End the binding `binding` (none: whatever is bound) for `reason`: a stroke under way ends
    /// cancelled, the tool letting go of what it staged, and its pending look with it; the sink is
    /// told `ended` with the reason (photo spec §7.2). A stroke handed on is applied or refused
    /// as it would have been; its pending look goes as it is.
    fn unbind(&mut self, binding: Option<u64>, reason: &'static str, turn: &mut Turn) {
        let Some(phase) = self
            .bound
            .as_ref()
            .filter(|bound| binding.is_none_or(|asked| asked == bound.binding))
            .map(|bound| bound.phase)
        else {
            return;
        };
        if phase == Phase::Stroke
            && matches!(reason, "tool" | "unbound" | "binding" | "photo")
            && self
                .bound
                .as_ref()
                .is_some_and(|bound| bound.spec.kind == "transform")
        {
            match self.with_tool(None, |tool, context| tool.action(context, Action::Commit)) {
                Ok(Ok(changed)) => self.changed(changed, turn),
                Ok(Err(why)) => self.refused(&why, turn),
                Err(error) => self.refused(&refusal(&error), turn),
            }
        } else if phase == Phase::Stroke {
            if let Err(error) =
                self.with_tool(None, |tool, context| tool.action(context, Action::Cancel))
            {
                log(
                    "transport_error",
                    &json!({"monitor": "photo", "message": error.message}),
                );
            }
        }
        let Some(bound) = self.bound.take() else {
            return;
        };
        if phase != Phase::Committing
            && self
                .pended
                .as_ref()
                .is_some_and(|pended| pended.binding == bound.binding)
        {
            self.drop_pending(turn);
        }
        bound
            .sink
            .state(bound.binding, json!({"phase": "ended", "reason": reason}));
        turn.marks = true;
    }

    /// The cursor of the tool bound over the view, where it is another than the one shown: none
    /// for a tool that draws its own ring (photo spec §7.3), through the pointer that the view
    /// takes for it.
    fn show_cursor(&mut self) {
        let Some(bound) = self.bound.as_mut() else {
            return;
        };
        let cursor = bound.tool.cursor();
        if bound.cursor == Some(cursor) {
            return;
        }
        bound.cursor = Some(cursor);
        let slot = lock(&self.view);
        if let Some(view) = slot.as_ref().filter(|view| view.pointer().is_some()) {
            // A view whose window is gone is let go by the next method that places it.
            let _ = view.take_pointer(Some(cursor));
        }
    }

    /// Draw again only what the pending look changed since the picture handed to the view last
    /// (photo spec §7.6 step 2): a free target of the size of that picture is taken, never the
    /// one that the view holds; that picture is copied into it, the areas of the grid that the
    /// changes cover (mapped picture → grown → output → grid, and grown by what the stack and the
    /// grade read about each pixel) are drawn through the Viewer LUT as the whole is and copied
    /// over it, and it is handed to the view. Whether it was drawn so: where the view, the
    /// project, the quality or what is shown of the photo is not as it was, or the changes cover
    /// half of it or more, nothing is drawn, and the whole is to be.
    ///
    /// # Errors
    /// The photo cannot be drawn, or the card cannot copy.
    #[allow(
        clippy::too_many_lines,
        reason = "the picture copied, then each part drawn, seen through the Viewer LUT and copied over it, then handed on"
    )]
    fn draw_parts(&mut self) -> Result<bool, Fault> {
        let (Some(photo), Some(project)) = (self.photo.clone(), self.project.clone()) else {
            return Ok(false);
        };
        let Some((pending, dirty)) = self.pended.as_ref().and_then(|pended| {
            pended
                .dirty
                .clone()
                .map(|dirty| (Arc::clone(&pended.pending), dirty))
        }) else {
            return Ok(false);
        };
        if pending.photo != photo || self.shows != Shows::default() || self.preview.is_some() {
            return Ok(false);
        }
        let gpu = self.gpu()?;
        let asked = {
            let slot = lock(&self.view);
            slot.as_ref().map(|view| view.geometry())
        };
        let (viewport, surface) = asked.unwrap_or((Viewport::Fit, NO_VIEW));
        let showing = self.showing();
        let wanted = Drew {
            photo: photo.clone(),
            revision: self.revision,
            viewport,
            surface: (surface.0.max(1), surface.1.max(1)),
            quality: Quality::Draft,
            showing: showing.clone(),
            viewer_lut: self.viewer_lut,
        };
        let Some((last, scale, grid, area, region)) = self
            .presented
            .as_ref()
            .filter(|shown| {
                shown.drew == wanted
                    && Arc::ptr_eq(&shown.gpu, &gpu)
                    && Arc::ptr_eq(&shown.project, &project)
            })
            .map(|shown| {
                (
                    Arc::clone(&shown.target),
                    shown.scale,
                    shown.grid,
                    shown.area,
                    shown.region,
                )
            })
        else {
            return Ok(false);
        };
        if dirty.is_empty() {
            return Ok(true);
        }
        let framed = framed_of(&self.library, &project, &photo, &pending.look)?;
        let level = geometry::level(scale, true, framed.coarsest).max(framed.finest);
        let grow = self.grow(&pending.look, &framed, level);
        let parts = merged(
            dirty
                .iter()
                .filter_map(|rect| area_of(*rect, grow, &framed, scale, grid))
                .filter_map(|part| overlap(part, area))
                .collect(),
        );
        if parts.is_empty() {
            if let Some(pended) = &mut self.pended {
                pended.dirty = Some(Vec::new());
            }
            return Ok(true);
        }
        if 2 * parts.iter().map(|part| pixels(*part)).sum::<u64>() >= pixels(area) {
            return Ok(false);
        }
        let graphics = Arc::clone(&self.graphics);
        let _turn = graphics.draw_turn(true);
        let drawer = self.drawer.as_mut().expect("made as the picture was drawn");
        let copied =
            |error: clavilux_compose::ComposeError| crate::probe::drawing(&error.to_string());
        let into = pooled(&mut self.viewed, &gpu, last.size())?;
        overlay::copy_part(&gpu, &last, (0, 0), &into, (0, 0), last.size()).map_err(copied)?;
        let mut missing = false;
        for part in parts {
            let drawn = drawer.draw(
                &project,
                &Request {
                    photo: photo.clone(),
                    scale,
                    area: Some(part),
                    quality: Quality::Draft,
                    output: super::draw::Output::Shown,
                    showing: showing.clone(),
                    pending: Some(Arc::clone(&pending)),
                    tint: self.tool_tint.clone(),
                },
            )?;
            missing |= drawn.missing_pixels;
            // The Color Viewer LUT, over what the view shows alone, as over the whole.
            let colour = Arc::clone(drawer.colouring().colour());
            let stage = colour.viewer();
            let seen = if self.viewer_lut && !stage.is_identity() {
                let through = pooled(&mut self.parts, &gpu, drawn.target.size())?;
                let done = drawer
                    .compositor()
                    .apply(&stage, &drawn.target, &through)
                    .map_err(copied)?;
                if !done {
                    // Not as the rest of the picture is seen: the whole is drawn again.
                    return Ok(false);
                }
                through
            } else {
                Arc::clone(&drawn.target)
            };
            let at = (
                drawn.area.x.saturating_sub(area.x),
                drawn.area.y.saturating_sub(area.y),
            );
            overlay::copy_part(&gpu, &seen, (0, 0), &into, at, seen.size()).map_err(copied)?;
        }
        // The frame that the picture copied was, of the same project, revision and placement:
        // tagged with it, and with the controls of the windows bound drawn over it.
        let frame = self.windows.last_frame();
        if let Err(error) = self.windows.present(&self.view, &gpu, &into, region, frame) {
            log(
                "transport_error",
                &json!({"monitor": "photo", "message": error.message}),
            );
        }
        if let Some(shown) = &mut self.presented {
            shown.target = into;
        }
        if let Some(pended) = &mut self.pended {
            pended.dirty = Some(Vec::new());
        }
        if missing {
            lock(&self.told).missing_pixels = true;
        }
        self.sharp_at = Some(Instant::now() + SHARP_AFTER);
        Ok(true)
    }

    /// How far beyond a picture rectangle that a stroke changed the picture drawn from level
    /// `level` changes with it, in picture pixels: what the stack reads about each pixel (photo
    /// spec §7.9c `reach`), what the input transform and the grade of the photo read about it as
    /// a draw pads them (`pad_of`), and [`PARTS_MARGIN`] more, all in pixels of that level.
    fn grow(&mut self, look: &Look, framed: &Framed, level: u32) -> f64 {
        let units = framed.framing.units(level);
        let input = Stage {
            ops: self
                .drawer
                .as_ref()
                .map_or_else(Vec::new, |drawer| drawer.colouring().input().to_vec()),
        };
        let pad = super::draw::pad_of(&[&input, self.graded(&look.grade)], units);
        let reach = stack::reach(look, level, units)
            .saturating_add(pad)
            .saturating_add(PARTS_MARGIN);
        f64::from(reach) * f64::from(1_u32 << level.min(30))
    }

    /// The operations of `grade` at its first frame, as a stage, for the neighbourhoods that
    /// they read: those worked out last where it is that grade.
    fn graded(&mut self, grade: &Grade) -> &Stage {
        if self.graded.as_ref().is_none_or(|(kept, _)| kept != grade) {
            let ops = Prepared::new(grade, &GradeOptions::default(), &NoLuts)
                .ops_at(0.0)
                .collect();
            self.graded = Some((grade.clone(), Stage { ops }));
        }
        &self.graded.as_ref().expect("made above").1
    }

    /// The marks of the view (photo spec §7.5): while a tool is bound or the photo shown as it is
    /// has a selection, the monitor owns them, the tool's marks with the ants, set again where they
    /// are other than those set last, the ants moving every [`ANTS_EVERY`]; once it no longer
    /// owns them, the view is given back the page's own.
    fn mark(&mut self) {
        let owns = self.photo.is_some()
            && self.as_it_is()
            && (self.bound.is_some() || self.has_selection());
        if !owns {
            self.ants_at = None;
            if self.owns_marks {
                self.owns_marks = false;
                // Read before the view's slot is locked: the viewer locks what it keeps them in
                // before the slot.
                let page = (self.page_marks)();
                self.set_marks(page);
            }
            return;
        }
        self.owns_marks = true;
        match self.made_marks() {
            Ok(marks) => {
                let marks = marks.map(Arc::new);
                if marks != self.marks {
                    self.set_marks(marks);
                }
            }
            Err(error) => log(
                "transport_error",
                &json!({"monitor": "photo", "message": error.message}),
            ),
        }
        self.ants_at = if self.has_selection() {
            Some(self.ants_at.unwrap_or_else(|| Instant::now() + ANTS_EVERY))
        } else {
            None
        };
    }

    /// The marks of the view while the monitor owns them: the ants of the selection of the look
    /// drawn, mapped to the grid that the view shows, with the marks of the tool bound where one
    /// is (`tools::marks::view_marks`); none before a picture of the photo is handed to the view.
    ///
    /// # Errors
    /// The photo, its version or its picture is not there, or there is no card.
    fn made_marks(&mut self) -> Result<Option<Marks>, Fault> {
        let Some((picture, scale)) = self
            .presented
            .as_ref()
            .map(|shown| (shown.region.picture, shown.scale))
        else {
            return Ok(None);
        };
        let (Some(photo), Some(project)) = (self.photo.clone(), self.project.clone()) else {
            return Ok(None);
        };
        let pending = self.pending_of(&photo);
        let look = match &pending {
            Some(pending) => &pending.look,
            None => current_look(&project, &photo)?,
        };
        let ants = match (&look.selection, &self.store) {
            (Some(selection), Some(store)) if !self.shows.hide_ants => {
                let framed = framed_of(&self.library, &project, &photo, look)?;
                let shown_scale = geometry::shown_scale(framed.framing.output);
                let level = geometry::level(scale, false, ANTS_COARSEST);
                tools::marks::ants_of(store, &selection.mask, level, &|point: [f64; 2]| {
                    framed.grid_of_picture(point, shown_scale)
                })
            }
            _ => Vec::new(),
        };
        let phase = self.ants_phase;
        if self.bound.is_none() {
            return Ok(Some(Marks {
                picture,
                ants,
                ants_phase: phase,
                ..Marks::default()
            }));
        }
        self.with_tool(None, |tool, context| {
            tools::marks::view_marks(&tool.marks(context), &ants, phase, context)
        })
        .map(Some)
    }

    /// Have the view draw `marks` over its picture, and keep them as those set last.
    fn set_marks(&mut self, marks: Option<Arc<Marks>>) {
        {
            let slot = lock(&self.view);
            if let Some(view) = slot.as_ref() {
                // A view whose window is gone is let go by the next method that places it.
                let _ = view.set_marks(marks.clone());
            }
        }
        self.marks = marks;
    }
}

/// How `look` of photo `photo` of `project` is framed, over its grown picture (photo spec §6.1
/// step 1), and the levels of the pyramid of its picture: this reads the size of its picture
/// where the library does not keep it.
///
/// # Errors
/// The photo is not there, or its picture cannot be read.
fn framed_of(
    library: &Library,
    project: &Project,
    photo: &str,
    look: &Look,
) -> Result<Framed, Fault> {
    let (_, media) = super::draw::photo_of(project, photo)?;
    let picture = library.picture(&Wanted::any(media, look.raw.as_ref()))?;
    let size = picture.still.size();
    let upright = super::draw::upright_of(media);
    Ok(Framed {
        framing: Framing::new(
            stack::canvas_size(size, upright, look),
            upright,
            &look.frame,
        ),
        legs: stack::legs(look, size, upright),
        finest: picture.still.finest(),
        coarsest: picture.still.coarsest(),
    })
}

/// The look of the current version of photo `photo` of `project`.
///
/// # Errors
/// There is no such photo, or it has no such version (which a project refuses).
fn current_look<'p>(project: &'p Project, photo: &str) -> Result<&'p Look, Fault> {
    let (found, _) = super::draw::photo_of(project, photo)?;
    found.current().ok_or_else(|| {
        Fault::params(format!("photo {photo} has no version {}", found.version))
            .with_data(json!({"reason": "version"}))
    })
}

/// A fault met as a tool was given what it works with, as the tool's refusal.
fn refusal(fault: &Fault) -> ToolRefusal {
    ToolRefusal {
        reason: "draw",
        message: fault.message.clone(),
    }
}

/// The refusal of what is of a tool while none is bound.
fn no_tool() -> Fault {
    Fault::new(rpc::TRANSPORT_FAILED, "no tool is bound on the photo shown")
        .with_data(json!({"reason": "binding"}))
}

/// The area of the grid of a photo drawn at `scale` (pixels of the grid to a pixel of the photo;
/// `grid` its size) that the picture rectangle `rect` (left, top, width and height, in picture
/// pixels) covers once it is grown by `grow` picture pixels each way: its corners mapped picture →
/// grown → output, made `scale` times as large, and a pixel more about them; none where it covers
/// nothing of the grid, or is not a rectangle.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "pixels of a grid, held within it"
)]
fn area_of(
    rect: [f64; 4],
    grow: f64,
    framed: &Framed,
    scale: f64,
    grid: (u32, u32),
) -> Option<Area> {
    let [x, y, width, height] = rect;
    if ![x, y, width, height, grow, scale]
        .iter()
        .all(|value| value.is_finite())
        || width < 0.0
        || height < 0.0
    {
        return None;
    }
    let (left, top) = (x - grow, y - grow);
    let (right, bottom) = (x + width + grow, y + height + grow);
    let mut low = (f64::INFINITY, f64::INFINITY);
    let mut high = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for corner in [(left, top), (right, top), (left, bottom), (right, bottom)] {
        let (across, down) = framed.output_of_picture(corner);
        low = (low.0.min(across), low.1.min(down));
        high = (high.0.max(across), high.1.max(down));
    }
    // On the grid: nothing where it lies wholly beside it.
    let (grid_width, grid_height) = (f64::from(grid.0), f64::from(grid.1));
    let (low, high) = (
        (low.0 * scale, low.1 * scale),
        (high.0 * scale, high.1 * scale),
    );
    if high.0 <= 0.0 || high.1 <= 0.0 || low.0 >= grid_width || low.1 >= grid_height {
        return None;
    }
    let x0 = (low.0.clamp(0.0, grid_width).floor() as u32).saturating_sub(1);
    let y0 = (low.1.clamp(0.0, grid_height).floor() as u32).saturating_sub(1);
    let x1 = (high.0.clamp(0.0, grid_width).ceil() as u32)
        .saturating_add(1)
        .min(grid.0);
    let y1 = (high.1.clamp(0.0, grid_height).ceil() as u32)
        .saturating_add(1)
        .min(grid.1);
    (x0 < x1 && y0 < y1).then(|| Area {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// What `a` and `b` cover both, if anything.
fn overlap(a: Area, b: Area) -> Option<Area> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let x1 = a.x.saturating_add(a.width).min(b.x.saturating_add(b.width));
    let y1 =
        a.y.saturating_add(a.height)
            .min(b.y.saturating_add(b.height));
    (x0 < x1 && y0 < y1).then(|| Area {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// The least area that holds both `a` and `b`.
fn covering(a: Area, b: Area) -> Area {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    let x1 = a.x.saturating_add(a.width).max(b.x.saturating_add(b.width));
    let y1 =
        a.y.saturating_add(a.height)
            .max(b.y.saturating_add(b.height));
    Area {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    }
}

/// How many pixels `area` holds.
fn pixels(area: Area) -> u64 {
    u64::from(area.width) * u64::from(area.height)
}

/// The areas that a partial redraw draws, of `areas`: two taken as one wherever the area that
/// holds both has no more than a quarter more pixels than they have (so those that overlap are
/// drawn once), and all of them as one where more than [`PARTS_MOST`] are left.
fn merged(mut areas: Vec<Area>) -> Vec<Area> {
    loop {
        let pair = (0..areas.len())
            .flat_map(|i| (i + 1..areas.len()).map(move |j| (i, j)))
            .find(|&(i, j)| {
                4 * pixels(covering(areas[i], areas[j]))
                    <= 5 * (pixels(areas[i]) + pixels(areas[j]))
            });
        let Some((i, j)) = pair else {
            break;
        };
        areas[i] = covering(areas[i], areas[j]);
        areas.swap_remove(j);
    }
    if areas.len() > PARTS_MOST {
        let all = areas
            .iter()
            .skip(1)
            .fold(areas[0], |all, area| covering(all, *area));
        return vec![all];
    }
    areas
}

/// A target of `size` on `gpu` from `pool` that nothing else holds (the view lets go of what it
/// showed once it shows another), or a new one, kept there.
///
/// # Errors
/// The card cannot make one.
fn pooled(
    pool: &mut Vec<Arc<Target>>,
    gpu: &Arc<Gpu>,
    size: (u32, u32),
) -> Result<Arc<Target>, Fault> {
    pool.retain(|target| target.size() == size && Arc::ptr_eq(target.gpu(), gpu));
    let free = pool
        .iter()
        .find(|target| Arc::strong_count(target) == 1 && Arc::strong_count(target.texture()) == 1)
        .cloned();
    if let Some(free) = free {
        return Ok(free);
    }
    let made = Arc::new(
        Target::preview(gpu, size.0, size.1)
            .map_err(|error| crate::probe::drawing(&error.to_string()))?,
    );
    pool.push(Arc::clone(&made));
    Ok(made)
}

/// Whether `grade` is a grade of photo `photo`: of its current version, or of an adjustment layer
/// of it.
fn of_photo(grade: &GradeTarget, photo: &str) -> bool {
    matches!(
        grade,
        GradeTarget::Photo { photo: of } | GradeTarget::Layer { photo: of, .. } if of == photo
    )
}

#[cfg(test)]
#[path = "monitor_tests.rs"]
mod monitor_tests;

#[cfg(test)]
#[path = "monitor_budget_tests.rs"]
mod monitor_budget_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_shown_of_a_photo_is_written_as_viewer_photo_answers() {
        assert_eq!(
            Told::default().written(),
            json!({"monitor": "timeline", "photo": null})
        );
        let told = Told {
            photo: Some("p1".into()),
            version: Some(0),
            width: Some(6000),
            height: Some(4000),
            scale: Some(1.0),
            draft: true,
            missing_luts: Vec::new(),
            uncropped: false,
            compare: None,
            preset: None,
            missing_pixels: false,
            error: None,
        };
        assert_eq!(
            told.written(),
            json!({"monitor": "timeline", "photo": "p1", "version": 0, "width": 6000,
                "height": 4000, "scale": 1.0, "draft": true})
        );
        assert!(of_photo(&GradeTarget::Photo { photo: "p1".into() }, "p1"));
        assert!(!of_photo(
            &GradeTarget::Timeline {
                timeline: "p1".into()
            },
            "p1"
        ));
    }

    #[test]
    fn the_grade_of_an_adjustment_layer_of_a_photo_is_of_that_photo_alone() {
        let layer = GradeTarget::Layer {
            photo: "p1".into(),
            layer: "y5".into(),
        };
        assert!(of_photo(&layer, "p1"));
        assert!(!of_photo(&layer, "p2"));
    }
}
