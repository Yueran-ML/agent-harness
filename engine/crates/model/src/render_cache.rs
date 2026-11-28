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
//! A mark decides no pixel but in one case ([`held`], RC16). A clip of Optical Flow, of camera
//! raw or of `UltraNR` that has no composition, and that its stabilizer does not move, has no
//! picture of its source drawn by itself for the cache to keep: where its mark asks for it to
//! be cached (On, or Auto in Smart mode) and the mode is not Off, it is drawn through an
//! intermediate picture of its source, in preview and export alike, whether a picture of it is
//! in the cache or not, and the key of each of its frames says so. That picture is a little
//! apart from the clip drawn directly (studio6 plan §9 Q35 accepted it). Every other clip draws
//! the same whether it is cached or not, and no key of the cache has its marks in it. They are
//! kept in the project, and set by operations that are undone as any other, so that they go
//! with a clip when it is cut, copied or moved, and the entries that they asked for are asked
//! for again when the project is opened again.
//!
//! Nothing is written where it is as it was before them: a clip that is not marked, and a
//! project whose settings are the defaults, are written as they were, to the byte. What the
//! machine keeps to (the room of the cache, the space left free on the volume, when work in
//! the background may be done, and its pause) is not of the project: it is set in the settings
//! of the studio and told to the engine.

use serde::{Deserialize, Serialize};

use crate::color::DEVELOPED_RAW_CODECS;
use crate::project::{Clip, Media, Project};
use crate::retime::RetimeProcess;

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

/// Whether `clip` of `project` is drawn through an intermediate picture of its source (RC16):
/// the project's cache mode is not Off; the clip's `cache.fusion_output` mark is not Off, and in
/// User mode it is On (Auto caches heavy clips in Smart mode only); the clip has no composition
/// and its stabilizer does not move it; and either its retime process is Optical Flow, or its
/// media is camera raw by what the project holds of it alone ([`is_camera_raw`]), never by the
/// plugins installed, or it has `UltraNR` in force ([`crate::grade::ai::source_nr`]).
///
/// So the route is one function of the model, which `resolve` draws by and the keys of the
/// render cache have in them, the same in every engine, and never whether a picture of the clip
/// is in the cache: preview and export draw such a clip alike, from the cache or not. Frame
/// Blend is not routed: it mixes two decoded pictures, which Smart mode does not count heavy. A
/// stabilizer moves nothing where it has measured nothing ([`crate::stabilize::transform_of`]
/// gives no transform then); one that has measured the clip may move it at a frame, which then
/// has the composition of the stabilizer as it always had, and the clip is not held.
#[must_use]
pub fn held(project: &Project, clip: &Clip) -> bool {
    clip.media()
        .and_then(|id| project.media.iter().find(|media| media.id == *id))
        .is_some_and(|media| held_with(project.cache, clip, media))
}

/// [`held`] of `clip`, cut from `media`, of a project whose cache has the settings `settings`:
/// for whoever has found the media of the clip already. False of a clip that is not cut from
/// `media`.
#[must_use]
pub fn held_with(settings: CacheSettings, clip: &Clip, media: &Media) -> bool {
    // As the mode and the mark have a clip cached that has no composition and that Smart mode
    // finds heavy. Were only the clips marked On to be routed (the photo tiers spec, Q5), this
    // is the line that would say so.
    let asked = settings.caches_fusion_output(clip.cache.fusion_output, false, true);
    let unmoved = clip
        .stabilize
        .as_ref()
        .is_none_or(|stabilize| stabilize.analysis.is_none());
    // UltraNR denoises the source before everything else of the clip, and is costly to mix:
    // Smart mode keeps what the clip gives of it, as it keeps a clip of Optical Flow.
    let heavy = clip.retime_process == RetimeProcess::OpticalFlow
        || is_camera_raw(media)
        || crate::grade::ai::source_nr(clip).is_some();
    asked && clip.fusion.is_none() && unmoved && heavy && clip.media() == Some(&media.id)
}

/// Whether `media` is camera raw by what the project holds of it alone: a source of camera raw
/// read it when it was taken in (`read_by`), or its facts say a format that the engine develops
/// itself, `ProRes` RAW, `CinemaDNG` or a raw file of a camera that `LibRaw` reads (the codecs
/// of [`DEVELOPED_RAW_CODECS`]). Never by the plugins installed, so that a clip of it is routed
/// alike in every engine.
#[must_use]
pub fn is_camera_raw(media: &Media) -> bool {
    media.read_by.is_some()
        || media
            .facts
            .video
            .as_ref()
            .is_some_and(|video| DEVELOPED_RAW_CODECS.contains(&video.codec.as_str()))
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::fusion::Composition;
    use crate::project::{Rgba, Source};
    use crate::stabilize::{Analysis, Method, Stabilize};
    use crate::time::Time;

    /// The clip of picture of the sample, `c1`, to be changed.
    fn c1(project: &mut Project) -> &mut Clip {
        &mut project.timelines[0].tracks[0].clips[0]
    }

    /// Whether `c1` of `project` is held.
    fn c1_held(project: &Project) -> bool {
        held(project, &project.timelines[0].tracks[0].clips[0])
    }

    /// The sample, its clip `c1` retimed by Optical Flow.
    fn flowing() -> Project {
        let mut project = Project::sample();
        c1(&mut project).retime_process = RetimeProcess::OpticalFlow;
        project
    }

    /// The sample, its media read by a plugin of camera raw when it was taken in.
    fn of_camera_raw() -> Project {
        let mut project = Project::sample();
        project.media[0].read_by = Some("blackmagic-raw".into());
        project
    }

    #[test]
    fn optical_flow_and_camera_raw_without_a_composition_are_held_in_a_project_as_it_is_at_first() {
        // Smart mode and the mark Auto, as every project and clip are until they are set.
        assert!(c1_held(&flowing()));
        assert!(c1_held(&of_camera_raw()));
        // A clip that shows its media as it is, at its speed, is not.
        assert!(!c1_held(&Project::sample()));
    }

    #[test]
    fn nothing_is_held_with_the_cache_off_nor_of_a_clip_marked_off() {
        for mut project in [flowing(), of_camera_raw()] {
            project.cache.mode = CacheMode::Off;
            for mark in [Mark::Auto, Mark::On, Mark::Off] {
                c1(&mut project).cache.fusion_output = mark;
                assert!(!c1_held(&project), "{mark:?} with the cache off");
            }
            for mode in [CacheMode::Smart, CacheMode::User] {
                project.cache.mode = mode;
                assert!(!c1_held(&project), "marked Off in {mode:?} mode");
            }
        }
    }

    #[test]
    fn in_user_mode_a_clip_is_held_only_where_it_is_marked_on_and_in_smart_mode_unless_it_is_off() {
        let mut project = flowing();
        project.cache.mode = CacheMode::User;
        assert!(!c1_held(&project), "Auto in User mode");
        // Whatever User mode caches of itself: the clip has no composition.
        for fusion_effects in [true, false] {
            project.cache.user_fusion_effects = fusion_effects;
            assert!(!c1_held(&project), "{fusion_effects}");
        }
        c1(&mut project).cache.fusion_output = Mark::On;
        assert!(c1_held(&project), "On in User mode");
        project.cache.mode = CacheMode::Smart;
        assert!(c1_held(&project), "On in Smart mode");
    }

    #[test]
    fn a_clip_with_a_composition_or_whose_stabilizer_measured_it_is_not_held() {
        let mut composed = flowing();
        c1(&mut composed).fusion = Some(Composition::default());
        assert!(!c1_held(&composed));
        // A stabilizer that has measured the clip may move it, and where it does the clip is
        // drawn through the composition of the stabilizer, as it always was.
        let path = BTreeMap::from([(0, [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0])]);
        let mut measured = flowing();
        c1(&mut measured).stabilize = Some(Stabilize {
            analysis: Some(Analysis::new(Method::Similarity, [640, 360], path)),
            ..Stabilize::default()
        });
        assert!(!c1_held(&measured));
        // One that has measured nothing moves nothing.
        let mut unmeasured = flowing();
        c1(&mut unmeasured).stabilize = Some(Stabilize::default());
        assert!(c1_held(&unmeasured));
    }

    #[test]
    fn a_clip_retimed_by_frame_blend_or_nearest_is_not_held() {
        for process in [RetimeProcess::FrameBlend, RetimeProcess::Nearest] {
            let mut project = Project::sample();
            c1(&mut project).retime_process = process;
            assert!(!c1_held(&project), "{process:?}");
        }
    }

    #[test]
    fn camera_raw_is_told_by_the_source_that_read_it_or_by_a_format_that_the_engine_develops() {
        for codec in ["prores_raw", "cinemadng", "camera_raw"] {
            let mut project = Project::sample();
            project.media[0].facts.video.as_mut().unwrap().codec = codec.into();
            assert!(is_camera_raw(&project.media[0]), "{codec}");
            assert!(c1_held(&project), "{codec}");
        }
        // A format that a plugin develops is told by the plugin that read it, which the project
        // holds; what libav decodes is no camera raw.
        for codec in ["braw", "h264", "prores"] {
            let mut project = Project::sample();
            project.media[0].facts.video.as_mut().unwrap().codec = codec.into();
            assert!(!is_camera_raw(&project.media[0]), "{codec}");
            assert!(!c1_held(&project), "{codec}");
        }
        assert!(is_camera_raw(&of_camera_raw().media[0]));
    }

    #[test]
    fn a_clip_that_is_not_cut_from_media_of_the_project_is_not_held() {
        let mut project = flowing();
        let mut colour = Clip::new(
            "k9",
            Source::Color {
                color: Rgba([0, 0, 0, 255]),
            },
            0,
            10,
        );
        colour.retime_process = RetimeProcess::OpticalFlow;
        assert!(!held(&project, &colour));
        let from = Time {
            ticks: 0,
            scale: 25600,
        };
        let mut nested = Clip::of_nested("n9", "t1", "V1", from, 0, 10);
        nested.retime_process = RetimeProcess::OpticalFlow;
        assert!(!held(&project, &nested));
        // Of media that the project has not.
        project.media.clear();
        assert!(!c1_held(&project));
    }

    #[test]
    fn held_with_the_settings_of_the_project_and_the_media_found_is_held() {
        for project in [flowing(), of_camera_raw(), Project::sample()] {
            let clip: &Clip = &project.timelines[0].tracks[0].clips[0];
            let media: &Media = &project.media[0];
            assert_eq!(held_with(project.cache, clip, media), held(&project, clip));
            // Of other media than its own, never.
            let mut other = media.clone();
            other.id = "m9".into();
            assert!(!held_with(project.cache, clip, &other));
        }
    }
}
