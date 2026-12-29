//! The jobs `subject`, `people`, `object` and `sky` (photo plan P19, P21; spec §11, §12.6): the
//! mask that a model gives of the picture of the current version of a photo, made a mask of the
//! picture (`photo::ai::masks`: upsampled, snapped to the picture's edges, thresholded), laid over
//! what was selected of it by the job's mode (`photo::select::combined`) and set as its selection
//! in one step (`photo::select::selection_op`).
//!
//! - `subject`: the mask of the subject that `BiRefNet_lite` finds.
//! - `people`: the matte of the person that `MODNet` finds, and the parts that Selfie Multiclass
//!   finds (the skin of the face and of the body, hair, clothes, the rest, the background), each
//!   asked by its name, all that are asked together.
//! - `object`: the object that `EfficientSAM-Ti` finds at points and in a box, given in output
//!   pixels as the page, the agent and the `ai_select` tool give them: each point taken to the
//!   picture through the frame and the legs (`select::picture_of_output`), and on to the pixels of
//!   the model's picture through the inverse of its affine; a box by its corners, as the box about
//!   them there (the box of a straightened photo is turned on its picture).
//! - `sky`: the sky (§12.6.6) at a point, or where none is given at the three points of the top of
//!   the picture where it is likeliest.
//!
//! The model is shown what the photo shows but for its grade: the zone-L composite below the grade
//! layer, or the background where the version has no layers, upright, at the level of its pyramid
//! that is at most [`LONG`] pixels long. The kind of a job is the `kind` of its params (the job
//! object of `photo.job`, which the `ai_select` tool gives in the same shape).

use std::sync::Arc;

use clavilux_infer::models::{birefnet, efficientsam, modnet, selfie, Run};
use clavilux_model::layers::{grade_index, Affine, Hash};
use clavilux_model::Project;
use clavilux_pixels::raster::Combine;
use clavilux_pixels::{Plane, Store};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{JobContext, JobFailure, JobOutcome};
use crate::photo::ai::masks::{self, Edge, ModelMask};
use crate::photo::ai::{self, Source};
use crate::photo::select;

/// The longest side of the picture that the models are shown: a level of the picture's pyramid is
/// taken as it is (`pictures::display_plane`), so the one whose long side is at most this has
/// more than 1024 pixels on it wherever the picture has, at least what `EfficientSAM` and
/// `BiRefNet` take, which resample it to their own (as `MODNet` and Selfie Multiclass do).
pub const LONG: u32 = 2048;

/// The stages of the progress of the jobs: the picture drawn for the model, the model run, its
/// mask made a mask of the picture, the selection set.
const PICTURE: &str = "reading";
const MODEL: &str = "model";
const MASK: &str = "model";
const SELECTION: &str = "writing";

/// The labels of the prompts of `EfficientSAM` (§12.6.6): a point of the object, and the top left
/// and the bottom right corners of a box about it.
const POINT: f32 = 1.0;
const TOP_LEFT: f32 = 2.0;
const BOTTOM_RIGHT: f32 = 3.0;

/// How a job's mask is laid over what was selected, as `photo.select`'s `mode` (§8.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    /// The new mask alone.
    #[default]
    Replace,
    /// The larger of the two.
    Add,
    /// What was selected less the new mask.
    Subtract,
    /// The smaller of the two.
    Intersect,
}

impl Mode {
    /// The combination of the pixel store's masks that it is.
    fn combine(self) -> Combine {
        match self {
            Mode::Replace => Combine::Replace,
            Mode::Add => Combine::Add,
            Mode::Subtract => Combine::Subtract,
            Mode::Intersect => Combine::Intersect,
        }
    }
}

/// A part of people that the job `people` selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Part {
    /// The whole person, by `MODNet`.
    Person,
    FaceSkin,
    BodySkin,
    Hair,
    Clothes,
    Others,
    Background,
}

impl Part {
    /// Its class among the six of Selfie Multiclass, in the model's order (background, hair, body
    /// skin, face skin, clothes, others); none for the person, which `MODNet` finds.
    fn class(self) -> Option<usize> {
        match self {
            Part::Person => None,
            Part::Background => Some(0),
            Part::Hair => Some(1),
            Part::BodySkin => Some(2),
            Part::FaceSkin => Some(3),
            Part::Clothes => Some(4),
            Part::Others => Some(5),
        }
    }
}

/// What a job of these kinds is asked: its params, as the job object of `photo.job` writes them.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Subject {
        #[serde(default)]
        mode: Mode,
    },
    People {
        #[serde(default = "person")]
        parts: Vec<Part>,
        #[serde(default)]
        mode: Mode,
    },
    Object {
        /// Points of the object, output pixels.
        #[serde(default)]
        points: Vec<[f64; 2]>,
        /// A box about it, `[x, y, width, height]` in output pixels.
        #[serde(default, rename = "box")]
        rect: Option<[f64; 4]>,
        #[serde(default)]
        mode: Mode,
    },
    Sky {
        /// A point of the sky, output pixels.
        #[serde(default)]
        point: Option<[f64; 2]>,
        #[serde(default)]
        mode: Mode,
    },
}

/// The parts that the job `people` selects unless it is told: the person.
fn person() -> Vec<Part> {
    vec![Part::Person]
}

/// Whether every one of `values` is a number.
fn numbers(values: &[f64]) -> bool {
    values.iter().all(|value| value.is_finite())
}

impl Request {
    /// The request of `params`.
    ///
    /// # Errors
    /// They are not of one of these kinds, or not what it takes (`params`).
    fn of(params: &Value) -> Result<Request, JobFailure> {
        let request = Request::deserialize(params)
            .map_err(|error| ai::params(format!("the params of the job: {error}")))?;
        if request.takes() {
            Ok(request)
        } else {
            Err(ai::params(format!(
                "the job {} is asked {}",
                request.kind(),
                request.needs()
            )))
        }
    }

    /// Whether its fields are what its kind takes.
    fn takes(&self) -> bool {
        match self {
            Request::Subject { .. } => true,
            Request::People { parts, .. } => !parts.is_empty(),
            Request::Object { points, rect, .. } => {
                (!points.is_empty() || rect.is_some())
                    && points.iter().all(|point| numbers(point))
                    && rect
                        .iter()
                        .all(|rect| numbers(rect) && rect[2] > 0.0 && rect[3] > 0.0)
            }
            Request::Sky { point, .. } => point.iter().all(|point| numbers(point)),
        }
    }

    /// Its kind, as it is written.
    fn kind(&self) -> &'static str {
        match self {
            Request::Subject { .. } => "subject",
            Request::People { .. } => "people",
            Request::Object { .. } => "object",
            Request::Sky { .. } => "sky",
        }
    }

    /// What its kind needs, in words.
    fn needs(&self) -> &'static str {
        match self {
            Request::Subject { .. } => "nothing but a mode",
            Request::People { .. } => "at least one part",
            Request::Object { .. } => {
                "points of numbers or a box of numbers of some width and height, or both"
            }
            Request::Sky { .. } => "a point of numbers, or none",
        }
    }

    /// How its mask is laid over what was selected.
    fn mode(&self) -> Mode {
        match self {
            Request::Subject { mode }
            | Request::People { mode, .. }
            | Request::Object { mode, .. }
            | Request::Sky { mode, .. } => *mode,
        }
    }

    /// The models that it runs, by id.
    fn models(&self) -> Vec<&'static str> {
        match self {
            Request::Subject { .. } => vec![ai::SUBJECT.model],
            Request::People { parts, .. } => {
                let mut models = Vec::new();
                if parts.contains(&Part::Person) {
                    models.push(ai::PERSON.model);
                }
                if parts.iter().any(|part| part.class().is_some()) {
                    models.push(ai::PARTS.model);
                }
                models
            }
            Request::Object { .. } | Request::Sky { .. } => vec![ai::SAM_ENCODER.model],
        }
    }
}

/// The runs of the models' files that these jobs need: through the engine's runtime with the
/// job's cancel, or a test's fakes.
struct Runs<'a> {
    subject: Run<'a>,
    person: Run<'a>,
    parts: Run<'a>,
    encoder: Run<'a>,
    decoder: Run<'a>,
}

/// What a request asks of its model: its prompts in the pixels of the model's picture.
#[derive(Clone, Debug, PartialEq)]
enum Asked {
    Subject,
    People { person: bool, classes: Vec<usize> },
    Object(Vec<([f32; 2], f32)>),
    Sky(Option<[f32; 2]>),
}

/// Run the job `subject`, `people`, `object` or `sky` (its `kind` in `params`) on the current
/// version of `photo`: its selection set, in one step, to the mask of the model laid over what
/// was selected by the job's mode; nothing where that leaves the selection as it was. Its result
/// is `{empty}`: whether nothing is selected then.
///
/// # Errors
/// The params are not what the kind takes (`params`); a model that it needs is not installed, or
/// a run of it fails (`model`, with `result: {model}`); the job is cancelled (`cancelled`); the
/// picture cannot be drawn (`picture`) or the selection read or written (`pixels`).
pub fn run(
    context: &mut JobContext<'_>,
    photo: &str,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let request = Request::of(params)?;
    let parts = Arc::clone(&context.parts);
    let cancel = context.cancel.clone();
    for model in request.models() {
        ai::require(&parts.ai, model)?;
    }
    let progress = &mut *context.progress;
    let project = parts.state.blocking_lock().snapshot();
    let read = ai::Read::of(&project, photo)?;
    let look = ai::current(&project, photo)?;
    let size = ai::picture_size(&parts.prober, &project, photo)?;
    let mut drawn = ai::Drawn {
        parts: &parts,
        project: &project,
        photo,
        look,
        until: grade_index(&look.layers),
    };
    let subject = ai::runner(&parts.ai, ai::SUBJECT, &cancel);
    let matte = ai::runner(&parts.ai, ai::PERSON, &cancel);
    let classes = ai::runner(&parts.ai, ai::PARTS, &cancel);
    let encoder = ai::runner(&parts.ai, ai::SAM_ENCODER, &cancel);
    let decoder = ai::runner(&parts.ai, ai::SAM_DECODER, &cancel);
    let runs = Runs {
        subject: &subject,
        person: &matte,
        parts: &classes,
        encoder: &encoder,
        decoder: &decoder,
    };
    let mask = selected(&mut drawn, &request, size, &runs, progress, &|| {
        cancel.is_cancelled()
    })?;
    if !mask.data.iter().any(|value| *value != 0) {
        return Err(JobFailure::new(
            "no_subject",
            "no matching region was detected",
        ));
    }
    progress(SELECTION, 0.95);
    let hash = combine(
        &parts.pixels,
        read.selection.as_ref(),
        &mask,
        request.mode(),
    )?;
    Ok(outcome(read, hash.as_ref()))
}

/// The new mask that `request` makes of the picture of `size` that `source` draws (not yet laid
/// over what was selected): the model's mask of its picture for the model, refined on the
/// picture and thresholded.
///
/// # Errors
/// As [`run`], but for the params and the installed models, which are checked before.
fn selected(
    source: &mut dyn Source,
    request: &Request,
    size: (u32, u32),
    runs: &Runs<'_>,
    progress: &mut dyn FnMut(&str, f64),
    cancelled: &dyn Fn() -> bool,
) -> Result<Plane<u8>, JobFailure> {
    progress(PICTURE, 0.05);
    let (picture, to_picture) = source.picture(LONG)?;
    let back = to_picture.inverse().ok_or_else(ai::unmapped)?;
    let asked = prompted(request, source, &back, (picture.width, picture.height))?;
    if cancelled() {
        return Err(ai::cancelled());
    }
    progress(MODEL, 0.15);
    let plane = model_mask(&asked, &picture, runs)?;
    drop(picture);
    progress(MASK, 0.5);
    let mask = ModelMask { plane, to_picture };
    let mut guide = |rect| source.luma(rect);
    masks::refined(
        size,
        &mask,
        Edge::Hard,
        &mut guide,
        cancelled,
        &mut |share| {
            progress(MASK, 0.5 + 0.4 * share);
        },
    )
}

/// What `request` asks of its model, its points and box taken from output pixels to the
/// picture's (`source`) and on to the pixels of the model's picture of `size` (`back`, the inverse
/// of its affine), held within it.
fn prompted(
    request: &Request,
    source: &mut dyn Source,
    back: &Affine,
    size: (u32, u32),
) -> Result<Asked, JobFailure> {
    Ok(match request {
        Request::Subject { .. } => Asked::Subject,
        Request::People { parts, .. } => Asked::People {
            person: parts.contains(&Part::Person),
            classes: parts.iter().copied().filter_map(Part::class).collect(),
        },
        Request::Object { points, rect, .. } => {
            let mut prompts = Vec::with_capacity(points.len() + 2);
            for point in points {
                prompts.push((model_point(source, back, size, *point)?, POINT));
            }
            if let Some(rect) = rect {
                let [top_left, bottom_right] = model_box(source, back, size, *rect)?;
                prompts.push((top_left, TOP_LEFT));
                prompts.push((bottom_right, BOTTOM_RIGHT));
            }
            Asked::Object(prompts)
        }
        Request::Sky { point, .. } => Asked::Sky(
            point
                .map(|point| model_point(source, back, size, point))
                .transpose()?,
        ),
    })
}

/// A point of output pixels in the pixels of the model's picture.
fn model_point(
    source: &mut dyn Source,
    back: &Affine,
    size: (u32, u32),
    point: [f64; 2],
) -> Result<[f32; 2], JobFailure> {
    let [x, y] = source.picture_of_output(point)?;
    let (u, v) = back.apply((x, y));
    if !(0.0..f64::from(size.0)).contains(&u) || !(0.0..f64::from(size.1)).contains(&v) {
        return Err(ai::params("the point is outside the picture".to_owned()));
    }
    Ok(held((u, v), size))
}

/// The box about the corners of a box of output pixels (`[x, y, width, height]`) in the pixels of
/// the model's picture: its top left and its bottom right corners.
fn model_box(
    source: &mut dyn Source,
    back: &Affine,
    size: (u32, u32),
    rect: [f64; 4],
) -> Result<[[f32; 2]; 2], JobFailure> {
    let [x, y, width, height] = rect;
    let (mut low, mut high) = (
        (f64::INFINITY, f64::INFINITY),
        (f64::NEG_INFINITY, f64::NEG_INFINITY),
    );
    for corner in [
        [x, y],
        [x + width, y],
        [x + width, y + height],
        [x, y + height],
    ] {
        let [px, py] = source.picture_of_output(corner)?;
        let (u, v) = back.apply((px, py));
        low = (low.0.min(u), low.1.min(v));
        high = (high.0.max(u), high.1.max(v));
    }
    if low.0 < 0.0 || low.1 < 0.0 || high.0 > f64::from(size.0) || high.1 > f64::from(size.1) {
        return Err(ai::params("the box is outside the picture".to_owned()));
    }
    Ok([held(low, size), held(high, size)])
}

/// A point of the model's picture of `size` held within it.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a point within a picture of at most a few thousand pixels"
)]
fn held((x, y): (f64, f64), size: (u32, u32)) -> [f32; 2] {
    [
        x.clamp(0.0, f64::from(size.0)) as f32,
        y.clamp(0.0, f64::from(size.1)) as f32,
    ]
}

/// The mask that the model of `asked` gives of `picture`, in its pixels, 0..1.
fn model_mask(
    asked: &Asked,
    picture: &Plane<[f32; 3]>,
    runs: &Runs<'_>,
) -> Result<Plane<f32>, JobFailure> {
    match asked {
        Asked::Subject => birefnet::subject(picture, runs.subject)
            .map_err(|error| ai::failure(ai::SUBJECT.model, &error)),
        Asked::People { person, classes } => people(picture, *person, classes, runs),
        Asked::Object(prompts) => {
            efficientsam::segment(picture, prompts, runs.encoder, runs.decoder)
                .map_err(|error| ai::failure(ai::SAM_ENCODER.model, &error))
        }
        Asked::Sky(point) => efficientsam::sky(picture, *point, runs.encoder, runs.decoder)
            .map_err(|error| ai::failure(ai::SAM_ENCODER.model, &error)),
    }
}

/// The people of `picture`: the person's matte where `person` is asked, and the parts of
/// `classes`, the largest of them at each pixel.
fn people(
    picture: &Plane<[f32; 3]>,
    person: bool,
    classes: &[usize],
    runs: &Runs<'_>,
) -> Result<Plane<f32>, JobFailure> {
    let mut union = Plane::new(picture.width, picture.height, 0.0_f32);
    if person {
        let matte = modnet::person(picture, runs.person)
            .map_err(|error| ai::failure(ai::PERSON.model, &error))?;
        lay_largest(&mut union, &matte);
    }
    if !classes.is_empty() {
        let found = selfie::parts(picture, runs.parts)
            .map_err(|error| ai::failure(ai::PARTS.model, &error))?;
        for class in classes {
            if let Some(part) = found.get(*class) {
                lay_largest(&mut union, part);
            }
        }
    }
    Ok(union)
}

/// `plane` laid into `union` by the larger of the two at each pixel.
fn lay_largest(union: &mut Plane<f32>, plane: &Plane<f32>) {
    for (into, value) in union.data.iter_mut().zip(&plane.data) {
        *into = into.max(*value);
    }
}

/// `mask` laid over the selection `old` by `mode` (`select::combined`), its set persisted: the new
/// selection, none where nothing is selected.
///
/// # Errors
/// The selection cannot be read or written (`pixels`).
fn combine(
    store: &Store,
    old: Option<&Hash>,
    mask: &Plane<u8>,
    mode: Mode,
) -> Result<Option<Hash>, JobFailure> {
    let options = select::Options {
        mode: mode.combine(),
        feather: 0.0,
        antialias: true,
    };
    select::combined(store, old, mask, &options, true).map_err(ai::from_store)
}

/// The outcome of a job that read `read` and made the selection `hash`: `set_photo_selection` of
/// it, one step (none where it is what was selected), applied while the version, its picture and
/// its selection are as read.
fn outcome(read: ai::Read, hash: Option<&Hash>) -> JobOutcome {
    let changes = if hash == read.selection.as_ref() {
        Vec::new()
    } else {
        vec![select::selection_op(&read.photo, hash)]
    };
    JobOutcome {
        changes,
        check: Box::new(move |project: &Project| {
            read.same_picture(project) && read.same_selection(project)
        }),
        result: json!({ "empty": hash.is_none() }),
        unrecorded: false,
    }
}

#[cfg(test)]
#[allow(
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps,
    clippy::float_cmp,
    reason = "the fake runs of the models take their inputs whole and answer a Result, as a run \
              does; the prompts compared are worked out to the bit"
)]
mod tests {
    //! The bounds below are guesses until the tests run:
    //!
    //! | test | bound | guessed |
    //! |---|---|---|
    //! | every test that reads a mask back | the pixels 2 or more away from the edge of the picture's two halves, wholly in or out | yes |

    use std::cell::RefCell;

    use clavilux_infer::models::Run;
    use clavilux_infer::{InferError, Input, Output, OutputData};
    use clavilux_model::layers::{Affine, Hash, Selection};
    use clavilux_model::{Media, Photo, Project};
    use clavilux_pixels::{read_r8, Digest, Plane, Rect, Store};
    use serde_json::{json, Value};

    use super::{combine, outcome, selected, Mode, Request, Runs};
    use crate::photo::ai::{self, masks, Source};
    use crate::photo::jobs::JobFailure;
    use crate::photo::select;

    /// The size of the picture of the tests; the model is shown it at half its size.
    const SIZE: (u32, u32) = (64, 48);

    /// The colour of a pixel of the picture.
    type Colour = fn(u32, u32) -> [f32; 3];

    /// Whether a pixel `(x, y)` of a picture of `width` × `height` is in the decoder's mask.
    type Inside = fn(usize, usize, usize, usize) -> bool;

    fn plane<T: Copy>(width: u32, height: u32, value: impl Fn(u32, u32) -> T) -> Plane<T> {
        let mut data = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height {
            for x in 0..width {
                data.push(value(x, y));
            }
        }
        Plane {
            width,
            height,
            data,
        }
    }

    fn done<T>(result: Result<T, JobFailure>) -> T {
        match result {
            Ok(value) => value,
            Err(failure) => panic!("failed: {} ({})", failure.reason, failure.message),
        }
    }

    /// A light left half and a dark right half.
    fn halves(x: u32, _: u32) -> [f32; 3] {
        if x < SIZE.0 / 2 {
            [0.9, 0.8, 0.7]
        } else {
            [0.1, 0.1, 0.2]
        }
    }

    /// A blue sky over green fields.
    fn sky_over_fields(_: u32, y: u32) -> [f32; 3] {
        if y < SIZE.1 / 2 {
            [0.4, 0.6, 0.95]
        } else {
            [0.2, 0.5, 0.1]
        }
    }

    /// A picture of [`SIZE`] whose pixel `(x, y)` is `colour(x, y)`, shown to a model at half its
    /// size; a point of the photo as framed is the point of the picture `shift` away from it.
    struct Drawn {
        colour: Colour,
        shift: [f64; 2],
    }

    impl Source for Drawn {
        fn picture(&mut self, _: u32) -> Result<(Plane<[f32; 3]>, Affine), JobFailure> {
            let colour = self.colour;
            let shown = plane(SIZE.0 / 2, SIZE.1 / 2, |x, y| colour(2 * x, 2 * y));
            Ok((shown, Affine([2.0, 0.0, 0.0, 2.0, 0.0, 0.0])))
        }

        fn luma(&mut self, rect: Rect) -> Result<Plane<f32>, JobFailure> {
            let colour = self.colour;
            let width = u32::try_from(rect.x1 - rect.x0).unwrap();
            let height = u32::try_from(rect.y1 - rect.y0).unwrap();
            let (x0, y0) = (
                u32::try_from(rect.x0).unwrap(),
                u32::try_from(rect.y0).unwrap(),
            );
            Ok(plane(width, height, |x, y| {
                masks::luma(colour(x0 + x, y0 + y))
            }))
        }

        fn picture_of_output(&mut self, point: [f64; 2]) -> Result<[f64; 2], JobFailure> {
            Ok([point[0] + self.shift[0], point[1] + self.shift[1]])
        }
    }

    /// The dimensions of the first input of a run.
    fn shape(inputs: &[Input]) -> Vec<usize> {
        inputs[0].shape().to_vec()
    }

    fn floats(name: &str, shape: Vec<i64>, data: Vec<f32>) -> Output {
        Output {
            name: name.to_owned(),
            shape,
            data: OutputData::F32(data),
        }
    }

    /// A run that no test should come to.
    fn never(_: Vec<Input>) -> Result<Vec<Output>, InferError> {
        panic!("a model was run that the request does not need")
    }

    /// `BiRefNet`: the left half of its square is the subject.
    fn subject(inputs: Vec<Input>) -> Result<Vec<Output>, InferError> {
        let side = shape(&inputs)[3];
        let logits = (0..side * side)
            .map(|at| if at % side < side / 2 { 8.0 } else { -8.0 })
            .collect();
        Ok(vec![floats("output_image", vec![1, 1, 1024, 1024], logits)])
    }

    /// `MODNet`: the left half of what it is given is the person.
    fn matte(inputs: Vec<Input>) -> Result<Vec<Output>, InferError> {
        let dims = shape(&inputs);
        let (height, width) = (dims[2], dims[3]);
        let alpha = (0..height * width)
            .map(|at| if at % width < width / 2 { 1.0 } else { 0.0 })
            .collect();
        Ok(vec![floats("output", vec![1, 1, 512, 672], alpha)])
    }

    /// Selfie Multiclass: the left half of its square is the skin of a face, the right half the
    /// background.
    fn classes(_: Vec<Input>) -> Result<Vec<Output>, InferError> {
        let mut scores = Vec::with_capacity(256 * 256 * 6);
        for _ in 0..256 {
            for x in 0..256 {
                let class = if x < 128 { 3 } else { 0 };
                scores.extend((0..6).map(|at| if at == class { 10.0 } else { 0.0 }));
            }
        }
        Ok(vec![floats("scores", vec![1, 256, 256, 6], scores)])
    }

    /// The encoder of `EfficientSAM`: embeddings of nothing.
    fn encoder(_: Vec<Input>) -> Result<Vec<Output>, InferError> {
        Ok(vec![floats(
            "image_embeddings",
            vec![1, 256, 64, 64],
            vec![0.0; 256 * 64 * 64],
        )])
    }

    /// The decoder of `EfficientSAM`, its prompts kept in `asked`: its best mask is the half of
    /// the picture that `inside` says.
    fn decoder(
        asked: &RefCell<Vec<(Vec<f32>, Vec<f32>)>>,
        inside: Inside,
    ) -> impl Fn(Vec<Input>) -> Result<Vec<Output>, InferError> + '_ {
        move |inputs: Vec<Input>| {
            let floats_of = |input: &Input| match input {
                Input::F32 { data, .. } => data.clone(),
                _ => Vec::new(),
            };
            asked
                .borrow_mut()
                .push((floats_of(&inputs[1]), floats_of(&inputs[2])));
            let Input::I64 { data: size, .. } = &inputs[3] else {
                panic!("the size of the picture is of 64-bit integers");
            };
            let (height, width) = (
                usize::try_from(size[0]).unwrap(),
                usize::try_from(size[1]).unwrap(),
            );
            let mut masks = Vec::with_capacity(3 * height * width);
            for mask in 0..3 {
                for at in 0..height * width {
                    let (x, y) = (at % width, at / width);
                    let logit = if mask == 0 && inside(x, y, width, height) {
                        5.0
                    } else {
                        -5.0
                    };
                    masks.push(logit);
                }
            }
            Ok(vec![
                floats("output_masks", vec![1, 1, 3, 24, 32], masks),
                floats("iou_predictions", vec![1, 1, 3], vec![0.9, 0.2, 0.1]),
            ])
        }
    }

    fn left(x: usize, _: usize, width: usize, _: usize) -> bool {
        x < width / 2
    }

    fn top(_: usize, y: usize, _: usize, height: usize) -> bool {
        y < height / 2
    }

    /// The mask that `request` makes of a picture that `colour` paints, with `runs`.
    fn mask_of(request: &Value, colour: Colour, runs: &Runs<'_>) -> Plane<u8> {
        let request = done(Request::of(request));
        let mut drawn = Drawn {
            colour,
            shift: [0.0, 0.0],
        };
        done(selected(
            &mut drawn,
            &request,
            SIZE,
            runs,
            &mut |_, _| {},
            &|| false,
        ))
    }

    /// Whether `mask` is in its left half and out of its right half, but by the two columns
    /// about the middle.
    fn left_half(mask: &Plane<u8>) -> bool {
        (0..mask.height).all(|y| {
            (0..mask.width).all(|x| match x {
                0..=29 => mask.at(x, y) == 255,
                34.. => mask.at(x, y) == 0,
                _ => true,
            })
        })
    }

    fn runs<'a>(
        subject: Run<'a>,
        person: Run<'a>,
        parts: Run<'a>,
        encoder: Run<'a>,
        decoder: Run<'a>,
    ) -> Runs<'a> {
        Runs {
            subject,
            person,
            parts,
            encoder,
            decoder,
        }
    }

    #[test]
    fn each_kind_reads_its_fields_and_refuses_others() {
        let object = done(Request::of(&json!({
            "kind": "object", "points": [[10.0, 6.0]], "box": [0.0, 0.0, 20.0, 30.0], "mode": "add"
        })));
        assert_eq!(object.mode(), Mode::Add);
        assert_eq!(object.models(), vec!["efficientsam_ti"]);
        let people = done(Request::of(
            &json!({"kind": "people", "parts": ["person", "hair"]}),
        ));
        assert_eq!(people.mode(), Mode::Replace);
        assert_eq!(people.models(), vec!["modnet", "selfie_multiclass"]);
        let person = done(Request::of(&json!({"kind": "people"})));
        assert_eq!(person.models(), vec!["modnet"]);
        assert_eq!(
            done(Request::of(&json!({"kind": "subject"}))).models(),
            vec!["birefnet_lite"]
        );
        assert_eq!(
            done(Request::of(&json!({"kind": "sky", "mode": "intersect"}))).mode(),
            Mode::Intersect
        );
        for refused in [
            json!({"kind": "object"}),
            json!({"kind": "object", "box": [0.0, 0.0, 0.0, 4.0]}),
            json!({"kind": "people", "parts": []}),
            json!({"kind": "people", "parts": ["ears"]}),
            json!({"kind": "subject", "point": [1.0, 2.0]}),
            json!({"kind": "sky", "mode": "exclude"}),
            json!({"kind": "fill"}),
            json!({"mode": "add"}),
        ] {
            let Err(failed) = Request::of(&refused) else {
                panic!("{refused} is taken");
            };
            assert_eq!(failed.reason, "params", "{refused}");
        }
    }

    #[test]
    fn a_subject_is_the_mask_of_birefnet_laid_on_the_picture_and_snapped_to_its_edges() {
        let made = mask_of(
            &json!({"kind": "subject"}),
            halves,
            &runs(&subject, &never, &never, &never, &never),
        );
        assert_eq!((made.width, made.height), SIZE);
        assert!(left_half(&made));
    }

    #[test]
    fn people_are_the_person_of_modnet_and_the_parts_of_selfie_multiclass_together() {
        let person = mask_of(
            &json!({"kind": "people"}),
            halves,
            &runs(&never, &matte, &never, &never, &never),
        );
        assert!(left_half(&person));
        let skin = mask_of(
            &json!({"kind": "people", "parts": ["face_skin"]}),
            halves,
            &runs(&never, &never, &classes, &never, &never),
        );
        assert!(left_half(&skin));
        // The background is the right half: with the person, all of it.
        let both = mask_of(
            &json!({"kind": "people", "parts": ["person", "background"]}),
            halves,
            &runs(&never, &matte, &classes, &never, &never),
        );
        assert!(both.data.iter().all(|value| *value == 255));
    }

    #[test]
    fn an_object_is_asked_at_its_points_and_its_box_taken_to_the_pixels_of_the_models_picture() {
        let asked = RefCell::new(Vec::new());
        let decode = decoder(&asked, left);
        let request = done(Request::of(&json!({
            "kind": "object", "points": [[10.0, 6.0]], "box": [0.0, 0.0, 20.0, 30.0]
        })));
        // The photo as framed is the picture moved by (2, 4); the model's picture is half of it.
        let mut drawn = Drawn {
            colour: halves,
            shift: [2.0, 4.0],
        };
        let made = done(selected(
            &mut drawn,
            &request,
            SIZE,
            &runs(&never, &never, &never, &encoder, &decode),
            &mut |_, _| {},
            &|| false,
        ));
        assert!(left_half(&made));
        let asked = asked.borrow();
        assert_eq!(asked.len(), 1);
        let (points, labels) = &asked[0];
        assert_eq!(points, &vec![6.0, 5.0, 1.0, 2.0, 11.0, 17.0]);
        assert_eq!(labels, &vec![1.0, 2.0, 3.0]);
    }

    #[test]
    fn the_sky_is_found_at_its_point_or_at_the_top_of_the_picture() {
        let asked = RefCell::new(Vec::new());
        let decode = decoder(&asked, top);
        let at_point = mask_of(
            &json!({"kind": "sky", "point": [10.0, 3.0]}),
            sky_over_fields,
            &runs(&never, &never, &never, &encoder, &decode),
        );
        let anywhere = mask_of(
            &json!({"kind": "sky"}),
            sky_over_fields,
            &runs(&never, &never, &never, &encoder, &decode),
        );
        for made in [&at_point, &anywhere] {
            for y in 0..SIZE.1 {
                for x in 0..SIZE.0 {
                    match y {
                        0..=21 => assert_eq!(made.at(x, y), 255, "at ({x}, {y})"),
                        26.. => assert_eq!(made.at(x, y), 0, "at ({x}, {y})"),
                        _ => {}
                    }
                }
            }
        }
        let asked = asked.borrow();
        assert_eq!(asked.len(), 2);
        // The point given, at half its place; then three points of the top band, of a point each.
        assert_eq!(asked[0].0, vec![5.0, 1.5]);
        assert_eq!(asked[0].1, vec![1.0]);
        assert_eq!(asked[1].1, vec![1.0, 1.0, 1.0]);
        let (points, _) = asked[1].0.as_chunks::<2>();
        assert_eq!(points.len(), 3);
        assert!(points.iter().all(|point| point[1] < 4.0));
    }

    #[test]
    fn a_run_that_is_cancelled_fails_the_job_as_cancelled() {
        let cancelled =
            |_: Vec<Input>| -> Result<Vec<Output>, InferError> { Err(InferError::Cancelled) };
        let request = done(Request::of(&json!({"kind": "subject"})));
        let mut drawn = Drawn {
            colour: halves,
            shift: [0.0, 0.0],
        };
        let Err(failed) = selected(
            &mut drawn,
            &request,
            SIZE,
            &runs(&cancelled, &never, &never, &never, &never),
            &mut |_, _| {},
            &|| false,
        ) else {
            panic!("a cancelled run makes a mask");
        };
        assert_eq!(failed.reason, "cancelled");
    }

    #[test]
    fn a_cancel_before_the_model_runs_fails_the_job_as_cancelled() {
        let request = done(Request::of(&json!({"kind": "subject"})));
        let mut drawn = Drawn {
            colour: halves,
            shift: [0.0, 0.0],
        };
        let Err(failed) = selected(
            &mut drawn,
            &request,
            SIZE,
            &runs(&never, &never, &never, &never, &never),
            &mut |_, _| {},
            &|| true,
        ) else {
            panic!("a cancelled job makes a mask");
        };
        assert_eq!(failed.reason, "cancelled");
    }

    #[test]
    fn a_model_that_fails_fails_the_job_and_names_the_model() {
        let failing = |_: Vec<Input>| -> Result<Vec<Output>, InferError> {
            Err(InferError::Missing("modnet".to_owned()))
        };
        let request = done(Request::of(&json!({"kind": "people"})));
        let mut drawn = Drawn {
            colour: halves,
            shift: [0.0, 0.0],
        };
        let Err(failed) = selected(
            &mut drawn,
            &request,
            SIZE,
            &runs(&never, &failing, &never, &never, &never),
            &mut |_, _| {},
            &|| false,
        ) else {
            panic!("a failed run makes a mask");
        };
        assert_eq!(failed.reason, "model");
        assert_eq!(failed.result, Some(json!({"model": "modnet"})));
    }

    /// The selection of the right half of the picture, persisted.
    fn right_half(store: &Store) -> Hash {
        let mask = plane(SIZE.0, SIZE.1, |x, _| if x >= SIZE.0 / 2 { 255 } else { 0 });
        done(masks::persisted(store, &mask))
    }

    fn read_back(store: &Store, hash: &Hash) -> Plane<u8> {
        let set = store.set(&Digest::parse(&hash.0).unwrap()).unwrap();
        let whole = Rect {
            x0: 0,
            y0: 0,
            x1: i64::from(SIZE.0),
            y1: i64::from(SIZE.1),
        };
        read_r8(store, &set, whole, 0).unwrap()
    }

    #[test]
    fn the_new_mask_is_laid_over_the_selection_by_the_mode() {
        let store = Store::in_memory();
        let old = right_half(&store);
        let new = plane(SIZE.0, SIZE.1, |x, _| if x < SIZE.0 / 2 { 255 } else { 0 });
        let added = done(combine(&store, Some(&old), &new, Mode::Add)).unwrap();
        assert!(read_back(&store, &added)
            .data
            .iter()
            .all(|value| *value == 255));
        let replaced = done(combine(&store, Some(&old), &new, Mode::Replace)).unwrap();
        assert_eq!(read_back(&store, &replaced), new);
        let subtracted = done(combine(&store, Some(&old), &new, Mode::Subtract));
        assert_eq!(subtracted.as_ref(), Some(&old));
        let intersected = done(combine(&store, Some(&old), &new, Mode::Intersect));
        assert_eq!(intersected, None);
    }

    /// A project of one photo `p1`, of the sample's first media.
    fn project() -> Project {
        let mut project = Project::sample();
        let mut media: Media = Media::clone(&project.media[0]);
        media.id = "m9".into();
        project.media.push(media.into());
        project.photos.push(Photo::new("p1", "m9").into());
        project
    }

    #[test]
    fn a_selection_is_set_in_one_change_that_says_whether_it_is_empty() {
        let store = Store::in_memory();
        let project = project();
        let read = done(ai::Read::of(&project, "p1"));
        let made = right_half(&store);
        let set = outcome(read.clone(), Some(&made));
        assert_eq!(set.changes, vec![select::selection_op("p1", Some(&made))]);
        assert_eq!(set.result, json!({"empty": false}));
        assert!(!set.unrecorded);
        assert!((set.check)(&project));
        let none = outcome(read, None);
        // Nothing was selected and nothing is: no change at all.
        assert_eq!(none.changes, Vec::<Value>::new());
        assert_eq!(none.result, json!({"empty": true}));
    }

    #[test]
    fn a_selection_changed_while_the_job_ran_fails_its_check() {
        let store = Store::in_memory();
        let project = project();
        let read = done(ai::Read::of(&project, "p1"));
        let made = right_half(&store);
        let set = outcome(read, Some(&made));
        let mut changed = project.clone();
        changed.photos[0].current_mut().unwrap().selection = Some(Selection {
            mask: Hash("a".repeat(64)),
        });
        assert!((set.check)(&project));
        assert!(!(set.check)(&changed));
    }
}
