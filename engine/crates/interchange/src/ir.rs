//! What is exchanged, between the model and the files: a timeline as every format here knows
//! one, with nothing of how a format writes it.
//!
//! A [`Timeline`] has tracks of picture, of sound and of subtitles. A track is a row of items
//! that follow one another with no room between them: clips, gaps where it is empty, and
//! transitions, each between the two clips that it mixes and taking no room of its own. A clip
//! lasts a count of frames of the timeline and shows a range of its source ([`SourceRange`]),
//! given in the ticks of that source, at a speed, held on one picture, or along speed points
//! ([`Timing`]). The media that the clips are cut from is listed once ([`Media`]).
//!
//! A timeline of the model is made into one by [`crate::from_model`], and each format writes
//! what it can of it. What a project has that has no place here is told in the notes of the
//! timeline ([`Note`]), and what a format cannot write of what is here in the notes of its
//! export: each has a kind, for a program, and a reason, for a reader.
//!
//! Each thing also carries what the project itself keeps of it, as the project writes it
//! (`native`): a format with room for it, as OTIO has in its metadata, writes it whole, so that
//! a file read back by the studio is the timeline that was written.

use columbina_model::retime::{SignedSpeed, SpeedPoint};
use columbina_model::{Rate, Time};
use serde_json::Value;

/// A timeline: its tracks, the media that they are cut from, and what of the project it does
/// not carry.
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    /// What the project knows it by.
    pub id: String,
    /// The name that it is shown by.
    pub name: String,
    /// The rate of its frames.
    pub rate: Rate,
    /// The width of its picture in pixels.
    pub width: u32,
    /// The height of its picture in pixels.
    pub height: u32,
    /// The samples a second of its sound.
    pub sample_rate: u32,
    /// The number of its first frame as its timecode counts it ([`crate::timecode`]): 86400
    /// for a timeline of 24 frames a second that starts at `01:00:00:00`.
    pub start: i64,
    /// Whether its timecode is drop-frame.
    pub drop_frame: bool,
    /// Its tracks, in the order of the project: those of picture from the lowest up.
    pub tracks: Vec<Track>,
    /// The media that its clips are cut from, each once, in the order of the project.
    pub media: Vec<Media>,
    /// What the project has of it that has no place here.
    pub notes: Vec<Note>,
    /// What the project keeps of it, as the project writes it, without its tracks; with the
    /// groups that its clips are graded in.
    pub native: Option<Value>,
}

/// What a track holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrackKind {
    /// Picture.
    Video,
    /// Sound.
    Audio,
    /// Subtitles.
    Subtitle,
}

/// A track: a row of items, the first at the first frame of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// What the project knows it by: `V1`, `A2`, `S1`.
    pub id: String,
    /// Whether it holds picture, sound or subtitles.
    pub kind: TrackKind,
    /// The name that it is shown by.
    pub name: String,
    /// Whether it is seen or heard.
    pub enabled: bool,
    /// Whether it is locked.
    pub locked: bool,
    /// The language of its subtitles, as a tag of BCP 47, or empty.
    pub language: String,
    /// Its items, one after another.
    pub items: Vec<Item>,
    /// What the project keeps of it, as the project writes it, without what is on it.
    pub native: Option<Value>,
}

impl Track {
    /// Its items, each with the frame of the timeline that it begins at, counted from the
    /// first frame of the timeline. A transition takes no room: it is given the frame of the
    /// cut that it is at.
    pub fn placed(&self) -> impl Iterator<Item = (i64, &Item)> {
        self.items.iter().scan(0_i64, |at, item| {
            let start = *at;
            *at = at.saturating_add(item.length());
            Some((start, item))
        })
    }

    /// How many frames it lasts: to the end of its last item.
    #[must_use]
    pub fn length(&self) -> i64 {
        self.items
            .iter()
            .fold(0_i64, |sum, item| sum.saturating_add(item.length()))
    }
}

/// What lies on a track.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A clip.
    Clip(Box<Clip>),
    /// Frames with nothing on them.
    Gap(Gap),
    /// A transition between the clip before it and the clip after it.
    Transition(Transition),
}

impl Item {
    /// How many frames of the track it takes: none for a transition, which lies over its two
    /// clips.
    #[must_use]
    pub fn length(&self) -> i64 {
        match self {
            Self::Clip(clip) => clip.length,
            Self::Gap(gap) => gap.length,
            Self::Transition(_) => 0,
        }
    }
}

/// Frames of a track with nothing on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Gap {
    /// How many frames it lasts.
    pub length: i64,
}

/// A clip.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// What the project knows it by.
    pub id: String,
    /// The name that it is shown by: that of its media, the first line of a title or of a
    /// subtitle, or what a colour is called.
    pub name: String,
    /// How many frames of the timeline it lasts.
    pub length: i64,
    /// Whether it is seen or heard.
    pub enabled: bool,
    /// What it shows or plays.
    pub content: Content,
    /// How it plays what it shows.
    pub timing: Timing,
    /// The group of linked clips that it is in, if any: picture and sound of one source.
    pub link: Option<String>,
    /// What the project keeps of it, as the project writes it.
    pub native: Option<Value>,
}

/// What a clip shows or plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    /// Media, from a place in it.
    Media {
        /// The media, by its id among those of the timeline ([`Timeline::media`]).
        media: String,
        /// What it shows of it.
        range: SourceRange,
    },
    /// A title: text that the studio draws.
    Title {
        /// What it says.
        text: String,
    },
    /// A colour that fills the picture.
    Color {
        /// Its red, green, blue and alpha, each from 0 to 255.
        rgba: [u8; 4],
    },
    /// A subtitle, on a track of subtitles.
    Subtitle {
        /// What it says.
        text: String,
    },
}

/// What a clip shows of its media: from the earliest place that any of its frames shows, for
/// as long as lies from there to the latest, whichever way and however fast it plays.
///
/// Both are counted in the ticks of the media ([`Time`]), so that no place is lost to rounding:
/// a clip that begins at a picture of its media begins at the tick that the picture begins at,
/// rounded down, as the project keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SourceRange {
    /// Where it begins in the media.
    pub start: Time,
    /// How long it lasts, in ticks of the same scale: nothing for a clip that holds one picture.
    pub duration: Time,
}

impl SourceRange {
    /// The frame of a picture of `rate` frames a second that it begins in, as the studio reads
    /// the picture of a place (`columbina_model::span::media_frame`): frame `n` begins at the
    /// tick that `n` frames last, rounded down, so that tick is of frame `n` and the one before
    /// it of frame `n - 1`.
    #[must_use]
    pub fn first_frame(&self, rate: Rate) -> i64 {
        frame_of(self.start.ticks, self.start.scale, rate)
    }

    /// The frame after the last that it shows of a picture of `rate` frames a second: at
    /// least one after [`SourceRange::first_frame`], as a clip that holds one picture shows
    /// one frame.
    #[must_use]
    pub fn end_frame(&self, rate: Rate) -> i64 {
        let last = self
            .start
            .ticks
            .saturating_add(self.duration.ticks.saturating_sub(1).max(0));
        frame_of(last, self.start.scale, rate).saturating_add(1)
    }

    /// Where it begins, in frames of `rate` and parts of a frame, for what has no pictures to
    /// count in: the sound of a clip, in the frames of its timeline.
    #[must_use]
    pub fn start_in_frames(&self, rate: Rate) -> f64 {
        in_frames(self.start, rate)
    }
}

/// The frame of `rate` that tick `tick` of `scale` is in, as the studio reads pictures: the
/// most `n` whose beginning, `n` frames rounded down to a tick, is no later than the tick.
fn frame_of(tick: i64, scale: u32, rate: Rate) -> i64 {
    let over = (i128::from(tick.max(0)) + 1) * i128::from(rate.num);
    let under = i128::from(scale) * i128::from(rate.den);
    if under == 0 {
        return 0;
    }
    i64::try_from((over - 1) / under).unwrap_or(i64::MAX)
}

/// A time in frames of `rate`, and parts of a frame.
#[allow(
    clippy::cast_precision_loss,
    reason = "a place in a file of doubles, as OTIO keeps every time"
)]
#[must_use]
pub fn in_frames(time: Time, rate: Rate) -> f64 {
    let seconds = time.ticks as f64 / f64::from(time.scale.max(1));
    seconds * f64::from(rate.num) / f64::from(rate.den.max(1))
}

/// How a clip plays what it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Timing {
    /// At one speed, never 0: 1/1 as its source is, 2/1 twice as fast, and below 0 backward.
    Constant(SignedSpeed),
    /// Held on one picture from end to end: a freeze frame.
    Freeze,
    /// Along speed points, where its speed changes on the way (`columbina_model::retime`).
    Variable(Vec<SpeedPoint>),
}

impl Timing {
    /// As the source is: forward, at its own speed.
    pub const AS_SOURCE: Timing = Timing::Constant(SignedSpeed::ONE);

    /// Whether it plays as its source is.
    #[must_use]
    pub fn is_as_source(&self) -> bool {
        *self == Self::AS_SOURCE
    }
}

/// How one clip gives way to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransitionKind {
    /// The pictures are mixed.
    Dissolve,
    /// The picture fades to black and up from it.
    DipToBlack,
    /// The picture fades to white and up from it.
    DipToWhite,
    /// The sounds are mixed.
    Crossfade,
}

/// A transition between two clips that meet: it lies over the last `before` frames before the
/// cut and the first `after` frames after it, showing its left clip beyond its end there and
/// its right clip before its start.
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    /// What the project knows it by.
    pub id: String,
    /// How the one clip gives way to the other.
    pub kind: TransitionKind,
    /// How many frames before the cut it begins.
    pub before: i64,
    /// How many frames after the cut it ends.
    pub after: i64,
    /// What the project keeps of it, as the project writes it.
    pub native: Option<Value>,
}

impl Transition {
    /// How many frames it lasts.
    #[must_use]
    pub fn length(&self) -> i64 {
        self.before.saturating_add(self.after)
    }
}

/// A file that clips are cut from.
#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    /// What the clips name it by.
    pub id: String,
    /// The name that it is shown by.
    pub name: String,
    /// Where the file is.
    pub path: String,
    /// How long it lasts.
    pub duration: Time,
    /// Its picture, if it has one.
    pub video: Option<Picture>,
    /// Its sound, if it has any.
    pub audio: Option<Sound>,
    /// The number of its first frame as its own timecode counts it, where that is known: a
    /// source with none is counted from `00:00:00:00`.
    pub start: Option<i64>,
    /// The name of its reel, where it has one of its own.
    pub reel: Option<String>,
    /// What the project keeps of it, as the project writes it.
    pub native: Option<Value>,
}

/// The picture of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Picture {
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Its rate of frames.
    pub rate: Rate,
    /// Whether it is a single still image.
    pub still: bool,
}

/// The sound of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sound {
    /// Its samples a second.
    pub rate: u32,
    /// How many channels it has.
    pub channels: u16,
}

/// Something that was not carried: of the project into a [`Timeline`], or of a timeline into
/// a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// What it is, for a program.
    pub kind: NoteKind,
    /// What it is of.
    pub place: Place,
    /// What was not carried and what was done instead, for a reader.
    pub reason: String,
}

/// What a note is of.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// The timeline as a whole.
    Timeline,
    /// A track, by its id.
    Track(String),
    /// A clip or a transition of a track, by their ids.
    Item {
        /// The track.
        track: String,
        /// The clip or the transition.
        item: String,
    },
    /// Media, by its id.
    Media(String),
}

/// What was not carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteKind {
    /// The composition of a clip (the Fusion page).
    Fusion,
    /// The grade of a clip: all of it, but for what a CDL carries where one is written.
    Grade,
    /// The grades of the group that a clip is graded in.
    GroupGrade,
    /// The grade of the timeline.
    TimelineGrade,
    /// The stabilizer of a clip.
    Stabilizer,
    /// Where the picture of a clip is put: its place, size, turn and opacity, and their keys.
    Transform,
    /// What is cut away of the picture of a clip.
    Crop,
    /// The composite mode of a clip.
    Composite,
    /// The fades of a clip.
    Fade,
    /// The sound of a clip: its level and pan, their keys, its equalizer, effects, pitch and
    /// channels.
    ClipSound,
    /// The strip of a track: its fader, pan, equalizer, dynamics, inserts, sends, mute and
    /// solo.
    TrackSound,
    /// The automation of a track (the Fairlight page).
    Automation,
    /// The buses, VCAs and groups of the timeline, and the settings of its sound.
    Mixer,
    /// How a clip shows a place between two pictures: Frame Blend or Optical Flow.
    RetimeProcess,
    /// The speed points of a clip whose speed changes on the way.
    SpeedPoints,
    /// How a title is drawn: its font, size, colour, place, stroke, shadow, box and runs.
    TitleStyle,
    /// A title or a colour, which a format has no place for.
    Generator,
    /// Subtitles, which a format has no place for.
    Subtitle,
    /// A transition written as another kind, or left out.
    Transition,
    /// A track that a format has no place for.
    Track,
    /// A clip that is not seen, left out of a format that cannot say so.
    Disabled,
    /// A reel name that is not the source's own.
    Reel,
    /// A source whose timecode is not known.
    SourceTimecode,
    /// Media whose rate of frames is not that of the timeline.
    Rate,
    /// More than a format holds.
    Limit,
}

impl NoteKind {
    /// Its name as a program is told it: lowercase, with underscores.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Fusion => "fusion",
            Self::Grade => "grade",
            Self::GroupGrade => "group_grade",
            Self::TimelineGrade => "timeline_grade",
            Self::Stabilizer => "stabilizer",
            Self::Transform => "transform",
            Self::Crop => "crop",
            Self::Composite => "composite",
            Self::Fade => "fade",
            Self::ClipSound => "clip_sound",
            Self::TrackSound => "track_sound",
            Self::Automation => "automation",
            Self::Mixer => "mixer",
            Self::RetimeProcess => "retime_process",
            Self::SpeedPoints => "speed_points",
            Self::TitleStyle => "title_style",
            Self::Generator => "generator",
            Self::Subtitle => "subtitle",
            Self::Transition => "transition",
            Self::Track => "track",
            Self::Disabled => "disabled",
            Self::Reel => "reel",
            Self::SourceTimecode => "source_timecode",
            Self::Rate => "rate",
            Self::Limit => "limit",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rate(num: u32, den: u32) -> Rate {
        Rate { num, den }
    }

    const fn time(ticks: i64, scale: u32) -> Time {
        Time { ticks, scale }
    }

    fn clip(length: i64) -> Item {
        Item::Clip(Box::new(Clip {
            id: "c".into(),
            name: "c".into(),
            length,
            enabled: true,
            content: Content::Color { rgba: [0; 4] },
            timing: Timing::AS_SOURCE,
            link: None,
            native: None,
        }))
    }

    #[test]
    fn the_items_of_a_track_follow_one_another_and_a_transition_takes_no_room() {
        let transition = Item::Transition(Transition {
            id: "x".into(),
            kind: TransitionKind::Dissolve,
            before: 5,
            after: 5,
            native: None,
        });
        let track = Track {
            id: "V1".into(),
            kind: TrackKind::Video,
            name: "V1".into(),
            enabled: true,
            locked: false,
            language: String::new(),
            items: vec![
                Item::Gap(Gap { length: 10 }),
                clip(40),
                transition,
                clip(25),
            ],
            native: None,
        };
        let starts: Vec<i64> = track.placed().map(|(start, _)| start).collect();
        assert_eq!(starts, [0, 10, 50, 50]);
        assert_eq!(track.length(), 75);
    }

    #[test]
    fn a_range_begins_in_the_picture_whose_tick_it_is_at() {
        // 23.976 frames a second in ticks of 90000: a picture lasts 3753.75 ticks, and the
        // second picture begins at tick 3753, rounded down.
        let film = rate(24000, 1001);
        let at = |ticks: i64, duration: i64| SourceRange {
            start: time(ticks, 90000),
            duration: time(duration, 90000),
        };
        assert_eq!(at(0, 0).first_frame(film), 0);
        assert_eq!(at(3752, 0).first_frame(film), 0);
        assert_eq!(at(3753, 0).first_frame(film), 1);
        assert_eq!(at(7507, 0).first_frame(film), 2);
        // Four pictures from the second: 15015 ticks, to the sixth.
        assert_eq!(at(3753, 15015).end_frame(film), 5);
        // One picture held shows one frame.
        assert_eq!(at(3753, 0).end_frame(film), 2);
        // 25 frames a second in ticks of 15360, 614.4 to a frame: 100 frames are 61440 ticks.
        let pal = rate(25, 1);
        let range = SourceRange {
            start: time(1843, 15360),
            duration: time(61440, 15360),
        };
        assert_eq!(range.first_frame(pal), 3);
        assert_eq!(range.end_frame(pal), 103);
    }

    #[test]
    fn a_time_is_told_in_frames_and_parts_of_a_frame() {
        assert!((in_frames(time(48000, 48000), rate(25, 1)) - 25.0).abs() < 1e-12);
        assert!((in_frames(time(1001, 30000), rate(30000, 1001)) - 1.0).abs() < 1e-12);
        assert!((in_frames(time(22050, 44100), rate(24, 1)) - 12.0).abs() < 1e-12);
    }

    #[test]
    fn each_kind_of_note_has_a_name_of_its_own() {
        let kinds = [
            NoteKind::Fusion,
            NoteKind::Grade,
            NoteKind::GroupGrade,
            NoteKind::TimelineGrade,
            NoteKind::Stabilizer,
            NoteKind::Transform,
            NoteKind::Crop,
            NoteKind::Composite,
            NoteKind::Fade,
            NoteKind::ClipSound,
            NoteKind::TrackSound,
            NoteKind::Automation,
            NoteKind::Mixer,
            NoteKind::RetimeProcess,
            NoteKind::SpeedPoints,
            NoteKind::TitleStyle,
            NoteKind::Generator,
            NoteKind::Subtitle,
            NoteKind::Transition,
            NoteKind::Track,
            NoteKind::Disabled,
            NoteKind::Reel,
            NoteKind::SourceTimecode,
            NoteKind::Rate,
            NoteKind::Limit,
        ];
        let names: std::collections::HashSet<&str> = kinds.iter().map(|kind| kind.name()).collect();
        assert_eq!(names.len(), kinds.len());
        assert!(names
            .iter()
            .all(|name| name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')));
    }
}
