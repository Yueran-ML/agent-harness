//! What an entry of the render cache is known by: a digest of everything that decides its pixels.
//!
//! There are two kinds of key, each of one frame:
//!
//! - the key of a frame of a **clip** ([`ClipDigest::frame`]): the picture that the source side of
//!   the clip makes (its source, its retime, its composition, its stabilizer), before its grade
//!   and before it is put on the picture of the timeline. The Smart and the User cache of a clip
//!   keep these;
//! - the key of a frame of a **span** of a timeline ([`Keys::span_frame`]): the picture after
//!   every layer is drawn, before the grade of the timeline, the subtitles and the output.
//!
//! A key is made from the project **as it is written**: a clip, its media, its group and a
//! transition are serialized as the project file has them, the fields that do not decide the
//! pixels are taken away by name ([`CLIP_NEVER`], [`CLIP_AFTER_SOURCE`], [`MEDIA_NEVER`],
//! [`GROUP_NEVER`], [`TRANSITION_NEVER`]), and what is left is hashed in one canonical form. An
//! object that is left empty by what is taken away is taken away too, as the file writes no
//! empty object of what it leaves out: media whose `ai` holds only its transcript is hashed as
//! media with no `ai`. So a field that the model gains is in the keys from the day it is
//! written, and has to be taken out by name, with a reason, if it does not decide pixels: the
//! mistake that is left to make is a cache that is asked for less often than it could be, never
//! a stale picture. The timeline, its tracks and the project, which are too large to be written
//! for a key, are taken apart field by field with no `..`, so that a new field of theirs does
//! not compile here until it is given its place.
//!
//! Where a clip lies on its timeline is not in a key, nor is any id but that of media, any
//! name, any marker, or anything of the sound: a clip that is moved keeps its entries, and so
//! does the frame of a span whose layers moved together (a ripple).
//!
//! What decides pixels and is not in the project comes in through [`Outside`], the one place
//! for it: the contents of the LUT files, the tier that a source is decoded at, the RAW
//! settings that a clip is developed with, the size that a composition is drawn at.
//!
//! Of the marks of a clip and the settings of the render cache, which are taken out, one bit
//! decides pixels and is in the digest of each clip: whether the clip is drawn through an
//! intermediate picture of its source ([`columbina_model::render_cache::held`], RC16). So a
//! change of the mode or of a mark that turns that route on or off changes the keys of the
//! clip, and an entry of one route is never taken for the other.
//!
//! Two things that the models of the Neural Engine do to the source of a clip are in the
//! digest of its source side beside that bit, since nothing written of the source side holds
//! them: `UltraNR`, which is set on its grade (taken out of that digest) and done to the source
//! before it ([`columbina_model::grade::ai::source_nr`]); and the Super Scale in force for its
//! media, whose factor in Auto mode follows the other timelines of the project
//! ([`columbina_model::super_scale::in_force_all`], made once for the keys of a timeline). What
//! the models made is not in the project, and a frame drawn without it is never cached, so no
//! key has it.
//!
//! What a key cannot see: the fonts of the system (a title is drawn with the font of that name
//! that is installed), a file changed in its middle with its length, its time and its ends
//! kept (as for proxies), and code that changes pixels without [`CACHE_VERSION`] raised.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use columbina_model::ai::ProjectAi;
use columbina_model::grade::Group;
use columbina_model::project::{
    Clip, Id, Media, Project, Source, Timeline, Track, TrackKind, Transition,
};
use columbina_model::render_cache::{self, CacheSettings};
use columbina_model::super_scale::SuperScale;
use columbina_model::Shared;
use serde::Serialize;
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};

/// The version of what the engine draws, as the cache knows it. **Raise it in every batch that
/// changes a pixel** of what is cached (the compositor, the resolver, text, colour, decoding):
/// every key changes with it, and the entries of the old ones are deleted as room is wanted.
/// 2: clips of Optical Flow and of camera raw drawn through an intermediate picture (RC16), and
/// the RAW settings in force in the keys of the clips of camera raw.
/// 3: the features of the Neural Engine: `UltraNR` and the Super Scale in force in the keys of
/// the clips, the frame interpolation and the Super Scale of the output of the project in the
/// settings of every key, clips of `UltraNR` drawn through an intermediate picture, the Smooth
/// Cut, and the objects left empty by what is taken away taken away too.
/// 4: composition textures and held intermediate pictures use the picture tent filter when
/// the clip is shown smaller than its fitted size.
/// 5: the clips inside a nested clip are graded with the planes of their nodes of models (Magic
/// Mask and the others of the Color page), at the source frame that each layer draws.
/// 6: Face Refinement tracks the handles of transitions, so that a clip in a transition is
/// drawn with its face planes there too.
pub const CACHE_VERSION: u32 = 6;

/// The fields of a clip, as it is written, that decide no pixel: what it is known by and
/// called, where it lies on its timeline, what it is linked to, whether it is on (a clip that
/// is off is not drawn at all: [`Keys::span_frame`] leaves it out), its markers, and its sound,
/// its sound by models among it. Its motion estimation (`ai.motion`) decides the pictures
/// between two of its source, and stays.
pub const CLIP_NEVER: &[&str] = &[
    "id",
    // The marks of the render cache say whether a picture is cached, not what it is, but for
    // one thing: with the mode of the project, Render Cache Fusion Output decides whether a clip
    // of Optical Flow or of camera raw is drawn through an intermediate picture (RC16), which
    // the digest of the clip has apart, as one bit ([`digest_of`]).
    "cache",
    "start",
    "name",
    "markers",
    "link",
    "enabled",
    "gain_db",
    "pan",
    "audio_fade_in",
    "audio_fade_out",
    "eq",
    "effects",
    "pitch_correction",
    "pitch",
    "channels",
    // Voice Isolation, the Dialogue Leveler, the Dialogue Separator and the Music Remixer of
    // the clip: of its sound.
    "ai.sound",
];

/// The fields of a clip that decide pixels only after the picture that its own cache keeps:
/// they are in the keys of a span, and not in those of the clip, so that a change of the grade
/// or of the place of a clip keeps the entries of the clip. The size that a composition is
/// drawn at follows the scale of the transform by steps; it comes in through
/// [`Beside::drawn`].
pub const CLIP_AFTER_SOURCE: &[&str] = &[
    "grade",
    "group",
    "transform",
    "crop",
    "composite",
    "fade_in",
    "fade_out",
];

/// The fields of media, as it is written, that decide no pixel of a clip of it: what it is
/// known by and called, where its file is (a file that is moved, or found again, is the same
/// pictures: its identity is its length, its time and the digest of its ends), its bin, its
/// marks, its proxy (the cache is made of originals only; another tier comes in through
/// [`Beside::tier`]), what the slate says of it (camera, angle, scene, shot and take), its
/// sound, its timecode and its reel, and which source of camera raw read it when it was taken
/// in (`read_by`: it is what is told of the media when that plugin is gone, and chooses no
/// source; the source that reads the file is whichever claims it when it is read, and what
/// that source develops comes in through [`Beside::raw`] and the version of the engine; that it
/// makes a clip of the media one of camera raw, which may be drawn through an intermediate
/// picture of its source, is in the one bit of RC16 that the digest of the clip has), and what
/// the features of the Neural Engine found in it or made of it (its transcript, its people, the
/// class of its sound, its beats, and the file that Super Scale made of it). Its own Super
/// Scale (`ai.super_scale`) decides its pictures, and stays.
pub const MEDIA_NEVER: &[&str] = &[
    "id",
    "path",
    "name",
    "bin",
    "slate",
    "read_by",
    "mark_in",
    "mark_out",
    "proxy",
    "audio_config",
    "facts.audio",
    "facts.timecode",
    "facts.reel",
    "facts.time_reference",
    // What was said in it, and by whom: words, not pixels.
    "ai.transcript",
    // Who is seen in it: names for bins and searches, not pixels.
    "ai.people",
    // The class of its sound: of its sound.
    "ai.sound",
    // Its beats: times to snap to, of its sound.
    "ai.beats",
    // Where the file that Super Scale made of it is, as `proxy` is: the Super Scale that it
    // is made by is `ai.super_scale`, or that of the output, which the digest of a clip has.
    "ai.scaled",
];

/// The fields of a group that decide no pixel: its id and its name. Its two grades do.
pub const GROUP_NEVER: &[&str] = &["id", "name"];

/// The fields of a transition that decide no pixel: its id, the ids of its two clips (their
/// keys stand for them), and the levels of its crossfade, which are of the sound.
pub const TRANSITION_NEVER: &[&str] = &[
    "id",
    "left",
    "right",
    "fade_in_level_db",
    "fade_out_level_db",
];

/// What an entry is known by: the first 128 bits of a SHA-256.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key([u8; 16]);

impl Key {
    /// The key of these bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Its bytes.
    #[must_use]
    pub const fn bytes(self) -> [u8; 16] {
        self.0
    }

    /// It in 32 digits of hexadecimal, in small letters: the name of its file.
    #[must_use]
    pub fn hex(self) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut text = String::with_capacity(32);
        for byte in self.0 {
            text.push(char::from(DIGITS[usize::from(byte >> 4)]));
            text.push(char::from(DIGITS[usize::from(byte & 15)]));
        }
        text
    }

    /// The key that 32 digits of hexadecimal in small letters are, or none of any other text.
    #[must_use]
    pub fn from_hex(text: &str) -> Option<Self> {
        let digits = text.as_bytes();
        if digits.len() != 32 {
            return None;
        }
        let mut bytes = [0u8; 16];
        for (at, byte) in bytes.iter_mut().enumerate() {
            *byte = (digit(digits[2 * at])? << 4) | digit(digits[2 * at + 1])?;
        }
        Some(Self(bytes))
    }
}

/// What a digit of hexadecimal in small letters counts.
fn digit(letter: u8) -> Option<u8> {
    match letter {
        b'0'..=b'9' => Some(letter - b'0'),
        b'a'..=b'f' => Some(letter - b'a' + 10),
        _ => None,
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex())
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({})", self.hex())
    }
}

/// What is hashed into a key, each part in a form that no other part can be read as: a number
/// in a fixed width, a text after its length, a value after a letter for its kind.
struct Hashed(Sha256);

impl Hashed {
    /// The beginning of a key of the kind that `domain` names: two keys of two kinds are never
    /// the same for the same parts.
    fn new(domain: &str) -> Self {
        let mut hashed = Self(Sha256::new());
        hashed.text(domain);
        hashed
    }

    fn byte(&mut self, byte: u8) {
        self.0.update([byte]);
    }

    fn whole(&mut self, number: u64) {
        self.0.update(number.to_le_bytes());
    }

    fn signed(&mut self, number: i64) {
        self.0.update(number.to_le_bytes());
    }

    fn text(&mut self, text: &str) {
        self.whole(text.len() as u64);
        self.0.update(text.as_bytes());
    }

    fn key(&mut self, key: Key) {
        self.0.update(key.0);
    }

    /// A value as it is written, in the one form that it has whatever order its names were
    /// written in: the names of an object in the order of their bytes; a whole number as its 64
    /// bits, any other number as the bits of its double.
    fn value(&mut self, value: &Value) {
        match value {
            Value::Null => self.byte(b'n'),
            Value::Bool(true) => self.byte(b't'),
            Value::Bool(false) => self.byte(b'f'),
            Value::Number(number) => {
                if let Some(whole) = number.as_i64() {
                    self.byte(b'i');
                    self.signed(whole);
                } else if let Some(whole) = number.as_u64() {
                    self.byte(b'u');
                    self.whole(whole);
                } else if let Some(double) = number.as_f64() {
                    self.byte(b'd');
                    self.whole(double.to_bits());
                } else {
                    self.byte(b'x');
                    self.text(&number.to_string());
                }
            }
            Value::String(text) => {
                self.byte(b's');
                self.text(text);
            }
            Value::Array(items) => {
                self.byte(b'a');
                self.whole(items.len() as u64);
                for item in items {
                    self.value(item);
                }
            }
            Value::Object(fields) => {
                self.byte(b'o');
                self.whole(fields.len() as u64);
                let mut names: Vec<&String> = fields.keys().collect();
                names.sort_unstable();
                for name in names {
                    self.text(name);
                    if let Some(field) = fields.get(name.as_str()) {
                        self.value(field);
                    }
                }
            }
        }
    }

    fn finish(self) -> Key {
        let digest = self.0.finalize();
        let mut bytes = [0u8; 16];
        bytes.copy_from_slice(&digest[..16]);
        Key(bytes)
    }
}

/// The key of a value as it is written, of the kind that `domain` names: the canonical form of
/// every key here, by itself, so that it can be held to fixed keys (what a key is must not
/// change from one build to the next, or every cache is lost without a word).
#[must_use]
pub fn key_of_value(domain: &str, value: &Value) -> Key {
    let mut hashed = Hashed::new(domain);
    hashed.value(value);
    hashed.finish()
}

/// A thing of the model as the project file has it. Nothing of the model fails to be written
/// (its maps are named by texts); were one to fail, it is hashed as what the failure says, with
/// a mark that no text of a project begins with.
fn written<T: Serialize>(thing: &T) -> Value {
    serde_json::to_value(thing).unwrap_or_else(|error| Value::String(format!("\u{0}{error}")))
}

/// `value` without the field at `path`, whose parts are parted by full stops: `facts.audio` is
/// the field `audio` of the field `facts`. A path that leads nowhere takes nothing away. An
/// object on the way that is left empty is taken away too, up the path: the project writes no
/// empty object of what it leaves out (media whose `ai` would be `{}` is written with no `ai`),
/// so what is hashed of a thing that held only what is taken away is what is hashed of one that
/// never held it.
fn take(value: &mut Value, path: &str) {
    let Value::Object(fields) = value else {
        return;
    };
    if let Some((first, rest)) = path.split_once('.') {
        let Some(inner) = fields.get_mut(first) else {
            return;
        };
        take(inner, rest);
        if inner.as_object().is_some_and(Map::is_empty) {
            fields.remove(first);
        }
    } else {
        fields.remove(path);
    }
}

/// `value` without the fields at `paths`.
fn without(mut value: Value, paths: &[&str]) -> Value {
    for path in paths {
        take(&mut value, path);
    }
    value
}

/// What draws: the version of the engine's pictures, and the kind of the graphics card. A
/// software adapter and a card do not round alike, so what one drew is not shown as the
/// other's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Engine {
    /// [`CACHE_VERSION`], of this build.
    pub version: u32,
    /// Whether the pictures are drawn by a software adapter.
    pub software: bool,
}

impl Engine {
    /// This build, drawing on a card, or on a software adapter.
    #[must_use]
    pub const fn of_this_build(software: bool) -> Self {
        Self {
            version: CACHE_VERSION,
            software,
        }
    }
}

/// What decides the pixels of one clip and is not written in it.
///
/// **This is the place where the RAW settings and the tier of a RAW source enter the key**, and
/// where whatever a source that is not media needs beside what is written of it enters: the
/// caller gives what the clip is in fact developed and decoded with (the settings of the clip
/// over the defaults of the project and of the file), as it would be written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beside {
    /// The tier that the source is decoded at: 0 is the whole of the original, which is what
    /// the cache is made of; a caller that ever caches another tier gives it another number.
    pub tier: u32,
    /// The RAW settings that the clip is developed with, as they are written, where its source
    /// is RAW; none of any other.
    pub raw: Option<Value>,
    /// The size that the picture of the source side is drawn at, where it is drawn by itself (a
    /// composition, a stabilizer, a retime that is cached): it follows the size of the timeline
    /// and the scale of the clip by steps, and the largest side of a texture of the card.
    pub drawn: Option<(u32, u32)>,
}

/// What decides pixels and is not in the project: what the caller knows of the files and of
/// the card.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outside {
    /// The digest of the contents of each LUT file that the project names, by its path as the
    /// project has it; a file that cannot be read is left out, or given a text that says so.
    /// All of them are in every key of the project: a LUT changed on the disk is rare, and
    /// which grade reads which file is not asked here.
    pub luts: BTreeMap<String, String>,
    /// What is beside each clip that has something beside it, by the id of the clip.
    pub clips: BTreeMap<Id, Beside>,
}

impl Outside {
    /// What is beside the clip `id`: what was given, or nothing (the whole original, no RAW
    /// settings, no size).
    fn beside(&self, id: &str) -> Beside {
        self.clips.get(id).cloned().unwrap_or_default()
    }
}

/// The two digests of a clip: of what decides the picture of its source side, and of what
/// decides its layer on the picture of the timeline. The key of a frame is made of one of them
/// and of how many frames the frame is after the first of the clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipDigest {
    source: Key,
    whole: Key,
}

impl ClipDigest {
    /// The digest of what decides the picture of the source side of the clip, at every frame.
    #[must_use]
    pub const fn source(self) -> Key {
        self.source
    }

    /// The digest of what decides the layer of the clip, at every frame: the source side, and
    /// the grade, the group, the transform, the crop, the composite mode and the fades.
    #[must_use]
    pub const fn whole(self) -> Key {
        self.whole
    }

    /// The key of the picture of the source side at the frame `k` of the clip, counted from its
    /// first, 0: the key of the Smart and of the User cache of a clip.
    ///
    /// `k` may be below 0, or the length of the clip and above: at a transition a clip is seen
    /// beyond its ends, and those frames have keys as the others have
    /// ([`Keys::frames_of_clip`] tells where its first frame is).
    #[must_use]
    pub fn frame(self, k: i64) -> Key {
        let mut hashed = Hashed::new("columbina.cache.clip-frame");
        hashed.key(self.source);
        hashed.signed(k);
        hashed.finish()
    }
}

/// A clip that is on, on a track of picture that is on.
#[derive(Clone, Debug)]
struct Placed {
    id: Id,
    start: i64,
    length: i64,
    digest: ClipDigest,
}

/// A transition, as the keys of a span have it.
#[derive(Clone, Copy, Debug)]
struct Meeting {
    /// The frame of the cut: where the clip at its right starts.
    cut: i64,
    /// How many frames it lasts: it shows nothing further than that from its cut, at either
    /// side, however it is aligned.
    length: i64,
    /// What is written of it.
    written: Key,
    /// The digest of the layer of each of its two clips, and whether each is on.
    sides: [(Key, bool); 2],
}

/// The clips and the transitions of a track of picture that is on.
#[derive(Clone, Debug, Default)]
struct Row {
    /// The clips that are on, in the order of their start.
    clips: Vec<Placed>,
    transitions: Vec<Meeting>,
}

/// The keys of a timeline: of every frame of each of its clips of picture, and of every frame
/// of its spans. Made once for a state of the project ([`Keys::of`]), then asked frame by frame
/// at the cost of one small hash.
#[derive(Clone, Debug)]
pub struct Keys {
    settings: Key,
    /// The tracks of picture that are on, from the bottom up.
    rows: Vec<Row>,
    /// Where each clip is: its row and its place in the row.
    places: HashMap<Id, (usize, usize)>,
}

impl Keys {
    /// The keys of `timeline` of `project`, as `engine` draws it with what is `outside`.
    #[must_use]
    pub fn of(project: &Project, timeline: &Timeline, engine: Engine, outside: &Outside) -> Self {
        Self::of_memo(project, timeline, engine, outside, &mut Memo::default())
    }

    /// The keys of `timeline` of `project`, as [`Keys::of`] makes them, the digest of each clip
    /// of the timeline taken from `memo` where the clip, its media, its group, what is beside
    /// it and the settings are as they were when it was made, and made again of the others:
    /// what keeps the keys of a timeline up to date as it is edited without writing every clip
    /// again. `memo` is left with what this making was made of.
    #[must_use]
    pub fn of_memo(
        project: &Project,
        timeline: &Timeline,
        engine: Engine,
        outside: &Outside,
        memo: &mut Memo,
    ) -> Self {
        // Every field of a project, by name: one that is added has to be given its place.
        let Project {
            schema: _,
            next_id: _,
            bins: _,
            media,
            // The other timelines come in with the clips that are cut from their tracks
            // ([`Inside::track`]).
            timelines,
            groups,
            color: _,
            photos: _,
            albums: _,
            // What the project sets of the developing of camera raw comes in with what is in
            // force for each clip, which the caller gives ([`Beside::raw`]).
            raw: _,
            // The settings of the render cache say what is cached and how it is written (the
            // format is beside the key in the store), and decide no pixel of what is drawn but
            // for one bit of each clip: whether, by the mode and its mark, it is drawn through
            // an intermediate picture (RC16), which its digest has ([`digest_of`]).
            cache,
            // Its frame interpolation and the Super Scale of its output come in with the
            // settings ([`settings_of`]), and the Super Scale in force for each media with the
            // digests of its clips; the rest of it draws no pixel.
            ai: _,
        } = project;
        let settings = settings_of(project, timeline, engine, outside);
        memo.begin(settings);
        let with = With {
            settings,
            cache: *cache,
            media: media.iter().map(|m| (m.id.as_str(), m)).collect(),
            groups: groups.iter().map(|g| (g.id.as_str(), g)).collect(),
            timelines,
            outside,
            scales: columbina_model::super_scale::in_force_all(project),
        };
        let mut inside = Inside::new();
        let mut rows = vec![];
        let mut places = HashMap::new();
        for track in &timeline.tracks {
            // Every field of a track, by name.
            let Track {
                id: _,
                kind,
                name: _,
                color: _,
                enabled,
                locked: _,
                clips,
                transitions,
                language: _,
                cues: _,
                audio: _,
                // Subtitles, styled or not, are drawn after the picture that a span keeps.
                caption_style: _,
                // Of its sound.
                category: _,
            } = &**track;
            if *kind != TrackKind::Video || !*enabled {
                continue;
            }
            let digests: HashMap<&str, (ClipDigest, i64, bool)> = clips
                .iter()
                .map(|clip| {
                    let digest = memo.digest(&with, clip, &mut inside);
                    (clip.id.as_str(), (digest, clip.start, clip.enabled))
                })
                .collect();
            let mut row = Row::default();
            for clip in clips.iter().filter(|clip| clip.enabled) {
                let Some((digest, _, _)) = digests.get(clip.id.as_str()) else {
                    continue;
                };
                places.insert(clip.id.clone(), (rows.len(), row.clips.len()));
                row.clips.push(Placed {
                    id: clip.id.clone(),
                    start: clip.start,
                    length: clip.length,
                    digest: *digest,
                });
            }
            for transition in transitions {
                if let Some(meeting) = meeting_of(transition, &digests) {
                    row.transitions.push(meeting);
                }
            }
            rows.push(row);
        }
        memo.end();
        Self {
            settings,
            rows,
            places,
        }
    }

    /// The digest of everything that every key of the timeline has in it: the engine, the size
    /// and the rate of the timeline, the colour settings of the project, its frame interpolation
    /// and the Super Scale of its output, the LUT files.
    #[must_use]
    pub const fn settings(&self) -> Key {
        self.settings
    }

    /// The clip `id`, where it is on, on a track of picture that is on.
    fn placed(&self, id: &str) -> Option<&Placed> {
        let (row, at) = *self.places.get(id)?;
        self.rows.get(row)?.clips.get(at)
    }

    /// The two digests of the clip `id`; none of a clip that is not drawn (it is off, or its
    /// track is, or it is not of picture, or not of this timeline).
    #[must_use]
    pub fn clip(&self, id: &str) -> Option<ClipDigest> {
        self.placed(id).map(|placed| placed.digest)
    }

    /// The frames of the timeline that the clip `id` lies over, from the first to the one after
    /// the last; none of a clip that is not drawn.
    #[must_use]
    pub fn frames_of_clip(&self, id: &str) -> Option<(i64, i64)> {
        self.placed(id)
            .map(|placed| (placed.start, placed.start + placed.length))
    }

    /// The key of the picture of the source side of the clip `id` at the frame `frame` of the
    /// timeline; none where the clip is not drawn or does not lie over the frame.
    #[must_use]
    pub fn clip_frame(&self, id: &str, frame: i64) -> Option<Key> {
        let placed = self.placed(id)?;
        let k = frame - placed.start;
        (0..placed.length)
            .contains(&k)
            .then(|| placed.digest.frame(k))
    }

    /// The frame after the last that a clip that is drawn lies over; 0 of a timeline that
    /// draws none.
    #[must_use]
    pub fn end(&self) -> i64 {
        self.rows
            .iter()
            .flat_map(|row| row.clips.iter())
            .map(|placed| placed.start + placed.length)
            .max()
            .unwrap_or(0)
            .max(0)
    }

    /// The ids of the clips that are drawn, track by track from the bottom up, each track in
    /// the order of the starts.
    pub fn clips(&self) -> impl Iterator<Item = &str> {
        self.rows
            .iter()
            .flat_map(|row| row.clips.iter().map(|placed| placed.id.as_str()))
    }

    /// The key of the picture of the timeline at `frame` after every layer is drawn, before the
    /// grade of the timeline, the subtitles and the output: the key of the cache of a span.
    ///
    /// It is made of the layers that there are at the frame, from the bottom up: of each clip
    /// that lies over the frame, the digest of its layer and how far the frame is into it; of
    /// each transition that the frame is no further from than it is long, what is written of
    /// it, the digests of its two clips, and how far the frame is from its cut. A track that
    /// shows nothing at the frame adds nothing: layers that keep their order keep their key on
    /// whatever tracks they are.
    #[must_use]
    pub fn span_frame(&self, frame: i64) -> Key {
        let mut hashed = Hashed::new("columbina.cache.span-frame");
        hashed.key(self.settings);
        for row in &self.rows {
            let after = row.clips.partition_point(|placed| placed.start <= frame);
            if let Some(placed) = after.checked_sub(1).and_then(|at| row.clips.get(at)) {
                let k = frame - placed.start;
                if k < placed.length {
                    hashed.byte(b'c');
                    hashed.key(placed.digest.whole);
                    hashed.signed(k);
                }
            }
            for meeting in &row.transitions {
                let from_cut = frame - meeting.cut;
                if from_cut.abs() <= meeting.length {
                    hashed.byte(b'x');
                    hashed.key(meeting.written);
                    for (side, on) in meeting.sides {
                        hashed.key(side);
                        hashed.byte(u8::from(on));
                    }
                    hashed.signed(from_cut);
                }
            }
        }
        hashed.finish()
    }
}

/// What the digests of the clips of a timeline were made of, kept from one making of its keys
/// to the next ([`Keys::of_memo`]): by the id of each clip, the clip, its media, its group and
/// what is beside it as they were, and its digest. A clip cut from a track of another timeline
/// is never kept (what that track shows is not looked at here), and nothing is kept across a
/// change of the settings of the timeline (its size, its rate, the colour of the project, the
/// LUT files, the engine).
#[derive(Debug, Default)]
pub struct Memo {
    settings: Option<Key>,
    clips: HashMap<Id, Remembered>,
    /// The clips met in this making, whose remembered digests are kept at its end.
    met: HashSet<Id>,
    /// How many digests of clips the last making made, rather than took from here.
    made: usize,
}

/// A digest of a clip, and what it was made of. The clip and its media are held as the project
/// shares them, so that a clip that no edit touched is found as it was by its pointer, without
/// comparing the whole of it (see [`columbina_model::shared`]). Whether it was drawn through an
/// intermediate picture is held too: that changes with the mode of the cache of the project,
/// which neither the clip nor its media holds. So is the Super Scale in force for its media,
/// which the other timelines change in Auto mode.
#[derive(Debug)]
struct Remembered {
    clip: Shared<Clip>,
    media: Option<Shared<Media>>,
    group: Option<Group>,
    beside: Beside,
    held: bool,
    scale: Option<SuperScale>,
    digest: ClipDigest,
}

impl Memo {
    /// How many digests of clips the last making of keys made, rather than took from it: the
    /// clips that changed, or were not met before.
    #[must_use]
    pub const fn made(&self) -> usize {
        self.made
    }

    /// The beginning of a making of keys whose settings are `settings`.
    fn begin(&mut self, settings: Key) {
        if self.settings != Some(settings) {
            self.clips.clear();
            self.settings = Some(settings);
        }
        self.met.clear();
        self.made = 0;
    }

    /// The end of a making: the clips that it did not meet are forgotten.
    fn end(&mut self) {
        let met = std::mem::take(&mut self.met);
        self.clips.retain(|id, _| met.contains(id));
    }

    /// The digest of `clip`, a clip of the timeline whose keys are made: the one remembered,
    /// where all that it is made of is as it was, or one made now and remembered.
    fn digest<'a>(
        &mut self,
        with: &With<'a>,
        clip: &Shared<Clip>,
        inside: &mut Inside<'a>,
    ) -> ClipDigest {
        let media = match &clip.source {
            Source::Media { media, .. } => with.media.get(media.as_str()).copied(),
            Source::Title { .. } | Source::Color { .. } | Source::Nested { .. } => None,
        };
        let group = clip
            .group
            .as_deref()
            .and_then(|id| with.groups.get(id))
            .copied();
        let beside = with.outside.beside(&clip.id);
        let held = media.is_some_and(|media| render_cache::held_with(with.cache, clip, media));
        let scale = with.scale_of(clip);
        let nested = matches!(clip.source, Source::Nested { .. });
        self.met.insert(clip.id.clone());
        if let Some(known) = self.clips.get(&clip.id).filter(|known| {
            !nested
                && known.clip == *clip
                && known.media.as_ref() == media
                && known.group.as_ref() == group
                && known.beside == beside
                && known.held == held
                && known.scale.as_ref() == scale
        }) {
            return known.digest;
        }
        let digest = digest_of(with, clip, inside, 0);
        self.made += 1;
        if !nested {
            self.clips.insert(
                clip.id.clone(),
                Remembered {
                    clip: clip.clone(),
                    media: media.cloned(),
                    group: group.cloned(),
                    beside,
                    held,
                    scale: scale.cloned(),
                    digest,
                },
            );
        }
        digest
    }
}

/// The digest of what every key of a timeline has in it.
fn settings_of(project: &Project, timeline: &Timeline, engine: Engine, outside: &Outside) -> Key {
    // Every field of a timeline, by name: one that is added has to be given its place. Its
    // grade is drawn after the picture that the cache of a span keeps, and its subtitles and
    // its markers lie on its tracks and beside them; the rest is of its sound and its names.
    // What makes it a multicam clip draws nothing: its angles are its tracks, which are hashed
    // with what is on them, and a clip of it shows the track that the clip names whatever the
    // table of angles says; the rest is how it was synced and where the pool keeps it.
    let Timeline {
        id: _,
        name: _,
        rate,
        width,
        height,
        sample_rate: _,
        tracks: _,
        grade: _,
        buses: _,
        vcas: _,
        track_groups: _,
        audio: _,
        start_timecode: _,
        markers: _,
        multicam: _,
    } = timeline;
    let mut hashed = Hashed::new("columbina.cache.settings");
    hashed.whole(u64::from(engine.version));
    hashed.byte(u8::from(engine.software));
    hashed.whole(u64::from(*width));
    hashed.whole(u64::from(*height));
    hashed.whole(u64::from(rate.num));
    hashed.whole(u64::from(rate.den));
    // The whole of the colour settings, the output among them: which of them the input of a
    // source reads is not asked here, so a change of the output makes the keys anew too.
    hashed.value(&written(&project.color));
    // Every field of what the project holds of the features of the Neural Engine, by name. How
    // a clip that sets none estimates motion, and the Super Scale of the output, are hashed as
    // they are written, as the colour settings are, whichever clips they decide; the rest is
    // of words, people, bins and sound, and draws no pixel.
    let ProjectAi {
        speakers: _,
        voices: _,
        people: _,
        faces: _,
        smart_bins: _,
        subtitles: _,
        speaker_detection: _,
        auto_bins: _,
        frame_interpolation,
        output_super_scale,
    } = &project.ai;
    hashed.value(&written(frame_interpolation));
    hashed.value(&written(output_super_scale));
    hashed.whole(outside.luts.len() as u64);
    for (path, digest) in &outside.luts {
        hashed.text(path);
        hashed.text(digest);
    }
    hashed.finish()
}

/// What the digests of the clips of a project are made with: the digest of the settings of
/// the timeline whose keys are made, the settings of the render cache of the project, the media
/// and the groups of the project by their ids, its timelines, what is outside it, and the Super
/// Scale in force for each media that has one, by its id, found once for them all.
struct With<'a> {
    settings: Key,
    cache: CacheSettings,
    media: HashMap<&'a str, &'a Shared<Media>>,
    groups: HashMap<&'a str, &'a Group>,
    timelines: &'a [Shared<Timeline>],
    outside: &'a Outside,
    scales: BTreeMap<Id, SuperScale>,
}

impl With<'_> {
    /// The Super Scale in force for the media that `clip` is cut from; none for a clip of no
    /// media, and for media that has none.
    fn scale_of(&self, clip: &Clip) -> Option<&SuperScale> {
        clip.media().and_then(|id| self.scales.get(id))
    }
}

/// How many timelines deep a clip that is cut from a track of another timeline is followed
/// into what that track shows: as deep as whoever shows such a clip follows it, and no less
/// ([`columbina_model::footage::DEEPEST`]). Below it nothing is in a key, as nothing is drawn
/// from below it.
const DEEPEST: u8 = columbina_model::footage::DEEPEST;

/// The digests of the tracks of other timelines that clips are cut from, each made once for
/// the keys of a timeline: by the id of the timeline, the id of the track, and how deep it was
/// come to, which decides how much further it is followed.
struct Inside<'a> {
    known: HashMap<(&'a str, &'a str, u8), Key>,
}

impl<'a> Inside<'a> {
    fn new() -> Self {
        Self {
            known: HashMap::new(),
        }
    }

    /// The digest of what track `track` of timeline `timeline` shows, come to `depth`
    /// timelines deep: of every clip of the track, where it lies, whether it is on and the
    /// digest of its layer; of every transition of it, what [`Meeting`] has; whether the track
    /// is on; and the rate and the size of its timeline, which decide what frame of it a frame
    /// of the clip is and what its picture is drawn into.
    ///
    /// It is of the whole track, wherever the clip that is cut from it begins and ends: a
    /// change of a part of the track that the clip does not show makes its keys anew all the
    /// same. And it has the whole of each clip, its grade and its place on the picture too,
    /// since what is shown of a track is what its clips are after them.
    ///
    /// What is beside a clip of that track ([`Outside::beside`]) is asked by its own id, as
    /// for a clip of the timeline whose keys are made.
    fn track(&mut self, with: &With<'a>, timeline: &str, track: &str, depth: u8) -> Key {
        let mut hashed = Hashed::new("columbina.cache.track-inside");
        let Some(other) = with.timelines.iter().find(|t| t.id == timeline) else {
            hashed.byte(b'0');
            return hashed.finish();
        };
        let Some(named) = other.tracks.iter().find(|r| r.id == track) else {
            hashed.byte(b'0');
            return hashed.finish();
        };
        let place = (other.id.as_str(), named.id.as_str(), depth);
        if let Some(known) = self.known.get(&place) {
            return *known;
        }
        hashed.byte(b't');
        hashed.whole(u64::from(other.rate.num));
        hashed.whole(u64::from(other.rate.den));
        hashed.whole(u64::from(other.width));
        hashed.whole(u64::from(other.height));
        hashed.byte(u8::from(named.enabled));
        let digests: HashMap<&str, (ClipDigest, i64, bool)> = named
            .clips
            .iter()
            .map(|clip| {
                let digest = digest_of(with, clip, self, depth);
                (clip.id.as_str(), (digest, clip.start, clip.enabled))
            })
            .collect();
        hashed.whole(named.clips.len() as u64);
        for clip in &named.clips {
            if let Some((digest, start, on)) = digests.get(clip.id.as_str()) {
                hashed.signed(*start);
                hashed.byte(u8::from(*on));
                hashed.key(digest.whole);
            }
        }
        hashed.whole(named.transitions.len() as u64);
        for transition in &named.transitions {
            if let Some(meeting) = meeting_of(transition, &digests) {
                hashed.byte(b'x');
                hashed.key(meeting.written);
                for (side, on) in meeting.sides {
                    hashed.key(side);
                    hashed.byte(u8::from(on));
                }
                hashed.signed(meeting.cut);
                hashed.signed(meeting.length);
            } else {
                hashed.byte(b'0');
            }
        }
        let digest = hashed.finish();
        self.known.insert(place, digest);
        digest
    }
}

/// The two digests of a clip, which is come to `depth` timelines deep: 0 for a clip of the
/// timeline whose keys are made, and one more for a clip of a track that a clip is cut from.
fn digest_of<'a>(with: &With<'a>, clip: &Clip, inside: &mut Inside<'a>, depth: u8) -> ClipDigest {
    let With {
        settings,
        cache,
        media,
        groups,
        timelines: _,
        outside,
        // Read below for the media of the clip ([`With::scale_of`]).
        scales: _,
    } = with;
    let mut source = without(written(clip), CLIP_NEVER);
    let mut after = Map::new();
    if let Value::Object(fields) = &mut source {
        for name in CLIP_AFTER_SOURCE {
            if let Some(field) = fields.remove(*name) {
                after.insert((*name).to_owned(), field);
            }
        }
    }

    let mut hashed = Hashed::new("columbina.cache.clip-source");
    hashed.key(*settings);
    hashed.value(&source);
    // What the clip shows, beyond what is written of it. A kind of source that is added does
    // not compile here until it says what else decides its pixels: the clips of a multicam
    // clip, the files of a sequence.
    let mut held = false;
    match &clip.source {
        Source::Media { media: id, .. } => {
            hashed.byte(b'm');
            if let Some(found) = media.get(id.as_str()) {
                hashed.value(&without(written(*found), MEDIA_NEVER));
                held = render_cache::held_with(*cache, clip, found);
            } else {
                hashed.byte(b'0');
            }
        }
        Source::Title { .. } | Source::Color { .. } => hashed.byte(b'g'),
        // A track of another timeline: which track it is, and from where, is in the clip as
        // it is written; what that track shows comes in here ([`Inside::track`]), so that a
        // change inside the other timeline is not answered with the pictures of before. A
        // clip that is come to deeper than [`DEEPEST`] has nothing of its track in its key,
        // and shows nothing of it.
        Source::Nested {
            timeline, track, ..
        } => {
            hashed.byte(b'n');
            if depth < DEEPEST {
                hashed.key(inside.track(with, timeline, track, depth + 1));
            } else {
                hashed.byte(b'z');
            }
        }
    }
    // Whether it is drawn through an intermediate picture of its source (RC16): of what its
    // marks and the settings of the render cache say, the one bit that decides its pixels.
    hashed.byte(if held { b'h' } else { b'0' });
    // UltraNR, as it is written: it is set on the grade, which is not in this digest, and done
    // to the source before everything else of the clip.
    if let Some(nr) = columbina_model::grade::ai::source_nr(clip) {
        hashed.byte(b'n');
        hashed.value(&written(nr));
    } else {
        hashed.byte(b'0');
    }
    // The Super Scale in force for its media, as it is written: its own, or that of the
    // output, whose factor in Auto mode follows the other timelines, which nothing written of
    // the media holds.
    if let Some(scale) = with.scale_of(clip) {
        hashed.byte(b's');
        hashed.value(&written(scale));
    } else {
        hashed.byte(b'0');
    }
    // The tier of the source, its RAW settings, the size that it is drawn at.
    let Beside { tier, raw, drawn } = outside.beside(&clip.id);
    hashed.whole(u64::from(tier));
    hashed.value(&raw.unwrap_or(Value::Null));
    if let Some((width, height)) = drawn {
        hashed.byte(b'd');
        hashed.whole(u64::from(width));
        hashed.whole(u64::from(height));
    } else {
        hashed.byte(b'0');
    }
    let source = hashed.finish();

    let mut hashed = Hashed::new("columbina.cache.clip-whole");
    hashed.key(source);
    hashed.value(&Value::Object(after));
    // The two grades of its group, which are drawn with its own.
    if let Some(group) = clip.group.as_deref().and_then(|id| groups.get(id)) {
        hashed.byte(b'k');
        hashed.value(&without(written(*group), GROUP_NEVER));
    } else {
        hashed.byte(b'0');
    }
    ClipDigest {
        source,
        whole: hashed.finish(),
    }
}

/// A transition as the keys of a span have it; none of one whose clips are not both on its
/// track, which shows nothing.
fn meeting_of(
    transition: &Transition,
    digests: &HashMap<&str, (ClipDigest, i64, bool)>,
) -> Option<Meeting> {
    let (left, _, left_on) = *digests.get(transition.left.as_str())?;
    let (right, cut, right_on) = *digests.get(transition.right.as_str())?;
    Some(Meeting {
        cut,
        length: transition.length,
        written: key_of_value(
            "columbina.cache.transition",
            &without(written(transition), TRANSITION_NEVER),
        ),
        sides: [(left.whole, left_on), (right.whole, right_on)],
    })
}
