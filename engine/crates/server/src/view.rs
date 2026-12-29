//! The methods `view.*`: the picture drawn by the engine in a window of its own inside the
//! desktop's window (see `clavilux-view`, and `PROTOCOL.md`).
//!
//! Each monitor has at most one view, belonging to the engine, not the connection that made
//! it: it stays when that connection closes, and goes when detached or replaced on that monitor,
//! or when the engine ends. A view is made and destroyed on threads where blocking is
//! allowed: its own threads make and serve the window, and the card is made ready on one of them.
//!
//! The transport hands the view its pictures ([`ViewSlot`]): the slot is locked only for a
//! moment, to hand a picture over or to put a view in or take it out, never while a view is made
//! or destroyed.
//!
//! The view draws with the engine's card ([`Graphics`]), made when the first view is attached.
//! The viewer subscribes to it: each card made in place of one that was lost is given to the view
//! there is then; and a view that reports its card lost is given the card that is there, made
//! anew if need be.
//!
//! Whether the views may show HDR, where Windows has it on for their monitor ("Display HDR On
//! Viewers If Available", RM20 p244), is a setting of the viewer, for both monitors, allowed
//! unless `view.display` says otherwise; each view attached since is given it. On macOS, where
//! the engine cannot read the screen of the desktop's window, the desktop tells what it says of
//! its extended dynamic range (`view.screen`), which is kept and given in the same way.
//!
//! A view takes the pointer while a connection of the desktop asks it to (`view.pointer`), for a
//! tool of the page that is used on the picture; what the pointer does there is told to that
//! connection alone, as `view.pointer` notifications ([`pointer`](mod@pointer)), and given whole
//! to the tap of a tool of the engine bound to it ([`Tap`], [`Viewer::tap`]). On macOS no event
//! of the system reaches the view: the page tells it what the pointer does over it (`view.input`),
//! once told that the view takes the pointer (`view.pointer_taken`).
//!
//! A page of the desktop may have the view of the timeline monitor draw lines and dots over its
//! picture (`view.overlay`): the motion path of a clip on the Edit page. They are that
//! connection's, drawn until it says otherwise or closes, and given to a view made in place of
//! the one that drew them.

// Public within the crate, so that a tool of the engine names `view::pointer::Tap` as well as
// `view::Tap`.
pub mod pointer;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, PoisonError};

use clavilux_compose::ShaderCompiler;
use clavilux_view::marks::{DotKind, Dots, Marks};
use clavilux_view::{
    Button, Cursor, Edr, Event, Gpu, Input, Navigation, Output, Pen, PointerKind, RawParent, Rect,
    View, ViewError, Viewport,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;
use serde_json::value::RawValue;
use tokio::sync::Mutex;

use crate::gpu::{Graphics, Subscription};
use crate::log::log;
use crate::queue;
use crate::rpc::{self, Fault};
use crate::session::Kind;
use pointer::Pointers;
pub use pointer::Tap;

/// Where the view of the engine is, if one is attached: shared with the transport, which hands
/// it pictures.
pub type ViewSlot = Arc<std::sync::Mutex<Option<AttachedView>>>;

/// One successful attachment, independent of its monitor or native handle.
pub struct AttachedView {
    pub instance: u64,
    view: View,
}
impl std::ops::Deref for AttachedView {
    type Target = View;
    fn deref(&self) -> &View {
        &self.view
    }
}

/// The source and the edited timeline have separate pictures, windows and playheads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Monitor {
    Source,
    Timeline,
}

impl Monitor {
    pub(crate) fn index(self) -> usize {
        match self {
            Self::Source => 0,
            Self::Timeline => 1,
        }
    }
}

/// The view of the engine, if one is attached.
pub struct Viewer {
    /// Whether the engine is headless, and so draws in no window.
    headless: bool,
    slots: [ViewSlot; 2],
    /// The card that the view draws with.
    graphics: Arc<Graphics>,
    /// Gives the view each card made in place of one that was lost.
    _subscription: Subscription,
    /// Held while a method changes the view, so that one is done before the next begins.
    busy: Mutex<()>,
    /// Whether the views may show HDR.
    hdr: AtomicBool,
    /// What the desktop last told of the extended dynamic range of the screen of its window.
    screen: std::sync::Mutex<Option<ScreenEdr>>,
    /// Who is told what the pointer does on each view, while one takes it.
    pointers: Pointers,
    pub frames: crate::presentation::Registry,
    next_instance: AtomicU64,
    /// Viewer-only geometry, retained when a native window is replaced or detached.
    viewports: std::sync::Mutex<[Viewport; 2]>,
    /// What a page has the view of each monitor draw over its picture, and the connection
    /// that asked: retained when a native window is replaced, until that connection closes.
    /// Shared with the photo monitor, which gives it back to the view ([`Viewer::page_marks`]).
    overlays: Arc<std::sync::Mutex<[Option<Asked>; 2]>>,
}

/// The marks that a page has a view draw over its picture, with the connection that asked.
type Asked = (u64, Arc<Marks>);

/// One pointer ownership change in the existing view-operation order. Native preparation
/// happens without State; the caller publishes the sink while committing its State change.
pub struct PointerChange<'a> {
    viewer: &'a Viewer,
    _busy: tokio::sync::MutexGuard<'a, ()>,
    asked: TakePointer,
    connection: u64,
    sender: queue::Sender,
    before: Option<Cursor>,
    previous_owner: Option<u64>,
}

impl PointerChange<'_> {
    pub fn owned_by(&self, connection: u64) -> bool {
        self.previous_owner == Some(connection)
    }

    pub async fn apply(&self) -> Result<(), Fault> {
        let cursor = self.asked.on.then_some(Cursor::from(self.asked.cursor));
        let taken = self
            .viewer
            .with_view_ordered(self.asked.monitor, |view| view.take_pointer(cursor))
            .await;
        if self.asked.on {
            taken?;
        }
        Ok(())
    }

    /// Restore the native cursor captured under this turn, with State already released.
    pub async fn rollback(&self) {
        let _ = self
            .viewer
            .with_view_ordered(self.asked.monitor, |view| view.take_pointer(self.before))
            .await;
    }

    pub fn commit(&self) -> serde_json::Value {
        let monitor = self.asked.monitor;
        if self.asked.on {
            if let Some((instance, shown)) = self.viewer.presentation_snapshot(monitor) {
                self.viewer.frames.observe(monitor, instance, shown);
            }
            self.viewer.pointers.tell(
                monitor,
                self.connection,
                self.sender.clone(),
                Some(Cursor::from(self.asked.cursor)),
            );
        } else {
            self.viewer.pointers.stop(monitor);
        }
        json!({"monitor":monitor,"on":self.asked.on,"cursor":self.asked.on.then_some(self.asked.cursor)})
    }
}

/// The params of `view.attach`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Attach {
    monitor: Monitor,
    parent: String,
    scale: Option<f32>,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

/// The params of `view.place`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Place {
    monitor: Monitor,
    scale: Option<f32>,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

/// The params of `view.show`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Show {
    monitor: Monitor,
    shown: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Detach {
    monitor: Monitor,
}

/// The params of `view.pointer`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TakePointer {
    monitor: Monitor,
    on: bool,
    #[serde(default)]
    cursor: CursorName,
}

/// The cursor shown over a view that takes the pointer, as it is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum CursorName {
    #[default]
    Arrow,
    Crosshair,
    Move,
    ResizeEw,
    ResizeNs,
    /// No cursor: a tool of the engine draws its own over the picture.
    None,
}

impl From<CursorName> for Cursor {
    fn from(name: CursorName) -> Cursor {
        match name {
            CursorName::Arrow => Cursor::Arrow,
            CursorName::Crosshair => Cursor::Crosshair,
            CursorName::Move => Cursor::Move,
            CursorName::ResizeEw => Cursor::ResizeEw,
            CursorName::ResizeNs => Cursor::ResizeNs,
            CursorName::None => Cursor::None,
        }
    }
}

/// The params of `view.input`: what the pointer did over the view of a monitor, oldest first.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Told {
    monitor: Monitor,
    events: Vec<ToldEvent>,
}

/// What the pointer did, as `view.input` tells it, and as `view.pointer` tells it back.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the keys held, as the page tells them"
)]
struct ToldEvent {
    kind: KindName,
    #[serde(default)]
    button: Option<ButtonName>,
    #[serde(default)]
    buttons: Vec<ButtonName>,
    x: i32,
    y: i32,
    #[serde(default)]
    delta: i16,
    #[serde(default)]
    clicks: u8,
    #[serde(default)]
    shift: bool,
    #[serde(default)]
    ctrl: bool,
    #[serde(default)]
    alt: bool,
    #[serde(default)]
    pen: Option<ToldPen>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum KindName {
    Down,
    Move,
    Leave,
    Wheel,
    Up,
    Cancel,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ButtonName {
    Left,
    Right,
    Middle,
}

impl From<ButtonName> for Button {
    fn from(name: ButtonName) -> Button {
        match name {
            ButtonName::Left => Button::Left,
            ButtonName::Right => Button::Right,
            ButtonName::Middle => Button::Middle,
        }
    }
}

/// What a pen told of itself, as `view.input` tells it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToldPen {
    pressure: f32,
    #[serde(default)]
    tilt: [f32; 2],
    #[serde(default)]
    eraser: bool,
    #[serde(default)]
    barrel: bool,
}

impl ToldEvent {
    /// What the view is told of it; a fault where it is not what the pointer can do.
    fn input(&self) -> Result<Input, Fault> {
        let kind = match self.kind {
            KindName::Down => PointerKind::Down,
            KindName::Move => PointerKind::Move,
            KindName::Leave => PointerKind::Leave,
            KindName::Wheel => PointerKind::Wheel,
            KindName::Up => PointerKind::Up,
            KindName::Cancel => PointerKind::Cancel,
        };
        let pressed = matches!(self.kind, KindName::Down | KindName::Up);
        if pressed != self.button.is_some() {
            return Err(Fault::params(
                "view.input names the button of a down or an up, and of nothing else",
            ));
        }
        let pen = self
            .pen
            .as_ref()
            .map(|pen| {
                let tilted = pen
                    .tilt
                    .iter()
                    .all(|tilt| tilt.is_finite() && tilt.abs() <= 90.0);
                if !(0.0..=1.0).contains(&pen.pressure) || !tilted {
                    return Err(Fault::params(
                        "the pressure of a pen is from 0 to 1, and its tilt from -90 to 90 \
                         degrees each way",
                    ));
                }
                Ok(Pen {
                    pressure: pen.pressure,
                    tilt: pen.tilt,
                    eraser: pen.eraser,
                    barrel: pen.barrel,
                })
            })
            .transpose()?;
        let bit = |name: &ButtonName| match name {
            ButtonName::Left => 1,
            ButtonName::Right => 2,
            ButtonName::Middle => 4,
        };
        Ok(Input {
            kind,
            button: self.button.map(Button::from),
            buttons: self.buttons.iter().fold(0, |held, name| held | bit(name)),
            window: (self.x, self.y),
            delta: self.delta,
            clicks: self.clicks,
            shift: self.shift,
            ctrl: self.ctrl,
            alt: self.alt,
            pen,
        })
    }
}

/// The params of `view.display`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DisplayParams {
    #[serde(default)]
    hdr: Option<bool>,
}

/// The params of `view.screen`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(
    clippy::option_option,
    reason = "a screen left out, null and given are told apart"
)]
struct ScreenParams {
    /// Left out, what is kept is asked for; null, the window is on no screen.
    #[serde(default, deserialize_with = "told_screen")]
    edr: Option<Option<ScreenEdr>>,
}

/// A screen that is written, even as `null`, as some: so that a window on no screen is told
/// from a question.
#[allow(
    clippy::option_option,
    reason = "a screen left out and null are told apart"
)]
fn told_screen<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<ScreenEdr>>, D::Error> {
    Option::<ScreenEdr>::deserialize(deserializer).map(Some)
}

/// What the screen of the desktop's window says of its extended dynamic range, as `NSScreen`
/// has it and `view.screen` tells it: multiples of its white of SDR.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ScreenEdr {
    current: f64,
    potential: f64,
    reference: f64,
}

impl ScreenEdr {
    /// The most that a screen is taken to say: far beyond any.
    const MOST: f64 = 10_000.0;

    /// Refused where a value is below 0 or beyond [`Self::MOST`].
    fn checked(self) -> Result<ScreenEdr, Fault> {
        let whole = |value: f64| (0.0..=Self::MOST).contains(&value);
        if whole(self.current) && whole(self.potential) && whole(self.reference) {
            Ok(self)
        } else {
            Err(Fault::params(format!(
                "what view.screen tells of a screen is numbers from 0 to {}: {self:?}",
                Self::MOST
            )))
        }
    }

    /// As the view takes it.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "multiples of a white, within ScreenEdr::MOST"
    )]
    fn edr(self) -> Edr {
        Edr {
            current: self.current as f32,
            potential: self.potential as f32,
            reference: self.reference as f32,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewportQuery {
    monitor: Monitor,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Center {
    x: f64,
    y: f64,
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
enum ViewportBase {
    Fit,
    Scale { scale: f64, center: Center },
}
impl From<ViewportBase> for Viewport {
    fn from(base: ViewportBase) -> Self {
        match base {
            ViewportBase::Fit => Self::Fit,
            ViewportBase::Scale { scale, center } => Self::Scale {
                scale,
                center: [center.x, center.y],
            },
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NavigationGeometry {
    surface: (u32, u32),
    picture: (u32, u32),
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "lowercase", deny_unknown_fields)]
enum ViewportNavigation {
    Prepare {
        monitor: Monitor,
        instance: Option<u64>,
    },
    Zoom {
        monitor: Monitor,
        instance: u64,
        factor: f64,
        at: Option<Center>,
    },
    Pan {
        monitor: Monitor,
        instance: u64,
        base: ViewportBase,
        geometry: NavigationGeometry,
        offset: Center,
    },
    Scale {
        monitor: Monitor,
        instance: u64,
        scale: f64,
    },
    Fit {
        monitor: Monitor,
        instance: u64,
    },
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
enum ViewportSetting {
    Fit {
        monitor: Monitor,
    },
    Scale {
        monitor: Monitor,
        scale: f64,
        center: Center,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ViewportParams {
    Query(ViewportQuery),
    Set(ViewportSetting),
    Navigate(ViewportNavigation),
}

const ATTACH: &str = r#"{"monitor":"source"|"timeline", "parent": "<handle in decimal>", "x": 0, "y": 0, "width": 640, "height": 360}"#;
const PLACE: &str =
    r#"{"monitor":"source"|"timeline", "x": 0, "y": 0, "width": 640, "height": 360}"#;
const SHOW: &str = r#"{"monitor":"source"|"timeline", "shown": true | false}"#;
const DISPLAY: &str = r#"{"hdr"?: true | false}"#;
const SCREEN: &str = r#"{"edr"?: {"current": 1.0, "potential": 16.0, "reference": 0.0} | null}"#;
const VIEWPORT: &str = "query {monitor}; absolute {monitor,mode:fit|scale,...}; navigation {monitor,operation:prepare|zoom|pan|scale|fit,instance,...}; see PROTOCOL.md";
const POINTER: &str = r#"{"monitor":"source"|"timeline", "on": true | false, "cursor"?: "arrow" | "crosshair" | "move" | "resize_ew" | "resize_ns" | "none"}"#;
const INPUT: &str = r#"{"monitor":"source"|"timeline", "events": [{"kind": "down" | "move" | "wheel" | "up" | "cancel", "button"?: "left" | "right" | "middle", "buttons"?: ["left", ...], "x": 0, "y": 0, "delta"?: 120, "clicks"?: 1, "shift"?: false, "ctrl"?: false, "alt"?: false, "pen"?: {"pressure": 1.0, "tilt"?: [0, 0], "eraser"?: false, "barrel"?: false}}, ...]}"#;
/// How many events `view.input` tells at most at once.
pub const INPUT_MOST: usize = 256;
const OVERLAY: &str = r#"{"monitor":"timeline", "overlay"?: {"canvas": [1920, 1080], "lines"?: [[[x, y], ...], ...], "dots"?: [{"kind": "tick" | "key" | "active" | "current", "at": [[x, y], ...]}, ...]} | null}"#;

/// The most points that the lines and the dots of an overlay have together.
pub const OVERLAY_POINTS: usize = 32_768;
/// How far from the corner of the picture a point of an overlay may lie, in its pixels: far
/// beyond any picture, and well within what the card counts exactly.
const OVERLAY_REACH: f64 = 1e7;

/// The params of `view.overlay`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(
    clippy::option_option,
    reason = "an overlay left out, null and given are told apart"
)]
struct OverlayParams {
    monitor: Monitor,
    /// Left out, the overlay that is drawn is asked for; null, nothing is to be drawn.
    #[serde(default, deserialize_with = "written")]
    overlay: Option<Option<Drawn>>,
}

/// An overlay that is written, even as `null`, as some: so that one to be cleared is told from
/// a question.
#[allow(
    clippy::option_option,
    reason = "an overlay left out and null are told apart"
)]
fn written<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<Drawn>>, D::Error> {
    Option::<Drawn>::deserialize(deserializer).map(Some)
}

/// What a page has a view draw, as it is written: lines and dots in pixels of a picture of
/// `canvas` pixels.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Drawn {
    canvas: (u32, u32),
    #[serde(default)]
    lines: Vec<Vec<[f64; 2]>>,
    #[serde(default)]
    dots: Vec<DrawnDots>,
    /// A rectangle of the picture, `[left, top, width, height]`, outside which it is darkened.
    #[serde(default)]
    shade: Option<[f64; 4]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DrawnDots {
    kind: DotName,
    at: Vec<[f64; 2]>,
}

/// What a dot marks, as it is written.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DotName {
    Tick,
    Key,
    Active,
    Current,
}

impl From<DotName> for DotKind {
    fn from(name: DotName) -> DotKind {
        match name {
            DotName::Tick => DotKind::Tick,
            DotName::Key => DotKind::Key,
            DotName::Active => DotKind::Active,
            DotName::Current => DotKind::Current,
        }
    }
}

impl Drawn {
    /// The marks that the view draws, once they are checked: a picture that a view may show,
    /// no more points than [`OVERLAY_POINTS`], and each within reach of the picture.
    fn marks(self) -> Result<Marks, Fault> {
        let refused =
            |message: String| Fault::params(message).with_data(json!({"reason":"overlay"}));
        let (width, height) = self.canvas;
        if width == 0 || height == 0 || width > Rect::MOST || height > Rect::MOST {
            return Err(refused(format!(
                "the canvas of view.overlay is the size of a picture, from 1 to {} on a side, and {width}×{height} is not one",
                Rect::MOST
            )));
        }
        let points = self.lines.iter().map(Vec::len).sum::<usize>()
            + self.dots.iter().map(|dots| dots.at.len()).sum::<usize>();
        if points > OVERLAY_POINTS {
            return Err(refused(format!(
                "an overlay has at most {OVERLAY_POINTS} points in its lines and dots, and this one has {points}"
            )));
        }
        let near = |point: &[f64; 2]| point.iter().all(|v| v.abs() <= OVERLAY_REACH);
        if !self.lines.iter().flatten().all(near)
            || !self.dots.iter().flat_map(|dots| &dots.at).all(near)
        {
            return Err(refused(format!(
                "a point of an overlay lies within {OVERLAY_REACH} pixels of the corner of its picture"
            )));
        }
        if let Some(shade) = self.shade {
            let [_, _, width, height] = shade;
            if !shade.iter().all(|v| v.abs() <= OVERLAY_REACH) || width < 0.0 || height < 0.0 {
                return Err(refused(format!(
                    "the shade of an overlay is a rectangle of no less than nothing each way within {OVERLAY_REACH} pixels of the corner of its picture, and {shade:?} is not one"
                )));
            }
        }
        Ok(Marks {
            picture: self.canvas,
            shade: self.shade,
            lines: self.lines,
            dots: self
                .dots
                .into_iter()
                .map(|dots| Dots {
                    kind: dots.kind.into(),
                    at: dots.at,
                })
                .collect(),
            // The rings and the ants are the engine's own, never a page's.
            ..Marks::default()
        })
    }
}

impl Viewer {
    // For the tests of the ownership of the view, which have a window of Windows to put it in, or
    // on macOS a context of Core Animation of its own.
    #[cfg(all(test, any(windows, target_os = "macos")))]
    pub async fn test_busy(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.busy.lock().await
    }

    #[cfg(all(test, any(windows, target_os = "macos")))]
    pub fn test_pointer_owner(&self, monitor: Monitor) -> Option<u64> {
        self.pointers.owner(monitor)
    }

    pub fn new(headless: bool, graphics: Arc<Graphics>) -> Self {
        let slots: [ViewSlot; 2] = std::array::from_fn(|_| Arc::new(std::sync::Mutex::new(None)));
        let subscription = graphics.subscribe({
            let slots = slots.each_ref().map(Arc::downgrade);
            move |gpu| {
                for slot in &slots {
                    give(slot, Arc::clone(&gpu));
                }
            }
        });
        let frames = crate::presentation::Registry::default();
        Self {
            headless,
            slots,
            graphics,
            _subscription: subscription,
            busy: Mutex::new(()),
            hdr: AtomicBool::new(true),
            screen: std::sync::Mutex::new(None),
            pointers: Pointers::new(frames.clone()),
            frames,
            next_instance: AtomicU64::new(0),
            viewports: std::sync::Mutex::new([Viewport::Fit; 2]),
            overlays: Arc::new(std::sync::Mutex::new([None, None])),
        }
    }

    /// `view.overlay`, of the connection `connection` of the desktop: have the view of the
    /// timeline monitor draw lines and dots over its picture, in place of those drawn before
    /// (whoever asked for them), or none; or, with no `overlay`, say what it draws. What is
    /// to be drawn is kept where no view is attached yet, and given to the next.
    pub async fn overlay(
        &self,
        kind: Kind,
        connection: u64,
        params: Option<&RawValue>,
    ) -> Result<serde_json::Value, Fault> {
        let method = "view.overlay";
        self.check(kind, method)?;
        let asked: OverlayParams = rpc::params(method, OVERLAY, params)?;
        let monitor = asked.monitor;
        if monitor != Monitor::Timeline {
            // The picture of the source monitor is media, turned as it says: the page has
            // nothing to draw over it, and no pixels of a canvas to draw it in.
            return Err(
                Fault::params("view.overlay draws over the timeline monitor alone")
                    .with_data(json!({"reason":"monitor"})),
            );
        }
        let _busy = self.busy.lock().await;
        let mut overlays = self.overlays.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(drawn) = asked.overlay else {
            let kept = overlays[monitor.index()].as_ref();
            return Ok(overlay_written(monitor, kept.map(|(_, marks)| &**marks)));
        };
        let marks = drawn.map(Drawn::marks).transpose()?.map(Arc::new);
        if let Some(view) = self.slots[monitor.index()]
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            // A view whose window is gone is let go by the next method that places it.
            let _ = view.set_marks(marks.clone());
        }
        let answer = overlay_written(monitor, marks.as_deref());
        overlays[monitor.index()] = marks.map(|marks| (connection, marks));
        Ok(answer)
    }

    /// What reads the marks that a page has the view of `monitor` draw over its picture
    /// (`view.overlay`), as the viewer keeps them for a view made in its place: called whenever
    /// marks of the engine's own were drawn there in their place and are done (the photo
    /// monitor's, once a tool of the Photo page is let go and no selection is shown, photo spec
    /// §7.5), it gives those that a page asked for last, or none. It locks what they are kept
    /// in, which [`Viewer::overlay`] locks before the view's slot: it is never to be called while
    /// the slot is locked.
    #[must_use]
    pub fn page_marks(
        &self,
        monitor: Monitor,
    ) -> Arc<dyn Fn() -> Option<Arc<Marks>> + Send + Sync> {
        let overlays = Arc::clone(&self.overlays);
        Arc::new(move || {
            overlays.lock().unwrap_or_else(PoisonError::into_inner)[monitor.index()]
                .as_ref()
                .map(|(_, marks)| Arc::clone(marks))
        })
    }

    /// `view.pointer`, of the connection `connection` of the desktop: have the view of a monitor
    /// take the pointer, and tell what it does there to this connection alone (in place of one
    /// that asked before), or let it go.
    pub async fn prepare_pointer(
        &self,
        kind: Kind,
        connection: u64,
        sender: &queue::Sender,
        params: Option<&RawValue>,
    ) -> Result<PointerChange<'_>, Fault> {
        let method = "view.pointer";
        self.check(kind, method)?;
        let asked: TakePointer = rpc::params(method, POINTER, params)?;
        let busy = self.busy.lock().await;
        let before = self.slots[asked.monitor.index()]
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .and_then(|v| v.pointer());
        let previous_owner = self.pointers.owner(asked.monitor);
        Ok(PointerChange {
            viewer: self,
            _busy: busy,
            asked,
            connection,
            sender: sender.clone(),
            before,
            previous_owner,
        })
    }

    /// Put `tap` on the sink of the pointer of `monitor`, where the pointer is told to
    /// `connection` (after its `view.pointer`, or a binding that takes the pointer as it does):
    /// what a tool of the engine takes of the pointer while it is bound to it. False where the
    /// pointer is told to no one or to another connection, and nothing is put; none takes the tap
    /// off without its `lost`. Once that sink is replaced, stopped or forgotten, the tap's `lost`
    /// is called.
    pub fn tap(&self, monitor: Monitor, connection: u64, tap: Option<Tap>) -> bool {
        self.pointers.tap(monitor, connection, tap)
    }

    /// Forget a connection that has ended: the views that took the pointer for it let it go,
    /// and those that drew an overlay for it draw it no more.
    pub async fn forget(&self, connection: u64) {
        let _busy = self.busy.lock().await;
        for monitor in self.pointers.forget(connection) {
            if let Some(view) = self.slots[monitor.index()]
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
            {
                let _ = view.take_pointer(None);
            }
        }
        let mut overlays = self.overlays.lock().unwrap_or_else(PoisonError::into_inner);
        for (kept, slot) in overlays.iter_mut().zip(&self.slots) {
            if kept.as_ref().is_some_and(|(owner, _)| *owner == connection) {
                *kept = None;
                if let Some(view) = slot.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
                    let _ = view.set_marks(None);
                }
            }
        }
    }

    /// Refuse a method of the view where there is none, or the client is not the desktop.
    fn check(&self, kind: Kind, method: &str) -> Result<(), Fault> {
        if self.headless {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method} in a headless engine: it draws in no window"),
            ));
        }
        if kind != Kind::Desktop {
            return Err(Fault::new(
                rpc::INVALID_REQUEST,
                format!("{method} is the desktop's: only it has the window that the view is in"),
            ));
        }
        Ok(())
    }

    /// Where the view is, for the transport.
    pub fn slot(&self, monitor: Monitor) -> ViewSlot {
        Arc::clone(&self.slots[monitor.index()])
    }

    /// Pure synchronous copy, with State -> `ViewSlot` -> View.shared. Registry guards must
    /// already be released; consult the registry only after these view guards are released.
    pub fn presentation_snapshot(
        &self,
        monitor: Monitor,
    ) -> Option<(u64, Option<clavilux_view::Presentation>)> {
        let slot = self.slots[monitor.index()]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        slot.as_ref()
            .map(|view| (view.instance, view.presentation()))
    }

    fn take(&self, monitor: Monitor) -> Option<AttachedView> {
        let old = self.slots[monitor.index()]
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.frames.activate(monitor, None);
        self.pointers.activate(monitor, None);
        old
    }

    /// Call a method `view.*` for a client of `kind`, and give its result.
    pub async fn call(
        &self,
        kind: Kind,
        method: &str,
        params: Option<&RawValue>,
    ) -> Result<serde_json::Value, Fault> {
        self.check(kind, method)?;
        match method {
            "view.attach" => {
                self.attach(rpc::params(method, ATTACH, params)?, None)
                    .await
            }
            "view.place" => {
                let place: Place = rpc::params(method, PLACE, params)?;
                let rect = Rect {
                    x: place.x,
                    y: place.y,
                    width: place.width,
                    height: place.height,
                };
                self.with_view(place.monitor, |view| {
                    view.set_ui_scale(place.scale.unwrap_or(1.0))?;
                    view.place(rect)
                })
                .await
            }
            "view.show" => {
                let show: Show = rpc::params(method, SHOW, params)?;
                self.with_view(show.monitor, |view| view.show(show.shown))
                    .await
            }
            "view.detach" => {
                let detach: Detach =
                    rpc::params(method, r#"{"monitor":"source"|"timeline"}"#, params)?;
                let _busy = self.busy.lock().await;
                let old = self.take(detach.monitor);
                let detached = old.is_some();
                drop_view(old).await;
                if detached {
                    log("view_detached", &json!({"monitor":detach.monitor}));
                }
                Ok(json!({ "detached": detached }))
            }
            "view.display" => {
                let params: DisplayParams = rpc::params(method, DISPLAY, params)?;
                Ok(self.display(params.hdr).await)
            }
            "view.screen" => {
                let params: ScreenParams = rpc::params(method, SCREEN, params)?;
                self.screen(params.edr).await
            }
            "view.viewport" => self.viewport(rpc::params(method, VIEWPORT, params)?).await,
            "view.input" => self.input(&rpc::params(method, INPUT, params)?),
            _ => Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method}"),
            )),
        }
    }

    /// `view.input`: what the pointer did over the view of a monitor, as the page that the view
    /// lies over saw it, where the page tells it ([`clavilux_view::pointer::FROM_PAGE`]). It is
    /// not ordered with the methods that change the view (it waits for none of them): it is told
    /// as it comes, as the window of a view tells it elsewhere.
    fn input(&self, told: &Told) -> Result<serde_json::Value, Fault> {
        if told.events.len() > INPUT_MOST {
            return Err(Fault::params(format!(
                "view.input tells at most {INPUT_MOST} events at once"
            )));
        }
        let inputs = told
            .events
            .iter()
            .map(ToldEvent::input)
            .collect::<Result<Vec<_>, _>>()?;
        if !clavilux_view::pointer::FROM_PAGE {
            return Err(Fault::new(
                rpc::VIEW_FAILED,
                "the view reads the pointer from its own window on this system: it is not told",
            )
            .with_data(json!({ "reason": "unsupported" })));
        }
        let slot = self.slots[told.monitor.index()]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(view) = slot.as_ref() else {
            return Err(Fault::new(rpc::VIEW_FAILED, "no view is attached")
                .with_data(json!({ "reason": "no_view", "monitor": told.monitor })));
        };
        let mut reported = 0;
        for input in &inputs {
            // A view that was let go with its window is let go by the next method that changes
            // the view, in its order.
            if view.input(input).map_err(|error| fault(&error))? {
                reported += 1;
            }
        }
        Ok(json!({
            "monitor": told.monitor,
            "taken": view.pointer().is_some(),
            "told": reported,
        }))
    }

    async fn viewport(&self, params: ViewportParams) -> Result<serde_json::Value, Fault> {
        let (monitor, requested) = match params {
            ViewportParams::Navigate(operation) => return self.navigate(operation).await,
            ViewportParams::Query(query) => (query.monitor, None),
            ViewportParams::Set(ViewportSetting::Fit { monitor }) => (monitor, Some(Viewport::Fit)),
            ViewportParams::Set(ViewportSetting::Scale {
                monitor,
                scale,
                center,
            }) => (
                monitor,
                Some(Viewport::Scale {
                    scale,
                    center: [center.x, center.y],
                }),
            ),
        };
        let requested = requested
            .map(Viewport::checked)
            .transpose()
            .map_err(Fault::params)?;
        let _busy = self.busy.lock().await;
        let mut settings = self
            .viewports
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(viewport) = requested {
            let slot = self.slots[monitor.index()]
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(view) = slot.as_ref() {
                match view.set_viewport(viewport) {
                    Ok(()) | Err(ViewError::Gone) => {}
                    Err(error) => return Err(fault(&error)),
                }
            }
            settings[monitor.index()] = viewport;
        }
        Ok(viewport_written(monitor, settings[monitor.index()]))
    }

    async fn navigate(&self, operation: ViewportNavigation) -> Result<serde_json::Value, Fault> {
        let (monitor, instance, intention) = match operation {
            ViewportNavigation::Prepare { monitor, instance } => (monitor, instance, None),
            ViewportNavigation::Zoom {
                monitor,
                instance,
                factor,
                at,
            } => (
                monitor,
                Some(instance),
                Some(Navigation::Zoom {
                    factor,
                    at: at.map(|p| (p.x, p.y)),
                }),
            ),
            ViewportNavigation::Pan {
                monitor,
                instance,
                base,
                geometry,
                offset,
            } => (
                monitor,
                Some(instance),
                Some(Navigation::Pan {
                    base: base.into(),
                    surface: geometry.surface,
                    picture: geometry.picture,
                    offset: (offset.x, offset.y),
                }),
            ),
            ViewportNavigation::Scale {
                monitor,
                instance,
                scale,
            } => (monitor, Some(instance), Some(Navigation::Scale(scale))),
            ViewportNavigation::Fit { monitor, instance } => {
                (monitor, Some(instance), Some(Navigation::Fit))
            }
        };
        let _busy = self.busy.lock().await;
        let slot = self.slots[monitor.index()]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let unavailable = || {
            Fault::new(
                rpc::VIEW_FAILED,
                "navigation native instance is unavailable",
            )
            .with_data(json!({"reason":"instance"}))
        };
        let view = slot.as_ref().ok_or_else(unavailable)?;
        if instance.is_some_and(|instance| instance != view.instance) {
            return Err(unavailable());
        }
        let (requested, shown) = view.navigate(intention).map_err(|error| fault(&error))?;
        if intention.is_some() {
            self.viewports
                .lock()
                .unwrap_or_else(PoisonError::into_inner)[monitor.index()] = requested;
        }
        let mut answer = viewport_written(monitor, requested);
        answer["instance"] = json!(view.instance);
        answer["geometry"] = json!({"surface":shown.surface,"picture":shown.picture});
        if intention.is_none() {
            if let Some(buttons) = view.held_buttons() {
                answer["buttons"] = json!([(1, "left"), (2, "right"), (4, "middle")]
                    .into_iter()
                    .filter(|(bit, _)| buttons & bit != 0)
                    .map(|(_, name)| name)
                    .collect::<Vec<_>>());
            }
        }
        Ok(answer)
    }

    /// `view.display`: allow HDR or not, where `hdr` is given, and say what each view shows.
    async fn display(&self, hdr: Option<bool>) -> serde_json::Value {
        let _busy = self.busy.lock().await;
        if let Some(hdr) = hdr {
            if self.hdr.swap(hdr, Ordering::SeqCst) != hdr {
                log("view_hdr_allowed", &json!({ "hdr": hdr }));
            }
        }
        let allowed = self.hdr.load(Ordering::SeqCst);
        let mut result = json!({ "hdr": allowed });
        for (monitor, name) in [(Monitor::Source, "source"), (Monitor::Timeline, "timeline")] {
            let slot = self.slots[monitor.index()]
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            result[name] = slot.as_ref().map_or(serde_json::Value::Null, |view| {
                view.allow_hdr(allowed);
                display_json(view.display())
            });
        }
        result
    }

    /// `view.screen`: keep what the screen of the desktop's window says of its extended dynamic
    /// range, where `edr` is given (null: the window is on no screen), and give it to each view,
    /// now and attached since; the desktop reads it on macOS, where the views take their monitor
    /// from it. It says what is kept.
    #[allow(
        clippy::option_option,
        reason = "a screen left out, null and given are told apart"
    )]
    async fn screen(&self, edr: Option<Option<ScreenEdr>>) -> Result<serde_json::Value, Fault> {
        let _busy = self.busy.lock().await;
        if let Some(edr) = edr {
            let told = edr.map(ScreenEdr::checked).transpose()?;
            let before = std::mem::replace(
                &mut *self.screen.lock().unwrap_or_else(PoisonError::into_inner),
                told,
            );
            if before != told {
                log("view_screen", &json!({ "edr": told }));
            }
            for slot in &self.slots {
                if let Some(view) = slot.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
                    view.tell_screen(told.map(ScreenEdr::edr));
                }
            }
        }
        let kept = *self.screen.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(json!({ "edr": kept }))
    }

    /// `view.attach`: make the view, in place of the one there was.
    pub async fn attach_for(
        &self,
        kind: Kind,
        params: Option<&RawValue>,
        sender: &queue::Sender,
    ) -> Result<serde_json::Value, Fault> {
        self.check(kind, "view.attach")?;
        self.attach(
            rpc::params("view.attach", ATTACH, params)?,
            Some(sender.clone()),
        )
        .await
    }

    async fn attach(
        &self,
        attach: Attach,
        sender: Option<queue::Sender>,
    ) -> Result<serde_json::Value, Fault> {
        let parent = RawParent::from_decimal(&attach.parent).ok_or_else(|| {
            Fault::params(format!(
                "the parent of view.attach is the native handle of a window, written in decimal, \
                 and {:?} is not one",
                attach.parent
            ))
            .with_data(json!({ "reason": "parent" }))
        })?;
        let rect = Rect {
            x: attach.x,
            y: attach.y,
            width: attach.width,
            height: attach.height,
        };
        let _busy = self.busy.lock().await;
        let instance = self.next_instance.fetch_add(1, Ordering::Relaxed) + 1;
        let graphics = Arc::clone(&self.graphics);
        let slot = self.slot(attach.monitor);
        let reporter = reporter(
            &graphics,
            &slot,
            attach.monitor,
            instance,
            &self.pointers,
            &self.frames,
            sender,
        );
        let hdr = self.hdr.load(Ordering::SeqCst);
        // It is on the screen that the desktop last told of, from its first frame.
        let screen = self
            .screen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .map(ScreenEdr::edr);
        let made = tokio::task::spawn_blocking(move || {
            let gpu = graphics
                .gpu()
                .map_err(|error| ViewError::Gpu(error.to_string()))?;
            let compiler = gpu.shader_compiler().map(ShaderCompiler::name);
            View::attach_on_screen(parent, rect, gpu, reporter, hdr, screen)
                .map(|view| (view, compiler))
        })
        .await
        .map_err(|error| {
            Fault::new(
                rpc::VIEW_FAILED,
                format!("the view could not be made: {error}"),
            )
            .with_data(json!({ "reason": "failed" }))
        })?;
        let (view, compiler) = made.map_err(|error| fault(&error))?;
        if let Some(scale) = attach.scale {
            view.set_ui_scale(scale).map_err(|error| fault(&error))?;
        }
        let viewport = self
            .viewports
            .lock()
            .unwrap_or_else(PoisonError::into_inner)[attach.monitor.index()];
        view.set_viewport(viewport).map_err(|error| fault(&error))?;
        // A view made in place of one that drew an overlay draws it too.
        let marks = self.overlays.lock().unwrap_or_else(PoisonError::into_inner)
            [attach.monitor.index()]
        .as_ref()
        .map(|(_, marks)| Arc::clone(marks));
        let _ = view.set_marks(marks);
        // A view made in place of one that took the pointer takes it too.
        if let Some(cursor) = self.pointers.cursor(attach.monitor) {
            let _ = view.take_pointer(Some(cursor));
        }
        let mut result =
            json!({ "adapter": view.adapter(), "backend": view.backend(), "compiler": compiler });
        let mut attached = json!({"monitor":attach.monitor, "adapter":view.adapter(), "backend":view.backend(), "compiler":compiler});
        // On macOS the desktop shows the view by hosting its context of Core Animation.
        if let Some(context) = view.ca_context() {
            result["ca_context"] = json!(context);
            attached["ca_context"] = json!(context);
        }
        log("view_attached", &attached);
        // Preparation above leaves the old view, settings and owner intact on failure.
        // A candidate reporter cannot route pointer events before its instance is activated.
        let old = slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(AttachedView { instance, view });
        self.frames.activate(attach.monitor, Some(instance));
        self.pointers.activate(attach.monitor, Some(instance));
        // Gone may have arrived during construction, before activation. Recheck after the
        // switch as well so that such a callback cannot leave a live registry for a dead view.
        let gone = {
            let slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
            slot.as_ref().is_some_and(|view| view.is_gone())
        };
        if gone {
            self.frames.gone(attach.monitor, instance);
            self.pointers.gone(attach.monitor, instance);
        }
        drop_view(old).await;
        Ok(result)
    }

    /// Do something with the view that is attached; a view whose window was destroyed, with its
    /// parent, is let go.
    async fn with_view(
        &self,
        monitor: Monitor,
        work: impl FnOnce(&View) -> Result<(), ViewError>,
    ) -> Result<serde_json::Value, Fault> {
        let _busy = self.busy.lock().await;
        self.with_view_ordered(monitor, work).await
    }

    /// The caller already holds busy, including any later pointer/State publication.
    async fn with_view_ordered(
        &self,
        monitor: Monitor,
        work: impl FnOnce(&View) -> Result<(), ViewError>,
    ) -> Result<serde_json::Value, Fault> {
        let done = {
            let slot = self.slots[monitor.index()]
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(view) = slot.as_ref() else {
                return Err(Fault::new(rpc::VIEW_FAILED, "no view is attached")
                    .with_data(json!({ "reason": "no_view", "monitor":monitor })));
            };
            work(view)
        };
        match done {
            Ok(()) => Ok(json!({})),
            Err(error) => {
                if error == ViewError::Gone {
                    drop_view(self.take(monitor)).await;
                }
                Err(fault(&error))
            }
        }
    }
}

fn viewport_written(monitor: Monitor, setting: Viewport) -> serde_json::Value {
    match setting {
        Viewport::Fit => json!({"monitor":monitor,"mode":"fit"}),
        Viewport::Scale { scale, center } => {
            json!({"monitor":monitor,"mode":"scale","scale":scale,"center":{"x":center[0],"y":center[1]}})
        }
    }
}

/// What a view draws over its picture for a page, as `view.overlay` says it: how many lines
/// and how many dots, none of either where it draws nothing.
fn overlay_written(monitor: Monitor, marks: Option<&Marks>) -> serde_json::Value {
    let lines = marks.map_or(0, |marks| marks.lines.len());
    let dots = marks.map_or(0, |marks| {
        marks.dots.iter().map(|dots| dots.at.len()).sum::<usize>()
    });
    let mut written = json!({"monitor":monitor,"lines":lines,"dots":dots});
    if marks.is_some_and(|marks| marks.shade.is_some()) {
        written["shade"] = json!(true);
    }
    written
}

/// What a view shows, as `view.display` says it: null before its first frame.
fn display_json(display: Option<clavilux_view::Display>) -> serde_json::Value {
    let Some(display) = display else {
        return serde_json::Value::Null;
    };
    let monitor = display.monitor;
    json!({
        "hdr_on": monitor.is_some_and(|monitor| monitor.hdr),
        "hdr_shown": matches!(display.output, Output::Hdr { .. }),
        "peak_nits": monitor.and_then(|monitor| monitor.peak_nits),
        "sdr_white_nits": monitor.and_then(|monitor| monitor.sdr_white_nits),
    })
}

/// Destroy a view where blocking is allowed: its threads are waited for.
async fn drop_view(view: Option<AttachedView>) {
    if let Some(view) = view {
        let _ = tokio::task::spawn_blocking(move || drop(view)).await;
    }
}

/// The error that a request is answered with when the view fails.
fn fault(error: &ViewError) -> Fault {
    let code = match error {
        ViewError::Parent(_) | ViewError::Rect(_) | ViewError::Viewport(_) => rpc::INVALID_PARAMS,
        _ => rpc::VIEW_FAILED,
    };
    Fault::new(code, error.to_string()).with_data(json!({ "reason": error.reason() }))
}

/// Give the view in the slot, if any, the card `gpu`.
fn give(slot: &std::sync::Weak<std::sync::Mutex<Option<AttachedView>>>, gpu: Arc<Gpu>) {
    if let Some(slot) = slot.upgrade() {
        if let Some(view) = slot.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            view.use_gpu(gpu);
        }
    }
}

/// What a view reports to: the log; and, once the card that it draws with is lost, the card of
/// the engine, given to it on a thread of its own: the one made in its place already, if the
/// view was given one that was lost, or else one made now (and given to every subscriber too).
fn reporter(
    graphics: &Arc<Graphics>,
    slot: &ViewSlot,
    monitor: Monitor,
    instance: u64,
    pointers: &Pointers,
    frames: &crate::presentation::Registry,
    sender: Option<queue::Sender>,
) -> clavilux_view::Report {
    let graphics = Arc::downgrade(graphics);
    let slot = Arc::downgrade(slot);
    let pointers = pointers.clone();
    let frames = frames.clone();
    let failed = AtomicBool::new(false);
    Arc::new(move |event: Event| {
        let notify =
            |kind: &str, message: Option<&str>| {
                if let Some(sender) = &sender {
                    let _ = sender.push(rpc::notification_line("view.status", &json!({
                    "monitor": monitor, "instance": instance, "kind": kind, "message": message,
                })));
                }
            };
        if let Event::Presented(shown) = event {
            // A black presentation with no picture can itself follow a failed upload.
            if shown.map.is_some()
                && failed.swap(false, Ordering::AcqRel)
                && frames.active_view(monitor, instance)
            {
                notify("recovered", None);
            }
            frames.observe(monitor, instance, Some(shown));
            return;
        }
        if let Event::Pointer(pointer) = event {
            pointers.told(monitor, instance, &pointer);
            return;
        }
        if matches!(event, Event::Gone) {
            frames.gone(monitor, instance);
            pointers.gone(monitor, instance);
        }
        let fault = match &event {
            Event::DeviceLost { message } | Event::Error { message } => {
                Some(("failed", Some(message.as_str())))
            }
            Event::SurfaceLost => Some(("failed", None)),
            Event::Stalled => Some(("stalled", None)),
            _ => None,
        };
        if let Some((kind, message)) = fault {
            if frames.active_view(monitor, instance) && !failed.swap(true, Ordering::AcqRel) {
                notify(kind, message);
            }
        }
        let lost = matches!(event, Event::DeviceLost { .. });
        if lost || matches!(event, Event::SurfaceLost) {
            frames.invalidate(monitor, instance);
        }
        // Device loss belongs to the shared GPU even if this reporter's window was replaced.
        // Keep Graphics recovery and its subscription path for both monitors.
        report(event, monitor);
        let (Some(graphics), true) = (graphics.upgrade(), lost) else {
            return;
        };
        let slot = slot.clone();
        let _ = std::thread::Builder::new()
            .name("clavilux-view-gpu".into())
            .spawn(move || match graphics.gpu() {
                Ok(gpu) => give(&slot, gpu),
                Err(_) => graphics.remake(),
            });
    })
}

/// Log what happens to the view.
fn report(event: Event, monitor: Monitor) {
    match event {
        Event::Ready {
            adapter,
            backend,
            dpi_awareness,
        } => {
            log(
                "view_ready",
                &json!({ "monitor":monitor, "adapter": adapter, "backend": backend, "dpi_awareness": dpi_awareness }),
            );
        }
        Event::Stalled => log(
            "view_stalled",
            &json!({ "monitor":monitor, "seconds": clavilux_view::STALL.as_secs() }),
        ),
        Event::Recovered { millis } => log(
            "view_recovered",
            &json!({ "monitor":monitor, "millis": millis }),
        ),
        Event::DeviceLost { message } => log(
            "view_device_lost",
            &json!({ "monitor":monitor, "message": message }),
        ),
        Event::SurfaceLost => log("view_surface_lost", &json!({ "monitor":monitor })),
        Event::Display {
            hdr_on,
            hdr_shown,
            peak_nits,
            sdr_white_nits,
        } => log(
            "view_display",
            &json!({ "monitor":monitor, "hdr_on": hdr_on, "hdr_shown": hdr_shown, "peak_nits": peak_nits, "sdr_white_nits": sdr_white_nits }),
        ),
        Event::Error { message } => log(
            "view_error",
            &json!({ "monitor":monitor, "message": message }),
        ),
        Event::Gone => log("view_gone", &json!({"monitor": monitor})),
        Event::Pointer(_) | Event::Presented(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_none_is_asked_for_and_written_by_its_name() {
        let asked: TakePointer =
            serde_json::from_value(json!({"monitor": "timeline", "on": true, "cursor": "none"}))
                .unwrap();
        assert_eq!(asked.cursor, CursorName::None);
        assert_eq!(Cursor::from(asked.cursor), Cursor::None);
        // Every other name as before.
        for (name, cursor) in [
            ("arrow", Cursor::Arrow),
            ("crosshair", Cursor::Crosshair),
            ("move", Cursor::Move),
            ("resize_ew", Cursor::ResizeEw),
            ("resize_ns", Cursor::ResizeNs),
            ("none", Cursor::None),
        ] {
            let named: CursorName = serde_json::from_value(json!(name)).unwrap();
            assert_eq!(Cursor::from(named), cursor, "{name}");
            assert_eq!(json!(named), json!(name));
        }
        // Left out, the arrow.
        let asked: TakePointer =
            serde_json::from_value(json!({"monitor": "timeline", "on": true})).unwrap();
        assert_eq!(Cursor::from(asked.cursor), Cursor::Arrow);
        // Written back by the name that it is asked for by (`view.pointer_taken`).
        for name in [
            "arrow",
            "crosshair",
            "move",
            "resize_ew",
            "resize_ns",
            "none",
        ] {
            let named: CursorName = serde_json::from_value(json!(name)).unwrap();
            assert_eq!(Cursor::from(named).name(), name);
        }
    }

    /// What `view.input` tells the view of `event`, or why not.
    fn told(event: serde_json::Value) -> Result<Input, String> {
        let event: ToldEvent = serde_json::from_value(event).map_err(|error| error.to_string())?;
        event.input().map_err(|fault| fault.message)
    }

    #[test]
    fn what_the_page_tells_of_the_pointer_is_what_the_pointer_can_do() {
        let down = told(json!({
            "kind": "down", "button": "left", "buttons": ["left", "middle"], "x": -3, "y": 7,
            "clicks": 2, "shift": true, "alt": true,
        }))
        .unwrap();
        assert_eq!(down.kind, PointerKind::Down);
        assert_eq!(down.button, Some(Button::Left));
        assert_eq!(down.buttons, 5);
        assert_eq!(down.window, (-3, 7));
        assert_eq!(
            (down.clicks, down.shift, down.ctrl, down.alt),
            (2, true, false, true)
        );
        assert_eq!(down.pen, None);
        let wheel = told(json!({"kind": "wheel", "x": 0, "y": 0, "delta": -360})).unwrap();
        assert_eq!(
            (wheel.kind, wheel.delta, wheel.buttons),
            (PointerKind::Wheel, -360, 0)
        );
        let pen = told(json!({
            "kind": "move", "buttons": ["left"], "x": 1, "y": 2,
            "pen": {"pressure": 0.5, "tilt": [-90, 45.5], "eraser": true},
        }))
        .unwrap();
        assert_eq!(
            pen.pen,
            Some(Pen {
                pressure: 0.5,
                tilt: [-90.0, 45.5],
                eraser: true,
                barrel: false
            })
        );
        // A press or a release names its button, and nothing else does.
        for wrong in [
            json!({"kind": "down", "x": 0, "y": 0}),
            json!({"kind": "up", "x": 0, "y": 0}),
            json!({"kind": "move", "button": "left", "x": 0, "y": 0}),
            json!({"kind": "cancel", "button": "right", "x": 0, "y": 0}),
        ] {
            assert!(
                told(wrong.clone()).unwrap_err().contains("button"),
                "{wrong}"
            );
        }
        // A pen presses from 0 to 1, and leans at most a right angle.
        for pen in [
            json!({"pressure": 1.5}),
            json!({"pressure": -0.1}),
            json!({"pressure": 1, "tilt": [91, 0]}),
        ] {
            let error = told(json!({"kind": "move", "x": 0, "y": 0, "pen": pen})).unwrap_err();
            assert!(error.contains("pressure"), "{error}");
        }
        // What no event says, and a kind that is none.
        assert!(told(json!({"kind": "move", "x": 0, "y": 0, "z": 1})).is_err());
        assert!(told(json!({"kind": "hover", "x": 0, "y": 0})).is_err());
        assert!(told(json!({"kind": "move", "x": 0.5, "y": 0})).is_err());
    }

    #[test]
    fn the_marks_of_a_page_have_no_rings_and_no_ants() {
        let drawn: Drawn = serde_json::from_value(json!({
            "canvas": [1920, 1080],
            "lines": [[[960, 810], [1200, 810]]],
        }))
        .unwrap();
        let marks = drawn.marks().unwrap();
        assert_eq!(marks.lines.len(), 1);
        assert_eq!(marks.rings, Vec::<clavilux_view::marks::Ring>::new());
        assert_eq!(marks.ants, Vec::<Vec<[f64; 2]>>::new());
    }
}
