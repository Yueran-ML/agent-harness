//! The analysis of the picture of a photo (photo plan BE1): its faces, each with the points of its
//! mesh and its pose; its people, each with the points of its body and its mask; and its parts
//! (background, hair, skin of the body and of the face, clothes, the rest). It is a side file of
//! the project's pixel store, the compact JSON of an [`Analysis`], named by its hash; no project
//! holds an analysis, only a beauty or reshape layer its hash ([`crate::beauty`]). The type is
//! here so that the engine, the tests and the other languages agree on it.
//!
//! Every point and rectangle of an analysis is in pixels of the picture as it is stored; the
//! picture was turned upright as its media is shown to be analysed ([`Analysis::upright`]), and
//! the band of the legs is in rows of that upright picture ([`band_of`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::layers::Hash;
use crate::project::Id;

/// The version of the analyses that the engine writes.
pub const ANALYSIS_VERSION: u32 = 1;

/// The least visibility of a point of the body that the band of the legs is made from.
const LEAST_VISIBILITY: f64 = 0.5;

/// The share of the length of the legs below the hips where the band of the legs begins.
const BELOW_HIPS: f64 = 0.1;

/// The analysis of a picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Analysis {
    /// Its version, [`ANALYSIS_VERSION`].
    pub version: u32,
    /// The key of the picture analysed: 64 hexadecimal digits.
    pub key: String,
    /// The size of the picture analysed, as it is stored: its width and its height.
    pub picture: [u32; 2],
    /// How the picture was turned upright to be analysed: quarter turns clockwise, from 0 to 3,
    /// and whether it was mirrored left to right first (1) or not (0), as the engine puts the
    /// picture of a still upright by its media.
    pub upright: [u32; 2],
    /// The model of each part and its version, by the model's id.
    pub models: BTreeMap<String, String>,
    /// Its faces, the widest first.
    pub faces: Vec<Face>,
    /// Its people, the largest first.
    pub people: Vec<Person>,
    /// Its parts, where they were found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Parts>,
}

/// A face of an analysis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Face {
    /// What it is known by: `f1`, `f2`, … by its width, the widest first.
    pub id: Id,
    /// How sure its detection is, from 0 to 1.
    pub score: f64,
    /// How sure the mesh is that a face is there, from 0 to 1.
    pub presence: f64,
    /// Where it is: x, y, width and height in pixels of the picture.
    pub rect: [f64; 4],
    /// The 478 points of its mesh (468 of the face and 10 of the irises): x and y in pixels of
    /// the picture, and z the depth relative to the face in the same pixels (larger farther).
    pub landmarks: Vec<[f64; 3]>,
    /// How far it is turned to the side, in degrees.
    pub yaw: f64,
    /// How far it is turned up or down, in degrees.
    pub pitch: f64,
    /// How far it is tilted, in degrees.
    pub roll: f64,
    /// Its width, from the point 234 of its mesh to the point 454, in pixels of the picture.
    pub width: f64,
    /// Whether it is one of the subjects: at least 0.4 times as wide as the widest face.
    pub subject: bool,
}

/// A person of an analysis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Person {
    /// What it is known by: `b1`, `b2`, … by the area of its rectangle, the largest first.
    pub id: Id,
    /// How sure its detection is, from 0 to 1.
    pub score: f64,
    /// Where it is: x, y, width and height in pixels of the picture.
    pub rect: [f64; 4],
    /// The 33 points of its body ([`pose`]): x and y in pixels of the picture, and how visible
    /// and how surely present each is, from 0 to 1.
    pub keypoints: Vec<[f64; 4]>,
    /// Its mask: an `r8` set of cells of [`crate::layers::FIELD_CELL`] pixels, or none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<Hash>,
}

/// The parts of a picture, each an `r8` set of cells of [`crate::layers::FIELD_CELL`] pixels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parts {
    /// The background.
    pub background: Hash,
    /// Hair.
    pub hair: Hash,
    /// The skin of the body.
    pub body_skin: Hash,
    /// The skin of the face.
    pub face_skin: Hash,
    /// Clothes.
    pub clothes: Hash,
    /// The rest.
    pub others: Hash,
}

impl Analysis {
    /// Every set that it names: the masks of its people, then its parts.
    #[must_use]
    pub fn sets(&self) -> Vec<&Hash> {
        let mut sets: Vec<&Hash> = self
            .people
            .iter()
            .filter_map(|person| person.mask.as_ref())
            .collect();
        if let Some(parts) = &self.parts {
            sets.extend([
                &parts.background,
                &parts.hair,
                &parts.body_skin,
                &parts.face_skin,
                &parts.clothes,
                &parts.others,
            ]);
        }
        sets
    }

    /// The face `id`.
    #[must_use]
    pub fn face(&self, id: &str) -> Option<&Face> {
        self.faces.iter().find(|face| face.id == id)
    }

    /// The person `id`.
    #[must_use]
    pub fn person(&self, id: &str) -> Option<&Person> {
        self.people.iter().find(|person| person.id == id)
    }

    /// Where a point of the picture as it is stored is in the upright picture that was analysed:
    /// mirrored left to right first where `upright` says so, then turned clockwise by its quarter
    /// turns, about the middle of the picture, as the engine puts a still upright.
    #[must_use]
    pub fn upright_of(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let (width, height) = (f64::from(self.picture[0]), f64::from(self.picture[1]));
        let (mut across, mut down) = (x - width / 2.0, y - height / 2.0);
        if self.upright[1] == 1 {
            across = -across;
        }
        let quarters = self.upright[0] % 4;
        for _ in 0..quarters {
            // A quarter turn clockwise, y down: what is right of the middle goes below it.
            (across, down) = (-down, across);
        }
        let (wide, high) = if quarters % 2 == 1 {
            (height, width)
        } else {
            (width, height)
        };
        [across + wide / 2.0, down + high / 2.0]
    }
}

/// The band of rows of the upright picture that the legs of person `person` (the largest where
/// none is named) are stretched over, and the person's id: from the line of its hips (the mean of
/// its points 23 and 24) a tenth of the length of its legs down, to the line of its ankles (27 and
/// 28), the length being from the hips to the ankles, all in rows of the upright picture. None
/// where there is no such person, a hip or an ankle is less than half visible, or the ankles are
/// not below the hips.
#[must_use]
pub fn band_of(analysis: &Analysis, person: Option<&str>) -> Option<([f64; 2], Id)> {
    let person = match person {
        Some(id) => analysis.person(id)?,
        None => analysis.people.iter().reduce(|largest, next| {
            if area(next) > area(largest) {
                next
            } else {
                largest
            }
        })?,
    };
    let row = |index: usize| -> Option<f64> {
        let point = person.keypoints.get(index)?;
        (point[2] >= LEAST_VISIBILITY).then(|| analysis.upright_of([point[0], point[1]])[1])
    };
    let hips = f64::midpoint(row(pose::HIPS[0])?, row(pose::HIPS[1])?);
    let ankles = f64::midpoint(row(pose::ANKLES[0])?, row(pose::ANKLES[1])?);
    let length = ankles - hips;
    (length.is_finite() && length > 0.0)
        .then(|| ([hips + BELOW_HIPS * length, ankles], person.id.clone()))
}

/// The area of the rectangle of a person.
fn area(person: &Person) -> f64 {
    person.rect[2] * person.rect[3]
}

/// The places of points of the mesh of a face (its 468 points and the 10 of its irises).
pub mod mesh {
    /// The outline of the right eye.
    pub const RIGHT_EYE: [usize; 16] = [
        33, 7, 163, 144, 145, 153, 154, 155, 133, 246, 161, 160, 159, 158, 157, 173,
    ];
    /// The outline of the left eye.
    pub const LEFT_EYE: [usize; 16] = [
        263, 249, 390, 373, 374, 380, 381, 382, 362, 466, 388, 387, 386, 385, 384, 398,
    ];
    /// The right iris, its middle first.
    pub const RIGHT_IRIS: [usize; 5] = [468, 469, 470, 471, 472];
    /// The left iris, its middle first.
    pub const LEFT_IRIS: [usize; 5] = [473, 474, 475, 476, 477];
    /// The outline of the lips.
    pub const OUTER_LIPS: [usize; 20] = [
        61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185,
    ];
    /// The inner outline of the lips.
    pub const INNER_LIPS: [usize; 20] = [
        78, 95, 88, 178, 87, 14, 317, 402, 318, 324, 308, 415, 310, 311, 312, 13, 82, 81, 80, 191,
    ];
    /// The right brow.
    pub const RIGHT_BROW: [usize; 10] = [46, 53, 52, 65, 55, 70, 63, 105, 66, 107];
    /// The left brow.
    pub const LEFT_BROW: [usize; 10] = [276, 283, 282, 295, 285, 300, 293, 334, 296, 336];
    /// The outline of the face.
    pub const OVAL: [usize; 36] = [
        10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377,
        152, 148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109,
    ];
    /// The jaw, from the right side of the face to the left.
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
    /// The middle of the upper lip, inside.
    pub const UPPER_LIP_MID: usize = 13;
    /// The middle of the lower lip, inside.
    pub const LOWER_LIP_MID: usize = 14;
    /// The bottom of the lower lip.
    pub const LOWER_LIP: usize = 17;
}

/// The places of points of the body of a person (its 33 points).
pub mod pose {
    /// The shoulders, left and right.
    pub const SHOULDERS: [usize; 2] = [11, 12];
    /// The hips.
    pub const HIPS: [usize; 2] = [23, 24];
    /// The knees.
    pub const KNEES: [usize; 2] = [25, 26];
    /// The ankles.
    pub const ANKLES: [usize; 2] = [27, 28];
    /// The heels.
    pub const HEELS: [usize; 2] = [29, 30];
    /// The toes.
    pub const TOES: [usize; 2] = [31, 32];
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analysis(picture: [u32; 2], upright: [u32; 2]) -> Analysis {
        Analysis {
            version: ANALYSIS_VERSION,
            key: "0".repeat(64),
            picture,
            upright,
            models: BTreeMap::new(),
            faces: vec![],
            people: vec![],
            parts: None,
        }
    }

    #[test]
    fn a_point_is_turned_upright_as_the_engine_turns_a_still() {
        // 400 wide and 300 high as stored.
        let turned = analysis([400, 300], [1, 0]);
        // A quarter turn clockwise: the top left corner goes to the top right.
        assert_eq!(turned.upright_of([0.0, 0.0]), [300.0, 0.0]);
        assert_eq!(turned.upright_of([400.0, 300.0]), [0.0, 400.0]);
        let mirrored = analysis([400, 300], [0, 1]);
        assert_eq!(mirrored.upright_of([10.0, 20.0]), [390.0, 20.0]);
        let half = analysis([400, 300], [2, 0]);
        assert_eq!(half.upright_of([10.0, 20.0]), [390.0, 280.0]);
        let still = analysis([400, 300], [0, 0]);
        assert_eq!(still.upright_of([10.0, 20.0]), [10.0, 20.0]);
    }
}
