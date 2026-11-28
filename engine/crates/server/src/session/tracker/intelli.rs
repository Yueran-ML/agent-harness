//! `IntelliTrack` for the tracks of the session (the video spec §14.6): the crosshairs of a window
//! (`tracker: "intelli"`) and the patterns of a Tracker of a composition (`fusion.intelli`)
//! followed where `IntelliTrack`'s model puts them at each frame.
//!
//! - **What is asked of the engine**, as `track.start` is answered on its runtime: its video parts
//!   (the predictor's models run on the runtime of inference that they hold) and the project as
//!   it is (the pictures are read with its colour management) ([`Aid`]).
//! - **What the track's thread makes**, before its first frame: the predictor
//!   (`video_ai::region::intellitrack::Predictor`) and a reader of the pictures of the clip's
//!   media for it (`video_ai::media_io::Frames`, the proxy where usable, upright, display RGB, log
//!   and wide-gamut media made Rec.709), at the size of the luma that the tracker follows
//!   ([`Sight`], [`sight_of`]). A track that cannot have them ends at once, having written
//!   nothing: `failed`, with the reason `model` and the models that it needs where neither is
//!   installed, or `cannot_read` ([`Blind`], [`blind_end`]).
//! - **Each frame**, the frame's picture is read and the model asked where the points are
//!   ([`Sight::asked`]); a frame whose picture cannot be read is one that the model says nothing
//!   of. A model that fails stops the track, which then ends `failed` with the reason `model` and
//!   why, what it tracked before kept; its end tells the model that ran ([`Sight::ended`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use columbina_model::{Media, Project};
use columbina_track::Coarse;
use serde_json::{json, Value};

use crate::photo::jobs::JobFailure;
use crate::rpc::Fault;
use crate::video_ai::media_io::{Frames, FramesWant};
use crate::video_ai::region::intellitrack::Predictor;
use crate::video_ai::VideoParts;

use super::ended;

/// What a track of `IntelliTrack` takes of the engine as it is asked: the parts that its predictor
/// is made of, and the project as it was, whose colour management its pictures are read with.
pub(super) struct Aid {
    pub(super) parts: Arc<VideoParts>,
    pub(super) project: Arc<Project>,
}

/// Why a track of `IntelliTrack` cannot begin.
pub(super) enum Blind {
    /// Neither model of `IntelliTrack` is installed.
    Model(JobFailure),
    /// The media cannot be read for the model.
    Unread(Fault),
}

/// The predictor of a track, and the reader of the pictures of the frames that it is given.
pub(super) struct Sight {
    predictor: Predictor,
    pictures: Frames,
}

/// The predictor and the pictures of a track of `IntelliTrack`, where `aid` asks for one (see
/// [`Sight::open`]); none for a track of another tracker.
///
/// # Errors
/// Why it cannot begin ([`Blind`]).
pub(super) fn sight_of(
    aid: Option<&Aid>,
    media: &Media,
    size: [usize; 2],
) -> Result<Option<Sight>, Blind> {
    aid.map(|aid| Sight::open(aid, media, size)).transpose()
}

impl Sight {
    /// The predictor of points in pixels of frames of `size` (the luma's), and the reader of the
    /// pictures of `media` (the copy of the track's plan, its camera raw developed with the
    /// settings in force of the clip) at that size.
    ///
    /// # Errors
    /// [`Blind::Model`] where neither model of `IntelliTrack` is installed, [`Blind::Unread`]
    /// where the media cannot be read.
    pub(super) fn open(aid: &Aid, media: &Media, size: [usize; 2]) -> Result<Sight, Blind> {
        let size = (side(size[0]), side(size[1]));
        let predictor = Predictor::open(&aid.parts, size).map_err(Blind::Model)?;
        let want = FramesWant {
            long_side: size.0.max(size.1),
            original: false,
            managed: true,
        };
        let pictures = Frames::open(&aid.project, media, want).map_err(Blind::Unread)?;
        Ok(Sight {
            predictor,
            pictures,
        })
    }

    /// Where the model puts the points at `frame`, `points` being where they were at the frame
    /// before; none where the picture cannot be read or the model cannot say.
    pub(super) fn coarse(&mut self, frame: i64, points: &[[f64; 2]]) -> Option<Vec<Coarse>> {
        let picture = self.pictures.picture(frame)?;
        self.predictor.coarse(frame, &picture, points)
    }

    /// What a track asks of the model at each frame: [`Sight::coarse`], none once `stop` is set;
    /// a model that fails sets `stop`, which ends the track before its next frame.
    pub(super) fn asked(
        &mut self,
        frame: i64,
        points: &[[f64; 2]],
        stop: &AtomicBool,
    ) -> Option<Vec<Coarse>> {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let said = self.coarse(frame, points);
        if self.failed().is_some() {
            stop.store(true, Ordering::Relaxed);
        }
        said
    }

    /// Why the model failed, where it did.
    pub(super) fn failed(&self) -> Option<&str> {
        self.predictor.failed()
    }

    /// The model that runs.
    pub(super) fn model(&self) -> &'static str {
        self.predictor.model()
    }

    /// What the end of a track of `IntelliTrack` tells of its model: `report` (what the track tells
    /// as it ends) given the model that ran; and, where the model failed and nothing else ended
    /// the track (`stopped_by`), the end that this makes, `failed` with the reason `model` and why.
    pub(super) fn ended(&self, report: &mut Value, stopped_by: Option<&str>) -> Option<Value> {
        report["model"] = json!(self.model());
        let message = self.failed()?;
        stopped_by.is_none().then(|| failed_end(message, report))
    }
}

/// A side of a picture as the readers of pictures count it.
fn side(pixels: usize) -> u32 {
    u32::try_from(pixels).unwrap_or(u32::MAX)
}

/// `track.state` of a track whose `IntelliTrack` could not begin, `report` being what it tells
/// besides: `failed`, with the reason and the message of the failure, and of a model that is not
/// installed the models that it needs (`result`), as `video.job.finished` tells them.
pub(super) fn blind_end(blind: &Blind, report: &Value) -> Value {
    match blind {
        Blind::Model(failure) => {
            let mut told = ended("failed", Some(failure.reason), report);
            told["message"] = json!(failure.message);
            if let Some(result) = &failure.result {
                told["result"] = result.clone();
            }
            told
        }
        Blind::Unread(fault) => {
            let mut told = ended("failed", Some("cannot_read"), report);
            told["message"] = json!(fault.message);
            told
        }
    }
}

/// `track.state` of a track whose model failed while it went: `failed`, with the reason `model`
/// and why.
fn failed_end(message: &str, report: &Value) -> Value {
    let mut told = ended("failed", Some("model"), report);
    told["message"] = json!(message);
    told
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a track of a window tells besides how it ended, of one that wrote nothing.
    fn report() -> Value {
        json!({"job": "track-1", "frames": 0, "lost": 0, "frame": 12, "revision": 3,
            "tracked": null})
    }

    #[test]
    fn a_track_that_has_no_model_ends_failed_with_the_models_that_it_needs() {
        let failure = JobFailure {
            reason: "model",
            message: "neither is installed".into(),
            result: Some(json!({"model": "bootstapir_causal", "or": ["vittrack"]})),
        };
        let told = blind_end(&Blind::Model(failure), &report());
        assert_eq!(
            told,
            json!({"job": "track-1", "frames": 0, "lost": 0, "frame": 12, "revision": 3,
                "tracked": null, "phase": "failed", "reason": "model",
                "message": "neither is installed",
                "result": {"model": "bootstapir_causal", "or": ["vittrack"]}})
        );
        // Media that cannot be read for the model ends it as media that cannot be read for the
        // luma does.
        let fault = Fault::new(crate::rpc::REFUSED, "no such file".to_owned());
        let told = blind_end(&Blind::Unread(fault), &report());
        assert_eq!(
            (&told["phase"], &told["reason"], &told["message"]),
            (
                &json!("failed"),
                &json!("cannot_read"),
                &json!("no such file")
            )
        );
        assert_eq!(told.get("result"), None);
    }

    #[test]
    fn a_track_whose_model_failed_ends_failed_with_why() {
        let told = failed_end("the model failed: broken", &report());
        assert_eq!(
            (&told["phase"], &told["reason"], &told["message"]),
            (
                &json!("failed"),
                &json!("model"),
                &json!("the model failed: broken")
            )
        );
        assert_eq!(told["tracked"], Value::Null);
    }

    #[test]
    fn a_side_of_a_picture_is_held_within_what_a_reader_counts() {
        assert_eq!((side(1280), side(0)), (1280, 0));
        assert_eq!(side(usize::MAX), u32::MAX);
    }
}
