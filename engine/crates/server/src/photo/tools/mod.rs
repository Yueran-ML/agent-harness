//! The tools of the Photo page (photo spec §7): the brush and the eraser, and the fill, the
//! gradient, the move and free transform tools, the selection tools, the retouching tools,
//! liquify, AI remove and the tools of beauty, each run in the engine on the photo that the
//! timeline monitor shows.
//!
//! The desktop binds a tool to the pointer of the timeline monitor (`photo.tool`, [`session`]);
//! from then on the photo monitor (`super::monitor`, on its own thread) is given every pointer of
//! the view straight from the view's pointer sink, maps it ([`input`]), and hands it to the tool
//! ([`Tool::pointer`]), which answers what changed ([`Changed`]): its marks only (the ring of a
//! brush, a marquee's outline), a look to show in place of the version's while a stroke goes on
//! (pending: its tiles staged in the pixel store, never on the disk), or the stroke done, whose
//! ops are worked out off the monitor's thread and applied as one transaction, one step to undo
//! ([`Commit`], [`commit`]). What the monitor calls back on a bound tool's behalf (the state told
//! to the binder, a commit, a job) is a [`ToolSink`], which [`session`] makes at binding.
//!
//! The shared parts every painting and retouching tool uses: the brush engine ([`stroke`]), the
//! layers they paint into ([`target`]), the ops they build ([`ops`]), what retouching samples
//! ([`sample`]), and the marks the view draws ([`marks`]). The brush and the eraser are
//! [`brush`]; the other tools are in their own modules, each with a `make` of the shape of
//! [`make`].

pub mod ai_select;
pub mod blemish;
pub mod brush;
pub mod clone;
pub mod commit;
pub mod faces;
pub mod fill;
pub mod gradient;
pub mod heal;
pub mod input;
pub mod lasso;
pub mod liquify;
pub mod marks;
pub mod marquee;
pub mod move_layer;
pub mod ops;
pub mod patch;
pub mod red_eye;
pub mod remove;
pub mod sample;
pub mod session;
pub mod spot_heal;
pub mod stroke;
pub mod target;
#[cfg(test)]
mod tests;
pub mod transform;
pub mod wand;
#[cfg(test)]
mod warped_tests;

use crate::photo::jobs::EngineParts;

pub use session::{call, is_method};

/// The kinds of tools that `photo.tool` binds (spec §7.7), as the page names them.
pub const KINDS: [&str; 19] = [
    "brush",
    "eraser",
    "fill",
    "gradient",
    "move",
    "transform",
    "marquee",
    "lasso",
    "wand",
    "heal",
    "spot_heal",
    "clone",
    "patch",
    "red_eye",
    "remove",
    "liquify",
    "blemish",
    "ai_select",
    "faces",
];

/// What a tool paints into: the target layer's pixels, or its mask (the RPC's `target`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    Pixels,
    Mask,
}

/// A tool as `photo.tool` asks for it: its kind, the layer it works on, whether it paints that
/// layer's pixels or its mask, the name of a layer it makes (in the page's language), and its
/// options as the page sent them.
#[derive(Clone, Debug)]
#[allow(
    dead_code,
    reason = "the name of a layer that a tool makes is read by the tools of wave 3"
)]
pub struct ToolSpec {
    pub kind: String,
    pub layer: Option<String>,
    pub paint: Paint,
    pub name: Option<String>,
    pub options: serde_json::Value,
}

/// A pointer of the view, mapped by the monitor (spec §7.4, [`input::event_of`]).
#[derive(Clone, Copy, Debug)]
#[allow(
    dead_code,
    reason = "its output point, the tilt, the keys and the clicks are read by the tools of wave 3"
)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "eraser and three independent modifier keys form a single pointer event"
)]
pub struct ToolEvent {
    pub kind: clavilux_view::PointerKind,
    /// Output pixels; picture pixels; picture pixels at the target's place (through the warps
    /// above it); the target pixel layer's own pixels (through its transform⁻¹; `at_target` for
    /// other targets).
    pub output: [f64; 2],
    pub at: [f64; 2],
    pub at_target: [f64; 2],
    pub on_layer: [f64; 2],
    /// How hard a pen presses, 0 to 1 (1 for the mouse), and how it leans, in degrees.
    pub pressure: f32,
    pub tilt: [f32; 2],
    /// The eraser end of a stylus, for this stroke only.
    pub eraser: bool,
    pub button: Option<clavilux_view::Button>,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// One for an ordinary down, two for a double click, zero otherwise.
    pub clicks: u8,
}

/// What `photo.tool.action` asks of a bound tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Esc: the stroke under way dropped, nothing applied.
    Cancel,
    /// Enter: what the tool holds (a free transform, a stroke under way) applied.
    Commit,
    /// The source of the healing and clone tools forgotten.
    ClearSource,
    /// The tool as it was bound: its options at their defaults.
    Reset,
}

/// What a tool works with while it runs on the monitor's thread.
#[allow(
    dead_code,
    reason = "the revision and the device pixels per picture pixel are read by the tools of wave 3"
)]
pub struct ToolContext<'a> {
    pub photo: &'a str,
    /// The project as the monitor has it, and its revision.
    pub project: &'a std::sync::Arc<clavilux_model::Project>,
    pub revision: u64,
    /// The current version's look, or the pending one while a stroke is under way.
    pub look: &'a clavilux_model::Look,
    pub store: &'a std::sync::Arc<clavilux_pixels::Store>,
    /// The monitor's drawer: what `stack::StackParts` is made with (spec §7.9c).
    pub drawer: &'a mut crate::photo::Drawer,
    /// How the look drawn is framed (over the grown picture), and its legs map (spec §6.7).
    pub framing: &'a crate::photo::geometry::Framing,
    pub legs: Option<&'a crate::photo::stack::LegsMap>,
    /// Device pixels of the view per picture pixel at the pointer, for the sizes of rings and
    /// handles.
    pub device_per_picture: f64,
    /// A number that grows with every pending look the tool makes.
    pub serial: &'a mut u64,
}

/// What a tool's answer changed.
#[derive(Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "a tool's answer is taken apart by the monitor as it is given, never kept"
)]
pub enum Changed {
    Nothing,
    /// Only what it draws changed.
    Marks,
    /// The face selected on the picture, or none after clicking outside it or resetting.
    Face(Option<String>),
    Source(Option<[f64; 2]>),
    /// What the photo shows changed: the look to show and the rectangles of the picture that
    /// changed (picture pixels: left, top, width and height).
    Pending {
        look: clavilux_model::Look,
        dirty: Vec<[f64; 4]>,
        tint: Option<crate::photo::pending::Tint>,
    },
    /// The stroke is done: run `finish` on a blocking task, then apply its ops as one
    /// transaction.
    Commit(Commit),
    /// Start a job of spec §11 for the binder (the `remove` tool, `ai_select`); the stroke ends
    /// with it.
    #[allow(dead_code, reason = "made by the remove and ai_select tools of wave 3")]
    Job {
        kind: String,
        params: serde_json::Value,
        name: Option<String>,
    },
}

/// What a commit works out off the monitor's thread ([`Commit::finish`]): a named type, as
/// clippy's `type_complexity` counts the whole of it as too much for a field.
pub type Finish =
    Box<dyn FnOnce(&EngineParts) -> Result<Vec<serde_json::Value>, ToolRefusal> + Send>;

/// What a finished stroke applies, worked out off the monitor's thread.
pub struct Commit {
    /// Worked out off the monitor's thread: the ops (JSON) of the one transaction. It captures
    /// what it needs (staged digests, planes, `Arc<Gpu>` from `context.drawer.gpu()`);
    /// `EngineParts` gives the store, the prober (`parts.prober.with(|drawer| …)` for a draw or a
    /// card of its own), the AI runtime, the project's folder.
    pub finish: Finish,
    /// What the stroke read, checked under the lock before the ops are applied (else `stale`).
    pub check: Box<dyn Fn(&clavilux_model::Project) -> bool + Send>,
    /// What it staged, unstaged once the commit is applied or refused.
    pub staged: Vec<clavilux_pixels::Digest>,
}

impl std::fmt::Debug for Commit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Commit")
            .field("staged", &self.staged)
            .finish_non_exhaustive()
    }
}

/// What a tool draws over the picture, in picture pixels; the monitor maps them to the grid
/// ([`marks`]): rings (centre and radius), lines through their points, dots and handles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolMarks {
    pub rings: Vec<([f64; 2], f64)>,
    pub lines: Vec<Vec<[f64; 2]>>,
    pub dots: Vec<[f64; 2]>,
    pub handles: Vec<[f64; 2]>,
}

/// Why a tool did not do what it was asked: a reason of the protocol, and a sentence.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolRefusal {
    pub reason: &'static str,
    pub message: String,
}

impl ToolRefusal {
    /// A refusal for `reason`, saying `message`.
    #[must_use]
    pub fn new(reason: &'static str, message: impl Into<String>) -> ToolRefusal {
        ToolRefusal {
            reason,
            message: message.into(),
        }
    }

    /// The refusal of a stroke whose version or target layer changed while it went on
    /// (`stale`).
    #[must_use]
    pub fn stale() -> ToolRefusal {
        ToolRefusal::new(
            "stale",
            "the version or the layer that the stroke changes is no longer as it began",
        )
    }
}

/// A tool bound to the pointer of the timeline monitor, run on the photo monitor's thread.
pub trait Tool: Send {
    fn repeat_at(&self) -> Option<std::time::Instant> {
        None
    }
    fn repeat(&mut self, _context: &mut ToolContext<'_>) -> Result<Changed, ToolRefusal> {
        Ok(Changed::Marks)
    }

    /// A committed pending look has been replaced by the project. Release previews that
    /// only that look kept alive before the monitor checks the next stroke's budget.
    fn settled(&mut self, _context: &ToolContext<'_>) {}

    /// What the tool does with a pointer of the view.
    ///
    /// # Errors
    /// It refuses what the pointer asks (the target layer gone or locked, for one).
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal>;

    /// The options given (`photo.tool.set`) merged into its own: only those given change.
    ///
    /// # Errors
    /// An option is not one of the tool's, or is out of its bounds.
    fn options(
        &mut self,
        context: &mut ToolContext<'_>,
        options: &serde_json::Value,
    ) -> Result<Changed, ToolRefusal>;

    /// What `photo.tool.action` asks.
    ///
    /// # Errors
    /// The tool cannot do it now.
    fn action(
        &mut self,
        context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal>;

    /// What it draws now, in picture pixels.
    fn marks(&self, context: &ToolContext<'_>) -> ToolMarks;

    /// A display-only tint while this tool is bound, also between strokes. It stages nothing.
    fn tint(&self, _context: &ToolContext<'_>) -> Option<crate::photo::pending::Tint> {
        None
    }

    /// The system cursor shown: none for tools that draw a ring.
    fn cursor(&self) -> clavilux_view::Cursor;
}

/// The tool of a spec (one arm per kind of spec §7.7, each calling `<module>::make`).
///
/// # Errors
/// There is no such kind (`kind`), or its module refuses the spec on this look (its layer, its
/// options).
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    input::prepare(context);
    match spec.kind.as_str() {
        "brush" | "eraser" => brush::make(spec, context),
        "fill" => fill::make(spec, context),
        "gradient" => gradient::make(spec, context),
        "move" => move_layer::make(spec, context),
        "transform" => transform::make(spec, context),
        "marquee" => marquee::make(spec, context),
        "lasso" => lasso::make(spec, context),
        "wand" => wand::make(spec, context),
        "heal" => heal::make(spec, context),
        "spot_heal" => spot_heal::make(spec, context),
        "clone" => clone::make(spec, context),
        "patch" => patch::make(spec, context),
        "red_eye" => red_eye::make(spec, context),
        "remove" => remove::make(spec, context),
        "liquify" => liquify::make(spec, context),
        "blemish" => blemish::make(spec, context),
        "ai_select" => ai_select::make(spec, context),
        "faces" => faces::make(spec, context),
        other => Err(ToolRefusal::new(
            "kind",
            format!("there is no tool {other} on photos"),
        )),
    }
}

/// The system cursor that a tool of `kind` shows over the view, as its pointer is taken: none
/// for the tools that draw a ring, a move cursor for the move and free transform tools, a
/// cross for the others.
#[must_use]
pub fn cursor_of(kind: &str) -> clavilux_view::Cursor {
    match kind {
        "brush" | "eraser" | "heal" | "spot_heal" | "clone" | "remove" | "liquify" | "blemish" => {
            clavilux_view::Cursor::None
        }
        "move" | "transform" => clavilux_view::Cursor::Move,
        _ => clavilux_view::Cursor::Crosshair,
    }
}

/// What the monitor calls back on a bound tool's behalf; made by `tools/session.rs` at binding.
/// Its methods never block: they hand the work to the engine's runtime.
pub trait ToolSink: Send + Sync {
    /// `photo.tool.state` to the binder (`binding`, `photo` and `kind` are added).
    fn state(&self, binding: u64, value: serde_json::Value);
    /// Run `commit` (spec §7.6 step 3) for the stroke begun at `revision`; then
    /// `ToolOrder::Committed`.
    fn commit(&self, binding: u64, commit: Commit, revision: u64);
    /// Queue a job of spec §11 asked by the binder's connection.
    fn job(&self, binding: u64, kind: String, params: serde_json::Value, name: Option<String>);
}
