//! The people of a project (People Management, Reference Manual 20, pp. 415–417): clusters of
//! the faces seen in its media, each named or not.
//!
//! The project lists its people ([`Person`], in [`crate::ai::ProjectAi`]) and names, of each
//! media, the named people seen in it ([`crate::ai::MediaAi::people`]). The faces themselves are
//! the project's face library, an analysis of its pixel store ([`Faces`]): the tracks of faces
//! seen in each media, each with its embedding, and the centroid of each person. The faces never
//! leave the project's folder.

use serde::{Deserialize, Serialize};

use crate::ai::{analysis_bytes, analysis_of, chars_within, check_id, is_false, range};
use crate::ops::OpError;
use crate::project::Id;
use crate::time::Rate;

/// The version of the face libraries that the engine writes and reads.
pub const FACES_VERSION: u32 = 1;

/// The models that find and recognise faces, and their versions: `YuNet` and `SFace`.
pub const FACES_MODEL: &str = "yunet/1+sface/1";

/// The most characters of the name of a person.
pub const LONGEST_NAME: usize = 100;

/// The most characters of the role of a person.
pub const LONGEST_ROLE: usize = 100;

/// The kind of a face library, as its JSON says it.
const KIND: &str = "faces";

/// A person of the project (pp. 415–417): a cluster of faces, named or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Person {
    /// 1 to 64 characters, unique; `pe-` and 8 hexadecimal digits where the job or the page made
    /// it.
    pub id: Id,
    /// 0 to [`LONGEST_NAME`] characters; empty for one not named, which writes no keyword.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// 0 to [`LONGEST_ROLE`] characters (the "role" of the People Management window).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub role: String,
}

impl Person {
    /// Check it: an id of 1 to [`crate::ai::LONGEST_ID`] characters that does not start with
    /// `$`, a name of at most [`LONGEST_NAME`] characters and a role of at most
    /// [`LONGEST_ROLE`]. That no two people have one id is checked of the project's
    /// ([`crate::ai::check_project`]).
    ///
    /// # Errors
    /// [`OpError::Dollar`] of an id that starts with `$`, else [`OpError::OutOfRange`] of
    /// `person`.
    pub fn check(&self) -> Result<(), OpError> {
        check_id("person", &self.id)?;
        if chars_within(&self.name, 0, LONGEST_NAME) && chars_within(&self.role, 0, LONGEST_ROLE) {
            Ok(())
        } else {
            Err(range("person"))
        }
    }
}

/// The face library of a project, as the pixel store keeps it: the tracks of faces of each media
/// analysed, and the centroid of each person.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Faces {
    /// Its version, [`FACES_VERSION`].
    pub version: u32,
    /// `faces`.
    pub kind: String,
    /// The models that found and recognised the faces: [`FACES_MODEL`].
    pub model: String,
    /// The faces of each media analysed.
    pub media: Vec<MediaFaces>,
    /// The centroid of each person that faces are of.
    pub people: Vec<FaceCluster>,
}

/// The faces seen in one media.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaFaces {
    /// The digest of the identity of the media.
    pub media: String,
    /// The rate of its picture, which its source frames count.
    pub rate: Rate,
    /// Its tracks of faces.
    pub tracks: Vec<FaceTrack>,
}

/// One face followed through media: where it was seen, the sample that the page shows, and what
/// it looks like.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceTrack {
    /// Its number within the media, from 0.
    pub track: u32,
    /// Where it was seen, in the order of the frames.
    pub samples: Vec<FaceSample>,
    /// The index of the sample that the page shows.
    pub best: u32,
    /// 128 floats, L2-normalised: the mean of the embeddings of its best samples.
    pub embedding: Vec<f32>,
    /// The person that it is of, if any: an id of the project's people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<Id>,
    /// Assigned by hand (re-tag, Untag, New Person): never moved by clustering again.
    #[serde(default, skip_serializing_if = "is_false")]
    pub manual: bool,
}

/// Where a face was seen at one frame.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceSample {
    /// The source frame.
    pub frame: i64,
    /// Its box: x, y, width and height in shares of the upright picture.
    pub rect: [f32; 4],
    /// How sure the detection is, from 0 to 1.
    pub score: f32,
}

/// What a person's faces look like.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceCluster {
    /// The person: an id of the project's people.
    pub person: Id,
    /// The mean of the embeddings of its tracks, L2-normalised.
    pub centroid: Vec<f32>,
}

impl Faces {
    /// The compact JSON that is stored, keys in the order of the fields: its bytes are what is
    /// hashed.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        analysis_bytes(self)
    }

    /// A face library read from the JSON that is stored.
    ///
    /// # Errors
    /// A message where the bytes are not the JSON of an analysis, are that of another kind, of
    /// another version than [`FACES_VERSION`], or not that of a face library.
    pub fn from_bytes(bytes: &[u8]) -> Result<Faces, String> {
        analysis_of(bytes, KIND, FACES_VERSION)
    }
}
