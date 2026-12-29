//! The operations on a project, each of which gives back the operation that takes it back.
//!
//! An operation is applied whole or not at all: one that is refused leaves the project exactly as
//! it was, `next_id` too. One that is applied gives back its inverse, which carries every id that
//! the engine gave and the place that each thing was taken from, so that applying the inverse of
//! the inverse makes the same things again, with the same ids, in the same places.
//! [`apply_done`] gives back that inverse of the inverse too, as the operation as it was done.
//!
//! An operation is written in JSON as an object that names it in `op`, such as
//! `{"op": "remove_clip", "timeline": "t1", "id": "c1"}`, and is read and written so by the
//! engine and by its clients in Python and JavaScript. A field that is not known is refused, and
//! an `index` that is left out is read as none.
//!
//! # Ids
//!
//! A thing that is added with an empty id is given one by the engine.
//!
//! - A bin, media, a timeline, a clip, a transition, a subtitle, a photo and an album are given
//!   a letter for their kind (`b`, `m`, `t`, `c`, `x`, `q`, `p` or `l`) and the number in
//!   `next_id`, which then goes up by one. A number whose id is held already by a thing of the same kind is passed over, as it may
//!   be in a project that was written elsewhere. A clip that is added with an empty `link` is put
//!   in a new group of linked clips, whose id is made so with `g`. A marker is given `r` and
//!   the number so too, and is told apart among the markers of its timeline or of its clip
//!   only (see [`crate::marker`]); and so is a layer of a photo, given `y`, among the layers of
//!   its version (see [`crate::layers`]). A smart bin is given `f` and the number, among the
//!   smart bins of the project (see [`crate::smart_bin`]).
//! - A track is given `V` if it holds picture, `A` if it holds sound and `S` if it holds
//!   subtitles, and a number one above the highest number of the ids of that letter among the
//!   tracks of its timeline, whatever they hold: beside `V1` and `V3`, a new track of picture is
//!   `V4`, and in a timeline with no such id it is `V1`. The id of a track names its place among
//!   the tracks of its kind, as an editor shows it, and is not kept from reuse as the others are:
//!   tracks do not use `next_id`, so a track that is taken away and added again without an id may
//!   be given the id that it had, and so may a new track after `V2` is taken away.
//! - The tracks and the things on them inside a timeline or a track that is added are given
//!   theirs after it, in the order of their lists as they are given: the first track, then its
//!   clips (each clip, then its group and its markers), its transitions and its subtitles, then
//!   the next track; and the markers of a timeline after its tracks.
//!   The things of each track are then put in order.
//!
//! A thing that is added with an id keeps it, unless a thing of its kind holds it already: bins,
//! smart bins, media, timelines, photos and albums among those of the project, a track among those of its timeline, and a
//! clip, a transition or a subtitle among all those of the project. Then the operation is
//! refused. An id of the shape of those that the engine makes, one of the letters `b`, `m`, `t`,
//! `c`, `x`, `q`, `g`, `n`, `k`, `p`, `l`, `r`, `y` and `f` and a number below [`LARGEST`] written
//! without a leading 0, is refused
//! too if its number is `next_id` or above: the engine may make it later. One with a lower number
//! is kept if no thing of its kind holds it: the engine never makes that number again, so the id
//! is the thing's alone. It may be one that the engine made and the inverse of an operation
//! carries back, or one that a client chose itself. The group of a clip may be one that other
//! clips are in. An id that starts with `$` is refused, in an operation and in a project that is
//! read: such ids are the names that live for one transaction, which the engine puts real ids in
//! place of.
//!
//! `next_id` never goes back: not when an operation is refused, and not when one is taken back.
//! So an id that the engine makes is never made again, and is never given to another thing,
//! unless a client gives it to one itself.
//!
//! # What is checked
//!
//! A timeline has no 0 in its rate, a picture of an even number of pixels from 16 to 16384 each
//! way, and sound of 44100, 48000 or 96000 samples a second. The timecode that it starts at is
//! within the day at its rate, and drops frames only at a rate that does (see
//! [`crate::timecode`]). Its markers, and those of a clip, are as [`crate::marker`] has them:
//! each with an id of its own among them, no two at one place, a length of 0 or more, and a
//! name and a note no longer than they may be; those of a timeline are at no frame before its
//! first. The name of a clip's own, where it has one, has from 1 to
//! [`LONGEST_LABEL`] characters. A track of picture or of sound holds
//! clips and transitions and no language; a track of subtitles holds subtitles, and a language
//! that is empty or a short tag of BCP 47. A timeline shows one track of subtitles at a time, as
//! `DaVinci` does: at most one of its tracks of subtitles is enabled. So a track of
//! subtitles is not enabled, or added enabled, while another of its timeline is; a client that
//! shows another track disables the one shown first, in the same transaction.
//!
//! A clip lasts at least one frame, from a frame of the timeline no earlier than 0, and on its
//! track it covers no frame that another clip covers. It plays at a speed from 1/100 to 100. Its
//! transform is of finite numbers, with a scale above 0 and at most 16 and an opacity from 0 to
//! 1, each a number or keys of such numbers at frames in order ([`crate::grade::Param`]); its
//! crop is of shares from 0 to 1, each a number or keys too; its
//! gain is from -96 to 24 decibels and its pan from -1 to 1; and it fades in and out over
//! no more frames than it lasts. A clip of a title or a colour is on a track of picture, and its
//! title has at most 1000 characters, a size from 1 to 4096 and a finite place. A clip of media
//! names media that is in the project and has a stream for the kind of its track, which is not
//! one of subtitles. What it shows of its media lies inside the media: from where it begins in
//! it, for the ticks that its frames last at the rate of the timeline and its speed (see
//! [`crate::span`]), and no further than the duration of the media; and the place that its last
//! frame shows is before the end of the media, as is that of the last frame that a transition
//! shows of it beyond its end, so that a clip much slower than its media, whose frames last less
//! than a tick, never reads at the end. Where it begins counts ticks
//! of the scale of that duration, which is never 0. A clip moves only between tracks of the same
//! kind, within its timeline.
//!
//! A transition is between two clips of its track that meet, the one ending where the other
//! starts, and a cut has at most one. It lasts at least a frame, and is a crossfade on a track of
//! sound and one of the others on a track of picture. It covers no more of a clip than the clip
//! has beside the transition at its other end, and a clip does not fade at an end that a
//! transition is at: the transition does what a fade would. The frames that it shows of its clips beyond their
//! ends are in their media: of a transition of `length` frames whose middle is at the cut, the
//! left clip goes on for `ceil(length / 2)` frames after its end and the right one begins
//! `floor(length / 2)` frames before its start; one that starts or ends at the cut takes them all
//! from the left or the right clip. A title and a colour go on as long as they are wanted. A clip
//! that a transition is at is not moved, trimmed or taken away: the transition is taken away
//! first, so that taking the operation back never loses it.
//!
//! A clip whose speed changes on the way has speed points ([`crate::retime`]), set whole by
//! [`Op::SetRetime`]. Only a clip of media that lasts has them, not a title, a colour or a
//! still; they are those of a clip of its length, and never of one speed, which is kept as the
//! speed and the direction of the clip; and beside them its speed is 1/1, forward, and is not
//! set. What such a clip shows of its media is the places of their path, from the lowest,
//! where it begins in its media, to the highest, with the frames that a transition shows
//! beyond its ends.
//!
//! A clip has a Retime Process ([`crate::retime::RetimeProcess`]), set by [`Op::SetClip`]: what
//! it shows at a frame whose place in its source lies between two pictures of its media. Any
//! clip takes any of them, as any clip takes a speed: it is kept as it was set on a title, a
//! colour, a still and a clip of sound, where it says nothing, and nothing is refused.
//!
//! A clip of a track of picture may have a composition ([`crate::fusion`]), the graph of nodes
//! that makes its picture: set whole by [`Op::SetFusion`], and changed by the operations on its
//! nodes, its links and the keys of its settings, each as the operation of a grade that it is
//! like. A clip of sound has none. It has no more nodes than it may, each with an id of its
//! own that has no dot in it, and exactly one `media_out`; its links each come from a node that
//! has an output and go into an input that their node has, no two into one input, and make no
//! loop; and each setting of its nodes is within its bounds.
//!
//! A clip of a track of picture may have a stabilizer ([`crate::stabilize`]), set whole by
//! [`Op::SetStabilize`], its analysis with it, or its controls alone by
//! [`Op::SetStabilizeSettings`], its analysis kept. A clip of sound has none. Its Cropping
//! Ratio and its Smooth are from 0 to 1 and its Strength from −1 to 1; its analysis is of
//! frames of a size, at frames within [`LARGEST`] of 0, of motions of finite numbers.
//!
//! Moving a set of clips together with `shift_clips` keeps the transitions whose two ends
//! are in that set: their adjacency and media handles do not change.
//!
//! A subtitle lasts at least one frame, from a frame no earlier than 0, says something in at most
//! 1000 characters, and on its track covers no frame that another one covers.
//!
//! A bin is in a bin that is there, or at the root, and is never inside itself. Media is in a bin
//! that is there, or at the root. Media does not last less than no time, and its picture has no 0
//! in its rate. Its marks count ticks of the scale of its duration, are within it, and the mark in
//! is before the mark out. The timecode of its first frame, where its facts have one, is of
//! media with a picture that moves, within the day at the rate of that picture, and drops
//! frames only at a rate that does; the name of its reel has from 1 to
//! [`crate::project::LONGEST_REEL`] characters; the time reference of its sound, where its
//! facts have one, is of media of sound alone, counts samples at the rate of that sound, and
//! is a time of the day. The path of a proxy is absolute, on Windows or on Unix, and the media
//! it is set on is there. A thing is not put past the end of its list.
//!
//! The ticks that the frames of a clip last are rounded down, as [`Rate::ticks_of`] counts
//! them. So at a rate whose frames do not last a whole number of ticks, the last frame of a clip
//! that reaches the end of its media may end less than one tick past that end; whoever reads the
//! media for it stops at the end.
//!
//! A photo (see [`crate::photo`], and `ops/photo.rs` for its operations) is of media of the
//! project that is a still, which cannot be taken away while a photo is of it. It has one
//! version at least, of which the current one is one, a rating of 0 to 5 stars, and looks whose
//! names have at most [`LONGEST_LABEL`] characters, whose grades are checked as that of a clip
//! is and have no keys and no tracked window, and whose frames are those of its picture. An
//! album holds photos of the project, each once, and has a name of at most [`LONGEST_LABEL`]
//! characters. The live video of a photo or of a version is media of the project whose picture
//! moves, and the media that a version starts from is a still, whose picture its frame is of;
//! media that a photo uses in any of these ways is not taken away either. What is written of a
//! photo (its keywords, title, caption, and when and where it was taken) is within the bounds of
//! [`crate::photo`].
//!
//! A project that is read is checked as the operations check what they add, by
//! [`Project::validate`], so that the inverse of an operation on it is never refused.
//!
//! Every integer that an operation writes into a project is within [`LARGEST`] of 0, since
//! JavaScript reads the project too. Media that clips use cannot be taken away; a track or a
//! timeline can, with everything on it, and its inverse adds all of it back.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize, Serializer};

use crate::audio::{
    self, AudioFade, AudioParam, Bus, ChannelMap, ClipPitch, CrossfadeLevel, Equalizer, Insert,
    TrackGroup, Vca,
};
use crate::color_management::{Levels, LutPair};
use crate::footage::{footage, nested_place, nested_scale, Footage};
use crate::fusion::{
    Composition, LEAST_REGION_POINTS, LONGEST_FONT, MOST_CHARACTERS, MOST_NODES, MOST_POINTS,
    MOST_REGION_POINTS, MOST_TRACKERS,
};
use crate::grade::{
    Composite, Grade, Group, Key, Link, Node, Param, Port, Pos, Target, LONGEST_LABEL,
    LONGEST_PATH, MOST_INPUTS,
};
use crate::marker::{Marker, MarkerColor};
use crate::photo::{Album, Flag, Frame, Label, Location, Look, Photo, Taken};
use crate::project::{
    Alignment, AudioStream, Bin, Clip, Crop, Cue, Facts, Id, Media, Project, Proxy, Source,
    Timeline, Track, TrackKind, Transform, Transition, TransitionKind, LONGEST_REEL,
};
use crate::retime::{Retime, RetimeProcess};
use crate::shared::Shared;
use crate::span;
use crate::stabilize::{Controls, Stabilize};
use crate::time::{Rate, Speed, Time};
use crate::timecode::Timecode;

mod automation;
mod caching;
mod camera_raw;
mod clip_keys;
mod color;
mod fusion;
mod grade;
mod layers;
mod marking;
mod multicam;
mod photo;
mod retiming;
mod sound;
mod stabilizing;
mod video_ai;

pub(crate) use automation::owner_of;
pub use automation::LanesOf;
pub(crate) use grade::{grade_at, group_of_clip, keeps_node_id, reserve_node_ids};
pub(crate) use sound::inserts_of;
pub use sound::InsertsOf;

/// The largest integer that JavaScript holds exactly, 2^53 - 1. No integer that an operation
/// writes into a project is further than this from 0.
pub const LARGEST: i64 = (1 << 53) - 1;

/// [`LARGEST`] as a count.
const LARGEST_COUNT: u64 = LARGEST.unsigned_abs();

/// The letters of the ids that the engine makes with `next_id`.
const NUMBERED: [char; 14] = [
    'b', 'm', 't', 'c', 'x', 'q', 'g', 'n', 'k', 'p', 'l', 'r', 'y', 'f',
];

/// The most characters of the text of a title or a subtitle.
const LONGEST_TEXT: usize = 1000;

/// A change to a project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[allow(
    clippy::large_enum_variant,
    reason = "an operation is read, applied and let go, as a change is"
)]
pub enum Op {
    /// Add media to the project, at `index` in its list, or at the end if there is none.
    AddMedia {
        /// The media, with an empty id for the engine to give it one.
        media: Media,
        /// Where it goes in the list of media.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Relink an existing source to the same file after it was moved or renamed.
    RelinkMedia {
        /// The media already used by the project.
        id: Id,
        /// The inspected file. Only its path and identity replace the existing values.
        media: Media,
    },
    /// Replace the inspected contents of the same source, preserving its pool id.
    ReplaceMedia {
        /// The media that was refreshed.
        id: Id,
        /// The new facts and settings, or the previous item when undoing.
        media: Media,
    },
    /// Take media that no clip uses away from the project.
    RemoveMedia {
        /// The media.
        id: Id,
    },
    /// Add a timeline to the project, with its tracks and what is on them.
    AddTimeline {
        /// The timeline. It and the things in it may have empty ids.
        timeline: Timeline,
        /// Where it goes in the list of timelines.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Take a timeline away, with everything on it.
    RemoveTimeline {
        /// The timeline.
        id: Id,
    },
    /// Add a track to a timeline, with what is on it.
    AddTrack {
        /// The timeline.
        timeline: Id,
        /// The track. It and the things on it may have empty ids.
        track: Track,
        /// Where it goes in the list of tracks of the timeline.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Take a track away from a timeline, with what is on it.
    RemoveTrack {
        /// The timeline.
        timeline: Id,
        /// The track.
        id: Id,
    },
    /// Move an existing track to `index` in the final complete track list. IDs and references stay.
    MoveTrack {
        /// Timeline containing the track.
        timeline: Id,
        /// Existing track ID.
        id: Id,
        /// Zero-based position in the complete list after moving.
        index: usize,
    },
    /// Put a clip on a track, in the order of the starts of the clips there.
    InsertClip {
        /// The timeline.
        timeline: Id,
        /// The track.
        track: Id,
        /// The clip, with an empty id for the engine to give it one, and an empty `link` for the
        /// engine to put it in a new group.
        clip: Clip,
    },
    /// Take a clip away from a timeline.
    RemoveClip {
        /// The timeline.
        timeline: Id,
        /// The clip.
        id: Id,
    },
    /// Move a clip to another frame, on its track or on another track of the same kind.
    MoveClip {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        id: Id,
        /// The track that it goes to.
        track: Id,
        /// The frame that it starts at there.
        start: i64,
    },
    /// Move a set of clips together on their track. Transitions between them stay attached;
    /// a transition with only one end in the set must be removed first. An empty set, or a
    /// `by` of 0, is refused: it would make a step that changes nothing.
    ShiftClips {
        /// The timeline.
        timeline: Id,
        /// The track containing every clip in the set.
        track: Id,
        /// The clips. Repeating an id still moves that clip only once.
        clips: Vec<Id>,
        /// How many frames later to move them (negative for earlier).
        by: i64,
    },
    /// Move a set of subtitles together on their track of subtitles, as one operation however
    /// many there are. An empty set, or a `by` of 0, is refused.
    ShiftCues {
        /// The timeline.
        timeline: Id,
        /// The track of subtitles holding every subtitle in the set.
        track: Id,
        /// The subtitles. Repeating an id still moves that subtitle only once.
        cues: Vec<Id>,
        /// How many frames later to move them (negative for earlier).
        by: i64,
    },
    /// Set where a clip begins in its media, where it starts on its track, and how long it lasts.
    TrimClip {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        id: Id,
        /// Where it begins in its media, or none to leave it where it is. A clip of a title or
        /// a colour has none.
        #[serde(default)]
        source_in: Option<Time>,
        /// The frame that it starts at.
        start: i64,
        /// How many frames it lasts.
        length: i64,
    },
    /// Set the proxy of media, or take it away (`None`). The engine sets it once it has made
    /// one; a client may too.
    SetProxy {
        /// The media.
        media: Id,
        /// Its proxy, or none.
        proxy: Option<Proxy>,
    },
    /// Set the settings of a timeline that are given. At another rate its clips keep their
    /// frames, and show more or less of their media.
    SetTimeline {
        /// The timeline.
        id: Id,
        /// Its name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// The rate of its frames.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rate: Option<Rate>,
        /// The width of its picture.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        /// The height of its picture.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
        /// The samples a second of its sound.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sample_rate: Option<u32>,
        /// The timecode of its first frame (see [`crate::timecode`]). Its frames stay where
        /// they are, and are shown and exported from another timecode.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_timecode: Option<Timecode>,
        /// What makes it a multicam clip (see [`crate::multicam`]): its angles, named,
        /// ordered or taken out of the table, and its bin. Given only for a timeline that is
        /// one; it stays one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        multicam: Option<crate::multicam::Multicam>,
    },
    /// Set the settings of a track that are given.
    SetTrack {
        /// The timeline.
        timeline: Id,
        /// The track.
        id: Id,
        /// Its name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Its display colour; null restores the unspecified default.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        color: Option<Option<crate::project::Rgba>>,
        /// Whether it is seen or heard.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enabled: Option<bool>,
        /// Whether it is locked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locked: Option<bool>,
        /// The language of its subtitles.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
        /// Whether a track of sound is muted (p. 3885).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mute: Option<bool>,
        /// Whether a track of sound is soloed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        solo: Option<bool>,
        /// Whether a track of sound is heard while others are soloed (Solo Safe).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        solo_safe: Option<bool>,
    },
    /// Set the settings of a clip that are given.
    SetClip {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        id: Id,
        /// Whether it is seen or heard.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enabled: Option<bool>,
        /// How fast it plays.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speed: Option<Speed>,
        /// Whether it plays backward.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reverse: Option<bool>,
        /// Its group: `null` to take it out of the one that it is in, and an empty id for the
        /// engine to put it in a new one.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        link: Option<Option<Id>>,
        /// Its transform, whole.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        transform: Option<Transform>,
        /// Its crop, whole.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        crop: Option<Crop>,
        /// Its composite mode: how its picture is laid over those below it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        composite: Option<Composite>,
        /// Its Retime Process: what it shows between two pictures of its media (pp. 1081–1082).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        retime_process: Option<RetimeProcess>,
        /// Its gain: one number, or keyframes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gain_db: Option<AudioParam>,
        /// Its pan: one number, or keyframes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pan: Option<AudioParam>,
        /// The frames that it fades in over.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fade_in: Option<i64>,
        /// The frames that it fades out over.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fade_out: Option<i64>,
        /// How its sound fades in, or `null` for over `fade_in` frames on a straight line.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        audio_fade_in: Option<Option<AudioFade>>,
        /// How its sound fades out, or `null` for over `fade_out` frames on a straight line.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        audio_fade_out: Option<Option<AudioFade>>,
        /// Its equalizer, whole (p. 3827).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        eq: Option<Equalizer>,
        /// Its effects, whole, in order (p. 986).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<Vec<Insert>>,
        /// Whether a change of its speed keeps its pitch (p. 3827).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pitch_correction: Option<bool>,
        /// Its pitch, apart from its speed (p. 3826).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pitch: Option<ClipPitch>,
        /// What each channel of its track plays, one for each, or `null` for its media's channels
        /// mixed as libav mixes them (pp. 3833–3836).
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        channels: Option<Option<Vec<ChannelMap>>>,
        /// Its source: a title for a clip of a title, a colour for a clip of a colour, and for
        /// a clip of a track of another timeline another track of that timeline, or another
        /// place in it. A clip of
        /// media is given other media by taking it away and putting a new one in its place.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<Source>,
        /// A name of its own, or `null` to take it away, for the name of its media.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        name: Option<Option<String>>,
    },
    /// Put a marker on a timeline, or on a clip of it, among its markers in the order of their
    /// places (see [`crate::marker`]).
    AddMarker {
        /// The timeline.
        timeline: Id,
        /// The clip that the marker is of, or none, for a marker of the timeline.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<Id>,
        /// The marker, with an empty id for the engine to give it one.
        marker: Marker,
    },
    /// Take a marker away from a timeline, or from a clip of it.
    RemoveMarker {
        /// The timeline.
        timeline: Id,
        /// The clip that the marker is of, or none, for a marker of the timeline.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<Id>,
        /// The marker.
        id: Id,
    },
    /// Set the settings of a marker that are given: another place moves it.
    SetMarker {
        /// The timeline.
        timeline: Id,
        /// The clip that the marker is of, or none, for a marker of the timeline.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<Id>,
        /// The marker.
        id: Id,
        /// Where it is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<i64>,
        /// How long it lasts: 0 for a point.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<i64>,
        /// Its colour.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<MarkerColor>,
        /// Its name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Its note.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// Set all the markers of a timeline, or of a clip of it, whole: none takes them all away.
    /// An edit that cuts a clip in two gives each half its markers so.
    SetMarkers {
        /// The timeline.
        timeline: Id,
        /// The clip that the markers are of, or none, for those of the timeline.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<Id>,
        /// The markers, each with an empty id for the engine to give it one, or with one of
        /// its own among them.
        markers: Vec<Marker>,
    },
    /// Add a bin, at `index` in the list of bins, or at the end if there is none.
    AddBin {
        /// The bin, with an empty id for the engine to give it one.
        bin: Bin,
        /// Where it goes in the list of bins.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Take away a bin that holds no bin and no media.
    RemoveBin {
        /// The bin.
        id: Id,
    },
    /// Set the settings of a bin that are given.
    SetBin {
        /// The bin.
        id: Id,
        /// Its name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// The bin that it is in, or `null` for the root.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        parent: Option<Option<Id>>,
    },
    /// Set the settings of media that are given.
    SetMedia {
        /// The media.
        id: Id,
        /// Refresh the still-image classification after inspecting an older import.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        still: Option<bool>,
        /// The width of its picture as it is stored, as its file is read again
        /// (`media.refresh`): of an image of HEIF read before, the width of all of its grid.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        /// The height of its picture as it is stored, as `width` is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
        /// How far its picture is turned clockwise to be shown upright: 0, 90, 180 or 270, as its
        /// file is read again.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rotation: Option<i16>,
        /// Whether its picture is mirrored left to right before it is turned, as its file is read
        /// again.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mirror: Option<bool>,
        /// Its name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// The bin that it is kept in, or `null` for the root.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        bin: Option<Option<Id>>,
        /// Its mark in, or `null` for none.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        mark_in: Option<Option<Time>>,
        /// Its mark out, or `null` for none.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        mark_out: Option<Option<Time>>,
    },
    /// Put a transition at the cut between two clips of a track, in the order of the cuts there.
    AddTransition {
        /// The timeline.
        timeline: Id,
        /// The track.
        track: Id,
        /// The transition, with an empty id for the engine to give it one.
        transition: Transition,
    },
    /// Take a transition away from a timeline.
    RemoveTransition {
        /// The timeline.
        timeline: Id,
        /// The transition.
        id: Id,
    },
    /// Set the settings of a transition that are given.
    SetTransition {
        /// The timeline of the transition.
        timeline: Id,
        /// The transition.
        id: Id,
        /// How the one clip gives way to the other.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<TransitionKind>,
        /// How many frames it lasts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<i64>,
        /// Where it lies about the cut.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<Alignment>,
        /// How the clip that starts at the cut rises across a crossfade: -3, 0 or 3 (p. 3831).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fade_in_level_db: Option<CrossfadeLevel>,
        /// How the clip that ends at the cut falls across a crossfade: -3, 0 or 3.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fade_out_level_db: Option<CrossfadeLevel>,
        /// The settings of a Smooth Cut (see [`crate::motion::SmoothCut`]), of a transition of
        /// that kind only, or `null` for none, which reads as the settings of a new one.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        smooth: Option<Option<crate::motion::SmoothCut>>,
    },
    /// Put a subtitle on a track of subtitles, in the order of the starts of those there, with its
    /// words, where it has some (see [`crate::captions::CueWord`]).
    AddCue {
        /// The timeline.
        timeline: Id,
        /// The track.
        track: Id,
        /// The subtitle, with an empty id for the engine to give it one.
        cue: Cue,
    },
    /// Take a subtitle away from a timeline.
    RemoveCue {
        /// The timeline.
        timeline: Id,
        /// The subtitle.
        id: Id,
    },
    /// Set the settings of a subtitle that are given. One whose start, length or text is given
    /// and not its words loses its words, so that no word is left outside it; its inverse gives
    /// them back.
    SetCue {
        /// The timeline of the subtitle.
        timeline: Id,
        /// The subtitle.
        id: Id,
        /// The frame that it is first shown at.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<i64>,
        /// How many frames it is shown for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<i64>,
        /// What it says.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// Its words, whole (see [`crate::captions::CueWord`]): which characters of its text each
        /// is, and when each is said.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        words: Option<Vec<crate::captions::CueWord>>,
    },
    /// Add a node to a grade, at `index` in its list of nodes or at the end, with links that
    /// each come from it or go into it. A link into an input that has one already takes its
    /// place, as dropping a connection on an input does in `DaVinci` (p. 3319).
    AddNode {
        /// The grade.
        grade: Target,
        /// The node, with an empty id for the engine to give it one.
        node: Node,
        /// Where it goes in the list of nodes.
        #[serde(default)]
        index: Option<usize>,
        /// Its links, which name it by its id as it is given here: by an empty id where it has
        /// none yet.
        #[serde(default)]
        links: Vec<Link>,
    },
    /// Take a node away from a grade, with its links. What came into it is linked to what it
    /// went into, as `DaVinci` links the nodes on either side of a deleted node (p. 3318); or,
    /// where `links` is given, those links are put into the inputs that it went into instead.
    RemoveNode {
        /// The grade.
        grade: Target,
        /// The node.
        id: Id,
        /// The links to put into the inputs that it went into, or none for the bridge of
        /// `DaVinci`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        links: Option<Vec<Link>>,
    },
    /// Link an output to an input of a grade, in place of the link that the input had.
    Connect {
        /// The grade.
        grade: Target,
        /// The link.
        link: Link,
    },
    /// Take away the link into an input of a grade.
    Disconnect {
        /// The grade.
        grade: Target,
        /// The node, or `output`, whose input it goes into.
        to: Id,
        /// What it carries.
        kind: Port,
        /// The input.
        input: u32,
    },
    /// Set the settings of a node of a grade that are given.
    SetNode {
        /// The grade.
        grade: Target,
        /// The node.
        id: Id,
        /// Its label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// Whether it does what it is set to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enabled: Option<bool>,
        /// Whether it is locked (Lock Node, p. 3382).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locked: Option<bool>,
        /// Where it lies in the node editor, or `null` for where the editor lays it out.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        pos: Option<Option<Pos>>,
        /// Its settings that change, as an object of the fields of its `params` that change:
        /// each object within it is put into the object of that name, and any other value takes
        /// the place of the one there, whole.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<serde_json::Value>,
    },
    /// Put a number, or keys, in place of the setting at `path` of a node of a grade: one of
    /// the settings that take keys ([`crate::catalog`]), named as the errors of a node name
    /// it, `primaries.lift.r` or `windows.0.transform.pan`. Its inverse puts back what the
    /// setting was. A node that is locked is not set.
    SetKeys {
        /// The grade.
        grade: Target,
        /// The node.
        id: Id,
        /// The path of the setting in the `params` of the node.
        path: String,
        /// What the setting becomes.
        param: Param,
    },
    /// Put `keys` in place of the `remove` keys of a setting of a node from its key `at` on,
    /// as [`Op::SpliceLane`] does with the points of a lane: a key is added, moved, changed or
    /// taken away without the others being sent. A setting that is a number has no keys, and
    /// becomes the keys that are put; a setting keeps one key at least. Its inverse puts back
    /// the keys that it took away in place of those that it put, or the number: and where it
    /// put the first keys of a number, it is given back as the [`Op::SetKeys`] of those keys.
    SpliceKeys {
        /// The grade.
        grade: Target,
        /// The node.
        id: Id,
        /// The path of the setting in the `params` of the node.
        path: String,
        /// The place of the first key that is put in place of, from 0.
        at: usize,
        /// How many keys are taken away.
        remove: usize,
        /// The keys that are put there.
        keys: Vec<Key>,
    },
    /// Put a number, or keys, in place of a setting of a clip that takes keys
    /// ([`crate::catalog::clip`]), named by its path: `transform.x`. Its inverse puts back
    /// what the setting was. The keys are at the frames that the keys of the clip's grade are
    /// at ([`crate::keyframes`]). The settings of the style of a title, `title.size`,
    /// `title.x` and `title.y`, are those of a clip that is a title: any other clip has no
    /// such setting (`missing`, `setting`); and those of its stroke, its shadow and its box,
    /// `title.stroke.width`, `title.shadow.x`, `title.background.padding` and the others,
    /// those of a title that has that part.
    SetClipKeys {
        /// The timeline.
        timeline: Id,
        /// The clip.
        id: Id,
        /// The path of the setting in the clip.
        path: String,
        /// What the setting becomes.
        param: Param,
    },
    /// Put `keys` in place of the `remove` keys of a setting of a clip from its key `at` on,
    /// as [`Op::SpliceKeys`] does with the keys of a setting of a node: a setting that is a
    /// number becomes the keys that are put, and a setting keeps one key at least
    /// (`out_of_range`, `keys`). Its inverse puts back the keys that it took away in place of
    /// those that it put, or the number: and where it put the first keys of a number, it is
    /// given back as the [`Op::SetClipKeys`] of those keys.
    SpliceClipKeys {
        /// The timeline.
        timeline: Id,
        /// The clip.
        id: Id,
        /// The path of the setting in the clip.
        path: String,
        /// The place of the first key that is put in place of, from 0.
        at: usize,
        /// How many keys are taken away.
        remove: usize,
        /// The keys that are put there.
        keys: Vec<Key>,
    },
    /// Set how a clip plays its source, whole: its speed points ([`crate::retime`]), or none
    /// for the speed of its source, forward; and with `length`, how many frames it then lasts,
    /// for a change that makes it longer or shorter. It is the same whatever went before it, so
    /// a drag may send it again and again. A mapping of one speed is kept as the speed and the
    /// direction of the clip, and one that changes on the way as its speed points, beside a
    /// speed of 1/1. Where the clip starts and where it begins in its media stay as they are:
    /// [`Op::TrimClip`] moves them.
    ///
    /// It is refused for a clip that is not of media that lasts, a title, a colour or a still
    /// (`out_of_range`, `retime_source`); where the speed
    /// points are not those of a clip of that length (`out_of_range`: `retime`, `speed` or
    /// `retime_unit`); where the clip would show what is not in its media (`out_of_source`);
    /// and where it would cover frames that another clip of its track covers (`overlap`):
    /// nothing is moved out of its way. Its inverse sets how the clip played before, and how
    /// long it lasted.
    SetRetime {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        id: Id,
        /// Its speed points, or `null`, which must be written, for the speed of its source.
        #[serde(deserialize_with = "nullable_required")]
        retime: Option<Retime>,
        /// How many frames it then lasts, where that changes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<i64>,
    },
    /// Put a composition in place of the one that a clip of a track of picture has
    /// ([`crate::fusion`]), whole; or give it one where it has none; or take the one that it
    /// has away, so that it shows its source as it did. Its inverse puts back what the clip
    /// had. A clip of sound takes none (`wrong_track`, `fusion`).
    SetFusion {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// What its composition becomes, its nodes with their ids; or `null`, which must be
        /// written, for none.
        #[serde(deserialize_with = "nullable_required")]
        value: Option<Composition>,
    },
    /// Add a node to the composition of a clip, at `index` in its list of nodes or at the end,
    /// with links that each come from it or go into it, as [`Op::AddNode`] adds one to a
    /// grade. A link into an input that has one already takes its place.
    AddFusionNode {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// The node, with an empty id for the engine to give it one.
        node: crate::fusion::Node,
        /// Where it goes in the list of nodes.
        #[serde(default)]
        index: Option<usize>,
        /// Its links, which name it by its id as it is given here: by an empty id where it has
        /// none yet.
        #[serde(default)]
        links: Vec<crate::fusion::Link>,
    },
    /// Take a node away from the composition of a clip, with its links. Nothing is linked in
    /// its place; or, where `links` is given, those links are put into the inputs that it
    /// went into, as the inverse of [`Op::AddFusionNode`] puts back the links that the node
    /// took the place of. Its inverse adds the node again with the links that it had.
    RemoveFusionNode {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// The node.
        id: Id,
        /// The links to put into the inputs that it went into, or none for none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        links: Option<Vec<crate::fusion::Link>>,
    },
    /// Link the output of a node to an input of another, in the composition of a clip, in
    /// place of the link that the input had.
    ConnectFusion {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// The link.
        link: crate::fusion::Link,
    },
    /// Take away the link into an input of a node of the composition of a clip.
    DisconnectFusion {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// The node whose input it goes into.
        to: Id,
        /// The input.
        input: crate::fusion::Input,
    },
    /// Set the settings of a node of the composition of a clip that are given.
    SetFusionNode {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// The node.
        id: Id,
        /// Its label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// Whether it is passed through.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pass_through: Option<bool>,
        /// Where it lies in the node editor, or `null` for where the editor lays it out.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        pos: Option<Option<Pos>>,
        /// Its settings that change, as an object of the fields of its `params` that change,
        /// put in as [`Op::SetNode`] puts those of a node of a grade.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<serde_json::Value>,
    },
    /// Put a number, or keys, in place of a setting of a node of the composition of a clip
    /// that takes keys ([`crate::catalog::fusion`]), named by the id of the node, a dot, and
    /// the path of the setting in the `params` of the node: `n4.center.x`, or `n7.points.2.x`
    /// for a number of the third point of a Polygon. Its inverse puts back what the setting
    /// was. The keys are at the frames that the other keys of the clip are at
    /// ([`crate::keyframes`]).
    SetFusionKeys {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// The node and the path of its setting.
        path: String,
        /// What the setting becomes.
        param: Param,
    },
    /// Put `keys` in place of the `remove` keys of a setting of a node of the composition of
    /// a clip from its key `at` on, as [`Op::SpliceKeys`] does with the keys of a setting of a
    /// node of a grade: a setting that is a number becomes the keys that are put, and a
    /// setting keeps one key at least. Its inverse puts back the keys that it took away in
    /// place of those that it put, or the number: and where it put the first keys of a number,
    /// it is given back as the [`Op::SetFusionKeys`] of those keys.
    SpliceFusionKeys {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// The node and the path of its setting.
        path: String,
        /// The place of the first key that is put in place of, from 0.
        at: usize,
        /// How many keys are taken away.
        remove: usize,
        /// The keys that are put there.
        keys: Vec<Key>,
    },
    /// Put a stabilizer in place of the one that a clip of a track of picture has
    /// ([`crate::stabilize`]), whole, its analysis with it; or give it one where it has none;
    /// or take the one that it has away, so that it shows its source as it is. Its inverse puts
    /// back what the clip had. A clip of sound takes none (`wrong_track`, `stabilize`); controls
    /// or an analysis out of their ranges are refused (`out_of_range`, with
    /// `stabilize.cropping_ratio`, `stabilize.smooth`, `stabilize.strength` or
    /// `stabilize.analysis`).
    SetStabilize {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// What its stabilizer becomes; or `null`, which must be written, for none.
        #[serde(deserialize_with = "nullable_required")]
        value: Option<Stabilize>,
    },
    /// Set the controls of the stabilizer of a clip of a track of picture that are given, and
    /// keep the others and its analysis as they are, so that a change of a control does not
    /// carry the whole analysis. A change of the Method keeps the analysis too, which is then
    /// one of another Method ([`Stabilize::needs_analysis`]). A clip that has no stabilizer is
    /// given the one that a clip has at first ([`Stabilize::default`]) with the controls given,
    /// and no analysis. Its inverse sets the controls given back to what they were, or, of a
    /// clip that had no stabilizer, takes it away ([`Op::SetStabilize`] of none). A clip of
    /// sound takes none (`wrong_track`, `stabilize`); controls out of their ranges are refused
    /// (`out_of_range`, with `stabilize.cropping_ratio`, `stabilize.smooth` or
    /// `stabilize.strength`).
    SetStabilizeSettings {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// The controls that change; those that are left out are kept.
        settings: Controls,
    },
    /// Put a grade in place of a grade, whole, as copying a grade does.
    SetGrade {
        /// The grade that is replaced.
        grade: Target,
        /// What it becomes. Its nodes have their ids.
        value: Grade,
    },
    /// Add a group of clips that are graded together, at `index` in the list of groups or at
    /// the end.
    AddGroup {
        /// The group, with an empty id for the engine to give it one.
        group: Group,
        /// Where it goes in the list of groups.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Take away a group that no clip is in.
    RemoveGroup {
        /// The group.
        id: Id,
    },
    /// Set the settings of a group that are given. Its grades are set with `set_grade` and the
    /// operations on nodes.
    SetGroup {
        /// The group.
        id: Id,
        /// Its name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Put a clip in a group, or take it out of the one that it is in.
    SetClipGroup {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// The group, or `null` for none.
        group: Option<Id>,
    },
    /// Set what a clip of a timeline sets of the developing of the camera raw that it shows
    /// (see [`crate::raw`]): its settings, whole, over those of its media and of the project.
    SetClipRaw {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// The settings, by the ids that their source gives them, or `null` for none of its
        /// own; settings of nothing are none.
        #[serde(deserialize_with = "crate::project::present")]
        raw: Option<crate::raw::CameraRaw>,
    },
    /// Set what media sets of the developing of its camera raw, for every clip of it that
    /// does not set the same itself: its settings, whole. Media that has a Super Scale of its
    /// own, as no camera raw has, is refused them (`out_of_range`, `super_scale`).
    SetMediaRaw {
        /// The media.
        id: Id,
        /// The settings, or `null` for none.
        #[serde(deserialize_with = "crate::project::present")]
        raw: Option<crate::raw::CameraRaw>,
    },
    /// Set what the project sets of the developing of every file that a source of camera raw
    /// reads, where neither a clip nor its media sets the same: its settings, whole.
    SetRawDefault {
        /// The id of the source (`blackmagic-raw`).
        source: String,
        /// The settings, or `null` for none.
        #[serde(deserialize_with = "crate::project::present")]
        raw: Option<crate::raw::CameraRaw>,
    },
    /// Set the marks of a clip of a timeline for the render cache (see
    /// [`crate::render_cache`]), whole: Render Cache Fusion Output and Render Cache Color
    /// Output. A mark that is left out is its default.
    SetClipCache {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// The marks.
        cache: crate::render_cache::ClipCache,
    },
    /// Set the settings of the render cache of the project, whole: its mode, its format and
    /// what User mode caches of itself. A setting that is left out is its default.
    SetCacheSettings {
        /// The settings.
        settings: crate::render_cache::CacheSettings,
    },
    /// Set the colour management of the project (see [`crate::color_management`]) by a patch:
    /// each object within it is put into the object of that name, and any other value takes the
    /// place of the one there, whole. Only settings that apply to the colour management that
    /// the project has, or to the one that the patch makes, may be in it.
    SetColorSettings {
        /// The settings that change, as an object of the fields of `color` that change.
        settings: serde_json::Value,
    },
    /// Replace a media-pool audio layout, without changing its existing timeline clips.
    SetMediaAudio {
        /// The media.
        id: Id,
        /// All configured source tracks, or null for the original automatic layout.
        #[serde(deserialize_with = "crate::project::present")]
        config: Option<Vec<crate::media_audio::MediaAudioTrack>>,
    },
    /// Set what a person writes of media (see [`crate::slate`]): its camera, angle,
    /// scene, shot and take, each that is given, to a text of 1 to
    /// [`crate::slate::LONGEST_FIELD`] characters or to `null` for none.
    SetMediaSlate {
        /// The media.
        id: Id,
        /// The camera that shot it.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        camera: Option<Option<String>>,
        /// The angle that it was shot from.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        angle: Option<Option<String>>,
        /// Its scene.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        scene: Option<Option<String>>,
        /// Its shot.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        shot: Option<Option<String>>,
        /// Its take.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        take: Option<Option<String>>,
    },
    /// Set the colour of media by hand: its input colour space, its data levels, the LUTs of
    /// the source clip and its Inverse DRT for SDR to HDR Conversion.
    SetMediaColor {
        /// The media.
        id: Id,
        /// A space of the catalogue, `bypass`, or `null` for the project's default.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        input: Option<Option<String>>,
        /// Its data levels.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        levels: Option<Levels>,
        /// The LUTs of the source clip, both: `{"1d": null, "3d": "Film/Look.cube"}`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lut: Option<LutPair>,
        /// Whether its Inverse DRT for SDR to HDR Conversion is on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        inverse_drt: Option<bool>,
    },
    /// Set what the facts of the sound of media say of its channels: the layout of the channels
    /// of its best stream of sound, and its streams of sound, each `None` for not read. The
    /// engine sets them, as a change that is no step of the history, once it has read them from
    /// the file of media whose project was written before they were (T3c); a client may too.
    /// Nothing checks them, as nothing does where a project is read: a channel of a clip that
    /// names a stream that the media has not plays silence.
    SetMediaStreams {
        /// The media, which has sound.
        id: Id,
        /// The name of the layout of the channels of its best stream of sound.
        #[serde(default)]
        layout: Option<String>,
        /// Its streams of sound.
        #[serde(default)]
        streams: Option<Vec<AudioStream>>,
    },
    /// Set what the facts of media say of where it lies on the clock or on its tape: the
    /// timecode of its first frame, the name of its reel and the time reference of its sound,
    /// each `None` where its file says none. The engine sets them as it reads the file of
    /// media again (`media.refresh`), of media that was probed before they were read; a
    /// client may too. All are set, whole: one that is left out is taken away.
    SetMediaTimecode {
        /// The media.
        id: Id,
        /// The timecode of its first frame, at the rate of its picture.
        #[serde(default)]
        timecode: Option<Timecode>,
        /// The name of its reel.
        #[serde(default)]
        reel: Option<String>,
        /// The time reference of its sound, of media of sound alone: samples after midnight
        /// at the rate of that sound (see [`Facts::time_reference`]). Written only where
        /// there is one, so that the operation of media without one is written as it was.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_reference: Option<Time>,
    },
    /// Set what a track of sound has of sound by a patch (see [`audio`]): its `format`,
    /// `channels`, `order`, `mute`, `solo`, `solo_safe`, `adc`, `automation_arm` and `strip`, of
    /// which any field may be patched. A format of a number of channels that is given without
    /// `channels` sets them too. Its lanes are not set so.
    SetTrackAudio {
        /// The timeline.
        timeline: Id,
        /// The track of sound.
        track: Id,
        /// The settings that change.
        patch: serde_json::Value,
    },
    /// Add a bus to a timeline, at `index` in its list of buses or at the end.
    AddBus {
        /// The timeline.
        timeline: Id,
        /// The bus, with an empty id for the engine to give it one.
        bus: Bus,
        /// Where it goes in the list of buses.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Take a bus that nothing names away from a timeline.
    RemoveBus {
        /// The timeline.
        timeline: Id,
        /// The bus.
        id: Id,
    },
    /// Set the settings of a bus by a patch: any of its fields but its id and lanes.
    SetBus {
        /// The timeline.
        timeline: Id,
        /// The bus.
        id: Id,
        /// The settings that change.
        patch: serde_json::Value,
    },
    /// Add a VCA to a timeline, at `index` in its list of VCAs or at the end.
    AddVca {
        /// The timeline.
        timeline: Id,
        /// The VCA, with an empty id for the engine to give it one.
        vca: Vca,
        /// Where it goes in the list of VCAs.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Take a VCA that no strip and no VCA is a member of away from a timeline.
    RemoveVca {
        /// The timeline.
        timeline: Id,
        /// The VCA.
        id: Id,
    },
    /// Set the settings of a VCA by a patch: any of its fields but its id and lanes.
    SetVca {
        /// The timeline.
        timeline: Id,
        /// The VCA.
        id: Id,
        /// The settings that change.
        patch: serde_json::Value,
    },
    /// Add a group of tracks to a timeline, at `index` in its list of groups or at the end.
    AddTrackGroup {
        /// The timeline.
        timeline: Id,
        /// The group, with an empty id for the engine to give it one.
        group: TrackGroup,
        /// Where it goes in the list of groups.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Take a group of tracks away from a timeline; its tracks stay as they are.
    RemoveTrackGroup {
        /// The timeline.
        timeline: Id,
        /// The group.
        id: Id,
    },
    /// Set the settings of a group of tracks by a patch: any of its fields but its id.
    SetTrackGroup {
        /// The timeline.
        timeline: Id,
        /// The group.
        id: Id,
        /// The settings that change.
        patch: serde_json::Value,
    },
    /// Add an insert to the strip of a track of sound or of a bus, or an effect to a clip, at
    /// `index` in the chain or at its end.
    AddInsert {
        /// The timeline.
        timeline: Id,
        /// The chain.
        of: InsertsOf,
        /// The insert; one of a strip with an empty id is given the next `fx<n>` of the strip.
        insert: Insert,
        /// Where it goes in the chain.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Put an insert in place of the one at `slot` of a chain, or take that one away (`null`);
    /// those after it move up.
    SetInsert {
        /// The timeline.
        timeline: Id,
        /// The chain.
        of: InsertsOf,
        /// The place in the chain, from 0.
        slot: usize,
        /// The insert, or `null` to take the one there away.
        #[serde(deserialize_with = "nullable_required")]
        insert: Option<Insert>,
    },
    /// Move the insert at `from` of a chain to `to`, those between moving up or down; its id,
    /// and so its lanes, go with it.
    MoveInsert {
        /// The timeline.
        timeline: Id,
        /// The chain.
        of: InsertsOf,
        /// Where it is.
        from: usize,
        /// Where it goes.
        to: usize,
    },
    /// Set the settings of the sound of a timeline (its `audio`) by a patch.
    SetTimelineAudio {
        /// The timeline.
        timeline: Id,
        /// The settings that change.
        patch: serde_json::Value,
    },
    /// Put a lane of automation in place of the one of the setting at `path` of a track of
    /// sound, a bus or a VCA, or add it where there is none, or take it away (`null`). Its inverse
    /// puts back the lane that was there, or takes it away.
    SetLane {
        /// The timeline.
        timeline: Id,
        /// The track of sound, bus or VCA.
        of: LanesOf,
        /// The path of the setting (see [`crate::audio::automation`]).
        path: String,
        /// The lane, or `null`, which must be written, to take it away.
        #[serde(deserialize_with = "nullable_required")]
        lane: Option<crate::audio::Lane>,
    },
    /// Put `points` in place of the `remove` points of a lane from its point `at` on. Its
    /// inverse puts back the points that it took away, in place of those that it put.
    SpliceLane {
        /// The timeline.
        timeline: Id,
        /// The track of sound, bus or VCA.
        of: LanesOf,
        /// The path of the setting of the lane.
        path: String,
        /// The place of the first point that is put in place of, from 0.
        at: usize,
        /// How many points are taken away.
        remove: usize,
        /// The points that are put there.
        points: Vec<crate::audio::LanePoint>,
    },
    /// Add photos to the project (see [`crate::photo`]), one after another in their order: each
    /// at its `index` in the list of photos, or at the end, and into the albums that it names,
    /// each at its `at`, or at the end. The place of each is that in the list as it is once those
    /// before it are in. A photo with an empty id is given one by the engine. Its inverse takes
    /// them away, the last first.
    AddPhotos {
        /// The photos, each with where it goes.
        photos: Vec<PhotoPlace>,
    },
    /// Take photos away from the project, one after another in their order, and out of every
    /// album that holds them. Its inverse adds them back, the last first, each at the place that
    /// it was taken from in the list of photos and in each album.
    RemovePhotos {
        /// The photos, each once.
        photos: Vec<Id>,
    },
    /// Set the rating, the flag, the label, the keywords, the title, the caption, when and where
    /// it was taken and the live video of photos, those that are given of each. Its inverse sets
    /// those back.
    SetPhotos {
        /// What changes of each photo, each once.
        photos: Vec<PhotoChange>,
    },
    /// Set the frame of the current version of a photo, whole. Its inverse sets it back.
    SetPhotoFrame {
        /// The photo.
        photo: Id,
        /// What its frame becomes.
        frame: Frame,
    },
    /// Set the lens corrections of the current version of a photo, whole, or take them away
    /// (`null`, which may be left out) ([`crate::lens`]). Its inverse sets them back.
    SetPhotoLens {
        /// The photo.
        photo: Id,
        /// What its lens corrections become.
        #[serde(default)]
        lens: Option<crate::lens::Lens>,
    },
    /// Add a version to a photo, at `index` in its versions or at the end: the look given, or a
    /// copy of its current one named after the count of its versions (`Version 2`). Its current
    /// version stays the current one. Its inverse takes it away.
    AddVersion {
        /// The photo.
        photo: Id,
        /// The look of the version, or none for a copy of the current one.
        #[serde(default)]
        look: Option<Look>,
        /// Where it goes in the versions.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Take a version of a photo away; not its current one, which another is chosen in place of
    /// first. Its inverse adds it back where it was.
    RemoveVersion {
        /// The photo.
        photo: Id,
        /// The place of the version, from 0.
        index: usize,
    },
    /// Set the settings of a version of a photo that are given.
    SetVersion {
        /// The photo.
        photo: Id,
        /// The place of the version, from 0.
        index: usize,
        /// Its name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// The still that it starts from, or `null` for the photo's own; its frame is to be one
        /// of that picture.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        media: Option<Option<Id>>,
        /// The live video that it plays, or `null` for the photo's.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        live_video: Option<Option<Id>>,
        /// The last preset of the Photo page applied to it, whole, or `null` for none
        /// ([`crate::photo_preset::AppliedPreset`]).
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        preset: Option<Option<crate::photo_preset::AppliedPreset>>,
    },
    /// Choose the current version of a photo: the one that it shows and that the Color page
    /// grades. Its inverse chooses the one before.
    ChooseVersion {
        /// The photo.
        photo: Id,
        /// The place of the version, from 0.
        index: usize,
    },
    /// Set how the current version of a photo develops the camera raw that it starts from
    /// (see [`crate::raw`]): its settings, whole, by the ids of the settings of that source. Its
    /// inverse sets back those that it had.
    SetPhotoRaw {
        /// The photo.
        photo: Id,
        /// The settings, or `null` for none, the file's own; settings of nothing are none.
        #[serde(deserialize_with = "crate::project::present")]
        raw: Option<crate::raw::CameraRaw>,
    },
    /// Add a layer to the stack of the current version of a photo (see [`crate::layers`]): at
    /// `index`, or where a layer of its kind goes ([`crate::layers::placement`]). The first layer
    /// of a version makes its stack of it and the grade layer. Its inverse takes it away.
    AddLayer {
        /// The photo.
        photo: Id,
        /// The layer, with an empty id for the engine to give it one; not the grade layer, and
        /// not locked.
        layer: crate::layers::Layer,
        /// Its place in the layers as they are once it is in.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Take a layer that is not the grade layer, nor locked, away from the stack of the current
    /// version of a photo: the stack is left empty where the grade layer is left alone and shown.
    /// Its inverse adds it back whole where it was.
    RemoveLayer {
        /// The photo.
        photo: Id,
        /// The layer.
        layer: Id,
    },
    /// Set what is given of a layer of the current version of a photo: of the grade layer only
    /// whether it is shown; of a locked one, its name, whether it is shown and whether it is
    /// locked, and the analysis of a beauty or reshape layer. Its inverse sets those back.
    SetLayer {
        /// The photo.
        photo: Id,
        /// The layer.
        layer: Id,
        /// Its name; empty for none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// How opaque it is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opacity: Option<f64>,
        /// How it is laid over what is below it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        blend: Option<Composite>,
        /// Whether it is drawn.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        visible: Option<bool>,
        /// Whether it is locked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locked: Option<bool>,
        /// Its mask, or `null` for none.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        mask: Option<Option<crate::layers::Mask>>,
        /// What it is, whole, of its kind. A beauty or reshape layer given with no analysis keeps
        /// its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        content: Option<crate::layers::LayerContent>,
    },
    /// Move a layer of the current version of a photo to `index` among the layers as they are
    /// without it. Its inverse moves it back.
    MoveLayer {
        /// The photo.
        photo: Id,
        /// The layer.
        layer: Id,
        /// Its place among the layers without it, from 0.
        index: usize,
    },
    /// Set what is selected of the picture of the current version of a photo, whole, or select
    /// nothing (`null`). Its inverse sets back what was selected.
    SetPhotoSelection {
        /// The photo.
        photo: Id,
        /// What is selected, or `null` for nothing. It must be written.
        #[serde(deserialize_with = "crate::project::present")]
        selection: Option<crate::layers::Selection>,
    },
    /// Set the effects of the current version of a photo, whole, or take them away (`null`)
    /// (see [`crate::photo_effects`]); effects of no group are none. Its inverse sets back those
    /// that it had.
    SetPhotoEffects {
        /// The photo.
        photo: Id,
        /// The effects, or `null` for none. It must be written.
        #[serde(deserialize_with = "crate::project::present")]
        effects: Option<crate::photo_effects::Effects>,
    },
    /// Add an album inside its `parent` (at the top level where it has none), at `index` among
    /// the albums beside it there, or after them; with the albums inside it, `descendants`,
    /// where they are given, as the inverse of [`Op::RemoveAlbum`] puts them back. Its photos
    /// are photos of the project, each once.
    AddAlbum {
        /// The album, with an empty id for the engine to give it one.
        album: Album,
        /// Its place among the albums of its parent, from 0.
        #[serde(default)]
        index: Option<usize>,
        /// The albums inside it, each with its id and with its parent the album or one before
        /// it, in the order of their tree. It is written only where there are some.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        descendants: Vec<Album>,
    },
    /// Take an album away, with the albums inside it. Their photos stay in the project. Its
    /// inverse puts them all back where they were.
    RemoveAlbum {
        /// The album.
        id: Id,
    },
    /// Set the settings of an album that are given: its name, and its photos, whole, in order.
    SetAlbum {
        /// The album.
        id: Id,
        /// Its name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Its photos, each once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        photos: Option<Vec<Id>>,
    },
    /// Move an album, with the albums inside it, into another album or to the top level
    /// (`parent`), and to `index` among the albums beside it there once it is moved.
    MoveAlbum {
        /// The album.
        id: Id,
        /// The album that it goes into, or `null` for the top level; left out, it stays in the
        /// one that it is in.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        parent: Option<Option<Id>>,
        /// Its place among the albums beside it once it is moved, from 0.
        index: usize,
    },
    /// Put photos into an album, in their order, from `at` in its list or at its end. Done as
    /// the [`Op::SetAlbum`] of the photos that the album then holds, and taken back by the one
    /// of those that it held.
    PutPhotos {
        /// The album.
        album: Id,
        /// The photos, none in the album already, each once.
        photos: Vec<Id>,
        /// Where the first goes in the list of the album.
        #[serde(default)]
        at: Option<usize>,
    },
    /// Take photos out of an album; they stay in the project. Done and taken back as
    /// [`Op::PutPhotos`] is.
    TakePhotos {
        /// The album.
        album: Id,
        /// The photos, each in the album, each once.
        photos: Vec<Id>,
    },
    /// Move photos of an album, in their order, to `at` in its list as it is without them. Done
    /// and taken back as [`Op::PutPhotos`] is.
    MovePhotos {
        /// The album.
        album: Id,
        /// The photos, each in the album, each once.
        photos: Vec<Id>,
        /// Where the first goes in the list of the album without them.
        at: usize,
    },
    /// Set what media holds of the AI features (see [`crate::ai::MediaAi`]), each part that is
    /// given: its transcript, the people seen in it, the class of its sound, its beats, its Super
    /// Scale and the file that Super Scale made of it. What it then holds is checked as media of
    /// a project is: the people that it names are named people of the project, each once, and a
    /// still, sound alone or camera raw has no Super Scale. The engine sets the scaled file as a
    /// change of its own, as it sets a proxy, and checks where that file lies. Its inverse sets
    /// those that are given back.
    SetMediaAi {
        /// The media.
        id: Id,
        /// Its transcript, or `null` for none.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        transcript: Option<Option<crate::transcript::TranscriptRef>>,
        /// The people of the project seen in it, whole: named ones, in the order of the people of
        /// the project, each once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        people: Option<Vec<Id>>,
        /// The class of its sound, or `null` for none.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        sound: Option<Option<crate::sound_class::SoundClass>>,
        /// Its beats, or `null` for none.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        beats: Option<Option<crate::beats::BeatsRef>>,
        /// Its own Super Scale, or `null` for that of the output of the project.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        super_scale: Option<Option<crate::super_scale::SuperScale>>,
        /// The file that Super Scale made of it, or `null` for none.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        scaled: Option<Option<crate::super_scale::Scaled>>,
    },
    /// Set what a clip sets of the AI features (see [`crate::ai::ClipAi`]), each part that is
    /// given: the motion estimation of a clip of a track of picture, and the sound by models of
    /// any clip. A clip of sound has no motion estimation (`out_of_range`, `motion`). Its inverse
    /// sets those that are given back.
    SetClipAi {
        /// The timeline of the clip.
        timeline: Id,
        /// The clip.
        clip: Id,
        /// Its motion estimation and range, or `null` for those of the project.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        motion: Option<Option<crate::motion::Motion>>,
        /// Its sound by models, or `null` for none of its own.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        sound: Option<Option<crate::audio::sound_ai::SoundAi>>,
    },
    /// Set what the project holds of the AI features (see [`crate::ai::ProjectAi`]), each part
    /// that is given: its speakers and its people, each whole; the digests of its voice prints
    /// and of its face library; its settings of subtitles and transcription, Speaker Detection,
    /// its automatic smart bins, its frame interpolation and the Super Scale of its output. A
    /// person that media names is neither taken away nor left unnamed (`in_use`). Its inverse
    /// sets those that are given back.
    SetProjectAi {
        /// The speakers, whole, in the order found.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speakers: Option<Vec<crate::transcript::Speaker>>,
        /// The digest of the voice prints of the speakers, or `null` for none.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        voices: Option<Option<String>>,
        /// The people, whole, named or not, in the order found.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        people: Option<Vec<crate::people::Person>>,
        /// The digest of the face library, or `null` for none.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        faces: Option<Option<String>>,
        /// The settings of subtitles and transcription, whole.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subtitles: Option<crate::captions::SubtitleSettings>,
        /// Whether the transcripts made from now on give their words speakers.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speaker_detection: Option<bool>,
        /// Which collections are made by themselves.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auto_bins: Option<crate::smart_bin::AutoBins>,
        /// The motion estimation and range of the clips that set none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame_interpolation: Option<crate::motion::FrameInterpolation>,
        /// The Super Scale of the output, of every media that has none of its own, or `null` for
        /// none.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        output_super_scale: Option<Option<crate::super_scale::OutputSuperScale>>,
    },
    /// Name a speaker of the project: an empty name for none, which shows it by its place. Its
    /// inverse gives it its old name back.
    SetSpeaker {
        /// The speaker.
        id: Id,
        /// Its name.
        name: String,
    },
    /// Set the name or the role of a person of the project, each that is given: an empty name for
    /// none, which a person that media names is not given (`in_use`). Its inverse sets those back.
    SetPerson {
        /// The person.
        id: Id,
        /// Its name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Its role.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<String>,
    },
    /// Add a smart bin to the project (see [`crate::smart_bin`]), at `index` among its smart bins
    /// or after them. Its inverse takes it away.
    AddSmartBin {
        /// The smart bin, with an empty id for the engine to give it one.
        bin: crate::smart_bin::SmartBin,
        /// Where it goes among the smart bins.
        #[serde(default)]
        index: Option<usize>,
    },
    /// Take a smart bin away. Its inverse adds it back whole where it was.
    RemoveSmartBin {
        /// The smart bin.
        id: Id,
    },
    /// Set what is given of a smart bin: its name, whether every one of its rules must hold or
    /// any, and its rules, whole. Its inverse sets those back.
    SetSmartBin {
        /// The smart bin.
        id: Id,
        /// Its name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Whether every rule must hold (Match All), or any (Match Any).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        all: Option<bool>,
        /// Its rules, whole.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rules: Option<Vec<crate::smart_bin::Rule>>,
    },
    /// Set the caption style of a track of subtitles (see [`crate::captions::CaptionStyle`]), or
    /// the Track Category of a track of sound (p. 3890), each that is given, or `null` to take it
    /// away. Either, given for a track of another kind, is refused (`out_of_range`, `track_ai`).
    /// Its inverse sets those that are given back.
    SetTrackAi {
        /// The timeline.
        timeline: Id,
        /// The track.
        track: Id,
        /// The style that its subtitles are drawn in, or `null` for plain subtitles.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        caption_style: Option<Option<crate::captions::CaptionStyle>>,
        /// What its sound is, for the AI Audio Assistant, or `null` for what its clips tell.
        #[serde(
            default,
            deserialize_with = "nullable",
            skip_serializing_if = "Option::is_none"
        )]
        category: Option<Option<crate::audio::sound_ai::TrackCategory>>,
    },
}

/// A photo that [`Op::AddPhotos`] adds, and where it goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhotoPlace {
    /// The photo, with an empty id for the engine to give it one.
    pub photo: Photo,
    /// Where it goes in the list of photos of the project, or none for the end.
    #[serde(default)]
    pub index: Option<usize>,
    /// The albums that it goes into, each once.
    #[serde(default)]
    pub albums: Vec<AlbumPlace>,
}

/// An album that a photo goes into, and where.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlbumPlace {
    /// The album.
    pub album: Id,
    /// Where the photo goes in its list, or none for the end.
    #[serde(default)]
    pub at: Option<usize>,
}

/// What [`Op::SetPhotos`] changes of a photo: each setting that is given.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhotoChange {
    /// The photo.
    pub id: Id,
    /// Its rating, from 0 to 5 stars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    /// Its flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<Flag>,
    /// Its colour label, or `null` for none.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[allow(clippy::option_option, reason = "left out and null are told apart")]
    pub label: Option<Option<Label>>,
    /// Its keywords, whole, in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keywords: Option<Vec<String>>,
    /// Its title; empty for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Its caption; empty for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// When it was taken, or `null` for what its file says.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[allow(clippy::option_option, reason = "left out and null are told apart")]
    pub time: Option<Option<Taken>>,
    /// Where it was taken, or `null` for what its file says.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[allow(clippy::option_option, reason = "left out and null are told apart")]
    pub place: Option<Option<Location>>,
    /// Its live video, or `null` for none.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[allow(clippy::option_option, reason = "left out and null are told apart")]
    pub live_video: Option<Option<Id>>,
}

impl PhotoChange {
    /// A change of the photo `id` that sets nothing, to be given the settings that change.
    #[must_use]
    pub fn of(id: impl Into<Id>) -> Self {
        Self {
            id: id.into(),
            rating: None,
            flag: None,
            label: None,
            keywords: None,
            title: None,
            caption: None,
            time: None,
            place: None,
            live_video: None,
        }
    }
}

/// Read a field that must be there and may be `null`.
fn nullable_required<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(deserializer)
}

/// Read a field of a change that may be `null`, to take a thing away, as well as left out, to
/// leave it as it is: one that is there is read as `Some`, and its value may be none.
#[allow(clippy::option_option, reason = "left out and null are told apart")]
fn nullable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Why an operation is refused.
///
/// It is written in JSON as an object that names the reason in `reason`, gives the message in
/// `message`, and has the fields of the reason beside them:
/// `{"reason": "overlap", "with": "c1", "message": "the clip covers frames that clip c1 covers"}`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OpError {
    /// A thing that the operation names is not there. `what` is `bin`, `media`, `timeline`,
    /// `track`, `clip`, `transition`, `cue`, `group`, `node`, `link`, `setting` for a path
    /// that is of no setting of the node that takes keys, `fusion` for the composition of a
    /// clip that has none, `photo`, `album`, `marker`, `layer` (of the current version of a
    /// photo), or of the AI features `speaker`, `person` (also one that media names and the
    /// project has not) or `smart_bin`.
    #[error("there is no {what} {id}")]
    Missing {
        /// The kind of the thing.
        what: &'static str,
        /// Its id.
        id: Id,
    },
    /// The id of a thing that is added is held by another thing of its kind.
    #[error("the id {id} is held by another {what}")]
    Taken {
        /// The kind of the thing.
        what: &'static str,
        /// The id.
        id: Id,
    },
    /// A thing is to be put at a place past the end of its list.
    #[error("there is no place {at} in a list of {len}")]
    OutOfList {
        /// The place.
        at: usize,
        /// How long the list is.
        len: usize,
    },
    /// A clip is cut from media without the stream that its track shows.
    #[error("media {media} has no {} stream, which a {} track needs", name_of(*.kind), name_of(*.kind))]
    NoStream {
        /// The media.
        media: Id,
        /// What the track holds.
        kind: TrackKind,
    },
    /// A clip is to move to a track of the other kind.
    #[error("track {track} holds {}, and a clip moves only between tracks of one kind", name_of(*.kind))]
    WrongKind {
        /// The track.
        track: Id,
        /// What it holds.
        kind: TrackKind,
    },
    /// A thing is to be on a track of a kind that does not hold it. `what` is `clip` (on a track
    /// of subtitles), `title` or `color` (on a track of sound), `cue` (on a track of picture or
    /// sound), `language` (of a track of picture or sound), `transition` (on a track of
    /// subtitles), the kind of a transition (`dissolve`, `dip_black` or `dip_white` on a
    /// track of sound, `crossfade` on one of picture), `fusion` (the composition of a clip, on
    /// a track of sound), or `stabilize` (the stabilizer of a clip, on a track of sound).
    #[error("a {what} cannot be on a {} track", name_of(*.kind))]
    WrongTrack {
        /// What is to be on it.
        what: &'static str,
        /// What the track holds.
        kind: TrackKind,
    },
    /// A clip lasts no frame, or shows what is not in its media. `why` is `length` if it lasts
    /// no frame, `before_start` if it begins before the start of the media, `past_end` if it
    /// goes on past the end of the media, and `handles` if a transition at it would show frames
    /// beyond the media. It is `marks` if a mark of the media is outside it, or the mark in is
    /// not before the mark out.
    #[error("{}", source_message(.media, .why))]
    OutOfSource {
        /// The media.
        media: Id,
        /// Which way the clip is out of it.
        why: &'static str,
    },
    /// A time counts ticks of a scale of 0, or not of the scale of its media.
    #[error("{}", scale_message(*.scale, *.media_scale))]
    Scale {
        /// The scale of the time.
        scale: u32,
        /// The scale of the duration of the media.
        media_scale: u32,
    },
    /// A clip covers a frame that another clip on its track covers.
    #[error("the clip covers frames that clip {with} covers")]
    Overlap {
        /// The other clip.
        with: Id,
    },
    /// A subtitle is shown on a frame that another subtitle on its track is shown on.
    #[error("the subtitle is shown on frames that subtitle {with} is shown on")]
    CueOverlap {
        /// The other subtitle.
        with: Id,
    },
    /// A track of subtitles is to be enabled, or added enabled, while another track of
    /// subtitles of its timeline is: a timeline shows one at a time. That one is to be disabled
    /// first.
    #[error("subtitle track {track} is shown, and a timeline shows one subtitle track at a time")]
    SubtitleShown {
        /// The track of subtitles that is shown.
        track: Id,
    },
    /// A clip starts before the first frame of its timeline.
    #[error("the clip starts at frame {start}, before the timeline does")]
    OutOfTimeline {
        /// The frame.
        start: i64,
    },
    /// A thing that another names is to be taken away: media that a clip or a photo uses
    /// (`what` is `media`, `by` the clip or the photo), a track of sound that a group of tracks, a sidechain or a
    /// Ducker names (`what` is `track`, `by` the group, track or bus that names it), a
    /// timeline or a track that a clip of another timeline is cut from (`what` is `timeline`
    /// or `track`, `by` the clip), or a
    /// Tracker of a composition that the centre of another node follows (`what` is `node`,
    /// `by` the node that follows it); or a person that media names is to be taken away from the
    /// people of the project, or left unnamed (`what` is `person`, `by` the media).
    #[error("{what} {id} is used by {by}")]
    InUse {
        /// The kind of the thing.
        what: &'static str,
        /// The thing.
        id: Id,
        /// What uses it.
        by: Id,
    },
    /// An integer to be written into the project is further than [`LARGEST`] from 0, and
    /// JavaScript would not read it exactly.
    #[error("the {what} is further than 2^53 - 1 from 0")]
    TooLarge {
        /// What the integer is.
        what: &'static str,
    },
    /// A setting is not one that it may be. `what` is `width`, `height`, `sample_rate`,
    /// `start`, `length`, `speed`, `transform`, `crop`, `gain_db`, `pan`, `fade`, `keys` (a setting of
    /// a clip left with no key), `text`, `size`,
    /// of the speed points of a clip ([`crate::retime`]): `retime` (they are not those of a
    /// clip of its length: none, more than 1024, the first not at frame 0, not in the order of
    /// their frames, or one at the end of the clip or after it), `retime_unit` (their speeds
    /// have no unit of 32 bits), `frame` (the clip has no such frame), `hold` (a freeze of less
    /// than a frame), `speed_point` (the speed point of the first segment, at frame 0, is not
    /// one to clear), `retime_constant` (they are of one speed, which a clip keeps as its
    /// speed), `retime_speed` (the clip has another speed than 1/1, or plays backward, beside
    /// them), `retime_source` (the clip is not of media that lasts: a title, a colour or a
    /// still) and `retimed` (a change that only a clip of one speed takes is made to a clip
    /// that has them: `set_retime` with no `retime` takes them away first);
    /// `position`, `language`, `still`, `digest` (of the identity of media: not 64 lowercase
    /// hexadecimal digits), `by` (a shift by 0), `clips` or `cues` (a shift of none); and of
    /// colour management, `custom_luminance`, `graphics_white`, `input_sat_rolloff`,
    /// `output_sat_rolloff`, `limit_gamut`, `input_lut`, `output_lut` or `viewer_lut`; and of
    /// the colour of media, `media_lut`. Of sound (schema 4): of a clip, `gain_db` and `pan`
    /// (also of their keys), `fade`, `eq`, `pitch`, `channels` (a level above 24; a channel that its
    /// media has not plays silence, and is not refused) and `sidechain` (an effect of a clip has
    /// none); of a transition, `level` (a level of a crossfade other than 0 dB on one that is
    /// not a crossfade); of a strip, `trim_db`, `track_fx` (of a bus), `fader_db`, `pan`, `send`,
    /// `outputs` (two to one bus), `inserts` (two of one id), `vcas` (one twice, or one and a VCA
    /// that it is a member of), `eq`, `dynamics`, `ducker`, the kind of an effect (`gain`, `limiter`,
    /// `soft_clipper`, `stereo_width`, `de_esser`, `de_hummer`, `noise_reduction`, `pitch`) and
    /// `lane`; of a timeline, `buses`, `vcas` (too many), `audio` (its settings of sound),
    /// `label` (the name of a bus); and of a group of tracks, `members` and `linked` (one twice).
    /// Of a composition ([`crate::fusion`]): `fusion_nodes` (more nodes than it may have),
    /// `fusion_id` (the id of a node with a dot in it), and a setting of a node by its kind
    /// and its path, such as `merge.blend`, `transform.center.x`, `background.color.a`,
    /// `ellipse.soft_edge`, `blur.size.x`, `mosaic.frequency` or `delta_keyer.gain`; of a
    /// Polygon, `polygon.points` (more points than it may have) and `polygon.points.x` or
    /// `polygon.points.y` (a number of one of its points); of a Delta Keyer,
    /// `delta_keyer.screen` (a screen colour with no channel above its other two) and
    /// `delta_keyer.low` (a lower threshold above the upper one); of a Tracker,
    /// `tracker.trackers` (more patterns than it may have), `tracker.trackers.name`,
    /// `tracker.trackers.pattern`, `tracker.trackers.search`, `tracker.trackers.offset` and
    /// `tracker.trackers.path` (a number, or a frame of the path, of one of its patterns),
    /// `tracker.pivot_tracker`, `tracker.pivot_point` and `tracker.reference`; of a Planar
    /// Tracker, `planar_tracker.region` (too few or too many places, or one out of its range),
    /// `planar_tracker.corners`, `planar_tracker.path` (a number that is not finite, or a frame
    /// beyond the largest) and `planar_tracker.reference`; and of a centre that follows a
    /// Tracker, `center.follow.tracker` (a pattern that no Tracker may have).
    /// Of the stabilizer of a clip ([`crate::stabilize`]): `stabilize.cropping_ratio`,
    /// `stabilize.smooth`, `stabilize.strength` and `stabilize.analysis`.
    /// Of photos ([`crate::photo`]): `photos` (a list that names none, or one twice),
    /// `photo_media` (media that is not a still), `versions` (a photo with none, or whose
    /// current one is not among them), `version` (the current version is to be taken away),
    /// `rating` (more than 5 stars), `photo_frame` (a frame that is not one of its picture),
    /// `photo_keys` (a setting of the grade of a photo with keys), `photo_tracking` (a window
    /// of the grade of a photo that is tracked), `album_photos` (a photo twice in an album, put
    /// into one that holds it, or taken out of or moved in one that does not),
    /// `album index` (an album moved past the end of the albums beside it, or to where it is),
    /// `album_cycle` (an album inside itself), `album_depth` (an album more than
    /// [`crate::photo::MOST_ALBUM_DEPTH`] levels down), `album_descendants` (the albums
    /// given inside an album that is added are not those of a tree under it), `live_video`
    /// (the live video of a photo or of a version that is not media whose picture moves),
    /// `keywords`, `title`, `caption`, `photo_time` and `photo_place` (what is written of a
    /// photo out of its bounds). Of the layers of a photo ([`crate::layers`]): `hash` (a hash of
    /// a side file that is not 64 lowercase hexadecimal digits), `layers` (more than
    /// [`crate::layers::MOST_LAYERS`] beside the grade layer), `layer_kind` (no grade layer or
    /// two, one that is not as the grade layer is, a layer that is not it named `grade`, the
    /// grade layer added, taken away or set but for whether it is shown, or a content of another
    /// kind), `layer_opacity`, `layer_transform`, `layer_above_grade` (a layer that is not of
    /// pixels above the grade layer), `layer_unique` (a second beauty or reshape layer),
    /// `layer_locked` (a locked layer changed, taken away or added, or the grade of a locked
    /// adjustment layer changed), `layer_grade` (the grade of a layer that is not an adjustment
    /// layer), `layer_media` (a version with layers or a selection set to start from another
    /// still), `smooth`, `beauty`, `reshape` (their settings out of their bounds) and `effects`.
    /// Of the AI features of video (see [`crate::ai`]): of media, `transcript`, `people` (a
    /// person twice, or one not named), `sound_class`, `beats`, `super_scale` (also of a still,
    /// of sound alone or of camera raw, and of settings of camera raw for media that has one of
    /// its own) and `scaled` (a scaled file that is not where the engine keeps them); of a clip,
    /// `motion` (a motion estimation of a clip of sound, or Motion Effects out of their bounds)
    /// and `sound_ai`; of the project, `speaker`, `person`, `voices`,
    /// `faces`, `smart_bin`, `subtitle_settings` and `super_scale` (of its output); of a
    /// subtitle, `words` (not within its text and its length, in order and apart); of a track,
    /// `track_ai` (a caption style of a track that is not of subtitles, or a Track Category of
    /// one that is not of sound) and `caption_style`; of a transition,
    /// `smooth` (the settings of a Smooth Cut on another kind); of a node of a grade,
    /// `magic_mask`, `depth_map`, `relight`, `object_removal` and `face_refinement`, and
    /// `clip_only` (Motion Effects, a Magic Mask or an effect in the grade of a timeline or of a
    /// group, which are of the picture of a clip) and `photo` (any of them in the grade of a
    /// photo or of an adjustment layer of one).
    #[error("{}", range_message(.what))]
    OutOfRange {
        /// The setting.
        what: &'static str,
    },
    /// A rate of frames has a 0 in it.
    #[error("a rate of frames has a 0 in it")]
    ZeroRate,
    /// Media lasts less than no time.
    #[error("the media lasts {ticks} ticks, less than no time")]
    NegativeDuration {
        /// How many ticks it lasts.
        ticks: i64,
    },
    /// An id that a thing is given is of the shape of the ids that the engine makes, with a
    /// number that the engine has not made yet: the engine may make it later.
    #[error("the id {id} is of the shape of the ids that the engine makes, with a number that it has not made yet")]
    Reserved {
        /// The id.
        id: Id,
    },
    /// The engine has made every id that it can, since `next_id` cannot go past [`LARGEST`].
    #[error("the engine has made all the ids it can")]
    IdsExhausted,
    /// An id that a thing is given starts with `$`. Only the names that live for one transaction
    /// start so (see the engine's protocol): no thing keeps one, since no later transaction
    /// could name it.
    #[error("the id {id} starts with $, as only a name of a transaction does")]
    Dollar {
        /// The id.
        id: Id,
    },
    /// A thing of a project that is read has an empty id. A thing that an operation adds with an
    /// empty id is given one, so an operation never gives this.
    #[error("the thing has no id")]
    NoId,
    /// The path of a proxy is not absolute (`C:\…`, `\\server\…` or `/…`), or holds a NUL.
    #[error("the path {path} of a proxy is not absolute")]
    NotAbsolute {
        /// The path.
        path: String,
    },
    /// The path of a proxy is not one where the engine keeps proxies: a file
    /// `<id>-<12 hex digits>.mov` in the directory of the proxies of the project. Only the engine
    /// gives this, which alone knows that directory; the operations do not.
    #[error("the path {path} is not that of a proxy of the project")]
    NotAProxyPath {
        /// The path.
        path: String,
    },
    /// A clip that a transition is at is to be moved, trimmed or taken away. The transition is
    /// to be taken away first.
    #[error("transition {transition} is at the clip, and has to be taken away first")]
    HasTransition {
        /// The transition.
        transition: Id,
    },
    /// The clips of a transition do not meet: the left one does not end where the right one
    /// starts.
    #[error("clip {left} does not end where clip {right} starts")]
    NotAdjacent {
        /// The clip that is to end at the cut.
        left: Id,
        /// The clip that is to start at the cut.
        right: Id,
    },
    /// The cut that a transition is at has another one.
    #[error("the cut has transition {with} already")]
    CutTaken {
        /// The other transition.
        with: Id,
    },
    /// A transition covers more of a clip than the clip has beside the transition at its other
    /// end.
    #[error("transition {transition} covers more of clip {clip} than there is room for")]
    TooLong {
        /// The transition.
        transition: Id,
        /// The clip.
        clip: Id,
    },
    /// The source of a clip is to be set to one of another kind, or to other media, or where a
    /// clip of a title or a colour begins in its media is to be set. A clip of media is given
    /// other media by taking it away and putting a new one in its place.
    #[error("the source of clip {clip} cannot be changed so")]
    Source {
        /// The clip.
        clip: Id,
    },
    /// A bin is to be put inside itself, or inside a bin that is inside it.
    #[error("bin {bin} would be inside itself")]
    Cycle {
        /// The bin.
        bin: Id,
    },
    /// A clip is cut from a track of another timeline ([`Source::Nested`]) that shows the
    /// timeline of the clip: that timeline itself, or one that is cut from it in turn.
    #[error("clip {clip} would show timeline {timeline} inside itself")]
    Nested {
        /// The clip.
        clip: Id,
        /// The timeline that it is in.
        timeline: Id,
    },
    /// A clip is cut from a track of another timeline more than one level deep (see
    /// [`crate::multicam`]): that timeline is not a multicam clip, or the clip is on a track of
    /// one, whose tracks hold no clip of another timeline.
    #[error("clip {clip} would nest more than one level: timeline {timeline} is not a multicam clip, or is one that it would be in")]
    OneLevel {
        /// The clip.
        clip: Id,
        /// The timeline that is not a multicam clip, or the multicam clip that it would be in.
        timeline: Id,
    },
    /// A clip fades at an end that a transition is at: in at its start, or out at its end. The
    /// transition mixes the clips there, and a fade beside it would be seen as a dip.
    #[error("clip {clip} fades {edge} at a cut that a transition is at")]
    FadeAtTransition {
        /// The clip.
        clip: Id,
        /// Its end: `in` or `out`.
        edge: &'static str,
    },
    /// A bin that holds a bin or media is to be taken away.
    #[error("bin {bin} holds {holds}")]
    NotEmpty {
        /// The bin.
        bin: Id,
        /// A bin or media that it holds.
        holds: Id,
    },
    /// A link comes from an output, or goes into an input, that a node or an end of a grade
    /// does not have: `input` is none for an output.
    #[error("{node} has no {} {}", .kind.name(), port_name(*.input))]
    NoPort {
        /// The node, `source` or `output`.
        node: Id,
        /// What the link carries.
        kind: Port,
        /// The input, or none for the output.
        input: Option<u32>,
    },
    /// Two links of a grade go into one input.
    #[error("two links go into {} input {input} of {node}", .kind.name())]
    InputTaken {
        /// The node or `output`.
        node: Id,
        /// What the links carry.
        kind: Port,
        /// The input.
        input: u32,
    },
    /// The links of a grade would go round in a loop.
    #[error("the links would go round in a loop through node {node}")]
    Loop {
        /// A node on the loop.
        node: Id,
    },
    /// A group that a clip is in is to be taken away. The clip is to be taken out of it first.
    #[error("clip {clip} is in group {group}")]
    Grouped {
        /// The group.
        group: Id,
        /// A clip in it.
        clip: Id,
    },
    /// A clip that is in no group is to have the grades of its group put into its own.
    #[error("clip {clip} is in no group")]
    Ungrouped {
        /// The clip.
        clip: Id,
    },
    /// The settings that a node is to be set to are not those of a node of its kind.
    #[error("the settings of node {node} cannot be set so: {why}")]
    Params {
        /// The node.
        node: Id,
        /// What is wrong with them.
        why: String,
    },
    /// The settings of a node that is locked (Lock Node, pp. 3297, 3382) are to be set: by
    /// `set_node` with `params`, and so by the edits that set them (`reset_node`, `paste_node`,
    /// `paste_value`, a mixer given an input). It is to be unlocked first, or in the same
    /// `set_node`.
    #[error("node {node} is locked")]
    NodeLocked {
        /// The node.
        node: Id,
    },
    /// A node is not of a kind that the change can be made to or about. `kind` is the kind
    /// that it is, or `source` or `output`. Of a composition ([`crate::fusion`]): the node
    /// that a centre is to follow is not a Tracker.
    #[error("node {node} is a {kind}, which this cannot be done to")]
    WrongNode {
        /// The node.
        node: Id,
        /// Its kind.
        kind: &'static str,
    },
    /// A setting of colour names a colour space that is not of the catalogue (or not Bypass,
    /// where it may be), or an output transform of ACES that its version does not have.
    /// `setting` is `input`, `timeline`, `output`, `idt` or `odt` of the project's colour
    /// management, or `input` of the colour of media.
    #[error("{name} is not a colour space or transform that the {setting} may be")]
    UnknownSpace {
        /// The setting.
        setting: &'static str,
        /// The name that it was to be.
        name: String,
    },
    /// A setting of colour management is set that applies neither to the colour management
    /// that the project has nor to the one that the change makes it.
    #[error(
        "the colour setting {setting} applies neither to the colour management that the project has nor to the one it is set to"
    )]
    Inapplicable {
        /// The setting.
        setting: String,
    },
    /// The colour settings that the project is to be set to are not colour settings: a field
    /// that is not known, or a value of the wrong kind.
    #[error("the colour settings cannot be set so: {why}")]
    ColorSettings {
        /// What is wrong with them.
        why: String,
    },
    /// The input colour space of camera raw is to be set: its maker's colour science decides it
    /// (p. 228).
    #[error("media {media} is camera raw, whose colour space its maker's colour science decides")]
    CameraRaw {
        /// The media.
        media: Id,
    },
    /// The sound of a timeline would go round in a loop through a track or a bus: by outputs,
    /// sends, sidechains or duckers.
    #[error("the sound would go round in a loop through {id}")]
    BusCycle {
        /// A track or a bus on the loop.
        id: Id,
    },
    /// A path of buses, each feeding the next, would be more than 6 buses long (p. 3721).
    #[error("bus {id} would be more than 6 buses deep")]
    BusDepth {
        /// The bus at the end of the path.
        id: Id,
    },
    /// A strip would have more than 6 inserts (p. 3855).
    #[error("a strip has at most 6 inserts")]
    TooManyInserts,
    /// A strip would send to more than 10 buses (p. 3721).
    #[error("a strip has at most 10 sends")]
    TooManySends,
    /// A strip would output to more than 10 buses (p. 3721).
    #[error("a strip has at most 10 outputs")]
    TooManyOutputs,
    /// The channels of a track of sound do not fit its format (an adaptive track has from 1 to
    /// 24), or those that a clip on it names are not as many as it has.
    #[error("the channels of track {track}, or of a clip on it, do not fit its format")]
    ChannelCount {
        /// The track.
        track: Id,
    },
    /// A bus that is named is not there.
    #[error("there is no bus {id}")]
    UnknownBus {
        /// Its id.
        id: Id,
    },
    /// A VCA that is named is not there.
    #[error("there is no VCA {id}")]
    UnknownVca {
        /// Its id.
        id: Id,
    },
    /// A group of tracks that is named is not there. No change of schema 4 names one by its id;
    /// the operations on groups of tracks do.
    #[error("there is no group of tracks {id}")]
    UnknownGroup {
        /// Its id.
        id: Id,
    },
    /// The order of a strip is not its inserts, Dynamics and equalizer each once (p. 3859).
    #[error("the order of a strip is not fx, dynamics and eq, each once")]
    Order,
    /// The VCAs of a timeline would be members of each other in a loop.
    #[error("the VCAs would be members of each other in a loop through {id}")]
    VcaCycle {
        /// A VCA on the loop.
        id: Id,
    },
    /// A chain of VCAs, each a member of the next, would be more than 6 long.
    #[error("VCA {id} would be more than 6 VCAs deep")]
    VcaDepth {
        /// The VCA at the end of the chain.
        id: Id,
    },
    /// The patch of the settings of the sound of a track, a bus, a VCA, a group of tracks or a
    /// timeline is not an object, sets what it may not (an id, or lanes), or does not make
    /// settings of that kind: a field that is not known, or a value of the wrong kind.
    #[error("the settings of sound cannot be set so: {why}")]
    AudioSettings {
        /// What is wrong with them.
        why: String,
    },
    /// A link of a composition ([`crate::fusion`]) goes into an input that its node does not
    /// have: a node has the inputs of its kind only.
    #[error("node {node} has no input {}", .input.name())]
    NoInput {
        /// The node.
        node: Id,
        /// The input.
        input: crate::fusion::Input,
    },
    /// A link of a composition comes from a node that has no output: a `media_out`.
    #[error("node {node} has no output")]
    NoOutput {
        /// The node.
        node: Id,
    },
    /// Two links of a composition go into one input.
    #[error("two links go into input {} of node {node}", .input.name())]
    InputLinked {
        /// The node.
        node: Id,
        /// The input.
        input: crate::fusion::Input,
    },
    /// A composition has no `media_out`, or more than one: it has exactly one, whose picture
    /// goes back to the timeline.
    #[error("a composition has one media_out, and this would have {count}")]
    OneMediaOut {
        /// How many it would have.
        count: usize,
    },
}

/// Why a project that is read is not one that the operations can work on: the thing of it that
/// is wrong, and what is wrong with it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{} {}", thing_of(.what, .id), .error)]
pub struct Invalid {
    /// The kind of the thing: `project`, `bin`, `media`, `timeline`, `track`, `clip`,
    /// `transition`, `cue`, `group`, `bus`, `vca`, `track_group`, `photo` or `album`.
    pub what: &'static str,
    /// Its id, which is empty for the project.
    pub id: Id,
    /// What is wrong with it.
    pub error: OpError,
}

impl Serialize for OpError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut value = Fields::serialize(self, serde_json::value::Serializer)
            .map_err(serde::ser::Error::custom)?;
        if let Some(object) = value.as_object_mut() {
            object.insert("message".into(), self.to_string().into());
        }
        value.serialize(serializer)
    }
}

/// [`OpError`] as it is written, without its message: an object with the reason in `reason`
/// and the fields beside it. The compiler holds it to the variants and fields of `OpError`.
#[derive(Serialize)]
#[serde(remote = "OpError", tag = "reason", rename_all = "snake_case")]
enum Fields {
    Missing {
        what: &'static str,
        id: Id,
    },
    Taken {
        what: &'static str,
        id: Id,
    },
    OutOfList {
        at: usize,
        len: usize,
    },
    NoStream {
        media: Id,
        kind: TrackKind,
    },
    WrongKind {
        track: Id,
        kind: TrackKind,
    },
    WrongTrack {
        what: &'static str,
        kind: TrackKind,
    },
    OutOfSource {
        media: Id,
        why: &'static str,
    },
    Scale {
        scale: u32,
        media_scale: u32,
    },
    Overlap {
        with: Id,
    },
    CueOverlap {
        with: Id,
    },
    SubtitleShown {
        track: Id,
    },
    OutOfTimeline {
        start: i64,
    },
    InUse {
        what: &'static str,
        id: Id,
        by: Id,
    },
    TooLarge {
        what: &'static str,
    },
    OutOfRange {
        what: &'static str,
    },
    ZeroRate,
    NegativeDuration {
        ticks: i64,
    },
    Reserved {
        id: Id,
    },
    IdsExhausted,
    Dollar {
        id: Id,
    },
    NoId,
    NotAbsolute {
        path: String,
    },
    NotAProxyPath {
        path: String,
    },
    HasTransition {
        transition: Id,
    },
    NotAdjacent {
        left: Id,
        right: Id,
    },
    CutTaken {
        with: Id,
    },
    TooLong {
        transition: Id,
        clip: Id,
    },
    Source {
        clip: Id,
    },
    Cycle {
        bin: Id,
    },
    Nested {
        clip: Id,
        timeline: Id,
    },
    OneLevel {
        clip: Id,
        timeline: Id,
    },
    FadeAtTransition {
        clip: Id,
        edge: &'static str,
    },
    NotEmpty {
        bin: Id,
        holds: Id,
    },
    NoPort {
        node: Id,
        kind: Port,
        input: Option<u32>,
    },
    InputTaken {
        node: Id,
        kind: Port,
        input: u32,
    },
    Loop {
        node: Id,
    },
    Grouped {
        group: Id,
        clip: Id,
    },
    Ungrouped {
        clip: Id,
    },
    Params {
        node: Id,
        why: String,
    },
    NodeLocked {
        node: Id,
    },
    WrongNode {
        node: Id,
        kind: &'static str,
    },
    UnknownSpace {
        setting: &'static str,
        name: String,
    },
    Inapplicable {
        setting: String,
    },
    ColorSettings {
        why: String,
    },
    CameraRaw {
        media: Id,
    },
    BusCycle {
        id: Id,
    },
    BusDepth {
        id: Id,
    },
    TooManyInserts,
    TooManySends,
    TooManyOutputs,
    ChannelCount {
        track: Id,
    },
    UnknownBus {
        id: Id,
    },
    UnknownVca {
        id: Id,
    },
    UnknownGroup {
        id: Id,
    },
    Order,
    VcaCycle {
        id: Id,
    },
    VcaDepth {
        id: Id,
    },
    AudioSettings {
        why: String,
    },
    NoInput {
        node: Id,
        input: crate::fusion::Input,
    },
    NoOutput {
        node: Id,
    },
    InputLinked {
        node: Id,
        input: crate::fusion::Input,
    },
    OneMediaOut {
        count: usize,
    },
}

/// How [`OpError::NoPort`] names the input or the output.
fn port_name(input: Option<u32>) -> String {
    match input {
        Some(input) => format!("input {input}"),
        None => "output".into(),
    }
}

/// How [`Invalid`] names the thing that is wrong.
fn thing_of(what: &str, id: &str) -> String {
    if what == "project" {
        "the project:".into()
    } else if id.is_empty() {
        format!("a {what} of the project:")
    } else {
        format!("{what} {id}:")
    }
}

/// The message of [`OpError::OutOfSource`].
fn source_message(media: &str, why: &str) -> String {
    match why {
        "length" => "the clip lasts no frame".into(),
        "before_start" => format!("the clip begins before the start of media {media}"),
        "handles" => format!("a transition would show frames beyond media {media}"),
        "marks" => format!(
            "the marks of media {media} are not within it, with the mark in before the mark out"
        ),
        _ => format!("the clip goes on past the end of media {media}"),
    }
}

/// The message of [`OpError::OutOfRange`].
#[allow(
    clippy::too_many_lines,
    reason = "one message for each value that may be out of its range"
)]
fn range_message(what: &str) -> String {
    match what {
        "width" | "height" => format!("the {what} is not an even number from 16 to 16384"),
        "sample_rate" => "the sample rate is not 44100, 48000 or 96000".into(),
        "start_timecode" => "the timecode that the timeline starts at is not a frame of the day \
                             at its rate, or drops frames at a rate that does not: only 29.97 \
                             frames a second and its whole multiples do"
            .into(),
        "timecode" => "the timecode of the first frame of the media is not of a picture that \
                       moves, a frame of the day at its rate, or drops frames at a rate that \
                       does not"
            .into(),
        "reel" => format!(
            "the name of the reel of the media is not of 1 to {} characters",
            crate::project::LONGEST_REEL
        ),
        "camera" | "angle" | "scene" | "shot" | "take" => format!(
            "the {what} of the media is not of 1 to {} characters",
            crate::slate::LONGEST_FIELD
        ),
        "time_reference" => "the time reference of the media is not of sound alone, does not \
                             count samples at the rate of that sound, or is not a time of the \
                             day, from 0 to less than 24 hours"
            .into(),
        "clip_name" => format!(
            "the name of a clip's own is not of 1 to {LONGEST_LABEL} characters: null takes it \
             away"
        ),
        "marker" => "the marker lasts less than nothing, or is before the first frame of its \
                     timeline"
            .into(),
        "marker_name" => format!(
            "the name of a marker is longer than {} characters",
            crate::marker::LONGEST_NAME
        ),
        "marker_note" => format!(
            "the note of a marker is longer than {} characters",
            crate::marker::LONGEST_NOTE
        ),
        "marker_place" => "a marker is at that place already: a timeline or a clip has one \
                           marker at a place"
            .into(),
        "markers" => format!(
            "a timeline or a clip has at most {} markers",
            crate::marker::MOST_MARKERS
        ),
        "start" => "it starts before the timeline does".into(),
        "length" => "it lasts no frame".into(),
        "speed" => "the speed is not from 1/100 to 100".into(),
        "transform" => {
            "the transform is not of finite numbers, with a scale above 0 and at most 16 and an \
             opacity from 0 to 1"
                .into()
        }
        "gain_db" => "the gain is not from -96 to 24 decibels".into(),
        "pan" => "the pan is not from -1 to 1".into(),
        "fade" => "the fades are not of frames that the clip has".into(),
        "keys" => "use at least one key with strictly increasing frame numbers and finite Bezier handles whose horizontal positions are between 0 and 1".into(),
        "track index" => "choose a different track position within this timeline".into(),
        "angles" => "a multicam timeline needs one or more valid camera angles within its angle limit".into(),
        "angle_track" => "the chosen camera angle has no track of the requested kind".into(),
        "angle_unchanged" => "the requested camera angle is already active".into(),
        "multicam" => "choose a multicam timeline for this operation".into(),
        "rate" => "choose a frame rate compatible with the source and the clips using this timeline".into(),
        "flatten" => "flattening requires normal speed, matching frame rates and plain media inside the angle".into(),
        "level" => "only a crossfade has levels of -3, 0 or 3 dB".into(),
        "source_in" => "choose an in point that fits the source at the timeline rate".into(),
        "still" => "a still image cannot contain sound".into(),
        "rotation" => "choose a rotation of 0, 90, 180 or 270 degrees".into(),
        "media_width" => "media width must be positive".into(),
        "media_height" => "media height must be positive".into(),
        "retime" => format!(
            "the speed points are not those of the clip: from 1 to {}, the first at frame 0, \
             each after the one before it and before the end of the clip",
            crate::retime::MOST_POINTS
        ),
        "retime_unit" => {
            "the speeds of the speed points have no unit of 32 bits that each is a whole number of"
                .into()
        }
        "frame" => "the clip has no such frame".into(),
        "hold" => "a freeze lasts one frame at least".into(),
        "speed_point" => {
            "the first segment of a clip has no speed point to clear: its own is at frame 0".into()
        }
        "retime_constant" => {
            "speed points of one speed are kept as the speed of the clip, and not as speed points"
                .into()
        }
        "retime_speed" => {
            "a clip with speed points has a speed of 1/1, forward, beside them".into()
        }
        "retime_source" => {
            "only a clip of media that lasts has speed points: not a title, a colour or a still"
                .into()
        }
        "retimed" => "the clip has speed points, and this is done to a clip of one speed only: \
                      set_retime with no retime takes them away first"
            .into(),
        "crop" => "the crop is not of shares from 0 to 1".into(),
        "text" => format!("the text is empty or longer than {LONGEST_TEXT} characters"),
        "size" => "the size of the title is not from 1 to 4096, as a number or at each key".into(),
        "position" => {
            "the place of the title is not of finite numbers, as numbers or at each key".into()
        }
        "stroke" => "the width of the stroke of the title is not from 0 to 256, as a number or at \
                     each key"
            .into(),
        "shadow" => "the shadow of the title is not moved from -1024 to 1024 each way and \
                     blurred from 0 to 256, as numbers or at each key"
            .into(),
        "background" => "the box of the title does not have a padding from 0 to 1024 and a \
                         radius from 0 to 512, as numbers or at each key"
            .into(),
        "spans" => format!(
            "the runs of the title are not at most {}, each of one character at least within \
             the text, in order and apart, at a scale from 0.1 to 10",
            crate::project::TitleSpan::MOST
        ),
        "language" => "the language is not a short tag of BCP 47".into(),
        "by" => "it moves by no frame".into(),
        "clips" => "it names no clip".into(),
        "cues" => "it names no subtitle".into(),
        "digest" => "the digest is not 64 lowercase hexadecimal digits".into(),
        "label" => format!("the label or name is longer than {LONGEST_LABEL} characters"),
        "inputs" => format!("a mixer does not have from 1 to {MOST_INPUTS} inputs"),
        "links" => "a link of the node does not come from it or go into it, or two go into one \
                    input, or one goes into an input that the node did not go into"
            .into(),
        "lut" => "the path of the LUT is empty, too long or holds a NUL".into(),
        "param" => "the node has no such setting".into(),
        "fusion_nodes" => format!("a composition has at most {MOST_NODES} nodes"),
        "polygon.points" => format!("a Polygon has at most {MOST_POINTS} points"),
        "tracker.trackers" => format!("a Tracker has at most {MOST_TRACKERS} patterns"),
        "tracker.trackers.path" => "a path of a pattern of a Tracker is not of places within \
                                    their range at frames within 2^53 of 0"
            .into(),
        "tracker.pivot_tracker" | "center.follow.tracker" => {
            format!("a Tracker has no pattern at that place: it has at most {MOST_TRACKERS}")
        }
        "planar_tracker.region" => format!(
            "the region of a Planar Tracker is not of {LEAST_REGION_POINTS} to \
             {MOST_REGION_POINTS} places within their range"
        ),
        "planar_tracker.path" => "a path of a Planar Tracker is not of finite numbers at frames \
                                  within 2^53 of 0"
            .into(),
        "text_plus.text" => {
            format!("the text of a Text+ is longer than {MOST_CHARACTERS} characters")
        }
        "text_plus.font" => {
            format!("the name of the font of a Text+ is longer than {LONGEST_FONT} bytes")
        }
        "fusion_id" => "the id of a node of a composition has a dot in it, which ends the id \
                        in the path of a setting"
            .into(),
        "stabilize.cropping_ratio" => {
            "the Cropping Ratio of the stabilizer is not from 0 to 1".into()
        }
        "stabilize.smooth" => "the Smooth of the stabilizer is not from 0 to 1".into(),
        "stabilize.strength" => "the Strength of the stabilizer is not from -1 to 1".into(),
        "photos" => "it names no photo, or one photo twice".into(),
        "photo_media" => "a photo is of media whose picture is a still".into(),
        "versions" => {
            "a photo has one version at least, and its current version is one of them".into()
        }
        "version" => "the current version of a photo is not taken away: another is chosen first"
            .into(),
        "rating" => format!(
            "the rating is not from 0 to {} stars",
            crate::photo::MOST_STARS
        ),
        "photo_frame" => format!(
            "the frame of the photo is not a straightening from -{0} to {0} degrees, 0 to 3 \
             quarter turns, and a crop of finite numbers, a pixel each way at least, within the \
             picture as it is turned",
            crate::photo::MOST_ANGLE
        ),
        "photo_keys" => {
            "a photo has no frames: the settings of its grade are numbers, and take no keys".into()
        }
        "photo_tracking" => "a photo has no frames: no window of its grade is tracked".into(),
        "photo_node" => "only the grade of a photo has the node of the Photo tab".into(),
        "photo_node_place" => "the node of the Photo tab is the first node of the grade of its \
                               photo, once, and where it takes the picture it takes it from the \
                               source, which no other node then does"
            .into(),
        "settings" => "it gives no setting to change".into(),
        "album_photos" => "an album holds each photo once: one that is put into it is not in it \
                           already, and one that is taken out of it or moved in it is in it"
            .into(),
        "album index" => "the place of the album is past the end of the albums beside it, or \
                          the one that it is at"
            .into(),
        "album_cycle" => "an album would be inside itself".into(),
        "live_video" => "the live video of a photo or of a version is media whose picture moves, \
                         not a still"
            .into(),
        "keywords" => format!(
            "a photo has at most {} keywords, each of 1 to {} characters, none twice",
            crate::photo::MOST_KEYWORDS,
            crate::photo::LONGEST_KEYWORD
        ),
        "title" => format!(
            "the title of a photo is longer than {} characters",
            crate::photo::LONGEST_TITLE
        ),
        "caption" => format!(
            "the caption of a photo is longer than {} characters",
            crate::photo::LONGEST_CAPTION
        ),
        "photo_time" => format!(
            "the time is not a second from the year 1 to the year 9999 in UTC, with a clock at \
             most {} minutes off UTC",
            crate::photo::MOST_OFFSET
        ),
        "raw" => format!(
            "the settings of camera raw are more than {}, or one is named by what is not 1 to \
             {} of a to z, 0 to 9, _ and -, or is a number that is not finite or a choice that \
             is not of 1 to {} characters",
            crate::raw::MOST_SETTINGS,
            crate::raw::LONGEST_ID,
            crate::raw::LONGEST_CHOICE
        ),
        "raw_source" => format!(
            "the id of a source of camera raw is not 1 to {} of a to z, 0 to 9, _ and -",
            crate::raw::LONGEST_ID
        ),
        "photo_place" => format!(
            "the place is not of a latitude from -90 to 90, a longitude from -180 to 180 and an \
             altitude of at most {} metres either way, finite numbers",
            crate::photo::MOST_ALTITUDE
        ),
        "album_depth" => format!(
            "albums are at most {} levels inside one another",
            crate::photo::MOST_ALBUM_DEPTH
        ),
        "album_descendants" => "the albums inside an album that is added each have an id, and \
                                are inside it or inside one before them"
            .into(),
        "hash" => "the hash of a file of the pixels of the project is not 64 lowercase \
                   hexadecimal digits"
            .into(),
        "layers" => format!(
            "a version of a photo has at most {} layers beside the grade layer",
            crate::layers::MOST_LAYERS
        ),
        "layer_kind" => "a stack of layers has one grade layer, named grade, opaque, of Normal, \
                         with no mask and not locked, which is not added or taken away and of \
                         which only whether it is shown is set; no other layer is named grade, \
                         and the content of a layer is set to one of its own kind"
            .into(),
        "layer_opacity" => "the opacity of a layer is not from 0 to 1".into(),
        "layer_transform" => format!(
            "the transform of a pixel layer is not of finite numbers within {} either way, or \
             squashes the layer to nothing",
            crate::layers::MOST_TRANSFORM
        ),
        "layer_above_grade" => "only pixel layers lie above the grade layer".into(),
        "layer_unique" => "a version of a photo has at most one beauty layer and one reshape \
                           layer"
            .into(),
        "layer_locked" => "the layer is locked: its content, mask, opacity and blend are not \
                           changed, and it is not taken away, until it is unlocked; and a layer \
                           is added unlocked"
            .into(),
        "layer_grade" => "only an adjustment layer has a grade".into(),
        "layer_media" => "a version with layers or a selection starts from the still that their \
                          pixels are of, and is not set to start from another"
            .into(),
        "smooth" => format!(
            "the smoothing of a layer is not of a strength and a texture from 0 to 1 and a radius \
             from {} to {} pixels, or a transition that is not a Smooth Cut has the settings of \
             one",
            crate::layers::Smooth::RADIUS.0,
            crate::layers::Smooth::RADIUS.1
        ),
        "clip_only" => "Motion Effects, a Magic Mask and the effect of a node are of the picture \
                        of a clip: the grade of a timeline and the grades of a group hold none"
            .into(),
        "photo" => "Motion Effects, a Magic Mask and the effect of a node are of the picture of a \
                    clip: the grade of a photo and those of its adjustment layers hold none"
            .into(),
        "track_ai" => "a caption style is of a track of subtitles, and a Track Category of a track \
                       of sound"
            .into(),
        "people" => "the people that media names are not named people of the project, each once"
            .into(),
        "words" => "the words of a subtitle are not within its text and the frames that it is \
                    shown for, in order and apart"
            .into(),
        "super_scale" => "Super Scale is not of a factor of 2, 3 or 4 with a sharpness and a noise \
                          reduction from 0 to 1, each 0, 0.5 or 1 where it is not Enhanced, or is \
                          of a still, of sound alone or of camera raw; or settings of camera raw \
                          are given to media that has a Super Scale of its own, which has to be \
                          taken away first"
            .into(),
        "scaled" => "the file that Super Scale made is not one of those that the engine makes in \
                     the project"
            .into(),
        "beauty" => "the settings of the beauty layer are not within their bounds, each item set \
                     by hand and each face once"
            .into(),
        "reshape" => "the settings of the reshape layer are not within their bounds, its \
                      protection 1 or 2, its band of rows in order, each item set by hand and \
                      each face once"
            .into(),
        "effects" => "the effects of the photo are not within their bounds".into(),
        "stabilize.analysis" => format!(
            "the analysis of the stabilizer is not of frames of 1 to {} pixels a side, at frames \
             within 2^53 of 0, one at least, with motions of finite numbers whose zoom and \
             aspect are above 0",
            crate::stabilize::MOST_SIDE
        ),
        "custom_luminance" | "graphics_white" => {
            format!("the {what} is not a number of nits from 1 to 10000")
        }
        "input_sat_rolloff" | "output_sat_rolloff" => "the saturation rolloff does not start below its limit, each a number of nits from 1 to 10000"
            .into(),
        "limit_gamut" => "the output gamut cannot be limited to camera native".into(),
        "lane" => "the lane is not of a setting that a lane may be of, of its kind and scale, with points within the range of the setting"
            .into(),
        "lane_integer" => "the setting is a whole number, which has no lane".into(),
        "lane_not_wired" => {
            "the setting is not one that the mix moves as a lane would (Effects In, the pan's switch, Boom, rotation or spread, a send's place before the fader, the Lookahead of a Ducker, or a Pitch), so it has no lane"
                .into()
        }
        "media_lut" => format!(
            "a LUT of the source clip is not a name relative to the folders of LUTs: empty, \
             longer than {LONGEST_PATH} characters, absolute, going up, or holding a NUL or a \
             colon"
        ),
        "input_lut" | "output_lut" | "viewer_lut" => format!(
            "a LUT of the {what} is not a name relative to the folders of LUTs: empty, longer than {LONGEST_PATH} characters, absolute, going up, or holding a NUL or a colon"
        ),
        _ => format!("the {what} is out of its range"),
    }
}

/// What a track of a kind is called in a message.
fn name_of(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Video => "video",
        TrackKind::Audio => "audio",
        TrackKind::Subtitle => "subtitle",
    }
}

/// The message of [`OpError::Scale`].
fn scale_message(scale: u32, media_scale: u32) -> String {
    if scale == 0 {
        "a time cannot count ticks of 1/0 of a second".into()
    } else {
        format!(
            "the time counts ticks of 1/{scale} of a second, and its media counts ticks of \
             1/{media_scale}"
        )
    }
}

/// Apply an operation to a project, and give back the operation that takes it back.
///
/// # Errors
/// The operation is refused, and the project is left exactly as it was.
#[allow(clippy::too_many_lines, reason = "an arm for each operation")]
pub fn apply(project: &mut Project, op: Op) -> Result<Op, OpError> {
    match op {
        Op::AddMedia { media, index } => add_media(project, media, index),
        Op::RemoveMedia { id } => remove_media(project, &id),
        Op::RelinkMedia { id, media } => relink_media(project, id, media),
        Op::ReplaceMedia { id, media } => {
            let index = project
                .media
                .iter()
                .position(|m| m.id == id)
                .ok_or_else(|| missing("media", &id))?;
            if media.id != id || project.media[index].path != media.path {
                return Err(range("media_identity"));
            }
            let before = std::mem::replace(&mut project.media[index], Shared::new(media));
            // Check *every* use, including nested timelines and photo canvases.
            if let Err(invalid) = project.check_all() {
                project.media[index] = before;
                return Err(invalid.error);
            }
            Ok(Op::ReplaceMedia {
                id,
                media: Shared::into_inner(before),
            })
        }
        Op::AddTimeline { timeline, index } => add_timeline(project, timeline, index),
        Op::RemoveTimeline { id } => remove_timeline(project, &id),
        Op::AddTrack {
            timeline,
            track,
            index,
        } => add_track(project, &timeline, track, index),
        Op::RemoveTrack { timeline, id } => remove_track(project, &timeline, &id),
        Op::MoveTrack {
            timeline,
            id,
            index,
        } => move_track(project, &timeline, &id, index),
        Op::InsertClip {
            timeline,
            track,
            clip,
        } => insert_clip(project, &timeline, &track, clip, None),
        Op::RemoveClip { timeline, id } => remove_clip(project, &timeline, &id),
        Op::MoveClip {
            timeline,
            id,
            track,
            start,
        } => move_clip(project, &timeline, &id, &track, start),
        Op::ShiftClips {
            timeline,
            track,
            clips,
            by,
        } => shift_clips(project, &timeline, &track, clips, by),
        Op::ShiftCues {
            timeline,
            track,
            cues,
            by,
        } => shift_cues(project, &timeline, &track, cues, by),
        Op::TrimClip {
            timeline,
            id,
            source_in,
            start,
            length,
        } => trim_clip(project, &timeline, &id, source_in, start, length),
        Op::SetProxy { media, proxy } => set_proxy(project, &media, proxy),
        Op::SetMediaStreams {
            id,
            layout,
            streams,
        } => set_media_streams(project, &id, layout, streams),
        Op::SetMediaTimecode {
            id,
            timecode,
            reel,
            time_reference,
        } => set_media_timecode(project, &id, timecode, reel, time_reference),
        Op::AddMarker {
            timeline,
            clip,
            marker,
        } => marking::add_marker(project, &timeline, clip, marker),
        Op::RemoveMarker { timeline, clip, id } => {
            marking::remove_marker(project, &timeline, clip, &id)
        }
        Op::SetMarker {
            timeline,
            clip,
            id,
            at,
            length,
            color,
            name,
            note,
        } => marking::set_marker(
            project,
            &timeline,
            clip,
            &id,
            marking::MarkerSettings {
                at,
                length,
                color,
                name,
                note,
            },
        ),
        Op::SetMarkers {
            timeline,
            clip,
            markers,
        } => marking::set_markers(project, &timeline, clip, markers),
        Op::SetTimeline {
            id,
            name,
            rate,
            width,
            height,
            sample_rate,
            start_timecode,
            multicam,
        } => set_timeline(
            project,
            &id,
            TimelineSettings {
                name,
                rate,
                width,
                height,
                sample_rate,
                start_timecode,
                multicam,
            },
        ),
        Op::SetTrack {
            timeline,
            id,
            name,
            color,
            enabled,
            locked,
            language,
            mute,
            solo,
            solo_safe,
        } => set_track(
            project,
            &timeline,
            &id,
            TrackSettings {
                name,
                color,
                enabled,
                locked,
                language,
                mute,
                solo,
                solo_safe,
            },
        ),
        Op::SetClip {
            timeline,
            id,
            enabled,
            speed,
            reverse,
            link,
            transform,
            crop,
            composite,
            retime_process,
            gain_db,
            pan,
            fade_in,
            fade_out,
            audio_fade_in,
            audio_fade_out,
            eq,
            effects,
            pitch_correction,
            pitch,
            channels,
            source,
            name,
        } => set_clip(
            project,
            &timeline,
            &id,
            ClipSettings {
                enabled,
                speed,
                reverse,
                link,
                transform,
                crop,
                composite,
                retime_process,
                gain_db,
                pan,
                fade_in,
                fade_out,
                audio_fade_in,
                audio_fade_out,
                eq,
                effects,
                pitch_correction,
                pitch,
                channels,
                source,
                name,
            },
        ),
        Op::AddBin { bin, index } => add_bin(project, bin, index),
        Op::RemoveBin { id } => remove_bin(project, &id),
        Op::SetBin { id, name, parent } => set_bin(project, &id, name, parent),
        Op::SetMedia {
            id,
            still,
            width,
            height,
            rotation,
            mirror,
            name,
            bin,
            mark_in,
            mark_out,
        } => set_media(
            project,
            &id,
            name,
            bin,
            (mark_in, mark_out),
            PictureFacts {
                still,
                width,
                height,
                rotation,
                mirror,
            },
        ),
        Op::AddTransition {
            timeline,
            track,
            transition,
        } => add_transition(project, &timeline, &track, transition),
        Op::RemoveTransition { timeline, id } => remove_transition(project, &timeline, &id),
        Op::SetTransition {
            timeline,
            id,
            kind,
            length,
            align,
            fade_in_level_db,
            fade_out_level_db,
            smooth,
        } => set_transition(
            project,
            &timeline,
            &id,
            TransitionSettings {
                kind,
                length,
                align,
                fade_in_level_db,
                fade_out_level_db,
                smooth,
            },
        ),
        Op::AddCue {
            timeline,
            track,
            cue,
        } => add_cue(project, &timeline, &track, cue),
        Op::RemoveCue { timeline, id } => remove_cue(project, &timeline, &id),
        Op::SetCue {
            timeline,
            id,
            start,
            length,
            text,
            words,
        } => set_cue(project, &timeline, &id, (start, length, text), words),
        Op::AddNode {
            grade,
            node,
            index,
            links,
        } => grade::add_node(project, &grade, node, index, links),
        Op::RemoveNode { grade, id, links } => grade::remove_node(project, &grade, &id, links),
        Op::Connect { grade, link } => grade::connect(project, &grade, link),
        Op::Disconnect {
            grade,
            to,
            kind,
            input,
        } => grade::disconnect(project, &grade, &to, kind, input),
        Op::SetNode {
            grade,
            id,
            label,
            enabled,
            locked,
            pos,
            params,
        } => grade::set_node(
            project,
            &grade,
            &id,
            grade::NodeChange {
                label,
                enabled,
                locked,
                pos,
                params: params.as_ref(),
            },
        ),
        Op::SetKeys {
            grade,
            id,
            path,
            param,
        } => grade::set_keys(project, &grade, &id, path, param),
        Op::SpliceKeys {
            grade,
            id,
            path,
            at,
            remove,
            keys,
        } => grade::splice_keys(project, &grade, &id, path, (at, remove), keys),
        Op::SetClipKeys {
            timeline,
            id,
            path,
            param,
        } => clip_keys::set_clip_keys(project, &timeline, &id, path, param),
        Op::SpliceClipKeys {
            timeline,
            id,
            path,
            at,
            remove,
            keys,
        } => clip_keys::splice_clip_keys(project, &timeline, &id, path, (at, remove), keys),
        Op::SetRetime {
            timeline,
            id,
            retime,
            length,
        } => retiming::set_retime(project, &timeline, &id, retime, length),
        Op::SetFusion {
            timeline,
            clip,
            value,
        } => fusion::set_fusion(project, &timeline, &clip, value),
        Op::AddFusionNode {
            timeline,
            clip,
            node,
            index,
            links,
        } => fusion::add_node(project, &timeline, &clip, node, index, links),
        Op::RemoveFusionNode {
            timeline,
            clip,
            id,
            links,
        } => fusion::remove_node(project, &timeline, &clip, &id, links),
        Op::ConnectFusion {
            timeline,
            clip,
            link,
        } => fusion::connect(project, &timeline, &clip, link),
        Op::DisconnectFusion {
            timeline,
            clip,
            to,
            input,
        } => fusion::disconnect(project, &timeline, &clip, &to, input),
        Op::SetFusionNode {
            timeline,
            clip,
            id,
            label,
            pass_through,
            pos,
            params,
        } => fusion::set_node(
            project,
            &timeline,
            &clip,
            &id,
            fusion::NodeChange {
                label,
                pass_through,
                pos,
                params: params.as_ref(),
            },
        ),
        Op::SetFusionKeys {
            timeline,
            clip,
            path,
            param,
        } => fusion::set_keys(project, &timeline, &clip, path, param),
        Op::SpliceFusionKeys {
            timeline,
            clip,
            path,
            at,
            remove,
            keys,
        } => fusion::splice_keys(project, &timeline, &clip, path, (at, remove), keys),
        Op::SetStabilize {
            timeline,
            clip,
            value,
        } => stabilizing::set_stabilize(project, &timeline, &clip, value),
        Op::SetStabilizeSettings {
            timeline,
            clip,
            settings,
        } => stabilizing::set_stabilize_settings(project, &timeline, &clip, &settings),
        Op::SetGrade { grade, value } => grade::set_grade(project, &grade, value),
        Op::AddGroup { group, index } => grade::add_group(project, group, index),
        Op::RemoveGroup { id } => grade::remove_group(project, &id),
        Op::SetGroup { id, name } => grade::set_group(project, &id, name),
        Op::SetClipGroup {
            timeline,
            clip,
            group,
        } => grade::set_clip_group(project, &timeline, &clip, group),
        Op::SetClipRaw {
            timeline,
            clip,
            raw,
        } => camera_raw::set_clip(project, &timeline, &clip, raw),
        Op::SetMediaRaw { id, raw } => camera_raw::set_media(project, &id, raw),
        Op::SetRawDefault { source, raw } => camera_raw::set_default(project, source, raw),
        Op::SetClipCache {
            timeline,
            clip,
            cache,
        } => caching::set_clip(project, &timeline, &clip, cache),
        Op::SetCacheSettings { settings } => Ok(caching::set_settings(project, settings)),
        Op::SetColorSettings { settings } => color::set_color_settings(project, &settings),
        Op::SetMediaAudio { id, config } => crate::media_audio::set(project, &id, config),
        Op::SetMediaSlate {
            id,
            camera,
            angle,
            scene,
            shot,
            take,
        } => crate::slate::set(
            project,
            &id,
            crate::slate::Change {
                camera,
                angle,
                scene,
                shot,
                take,
            },
        ),
        Op::SetMediaColor {
            id,
            input,
            levels,
            lut,
            inverse_drt,
        } => color::set_media_color(
            project,
            &id,
            color::MediaColor {
                input,
                levels,
                lut,
                inverse_drt,
            },
        ),
        Op::SetTrackAudio {
            timeline,
            track,
            patch,
        } => sound::set_track_audio(project, &timeline, &track, &patch),
        Op::AddBus {
            timeline,
            bus,
            index,
        } => sound::add_bus(project, &timeline, bus, index),
        Op::RemoveBus { timeline, id } => sound::remove_bus(project, &timeline, &id),
        Op::SetBus {
            timeline,
            id,
            patch,
        } => sound::set_bus(project, &timeline, &id, &patch),
        Op::AddVca {
            timeline,
            vca,
            index,
        } => sound::add_vca(project, &timeline, vca, index),
        Op::RemoveVca { timeline, id } => sound::remove_vca(project, &timeline, &id),
        Op::SetVca {
            timeline,
            id,
            patch,
        } => sound::set_vca(project, &timeline, &id, &patch),
        Op::AddTrackGroup {
            timeline,
            group,
            index,
        } => sound::add_track_group(project, &timeline, group, index),
        Op::RemoveTrackGroup { timeline, id } => sound::remove_track_group(project, &timeline, &id),
        Op::SetTrackGroup {
            timeline,
            id,
            patch,
        } => sound::set_track_group(project, &timeline, &id, &patch),
        Op::AddInsert {
            timeline,
            of,
            insert,
            index,
        } => sound::add_insert(project, &timeline, of, insert, index),
        Op::SetInsert {
            timeline,
            of,
            slot,
            insert,
        } => sound::set_insert(project, &timeline, of, slot, insert),
        Op::MoveInsert {
            timeline,
            of,
            from,
            to,
        } => sound::move_insert(project, &timeline, of, from, to),
        Op::SetTimelineAudio { timeline, patch } => {
            sound::set_timeline_audio(project, &timeline, &patch)
        }
        Op::SetLane {
            timeline,
            of,
            path,
            lane,
        } => automation::set_lane(project, &timeline, of, path, lane),
        Op::SpliceLane {
            timeline,
            of,
            path,
            at,
            remove,
            points,
        } => automation::splice_lane(project, &timeline, of, path, (at, remove), points),
        Op::AddPhotos { photos } => photo::add_photos(project, photos),
        Op::RemovePhotos { photos } => photo::remove_photos(project, &photos),
        Op::SetPhotos { photos } => photo::set_photos(project, photos),
        Op::SetPhotoFrame { photo, frame } => photo::set_photo_frame(project, &photo, frame),
        Op::SetPhotoLens { photo, lens } => photo::set_photo_lens(project, &photo, lens),
        Op::AddVersion { photo, look, index } => photo::add_version(project, &photo, look, index),
        Op::RemoveVersion { photo, index } => photo::remove_version(project, &photo, index),
        Op::SetVersion {
            photo,
            index,
            name,
            media,
            live_video,
            preset,
        } => photo::set_version(
            project,
            &photo,
            index,
            photo::VersionChange {
                name,
                media,
                live_video,
                preset,
            },
        ),
        Op::ChooseVersion { photo, index } => photo::choose_version(project, &photo, index),
        Op::SetPhotoRaw { photo, raw } => camera_raw::set_photo(project, &photo, raw),
        Op::AddLayer {
            photo,
            layer,
            index,
        } => layers::add_layer(project, &photo, layer, index),
        Op::RemoveLayer { photo, layer } => layers::remove_layer(project, &photo, &layer),
        Op::SetLayer {
            photo,
            layer,
            name,
            opacity,
            blend,
            visible,
            locked,
            mask,
            content,
        } => layers::set_layer(
            project,
            &photo,
            &layer,
            layers::LayerChange {
                name,
                opacity,
                blend,
                visible,
                locked,
                mask,
                content,
            },
        ),
        Op::MoveLayer {
            photo,
            layer,
            index,
        } => layers::move_layer(project, &photo, &layer, index),
        Op::SetPhotoSelection { photo, selection } => {
            layers::set_photo_selection(project, &photo, selection)
        }
        Op::SetPhotoEffects { photo, effects } => {
            layers::set_photo_effects(project, &photo, effects)
        }
        Op::AddAlbum {
            album,
            index,
            descendants,
        } => photo::add_album(project, album, index, descendants),
        Op::RemoveAlbum { id } => photo::remove_album(project, &id),
        Op::SetAlbum { id, name, photos } => photo::set_album(project, &id, name, photos),
        Op::MoveAlbum { id, parent, index } => photo::move_album(project, &id, parent, index),
        Op::PutPhotos { album, photos, at } => photo::put_photos(project, &album, photos, at),
        Op::TakePhotos { album, photos } => photo::take_photos(project, &album, &photos),
        Op::MovePhotos { album, photos, at } => photo::move_photos(project, &album, photos, at),
        Op::SetMediaAi {
            id,
            transcript,
            people,
            sound,
            beats,
            super_scale,
            scaled,
        } => video_ai::set_media_ai(
            project,
            &id,
            video_ai::MediaAiChange {
                transcript,
                people,
                sound,
                beats,
                super_scale,
                scaled,
            },
        ),
        Op::SetClipAi {
            timeline,
            clip,
            motion,
            sound,
        } => video_ai::set_clip_ai(project, &timeline, &clip, motion, sound),
        Op::SetProjectAi {
            speakers,
            voices,
            people,
            faces,
            subtitles,
            speaker_detection,
            auto_bins,
            frame_interpolation,
            output_super_scale,
        } => video_ai::set_project_ai(
            project,
            video_ai::ProjectAiChange {
                speakers,
                voices,
                people,
                faces,
                subtitles,
                speaker_detection,
                auto_bins,
                frame_interpolation,
                output_super_scale,
            },
        ),
        Op::SetSpeaker { id, name } => video_ai::set_speaker(project, &id, name),
        Op::SetPerson { id, name, role } => video_ai::set_person(project, &id, name, role),
        Op::AddSmartBin { bin, index } => video_ai::add_smart_bin(project, bin, index),
        Op::RemoveSmartBin { id } => video_ai::remove_smart_bin(project, &id),
        Op::SetSmartBin {
            id,
            name,
            all,
            rules,
        } => video_ai::set_smart_bin(project, &id, name, all, rules),
        Op::SetTrackAi {
            timeline,
            track,
            caption_style,
            category,
        } => video_ai::set_track_ai(project, &timeline, &track, caption_style, category),
    }
}

/// Apply an operation to a project, and give back the operation as it was done and the one that
/// takes it back, in that order.
///
/// The operation as it was done is the inverse of the inverse, read from the project rather
/// than made by applying the inverse. An operation that adds a thing is given back with the
/// thing as it was put in, with every id that the engine gave it, and with the place in its list
/// that it was put at. An operation that only names things that are there already is given back
/// as it is. Applied to the project as it was before, the operation as it was done makes the
/// same things again, with the same ids, in the same places, and makes no id of its own.
///
/// # Errors
/// The operation is refused, and the project is left exactly as it was.
///
/// # Panics
/// Only if a thing that an operation added is not in the project after it, which would be a
/// bug of this module.
#[allow(
    clippy::too_many_lines,
    reason = "an arm for each kind of operation that is given back otherwise than as it was given"
)]
pub fn apply_done(project: &mut Project, op: Op) -> Result<(Op, Op), OpError> {
    // What an operation adds is read back from the project, so only the others are kept.
    let kept = match op {
        Op::AddMedia { .. }
        | Op::AddTimeline { .. }
        | Op::AddTrack { .. }
        | Op::InsertClip { .. }
        | Op::AddBin { .. }
        | Op::AddTransition { .. }
        | Op::AddCue { .. }
        | Op::AddMarker { .. }
        | Op::AddGroup { .. }
        | Op::AddBus { .. }
        | Op::AddVca { .. }
        | Op::AddTrackGroup { .. }
        | Op::AddInsert { .. }
        | Op::AddPhotos { .. }
        | Op::AddVersion { .. }
        | Op::AddLayer { .. }
        | Op::AddAlbum { .. }
        | Op::AddSmartBin { .. } => None,
        _ => Some(op.clone()),
    };
    let inverse = apply(project, op)?;
    let done = match kept {
        // The operations on grades that the engine fills in are read back from the project.
        Some(
            op @ (Op::AddNode { .. }
            | Op::RemoveNode { .. }
            | Op::SetNode { .. }
            | Op::SetGrade { .. }),
        ) => grade::done(project, op, &inverse),
        // And so are those on the composition of a clip.
        Some(
            op @ (Op::SetFusion { .. }
            | Op::AddFusionNode { .. }
            | Op::RemoveFusionNode { .. }
            | Op::SetFusionNode { .. }),
        ) => fusion::done(project, op, &inverse),
        // The settings are given back as the engine writes them.
        Some(Op::SetColorSettings { settings }) => color::done(project, &settings),
        // So are those of sound, and an insert with the id that it was given.
        Some(
            op @ (Op::SetTrackAudio { .. }
            | Op::SetBus { .. }
            | Op::SetVca { .. }
            | Op::SetTrackGroup { .. }
            | Op::SetTimelineAudio { .. }
            | Op::SetInsert { .. }),
        ) => sound::done(project, op, &inverse),
        // A lane is given back with the scale that it was given.
        Some(op @ Op::SetLane { .. }) => automation::done(project, op),
        // A change of the photos of an album is given back as the photos that it then holds.
        Some(op @ (Op::PutPhotos { .. } | Op::TakePhotos { .. } | Op::MovePhotos { .. })) => {
            photo::done(project, op)
        }
        // The content of a layer is given back as it was put in (with the analysis that it
        // kept), and effects of no group as none.
        Some(op @ (Op::SetLayer { .. } | Op::SetPhotoEffects { .. })) => layers::done(project, op),
        // Markers that are set whole are given back with the ids that they were given.
        Some(op @ Op::SetMarkers { .. }) => marking::done(project, op),
        // A subtitle whose words are taken away by its place or its text is given back without
        // the empty words that say the same.
        Some(op @ Op::SetCue { .. }) => video_ai::cue_done(op),
        // A group that the engine made is named as it was made.
        Some(Op::SetClip {
            timeline,
            id,
            link: Some(Some(group)),
            enabled,
            speed,
            reverse,
            transform,
            crop,
            composite,
            retime_process,
            gain_db,
            pan,
            fade_in,
            fade_out,
            audio_fade_in,
            audio_fade_out,
            eq,
            effects,
            pitch_correction,
            pitch,
            channels,
            source,
            name,
        }) if group.is_empty() => {
            let t = &project.timelines
                [timeline_at(project, &timeline).expect("a clip that was set is in its timeline")];
            let (r, at) = clip_at(t, &id).expect("a clip that was set is in its timeline");
            let link = Some(t.tracks[r].clips[at].link.clone());
            Op::SetClip {
                timeline,
                id,
                enabled,
                speed,
                reverse,
                link,
                transform,
                crop,
                composite,
                retime_process,
                gain_db,
                pan,
                fade_in,
                fade_out,
                audio_fade_in,
                audio_fade_out,
                eq,
                effects,
                pitch_correction,
                pitch,
                channels,
                source,
                name,
            }
        }
        Some(op) => first_keys(op, &inverse),
        None => added(project, &inverse)
            .expect("an operation that adds a thing leaves it in the project"),
    };
    Ok((done, inverse))
}

/// The operation that adds back what `inverse` takes away, as the thing is in the project.
fn added(project: &Project, inverse: &Op) -> Option<Op> {
    match inverse {
        Op::RemoveMedia { id } => {
            let at = project.media.iter().position(|m| m.id == *id)?;
            Some(Op::AddMedia {
                media: Media::clone(&project.media[at]),
                index: Some(at),
            })
        }
        Op::RemoveTimeline { id } => {
            let at = timeline_at(project, id).ok()?;
            Some(Op::AddTimeline {
                timeline: Timeline::clone(&project.timelines[at]),
                index: Some(at),
            })
        }
        Op::RemoveTrack { timeline, id } => {
            let tracks = &project.timelines[timeline_at(project, timeline).ok()?].tracks;
            let at = tracks.iter().position(|r| r.id == *id)?;
            Some(Op::AddTrack {
                timeline: timeline.clone(),
                track: Track::clone(&tracks[at]),
                index: Some(at),
            })
        }
        Op::RemoveClip { timeline, id } => {
            let t = &project.timelines[timeline_at(project, timeline).ok()?];
            let (r, at) = clip_at(t, id).ok()?;
            Some(Op::InsertClip {
                timeline: timeline.clone(),
                track: t.tracks[r].id.clone(),
                clip: Clip::clone(&t.tracks[r].clips[at]),
            })
        }
        Op::RemoveBin { id } => {
            let at = bin_at(project, id).ok()?;
            Some(Op::AddBin {
                bin: project.bins[at].clone(),
                index: Some(at),
            })
        }
        Op::RemoveTransition { timeline, id } => {
            let t = &project.timelines[timeline_at(project, timeline).ok()?];
            let (r, at) = transition_at(t, id).ok()?;
            Some(Op::AddTransition {
                timeline: timeline.clone(),
                track: t.tracks[r].id.clone(),
                transition: t.tracks[r].transitions[at].clone(),
            })
        }
        Op::RemoveCue { timeline, id } => {
            let t = &project.timelines[timeline_at(project, timeline).ok()?];
            let (r, at) = cue_at(t, id).ok()?;
            Some(Op::AddCue {
                timeline: timeline.clone(),
                track: t.tracks[r].id.clone(),
                cue: t.tracks[r].cues[at].clone(),
            })
        }
        Op::RemoveGroup { id } => {
            let at = project.groups.iter().position(|k| k.id == *id)?;
            Some(Op::AddGroup {
                group: project.groups[at].clone(),
                index: Some(at),
            })
        }
        Op::RemovePhotos { .. } | Op::RemoveAlbum { .. } | Op::RemoveVersion { .. } => {
            photo::added(project, inverse)
        }
        Op::RemoveLayer { .. } => layers::added(project, inverse),
        Op::RemoveMarker { .. } => marking::added(project, inverse),
        Op::RemoveSmartBin { .. } => video_ai::added(project, inverse),
        _ => sound::added(project, inverse),
    }
}

fn add_media(project: &mut Project, mut media: Media, index: Option<usize>) -> Result<Op, OpError> {
    let at = place(index, project.media.len())?;
    check_media(project, &media)?;
    let held = |id: &str| project.media.iter().any(|m| m.id == id);
    let mut counter = Counter::of(project);
    if media.id.is_empty() {
        media.id = counter.make('m', held)?;
    } else if held(&media.id) {
        return Err(taken("media", &media.id));
    } else {
        counter.check(&media.id)?;
    }
    let id = media.id.clone();
    project.media.insert(at, Shared::new(media));
    project.next_id = counter.next;
    Ok(Op::RemoveMedia { id })
}

fn relink_media(project: &mut Project, id: Id, mut media: Media) -> Result<Op, OpError> {
    let current = project
        .media
        .iter_mut()
        .find(|m| m.id == id)
        .ok_or_else(|| missing("media", &id))?;
    // The existing source facts, proxy, analysis and edit timing remain valid only
    // for the same content. A copy can have a different modification time.
    if media.identity.size != current.identity.size
        || media.identity.digest != current.identity.digest
    {
        return Err(range("media_identity"));
    }
    if media.path.is_empty() || media.path.contains('\0') {
        return Err(range("media_path"));
    }
    within("modified_us", media.identity.modified_us.into())?;
    std::mem::swap(&mut current.path, &mut media.path);
    std::mem::swap(&mut current.identity, &mut media.identity);
    Ok(Op::RelinkMedia { id, media })
}

fn set_proxy(project: &mut Project, id: &str, proxy: Option<Proxy>) -> Result<Op, OpError> {
    let media = project
        .media
        .iter_mut()
        .find(|m| m.id == id)
        .ok_or_else(|| missing("media", id))?;
    if let Some(proxy) = &proxy {
        check_proxy(proxy)?;
    }
    let before = std::mem::replace(&mut media.proxy, proxy);
    Ok(Op::SetProxy {
        media: id.into(),
        proxy: before,
    })
}

/// Set the layout and the streams of the sound of media (T3c). Media of no sound has nothing
/// to set them on (`no_stream`).
fn set_media_streams(
    project: &mut Project,
    id: &str,
    layout: Option<String>,
    streams: Option<Vec<AudioStream>>,
) -> Result<Op, OpError> {
    let media = project
        .media
        .iter_mut()
        .find(|m| m.id == id)
        .ok_or_else(|| missing("media", id))?;
    let Some(audio) = media.facts.audio.as_mut() else {
        return Err(OpError::NoStream {
            media: id.into(),
            kind: TrackKind::Audio,
        });
    };
    Ok(Op::SetMediaStreams {
        id: id.into(),
        layout: std::mem::replace(&mut audio.layout, layout),
        streams: std::mem::replace(&mut audio.streams, streams),
    })
}

/// Set the timecode of the first frame of media, the name of its reel and the time reference
/// of its sound, as its file says them, each none where it says none.
fn set_media_timecode(
    project: &mut Project,
    id: &str,
    timecode: Option<Timecode>,
    reel: Option<String>,
    time_reference: Option<Time>,
) -> Result<Op, OpError> {
    let media = project
        .media
        .iter_mut()
        .find(|m| m.id == id)
        .ok_or_else(|| missing("media", id))?;
    let mut facts = media.facts.clone();
    let before = (
        std::mem::replace(&mut facts.timecode, timecode),
        std::mem::replace(&mut facts.reel, reel),
        std::mem::replace(&mut facts.time_reference, time_reference),
    );
    check_source_timecode(&facts)?;
    media.facts = facts;
    Ok(Op::SetMediaTimecode {
        id: id.into(),
        timecode: before.0,
        reel: before.1,
        time_reference: before.2,
    })
}

fn remove_media(project: &mut Project, id: &str) -> Result<Op, OpError> {
    let at = project
        .media
        .iter()
        .position(|m| m.id == id)
        .ok_or_else(|| missing("media", id))?;
    if let Some(clip) = clips_of(project).find(|c| c.media().is_some_and(|m| m == id)) {
        return Err(OpError::InUse {
            what: "media",
            id: id.into(),
            by: clip.id.clone(),
        });
    }
    if let Some(photo) = project.photos.iter().find(|p| photo::uses_media(p, id)) {
        return Err(OpError::InUse {
            what: "media",
            id: id.into(),
            by: photo.id.clone(),
        });
    }
    let media = Shared::into_inner(project.media.remove(at));
    Ok(Op::AddMedia {
        media,
        index: Some(at),
    })
}

fn add_timeline(
    project: &mut Project,
    mut timeline: Timeline,
    index: Option<usize>,
) -> Result<Op, OpError> {
    let at = place(index, project.timelines.len())?;
    check_settings(&timeline)?;
    let held = |id: &str| project.timelines.iter().any(|t| t.id == id);
    let mut counter = Counter::of(project);
    if !timeline.id.is_empty() {
        if held(&timeline.id) {
            return Err(taken("timeline", &timeline.id));
        }
        counter.check(&timeline.id)?;
    }
    let mut claims = claim(project, &counter, &[], &timeline.tracks)?;
    timeline.grade.sort_links();
    grade::check_ids(&counter, &timeline.grade)?;
    timeline.grade.check()?;
    crate::grade::check_off_photos(&timeline.grade)?;
    crate::grade::ai::check_none(&timeline.grade, "clip_only")?;
    if timeline.id.is_empty() {
        timeline.id = counter.make('t', held)?;
    }
    name(&mut counter, &mut claims, &[], &mut timeline.tracks)?;
    marking::name(&mut counter, &mut timeline.markers)?;
    marking::check_all(&timeline.markers, true)?;
    for bus in &mut timeline.buses {
        audio::name_inserts(&mut bus.strip);
        audio::automation::fill_scales(&mut bus.lanes);
    }
    for vca in &mut timeline.vcas {
        audio::automation::fill_scales(&mut vca.lanes);
    }
    for track in &mut timeline.tracks {
        audio::place_outputs(&timeline.buses, track);
    }
    check_tracks(project, timeline.rate, &mut timeline.tracks)?;
    one_shown(&timeline.tracks).map_err(|(_, error)| error)?;
    routed(&timeline, |_| {})?;
    multicam::check(project, &timeline)?;
    let id = timeline.id.clone();
    project.timelines.insert(at, Shared::new(timeline));
    project.next_id = counter.next;
    Ok(Op::RemoveTimeline { id })
}

fn remove_timeline(project: &mut Project, id: &str) -> Result<Op, OpError> {
    let at = timeline_at(project, id)?;
    // A timeline that a clip of another is cut from stays until no clip is.
    let cut_from = |c: &&Clip| c.nested().is_some_and(|(timeline, _)| timeline == id);
    if let Some(clip) = clips_of(project).find(cut_from) {
        return Err(OpError::InUse {
            what: "timeline",
            id: id.into(),
            by: clip.id.clone(),
        });
    }
    let timeline = Shared::into_inner(project.timelines.remove(at));
    Ok(Op::AddTimeline {
        timeline,
        index: Some(at),
    })
}

fn add_track(
    project: &mut Project,
    timeline_id: &str,
    track: Track,
    index: Option<usize>,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let timeline = &project.timelines[t];
    let at = place(index, timeline.tracks.len())?;
    let mut counter = Counter::of(project);
    let mut added = [Shared::new(track)];
    let mut claims = claim(project, &counter, &timeline.tracks, &added)?;
    name(&mut counter, &mut claims, &timeline.tracks, &mut added)?;
    audio::place_outputs(&timeline.buses, &mut added[0]);
    check_tracks(project, timeline.rate, &mut added)?;
    let [track] = added;
    for clip in &track.clips {
        not_inside_itself(project, timeline_id, clip)?;
    }
    if track.kind == TrackKind::Subtitle && track.enabled {
        if let Some(shown) = shown_subtitles(&timeline.tracks).next() {
            return Err(OpError::SubtitleShown {
                track: shown.id.clone(),
            });
        }
    }
    routed(timeline, |tracks| {
        tracks.insert(at, Shared::new(routing_of_track(&track)));
    })?;
    let id = track.id.clone();
    project.timelines[t].tracks.insert(at, track);
    project.next_id = counter.next;
    Ok(Op::RemoveTrack {
        timeline: timeline_id.into(),
        id,
    })
}

fn remove_track(project: &mut Project, timeline_id: &str, id: &str) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let at = project.timelines[t]
        .tracks
        .iter()
        .position(|r| r.id == id)
        .ok_or_else(|| missing("track", id))?;
    // A track that a group, a sidechain or a ducker names stays until they no longer do.
    if let Some(by) = audio::routing::user_of_track(&project.timelines[t], id) {
        return Err(OpError::InUse {
            what: "track",
            id: id.into(),
            by,
        });
    }
    // So does a track that a clip of another timeline is cut from.
    let cut_from = |c: &&Clip| {
        c.nested()
            .is_some_and(|(timeline, track)| timeline == timeline_id && track == id)
    };
    if let Some(clip) = clips_of(project).find(cut_from) {
        return Err(OpError::InUse {
            what: "track",
            id: id.into(),
            by: clip.id.clone(),
        });
    }
    // And the track of an angle of a multicam clip, until the angle is taken out of its table.
    let angles = project.timelines[t].multicam.as_ref();
    if angles.is_some_and(|multicam| multicam.names(id)) {
        return Err(OpError::InUse {
            what: "track",
            id: id.into(),
            by: timeline_id.into(),
        });
    }
    routed(&project.timelines[t], |tracks| {
        tracks.remove(at);
    })?;
    let track = Shared::into_inner(project.timelines[t].tracks.remove(at));
    Ok(Op::AddTrack {
        timeline: timeline_id.into(),
        track,
        index: Some(at),
    })
}

fn move_track(
    project: &mut Project,
    timeline_id: &str,
    id: &str,
    index: usize,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let at = track_at(&project.timelines[t], id)?;
    let tracks = &mut project.timelines[t].tracks;
    if index >= tracks.len() || index == at {
        return Err(range("track index"));
    }
    // A basic operation, like set_track, remains usable while locked so history can undo it.
    let track = tracks.remove(at);
    tracks.insert(index, track);
    Ok(Op::MoveTrack {
        timeline: timeline_id.into(),
        id: id.into(),
        index: at,
    })
}

/// During a blade only new halves are inserted. The counter advances past every id it
/// hands out, so only ids already ahead of it at the start can collide. Check all tracks
/// once for a batch instead of scanning every timeline for each new half and link.
pub(crate) struct BladeIds {
    clips: Vec<Id>,
    links: Vec<Id>,
}

impl BladeIds {
    pub(crate) fn of(project: &Project) -> Self {
        let mut clips = Vec::new();
        let mut links = Vec::new();
        let ahead = |id: &str, letter| number_in(id, letter).is_some_and(|n| n >= project.next_id);
        for clip in clips_of(project) {
            if ahead(&clip.id, 'c') {
                clips.push(clip.id.clone());
            }
            if let Some(link) = &clip.link {
                if ahead(link, 'g') {
                    links.push(link.clone());
                }
            }
        }
        Self { clips, links }
    }
}

/// The same operation and inverse as an insert through `apply_done`.
pub(crate) fn insert_half(
    project: &mut Project,
    timeline: &str,
    track: &str,
    clip: Clip,
    ids: &BladeIds,
) -> Result<(Op, Op), OpError> {
    let inverse = insert_clip(project, timeline, track, clip, Some(ids))?;
    let done = added(project, &inverse).expect("the half just inserted");
    Ok((done, inverse))
}

fn insert_clip(
    project: &mut Project,
    timeline_id: &str,
    track_id: &str,
    mut clip: Clip,
    blade: Option<&BladeIds>,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let timeline = &project.timelines[t];
    let r = track_at(timeline, track_id)?;
    let track = &timeline.tracks[r];
    let held = |id: &str| clips_of(project).any(|c| c.id == id);
    let mut counter = Counter::of(project);
    if clip.id.is_empty() {
        clip.id = counter.make('c', |id| {
            blade.map_or_else(|| held(id), |ids| ids.clips.iter().any(|c| c == id))
        })?;
    } else if held(&clip.id) {
        return Err(taken("clip", &clip.id));
    } else {
        counter.check(&clip.id)?;
    }
    link(&mut counter, &mut clip.link, |id| {
        blade.map_or_else(
            || linked(project, id),
            |ids| ids.links.iter().any(|g| g == id),
        )
    })?;
    marking::name(&mut counter, &mut clip.markers)?;
    clip.grade.sort_links();
    grade::check_ids(&counter, &clip.grade)?;
    if let Some(composition) = &mut clip.fusion {
        composition.sort_links();
        fusion::check_ids(&counter, composition)?;
    }
    check_clip(project, timeline.rate, track.kind, &clip)?;
    not_inside_itself(project, timeline_id, &clip)?;
    audio::check_channels(track, &clip)?;
    check_room(&track.clips, &clip)?;
    let id = clip.id.clone();
    put(&mut project.timelines[t].tracks[r].clips, clip);
    project.next_id = counter.next;
    Ok(Op::RemoveClip {
        timeline: timeline_id.into(),
        id,
    })
}

fn remove_clip(project: &mut Project, timeline_id: &str, id: &str) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let (r, at) = clip_at(&project.timelines[t], id)?;
    let track = &mut project.timelines[t].tracks[r];
    unattached(track, id)?;
    let clip = Shared::into_inner(track.clips.remove(at));
    Ok(Op::InsertClip {
        timeline: timeline_id.into(),
        track: track.id.clone(),
        clip,
    })
}

fn move_clip(
    project: &mut Project,
    timeline_id: &str,
    id: &str,
    track_id: &str,
    start: i64,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let timeline = &project.timelines[t];
    let (from, at) = clip_at(timeline, id)?;
    let to = track_at(timeline, track_id)?;
    let kind = timeline.tracks[to].kind;
    if kind != timeline.tracks[from].kind {
        return Err(OpError::WrongKind {
            track: track_id.into(),
            kind,
        });
    }
    unattached(&timeline.tracks[from], id)?;
    let old = &timeline.tracks[from].clips[at];
    let moved = Clip {
        start,
        ..Clip::clone(old)
    };
    check_clip(project, timeline.rate, kind, &moved)?;
    audio::check_channels(&timeline.tracks[to], &moved)?;
    check_room(&timeline.tracks[to].clips, &moved)?;
    let inverse = Op::MoveClip {
        timeline: timeline_id.into(),
        id: id.into(),
        track: timeline.tracks[from].id.clone(),
        start: old.start,
    };
    let tracks = &mut project.timelines[t].tracks;
    tracks[from].clips.remove(at);
    put(&mut tracks[to].clips, moved);
    Ok(inverse)
}

fn shift_clips(
    project: &mut Project,
    timeline_id: &str,
    track_id: &str,
    clips: Vec<Id>,
    by: i64,
) -> Result<Op, OpError> {
    within("by", by.into())?;
    if by == 0 {
        return Err(range("by"));
    }
    if clips.is_empty() {
        return Err(range("clips"));
    }
    let t = timeline_at(project, timeline_id)?;
    let r = track_at(&project.timelines[t], track_id)?;
    let track = &project.timelines[t].tracks[r];
    // Index the ids once, so checking a long set does not search the track for each clip.
    let available: HashSet<&str> = track.clips.iter().map(|c| c.id.as_str()).collect();
    for id in &clips {
        if !available.contains(id.as_str()) {
            return Err(missing("clip", id));
        }
    }
    let selected: HashSet<&str> = clips.iter().map(String::as_str).collect();
    for transition in &track.transitions {
        if selected.contains(transition.left.as_str())
            != selected.contains(transition.right.as_str())
        {
            return Err(OpError::HasTransition {
                transition: transition.id.clone(),
            });
        }
    }
    // Only the clips that move are copied; the others stay shared with the project before.
    let mut moved = Track::clone(track);
    for clip in &mut moved.clips {
        if selected.contains(clip.id.as_str()) {
            let start = i128::from(clip.start) + i128::from(by);
            within("start", start)?;
            within("end", start + i128::from(clip.length))?;
            clip.start = i64::try_from(start).expect("the start is within LARGEST");
            if clip.start < 0 {
                return Err(OpError::OutOfTimeline { start: clip.start });
            }
        }
    }
    order(&mut moved);
    if let Some(pair) = moved.clips.windows(2).find(|p| overlap(&p[0], &p[1])) {
        return Err(OpError::Overlap {
            with: pair[usize::from(selected.contains(pair[0].id.as_str()))]
                .id
                .clone(),
        });
    }
    // Both ends of each transition moved by the same amount (or neither moved). Their
    // source handles, lengths, fades and adjacency have not changed.
    project.timelines[t].tracks[r].clips = moved.clips;
    project.timelines[t].tracks[r].transitions = moved.transitions;
    Ok(Op::ShiftClips {
        timeline: timeline_id.into(),
        track: track_id.into(),
        clips,
        by: -by,
    })
}

fn shift_cues(
    project: &mut Project,
    timeline_id: &str,
    track_id: &str,
    cues: Vec<Id>,
    by: i64,
) -> Result<Op, OpError> {
    within("by", by.into())?;
    if by == 0 {
        return Err(range("by"));
    }
    if cues.is_empty() {
        return Err(range("cues"));
    }
    let t = timeline_at(project, timeline_id)?;
    let r = track_at(&project.timelines[t], track_id)?;
    let track = &project.timelines[t].tracks[r];
    if track.kind != TrackKind::Subtitle {
        return Err(OpError::WrongTrack {
            what: "cue",
            kind: track.kind,
        });
    }
    let available: HashSet<&str> = track.cues.iter().map(|q| q.id.as_str()).collect();
    for id in &cues {
        if !available.contains(id.as_str()) {
            return Err(missing("cue", id));
        }
    }
    let selected: HashSet<&str> = cues.iter().map(String::as_str).collect();
    let mut moved = track.cues.clone();
    for cue in &mut moved {
        if selected.contains(cue.id.as_str()) {
            let start = i128::from(cue.start) + i128::from(by);
            within("start", start)?;
            within("end", start + i128::from(cue.length))?;
            cue.start = i64::try_from(start).expect("the start is within LARGEST");
            if cue.start < 0 {
                return Err(range("start"));
            }
        }
    }
    moved.sort_by_key(|q| q.start);
    if let Some(pair) = moved
        .windows(2)
        .find(|p| p[1].start < p[0].start + p[0].length)
    {
        return Err(OpError::CueOverlap {
            with: pair[usize::from(selected.contains(pair[0].id.as_str()))]
                .id
                .clone(),
        });
    }
    project.timelines[t].tracks[r].cues = moved;
    Ok(Op::ShiftCues {
        timeline: timeline_id.into(),
        track: track_id.into(),
        cues,
        by: -by,
    })
}

fn trim_clip(
    project: &mut Project,
    timeline_id: &str,
    id: &str,
    source_in: Option<Time>,
    start: i64,
    length: i64,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let timeline = &project.timelines[t];
    let (r, at) = clip_at(timeline, id)?;
    let track = &timeline.tracks[r];
    unattached(track, id)?;
    let old = &track.clips[at];
    let mut trimmed = Clip {
        start,
        length,
        ..Clip::clone(old)
    };
    if let Some(time) = source_in {
        // Whatever it is cut from, it begins at a place in it; a clip that is cut from
        // nothing has no such place to set.
        let Some(begins) = trimmed.source_in_mut() else {
            return Err(OpError::Source { clip: id.into() });
        };
        *begins = time;
    }
    check_clip(project, timeline.rate, track.kind, &trimmed)?;
    check_room(&track.clips, &trimmed)?;
    let inverse = Op::TrimClip {
        timeline: timeline_id.into(),
        id: id.into(),
        source_in: old.source_in(),
        start: old.start,
        length: old.length,
    };
    let clips = &mut project.timelines[t].tracks[r].clips;
    clips.remove(at);
    put(clips, trimmed);
    Ok(inverse)
}

/// The settings of a timeline that a [`Op::SetTimeline`] sets.
struct TimelineSettings {
    name: Option<String>,
    rate: Option<Rate>,
    width: Option<u32>,
    height: Option<u32>,
    sample_rate: Option<u32>,
    start_timecode: Option<Timecode>,
    multicam: Option<crate::multicam::Multicam>,
}

fn set_timeline(project: &mut Project, id: &str, set: TimelineSettings) -> Result<Op, OpError> {
    let t = timeline_at(project, id)?;
    let old = &project.timelines[t];
    let mut new = Timeline {
        tracks: vec![],
        ..Timeline::clone(old)
    };
    swap(&mut new.name, set.name.clone());
    swap(&mut new.rate, set.rate);
    swap(&mut new.width, set.width);
    swap(&mut new.height, set.height);
    swap(&mut new.sample_rate, set.sample_rate);
    swap(&mut new.start_timecode, set.start_timecode);
    if let Some(table) = &set.multicam {
        // A timeline that is not a multicam clip is not made one here.
        if old.multicam.is_none() {
            return Err(range("multicam"));
        }
        multicam::check_table(project, old, table)?;
        new.multicam = Some(table.clone());
    }
    check_settings(&new)?;
    let (from, to) = (old.rate, new.rate);
    if to != from {
        for track in &old.tracks {
            check_track(project, to, track)?;
        }
        // The clips cut from it are kept at its frames in the scale of the new rate, which
        // must have one.
        let cut_from =
            clips_of(project).any(|c| c.nested().is_some_and(|(timeline, _)| timeline == id));
        if cut_from && nested_scale(to).is_none() {
            return Err(range("rate"));
        }
    }
    let inverse = Op::SetTimeline {
        id: id.into(),
        name: set.name.map(|_| old.name.clone()),
        rate: set.rate.map(|_| old.rate),
        width: set.width.map(|_| old.width),
        height: set.height.map(|_| old.height),
        sample_rate: set.sample_rate.map(|_| old.sample_rate),
        start_timecode: set.start_timecode.map(|_| old.start_timecode),
        multicam: set.multicam.as_ref().and(old.multicam.clone()),
    };
    // The new settings with the tracks as they are, shared, not copied.
    let timeline = &mut project.timelines[t];
    new.tracks.clone_from(&timeline.tracks);
    *timeline = Shared::new(new);
    if to != from {
        renumber_nested(project, id, from, to);
    }
    Ok(inverse)
}

/// Keep what the clips that are cut from a track of timeline `id` show once its rate is
/// changed from `from` to `to`: the place where each begins and the places of its markers are
/// counted in the scale of `to` ([`nested_place`]), at the same frames of the timeline, whose
/// clips keep theirs. So the inverse, which changes the rate back, puts them back.
fn renumber_nested(project: &mut Project, id: &str, from: Rate, to: Rate) {
    let Some(scale) = nested_scale(to) else {
        return;
    };
    let cut_from = |clip: &Clip| clip.nested().is_some_and(|(timeline, _)| timeline == id);
    let holds = |track: &Track| track.clips.iter().any(|clip| cut_from(clip));
    // Only the timelines, tracks and clips that hold such a clip are changed, and so copied
    // where an earlier project shares them.
    let timelines = project
        .timelines
        .iter_mut()
        .filter(|timeline| timeline.tracks.iter().any(|track| holds(track)));
    let tracks =
        timelines.flat_map(|timeline| timeline.tracks.iter_mut().filter(|track| holds(track)));
    for clip in tracks.flat_map(|track| track.clips.iter_mut().filter(|clip| cut_from(clip))) {
        if let Some(begins) = clip.source_in_mut() {
            *begins = Time {
                ticks: nested_place(begins.ticks, from, to),
                scale,
            };
        }
        for marker in &mut clip.markers {
            let end = nested_place(marker.at.saturating_add(marker.length), from, to);
            marker.at = nested_place(marker.at, from, to);
            marker.length = end.saturating_sub(marker.at);
        }
    }
}

/// The settings of a track that a [`Op::SetTrack`] sets.
struct TrackSettings {
    name: Option<String>,
    #[allow(clippy::option_option, reason = "left out and null are told apart")]
    color: Option<Option<crate::project::Rgba>>,
    enabled: Option<bool>,
    locked: Option<bool>,
    language: Option<String>,
    mute: Option<bool>,
    solo: Option<bool>,
    solo_safe: Option<bool>,
}

fn set_track(
    project: &mut Project,
    timeline_id: &str,
    id: &str,
    set: TrackSettings,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let r = track_at(&project.timelines[t], id)?;
    let track = &project.timelines[t].tracks[r];
    if let Some(language) = &set.language {
        check_language(track.kind, language)?;
    }
    // Only a track of sound is muted and soloed.
    for (what, given) in [
        ("mute", set.mute),
        ("solo", set.solo),
        ("solo_safe", set.solo_safe),
    ] {
        if given.is_some() && track.kind != TrackKind::Audio {
            return Err(OpError::WrongTrack {
                what,
                kind: track.kind,
            });
        }
    }
    if set.enabled == Some(true) && track.kind == TrackKind::Subtitle {
        if let Some(shown) = shown_subtitles(&project.timelines[t].tracks).find(|s| s.id != id) {
            return Err(OpError::SubtitleShown {
                track: shown.id.clone(),
            });
        }
    }
    let inverse = Op::SetTrack {
        timeline: timeline_id.into(),
        id: id.into(),
        name: set.name.as_ref().map(|_| track.name.clone()),
        color: set.color.map(|_| track.color),
        enabled: set.enabled.map(|_| track.enabled),
        locked: set.locked.map(|_| track.locked),
        language: set.language.as_ref().map(|_| track.language.clone()),
        mute: set.mute.map(|_| track.audio.mute),
        solo: set.solo.map(|_| track.audio.solo),
        solo_safe: set.solo_safe.map(|_| track.audio.solo_safe),
    };
    let track = &mut project.timelines[t].tracks[r];
    swap(&mut track.name, set.name);
    swap(&mut track.color, set.color);
    swap(&mut track.enabled, set.enabled);
    swap(&mut track.locked, set.locked);
    swap(&mut track.language, set.language);
    swap(&mut track.audio.mute, set.mute);
    swap(&mut track.audio.solo, set.solo);
    swap(&mut track.audio.solo_safe, set.solo_safe);
    Ok(inverse)
}

/// The settings of a clip that a [`Op::SetClip`] sets.
#[allow(clippy::option_option, reason = "left out and null are told apart")]
struct ClipSettings {
    enabled: Option<bool>,
    speed: Option<Speed>,
    reverse: Option<bool>,
    link: Option<Option<Id>>,
    transform: Option<Transform>,
    crop: Option<Crop>,
    composite: Option<Composite>,
    retime_process: Option<RetimeProcess>,
    gain_db: Option<AudioParam>,
    pan: Option<AudioParam>,
    fade_in: Option<i64>,
    fade_out: Option<i64>,
    audio_fade_in: Option<Option<AudioFade>>,
    audio_fade_out: Option<Option<AudioFade>>,
    eq: Option<Equalizer>,
    effects: Option<Vec<Insert>>,
    pitch_correction: Option<bool>,
    pitch: Option<ClipPitch>,
    channels: Option<Option<Vec<ChannelMap>>>,
    source: Option<Source>,
    name: Option<Option<String>>,
}

fn set_clip(
    project: &mut Project,
    timeline_id: &str,
    id: &str,
    set: ClipSettings,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let timeline = &project.timelines[t];
    let (r, at) = clip_at(timeline, id)?;
    let track = &timeline.tracks[r];
    let old = &track.clips[at];
    // The speed points of a clip say how it plays: its one speed is not set beside them.
    if old.retime.is_some() && (set.speed.is_some() || set.reverse.is_some()) {
        return Err(range("retimed"));
    }
    let mut new = old.clone();
    swap(&mut new.enabled, set.enabled);
    swap(&mut new.speed, set.speed);
    swap(&mut new.reverse, set.reverse);
    swap(&mut new.transform, set.transform.clone());
    swap(&mut new.crop, set.crop.clone());
    swap(&mut new.composite, set.composite);
    swap(&mut new.retime_process, set.retime_process);
    swap(&mut new.gain_db, set.gain_db.clone());
    swap(&mut new.pan, set.pan.clone());
    swap(&mut new.fade_in, set.fade_in);
    swap(&mut new.fade_out, set.fade_out);
    swap(&mut new.audio_fade_in, set.audio_fade_in);
    swap(&mut new.audio_fade_out, set.audio_fade_out);
    swap(&mut new.eq, set.eq.clone());
    swap(&mut new.effects, set.effects.clone());
    swap(&mut new.pitch_correction, set.pitch_correction);
    swap(&mut new.pitch, set.pitch);
    swap(&mut new.channels, set.channels.clone());
    swap(&mut new.name, set.name.clone());
    if let Some(source) = &set.source {
        let alike = matches!(
            (&old.source, source),
            (Source::Title { .. }, Source::Title { .. })
                | (Source::Color { .. }, Source::Color { .. })
        );
        // A clip of a track of another timeline is given another track of that timeline, or
        // another place in it: so it is switched to another angle.
        let switched = matches!(
            (old.nested(), source),
            (Some((was, _)), Source::Nested { timeline, .. }) if was == timeline
        );
        if !alike && !switched {
            return Err(OpError::Source { clip: id.into() });
        }
        new.source = source.clone();
    }
    let mut counter = Counter::of(project);
    if let Some(link) = &set.link {
        new.link.clone_from(link);
        self::link(&mut counter, &mut new.link, |id| linked(project, id))?;
    }
    check_clip(project, timeline.rate, track.kind, &new)?;
    audio::check_channels(track, &new)?;
    if unattached(track, id).is_err() {
        let mut beside = track.clone();
        beside.clips[at] = new.clone();
        check_transitions(project, timeline.rate, &beside)?;
    }
    let inverse = Op::SetClip {
        timeline: timeline_id.into(),
        id: id.into(),
        enabled: set.enabled.map(|_| old.enabled),
        speed: set.speed.map(|_| old.speed),
        reverse: set.reverse.map(|_| old.reverse),
        link: set.link.map(|_| old.link.clone()),
        transform: set.transform.map(|_| old.transform.clone()),
        crop: set.crop.map(|_| old.crop.clone()),
        composite: set.composite.map(|_| old.composite),
        retime_process: set.retime_process.map(|_| old.retime_process),
        gain_db: set.gain_db.map(|_| old.gain_db.clone()),
        pan: set.pan.map(|_| old.pan.clone()),
        fade_in: set.fade_in.map(|_| old.fade_in),
        fade_out: set.fade_out.map(|_| old.fade_out),
        audio_fade_in: set.audio_fade_in.map(|_| old.audio_fade_in),
        audio_fade_out: set.audio_fade_out.map(|_| old.audio_fade_out),
        eq: set.eq.map(|_| old.eq.clone()),
        effects: set.effects.map(|_| old.effects.clone()),
        pitch_correction: set.pitch_correction.map(|_| old.pitch_correction),
        pitch: set.pitch.map(|_| old.pitch),
        channels: set.channels.map(|_| old.channels.clone()),
        source: set.source.map(|_| old.source.clone()),
        name: set.name.map(|_| old.name.clone()),
    };
    project.timelines[t].tracks[r].clips[at] = new;
    project.next_id = counter.next;
    Ok(inverse)
}

/// A splice of keys as it was done. The first keys of a setting that was a number take the
/// place of the number: so the operation is given back as the one that puts them there whole,
/// which is the one that its inverse, the number set, is taken back by. Any other operation is
/// as it was given.
fn first_keys(op: Op, inverse: &Op) -> Op {
    match op {
        Op::SpliceKeys {
            grade,
            id,
            path,
            keys,
            ..
        } if matches!(inverse, Op::SetKeys { .. }) => Op::SetKeys {
            grade,
            id,
            path,
            param: Param::Keys(keys),
        },
        Op::SpliceClipKeys {
            timeline,
            id,
            path,
            keys,
            ..
        } if matches!(inverse, Op::SetClipKeys { .. }) => Op::SetClipKeys {
            timeline,
            id,
            path,
            param: Param::Keys(keys),
        },
        Op::SpliceFusionKeys {
            timeline,
            clip,
            path,
            keys,
            ..
        } if matches!(inverse, Op::SetFusionKeys { .. }) => Op::SetFusionKeys {
            timeline,
            clip,
            path,
            param: Param::Keys(keys),
        },
        op => op,
    }
}

/// Put `value` in `field` where there is one.
fn swap<T>(field: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *field = value;
    }
}

fn add_bin(project: &mut Project, mut bin: Bin, index: Option<usize>) -> Result<Op, OpError> {
    let at = place(index, project.bins.len())?;
    let held = |id: &str| project.bins.iter().any(|b| b.id == id);
    let mut counter = Counter::of(project);
    if bin.id.is_empty() {
        bin.id = counter.make('b', held)?;
    } else if held(&bin.id) {
        return Err(taken("bin", &bin.id));
    } else {
        counter.check(&bin.id)?;
    }
    if let Some(parent) = &bin.parent {
        bin_at(project, parent)?;
    }
    let id = bin.id.clone();
    project.bins.insert(at, bin);
    project.next_id = counter.next;
    Ok(Op::RemoveBin { id })
}

fn remove_bin(project: &mut Project, id: &str) -> Result<Op, OpError> {
    let at = bin_at(project, id)?;
    let child = project
        .bins
        .iter()
        .find(|b| b.parent.as_deref() == Some(id))
        .map(|b| &b.id);
    let media = project
        .media
        .iter()
        .find(|m| m.bin.as_deref() == Some(id))
        .map(|m| &m.id);
    let kept = multicam::kept_in(project, id).map(|t| &t.id);
    if let Some(holds) = child.or(media).or(kept) {
        return Err(OpError::NotEmpty {
            bin: id.into(),
            holds: holds.clone(),
        });
    }
    let bin = project.bins.remove(at);
    Ok(Op::AddBin {
        bin,
        index: Some(at),
    })
}

#[allow(clippy::option_option, reason = "left out and null are told apart")]
fn set_bin(
    project: &mut Project,
    id: &str,
    name: Option<String>,
    parent: Option<Option<Id>>,
) -> Result<Op, OpError> {
    let at = bin_at(project, id)?;
    if let Some(Some(parent)) = &parent {
        // The bin is not to be put in itself, nor in a bin that is inside it.
        let mut inside = Some(parent);
        while let Some(bin) = inside {
            if bin == id {
                return Err(OpError::Cycle { bin: id.into() });
            }
            inside = project.bins[bin_at(project, bin)?].parent.as_ref();
        }
    }
    let bin = &mut project.bins[at];
    let inverse = Op::SetBin {
        id: id.into(),
        name: name.as_ref().map(|_| bin.name.clone()),
        parent: parent.as_ref().map(|_| bin.parent.clone()),
    };
    swap(&mut bin.name, name);
    swap(&mut bin.parent, parent);
    Ok(inverse)
}

/// What `set_media` sets of the facts of the picture of media, each where it is given.
#[derive(Clone, Copy)]
struct PictureFacts {
    still: Option<bool>,
    width: Option<u32>,
    height: Option<u32>,
    rotation: Option<i16>,
    mirror: Option<bool>,
}

impl PictureFacts {
    /// Whether it sets anything.
    fn any(&self) -> bool {
        self.still.is_some()
            || self.width.is_some()
            || self.height.is_some()
            || self.rotation.is_some()
            || self.mirror.is_some()
    }
}

#[allow(clippy::option_option, reason = "left out and null are told apart")]
fn set_media(
    project: &mut Project,
    id: &str,
    name: Option<String>,
    bin: Option<Option<Id>>,
    (mark_in, mark_out): (Option<Option<Time>>, Option<Option<Time>>),
    picture: PictureFacts,
) -> Result<Op, OpError> {
    let at = project
        .media
        .iter()
        .position(|m| m.id == id)
        .ok_or_else(|| missing("media", id))?;
    let old = &project.media[at];
    let mut new = old.clone();
    swap(&mut new.name, name.clone());
    swap(&mut new.bin, bin.clone());
    swap(&mut new.mark_in, mark_in);
    swap(&mut new.mark_out, mark_out);
    // The settings are checked in the order that they are written in, so that one that is wrong
    // is told of whatever else is set with it.
    if let Some(bin) = &new.bin {
        bin_at(project, bin)?;
    }
    check_marks(&new)?;
    if picture.any() {
        let has_audio = new.facts.audio.is_some();
        let video = new.facts.video.as_mut().ok_or_else(|| OpError::NoStream {
            media: id.into(),
            kind: TrackKind::Video,
        })?;
        let before = video.clone();
        if let Some(still) = picture.still {
            if video.still != still {
                video.still = still;
                if still && has_audio {
                    return Err(range("still"));
                }
            }
        }
        if let Some(width) = picture.width {
            if width == 0 {
                return Err(range("media_width"));
            }
            video.width = width;
        }
        if let Some(height) = picture.height {
            if height == 0 {
                return Err(range("media_height"));
            }
            video.height = height;
        }
        if let Some(rotation) = picture.rotation {
            if !matches!(rotation, 0 | 90 | 180 | 270) {
                return Err(range("rotation"));
            }
            video.rotation = rotation;
        }
        if let Some(mirror) = picture.mirror {
            video.mirror = mirror;
        }
        if *video != before {
            // The clips and transitions of the media, and the photos of it, whose frames are
            // in its pixels, are checked again as they would be.
            let mut checked = project.clone();
            checked.media[at] = new.clone();
            checked.validate().map_err(|invalid| invalid.error)?;
        }
    }
    let video = old.facts.video.as_ref();
    let inverse = Op::SetMedia {
        id: id.into(),
        still: picture.still.and(video.map(|video| video.still)),
        width: picture.width.and(video.map(|video| video.width)),
        height: picture.height.and(video.map(|video| video.height)),
        rotation: picture.rotation.and(video.map(|video| video.rotation)),
        mirror: picture.mirror.and(video.map(|video| video.mirror)),
        name: name.map(|_| old.name.clone()),
        bin: bin.map(|_| old.bin.clone()),
        mark_in: mark_in.map(|_| old.mark_in),
        mark_out: mark_out.map(|_| old.mark_out),
    };
    project.media[at] = new;
    Ok(inverse)
}

fn add_transition(
    project: &mut Project,
    timeline_id: &str,
    track_id: &str,
    mut transition: Transition,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let timeline = &project.timelines[t];
    let r = track_at(timeline, track_id)?;
    let track = &timeline.tracks[r];
    let held = |id: &str| {
        tracks_of(project)
            .flat_map(|r| &r.transitions)
            .any(|x| x.id == id)
    };
    let mut counter = Counter::of(project);
    if transition.id.is_empty() {
        transition.id = counter.make('x', held)?;
    } else if held(&transition.id) {
        return Err(taken("transition", &transition.id));
    } else {
        counter.check(&transition.id)?;
    }
    if track.kind == TrackKind::Subtitle {
        return Err(OpError::WrongTrack {
            what: "transition",
            kind: track.kind,
        });
    }
    let mut beside = Track::clone(track);
    beside.transitions.push(transition.clone());
    order(&mut beside);
    check_transitions(project, timeline.rate, &beside)?;
    let id = transition.id.clone();
    project.timelines[t].tracks[r].transitions = beside.transitions;
    project.next_id = counter.next;
    Ok(Op::RemoveTransition {
        timeline: timeline_id.into(),
        id,
    })
}

fn remove_transition(project: &mut Project, timeline_id: &str, id: &str) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let (r, at) = transition_at(&project.timelines[t], id)?;
    let track = &mut project.timelines[t].tracks[r];
    let transition = track.transitions.remove(at);
    Ok(Op::AddTransition {
        timeline: timeline_id.into(),
        track: track.id.clone(),
        transition,
    })
}

/// The settings of a transition that a [`Op::SetTransition`] sets.
#[derive(Clone, Copy)]
#[allow(clippy::option_option, reason = "left out and null are told apart")]
struct TransitionSettings {
    kind: Option<TransitionKind>,
    length: Option<i64>,
    align: Option<Alignment>,
    fade_in_level_db: Option<CrossfadeLevel>,
    fade_out_level_db: Option<CrossfadeLevel>,
    smooth: Option<Option<crate::motion::SmoothCut>>,
}

fn set_transition(
    project: &mut Project,
    timeline_id: &str,
    id: &str,
    set: TransitionSettings,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let timeline = &project.timelines[t];
    let (r, at) = transition_at(timeline, id)?;
    let old = &timeline.tracks[r].transitions[at];
    let mut beside = Track::clone(&timeline.tracks[r]);
    let new = &mut beside.transitions[at];
    swap(&mut new.kind, set.kind);
    swap(&mut new.length, set.length);
    swap(&mut new.align, set.align);
    swap(&mut new.fade_in_level_db, set.fade_in_level_db);
    swap(&mut new.fade_out_level_db, set.fade_out_level_db);
    swap(&mut new.smooth, set.smooth);
    check_transitions(project, timeline.rate, &beside)?;
    let inverse = Op::SetTransition {
        timeline: timeline_id.into(),
        id: id.into(),
        kind: set.kind.map(|_| old.kind),
        length: set.length.map(|_| old.length),
        align: set.align.map(|_| old.align),
        fade_in_level_db: set.fade_in_level_db.map(|_| old.fade_in_level_db),
        fade_out_level_db: set.fade_out_level_db.map(|_| old.fade_out_level_db),
        smooth: set.smooth.map(|_| old.smooth),
    };
    project.timelines[t].tracks[r].transitions = beside.transitions;
    Ok(inverse)
}

fn add_cue(
    project: &mut Project,
    timeline_id: &str,
    track_id: &str,
    mut cue: Cue,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let timeline = &project.timelines[t];
    let r = track_at(timeline, track_id)?;
    let track = &timeline.tracks[r];
    let held = |id: &str| tracks_of(project).flat_map(|r| &r.cues).any(|q| q.id == id);
    let mut counter = Counter::of(project);
    if cue.id.is_empty() {
        cue.id = counter.make('q', held)?;
    } else if held(&cue.id) {
        return Err(taken("cue", &cue.id));
    } else {
        counter.check(&cue.id)?;
    }
    if track.kind != TrackKind::Subtitle {
        return Err(OpError::WrongTrack {
            what: "cue",
            kind: track.kind,
        });
    }
    check_cue(&cue)?;
    cue_room(&track.cues, &cue)?;
    let id = cue.id.clone();
    put_cue(&mut project.timelines[t].tracks[r].cues, cue);
    project.next_id = counter.next;
    Ok(Op::RemoveCue {
        timeline: timeline_id.into(),
        id,
    })
}

fn remove_cue(project: &mut Project, timeline_id: &str, id: &str) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let (r, at) = cue_at(&project.timelines[t], id)?;
    let track = &mut project.timelines[t].tracks[r];
    let cue = track.cues.remove(at);
    Ok(Op::AddCue {
        timeline: timeline_id.into(),
        track: track.id.clone(),
        cue,
    })
}

fn set_cue(
    project: &mut Project,
    timeline_id: &str,
    id: &str,
    (start, length, text): (Option<i64>, Option<i64>, Option<String>),
    words: Option<Vec<crate::captions::CueWord>>,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let (r, at) = cue_at(&project.timelines[t], id)?;
    let cues = &project.timelines[t].tracks[r].cues;
    let old = &cues[at];
    let mut new = old.clone();
    swap(&mut new.start, start);
    swap(&mut new.length, length);
    swap(&mut new.text, text.clone());
    // Its place or its text given without its words takes them away.
    let touches = start.is_some() || length.is_some() || text.is_some();
    let (words, words_back) = video_ai::cue_words(&old.words, words, touches);
    new.words = words;
    check_cue(&new)?;
    cue_room(cues, &new)?;
    let inverse = Op::SetCue {
        timeline: timeline_id.into(),
        id: id.into(),
        start: start.map(|_| old.start),
        length: length.map(|_| old.length),
        text: text.map(|_| old.text.clone()),
        words: words_back,
    };
    let cues = &mut project.timelines[t].tracks[r].cues;
    cues.remove(at);
    put_cue(cues, new);
    Ok(inverse)
}

/// Check that a subtitle is shown on no frame that one of `cues`, other than itself, is shown
/// on.
fn cue_room(cues: &[Cue], cue: &Cue) -> Result<(), OpError> {
    let end = |q: &Cue| i128::from(q.start) + i128::from(q.length);
    match cues.iter().find(|q| {
        q.id != cue.id && i128::from(q.start) < end(cue) && i128::from(cue.start) < end(q)
    }) {
        Some(other) => Err(OpError::CueOverlap {
            with: other.id.clone(),
        }),
        None => Ok(()),
    }
}

/// Put a subtitle among the subtitles of a track, in the order of their start.
fn put_cue(cues: &mut Vec<Cue>, cue: Cue) {
    let at = cues.partition_point(|q| q.start < cue.start);
    cues.insert(at, cue);
}

/// Check that a language is one that a track of `kind` may have: none for a track of picture or
/// sound, and a short tag of BCP 47 or none for one of subtitles.
fn check_language(kind: TrackKind, language: &str) -> Result<(), OpError> {
    if kind == TrackKind::Subtitle {
        if is_language(language) {
            Ok(())
        } else {
            Err(range("language"))
        }
    } else if language.is_empty() {
        Ok(())
    } else {
        Err(OpError::WrongTrack {
            what: "language",
            kind,
        })
    }
}

/// Check that no transition of a track is at one of its clips.
fn unattached(track: &Track, clip: &str) -> Result<(), OpError> {
    match track
        .transitions
        .iter()
        .find(|x| x.left == clip || x.right == clip)
    {
        Some(x) => Err(OpError::HasTransition {
            transition: x.id.clone(),
        }),
        None => Ok(()),
    }
}

/// The numbers that the engine makes ids with, while an operation is checked. They are written
/// back to the project only once the operation is applied.
struct Counter {
    /// What `next_id` will be.
    next: u64,
}

impl Counter {
    fn of(project: &Project) -> Self {
        Self {
            next: project.next_id,
        }
    }

    /// Check an id that a thing is given: one that starts with `$` is refused, and one of the
    /// shape of the ids that the engine makes is refused if its number is one that the engine
    /// has not made yet.
    fn check(&self, id: &str) -> Result<(), OpError> {
        if id.starts_with('$') {
            return Err(OpError::Dollar { id: id.into() });
        }
        match engine_number(id) {
            Some(number) if number >= self.next => Err(OpError::Reserved { id: id.into() }),
            _ => Ok(()),
        }
    }

    /// Make an id of `letter` and the next number with which it is not `held`.
    fn make(&mut self, letter: char, held: impl Fn(&str) -> bool) -> Result<Id, OpError> {
        loop {
            let number = self.next;
            if number >= LARGEST_COUNT {
                return Err(OpError::IdsExhausted);
            }
            self.next = number + 1;
            let id = format!("{letter}{number}");
            if !held(&id) {
                return Ok(id);
            }
        }
    }
}

/// Check the group that a clip is put in, or make a new one for it where it is empty. `held`
/// tells whether there is a group of an id: it is asked only where a group is made, so that a
/// clip that is put in no group, or in one that is named, looks at no other clip for it.
fn link(
    counter: &mut Counter,
    link: &mut Option<Id>,
    held: impl Fn(&str) -> bool,
) -> Result<(), OpError> {
    match link {
        Some(group) if group.is_empty() => {
            *group = counter.make('g', held)?;
            Ok(())
        }
        Some(group) => counter.check(group),
        None => Ok(()),
    }
}

/// The number in an id that is `letter` and then a number written without a leading 0.
fn number_in(id: &str, letter: char) -> Option<u64> {
    let digits = id.strip_prefix(letter)?;
    let plain = !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'));
    if plain {
        digits.parse().ok()
    } else {
        None
    }
}

/// The number of an id that the engine could make: one of the letters of [`NUMBERED`], and a
/// number below [`LARGEST`] written without a leading 0.
fn engine_number(id: &str) -> Option<u64> {
    NUMBERED
        .iter()
        .find_map(|&letter| number_in(id, letter))
        .filter(|&number| number < LARGEST_COUNT)
}

/// The ids of the things of a project and of the tracks that are added to it, that the things
/// that are added are named apart from.
struct Claims {
    clips: HashSet<Id>,
    transitions: HashSet<Id>,
    cues: HashSet<Id>,
    groups: HashSet<Id>,
}

/// Check the ids that tracks to be added to a timeline, which has `existing` tracks, are given,
/// and those of the things on them. Gives the ids of the things of the project with those of
/// the things of `tracks`.
fn claim(
    project: &Project,
    counter: &Counter,
    existing: &[Shared<Track>],
    tracks: &[Shared<Track>],
) -> Result<Claims, OpError> {
    let mut track_ids: HashSet<&str> = existing.iter().map(|r| r.id.as_str()).collect();
    let mut claims = Claims {
        clips: clips_of(project).map(|c| c.id.clone()).collect(),
        transitions: tracks_of(project)
            .flat_map(|r| &r.transitions)
            .map(|x| x.id.clone())
            .collect(),
        cues: tracks_of(project)
            .flat_map(|r| &r.cues)
            .map(|q| q.id.clone())
            .collect(),
        groups: links_of(project),
    };
    let fresh = |what, id: &Id, held: &mut HashSet<Id>| {
        if id.is_empty() {
            return Ok(());
        }
        if !held.insert(id.clone()) {
            return Err(taken(what, id));
        }
        counter.check(id)
    };
    for track in tracks {
        if !track.id.is_empty() {
            if !track_ids.insert(&track.id) {
                return Err(taken("track", &track.id));
            }
            counter.check(&track.id)?;
        }
        for clip in &track.clips {
            fresh("clip", &clip.id, &mut claims.clips)?;
            if let Some(group) = clip.link.as_ref().filter(|group| !group.is_empty()) {
                counter.check(group)?;
                claims.groups.insert(group.clone());
            }
            grade::check_ids(counter, &clip.grade)?;
            if let Some(composition) = &clip.fusion {
                fusion::check_ids(counter, composition)?;
            }
        }
        for transition in &track.transitions {
            fresh("transition", &transition.id, &mut claims.transitions)?;
        }
        for cue in &track.cues {
            fresh("cue", &cue.id, &mut claims.cues)?;
        }
    }
    Ok(claims)
}

/// Give an id to each track of `tracks` and each thing on them that has none, and a new group to
/// each clip with an empty one, in the order of the lists: a track, then its clips (each with
/// its markers), its transitions and its subtitles, then the next track.
fn name(
    counter: &mut Counter,
    claims: &mut Claims,
    existing: &[Shared<Track>],
    tracks: &mut [Shared<Track>],
) -> Result<(), OpError> {
    fn give(
        counter: &mut Counter,
        letter: char,
        id: &mut Id,
        held: &mut HashSet<Id>,
    ) -> Result<(), OpError> {
        if id.is_empty() {
            *id = counter.make(letter, |id| held.contains(id))?;
            held.insert(id.clone());
        }
        Ok(())
    }
    for at in 0..tracks.len() {
        if tracks[at].id.is_empty() {
            let ids = existing.iter().chain(tracks.iter()).map(|r| r.id.as_str());
            tracks[at].id = track_id(tracks[at].kind, ids)?;
        }
        let track = &mut tracks[at];
        for clip in &mut track.clips {
            give(counter, 'c', &mut clip.id, &mut claims.clips)?;
            if let Some(group) = &mut clip.link {
                give(counter, 'g', group, &mut claims.groups)?;
            }
            marking::name(counter, &mut clip.markers)?;
        }
        for transition in &mut track.transitions {
            give(counter, 'x', &mut transition.id, &mut claims.transitions)?;
        }
        for cue in &mut track.cues {
            give(counter, 'q', &mut cue.id, &mut claims.cues)?;
        }
    }
    Ok(())
}

/// The id of a new track of `kind` in a timeline whose tracks have `ids`: its letter, and one
/// above the highest number of an id of that letter.
fn track_id<'a>(kind: TrackKind, ids: impl Iterator<Item = &'a str>) -> Result<Id, OpError> {
    let letter = match kind {
        TrackKind::Video => 'V',
        TrackKind::Audio => 'A',
        TrackKind::Subtitle => 'S',
    };
    let highest = ids
        .filter_map(|id| number_in(id, letter))
        .max()
        .unwrap_or(0);
    let number = highest.checked_add(1).ok_or(OpError::IdsExhausted)?;
    Ok(format!("{letter}{number}"))
}

/// Check tracks to be added to a timeline of `rate`, and put the things of each in order.
fn check_tracks(
    project: &Project,
    rate: Rate,
    tracks: &mut [Shared<Track>],
) -> Result<(), OpError> {
    for track in tracks {
        order(track);
        check_track(project, rate, track)?;
    }
    Ok(())
}

/// The tracks of subtitles among `tracks` that are shown: enabled.
fn shown_subtitles(tracks: &[Shared<Track>]) -> impl Iterator<Item = &Track> {
    tracks
        .iter()
        .map(|r| &**r)
        .filter(|r| r.kind == TrackKind::Subtitle && r.enabled)
}

/// Check that at most one of the tracks of subtitles of a timeline is shown. Otherwise give the
/// second that is, and why it is refused: the first is shown.
fn one_shown(tracks: &[Shared<Track>]) -> Result<(), (&Track, OpError)> {
    let mut shown = shown_subtitles(tracks);
    match (shown.next(), shown.next()) {
        (Some(first), Some(second)) => Err((
            second,
            OpError::SubtitleShown {
                track: first.id.clone(),
            },
        )),
        _ => Ok(()),
    }
}

/// Put the clips of a track in the order of their start, its transitions in the order of their
/// cuts, its subtitles in the order of their start, the markers of its clips in the order of
/// their places, and the links of the grades and of the compositions of its clips in the order
/// of the inputs that they go into.
fn order(track: &mut Track) {
    track.clips.sort_by_key(|c| c.start);
    for clip in &mut track.clips {
        // A clip already in order is not touched, so that it stays shared with the project
        // that it was copied from.
        if clip_in_order(clip) {
            continue;
        }
        crate::marker::order(&mut clip.markers);
        clip.grade.sort_links();
        if let Some(composition) = &mut clip.fusion {
            composition.sort_links();
        }
    }
    let starts: HashMap<&str, i64> = track
        .clips
        .iter()
        .map(|c| (c.id.as_str(), c.start))
        .collect();
    track
        .transitions
        .sort_by_key(|x| starts.get(x.right.as_str()).copied().unwrap_or(i64::MAX));
    track.cues.sort_by_key(|q| q.start);
}

/// Whether the markers of a clip, and the links of its grade and of its composition, are in the
/// order that [`order`] puts them in: then sorting them would change nothing.
fn clip_in_order(clip: &Clip) -> bool {
    clip.markers.is_sorted_by_key(|marker| marker.at)
        && clip.grade.links_in_order()
        && clip
            .fusion
            .as_ref()
            .is_none_or(crate::fusion::Composition::links_in_order)
}

/// Check a track whose things are in order, on a timeline of `rate`: what it holds, its clips,
/// its transitions and its subtitles.
fn check_track(project: &Project, rate: Rate, track: &Track) -> Result<(), OpError> {
    check_track_in(MediaById::looked_for(project), rate, track, false)
}

/// Check a track as [`check_track`] does, its media found as `media` finds it. Where
/// `clips_checked`, each of its clips was checked already as a clip of this project on a track
/// of its kind at `rate` ([`check_clip_in`]) and found right, and is not checked again: what
/// is found of the track is the same, since a clip that was right is right.
fn check_track_in(
    media: MediaById<'_>,
    rate: Rate,
    track: &Track,
    clips_checked: bool,
) -> Result<(), OpError> {
    let kind = track.kind;
    let wrong = |what| Err(OpError::WrongTrack { what, kind });
    if kind == TrackKind::Subtitle {
        if !track.clips.is_empty() {
            return wrong("clip");
        }
        if !track.transitions.is_empty() {
            return wrong("transition");
        }
    } else if !track.cues.is_empty() {
        return wrong("cue");
    }
    check_language(kind, &track.language)?;
    track.check_ai()?;
    if !clips_checked {
        for clip in &track.clips {
            check_clip_in(media, rate, kind, clip)?;
        }
    }
    audio::check_track(track)?;
    if let Some(pair) = track.clips.windows(2).find(|p| overlap(&p[0], &p[1])) {
        return Err(OpError::Overlap {
            with: pair[0].id.clone(),
        });
    }
    check_transitions_in(media, rate, track)?;
    check_cues(track)
}

/// How the checks of a clip find the media of a project by its id: by looking through the
/// media for it, as an operation that checks a clip or a track does; or, where every clip of a
/// project is checked at once ([`Project::validate`]), in a table of the media made once for
/// them all. Both find the same: of two media of one id, the first.
#[derive(Clone, Copy)]
struct MediaById<'a> {
    project: &'a Project,
    table: Option<&'a HashMap<&'a str, &'a Media>>,
}

impl<'a> MediaById<'a> {
    /// The media of `project`, each looked for among them all.
    fn looked_for(project: &'a Project) -> Self {
        Self {
            project,
            table: None,
        }
    }

    /// The media of `project`, each found in `table`, the table of them ([`media_table`]).
    fn tabled(project: &'a Project, table: &'a HashMap<&'a str, &'a Media>) -> Self {
        Self {
            project,
            table: Some(table),
        }
    }

    /// The media of the project with id `id`.
    fn find(self, id: &str) -> Option<&'a Media> {
        if let Some(table) = self.table {
            table.get(id).copied()
        } else {
            self.project.media.iter().find(|m| m.id == id).map(|m| &**m)
        }
    }
}

/// The media of a list by its id: of two of one id, the first.
fn media_table(media: &[Shared<Media>]) -> HashMap<&str, &Media> {
    let mut table = HashMap::with_capacity(media.len());
    for each in media {
        table.entry(each.id.as_str()).or_insert(&**each);
    }
    table
}

/// Whether a tag is empty or a short tag of BCP 47: a language of 2 or 3 letters, and then
/// subtags of 1 to 8 letters and digits, each after a `-`, in at most 35 characters.
fn is_language(tag: &str) -> bool {
    if tag.is_empty() {
        return true;
    }
    let mut parts = tag.split('-');
    let language = parts.next().unwrap_or_default();
    tag.len() <= 35
        && (2..=3).contains(&language.len())
        && language.bytes().all(|b| b.is_ascii_alphabetic())
        && parts.all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
        })
}

/// Check a clip as it would be on a track of `kind`, in a timeline of `rate`, but for the
/// transitions at it.
fn check_clip(project: &Project, rate: Rate, kind: TrackKind, clip: &Clip) -> Result<(), OpError> {
    check_clip_in(MediaById::looked_for(project), rate, kind, clip)
}

/// Check a clip as [`check_clip`] does, as a clip of the project of `found`, its media found as
/// `found` finds it.
#[allow(
    clippy::too_many_lines,
    reason = "a check for each thing of a clip, and for each kind of what it is cut from"
)]
fn check_clip_in(
    found: MediaById<'_>,
    rate: Rate,
    kind: TrackKind,
    clip: &Clip,
) -> Result<(), OpError> {
    let project = found.project;
    check_rate(rate)?;
    let media = match &clip.source {
        Source::Media { media, .. } => {
            Some(found.find(media).ok_or_else(|| missing("media", media))?)
        }
        _ => None,
    };
    within("start", clip.start.into())?;
    within("length", clip.length.into())?;
    within("end", end_of(clip))?;
    within("fade_in", clip.fade_in.into())?;
    within("fade_out", clip.fade_out.into())?;
    if let Some(time) = clip.source_in() {
        within("source_in", time.ticks.into())?;
    }
    if clip.start < 0 {
        return Err(OpError::OutOfTimeline { start: clip.start });
    }
    if let (Some(media), Some(time)) = (media, clip.source_in()) {
        let media_scale = media.facts.duration.scale;
        if time.scale == 0 || time.scale != media_scale {
            return Err(OpError::Scale {
                scale: time.scale,
                media_scale,
            });
        }
    }
    if clip.length <= 0 {
        return Err(match media {
            Some(media) => OpError::OutOfSource {
                media: media.id.clone(),
                why: "length",
            },
            None => range("length"),
        });
    }
    // What it is cut from: its media, or the track of another timeline as that timeline is
    // now, which lasts and so may be played along speed points as media is.
    let footage = match media {
        Some(media) => Some(Footage::of_media(media)),
        None if clip.nested().is_some() => footage(project, clip),
        None => None,
    };
    check_settings_of(clip, footage.as_ref())?;
    audio::check_clip(clip, rate)?;
    match (&clip.source, media) {
        (Source::Media { .. }, Some(media)) => {
            if let Err(why) = in_source(&Footage::of_media(media), rate, clip, 0, 0) {
                return Err(OpError::OutOfSource {
                    media: media.id.clone(),
                    why,
                });
            }
            let has = match kind {
                TrackKind::Video => media.facts.video.is_some(),
                TrackKind::Audio => media.facts.audio.is_some(),
                TrackKind::Subtitle => return Err(OpError::WrongTrack { what: "clip", kind }),
            };
            if !has {
                return Err(OpError::NoStream {
                    media: media.id.clone(),
                    kind,
                });
            }
        }
        (Source::Title { text, style }, _) => {
            if kind != TrackKind::Video {
                return Err(OpError::WrongTrack {
                    what: "title",
                    kind,
                });
            }
            if text.chars().count() > LONGEST_TEXT {
                return Err(range("text"));
            }
            style.check(text)?;
        }
        (Source::Color { .. }, _) => {
            if kind != TrackKind::Video {
                return Err(OpError::WrongTrack {
                    what: "color",
                    kind,
                });
            }
        }
        (
            Source::Nested {
                timeline,
                track,
                source_in,
            },
            _,
        ) => {
            let named = (timeline.as_str(), track.as_str());
            check_nested(project, rate, kind, clip, named, *source_in)?;
        }
        (Source::Media { .. }, None) => unreachable!("the media of a clip was found above"),
    }
    clip.grade.check()?;
    crate::grade::check_off_photos(&clip.grade)?;
    fusion::check_of(kind, clip)?;
    stabilizing::check_of(kind, clip)?;
    marking::check_of(clip)?;
    crate::ai::check_clip(&clip.ai, kind == TrackKind::Video)?;
    match &clip.group {
        Some(group) if !project.groups.iter().any(|k| k.id == *group) => {
            Err(missing("group", group))
        }
        _ => Ok(()),
    }
}

/// Check what a clip of a track of `kind`, on a timeline of `rate`, is cut from where that is
/// `track` of the other timeline `timeline`, from `source_in` ([`Source::Nested`]): the
/// timeline and its track are there, the track is of the kind of the track of the clip, which
/// is of picture or of sound, the place where the clip begins counts the frames of that
/// timeline in parts ([`crate::footage::nested_scale`]), and the clip shows nothing from
/// before the first frame of that timeline. How long that timeline is now is not looked at, so
/// that a project is read as it was written after that timeline was made shorter: past its end
/// the clip shows nothing.
///
/// That the other timeline does not show the timeline of the clip is checked where the
/// timeline of the clip is known ([`not_inside_itself`]).
fn check_nested(
    project: &Project,
    rate: Rate,
    kind: TrackKind,
    clip: &Clip,
    (timeline, track): (&str, &str),
    source_in: Time,
) -> Result<(), OpError> {
    if kind == TrackKind::Subtitle {
        return Err(OpError::WrongTrack { what: "clip", kind });
    }
    let other = project
        .timelines
        .iter()
        .find(|t| t.id == timeline)
        .ok_or_else(|| missing("timeline", timeline))?;
    multicam::cut_from_multicam(other, clip)?;
    let named = other
        .tracks
        .iter()
        .find(|r| r.id == track)
        .ok_or_else(|| missing("track", track))?;
    if named.kind != kind {
        let what = match named.kind {
            TrackKind::Video => "clip of a video track",
            TrackKind::Audio => "clip of an audio track",
            TrackKind::Subtitle => "clip of a subtitle track",
        };
        return Err(OpError::WrongTrack { what, kind });
    }
    // The place where it begins counts the frames of that timeline in parts, so that each of
    // its frames is a whole number of ticks.
    let Some(scale) = nested_scale(other.rate) else {
        return Err(range("source_in"));
    };
    if source_in.scale != scale {
        return Err(OpError::Scale {
            scale: source_in.scale,
            media_scale: scale,
        });
    }
    // What it shows at its speed, or along its speed points, from where it begins.
    let Some(shown) = span::shown(clip, 0, 0, rate, source_in.scale) else {
        return Err(range("source_in"));
    };
    if i128::from(source_in.ticks) + i128::from(shown.first) < 0 {
        return Err(range("source_in"));
    }
    Ok(())
}

/// Check that `clip`, as a clip of timeline `owner` of `project`, does not show that timeline
/// inside itself: where it is cut from a track of another timeline ([`Source::Nested`]), that
/// timeline is not `owner`, and no clip of it is cut from `owner` in turn, however many
/// timelines lie between. Any other clip passes. The clips of every track of a timeline on
/// the way are followed, and not those of the track named alone: a timeline that shows
/// another in any of its tracks is not shown by that other.
fn not_inside_itself(project: &Project, owner: &str, clip: &Clip) -> Result<(), OpError> {
    let Some((first, _)) = clip.nested() else {
        return Ok(());
    };
    // One level only: a multicam clip holds no clip of another timeline.
    let owned_by = project.timelines.iter().find(|t| t.id == owner);
    multicam::one_level(owned_by.map(|t| &**t), clip)?;
    let mut seen: HashSet<&str> = HashSet::new();
    let mut ahead = vec![first.as_str()];
    while let Some(id) = ahead.pop() {
        if id == owner {
            return Err(OpError::Nested {
                clip: clip.id.clone(),
                timeline: owner.into(),
            });
        }
        if !seen.insert(id) {
            continue;
        }
        let Some(timeline) = project.timelines.iter().find(|t| t.id == id) else {
            continue;
        };
        let inner = timeline.tracks.iter().flat_map(|track| &track.clips);
        ahead.extend(inner.filter_map(|c| c.nested().map(|(deeper, _)| deeper.as_str())));
    }
    Ok(())
}

/// Whether a clip is cut from what lasts, in the project ([`Footage::lasts`]): not a title or
/// a colour, and not a still. Only such a clip has speed points.
pub(crate) fn lasts(project: &Project, clip: &Clip) -> bool {
    footage(project, clip).is_some_and(|footage| footage.lasts())
}

/// Check how a clip that lasts at least a frame is played: its speed, its speed points, as
/// those of a clip that is cut from `footage` or from nothing, its transform, gain, pan, fades
/// and group.
fn check_settings_of(clip: &Clip, footage: Option<&Footage>) -> Result<(), OpError> {
    let speed = clip.speed;
    let (num, den) = (u64::from(speed.num), u64::from(speed.den));
    if num * 100 < den || num > den * 100 {
        return Err(range("speed"));
    }
    if let Some(retime) = &clip.retime {
        // Only what lasts is played along them: not a title, a colour or a still.
        if !footage.is_some_and(Footage::lasts) {
            return Err(range("retime_source"));
        }
        // They say how the clip plays, and its speed says nothing beside them.
        if speed != Speed::ONE || clip.reverse {
            return Err(range("retime_speed"));
        }
        retime.check(clip.length)?;
        // One speed is kept in one way only: as the speed of the clip.
        if retime.as_constant().is_some() {
            return Err(range("retime_constant"));
        }
    }
    clip.transform.check()?;
    clip.crop.check()?;
    if !clip.gain_db.is_valid(|v| (-96.0..=24.0).contains(&v)) {
        return Err(range("gain_db"));
    }
    if !clip.pan.is_valid(|v| (-1.0..=1.0).contains(&v)) {
        return Err(range("pan"));
    }
    let fades = i128::from(clip.fade_in) + i128::from(clip.fade_out);
    if clip.fade_in < 0 || clip.fade_out < 0 || fades > i128::from(clip.length) {
        return Err(range("fade"));
    }
    match &clip.link {
        Some(group) if group.is_empty() => Err(OpError::NoId),
        Some(group) if group.starts_with('$') => Err(OpError::Dollar { id: group.clone() }),
        _ => Ok(()),
    }
}

/// Check that what a clip that is cut from `footage` shows lies inside it, with `before`
/// frames more before its start and `after` more after its end, as a transition shows them; or
/// say which way it is out of it, as [`OpError::OutOfSource`] does.
pub(crate) fn in_source(
    footage: &Footage,
    rate: Rate,
    clip: &Clip,
    before: i64,
    after: i64,
) -> Result<(), &'static str> {
    if !footage.lasts() {
        return Ok(());
    }
    let Some(source_in) = clip.source_in() else {
        return Ok(());
    };
    // What it shows at its speed, or along its speed points: those that are not of the clip
    // show nothing that could lie inside its media.
    let Some(shown) = span::shown(clip, before, after, rate, source_in.scale) else {
        return Err("past_end");
    };
    let begins = i128::from(source_in.ticks);
    let first = begins + i128::from(shown.first);
    let end = begins + i128::from(shown.end);
    let last = begins + i128::from(shown.last);
    let duration = i128::from(footage.duration.ticks);
    if first < 0 {
        Err("before_start")
    } else if end > duration || last >= duration {
        Err("past_end")
    } else {
        Ok(())
    }
}

/// Check the transitions of a track whose clips are in order and checked, on a timeline of
/// `rate`.
fn check_transitions(project: &Project, rate: Rate, track: &Track) -> Result<(), OpError> {
    check_transitions_in(MediaById::looked_for(project), rate, track)
}

/// Check the transitions of a track as [`check_transitions`] does, the media of its clips
/// found as `found` finds it.
fn check_transitions_in(found: MediaById<'_>, rate: Rate, track: &Track) -> Result<(), OpError> {
    let clips: HashMap<&str, &Clip> = track.clips.iter().map(|c| (c.id.as_str(), &**c)).collect();
    // For each clip, the frames that the transitions at it need beyond its start and end, and
    // those that they cover of it there.
    let mut beyond: HashMap<&str, (i64, i64)> = HashMap::new();
    let mut covered: HashMap<&str, (i64, i64)> = HashMap::new();
    let mut cuts: HashMap<&str, &str> = HashMap::new();
    for transition in &track.transitions {
        within("length", transition.length.into())?;
        if transition.length < 1 {
            return Err(range("length"));
        }
        let fits = match transition.kind {
            TransitionKind::Crossfade => track.kind == TrackKind::Audio,
            _ => track.kind == TrackKind::Video,
        };
        if !fits {
            return Err(OpError::WrongTrack {
                what: kind_name(transition.kind),
                kind: track.kind,
            });
        }
        transition.check_smooth()?;
        let level = audio::CrossfadeLevel::Zero;
        if transition.kind != TransitionKind::Crossfade
            && (transition.fade_in_level_db, transition.fade_out_level_db) != (level, level)
        {
            return Err(range("level"));
        }
        let find = |id: &str| clips.get(id).copied().ok_or_else(|| missing("clip", id));
        let (left, right) = (find(&transition.left)?, find(&transition.right)?);
        if left.end() != right.start {
            return Err(OpError::NotAdjacent {
                left: left.id.clone(),
                right: right.id.clone(),
            });
        }
        if let Some(with) = cuts.insert(&left.id, &transition.id) {
            return Err(OpError::CutTaken { with: with.into() });
        }
        let fades = |clip: &Clip, edge| OpError::FadeAtTransition {
            clip: clip.id.clone(),
            edge,
        };
        let sounds = |fade: &Option<audio::AudioFade>| fade.is_some_and(|f| f.length.ticks != 0);
        if left.fade_out != 0 || sounds(&left.audio_fade_out) {
            return Err(fades(left, "out"));
        }
        if right.fade_in != 0 || sounds(&right.audio_fade_in) {
            return Err(fades(right, "in"));
        }
        let (after_left, before_right) = transition.handles();
        beyond.entry(&left.id).or_default().1 = after_left;
        beyond.entry(&right.id).or_default().0 = before_right;
        covered.entry(&left.id).or_default().1 = before_right;
        covered.entry(&right.id).or_default().0 = after_left;
    }
    for transition in &track.transitions {
        for id in [&transition.left, &transition.right] {
            let (start, end) = covered[id.as_str()];
            let clip = clips[id.as_str()];
            if i128::from(start) + i128::from(end) > i128::from(clip.length) {
                return Err(OpError::TooLong {
                    transition: transition.id.clone(),
                    clip: id.clone(),
                });
            }
        }
    }
    for clip in &track.clips {
        let (Some(&(before, after)), Some(media)) = (beyond.get(clip.id.as_str()), clip.media())
        else {
            continue;
        };
        let media = found.find(media).ok_or_else(|| missing("media", media))?;
        if in_source(&Footage::of_media(media), rate, clip, before, after).is_err() {
            return Err(OpError::OutOfSource {
                media: media.id.clone(),
                why: "handles",
            });
        }
    }
    Ok(())
}

/// What a kind of transition is called in an error.
fn kind_name(kind: TransitionKind) -> &'static str {
    match kind {
        TransitionKind::Dissolve => "dissolve",
        TransitionKind::DipBlack => "dip_black",
        TransitionKind::DipWhite => "dip_white",
        TransitionKind::Crossfade => "crossfade",
        TransitionKind::SmoothCut => "smooth_cut",
    }
}

/// Check the subtitles of a track, which are in the order of their start.
fn check_cues(track: &Track) -> Result<(), OpError> {
    for cue in &track.cues {
        check_cue(cue)?;
    }
    if let Some(pair) = track
        .cues
        .windows(2)
        .find(|p| p[1].start < p[0].start.saturating_add(p[0].length))
    {
        return Err(OpError::CueOverlap {
            with: pair[0].id.clone(),
        });
    }
    Ok(())
}

/// Check a subtitle as it would be on a track.
fn check_cue(cue: &Cue) -> Result<(), OpError> {
    within("start", cue.start.into())?;
    within("length", cue.length.into())?;
    within("end", i128::from(cue.start) + i128::from(cue.length))?;
    if cue.start < 0 {
        return Err(range("start"));
    }
    if cue.length < 1 {
        return Err(range("length"));
    }
    if cue.text.is_empty() || cue.text.chars().count() > LONGEST_TEXT {
        return Err(range("text"));
    }
    crate::captions::check_words(&cue.words, &cue.text, cue.length)
}

/// Check that a clip covers no frame that one of `clips`, other than itself, covers.
///
/// The clips are those of a track: in the order of their start, each lasting a frame at least
/// and none covering a frame of another, as [`put`] and the checks of a track keep them
/// ([`Project::validate`]). So those that cover a frame of the clip lie together: the first of
/// them is the first that ends after the clip starts, found by halving the clips, and the
/// others follow it for as long as they start before the clip ends.
fn check_room(clips: &[Shared<Clip>], clip: &Clip) -> Result<(), OpError> {
    let first = clips.partition_point(|c| end_of(c) <= i128::from(clip.start));
    let other = clips[first..]
        .iter()
        .take_while(|c| i128::from(c.start) < end_of(clip))
        .find(|c| c.id != clip.id);
    match other {
        Some(other) => Err(OpError::Overlap {
            with: other.id.clone(),
        }),
        None => Ok(()),
    }
}

/// Whether two clips cover a frame in common.
fn overlap(a: &Clip, b: &Clip) -> bool {
    i128::from(a.start) < end_of(b) && i128::from(b.start) < end_of(a)
}

/// The frame after the last one of a clip.
fn end_of(clip: &Clip) -> i128 {
    i128::from(clip.start) + i128::from(clip.length)
}

/// Put a clip among the clips of a track, in the order of their start.
fn put(clips: &mut Vec<Shared<Clip>>, clip: Clip) {
    let at = clips.partition_point(|c| c.start < clip.start);
    clips.insert(at, Shared::new(clip));
}

/// Check media as it would be in a project.
fn check_media(project: &Project, media: &Media) -> Result<(), OpError> {
    within("size", media.identity.size.into())?;
    let digest = &media.identity.digest;
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(range("digest"));
    }
    within("modified_us", media.identity.modified_us.into())?;
    let duration = media.facts.duration;
    within("duration", duration.ticks.into())?;
    if duration.scale == 0 {
        return Err(OpError::Scale {
            scale: 0,
            media_scale: 0,
        });
    }
    if duration.ticks < 0 {
        return Err(OpError::NegativeDuration {
            ticks: duration.ticks,
        });
    }
    if let Some(video) = &media.facts.video {
        if video.still && media.facts.audio.is_some() {
            return Err(range("still"));
        }
        // How far the picture is turned to be shown: a quarter turn, or none.
        if !matches!(video.rotation, 0 | 90 | 180 | 270) {
            return Err(range("rotation"));
        }
        check_rate(video.rate)?;
    }
    check_source_timecode(&media.facts)?;
    if let Some(proxy) = &media.proxy {
        check_proxy(proxy)?;
    }
    if let Some(bin) = &media.bin {
        bin_at(project, bin)?;
    }
    check_marks(media)?;
    crate::media_audio::check(media)?;
    crate::slate::check(media)?;
    // The source that read it is named as every source of camera raw is.
    let read_by = media.read_by.as_deref();
    if read_by.is_some_and(|source| !crate::raw::valid_id(source)) {
        return Err(range("read_by"));
    }
    crate::ai::check_media(&media.ai, media, &project.ai)?;
    crate::color_management::check_override(media)
}

/// Check what the facts of media say of where it lies on the clock or on its tape: a timecode
/// is of a picture that is not a still, within the day at its rate, and drops frames only at a
/// rate that does; the name of a reel has from 1 to [`LONGEST_REEL`] characters; a time
/// reference is of sound alone, counts samples at the rate of that sound, and is a time of the
/// day ([`Facts::time_reference_fits`]).
fn check_source_timecode(facts: &Facts) -> Result<(), OpError> {
    if facts
        .time_reference
        .is_some_and(|reference| !facts.time_reference_fits(reference))
    {
        return Err(range("time_reference"));
    }
    if let Some(timecode) = &facts.timecode {
        let Some(video) = facts.video.as_ref().filter(|video| !video.still) else {
            return Err(range("timecode"));
        };
        check_rate(video.rate)?;
        timecode.check(video.rate, "timecode")?;
    }
    match &facts.reel {
        Some(reel) if !(1..=LONGEST_REEL).contains(&reel.chars().count()) => Err(range("reel")),
        _ => Ok(()),
    }
}

/// Check the marks of media: each counts ticks of the scale of its duration and is within it,
/// and the mark in is before the mark out.
fn check_marks(media: &Media) -> Result<(), OpError> {
    let duration = media.facts.duration;
    let out = || OpError::OutOfSource {
        media: media.id.clone(),
        why: "marks",
    };
    for mark in [media.mark_in, media.mark_out].into_iter().flatten() {
        within("mark", mark.ticks.into())?;
        if mark.scale != duration.scale {
            return Err(OpError::Scale {
                scale: mark.scale,
                media_scale: duration.scale,
            });
        }
        if mark.ticks < 0 || mark.ticks > duration.ticks {
            return Err(out());
        }
    }
    match (media.mark_in, media.mark_out) {
        (Some(mark_in), Some(mark_out)) if mark_in.ticks >= mark_out.ticks => Err(out()),
        _ => Ok(()),
    }
}

/// Check the bins of a project: each is in a bin that is there, or at the root, and none is
/// inside itself.
fn check_bins(bins: &[Bin]) -> Result<(), Invalid> {
    for bin in bins {
        let wrong = |error| Invalid {
            what: "bin",
            id: bin.id.clone(),
            error,
        };
        let mut parent = bin.parent.as_ref();
        // A bin is no deeper than there are bins.
        for _ in 0..=bins.len() {
            let Some(id) = parent else {
                break;
            };
            if *id == bin.id {
                return Err(wrong(OpError::Cycle {
                    bin: bin.id.clone(),
                }));
            }
            parent = bins
                .iter()
                .find(|b| b.id == *id)
                .ok_or_else(|| wrong(missing("bin", id)))?
                .parent
                .as_ref();
        }
    }
    Ok(())
}

/// Check a proxy as it would be in a project: its path is absolute, on any system, so that a
/// project written on one is read on another.
fn check_proxy(proxy: &Proxy) -> Result<(), OpError> {
    if absolute(&proxy.path) {
        Ok(())
    } else {
        Err(OpError::NotAbsolute {
            path: proxy.path.clone(),
        })
    }
}

/// Whether a path is absolute on Windows or on Unix, whichever this is: `C:\…` or `C:/…`,
/// `\\server\…`, or `/…`; and holds no NUL, which no system takes.
fn absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    let rooted = path.starts_with('/') || path.starts_with(r"\\");
    !path.contains('\0') && (drive || rooted)
}

fn check_rate(rate: Rate) -> Result<(), OpError> {
    if rate.num == 0 || rate.den == 0 {
        Err(OpError::ZeroRate)
    } else {
        Ok(())
    }
}

/// Check the settings of a timeline: its rate, the size of its picture, the rate of its sound
/// and the timecode that it starts at.
fn check_settings(timeline: &Timeline) -> Result<(), OpError> {
    check_rate(timeline.rate)?;
    let size = |pixels: u32| (16..=16384).contains(&pixels) && pixels.is_multiple_of(2);
    if !size(timeline.width) {
        return Err(range("width"));
    }
    if !size(timeline.height) {
        return Err(range("height"));
    }
    if ![44100, 48000, 96000].contains(&timeline.sample_rate) {
        return Err(range("sample_rate"));
    }
    timeline
        .start_timecode
        .check(timeline.rate, "start_timecode")
}

/// Check that an integer to be written is one that JavaScript reads exactly.
pub(crate) fn within(what: &'static str, value: i128) -> Result<(), OpError> {
    if value.unsigned_abs() > u128::from(LARGEST_COUNT) {
        Err(OpError::TooLarge { what })
    } else {
        Ok(())
    }
}

/// Where a thing goes in a list of `len`: at `index`, or at the end if there is none.
fn place(index: Option<usize>, len: usize) -> Result<usize, OpError> {
    match index {
        None => Ok(len),
        Some(at) if at <= len => Ok(at),
        Some(at) => Err(OpError::OutOfList { at, len }),
    }
}

fn missing(what: &'static str, id: &str) -> OpError {
    OpError::Missing {
        what,
        id: id.into(),
    }
}

fn taken(what: &'static str, id: &str) -> OpError {
    OpError::Taken {
        what,
        id: id.into(),
    }
}

fn range(what: &'static str) -> OpError {
    OpError::OutOfRange { what }
}

fn bin_at(project: &Project, id: &str) -> Result<usize, OpError> {
    project
        .bins
        .iter()
        .position(|b| b.id == id)
        .ok_or_else(|| missing("bin", id))
}

fn timeline_at(project: &Project, id: &str) -> Result<usize, OpError> {
    project
        .timelines
        .iter()
        .position(|t| t.id == id)
        .ok_or_else(|| missing("timeline", id))
}

fn track_at(timeline: &Timeline, id: &str) -> Result<usize, OpError> {
    timeline
        .tracks
        .iter()
        .position(|r| r.id == id)
        .ok_or_else(|| missing("track", id))
}

/// Where a clip is in a timeline: its track, and its place on it.
fn clip_at(timeline: &Timeline, id: &str) -> Result<(usize, usize), OpError> {
    timeline
        .tracks
        .iter()
        .enumerate()
        .find_map(|(r, track)| {
            track
                .clips
                .iter()
                .position(|c| c.id == id)
                .map(|at| (r, at))
        })
        .ok_or_else(|| missing("clip", id))
}

/// Where a transition is in a timeline: its track, and its place on it.
fn transition_at(timeline: &Timeline, id: &str) -> Result<(usize, usize), OpError> {
    timeline
        .tracks
        .iter()
        .enumerate()
        .find_map(|(r, track)| {
            track
                .transitions
                .iter()
                .position(|x| x.id == id)
                .map(|at| (r, at))
        })
        .ok_or_else(|| missing("transition", id))
}

/// Where a subtitle is in a timeline: its track, and its place on it.
fn cue_at(timeline: &Timeline, id: &str) -> Result<(usize, usize), OpError> {
    timeline
        .tracks
        .iter()
        .enumerate()
        .find_map(|(r, track)| track.cues.iter().position(|q| q.id == id).map(|at| (r, at)))
        .ok_or_else(|| missing("cue", id))
}

/// Every track of a project.
fn tracks_of(project: &Project) -> impl Iterator<Item = &Track> {
    project
        .timelines
        .iter()
        .flat_map(|t| &t.tracks)
        .map(|r| &**r)
}

/// Every clip of a project.
fn clips_of(project: &Project) -> impl Iterator<Item = &Clip> {
    tracks_of(project).flat_map(|r| &r.clips).map(|c| &**c)
}

/// Every group of linked clips of a project.
fn links_of(project: &Project) -> HashSet<Id> {
    clips_of(project).filter_map(|c| c.link.clone()).collect()
}

/// Whether a clip of a project is in the group of linked clips `id`: whether the group is one
/// of [`links_of`] the project, told without putting them all together.
fn linked(project: &Project, id: &str) -> bool {
    clips_of(project).any(|c| c.link.as_deref() == Some(id))
}

impl Project {
    /// Check that a project that was read is one that the operations could have made, so that
    /// they can work on it: the inverse of an operation on it is never refused.
    ///
    /// Everything is checked that an operation checks of what it adds: each clip as
    /// [`Op::InsertClip`] checks it, each media as [`Op::AddMedia`] does, the settings of each
    /// timeline, each track with its transitions and subtitles, that a timeline shows at most one
    /// track of subtitles, the bins, the groups, every grade, the colour management, each photo
    /// as [`Op::AddPhotos`] checks it, each album as [`Op::AddAlbum`] does, what the project
    /// holds of the AI features as [`Op::SetProjectAi`] checks it, and every
    /// integer against [`LARGEST`]. Every thing has an id, and no two things of a kind share one:
    /// bins, media, timelines, groups, photos, albums and smart bins in the project, tracks in
    /// their timeline, clips, transitions and subtitles in the project, nodes in their grade, and
    /// markers among those of their timeline or of their clip.
    ///
    /// Three things are put right rather than refused. The output of a track that names no bus
    /// goes to the first bus of its timeline, or to none where it has none (see
    /// [`audio::place_outputs`]). The things of each track are put in order:
    /// its clips and subtitles in the order of their start, and its transitions in the order of
    /// their cuts; the markers of each timeline and of each clip in the order of their places;
    /// the links of each grade in the order of the inputs that they go into; and
    /// the albums in the order of their tree ([`crate::photo::order_albums`]).
    /// `next_id` is raised above the number of every id of the project that the engine could
    /// have made, so that the engine never makes such an id again.
    ///
    /// # Errors
    /// A thing of the project is not as an operation would have made it. The things of the
    /// tracks and the albums may have been put in order by then, and nothing else is changed.
    #[allow(
        clippy::too_many_lines,
        reason = "the order of each kind of thing, then the ids of every kind"
    )]
    pub fn validate(&mut self) -> Result<(), Invalid> {
        for timeline in &mut self.timelines {
            // Its own to change, once, so that its fields are borrowed apart below.
            let timeline: &mut Timeline = timeline;
            for bus in &mut timeline.buses {
                audio::name_inserts(&mut bus.strip);
                audio::automation::fill_scales(&mut bus.lanes);
            }
            for vca in &mut timeline.vcas {
                audio::automation::fill_scales(&mut vca.lanes);
            }
            for track in &mut timeline.tracks {
                audio::place_outputs(&timeline.buses, track);
                order(track);
            }
            crate::marker::order(&mut timeline.markers);
            timeline.grade.sort_links();
        }
        for group in &mut self.groups {
            group.pre.sort_links();
            group.post.sort_links();
        }
        for photo in &mut self.photos {
            for look in &mut photo.versions {
                look.grade.sort_links();
                for grade in crate::layers::adjust_grades_mut(look) {
                    grade.sort_links();
                }
            }
        }
        crate::photo::order_albums(&mut self.albums);
        self.check_all()?;
        let bins = self.bins.iter().map(|b| &b.id);
        let media = self.media.iter().map(|m| &m.id);
        let timelines = self.timelines.iter().map(|t| &t.id);
        let tracks = self.timelines.iter().flat_map(|t| &t.tracks);
        let track_ids = tracks.clone().map(|r| &r.id);
        let clips = tracks.clone().flat_map(|r| &r.clips);
        let clip_ids = clips.clone().map(|c| &c.id);
        let groups = clips.filter_map(|c| c.link.as_ref());
        let transitions = tracks.clone().flat_map(|r| &r.transitions).map(|x| &x.id);
        let cues = tracks.clone().flat_map(|r| &r.cues).map(|q| &q.id);
        let grade_groups = self.groups.iter().map(|k| &k.id);
        let grades = self
            .timelines
            .iter()
            .map(|t| &t.grade)
            .chain(tracks.flat_map(|r| &r.clips).map(|c| &c.grade))
            .chain(self.groups.iter().flat_map(|k| [&k.pre, &k.post]))
            .chain(
                self.photos
                    .iter()
                    .flat_map(|p| &p.versions)
                    .map(|look| &look.grade),
            )
            .chain(
                self.photos
                    .iter()
                    .flat_map(|p| &p.versions)
                    .flat_map(crate::layers::adjust_grades),
            );
        let nodes = grades.flat_map(|g| &g.nodes).map(|n| &n.id);
        let fused = self
            .timelines
            .iter()
            .flat_map(|t| &t.tracks)
            .flat_map(|r| &r.clips)
            .filter_map(|c| c.fusion.as_ref())
            .flat_map(|composition| &composition.nodes)
            .map(|n| &n.id);
        let markers = self
            .timelines
            .iter()
            .flat_map(|t| {
                let clips = t.tracks.iter().flat_map(|r| &r.clips);
                t.markers.iter().chain(clips.flat_map(|c| &c.markers))
            })
            .map(|marker| &marker.id);
        let highest = bins
            .chain(media)
            .chain(timelines)
            .chain(track_ids)
            .chain(clip_ids)
            .chain(groups)
            .chain(transitions)
            .chain(cues)
            .chain(grade_groups)
            .chain(nodes)
            .chain(fused)
            .chain(markers)
            .chain(self.photos.iter().map(|p| &p.id))
            .chain(self.albums.iter().map(|a| &a.id))
            .chain(
                self.photos
                    .iter()
                    .flat_map(|p| &p.versions)
                    .flat_map(crate::layers::engine_ids),
            )
            .chain(self.ai.smart_bins.iter().map(|bin| &bin.id))
            .filter_map(|id| engine_number(id))
            .max();
        if let Some(highest) = highest {
            // Below LARGEST, so that the sum is no further from 0 than LARGEST.
            self.next_id = self.next_id.max(highest + 1);
        }
        Ok(())
    }

    /// Check a project whose things are in order. See [`Project::validate`].
    fn check_all(&self) -> Result<(), Invalid> {
        fn wrong<'a>(what: &'static str, id: &'a str) -> impl Fn(OpError) -> Invalid + 'a {
            move |error| Invalid {
                what,
                id: id.into(),
                error,
            }
        }
        if self.next_id > LARGEST_COUNT {
            return Err(wrong("project", "")(OpError::TooLarge { what: "next_id" }));
        }
        self.color.check().map_err(wrong("project", ""))?;
        crate::ai::check_project(&self.ai).map_err(wrong("project", ""))?;
        let mut bin_ids = HashSet::new();
        for bin in &self.bins {
            named("bin", &bin.id, &mut bin_ids)?;
        }
        check_bins(&self.bins)?;
        let mut smart_bin_ids = HashSet::new();
        for bin in &self.ai.smart_bins {
            named("smart_bin", &bin.id, &mut smart_bin_ids)?;
        }
        let mut media_ids = HashSet::new();
        for media in &self.media {
            named("media", &media.id, &mut media_ids)?;
            check_media(self, media).map_err(wrong("media", &media.id))?;
        }
        let mut group_ids = HashSet::new();
        for group in &self.groups {
            named("group", &group.id, &mut group_ids)?;
            grade::check_group(group).map_err(wrong("group", &group.id))?;
        }
        // The media by its id, made once for every clip of the project: a clip finds its media
        // in it, and is checked once, with the clips of its track and not again with the track.
        let table = media_table(&self.media);
        let media = MediaById::tabled(self, &table);
        let mut timeline_ids = HashSet::new();
        let mut clip_ids = HashSet::new();
        let mut transition_ids = HashSet::new();
        let mut cue_ids = HashSet::new();
        for timeline in &self.timelines {
            named("timeline", &timeline.id, &mut timeline_ids)?;
            check_settings(timeline).map_err(wrong("timeline", &timeline.id))?;
            marking::check_all(&timeline.markers, true).map_err(wrong("timeline", &timeline.id))?;
            timeline
                .grade
                .check()
                .and_then(|()| crate::grade::check_off_photos(&timeline.grade))
                .and_then(|()| crate::grade::ai::check_none(&timeline.grade, "clip_only"))
                .map_err(wrong("timeline", &timeline.id))?;
            let mut track_ids = HashSet::new();
            for track in &timeline.tracks {
                named("track", &track.id, &mut track_ids)?;
                for clip in &track.clips {
                    named("clip", &clip.id, &mut clip_ids)?;
                    check_clip_in(media, timeline.rate, track.kind, clip)
                        .map_err(wrong("clip", &clip.id))?;
                    not_inside_itself(self, &timeline.id, clip).map_err(wrong("clip", &clip.id))?;
                }
                if let Some(pair) = track.clips.windows(2).find(|p| overlap(&p[0], &p[1])) {
                    let with = pair[0].id.clone();
                    return Err(wrong("clip", &pair[1].id)(OpError::Overlap { with }));
                }
                for transition in &track.transitions {
                    named("transition", &transition.id, &mut transition_ids)?;
                }
                for cue in &track.cues {
                    named("cue", &cue.id, &mut cue_ids)?;
                }
                check_track_in(media, timeline.rate, track, true)
                    .map_err(wrong("track", &track.id))?;
            }
            one_shown(&timeline.tracks)
                .map_err(|(track, error)| wrong("track", &track.id)(error))?;
            multicam::check(self, timeline).map_err(wrong("timeline", &timeline.id))?;
            audio::check_timeline(timeline).map_err(|(what, id, error)| Invalid {
                what,
                id,
                error,
            })?;
        }
        let mut photo_ids = HashSet::new();
        for photo in &self.photos {
            named("photo", &photo.id, &mut photo_ids)?;
            photo::check_photo(self, photo).map_err(wrong("photo", &photo.id))?;
        }
        let mut album_ids = HashSet::new();
        for album in &self.albums {
            named("album", &album.id, &mut album_ids)?;
            crate::grade::check_label(&album.name).map_err(wrong("album", &album.id))?;
            photo::check_album_photos(&album.photos, &photo_ids)
                .map_err(wrong("album", &album.id))?;
        }
        for album in &self.albums {
            crate::photo::check_album_place(&self.albums, album)
                .map_err(wrong("album", &album.id))?;
        }
        Ok(())
    }
}

/// A copy of a timeline with what its sound is routed by, and none of its clips, transitions,
/// subtitles or grade: what [`audio::check_timeline`] looks at, cheap to make.
fn routing_of(timeline: &Timeline) -> Timeline {
    let tracks = timeline
        .tracks
        .iter()
        .map(|track| Shared::new(routing_of_track(track)))
        .collect();
    Timeline {
        id: timeline.id.clone(),
        name: String::new(),
        rate: timeline.rate,
        width: timeline.width,
        height: timeline.height,
        sample_rate: timeline.sample_rate,
        tracks,
        grade: Grade::default(),
        buses: timeline.buses.clone(),
        vcas: timeline.vcas.clone(),
        track_groups: timeline.track_groups.clone(),
        audio: timeline.audio.clone(),
        start_timecode: Timecode::ZERO,
        markers: vec![],
        multicam: None,
    }
}

/// A copy of a track with what its sound is routed by, and nothing on it.
fn routing_of_track(track: &Track) -> Track {
    Track {
        color: None,
        id: track.id.clone(),
        kind: track.kind,
        name: String::new(),
        enabled: track.enabled,
        locked: track.locked,
        clips: vec![],
        transitions: vec![],
        language: String::new(),
        cues: vec![],
        audio: track.audio.clone(),
        caption_style: None,
        category: None,
    }
}

/// Check the routing of the sound of a timeline as it would be with its tracks changed so.
fn routed(
    timeline: &Timeline,
    change: impl FnOnce(&mut Vec<Shared<Track>>),
) -> Result<(), OpError> {
    let mut routing = routing_of(timeline);
    change(&mut routing.tracks);
    audio::check_timeline(&routing).map_err(|(_, _, error)| error)
}

/// Check that a thing of a project that is read has an id, and one that no thing among `ids`
/// has; and add it to them.
fn named<'a>(what: &'static str, id: &'a str, ids: &mut HashSet<&'a str>) -> Result<(), Invalid> {
    let error = if id.is_empty() {
        OpError::NoId
    } else if id.starts_with('$') {
        OpError::Dollar { id: id.into() }
    } else if !ids.insert(id) {
        taken(what, id)
    } else {
        return Ok(());
    };
    Err(Invalid {
        what,
        id: id.into(),
        error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Alignment, Placed, ReadError, Rgba, TextAlign, TitleStyle, Transform};
    use crate::time::Speed;

    /// The scale of the media of the sample: m1 lasts 153600 ticks of it, 250 frames at 25/1.
    const SCALE: u32 = 15360;

    // The sample: timeline t1 at 25/1, with c1 on V1 and c2 on A1, each on frames [0, 100) and
    // cut from m1, which lasts 10 seconds; next_id is 3.

    fn clip(id: &str, media: &str, start: i64, length: i64) -> Clip {
        let source_in = Time {
            ticks: 0,
            scale: SCALE,
        };
        Clip::of_media(id, media, source_in, start, length)
    }

    fn insert(track: &str, clip: Clip) -> Op {
        Op::InsertClip {
            timeline: "t1".into(),
            track: track.into(),
            clip,
        }
    }

    /// Media like m1, with an id of `id`, and picture or sound only if asked for.
    fn media(id: &str, video: bool, audio: bool) -> Media {
        let mut media = Media::clone(&Project::sample().media[0]);
        media.id = id.into();
        if !video {
            media.facts.video = None;
        }
        if !audio {
            media.facts.audio = None;
        }
        media
    }

    fn track(id: &str, kind: TrackKind, clips: Vec<Clip>) -> Track {
        Track::new(id, kind).with_clips(clips)
    }

    fn timeline(id: &str, tracks: Vec<Track>) -> Timeline {
        Timeline {
            tracks: crate::shared::shared(tracks),
            ..Timeline::new(id, "Timeline 2", Rate { num: 25, den: 1 })
        }
    }

    /// Apply operations to the sample, each of which must be applied.
    fn sample_with(ops: Vec<Op>) -> Project {
        let mut project = Project::sample();
        for op in ops {
            apply(&mut project, op).unwrap();
        }
        project
    }

    /// The error that `op` is refused with, once it is checked that the project is unchanged.
    fn refused_in(mut project: Project, op: Op) -> OpError {
        let before = project.clone();
        let error = apply(&mut project, op).unwrap_err();
        assert_eq!(project, before);
        error
    }

    fn refused(op: Op) -> OpError {
        refused_in(Project::sample(), op)
    }

    fn starts(project: &Project, track: usize) -> Vec<i64> {
        project.timelines[0].tracks[track]
            .clips
            .iter()
            .map(|c| c.start)
            .collect()
    }

    #[test]
    fn an_added_clip_gets_an_id_and_its_inverse_removes_it() {
        let mut project = Project::sample();
        let op = insert("V1", clip("", "m1", 150, 50));
        let inverse = apply(&mut project, op).unwrap();
        let Op::RemoveClip { id, .. } = &inverse else {
            panic!("{inverse:?}")
        };
        assert!(id.starts_with('c'));
        assert_eq!(id, "c3");
        assert_eq!(project.next_id, 4);
        apply(&mut project, inverse).unwrap();
        assert_eq!(project.timelines[0].tracks[0].clips.len(), 1);
        assert_eq!(project.next_id, 4, "next_id never goes back");
    }

    #[test]
    fn a_batch_of_halves_skips_the_same_occupied_ids_as_individual_inserts() {
        let mut project = Project::sample();
        let existing = &mut project.timelines[0].tracks[0].clips[0];
        existing.id = "c3".into();
        existing.link = Some("g5".into());
        let ids = BladeIds::of(&project);
        let mut individual = project.clone();
        for start in [150, 200] {
            let mut half = clip("", "m1", start, 50);
            half.link = Some(String::new());
            let expected = apply_done(&mut individual, insert("V1", half.clone())).unwrap();
            let actual = insert_half(&mut project, "t1", "V1", half, &ids).unwrap();
            assert_eq!(actual, expected);
            assert_eq!(project, individual);
        }
        assert_eq!(project.next_id, 9);
    }

    #[test]
    fn the_clips_of_a_track_stay_in_the_order_of_their_start() {
        let mut project = sample_with(vec![
            insert("V1", clip("", "m1", 300, 50)),
            insert("V1", clip("", "m1", 150, 50)),
        ]);
        assert_eq!(starts(&project, 0), [0, 150, 300]);
        let id = project.timelines[0].tracks[0].clips[2].id.clone();
        let op = Op::MoveClip {
            timeline: "t1".into(),
            id: id.clone(),
            track: "V1".into(),
            start: 100,
        };
        apply(&mut project, op).unwrap();
        assert_eq!(starts(&project, 0), [0, 100, 150]);
        assert_eq!(project.timelines[0].tracks[0].clips[1].id, id);
        let op = Op::TrimClip {
            timeline: "t1".into(),
            id: "c1".into(),
            source_in: Some(Time {
                ticks: 0,
                scale: SCALE,
            }),
            start: 400,
            length: 10,
        };
        apply(&mut project, op).unwrap();
        assert_eq!(starts(&project, 0), [100, 150, 400]);
    }

    #[test]
    fn the_inverse_of_the_inverse_makes_the_same_things_with_the_same_ids() {
        let mut project = Project::sample();
        let added = Op::AddTimeline {
            timeline: timeline(
                "",
                vec![
                    track(
                        "",
                        TrackKind::Video,
                        vec![clip("", "m1", 50, 10), clip("", "m1", 0, 10)],
                    ),
                    track("", TrackKind::Audio, vec![clip("", "m1", 0, 10)]),
                ],
            ),
            index: None,
        };
        let inverse = apply(&mut project, added).unwrap();
        let done = project.clone();
        // Ids are given depth first, in the order of the lists, before the clips are sorted.
        let made = &project.timelines[1];
        assert_eq!(made.id, "t3");
        assert_eq!(made.tracks[0].id, "V1");
        assert_eq!(made.tracks[1].id, "A1");
        let ids: Vec<&str> = made.tracks[0].clips.iter().map(|c| &*c.id).collect();
        assert_eq!(ids, ["c5", "c4"]);
        assert_eq!(made.tracks[1].clips[0].id, "c6");
        assert_eq!(project.next_id, 7);

        let again = apply(&mut project, inverse).unwrap();
        assert_eq!(project.timelines.len(), 1);
        let Op::AddTimeline { index, .. } = &again else {
            panic!("{again:?}")
        };
        assert_eq!(*index, Some(1));
        apply(&mut project, again).unwrap();
        assert_eq!(project, done);

        // And so for a clip that the engine named.
        let inverse = apply(&mut project, insert("V1", clip("", "m1", 100, 10))).unwrap();
        let done = project.clone();
        let again = apply(&mut project, inverse).unwrap();
        let Op::InsertClip { clip, .. } = &again else {
            panic!("{again:?}")
        };
        assert_eq!(clip.id, "c7");
        apply(&mut project, again).unwrap();
        assert_eq!(project, done);
    }

    #[test]
    fn a_removed_track_comes_back_whole_at_its_place() {
        let mut project = Project::sample();
        let op = Op::RemoveTrack {
            timeline: "t1".into(),
            id: "V1".into(),
        };
        let inverse = apply(&mut project, op).unwrap();
        assert_eq!(project.timelines[0].tracks.len(), 1);
        assert_eq!(
            inverse,
            Op::AddTrack {
                timeline: "t1".into(),
                track: Track::clone(&Project::sample().timelines[0].tracks[0]),
                index: Some(0),
            }
        );
        apply(&mut project, inverse).unwrap();
        assert_eq!(project, Project::sample());
    }

    #[test]
    fn a_removed_timeline_comes_back_whole_at_its_place() {
        let mut project = Project::sample();
        let inverse = apply(&mut project, Op::RemoveTimeline { id: "t1".into() }).unwrap();
        assert_eq!(project.timelines, []);
        apply(&mut project, inverse).unwrap();
        assert_eq!(project, Project::sample());
    }

    #[test]
    fn media_comes_back_at_its_place() {
        let mut project = sample_with(vec![Op::AddMedia {
            media: media("", true, true),
            index: Some(0),
        }]);
        assert_eq!(project.media[0].id, "m3");
        let inverse = apply(&mut project, Op::RemoveMedia { id: "m3".into() }).unwrap();
        assert_eq!(
            inverse,
            Op::AddMedia {
                media: media("m3", true, true),
                index: Some(0),
            }
        );
    }

    #[test]
    fn a_move_and_a_trim_are_taken_back() {
        let mut project = sample_with(vec![Op::AddTrack {
            timeline: "t1".into(),
            track: track("", TrackKind::Video, vec![]),
            index: None,
        }]);
        let before = project.clone();
        let op = Op::MoveClip {
            timeline: "t1".into(),
            id: "c1".into(),
            track: "V2".into(),
            start: 30,
        };
        let inverse = apply(&mut project, op).unwrap();
        assert_eq!(project.timelines[0].tracks[0].clips, []);
        assert_eq!(project.timelines[0].tracks[2].clips[0].start, 30);
        assert_eq!(
            inverse,
            Op::MoveClip {
                timeline: "t1".into(),
                id: "c1".into(),
                track: "V1".into(),
                start: 0,
            }
        );
        apply(&mut project, inverse).unwrap();
        assert_eq!(project, before);

        let op = Op::TrimClip {
            timeline: "t1".into(),
            id: "c2".into(),
            source_in: Some(Time {
                ticks: 614,
                scale: SCALE,
            }),
            start: 10,
            length: 200,
        };
        let inverse = apply(&mut project, op).unwrap();
        let trimmed = &project.timelines[0].tracks[1].clips[0];
        assert_eq!(
            (
                trimmed.source_in().unwrap().ticks,
                trimmed.start,
                trimmed.length
            ),
            (614, 10, 200)
        );
        apply(&mut project, inverse).unwrap();
        assert_eq!(project, before);
    }

    #[test]
    fn a_new_track_is_numbered_one_above_the_highest_of_its_letter() {
        let add = |id: &str, kind| Op::AddTrack {
            timeline: "t1".into(),
            track: track(id, kind, vec![]),
            index: None,
        };
        let mut project = Project::sample();
        apply(&mut project, add("", TrackKind::Video)).unwrap();
        apply(&mut project, add("", TrackKind::Audio)).unwrap();
        apply(&mut project, add("V7", TrackKind::Video)).unwrap();
        apply(&mut project, add("", TrackKind::Video)).unwrap();
        let ids: Vec<&str> = project.timelines[0].tracks.iter().map(|r| &*r.id).collect();
        assert_eq!(ids, ["V1", "A1", "V2", "A2", "V7", "V8"]);
        assert_eq!(project.next_id, 3, "tracks do not use next_id");

        // Without V2, the highest is still V8; without anything above V1, V2 is made again.
        let mut project = sample_with(vec![add("", TrackKind::Video)]);
        let remove = Op::RemoveTrack {
            timeline: "t1".into(),
            id: "V2".into(),
        };
        apply(&mut project, remove).unwrap();
        let inverse = apply(&mut project, add("", TrackKind::Video)).unwrap();
        assert_eq!(
            inverse,
            Op::RemoveTrack {
                timeline: "t1".into(),
                id: "V2".into(),
            }
        );
    }

    #[test]
    fn an_id_that_the_engine_may_make_later_is_reserved() {
        let reserved = |id: &str| OpError::Reserved { id: id.into() };
        // next_id is 3: c3 is the next clip that the engine makes, and c9 one after it.
        for id in ["c3", "c9", "c9007199254740990"] {
            assert_eq!(refused(insert("V1", clip(id, "m1", 100, 10))), reserved(id));
        }
        let mut late = media("m3", true, true);
        assert_eq!(
            refused(Op::AddMedia {
                media: late.clone(),
                index: None
            }),
            reserved("m3")
        );
        late.id = "t3".into();
        let error = refused(Op::AddMedia {
            media: late,
            index: None,
        });
        assert_eq!(error, reserved("t3"), "the letter of another kind too");
        let nested = Op::AddTimeline {
            timeline: timeline(
                "",
                vec![track("", TrackKind::Video, vec![clip("c4", "m1", 0, 10)])],
            ),
            index: None,
        };
        assert_eq!(refused(nested), reserved("c4"));
        let mut grouped = clip("", "m1", 0, 10);
        grouped.link = Some("g7".into());
        let nested = Op::AddTimeline {
            timeline: timeline("", vec![track("", TrackKind::Video, vec![grouped])]),
            index: None,
        };
        assert_eq!(refused(nested), reserved("g7"));

        // An id that the engine made before, which its inverse carries, may be given again, and
        // ids of other shapes, or with numbers that the engine never makes, are free.
        let mut project = sample_with(vec![Op::RemoveClip {
            timeline: "t1".into(),
            id: "c1".into(),
        }]);
        for id in ["c1", "c099", "z500", "C7", "c9007199254740991"] {
            let start = i64::try_from(project.timelines[0].tracks[0].clips.len()).unwrap() * 10;
            apply(&mut project, insert("V1", clip(id, "m1", start, 10))).unwrap();
        }
        assert_eq!(project.next_id, 3);
    }

    #[test]
    fn an_id_that_starts_with_a_dollar_is_never_given_nor_read() {
        let dollar = |id: &str| OpError::Dollar { id: id.into() };
        assert_eq!(
            refused(insert("V1", clip("$c", "m1", 100, 10))),
            dollar("$c")
        );
        assert_eq!(
            refused(Op::AddMedia {
                media: media("$m", true, true),
                index: None,
            }),
            dollar("$m")
        );
        let nested = |timeline_id: &str, track_id: &str, clip_id: &str| Op::AddTimeline {
            timeline: timeline(
                timeline_id,
                vec![track(
                    track_id,
                    TrackKind::Video,
                    vec![clip(clip_id, "m1", 0, 10)],
                )],
            ),
            index: None,
        };
        assert_eq!(refused(nested("$t", "", "")), dollar("$t"));
        assert_eq!(refused(nested("", "$v", "")), dollar("$v"));
        assert_eq!(refused(nested("", "", "$c")), dollar("$c"));
        assert_eq!(
            refused(Op::AddTrack {
                timeline: "t1".into(),
                track: track("$a", TrackKind::Audio, vec![]),
                index: None,
            }),
            dollar("$a")
        );
        assert_eq!(
            dollar("$x").to_string(),
            "the id $x starts with $, as only a name of a transaction does"
        );

        // Nor is a project read that has one.
        for (pointer, what) in [
            ("/media/0/id", "media"),
            ("/timelines/0/id", "timeline"),
            ("/timelines/0/tracks/1/id", "track"),
            ("/timelines/0/tracks/0/clips/0/id", "clip"),
        ] {
            let mut value = serde_json::to_value(Project::sample()).unwrap();
            *value.pointer_mut(pointer).unwrap() = "$x".into();
            let error = Project::from_value(value).unwrap_err();
            let ReadError::Invalid(invalid) = error else {
                panic!("{pointer}: {error}")
            };
            assert_eq!(
                (invalid.what, invalid.error),
                (what, dollar("$x")),
                "{pointer}"
            );
        }
    }

    #[test]
    fn a_number_whose_id_is_held_is_passed_over() {
        let mut project = Project::sample();
        project.next_id = 1;
        apply(&mut project, insert("V1", clip("", "m1", 100, 10))).unwrap();
        assert_eq!(project.timelines[0].tracks[0].clips[1].id, "c3");
        assert_eq!(project.next_id, 4);
    }

    #[test]
    fn a_thing_that_is_not_there_is_missing() {
        let cases = [
            (insert("V1", clip("", "m9", 100, 10)), "media", "m9"),
            (Op::RemoveMedia { id: "m9".into() }, "media", "m9"),
            (Op::RemoveTimeline { id: "t9".into() }, "timeline", "t9"),
            (
                Op::InsertClip {
                    timeline: "t9".into(),
                    track: "V1".into(),
                    clip: clip("", "m1", 100, 10),
                },
                "timeline",
                "t9",
            ),
            (insert("V9", clip("", "m1", 100, 10)), "track", "V9"),
            (
                Op::RemoveTrack {
                    timeline: "t1".into(),
                    id: "V9".into(),
                },
                "track",
                "V9",
            ),
            (
                Op::RemoveClip {
                    timeline: "t1".into(),
                    id: "c9".into(),
                },
                "clip",
                "c9",
            ),
            (
                Op::MoveClip {
                    timeline: "t1".into(),
                    id: "c1".into(),
                    track: "V9".into(),
                    start: 0,
                },
                "track",
                "V9",
            ),
        ];
        for (op, what, id) in cases {
            let error = refused(op);
            assert_eq!(
                error,
                OpError::Missing {
                    what,
                    id: id.into()
                }
            );
        }
    }

    #[test]
    fn a_clip_needs_the_stream_of_its_track() {
        let project = sample_with(vec![
            Op::AddMedia {
                media: media("sound", false, true),
                index: None,
            },
            Op::AddMedia {
                media: media("picture", true, false),
                index: None,
            },
        ]);
        let error = refused_in(project.clone(), insert("V1", clip("", "sound", 100, 10)));
        assert_eq!(
            error,
            OpError::NoStream {
                media: "sound".into(),
                kind: TrackKind::Video
            }
        );
        assert_eq!(
            error.to_string(),
            "media sound has no video stream, which a video track needs"
        );
        let error = refused_in(project, insert("A1", clip("", "picture", 100, 10)));
        assert!(
            matches!(
                error,
                OpError::NoStream {
                    kind: TrackKind::Audio,
                    ..
                }
            ),
            "{error}"
        );
    }

    #[test]
    fn a_clip_moves_only_between_tracks_of_one_kind() {
        let error = refused(Op::MoveClip {
            timeline: "t1".into(),
            id: "c1".into(),
            track: "A1".into(),
            start: 200,
        });
        assert_eq!(
            error,
            OpError::WrongKind {
                track: "A1".into(),
                kind: TrackKind::Audio
            }
        );
    }

    #[test]
    fn a_clip_lasts_at_least_a_frame() {
        for length in [0, -1] {
            let error = refused(insert("V1", clip("", "m1", 100, length)));
            assert_eq!(
                error,
                OpError::OutOfSource {
                    media: "m1".into(),
                    why: "length"
                }
            );
            assert_eq!(error.to_string(), "the clip lasts no frame");
        }
    }

    #[test]
    fn a_clip_shows_only_what_is_in_its_media() {
        // m1 lasts 250 frames: all of them fit, and one more does not.
        let mut project = Project::sample();
        apply(&mut project, insert("V1", clip("", "m1", 100, 250))).unwrap();
        let past_end = OpError::OutOfSource {
            media: "m1".into(),
            why: "past_end",
        };
        let error = refused(insert("V1", clip("", "m1", 100, 251)));
        assert_eq!(error, past_end);
        assert_eq!(
            error.to_string(),
            "the clip goes on past the end of media m1"
        );
        // From the last frame, one frame fits and two do not.
        let mut late = clip("", "m1", 100, 1);
        late.source_in_mut().unwrap().ticks = Rate { num: 25, den: 1 }.ticks_of(249, SCALE);
        apply(&mut Project::sample(), insert("V1", late.clone())).unwrap();
        late.length = 2;
        assert_eq!(refused(insert("V1", late)), past_end);
        let mut early = clip("", "m1", 100, 10);
        early.source_in_mut().unwrap().ticks = -1;
        let error = refused(insert("V1", early));
        assert_eq!(
            error,
            OpError::OutOfSource {
                media: "m1".into(),
                why: "before_start"
            }
        );
        assert_eq!(
            error.to_string(),
            "the clip begins before the start of media m1"
        );
        // A trim is checked so too.
        let error = refused(Op::TrimClip {
            timeline: "t1".into(),
            id: "c1".into(),
            source_in: Some(Time {
                ticks: 15360,
                scale: SCALE,
            }),
            start: 0,
            length: 226,
        });
        assert_eq!(error, past_end);
    }

    #[test]
    fn a_clip_much_slower_than_its_media_never_reads_at_its_end() {
        // m2 lasts 10000 ticks of 1/1000: at 1/100 of its speed, a frame of 25 a second is 0.4
        // of a tick, and two frames from its end show nothing but its end.
        let mut project = Project::sample();
        let mut coarse = media("m2", true, true);
        coarse.facts.duration = Time {
            ticks: 10_000,
            scale: 1000,
        };
        apply(
            &mut project,
            Op::AddMedia {
                media: coarse,
                index: None,
            },
        )
        .unwrap();
        let slow = |ticks, length| {
            let mut clip = Clip::of_media("", "m2", Time { ticks, scale: 1000 }, 150, length);
            clip.speed = Speed { num: 1, den: 100 };
            insert("V1", clip)
        };
        let past_end = OpError::OutOfSource {
            media: "m2".into(),
            why: "past_end",
        };
        assert_eq!(refused_in(project.clone(), slow(10_000, 2)), past_end);
        // Four frames from a tick before the end end at its end, and the last of them shows it.
        assert_eq!(refused_in(project.clone(), slow(9_999, 4)), past_end);
        apply(&mut project.clone(), slow(9_998, 4)).unwrap();
        apply(&mut project, slow(9_999, 2)).unwrap();
    }

    #[test]
    fn a_clip_counts_its_source_in_the_scale_of_its_media() {
        let mut other = clip("", "m1", 100, 10);
        other.source_in_mut().unwrap().scale = 90000;
        assert_eq!(
            refused(insert("V1", other)),
            OpError::Scale {
                scale: 90000,
                media_scale: SCALE
            }
        );
        let mut none = clip("", "m1", 100, 10);
        none.source_in_mut().unwrap().scale = 0;
        let error = refused(insert("V1", none));
        assert_eq!(
            error,
            OpError::Scale {
                scale: 0,
                media_scale: SCALE
            }
        );
        assert_eq!(
            error.to_string(),
            "a time cannot count ticks of 1/0 of a second"
        );
        let mut endless = media("", true, true);
        endless.facts.duration.scale = 0;
        let error = refused(Op::AddMedia {
            media: endless,
            index: None,
        });
        assert!(matches!(error, OpError::Scale { scale: 0, .. }), "{error}");
    }

    #[test]
    fn two_clips_of_a_track_cover_no_frame_in_common() {
        assert_eq!(
            refused(insert("V1", clip("", "m1", 99, 10))),
            OpError::Overlap { with: "c1".into() }
        );
        // A clip may start on the frame after another ends.
        apply(
            &mut Project::sample(),
            insert("V1", clip("", "m1", 100, 10)),
        )
        .unwrap();
        // A clip on another track does not count, nor does the clip itself when it moves.
        apply(
            &mut Project::sample(),
            insert("A1", clip("", "m1", 100, 10)),
        )
        .unwrap();
        let project = sample_with(vec![insert("V1", clip("", "m1", 100, 50))]);
        let shift = Op::MoveClip {
            timeline: "t1".into(),
            id: "c1".into(),
            track: "V1".into(),
            start: 50,
        };
        assert_eq!(
            refused_in(project.clone(), shift),
            OpError::Overlap { with: "c3".into() }
        );
        let nudge = Op::MoveClip {
            timeline: "t1".into(),
            id: "c3".into(),
            track: "V1".into(),
            start: 120,
        };
        apply(&mut project.clone(), nudge).unwrap();
        // Two clips of a track that is added are checked against each other.
        let error = refused(Op::AddTrack {
            timeline: "t1".into(),
            track: track(
                "",
                TrackKind::Video,
                vec![clip("", "m1", 5, 10), clip("x", "m1", 0, 10)],
            ),
            index: None,
        });
        assert_eq!(error, OpError::Overlap { with: "x".into() });
    }

    #[test]
    fn a_clip_starts_no_earlier_than_the_timeline() {
        assert_eq!(
            refused(insert("V1", clip("", "m1", -1, 10))),
            OpError::OutOfTimeline { start: -1 }
        );
        let error = refused(Op::MoveClip {
            timeline: "t1".into(),
            id: "c1".into(),
            track: "V1".into(),
            start: -5,
        });
        assert_eq!(error, OpError::OutOfTimeline { start: -5 });
    }

    #[test]
    fn media_that_a_clip_uses_stays() {
        let error = refused(Op::RemoveMedia { id: "m1".into() });
        assert_eq!(
            error,
            OpError::InUse {
                what: "media",
                id: "m1".into(),
                by: "c1".into()
            }
        );
    }

    #[test]
    fn an_id_that_is_held_is_not_given_again() {
        let cases = [
            (insert("V1", clip("c2", "m1", 100, 10)), "clip", "c2"),
            (
                Op::AddMedia {
                    media: media("m1", true, true),
                    index: None,
                },
                "media",
                "m1",
            ),
            (
                Op::AddTimeline {
                    timeline: timeline("t1", vec![]),
                    index: None,
                },
                "timeline",
                "t1",
            ),
            (
                Op::AddTrack {
                    timeline: "t1".into(),
                    track: track("A1", TrackKind::Audio, vec![]),
                    index: None,
                },
                "track",
                "A1",
            ),
            (
                Op::AddTimeline {
                    timeline: timeline(
                        "",
                        vec![
                            track("V1", TrackKind::Video, vec![]),
                            track("V1", TrackKind::Video, vec![]),
                        ],
                    ),
                    index: None,
                },
                "track",
                "V1",
            ),
            (
                Op::AddTimeline {
                    timeline: timeline(
                        "",
                        vec![track("", TrackKind::Video, vec![clip("c1", "m1", 0, 10)])],
                    ),
                    index: None,
                },
                "clip",
                "c1",
            ),
        ];
        for (op, what, id) in cases {
            assert_eq!(
                refused(op),
                OpError::Taken {
                    what,
                    id: id.into()
                }
            );
        }
    }

    #[test]
    fn a_thing_goes_no_further_than_the_end_of_its_list() {
        let error = refused(Op::AddMedia {
            media: media("", true, true),
            index: Some(2),
        });
        assert_eq!(error, OpError::OutOfList { at: 2, len: 1 });
        let error = refused(Op::AddTrack {
            timeline: "t1".into(),
            track: track("", TrackKind::Audio, vec![]),
            index: Some(3),
        });
        assert_eq!(error, OpError::OutOfList { at: 3, len: 2 });
    }

    #[test]
    fn a_timeline_has_a_whole_rate() {
        let mut stopped = timeline("", vec![]);
        stopped.rate.num = 0;
        let error = refused(Op::AddTimeline {
            timeline: stopped,
            index: None,
        });
        assert_eq!(error, OpError::ZeroRate);
    }

    #[test]
    fn an_integer_that_javascript_would_not_read_exactly_is_refused() {
        let too_large = |what| OpError::TooLarge { what };
        assert_eq!(
            refused(insert("V1", clip("", "m1", LARGEST + 1, 10))),
            too_large("start")
        );
        assert_eq!(
            refused(insert("V1", clip("", "m1", LARGEST - 5, 10))),
            too_large("end")
        );
        assert_eq!(
            refused(insert("V1", clip("", "m1", 100, i64::MAX))),
            too_large("length")
        );
        let mut far = clip("", "m1", 100, 10);
        far.source_in_mut().unwrap().ticks = -LARGEST - 1;
        assert_eq!(refused(insert("V1", far)), too_large("source_in"));
        let mut huge = media("", true, true);
        huge.identity.size = 1 << 53;
        assert_eq!(
            refused(Op::AddMedia {
                media: huge,
                index: None,
            }),
            too_large("size")
        );
        let mut old = media("", true, true);
        old.identity.modified_us = i64::MIN;
        assert_eq!(
            refused(Op::AddMedia {
                media: old,
                index: None,
            }),
            too_large("modified_us")
        );
        let mut long = media("", true, true);
        long.facts.duration.ticks = LARGEST + 1;
        assert_eq!(
            refused(Op::AddMedia {
                media: long,
                index: None,
            }),
            too_large("duration")
        );
        // 2^53 - 1 itself is read exactly.
        let mut largest = media("", true, true);
        largest.identity.size = LARGEST.unsigned_abs();
        apply(
            &mut Project::sample(),
            Op::AddMedia {
                media: largest,
                index: None,
            },
        )
        .unwrap();

        // The last number that next_id can be is 2^53 - 1, so the last id it makes ends in one
        // below that.
        let mut project = Project::sample();
        project.next_id = LARGEST.unsigned_abs() - 1;
        apply(&mut project, insert("V1", clip("", "m1", 100, 10))).unwrap();
        assert_eq!(project.next_id, LARGEST.unsigned_abs());
        let error = refused_in(project.clone(), insert("V1", clip("", "m1", 110, 10)));
        assert_eq!(error, OpError::IdsExhausted);
        assert_eq!(error.to_string(), "the engine has made all the ids it can");
        // A project in which the engine has made its last id is read back as it was.
        let made = project.clone();
        project.validate().unwrap();
        assert_eq!(project, made);
    }

    #[test]
    fn media_lasts_no_less_than_no_time_and_its_picture_has_a_whole_rate() {
        let mut backwards = media("", true, true);
        backwards.facts.duration.ticks = -1;
        let error = refused(Op::AddMedia {
            media: backwards,
            index: None,
        });
        assert_eq!(error, OpError::NegativeDuration { ticks: -1 });
        let mut still = media("", true, true);
        still.facts.video.as_mut().unwrap().rate.num = 0;
        let error = refused(Op::AddMedia {
            media: still,
            index: None,
        });
        assert_eq!(error, OpError::ZeroRate);
        // Media of no time at all may be taken in, though no clip can be cut from it.
        let mut empty = media("", true, true);
        empty.facts.duration.ticks = 0;
        let mut project = sample_with(vec![Op::AddMedia {
            media: empty,
            index: None,
        }]);
        let error = apply(&mut project, insert("V1", clip("", "m3", 100, 1))).unwrap_err();
        assert!(matches!(
            error,
            OpError::OutOfSource {
                why: "past_end",
                ..
            }
        ));
    }

    #[test]
    fn a_refused_operation_leaves_the_project_and_next_id_as_they_were() {
        // The timeline and its first clip are named before the second clip is refused.
        let error = refused(Op::AddTimeline {
            timeline: timeline(
                "",
                vec![track(
                    "",
                    TrackKind::Video,
                    vec![clip("", "m1", 0, 10), clip("", "m9", 20, 10)],
                )],
            ),
            index: None,
        });
        assert_eq!(
            error,
            OpError::Missing {
                what: "media",
                id: "m9".into()
            }
        );
    }

    #[test]
    fn every_operation_is_written_with_the_names_that_other_languages_read() {
        let source_in = Time {
            ticks: 0,
            scale: SCALE,
        };
        // On the heap: eleven operations, each as large as the largest kind, which grows as a
        // clip holds more, come near the most that clippy lets a table on the stack hold.
        let ops = vec![
            (
                Op::AddMedia {
                    media: media("m1", true, false),
                    index: Some(0),
                },
                "add_media",
            ),
            (Op::RemoveMedia { id: "m1".into() }, "remove_media"),
            (
                Op::AddTimeline {
                    timeline: timeline("t2", vec![track("V1", TrackKind::Video, vec![])]),
                    index: None,
                },
                "add_timeline",
            ),
            (Op::RemoveTimeline { id: "t1".into() }, "remove_timeline"),
            (
                Op::AddTrack {
                    timeline: "t1".into(),
                    track: track("A2", TrackKind::Audio, vec![clip("c5", "m1", 0, 1)]),
                    index: Some(1),
                },
                "add_track",
            ),
            (
                Op::RemoveTrack {
                    timeline: "t1".into(),
                    id: "A1".into(),
                },
                "remove_track",
            ),
            (insert("V1", clip("", "m1", 100, 10)), "insert_clip"),
            (
                Op::RemoveClip {
                    timeline: "t1".into(),
                    id: "c1".into(),
                },
                "remove_clip",
            ),
            (
                Op::MoveClip {
                    timeline: "t1".into(),
                    id: "c1".into(),
                    track: "V1".into(),
                    start: 5,
                },
                "move_clip",
            ),
            (
                Op::TrimClip {
                    timeline: "t1".into(),
                    id: "c1".into(),
                    source_in: Some(source_in),
                    start: 5,
                    length: 7,
                },
                "trim_clip",
            ),
            (
                Op::SetProxy {
                    media: "m1".into(),
                    proxy: Some(proxy("C:/cache/m1.mov")),
                },
                "set_proxy",
            ),
        ];
        for (op, tag) in ops {
            let value = serde_json::to_value(&op).unwrap();
            assert_eq!(value["op"], tag, "{value}");
            assert_eq!(serde_json::from_value::<Op>(value).unwrap(), op);
        }
        let value = serde_json::to_value(Op::TrimClip {
            timeline: "t1".into(),
            id: "c1".into(),
            source_in: Some(source_in),
            start: 5,
            length: 7,
        })
        .unwrap();
        let expected = serde_json::json!({
            "op": "trim_clip",
            "timeline": "t1",
            "id": "c1",
            "source_in": { "ticks": 0, "scale": 15360 },
            "start": 5,
            "length": 7,
        });
        assert_eq!(value, expected);
    }

    #[test]
    fn an_addition_is_written_whole_and_an_index_of_none_as_null() {
        let value = serde_json::to_value(Op::AddMedia {
            media: media("m2", false, true),
            index: None,
        })
        .unwrap();
        let expected = serde_json::json!({
            "op": "add_media",
            "media": {
                "id": "m2",
                "path": "C:/media/talk.mp4",
                "identity": {
                    "size": 12_500_000,
                    "modified_us": 1_790_000_000_000_000_i64,
                    "digest": "0".repeat(64),
                },
                "facts": {
                    "duration": { "ticks": 153_600, "scale": 15360 },
                    "video": null,
                    "audio": { "rate": 48000, "channels": 2, "codec": "aac" },
                },
                "name": "talk.mp4",
                "bin": null,
                "mark_in": null,
                "mark_out": null,
                "color_override": {
                    "input": null, "levels": "auto", "lut": { "1d": null, "3d": null }, "inverse_drt": true,
                },
            },
            "index": null,
        });
        assert_eq!(value, expected);

        let value = serde_json::to_value(Op::AddTimeline {
            timeline: timeline(
                "t2",
                vec![track("V1", TrackKind::Video, vec![clip("c5", "m1", 0, 1)])],
            ),
            index: Some(1),
        })
        .unwrap();
        let expected = serde_json::json!({
            "op": "add_timeline",
            "timeline": {
                "id": "t2",
                "name": "Timeline 2",
                "rate": { "num": 25, "den": 1 },
                "width": 1920,
                "height": 1080,
                "sample_rate": 48000,
                "tracks": [{
                    "id": "V1",
                    "kind": "video",
                    "name": "V1",
                    "enabled": true,
                    "locked": false,
                    "clips": [{
                        "id": "c5",
                        "start": 0,
                        "length": 1,
                        "source": { "kind": "media", "media": "m1", "in": { "ticks": 0, "scale": 15360 } },
                        "enabled": true,
                        "speed": { "num": 1, "den": 1 },
                        "reverse": false,
                        "link": null,
                        "transform": { "x": 0.0, "y": 0.0, "scale": 1.0, "rotation": 0.0, "opacity": 1.0 },
                        "gain_db": 0.0,
                        "pan": 0.0,
                        "fade_in": 0,
                        "fade_out": 0,
                        "grade": { "nodes": [], "links": [{ "from": "source", "to": "output", "kind": "rgb", "input": 0 }] },
                        "group": null,
                    }],
                    "transitions": [],
                }],
                "grade": { "nodes": [], "links": [{ "from": "source", "to": "output", "kind": "rgb", "input": 0 }] },
            },
            "index": 1,
        });
        let mut expected = expected;
        let written = crate::audio::written::with;
        written(&mut expected["timeline"], crate::audio::written::timeline());
        written(
            &mut expected["timeline"]["tracks"][0]["clips"][0],
            crate::audio::written::clip(),
        );
        // And what schema 5 adds to a clip: no crop, and the normal composite mode.
        let clip = &mut expected["timeline"]["tracks"][0]["clips"][0];
        clip["crop"] = serde_json::to_value(Crop::NONE).unwrap();
        clip["composite"] = "normal".into();
        assert_eq!(value, expected);
    }

    #[test]
    fn an_index_that_is_left_out_is_none() {
        let value = serde_json::json!({
            "op": "add_track",
            "timeline": "t1",
            "track": {
                "id": "", "kind": "video", "name": "", "enabled": true, "locked": false,
                "clips": [], "transitions": [],
            },
        });
        let op: Op = serde_json::from_value(value).unwrap();
        let Op::AddTrack { index, .. } = op else {
            panic!("{op:?}")
        };
        assert_eq!(index, None);
    }

    #[test]
    fn a_field_that_is_not_known_is_refused_in_an_operation() {
        let value = serde_json::json!({
            "op": "remove_clip", "timeline": "t1", "id": "c1", "colour": "red",
        });
        let error = serde_json::from_value::<Op>(value).unwrap_err();
        assert!(error.to_string().contains("colour"), "{error}");
        let value = serde_json::json!({
            "op": "insert_clip", "timeline": "t1", "track": "V1",
            "clip": {
                "id": "", "media": "m1", "source_in": { "ticks": 0, "scale": 15360 },
                "start": 0, "length": 1, "colour": "red",
            },
        });
        assert!(serde_json::from_value::<Op>(value).is_err());
        let value = serde_json::json!({ "op": "paint_clip", "timeline": "t1", "id": "c1" });
        assert!(serde_json::from_value::<Op>(value).is_err());
    }

    #[test]
    fn an_error_is_written_with_its_reason_its_message_and_its_fields() {
        let value = serde_json::to_value(OpError::Overlap { with: "c1".into() }).unwrap();
        let expected = serde_json::json!({
            "reason": "overlap",
            "with": "c1",
            "message": "the clip covers frames that clip c1 covers",
        });
        assert_eq!(value, expected);
        let value = serde_json::to_value(OpError::ZeroRate).unwrap();
        assert_eq!(value["reason"], "zero_rate");
        assert_eq!(value["message"], "a rate of frames has a 0 in it");
        let value = serde_json::to_value(OpError::NoStream {
            media: "m2".into(),
            kind: TrackKind::Audio,
        })
        .unwrap();
        assert_eq!(value["reason"], "no_stream");
        assert_eq!(value["kind"], "audio");
        let value = serde_json::to_value(OpError::OutOfTimeline { start: -1 }).unwrap();
        assert_eq!(value["reason"], "out_of_timeline");
        assert_eq!(value["start"], -1);

        let id = || Id::from("x");
        let kind = TrackKind::Video;
        let every = [
            (
                OpError::Missing {
                    what: "clip",
                    id: id(),
                },
                "missing",
            ),
            (
                OpError::Taken {
                    what: "clip",
                    id: id(),
                },
                "taken",
            ),
            (OpError::OutOfList { at: 1, len: 0 }, "out_of_list"),
            (OpError::NoStream { media: id(), kind }, "no_stream"),
            (OpError::WrongKind { track: id(), kind }, "wrong_kind"),
            (
                OpError::OutOfSource {
                    media: id(),
                    why: "past_end",
                },
                "out_of_source",
            ),
            (OpError::NegativeDuration { ticks: -1 }, "negative_duration"),
            (OpError::Reserved { id: id() }, "reserved"),
            (OpError::IdsExhausted, "ids_exhausted"),
            (OpError::Dollar { id: id() }, "dollar"),
            (OpError::NoId, "no_id"),
            (
                OpError::Scale {
                    scale: 1,
                    media_scale: 2,
                },
                "scale",
            ),
            (OpError::Overlap { with: id() }, "overlap"),
            (OpError::OutOfTimeline { start: -1 }, "out_of_timeline"),
            (
                OpError::InUse {
                    what: "media",
                    id: id(),
                    by: id(),
                },
                "in_use",
            ),
            (OpError::TooLarge { what: "start" }, "too_large"),
            (OpError::ZeroRate, "zero_rate"),
            (OpError::SubtitleShown { track: id() }, "subtitle_shown"),
        ];
        for (error, reason) in every {
            let value = serde_json::to_value(&error).unwrap();
            assert_eq!(value["reason"], reason);
            assert_eq!(value["message"], error.to_string());
        }
    }

    #[test]
    fn media_with_one_stream_goes_on_a_track_of_its_kind() {
        let mut project = sample_with(vec![
            Op::AddMedia {
                media: media("", false, true),
                index: None,
            },
            Op::AddMedia {
                media: media("", true, false),
                index: None,
            },
        ]);
        apply(&mut project, insert("A1", clip("", "m3", 100, 10))).unwrap();
        apply(&mut project, insert("V1", clip("", "m4", 100, 10))).unwrap();
    }

    /// The sample as it is written, changed by `change`, and read back.
    fn read(change: impl FnOnce(&mut serde_json::Value)) -> Result<Project, ReadError> {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        change(&mut value);
        Project::from_value(value)
    }

    /// Why the sample, changed by `change`, is not valid.
    fn invalid(change: impl FnOnce(&mut serde_json::Value)) -> Invalid {
        match read(change) {
            Err(ReadError::Invalid(invalid)) => invalid,
            other => panic!("{other:?}"),
        }
    }

    fn wrong(what: &'static str, id: &str, error: OpError) -> Invalid {
        Invalid {
            what,
            id: id.into(),
            error,
        }
    }

    /// The first clip of the sample, as it is written.
    fn c1(value: &mut serde_json::Value) -> &mut serde_json::Value {
        &mut value["timelines"][0]["tracks"][0]["clips"][0]
    }

    /// A project that is read in a mess that can be put right: the clips of V1 out of order,
    /// media that no clip uses, and `next_id` below the numbers of its ids.
    fn messy() -> Project {
        read(|value| {
            value["next_id"] = 1.into();
            let mut later = c1(value).clone();
            later["id"] = "c4".into();
            later["start"] = 150.into();
            let clips = value["timelines"][0]["tracks"][0]["clips"]
                .as_array_mut()
                .unwrap();
            clips.insert(0, later);
            let mut unused = value["media"][0].clone();
            unused["id"] = "m5".into();
            value["media"].as_array_mut().unwrap().push(unused);
        })
        .unwrap()
    }

    #[test]
    fn a_valid_project_is_read_as_it_was() {
        assert_eq!(read(|_| {}).unwrap(), Project::sample());
        let mut project = Project::sample();
        project.validate().unwrap();
        assert_eq!(project, Project::sample());
    }

    #[test]
    fn a_project_is_read_with_the_clips_of_each_track_in_order() {
        let project = messy();
        assert_eq!(starts(&project, 0), [0, 150]);
        assert_eq!(project.timelines[0].tracks[0].clips[1].id, "c4");
    }

    #[test]
    fn a_project_is_read_with_next_id_above_the_ids_that_the_engine_could_have_made() {
        let mut project = messy();
        assert_eq!(project.next_id, 6, "above m5");
        apply(&mut project, insert("V1", clip("", "m1", 100, 10))).unwrap();
        assert_eq!(project.timelines[0].tracks[0].clips[1].id, "c6");
        // The id of a track counts too; one with a number that the engine never makes does not.
        let project = read(|value| {
            value["timelines"][0]["tracks"][1]["id"] = "c7".into();
            value["media"][0]["id"] = "m9007199254740991".into();
            c1(value)["source"]["media"] = "m9007199254740991".into();
            value["timelines"][0]["tracks"][1]["clips"][0]["source"]["media"] =
                "m9007199254740991".into();
        })
        .unwrap();
        assert_eq!(project.next_id, 8);
    }

    #[test]
    fn every_removal_from_a_project_that_was_read_is_taken_back() {
        let project = messy();
        let mut removals = vec![
            Op::RemoveTimeline { id: "t1".into() },
            Op::RemoveMedia { id: "m5".into() },
        ];
        for track in &project.timelines[0].tracks {
            removals.push(Op::RemoveTrack {
                timeline: "t1".into(),
                id: track.id.clone(),
            });
            for clip in &track.clips {
                removals.push(Op::RemoveClip {
                    timeline: "t1".into(),
                    id: clip.id.clone(),
                });
                removals.push(Op::TrimClip {
                    timeline: "t1".into(),
                    id: clip.id.clone(),
                    source_in: clip.source_in(),
                    start: clip.start + 300,
                    length: 1,
                });
            }
        }
        for op in removals {
            let mut changed = project.clone();
            let inverse = apply(&mut changed, op.clone()).unwrap();
            apply(&mut changed, inverse).unwrap_or_else(|e| panic!("{op:?}: {e}"));
            assert_eq!(changed, project, "{op:?}");
        }
    }

    #[test]
    fn a_clip_that_is_read_is_checked_as_an_inserted_one_is() {
        let past_end = OpError::OutOfSource {
            media: "m1".into(),
            why: "past_end",
        };
        let error = invalid(|value| c1(value)["length"] = 251.into());
        assert_eq!(error, wrong("clip", "c1", past_end));
        assert_eq!(
            error.to_string(),
            "clip c1: the clip goes on past the end of media m1"
        );
        let error = invalid(|value| c1(value)["source"]["in"]["scale"] = 90000.into());
        let scale = OpError::Scale {
            scale: 90000,
            media_scale: SCALE,
        };
        assert_eq!(error, wrong("clip", "c1", scale));
        let error = invalid(|value| c1(value)["start"] = (-1).into());
        assert_eq!(
            error,
            wrong("clip", "c1", OpError::OutOfTimeline { start: -1 })
        );
        let error = invalid(|value| c1(value)["start"] = (LARGEST + 1).into());
        let too_large = OpError::TooLarge { what: "start" };
        assert_eq!(error, wrong("clip", "c1", too_large));
        let error = invalid(|value| c1(value)["source"]["media"] = "m9".into());
        assert_eq!(error, wrong("clip", "c1", missing("media", "m9")));
        let error = invalid(|value| value["media"][0]["facts"]["video"] = serde_json::Value::Null);
        let no_stream = OpError::NoStream {
            media: "m1".into(),
            kind: TrackKind::Video,
        };
        assert_eq!(error, wrong("clip", "c1", no_stream));
        let error = invalid(|value| {
            let mut second = c1(value).clone();
            second["id"] = "c3".into();
            second["start"] = 99.into();
            value["timelines"][0]["tracks"][0]["clips"]
                .as_array_mut()
                .unwrap()
                .push(second);
        });
        assert_eq!(
            error,
            wrong("clip", "c3", OpError::Overlap { with: "c1".into() })
        );
    }

    #[test]
    fn media_that_is_read_is_checked_as_added_media_is() {
        let error = invalid(|value| value["media"][0]["facts"]["duration"]["scale"] = 0.into());
        let scale = OpError::Scale {
            scale: 0,
            media_scale: 0,
        };
        assert_eq!(error, wrong("media", "m1", scale));
        let error = invalid(|value| value["media"][0]["facts"]["duration"]["ticks"] = (-1).into());
        assert_eq!(
            error,
            wrong("media", "m1", OpError::NegativeDuration { ticks: -1 })
        );
        let error = invalid(|value| value["media"][0]["identity"]["size"] = (1_u64 << 53).into());
        assert_eq!(
            error,
            wrong("media", "m1", OpError::TooLarge { what: "size" })
        );
        // A rate with a 0 in it is refused as it is read; one made in code, by validate.
        let mut project = Project::sample();
        project.media[0].facts.video.as_mut().unwrap().rate.den = 0;
        assert_eq!(
            project.validate().unwrap_err(),
            wrong("media", "m1", OpError::ZeroRate)
        );
        let mut project = Project::sample();
        project.timelines[0].rate.num = 0;
        assert_eq!(
            project.validate().unwrap_err(),
            wrong("timeline", "t1", OpError::ZeroRate)
        );
    }

    #[test]
    fn every_thing_that_is_read_has_an_id_of_its_own() {
        let error = invalid(|value| c1(value)["id"] = "".into());
        assert_eq!(error, wrong("clip", "", OpError::NoId));
        assert_eq!(
            error.to_string(),
            "a clip of the project: the thing has no id"
        );
        let error = invalid(|value| value["timelines"][0]["id"] = "".into());
        assert_eq!(error, wrong("timeline", "", OpError::NoId));
        let error = invalid(|value| {
            value["timelines"][0]["tracks"][1]["clips"][0]["id"] = "c1".into();
        });
        assert_eq!(error, wrong("clip", "c1", taken("clip", "c1")));
        let error = invalid(|value| value["timelines"][0]["tracks"][1]["id"] = "V1".into());
        assert_eq!(error, wrong("track", "V1", taken("track", "V1")));
        let error = invalid(|value| {
            let media = value["media"][0].clone();
            value["media"].as_array_mut().unwrap().push(media);
        });
        assert_eq!(error, wrong("media", "m1", taken("media", "m1")));
        let error = invalid(|value| value["next_id"] = (1_u64 << 53).into());
        let too_large = OpError::TooLarge { what: "next_id" };
        assert_eq!(error, wrong("project", "", too_large));
        assert_eq!(
            error.to_string(),
            "the project: the next_id is further than 2^53 - 1 from 0"
        );
    }

    fn proxy(path: &str) -> Proxy {
        Proxy {
            path: path.into(),
            width: 1920,
            height: 1080,
            codec: "hevc".into(),
            digest_of_source: "0".repeat(64),
        }
    }

    #[test]
    fn a_proxy_that_is_set_is_taken_back_by_its_inverse() {
        let mut project = Project::sample();
        let set = Op::SetProxy {
            media: "m1".into(),
            proxy: Some(proxy(r"C:\cache\m1.mov")),
        };
        let (done, inverse) = apply_done(&mut project, set.clone()).unwrap();
        assert_eq!(done, set);
        assert_eq!(
            inverse,
            Op::SetProxy {
                media: "m1".into(),
                proxy: None,
            }
        );
        assert_eq!(project.media[0].proxy, Some(proxy(r"C:\cache\m1.mov")));
        // Another in its place: the inverse brings back the first.
        let other = Op::SetProxy {
            media: "m1".into(),
            proxy: Some(proxy("/cache/m1-b.mov")),
        };
        let back = apply(&mut project, other).unwrap();
        assert_eq!(
            back,
            Op::SetProxy {
                media: "m1".into(),
                proxy: Some(proxy(r"C:\cache\m1.mov")),
            }
        );
        apply(&mut project, back).unwrap();
        apply(&mut project, inverse).unwrap();
        assert_eq!(project, Project::sample());
    }

    #[test]
    fn the_streams_of_sound_that_are_set_are_taken_back_by_their_inverse() {
        let mut project = Project::sample();
        let streams = vec![
            AudioStream {
                index: 1,
                channels: 2,
                layout: Some("stereo".into()),
            },
            AudioStream {
                index: 2,
                channels: 1,
                layout: None,
            },
        ];
        let set = Op::SetMediaStreams {
            id: "m1".into(),
            layout: Some("stereo".into()),
            streams: Some(streams.clone()),
        };
        let (done, inverse) = apply_done(&mut project, set.clone()).unwrap();
        assert_eq!(done, set);
        assert_eq!(
            inverse,
            Op::SetMediaStreams {
                id: "m1".into(),
                layout: None,
                streams: None,
            }
        );
        let audio = project.media[0].facts.audio.as_ref().unwrap();
        assert_eq!(audio.layout.as_deref(), Some("stereo"));
        assert_eq!(audio.streams.as_ref(), Some(&streams));
        // The rest of the facts stay as they were.
        assert_eq!(
            (audio.rate, audio.channels, &*audio.codec),
            (48000, 2, "aac")
        );
        apply(&mut project, inverse).unwrap();
        assert_eq!(project, Project::sample());
    }

    #[test]
    fn the_streams_of_sound_are_set_only_on_media_of_sound_that_is_there() {
        let error = refused(Op::SetMediaStreams {
            id: "m9".into(),
            layout: None,
            streams: Some(vec![]),
        });
        assert_eq!(error, missing("media", "m9"));
        let mut project = Project::sample();
        project.media[0].facts.audio = None;
        let error = refused_in(
            project,
            Op::SetMediaStreams {
                id: "m1".into(),
                layout: None,
                streams: Some(vec![]),
            },
        );
        assert_eq!(
            error,
            OpError::NoStream {
                media: "m1".into(),
                kind: TrackKind::Audio,
            }
        );
        // Left out, they are not read: written so, as `null`.
        let op: Op = serde_json::from_str(r#"{"op":"set_media_streams","id":"m1"}"#).unwrap();
        assert_eq!(
            serde_json::to_value(&op).unwrap(),
            serde_json::json!({"op":"set_media_streams","id":"m1","layout":null,"streams":null})
        );
    }

    #[test]
    fn a_proxy_is_set_on_media_that_is_there_with_an_absolute_path() {
        let error = refused(Op::SetProxy {
            media: "m9".into(),
            proxy: None,
        });
        assert_eq!(error, missing("media", "m9"));
        for path in [
            "cache/m1.mov",
            "m1.mov",
            "C:m1.mov",
            "",
            r"\cache\m1.mov",
            "C:/a\0b",
        ] {
            let error = refused(Op::SetProxy {
                media: "m1".into(),
                proxy: Some(proxy(path)),
            });
            assert_eq!(
                error,
                OpError::NotAbsolute { path: path.into() },
                "{path:?}"
            );
        }
        for path in [
            r"C:\a\m1.mov",
            "c:/a/m1.mov",
            r"\\server\share\m1.mov",
            "/a/m1.mov",
        ] {
            let mut project = Project::sample();
            let set = Op::SetProxy {
                media: "m1".into(),
                proxy: Some(proxy(path)),
            };
            apply(&mut project, set).unwrap();
        }
        // Media that is added with a proxy is checked as one that is set.
        let mut media = media("m2", true, true);
        media.proxy = Some(proxy("m2.mov"));
        let error = refused(Op::AddMedia { media, index: None });
        assert_eq!(
            error.to_string(),
            "the path m2.mov of a proxy is not absolute"
        );
        let value = serde_json::to_value(&error).unwrap();
        assert_eq!(value["reason"], "not_absolute");
        assert_eq!(value["path"], "m2.mov");
    }

    #[test]
    fn a_proxy_is_written_where_there_is_one_and_read_where_there_is_none() {
        let value = serde_json::to_value(Op::SetProxy {
            media: "m1".into(),
            proxy: Some(proxy("/p/m1.mov")),
        })
        .unwrap();
        let expected = serde_json::json!({
            "op": "set_proxy",
            "media": "m1",
            "proxy": {
                "path": "/p/m1.mov", "width": 1920, "height": 1080, "codec": "hevc",
                "digest_of_source": "0".repeat(64),
            },
        });
        assert_eq!(value, expected);
        let none = serde_json::json!({ "op": "set_proxy", "media": "m1", "proxy": null });
        assert_eq!(
            serde_json::from_value::<Op>(none).unwrap(),
            Op::SetProxy {
                media: "m1".into(),
                proxy: None,
            }
        );
        // A project read with a proxy whose path is not absolute is refused.
        let error = invalid(|value| {
            value["media"][0]["proxy"] = serde_json::to_value(proxy("p.mov")).unwrap();
        });
        let not_absolute = OpError::NotAbsolute {
            path: "p.mov".into(),
        };
        assert_eq!(error, wrong("media", "m1", not_absolute));
        // A field of a proxy that is not known is refused.
        let mut value = serde_json::to_value(proxy("/p.mov")).unwrap();
        value["colour"] = "red".into();
        assert!(serde_json::from_value::<Proxy>(value).is_err());
    }

    // The rules of schema 2.

    /// A change to a clip.
    type Change = dyn Fn(&mut Clip);

    fn title(text: &str) -> Source {
        Source::Title {
            text: text.into(),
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
        }
    }

    fn colour() -> Source {
        Source::Color {
            color: Rgba([0, 0, 0, 255]),
        }
    }

    fn range(what: &'static str) -> OpError {
        OpError::OutOfRange { what }
    }

    fn wrong_track(what: &'static str, kind: TrackKind) -> OpError {
        OpError::WrongTrack { what, kind }
    }

    fn dissolve(id: &str, left: &str, right: &str, length: i64, align: Alignment) -> Transition {
        Transition {
            id: id.into(),
            kind: TransitionKind::Dissolve,
            left: left.into(),
            right: right.into(),
            length,
            align,
            fade_in_level_db: crate::audio::CrossfadeLevel::Zero,
            fade_out_level_db: crate::audio::CrossfadeLevel::Zero,
            smooth: None,
        }
    }

    fn cue(id: &str, start: i64, length: i64, text: &str) -> Cue {
        Cue {
            id: id.into(),
            start,
            length,
            text: text.into(),
            words: Vec::new(),
        }
    }

    /// The sample with c3 on V1 right after c1, on frames [100, 200), cut from m1 from 4 seconds
    /// in, where `change` puts it, and with `transitions` on V1; read as a project is read.
    fn with_transitions(
        change: impl FnOnce(&mut Clip),
        transitions: Vec<Transition>,
    ) -> Result<Project, ReadError> {
        let mut c3 = clip("c3", "m1", 100, 100);
        *c3.source_in_mut().unwrap() = Time {
            ticks: 4 * i64::from(SCALE),
            scale: SCALE,
        };
        change(&mut c3);
        let mut project = Project::sample();
        project.timelines[0].tracks[0].clips.push(Shared::new(c3));
        project.timelines[0].tracks[0].transitions = transitions;
        Project::from_value(serde_json::to_value(project).unwrap())
    }

    fn refused_read(result: Result<Project, ReadError>) -> Invalid {
        match result {
            Err(ReadError::Invalid(invalid)) => invalid,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_timeline_is_of_an_even_size_within_bounds_and_of_a_known_sample_rate() {
        for (field, value) in [
            ("width", 1921),
            ("width", 14),
            ("width", 16386),
            ("height", 1081),
            ("height", 0),
            ("sample_rate", 44000),
        ] {
            let error = invalid(|v| v["timelines"][0][field] = value.into());
            let what = if field == "sample_rate" {
                "sample_rate"
            } else {
                field
            };
            assert_eq!(
                error,
                wrong("timeline", "t1", range(what)),
                "{field} {value}"
            );
        }
        for (width, height, rate) in [(16, 16384, 44100), (720, 1280, 96000)] {
            read(|v| {
                v["timelines"][0]["width"] = width.into();
                v["timelines"][0]["height"] = height.into();
                v["timelines"][0]["sample_rate"] = rate.into();
            })
            .unwrap();
        }
        let mut odd = timeline("", vec![]);
        odd.width = 1919;
        let error = refused(Op::AddTimeline {
            timeline: odd,
            index: None,
        });
        assert_eq!(error, range("width"));
        assert_eq!(
            error.to_string(),
            "the width is not an even number from 16 to 16384"
        );
    }

    #[test]
    fn a_track_holds_only_what_its_kind_holds() {
        let add = |track: Track| Op::AddTrack {
            timeline: "t1".into(),
            track,
            index: None,
        };
        let subtitles = Track::new("", TrackKind::Subtitle);
        let error = refused(add(subtitles
            .clone()
            .with_clips(vec![clip("", "m1", 0, 10)])));
        assert_eq!(error, wrong_track("clip", TrackKind::Subtitle));
        let mut cues = Track::new("", TrackKind::Video);
        cues.cues = vec![cue("", 0, 10, "hello")];
        assert_eq!(refused(add(cues)), wrong_track("cue", TrackKind::Video));
        let mut spoken = Track::new("", TrackKind::Audio);
        spoken.language = "en".into();
        assert_eq!(
            refused(add(spoken)),
            wrong_track("language", TrackKind::Audio)
        );
        for tag in ["english", "e", "zh_CN", "zh-", "en-toolongsubtag"] {
            let mut track = subtitles.clone();
            track.language = tag.into();
            assert_eq!(refused(add(track)), range("language"), "{tag}");
        }
        let mut project = Project::sample();
        for tag in ["", "zh", "en-GB", "zh-Hant-TW", "ja"] {
            let mut track = subtitles.clone();
            track.language = tag.into();
            // One track of subtitles is shown at a time.
            track.enabled = tag.is_empty();
            apply(&mut project, add(track)).unwrap();
        }
        let ids: Vec<&str> = project.timelines[0].tracks[2..]
            .iter()
            .map(|r| &*r.id)
            .collect();
        assert_eq!(ids, ["S1", "S2", "S3", "S4", "S5"]);
        let error = refused_in(project, insert("S1", clip("", "m1", 0, 10)));
        assert_eq!(error, wrong_track("clip", TrackKind::Subtitle));
        assert_eq!(error.to_string(), "a clip cannot be on a subtitle track");
    }

    #[test]
    fn a_clip_is_played_within_its_settings() {
        let at_150 = |change: &Change| {
            let mut clip = clip("", "m1", 150, 10);
            change(&mut clip);
            insert("V1", clip)
        };
        let cases: [(&Change, &str); 14] = [
            (
                &|c: &mut Clip| c.speed = Speed { num: 1, den: 101 },
                "speed",
            ),
            (
                &|c: &mut Clip| c.speed = Speed { num: 101, den: 1 },
                "speed",
            ),
            (&|c: &mut Clip| c.transform.scale = 0.0.into(), "transform"),
            (&|c: &mut Clip| c.transform.scale = 16.5.into(), "transform"),
            (
                &|c: &mut Clip| c.transform.opacity = 1.5.into(),
                "transform",
            ),
            (
                &|c: &mut Clip| c.transform.opacity = (-0.1).into(),
                "transform",
            ),
            (&|c: &mut Clip| c.transform.x = f64::NAN.into(), "transform"),
            (
                &|c: &mut Clip| c.transform.rotation = f64::INFINITY.into(),
                "transform",
            ),
            (
                &|c: &mut Clip| c.gain_db = AudioParam::Fixed(-97.0),
                "gain_db",
            ),
            (
                &|c: &mut Clip| c.gain_db = AudioParam::Fixed(24.5),
                "gain_db",
            ),
            (&|c: &mut Clip| c.pan = AudioParam::Fixed(1.5), "pan"),
            (&|c: &mut Clip| c.pan = AudioParam::Fixed(f64::NAN), "pan"),
            (&|c: &mut Clip| (c.fade_in, c.fade_out) = (6, 5), "fade"),
            (&|c: &mut Clip| c.fade_in = -1, "fade"),
        ];
        for (change, what) in cases {
            assert_eq!(refused(at_150(change)), range(what), "{what}");
        }
        let fine: [&Change; 6] = [
            &|c: &mut Clip| c.speed = Speed { num: 1, den: 100 },
            &|c: &mut Clip| c.speed = Speed { num: 20, den: 1 },
            &|c: &mut Clip| {
                c.transform = Placed {
                    x: -2.0,
                    y: 0.25,
                    scale: 16.0,
                    rotation: 720.0,
                    opacity: 0.0,
                }
                .into();
            },
            &|c: &mut Clip| (c.gain_db, c.pan) = ((-96.0).into(), (-1.0).into()),
            &|c: &mut Clip| (c.gain_db, c.pan) = (24.0.into(), 1.0.into()),
            &|c: &mut Clip| (c.fade_in, c.fade_out) = (5, 5),
        ];
        for change in fine {
            apply(&mut Project::sample(), at_150(change)).unwrap();
        }
        // Two frames at 100 times show 200 of the 250 frames of m1.
        let mut fastest = clip("", "m1", 150, 2);
        fastest.speed = Speed { num: 100, den: 1 };
        apply(&mut Project::sample(), insert("V1", fastest)).unwrap();
    }

    #[test]
    fn a_clip_shows_its_media_at_its_speed_forward_or_backward() {
        let past_end = OpError::OutOfSource {
            media: "m1".into(),
            why: "past_end",
        };
        // 100 frames at 25 a second are 4 seconds; m1 lasts 10.
        let fast = |num, den, reverse| {
            let mut clip = clip("", "m1", 150, 100);
            clip.speed = Speed { num, den };
            clip.reverse = reverse;
            insert("V1", clip)
        };
        for reverse in [false, true] {
            apply(&mut Project::sample(), fast(5, 2, reverse)).unwrap();
            assert_eq!(refused(fast(26, 10, reverse)), past_end);
        }
        // Half as fast, 200 frames are 4 seconds of it.
        let mut slow = clip("", "m1", 150, 200);
        slow.speed = Speed { num: 1, den: 2 };
        apply(&mut Project::sample(), insert("V1", slow)).unwrap();
    }

    #[test]
    fn a_title_or_a_colour_is_on_a_track_of_picture() {
        let made = |source, track: &str| insert(track, Clip::new("", source, 150, 50));
        assert_eq!(
            refused(made(title("Hello"), "A1")),
            wrong_track("title", TrackKind::Audio)
        );
        assert_eq!(
            refused(made(colour(), "A1")),
            wrong_track("color", TrackKind::Audio)
        );
        let mut project = Project::sample();
        apply(&mut project, made(title(""), "V1")).unwrap();
        apply(&mut Project::sample(), made(colour(), "V1")).unwrap();
        let long = "字".repeat(1001);
        assert_eq!(refused(made(title(&long), "V1")), range("text"));
        apply(
            &mut Project::sample(),
            made(title(&"字".repeat(1000)), "V1"),
        )
        .unwrap();
        let styled = |change: &dyn Fn(&mut TitleStyle)| {
            let mut source = title("Hello");
            if let Source::Title { style, .. } = &mut source {
                change(style);
            }
            made(source, "V1")
        };
        assert_eq!(
            refused(styled(&|s: &mut TitleStyle| s.size = 0.0.into())),
            range("size")
        );
        assert_eq!(
            refused(styled(&|s: &mut TitleStyle| s.size = 4097.0.into())),
            range("size")
        );
        assert_eq!(
            refused(styled(&|s: &mut TitleStyle| s.x = f64::NAN.into())),
            range("position")
        );
        assert_eq!(
            refused(styled(&|s: &mut TitleStyle| s.y = f64::INFINITY.into())),
            range("position")
        );
        let short = insert("V1", Clip::new("", colour(), 150, 0));
        assert_eq!(refused(short), range("length"));
    }

    #[test]
    fn a_clip_that_is_put_in_a_group_with_no_id_is_given_a_new_one() {
        let mut project = Project::sample();
        let mut linked = clip("", "m1", 150, 10);
        linked.link = Some(String::new());
        let inverse = apply(&mut project, insert("V1", linked.clone())).unwrap();
        let made = &project.timelines[0].tracks[0].clips[1];
        assert_eq!((&*made.id, made.link.as_deref()), ("c3", Some("g4")));
        assert_eq!(project.next_id, 5);
        let mut beside = clip("", "m1", 150, 10);
        beside.link = Some("g4".into());
        apply(&mut project, insert("A1", beside)).unwrap();
        let mut early = clip("", "m1", 300, 10);
        early.link = Some("g9".into());
        assert_eq!(
            refused_in(project.clone(), insert("V1", early)),
            OpError::Reserved { id: "g9".into() }
        );
        let mut dollar = clip("", "m1", 300, 10);
        dollar.link = Some("$g".into());
        assert_eq!(
            refused_in(project.clone(), insert("V1", dollar)),
            OpError::Dollar { id: "$g".into() }
        );

        // Done again, it is put in the group that it was given.
        let mut project = Project::sample();
        let (done, inverse_too) = apply_done(&mut project, insert("V1", linked)).unwrap();
        assert_eq!(inverse_too, inverse);
        let Op::InsertClip { clip, .. } = &done else {
            panic!("{done:?}")
        };
        assert_eq!(clip.link.as_deref(), Some("g4"));

        // A group with no id in a project that is read is refused.
        let error = invalid(|v| c1(v)["link"] = "".into());
        assert_eq!(error, wrong("clip", "c1", OpError::NoId));
        let error = invalid(|v| c1(v)["link"] = "$g".into());
        assert_eq!(
            error,
            wrong("clip", "c1", OpError::Dollar { id: "$g".into() })
        );
        let project = read(|v| c1(v)["link"] = "g40".into()).unwrap();
        assert_eq!(project.next_id, 41);
    }

    #[test]
    fn a_transition_is_between_two_clips_of_its_track_that_meet() {
        let project = with_transitions(
            |_| {},
            vec![dissolve("x5", "c1", "c3", 10, Alignment::Center)],
        )
        .unwrap();
        assert_eq!(project.next_id, 6);
        let refused = |change: fn(&mut Clip), transitions| {
            refused_read(with_transitions(change, transitions))
        };
        let on_v1 = |error| wrong("track", "V1", error);
        assert_eq!(
            refused(
                |_| {},
                vec![dissolve("x5", "c1", "c2", 10, Alignment::Center)]
            ),
            on_v1(missing("clip", "c2"))
        );
        assert_eq!(
            refused(
                |c| c.start = 101,
                vec![dissolve("x5", "c1", "c3", 10, Alignment::Center)]
            ),
            on_v1(OpError::NotAdjacent {
                left: "c1".into(),
                right: "c3".into()
            })
        );
        assert_eq!(
            refused(
                |_| {},
                vec![
                    dissolve("x5", "c1", "c3", 10, Alignment::Center),
                    dissolve("x6", "c1", "c3", 4, Alignment::Start),
                ]
            ),
            on_v1(OpError::CutTaken { with: "x5".into() })
        );
        let mut crossfade = dissolve("x5", "c1", "c3", 10, Alignment::Center);
        crossfade.kind = TransitionKind::Crossfade;
        assert_eq!(
            refused(|_| {}, vec![crossfade]),
            on_v1(wrong_track("crossfade", TrackKind::Video))
        );
        assert_eq!(
            refused(
                |_| {},
                vec![dissolve("x5", "c1", "c3", 0, Alignment::Center)]
            ),
            on_v1(range("length"))
        );
        // Half of 300 is more than the 100 frames of either clip.
        assert_eq!(
            refused(
                |_| {},
                vec![dissolve("x5", "c1", "c3", 300, Alignment::Center)]
            ),
            on_v1(OpError::TooLong {
                transition: "x5".into(),
                clip: "c1".into()
            })
        );
        // Two transitions at the ends of c3 cover 60 and 50 of its 100 frames.
        let error = refused_read(with_transitions(|_| {}, vec![]).and_then(|mut project| {
            let track = &mut project.timelines[0].tracks[0];
            track.clips.push(Shared::new(clip("c4", "m1", 200, 60)));
            track.transitions = vec![
                dissolve("x5", "c1", "c3", 120, Alignment::Center),
                dissolve("x6", "c3", "c4", 100, Alignment::Center),
            ];
            Project::from_value(serde_json::to_value(project).unwrap())
        }));
        assert_eq!(
            error,
            on_v1(OpError::TooLong {
                transition: "x5".into(),
                clip: "c3".into()
            })
        );
    }

    #[test]
    fn a_transition_shows_frames_of_the_media_of_its_clips_beyond_their_ends() {
        let handles = |media: &str| OpError::OutOfSource {
            media: media.into(),
            why: "handles",
        };
        let from_start = |c: &mut Clip| c.source_in_mut().unwrap().ticks = 0;
        // c3 begins at the start of m1: no frame of it is before.
        for align in [Alignment::Center, Alignment::End] {
            let error = refused_read(with_transitions(
                from_start,
                vec![dissolve("x5", "c1", "c3", 10, align)],
            ));
            assert_eq!(error, wrong("track", "V1", handles("m1")), "{align:?}");
        }
        with_transitions(
            from_start,
            vec![dissolve("x5", "c1", "c3", 10, Alignment::Start)],
        )
        .unwrap();
        // c3 played backward shows what is before its start after its end.
        let backward = |c: &mut Clip| {
            c.source_in_mut().unwrap().ticks = 0;
            c.reverse = true;
        };
        with_transitions(
            backward,
            vec![dissolve("x5", "c1", "c3", 10, Alignment::End)],
        )
        .unwrap();
        // c3 ends at the end of m1, at twice its speed: 100 frames are 8 seconds from 2 in.
        let to_end = |c: &mut Clip| {
            c.source_in_mut().unwrap().ticks = 2 * i64::from(SCALE);
            c.speed = Speed { num: 2, den: 1 };
        };
        let mut project = with_transitions(to_end, vec![]).unwrap();
        project.timelines[0].tracks[0]
            .clips
            .push(Shared::new(clip("c4", "m1", 200, 10)));
        project.timelines[0].tracks[0].transitions =
            vec![dissolve("x5", "c3", "c4", 2, Alignment::Start)];
        let error = refused_read(Project::from_value(serde_json::to_value(&project).unwrap()));
        assert_eq!(error, wrong("track", "V1", handles("m1")));
        // A title goes on as long as it is wanted.
        let titled = |c: &mut Clip| c.source = title("Hello");
        with_transitions(titled, vec![dissolve("x5", "c1", "c3", 10, Alignment::End)]).unwrap();
    }

    #[test]
    fn a_clip_that_a_transition_is_at_is_not_moved_trimmed_or_taken_away() {
        let mut project = with_transitions(
            |_| {},
            vec![dissolve("x5", "c1", "c3", 10, Alignment::Center)],
        )
        .unwrap();
        let has = OpError::HasTransition {
            transition: "x5".into(),
        };
        for id in ["c1", "c3"] {
            let ops = [
                Op::RemoveClip {
                    timeline: "t1".into(),
                    id: id.into(),
                },
                Op::MoveClip {
                    timeline: "t1".into(),
                    id: id.into(),
                    track: "V1".into(),
                    start: 400,
                },
                Op::TrimClip {
                    timeline: "t1".into(),
                    id: id.into(),
                    source_in: None,
                    start: 400,
                    length: 5,
                },
            ];
            for op in ops {
                assert_eq!(refused_in(project.clone(), op), has);
            }
        }
        // A track is taken away with its transitions, and they come back with it.
        let before = project.clone();
        let remove = Op::RemoveTrack {
            timeline: "t1".into(),
            id: "V1".into(),
        };
        let inverse = apply(&mut project, remove).unwrap();
        apply(&mut project, inverse).unwrap();
        assert_eq!(project, before);
    }

    #[test]
    fn the_transitions_of_a_track_are_read_in_the_order_of_their_cuts() {
        let mut project = with_transitions(|_| {}, vec![]).unwrap();
        let track = &mut project.timelines[0].tracks[0];
        track.clips.push(Shared::new(clip("c4", "m1", 200, 10)));
        track.transitions = vec![
            dissolve("x6", "c3", "c4", 2, Alignment::Start),
            dissolve("x5", "c1", "c3", 2, Alignment::Center),
        ];
        let read = Project::from_value(serde_json::to_value(&project).unwrap()).unwrap();
        let ids: Vec<&str> = read.timelines[0].tracks[0]
            .transitions
            .iter()
            .map(|x| &*x.id)
            .collect();
        assert_eq!(ids, ["x5", "x6"]);
        assert_eq!(read.next_id, 7);
    }

    #[test]
    fn a_subtitle_lasts_a_frame_says_something_and_covers_no_other() {
        let add = |cues: Vec<Cue>| {
            let mut track = Track::new("", TrackKind::Subtitle);
            track.cues = cues;
            Op::AddTrack {
                timeline: "t1".into(),
                track,
                index: None,
            }
        };
        let error = refused(add(vec![cue("", 0, 10, "a"), cue("", 9, 10, "b")]));
        assert_eq!(error, OpError::CueOverlap { with: "q3".into() });
        assert_eq!(refused(add(vec![cue("", 0, 10, "")])), range("text"));
        let long = "あ".repeat(1001);
        assert_eq!(refused(add(vec![cue("", 0, 10, &long)])), range("text"));
        assert_eq!(refused(add(vec![cue("", 0, 0, "a")])), range("length"));
        assert_eq!(refused(add(vec![cue("", -1, 5, "a")])), range("start"));
        assert_eq!(
            refused(add(vec![cue("", LARGEST, 5, "a")])),
            OpError::TooLarge { what: "end" }
        );
        // As long a text as may be, and a subtitle that ends at the largest frame, are taken.
        let longest = "あ".repeat(1000);
        apply(&mut Project::sample(), add(vec![cue("", 0, 10, &longest)])).unwrap();
        apply(
            &mut Project::sample(),
            add(vec![cue("", LARGEST - 5, 5, "a")]),
        )
        .unwrap();

        let mut project = Project::sample();
        let op = add(vec![cue("", 20, 10, "b"), cue("q1", 0, 10, "a")]);
        apply(&mut project, op).unwrap();
        let track = &project.timelines[0].tracks[2];
        assert_eq!(track.id, "S1");
        let cues: Vec<(&str, i64)> = track.cues.iter().map(|q| (&*q.id, q.start)).collect();
        assert_eq!(cues, [("q1", 0), ("q3", 20)]);
        assert_eq!(project.next_id, 4);
        // A subtitle is named apart from those of every track.
        let error = refused_in(project, add(vec![cue("q1", 50, 10, "c")]));
        assert_eq!(error, taken("cue", "q1"));
    }

    #[test]
    fn a_bin_is_in_a_bin_that_is_there_and_never_inside_itself() {
        let bins = |list: serde_json::Value| move |v: &mut serde_json::Value| v["bins"] = list;
        let project = read(bins(serde_json::json!([
            { "id": "b1", "name": "Rushes", "parent": null },
            { "id": "b7", "name": "Day 1", "parent": "b1" },
        ])))
        .unwrap();
        assert_eq!(project.next_id, 8);
        let error = invalid(bins(serde_json::json!([
            { "id": "b1", "name": "Rushes", "parent": "b9" },
        ])));
        assert_eq!(error, wrong("bin", "b1", missing("bin", "b9")));
        let error = invalid(bins(serde_json::json!([
            { "id": "b1", "name": "A", "parent": "b2" },
            { "id": "b2", "name": "B", "parent": "b1" },
        ])));
        assert_eq!(
            error,
            wrong("bin", "b1", OpError::Cycle { bin: "b1".into() })
        );
        let error = invalid(bins(serde_json::json!([
            { "id": "b1", "name": "A", "parent": "b1" },
        ])));
        assert_eq!(
            error,
            wrong("bin", "b1", OpError::Cycle { bin: "b1".into() })
        );
        let error = invalid(bins(serde_json::json!([
            { "id": "b1", "name": "A", "parent": null },
            { "id": "b1", "name": "B", "parent": null },
        ])));
        assert_eq!(error, wrong("bin", "b1", taken("bin", "b1")));
        let error = invalid(|v| v["media"][0]["bin"] = "b9".into());
        assert_eq!(error, wrong("media", "m1", missing("bin", "b9")));
        let mut media = media("", true, true);
        media.bin = Some("b9".into());
        assert_eq!(
            refused(Op::AddMedia { media, index: None }),
            missing("bin", "b9")
        );
    }

    #[test]
    fn the_marks_of_media_are_within_it_the_mark_in_first() {
        let marks = |mark_in: Option<i64>, mark_out: Option<i64>| {
            move |v: &mut serde_json::Value| {
                let time = |ticks: Option<i64>| {
                    ticks.map_or(
                        serde_json::Value::Null,
                        |ticks| serde_json::json!({ "ticks": ticks, "scale": SCALE }),
                    )
                };
                v["media"][0]["mark_in"] = time(mark_in);
                v["media"][0]["mark_out"] = time(mark_out);
            }
        };
        let out = wrong(
            "media",
            "m1",
            OpError::OutOfSource {
                media: "m1".into(),
                why: "marks",
            },
        );
        for (mark_in, mark_out) in [
            (Some(100), Some(100)),
            (Some(200), Some(100)),
            (Some(-1), None),
            (None, Some(153_601)),
        ] {
            assert_eq!(
                invalid(marks(mark_in, mark_out)),
                out,
                "{mark_in:?} {mark_out:?}"
            );
        }
        for (mark_in, mark_out) in [(Some(0), Some(153_600)), (Some(100), None), (None, Some(1))] {
            read(marks(mark_in, mark_out)).unwrap();
        }
        let error = invalid(|v| {
            v["media"][0]["mark_in"] = serde_json::json!({ "ticks": 0, "scale": 90000 });
        });
        let scale = OpError::Scale {
            scale: 90000,
            media_scale: SCALE,
        };
        assert_eq!(error, wrong("media", "m1", scale));
    }

    #[test]
    fn a_transition_and_a_subtitle_are_named_apart_from_all_of_their_kind() {
        let error = refused_read(
            with_transitions(
                |_| {},
                vec![dissolve("x5", "c1", "c3", 10, Alignment::Center)],
            )
            .map(|mut project| {
                let mut track = Track::new("V2", TrackKind::Video)
                    .with_clips(vec![clip("c8", "m1", 0, 10), clip("c9", "m1", 10, 10)]);
                track.transitions = vec![dissolve("x5", "c8", "c9", 2, Alignment::Start)];
                project.timelines[0].tracks.push(Shared::new(track));
                project
            })
            .and_then(|project| Project::from_value(serde_json::to_value(project).unwrap())),
        );
        assert_eq!(error, wrong("transition", "x5", taken("transition", "x5")));
    }

    // The operations that set what things are set to.

    /// Apply `op` to `project`, check that its inverse takes it back to what it was but for
    /// `next_id`, and that the inverse of that does it again; and give back the project after it.
    fn round_trip(project: &Project, op: Op) -> Project {
        let shown = format!("{op:?}");
        let mut done = project.clone();
        let inverse = apply(&mut done, op).unwrap_or_else(|e| panic!("{shown}: {e}"));
        let mut undone = done.clone();
        let again = apply(&mut undone, inverse.clone()).unwrap();
        let mut before = project.clone();
        before.next_id = done.next_id;
        assert_eq!(undone, before, "{shown} then {inverse:?}");
        apply(&mut undone, again).unwrap();
        assert_eq!(undone, done, "{shown} done again");
        done
    }

    fn set_clip(id: &str) -> Op {
        Op::SetClip {
            timeline: "t1".into(),
            id: id.into(),
            enabled: None,
            speed: None,
            reverse: None,
            link: None,
            transform: None,
            crop: None,
            composite: None,
            retime_process: None,
            gain_db: None,
            pan: None,
            fade_in: None,
            fade_out: None,
            audio_fade_in: None,
            audio_fade_out: None,
            eq: None,
            effects: None,
            pitch_correction: None,
            pitch: None,
            channels: None,
            source: None,
            name: None,
        }
    }

    /// `set_clip` with its fields changed by `change`.
    fn setting(id: &str, change: impl FnOnce(&mut Op)) -> Op {
        let mut op = set_clip(id);
        change(&mut op);
        op
    }

    /// The sample with a track of subtitles S1, holding q3 on frames [0, 10) and q4 on [20, 30).
    fn with_subtitles() -> Project {
        let mut track = Track::new("", TrackKind::Subtitle);
        track.language = "zh".into();
        track.cues = vec![cue("", 0, 10, "你好"), cue("", 20, 10, "再见")];
        sample_with(vec![Op::AddTrack {
            timeline: "t1".into(),
            track,
            index: None,
        }])
    }

    /// The sample with c3 on V1 right after c1, cut from 4 seconds into m1.
    fn with_c3() -> Project {
        with_transitions(|_| {}, vec![]).unwrap()
    }

    fn add_transition(left: &str, right: &str, length: i64) -> Op {
        Op::AddTransition {
            timeline: "t1".into(),
            track: "V1".into(),
            transition: dissolve("", left, right, length, Alignment::Center),
        }
    }

    fn bin(id: &str, parent: Option<&str>) -> Op {
        Op::AddBin {
            bin: Bin {
                id: id.into(),
                name: "Bin".into(),
                parent: parent.map(Into::into),
            },
            index: None,
        }
    }

    #[test]
    fn a_timeline_is_renamed_resized_and_put_at_another_rate() {
        let set = |change: &dyn Fn(&mut Op)| {
            let mut op = Op::SetTimeline {
                id: "t1".into(),
                name: None,
                rate: None,
                width: None,
                height: None,
                sample_rate: None,
                start_timecode: None,
                multicam: None,
            };
            change(&mut op);
            op
        };
        let op = set(&|op| {
            if let Op::SetTimeline {
                name,
                width,
                height,
                sample_rate,
                ..
            } = op
            {
                *name = Some("Final".into());
                (*width, *height, *sample_rate) = (Some(1080), Some(1920), Some(96000));
            }
        });
        let done = round_trip(&Project::sample(), op);
        let timeline = &done.timelines[0];
        assert_eq!(
            (&*timeline.name, timeline.width, timeline.height),
            ("Final", 1080, 1920)
        );
        // The clips keep their frames: at 10 a second, the 100 frames of c1 are 10 seconds.
        let slower = |num| {
            set(&move |op| {
                if let Op::SetTimeline { rate, .. } = op {
                    *rate = Some(Rate { num, den: 1 });
                }
            })
        };
        let done = round_trip(&Project::sample(), slower(10));
        assert_eq!(done.timelines[0].tracks[0].clips[0].length, 100);
        let past_end = OpError::OutOfSource {
            media: "m1".into(),
            why: "past_end",
        };
        assert_eq!(refused(slower(9)), past_end);
        assert_eq!(refused(slower(0)), OpError::ZeroRate);
        let odd = set(&|op| {
            if let Op::SetTimeline { height, .. } = op {
                *height = Some(1079);
            }
        });
        assert_eq!(refused(odd), range("height"));
        let elsewhere = set(&|op| {
            if let Op::SetTimeline { id, .. } = op {
                *id = "t9".into();
            }
        });
        assert_eq!(refused(elsewhere), missing("timeline", "t9"));
    }

    #[test]
    fn a_track_is_renamed_turned_off_locked_and_given_a_language() {
        let set = |id: &str, name: Option<&str>, locked, language: Option<&str>| Op::SetTrack {
            timeline: "t1".into(),
            id: id.into(),
            name: name.map(Into::into),
            color: None,
            enabled: Some(false),
            locked,
            language: language.map(Into::into),
            mute: None,
            solo: None,
            solo_safe: None,
        };
        let done = round_trip(
            &Project::sample(),
            set("V1", Some("Picture"), Some(true), None),
        );
        let track = &done.timelines[0].tracks[0];
        assert_eq!(
            (&*track.name, track.enabled, track.locked),
            ("Picture", false, true)
        );
        let done = round_trip(&with_subtitles(), set("S1", None, None, Some("en-GB")));
        assert_eq!(done.timelines[0].tracks[2].language, "en-GB");
        assert_eq!(
            refused(set("V1", None, None, Some("zh"))),
            wrong_track("language", TrackKind::Video)
        );
        round_trip(&Project::sample(), set("V1", None, None, Some("")));
        assert_eq!(
            refused_in(with_subtitles(), set("S1", None, None, Some("chinese"))),
            range("language")
        );
        assert_eq!(refused(set("V9", None, None, None)), missing("track", "V9"));
    }

    #[test]
    fn a_clip_is_set_to_play_otherwise_and_is_set_back_by_its_inverse() {
        let op = setting("c1", |op| {
            if let Op::SetClip {
                enabled,
                speed,
                reverse,
                transform,
                gain_db,
                pan,
                fade_in,
                fade_out,
                ..
            } = op
            {
                *enabled = Some(false);
                *speed = Some(Speed { num: 5, den: 2 });
                *reverse = Some(true);
                *transform = Some(
                    Placed {
                        x: 0.25,
                        y: -0.125,
                        scale: 2.0,
                        rotation: 90.0,
                        opacity: 0.5,
                    }
                    .into(),
                );
                *gain_db = Some((-6.0).into());
                *pan = Some(0.5.into());
                (*fade_in, *fade_out) = (Some(10), Some(20));
            }
        });
        let done = round_trip(&Project::sample(), op);
        let clip = &done.timelines[0].tracks[0].clips[0];
        assert!(!clip.enabled && clip.reverse);
        assert_eq!(clip.speed, Speed { num: 5, den: 2 });
        assert_eq!(
            (
                clip.gain_db.clone(),
                clip.pan.clone(),
                clip.fade_in,
                clip.fade_out
            ),
            ((-6.0).into(), 0.5.into(), 10, 20)
        );

        let speed = |num, den| {
            setting("c1", move |op| {
                if let Op::SetClip { speed, .. } = op {
                    *speed = Some(Speed { num, den });
                }
            })
        };
        // 100 frames at 25 a second and three times the speed are 12 seconds; m1 lasts 10.
        let past_end = OpError::OutOfSource {
            media: "m1".into(),
            why: "past_end",
        };
        assert_eq!(refused(speed(3, 1)), past_end);
        assert_eq!(refused(speed(1, 101)), range("speed"));
        let fades = setting("c1", |op| {
            if let Op::SetClip { fade_in, .. } = op {
                *fade_in = Some(101);
            }
        });
        assert_eq!(refused(fades), range("fade"));
        let opaque = setting("c1", |op| {
            if let Op::SetClip { transform, .. } = op {
                *transform = Some(Transform {
                    opacity: 2.0.into(),
                    ..Transform::NONE
                });
            }
        });
        assert_eq!(refused(opaque), range("transform"));
        assert_eq!(refused(set_clip("c9")), missing("clip", "c9"));
    }

    #[test]
    fn the_retime_process_of_a_clip_is_set_and_set_back_by_its_inverse() {
        let process = |id: &str, to: RetimeProcess| {
            setting(id, move |op| {
                if let Op::SetClip { retime_process, .. } = op {
                    *retime_process = Some(to);
                }
            })
        };
        let blend = process("c1", RetimeProcess::FrameBlend);
        // It is written as a word, and an operation that does not set it is written without it.
        let written = serde_json::to_value(&blend).unwrap();
        assert_eq!(written["retime_process"], "frame_blend");
        assert_eq!(serde_json::from_value::<Op>(written).unwrap(), blend);
        let plain = serde_json::to_value(set_clip("c1")).unwrap();
        assert!(plain.get("retime_process").is_none());
        // Its inverse sets what the clip had, and nothing else.
        let mut project = Project::sample();
        let inverse = apply(&mut project, blend.clone()).unwrap();
        assert_eq!(inverse, process("c1", RetimeProcess::Nearest));
        let done = round_trip(&Project::sample(), blend);
        assert_eq!(done, project);
        let clip = &done.timelines[0].tracks[0].clips[0];
        assert_eq!(clip.retime_process, RetimeProcess::FrameBlend);
        // Nothing else of the clip is another.
        let mut back = clip.clone();
        back.retime_process = RetimeProcess::Nearest;
        assert_eq!(back, Project::sample().timelines[0].tracks[0].clips[0]);
        // A clip of sound keeps it as it is set, as it keeps a transform: it says nothing there.
        let sound = round_trip(&done, process("c2", RetimeProcess::FrameBlend));
        assert_eq!(
            sound.timelines[0].tracks[1].clips[0].retime_process,
            RetimeProcess::FrameBlend
        );
        // And it is set beside the speed of the clip, in one operation.
        let slow = setting("c1", |op| {
            if let Op::SetClip {
                speed,
                retime_process,
                ..
            } = op
            {
                *speed = Some(Speed { num: 1, den: 2 });
                *retime_process = Some(RetimeProcess::FrameBlend);
            }
        });
        let slowed = round_trip(&Project::sample(), slow);
        let clip = &slowed.timelines[0].tracks[0].clips[0];
        assert_eq!(
            (clip.speed, clip.retime_process),
            (Speed { num: 1, den: 2 }, RetimeProcess::FrameBlend)
        );
    }

    #[test]
    fn optical_flow_is_set_and_set_back_as_frame_blend_is() {
        let process = |id: &str, to: RetimeProcess| {
            setting(id, move |op| {
                if let Op::SetClip { retime_process, .. } = op {
                    *retime_process = Some(to);
                }
            })
        };
        let flow = process("c1", RetimeProcess::OpticalFlow);
        let written = serde_json::to_value(&flow).unwrap();
        assert_eq!(written["retime_process"], "optical_flow");
        assert_eq!(serde_json::from_value::<Op>(written).unwrap(), flow);
        // From the one picture, and back to it.
        let mut project = Project::sample();
        let inverse = apply(&mut project, flow.clone()).unwrap();
        assert_eq!(inverse, process("c1", RetimeProcess::Nearest));
        let done = round_trip(&Project::sample(), flow.clone());
        assert_eq!(done, project);
        let clip = &done.timelines[0].tracks[0].clips[0];
        assert_eq!(clip.retime_process, RetimeProcess::OpticalFlow);
        let mut back = clip.clone();
        back.retime_process = RetimeProcess::Nearest;
        assert_eq!(back, Project::sample().timelines[0].tracks[0].clips[0]);
        // From Frame Blend: its inverse sets Frame Blend back.
        let mut changed = round_trip(&Project::sample(), process("c1", RetimeProcess::FrameBlend));
        let inverse = apply(&mut changed, flow).unwrap();
        assert_eq!(inverse, process("c1", RetimeProcess::FrameBlend));
        assert_eq!(
            changed.timelines[0].tracks[0].clips[0].retime_process,
            RetimeProcess::OpticalFlow
        );
        // A clip of sound keeps it as it is set: it says nothing there.
        let sound = round_trip(&done, process("c2", RetimeProcess::OpticalFlow));
        assert_eq!(
            sound.timelines[0].tracks[1].clips[0].retime_process,
            RetimeProcess::OpticalFlow
        );
    }

    #[test]
    fn a_clip_is_put_in_a_group_and_taken_out_of_it() {
        let link = |id: &str, group: Option<&str>| {
            let group = group.map(Into::into);
            setting(id, move |op| {
                if let Op::SetClip { link, .. } = op {
                    *link = Some(group);
                }
            })
        };
        let mut project = Project::sample();
        let (done, inverse) = apply_done(&mut project, link("c1", Some(""))).unwrap();
        assert_eq!(
            project.timelines[0].tracks[0].clips[0].link.as_deref(),
            Some("g3")
        );
        assert_eq!(project.next_id, 4);
        // As it was done, it names the group that was made.
        let Op::SetClip { link: given, .. } = &done else {
            panic!("{done:?}")
        };
        assert_eq!(given, &Some(Some("g3".into())));
        let Op::SetClip { link: back, .. } = &inverse else {
            panic!("{inverse:?}")
        };
        assert_eq!(back, &Some(None));
        let project = round_trip(&project, link("c2", Some("g3")));
        let project = round_trip(&project, link("c1", None));
        assert_eq!(project.timelines[0].tracks[0].clips[0].link, None);
        assert_eq!(
            refused_in(project, link("c1", Some("g7"))),
            OpError::Reserved { id: "g7".into() }
        );
    }

    #[test]
    fn a_title_and_a_colour_are_set_anew_but_media_is_not() {
        let mut project = Project::sample();
        let titled = Clip::new("", title("Hello"), 150, 50);
        apply(&mut project, insert("V1", titled)).unwrap();
        let source = |id: &str, source: Source| {
            setting(id, move |op| {
                if let Op::SetClip { source: s, .. } = op {
                    *s = Some(source);
                }
            })
        };
        let done = round_trip(&project, source("c3", title("Goodbye")));
        assert_eq!(
            done.timelines[0].tracks[0].clips[1].source,
            title("Goodbye")
        );
        let changed = OpError::Source { clip: "c3".into() };
        assert_eq!(refused_in(project.clone(), source("c3", colour())), changed);
        let other = Source::Media {
            media: "m1".into(),
            source_in: Time {
                ticks: 0,
                scale: SCALE,
            },
        };
        assert_eq!(
            refused_in(project.clone(), source("c1", other)),
            OpError::Source { clip: "c1".into() }
        );
        let long = title(&"x".repeat(1001));
        assert_eq!(
            refused_in(project.clone(), source("c3", long)),
            range("text")
        );
        // Where a title begins in its media is not set either.
        let trim = Op::TrimClip {
            timeline: "t1".into(),
            id: "c3".into(),
            source_in: Some(Time {
                ticks: 0,
                scale: SCALE,
            }),
            start: 150,
            length: 10,
        };
        assert_eq!(refused_in(project.clone(), trim), changed);
        let trim = Op::TrimClip {
            timeline: "t1".into(),
            id: "c3".into(),
            source_in: None,
            start: 140,
            length: 10,
        };
        round_trip(&project, trim);
    }

    #[test]
    fn a_clip_does_not_fade_at_an_end_that_a_transition_is_at() {
        let fades = |clip: &str, edge| OpError::FadeAtTransition {
            clip: clip.into(),
            edge,
        };
        let at = vec![dissolve("x5", "c1", "c3", 10, Alignment::Center)];
        let error = refused_read(
            with_transitions(|_| {}, at.clone())
                .map(|mut project| {
                    project.timelines[0].tracks[0].clips[0].fade_out = 5;
                    project
                })
                .and_then(|project| Project::from_value(serde_json::to_value(project).unwrap())),
        );
        assert_eq!(error, wrong("track", "V1", fades("c1", "out")));
        assert_eq!(
            error.error.to_string(),
            "clip c1 fades out at a cut that a transition is at"
        );
        let error = refused_read(with_transitions(|c| c.fade_in = 1, at.clone()));
        assert_eq!(error, wrong("track", "V1", fades("c3", "in")));
        // At its other end it fades as it will.
        let project = with_transitions(
            |c| c.fade_out = 20,
            vec![dissolve("x5", "c1", "c3", 10, Alignment::Center)],
        )
        .unwrap();
        let fade = |id: &str, fade_in: Option<i64>, fade_out: Option<i64>| {
            setting(id, move |op| {
                if let Op::SetClip {
                    fade_in: i,
                    fade_out: o,
                    ..
                } = op
                {
                    (*i, *o) = (fade_in, fade_out);
                }
            })
        };
        round_trip(&project, fade("c1", Some(10), None));
        assert_eq!(
            refused_in(project.clone(), fade("c1", None, Some(1))),
            fades("c1", "out")
        );
        assert_eq!(
            refused_in(project.clone(), fade("c3", Some(3), None)),
            fades("c3", "in")
        );
        // A transition is not put where a clip fades.
        let mut fading = with_c3();
        apply(&mut fading, fade("c1", None, Some(4))).unwrap();
        assert_eq!(
            refused_in(fading, add_transition("c1", "c3", 10)),
            fades("c1", "out")
        );
    }

    #[test]
    fn a_clip_that_a_transition_is_at_is_set_to_a_speed_that_its_media_has_handles_for() {
        let mut project = with_c3();
        apply(&mut project, add_transition("c1", "c3", 10)).unwrap();
        // c1 plays [0, 4) seconds of m1, and the transition shows 5 frames after it.
        let speed = |num, den| {
            setting("c1", move |op| {
                if let Op::SetClip { speed, .. } = op {
                    *speed = Some(Speed { num, den });
                }
            })
        };
        round_trip(&project, speed(2, 1));
        // At 249/100 the 100 frames are 9.96 seconds, and 5 more go past 10.
        let handles = OpError::OutOfSource {
            media: "m1".into(),
            why: "handles",
        };
        assert_eq!(refused_in(project.clone(), speed(249, 100)), handles);
        let backward = setting("c3", |op| {
            if let Op::SetClip { reverse, .. } = op {
                *reverse = Some(true);
            }
        });
        round_trip(&project, backward);
    }

    #[test]
    fn a_bin_is_added_set_and_taken_away_when_it_is_empty() {
        let mut project = Project::sample();
        let inverse = apply(&mut project, bin("", None)).unwrap();
        assert_eq!(inverse, Op::RemoveBin { id: "b3".into() });
        let project = round_trip(&project, bin("", Some("b3")));
        assert_eq!(project.bins[1].parent.as_deref(), Some("b3"));
        assert_eq!(
            refused_in(project.clone(), bin("", Some("b9"))),
            missing("bin", "b9")
        );
        assert_eq!(
            refused_in(project.clone(), bin("b3", None)),
            taken("bin", "b3")
        );
        let remove = |id: &str| Op::RemoveBin { id: id.into() };
        assert_eq!(
            refused_in(project.clone(), remove("b3")),
            OpError::NotEmpty {
                bin: "b3".into(),
                holds: "b4".into()
            }
        );
        let project = round_trip(&project, remove("b4"));
        let set = |id: &str, parent: Option<Option<&str>>| Op::SetBin {
            id: id.into(),
            name: Some("Renamed".into()),
            parent: parent.map(|parent| parent.map(Into::into)),
        };
        let project = round_trip(&project, set("b3", None));
        assert_eq!(project.bins[0].name, "Renamed");
        let mut nested = project.clone();
        apply(&mut nested, bin("", Some("b3"))).unwrap();
        assert_eq!(
            refused_in(nested.clone(), set("b3", Some(Some("b5")))),
            OpError::Cycle { bin: "b3".into() }
        );
        assert_eq!(
            refused_in(nested.clone(), set("b3", Some(Some("b3")))),
            OpError::Cycle { bin: "b3".into() }
        );
        let nested = round_trip(&nested, set("b5", Some(None)));
        assert_eq!(nested.bins[1].parent, None);
        // Media in a bin keeps it from being taken away.
        let kept = Op::SetMedia {
            still: None,
            width: None,
            height: None,
            rotation: None,
            mirror: None,
            id: "m1".into(),
            name: None,
            bin: Some(Some("b3".into())),
            mark_in: None,
            mark_out: None,
        };
        let project = round_trip(&project, kept);
        assert_eq!(
            refused_in(project, remove("b3")),
            OpError::NotEmpty {
                bin: "b3".into(),
                holds: "m1".into()
            }
        );
        assert_eq!(refused(remove("b9")), missing("bin", "b9"));
    }

    #[test]
    fn relinking_a_moved_recording_keeps_edits_and_can_be_undone() {
        let project = Project::sample();
        let mut moved = Media::clone(&project.media[0]);
        moved.path = "C:/moved/talk.mp4".into();
        moved.name = "new name".into();
        moved.identity.modified_us += 10;
        let relink = |media| Op::RelinkMedia {
            id: "m1".into(),
            media,
        };
        let after = round_trip(&project, relink(moved.clone()));
        assert_eq!(after.media[0].path, moved.path);
        assert_eq!(after.media[0].identity, moved.identity);
        assert_eq!(after.media[0].name, project.media[0].name);
        assert_eq!(after.timelines, project.timelines);
        moved.identity.size += 1;
        assert_eq!(refused(relink(moved)), range("media_identity"));
    }

    #[test]
    fn media_is_renamed_put_in_a_bin_and_marked() {
        let at = |ticks| {
            Some(Some(Time {
                ticks,
                scale: SCALE,
            }))
        };
        let set = |bin: Option<Option<Id>>, mark_in, mark_out| Op::SetMedia {
            still: None,
            width: None,
            height: None,
            rotation: None,
            mirror: None,
            id: "m1".into(),
            name: Some("Talk".into()),
            bin,
            mark_in,
            mark_out,
        };
        let project = round_trip(&Project::sample(), set(None, at(100), at(200)));
        let media = &project.media[0];
        assert_eq!(media.name, "Talk");
        assert_eq!(
            (media.mark_in.unwrap().ticks, media.mark_out.unwrap().ticks),
            (100, 200)
        );
        let marks = OpError::OutOfSource {
            media: "m1".into(),
            why: "marks",
        };
        // Set alone, the mark in is still before the mark out that is there.
        assert_eq!(refused_in(project.clone(), set(None, at(300), None)), marks);
        round_trip(&project, set(None, Some(None), None));
        assert_eq!(refused(set(None, at(-1), None)), marks);
        assert_eq!(refused(set(None, None, at(153_601))), marks);
        let other_scale = Op::SetMedia {
            still: None,
            width: None,
            height: None,
            rotation: None,
            mirror: None,
            id: "m1".into(),
            name: None,
            bin: None,
            mark_in: Some(Some(Time {
                ticks: 0,
                scale: 1000,
            })),
            mark_out: None,
        };
        assert_eq!(
            refused(other_scale),
            OpError::Scale {
                scale: 1000,
                media_scale: SCALE
            }
        );
        assert_eq!(
            refused(set(Some(Some("b9".into())), None, None)),
            missing("bin", "b9")
        );
        let elsewhere = Op::SetMedia {
            still: None,
            width: None,
            height: None,
            rotation: None,
            mirror: None,
            id: "m9".into(),
            name: None,
            bin: None,
            mark_in: None,
            mark_out: None,
        };
        assert_eq!(refused(elsewhere), missing("media", "m9"));
    }

    #[test]
    fn media_is_turned_by_a_quarter_turn_or_none() {
        for turn in [0, 90, 180, 270] {
            let mut media = media("m2", true, true);
            media.facts.video.as_mut().unwrap().rotation = turn;
            apply(&mut Project::sample(), Op::AddMedia { media, index: None }).unwrap();
        }
        for turn in [45, -90, 360] {
            let mut media = media("m2", true, true);
            media.facts.video.as_mut().unwrap().rotation = turn;
            assert_eq!(
                refused(Op::AddMedia { media, index: None }),
                range("rotation")
            );
            // A project read with it is refused too.
            let error =
                invalid(|value| value["media"][0]["facts"]["video"]["rotation"] = turn.into());
            assert_eq!(error, wrong("media", "m1", range("rotation")));
        }
    }

    /// A `set_media` of the facts of the picture of `id` alone.
    fn set_picture(
        id: &str,
        size: Option<(u32, u32)>,
        rotation: Option<i16>,
        mirror: Option<bool>,
    ) -> Op {
        Op::SetMedia {
            id: id.into(),
            still: None,
            width: size.map(|(width, _)| width),
            height: size.map(|(_, height)| height),
            rotation,
            mirror,
            name: None,
            bin: None,
            mark_in: None,
            mark_out: None,
        }
    }

    #[test]
    fn the_picture_of_media_is_set_as_its_file_is_read_again_and_put_back_as_it_was() {
        let mut project = Project::sample();
        let before = project.clone();
        let set = set_picture("m1", Some((1080, 1920)), Some(90), Some(true));
        let (done, inverse) = apply_done(&mut project, set.clone()).unwrap();
        assert_eq!(done, set);
        let video = project.media[0].facts.video.as_ref().unwrap();
        assert_eq!(
            (video.width, video.height, video.rotation, video.mirror),
            (1080, 1920, 90, true)
        );
        // The inverse names what was set, and only that, as it was.
        assert_eq!(
            inverse,
            set_picture("m1", Some((1920, 1080)), Some(0), Some(false))
        );
        apply(&mut project, inverse).unwrap();
        assert_eq!(project, before);
        // One setting alone is set alone, and its inverse names it alone.
        let mut project = Project::sample();
        let turned = set_picture("m1", None, Some(270), None);
        let inverse = apply(&mut project, turned).unwrap();
        assert_eq!(inverse, set_picture("m1", None, Some(0), None));
        let video = project.media[0].facts.video.as_ref().unwrap();
        assert_eq!(
            (video.width, video.rotation, video.mirror),
            (1920, 270, false)
        );
    }

    #[test]
    fn the_picture_of_media_is_refused_where_it_is_no_picture_and_set_as_it_is_makes_no_step() {
        assert_eq!(
            refused(set_picture("m1", Some((0, 1080)), None, None)),
            range("media_width")
        );
        assert_eq!(
            refused(set_picture("m1", Some((1920, 0)), None, None)),
            range("media_height")
        );
        for turn in [45, -90, 360] {
            assert_eq!(
                refused(set_picture("m1", None, Some(turn), None)),
                range("rotation")
            );
        }
        // A bin that is not there is told of first, as the settings are written.
        let mut binned = set_picture("m1", None, Some(45), None);
        if let Op::SetMedia { bin, .. } = &mut binned {
            *bin = Some(Some("b9".into()));
        }
        assert_eq!(refused(binned), missing("bin", "b9"));
        let sound = sample_with(vec![Op::AddMedia {
            media: media("sound", false, true),
            index: None,
        }]);
        assert_eq!(
            refused_in(sound, set_picture("sound", None, None, Some(true))),
            OpError::NoStream {
                media: "sound".into(),
                kind: TrackKind::Video
            }
        );
        let mut history = crate::History::new(Project::sample());
        let same = set_picture("m1", Some((1920, 1080)), Some(0), Some(false));
        let changes = vec![crate::edit::Change::Op(same)];
        assert_eq!(
            history
                .change(changes, "test", |change, _| change)
                .unwrap_err(),
            crate::TransactionError::Empty
        );
        assert_eq!(history.revision(), 0);
        assert!(!history.can_undo());
    }

    #[test]
    fn a_still_is_checked_after_the_bin_and_marks_and_setting_it_as_it_is_makes_no_step() {
        let still = |id: &str, bin: Option<Option<Id>>| Op::SetMedia {
            still: Some(true),
            width: None,
            height: None,
            rotation: None,
            mirror: None,
            id: id.into(),
            name: None,
            bin,
            mark_in: None,
            mark_out: None,
        };
        // m1 has sound, so it cannot be a still; a bin that is not there is told of first.
        assert_eq!(
            refused(still("m1", Some(Some("b9".into())))),
            missing("bin", "b9")
        );
        assert_eq!(refused(still("m1", None)), range("still"));
        let sound = sample_with(vec![Op::AddMedia {
            media: media("sound", false, true),
            index: None,
        }]);
        assert_eq!(
            refused_in(sound, still("sound", None)),
            OpError::NoStream {
                media: "sound".into(),
                kind: TrackKind::Video
            }
        );
        let mut history = crate::History::new(Project::sample());
        let same = Op::SetMedia {
            still: Some(false),
            width: None,
            height: None,
            rotation: None,
            mirror: None,
            id: "m1".into(),
            name: None,
            bin: None,
            mark_in: None,
            mark_out: None,
        };
        let changes = vec![crate::edit::Change::Op(same)];
        assert_eq!(
            history
                .change(changes, "test", |change, _| change)
                .unwrap_err(),
            crate::TransactionError::Empty
        );
        assert_eq!(history.revision(), 0);
        assert!(!history.can_undo());
    }

    #[test]
    fn the_digest_of_media_is_64_lowercase_hexadecimal_digits() {
        for digest in [
            "",
            "imported-identity",
            &"A".repeat(64),
            &"0".repeat(63),
            &"g".repeat(64),
        ] {
            let mut bad = media("", true, true);
            bad.identity.digest = digest.into();
            assert_eq!(
                refused(Op::AddMedia {
                    media: bad,
                    index: None
                }),
                range("digest"),
                "{digest}"
            );
        }
        let mut good = media("", true, true);
        good.identity.digest = "0123456789abcdef".repeat(4);
        apply(
            &mut Project::sample(),
            Op::AddMedia {
                media: good,
                index: None,
            },
        )
        .unwrap();
        let error = invalid(|v| v["media"][0]["identity"]["digest"] = "abc".into());
        assert_eq!(error, wrong("media", "m1", range("digest")));
    }

    #[test]
    fn a_transition_is_added_between_clips_that_meet_set_and_taken_away() {
        let project = with_c3();
        let mut done = project.clone();
        let inverse = apply(&mut done, add_transition("c1", "c3", 10)).unwrap();
        assert_eq!(
            inverse,
            Op::RemoveTransition {
                timeline: "t1".into(),
                id: "x4".into()
            }
        );
        let project = round_trip(&project, add_transition("c1", "c3", 10));
        assert_eq!(
            refused_in(project.clone(), add_transition("c1", "c3", 4)),
            OpError::CutTaken { with: "x4".into() }
        );
        let mut far = with_c3();
        apply(
            &mut far,
            Op::MoveClip {
                timeline: "t1".into(),
                id: "c3".into(),
                track: "V1".into(),
                start: 120,
            },
        )
        .unwrap();
        assert_eq!(
            refused_in(far, add_transition("c1", "c3", 4)),
            OpError::NotAdjacent {
                left: "c1".into(),
                right: "c3".into()
            }
        );
        let on_subtitles = Op::AddTransition {
            timeline: "t1".into(),
            track: "S1".into(),
            transition: dissolve("", "c1", "c3", 4, Alignment::Center),
        };
        assert_eq!(
            refused_in(with_subtitles(), on_subtitles),
            wrong_track("transition", TrackKind::Subtitle)
        );

        let set = |kind, length, align| Op::SetTransition {
            timeline: "t1".into(),
            id: "x4".into(),
            kind,
            length,
            align,
            fade_in_level_db: None,
            fade_out_level_db: None,
            smooth: None,
        };
        let done = round_trip(
            &project,
            set(
                Some(TransitionKind::DipBlack),
                Some(20),
                Some(Alignment::End),
            ),
        );
        let transition = &done.timelines[0].tracks[0].transitions[0];
        assert_eq!(
            (transition.kind, transition.length, transition.align),
            (TransitionKind::DipBlack, 20, Alignment::End)
        );
        assert_eq!(
            refused_in(project.clone(), set(None, Some(300), None)),
            OpError::TooLong {
                transition: "x4".into(),
                clip: "c1".into()
            }
        );
        assert_eq!(
            refused_in(
                project.clone(),
                set(Some(TransitionKind::Crossfade), None, None)
            ),
            wrong_track("crossfade", TrackKind::Video)
        );
        let remove = |id: &str| Op::RemoveTransition {
            timeline: "t1".into(),
            id: id.into(),
        };
        let done = round_trip(&project, remove("x4"));
        assert_eq!(done.timelines[0].tracks[0].transitions, []);
        assert_eq!(
            refused_in(project, remove("x9")),
            missing("transition", "x9")
        );
    }

    #[test]
    fn a_subtitle_is_added_set_and_taken_away() {
        let project = with_subtitles();
        let add = |track: &str, start, length, text: &str| Op::AddCue {
            timeline: "t1".into(),
            track: track.into(),
            cue: cue("", start, length, text),
        };
        let done = round_trip(&project, add("S1", 10, 10, "中间"));
        let starts: Vec<i64> = done.timelines[0].tracks[2]
            .cues
            .iter()
            .map(|q| q.start)
            .collect();
        assert_eq!(starts, [0, 10, 20]);
        assert_eq!(
            refused_in(project.clone(), add("S1", 5, 10, "a")),
            OpError::CueOverlap { with: "q3".into() }
        );
        assert_eq!(
            refused_in(project.clone(), add("V1", 50, 10, "a")),
            wrong_track("cue", TrackKind::Video)
        );
        assert_eq!(
            refused_in(project.clone(), add("S1", 50, 10, "")),
            range("text")
        );

        let set = |start, length, text: Option<&str>| Op::SetCue {
            timeline: "t1".into(),
            id: "q3".into(),
            start,
            length,
            text: text.map(Into::into),
            words: None,
        };
        let done = round_trip(&project, set(Some(40), Some(5), Some("后来")));
        let cues: Vec<(&str, i64)> = done.timelines[0].tracks[2]
            .cues
            .iter()
            .map(|q| (&*q.id, q.start))
            .collect();
        assert_eq!(cues, [("q4", 20), ("q3", 40)]);
        assert_eq!(
            refused_in(project.clone(), set(Some(15), None, None)),
            OpError::CueOverlap { with: "q4".into() }
        );
        assert_eq!(
            refused_in(project.clone(), set(None, Some(0), None)),
            range("length")
        );
        let remove = |id: &str| Op::RemoveCue {
            timeline: "t1".into(),
            id: id.into(),
        };
        let done = round_trip(&project, remove("q3"));
        assert_eq!(done.timelines[0].tracks[2].cues.len(), 1);
        assert_eq!(refused_in(project, remove("q9")), missing("cue", "q9"));
    }

    #[test]
    fn a_timeline_shows_one_track_of_subtitles_at_a_time() {
        // S1 is shown; S2 is added hidden.
        let mut hidden = Track::new("", TrackKind::Subtitle);
        hidden.enabled = false;
        let add = |track: Track| Op::AddTrack {
            timeline: "t1".into(),
            track,
            index: None,
        };
        let project = round_trip(&with_subtitles(), add(hidden.clone()));
        let shown = |project: &Project| -> Vec<String> {
            project.timelines[0]
                .tracks
                .iter()
                .filter(|r| r.kind == TrackKind::Subtitle && r.enabled)
                .map(|r| r.id.clone())
                .collect()
        };
        assert_eq!(shown(&project), ["S1"]);
        let s1_shown = OpError::SubtitleShown { track: "S1".into() };
        // Another track of subtitles is not added shown, nor shown, while S1 is.
        assert_eq!(
            refused_in(project.clone(), add(Track::new("", TrackKind::Subtitle))),
            s1_shown
        );
        let enable = |id: &str, enabled: bool| Op::SetTrack {
            timeline: "t1".into(),
            id: id.into(),
            name: None,
            color: None,
            enabled: Some(enabled),
            locked: None,
            language: None,
            mute: None,
            solo: None,
            solo_safe: None,
        };
        assert_eq!(refused_in(project.clone(), enable("S2", true)), s1_shown);
        assert_eq!(
            refused_in(project.clone(), enable("S2", true)).to_string(),
            "subtitle track S1 is shown, and a timeline shows one subtitle track at a time"
        );
        // Enabling the one that is shown, hiding one, and the tracks of picture and sound are
        // as they were.
        round_trip(&project, enable("S1", true));
        round_trip(&project, enable("S2", false));
        round_trip(&project, enable("V1", true));
        round_trip(&project, add(Track::new("", TrackKind::Video)));
        // S1 hidden first, S2 is shown: one at a time, and taken back in the reverse order.
        let mut switched = project.clone();
        let hide = apply(&mut switched, enable("S1", false)).unwrap();
        let show = apply(&mut switched, enable("S2", true)).unwrap();
        assert_eq!(shown(&switched), ["S2"]);
        apply(&mut switched, show).unwrap();
        apply(&mut switched, hide).unwrap();
        assert_eq!(shown(&switched), ["S1"]);
        // A shown track that is taken away comes back shown.
        let mut removed = project.clone();
        let back = apply(
            &mut removed,
            Op::RemoveTrack {
                timeline: "t1".into(),
                id: "S1".into(),
            },
        )
        .unwrap();
        apply(&mut removed, enable("S2", true)).unwrap();
        assert_eq!(
            refused_in(removed.clone(), back.clone()),
            OpError::SubtitleShown { track: "S2".into() }
        );
        apply(&mut removed, enable("S2", false)).unwrap();
        apply(&mut removed, back).unwrap();
        assert_eq!(shown(&removed), ["S1"]);

        // A timeline is added with one shown at most.
        let subtitles = |id: &str, enabled: bool| {
            let mut track = Track::new(id, TrackKind::Subtitle);
            track.enabled = enabled;
            track
        };
        let new = |tracks: Vec<Track>| Op::AddTimeline {
            timeline: timeline("", tracks),
            index: None,
        };
        let done = round_trip(
            &project,
            new(vec![
                subtitles("S1", false),
                subtitles("S2", true),
                subtitles("S3", false),
            ]),
        );
        assert_eq!(done.timelines.len(), 2);
        assert_eq!(
            refused_in(
                project.clone(),
                new(vec![subtitles("S1", true), subtitles("", true)])
            ),
            s1_shown
        );

        // A project that is read shows one at most on each timeline, and names the second.
        let mut read = serde_json::to_value(&project).unwrap();
        read["timelines"][0]["tracks"][3]["enabled"] = true.into();
        assert_eq!(
            refused_read(Project::from_value(read)),
            wrong("track", "S2", s1_shown)
        );
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "an example of each operation")]
    fn every_new_operation_is_written_with_the_names_that_other_languages_read() {
        let ops = vec![
            (
                Op::SetTimeline {
                    id: "t1".into(),
                    name: Some("Cut".into()),
                    rate: None,
                    width: Some(1280),
                    height: None,
                    sample_rate: None,
                    start_timecode: None,
                    multicam: None,
                },
                serde_json::json!({ "op": "set_timeline", "id": "t1", "name": "Cut", "width": 1280 }),
            ),
            (
                Op::SetTrack {
                    timeline: "t1".into(),
                    id: "V1".into(),
                    name: None,
                    color: None,
                    enabled: None,
                    locked: Some(true),
                    language: None,
                    mute: None,
                    solo: None,
                    solo_safe: None,
                },
                serde_json::json!({ "op": "set_track", "timeline": "t1", "id": "V1", "locked": true }),
            ),
            (
                setting("c1", |op| {
                    if let Op::SetClip { link, speed, .. } = op {
                        *link = Some(None);
                        *speed = Some(Speed { num: 2, den: 1 });
                    }
                }),
                serde_json::json!({
                    "op": "set_clip", "timeline": "t1", "id": "c1",
                    "speed": { "num": 2, "den": 1 }, "link": null,
                }),
            ),
            (
                bin("", None),
                serde_json::json!({
                    "op": "add_bin", "bin": { "id": "", "name": "Bin", "parent": null }, "index": null,
                }),
            ),
            (
                Op::RemoveBin { id: "b3".into() },
                serde_json::json!({ "op": "remove_bin", "id": "b3" }),
            ),
            (
                Op::SetBin {
                    id: "b3".into(),
                    name: None,
                    parent: Some(Some("b4".into())),
                },
                serde_json::json!({ "op": "set_bin", "id": "b3", "parent": "b4" }),
            ),
            (
                Op::SetMedia {
                    still: None,
                    width: None,
                    height: None,
                    rotation: None,
                    mirror: None,
                    id: "m1".into(),
                    name: None,
                    bin: Some(None),
                    mark_in: Some(Some(Time {
                        ticks: 0,
                        scale: SCALE,
                    })),
                    mark_out: None,
                },
                serde_json::json!({
                    "op": "set_media", "id": "m1", "bin": null,
                    "mark_in": { "ticks": 0, "scale": SCALE },
                }),
            ),
            (
                add_transition("c1", "c3", 10),
                serde_json::json!({
                    "op": "add_transition", "timeline": "t1", "track": "V1",
                    "transition": {
                        "id": "", "kind": "dissolve", "left": "c1", "right": "c3",
                        "length": 10, "align": "center", "fade_in_level_db": 0, "fade_out_level_db": 0,
                    },
                }),
            ),
            (
                Op::RemoveTransition {
                    timeline: "t1".into(),
                    id: "x4".into(),
                },
                serde_json::json!({ "op": "remove_transition", "timeline": "t1", "id": "x4" }),
            ),
            (
                Op::SetTransition {
                    timeline: "t1".into(),
                    id: "x4".into(),
                    kind: Some(TransitionKind::DipWhite),
                    length: None,
                    align: Some(Alignment::Start),
                    fade_in_level_db: None,
                    fade_out_level_db: None,
                    smooth: None,
                },
                serde_json::json!({
                    "op": "set_transition", "timeline": "t1", "id": "x4",
                    "kind": "dip_white", "align": "start",
                }),
            ),
            (
                Op::AddCue {
                    timeline: "t1".into(),
                    track: "S1".into(),
                    cue: cue("", 0, 10, "你好"),
                },
                serde_json::json!({
                    "op": "add_cue", "timeline": "t1", "track": "S1",
                    "cue": { "id": "", "start": 0, "length": 10, "text": "你好" },
                }),
            ),
            (
                Op::RemoveCue {
                    timeline: "t1".into(),
                    id: "q3".into(),
                },
                serde_json::json!({ "op": "remove_cue", "timeline": "t1", "id": "q3" }),
            ),
            (
                Op::SetCue {
                    timeline: "t1".into(),
                    id: "q3".into(),
                    start: None,
                    length: None,
                    text: Some("再见".into()),
                    words: None,
                },
                serde_json::json!({ "op": "set_cue", "timeline": "t1", "id": "q3", "text": "再见" }),
            ),
        ];
        for (op, expected) in ops {
            let value = serde_json::to_value(&op).unwrap();
            assert_eq!(value, expected);
            assert_eq!(serde_json::from_value::<Op>(value).unwrap(), op);
        }
        // A field that is left out is left as it is, and one that is null is taken away.
        let read: Op = serde_json::from_value(
            serde_json::json!({ "op": "set_clip", "timeline": "t1", "id": "c1", "link": null }),
        )
        .unwrap();
        let Op::SetClip { link, speed, .. } = read else {
            panic!("{read:?}")
        };
        assert_eq!((link, speed), (Some(None), None));
    }

    #[test]
    fn every_value_out_of_range_and_every_frame_out_of_its_source_has_a_message_of_its_own() {
        let whats = [
            "width",
            "height",
            "sample_rate",
            "start",
            "length",
            "speed",
            "transform",
            "gain_db",
            "pan",
            "fade",
            "text",
            "size",
            "position",
            "stroke",
            "shadow",
            "background",
            "spans",
            "language",
            "by",
            "clips",
            "cues",
            "digest",
        ];
        let messages: HashSet<String> = whats.iter().map(|what| range_message(what)).collect();
        assert_eq!(messages.len(), whats.len());
        for what in whats {
            assert_ne!(
                range_message(what),
                format!("the {what} is out of its range")
            );
        }
        let whys = ["length", "before_start", "handles", "marks", "end"];
        let messages: HashSet<String> = whys.iter().map(|why| source_message("m1", why)).collect();
        assert_eq!(messages.len(), whys.len());
    }

    #[test]
    fn the_media_of_a_clip_is_found_alike_by_looking_for_it_and_in_the_table_of_the_media() {
        // A second media, and a third of the id of the first, of another file.
        let mut project = Project::sample();
        let mut twin = media("m1", false, true);
        twin.path = "C:/media/other.mp4".into();
        project
            .media
            .extend(crate::shared::shared([media("m2", true, false), twin]));
        let table = media_table(&project.media);
        assert_eq!(table.len(), 2);
        let looked = MediaById::looked_for(&project);
        let tabled = MediaById::tabled(&project, &table);
        for id in ["m1", "m2", "m3", ""] {
            assert_eq!(
                tabled.find(id).map(std::ptr::from_ref),
                looked.find(id).map(std::ptr::from_ref),
                "{id}"
            );
        }
        // Of two of one id it is the first.
        assert_eq!(
            tabled.find("m1").map(std::ptr::from_ref),
            Some(std::ptr::from_ref::<Media>(&project.media[0]))
        );
        // A clip and a track are found right or wrong alike by either: c1 as it is, of media
        // without a picture, and of media that is not there.
        for of in ["m1", "m2", "gone"] {
            let mut changed = project.clone();
            let c1 = &mut changed.timelines[0].tracks[0].clips[0];
            c1.source = Source::Media {
                media: of.into(),
                source_in: c1.source_in().unwrap(),
            };
            let table = media_table(&changed.media);
            let looked = MediaById::looked_for(&changed);
            let tabled = MediaById::tabled(&changed, &table);
            let timeline = &changed.timelines[0];
            for track in &timeline.tracks {
                for clip in &track.clips {
                    assert_eq!(
                        check_clip_in(tabled, timeline.rate, track.kind, clip),
                        check_clip(&changed, timeline.rate, track.kind, clip),
                        "{of}"
                    );
                    assert_eq!(
                        check_clip_in(looked, timeline.rate, track.kind, clip),
                        check_clip(&changed, timeline.rate, track.kind, clip),
                        "{of}"
                    );
                }
                assert_eq!(
                    check_track_in(tabled, timeline.rate, track, false),
                    check_track(&changed, timeline.rate, track),
                    "{of}"
                );
            }
        }
    }

    #[test]
    fn a_project_that_is_read_is_refused_for_its_clip_or_for_its_track_as_each_is_wrong() {
        // A clip of media that is not there, and one that goes on past the end of its media:
        // the clip is what is wrong.
        let mut project = Project::sample();
        project.timelines[0].tracks[0].clips[0].source = Source::Media {
            media: "gone".into(),
            source_in: Time {
                ticks: 0,
                scale: SCALE,
            },
        };
        assert_eq!(
            project.validate().unwrap_err(),
            wrong("clip", "c1", missing("media", "gone"))
        );
        let mut project = Project::sample();
        project.timelines[0].tracks[1].clips[0].length = 300;
        assert_eq!(
            project.validate().unwrap_err(),
            wrong(
                "clip",
                "c2",
                OpError::OutOfSource {
                    media: "m1".into(),
                    why: "past_end"
                }
            )
        );
        // Clips that are right, and a transition that shows of the second what lies before the
        // start of its media: the track is what is wrong, and its clips are not looked at
        // again to find it so.
        let mut project = Project::sample();
        let v1 = &mut project.timelines[0].tracks[0];
        v1.clips.push(Shared::new(clip("c5", "m1", 100, 100)));
        v1.transitions = vec![dissolve("x6", "c1", "c5", 10, Alignment::Center)];
        assert_eq!(
            project.validate().unwrap_err(),
            wrong(
                "track",
                "V1",
                OpError::OutOfSource {
                    media: "m1".into(),
                    why: "handles"
                }
            )
        );
        // And clips that cover the same frames: the second of them is what is wrong.
        let mut project = Project::sample();
        project.timelines[0].tracks[0]
            .clips
            .push(Shared::new(clip("c5", "m1", 50, 100)));
        assert_eq!(
            project.validate().unwrap_err(),
            wrong("clip", "c5", OpError::Overlap { with: "c1".into() })
        );
        // A project that is right is found right, with its transition.
        let mut project = Project::sample();
        let v1 = &mut project.timelines[0].tracks[0];
        let mut c5 = clip("c5", "m1", 100, 100);
        *c5.source_in_mut().unwrap() = Time {
            ticks: 4 * i64::from(SCALE),
            scale: SCALE,
        };
        v1.clips.push(Shared::new(c5));
        v1.transitions = vec![dissolve("x6", "c1", "c5", 10, Alignment::Center)];
        assert_eq!(project.validate(), Ok(()));
    }

    #[test]
    fn a_group_of_linked_clips_is_there_where_a_clip_is_in_it_as_among_all_the_groups() {
        // c1 and c2 in a group that the engine could have made, a third clip in one named
        // otherwise, and a fourth in none.
        let mut project = Project::sample();
        let tracks = &mut project.timelines[0].tracks;
        tracks[0].clips[0].link = Some("g1".into());
        tracks[1].clips[0].link = Some("g1".into());
        let mut third = clip("c7", "m1", 100, 10);
        third.link = Some("pair".into());
        tracks[0]
            .clips
            .extend(crate::shared::shared([third, clip("c8", "m1", 110, 10)]));
        let all = links_of(&project);
        assert_eq!(all.len(), 2);
        for id in ["g1", "pair", "g2", "c1", ""] {
            assert_eq!(linked(&project, id), all.contains(id), "{id}");
        }
        // A clip that asks for a group of its own is given one that no clip is in, the next
        // that the project counts: g1 is held, and is passed over.
        project.next_id = 1;
        let mut alone = clip("solo", "m1", 120, 10);
        alone.link = Some(String::new());
        apply(&mut project, insert("V1", alone)).unwrap();
        let made = &project.timelines[0].tracks[0].clips[3];
        assert_eq!(
            (made.id.as_str(), made.link.as_deref()),
            ("solo", Some("g2"))
        );
        assert_eq!(project.next_id, 3);
        // One that is put in a group that is named, or in none, is put there as it says.
        let mut joined = clip("duo", "m1", 130, 10);
        joined.link = Some("pair".into());
        apply(&mut project, insert("V1", joined)).unwrap();
        apply(&mut project, insert("V1", clip("trio", "m1", 140, 10))).unwrap();
        let clips = &project.timelines[0].tracks[0].clips;
        assert_eq!(clips[4].link.as_deref(), Some("pair"));
        assert_eq!(clips[5].link, None);
        assert_eq!(project.next_id, 3);
    }

    #[test]
    fn the_room_of_a_clip_among_those_of_a_track_is_found_as_by_looking_at_each_of_them() {
        // The room of a clip, found as it was: by looking at every clip of the track.
        fn looked(clips: &[Shared<Clip>], clip: &Clip) -> Result<(), OpError> {
            match clips.iter().find(|c| c.id != clip.id && overlap(c, clip)) {
                Some(other) => Err(OpError::Overlap {
                    with: other.id.clone(),
                }),
                None => Ok(()),
            }
        }
        // 40 clips of 1 to 7 frames, each after the one before it, with or without a gap.
        let mut clips = vec![];
        let mut start = 3;
        for k in 0..40_i64 {
            let length = 1 + (k * 5) % 7;
            clips.push(Shared::new(clip(&format!("k{k}"), "m1", start, length)));
            start += length + [0, 0, 2, 9][usize::try_from(k % 4).unwrap()];
        }
        let end = start + 5;
        // A new clip anywhere among them, of any length; and each of them moved or trimmed to
        // anywhere, which is not in its own way.
        for begins in -2..end {
            for length in [1, 2, 3, 8, 30, 400] {
                let new = clip("new", "m1", begins, length);
                assert_eq!(check_room(&clips, &new), looked(&clips, &new));
                for which in [0, 1, 17, 38, 39] {
                    let own = clip(&clips[which].id, "m1", begins, length);
                    assert_eq!(
                        check_room(&clips, &own),
                        looked(&clips, &own),
                        "{} at {begins} for {length}",
                        own.id
                    );
                }
            }
        }
        // A track with no clip has room for any, and one clip is in the way of another.
        let new = clip("new", "m1", 0, 10);
        assert_eq!(check_room(&[], &new), Ok(()));
        assert_eq!(
            check_room(&clips[..1], &new),
            Err(OpError::Overlap { with: "k0".into() })
        );
    }
}
