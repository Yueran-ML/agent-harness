//! A timeline written as FCPXML, the XML of Final Cut Pro, which `DaVinci Resolve` reads and
//! writes too (Reference Manual 20, pp. 4093–4094, 1199–1202), and read from it ([`import`],
//! whose module says what is read).
//!
//! Version 1.10 is written, the first that Final Cut Pro 10.6 writes as a `.fcpxmld` and the
//! last whose DTD is published; a `.fcpxmld` is a folder whose `Info.fcpxml` is this text.
//!
//! # Tracks and storylines
//!
//! Final Cut has no tracks: it has one primary storyline (the `spine` of a `sequence`), and
//! everything else is connected to an item of it, on a `lane` above it (1, 2, …) or below
//! (-1, -2, …). A timeline of tracks is written so:
//!
//! - **The first track of picture** is the primary storyline: its clips, the gaps between
//!   them and its transitions, one after another. Where it ends before the timeline does, a
//!   gap follows to the end, for what lies beyond it to be connected to; a timeline with no
//!   track of picture has a storyline of one gap.
//! - **Every other track of picture and every track of sound** is a storyline of its own (a
//!   `spine` with a `lane`), connected to the first item of the primary storyline where the
//!   timeline begins, with all its clips, gaps and transitions in it: the second track of
//!   picture on lane 1, the third on lane 2; the first track of sound on lane -1, the second
//!   on lane -2. So a track stays one thing, and its transitions stay between its clips,
//!   which clips connected one by one could not have.
//! - **A clip of picture** is an `asset-clip` that shows the picture of its file alone
//!   (`srcEnable="video"`), and **a clip of sound** one that plays its sound alone
//!   (`srcEnable="audio"`, with the role `dialogue`): the picture and the sound of one source
//!   are written apart, as the tracks have them, and not as one clip of both. Roles are no
//!   tracks: every clip of sound has the one role.
//! - **A track of subtitles** is written as captions (`caption`), each connected to the item
//!   of the primary storyline that lies where it begins, on a lane above the picture, with
//!   the language of the track in its role (`Subtitles?captionFormat=ITT.en`).
//!
//! # What is written of a clip
//!
//! - **Times** are whole counts of a part of a second (`1001/30000s`), exactly, and never
//!   decimal numbers (`Seconds`). The place of an item on the timeline (`offset`) counts
//!   from the timecode that the timeline starts at (`tcStart`); where a clip begins in its
//!   source (`start`) counts from the timecode of the first frame of its file (the `start` of
//!   its `asset`).
//! - **Speed** is a `timeMap`, from the time of the clip to the time of its source: two
//!   points for a speed forward or backward, two of one value for a freeze frame, and a point
//!   for each speed point of a speed that changes on the way. Media whose rate is not that of
//!   the timeline plays in its own time, as the project plays it (`conform-rate` with
//!   `scaleEnabled="0"`).
//! - **Where its picture is put** (`adjust-transform`: its place in hundredths of the height
//!   of the picture, up and to the right, its size, and its turn anticlockwise), **how it is
//!   cut** (`adjust-crop`, a trim in hundredths of each side), **how it is laid over what is
//!   below it** (`adjust-blend`: its opacity and the number of its mode) and **the level of
//!   its sound** (`adjust-volume`, in decibels), each with its keys (`keyframeAnimation`)
//!   where the clip plays at one speed. The softness and the keys of a crop, a mode that
//!   Final Cut has not, and the pan of a sound are noted and not written.
//! - **Markers.** Those of a clip are `marker`s of it. Final Cut has no markers of a
//!   timeline: they are written as `chapter-marker`s of the item of the primary storyline
//!   that lies at their frame, which is what a chapter marker is for. The colours of markers
//!   are not written.
//! - **A title** is a `title` of the Basic Title, with its text. A colour is written as a
//!   gap, which is noted.
//! - **A transition** lies over its cut, so far before it and after it: a dissolve as a
//!   Cross Dissolve, a crossfade as an Audio Crossfade, and a dip to a colour as a Cross
//!   Dissolve named for it.
//! - **A multicam clip** ([`Content::Multicam`]) is an `mc-clip` of the `media` of its
//!   multicam clip, which is written once among the resources however many clips are cut from
//!   it: a `multicam` of its format and timecode with an `mc-angle` for each angle, whose
//!   storyline is the clips of the track of picture of the angle with those of its track of
//!   sound connected to it, as a timeline is written. Like a clip of a file, the `mc-clip`
//!   takes its picture alone on a track of picture and its sound alone on a track of sound
//!   (`srcEnable`), and names the angle that is seen and the angle that is heard (`mc-source`,
//!   one of `all` where they are one). What is set on its picture is not written, since
//!   FCPXML sets it on the angles, which is noted.
//!
//! # What only the studio reads
//!
//! FCPXML has no room for what the project keeps beyond this. The timeline as the studio
//! keeps it, as [`crate::otio`] writes it with everything under its metadata, is carried in a
//! comment at the end of the file, which every other program passes over and none writes
//! back. A file that still says, element for element, what the studio wrote is read back from
//! there as the timeline that it was written from; one that was changed, or was written by
//! another program, is read by its elements alone. A timeline with multicam clips has no such
//! comment, since what it carries has no multicam clip: its file is read back by its elements,
//! which is noted.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use clavilux_model::retime::{SignedSpeed, SpeedPoint};
use clavilux_model::{Rate, Time};

use crate::ir::{
    Clip, Content, Item, Keyed, Media, Multicam, Note, NoteKind, Place, SourceRange, Timeline,
    Timing, Track, TrackKind, Transition, TransitionKind,
};
use crate::otio::{self, file_url};
use crate::Exported;

mod read;

pub use read::{import, FcpxmlError};

/// The version of FCPXML that is written.
pub const VERSION: &str = "1.10";

/// What the comment that carries the timeline as the studio keeps it begins with.
const OWN: &str = " clavilux-studio 1 ";

/// What that comment began with where an older version of the program, Columbina, wrote the
/// file: it is read as one that begins with [`OWN`] is.
const FORMER_OWN: &str = " columbina-studio 1 ";

/// The key of the name of the reel of a file, among the metadata of Final Cut.
const REEL_KEY: &str = "com.apple.proapps.studio.reel";

/// What Final Cut knows its Cross Dissolve by.
const DISSOLVE_UID: &str = "FxPlug:4731E73A-8DAC-4113-9A30-AE85B1761265";

/// What Final Cut knows its Audio Crossfade by.
const CROSSFADE_UID: &str = "FFAudioTransition";

/// What Final Cut knows its Basic Title by.
const TITLE_UID: &str =
    ".../Titles.localized/Bumper:Opener.localized/Basic Title.localized/Basic Title.moti";

/// The composite modes that Final Cut has, as the project names them, each with the number
/// that FCPXML writes it as (`adjust-blend`, `mode`). Normal, which is 0, is not written.
pub(crate) const BLEND_MODES: [(&str, u32); 19] = [
    ("subtract", 2),
    ("darken", 3),
    ("multiply", 4),
    ("color_burn", 5),
    ("linear_burn", 6),
    ("add", 8),
    ("lighten", 9),
    ("screen", 10),
    ("color_dodge", 11),
    ("linear_dodge", 12),
    ("overlay", 14),
    ("softlight", 15),
    ("hardlight", 16),
    ("vivid_light", 17),
    ("linear_light", 18),
    ("pin_light", 19),
    ("hard_mix", 20),
    ("difference", 22),
    ("exclusion", 23),
];

/// The rates of the frames of media that FCPXML names (`conform-rate`, `srcFrameRate`).
pub(crate) const NAMED_RATES: [(u32, u32, &str); 13] = [
    (24000, 1001, "23.98"),
    (24, 1, "24"),
    (25, 1, "25"),
    (30000, 1001, "29.97"),
    (30, 1, "30"),
    (48000, 1001, "47.95"),
    (48, 1, "48"),
    (50, 1, "50"),
    (60000, 1001, "59.94"),
    (60, 1, "60"),
    (100, 1, "100"),
    (120_000, 1001, "119.88"),
    (120, 1, "120"),
];

/// The greatest number that divides both, and 1 where both are 0.
fn shared(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    i128::try_from(a).unwrap_or(1).max(1)
}

/// A time as FCPXML writes one: a whole count of a part of a second, exactly, in its lowest
/// terms. `1001/30000s` is 1001 of the 30000 parts of a second, a frame of 29.97 a second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seconds {
    /// The count.
    num: i128,
    /// How many parts a second has: more than 0.
    den: i128,
}

impl Seconds {
    /// No time.
    pub(crate) const ZERO: Seconds = Seconds { num: 0, den: 1 };

    /// `num` of the `den` parts of a second. Nothing, where a second has no parts.
    pub(crate) fn new(num: i128, den: i128) -> Self {
        if den == 0 {
            return Self::ZERO;
        }
        let both = shared(num, den);
        let sign = if den < 0 { -1 } else { 1 };
        Self {
            num: sign * (num / both),
            den: sign * (den / both),
        }
    }

    /// How long `frames` frames of `rate` last.
    pub(crate) fn of_frames(frames: i64, rate: Rate) -> Self {
        Self::new(
            i128::from(frames).saturating_mul(i128::from(rate.den)),
            i128::from(rate.num),
        )
    }

    /// A time of the model.
    pub(crate) fn of_time(time: Time) -> Self {
        Self::new(i128::from(time.ticks), i128::from(time.scale.max(1)))
    }

    /// The sum of the two.
    pub(crate) fn plus(self, other: Self) -> Self {
        Self::new(
            self.num
                .saturating_mul(other.den)
                .saturating_add(other.num.saturating_mul(self.den)),
            self.den.saturating_mul(other.den),
        )
    }

    /// This less the other.
    pub(crate) fn minus(self, other: Self) -> Self {
        self.plus(Self {
            num: -other.num,
            den: other.den,
        })
    }

    /// The product of the two: a time at a speed, the speed being told as a time is.
    pub(crate) fn times(self, other: Self) -> Self {
        Self::new(
            self.num.saturating_mul(other.num),
            self.den.saturating_mul(other.den),
        )
    }

    /// This over the other: none where the other is nothing.
    pub(crate) fn over(self, other: Self) -> Option<Self> {
        (other.num != 0).then(|| {
            Self::new(
                self.num.saturating_mul(other.den),
                self.den.saturating_mul(other.num),
            )
        })
    }

    /// Whether it is no time.
    pub(crate) fn is_zero(self) -> bool {
        self.num == 0
    }

    /// As much the other way.
    pub(crate) fn negated(self) -> Self {
        Self {
            num: -self.num,
            den: self.den,
        }
    }

    /// As much, whichever way.
    pub(crate) fn magnitude(self) -> Self {
        Self {
            num: self.num.abs(),
            den: self.den,
        }
    }

    /// The count and the parts of a second, in lowest terms.
    pub(crate) fn parts(self) -> (i128, i128) {
        (self.num, self.den)
    }

    /// The nearest whole number to `over / under`, a half going up; 0 where `under` is 0.
    fn nearest(over: i128, under: i128) -> i64 {
        if under == 0 {
            return 0;
        }
        let (over, under) = if under < 0 {
            (-over, -under)
        } else {
            (over, under)
        };
        let twice = over.saturating_mul(2).saturating_add(under);
        let whole = twice.div_euclid(under.saturating_mul(2));
        i64::try_from(whole).unwrap_or(if whole < 0 { i64::MIN } else { i64::MAX })
    }

    /// The frame of `rate` nearest it.
    pub(crate) fn frames(self, rate: Rate) -> i64 {
        Self::nearest(
            self.num.saturating_mul(i128::from(rate.num)),
            self.den.saturating_mul(i128::from(rate.den)),
        )
    }

    /// It in ticks of `scale` to a second, rounded down.
    pub(crate) fn ticks(self, scale: u32) -> i64 {
        let whole = self
            .num
            .saturating_mul(i128::from(scale))
            .div_euclid(self.den);
        i64::try_from(whole).unwrap_or(if whole < 0 { i64::MIN } else { i64::MAX })
    }

    /// It as a time of the model, in ticks of `scale` to a second where that is given, and
    /// else of its own parts of a second where a second has few enough of them, and of
    /// 705600000 otherwise.
    pub(crate) fn time(self, scale: Option<u32>) -> Time {
        let scale = scale
            .filter(|scale| *scale > 0)
            .or_else(|| u32::try_from(self.den).ok())
            .unwrap_or(705_600_000);
        Time {
            ticks: self.ticks(scale),
            scale,
        }
    }

    /// It as a number, for what is drawn between two keys.
    #[allow(
        clippy::cast_precision_loss,
        reason = "a time to weigh two values by, not one that is written"
    )]
    pub(crate) fn number(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// It as FCPXML writes it: `3600s`, `1001/30000s`.
    pub(crate) fn text(self) -> String {
        if self.den == 1 {
            format!("{}s", self.num)
        } else {
            format!("{}/{}s", self.num, self.den)
        }
    }

    /// The count and the parts that `text` writes, as they are written: `100/2500s` as 100
    /// and 2500. A whole number of seconds has one part; a decimal number, which FCPXML does
    /// not write but some programs do, as many parts as its digits say. None where it is no
    /// time. The `s` may be left out.
    pub(crate) fn written(text: &str) -> Option<(i128, i128)> {
        let text = text.trim();
        let text = text.strip_suffix('s').unwrap_or(text).trim();
        let whole = |digits: &str| digits.parse::<i64>().ok().map(i128::from);
        if let Some((num, den)) = text.split_once('/') {
            let (num, den) = (whole(num.trim())?, whole(den.trim())?);
            return (den > 0).then_some((num, den));
        }
        let Some((before, after)) = text.split_once('.') else {
            return Some((whole(text)?, 1));
        };
        // A decimal number: its digits after the point, of which eighteen are kept.
        if after.is_empty() || !after.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let after = &after[..after.len().min(18)];
        let negative = before.trim_start().starts_with('-');
        let before = if before.is_empty() || before == "-" {
            0
        } else {
            whole(before)?
        };
        let parts = 10_i128.pow(u32::try_from(after.len()).unwrap_or(0));
        let rest = whole(after)?;
        let num = before
            .saturating_mul(parts)
            .saturating_add(if negative { -rest } else { rest });
        Some((num, parts))
    }

    /// The time that `text` writes.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        Self::written(text).map(|(num, den)| Self::new(num, den))
    }
}

impl Ord for Seconds {
    fn cmp(&self, other: &Self) -> Ordering {
        self.num
            .saturating_mul(other.den)
            .cmp(&other.num.saturating_mul(self.den))
    }
}

impl PartialOrd for Seconds {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// How long a frame of `rate` lasts.
pub(crate) fn frame_of(rate: Rate) -> Seconds {
    Seconds::new(i128::from(rate.den), i128::from(rate.num))
}

/// The local time that a gap, a title and a caption begin at, as Final Cut writes them.
const HOUR: Seconds = Seconds { num: 3600, den: 1 };

/// A number as it is written: with no more digits than it needs, and 0 for what is none.
fn number(value: f64) -> String {
    if !value.is_finite() || value == 0.0 {
        return "0".to_owned();
    }
    format!("{value}")
}

/// A text as the value of an attribute, in double quotes.
fn in_attribute(text: &str) -> String {
    let mut written = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => written.push_str("&amp;"),
            '<' => written.push_str("&lt;"),
            '>' => written.push_str("&gt;"),
            '"' => written.push_str("&quot;"),
            '\n' => written.push_str("&#10;"),
            '\r' => written.push_str("&#13;"),
            '\t' => written.push_str("&#9;"),
            // XML has no other character below a space.
            c if c < ' ' => {}
            c => written.push(c),
        }
    }
    written
}

/// A text as what an element says.
fn in_content(text: &str) -> String {
    let mut written = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => written.push_str("&amp;"),
            '<' => written.push_str("&lt;"),
            '>' => written.push_str("&gt;"),
            '\r' => written.push_str("&#13;"),
            c if c < ' ' && c != '\n' && c != '\t' => {}
            c => written.push(c),
        }
    }
    written
}

/// An element of the file, as it is written.
#[derive(Clone, Debug)]
struct Element {
    name: &'static str,
    attributes: Vec<(&'static str, String)>,
    children: Vec<Element>,
    /// What it says, where it has no children.
    text: Option<String>,
    /// Whether its children are written on its own line, with nothing between them: for an
    /// element in which a blank is text.
    tight: bool,
}

impl Element {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            attributes: vec![],
            children: vec![],
            text: None,
            tight: false,
        }
    }

    /// It with the attribute `name`.
    fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.attributes.push((name, value.into()));
        self
    }

    /// It with `child` after its other children.
    fn child(mut self, child: Element) -> Self {
        self.children.push(child);
        self
    }

    /// Its opening tag, without what ends it.
    fn open(&self, text: &mut String) {
        let _ = write!(text, "<{}", self.name);
        for (name, value) in &self.attributes {
            let _ = write!(text, " {name}=\"{}\"", in_attribute(value));
        }
    }

    /// It on one line, with nothing between its children.
    fn write_tight(&self, text: &mut String) {
        self.open(text);
        if let Some(said) = &self.text {
            let _ = write!(text, ">{}</{}>", in_content(said), self.name);
        } else if self.children.is_empty() {
            text.push_str("/>");
        } else {
            text.push('>');
            for child in &self.children {
                child.write_tight(text);
            }
            let _ = write!(text, "</{}>", self.name);
        }
    }

    /// It at `depth`, each of its children on a line of its own.
    fn write(&self, text: &mut String, depth: usize) {
        let indent = "    ".repeat(depth);
        text.push_str(&indent);
        if self.tight || self.text.is_some() || self.children.is_empty() {
            self.write_tight(text);
            text.push('\n');
            return;
        }
        self.open(text);
        text.push_str(">\n");
        for child in &self.children {
            child.write(text, depth + 1);
        }
        let _ = writeln!(text, "{indent}</{}>", self.name);
    }
}

/// An item of a storyline as it is written, with where it lies.
struct Spot {
    /// The frame of the timeline that it begins at.
    at: i64,
    /// How many frames it lasts.
    length: i64,
    /// The time of its own that it begins at, which what is connected to it counts from.
    start: Seconds,
    /// The item, with what is of itself.
    element: Element,
    /// What is connected to it: storylines and captions.
    anchored: Vec<Element>,
    /// Its markers.
    markers: Vec<Element>,
}

impl Spot {
    /// The item with what is connected to it and its markers, in the order of the DTD.
    fn finished(self) -> Element {
        let mut element = self.element;
        element.children.extend(self.anchored);
        element.children.extend(self.markers);
        element
    }
}

/// What lies in a storyline: an item, or a transition over a cut.
enum Slot {
    Spot(Spot),
    Join(Element),
}

/// A gap of `length` frames of `rate` from frame `at`, written at `offset`.
fn gap_spot(at: i64, length: i64, offset: Seconds, rate: Rate) -> Spot {
    Spot {
        at,
        length,
        start: HOUR,
        element: Element::new("gap")
            .with("name", "Gap")
            .with("offset", offset.text())
            .with("start", HOUR.text())
            .with("duration", Seconds::of_frames(length, rate).text()),
        anchored: vec![],
        markers: vec![],
    }
}

/// How a place of the source of a clip is told in the time of the clip's own, which its keys
/// are written at.
#[derive(Clone, Copy, Debug)]
enum Local {
    /// A clip that plays as its source is: so far after where the timecode of the file
    /// begins.
    Source(Seconds),
    /// A clip at a speed forward: the place over the speed.
    Forward(Seconds),
    /// A clip at a speed backward: what lies from the place to the top of what the map
    /// covers, over the speed.
    Backward {
        /// The highest place that the map covers.
        top: Seconds,
        /// The speed, as a number above 0.
        speed: Seconds,
    },
    /// A clip with no source, which counts from its first frame: so far after where the
    /// time of its own begins.
    Own(Seconds),
    /// A freeze frame, or a speed that changes on the way: its keys are not written.
    Unknown,
}

impl Local {
    /// The time of the clip's own of the place `at`.
    fn of(self, at: Seconds) -> Option<Seconds> {
        match self {
            Self::Source(begins) | Self::Own(begins) => Some(begins.plus(at)),
            Self::Forward(speed) => at.over(speed),
            Self::Backward { top, speed } => top.minus(at).over(speed),
            Self::Unknown => None,
        }
    }
}

/// The value of a setting at the place `at`: on a straight line between the two keys about
/// it, and that of the nearest key beyond the first and the last. They are looked through by
/// halves, since the value at each key of a clip is found so, however many it has.
fn value_at(setting: &Keyed, at: Seconds) -> f64 {
    let place = |key: &crate::ir::KeyPoint| Seconds::of_time(key.at);
    let keys = setting.keys.as_slice();
    let (first, between, last) = match keys {
        [] => return setting.value,
        [only] => return only.value,
        [first, between @ .., last] => (first, between, last),
    };
    if at <= place(first) {
        return first.value;
    }
    if at >= place(last) {
        return last.value;
    }
    let next = 1 + between.partition_point(|key| place(key) < at);
    let (from, to) = (&keys[next - 1], &keys[next]);
    let whole = place(to).minus(place(from)).number();
    if whole <= 0.0 {
        return to.value;
    }
    let part = at.minus(place(from)).number() / whole;
    from.value + (to.value - from.value) * part
}

/// The places of the keys of `settings`, each once, in their order.
fn key_places(settings: &[&Keyed]) -> Vec<Seconds> {
    let mut places: Vec<Seconds> = settings
        .iter()
        .flat_map(|setting| &setting.keys)
        .map(|key| Seconds::of_time(key.at))
        .collect();
    places.sort();
    places.dedup();
    places
}

/// A `param` named `name` with keys, each the time of the clip's own and the value written.
fn keyed_param(name: &'static str, keys: Vec<(Seconds, String)>) -> Element {
    let mut animation = Element::new("keyframeAnimation");
    for (time, value) in keys {
        animation = animation.child(
            Element::new("keyframe")
                .with("time", time.text())
                .with("value", value),
        );
    }
    Element::new("param").with("name", name).child(animation)
}

/// How a clip of media is timed, as it is written.
struct Timed {
    /// The time of the clip's own that it begins at.
    start: Seconds,
    /// Its `timeMap`, if it does not play as its source is.
    map: Option<Element>,
    /// How its keys are told.
    local: Local,
}

/// A `timeMap` of the points given, each the time of the clip and the time of its source.
fn time_map(points: &[(Seconds, Seconds)]) -> Element {
    let mut map = Element::new("timeMap");
    for (time, value) in points {
        map = map.child(
            Element::new("timept")
                .with("time", time.text())
                .with("value", value.text())
                .with("interp", "linear"),
        );
    }
    map
}

/// A speed as a time is told: so many seconds of the source in a second, above 0.
fn speed_of(speed: SignedSpeed) -> Seconds {
    Seconds::new(
        i128::from(speed.num.unsigned_abs()),
        i128::from(speed.den.max(1)),
    )
}

/// How a clip that shows `range` of media whose timecode begins at `begins` and which lasts
/// `whole` is timed: `lasts` on the timeline, a frame of which lasts `frame`.
fn timed(
    timing: &Timing,
    range: &SourceRange,
    begins: Seconds,
    whole: Option<Seconds>,
    lasts: Seconds,
    frame: Seconds,
) -> Timed {
    let from = Seconds::of_time(range.start);
    let shown = Seconds::of_time(range.duration);
    // The highest place that a map covers: the end of the media, or of what is shown.
    let top = whole.map_or(from.plus(shown), |whole| whole.max(from.plus(shown)));
    match timing {
        Timing::Constant(speed) if timing.is_as_source() || speed.is_freeze() => Timed {
            start: begins.plus(from),
            map: None,
            local: Local::Source(begins),
        },
        Timing::Constant(speed) if speed.is_backward() => {
            let speed = speed_of(*speed);
            let turned = top.over(speed).unwrap_or(Seconds::ZERO);
            // Its first frame shows what its last would show forward: a frame's worth of
            // the source below the top of what it shows.
            let before = top.minus(from).minus(shown).over(speed);
            Timed {
                start: before.unwrap_or(Seconds::ZERO).plus(frame),
                map: Some(time_map(&[
                    (Seconds::ZERO, begins.plus(top)),
                    (turned, begins),
                ])),
                local: Local::Backward { top, speed },
            }
        }
        Timing::Constant(speed) => {
            let speed = speed_of(*speed);
            Timed {
                start: from.over(speed).unwrap_or(Seconds::ZERO),
                map: Some(time_map(&[
                    (Seconds::ZERO, begins),
                    (top.over(speed).unwrap_or(Seconds::ZERO), begins.plus(top)),
                ])),
                local: Local::Forward(speed),
            }
        }
        Timing::Freeze => Timed {
            start: Seconds::ZERO,
            map: Some(time_map(&[
                (Seconds::ZERO, begins.plus(from)),
                (lasts, begins.plus(from)),
            ])),
            local: Local::Unknown,
        },
        Timing::Variable(points) => Timed {
            start: Seconds::ZERO,
            map: Some(time_map(&along(points, begins.plus(from), lasts, frame))),
            local: Local::Unknown,
        },
    }
}

/// The points of the map of a clip whose speed changes on the way: at each speed point the
/// time of the clip there and the place of its source that it has come to, the lowest place
/// that it comes by being `lowest`; and at its end, `lasts` after its start.
fn along(
    points: &[SpeedPoint],
    lowest: Seconds,
    lasts: Seconds,
    frame: Seconds,
) -> Vec<(Seconds, Seconds)> {
    // How far above where it began the clip is at each point, and at its end.
    let mut places: Vec<(Seconds, Seconds)> = Vec::with_capacity(points.len() + 1);
    let mut gone = Seconds::ZERO;
    for (index, point) in points.iter().enumerate() {
        let at = Seconds::new(i128::from(point.frame), 1).times(frame);
        places.push((at, gone));
        let until = points.get(index + 1).map_or(lasts, |next| {
            Seconds::new(i128::from(next.frame), 1).times(frame)
        });
        let way = speed_of(point.speed).times(until.minus(at));
        gone = if point.speed.is_backward() {
            gone.minus(way)
        } else {
            gone.plus(way)
        };
    }
    places.push((lasts, gone));
    let least = places
        .iter()
        .map(|(_, place)| *place)
        .min()
        .unwrap_or(Seconds::ZERO);
    places
        .into_iter()
        .map(|(at, place)| (at, lowest.plus(place.minus(least))))
        .collect()
}

/// What a timeline is written by.
struct Writer<'a> {
    timeline: &'a Timeline,
    notes: Vec<Note>,
    /// The resources, in the order that they were first needed.
    resources: Vec<Element>,
    /// The formats that there are: the rate of each (none for a still), its width, its
    /// height and its id.
    formats: Vec<(Option<Rate>, u32, u32, String)>,
    /// The assets, by the ids of their media.
    assets: BTreeMap<&'a str, String>,
    /// The effects, by their names.
    effects: BTreeMap<&'static str, String>,
    /// How many text styles were named.
    styles: usize,
    /// The `media` of the multicam clips, by the ids of the multicam clips.
    multicams: BTreeMap<&'a str, String>,
}

/// The `mc-source`s of a multicam clip seen as the angle `video` and heard as `audio`, by
/// their ids: one of both where they are one.
fn mc_sources(video: Option<&str>, audio: Option<&str>) -> Vec<Element> {
    let source = |angle: &str, enabled: &str| {
        Element::new("mc-source")
            .with("angleID", angle)
            .with("srcEnable", enabled)
    };
    match (video, audio) {
        (Some(seen), Some(heard)) if seen == heard => vec![source(seen, "all")],
        (seen, heard) => seen
            .map(|seen| source(seen, "video"))
            .into_iter()
            .chain(heard.map(|heard| source(heard, "audio")))
            .collect(),
    }
}

impl<'a> Writer<'a> {
    fn note(&mut self, kind: NoteKind, place: &Place, reason: &str) {
        self.notes.push(Note {
            kind,
            place: place.clone(),
            reason: reason.to_owned(),
        });
    }

    /// The id of the next resource.
    fn id(&self) -> String {
        format!("r{}", self.resources.len() + 1)
    }

    /// The format of pictures of `rate` (none for a still) of `width` by `height`.
    fn format(&mut self, rate: Option<Rate>, width: u32, height: u32) -> String {
        let same = |format: &&(Option<Rate>, u32, u32, String)| {
            (format.0, format.1, format.2) == (rate, width, height)
        };
        if let Some(found) = self.formats.iter().find(same) {
            return found.3.clone();
        }
        let id = self.id();
        let format = Element::new("format").with("id", id.clone());
        let format = match rate {
            Some(rate) => format.with("frameDuration", frame_of(rate).text()),
            None => format.with("name", "FFVideoFormatRateUndefined"),
        };
        self.resources.push(
            format
                .with("width", width.to_string())
                .with("height", height.to_string()),
        );
        self.formats.push((rate, width, height, id.clone()));
        id
    }

    /// An effect of Final Cut, by its name and what Final Cut knows it by.
    fn effect(&mut self, name: &'static str, uid: &'static str) -> String {
        if let Some(id) = self.effects.get(name) {
            return id.clone();
        }
        let id = self.id();
        self.resources.push(
            Element::new("effect")
                .with("id", id.clone())
                .with("name", name)
                .with("uid", uid),
        );
        self.effects.insert(name, id.clone());
        id
    }

    /// Where the timecode of the file of `media` begins: the time of its first frame.
    fn begins(&self, media: &Media) -> Seconds {
        let rate = media
            .video
            .filter(|picture| !picture.still)
            .map_or(self.timeline.rate, |picture| picture.rate);
        media
            .start
            .map_or(Seconds::ZERO, |frames| Seconds::of_frames(frames, rate))
    }

    /// The asset of `media`.
    fn asset(&mut self, media: &'a Media) -> String {
        if let Some(id) = self.assets.get(media.id.as_str()) {
            return id.clone();
        }
        let format = media.video.map(|picture| {
            let rate = (!picture.still).then_some(picture.rate);
            self.format(rate, picture.width, picture.height)
        });
        let id = self.id();
        // In the ticks that the project counts the media in, as they are.
        let duration = media.duration.map_or_else(
            || "0s".to_owned(),
            |time| {
                if time.scale <= 1 {
                    format!("{}s", time.ticks)
                } else {
                    format!("{}/{}s", time.ticks, time.scale)
                }
            },
        );
        let mut asset = Element::new("asset")
            .with("id", id.clone())
            .with("name", media.name.clone())
            .with("start", self.begins(media).text())
            .with("duration", duration);
        if let Some(format) = format {
            asset = asset.with("hasVideo", "1").with("format", format);
        }
        if let Some(sound) = media.audio {
            asset = asset
                .with("hasAudio", "1")
                .with("audioSources", "1")
                .with("audioChannels", sound.channels.to_string())
                .with("audioRate", sound.rate.to_string());
        }
        // A file of another editor is named as that editor named it.
        let url = if media.path.contains("://") || media.path.starts_with("file:") {
            media.path.clone()
        } else {
            file_url(&media.path)
        };
        asset = asset.child(
            Element::new("media-rep")
                .with("kind", "original-media")
                .with("src", url),
        );
        if let Some(reel) = &media.reel {
            asset = asset.child(
                Element::new("metadata").child(
                    Element::new("md")
                        .with("key", REEL_KEY)
                        .with("value", reel.clone()),
                ),
            );
        }
        self.resources.push(asset);
        self.assets.insert(media.id.as_str(), id.clone());
        id
    }

    /// The `media` of the multicam clip `source`, written once however many clips are cut from
    /// it: a `multicam` of its format and the timecode that it starts at, with an `mc-angle` for
    /// each angle, whose storyline is the clips of the track of picture of the angle, from its
    /// first frame at that timecode, with those of its track of sound connected to its first
    /// item, and a gap where the one ends before the other.
    fn multicam(&mut self, source: &'a Multicam) -> String {
        if let Some(id) = self.multicams.get(source.id.as_str()) {
            return id.clone();
        }
        // Its clips are written as those of its own timeline, of its own rate and media.
        let outer = self.timeline;
        let inner = &source.timeline;
        self.timeline = inner;
        let rate = inner.rate;
        let begins = Seconds::of_frames(inner.start, rate);
        let format = self.format(Some(rate), inner.width, inner.height);
        let track_of =
            |id: Option<&str>| id.and_then(|id| inner.tracks.iter().find(|track| track.id == id));
        let mut multicam = Element::new("multicam")
            .with("format", format)
            .with("tcStart", begins.text())
            .with("tcFormat", if inner.drop_frame { "DF" } else { "NDF" });
        for angle in &source.angles {
            let (picture, sound) = (
                track_of(angle.video.as_deref()),
                track_of(angle.audio.as_deref()),
            );
            let whole = picture
                .iter()
                .chain(sound.iter())
                .map(|track| track.length())
                .max()
                .unwrap_or(0);
            let mut primary = match picture {
                Some(picture) => self.row(picture, begins, false),
                None => vec![],
            };
            let ends = picture.map_or(0, Track::length);
            if whole > ends {
                let offset = begins.plus(Seconds::of_frames(ends, rate));
                primary.push(Slot::Spot(gap_spot(ends, whole - ends, offset, rate)));
            }
            if let Some(sound) = sound {
                let parts = self.row(sound, Seconds::ZERO, true);
                if let (false, Some(Slot::Spot(first))) = (parts.is_empty(), primary.first_mut()) {
                    let mut storyline = Element::new("spine")
                        .with("lane", "-1")
                        .with("offset", first.start.text());
                    for part in parts {
                        storyline.children.push(match part {
                            Slot::Spot(spot) => spot.finished(),
                            Slot::Join(join) => join,
                        });
                    }
                    first.anchored.push(storyline);
                }
            }
            let mut written = Element::new("mc-angle")
                .with("name", angle.name.clone())
                .with("angleID", angle.id.clone());
            for part in primary {
                written.children.push(match part {
                    Slot::Spot(spot) => spot.finished(),
                    Slot::Join(join) => join,
                });
            }
            multicam.children.push(written);
        }
        self.timeline = outer;
        let id = self.id();
        self.resources.push(
            Element::new("media")
                .with("id", id.clone())
                .with("name", source.name.clone())
                .child(multicam),
        );
        self.multicams.insert(source.id.as_str(), id.clone());
        id
    }

    /// A text and the style that it is drawn in, the two elements that a title and a caption
    /// have.
    fn text(&mut self, text: &str) -> [Element; 2] {
        self.styles += 1;
        let style = format!("ts{}", self.styles);
        let said = Element {
            text: Some(text.to_owned()),
            ..Element::new("text-style").with("ref", style.clone())
        };
        let drawn = Element::new("text-style")
            .with("font", "Helvetica")
            .with("fontSize", "72")
            .with("fontColor", "1 1 1 1")
            .with("alignment", "center");
        [
            Element {
                tight: true,
                ..Element::new("text").child(said)
            },
            Element::new("text-style-def")
                .with("id", style)
                .child(drawn),
        ]
    }

    /// What is written of the picture of a clip: how it is cut, where it is put, and how it
    /// is laid over what is below it, in the order of the DTD.
    #[allow(
        clippy::too_many_lines,
        clippy::single_match_else,
        reason = "the settings of a picture, one after another, each with its keys or without"
    )]
    fn picture(&mut self, clip: &Clip, place: &Place, local: Local) -> Vec<Element> {
        let mut written = vec![];
        if let Some(crop) = &clip.crop {
            let sides = [&crop.left, &crop.right, &crop.top, &crop.bottom];
            if sides.iter().any(|side| !side.keys.is_empty()) {
                let reason = "the keys of its crop are not written: it is cut as at its first \
                              frame";
                self.note(NoteKind::Crop, place, reason);
            }
            if crop.softness.value != 0.0 || !crop.softness.keys.is_empty() {
                self.note(
                    NoteKind::Crop,
                    place,
                    "the softness of its crop is not written",
                );
            }
            let hundredths = |side: &Keyed| number(side.value * 100.0);
            written.push(
                Element::new("adjust-crop").with("mode", "trim").child(
                    Element::new("trim-rect")
                        .with("left", hundredths(&crop.left))
                        .with("right", hundredths(&crop.right))
                        .with("top", hundredths(&crop.top))
                        .with("bottom", hundredths(&crop.bottom)),
                ),
            );
        }
        // The keys of a setting, where the clip tells the places of its source in a time
        // of its own; none where it has none, or does not.
        let keyed = |settings: &[&Keyed]| -> Option<Vec<(Seconds, Seconds)>> {
            let places = key_places(settings);
            if places.is_empty() {
                return None;
            }
            places
                .into_iter()
                .map(|place| Some((place, local.of(place)?)))
                .collect()
        };
        let mut unkeyed = false;
        if let Some(transform) = &clip.transform {
            // Final Cut counts a place in hundredths of the height of the picture, to the
            // right and up, and a turn anticlockwise.
            let wide = f64::from(self.timeline.width) / f64::from(self.timeline.height.max(1));
            let place_of =
                |x: f64, y: f64| format!("{} {}", number(x * wide * 100.0), number(-y * 100.0));
            let size_of = |scale: f64| format!("{0} {0}", number(scale));
            let mut adjust = Element::new("adjust-transform");
            let mut params = vec![];
            let moved = [&transform.x, &transform.y];
            let has_keys = |settings: &[&Keyed]| settings.iter().any(|s| !s.keys.is_empty());
            match keyed(&moved) {
                Some(keys) => params.push(keyed_param(
                    "position",
                    keys.into_iter()
                        .map(|(place, time)| {
                            let x = value_at(&transform.x, place);
                            let y = value_at(&transform.y, place);
                            (time, place_of(x, y))
                        })
                        .collect(),
                )),
                None => {
                    unkeyed |= has_keys(&moved);
                    adjust =
                        adjust.with("position", place_of(transform.x.value, transform.y.value));
                }
            }
            match keyed(&[&transform.scale]) {
                Some(keys) => params.push(keyed_param(
                    "scale",
                    keys.into_iter()
                        .map(|(place, time)| (time, size_of(value_at(&transform.scale, place))))
                        .collect(),
                )),
                None => {
                    unkeyed |= has_keys(&[&transform.scale]);
                    adjust = adjust.with("scale", size_of(transform.scale.value));
                }
            }
            match keyed(&[&transform.rotation]) {
                Some(keys) => params.push(keyed_param(
                    "rotation",
                    keys.into_iter()
                        .map(|(place, time)| (time, number(-value_at(&transform.rotation, place))))
                        .collect(),
                )),
                None => {
                    unkeyed |= has_keys(&[&transform.rotation]);
                    adjust = adjust.with("rotation", number(-transform.rotation.value));
                }
            }
            adjust.children = params;
            written.push(adjust);
        }
        let opacity = clip.transform.as_ref().map(|transform| &transform.opacity);
        let faded = opacity.filter(|opacity| {
            (opacity.value - 1.0).abs() > f64::EPSILON || !opacity.keys.is_empty()
        });
        let mode = clip.composite.as_deref().and_then(|named| {
            let found = BLEND_MODES.iter().find(|(name, _)| *name == named);
            if found.is_none() {
                let reason = format!(
                    "the composite mode {named} is none of Final Cut's: the clip is laid over \
                     what is below it as it is"
                );
                self.note(NoteKind::Composite, place, &reason);
            }
            found.map(|(_, number)| *number)
        });
        if faded.is_some() || mode.is_some() {
            let mut adjust = Element::new("adjust-blend");
            if let Some(opacity) = faded {
                match keyed(&[opacity]) {
                    Some(keys) => adjust.children.push(keyed_param(
                        "amount",
                        keys.into_iter()
                            .map(|(place, time)| (time, number(value_at(opacity, place))))
                            .collect(),
                    )),
                    None => {
                        unkeyed |= !opacity.keys.is_empty();
                        adjust = adjust.with("amount", number(opacity.value));
                    }
                }
            }
            if let Some(mode) = mode {
                adjust = adjust.with("mode", mode.to_string());
            }
            written.push(adjust);
        }
        if unkeyed {
            let reason = "the keys of where its picture is put are not written, since the clip \
                          does not play at one speed: it is put as at its first frame";
            self.note(NoteKind::Transform, place, reason);
        }
        written
    }

    /// What is written of the sound of a clip: its level.
    #[allow(
        clippy::single_match_else,
        reason = "its level with its keys or without, as the settings of the picture are written"
    )]
    fn sound(&mut self, clip: &Clip, place: &Place, local: Local) -> Vec<Element> {
        let mut written = vec![];
        if clip.pan.is_some() {
            self.note(
                NoteKind::ClipSound,
                place,
                "the pan of its sound is not written",
            );
        }
        let Some(level) = &clip.level else {
            return written;
        };
        let decibels = |value: f64| format!("{}dB", number(value));
        let places = key_places(&[level]);
        let keys: Option<Vec<(Seconds, String)>> = places
            .iter()
            .map(|place| Some((local.of(*place)?, decibels(value_at(level, *place)))))
            .collect();
        let mut adjust = Element::new("adjust-volume");
        match keys.filter(|keys| !keys.is_empty()) {
            Some(keys) => adjust.children.push(keyed_param("amount", keys)),
            None => {
                if !level.keys.is_empty() {
                    let reason = "the keys of its level are not written, since the clip does \
                                  not play at one speed: it is as loud as at its first frame";
                    self.note(NoteKind::ClipSound, place, reason);
                }
                adjust = adjust.with("amount", decibels(level.value));
            }
        }
        written.push(adjust);
        written
    }

    /// A clip of a track as an item of a storyline, from frame `at`, written at `offset`.
    #[allow(
        clippy::too_many_lines,
        reason = "what a clip shows, how it is timed, and what is set on it"
    )]
    fn clip(&mut self, track: &Track, clip: &Clip, at: i64, offset: Seconds, sound: bool) -> Spot {
        let timeline = self.timeline;
        let rate = timeline.rate;
        let frame = frame_of(rate);
        let lasts = Seconds::of_frames(clip.length, rate);
        let place = Place::Item {
            track: track.id.clone(),
            item: clip.id.clone(),
        };
        // The angles that a multicam clip is seen and heard as, after what is set on it.
        let mut sources: Vec<Element> = vec![];
        let of_multicam = matches!(clip.content, Content::Multicam { .. });
        let (mut element, start, local) = match &clip.content {
            Content::Media { media, range } => {
                let Some(source) = timeline.media.iter().find(|m| m.id == *media) else {
                    let reason = "its media is not among the media of the timeline: it is \
                                  written as a gap";
                    self.note(NoteKind::Offline, &place, reason);
                    return gap_spot(at, clip.length, offset, rate);
                };
                let asset = self.asset(source);
                let begins = self.begins(source);
                let whole = source.duration.map(Seconds::of_time);
                let timed = timed(&clip.timing, range, begins, whole, lasts, frame);
                let mut element = Element::new("asset-clip")
                    .with("ref", asset)
                    .with("offset", offset.text())
                    .with("name", clip.name.clone())
                    .with("start", timed.start.text())
                    .with("duration", lasts.text())
                    .with("tcFormat", if timeline.drop_frame { "DF" } else { "NDF" })
                    .with("srcEnable", if sound { "audio" } else { "video" });
                if sound {
                    element = element.with("audioRole", "dialogue");
                }
                // Media of another rate plays in its own time, as the project plays it.
                let pictures = source.video.filter(|picture| !picture.still);
                let named = pictures.filter(|p| p.rate != rate).and_then(|picture| {
                    NAMED_RATES
                        .iter()
                        .find(|(num, den, _)| (*num, *den) == (picture.rate.num, picture.rate.den))
                });
                if let (false, Some((_, _, name))) = (sound, named) {
                    element = element.child(
                        Element::new("conform-rate")
                            .with("scaleEnabled", "0")
                            .with("srcFrameRate", *name),
                    );
                }
                if let Some(map) = timed.map {
                    element = element.child(map);
                }
                if matches!(clip.timing, Timing::Variable(_)) {
                    let reason = "its speed changes on the way: it is written as straight lines \
                                  from one speed point to the next";
                    self.note(NoteKind::SpeedPoints, &place, reason);
                }
                (
                    element,
                    timed.start,
                    if source.video.is_some_and(|v| v.still) {
                        Local::Own(timed.start)
                    } else {
                        timed.local
                    },
                )
            }
            Content::Multicam {
                multicam,
                range,
                video,
                audio,
            } => {
                let Some(source) = timeline.multicams.iter().find(|m| m.id == *multicam) else {
                    let reason = "its multicam clip is not among those of the timeline: it is \
                                  written as a gap";
                    self.note(NoteKind::Nested, &place, reason);
                    return gap_spot(at, clip.length, offset, rate);
                };
                let media = self.multicam(source);
                let inner = &source.timeline;
                // Its time is that of the multicam clip, from the timecode that it starts at.
                let begins = Seconds::of_frames(inner.start, inner.rate);
                let whole = inner
                    .tracks
                    .iter()
                    .map(Track::length)
                    .max()
                    .map(|frames| Seconds::of_frames(frames, inner.rate));
                let timed = timed(&clip.timing, range, begins, whole, lasts, frame);
                let mut element = Element::new("mc-clip")
                    .with("ref", media)
                    .with("offset", offset.text())
                    .with("name", clip.name.clone())
                    .with("start", timed.start.text())
                    .with("duration", lasts.text())
                    .with("srcEnable", if sound { "audio" } else { "video" });
                // A multicam clip of another rate plays in its own time, as media does.
                let named = NAMED_RATES.iter().find(|(num, den, _)| {
                    inner.rate != rate && (*num, *den) == (inner.rate.num, inner.rate.den)
                });
                if let (false, Some((_, _, name))) = (sound, named) {
                    element = element.child(
                        Element::new("conform-rate")
                            .with("scaleEnabled", "0")
                            .with("srcFrameRate", *name),
                    );
                }
                if let Some(map) = timed.map {
                    element = element.child(map);
                }
                if matches!(clip.timing, Timing::Variable(_)) {
                    let reason = "its speed changes on the way: it is written as straight lines \
                                  from one speed point to the next";
                    self.note(NoteKind::SpeedPoints, &place, reason);
                }
                sources = mc_sources(video.as_deref(), audio.as_deref());
                // Its keys count its own frames, from its first.
                (element, timed.start, Local::Own(timed.start))
            }
            Content::Title { text } | Content::Subtitle { text } if !sound => {
                let effect = self.effect("Basic Title", TITLE_UID);
                let mut element = Element::new("title")
                    .with("ref", effect)
                    .with("offset", offset.text())
                    .with("name", clip.name.clone())
                    .with("start", HOUR.text())
                    .with("duration", lasts.text());
                element.children.extend(self.text(text));
                (element, HOUR, Local::Own(HOUR))
            }
            _ => {
                let reason = "Final Cut has no clip of a colour, and no title on a track of \
                              sound: it is written as a gap";
                self.note(NoteKind::Generator, &place, reason);
                return gap_spot(at, clip.length, offset, rate);
            }
        };
        if !(clip.enabled && track.enabled) {
            element = element.with("enabled", "0");
        }
        let adjusted = if sound {
            self.sound(clip, &place, local)
        } else if of_multicam {
            if clip.transform.is_some() || clip.crop.is_some() || clip.composite.is_some() {
                let reason = "where the picture of the multicam clip is put, how it is cut and \
                              how it is laid over what is below it are not written: FCPXML sets \
                              them on its angles";
                self.note(NoteKind::Transform, &place, reason);
            }
            vec![]
        } else {
            self.picture(clip, &place, local)
        };
        element.children.extend(adjusted);
        element.children.extend(sources);
        // A marker of a clip lies so far after its first frame, in the time of its own.
        let markers = clip
            .markers
            .iter()
            .map(|marker| {
                let at = start.plus(Seconds::of_frames(marker.at, rate));
                let lasts = Seconds::of_frames(marker.length.max(1), rate);
                let mut element = Element::new("marker")
                    .with("start", at.text())
                    .with("duration", lasts.text())
                    .with("value", marker.name.clone());
                if !marker.note.is_empty() {
                    element = element.with("note", marker.note.clone());
                }
                element
            })
            .collect();
        Spot {
            at,
            length: clip.length,
            start,
            element,
            anchored: vec![],
            markers,
        }
    }

    /// A transition of `track` over the cut at frame `cut`, the first frame of the storyline
    /// being written at `base`.
    fn transition(
        &mut self,
        track: &Track,
        transition: &Transition,
        cut: i64,
        base: Seconds,
        sound: bool,
    ) -> Element {
        let rate = self.timeline.rate;
        let offset = base.plus(Seconds::of_frames(cut - transition.before, rate));
        let lasts = Seconds::of_frames(transition.length(), rate);
        let name = match (sound, transition.kind) {
            (true, _) => "Audio Crossfade",
            (false, TransitionKind::DipToBlack) => "Dip to Black",
            (false, TransitionKind::DipToWhite) => "Dip to White",
            (false, _) => "Cross Dissolve",
        };
        if !sound && name != "Cross Dissolve" {
            let place = Place::Item {
                track: track.id.clone(),
                item: transition.id.clone(),
            };
            let reason = format!("the transition is written as a Cross Dissolve named {name}");
            self.note(NoteKind::Transition, &place, &reason);
        }
        let filter = if sound {
            let effect = self.effect("Audio Crossfade", CROSSFADE_UID);
            Element::new("filter-audio")
                .with("ref", effect)
                .with("name", "Audio Crossfade")
        } else {
            let effect = self.effect("Cross Dissolve", DISSOLVE_UID);
            Element::new("filter-video")
                .with("ref", effect)
                .with("name", "Cross Dissolve")
        };
        Element::new("transition")
            .with("name", name)
            .with("offset", offset.text())
            .with("duration", lasts.text())
            .child(filter)
    }

    /// The items of `track` as those of a storyline whose first frame is written at `base`.
    fn row(&mut self, track: &Track, base: Seconds, sound: bool) -> Vec<Slot> {
        let rate = self.timeline.rate;
        let mut parts = vec![];
        for (at, item) in track.placed() {
            let offset = base.plus(Seconds::of_frames(at, rate));
            match item {
                Item::Gap(gap) if gap.length <= 0 => {}
                Item::Gap(gap) => parts.push(Slot::Spot(gap_spot(at, gap.length, offset, rate))),
                Item::Clip(clip) => {
                    parts.push(Slot::Spot(self.clip(track, clip, at, offset, sound)));
                }
                Item::Transition(transition) => {
                    parts.push(Slot::Join(
                        self.transition(track, transition, at, base, sound),
                    ));
                }
            }
        }
        parts
    }

    /// The sequence of the timeline: its primary storyline, with everything else connected
    /// to it.
    #[allow(
        clippy::too_many_lines,
        reason = "the storylines, the captions and the markers of a timeline, one after another"
    )]
    fn sequence(&mut self) -> Element {
        let timeline = self.timeline;
        let rate = timeline.rate;
        let begins = Seconds::of_frames(timeline.start, rate);
        let of = |kind: TrackKind| {
            timeline
                .tracks
                .iter()
                .filter(move |track| track.kind == kind)
        };
        let pictures: Vec<&Track> = of(TrackKind::Video).collect();
        // As far as anything of the timeline goes: its tracks, and its markers.
        let furthest = timeline.markers.iter().map(|marker| marker.at + 1).max();
        let whole = timeline
            .tracks
            .iter()
            .map(Track::length)
            .chain(furthest)
            .max()
            .unwrap_or(0);
        let mut primary = match pictures.first() {
            Some(first) => self.row(first, begins, false),
            None => vec![],
        };
        let ends = pictures.first().map_or(0, |first| first.length());
        if whole > ends {
            let offset = begins.plus(Seconds::of_frames(ends, rate));
            primary.push(Slot::Spot(gap_spot(ends, whole - ends, offset, rate)));
        }
        // The item of the primary storyline that lies at a frame: the last, beyond them all.
        let lying_at = |primary: &[Slot], frame: i64| {
            let lying = primary
                .iter()
                .enumerate()
                .filter_map(|(index, part)| match part {
                    Slot::Spot(spot) => Some((index, spot.at, spot.length)),
                    Slot::Join(_) => None,
                });
            let mut nearest = None;
            for (index, at, length) in lying {
                nearest = Some(index);
                if frame < at + length {
                    break;
                }
            }
            nearest
        };
        // Every other track of picture and every track of sound is a storyline of its own,
        // connected where the timeline begins.
        let above = pictures
            .iter()
            .skip(1)
            .zip(1_i64..)
            .map(|(track, lane)| (*track, lane, false));
        let below = of(TrackKind::Audio)
            .zip(1_i64..)
            .map(|(track, lane)| (track, -lane, true));
        let others: Vec<(&Track, i64, bool)> = above.chain(below).collect();
        for (track, lane, sound) in others {
            let parts = self.row(track, Seconds::ZERO, sound);
            if parts.is_empty() {
                continue;
            }
            let Some(Slot::Spot(first)) = primary.first_mut() else {
                continue;
            };
            let mut storyline = Element::new("spine")
                .with("lane", lane.to_string())
                .with("offset", first.start.text());
            for part in parts {
                storyline.children.push(match part {
                    Slot::Spot(spot) => spot.finished(),
                    Slot::Join(join) => join,
                });
            }
            first.anchored.push(storyline);
        }
        // Subtitles are captions, each connected to the item that lies where it begins.
        let highest = i64::try_from(pictures.len()).unwrap_or(1).max(1);
        for (track, lane) in of(TrackKind::Subtitle).zip(highest..) {
            let language =
                if track.language.is_empty() {
                    self.note(NoteKind::Subtitle, &Place::Track(track.id.clone()),
                    "The subtitle language is unspecified. English is used for the caption role.");
                    "en"
                } else {
                    track.language.as_str()
                };
            for (at, item) in track.placed() {
                let Item::Clip(cue) = item else {
                    continue;
                };
                let said = match &cue.content {
                    Content::Subtitle { text } | Content::Title { text } => text.as_str(),
                    _ => cue.name.as_str(),
                };
                let Some(index) = lying_at(&primary, at) else {
                    continue;
                };
                let text = self.text(said);
                let Some(Slot::Spot(spot)) = primary.get_mut(index) else {
                    continue;
                };
                let offset = spot.start.plus(Seconds::of_frames(at - spot.at, rate));
                let mut caption = Element::new("caption")
                    .with("lane", lane.to_string())
                    .with("offset", offset.text())
                    .with("name", cue.name.clone())
                    .with("start", HOUR.text())
                    .with("duration", Seconds::of_frames(cue.length, rate).text())
                    .with("role", format!("Subtitles?captionFormat=ITT.{language}"));
                if !(track.enabled && cue.enabled) {
                    caption = caption.with("enabled", "0");
                }
                caption.children.extend(text);
                spot.anchored.push(caption);
            }
        }
        // Final Cut has no markers of a timeline: they are chapter markers of the item that
        // lies at their frame.
        for marker in &timeline.markers {
            let Some(index) = lying_at(&primary, marker.at) else {
                continue;
            };
            let Some(Slot::Spot(spot)) = primary.get_mut(index) else {
                continue;
            };
            let at = spot
                .start
                .plus(Seconds::of_frames(marker.at - spot.at, rate));
            let mut chapter = Element::new("chapter-marker")
                .with("start", at.text())
                .with(
                    "duration",
                    Seconds::of_frames(marker.length.max(1), rate).text(),
                )
                .with("value", marker.name.clone());
            if !marker.note.is_empty() {
                chapter = chapter.with("note", marker.note.clone());
            }
            spot.markers.push(chapter);
        }
        let has_colours = |clip: &Clip| clip.markers.iter().any(|marker| !marker.color.is_empty());
        let coloured = timeline
            .markers
            .iter()
            .any(|marker| !marker.color.is_empty())
            || timeline
                .tracks
                .iter()
                .flat_map(|track| &track.items)
                .any(|item| matches!(item, Item::Clip(clip) if has_colours(clip)));
        if !timeline.markers.is_empty() {
            let reason = "Final Cut has no markers of a timeline: they are written as chapter \
                          markers of the items that lie at their frames";
            self.note(NoteKind::Marker, &Place::Timeline, reason);
        }
        if coloured {
            let reason = "the colours of markers are not written: Final Cut has none";
            self.note(NoteKind::Marker, &Place::Timeline, reason);
        }
        let mut spine = Element::new("spine");
        for part in primary {
            spine.children.push(match part {
                Slot::Spot(spot) => spot.finished(),
                Slot::Join(join) => join,
            });
        }
        let sound = match timeline.sample_rate {
            44100 => "44.1k",
            96000 => "96k",
            _ => "48k",
        };
        let format = self.format(Some(rate), timeline.width, timeline.height);
        Element::new("sequence")
            .with("format", format)
            .with("duration", Seconds::of_frames(whole, rate).text())
            .with("tcStart", begins.text())
            .with("tcFormat", if timeline.drop_frame { "DF" } else { "NDF" })
            .with("audioLayout", "stereo")
            .with("audioRate", sound)
            .child(spine)
    }
}

/// The comment that carries `timeline` as the studio keeps it: what [`crate::otio`] writes
/// of it, with no two hyphens together, which a comment may not have. They are only ever
/// within a text of the JSON, where the second is written as the escape of a hyphen.
fn own_comment(timeline: &Timeline) -> String {
    let kept = otio::export(timeline).text.replace("--", "-\\u002d");
    format!("<!--{OWN}{} -->", kept.trim_end())
}

/// `text`, a file as this version writes it, as an older version wrote the same timeline: its
/// comment begins with [`FORMER_OWN`], and the timeline in it has what only the studio reads under
/// the key of that version (`otio::FORMER_OWN`). In the JSON of the comment the key is the only
/// text that is `"clavilux":`, since a quote within a text of the JSON is written `\"`.
fn as_written_before(text: &str) -> String {
    let start = format!("<!--{OWN}");
    let Some(at) = text.rfind(&start) else {
        return text.to_owned();
    };
    let (body, comment) = text.split_at(at);
    let comment = comment
        .replacen(&start, &format!("<!--{FORMER_OWN}"), 1)
        .replace(
            &format!("\"{}\":", otio::OWN),
            &format!("\"{}\":", otio::FORMER_OWN),
        );
    format!("{body}{comment}")
}

/// `timeline` as the text of an `.fcpxml` file, or of the `Info.fcpxml` of an `.fcpxmld`,
/// with what the file does not carry for other programs.
#[must_use]
pub fn export(timeline: &Timeline) -> Exported {
    let mut writer = Writer {
        timeline,
        notes: vec![],
        resources: vec![],
        formats: vec![],
        assets: BTreeMap::new(),
        effects: BTreeMap::new(),
        styles: 0,
        multicams: BTreeMap::new(),
    };
    // The format of the timeline is the first resource.
    writer.format(Some(timeline.rate), timeline.width, timeline.height);
    let sequence = writer.sequence();
    let mut resources = Element::new("resources");
    resources.children = std::mem::take(&mut writer.resources);
    let library = Element::new("library").child(
        Element::new("event")
            .with("name", timeline.name.clone())
            .child(
                Element::new("project")
                    .with("name", timeline.name.clone())
                    .child(sequence),
            ),
    );
    let mut text = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE fcpxml>\n");
    let _ = writeln!(text, "<fcpxml version=\"{VERSION}\">");
    resources.write(&mut text, 1);
    library.write(&mut text, 1);
    if timeline.multicams.is_empty() {
        let _ = writeln!(text, "    {}", own_comment(timeline));
    } else {
        writer.notes.push(Note {
            kind: NoteKind::Nested,
            place: Place::Timeline,
            reason: "the timeline as the studio keeps it is not carried beside its multicam \
                     clips: the file is read back by its elements"
                .to_owned(),
        });
    }
    text.push_str("</fcpxml>\n");
    Exported {
        text,
        notes: writer.notes,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use clavilux_model::Time;

    use super::*;
    use crate::from_model;
    use crate::ir::{KeyPoint, Marker, Transform};

    mod multicam;

    /// A node of a file that was written.
    type Node<'a> = roxmltree::Node<'a, 'a>;

    /// The timeline of the project that has every kind of thing of a cut, from
    /// `01:00:00:00` at 25 frames a second.
    pub(crate) fn cut() -> Timeline {
        from_model::tests::starting(&from_model::tests::cut(), 90000, false)
    }

    fn parsed(text: &str) -> roxmltree::Document<'_> {
        clavilux_model::xml::check(text).expect("the XML written by the studio passes the scan");
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..roxmltree::ParsingOptions::default()
        };
        roxmltree::Document::parse_with_options(text, options).unwrap()
    }

    /// The first element of the file named `name`, in the order of the file.
    fn first<'a>(document: &'a roxmltree::Document<'_>, name: &str) -> Node<'a> {
        document
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == name)
            .unwrap()
    }

    /// The children of `node` that are elements.
    fn elements(node: Node<'_>) -> Vec<Node<'_>> {
        node.children()
            .filter(roxmltree::Node::is_element)
            .collect()
    }

    /// The children of `node` named `name`.
    fn named<'a>(node: Node<'a>, name: &str) -> Vec<Node<'a>> {
        elements(node)
            .into_iter()
            .filter(|child| child.tag_name().name() == name)
            .collect()
    }

    fn names<'a>(nodes: &[Node<'a>]) -> Vec<&'a str> {
        nodes.iter().map(|node| node.tag_name().name()).collect()
    }

    /// What the attributes `attributes` of `node` say, in their order: empty for one that it
    /// has not.
    fn said<'a>(node: Node<'a>, attributes: &[&str]) -> Vec<&'a str> {
        attributes
            .iter()
            .map(|name| node.attribute(*name).unwrap_or(""))
            .collect()
    }

    /// The points of the `timeMap` of `node`: the time and the value of each.
    fn map_of(node: Node<'_>) -> Vec<(&str, &str)> {
        named(node, "timeMap")
            .into_iter()
            .flat_map(|map| named(map, "timept"))
            .map(|point| {
                (
                    point.attribute("time").unwrap(),
                    point.attribute("value").unwrap(),
                )
            })
            .collect()
    }

    /// The keys of the `param` of `adjust` named `name`: the time and the value of each.
    fn keys_of<'a>(adjust: Node<'a>, name: &str) -> Vec<(&'a str, &'a str)> {
        named(adjust, "param")
            .into_iter()
            .filter(|param| param.attribute("name") == Some(name))
            .flat_map(|param| named(param, "keyframeAnimation"))
            .flat_map(|animation| named(animation, "keyframe"))
            .map(|key| {
                (
                    key.attribute("time").unwrap(),
                    key.attribute("value").unwrap(),
                )
            })
            .collect()
    }

    fn clip_mut<'a>(timeline: &'a mut Timeline, id: &str) -> &'a mut Clip {
        timeline
            .tracks
            .iter_mut()
            .flat_map(|track| &mut track.items)
            .find_map(|item| match item {
                Item::Clip(clip) if clip.id == id => Some(&mut **clip),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn a_time_is_a_whole_count_of_a_part_of_a_second() {
        let ntsc = Rate {
            num: 30000,
            den: 1001,
        };
        let pal = Rate { num: 25, den: 1 };
        assert_eq!(Seconds::of_frames(1, ntsc).text(), "1001/30000s");
        assert_eq!(Seconds::of_frames(108_000, ntsc).text(), "18018/5s");
        assert_eq!(Seconds::of_frames(90000, pal).text(), "3600s");
        assert_eq!(frame_of(pal).text(), "1/25s");
        // It is kept in its lowest terms, and read from any.
        assert_eq!(Seconds::new(100, 2500), Seconds::new(1, 25));
        assert_eq!(Seconds::parse("100/2500s"), Some(Seconds::new(1, 25)));
        assert_eq!(Seconds::written("100/2500s"), Some((100, 2500)));
        assert_eq!(Seconds::parse(" 3600s "), Some(Seconds::new(3600, 1)));
        assert_eq!(Seconds::parse("12"), Some(Seconds::new(12, 1)));
        assert_eq!(Seconds::parse("-3/2s"), Some(Seconds::new(-3, 2)));
        // A decimal number is no FCPXML, and is read as the count that it says.
        assert_eq!(Seconds::parse("2.5s"), Some(Seconds::new(5, 2)));
        assert_eq!(Seconds::parse("-0.25s"), Some(Seconds::new(-1, 4)));
        for wrong in ["", "s", "a/2s", "1/0s", "1/-2s", "1.s", "1.x5s"] {
            assert_eq!(Seconds::parse(wrong), None, "{wrong:?}");
        }
        // Frames to the nearest, and ticks rounded down.
        assert_eq!(Seconds::new(3600, 1).frames(pal), 90000);
        assert_eq!(Seconds::new(3600, 1).frames(ntsc), 107_892);
        assert_eq!(Seconds::new(18018, 5).frames(ntsc), 108_000);
        assert_eq!(Seconds::new(-1, 50).frames(pal), 0);
        assert_eq!(Seconds::new(-3, 50).frames(pal), -1);
        assert_eq!(Seconds::new(1, 3).ticks(15360), 5120);
        assert_eq!(Seconds::new(-1, 3).ticks(2), -1);
        let time = Seconds::new(8, 5).time(None);
        assert_eq!((time.ticks, time.scale), (8, 5));
        let time = Seconds::new(8, 5).time(Some(15360));
        assert_eq!((time.ticks, time.scale), (24576, 15360));
        // And counted with exactly.
        let third = Seconds::new(1, 3);
        assert_eq!(third.plus(third).plus(third), Seconds::new(1, 1));
        assert_eq!(third.minus(Seconds::new(1, 2)), Seconds::new(-1, 6));
        assert_eq!(third.times(Seconds::new(3, 4)), Seconds::new(1, 4));
        assert_eq!(third.over(Seconds::new(2, 3)), Some(Seconds::new(1, 2)));
        assert_eq!(third.over(Seconds::ZERO), None);
        assert!(third < Seconds::new(1, 2) && Seconds::new(-1, 2) < third);
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn a_cut_is_a_primary_storyline_with_its_other_tracks_connected_to_it() {
        let exported = export(&cut());
        assert!(exported.text.starts_with(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE fcpxml>\n<fcpxml version=\"1.10\">\n"
        ));
        let document = parsed(&exported.text);
        // The format of the timeline is the first resource, and that of its media too.
        let resources = elements(first(&document, "resources"));
        assert_eq!(
            names(&resources),
            ["format", "asset", "effect", "effect", "effect"]
        );
        assert_eq!(
            said(resources[0], &["id", "frameDuration", "width", "height"]),
            ["r1", "1/25s", "1920", "1080"]
        );
        let asset = resources[1];
        assert_eq!(
            said(
                asset,
                &["id", "name", "start", "duration", "hasVideo", "format", "hasAudio"]
            ),
            ["r2", "talk.mp4", "0s", "153600/15360s", "1", "r1", "1"]
        );
        assert_eq!(
            said(asset, &["audioSources", "audioChannels", "audioRate"]),
            ["1", "2", "48000"]
        );
        assert_eq!(
            said(elements(asset)[0], &["kind", "src"]),
            ["original-media", "file:///C:/media/talk.mp4"]
        );
        assert_eq!(
            said(resources[2], &["name", "uid"]),
            ["Cross Dissolve", DISSOLVE_UID]
        );
        let sequence = first(&document, "sequence");
        assert_eq!(
            said(
                sequence,
                &["format", "duration", "tcStart", "tcFormat", "audioRate"]
            ),
            ["r1", "44/5s", "3600s", "NDF", "48k"]
        );
        // The first track of picture is the primary storyline, from the timecode that the
        // timeline starts at.
        let spine = elements(first(&document, "spine"));
        assert_eq!(
            names(&spine),
            [
                "gap",
                "asset-clip",
                "transition",
                "asset-clip",
                "gap",
                "title",
                "asset-clip",
                "asset-clip",
                "asset-clip",
            ]
        );
        let lies = ["offset", "start", "duration"];
        assert_eq!(said(spine[0], &lies), ["3600s", "3600s", "2/5s"]);
        assert_eq!(said(spine[1], &lies), ["18002/5s", "0s", "8/5s"]);
        assert_eq!(
            said(spine[1], &["ref", "name", "tcFormat", "srcEnable"]),
            ["r2", "talk.mp4", "NDF", "video"]
        );
        assert_eq!(map_of(spine[1]).len(), 0);
        // A dissolve of five frames each side of the cut at frame 50.
        assert_eq!(
            said(spine[2], &["name", "offset", "duration"]),
            ["Cross Dissolve", "18009/5s", "2/5s"]
        );
        assert_eq!(names(&elements(spine[2])), ["filter-video"]);
        // Twice as fast: the ten seconds of the file in five, from one second of them.
        assert_eq!(said(spine[3], &lies), ["3602s", "1s", "1s"]);
        assert_eq!(map_of(spine[3]), [("0s", "0s"), ("5s", "10s")]);
        assert_eq!(said(spine[4], &lies), ["3603s", "3600s", "1/5s"]);
        // The title, with its text as it is.
        assert_eq!(
            said(spine[5], &["name", "offset", "start", "duration"]),
            ["The Talk", "18016/5s", "3600s", "4/5s"]
        );
        let text = named(spine[5], "text")[0];
        assert_eq!(elements(text)[0].text(), Some("\nThe Talk\nA film"));
        // Backward: the file from its end, the clip a frame after where its range ends.
        assert_eq!(said(spine[6], &lies), ["3604s", "101/25s", "2s"]);
        assert_eq!(map_of(spine[6]), [("0s", "10s"), ("10s", "0s")]);
        // A freeze frame holds one place.
        assert_eq!(said(spine[7], &lies), ["3606s", "0s", "6/5s"]);
        assert_eq!(map_of(spine[7]), [("0s", "6s"), ("6/5s", "6s")]);
        // Speed points: 20 frames as the source is, and 20 at three times its speed.
        assert_eq!(said(spine[8], &lies), ["18036/5s", "0s", "8/5s"]);
        assert_eq!(
            map_of(spine[8]),
            [("0s", "0s"), ("4/5s", "4/5s"), ("8/5s", "16/5s")]
        );
        // The track of sound is a storyline connected to the first item, where the timeline
        // begins, on the first lane below.
        let storylines = named(spine[0], "spine");
        assert_eq!(storylines.len(), 1);
        assert_eq!(said(storylines[0], &["lane", "offset"]), ["-1", "3600s"]);
        let sound = elements(storylines[0]);
        assert_eq!(names(&sound), ["asset-clip", "transition", "asset-clip"]);
        assert_eq!(said(sound[0], &lies), ["0s", "0s", "12/5s"]);
        assert_eq!(
            said(sound[0], &["srcEnable", "audioRole"]),
            ["audio", "dialogue"]
        );
        // A crossfade that starts at its cut lies after it.
        assert_eq!(
            said(sound[1], &["name", "offset", "duration"]),
            ["Audio Crossfade", "12/5s", "2/5s"]
        );
        assert_eq!(names(&elements(sound[1])), ["filter-audio"]);
        assert_eq!(said(sound[2], &lies), ["12/5s", "4s", "8/5s"]);
        // The subtitles are captions of the item that lies where each begins: the first clip,
        // which begins at frame 10 and at 0 of its own.
        let captions = named(spine[1], "caption");
        assert_eq!(captions.len(), 2);
        assert_eq!(
            said(
                captions[0],
                &["lane", "offset", "name", "start", "duration", "role"]
            ),
            [
                "1",
                "2/25s",
                "Good evening.",
                "3600s",
                "6/5s",
                "Subtitles?captionFormat=ITT.en"
            ]
        );
        assert_eq!(
            said(captions[1], &["offset", "duration"]),
            ["32/25s", "4/5s"]
        );
        let text = named(captions[1], "text")[0];
        assert_eq!(elements(text)[0].text(), Some("Thank you\nfor coming."));
        // What the file does not carry is told.
        let kinds: Vec<_> = exported.notes.iter().map(|note| note.kind.name()).collect();
        assert_eq!(kinds, ["speed_points"]);
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn markers_and_what_is_set_on_a_clip_are_written_in_the_time_of_the_clip() {
        let mut timeline = cut();
        let marker = |at: i64, length: i64, name: &str, note: &str| Marker {
            at,
            length,
            color: "BLUE".into(),
            name: name.into(),
            note: note.into(),
        };
        // A marker of the timeline at frame 12, which lies in the first clip, from frame 10;
        // and one beyond the end of every track.
        timeline.markers = vec![
            marker(12, 0, "Start", "of the talk"),
            marker(230, 0, "After", ""),
        ];
        let at = |ticks: i64| Time { ticks, scale: 25 };
        let first = clip_mut(&mut timeline, "c1");
        first.markers = vec![marker(5, 10, "Look", "")];
        first.transform = Some(Transform {
            x: Keyed::fixed(0.0),
            y: Keyed::fixed(-0.5),
            scale: Keyed::fixed(1.5),
            rotation: Keyed::fixed(30.0),
            // Keyed at frames 10 and 30 of the media.
            opacity: Keyed {
                value: 1.0,
                keys: vec![
                    KeyPoint {
                        at: at(10),
                        value: 1.0,
                    },
                    KeyPoint {
                        at: at(30),
                        value: 0.5,
                    },
                ],
            },
        });
        first.crop = Some(crate::ir::Crop {
            left: Keyed::fixed(0.25),
            right: Keyed::fixed(0.0),
            top: Keyed::fixed(0.0),
            bottom: Keyed::fixed(0.5),
            softness: Keyed::fixed(0.0),
        });
        first.composite = Some("screen".into());
        first.enabled = false;
        // At twice its speed, a key at a place of the media is at half that time of the clip.
        let fast = clip_mut(&mut timeline, "c2");
        fast.transform = Some(Transform {
            x: Keyed::fixed(0.0),
            y: Keyed::fixed(0.0),
            scale: Keyed {
                value: 1.0,
                keys: vec![
                    KeyPoint {
                        at: at(50),
                        value: 1.0,
                    },
                    KeyPoint {
                        at: at(75),
                        value: 2.0,
                    },
                ],
            },
            rotation: Keyed::fixed(0.0),
            opacity: Keyed::fixed(1.0),
        });
        fast.composite = Some("hue".into());
        clip_mut(&mut timeline, "c7").level = Some(Keyed::fixed(-6.0));
        clip_mut(&mut timeline, "c7").pan = Some(Keyed::fixed(0.5));
        let exported = export(&timeline);
        let document = parsed(&exported.text);
        let spine = elements(first_spine(&document));
        let first = spine[1];
        assert_eq!(first.attribute("enabled"), Some("0"));
        // In the order of the DTD: the crop, the transform, the blend, then its captions and
        // its markers.
        assert_eq!(
            names(&elements(first)),
            [
                "adjust-crop",
                "adjust-transform",
                "adjust-blend",
                "caption",
                "caption",
                "marker",
                "chapter-marker",
            ]
        );
        let crop = named(first, "adjust-crop")[0];
        assert_eq!(crop.attribute("mode"), Some("trim"));
        assert_eq!(
            said(elements(crop)[0], &["left", "right", "top", "bottom"]),
            ["25", "0", "0", "50"]
        );
        // Half the height up, half as large again, and 30 degrees clockwise.
        let moved = named(first, "adjust-transform")[0];
        assert_eq!(
            said(moved, &["position", "scale", "rotation"]),
            ["0 50", "1.5 1.5", "-30"]
        );
        let blend = named(first, "adjust-blend")[0];
        assert_eq!(said(blend, &["amount", "mode"]), ["", "10"]);
        assert_eq!(keys_of(blend, "amount"), [("2/5s", "1"), ("6/5s", "0.5")]);
        // Five frames into the clip for ten, and the marker of the timeline two frames in.
        let own = named(first, "marker")[0];
        assert_eq!(
            said(own, &["start", "duration", "value", "note"]),
            ["1/5s", "2/5s", "Look", ""]
        );
        let chapter = named(first, "chapter-marker")[0];
        assert_eq!(
            said(chapter, &["start", "duration", "value", "note"]),
            ["2/25s", "1/25s", "Start", "of the talk"]
        );
        // The key of the fast clip at two seconds of the media is at one of the clip.
        let fast = spine[3];
        let moved = named(fast, "adjust-transform")[0];
        assert_eq!(said(moved, &["position", "rotation"]), ["0 0", "0"]);
        assert_eq!(keys_of(moved, "scale"), [("1s", "1 1"), ("3/2s", "2 2")]);
        assert_eq!(named(fast, "adjust-blend").len(), 0);
        // A gap follows the last clip as far as the last marker, which is its chapter marker.
        let padding = *spine.last().unwrap();
        assert_eq!(
            said(padding, &["offset", "start", "duration"]),
            ["18044/5s", "3600s", "11/25s"]
        );
        let chapter = named(padding, "chapter-marker")[0];
        assert_eq!(said(chapter, &["start", "value"]), ["18002/5s", "After"]);
        // The level of the sound, in decibels.
        let storyline = named(spine[0], "spine")[0];
        let sound = elements(storyline)[0];
        let level = named(sound, "adjust-volume")[0];
        assert_eq!(level.attribute("amount"), Some("-6dB"));
        let noted: Vec<_> = exported
            .notes
            .iter()
            .map(|note| (note.kind.name(), note.place.clone()))
            .collect();
        let of = |track: &str, item: &str| Place::Item {
            track: track.into(),
            item: item.into(),
        };
        assert_eq!(
            noted,
            [
                ("composite", of("V1", "c2")),
                ("speed_points", of("V1", "c6")),
                ("clip_sound", of("A1", "c7")),
                ("marker", Place::Timeline),
                ("marker", Place::Timeline),
            ]
        );
    }

    #[test]
    fn a_value_is_on_the_line_of_the_two_keys_about_its_place() {
        let key = |seconds: i64, value: f64| KeyPoint {
            at: Time {
                ticks: seconds * 25,
                scale: 25,
            },
            value,
        };
        let found = |keys: &[KeyPoint]| {
            let setting = Keyed {
                value: 7.0,
                keys: keys.to_vec(),
            };
            [-1, 0, 1, 2, 3, 4, 6, 8, 9]
                .map(|seconds| number(value_at(&setting, Seconds::new(seconds, 1))))
        };
        // It rises, jumps, stays and falls. Of the two keys where it jumps, the first says the
        // value there.
        let keys = [
            key(0, 1.0),
            key(2, 3.0),
            key(2, 5.0),
            key(4, 5.0),
            key(8, 1.0),
        ];
        assert_eq!(found(&keys), ["1", "1", "2", "3", "5", "5", "3", "1", "1"]);
        assert_eq!(found(&keys[3..4]), ["5"; 9]);
        assert_eq!(found(&[]), ["7"; 9]);
    }

    /// The primary storyline of a file: its first `spine`.
    fn first_spine<'a>(document: &'a roxmltree::Document<'_>) -> Node<'a> {
        first(document, "spine")
    }

    #[test]
    fn what_final_cut_has_no_clip_for_is_a_gap_and_a_timeline_with_no_picture_has_one() {
        let mut timeline = cut();
        // A colour in place of the title, and a dip to black in place of the dissolve.
        clip_mut(&mut timeline, "c3").content = Content::Color {
            rgba: [255, 0, 0, 255],
        };
        for item in &mut timeline.tracks[0].items {
            if let Item::Transition(transition) = item {
                transition.kind = TransitionKind::DipToBlack;
            }
        }
        let exported = export(&timeline);
        let document = parsed(&exported.text);
        let spine = elements(first_spine(&document));
        assert_eq!(names(&spine)[4..6], ["gap", "gap"]);
        assert_eq!(spine[2].attribute("name"), Some("Dip to Black"));
        let kinds: Vec<_> = exported.notes.iter().map(|note| note.kind.name()).collect();
        assert_eq!(kinds, ["transition", "generator", "speed_points"]);
        // With no track of picture, the sound is connected to a gap as long as it.
        timeline.tracks.remove(0);
        let exported = export(&timeline);
        let document = parsed(&exported.text);
        let spine = elements(first_spine(&document));
        assert_eq!(names(&spine), ["gap"]);
        assert_eq!(
            said(spine[0], &["offset", "start", "duration"]),
            ["3600s", "3600s", "4s"]
        );
        assert_eq!(names(&elements(spine[0])), ["spine", "caption", "caption"]);
        // The captions lie so far after the start of the gap's own time.
        let captions = named(spine[0], "caption");
        assert_eq!(said(captions[0], &["lane", "offset"]), ["1", "90012/25s"]);
    }

    #[test]
    fn the_timeline_as_the_studio_keeps_it_is_carried_in_a_comment() {
        let mut timeline = cut();
        // Two hyphens together, which a comment may not have.
        clip_mut(&mut timeline, "c3").content = Content::Title {
            text: "now -- or --- never".into(),
        };
        let text = export(&timeline).text;
        let document = parsed(&text);
        let comments: Vec<_> = document
            .root_element()
            .children()
            .filter_map(|node| if node.is_comment() { node.text() } else { None })
            .collect();
        let [kept] = comments.as_slice() else {
            panic!("one comment: {comments:?}");
        };
        let kept = kept.strip_prefix(OWN).unwrap();
        assert!(!kept.contains("--"));
        let mut read = otio::import(kept).unwrap();
        // All but the notes of what the project has beyond the timeline, which are not of
        // the file.
        read.notes.clear();
        timeline.notes.clear();
        assert_eq!(read, timeline);
        // The comment is the last thing in the file.
        assert!(text.trim_end().ends_with("-->\n</fcpxml>"));
    }
}
