//! A photo drawn on the card: an area of it, at a size, graded and framed
//! ([`Drawer::draw`]), and read back in floats, as an export reads the photo an area at a time
//! ([`Drawer::draw_area`], `super::export`); and its thumbnail ([`Drawer::thumbnail`]).
//!
//! # How
//!
//! A photo is drawn as a frame of a timeline is, by the compositor: a scene of one layer, the
//! photo's picture, on a canvas of the area drawn. Its colours go through its input transform
//! ([`crate::managed::photo_input`]), the grade of its current version, as a clip's grade at its
//! first frame (a photo has no frames, and its grade no keys), and the output transform of the
//! project's colour management, so that the whole Color page grades photos as it grades clips.
//! Its frame is the transform of the layer ([`super::geometry::place`]): the turns and flips of
//! its media and its frame are those of the picture as the compositor turns a picture, and its
//! straightening and crop where the layer is put and how much larger it is made.
//!
//! The picture of the layer is the part of a level of the pyramid of the photo's picture
//! ([`super::still`]) that the area needs, and as many pixels about it as the neighbourhoods of
//! its colour reach (a blur, Midtone Detail): the compositor draws it as a part of the whole
//! ([`clavilux_compose::Part`]), its windows placed on the whole and its neighbourhoods reaching
//! as far, so that an area of a photo drawn alone is that area of the photo drawn whole, and an
//! export is not held to the size of the textures of the card.
//!
//! # Layers and effects
//!
//! A version with layers (photo plan P11, spec §6) is drawn through its stack
//! ([`super::stack`]): the picture of the layer is zone L, the background and the layers below
//! the grade layer put together on the processor over the part drawn and as far about it as the
//! layers read, stretched by the legs of a reshape layer (the frame frames the grown picture);
//! the pixel layers above the grade layer are layers of the scene of their own after it,
//! ungraded. The grade is not done where the grade layer is hidden. The effects of a version
//! (§6.6) are operations of the layer's grade: its detail before the grade, its finish after it.
//! A version of no layers, or of the grade layer alone and shown, and no effects, is drawn as it
//! was before layers were known, to the bit. A pending look of a tool ([`super::pending`]) is
//! drawn in place of the version's look, its tint over the picture last.

use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use clavilux_compose::grade::{Look as NodeLook, Show};
use clavilux_compose::photo_effects::{self, Detail, Finish, FinishGeometry, VignetteParams};
use clavilux_compose::scopes::{Signal, REC2020_LUMA};
use clavilux_compose::{
    ColorOp, Composite, Compositor, Crop, Filter, Gpu, LayerColor, Scene, SceneLayer, Source,
    Stage, Target, YuvCoding,
};
use clavilux_media::lens::Correction;
use clavilux_media::NativePicture;
use clavilux_model::photo_effects::{Effects, VignetteStyle};
use clavilux_model::{Gamma, Look, Media, Photo, Project};
use clavilux_pixels::Store;
use serde::Serialize;
use serde_json::{json, Value};

use super::geometry::{self, Area, Dihedral, Framing};
use super::pending::{self, Pending};
use super::stack::{self, StackCache};
use super::still::{Library, Stamp, Still, Wanted};
use super::Colouring;
use crate::grading::LutPlaces;
use crate::probe::drawing;
use crate::rpc::Fault;

/// How many thumbnails are kept drawn, the last asked for.
const THUMBNAILS_KEPT: usize = 512;

/// The most pixels on a side of a thumbnail of a photo.
pub const MOST_THUMBNAIL: u32 = 512;

/// How sharp a photo is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    /// From the level of its pyramid with as many pixels as are drawn, or up to twice as many.
    #[default]
    Sharp,
    /// From the level after it: quicker, while a setting is dragged, and soft.
    Draft,
}

/// What the colours of a photo drawn are, after its grade.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Output {
    /// Through the output transform of the project's colour management: as a view shows it.
    #[default]
    Shown,
    /// In the space of its grades, as a node of the grade sees them: no output transform.
    Graded,
    /// Back in the space that photos are decoded into, linear BT.2020, nothing clipped: for an
    /// export that writes them in a space of its own.
    Working,
}

/// What is shown of a photo's grade.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Showing {
    /// The grade.
    #[default]
    Graded,
    /// No grade (Bypass Color), its colour management kept.
    Bypass,
    /// What a Highlight mode shows of a node of the grade (`crate::highlight`): with Highlight
    /// BW, the key, without the output transform.
    Look(NodeLook),
}

/// What is drawn of a photo.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// The photo, by its id.
    pub photo: String,
    /// How many pixels of what is drawn make a pixel of the photo.
    pub scale: f64,
    /// The area of the photo made `scale` times as large ([`geometry::grid`]) that is drawn;
    /// the whole of it where none.
    pub area: Option<Area>,
    pub quality: Quality,
    pub output: Output,
    pub showing: Showing,
    /// What a tool shows of the photo before it commits (§6.8): drawn in place of the look of its
    /// version where it is of the photo and the version drawn; none, the version as it is.
    pub pending: Option<Arc<Pending>>,
    /// A display-only tint supplied by the bound tool, independent of any pending edit.
    pub tint: Option<super::pending::Tint>,
}

impl Request {
    /// The whole of photo `photo`, `scale` times as large, sharp, as it is shown.
    #[must_use]
    pub fn whole(photo: &str, scale: f64) -> Request {
        Request {
            photo: photo.to_owned(),
            scale,
            area: None,
            quality: Quality::Sharp,
            output: Output::Shown,
            showing: Showing::Graded,
            pending: None,
            tint: None,
        }
    }
}

/// An area of a photo drawn.
pub struct Drawn {
    pub gpu: Arc<Gpu>,
    /// The picture: R, G, B and alpha of half floats, of the size of the area.
    pub target: Arc<Target>,
    /// The area of the grid that it is.
    pub area: Area,
    /// The size of the grid: the photo made `scale` times as large.
    pub grid: (u32, u32),
    /// What it is measured by, as the scopes measure the monitor.
    pub signal: Signal,
    /// Whether a tile, a set or an analysis of the layers of the version could not be read, and
    /// was drawn as its fill (§6.4 item 7).
    pub missing_pixels: bool,
}

/// A tile of a photo drawn whole ([`Drawer::draw_tiled`]): where it is, and its pixels, R, G, B
/// and alpha in floats, row after row.
#[cfg(test)]
pub struct Tile {
    pub area: Area,
    pub rgba: Vec<f32>,
}

/// What a thumbnail is kept by: all that changes its pixels. The media drawn is in the look
/// (or is the photo's own) and its file in the stamp; how its media is turned
/// (`set_media`, `media.refresh`) is not in either.
#[derive(Clone, Debug, PartialEq)]
struct Thumbnailed {
    photo: String,
    look: clavilux_model::Look,
    stamp: Stamp,
    upright: Dihedral,
    colour: crate::managed::Key,
    size: (Option<u32>, u32),
}

#[derive(PartialEq)]
pub(super) struct WandKey {
    view: Thumbnailed,
    all_layers: bool,
    layer: Option<String>,
}

/// What draws photos on a card: a compositor, the colour of photos and the pictures of the
/// library.
pub struct Drawer {
    gpu: Arc<Gpu>,
    compositor: Compositor,
    colouring: Colouring,
    library: Library,
    thumbnails: Vec<(Thumbnailed, Value)>,
    pub(super) wand: Option<(WandKey, Arc<clavilux_pixels::Plane<[u8; 4]>>)>,
    pub(super) faces: Vec<stack::beauty::CachedChange>,
    /// The pipeline of lens corrections, made the first time that a photo has them.
    lens: Option<clavilux_compose::lens::LensPass>,
    /// The pixel store of the project whose photos it draws, which the layers of their versions
    /// read (its library's, or [`Drawer::set_pixels`]): until it is given one, an empty store of
    /// its own, of which every layer is missing.
    pixels: Arc<Store>,
    /// What the stacks of the versions drawn keep between draws.
    stack: StackCache,
    /// The reshape last prepared by drawing or by binding/starting a tool stroke.
    pub(crate) reshape: Option<stack::reshape::Ready>,
    /// How many areas it has drawn, for the tests.
    #[cfg(test)]
    pub(crate) drawn: u64,
    /// Substitute the old or independently chosen detail program in Drawer regression tests.
    #[cfg(test)]
    pub(super) detail_reference: Option<fn(&Detail) -> Vec<ColorOp>>,
}

/// The refusal of params that name what is not there.
fn missing(what: &str, id: &str, message: String) -> Fault {
    let mut data = serde_json::Map::new();
    data.insert("reason".into(), json!("missing"));
    data.insert(what.into(), json!(id));
    Fault::params(message).with_data(Value::Object(data))
}

/// The photo `id` of `project`, and the media whose picture it is drawn from: that of its
/// current version where the version starts from a still of its own (Apple's render of an
/// edit, the JPEG of a pair of RAW and JPEG), else the photo's own.
///
/// # Errors
/// There is no such photo (`missing`), or its media is not there (which a project refuses).
pub fn photo_of<'p>(project: &'p Project, id: &str) -> Result<(&'p Photo, &'p Media), Fault> {
    let photo = project
        .photos
        .iter()
        .find(|photo| photo.id == id)
        .ok_or_else(|| {
            missing(
                "photo",
                id,
                format!("there is no photo {id} in the project"),
            )
        })?;
    let drawn = photo
        .current()
        .and_then(|look| look.media.as_deref())
        .unwrap_or(&photo.media);
    let media = project
        .media
        .iter()
        .find(|media| media.id == drawn)
        .ok_or_else(|| {
            missing(
                "media",
                drawn,
                format!("the media {drawn} of photo {id} is not there"),
            )
        })?;
    Ok((&**photo, &**media))
}

/// How the picture of `media` is put upright: as the facts of its media say (as a still of it on
/// a timeline is).
#[must_use]
pub fn upright_of(media: &Media) -> Dihedral {
    media
        .facts
        .video
        .as_ref()
        .map_or(Dihedral::IDENTITY, |video| {
            Dihedral::turned(video.rotation, video.mirror)
        })
}

/// How the picture of `still`, of `media`, is framed by the frame of `look`: put upright as the
/// facts of its media say (as a still of it on a timeline is), grown by the legs of its reshape
/// layer ([`stack::canvas_size`]), then as the frame says.
#[must_use]
pub fn framing_of(media: &Media, still: &Still, look: &Look) -> Framing {
    let upright = upright_of(media);
    Framing::new(
        stack::canvas_size(still.size(), upright, look),
        upright,
        &look.frame,
    )
}

/// The detail and the finish of `effects` as compose takes them (§6.6): the radius of sharpening
/// in pixels of the reference frame, `units` pixels of the picture at its own size making one
/// (`Framing::units(0)`).
#[allow(
    clippy::cast_possible_truncation,
    reason = "settings of 0 to 1.5 and radii of a few pixels, as the card takes them"
)]
fn effects_of(effects: &Effects, units: f32) -> (Detail, Finish) {
    let f = |value: f64| value as f32;
    let reference = |pixels: f64| {
        let made = pixels / f64::from(units);
        if units > 0.0 && made.is_finite() {
            made as f32
        } else {
            0.0
        }
    };
    let detail = Detail {
        sharpen: effects.sharpen.as_ref().map(|sharpen| {
            [
                f(sharpen.amount),
                reference(sharpen.radius),
                f(sharpen.detail),
                f(sharpen.masking),
            ]
        }),
        noise: effects.noise.as_ref().map(|noise| {
            [
                f(noise.luminance),
                f(noise.luminance_detail),
                f(noise.luminance_contrast),
                f(noise.color),
                f(noise.color_detail),
                f(noise.color_smoothness),
            ]
        }),
    };
    let finish = Finish {
        vignette: effects.vignette.as_ref().map(|vignette| VignetteParams {
            style: match vignette.style {
                VignetteStyle::HighlightPriority => 0,
                VignetteStyle::ColorPriority => 1,
                VignetteStyle::PaintOverlay => 2,
            },
            amount: f(vignette.amount),
            midpoint: f(vignette.midpoint),
            roundness: f(vignette.roundness),
            feather: f(vignette.feather),
            highlights: f(vignette.highlights),
        }),
        grain: effects
            .grain
            .as_ref()
            .map(|grain| [f(grain.amount), f(grain.size), f(grain.roughness)]),
    };
    (detail, finish)
}

/// Where the crop of the photo of `framing` is, drawn `scale` times as large, for the finish of
/// its effects: the affine from the upright picture of the whole (0 to 1, as the windows of a
/// grade read it) to the crop's centred coordinates (−1 to 1 from its left and top to its right
/// and bottom), from where the frame puts three corners of the upright picture on the photo.
#[allow(
    clippy::cast_possible_truncation,
    reason = "an affine and the size of a photo, as the card takes them"
)]
fn finish_geometry(framing: &Framing, scale: f64) -> FinishGeometry {
    let (width, height) = framing.upright_size();
    let corner = |point: (f64, f64)| {
        let stored = framing.upright.inverse().apply(point, (width, height));
        framing.output_of_shown(framing.shown_of_stored(stored))
    };
    let origin = corner((0.0, 0.0));
    let across = corner((width, 0.0));
    let down = corner((0.0, height));
    let (wide, high) = (
        f64::from(framing.output.0.max(1)),
        f64::from(framing.output.1.max(1)),
    );
    let affine = [
        2.0 * (across.0 - origin.0) / wide,
        2.0 * (across.1 - origin.1) / high,
        2.0 * (down.0 - origin.0) / wide,
        2.0 * (down.1 - origin.1) / high,
        2.0 * origin.0 / wide - 1.0,
        2.0 * origin.1 / high - 1.0,
    ];
    FinishGeometry {
        upright_to_crop: affine.map(|value| value as f32),
        output: [wide as f32, high as f32],
        scale: scale as f32,
    }
}

/// `ops`, the operations of a grade, with the effects of `look` about them where it has any and
/// its grade is shown: its detail before them, its finish after them (§6.6).
fn with_effects(
    look: &Look,
    showing: &Showing,
    framing: &Framing,
    scale: f64,
    ops: Vec<ColorOp>,
    make_detail: impl FnOnce(&Detail) -> Vec<ColorOp>,
) -> Vec<ColorOp> {
    let Some(effects) = look.effects.as_ref().filter(|effects| !effects.is_empty()) else {
        return ops;
    };
    if !matches!(showing, Showing::Graded) {
        return ops;
    }
    let (detail, finish) = effects_of(effects, framing.units(0));
    let mut all = make_detail(&detail);
    all.extend(ops);
    all.extend(photo_effects::finish_ops(
        &finish,
        &finish_geometry(framing, scale),
    ));
    all
}

/// How many pixels of the picture of a layer the neighbourhoods of `stages` reach, at `units`
/// of its pixels to a pixel of the reference frame, all of them one after another, twice over
/// (for the textures that a wide filter is taken at fewer points of), and 4 more for the points
/// each pixel is made of.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a count of pixels, held to 65536"
)]
pub fn pad_of(stages: &[&Stage], units: f32) -> u32 {
    let reach: f32 = stages
        .iter()
        .flat_map(|stage| &stage.ops)
        .flat_map(|op| &op.neighbourhoods)
        .map(|neighbourhood| {
            let reach = match neighbourhood.filter {
                Filter::Gaussian { sigma } => 3.0 * sigma[0].max(sigma[1]),
                Filter::Box { radius } => radius[0].max(radius[1]),
                Filter::Whole => return 65536.0,
            };
            (reach.max(0.0) * units).min(65536.0)
        })
        .filter(|reach| reach.is_finite())
        .sum();
    (4.0 + 2.0 * reach).ceil().clamp(4.0, 65536.0) as u32
}

impl Drawer {
    /// What draws photos on `gpu`, their pictures read through `library`, their LUTs from
    /// `places`, and the layers of their versions from the pixel store that `library` was given
    /// (`Library::use_pixels`), else from an empty store of its own.
    #[must_use]
    pub fn new(gpu: Arc<Gpu>, library: Library, places: LutPlaces) -> Drawer {
        let pixels = library
            .pixels()
            .unwrap_or_else(|| Arc::new(Store::in_memory()));
        Drawer {
            compositor: Compositor::new(Arc::clone(&gpu)),
            gpu,
            colouring: Colouring::new(places),
            library,
            thumbnails: Vec::new(),
            wand: None,
            faces: Vec::new(),
            lens: None,
            pixels,
            stack: StackCache::default(),
            reshape: None,
            #[cfg(test)]
            drawn: 0,
            #[cfg(test)]
            detail_reference: None,
        }
    }

    /// Read the layers of the versions that it draws from `pixels`, the pixel store of their
    /// project.
    pub fn set_pixels(&mut self, pixels: Arc<Store>) {
        if !Arc::ptr_eq(&self.pixels, &pixels) {
            self.pixels = pixels;
            self.wand = None;
            self.faces.clear();
            self.stack = StackCache::default();
            self.reshape = None;
        }
    }

    pub(super) fn wand_key(
        &mut self,
        project: &Project,
        photo: &str,
        grid: (u32, u32),
        all_layers: bool,
        layer: Option<&str>,
    ) -> Result<WandKey, Fault> {
        let (found, media) = photo_of(project, photo)?;
        let mut look = current(found)?.clone();
        look.selection = None;
        let picture = self
            .library
            .picture(&Wanted::any(media, look.raw.as_ref()))?;
        self.colouring.update(&self.gpu, project)?;
        Ok(WandKey {
            view: Thumbnailed {
                photo: photo.to_owned(),
                look,
                stamp: picture.stamp,
                upright: upright_of(media),
                colour: self.colouring.key().cloned().expect("made by update"),
                size: (Some(grid.0), grid.1),
            },
            all_layers,
            layer: layer.map(str::to_owned),
        })
    }

    /// The card that it draws on.
    #[must_use]
    pub fn gpu(&self) -> &Arc<Gpu> {
        &self.gpu
    }

    /// The colour of photos as it was made last.
    #[must_use]
    pub fn colouring(&self) -> &Colouring {
        &self.colouring
    }

    /// The detail program in the photo's current working colour space, rebuilt on every draw.
    fn detail_ops(&self, detail: &Detail) -> Vec<ColorOp> {
        #[cfg(test)]
        if let Some(reference) = self.detail_reference {
            return reference(detail);
        }
        photo_effects::detail_ops_with_luma(detail, self.colouring.luma())
    }

    /// The colour of photos, to be made ready (for the grades of adjustment layers).
    pub fn colouring_mut(&mut self) -> &mut Colouring {
        &mut self.colouring
    }

    /// The compositor that it draws with.
    pub fn compositor(&mut self) -> &mut Compositor {
        &mut self.compositor
    }

    /// The pictures that it reads photos through.
    #[must_use]
    pub fn library(&self) -> &Library {
        &self.library
    }

    /// What the stacks of the versions drawn keep, taken while a stack is put together.
    pub(crate) fn take_stack(&mut self) -> StackCache {
        std::mem::take(&mut self.stack)
    }

    /// What [`Drawer::take_stack`] took, given back.
    pub(crate) fn put_stack(&mut self, stack: StackCache) {
        self.stack = stack;
    }

    /// The pixels from (x0, y0) to (x1, y1) of level `level` of `still` (`source`, held within
    /// it), corrected by the lens correction of the version where there is one (on the card,
    /// else on the processor), mirrored left to right before it is turned where `mirrored` is:
    /// the picture of the layer of a photo, or the background of its stack.
    pub fn picture_part(
        &mut self,
        still: &Still,
        level: u32,
        source: [u32; 4],
        mirrored: bool,
        correction: Option<&Correction>,
    ) -> NativePicture {
        match correction {
            Some(correction) => {
                let pass = self
                    .lens
                    .get_or_insert_with(|| clavilux_compose::lens::LensPass::new(&self.gpu));
                super::lens::corrected_on_card(
                    &self.gpu, pass, still, level, source, mirrored, correction,
                )
                .unwrap_or_else(|_| {
                    super::lens::corrected_part(still, level, source, mirrored, correction)
                })
            }
            None => still.part(level, source, mirrored),
        }
    }

    /// The size of photo `photo` of `project`, as its picture is now: the size that an export
    /// of it at its own size is, of its grown picture where the legs of its reshape layer grow
    /// it. This reads its picture where it is not kept.
    ///
    /// # Errors
    /// There is no such photo, or its picture cannot be read.
    pub fn output_size(&self, project: &Project, photo: &str) -> Result<(u32, u32), Fault> {
        let (photo, media) = photo_of(project, photo)?;
        let look = current(photo)?;
        let picture = self
            .library
            .picture(&Wanted::any(media, look.raw.as_ref()))?;
        Ok(framing_of(media, &picture.still, look).output)
    }

    /// Ask the preview worker for a full-size negative before taking a GPU turn.
    pub(super) fn full_ready(
        &self,
        preview: &mut super::still::FullPreview,
        project: &Project,
        photo: &str,
        pending: Option<&Pending>,
        scale: f64,
    ) -> Result<bool, Fault> {
        if geometry::level(scale, false, u32::MAX) != 0 {
            return Ok(true);
        }
        let (photo, media) = photo_of(project, photo)?;
        let look = match pending::of(pending, &photo.id, photo.version) {
            Some(pending) => &pending.look,
            None => current(photo)?,
        };
        preview.ready(&self.library, media, look.raw.as_ref())
    }

    /// Draw what `request` asks of a photo of `project`. This blocks while its picture is read,
    /// where it is not kept, and while the card draws.
    ///
    /// # Errors
    /// There is no such photo (`-32602`, `missing`), the area is not of the photo (`area`), or
    /// it is larger than the card draws at once (`size`: draw it in tiles); its picture cannot
    /// be read (`-32002`); or the card cannot draw it (`-32004`, `draw`).
    #[allow(
        clippy::too_many_lines,
        reason = "the photo found, its framing, its colour, then the scene drawn, in order"
    )]
    pub fn draw(&mut self, project: &Project, request: &Request) -> Result<Drawn, Fault> {
        let (photo, media) = photo_of(project, &request.photo)?;
        let pending = pending::of(request.pending.as_deref(), &photo.id, photo.version);
        let look = match pending {
            Some(pending) => &pending.look,
            None => current(photo)?,
        };
        let draft = request.quality == Quality::Draft;
        // Of camera raw, developed as large as the level drawn needs, with the settings of the
        // version; a draft of other settings comes with the matrix that corrects it.
        let picture = self.library.picture(&Wanted {
            media,
            raw: look.raw.as_ref(),
            level: geometry::level(request.scale, draft, u32::MAX),
            draft,
        })?;
        let still = picture.still;
        let upright = upright_of(media);
        let framing = framing_of(media, &still, look);
        if !request.scale.is_finite() || request.scale <= 0.0 {
            return Err(Fault::params(format!(
                "a photo is drawn at a size more than 0, not {}",
                request.scale
            ))
            .with_data(json!({"reason": "scale"})));
        }
        let grid = geometry::grid(framing.output, request.scale);
        let area = request
            .area
            .unwrap_or(Area::whole(grid))
            .within(grid)
            .ok_or_else(|| {
                Fault::params(format!(
                    "the requested area extends outside the photo drawn at {}×{}",
                    grid.0, grid.1
                ))
                .with_data(json!({"reason": "area"}))
            })?;
        let most = self.gpu.device().limits().max_texture_dimension_2d;
        if area.width > most || area.height > most {
            return Err(Fault::params(format!(
                "an area of {}×{} is more than the {most}×{most} that the card draws at once: \
                 draw it in tiles",
                area.width, area.height
            ))
            .with_data(json!({"reason": "size"})));
        }
        self.colouring.update(&self.gpu, project)?;
        let stacked = stack::stacked(look);
        // The grade layer hidden: no grade.
        let prepared = match &request.showing {
            Showing::Bypass => None,
            _ if !stack::graded(look) => None,
            _ => self.colouring.grade(&photo.id, &look.grade),
        };
        // A photo has no frames: its grade is read at its first.
        let ops: Vec<ColorOp> = match (&request.showing, &prepared) {
            (Showing::Look(node), Some(prepared)) => prepared
                .ops_showing(0.0, node)
                .unwrap_or_else(|| prepared.ops_at(0.0).collect()),
            (_, Some(prepared)) => prepared.ops_at(0.0).collect(),
            (_, None) => Vec::new(),
        };
        let grade = Stage {
            ops: with_effects(
                look,
                &request.showing,
                &framing,
                request.scale,
                ops,
                |detail| self.detail_ops(detail),
            ),
        };
        let input = Stage {
            ops: self.colouring.input().to_vec(),
        };
        let level = geometry::level(request.scale, draft, still.coarsest()).max(still.finest());
        let of = still.level(level);
        // Of a picture grown by the legs, the grown picture at the level.
        let level_size = if framing.stored == still.size() {
            (of.width, of.height)
        } else {
            stack::level_size(framing.stored, level)
        };
        let pad = pad_of(&[&input, &grade], framing.units(level));
        let placed = geometry::place(&framing, request.scale, area, level, level_size, pad);
        let mut scene = Scene {
            width: area.width,
            height: area.height,
            ..Scene::default()
        };
        let corrected = super::lens::correction(media, &still, look);
        let legs = if stacked {
            stack::legs(look, still.size(), upright)
        } else {
            None
        };
        let mut missing_pixels = false;
        let mut above = Vec::new();
        if let Some(placed) = &placed {
            let part = if stacked {
                let shape = stack::Shape {
                    picture: still.size(),
                    upright,
                };
                let zone = stack::Zone::of(
                    look,
                    shape,
                    placed.source,
                    placed.mirror,
                    legs.clone(),
                    level,
                    framing.units(level),
                );
                let background =
                    self.picture_part(&still, level, zone.read(), false, corrected.as_ref());
                let pixels = Arc::clone(&self.pixels);
                let mut parts = stack::StackParts {
                    store: &pixels,
                    drawer: &mut *self,
                    project,
                    photo: &photo.id,
                    look,
                };
                let made = stack::compose(&mut parts, stack::plane_of(&background), &zone, level)?;
                missing_pixels = made.missing;
                above = made.above;
                made.picture
            } else {
                self.picture_part(
                    &still,
                    level,
                    placed.source,
                    placed.mirror,
                    corrected.as_ref(),
                )
            };
            let part = Arc::new(part);
            scene.layers.push(SceneLayer {
                color: LayerColor {
                    coding: YuvCoding::of_native(&part),
                    grade,
                    ..LayerColor::default()
                },
                source: Source::Picture(part, placed.rotation),
                transform: placed.transform,
                opacity: 1.0,
                crop: Crop::NONE,
                composite: Composite::Normal,
            });
        }
        let colour = Arc::clone(self.colouring.colour());
        colour.apply_photo(&mut scene, &media.id, self.colouring.input());
        // What the layers above the grade layer are coloured by: the photo's layer's input, as
        // `apply_photo` makes it, before a draft's matrix of camera raw. A node of the grade
        // shown (a Highlight mode) is shown alone, with nothing over it.
        let photo_input = if above.is_empty() || matches!(request.showing, Showing::Look(_)) {
            None
        } else {
            scene.layers.first().map(|layer| layer.color.input.clone())
        };
        if let Some(correction) = &picture.correction {
            // In the working space of photos, before anything else.
            for layer in &mut scene.layers {
                layer
                    .color
                    .input
                    .ops
                    .insert(0, clavilux_compose::tone::matrix_op(correction));
            }
        }
        if let (Some(placed), Some(input)) = (&placed, &photo_input) {
            for layer in above {
                scene.layers.push(stack::layer_of(layer, placed, input));
            }
        }
        scene.luma = self.colouring.luma();
        let bw = matches!(&request.showing, Showing::Look(node) if node.show == Show::Matte);
        let signal = colour.output().signal;
        // The key of Highlight BW, and a node of the grade, are seen in the space of the grade.
        let signal = if bw || request.output == Output::Graded {
            scene.output = Stage::default();
            Signal {
                luma: self.colouring.luma(),
                ..signal
            }
        } else if request.output == Output::Working {
            scene.output = Stage {
                ops: self.colouring.working().to_vec(),
            };
            Signal {
                luma: REC2020_LUMA,
                transfer: Gamma::Linear,
            }
        } else {
            signal
        };
        // The tint of a pending look, over everything, as it is shown.
        if let Some(tint) = request
            .tint
            .as_ref()
            .or_else(|| pending.and_then(|pending| pending.tint.as_ref()))
        {
            let canvas = pending::Canvas {
                framing: &framing,
                legs: legs.as_deref(),
                scale: request.scale,
                area,
            };
            if let Some(op) = pending::tint_op(&self.gpu, &self.pixels, tint, &canvas) {
                scene.output.ops.push(op);
            }
        }
        let target = Target::preview(&self.gpu, area.width, area.height)
            .map_err(|error| drawing(&error.to_string()))?;
        self.compositor.set_part(placed.map(|placed| placed.part));
        let rendered = self.compositor.render(&scene, &target);
        self.compositor.set_part(None);
        rendered.map_err(|error| drawing(&error.to_string()))?;
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        Ok(Drawn {
            gpu: Arc::clone(&self.gpu),
            target: Arc::new(target),
            area,
            grid,
            signal,
            missing_pixels,
        })
    }

    /// Draw `area` of photo `photo` of `project` made `scale` times as large, its colours as
    /// `output` says, and read it back: R, G, B and alpha in floats, row after row, of the size
    /// of the area. What an export draws a photo with, an area at a time: the size of what it
    /// draws is not held to what the card takes at once.
    ///
    /// # Errors
    /// As [`Drawer::draw`]; or what was drawn cannot be read back (`-32004`, `draw`).
    pub fn draw_area(
        &mut self,
        project: &Project,
        photo: &str,
        scale: f64,
        output: Output,
        area: Area,
    ) -> Result<Vec<f32>, Fault> {
        let drawn = self.draw(
            project,
            &Request {
                area: Some(area),
                output,
                ..Request::whole(photo, scale)
            },
        )?;
        drawn
            .target
            .read_floats()
            .map_err(|error| drawing(&error.to_string()))
    }

    /// Draw the whole of photo `photo` of `project`, `scale` times as large, in tiles of `tile`
    /// pixels (at most the card's largest texture), handing each to `each` as it is drawn, row
    /// after row from the top left; its colours as `output` says. Gives the size of what was
    /// drawn. What holds the areas that an export draws to the photo drawn whole.
    ///
    /// # Errors
    /// As [`Drawer::draw`]; or `each` refused a tile, and no more are drawn.
    #[cfg(test)]
    pub fn draw_tiled(
        &mut self,
        project: &Project,
        photo: &str,
        scale: f64,
        output: Output,
        tile: u32,
        mut each: impl FnMut(&Tile) -> Result<(), Fault>,
    ) -> Result<(u32, u32), Fault> {
        let size = geometry::grid(self.output_size(project, photo)?, scale);
        let most = self.gpu.device().limits().max_texture_dimension_2d;
        for area in geometry::tiles(size, tile.clamp(1, most)) {
            let rgba = self.draw_area(project, photo, scale, output, area)?;
            each(&Tile { area, rgba })?;
        }
        Ok(size)
    }

    /// The thumbnail of photo `photo` of `project`: the photo graded and framed, as a view
    /// shows it, `height` pixels high, or within `width` × `height` where a width is given;
    /// `{"photo", "version", "width", "height", "png"}`, the PNG of R'G'B'A of 8 bits, opaque.
    /// It is drawn at twice its size (at most the photo's own) and made its size by the mean of
    /// the pixels, as the thumbnails of the Color page are; and kept, by all that makes its
    /// pixels (the photo's current version, its file, the project's colour management, the
    /// size), so that asking again draws nothing.
    ///
    /// # Errors
    /// As [`Drawer::draw`].
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "sides of a thumbnail, from 1 to 512"
    )]
    pub fn thumbnail(
        &mut self,
        project: &Project,
        photo: &str,
        width: Option<u32>,
        height: u32,
    ) -> Result<Value, Fault> {
        let (found, media) = photo_of(project, photo)?;
        let look = current(found)?.clone();
        let version = found.version;
        let picture = self
            .library
            .picture(&Wanted::any(media, look.raw.as_ref()))?;
        let (still, stamp) = (picture.still, picture.stamp);
        self.colouring.update(&self.gpu, project)?;
        let key = Thumbnailed {
            photo: photo.to_owned(),
            look: look.clone(),
            stamp,
            upright: upright_of(media),
            colour: self.colouring.key().cloned().expect("made by update"),
            size: (width, height),
        };
        if let Some(at) = self.thumbnails.iter().position(|(kept, _)| *kept == key) {
            let kept = self.thumbnails.remove(at);
            let value = kept.1.clone();
            self.thumbnails.push(kept);
            return Ok(value);
        }
        let output = framing_of(media, &still, &look).output;
        let (ow, oh) = (f64::from(output.0), f64::from(output.1));
        let fits = match width {
            Some(width) => (f64::from(width) / ow).min(f64::from(height) / oh),
            None => f64::from(height) / oh,
        }
        .min(1.0);
        let size = geometry::grid(output, fits);
        let size = (
            size.0.min(width.unwrap_or(u32::MAX)).max(1),
            size.1.min(height).max(1),
        );
        let drawn = self.draw(project, &Request::whole(photo, (2.0 * fits).min(1.0)))?;
        let (drawn_width, drawn_height) = drawn.target.size();
        let floats = drawn
            .target
            .read_floats()
            .map_err(|error| drawing(&error.to_string()))?;
        let rgba = crate::gallery::shrink(drawn_width, drawn_height, size.0, size.1, |at| {
            [floats[at * 4], floats[at * 4 + 1], floats[at * 4 + 2]]
        });
        let png = crate::gallery::encode_rgba(size.0, size.1, &rgba)?;
        let value = json!({
            "photo": photo,
            "version": version,
            "width": size.0,
            "height": size.1,
            "png": STANDARD.encode(png),
        });
        self.thumbnails.push((key, value.clone()));
        if self.thumbnails.len() > THUMBNAILS_KEPT {
            self.thumbnails.remove(0);
        }
        Ok(value)
    }
}

/// The current version of `photo`.
///
/// # Errors
/// Its `version` is not one of its versions (which a project refuses).
fn current(photo: &Photo) -> Result<&clavilux_model::Look, Fault> {
    photo.current().ok_or_else(|| {
        Fault::params(format!(
            "photo {} has no version {}",
            photo.id, photo.version
        ))
        .with_data(json!({"reason": "version"}))
    })
}
