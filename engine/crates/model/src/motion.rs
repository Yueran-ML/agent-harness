//! How the pictures between the pictures of media are made where a clip is retimed by Optical
//! Flow, and the Smooth Cut transition (Reference Manual 20, pp. 146, 619–622).
//!
//! The project's Frame Interpolation gives the motion estimation and the motion range of every
//! clip that sets none ([`FrameInterpolation`], in [`crate::ai::ProjectAi`]); a clip sets each of
//! its own ([`Motion`], in [`crate::ai::ClipAi`]), and [`in_force`] gives the two that hold.
//! Standard and Enhanced estimation draw by today's optical flow, to the bit, Faster and Better
//! alike; Speed Warp draws by a model ([`speed_warp`]). The Retime Process stays a setting of
//! each clip: only a clip retimed by Optical Flow is drawn by its motion estimation.

use serde::{Deserialize, Serialize};

use crate::ai::yes;
use crate::ops::OpError;
use crate::project::{Clip, Project};
use crate::retime::RetimeProcess;

/// Motion estimation mode (p. 146). Standard and Enhanced draw by today's optical flow (DIS),
/// to the bit, Faster and Better alike; Speed Warp draws by RIFE.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionEstimation {
    /// Standard Faster.
    #[default]
    StandardFaster,
    /// Standard Better.
    StandardBetter,
    /// Enhanced Faster.
    EnhancedFaster,
    /// Enhanced Better.
    EnhancedBetter,
    /// Speed Warp Faster.
    SpeedWarpFaster,
    /// Speed Warp Better.
    SpeedWarpBetter,
}

impl MotionEstimation {
    /// Whether it is Speed Warp, Faster or Better.
    #[must_use]
    pub fn is_speed_warp(self) -> bool {
        matches!(self, Self::SpeedWarpFaster | Self::SpeedWarpBetter)
    }

    /// Whether it is Better, of Standard, Enhanced or Speed Warp.
    #[must_use]
    pub fn is_better(self) -> bool {
        matches!(
            self,
            Self::StandardBetter | Self::EnhancedBetter | Self::SpeedWarpBetter
        )
    }
}

/// Motion range (p. 146): small, medium or large motion between pictures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionRange {
    /// Small motion.
    Small,
    /// Medium motion.
    #[default]
    Medium,
    /// Large motion.
    Large,
}

/// Master Settings > Frame Interpolation: the motion estimation and the motion range of the
/// clips that set none (p. 146). Each is written only where it is not its default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameInterpolation {
    /// Motion Estimation Mode: Standard Faster unless it is set.
    #[serde(default, skip_serializing_if = "is_default")]
    pub motion: MotionEstimation,
    /// Motion Range: Medium unless it is set.
    #[serde(default, skip_serializing_if = "is_default")]
    pub range: MotionRange,
}

impl FrameInterpolation {
    /// Whether both are their defaults: such is not written.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes the field by reference"
    )]
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// What a clip sets of its motion (Inspector > Retime and Scaling); none follows the project.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    /// Its motion estimation, or none for the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimation: Option<MotionEstimation>,
    /// Its motion range, or none for the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<MotionRange>,
}

/// The motion estimation and range in force for `clip` (its own over the project's), each on
/// its own: a clip that sets its estimation alone has the project's range.
#[must_use]
pub fn in_force(project: &Project, clip: &Clip) -> (MotionEstimation, MotionRange) {
    let of_project = project.ai.frame_interpolation;
    let own = clip.ai.motion.unwrap_or_default();
    (
        own.estimation.unwrap_or(of_project.motion),
        own.range.unwrap_or(of_project.range),
    )
}

/// Whether `clip` is drawn by Speed Warp at frames between pictures: Optical Flow is its Retime
/// Process and Speed Warp its estimation in force.
#[must_use]
pub fn speed_warp(project: &Project, clip: &Clip) -> bool {
    clip.retime_process == RetimeProcess::OpticalFlow && in_force(project, clip).0.is_speed_warp()
}

/// The settings of a Smooth Cut (pp. 619–622). A transition of the kind `smooth_cut` that has
/// none reads [`SmoothCut::DEFAULT`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmoothCut {
    /// Faster or Better: Better unless it is given.
    #[serde(default)]
    pub mode: SmoothMode,
    /// Speed Warp (R20): the in-betweens made by RIFE; off: by today's optical flow, live. On
    /// unless it is given.
    #[serde(default = "yes")]
    pub speed_warp: bool,
}

/// How a Smooth Cut finds its pictures: Faster takes the last picture before the cut and the
/// first after it at every frame; Better takes what a dissolve would show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmoothMode {
    /// Faster.
    Faster,
    /// Better.
    #[default]
    Better,
}

impl SmoothCut {
    /// The settings of a Smooth Cut that sets none: Better, by Speed Warp.
    pub const DEFAULT: SmoothCut = SmoothCut {
        mode: SmoothMode::Better,
        speed_warp: true,
    };

    /// Check it. It has nothing to bound today.
    ///
    /// # Errors
    /// None today.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        clippy::unused_self,
        reason = "the check of every setting takes it by reference; it bounds nothing today"
    )]
    pub fn check(&self) -> Result<(), OpError> {
        Ok(())
    }
}

impl Default for SmoothCut {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Whether `value` is its default: what is not written.
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}
