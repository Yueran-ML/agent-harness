//! The processing of one sound into the stems of the sound by models (video spec §15.2): the
//! voice of Voice Isolation, the dialogue of the Dialogue Separator and its dry version, and the
//! vocals, drums and bass of the Music Remixer, which the `stems` job (`stems.rs`) keeps as the
//! blocks of its series and the mixer mixes (`clavilux_ai::sound::mix`). Every sound given and
//! every stem made is at 48 kHz, each stem as long as the sound.
//!
//! - [`voice`]: `DeepFilterNet3` (`deepfilternet3`, 48 kHz, one channel) with no limit on what it
//!   takes away (the amount is the mixer's); where `strong`, after the vocals of UVR MDX-NET
//!   `Voc_FT` (`uvr_mdx_voc_ft`, 44.1 kHz stereo), which take the music out from under the voice:
//!   the channel made 44.1 kHz and given as both of the model's channels, the mean of the two
//!   vocals made 48 kHz again.
//! - [`separate`]: the dialogue (`DeepFilterNet3`, as [`voice`]) and the dialogue made dry: its
//!   late reverberation found by WPE (`clavilux_ai::sound::wpe`, taps 10, delay 3, three
//!   iterations, frames of 512 samples every 128: `nara_wpe`'s defaults) at 16 kHz, the rate those
//!   defaults are made for, made 48 kHz again and taken away from the dialogue, so that what lies
//!   above 8 kHz keeps its reverberation.
//! - [`remix`]: Spleeter 4 stems (`spleeter_4stems`, 44.1 kHz stereo) of the two channels made
//!   44.1 kHz, its vocals, drums and bass made 48 kHz again (other is the mixer's: the original
//!   less these); where `strong`, the vocals are those of `Voc_FT`, run first.
//!
//! A sound is worked in pieces of 30 s, each run on for a second more, the second that two pieces
//! share cross-faded linearly from the one to the other; where no more than 10 s would be left
//! after a piece, that piece runs on to the end of the sound, so that a sound of up to 41 s (a
//! piece of 31 s, as the job hands them) is worked whole. The cancel is looked at before each
//! piece and before each model; a model that is not installed fails at once, before anything
//! runs, with reason `model` and the result `{"model": id}`; a model that fails as it runs fails
//! so too, and one cancelled as it runs with `cancelled`.
//!
//! The models run through [`Models`]: in the engine those of the runtime of the parts
//! ([`Installed`]), each run given the job's cancel; in the tests fakes. Every change of rate is
//! `media_io::resample`'s.

use std::borrow::Cow;
use std::ops::Range;

use clavilux_ai::sound::wpe;
use clavilux_infer::models::sound::{dfn3, mdx, spleeter};
use clavilux_infer::models::Run;
use clavilux_infer::{Cancel, InferError, Input, Runtime};
use serde_json::json;

use crate::photo::jobs::JobFailure;
use crate::video_ai::media_io::resample;
use crate::video_ai::VideoParts;

/// The rate of every sound given and of every stem made.
pub const RATE: u32 = 48_000;

/// The rate of UVR MDX-NET `Voc_FT` and of Spleeter.
const MUSIC_RATE: u32 = 44_100;

/// The rate at which WPE is run: that of `nara_wpe`'s defaults.
const DRY_RATE: u32 = 16_000;

/// `DeepFilterNet3`, of the Voice Isolation and of the Dialogue Separator.
pub const DFN3: &str = "deepfilternet3";

/// The three graphs of `DeepFilterNet3`: the encoder, the decoder of the gains of its bands and
/// that of its deep filter.
const DFN3_GRAPHS: [&str; 3] = ["enc.onnx", "erb_dec.onnx", "df_dec.onnx"];

/// UVR MDX-NET `Voc_FT`, of the Strong Voice Isolation and of the Strong Music Remixer.
pub const VOC_FT: &str = "uvr_mdx_voc_ft";

/// The file of `Voc_FT`.
const VOC_FT_FILE: &str = "UVR-MDX-NET-Voc_FT.onnx";

/// Spleeter 4 stems, of the Music Remixer.
pub const SPLEETER: &str = "spleeter_4stems";

/// The files of Spleeter, in the order of its stems: vocals, drums, bass, other.
const SPLEETER_FILES: [&str; 4] = ["vocals.onnx", "drums.onnx", "bass.onnx", "other.onnx"];

/// What `DeepFilterNet3` may take away at most: 100 dB is no limit.
const NO_LIMIT_DB: f32 = 100.0;

/// The samples from the start of one piece to the start of the next: 30 s.
const PIECE: usize = 30 * 48_000;

/// The samples that a piece runs on past the start of the next, cross-faded: 1 s.
const OVERLAP: usize = 48_000;

/// The most samples that may be left after a piece for that piece to run on to the end of the
/// sound (10 s): no piece after the first is 11 s long or shorter.
const LEAST: usize = 10 * 48_000;

/// The share of the work of a piece that `Voc_FT` takes where it runs first.
const STRONG_SHARE: f64 = 0.6;

/// The share of the work of a piece of the Dialogue Separator that `DeepFilterNet3` takes (WPE
/// the rest).
const DIALOGUE_SHARE: f64 = 0.8;

/// The two channels of a stereo sound: left, right.
pub type Stereo = (Vec<f32>, Vec<f32>);

/// What runs the models of the processing: those of the engine's runtime ([`Installed`]), or
/// fakes in the tests. Each run is cancelled by `cancel` and tells how far it has come (0..1)
/// through `progress`.
trait Models {
    /// Whether the model `id` is there to run.
    fn installed(&self, id: &str) -> bool;

    /// `DeepFilterNet3`'s enhanced signal of `samples` (48 kHz, one channel), as long, taking
    /// away `attenuation_db` at most.
    fn enhance(
        &self,
        samples: &[f32],
        attenuation_db: f32,
        cancel: &Cancel,
        progress: &mut dyn FnMut(f64),
    ) -> Result<Vec<f32>, InferError>;

    /// `Voc_FT`'s vocals of a stereo sound at 44.1 kHz, as long.
    fn vocals(
        &self,
        left: &[f32],
        right: &[f32],
        cancel: &Cancel,
        progress: &mut dyn FnMut(f64),
    ) -> Result<Stereo, InferError>;

    /// Spleeter's four stems (vocals, drums, bass, other) of a stereo sound at 44.1 kHz, each as
    /// long.
    fn stems(
        &self,
        left: &[f32],
        right: &[f32],
        cancel: &Cancel,
        progress: &mut dyn FnMut(f64),
    ) -> Result<[Stereo; 4], InferError>;
}

/// The models of the engine's runtime, as installed on this computer.
struct Installed<'a>(&'a Runtime);

impl Models for Installed<'_> {
    fn installed(&self, id: &str) -> bool {
        self.0
            .status(id)
            .is_some_and(|status| status.state.is_present())
    }

    fn enhance(
        &self,
        samples: &[f32],
        attenuation_db: f32,
        cancel: &Cancel,
        progress: &mut dyn FnMut(f64),
    ) -> Result<Vec<f32>, InferError> {
        let ai = self.0;
        let [encoder_file, bands_file, filter_file] = DFN3_GRAPHS;
        let encoder = |inputs: Vec<Input>| ai.run(DFN3, encoder_file, inputs, cancel);
        let bands = |inputs: Vec<Input>| ai.run(DFN3, bands_file, inputs, cancel);
        let filter = |inputs: Vec<Input>| ai.run(DFN3, filter_file, inputs, cancel);
        dfn3::enhance(
            samples,
            attenuation_db,
            &encoder,
            &bands,
            &filter,
            cancel,
            progress,
        )
    }

    fn vocals(
        &self,
        left: &[f32],
        right: &[f32],
        cancel: &Cancel,
        progress: &mut dyn FnMut(f64),
    ) -> Result<Stereo, InferError> {
        let ai = self.0;
        let run = |inputs: Vec<Input>| ai.run(VOC_FT, VOC_FT_FILE, inputs, cancel);
        mdx::vocals(left, right, &run, cancel, progress)
    }

    fn stems(
        &self,
        left: &[f32],
        right: &[f32],
        cancel: &Cancel,
        progress: &mut dyn FnMut(f64),
    ) -> Result<[Stereo; 4], InferError> {
        let ai = self.0;
        let [vocals_file, drums_file, bass_file, other_file] = SPLEETER_FILES;
        let vocals = |inputs: Vec<Input>| ai.run(SPLEETER, vocals_file, inputs, cancel);
        let drums = |inputs: Vec<Input>| ai.run(SPLEETER, drums_file, inputs, cancel);
        let bass = |inputs: Vec<Input>| ai.run(SPLEETER, bass_file, inputs, cancel);
        let other = |inputs: Vec<Input>| ai.run(SPLEETER, other_file, inputs, cancel);
        let runs: [Run<'_>; 4] = [&vocals, &drums, &bass, &other];
        spleeter::separate(left, right, runs, cancel, progress)
    }
}

/// Voice Isolation of `samples` (one channel at 48 kHz): the voice, as long. `DeepFilterNet3`
/// with no limit on what it takes away, after the vocals of `Voc_FT` where `strong`.
///
/// # Errors
/// A model that is not installed or that fails (`model`, with the result `{"model": id}`), or the
/// job is cancelled (`cancelled`).
pub fn voice(
    parts: &VideoParts,
    samples: &[f32],
    strong: bool,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<Vec<f32>, JobFailure> {
    voice_by(&Installed(&parts.ai), samples, strong, cancel, progress)
}

/// The Dialogue Separator of `samples` (one channel at 48 kHz): the dialogue (`DeepFilterNet3`)
/// and the dialogue made dry (WPE at 16 kHz), each as long.
///
/// # Errors
/// As [`voice`].
pub fn separate(
    parts: &VideoParts,
    samples: &[f32],
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<(Vec<f32>, Vec<f32>), JobFailure> {
    separate_by(&Installed(&parts.ai), samples, cancel, progress)
}

/// The Music Remixer of a stereo sound at 48 kHz: its vocals, drums and bass, each two channels
/// as long as the longer of `left` and `right` (the shorter is taken as followed by silence), of
/// Spleeter at 44.1 kHz; the vocals of `Voc_FT` where `strong`.
///
/// # Errors
/// As [`voice`].
pub fn remix(
    parts: &VideoParts,
    left: &[f32],
    right: &[f32],
    strong: bool,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<[Stereo; 3], JobFailure> {
    remix_by(&Installed(&parts.ai), left, right, strong, cancel, progress)
}

/// [`voice`] by `models`.
fn voice_by(
    models: &dyn Models,
    samples: &[f32],
    strong: bool,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<Vec<f32>, JobFailure> {
    ready(models, DFN3, strong)?;
    let [voice] = by_pieces(samples.len(), cancel, progress, |piece, told| {
        Ok([voice_piece(models, &samples[piece], strong, cancel, told)?])
    })?;
    Ok(voice)
}

/// [`separate`] by `models`.
fn separate_by(
    models: &dyn Models,
    samples: &[f32],
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<Stereo, JobFailure> {
    ready(models, DFN3, false)?;
    let [dialogue, dry] = by_pieces(samples.len(), cancel, progress, |piece, told| {
        separate_piece(models, &samples[piece], cancel, told)
    })?;
    Ok((dialogue, dry))
}

/// [`remix`] by `models`.
fn remix_by(
    models: &dyn Models,
    left: &[f32],
    right: &[f32],
    strong: bool,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<[Stereo; 3], JobFailure> {
    ready(models, SPLEETER, strong)?;
    let len = left.len().max(right.len());
    let (left, right) = (padded(left, len), padded(right, len));
    let [vocals_left, vocals_right, drums_left, drums_right, bass_left, bass_right] =
        by_pieces(len, cancel, progress, |piece, told| {
            remix_piece(
                models,
                &left[piece.clone()],
                &right[piece],
                strong,
                cancel,
                told,
            )
        })?;
    Ok([
        (vocals_left, vocals_right),
        (drums_left, drums_right),
        (bass_left, bass_right),
    ])
}

/// The voice of one piece (48 kHz), as long: the vocals of `Voc_FT` first where `strong`, then
/// `DeepFilterNet3` with no limit.
fn voice_piece(
    models: &dyn Models,
    samples: &[f32],
    strong: bool,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<Vec<f32>, JobFailure> {
    let vocals = if strong {
        let vocals = strong_vocals(models, samples, cancel, &mut |share: f64| {
            progress(share * STRONG_SHARE);
        })?;
        going_on(cancel)?;
        Some(vocals)
    } else {
        None
    };
    let first = if strong { STRONG_SHARE } else { 0.0 };
    let given = vocals.as_deref().unwrap_or(samples);
    let voice = models
        .enhance(given, NO_LIMIT_DB, cancel, &mut |share: f64| {
            progress(first + share * (1.0 - first));
        })
        .map_err(|error| failed(DFN3, &error))?;
    Ok(fitted(voice, samples.len()))
}

/// The vocals of `Voc_FT` of one channel at 48 kHz, as long: the channel made 44.1 kHz and given
/// as both of the model's channels, the mean of the two vocals that it gives made 48 kHz again.
fn strong_vocals(
    models: &dyn Models,
    samples: &[f32],
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<Vec<f32>, JobFailure> {
    let at_model = resample(samples, 1, RATE, MUSIC_RATE);
    let (left, right) = models
        .vocals(&at_model, &at_model, cancel, progress)
        .map_err(|error| failed(VOC_FT, &error))?;
    let mean: Vec<f32> = left
        .iter()
        .zip(&right)
        .map(|(left, right)| f32::midpoint(*left, *right))
        .collect();
    Ok(at_rate(&mean, 1, MUSIC_RATE, RATE, samples.len()))
}

/// The dialogue of one piece (48 kHz) and its dry version, each as long.
fn separate_piece(
    models: &dyn Models,
    samples: &[f32],
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<[Vec<f32>; 2], JobFailure> {
    let dialogue = models
        .enhance(samples, NO_LIMIT_DB, cancel, &mut |share: f64| {
            progress(share * DIALOGUE_SHARE);
        })
        .map_err(|error| failed(DFN3, &error))?;
    let dialogue = fitted(dialogue, samples.len());
    going_on(cancel)?;
    let dry = dried(&dialogue, &mut |share: f64| {
        progress(DIALOGUE_SHARE + share * (1.0 - DIALOGUE_SHARE));
        !cancel.is_cancelled()
    })
    .ok_or_else(cancelled)?;
    Ok([dialogue, dry])
}

/// `dialogue` (48 kHz) made dry: the late reverberation that WPE finds in it made 16 kHz (the rate
/// of `nara_wpe`'s defaults), made 48 kHz again and taken away from it, so that what lies above
/// 8 kHz is kept as it is; none where `going` stopped WPE.
fn dried(dialogue: &[f32], going: &mut dyn FnMut(f64) -> bool) -> Option<Vec<f32>> {
    let low = resample(dialogue, 1, RATE, DRY_RATE);
    let late = wpe::reverberation(&low, wpe::Options::default(), going)?;
    let late = at_rate(&late, 1, DRY_RATE, RATE, dialogue.len());
    Some(
        dialogue
            .iter()
            .zip(&late)
            .map(|(sample, tail)| sample - tail)
            .collect(),
    )
}

/// The vocals, drums and bass of one piece of a stereo sound (48 kHz), each channel as long, in
/// that order: of Spleeter at 44.1 kHz, the vocals of `Voc_FT` (run first) where `strong`.
fn remix_piece(
    models: &dyn Models,
    left: &[f32],
    right: &[f32],
    strong: bool,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<[Vec<f32>; 6], JobFailure> {
    let len = left.len();
    let (left_at_model, right_at_model) =
        split(&resample(&interleaved(left, right), 2, RATE, MUSIC_RATE));
    let first = if strong { STRONG_SHARE } else { 0.0 };
    let strong_vocals = if strong {
        let vocals = models
            .vocals(
                &left_at_model,
                &right_at_model,
                cancel,
                &mut |share: f64| {
                    progress(share * first);
                },
            )
            .map_err(|error| failed(VOC_FT, &error))?;
        going_on(cancel)?;
        Some(vocals)
    } else {
        None
    };
    let [vocals, drums, bass, _] = models
        .stems(
            &left_at_model,
            &right_at_model,
            cancel,
            &mut |share: f64| {
                progress(first + share * (1.0 - first));
            },
        )
        .map_err(|error| failed(SPLEETER, &error))?;
    let vocals = strong_vocals.unwrap_or(vocals);
    let [(vocals_left, vocals_right), (drums_left, drums_right), (bass_left, bass_right)] =
        [vocals, drums, bass].map(|(left, right)| stereo_at(&left, &right, MUSIC_RATE, RATE, len));
    Ok([
        vocals_left,
        vocals_right,
        drums_left,
        drums_right,
        bass_left,
        bass_right,
    ])
}

/// The outputs of `work` on each piece of a sound of `len` samples ([`pieces`]), laid one after
/// another, each piece cross-faded into the one before it over the second they share: `N`
/// channels as long as the sound. The cancel is looked at before each piece; what `work` tells of
/// its piece (0..1) is told to `progress` as a share of the whole.
fn by_pieces<const N: usize, F>(
    len: usize,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
    mut work: F,
) -> Result<[Vec<f32>; N], JobFailure>
where
    F: FnMut(Range<usize>, &mut dyn FnMut(f64)) -> Result<[Vec<f32>; N], JobFailure>,
{
    let pieces = pieces(len);
    let total: usize = pieces.iter().map(ExactSizeIterator::len).sum();
    let mut out: [Vec<f32>; N] = std::array::from_fn(|_| vec![0.0; len]);
    let (mut before, mut made) = (0_usize, 0_usize);
    for piece in pieces {
        going_on(cancel)?;
        let span = piece.len();
        progress(share(before, 0.0, span, total));
        let mut told = |within: f64| progress(share(before, within, span, total));
        let given = work(piece.clone(), &mut told)?;
        lay(
            &mut out,
            &given,
            piece.start,
            made.saturating_sub(piece.start),
        );
        made = piece.end;
        before += span;
    }
    progress(1.0);
    Ok(out)
}

/// Where each piece of a sound of `len` samples lies: [`PIECE`] samples from one start to the
/// next, each [`OVERLAP`] longer, a piece running on to the end where no more than [`LEAST`]
/// would be left after it; none of no sound.
fn pieces(len: usize) -> Vec<Range<usize>> {
    let mut pieces = Vec::new();
    let mut start = 0;
    while start < len {
        let end = start + PIECE + OVERLAP;
        if end + LEAST >= len {
            pieces.push(start..len);
            break;
        }
        pieces.push(start..end);
        start += PIECE;
    }
    pieces
}

/// `given` (each channel of a piece) laid into `out` from `start`, its first `fade` samples
/// cross-faded linearly from what lies there (the end of the piece before) into it.
fn lay<const N: usize>(out: &mut [Vec<f32>; N], given: &[Vec<f32>; N], start: usize, fade: usize) {
    for (channel, piece) in out.iter_mut().zip(given) {
        let Some(place) = channel.get_mut(start..) else {
            continue;
        };
        for (index, (into, sample)) in place.iter_mut().zip(piece).enumerate() {
            *into = if index < fade {
                let weight = fade_in(index, fade);
                *into * (1.0 - weight) + sample * weight
            } else {
                *sample
            };
        }
    }
}

/// The weight, at sample `index` of a cross-fade of `fade` samples, of the piece that comes in:
/// from near 0 to near 1, linearly.
#[allow(
    clippy::cast_precision_loss,
    reason = "a cross-fade is a second of samples, far below 2^24"
)]
fn fade_in(index: usize, fade: usize) -> f32 {
    (index as f32 + 0.5) / fade as f32
}

/// `done` samples of `whole` and the share `within` (0..1) of the `span` after them, as a share
/// 0..1 of `whole` (all of nothing): the share at the end of one span is the very number at the
/// start of the next, so that what is told never falls back.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of samples, far below 2^52"
)]
fn share(done: usize, within: f64, span: usize, whole: usize) -> f64 {
    if whole == 0 {
        1.0
    } else {
        (done as f64 + within.clamp(0.0, 1.0) * span as f64) / whole as f64
    }
}

/// `samples` made `len` long: cut, or followed by silence.
fn fitted(mut samples: Vec<f32>, len: usize) -> Vec<f32> {
    samples.resize(len, 0.0);
    samples
}

/// `samples` as `len` samples: as they are where they are as many or more (cut), else a copy
/// followed by silence, so that a channel of a remix is copied only where it is the shorter.
fn padded(samples: &[f32], len: usize) -> Cow<'_, [f32]> {
    samples
        .get(..len)
        .map_or_else(|| Cow::Owned(fitted(samples.to_vec(), len)), Cow::Borrowed)
}

/// `samples` (`channels` interleaved) at `from` Hz made `to` Hz and `len` samples a channel: cut,
/// or followed by silence where the rounding of the rates left them short.
fn at_rate(samples: &[f32], channels: u16, from: u32, to: u32, len: usize) -> Vec<f32> {
    fitted(
        resample(samples, channels, from, to),
        len * usize::from(channels),
    )
}

/// A stereo sound at `from` Hz made `to` Hz, `len` samples a channel.
fn stereo_at(left: &[f32], right: &[f32], from: u32, to: u32, len: usize) -> Stereo {
    split(&at_rate(&interleaved(left, right), 2, from, to, len))
}

/// Two channels interleaved, left first, as long as the shorter.
fn interleaved(left: &[f32], right: &[f32]) -> Vec<f32> {
    left.iter()
        .zip(right)
        .flat_map(|(left, right)| [*left, *right])
        .collect()
}

/// Interleaved stereo split into its two channels.
fn split(samples: &[f32]) -> Stereo {
    let (pairs, _) = samples.as_chunks::<2>();
    pairs.iter().map(|[left, right]| (*left, *right)).unzip()
}

/// Every model that a process needs installed: `main`, and `Voc_FT` where `strong`; else the
/// failure of the first that is not.
fn ready(models: &dyn Models, main: &'static str, strong: bool) -> Result<(), JobFailure> {
    if !models.installed(main) {
        return Err(missing(main));
    }
    if strong && !models.installed(VOC_FT) {
        return Err(missing(VOC_FT));
    }
    Ok(())
}

/// Nothing where the job goes on; its failure where it was cancelled.
fn going_on(cancel: &Cancel) -> Result<(), JobFailure> {
    if cancel.is_cancelled() {
        Err(cancelled())
    } else {
        Ok(())
    }
}

/// The failure of a job that was cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the job was cancelled")
}

/// The failure of a job whose model `model` is not installed: reason `model`, the result naming
/// it.
fn missing(model: &'static str) -> JobFailure {
    JobFailure {
        reason: "model",
        message: format!("{model} is not installed"),
        result: Some(json!({ "model": model })),
    }
}

/// The failure of a job whose run of `model` failed with `error`: `cancelled` where the run was
/// cancelled, else the inference error's reason with the result naming the model.
fn failed(model: &'static str, error: &InferError) -> JobFailure {
    if matches!(error, InferError::Cancelled) {
        return cancelled();
    }
    JobFailure {
        reason: error.reason(),
        message: format!("{model}: {error}"),
        result: Some(json!({ "model": model })),
    }
}

#[cfg(test)]
mod tests {
    //! The bounds of these tests are guesses until they run, all in this table:
    //!
    //! | bound | value | what it bounds |
    //! |---|---|---|
    //! | [`EDGE`] | 256 | the samples at each end of a sound made 44.1 kHz and back that are not compared (the filter's reach) |
    //! | [`AFTER_RATES`] | 0.01 | the most that a sample of a sine of 1 kHz or less changes, made 44.1 kHz and 48 kHz again |
    //! | [`DRY_CUT_DB`] | 6 | the least that the tails of the dry dialogue lie below those of the dialogue |
    //! | [`SAME`] | 1e-6 | the most that a sample changes through pieces of a fake that gives what it is given |
    //! | [`MIDDLE`] | 1e-3 | the most that the middle of a cross-fade from 1 to 2 lies off 1.5 |
    //! | [`TOLD`] | 1e-9 | the most that a share of the work told lies off the one worked out by hand |

    use std::cell::RefCell;

    use clavilux_infer::{Cancel, InferError, Paths, Runtime};
    use serde_json::json;

    use super::{
        pieces, remix_by, separate_by, voice_by, Installed, Models, Stereo, DFN3, RATE, SPLEETER,
        VOC_FT,
    };
    use crate::photo::jobs::JobFailure;
    use crate::video_ai::media_io::resample;

    /// The samples at each end of a sound made 44.1 kHz and back that are not compared (a guess).
    const EDGE: usize = 256;
    /// The most that a sample of a sine changes, made 44.1 kHz and 48 kHz again (a guess).
    const AFTER_RATES: f32 = 0.01;
    /// The least that the tails of the dry dialogue lie below those of the dialogue (dB; a
    /// guess).
    const DRY_CUT_DB: f64 = 6.0;
    /// The most that a sample changes through pieces of a fake that gives what it is given.
    const SAME: f32 = 1e-6;
    /// The most that the middle of a cross-fade from 1 to 2 lies off 1.5.
    const MIDDLE: f32 = 1e-3;
    /// The most that a share of the work told lies off the one worked out by hand.
    const TOLD: f64 = 1e-9;
    /// A second at 48 kHz.
    const SECOND: usize = 48_000;

    /// Fake models: `DeepFilterNet3` gives the sound as it is (or, `constant`, the number of its
    /// run, from 1, at every sample), `Voc_FT` each channel times `vocals`, Spleeter each channel
    /// times the gain of each stem; the models of `installed` are there; `cancel` is set at the
    /// first run of the model it names; `failing` is what `DeepFilterNet3` fails with. Each run is
    /// kept, its model and the samples of a channel that it was given, and tells that it is half
    /// done and then done.
    struct Fake {
        installed: Vec<&'static str>,
        vocals: f32,
        stems: [f32; 4],
        constant: bool,
        cancel: Option<(&'static str, Cancel)>,
        failing: Option<InferError>,
        runs: RefCell<Vec<(&'static str, usize)>>,
        doubled: RefCell<Vec<bool>>,
        limits: RefCell<Vec<f32>>,
    }

    impl Fake {
        fn new() -> Fake {
            Fake {
                installed: vec![DFN3, VOC_FT, SPLEETER],
                vocals: 1.0,
                stems: [0.4, 0.3, 0.2, 0.1],
                constant: false,
                cancel: None,
                failing: None,
                runs: RefCell::default(),
                doubled: RefCell::default(),
                limits: RefCell::default(),
            }
        }

        fn runs(&self) -> Vec<(&'static str, usize)> {
            self.runs.borrow().clone()
        }

        /// Keep a run of `model` on `samples` samples a channel, tell `progress` that it is half
        /// done and then done, and cancel where asked to.
        fn ran(&self, model: &'static str, samples: usize, progress: &mut dyn FnMut(f64)) {
            let first = self.runs.borrow().iter().all(|(ran, _)| *ran != model);
            self.runs.borrow_mut().push((model, samples));
            progress(0.5);
            progress(1.0);
            if let Some((which, cancel)) = &self.cancel {
                if first && *which == model {
                    cancel.cancel();
                }
            }
        }
    }

    impl Models for Fake {
        fn installed(&self, id: &str) -> bool {
            self.installed.contains(&id)
        }

        fn enhance(
            &self,
            samples: &[f32],
            attenuation_db: f32,
            _: &Cancel,
            progress: &mut dyn FnMut(f64),
        ) -> Result<Vec<f32>, InferError> {
            self.ran(DFN3, samples.len(), progress);
            self.limits.borrow_mut().push(attenuation_db);
            if let Some(error) = &self.failing {
                return Err(error.clone());
            }
            if self.constant {
                let run = self.runs.borrow().len();
                let value = f32::from(u8::try_from(run).unwrap_or(u8::MAX));
                return Ok(vec![value; samples.len()]);
            }
            Ok(samples.to_vec())
        }

        fn vocals(
            &self,
            left: &[f32],
            right: &[f32],
            _: &Cancel,
            progress: &mut dyn FnMut(f64),
        ) -> Result<Stereo, InferError> {
            self.ran(VOC_FT, left.len(), progress);
            self.doubled.borrow_mut().push(left == right);
            Ok((scaled(left, self.vocals), scaled(right, self.vocals)))
        }

        fn stems(
            &self,
            left: &[f32],
            right: &[f32],
            _: &Cancel,
            progress: &mut dyn FnMut(f64),
        ) -> Result<[Stereo; 4], InferError> {
            self.ran(SPLEETER, left.len(), progress);
            Ok(self
                .stems
                .map(|gain| (scaled(left, gain), scaled(right, gain))))
        }
    }

    fn scaled(samples: &[f32], gain: f32) -> Vec<f32> {
        samples.iter().map(|sample| sample * gain).collect()
    }

    /// A sine of `hz` at 48 kHz, of amplitude 0.5, `len` samples long.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "the samples of a few seconds, made f32"
    )]
    fn sine(len: usize, hz: f64) -> Vec<f32> {
        let step = std::f64::consts::TAU * hz / f64::from(RATE);
        (0..len)
            .map(|at| (0.5 * (step * at as f64).sin()) as f32)
            .collect()
    }

    /// The most that `made` and `expected` differ by, their first and last [`EDGE`] samples left
    /// out.
    fn worst_inside(made: &[f32], expected: &[f32]) -> f32 {
        let end = made.len().min(expected.len()).saturating_sub(EDGE);
        let made = made.get(EDGE..end).unwrap_or_default();
        let expected = expected.get(EDGE..end).unwrap_or_default();
        made.iter()
            .zip(expected)
            .map(|(made, expected)| (made - expected).abs())
            .fold(0.0, f32::max)
    }

    /// Bursts of white noise: the first at `first`, `burst` samples long, one every `every`.
    #[derive(Clone, Copy)]
    struct Bursts {
        first: usize,
        burst: usize,
        every: usize,
    }

    impl Bursts {
        /// `len` samples of silence with the bursts in it.
        fn of(self, len: usize) -> Vec<f32> {
            let mut state: u32 = 7;
            (0..len)
                .map(|at| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    let noise = f32::from(u16::try_from(state >> 16).unwrap_or(0)) / 32_768.0 - 1.0;
                    if at >= self.first && (at - self.first) % self.every < self.burst {
                        noise
                    } else {
                        0.0
                    }
                })
                .collect()
        }

        /// The energy of `samples` from `from` to `to` samples after the end of each burst.
        fn tails(self, samples: &[f32], from: usize, to: usize) -> f64 {
            let mut total = 0.0;
            let mut start = self.first;
            while start < samples.len() {
                let end = start + self.burst;
                let tail = samples
                    .get(end + from..(end + to).min(samples.len()))
                    .unwrap_or_default();
                total += tail
                    .iter()
                    .map(|sample| f64::from(*sample).powi(2))
                    .sum::<f64>();
                start += self.every;
            }
            total
        }
    }

    /// `source` through a feedback comb: `y[n] = s[n] + gain · y[n − delay]`.
    fn comb(source: &[f32], delay: usize, gain: f32) -> Vec<f32> {
        let mut out = source.to_vec();
        for at in delay..out.len() {
            out[at] += gain * out[at - delay];
        }
        out
    }

    /// What a job that failed was refused with: its reason and its result.
    fn refused(failure: JobFailure) -> (&'static str, Option<serde_json::Value>) {
        (failure.reason, failure.result)
    }

    /// The pieces of a sound of `len` samples, as their starts and ends.
    fn spans(len: usize) -> Vec<(usize, usize)> {
        pieces(len)
            .into_iter()
            .map(|piece| (piece.start, piece.end))
            .collect()
    }

    #[test]
    fn the_voice_is_deepfilternet3_at_48_khz_with_no_limit_on_what_it_takes_away() {
        let fake = Fake::new();
        let sound = sine(2 * SECOND, 1_000.0);
        let voice = voice_by(&fake, &sound, false, &Cancel::new(), &mut |_| {}).unwrap();
        assert_eq!(voice, sound);
        assert_eq!(fake.runs(), [(DFN3, sound.len())]);
        assert_eq!(*fake.limits.borrow(), [100.0]);
    }

    #[test]
    fn a_strong_voice_takes_the_vocals_of_voc_ft_of_the_channel_doubled_at_44_1_khz_first() {
        let fake = Fake {
            vocals: 0.5,
            ..Fake::new()
        };
        let sound = sine(2 * SECOND, 1_000.0);
        let voice = voice_by(&fake, &sound, true, &Cancel::new(), &mut |_| {}).unwrap();
        assert_eq!(voice.len(), sound.len());
        // 2 s at 44.1 kHz to Voc_FT, then 2 s at 48 kHz to DeepFilterNet3.
        assert_eq!(fake.runs(), [(VOC_FT, 88_200), (DFN3, 96_000)]);
        assert_eq!(*fake.doubled.borrow(), [true]);
        let worst = worst_inside(&voice, &scaled(&sound, 0.5));
        assert!(worst < AFTER_RATES, "the voice is off by {worst}");
    }

    #[test]
    fn the_separator_gives_the_dialogue_and_its_dry_version_each_as_long_as_the_sound() {
        let fake = Fake::new();
        let sound = sine(2 * SECOND, 440.0);
        let (dialogue, dry) = separate_by(&fake, &sound, &Cancel::new(), &mut |_| {}).unwrap();
        assert_eq!(dialogue, sound);
        assert_eq!(dry.len(), sound.len());
        assert!(dry.iter().all(|sample| sample.is_finite()));
        assert_eq!(fake.runs(), [(DFN3, sound.len())]);
        assert_eq!(*fake.limits.borrow(), [100.0]);
    }

    #[test]
    fn the_dry_dialogue_loses_the_tails_of_a_reverberation() {
        // Bursts of noise made at 16 kHz and then 48 kHz, so that they lie below 8 kHz, through a
        // feedback comb of 40 ms: five frames of WPE at 16 kHz, a reverberation that it predicts.
        let low = Bursts {
            first: 1_600,
            burst: 800,
            every: 9_600,
        };
        let high = Bursts {
            first: 4_800,
            burst: 2_400,
            every: 28_800,
        };
        let source = resample(&low.of(3 * 16_000), 1, 16_000, RATE);
        let wet = comb(&source, 1_920, 0.6);
        let (dialogue, dry) = separate_by(&Fake::new(), &wet, &Cancel::new(), &mut |_| {}).unwrap();
        assert_eq!(dialogue, wet);
        let (from, to) = (1_440, 14_400);
        let cut = 10.0 * (high.tails(&dry, from, to) / high.tails(&dialogue, from, to)).log10();
        assert!(cut < -DRY_CUT_DB, "the tails lost only {cut:.1} dB");
    }

    #[test]
    fn the_remix_gives_vocals_drums_and_bass_of_spleeter_at_44_1_khz_made_48_khz_again() {
        let fake = Fake::new();
        let (left, right) = (sine(2 * SECOND, 1_000.0), sine(2 * SECOND, 500.0));
        let stems = remix_by(&fake, &left, &right, false, &Cancel::new(), &mut |_| {}).unwrap();
        assert_eq!(fake.runs(), [(SPLEETER, 88_200)]);
        for ((stem_left, stem_right), gain) in stems.iter().zip([0.4, 0.3, 0.2]) {
            assert_eq!((stem_left.len(), stem_right.len()), (96_000, 96_000));
            let worst = worst_inside(stem_left, &scaled(&left, gain))
                .max(worst_inside(stem_right, &scaled(&right, gain)));
            assert!(worst < AFTER_RATES, "a stem of {gain} is off by {worst}");
        }
    }

    #[test]
    fn a_strong_remix_takes_its_vocals_from_voc_ft_run_first_and_the_rest_from_spleeter() {
        let fake = Fake {
            vocals: 0.9,
            ..Fake::new()
        };
        let (left, right) = (sine(2 * SECOND, 1_000.0), sine(2 * SECOND, 500.0));
        let [vocals, drums, bass] =
            remix_by(&fake, &left, &right, true, &Cancel::new(), &mut |_| {}).unwrap();
        assert_eq!(fake.runs(), [(VOC_FT, 88_200), (SPLEETER, 88_200)]);
        assert!(worst_inside(&vocals.0, &scaled(&left, 0.9)) < AFTER_RATES);
        assert!(worst_inside(&vocals.1, &scaled(&right, 0.9)) < AFTER_RATES);
        assert!(worst_inside(&drums.1, &scaled(&right, 0.3)) < AFTER_RATES);
        assert!(worst_inside(&bass.0, &scaled(&left, 0.2)) < AFTER_RATES);
    }

    #[test]
    fn the_shorter_channel_of_a_remix_is_taken_as_followed_by_silence() {
        let fake = Fake::new();
        let left = sine(SECOND, 1_000.0);
        let right = sine(SECOND / 2, 1_000.0);
        let stems = remix_by(&fake, &left, &right, false, &Cancel::new(), &mut |_| {}).unwrap();
        for (stem_left, stem_right) in &stems {
            assert_eq!((stem_left.len(), stem_right.len()), (SECOND, SECOND));
        }
    }

    #[test]
    fn pieces_start_30_s_apart_run_a_second_on_and_the_last_takes_a_short_end() {
        assert_eq!(spans(0), [] as [(usize, usize); 0]);
        assert_eq!(spans(5), [(0, 5)]);
        assert_eq!(spans(41 * SECOND), [(0, 41 * SECOND)]);
        assert_eq!(
            spans(42 * SECOND),
            [(0, 31 * SECOND), (30 * SECOND, 42 * SECOND)]
        );
        assert_eq!(
            spans(100 * SECOND),
            [
                (0, 31 * SECOND),
                (30 * SECOND, 61 * SECOND),
                (60 * SECOND, 100 * SECOND)
            ]
        );
    }

    #[test]
    fn pieces_are_cross_faded_over_the_second_they_share() {
        // The fake gives 1 at its first run and 2 at its second: 1 before 30 s, 2 after 31 s,
        // and from the one to the other over the second between.
        let fake = Fake {
            constant: true,
            ..Fake::new()
        };
        let voice = voice_by(
            &fake,
            &vec![0.0; 45 * SECOND],
            false,
            &Cancel::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(fake.runs(), [(DFN3, 31 * SECOND), (DFN3, 15 * SECOND)]);
        assert_eq!(voice.len(), 45 * SECOND);
        assert!(voice[..30 * SECOND]
            .iter()
            .all(|sample| (sample - 1.0).abs() < SAME));
        assert!(voice[31 * SECOND..]
            .iter()
            .all(|sample| (sample - 2.0).abs() < SAME));
        let overlap = &voice[30 * SECOND..31 * SECOND];
        assert!(overlap.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!((overlap[SECOND / 2] - 1.5).abs() < MIDDLE);
    }

    #[test]
    fn a_fake_that_gives_what_it_is_given_gives_the_sound_back_through_pieces() {
        let fake = Fake::new();
        let sound = sine(45 * SECOND, 300.0);
        let voice = voice_by(&fake, &sound, false, &Cancel::new(), &mut |_| {}).unwrap();
        let worst = sound
            .iter()
            .zip(&voice)
            .map(|(given, made)| (given - made).abs())
            .fold(0.0, f32::max);
        assert!(worst < SAME, "a sample changed by {worst}");
    }

    #[test]
    fn a_cancel_set_while_a_piece_runs_stops_the_work_before_the_next_piece() {
        let cancel = Cancel::new();
        let fake = Fake {
            cancel: Some((DFN3, cancel.clone())),
            ..Fake::new()
        };
        let failure =
            voice_by(&fake, &vec![0.0; 75 * SECOND], false, &cancel, &mut |_| {}).unwrap_err();
        assert_eq!(failure.reason, "cancelled");
        assert_eq!(fake.runs(), [(DFN3, 31 * SECOND)]);
    }

    #[test]
    fn a_cancel_set_while_voc_ft_runs_stops_the_work_before_deepfilternet3() {
        let cancel = Cancel::new();
        let fake = Fake {
            cancel: Some((VOC_FT, cancel.clone())),
            ..Fake::new()
        };
        let failure =
            voice_by(&fake, &sine(SECOND, 1_000.0), true, &cancel, &mut |_| {}).unwrap_err();
        assert_eq!(failure.reason, "cancelled");
        assert_eq!(fake.runs(), [(VOC_FT, 44_100)]);
    }

    #[test]
    fn a_cancel_set_while_wpe_runs_stops_the_dry_dialogue() {
        // WPE tells the last fifth of the work of a piece, from 0.8 on: the cancel is set a
        // quarter of the way through its bands, and WPE stops at the next.
        let cancel = Cancel::new();
        let mut told = Vec::new();
        let failure = separate_by(&Fake::new(), &sine(SECOND, 440.0), &cancel, &mut |share| {
            told.push(share);
            if share > 0.85 {
                cancel.cancel();
            }
        })
        .unwrap_err();
        assert_eq!(failure.reason, "cancelled");
        assert!(told.last().is_some_and(|share| *share < 0.9), "{told:?}");
    }

    #[test]
    fn a_run_that_fails_fails_with_its_model_and_a_run_cancelled_as_cancelled() {
        let sound = sine(SECOND, 1_000.0);
        let broken = Fake {
            failing: Some(InferError::Run("broken".to_owned())),
            ..Fake::new()
        };
        let failure = voice_by(&broken, &sound, false, &Cancel::new(), &mut |_| {}).unwrap_err();
        assert_eq!(
            refused(failure),
            ("model_run", Some(json!({"model": DFN3})))
        );
        let stopped = Fake {
            failing: Some(InferError::Cancelled),
            ..Fake::new()
        };
        let failure = separate_by(&stopped, &sound, &Cancel::new(), &mut |_| {}).unwrap_err();
        assert_eq!(refused(failure), ("cancelled", None));
    }

    #[test]
    fn models_that_are_not_installed_are_refused_by_their_ids_before_anything_runs() {
        let sound = sine(SECOND, 1_000.0);
        let cancel = Cancel::new();
        let none = Fake {
            installed: vec![],
            ..Fake::new()
        };
        let dfn3 = Some(json!({"model": DFN3}));
        let voc_ft = Some(json!({"model": VOC_FT}));
        let spleeter = Some(json!({"model": SPLEETER}));
        let voice = voice_by(&none, &sound, false, &cancel, &mut |_| {}).unwrap_err();
        assert_eq!(refused(voice), ("model", dfn3.clone()));
        let separated = separate_by(&none, &sound, &cancel, &mut |_| {}).unwrap_err();
        assert_eq!(refused(separated), ("model", dfn3));
        let remixed = remix_by(&none, &sound, &sound, false, &cancel, &mut |_| {}).unwrap_err();
        assert_eq!(refused(remixed), ("model", spleeter));
        let without_voc_ft = Fake {
            installed: vec![DFN3, SPLEETER],
            ..Fake::new()
        };
        let voice = voice_by(&without_voc_ft, &sound, true, &cancel, &mut |_| {}).unwrap_err();
        assert_eq!(refused(voice), ("model", voc_ft.clone()));
        let remixed =
            remix_by(&without_voc_ft, &sound, &sound, true, &cancel, &mut |_| {}).unwrap_err();
        assert_eq!(refused(remixed), ("model", voc_ft));
        assert_eq!(none.runs(), [] as [(&str, usize); 0]);
        assert_eq!(without_voc_ft.runs(), [] as [(&str, usize); 0]);
    }

    #[test]
    fn the_runtime_of_a_computer_without_the_models_refuses_them() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = Runtime::new(Paths::new(dir.path().join("ai"), None));
        let models = Installed(&runtime);
        for model in [DFN3, VOC_FT, SPLEETER] {
            assert!(!models.installed(model), "{model} is not there");
        }
        let failure =
            voice_by(&models, &[0.0; 480], false, &Cancel::new(), &mut |_| {}).unwrap_err();
        assert_eq!(refused(failure), ("model", Some(json!({"model": DFN3}))));
    }

    #[test]
    fn no_sound_gives_stems_of_no_sound_and_runs_nothing() {
        let fake = Fake::new();
        let cancel = Cancel::new();
        assert_eq!(
            voice_by(&fake, &[], true, &cancel, &mut |_| {}).unwrap(),
            [] as [f32; 0]
        );
        let (dialogue, dry) = separate_by(&fake, &[], &cancel, &mut |_| {}).unwrap();
        assert_eq!((dialogue.len(), dry.len()), (0, 0));
        let stems = remix_by(&fake, &[], &[], true, &cancel, &mut |_| {}).unwrap();
        assert_eq!(
            stems.map(|(left, right)| (left.len(), right.len())),
            [(0, 0); 3]
        );
        assert_eq!(fake.runs(), [] as [(&str, usize); 0]);
    }

    #[test]
    fn progress_rises_to_one_over_the_pieces() {
        let mut told = Vec::new();
        voice_by(
            &Fake::new(),
            &vec![0.0; 75 * SECOND],
            false,
            &Cancel::new(),
            &mut |share| told.push(share),
        )
        .unwrap();
        assert!(told.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(told.iter().all(|share| (0.0..=1.0).contains(share)));
        assert_eq!(told.last().copied(), Some(1.0));
    }

    #[test]
    fn progress_rises_through_the_models_of_each_process_and_never_falls_back_between_pieces() {
        // Each fake model tells that it is half done and then done; a strong voice and a strong
        // remix of 42 s are two pieces, the separation of a second one (WPE telling its bands).
        let fake = Fake::new();
        let (long, short) = (vec![0.0; 42 * SECOND], sine(SECOND, 440.0));
        let mut voiced = Vec::new();
        voice_by(&fake, &long, true, &Cancel::new(), &mut |share| {
            voiced.push(share);
        })
        .unwrap();
        let mut remixed = Vec::new();
        remix_by(&fake, &long, &long, true, &Cancel::new(), &mut |share| {
            remixed.push(share);
        })
        .unwrap();
        let mut separated = Vec::new();
        separate_by(&fake, &short, &Cancel::new(), &mut |share| {
            separated.push(share);
        })
        .unwrap();
        for told in [&voiced, &remixed, &separated] {
            assert!(told.windows(2).all(|pair| pair[0] <= pair[1]), "{told:?}");
            assert!(told.iter().all(|share| (0.0..=1.0).contains(share)));
            assert_eq!(told.last().copied(), Some(1.0));
        }
        // Voc_FT done in the first piece: 0.6 of its 31 s, of the 43 s that the two pieces hold
        // (31 s and 12 s); and DeepFilterNet3 done in the separation: 0.8 of it.
        let strong_done = 0.6 * 31.0 / 43.0;
        for told in [&voiced, &remixed] {
            assert!(
                told.iter().any(|share| (share - strong_done).abs() < TOLD),
                "{told:?}"
            );
        }
        assert!(separated.iter().any(|share| (share - 0.8).abs() < TOLD));
    }
}
