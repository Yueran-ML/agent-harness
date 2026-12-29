//! The export of photos (plan P4, `photo.export`): each photo of a list drawn whole, graded and
//! framed, at the size asked for, and written into a folder as a JPEG, a PNG or a TIFF of the
//! space asked for, with its ICC profile, the EXIF of its original and what it was given by
//! hand; one photo after another, as a job of the queue of exports ([`crate::render::Renders`]),
//! so that it is told of and cancelled as an export of a timeline is.
//!
//! - [`size`]: the size written, and the scale that the photo is drawn at to make it.
//! - [`pixels`]: the photo drawn in bands of tiles, in linear BT.2020, and made the size written
//!   without seams.
//! - [`write`](mod@write): the file, written as its rows are made, its colours made those of
//!   its space (`clavilux_media::photo::Converter`).
//! - [`metadata`] and [`ifd`]: its EXIF and XMP, and, where it is asked to mark retouched
//!   photos (`retouched_flag`), how its version was made.
//! - [`names`]: the name of its file, and how it is kept from what is there.
//!
//! # Colour
//!
//! A photo is drawn through its input transform and its grade, then back into linear BT.2020
//! (`Output::Working`), not through the output transform of the project: the file says its own
//! space, and its colours are those of the space it is written in, as its profile says. What is
//! beyond the gamut of that space, or above its white, is clipped (the output transform of a
//! project of HDR is not done, so highlights above the white of SDR are clipped likewise).

mod ifd;
mod metadata;
mod names;
mod pixels;
mod size;
#[cfg(test)]
mod tests;
mod write;

use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use clavilux_media::photo::{Converter, Space};
use clavilux_model::Project;
use serde::Deserialize;
use serde_json::{json, Value};

use super::draw::{self, Drawer};
use super::still::Library;
use crate::gpu::Graphics;
use crate::grading::LutPlaces;
use crate::paths::plain;
use crate::play::Notify;
use crate::probe::drawing;
use crate::rpc::Fault;
use ifd::Order;
use metadata::{Details, DigitalSource, Written};
use names::{Facts, Names, Pattern};
pub use pixels::Tiling;
use pixels::{Bands, Pixels};
pub use size::Size;
pub use write::Format;
use write::{too_large, Encoding, Meta};

/// The quality of a JPEG where none is asked for.
const DEFAULT_QUALITY: u8 = 90;

/// The longest suffix of a name, in characters.
const LONGEST_SUFFIX: usize = 64;

/// The space that a photo is exported in, as `photo.export` names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Colours {
    #[default]
    Srgb,
    DisplayP3,
    AdobeRgb,
}

impl From<Colours> for Space {
    fn from(colours: Colours) -> Space {
        match colours {
            Colours::Srgb => Space::Srgb,
            Colours::DisplayP3 => Space::DisplayP3,
            Colours::AdobeRgb => Space::AdobeRgb,
        }
    }
}

/// What `photo.export` is asked (PROTOCOL.md, Exporting photos).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four settings of yes or no, each a field of the request"
)]
pub struct Request {
    pub photos: Vec<String>,
    pub folder: String,
    pub format: Format,
    #[serde(default)]
    pub quality: Option<u8>,
    #[serde(default)]
    pub bits: Option<u8>,
    #[serde(default)]
    pub space: Colours,
    #[serde(default)]
    pub size: Size,
    #[serde(default)]
    pub enlarge: bool,
    #[serde(default)]
    pub strip_gps: bool,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub suffix: String,
    #[serde(default)]
    pub overwrite: bool,
    /// Whether the XMP of each photo says how its version was made, where it is retouched
    /// ([`DigitalSource`]); false unless asked (the export dialog's "Mark as retouched").
    #[serde(default)]
    pub retouched_flag: bool,
    /// The revision of the project that the client prepared the export by, checked by the
    /// session as `render.start`'s is.
    #[serde(default)]
    pub revision: Option<u64>,
}

/// How each photo is written, checked.
#[derive(Clone, Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "five settings of yes or no, each of the request"
)]
pub struct Settings {
    pub format: Format,
    pub quality: u8,
    pub sixteen: bool,
    pub space: Space,
    pub size: Size,
    pub enlarge: bool,
    pub strip_gps: bool,
    pub pattern: Pattern,
    pub suffix: String,
    pub overwrite: bool,
    /// Whether the XMP says how the version exported was made ([`DigitalSource`]).
    pub retouched_flag: bool,
    pub tiling: Tiling,
}

/// The refusal of params of `photo.export` for `reason`.
fn refused(reason: &str, message: String) -> Fault {
    Fault::params(message).with_data(json!({"reason": reason}))
}

impl Settings {
    /// The settings that `request` asks for.
    ///
    /// # Errors
    /// A quality or a depth that its format does not take (`-32602`, `quality` or `bits`), a
    /// size that cannot be (`size`), or a pattern of names or a suffix that cannot be read
    /// (`name`).
    pub fn of(request: &Request) -> Result<Settings, Fault> {
        let quality = match (request.format, request.quality) {
            (_, None) => DEFAULT_QUALITY,
            (Format::Jpeg, Some(quality)) if (1..=100).contains(&quality) => quality,
            (Format::Jpeg, Some(quality)) => {
                return Err(refused(
                    "quality",
                    format!("the quality of a JPEG is from 1 to 100, not {quality}"),
                ))
            }
            (format, Some(_)) => {
                return Err(refused(
                    "quality",
                    format!(
                        "quality applies only to jpeg, not {}",
                        format.protocol_name()
                    ),
                ))
            }
        };
        let sixteen = match (request.format, request.bits) {
            (_, None | Some(8)) => false,
            (Format::Png | Format::Tiff, Some(16)) => true,
            (format, Some(bits)) => {
                return Err(refused(
                    "bits",
                    format!(
                        "{} is written at 8 bits{}, not {bits}",
                        format.protocol_name(),
                        if format == Format::Jpeg { "" } else { " or 16" }
                    ),
                ))
            }
        };
        request.size.check()?;
        let pattern = request
            .name
            .as_deref()
            .map_or_else(|| Ok(Pattern::default()), Pattern::parse)?;
        let suffix = &request.suffix;
        let fenced = format!("x{suffix}x");
        if suffix.chars().count() > LONGEST_SUFFIX || names::safe(&fenced) != fenced {
            return Err(refused(
                "name",
                format!(
                    "a suffix of names is at most {LONGEST_SUFFIX} characters, none of them \
                     <>:\"/\\|?* or a control, not {suffix:?}"
                ),
            ));
        }
        Ok(Settings {
            format: request.format,
            quality,
            sixteen,
            space: request.space.into(),
            size: request.size,
            enlarge: request.enlarge,
            strip_gps: request.strip_gps,
            pattern,
            suffix: suffix.clone(),
            overwrite: request.overwrite,
            retouched_flag: request.retouched_flag,
            tiling: Tiling::default(),
        })
    }
}

/// An export of photos, checked before it starts.
pub struct Plan {
    pub photos: Vec<String>,
    /// Where the files go: a directory that is there, as the system names it (canonical;
    /// it is told as `plain` writes it).
    pub folder: PathBuf,
    pub settings: Settings,
    /// The files of the media of the project and of their proxies, which are never written.
    pub sources: Vec<PathBuf>,
}

impl Plan {
    /// Check `request` against `project`, whose folder is `project_dir`.
    ///
    /// # Errors
    /// No photo is named (`-32602`), one is not there (`missing`), the folder is not an
    /// absolute directory that is there, or is within the project's cache (`folder`), or the
    /// settings cannot be (as [`Settings::of`]).
    pub fn new(project: &Project, request: &Request, project_dir: &Path) -> Result<Plan, Fault> {
        if request.photos.is_empty() {
            return Err(Fault::params("photo.export exports one photo or more"));
        }
        for photo in &request.photos {
            draw::photo_of(project, photo)?;
        }
        let folder = Path::new(&request.folder);
        let canonical = folder
            .is_absolute()
            .then(|| std::fs::canonicalize(folder).ok())
            .flatten()
            .filter(|canonical| canonical.is_dir())
            .ok_or_else(|| {
                refused(
                    "folder",
                    format!(
                        "the folder of an export of photos must be an absolute directory that is \
                         there, not {}",
                        folder.display()
                    ),
                )
            })?;
        if std::fs::canonicalize(project_dir.join("cache"))
            .is_ok_and(|cache| canonical.starts_with(cache))
        {
            return Err(refused(
                "folder",
                "photos cannot be exported inside the project cache".to_owned(),
            ));
        }
        let settings = Settings::of(request)?;
        let sources = project
            .media
            .iter()
            .flat_map(|media| {
                std::iter::once(PathBuf::from(&media.path))
                    .chain(media.proxy.as_ref().map(|proxy| PathBuf::from(&proxy.path)))
            })
            .collect();
        Ok(Plan {
            photos: request.photos.clone(),
            folder: canonical,
            settings,
            sources,
        })
    }
}

/// What an export of one photo wrote: where, at what size, and what it left out.
#[derive(Clone, Debug, PartialEq)]
pub struct Exported {
    pub path: PathBuf,
    pub size: (u32, u32),
    pub left_out: Vec<&'static str>,
}

impl Exported {
    /// As `render.progress` tells it, of photo `photo`.
    fn json(&self, photo: &str) -> Value {
        let mut file = json!({
            "photo": photo,
            "path": plain(self.path.clone()),
            "width": self.size.0,
            "height": self.size.1,
        });
        if !self.left_out.is_empty() {
            file["left_out"] = json!(self.left_out);
        }
        file
    }
}

/// What the export of one photo is of.
pub struct One<'a> {
    pub project: &'a Project,
    pub settings: &'a Settings,
    /// Whose turns the drawing takes (none in the tests).
    pub graphics: Option<&'a Graphics>,
    pub cancel: &'a AtomicBool,
    /// Its place in the export, from 1, and how many photos the export writes.
    pub index: usize,
    pub count: usize,
}

/// The refusal of a colour that cannot be converted, or a profile that cannot be written.
fn colour_failed(error: &clavilux_media::MediaError) -> Fault {
    drawing(&error.to_string())
}

/// Export photo `photo` as `one` says, drawn by `drawer`, named by `names`, telling `progress`
/// how much of it is written.
///
/// # Errors
/// The export was cancelled; the photo cannot be drawn (as `Drawer::draw`) or is too large for
/// its format (`-32602`, `too_large`); or its file cannot be written or put in its place
/// (`-32001`, `write` or `exists`).
#[allow(
    clippy::too_many_lines,
    reason = "the photo found, its size, its metadata, its name, then its file written and put in place, in order"
)]
pub fn export_one(
    one: &One,
    drawer: &mut Drawer,
    names: &mut Names,
    photo: &str,
    progress: &mut dyn FnMut(f64),
) -> Result<Exported, Fault> {
    let settings = one.settings;
    let (found, media) = draw::photo_of(one.project, photo)?;
    let own = one
        .project
        .media
        .iter()
        .find(|candidate| candidate.id == found.media)
        .map_or(media, |candidate| &**candidate);
    let output = drawer.output_size(one.project, photo)?;
    let shape = size::shape(output, settings.size, settings.enlarge);
    if shape.size.0 > size::MOST_SIDE || shape.size.1 > size::MOST_SIDE {
        return Err(too_large(format!(
            "an exported photo is at most {} pixels a side, not {}×{}",
            size::MOST_SIDE,
            shape.size.0,
            shape.size.1
        )));
    }
    // The EXIF of the still that it is drawn from, else of the photo's own (a render of an edit
    // may have none).
    let original = metadata::read(Path::new(&media.path)).or_else(|| {
        (own.id != media.id)
            .then(|| metadata::read(Path::new(&own.path)))
            .flatten()
    });
    let details = Details {
        title: found.title.clone(),
        caption: found.caption.clone(),
        keywords: found.keywords.clone(),
        time: found.time,
        place: found.place,
    };
    let written = Written {
        size: shape.size,
        space: settings.space,
        strip_gps: settings.strip_gps,
    };
    let order = original
        .as_ref()
        .map_or(Order::Little, |original| original.order);
    // How the version drawn was made, where the export is asked to say it.
    let source = found
        .current()
        .filter(|_| settings.retouched_flag)
        .and_then(DigitalSource::of);
    // Opaque MakerNotes can include a preview predating the crop or retouch.
    let keep_note = found
        .current()
        .is_some_and(|look| look.frame.crop.is_none() && DigitalSource::of(look).is_none());
    let meta = Meta {
        icc: settings
            .space
            .icc()
            .map_err(|error| colour_failed(&error))?,
        exif: metadata::tree(original.as_ref(), &details, &written, order, keep_note),
        lean: metadata::tree(original.as_ref(), &details, &written, order, false),
        order,
        xmp: metadata::xmp(&details, source),
        title: details.title.clone(),
        caption: details.caption.clone(),
    };
    let converter = Converter::new(settings.space).map_err(|error| colour_failed(&error))?;
    let stem = Path::new(&own.path).file_stem().map_or_else(
        || own.name.clone(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    let date = metadata::date(found.time, original.as_ref());
    let base = settings.pattern.name(&Facts {
        name: &stem,
        photo,
        version: found.current().map_or("", |look| look.name.as_str()),
        index: one.index,
        count: one.count,
        title: &found.title,
        date: date.as_deref(),
    });
    let mut staged = names.staged()?;
    let staged_path = staged.path().to_owned();
    let left_out = {
        let mut out = BufWriter::with_capacity(1 << 20, staged.as_file_mut());
        let bands = Bands::new(
            drawer,
            one.graphics,
            one.project,
            photo,
            shape.scale,
            shape.drawn,
            settings.tiling,
            one.cancel,
        );
        let mut pixels = Pixels::new(bands, shape.size);
        let encoding = Encoding {
            format: settings.format,
            quality: settings.quality,
            sixteen: settings.sixteen,
            converter: &converter,
        };
        let left_out = write::write(
            &mut pixels,
            &encoding,
            &meta,
            &mut out,
            one.cancel,
            progress,
        )?;
        out.flush()
            .map_err(|error| names::write_failed(&staged_path, &error))?;
        left_out
    };
    if one.cancel.load(Ordering::Acquire) {
        return Err(pixels::cancelled());
    }
    let path = names.publish(
        staged.into_temp_path(),
        &base,
        &settings.suffix,
        settings.format.extension(),
    )?;
    Ok(Exported {
        path,
        size: shape.size,
        left_out,
    })
}

/// What tells of an export of photos as it goes (`render.progress`).
struct Teller {
    notify: Notify,
    job: String,
    /// The folder of the export, as it is told.
    folder: PathBuf,
    count: usize,
    done: usize,
    failed: usize,
    /// The photo being written, and how much of it is.
    photo: Option<String>,
    part: f64,
    /// What each photo done came to.
    files: Vec<Value>,
    since: Instant,
    told: Option<Instant>,
    message: Option<String>,
}

impl Teller {
    #[allow(clippy::cast_precision_loss, reason = "display-only export speed")]
    fn tell(&mut self, state: &str) {
        if state == "running"
            && self
                .told
                .is_some_and(|at| at.elapsed() < Duration::from_millis(250))
        {
            return;
        }
        let mut note = json!({
            "job": self.job,
            "kind": "photos",
            "state": state,
            "frame": self.done,
            "frames": self.count,
            "fps": self.done as f64 / self.since.elapsed().as_secs_f64().max(0.001),
            "path": self.folder,
            "failed": self.failed,
        });
        if state == "running" {
            if let Some(photo) = &self.photo {
                note["photo"] = json!(photo);
                note["part"] = json!(self.part);
            }
        } else {
            note["files"] = json!(self.files);
        }
        if let Some(message) = &self.message {
            note["message"] = json!(message);
        }
        (self.notify)(&note);
        self.told = Some(Instant::now());
    }
}

/// Read the picture of photo `photo` of `project` through `library` (which keeps it for the
/// drawing), so that a file that is not there fails the photo as such, whether or not there is
/// a card.
fn readable(project: &Project, photo: &str, library: &Library) -> Result<(), Fault> {
    let (found, media) = draw::photo_of(project, photo)?;
    let raw = found.current().and_then(|look| look.raw.as_ref());
    library
        .picture(&super::still::Wanted::any(media, raw))
        .map(|_| ())
}

/// The drawer of the export, made where there is none or the card it was of was made again.
fn drawer_for<'d>(
    graphics: &Graphics,
    drawer: &'d mut Option<Drawer>,
    library: &Library,
    luts: &LutPlaces,
) -> Result<&'d mut Drawer, Fault> {
    let gpu = graphics
        .gpu()
        .map_err(|error| drawing(&error.to_string()))?;
    if drawer
        .as_ref()
        .is_none_or(|drawer| !Arc::ptr_eq(drawer.gpu(), &gpu) || drawer.gpu().is_lost())
    {
        *drawer = Some(Drawer::new(gpu, library.clone(), luts.clone()));
    }
    Ok(drawer.as_mut().expect("made above"))
}

/// An export of photos as a job of the queue: what it runs on its thread.
pub struct Job {
    project: Arc<Project>,
    plan: Plan,
    graphics: Arc<Graphics>,
    library: Library,
    luts: LutPlaces,
    notify: Notify,
    cancel: Arc<AtomicBool>,
    id: String,
}

impl Job {
    #[allow(
        clippy::too_many_arguments,
        reason = "the export, the card, the pictures, the LUTs, and the job of the queue"
    )]
    #[must_use]
    pub fn new(
        project: Arc<Project>,
        plan: Plan,
        graphics: Arc<Graphics>,
        library: Library,
        luts: LutPlaces,
        notify: Notify,
        cancel: Arc<AtomicBool>,
        job: String,
    ) -> Job {
        Job {
            project,
            plan,
            graphics,
            library,
            luts,
            notify,
            cancel,
            id: job,
        }
    }

    /// Export each photo in turn, telling of it, until all are done or the job is cancelled;
    /// set `completed` before the last word of it is told. A photo that cannot be exported is
    /// told of in `files` and the others go on; the job fails where none could be.
    pub fn run(self, completed: &AtomicBool) {
        let Job {
            project,
            plan,
            graphics,
            library,
            luts,
            notify,
            cancel,
            id: job,
        } = self;
        let count = plan.photos.len();
        let mut teller = Teller {
            notify,
            job,
            folder: plain(plan.folder.clone()),
            count,
            done: 0,
            failed: 0,
            photo: None,
            part: 0.0,
            files: Vec::new(),
            since: Instant::now(),
            told: None,
            message: None,
        };
        let mut names = Names::new(plan.folder.clone(), plan.settings.overwrite, &plan.sources);
        let mut drawer = None;
        let mut first_failure = None;
        for (at, photo) in plan.photos.iter().enumerate() {
            if cancel.load(Ordering::Acquire) {
                break;
            }
            teller.photo = Some(photo.clone());
            teller.part = 0.0;
            teller.tell("running");
            let one = One {
                project: &project,
                settings: &plan.settings,
                graphics: Some(&*graphics),
                cancel: &cancel,
                index: at + 1,
                count,
            };
            let exported = readable(&project, photo, &library)
                .and_then(|()| drawer_for(&graphics, &mut drawer, &library, &luts))
                .and_then(|drawer| {
                    export_one(&one, drawer, &mut names, photo, &mut |part| {
                        teller.part = part;
                        teller.tell("running");
                    })
                });
            match exported {
                Ok(exported) => teller.files.push(exported.json(photo)),
                Err(_) if cancel.load(Ordering::Acquire) => break,
                Err(fault) => {
                    teller.failed += 1;
                    first_failure.get_or_insert_with(|| fault.message.clone());
                    teller.files.push(json!({"photo": photo, "error": fault}));
                }
            }
            teller.done += 1;
        }
        teller.photo = None;
        let state = if cancel.load(Ordering::Acquire) {
            teller.message = Some("the export was cancelled".to_owned());
            "cancelled"
        } else if teller.failed == count {
            teller.message = first_failure;
            "failed"
        } else {
            if teller.failed > 0 {
                teller.message = Some(format!(
                    "{} of {count} photos could not be exported",
                    teller.failed
                ));
            }
            "done"
        };
        completed.store(true, Ordering::Release);
        teller.tell(state);
    }
}
