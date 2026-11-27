//! The AI of photos on the engine's side (photo plan P19–P21, spec §11 and §12.6): what the jobs
//! of the AI selections (`subject`, `people`, `object` and `sky`, `jobs/select_ai.rs`) and of skin
//! smoothing (`skin`, `jobs/skin.rs`) share.
//!
//! - The files of the models that they run ([`ModelFile`]), each run through the engine's runtime
//!   with the job's cancel ([`runner`]), so that a job that is cancelled terminates the run that is
//!   under way (§12.3).
//! - Their failures: a model that is not installed fails the job at once, with reason `model` and
//!   `result: {model}` ([`require`]); a run that was cancelled fails it with `cancelled`, and any
//!   other failure of a run with `model`, the model named ([`failure`]).
//! - What they read of a photo: its current version as it was read ([`Read`], held to be so when
//!   the job's change is applied), the size of its picture ([`picture_size`]), and through a
//!   [`Source`] (the engine's is [`Drawn`], which draws with the prober) a picture of it for a
//!   model, the luma of its pixels and where a point of the photo as framed is on its picture.
//! - [`masks`]: a model's mask made a mask of the picture.

pub mod masks;

use columbina_infer::{Cancel, InferError, Input, Output, Runtime};
use columbina_model::layers::{Affine, Hash};
use columbina_model::{Look, Project};
use columbina_pixels::{PixelsError, Plane, Rect};
use serde_json::json;

use crate::photo::jobs::{EngineParts, JobFailure};
use crate::photo::stack::StackParts;
use crate::photo::still::Wanted;
use crate::photo::{draw, pictures, select, store, Prober};
use crate::rpc::Fault;

/// A file of a model of the registry (`infer/src/models.json`), as it is run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelFile {
    /// The id of the model.
    pub model: &'static str,
    /// The name of its file that is run.
    pub file: &'static str,
}

/// `BiRefNet_lite`: the mask of the subject of a picture (§12.6.7).
pub const SUBJECT: ModelFile = ModelFile {
    model: "birefnet_lite",
    file: "birefnet_lite.onnx",
};

/// `MODNet`: the matte of the person of a picture (§12.6.8).
pub const PERSON: ModelFile = ModelFile {
    model: "modnet",
    file: "modnet_photographic_portrait_matting.onnx",
};

/// Selfie Multiclass: the parts of the people of a picture (§12.6.4).
pub const PARTS: ModelFile = ModelFile {
    model: "selfie_multiclass",
    file: "selfie_multiclass_256x256.onnx",
};

/// The encoder of `EfficientSAM-Ti`, whose decoder finds the object at points or in a box, and
/// the sky (§12.6.6).
pub const SAM_ENCODER: ModelFile = ModelFile {
    model: "efficientsam_ti",
    file: "efficient_sam_vitt_encoder.onnx",
};

/// The decoder of `EfficientSAM-Ti`.
pub const SAM_DECODER: ModelFile = ModelFile {
    model: "efficientsam_ti",
    file: "efficient_sam_vitt_decoder.onnx",
};

/// Whether `model` is on this computer and checked: installed, or imported by hand.
#[must_use]
pub fn installed(runtime: &Runtime, model: &str) -> bool {
    runtime
        .status(model)
        .is_some_and(|status| status.state.is_present())
}

/// That `model` is installed, before a job reads anything (§11: a kind that needs a model that is
/// not installed fails at once).
///
/// # Errors
/// It is not: reason `model`, and `result: {model}`.
pub fn require(runtime: &Runtime, model: &str) -> Result<(), JobFailure> {
    if installed(runtime, model) {
        Ok(())
    } else {
        Err(not_installed(model))
    }
}

/// The failure of a job that needs `model`, which is not installed.
#[must_use]
pub fn not_installed(model: &str) -> JobFailure {
    JobFailure {
        reason: "model",
        message: format!("the model {model} is not installed"),
        result: Some(json!({ "model": model })),
    }
}

/// The failure of a job whose run of `model` met `error`: `cancelled` where the run was
/// cancelled, else `model` (a model that is missing or damaged, a runtime that does not load, a
/// run that failed), the model named in its result so that the page can show where to get it.
#[must_use]
pub fn failure(model: &str, error: &InferError) -> JobFailure {
    if matches!(error, InferError::Cancelled) {
        return cancelled();
    }
    JobFailure {
        reason: "model",
        message: format!("{model}: {error}"),
        result: Some(json!({ "model": model })),
    }
}

/// The failure of a job that was cancelled.
#[must_use]
pub fn cancelled() -> JobFailure {
    JobFailure {
        reason: "cancelled",
        message: "the job was cancelled".to_owned(),
        result: None,
    }
}

/// The failure of a job whose photo changed while it ran, so that what it made no longer fits.
#[must_use]
pub fn stale() -> JobFailure {
    JobFailure {
        reason: "stale",
        message: "the photo changed while the job ran".to_owned(),
        result: None,
    }
}

/// The failure of a job asked with params that it does not take.
#[must_use]
pub fn params(message: String) -> JobFailure {
    JobFailure {
        reason: "params",
        message,
        result: None,
    }
}

/// The failure of a job that the engine could not draw or read for: the fault's words, and its
/// data (where its own reason is) as the result.
#[must_use]
pub fn from_fault(fault: Fault) -> JobFailure {
    JobFailure {
        reason: "failed",
        message: fault.message,
        result: fault.data,
    }
}

/// The failure of a job that the pixel store could not read or write for.
#[must_use]
pub fn from_pixels(error: &PixelsError) -> JobFailure {
    JobFailure {
        reason: "pixels",
        message: format!("the pixel store: {error}"),
        result: None,
    }
}

/// The failure of a job whose picture for a model has no map back to the photo's picture.
#[must_use]
pub fn unmapped() -> JobFailure {
    JobFailure {
        reason: "failed",
        message: "the picture given to the model is not mapped onto the photo's picture".to_owned(),
        result: None,
    }
}

/// A run of `file` through `runtime`, given `cancel`, so that a run under way is terminated once
/// it is set (§12.3): what `columbina_infer::models` runs a model through (`models::Run`).
pub fn runner<'a>(
    runtime: &'a Runtime,
    file: ModelFile,
    cancel: &'a Cancel,
) -> impl Fn(Vec<Input>) -> Result<Vec<Output>, InferError> + 'a {
    move |inputs| runtime.run(file.model, file.file, inputs, cancel)
}

/// The current version of `photo` in `project`.
///
/// # Errors
/// There is no such photo, or it has no current version (`failed`).
pub fn current<'p>(project: &'p Project, photo: &str) -> Result<&'p Look, JobFailure> {
    project
        .photos
        .iter()
        .find(|held| held.id == photo)
        .and_then(|held| held.current())
        .ok_or_else(|| JobFailure {
            reason: "failed",
            message: format!("there is no photo {photo} with a current version"),
            result: None,
        })
}

/// The size of the picture of the current version of `photo` (§2: its still's size as it is
/// stored, which every mask and selection of it is of).
///
/// # Errors
/// There is no such photo or media, or its picture cannot be read (`failed`).
pub fn picture_size(
    prober: &Prober,
    project: &Project,
    photo: &str,
) -> Result<(u32, u32), JobFailure> {
    let (found, media) = draw::photo_of(project, photo).map_err(from_fault)?;
    let raw = found.current().and_then(|look| look.raw.as_ref());
    let picture = prober
        .library()
        .picture(&Wanted::any(media, raw))
        .map_err(from_fault)?;
    Ok(picture.still.size())
}

/// What a job read of the current version of a photo, which must be as it was, under the lock,
/// when the job's change is applied (§11): else the job fails `stale`.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    /// The photo.
    pub photo: String,
    /// The place of its current version among its versions.
    pub version: usize,
    /// The key of its picture (`photo::store::analysis_key`): everything that moves its pixels,
    /// so that a mask made of it is of the picture that it is applied to.
    pub key: Option<String>,
    /// What was selected of it.
    pub selection: Option<Hash>,
    /// The project's next id: what a layer added with no id is named by.
    pub next_id: u64,
}

impl Read {
    /// What is read of the current version of `photo` in `project`.
    ///
    /// # Errors
    /// There is no such photo, or it has no current version (`failed`).
    pub fn of(project: &Project, photo: &str) -> Result<Read, JobFailure> {
        let look = current(project, photo)?;
        let version = project
            .photos
            .iter()
            .find(|held| held.id == photo)
            .map_or(0, |held| held.version);
        Ok(Read {
            photo: photo.to_owned(),
            version,
            key: store::analysis_key(project, photo),
            selection: look
                .selection
                .as_ref()
                .map(|selection| selection.mask.clone()),
            next_id: project.next_id,
        })
    }

    /// Whether the photo's current version in `project` is the version read, of the same
    /// picture.
    #[must_use]
    pub fn same_picture(&self, project: &Project) -> bool {
        let version = project
            .photos
            .iter()
            .find(|held| held.id == self.photo)
            .map(|held| held.version);
        version == Some(self.version)
            && current(project, &self.photo).is_ok()
            && store::analysis_key(project, &self.photo) == self.key
    }

    /// Whether what is selected of the photo's current version in `project` is what was read.
    #[must_use]
    pub fn same_selection(&self, project: &Project) -> bool {
        current(project, &self.photo).is_ok_and(|look| {
            look.selection.as_ref().map(|selection| &selection.mask) == self.selection.as_ref()
        })
    }

    /// Whether the project's next id is the one read, so that a layer added with no id is given
    /// [`Read::new_layer`].
    #[must_use]
    pub fn same_next_id(&self, project: &Project) -> bool {
        project.next_id == self.next_id
    }

    /// The id that the engine gives a layer added with none while the next id is the one read:
    /// `y` and that number (the model's `Counter::make`; no id of the engine's shape with a number
    /// as large is held yet, so it is the first that it tries).
    #[must_use]
    pub fn new_layer(&self) -> String {
        format!("y{}", self.next_id)
    }
}

/// What a job reads of the picture of a photo: the engine's [`Drawn`], or a test's planes.
pub trait Source {
    /// A picture for a model: display sRGB values 0..1, upright, its long side at most `long`;
    /// and the affine map from its pixels to the picture's.
    ///
    /// # Errors
    /// It cannot be drawn.
    fn picture(&mut self, long: u32) -> Result<(Plane<[f32; 3]>, Affine), JobFailure>;

    /// The luma of the display values of the pixels of `rect` of the picture, in the picture's
    /// own orientation and at its full resolution, row after row.
    ///
    /// # Errors
    /// It cannot be drawn.
    fn luma(&mut self, rect: Rect) -> Result<Plane<f32>, JobFailure>;

    /// The point of the picture (picture pixels) that a point of the photo as it is framed
    /// (output pixels) is drawn from.
    ///
    /// # Errors
    /// The photo is not there.
    fn picture_of_output(&mut self, point: [f64; 2]) -> Result<[f64; 2], JobFailure>;
}

/// The current version of a photo as a job draws it, through the engine's prober (`with`, one
/// short turn for each picture, so that the views and the thumbnails are not held up while a
/// model runs).
pub struct Drawn<'a> {
    pub parts: &'a EngineParts,
    pub project: &'a Project,
    pub photo: &'a str,
    pub look: &'a Look,
    /// The layer that the picture is the zone-L composite below (`photo::pictures`), or none for
    /// the background alone.
    pub until: Option<usize>,
}

impl Source for Drawn<'_> {
    fn picture(&mut self, long: u32) -> Result<(Plane<[f32; 3]>, Affine), JobFailure> {
        let (parts, project, photo, look, until) =
            (self.parts, self.project, self.photo, self.look, self.until);
        let pictured = parts
            .prober
            .with(|drawer| {
                let mut stack = StackParts {
                    store: &parts.pixels,
                    drawer,
                    project,
                    photo,
                    look,
                };
                pictures::display_plane(&mut stack, until, long)
            })
            .map_err(from_fault)?;
        Ok((pictured.plane, pictured.to_picture))
    }

    fn luma(&mut self, rect: Rect) -> Result<Plane<f32>, JobFailure> {
        let (parts, project, photo, look, until) =
            (self.parts, self.project, self.photo, self.look, self.until);
        let pictured = parts
            .prober
            .with(|drawer| {
                let mut stack = StackParts {
                    store: &parts.pixels,
                    drawer,
                    project,
                    photo,
                    look,
                };
                pictures::display_rect(&mut stack, until, rect, 1.0)
            })
            .map_err(from_fault)?;
        masks::luma_over(&pictured.plane, &pictured.to_picture, rect).ok_or_else(unmapped)
    }

    fn picture_of_output(&mut self, point: [f64; 2]) -> Result<[f64; 2], JobFailure> {
        let (project, photo) = (self.project, self.photo);
        self.parts
            .prober
            .with(|drawer| select::picture_of_output(project, drawer, photo, point))
            .map_err(from_fault)
    }
}

#[cfg(test)]
mod tests {
    use columbina_infer::{InferError, Paths, Runtime};
    use serde_json::json;

    use super::{failure, require, SAM_ENCODER, SUBJECT};

    #[test]
    fn a_model_that_is_not_installed_fails_at_once_with_reason_model_and_names_it() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = Runtime::new(Paths::new(dir.path().to_path_buf(), None));
        let Err(failed) = require(&runtime, SUBJECT.model) else {
            panic!("a model that is not there is required");
        };
        assert_eq!(failed.reason, "model");
        assert_eq!(failed.result, Some(json!({ "model": "birefnet_lite" })));
    }

    #[test]
    fn a_run_that_is_cancelled_fails_as_cancelled_and_another_failure_names_its_model() {
        let cancelled = failure(SAM_ENCODER.model, &InferError::Cancelled);
        assert_eq!(cancelled.reason, "cancelled");
        assert_eq!(cancelled.result, None);
        let failed = failure(SAM_ENCODER.model, &InferError::Run("no output".to_owned()));
        assert_eq!(failed.reason, "model");
        assert_eq!(failed.result, Some(json!({ "model": "efficientsam_ti" })));
    }
}
