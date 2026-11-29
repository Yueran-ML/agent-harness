//! What the stack keeps between draws, and how it reads the sets of the pixel store (spec §5,
//! §6.3, §6.4 item 7).
//!
//! The tiles and their pyramids are the store's own (`Store::tile`, `Store::mips`), read through
//! `columbina_pixels::read_rgba` and its kin at the level drawn; the grades of adjustment layers
//! made ready are the colour's (`Colouring::adjust_grade`). What is kept here is what the store
//! does not keep in the form the stack uses: the fields of liquify layers read whole, the keys of
//! the analyses of beauty and reshape layers, and the hashes found missing, each logged once.
//!
//! A tile or a set that cannot be read (deleted by hand, unreadable) is drawn as its set's fill:
//! a tile left out of a pixel layer is transparent, of a mask its fill, of a field no
//! displacement; a set left out altogether is a transparent layer, no mask, no warp. Each is
//! told to the draw (`missing`), which says so in `Drawn::missing_pixels`. A field and the key of
//! an analysis are kept as they were read, with what was missing, until they are let go of
//! (`StackCache::forget_lost`).
//!
//! The reach of a warp ([`super::reach`]) is told by the look alone, but how far a field
//! displaces is in its tiles: so the largest displacement of each field is remembered here, by
//! its hash, each time that it is used, for every drawer of the engine ([`known_reach`]).

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use columbina_model::beauty::Reshape;
use columbina_model::layers::Hash;
use columbina_pixels::{
    read_field, read_r8, read_rgba, Digest, Format, PixelsError, Plane, Rect, Store, TileSet,
};
use columbina_warp::Field;
use serde_json::json;

/// How many fields of liquify layers are kept read, those used last.
const FIELDS_KEPT: usize = 8;

/// How many keys of analyses are kept, those read last.
const ANALYSES_KEPT: usize = 64;

/// How many reaches of warps are remembered, those found last.
const REACHES_KEPT: usize = 256;

/// A field read whole, by the digest of its set: the field, the length of its longest
/// displacement, and whether a tile of it could not be read (and is no displacement).
type KeptField = (Digest, Arc<Field>, f64, bool);

/// What the stack of a drawer keeps between draws.
#[derive(Debug, Default)]
pub struct StackCache {
    /// The fields of liquify layers read whole, the last used last.
    fields: Vec<KeptField>,
    /// The key of the picture of each analysis read (none of one that cannot be read), the last
    /// read last.
    analyses: Vec<(Digest, Option<String>)>,
    /// The hashes logged as missing, each once.
    logged: HashSet<String>,
}

/// The number of samples across and down of `rect`; none of either where it is empty.
#[must_use]
pub(super) fn size_of(rect: Rect) -> (u32, u32) {
    let side = |from: i64, to: i64| u32::try_from(to.saturating_sub(from).max(0)).unwrap_or(0);
    (side(rect.x0, rect.x1), side(rect.y0, rect.y1))
}

impl StackCache {
    /// Let go of what is kept as not read (a field, a tile of which was not there; an analysis),
    /// so that it is read again: it may be there by now.
    pub(super) fn forget_lost(&mut self) {
        self.fields.retain(|(_, _, _, lost)| !lost);
        self.analyses.retain(|(_, key)| key.is_some());
    }

    /// Log once that `what` of `hash` could not be read, and tell the draw.
    fn lost(&mut self, hash: &str, what: &str, missing: &mut bool) {
        *missing = true;
        if self.logged.len() > 4096 {
            self.logged.clear();
        }
        if self.logged.insert(hash.to_owned()) {
            crate::log::log("pixels_missing", &json!({ "hash": hash, "what": what }));
        }
    }

    /// The set that `hash` names, where it is of `format`: none where it cannot be read or is of
    /// another format, which is told (`missing`) and logged once.
    pub(super) fn set(
        &mut self,
        store: &Store,
        hash: &Hash,
        format: Format,
        missing: &mut bool,
    ) -> Option<Arc<TileSet>> {
        let Some(digest) = Digest::parse(&hash.0) else {
            self.lost(&hash.0, "set", missing);
            return None;
        };
        match store.set(&digest) {
            Ok(set) if set.format == format => Some(set),
            _ => {
                self.lost(&hash.0, "set", missing);
                None
            }
        }
    }

    /// What `read` reads of `set`, every tile of it that cannot be read taken as the set's fill
    /// (left out of it, and read again), told and logged; none where the set itself cannot be
    /// read so.
    fn tolerant<T>(
        &mut self,
        set: &TileSet,
        missing: &mut bool,
        read: impl Fn(&TileSet) -> Result<Plane<T>, PixelsError>,
    ) -> Option<Plane<T>> {
        let mut reading = set.clone();
        for _ in 0..=set.tiles.len() {
            match read(&reading) {
                Ok(plane) => return Some(plane),
                Err(PixelsError::Missing(digest)) => {
                    self.lost(&digest.hex(), "tile", missing);
                    let gone: Vec<(u32, u32, Option<Digest>)> = reading
                        .tiles
                        .iter()
                        .filter(|placed| placed.2 == digest)
                        .map(|placed| (placed.0, placed.1, None))
                        .collect();
                    if gone.is_empty() {
                        return None;
                    }
                    reading = reading.with(gone);
                }
                Err(error) => {
                    self.lost(&set.digest().hex(), &error.to_string(), missing);
                    return None;
                }
            }
        }
        None
    }

    /// The samples of `rect` of `set` (`rgba16f`, cell 1) at `level`, premultiplied, transparent
    /// outside it and where it cannot be read.
    pub(super) fn rgba(
        &mut self,
        store: &Store,
        set: &TileSet,
        rect: Rect,
        level: u32,
        missing: &mut bool,
    ) -> Plane<[f32; 4]> {
        let (width, height) = size_of(rect);
        self.tolerant(set, missing, |set| read_rgba(store, set, rect, level))
            .filter(|plane| plane.width == width && plane.height == height)
            .unwrap_or_else(|| Plane::new(width, height, [0.0; 4]))
    }

    /// The bytes of `rect` of `set` (`r8`) at `level`, its fill outside it; none where it cannot
    /// be read at all.
    pub(super) fn r8(
        &mut self,
        store: &Store,
        set: &TileSet,
        rect: Rect,
        level: u32,
        missing: &mut bool,
    ) -> Option<Plane<u8>> {
        let (width, height) = size_of(rect);
        self.tolerant(set, missing, |set| read_r8(store, set, rect, level))
            .filter(|plane| plane.width == width && plane.height == height)
    }

    /// The field of the liquify layer whose set is `hash` (`rg16f`, its cells' corners), read
    /// whole and kept; none where it cannot be read.
    pub(super) fn field(
        &mut self,
        store: &Store,
        hash: &Hash,
        missing: &mut bool,
    ) -> Option<Arc<Field>> {
        let digest = Digest::parse(&hash.0);
        if let Some(at) = self
            .fields
            .iter()
            .position(|(kept, _, _, _)| Some(*kept) == digest)
        {
            let kept = self.fields.remove(at);
            let field = Arc::clone(&kept.1);
            if kept.3 {
                self.lost(&hash.0, "tile", missing);
            } else {
                // It may be remembered no more, or as a drawer that lacked a tile of it found it.
                remember_reach(&field_key(hash), kept.2);
            }
            self.fields.push(kept);
            return Some(field);
        }
        let set = self.set(store, hash, Format::Rg16f, missing)?;
        let whole = Rect {
            x0: 0,
            y0: 0,
            x1: i64::from(set.width),
            y1: i64::from(set.height),
        };
        let mut lost = false;
        let data = self.tolerant(&set, &mut lost, |set| read_field(store, set, whole));
        *missing |= lost;
        let data = data?;
        let field = Arc::new(Field {
            cell: cell_of(set.cell),
            data,
        });
        let reach = largest(&field);
        remember_reach(&field_key(hash), reach);
        if let Some(digest) = digest {
            self.fields.push((digest, Arc::clone(&field), reach, lost));
            if self.fields.len() > FIELDS_KEPT {
                self.fields.remove(0);
            }
        }
        Some(field)
    }

    /// The key of the picture that the analysis `hash` is of (§13.2.4); none where it cannot be
    /// read, which is told (`missing`).
    pub(super) fn analysis_key(
        &mut self,
        store: &Store,
        hash: &Hash,
        missing: &mut bool,
    ) -> Option<String> {
        let Some(digest) = Digest::parse(&hash.0) else {
            self.lost(&hash.0, "analysis", missing);
            return None;
        };
        let kept = self
            .analyses
            .iter()
            .find(|(kept, _)| *kept == digest)
            .map(|(_, key)| key.clone());
        let key = if let Some(key) = kept {
            key
        } else {
            let key = store.analysis(&digest).ok().and_then(|json| key_of(&json));
            self.analyses.push((digest, key.clone()));
            if self.analyses.len() > ANALYSES_KEPT {
                self.analyses.remove(0);
            }
            key
        };
        if key.is_none() {
            self.lost(&hash.0, "analysis", missing);
        }
        key
    }
}

/// Whether the mask of an analysis that `hash` names can be read from `store` as the layers read
/// one: a set of `r8`, of cells of more than a pixel, with all its tiles, which are of `r8` too.
#[must_use]
pub(super) fn readable(store: &Store, hash: &Hash) -> bool {
    let of_r8 = |digest: &Digest| {
        store
            .tile(digest)
            .is_ok_and(|tile| tile.format() == Format::R8)
    };
    Digest::parse(&hash.0)
        .and_then(|digest| store.set(&digest).ok())
        .is_some_and(|set| {
            set.format == Format::R8
                && set.cell > 1
                && set.tiles.iter().all(|placed| of_r8(&placed.2))
        })
}

/// The key that the compact JSON of an analysis names (`Analysis::key`).
fn key_of(json: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(json).ok()?;
    value.get("key")?.as_str().map(str::to_owned)
}

/// The cell of a set as the warp crate takes it: picture pixels each way.
#[allow(clippy::cast_precision_loss, reason = "a cell of a few pixels")]
fn cell_of(cell: u32) -> f32 {
    cell.max(1) as f32
}

/// The length of the longest displacement of `field`, picture pixels: how far about a pixel a
/// warp by it reads what is below it.
#[must_use]
pub(super) fn largest(field: &Field) -> f64 {
    field
        .data
        .data
        .iter()
        .map(|value| f64::from(value[0]).hypot(f64::from(value[1])))
        .filter(|length| length.is_finite())
        .fold(0.0, f64::max)
}

/// The reaches of the warps found last, by the key of each ([`field_key`], [`reshape_key`]), in
/// picture pixels.
fn reaches() -> &'static Mutex<Vec<(String, f64)>> {
    static REACHES: OnceLock<Mutex<Vec<(String, f64)>>> = OnceLock::new();
    REACHES.get_or_init(Mutex::default)
}

/// Remember that the warp of `key` displaces by `largest` picture pixels at most.
pub(super) fn remember_reach(key: &str, largest: f64) {
    let mut kept = reaches().lock().unwrap_or_else(PoisonError::into_inner);
    kept.retain(|(known, _)| known != key);
    kept.push((key.to_owned(), largest.max(0.0)));
    if kept.len() > REACHES_KEPT {
        kept.remove(0);
    }
}

/// How far the warp of `key` displaces, picture pixels, where a drawer found it.
#[must_use]
pub(super) fn known_reach(key: &str) -> Option<f64> {
    reaches()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|(known, _)| known == key)
        .map(|(_, largest)| *largest)
}

/// The key that the reach of the field of a liquify layer is remembered by.
#[must_use]
pub(super) fn field_key(field: &Hash) -> String {
    format!("field:{}", field.0)
}

/// The key that the reach of the field of a reshape layer is remembered by: all of its settings
/// and its analysis, which the field is made of.
#[must_use]
pub(crate) fn reshape_key(reshape: &Reshape) -> String {
    format!(
        "reshape:{}",
        serde_json::to_string(reshape).unwrap_or_default()
    )
}
