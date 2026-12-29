//! One track of picture of a timeline written as an EDL of the CMX 3600 form, which `DaVinci
//! Resolve` exports (one track of picture to a file, Reference Manual 20, p. 4093) and imports
//! (pp. 1196–1201).
//!
//! # The file
//!
//! ```text
//! TITLE: Timeline 1
//! FCM: NON-DROP FRAME
//!
//! 001  talk     V     C        00:00:00:00 00:00:01:10 01:00:00:10 01:00:01:20
//! * FROM CLIP NAME:  talk.mp4
//! * SOURCE FILE: C:/media/talk.mp4
//! ```
//!
//! After the title and the kind of the timecode (`FCM`), each clip is an event: its number,
//! the reel of its source, `V` for picture, `C` for a cut, and four timecodes, where it begins
//! and ends in its source and on the timeline (the record), each end being the frame after
//! the last. The lines that follow an event say more of it: the name of its clip and the file
//! of its source, as comments. A gap is no event: the record goes on after it.
//!
//! - **A dissolve** is an event of two lines with one number. The first is a cut to the clip
//!   that it comes from, of no length, at the place where that clip had come to; the second is
//!   the clip that it goes to, with `D` and the frames that the dissolve lasts, from the frame
//!   where the dissolve begins. The event before it ends where the dissolve begins. Its
//!   comments name both clips (`FROM CLIP NAME` and `TO CLIP NAME`). A dip to black or to
//!   white is written as a dissolve of its length, since an EDL has no other.
//! - **A change of speed** is an `M2` line after its event: the reel, the frames of the source
//!   that are played in a second, of those that the EDL counts in a second (`050.0` is twice
//!   the speed at 25, and below 0 is backward), and the timecode of the source at which the
//!   clip begins to play. A freeze frame is `000.0`, of one frame of its source. A clip whose
//!   media has another rate of frames than the timeline has one too, as it plays more or fewer
//!   of its frames in a second. A clip with speed points is written at the one speed that
//!   shows the same range of its source.
//! - **The timecode of a source** is counted at the rate of its media, from the timecode of
//!   its first frame where that is known and from `00:00:00:00` where it is not, drop-frame
//!   where the timeline's is and the rate has one.
//! - **A reel** is that of the media where it has one. Where it has none, it is made of the
//!   name of its file ([`reel_name`]): `DaVinci` offers the "Source clip filename" for a clip
//!   with no reel of its own (p. 453), and a standard EDL allows eight characters (p. 154). A
//!   title or a colour has no source, and its reel is `AX`.
//!
//! - **A marker of a clip** is a comment of its event, of the form that Avid writes a
//!   locator in and the adapter of OTIO reads, `* LOC: 01:00:02:10 BLUE    Smile`: the
//!   timecode of the source that it is at, the name of its colour in seven columns, and its
//!   name (its note, where it has no name). A locator is one place and one text: the length
//!   of a marker, and its note beside its name, are left out.
//! - **The markers of the timeline** are an EDL of their own ([`export_markers`]), as
//!   `DaVinci` exports and imports them (Timeline Markers to EDL, pp. 4094, 4099): each is an
//!   event of one frame of the reel `001` at its timecode, with a line after it that says
//!   its note, its colour, its name and its length,
//!   `check the cut |C:ResolveColorBlue |M:Scene 2 |D:1`.
//!
//! - **The CDL of a clip**, where one is given for it ([`export_graded`]), follows its
//!   event: as the two comments `*ASC_SOP (s s s)(o o o)(p p p)` and `*ASC_SAT s`, as `DaVinci`
//!   writes and reads them (pp. 4095, 3402–3404), or as `*ASC_CC_XML` and the id that it has
//!   in a collection, which is written beside the EDL as a `.ccc` file. The id is the name of
//!   the timeline and the number of the event, `Timeline_1.004`.
//!
//! A clip that is not seen is left out, as a gap, and so is a transition at it. Where the
//! picture of a clip is put, how it is cut and its composite mode have no place in an EDL.
//! What the file does not carry is told with it ([`Exported::notes`]).
//!
//! An EDL is read by [`import`], whose module says what is read: what is written here is
//! read back as it was.

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::cdl::{self, Cdl, Correction};
use crate::ir::{
    Clip, Content, Item, Marker, Note, NoteKind, Place, Timeline, Timing, TrackKind, TransitionKind,
};
use crate::timecode::{Counting, TimecodeError};
use crate::Exported;

mod read;

pub use read::{import, Options, Read};

/// The reel of what has no source, as a CMX 3600 EDL names it.
pub const NO_REEL: &str = "AX";

/// The most characters of a reel.
pub const REEL_LENGTH: usize = 8;

/// The most events that the three digits of an event number count.
pub const MOST_EVENTS: usize = 999;

/// Why a track cannot be written as an EDL, or an EDL read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EdlError {
    /// The timeline has no such track.
    #[error("the timeline has no track {0}")]
    NoTrack(String),
    /// The track is not one of picture.
    #[error("the track {0} is not a track of picture")]
    NotPicture(String),
    /// The rate of the timeline has no timecode, or none that is drop-frame.
    #[error(transparent)]
    Timecode(#[from] TimecodeError),
    /// A line of an EDL that is read is not what it is to be: an event whose timecodes the
    /// rate does not count or whose transition is none, a CDL that is not numbers.
    #[error("line {line} of the EDL cannot be read: {reason}")]
    Malformed {
        /// The number of the line, from 1.
        line: usize,
        /// What is wrong with it.
        reason: String,
    },
    /// An event of an EDL that is read begins before the one before it on its track ends.
    #[error("the event of line {line} of the EDL begins before the one before it ends")]
    Overlap {
        /// The number of the line of the event, from 1.
        line: usize,
    },
}

/// The reel that is made of the name of a file: the name without its folders and without its
/// extension, of which the letters and digits of ASCII and `_` are kept, as they are written,
/// and the first eight of them taken. A name that leaves nothing is [`NO_REEL`].
///
/// `C:/media/A001_C003 take 2.mov` gives `A001_C00`, and `采访.mp4` gives `AX`.
#[must_use]
pub fn reel_name(file: &str) -> String {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let stem = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    };
    let reel: String = stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(REEL_LENGTH)
        .collect();
    if reel.is_empty() {
        NO_REEL.to_owned()
    } else {
        reel
    }
}

/// What an event shows of its source.
struct Sourced {
    /// The reel of the source.
    reel: String,
    /// The media of the source, if it has one: its id and the path of its file.
    media: Option<(String, String)>,
    /// How the frames of the source are numbered.
    counting: Counting,
    /// The frame of the source that the event begins at.
    source_in: i64,
    /// The frame after the last of the source that it shows.
    source_out: i64,
    /// The frames of the source played in a second of timecode, and the frame of the source
    /// that it begins to play at, where that is not one for one.
    motion: Option<(f64, i64)>,
    /// The frame of the source that the first frame of the clip shows.
    shown_first: i64,
    /// The frames of the source in a frame of the clip, as a fraction; below 0, backward.
    pace: (i128, i128),
}

impl Sourced {
    /// The frame of the source that frame `at` of the clip shows, counted from its first.
    fn shown_at(&self, at: i64) -> i64 {
        let moved = (i128::from(at) * self.pace.0).div_euclid(self.pace.1.max(1));
        self.shown_first.saturating_add(whole(moved))
    }
}

/// How the CDL of a clip is written with its event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CdlForm {
    /// As the two comments `*ASC_SOP` and `*ASC_SAT`.
    Comments,
    /// As the comment `*ASC_CC_XML` and the id that it has in a collection, which is written
    /// beside the EDL ([`cdl::write_ccc`] of [`Graded::corrections`]).
    Reference,
}

/// An EDL written with the CDLs of its clips.
#[derive(Clone, Debug, PartialEq)]
pub struct Graded {
    /// The EDL.
    pub edl: Exported,
    /// The CDL of each event that has one, in the order of the events, by the id that the
    /// event names it by: the collection of the EDL.
    pub corrections: Vec<Correction>,
}

/// The track `track` of `timeline`, one of picture, as the text of an EDL, with what the file
/// does not carry.
///
/// # Errors
/// The timeline has no such track, the track is not one of picture, or the rate of the
/// timeline has no timecode (or none that is drop-frame, where the timeline's is).
pub fn export(timeline: &Timeline, track: &str) -> Result<Exported, EdlError> {
    Ok(write(timeline, track, None)?.edl)
}

/// The track `track` of `timeline` as an EDL, as [`export`] writes it, with the CDL of each
/// clip that `cdls` has one for, by the id of the clip, written after its event as `form`
/// says. The CDLs of clips that the EDL has no event for are left out.
///
/// # Errors
/// As [`export`].
pub fn export_graded(
    timeline: &Timeline,
    track: &str,
    cdls: &BTreeMap<String, Cdl>,
    form: CdlForm,
) -> Result<Graded, EdlError> {
    write(timeline, track, Some((cdls, form)))
}

/// The EDL of a track, with the CDLs of its clips where `grades` has them.
#[allow(
    clippy::too_many_lines,
    reason = "the events of a track, one after another"
)]
fn write(
    timeline: &Timeline,
    track: &str,
    grades: Option<(&BTreeMap<String, Cdl>, CdlForm)>,
) -> Result<Graded, EdlError> {
    let found = timeline
        .tracks
        .iter()
        .find(|t| t.id == track)
        .ok_or_else(|| EdlError::NoTrack(track.to_owned()))?;
    if found.kind != TrackKind::Video {
        return Err(EdlError::NotPicture(track.to_owned()));
    }
    let record = Counting::of(timeline.rate, timeline.drop_frame)?;
    let mut notes = vec![];
    let others: Vec<&str> = timeline
        .tracks
        .iter()
        .filter(|t| t.id != track)
        .map(|t| t.id.as_str())
        .collect();
    if !others.is_empty() {
        notes.push(Note {
            kind: NoteKind::Track,
            place: Place::Timeline,
            reason: format!(
                "an EDL holds one track of picture: {} of the timeline {} not in it",
                others.join(", "),
                if others.len() == 1 { "is" } else { "are" }
            ),
        });
    }
    let title = timeline.name.replace(['\r', '\n'], " ");
    let kind = if record.is_drop_frame() {
        "DROP FRAME"
    } else {
        "NON-DROP FRAME"
    };
    let mut text = format!("TITLE: {title}\nFCM: {kind}\n");
    // The name of the collection of the CDLs: that of the timeline, as an id is written.
    let collection: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut corrections = vec![];
    let items: Vec<(i64, &Item)> = found.placed().collect();
    // The clip at a place of the track, if it is one that the EDL shows.
    let shown = |index: usize| match items.get(index) {
        Some((_, Item::Clip(clip))) if is_shown(clip) => Some(&**clip),
        _ => None,
    };
    let at = |item: &str| Place::Item {
        track: track.to_owned(),
        item: item.to_owned(),
    };
    let mut number = 0_usize;
    // Where the event before stopped: its reel, the timecode of its source there, and the
    // name of its clip, which a dissolve begins from.
    let mut before: Option<(String, String, String)> = None;
    // The media of each reel, the media whose timecode is counted at a rate of its own, and
    // whether the timecode of a source is not known.
    let mut reels: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut own_rates: Vec<String> = vec![];
    let mut unknown_start = false;
    // Whether a marker has more than a locator says.
    let mut more_than_a_place = false;
    if !timeline.markers.is_empty() {
        notes.push(Note {
            kind: NoteKind::Marker,
            place: Place::Timeline,
            reason: "the markers of the timeline are not in the EDL of a track: they are an \
                     EDL of their own"
                .into(),
        });
    }
    for (index, (start, item)) in items.iter().enumerate() {
        let clip = match item {
            Item::Clip(clip) if is_shown(clip) => clip,
            Item::Clip(clip) => {
                if !clip.enabled {
                    notes.push(Note {
                        kind: NoteKind::Disabled,
                        place: at(&clip.id),
                        reason: "the clip is not seen, and an EDL cannot say so: it is left \
                                 out, as a gap"
                            .into(),
                    });
                }
                continue;
            }
            Item::Transition(transition) => {
                let both = index
                    .checked_sub(1)
                    .is_some_and(|left| shown(left).is_some() && shown(index + 1).is_some());
                if !both {
                    notes.push(Note {
                        kind: NoteKind::Transition,
                        place: at(&transition.id),
                        reason: "the transition is at a clip that is left out of the EDL, \
                                 and is left out with it"
                            .into(),
                    });
                } else if transition.kind != TransitionKind::Dissolve {
                    notes.push(Note {
                        kind: NoteKind::Transition,
                        place: at(&transition.id),
                        reason: "an EDL has no dip: the transition is written as a dissolve \
                                 of its length"
                            .into(),
                    });
                }
                continue;
            }
            Item::Gap(_) => continue,
        };
        // The transition into the clip and the one out of it, each with a clip beyond it.
        let lead = match (index.checked_sub(2).and_then(shown), index.checked_sub(1)) {
            (Some(_), Some(between)) => match items[between].1 {
                Item::Transition(transition) => Some(transition),
                _ => None,
            },
            _ => None,
        };
        let tail = match (items.get(index + 1), shown(index + 2)) {
            (Some((_, Item::Transition(transition))), Some(_)) => Some(transition),
            _ => None,
        };
        // The frames of the clip that the event lasts, counted from the first of the clip:
        // from where a dissolve into it begins, to where a dissolve out of it begins.
        let first = lead.map_or(0, |transition| -transition.before);
        let end = (clip.length - tail.map_or(0, |transition| transition.before)).max(first);
        let sourced = source_of(timeline, clip, first, end, record);
        let of_picture = [
            (
                clip.transform.is_some(),
                NoteKind::Transform,
                "where its picture is put (its place, size, turn and opacity)",
            ),
            (clip.crop.is_some(), NoteKind::Crop, "its cropping"),
            (
                clip.composite.is_some(),
                NoteKind::Composite,
                "its composite mode",
            ),
        ];
        for (_, kind, what) in of_picture.iter().filter(|(there, _, _)| *there) {
            notes.push(Note {
                kind: *kind,
                place: at(&clip.id),
                reason: format!("{what} has no place in an EDL"),
            });
        }
        match &clip.content {
            Content::Media { .. } => {
                if let Some((media, _)) = &sourced.media {
                    let known = timeline.media.iter().find(|m| m.id == *media);
                    unknown_start |= known.is_some_and(|m| m.start.is_none());
                    let own_rate = known
                        .and_then(|m| m.video)
                        .filter(|picture| !picture.still && picture.rate != timeline.rate);
                    if let Some(picture) = own_rate.filter(|_| !own_rates.contains(media)) {
                        own_rates.push(media.clone());
                        notes.push(Note {
                            kind: NoteKind::Rate,
                            place: Place::Media(media.clone()),
                            reason: format!(
                                "its timecode is counted at its own rate, {}/{} frames a \
                                 second, and its events have a speed (M2) for it",
                                picture.rate.num, picture.rate.den
                            ),
                        });
                    }
                    let of_reel = reels.entry(sourced.reel.clone()).or_default();
                    if !of_reel.contains(media) {
                        of_reel.push(media.clone());
                    }
                }
                if matches!(clip.timing, Timing::Variable(_)) {
                    notes.push(Note {
                        kind: NoteKind::SpeedPoints,
                        place: at(&clip.id),
                        reason: "an EDL has one speed for a clip: the clip is written at the \
                                 one speed that shows the same range of its source"
                            .into(),
                    });
                }
            }
            _ => notes.push(Note {
                kind: NoteKind::Generator,
                place: at(&clip.id),
                reason: format!(
                    "a title or a colour has no source: it is written as an event of the \
                     reel {NO_REEL} with its name"
                ),
            }),
        }
        number += 1;
        let source_in = sourced.counting.format(sourced.source_in);
        let source_out = sourced.counting.format(sourced.source_out);
        let record_in = record.format(timeline.start.saturating_add(*start).saturating_add(first));
        let record_out = record.format(timeline.start.saturating_add(*start).saturating_add(end));
        let reel = &sourced.reel;
        text.push('\n');
        // The dissolve into the clip, with the event that it comes from. Writing to a `String`
        // never fails.
        let dissolve = lead.zip(before.as_ref());
        let _ = if let Some((transition, (from_reel, from_at, _))) = dissolve {
            writeln!(
                text,
                "{number:03}  {from_reel:<8} V     C        {from_at} {from_at} {record_in} \
                 {record_in}\n\
                 {number:03}  {reel:<8} V     D    {:03} {source_in} {source_out} {record_in} \
                 {record_out}",
                transition.length()
            )
        } else {
            writeln!(
                text,
                "{number:03}  {reel:<8} V     C        {source_in} {source_out} {record_in} \
                 {record_out}"
            )
        };
        if let Some((frames, from)) = sourced.motion {
            let from = sourced.counting.format(from);
            let _ = writeln!(
                text,
                "M2   {reel:<8}       {frames:05.1}                {from}"
            );
        }
        if let Some((_, (_, _, from_name))) = dissolve {
            let _ = writeln!(text, "* FROM CLIP NAME:  {from_name}");
            let _ = writeln!(text, "* TO CLIP NAME:  {}", line(&clip.name));
        } else {
            let _ = writeln!(text, "* FROM CLIP NAME:  {}", line(&clip.name));
        }
        if let Some((_, path)) = sourced.media.as_ref().filter(|(_, path)| !path.is_empty()) {
            let _ = writeln!(text, "* SOURCE FILE: {}", line(path));
        }
        // The markers of the clip, each at the timecode of the source that it is at.
        for marker in &clip.markers {
            let shown = sourced.shown_at(marker.at);
            more_than_a_place |= locator(&mut text, sourced.counting, shown, marker);
        }
        // The CDL of the clip, where one is given.
        let of_clip = grades.and_then(|(cdls, form)| {
            let cdl = cdls.get(&clip.id).or_else(|| {
                let (outer, inner) = clip.id.split_once('.')?;
                cdls.get(outer).or_else(|| cdls.get(inner))
            })?;
            Some((cdl, form))
        });
        if let Some((cdl, form)) = of_clip {
            let id = format!("{collection}.{number:03}");
            match form {
                CdlForm::Comments => {
                    for comment in cdl::edl_comments(cdl) {
                        let _ = writeln!(text, "{comment}");
                    }
                }
                CdlForm::Reference => {
                    let _ = writeln!(text, "*ASC_CC_XML {id}");
                }
            }
            corrections.push(Correction { id, cdl: *cdl });
        }
        before = Some((sourced.reel, source_out, line(&clip.name)));
    }
    if more_than_a_place {
        notes.push(Note {
            kind: NoteKind::Marker,
            place: Place::Timeline,
            reason: "a marker of an EDL is one place and one text: the length of a marker, \
                     and its note where it has a name too, are left out"
                .into(),
        });
    }
    for (reel, media) in &reels {
        if media.len() > 1 {
            notes.push(Note {
                kind: NoteKind::Reel,
                place: Place::Timeline,
                reason: format!(
                    "the reel {reel} is that of {} sources ({}): the SOURCE FILE of each event \
                     tells them apart",
                    media.len(),
                    media.join(", ")
                ),
            });
        }
    }
    if unknown_start {
        notes.push(Note {
            kind: NoteKind::SourceTimecode,
            place: Place::Timeline,
            reason: "the timecode of the sources is not known: each is counted from \
                     00:00:00:00, and its reel is made of the name of its file"
                .into(),
        });
    }
    if number > MOST_EVENTS {
        notes.push(Note {
            kind: NoteKind::Limit,
            place: Place::Timeline,
            reason: format!(
                "the track has {number} events, and the number of an event of an EDL has \
                 three digits: the events after 999 are numbered with four"
            ),
        });
    }
    Ok(Graded {
        edl: Exported { text, notes },
        corrections,
    })
}

/// A marker as a comment of an event, `* LOC:`, at frame `frame` as `counting` numbers it.
/// Whether it has more than the comment says: a length, or a note beside its name.
fn locator(text: &mut String, counting: Counting, frame: i64, marker: &Marker) -> bool {
    let at = counting.format(frame);
    let color = if marker.color.is_empty() {
        "RED".to_owned()
    } else {
        marker.color.to_uppercase()
    };
    let said = if marker.name.is_empty() {
        &marker.note
    } else {
        &marker.name
    };
    // Writing to a `String` never fails.
    let _ = writeln!(text, "* LOC: {at} {color:<7} {}", line(said));
    marker.length > 0 || (!marker.name.is_empty() && !marker.note.is_empty())
}

/// The colours of markers that `DaVinci` has, as it names them after `ResolveColor`.
const RESOLVE_COLORS: [&str; 16] = [
    "Blue", "Cyan", "Green", "Yellow", "Red", "Pink", "Purple", "Fuchsia", "Rose", "Lavender",
    "Sky", "Mint", "Lemon", "Sand", "Cocoa", "Cream",
];

/// The markers of `timeline` as the text of an EDL of markers, as `DaVinci` exports them and
/// imports them (see the module): an event of one frame for each, in the order of their
/// frames, and after it its note, its colour, its name and its length in frames (1 for a
/// marker of one place). A colour that `DaVinci` has not is written as blue, which is noted.
///
/// # Errors
/// The rate of the timeline has no timecode, or none that is drop-frame where the timeline's
/// is.
pub fn export_markers(timeline: &Timeline) -> Result<Exported, EdlError> {
    let record = Counting::of(timeline.rate, timeline.drop_frame)?;
    let kind = if record.is_drop_frame() {
        "DROP FRAME"
    } else {
        "NON-DROP FRAME"
    };
    let mut text = format!("TITLE: {}\nFCM: {kind}\n", line(&timeline.name));
    let mut notes = vec![];
    let mut markers: Vec<&Marker> = timeline.markers.iter().collect();
    markers.sort_by_key(|marker| marker.at);
    for (index, marker) in markers.iter().enumerate() {
        let known = RESOLVE_COLORS
            .iter()
            .find(|color| color.eq_ignore_ascii_case(&marker.color));
        if known.is_none() && !marker.color.is_empty() {
            notes.push(Note {
                kind: NoteKind::Marker,
                place: Place::Timeline,
                reason: format!(
                    "the colour {} of the marker {:?} is none of DaVinci's: it is written as \
                     blue",
                    marker.color, marker.name
                ),
            });
        }
        let frame = timeline.start.saturating_add(marker.at);
        let (at, after) = (record.format(frame), record.format(frame.saturating_add(1)));
        // Writing to a `String` never fails.
        let _ = writeln!(
            text,
            "\n{:03}  001      V     C        {at} {after} {at} {after}\n\
             {} |C:ResolveColor{} |M:{} |D:{}",
            index + 1,
            line(&marker.note),
            known.unwrap_or(&RESOLVE_COLORS[0]),
            line(&marker.name),
            marker.length.max(1)
        );
    }
    Ok(Exported { text, notes })
}

/// A marker of a list of markers: the frame of the timeline that it is at, counted from the
/// first of the timeline, and the track and the clip that it is of, which are empty for one
/// of the timeline.
struct Listed<'a> {
    frame: i64,
    marker: &'a Marker,
    track: &'a str,
    clip: &'a str,
}

/// A field of a line of CSV (RFC 4180): between quotes, with each quote of its own doubled,
/// where it has a comma, a quote or a line break.
fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// The markers of `timeline` and of its clips as a list of CSV (RFC 4180, its lines ended by
/// CR and LF), which a sheet opens: a line of heads, and a line for each marker in the order
/// of their frames, with its timecode in the timeline, its length in frames (1 for a marker
/// of one place), its colour as `DaVinci` names it (as the timeline names it, where it is
/// none of `DaVinci`'s), its name, its notes, and, of a marker of a clip, the track and the
/// name of the clip.
///
/// # Errors
/// The rate of the timeline has no timecode, or none that is drop-frame where the timeline's
/// is.
pub fn export_marker_csv(timeline: &Timeline) -> Result<Exported, EdlError> {
    let record = Counting::of(timeline.rate, timeline.drop_frame)?;
    let of_timeline = timeline.markers.iter().map(|marker| Listed {
        frame: marker.at,
        marker,
        track: "",
        clip: "",
    });
    let mut rows: Vec<Listed<'_>> = of_timeline.collect();
    for track in &timeline.tracks {
        for (at, item) in track.placed() {
            let Item::Clip(clip) = item else {
                continue;
            };
            rows.extend(clip.markers.iter().map(move |marker| Listed {
                frame: at.saturating_add(marker.at),
                marker,
                track: &track.id,
                clip: &clip.name,
            }));
        }
    }
    // Those of one frame stay as they were: of the timeline, then of the tracks in order.
    rows.sort_by_key(|row| row.frame);
    let mut text = String::from("Timecode,Frames,Color,Name,Notes,Track,Clip\r\n");
    for row in rows {
        let known = RESOLVE_COLORS
            .iter()
            .find(|color| color.eq_ignore_ascii_case(&row.marker.color));
        let color = known.copied().unwrap_or(row.marker.color.as_str());
        let at = record.format(timeline.start.saturating_add(row.frame));
        // Writing to a `String` never fails.
        let _ = write!(
            text,
            "{at},{},{},{},{},{},{}",
            row.marker.length.max(1),
            csv_field(color),
            csv_field(&row.marker.name),
            csv_field(&row.marker.note),
            csv_field(row.track),
            csv_field(row.clip)
        );
        text.push_str("\r\n");
    }
    Ok(Exported {
        text,
        notes: vec![],
    })
}

/// Whether a clip is one that an EDL shows: one that is seen, and no subtitle.
fn is_shown(clip: &Clip) -> bool {
    clip.enabled && !matches!(clip.content, Content::Subtitle { .. })
}

/// A text on one line: its line breaks as spaces.
fn line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

/// What the frames of `clip` from its frame `first` up to `end`, counted from the first of the
/// clip, show of its source: `first` is below 0 where a dissolve into it begins before it.
/// `record` is how the timeline counts.
fn source_of(timeline: &Timeline, clip: &Clip, first: i64, end: i64, record: Counting) -> Sourced {
    let no_source = || Sourced {
        reel: NO_REEL.to_owned(),
        media: None,
        counting: record,
        source_in: 0,
        source_out: end - first,
        motion: None,
        shown_first: -first,
        pace: (1, 1),
    };
    let Content::Media { media, range } = &clip.content else {
        return no_source();
    };
    let Some(found) = timeline.media.iter().find(|m| m.id == *media) else {
        return no_source();
    };
    let reel = found.reel.clone().unwrap_or_else(|| reel_name(&found.path));
    let file = Some((found.id.clone(), found.path.clone()));
    let begins = found.start.unwrap_or(0);
    // The rate that the frames of the source are counted at: that of its picture, where it
    // has pictures that follow one another at a rate that timecode counts.
    let pictures = found
        .video
        .filter(|picture| !picture.still)
        .map(|picture| picture.rate);
    let Some(rate) = pictures else {
        // A still is one picture, shown for as long as the event lasts.
        return Sourced {
            reel,
            media: file,
            source_in: begins,
            source_out: begins.saturating_add(end - first),
            shown_first: begins.saturating_sub(first),
            ..no_source()
        };
    };
    let (rate, counting) =
        match Counting::of(rate, found.drop_frame).or_else(|_| Counting::of(rate, false)) {
            Ok(counting) => (rate, counting),
            Err(_) => (timeline.rate, record),
        };
    let base = f64::from(record.base());
    let from = range.first_frame(rate);
    // Beside what the event shows: the frame that the first frame of the clip shows, and
    // the frames of the source in each frame of the clip.
    let (source_in, source_out, motion, shown_first, pace) = match &clip.timing {
        Timing::Constant(speed) => {
            // The frames of the source in a frame of the timeline, as a fraction.
            let over = i128::from(speed.num.unsigned_abs())
                * i128::from(rate.num)
                * i128::from(timeline.rate.den);
            let under =
                i128::from(speed.den) * i128::from(rate.den) * i128::from(timeline.rate.num);
            let down = |frames: i64| whole((i128::from(frames) * over).div_euclid(under));
            let up = |frames: i64| whole(-(-i128::from(frames) * over).div_euclid(under));
            #[allow(
                clippy::cast_precision_loss,
                reason = "a speed, written with one decimal"
            )]
            let played = over as f64 / under as f64 * base;
            if speed.is_backward() {
                // Backward, its frame `k` shows what its frame `length - 1 - k` shows forward.
                let (source_in, source_out) = (
                    from.saturating_add(down(clip.length - end)),
                    from.saturating_add(up(clip.length - first)),
                );
                let last = from.saturating_add(up(clip.length)) - 1;
                let motion = Some((-played, source_out - 1));
                (source_in, source_out, motion, last, (-over, under))
            } else {
                let source_in = from.saturating_add(down(first));
                let motion = (over != under).then_some((played, source_in));
                let source_out = from.saturating_add(up(end));
                (source_in, source_out, motion, from, (over, under))
            }
        }
        Timing::Freeze => (
            from,
            from.saturating_add(1),
            Some((0.0, from)),
            from,
            (0, 1),
        ),
        Timing::Variable(_) => {
            let to = range.end_frame(rate);
            #[allow(
                clippy::cast_precision_loss,
                reason = "a speed, written with one decimal"
            )]
            let played = (to - from) as f64 / clip.length.max(1) as f64 * base;
            let motion = (to - from != clip.length).then_some((played, from));
            let pace = (i128::from(to - from), i128::from(clip.length.max(1)));
            (from, to, motion, from, pace)
        }
    };
    Sourced {
        reel,
        media: file,
        counting,
        source_in: begins.saturating_add(source_in.max(0)),
        source_out: begins.saturating_add(source_out.max(0)),
        motion: motion.map(|(played, from)| (played, begins.saturating_add(from.max(0)))),
        shown_first: begins.saturating_add(shown_first),
        pace,
    }
}

/// A count as a whole number of frames, the most there is where it is more.
fn whole(count: i128) -> i64 {
    i64::try_from(count).unwrap_or(if count < 0 { i64::MIN } else { i64::MAX })
}

#[cfg(test)]
pub(crate) mod tests {
    use clavilux_model::{Project, Rate};

    use super::*;
    use crate::from_model;

    /// The project that has every kind of thing of a cut, at 25 frames a second.
    fn cut() -> Project {
        from_model::tests::cut()
    }

    /// The timeline of `project` from `01:00:00:00` at 25 frames a second.
    fn at_one_hour(project: &Project) -> Timeline {
        from_model::tests::starting(project, 90000, false)
    }

    /// The EDL of the track of picture of [`cut`], written by hand: a clip up to where a
    /// dissolve begins, the dissolve into a clip at twice its speed, a title, a clip that
    /// plays backward, a freeze frame, and a clip with speed points at its mean speed.
    pub(crate) const CUT: &str = "\
TITLE: Timeline 1
FCM: NON-DROP FRAME

001  talk     V     C        00:00:00:00 00:00:01:10 01:00:00:10 01:00:01:20
* FROM CLIP NAME:  talk.mp4
* SOURCE FILE: C:/media/talk.mp4

002  talk     V     C        00:00:01:10 00:00:01:10 01:00:01:20 01:00:01:20
002  talk     V     D    010 00:00:01:15 00:00:04:00 01:00:01:20 01:00:03:00
M2   talk           050.0                00:00:01:15
* FROM CLIP NAME:  talk.mp4
* TO CLIP NAME:  talk.mp4
* SOURCE FILE: C:/media/talk.mp4

003  AX       V     C        00:00:00:00 00:00:00:20 01:00:03:05 01:00:04:00
* FROM CLIP NAME:  The Talk

004  talk     V     C        00:00:04:00 00:00:06:00 01:00:04:00 01:00:06:00
M2   talk           -25.0                00:00:05:24
* FROM CLIP NAME:  talk.mp4
* SOURCE FILE: C:/media/talk.mp4

005  talk     V     C        00:00:06:00 00:00:06:01 01:00:06:00 01:00:07:05
M2   talk           000.0                00:00:06:00
* FROM CLIP NAME:  talk.mp4
* SOURCE FILE: C:/media/talk.mp4

006  talk     V     C        00:00:00:00 00:00:03:05 01:00:07:05 01:00:08:20
M2   talk           050.0                00:00:00:00
* FROM CLIP NAME:  talk.mp4
* SOURCE FILE: C:/media/talk.mp4
";

    #[test]
    fn a_track_is_written_as_the_edl_that_was_written_by_hand() {
        let exported = export(&at_one_hour(&cut()), "V1").unwrap();
        assert_eq!(exported.text, CUT);
        let noted: Vec<_> = exported
            .notes
            .iter()
            .map(|note| (note.kind.name(), note.place.clone()))
            .collect();
        let on_picture = |item: &str| Place::Item {
            track: "V1".into(),
            item: item.into(),
        };
        assert_eq!(
            noted,
            [
                ("track", Place::Timeline),
                ("generator", on_picture("c3")),
                ("speed_points", on_picture("c6")),
                ("source_timecode", Place::Timeline),
            ]
        );
        assert!(exported.notes[0]
            .reason
            .contains("A1, S1 of the timeline are not in it"));
    }

    /// A line of an event, as the small reader of these tests reads it.
    #[derive(Debug, PartialEq)]
    struct Line {
        number: u32,
        reel: String,
        channel: String,
        /// `C`, or `D` with the frames of the dissolve.
        transition: (String, Option<i64>),
        source: (String, String),
        record: (String, String),
    }

    /// An event: its lines, the speed of its `M2` (the frames a second and the timecode), and
    /// its comments.
    #[derive(Debug, Default, PartialEq)]
    struct Event {
        lines: Vec<Line>,
        motion: Option<(f64, String)>,
        comments: Vec<String>,
    }

    /// An EDL as it is read: its title, the kind of its timecode, and its events.
    #[derive(Debug, Default, PartialEq)]
    struct Read {
        title: String,
        drop_frame: bool,
        events: Vec<Event>,
    }

    /// A small reader of CMX 3600, of what these tests write: the importer comes later.
    fn read(text: &str) -> Read {
        let mut read = Read::default();
        for row in text.lines() {
            let words: Vec<&str> = row.split_whitespace().collect();
            if let Some(title) = row.strip_prefix("TITLE: ") {
                read.title = title.to_owned();
            } else if let Some(kind) = row.strip_prefix("FCM: ") {
                read.drop_frame = match kind {
                    "DROP FRAME" => true,
                    "NON-DROP FRAME" => false,
                    other => panic!("an FCM of {other:?}"),
                };
            } else if row.starts_with('*') {
                let event = read.events.last_mut().expect("a comment after an event");
                event.comments.push(row.to_owned());
            } else if words.first() == Some(&"M2") {
                let [_, _reel, played, from] = words.as_slice() else {
                    panic!("an M2 of four words: {row:?}");
                };
                let event = read.events.last_mut().expect("an M2 after an event");
                event.motion = Some((played.parse().unwrap(), (*from).to_owned()));
            } else if !words.is_empty() {
                let number: u32 = words[0].parse().expect("the number of an event");
                let (transition, times) = match words[3] {
                    "C" => (("C".to_owned(), None), &words[4..]),
                    "D" => (
                        ("D".to_owned(), Some(words[4].parse().unwrap())),
                        &words[5..],
                    ),
                    other => panic!("a transition of {other:?}"),
                };
                let [source_in, source_out, record_in, record_out] = times else {
                    panic!("four timecodes: {row:?}");
                };
                let line = Line {
                    number,
                    reel: words[1].to_owned(),
                    channel: words[2].to_owned(),
                    transition,
                    source: ((*source_in).to_owned(), (*source_out).to_owned()),
                    record: ((*record_in).to_owned(), (*record_out).to_owned()),
                };
                // A second line of one number is of the same event: a dissolve.
                let same = read
                    .events
                    .last_mut()
                    .filter(|event| event.lines[0].number == number);
                if let Some(event) = same {
                    event.lines.push(line);
                } else {
                    read.events.push(Event {
                        lines: vec![line],
                        ..Event::default()
                    });
                }
            }
        }
        read
    }

    #[test]
    fn the_edl_is_read_back_as_the_events_of_its_track() {
        let timeline = at_one_hour(&cut());
        let read = read(&export(&timeline, "V1").unwrap().text);
        assert_eq!(read.title, "Timeline 1");
        assert!(!read.drop_frame);
        // An event for each clip, numbered from 1, all of picture.
        let track = &timeline.tracks[0];
        let clips: Vec<(i64, &Clip)> = track
            .placed()
            .filter_map(|(start, item)| match item {
                Item::Clip(clip) => Some((start, &**clip)),
                _ => None,
            })
            .collect();
        assert_eq!(read.events.len(), clips.len());
        let counting = Counting::of(timeline.rate, false).unwrap();
        let frame = |text: &str| counting.parse(text).unwrap();
        for (index, (event, (start, clip))) in read.events.iter().zip(&clips).enumerate() {
            let last = event.lines.last().unwrap();
            assert!(event.lines.iter().all(|line| line.channel == "V"));
            assert_eq!(usize::try_from(last.number).unwrap(), index + 1);
            // It ends where its clip ends, or where the dissolve out of it begins; and it
            // begins where its clip begins, or where the dissolve into it does.
            let ends = frame(&last.record.1) - timeline.start;
            let begins = frame(&last.record.0) - timeline.start;
            let (into, out_of) = match clip.id.as_str() {
                "c1" => (0, 5),
                "c2" => (5, 0),
                _ => (0, 0),
            };
            assert_eq!(begins, start - into, "{}", clip.id);
            assert_eq!(ends, start + clip.length - out_of, "{}", clip.id);
            // What it shows of its source lasts what it lasts on the record, at its speed.
            let shown = frame(&last.source.1) - frame(&last.source.0);
            #[allow(clippy::cast_precision_loss, reason = "a few frames")]
            let wanted = match &event.motion {
                Some((played, _)) if played.abs() < f64::EPSILON => 1.0,
                Some((played, _)) => (ends - begins) as f64 * played.abs() / 25.0,
                None => (ends - begins) as f64,
            };
            #[allow(clippy::cast_precision_loss, reason = "a few frames")]
            let shown = shown as f64;
            assert!(
                (shown - wanted).abs() < 1.0,
                "{}: {shown} of {wanted}",
                clip.id
            );
            assert!(event.comments[0].starts_with("* FROM CLIP NAME:  "));
        }
        // The dissolve: a cut of no length to the clip that it comes from, where that clip
        // had come to, and then the clip that it goes to, for as long as the transition.
        let dissolve = &read.events[1];
        let [from, to] = dissolve.lines.as_slice() else {
            panic!("two lines");
        };
        assert_eq!(from.transition, ("C".to_owned(), None));
        assert_eq!(from.source.0, from.source.1);
        assert_eq!(from.record.0, from.record.1);
        assert_eq!(from.source.0, read.events[0].lines[0].source.1);
        assert_eq!(from.record.0, read.events[0].lines[0].record.1);
        assert_eq!(to.transition, ("D".to_owned(), Some(10)));
        assert_eq!(to.record.0, from.record.0);
        assert_eq!(
            dissolve.comments,
            [
                "* FROM CLIP NAME:  talk.mp4",
                "* TO CLIP NAME:  talk.mp4",
                "* SOURCE FILE: C:/media/talk.mp4",
            ]
        );
        // The gaps are where the record goes on with no event.
        assert_eq!(read.events[0].lines[0].record.0, "01:00:00:10");
        assert_eq!(read.events[1].lines[1].record.1, "01:00:03:00");
        assert_eq!(read.events[2].lines[0].record.0, "01:00:03:05");
    }

    /// A project of one track of picture at 29.97 frames a second, whose media is of that
    /// rate too, with `clips` on it.
    fn at_29_97(clips: Vec<clavilux_model::Clip>) -> Project {
        let rate = Rate {
            num: 30000,
            den: 1001,
        };
        let mut project = Project::sample();
        project.media[0].facts.video.as_mut().unwrap().rate = rate;
        project.timelines[0].rate = rate;
        let picture = clavilux_model::Track::new("V1", clavilux_model::TrackKind::Video);
        project.timelines[0].tracks = vec![picture.with_clips(clips).into()];
        project
    }

    fn of_media(id: &str, start: i64, length: i64) -> clavilux_model::Clip {
        let from = clavilux_model::Time {
            ticks: 0,
            scale: 15360,
        };
        clavilux_model::Clip::of_media(id, "m1", from, start, length)
    }

    #[test]
    fn drop_frame_timecode_is_said_and_written_with_semicolons() {
        let project = at_29_97(vec![of_media("c1", 1790, 20)]);
        let mut timeline = from_model::tests::starting(&project, 107_892, true);
        let mixed = export(&timeline, "V1").unwrap();
        assert!(mixed
            .text
            .contains("00:00:00:00 00:00:00:20 01:00:59;20 01:01:00;12"));
        timeline.media[0].drop_frame = true;
        let exported = export(&timeline, "V1").unwrap();
        // The record goes over the minute, where two numbers are left out.
        assert_eq!(
            exported.text,
            "\
TITLE: Timeline 1
FCM: DROP FRAME

001  talk     V     C        00:00:00;00 00:00:00;20 01:00:59;20 01:01:00;12
* FROM CLIP NAME:  talk.mp4
* SOURCE FILE: C:/media/talk.mp4
"
        );
        assert!(read(&exported.text).drop_frame);
        // The same frames, non-drop.
        let timeline = from_model::tests::starting(&project, 108_000, false);
        let text = export(&timeline, "V1").unwrap().text;
        assert!(text.contains("FCM: NON-DROP FRAME\n"));
        assert!(text.contains(" 00:00:00:00 00:00:00:20 01:00:59:20 01:01:00:10\n"));
    }

    #[test]
    fn media_of_another_rate_is_counted_at_its_own_and_has_a_speed() {
        // Two seconds of media of 25 frames a second on a timeline of 30.
        let mut project = Project::sample();
        project.timelines[0].rate = Rate { num: 30, den: 1 };
        let picture = clavilux_model::Track::new("V1", clavilux_model::TrackKind::Video);
        project.timelines[0].tracks = vec![picture.with_clips(vec![of_media("c1", 0, 60)]).into()];
        let timeline = from_model::timeline(&project, "t1").unwrap();
        let text = export(&timeline, "V1").unwrap().text;
        assert!(text.contains(
            "001  talk     V     C        00:00:00:00 00:00:02:00 00:00:00:00 00:00:02:00\n\
             M2   talk           025.0                00:00:00:00\n"
        ));
    }

    #[test]
    fn a_clip_that_is_not_seen_is_left_out_with_its_transition() {
        let mut project = cut();
        project.timelines[0].tracks[0].clips[1].enabled = false;
        let timeline = at_one_hour(&project);
        let exported = export(&timeline, "V1").unwrap();
        let read = read(&exported.text);
        // The first clip is whole again, and the second is a gap.
        assert_eq!(read.events.len(), 5);
        let first = &read.events[0].lines[0];
        assert_eq!(first.transition.0, "C");
        assert_eq!(
            first.record,
            ("01:00:00:10".to_owned(), "01:00:02:00".to_owned())
        );
        assert_eq!(read.events[1].lines[0].reel, "AX");
        assert!(read.events.iter().all(|event| event.lines.len() == 1));
        let noted: Vec<_> = exported
            .notes
            .iter()
            .filter(|note| matches!(note.kind, NoteKind::Disabled | NoteKind::Transition))
            .map(|note| (note.kind, note.place.clone()))
            .collect();
        let on_picture = |item: &str| Place::Item {
            track: "V1".into(),
            item: item.into(),
        };
        assert_eq!(
            noted,
            [
                (NoteKind::Transition, on_picture("x1")),
                (NoteKind::Disabled, on_picture("c2")),
            ]
        );
    }

    fn marker(at: i64, length: i64, color: &str, name: &str, note: &str) -> Marker {
        Marker {
            at,
            length,
            color: color.into(),
            name: name.into(),
            note: note.into(),
        }
    }

    /// The clip `id` of the track of picture of `timeline`.
    fn clip_mut<'a>(timeline: &'a mut Timeline, id: &str) -> &'a mut Clip {
        timeline.tracks[0]
            .items
            .iter_mut()
            .find_map(|item| match item {
                Item::Clip(clip) if clip.id == id => Some(&mut **clip),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn the_markers_of_a_clip_are_locators_at_the_timecode_of_its_source() {
        let mut timeline = at_one_hour(&cut());
        // Six frames into the clip that plays twice as fast from frame 50 of its source.
        clip_mut(&mut timeline, "c2").markers = vec![marker(6, 0, "green", "Smile", "")];
        // Four frames into the title, which has no source but its own frames.
        clip_mut(&mut timeline, "c3").markers = vec![marker(4, 0, "", "", "a note alone")];
        // Ten frames into the clip that plays backward from frame 149, and at its last.
        clip_mut(&mut timeline, "c4").markers = vec![
            marker(10, 0, "YELLOW", "Turn", ""),
            marker(49, 0, "PURPLE", "End", ""),
        ];
        // Anywhere in a freeze frame is its one picture.
        clip_mut(&mut timeline, "c5").markers = vec![marker(20, 0, "CYAN", "Held", "")];
        let exported = export(&timeline, "V1").unwrap();
        for lines in [
            "* SOURCE FILE: C:/media/talk.mp4\n* LOC: 00:00:02:12 GREEN   Smile\n",
            "* FROM CLIP NAME:  The Talk\n* LOC: 00:00:00:04 RED     a note alone\n",
            "* LOC: 00:00:05:14 YELLOW  Turn\n* LOC: 00:00:04:00 PURPLE  End\n",
            "* LOC: 00:00:06:00 CYAN    Held\n",
        ] {
            assert!(exported.text.contains(lines), "{lines}\n{}", exported.text);
        }
        assert!(!exported
            .notes
            .iter()
            .any(|note| note.kind == NoteKind::Marker));
        // A length, or a note beside a name, is more than a locator says.
        clip_mut(&mut timeline, "c5").markers[0].note = "the last picture".into();
        let exported = export(&timeline, "V1").unwrap();
        assert!(exported.text.contains("* LOC: 00:00:06:00 CYAN    Held\n"));
        let said = exported
            .notes
            .iter()
            .find(|note| note.kind == NoteKind::Marker && note.place == Place::Timeline);
        assert!(said
            .unwrap()
            .reason
            .contains("its note where it has a name too"));
    }

    /// The EDL of the markers of [`the_markers_of_a_timeline_are_an_edl_of_their_own`],
    /// written by hand in the form of `DaVinci`.
    pub(crate) const MARKERS: &str = "\
TITLE: Timeline 1
FCM: NON-DROP FRAME

001  001      V     C        01:00:00:10 01:00:00:11 01:00:00:10 01:00:00:11
 |C:ResolveColorBlue |M: |D:25

002  001      V     C        01:00:02:10 01:00:02:11 01:00:02:10 01:00:02:11
check the cut |C:ResolveColorBlue |M:Scene 2 |D:1

003  001      V     C        01:00:04:00 01:00:04:01 01:00:04:00 01:00:04:01
 |C:ResolveColorSand |M:Sandy |D:1
";

    fn marked() -> Timeline {
        let mut timeline = at_one_hour(&cut());
        timeline.markers = vec![
            marker(60, 0, "BLUE", "Scene 2", "check the cut"),
            marker(10, 25, "ORANGE", "", ""),
            marker(100, 0, "sand", "Sandy", ""),
        ];
        timeline
    }

    #[test]
    fn the_markers_of_a_timeline_are_an_edl_of_their_own() {
        let timeline = marked();
        let exported = export_markers(&timeline).unwrap();
        assert_eq!(exported.text, MARKERS);
        // Orange is none of the colours of DaVinci.
        let [note] = exported.notes.as_slice() else {
            panic!("one note: {:?}", exported.notes);
        };
        assert_eq!(note.kind, NoteKind::Marker);
        assert!(note.reason.contains("ORANGE"));
        // The EDL of a track says that they are apart, and has none of them.
        let of_track = export(&timeline, "V1").unwrap();
        assert_eq!(of_track.text, CUT);
        let said = of_track
            .notes
            .iter()
            .find(|note| note.kind == NoteKind::Marker);
        assert!(said.unwrap().reason.contains("an EDL of their own"));
        // A timeline with none is an EDL of no event.
        let empty = export_markers(&at_one_hour(&cut())).unwrap();
        assert_eq!(empty.text, "TITLE: Timeline 1\nFCM: NON-DROP FRAME\n");
    }

    #[test]
    fn the_markers_of_a_timeline_and_of_its_clips_are_a_list_of_csv() {
        let mut timeline = marked();
        // Five frames into the first clip, which begins at frame 10 of the timeline.
        clip_mut(&mut timeline, "c1").markers =
            vec![marker(5, 0, "RED", "He said \"no\"", "one,\ntwo")];
        let exported = export_marker_csv(&timeline).unwrap();
        let lines = [
            "Timecode,Frames,Color,Name,Notes,Track,Clip",
            "01:00:00:10,25,ORANGE,,,,",
            "01:00:00:15,1,Red,\"He said \"\"no\"\"\",\"one,\ntwo\",V1,talk.mp4",
            "01:00:02:10,1,Blue,Scene 2,check the cut,,",
            "01:00:04:00,1,Sand,Sandy,,,",
            "",
        ];
        assert_eq!(exported.text, lines.join("\r\n"));
        assert_eq!(exported.notes.len(), 0);
        // A timeline with none is the heads alone.
        let empty = export_marker_csv(&at_one_hour(&cut())).unwrap();
        assert_eq!(
            empty.text,
            "Timecode,Frames,Color,Name,Notes,Track,Clip\r\n"
        );
        assert_eq!(csv_field("plain text"), "plain text");
    }

    #[test]
    fn where_a_picture_is_put_has_no_place_in_an_edl() {
        let mut project = cut();
        let first = &mut project.timelines[0].tracks[0].clips[0];
        first.transform.scale = clavilux_model::Param::Fixed(1.5);
        first.crop.left = clavilux_model::Param::Fixed(0.1);
        first.composite = clavilux_model::Composite::Screen;
        let exported = export(&at_one_hour(&project), "V1").unwrap();
        assert_eq!(exported.text, CUT);
        let noted: Vec<_> = exported
            .notes
            .iter()
            .filter(|note| matches!(&note.place, Place::Item { item, .. } if item == "c1"))
            .map(|note| note.kind.name())
            .collect();
        assert_eq!(noted, ["transform", "crop", "composite"]);
    }

    #[test]
    fn the_cdl_of_a_clip_is_written_after_its_event_and_read_back() {
        let timeline = at_one_hour(&cut());
        let warm = Cdl {
            slope: [1.1, 1.0, 0.9],
            offset: [0.01, 0.0, -0.01],
            power: [1.0; 3],
            saturation: 0.8,
        };
        let mut cdls = BTreeMap::new();
        cdls.insert("c1".to_owned(), warm);
        cdls.insert("c4".to_owned(), Cdl::IDENTITY);
        // One of a clip that the track has not is left out.
        cdls.insert("c7".to_owned(), warm);
        let options = Options {
            rate: Rate { num: 25, den: 1 },
            start: None,
        };
        let graded = export_graded(&timeline, "V1", &cdls, CdlForm::Comments).unwrap();
        let text = &graded.edl.text;
        assert!(text.contains(
            "* SOURCE FILE: C:/media/talk.mp4\n\
             *ASC_SOP (1.100000 1.000000 0.900000)(0.010000 0.000000 -0.010000)\
             (1.000000 1.000000 1.000000)\n\
             *ASC_SAT 0.800000\n\n002  talk"
        ));
        // Without them it is the EDL that it was.
        let plain = text
            .lines()
            .filter(|row| !row.starts_with("*ASC_"))
            .fold(String::new(), |plain, row| plain + row + "\n");
        assert_eq!(plain, CUT);
        // Each is named by the timeline and the number of its event.
        let ids: Vec<_> = graded.corrections.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["Timeline_1.001", "Timeline_1.004"]);
        assert_eq!(graded.corrections[0].cdl, warm);
        // The clips of an EDL that is read are numbered as they come: these are its first
        // and its fourth.
        let read = import(text, &options).unwrap();
        let of: Vec<_> = read.cdls.iter().collect();
        assert_eq!(
            of,
            [
                (&"c1".to_owned(), &warm),
                (&"c4".to_owned(), &Cdl::IDENTITY)
            ]
        );
        assert!(read.cdl_references.is_empty());
        // By their ids, the collection goes beside the EDL.
        let graded = export_graded(&timeline, "V1", &cdls, CdlForm::Reference).unwrap();
        let text = &graded.edl.text;
        assert!(text.contains("* SOURCE FILE: C:/media/talk.mp4\n*ASC_CC_XML Timeline_1.001\n"));
        assert!(!text.contains("*ASC_SOP"));
        let collection = cdl::write_ccc(&graded.corrections);
        assert_eq!(cdl::read_xml(&collection).unwrap(), graded.corrections);
        let read = import(text, &options).unwrap();
        assert!(read.cdls.is_empty());
        let named: Vec<_> = read
            .cdl_references
            .iter()
            .map(|(clip, id)| (clip.as_str(), id.as_str()))
            .collect();
        assert_eq!(named, [("c1", "Timeline_1.001"), ("c4", "Timeline_1.004")]);
        // With no CDL given it is the EDL of the track.
        let none = export_graded(&timeline, "V1", &BTreeMap::new(), CdlForm::Comments).unwrap();
        assert_eq!(none.edl, export(&timeline, "V1").unwrap());
        assert_eq!(none.corrections, Vec::<Correction>::new());
    }

    #[test]
    fn a_dip_is_written_as_a_dissolve_and_noted() {
        let mut timeline = at_one_hour(&cut());
        for item in &mut timeline.tracks[0].items {
            if let Item::Transition(transition) = item {
                transition.kind = TransitionKind::DipToWhite;
            }
        }
        let exported = export(&timeline, "V1").unwrap();
        assert_eq!(exported.text, CUT);
        let note = exported
            .notes
            .iter()
            .find(|note| note.kind == NoteKind::Transition)
            .unwrap();
        assert!(note.reason.contains("written as a dissolve"));
    }

    #[test]
    fn two_sources_of_one_reel_are_noted() {
        let mut project = cut();
        let mut other = project.media[0].clone();
        other.id = "m2".into();
        other.path = "D:/day 2/talk.mov".into();
        other.name = "talk.mov".into();
        project.media.push(other);
        let backward = &mut project.timelines[0].tracks[0].clips[3];
        backward.source = clavilux_model::Source::Media {
            media: "m2".into(),
            source_in: backward.source_in().unwrap(),
        };
        let exported = export(&at_one_hour(&project), "V1").unwrap();
        assert!(exported.text.contains("* SOURCE FILE: D:/day 2/talk.mov\n"));
        let note = exported
            .notes
            .iter()
            .find(|note| note.kind == NoteKind::Reel)
            .unwrap();
        assert!(note
            .reason
            .contains("the reel talk is that of 2 sources (m1, m2)"));
    }

    #[test]
    fn a_reel_of_the_media_and_the_timecode_of_its_first_frame_are_used_where_known() {
        let mut timeline = at_one_hour(&cut());
        timeline.media[0].reel = Some("A001C003".into());
        // The source begins at 10:00:00:00.
        timeline.media[0].start = Some(900_000);
        let exported = export(&timeline, "V1").unwrap();
        assert!(exported.text.contains(
            "001  A001C003 V     C        10:00:00:00 10:00:01:10 01:00:00:10 01:00:01:20\n"
        ));
        assert!(exported
            .text
            .contains("M2   A001C003       -25.0                10:00:05:24\n"));
        assert!(!exported
            .notes
            .iter()
            .any(|note| note.kind == NoteKind::SourceTimecode));
    }

    #[test]
    fn a_reel_is_made_of_the_name_of_a_file() {
        let reels = [
            ("C:/media/talk.mp4", "talk"),
            ("C:\\media\\A001_C003 take 2.mov", "A001_C00"),
            ("interview.final.v2.mov", "intervie"),
            ("2026-11-20 14.03.55.mp4", "20261120"),
            ("/Volumes/Card/CLIP0001", "CLIP0001"),
            (".hidden", "hidden"),
            ("D:/素材/采访.mp4", "AX"),
            ("", "AX"),
        ];
        for (file, reel) in reels {
            assert_eq!(reel_name(file), reel, "{file:?}");
        }
    }

    #[test]
    fn only_a_track_of_picture_of_the_timeline_is_written() {
        let timeline = at_one_hour(&cut());
        assert_eq!(
            export(&timeline, "V2").unwrap_err(),
            EdlError::NoTrack("V2".into())
        );
        assert_eq!(
            export(&timeline, "A1").unwrap_err(),
            EdlError::NotPicture("A1".into())
        );
        assert_eq!(
            export(&timeline, "S1").unwrap_err(),
            EdlError::NotPicture("S1".into())
        );
        let mut dropping = timeline;
        dropping.drop_frame = true;
        assert!(matches!(
            export(&dropping, "V1"),
            Err(EdlError::Timecode(TimecodeError::NoDropFrame { .. }))
        ));
    }
}
