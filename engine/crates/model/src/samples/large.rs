//! Large projects made from a seed, for the benchmarks of phase 6: a film as an editor leaves
//! it, in three sizes.
//!
//! [`large`] gives a project of the schema that this engine writes, made directly as structs
//! and then passed through [`Project::validate`], so that it is one that the operations could
//! have made. The same [`Spec`] and seed give the same project on every machine: nothing is read
//! of a clock or of the system, and the numbers come from the generator of [`super`].
//!
//! # What is in it
//!
//! The first timeline is the main one, the film: tracks of picture `V1`, `V2`, … and of sound
//! `A1`, `A2`, …, and one track of subtitles. `V1` and `V2` hold the picture of the scenes, two
//! fifths and one fifth of the clips of picture, and `A1` and `A2` the sound of the same media,
//! each clip linked to its picture; the tracks above hold fewer clips each: inserts, stills and,
//! on the highest, titles; the other tracks of sound hold music and effects. Clips are of
//! varied lengths, three in ten with a gap after them; some play at another speed or backward,
//! some fade, some are moved and made smaller on the picture, some have a name or markers of
//! their own. Every graded clip has a chain of correctors. Transitions lie at cuts where two
//! clips meet. Keyframes are on the gain of a corrector, on its saturation, on the transform of
//! a clip and on the gain of its sound.
//!
//! After the main timeline come its older versions, each the whole film as it was, shorter at
//! its end by half a percent a version, with ids of its own for its clips, transitions,
//! subtitles and groups of linked clips; and then small timelines of a scene each.
//!
//! The media is camera files with picture and sound, files of sound alone, and the stills of
//! the photos, in bins. No file is there: the paths lead nowhere. The model, the store and
//! [`crate::resolve`] never open a file, so everything that the benchmarks count or time of
//! them is as with real media.
//!
//! # The sizes
//!
//! [`Size::L`] is the film that must stay fluent: one main timeline of 8000 clips, 3000 of
//! picture on 8 tracks and 5000 of sound on 24, two and a half hours at 24 frames a second,
//! with 300 transitions, 2000 subtitles, two correctors on each clip of picture and 50 000
//! keyframes; 5000 media, 500 of them the stills of 500 photos; 30 timelines, of which 10 are
//! whole older versions of the main one. [`Size::M`] is a quarter of it with one timeline, and
//! [`Size::Xl`] the most that must still open: 20 000 clips on 60 tracks, 20 000 media, 5000
//! photos, 300 timelines and 100 000 keyframes. The keyframes are counted on the main
//! timeline; its older versions have their own.

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};

use super::Numbers;
use crate::audio::{AudioKey, AudioParam, CrossfadeLevel, KeyInterp};
use crate::color_management::{ColorOverride, ColorSettings};
use crate::grade::{Grade, Group, Interp, Key, Link, Node, NodeKind, Param, OUTPUT, SOURCE};
use crate::marker::{Marker, MarkerColor};
use crate::photo::{Album, Flag, Label, Photo};
use crate::project::{
    Alignment, AudioFacts, Bin, Clip, Cue, Facts, Id, Identity, Media, Project, Rgba, Source,
    TextAlign, Timeline, TitleStyle, Track, TrackKind, Transform, Transition, TransitionKind,
    VideoFacts, SCHEMA,
};
use crate::shared::{shared, Shared};
use crate::time::{Rate, Speed, Time};
use crate::timecode::Timecode;

/// The rate of every timeline that is made: 24 frames a second.
pub const RATE: Rate = Rate { num: 24, den: 1 };

/// The frames that each clip at a transition lasts at least, and twice the most that a
/// transition lasts: so the transitions at both ends of a clip never cover more than it has.
const ROOM_FOR_TRANSITIONS: i64 = 48;

/// How far from each end of its media a clip stays, in 24ths of a second: five seconds, which
/// is more than a transition shows of it beyond its ends at any speed that is made.
const MARGIN: i64 = 120;

/// The keyframes that a clip of picture is given, where it is given any.
const KEYS_OF_PICTURE: usize = 12;

/// The keyframes that a clip of sound is given at most.
const KEYS_OF_SOUND: usize = 4;

/// One of the three sizes of project that the benchmarks are run on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    /// Half an hour of 2000 clips: what is fluent today, for the tests that run every time.
    M,
    /// A film of two and a half hours and 8000 clips, kept with ten older versions of itself:
    /// what must be fluent.
    L,
    /// 20 000 clips and 300 timelines: what must open, be changed and not fall over.
    Xl,
}

impl Size {
    /// Its name, as the benchmarks write it and read it of the environment: `M`, `L` or `XL`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Size::M => "M",
            Size::L => "L",
            Size::Xl => "XL",
        }
    }

    /// The size of a name, whatever its case; none for another.
    #[must_use]
    pub fn named(name: &str) -> Option<Size> {
        match name.to_ascii_uppercase().as_str() {
            "M" => Some(Size::M),
            "L" => Some(Size::L),
            "XL" => Some(Size::Xl),
            _ => None,
        }
    }
}

/// What a large project is made of. See the module for what each size has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    /// How many frames the main timeline lasts.
    pub frames: i64,
    /// Its tracks of picture: three at least.
    pub video_tracks: usize,
    /// Its tracks of sound: three at least.
    pub audio_tracks: usize,
    /// Its clips of picture.
    pub video_clips: usize,
    /// Its clips of sound: at least three fifths of those of picture, which are the sound
    /// linked to the clips of the first two tracks of picture.
    pub audio_clips: usize,
    /// Its transitions, two fifths of them between pictures.
    pub transitions: usize,
    /// Its subtitles, on one track.
    pub cues: usize,
    /// How many of its clips of picture are graded.
    pub graded: usize,
    /// The correctors of each graded clip, one after another.
    pub nodes: usize,
    /// Its keyframes, all told.
    pub keyframes: usize,
    /// Its markers of the timeline.
    pub markers: usize,
    /// The media of the project, the stills of its photos among them.
    pub media: usize,
    /// The photos of the project.
    pub photos: usize,
    /// The timelines of the project, the main one and its older versions among them.
    pub timelines: usize,
    /// How many of them are whole older versions of the main one.
    pub versions: usize,
    /// The clips of each of the other timelines.
    pub other_clips: usize,
}

impl Spec {
    /// What a project of `size` is made of.
    #[must_use]
    pub fn of(size: Size) -> Spec {
        match size {
            Size::M => Spec {
                frames: 43_200,
                video_tracks: 4,
                audio_tracks: 8,
                video_clips: 750,
                audio_clips: 1250,
                transitions: 75,
                cues: 500,
                graded: 750,
                nodes: 2,
                keyframes: 12_500,
                markers: 50,
                media: 1000,
                photos: 0,
                timelines: 1,
                versions: 0,
                other_clips: 0,
            },
            Size::L => Spec {
                frames: 216_000,
                video_tracks: 8,
                audio_tracks: 24,
                video_clips: 3000,
                audio_clips: 5000,
                transitions: 300,
                cues: 2000,
                graded: 3000,
                nodes: 2,
                keyframes: 50_000,
                markers: 200,
                media: 5000,
                photos: 500,
                timelines: 30,
                versions: 10,
                other_clips: 100,
            },
            Size::Xl => Spec {
                frames: 432_000,
                video_tracks: 20,
                audio_tracks: 40,
                video_clips: 8000,
                audio_clips: 12_000,
                transitions: 750,
                cues: 5000,
                graded: 8000,
                nodes: 3,
                keyframes: 100_000,
                markers: 500,
                media: 20_000,
                photos: 5000,
                timelines: 300,
                versions: 10,
                other_clips: 280,
            },
        }
    }

    /// The clips of the main timeline.
    #[must_use]
    pub fn clips(&self) -> usize {
        self.video_clips + self.audio_clips
    }
}

/// What a timeline holds, counted: what the tests of the generator hold a [`Spec`] to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Its tracks of picture.
    pub video_tracks: usize,
    /// Its tracks of sound.
    pub audio_tracks: usize,
    /// The clips on its tracks of picture.
    pub video_clips: usize,
    /// The clips on its tracks of sound.
    pub audio_clips: usize,
    /// Its transitions.
    pub transitions: usize,
    /// Its subtitles.
    pub cues: usize,
    /// Its clips whose grade has a node.
    pub graded: usize,
    /// The nodes of the grades of its clips.
    pub nodes: usize,
    /// The keyframes of its clips: of their transforms, their crops, the styles of their
    /// titles, their grades and the gain and pan of their sound.
    pub keyframes: usize,
    /// Its markers and those of its clips.
    pub markers: usize,
    /// The frame after its last clip or subtitle.
    pub frames: i64,
}

impl Counts {
    /// What `timeline` holds.
    #[must_use]
    pub fn of(timeline: &Timeline) -> Counts {
        let mut counts = Counts {
            markers: timeline.markers.len(),
            ..Counts::default()
        };
        for track in &timeline.tracks {
            match track.kind {
                TrackKind::Video => {
                    counts.video_tracks += 1;
                    counts.video_clips += track.clips.len();
                }
                TrackKind::Audio => {
                    counts.audio_tracks += 1;
                    counts.audio_clips += track.clips.len();
                }
                TrackKind::Subtitle => {}
            }
            counts.transitions += track.transitions.len();
            counts.cues += track.cues.len();
            for clip in &track.clips {
                counts.graded += usize::from(!clip.grade.nodes.is_empty());
                counts.nodes += clip.grade.nodes.len();
                counts.keyframes += keyframes_of(clip);
                counts.markers += clip.markers.len();
                counts.frames = counts.frames.max(clip.end());
            }
            for cue in &track.cues {
                counts.frames = counts.frames.max(cue.start + cue.length);
            }
        }
        counts
    }
}

/// The keyframes of a clip (see [`Counts::keyframes`]).
#[must_use]
pub fn keyframes_of(clip: &Clip) -> usize {
    let fixed = |param: &Param| match param {
        Param::Fixed(_) => 0,
        Param::Keys(keys) => keys.len(),
    };
    let sound = |param: &AudioParam| match param {
        AudioParam::Fixed(_) => 0,
        AudioParam::Keys(keys) => keys.len(),
    };
    let transform = &clip.transform;
    let crop = &clip.crop;
    let mut keys: usize = [
        &transform.x,
        &transform.y,
        &transform.scale,
        &transform.rotation,
        &transform.opacity,
        &crop.left,
        &crop.right,
        &crop.top,
        &crop.bottom,
        &crop.softness,
    ]
    .into_iter()
    .map(fixed)
    .sum();
    if let Source::Title { style, .. } = &clip.source {
        keys += fixed(&style.size) + fixed(&style.x) + fixed(&style.y);
    }
    keys += sound(&clip.gain_db) + sound(&clip.pan);
    for node in &clip.grade.nodes {
        keys += keys_written(&node.kind.params());
    }
    keys
}

/// The keyframes in the settings of a node as they are written: the length of every list
/// named `keys`.
fn keys_written(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::Object(map) => map
            .iter()
            .map(|(name, inner)| match inner {
                serde_json::Value::Array(keys) if name == "keys" => keys.len(),
                _ => keys_written(inner),
            })
            .sum(),
        serde_json::Value::Array(items) => items.iter().map(keys_written).sum(),
        _ => 0,
    }
}

/// How many bytes a project is written in, as the store writes it (pretty JSON and a newline),
/// and a digest of those bytes (FNV-1a of 64 bits): two projects that give the same are written
/// as the same file. Nothing is kept of the bytes, so a project of a gigabyte is measured
/// without a second gigabyte.
///
/// # Panics
/// Never: a project is always written as JSON, into what takes every byte.
#[must_use]
pub fn written(project: &Project) -> (u64, u64) {
    let mut digest = Digest {
        bytes: 0,
        hash: 0xcbf2_9ce4_8422_2325,
    };
    serde_json::to_writer_pretty(&mut digest, project).expect("a project is written as JSON");
    digest
        .write_all(b"\n")
        .expect("the digest takes every byte");
    (digest.bytes, digest.hash)
}

/// What of a project is not shared with an earlier one of its history: of each kind, how many
/// of its things are not the same in memory as any of the earlier project (see
/// [`crate::shared`]). After a change it is the path that the change took and what it added: the
/// timeline that it changed, the tracks of it that it changed and the clips of those that it
/// changed. Everything else of the project is shared, however large it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unshared {
    /// Its timelines that are not those of the earlier project.
    pub timelines: u64,
    /// Its tracks that are not those of the earlier project.
    pub tracks: u64,
    /// Its clips that are not those of the earlier project.
    pub clips: u64,
    /// Its media that is not that of the earlier project.
    pub media: u64,
    /// Its photos that are not those of the earlier project.
    pub photos: u64,
}

impl Unshared {
    /// What of `later` is not shared with `earlier`, by where each thing is in memory: so a
    /// thing that was moved to another place in the project and not changed is shared.
    #[must_use]
    pub fn of(earlier: &Project, later: &Project) -> Unshared {
        fn not_in<T>(held: &HashSet<*const T>, things: &[Shared<T>]) -> u64 {
            let fresh = things
                .iter()
                .filter(|thing| !held.contains(&Shared::as_ptr(thing)))
                .count();
            u64::try_from(fresh).expect("a count that 64 bits hold")
        }
        let timelines: HashSet<*const Timeline> =
            earlier.timelines.iter().map(Shared::as_ptr).collect();
        let tracks: HashSet<*const Track> = earlier
            .timelines
            .iter()
            .flat_map(|timeline| &timeline.tracks)
            .map(Shared::as_ptr)
            .collect();
        let clips: HashSet<*const Clip> = earlier
            .timelines
            .iter()
            .flat_map(|timeline| &timeline.tracks)
            .flat_map(|track| &track.clips)
            .map(Shared::as_ptr)
            .collect();
        let media: HashSet<*const Media> = earlier.media.iter().map(Shared::as_ptr).collect();
        let photos: HashSet<*const Photo> = earlier.photos.iter().map(Shared::as_ptr).collect();
        let mut unshared = Unshared {
            timelines: not_in(&timelines, &later.timelines),
            media: not_in(&media, &later.media),
            photos: not_in(&photos, &later.photos),
            ..Unshared::default()
        };
        for timeline in &later.timelines {
            unshared.tracks += not_in(&tracks, &timeline.tracks);
            for track in &timeline.tracks {
                unshared.clips += not_in(&clips, &track.clips);
            }
        }
        unshared
    }

    /// Its timelines, tracks and clips that are not shared, together.
    #[must_use]
    pub fn of_timelines(self) -> u64 {
        self.timelines + self.tracks + self.clips
    }
}

/// What [`written`] writes into.
struct Digest {
    bytes: u64,
    hash: u64,
}

impl Write for Digest {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        for byte in buffer {
            self.hash = (self.hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.bytes += u64::try_from(buffer.len()).expect("a length that 64 bits hold");
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A large project of `spec` made from `seed`: valid, and the same for the same two. Its first
/// timeline is the main one. See the module.
///
/// # Panics
/// `spec` asks for what cannot be made: fewer than three tracks of picture or of sound, fewer
/// clips of sound than the sound of the first two tracks of picture, more media than there are
/// kinds to make, a timeline too short for its clips, more transitions than there are cuts
/// where long clips meet, more keyframes than its clips take, or more versions and photos than
/// it has timelines and media. A project that is made is always valid.
#[must_use]
pub fn large(spec: &Spec, seed: u64) -> Project {
    assert!(
        spec.video_tracks >= 3 && spec.audio_tracks >= 3,
        "a large project has three tracks of picture and three of sound at least"
    );
    assert!(
        spec.timelines > spec.versions && spec.media >= spec.photos + 2,
        "a large project has a main timeline beside its versions, and media beside its stills"
    );
    let mut numbers = Numbers(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ 0x1a26);
    let mut ids = Ids(1);
    let bins = bins_of(&mut ids);
    let (media, pool) = media_of(spec, &mut numbers, &mut ids, &bins);
    let groups: Vec<Group> = (1..=12)
        .map(|scene| Group::new(ids.make('k'), format!("Scene {scene:02}")))
        .collect();
    let group_ids: Vec<Id> = groups.iter().map(|group| group.id.clone()).collect();
    let main = main_timeline(spec, &mut numbers, &mut ids, &pool, &group_ids);
    let mut timelines = Vec::with_capacity(spec.timelines);
    let older: Vec<Timeline> = (1..=spec.versions)
        .map(|number| version_of(spec, &main, &mut ids, number))
        .collect();
    timelines.push(main);
    timelines.extend(older);
    for number in 1..(spec.timelines - spec.versions) {
        timelines.push(small_timeline(spec, &mut numbers, &mut ids, &pool, number));
    }
    let photos = photos_of(&mut numbers, &mut ids, &pool);
    let albums = albums_of(&mut ids, &photos);
    let mut project = Project {
        schema: SCHEMA,
        next_id: ids.0,
        bins: bins.all,
        media: shared(media),
        timelines: shared(timelines),
        groups,
        color: ColorSettings::default(),
        photos: shared(photos),
        albums,
        raw: std::collections::BTreeMap::new(),
        cache: crate::render_cache::CacheSettings::default(),
        ai: crate::ai::ProjectAi::default(),
    };
    if let Err(invalid) = project.validate() {
        panic!("the large project of seed {seed} is not valid: {invalid}");
    }
    project
}

/// The numbers that ids are made with, as the engine makes them: a letter for the kind of the
/// thing and the next number, which is never used again.
struct Ids(u64);

impl Ids {
    fn make(&mut self, letter: char) -> Id {
        let number = self.0;
        self.0 += 1;
        format!("{letter}{number}")
    }
}

/// A count as a number of frames or of ticks.
fn whole(count: usize) -> i64 {
    i64::try_from(count).expect("a count that an i64 holds")
}

/// A number that was drawn from nought up, as a place in a list.
fn place(number: i64) -> usize {
    usize::try_from(number).expect("a number from nought up")
}

/// One of `items`, by a number that is drawn.
fn any<'a, T>(numbers: &mut Numbers, items: &'a [T]) -> &'a T {
    numbers.pick(items)
}

/// Put `items` in an order that is drawn.
fn shuffle<T>(numbers: &mut Numbers, items: &mut [T]) {
    for last in (1..items.len()).rev() {
        let other = place(numbers.within(0, whole(last)));
        items.swap(last, other);
    }
}

const WORDS: [&str; 24] = [
    "harbour",
    "morning",
    "the letter",
    "kitchen",
    "night drive",
    "rooftop",
    "station",
    "rain",
    "her answer",
    "the door",
    "market",
    "river",
    "interview",
    "wide",
    "close",
    "insert",
    "pickup",
    "alt take",
    "ambience",
    "footsteps",
    "theme",
    "reprise",
    "crowd",
    "wind",
];

/// A few words, for a name, a note or a subtitle.
fn words(numbers: &mut Numbers, count: usize) -> String {
    let chosen: Vec<&str> = (0..count).map(|_| *any(numbers, &WORDS)).collect();
    chosen.join(" ")
}

// ---------------------------------------------------------------------------------------------
// Bins and media
// ---------------------------------------------------------------------------------------------

/// The bins of the project: the days of the shoot under `Footage`, the kinds of sound under
/// `Sound`, and `Stills`.
struct Bins {
    all: Vec<Bin>,
    days: Vec<Id>,
    sound: Vec<Id>,
    stills: Id,
}

/// Add a bin named `name` to `all`, in `parent` or at the root, and give its id.
fn bin(all: &mut Vec<Bin>, ids: &mut Ids, name: &str, parent: Option<&Id>) -> Id {
    let id = ids.make('b');
    all.push(Bin {
        id: id.clone(),
        name: name.to_owned(),
        parent: parent.cloned(),
    });
    id
}

fn bins_of(ids: &mut Ids) -> Bins {
    let mut all = vec![];
    let footage = bin(&mut all, ids, "Footage", None);
    let mut days = vec![];
    for day in 1..=24 {
        days.push(bin(&mut all, ids, &format!("Day {day:02}"), Some(&footage)));
    }
    let sounds = bin(&mut all, ids, "Sound", None);
    let mut sound = vec![];
    for name in ["Production", "Music", "Effects", "Foley"] {
        sound.push(bin(&mut all, ids, name, Some(&sounds)));
    }
    let stills = bin(&mut all, ids, "Stills", None);
    Bins {
        all,
        days,
        sound,
        stills,
    }
}

/// Media as the clips are cut from it: its id, the scale of its places, how long it lasts in
/// 24ths of a second, and whether it is a still.
struct Reel {
    id: Id,
    scale: u32,
    lasts: i64,
    still: bool,
}

/// The media of the project by its kind.
struct Pool {
    cameras: Vec<Reel>,
    sounds: Vec<Reel>,
    stills: Vec<Reel>,
}

fn media_of(spec: &Spec, numbers: &mut Numbers, ids: &mut Ids, bins: &Bins) -> (Vec<Media>, Pool) {
    let moving = spec.media - spec.photos;
    let cameras = (moving * 13 / 20).max(1);
    let mut media = Vec::with_capacity(spec.media);
    let mut pool = Pool {
        cameras: Vec::with_capacity(cameras),
        sounds: Vec::with_capacity(moving - cameras),
        stills: Vec::with_capacity(spec.photos),
    };
    for at in 0..cameras {
        let bin = (!numbers.chance(5)).then(|| any(numbers, &bins.days).clone());
        let (made, reel) = camera(numbers, ids, at, bin);
        media.push(made);
        pool.cameras.push(reel);
    }
    for at in 0..moving - cameras {
        let bin = (!numbers.chance(5)).then(|| any(numbers, &bins.sound).clone());
        let (made, reel) = sound_file(numbers, ids, at, bin);
        media.push(made);
        pool.sounds.push(reel);
    }
    for at in 0..spec.photos {
        let (made, reel) = still(numbers, ids, at, bins.stills.clone());
        media.push(made);
        pool.stills.push(reel);
    }
    (media, pool)
}

/// What tells a file from another: a size, a time and a digest, each drawn.
fn identity(numbers: &mut Numbers, least: i64, most: i64) -> Identity {
    let size = numbers.within(least, most);
    Identity {
        size: u64::try_from(size).expect("a size from nought up"),
        modified_us: 1_760_000_000_000_000 + numbers.within(0, 2_592_000_000_000),
        digest: format!(
            "{:016x}{:016x}{:016x}{:016x}",
            numbers.next(),
            numbers.next(),
            numbers.next(),
            numbers.next()
        ),
    }
}

/// Media of `facts` named `name` at `path`, as it is when it is taken in.
fn media(id: Id, path: String, name: String, bin: Option<Id>, parts: (Identity, Facts)) -> Media {
    let (identity, facts) = parts;
    Media {
        id,
        path,
        identity,
        facts,
        proxy: None,
        name,
        bin,
        mark_in: None,
        mark_out: None,
        color_override: ColorOverride::default(),
        audio_config: None,
        slate: crate::Slate::default(),
        raw: None,
        read_by: None,
        ai: crate::ai::MediaAi::default(),
    }
}

/// The rates of camera files, each with a scale of its places that 24 divides.
const CAMERA_RATES: [(u32, u32, u32); 6] = [
    (24, 1, 24000),
    (24, 1, 15360),
    (24000, 1001, 24000),
    (25, 1, 90000),
    (30000, 1001, 30000),
    (60, 1, 90000),
];

/// A camera file with picture and sound, from 20 seconds to 10 minutes long.
fn camera(numbers: &mut Numbers, ids: &mut Ids, at: usize, bin: Option<Id>) -> (Media, Reel) {
    let &(num, den, scale) = any(numbers, &CAMERA_RATES);
    let seconds = numbers.within(20, 600);
    let &(width, height) = any(numbers, &[(1920, 1080), (3840, 2160), (4096, 2160)]);
    let (roll, shot) = (at / 40 + 1, at % 40 + 1);
    let name = format!(
        "A{roll:03}_C{shot:03}_{:04x}.mov",
        numbers.within(0, 0xffff)
    );
    let stamped = numbers.chance(80);
    let facts = Facts {
        duration: Time {
            ticks: seconds * i64::from(scale),
            scale,
        },
        video: Some(VideoFacts {
            still: false,
            width,
            height,
            rate: Rate { num, den },
            codec: (*any(numbers, &["h264", "hevc", "prores", "dnxhd"])).to_owned(),
            bits: *any(numbers, &[8, 10, 10]),
            rotation: 0,
            mirror: false,
            color: None,
        }),
        audio: Some(AudioFacts {
            rate: 48000,
            channels: 2,
            codec: (*any(numbers, &["aac", "pcm_s24le"])).to_owned(),
            layout: None,
            streams: None,
        }),
        timecode: stamped.then(|| Timecode {
            frame: numbers.within(0, 1_728_000),
            drop_frame: false,
        }),
        reel: stamped.then(|| format!("A{roll:03}")),
        time_reference: None,
    };
    let id = ids.make('m');
    let reel = Reel {
        id: id.clone(),
        scale,
        lasts: seconds * 24,
        still: false,
    };
    let path = format!("D:/Feature/Footage/Roll {roll:03}/{name}");
    let parts = (identity(numbers, 50_000_000, 8_000_000_000), facts);
    (media(id, path, name, bin, parts), reel)
}

/// A file of sound alone, from 20 seconds to 15 minutes long.
fn sound_file(numbers: &mut Numbers, ids: &mut Ids, at: usize, bin: Option<Id>) -> (Media, Reel) {
    let scale: u32 = 48000;
    let seconds = numbers.within(20, 900);
    let kind = *any(numbers, &["MX", "SFX", "FOL", "ATM", "VO"]);
    let name = format!(
        "{kind}_{:04}_{}.wav",
        at + 1,
        words(numbers, 1).replace(' ', "_")
    );
    let facts = Facts {
        duration: Time {
            ticks: seconds * i64::from(scale),
            scale,
        },
        video: None,
        audio: Some(AudioFacts {
            rate: 48000,
            channels: *any(numbers, &[1, 2, 2]),
            codec: "pcm_s24le".into(),
            layout: None,
            streams: None,
        }),
        timecode: None,
        reel: None,
        time_reference: None,
    };
    let id = ids.make('m');
    let reel = Reel {
        id: id.clone(),
        scale,
        lasts: seconds * 24,
        still: false,
    };
    let path = format!("D:/Feature/Sound/{kind}/{name}");
    let parts = (identity(numbers, 500_000, 400_000_000), facts);
    (media(id, path, name, bin, parts), reel)
}

/// A still: the picture of a photo.
fn still(numbers: &mut Numbers, ids: &mut Ids, at: usize, bin: Id) -> (Media, Reel) {
    let scale: u32 = 25;
    let name = format!("DSC_{:05}.jpg", at + 1);
    let facts = Facts {
        duration: Time { ticks: 1, scale },
        video: Some(VideoFacts {
            still: true,
            width: 6000,
            height: 4000,
            rate: Rate { num: 25, den: 1 },
            codec: "mjpeg".into(),
            bits: 8,
            rotation: *any(numbers, &[0, 0, 0, 90]),
            mirror: false,
            color: None,
        }),
        audio: None,
        timecode: None,
        reel: None,
        time_reference: None,
    };
    let id = ids.make('m');
    let reel = Reel {
        id: id.clone(),
        scale,
        lasts: 0,
        still: true,
    };
    let path = format!("D:/Feature/Stills/{name}");
    let parts = (identity(numbers, 2_000_000, 30_000_000), facts);
    (media(id, path, name, Some(bin), parts), reel)
}

// ---------------------------------------------------------------------------------------------
// Clips
// ---------------------------------------------------------------------------------------------

/// Where `count` clips lie on a track of `frames` frames, the start and the length of each, in
/// order: the track is cut into stretches of varied lengths, one for each clip, and three clips
/// in ten leave a gap at the end of theirs.
fn slots(numbers: &mut Numbers, count: usize, frames: i64) -> Vec<(i64, i64)> {
    let weights: Vec<i64> = (0..count).map(|_| numbers.within(2, 9)).collect();
    let total: i64 = weights.iter().sum();
    let mut before = 0;
    let mut slots = Vec::with_capacity(count);
    for weight in weights {
        let start = frames * before / total;
        before += weight;
        let stretch = frames * before / total - start;
        assert!(stretch > 0, "the timeline is too short for its clips");
        let gap = if numbers.chance(30) {
            stretch * numbers.within(10, 40) / 100
        } else {
            0
        };
        slots.push((start, (stretch - gap).max(1)));
    }
    slots
}

/// The speeds of the clips that do not play as their media does.
const SPEEDS: [Speed; 4] = [
    Speed { num: 1, den: 2 },
    Speed { num: 2, den: 1 },
    Speed { num: 3, den: 2 },
    Speed { num: 4, den: 5 },
];

/// A clip of `reel` at `start`, for `wanted` frames or as many as its media has for it: from a
/// place at least [`MARGIN`] from either end of the media, one clip in eight at another speed,
/// a few backward, some fading in or out.
fn media_clip(numbers: &mut Numbers, ids: &mut Ids, reel: &Reel, start: i64, wanted: i64) -> Clip {
    if reel.still {
        let begins = Time {
            ticks: 0,
            scale: reel.scale,
        };
        return Clip::of_media(ids.make('c'), reel.id.clone(), begins, start, wanted);
    }
    let speed = if numbers.chance(12) {
        *any(numbers, &SPEEDS)
    } else {
        Speed::ONE
    };
    let (num, den) = (i64::from(speed.num), i64::from(speed.den));
    // What the media has for it, in frames of the timeline, between the margins.
    let room = (reel.lasts - 2 * MARGIN - 2) * den / num;
    let length = wanted.min(room);
    // What it shows of its media, in 24ths of a second, rounded up.
    let shown = (length * num + den - 1) / den;
    let begins = numbers.within(MARGIN, reel.lasts - MARGIN - 1 - shown);
    let source_in = Time {
        ticks: begins * i64::from(reel.scale / 24),
        scale: reel.scale,
    };
    let mut clip = Clip::of_media(ids.make('c'), reel.id.clone(), source_in, start, length);
    clip.speed = speed;
    clip.reverse = numbers.chance(3);
    let most = length / 4;
    if most >= 1 && numbers.chance(15) {
        clip.fade_in = numbers.within(1, most);
    }
    if most >= 1 && numbers.chance(15) {
        clip.fade_out = numbers.within(1, most);
    }
    clip.enabled = !numbers.chance(2);
    clip
}

/// A title of a few words at `start` for `length` frames.
fn title_clip(numbers: &mut Numbers, ids: &mut Ids, start: i64, length: i64) -> Clip {
    let style = TitleStyle {
        font: String::new(),
        size: Param::Fixed(96.0),
        color: Rgba([255, 255, 255, 255]),
        x: Param::Fixed(0.5),
        y: Param::Fixed(0.875),
        align: TextAlign::Center,
        stroke: None,
        shadow: None,
        background: None,
        spans: vec![],
    };
    let source = Source::Title {
        text: words(numbers, 3),
        style,
    };
    Clip::new(ids.make('c'), source, start, length)
}

/// A grade of `nodes` correctors, one after another, each set a little off what changes
/// nothing; one in five with a label.
fn graded(numbers: &mut Numbers, ids: &mut Ids, nodes: usize) -> Grade {
    let mut grade = Grade {
        nodes: Vec::with_capacity(nodes),
        links: Vec::with_capacity(nodes + 1),
    };
    let mut from: Id = SOURCE.into();
    for _ in 0..nodes {
        let mut node = Node::corrector(ids.make('n'));
        if let NodeKind::Corrector(corrector) = &mut node.kind {
            let primaries = &mut corrector.primaries;
            primaries.lift.y = Param::Fixed(numbers.fraction(-0.125, 0.125));
            primaries.gamma.y = Param::Fixed(numbers.fraction(-0.125, 0.125));
            primaries.gain.y = Param::Fixed(numbers.fraction(0.75, 1.25));
            primaries.contrast = Param::Fixed(numbers.fraction(0.75, 1.25));
            primaries.saturation = Param::Fixed(numbers.fraction(35.0, 65.0));
            primaries.temperature = Param::Fixed(numbers.fraction(-500.0, 500.0));
        }
        if numbers.chance(20) {
            node.label = (*any(numbers, &["balance", "skin", "sky", "look", "vignette"])).into();
        }
        // The node is the source of the link after this one.
        let before = std::mem::replace(&mut from, node.id.clone());
        grade.links.push(Link::rgb(before, node.id.clone()));
        grade.nodes.push(node);
    }
    grade.links.push(Link::rgb(from, OUTPUT));
    grade
}

/// What a clip of picture is given beside its source: on a track above the first, now and then
/// a place and a size of its own on the picture; a name, markers.
fn dress_picture(numbers: &mut Numbers, ids: &mut Ids, clip: &mut Clip, above: bool) {
    if above && numbers.chance(25) {
        clip.transform = Transform {
            x: Param::Fixed(numbers.fraction(-0.375, 0.375)),
            y: Param::Fixed(numbers.fraction(-0.375, 0.375)),
            scale: Param::Fixed(numbers.fraction(0.25, 1.0)),
            rotation: Param::Fixed(0.0),
            opacity: Param::Fixed(numbers.fraction(0.5, 1.0)),
        };
    }
    dress(numbers, ids, clip);
}

/// What a clip of sound is given beside its source: a gain, now and then a pan; a name,
/// markers.
fn dress_sound(numbers: &mut Numbers, ids: &mut Ids, clip: &mut Clip) {
    if numbers.chance(60) {
        clip.gain_db = AudioParam::Fixed(numbers.fraction(-18.0, 6.0));
    }
    if numbers.chance(20) {
        clip.pan = AudioParam::Fixed(numbers.fraction(-1.0, 1.0));
    }
    dress(numbers, ids, clip);
}

/// One clip in twenty is given a name of its own, and one in twenty-five a marker or two, at
/// places of its source that it shows.
fn dress(numbers: &mut Numbers, ids: &mut Ids, clip: &mut Clip) {
    if numbers.chance(5) {
        clip.name = Some(words(numbers, 2));
    }
    if numbers.chance(4) {
        // Ticks of its media, or its own frames where it has none: either way from where it
        // begins, a step on for each marker.
        let (first, step) = match clip.source_in() {
            Some(begins) => (begins.ticks, i64::from(begins.scale / 24).max(1)),
            None => (0, 1),
        };
        for at in 0..numbers.within(1, 2) {
            let mut marker = Marker::at(ids.make('r'), first + at * step);
            marker.color = *any(numbers, &MarkerColor::ALL);
            marker.name = words(numbers, 1);
            clip.markers.push(marker);
        }
    }
}

/// The sound of a clip of picture, on another track: a clip of the same media over the same
/// frames, the two linked in a new group.
fn sound_of(ids: &mut Ids, picture: &mut Clip) -> Clip {
    let link = ids.make('g');
    picture.link = Some(link.clone());
    let mut sound = Clip::new(
        ids.make('c'),
        picture.source.clone(),
        picture.start,
        picture.length,
    );
    sound.speed = picture.speed;
    sound.reverse = picture.reverse;
    sound.enabled = picture.enabled;
    sound.link = Some(link);
    sound
}

// ---------------------------------------------------------------------------------------------
// The main timeline
// ---------------------------------------------------------------------------------------------

/// How many of `clips` each of `tracks` tracks holds: two fifths the first, one fifth the
/// second, and the others the rest in equal parts, what is left over going to `spare`.
fn shares(clips: usize, tracks: usize, spare: usize) -> Vec<usize> {
    let (first, second) = (clips * 2 / 5, clips / 5);
    let others = tracks - 2;
    let each = (clips - first - second) / others;
    let mut all = vec![first, second];
    all.extend(std::iter::repeat_n(each, others));
    all[spare] += clips - first - second - each * others;
    all
}

/// What the tracks of picture are filled with.
struct Filling<'a> {
    spec: &'a Spec,
    pool: &'a Pool,
    groups: &'a [Id],
    /// How many clips are graded so far.
    graded: usize,
}

/// A track of picture `V<number>` of the main timeline with `count` clips. The first two hold
/// camera files alone; those above now and then a still, and the highest now and then a title.
fn picture_track(
    filling: &mut Filling<'_>,
    numbers: &mut Numbers,
    ids: &mut Ids,
    number: usize,
    count: usize,
) -> Track {
    let spec = filling.spec;
    let top = number == spec.video_tracks;
    let mut track = Track::new(format!("V{number}"), TrackKind::Video);
    for (start, length) in slots(numbers, count, spec.frames) {
        let mut clip = if top && numbers.chance(10) {
            title_clip(numbers, ids, start, length)
        } else if number > 2 && !filling.pool.stills.is_empty() && numbers.chance(5) {
            let reel = any(numbers, &filling.pool.stills);
            media_clip(numbers, ids, reel, start, length)
        } else {
            let reel = any(numbers, &filling.pool.cameras);
            media_clip(numbers, ids, reel, start, length)
        };
        dress_picture(numbers, ids, &mut clip, number > 1);
        if filling.graded < spec.graded {
            filling.graded += 1;
            clip.grade = graded(numbers, ids, spec.nodes);
            if numbers.chance(20) {
                clip.group = Some(any(numbers, filling.groups).clone());
            }
        }
        track.clips.push(Shared::new(clip));
    }
    track
}

/// A track of sound `A<number>` with `count` clips of its own: of files of sound, and one in
/// five of the sound of a camera file.
fn sound_track(
    spec: &Spec,
    numbers: &mut Numbers,
    ids: &mut Ids,
    pool: &Pool,
    (number, count): (usize, usize),
) -> Track {
    let mut track = Track::new(format!("A{number}"), TrackKind::Audio);
    track.name = format!(
        "{} {number}",
        ["Music", "Effects", "Foley", "Air"][number % 4]
    );
    for (start, length) in slots(numbers, count, spec.frames) {
        let reel = if pool.sounds.is_empty() || numbers.chance(20) {
            any(numbers, &pool.cameras)
        } else {
            any(numbers, &pool.sounds)
        };
        let mut clip = media_clip(numbers, ids, reel, start, length);
        dress_sound(numbers, ids, &mut clip);
        track.clips.push(Shared::new(clip));
    }
    track
}

/// The track of sound `A<number>` that holds the sound of the clips of a track of picture,
/// each linked to its picture.
fn linked_track(numbers: &mut Numbers, ids: &mut Ids, picture: &mut Track, number: usize) -> Track {
    let mut track = Track::new(format!("A{number}"), TrackKind::Audio);
    track.name = format!("Dialogue {number}");
    for clip in &mut picture.clips {
        let mut sound = sound_of(ids, clip);
        dress_sound(numbers, ids, &mut sound);
        track.clips.push(Shared::new(sound));
    }
    track
}

/// The track of subtitles of the main timeline.
fn subtitles(spec: &Spec, numbers: &mut Numbers, ids: &mut Ids) -> Track {
    let mut track = Track::new("S1", TrackKind::Subtitle);
    track.language = "en".into();
    for (start, length) in slots(numbers, spec.cues, spec.frames) {
        track.cues.push(Cue {
            id: ids.make('q'),
            start,
            length: length.min(96),
            text: words(numbers, 4),
            words: Vec::new(),
        });
    }
    track
}

fn main_timeline(
    spec: &Spec,
    numbers: &mut Numbers,
    ids: &mut Ids,
    pool: &Pool,
    groups: &[Id],
) -> Timeline {
    let mut timeline = Timeline::new(ids.make('t'), "Feature", RATE);
    timeline.start_timecode = Timecode::hour(RATE);
    let mut filling = Filling {
        spec,
        pool,
        groups,
        graded: 0,
    };
    let mut pictures: Vec<Track> = shares(spec.video_clips, spec.video_tracks, 0)
        .into_iter()
        .enumerate()
        .map(|(at, count)| picture_track(&mut filling, numbers, ids, at + 1, count))
        .collect();
    let mut sounds = vec![
        linked_track(numbers, ids, &mut pictures[0], 1),
        linked_track(numbers, ids, &mut pictures[1], 2),
    ];
    let linked = sounds[0].clips.len() + sounds[1].clips.len();
    assert!(
        spec.audio_clips >= linked,
        "the sound of the first two tracks of picture is more clips of sound than are asked for"
    );
    let own = spec.audio_clips - linked;
    let others = spec.audio_tracks - 2;
    for at in 0..others {
        // What is left over of the equal parts goes to the first of them.
        let count = own / others + if at == 0 { own % others } else { 0 };
        sounds.push(sound_track(spec, numbers, ids, pool, (at + 3, count)));
    }
    add_transitions(spec, numbers, ids, &mut pictures, &mut sounds);
    timeline.tracks = shared(pictures);
    timeline.tracks.extend(sounds.into_iter().map(Shared::new));
    add_keys(spec, numbers, &mut timeline);
    if spec.cues > 0 {
        timeline
            .tracks
            .push(Shared::new(subtitles(spec, numbers, ids)));
    }
    for (at, _) in slots(numbers, spec.markers, spec.frames) {
        let mut marker = Marker::at(ids.make('r'), at);
        marker.color = *any(numbers, &MarkerColor::ALL);
        marker.name = words(numbers, 2);
        if numbers.chance(30) {
            marker.note = words(numbers, 6);
        }
        timeline.markers.push(marker);
    }
    timeline
}

/// The cuts of a track where a transition may lie: the places of the clips that end where the
/// next begins, both lasting [`ROOM_FOR_TRANSITIONS`] frames at least.
fn cuts_of(track: &Track) -> Vec<usize> {
    let fits = |clip: &Clip| clip.length >= ROOM_FOR_TRANSITIONS;
    (0..track.clips.len().saturating_sub(1))
        .filter(|&at| {
            let (left, right) = (&track.clips[at], &track.clips[at + 1]);
            left.end() == right.start && fits(left) && fits(right)
        })
        .collect()
}

/// Put `count` transitions of `kinds` at cuts of `tracks`, drawn among all the cuts that take
/// one (see [`cuts_of`]). The clips at a transition do not fade there.
fn transitions_on(
    numbers: &mut Numbers,
    ids: &mut Ids,
    tracks: &mut [Track],
    count: usize,
    kinds: &[TransitionKind],
) {
    let mut cuts: Vec<(usize, usize)> = tracks
        .iter()
        .enumerate()
        .flat_map(|(track, on)| cuts_of(on).into_iter().map(move |at| (track, at)))
        .collect();
    assert!(
        cuts.len() >= count,
        "more transitions are asked for than there are cuts where long clips meet"
    );
    shuffle(numbers, &mut cuts);
    cuts.truncate(count);
    cuts.sort_unstable();
    for (track, at) in cuts {
        let track = &mut tracks[track];
        track.clips[at].fade_out = 0;
        track.clips[at + 1].fade_in = 0;
        track.transitions.push(Transition {
            id: ids.make('x'),
            kind: *any(numbers, kinds),
            left: track.clips[at].id.clone(),
            right: track.clips[at + 1].id.clone(),
            length: *any(numbers, &[12, 24]),
            align: *any(
                numbers,
                &[
                    Alignment::Center,
                    Alignment::Center,
                    Alignment::Center,
                    Alignment::Start,
                    Alignment::End,
                ],
            ),
            fade_in_level_db: CrossfadeLevel::Zero,
            fade_out_level_db: CrossfadeLevel::Zero,
            smooth: None,
        });
    }
}

/// The transitions of the main timeline: two fifths of them between the pictures of its first
/// two tracks, the rest crossfades of its sound.
fn add_transitions(
    spec: &Spec,
    numbers: &mut Numbers,
    ids: &mut Ids,
    pictures: &mut [Track],
    sounds: &mut [Track],
) {
    let between_pictures = spec.transitions * 2 / 5;
    let kinds = [
        TransitionKind::Dissolve,
        TransitionKind::Dissolve,
        TransitionKind::Dissolve,
        TransitionKind::DipBlack,
        TransitionKind::DipWhite,
    ];
    transitions_on(numbers, ids, &mut pictures[..2], between_pictures, &kinds);
    transitions_on(
        numbers,
        ids,
        sounds,
        spec.transitions - between_pictures,
        &[TransitionKind::Crossfade],
    );
}

/// Keys of `values` at frames `step` apart from `first`, on straight lines.
fn keys(first: i64, step: i64, values: &[f64]) -> Param {
    Param::Keys(
        values
            .iter()
            .enumerate()
            .map(|(at, &value)| Key {
                frame: first + step * whole(at),
                value,
                interp: Interp::Linear,
            })
            .collect(),
    )
}

/// Give a clip of picture [`KEYS_OF_PICTURE`] keyframes: four on the gain of its first
/// corrector and four on the saturation of its last (or, where it is not graded, on how it is
/// turned and how opaque it is), and two each on how large it is and how far right.
fn key_picture(clip: &mut Clip) {
    // The frame of its keys that its first frame shows: of its media, or its own.
    let first = clip
        .source_in()
        .map_or(0, |begins| begins.ticks * 24 / i64::from(begins.scale));
    let step = (clip.length / 4).max(1);
    let gain = keys(first, step, &[1.0, 1.125, 0.9375, 1.0]);
    let saturation = keys(first, step, &[50.0, 56.0, 44.0, 50.0]);
    if clip.grade.nodes.is_empty() {
        clip.transform.rotation = keys(first, step, &[0.0, 2.0, -2.0, 0.0]);
        clip.transform.opacity = keys(first, step, &[1.0, 0.75, 0.5, 1.0]);
    } else {
        if let Some(NodeKind::Corrector(corrector)) =
            clip.grade.nodes.first_mut().map(|node| &mut node.kind)
        {
            corrector.primaries.gain.y = gain;
        }
        if let Some(NodeKind::Corrector(corrector)) =
            clip.grade.nodes.last_mut().map(|node| &mut node.kind)
        {
            corrector.primaries.saturation = saturation;
        }
    }
    clip.transform.scale = keys(first, step * 3, &[1.0, 1.125]);
    clip.transform.x = keys(first, step * 3, &[0.0, 0.0625]);
}

/// Give the gain of a clip of sound `count` keyframes, from where it begins in its media.
fn key_sound(clip: &mut Clip, count: usize) {
    let Some(begins) = clip.source_in() else {
        return;
    };
    let step = i64::from(begins.scale / 24).max(1) * (clip.length / 4).max(1);
    let values = [-6.0, -3.0, -9.0, -4.5];
    clip.gain_db = AudioParam::Keys(
        values
            .iter()
            .take(count)
            .enumerate()
            .map(|(at, &value)| AudioKey {
                at: Time {
                    ticks: begins.ticks + step * whole(at),
                    scale: begins.scale,
                },
                value,
                interp: KeyInterp::Linear,
            })
            .collect(),
    );
}

/// The places of the clips of the tracks of `kind` of a timeline, in an order that is drawn.
fn drawn(numbers: &mut Numbers, timeline: &Timeline, kind: TrackKind) -> Vec<(usize, usize)> {
    let mut places: Vec<(usize, usize)> = timeline
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| track.kind == kind)
        .flat_map(|(track, on)| (0..on.clips.len()).map(move |at| (track, at)))
        .collect();
    shuffle(numbers, &mut places);
    places
}

/// The keyframes of the main timeline, as many as `spec` asks for: seven in ten of them on
/// clips of picture, [`KEYS_OF_PICTURE`] each, and the rest on the gain of clips of sound, up to
/// [`KEYS_OF_SOUND`] each.
fn add_keys(spec: &Spec, numbers: &mut Numbers, timeline: &mut Timeline) {
    let mut left = spec.keyframes;
    let mut of_picture = spec.keyframes * 7 / 10;
    for (track, at) in drawn(numbers, timeline, TrackKind::Video) {
        if of_picture < KEYS_OF_PICTURE {
            break;
        }
        key_picture(&mut timeline.tracks[track].clips[at]);
        of_picture -= KEYS_OF_PICTURE;
        left -= KEYS_OF_PICTURE;
    }
    for (track, at) in drawn(numbers, timeline, TrackKind::Audio) {
        if left == 0 {
            break;
        }
        let count = left.min(KEYS_OF_SOUND);
        key_sound(&mut timeline.tracks[track].clips[at], count);
        left -= count;
    }
    assert!(
        left == 0,
        "more keyframes are asked for than the clips take"
    );
}

// ---------------------------------------------------------------------------------------------
// The other timelines
// ---------------------------------------------------------------------------------------------

/// An older version of the main timeline: the whole of it as it is, but for its end, which
/// version `number` of `spec.versions` lacks half a percent of for each version that came after
/// it; with ids of its own for what a project names once (its clips, transitions and
/// subtitles) and for its groups of linked clips. Its nodes and its markers keep their ids, as
/// those of a copy of a clip do.
fn version_of(spec: &Spec, main: &Timeline, ids: &mut Ids, number: usize) -> Timeline {
    let mut older = main.clone();
    older.id = ids.make('t');
    older.name = format!("Feature v{number:02}");
    let keep = spec.frames - spec.frames * whole(spec.versions - number + 1) / 200;
    let mut links: HashMap<Id, Id> = HashMap::new();
    for track in &mut older.tracks {
        track.clips.retain(|clip| clip.end() <= keep);
        track.cues.retain(|cue| cue.start + cue.length <= keep);
        let mut renamed: HashMap<Id, Id> = HashMap::with_capacity(track.clips.len());
        for clip in &mut track.clips {
            let id = ids.make('c');
            renamed.insert(std::mem::replace(&mut clip.id, id.clone()), id);
            if let Some(link) = &mut clip.link {
                let group = links.entry(link.clone()).or_insert_with(|| ids.make('g'));
                link.clone_from(group);
            }
        }
        // A transition whose right clip is kept has its left clip too, which ends before it.
        track
            .transitions
            .retain(|transition| renamed.contains_key(&transition.right));
        for transition in &mut track.transitions {
            transition.id = ids.make('x');
            transition.left = renamed[&transition.left].clone();
            transition.right = renamed[&transition.right].clone();
        }
        for cue in &mut track.cues {
            cue.id = ids.make('q');
        }
    }
    older.markers.retain(|marker| marker.at < keep);
    older
}

/// A small timeline of a scene: `spec.other_clips` clips on two tracks of picture and two of
/// sound, the first of each the picture and the sound of the same camera files.
fn small_timeline(
    spec: &Spec,
    numbers: &mut Numbers,
    ids: &mut Ids,
    pool: &Pool,
    number: usize,
) -> Timeline {
    let name = format!("Scene {number:03} {}", words(numbers, 1));
    let mut timeline = Timeline::new(ids.make('t'), name, RATE);
    let first = spec.other_clips * 2 / 5;
    let second = (spec.other_clips - 2 * first) / 2;
    let effects = spec.other_clips - 2 * first - second;
    let frames = whole(first.max(1)) * 150;
    let mut scene = Track::new("V1", TrackKind::Video);
    for (start, length) in slots(numbers, first, frames) {
        let reel = any(numbers, &pool.cameras);
        scene
            .clips
            .push(Shared::new(media_clip(numbers, ids, reel, start, length)));
    }
    let mut inserts = Track::new("V2", TrackKind::Video);
    for (start, length) in slots(numbers, second, frames) {
        let reel = any(numbers, &pool.cameras);
        inserts
            .clips
            .push(Shared::new(media_clip(numbers, ids, reel, start, length)));
    }
    let dialogue = linked_track(numbers, ids, &mut scene, 1);
    let sound = sound_track(
        &Spec {
            frames,
            ..spec.clone()
        },
        numbers,
        ids,
        pool,
        (2, effects),
    );
    timeline.tracks = shared([scene, inserts, dialogue, sound]);
    timeline
}

// ---------------------------------------------------------------------------------------------
// Photos
// ---------------------------------------------------------------------------------------------

/// A photo of each still of the pool: rated, flagged and labelled as they are drawn, some with
/// keywords and a title, and three in ten graded by one corrector.
fn photos_of(numbers: &mut Numbers, ids: &mut Ids, pool: &Pool) -> Vec<Photo> {
    pool.stills
        .iter()
        .map(|reel| {
            let mut photo = Photo::new(ids.make('p'), reel.id.clone());
            photo.rating = *any(numbers, &[0, 0, 0, 1, 2, 3, 4, 5]);
            photo.flag = *any(
                numbers,
                &[Flag::None, Flag::None, Flag::None, Flag::Pick, Flag::Reject],
            );
            if numbers.chance(20) {
                photo.label = Some(*any(numbers, &Label::ALL));
            }
            if numbers.chance(40) {
                // Each once: words that follow one another in the list.
                let from = place(numbers.within(0, 20));
                let count = place(numbers.within(1, 3));
                photo.keywords = WORDS[from..from + count]
                    .iter()
                    .map(|word| (*word).to_owned())
                    .collect();
            }
            if numbers.chance(15) {
                photo.title = words(numbers, 2);
            }
            if numbers.chance(30) {
                photo.versions[0].grade = graded(numbers, ids, 1);
            }
            photo
        })
        .collect()
}

/// The albums of the photos: none where there is no photo; else six at the top, every third of
/// them with one inside it, each photo in one of the eight by its place.
fn albums_of(ids: &mut Ids, photos: &[Photo]) -> Vec<Album> {
    if photos.is_empty() {
        return vec![];
    }
    let mut albums: Vec<Album> = vec![];
    for at in 0..6 {
        let album = Album::new(ids.make('l'), format!("Location {:02}", at + 1));
        let inside = (at % 3 == 0).then(|| {
            let mut inner = Album::new(ids.make('l'), format!("Selects {:02}", at + 1));
            inner.parent = Some(album.id.clone());
            inner
        });
        albums.push(album);
        albums.extend(inside);
    }
    let count = albums.len();
    for (at, photo) in photos.iter().enumerate() {
        albums[at % count].photos.push(photo.id.clone());
    }
    albums
}

/// The ids of the clips of a track that a transition lies at.
#[must_use]
pub fn at_transitions(track: &Track) -> HashSet<&str> {
    track
        .transitions
        .iter()
        .flat_map(|transition| [transition.left.as_str(), transition.right.as_str()])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_gives_the_same_bytes_and_another_seed_others() {
        let spec = Spec::of(Size::M);
        let project = large(&spec, 7);
        let bytes = serde_json::to_vec_pretty(&project).unwrap();
        assert_eq!(serde_json::to_vec_pretty(&large(&spec, 7)).unwrap(), bytes);
        assert_eq!(
            written(&project).0,
            u64::try_from(bytes.len()).unwrap() + 1,
            "the bytes and the newline that the store writes"
        );
        assert_eq!(written(&project), written(&large(&spec, 7)));
        assert_ne!(written(&project).1, written(&large(&spec, 8)).1);
    }

    #[test]
    fn a_project_of_the_middle_size_has_what_its_spec_says_and_is_read_back_as_it_is() {
        let spec = Spec::of(Size::M);
        let project = large(&spec, 7);
        let counts = Counts::of(&project.timelines[0]);
        assert_eq!(
            counts,
            Counts {
                video_tracks: 4,
                audio_tracks: 8,
                video_clips: 750,
                audio_clips: 1250,
                transitions: 75,
                cues: 500,
                graded: 750,
                nodes: 1500,
                keyframes: 12_500,
                markers: counts.markers,
                frames: counts.frames,
            }
        );
        assert!(counts.markers >= spec.markers, "{counts:?}");
        assert!(counts.frames <= spec.frames, "{counts:?}");
        assert!(counts.frames > spec.frames * 9 / 10, "{counts:?}");
        assert_eq!(project.media.len(), 1000);
        assert_eq!(project.timelines.len(), 1);
        // It is valid as it is: read back, it is put right in nothing.
        let text = serde_json::to_string(&project).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&text).unwrap(), project);
    }

    #[test]
    fn the_clips_of_a_large_project_are_of_varied_lengths_with_gaps_links_and_other_speeds() {
        let project = large(&Spec::of(Size::M), 7);
        let main = &project.timelines[0];
        let first = &main.tracks[0];
        let lengths: HashSet<i64> = first.clips.iter().map(|clip| clip.length).collect();
        assert!(lengths.len() > 50, "{} lengths", lengths.len());
        let gaps = first
            .clips
            .windows(2)
            .filter(|pair| pair[0].end() < pair[1].start)
            .count();
        assert!(gaps > 30 && gaps < first.clips.len() - 30, "{gaps} gaps");
        let clips = || main.tracks.iter().flat_map(|track| &track.clips);
        let linked = clips().filter(|clip| clip.link.is_some()).count();
        assert_eq!(
            linked,
            2 * (300 + 150),
            "the first two tracks and their sound"
        );
        assert!(clips().filter(|clip| clip.speed != Speed::ONE).count() > 100);
        assert!(clips().filter(|clip| clip.reverse).count() > 10);
        assert!(clips().filter(|clip| clip.name.is_some()).count() > 30);
        assert!(clips().any(|clip| matches!(clip.source, Source::Title { .. })));
        assert!(clips().any(|clip| clip.transform.x != Param::Fixed(0.0)));
    }

    #[test]
    fn a_small_spec_with_versions_photos_and_other_timelines_is_made_valid() {
        let spec = Spec {
            frames: 12_000,
            video_tracks: 3,
            audio_tracks: 3,
            video_clips: 100,
            audio_clips: 100,
            transitions: 10,
            cues: 20,
            graded: 60,
            nodes: 3,
            keyframes: 600,
            markers: 5,
            media: 60,
            photos: 10,
            timelines: 6,
            versions: 2,
            other_clips: 20,
        };
        let project = large(&spec, 3);
        assert_eq!(project.timelines.len(), 6);
        assert_eq!(project.photos.len(), 10);
        assert_eq!(project.media.len(), 60);
        let main = Counts::of(&project.timelines[0]);
        assert_eq!((main.video_clips, main.audio_clips), (100, 100));
        assert_eq!((main.graded, main.nodes, main.keyframes), (60, 180, 600));
        assert_eq!(main.transitions, 10);
        for older in &project.timelines[1..=2] {
            let counts = Counts::of(older);
            assert!(counts.video_clips + counts.audio_clips >= 180, "{counts:?}");
            assert!(counts.frames <= main.frames, "{counts:?}");
        }
        for other in &project.timelines[3..] {
            let counts = Counts::of(other);
            assert_eq!(counts.video_clips + counts.audio_clips, 20, "{counts:?}");
        }
        assert_eq!(
            project.albums.iter().map(|a| a.photos.len()).sum::<usize>(),
            10
        );
    }

    #[test]
    fn a_size_is_named_as_the_benchmarks_name_it() {
        for size in [Size::M, Size::L, Size::Xl] {
            assert_eq!(Size::named(size.name()), Some(size));
        }
        assert_eq!(Size::named("xl"), Some(Size::Xl));
        assert_eq!(Size::named("S"), None);
        assert_eq!(Spec::of(Size::L).clips(), 8000);
        assert_eq!(Spec::of(Size::Xl).clips(), 20_000);
    }
}
