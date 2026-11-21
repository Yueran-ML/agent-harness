//! Markers: notes at a place of a timeline or of a clip, as `DaVinci Resolve` keeps them
//! (Reference Manual 20, ch. 41, pp. 865–879): a colour, a name and a note, at a frame or over
//! a stretch.
//!
//! # Where a marker is
//!
//! A marker of a timeline is at a frame of the timeline ("in the Timeline ruler", p. 867), from
//! its first, 0, and stays there whatever is done to the clips: nothing ripples it.
//!
//! A marker of a clip is at a place of the source of the clip, "relative to that clip"
//! (p. 869), so that it marks a moment of what was shot and moves with it: its place counts
//! ticks from the start of the media of the clip, in the scale of the duration of that media,
//! as the place where the clip begins in its media does ([`crate::project::Source::Media`]), and
//! as the keyframes of its sound do ([`crate::audio::AudioKey`]). So nothing is done to the
//! markers of a clip where it is moved, slipped, slid, rolled or trimmed, or played at another
//! speed or backward: each stays on its moment of the source, and is shown at the frame of the
//! timeline that shows that moment ([`Clip::marker_frame`]). A still is counted as any media
//! is, from where its clip begins in it.
//!
//! A title and a colour have no source: the markers of such a clip count its own frames from
//! its first, 0, as its keys do ([`crate::keyframes`]), and an edit that moves its head moves
//! them the other way, so that they stay at their frames of the timeline.
//!
//! A marker of a clip whose place the clip does not show, one trimmed past, is kept: it is of
//! the source, not of the stretch that is shown. It is not shown and not exported, and is
//! shown again once the clip is trimmed back over it. (Ours: the manual does not say what
//! becomes of one.) A clip that is cut in two gives each
//! marker to the half that shows its place, or would come to show it first if it were trimmed
//! out again: so a marker stays with the part of the source that it marks.
//!
//! # What a marker is
//!
//! It lasts `length`, in the unit of its place: 0 for a marker of one frame, which is a point,
//! and more for a marker "with duration" (p. 868). It has one of the sixteen colours of
//! `DaVinci`'s markers ([`MarkerColor`]), a name of at most [`LONGEST_NAME`] characters and a
//! note of at most [`LONGEST_NOTE`]. A timeline or a clip has at most [`MOST_MARKERS`], no two
//! at one place, as M at a frame that has a marker opens that marker in `DaVinci` rather than
//! put a second one there (p. 869); they are kept in the order of their places.
//!
//! The id of a marker names it among the markers that it is with, those of its timeline or of
//! its clip: the engine makes it of `r` and `next_id`, so it is never made again, and a copy of
//! a clip keeps the ids of its markers, as a copy of a grade keeps those of its nodes.

use serde::{Deserialize, Serialize};

use crate::grade::LONGEST_LABEL;
use crate::ops::{OpError, LARGEST};
use crate::project::{Clip, Id};
use crate::time::Rate;

/// The most markers of a timeline, or of a clip. Ours: the manual gives no limit.
pub const MOST_MARKERS: usize = 4096;

/// The most characters of the name of a marker.
pub const LONGEST_NAME: usize = LONGEST_LABEL;

/// The most characters of the note of a marker.
pub const LONGEST_NOTE: usize = 1000;

/// The colour of a marker: one of the sixteen of `DaVinci Resolve` (Mark › Add Marker), written
/// in lower case (`"blue"`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkerColor {
    /// Blue: the colour of a new marker.
    #[default]
    Blue,
    /// Cyan.
    Cyan,
    /// Green.
    Green,
    /// Yellow.
    Yellow,
    /// Red.
    Red,
    /// Pink.
    Pink,
    /// Purple.
    Purple,
    /// Fuchsia.
    Fuchsia,
    /// Rose.
    Rose,
    /// Lavender.
    Lavender,
    /// Sky.
    Sky,
    /// Mint.
    Mint,
    /// Lemon.
    Lemon,
    /// Sand.
    Sand,
    /// Cocoa.
    Cocoa,
    /// Cream.
    Cream,
}

impl MarkerColor {
    /// Every colour, in the order of `DaVinci`'s menu.
    pub const ALL: [MarkerColor; 16] = [
        MarkerColor::Blue,
        MarkerColor::Cyan,
        MarkerColor::Green,
        MarkerColor::Yellow,
        MarkerColor::Red,
        MarkerColor::Pink,
        MarkerColor::Purple,
        MarkerColor::Fuchsia,
        MarkerColor::Rose,
        MarkerColor::Lavender,
        MarkerColor::Sky,
        MarkerColor::Mint,
        MarkerColor::Lemon,
        MarkerColor::Sand,
        MarkerColor::Cocoa,
        MarkerColor::Cream,
    ];

    /// Its name as `DaVinci` writes it, with a capital: `Blue`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            MarkerColor::Blue => "Blue",
            MarkerColor::Cyan => "Cyan",
            MarkerColor::Green => "Green",
            MarkerColor::Yellow => "Yellow",
            MarkerColor::Red => "Red",
            MarkerColor::Pink => "Pink",
            MarkerColor::Purple => "Purple",
            MarkerColor::Fuchsia => "Fuchsia",
            MarkerColor::Rose => "Rose",
            MarkerColor::Lavender => "Lavender",
            MarkerColor::Sky => "Sky",
            MarkerColor::Mint => "Mint",
            MarkerColor::Lemon => "Lemon",
            MarkerColor::Sand => "Sand",
            MarkerColor::Cocoa => "Cocoa",
            MarkerColor::Cream => "Cream",
        }
    }
}

/// A marker of a timeline or of a clip (see the module).
///
/// It is written `{"id": "r7", "at": 120, "length": 0, "color": "blue", "name": "", "note":
/// ""}`. Where it is read, `length` may be left out, as 0, `color` as blue, and `name` and
/// `note` as empty.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    /// What it is known by among the markers of its timeline, or of its clip.
    pub id: Id,
    /// Where it is. Of a timeline: the frame of the timeline, from 0. Of a clip of media: the
    /// place in the media, in ticks of the scale of its duration, from its start. Of a clip of
    /// a title or a colour: the frame of the clip, from its first, 0.
    pub at: i64,
    /// How long it lasts, in the unit of `at`: 0 for a point.
    #[serde(default)]
    pub length: i64,
    /// Its colour.
    #[serde(default)]
    pub color: MarkerColor,
    /// Its name, or empty.
    #[serde(default)]
    pub name: String,
    /// Its note, or empty.
    #[serde(default)]
    pub note: String,
}

impl Marker {
    /// A blue marker at `at`, a point, with no name and no note.
    #[must_use]
    pub fn at(id: impl Into<Id>, at: i64) -> Self {
        Self {
            id: id.into(),
            at,
            length: 0,
            color: MarkerColor::Blue,
            name: String::new(),
            note: String::new(),
        }
    }

    /// Check it but for its id: its place and its length are numbers that JavaScript reads
    /// exactly, it does not last less than nothing, its name and its note are no longer than
    /// they may be, and, of a timeline (`on_timeline`), it is at no frame before the first.
    ///
    /// # Errors
    /// [`OpError::TooLarge`] or [`OpError::OutOfRange`], of `marker`, `marker_name` or
    /// `marker_note`.
    pub(crate) fn check(&self, on_timeline: bool) -> Result<(), OpError> {
        let end = i128::from(self.at) + i128::from(self.length);
        let fits = |value: i128| value.unsigned_abs() <= u128::from(LARGEST.unsigned_abs());
        if !fits(self.at.into()) || !fits(self.length.into()) || !fits(end) {
            return Err(OpError::TooLarge { what: "marker" });
        }
        if self.length < 0 || (on_timeline && self.at < 0) {
            return Err(OpError::OutOfRange { what: "marker" });
        }
        if self.name.chars().count() > LONGEST_NAME {
            return Err(OpError::OutOfRange {
                what: "marker_name",
            });
        }
        if self.note.chars().count() > LONGEST_NOTE {
            return Err(OpError::OutOfRange {
                what: "marker_note",
            });
        }
        Ok(())
    }
}

/// Put the markers of a timeline or of a clip in the order of their places.
pub(crate) fn order(markers: &mut [Marker]) {
    markers.sort_by_key(|marker| marker.at);
}

/// Put a marker among markers in order, where its place is.
pub(crate) fn put(markers: &mut Vec<Marker>, marker: Marker) {
    let at = markers.partition_point(|other| other.at <= marker.at);
    markers.insert(at, marker);
}

impl Clip {
    /// Whether the places of its markers count its own frames, from its first: a clip of a
    /// title or a colour, which is cut from nothing and begins nowhere. Those of a clip that
    /// is cut from something, as one of media is, count the ticks of what it is cut from.
    #[must_use]
    pub fn marks_own_frames(&self) -> bool {
        self.source_in().is_none()
    }

    /// The frame of the clip, counted from its first, in which the place `at` of its source is
    /// on show, on a timeline of `rate`: the first of them where it shows the place more than
    /// once ([`crate::retime::Course::frame_of`]). None where the clip does not show the place.
    ///
    /// The place is as that of a marker of the clip: ticks of its media, in the scale that the
    /// clip begins in it by, or its own frame for a clip of a title or a colour.
    #[must_use]
    pub fn frame_showing(&self, at: i64, rate: Rate) -> Option<i64> {
        let Some(begins) = self.source_in() else {
            return (0..self.length).contains(&at).then_some(at);
        };
        let course = self.mapping().course(self.length).ok()?;
        let above = at.checked_sub(begins.ticks)?;
        course
            .frame_of(above, rate, begins.scale)
            .filter(|frame| (0..self.length).contains(frame))
    }

    /// The frame of the timeline at which a marker of the clip is shown, on a timeline of
    /// `rate`: the frame that shows its place. None for a marker whose place the clip does not
    /// show, which is kept and not shown (see the module).
    #[must_use]
    pub fn marker_frame(&self, marker: &Marker, rate: Rate) -> Option<i64> {
        self.frame_showing(marker.at, rate)
            .map(|frame| self.start.saturating_add(frame))
    }

    /// The markers of the clip that it shows, each with the frame of the timeline that it is
    /// shown at, on a timeline of `rate`, in the order of those frames: what an editor draws
    /// on the clip, and what is exported with it.
    #[must_use]
    pub fn markers_shown(&self, rate: Rate) -> Vec<(i64, &Marker)> {
        let mut shown: Vec<(i64, &Marker)> = self
            .markers
            .iter()
            .filter_map(|marker| Some((self.marker_frame(marker, rate)?, marker)))
            .collect();
        shown.sort_by_key(|(frame, _)| *frame);
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Project, Rgba, Source};
    use crate::retime::{Retime, SignedSpeed, SpeedPoint};
    use crate::time::{Speed, Time};

    const RATE: Rate = Rate { num: 25, den: 1 };

    /// A clip of m1 of the sample, whose media counts ticks of 1/15360 of a second: from
    /// `seconds` into it, at frame 100 of the timeline, for 50 frames.
    fn clip(seconds: i64) -> Clip {
        let begins = Time {
            ticks: seconds * 15360,
            scale: 15360,
        };
        Clip::of_media("c9", "m1", begins, 100, 50)
    }

    /// The tick of m1 at which its frame `frame` begins, at 25 frames a second.
    const fn tick(frame: i64) -> i64 {
        frame * 15360 / 25
    }

    #[test]
    fn the_sample_counts_the_ticks_that_these_tests_take_it_to() {
        let project = Project::sample();
        assert_eq!(project.media[0].id, "m1");
        assert_eq!(project.media[0].facts.duration.scale, 15360);
    }

    #[test]
    fn a_marker_of_a_clip_is_shown_at_the_frame_that_shows_its_place() {
        let clip = clip(2);
        // The clip begins 50 frames into its media: frame 60 of the media is its frame 10.
        assert_eq!(clip.frame_showing(tick(60), RATE), Some(10));
        assert_eq!(
            clip.marker_frame(&Marker::at("r1", tick(60)), RATE),
            Some(110)
        );
        // A place within a frame is on show in that frame.
        assert_eq!(clip.frame_showing(tick(60) + 300, RATE), Some(10));
        // Its first frame and its last show their places; what is before or after is not shown.
        assert_eq!(clip.frame_showing(tick(50), RATE), Some(0));
        assert_eq!(clip.frame_showing(tick(99), RATE), Some(49));
        assert_eq!(clip.frame_showing(tick(50) - 1, RATE), None);
        assert_eq!(clip.frame_showing(tick(100), RATE), None);
        assert_eq!(clip.frame_showing(i64::MIN, RATE), None);
    }

    #[test]
    fn a_marker_stays_on_its_moment_where_the_clip_is_moved_trimmed_or_slipped() {
        let marker = Marker::at("r1", tick(60));
        let mut moved = clip(2);
        moved.start = 400;
        assert_eq!(moved.marker_frame(&marker, RATE), Some(410));
        // Trimmed at its head by 5 frames: it begins 5 frames later in its media.
        let mut trimmed = clip(2);
        (trimmed.start, trimmed.length) = (105, 45);
        *trimmed.source_in_mut().unwrap() = Time {
            ticks: tick(55),
            scale: 15360,
        };
        assert_eq!(trimmed.marker_frame(&marker, RATE), Some(110));
        // Trimmed past it, it is not shown; trimmed back, it is again.
        *trimmed.source_in_mut().unwrap() = Time {
            ticks: tick(70),
            scale: 15360,
        };
        assert_eq!(trimmed.marker_frame(&marker, RATE), None);
        // Slipped 10 frames later in its media, the moment is shown 10 frames sooner.
        let mut slipped = clip(2);
        slipped.source_in_mut().unwrap().ticks = tick(60);
        assert_eq!(slipped.marker_frame(&marker, RATE), Some(100));
    }

    #[test]
    fn a_marker_follows_the_speed_and_the_direction_of_its_clip() {
        let marker = Marker::at("r1", tick(60));
        let mut fast = clip(2);
        fast.speed = Speed { num: 2, den: 1 };
        // Ten frames of the media into the clip are five frames of the timeline at twice the speed.
        assert_eq!(fast.marker_frame(&marker, RATE), Some(105));
        let mut slow = clip(2);
        slow.speed = Speed { num: 1, den: 2 };
        assert_eq!(slow.marker_frame(&marker, RATE), Some(120));
        // Backward, the clip shows frames 99 down to 50 of its media: frame 60 at its frame 39.
        let mut backward = clip(2);
        backward.reverse = true;
        assert_eq!(backward.marker_frame(&marker, RATE), Some(139));
        // Along speed points: 20 frames at the speed of the source, then a freeze.
        let mut frozen = clip(2);
        frozen.set_mapping(Some(Retime {
            points: vec![
                SpeedPoint {
                    frame: 0,
                    speed: SignedSpeed::of(Speed::ONE, false),
                },
                SpeedPoint {
                    frame: 20,
                    speed: SignedSpeed::FREEZE,
                },
            ],
        }));
        assert_eq!(frozen.marker_frame(&marker, RATE), Some(110));
        // The freeze holds frame 70 of the media, which the clip first shows at its frame 20.
        assert_eq!(
            frozen.marker_frame(&Marker::at("r2", tick(70)), RATE),
            Some(120)
        );
        assert_eq!(frozen.marker_frame(&Marker::at("r3", tick(80)), RATE), None);
    }

    #[test]
    fn a_marker_of_a_title_or_a_colour_counts_the_frames_of_its_clip() {
        let colour = Clip::new(
            "c9",
            Source::Color {
                color: Rgba([0, 0, 0, 255]),
            },
            100,
            50,
        );
        assert!(colour.marks_own_frames() && !clip(0).marks_own_frames());
        assert_eq!(colour.marker_frame(&Marker::at("r1", 0), RATE), Some(100));
        assert_eq!(colour.marker_frame(&Marker::at("r1", 49), RATE), Some(149));
        assert_eq!(colour.marker_frame(&Marker::at("r1", 50), RATE), None);
        assert_eq!(colour.marker_frame(&Marker::at("r1", -1), RATE), None);
    }

    #[test]
    fn the_markers_that_a_clip_shows_are_given_in_the_order_of_their_frames() {
        let mut clip = clip(2);
        clip.reverse = true;
        clip.markers = vec![
            Marker::at("r1", tick(20)),
            Marker::at("r2", tick(60)),
            Marker::at("r3", tick(90)),
        ];
        let shown: Vec<(i64, &str)> = clip
            .markers_shown(RATE)
            .into_iter()
            .map(|(frame, marker)| (frame, marker.id.as_str()))
            .collect();
        // Backward, the later moment comes first; the one before the clip is not shown.
        assert_eq!(shown, [(109, "r3"), (139, "r2")]);
    }

    #[test]
    fn a_marker_is_checked_for_its_place_its_length_and_its_text() {
        let marker = |at, length| Marker {
            length,
            ..Marker::at("r1", at)
        };
        assert!(marker(0, 0).check(true).is_ok());
        assert!(marker(-5, 10).check(false).is_ok());
        let out = |what| Err(OpError::OutOfRange { what });
        assert_eq!(marker(-1, 0).check(true), out("marker"));
        assert_eq!(marker(4, -1).check(false), out("marker"));
        let large = Err(OpError::TooLarge { what: "marker" });
        assert_eq!(marker(LARGEST + 1, 0).check(false), large);
        assert_eq!(marker(LARGEST, 1).check(true), large);
        assert_eq!(marker(-LARGEST - 1, 0).check(false), large);
        let mut named = Marker::at("r1", 0);
        named.name = "é".repeat(LONGEST_NAME);
        named.note = "字".repeat(LONGEST_NOTE);
        assert!(named.check(true).is_ok());
        named.name.push('x');
        assert_eq!(named.check(true), out("marker_name"));
        named.name.pop();
        named.note.push('x');
        assert_eq!(named.check(true), out("marker_note"));
    }

    #[test]
    fn a_marker_is_written_whole_and_read_with_what_is_left_out() {
        let read: Marker = serde_json::from_str(r#"{"id": "r1", "at": 12}"#).unwrap();
        assert_eq!(read, Marker::at("r1", 12));
        assert_eq!(
            serde_json::to_string(&read).unwrap(),
            r#"{"id":"r1","at":12,"length":0,"color":"blue","name":"","note":""}"#
        );
        assert!(
            serde_json::from_str::<Marker>(r#"{"id": "r1", "at": 1, "colour": "red"}"#).is_err()
        );
        assert!(
            serde_json::from_str::<Marker>(r#"{"id": "r1", "at": 1, "color": "orange"}"#).is_err()
        );
        // The colours are those of DaVinci's markers, written in lower case.
        let names: Vec<String> = MarkerColor::ALL
            .iter()
            .map(|color| {
                serde_json::to_value(color)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(
            names.join(" "),
            "blue cyan green yellow red pink purple fuchsia rose lavender sky mint lemon sand \
             cocoa cream"
        );
        for color in MarkerColor::ALL {
            assert_eq!(color.name().to_lowercase(), names[color as usize]);
        }
    }

    #[test]
    fn markers_are_kept_in_the_order_of_their_places() {
        let mut markers = vec![];
        for (id, at) in [("r1", 50), ("r2", 10), ("r3", 70), ("r4", 30), ("r5", -5)] {
            put(&mut markers, Marker::at(id, at));
        }
        let ids = |markers: &[Marker]| {
            markers
                .iter()
                .map(|marker| marker.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&markers), ["r5", "r2", "r4", "r1", "r3"]);
        let mut given = vec![
            Marker::at("r1", 50),
            Marker::at("r2", 10),
            Marker::at("r3", 30),
        ];
        order(&mut given);
        assert_eq!(ids(&given), ["r2", "r3", "r1"]);
    }
}
