//! A timeline read from `OpenTimelineIO` JSON.
//!
//! # What is read
//!
//! - **The root.** A `Timeline.1`; a `SerializableCollection.1`, of which the first timeline
//!   is read and the others are noted; or a `Stack.1` or a `Track.1` alone, read as the tracks
//!   of a timeline of its name.
//! - **Tracks.** The `Track.1` of the stack of the timeline whose `kind` is `Video` or
//!   `Audio`, in the order of the file, which is from the lowest up. A track of another kind
//!   is passed over and noted.
//! - **Clips.** `Clip.1` and `Clip.2`, the latter by its active media reference. An
//!   `ExternalReference.1` is media by its URL, a `file:` URL read as its path; a
//!   `MissingReference.1`, or no reference, is media whose file is not there, by its name; an
//!   `ImageSequenceReference.1` is so too, and noted; a `GeneratorReference.1` is a black
//!   colour, and noted. Where the clip begins in its source is its `source_range`, counted
//!   from the start of the `available_range` of its media where the media has one, and how
//!   long it lasts on the timeline is the duration of that range; a clip with no range lasts
//!   as its media does.
//! - **Speed.** `LinearTimeWarp.1` and `FreezeFrame.1`; any other effect is noted and not
//!   done.
//! - **Gaps** (`Gap.1`) and **transitions** (`Transition.1`, by their offsets: a custom one
//!   is a dip where its name says black or white, else a dissolve, which is noted).
//! - **Markers** (`Marker.1`, `.2` and later) of the stack, of a track and of a clip.
//! - **A track or a stack inside a track** is laid flat, per the decision on compound clips:
//!   its items take its place, cut to the range that it shows, a stack by its first track
//!   alone; which is noted.
//! - **Anything else** is passed over with a note, as nothing where it has no length and as
//!   a gap of its length where it has one; never a failure.
//!
//! The rate of the timeline is that of its `global_start_time`, else of the first range of
//! an item of a track, else 24: every length is counted in its frames, to the nearest, so that
//! media of another rate keeps its times.
//!
//! # A file of the studio
//!
//! What the studio wrote under `metadata["clavilux"]` is read in place of what the other
//! fields say less exactly, and what has no other place is read from there alone: so a file
//! that the studio wrote is read back as the timeline that it was written from.

use clavilux_model::retime::{SignedSpeed, SpeedPoint};
use clavilux_model::{Rate, Time};
use serde_json::{Map, Value};

use super::{path_of_url, FORMER_OWN, OWN};
use crate::ir::{
    Clip, Content, Crop, Gap, Item, KeyPoint, Keyed, Marker, Media, Note, NoteKind, Picture, Place,
    Sound, SourceRange, Timeline, Timing, Track, TrackKind, Transform, Transition, TransitionKind,
};

/// What an object has under a key that it does not have.
static NULL: Value = Value::Null;

/// Why a file cannot be read as OTIO.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OtioError {
    /// The text is not JSON.
    #[error("the file is not JSON: {0}")]
    Json(String),
    /// The JSON has no timeline: its root is of another schema, or of none.
    #[error("the file has no timeline: its root is {0}")]
    NoTimeline(String),
    /// The archive of an `.otioz` cannot be read, or holds no timeline.
    #[error("the archive cannot be read: {0}")]
    Archive(String),
}

/// The timeline of the text of an `.otio` file, with what was not read of it in its notes
/// (see the module).
///
/// # Errors
/// The text is not JSON, or its root is nothing that holds a timeline.
#[allow(
    clippy::too_many_lines,
    reason = "the fields of a timeline, one after another"
)]
pub fn import(text: &str) -> Result<Timeline, OtioError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let root: Value =
        serde_json::from_str(text).map_err(|error| OtioError::Json(error.to_string()))?;
    let mut notes = vec![];
    let no_timeline = |value: &Value| {
        let said = value.get("OTIO_SCHEMA").and_then(Value::as_str);
        OtioError::NoTimeline(said.unwrap_or("of no schema").to_owned())
    };
    // The timeline of the file, and the stack of its tracks.
    let (timeline, stack) = match schema(&root) {
        Some(("Timeline", _)) => (&root, &root["tracks"]),
        Some(("SerializableCollection", _)) => {
            let children = root["children"].as_array().map_or(&[][..], Vec::as_slice);
            let timelines: Vec<&Value> = children
                .iter()
                .filter(|child| matches!(schema(child), Some(("Timeline", _))))
                .collect();
            let first = *timelines.first().ok_or_else(|| no_timeline(&root))?;
            if children.len() > 1 {
                notes.push(Note {
                    kind: NoteKind::Collection,
                    place: Place::Timeline,
                    reason: format!(
                        "the file is a collection of {} things: its first timeline, {}, is \
                         read",
                        children.len(),
                        text_of(first, "name")
                    ),
                });
            }
            (first, &first["tracks"])
        }
        Some(("Stack" | "Track", _)) => (&root, &root),
        _ => return Err(no_timeline(&root)),
    };
    let own = own_of(timeline);
    let rate = own
        .and_then(|own| rate_in(own.get("rate")?))
        .or_else(|| rational(&timeline["global_start_time"]).map(|time| rate_of(time.rate)))
        .or_else(|| first_rate(stack))
        .unwrap_or(Rate { num: 24, den: 1 });
    let whole = |key: &str, otherwise: u32| {
        own.and_then(|own| own.get(key)?.as_u64())
            .and_then(|number| u32::try_from(number).ok())
            .unwrap_or(otherwise)
    };
    let mut reader = Reader {
        rate,
        notes,
        media: own.map_or_else(Vec::new, media_of),
        ours: own.is_some(),
        named: [0; 4],
    };
    let mut tracks = vec![];
    let mut markers = vec![];
    if matches!(schema(stack), Some(("Track", _))) {
        tracks.extend(reader.track(stack, &mut markers));
    } else {
        reader.markers(stack, 0.0, rate, &mut markers);
        for child in children(stack) {
            match schema(child) {
                Some(("Track", _)) => tracks.extend(reader.track(child, &mut markers)),
                other => reader.passed_over(Place::Timeline, child, other),
            }
        }
    }
    // The tracks of subtitles, which the studio keeps in the metadata of the timeline, and
    // the order of all the tracks as the studio wrote it.
    let subtitles = own.and_then(|own| own.get("subtitles")?.as_array());
    tracks.extend(subtitles.into_iter().flatten().map(subtitle_track));
    if let Some(order) = own.and_then(|own| own.get("tracks")?.as_array()) {
        let place = |track: &Track| {
            order
                .iter()
                .position(|id| id.as_str() == Some(&track.id))
                .unwrap_or(usize::MAX)
        };
        tracks.sort_by_key(place);
    }
    markers.sort_by_key(|marker| marker.at);
    let start = rational(&timeline["global_start_time"]).map_or(0, |time| frames_at(time, rate));
    let id = own.map_or("", |own| text_in(own, "id"));
    let name = match text_of(timeline, "name") {
        "" => "Timeline",
        name => name,
    };
    if whole("width", 0) == 0 || whole("height", 0) == 0 {
        reader.notes.push(Note {
            kind: NoteKind::Rate,
            place: Place::Timeline,
            reason: super::INFERRED_FORMAT.to_owned(),
        });
    } else if whole("sample_rate", 0) == 0 {
        reader.notes.push(Note { kind: NoteKind::Rate, place: Place::Timeline,
            reason: "The audio sample rate was inferred as 48 kHz. It can be changed in timeline settings.".into() });
    }
    Ok(Timeline {
        id: id.to_owned(),
        name: name.to_owned(),
        rate,
        width: whole("width", 1920),
        height: whole("height", 1080),
        sample_rate: whole("sample_rate", 48000),
        start,
        drop_frame: own.is_some_and(|own| own.get("drop_frame") == Some(&Value::Bool(true))),
        tracks,
        media: reader.media,
        markers,
        notes: reader.notes,
        native: own.and_then(|own| own.get("native")).cloned(),
        multicams: vec![],
    })
}

/// The name of the schema of an object and its version: `Clip` and 2 of `Clip.2`.
fn schema(value: &Value) -> Option<(&str, u32)> {
    let said = value.get("OTIO_SCHEMA")?.as_str()?;
    let (name, version) = said.rsplit_once('.')?;
    Some((name, version.parse().ok()?))
}

/// What the studio wrote of an object, if it wrote any: by its name, or by the name of the
/// program before it was renamed, where an older version wrote the file.
fn own_of(value: &Value) -> Option<&Map<String, Value>> {
    let metadata = value.get("metadata")?;
    metadata
        .get(OWN)
        .or_else(|| metadata.get(FORMER_OWN))?
        .as_object()
}

/// The duration occupied in a parent, including siblings not selected when
/// a nested stack is flattened to a single media kind.
fn occupied(value: &Value, rate: Rate) -> i64 {
    if let Some((_, duration)) = time_range(&value["source_range"]) {
        return frames_at(duration, rate).max(0);
    }
    match schema(value) {
        Some(("Stack", _)) => children(value)
            .iter()
            .map(|v| occupied(v, rate))
            .max()
            .unwrap_or(0),
        Some(("Track", _)) => children(value)
            .iter()
            .map(|v| occupied(v, rate))
            .fold(0_i64, i64::saturating_add),
        Some(("Clip", _)) => {
            let key = text_of(value, "active_media_reference_key");
            let reference = value
                .get("media_references")
                .and_then(|refs| refs.get(key))
                .or_else(|| value.get("media_reference"))
                .unwrap_or(&NULL);
            time_range(&reference["available_range"]).map_or(0, |(_, d)| frames_at(d, rate).max(0))
        }
        _ => 0,
    }
}

/// The children of a stack or a track.
fn children(value: &Value) -> &[Value] {
    value["children"].as_array().map_or(&[], Vec::as_slice)
}

/// The text under `key` of an object, or nothing.
fn text_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The text under `key` of what the studio wrote, or nothing.
fn text_in<'a>(own: &'a Map<String, Value>, key: &str) -> &'a str {
    own.get(key).and_then(Value::as_str).unwrap_or("")
}

/// A time of OTIO: so many frames of a rate, either of which may be a fraction.
#[derive(Clone, Copy)]
struct Rational {
    value: f64,
    rate: f64,
}

/// A `RationalTime.1`, if `value` is one whose rate is above 0.
fn rational(value: &Value) -> Option<Rational> {
    let (frames, rate) = (value.get("value")?.as_f64()?, value.get("rate")?.as_f64()?);
    (frames.is_finite() && rate.is_finite() && rate > 0.0).then_some(Rational {
        value: frames,
        rate,
    })
}

/// The start and the duration of a `TimeRange.1`, if `value` is one.
fn time_range(value: &Value) -> Option<(Rational, Rational)> {
    Some((
        rational(value.get("start_time")?)?,
        rational(value.get("duration")?)?,
    ))
}

/// A rate of frames written as a fraction by the studio.
fn rate_in(value: &Value) -> Option<Rate> {
    let part = |key: &str| u32::try_from(value.get(key)?.as_u64()?).ok();
    let (num, den) = (part("num")?, part("den")?);
    (num > 0 && den > 0).then_some(Rate { num, den })
}

/// A time of a source written in ticks by the studio.
fn ticks_in(value: &Value) -> Option<Time> {
    let scale = u32::try_from(value.get("scale")?.as_u64()?).ok()?;
    let ticks = value.get("ticks")?.as_i64()?;
    (scale > 0).then_some(Time { ticks, scale })
}

/// A number as a whole one, the nearest.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a count of frames, held within what a whole number holds"
)]
fn nearest(number: f64) -> i64 {
    number.round().clamp(-9.0e15, 9.0e15) as i64
}

/// A rate of frames a second as a fraction: a whole rate as it is, a rate of the NTSC family
/// (a whole rate times 1000/1001, to five parts in ten thousand, as 23.98 is written for
/// 23.976) as that, and any other in thousandths.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a rate above 0, held within what a whole number holds"
)]
fn rate_of(per_second: f64) -> Rate {
    let whole = per_second.round();
    let of = |number: f64| number.clamp(1.0, 4.0e9) as u32;
    if (per_second - whole).abs() < 1e-6 {
        return Rate {
            num: of(whole),
            den: 1,
        };
    }
    if (per_second * 1.001 - whole).abs() < whole * 5e-4 {
        return Rate {
            num: of(whole * 1000.0),
            den: 1001,
        };
    }
    Rate {
        num: of((per_second * 1000.0).round()),
        den: 1000,
    }
}

/// A time in frames of `rate`, to the nearest.
fn frames_at(time: Rational, rate: Rate) -> i64 {
    nearest(time.value / time.rate * f64::from(rate.num) / f64::from(rate.den))
}

/// A time as ticks of its own rate: a whole count of frames exactly, and a fraction of a
/// frame to a thousandth.
fn ticks_of(time: Rational) -> Time {
    let rate = rate_of(time.rate);
    let per_frame = f64::from(rate.den);
    if (time.value - time.value.round()).abs() < 1e-9 {
        return Time {
            ticks: nearest(time.value * per_frame),
            scale: rate.num,
        };
    }
    match rate.num.checked_mul(1000) {
        Some(scale) => Time {
            ticks: nearest(time.value * per_frame * 1000.0),
            scale,
        },
        None => Time {
            ticks: nearest(time.value * per_frame),
            scale: rate.num,
        },
    }
}

/// The rate of the first range of an item of the tracks of `stack`.
fn first_rate(stack: &Value) -> Option<Rate> {
    let of_item = |item: &Value| {
        let range = &item["source_range"];
        rational(&range["duration"])
            .or_else(|| rational(&item["in_offset"]))
            .map(|time| rate_of(time.rate))
    };
    if matches!(schema(stack), Some(("Track", _))) {
        return children(stack).iter().find_map(of_item);
    }
    children(stack).iter().flat_map(children).find_map(of_item)
}

/// A setting of a clip that the studio wrote: a number, or a value with keys.
fn keyed(value: &Value) -> Option<Keyed> {
    if let Some(number) = value.as_f64() {
        return Some(Keyed::fixed(number));
    }
    let keys = value.get("keys")?.as_array()?.iter().map(|key| {
        Some(KeyPoint {
            at: ticks_in(key.get("at")?)?,
            value: key.get("value")?.as_f64()?,
        })
    });
    Some(Keyed {
        value: value.get("value")?.as_f64()?,
        keys: keys.collect::<Option<Vec<_>>>()?,
    })
}

/// The five settings named `names` of an object that the studio wrote, each as [`keyed`]
/// reads it.
fn settings(value: &Value, names: [&str; 5]) -> Option<[Keyed; 5]> {
    let of = |name: &str| keyed(value.get(name)?);
    Some([
        of(names[0])?,
        of(names[1])?,
        of(names[2])?,
        of(names[3])?,
        of(names[4])?,
    ])
}

/// The media that the studio wrote in the metadata of its timeline.
fn media_of(own: &Map<String, Value>) -> Vec<Media> {
    let list = own.get("media").and_then(Value::as_array);
    let one = |kept: &Value| {
        let text = |key: &str| text_of(kept, key).to_owned();
        let number = |of: &Value, key: &str| of.get(key).and_then(Value::as_u64);
        let picture = kept.get("video").and_then(|video| {
            Some(Picture {
                width: u32::try_from(number(video, "width")?).ok()?,
                height: u32::try_from(number(video, "height")?).ok()?,
                rate: rate_in(video.get("rate")?)?,
                still: video.get("still") == Some(&Value::Bool(true)),
            })
        });
        let sound = kept.get("audio").and_then(|audio| {
            Some(Sound {
                rate: u32::try_from(number(audio, "rate")?).ok()?,
                channels: u16::try_from(number(audio, "channels")?).ok()?,
            })
        });
        Media {
            duration: kept.get("duration").and_then(ticks_in),
            video: picture,
            audio: sound,
            start: kept.get("start").and_then(Value::as_i64),
            drop_frame: kept.get("drop_frame") == Some(&Value::Bool(true)),
            reel: kept.get("reel").and_then(Value::as_str).map(str::to_owned),
            offline: kept.get("offline") == Some(&Value::Bool(true)),
            native: kept.get("native").cloned(),
            ..Media::named(text("id"), text("name"), text("path"))
        }
    };
    list.into_iter().flatten().map(one).collect()
}

/// A track of subtitles that the studio wrote in the metadata of its timeline.
fn subtitle_track(kept: &Value) -> Track {
    let mut items = vec![];
    let mut end = 0_i64;
    let cues = kept.get("cues").and_then(Value::as_array);
    for cue in cues.into_iter().flatten() {
        let whole = |key: &str| cue.get(key).and_then(Value::as_i64).unwrap_or(0);
        let (start, length) = (whole("start"), whole("length"));
        if start > end {
            items.push(Item::Gap(Gap {
                length: start - end,
            }));
        }
        let text = text_of(cue, "text");
        let name = cue
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_else(|| text.lines().next().unwrap_or(""));
        let content = Content::Subtitle {
            text: text.to_owned(),
        };
        items.push(Item::Clip(Box::new(Clip {
            native: cue.get("native").cloned(),
            ..Clip::new(text_of(cue, "id"), name, length, content)
        })));
        end = start.saturating_add(length);
    }
    let on =
        |key: &str, otherwise: bool| kept.get(key).and_then(Value::as_bool).unwrap_or(otherwise);
    Track {
        id: text_of(kept, "id").to_owned(),
        kind: TrackKind::Subtitle,
        name: text_of(kept, "name").to_owned(),
        enabled: on("enabled", true),
        locked: on("locked", false),
        language: text_of(kept, "language").to_owned(),
        items,
        native: kept.get("native").cloned(),
    }
}

/// What reads the tracks of a file.
struct Reader {
    /// The rate of the timeline.
    rate: Rate,
    notes: Vec<Note>,
    /// The media that the clips are cut from.
    media: Vec<Media>,
    /// Whether the file is one that the studio wrote: its media is then all in its metadata.
    ours: bool,
    /// How many tracks of picture, tracks of sound, clips and transitions were given ids.
    named: [usize; 4],
}

impl Reader {
    fn note(&mut self, kind: NoteKind, place: Place, reason: String) {
        self.notes.push(Note {
            kind,
            place,
            reason,
        });
    }

    /// A thing that is not read, noted by what it says it is.
    fn passed_over(&mut self, place: Place, value: &Value, schema: Option<(&str, u32)>) {
        let reason = match schema {
            Some((name, version)) => format!(
                "a {name}.{version} named {:?} is of no kind that is read: it is passed over",
                text_of(value, "name")
            ),
            None => "a thing of no schema is passed over".to_owned(),
        };
        self.note(NoteKind::Unknown, place, reason);
    }

    /// An id for a thing that the file gives none: `c1`, `x1`.
    fn fresh(&mut self, letter: char) -> String {
        let of = if letter == 'x' { 3 } else { 2 };
        self.named[of] += 1;
        format!("{letter}{}", self.named[of])
    }

    /// The markers of `value`, each at its frame of the timeline: its place in the frames of
    /// its range, less `from` frames of `rate`, where its item begins.
    fn markers(&mut self, value: &Value, from: f64, rate: Rate, into: &mut Vec<Marker>) {
        let list = value.get("markers").and_then(Value::as_array);
        for marker in list.into_iter().flatten() {
            if !matches!(schema(marker), Some(("Marker", _))) {
                continue;
            }
            let own = own_of(marker);
            let range = time_range(&marker["marked_range"]);
            let per = f64::from(rate.num) / f64::from(rate.den);
            let placed = range.map_or((0, 0), |(start, duration)| {
                let at = Rational {
                    value: start.value - from * start.rate / per,
                    rate: start.rate,
                };
                (frames_at(at, self.rate), frames_at(duration, self.rate))
            });
            let whole = |key: &str, otherwise: i64| {
                own.and_then(|own| own.get(key)?.as_i64())
                    .unwrap_or(otherwise)
            };
            let said = |key: &str| own.map(|own| text_in(own, key).to_owned());
            into.push(Marker {
                at: whole("at", placed.0),
                length: whole("length", placed.1),
                color: said("color").unwrap_or_else(|| text_of(marker, "color").to_owned()),
                name: text_of(marker, "name").to_owned(),
                note: marker
                    .get("comment")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| said("note"))
                    .unwrap_or_default(),
            });
        }
    }

    /// A track of the stack of the timeline, if it is of picture or of sound. Its markers are
    /// put with those of the timeline.
    fn track(&mut self, value: &Value, markers: &mut Vec<Marker>) -> Option<Track> {
        let kind = match text_of(value, "kind") {
            "Video" | "" => TrackKind::Video,
            "Audio" => TrackKind::Audio,
            other => {
                let reason = format!(
                    "the track {:?} is of the kind {other}, which is neither picture nor \
                     sound: it is passed over",
                    text_of(value, "name")
                );
                self.note(NoteKind::Track, Place::Timeline, reason);
                return None;
            }
        };
        let own = own_of(value);
        let at = usize::from(kind == TrackKind::Audio);
        self.named[at] += 1;
        let id = match own.map(|own| text_in(own, "id")) {
            Some(id) if !id.is_empty() => id.to_owned(),
            _ => format!("{}{}", if at == 0 { 'V' } else { 'A' }, self.named[at]),
        };
        self.markers(value, 0.0, self.rate, markers);
        let mut items = self.items(value, &id, kind);
        // A track may show a part of itself, as a stack inside a track does.
        if let Some((start, duration)) = time_range(&value["source_range"]) {
            let (from, length) = (frames_at(start, self.rate), frames_at(duration, self.rate));
            items = shown_part(items, from, length, self.rate);
        }
        let name = match text_of(value, "name") {
            "" => id.as_str(),
            name => name,
        };
        Some(Track {
            name: name.to_owned(),
            kind,
            enabled: value
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            locked: own.is_some_and(|own| own.get("locked") == Some(&Value::Bool(true))),
            language: String::new(),
            items,
            native: own.and_then(|own| own.get("native")).cloned(),
            id,
        })
    }

    /// The items of a track, a track or a stack inside it laid flat.
    fn items(&mut self, track: &Value, id: &str, kind: TrackKind) -> Vec<Item> {
        let mut laid = vec![];
        for child in children(track) {
            match schema(child) {
                Some(("Clip", _)) => laid.extend(self.clip(child, id, kind)),
                Some(("Gap", _)) => {
                    let length = time_range(&child["source_range"])
                        .map_or(0, |(_, duration)| frames_at(duration, self.rate));
                    laid.push(Item::Gap(Gap { length }));
                }
                Some(("Transition", _)) => {
                    laid.push(Item::Transition(self.transition(child, id, kind)));
                }
                Some((nested @ ("Track" | "Stack"), _)) => {
                    let name = text_of(child, "name");
                    let (inner, more) = if nested == "Stack" {
                        let tracks = children(child);
                        let matches = |item: &&Value| match schema(item) {
                            Some(("Clip", _)) => true,
                            Some(("Track", _)) => {
                                (text_of(item, "kind") == "Audio") == (kind == TrackKind::Audio)
                            }
                            _ => false,
                        };
                        (tracks.iter().find(matches), tracks.len().saturating_sub(1))
                    } else {
                        (Some(child), 0)
                    };
                    let mut items = inner.map_or_else(Vec::new, |inner| {
                        if matches!(schema(inner), Some(("Clip", _))) {
                            self.clip(inner, id, kind).into_iter().collect()
                        } else {
                            let track = self.items(inner, id, kind);
                            if nested == "Stack" {
                                if let Some((start, duration)) = time_range(&inner["source_range"])
                                {
                                    return shown_part(
                                        track,
                                        frames_at(start, self.rate),
                                        frames_at(duration, self.rate),
                                        self.rate,
                                    );
                                }
                            }
                            track
                        }
                    });
                    if let Some((start, duration)) = time_range(&child["source_range"]) {
                        let (from, length) =
                            (frames_at(start, self.rate), frames_at(duration, self.rate));
                        items = shown_part(items, from, length, self.rate);
                    }
                    let length = occupied(child, self.rate);
                    let taken = items
                        .iter()
                        .map(Item::length)
                        .fold(0_i64, i64::saturating_add);
                    if length > taken {
                        items.push(Item::Gap(Gap {
                            length: length - taken,
                        }));
                    }
                    let reason = if more > 0 {
                        format!(
                            "the stack {name:?} inside the track is laid flat: its first \
                             track takes its place, and its {more} other tracks are left out"
                        )
                    } else {
                        format!(
                            "the {} {name:?} inside the track is laid flat: its items take \
                             its place",
                            nested.to_lowercase()
                        )
                    };
                    self.note(NoteKind::Nested, Place::Track(id.to_owned()), reason);
                    laid.extend(items);
                }
                other => {
                    self.passed_over(Place::Track(id.to_owned()), child, other);
                    // What has a length keeps its place, as a gap.
                    if let Some((_, duration)) = time_range(&child["source_range"]) {
                        let length = frames_at(duration, self.rate);
                        laid.push(Item::Gap(Gap { length }));
                    }
                }
            }
        }
        laid
    }

    /// A transition of a track.
    fn transition(&mut self, value: &Value, track: &str, kind: TrackKind) -> Transition {
        let mut own = own_of(value);
        if own
            .and_then(|meta| meta.get("standard")?.as_object())
            .is_some_and(|saved| {
                saved
                    .iter()
                    .any(|(key, field)| value.get(key) != Some(field))
            })
        {
            self.note(
                NoteKind::Transition,
                Place::Track(track.to_owned()),
                "The transition was edited after export. Current OTIO settings take precedence."
                    .into(),
            );
            own = None;
        }
        let offset = |key: &str| rational(&value[key]).map_or(0, |time| frames_at(time, self.rate));
        let (before, after) = (offset("in_offset"), offset("out_offset"));
        if let Some(native) = own
            .filter(|meta| !meta.contains_key("standard"))
            .and_then(|meta| meta.get("native"))
        {
            let length = before.saturating_add(after);
            let expected = match text_of(native, "align") {
                "start" => 0,
                "end" => length,
                _ => length / 2,
            };
            if native["length"].as_i64().is_some_and(|n| n != length) || before != expected {
                own = None;
                self.note(
                    NoteKind::Transition,
                    Place::Track(track.into()),
                    "The OTIO offsets supersede an older native transition".into(),
                );
            }
        }
        let id = match own.map(|own| text_in(own, "id")) {
            Some(id) if !id.is_empty() => id.to_owned(),
            _ => self.fresh('x'),
        };
        let name = text_of(value, "name");
        let lower = name.to_lowercase();
        let standard = text_of(value, "transition_type") == "SMPTE_Dissolve";
        let read = match own.map(|own| text_in(own, "kind")) {
            Some("dissolve") => TransitionKind::Dissolve,
            Some("crossfade") => TransitionKind::Crossfade,
            Some("dip_to_black") => TransitionKind::DipToBlack,
            Some("dip_to_white") => TransitionKind::DipToWhite,
            _ if kind == TrackKind::Audio => TransitionKind::Crossfade,
            _ if standard => TransitionKind::Dissolve,
            _ if lower.contains("black") => TransitionKind::DipToBlack,
            _ if lower.contains("white") => TransitionKind::DipToWhite,
            _ => {
                let reason = format!(
                    "the transition {name:?} is of a kind of its editor's own: it is read \
                     as a dissolve"
                );
                let place = Place::Item {
                    track: track.to_owned(),
                    item: id.clone(),
                };
                self.note(NoteKind::Transition, place, reason);
                TransitionKind::Dissolve
            }
        };
        Transition {
            id,
            kind: read,
            before,
            after,
            native: own.and_then(|own| own.get("native")).cloned(),
        }
    }

    /// The media that a reference of a clip names, by its id among the media of the
    /// timeline, with the rate that its range is counted at; none for what is no media.
    fn media(
        &mut self,
        reference: &Value,
        clip: &Value,
        rate: Rate,
        kind: TrackKind,
    ) -> Option<String> {
        if let Some(id) = own_of(reference).map(|own| text_in(own, "id")) {
            if let Some(media) = self.media.iter().find(|media| media.id == id) {
                if reference
                    .get("target_url")
                    .and_then(Value::as_str)
                    .is_none_or(|url| {
                        path_of_url(url).replace('\\', "/") == media.path.replace('\\', "/")
                    })
                {
                    return Some(id.to_owned());
                }
            }
        }
        if self.ours && reference.get("target_url").is_none() {
            return None;
        }
        let path = match schema(reference) {
            Some(("ExternalReference", _)) => path_of_url(text_of(reference, "target_url")),
            Some(("ImageSequenceReference", _)) => format!(
                "{}{}{}",
                path_of_url(text_of(reference, "target_url_base")),
                text_of(reference, "name_prefix"),
                text_of(reference, "name_suffix")
            ),
            _ => String::new(),
        };
        let offline = !matches!(schema(reference), Some(("ExternalReference", _)));
        let file = path.rsplit('/').next().unwrap_or("");
        let name = [text_of(reference, "name"), file, text_of(clip, "name")]
            .into_iter()
            .find(|name| !name.is_empty())
            .unwrap_or("Media")
            .to_owned();
        // One file is one media, and so is one name of what has no file.
        let same = |media: &Media| {
            media.offline == offline
                && media.path == path
                && (!path.is_empty() || media.name == name)
        };
        if let Some(found) = self.media.iter_mut().find(|media| same(media)) {
            match kind {
                TrackKind::Audio => found.audio = found.audio.or(Some(UNKNOWN_SOUND)),
                _ => found.video = found.video.or(Some(unknown_picture(rate))),
            }
            return Some(found.id.clone());
        }
        let available = time_range(&reference["available_range"]);
        let id = format!("m{}", self.media.len() + 1);
        let of_picture = kind != TrackKind::Audio;
        self.media.push(Media {
            duration: available.map(|(_, duration)| ticks_of(duration)),
            video: of_picture.then(|| unknown_picture(rate)),
            audio: (!of_picture).then_some(UNKNOWN_SOUND),
            start: available.map(|(start, _)| frames_at(start, rate)),
            offline,
            ..Media::named(id.clone(), name, path)
        });
        Some(id)
    }

    /// A clip of a track: nothing where it lasts no frame.
    #[allow(
        clippy::too_many_lines,
        reason = "the fields of a clip, one after another"
    )]
    fn clip(&mut self, value: &Value, track: &str, kind: TrackKind) -> Option<Item> {
        let mut own = own_of(value);
        let id = match own.map(|own| text_in(own, "id")) {
            Some(id) if !id.is_empty() => id.to_owned(),
            _ => self.fresh('c'),
        };
        let place = || Place::Item {
            track: track.to_owned(),
            item: id.clone(),
        };
        let name = text_of(value, "name");
        // Its media reference: the active one of a `Clip.2`, or the one of a `Clip.1`.
        let key = text_of(value, "active_media_reference_key");
        let reference = value
            .get("media_references")
            .and_then(|references| references.get(key))
            .or_else(|| value.get("media_reference"))
            .unwrap_or(&NULL);
        if let Some(saved) = own.and_then(|meta| meta.get("standard")?.as_object()) {
            if saved.iter().any(|(key, field)| {
                let current = if key == "target_url" {
                    reference.get(key)
                } else {
                    value.get(key)
                };
                current.unwrap_or(&NULL) != field
            }) {
                self.note(NoteKind::Effect, place(), "The clip was edited after export. Current OTIO settings take precedence over its stored native data.".into());
                own = None;
            }
        }
        let available = time_range(&reference["available_range"]);
        // What it shows of its source, and for how long: its range, or all of its media.
        let Some((start, duration)) = time_range(&value["source_range"]).or(available) else {
            let reason = "the clip has no range and its media no length: it is left out";
            self.note(NoteKind::Unknown, place(), reason.to_owned());
            return None;
        };
        let length = frames_at(duration, self.rate);
        if length <= 0 {
            let reason = "the clip lasts no frame of the timeline: it is left out";
            self.note(NoteKind::Unknown, place(), reason.to_owned());
            return None;
        }
        let source_rate = rate_of(start.rate);
        // Missing references have no available_range. Their source timecode is
        // still on the media entry, in the same units the exporter used.
        let offset = available.map_or_else(
            || {
                own_of(reference)
                    .and_then(|meta| {
                        self.media
                            .iter()
                            .find(|media| media.id == text_in(meta, "id"))
                    })
                    .and_then(|media| media.start)
                    .map_or(0.0, super::frames)
            },
            |(origin, _)| origin.value / origin.rate * start.rate,
        );
        if let Some(meta) = own.filter(|meta| !meta.contains_key("standard")) {
            let saved = meta.get("native").unwrap_or(&NULL);
            let stale_range = meta
                .get("range")
                .and_then(|range| ticks_in(&range["start"]))
                .is_some_and(|from| {
                    #[allow(
                        clippy::cast_precision_loss,
                        reason = "convert the source position to OTIO's floating-point frame units"
                    )]
                    let exact = from.ticks as f64 * start.rate / f64::from(from.scale.max(1));
                    (start.value - offset - exact).abs() > 0.99999
                });
            let scalar = value["effects"]
                .as_array()
                .and_then(|effects| {
                    effects
                        .iter()
                        .find_map(|effect| effect["time_scalar"].as_f64())
                })
                .unwrap_or(1.0);
            let old = meta
                .get("speed")
                .and_then(|speed| Some(speed["num"].as_f64()? / speed["den"].as_f64()?));
            let stale_speed = !meta.contains_key("speed_points")
                && (old.unwrap_or(1.0) - scalar).abs() > 1e-7
                && scalar != 0.0;
            if stale_range
                || stale_speed
                || saved["length"].as_i64().is_some_and(|n| n != length)
                || saved["enabled"]
                    .as_bool()
                    .is_some_and(|enabled| enabled != value["enabled"].as_bool().unwrap_or(true))
                || saved["name"]
                    .as_str()
                    .is_some_and(|previous| previous != name)
            {
                self.note(
                    NoteKind::Effect,
                    place(),
                    "Current OTIO clip fields supersede older native data.".into(),
                );
                own = None;
            }
        }
        // How it plays: what the studio wrote exactly, else its effects of speed.
        let mut timing = Timing::AS_SOURCE;
        let effects = value.get("effects").and_then(Value::as_array);
        for effect in effects.into_iter().flatten() {
            match schema(effect) {
                Some(("LinearTimeWarp", _)) => {
                    let scalar = effect.get("time_scalar").and_then(Value::as_f64);
                    timing = Timing::of_scalar(scalar.unwrap_or(1.0));
                }
                Some(("FreezeFrame", _)) => timing = Timing::Freeze,
                other => {
                    let said = other.map_or("effect", |(name, _)| name);
                    let reason = format!(
                        "the {said} {:?} of the clip is not done",
                        text_of(effect, "effect_name")
                    );
                    self.note(NoteKind::Effect, place(), reason);
                }
            }
        }
        if let Some(own) = own {
            let fraction = own.get("speed").and_then(|speed| {
                Some(SignedSpeed {
                    num: speed.get("num")?.as_i64()?,
                    den: u32::try_from(speed.get("den")?.as_u64()?).ok()?,
                })
            });
            if let Some(speed) = fraction.filter(|speed| speed.num != 0 && speed.den != 0) {
                timing = Timing::Constant(speed);
            }
            let points = own.get("speed_points").cloned();
            if let Some(Ok(points)) = points.map(serde_json::from_value::<Vec<SpeedPoint>>) {
                timing = Timing::Variable(points);
            }
        }
        let said = |key: &str| own.and_then(|own| own.get(key)?.as_str());
        let content = if let Some(text) = said("title") {
            Content::Title {
                text: text.to_owned(),
            }
        } else if let Some(text) = said("subtitle") {
            Content::Subtitle {
                text: text.to_owned(),
            }
        } else if let Some(color) = said("color").and_then(rgba_of) {
            Content::Color { rgba: color }
        } else if matches!(schema(reference), Some(("GeneratorReference", _))) {
            let reason = format!(
                "the generator {:?} of the clip is not read: it is a black colour",
                text_of(reference, "generator_kind")
            );
            self.note(NoteKind::Generator, place(), reason);
            Content::Color {
                rgba: [0, 0, 0, 255],
            }
        } else if let Some(media) = self.media(reference, value, source_rate, kind) {
            if matches!(schema(reference), Some(("ImageSequenceReference", _))) {
                let reason = "the clip is of a sequence of images, which is not read: its \
                              media is offline";
                self.note(NoteKind::Offline, place(), reason.to_owned());
            }
            // The range as the studio wrote it, else from the start of its media for as much
            // of it as its speed shows.
            let written = own.and_then(|own| own.get("range")).and_then(|range| {
                Some(SourceRange {
                    start: ticks_in(range.get("start")?)?,
                    duration: ticks_in(range.get("duration")?)?,
                })
            });
            let range = written.unwrap_or_else(|| {
                let from = ticks_of(Rational {
                    value: start.value - offset,
                    rate: start.rate,
                });
                let shown = match &timing {
                    Timing::Constant(speed) => {
                        #[allow(clippy::cast_precision_loss, reason = "a speed")]
                        let times = (speed.num as f64 / f64::from(speed.den.max(1))).abs();
                        duration.value * times
                    }
                    Timing::Freeze => 0.0,
                    Timing::Variable(_) => duration.value,
                };
                // In the ticks that it begins in, whatever rate its duration is told at.
                let per = f64::from(from.scale) / duration.rate;
                SourceRange {
                    start: from,
                    duration: Time {
                        ticks: nearest(shown * per),
                        scale: from.scale,
                    },
                }
            });
            Content::Media { media, range }
        } else {
            // A clip of the studio whose media is not in its list: it shows nothing known.
            let reason = "the media of the clip is not among the media of the file";
            self.note(NoteKind::Offline, place(), reason.to_owned());
            Content::Color {
                rgba: [0, 0, 0, 255],
            }
        };
        let mut markers = vec![];
        self.markers(value, start.value, source_rate, &mut markers);
        let of_media = match &content {
            Content::Media { media, .. } => self.media.iter().find(|m| m.id == *media),
            _ => None,
        };
        // A name that is not that of its media is its own.
        let own_name = match own {
            Some(own) => own.get("own_name") == Some(&Value::Bool(true)),
            None => !name.is_empty() && of_media.is_some_and(|media| media.name != name),
        };
        let shown_by = match (name, of_media) {
            ("", Some(media)) => media.name.clone(),
            ("", None) => "Clip".to_owned(),
            (name, _) => name.to_owned(),
        };
        let of = |key: &str| own.and_then(|own| own.get(key));
        let transform = of("transform").and_then(|value| {
            let [x, y, scale, rotation, opacity] =
                settings(value, ["x", "y", "scale", "rotation", "opacity"])?;
            Some(Transform {
                x,
                y,
                scale,
                rotation,
                opacity,
            })
        });
        let crop = of("crop").and_then(|value| {
            let [left, right, top, bottom, softness] =
                settings(value, ["left", "right", "top", "bottom", "softness"])?;
            Some(Crop {
                left,
                right,
                top,
                bottom,
                softness,
            })
        });
        let clip = Clip {
            enabled: value
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            timing,
            link: said("link").map(str::to_owned),
            own_name: own_name.then(|| shown_by.clone()),
            markers,
            transform,
            crop,
            composite: said("composite").map(str::to_owned),
            level: of("level").and_then(keyed),
            pan: of("pan").and_then(keyed),
            native: of("native").cloned(),
            ..Clip::new(id, shown_by, length, content)
        };
        Some(Item::Clip(Box::new(clip)))
    }
}

/// The sound of media of which nothing is known but that a track of sound plays it.
const UNKNOWN_SOUND: Sound = Sound {
    rate: 0,
    channels: 0,
};

/// The picture of media of which nothing is known but the rate that its frames are counted
/// at.
fn unknown_picture(rate: Rate) -> Picture {
    Picture {
        width: 0,
        height: 0,
        rate,
        still: false,
    }
}

/// A colour that the studio wrote as `#rrggbbaa`.
fn rgba_of(text: &str) -> Option<[u8; 4]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 8 || !digits.is_ascii() {
        return None;
    }
    let mut rgba = [0; 4];
    for (at, channel) in rgba.iter_mut().enumerate() {
        *channel = u8::from_str_radix(&digits[at * 2..at * 2 + 2], 16).ok()?;
    }
    Some(rgba)
}

/// The `length` frames from frame `from` of the items of a track: with a gap before them
/// for what lies before its first frame.
fn shown_part(items: Vec<Item>, from: i64, length: i64, rate: Rate) -> Vec<Item> {
    let mut kept = vec![];
    let before = from.saturating_neg().clamp(0, length.max(0));
    if before > 0 {
        kept.push(Item::Gap(Gap { length: before }));
    }
    kept.extend(cut_to(items, from.max(0), length - before, rate));
    let taken = kept
        .iter()
        .map(Item::length)
        .fold(0_i64, i64::saturating_add);
    if length > taken {
        kept.push(Item::Gap(Gap {
            length: length - taken,
        }));
    }
    kept
}

/// The items of a track or a stack inside a track, cut to the `length` frames from frame
/// `from` that it shows: an item that lies across an end is cut there, a clip showing so much
/// less of its source, and a transition at an end is left out.
fn cut_to(items: Vec<Item>, from: i64, length: i64, rate: Rate) -> Vec<Item> {
    let (first, last) = (from, from.saturating_add(length));
    let mut kept = vec![];
    let mut at = 0_i64;
    for item in items {
        let lasts = item.length();
        let (begins, ends) = (at, at.saturating_add(lasts));
        at = ends;
        // The frames of it that are cut away at its head and at its tail.
        let head = (first - begins).clamp(0, lasts);
        let tail = (ends - last).clamp(0, lasts);
        match item {
            Item::Transition(_) if begins <= first || begins >= last => {}
            Item::Transition(_) => kept.push(item),
            _ if head + tail >= lasts => {}
            Item::Gap(_) => kept.push(Item::Gap(Gap {
                length: lasts - head - tail,
            })),
            Item::Clip(mut clip) => {
                clip.length = lasts - head - tail;
                clip.markers
                    .retain(|marker| marker.at >= head && marker.at < lasts - tail);
                for marker in &mut clip.markers {
                    marker.at -= head;
                }
                if let (Content::Media { range, .. }, Timing::Constant(speed)) =
                    (&mut clip.content, &clip.timing)
                {
                    // Forward, its head is the start of what it shows; backward, its tail.
                    let (before, after) = if speed.is_backward() {
                        (tail, head)
                    } else {
                        (head, tail)
                    };
                    let scale = range.start.scale;
                    let ticks = |frames: i64| {
                        let over = i128::from(frames)
                            * i128::from(speed.num.unsigned_abs())
                            * i128::from(rate.den)
                            * i128::from(scale);
                        let under = i128::from(speed.den.max(1)) * i128::from(rate.num);
                        i64::try_from(over / under).unwrap_or(i64::MAX)
                    };
                    let (less_before, less_after) = (ticks(before), ticks(after));
                    range.start.ticks = range.start.ticks.saturating_add(less_before);
                    let less = less_before.saturating_add(less_after);
                    range.duration.ticks = range.duration.ticks.saturating_sub(less).max(0);
                }
                kept.push(Item::Clip(clip));
            }
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::from_model;
    use crate::otio::export;
    use crate::otio::tests::demo;

    fn written_and_read(timeline: &Timeline) -> Timeline {
        import(&export(timeline).text).unwrap()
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
    fn a_file_of_the_studio_is_read_back_as_the_timeline_that_was_written() {
        // A timeline made by hand, with nothing of a project behind it.
        let timeline = demo();
        assert_eq!(written_and_read(&timeline), timeline);
        // And one of a project, with what the project keeps of everything: all but the notes
        // of what the project has beyond it, which are not of the file.
        let project = from_model::tests::cut();
        let mut timeline = from_model::tests::starting(&project, 90000, false);
        timeline.notes.clear();
        assert_eq!(written_and_read(&timeline), timeline);
    }

    #[test]
    fn a_file_that_an_older_version_wrote_under_its_former_name_is_read_as_this_one_is() {
        let project = from_model::tests::cut();
        let mut timeline = from_model::tests::starting(&project, 90000, false);
        timeline.notes.clear();
        // As Columbina wrote it, what only it reads under its name.
        let text = export(&timeline)
            .text
            .replace(&format!("\"{OWN}\":"), &format!("\"{FORMER_OWN}\":"));
        assert!(!text.contains(OWN));
        assert_eq!(import(&text).unwrap(), timeline);
    }

    #[test]
    fn what_other_formats_have_no_place_for_comes_back_from_the_metadata() {
        let mut timeline = demo();
        let marker = |at: i64, length: i64, color: &str, name: &str, note: &str| Marker {
            at,
            length,
            color: color.into(),
            name: name.into(),
            note: note.into(),
        };
        timeline.markers = vec![
            marker(30, 0, "BLUE", "Scene 2", "check the cut"),
            marker(100, 12, "", "", ""),
        ];
        timeline.drop_frame = true;
        timeline.rate = Rate {
            num: 30000,
            den: 1001,
        };
        timeline.tracks[1].enabled = false;
        timeline.tracks[1].locked = true;
        let media = &mut timeline.media[0];
        (media.offline, media.duration) = (true, None);
        (media.reel, media.start) = (Some("A001".into()), Some(86400));
        let at = |ticks: i64| Time {
            ticks,
            scale: 24000,
        };
        let first = clip_mut(&mut timeline, "a");
        first.own_name = Some("Opening".into());
        first.name = "Opening".into();
        first.markers = vec![marker(6, 2, "GREEN", "Smile", "")];
        first.transform = Some(Transform {
            x: Keyed {
                value: 0.25,
                keys: vec![
                    KeyPoint {
                        at: at(48000),
                        value: 0.25,
                    },
                    KeyPoint {
                        at: at(72000),
                        value: 0.5,
                    },
                ],
            },
            y: Keyed::fixed(0.0),
            scale: Keyed::fixed(1.5),
            rotation: Keyed::fixed(-3.0),
            opacity: Keyed::fixed(0.8),
        });
        first.crop = Some(Crop {
            left: Keyed::fixed(0.1),
            right: Keyed::fixed(0.0),
            top: Keyed::fixed(0.0),
            bottom: Keyed::fixed(0.2),
            softness: Keyed::fixed(0.0),
        });
        first.composite = Some("screen".into());
        let fast = clip_mut(&mut timeline, "b");
        fast.timing = Timing::Variable(vec![
            SpeedPoint {
                frame: 0,
                speed: SignedSpeed { num: 1, den: 1 },
            },
            SpeedPoint {
                frame: 12,
                speed: SignedSpeed { num: 3, den: 1 },
            },
        ]);
        let title = clip_mut(&mut timeline, "t");
        title.content = Content::Color {
            rgba: [16, 32, 48, 255],
        };
        title.name = "Solid Color".into();
        let sound = clip_mut(&mut timeline, "c");
        sound.timing = Timing::Freeze;
        sound.level = Some(Keyed::fixed(-6.0));
        sound.pan = Some(Keyed {
            value: -1.0,
            keys: vec![KeyPoint {
                at: at(48000),
                value: -1.0,
            }],
        });
        for item in &mut timeline.tracks[0].items {
            if let Item::Transition(transition) = item {
                transition.kind = TransitionKind::DipToWhite;
            }
        }
        assert_eq!(written_and_read(&timeline), timeline);
    }

    fn time(value: f64, rate: f64) -> Value {
        json!({ "OTIO_SCHEMA": "RationalTime.1", "rate": rate, "value": value })
    }

    fn range(start: f64, duration: f64, rate: f64) -> Value {
        json!({
            "OTIO_SCHEMA": "TimeRange.1",
            "start_time": time(start, rate),
            "duration": time(duration, rate),
        })
    }

    /// A clip of a file of another editor: `Clip.1`, of the range `from` for `lasts` frames of
    /// 24 a second of a file that begins at its frame 100.
    fn foreign_clip(name: &str, file: &str, from: f64, lasts: f64) -> Value {
        json!({
            "OTIO_SCHEMA": "Clip.1",
            "name": name,
            "source_range": range(from, lasts, 24.0),
            "media_reference": {
                "OTIO_SCHEMA": "ExternalReference.1",
                "name": "",
                "target_url": format!("file:///D:/shoot/{file}"),
                "available_range": range(100.0, 480.0, 24.0),
            },
        })
    }

    fn noted(timeline: &Timeline) -> Vec<(&'static str, String)> {
        timeline
            .notes
            .iter()
            .map(|note| {
                let place = match &note.place {
                    Place::Timeline => "timeline".to_owned(),
                    Place::Track(track) => track.clone(),
                    Place::Item { track, item } => format!("{track}/{item}"),
                    Place::Media(media) => media.clone(),
                };
                (note.kind.name(), place)
            })
            .collect()
    }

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

    /// The media of a clip, and the frames of 24 a second that it begins at and shows of it.
    fn shown(timeline: &Timeline, id: &str) -> (String, i64, i64) {
        let found = timeline
            .tracks
            .iter()
            .flat_map(|track| &track.items)
            .find_map(|item| match item {
                Item::Clip(clip) if clip.id == id => Some(&**clip),
                _ => None,
            });
        match &found.unwrap().content {
            Content::Media { media, range } => {
                assert_eq!((range.start.scale, range.duration.scale), (24, 24));
                (media.clone(), range.start.ticks, range.duration.ticks)
            }
            other => panic!("{id} is not cut from media: {other:?}"),
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn a_file_of_another_editor_is_read_by_its_standard_fields() {
        let mut slow = foreign_clip("Slow", "b.mov", 148.0, 48.0);
        slow["effects"] = json!([
            { "OTIO_SCHEMA": "LinearTimeWarp.1", "effect_name": "LinearTimeWarp", "time_scalar": 0.5 },
            { "OTIO_SCHEMA": "Effect.1", "effect_name": "Blur" },
        ]);
        slow["markers"] = json!([{
            "OTIO_SCHEMA": "Marker.2", "name": "Look", "color": "PINK",
            "marked_range": range(160.0, 1.0, 24.0),
        }]);
        slow["enabled"] = json!(false);
        let mut held = foreign_clip("b.mov", "b.mov", 200.0, 24.0);
        held["effects"] = json!([{ "OTIO_SCHEMA": "FreezeFrame.1", "effect_name": "FreezeFrame" }]);
        let generator = json!({
            "OTIO_SCHEMA": "Clip.2",
            "name": "Bars",
            "source_range": range(0.0, 24.0, 24.0),
            "media_references": {
                "DEFAULT_MEDIA": { "OTIO_SCHEMA": "MissingReference.1", "name": "" },
                "high": { "OTIO_SCHEMA": "GeneratorReference.1", "generator_kind": "SMPTEBars" },
            },
            "active_media_reference_key": "high",
        });
        let missing = json!({
            "OTIO_SCHEMA": "Clip.2",
            "name": "Lost shot",
            "source_range": range(10.0, 12.0, 24.0),
            "media_references": {
                "DEFAULT_MEDIA": { "OTIO_SCHEMA": "MissingReference.1", "name": "" },
            },
            "active_media_reference_key": "DEFAULT_MEDIA",
        });
        let picture = json!({
            "OTIO_SCHEMA": "Track.1", "name": "", "kind": "Video",
            "children": [
                foreign_clip("Opening", "a.mov", 124.0, 48.0),
                {
                    "OTIO_SCHEMA": "Transition.1", "name": "Wipe Left", "transition_type": "Custom",
                    "in_offset": time(4.0, 24.0), "out_offset": time(8.0, 24.0),
                },
                slow,
                { "OTIO_SCHEMA": "Gap.1", "source_range": range(0.0, 12.0, 24.0) },
                held,
                { "OTIO_SCHEMA": "Wobble.7", "name": "odd", "source_range": range(0.0, 6.0, 24.0) },
                generator,
                missing,
            ],
            "markers": [{
                "OTIO_SCHEMA": "Marker.1", "name": "Of the track",
                "marked_range": range(72.0, 0.0, 24.0),
            }],
        });
        let sound = json!({
            "OTIO_SCHEMA": "Track.1", "name": "Dialogue", "kind": "Audio", "enabled": false,
            "children": [
                foreign_clip("a.mov", "a.mov", 124.0, 48.0),
                {
                    "OTIO_SCHEMA": "Transition.1", "name": "", "transition_type": "SMPTE_Dissolve",
                    "in_offset": time(0.0, 24.0), "out_offset": time(6.0, 24.0),
                },
                foreign_clip("b.mov", "b.mov", 148.0, 48.0),
            ],
        });
        let data =
            json!({ "OTIO_SCHEMA": "Track.1", "name": "Notes", "kind": "Data", "children": [] });
        let document = json!({
            "OTIO_SCHEMA": "SerializableCollection.1",
            "name": "two cuts",
            "children": [
                {
                    "OTIO_SCHEMA": "Timeline.1",
                    "name": "Reel 1",
                    "global_start_time": time(86400.0, 24.0),
                    "tracks": {
                        "OTIO_SCHEMA": "Stack.1",
                        "children": [picture, sound, data],
                        "markers": [{
                            "OTIO_SCHEMA": "Marker.2", "name": "Of the stack", "color": "RED",
                            "comment": "said aloud", "marked_range": range(10.0, 5.0, 24.0),
                        }],
                    },
                },
                { "OTIO_SCHEMA": "Timeline.1", "name": "Reel 2", "tracks": { "OTIO_SCHEMA": "Stack.1" } },
            ],
        });
        let timeline = import(&document.to_string()).unwrap();
        assert_eq!(
            (timeline.name.as_str(), timeline.id.as_str()),
            ("Reel 1", "")
        );
        assert_eq!(timeline.rate, Rate { num: 24, den: 1 });
        assert_eq!((timeline.start, timeline.drop_frame), (86400, false));
        assert_eq!(
            (timeline.width, timeline.height, timeline.sample_rate),
            (1920, 1080, 48000)
        );
        let [video, audio] = timeline.tracks.as_slice() else {
            panic!("two tracks: {:?}", timeline.tracks.len());
        };
        // A track with no name is named by its id.
        assert_eq!(
            (video.id.as_str(), video.name.as_str(), video.enabled),
            ("V1", "V1", true)
        );
        assert_eq!(
            (audio.id.as_str(), audio.name.as_str(), audio.enabled),
            ("A1", "Dialogue", false)
        );
        // What is of no kind known keeps its place as a gap, where it has a length.
        assert_eq!(
            row(video),
            [
                "clip c1 48",
                "transition x1 4+8",
                "clip c2 48",
                "gap 12",
                "clip c3 24",
                "gap 6",
                "clip c4 24",
                "clip c5 12",
            ]
        );
        assert_eq!(
            row(audio),
            ["clip c6 48", "transition x2 0+6", "clip c7 48"]
        );
        // The media: a file once however many clips are cut from it, counted from the start
        // of what it has; and what has no file, by its name.
        let media: Vec<_> = timeline
            .media
            .iter()
            .map(|m| {
                (
                    m.id.as_str(),
                    m.name.as_str(),
                    m.path.as_str(),
                    m.start,
                    m.offline,
                )
            })
            .collect();
        assert_eq!(
            media,
            [
                ("m1", "a.mov", "D:/shoot/a.mov", Some(100), false),
                ("m2", "b.mov", "D:/shoot/b.mov", Some(100), false),
                ("m3", "Lost shot", "", None, true),
            ]
        );
        assert_eq!(
            timeline.media[0].duration,
            Some(Time {
                ticks: 480,
                scale: 24
            })
        );
        assert!(timeline.media[0].video.is_some() && timeline.media[0].audio.is_some());
        assert_eq!(shown(&timeline, "c1"), ("m1".to_owned(), 24, 48));
        // Half as fast, it shows half as much of its source.
        assert_eq!(shown(&timeline, "c2"), ("m2".to_owned(), 48, 24));
        assert_eq!(shown(&timeline, "c3"), ("m2".to_owned(), 100, 0));
        assert_eq!(shown(&timeline, "c5"), ("m3".to_owned(), 10, 12));
        let clips: Vec<&Clip> = video
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Clip(clip) => Some(&**clip),
                _ => None,
            })
            .collect();
        let [opening, slow, held, bars, lost] = clips.as_slice() else {
            panic!("five clips");
        };
        // A name that is not that of the media is the clip's own.
        assert_eq!(opening.own_name.as_deref(), Some("Opening"));
        assert_eq!((held.name.as_str(), &held.own_name), ("b.mov", &None));
        assert_eq!(
            slow.timing,
            Timing::Constant(SignedSpeed { num: 1, den: 2 })
        );
        assert!(!slow.enabled);
        // Its marker, 12 frames into what it shows, is 12 frames into it.
        assert_eq!(
            slow.markers,
            [Marker {
                at: 12,
                length: 1,
                color: "PINK".into(),
                name: "Look".into(),
                note: String::new(),
            }]
        );
        assert_eq!(held.timing, Timing::Freeze);
        assert_eq!(
            bars.content,
            Content::Color {
                rgba: [0, 0, 0, 255]
            }
        );
        assert_eq!(lost.own_name, None);
        let kinds: Vec<_> = [&video.items[1], &audio.items[1]]
            .iter()
            .map(|item| match item {
                Item::Transition(transition) => transition.kind,
                _ => panic!("a transition"),
            })
            .collect();
        assert_eq!(kinds, [TransitionKind::Dissolve, TransitionKind::Crossfade]);
        // The markers of the stack and of the tracks are those of the timeline.
        let markers: Vec<_> = timeline
            .markers
            .iter()
            .map(|m| {
                (
                    m.at,
                    m.length,
                    m.color.as_str(),
                    m.name.as_str(),
                    m.note.as_str(),
                )
            })
            .collect();
        assert_eq!(
            markers,
            [
                (10, 5, "RED", "Of the stack", "said aloud"),
                (72, 0, "", "Of the track", ""),
            ]
        );
        let place = |text: &str| text.to_owned();
        assert_eq!(
            noted(&timeline),
            [
                ("collection", place("timeline")),
                ("transition", place("V1/x1")),
                ("effect", place("V1/c2")),
                ("unknown", place("V1")),
                ("generator", place("V1/c4")),
                ("track", place("timeline")),
                ("rate", place("timeline")),
            ]
        );
        assert!(timeline.notes[0].reason.contains("Reel 1"));
        assert!(timeline.notes[2].reason.contains("Blur"));
        assert!(timeline.notes[3].reason.contains("Wobble.7"));
    }

    #[test]
    fn a_track_or_a_stack_inside_a_track_is_laid_flat() {
        // A stack of two tracks inside a track, which shows 20 frames of it from its frame 6;
        // and a track inside it, whole.
        let inner = json!({
            "OTIO_SCHEMA": "Stack.1",
            "name": "Compound",
            "source_range": range(6.0, 20.0, 24.0),
            "children": [
                {
                    "OTIO_SCHEMA": "Track.1", "kind": "Video",
                    "children": [
                        foreign_clip("one", "a.mov", 110.0, 12.0),
                        foreign_clip("two", "b.mov", 120.0, 12.0),
                        foreign_clip("three", "a.mov", 300.0, 12.0),
                    ],
                },
                { "OTIO_SCHEMA": "Track.1", "kind": "Video", "children": [] },
            ],
        });
        let whole = json!({
            "OTIO_SCHEMA": "Track.1", "name": "Nested", "kind": "Video",
            "children": [foreign_clip("four", "b.mov", 200.0, 8.0)],
        });
        let document = json!({
            "OTIO_SCHEMA": "Track.1",
            "name": "Flat",
            "kind": "Video",
            "source_range": range(-5.0, 100.0, 24.0),
            "children": [foreign_clip("zero", "a.mov", 100.0, 10.0), inner, whole],
        });
        let timeline = import(&document.to_string()).unwrap();
        assert_eq!(timeline.name, "Flat");
        let [track] = timeline.tracks.as_slice() else {
            panic!("one track");
        };
        // Five frames of nothing before the track's own first frame; then the last six frames
        // of `one`, all of `two`, and the first two of `three`.
        assert_eq!(
            row(track),
            [
                "gap 5",
                "clip c1 10",
                "clip c2 6",
                "clip c3 12",
                "clip c4 2",
                "clip c5 8",
                "gap 57",
            ]
        );
        assert_eq!(shown(&timeline, "c2"), ("m1".to_owned(), 16, 6));
        assert_eq!(shown(&timeline, "c3"), ("m2".to_owned(), 20, 12));
        assert_eq!(shown(&timeline, "c4"), ("m1".to_owned(), 200, 2));
        assert_eq!(
            noted(&timeline),
            [
                ("nested", "V1".to_owned()),
                ("nested", "V1".to_owned()),
                ("rate", "timeline".to_owned()),
            ]
        );
        assert!(timeline.notes[0]
            .reason
            .contains("its 1 other tracks are left out"));
    }

    #[test]
    fn what_is_no_otio_is_refused_and_what_is_not_known_is_passed_over() {
        assert!(matches!(import("{ not json"), Err(OtioError::Json(_))));
        assert_eq!(
            import("{\"OTIO_SCHEMA\": \"Clip.2\"}"),
            Err(OtioError::NoTimeline("Clip.2".into()))
        );
        assert_eq!(
            import("[1, 2]"),
            Err(OtioError::NoTimeline("of no schema".into()))
        );
        // A timeline of nothing is a timeline of nothing, at 24 frames a second.
        let empty = import("\u{feff}{\"OTIO_SCHEMA\": \"Timeline.1\", \"name\": \"\"}").unwrap();
        assert_eq!(
            (empty.name.as_str(), empty.rate),
            ("Timeline", Rate { num: 24, den: 1 })
        );
        assert_eq!(empty.tracks, [] as [crate::ir::Track; 0]);
        assert_eq!(noted(&empty), [("rate", "timeline".to_owned())]);
        assert_eq!(empty.notes[0].reason, crate::otio::INFERRED_FORMAT);
        // The rates of the NTSC family as they are written.
        for (written, num, den) in [
            (23.976, 24000, 1001),
            (23.98, 24000, 1001),
            (29.97, 30000, 1001),
            (59.94, 60000, 1001),
            (25.0, 25, 1),
            (12.5, 12500, 1000),
        ] {
            assert_eq!(rate_of(written), Rate { num, den }, "{written}");
        }
    }
}
