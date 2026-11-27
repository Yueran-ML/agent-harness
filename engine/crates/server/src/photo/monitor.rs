//! The photo that the timeline monitor shows in place of its timeline (`viewer.photo`): on the
//! Photo page, and on the Color page as it grades a photo.
//!
//! A thread of its own draws the photo as the view of the monitor shows it
//! ([`super::geometry::seen`]): the whole photo, at up to twice the size it is seen at, or, where
//! that would be more than twice the view each way (zoomed in), the part of it that is seen and
//! half as much again about it; and hands the view that part of the picture of the photo
//! ([`columbina_view::View::present_texture_region`]), so that the view lays it out, zooms, pans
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
//! Each picture of the photo shown as it is is handed to the view tagged with the frame that it
//! is (`crate::presentation`), as the timeline's worker hands its frames, and with the controls
//! of the windows of the photo's grade that are bound on the view (`window.bind`) drawn over it
//! ([`frames`]): the Window controls of the Color page are drawn and edited on photos as on
//! clips.

mod frames;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use columbina_compose::grade::{Look as NodeLook, Show};
use columbina_compose::wipe::Wiper;
use columbina_compose::{Gpu, Target};
use columbina_model::grade::Target as GradeTarget;
use columbina_model::Project;
use columbina_view::{Region, Viewport};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::oneshot;

use super::compare::{self, Before, Compare, Layout, Made, Shows};
use super::draw::{Drawer, Quality, Request, Showing};
use super::geometry::{self, Area, Seen};
use super::still::Library;
use crate::gpu::{Graphics, Subscription};
use crate::grading::LutPlaces;
use crate::highlight::{Highlight, Mode};
use crate::log::log;
use crate::rpc::{self, Fault};
use crate::scopes::{Scopes, Shown};
use crate::view::{Monitor as ViewMonitor, ViewSlot};
use crate::viewer_preview::Preview;

/// How long nothing changes before the sharp picture of a photo is drawn in place of a draft.
pub const SHARP_AFTER: Duration = Duration::from_millis(150);

/// The size that a photo is drawn at for the scopes where no view is attached: as a view of
/// 1920 × 1080 shows it fitted.
const NO_VIEW: (u32, u32) = (1920, 1080);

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
        reply: oneshot::Sender<Result<Value, Fault>>,
    },
    Project(Arc<Project>),
    /// The view was zoomed, panned, placed or attached: drawn as a draft, then sharp.
    View,
    /// Draw again, sharp: the card was made again.
    Redraw,
    Bypass(bool),
    ViewerLut(bool),
    Highlight(Option<Highlight>, oneshot::Sender<Value>),
    Preview(Option<Preview>, oneshot::Sender<Value>),
    Shown(oneshot::Sender<Result<Shown, Fault>>),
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
        let worker = Worker {
            inbox: received,
            told: Arc::clone(&told),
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
            current: None,
            viewed: Vec::new(),
            shown_photo: None,
            shows: Shows::default(),
            uncropped: Made::default(),
            before: Made::default(),
            tried: Made::default(),
            wiper: None,
            compared: Vec::new(),
        };
        if let Err(error) = std::thread::Builder::new()
            .name("columbina-photo".into())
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

    /// Show photo `photo` of `project` (none: no photo, the timeline again), and give what it
    /// shows then, once it is drawn. The server asks through [`Self::show_as`]; the tests here.
    ///
    /// # Errors
    /// The photo is not there (`-32602`), its picture cannot be read (`-32002`) or drawn
    /// (`-32004`): nothing is shown then; or the monitor has stopped.
    #[cfg(test)]
    pub async fn show(&self, photo: Option<String>, project: Arc<Project>) -> Result<Value, Fault> {
        self.show_as(photo, project, Shows::default()).await
    }

    /// As [`Monitor::show`], the photo shown as `shows` asks: uncropped, or compared.
    ///
    /// # Errors
    /// As [`Monitor::show`]; or the photo has no version that it is to be compared with
    /// (`-32602`, `version`).
    pub async fn show_as(
        &self,
        photo: Option<String>,
        project: Arc<Project>,
        shows: Shows,
    ) -> Result<Value, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Order::Show {
            photo,
            project,
            shows,
            reply,
        })?;
        receiver.await.map_err(|_| stopped())?
    }

    /// The project changed.
    pub fn project_changed(&self, project: Arc<Project>) {
        let _ = self.send(Order::Project(project));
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
}

impl Worker {
    #[allow(
        clippy::too_many_lines,
        reason = "the orders taken, an arm each, then what they ask drawn"
    )]
    fn run(mut self) {
        loop {
            let first = match self.sharp_at {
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
            // The controls of the windows to be handed to the view again, and the freezes asked.
            let mut overlaid = false;
            let mut frozen = Vec::new();
            let mut draw: Option<Quality> = None;
            let want = |draw: &mut Option<Quality>, quality: Quality| {
                *draw = Some(match (*draw, quality) {
                    (Some(Quality::Sharp), _) | (_, Quality::Sharp) => Quality::Sharp,
                    _ => Quality::Draft,
                });
            };
            for order in orders {
                match order {
                    Order::Stop => {
                        self.let_go();
                        return;
                    }
                    Order::Show {
                        photo,
                        project,
                        shows,
                        reply,
                    } => {
                        let shown = self.show(photo, project, shows);
                        let _ = reply.send(shown);
                    }
                    Order::Project(project) => {
                        let gone = self.photo.as_ref().is_some_and(|photo| {
                            !project.photos.iter().any(|found| found.id == *photo)
                        });
                        // A comparison with a version that is gone ends: the photo as it is.
                        if let (Some(photo), Some(compared)) = (&self.photo, self.shows.compare) {
                            if !compare::has(&project, photo, compared.before) {
                                self.shows.compare = None;
                            }
                        }
                        self.project = Some(project);
                        if gone {
                            // The photo shown was taken away: the timeline again.
                            self.let_go();
                        } else if self.photo.is_some() {
                            want(&mut draw, self.interactive());
                        }
                    }
                    Order::View => {
                        if self.photo.is_some() {
                            want(&mut draw, self.interactive());
                        }
                    }
                    Order::Redraw => {
                        if self.photo.is_some() {
                            want(&mut draw, Quality::Sharp);
                        }
                    }
                    Order::Bypass(on) => {
                        if self.bypass != on {
                            self.bypass = on;
                            want(&mut draw, Quality::Sharp);
                        }
                    }
                    Order::ViewerLut(on) => {
                        if self.viewer_lut != on {
                            self.viewer_lut = on;
                            want(&mut draw, Quality::Sharp);
                        }
                    }
                    Order::Highlight(highlight, reply) => {
                        if self.highlight != highlight {
                            self.highlight = highlight;
                            want(&mut draw, Quality::Sharp);
                        }
                        let _ = reply.send(Highlight::written(self.highlight.as_ref()));
                    }
                    Order::Preview(preview, reply) => {
                        if self.preview != preview {
                            self.preview = preview;
                            want(&mut draw, Quality::Sharp);
                        }
                        let _ = reply.send(Preview::written(self.preview.as_ref()));
                    }
                    Order::Shown(reply) => {
                        let _ = reply.send(self.shown());
                    }
                    Order::Window(update) => overlaid |= self.take_window(update),
                    Order::Freeze { capture, reply } => {
                        self.windows.freeze(capture);
                        frozen.push(reply);
                    }
                }
            }
            if draw.is_none() && self.sharp_at.is_some_and(|at| Instant::now() >= at) {
                draw = Some(Quality::Sharp);
            }
            let presents = self.windows.presents();
            if let Some(quality) = draw {
                if self.photo.is_some() {
                    if let Err(error) = self.draw(quality) {
                        log(
                            "transport_error",
                            &json!({"monitor": "photo", "message": error.message}),
                        );
                        self.sharp_at = None;
                    }
                } else {
                    self.sharp_at = None;
                }
            }
            self.answer_window(presents, overlaid, frozen);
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

    /// Show `photo` of `project` as `shows` asks, or none.
    fn show(
        &mut self,
        photo: Option<String>,
        project: Arc<Project>,
        shows: Shows,
    ) -> Result<Value, Fault> {
        let there = photo.as_ref().map(|photo| -> Result<(), Fault> {
            super::draw::photo_of(&project, photo)?;
            match shows.compare {
                Some(compared) if !compare::has(&project, photo, compared.before) => {
                    Err(Fault::params(format!(
                        "photo {photo} has no version {:?} to be compared with",
                        compared.before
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
    /// to draw its frame again.
    fn let_go(&mut self) {
        let was = self.photo.take().is_some();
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
        // The project as the session holds it, which the frame presented is of, before a Live
        // Preview, the crop tool or a preset tried changes what is drawn.
        let kept = Arc::clone(&project);
        let gpu = self
            .graphics
            .gpu()
            .map_err(|error| crate::probe::drawing(&error.to_string()))?;
        if self
            .drawer
            .as_ref()
            .is_none_or(|drawer| !Arc::ptr_eq(drawer.gpu(), &gpu))
        {
            self.drawer = Some(Drawer::new(
                Arc::clone(&gpu),
                self.library.clone(),
                self.places.clone(),
            ));
            self.viewed.clear();
            self.current = None;
        }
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
            let surface = asked.map_or(NO_VIEW, |(_, surface)| surface);
            let surface = (surface.0.max(1), surface.1.max(1));
            return self.draw_compared(&gpu, &project, &photo, compared, quality, showing, surface);
        }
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
        let _turn = self.graphics.draw_turn(true);
        let request = Request {
            photo: photo.clone(),
            scale: scale * seen.scale,
            area: Some(seen.area),
            quality,
            output: super::draw::Output::Shown,
            showing: showing.clone(),
        };
        let drawn = drawer.draw(&project, &request)?;
        // The scopes measure the photo whole, as the view shows it fitted.
        let measured = if drawn.area == Area::whole(drawn.grid) {
            Arc::clone(&drawn.target)
        } else {
            drawer
                .draw(
                    &project,
                    &Request {
                        scale: scale * fitted.scale,
                        area: None,
                        ..request.clone()
                    },
                )?
                .target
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
        {
            let slot = lock(&self.view);
            if let Some(view) = slot.as_ref() {
                view.set_content(crate::managed::content(&output_colour));
            }
        }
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
        // Tagged with the frame that it is, where the photo is shown as it is, and with the
        // controls of the windows bound drawn over it.
        let frame = self.photo_frame(&kept, &photo, picture, scale, region.rect);
        if let Err(error) = self
            .windows
            .present(&self.view, &gpu, &viewed, region, frame)
        {
            log(
                "transport_error",
                &json!({"monitor": "photo", "message": error.message}),
            );
        }
        self.scopes.signal(ViewMonitor::Timeline, drawn.signal);
        self.scopes.shown(
            ViewMonitor::Timeline,
            Shown::Target {
                gpu: Arc::clone(&gpu),
                target: Arc::clone(&measured),
                frame: 0,
            },
        );
        self.current = Some((gpu, measured));
        self.shown_photo = Some(photo.clone());
        self.sharp_at = (quality == Quality::Draft).then(|| Instant::now() + SHARP_AFTER);
        self.tell(photo, &project, output, picture, quality);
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
        let _turn = self.graphics.draw_turn(true);
        let drawer = self.drawer.as_mut().expect("made before");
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
        self.tell(photo.to_owned(), project, output, picture, quality);
        Ok(())
    }

    /// Say what is shown of `photo` of `project`, drawn at `output` pixels as a picture of
    /// `picture`, as `viewer.photo` answers it.
    fn tell(
        &self,
        photo: String,
        project: &Project,
        output: (u32, u32),
        picture: (u32, u32),
        quality: Quality,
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
        };
    }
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

/// Whether `grade` is the grade of photo `photo`.
fn of_photo(grade: &GradeTarget, photo: &str) -> bool {
    matches!(grade, GradeTarget::Photo { photo: of } if of == photo)
}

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
}
