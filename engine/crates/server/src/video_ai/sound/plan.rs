//! What the mixer reads for a clip of sound by models (video spec §15.1): its stems' series and
//! its leveler's, from the sound by models in force of the clip and of its track; and what an
//! export waits for before its sound. A stub of V1-10 with the signatures of §15.1 but for the
//! plan's `mix`, which V2-12 writes whole (adding `mix`, `stems_id` and `leveler_id`): no clip has
//! a plan yet, and an export waits for nothing.

use columbina_infer::Cancel;
use columbina_model::{Clip, Media, Project, Timeline, Track};

use crate::photo::jobs::JobFailure;
use crate::session::Kind;
use crate::video_ai::store::SeriesId;
use crate::video_ai::Hooks;

/// What the sound of a clip is processed into by models: Voice Isolation (strong: after the
/// vocals of `Voc_FT`), the Dialogue Separator, or the Music Remixer.
#[allow(
    dead_code,
    reason = "made by the plans and the stems job, which V2-12 writes in wave 2"
)]
#[derive(Clone, Debug, PartialEq)]
pub enum Process {
    Voice { strong: bool },
    Separate,
    Remix,
}

/// What the mixer reads for a clip: the process of its stems and their series, and the series of
/// the Dialogue Leveler's envelope (V2-12 adds the mix of them).
#[allow(
    dead_code,
    reason = "made by the plans, which V2-12 writes in wave 2"
)]
pub struct Plan {
    pub process: Option<Process>,
    pub stems: Option<SeriesId>,
    pub leveler: Option<SeriesId>,
}

/// The plan of the clip `clip` of media `media` on track `track` of timeline `timeline`, mixed
/// to `channels` channels: none in the stub (its sound is the original's).
#[allow(
    dead_code,
    reason = "called by the mixer, which V2-12 writes in wave 2"
)]
#[must_use]
pub fn plan(
    _project: &Project,
    _timeline: &Timeline,
    _track: &Track,
    _clip: &Clip,
    _media: &Media,
    _channels: u16,
) -> Option<Plan> {
    None
}

/// Before an export's sound: the stems and envelopes that the range needs, asked as `asker` and
/// waited for. Nothing in the stub.
///
/// # Errors
/// None in the stub.
#[allow(
    dead_code,
    clippy::unnecessary_wraps,
    reason = "the signature of the spec, which V2-12 fills and V2-09 calls in wave 2"
)]
pub fn ensure_for_export(
    _hooks: &Hooks,
    _project: &Project,
    _timeline: &str,
    _range: Option<(i64, i64)>,
    _asker: Kind,
    _cancel: &Cancel,
) -> Result<(), JobFailure> {
    Ok(())
}
