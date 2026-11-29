//! The pictures of camera raw for whoever reads the frames of one media item itself, and not
//! through the pool of the monitors ([`crate::play::sources`]): the source monitor, the tracker
//! and the stabilizer, the thumbnails of the media pool, and a still named by its path (a
//! reference of a wipe, the picture of a watermark).
//!
//! It opens camera raw as the pool does ([`crate::play::camera_raw`]), and never by libav: by the
//! source that reads its file ([`columbina_media::raw::Registry::route_of`]), developed with the
//! settings in force ([`camera_raw::in_force`]: of the clip, over those of the media, over those
//! of the project for its source; of the media and the project where there is no clip), sent as
//! the source describes them ([`camera_raw::sent`]), at a tier ([`camera_raw::tier_of`]): the
//! whole size for an analysis and a still, the smallest that covers what is shown for a monitor.
//! A file whose plugin cannot be used is refused by the name of that plugin
//! ([`MediaError::NeedsPlugin`]), never read as a picture of nothing.
//!
//! A frame comes as its source gives it: developed by a plugin (R'G'B'A), or a mosaic
//! ([`columbina_media::PictureFormat::Mosaic`]) that whoever draws it develops on the card as it
//! is uploaded. Whoever reads its pixels on the processor asks for them developed
//! ([`RawFrames::rgba`]).
//!
//! A reader that is given the media alone, without the project (a job on a thread of its own),
//! is given it with its settings in force put in its place ([`media_in_force`]), as the pool
//! develops media with no project by the settings of the media alone.

use std::path::Path;
use std::sync::Arc;

use columbina_media::raw::{
    self, RawClip, RawFacts, RawPixels, RawRequest, RawSettings, RawSource, Route, Tier,
};
use columbina_media::{MediaError, NativePicture, PictureFormat, Rgba};
use columbina_model::raw::CameraRaw;
use columbina_model::{Media, Project};

use crate::play::camera_raw;

/// The source of camera raw that reads the file of media, if one does: none of media that libav
/// reads.
///
/// # Errors
/// The plugin that reads it cannot be used ([`MediaError::NeedsPlugin`]).
#[must_use]
pub fn source_of(media: &Media) -> Option<Result<Arc<dyn RawSource>, MediaError>> {
    match raw::shared().route_of(media) {
        Route::Libav => None,
        Route::Raw(source) => Some(Ok(source)),
        Route::Needs(known, problem) => Some(Err(camera_raw::needed(known, problem))),
    }
}

/// The settings of camera raw in force of `media` as the clip `clip` of `project` shows it (of
/// the media and the project where `clip` names no clip, as the source monitor shows it); none
/// of media that is no camera raw of a source that can be used.
#[must_use]
pub fn settings_in_force(project: &Project, media: &Media, clip: &str) -> Option<CameraRaw> {
    let source = source_of(media)?.ok()?;
    Some(camera_raw::in_force(
        Some(project),
        media,
        clip,
        source.id(),
    ))
}

/// `media` as a reader without the project develops it: with the settings in force as the clip
/// `clip` of `project` shows it in the place of its own ([`settings_in_force`]); as it is where
/// it is no camera raw.
#[must_use]
pub fn media_in_force(project: &Project, media: &Media, clip: &str) -> Media {
    let mut copy = media.clone();
    if let Some(settings) = settings_in_force(project, media, clip) {
        copy.raw = Some(settings);
    }
    copy
}

/// The pixels that a clip is asked for: words where the clip is developed in them, as a picture
/// encoded for a display or as log is; else the first it is developed in (`ProRes` RAW and
/// `LibRaw`'s: half floats, of a mosaic).
fn pixels_of(facts: &RawFacts) -> Result<RawPixels, MediaError> {
    if facts.pixels.contains(&RawPixels::Rgba16) {
        Ok(RawPixels::Rgba16)
    } else {
        facts
            .pixels
            .first()
            .copied()
            .ok_or_else(|| MediaError::Unsupported("the clip is developed in no pixels".into()))
    }
}

/// The frames of a clip of camera raw that is open, developed at one tier with one set of
/// settings. It is cheap to clone: the clip is shared, and its frames may be asked for from
/// several threads at once.
#[derive(Clone)]
pub struct RawFrames {
    clip: Arc<dyn RawClip>,
    settings: Arc<RawSettings>,
    tier: Tier,
    pixels: RawPixels,
    best: bool,
    /// Whether its pictures are marked mirrored, as the facts of its media say.
    mirrored: bool,
}

impl RawFrames {
    /// The frames of `media`, developed with the settings in force as the clip `clip` of
    /// `project` shows it (of the media alone where there is no project), at the tier of a picture
    /// shown at `shown` pixels (the whole size where none), for a render where `best`; none of
    /// media that libav reads. This blocks while the file is opened.
    ///
    /// # Errors
    /// The plugin that reads it cannot be used ([`MediaError::NeedsPlugin`]), or failed; the
    /// media is a still that is not read ([`camera_raw::no_still`]); the file cannot be opened;
    /// or the clip is developed in no pixels.
    #[must_use]
    pub fn of_media(
        project: Option<&Project>,
        media: &Media,
        clip: &str,
        shown: Option<(u32, u32)>,
        best: bool,
    ) -> Option<Result<RawFrames, MediaError>> {
        let source = match source_of(media)? {
            Ok(source) => source,
            Err(error) => return Some(Err(error)),
        };
        if let Err(error) = camera_raw::no_still(media, &source) {
            return Some(Err(error));
        }
        let settings = camera_raw::in_force(project, media, clip, source.id());
        let mirrored = media.facts.video.as_ref().is_some_and(|video| video.mirror);
        Some(Self::open(
            &source,
            Path::new(&media.path),
            &settings,
            shown,
            best,
            mirrored,
        ))
    }

    /// The frames of the file at `path`, which is no media of the project (a still named by its
    /// path), developed as the file and its sidecar say, at the whole size and at the best of
    /// its source; none of a file that libav reads. This blocks while the file is opened.
    ///
    /// # Errors
    /// As [`RawFrames::of_media`].
    #[must_use]
    pub fn of_path(path: &Path) -> Option<Result<RawFrames, MediaError>> {
        let source = match raw::shared().route(path) {
            Route::Libav => return None,
            // A DNG named alone is a still, as the Photo page takes it in, and no frame of a
            // sequence of CinemaDNG (which is refused of a single file).
            Route::Raw(source) if source.id() == columbina_media::cinema_dng::ID => {
                columbina_media::raw_still::source()
            }
            Route::Raw(source) => source,
            Route::Needs(known, problem) => {
                return Some(Err(camera_raw::needed(known, problem)));
            }
        };
        Some(Self::open(
            &source,
            path,
            &CameraRaw::default(),
            None,
            true,
            false,
        ))
    }

    /// Open the file at `path` by `source`.
    fn open(
        source: &Arc<dyn RawSource>,
        path: &Path,
        settings: &CameraRaw,
        shown: Option<(u32, u32)>,
        best: bool,
        mirrored: bool,
    ) -> Result<RawFrames, MediaError> {
        let clip: Arc<dyn RawClip> = Arc::from(source.open(path)?);
        let facts = clip.facts();
        let tier = camera_raw::tier_of(&facts.sizes, shown);
        let pixels = pixels_of(facts)?;
        let settings = Arc::new(camera_raw::sent(settings, &facts.settings));
        Ok(RawFrames {
            clip,
            settings,
            tier,
            pixels,
            best,
            mirrored,
        })
    }

    /// The same frames developed with `settings` (the settings in force, as the model has them)
    /// in the place of those they were.
    #[must_use]
    pub fn with_settings(&self, settings: &CameraRaw) -> RawFrames {
        RawFrames {
            settings: Arc::new(camera_raw::sent(settings, &self.clip.facts().settings)),
            ..self.clone()
        }
    }

    /// Its pictures marked mirrored, or not, from now on.
    pub fn set_mirrored(&mut self, mirrored: bool) {
        self.mirrored = mirrored;
    }

    /// What its source said of the clip.
    #[must_use]
    pub fn facts(&self) -> &RawFacts {
        self.clip.facts()
    }

    /// The tier that its frames are developed at.
    #[must_use]
    pub fn tier(&self) -> Tier {
        self.tier
    }

    /// The width and the height of a frame of it, at its tier.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        let facts = self.facts();
        facts
            .size(self.tier)
            .or_else(|| facts.size(Tier::Full))
            .unwrap_or((0, 0))
    }

    /// Its last frame, counted from 0.
    #[must_use]
    pub fn last(&self) -> i64 {
        (self.facts().frames - 1).max(0)
    }

    /// The frame `frame`, from 0, as its source gives it: developed (R'G'B'A), or a mosaic to be
    /// developed as it is drawn. This blocks while it is developed.
    ///
    /// # Errors
    /// There is no such frame ([`MediaError::OutOfRange`]); it cannot be read or developed; or
    /// its source failed ([`MediaError::Plugin`]).
    pub fn picture(&self, frame: i64) -> Result<NativePicture, MediaError> {
        let developed = self.clip.frame(&RawRequest {
            frame,
            tier: self.tier,
            pixels: self.pixels,
            settings: &self.settings,
            target: None,
            cancel: None,
            best: self.best,
        })?;
        let mut picture = developed.picture;
        picture.mirrored = self.mirrored;
        Ok(picture)
    }

    /// The frame `frame` as a small picture of 8 bits of `width` × `height`, as it is stored (not
    /// turned), for whoever reads its pixels on the processor: a mosaic developed as its settings
    /// say ([`columbina_media::prores_raw::rgba_of`]: made BT.709 and encoded by the curve of
    /// sRGB), a developed picture taken as it is, each pixel the one nearest its middle. This
    /// blocks while it is developed.
    ///
    /// # Errors
    /// As [`RawFrames::picture`]; or a mosaic cannot be developed.
    pub fn rgba(&self, frame: i64, width: u32, height: u32) -> Result<Rgba, MediaError> {
        let picture = self.picture(frame)?;
        rgba_of(&picture, width, height)
    }
}

/// A picture of camera raw as a small picture of 8 bits of `width` × `height`: a mosaic
/// developed on the processor, a picture of words or of half floats taken as it is, each pixel
/// the one nearest its middle; alpha 255.
///
/// # Errors
/// A mosaic cannot be developed; or the picture is of Y'CbCr, which no source of camera raw
/// gives.
pub fn rgba_of(picture: &NativePicture, width: u32, height: u32) -> Result<Rgba, MediaError> {
    if let Some(raw) = &picture.mosaic {
        let developed = raw.developed().map_err(|error| {
            MediaError::Decode(format!("the frame cannot be developed: {error}"))
        })?;
        return Ok(columbina_media::prores_raw::rgba_of(
            &developed, width, height,
        ));
    }
    if !picture.format.is_rgb() {
        return Err(MediaError::Unsupported(format!(
            "a picture of camera raw of {:?}",
            picture.format
        )));
    }
    let floats = picture.format == PictureFormat::RgbaF16;
    let byte = |word: u16| -> u8 {
        if floats {
            encoded(crate::gallery::half_to_f32(word))
        } else {
            u8::try_from((u32::from(word) * 255 + 32_767) / 65_535).unwrap_or(u8::MAX)
        }
    };
    let mut data = Vec::with_capacity(width as usize * height as usize * 4);
    if picture.width == 0 || picture.height == 0 {
        data.resize(width as usize * height as usize * 4, 0);
    } else {
        for y in 0..height {
            for x in 0..width {
                let from_x = nearest(x, width, picture.width);
                let from_y = nearest(y, height, picture.height);
                let [red, green, blue, _] = picture.rgba(from_x, from_y);
                data.extend_from_slice(&[byte(red), byte(green), byte(blue), 255]);
            }
        }
    }
    Ok(Rgba {
        width,
        height,
        data,
    })
}

/// The pixel of a row of `from` pixels nearest the middle of the pixel `at` of a row of `to`.
fn nearest(at: u32, to: u32, from: u32) -> u32 {
    let middle = (u64::from(at) * 2 + 1) * u64::from(from) / (u64::from(to.max(1)) * 2);
    u32::try_from(middle)
        .unwrap_or(u32::MAX)
        .min(from.saturating_sub(1))
}

/// A value of linear light as a byte encoded by the curve of sRGB, cut to 0..1; 0 of one that is
/// not a number.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a value from 0 to 255"
)]
fn encoded(value: f32) -> u8 {
    if value.is_nan() {
        return 0;
    }
    let value = value.clamp(0.0, 1.0);
    let coded = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (coded * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The picture of a still named by its path (a reference of a wipe, the picture of a
/// watermark), where it is camera raw: its first frame at the whole size, as the file and its
/// sidecar say, a mosaic to be developed as it is drawn; none of a file that libav reads. This
/// blocks.
///
/// # Errors
/// As [`RawFrames::of_path`] and [`RawFrames::picture`].
#[must_use]
pub fn still_of_path(path: &Path) -> Option<Result<NativePicture, MediaError>> {
    let frames = RawFrames::of_path(path)?;
    Some(frames.and_then(|frames| frames.picture(0)))
}

#[cfg(test)]
#[path = "raw_frames_tests.rs"]
mod tests;
