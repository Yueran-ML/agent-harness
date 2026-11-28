//! The processing of sound by models (video spec §15.2): Voice Isolation, the Dialogue Separator
//! and the Music Remixer, which the stems job runs on pieces of the sound of media. A stub of
//! V1-10 with the signatures of the spec, which V2-13 writes whole: nothing is processed yet.

use columbina_infer::Cancel;

use crate::photo::jobs::JobFailure;
use crate::video_ai::VideoParts;

/// Sound of two channels, its left and its right: what the Music Remixer gives of each stem
/// (named, as the tuple of the spec's `remix` is too complex a type for clippy where it is
/// written out).
pub type Stereo = (Vec<f32>, Vec<f32>);

/// Voice Isolation of 48 kHz mono: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
#[allow(
    dead_code,
    reason = "called by the stems job, which V2-12 writes in wave 2"
)]
pub fn voice(
    _parts: &VideoParts,
    _samples: &[f32],
    _strong: bool,
    _cancel: &Cancel,
    _progress: &mut dyn FnMut(f64),
) -> Result<Vec<f32>, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "Voice Isolation is not built yet",
    ))
}

/// The Dialogue Separator of 48 kHz mono, the dialogue and its dry version: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
#[allow(
    dead_code,
    reason = "called by the stems job, which V2-12 writes in wave 2"
)]
pub fn separate(
    _parts: &VideoParts,
    _samples: &[f32],
    _cancel: &Cancel,
    _progress: &mut dyn FnMut(f64),
) -> Result<(Vec<f32>, Vec<f32>), JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the Dialogue Separator is not built yet",
    ))
}

/// The Music Remixer of 48 kHz stereo, its vocals, drums and bass, each left and right: not
/// built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
#[allow(
    dead_code,
    reason = "called by the stems job, which V2-12 writes in wave 2"
)]
pub fn remix(
    _parts: &VideoParts,
    _left: &[f32],
    _right: &[f32],
    _strong: bool,
    _cancel: &Cancel,
    _progress: &mut dyn FnMut(f64),
) -> Result<[Stereo; 3], JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the Music Remixer is not built yet",
    ))
}
