//! The picture, drawn in a window of its own inside the window of the application.
//!
//! The desktop app is an Electron window whose page lays out the editor; the engine, a process of
//! its own, draws the picture of the viewer with the graphics card ([wgpu]) into a native child
//! window that it makes inside the page's window, over the rectangle that the page keeps for the
//! viewer. The page is told nothing of the picture, and no frame crosses between the processes.
//!
//! - [`View::attach`] makes the child window in a parent, given by its native handle (an `HWND`
//!   on Windows), at a [`Rect`] of the parent's client area in **device pixels**.
//! - [`View::place`] moves it, as the page's layout moves; [`View::show`] hides it while an
//!   overlay of the page (a menu, a dialog) lies over the viewer, since a native window always
//!   covers the page beneath it ("airspace"): the page hides the view as the overlay opens.
//! - [`View::present`] hands it a picture, newest first: it returns at once, and the picture is
//!   drawn by a thread of the view. [`View::clear`] draws black.
//!
//! # Threads
//!
//! A view has three threads of its own, none of them the caller's:
//!
//! - **the window's**, which made the window and does nothing but take its messages. A child
//!   window of another process ties the input of its thread to the parent's thread, so that a
//!   thread that stopped taking messages would stop the app's input: this one only ever takes
//!   them. It moves, shows and hides the window when the other threads ask it to with a posted
//!   message; no other thread touches the window, and no one waits for this one.
//! - **the drawer's**, which owns the `Surface` of the window, made on the engine's one graphics
//!   card ([`Gpu`], shared with the compositor), and draws when there is something new to draw: a picture, a new
//!   size, the window shown again or uncovered (`WM_PAINT`). It never draws on a clock, so an idle
//!   view takes no time at all, and a playing one is drawn as often as pictures come, at the rate
//!   of the media (pictures that come faster than it draws are skipped: the newest wins). It
//!   draws with v-sync (`Fifo`), one frame queued at most. While HDR is allowed, it wakes once a
//!   second to read the monitor of the window again, and draws only if that changed (on macOS,
//!   where the monitor is told to it, it draws again as it is told).
//! - **the watchdog's**, which sleeps until a frame is begun. If a frame (uploading the picture,
//!   taking an image of the window, drawing, presenting it) takes more than [`STALL`] (1 s), as
//!   when the card hangs or a driver resets, the window is hidden, so that the page beneath it
//!   shows and nothing the user sees is frozen, and [`Event::Stalled`] is reported. Once the frame
//!   returns, the window is shown again, if it is meant to be shown, and drawn
//!   ([`Event::Recovered`]).
//!
//! # The card failing
//!
//! A surface that is outdated (the window changed) is configured again; one that is lost is made
//! again ([`Event::SurfaceLost`]). The card is the engine's, not the view's: a device that is
//! lost (a driver reset, the card removed) is reported ([`Event::DeviceLost`]), and the view
//! draws nothing until its owner, who makes the engine's [`Gpu`] again, gives it the new one
//! ([`View::use_gpu`]); then the surface is made again on it, with all that was on the old one,
//! and the last picture is drawn again ([`Event::Ready`]). If the new card cannot draw in the
//! window, it is tried again a second later, and then at most once a second while there is
//! something to draw (pictures that come meanwhile only take the place of the last one), and
//! reported at most every 30 s. A frame that is not shown because the window is covered or the
//! card is slow to give an image is tried again a few times, 50 ms apart, then left until the
//! next thing to draw. Nothing of this is an error of the caller's.
//!
//! # Colour
//!
//! A picture is a [`NativePicture`], in the sampling of chroma of its file (4:2:0 as NV12 or
//! P010, 4:2:2 and 4:4:4 in 16 bits, every sample of chroma kept), turned into R'G'B' as it is
//! drawn by the matrix and range that it says ([`clavilux_compose::YuvCoding::of_native`]): as
//! the compositor decodes it as a layer of a timeline and of an export, so that a clip looks the
//! same in the source monitor and in the timeline monitor. It is written as it is, its gamma
//! kept, to a surface that is not sRGB (`Bgra8Unorm`), so that it is not encoded twice. Pixels
//! are taken as square. A picture is fitted into the window, turned as its media says, its shape
//! kept, and centred, with black bars ([`letterbox`]).
//!
//! Where Windows has HDR on for the monitor that the window is on, and the view is allowed HDR
//! ([`View::allow_hdr`], "Display HDR On Viewers If Available", RM20 p244, allowed unless told
//! otherwise), the surface is one of half floats in scRGB, and the picture is mapped onto it:
//! SDR with its white on the white of SDR that Windows has, so that it looks as it does with
//! HDR off; HDR content ([`View::set_content`]) in nits, rolled off to the peak of the monitor.
//! The monitor is followed as the window moves, and as HDR or the brightness of SDR is changed,
//! within a second ([`display`] has how). On macOS the same is done in extended dynamic range
//! (EDR) on a screen that shows it, as the desktop tells of the screen ([`View::tell_screen`]),
//! while the content is HDR. Where HDR is off or not allowed, and the content is SDR (as it is
//! unless told otherwise), the picture is drawn as it always was, bit for bit.
//!
//! # Platforms
//!
//! On **Windows** the window is a child `HWND` (`WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS |
//! WS_DISABLED`, with `WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_NOPARENTNOTIFY`), drawn with
//! Direct3D 12. It is disabled so that the clicks and keys of the user go to the page beneath
//! it: a window that only answers `HTTRANSPARENT` to hit tests lets through the input of its own
//! thread, not the real input of the user. The process is made aware of the DPI of each monitor
//! ([`prepare_process`]), as Electron is, so that rectangles are in device pixels on both sides.
//! While it is asked to take the pointer ([`View::take_pointer`]), for a tool of the page used on
//! the picture, it is enabled and answers `HTCLIENT`, so that the mouse over it is its own, and it
//! reports what the mouse does there ([`Event::Pointer`], see [`mod@pointer`]), and what a pen or
//! a touch does (`WM_POINTER*`, handled so that no message of the mouse is made of them; the mouse
//! itself stays `WM_MOUSE*`), with the pen's pressure and tilt.
//!
//! On **macOS** the window of the desktop is of another process, and the engine touches nothing
//! of `AppKit`: the view is a `CAMetalLayer`, drawn with Metal, in a context of Core Animation of
//! the engine's own, whose number ([`View::ca_context`]) the desktop shows in its window with a
//! `CALayerHost`, scaled so that the rectangles stay in device pixels (`native_macos.rs` has
//! how). It is moved and hidden by the engine, as on Windows. No event of the system reaches it:
//! while it takes the pointer, the page that it lies over tells it what the mouse, a pen or a
//! touch does there ([`View::input`]), and it reports that as on Windows. It shows HDR content in
//! EDR where the screen shows it, as the desktop says ([`View::tell_screen`]); its layer declares
//! the colour space of what it draws, sRGB in SDR, so that Core Animation matches its colours to
//! those of the screen.
//! Elsewhere, [`View::attach`] fails with [`ViewError::Unsupported`].
//!
//! Untested on Windows: the border of the parent dragged by the user (the modal loop of sizing),
//! a change of DPI as the parent moves to another monitor, fullscreen, the loss of the device in
//! fact (it is made to be lost by a test), and sleep and resume.

use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub mod display;
pub mod marks;
pub mod pointer;
mod render;
mod screen;
mod viewport;
pub mod window_overlay;

#[cfg(windows)]
#[allow(unsafe_code)]
mod native_windows;
#[cfg(windows)]
use native_windows as native;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod native_macos;
#[cfg(target_os = "macos")]
use native_macos as native;

#[cfg(not(any(windows, target_os = "macos")))]
mod native_none;
#[cfg(not(any(windows, target_os = "macos")))]
use native_none as native;

pub use clavilux_compose::Gpu;
use clavilux_compose::Watch;
pub use clavilux_media::{NativePicture, Picture};
pub use display::{Content, Display, Edr, HdrTransfer, Monitor, Output};
pub use pointer::{Button, Input, Pen, Pointer, PointerKind};
pub use render::{letterbox, quarter_turns, Placement};
pub use viewport::{Navigation, Presentation, Viewport, ViewportMap};

/// How long a frame may take before the window is hidden.
pub const STALL: Duration = Duration::from_secs(1);

/// How long [`View::attach`] waits for the graphics card to be ready.
const READY: Duration = Duration::from_secs(20);

/// How long a view that is dropped waits for each of its threads to end, before it leaves it.
const ENDING: Duration = Duration::from_secs(2);

/// A rectangle of the parent's client area, in device pixels, from its top left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    /// The widest and highest a view may be, as the surfaces of the cards are.
    pub const MOST: u32 = 16384;

    fn checked(self) -> Result<Rect, ViewError> {
        if self.width > Self::MOST || self.height > Self::MOST {
            return Err(ViewError::Rect(format!(
                "a view of {}×{} is larger than {} on a side",
                self.width,
                self.height,
                Self::MOST
            )));
        }
        Ok(self)
    }
}

/// The native handle of the window that a view is made in, as the platform has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawParent {
    /// An `HWND`.
    Windows(isize),
    /// An `NSView *` of the desktop's window, in the desktop's own process: never touched by the
    /// engine, which is shown there by the number of its context ([`View::ca_context`]).
    MacOS(usize),
}

impl RawParent {
    /// The handle of a parent of this platform, written in decimal, as a client sends it: an
    /// `HWND` on Windows, which may be written as signed or unsigned, and an `NSView *` on macOS.
    /// None if it is not a whole number of this platform's handles, or is 0.
    #[must_use]
    pub fn from_decimal(text: &str) -> Option<RawParent> {
        let value: i128 = text.parse().ok()?;
        if value == 0 {
            return None;
        }
        if cfg!(target_os = "macos") {
            usize::try_from(value).ok().map(RawParent::MacOS)
        } else {
            // A handle written unsigned, as a Node Buffer of 8 bytes reads, is the same bits.
            let bits = u64::try_from(value)
                .ok()
                .or_else(|| i64::try_from(value).ok().map(i64::cast_unsigned))?;
            isize::try_from(bits.cast_signed())
                .ok()
                .map(RawParent::Windows)
        }
    }
}

/// Why a view cannot be made or used.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ViewError {
    /// The parent is not a window.
    #[error("the parent is not a window: {0}")]
    Parent(String),
    /// The rectangle is not one that a view can have.
    #[error("{0}")]
    Rect(String),
    /// The viewport cannot be represented by the drawing coordinates.
    #[error("{0}")]
    Viewport(String),
    /// The window could not be made.
    #[error("the window of the view cannot be made: {0}")]
    Window(String),
    /// Nothing can be drawn: no graphics card, or none that draws in the window.
    #[error("the view cannot draw: {0}")]
    Gpu(String),
    /// The window was destroyed, with its parent.
    #[error("the window of the view was destroyed with its parent")]
    Gone,
    /// Views are not made on this platform, or of this kind of parent.
    #[error("{0}")]
    Unsupported(String),
}

impl ViewError {
    /// A word for the error, for a program to read.
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            ViewError::Parent(_) => "parent",
            ViewError::Rect(_) => "rect",
            ViewError::Viewport(_) => "viewport",
            ViewError::Window(_) => "window",
            ViewError::Gpu(_) => "gpu",
            ViewError::Gone => "gone",
            ViewError::Unsupported(_) => "unsupported",
        }
    }
}

/// What happened to a view, as it is reported to whoever made it: for its log, and what the
/// pointer did on it, where it is asked to take it.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The graphics card is ready to draw in the window, at first and on each card given since:
    /// the name of its adapter and of the API, and how the process is aware of the DPI of
    /// monitors (`per_monitor_v2` on Windows, as it must be).
    Ready {
        adapter: String,
        backend: String,
        dpi_awareness: String,
    },
    /// A frame took more than [`STALL`]: the window is hidden.
    Stalled,
    /// The frame that stalled returned, after so many milliseconds.
    Recovered { millis: u64 },
    /// The device of the card that the view draws with was lost: the view draws again once it
    /// is given another ([`View::use_gpu`]).
    DeviceLost { message: String },
    /// The surface of the window was lost, and is made again.
    SurfaceLost,
    /// The native window was destroyed. Emitted once, after releasing the view state lock.
    Gone,
    /// Internal successful-present wakeup; emitted only after releasing Shared.
    Presented(Presentation),
    /// What the view shows changed, as the monitor or the view was set: whether Windows has HDR
    /// on for the monitor of the window, whether the view shows HDR, and the peak and white of
    /// SDR of the monitor, in nits, where it says them (rounded; [`View::display`] has them as
    /// they were read).
    Display {
        hdr_on: bool,
        hdr_shown: bool,
        peak_nits: Option<u32>,
        sdr_white_nits: Option<u32>,
    },
    /// Something went wrong that the view goes on from: a picture that cannot be drawn, an
    /// error of the card.
    Error { message: String },
    /// The pointer did something on the view, which takes it ([`View::take_pointer`]).
    Pointer(Pointer),
}

/// The cursor that a view that takes the pointer shows over itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    /// The arrow.
    #[default]
    Arrow,
    /// A cross, to pick a colour.
    Crosshair,
    /// Arrows four ways, to move a thing.
    Move,
    /// Arrows left and right.
    ResizeEw,
    /// Arrows up and down.
    ResizeNs,
    /// None: the system's cursor is hidden over the view, as a tool of the engine draws its own
    /// there (the ring of a brush, [`marks::Marks::rings`]).
    None,
}

impl Cursor {
    /// Its name, as it is written.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Arrow => "arrow",
            Self::Crosshair => "crosshair",
            Self::Move => "move",
            Self::ResizeEw => "resize_ew",
            Self::ResizeNs => "resize_ns",
            Self::None => "none",
        }
    }
}

/// What reports the [`Event`]s of a view. It is called on the view's threads, and must not
/// block.
pub type Report = Arc<dyn Fn(Event) + Send + Sync>;

/// Make the process ready for views, once, before it makes any window: on Windows it is made
/// aware of the DPI of each monitor (`PER_MONITOR_AWARE_V2`), as Electron is, so that the
/// rectangles that the page sends in device pixels are the window's. [`View::attach`] does it
/// too; a program that makes windows of its own calls it first.
pub fn prepare_process() {
    native::prepare_process();
}

/// A picture to draw, as the caller last asked.
enum Pending {
    Nothing,
    Frame(Frame),
    Clear,
}

enum Frame {
    Picture(Arc<NativePicture>, i16, Option<u64>),
    /// The device identity prevents recovery from binding an old texture to a new device.
    Texture {
        texture: Arc<wgpu::Texture>,
        gpu: Arc<Gpu>,
        tag: Option<u64>,
        overlay: Option<Arc<window_overlay::WindowOverlay>>,
        /// Where the texture lies in the picture shown, where it is a part of a larger one.
        region: Option<Region>,
    },
}

/// Where a composed texture lies in a larger picture that the view shows
/// ([`View::present_texture_region`]): a photo, of which only the part that is seen is drawn,
/// at the resolution that it is seen at. The view lays out, zooms, pans and maps the pointer by
/// the picture, as it does by a texture shown whole; the texture is drawn over its rectangle,
/// and the rest of the picture black.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    /// The width and height of the picture, in its pixels: what the viewport's scale counts.
    pub picture: (u32, u32),
    /// The rectangle of the picture that the texture holds, in its pixels: left, top, width and
    /// height. It may reach beyond the picture.
    pub rect: [f64; 4],
}

impl Region {
    /// The region, if the view can draw it: a picture of 1 to [`Rect::MOST`] pixels on a side,
    /// and a rectangle of finite numbers, wider and higher than nothing.
    ///
    /// # Errors
    /// It is not so ([`ViewError::Viewport`]).
    pub fn checked(self) -> Result<Region, ViewError> {
        let (width, height) = self.picture;
        let sided = |side: u32| (1..=Rect::MOST).contains(&side);
        let [_, _, rect_width, rect_height] = self.rect;
        if !sided(width)
            || !sided(height)
            || !self.rect.iter().all(|value| value.is_finite())
            || rect_width <= 0.0
            || rect_height <= 0.0
        {
            return Err(ViewError::Viewport(format!(
                "a region {:?} of a picture of {width}×{height} cannot be drawn",
                self.rect
            )));
        }
        Ok(self)
    }
}

/// What the threads of a view share.
pub(crate) struct Shared {
    state: Mutex<State>,
    /// Wakes the drawer.
    wake: Condvar,
    /// Wakes the watchdog.
    watch: Condvar,
    report: Report,
}

/// What is changed only while it is locked.
#[allow(
    clippy::struct_excessive_bools,
    reason = "flags of the view, each set by another hand"
)]
pub(crate) struct State {
    /// The picture to draw next, if a new one was asked for.
    pending: Pending,
    /// Oriented dimensions of the latest submitted picture, retained when the drawer takes
    /// Pending into an in-flight job. Clear means no next picture. Device replacement keeps
    /// this evidence because a CPU picture may be uploaded again without a new submission.
    submitted_picture: Option<(u32, u32)>,
    /// Where the caller wants the window.
    rect: Rect,
    /// Whether the caller wants the window shown.
    shown: bool,
    /// Whether the watchdog hid the window.
    stalled: bool,
    /// The size that the window has, once its thread has made it so.
    size: (u32, u32),
    /// Whether there is something new to draw.
    dirty: bool,
    /// Whether the view is ending.
    quit: bool,
    /// Whether the window was destroyed.
    gone: bool,
    /// Whether a test asked for the device to be lost.
    lose_device: bool,
    /// How long a test asked the next frame to hang.
    stall: Option<Duration>,
    /// The last rotation that was not a quarter turn, as it was reported.
    odd_rotation: Option<i16>,
    /// When the frame being drawn was begun.
    busy_since: Option<Instant>,
    /// How many frames were presented.
    presented: u64,
    /// The card to draw with, the last one given.
    gpu: Arc<Gpu>,
    /// Tells the view when that card is lost.
    gpu_watch: Option<Watch>,
    /// Whether the view may show HDR, where the monitor has it on.
    hdr_allowed: bool,
    /// What the desktop last told of the EDR of the screen that the window is on: what the
    /// drawer takes the monitor to be on macOS ([`View::tell_screen`]).
    screen: Option<display::Edr>,
    /// What the pictures given hold.
    content: Content,
    /// What the view shows, as its drawer last found.
    display: Option<Display>,
    /// Requested geometry, captured by the drawer with each job.
    viewport: Viewport,
    ui_scale: f32,
    /// Geometry and identity of the last successful presentation, never of a pending frame.
    presentation: Option<Presentation>,
    /// Whether it takes the pointer, and the cursor that it shows then.
    pointer: Option<Cursor>,
    /// What it follows of the pointer that the page tells it, where the page does
    /// ([`pointer::FROM_PAGE`]).
    followed: pointer::Followed,
    /// What a page has the view draw over its picture, captured by the drawer with each job.
    marks: Option<Arc<marks::Marks>>,
}

impl State {
    /// Whether the window is to be seen.
    pub(crate) fn visible(&self) -> bool {
        self.shown && !self.stalled
    }

    #[cfg_attr(
        not(any(windows, target_os = "macos")),
        allow(dead_code, reason = "only a view of Windows or macOS is laid")
    )]
    pub(crate) fn rect(&self) -> Rect {
        self.rect
    }

    /// Whether it takes the pointer, and the cursor that it shows then.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn pointer(&self) -> Option<Cursor> {
        self.pointer
    }

    /// Where a point of the window is on the frame drawn, and whether it is on it.
    pub(crate) fn on_picture(&self, point: (i32, i32)) -> Option<((f64, f64), bool)> {
        let map = self.presentation?.map?;
        (self.size == map.surface).then(|| map.on_picture(point))
    }

    /// `pointer` laid on the frame drawn: where it is on it, whether it is on it, and the
    /// presentation that it was laid on.
    fn laid(&self, pointer: Pointer) -> Pointer {
        let on = self.on_picture(pointer.window);
        Pointer {
            picture: on.map(|(at, _)| at),
            inside: on.is_some_and(|(_, inside)| inside),
            presentation: self.presentation,
            ..pointer
        }
    }

    /// The window has been given the size of its rectangle by its thread.
    #[cfg_attr(
        not(any(windows, target_os = "macos")),
        allow(dead_code, reason = "only a view of Windows or macOS is sized")
    )]
    pub(crate) fn sized(&mut self, size: (u32, u32)) {
        self.size = size;
        self.dirty = true;
    }
}

impl Shared {
    fn new(rect: Rect, gpu: Arc<Gpu>, report: Report) -> Self {
        Self {
            state: Mutex::new(State {
                pending: Pending::Nothing,
                submitted_picture: None,
                rect,
                shown: true,
                stalled: false,
                size: (0, 0),
                dirty: true,
                quit: false,
                gone: false,
                lose_device: false,
                stall: None,
                odd_rotation: None,
                busy_since: None,
                presented: 0,
                gpu,
                gpu_watch: None,
                hdr_allowed: true,
                screen: None,
                content: Content::Sdr,
                display: None,
                viewport: Viewport::Fit,
                ui_scale: 1.0,
                presentation: None,
                pointer: None,
                followed: pointer::Followed::default(),
                marks: None,
            }),
            wake: Condvar::new(),
            watch: Condvar::new(),
            report,
        }
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change the state, and wake the drawer.
    pub(crate) fn change(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.lock());
        self.wake.notify_all();
    }

    /// The window must be drawn again: it was uncovered, or shown.
    #[cfg_attr(
        not(windows),
        allow(dead_code, reason = "told by WM_PAINT, on Windows")
    )]
    pub(crate) fn expose(&self) {
        self.change(|state| state.dirty = true);
    }

    /// The window was destroyed, by its parent or by the view.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn window_gone(&self) {
        let first = {
            let mut state = self.lock();
            let first = !state.gone;
            state.gone = true;
            state.presentation = None;
            state.submitted_picture = None;
            first
        };
        self.wake.notify_all();
        self.watch.notify_all();
        if first {
            self.report(Event::Gone);
        }
    }

    /// Publish only after present returned, using that job's map and device. A device change
    /// or window destruction during drawing must not resurrect an invalidated presentation.
    fn presented(&self, gpu: &Arc<Gpu>, tag: Option<u64>, map: Option<ViewportMap>) {
        let mut state = self.lock();
        state.presented += 1;
        if !state.gone && !gpu.is_lost() && Arc::ptr_eq(&state.gpu, gpu) {
            state.presentation = Some(Presentation {
                serial: state.presented,
                tag,
                map,
            });
            let shown = state.presentation.expect("set above");
            drop(state);
            self.report(Event::Presented(shown));
        }
    }

    pub(crate) fn report(&self, event: Event) {
        (self.report)(event);
    }
}

/// A thread of a view, which can be waited for a while and then left.
struct Worker {
    handle: JoinHandle<()>,
    /// Closed when the thread ends, however it ends.
    ended: mpsc::Receiver<()>,
}

impl Worker {
    fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<Worker, ViewError> {
        let (alive, ended) = mpsc::channel::<()>();
        let handle = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let _alive = alive;
                work();
            })
            .map_err(|error| ViewError::Window(format!("cannot start a thread: {error}")))?;
        Ok(Worker { handle, ended })
    }

    /// Wait for the thread to end, for at most `within`; past that, it is left to end alone.
    /// Whether it ended.
    fn finish(self, within: Duration) -> bool {
        if let Err(mpsc::RecvTimeoutError::Timeout) = self.ended.recv_timeout(within) {
            return false;
        }
        let _ = self.handle.join();
        true
    }
}

/// A child window that a picture is drawn in. Dropping it destroys the window and ends its
/// threads.
pub struct View {
    shared: Arc<Shared>,
    native: native::Native,
    syncer: native::Syncer,
    drawer: Option<Worker>,
    watchdog: Option<Worker>,
    adapter: String,
    backend: String,
}

impl View {
    /// Make a view in `parent`, at `rect` of its client area, and make `gpu`, the engine's
    /// graphics card, ready to draw in it; it is shown, black. This waits for the window to be
    /// made, by a thread of the view, and for its surface: call it where blocking is allowed.
    ///
    /// # Errors
    /// The parent is not a window of this platform ([`ViewError::Parent`],
    /// [`ViewError::Unsupported`]), the rectangle is too large, the window cannot be made, or the
    /// card cannot draw in it ([`ViewError::Gpu`]).
    pub fn attach(parent: RawParent, rect: Rect, gpu: Arc<Gpu>) -> Result<View, ViewError> {
        Self::attach_reporting(parent, rect, gpu, Arc::new(|_| {}))
    }

    /// As [`View::attach`], reporting what happens to the view to `report`.
    ///
    /// # Errors
    /// As [`View::attach`].
    pub fn attach_reporting(
        parent: RawParent,
        rect: Rect,
        gpu: Arc<Gpu>,
        report: Report,
    ) -> Result<View, ViewError> {
        Self::attach_with_hdr(parent, rect, gpu, report, true)
    }

    /// As [`View::attach_reporting`], allowed HDR or not from its first frame
    /// ([`View::allow_hdr`]).
    ///
    /// # Errors
    /// As [`View::attach`].
    pub fn attach_with_hdr(
        parent: RawParent,
        rect: Rect,
        gpu: Arc<Gpu>,
        report: Report,
        hdr_allowed: bool,
    ) -> Result<View, ViewError> {
        Self::attach_on_screen(parent, rect, gpu, report, hdr_allowed, None)
    }

    /// As [`View::attach_with_hdr`], on a screen of which the desktop told `screen`
    /// ([`View::tell_screen`]) from its first frame.
    ///
    /// # Errors
    /// As [`View::attach`].
    pub fn attach_on_screen(
        parent: RawParent,
        rect: Rect,
        gpu: Arc<Gpu>,
        report: Report,
        hdr_allowed: bool,
        screen: Option<Edr>,
    ) -> Result<View, ViewError> {
        let rect = rect.checked()?;
        prepare_process();
        let shared = Arc::new(Shared::new(rect, Arc::clone(&gpu), report));
        {
            let mut state = shared.lock();
            state.hdr_allowed = hdr_allowed;
            state.screen = screen;
        }
        let watch = watch_gpu(&shared, &gpu);
        shared.lock().gpu_watch = Some(watch);
        drop(gpu);
        let native = native::Native::open(parent, rect, &shared)?;
        let syncer = native.syncer();
        let (ready, readied) = mpsc::channel();
        let drawer = Worker::spawn("clavilux-view-draw", {
            let shared = Arc::clone(&shared);
            let syncer = syncer.clone();
            let handle = native.handle();
            move || screen::run(&shared, &syncer, handle, &ready)
        });
        let mut view = View {
            shared,
            native,
            syncer,
            drawer: None,
            watchdog: None,
            adapter: String::new(),
            backend: String::new(),
        };
        view.drawer = Some(drawer?);
        match readied.recv_timeout(READY) {
            Ok(Ok((adapter, backend))) => {
                view.adapter = adapter;
                view.backend = backend;
            }
            Ok(Err(message)) => return Err(ViewError::Gpu(message)),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Err(ViewError::Gpu(format!(
                    "the graphics card was not ready within {} s",
                    READY.as_secs()
                )))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(ViewError::Gpu(
                    "the drawer ended before the graphics card was ready".into(),
                ))
            }
        }
        view.watchdog = Some(Worker::spawn("clavilux-view-watchdog", {
            let shared = Arc::clone(&view.shared);
            let syncer = view.syncer.clone();
            move || watchdog(&shared, &syncer)
        })?);
        Ok(view)
    }

    /// Move the view to `rect` of the parent's client area. It returns at once; the window's
    /// thread moves the window, and the picture is drawn again at its new size.
    ///
    /// # Errors
    /// The rectangle is too large, or the window was destroyed with its parent.
    pub fn place(&self, rect: Rect) -> Result<(), ViewError> {
        let rect = rect.checked()?;
        self.alive(|state| state.rect = rect)
    }

    /// Set the pixel ratio used to render and hit-test on-screen controls.
    ///
    /// # Errors
    /// The ratio is invalid or the view has been destroyed.
    pub fn set_ui_scale(&self, scale: f32) -> Result<(), ViewError> {
        if !scale.is_finite() || !(0.1..=16.0).contains(&scale) {
            return Err(ViewError::Viewport("invalid display scale".into()));
        }
        self.alive(|state| {
            state.ui_scale = scale;
            state.dirty = true;
        })
    }

    /// Show the view, or hide it, as while an overlay of the page lies over it. It returns at
    /// once. A view that is hidden draws nothing; it draws the newest picture once it is shown.
    ///
    /// # Errors
    /// The window was destroyed with its parent.
    pub fn show(&self, shown: bool) -> Result<(), ViewError> {
        self.alive(|state| {
            state.shown = shown;
            state.dirty = true;
        })
    }

    /// Change the state of a view whose window is there, and have the window's thread make the
    /// window match it.
    fn alive(&self, change: impl FnOnce(&mut State)) -> Result<(), ViewError> {
        let mut state = self.shared.lock();
        if state.gone {
            return Err(ViewError::Gone);
        }
        change(&mut state);
        drop(state);
        self.shared.wake.notify_all();
        self.syncer.sync();
        Ok(())
    }

    /// Draw `picture`, turned `rotation` degrees clockwise, fitted into the view: `rotation` as
    /// the media has it ([`clavilux_media::VideoFacts::rotation`]), taken modulo 360, so that
    /// -90 is 270. A rotation that is not a quarter turn is drawn as none, and reported once
    /// ([`Event::Error`]). It returns at once: the picture is drawn by the view's drawer, and a
    /// picture that comes before the last one was drawn takes its place. The view keeps the
    /// picture it drew last, to draw it again as the window changes, until the next one or
    /// [`View::clear`].
    pub fn present(&self, picture: Arc<NativePicture>, rotation: i16) {
        self.present_picture(picture, rotation, None);
    }

    /// As [`View::present`], carrying an opaque producer frame identity through redraws.
    pub fn present_tagged(&self, picture: Arc<NativePicture>, rotation: i16, tag: u64) {
        self.present_picture(picture, rotation, Some(tag));
    }

    fn present_picture(&self, picture: Arc<NativePicture>, rotation: i16, tag: Option<u64>) {
        let mut odd = None;
        self.shared.change(|state| {
            if rotation.rem_euclid(90) == 0 {
                state.odd_rotation = None;
            } else if state.odd_rotation != Some(rotation) {
                state.odd_rotation = Some(rotation);
                odd = Some(rotation);
            }
            state.submitted_picture = Some(if quarter_turns(rotation) % 2 == 1 {
                (picture.height, picture.width)
            } else {
                (picture.width, picture.height)
            });
            state.pending = Pending::Frame(Frame::Picture(picture, rotation, tag));
            state.dirty = true;
        });
        if let Some(rotation) = odd {
            self.shared.report(Event::Error {
                message: format!(
                    "a picture turned {rotation} degrees, not a quarter turn, is drawn unturned"
                ),
            });
        }
    }

    /// Present an already composed, gamma-encoded RGBA frame from the engine's shared GPU,
    /// fitted with black bars. Composition must be submitted before this call. Keep the
    /// texture's contents unchanged while the view holds it; use another target for the next
    /// frame. The view holds its own reference until replacement or clearing.
    ///
    /// # Errors
    /// The window is gone, or `gpu` is not the view's current device (including recovery from
    /// device loss). The caller must recompose on the replacement device before retrying.
    pub fn present_texture(
        &self,
        texture: Arc<wgpu::Texture>,
        gpu: Arc<Gpu>,
    ) -> Result<(), ViewError> {
        self.present_rgb(texture, gpu, None, None, None)
    }

    /// As [`View::present_texture`], carrying an opaque producer frame identity.
    ///
    /// # Errors
    /// As for [`View::present_texture`].
    pub fn present_texture_tagged(
        &self,
        texture: Arc<wgpu::Texture>,
        gpu: Arc<Gpu>,
        tag: u64,
    ) -> Result<(), ViewError> {
        self.present_rgb(texture, gpu, Some(tag), None, None)
    }

    /// Submit one composed frame with its evaluated Window controls. The overlay shares the
    /// texture's lifetime and producer tag; it is drawn only on the final display surface.
    /// `None` suppresses Window OSC (for example when Image Wipe or Split owns the view).
    ///
    /// # Errors
    /// As for [`View::present_texture`].
    pub fn present_texture_overlay(
        &self,
        texture: Arc<wgpu::Texture>,
        gpu: Arc<Gpu>,
        tag: u64,
        overlay: Option<Arc<window_overlay::WindowOverlay>>,
    ) -> Result<(), ViewError> {
        self.present_rgb(texture, gpu, Some(tag), overlay, None)
    }

    /// As [`View::present_texture`], of a texture that holds `region.rect` of a larger picture
    /// of `region.picture` pixels: the view shows that picture, its viewport and the pointer
    /// going by its pixels, with the texture drawn over its rectangle and black elsewhere. A
    /// producer that draws only what is seen draws again as the viewport or the window changes
    /// ([`View::geometry`]).
    ///
    /// # Errors
    /// As for [`View::present_texture`]; or the region is not one that can be drawn
    /// ([`Region::checked`]).
    pub fn present_texture_region(
        &self,
        texture: Arc<wgpu::Texture>,
        gpu: Arc<Gpu>,
        tag: Option<u64>,
        region: Region,
    ) -> Result<(), ViewError> {
        let region = region.checked()?;
        self.present_rgb(texture, gpu, tag, None, Some(region))
    }

    /// As [`View::present_texture_region`], tagged, with the Window controls evaluated for it as
    /// [`View::present_texture_overlay`] has them: a photo, of which only the part that is seen is
    /// drawn, with the windows of the Color page over it. The overlay is in pixels of the whole
    /// picture (`region.picture`), as the viewport and the pointer are; `None` draws none.
    ///
    /// # Errors
    /// As for [`View::present_texture_region`].
    pub fn present_texture_region_overlay(
        &self,
        texture: Arc<wgpu::Texture>,
        gpu: Arc<Gpu>,
        tag: u64,
        region: Region,
        overlay: Option<Arc<window_overlay::WindowOverlay>>,
    ) -> Result<(), ViewError> {
        let region = region.checked()?;
        self.present_rgb(texture, gpu, Some(tag), overlay, Some(region))
    }

    /// The viewport that the view is asked to show its picture by, and the size that its window
    /// is asked to be, in device pixels: what a producer that draws only the part of a picture
    /// that is seen ([`View::present_texture_region`]) draws for.
    #[must_use]
    pub fn geometry(&self) -> (Viewport, (u32, u32)) {
        let state = self.shared.lock();
        (state.viewport, (state.rect.width, state.rect.height))
    }

    fn present_rgb(
        &self,
        texture: Arc<wgpu::Texture>,
        gpu: Arc<Gpu>,
        tag: Option<u64>,
        overlay: Option<Arc<window_overlay::WindowOverlay>>,
        region: Option<Region>,
    ) -> Result<(), ViewError> {
        let mut state = self.shared.lock();
        if state.gone {
            return Err(ViewError::Gone);
        }
        if !Arc::ptr_eq(&state.gpu, &gpu) || gpu.is_lost() {
            return Err(ViewError::Gpu(
                "the composed frame is not on the view's current device".into(),
            ));
        }
        state.submitted_picture =
            Some(region.map_or((texture.width(), texture.height()), |region| region.picture));
        state.pending = Pending::Frame(Frame::Texture {
            texture,
            gpu,
            tag,
            overlay,
            region,
        });
        state.dirty = true;
        drop(state);
        self.shared.wake.notify_all();
        Ok(())
    }

    /// Whether the window of the view was destroyed, with its parent: then nothing more is
    /// drawn, [`View::place`] and [`View::show`] fail with [`ViewError::Gone`], and the view is
    /// to be let go and attached again.
    #[must_use]
    pub fn is_gone(&self) -> bool {
        self.shared.lock().gone
    }

    /// Draw with `gpu` from now on: the card that the engine made in place of one that was
    /// lost ([`Event::DeviceLost`]). The surface is made again on it, and the last picture drawn
    /// again, as the view is next drawn. It returns at once; a card that is the one the view
    /// draws with already changes nothing.
    pub fn use_gpu(&self, gpu: Arc<Gpu>) {
        if Arc::ptr_eq(&self.shared.lock().gpu, &gpu) {
            return;
        }
        // Watched before it is given, unlocked: one that is lost already is reported at once.
        let watch = watch_gpu(&self.shared, &gpu);
        let old = {
            let mut state = self.shared.lock();
            state.gpu = gpu;
            state.presentation = None;
            state.dirty = true;
            state.gpu_watch.replace(watch)
        };
        drop(old);
        self.shared.wake.notify_all();
    }

    /// The card that the view draws with, the last one given.
    #[must_use]
    pub fn gpu(&self) -> Arc<Gpu> {
        Arc::clone(&self.shared.lock().gpu)
    }

    /// Draw black, and let the last picture go.
    pub fn clear(&self) {
        self.shared.change(|state| {
            state.pending = Pending::Clear;
            state.submitted_picture = None;
            state.dirty = true;
        });
    }

    /// Take the pointer, showing `cursor` over the view, or let it go (none), as it is at first.
    /// While it takes it, the mouse over the view is the view's, not the page's beneath it, and
    /// what it does there is reported ([`Event::Pointer`]). It returns at once; the window's thread
    /// enables or disables the window.
    ///
    /// # Errors
    /// The window was destroyed with its parent.
    pub fn take_pointer(&self, cursor: Option<Cursor>) -> Result<(), ViewError> {
        self.alive(|state| {
            match (state.pointer.is_some(), cursor.is_some()) {
                (true, false) => state.followed.retire(),
                (false, true) => state.followed.retake(),
                _ => {}
            }
            state.pointer = cursor;
        })
    }

    /// Whether the view takes the pointer, and the cursor that it shows then.
    #[must_use]
    pub fn pointer(&self) -> Option<Cursor> {
        self.shared.lock().pointer
    }

    /// Tell the view what the pointer did over it, as the page that it lies over saw it, where
    /// the page tells it ([`pointer::FROM_PAGE`]). While the view takes the pointer, it reports it
    /// ([`Event::Pointer`]) as the window of a view reports what the pointer does over it on
    /// Windows, laid on the frame drawn; else it is passed over. Whether anything was reported.
    ///
    /// # Errors
    /// The view reads the pointer itself on this system ([`ViewError::Unsupported`]), or it was
    /// closed.
    pub fn input(&self, input: &Input) -> Result<bool, ViewError> {
        if !pointer::FROM_PAGE {
            return Err(ViewError::Unsupported(
                "the view reads the pointer from its own window on this system".into(),
            ));
        }
        let reported: Vec<Pointer> = {
            let mut state = self.shared.lock();
            if state.gone {
                return Err(ViewError::Gone);
            }
            if state.pointer.is_none() {
                return Ok(false);
            }
            let told = state.followed.told(input);
            told.into_iter()
                .map(|pointer| state.laid(pointer))
                .collect()
        };
        let any = !reported.is_empty();
        for pointer in reported {
            self.shared.report(Event::Pointer(pointer));
        }
        Ok(any)
    }

    /// The buttons of the mouse held now, a bit each as [`Pointer::buttons`] has them: as the
    /// system has them on Windows; where the page tells the pointer, as it last told them while
    /// the view took it, and none while it does not. None where nothing says.
    #[must_use]
    pub fn held_buttons(&self) -> Option<u8> {
        if pointer::FROM_PAGE {
            let state = self.shared.lock();
            state.pointer.is_some().then(|| state.followed.buttons())
        } else {
            pointer::held_buttons()
        }
    }

    /// Draw `marks` over the composed picture that the view shows, where it is of their size,
    /// from now on, in place of those given before; or none. It returns at once; the picture
    /// that the view shows is drawn again with them, and no new picture is needed.
    ///
    /// # Errors
    /// The window was destroyed with its parent.
    pub fn set_marks(&self, marks: Option<Arc<marks::Marks>>) -> Result<(), ViewError> {
        let mut state = self.shared.lock();
        if state.gone {
            return Err(ViewError::Gone);
        }
        state.marks = marks;
        state.dirty = true;
        drop(state);
        self.shared.wake.notify_all();
        Ok(())
    }

    /// The marks that the view draws over its picture, the last given.
    #[must_use]
    pub fn marks(&self) -> Option<Arc<marks::Marks>> {
        self.shared.lock().marks.clone()
    }

    /// Allow the view to show HDR where Windows has HDR on for the monitor that its window is on,
    /// or keep it to SDR ("Display HDR On Viewers If Available", RM20 p244). Allowed unless told
    /// otherwise. It returns at once; the picture is drawn again as it is to be shown.
    pub fn allow_hdr(&self, allowed: bool) {
        self.shared.change(|state| {
            if state.hdr_allowed != allowed {
                state.hdr_allowed = allowed;
                state.dirty = true;
            }
        });
    }

    /// Tell the view what the screen that its window is on says of its extended dynamic range, as
    /// the desktop reads it on macOS (none: a window on no screen), where the drawer cannot read
    /// it itself ([`display`] has how it is taken). It returns at once; the picture is drawn again
    /// as it is to be shown. Elsewhere it is kept, and the drawer reads the monitor itself.
    pub fn tell_screen(&self, screen: Option<Edr>) {
        self.shared.change(|state| {
            if state.screen != screen {
                state.screen = screen;
                state.dirty = true;
            }
        });
    }

    /// Say what the pictures given to the view hold: SDR (as unless told otherwise), or HDR of a
    /// transfer and peak, so that they are mapped onto the monitor as they are to be. It returns
    /// at once; the picture is drawn again.
    pub fn set_content(&self, content: Content) {
        self.shared.change(|state| {
            if state.content != content {
                state.content = content;
                state.dirty = true;
            }
        });
    }

    /// What the view shows, and what the monitor of its window said of itself, as the drawer last
    /// found as it drew: none before its first frame.
    #[must_use]
    pub fn display(&self) -> Option<Display> {
        self.shared.lock().display
    }

    /// The name of the graphics adapter that the view was made with.
    #[must_use]
    pub fn adapter(&self) -> &str {
        &self.adapter
    }

    /// The API that it draws with (`Dx12`, `Metal`).
    #[must_use]
    pub fn backend(&self) -> &str {
        &self.backend
    }

    /// The native handle of the view's own window (an `HWND`; on macOS its `CAMetalLayer *`): for
    /// checks of the window itself, as the tests and Task 19 make.
    #[must_use]
    pub fn raw_handle(&self) -> usize {
        self.native.handle()
    }

    /// The number of the context of Core Animation that holds the view's layer, which the
    /// desktop shows in its window with a `CALayerHost` of it: on macOS; none elsewhere, where
    /// the view is a window in the desktop's.
    #[must_use]
    pub fn ca_context(&self) -> Option<u32> {
        #[cfg(target_os = "macos")]
        {
            Some(self.native.context())
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    /// Where the view's layer lies, in device pixels from the corner of the host, and whether it
    /// is seen, as Core Animation has it: for the tests, on macOS; none elsewhere.
    #[cfg(feature = "test-hooks")]
    #[must_use]
    pub fn laid(&self) -> Option<(Rect, bool)> {
        #[cfg(target_os = "macos")]
        {
            Some(self.native.laid())
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    /// Whether the view's layer asks Core Animation for extended dynamic range, as it does while
    /// it shows HDR: for the tests, on macOS; none elsewhere.
    #[cfg(feature = "test-hooks")]
    #[must_use]
    pub fn wants_edr(&self) -> Option<bool> {
        #[cfg(target_os = "macos")]
        {
            Some(self.native.wants_edr())
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    /// The name of the colour space that the view's layer declares, from which Core Animation
    /// matches its colours to those of the screen (`kCGColorSpaceSRGB` in SDR): for the tests, on
    /// macOS; none where the layer declares none, its values sent to the screen unmatched, and
    /// none elsewhere.
    #[cfg(feature = "test-hooks")]
    #[must_use]
    pub fn colour_space(&self) -> Option<String> {
        #[cfg(target_os = "macos")]
        {
            self.native.colour_space()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    /// How many frames were presented so far.
    #[must_use]
    pub fn presented(&self) -> u64 {
        self.shared.lock().presented
    }

    /// The last successful presentation; none before the first, or after surface invalidation.
    #[must_use]
    pub fn presentation(&self) -> Option<Presentation> {
        self.shared.lock().presentation
    }

    /// Prepare or accept navigation while checking the actual surface and successful map
    /// under the same state lock. Returning a setting acknowledges the request, not a present.
    ///
    /// # Errors
    /// A lost window, absent/stale presentation, changed pan dimensions, or invalid input.
    pub fn navigate(
        &self,
        operation: Option<Navigation>,
    ) -> Result<(Viewport, ViewportMap), ViewError> {
        let mut state = self.shared.lock();
        if state.gone {
            return Err(ViewError::Gone);
        }
        let shown = state
            .presentation
            .and_then(|p| p.map)
            .filter(|map| {
                map.surface == state.size && map.surface == (state.rect.width, state.rect.height)
                    && state.submitted_picture == Some(map.picture)
            })
            .ok_or_else(|| {
                ViewError::Viewport(
                    "navigation needs a successful map of the current surface and submitted picture".into(),
                )
            })?;
        if let Some(operation) = operation {
            state.viewport = operation
                .apply(state.viewport, shown)
                .map_err(|message| ViewError::Viewport(message.into()))?;
            state.dirty = true;
        }
        let requested = state.viewport;
        drop(state);
        if operation.is_some() {
            self.shared.wake.notify_all();
        }
        Ok((requested, shown))
    }

    /// Change only the viewer geometry. The old map remains current until the redraw presents.
    ///
    /// # Errors
    /// Invalid numeric geometry, or a window that has gone.
    pub fn set_viewport(&self, viewport: Viewport) -> Result<(), ViewError> {
        let viewport = viewport
            .checked()
            .map_err(|message| ViewError::Viewport(message.into()))?;
        self.alive(|state| {
            state.viewport = viewport;
            state.dirty = true;
        })
    }

    /// Lose the device of the card that the view draws with, as a driver reset would: for the
    /// tests, which see it reported, give the view another card, and see it draw again.
    #[cfg(feature = "test-hooks")]
    pub fn lose_device(&self) {
        self.shared.change(|state| {
            state.lose_device = true;
            state.dirty = true;
        });
    }

    /// Make the next frame hang for `hang` before it is drawn, as a card that hangs would: for
    /// the tests, which see the watchdog hide the view and show it again.
    #[cfg(feature = "test-hooks")]
    pub fn stall_for(&self, hang: Duration) {
        self.shared.change(|state| {
            state.stall = Some(hang);
            state.dirty = true;
        });
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.shared.change(|state| state.quit = true);
        self.shared.watch.notify_all();
        // The drawer lets the surface go before the window is destroyed. A drawer that hangs
        // in the card is left, and lets it go when it returns.
        if let Some(drawer) = self.drawer.take() {
            drawer.finish(ENDING);
        }
        if let Some(watchdog) = self.watchdog.take() {
            watchdog.finish(ENDING);
        }
        self.native.close(ENDING);
    }
}

/// Hide the window while a frame takes more than [`STALL`], until it returns.
fn watchdog(shared: &Shared, syncer: &native::Syncer) {
    let mut state = shared.lock();
    loop {
        if state.quit || state.gone {
            return;
        }
        let Some(since) = state.busy_since else {
            state = shared
                .watch
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        let now = Instant::now();
        if state.stalled || now < since + STALL {
            // Wait for the frame to end, or to stall.
            let wait = (since + STALL).saturating_duration_since(now);
            let wait = if state.stalled { STALL } else { wait };
            state = shared
                .watch
                .wait_timeout(state, wait)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            continue;
        }
        state.stalled = true;
        drop(state);
        shared.report(Event::Stalled);
        syncer.sync();
        state = shared.lock();
    }
}

/// Report [`Event::DeviceLost`] once `gpu`, given to the view, is lost (at once, if it is lost
/// already), and wake the drawer, to let the surface on it go.
fn watch_gpu(shared: &Arc<Shared>, gpu: &Gpu) -> Watch {
    let shared = Arc::downgrade(shared);
    gpu.when_lost(move |why: &str| {
        if let Some(shared) = shared.upgrade() {
            // Clear before the reporter can supply a replacement device. A late callback
            // from the previous device must not erase a healthy device's presentation.
            shared.change(|state| {
                state.dirty = true;
                if state.gpu.is_lost() {
                    state.presentation = None;
                }
            });
            shared.report(Event::DeviceLost {
                message: why.to_owned(),
            });
        }
    })
}

/// A frame is begun: the watchdog watches it.
pub(crate) fn frame_begun(shared: &Shared) {
    shared.lock().busy_since = Some(Instant::now());
    shared.watch.notify_all();
}

/// A frame has ended, presented or not: a window that the watchdog hid is shown again, if it is
/// meant to be, and drawn.
pub(crate) fn frame_ended(shared: &Shared, syncer: &native::Syncer) {
    let mut state = shared.lock();
    let since = state.busy_since.take();
    let recovered = state.stalled;
    if recovered {
        state.stalled = false;
        state.dirty = true;
    }
    drop(state);
    shared.watch.notify_all();
    if recovered {
        let millis = since.map_or(0, |since| {
            u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
        });
        shared.report(Event::Recovered { millis });
        syncer.sync();
        shared.wake.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gone_is_reported_once_and_without_the_view_state_lock() {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let shared = Arc::new_cyclic(|weak: &std::sync::Weak<Shared>| {
            let weak = weak.clone();
            let count = Arc::clone(&count);
            Shared::new(
                Rect::default(),
                Arc::clone(&gpu),
                Arc::new(move |event| {
                    if matches!(event, Event::Gone) {
                        let shared = weak.upgrade().unwrap();
                        let state = shared
                            .state
                            .try_lock()
                            .expect("Gone callback can reenter the view");
                        assert!(state.gone);
                        assert!(state.presentation.is_none());
                        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }),
            )
        });
        shared.window_gone();
        shared.window_gone();
        assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    #[test]
    fn a_lost_or_replaced_device_cannot_publish_a_presentation_from_its_old_job() {
        let Some(old_gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let new_gpu = Gpu::new(clavilux_compose::Preference::HighPerformance).unwrap();
        let shared = Arc::new(Shared::new(
            Rect::default(),
            Arc::clone(&old_gpu),
            Arc::new(|_| {}),
        ));
        let map = Viewport::Fit.map((100, 100), (100, 50), 0);
        shared.presented(&old_gpu, Some(1), map);
        {
            let mut state = shared.lock();
            state.gpu = Arc::clone(&new_gpu);
            state.presentation = None;
        }
        shared.presented(&old_gpu, Some(2), map);
        assert!(shared.lock().presentation.is_none());
        let _watch = watch_gpu(&shared, &new_gpu);
        shared.presented(&new_gpu, Some(3), map);
        assert_eq!(shared.lock().presentation.unwrap().tag, Some(3));
        new_gpu.mark_lost("presentation regression test");
        assert!(shared.lock().presentation.is_none());
        shared.presented(&new_gpu, Some(4), map);
        assert!(shared.lock().presentation.is_none());
    }

    #[test]
    fn only_a_successful_presentation_publishes_its_geometry_and_old_jobs_cannot_restore_a_gone_surface(
    ) {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let shared = Shared::new(Rect::default(), Arc::clone(&gpu), Arc::new(|_| {}));
        let old = Viewport::Fit.map((100, 100), (100, 50), 0).unwrap();
        shared.lock().sized((100, 100));
        assert!(shared.lock().on_picture((0, 25)).is_none());
        shared.presented(&gpu, Some(7), Some(old));
        let first = shared.lock().presentation.unwrap();
        {
            let mut state = shared.lock();
            state.viewport = Viewport::Scale {
                scale: 3.0,
                center: [0.0, 0.0],
            };
            state.pending = Pending::Clear;
            assert_eq!(state.presentation, Some(first));
            assert_eq!(state.on_picture((0, 25)), Some(((0.5, 0.5), true)));
            state.sized((101, 100));
            assert!(state.on_picture((0, 25)).is_none());
        }
        let next = Viewport::Fit.map((101, 100), (50, 100), 0).unwrap();
        shared.presented(&gpu, Some(8), Some(next));
        assert_eq!(shared.lock().presentation.unwrap().tag, Some(8));
        shared.presented(&gpu, None, None);
        assert!(shared.lock().presentation.unwrap().map.is_none());
        shared.window_gone();
        shared.presented(&gpu, Some(7), Some(old));
        assert!(shared.lock().presentation.is_none());
    }

    #[test]
    fn a_parent_is_read_in_decimal_as_this_platform_has_it() {
        assert_eq!(RawParent::from_decimal("0"), None);
        assert_eq!(RawParent::from_decimal(""), None);
        assert_eq!(RawParent::from_decimal("12x"), None);
        assert_eq!(RawParent::from_decimal("1.5"), None);
        if cfg!(target_os = "macos") {
            assert_eq!(
                RawParent::from_decimal("4096"),
                Some(RawParent::MacOS(4096))
            );
            assert_eq!(RawParent::from_decimal("-1"), None);
        } else {
            assert_eq!(
                RawParent::from_decimal("11407328"),
                Some(RawParent::Windows(11_407_328))
            );
            // Signed and unsigned, the same bits.
            assert_eq!(RawParent::from_decimal("-2"), Some(RawParent::Windows(-2)));
            assert_eq!(
                RawParent::from_decimal("18446744073709551614"),
                Some(RawParent::Windows(-2))
            );
            assert_eq!(RawParent::from_decimal("18446744073709551616"), None);
        }
    }

    #[test]
    fn a_rect_larger_than_a_surface_is_refused() {
        let rect = Rect {
            x: -5,
            y: 0,
            width: Rect::MOST,
            height: 1,
        };
        assert_eq!(rect.checked(), Ok(rect));
        let error = Rect {
            width: Rect::MOST + 1,
            ..rect
        }
        .checked()
        .unwrap_err();
        assert_eq!(error.reason(), "rect");
    }
}
