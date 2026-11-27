//! Photos drawn (plan P3): a photo of the project at its own size, not as a clip of a timeline,
//! graded by the grade of its current version through the pipeline of the Color page and framed
//! by its frame (`columbina_model::photo`).
//!
//! - [`still`]: the pictures of photos, decoded once (`columbina_media::photo`) into the working
//!   space of photos, linear BT.2020 in half floats, and kept with a pyramid of each, by their
//!   media and the stamp of their file, to a budget of bytes; of camera raw, developed with the
//!   settings of the version drawn (its Raw tab), as large as it is drawn.
//! - [`geometry`]: where the pixels of a photo come from, worked out without the card: its
//!   orientation and frame, the size it is drawn at, its tiles, the level of its pyramid that is
//!   read, and what a view of it draws.
//! - [`lens`]: the lens corrections and the Transform of a version, done to its picture before
//!   its frame, and what `photo.lens` tells of the lens of a photo.
//! - [`colour`]: the project's colour management and the grades of photos, made ready on a card.
//! - [`draw`]: an area of a photo drawn ([`Drawer::draw`]) and read back for an export
//!   ([`Drawer::draw_area`]), and its thumbnail ([`Drawer::thumbnail`]).
//! - [`monitor`]: the photo that the timeline monitor shows in place of its timeline
//!   (`viewer.photo`).
//! - [`export`]: photos written as files, JPEG, PNG or TIFF, at a size, in a space, with their
//!   metadata, a job of the queue of exports at a time (`photo.export`).
//! - [`compare`]: what the monitor shows of a photo otherwise: uncropped for the crop tool of the
//!   Photo page, and compared with a look before it.
//! - [`calls`]: the methods of photos: `viewer.photo`, `photo.thumbnail`, and what
//!   `view.sample`, `scopes.statistics` and `luts.preview` draw of a photo apart from the
//!   monitors ([`Prober`]).
//!
//! The layers of photos (photo spec §3–§13): [`store`], the project's pixel store as the
//! engine holds it (the checks of the pixels that a client's transaction names, the key of an
//! analysis, the garbage); [`stack`], the layers drawn; [`pending`], what a tool shows before it
//! commits; [`pictures`], pictures for the models and the wand; [`tools`], the tools of the
//! Photo page and their session; [`select`], selections; [`retouch`], what the retouching tools
//! write; [`jobs`], heavy work done one job at a time; [`analysis`], the faces and the people
//! found; [`ai`], the masks of the models; [`layer_thumbnails`], the pictures of the Layers
//! panel; [`look`], the agent's look at a photo; [`listing`], the agent's list of photos.
//!
//! # Colour
//!
//! A photo is decoded with what its file says of its colours (its ICC profile, or the numbers of
//! HEIF, or sRGB), into linear light of BT.2020 whose 1.0 is the white of SDR of the file: no
//! input space of its media is taken, as a still on a timeline takes one, since the file says
//! its own. Its input transform takes it from there into the space that grades are done in
//! ([`crate::managed::photo_input`]): of a project whose colour is managed (RCM, ACES), the
//! timeline space, by OCIO, as a picture whose input space is `Rec.2020 Linear`, but through no
//! Input DRT (a photo of SDR has nothing above the white of SDR to map down) and no adaptation of
//! white (it is D65); of `DaVinci YRGB`, which manages nothing, sRGB, so that a JPEG of sRGB is
//! graded and shown in the codes of its file, as a still of it on a timeline is, and one of
//! Display P3 or Adobe RGB as its colours are in sRGB. Then the grade, the project's LUTs and the
//! output transform, as a clip has them.

pub mod ai;
pub mod analysis;
pub mod calls;
pub mod colour;
pub mod compare;
pub mod draw;
pub mod export;
pub mod geometry;
pub mod jobs;
pub mod layer_thumbnails;
pub mod lens;
pub mod listing;
pub mod look;
pub mod monitor;
pub mod pending;
pub mod pictures;
pub mod retouch;
pub mod select;
pub mod stack;
pub mod still;
pub mod store;
#[cfg(test)]
mod tests;
pub mod tools;

use std::sync::{Arc, Mutex, PoisonError};

pub use colour::Colouring;
pub use draw::Drawer;
pub use monitor::Monitor;
pub use still::Library;

use crate::gpu::Graphics;
use crate::grading::LutPlaces;
use crate::probe::drawing;
use crate::rpc::Fault;

/// What every revision of the project tells the photo modules (photo spec §11.1): the queue of
/// jobs, which the analyses of beauty and reshape layers are asked of, and the pixel store. The
/// session holds it in its state and hands it to [`analysis::after`] at every revision; neither
/// blocks, nor takes the state.
#[allow(
    dead_code,
    reason = "read by analysis::after, which W3-08 writes in wave 3 over the stub of this wave"
)]
pub struct Hooks {
    pub jobs: Arc<jobs::Jobs>,
    pub pixels: Arc<columbina_pixels::Store>,
}

/// What draws photos apart from the monitors: thumbnails, and the pictures that `view.sample`,
/// `scopes.statistics` and `luts.preview` measure; its own [`Drawer`], made on the engine's card
/// as it is first wanted, and again on a card made in place of one lost, reading the pictures of
/// the engine's [`Library`].
pub struct Prober {
    graphics: Arc<Graphics>,
    library: Library,
    places: LutPlaces,
    drawer: Mutex<Option<Drawer>>,
}

impl Prober {
    #[must_use]
    pub fn new(graphics: Arc<Graphics>, library: Library, places: LutPlaces) -> Prober {
        Prober {
            graphics,
            library,
            places,
            drawer: Mutex::new(None),
        }
    }

    /// Do `work` with the drawer, made where it is not there or is of another card. This
    /// blocks, and one thing is drawn at a time: call it where blocking is allowed.
    ///
    /// # Errors
    /// There is no card (`-32004`, `draw`), or `work` fails.
    pub fn with<T>(&self, work: impl FnOnce(&mut Drawer) -> Result<T, Fault>) -> Result<T, Fault> {
        let gpu = self
            .graphics
            .gpu()
            .map_err(|error| drawing(&error.to_string()))?;
        let mut locked = self.drawer.lock().unwrap_or_else(PoisonError::into_inner);
        if locked
            .as_ref()
            .is_none_or(|drawer| !Arc::ptr_eq(drawer.gpu(), &gpu))
        {
            *locked = Some(Drawer::new(gpu, self.library.clone(), self.places.clone()));
        }
        let _turn = self.graphics.draw_turn(false);
        work(locked.as_mut().expect("made above"))
    }

    /// The pictures of photos that it reads, which an export of photos reads too.
    #[must_use]
    pub fn library(&self) -> &Library {
        &self.library
    }

    /// Read the picture of photo `photo` of `project`, where it is not kept, before anything is
    /// drawn of it: so that a photo or a file that is not there is refused as such, whether or
    /// not there is a card.
    ///
    /// # Errors
    /// There is no such photo (`-32602`), or its picture cannot be read (`-32002`).
    pub fn read(&self, project: &columbina_model::Project, photo: &str) -> Result<(), Fault> {
        let (found, media) = draw::photo_of(project, photo)?;
        let raw = found.current().and_then(|look| look.raw.as_ref());
        self.library
            .picture(&still::Wanted::any(media, raw))
            .map(|_| ())
    }
}
