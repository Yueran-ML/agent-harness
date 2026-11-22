//! What the render cache is asked to keep (the cache itself is the crate `columbina-cache`):
//! the two marks of a clip that the User mode of `DaVinci Resolve` caches by, and the settings
//! of the cache of the project (Reference Manual 20, pp. 144–145 and 200–205).
//!
//! - **Render Cache Fusion Output** of a clip: Auto, On or Off. Its picture before its grade,
//!   as its source, its retime, its composition and its stabilizer make it, is cached where it
//!   is On; is not where it is Off; and where it is Auto (as every clip is until it is set), as
//!   the mode of the project has it: in Smart mode where the engine finds the clip heavy, in
//!   User mode where the clip has a composition and the settings cache Fusion effects in User
//!   mode.
//! - **Render Cache Color Output** of a clip: on or off. The frames that the clip lies over are
//!   cached as the timeline shows them after every layer, its grade among them, and before the
//!   grade of the timeline, in either mode: the cache of a span, which is how the engine keeps
//!   the picture of a clip after its grade.
//! - The settings of the project: the mode (Off, Smart, User), the format that the entries are
//!   written in (lossless, as drawn to the bit; or lossy, in 10 bits, for the player only), and
//!   the three things that User mode caches of itself (transitions, composites, Fusion effects).
//!
//! A mark decides no pixel: a clip draws the same whether it is cached or not, and a key of the
//! cache does not have the marks in it. They are kept in the project, and set by operations
//! that are undone as any other, so that they go with a clip when it is cut, copied or moved,
//! and the entries that they asked for are asked for again when the project is opened again.
//!
//! Nothing is written where it is as it was before them: a clip that is not marked, and a
//! project whose settings are the defaults, are written as they were, to the byte. What the
//! machine keeps to (the room of the cache, the space left free on the volume, when work in
//! the background may be done, and its pause) is not of the project: it is set in the settings
//! of the studio and told to the engine.

use serde::{Deserialize, Serialize};

/// How a clip asks for the cache of its picture before its grade: as the mode of the project
/// has it, always, or never (Render Cache Fusion Output).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    /// As the mode of the project has it.
    #[default]
    Auto,
    /// Cached in Smart mode and in User mode.
    On,
    /// Never cached.
    Off,
}

impl Mark {
    /// Whether it is Auto: what is not written.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes the field by reference"
    )]
    #[must_use]
    pub const fn is_auto(&self) -> bool {
        matches!(self, Self::Auto)
    }
}

/// The marks of a clip for the render cache. Each is written only where it is not its default,
/// and the whole is left out of a clip that has neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipCache {
    /// Render Cache Fusion Output: whether its picture before its grade is cached.
    #[serde(default, skip_serializing_if = "Mark::is_auto")]
    pub fusion_output: Mark,
    /// Render Cache Color Output: whether the frames that it lies over are cached as the
    /// timeline shows them after every layer.
    #[serde(default, skip_serializing_if = "is_false")]
    pub color_output: bool,
}

impl ClipCache {
    /// Whether it marks nothing: what is not written.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes the field by reference"
    )]
    #[must_use]
    pub fn is_unmarked(&self) -> bool {
        *self == Self::default()
    }
}

/// What the render cache of a project keeps: nothing, what the engine finds heavy and what the
/// user marked, or what the user marked alone (Playback > Render Cache).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheMode {
    /// Nothing is cached.
    Off,
    /// What the engine finds heavy, and what the user marked On.
    #[default]
    Smart,
    /// What the user marked On, and what the settings of User mode name.
    User,
}

impl CacheMode {
    /// Whether it is Smart: what is not written.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes the field by reference"
    )]
    #[must_use]
    pub const fn is_smart(&self) -> bool {
        matches!(self, Self::Smart)
    }
}

/// How the entries of the render cache are written (Render cache format).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheFormat {
    /// As they were drawn, to the bit, in half floats: what an export may read.
    #[default]
    Lossless,
    /// In 10 bits, ten times smaller and not to the bit: for the player only.
    Lossy,
}

impl CacheFormat {
    /// Whether it is lossless: what is not written.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes the field by reference"
    )]
    #[must_use]
    pub const fn is_lossless(&self) -> bool {
        matches!(self, Self::Lossless)
    }
}

/// The settings of the render cache of a project (the Optimized Media and Render Cache
/// settings of the project). Each is written only where it is not its default, and the whole is
/// left out of a project that keeps the defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheSettings {
    /// What is cached: Smart unless it is set.
    #[serde(default, skip_serializing_if = "CacheMode::is_smart")]
    pub mode: CacheMode,
    /// How the entries are written: lossless unless it is set.
    #[serde(default, skip_serializing_if = "CacheFormat::is_lossless")]
    pub format: CacheFormat,
    /// Automatically cache transitions in User mode: the frames of a transition are cached as
    /// a span. Off unless it is set.
    #[serde(default, skip_serializing_if = "is_false")]
    pub user_transitions: bool,
    /// Automatically cache composites in User mode: the frames of a clip whose composite mode
    /// is not Normal, or whose opacity is less than whole, are cached as a span. Off unless it
    /// is set.
    #[serde(default, skip_serializing_if = "is_false")]
    pub user_composites: bool,
    /// Automatically cache Fusion effects in User mode: a clip marked Auto that has a
    /// composition is cached before its grade. On unless it is set.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub user_fusion_effects: bool,
}

impl Default for CacheSettings {
    fn default() -> Self {
        Self {
            mode: CacheMode::Smart,
            format: CacheFormat::Lossless,
            user_transitions: false,
            user_composites: false,
            user_fusion_effects: true,
        }
    }
}

impl CacheSettings {
    /// Whether they are the defaults: what is not written.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes the field by reference"
    )]
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Whether a clip that is marked `mark`, and has a composition or not, is cached before its
    /// grade in User mode, or (`heavy`, as the engine finds it) in Smart mode: never where the
    /// mode is Off.
    #[must_use]
    pub const fn caches_fusion_output(self, mark: Mark, composed: bool, heavy: bool) -> bool {
        match (self.mode, mark) {
            (CacheMode::Off, _) | (_, Mark::Off) => false,
            (_, Mark::On) => true,
            (CacheMode::Smart, Mark::Auto) => heavy,
            (CacheMode::User, Mark::Auto) => composed && self.user_fusion_effects,
        }
    }
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
const fn is_true(value: &bool) -> bool {
    *value
}

const fn yes() -> bool {
    true
}
