//! The beauty layer drawn (photo spec §13.5, BE3): the items of a beauty layer
//! (`clavilux_model::beauty::Beauty`) done to the composite below it, face by face, in `OKLab`,
//! by the masks that the analysis of the picture gives (`clavilux_model::photo_analysis`).
//!
//! # Faces and spots
//!
//! Each face of the analysis that the layer does not turn off is worked out over the bounds of the
//! points of its mesh grown by [`FACE_REACH`] of its width F, and over its spots, whatever part of
//! the picture is drawn, so that a part drawn alone is that part of the picture drawn whole: the
//! composite below the layer over that rectangle is cut from the plane drawn where the rectangle
//! lies within it, and made again ([`super::composite_until`]) where it does not. A face longer
//! than [`MOST_SIDE`] pixels at the level drawn is worked out at the finest level where it is
//! not, and what it changes is made as large again by bicubic resampling. What each face changes
//! is added to the plane drawn, each face worked out from the picture as it is below the layer, so
//! that the order of the faces changes nothing. A spot that lies on no face is healed on its own.
//!
//! An item's value is the face's own (`FaceBeauty`) where it has one, else the layer's; a face
//! that is off gets nothing, its spots neither; a face narrower than [`LEAST_FACE`] gets no item,
//! only its spots healed.
//!
//! # Masks
//!
//! - The **features**: the outlines of the eyes and the brows, the lips and the nostrils, grown by
//!   0.02 F and feathered by 0.01 F.
//! - The **face skin**: the face skin of the analysis' parts, bilinear between the corners of its
//!   cells and snapped to the lightness by the guided filter, of this face alone (its oval grown and
//!   feathered), without the features. Where it covers less than 60 % of the oval without the
//!   features, the oval without them weighed by the person's own colour of skin, modelled on what
//!   the mask took or on the cheeks (`clavilux_retouch::skin`, §13.5 "Skin coverage").
//! - The **body skin** about the face, which brightening takes too, and the **hair**, which
//!   smoothing leaves.
//! - Each open eye's **sclera**: the light and grey pixels within its outline grown by 0.1 of its
//!   width, snapped to its edges (`clavilux_retouch::tone::sclera`, §13.5 "Sclera by colour"),
//!   without its iris; its **iris**, the circle of 1.05 of its radius within the outline, feathered
//!   by 0.15 of it; its catchlights compressed within the grown outline.
//! - The **mouth**: the inner outline of the lips, where the mouth is open and the lower half of
//!   the face is not covered (a mask, a hand).
//!
//! # Items
//!
//! In this order: the spots healed (`clavilux_retouch::blemish::repair`), smoothing (frequency
//! separation of `Bands::of_face`, its low band the guided filter where F is above 1024 pixels of
//! the picture), brightening the skin, then bright eyes and white teeth held to the cap of the
//! skin as it is brightened (`clavilux_retouch::tone`).
//!
//! A layer of no analysis, of one that cannot be read, or of one whose key is not that of the
//! picture of the version now, draws nothing of its own (§6.4 item 6).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::similar_names,
    clippy::many_single_char_names,
    reason = "pixels and places of a picture, counted in floats and back, far within each type, \
              and named by the letters of their formulas and their axes"
)]

use std::sync::{Arc, Mutex, PoisonError};

use clavilux_model::beauty::{Beauty, Spot};
use clavilux_model::layers::{Hash, Layer, LayerContent};
use clavilux_model::photo_analysis::{mesh, Analysis, Face};
use clavilux_model::Look;
use clavilux_pixels::{raster, read_r8, Digest, Format, Plane, Rect, Store};
use clavilux_retouch::smooth::{self, Bands};
use clavilux_retouch::{blemish, filter, oklab, skin, tone};

use super::StackParts;
use crate::rpc::Fault;

/// The narrowest face (its width F, picture pixels) that the items of the beauty layer are done
/// to (§13.5 item 5).
pub const LEAST_FACE: f64 = 48.0;

/// How far about the bounds of the points of its mesh a face is worked out over, in its widths:
/// as far as its masks and their filters read.
pub(crate) const FACE_REACH: f64 = 0.35;

/// The longest side, in pixels, that a face is worked out over at once.
pub(crate) const MOST_SIDE: u32 = 1536;

/// How far about the bounds of a face's points a spot is taken to be on that face, in its widths.
const SPOT_PLACE: f64 = 0.1;

/// The radius of the guided filter that snaps a mask of the parts to the lightness, in face
/// widths (at least a pixel).
const SNAP: f64 = 0.01;

/// The ε of that guided filter.
const SNAP_EPSILON: f32 = 1e-3;

/// How far the features are grown, and feathered, in face widths.
const FEATURES_GROWN: f64 = 0.02;
const FEATURES_FEATHER: f64 = 0.01;

/// How far a face's oval is grown, and feathered, to tell its own skin from another face's.
const OWN_GROWN: f64 = 0.1;
const OWN_FEATHER: f64 = 0.05;

/// How far about a face's oval its body skin is brightened, and how softly that ends.
const BODY_GROWN: f64 = 0.2;
const BODY_FEATHER: f64 = 0.15;

/// How far an eye's outline is grown for its sclera, in its widths.
const EYE_GROWN: f64 = 0.1;

/// The circle of an iris, in its radii, and its feather.
const IRIS_CIRCLE: f64 = 1.05;
const IRIS_FEATHER: f64 = 0.15;

/// Lids nearer each other than this share of the eye's width close it.
const CLOSED: f64 = 0.12;

/// Lips further apart than this share of the face's height open the mouth (§13.5 item 4).
const OPEN: f64 = 0.02;

/// The least share of the lower half of a face that its face skin must cover, else it is covered
/// (a mask, a hand) and its teeth are left (§13.3).
const LOWER_COVERED: f64 = 0.5;

/// The width of a face (picture pixels) above which smoothing's low band is the guided filter.
const GUIDED_ABOVE: f64 = 1024.0;

/// Bright eyes compress the catchlights wholly from a value of one over this.
const CATCHLIGHTS: f64 = 4.0;

/// Where a cheek is, from the middle of an eye towards the corner of the mouth, how far it is
/// moved out from the nose and its radius, in face widths: the colour of skin of a face whose
/// mask took too little is modelled there.
const CHEEK_ALONG: f64 = 0.55;
const CHEEK_OUT: f64 = 0.06;
const CHEEK_RADIUS: f64 = 0.09;

/// The nostrils: an ellipse from the tip of the nose towards the top of the upper lip, at this
/// share of the way, as high as this share of the way each side, and as wide as this share of
/// the face each side.
const NOSTRILS_ALONG: f64 = 0.45;
const NOSTRILS_HIGH: f64 = 0.45;
const NOSTRILS_WIDE: f64 = 0.11;

/// The points of the mesh of a face.
const POINTS: usize = 478;

/// The top of the outer edge of the upper lip (point 0 of the mesh).
const UPPER_LIP_TOP: usize = 0;

/// The lower half of a face, from the tip of the nose round the jaw below it: where a mask or a
/// hand covers the face skin.
const LOWER_FACE: [usize; 18] = [
    1, 132, 58, 172, 136, 150, 149, 176, 148, 152, 377, 400, 378, 379, 365, 397, 288, 361,
];

/// How many analyses are kept parsed.
const ANALYSES_KEPT: usize = 8;

/// The analyses read last, by their hashes: an analysis is parsed once, not at every draw.
static ANALYSES: Mutex<Vec<(Hash, Arc<Analysis>)>> = Mutex::new(Vec::new());

/// Do beauty layer `layer` to `c`, the composite below it over `rect` (picture pixels at
/// `level`); whether it changed anything. A layer of no analysis, of one that cannot be read, or
/// of one of another picture than the version's now changes nothing. `missing` is set where the
/// composite below it is made again and something of the layers below cannot be read.
///
/// # Errors
/// The composite below the layer about a face that `rect` does not hold whole cannot be made.
pub fn apply(
    parts: &mut StackParts<'_>,
    layer: &Beauty,
    c: &mut Plane<[f32; 4]>,
    rect: Rect,
    level: u32,
    missing: &mut bool,
    lower: Option<&Layer>,
) -> Result<bool, Fault> {
    let Some(analysis) = layer
        .analysis
        .as_ref()
        .and_then(|hash| analysis_of(parts.store, hash))
    else {
        return Ok(false);
    };
    let key = crate::photo::store::analysis_key(parts.project, parts.photo);
    let until = beauty_index(parts.look);
    let store = parts.store;
    let of = Analysed {
        store,
        analysis: &analysis,
        key: key.as_deref(),
    };
    let mut cache = std::mem::take(&mut parts.drawer.faces);
    let mut below = |wanted: Rect, at: u32| {
        if let Some(lower) = lower {
            let (width, height) = wanted
                .size()
                .ok_or_else(|| Fault::params("empty face region"))?;
            let base = Plane::new(width, height, [0.0; 4]);
            return super::apply_complete(parts, base, &[lower], wanted, at);
        }
        super::composited(&mut *parts, until, wanted, at).map(|(made, lost)| {
            *missing |= lost.is_some();
            made
        })
    };
    let result = cached_beautify(&of, layer, c, rect, level, &mut below, &mut cache);
    parts.drawer.faces = cache;
    result
}

/// Reuse a correction only for identical lower pixels, analysis and face settings.
pub(crate) struct CachedChange {
    layer: Beauty,
    unit: usize,
    level: u32,
    bounds: Rect,
    source: Plane<[f32; 4]>,
    change: Arc<Plane<[f32; 4]>>,
}

/// What a beauty layer is drawn from: the store that the masks of the analysis are read from,
/// the analysis, and the key of the picture of the version as it is now (none where it has none).
pub(crate) struct Analysed<'a> {
    pub store: &'a Store,
    pub analysis: &'a Analysis,
    pub key: Option<&'a str>,
}

/// Do beauty layer `layer` to `c`, the composite below it over `rect` (picture pixels at
/// `level`), as [`apply`] does: `below` makes the composite below the layer over a rectangle of a
/// level where a face reaches past `rect`. Whether it changed anything; nothing where the
/// analysis is not of the key given.
///
/// # Errors
/// `below` failed.
#[cfg(test)]
fn beautify(
    of: &Analysed<'_>,
    layer: &Beauty,
    c: &mut Plane<[f32; 4]>,
    rect: Rect,
    level: u32,
    below: &mut dyn FnMut(Rect, u32) -> Result<Plane<[f32; 4]>, Fault>,
) -> Result<bool, Fault> {
    cached_beautify(of, layer, c, rect, level, below, &mut Vec::new())
}

fn cached_beautify(
    of: &Analysed<'_>,
    layer: &Beauty,
    c: &mut Plane<[f32; 4]>,
    rect: Rect,
    level: u32,
    below: &mut dyn FnMut(Rect, u32) -> Result<Plane<[f32; 4]>, Fault>,
    cache: &mut Vec<CachedChange>,
) -> Result<bool, Fault> {
    if of.key != Some(of.analysis.key.as_str()) || rect.size() != Some((c.width, c.height)) {
        return Ok(false);
    }
    let picture = picture_of(of.analysis);
    let units = units(of.analysis, layer);
    if units.is_empty() {
        return Ok(false);
    }
    let original = c.clone();
    let mut changed = false;
    for (index, unit) in units.iter().enumerate() {
        let Some(span) = Span::of(unit.bounds, level, picture) else {
            continue;
        };
        if span.fine.intersection(rect).is_empty() {
            continue;
        }
        let source = if span.coarser == 0 && holds(rect, span.fine) {
            crop(&original, rect, span.fine)
        } else {
            below(span.coarse, span.level)?
        };
        if span.coarse.size() != Some((source.width, source.height)) {
            continue;
        }
        let placing = Placing {
            origin: (span.coarse.x0, span.coarse.y0),
            level: span.level,
        };
        let change = if let Some(saved) = cache.iter().find(|entry| {
            entry.level == span.level
                && entry.bounds == span.coarse
                && entry.unit == index
                && entry.layer == *layer
                && entry.source.data == source.data
        }) {
            Arc::clone(&saved.change)
        } else {
            let Some(result) = unit.done(of.store, of.analysis, &source, placing) else {
                continue;
            };
            let change = Arc::new(difference(&source, &result));
            if layer.analysis.is_some() {
                while !cache.is_empty()
                    && (cache.len() >= 12
                        || cache
                            .iter()
                            .map(|entry| entry.source.data.len())
                            .sum::<usize>()
                            + source.data.len()
                            > 2_500_000)
                {
                    cache.remove(0);
                }
                cache.push(CachedChange {
                    layer: layer.clone(),
                    unit: index,
                    level: span.level,
                    bounds: span.coarse,
                    source,
                    change: Arc::clone(&change),
                });
            }
            change
        };
        let part = rect.intersection(span.fine);
        if span.coarser == 0 {
            changed |= added(c, rect, &change, span.fine);
        } else {
            let delta = span.delta(&change, part);
            changed |= added(c, rect, &delta, part);
        }
    }
    Ok(changed)
}

/// The analysis named by `hash`, parsed (and kept, the last few); none where it cannot be read or
/// is not one.
pub(crate) fn analysis_of(store: &Store, hash: &Hash) -> Option<Arc<Analysis>> {
    {
        let kept = ANALYSES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, analysis)) = kept.iter().find(|(named, _)| named == hash) {
            return Some(Arc::clone(analysis));
        }
    }
    let digest = Digest::parse(&hash.0)?;
    let bytes = store.analysis(&digest).ok()?;
    let analysis: Arc<Analysis> = Arc::new(serde_json::from_slice(&bytes).ok()?);
    let mut kept = ANALYSES.lock().unwrap_or_else(PoisonError::into_inner);
    kept.retain(|(named, _)| named != hash);
    kept.push((hash.clone(), Arc::clone(&analysis)));
    if kept.len() > ANALYSES_KEPT {
        kept.remove(0);
    }
    Some(analysis)
}

/// The place of the beauty layer in the layers of `look`: what the composite below it is made of
/// (0, the background alone, where it has none).
#[must_use]
pub(crate) fn beauty_index(look: &Look) -> usize {
    look.layers
        .iter()
        .position(|layer| matches!(layer.content, LayerContent::Beauty(_)))
        .unwrap_or(0)
}

/// The size of the picture that an analysis is of.
fn picture_of(analysis: &Analysis) -> (u32, u32) {
    (analysis.picture[0], analysis.picture[1])
}

/// The values of the items that a face is given: its own where it has them, else the layer's;
/// none for a face that is off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Values {
    pub smoothing: f64,
    pub texture: f64,
    pub brighten: f64,
    pub eyes: f64,
    pub teeth: f64,
}

impl Values {
    /// What face `face` is given of `layer`; none where it is off.
    #[must_use]
    pub(crate) fn of(layer: &Beauty, face: &str) -> Option<Values> {
        let own = layer.faces.iter().find(|own| own.face == face);
        if own.is_some_and(|own| own.off) {
            return None;
        }
        Some(Values {
            smoothing: own.and_then(|own| own.smoothing).unwrap_or(layer.smoothing),
            texture: layer.texture,
            brighten: own.and_then(|own| own.brighten).unwrap_or(layer.brighten),
            eyes: own.and_then(|own| own.eyes).unwrap_or(layer.eyes),
            teeth: own.and_then(|own| own.teeth).unwrap_or(layer.teeth),
        })
    }

    /// Whether any item is given at all.
    #[must_use]
    pub(crate) fn any(&self) -> bool {
        self.smoothing > 0.0 || self.brighten > 0.0 || self.eyes > 0.0 || self.teeth > 0.0
    }
}

/// What is worked out over one rectangle: a face, with the items it is given (none where it is too
/// narrow) and the spots on it; or a spot on no face.
struct Unit<'a> {
    face: Option<&'a Face>,
    values: Option<Values>,
    spots: Vec<Spot>,
    /// What it reads, `[x0, y0, x1, y1]` in picture pixels.
    bounds: [f64; 4],
}

/// The faces and the spots of `layer` to be worked out, by `analysis`: each face that is not off
/// and is given an item or has a spot, the widest first, and each spot on no face. A spot is on
/// the first face about whose points it lies; the spots of a face that is off are not healed.
fn units<'a>(analysis: &'a Analysis, layer: &Beauty) -> Vec<Unit<'a>> {
    let mut units = Vec::new();
    let mut left = layer.spots.clone();
    for face in &analysis.faces {
        if face.landmarks.len() < POINTS || face.width.is_nan() || face.width <= 0.0 {
            continue;
        }
        let points = points_bounds(face);
        let place = grown(points, SPOT_PLACE * face.width);
        let (on, off): (Vec<Spot>, Vec<Spot>) = left
            .into_iter()
            .partition(|spot| inside(place, [spot.x, spot.y]));
        left = off;
        let Some(values) = Values::of(layer, &face.id) else {
            continue;
        };
        let values = (face.width >= LEAST_FACE && values.any()).then_some(values);
        if values.is_none() && on.is_empty() {
            continue;
        }
        let bounds = on
            .iter()
            .fold(grown(points, FACE_REACH * face.width), |bounds, spot| {
                union(bounds, spot_bounds(spot, face.width))
            });
        units.push(Unit {
            face: Some(face),
            values,
            spots: on,
            bounds,
        });
    }
    units.extend(left.into_iter().map(|spot| Unit {
        face: None,
        values: None,
        bounds: spot_bounds(&spot, stray_width(spot.radius)),
        spots: vec![spot],
    }));
    units
}

impl Unit<'_> {
    /// `source` (premultiplied linear Rec.2020, of the rectangle that `placing` places) with its
    /// spots healed and its face given its items; none where nothing changed.
    fn done(
        &self,
        store: &Store,
        analysis: &Analysis,
        source: &Plane<[f32; 4]>,
        placing: Placing,
    ) -> Option<Plane<[f32; 4]>> {
        let before = oklab::of_premultiplied(source);
        let mut lab = before.clone();
        let width = self.face.map_or_else(
            || {
                self.spots
                    .first()
                    .map_or(0.0, |spot| stray_width(spot.radius))
            },
            |face| face.width,
        );
        let face_width = placing.length(width) as f32;
        for spot in &self.spots {
            let [x, y] = placing.of([spot.x, spot.y]);
            let radius = placing.length(spot.radius) as f32;
            blemish::repair(&mut lab, (x as f32, y as f32, radius), face_width);
        }
        if let (Some(face), Some(values)) = (self.face, self.values) {
            let shapes = Shapes {
                face,
                placing,
                size: (source.width, source.height),
            };
            items(store, analysis, &shapes, &mut lab, values);
        }
        if lab == before {
            return None;
        }
        let mut out = source.clone();
        oklab::put_into(&mut out, &before, &lab);
        Some(out)
    }
}

/// The items of a face done to `lab` (the plane that `shapes` places), in their order.
fn items(
    store: &Store,
    analysis: &Analysis,
    shapes: &Shapes<'_>,
    lab: &mut Plane<[f32; 3]>,
    values: Values,
) {
    let masks = Masks::of(store, analysis, shapes, lab);
    if values.smoothing > 0.0 {
        let mask = less(&masks.skin, &masks.hair);
        let bands = Bands::of_face(
            values.smoothing as f32,
            values.texture as f32,
            shapes.width() as f32,
            shapes.face.width > GUIDED_ABOVE,
        );
        smooth::separate(lab, &mask, bands);
    }
    if values.brighten > 0.0 {
        tone::brighten_skin(lab, &most(&masks.skin, &masks.body), values.brighten as f32);
    }
    let cap = tone::cap(lab, &masks.skin);
    if values.eyes > 0.0 {
        let eyes = [
            (&mesh::RIGHT_EYE, &mesh::RIGHT_IRIS),
            (&mesh::LEFT_EYE, &mesh::LEFT_IRIS),
        ];
        for (outline, iris) in eyes {
            if let Some(eye) = Eye::of(shapes, lab, outline, iris) {
                eye.brighten(lab, values.eyes, cap);
            }
        }
    }
    if values.teeth > 0.0 && open(shapes.face) && !masks.covered {
        let mouth = unit_of(&raster::feather(&shapes.polygon(&mesh::INNER_LIPS), 1.0));
        tone::white_teeth(lab, &mouth, values.teeth as f32, cap);
    }
}

/// The masks of `analysis` that beauty layer `layer` is done by, as `Masks` reads them: none
/// where it gives no face an item (a spot is healed without them).
#[must_use]
pub(super) fn masks<'a>(analysis: &'a Analysis, layer: &Beauty) -> Vec<&'a Hash> {
    let given = units(analysis, layer)
        .iter()
        .any(|unit| unit.values.is_some());
    match &analysis.parts {
        Some(parts) if given => vec![&parts.face_skin, &parts.body_skin, &parts.hair],
        _ => Vec::new(),
    }
}

/// The masks of a face that its items are done by.
struct Masks {
    /// Its face skin, without its features.
    skin: Plane<f32>,
    /// The body skin about it, without its features.
    body: Plane<f32>,
    hair: Plane<f32>,
    /// Whether its lower half is covered.
    covered: bool,
}

impl Masks {
    fn of(store: &Store, analysis: &Analysis, shapes: &Shapes<'_>, lab: &Plane<[f32; 3]>) -> Masks {
        let made = face_skin(store, analysis, shapes, lab);
        let parts = analysis.parts.as_ref();
        let lightness = lightness(lab);
        let body = parts
            .and_then(|parts| cells(store, &parts.body_skin, shapes.placing, shapes.size))
            .map_or_else(
                || zero(shapes.size),
                |body| {
                    let body = snapped(&lightness, &body, shapes.snap());
                    less(&times(&body, &near(shapes)), &made.features)
                },
            );
        let hair = parts
            .and_then(|parts| cells(store, &parts.hair, shapes.placing, shapes.size))
            .unwrap_or_else(|| zero(shapes.size));
        let covered = made
            .taken
            .as_ref()
            .is_some_and(|taken| lower_face_covered(taken, shapes));
        Masks {
            skin: made.skin,
            body,
            hair,
            covered,
        }
    }
}

/// The face skin of a face and what it was made of.
struct FaceSkin {
    /// The face skin, without the features.
    skin: Plane<f32>,
    /// What the parts' face skin took of this face, snapped; none without parts.
    taken: Option<Plane<f32>>,
    /// The features.
    features: Plane<f32>,
}

/// The face skin of the face that `shapes` places, over its plane, without the features: the
/// parts' face skin of it where it covers enough of its oval, else the oval weighed by the
/// person's own colour of skin (§13.5 "Skin coverage").
fn face_skin(
    store: &Store,
    analysis: &Analysis,
    shapes: &Shapes<'_>,
    lab: &Plane<[f32; 3]>,
) -> FaceSkin {
    let features = features(shapes);
    let oval = unit_of(&shapes.polygon(&mesh::OVAL));
    let lightness = lightness(lab);
    let taken = analysis
        .parts
        .as_ref()
        .and_then(|parts| cells(store, &parts.face_skin, shapes.placing, shapes.size))
        .map(|skin| {
            times(
                &snapped(&lightness, &skin, shapes.snap()),
                &own_face(shapes),
            )
        });
    let mask = taken.clone().unwrap_or_else(|| zero(shapes.size));
    let skin = if skin::coverage(&mask, &oval, &features) >= skin::COVERED {
        less(&mask, &features)
    } else {
        skin::fallback(
            lab,
            &oval,
            &features,
            &mask,
            &cheeks(shapes),
            shapes.width() as f32,
        )
    };
    FaceSkin {
        skin,
        taken,
        features,
    }
}

/// The face skin of `face` over `lab` (`OKLab` of the rectangle that `placing` places), without
/// its features: what its blemishes are looked for in.
#[must_use]
pub(crate) fn skin_mask(
    store: &Store,
    analysis: &Analysis,
    face: &Face,
    lab: &Plane<[f32; 3]>,
    placing: Placing,
) -> Plane<f32> {
    let shapes = Shapes {
        face,
        placing,
        size: (lab.width, lab.height),
    };
    face_skin(store, analysis, &shapes, lab).skin
}

/// The features of a face: the outlines of its eyes and its brows, its lips and its nostrils,
/// grown by 0.02 F and feathered by 0.01 F.
fn features(shapes: &Shapes<'_>) -> Plane<f32> {
    let outlines = [
        looped(&mesh::RIGHT_EYE, 9),
        looped(&mesh::LEFT_EYE, 9),
        looped(&mesh::RIGHT_BROW, 5),
        looped(&mesh::LEFT_BROW, 5),
        mesh::OUTER_LIPS.to_vec(),
    ];
    let mut union = Plane::new(shapes.size.0, shapes.size.1, 0_u8);
    for outline in &outlines {
        union = most_u8(&union, &shapes.polygon(outline));
    }
    union = most_u8(&union, &shapes.polygon_at(&nostrils(shapes)));
    let width = shapes.width();
    unit_of(&raster::feather(
        &raster::grow(&union, FEATURES_GROWN * width),
        FEATURES_FEATHER * width,
    ))
}

/// The nostrils of a face: an ellipse between the tip of its nose and the top of its upper lip,
/// in the plane's pixels.
fn nostrils(shapes: &Shapes<'_>) -> Vec<[f64; 2]> {
    let tip = shapes.at(mesh::NOSE_TIP);
    let lip = shapes.at(UPPER_LIP_TOP);
    let down = [lip[0] - tip[0], lip[1] - tip[1]];
    let length = down[0].hypot(down[1]);
    if length.is_nan() || length <= 0.0 {
        return Vec::new();
    }
    let along = [down[0] / length, down[1] / length];
    let across = [-along[1], along[0]];
    let centre = [
        tip[0] + NOSTRILS_ALONG * down[0],
        tip[1] + NOSTRILS_ALONG * down[1],
    ];
    let (high, wide) = (NOSTRILS_HIGH * length, NOSTRILS_WIDE * shapes.width());
    (0..24)
        .map(|step| {
            let angle = f64::from(step) * std::f64::consts::TAU / 24.0;
            let (a, b) = (wide * angle.cos(), high * angle.sin());
            [
                centre[0] + across[0] * a + along[0] * b,
                centre[1] + across[1] * a + along[1] * b,
            ]
        })
        .collect()
}

/// The cheeks of a face, each between the middle of an eye and the corner of the mouth below
/// it, a little away from the nose.
fn cheeks(shapes: &Shapes<'_>) -> Plane<f32> {
    let width = shapes.width();
    let nose = shapes.at(mesh::NOSE_TIP);
    let sides = [
        (&mesh::RIGHT_EYE, mesh::OUTER_LIPS[0]),
        (&mesh::LEFT_EYE, mesh::OUTER_LIPS[10]),
    ];
    let mut union = Plane::new(shapes.size.0, shapes.size.1, 0_u8);
    for (outline, corner) in sides {
        let eye = mean(outline.iter().map(|&index| shapes.at(index)));
        let mouth = shapes.at(corner);
        let mut centre = [
            eye[0] + CHEEK_ALONG * (mouth[0] - eye[0]),
            eye[1] + CHEEK_ALONG * (mouth[1] - eye[1]),
        ];
        let out = [centre[0] - nose[0], centre[1] - nose[1]];
        let length = out[0].hypot(out[1]);
        if length > 0.0 {
            let by = CHEEK_OUT * width / length;
            centre = [centre[0] + out[0] * by, centre[1] + out[1] * by];
        }
        union = most_u8(&union, &shapes.disc(centre, CHEEK_RADIUS * width));
    }
    unit_of(&union)
}

/// The oval of a face grown and feathered: where its skin is its own and not another face's.
fn own_face(shapes: &Shapes<'_>) -> Plane<f32> {
    let width = shapes.width();
    unit_of(&raster::feather(
        &raster::grow(&shapes.polygon(&mesh::OVAL), OWN_GROWN * width),
        OWN_FEATHER * width,
    ))
}

/// The oval of a face grown and feathered further: where the body skin about it is brightened.
fn near(shapes: &Shapes<'_>) -> Plane<f32> {
    let width = shapes.width();
    unit_of(&raster::feather(
        &raster::grow(&shapes.polygon(&mesh::OVAL), BODY_GROWN * width),
        BODY_FEATHER * width,
    ))
}

/// Whether the lower half of a face is covered: where `taken`, its face skin, covers less than
/// half of it.
fn lower_face_covered(taken: &Plane<f32>, shapes: &Shapes<'_>) -> bool {
    let lower = shapes.polygon(&LOWER_FACE);
    let (mut inside, mut covered) = (0.0_f64, 0.0_f64);
    for (&weight, &skin) in lower.data.iter().zip(&taken.data) {
        let weight = f64::from(weight) / 255.0;
        inside += weight;
        covered += weight * f64::from(skin.clamp(0.0, 1.0));
    }
    inside > 0.0 && covered / inside < LOWER_COVERED
}

/// Whether the mouth of `face` is open: its lips' inner middles further apart than 0.02 of its
/// height.
#[must_use]
pub(crate) fn open(face: &Face) -> bool {
    let height = distance(point(face, mesh::FOREHEAD), point(face, mesh::CHIN));
    let apart = distance(
        point(face, mesh::UPPER_LIP_MID),
        point(face, mesh::LOWER_LIP_MID),
    );
    apart > OPEN * height
}

/// An open eye of a face and its masks.
pub(crate) struct Eye {
    /// Its sclera, by its colour, without its iris.
    pub sclera: Plane<f32>,
    /// Its iris within its outline, feathered.
    pub iris: Plane<f32>,
    /// Its outline grown by 0.1 of its width: where its catchlights are compressed.
    pub whole: Plane<f32>,
    /// The radius of its iris, in the plane's pixels.
    pub radius: f32,
}

impl Eye {
    /// The eye of `outline` (16 points: the lower lid from the outer corner to the inner, then
    /// the upper lid) and `iris` (its centre first) of the face that `shapes` places, over `lab`;
    /// none where it is closed or of no size.
    pub(crate) fn of(
        shapes: &Shapes<'_>,
        lab: &Plane<[f32; 3]>,
        outline: &[usize; 16],
        iris: &[usize; 5],
    ) -> Option<Eye> {
        let width = distance(shapes.at(outline[0]), shapes.at(outline[8]));
        if width.is_nan() || width < 1.0 {
            return None;
        }
        if distance(shapes.at(outline[12]), shapes.at(outline[4])) < CLOSED * width {
            return None;
        }
        let polygon = shapes.polygon(&looped(outline, 9));
        let whole = unit_of(&raster::grow(&polygon, EYE_GROWN * width));
        let centre = shapes.at(iris[0]);
        let radius = iris[1..]
            .iter()
            .map(|&index| distance(shapes.at(index), centre))
            .sum::<f64>()
            / 4.0;
        if radius.is_nan() || radius <= 0.0 {
            return None;
        }
        let circle = shapes.disc(centre, IRIS_CIRCLE * radius);
        let sclera = less(&tone::sclera(lab, &whole, width as f32), &unit_of(&circle));
        let iris = unit_of(&raster::feather(
            &least_u8(&circle, &polygon),
            IRIS_FEATHER * radius,
        ));
        Some(Eye {
            sclera,
            iris,
            whole,
            radius: radius as f32,
        })
    }

    /// Bright eyes of value `v` done to `lab` by this eye's masks, held to `cap`, and its
    /// catchlights compressed (wholly from a value of 1/4).
    fn brighten(&self, lab: &mut Plane<[f32; 3]>, v: f64, cap: f32) {
        tone::bright_eyes(lab, &self.sclera, &self.iris, self.radius, v as f32, cap);
        let weight = (CATCHLIGHTS * v).clamp(0.0, 1.0) as f32;
        tone::catchlights(lab, &scaled(&self.whole, weight));
    }
}

/// Where a plane lies on the picture: its sample (0, 0) is pixel `origin` of level `level`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placing {
    pub origin: (i64, i64),
    pub level: u32,
}

impl Placing {
    /// Pixels of the level per picture pixel: 2^−level.
    #[must_use]
    pub(crate) fn scale(self) -> f64 {
        1.0 / f64::from(1_u32 << self.level.min(30))
    }

    /// The point of the plane (its pixels, their centres at +½) of picture point `point`.
    #[must_use]
    pub(crate) fn of(self, [x, y]: [f64; 2]) -> [f64; 2] {
        let scale = self.scale();
        [
            x * scale - self.origin.0 as f64,
            y * scale - self.origin.1 as f64,
        ]
    }

    /// The picture point of point `point` of the plane.
    #[must_use]
    pub(crate) fn picture_of(self, [x, y]: [f64; 2]) -> [f64; 2] {
        let scale = self.scale();
        [
            (x + self.origin.0 as f64) / scale,
            (y + self.origin.1 as f64) / scale,
        ]
    }

    /// A length of the picture, in the plane's pixels.
    #[must_use]
    pub(crate) fn length(self, picture: f64) -> f64 {
        picture * self.scale()
    }
}

/// A face and the plane that its masks are made over.
pub(crate) struct Shapes<'a> {
    pub face: &'a Face,
    pub placing: Placing,
    pub size: (u32, u32),
}

impl Shapes<'_> {
    /// Point `index` of the face's mesh, in the plane's pixels.
    fn at(&self, index: usize) -> [f64; 2] {
        self.placing.of(point(self.face, index))
    }

    /// The face's width F in the plane's pixels.
    fn width(&self) -> f64 {
        self.placing.length(self.face.width)
    }

    /// The radius of the guided filter that snaps the masks of the parts.
    fn snap(&self) -> u32 {
        (SNAP * self.width()).round().max(1.0) as u32
    }

    /// The polygon of the points `indices` of the mesh, as a mask of the plane.
    fn polygon(&self, indices: &[usize]) -> Plane<u8> {
        let points: Vec<[f64; 2]> = indices.iter().map(|&index| self.at(index)).collect();
        self.polygon_at(&points)
    }

    /// The polygon of `points` (the plane's pixels), as a mask of the plane.
    fn polygon_at(&self, points: &[[f64; 2]]) -> Plane<u8> {
        raster::polygon(self.size.0, self.size.1, points)
    }

    /// The disc of `radius` about `centre` (the plane's pixels), as a mask of the plane.
    fn disc(&self, centre: [f64; 2], radius: f64) -> Plane<u8> {
        raster::ellipse(
            self.size.0,
            self.size.1,
            [
                centre[0] - radius,
                centre[1] - radius,
                2.0 * radius,
                2.0 * radius,
            ],
        )
    }
}

/// Where a unit is worked out: its rectangle at the level drawn (`fine`), and at the level that
/// it is worked out at (`coarse`, of level `level`, `coarser` levels below the one drawn), both
/// within the picture at their levels.
struct Span {
    fine: Rect,
    coarse: Rect,
    level: u32,
    coarser: u32,
}

impl Span {
    /// The span of `bounds` (picture pixels) drawn at `level` of a picture of `picture` pixels;
    /// none where it lies outside it.
    fn of(bounds: [f64; 4], level: u32, picture: (u32, u32)) -> Option<Span> {
        let fine = level_box(bounds, level, picture)?;
        let (width, height) = fine.size()?;
        let long = width.max(height);
        let mut coarser = 0_u32;
        while coarser < 16 && long.div_ceil(1_u32 << coarser) > MOST_SIDE {
            coarser += 1;
        }
        if coarser == 0 {
            return Some(Span {
                fine,
                coarse: fine,
                level,
                coarser,
            });
        }
        let coarse = level_box(bounds, level + coarser, picture)?;
        let (columns, rows) = level_size(picture, level);
        let fine = Rect::new(
            coarse.x0 << coarser,
            coarse.y0 << coarser,
            (coarse.x1 << coarser).min(i64::from(columns)),
            (coarse.y1 << coarser).min(i64::from(rows)),
        );
        (!fine.is_empty()).then_some(Span {
            fine,
            coarse,
            level: level + coarser,
            coarser,
        })
    }

    /// What `result` changes of `source` (both over `coarse`), at the level drawn over `fine`.
    fn delta(&self, change: &Plane<[f32; 4]>, part: Rect) -> Plane<[f32; 4]> {
        let step = 1_u32 << self.coarser;
        let scale = i64::from(step);
        // Include the bicubic support on all four sides. Keeping the integer
        // pixel origin makes neighbouring tiles use the same sampling phase.
        let region = Rect::new(
            part.x0 / scale - 2,
            part.y0 / scale - 2,
            (part.x1 + scale - 1) / scale + 2,
            (part.y1 + scale - 1) / scale + 2,
        )
        .intersection(self.coarse);
        let small = crop(change, self.coarse, region);
        let large = filter::bicubic(&small, small.width * step, small.height * step);
        let whole = Rect::new(
            region.x0 * scale,
            region.y0 * scale,
            region.x1 * scale,
            region.y1 * scale,
        );
        crop(&large, whole, part)
    }
}

/// The size of a picture of `picture` pixels at `level` of its pyramid (each level halves the
/// one before, rounded up).
fn level_size(picture: (u32, u32), level: u32) -> (u32, u32) {
    let step = 1_u32 << level.min(30);
    (picture.0.div_ceil(step), picture.1.div_ceil(step))
}

/// The pixels of level `level` that `bounds` (`[x0, y0, x1, y1]`, picture pixels) covers, within
/// a picture of `picture` pixels; none where they lie outside it.
#[must_use]
pub(crate) fn level_box(bounds: [f64; 4], level: u32, picture: (u32, u32)) -> Option<Rect> {
    let scale = 1.0 / f64::from(1_u32 << level.min(30));
    let (columns, rows) = level_size(picture, level);
    let (columns, rows) = (i64::from(columns), i64::from(rows));
    let rect = Rect::new(
        ((bounds[0] * scale).floor() as i64).clamp(0, columns),
        ((bounds[1] * scale).floor() as i64).clamp(0, rows),
        ((bounds[2] * scale).ceil() as i64).clamp(0, columns),
        ((bounds[3] * scale).ceil() as i64).clamp(0, rows),
    );
    (!rect.is_empty()).then_some(rect)
}

/// What `result` changes of `source`, pixel by pixel; nothing (zeros) where it is the same to the
/// bit.
#[allow(
    clippy::float_cmp,
    reason = "a pixel that did not change is told to the bit"
)]
fn difference(source: &Plane<[f32; 4]>, result: &Plane<[f32; 4]>) -> Plane<[f32; 4]> {
    Plane {
        width: source.width,
        height: source.height,
        data: source
            .data
            .iter()
            .zip(&result.data)
            .map(|(before, after)| {
                if before == after {
                    [0.0; 4]
                } else {
                    [
                        after[0] - before[0],
                        after[1] - before[1],
                        after[2] - before[2],
                        after[3] - before[3],
                    ]
                }
            })
            .collect(),
    }
}

/// `delta` (over `fine`) added to `c` (over `rect`) where they meet, both in one level's pixels;
/// whether anything was added. A pixel of no change is left to the bit.
#[allow(clippy::float_cmp, reason = "a pixel of no change is told to the bit")]
fn added(c: &mut Plane<[f32; 4]>, rect: Rect, delta: &Plane<[f32; 4]>, fine: Rect) -> bool {
    let meet = rect.intersection(fine);
    if meet.is_empty() {
        return false;
    }
    let mut any = false;
    for y in meet.y0..meet.y1 {
        for x in meet.x0..meet.x1 {
            let from = (y - fine.y0) as usize * delta.width as usize + (x - fine.x0) as usize;
            let change = delta.data[from];
            if change == [0.0; 4] {
                continue;
            }
            let at = (y - rect.y0) as usize * c.width as usize + (x - rect.x0) as usize;
            for (value, by) in c.data[at].iter_mut().zip(change) {
                *value += by;
            }
            any = true;
        }
    }
    any
}

/// The part `part` of `plane`, which lies over `whole` (both in one level's pixels, `part`
/// within `whole`).
fn crop<T: Copy>(plane: &Plane<T>, whole: Rect, part: Rect) -> Plane<T> {
    let (width, height) = part.size().unwrap_or((0, 0));
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for row in part.y0..part.y1 {
        let start =
            (row - whole.y0) as usize * plane.width as usize + (part.x0 - whole.x0) as usize;
        data.extend_from_slice(&plane.data[start..start + width as usize]);
    }
    Plane {
        width,
        height,
        data,
    }
}

/// Whether `outer` holds the whole of `inner`.
fn holds(outer: Rect, inner: Rect) -> bool {
    inner.x0 >= outer.x0 && inner.y0 >= outer.y0 && inner.x1 <= outer.x1 && inner.y1 <= outer.y1
}

/// The values (0 to 1) of the `r8` set `hash` of cells of more than one picture pixel, its
/// samples on their corners (the masks of an analysis, §5.1), at the centre of each pixel of a
/// plane of `size` placed by `placing`, bilinear between the corners; none where it cannot be
/// read or is no such set.
#[must_use]
pub(crate) fn cells(
    store: &Store,
    hash: &Hash,
    placing: Placing,
    size: (u32, u32),
) -> Option<Plane<f32>> {
    let digest = Digest::parse(&hash.0)?;
    let set = store.set(&digest).ok()?;
    if set.format != Format::R8 || set.cell <= 1 {
        return None;
    }
    let (width, height) = size;
    if width == 0 || height == 0 {
        return Some(Plane::new(width, height, 0.0));
    }
    let cell = f64::from(set.cell);
    let first = placing.picture_of([0.5, 0.5]);
    let last = placing.picture_of([f64::from(width) - 0.5, f64::from(height) - 0.5]);
    let (i0, j0) = (
        (first[0] / cell).floor() as i64,
        (first[1] / cell).floor() as i64,
    );
    let (i1, j1) = (
        (last[0] / cell).floor() as i64 + 1,
        (last[1] / cell).floor() as i64 + 1,
    );
    let corners = read_r8(store, &set, Rect::new(i0, j0, i1 + 1, j1 + 1), 0).ok()?;
    let mut plane = Plane::new(width, height, 0.0_f32);
    for row in 0..height {
        for column in 0..width {
            let at = placing.picture_of([f64::from(column) + 0.5, f64::from(row) + 0.5]);
            let (x, y) = (at[0] / cell - i0 as f64, at[1] / cell - j0 as f64);
            *plane.at_mut(column, row) = bilinear(&corners, x, y) / 255.0;
        }
    }
    Some(plane)
}

/// The value of `plane` at `(x, y)` (its samples at whole numbers), bilinear, held within it.
fn bilinear(plane: &Plane<u8>, x: f64, y: f64) -> f32 {
    if plane.width == 0 || plane.height == 0 {
        return 0.0;
    }
    let (last_x, last_y) = (f64::from(plane.width - 1), f64::from(plane.height - 1));
    let (x, y) = (x.clamp(0.0, last_x), y.clamp(0.0, last_y));
    let (left, top) = (x.floor(), y.floor());
    let (tx, ty) = (x - left, y - top);
    let (left, top) = (left as u32, top as u32);
    let (right, bottom) = (
        (left + 1).min(plane.width - 1),
        (top + 1).min(plane.height - 1),
    );
    let value = |column: u32, row: u32| f64::from(plane.at(column, row));
    let upper = value(left, top) + (value(right, top) - value(left, top)) * tx;
    let lower = value(left, bottom) + (value(right, bottom) - value(left, bottom)) * tx;
    (upper + (lower - upper) * ty) as f32
}

/// `mask` snapped to the edges of `lightness` by the guided filter of `radius`, held to 0..=1.
fn snapped(lightness: &Plane<f32>, mask: &Plane<f32>, radius: u32) -> Plane<f32> {
    let guided = filter::guided(lightness, mask, radius, SNAP_EPSILON);
    Plane {
        width: guided.width,
        height: guided.height,
        data: guided
            .data
            .iter()
            .map(|value| value.clamp(0.0, 1.0))
            .collect(),
    }
}

/// The lightness of a plane of `OKLab`.
fn lightness(lab: &Plane<[f32; 3]>) -> Plane<f32> {
    Plane {
        width: lab.width,
        height: lab.height,
        data: lab.data.iter().map(|pixel| pixel[0]).collect(),
    }
}

/// A mask of nothing of `size`.
fn zero(size: (u32, u32)) -> Plane<f32> {
    Plane::new(size.0, size.1, 0.0)
}

/// A mask of bytes as shares, 0 to 1.
fn unit_of(mask: &Plane<u8>) -> Plane<f32> {
    Plane {
        width: mask.width,
        height: mask.height,
        data: mask
            .data
            .iter()
            .map(|&value| f32::from(value) / 255.0)
            .collect(),
    }
}

/// Two masks of one size together, sample by sample.
fn joined(a: &Plane<f32>, b: &Plane<f32>, how: impl Fn(f32, f32) -> f32) -> Plane<f32> {
    Plane {
        width: a.width,
        height: a.height,
        data: a
            .data
            .iter()
            .zip(&b.data)
            .map(|(&a, &b)| how(a, b))
            .collect(),
    }
}

/// `a` where `b` is.
fn times(a: &Plane<f32>, b: &Plane<f32>) -> Plane<f32> {
    joined(a, b, |a, b| a * b)
}

/// `a` where `b` is not.
fn less(a: &Plane<f32>, b: &Plane<f32>) -> Plane<f32> {
    joined(a, b, |a, b| a * (1.0 - b.clamp(0.0, 1.0)))
}

/// The larger of `a` and `b`.
fn most(a: &Plane<f32>, b: &Plane<f32>) -> Plane<f32> {
    joined(a, b, f32::max)
}

/// `mask` times `by`.
fn scaled(mask: &Plane<f32>, by: f32) -> Plane<f32> {
    Plane {
        width: mask.width,
        height: mask.height,
        data: mask.data.iter().map(|value| value * by).collect(),
    }
}

/// The larger of two masks of bytes.
fn most_u8(a: &Plane<u8>, b: &Plane<u8>) -> Plane<u8> {
    Plane {
        width: a.width,
        height: a.height,
        data: a
            .data
            .iter()
            .zip(&b.data)
            .map(|(&a, &b)| a.max(b))
            .collect(),
    }
}

/// The smaller of two masks of bytes.
fn least_u8(a: &Plane<u8>, b: &Plane<u8>) -> Plane<u8> {
    Plane {
        width: a.width,
        height: a.height,
        data: a
            .data
            .iter()
            .zip(&b.data)
            .map(|(&a, &b)| a.min(b))
            .collect(),
    }
}

/// The points of an outline of the mesh as a loop: its first `lower` points, then the rest
/// backwards (the mesh lists an eye's lower lid and then its upper lid from the same corner, and
/// a brow's lower edge and then its upper edge from the same end).
fn looped(outline: &[usize], lower: usize) -> Vec<usize> {
    let lower = lower.min(outline.len());
    let mut points = outline[..lower].to_vec();
    points.extend(outline[lower..].iter().rev());
    points
}

/// Point `index` of the mesh of `face`, picture pixels (the origin where it has no such point).
fn point(face: &Face, index: usize) -> [f64; 2] {
    face.landmarks
        .get(index)
        .map_or([0.0, 0.0], |point| [point[0], point[1]])
}

/// The mean of some points (the origin of none).
fn mean(points: impl Iterator<Item = [f64; 2]>) -> [f64; 2] {
    let (mut sum, mut count) = ([0.0, 0.0], 0.0);
    for point in points {
        sum = [sum[0] + point[0], sum[1] + point[1]];
        count += 1.0;
    }
    if count > 0.0 {
        [sum[0] / count, sum[1] / count]
    } else {
        sum
    }
}

/// How far apart two points are.
fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The bounds `[x0, y0, x1, y1]` of the points of the mesh of `face`, picture pixels.
#[must_use]
pub(crate) fn points_bounds(face: &Face) -> [f64; 4] {
    face.landmarks.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |bounds, point| {
            [
                bounds[0].min(point[0]),
                bounds[1].min(point[1]),
                bounds[2].max(point[0]),
                bounds[3].max(point[1]),
            ]
        },
    )
}

/// What a face is worked out over: the bounds of its points grown by [`FACE_REACH`] of its
/// width, picture pixels.
#[must_use]
pub(crate) fn face_bounds(face: &Face) -> [f64; 4] {
    grown(points_bounds(face), FACE_REACH * face.width)
}

/// Whether a spot at `at` (picture pixels) is on `face`: about the points of its mesh, as the
/// layer heals it with that face.
#[must_use]
pub(crate) fn on_face(face: &Face, at: [f64; 2]) -> bool {
    inside(grown(points_bounds(face), SPOT_PLACE * face.width), at)
}

/// `bounds` grown by `by` each way.
fn grown(bounds: [f64; 4], by: f64) -> [f64; 4] {
    [
        bounds[0] - by,
        bounds[1] - by,
        bounds[2] + by,
        bounds[3] + by,
    ]
}

/// The bounds that hold both.
fn union(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// Whether `point` lies within `bounds`.
fn inside(bounds: [f64; 4], [x, y]: [f64; 2]) -> bool {
    (bounds[0]..=bounds[2]).contains(&x) && (bounds[1]..=bounds[3]).contains(&y)
}

/// What healing `spot` on a face of width `width` reads about it, picture pixels.
fn spot_bounds(spot: &Spot, width: f64) -> [f64; 4] {
    let reach = 5.0 * spot.radius + 0.1 * width + 4.0;
    [
        spot.x - reach,
        spot.y - reach,
        spot.x + reach,
        spot.y + reach,
    ]
}

/// The width of the face that a spot on no face is healed as on: one whose low band's σ is the
/// spot's radius.
fn stray_width(radius: f64) -> f64 {
    radius / f64::from(blemish::LOW)
}

/// Whether `point` lies within the closed polygon `polygon`, by the even-odd rule.
#[must_use]
pub(crate) fn contains(polygon: &[[f64; 2]], [x, y]: [f64; 2]) -> bool {
    let Some(&last) = polygon.last() else {
        return false;
    };
    let mut inside = false;
    let mut before = last;
    for &point in polygon {
        if (point[1] > y) != (before[1] > y)
            && x < (before[0] - point[0]) * (y - point[1]) / (before[1] - point[1]) + point[0]
        {
            inside = !inside;
        }
        before = point;
    }
    inside
}

/// Faces, analyses and pictures made up for the tests of beauty and reshaping.
#[cfg(test)]
pub(crate) mod samples {
    use std::collections::BTreeMap;
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    use clavilux_model::beauty::{Blemishes, Style};
    use clavilux_model::photo_analysis::ANALYSIS_VERSION;

    use super::*;

    /// The key of the picture of the analyses made up.
    pub(crate) const KEY: &str = "5ee1f0e5b1a7c2d3e4f5061728394a5b6c7d8e9f00112233445566778899aabb";

    /// Point `index` of `landmarks` put at `(x, y)`.
    fn set(landmarks: &mut [[f64; 3]], index: usize, x: f64, y: f64) {
        landmarks[index] = [x, y, 0.0];
    }

    /// A face `id` as wide as `width` (|P234 − P454|) about `centre`, looking ahead: its oval, its
    /// eyes open with their irises, its brows, its lips apart, its nose.
    #[allow(clippy::too_many_lines, reason = "one part of the face after another")]
    pub(crate) fn face(id: &str, centre: [f64; 2], width: f64) -> Face {
        let [cx, cy] = centre;
        let f = width;
        let mut landmarks = vec![[cx, cy, 0.0]; POINTS];
        // The oval, round from the top of the forehead (10), clockwise as the picture shows it;
        // 454 and 234, the 9th and the 29th, at 80° either side of the top.
        let (across, down) = (0.5 * f / 80_f64.to_radians().sin(), 0.65 * f);
        for (step, &index) in mesh::OVAL.iter().enumerate() {
            let angle = step as f64 * TAU / 36.0;
            set(
                &mut landmarks,
                index,
                cx + across * angle.sin(),
                cy - down * angle.cos(),
            );
        }
        // The person's right eye is on the left of the picture.
        let eyes = [
            (&mesh::RIGHT_EYE, &mesh::RIGHT_IRIS, -1.0),
            (&mesh::LEFT_EYE, &mesh::LEFT_IRIS, 1.0),
        ];
        for (outline, iris, side) in eyes {
            let (ex, ey) = (cx + side * 0.2 * f, cy - 0.1 * f);
            let (outer, inner) = (ex + side * 0.1 * f, ex - side * 0.1 * f);
            for (step, &index) in outline.iter().enumerate() {
                let (t, sign) = if step <= 8 {
                    (step as f64 / 8.0, 1.0)
                } else {
                    ((step - 8) as f64 / 8.0, -1.0)
                };
                let y = ey + sign * 0.04 * f * (PI * t).sin();
                set(&mut landmarks, index, outer + (inner - outer) * t, y);
            }
            set(&mut landmarks, iris[0], ex, ey);
            for (step, &index) in iris[1..].iter().enumerate() {
                let angle = step as f64 * FRAC_PI_2;
                let (x, y) = (ex + 0.035 * f * angle.cos(), ey + 0.035 * f * angle.sin());
                set(&mut landmarks, index, x, y);
            }
        }
        let brows = [(&mesh::RIGHT_BROW, -1.0), (&mesh::LEFT_BROW, 1.0)];
        for (brow, side) in brows {
            let (bx, by) = (cx + side * 0.2 * f, cy - 0.25 * f);
            for (step, &index) in brow.iter().enumerate() {
                let (t, lift) = if step < 5 {
                    (step as f64 / 4.0, 0.0)
                } else {
                    ((step - 5) as f64 / 4.0, 0.03 * f)
                };
                set(
                    &mut landmarks,
                    index,
                    bx + side * (0.12 - 0.24 * t) * f,
                    by - lift,
                );
            }
        }
        let (mx, my) = (cx, cy + 0.3 * f);
        let lips = [
            (&mesh::OUTER_LIPS, 0.15 * f, 0.06 * f),
            (&mesh::INNER_LIPS, 0.1 * f, 0.02 * f),
        ];
        for (outline, wide, high) in lips {
            for (step, &index) in outline.iter().enumerate() {
                let (t, sign) = if step <= 10 {
                    (step as f64 / 10.0, 1.0)
                } else {
                    (1.0 - (step - 10) as f64 / 10.0, -1.0)
                };
                let (x, y) = (
                    mx - wide + 2.0 * wide * t,
                    my + sign * high * (PI * t).sin(),
                );
                set(&mut landmarks, index, x, y);
            }
        }
        set(&mut landmarks, mesh::NOSE_TIP, cx, cy + 0.12 * f);
        set(&mut landmarks, mesh::NOSE_BRIDGE, cx, cy - 0.1 * f);
        Face {
            id: id.into(),
            score: 0.95,
            presence: 0.98,
            rect: [cx - 0.55 * f, cy - 0.7 * f, 1.1 * f, 1.4 * f],
            landmarks,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            width: f,
            subject: true,
        }
    }

    /// An analysis of a picture of `picture` pixels, upright as it is stored, of key [`KEY`], with
    /// `faces` and no people or parts.
    pub(crate) fn analysis(picture: (u32, u32), faces: Vec<Face>) -> Analysis {
        Analysis {
            version: ANALYSIS_VERSION,
            key: KEY.to_owned(),
            picture: [picture.0, picture.1],
            upright: [0, 0],
            models: BTreeMap::new(),
            faces,
            people: vec![],
            parts: None,
        }
    }

    /// The outline of points `indices` of `face`, picture pixels.
    pub(crate) fn outline(face: &Face, indices: &[usize]) -> Vec<[f64; 2]> {
        indices.iter().map(|&index| point(face, index)).collect()
    }

    /// The colour of the skin of the pictures made up, at picture pixel `(x, y)`: a fine
    /// pattern on it, linear Rec.2020.
    pub(crate) fn skin(x: f64, y: f64) -> [f32; 3] {
        let grain = 1.0 + 0.06 * (0.7 * x).sin() * (0.9 * y).sin();
        [
            (0.42 * grain) as f32,
            (0.28 * grain) as f32,
            (0.2 * grain) as f32,
        ]
    }

    /// A picture of `size` pixels (premultiplied linear Rec.2020, opaque) of `faces`: grey about
    /// them, each face of skin within its oval, the whites of its eyes light grey and their irises
    /// dark, its lips red and its teeth a light yellow.
    pub(crate) fn picture(size: (u32, u32), faces: &[Face]) -> Plane<[f32; 4]> {
        let mut plane = Plane::new(size.0, size.1, [0.3, 0.3, 0.3, 1.0]);
        for face in faces {
            let oval = outline(face, &mesh::OVAL);
            let eyes = [
                outline(face, &looped(&mesh::RIGHT_EYE, 9)),
                outline(face, &looped(&mesh::LEFT_EYE, 9)),
            ];
            let irises = [
                point(face, mesh::RIGHT_IRIS[0]),
                point(face, mesh::LEFT_IRIS[0]),
            ];
            let outer = outline(face, &mesh::OUTER_LIPS);
            let inner = outline(face, &mesh::INNER_LIPS);
            for y in 0..size.1 {
                for x in 0..size.0 {
                    let at = [f64::from(x) + 0.5, f64::from(y) + 0.5];
                    if !contains(&oval, at) {
                        continue;
                    }
                    let mut colour = skin(at[0], at[1]);
                    if eyes.iter().any(|eye| contains(eye, at)) {
                        colour = [0.72, 0.71, 0.69];
                    }
                    if irises
                        .iter()
                        .any(|iris| distance(*iris, at) < 0.035 * face.width)
                    {
                        colour = [0.06, 0.04, 0.03];
                    }
                    if contains(&outer, at) {
                        colour = if contains(&inner, at) {
                            [0.6, 0.55, 0.38]
                        } else {
                            [0.45, 0.1, 0.1]
                        };
                    }
                    *plane.at_mut(x, y) = [colour[0], colour[1], colour[2], 1.0];
                }
            }
        }
        plane
    }

    /// A beauty layer of `analysis` given nothing: every item 0, no spot.
    pub(crate) fn plain(analysis: Option<Hash>) -> Beauty {
        Beauty {
            analysis,
            style: None,
            strength: 1.0,
            blemishes: Blemishes::Off,
            ..Beauty::styled(Style::Natural, 0.0)
        }
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "pixels that the tests hold to the bit")]
mod tests {
    //! Guessed bounds of these tests (none has been run yet), in one place:
    //!
    //! | test | bound | guess |
    //! |---|---|---|
    //! | the sclera mask leaves a red region out | sclera on the white, on the red | > 0.5, < 0.1 |
    //! | a spot is healed from the skin about it | what is left of the spot's darkness | < 0.35 |
    //! | smoothing changes the skin of a face | the share of the skin's pixels changed | > 0.3 |

    use clavilux_model::beauty::FaceBeauty;

    use super::samples::{analysis, face, picture, plain, skin, KEY};
    use super::*;

    /// A picture of 400 × 400 with one face of width 160 in its middle.
    fn one_face() -> (Analysis, Plane<[f32; 4]>) {
        let faces = vec![face("f1", [200.0, 200.0], 160.0)];
        let made = picture((400, 400), &faces);
        (analysis((400, 400), faces), made)
    }

    /// `layer` done to the whole of `source` at level 0 as of `analysis` (key [`KEY`]), and
    /// whether it changed anything.
    fn drawn(
        analysis: &Analysis,
        layer: &Beauty,
        source: &Plane<[f32; 4]>,
    ) -> (Plane<[f32; 4]>, bool) {
        let store = Store::in_memory();
        let of = Analysed {
            store: &store,
            analysis,
            key: Some(KEY),
        };
        let mut c = source.clone();
        let rect = Rect::of_size(source.width, source.height);
        let mut below = |_: Rect, _: u32| -> Result<Plane<[f32; 4]>, Fault> {
            Err(Fault::params("the whole is drawn"))
        };
        let changed = beautify(&of, layer, &mut c, rect, 0, &mut below).unwrap();
        (c, changed)
    }

    /// The luma of a pixel.
    fn luma(pixel: [f32; 4]) -> f32 {
        0.2627 * pixel[0] + 0.678 * pixel[1] + 0.0593 * pixel[2]
    }

    #[test]
    fn a_beauty_layer_of_no_value_changes_nothing() {
        let (analysis, source) = one_face();
        let layer = plain(Some(Hash(KEY.into())));
        let (drawn, changed) = drawn(&analysis, &layer, &source);
        assert!(!changed);
        assert_eq!(drawn, source);
    }

    #[test]
    fn smoothing_changes_the_skin_of_a_face_and_nothing_far_from_it() {
        let (analysis, source) = one_face();
        let layer = Beauty {
            smoothing: 0.6,
            ..plain(Some(Hash(KEY.into())))
        };
        let (drawn, changed) = drawn(&analysis, &layer, &source);
        assert!(changed);
        // A corner of the picture, far from the face, is as it was.
        assert_eq!(drawn.at(2, 2), source.at(2, 2));
        assert_eq!(drawn.at(397, 397), source.at(397, 397));
        // Of the cheeks' skin, most pixels changed.
        let (mut skin_pixels, mut changed_pixels) = (0, 0);
        for y in 200..240 {
            for x in 140..170 {
                skin_pixels += 1;
                if drawn.at(x, y) != source.at(x, y) {
                    changed_pixels += 1;
                }
            }
        }
        assert!(
            changed_pixels * 10 > skin_pixels * 3,
            "{changed_pixels} of {skin_pixels}"
        );
    }

    #[test]
    fn a_face_that_is_off_is_left_as_it_is() {
        let faces = vec![
            face("f1", [200.0, 200.0], 160.0),
            face("f2", [600.0, 200.0], 160.0),
        ];
        let source = picture((800, 400), &faces);
        let analysis = analysis((800, 400), faces);
        let layer = Beauty {
            smoothing: 0.6,
            brighten: 0.3,
            faces: vec![FaceBeauty {
                face: "f2".into(),
                off: true,
                smoothing: None,
                brighten: None,
                eyes: None,
                teeth: None,
            }],
            ..plain(Some(Hash(KEY.into())))
        };
        let (drawn, changed) = drawn(&analysis, &layer, &source);
        assert!(changed);
        for y in 80..330 {
            for x in 480..720 {
                assert_eq!(drawn.at(x, y), source.at(x, y), "at {x}, {y}");
            }
        }
        assert_ne!(drawn.at(160, 220), source.at(160, 220));
    }

    #[test]
    fn an_analysis_of_another_key_draws_nothing() {
        let (analysis, source) = one_face();
        let layer = Beauty {
            smoothing: 0.6,
            brighten: 0.3,
            ..plain(Some(Hash(KEY.into())))
        };
        let store = Store::in_memory();
        let of = Analysed {
            store: &store,
            analysis: &analysis,
            key: Some("another"),
        };
        let mut c = source.clone();
        let mut below = |_: Rect, _: u32| -> Result<Plane<[f32; 4]>, Fault> {
            Err(Fault::params("nothing is drawn"))
        };
        let changed =
            beautify(&of, &layer, &mut c, Rect::of_size(400, 400), 0, &mut below).unwrap();
        assert!(!changed);
        assert_eq!(c, source);
    }

    #[test]
    fn a_part_drawn_alone_is_that_part_of_the_whole() {
        let (analysis, source) = one_face();
        let layer = Beauty {
            smoothing: 0.5,
            brighten: 0.2,
            eyes: 0.4,
            teeth: 0.4,
            ..plain(Some(Hash(KEY.into())))
        };
        let (whole, _) = drawn(&analysis, &layer, &source);
        // A part that cuts through the face.
        let part = Rect::new(120, 150, 260, 330);
        let everything = Rect::of_size(400, 400);
        let store = Store::in_memory();
        let of = Analysed {
            store: &store,
            analysis: &analysis,
            key: Some(KEY),
        };
        let mut c = crop(&source, everything, part);
        let mut below = |wanted: Rect, level: u32| -> Result<Plane<[f32; 4]>, Fault> {
            assert_eq!(level, 0);
            Ok(crop(&source, everything, wanted))
        };
        beautify(&of, &layer, &mut c, part, 0, &mut below).unwrap();
        assert_eq!(c, crop(&whole, everything, part));
    }

    #[test]
    fn the_sclera_mask_leaves_a_red_region_out() {
        let face = face("f1", [400.0, 400.0], 400.0);
        // The right eye is about (320, 360); the plane is 200 × 200 about it.
        let placing = Placing {
            origin: (220, 260),
            level: 0,
        };
        let size = (200, 200);
        let eye = samples::outline(&face, &looped(&mesh::RIGHT_EYE, 9));
        let iris = point(&face, mesh::RIGHT_IRIS[0]);
        let mut rgba = Plane::new(size.0, size.1, [0.0_f32; 4]);
        for row in 0..size.1 {
            for column in 0..size.0 {
                let at = placing.picture_of([f64::from(column) + 0.5, f64::from(row) + 0.5]);
                let colour = if contains(&eye, at) {
                    if at[1] < iris[1] {
                        [0.75, 0.74, 0.73]
                    } else {
                        [0.5, 0.08, 0.08]
                    }
                } else {
                    skin(at[0], at[1])
                };
                *rgba.at_mut(column, row) = [colour[0], colour[1], colour[2], 1.0];
            }
        }
        let lab = oklab::of_premultiplied(&rgba);
        let shapes = Shapes {
            face: &face,
            placing,
            size,
        };
        let made = Eye::of(&shapes, &lab, &mesh::RIGHT_EYE, &mesh::RIGHT_IRIS).unwrap();
        let (mut white_sum, mut white_count, mut red_sum, mut red_count) = (0.0, 0, 0.0, 0);
        for row in 0..size.1 {
            for column in 0..size.0 {
                let at = placing.picture_of([f64::from(column) + 0.5, f64::from(row) + 0.5]);
                // Within the outline, 3 pixels from its edge and away from the iris.
                let within =
                    contains(&eye, [at[0], at[1] - 3.0]) && contains(&eye, [at[0], at[1] + 3.0]);
                if !within || distance(at, iris) < 0.06 * face.width {
                    continue;
                }
                let value = f64::from(made.sclera.at(column, row));
                if at[1] < iris[1] - 3.0 {
                    white_sum += value;
                    white_count += 1;
                } else if at[1] > iris[1] + 3.0 {
                    red_sum += value;
                    red_count += 1;
                }
            }
        }
        assert!(white_count > 0 && red_count > 0);
        let white = white_sum / f64::from(white_count);
        let red = red_sum / f64::from(red_count);
        assert!(white > 0.5, "the white is kept by {white}");
        assert!(red < 0.1, "the red is kept by {red}");
    }

    #[test]
    fn a_spot_is_healed_from_the_skin_about_it() {
        let faces = vec![face("f1", [200.0, 200.0], 160.0)];
        let clean = picture((400, 400), &faces);
        let analysis = analysis((400, 400), faces);
        // A dark spot of radius 4 on the right cheek.
        let (sx, sy) = (155.0, 222.0);
        let mut spotted = clean.clone();
        for y in 210..235 {
            for x in 143..168 {
                let at = [f64::from(x) + 0.5, f64::from(y) + 0.5];
                if distance(at, [sx, sy]) < 4.0 {
                    let pixel = spotted.at_mut(x, y);
                    for value in pixel.iter_mut().take(3) {
                        *value *= 0.6;
                    }
                }
            }
        }
        let layer = Beauty {
            spots: vec![Spot {
                x: sx,
                y: sy,
                radius: 5.0,
            }],
            ..plain(Some(Hash(KEY.into())))
        };
        let (healed, changed) = drawn(&analysis, &layer, &spotted);
        assert!(changed);
        let (x, y) = (sx as u32, sy as u32);
        let before = (luma(spotted.at(x, y)) - luma(clean.at(x, y))).abs();
        let after = (luma(healed.at(x, y)) - luma(clean.at(x, y))).abs();
        assert!(after < 0.35 * before, "{after} of {before} is left");
    }

    #[test]
    fn a_face_too_large_for_one_plane_is_worked_out_coarser_over_the_same_pixels() {
        let bounds = [100.0, 200.0, 4100.0, 5200.0];
        let span = Span::of(bounds, 0, (6000, 6000)).unwrap();
        assert_eq!(span.coarser, 2);
        assert_eq!(span.level, 2);
        assert_eq!(span.coarse, Rect::new(25, 50, 1025, 1300));
        assert_eq!(span.fine, Rect::new(100, 200, 4100, 5200));
        let small = Span::of([10.0, 10.0, 90.0, 90.0], 1, (6000, 6000)).unwrap();
        assert_eq!(small.coarser, 0);
        assert_eq!(small.fine, Rect::new(5, 5, 45, 45));
    }

    #[test]
    fn an_outline_of_the_mesh_is_made_a_loop() {
        assert_eq!(
            looped(&mesh::RIGHT_EYE, 9),
            vec![33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246]
        );
        assert_eq!(
            looped(&mesh::LEFT_BROW, 5),
            vec![276, 283, 282, 295, 285, 336, 296, 334, 293, 300]
        );
    }
}
