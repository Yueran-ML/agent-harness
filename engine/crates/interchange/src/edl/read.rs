//! A CMX 3600 EDL read into a timeline.
//!
//! An EDL says neither the rate of its frames nor where its timeline begins: both are given
//! ([`Options`]), as `DaVinci` reads an EDL at the rate of the timeline that it is put on
//! (Reference Manual 20, p. 1197). Where no start is given, the timeline begins at the record
//! timecode of its first event, or at the hour of it where the event is within the first
//! minute of that hour, so that an EDL from `01:00:00:10` has a gap of ten frames before its
//! first clip.
//!
//! # What is read
//!
//! - **The head.** `TITLE:`, the name of the timeline, and `FCM:`, drop-frame or not, which
//!   may change on the way: each event is counted as the `FCM` before it says. A file that
//!   says drop-frame at a rate that has none is counted non-drop, which is noted.
//! - **An event.** Its number, its reel, its channels, its transition and its four timecodes,
//!   by the words of its line, however many blanks or tabs lie between them: a clip of
//!   picture on `V1` for `V`, and of sound on `A1` for `A` and `AA` and on `A2` for `A2`; both,
//!   linked, for `B`, `A/V`, `AA/V` and `A2/V`; nothing, and a note, for `NONE` and for
//!   channels beyond the second (`A3`, an `AUD` line). The record timecodes say where the clip
//!   lies and how long it lasts; what lies between two events is a gap, whatever order the
//!   events are written in, and an event that begins before the one before it ends is
//!   refused, with the number of its line.
//! - **The reel.** `BL` is black, and takes its frames as a gap; `AX` is no reel. Events of
//!   one reel, one source file and one clip name are of one media.
//! - **A dissolve** (`D` and its frames, after a line of the same number that cuts to the clip
//!   that it comes from) is a transition that begins at its cut. A wipe (`W` and a number) is
//!   read as a dissolve, and a key (`K`, `KB`, `KO`) is not read: its background is a clip,
//!   and its other lines are left out; both are noted. A dissolve from black, or after a
//!   gap, is left out and noted.
//! - **A change of speed** (`M2`): the frames of the source played in a second over the
//!   frames that the EDL counts in a second, below 0 backward and 0 a freeze frame. An event
//!   with none whose source lasts otherwise than its record is played at the speed that shows
//!   it all, which is noted.
//! - **Comments**, with or without their star and whatever their case: `FROM CLIP NAME` and
//!   `TO CLIP NAME`, the name of the clip (of a dissolve, the clip that it goes to);
//!   `SOURCE FILE`, and `FROM CLIP` and `FROM FILE` as Avid and Nucoda write them, the file of
//!   the source; `LOC`, a marker of the clip at a timecode of its source (or of its record,
//!   where it lies there and not in its source); `ASC_SOP` and `ASC_SAT`, the CDL of the
//!   event, and `ASC_CC_XML`, the id of its CDL in a collection, which are kept for each clip
//!   ([`Read::cdls`], [`Read::cdl_references`]).
//! - **Markers of the timeline**, as `DaVinci` writes them: an event followed by a line of
//!   the form `note |C:ResolveColorBlue |M:name |D:1` is a marker at its record timecode,
//!   and no clip.
//!
//! A byte order mark, the line ends of DOS, tabs and lower case are all read. The timecode
//! of a source is kept as it is written: the media of an EDL has no start of its own, and its
//! clips begin so many frames after `00:00:00:00`, at the rate of the timeline.

use std::collections::BTreeMap;

use clavilux_model::{Rate, Time};

use super::EdlError;
use crate::cdl::{self, Cdl};
use crate::ir::{
    Clip, Content, Gap, Item, Marker, Media, Note, NoteKind, Picture, Place, Sound, SourceRange,
    Timeline, Timing, Track, TrackKind, Transition, TransitionKind,
};
use crate::timecode::{Counting, Timecode};

/// What an EDL does not say of its timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// The rate of its frames.
    pub rate: Rate,
    /// The number of the first frame of the timeline as its timecode counts it, or none for
    /// what the first event says (see the module).
    pub start: Option<i64>,
}

/// An EDL as it was read.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    /// The timeline, with what was not read in its notes.
    pub timeline: Timeline,
    /// The CDL of each clip whose event has one (`*ASC_SOP`, `*ASC_SAT`), by the id of the
    /// clip.
    pub cdls: BTreeMap<String, Cdl>,
    /// The id that the event of a clip names its CDL by in a collection (`*ASC_CC_XML`), by
    /// the id of the clip.
    pub cdl_references: BTreeMap<String, String>,
}

/// How an event comes after the one before it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Join {
    Cut,
    /// A dissolve of so many frames.
    Dissolve(i64),
    /// A wipe, by its code, of so many frames.
    Wipe(String, i64),
    /// A key: its background (`KB`), or another line of it.
    Key(bool),
}

/// A line of an event, with what the lines after it say of it.
#[derive(Clone, Debug)]
struct Event {
    /// The number of its line in the file, from 1.
    line: usize,
    number: String,
    reel: String,
    channels: String,
    cut: Join,
    source: (i64, i64),
    source_labels: (Timecode, Timecode),
    record: (i64, i64),
    /// The reel of the line of the same number before it, which a dissolve comes from.
    from_reel: Option<String>,
    name: Option<String>,
    to_name: Option<String>,
    file: Option<String>,
    /// The frames of the source played in a second, of an `M2`.
    motion: Option<f64>,
    /// The locators: each its frame, its colour and its text.
    locators: Vec<(i64, String, String)>,
    /// The lines of its CDL.
    grade: Vec<String>,
    reference: Option<String>,
    /// What a line of a marker of `DaVinci` says after it: note, colour, name and length.
    marker: Option<(String, String, String, i64)>,
    /// Whether an `AUD` line names more channels of sound.
    more_sound: bool,
}

/// What a comment says under `key`, whatever its case: the text after the key and its colon.
/// None where the comment is of another key.
fn said<'a>(comment: &'a str, key: &str) -> Option<&'a str> {
    let head = comment.get(..key.len())?;
    if !head.eq_ignore_ascii_case(key) {
        return None;
    }
    let rest = &comment[key.len()..];
    if rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some(rest.trim_start_matches(':').trim())
}

/// The first word of a text, and what follows the blanks after it.
fn word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    text.split_once(char::is_whitespace)
        .map_or((text, ""), |(word, rest)| (word, rest.trim_start()))
}

/// The line of an event of these words, if they are one: a number, a reel, channels, a
/// transition and four timecodes.
fn event_of(
    words: &[&str],
    counting: Counting,
    non_drop: Counting,
    dropping: Option<Counting>,
    line: usize,
) -> Option<Result<Event, EdlError>> {
    let digits = |word: &str| !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit());
    if words.len() < 8 || !digits(words[0]) {
        return None;
    }
    let malformed = |reason: String| Some(Err(EdlError::Malformed { line, reason }));
    let times = words.len() - 4;
    let mut frames = [0_i64; 4];
    let mut source_labels = Vec::with_capacity(2);
    for (index, (frame, word)) in frames.iter_mut().zip(&words[times..]).enumerate() {
        let read = word.parse::<Timecode>().and_then(|timecode| {
            if index < 2 {
                source_labels.push(timecode);
                let counting = if timecode.drop_frame {
                    dropping.unwrap_or(non_drop)
                } else {
                    non_drop
                };
                // A 60 fps source can have FF >= 24 in a 24 fps sequence.
                // Use this count only for the rate-unknown IR preview.
                if timecode.frames >= counting.base() && timecode.frames < 240 {
                    return counting
                        .frame(Timecode {
                            frames: 0,
                            ..timecode
                        })
                        .map(|start| start + i64::from(timecode.frames));
                }
                return counting.frame(timecode);
            }
            counting.frame(timecode)
        });
        match read {
            Ok(read) => *frame = read,
            Err(error) => return malformed(error.to_string()),
        }
    }
    // The transition is before the timecodes, with its frames after it where it has any.
    let (mut at, lasts) = if digits(words[times - 1]) {
        (times - 2, words[times - 1].parse::<i64>().ok())
    } else {
        (times - 1, None)
    };
    let mut code = words[at].to_ascii_uppercase();
    // A key is written `K B` and `K O` too.
    if matches!(code.as_str(), "B" | "O") && words[at - 1].eq_ignore_ascii_case("K") {
        code = format!("K{code}");
        at -= 1;
    }
    if at < 3 {
        return malformed("an event has a reel and channels before its transition".to_owned());
    }
    let lasts = lasts.unwrap_or(0);
    let cut = match code.as_str() {
        "C" => Join::Cut,
        "D" => Join::Dissolve(lasts),
        "K" | "KO" => Join::Key(false),
        "KB" => Join::Key(true),
        wipe if wipe.starts_with('W') && digits(&wipe[1..]) => Join::Wipe(code.clone(), lasts),
        other => return malformed(format!("{other} is no transition of an EDL")),
    };
    Some(Ok(Event {
        line,
        number: words[0].to_owned(),
        reel: words[1..at - 1].join(" "),
        channels: words[at - 1].to_ascii_uppercase(),
        cut,
        source: (frames[0], frames[1]),
        source_labels: (source_labels[0], source_labels[1]),
        record: (frames[2], frames[3]),
        from_reel: None,
        name: None,
        to_name: None,
        file: None,
        motion: None,
        locators: vec![],
        grade: vec![],
        reference: None,
        marker: None,
        more_sound: false,
    }))
}

/// What the line after an event says of a marker of `DaVinci`, if it is such a line: the
/// note, the colour in capitals, the name and the length.
fn marker_of(row: &str) -> Option<(String, String, String, i64)> {
    let (note, rest) = row.split_once("|C:")?;
    let (color, rest) = rest.split_once("|M:")?;
    let (name, length) = rest.split_once("|D:").unwrap_or((rest, "1"));
    let color = color.trim();
    let color = color.strip_prefix("ResolveColor").unwrap_or(color);
    Some((
        note.trim().to_owned(),
        color.to_ascii_uppercase(),
        name.trim().to_owned(),
        length.trim().parse().unwrap_or(1),
    ))
}

/// The tracks that the channels of an event are of: whether picture, and which track of
/// sound; none of either where they are not known.
fn channels_of(channels: &str) -> Option<(bool, Option<usize>)> {
    let (sound, picture) = match channels.split_once('/') {
        Some((sound, "V")) => (sound, true),
        Some(_) => return None,
        None => match channels {
            "V" => return Some((true, None)),
            "B" => return Some((true, Some(1))),
            sound => (sound, false),
        },
    };
    match sound {
        "A" | "A1" | "AA" => Some((picture, Some(1))),
        "A2" => Some((picture, Some(2))),
        _ => None,
    }
}

/// What reads the events into tracks.
struct Reader {
    rate: Rate,
    start: i64,
    notes: Vec<Note>,
    media: Vec<Media>,
    /// The tracks, by whether they are of sound and their number, which is their order: that
    /// of picture, then those of sound; each with the frame after its last item.
    tracks: BTreeMap<(bool, usize), (Vec<Item>, i64)>,
    cdls: BTreeMap<String, Cdl>,
    cdl_references: BTreeMap<String, String>,
    /// How many clips, transitions and groups of linked clips were given ids.
    named: [usize; 3],
}

/// The timeline of the text of an EDL, with what was not read of it in its notes, and the
/// CDLs of its events (see the module).
///
/// # Errors
/// The rate has no timecode; a line of an event is not one ([`EdlError::Malformed`], with the
/// number of the line): a timecode that the rate does not count, a transition that is none,
/// a CDL that is not numbers; or an event begins before the one before it on its track ends
/// ([`EdlError::Overlap`]).
#[allow(
    clippy::too_many_lines,
    reason = "the lines of a file, one kind after another"
)]
pub fn import(text: &str, options: &Options) -> Result<Read, EdlError> {
    let rate = options.rate;
    let non_drop = Counting::of(rate, false)?;
    let dropping = Counting::of(rate, true).ok();
    let mut notes = vec![];
    let mut title = String::new();
    // How the events from here on are counted, and how the timeline is: as the first `FCM`
    // says.
    let mut counting = non_drop;
    let mut drop_frame = None;
    let mut events: Vec<Event> = vec![];
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (index, row) in text.lines().enumerate() {
        let line = index + 1;
        let row = row.trim();
        let words: Vec<&str> = row.split_whitespace().collect();
        let Some(first) = words.first() else {
            continue;
        };
        if let Some((event, marker)) = events.last_mut().zip(marker_of(row)) {
            event.marker = Some(marker);
            continue;
        }
        if let Some(name) = said(row, "TITLE") {
            name.clone_into(&mut title);
        } else if let Some(mode) = said(row, "FCM") {
            let mode = mode.to_ascii_uppercase();
            let drops = mode.contains("DROP") && !mode.contains("NON");
            counting = match (drops, dropping) {
                (true, Some(dropping)) => dropping,
                (true, None) => {
                    notes.push(Note {
                        kind: NoteKind::Rate,
                        place: Place::Timeline,
                        reason: format!(
                            "line {line} says drop-frame, which {}/{} frames a second has \
                             not: its timecode is counted non-drop",
                            rate.num, rate.den
                        ),
                    });
                    non_drop
                }
                (false, _) => non_drop,
            };
            drop_frame.get_or_insert(counting.is_drop_frame());
        } else if let Some(read) = event_of(&words, counting, non_drop, dropping, line) {
            let mut event = read?;
            if counting.is_drop_frame()
                && [event.source_labels.0, event.source_labels.1]
                    .iter()
                    .any(|label| !label.drop_frame && counting.frame(*label).is_err())
            {
                notes.push(Note {
                    kind: NoteKind::Rate,
                    place: Place::Timeline,
                    reason: format!(
                        "line {line}: the source uses non-drop labels on a drop-frame record"
                    ),
                });
            }
            // The second line of a number is the clip that a dissolve goes to: the first is
            // the clip that it comes from, which the event before has already.
            let dissolves = matches!(event.cut, Join::Dissolve(_) | Join::Wipe(..));
            let from = events.last().filter(|before| {
                dissolves && before.number == event.number && before.cut == Join::Cut
            });
            if let Some(before) = from {
                event.from_reel = Some(before.reel.clone());
                events.pop();
            }
            events.push(event);
        } else if let Some(event) = events.last_mut() {
            // What a line that is no event says of the event before it.
            let comment = row.trim_start_matches('*').trim();
            if first.eq_ignore_ascii_case("M2") && words.len() >= 3 {
                let reel = words[1..words.len() - 2].join(" ");
                if reel.is_empty() || reel.eq_ignore_ascii_case(&event.reel) {
                    event.motion = words[words.len() - 2].parse().ok();
                } else if !event
                    .from_reel
                    .as_ref()
                    .is_some_and(|source| reel.eq_ignore_ascii_case(source))
                {
                    notes.push(Note {
                        kind: NoteKind::Rate,
                        place: Place::Timeline,
                        reason: format!(
                            "line {line}: M2 names reel {reel}, unrelated to the preceding event"
                        ),
                    });
                }
            } else if first.eq_ignore_ascii_case("AUD") {
                event.more_sound = true;
            } else if let Some(name) = said(comment, "FROM CLIP NAME") {
                event.name = Some(name.to_owned());
            } else if let Some(name) = said(comment, "TO CLIP NAME") {
                event.to_name = Some(name.to_owned());
            } else if let Some(file) =
                ["SOURCE FILE", "FROM CLIP", "FROM FILE"]
                    .iter()
                    .find_map(|key| {
                        if event.file.is_some() && *key != "SOURCE FILE" {
                            return None;
                        }
                        let head = comment.get(..key.len())?;
                        if !head.eq_ignore_ascii_case(key) {
                            return None;
                        }
                        let file = comment[key.len()..].strip_prefix(':')?.trim();
                        (!file.is_empty()).then_some(file)
                    })
            {
                event.file = Some(file.to_owned());
            } else if let Some(locator) = said(comment, "LOC") {
                let (at, rest) = word(locator);
                let (color, name) = word(rest);
                let at = at.parse::<Timecode>();
                let at = at.and_then(|timecode| counting.frame(timecode));
                match at {
                    Ok(at) => {
                        let color = color.to_ascii_uppercase();
                        event.locators.push((at, color, name.trim().to_owned()));
                    }
                    Err(error) => {
                        notes.push(Note {
                            kind: NoteKind::Marker,
                            place: Place::Timeline,
                            reason: format!("line {line}: skipped locator {row}: {error}"),
                        });
                    }
                }
            } else if said(comment, "ASC_SOP").is_some() || said(comment, "ASC_SAT").is_some() {
                // Checked here, so that what is wrong with it is told with its line.
                cdl::from_edl_comments([row]).map_err(|error| EdlError::Malformed {
                    line,
                    reason: error.to_string(),
                })?;
                event.grade.push(row.to_owned());
            } else if let Some(id) = said(comment, "ASC_CC_XML") {
                event.reference = Some(id.to_owned());
            }
        }
    }
    // The markers of the timeline are events of their own; the others are clips, in the order
    // of the record.
    let (of_markers, mut clips): (Vec<Event>, Vec<Event>) =
        events.into_iter().partition(|event| event.marker.is_some());
    clips.sort_by_key(|event| event.record.0);
    let first = clips
        .iter()
        .chain(&of_markers)
        .map(|event| event.record.0)
        .min();
    if let Some((start, first)) = options
        .start
        .zip(first)
        .filter(|(start, first)| start > first)
    {
        let line = clips
            .iter()
            .chain(&of_markers)
            .find(|event| event.record.0 == first)
            .map_or(1, |event| event.line);
        return Err(EdlError::Malformed { line,
            reason: format!("timeline starts at {}, after the first event at {}. Choose an earlier start or automatic timing",
                counting.format(start), counting.format(first)) });
    }
    let start = options.start.unwrap_or_else(|| {
        let first = first.unwrap_or(0);
        let at = counting_of(drop_frame, non_drop, dropping).timecode(first);
        let hour = Timecode {
            minutes: 0,
            seconds: 0,
            frames: 0,
            ..at
        };
        let of_hour = counting_of(drop_frame, non_drop, dropping).frame(hour);
        match of_hour {
            Ok(of_hour) if at.minutes == 0 => of_hour,
            _ => first,
        }
    });
    let mut markers: Vec<Marker> = of_markers
        .iter()
        .filter_map(|event| {
            let (note, color, name, length) = event.marker.clone()?;
            Some(Marker {
                at: event.record.0 - start,
                // A marker of one frame is a marker of one place.
                length: if length <= 1 { 0 } else { length },
                color,
                name,
                note,
            })
        })
        .collect();
    markers.sort_by_key(|marker| marker.at);
    let mut reader = Reader {
        rate,
        start,
        notes,
        media: vec![],
        tracks: BTreeMap::new(),
        cdls: BTreeMap::new(),
        cdl_references: BTreeMap::new(),
        named: [0; 3],
    };
    // A timeline has its track of picture, whatever its events are of.
    reader.tracks.insert((false, 1), (vec![], 0));
    for event in &clips {
        reader.event(event)?;
    }
    let tracks = reader
        .tracks
        .into_iter()
        .filter(|((of_sound, _), (items, _))| !of_sound || !items.is_empty())
        .map(|((of_sound, number), (items, _))| {
            let id = format!("{}{number}", if of_sound { 'A' } else { 'V' });
            Track {
                name: id.clone(),
                id,
                kind: if of_sound {
                    TrackKind::Audio
                } else {
                    TrackKind::Video
                },
                enabled: true,
                locked: false,
                language: String::new(),
                items,
                native: None,
            }
        })
        .collect();
    let timeline = Timeline {
        id: String::new(),
        name: if title.is_empty() {
            "Timeline".to_owned()
        } else {
            title
        },
        rate,
        width: 1920,
        height: 1080,
        sample_rate: 48000,
        start,
        drop_frame: drop_frame.unwrap_or(false),
        tracks,
        media: reader.media,
        markers,
        notes: reader.notes,
        native: None,
        multicams: vec![],
    };
    Ok(Read {
        timeline,
        cdls: reader.cdls,
        cdl_references: reader.cdl_references,
    })
}

/// How the timeline is counted: drop-frame where its first `FCM` said so and its rate has it.
fn counting_of(
    drop_frame: Option<bool>,
    non_drop: Counting,
    dropping: Option<Counting>,
) -> Counting {
    match (drop_frame, dropping) {
        (Some(true), Some(dropping)) => dropping,
        _ => non_drop,
    }
}

impl Reader {
    fn note(&mut self, kind: NoteKind, place: Place, reason: String) {
        self.notes.push(Note {
            kind,
            place,
            reason,
        });
    }

    /// The media of an event, by its id: that of its reel, its file and the name of its clip,
    /// which is made where no event before had the three.
    fn media(&mut self, event: &Event, name: &str, picture: bool) -> String {
        let reel = Some(event.reel.as_str()).filter(|reel| !reel.eq_ignore_ascii_case("AX"));
        let path = event.file.as_deref().unwrap_or("");
        let found = self.media.iter_mut().find(|media| {
            media.reel.as_deref() == reel && media.path == path && media.name == name
        });
        let unknown = Picture {
            width: 0,
            height: 0,
            rate: self.rate,
            still: false,
        };
        let silent = Sound {
            rate: 0,
            channels: 0,
        };
        if let Some(found) = found {
            if picture {
                found.video = found.video.or(Some(unknown));
            } else {
                found.audio = found.audio.or(Some(silent));
            }
            return found.id.clone();
        }
        let id = format!("m{}", self.media.len() + 1);
        self.media.push(Media {
            video: picture.then_some(unknown),
            drop_frame: event.source_labels.0.drop_frame,
            audio: (!picture).then_some(silent),
            reel: reel.map(str::to_owned),
            ..Media::named(id.clone(), name, path)
        });
        id
    }

    /// An event, put on the tracks that its channels are of.
    #[allow(
        clippy::too_many_lines,
        reason = "what an event says, one thing after another"
    )]
    fn event(&mut self, event: &Event) -> Result<(), EdlError> {
        let line = event.line;
        let Some((picture, sound)) = channels_of(&event.channels) else {
            let reason = format!(
                "the event of line {line} is of the channels {}, which are not placed",
                event.channels
            );
            self.note(NoteKind::Channels, Place::Timeline, reason);
            return Ok(());
        };
        if event.more_sound {
            let reason = format!(
                "the event of line {line} names more channels of sound (AUD), which are not \
                 placed"
            );
            self.note(NoteKind::Channels, Place::Timeline, reason);
        }
        let key = match event.cut {
            Join::Key(background) => {
                let reason = format!(
                    "the key of line {line} is not read: {}",
                    if background {
                        "its background is a clip"
                    } else {
                        "it is left out"
                    }
                );
                self.note(NoteKind::Effect, Place::Timeline, reason);
                Some(background)
            }
            _ => None,
        };
        let length = event.record.1 - event.record.0;
        if event.reel.eq_ignore_ascii_case("BL")
            && matches!(event.cut, Join::Dissolve(n) | Join::Wipe(_, n) if n > 0)
        {
            self.note(NoteKind::Transition, Place::Timeline, format!(
                "line {line}: transition to black was not imported. The preceding picture cuts at record frame {}", event.record.0));
        }
        // Black takes its frames as a gap, and so does what lasts none.
        if key == Some(false) || length <= 0 || event.reel.eq_ignore_ascii_case("BL") {
            return Ok(());
        }
        let shown = event.source.1 - event.source.0;
        let base = f64::from(Counting::of(self.rate, false)?.base());
        let timing = match event.motion {
            Some(played) => Timing::of_scalar(played / base),
            None if shown > 0 && shown != length => {
                let reason = format!(
                    "the event of line {line} shows {shown} frames of its source in {length} \
                     of its record and says no speed: it is played at the speed that shows \
                     them all"
                );
                self.note(NoteKind::Rate, Place::Timeline, reason);
                #[allow(clippy::cast_precision_loss, reason = "a few frames")]
                let speed = shown as f64 / length as f64;
                Timing::of_scalar(speed)
            }
            None => Timing::AS_SOURCE,
        };
        let per_frame = i64::from(self.rate.den);
        let time = |frames: i64| Time {
            ticks: frames.saturating_mul(per_frame),
            scale: self.rate.num,
        };
        let range = SourceRange {
            start: time(event.source.0),
            duration: time(if timing == Timing::Freeze { 0 } else { shown }),
        };
        // The name of the clip: of a dissolve, of the clip that it goes to.
        let dissolve = match &event.cut {
            Join::Dissolve(frames) => Some((*frames, None)),
            Join::Wipe(code, frames) => Some((*frames, Some(code.as_str()))),
            _ => None,
        };
        let named = match dissolve {
            Some(_) => event.to_name.as_ref().or(event.name.as_ref()),
            None => event.name.as_ref(),
        };
        let name = named.cloned().unwrap_or_else(|| {
            let of_file = |file: &String| {
                let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
                name.to_owned()
            };
            event
                .file
                .as_ref()
                .map_or_else(|| event.reel.clone(), of_file)
        });
        // The markers of the clip: at the frames of it that show the timecodes of its source.
        let backward = matches!(&timing, Timing::Constant(speed) if speed.is_backward());
        let mut markers = vec![];
        for (at, color, text) in &event.locators {
            let within = |range: (i64, i64)| (range.0..range.1).contains(at);
            let frame = if within(event.source) && shown > 0 {
                let into = if backward {
                    event.source.1 - 1 - at
                } else {
                    at - event.source.0
                };
                // The first frame of the clip that shows it.
                (into * length + shown - 1) / shown
            } else if within(event.record) {
                at - event.record.0
            } else {
                let reason = format!(
                    "the locator {text:?} of line {line} is at a timecode outside its event: \
                     it is left out"
                );
                self.note(NoteKind::Marker, Place::Timeline, reason);
                continue;
            };
            markers.push(Marker {
                at: frame.clamp(0, length - 1),
                length: 0,
                color: color.clone(),
                name: text.clone(),
                note: String::new(),
            });
        }
        markers.sort_by_key(|marker| marker.at);
        let both = picture && sound.is_some();
        if both {
            self.named[2] += 1;
        }
        let group = both.then(|| format!("l{}", self.named[2]));
        // The tracks that it is on, by whether they are of sound and their number.
        let mut places = vec![];
        if picture {
            places.push((false, 1));
        }
        if let Some(number) = sound {
            places.push((true, number));
        }
        let begins = event.record.0 - self.start;
        for (index, (of_sound, number)) in places.into_iter().enumerate() {
            let track = format!("{}{number}", if of_sound { 'A' } else { 'V' });
            let end = self
                .tracks
                .get(&(of_sound, number))
                .map_or(0, |(_, end)| *end);
            if begins < end {
                return Err(EdlError::Overlap { line });
            }
            let media = self.media(event, &name, !of_sound);
            self.named[0] += 1;
            let id = format!("c{}", self.named[0]);
            // The markers and the CDL of the event are of its picture, or of its sound where
            // it has no picture.
            let first = index == 0;
            let clip = Clip {
                timing: timing.clone(),
                edl_source: Some((event.source_labels.0, event.source_labels.1, event.motion)),
                link: group.clone(),
                markers: if first { markers.clone() } else { vec![] },
                ..Clip::new(
                    id.clone(),
                    name.clone(),
                    length,
                    Content::Media { media, range },
                )
            };
            if first {
                let lines = event.grade.iter().map(String::as_str);
                let read = cdl::from_edl_comments(lines).map_err(|error| EdlError::Malformed {
                    line,
                    reason: error.to_string(),
                })?;
                if let Some(read) = read {
                    self.cdls.insert(id.clone(), read);
                }
                if let Some(reference) = &event.reference {
                    self.cdl_references.insert(id.clone(), reference.clone());
                }
            }
            let place = Place::Item {
                track: track.clone(),
                item: id,
            };
            let mut transition = None;
            if let Some((frames, wipe)) = dissolve {
                let (items, _) = self.tracks.entry((of_sound, number)).or_default();
                let meets = begins == end && matches!(items.last(), Some(Item::Clip(_)));
                let from_black = event
                    .from_reel
                    .as_deref()
                    .is_some_and(|reel| reel.eq_ignore_ascii_case("BL"));
                if frames <= 0 {
                    // A dissolve of no frames is a cut.
                } else if meets && !from_black {
                    self.named[1] += 1;
                    transition = Some(Transition {
                        id: format!("x{}", self.named[1]),
                        kind: if of_sound {
                            TransitionKind::Crossfade
                        } else {
                            TransitionKind::Dissolve
                        },
                        before: 0,
                        after: frames,
                        native: None,
                    });
                    if let Some(code) = wipe {
                        let reason =
                            format!("the wipe {code} of line {line} is read as a dissolve");
                        self.note(NoteKind::Transition, place, reason);
                    }
                } else {
                    let reason = format!(
                        "the dissolve of line {line} comes from black or after a gap: it is \
                         left out"
                    );
                    self.note(NoteKind::Transition, place, reason);
                }
            }
            let (items, ends) = self.tracks.entry((of_sound, number)).or_default();
            if begins > end {
                items.push(Item::Gap(Gap {
                    length: begins - end,
                }));
            }
            items.extend(transition.map(Item::Transition));
            items.push(Item::Clip(Box::new(clip)));
            *ends = begins + length;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use clavilux_model::retime::SignedSpeed;

    use super::*;
    use crate::edl::tests::{CUT, MARKERS};
    use crate::edl::{export, export_markers};

    const PAL: Rate = Rate { num: 25, den: 1 };

    fn read(text: &str) -> Read {
        let options = Options {
            rate: PAL,
            start: None,
        };
        import(text, &options).unwrap()
    }

    /// The items of a track in short: `gap 10`, `clip c1 40`, `transition x1 0+10`.
    fn row(track: &Track) -> Vec<String> {
        track
            .items
            .iter()
            .map(|item| match item {
                Item::Gap(gap) => format!("gap {}", gap.length),
                Item::Clip(clip) => format!("clip {} {}", clip.id, clip.length),
                Item::Transition(t) => format!("transition {} {}+{}", t.id, t.before, t.after),
            })
            .collect()
    }

    fn clip<'a>(timeline: &'a Timeline, id: &str) -> &'a Clip {
        timeline
            .tracks
            .iter()
            .flat_map(|track| &track.items)
            .find_map(|item| match item {
                Item::Clip(clip) if clip.id == id => Some(&**clip),
                _ => None,
            })
            .unwrap()
    }

    /// The media of a clip, and the frames of it that the clip begins at and shows.
    fn shown<'a>(timeline: &'a Timeline, id: &str) -> (&'a str, i64, i64) {
        match &clip(timeline, id).content {
            Content::Media { media, range } => {
                assert_eq!((range.start.scale, range.duration.scale), (25, 25));
                (media.as_str(), range.start.ticks, range.duration.ticks)
            }
            other => panic!("{id} is not cut from media: {other:?}"),
        }
    }

    fn speed(num: i64, den: u32) -> Timing {
        Timing::Constant(SignedSpeed { num, den })
    }

    fn kinds(notes: &[Note]) -> Vec<&'static str> {
        notes.iter().map(|note| note.kind.name()).collect()
    }

    #[test]
    fn the_edl_that_the_studio_writes_is_read_and_written_again_as_it_was() {
        let read = read(CUT);
        let timeline = &read.timeline;
        assert_eq!(timeline.name, "Timeline 1");
        // It begins at the hour of its first event, ten frames before it.
        assert_eq!((timeline.start, timeline.drop_frame), (90000, false));
        let [picture] = timeline.tracks.as_slice() else {
            panic!("one track");
        };
        assert_eq!(
            (picture.id.as_str(), picture.kind),
            ("V1", TrackKind::Video)
        );
        // A dissolve of an EDL begins at its cut: the clip before it ends there, and the clip
        // after it begins there.
        assert_eq!(
            row(picture),
            [
                "gap 10",
                "clip c1 35",
                "transition x1 0+10",
                "clip c2 30",
                "gap 5",
                "clip c3 20",
                "clip c4 50",
                "clip c5 30",
                "clip c6 40",
            ]
        );
        assert_eq!(shown(timeline, "c1"), ("m1", 0, 35));
        assert_eq!(shown(timeline, "c2"), ("m1", 40, 60));
        assert_eq!(shown(timeline, "c3"), ("m2", 0, 20));
        assert_eq!(shown(timeline, "c4"), ("m1", 100, 50));
        assert_eq!(shown(timeline, "c5"), ("m1", 150, 0));
        assert_eq!(shown(timeline, "c6"), ("m1", 0, 80));
        let timings: Vec<_> = ["c1", "c2", "c3", "c4", "c5", "c6"]
            .iter()
            .map(|id| clip(timeline, id).timing.clone())
            .collect();
        assert_eq!(
            timings,
            [
                Timing::AS_SOURCE,
                speed(2, 1),
                Timing::AS_SOURCE,
                speed(-1, 1),
                Timing::Freeze,
                speed(2, 1),
            ]
        );
        // The media: the file of the reel `talk`, and what has no reel, by its name.
        let media: Vec<_> = timeline
            .media
            .iter()
            .map(|m| {
                (
                    m.id.as_str(),
                    m.name.as_str(),
                    m.path.as_str(),
                    m.reel.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            media,
            [
                ("m1", "talk.mp4", "C:/media/talk.mp4", Some("talk")),
                ("m2", "The Talk", "", None),
            ]
        );
        assert!(timeline
            .media
            .iter()
            .all(|m| m.start.is_none() && !m.offline));
        assert_eq!(clip(timeline, "c2").name, "talk.mp4");
        assert!(timeline.notes.is_empty() && read.cdls.is_empty());
        // And it is written again as it was read, to the letter.
        assert_eq!(export(timeline, "V1").unwrap().text, CUT);
    }

    /// An EDL of another program, as odd as they come: a byte order mark, the line ends of
    /// DOS, tabs, lower case, picture and sound in one event, black, a wipe, a key, a channel
    /// that is none, a change of `FCM`, and events that say no speed.
    const ODD: &str = "\u{feff}title:  Odd one\r\n\
fcm: non-drop frame\r\n\
\r\n\
001\tAX\tAA/V\tC\t00:00:00:00 00:00:02:00 01:00:00:00 01:00:02:00\r\n\
* from clip name: first.mov\r\n\
* loc: 00:00:01:00 red     Look here\r\n\
*ASC_SOP (1.1 1.0 0.9)(0.01 0.0 -0.01)(1.0 1.0 1.0)\r\n\
* ASC_SAT: 0.8\r\n\
*ASC_CC_XML shot.001\r\n\
002  BL       V     C        00:00:00:00 00:00:01:00 01:00:02:00 01:00:03:00\r\n\
003  REEL_2   V     C        00:00:10:00 00:00:12:00 01:00:03:00 01:00:05:00\r\n\
004  REEL_2   V     C        00:00:12:00 00:00:12:00 01:00:05:00 01:00:05:00\r\n\
004  REEL_3   V     W001    012 00:00:20:00 00:00:21:00 01:00:05:00 01:00:06:00\r\n\
005  REEL_3   A2    C        00:00:20:00 00:00:21:00 01:00:06:00 01:00:07:00\r\n\
006  REEL_4   NONE  C        00:00:00:00 00:00:01:00 01:00:06:00 01:00:07:00\r\n\
007  REEL_5   V     K B      00:00:00:00 00:00:01:00 01:00:06:00 01:00:07:00\r\n\
007  REEL_6   V     K    010 00:00:00:00 00:00:01:00 01:00:06:00 01:00:07:00\r\n\
FCM: DROP FRAME\r\n\
008  reel_7   v     c        00:00:00:00 00:00:04:00 01:00:07:00 01:00:09:00\r\n\
m2   reel_7       050.0                00:00:00:00\r\n\
009  REEL_8   V     C        00:00:00:00 00:00:01:00 01:00:11:00 01:00:12:00\r\n\
010  REEL_9   V     C        00:00:00:00 00:00:02:00 01:00:12:00 01:00:13:00\r\n";

    #[test]
    fn an_edl_of_another_program_is_read_however_it_is_written() {
        let read = read(ODD);
        let timeline = &read.timeline;
        assert_eq!((timeline.name.as_str(), timeline.start), ("Odd one", 90000));
        let ids: Vec<_> = timeline
            .tracks
            .iter()
            .map(|track| track.id.as_str())
            .collect();
        assert_eq!(ids, ["V1", "A1", "A2"]);
        // Black is a gap; the wipe is a dissolve from its cut; the background of the key is a
        // clip; and the record goes on after two seconds of nothing.
        assert_eq!(
            row(&timeline.tracks[0]),
            [
                "clip c1 50",
                "gap 25",
                "clip c3 50",
                "transition x1 0+12",
                "clip c4 25",
                "clip c6 25",
                "clip c7 50",
                "gap 50",
                "clip c8 25",
                "clip c9 25",
            ]
        );
        assert_eq!(row(&timeline.tracks[1]), ["clip c2 50"]);
        assert_eq!(row(&timeline.tracks[2]), ["gap 150", "clip c5 25"]);
        assert_eq!(
            kinds(&timeline.notes),
            ["rate", "transition", "channels", "effect", "effect", "rate"]
        );
        assert!(timeline.notes[0].reason.contains("line 18 says drop-frame"));
        assert!(timeline.notes[1]
            .reason
            .contains("the wipe W001 of line 13"));
        assert!(timeline.notes[5].reason.contains("line 22"));
        // The picture and the sound of the first event are one source, linked.
        let (picture, sound) = (clip(timeline, "c1"), clip(timeline, "c2"));
        assert_eq!(picture.name, "first.mov");
        assert_eq!(
            (&picture.link, &sound.link),
            (&Some("l1".into()), &Some("l1".into()))
        );
        assert_eq!(shown(timeline, "c1"), shown(timeline, "c2"));
        let first = &timeline.media[0];
        assert_eq!(
            (first.name.as_str(), first.reel.as_deref()),
            ("first.mov", None)
        );
        assert!(first.video.is_some() && first.audio.is_some());
        // Its locator is a marker a second into it, and its CDL is kept by its clip.
        assert_eq!(
            picture.markers,
            [Marker {
                at: 25,
                length: 0,
                color: "RED".into(),
                name: "Look here".into(),
                note: String::new(),
            }]
        );
        assert_eq!(sound.markers, Vec::<Marker>::new());
        let graded: Vec<_> = read.cdls.keys().map(String::as_str).collect();
        assert_eq!(graded, ["c1"]);
        assert_eq!(
            read.cdls["c1"],
            Cdl {
                slope: [1.1, 1.0, 0.9],
                offset: [0.01, 0.0, -0.01],
                power: [1.0; 3],
                saturation: 0.8,
            }
        );
        assert_eq!(read.cdl_references["c1"], "shot.001");
        // A clip is named by its reel where nothing names it, and its speed is its M2, or
        // what shows all of its source where it has none.
        assert_eq!(clip(timeline, "c3").name, "REEL_2");
        assert_eq!(shown(timeline, "c7"), ("m5", 0, 100));
        assert_eq!(clip(timeline, "c7").timing, speed(2, 1));
        assert_eq!(clip(timeline, "c9").timing, speed(2, 1));
        assert_eq!(timeline.media.len(), 7);
        let third = &timeline.media[2];
        assert_eq!(third.reel.as_deref(), Some("REEL_3"));
        assert!(third.video.is_some() && third.audio.is_some());
    }

    #[test]
    fn the_fcm_says_how_the_events_after_it_are_counted() {
        // 29.97 frames a second: an event to the end of the first minute, counted non-drop,
        // and one from there, counted drop-frame, which leaves two numbers out.
        let text = "\
TITLE: Mixed
FCM: NON-DROP FRAME
001  A        V     C        00:00:00:00 00:00:02:00 00:00:58:00 00:01:00:00
FCM: DROP FRAME
002  B        V     C        00:00:00;00 00:00:01;00 00:01:00;02 00:01:01;02
";
        let ntsc = Rate {
            num: 30000,
            den: 1001,
        };
        let options = Options {
            rate: ntsc,
            start: Some(0),
        };
        let read = import(text, &options).unwrap();
        assert_eq!(
            row(&read.timeline.tracks[0]),
            ["gap 1740", "clip c1 60", "clip c2 30"]
        );
        // The timeline is counted as its first FCM says.
        assert!(!read.timeline.drop_frame);
        assert_eq!(read.timeline.notes, Vec::<Note>::new());
        // One that is all drop-frame begins at its hour.
        let text =
            "FCM: DROP FRAME\n001  A  V  C  00:00:00;00 00:00:01;00 01:00:00;10 01:00:01;10\n";
        let options = Options {
            rate: ntsc,
            start: None,
        };
        let read = import(text, &options).unwrap();
        assert_eq!(
            (read.timeline.start, read.timeline.drop_frame),
            (107_892, true)
        );
        assert_eq!(row(&read.timeline.tracks[0]), ["gap 10", "clip c1 30"]);
        assert_eq!(read.timeline.name, "Timeline");
    }

    #[test]
    fn the_start_is_the_first_event_unless_it_is_within_a_minute_of_its_hour() {
        let text = "001  AX V C 01:00:04:05 01:00:05:12 00:59:53:11 00:59:54:18\n";
        let read = read(text);
        assert_eq!(read.timeline.start, 89836);
        assert_eq!(row(&read.timeline.tracks[0]), ["clip c1 32"]);
        // A start that is given is kept.
        let options = Options {
            rate: PAL,
            start: Some(89811),
        };
        let read = import(text, &options).unwrap();
        assert_eq!(row(&read.timeline.tracks[0]), ["gap 25", "clip c1 32"]);
    }

    #[test]
    fn the_markers_of_davinci_are_markers_of_the_timeline_and_no_clips() {
        let read = read(MARKERS);
        let timeline = &read.timeline;
        assert_eq!(timeline.start, 90000);
        assert!(timeline.tracks[0].items.is_empty() && timeline.media.is_empty());
        let marker = |at: i64, length: i64, color: &str, name: &str, note: &str| Marker {
            at,
            length,
            color: color.into(),
            name: name.into(),
            note: note.into(),
        };
        assert_eq!(
            timeline.markers,
            [
                marker(10, 25, "BLUE", "", ""),
                marker(60, 0, "BLUE", "Scene 2", "check the cut"),
                marker(100, 0, "SAND", "Sandy", ""),
            ]
        );
        // And they are written again as they were read.
        let again = Timeline {
            name: "Timeline 1".into(),
            ..timeline.clone()
        };
        assert_eq!(export_markers(&again).unwrap().text, MARKERS);
    }

    #[test]
    fn marker_notes_are_not_event_or_title_lines() {
        for note in ["Title: opener", "123 a b c d e f g"] {
            let edited = MARKERS.replace("check the cut", note);
            let timeline = read(&edited).timeline;
            assert_eq!(timeline.markers[1].note, note);
            let exported = export_markers(&timeline).unwrap();
            assert_eq!(read(&exported.text).timeline.markers, timeline.markers);
        }
    }

    #[test]
    fn what_is_wrong_with_an_edl_is_told_with_its_line() {
        let options = Options {
            rate: PAL,
            start: None,
        };
        let refused = |text: &str| import(text, &options).unwrap_err();
        // An event that begins before the one before it ends.
        let overlap = "\
TITLE: Overlap
001  A  V  C  00:00:00:00 00:00:02:00 01:00:00:00 01:00:02:00
* FROM CLIP NAME:  a
002  B  V  C  00:00:00:00 00:00:02:00 01:00:01:00 01:00:03:00
";
        assert_eq!(refused(overlap), EdlError::Overlap { line: 4 });
        // The same record on another track is no overlap.
        let apart = overlap.replace("002  B  V", "002  B  A");
        assert_eq!(read(&apart).timeline.tracks.len(), 2);
        // Source timecodes may use a higher rate than this sequence. Keep the label
        // intact for the eventual match, but still reject invalid record labels.
        let fast = "001  A  V  C  00:00:00:00 00:00:02:29 01:00:00:00 01:00:02:00\n";
        let timeline = import(fast, &options).unwrap().timeline;
        assert_eq!(clip(&timeline, "c1").edl_source.unwrap().1.frames, 29);
        let invalid = fast.replace("01:00:02:00", "00:00:02:29");
        let EdlError::Malformed { line, reason } = refused(&invalid) else {
            panic!("a malformed line");
        };
        assert_eq!(line, 1);
        assert!(reason.contains("00:00:02:29"), "{reason}");
        // A transition that is none, and a CDL that is not numbers.
        let odd = "\n\n001  A  V  X  00:00:00:00 00:00:02:00 01:00:00:00 01:00:02:00\n";
        assert!(matches!(refused(odd), EdlError::Malformed { line: 3, .. }));
        let cdl = "001  A  V  C  00:00:00:00 00:00:02:00 01:00:00:00 01:00:02:00\n*ASC_SAT much\n";
        assert!(matches!(refused(cdl), EdlError::Malformed { line: 2, .. }));
        // A rate that has no timecode.
        let options = Options {
            rate: Rate { num: 25, den: 2 },
            start: None,
        };
        assert!(matches!(import("", &options), Err(EdlError::Timecode(_))));
        // What is no EDL at all is a timeline of nothing.
        let nothing = read("not an EDL\nat all\n");
        assert_eq!(nothing.timeline.tracks[0].items, Vec::<Item>::new());
    }
}
