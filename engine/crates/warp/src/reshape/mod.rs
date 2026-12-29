//! The automatic reshaping of a reshape layer (BE2, §13.3 and §13.4): its field over the whole
//! picture, at cells of [`CELL`] picture pixels (corner samples), made from the
//! points of an analysis and the values of its sliders, and the rows of its longer legs
//! ([`legs`]).
//!
//! The reshapers are backward maps `u(x) = x + D(x)` of their own: the eyes enlarged in an
//! ellipse each ([`eyes`]), the jaw drawn in ([`face`]), the chin made longer or shorter
//! ([`chin`]), and the waist, the upper arms and the thighs slimmed ([`body`]) with the
//! background about the body protected ([`protect`]). Of a face, they are put together in the
//! order body, face, chin, eyes, the eyes' map taken first in the backward map; the faces and
//! the body, which do not meet, are summed. The rules that they share (§13.3):
//!
//! - every length is of the face (its width F = |P234 − P454|, its height H = |P10 − P152|, the
//!   distance E between the irises) or of the body (its shoulders' width);
//! - a face's deformation is times `smoothstep(64, 160, F)`, `smoothstep(0.5, 0.8, score)`, the
//!   mesh's presence and `1 − smoothstep(25°, 45°, |yaw|)`; a face that is not a subject gets
//!   none unless every face is reshaped; a face turned off, none;
//! - a face's field reaches no other face's oval (its radii are at most half the distance to
//!   the nearest other oval) and fades out before other people's masks;
//! - a face whose lower half is covered (face skin over less than half of it: a mask, a hand)
//!   gets no slimming and no chin;
//! - where its determinant would fall below [`LEAST`], the whole of a face's (or
//!   the body's) field is scaled down until it does not;
//! - no point moves by more than [`CAP`] of the width of the face nearest it.

pub mod body;
pub mod chin;
pub mod eyes;
pub mod face;
pub mod legs;
pub mod protect;

use crate::falloff::{smoothstep, unit};
use crate::lines::Segment;
use crate::{jacobian, Field, Plane, Window, CELL, LEAST};

/// The points of the face mesh that the reshapers read (`photo_analysis::mesh` of the model,
/// and the corners, lids and loops that they are made of; photo-research-beauty.md §2.2).
pub mod mesh {
    /// The points of a face: 468 of the mesh and 10 of the irises.
    pub const POINTS: usize = 478;
    /// The right eye's contour: its lower lid from the outer corner (33) to the inner (133),
    /// then its upper lid from the outer side to the inner.
    pub const RIGHT_EYE: [usize; 16] = [
        33, 7, 163, 144, 145, 153, 154, 155, 133, 246, 161, 160, 159, 158, 157, 173,
    ];
    /// The left eye's contour, as the right's.
    pub const LEFT_EYE: [usize; 16] = [
        263, 249, 390, 373, 374, 380, 381, 382, 362, 466, 388, 387, 386, 385, 384, 398,
    ];
    /// The right iris, its centre first.
    pub const RIGHT_IRIS: [usize; 5] = [468, 469, 470, 471, 472];
    /// The left iris, its centre first.
    pub const LEFT_IRIS: [usize; 5] = [473, 474, 475, 476, 477];
    /// The outer contour of the lips, round.
    pub const OUTER_LIPS: [usize; 20] = [
        61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185,
    ];
    /// The inner contour of the lips, round.
    pub const INNER_LIPS: [usize; 20] = [
        78, 95, 88, 178, 87, 14, 317, 402, 318, 324, 308, 415, 310, 311, 312, 13, 82, 81, 80, 191,
    ];
    /// The right brow: its lower edge from the outer end, then its upper edge.
    pub const RIGHT_BROW: [usize; 10] = [46, 53, 52, 65, 55, 70, 63, 105, 66, 107];
    /// The left brow, as the right.
    pub const LEFT_BROW: [usize; 10] = [276, 283, 282, 295, 285, 300, 293, 334, 296, 336];
    /// The oval of the face, round from the top of the forehead.
    pub const OVAL: [usize; 36] = [
        10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377,
        152, 148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109,
    ];
    /// The jaw, from the right side (234) through the chin (152) to the left side (454).
    pub const JAW: [usize; 21] = [
        234, 93, 132, 58, 172, 136, 150, 149, 176, 148, 152, 377, 400, 378, 379, 365, 397, 288,
        361, 323, 454,
    ];
    /// The top of the forehead.
    pub const FOREHEAD: usize = 10;
    /// The bottom of the chin.
    pub const CHIN: usize = 152;
    /// The bridge of the nose.
    pub const NOSE_BRIDGE: usize = 168;
    /// The tip of the nose.
    pub const NOSE_TIP: usize = 1;
    /// The right side of the face.
    pub const RIGHT_SIDE: usize = 234;
    /// The left side of the face.
    pub const LEFT_SIDE: usize = 454;
    /// The middle of the upper lip's inner edge.
    pub const UPPER_LIP_MID: usize = 13;
    /// The middle of the lower lip's inner edge.
    pub const LOWER_LIP_MID: usize = 14;
    /// The bottom of the lower lip.
    pub const LOWER_LIP: usize = 17;
    /// The right eye's outer and inner corners.
    pub const RIGHT_CORNERS: [usize; 2] = [33, 133];
    /// The left eye's outer and inner corners.
    pub const LEFT_CORNERS: [usize; 2] = [263, 362];
    /// The middles of the right eye's upper and lower lids.
    pub const RIGHT_LIDS: [usize; 2] = [159, 145];
    /// The middles of the left eye's upper and lower lids.
    pub const LEFT_LIDS: [usize; 2] = [386, 374];
    /// The right eye's contour as a loop: its lower lid, then its upper lid back.
    pub const RIGHT_EYE_LOOP: [usize; 16] = [
        33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246,
    ];
    /// The left eye's contour as a loop.
    pub const LEFT_EYE_LOOP: [usize; 16] = [
        263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466,
    ];
    /// The right brow as a loop: its lower edge, then its upper edge back.
    pub const RIGHT_BROW_LOOP: [usize; 10] = [46, 53, 52, 65, 55, 107, 66, 105, 63, 70];
    /// The left brow as a loop.
    pub const LEFT_BROW_LOOP: [usize; 10] = [276, 283, 282, 295, 285, 336, 296, 334, 293, 300];
    /// The lower half of the face, from the tip of the nose round the jaw below it: where a
    /// mask or a hand would cover the face skin.
    pub const LOWER_FACE: [usize; 18] = [
        1, 132, 58, 172, 136, 150, 149, 176, 148, 152, 377, 400, 378, 379, 365, 397, 288, 361,
    ];
}

/// The keypoints of the pose (the 33 of `BlazePose`) that the reshapers read.
pub mod pose {
    /// The keypoints of a person.
    pub const POINTS: usize = 33;
    /// The nose.
    pub const NOSE: usize = 0;
    /// The left and right shoulders.
    pub const SHOULDERS: [usize; 2] = [11, 12];
    /// The left and right elbows.
    pub const ELBOWS: [usize; 2] = [13, 14];
    /// The left and right hips.
    pub const HIPS: [usize; 2] = [23, 24];
    /// The left and right knees.
    pub const KNEES: [usize; 2] = [25, 26];
    /// The left and right ankles.
    pub const ANKLES: [usize; 2] = [27, 28];
    /// The left and right heels.
    pub const HEELS: [usize; 2] = [29, 30];
    /// The left and right tips of the feet.
    pub const TOES: [usize; 2] = [31, 32];
}

/// The most that the reshaping moves any point, over the width of the face nearest it.
pub const CAP: f64 = 0.08;

/// The least visibility of a keypoint that is used.
pub const VISIBLE: f64 = 0.5;

/// A face of an analysis, as the reshapers take it.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    /// Its 478 points ([`mesh::POINTS`]): x, y in picture pixels, z the relative depth.
    pub landmarks: Vec<[f64; 3]>,
    /// How sure its detection is, 0 to 1.
    pub score: f64,
    /// The mesh's presence of a face, 0 to 1.
    pub presence: f64,
    /// How it is turned, degrees.
    pub yaw: f64,
    /// How it is tilted up or down, degrees.
    pub pitch: f64,
    /// Whether it is one of the subjects (at least 0.4 of the widest face's width).
    pub subject: bool,
    /// What it has of its own.
    pub own: Own,
}

/// What a face has of its own (`FaceShape` of the model): none where it takes the layer's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Own {
    /// Whether it is reshaped not at all.
    pub off: bool,
    /// Its eyes' slider, 0 to 1 (0 for a face that wears glasses).
    pub eyes: Option<f64>,
    /// Its slimming's slider, 0 to 1.
    pub face: Option<f64>,
    /// Its chin's slider, −1 to 1.
    pub chin: Option<f64>,
}

/// A person of an analysis.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    /// Its 33 keypoints ([`pose::POINTS`]): x, y in picture pixels, visibility and presence.
    pub keypoints: Vec<[f64; 4]>,
    /// Its mask, 0 to 255, at the corner samples of the field's cells.
    pub mask: Option<Plane<u8>>,
}

/// What the reshapers see of a picture: its size, its faces and people (the largest person
/// first, as the analysis sorts them), and the parts that the multiclass model found, each 0 to
/// 255 at the corner samples of the field's cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// The picture's size, pixels.
    pub picture: (u32, u32),
    /// Its faces.
    pub faces: Vec<Face>,
    /// Its people.
    pub people: Vec<Person>,
    /// Where it is background.
    pub background: Option<Plane<u8>>,
    /// Where it is the skin of a face.
    pub face_skin: Option<Plane<u8>>,
}

/// The values of a reshape layer's sliders and its controls, as shares (`Reshape` of the model
/// without its legs, which are [`legs`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The eyes, 0 to 1 (an enlargement of 1 + 0.15·v at the centre).
    pub eyes: f64,
    /// The slimming of the face, 0 to 1 (5 % of its width each side at 1).
    pub face: f64,
    /// The chin, −1 to 1 (5 % of the face's height at either end).
    pub chin: f64,
    /// The waist, the upper arms and the thighs, 0 to 1 (12 % slimmer at 1).
    pub body: f64,
    /// The protection of the background: [`protect::BAND`] or [`protect::LINES`].
    pub protect: u8,
    /// Whether every face is reshaped, not the subjects alone.
    pub all_faces: bool,
    /// The person whose body is reshaped, by its place in [`Scene::people`]; the first (the
    /// largest) where none.
    pub person: Option<usize>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            eyes: 0.0,
            face: 0.0,
            chin: 0.0,
            body: 0.0,
            protect: protect::LINES,
            all_faces: false,
            person: None,
        }
    }
}

/// Where the reshapers read the picture itself: its grey, where they look for straight lines
/// (the frames of glasses about an eye; the lines about a body).
pub trait Pictures {
    /// The grey of the picture (0 black, 1 white) over `rect` (`[x, y, width, height]`, picture
    /// pixels) at `scale` grey pixels a picture pixel; none where it cannot be had, and then no
    /// line is found there.
    fn grey(&mut self, rect: [f64; 4], scale: f64) -> Option<Grey>;
}

/// No picture: no glasses and no lines are found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoPictures;

impl Pictures for NoPictures {
    fn grey(&mut self, _rect: [f64; 4], _scale: f64) -> Option<Grey> {
        None
    }
}

/// A grey picture of a part of the picture: its point `p` (its own pixels, pixel (i, j) centred
/// at (i + 0.5, j + 0.5)) is picture point `origin + p / scale`.
#[derive(Clone, Debug, PartialEq)]
pub struct Grey {
    /// Its pixels, 0 black to 1 white.
    pub plane: Plane<f32>,
    /// The picture point of its corner.
    pub origin: [f64; 2],
    /// Its pixels a picture pixel.
    pub scale: f64,
}

impl Grey {
    /// The picture point of its point `point`.
    #[must_use]
    pub fn picture_of(&self, point: [f64; 2]) -> [f64; 2] {
        [
            self.origin[0] + point[0] / self.scale,
            self.origin[1] + point[1] / self.scale,
        ]
    }

    /// Its grey at picture point `point`, bilinear, its edge pixels repeated beyond it.
    #[must_use]
    pub fn at(&self, point: [f64; 2]) -> f32 {
        let (width, height) = (self.plane.width, self.plane.height);
        if width == 0 || height == 0 {
            return 0.0;
        }
        let x = (point[0] - self.origin[0]) * self.scale - 0.5;
        let y = (point[1] - self.origin[1]) * self.scale - 0.5;
        let (left, tx) = edge(x, width);
        let (top, ty) = edge(y, height);
        let right = (left + 1).min(width - 1);
        let bottom = (top + 1).min(height - 1);
        let value = |column: u32, row: u32| f64::from(self.plane.at(column, row));
        let upper = value(left, top) + (value(right, top) - value(left, top)) * tx;
        let lower = value(left, bottom) + (value(right, bottom) - value(left, bottom)) * tx;
        (upper + (lower - upper) * ty) as f32
    }
}

/// The pixel before `position` (in pixels, centres at whole numbers) along an axis of `count`
/// pixels and how far past it the position lies, held within the pixels.
fn edge(position: f64, count: u32) -> (u32, f64) {
    let last = f64::from(count.saturating_sub(1));
    let position = if position.is_nan() {
        0.0
    } else {
        position.clamp(0.0, last)
    };
    let below = position.floor();
    (below as u32, position - below)
}

/// The most pixels a grey picture is made of each way.
const LARGEST_GREY: f64 = 4096.0;

impl Pictures for Grey {
    /// The part of it over `rect`, resampled to `scale` (held so that it is at most 4096 pixels
    /// either way).
    fn grey(&mut self, rect: [f64; 4], scale: f64) -> Option<Grey> {
        let [x, y, width, height] = rect;
        let finite = rect.iter().all(|value| value.is_finite()) && scale.is_finite();
        if !finite || width <= 0.0 || height <= 0.0 || scale <= 0.0 {
            return None;
        }
        let scale = scale.min(LARGEST_GREY / width.max(height));
        let columns = (width * scale).ceil().max(1.0) as u32;
        let rows = (height * scale).ceil().max(1.0) as u32;
        let mut plane = Plane::new(columns, rows, 0.0_f32);
        for row in 0..rows {
            for column in 0..columns {
                let point = [
                    x + (f64::from(column) + 0.5) / scale,
                    y + (f64::from(row) + 0.5) / scale,
                ];
                *plane.at_mut(column, row) = self.at(point);
            }
        }
        Some(Grey {
            plane,
            origin: [x, y],
            scale,
        })
    }
}

/// The field of a reshape layer and what was done.
#[derive(Clone, Debug, PartialEq)]
pub struct Reshaped {
    /// The field over the whole picture, cells of [`CELL`] picture pixels.
    pub field: Field,
    /// The straight lines about the body that its warp bends by more than 1 % of their length
    /// (the hint "the background bends", `ReshapeField.bent`).
    pub bent: u32,
    /// What was done to each face, by its place in [`Scene::faces`].
    pub faces: Vec<Done>,
    /// The share of the body's slimming that was kept by its check against folding and the
    /// check of the whole field (1 where nothing was scaled down).
    pub body: f64,
    /// Whether the requested body adjustment had usable landmarks and a mask.
    pub body_found: bool,
}

/// What was done to a face.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Done {
    /// The enlargement of its eyes at their centres (1 for none), before its gate.
    pub eyes: f64,
    /// Whether the frames of glasses were found about its eyes, which halve their enlargement.
    pub glasses: bool,
    /// The slider of its slimming that acted on it (0 for none).
    pub face: f64,
    /// The slider of its chin that acted on it (0 for none).
    pub chin: f64,
    /// What its deformation was multiplied by for its size, its score, its presence and its yaw
    /// (0 where it is not reshaped).
    pub gate: f64,
    /// The share of its field kept by its check against folding.
    pub share: f64,
    /// Whether its lower half was found covered (a mask, a hand), which keeps its slimming and
    /// its chin.
    pub covered: bool,
}

/// What a face measures (§13.3).
#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    /// Its width F, |P234 − P454|, picture pixels.
    pub width: f64,
    /// Its height H, |P10 − P152|.
    pub height: f64,
    /// The distance E between the centres of its irises.
    pub eyes: f64,
    /// The mean of its oval.
    pub centre: [f64; 2],
    /// Its oval ([`mesh::OVAL`]), a closed polygon.
    pub oval: Vec<[f64; 2]>,
}

impl Measured {
    /// The measures of a face of `landmarks`; none of fewer than [`mesh::POINTS`] points or of
    /// a face of no width.
    #[must_use]
    pub fn of(landmarks: &[[f64; 3]]) -> Option<Measured> {
        if landmarks.len() < mesh::POINTS {
            return None;
        }
        let at = |index: usize| point(landmarks, index);
        let width = distance(at(mesh::RIGHT_SIDE), at(mesh::LEFT_SIDE));
        if width.is_nan() || width <= 0.0 {
            return None;
        }
        let oval: Vec<[f64; 2]> = mesh::OVAL.iter().map(|&index| at(index)).collect();
        Some(Measured {
            width,
            height: distance(at(mesh::FOREHEAD), at(mesh::CHIN)),
            eyes: distance(at(mesh::RIGHT_IRIS[0]), at(mesh::LEFT_IRIS[0])),
            centre: mean(&oval),
            oval,
        })
    }
}

/// The most that the reshaping moves a point (§13.3): [`CAP`] of the width of the face whose
/// centre is nearest it; no bound in a picture without faces.
#[derive(Clone, Debug, PartialEq)]
pub struct Caps {
    /// The centre and the width of each face.
    faces: Vec<([f64; 2], f64)>,
}

impl Caps {
    /// The bounds of the faces measured.
    #[must_use]
    pub fn of(measured: &[Option<Measured>]) -> Caps {
        Caps {
            faces: measured
                .iter()
                .flatten()
                .map(|face| (face.centre, face.width))
                .collect(),
        }
    }

    /// The most that point `point` may move, picture pixels.
    #[must_use]
    pub fn at(&self, point: [f64; 2]) -> f64 {
        let nearest = self
            .faces
            .iter()
            .map(|&(centre, _)| distance(centre, point))
            .fold(f64::INFINITY, f64::min);
        let mut weighted = 0.0;
        let mut total = 0.0;
        for &(centre, width) in &self.faces {
            // A compact blend retains the exact limit near each face. At a
            // Voronoi boundary either face approaches the same weight.
            let extra = distance(centre, point) - nearest;
            let weight = 1.0 - smoothstep(0.0, 0.25 * nearest.max(f64::from(CELL)), extra);
            weighted += weight * width;
            total += weight;
        }
        if total > 0.0 {
            CAP * weighted / total
        } else {
            f64::INFINITY
        }
    }

    /// `displacement` at `point` shortened to the bound there.
    #[must_use]
    pub fn held(&self, point: [f64; 2], displacement: [f64; 2]) -> [f64; 2] {
        let length = displacement[0].hypot(displacement[1]);
        let most = self.at(point);
        if length > most && length > 0.0 {
            let share = most / length;
            [displacement[0] * share, displacement[1] * share]
        } else {
            displacement
        }
    }

    /// Every displacement of `field` (over the whole picture) shortened to the bound at its
    /// sample.
    pub fn hold(&self, field: &mut Field) {
        if self.faces.is_empty() {
            return;
        }
        let cell = f64::from(field.cell);
        for row in 0..field.data.height {
            for column in 0..field.data.width {
                let value = field.sample(column, row);
                if value == [0.0, 0.0] {
                    continue;
                }
                let point = [f64::from(column) * cell, f64::from(row) * cell];
                let held = self.held(point, value);
                if held != value {
                    *field.data.at_mut(column, row) = [held[0] as f32, held[1] as f32];
                }
            }
        }
    }
}

/// A field over a window of the picture's samples: its sample (0, 0) is the window's first.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// The samples it covers.
    pub window: Window,
    /// Its displacements, of the window's size.
    pub field: Field,
}

impl Part {
    /// A part of no displacement over `window`, cells of `cell` picture pixels.
    #[must_use]
    pub fn zero(window: Window, cell: f32) -> Part {
        Part {
            window,
            field: Field {
                cell,
                data: Plane::new(window.columns(), window.rows(), [0.0, 0.0]),
            },
        }
    }

    /// The picture point of its sample (column, row).
    #[must_use]
    pub fn point(&self, column: u32, row: u32) -> [f64; 2] {
        let cell = f64::from(self.field.cell);
        [
            f64::from(self.window.i0 + column) * cell,
            f64::from(self.window.j0 + row) * cell,
        ]
    }

    /// Each displacement times `share`.
    pub fn scale(&mut self, share: f64) {
        scale(&mut self.field, share);
    }

    /// Add it into `field`, the field over the whole picture it is a part of.
    pub fn add_to(&self, field: &mut Field) {
        for row in 0..self.field.data.height {
            for column in 0..self.field.data.width {
                let (i, j) = (self.window.i0 + column, self.window.j0 + row);
                if i >= field.data.width || j >= field.data.height {
                    continue;
                }
                let value = self.field.sample(column, row);
                if value == [0.0, 0.0] {
                    continue;
                }
                let old = field.sample(i, j);
                *field.data.at_mut(i, j) = [(old[0] + value[0]) as f32, (old[1] + value[1]) as f32];
            }
        }
    }
}

/// Every displacement of `field` times `share`.
fn scale(field: &mut Field, share: f64) {
    for value in &mut field.data.data {
        *value = [
            (f64::from(value[0]) * share) as f32,
            (f64::from(value[1]) * share) as f32,
        ];
    }
}

/// The field of a reshape layer of `settings` over the picture of `scene`: the faces' and the
/// body's fields, each checked against folding, summed, held to the [`Caps`], and the whole
/// checked again; `pictures` is asked for the grey about the eyes and the body.
#[must_use]
pub fn field(scene: &Scene, settings: &Settings, pictures: &mut dyn Pictures) -> Reshaped {
    let mut total = Field::zero(scene.picture, CELL);
    let measured: Vec<Option<Measured>> = scene
        .faces
        .iter()
        .map(|face| Measured::of(&face.landmarks))
        .collect();
    let caps = Caps::of(&measured);
    let mut faces = Vec::with_capacity(scene.faces.len());
    for index in 0..scene.faces.len() {
        let (part, done) = faced(scene, settings, &measured, index, pictures);
        if let Some(part) = part {
            part.add_to(&mut total);
        }
        faces.push(done);
    }
    let body = body::warp(scene, settings, &caps, pictures);
    if let Some(body) = &body {
        body.part.add_to(&mut total);
    }
    caps.hold(&mut total);
    let share = jacobian::share(&total, LEAST);
    if share < 1.0 {
        scale(&mut total, share);
    }
    for done in &mut faces {
        done.share *= share;
    }
    let bent = body
        .as_ref()
        .map_or(0, |body| bent_lines(&total, &body.lines));
    Reshaped {
        field: total,
        bent,
        faces,
        body: body.as_ref().map_or(1.0, |body| body.share) * share,
        body_found: body.is_some(),
    }
}

/// The part of face `index` of `scene` and what was done to it.
fn faced(
    scene: &Scene,
    settings: &Settings,
    measured: &[Option<Measured>],
    index: usize,
    pictures: &mut dyn Pictures,
) -> (Option<Part>, Done) {
    let face = &scene.faces[index];
    let mut done = Done {
        eyes: 1.0,
        share: 1.0,
        ..Done::default()
    };
    let Some(own) = measured.get(index).and_then(Option::as_ref) else {
        return (None, done);
    };
    let gate = gate(face, own, settings);
    done.gate = gate;
    if gate <= 0.0 {
        return (None, done);
    }
    let Some(shaped) = reshapers(scene, settings, measured, index, pictures, &mut done) else {
        return (None, done);
    };
    let Some(mut part) = drawn(scene, &face.landmarks, own, &shaped, gate) else {
        return (None, done);
    };
    done.share = jacobian::share(&part.field, LEAST);
    if done.share < 1.0 {
        part.scale(done.share);
    }
    (Some(part), done)
}

/// The reshapers of face `index` of `scene` at its sliders (its own where it has them), their
/// radii held off the other faces, and what they do told in `done`; none for a face that is not
/// measured.
fn reshapers(
    scene: &Scene,
    settings: &Settings,
    measured: &[Option<Measured>],
    index: usize,
    pictures: &mut dyn Pictures,
    done: &mut Done,
) -> Option<Shaped> {
    let face = &scene.faces[index];
    let own = measured.get(index).and_then(Option::as_ref)?;
    let others: Vec<&[[f64; 2]]> = measured
        .iter()
        .enumerate()
        .filter(|&(other, _)| other != index)
        .filter_map(|(_, other)| other.as_ref().map(|other| other.oval.as_slice()))
        .collect();
    let room = |at: [f64; 2]| -> f64 {
        others
            .iter()
            .map(|oval| 0.5 * polygon_distance(oval, at))
            .fold(f64::INFINITY, f64::min)
    };
    let covered = covered(scene, &face.landmarks);
    done.covered = covered;
    let eyes_value = unit(face.own.eyes.unwrap_or(settings.eyes));
    let face_value = if covered {
        0.0
    } else {
        unit(face.own.face.unwrap_or(settings.face))
    };
    let chin_value = if covered {
        0.0
    } else {
        signed(face.own.chin.unwrap_or(settings.chin))
    };
    let eyes = eyes::Eyes::of(
        &face.landmarks,
        own,
        eyes_value,
        &room,
        scene.picture,
        pictures,
    );
    let slimming = face::Slimming::of(&face.landmarks, own, face_value, face.yaw, &room);
    let chin = chin::Chin::of(&face.landmarks, own, chin_value, face.pitch, &room);
    if let Some(eyes) = &eyes {
        done.eyes = eyes.magnification;
        done.glasses = eyes.glasses;
    }
    if slimming.is_some() {
        done.face = face_value;
    }
    if chin.is_some() {
        done.chin = chin_value;
    }
    Some(Shaped {
        eyes,
        chin,
        slimming,
    })
}

/// The part of the picture that `shaped` (the reshapers of the face of `landmarks`, measured as
/// `own`) moves, its displacements times `gate` and held off the masks of other people than the
/// face's own; none where it moves nothing.
fn drawn(
    scene: &Scene,
    landmarks: &[[f64; 3]],
    own: &Measured,
    shaped: &Shaped,
    gate: f64,
) -> Option<Part> {
    let bounds = shaped.bounds()?;
    let cell = f64::from(CELL);
    let size = crate::samples(scene.picture, CELL);
    let window = Window::within(bounds, cell, size)?.grown(1, size);
    let person = own_person(scene, landmarks);
    let others: Vec<&Plane<u8>> = scene
        .people
        .iter()
        .enumerate()
        .filter(|&(place, _)| Some(place) != person)
        .filter_map(|(_, other)| other.mask.as_ref())
        .collect();
    let apart = protect::apart(&others, window, cell, 0.1 * own.width);
    let mut part = Part::zero(window, CELL as f32);
    for row in 0..window.rows() {
        for column in 0..window.columns() {
            let x = part.point(column, row);
            let weight = gate * apart[window.index(window.i0 + column, window.j0 + row)];
            let value = times(minus(shaped.at(x), x), weight);
            *part.field.data.at_mut(column, row) = [value[0] as f32, value[1] as f32];
        }
    }
    Some(part)
}

/// The reshapers of one face.
struct Shaped {
    eyes: Option<eyes::Eyes>,
    chin: Option<chin::Chin>,
    slimming: Option<face::Slimming>,
}

impl Shaped {
    /// The bounds `[x0, y0, x1, y1]` of what its reshapers move; none where none moves anything.
    fn bounds(&self) -> Option<[f64; 4]> {
        [
            self.eyes.as_ref().map(eyes::Eyes::bounds),
            self.slimming.as_ref().map(face::Slimming::bounds),
            self.chin.as_ref().map(chin::Chin::bounds),
        ]
        .into_iter()
        .flatten()
        .reduce(union)
    }

    /// The point of the picture that the reshaped face shows at `x`: through the eyes' map
    /// first, then the chin's, then the slimming's (the order body, face, chin, eyes of the
    /// picture, backwards).
    fn at(&self, x: [f64; 2]) -> [f64; 2] {
        let mut at = x;
        if let Some(eyes) = &self.eyes {
            at = plus(at, eyes.displacement(at));
        }
        if let Some(chin) = &self.chin {
            at = plus(at, chin.displacement(at));
        }
        if let Some(slimming) = &self.slimming {
            at = plus(at, slimming.displacement(at));
        }
        at
    }
}

/// What a face's deformation is multiplied by (§13.3): its size, its score, its presence and its
/// yaw; 0 for a face turned off, or one that is not a subject while only subjects are reshaped.
#[must_use]
pub fn gate(face: &Face, measured: &Measured, settings: &Settings) -> f64 {
    if face.own.off || (!face.subject && !settings.all_faces) {
        return 0.0;
    }
    let size = smoothstep(64.0, 160.0, measured.width);
    let sure = smoothstep(0.5, 0.8, face.score);
    let turned = 1.0 - smoothstep(25.0, 45.0, face.yaw.abs());
    size * sure * unit(face.presence) * turned
}

/// Whether the lower half of the face of `landmarks` is covered: where the multiclass model's
/// face skin covers less than half of it ([`mesh::LOWER_FACE`]); never without that part.
#[must_use]
pub fn covered(scene: &Scene, landmarks: &[[f64; 3]]) -> bool {
    let Some(skin) = &scene.face_skin else {
        return false;
    };
    if landmarks.len() < mesh::POINTS {
        return false;
    }
    let polygon: Vec<[f64; 2]> = mesh::LOWER_FACE
        .iter()
        .map(|&index| point(landmarks, index))
        .collect();
    let cell = f64::from(CELL);
    let [x0, y0, x1, y1] = polygon_bounds(&polygon);
    let size = (skin.width, skin.height);
    let Some(window) = Window::within([x0, y0, x1, y1], cell, size) else {
        return false;
    };
    let (mut inside, mut skin_sum) = (0.0, 0.0);
    for row in window.j0..=window.j1 {
        for column in window.i0..=window.i1 {
            let at = [f64::from(column) * cell, f64::from(row) * cell];
            if contains(&polygon, at) {
                inside += 1.0;
                skin_sum += f64::from(skin.at(column, row)) / 255.0;
            }
        }
    }
    inside > 0.0 && skin_sum / inside < 0.5
}

/// The person whose face is that of `landmarks`: the one whose mask is highest at the tip of its
/// nose (and at least half), else the one whose nose keypoint is nearest it within a third of
/// the face's width.
fn own_person(scene: &Scene, landmarks: &[[f64; 3]]) -> Option<usize> {
    if landmarks.len() < mesh::POINTS {
        return None;
    }
    let nose = point(landmarks, mesh::NOSE_TIP);
    let cell = f64::from(CELL);
    let mut best: Option<(usize, f64)> = None;
    for (place, person) in scene.people.iter().enumerate() {
        let Some(mask) = &person.mask else {
            continue;
        };
        let value = corner_value(mask, cell, nose);
        if value >= 0.5 && best.is_none_or(|(_, top)| value > top) {
            best = Some((place, value));
        }
    }
    if let Some((place, _)) = best {
        return Some(place);
    }
    let width = distance(
        point(landmarks, mesh::RIGHT_SIDE),
        point(landmarks, mesh::LEFT_SIDE),
    );
    let mut nearest: Option<(usize, f64)> = None;
    for (place, person) in scene.people.iter().enumerate() {
        let Some(keypoint) = person.keypoints.get(pose::NOSE) else {
            continue;
        };
        let away = distance([keypoint[0], keypoint[1]], nose);
        if away <= width / 3.0 && nearest.is_none_or(|(_, least)| away < least) {
            nearest = Some((place, away));
        }
    }
    nearest.map(|(place, _)| place)
}

/// How many of `lines` the warp of `field` bends: those whose points, where the warped picture
/// shows them, leave the chord between its two ends by more than 1 % of its length.
fn bent_lines(field: &Field, lines: &[Segment]) -> u32 {
    let mut bent = 0;
    for line in lines {
        let length = line.length();
        if length <= 0.0 {
            continue;
        }
        let steps = (length / 2.0).ceil().clamp(2.0, 64.0) as u32;
        let shown: Vec<[f64; 2]> = (0..=steps)
            .map(|step| shown_at(field, line.point(f64::from(step) / f64::from(steps))))
            .collect();
        let chord = Segment {
            from: shown[0],
            to: shown[shown.len() - 1],
            strength: 0.0,
        };
        let off = shown
            .iter()
            .map(|&point| chord.distance(point))
            .fold(0.0, f64::max);
        if off > 0.01 * length {
            bent += 1;
        }
    }
    bent
}

/// Where the warped picture of `field` shows picture point `point`: the x with `x + D(x)` at
/// it, by four steps of `x ← point − D(x)`.
fn shown_at(field: &Field, point: [f64; 2]) -> [f64; 2] {
    let mut at = point;
    for _ in 0..4 {
        let displacement = field.at(at[0], at[1]);
        at = [point[0] - displacement[0], point[1] - displacement[1]];
    }
    at
}

/// Point `index` of `landmarks` (x, y); the origin where there is none.
fn point(landmarks: &[[f64; 3]], index: usize) -> [f64; 2] {
    landmarks
        .get(index)
        .map_or([0.0, 0.0], |landmark| [landmark[0], landmark[1]])
}

/// Keypoint `index` of `keypoints` (x, y) where its visibility is at least [`VISIBLE`].
fn visible(keypoints: &[[f64; 4]], index: usize) -> Option<[f64; 2]> {
    keypoints
        .get(index)
        .filter(|keypoint| keypoint[2] >= VISIBLE)
        .map(|keypoint| [keypoint[0], keypoint[1]])
}

/// `value` held within −1 to 1, 0 for one that is not a number.
fn signed(value: f64) -> f64 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(-1.0, 1.0)
    }
}

/// The value of `mask` (0 to 1) at picture point `at`, bilinear between its corner samples of
/// cells of `cell`; 0 beyond it.
fn corner_value(mask: &Plane<u8>, cell: f64, at: [f64; 2]) -> f64 {
    let (columns, rows) = (mask.width, mask.height);
    let (x, y) = (at[0] / cell, at[1] / cell);
    let reach = (0.0..=f64::from(columns.saturating_sub(1))).contains(&x)
        && (0.0..=f64::from(rows.saturating_sub(1))).contains(&y);
    if columns == 0 || rows == 0 || !reach {
        return 0.0;
    }
    let (left, tx) = edge(x, columns);
    let (top, ty) = edge(y, rows);
    let right = (left + 1).min(columns - 1);
    let bottom = (top + 1).min(rows - 1);
    let value = |column: u32, row: u32| f64::from(mask.at(column, row)) / 255.0;
    let upper = value(left, top) + (value(right, top) - value(left, top)) * tx;
    let lower = value(left, bottom) + (value(right, bottom) - value(left, bottom)) * tx;
    upper + (lower - upper) * ty
}

/// The sum of two vectors.
fn plus(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

/// `a − b`.
fn minus(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

/// `a` times `k`.
fn times(a: [f64; 2], k: f64) -> [f64; 2] {
    [a[0] * k, a[1] * k]
}

/// The dot product.
fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

/// The distance between two points.
fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The unit vector along `a`; none for a vector of no length.
fn unit_of(a: [f64; 2]) -> Option<[f64; 2]> {
    let length = a[0].hypot(a[1]);
    if length > 1e-12 {
        Some([a[0] / length, a[1] / length])
    } else {
        None
    }
}

/// `a` turned a quarter turn: (−y, x).
fn perpendicular(a: [f64; 2]) -> [f64; 2] {
    [-a[1], a[0]]
}

/// The mean of points.
fn mean(points: &[[f64; 2]]) -> [f64; 2] {
    let count = points.len().max(1) as f64;
    let sum = points
        .iter()
        .fold([0.0, 0.0], |sum, &point| plus(sum, point));
    times(sum, 1.0 / count)
}

/// The distance from `at` to the nearest of `points`; infinite for none.
fn nearest(points: &[[f64; 2]], at: [f64; 2]) -> f64 {
    points
        .iter()
        .map(|&point| distance(point, at))
        .fold(f64::INFINITY, f64::min)
}

/// Whether the closed polygon `polygon` holds `at` (even-odd).
fn contains(polygon: &[[f64; 2]], at: [f64; 2]) -> bool {
    let mut inside = false;
    let count = polygon.len();
    for (index, &a) in polygon.iter().enumerate() {
        let b = polygon[(index + 1) % count];
        if (a[1] > at[1]) != (b[1] > at[1]) {
            let cross = a[0] + (at[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if at[0] < cross {
                inside = !inside;
            }
        }
    }
    inside
}

/// The distance from `at` to the closed polygon `polygon`: 0 inside it, else to its nearest
/// edge; infinite for no polygon.
fn polygon_distance(polygon: &[[f64; 2]], at: [f64; 2]) -> f64 {
    if polygon.is_empty() {
        return f64::INFINITY;
    }
    if contains(polygon, at) {
        return 0.0;
    }
    let count = polygon.len();
    (0..count)
        .map(|index| {
            let edge = Segment {
                from: polygon[index],
                to: polygon[(index + 1) % count],
                strength: 0.0,
            };
            edge.distance(at)
        })
        .fold(f64::INFINITY, f64::min)
}

/// The bounds `[x0, y0, x1, y1]` of points.
fn polygon_bounds(points: &[[f64; 2]]) -> [f64; 4] {
    points.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |bounds, &point| {
            [
                bounds[0].min(point[0]),
                bounds[1].min(point[1]),
                bounds[2].max(point[0]),
                bounds[3].max(point[1]),
            ]
        },
    )
}

/// The bounds `[x0, y0, x1, y1]` of an ellipse of centre `centre`, unit axis `along` and radii
/// `radii` (along it and across it).
fn ellipse_bounds(centre: [f64; 2], along: [f64; 2], radii: [f64; 2]) -> [f64; 4] {
    let across = perpendicular(along);
    let half = [
        (radii[0] * along[0]).hypot(radii[1] * across[0]),
        (radii[0] * along[1]).hypot(radii[1] * across[1]),
    ];
    [
        centre[0] - half[0],
        centre[1] - half[1],
        centre[0] + half[0],
        centre[1] + half[1],
    ]
}

/// The smallest bounds `[x0, y0, x1, y1]` that hold both.
fn union(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}
