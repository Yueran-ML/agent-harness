//! The analyses of pictures, kept by the key of their picture (spec §5.1, §5.2, §13.2.4): an
//! analysis is a side file of the project's pixel store, the compact JSON of a
//! `photo_analysis::Analysis` named by its hash; the masks that it names (of its people, its
//! parts) are `r8` sets of cells of 4 pixels, stored before it, so that every file that it names
//! is there once it is; and the index of the store (`pixels/index/analyses.json`) gives the
//! analysis of each key, so that another version of the same picture uses it again.
//!
//! What the engine knows of the analyses that it wrote or read in this process is kept in
//! memory: the key of each by its hash ([`known_key`]), which tells without a file whether a
//! layer's analysis fits a picture, and the last ones read, parsed. An analysis is named by the
//! hash of its bytes, so that what is known of one is true of it in every project.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use columbina_model::layers::{Hash, LayerContent};
use columbina_model::photo_analysis::{Analysis, Face, Parts, Person, ANALYSIS_VERSION};
use columbina_model::Look;
use columbina_pixels::{write_r8, Digest, Format, PixelsError, Plane, Store, TileSet};
use serde_json::json;

use super::{detect, parts, people};
use crate::log::log;
use crate::photo::geometry::Dihedral;

/// The most keys of analyses known before they are forgotten all at once.
const MOST_KEYS: usize = 1 << 16;

/// How many analyses read are kept parsed, the last read.
const MOST_PARSED: usize = 16;

/// An analysis made and not stored yet: the picture's key, its size as it is stored and how it
/// was turned upright, the models and their versions, its faces, its people with their masks and
/// its parts, each as the corner samples of the cells of the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub key: String,
    pub picture: (u32, u32),
    pub upright: Dihedral,
    pub models: BTreeMap<String, String>,
    pub faces: Vec<Face>,
    pub people: Vec<people::Found>,
    pub parts: Option<[Plane<u8>; parts::COUNT]>,
}

/// What the engine knows of analyses (see the module).
#[derive(Default)]
struct Known {
    keys: HashMap<String, String>,
    parsed: VecDeque<(String, Arc<Analysis>)>,
}

static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();

fn known() -> MutexGuard<'static, Known> {
    KNOWN
        .get_or_init(|| Mutex::new(Known::default()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// That the analysis `hash` is `analysis`: its key known, and it kept parsed.
fn remember(hash: &Hash, analysis: &Arc<Analysis>) {
    let mut known = known();
    if known.keys.len() >= MOST_KEYS {
        known.keys.clear();
    }
    known.keys.insert(hash.0.clone(), analysis.key.clone());
    known.parsed.retain(|(kept, _)| kept != &hash.0);
    known
        .parsed
        .push_back((hash.0.clone(), Arc::clone(analysis)));
    while known.parsed.len() > MOST_PARSED {
        known.parsed.pop_front();
    }
}

/// The analysis `hash`, where it is kept parsed.
fn parsed(hash: &Hash) -> Option<Arc<Analysis>> {
    known()
        .parsed
        .iter()
        .find(|(kept, _)| kept == &hash.0)
        .map(|(_, analysis)| Arc::clone(analysis))
}

/// The key of the picture that the analysis `hash` is of, where this engine wrote or read it;
/// none where it does not know (no file is read).
#[must_use]
pub fn known_key(hash: &Hash) -> Option<String> {
    known().keys.get(&hash.0).cloned()
}

/// The key of the picture that the analysis `hash` is of: known, or read from the store; none
/// where it cannot be read.
#[must_use]
pub fn key_of(store: &Store, hash: &Hash) -> Option<String> {
    known_key(hash).or_else(|| read(store, hash).ok().map(|analysis| analysis.key.clone()))
}

/// The analysis `hash` of the store: kept parsed, or read from its file.
///
/// # Errors
/// It is not a hash, it is not in the store or cannot be read, or it is not an analysis: why.
pub fn read(store: &Store, hash: &Hash) -> Result<Arc<Analysis>, String> {
    if let Some(analysis) = parsed(hash) {
        return Ok(analysis);
    }
    let digest = Digest::parse(&hash.0)
        .ok_or_else(|| format!("{} is not the hash of an analysis", hash.0))?;
    let bytes = store.analysis(&digest).map_err(|error| error.to_string())?;
    let analysis: Analysis = serde_json::from_slice(bytes.as_slice())
        .map_err(|error| format!("the analysis {} is not one: {error}", hash.0))?;
    let analysis = Arc::new(analysis);
    remember(hash, &analysis);
    Ok(analysis)
}

/// The analysis of the picture of key `key` that the index of the store gives, where it is there
/// and is of that key and of this engine's version of analyses.
#[must_use]
pub fn cached(store: &Store, key: &str) -> Option<(Hash, Arc<Analysis>)> {
    let digest = store.analysis_index().get(key)?;
    let hash = Hash(digest.hex());
    let analysis = read(store, &hash).ok()?;
    (analysis.key == key && analysis.version == ANALYSIS_VERSION).then_some((hash, analysis))
}

/// The analysis of the picture of key `key`: the one that the index of the store gives
/// ([`cached`]), else one that a beauty or reshape layer of `look` names and that is of that key
/// and of this engine's version of analyses, the index (which is derived, and may be lost) then
/// made to give it again.
#[must_use]
pub fn found(store: &Store, look: Option<&Look>, key: &str) -> Option<(Hash, Arc<Analysis>)> {
    cached(store, key).or_else(|| named_in(store, look?, key))
}

/// An analysis of the picture of key `key` that a beauty or reshape layer of `look` names.
fn named_in(store: &Store, look: &Look, key: &str) -> Option<(Hash, Arc<Analysis>)> {
    let (hash, analysis) = look
        .layers
        .iter()
        .filter_map(|layer| match &layer.content {
            LayerContent::Beauty(beauty) => beauty.analysis.as_ref(),
            LayerContent::Reshape(reshape) => reshape.analysis.as_ref(),
            _ => None,
        })
        .find_map(|hash| {
            let analysis = read(store, hash).ok()?;
            (analysis.key == key && analysis.version == ANALYSIS_VERSION)
                .then(|| (hash.clone(), analysis))
        })?;
    if let Some(digest) = Digest::parse(&hash.0) {
        if let Err(error) = store.analysis_index().put(key, &digest) {
            log(
                "photo_analysis_index_unwritten",
                &json!({"analysis": hash.0, "message": error.to_string()}),
            );
        }
    }
    Some((hash, analysis))
}

/// `made` stored: its masks first, each an `r8` set of cell 4, then the analysis that names
/// them, then the index of the store made to give it for its key (an index that cannot be
/// written is told and kept in memory). Its hash and the analysis.
///
/// # Errors
/// A tile, a set or the analysis cannot be written.
pub fn write(store: &Store, made: Made) -> Result<(Hash, Arc<Analysis>), PixelsError> {
    let mut people = Vec::with_capacity(made.people.len());
    for found in made.people {
        let mask = found
            .mask
            .as_ref()
            .map(|plane| mask_set(store, plane))
            .transpose()?;
        people.push(Person {
            mask,
            ..found.person
        });
    }
    let parts = made
        .parts
        .as_ref()
        .map(|planes| parts_of(store, planes))
        .transpose()?;
    let analysis = Analysis {
        version: ANALYSIS_VERSION,
        key: made.key,
        picture: [made.picture.0, made.picture.1],
        upright: [
            u32::from(made.upright.quarters % 4),
            u32::from(made.upright.mirror),
        ],
        models: made.models,
        faces: made.faces,
        people,
        parts,
    };
    let json =
        serde_json::to_vec(&analysis).map_err(|error| PixelsError::Format(error.to_string()))?;
    let digest = store.put_analysis(&json)?;
    let hash = Hash(digest.hex());
    if let Err(error) = store.analysis_index().put(&analysis.key, &digest) {
        log(
            "photo_analysis_index_unwritten",
            &json!({"analysis": hash.0, "message": error.to_string()}),
        );
    }
    let analysis = Arc::new(analysis);
    remember(&hash, &analysis);
    Ok((hash, analysis))
}

/// A mask of shares 0..255 at the corner samples of the cells of a picture stored as an `r8`
/// set of cell 4 (its tiles of nothing left out): its hash.
///
/// # Errors
/// A tile or the set cannot be written.
pub fn mask_set(store: &Store, mask: &Plane<u8>) -> Result<Hash, PixelsError> {
    let base = TileSet::new(Format::R8, mask.width, mask.height, detect::CELL);
    let set = write_r8(store, &base, (0, 0), mask, true)?;
    let digest = store.put_set(&set)?;
    Ok(Hash(digest.hex()))
}

/// The six parts stored, each as [`mask_set`].
fn parts_of(store: &Store, planes: &[Plane<u8>; parts::COUNT]) -> Result<Parts, PixelsError> {
    let [background, hair, body_skin, face_skin, clothes, others] = planes;
    Ok(Parts {
        background: mask_set(store, background)?,
        hair: mask_set(store, hair)?,
        body_skin: mask_set(store, body_skin)?,
        face_skin: mask_set(store, face_skin)?,
        clothes: mask_set(store, clothes)?,
        others: mask_set(store, others)?,
    })
}
