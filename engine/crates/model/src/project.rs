//! A project of the studio: the media that it is cut from, kept in bins, and its timelines,
//! each a stack of tracks of clips, transitions and subtitles.
//!
//! This is the form in which a project is written and read, by the engine and by every client
//! of it, so the names of the fields are kept as they are. A field that is not known is refused,
//! and so is one that is left out, but for the proxy of media and what schema 3 adds; and so is
//! a project of another schema. A project of schema 1 or 2 is read into this one by
//! [`crate::upgrade`].
//!
//! Schema 3 added the grades of the Color page (see [`crate::grade`]): a grade on each clip and
//! on each timeline, and the groups that clips are graded in. They are always written, and may
//! be left out where a clip, a timeline or a project is read, as by a client that builds one
//! without knowing grades: a clip or a timeline is then read with a grade that changes nothing
//! and in no group, and a project with no groups. Settings that came later within schema 3 are
//! fields that may be left out so too: the colour management of the project (`color`, see
//! [`crate::color_management`]), the colour of media set by hand (`color_override`), and the
//! Blur palette of a corrector (`blur`, see [`crate::grade::blur`]). A project written before
//! them is read with the values that leave it as it was: not managed, no media set, and no
//! blur.
//!
//! Schema 4 added the sound of the Fairlight page (see [`crate::audio`]): on a clip, keyframes of
//! its gain and pan, fades of any length and curve, an equalizer, effects, a pitch and a map of
//! its channels; on a track of sound, a format, a mute and a solo, a strip and lanes of
//! automation; on a timeline, buses, VCAs, groups of tracks and the settings of its sound; on a
//! transition, the levels of a crossfade; and in the facts of media, its streams of sound. They
//! are always written, and may each be left out where a project is read, as its default. A
//! project of schema 3 is read into schema 4 so that it sounds as it did (see
//! [`crate::upgrade`]).
//!
//! Within schema 5 a clip may have speed points (`retime`, see [`crate::retime`]): where its
//! speed changes on the way. They are written only on a clip that has them, so a clip of one
//! speed is written as it was before them, and a project without them is read as it was. So is
//! its Retime Process (`retime_process`, see [`crate::retime::RetimeProcess`]), what it shows
//! where its place in its source lies between two pictures: it is written only on a clip that
//! shows the two, mixed or along the motion between them, and a clip that is written without it
//! shows the one picture that it always showed. And so is the composition of a clip of a track
//! of picture (`fusion`, see [`crate::fusion`]), the graph of nodes that makes its picture: it
//! is written only on a clip that has one, and a clip that is written without it shows its
//! source as it always did. So is the stabilizer of such a clip (`stabilize`, see
//! [`crate::stabilize`]), its controls and what its analysis measured: written only on a clip
//! that has one, and a clip without it shows its source as it always did.
//!
//! Schema 6 added the photos of the Photo page and the albums that they are kept in (`photos`
//! and `albums`, see [`crate::photo`]). Each is written only where the project has some, and
//! may be left out, as none: so a project with no photo is written as it was in schema 5 but
//! for its schema, and one of schema 5 is read into schema 6 as it is (see [`crate::upgrade`]).
//!
//! Within schema 6 came what a project is exchanged with other editors by: the markers of a
//! timeline and of a clip (`markers`, see [`crate::marker`]), the timecode that a timeline
//! starts at (`start_timecode`, see [`crate::timecode`]), a name of a clip's own (`name`), and,
//! in the facts of media, the timecode of its first frame and the name of its reel
//! (`timecode`, `reel`). Each is written only where it is there, and may be left out: so a
//! project without them is written as it was, to the byte, and read as it was.
//!
//! And so came what media of sound alone says of where it lies on the clock, the time reference
//! of a Broadcast Wave file (`time_reference` in its facts), by which the sound of a recorder is
//! laid against the picture of a camera: written only where the file says one.
//!
//! And so came what the features of the Neural Engine hold (see [`crate::ai`]): an `ai` of
//! media, of a clip and of the project, the style of the subtitles of a track of subtitles
//! (`caption_style`), the category of a track of sound (`category`), the words of a subtitle
//! (`words`), and the Smooth Cut, a kind of transition of its own (`smooth_cut`) with its
//! settings (`smooth`). Each is written only where it is there, and may be left out: so a
//! project that uses none of them is written as it was, to the byte, and read as it was.

use std::collections::BTreeMap;

use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::audio::{
    self, AudioFade, AudioParam, Bus, ChannelMap, ChannelOrder, ClipPitch, CrossfadeLevel,
    Equalizer, Insert, Lanes, Strip, TimelineAudio, TrackAudio, TrackFormat, TrackGroup, Vca,
};
use crate::color::ColorFacts;
use crate::color_management::{ColorOverride, ColorSettings};
use crate::fusion::Composition;
use crate::grade::{Composite, Grade, Group, Param};
use crate::marker::Marker;
use crate::multicam::Multicam;
use crate::ops::Invalid;
use crate::photo::{Album, Photo};
use crate::raw::CameraRaw;
use crate::render_cache::{CacheSettings, ClipCache};
use crate::retime::{Retime, RetimeProcess};
use crate::shared::Shared;
use crate::stabilize::Stabilize;
use crate::time::{Rate, Speed, Time};
use crate::timecode::Timecode;

/// The schema of a project that this engine reads and writes.
pub const SCHEMA: u32 = 6;

/// What a thing of a project is known by. It never changes.
///
/// The id that the engine makes for a bin, media, a timeline, a clip, a transition, a subtitle,
/// a group of linked clips, a group of clips graded together or a node of a grade is never made
/// again, so it is never given to another thing by the engine. The id of a track is not kept so: it names the kind of the track and its place among
/// the tracks of that kind (`V1`, `A2`, `S1`), and a track that is added after `V2` was taken
/// away may be `V2` again.
pub type Id = String;

/// A project of the studio.
///
/// A project is read with [`Project::from_value`], which refuses one of another schema before
/// anything else of it is looked at, and so names that schema rather than a field it does not
/// know. A project that is deserialized directly, as inside a larger value, is checked too: it
/// is refused if it is of another schema or if [`Project::validate`] refuses it, and is put
/// right as `validate` puts it right. So no project is read that the operations could not have
/// made.
///
/// It is copied by the derived `Clone`; with the feature `count`, which only tests turn on, by
/// one written out that does the same and counts the copy (see [`crate::count`]). A copy shares
/// its timelines, media and photos with what it was copied from, and so their tracks and clips,
/// until either changes them (see [`crate::shared`]): copying a project copies pointers.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(not(feature = "count"), derive(Clone))]
#[serde(try_from = "RawProject")]
pub struct Project {
    /// The schema that the project is written in.
    pub schema: u32,
    /// The number that the next id that the engine makes ends in, for a bin, media, a timeline,
    /// a clip, a transition, a subtitle or a group of linked clips. Never goes back. Tracks are
    /// named otherwise, and do not use it.
    ///
    /// An undo does not take it back: such an id is never made twice, so one that a client has
    /// seen is never given to another thing after an undo. Two projects compared across an undo
    /// are the same if they differ only in this. When a project is read, it is raised above the
    /// number of every id of the project that the engine could have made.
    pub next_id: u64,
    /// The bins that the media is kept in, each in another one or at the root.
    pub bins: Vec<Bin>,
    /// The files that the project is cut from.
    pub media: Vec<Shared<Media>>,
    /// The timelines of the project.
    pub timelines: Vec<Shared<Timeline>>,
    /// The groups that clips are graded in. It may be left out where a project is read.
    pub groups: Vec<Group>,
    /// How its colours are managed (see [`crate::color_management`]). It may be left out where
    /// a project is read, and so may any of its fields: the project is then not managed.
    pub color: ColorSettings,
    /// Its photos (see [`crate::photo`]), in the order that they were added. It is written only
    /// where there is one, and may be left out where a project is read, as none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub photos: Vec<Shared<Photo>>,
    /// Its albums of photos, in the order that they are listed. It is written only where there
    /// is one, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub albums: Vec<Album>,
    /// What the project sets of the developing of camera raw (see [`crate::raw`]), for every
    /// file that a source reads, by the id of that source (`blackmagic-raw`): what a clip and
    /// its media do not set themselves. It is written only where something is set, and may be
    /// left out, as nothing.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub raw: BTreeMap<String, CameraRaw>,
    /// The settings of its render cache (see [`crate::render_cache`]): its mode, its format
    /// and what User mode caches of itself. It is written only where they are not the defaults,
    /// and may be left out, as the defaults.
    #[serde(default, skip_serializing_if = "CacheSettings::is_default")]
    pub cache: CacheSettings,
    /// What it holds of the features of the Neural Engine (see [`crate::ai`]): its speakers,
    /// its people, its smart bins, and its settings of subtitles and transcription, of frame
    /// interpolation and of the Super Scale of its output. It is written only where something
    /// is there, and may be left out, as nothing.
    #[serde(default, skip_serializing_if = "crate::ai::ProjectAi::is_empty")]
    pub ai: crate::ai::ProjectAi,
}

#[cfg(feature = "count")]
impl Clone for Project {
    fn clone(&self) -> Self {
        crate::count::copied();
        Self {
            schema: self.schema,
            next_id: self.next_id,
            bins: self.bins.clone(),
            media: self.media.clone(),
            timelines: self.timelines.clone(),
            groups: self.groups.clone(),
            color: self.color.clone(),
            photos: self.photos.clone(),
            albums: self.albums.clone(),
            raw: self.raw.clone(),
            cache: self.cache,
            ai: self.ai.clone(),
        }
    }
}

/// A project as it is written, before it is checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProject {
    schema: u32,
    next_id: u64,
    bins: Vec<Bin>,
    media: Vec<Shared<Media>>,
    timelines: Vec<Shared<Timeline>>,
    #[serde(default)]
    groups: Vec<Group>,
    #[serde(default)]
    color: ColorSettings,
    #[serde(default)]
    photos: Vec<Shared<Photo>>,
    #[serde(default)]
    albums: Vec<Album>,
    #[serde(default)]
    raw: BTreeMap<String, CameraRaw>,
    #[serde(default)]
    cache: CacheSettings,
    #[serde(default)]
    ai: crate::ai::ProjectAi,
}

impl TryFrom<RawProject> for Project {
    type Error = ReadError;

    fn try_from(raw: RawProject) -> Result<Self, Self::Error> {
        if raw.schema != SCHEMA {
            return Err(ReadError::Schema(raw.schema.into()));
        }
        let mut project = unchecked(raw);
        project.validate()?;
        Ok(project)
    }
}

/// A project as it is written, not yet checked.
fn unchecked(raw: RawProject) -> Project {
    Project {
        schema: raw.schema,
        next_id: raw.next_id,
        bins: raw.bins,
        media: raw.media,
        timelines: raw.timelines,
        groups: raw.groups,
        color: raw.color,
        photos: raw.photos,
        albums: raw.albums,
        raw: raw.raw,
        cache: raw.cache,
        ai: raw.ai,
    }
}

/// Read a field that may be `null` but may not be left out, as serde would read an `Option`
/// that is left out as none.
pub(crate) fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(deserializer)
}

/// A bin of the media pool, as an editor shows it: a folder that media and other bins are kept
/// in. It is only a name; the files stay where they are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bin {
    /// What it is known by.
    pub id: Id,
    /// The name that it is shown by.
    pub name: String,
    /// The bin that it is in, or none if it is at the root.
    #[serde(deserialize_with = "present")]
    pub parent: Option<Id>,
}

/// A file that the project is cut from. It is listed by its path and never copied.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Media {
    /// What the clips name it by.
    pub id: Id,
    /// Where the file is. A path that is not UTF-8 is refused when the file is taken in.
    pub path: String,
    /// What the file was when it was taken in: its size, the time it was written, and a digest.
    pub identity: Identity,
    /// What was found in the file when it was taken in.
    pub facts: Facts,
    /// A copy of its picture that is quick to seek in, made by the engine, if one was made. It
    /// may be left out, and is not written when there is none, so that a project written
    /// before proxies were made is read as one without them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<Proxy>,
    /// The name that it is shown by: the name of its file when it is taken in.
    pub name: String,
    /// The bin that it is kept in, or none if it is at the root.
    #[serde(deserialize_with = "present")]
    pub bin: Option<Id>,
    /// Where it is marked to begin, for an edit of three points, in ticks of the scale of its
    /// duration.
    #[serde(deserialize_with = "present")]
    pub mark_in: Option<Time>,
    /// Where it is marked to end, in ticks of the scale of its duration; after `mark_in`. The
    /// range marked is half open: this is the start of the frame after the Out frame, which is in
    /// it, as the Out point of `DaVinci Resolve` is the last frame of the range (Reference Manual
    /// 20, pp. 760, 824). A client that marks frame `n` as the Out keeps the start of `n + 1`.
    #[serde(deserialize_with = "present")]
    pub mark_out: Option<Time>,
    /// Its input colour space and data levels set by hand (see
    /// [`crate::color_management::ColorOverride`]). It may be left out where it is read, as
    /// none set.
    #[serde(default)]
    pub color_override: ColorOverride,
    /// The media-pool audio tracks and their channel maps, copied on placement. None keeps
    /// the original automatic layout; an empty list leaves all sound out of an edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_config: Option<Vec<crate::media_audio::MediaAudioTrack>>,
    /// What a person wrote of it: its camera, angle, scene, shot and take (see
    /// [`crate::slate`]). It is not written where none is set, and may be left out
    /// where it is read.
    #[serde(default, skip_serializing_if = "crate::slate::Slate::is_empty")]
    pub slate: crate::slate::Slate,
    /// What it sets of the developing of its camera raw (see [`crate::raw`]), for every clip of
    /// it that does not set the same itself; none of media that is no camera raw. It is written
    /// only where it is there, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<CameraRaw>,
    /// The id of the source of camera raw that read it when it was taken in (`blackmagic-raw`),
    /// so that it is known for camera raw of that plugin when the plugin is gone; none of
    /// media that the engine read by itself. It says what read the file then, not what reads
    /// it now. It is written only where it is there, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_by: Option<String>,
    /// What it holds of the features of the Neural Engine (see [`crate::ai`]): its transcript,
    /// the people seen in it, the class of its sound, its beats, its Super Scale and the file
    /// that Super Scale made of it. It is written only where something is there, and may be
    /// left out, as nothing.
    #[serde(default, skip_serializing_if = "crate::ai::MediaAi::is_empty")]
    pub ai: crate::ai::MediaAi,
}

/// A copy of the picture of media whose every frame is a key frame, smaller where the picture is
/// larger than 1920 pixels on its long edge, made by the engine so that its frames are sought,
/// scrubbed and played backward at once. It has the frames of the media, at the same rate,
/// numbered alike; the sound is still read from the media itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proxy {
    /// Where the file of the copy is: an absolute path.
    pub path: String,
    /// Its width in pixels, as it is stored.
    pub width: u32,
    /// Its height in pixels, as it is stored.
    pub height: u32,
    /// The name of its codec, as ffprobe names it (`hevc`, `prores`).
    pub codec: String,
    /// The digest of the identity of the media that it was made from (see [`Identity`]): a
    /// copy whose digest is not that of its media is of another file, and is made again.
    pub digest_of_source: String,
}

/// What tells a file from another one at the same path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    /// Its size in bytes.
    pub size: u64,
    /// When it was written last, in microseconds since the start of 1970 (UTC).
    pub modified_us: i64,
    /// The SHA-256, in lowercase hexadecimal, of its size written in decimal, its first 64 KiB,
    /// and its last 64 KiB where it is longer than that (from no earlier than byte 65536), as
    /// `clavilux.video.project.identity_of` makes it, so that a project of the earlier editing
    /// keeps the identities of its sources.
    pub digest: String,
}

/// What a file holds.
///
/// A file without a picture has no `video`, and one without sound has no `audio`. Each may be
/// written as `null` or left out; either is read as none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Facts {
    /// How long it lasts.
    pub duration: Time,
    /// Its picture, if it has one.
    pub video: Option<VideoFacts>,
    /// Its sound, if it has any.
    pub audio: Option<AudioFacts>,
    /// The timecode of its first frame, where the file says one: the number of that frame
    /// from `00:00:00:00` at the rate of its picture, and whether it is written dropping
    /// frames (see [`crate::timecode`]), as the `timecode` of the file, of its picture or of
    /// its timecode track says. Only a file with a picture that is not a still has one. None
    /// where the file says none, or where it was not read, as in a project whose media was
    /// probed before it was: left out of the JSON, and read so where it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timecode: Option<Timecode>,
    /// The name of its reel, or of its tape, where the file says one (`reel_name`): from 1 to
    /// [`LONGEST_REEL`] characters. None where it says none, or where it was not read: left
    /// out of the JSON, and read so where it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reel: Option<String>,
    /// Where its first sample lies on the clock, where the file says so: how long after
    /// midnight it was taken, a count of samples at the rate of its sound, as the time
    /// reference of a Broadcast Wave file says (`time_reference`, in its `bext` chunk). Only a
    /// file of sound alone has one, since a picture has a timecode: its scale is the rate of
    /// its sound, and it is from 0 to less than a day ([`Facts::time_reference_fits`]). None
    /// where the file says none, or where it was not read: left out of the JSON, and read so
    /// where it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_reference: Option<Time>,
}

impl Facts {
    /// Whether `reference` may be the time reference of media of these facts: they have sound
    /// and no picture, it counts samples at the rate of that sound, and it is a time of the
    /// day, from 0 to less than 24 hours.
    #[must_use]
    pub fn time_reference_fits(&self, reference: Time) -> bool {
        let Some(audio) = self.audio.as_ref().filter(|_| self.video.is_none()) else {
            return false;
        };
        reference.scale == audio.rate
            && (0..SECONDS_A_DAY * i64::from(audio.rate)).contains(&reference.ticks)
    }
}

/// The seconds of a day.
const SECONDS_A_DAY: i64 = 86400;

/// The most characters of the name of the reel of media.
pub const LONGEST_REEL: usize = 255;

/// The picture of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoFacts {
    /// A single still image, held for the length of its timeline clip: of PNG, JPEG, WebP, TIFF
    /// or `OpenEXR`, or an image of HEIF or AVIF, read whole.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub still: bool,
    /// Its width in pixels, as it is stored.
    pub width: u32,
    /// Its height in pixels, as it is stored.
    pub height: u32,
    /// Its rate of frames.
    pub rate: Rate,
    /// The name of its codec.
    pub codec: String,
    /// The bits of each sample of a pixel.
    pub bits: u8,
    /// How far the picture is turned clockwise to be shown upright, in degrees: 0, 90, 180 or 270.
    pub rotation: i16,
    /// Whether the picture is mirrored left to right to be shown upright, before it is turned:
    /// a still whose EXIF orientation is 2, 4, 5 or 7 (the picture of a video keeps its turn
    /// alone). Left out of the JSON where it is not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirror: bool,
    /// What the file says of its colours. None where they were not read, as in a project whose
    /// media were probed before colours were: left out of the JSON, and read so where it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<ColorFacts>,
}

/// The sound of a file: that of the stream of sound that libav ranks best, and the streams of
/// sound that it has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioFacts {
    /// Its samples a second.
    pub rate: u32,
    /// How many channels it has.
    pub channels: u16,
    /// The name of its codec.
    pub codec: String,
    /// The name of the layout of its channels, as libav names it (`stereo`, `5.1(side)`), if
    /// one was read. None where it was not, as in a project whose media was probed before
    /// schema 4: left out of the JSON, and read so where it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    /// Each stream of sound of the file, in the order of the file, if they were read. None where
    /// they were not, as for `layout`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streams: Option<Vec<AudioStream>>,
}

/// A stream of sound of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioStream {
    /// Its number among all the streams of the file, as libav numbers them.
    pub index: u32,
    /// How many channels it has.
    pub channels: u16,
    /// The name of the layout of its channels, if it has one.
    #[serde(default)]
    pub layout: Option<String>,
}

/// A timeline: tracks of clips and subtitles, laid on frames of one rate, and the picture and
/// the sound that it is played and rendered in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timeline {
    /// What it is known by.
    pub id: Id,
    /// The name that it is shown by.
    pub name: String,
    /// The rate of its frames.
    pub rate: Rate,
    /// The width of its picture in pixels: an even number from 16 to 16384.
    pub width: u32,
    /// The height of its picture in pixels: an even number from 16 to 16384.
    pub height: u32,
    /// The samples a second of its sound: 44100, 48000 or 96000.
    pub sample_rate: u32,
    /// Its tracks. Those of picture are stacked in their order, the first at the bottom.
    pub tracks: Vec<Shared<Track>>,
    /// Its grade, which colours the picture once its tracks are put together. It may be left out
    /// where a timeline is read.
    #[serde(default)]
    pub grade: Grade,
    /// Its buses (see [`crate::audio::routing`]). It may be left out where a timeline is read, as
    /// the one bus of a new timeline, `B1`.
    #[serde(default = "audio::first_buses")]
    pub buses: Vec<Bus>,
    /// Its VCAs. It may be left out, as none.
    #[serde(default)]
    pub vcas: Vec<Vca>,
    /// Its groups of tracks of sound. It may be left out, as none.
    #[serde(default)]
    pub track_groups: Vec<TrackGroup>,
    /// The settings of its sound. It may be left out, as those of a new timeline.
    #[serde(default)]
    pub audio: TimelineAudio,
    /// The timecode of its first frame, frame 0 (see [`crate::timecode`]): frame `k` is shown
    /// and exported as the timecode `k` frames after it. It drops frames only at a rate that
    /// does, and is within the day. It is written only where it is not `00:00:00:00` without
    /// drop-frame, and may be left out, as that: so a timeline written before it starts at
    /// `00:00:00:00`, as it was shown. A client that makes a new timeline gives it
    /// [`Timecode::hour`], `01:00:00:00`, as `DaVinci Resolve` starts one.
    #[serde(default, skip_serializing_if = "Timecode::is_zero")]
    pub start_timecode: Timecode,
    /// Its markers (see [`crate::marker`]), each at a frame of the timeline, in the order of
    /// their frames. It is written only where there is one, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// What makes it a multicam clip (see [`crate::multicam`]): its angles, how they were
    /// synced, and the bin that it is kept in. It is written only on a timeline that is one, and
    /// may be left out, as a timeline that is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multicam: Option<Multicam>,
}

/// What a track holds: picture, sound or subtitles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    /// Picture.
    Video,
    /// Sound.
    Audio,
    /// Subtitles.
    Subtitle,
}

/// A track of a timeline, and what is on it.
///
/// A track of picture or of sound holds clips and the transitions between them, and is written
/// with `clips` and `transitions`; a track of subtitles holds subtitles in a language, and is
/// written with `language` and `cues`. A track of sound is written with what it has of sound too
/// (see [`TrackAudio`]): `format`, `channels`, `order`, `mute`, `solo`, `solo_safe`, `adc`,
/// `automation_arm`, `strip` and `lanes`, each of which may be left out where it is read (the
/// `channels` of an adaptive track excepted). A track of subtitles is written with the style of
/// its subtitles after `cues`, and a track of sound with its category after `lanes`, each only
/// where it has one. A track is written with the fields of its kind only, and one that is read
/// with the fields of another kind is refused. The fields of the other kinds are empty here (or
/// none), and `audio` is the default.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "RawTrack")]
pub struct Track {
    /// What it is known by.
    pub id: Id,
    /// Whether it holds picture, sound or subtitles.
    pub kind: TrackKind,
    /// The name that it is shown by.
    pub name: String,
    /// Optional display colour, shared by every page; absent in older projects.
    pub color: Option<Rgba>,
    /// Whether it is seen or heard. A track that is not is left out when the timeline is
    /// played or rendered.
    pub enabled: bool,
    /// Whether it is locked, so that no edit changes it. An operation changes it all the same,
    /// so that every change can be undone.
    pub locked: bool,
    /// Its clips, in the order of their start.
    pub clips: Vec<Shared<Clip>>,
    /// The transitions between its clips, in the order of the cuts that they are at.
    pub transitions: Vec<Transition>,
    /// The language of its subtitles, as a short tag of BCP 47 (`zh`, `en-GB`), or empty.
    pub language: String,
    /// Its subtitles, in the order of their start.
    pub cues: Vec<Cue>,
    /// What it has of sound, if it is a track of sound.
    pub audio: TrackAudio,
    /// The style that its subtitles are drawn and burned in with (see
    /// [`crate::captions::CaptionStyle`]), of a track of subtitles only; none for subtitles drawn
    /// plainly, as they always were.
    pub caption_style: Option<crate::captions::CaptionStyle>,
    /// What its sound is, as the Track Category of its header sets it for the Audio Assistant
    /// (see [`crate::audio::sound_ai::TrackCategory`]), of a track of sound only; none where it
    /// is not set.
    pub category: Option<crate::audio::sound_ai::TrackCategory>,
}

/// A track as it is written, before the fields of its kind are looked at.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTrack {
    id: Id,
    kind: TrackKind,
    name: String,
    color: Option<Rgba>,
    enabled: bool,
    locked: bool,
    clips: Option<Vec<Shared<Clip>>>,
    transitions: Option<Vec<Transition>>,
    language: Option<String>,
    cues: Option<Vec<Cue>>,
    format: Option<TrackFormat>,
    channels: Option<u8>,
    order: Option<ChannelOrder>,
    mute: Option<bool>,
    solo: Option<bool>,
    solo_safe: Option<bool>,
    adc: Option<bool>,
    automation_arm: Option<crate::audio::AutomationArm>,
    strip: Option<Strip>,
    lanes: Option<Lanes>,
    caption_style: Option<crate::captions::CaptionStyle>,
    category: Option<crate::audio::sound_ai::TrackCategory>,
}

impl TryFrom<RawTrack> for Track {
    type Error = String;

    fn try_from(raw: RawTrack) -> Result<Self, Self::Error> {
        let kind = raw.kind;
        let name = match kind {
            TrackKind::Video => "video",
            TrackKind::Audio => "audio",
            TrackKind::Subtitle => "subtitle",
        };
        let subtitles = kind == TrackKind::Subtitle;
        let fields = [
            ("clips", raw.clips.is_some(), !subtitles),
            ("transitions", raw.transitions.is_some(), !subtitles),
            ("language", raw.language.is_some(), subtitles),
            ("cues", raw.cues.is_some(), subtitles),
        ];
        for (field, there, wanted) in fields {
            if there && !wanted {
                return Err(format!("a {name} track has no `{field}`"));
            }
            if wanted && !there {
                return Err(format!("missing field `{field}` of a {name} track"));
            }
        }
        if raw.caption_style.is_some() && !subtitles {
            return Err(format!("a {name} track has no `caption_style`"));
        }
        let sound = [
            ("format", raw.format.is_some()),
            ("channels", raw.channels.is_some()),
            ("order", raw.order.is_some()),
            ("mute", raw.mute.is_some()),
            ("solo", raw.solo.is_some()),
            ("solo_safe", raw.solo_safe.is_some()),
            ("adc", raw.adc.is_some()),
            ("automation_arm", raw.automation_arm.is_some()),
            ("strip", raw.strip.is_some()),
            ("lanes", raw.lanes.is_some()),
            ("category", raw.category.is_some()),
        ];
        if kind != TrackKind::Audio {
            if let Some((field, _)) = sound.iter().find(|(_, there)| *there) {
                return Err(format!("a {name} track has no `{field}`"));
            }
        }
        let made = TrackAudio::default();
        let format = raw.format.unwrap_or(made.format);
        let Some(channels) = raw.channels.or(format.channels()) else {
            return Err("missing field `channels` of an adaptive track".into());
        };
        let audio = TrackAudio {
            format,
            channels,
            order: raw.order.unwrap_or(made.order),
            mute: raw.mute.unwrap_or(made.mute),
            solo: raw.solo.unwrap_or(made.solo),
            solo_safe: raw.solo_safe.unwrap_or(made.solo_safe),
            adc: raw.adc.unwrap_or(made.adc),
            automation_arm: raw.automation_arm.unwrap_or(made.automation_arm),
            strip: match (raw.strip, kind) {
                (Some(strip), _) => strip,
                (None, TrackKind::Audio) => Strip::to_first_bus_if_any(),
                (None, _) => made.strip,
            },
            lanes: raw.lanes.unwrap_or(made.lanes),
        };
        Ok(Self {
            id: raw.id,
            kind,
            name: raw.name,
            color: raw.color,
            enabled: raw.enabled,
            locked: raw.locked,
            clips: raw.clips.unwrap_or_default(),
            transitions: raw.transitions.unwrap_or_default(),
            language: raw.language.unwrap_or_default(),
            cues: raw.cues.unwrap_or_default(),
            audio,
            caption_style: raw.caption_style,
            category: raw.category,
        })
    }
}

impl Serialize for Track {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut track = serializer.serialize_struct("Track", 17)?;
        track.serialize_field("id", &self.id)?;
        track.serialize_field("kind", &self.kind)?;
        track.serialize_field("name", &self.name)?;
        if let Some(color) = self.color {
            track.serialize_field("color", &color)?;
        }
        track.serialize_field("enabled", &self.enabled)?;
        track.serialize_field("locked", &self.locked)?;
        if self.kind == TrackKind::Subtitle {
            track.serialize_field("language", &self.language)?;
            track.serialize_field("cues", &self.cues)?;
            if let Some(style) = &self.caption_style {
                track.serialize_field("caption_style", style)?;
            }
        } else {
            track.serialize_field("clips", &self.clips)?;
            track.serialize_field("transitions", &self.transitions)?;
        }
        if self.kind == TrackKind::Audio {
            let audio = &self.audio;
            track.serialize_field("format", &audio.format)?;
            track.serialize_field("channels", &audio.channels)?;
            track.serialize_field("order", &audio.order)?;
            track.serialize_field("mute", &audio.mute)?;
            track.serialize_field("solo", &audio.solo)?;
            track.serialize_field("solo_safe", &audio.solo_safe)?;
            track.serialize_field("adc", &audio.adc)?;
            track.serialize_field("automation_arm", &audio.automation_arm)?;
            track.serialize_field("strip", &audio.strip)?;
            track.serialize_field("lanes", &audio.lanes)?;
            if let Some(category) = &self.category {
                track.serialize_field("category", category)?;
            }
        }
        track.end()
    }
}

/// A stretch of a source on a track: at frame `start` of the timeline, for `length` frames. The
/// clips of a track are kept in the order of their start.
///
/// The source is media, from a place in it, or a title or a colour that the engine makes, which
/// go on tracks of picture only. A clip of media shows its frames at its speed, forward or
/// backward, or along its speed points where its speed changes on the way (see
/// [`crate::span`]). Its transform is used on a track of picture, and its settings of sound on
/// a track of sound; they are kept on the other kind too, as they were set.
///
/// The ticks that its frames last are counted rounded down, so its last frame may end less than
/// one tick past the end of its source; whoever reads the source for it stops at the end.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    /// What it is known by.
    pub id: Id,
    /// The frame of the timeline that it begins at.
    pub start: i64,
    /// How many frames it lasts.
    pub length: i64,
    /// What it shows or plays.
    pub source: Source,
    /// Whether it is seen or heard.
    pub enabled: bool,
    /// How fast it plays its source. It is 1/1 where the clip has speed points, which say how
    /// it plays instead.
    pub speed: Speed,
    /// Whether it plays its source backward. It does not where the clip has speed points.
    pub reverse: bool,
    /// Its speed points, where its speed changes on the way (see [`crate::retime`]): a clip of
    /// media that lasts, not a title, a colour or a still, reads its source along them. A
    /// mapping of one speed is never kept here: it is the `speed` and `reverse` of the clip,
    /// and this is none. While this is there, `speed` is 1/1 and `reverse` is not set, so that
    /// nothing takes them for how the clip plays. It is written only where it is there, and
    /// may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retime: Option<Retime>,
    /// What it shows at a frame whose place in its source lies between two pictures of its
    /// media, its Retime Process (see [`crate::retime`]): the one picture that the place is in,
    /// or that one and the next, mixed as they are or along the motion between them. It is of a
    /// clip of media whose picture lasts, at one speed or along speed points, and is kept on any
    /// other clip as it was set, where it says nothing: a title, a colour and a still show one
    /// picture, and sound has none. It is written only where it is not the one picture, and may
    /// be left out, as that.
    #[serde(default, skip_serializing_if = "RetimeProcess::is_nearest")]
    pub retime_process: RetimeProcess,
    /// The group of linked clips that it is in, if any: the clips of a group, picture and sound
    /// of one source, are selected and moved together.
    #[serde(deserialize_with = "present")]
    pub link: Option<Id>,
    /// Where its picture is put on the picture of the timeline.
    pub transform: Transform,
    /// How much of its picture is cut away at each side. It may be left out, as none, as it
    /// was before schema 5.
    #[serde(default)]
    pub crop: Crop,
    /// How its picture is laid over the pictures of the tracks below it: its composite mode
    /// (pp. 1055–1058). It may be left out, as normal, as it was before schema 5.
    #[serde(default)]
    pub composite: Composite,
    /// How much louder its sound is played, in decibels: from -96 to 24. One number, or keyframes
    /// at times of its source (see [`AudioParam`]).
    pub gain_db: AudioParam,
    /// Where its sound is put between the left and the right: from -1, left, to 1, right. One
    /// number, or keyframes.
    pub pan: AudioParam,
    /// How many frames its picture fades in over, and its sound where `audio_fade_in` is none,
    /// from its start.
    pub fade_in: i64,
    /// How many frames its picture fades out over, and its sound where `audio_fade_out` is none,
    /// to its end.
    pub fade_out: i64,
    /// How its sound fades in, if not over `fade_in` frames on a straight line. It may be left
    /// out, as none.
    #[serde(default)]
    pub audio_fade_in: Option<AudioFade>,
    /// How its sound fades out, if not over `fade_out` frames on a straight line. It may be left
    /// out, as none.
    #[serde(default)]
    pub audio_fade_out: Option<AudioFade>,
    /// Its equalizer, of 4 bands (p. 3827). It may be left out, as that of a new clip: off.
    #[serde(default = "Equalizer::clip")]
    pub eq: Equalizer,
    /// Its effects, in order (p. 986). It may be left out, as none.
    #[serde(default)]
    pub effects: Vec<Insert>,
    /// Whether a change of its speed keeps the pitch of its sound (p. 3827). It may be left out,
    /// as not: its pitch goes with its speed, as it did before schema 4.
    #[serde(default)]
    pub pitch_correction: bool,
    /// How far its pitch is moved, apart from its speed (p. 3826). It may be left out, as not.
    #[serde(default)]
    pub pitch: ClipPitch,
    /// What each channel of its track plays (pp. 3833–3836), as many as its track has; or none,
    /// for the channels of its media mixed to those of its track as libav mixes them. It may be
    /// left out, as none.
    #[serde(default)]
    pub channels: Option<Vec<ChannelMap>>,
    /// Its grade, which colours its picture before it is put on the tracks below it. It is kept
    /// on a clip of sound too, as it was set. It may be left out where a clip is read.
    #[serde(default)]
    pub grade: Grade,
    /// The group that it is graded in, if any. It may be left out where a clip is read.
    #[serde(default)]
    pub group: Option<Id>,
    /// Its composition, the graph of nodes that makes its picture (see [`crate::fusion`]), or
    /// none, for its source as it is. What comes out of it is taken for the source of the
    /// clip: before its stabilizer, its grade, and its transform, its crop and its composite
    /// mode.
    /// Only a clip of a track of picture has one. It is written only where it is there, and
    /// may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fusion: Option<Composition>,
    /// Its stabilizer (see [`crate::stabilize`]): the Method and the controls of the stabilizer
    /// of the Edit and Cut pages, and what its analysis measured; or none, for its source as it
    /// is. What it makes of the picture is done to what its composition makes (to its source,
    /// where it has none): after the composition, whose `media_in` shows the source as it is,
    /// and before its grade, its transform, its crop and its composite mode. Only a clip of a
    /// track of picture has one. It is written only where it is there, and may be left out, as
    /// none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stabilize: Option<Stabilize>,
    /// A name of its own, of 1 to [`crate::grade::LONGEST_LABEL`] characters, or none, for
    /// the name of its media, or of what it is, where it is shown or exported: "custom clip
    /// names that are tied to a specific timeline", which leave the name of the media as it is
    /// (Reference Manual 20, p. 879). It is written only where it is there, and may be left
    /// out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its markers (see [`crate::marker`]), each at a place of its source, in the order of
    /// their places. It is written only where there is one, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// What it sets of the developing of the camera raw that it shows (see [`crate::raw`]),
    /// over what its media and the project set; none of a clip that sets nothing of its own.
    /// It is copied with the clip, as its grade is. It is written only where it is there, and
    /// may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<CameraRaw>,
    /// Its marks for the render cache (see [`crate::render_cache`]): Render Cache Fusion Output
    /// and Render Cache Color Output. They decide no pixel. They are copied with the clip. They
    /// are written only where one is set, and may be left out, as neither.
    #[serde(default, skip_serializing_if = "ClipCache::is_unmarked")]
    pub cache: ClipCache,
    /// What it sets of the features of the Neural Engine (see [`crate::ai`]): its motion
    /// estimation, of a clip of a track of picture, and its sound by models. It is copied with
    /// the clip. It is written only where something is set, and may be left out, as nothing.
    #[serde(default, skip_serializing_if = "crate::ai::ClipAi::is_empty")]
    pub ai: crate::ai::ClipAi,
}

impl Clip {
    /// Put every key of its transform, of its crop, of the style of its title, of its grade
    /// and of its composition `by` frames later (earlier where `by` is below 0): for a clip
    /// whose keys count its own frames, as an edit that moves its head does, so that each key
    /// stays at its frame of the timeline.
    pub(crate) fn shift_keys(&mut self, by: i64) {
        if by == 0 {
            return;
        }
        self.map_key_frames(|frame| frame.saturating_add(by));
    }

    /// Rebase every visual key in the clip's own time domain.
    pub fn map_key_frames(&mut self, to: impl Fn(i64) -> i64) {
        if self.transform.is_animated() {
            self.transform = self.transform.with_key_frames(&to);
        }
        if self.crop.is_animated() {
            self.crop = self.crop.with_key_frames(&to);
        }
        // A style with no keys comes back as it is.
        if let Source::Title { style, .. } = &mut self.source {
            *style = style.with_key_frames(&to);
        }
        if let Some(composition) = &mut self.fusion {
            if composition.is_animated() {
                *composition = composition.with_key_frames(&to);
            }
        }
        if self.grade.has_keys() {
            self.grade = self.grade.with_key_frames(to);
        }
    }

    /// How it plays its source, as a mapping, whichever way the clip keeps it: its speed points,
    /// or the one speed point of its speed and its direction.
    #[must_use]
    pub fn mapping(&self) -> Retime {
        self.retime
            .clone()
            .unwrap_or_else(|| Retime::constant(self.speed, self.reverse))
    }

    /// Make the clip play as `mapping` says, kept as a clip keeps it: a mapping of one speed as
    /// its `speed` and `reverse`, with no speed points, and any other as its speed points, with
    /// a `speed` of 1/1, forward. None is the speed of the source, forward.
    pub fn set_mapping(&mut self, mapping: Option<Retime>) {
        let constant = match &mapping {
            Some(mapping) => mapping.as_constant(),
            None => Some((Speed::ONE, false)),
        };
        if let Some((speed, reverse)) = constant {
            (self.speed, self.reverse) = (speed, reverse);
            self.retime = None;
        } else {
            (self.speed, self.reverse) = (Speed::ONE, false);
            self.retime = mapping;
        }
    }
}

/// What a clip shows or plays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[allow(
    clippy::large_enum_variant,
    reason = "a source is kept once in its clip; a title's style is what it is made of"
)]
pub enum Source {
    /// Media, from a place in it.
    Media {
        /// The media.
        media: Id,
        /// Where the clip begins in it, in ticks of the scale of its duration.
        #[serde(rename = "in")]
        source_in: Time,
    },
    /// A title: text that the engine lays out and draws.
    Title {
        /// What it says.
        text: String,
        /// How it is drawn.
        style: TitleStyle,
    },
    /// A colour that fills the picture.
    Color {
        /// The colour.
        color: Rgba,
    },
    /// A track of another timeline of the project, from a place in it: the clip shows, or
    /// plays, what that track does there. A clip of a track of picture names a track of
    /// picture, and one of a track of sound a track of sound; the other timeline does not
    /// show the timeline of the clip, itself or through others. It is written as
    /// `{"kind": "nested", "timeline": …, "track": …, "in": …}`, and only a clip that is one
    /// is, so that a project without one is written as it was before there were any.
    Nested {
        /// The other timeline.
        timeline: Id,
        /// Its track.
        track: Id,
        /// Where the clip begins in that timeline, from its first frame: in ticks of the
        /// scale given, which is above 0.
        #[serde(rename = "in")]
        source_in: Time,
    },
}

/// How the text of a title is drawn.
///
/// The size of its letters and the place of its anchor are each a number, or keys ([`Param`]),
/// as the settings of a [`Transform`] are, and each is written as a number where it has no
/// keys, as it was before it could have them: a size that is a whole number without a fraction,
/// as the whole number that it was. The keys are at the frames that the keys of the clip's
/// transform are at, which for a title are its own frames from its first, 0
/// ([`crate::keyframes::KeyClock`]). Its font, its colour and the side of its anchor take no
/// keys.
///
/// It may have a stroke about its letters, a shadow of them and a box behind them, whose
/// lengths take keys as its size does, and runs of its text in a colour, a size, a weight, a
/// slant or a family of their own, which take none. Each is written only where it is there, so
/// a title without them is written as it was before them, to the byte, and drawn as it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TitleStyle {
    /// The family of the font, or empty for the one that the engine chooses.
    pub font: String,
    /// The height of its letters in pixels of the timeline: from 1 to 4096, and between two
    /// keys not always a whole number of them.
    #[serde(serialize_with = "whole_or_param")]
    pub size: Param,
    /// The colour of its letters.
    pub color: Rgba,
    /// Where its anchor is across the picture: 0 at the left edge, 1 at the right.
    pub x: Param,
    /// Where its anchor is down the picture: 0 at the top edge, 1 at the bottom.
    pub y: Param,
    /// Which side of the text the anchor is on.
    pub align: TextAlign,
    /// The stroke about its letters, if any. It may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<TitleStroke>,
    /// The shadow of its letters and of their stroke, if any. It may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<TitleShadow>,
    /// The box behind all of its lines, if any. It may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<TitleBackground>,
    /// Runs of its text that are drawn otherwise than the rest, in order and apart, at most
    /// [`TitleSpan::MOST`]. It may be left out, as none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<TitleSpan>,
}

/// The stroke of a title: an outline about its letters, `width` pixels of the timeline beyond
/// their edges, from 0 to [`TitleStroke::MOST_WIDTH`], in a colour. Its width is a [`Param`] in
/// a [`TitleStyle`], and the number that it is at a frame in a [`Styled`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TitleStroke<V = Param> {
    /// Its colour.
    pub color: Rgba,
    /// How far beyond the edges of the letters it reaches, in pixels of the timeline.
    pub width: V,
}

/// The shadow of a title: its letters and their stroke again, under them, in a colour, moved
/// `x` pixels of the timeline right and `y` down, each from -1024 to 1024, and blurred by a
/// Gaussian whose standard deviation is `blur` pixels of the timeline, from 0 to 256. Its
/// lengths are a [`Param`] each in a [`TitleStyle`], and numbers in a [`Styled`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TitleShadow<V = Param> {
    /// Its colour, whose alpha is how opaque it is where the letters are whole.
    pub color: Rgba,
    /// How far right it is moved, in pixels of the timeline (left where below 0).
    pub x: V,
    /// How far down it is moved, in pixels of the timeline (up where below 0).
    pub y: V,
    /// The standard deviation of its blur, in pixels of the timeline.
    pub blur: V,
}

/// The box behind a title: the block of all its lines, as wide as the widest, and `padding`
/// pixels of the timeline about it, from 0 to 1024, its corners rounded by `radius`, from 0 to
/// 512 (and at most half its width and half its height), in a colour. Its lengths are a
/// [`Param`] each in a [`TitleStyle`], and numbers in a [`Styled`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TitleBackground<V = Param> {
    /// Its colour.
    pub color: Rgba,
    /// How far it reaches beyond the block of the lines on every side, in pixels of the
    /// timeline.
    pub padding: V,
    /// The radius of its corners, in pixels of the timeline.
    pub radius: V,
}

/// A run of the text of a title that is drawn otherwise than the rest: the characters (Unicode
/// scalar values) from `from` up to `to`, `from < to`, at most as many as the text has. Each of
/// its settings, where it is there, takes the place of the title's for those characters: their
/// colour, their size (as a share of the title's, from 0.1 to 10), their weight (bold), their
/// slant (italic) and the family of their font. Each is written only where it is there; bold
/// and italic only where they are set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TitleSpan {
    /// The first character of the run.
    pub from: usize,
    /// The character after its last.
    pub to: usize,
    /// The colour of its letters, in place of the title's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Rgba>,
    /// The size of its letters as a share of the title's size, from 0.1 to 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Whether its letters are bold.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    /// Whether its letters are italic (slanted where the font has no italic face).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    /// The family of its font in place of the title's, or empty for the one that the engine
    /// chooses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
}

impl TitleStroke {
    /// The widest that a stroke is, in pixels of the timeline.
    pub const MOST_WIDTH: f64 = 256.0;

    /// It at a frame of its keys.
    #[must_use]
    pub fn at(&self, frame: f64) -> TitleStroke<f64> {
        TitleStroke {
            color: self.color,
            width: self.width.value_at(frame),
        }
    }

    /// It with each of its keys at the frame `to` of its frame.
    #[must_use]
    pub fn with_key_frames(&self, to: &impl Fn(i64) -> i64) -> TitleStroke {
        TitleStroke {
            color: self.color,
            width: self.width.with_key_frames(to),
        }
    }
}

impl TitleShadow {
    /// The farthest that a shadow is moved either way, in pixels of the timeline.
    pub const MOST_OFFSET: f64 = 1024.0;
    /// The most that a shadow is blurred, as a standard deviation in pixels of the timeline.
    pub const MOST_BLUR: f64 = 256.0;

    /// It at a frame of its keys.
    #[must_use]
    pub fn at(&self, frame: f64) -> TitleShadow<f64> {
        TitleShadow {
            color: self.color,
            x: self.x.value_at(frame),
            y: self.y.value_at(frame),
            blur: self.blur.value_at(frame),
        }
    }

    /// It with each of its keys at the frame `to` of its frame.
    #[must_use]
    pub fn with_key_frames(&self, to: &impl Fn(i64) -> i64) -> TitleShadow {
        TitleShadow {
            color: self.color,
            x: self.x.with_key_frames(to),
            y: self.y.with_key_frames(to),
            blur: self.blur.with_key_frames(to),
        }
    }
}

impl TitleBackground {
    /// The most padding about the lines, in pixels of the timeline.
    pub const MOST_PADDING: f64 = 1024.0;
    /// The largest radius of the corners, in pixels of the timeline.
    pub const MOST_RADIUS: f64 = 512.0;

    /// It at a frame of its keys.
    #[must_use]
    pub fn at(&self, frame: f64) -> TitleBackground<f64> {
        TitleBackground {
            color: self.color,
            padding: self.padding.value_at(frame),
            radius: self.radius.value_at(frame),
        }
    }

    /// It with each of its keys at the frame `to` of its frame.
    #[must_use]
    pub fn with_key_frames(&self, to: &impl Fn(i64) -> i64) -> TitleBackground {
        TitleBackground {
            color: self.color,
            padding: self.padding.with_key_frames(to),
            radius: self.radius.with_key_frames(to),
        }
    }
}

impl TitleSpan {
    /// The most runs that a title has.
    pub const MOST: usize = 256;
    /// The least share of the title's size that a run is drawn at.
    pub const LEAST_SCALE: f64 = 0.1;
    /// The most share of the title's size that a run is drawn at.
    pub const MOST_SCALE: f64 = 10.0;

    /// Check the runs of a text of `length` characters: at most [`TitleSpan::MOST`], each of
    /// one character at least and within the text, in order and apart, each size within its
    /// range.
    fn check_all(spans: &[TitleSpan], length: usize) -> Result<(), crate::ops::OpError> {
        let scaled = |scale: Option<f64>| {
            scale.is_none_or(|scale| (Self::LEAST_SCALE..=Self::MOST_SCALE).contains(&scale))
        };
        let fits = spans.len() <= Self::MOST
            && spans
                .iter()
                .all(|span| span.from < span.to && span.to <= length && scaled(span.scale))
            && spans.windows(2).all(|pair| pair[0].to <= pair[1].from);
        if fits {
            Ok(())
        } else {
            Err(crate::ops::OpError::OutOfRange { what: "spans" })
        }
    }
}

/// Write a setting that was a whole number before it could have keys: one number that is whole
/// as that whole number, `96` and not `96.0`, so that a project written before is written as it
/// was to the byte; and any other as a [`Param`] is written.
fn whole_or_param<S: Serializer>(param: &Param, serializer: S) -> Result<S::Ok, S::Error> {
    match param {
        Param::Fixed(value)
            if value.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(value) =>
        {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a whole number from 0 to the most of 32 bits"
            )]
            let whole = *value as u32;
            serializer.serialize_u32(whole)
        }
        _ => param.serialize(serializer),
    }
}

impl TitleStyle {
    /// The most that the letters of a title are high, in pixels of the timeline.
    pub const MOST_SIZE: f64 = 4096.0;

    /// The names of its settings that take keys, as a path names them after `title.`: those of
    /// its stroke, its shadow and its box only where it has them.
    pub const SETTINGS: [&'static str; 9] = [
        "size",
        "x",
        "y",
        "stroke.width",
        "shadow.x",
        "shadow.y",
        "shadow.blur",
        "background.padding",
        "background.radius",
    ];

    /// How the title is drawn at a frame of its keys.
    #[must_use]
    pub fn at(&self, frame: f64) -> Styled {
        Styled {
            font: self.font.clone(),
            size: self.size.value_at(frame),
            color: self.color,
            x: self.x.value_at(frame),
            y: self.y.value_at(frame),
            align: self.align,
            stroke: self.stroke.as_ref().map(|stroke| stroke.at(frame)),
            shadow: self.shadow.as_ref().map(|shadow| shadow.at(frame)),
            background: self.background.as_ref().map(|back| back.at(frame)),
            spans: self.spans.clone(),
        }
    }

    /// Its settings that take keys, those of its stroke, its shadow and its box where it has
    /// them.
    fn settings(&self) -> Vec<&Param> {
        let mut all = vec![&self.size, &self.x, &self.y];
        if let Some(stroke) = &self.stroke {
            all.push(&stroke.width);
        }
        if let Some(shadow) = &self.shadow {
            all.extend([&shadow.x, &shadow.y, &shadow.blur]);
        }
        if let Some(back) = &self.background {
            all.extend([&back.padding, &back.radius]);
        }
        all
    }

    /// Whether any of its settings has keys.
    #[must_use]
    pub fn is_animated(&self) -> bool {
        self.settings().iter().any(|setting| setting.is_animated())
    }

    /// It with each key of its settings at the frame `to` of its frame
    /// ([`Param::with_key_frames`]).
    #[must_use]
    pub fn with_key_frames(&self, to: &impl Fn(i64) -> i64) -> TitleStyle {
        TitleStyle {
            font: self.font.clone(),
            size: self.size.with_key_frames(to),
            color: self.color,
            x: self.x.with_key_frames(to),
            y: self.y.with_key_frames(to),
            align: self.align,
            stroke: self
                .stroke
                .as_ref()
                .map(|stroke| stroke.with_key_frames(to)),
            shadow: self
                .shadow
                .as_ref()
                .map(|shadow| shadow.with_key_frames(to)),
            background: self
                .background
                .as_ref()
                .map(|back| back.with_key_frames(to)),
            spans: self.spans.clone(),
        }
    }

    /// The setting of a name, one of [`TitleStyle::SETTINGS`]: none for one of a stroke, a
    /// shadow or a box that the title does not have.
    pub(crate) fn setting_mut(&mut self, name: &str) -> Option<&mut Param> {
        match name {
            "size" => Some(&mut self.size),
            "x" => Some(&mut self.x),
            "y" => Some(&mut self.y),
            "stroke.width" => self.stroke.as_mut().map(|stroke| &mut stroke.width),
            "shadow.x" => self.shadow.as_mut().map(|shadow| &mut shadow.x),
            "shadow.y" => self.shadow.as_mut().map(|shadow| &mut shadow.y),
            "shadow.blur" => self.shadow.as_mut().map(|shadow| &mut shadow.blur),
            "background.padding" => self.background.as_mut().map(|back| &mut back.padding),
            "background.radius" => self.background.as_mut().map(|back| &mut back.radius),
            _ => None,
        }
    }

    /// Check its settings, each a number or keys, of a title that says `text`: the size from 1
    /// to [`TitleStyle::MOST_SIZE`], the place of the anchor finite, the lengths of its stroke,
    /// its shadow and its box within their ranges, and its runs within the text, in order and
    /// apart ([`TitleSpan`]).
    pub(crate) fn check(&self, text: &str) -> Result<(), crate::ops::OpError> {
        self.size.check("size", 1.0, Self::MOST_SIZE)?;
        self.x.check_with("position", |_| true)?;
        self.y.check_with("position", |_| true)?;
        if let Some(stroke) = &self.stroke {
            stroke.width.check("stroke", 0.0, TitleStroke::MOST_WIDTH)?;
        }
        if let Some(shadow) = &self.shadow {
            let most = TitleShadow::MOST_OFFSET;
            shadow.x.check("shadow", -most, most)?;
            shadow.y.check("shadow", -most, most)?;
            shadow.blur.check("shadow", 0.0, TitleShadow::MOST_BLUR)?;
        }
        if let Some(back) = &self.background {
            back.padding
                .check("background", 0.0, TitleBackground::MOST_PADDING)?;
            back.radius
                .check("background", 0.0, TitleBackground::MOST_RADIUS)?;
        }
        TitleSpan::check_all(&self.spans, text.chars().count())
    }
}

/// How the text of a title is drawn at one moment: the font, the colour, the side of the
/// anchor and the runs of a [`TitleStyle`], and each of its settings that take keys as the
/// number that it is there.
#[derive(Clone, Debug, PartialEq)]
pub struct Styled {
    /// The family of the font, or empty for the one that the engine chooses.
    pub font: String,
    /// The height of its letters in pixels of the timeline.
    pub size: f64,
    /// The colour of its letters.
    pub color: Rgba,
    /// Where its anchor is across the picture: 0 at the left edge, 1 at the right.
    pub x: f64,
    /// Where its anchor is down the picture: 0 at the top edge, 1 at the bottom.
    pub y: f64,
    /// Which side of the text the anchor is on.
    pub align: TextAlign,
    /// The stroke about its letters, if any, its width in pixels of the timeline.
    pub stroke: Option<TitleStroke<f64>>,
    /// The shadow of its letters, if any, its lengths in pixels of the timeline.
    pub shadow: Option<TitleShadow<f64>>,
    /// The box behind its lines, if any, its lengths in pixels of the timeline.
    pub background: Option<TitleBackground<f64>>,
    /// The runs of its text that are drawn otherwise than the rest.
    pub spans: Vec<TitleSpan>,
}

/// Which side of a text its anchor is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    /// The left.
    Left,
    /// The middle.
    Center,
    /// The right.
    Right,
}

/// A colour and how opaque it is, each from 0 to 255: red, green, blue and alpha. It is written
/// as `#rrggbbaa`, in hexadecimal, lowercase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgba(pub [u8; 4]);

impl TryFrom<String> for Rgba {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let wrong = || format!("the colour {text:?} is not of the form #rrggbbaa");
        let digits = text.strip_prefix('#').ok_or_else(wrong)?;
        if digits.len() != 8 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(wrong());
        }
        let mut rgba = [0; 4];
        for (at, channel) in rgba.iter_mut().enumerate() {
            *channel = u8::from_str_radix(&digits[at * 2..at * 2 + 2], 16).map_err(|_| wrong())?;
        }
        Ok(Self(rgba))
    }
}

impl From<Rgba> for String {
    fn from(colour: Rgba) -> Self {
        let [r, g, b, a] = colour.0;
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

/// Where the picture of a clip is put on the picture of its timeline, once it is fitted to it.
///
/// Each of its settings is a number, or keys ([`Param`]), and is written as a number where it
/// has no keys, as it was before it could have them. The keys are at the frames that the keys
/// of the clip's grade are at ([`crate::keyframes::KeyClock`]): those of its media, or its own
/// from its first for a title, a colour and a still. So a key stays on its picture where the
/// clip is trimmed, slipped or moved, and comes sooner or later where its speed changes, as
/// the Stretch Keyframes of `DaVinci`'s speed dialog has the keys of the Edit page do (p. 1073).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    /// How far it is moved right, as a share of the width of the timeline.
    pub x: Param,
    /// How far it is moved down, as a share of the height of the timeline.
    pub y: Param,
    /// How much larger it is made, about the middle of the picture: above 0, and at most 16.
    pub scale: Param,
    /// How far it is turned clockwise, in degrees.
    pub rotation: Param,
    /// How opaque it is: from 0, not seen, to 1.
    pub opacity: Param,
}

impl Transform {
    /// The picture as it is fitted to the timeline: not moved, not made larger, not turned, and
    /// opaque.
    pub const NONE: Transform = Transform {
        x: Param::Fixed(0.0),
        y: Param::Fixed(0.0),
        scale: Param::Fixed(1.0),
        rotation: Param::Fixed(0.0),
        opacity: Param::Fixed(1.0),
    };

    /// The most that a picture is made larger.
    pub const MOST_SCALE: f64 = 16.0;

    /// The names of its settings, as a path names them after `transform.`.
    pub const SETTINGS: [&'static str; 5] = ["x", "y", "scale", "rotation", "opacity"];

    /// Where the picture is at a frame of its keys.
    #[must_use]
    pub fn at(&self, frame: f64) -> Placed {
        Placed {
            x: self.x.value_at(frame),
            y: self.y.value_at(frame),
            scale: self.scale.value_at(frame),
            rotation: self.rotation.value_at(frame),
            opacity: self.opacity.value_at(frame),
        }
    }

    /// Whether any of its settings has keys.
    #[must_use]
    pub fn is_animated(&self) -> bool {
        [&self.x, &self.y, &self.scale, &self.rotation, &self.opacity]
            .iter()
            .any(|setting| setting.is_animated())
    }

    /// It with each key of its settings at the frame `to` of its frame
    /// ([`Param::with_key_frames`]).
    #[must_use]
    pub fn with_key_frames(&self, to: &impl Fn(i64) -> i64) -> Transform {
        Transform {
            x: self.x.with_key_frames(to),
            y: self.y.with_key_frames(to),
            scale: self.scale.with_key_frames(to),
            rotation: self.rotation.with_key_frames(to),
            opacity: self.opacity.with_key_frames(to),
        }
    }

    /// The setting of a name, one of [`Transform::SETTINGS`].
    pub(crate) fn setting_mut(&mut self, name: &str) -> Option<&mut Param> {
        match name {
            "x" => Some(&mut self.x),
            "y" => Some(&mut self.y),
            "scale" => Some(&mut self.scale),
            "rotation" => Some(&mut self.rotation),
            "opacity" => Some(&mut self.opacity),
            _ => None,
        }
    }

    /// Check its settings, each a number or keys: finite, the scale above 0 and at most
    /// [`Transform::MOST_SCALE`], and the opacity from 0 to 1.
    pub(crate) fn check(&self) -> Result<(), crate::ops::OpError> {
        let what = "transform";
        self.x.check_with(what, |_| true)?;
        self.y.check_with(what, |_| true)?;
        self.rotation.check_with(what, |_| true)?;
        self.scale
            .check_with(what, |scale| scale > 0.0 && scale <= Self::MOST_SCALE)?;
        self.opacity.check(what, 0.0, 1.0)
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self::NONE
    }
}

/// Where a picture is put at one moment: the settings of a [`Transform`], each as the number
/// that it is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// How far it is moved right, as a share of the width of the timeline.
    pub x: f64,
    /// How far it is moved down, as a share of the height of the timeline.
    pub y: f64,
    /// How much larger it is made, about the middle of the picture.
    pub scale: f64,
    /// How far it is turned clockwise, in degrees.
    pub rotation: f64,
    /// How opaque it is: from 0, not seen, to 1.
    pub opacity: f64,
}

impl Placed {
    /// The picture as it is fitted to the timeline: not moved, not made larger, not turned, and
    /// opaque.
    pub const NONE: Placed = Placed {
        x: 0.0,
        y: 0.0,
        scale: 1.0,
        rotation: 0.0,
        opacity: 1.0,
    };
}

impl Default for Placed {
    fn default() -> Self {
        Self::NONE
    }
}

impl From<Placed> for Transform {
    /// A transform with no keys, of these numbers.
    fn from(placed: Placed) -> Self {
        Transform {
            x: placed.x.into(),
            y: placed.y.into(),
            scale: placed.scale.into(),
            rotation: placed.rotation.into(),
            opacity: placed.opacity.into(),
        }
    }
}

/// How much of the picture of a clip is cut away at each of its sides, before it is put on the
/// picture of its timeline (the Cropping of the Inspector): the picture stays where it is, and
/// what is cut away shows what is below it.
///
/// Each of its settings is a number, or keys, as those of a [`Transform`] are, at the same
/// frames. The sides are shares of the picture, and so cut as much of it at any size; the
/// softness is ours in its unit, a share of the height of the picture over which each cut edge
/// fades, inward from where it is cut.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crop {
    /// How much is cut away at the left, as a share of the width of the picture: from 0 to 1.
    pub left: Param,
    /// How much is cut away at the right, as a share of the width.
    pub right: Param,
    /// How much is cut away at the top, as a share of the height.
    pub top: Param,
    /// How much is cut away at the bottom, as a share of the height.
    pub bottom: Param,
    /// How far each cut edge fades, as a share of the height: from 0, a sharp edge, to 1.
    pub softness: Param,
}

impl Crop {
    /// The picture whole.
    pub const NONE: Crop = Crop {
        left: Param::Fixed(0.0),
        right: Param::Fixed(0.0),
        top: Param::Fixed(0.0),
        bottom: Param::Fixed(0.0),
        softness: Param::Fixed(0.0),
    };

    /// The names of its settings, as a path names them after `crop.`.
    pub const SETTINGS: [&'static str; 5] = ["left", "right", "top", "bottom", "softness"];

    /// What is cut away at a frame of its keys.
    #[must_use]
    pub fn at(&self, frame: f64) -> Cropped {
        Cropped {
            left: self.left.value_at(frame),
            right: self.right.value_at(frame),
            top: self.top.value_at(frame),
            bottom: self.bottom.value_at(frame),
            softness: self.softness.value_at(frame),
        }
    }

    fn settings(&self) -> [&Param; 5] {
        [
            &self.left,
            &self.right,
            &self.top,
            &self.bottom,
            &self.softness,
        ]
    }

    /// Whether any of its settings has keys.
    #[must_use]
    pub fn is_animated(&self) -> bool {
        self.settings().iter().any(|setting| setting.is_animated())
    }

    /// It with each key of its settings at the frame `to` of its frame
    /// ([`Param::with_key_frames`]).
    #[must_use]
    pub fn with_key_frames(&self, to: &impl Fn(i64) -> i64) -> Crop {
        Crop {
            left: self.left.with_key_frames(to),
            right: self.right.with_key_frames(to),
            top: self.top.with_key_frames(to),
            bottom: self.bottom.with_key_frames(to),
            softness: self.softness.with_key_frames(to),
        }
    }

    /// The setting of a name, one of [`Crop::SETTINGS`].
    pub(crate) fn setting_mut(&mut self, name: &str) -> Option<&mut Param> {
        match name {
            "left" => Some(&mut self.left),
            "right" => Some(&mut self.right),
            "top" => Some(&mut self.top),
            "bottom" => Some(&mut self.bottom),
            "softness" => Some(&mut self.softness),
            _ => None,
        }
    }

    /// Check its settings, each a number or keys: from 0 to 1.
    pub(crate) fn check(&self) -> Result<(), crate::ops::OpError> {
        self.settings()
            .iter()
            .try_for_each(|setting| setting.check("crop", 0.0, 1.0))
    }
}

impl Default for Crop {
    fn default() -> Self {
        Self::NONE
    }
}

/// What is cut away of a picture at one moment: the settings of a [`Crop`], each as the number
/// that it is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cropped {
    /// The share of the width cut away at the left.
    pub left: f64,
    /// The share of the width cut away at the right.
    pub right: f64,
    /// The share of the height cut away at the top.
    pub top: f64,
    /// The share of the height cut away at the bottom.
    pub bottom: f64,
    /// The share of the height over which each cut edge fades.
    pub softness: f64,
}

impl Cropped {
    /// The picture whole.
    pub const NONE: Cropped = Cropped {
        left: 0.0,
        right: 0.0,
        top: 0.0,
        bottom: 0.0,
        softness: 0.0,
    };
}

impl Default for Cropped {
    fn default() -> Self {
        Self::NONE
    }
}

/// A transition between two clips of a track that meet, the one that ends where the other
/// starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    /// What it is known by.
    pub id: Id,
    /// How the one clip gives way to the other.
    pub kind: TransitionKind,
    /// The clip that ends at the cut.
    pub left: Id,
    /// The clip that starts at the cut.
    pub right: Id,
    /// How many frames it lasts.
    pub length: i64,
    /// Where it lies about the cut.
    pub align: Alignment,
    /// How the clip that starts at the cut rises, on a crossfade (p. 3831). It may be left out,
    /// as 0 dB, a straight line.
    #[serde(default)]
    pub fade_in_level_db: CrossfadeLevel,
    /// How the clip that ends at the cut falls, on a crossfade. It may be left out, as 0 dB.
    #[serde(default)]
    pub fade_out_level_db: CrossfadeLevel,
    /// The settings of a Smooth Cut (see [`crate::motion::SmoothCut`]), of a transition of that
    /// kind only; one of that kind that has none is drawn as
    /// [`crate::motion::SmoothCut::DEFAULT`] says. It is written only where it is there, and may
    /// be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smooth: Option<crate::motion::SmoothCut>,
}

impl Transition {
    /// The frames that it shows of its left clip after the cut, and of its right clip before
    /// the cut: of one whose middle is at the cut, `ceil(length / 2)` and `floor(length / 2)`;
    /// of one that starts at the cut, all of them of the left clip, and of one that ends at it,
    /// all of them of the right clip. It lies over the frames from the first of those of the
    /// right clip to the last of those of the left.
    #[must_use]
    pub fn handles(&self) -> (i64, i64) {
        let length = self.length;
        match self.align {
            Alignment::Center => (length - length / 2, length / 2),
            Alignment::Start => (length, 0),
            Alignment::End => (0, length),
        }
    }

    /// Check its settings of a Smooth Cut: only a transition of that kind has them, else they
    /// are refused as `smooth`; and they are within their bounds
    /// ([`crate::motion::SmoothCut::check`]).
    pub(crate) fn check_smooth(&self) -> Result<(), crate::ops::OpError> {
        let Some(smooth) = &self.smooth else {
            return Ok(());
        };
        if self.kind != TransitionKind::SmoothCut {
            return Err(crate::ops::OpError::OutOfRange { what: "smooth" });
        }
        smooth.check()
    }
}

/// How one clip gives way to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    /// The pictures are mixed, the one fading as the other comes up. On tracks of picture.
    Dissolve,
    /// The picture fades to black and up from it. On tracks of picture.
    DipBlack,
    /// The picture fades to white and up from it. On tracks of picture.
    DipWhite,
    /// The sounds are mixed, the one falling as the other rises, at the levels of the transition.
    /// On tracks of sound.
    Crossfade,
    /// The picture of the one is morphed into the picture of the other along the motion between
    /// them, so that a jump cut in a talk is not seen (pp. 619–622): by optical flow, or by
    /// Speed Warp, as its settings say (`smooth`). On tracks of picture. It is exported and
    /// exchanged with other editors as a dissolve, and drawn as one where no morph is drawn.
    SmoothCut,
}

/// Where a transition lies about the cut that it is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
    /// It starts at the cut.
    Start,
    /// Its middle is at the cut.
    Center,
    /// It ends at the cut.
    End,
}

/// A subtitle: text shown on frames `start` to `start + length` of the timeline.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    /// What it is known by.
    pub id: Id,
    /// The frame of the timeline that it is first shown at.
    pub start: i64,
    /// How many frames it is shown for.
    pub length: i64,
    /// What it says: from 1 to 1000 characters.
    pub text: String,
    /// Its words, where it was made from a transcript (see [`crate::captions::CueWord`]): the
    /// characters of its text that each is, and when it is said, in frames after its first. It
    /// is written only where it has some, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<crate::captions::CueWord>,
}

/// Why a project cannot be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// It is not an object of JSON.
    #[error("the project is not an object")]
    NotAnObject,
    /// It names no schema, or one that is not a whole number of at least 0.
    #[error("the project names no schema")]
    NoSchema,
    /// It is of another schema.
    #[error("the project is of schema {0}, and this engine reads schema {SCHEMA}")]
    Schema(u64),
    /// It is not a project.
    #[error("the project cannot be read: {0}")]
    Json(#[from] serde_json::Error),
    /// It is a project, but not one that the operations could have made.
    #[error("the project is not valid: {0}")]
    Invalid(#[from] Invalid),
}

impl Project {
    /// A project with nothing in it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            schema: SCHEMA,
            next_id: 1,
            bins: vec![],
            media: vec![],
            timelines: vec![],
            groups: vec![],
            color: ColorSettings::default(),
            photos: vec![],
            albums: vec![],
            raw: BTreeMap::new(),
            cache: CacheSettings::default(),
            ai: crate::ai::ProjectAi::default(),
        }
    }

    /// Read a project, refusing one of another schema before anything else is looked at, and
    /// then one that the operations could not have made (see [`Project::validate`], which also
    /// puts the things of each track in order and raises `next_id` where it is too low).
    ///
    /// # Errors
    /// It is not an object, it names no schema or another one, it is not a project, or it is
    /// not a valid one.
    pub fn from_value(value: serde_json::Value) -> Result<Self, ReadError> {
        let schema = schema_of(&value)?;
        if schema != u64::from(SCHEMA) {
            return Err(ReadError::Schema(schema));
        }
        let raw: RawProject = serde_json::from_value(value)?;
        Self::try_from(raw)
    }

    /// Read a project of this schema, as [`Project::from_value`] does, or one of an earlier
    /// schema, as [`crate::upgrade::from_schema_1`], [`crate::upgrade::from_schema_2`],
    /// [`crate::upgrade::from_schema_3`], [`crate::upgrade::from_schema_4`] and
    /// [`crate::upgrade::from_schema_5`] do.
    /// Gives back the schema that it was upgraded from, if it was.
    ///
    /// # Errors
    /// It is not an object, it names no schema or one that is none of these, it is not a project
    /// of its schema, or it is not a valid one.
    pub fn from_value_upgrading(
        value: serde_json::Value,
    ) -> Result<(Self, Option<u32>), ReadError> {
        crate::count::valued();
        match schema_of(&value)? {
            1 => Ok((crate::upgrade::from_schema_1(value)?, Some(1))),
            2 => Ok((crate::upgrade::from_schema_2(value)?, Some(2))),
            3 => Ok((crate::upgrade::from_schema_3(value)?, Some(3))),
            4 => Ok((crate::upgrade::from_schema_4(value)?, Some(4))),
            5 => Ok((crate::upgrade::from_schema_5(value)?, Some(5))),
            _ => Ok((Self::from_value(value)?, None)),
        }
    }

    /// Read a project of this schema straight from the bytes of its file, with no
    /// `serde_json::Value` of the whole of it, changed by `prepare` before it is checked: what
    /// [`Project::from_value_upgrading`] gives for the JSON of the same bytes, where `prepare`
    /// makes to the project the change that was made to that JSON before it was read.
    ///
    /// Only bytes that begin by naming this schema, `{"schema": 6` with any whitespace between
    /// (as the engine writes every project), are read so, and only where serde reads them as a
    /// project of this schema with each of its fields once. For all other bytes it gives
    /// `Ok(None)` and calls nothing: they are read from their JSON, as every project was read
    /// before, which also says what is wrong with them where something is. For bytes that it
    /// reads, the two give the same project, which the tests hold for the samples and for every
    /// project of the tests.
    ///
    /// # Errors
    /// The project is read, but it is not a valid one ([`ReadError::Invalid`]), as
    /// [`Project::from_value_upgrading`] says of it too.
    pub fn from_slice_with(
        bytes: &[u8],
        prepare: impl FnOnce(&mut Project),
    ) -> Result<Option<Self>, ReadError> {
        if named_schema(bytes) != Some(u64::from(SCHEMA)) {
            return Ok(None);
        }
        let Ok(raw) = serde_json::from_slice::<RawProject>(bytes) else {
            return Ok(None);
        };
        if raw.schema != SCHEMA {
            return Ok(None);
        }
        crate::count::parsed();
        let mut project = unchecked(raw);
        prepare(&mut project);
        project.validate()?;
        Ok(Some(project))
    }
}

/// The schema that a project names.
pub(crate) fn schema_of(value: &serde_json::Value) -> Result<u64, ReadError> {
    value
        .as_object()
        .ok_or(ReadError::NotAnObject)?
        .get("schema")
        .and_then(serde_json::Value::as_u64)
        .ok_or(ReadError::NoSchema)
}

/// The schema that the bytes of a file of a project name where they begin by naming it, as the
/// engine writes every project: `{`, then `"schema"`, `:` and a whole number followed by `,` or
/// `}`, with whitespace between them as JSON allows it. None where they begin otherwise, or the
/// number is not one that JSON writes so (a leading zero, a fraction, an exponent).
#[must_use]
pub fn named_schema(bytes: &[u8]) -> Option<u64> {
    let rest = after_blank(bytes).strip_prefix(b"{")?;
    let rest = after_blank(rest).strip_prefix(b"\"schema\"")?;
    let rest = after_blank(rest).strip_prefix(b":")?;
    let rest = after_blank(rest);
    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let (number, rest) = rest.split_at(digits);
    if number.is_empty() || (number.len() > 1 && number[0] == b'0') {
        return None;
    }
    if !matches!(after_blank(rest).first(), Some(b',' | b'}')) {
        return None;
    }
    std::str::from_utf8(number).ok()?.parse().ok()
}

/// The bytes after the whitespace that they begin with, as JSON counts it.
fn after_blank(bytes: &[u8]) -> &[u8] {
    let blank = bytes
        .iter()
        .take_while(|byte| matches!(**byte, b' ' | b'\t' | b'\n' | b'\r'))
        .count();
    &bytes[blank..]
}

impl Default for Project {
    fn default() -> Self {
        Self::new()
    }
}

impl Timeline {
    /// A timeline with no tracks, at `rate`, of 1920 by 1080 pixels and 48000 samples a second.
    #[must_use]
    pub fn new(id: impl Into<Id>, name: impl Into<String>, rate: Rate) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            rate,
            width: 1920,
            height: 1080,
            sample_rate: 48000,
            tracks: vec![],
            grade: Grade::default(),
            buses: audio::first_buses(),
            vcas: vec![],
            track_groups: vec![],
            audio: TimelineAudio::default(),
            start_timecode: Timecode::ZERO,
            markers: vec![],
            multicam: None,
        }
    }
}

impl Track {
    /// A track of `kind` with nothing on it, named by its id, seen or heard, and not locked;
    /// with no language if it is a track of subtitles.
    #[must_use]
    pub fn new(id: impl Into<Id>, kind: TrackKind) -> Self {
        let id = id.into();
        Self {
            name: id.clone(),
            color: None,
            id,
            kind,
            enabled: true,
            locked: false,
            clips: vec![],
            transitions: vec![],
            language: String::new(),
            cues: vec![],
            audio: TrackAudio::default(),
            caption_style: None,
            category: None,
        }
    }

    /// The track with `clips` on it.
    #[must_use]
    pub fn with_clips(mut self, clips: Vec<Clip>) -> Self {
        self.clips = crate::shared::shared(clips);
        self
    }

    /// Check what it holds of the features of the Neural Engine: a style of its subtitles only
    /// where it is a track of subtitles, and one within its bounds
    /// ([`crate::captions::CaptionStyle::check`]); a category only where it is a track of
    /// sound. Of a track of another kind each is refused as `track_ai`, as
    /// `set_track_ai` refuses it.
    pub(crate) fn check_ai(&self) -> Result<(), crate::ops::OpError> {
        let of_kind = |kind: TrackKind| {
            if self.kind == kind {
                Ok(())
            } else {
                Err(crate::ops::OpError::OutOfRange { what: "track_ai" })
            }
        };
        if let Some(style) = &self.caption_style {
            of_kind(TrackKind::Subtitle)?;
            style.check()?;
        }
        if self.category.is_some() {
            of_kind(TrackKind::Audio)?;
        }
        Ok(())
    }
}

impl Clip {
    /// A clip of `source` at `start` for `length` frames, played as it is: seen and heard, at its
    /// speed, forward, in no group, not moved, at its loudness, in the middle, not faded, not
    /// graded and with no composition.
    #[must_use]
    pub fn new(id: impl Into<Id>, source: Source, start: i64, length: i64) -> Self {
        Self {
            id: id.into(),
            start,
            length,
            source,
            enabled: true,
            speed: Speed::ONE,
            reverse: false,
            retime: None,
            retime_process: RetimeProcess::Nearest,
            link: None,
            transform: Transform::NONE,
            crop: Crop::NONE,
            composite: Composite::Normal,
            gain_db: AudioParam::Fixed(0.0),
            pan: AudioParam::Fixed(0.0),
            fade_in: 0,
            fade_out: 0,
            audio_fade_in: None,
            audio_fade_out: None,
            eq: Equalizer::clip(),
            effects: vec![],
            pitch_correction: false,
            pitch: ClipPitch::default(),
            channels: None,
            grade: Grade::default(),
            group: None,
            fusion: None,
            stabilize: None,
            name: None,
            markers: vec![],
            raw: None,
            cache: ClipCache::default(),
            ai: crate::ai::ClipAi::default(),
        }
    }

    /// A clip of `media` from `source_in`, as [`Clip::new`] makes it.
    #[must_use]
    pub fn of_media(
        id: impl Into<Id>,
        media: impl Into<Id>,
        source_in: Time,
        start: i64,
        length: i64,
    ) -> Self {
        let source = Source::Media {
            media: media.into(),
            source_in,
        };
        Self::new(id, source, start, length)
    }

    /// A clip of track `track` of the other timeline `timeline` from `source_in`, as
    /// [`Clip::new`] makes it.
    #[must_use]
    pub fn of_nested(
        id: impl Into<Id>,
        timeline: impl Into<Id>,
        track: impl Into<Id>,
        source_in: Time,
        start: i64,
        length: i64,
    ) -> Self {
        let source = Source::Nested {
            timeline: timeline.into(),
            track: track.into(),
            source_in,
        };
        Self::new(id, source, start, length)
    }

    /// The media that it is cut from, if it is cut from media itself: none for a clip of a
    /// track of another timeline, whatever media the clips of that track are cut from.
    #[must_use]
    pub fn media(&self) -> Option<&Id> {
        match &self.source {
            Source::Media { media, .. } => Some(media),
            Source::Title { .. } | Source::Color { .. } | Source::Nested { .. } => None,
        }
    }

    /// The other timeline and its track that it is cut from, if it is cut from one
    /// ([`Source::Nested`]).
    #[must_use]
    pub fn nested(&self) -> Option<(&Id, &Id)> {
        match &self.source {
            Source::Nested {
                timeline, track, ..
            } => Some((timeline, track)),
            Source::Media { .. } | Source::Title { .. } | Source::Color { .. } => None,
        }
    }

    /// Where it begins in what it is cut from, if it is cut from something: in its media, or
    /// in the other timeline of the track that it is cut from. None for a title or a colour.
    #[must_use]
    pub fn source_in(&self) -> Option<Time> {
        match &self.source {
            Source::Media { source_in, .. } | Source::Nested { source_in, .. } => Some(*source_in),
            Source::Title { .. } | Source::Color { .. } => None,
        }
    }

    /// Where it begins in what it is cut from, to be changed, if it is cut from something
    /// ([`Clip::source_in`]).
    pub fn source_in_mut(&mut self) -> Option<&mut Time> {
        match &mut self.source {
            Source::Media { source_in, .. } | Source::Nested { source_in, .. } => Some(source_in),
            Source::Title { .. } | Source::Color { .. } => None,
        }
    }

    /// The frame after its last one.
    #[must_use]
    pub fn end(&self) -> i64 {
        self.start.saturating_add(self.length)
    }

    /// The name that it is shown and exported by: its own where it has one, else that of its
    /// media in `project`, or of the other timeline whose track it is cut from. None for a
    /// clip of a title or a colour with no name of its own, and for one whose media, or whose
    /// other timeline, the project has not.
    #[must_use]
    pub fn name_in<'a>(&'a self, project: &'a Project) -> Option<&'a str> {
        self.name.as_deref().or_else(|| {
            if let Some((timeline, _)) = self.nested() {
                let found = project.timelines.iter().find(|t| t.id == *timeline)?;
                return Some(found.name.as_str());
            }
            let media = self.media()?;
            let found = project.media.iter().find(|m| m.id == *media)?;
            Some(found.name.as_str())
        })
    }
}

#[cfg(any(test, feature = "sample"))]
impl Project {
    /// A small project to test with: ten seconds of a talk, on one track of picture and one
    /// of sound.
    ///
    /// The engine makes an id of a letter for the kind of the thing and `next_id`, and then adds
    /// one to `next_id`; so an id that it makes is new, whatever its letter, as long as `next_id`
    /// is above the number that every id of the project ends in. The ids here were written by
    /// hand, as those of a project made elsewhere may be, and the last of them ends in 2: so
    /// `next_id` is 3.
    #[must_use]
    pub fn sample() -> Self {
        const SCALE: u32 = 15360;
        let clip = |id: &str| {
            let start = Time {
                ticks: 0,
                scale: SCALE,
            };
            Clip::of_media(id, "m1", start, 0, 100)
        };
        let mut timeline = Timeline::new("t1", "Timeline 1", Rate { num: 25, den: 1 });
        timeline.tracks = crate::shared::shared([
            Track::new("V1", TrackKind::Video).with_clips(vec![clip("c1")]),
            Track::new("A1", TrackKind::Audio).with_clips(vec![clip("c2")]),
        ]);
        Self {
            schema: SCHEMA,
            next_id: 3,
            bins: vec![],
            media: vec![Shared::new(Media {
                id: "m1".into(),
                path: "C:/media/talk.mp4".into(),
                identity: Identity {
                    size: 12_500_000,
                    modified_us: 1_790_000_000_000_000,
                    digest: "0".repeat(64),
                },
                facts: Facts {
                    duration: Time {
                        ticks: 10 * i64::from(SCALE),
                        scale: SCALE,
                    },
                    video: Some(VideoFacts {
                        still: false,
                        width: 1920,
                        height: 1080,
                        rate: Rate { num: 25, den: 1 },
                        codec: "h264".into(),
                        bits: 8,
                        rotation: 0,
                        mirror: false,
                        color: None,
                    }),
                    audio: Some(AudioFacts {
                        rate: 48000,
                        channels: 2,
                        codec: "aac".into(),
                        layout: None,
                        streams: None,
                    }),
                    timecode: None,
                    reel: None,
                    time_reference: None,
                },
                proxy: None,
                name: "talk.mp4".into(),
                bin: None,
                mark_in: None,
                mark_out: None,
                color_override: ColorOverride::default(),
                audio_config: None,
                slate: crate::Slate::default(),
                raw: None,
                read_by: None,
                ai: crate::ai::MediaAi::default(),
            })],
            timelines: vec![Shared::new(timeline)],
            groups: vec![],
            color: ColorSettings::default(),
            photos: vec![],
            albums: vec![],
            raw: BTreeMap::new(),
            cache: CacheSettings::default(),
            ai: crate::ai::ProjectAi::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_written_with_the_names_that_other_languages_read() {
        let text = serde_json::to_string_pretty(&Project::sample()).unwrap();
        let written: serde_json::Value = serde_json::from_str(&text).unwrap();
        let clip = |id: &str| {
            serde_json::json!({
                "id": id,
                "start": 0,
                "length": 100,
                "source": { "kind": "media", "media": "m1", "in": { "ticks": 0, "scale": 15360 } },
                "enabled": true,
                "speed": { "num": 1, "den": 1 },
                "reverse": false,
                "link": null,
                "transform": { "x": 0.0, "y": 0.0, "scale": 1.0, "rotation": 0.0, "opacity": 1.0 },
                "crop": { "left": 0.0, "right": 0.0, "top": 0.0, "bottom": 0.0, "softness": 0.0 },
                "composite": "normal",
                "gain_db": 0.0,
                "pan": 0.0,
                "fade_in": 0,
                "fade_out": 0,
                "grade": { "nodes": [], "links": [{ "from": "source", "to": "output", "kind": "rgb", "input": 0 }] },
                "group": null,
            })
        };
        let expected = serde_json::json!({
            "schema": 6,
            "next_id": 3,
            "bins": [],
            "media": [{
                "id": "m1",
                "path": "C:/media/talk.mp4",
                "identity": {
                    "size": 12_500_000,
                    "modified_us": 1_790_000_000_000_000_i64,
                    "digest": "0".repeat(64),
                },
                "facts": {
                    "duration": { "ticks": 153_600, "scale": 15360 },
                    "video": {
                        "width": 1920,
                        "height": 1080,
                        "rate": { "num": 25, "den": 1 },
                        "codec": "h264",
                        "bits": 8,
                        "rotation": 0,
                    },
                    "audio": { "rate": 48000, "channels": 2, "codec": "aac" },
                },
                "name": "talk.mp4",
                "bin": null,
                "mark_in": null,
                "mark_out": null,
                "color_override": {
                    "input": null, "levels": "auto", "lut": { "1d": null, "3d": null }, "inverse_drt": true,
                },
            }],
            "timelines": [{
                "id": "t1",
                "name": "Timeline 1",
                "rate": { "num": 25, "den": 1 },
                "width": 1920,
                "height": 1080,
                "sample_rate": 48000,
                "tracks": [
                    {
                        "id": "V1",
                        "kind": "video",
                        "name": "V1",
                        "enabled": true,
                        "locked": false,
                        "clips": [clip("c1")],
                        "transitions": [],
                    },
                    {
                        "id": "A1",
                        "kind": "audio",
                        "name": "A1",
                        "enabled": true,
                        "locked": false,
                        "clips": [clip("c2")],
                        "transitions": [],
                    },
                ],
                "grade": { "nodes": [], "links": [{ "from": "source", "to": "output", "kind": "rgb", "input": 0 }] },
            }],
            "groups": [],
            "color": serde_json::to_value(ColorSettings::default()).unwrap(),
        });
        let mut expected = expected;
        let timeline = &mut expected["timelines"][0];
        crate::audio::written::with(timeline, crate::audio::written::timeline());
        crate::audio::written::with(&mut timeline["tracks"][1], crate::audio::written::track());
        for track in [0, 1] {
            let clip = &mut timeline["tracks"][track]["clips"][0];
            crate::audio::written::with(clip, crate::audio::written::clip());
        }
        assert_eq!(written, expected);
    }

    #[test]
    fn a_project_is_written_and_read_back_as_it_was() {
        let project = Project::sample();
        let text = serde_json::to_string_pretty(&project).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&text).unwrap(), project);
    }

    #[test]
    fn a_project_of_another_schema_is_refused() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["schema"] = 99.into();
        let error = Project::from_value(value).unwrap_err();
        assert!(error.to_string().contains("schema 99"), "{error}");
    }

    #[test]
    fn a_field_that_is_not_known_is_refused() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["colour"] = "red".into();
        let error = Project::from_value(value).unwrap_err();
        assert!(matches!(error, ReadError::Json(_)), "{error}");
    }

    #[test]
    fn a_field_that_is_not_known_is_refused_in_a_clip_too() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["timelines"][0]["tracks"][0]["clips"][0]["colour"] = "red".into();
        let error = Project::from_value(value).unwrap_err();
        assert!(matches!(error, ReadError::Json(_)), "{error}");
        assert!(error.to_string().contains("colour"), "{error}");
    }

    #[test]
    fn a_project_that_is_deserialized_directly_is_checked_too() {
        // One that validate refuses: c1 cut from media that is not there.
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["timelines"][0]["tracks"][0]["clips"][0]["source"]["media"] = "m9".into();
        let error = serde_json::from_value::<Project>(value).unwrap_err();
        assert!(
            error.to_string().contains("there is no media m9"),
            "{error}"
        );

        // One of another schema.
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["schema"] = 7.into();
        let error = serde_json::from_value::<Project>(value).unwrap_err();
        assert!(error.to_string().contains("schema 7"), "{error}");
        // And one of an earlier schema, which is read only where it is upgraded.
        for earlier in [4, 5] {
            let mut value = serde_json::to_value(Project::sample()).unwrap();
            value["schema"] = earlier.into();
            let error = serde_json::from_value::<Project>(value).unwrap_err();
            assert!(
                error.to_string().contains(&format!("schema {earlier}")),
                "{error}"
            );
        }

        // One that validate puts right.
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["next_id"] = 1.into();
        let project: Project = serde_json::from_value(value).unwrap();
        assert_eq!(project, Project::sample());
    }

    #[test]
    fn a_project_that_validate_refuses_is_named_so_by_from_value() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["timelines"][0]["tracks"][0]["clips"][0]["source"]["media"] = "m9".into();
        let error = Project::from_value(value).unwrap_err();
        assert!(matches!(error, ReadError::Invalid(_)), "{error}");
    }

    #[test]
    fn a_project_is_read_from_a_value_as_it_was() {
        let value = serde_json::to_value(Project::sample()).unwrap();
        assert_eq!(Project::from_value(value).unwrap(), Project::sample());
    }

    #[test]
    fn a_new_project_holds_nothing_and_makes_its_first_id_with_1() {
        let project = Project::new();
        assert_eq!(project.schema, SCHEMA);
        assert_eq!(project.next_id, 1);
        assert_eq!(project.media, []);
        assert_eq!(project.timelines, []);
        assert_eq!(Project::default(), project);
    }

    #[test]
    fn what_is_not_an_object_is_not_a_project() {
        let error = Project::from_value(serde_json::json!([1])).unwrap_err();
        assert!(matches!(error, ReadError::NotAnObject), "{error}");
        assert_eq!(error.to_string(), "the project is not an object");
    }

    #[test]
    fn a_project_that_names_no_schema_is_refused() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value.as_object_mut().unwrap().remove("schema");
        let error = Project::from_value(value).unwrap_err();
        assert!(matches!(error, ReadError::NoSchema), "{error}");
        assert_eq!(error.to_string(), "the project names no schema");
        for schema in [
            serde_json::json!(-1),
            serde_json::json!(1.5),
            serde_json::json!("1"),
        ] {
            let mut value = serde_json::to_value(Project::sample()).unwrap();
            value["schema"] = schema;
            let error = Project::from_value(value).unwrap_err();
            assert!(matches!(error, ReadError::NoSchema), "{error}");
        }
    }

    #[test]
    fn a_schema_too_large_for_the_field_is_named_as_it_is() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["schema"] = 5_000_000_000_u64.into();
        let error = Project::from_value(value).unwrap_err();
        assert!(error.to_string().contains("schema 5000000000"), "{error}");
    }

    #[test]
    fn a_rate_of_no_frames_is_refused() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["timelines"][0]["rate"]["num"] = 0.into();
        let error = Project::from_value(value).unwrap_err();
        assert!(matches!(error, ReadError::Json(_)), "{error}");
        assert!(error.to_string().contains("`num` of 0"), "{error}");
    }

    #[test]
    fn a_rate_over_no_time_is_refused() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["timelines"][0]["rate"]["den"] = 0.into();
        let error = Project::from_value(value).unwrap_err();
        assert!(matches!(error, ReadError::Json(_)), "{error}");
        assert!(error.to_string().contains("`den` of 0"), "{error}");
    }

    #[test]
    fn a_rate_of_a_file_with_a_zero_in_it_is_refused_too() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["media"][0]["facts"]["video"]["rate"]["num"] = 0.into();
        assert!(Project::from_value(value).is_err());
    }

    #[test]
    fn a_track_is_written_and_read_with_the_fields_of_its_kind_only() {
        let mut subtitles = Track::new("S1", TrackKind::Subtitle);
        subtitles.language = "zh".into();
        subtitles.cues = vec![Cue {
            id: "q9".into(),
            start: 100,
            length: 50,
            text: "你好".into(),
            words: Vec::new(),
        }];
        let written = serde_json::to_value(&subtitles).unwrap();
        assert_eq!(
            written,
            serde_json::json!({
                "id": "S1", "kind": "subtitle", "name": "S1", "enabled": true, "locked": false,
                "language": "zh", "cues": [{ "id": "q9", "start": 100, "length": 50, "text": "你好" }],
            })
        );
        assert_eq!(serde_json::from_value::<Track>(written).unwrap(), subtitles);

        let read = |value: serde_json::Value| serde_json::from_value::<Track>(value);
        let video = serde_json::to_value(Track::new("V1", TrackKind::Video)).unwrap();
        let mut with_cues = video.clone();
        with_cues["cues"] = serde_json::json!([]);
        let error = read(with_cues).unwrap_err().to_string();
        assert!(error.contains("a video track has no `cues`"), "{error}");
        let mut without_transitions = video;
        without_transitions
            .as_object_mut()
            .unwrap()
            .remove("transitions");
        let error = read(without_transitions).unwrap_err().to_string();
        assert!(error.contains("missing field `transitions`"), "{error}");
        let error = read(serde_json::json!({
            "id": "S1", "kind": "subtitle", "name": "S1", "enabled": true, "locked": false,
            "language": "", "cues": [], "clips": [],
        }))
        .unwrap_err()
        .to_string();
        assert!(error.contains("a subtitle track has no `clips`"), "{error}");
    }

    #[test]
    fn a_field_that_may_be_null_may_not_be_left_out() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["media"][0].as_object_mut().unwrap().remove("bin");
        let error = Project::from_value(value).unwrap_err();
        assert!(error.to_string().contains("missing field `bin`"), "{error}");
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["timelines"][0]["tracks"][0]["clips"][0]
            .as_object_mut()
            .unwrap()
            .remove("link");
        let error = Project::from_value(value).unwrap_err();
        assert!(
            error.to_string().contains("missing field `link`"),
            "{error}"
        );
    }

    #[test]
    fn what_schema_3_adds_may_be_left_out_and_is_read_as_changing_nothing() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value.as_object_mut().unwrap().remove("groups");
        let timeline = value["timelines"][0].as_object_mut().unwrap();
        timeline.remove("grade");
        for track in timeline["tracks"].as_array_mut().unwrap() {
            for clip in track["clips"].as_array_mut().unwrap() {
                let clip = clip.as_object_mut().unwrap();
                clip.remove("grade");
                clip.remove("group");
            }
        }
        assert_eq!(Project::from_value(value).unwrap(), Project::sample());
    }

    #[test]
    fn a_clip_names_its_media_in_its_source_only() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["timelines"][0]["tracks"][0]["clips"][0]["media"] = "m1".into();
        let error = Project::from_value(value).unwrap_err();
        assert!(
            error.to_string().contains("unknown field `media`"),
            "{error}"
        );
    }

    #[test]
    fn a_title_and_a_colour_are_written_as_their_kinds() {
        let title = Source::Title {
            text: "标题".into(),
            style: TitleStyle {
                font: String::new(),
                size: 96.0.into(),
                color: Rgba([255, 255, 255, 255]),
                x: 0.5.into(),
                y: 0.5.into(),
                align: TextAlign::Center,
                stroke: None,
                shadow: None,
                background: None,
                spans: Vec::new(),
            },
        };
        let written = serde_json::to_value(&title).unwrap();
        assert_eq!(
            written,
            serde_json::json!({
                "kind": "title", "text": "标题",
                "style": { "font": "", "size": 96, "color": "#ffffffff", "x": 0.5, "y": 0.5, "align": "center" },
            })
        );
        assert_eq!(serde_json::from_value::<Source>(written).unwrap(), title);
        let colour = serde_json::json!({ "kind": "color", "color": "#0A0b0C80" });
        let read: Source = serde_json::from_value(colour).unwrap();
        assert_eq!(
            read,
            Source::Color {
                color: Rgba([10, 11, 12, 128])
            }
        );
        assert_eq!(
            serde_json::to_value(&read).unwrap()["color"],
            serde_json::json!("#0a0b0c80")
        );
        for wrong in ["#fff", "0a0b0c80", "#0a0b0c8g", "#0a0b0c80ff"] {
            let value = serde_json::json!({ "kind": "color", "color": wrong });
            let error = serde_json::from_value::<Source>(value).unwrap_err();
            assert!(error.to_string().contains("#rrggbbaa"), "{error}");
        }
    }

    #[test]
    fn a_speed_with_a_zero_in_it_is_refused() {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["timelines"][0]["tracks"][0]["clips"][0]["speed"]["den"] = 0.into();
        let error = Project::from_value(value).unwrap_err();
        assert!(
            error.to_string().contains("a speed has a `den` of 0"),
            "{error}"
        );
    }

    #[test]
    fn the_speed_points_of_a_clip_are_written_where_it_has_them_and_read_back() {
        use crate::retime::{SignedSpeed, SpeedPoint};
        let point = |frame, num, den| SpeedPoint {
            frame,
            speed: SignedSpeed { num, den },
        };
        // c1 plays 40 frames, holds a picture for 20, and goes back at half the speed.
        let mapping = Retime {
            points: vec![point(0, 1, 1), point(40, 0, 1), point(60, -1, 2)],
        };
        let mut project = Project::sample();
        project.timelines[0].tracks[0].clips[0].set_mapping(Some(mapping.clone()));
        let value = serde_json::to_value(&project).unwrap();
        let tracks = &value["timelines"][0]["tracks"];
        assert_eq!(
            tracks[0]["clips"][0]["retime"],
            serde_json::json!({
                "points": [
                    { "frame": 0, "speed": { "num": 1, "den": 1 } },
                    { "frame": 40, "speed": { "num": 0, "den": 1 } },
                    { "frame": 60, "speed": { "num": -1, "den": 2 } },
                ],
            })
        );
        assert_eq!(
            tracks[0]["clips"][0]["speed"],
            serde_json::json!({ "num": 1, "den": 1 })
        );
        // A clip of one speed is written without them, as it was before there were any.
        assert!(tracks[1]["clips"][0].get("retime").is_none());
        let read = Project::from_value(value.clone()).unwrap();
        assert_eq!(read, project);
        assert_eq!(read.timelines[0].tracks[0].clips[0].retime, Some(mapping));
        let text = serde_json::to_string_pretty(&project).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&text).unwrap(), project);
        // Written as null, they are none.
        let mut value = value;
        value["timelines"][0]["tracks"][0]["clips"][0]["retime"] = serde_json::Value::Null;
        assert_eq!(Project::from_value(value).unwrap(), Project::sample());
    }

    #[test]
    fn a_mapping_of_one_speed_is_kept_as_the_speed_of_the_clip() {
        let mut clip = Project::sample().timelines[0].tracks[0].clips[0].clone();
        assert_eq!(clip.mapping(), Retime::default());
        let fast = Speed { num: 5, den: 2 };
        clip.set_mapping(Some(Retime::constant(fast, true)));
        assert_eq!(
            (clip.speed, clip.reverse, &clip.retime),
            (fast, true, &None)
        );
        assert_eq!(clip.mapping(), Retime::constant(fast, true));
        // Speed points say how the clip plays, and its speed is that of its source beside them.
        let still = Retime::still();
        clip.set_mapping(Some(still.clone()));
        assert_eq!((clip.speed, clip.reverse), (Speed::ONE, false));
        assert_eq!(clip.retime, Some(still.clone()));
        assert_eq!(clip.mapping(), still);
        clip.set_mapping(None);
        assert_eq!(
            (clip.speed, clip.reverse, &clip.retime),
            (Speed::ONE, false, &None)
        );
    }

    #[test]
    fn the_retime_process_of_a_clip_is_written_where_it_mixes_two_pictures_and_read_back() {
        let plain = Project::sample();
        let before = serde_json::to_string_pretty(&plain).unwrap();
        let mut project = plain.clone();
        project.timelines[0].tracks[0].clips[0].retime_process = RetimeProcess::FrameBlend;
        let value = serde_json::to_value(&project).unwrap();
        let tracks = &value["timelines"][0]["tracks"];
        assert_eq!(tracks[0]["clips"][0]["retime_process"], "frame_blend");
        // A clip that shows one picture is written without it, as it was before there was any.
        assert!(tracks[1]["clips"][0].get("retime_process").is_none());
        let read = Project::from_value(value.clone()).unwrap();
        assert_eq!(read, project);
        let text = serde_json::to_string_pretty(&project).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&text).unwrap(), project);
        // Written as the one picture, it is read as left out, and is then written without it:
        // a project that never had it is written to the byte as it was.
        let mut value = value;
        value["timelines"][0]["tracks"][0]["clips"][0]["retime_process"] = "nearest".into();
        let read = Project::from_value(value.clone()).unwrap();
        assert_eq!(read, plain);
        assert_eq!(serde_json::to_string_pretty(&read).unwrap(), before);
        assert!(!before.contains("retime_process"));
        // Optical Flow is written and read by its name, as Frame Blend is.
        let mut flowing = plain.clone();
        flowing.timelines[0].tracks[0].clips[0].retime_process = RetimeProcess::OpticalFlow;
        let written = serde_json::to_value(&flowing).unwrap();
        let clip = &written["timelines"][0]["tracks"][0]["clips"][0];
        assert_eq!(clip["retime_process"], "optical_flow");
        assert_eq!(Project::from_value(written).unwrap(), flowing);
        // Any other word is refused: Speed Warp, which is a way of estimating motion in the
        // manual and not a process of its own, among them.
        value["timelines"][0]["tracks"][0]["clips"][0]["retime_process"] = "speed_warp".into();
        assert!(Project::from_value(value).is_err());
    }
}
