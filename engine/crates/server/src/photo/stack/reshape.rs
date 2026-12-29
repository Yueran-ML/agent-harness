//! The field of a reshape layer (photo spec §13.4, BE2): the backward map `u(x) = x + D(x)` of its
//! eyes, face, chin and body over the whole picture, at the corners of cells of `FIELD_CELL`
//! picture pixels, made by `clavilux_warp::reshape::field` from the analysis of the picture and
//! the layer's settings, with what its checks found: the straight lines about the body that the
//! warp bends (`bent`, §13.4.4) and the faces of other people in the band of the legs
//! (`legs_faces`, §13.4.5). The stack warps the composite below the layer by it, its displacement
//! scaled by the layer's opacity and mask (§6.2).
//!
//! The legs are not in it: the stack stretches the composite after its last layer below the grade
//! layer by the legs map, from the layer's `legs` and `band` alone (§6.7).
//!
//! The reshapers see the picture where they look for straight lines (the frames of glasses about
//! an eye, §13.4.1; the lines about a body, protection level 2): its background, as the version
//! makes it (camera raw developed, lens corrected), in grey, read through the drawer's still
//! library at the level that each asks for. A field is kept by the layer's settings and its
//! analysis, whose hash tells the picture (its key holds everything that moves its pixels), the
//! last few, one made without a mask until every mask can be read; one of no analysis, of one that
//! cannot be read, or of one of another picture than the version's now, is none (§6.4 item 6).

use std::sync::{Arc, Mutex, PoisonError};

use clavilux_media::{photo, NativePicture};
use clavilux_model::beauty::Reshape;
use clavilux_model::layers::Hash;
use clavilux_model::photo_analysis::{Analysis, Person};
use clavilux_model::{Look, Media};
use clavilux_pixels::{read_r8, Digest, Format, Plane, Rect, Store};
use clavilux_warp::reshape::{self, legs, Grey, Own, Pictures, Scene, Settings};
use clavilux_warp::{samples, Field, CELL};

use super::beauty::analysis_of;
use super::{cache, StackParts};
use crate::photo::still::{Library, Wanted};
use crate::rpc::Fault;

/// How many fields are kept.
const FIELDS_KEPT: usize = 4;

/// The finest level that the grey of the picture is read at for a scale of a picture pixel and
/// less: the coarsest of them.
const COARSEST_GREY: u32 = 16;

/// The luma of Rec.2020, of the linear light of the picture.
const LUMA: [f32; 3] = [0.2627, 0.6780, 0.0593];

/// The fields made last, by the layer that they are of (its analysis and its settings).
static FIELDS: Mutex<Vec<(Reshape, Made)>> = Mutex::new(Vec::new());

/// A field as it was made.
#[derive(Clone)]
struct Made {
    /// None where its layer moves nothing and has nothing to tell.
    field: Option<Arc<ReshapeField>>,
    /// Whether every mask that it is made by could be read.
    whole: bool,
}

/// The field of a reshape layer over the whole picture, and what its checks found.
#[derive(Clone, Debug, PartialEq)]
pub struct ReshapeField {
    /// The backward map of the eyes, the face, the chin and the body: displacements in picture
    /// pixels at the corners of cells of `FIELD_CELL` picture pixels.
    pub field: Field,
    /// The straight lines about the body that its warp bends by more than 1 % of their length.
    pub bent: u32,
    /// The faces of other people inside the band that the legs are stretched over.
    pub legs_faces: u32,
    /// Per-face constraints in analysis order.
    pub faces: Vec<reshape::Done>,
    /// Fraction applied, or none when no adjustment was requested.
    pub body: Option<f64>,
}

/// The last reshape checked by this drawer, including a missing or mismatched analysis.
/// Pointer mapping borrows its field; only drawing or starting a stroke prepares it.
pub(crate) struct Ready {
    key: String,
    picture: Option<String>,
    field: Option<Arc<ReshapeField>>,
}

impl Ready {
    /// The field of these settings and this picture, if the last preparation drew one.
    pub(crate) fn field(
        &self,
        project: &clavilux_model::Project,
        photo: &str,
        layer: &Reshape,
    ) -> Option<&Field> {
        (self.key == cache::reshape_key(layer)
            && self.picture == crate::photo::store::analysis_key(project, photo))
        .then_some(self.field.as_deref())
        .flatten()
        .map(|made| &made.field)
    }
}

/// The field of reshape layer `layer` over the whole picture (cell 4, corner samples), and what
/// its checks found (§13.4.4, §13.4.5); none where it has no analysis of this picture, or moves
/// nothing and has nothing to tell.
///
/// # Errors
/// None: a field that cannot be made is none, and the picture warps by nothing.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the stack's signature (§6.4): what cannot be read draws nothing, it is no fault"
)]
pub fn field(
    parts: &mut StackParts<'_>,
    layer: &Reshape,
) -> Result<Option<Arc<ReshapeField>>, Fault> {
    let field = prepared(parts, layer);
    parts.drawer.reshape = Some(Ready {
        key: cache::reshape_key(layer),
        picture: crate::photo::store::analysis_key(parts.project, parts.photo),
        field: field.clone(),
    });
    Ok(field)
}

/// Reuse the drawing cache, or prepare its field once from the existing analysis.
fn prepared(parts: &StackParts<'_>, layer: &Reshape) -> Option<Arc<ReshapeField>> {
    let analysis = layer
        .analysis
        .as_ref()
        .and_then(|hash| analysis_of(parts.store, hash))?;
    let key = crate::photo::store::analysis_key(parts.project, parts.photo);
    if key.as_deref() != Some(analysis.key.as_str()) {
        return None;
    }
    let kept = kept(layer);
    let whole = kept.as_ref().is_some_and(|made| made.whole)
        || masks(&analysis, layer)
            .into_iter()
            .all(|hash| cache::readable(parts.store, hash));
    // One made without a mask is made again once every mask can be read.
    if let Some(made) = kept.filter(|made| made.whole == whole) {
        return made.field;
    }
    let mut pictures = Background::of(parts);
    let field = reshaped(parts.store, &analysis, layer, &mut pictures).map(Arc::new);
    keep(
        layer,
        Made {
            field: field.clone(),
            whole,
        },
    );
    field
}

/// The field of `layer` made from `analysis` (its masks read from `store`, the grey of the
/// picture from `pictures`); none where it moves nothing and has nothing to tell.
#[must_use]
pub(crate) fn reshaped(
    store: &Store,
    analysis: &Analysis,
    layer: &Reshape,
    pictures: &mut dyn Pictures,
) -> Option<ReshapeField> {
    let legs_faces = legs_faces(analysis, layer);
    let picture = (analysis.picture[0], analysis.picture[1]);
    let (field, bent, faces, body) = if moves(layer) {
        let scene = scene_of(store, analysis, layer);
        let made = reshape::field(&scene, &settings_of(analysis, layer), pictures);
        let body = (layer.body > 0.0).then_some(if made.body_found { made.body } else { 0.0 });
        (made.field, made.bent, made.faces, body)
    } else {
        (Field::zero(picture, CELL), 0, Vec::new(), None)
    };
    if field.is_zero() && bent == 0 && legs_faces == 0 && faces.is_empty() && body.is_none() {
        return None;
    }
    Some(ReshapeField {
        field,
        bent,
        legs_faces,
        faces,
        body,
    })
}

/// Whether `layer` reshapes anything that is a field: its eyes, its face, its chin or its body,
/// or a face's own eyes, slimming or chin.
#[must_use]
pub(crate) fn moves(layer: &Reshape) -> bool {
    let set = |value: f64| value.abs() > 0.0;
    set(layer.eyes)
        || set(layer.face)
        || set(layer.chin)
        || set(layer.body)
        || layer.faces.iter().any(|face| {
            !face.off
                && [face.eyes, face.face_slim, face.chin]
                    .into_iter()
                    .flatten()
                    .any(set)
        })
}

/// The values of the sliders and controls of `layer`, as the reshapers take them, the person
/// by its place among the people of `analysis`.
fn settings_of(analysis: &Analysis, layer: &Reshape) -> Settings {
    Settings {
        eyes: layer.eyes,
        face: layer.face,
        chin: layer.chin,
        body: layer.body,
        protect: layer.protect,
        all_faces: layer.all_faces,
        person: layer
            .person
            .as_ref()
            .and_then(|id| analysis.people.iter().position(|person| &person.id == id)),
    }
}

/// The masks of `analysis` that the field of `layer` is made by, as `scene_of` reads them: none
/// where it moves nothing.
#[must_use]
pub(super) fn masks<'a>(analysis: &'a Analysis, layer: &Reshape) -> Vec<&'a Hash> {
    if !moves(layer) {
        return Vec::new();
    }
    let mut masks: Vec<&Hash> = analysis
        .people
        .iter()
        .filter_map(|person| person.mask.as_ref())
        .collect();
    if let Some(parts) = &analysis.parts {
        masks.extend([&parts.background, &parts.face_skin]);
    }
    masks
}

/// What the reshapers see of the picture of `analysis`: its faces, each with what it has of its
/// own in `layer`, its people with their masks, and its background and face skin.
fn scene_of(store: &Store, analysis: &Analysis, layer: &Reshape) -> Scene {
    let picture = (analysis.picture[0], analysis.picture[1]);
    let faces = analysis
        .faces
        .iter()
        .map(|face| reshape::Face {
            landmarks: face.landmarks.clone(),
            score: face.score,
            presence: face.presence,
            yaw: face.yaw,
            pitch: face.pitch,
            subject: face.subject,
            own: own_of(layer, &face.id),
        })
        .collect();
    let people = analysis
        .people
        .iter()
        .map(|person| reshape::Person {
            keypoints: person.keypoints.clone(),
            mask: person
                .mask
                .as_ref()
                .and_then(|hash| corners(store, hash, picture)),
        })
        .collect();
    let parts = analysis.parts.as_ref();
    Scene {
        picture,
        faces,
        people,
        background: parts.and_then(|parts| corners(store, &parts.background, picture)),
        face_skin: parts.and_then(|parts| corners(store, &parts.face_skin, picture)),
    }
}

/// What face `face` has of its own in `layer`: none where it takes the layer's.
fn own_of(layer: &Reshape, face: &str) -> Own {
    layer
        .faces
        .iter()
        .find(|shape| shape.face == face)
        .map_or_else(Own::default, |shape| Own {
            off: shape.off,
            eyes: shape.eyes,
            face: shape.face_slim,
            chin: shape.chin,
        })
}

/// The samples of the `r8` set `hash` of cells of `CELL` picture pixels over a picture of
/// `picture` pixels (its corner samples, as the reshapers read masks); none where it cannot be
/// read or is not such a set.
fn corners(store: &Store, hash: &Hash, picture: (u32, u32)) -> Option<Plane<u8>> {
    let digest = Digest::parse(&hash.0)?;
    let set = store.set(&digest).ok()?;
    let (columns, rows) = samples(picture, CELL);
    let fits =
        set.format == Format::R8 && set.cell == CELL && set.width == columns && set.height == rows;
    if !fits {
        return None;
    }
    read_r8(store, &set, Rect::of_size(columns, rows), 0).ok()
}

/// The faces of other people than the one whose legs `layer` stretches that lie in the band of
/// the legs (`legs_faces`, §13.4.5): none where the legs stretch nothing. A face is the person's
/// own where the middle of its rectangle lies in the person's.
fn legs_faces(analysis: &Analysis, layer: &Reshape) -> u32 {
    let Some(band) = layer.band.filter(|_| layer.grow() > 0) else {
        return 0;
    };
    let person = layer
        .person
        .as_deref()
        .and_then(|id| analysis.person(id))
        .or_else(|| largest(analysis));
    let count = analysis
        .faces
        .iter()
        .filter(|face| !person.is_some_and(|person| owns(person, face.rect)))
        .filter(|face| legs::crosses(band, upright_rect(analysis, face.rect)))
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The largest person of `analysis`, as `band_of` takes it where none is named.
fn largest(analysis: &Analysis) -> Option<&Person> {
    let area = |person: &Person| person.rect[2] * person.rect[3];
    analysis.people.iter().reduce(|largest, next| {
        if area(next) > area(largest) {
            next
        } else {
            largest
        }
    })
}

/// Whether the face of rectangle `face` (picture pixels) is the person's own.
fn owns(person: &Person, face: [f64; 4]) -> bool {
    let (x, y) = (face[0] + face[2] / 2.0, face[1] + face[3] / 2.0);
    let [left, top, width, height] = person.rect;
    (left..=left + width).contains(&x) && (top..=top + height).contains(&y)
}

/// The rectangle `[x, y, width, height]` of the upright picture analysed that holds rectangle
/// `rect` of the picture as it is stored.
#[allow(
    clippy::similar_names,
    reason = "the corners of a rectangle, by their axes"
)]
fn upright_rect(analysis: &Analysis, rect: [f64; 4]) -> [f64; 4] {
    let [x, y, width, height] = rect;
    let corners = [
        [x, y],
        [x + width, y],
        [x, y + height],
        [x + width, y + height],
    ]
    .map(|corner| analysis.upright_of(corner));
    let (mut x0, mut y0) = (f64::INFINITY, f64::INFINITY);
    let (mut x1, mut y1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for [cx, cy] in corners {
        x0 = x0.min(cx);
        y0 = y0.min(cy);
        x1 = x1.max(cx);
        y1 = y1.max(cy);
    }
    [x0, y0, x1 - x0, y1 - y0]
}

/// The field kept of `layer`, where there is one.
fn kept(layer: &Reshape) -> Option<Made> {
    let fields = FIELDS.lock().unwrap_or_else(PoisonError::into_inner);
    fields
        .iter()
        .find(|(of, _)| of == layer)
        .map(|(_, field)| field.clone())
}

/// `made` kept as the field of `layer`, the last few.
fn keep(layer: &Reshape, made: Made) {
    let mut fields = FIELDS.lock().unwrap_or_else(PoisonError::into_inner);
    fields.retain(|(of, _)| of != layer);
    fields.push((layer.clone(), made));
    if fields.len() > FIELDS_KEPT {
        fields.remove(0);
    }
}

/// The background of the version whose stack is drawn, in grey, as the reshapers ask for it: its
/// picture through the drawer's still library at the level that a scale needs, its lens
/// corrections done (on the processor), its alpha left.
struct Background<'a> {
    library: &'a Library,
    media: Option<&'a Media>,
    look: &'a Look,
}

impl<'a> Background<'a> {
    fn of(parts: &'a StackParts<'_>) -> Background<'a> {
        let media = crate::photo::draw::photo_of(parts.project, parts.photo)
            .ok()
            .map(|(_, media)| media);
        Background {
            library: parts.drawer.library(),
            media,
            look: parts.look,
        }
    }
}

impl Pictures for Background<'_> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::similar_names,
        reason = "pixels of a level, held within it, the corners of a rectangle by their axes"
    )]
    fn grey(&mut self, rect: [f64; 4], scale: f64) -> Option<Grey> {
        let media = self.media?;
        if !scale.is_finite() || scale <= 0.0 || rect.iter().any(|value| !value.is_finite()) {
            return None;
        }
        let wanted = level_for(scale);
        let picture = self
            .library
            .picture(&Wanted {
                media,
                raw: self.look.raw.as_ref(),
                level: wanted,
                draft: false,
            })
            .ok()?;
        let still = picture.still;
        let level = wanted.clamp(still.finest(), still.coarsest());
        let of = still.level(level);
        let step = f64::from(1_u32 << level.min(30));
        let x0 = (rect[0] / step).floor().clamp(0.0, f64::from(of.width)) as u32;
        let y0 = (rect[1] / step).floor().clamp(0.0, f64::from(of.height)) as u32;
        let x1 = ((rect[0] + rect[2]) / step)
            .ceil()
            .clamp(0.0, f64::from(of.width)) as u32;
        let y1 = ((rect[1] + rect[3]) / step)
            .ceil()
            .clamp(0.0, f64::from(of.height)) as u32;
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let source = [x0, y0, x1, y1];
        let part = match crate::photo::lens::correction(media, &still, self.look) {
            Some(correction) => {
                crate::photo::lens::corrected_part(&still, level, source, false, &correction)
            }
            None => still.part(level, source, false),
        };
        let mut read = Grey {
            plane: grey_of(&part),
            origin: [f64::from(x0) * step, f64::from(y0) * step],
            scale: 1.0 / step,
        };
        read.grey(rect, scale)
    }
}

/// The finest level of a pyramid whose pixels are at least `scale` of a picture pixel: 0 for a
/// scale of 1 and more, the level of the next halving below it else.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a level from 0 to 16"
)]
fn level_for(scale: f64) -> u32 {
    let level = (1.0 / scale).log2().floor();
    if level.is_nan() || level <= 0.0 {
        0
    } else {
        (level as u32).min(COARSEST_GREY)
    }
}

/// The grey (0 black, 1 white) of a part of a picture of R, G, B and alpha of half floats, linear
/// Rec.2020: its luma, held to 0..=1 and encoded as sRGB encodes, so that the edges that lines are
/// found by are of what is seen.
fn grey_of(part: &NativePicture) -> Plane<f32> {
    let (width, height) = (part.width, part.height);
    let mut plane = Plane::new(width, height, 0.0_f32);
    for row in 0..height {
        let line = &part.luma[row as usize * part.luma_stride..];
        for column in 0..width {
            let at = column as usize * 8;
            let channel = |index: usize| {
                let bytes = [line[at + 2 * index], line[at + 2 * index + 1]];
                photo::float_of_half(u16::from_le_bytes(bytes))
            };
            let luma = LUMA[0] * channel(0) + LUMA[1] * channel(1) + LUMA[2] * channel(2);
            *plane.at_mut(column, row) = encoded(luma);
        }
    }
    plane
}

/// Linear light held to 0..=1, encoded by the transfer of sRGB.
fn encoded(linear: f32) -> f32 {
    let value = if linear.is_nan() {
        0.0
    } else {
        linear.clamp(0.0, 1.0)
    };
    if value <= 0.003_130_8 {
        12.92 * value
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    //! Guessed bounds of these tests (none has been run yet), in one place:
    //!
    //! | test | bound | guess |
    //! |---|---|---|
    //! | the eyes reshape magnifies the planted eye centre | the share of `1 − 1/M` that a point near the centre moves by | 0.7 to 1.1 of `(1 − ρ)²` |
    //! | a frame line beside it halves that | the share of the enlargement left | 0.35 to 0.65 |

    use clavilux_model::beauty::{FaceShape, Style};
    use clavilux_model::photo_analysis::mesh;
    use clavilux_pixels::TileSet;

    use super::super::beauty::samples::{analysis, face, KEY};
    use super::*;

    /// A grey picture of `size` pixels, all mid grey, at its own scale.
    fn grey(size: (u32, u32)) -> Grey {
        Grey {
            plane: Plane::new(size.0, size.1, 0.6),
            origin: [0.0, 0.0],
            scale: 1.0,
        }
    }

    /// A reshape layer of the eyes alone, at `eyes`, of an analysis.
    fn eyes_only(eyes: f64) -> Reshape {
        Reshape {
            eyes,
            face: 0.0,
            analysis: Some(Hash(KEY.into())),
            ..Reshape::styled(Style::Natural, 1.0)
        }
    }

    /// How far the point `by` to the outer side of the right eye's centre is moved, as a share of
    /// its distance.
    fn moved(made: &ReshapeField, centre: [f64; 2], by: f64) -> f64 {
        let at = [centre[0] - by, centre[1]];
        let displacement = made.field.at(at[0], at[1]);
        displacement[0].hypot(displacement[1]) / by
    }

    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "pixels of the picture made up"
    )]
    fn the_eyes_reshape_magnifies_the_eye_centre_and_a_frame_line_beside_it_halves_that() {
        let store = Store::in_memory();
        // A face of width 400 about (500, 500): its right eye about (420, 460), 80 wide.
        let made_face = face("f1", [500.0, 500.0], 400.0);
        let centre = [
            made_face.landmarks[mesh::RIGHT_IRIS[0]][0],
            made_face.landmarks[mesh::RIGHT_IRIS[0]][1],
        ];
        let analysis = analysis((1000, 1000), vec![made_face]);
        let layer = eyes_only(1.0);
        let plain = reshaped(&store, &analysis, &layer, &mut grey((1000, 1000))).unwrap();
        // At 8 pixels from the centre along the eye (ρ = 0.1 of an eye 80 wide), the backward map
        // takes the point (1 − 1/M)·(1 − ρ)² nearer the centre, M = 1.15.
        let expected = (1.0 - 1.0 / 1.15) * 0.9 * 0.9;
        let share = moved(&plain, centre, 8.0);
        assert!(
            share > 0.7 * expected && share < 1.1 * expected,
            "moved by {share} of its distance, not about {expected}"
        );
        // A dark line under the eye, on the ring from 1.0 to 1.6 of its ellipse and as long as
        // 1.5 eye widths: the frame of glasses.
        let mut framed = grey((1000, 1000));
        let below = (centre[1] + 70.0) as u32;
        for y in below..below + 3 {
            for x in (centre[0] - 60.0) as u32..(centre[0] + 60.0) as u32 {
                *framed.plane.at_mut(x, y) = 0.05;
            }
        }
        let glasses = reshaped(&store, &analysis, &layer, &mut framed).unwrap();
        let left = moved(&glasses, centre, 8.0) / share;
        assert!(
            (0.35..0.65).contains(&left),
            "the frame leaves {left} of the enlargement"
        );
    }

    #[test]
    fn a_reshape_layer_of_no_value_moves_nothing() {
        let store = Store::in_memory();
        let analysis = analysis((1000, 1000), vec![face("f1", [500.0, 500.0], 400.0)]);
        let layer = eyes_only(0.0);
        assert_eq!(
            reshaped(&store, &analysis, &layer, &mut grey((1000, 1000))),
            None
        );
    }

    #[test]
    fn a_face_turned_off_is_not_reshaped() {
        let store = Store::in_memory();
        let analysis = analysis((1000, 1000), vec![face("f1", [500.0, 500.0], 400.0)]);
        let layer = Reshape {
            faces: vec![FaceShape {
                face: "f1".into(),
                off: true,
                eyes: None,
                face_slim: None,
                chin: None,
            }],
            ..eyes_only(1.0)
        };
        let made = reshaped(&store, &analysis, &layer, &mut grey((1000, 1000)));
        assert!(made.is_none_or(|made| made.field.is_zero()));
    }

    #[test]
    fn a_field_made_without_a_mask_is_kept_until_the_mask_can_be_read() {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        let size = (1000, 1000);
        crate::photo::tests::png(&path, size.0, size.1, |_, _| [128, 128, 128]);
        let project = crate::photo::tests::project(&path, size, 0, false);
        // A person whose mask is not there yet.
        let mask = TileSet::over_picture(Format::R8, size, CELL);
        let person = Person {
            id: "b1".into(),
            score: 0.9,
            rect: [300.0, 150.0, 400.0, 800.0],
            keypoints: vec![[0.0, 0.0, 0.0, 0.0]; 33],
            mask: Some(Hash(mask.digest().hex())),
        };
        let made = Analysis {
            key: crate::photo::store::analysis_key(&project, "p1").unwrap(),
            people: vec![person],
            ..analysis(size, vec![face("f1", [500.0, 500.0], 400.0)])
        };
        let store = Store::in_memory();
        let json = serde_json::to_vec(&made).unwrap();
        let layer = Reshape {
            analysis: Some(Hash(store.put_analysis(&json).unwrap().hex())),
            ..eyes_only(1.0)
        };
        let mut drawer = crate::photo::tests::drawer(gpu, dir.path());
        let mut parts = StackParts {
            store: &store,
            drawer: &mut drawer,
            project: &project,
            photo: "p1",
            look: project.photos[0].current().unwrap(),
        };
        let mut now = || field(&mut parts, &layer).unwrap().unwrap();
        let without = now();
        assert!(Arc::ptr_eq(&without, &now()));
        store.put_set(&mask).unwrap();
        let with = now();
        assert!(!Arc::ptr_eq(&without, &with));
        assert!(Arc::ptr_eq(&with, &now()));
    }

    #[test]
    fn the_faces_of_others_in_the_band_of_the_legs_are_counted() {
        let mut made = analysis(
            (1000, 2000),
            vec![
                face("f1", [500.0, 300.0], 200.0),
                face("f2", [800.0, 1300.0], 120.0),
            ],
        );
        made.people = vec![Person {
            id: "b1".into(),
            score: 0.9,
            rect: [300.0, 150.0, 400.0, 1800.0],
            keypoints: vec![[0.0, 0.0, 0.0, 0.0]; 33],
            mask: None,
        }];
        let layer = Reshape {
            legs: 1.0,
            band: Some([1000.0, 1800.0]),
            ..eyes_only(0.0)
        };
        // f1 is the person's own and above the band; f2, another's, lies in it.
        assert_eq!(legs_faces(&made, &layer), 1);
        let still = Reshape {
            legs: 0.0,
            ..layer.clone()
        };
        assert_eq!(legs_faces(&made, &still), 0);
        let found = reshaped(&Store::in_memory(), &made, &layer, &mut grey((1000, 2000)));
        assert_eq!(found.map(|found| found.legs_faces), Some(1));
    }

    #[test]
    fn a_scale_is_read_from_the_finest_level_that_is_as_fine() {
        assert_eq!(level_for(1.0), 0);
        assert_eq!(level_for(0.6), 0);
        assert_eq!(level_for(0.5), 1);
        assert_eq!(level_for(0.25), 2);
        assert_eq!(level_for(0.2), 2);
        assert_eq!(level_for(1e-9), COARSEST_GREY);
    }
}
