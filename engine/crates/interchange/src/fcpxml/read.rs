//! A timeline read from FCPXML, versions 1.8 to 1.15: the text of an `.fcpxml` file, or of the
//! `Info.fcpxml` of an `.fcpxmld`, which is a folder (choosing the file in it is not done here).
//!
//! # A file of the studio
//!
//! A file that the studio wrote carries the timeline as the studio keeps it, in a comment
//! (see [`super`]). Where the file still says what the studio writes of that timeline, to
//! the letter, the timeline is read from there, as it was written. Where it does not, the
//! file was changed since: it is read by its elements, which is noted.
//!
//! # What is read of any file
//!
//! - **The timeline** is the `sequence` of the first `project`; the other projects are
//!   noted. A file with no project, only the clips of an event, is read by the first compound
//!   clip among its resources, which is noted. Its rate and the size of its picture are those
//!   of its `format`, its start that of its `tcStart`, and it is drop-frame where its
//!   `tcFormat` says `DF`.
//! - **Storylines and lanes to tracks.** Every clip is put at its place on the timeline:
//!   an item of a storyline where the storyline has it, and what is connected to an item so
//!   far after the item's start as its `offset` is after the item's own `start`. Its lane is
//!   its own and those of what it is connected to, added. The picture of each lane is a
//!   track of picture, from the lowest lane up, the primary storyline being lane 0; the
//!   sound of each lane a track of sound, that of lane 0 first, then the lanes below it from
//!   the nearest down, then those above. Two clips of one lane that lie over one another, as
//!   clips connected at one place may, are put on tracks of their own. Captions are tracks
//!   of subtitles, one for each role, which says their language. Roles of sound are not
//!   tracks, and are not read.
//! - **Clips.** An `asset-clip` is a clip of the picture of its file and one of its sound,
//!   linked, as its file has them and its `srcEnable` allows. A `clip` holds its picture and
//!   its sound as `video` and `audio` elements inside it, each of which is a clip of what the
//!   `clip` shows of it. A `gap` is nothing, a `title` a title by its text, and a `video`
//!   that names no file, a generator, a black colour, which is noted.
//! - **Speed.** A `timeMap` is read as the speeds between its points, each going on a
//!   straight line: one speed forward or backward, a freeze frame where the source does not
//!   move, and speed points where the speed changes. A `conform-rate` that scales, which
//!   plays the frames of a file of another rate one for one, is a speed of the rate of the
//!   timeline over that of the file. A `timeMap` of a `clip` is that of the `video` and
//!   `audio` in it.
//! - **Transitions** of a storyline, between two clips: so far before their cut and after it
//!   as they lie. One at the head or the tail of a clip, which is a fade, is noted.
//! - **`adjust-transform`, `adjust-crop` (a trim), `adjust-blend` and `adjust-volume`**, with
//!   their keys, as [`super`] writes them.
//! - **Markers.** A `marker` of a clip is a marker of it; a `chapter-marker`, and a marker
//!   of a gap, is a marker of the timeline. A to-do marker is red, and green once done.
//! - **Multicam clips.** An `mc-clip` of the primary storyline, or connected to an item of
//!   it, is a clip of a multicam clip ([`Content::Multicam`]): of its picture, of its sound,
//!   or of both, linked, as its `srcEnable` allows, seen as the angle that its `mc-source`
//!   names for the picture and heard as the one that it names for the sound (the first angle,
//!   where none is named). Each `multicam` that such a clip is cut from is read once, as a
//!   multicam clip beside the timeline ([`Timeline::multicams`]): its angles in their order,
//!   named as the file names them (`Angle 1` where it names none), each the track of picture
//!   and the track of sound of what its storyline holds, read as the timeline is read, from
//!   the timecode that it starts at; an angle that holds nothing is left out, and one that
//!   holds more than a track of each keeps the first, which is noted.
//! - **What holds other clips is laid flat**, each with a note: a compound clip (`ref-clip`)
//!   by the storyline of its `media`, a synchronized clip (`sync-clip`) by what is in it, a
//!   multicam clip (`mc-clip`) within another clip, or one whose `multicam` holds no angle
//!   that is read, by its active angles, and an audition by its pick. Each shows what of its
//!   contents lies within it.
//! - **The effects of a clip** (`filter-video`, `filter-audio`) are not read, which is noted
//!   for each.
//! - **Anything else** is passed over, with a note for each kind of element; never a failure.
//!
//! # What is too much
//!
//! The text is parsed only where that is safe (see [`clavilux_model::xml`]). How long it is
//! does not say how much there is to read of it: what a compound clip holds is read again
//! wherever the clip is used, so that a small file may hold more than is ever read; what is
//! said of one thing may be copied for many; and one thing may be looked for among many. All
//! of that is counted as the file is read (`Load`). Once there is more than `MOST` of
//! anything, nothing more is read, and the file is refused with what there is too much of
//! ([`FcpxmlError::TooMuch`]).

use std::collections::{BTreeMap, BTreeSet};

use clavilux_model::footage::nested_scale;
use clavilux_model::retime::{SignedSpeed, SpeedPoint};
use clavilux_model::xml::{at_most, Refused};
use clavilux_model::Rate;

use super::{
    as_written_before, frame_of, shared, value_at, Seconds, BLEND_MODES, FORMER_OWN, NAMED_RATES,
    OWN, REEL_KEY,
};
use crate::ir::{
    Angle, Clip, Content, Crop, Gap, Item, KeyPoint, Keyed, Marker, Media, Multicam, Note,
    NoteKind, Picture, Place, Sound, SourceRange, Timeline, Timing, Track, TrackKind, Transform,
    Transition, TransitionKind,
};
use crate::{otio, xml};

/// A node of the file.
type Xml<'a> = roxmltree::Node<'a, 'a>;

/// The elements that lie in a storyline, or are connected to an item of one.
const STORY: [&str; 13] = [
    "asset-clip",
    "audio",
    "audition",
    "caption",
    "clip",
    "gap",
    "mc-clip",
    "ref-clip",
    "spine",
    "sync-clip",
    "title",
    "transition",
    "video",
];

/// The elements of an item that are of itself, and are read where they are understood or
/// passed over in silence.
const OF_ITSELF: [&str; 22] = [
    "adjust-blend",
    "adjust-crop",
    "adjust-transform",
    "adjust-volume",
    "audio-channel-source",
    "audio-role-source",
    "bookmark",
    "chapter-marker",
    "conform-rate",
    "keyword",
    "marker",
    "mc-source",
    "metadata",
    "note",
    "param",
    "rating",
    "sync-source",
    "text",
    "text-style-def",
    "timeMap",
    "analysis-marker",
    "reserved",
];

/// The samples a second of the sound of a timeline that the project takes.
const SOUND_RATES: [u32; 3] = [44100, 48000, 96000];

/// How deep clips may hold clips before they are taken for a ring of them.
const DEEPEST: u8 = 16;

/// How much is read of a file.
#[derive(Clone, Copy, Debug, Default)]
struct Load {
    /// The elements of its storylines, each as often as it is read.
    elements: usize,
    /// Those of them that are transitions, and the clips that are made of them.
    clips: usize,
    /// The markers, and the keys and the speed points of those clips.
    points: usize,
    /// What is noted of them.
    notes: usize,
    /// The bytes that they are written in, as often, and with them those that are kept or
    /// copied for them beyond what they are written in. A thing that is looked for among
    /// others counts as a byte for each of those.
    bytes: usize,
    /// The elements that are read within one another at once, through whatever clips hold
    /// them.
    deep: usize,
}

/// The most that is read of a file.
///
/// Many elements may be read for few clips: all that a clip holds is read where it is laid
/// flat, however little it shows of it, as the whole angle is for each `mc-clip` that a
/// compound clip holds. The clips and the transitions are what the tracks are made of, which
/// takes time by the square of them; the largest film of the benchmarks has some 20 000.
///
/// An import makes JSON of what is read, in which a marker, a key, a speed point or a note
/// takes some 1 KB, however little of the file it is written in. That film has some 100 000
/// keys.
///
/// An `mc-clip` that is connected to another takes the most of the stack: 18 KB in a debug
/// build, and 8 KB in a release build, of the 2 MiB that a thread has. So 64 of them take
/// little more than half of it. As many compound clips within one another as may be
/// ([`DEEPEST`]), each in a storyline that is connected to a clip, are 48 elements.
const MOST: Load = Load {
    elements: 1_000_000,
    clips: 100_000,
    points: 1_000_000,
    notes: 100_000,
    bytes: 1 << 30,
    deep: 64,
};

/// Why a file cannot be read as FCPXML.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FcpxmlError {
    /// The text is not XML.
    #[error("the file is not XML: {0}")]
    Xml(String),
    /// It is not safe to parse the text, or to read what its clips hold: what there is too
    /// much of.
    #[error("the file is not safe to read: {0}")]
    TooMuch(String),
    /// The XML is not FCPXML: its root is another element.
    #[error("the file is not FCPXML: its root is <{0}>")]
    NotFcpxml(String),
    /// The file has no project, and no compound clip, with a storyline to read.
    #[error("the file has no project and no compound clip with a storyline to read")]
    NoSequence,
}

/// The name of an element.
fn name_of(node: Xml<'_>) -> &str {
    node.tag_name().name()
}

/// Whether `node` is the element named `name`.
fn is_named(node: Xml<'_>, name: &str) -> bool {
    node.is_element() && name_of(node) == name
}

/// The first child of `node` that is the element named `name`.
fn child<'a>(node: Xml<'a>, name: &str) -> Option<Xml<'a>> {
    node.children().find(|child| is_named(*child, name))
}

/// The children of `node` that are named `name`.
fn children<'a>(node: Xml<'a>, name: &'a str) -> impl Iterator<Item = Xml<'a>> {
    node.children().filter(move |child| is_named(*child, name))
}

/// Whether `node` lies in a storyline, or is connected to an item of one.
fn is_story(node: Xml<'_>) -> bool {
    node.is_element() && STORY.contains(&name_of(node))
}

/// The time that the attribute `attribute` of `node` writes: nothing where it has none.
fn time_of(node: Xml<'_>, attribute: &str) -> Seconds {
    node.attribute(attribute)
        .and_then(Seconds::parse)
        .unwrap_or(Seconds::ZERO)
}

/// The lane of `node`: 0 where it says none.
fn lane_of(node: Xml<'_>) -> i64 {
    node.attribute("lane")
        .and_then(|lane| lane.trim().parse().ok())
        .unwrap_or(0)
}

/// A number that is written.
fn real(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

/// Two numbers with a blank between them, as a place and a size are written.
fn pair(text: &str) -> Option<(f64, f64)> {
    let mut numbers = text.split_whitespace().map(real);
    Some((numbers.next()??, numbers.next()??))
}

/// A level that is written in decibels: `-6dB`.
fn decibels(text: &str) -> Option<f64> {
    let text = text.trim();
    real(text.strip_suffix("dB").unwrap_or(text))
}

/// The rate of frames that last `frame` each.
fn rate_of(frame: Seconds) -> Option<Rate> {
    let (num, den) = frame.parts();
    let rate = Rate {
        num: u32::try_from(den).ok()?,
        den: u32::try_from(num).ok()?,
    };
    (rate.num > 0 && rate.den > 0).then_some(rate)
}

/// The part of the range `whole` that lies in `window`: none of it where its end is not
/// after its start.
fn within(whole: (Seconds, Seconds), window: Option<(Seconds, Seconds)>) -> (Seconds, Seconds) {
    match window {
        Some((from, to)) => (whole.0.max(from), whole.1.min(to)),
        None => whole,
    }
}

/// The points of the `timeMap` of `node`, each the time of the clip and the time of its
/// source, in the order of the time of the clip; and whether any of them eases.
fn time_map(node: Xml<'_>) -> Option<(Vec<(Seconds, Seconds)>, bool)> {
    let map = child(node, "timeMap")?;
    let mut eased = false;
    let mut points: Vec<(Seconds, Seconds)> = children(map, "timept")
        .filter_map(|point| {
            eased |= point.attribute("interp").is_some_and(|i| i != "linear");
            Some((
                Seconds::parse(point.attribute("time")?)?,
                Seconds::parse(point.attribute("value")?)?,
            ))
        })
        .collect();
    points.sort_by_key(|point| point.0);
    (!points.is_empty()).then_some((points, eased))
}

/// The time of the source at the time `at`, along `points`, which are in the order of their
/// times: on the straight line between the two points about it, and on the line of the
/// nearest two beyond the first and the last. They are looked through by halves, since each
/// key of a clip is found so, however many of both a clip has.
fn path_at(points: &[(Seconds, Seconds)], at: Seconds) -> Seconds {
    match points {
        [] => Seconds::ZERO,
        [only] => only.1,
        [_, between @ .., _] => {
            let next = 1 + between.partition_point(|point| point.0 < at);
            let (from, to) = (points[next - 1], points[next]);
            match at.minus(from.0).over(to.0.minus(from.0)) {
                Some(part) => from.1.plus(to.1.minus(from.1).times(part)),
                None => from.1,
            }
        }
    }
}

/// A speed as the project keeps one: exactly where its numbers are ones that it holds, and
/// to the thousandth otherwise.
fn signed(slope: Seconds) -> SignedSpeed {
    let (num, den) = slope.parts();
    match (i64::try_from(num), u32::try_from(den)) {
        (Ok(num), Ok(den)) => SignedSpeed { num, den },
        _ => match Timing::of_scalar(slope.number()) {
            Timing::Constant(speed) => speed,
            _ => SignedSpeed { num: 0, den: 1 },
        },
    }
}

/// The ticks to a second that two times are both counted in exactly, where there are few
/// enough of them.
fn scale_of(first: Seconds, second: Seconds) -> u32 {
    let (a, b) = (first.parts().1, second.parts().1);
    let both = (a / shared(a, b)).saturating_mul(b);
    u32::try_from(both).unwrap_or(705_600_000)
}

/// How a clip plays its source, and what it shows of it, along `points` (the time of the
/// timeline and the time of the source there) from the time `from` to the time `to` of a
/// timeline of `rate`. The timecode of the file begins at `begins`, and the file is counted
/// in ticks of `scale` to a second where that is known.
fn timing_of(
    points: &[(Seconds, Seconds)],
    (from, to): (Seconds, Seconds),
    begins: Seconds,
    rate: Rate,
    scale: Option<u32>,
) -> (Timing, SourceRange) {
    let mut samples = vec![(from, path_at(points, from))];
    samples.extend(
        points
            .iter()
            .copied()
            .filter(|(time, _)| *time > from && *time < to),
    );
    samples.push((to, path_at(points, to)));
    // The speeds that it goes at, each from the time that it begins at.
    let mut steps: Vec<(Seconds, Seconds)> = vec![];
    for pair in samples.windows(2) {
        let (here, there) = (pair[0], pair[1]);
        let Some(slope) = there.1.minus(here.1).over(there.0.minus(here.0)) else {
            continue;
        };
        if steps.last().map(|last| last.1) != Some(slope) {
            steps.push((here.0, slope));
        }
    }
    let lowest = samples
        .iter()
        .map(|sample| sample.1)
        .min()
        .unwrap_or(Seconds::ZERO);
    let highest = samples
        .iter()
        .map(|sample| sample.1)
        .max()
        .unwrap_or(lowest);
    let mut made: Vec<SpeedPoint> = vec![];
    for (time, slope) in &steps {
        let point = SpeedPoint {
            frame: time.minus(from).frames(rate).max(0),
            speed: signed(*slope),
        };
        // Of two that come to one frame the later is kept.
        match made.last_mut() {
            Some(last) if last.frame >= point.frame => *last = point,
            _ => made.push(point),
        }
    }
    // The one speed that it goes at, where it goes at one.
    let one = if made.len() == 1 {
        made.first().map(|only| only.speed)
    } else {
        None
    };
    let (timing, first) = match one {
        Some(speed) if speed.is_freeze() => (Timing::Freeze, lowest),
        Some(speed) if speed.is_backward() => {
            // Its last frame shows the lowest place that any does: a frame's worth of the
            // source above where the line ends.
            let step = steps
                .first()
                .map_or(Seconds::ZERO, |step| step.1.magnitude());
            (
                Timing::Constant(speed),
                lowest.plus(step.times(frame_of(rate))),
            )
        }
        Some(speed) => (Timing::Constant(speed), lowest),
        None if made.is_empty() => (Timing::Freeze, lowest),
        None => (Timing::Variable(made), lowest),
    };
    let start = first.minus(begins);
    let lasts = if timing == Timing::Freeze {
        Seconds::ZERO
    } else {
        highest.minus(lowest)
    };
    let scale = scale.unwrap_or_else(|| scale_of(start, lasts));
    let range = SourceRange {
        start: start.time(Some(scale)),
        duration: lasts.time(Some(scale)),
    };
    (timing, range)
}

/// What a clip is put among, to be a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Video,
    Audio,
    Subtitle,
}

/// A clip that was read, with where it lies.
#[derive(Debug)]
struct Placed {
    class: Class,
    /// Its lane, from the primary storyline.
    lane: i64,
    /// The role of a caption, which says its language.
    role: String,
    /// The frame of the timeline that it begins at.
    at: i64,
    clip: Clip,
}

/// A transition that was read, with where it lies.
#[derive(Debug)]
struct Join {
    lane: i64,
    /// The frame of its cut.
    cut: i64,
    before: i64,
    after: i64,
    name: String,
    used: bool,
}

/// The speed of what a clip holds: the points of its `timeMap`, which count from the time of
/// its own that it begins at, at the time of the timeline that it begins at.
#[derive(Clone, Debug)]
struct Warp {
    points: Vec<(Seconds, Seconds)>,
    at: Seconds,
    start: Seconds,
}

/// What an element is read within.
#[derive(Clone, Debug)]
struct Scope {
    enabled: bool,
    /// The lane that it lies on, from the primary storyline.
    lane: i64,
    /// The times of the timeline that what holds it shows: all of them, where nothing does.
    window: Option<(Seconds, Seconds)>,
    /// Whether its picture is taken.
    video: bool,
    /// Whether its sound is taken.
    audio: bool,
    /// The speed of what holds it, if that has one.
    warp: Option<Warp>,
    /// How many clips hold it.
    depth: u8,
}

/// What a file is read by.
struct Reader<'a> {
    resources: BTreeMap<&'a str, Xml<'a>>,
    rate: Rate,
    /// The width of the picture of the timeline over its height.
    wide: f64,
    media: Vec<Media>,
    /// Where the timecode of the file of each media begins.
    begins: Vec<Seconds>,
    /// The media of each asset that was read, by the id of the asset.
    assets: BTreeMap<&'a str, usize>,
    placed: Vec<Placed>,
    joins: Vec<Join>,
    markers: Vec<Marker>,
    notes: Vec<Note>,
    /// The elements that were passed over, each once.
    unknown: BTreeSet<&'a str>,
    /// How many clips, groups of linked clips and transitions were given ids.
    named: [usize; 3],
    /// The multicam clips that were read, each with the time that its timecode starts at.
    multicams: Vec<(Multicam, Seconds)>,
    /// What each `media` of a multicam clip was read as, by its id: its place among
    /// `multicams`, or none where it holds no angle that was read.
    made: BTreeMap<&'a str, Option<usize>>,
    /// The most that is read, and how much was.
    most: Load,
    load: Load,
    /// What there first was too much of: nothing is read from then on.
    too_much: Option<Refused>,
}

/// The media ids that the clips of `tracks` are cut from.
fn media_ids(tracks: &[Track]) -> BTreeSet<String> {
    tracks
        .iter()
        .flat_map(|track| &track.items)
        .filter_map(|item| match item {
            Item::Clip(clip) => match &clip.content {
                Content::Media { media, .. } => Some(media.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

impl<'a> Reader<'a> {
    /// Count `elements` and `bytes` more ([`Load`]): whether there is not too much of anything
    /// yet, so that they may be read.
    fn takes(&mut self, elements: usize, bytes: usize) -> bool {
        self.load.elements = self.load.elements.saturating_add(elements);
        self.load.bytes = self.load.bytes.saturating_add(bytes);
        let (load, most) = (self.load, self.most);
        let held = [
            (
                load.elements,
                most.elements,
                "elements to read, each as often as a clip that holds it is used",
            ),
            (
                load.clips,
                most.clips,
                "clips and transitions, each as often as a clip that holds it is used",
            ),
            (
                load.points,
                most.points,
                "markers, keys and speed points, each as often as a clip that holds it is used",
            ),
            (
                load.notes,
                most.notes,
                "things to note, each as often as a clip that holds it is used",
            ),
            (
                load.bytes,
                most.bytes,
                "bytes to read, each as often as a clip that holds it is used",
            ),
            (load.deep, most.deep, "elements to read within one another"),
        ]
        .into_iter()
        .try_for_each(|(count, most, what)| at_most(count, most, what));
        self.too_much = self.too_much.or(held.err());
        self.too_much.is_none()
    }

    /// Refuse the file where there is too much to read of it.
    fn held(&mut self) -> Result<(), FcpxmlError> {
        // The last clip that was made is counted too.
        self.takes(0, 0);
        if let Some(refused) = self.too_much {
            return Err(FcpxmlError::TooMuch(refused.to_string()));
        }
        Ok(())
    }

    fn note(&mut self, kind: NoteKind, reason: String) {
        self.load.notes += 1;
        // The import and its answer hold what it says several times over, as notes, as JSON
        // and as text.
        if self.takes(0, std::mem::size_of::<Note>() + 16 * reason.len()) {
            self.notes.push(Note {
                kind,
                place: Place::Timeline,
                reason,
            });
        }
    }

    /// An id of the letter `letter`, the next of its kind.
    fn fresh(&mut self, kind: usize, letter: char) -> String {
        self.named[kind] += 1;
        self.load.clips += usize::from(kind == 0);
        format!("{letter}{}", self.named[kind])
    }

    /// Put a clip among those that were read. Its keys and its speed points are counted here,
    /// and its markers as they are read.
    fn put(&mut self, placed: Placed) {
        let clip = &placed.clip;
        let keys: usize = clip
            .transform
            .iter()
            .flat_map(|set| [&set.x, &set.y, &set.scale, &set.rotation, &set.opacity])
            .chain(&clip.level)
            .map(|setting| setting.keys.len())
            .sum();
        let speeds = match &clip.timing {
            Timing::Variable(points) => points.len(),
            _ => 0,
        };
        self.load.points += keys + speeds;
        self.placed.push(placed);
    }

    /// Note an element that is not read, once for each name.
    fn passed_over(&mut self, node: Xml<'a>) {
        let name = name_of(node);
        if self.unknown.insert(name) {
            let reason = format!("the element <{name}> is not read: it is passed over");
            self.note(NoteKind::Unknown, reason);
        }
    }

    /// Note the children of an item that are neither read nor known to be of no account: an
    /// effect by its name and that of the item, and anything else once for each element.
    fn others(&mut self, node: Xml<'a>) {
        if node.attribute("srcCh").is_some()
            || node
                .children()
                .any(|child| matches!(name_of(child), "audio-channel-source" | "audio-role-source"))
        {
            self.note(
                NoteKind::Channels,
                format!(
                    "the channel routing of {} is not imported",
                    node.attribute("name").unwrap_or("a clip")
                ),
            );
        }
        let strange: Vec<Xml<'a>> = node
            .children()
            .filter(|child| {
                child.is_element() && !is_story(*child) && !OF_ITSELF.contains(&name_of(*child))
            })
            .collect();
        for child in strange {
            if self.too_much.is_some() {
                return;
            }
            if name_of(child).starts_with("filter-") {
                let reason = format!(
                    "the effect {} of {} is not read",
                    child.attribute("name").unwrap_or(""),
                    node.attribute("name").unwrap_or("a clip")
                );
                self.note(NoteKind::Effect, reason);
            } else {
                self.passed_over(child);
            }
        }
    }

    /// The media of the asset `id`, by its place among the media: none where `id` is no
    /// asset, as the generator of a `video` is not.
    fn media_of(&mut self, id: &'a str) -> Option<usize> {
        if let Some(index) = self.assets.get(id) {
            return Some(*index);
        }
        let asset = self.resources.get(id).copied()?;
        if !is_named(asset, "asset") {
            return None;
        }
        let format = asset
            .attribute("format")
            .and_then(|format| self.resources.get(format).copied());
        let said = |node: Option<Xml<'a>>, name: &str| node.and_then(|node| node.attribute(name));
        let whole = |text: Option<&str>| text.and_then(|text| text.trim().parse::<u32>().ok());
        let moving = said(format, "frameDuration")
            .and_then(Seconds::parse)
            .and_then(rate_of);
        let video = (asset.attribute("hasVideo") == Some("1")).then(|| Picture {
            width: whole(said(format, "width")).unwrap_or(1920),
            height: whole(said(format, "height")).unwrap_or(1080),
            rate: moving.unwrap_or(self.rate),
            still: moving.is_none(),
        });
        let audio = (asset.attribute("hasAudio") == Some("1")).then(|| Sound {
            rate: whole(asset.attribute("audioRate")).unwrap_or(48000),
            channels: asset
                .attribute("audioChannels")
                .and_then(|channels| channels.trim().parse().ok())
                .unwrap_or(2),
        });
        // Its length in the parts of a second that the file writes it in, where the project
        // holds such numbers.
        let duration = asset
            .attribute("duration")
            .and_then(Seconds::written)
            .filter(|(num, _)| *num > 0)
            .map(
                |(num, den)| match (i64::try_from(num), u32::try_from(den)) {
                    (Ok(ticks), Ok(scale)) => clavilux_model::Time { ticks, scale },
                    _ => Seconds::new(num, den).time(None),
                },
            );
        // Version 1.9 and later name the file in a `media-rep`, the earlier in `src`.
        let named = children(asset, "media-rep")
            .find(|rep| {
                rep.attribute("kind")
                    .is_none_or(|kind| kind == "original-media")
            })
            .or_else(|| child(asset, "media-rep"))
            .and_then(|rep| rep.attribute("src"));
        let path = named.or_else(|| asset.attribute("src")).unwrap_or("");
        let begins = time_of(asset, "start");
        let counted = video
            .filter(|picture| !picture.still)
            .map_or(self.rate, |picture| picture.rate);
        let reel = asset
            .descendants()
            .filter(|md| is_named(*md, "md") && md.attribute("key") == Some(REEL_KEY))
            .find_map(|md| md.attribute("value"))
            .filter(|reel| !reel.is_empty());
        let index = self.media.len();
        self.media.push(Media {
            duration,
            video,
            audio,
            start: (!begins.is_zero()).then(|| begins.frames(counted)),
            reel: reel.map(str::to_owned),
            ..Media::named(
                format!("m{}", index + 1),
                asset.attribute("name").unwrap_or("Media"),
                crate::otio::path_of_url(path),
            )
        });
        self.begins.push(begins);
        self.assets.insert(id, index);
        Some(index)
    }

    /// A marker as it is exchanged, at frame `at`.
    fn marker(&mut self, marker: Xml<'_>, at: i64) -> Marker {
        self.load.points += 1;
        // It may take more than it is written in.
        self.takes(0, std::mem::size_of::<Marker>());
        let frames = time_of(marker, "duration").frames(self.rate);
        let color = match marker.attribute("completed") {
            Some("0") => "RED",
            Some("1") => "GREEN",
            _ => "",
        };
        Marker {
            at,
            // A marker of one frame is a place, as Final Cut writes every marker.
            length: if frames <= 1 { 0 } else { frames },
            color: color.to_owned(),
            name: marker.attribute("value").unwrap_or("").to_owned(),
            note: marker.attribute("note").unwrap_or("").to_owned(),
        }
    }

    /// The markers of `node`, which begins at the time `at` of the timeline and at `start`
    /// of its own: those of a clip that lasts `length` frames from frame `first`, which are
    /// given back, and those of the timeline, which are kept. A marker of a clip that the
    /// clip does not show is left out.
    fn markers_of(
        &mut self,
        node: Xml<'_>,
        (at, start): (Seconds, Seconds),
        (first, length): (i64, i64),
        of_clip: bool,
    ) -> Vec<Marker> {
        let mut own = vec![];
        let marks = node
            .children()
            .filter(|child| is_named(*child, "marker") || is_named(*child, "chapter-marker"));
        for marker in marks {
            if self.too_much.is_some() {
                break;
            }
            let lies = at.plus(time_of(marker, "start").minus(start));
            let frame = lies.frames(self.rate);
            if of_clip && is_named(marker, "marker") {
                if (first..first.saturating_add(length)).contains(&frame) {
                    own.push(self.marker(marker, frame - first));
                }
            } else if frame >= 0 && (first..first.saturating_add(length)).contains(&frame) {
                let made = self.marker(marker, frame);
                self.markers.push(made);
            }
        }
        own
    }

    /// The keys of the `param` of `adjust` named `name`: each the time of the clip's own
    /// that it is at, and what it says.
    fn keys_of(adjust: Xml<'a>, name: &str) -> Vec<(Seconds, &'a str)> {
        adjust
            .children()
            .filter(|param| is_named(*param, "param") && param.attribute("name") == Some(name))
            .flat_map(|param| param.descendants().filter(|key| is_named(*key, "keyframe")))
            .filter_map(|key| {
                Some((
                    Seconds::parse(key.attribute("time")?)?,
                    key.attribute("value")?,
                ))
            })
            .collect()
    }

    /// A setting of its keys, each at a place of the source, or of its one value where it has
    /// none: its value is that at the place `first`, which the clip begins at.
    fn keyed(
        mut keys: Vec<(Seconds, f64)>,
        fixed: f64,
        first: Seconds,
        scale: Option<u32>,
    ) -> Keyed {
        if keys.is_empty() {
            return Keyed::fixed(fixed);
        }
        keys.sort_by_key(|key| key.0);
        let mut made = Keyed {
            value: fixed,
            keys: keys
                .iter()
                .map(|(place, value)| KeyPoint {
                    at: place.time(scale),
                    value: *value,
                })
                .collect(),
        };
        made.value = value_at(&made, first);
        made
    }

    /// Where the picture of `node` is put, how it is cut and how it is laid over what is
    /// below it. `place` tells the place of the source at a time of the clip's own, and
    /// `first` is the place that the clip begins at.
    #[allow(
        clippy::too_many_lines,
        reason = "the settings of a picture, one after another"
    )]
    fn picture_of(
        &mut self,
        node: Xml<'a>,
        place: &dyn Fn(Seconds) -> Seconds,
        first: Seconds,
        scale: Option<u32>,
    ) -> (Option<Transform>, Option<Crop>, Option<String>) {
        let enabled = |adjust: &Xml<'a>| adjust.attribute("enabled") != Some("0");
        let moved = child(node, "adjust-transform").filter(enabled);
        let blend = child(node, "adjust-blend").filter(enabled);
        if moved
            .and_then(|adjust| adjust.attribute("anchor"))
            .and_then(pair)
            .is_some_and(|(x, y)| x != 0.0 || y != 0.0)
        {
            self.note(
                NoteKind::Transform,
                "the non-centre transform anchor is not imported".into(),
            );
        }
        // The keys of a setting of two numbers, of which `pick` takes one, and of one.
        let two = |adjust: Option<Xml<'a>>, name: &str, pick: fn((f64, f64)) -> f64| {
            let keys = adjust.map_or_else(Vec::new, |adjust| Self::keys_of(adjust, name));
            keys.into_iter()
                .filter_map(|(time, said)| Some((place(time), pick(pair(said)?))))
                .collect::<Vec<_>>()
        };
        let one = |adjust: Option<Xml<'a>>, name: &str| {
            let keys = adjust.map_or_else(Vec::new, |adjust| Self::keys_of(adjust, name));
            keys.into_iter()
                .filter_map(|(time, said)| Some((place(time), real(said)?)))
                .collect::<Vec<_>>()
        };
        let fixed =
            |adjust: Option<Xml<'a>>, name: &str| adjust.and_then(|adjust| adjust.attribute(name));
        let wide = self.wide;
        let (x, y) = fixed(moved, "position")
            .and_then(pair)
            .unwrap_or((0.0, 0.0));
        let (size, tall) = fixed(moved, "scale").and_then(pair).unwrap_or((1.0, 1.0));
        let turn = fixed(moved, "rotation").and_then(real).unwrap_or(0.0);
        let amount = fixed(blend, "amount").and_then(real).unwrap_or(1.0);
        // Final Cut counts a place in hundredths of the height of the picture, to the right
        // and up, and a turn anticlockwise.
        let right = |x: f64| x / (wide * 100.0);
        let down = |y: f64| -y / 100.0;
        let across: Vec<(Seconds, f64)> = two(moved, "position", |both| both.0)
            .into_iter()
            .map(|(at, x)| (at, right(x)))
            .collect();
        let along: Vec<(Seconds, f64)> = two(moved, "position", |both| both.1)
            .into_iter()
            .map(|(at, y)| (at, down(y)))
            .collect();
        let turned: Vec<(Seconds, f64)> = one(moved, "rotation")
            .into_iter()
            .map(|(at, turn)| (at, -turn))
            .collect();
        let transform = Transform {
            x: Self::keyed(across, right(x), first, scale),
            y: Self::keyed(along, down(y), first, scale),
            scale: Self::keyed(two(moved, "scale", |both| both.0), size, first, scale),
            rotation: Self::keyed(turned, -turn, first, scale),
            opacity: Self::keyed(one(blend, "amount"), amount, first, scale),
        };
        if (size - tall).abs() > 1e-9 {
            let reason = format!(
                "the clip {} is made {size} as wide and {tall} as tall: it is read as {size} \
                 both ways",
                node.attribute("name").unwrap_or("")
            );
            self.note(NoteKind::Transform, reason);
        }
        let as_it_is = Transform {
            x: Keyed::fixed(0.0),
            y: Keyed::fixed(0.0),
            scale: Keyed::fixed(1.0),
            rotation: Keyed::fixed(0.0),
            opacity: Keyed::fixed(1.0),
        };
        let transform = (transform != as_it_is).then_some(transform);
        let crop = child(node, "adjust-crop")
            .filter(enabled)
            .and_then(|adjust| {
                let Some(trim) = child(adjust, "trim-rect")
                    .filter(|_| adjust.attribute("mode").is_none_or(|mode| mode == "trim"))
                else {
                    let reason = format!(
                        "the crop of the clip {} is not a trim: it is not read",
                        node.attribute("name").unwrap_or("")
                    );
                    self.note(NoteKind::Crop, reason);
                    return None;
                };
                let edge = |name: &str| {
                    let hundredths = trim.attribute(name).and_then(real).unwrap_or(0.0);
                    Keyed::fixed(hundredths / 100.0)
                };
                Some(Crop {
                    left: edge("left"),
                    right: edge("right"),
                    top: edge("top"),
                    bottom: edge("bottom"),
                    softness: Keyed::fixed(0.0),
                })
            });
        let mode = fixed(blend, "mode")
            .and_then(|mode| mode.trim().parse::<u32>().ok())
            .filter(|mode| *mode != 0);
        let composite = mode.and_then(|mode| {
            let found = BLEND_MODES.iter().find(|(_, number)| *number == mode);
            if found.is_none() {
                let reason = format!(
                    "the blend mode {mode} of the clip {} is none that the project has: the \
                     clip is laid over what is below it as it is",
                    node.attribute("name").unwrap_or("")
                );
                self.note(NoteKind::Composite, reason);
            }
            found.map(|(name, _)| (*name).to_owned())
        });
        (transform, crop, composite)
    }

    /// The level of the sound of `node`, as [`Reader::picture_of`] reads its picture.
    fn level_of(
        node: Xml<'a>,
        place: &dyn Fn(Seconds) -> Seconds,
        first: Seconds,
        scale: Option<u32>,
    ) -> Option<Keyed> {
        let adjust =
            child(node, "adjust-volume").filter(|item| item.attribute("enabled") != Some("0"))?;
        let keys: Vec<(Seconds, f64)> = Self::keys_of(adjust, "amount")
            .into_iter()
            .filter_map(|(time, said)| Some((place(time), decibels(said)?)))
            .collect();
        let fixed = adjust.attribute("amount").and_then(decibels).unwrap_or(0.0);
        let level = Self::keyed(keys, fixed, first, scale);
        (level != Keyed::fixed(0.0)).then_some(level)
    }

    /// The speed that a `conform-rate` of `node` plays its file at, if it scales: the rate
    /// of the timeline over the rate of the file.
    fn conformed(&self, node: Xml<'_>) -> Option<Seconds> {
        let conform = child(node, "conform-rate")?;
        if conform.attribute("scaleEnabled") == Some("0") {
            return None;
        }
        let said = conform.attribute("srcFrameRate")?;
        let (num, den, _) = NAMED_RATES.iter().find(|(_, _, name)| *name == said)?;
        let speed = Seconds::new(
            i128::from(self.rate.num) * i128::from(*den),
            i128::from(self.rate.den) * i128::from(*num),
        );
        (speed != Seconds::new(1, 1)).then_some(speed)
    }

    /// Which of the picture and the sound of `node` are taken: what `scope` takes and its
    /// `srcEnable` allows.
    fn enabled(node: Xml<'_>, scope: &Scope) -> (bool, bool) {
        let allowed = node.attribute("srcEnable").unwrap_or("all");
        (
            scope.video && allowed != "audio",
            scope.audio && allowed != "video",
        )
    }

    /// A clip of the file of an `asset-clip`, a `video` or an `audio`: of its picture, of its
    /// sound, or of both, linked. It begins at the time `at` of the timeline and at `start`
    /// of its own, and lasts `lasts`.
    #[allow(
        clippy::too_many_lines,
        reason = "what a clip shows, how it plays it, and what is set on it"
    )]
    fn leaf(
        &mut self,
        node: Xml<'a>,
        (at, start, lasts): (Seconds, Seconds, Seconds),
        scope: &Scope,
        (video, audio): (bool, bool),
    ) {
        let rate = self.rate;
        let name = node.attribute("name").unwrap_or("");
        let Some(index) = node.attribute("ref").and_then(|id| self.media_of(id)) else {
            // A `video` that names no file is a generator.
            if video {
                let reason = format!("the generator {name} is not read: it is a black colour");
                self.note(NoteKind::Generator, reason);
                let content = Content::Color {
                    rgba: [0, 0, 0, 255],
                };
                self.plain(node, (at, start, lasts), scope, Class::Video, content);
            }
            return;
        };
        let found = &self.media[index];
        let (video, audio) = (
            video && found.video.is_some(),
            audio && found.audio.is_some(),
        );
        let scale = found.duration.map(|duration| duration.scale);
        let still = found.video.is_some_and(|v| v.still);
        let begins = self.begins[index];
        if !video && !audio {
            return;
        }
        // What holds it and has a speed shows it all through; else it lies where it says.
        let whole = match (&scope.warp, scope.window) {
            (Some(_), Some(window)) => window,
            _ => (at, at.plus(lasts)),
        };
        let (from, to) = within(whole, scope.window);
        let from = from.max(Seconds::ZERO);
        let first = from.frames(rate);
        let length = to.frames(rate) - first;
        if length <= 0 {
            return;
        }
        // What is said of its file is copied: its name for the clip, twice for its picture and
        // twice for its sound, and all of it for the multicam clip that the clip is in.
        let found = &self.media[index];
        let reel = found.reel.as_ref().map_or(0, String::len);
        let copied = 4 * found.name.len() + found.path.len() + reel;
        let (id, of_media) = (found.id.clone(), found.name.clone());
        if !self.takes(0, copied) {
            return;
        }
        let own = time_map(node);
        let one = Seconds::new(1, 1);
        let mut eased = false;
        let mut points: Vec<(Seconds, Seconds)> = match (&scope.warp, own) {
            (Some(warp), _) => {
                // The time of what holds it, told in the time of the file.
                let offset = time_of(node, "offset");
                warp.points
                    .iter()
                    .map(|(time, value)| {
                        (
                            warp.at.plus(time.minus(warp.start)),
                            start.plus(value.minus(offset)),
                        )
                    })
                    .collect()
            }
            (None, Some((map, smooth))) => {
                eased = smooth;
                map.into_iter()
                    .map(|(time, value)| (at.plus(time.minus(start)), value))
                    .collect()
            }
            (None, None) => vec![(at, start), (at.plus(one), start.plus(one))],
        };
        if let Some(speed) = self.conformed(node) {
            for point in &mut points {
                point.1 = begins.plus(point.1.minus(begins).times(speed));
            }
        }
        if eased {
            let reason = format!(
                "the speed of the clip {name} eases from one point to the next: it is read as \
                 straight lines"
            );
            self.note(NoteKind::Effect, reason);
        }
        let (timing, range) = timing_of(&points, (from, to), begins, rate, scale);
        let shown_by = if name.is_empty() {
            of_media.as_str()
        } else {
            name
        };
        let mut made = Clip::new(
            String::new(),
            shown_by,
            length,
            Content::Media { media: id, range },
        );
        made.timing = timing;
        made.enabled = scope.enabled && node.attribute("enabled") != Some("0");
        if shown_by != of_media {
            made.own_name = Some(shown_by.to_owned());
        }
        let markers = self.markers_of(node, (at, start), (first, length), true);
        // A key is at a time of the clip's own: the place of the source that is shown then.
        let place = |time: Seconds| {
            if still {
                time.minus(start)
            } else {
                path_at(&points, at.plus(time.minus(start))).minus(begins)
            }
        };
        let begun = if still {
            from.minus(at)
        } else {
            path_at(&points, from).minus(begins)
        };
        let link = (video && audio).then(|| self.fresh(1, 'l'));
        if video {
            let (transform, crop, composite) = self.picture_of(node, &place, begun, scale);
            let clip = Clip {
                id: self.fresh(0, 'c'),
                link: link.clone(),
                markers: markers.clone(),
                transform,
                crop,
                composite,
                ..made.clone()
            };
            self.put(Placed {
                class: Class::Video,
                lane: scope.lane,
                role: String::new(),
                at: first,
                clip,
            });
        }
        if audio {
            let clip = Clip {
                id: self.fresh(0, 'c'),
                link,
                markers: if video { vec![] } else { markers },
                level: Self::level_of(node, &place, begun, scale),
                ..made
            };
            self.put(Placed {
                class: Class::Audio,
                lane: scope.lane,
                role: String::new(),
                at: first,
                clip,
            });
        }
        self.others(node);
    }

    /// A clip with no file: a title, a caption, or the colour of a generator. It begins at
    /// the time `at` of the timeline and at `start` of its own, and lasts `lasts`.
    fn plain(
        &mut self,
        node: Xml<'a>,
        (at, start, lasts): (Seconds, Seconds, Seconds),
        scope: &Scope,
        class: Class,
        content: Content,
    ) {
        if class == Class::Video && !scope.video {
            return;
        }
        let rate = self.rate;
        let (from, to) = within((at, at.plus(lasts)), scope.window);
        let from = from.max(Seconds::ZERO);
        let first = from.frames(rate);
        let length = to.frames(rate) - first;
        if length <= 0 {
            return;
        }
        let said = match &content {
            Content::Title { text } | Content::Subtitle { text } => text
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or(""),
            _ => "",
        };
        let name = node
            .attribute("name")
            .filter(|name| !name.is_empty())
            .unwrap_or(said)
            .to_owned();
        let mut clip = Clip::new(self.fresh(0, 'c'), name, length, content);
        clip.enabled = scope.enabled && node.attribute("enabled") != Some("0");
        clip.markers = self.markers_of(node, (at, start), (first, length), true);
        if class == Class::Video {
            // A clip with no source counts its keys from its first frame.
            let place = |time: Seconds| time.minus(start);
            let begun = from.minus(at);
            let (transform, crop, composite) = self.picture_of(node, &place, begun, None);
            (clip.transform, clip.crop, clip.composite) = (transform, crop, composite);
        }
        self.put(Placed {
            class,
            lane: scope.lane,
            role: node.attribute("role").unwrap_or("").to_owned(),
            at: first,
            clip,
        });
        self.others(node);
    }

    /// What a title or a caption says: the texts of its `text-style`s, one after another.
    fn text_of(node: Xml<'_>) -> String {
        children(node, "text")
            .flat_map(|text| text.descendants())
            .filter(|style| is_named(*style, "text-style"))
            .filter_map(|style| style.text())
            .collect()
    }

    /// What is connected to `node`, which begins at the time `at` of the timeline and at
    /// `start` of its own: each so far after `at` as its `offset` is after `start`, on its
    /// lane from that of `node`.
    fn anchored(&mut self, node: Xml<'a>, (at, start): (Seconds, Seconds), scope: &Scope) {
        let connected: Vec<Xml<'a>> = node.children().filter(|child| is_story(*child)).collect();
        for child in connected {
            if self.too_much.is_some() {
                return;
            }
            let lies = at.plus(time_of(child, "offset").minus(start));
            // The sound that a picture holds, and the picture that a sound does, are of the
            // clip that holds them both, and play at its speed. Its points are copied for
            // those alone: `element` counts them.
            let of_one = matches!(name_of(child), "audio" | "video");
            let inner = Scope {
                enabled: scope.enabled && node.attribute("enabled") != Some("0"),
                lane: scope.lane.saturating_add(lane_of(child)),
                warp: scope.warp.as_ref().filter(|_| of_one).cloned(),
                ..*scope
            };
            self.element(child, lies, &inner);
        }
    }

    /// The markers and the settings of a clip that holds other clips, put on the clips that
    /// were read of what it holds, `own`, by their places among those that were read: a
    /// marker on the first that shows its frame, and left out where none does, as a marker
    /// of a clip that the clip does not show is; a chapter marker on the timeline; and each
    /// setting on every clip that has none of its own.
    fn settle(
        &mut self,
        node: Xml<'a>,
        (at, start): (Seconds, Seconds),
        own: &[usize],
        scope: &Scope,
    ) {
        let rate = self.rate;
        let (from, to) = within((at, at.plus(time_of(node, "duration"))), scope.window);
        let marks: Vec<Xml<'a>> = node
            .children()
            .filter(|child| is_named(*child, "marker") || is_named(*child, "chapter-marker"))
            .collect();
        // Each marker is looked for among all those clips.
        if !self.takes(0, marks.len().saturating_mul(own.len())) {
            return;
        }
        for marker in marks {
            if self.too_much.is_some() {
                return;
            }
            let frame = at.plus(time_of(marker, "start").minus(start)).frames(rate);
            if frame < from.frames(rate).max(0) || frame >= to.frames(rate) {
                continue;
            }
            let made = self.marker(marker, frame);
            if !is_named(marker, "marker") {
                if frame >= 0 {
                    self.markers.push(made);
                }
                continue;
            }
            let shows = own.iter().copied().find(|index| {
                let placed = &self.placed[*index];
                (placed.at..placed.at.saturating_add(placed.clip.length)).contains(&frame)
            });
            if let Some(index) = shows {
                let placed = &mut self.placed[index];
                placed.clip.markers.push(Marker {
                    at: frame - placed.at,
                    ..made
                });
            }
        }
        // Its settings are read as they are at its start, without their keys: what holds
        // clips has no one source for the keys to lie on.
        let still = |_: Seconds| Seconds::ZERO;
        let (mut transform, crop, composite) = self.picture_of(node, &still, Seconds::ZERO, None);
        if let Some(transform) = &mut transform {
            let settings = [
                &mut transform.x,
                &mut transform.y,
                &mut transform.scale,
                &mut transform.rotation,
                &mut transform.opacity,
            ];
            if settings.iter().any(|setting| !setting.keys.is_empty()) {
                self.note(
                    NoteKind::Transform,
                    "container transform keyframes are flattened at its start".into(),
                );
            }
            for setting in settings {
                setting.keys.clear();
            }
        }
        let mut level = Self::level_of(node, &still, Seconds::ZERO, None);
        if let Some(level) = &mut level {
            if !level.keys.is_empty() {
                self.note(
                    NoteKind::ClipSound,
                    "container volume keyframes are flattened at its start".into(),
                );
            }
            level.keys.clear();
        }
        for index in own {
            let placed = &mut self.placed[*index];
            let clip = &mut placed.clip;
            match placed.class {
                Class::Video => {
                    if clip.transform.is_none() {
                        clip.transform.clone_from(&transform);
                    }
                    if clip.crop.is_none() {
                        clip.crop.clone_from(&crop);
                    }
                    if clip.composite.is_none() {
                        clip.composite.clone_from(&composite);
                    }
                }
                Class::Audio => {
                    if clip.level.is_none() {
                        clip.level.clone_from(&level);
                    }
                }
                Class::Subtitle => {}
            }
        }
        self.others(node);
    }

    /// A clip that holds its picture and its sound, or other clips, in it: a `clip` or a
    /// `sync-clip`. What is in it is read where it lies in the time of the clip's own, as far
    /// as the clip shows it; what is connected to it is read as of any item.
    fn container(
        &mut self,
        node: Xml<'a>,
        (at, start, lasts): (Seconds, Seconds, Seconds),
        scope: &Scope,
    ) {
        let name = node.attribute("name").unwrap_or("");
        if scope.depth >= DEEPEST {
            let reason = format!("the clip {name} lies too deep in other clips: it is not read");
            self.note(NoteKind::Nested, reason);
            return;
        }
        let (video, audio) = Self::enabled(node, scope);
        let conform = self.conformed(node);
        let warp = time_map(node)
            .map(|(points, _)| points)
            .or_else(|| {
                conform.map(|_| vec![(start, start), (start.plus(lasts), start.plus(lasts))])
            })
            .map(|mut points| {
                if let Some(speed) = conform {
                    for (_, value) in &mut points {
                        *value = start.plus(value.minus(start).times(speed));
                    }
                }
                Warp { points, at, start }
            });
        if warp.is_some() && scope.warp.is_some() {
            let reason = format!(
                "the clip {name} has a speed within a clip that has one: its own speed alone is \
                 read"
            );
            self.note(NoteKind::Effect, reason);
        }
        let inside = Scope {
            enabled: scope.enabled && node.attribute("enabled") != Some("0"),
            lane: scope.lane,
            window: Some(within((at, at.plus(lasts)), scope.window)),
            video,
            audio,
            warp,
            depth: scope.depth + 1,
        };
        let synchronized = is_named(node, "sync-clip");
        if synchronized {
            let reason = format!("the synchronized clip {name} is laid flat");
            self.note(NoteKind::Nested, reason);
        }
        let held: Vec<Xml<'a>> = node.children().filter(|child| is_story(*child)).collect();
        // The clips that are read of what it holds, by their places among those read.
        let mut own = vec![];
        for child in held {
            if self.too_much.is_some() {
                return;
            }
            let lane = lane_of(child);
            let lies = at.plus(time_of(child, "offset").minus(start));
            // Its picture and its sound are of itself, whatever lane they are written on;
            // anything else on a lane of its own is connected to it.
            let of_itself =
                lane == 0 || synchronized || matches!(name_of(child), "audio" | "video");
            let of_child = if of_itself {
                Scope {
                    lane: scope.lane.saturating_add(lane),
                    ..inside.clone()
                }
            } else {
                Scope {
                    lane: scope.lane.saturating_add(lane),
                    warp: None,
                    enabled: inside.enabled,
                    ..*scope
                }
            };
            let before = self.placed.len();
            self.element(child, lies, &of_child);
            if of_itself {
                own.extend(before..self.placed.len());
            }
        }
        self.settle(node, (at, start), &own, scope);
        // The name of the clip is the name of what it holds of a file, which has none. It is
        // copied twice for each.
        if !self.takes(0, (2 * name.len()).saturating_mul(own.len())) {
            return;
        }
        for index in own {
            let clip = &mut self.placed[index].clip;
            let of_media = matches!(clip.content, Content::Media { .. });
            if of_media && !name.is_empty() && clip.own_name.is_none() && clip.name != name {
                name.clone_into(&mut clip.name);
                clip.own_name = Some(name.to_owned());
            }
        }
    }

    /// A compound clip: the storyline of the `media` that a `ref-clip` names, as far as the
    /// clip shows it.
    fn compound(
        &mut self,
        node: Xml<'a>,
        (at, start, lasts): (Seconds, Seconds, Seconds),
        scope: &Scope,
    ) {
        let name = node.attribute("name").unwrap_or("");
        let media = node
            .attribute("ref")
            .and_then(|id| self.resources.get(id).copied());
        // It is gone through again for each clip that is cut from it.
        if !self.takes(0, media.map_or(0, |media| media.range().len())) {
            return;
        }
        let spine = media
            .and_then(|media| child(media, "sequence"))
            .and_then(|sequence| child(sequence, "spine"));
        let Some(spine) = spine else {
            let reason = format!("the compound clip {name} names no storyline: it is not read");
            self.note(NoteKind::Nested, reason);
            return;
        };
        if scope.depth >= DEEPEST {
            let reason = format!("the compound clip {name} lies too deep: it is not read");
            self.note(NoteKind::Nested, reason);
            return;
        }
        let mut reason = format!("the compound clip {name} is laid flat");
        if time_map(node).is_some() || self.conformed(node).is_some() {
            reason.push_str(", and its speed is not read");
        }
        self.note(NoteKind::Nested, reason);
        let from = self.placed.len();
        let (video, audio) = Self::enabled(node, scope);
        let inside = Scope {
            enabled: scope.enabled && node.attribute("enabled") != Some("0"),
            lane: scope.lane,
            window: Some(within((at, at.plus(lasts)), scope.window)),
            video,
            audio,
            warp: None,
            depth: scope.depth + 1,
        };
        // Its storyline counts as the clip's own time does.
        let items: Vec<Xml<'a>> = spine.children().filter(|item| is_story(*item)).collect();
        self.others(spine);
        self.storyline(&items, at.minus(start), &inside);
        let own: Vec<usize> = (from..self.placed.len()).collect();
        self.anchored(node, (at, start), scope);
        self.settle(node, (at, start), &own, scope);
    }

    /// The multicam clip of the `media` `id`, read once ([`Reader::read_multicam`]): its place
    /// among those that were read, or none where it holds no angle that is read.
    fn multicam_of(&mut self, id: &'a str) -> Option<usize> {
        if let Some(made) = self.made.get(id) {
            return *made;
        }
        let made = self.read_multicam(id);
        self.made.insert(id, made);
        made
    }

    /// The `multicam` of the `media` `id` read as a multicam clip: each `mc-angle` an angle,
    /// whose storyline is read as the timeline is, at the rate of the multicam clip and from
    /// the timecode that it starts at, into the track of picture and the track of sound of the
    /// angle. What was read of the timeline is put aside meanwhile.
    #[allow(
        clippy::too_many_lines,
        reason = "the angles of a multicam clip, each read as a timeline is, and their tracks"
    )]
    fn read_multicam(&mut self, id: &'a str) -> Option<usize> {
        let media = self.resources.get(id).copied()?;
        let multicam = child(media, "multicam")?;
        let angles: Vec<Xml<'a>> = children(multicam, "mc-angle").collect();
        if angles.is_empty() {
            return None;
        }
        let name = media
            .attribute("name")
            .filter(|name| !name.is_empty())
            .unwrap_or("Multicam");
        let format = multicam
            .attribute("format")
            .and_then(|format| self.resources.get(format).copied());
        let said = |attribute: &str| format.and_then(|format| format.attribute(attribute));
        let rate = said("frameDuration")
            .and_then(Seconds::parse)
            .and_then(rate_of)
            .unwrap_or(self.rate);
        let size = |attribute: &str, otherwise: u32| {
            said(attribute)
                .and_then(|size| size.trim().parse::<u32>().ok())
                .filter(|size| *size > 0)
                .unwrap_or(otherwise)
        };
        let begins = time_of(multicam, "tcStart");
        // What was read of the timeline, put aside while the angles are read.
        let outer = std::mem::replace(&mut self.rate, rate);
        let placed = std::mem::take(&mut self.placed);
        let joins = std::mem::take(&mut self.joins);
        let markers = std::mem::take(&mut self.markers);
        let scope = Scope {
            enabled: true,
            lane: 0,
            window: None,
            video: true,
            audio: true,
            warp: None,
            depth: 1,
        };
        let mut tracks: Vec<Track> = vec![];
        let mut made: Vec<Angle> = vec![];
        let (mut pictures, mut sounds) = (0_usize, 0_usize);
        for (index, angle) in angles.iter().enumerate() {
            let named = angle
                .attribute("name")
                .filter(|named| !named.trim().is_empty())
                .map_or_else(|| format!("Angle {}", index + 1), str::to_owned);
            let items: Vec<Xml<'a>> = angle.children().filter(|item| is_story(*item)).collect();
            self.storyline(&items, begins.negated(), &scope);
            if self.too_much.is_some() {
                break;
            }
            let read = self.tracks();
            // A marker of an angle has no place in the project.
            self.joins.clear();
            self.markers.clear();
            let (mut video, mut audio) = (None, None);
            let mut more = false;
            for mut track in read {
                let (taken, count, letter) = match track.kind {
                    TrackKind::Video => (&mut video, &mut pictures, 'V'),
                    TrackKind::Audio => (&mut audio, &mut sounds, 'A'),
                    TrackKind::Subtitle => {
                        more = true;
                        continue;
                    }
                };
                if taken.is_some() {
                    more = true;
                    continue;
                }
                *count += 1;
                track.id = format!("{letter}{count}");
                track.name.clone_from(&track.id);
                *taken = Some(track.id.clone());
                tracks.push(track);
            }
            if more {
                let reason = format!(
                    "the angle {named} of the multicam clip {name} holds more than a track of \
                     picture and one of sound: the first of each is read"
                );
                self.note(NoteKind::Nested, reason);
            }
            if video.is_none() && audio.is_none() {
                let reason = format!(
                    "the angle {named} of the multicam clip {name} holds nothing that is read: \
                     it is left out"
                );
                self.note(NoteKind::Nested, reason);
                continue;
            }
            made.push(Angle {
                id: angle
                    .attribute("angleID")
                    .map_or_else(|| format!("#{}", index + 1), str::to_owned),
                name: named,
                video,
                audio,
            });
        }
        self.rate = outer;
        self.placed = placed;
        self.joins = joins;
        self.markers = markers;
        if made.is_empty() {
            return None;
        }
        let index = self.multicams.len();
        let id = format!("mc{}", index + 1);
        let timeline = Timeline {
            id: id.clone(),
            name: name.to_owned(),
            rate,
            width: size("width", 1920),
            height: size("height", 1080),
            sample_rate: 48000,
            start: begins.frames(rate),
            drop_frame: multicam.attribute("tcFormat") == Some("DF"),
            tracks,
            media: vec![],
            markers: vec![],
            notes: vec![],
            native: None,
            multicams: vec![],
        };
        let read = Multicam {
            id,
            name: name.to_owned(),
            angles: made,
            timeline,
        };
        self.multicams.push((read, begins));
        Some(index)
    }

    /// A multicam clip read as one, of the multicam clip `index` among those that were read
    /// ([`Content::Multicam`]): a clip of its picture and one of its sound, linked, as its
    /// `srcEnable` allows and as the angles that its `mc-source`s name have them, as far as
    /// what holds it shows it. It plays the time of the multicam clip along its `timeMap`.
    #[allow(
        clippy::too_many_lines,
        reason = "the angles, the time and what is set on a clip, one after another"
    )]
    fn multicam_clip(
        &mut self,
        node: Xml<'a>,
        (at, start, lasts): (Seconds, Seconds, Seconds),
        scope: &Scope,
        index: usize,
    ) {
        let rate = self.rate;
        let (from, to) = within((at, at.plus(lasts)), scope.window);
        let from = from.max(Seconds::ZERO);
        let first = from.frames(rate);
        let length = to.frames(rate) - first;
        let (multicam, begins) = &self.multicams[index];
        let (id, of_multicam, inner) = (
            multicam.id.clone(),
            multicam.name.clone(),
            multicam.timeline.rate,
        );
        let begins = *begins;
        // The angle that a source of the clip names for what is `wanted`, or the first.
        let pick = |wanted: &str| {
            let source = children(node, "mc-source").find(|source| {
                let enabled = source.attribute("srcEnable").unwrap_or("all");
                enabled == "all" || enabled == wanted
            });
            let named = source.and_then(|source| source.attribute("angleID"));
            multicam
                .angles
                .iter()
                .find(|angle| named == Some(angle.id.as_str()))
                .or_else(|| multicam.angles.first())
        };
        let seen = pick("video")
            .filter(|angle| angle.video.is_some())
            .map(|angle| angle.id.clone());
        let heard = pick("audio")
            .filter(|angle| angle.audio.is_some())
            .map(|angle| angle.id.clone());
        // What is said of the multicam clip is copied for the clip, as that of a file is.
        let angles = [&seen, &heard].map(|angle| angle.as_ref().map_or(0, String::len));
        if !self.takes(0, 4 * (of_multicam.len() + angles[0] + angles[1])) {
            return;
        }
        let (video, audio) = Self::enabled(node, scope);
        let (video, audio) = (video && seen.is_some(), audio && heard.is_some());
        if length <= 0 || (!video && !audio) {
            self.others(node);
            self.anchored(node, (at, start), scope);
            return;
        }
        let one = Seconds::new(1, 1);
        let mut points: Vec<(Seconds, Seconds)> = match time_map(node) {
            Some((map, eased)) => {
                if eased {
                    let reason = format!(
                        "the speed of the clip {of_multicam} eases from one point to the next: \
                         it is read as straight lines"
                    );
                    self.note(NoteKind::Effect, reason);
                }
                map.into_iter()
                    .map(|(time, value)| (at.plus(time.minus(start)), value))
                    .collect()
            }
            None => vec![(at, start), (at.plus(one), start.plus(one))],
        };
        if let Some(speed) = self.conformed(node) {
            for point in &mut points {
                point.1 = begins.plus(point.1.minus(begins).times(speed));
            }
        }
        let (timing, range) = timing_of(&points, (from, to), begins, rate, nested_scale(inner));
        let name = node
            .attribute("name")
            .filter(|name| !name.is_empty())
            .unwrap_or(of_multicam.as_str())
            .to_owned();
        let selected = |angle: &Option<String>, kind: &str| {
            children(node, "mc-source").find(|source| {
                let enabled = source.attribute("srcEnable").unwrap_or("all");
                angle.is_some()
                    && source.attribute("angleID") == angle.as_deref()
                    && (enabled == "all" || enabled == kind)
            })
        };
        let video_source = selected(&seen, "video");
        let audio_source = selected(&heard, "audio");
        for source in video_source
            .into_iter()
            .chain(audio_source.filter(|source| Some(*source) != video_source))
        {
            self.others(source);
        }
        let content = Content::Multicam {
            multicam: id,
            range,
            video: seen,
            audio: heard,
        };
        let mut made = Clip::new(String::new(), name.clone(), length, content);
        made.timing = timing;
        made.enabled = scope.enabled && node.attribute("enabled") != Some("0");
        if name != of_multicam {
            made.own_name = Some(name);
        }
        let markers = self.markers_of(node, (at, start), (first, length), true);
        // Its keys count its own frames, from its first.
        let place = |time: Seconds| time.minus(start);
        let begun = from.minus(at);
        let link = (video && audio).then(|| self.fresh(1, 'l'));
        if video {
            let (mut transform, mut crop, mut composite) =
                self.picture_of(node, &place, begun, None);
            if let Some(source) = video_source {
                let (moved, cut, blend) = self.picture_of(source, &place, begun, None);
                if (transform.is_some() && moved.is_some()) || (crop.is_some() && cut.is_some()) {
                    self.note(NoteKind::Transform, "multicam source adjustments overlap clip adjustments. Clip settings take precedence".into());
                }
                transform = transform.or(moved);
                crop = crop.or(cut);
                composite = composite.or(blend);
            }
            let clip = Clip {
                id: self.fresh(0, 'c'),
                link: link.clone(),
                markers: markers.clone(),
                transform,
                crop,
                composite,
                ..made.clone()
            };
            self.put(Placed {
                class: Class::Video,
                lane: scope.lane,
                role: String::new(),
                at: first,
                clip,
            });
        }
        if audio {
            let clip = Clip {
                id: self.fresh(0, 'c'),
                link,
                markers: if video { vec![] } else { markers },
                level: Self::level_of(node, &place, begun, None).or_else(|| {
                    audio_source.and_then(|source| Self::level_of(source, &place, begun, None))
                }),
                ..made
            };
            self.put(Placed {
                class: Class::Audio,
                lane: scope.lane,
                role: String::new(),
                at: first,
                clip,
            });
        }
        self.others(node);
        self.anchored(node, (at, start), scope);
    }

    /// A multicam clip: the angle that it shows, and the angle that it plays where that is
    /// another, as far as the clip shows them. One of the timeline itself, not within another
    /// clip, is a clip of its multicam clip ([`Reader::multicam_clip`]) where that holds an
    /// angle that is read; any other is laid flat.
    fn multicam(
        &mut self,
        node: Xml<'a>,
        (at, start, lasts): (Seconds, Seconds, Seconds),
        scope: &Scope,
    ) {
        let name = node.attribute("name").unwrap_or("");
        let media = node
            .attribute("ref")
            .and_then(|id| self.resources.get(id).copied());
        let multicam = media.and_then(|media| child(media, "multicam"));
        // What they hold is gone through again for each clip, though not what is within that.
        let held = [media, multicam].into_iter().flatten();
        let held = held.flat_map(|node| node.children()).count();
        if !self.takes(0, held * std::mem::size_of::<Xml<'a>>()) {
            return;
        }
        let angles: Vec<Xml<'a>> = multicam
            .map(|multicam| children(multicam, "mc-angle").collect())
            .unwrap_or_default();
        if angles.is_empty() || scope.depth >= DEEPEST {
            let reason = format!("the multicam clip {name} names no angles: it is not read");
            self.note(NoteKind::Nested, reason);
            return;
        }
        if scope.depth == 0 && scope.warp.is_none() {
            let made = node.attribute("ref").and_then(|id| self.multicam_of(id));
            if let Some(index) = made {
                self.multicam_clip(node, (at, start, lasts), scope, index);
                return;
            }
        }
        // The angle that a source of the clip names for what is `wanted`, or the first.
        let active = |wanted: &str| {
            let source = children(node, "mc-source").find(|source| {
                let enabled = source.attribute("srcEnable").unwrap_or("all");
                enabled == "all" || enabled == wanted
            });
            let named = source.and_then(|source| source.attribute("angleID"));
            angles
                .iter()
                .copied()
                .find(|angle| named.is_some() && angle.attribute("angleID") == named)
                .unwrap_or(angles[0])
        };
        let (seen, heard) = (active("video"), active("audio"));
        let reason = format!(
            "the multicam clip {name} is laid flat: its active angle, {}, is read",
            seen.attribute("name").unwrap_or("")
        );
        self.note(NoteKind::Nested, reason);
        let from = self.placed.len();
        let (video, audio) = Self::enabled(node, scope);
        let window = Some(within((at, at.plus(lasts)), scope.window));
        let read = |reader: &mut Self, angle: Xml<'a>, video: bool, audio: bool| {
            // It is gone through again for each clip that shows it.
            if !reader.takes(0, angle.range().len()) {
                return;
            }
            let inside = Scope {
                enabled: scope.enabled && node.attribute("enabled") != Some("0"),
                lane: scope.lane,
                window,
                video,
                audio,
                warp: None,
                depth: scope.depth + 1,
            };
            let items: Vec<Xml<'a>> = angle.children().filter(|item| is_story(*item)).collect();
            reader.storyline(&items, at.minus(start), &inside);
        };
        if seen == heard {
            read(self, seen, video, audio);
        } else {
            read(self, seen, video, false);
            read(self, heard, false, audio);
        }
        let own: Vec<usize> = (from..self.placed.len()).collect();
        self.anchored(node, (at, start), scope);
        self.settle(node, (at, start), &own, scope);
    }

    /// The items of a storyline, whose time 0 is the time `zero` of the timeline: each where
    /// its `offset` says, and each transition over the cut of the two clips about it.
    fn storyline(&mut self, items: &[Xml<'a>], zero: Seconds, scope: &Scope) {
        let rate = self.rate;
        // Where they lie is kept while each of them is read, with all that it holds.
        let kept = items.len() * std::mem::size_of::<(Xml<'a>, Seconds, Seconds)>();
        if !self.takes(0, kept) {
            return;
        }
        let lying: Vec<(Xml<'a>, Seconds, Seconds)> = items
            .iter()
            .map(|item| {
                (
                    *item,
                    zero.plus(time_of(*item, "offset")),
                    time_of(*item, "duration"),
                )
            })
            .collect();
        let is_join = |entry: &(Xml<'a>, Seconds, Seconds)| is_named(entry.0, "transition");
        // The item before a transition, and the place of the one after it: each is found once
        // for all the transitions between the two, however many there are.
        let (mut left, mut next) = (None, 0_usize);
        for (index, (item, at, lasts)) in lying.iter().enumerate() {
            if !is_named(*item, "transition") {
                self.element(*item, *at, scope);
                left = lying.get(index);
                continue;
            }
            self.load.clips += 1;
            if !self.takes(1, item.range().len()) {
                return;
            }
            next = next.max(index + 1);
            while lying.get(next).is_some_and(is_join) {
                next += 1;
            }
            let cut = match (left, lying.get(next)) {
                (Some(left), Some(right))
                    if !is_named(left.0, "gap") && !is_named(right.0, "gap") =>
                {
                    Some(right.1)
                }
                _ => None,
            };
            let shown = |cut: &Seconds| {
                scope
                    .window
                    .is_none_or(|(from, to)| *cut > from && *cut < to)
            };
            match cut.filter(shown) {
                Some(cut) => self.joins.push(Join {
                    lane: scope.lane,
                    cut: cut.frames(rate),
                    before: cut.minus(*at).frames(rate).max(0),
                    after: at.plus(*lasts).minus(cut).frames(rate).max(0),
                    name: item.attribute("name").unwrap_or("").to_owned(),
                    used: false,
                }),
                None if cut.is_none() => {
                    let reason = format!(
                        "the transition {} lies at the head or the tail of a clip, which is a \
                         fade: it is not read",
                        item.attribute("name").unwrap_or("")
                    );
                    self.note(NoteKind::Transition, reason);
                }
                None => {}
            }
        }
    }

    fn gap(
        &mut self,
        node: Xml<'a>,
        (at, start, lasts): (Seconds, Seconds, Seconds),
        scope: &Scope,
    ) {
        let (from, to) = within((at, at.plus(lasts)), scope.window);
        let first = from.frames(self.rate);
        self.markers_of(
            node,
            (at, start),
            (first, to.frames(self.rate) - first),
            false,
        );
        self.anchored(node, (at, start), scope);
        self.others(node);
    }

    /// An element of a storyline, or one connected to an item of one, which begins at the
    /// time `at` of the timeline.
    fn element(&mut self, node: Xml<'a>, at: Seconds, scope: &Scope) {
        // Its name is copied as that of a file is, and the points of a speed for each element
        // that plays at it.
        let name = node.attribute("name").map_or(0, str::len);
        let points = scope.warp.as_ref().map_or(0, |warp| warp.points.len());
        let copied = 3 * name + points * std::mem::size_of::<(Seconds, Seconds)>();
        self.load.deep += 1;
        if !self.takes(1, node.range().len() + copied) {
            self.load.deep -= 1;
            return;
        }
        let start = time_of(node, "start");
        let lasts = time_of(node, "duration");
        let lies = (at, start, lasts);
        match name_of(node) {
            "gap" => self.gap(node, lies, scope),
            "asset-clip" => {
                let (video, audio) = Self::enabled(node, scope);
                if audio
                    && (node.attribute("audioStart").is_some()
                        || node.attribute("audioDuration").is_some())
                {
                    let sound_in = node
                        .attribute("audioStart")
                        .map_or(start, |_| time_of(node, "audioStart"));
                    let sound_length = node
                        .attribute("audioDuration")
                        .map_or(lasts, |_| time_of(node, "audioDuration"));
                    let sound_at = at.plus(sound_in.minus(start));
                    let first = self.placed.len();
                    if video {
                        self.leaf(node, lies, scope, (true, false));
                    }
                    self.leaf(
                        node,
                        (sound_at, sound_in, sound_length),
                        scope,
                        (false, true),
                    );
                    if self.placed.len() == first + 2 {
                        let link = self.fresh(1, 'l');
                        self.placed[first].clip.link = Some(link.clone());
                        self.placed[first + 1].clip.link = Some(link);
                        self.placed[first + 1].clip.markers.clear();
                    }
                } else {
                    self.leaf(node, lies, scope, (video, audio));
                }
                self.anchored(node, (at, start), scope);
            }
            "video" => {
                self.leaf(node, lies, scope, (scope.video, false));
                self.anchored(node, (at, start), scope);
            }
            "audio" => {
                self.leaf(node, lies, scope, (false, scope.audio));
                self.anchored(node, (at, start), scope);
            }
            "title" => {
                if node
                    .children()
                    .any(|child| matches!(name_of(child), "param" | "text-style-def"))
                {
                    self.note(
                        NoteKind::TitleStyle,
                        "title parameters and style definitions are not imported".into(),
                    );
                }
                let content = Content::Title {
                    text: Self::text_of(node),
                };
                self.plain(node, lies, scope, Class::Video, content);
                self.anchored(node, (at, start), scope);
            }
            "caption" => {
                let content = Content::Subtitle {
                    text: Self::text_of(node),
                };
                self.plain(node, lies, scope, Class::Subtitle, content);
            }
            "clip" | "sync-clip" => self.container(node, lies, scope),
            "ref-clip" => self.compound(node, lies, scope),
            "mc-clip" => self.multicam(node, lies, scope),
            "audition" => {
                // Its first clip is its pick, which lies where the audition does.
                let name = node.attribute("name").unwrap_or("");
                let reason = format!("the audition {name} is laid flat: its pick is read");
                self.note(NoteKind::Nested, reason);
                let pick = node.children().find(|child| is_story(*child));
                if let Some(pick) = pick {
                    self.element(pick, at, scope);
                }
            }
            "spine" => {
                // A storyline that is connected: its items count from where it lies.
                let items: Vec<Xml<'a>> = node.children().filter(|i| is_story(*i)).collect();
                self.others(node);
                self.storyline(&items, at, scope);
            }
            // A transition lies in a storyline, which reads it with its two clips.
            "transition" => {}
            _ => self.passed_over(node),
        }
        self.load.deep -= 1;
    }

    /// The tracks of what was read: the picture of each lane from the lowest up, the sound
    /// of lane 0, of the lanes below it and of those above, and the captions of each role;
    /// clips of one lane that lie over one another on tracks of their own; and each
    /// transition between the two clips of its lane that meet at its cut.
    #[allow(
        clippy::too_many_lines,
        reason = "the tracks of the picture, of the sound and of the captions, one after another"
    )]
    fn tracks(&mut self) -> Vec<Track> {
        let order = |placed: &Placed| match placed.class {
            Class::Video => (0, 0, placed.lane),
            Class::Audio if placed.lane <= 0 => (1, 0, -placed.lane),
            Class::Audio => (1, 1, placed.lane),
            Class::Subtitle => (2, 0, 0),
        };
        let mut placed = std::mem::take(&mut self.placed);
        placed.sort_by(|a, b| (order(a), &a.role, a.at).cmp(&(order(b), &b.role, b.at)));
        // Those of one lane and one role, together.
        let mut lanes: Vec<Vec<Placed>> = vec![];
        for entry in placed {
            match lanes.last_mut() {
                Some(lane)
                    if lane.first().is_some_and(|first| {
                        order(first) == order(&entry) && first.role == entry.role
                    }) =>
                {
                    lane.push(entry);
                }
                _ => lanes.push(vec![entry]),
            }
        }
        let mut tracks = vec![];
        let mut counts = [0_usize; 3];
        for lane in lanes {
            // Each on the first row whose last clip has ended where it begins.
            let mut rows: Vec<Vec<Placed>> = vec![];
            for entry in lane {
                let free = rows.iter_mut().find(|row| {
                    row.last()
                        .is_none_or(|last| last.at.saturating_add(last.clip.length) <= entry.at)
                });
                match free {
                    Some(row) => row.push(entry),
                    None => rows.push(vec![entry]),
                }
            }
            for (number, row) in rows.into_iter().enumerate() {
                let Some(first) = row.first() else {
                    continue;
                };
                let (class, lane) = (first.class, first.lane);
                // The language of captions is what their role ends with: `iTT.en`.
                let mut language = first
                    .role
                    .rsplit_once('.')
                    .map_or("", |(_, language)| language)
                    .to_owned();
                let (letter, kind, count) = match class {
                    Class::Video => ('V', TrackKind::Video, &mut counts[0]),
                    Class::Audio => ('A', TrackKind::Audio, &mut counts[1]),
                    Class::Subtitle => ('S', TrackKind::Subtitle, &mut counts[2]),
                };
                *count += 1;
                let id = format!("{letter}{count}");
                let enabled = kind != TrackKind::Subtitle || *count == 1;
                if !enabled {
                    self.note(
                        NoteKind::Subtitle,
                        format!("subtitle track {id} imported disabled; only one may be visible"),
                    );
                }
                if kind == TrackKind::Subtitle && !language.is_empty() {
                    let mut parts = language.split('-');
                    let code = parts.next().unwrap_or_default();
                    if language.len() > 35
                        || !(2..=3).contains(&code.len())
                        || !code.bytes().all(|b| b.is_ascii_alphabetic())
                        || !parts.all(|p| {
                            (1..=8).contains(&p.len())
                                && p.bytes().all(|b| b.is_ascii_alphanumeric())
                        })
                    {
                        self.note(
                            NoteKind::Subtitle,
                            format!("invalid caption language {language:?} on {id} omitted"),
                        );
                        language.clear();
                    }
                }
                let mut items = vec![];
                let mut end = 0_i64;
                let mut row = row.into_iter().peekable();
                while let Some(entry) = row.next() {
                    if entry.at > end {
                        items.push(Item::Gap(Gap {
                            length: entry.at - end,
                        }));
                    }
                    end = entry.at.saturating_add(entry.clip.length);
                    items.push(Item::Clip(Box::new(entry.clip)));
                    let meets = row.peek().is_some_and(|next| next.at == end);
                    if number > 0 || !meets || class == Class::Subtitle {
                        continue;
                    }
                    let join = self
                        .joins
                        .iter_mut()
                        .find(|join| join.lane == lane && join.cut == end);
                    if let Some(join) = join {
                        join.used = true;
                        let named = join.name.to_lowercase();
                        let kind = if class == Class::Audio {
                            TransitionKind::Crossfade
                        } else if named.contains("white") {
                            TransitionKind::DipToWhite
                        } else if named.contains("black") || named.contains("fade to color") {
                            TransitionKind::DipToBlack
                        } else {
                            TransitionKind::Dissolve
                        };
                        self.named[2] += 1;
                        items.push(Item::Transition(Transition {
                            id: format!("x{}", self.named[2]),
                            kind,
                            before: join.before,
                            after: join.after,
                            native: None,
                        }));
                    }
                }
                tracks.push(Track {
                    id: id.clone(),
                    kind,
                    name: id,
                    enabled,
                    locked: false,
                    language,
                    items,
                    native: None,
                });
            }
        }
        let unused: Vec<String> = self
            .joins
            .iter()
            .filter(|join| !join.used)
            .map(|join| join.name.clone())
            .collect();
        for name in unused {
            let reason = format!(
                "the transition {name} is between no two clips that were read: it is left out"
            );
            self.note(NoteKind::Transition, reason);
        }
        tracks
    }
}

/// The timeline of a file, read by its elements alone, of which there may be `most`.
#[allow(
    clippy::too_many_lines,
    reason = "the parts of a file, one after another"
)]
fn standard(root: Xml<'_>, most: Load) -> Result<Timeline, FcpxmlError> {
    let mut resources = BTreeMap::new();
    let mut compounds = vec![];
    for list in children(root, "resources") {
        for resource in list.children() {
            if !resource.is_element() {
                continue;
            }
            if let Some(id) = resource.attribute("id") {
                resources.insert(id, resource);
            }
            if is_named(resource, "media") && child(resource, "sequence").is_some() {
                compounds.push(resource);
            }
        }
    }
    let mut notes = vec![];
    let mut note = |kind: NoteKind, reason: String| {
        notes.push(Note {
            kind,
            place: Place::Timeline,
            reason,
        });
    };
    let version = root.attribute("version").unwrap_or("");
    let known = version
        .strip_prefix("1.")
        .and_then(|minor| minor.parse::<u32>().ok())
        .is_some_and(|minor| (8..=15).contains(&minor));
    if !known {
        note(
            NoteKind::Unknown,
            format!(
                "the file says that it is FCPXML {version}, which is none of 1.8 to 1.15: it is \
                 read as far as it is understood"
            ),
        );
    }
    let projects: Vec<Xml<'_>> = root
        .descendants()
        .filter(|node| is_named(*node, "project"))
        .collect();
    let (holder, name) = match (projects.first(), compounds.first()) {
        (Some(project), _) => {
            if projects.len() > 1 {
                note(
                    NoteKind::Collection,
                    format!(
                        "the file has {} projects: the first, {}, is read",
                        projects.len(),
                        project.attribute("name").unwrap_or("")
                    ),
                );
            }
            (*project, project.attribute("name"))
        }
        (None, Some(compound)) => {
            note(
                NoteKind::Collection,
                format!(
                    "the file has no project: its first compound clip, {}, is read as the \
                     timeline",
                    compound.attribute("name").unwrap_or("")
                ),
            );
            (*compound, compound.attribute("name"))
        }
        (None, None) => return Err(FcpxmlError::NoSequence),
    };
    let sequence = child(holder, "sequence").ok_or(FcpxmlError::NoSequence)?;
    let spine = child(sequence, "spine").ok_or(FcpxmlError::NoSequence)?;
    let format = sequence
        .attribute("format")
        .and_then(|id| resources.get(id).copied());
    let said = |name: &str| format.and_then(|format| format.attribute(name));
    let rate = said("frameDuration")
        .and_then(Seconds::parse)
        .and_then(rate_of);
    if rate.is_none() {
        note(
            NoteKind::Rate,
            "the timeline says no rate of frames: it is read at 24 frames a second".to_owned(),
        );
    }
    let rate = rate.unwrap_or(Rate { num: 24, den: 1 });
    let size = |name: &str, otherwise: u32| {
        said(name)
            .and_then(|size| size.trim().parse::<u32>().ok())
            .filter(|size| *size > 0)
            .unwrap_or(otherwise)
    };
    let (width, height) = (size("width", 1920), size("height", 1080));
    // `48k`, `44.1k`: thousands of samples a second.
    let heard = sequence
        .attribute("audioRate")
        .and_then(|rate| real(rate.trim_end_matches('k')))
        .map_or(48000.0, |thousands| (thousands * 1000.0).round());
    let sample_rate = SOUND_RATES
        .iter()
        .copied()
        .find(|rate| (f64::from(*rate) - heard).abs() < 0.5);
    if sample_rate.is_none() {
        note(
            NoteKind::Limit,
            format!(
                "the sound of the timeline is of {heard} samples a second, which the project \
                 has not: it is read as of 48000"
            ),
        );
    }
    let mut reader = Reader {
        resources,
        rate,
        wide: f64::from(width) / f64::from(height),
        media: vec![],
        begins: vec![],
        assets: BTreeMap::new(),
        placed: vec![],
        joins: vec![],
        markers: vec![],
        notes,
        unknown: BTreeSet::new(),
        named: [0; 3],
        multicams: vec![],
        made: BTreeMap::new(),
        most,
        load: Load::default(),
        too_much: None,
    };
    // The primary storyline counts from the time of its first item, whatever the timecode
    // that the timeline starts at.
    let items: Vec<Xml<'_>> = spine.children().filter(|item| is_story(*item)).collect();
    let first = items
        .iter()
        .map(|item| time_of(*item, "offset"))
        .min()
        .unwrap_or(Seconds::ZERO);
    let scope = Scope {
        enabled: true,
        lane: 0,
        window: None,
        video: true,
        audio: true,
        warp: None,
        depth: 0,
    };
    reader.others(spine);
    reader.storyline(&items, first.negated(), &scope);
    // Before the tracks are made, which takes time by the square of the clips, and after
    // them, whose notes are counted too.
    reader.held()?;
    let tracks = reader.tracks();
    // The media of each multicam clip are looked for among them all.
    reader.takes(0, reader.multicams.len().saturating_mul(reader.media.len()));
    reader.held()?;
    let mut markers = std::mem::take(&mut reader.markers);
    markers.sort_by_key(|marker| marker.at);
    // The multicam clips that a clip is cut from, each with the media of its own clips.
    let cut_from: BTreeSet<&str> = tracks
        .iter()
        .flat_map(|track| &track.items)
        .filter_map(|item| match item {
            Item::Clip(clip) => match &clip.content {
                Content::Multicam { multicam, .. } => Some(multicam.as_str()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let mut multicams = vec![];
    for (mut multicam, _) in std::mem::take(&mut reader.multicams) {
        if !cut_from.contains(multicam.id.as_str()) {
            continue;
        }
        let theirs = media_ids(&multicam.timeline.tracks);
        multicam.timeline.media = reader
            .media
            .iter()
            .filter(|media| theirs.contains(&media.id))
            .cloned()
            .collect();
        multicam.timeline.sample_rate = sample_rate.unwrap_or(48000);
        multicams.push(multicam);
    }
    // The media that a clip is cut from: a file whose clips all lie beyond what is shown of
    // what holds them is not of the timeline.
    let used: BTreeSet<&str> = tracks
        .iter()
        .flat_map(|track| &track.items)
        .filter_map(|item| match item {
            Item::Clip(clip) => match &clip.content {
                Content::Media { media, .. } => Some(media.as_str()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let mut media = std::mem::take(&mut reader.media);
    media.retain(|media| used.contains(media.id.as_str()));
    Ok(Timeline {
        id: "t1".to_owned(),
        name: name
            .filter(|name| !name.is_empty())
            .unwrap_or("Timeline")
            .to_owned(),
        rate,
        width,
        height,
        sample_rate: sample_rate.unwrap_or(48000),
        start: time_of(sequence, "tcStart").frames(rate),
        drop_frame: sequence.attribute("tcFormat") == Some("DF"),
        media,
        tracks,
        markers,
        notes: reader.notes,
        native: None,
        multicams,
    })
}

/// The timeline that `text` writes: the text of an `.fcpxml` file, or of the `Info.fcpxml`
/// of an `.fcpxmld` (see the module).
///
/// # Errors
/// The text is not XML, the XML is not FCPXML, it has no storyline to read, or it is not safe
/// to parse the text or to read what its clips hold.
pub fn import(text: &str) -> Result<Timeline, FcpxmlError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let document = xml::parsed(text, FcpxmlError::TooMuch, FcpxmlError::Xml)?;
    let root = document.root_element();
    if name_of(root) != "fcpxml" {
        return Err(FcpxmlError::NotFcpxml(name_of(root).to_owned()));
    }
    // What the studio kept of the timeline, where it wrote the file; or an older version of it,
    // under the program's former name.
    let kept = root
        .children()
        .filter_map(|node| if node.is_comment() { node.text() } else { None })
        .find_map(|said| {
            said.strip_prefix(OWN)
                .map(|kept| (kept, false))
                .or_else(|| said.strip_prefix(FORMER_OWN).map(|kept| (kept, true)))
        });
    let mut changed = false;
    if let Some((kept, former)) = kept {
        if let Ok(timeline) = otio::import(kept) {
            // The same file but for how its lines end.
            let plain = |text: &str| text.replace('\r', "");
            let mut written = super::export(&timeline).text;
            if former {
                written = as_written_before(&written);
            }
            if plain(&written) == plain(text) {
                return Ok(timeline);
            }
        }
        changed = true;
    }
    let mut timeline = standard(root, MOST)?;
    if changed {
        timeline.notes.push(Note {
            kind: NoteKind::Unknown,
            place: Place::Timeline,
            reason: "the file was changed after the studio wrote it: it is read by its \
                     elements alone, without what the studio kept of the timeline beside them"
                .to_owned(),
        });
    }
    Ok(timeline)
}

#[cfg(test)]
mod tests {
    use clavilux_model::Time;

    use super::*;
    use crate::fcpxml::export;
    use crate::fcpxml::tests::cut;
    use crate::otio::tests::demo;

    /// The items of a track in short: `gap 10`, `clip 40`, `transition 5+5`.
    fn row(track: &Track) -> Vec<String> {
        track
            .items
            .iter()
            .map(|item| match item {
                Item::Gap(gap) => format!("gap {}", gap.length),
                Item::Clip(clip) => format!("clip {}", clip.length),
                Item::Transition(t) => format!("transition {}+{}", t.before, t.after),
            })
            .collect()
    }

    fn clips(track: &Track) -> Vec<&Clip> {
        track
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Clip(clip) => Some(&**clip),
                _ => None,
            })
            .collect()
    }

    /// What a clip shows of its media: where it begins and how long it lasts, in ticks, and
    /// the ticks to a second.
    fn shown(clip: &Clip) -> (i64, i64, u32) {
        match &clip.content {
            Content::Media { range, .. } => {
                assert_eq!(range.start.scale, range.duration.scale);
                (range.start.ticks, range.duration.ticks, range.start.scale)
            }
            other => panic!("{} is not cut from media: {other:?}", clip.name),
        }
    }

    fn kinds(timeline: &Timeline) -> Vec<&'static str> {
        timeline.notes.iter().map(|note| note.kind.name()).collect()
    }

    fn ids(timeline: &Timeline) -> Vec<&str> {
        timeline
            .tracks
            .iter()
            .map(|track| track.id.as_str())
            .collect()
    }

    /// The markers in short: the frame, the length, the colour and the name of each.
    fn marked(markers: &[Marker]) -> Vec<(i64, i64, &str, &str)> {
        markers
            .iter()
            .map(|m| (m.at, m.length, m.color.as_str(), m.name.as_str()))
            .collect()
    }

    #[test]
    fn a_file_of_the_studio_is_read_back_as_the_timeline_that_it_was_written_from() {
        for mut timeline in [demo(), cut()] {
            // All but the notes of what the project has beyond the timeline, which are not
            // of the file.
            timeline.notes.clear();
            let text = export(&timeline).text;
            assert_eq!(import(&text).unwrap(), timeline);
            // However its lines end, and with a byte order mark before it.
            let other = format!("\u{feff}{}", text.replace('\n', "\r\n"));
            assert_eq!(import(&other).unwrap(), timeline);
        }
    }

    #[test]
    fn a_file_that_an_older_version_wrote_under_its_former_name_is_read_back_as_its_timeline() {
        for mut timeline in [demo(), cut()] {
            timeline.notes.clear();
            // As Columbina wrote it: its comment, and the key of what only it reads, by its name.
            let text = export(&timeline)
                .text
                .replace("<!-- clavilux-studio 1 ", "<!-- columbina-studio 1 ")
                .replace("\"clavilux\":", "\"columbina\":");
            assert!(!text.contains("clavilux"));
            assert_eq!(import(&text).unwrap(), timeline);
            // Changed, it is read by its elements, as a file of this version is.
            let changed = text.replace("name=\"Gap\"", "name=\"Room\"");
            if changed != text {
                let read = import(&changed).unwrap();
                assert_eq!(read.notes.last().unwrap().kind, NoteKind::Unknown);
                assert!(read.notes.last().unwrap().reason.contains("was changed"));
            }
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn a_file_that_was_changed_is_read_by_its_elements_alone() {
        // The file of the cut, with its gaps named otherwise: no longer what the studio wrote.
        let text = export(&cut()).text.replace("name=\"Gap\"", "name=\"Room\"");
        let timeline = import(&text).unwrap();
        assert_eq!(kinds(&timeline), ["title_style", "unknown"]);
        assert!(timeline.notes[1].reason.contains("was changed"));
        assert_eq!(
            (timeline.id.as_str(), timeline.name.as_str()),
            ("t1", "Timeline 1")
        );
        assert_eq!(timeline.rate, Rate { num: 25, den: 1 });
        assert_eq!(
            (timeline.width, timeline.height, timeline.sample_rate),
            (1920, 1080, 48000)
        );
        assert_eq!((timeline.start, timeline.drop_frame), (90000, false));
        assert_eq!(timeline.native, None);
        // The primary storyline is the first track of picture, the storyline below it the
        // track of sound, and the captions the track of subtitles.
        assert_eq!(ids(&timeline), ["V1", "A1", "S1"]);
        let [video, audio, subtitles] = timeline.tracks.as_slice() else {
            panic!("three tracks");
        };
        assert_eq!(
            row(video),
            [
                "gap 10",
                "clip 40",
                "transition 5+5",
                "clip 25",
                "gap 5",
                "clip 20",
                "clip 50",
                "clip 30",
                "clip 40",
            ]
        );
        assert_eq!(row(audio), ["clip 60", "transition 0+10", "clip 40"]);
        assert_eq!(row(subtitles), ["gap 12", "clip 30", "clip 20"]);
        assert_eq!(subtitles.language, "en");
        let transitions: Vec<_> = [video, audio]
            .iter()
            .flat_map(|track| &track.items)
            .filter_map(|item| match item {
                Item::Transition(transition) => Some(transition.kind),
                _ => None,
            })
            .collect();
        assert_eq!(
            transitions,
            [TransitionKind::Dissolve, TransitionKind::Crossfade]
        );
        // What each clip shows of the media, in the ticks that the media is counted in, and
        // how it plays it.
        let of_picture = clips(video);
        assert_eq!(shown(of_picture[0]), (0, 24576, 15360));
        assert_eq!(of_picture[0].timing, Timing::AS_SOURCE);
        assert_eq!(
            (of_picture[0].name.as_str(), &of_picture[0].own_name),
            ("talk.mp4", &None)
        );
        assert_eq!(shown(of_picture[1]), (30720, 30720, 15360));
        assert_eq!(
            of_picture[1].timing,
            Timing::Constant(SignedSpeed { num: 2, den: 1 })
        );
        assert_eq!(
            of_picture[2].content,
            Content::Title {
                text: "\nThe Talk\nA film".into()
            }
        );
        assert_eq!(of_picture[2].name, "The Talk");
        // Backward, from the earliest place that it shows.
        assert_eq!(shown(of_picture[3]), (61440, 30720, 15360));
        assert_eq!(
            of_picture[3].timing,
            Timing::Constant(SignedSpeed { num: -1, den: 1 })
        );
        assert_eq!(shown(of_picture[4]), (92160, 0, 15360));
        assert_eq!(of_picture[4].timing, Timing::Freeze);
        assert_eq!(shown(of_picture[5]), (0, 49152, 15360));
        let points = vec![
            SpeedPoint {
                frame: 0,
                speed: SignedSpeed { num: 1, den: 1 },
            },
            SpeedPoint {
                frame: 20,
                speed: SignedSpeed { num: 3, den: 1 },
            },
        ];
        assert_eq!(of_picture[5].timing, Timing::Variable(points));
        let of_sound = clips(audio);
        assert_eq!(shown(of_sound[0]), (0, 36864, 15360));
        assert_eq!(shown(of_sound[1]), (61440, 24576, 15360));
        // A clip of picture and a clip of sound were written apart: neither is linked.
        assert_eq!((&of_picture[0].link, &of_sound[0].link), (&None, &None));
        let said: Vec<_> = clips(subtitles)
            .iter()
            .map(|cue| (cue.name.as_str(), cue.content.clone()))
            .collect();
        assert_eq!(
            said,
            [
                (
                    "Good evening.",
                    Content::Subtitle {
                        text: "Good evening.".into()
                    }
                ),
                (
                    "Thank you",
                    Content::Subtitle {
                        text: "Thank you\nfor coming.".into()
                    }
                ),
            ]
        );
        // The media is what its asset says.
        let [media] = timeline.media.as_slice() else {
            panic!("one media");
        };
        assert_eq!(
            (media.id.as_str(), media.name.as_str(), media.path.as_str()),
            ("m1", "talk.mp4", "C:/media/talk.mp4")
        );
        assert_eq!(
            media.duration,
            Some(Time {
                ticks: 153_600,
                scale: 15360
            })
        );
        assert_eq!(
            media.video,
            Some(Picture {
                width: 1920,
                height: 1080,
                rate: Rate { num: 25, den: 1 },
                still: false
            })
        );
        assert_eq!(
            media.audio,
            Some(Sound {
                rate: 48000,
                channels: 2
            })
        );
        assert_eq!(
            (media.start, &media.reel, media.offline),
            (None, &None, false)
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn markers_and_what_is_set_on_a_clip_are_read_at_the_places_of_its_source() {
        let mut timeline = cut();
        let marker = |at: i64, length: i64, name: &str, note: &str| Marker {
            at,
            length,
            color: "BLUE".into(),
            name: name.into(),
            note: note.into(),
        };
        timeline.markers = vec![
            marker(12, 0, "Start", "of the talk"),
            marker(230, 0, "After", ""),
        ];
        let at = |ticks: i64| Time { ticks, scale: 25 };
        let key = |frame: i64, value: f64| KeyPoint {
            at: at(frame),
            value,
        };
        for track in &mut timeline.tracks {
            for item in &mut track.items {
                let Item::Clip(clip) = item else {
                    continue;
                };
                match clip.id.as_str() {
                    "c1" => {
                        clip.markers = vec![marker(5, 10, "Look", "")];
                        clip.transform = Some(Transform {
                            x: Keyed::fixed(0.0),
                            y: Keyed::fixed(-0.5),
                            scale: Keyed::fixed(1.5),
                            rotation: Keyed::fixed(30.0),
                            opacity: Keyed {
                                value: 1.0,
                                keys: vec![key(10, 1.0), key(30, 0.5)],
                            },
                        });
                        clip.crop = Some(Crop {
                            left: Keyed::fixed(0.25),
                            right: Keyed::fixed(0.0),
                            top: Keyed::fixed(0.0),
                            bottom: Keyed::fixed(0.5),
                            softness: Keyed::fixed(0.0),
                        });
                        clip.composite = Some("screen".into());
                        clip.enabled = false;
                    }
                    "c2" => {
                        clip.transform = Some(Transform {
                            x: Keyed::fixed(0.0),
                            y: Keyed::fixed(0.0),
                            scale: Keyed {
                                value: 1.0,
                                keys: vec![key(50, 1.0), key(75, 2.0)],
                            },
                            rotation: Keyed::fixed(0.0),
                            opacity: Keyed::fixed(1.0),
                        });
                    }
                    "c7" => clip.level = Some(Keyed::fixed(-6.0)),
                    _ => {}
                }
            }
        }
        // Read by its elements: the comment is taken out of the file.
        let text = export(&timeline).text;
        let (before, after) = (
            text.find("<!--").unwrap(),
            text.find("-->").unwrap() + "-->".len(),
        );
        let read = import(&format!("{}{}", &text[..before], &text[after..])).unwrap();
        assert_eq!(kinds(&read), ["title_style"]);
        assert!(read.notes[0].reason.contains("style definitions"));
        // The chapter markers are the markers of the timeline, which have no colour there.
        assert_eq!(
            marked(&read.markers),
            [(12, 0, "", "Start"), (230, 0, "", "After")]
        );
        assert_eq!(read.markers[0].note, "of the talk");
        // The last gap of the storyline is not a clip: the track ends with its last clip.
        let of_picture = clips(&read.tracks[0]);
        assert_eq!(read.tracks[0].length(), 220);
        let first = of_picture[0];
        assert!(!first.enabled);
        assert_eq!(marked(&first.markers), [(5, 10, "", "Look")]);
        // The keys are at the places of the media, in its ticks: 0.4 and 1.2 seconds.
        let in_ticks = |ticks: i64, value: f64| KeyPoint {
            at: Time {
                ticks,
                scale: 15360,
            },
            value,
        };
        assert_eq!(
            first.transform,
            Some(Transform {
                x: Keyed::fixed(0.0),
                y: Keyed::fixed(-0.5),
                scale: Keyed::fixed(1.5),
                rotation: Keyed::fixed(30.0),
                opacity: Keyed {
                    value: 1.0,
                    keys: vec![in_ticks(6144, 1.0), in_ticks(18432, 0.5)],
                },
            })
        );
        assert_eq!(
            first.crop,
            Some(Crop {
                left: Keyed::fixed(0.25),
                right: Keyed::fixed(0.0),
                top: Keyed::fixed(0.0),
                bottom: Keyed::fixed(0.5),
                softness: Keyed::fixed(0.0),
            })
        );
        assert_eq!(first.composite.as_deref(), Some("screen"));
        // At twice its speed, the keys at one second and at one and a half of the clip are
        // at two seconds and at three of the media.
        let fast = of_picture[1];
        let scale = &fast.transform.as_ref().unwrap().scale;
        assert_eq!(
            scale,
            &Keyed {
                value: 1.0,
                keys: vec![in_ticks(30720, 1.0), in_ticks(46080, 2.0)],
            }
        );
        assert_eq!((&fast.crop, &fast.composite), (&None, &None));
        let of_sound = clips(&read.tracks[1]);
        assert_eq!(of_sound[0].level, Some(Keyed::fixed(-6.0)));
        assert_eq!(of_sound[1].level, None);
    }

    /// A file as Final Cut writes one, of 25 frames a second from `01:00:00:00`: a clip of
    /// picture and sound with a title connected to it, a dissolve, a clip at half its speed
    /// that holds its picture, a gap with a clip of sound below it, a compound clip, a
    /// multicam clip, an audition, and an element that is no FCPXML.
    const FOREIGN: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE fcpxml>
<fcpxml version="1.9">
    <resources>
        <format id="r1" name="FFVideoFormat1080p25" frameDuration="100/2500s" width="1920" height="1080"/>
        <asset id="r2" name="A001" start="3600s" duration="60s" hasVideo="1" format="r1" hasAudio="1" audioChannels="2" audioRate="48000">
            <media-rep kind="proxy-media" src="file:///Volumes/Card/proxy/A001.mov"/>
            <media-rep kind="original-media" src="file:///Volumes/Card/A001.mov"/>
            <metadata>
                <md key="com.apple.proapps.studio.reel" value="A001"/>
            </metadata>
        </asset>
        <format id="r3" frameDuration="1/25s" width="1280" height="720"/>
        <asset id="r4" name="B" src="file:///b.mov" start="0s" duration="2500/250s" hasVideo="1" format="r3"/>
        <effect id="r5" name="Basic Title" uid=".../Titles.localized/Bumper:Opener.localized/Basic Title.localized/Basic Title.moti"/>
        <media id="r6" name="Inner">
            <sequence format="r1" duration="4s" tcStart="0s" tcFormat="NDF">
                <spine>
                    <asset-clip ref="r4" offset="0s" name="one" start="0s" duration="2s"/>
                    <asset-clip ref="r4" offset="2s" name="two" start="4s" duration="2s"/>
                </spine>
            </sequence>
        </media>
        <media id="r7" name="Cams">
            <multicam format="r1" tcStart="0s" tcFormat="NDF">
                <mc-angle name="Wide" angleID="w">
                    <asset-clip ref="r4" offset="0s" name="wide" start="0s" duration="5s"/>
                </mc-angle>
                <mc-angle name="Close" angleID="c">
                    <asset-clip ref="r2" offset="0s" name="close" start="3600s" duration="5s"/>
                </mc-angle>
            </multicam>
        </media>
    </resources>
    <library>
        <event name="Event">
            <project name="Foreign">
                <sequence format="r1" duration="13s" tcStart="3600s" tcFormat="NDF" audioLayout="stereo" audioRate="48k">
                    <spine>
                        <asset-clip ref="r2" offset="3600s" name="Interview" start="3610s" duration="4s" audioRole="dialogue">
                            <adjust-volume amount="-3dB"/>
                            <title ref="r5" lane="1" offset="3611s" name="Lower third" start="3600s" duration="2s">
                                <text>
                                    <text-style ref="ts1">Jane Doe</text-style>
                                </text>
                                <text-style-def id="ts1">
                                    <text-style font="Helvetica" fontSize="60"/>
                                </text-style-def>
                            </title>
                            <marker start="3611s" duration="1/25s" value="Good" note="take 2"/>
                            <chapter-marker start="3612s" duration="1/25s" value="Part 1"/>
                        </asset-clip>
                        <transition name="Cross Dissolve" offset="3603s" duration="2s"/>
                        <clip name="B roll" offset="3604s" start="2s" duration="3s">
                            <timeMap>
                                <timept time="0s" value="0s" interp="linear"/>
                                <timept time="20s" value="10s" interp="linear"/>
                            </timeMap>
                            <video ref="r4" offset="0s" duration="10s">
                                <audio lane="-1" ref="r4" offset="0s" duration="10s"/>
                            </video>
                        </clip>
                        <gap name="Gap" offset="3607s" start="3600s" duration="2s">
                            <asset-clip ref="r2" lane="-1" offset="3600s" srcEnable="audio" name="Wild" start="3620s" duration="2s"/>
                            <marker start="3601s" duration="1/25s" value="Check" completed="0"/>
                        </gap>
                        <ref-clip ref="r6" offset="3609s" name="Inner" start="1s" duration="2s"/>
                        <mc-clip ref="r7" offset="3611s" name="Cams" start="0s" duration="1s">
                            <mc-source angleID="c" srcEnable="all"/>
                        </mc-clip>
                        <audition offset="3612s">
                            <asset-clip ref="r4" offset="3612s" name="pick" start="5s" duration="1s"/>
                            <asset-clip ref="r4" offset="3612s" name="other" start="0s" duration="1s"/>
                        </audition>
                        <mystery offset="3613s" duration="1s"/>
                    </spine>
                </sequence>
            </project>
        </event>
    </library>
</fcpxml>
"#;

    #[test]
    fn a_local_file_url_is_decoded_once_even_when_the_name_looks_escaped() {
        let xml = FOREIGN.replace("file:///b.mov", "file:///a%20b%2520c.mov");
        let timeline = import(&xml).unwrap();
        assert_eq!(timeline.media[1].path, "/a b%20c.mov");
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn a_file_of_final_cut_is_read_by_its_storylines_and_its_lanes() {
        let timeline = import(FOREIGN).unwrap();
        assert_eq!(timeline.name, "Foreign");
        assert_eq!(timeline.rate, Rate { num: 25, den: 1 });
        assert_eq!((timeline.start, timeline.drop_frame), (90000, false));
        // What was passed over and what was laid flat is told: the element that is no
        // FCPXML, the compound clip and the audition.
        assert_eq!(
            kinds(&timeline),
            ["unknown", "title_style", "nested", "nested"]
        );
        assert!(timeline.notes[0].reason.contains("<mystery>"));
        assert!(timeline.notes[1].reason.contains("title parameters"));
        assert!(timeline.notes[3].reason.contains("the audition"));
        // The picture of the primary storyline and of the lane above it, and the sound of
        // the primary storyline and of the lane below it.
        assert_eq!(ids(&timeline), ["V1", "V2", "A1", "A2"]);
        let [primary, above, sound, below] = timeline.tracks.as_slice() else {
            panic!("four tracks");
        };
        assert_eq!(
            row(primary),
            [
                "clip 100",
                "transition 25+25",
                "clip 75",
                "gap 50",
                "clip 25",
                "clip 25",
                "clip 25",
                "clip 25",
            ]
        );
        assert_eq!(row(above), ["gap 25", "clip 50"]);
        assert_eq!(row(sound), ["clip 100", "gap 175", "clip 25"]);
        assert_eq!(row(below), ["gap 175", "clip 50"]);
        // The media: the file of the card, whose timecode begins at 01:00:00:00, by its
        // original and not its proxy, and the file that an older version names in `src`.
        let media: Vec<_> = timeline
            .media
            .iter()
            .map(|m| (m.id.as_str(), m.name.as_str(), m.path.as_str(), m.start))
            .collect();
        assert_eq!(
            media,
            [
                ("m1", "A001", "/Volumes/Card/A001.mov", Some(90000)),
                ("m2", "B", "/b.mov", None),
            ]
        );
        assert_eq!(timeline.media[0].reel.as_deref(), Some("A001"));
        assert_eq!(
            timeline.media[1].video,
            Some(Picture {
                width: 1280,
                height: 720,
                rate: Rate { num: 25, den: 1 },
                still: false
            })
        );
        assert_eq!(timeline.media[1].audio, None);
        // The clip of picture and sound: ten seconds into its file, counted from where its
        // timecode begins; its picture and its sound are linked, its marker is on its
        // picture and its level on its sound.
        let of_primary = clips(primary);
        let of_sound = clips(sound);
        let interview = of_primary[0];
        assert_eq!(shown(interview), (10, 4, 1));
        assert_eq!(interview.timing, Timing::AS_SOURCE);
        assert_eq!(interview.own_name.as_deref(), Some("Interview"));
        assert_eq!(marked(&interview.markers), [(25, 0, "", "Good")]);
        assert_eq!(interview.markers[0].note, "take 2");
        assert_eq!(interview.link.as_deref(), Some("l1"));
        assert_eq!(of_sound[0].link.as_deref(), Some("l1"));
        assert_eq!((&interview.level, &of_sound[0].transform), (&None, &None));
        assert_eq!(of_sound[0].level, Some(Keyed::fixed(-3.0)));
        assert_eq!(of_sound[0].markers.len(), 0);
        // The clip that holds its picture plays it at half its speed, by its `timeMap`, and
        // gives it its name: three seconds of the clip from its second second are a second
        // and a half of the file from its first.
        let slow = of_primary[1];
        assert_eq!(shown(slow), (250, 375, 250));
        assert_eq!(
            slow.timing,
            Timing::Constant(SignedSpeed { num: 1, den: 2 })
        );
        assert_eq!(
            (slow.name.as_str(), slow.own_name.as_deref()),
            ("B roll", Some("B roll"))
        );
        // The compound clip shows its storyline from its second second for two: the second
        // half of its first clip and the first half of its second.
        assert_eq!(shown(of_primary[2]), (250, 250, 250));
        assert_eq!(shown(of_primary[3]), (1000, 250, 250));
        assert_eq!(
            (of_primary[2].name.as_str(), of_primary[3].name.as_str()),
            ("one", "two")
        );
        // The multicam clip is a clip of the multicam clip of the file, seen and heard as its
        // active angle, Close, linked (the clip of Close in its angle is the second group of
        // linked clips); the audition its pick.
        assert_eq!(of_primary[4].name, "Cams");
        let second = |ticks: i64| Time {
            ticks,
            scale: 25 * 1024,
        };
        assert_eq!(
            of_primary[4].content,
            Content::Multicam {
                multicam: "mc1".into(),
                range: SourceRange {
                    start: second(0),
                    duration: second(25 * 1024),
                },
                video: Some("c".into()),
                audio: Some("c".into()),
            }
        );
        assert_eq!(of_primary[4].link.as_deref(), Some("l3"));
        assert_eq!(of_sound[1].link.as_deref(), Some("l3"));
        // Its multicam clip, of two angles: Wide, a picture of B, and Close, the picture and
        // the sound of A001, each five seconds from the timecode of the multicam clip.
        let [cams] = timeline.multicams.as_slice() else {
            panic!("one multicam clip");
        };
        assert_eq!((cams.id.as_str(), cams.name.as_str()), ("mc1", "Cams"));
        let angles: Vec<_> = cams
            .angles
            .iter()
            .map(|angle| {
                (
                    angle.id.as_str(),
                    angle.name.as_str(),
                    angle.video.as_deref(),
                    angle.audio.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            angles,
            [
                ("w", "Wide", Some("V1"), None),
                ("c", "Close", Some("V2"), Some("A1")),
            ]
        );
        let inner: Vec<_> = cams.timeline.tracks.iter().map(row).collect();
        assert_eq!(inner, [["clip 125"], ["clip 125"], ["clip 125"]]);
        let of_cams: Vec<&str> = cams
            .timeline
            .media
            .iter()
            .map(|media| media.name.as_str())
            .collect();
        assert_eq!(of_cams, ["A001", "B"]);
        assert_eq!(of_primary[5].name, "pick");
        assert_eq!(shown(of_primary[5]), (1250, 250, 250));
        // The title that is connected, a second after the clip that it is connected to.
        let title = clips(above)[0];
        assert_eq!(
            (title.name.as_str(), &title.content),
            (
                "Lower third",
                &Content::Title {
                    text: "Jane Doe".into()
                }
            )
        );
        // The clip of sound connected to the gap, twenty seconds into its file.
        let wild = clips(below)[0];
        assert_eq!((wild.name.as_str(), shown(wild)), ("Wild", (20, 2, 1)));
        // The chapter marker and the marker of the gap are those of the timeline; a to-do
        // marker is red.
        assert_eq!(
            marked(&timeline.markers),
            [(50, 0, "", "Part 1"), (200, 0, "RED", "Check")]
        );
    }

    #[test]
    fn what_is_no_fcpxml_is_refused_and_a_timeline_that_drops_frames_says_so() {
        assert!(matches!(import("not a file"), Err(FcpxmlError::Xml(_))));
        assert_eq!(
            import("<xmeml version=\"5\"/>"),
            Err(FcpxmlError::NotFcpxml("xmeml".into()))
        );
        assert_eq!(
            import("<fcpxml version=\"1.9\"><resources/></fcpxml>"),
            Err(FcpxmlError::NoSequence)
        );
        // A timeline of 29.97 frames a second from 01:00:00;00, of a version that is not
        // known, with nothing on it.
        let empty = "<fcpxml version=\"2.0\"><resources>\
            <format id=\"r1\" frameDuration=\"1001/30000s\" width=\"1280\" height=\"720\"/>\
            </resources><project name=\"Empty\">\
            <sequence format=\"r1\" tcStart=\"3600s\" tcFormat=\"DF\" audioRate=\"44.1k\">\
            <spine><gap offset=\"3600s\" duration=\"10s\"/></spine></sequence></project></fcpxml>";
        let timeline = import(empty).unwrap();
        assert_eq!(
            timeline.rate,
            Rate {
                num: 30000,
                den: 1001
            }
        );
        assert_eq!((timeline.start, timeline.drop_frame), (107_892, true));
        assert_eq!((timeline.width, timeline.height), (1280, 720));
        assert_eq!(timeline.sample_rate, 44100);
        assert_eq!(timeline.tracks, Vec::<Track>::new());
        assert_eq!(kinds(&timeline), ["unknown"]);
        assert!(timeline.notes[0].reason.contains("FCPXML 2.0"));
    }

    /// A file of 25 frames a second whose storyline is `items`, with `resources` beside its
    /// format, `r1`, and a file that has a picture, `r2`.
    fn file(resources: &str, items: &str) -> String {
        format!(
            "<!DOCTYPE fcpxml><fcpxml version=\"1.10\"><resources>\
             <format id=\"r1\" frameDuration=\"1/25s\"/>\
             <asset id=\"r2\" name=\"A\" src=\"file:///a.mov\" hasVideo=\"1\" format=\"r1\"/>\
             {resources}</resources><project name=\"P\"><sequence format=\"r1\">\
             <spine>{items}</spine></sequence></project></fcpxml>"
        )
    }

    /// `inside` within `times` elements, each opened by `open` and closed by `close`.
    fn nested(times: usize, open: &str, inside: &str, close: &str) -> String {
        format!("{}{inside}{}", open.repeat(times), close.repeat(times))
    }

    /// What is read of `text` by its elements, of which there may be `most`.
    fn read(text: &str, most: Load) -> Result<Timeline, FcpxmlError> {
        let document = xml::parsed(text, FcpxmlError::TooMuch, FcpxmlError::Xml)?;
        standard(document.root_element(), most)
    }

    /// Why a file is refused that has too much to read.
    fn why(read: Result<Timeline, FcpxmlError>) -> String {
        match read {
            Err(FcpxmlError::TooMuch(why)) => why,
            other => panic!("it has not too much to read: {other:?}"),
        }
    }

    /// A clip of the file `r2`, of a second.
    const CLIP: &str = "<asset-clip ref=\"r2\" duration=\"1s\"/>";

    /// What opens a gap that something is connected to.
    const GAP: &str = "<gap duration=\"1s\">";

    #[test]
    fn a_text_that_would_end_the_engine_is_refused_before_it_is_parsed() {
        let deep = "it has more than 256 elements within one another";
        for (open, close) in [("<a>", "</a>"), (GAP, "</gap>")] {
            let text = nested(100_000, open, "", close);
            assert_eq!(why(import(&text)), deep, "{open}");
            assert_eq!(why(import(&file("", &text))), deep, "{open}");
        }
        // Entities would be written out as often as they are named.
        let declares = "<!DOCTYPE fcpxml [<!ENTITY a \"b\"><!ENTITY c \"&a;&a;\">]>\
            <fcpxml version=\"1.10\"><import-options>&c;&c;</import-options></fcpxml>";
        assert!(why(import(declares)).contains("declares entities"));
    }

    #[test]
    fn what_a_file_of_the_studio_says_of_entities_declares_none() {
        let mut timeline = cut();
        timeline.notes.clear();
        timeline.markers = vec![Marker {
            at: 12,
            length: 0,
            color: "BLUE".into(),
            name: "<!DOCTYPE a [<!ENTITY b \"c\">]><a>".into(),
            note: "--> ]]> &b; <![CDATA[ <? </fcpxml>".into(),
        }];
        // It is in the comment of the file as it is, and escaped in its elements.
        let text = export(&timeline).text;
        assert!(text.contains("<!ENTITY"));
        assert_eq!(import(&text).unwrap(), timeline);
        let changed = text.replace("name=\"Gap\"", "name=\"Room\"");
        assert_eq!(
            import(&changed).unwrap().markers[0].name,
            timeline.markers[0].name
        );
    }

    #[test]
    fn elements_are_read_so_deep_within_one_another_whatever_clips_hold_them() {
        let deep = "it has more than 64 elements to read within one another";
        // One connected to another, to a clip that is the last.
        let connected = |gaps: usize| file("", &nested(gaps, GAP, CLIP, "</gap>"));
        assert_eq!(import(&connected(63)).unwrap().tracks.len(), 1);
        assert_eq!(why(import(&connected(64))), deep);
        assert_eq!(why(import(&connected(200))), deep);
        // Each compound clip is the last of ten that are connected within the one before:
        // eleven more elements, though none of them is deep in the text.
        let compound = |count: usize| {
            let made: Vec<String> = (1..=count)
                .map(|index| {
                    let next = format!("<ref-clip ref=\"c{}\" duration=\"1s\"/>", index + 1);
                    let last = if index == count { CLIP } else { next.as_str() };
                    format!(
                        "<media id=\"c{index}\"><sequence><spine>{}</spine></sequence></media>",
                        nested(10, GAP, last, "</gap>")
                    )
                })
                .collect();
            file(&made.concat(), "<ref-clip ref=\"c1\" duration=\"1s\"/>")
        };
        assert_eq!(import(&compound(5)).unwrap().tracks.len(), 1);
        assert_eq!(why(import(&compound(6))), deep);
        // Those that take the most of the stack, which holds as many of them as may be read:
        // clips of a multicam clip that are connected to one another, each on a track of its
        // own, as they lie over one another.
        let cams = format!(
            "<media id=\"m\"><multicam format=\"r1\"><mc-angle>{CLIP}</mc-angle></multicam></media>"
        );
        let angles = |clips: usize| {
            let open = "<mc-clip ref=\"m\" duration=\"1s\">";
            file(&cams, &nested(clips, open, CLIP, "</mc-clip>"))
        };
        assert_eq!(import(&angles(63)).unwrap().tracks.len(), 64);
        assert_eq!(why(import(&angles(64))), deep);
    }

    #[test]
    fn clips_that_hold_one_another_many_times_over_are_refused_in_good_time() {
        // Ten clips of a compound clip that holds ten clips of itself: there are 10^16 of them
        // before they lie too deep.
        let ring = |clips: usize, clip: &str| {
            let media = format!(
                "<media id=\"c\"><sequence><spine>{}</spine></sequence></media>",
                clip.repeat(clips)
            );
            file(&media, clip)
        };
        let clip = "<ref-clip ref=\"c\" duration=\"1s\"/>";
        let few = Load {
            elements: 1000,
            ..MOST
        };
        assert_eq!(
            why(read(&ring(10, clip), few)),
            "it has more than 1000 elements to read, each as often as a clip that holds it is \
             used"
        );
        // Of longer clips the bytes are too many first: each has a comment of 64 KB.
        let long = format!(
            "<ref-clip ref=\"c\" duration=\"1s\"><!--{}--></ref-clip>",
            "x".repeat(1 << 16)
        );
        assert_eq!(
            why(import(&ring(10, &long))),
            "it has more than 1073741824 bytes to read, each as often as a clip that holds it \
             is used"
        );
        // One that holds itself once is read until it lies too deep, which is noted.
        let once = import(&ring(1, clip)).unwrap();
        assert!(once
            .notes
            .iter()
            .any(|note| note.reason.contains("too deep")));
        // There may be fewer clips and transitions than elements that are read for them.
        let few = Load { clips: 100, ..MOST };
        let clips = |count: usize| file("", &CLIP.repeat(count));
        assert!(read(&clips(100), few).is_ok());
        let joins = |count: usize| file("", &"<transition/>".repeat(count));
        assert!(read(&joins(100), few).is_ok());
        for text in [clips(101), joins(101)] {
            assert_eq!(
                why(read(&text, few)),
                "it has more than 100 clips and transitions, each as often as a clip that holds \
                 it is used"
            );
        }
        let gaps = file("", &"<gap/>".repeat(1000));
        assert!(read(&gaps, few).is_ok());
    }

    /// The resource `c`, whose storyline is `items`, and which a compound clip is cut from.
    fn compound(items: &str) -> String {
        format!("<media id=\"c\"><sequence><spine>{items}</spine></sequence></media>")
    }

    #[test]
    fn what_there_is_to_note_is_counted_as_often_as_a_clip_that_holds_it_is_used() {
        let few = Load { notes: 100, ..MOST };
        let more = "it has more than 100 things to note, each as often as a clip that holds it \
                    is used";
        let effects = |count: usize| format!("{GAP}{}</gap>", "<filter-video/>".repeat(count));
        let noted = read(&file("", &effects(100)), few).unwrap();
        assert_eq!(noted.notes.len(), 100);
        assert_eq!(why(read(&file("", &effects(101)), few)), more);
        // Nine effects for each clip of a compound clip, and that it is laid flat.
        let used = |times: usize| {
            file(
                &compound(&effects(9)),
                &"<ref-clip ref=\"c\"/>".repeat(times),
            )
        };
        assert_eq!(read(&used(10), few).unwrap().notes.len(), 100);
        assert_eq!(why(read(&used(11), few)), more);
        // What is noted says less than what else is read may, as it is held several times over.
        let few = Load {
            bytes: 1 << 17,
            ..MOST
        };
        let named = |long: usize| {
            let (name, effects) = ("x".repeat(long), "<filter-video/>".repeat(100));
            file("", &format!("<gap name=\"{name}\">{effects}</gap>"))
        };
        assert!(read(&named(1), few).is_ok());
        assert!(why(read(&named(100), few)).starts_with("it has more than 131072 bytes"));
    }

    #[test]
    fn markers_keys_and_speed_points_are_counted_as_often_as_a_clip_that_holds_them_is_used() {
        let few = Load {
            points: 100,
            ..MOST
        };
        let more = "it has more than 100 markers, keys and speed points, each as often as a \
                    clip that holds it is used";
        // Each is a clip that has so many of them.
        let clips: [Long; 3] = [
            |count| {
                let markers = "<marker/>".repeat(count);
                format!("<title duration=\"1s\">{markers}</title>")
            },
            // Where its picture is has two keys for each: how far it is to the right, and down.
            |count| {
                let keys = "<keyframe time=\"0s\" value=\"1 1\"/>".repeat(count / 2);
                format!(
                    "<title duration=\"1s\"><adjust-transform><param name=\"position\">{keys}\
                     </param></adjust-transform></title>"
                )
            },
            // It goes faster with each second.
            |count| {
                let points: Vec<String> = (0..=count)
                    .map(|at| format!("<timept time=\"{at}s\" value=\"{}s\"/>", at * at))
                    .collect();
                format!(
                    "<asset-clip ref=\"r2\" duration=\"{count}s\"><timeMap>{}</timeMap>\
                     </asset-clip>",
                    points.concat()
                )
            },
        ];
        for (index, clip) in clips.iter().enumerate() {
            assert!(read(&file("", &clip(100)), few).is_ok(), "{index}");
            assert_eq!(why(read(&file("", &clip(102)), few)), more, "{index}");
            // Half as many for each clip of a compound clip.
            let used = |times: usize| {
                let clips = "<ref-clip ref=\"c\" duration=\"50s\"/>".repeat(times);
                file(&compound(&clip(50)), &clips)
            };
            assert!(read(&used(2), few).is_ok(), "{index}");
            assert_eq!(why(read(&used(3), few)), more, "{index}");
        }
    }

    #[test]
    fn what_is_looked_through_for_each_of_many_things_is_counted() {
        // There is too much only with what is looked through: the rest of each file is less.
        let few = Load {
            bytes: 1 << 17,
            ..MOST
        };
        let too_much = "it has more than 131072 bytes to read";
        // The clips that a compound clip holds, for each marker of it.
        let marked = |count: usize| {
            let markers = "<marker/>".repeat(count);
            file(
                &compound(&CLIP.repeat(300)),
                &format!("<ref-clip ref=\"c\" duration=\"1s\">{markers}</ref-clip>"),
            )
        };
        assert!(read(&marked(100), few).is_ok());
        assert!(why(read(&marked(500), few)).starts_with(too_much));
        // The media of the file, for each multicam clip of it.
        let beside = |count: usize| {
            let cam = |id: usize| {
                format!(
                    "<media id=\"m{id}\"><multicam><mc-angle>{CLIP}</mc-angle></multicam></media>"
                )
            };
            let asset = |id: usize| format!("<asset id=\"a{id}\" hasVideo=\"1\"/>");
            let clip = |id: usize| format!("<mc-clip ref=\"m{id}\" duration=\"1s\"/>");
            let shown = |id: usize| format!("<video ref=\"a{id}\"/>");
            let resources: Vec<String> = (0..150).map(cam).chain((0..count).map(asset)).collect();
            let items: Vec<String> = (0..150).map(clip).chain((0..count).map(shown)).collect();
            file(&resources.concat(), &items.concat())
        };
        assert!(read(&beside(10), few).is_ok());
        assert!(why(read(&beside(500), few)).starts_with(too_much));
    }

    #[test]
    fn of_what_is_connected_to_a_picture_only_its_sound_plays_at_its_speed() {
        // A clip at half its speed holds its picture, which its sound and another clip are
        // connected to.
        let asset = "<asset id=\"r3\" hasVideo=\"1\" hasAudio=\"1\" format=\"r1\"/>";
        let timeline = read(
            &file(
                asset,
                "<clip duration=\"2s\"><timeMap><timept time=\"0s\" value=\"0s\"/>\
                 <timept time=\"2s\" value=\"1s\"/></timeMap><video ref=\"r3\" duration=\"1s\">\
                 <audio ref=\"r3\" lane=\"-1\" duration=\"1s\"/>\
                 <asset-clip ref=\"r2\" lane=\"1\" duration=\"1s\"/></video></clip>",
            ),
            MOST,
        )
        .unwrap();
        let played: Vec<_> = timeline
            .tracks
            .iter()
            .map(|track| {
                let clip = clips(track)[0];
                (track.id.as_str(), clip.length, clip.timing.clone())
            })
            .collect();
        let half = Timing::Constant(SignedSpeed { num: 1, den: 2 });
        assert_eq!(
            played,
            [
                ("V1", 50, half.clone()),
                ("V2", 25, Timing::AS_SOURCE),
                ("A1", 50, half),
            ]
        );
    }

    #[test]
    fn a_transition_is_over_the_cut_of_the_two_items_about_it_whatever_others_are_between() {
        let clip = |at: u32| format!("<asset-clip ref=\"r2\" offset=\"{at}s\" duration=\"1s\"/>");
        let join = |name: &str, at: &str| {
            format!("<transition name=\"{name}\" offset=\"{at}\" duration=\"2/5s\"/>")
        };
        let items = [
            join("a", "0s"),
            clip(0),
            join("b", "4/5s"),
            join("c", "9/10s"),
            clip(1),
            "<gap offset=\"2s\" duration=\"1s\"/>".to_owned(),
            join("d", "14/5s"),
            clip(3),
            join("e", "19/5s"),
        ];
        let timeline = read(&file("", &items.concat()), MOST).unwrap();
        assert_eq!(
            row(&timeline.tracks[0]),
            ["clip 25", "transition 5+5", "clip 25", "gap 25", "clip 25"]
        );
        // Those that have no clip on one side, and then the second of the two over one cut.
        let faded = |name: &str| {
            format!(
                "the transition {name} lies at the head or the tail of a clip, which is a fade: \
                 it is not read"
            )
        };
        let left_out = "the transition c is between no two clips that were read: it is left out";
        let noted: Vec<&str> = timeline
            .notes
            .iter()
            .map(|note| note.reason.as_str())
            .collect();
        assert_eq!(
            noted,
            [faded("a"), faded("d"), faded("e"), left_out.to_owned()]
        );
    }

    #[test]
    fn a_time_of_the_source_is_on_the_line_of_the_two_points_about_it() {
        let at = |time: i128| Seconds::new(time, 1);
        // The source goes on at twice its speed, jumps, stands still and goes back.
        let points =
            [(0, 0), (2, 4), (2, 10), (4, 10), (8, 2)].map(|(time, of)| (at(time), at(of)));
        let found = [-1, 0, 1, 2, 3, 4, 6, 8, 10].map(|time| path_at(&points, at(time)));
        assert_eq!(found, [-2, 0, 2, 4, 10, 10, 6, 2, -2].map(at));
        assert_eq!(path_at(&points[..2], at(5)), at(10));
        assert_eq!(path_at(&points[3..4], at(5)), at(10));
        assert_eq!(path_at(&[], at(5)), Seconds::ZERO);
    }

    /// A text that says something as long as a number, or as many things.
    type Long = fn(usize) -> String;

    #[test]
    fn what_is_said_once_is_not_kept_without_an_end() {
        // Each has a hundred things that what is said is copied for, or says so many things
        // that each take more to keep than it is written in. None is 100 KB long.
        let files: [Long; 10] = [
            // The name of a file, for clips that have none.
            |long| {
                let (name, clip) = ("x".repeat(long), "<video ref=\"r3\" duration=\"1s\"/>");
                let asset = format!("<asset id=\"r3\" name=\"{name}\" hasVideo=\"1\"/>");
                file(&asset, &clip.repeat(100))
            },
            // Its path, for the multicam clips that it is in.
            |long| {
                let path = "x".repeat(long);
                let asset = format!("<asset id=\"r3\" src=\"{path}\" hasVideo=\"1\"/>");
                file(&asset, &"<video ref=\"r3\" duration=\"1s\"/>".repeat(100))
            },
            // The name of a clip, for what it holds,
            |long| {
                let (name, held) = ("x".repeat(long), "<video ref=\"r2\" duration=\"1s\"/>");
                let held = held.repeat(100);
                file(
                    "",
                    &format!("<clip name=\"{name}\" duration=\"1s\">{held}</clip>"),
                )
            },
            // and for the notes of its effects.
            |long| {
                let (name, effects) = ("x".repeat(long), "<filter-video/>".repeat(100));
                let clip = "asset-clip ref=\"r2\" duration=\"1s\"";
                file(
                    "",
                    &format!("<{clip} name=\"{name}\">{effects}</asset-clip>"),
                )
            },
            // The name of a multicam clip, and of its angle.
            |long| {
                let name = "x".repeat(long);
                let cams = format!(
                    "<media id=\"m\" name=\"{name}\"><multicam><mc-angle>{CLIP}</mc-angle>\
                     </multicam></media>"
                );
                file(&cams, &"<mc-clip ref=\"m\" duration=\"1s\"/>".repeat(100))
            },
            |long| {
                let name = "x".repeat(long);
                let cams = format!(
                    "<media id=\"m\"><multicam><mc-angle angleID=\"{name}\">{CLIP}</mc-angle>\
                     </multicam></media>"
                );
                file(&cams, &"<mc-clip ref=\"m\" duration=\"1s\"/>".repeat(100))
            },
            // The points of a speed, for what plays at it.
            |long| {
                let points = "<timept time=\"0s\" value=\"0s\"/>".repeat(long);
                let held = "<video ref=\"r2\" duration=\"1s\"/>".repeat(100);
                file(
                    "",
                    &format!("<clip duration=\"1s\"><timeMap>{points}</timeMap>{held}</clip>"),
                )
            },
            // What a multicam clip holds, for each clip of it.
            |long| {
                let held = "<a/>".repeat(long);
                let cams = format!(
                    "<media id=\"m\"><multicam>{held}<mc-angle>{CLIP}</mc-angle></multicam></media>"
                );
                file(&cams, &"<mc-clip ref=\"m\" duration=\"1s\"/>".repeat(100))
            },
            // Markers, and where the items of a storyline lie.
            |long| {
                let markers = "<marker/>".repeat(long);
                file("", &format!("{GAP}{markers}</gap>"))
            },
            |long| file("", &"<gap/>".repeat(long)),
        ];
        let few = Load {
            bytes: 1 << 17,
            ..MOST
        };
        for (index, made) in files.iter().enumerate() {
            let (short, long) = (made(1), made(2000));
            assert!(long.len() < 100_000, "{index}: {}", long.len());
            assert!(read(&short, few).is_ok(), "{index}");
            assert!(
                why(read(&long, few)).starts_with("it has more than 131072 bytes to read"),
                "{index}"
            );
        }
    }
}
