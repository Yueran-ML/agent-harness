//! What the picture of the media loaded in the source monitor is read with: libav's decoder, of
//! the media or of its proxy, or, of camera raw, the source that reads its file
//! ([`crate::raw_frames`]), as the timeline monitor reads it ([`crate::play::camera_raw`]) and
//! never by libav.
//!
//! Camera raw has no clip in the source monitor: it is developed with the settings in force of
//! its media over those of the project for its source, at the smallest tier that covers the size
//! that the monitor shows it at (that of the first timeline of the project, as the timeline
//! monitor shows a timeline at its own size; the whole size where there is none). Every frame of
//! it is a key frame, and a frame is developed by the converter's thread as a frame of libav is
//! made a picture there ([`RawJob::develop`]), so that the transport's own thread goes on with
//! its clock meanwhile. A frame of a mosaic is shown as it comes, and developed on the card as
//! the view and the scopes upload it.

use std::path::Path;
use std::sync::Arc;

use columbina_media::{Decoded, HardwarePath, MediaError, NativePicture, Rate, Time, VideoDecoder};
use columbina_model::Media;

use crate::raw_frames::RawFrames;

/// How the media loaded is read where it is camera raw.
#[derive(Clone, Debug, Default)]
pub struct RawLoad {
    /// The media with its settings of camera raw in force (of the media over those of the
    /// project) in the place of its own ([`crate::raw_frames::media_in_force`]); none of media
    /// that is no camera raw.
    pub media: Option<Arc<Media>>,
    /// The width and the height that the monitor shows it at, which its tier is chosen by; the
    /// whole size where none.
    pub shown: Option<(u32, u32)>,
}

/// A frame of camera raw to be developed by the converter's thread.
pub struct RawJob {
    frames: RawFrames,
    frame: i64,
}

impl RawJob {
    /// Its number, from 0.
    pub fn frame(&self) -> i64 {
        self.frame
    }

    /// Develop it, as its source does: a picture developed, or a mosaic to be developed as it
    /// is drawn. This blocks.
    ///
    /// # Errors
    /// As [`RawFrames::picture`].
    pub fn develop(&self) -> Result<NativePicture, MediaError> {
        self.frames.picture(self.frame)
    }
}

/// A frame that the reader gave, to be made a picture.
pub enum Frame {
    /// A frame that libav decoded.
    Decoded(Decoded),
    /// A frame of camera raw, to be developed.
    Raw(RawJob),
}

impl Frame {
    /// Its number, at the rate of its picture.
    pub fn frame(&self) -> i64 {
        match self {
            Self::Decoded(decoded) => decoded.frame(),
            Self::Raw(job) => job.frame,
        }
    }
}

/// The picture of camera raw of the media loaded, read through its source.
pub struct RawReader {
    frames: RawFrames,
    rate: Rate,
    start: Time,
    /// The frame that [`Reader::next_decoded`] gives next.
    next: i64,
}

/// What reads the picture of the media loaded.
#[allow(
    clippy::large_enum_variant,
    reason = "one reader of the media loaded, made once a load: libav's decoder is the one \
              most media have, and is kept where it is"
)]
pub enum Reader {
    /// libav's decoder.
    Libav(VideoDecoder),
    /// The source of camera raw that reads its file.
    Raw(Box<RawReader>),
}

impl Reader {
    /// The reader of the picture of camera raw of `media` (with its settings in force, as
    /// [`RawLoad::media`] has it) at `original`, at the tier of a picture shown at `shown`;
    /// none of media that libav reads. This blocks while the file is opened.
    ///
    /// # Errors
    /// The plugin that reads it cannot be used ([`MediaError::NeedsPlugin`]) or failed; or the
    /// file cannot be opened.
    pub fn of_raw(
        media: &Media,
        original: &Path,
        shown: Option<(u32, u32)>,
    ) -> Option<Result<Reader, MediaError>> {
        let video = media.facts.video.as_ref()?;
        let frames = match RawFrames::of_media(None, media, "", shown, false)? {
            Ok(frames) => frames,
            Err(error) => return Some(Err(error)),
        };
        // Its sound, where libav reads it (`ProRes` RAW), is laid by the start of its picture
        // in the file; of a file that libav does not open, from the start.
        let start = columbina_media::video_start(original).unwrap_or(Time {
            ticks: 0,
            scale: media.facts.duration.scale,
        });
        Some(Ok(Reader::Raw(Box::new(RawReader {
            frames,
            rate: video.rate,
            start,
            next: 0,
        }))))
    }

    /// The frame `frame`, to be made a picture; the frames after it are given next.
    ///
    /// # Errors
    /// There is no such frame ([`MediaError::OutOfRange`], with the last that there is); or, of
    /// libav, it cannot be decoded.
    pub fn decoded_at(&mut self, frame: i64) -> Result<Frame, MediaError> {
        match self {
            Self::Libav(decoder) => decoder.decoded_at(frame).map(Frame::Decoded),
            Self::Raw(raw) => {
                let last = raw.frames.last();
                if !(0..=last).contains(&frame) {
                    return Err(MediaError::OutOfRange {
                        frame,
                        last: Some(last),
                    });
                }
                raw.next = frame + 1;
                Ok(Frame::Raw(RawJob {
                    frames: raw.frames.clone(),
                    frame,
                }))
            }
        }
    }

    /// The frame after the one given last; none after the last.
    ///
    /// # Errors
    /// Of libav, it cannot be decoded.
    pub fn next_decoded(&mut self) -> Result<Option<Frame>, MediaError> {
        match self {
            Self::Libav(decoder) => Ok(decoder.next_decoded()?.map(Frame::Decoded)),
            Self::Raw(raw) => {
                if raw.next > raw.frames.last() {
                    return Ok(None);
                }
                let frame = raw.next;
                raw.next += 1;
                Ok(Some(Frame::Raw(RawJob {
                    frames: raw.frames.clone(),
                    frame,
                })))
            }
        }
    }

    /// The key frame at or before `frame`: of camera raw, every frame is one.
    pub fn keyframe_at_or_before(&self, frame: i64) -> Option<i64> {
        match self {
            Self::Libav(decoder) => decoder.keyframe_at_or_before(frame),
            Self::Raw(raw) => (0..=raw.frames.last()).contains(&frame).then_some(frame),
        }
    }

    /// The last frame, once it is known: of camera raw, always.
    pub fn last_frame(&self) -> Option<i64> {
        match self {
            Self::Libav(decoder) => decoder.last_frame(),
            Self::Raw(raw) => Some(raw.frames.last()),
        }
    }

    /// The card failed as a frame of it was copied: libav's decoder goes on on the processor.
    /// Camera raw is copied from no card.
    pub fn device_failed(&mut self, why: &str) {
        if let Self::Libav(decoder) = self {
            decoder.device_failed(why);
        }
    }

    /// Mark its pictures mirrored, or not, from now on.
    pub fn set_mirrored(&mut self, mirrored: bool) {
        match self {
            Self::Libav(decoder) => decoder.set_mirrored(mirrored),
            Self::Raw(raw) => raw.frames.set_mirrored(mirrored),
        }
    }

    /// What reads it, for the log: the device of libav, or the processor; `camera_raw` of camera
    /// raw.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Libav(decoder) => decoder.path_used().name(),
            Self::Raw(_) => "camera_raw",
        }
    }

    /// The tier that camera raw is developed at, for the log; none of libav.
    pub fn tier(&self) -> Option<&'static str> {
        match self {
            Self::Libav(_) => None,
            Self::Raw(raw) => Some(raw.frames.tier().name()),
        }
    }

    /// The devices that libav tried before the one it uses, and why; none of camera raw.
    pub fn fallbacks(&self) -> &[(HardwarePath, String)] {
        match self {
            Self::Libav(decoder) => decoder.fallbacks(),
            Self::Raw(_) => &[],
        }
    }

    /// The rate that its frames are numbered at.
    pub fn rate(&self) -> Rate {
        match self {
            Self::Libav(decoder) => decoder.rate(),
            Self::Raw(raw) => raw.rate,
        }
    }

    /// The time of frame 0 in the file, for its sound.
    pub fn start(&self) -> Time {
        match self {
            Self::Libav(decoder) => decoder.start(),
            Self::Raw(raw) => raw.start,
        }
    }

    /// The width and the height of its pictures, and the bits of their samples, before one is
    /// made.
    pub fn shape(&self) -> (u32, u32, u8) {
        match self {
            Self::Libav(decoder) => decoder.shape(),
            Self::Raw(raw) => {
                let (width, height) = raw.frames.size();
                (width, height, 16)
            }
        }
    }

    /// Develop camera raw with the settings in force of `media` from now on (its own, as
    /// [`RawLoad::media`] has them); whether it is camera raw, whose pictures made before are
    /// no longer those to be shown.
    pub fn set_raw(&mut self, media: &Media) -> bool {
        let Self::Raw(raw) = self else {
            return false;
        };
        raw.frames = raw
            .frames
            .with_settings(&media.raw.clone().unwrap_or_default());
        true
    }
}

#[cfg(test)]
#[path = "pictures_tests.rs"]
mod tests;
