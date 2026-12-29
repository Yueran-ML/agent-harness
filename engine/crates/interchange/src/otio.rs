//! A timeline written as `OpenTimelineIO` JSON (`.otio`, the `otio_json` adapter) and read
//! from it ([`import`], whose module says what is read), which
//! `DaVinci Resolve` exports and imports (Reference Manual 20, pp. 4091–4092, 1203–1206), as
//! do Premiere and the tools built on the library of the Academy Software Foundation.
//!
//! # What is written
//!
//! The objects are those that the library writes, each with its `OTIO_SCHEMA`: a `Timeline.1`
//! whose `tracks` are a `Stack.1` of `Track.1`, the tracks of picture first, from the lowest
//! up, and then those of sound; in each, `Clip.2`, `Gap.1` and `Transition.1`, with times as
//! `RationalTime.1` and ranges as `TimeRange.1`.
//!
//! - **The timeline.** Its name, and the number of its first frame as its `global_start_time`,
//!   at its rate. Its markers are those of the stack.
//! - **A clip of media.** An `ExternalReference.1` to its file, as a `file:` URL, with how
//!   long the file lasts as its `available_range`. Its `source_range` begins at the frame of
//!   its media that it begins in, at the rate of the media, and lasts as long as the clip lasts
//!   on the timeline, told at that rate too, whatever its speed, as the adapters of the library
//!   write a clip that is retimed. A clip of sound whose media has no picture counts both in
//!   frames of the timeline. The frames of a source are counted from the timecode of its
//!   first frame, where that is known, and from 0 where it is not, which is noted. Media
//!   whose file is not there is a `MissingReference.1` of its name.
//! - **Speed.** A `LinearTimeWarp.1` whose `time_scalar` is the speed, below 0 backward; a
//!   `FreezeFrame.1` for a clip held on one picture. OTIO has no speed that changes on the way:
//!   a clip with speed points is written at the one speed that shows the same range of its
//!   media, and its speed points are kept for the studio.
//! - **A transition.** Its frames before the cut as `in_offset` and after it as `out_offset`.
//!   A dissolve and a crossfade are `SMPTE_Dissolve`; a dip to black or to white is `Custom`,
//!   by its name.
//! - **A marker.** A `Marker.2`, which every version of the library since 0.12 reads: its
//!   name, its colour, and its range, in the frames of the timeline for a marker of the
//!   timeline and in those of the source of its clip for a marker of a clip.
//! - **A title or a colour.** A clip with a `MissingReference.1`.
//! - **A clip or a track that is not seen or heard** is written with `enabled` false.
//!
//! Each object has every field that the library writes of it (version 0.18): so an item has a
//! `color`, which is none, and a transition and an effect are `enabled`.
//!
//! # What only the studio reads
//!
//! Everything else is under `metadata["clavilux"]`, which other programs keep and pass on
//! without reading. On each clip, track and transition: its id, what the formats of other
//! editors have no place for (the text of a title, a colour, the exact range of its media and
//! its speed as fractions, speed points, where its picture is put, how it is cut and laid over
//! what is below it, the level and the pan of its sound, each with its keys), and what the
//! project keeps of it (`native`). On the timeline: its settings, the order of its tracks,
//! its media, and its tracks of subtitles, which OTIO has no track for. So a file that the
//! studio wrote is read back as the timeline that it was written from ([`import`]).

use std::fmt::Write as _;

use clavilux_model::{Rate, Time};
use serde_json::{json, Map, Value};

use crate::ir::{
    in_frames, Clip, Content, Crop, Item, Keyed, Marker, Media, Note, NoteKind, Place, Timeline,
    Timing, Track, TrackKind, Transform, Transition, TransitionKind,
};
use crate::Exported;

mod archive;

pub(crate) const INFERRED_FORMAT: &str = "The OTIO file omits the picture dimensions. The importer uses the first available picture, or 1920 × 1080. Missing audio rates default to 48 kHz. Review both in timeline settings.";
mod read;

pub use archive::{import_archive, import_archive_reader};
pub use read::{import, OtioError};

/// The version of what is written under `metadata["clavilux"]`.
pub const METADATA_FORMAT: u32 = 1;

/// The key of what only the studio reads, in the metadata of an object.
pub(crate) const OWN: &str = "clavilux";

/// That key as an older version of the program, Columbina, wrote it: read as [`OWN`] is, where
/// an object has no [`OWN`].
pub(crate) const FORMER_OWN: &str = "columbina";

/// The key of the one media reference of a clip, as the library names it.
const DEFAULT_MEDIA: &str = "DEFAULT_MEDIA";

/// The colour of a marker that names none, as the library has it.
const MARKER_COLOR: &str = "RED";

/// The colours of the markers of `DaVinci` that the library does not name, each with the
/// nearest that it does (`PINK`, `RED`, `ORANGE`, `YELLOW`, `GREEN`, `CYAN`, `BLUE`,
/// `PURPLE`, `MAGENTA`, `BLACK`, `WHITE`).
const NEAREST_COLORS: [(&str, &str); 9] = [
    ("FUCHSIA", "MAGENTA"),
    ("ROSE", "PINK"),
    ("LAVENDER", "PURPLE"),
    ("SKY", "CYAN"),
    ("MINT", "GREEN"),
    ("LEMON", "YELLOW"),
    ("SAND", "ORANGE"),
    ("COCOA", "ORANGE"),
    ("CREAM", "WHITE"),
];

/// The colour that a marker of colour `color` is written with: the library's red for one
/// that names none, the nearest of the library's for one of `DaVinci`'s that it has not, and
/// the colour as it is named for any other. The colour itself is kept beside it, for the
/// studio.
fn marker_color(color: &str) -> &str {
    if color.is_empty() {
        return MARKER_COLOR;
    }
    NEAREST_COLORS
        .iter()
        .find(|(theirs, _)| theirs.eq_ignore_ascii_case(color))
        .map_or(color, |(_, nearest)| *nearest)
}

/// `timeline` as the text of an `.otio` file, with what the file does not carry for other
/// programs.
#[must_use]
pub fn export(timeline: &Timeline) -> Exported {
    let (value, notes) = document(timeline);
    Exported {
        text: format!("{value:#}\n"),
        notes,
    }
}

/// `timeline` as the JSON of an `.otio` file, with what the file does not carry for other
/// programs.
#[must_use]
pub fn document(timeline: &Timeline) -> (Value, Vec<Note>) {
    let mut notes = vec![];
    let rate = timeline.rate;
    let mut children = vec![];
    let mut subtitles = vec![];
    for kind in [TrackKind::Video, TrackKind::Audio, TrackKind::Subtitle] {
        for track in timeline.tracks.iter().filter(|track| track.kind == kind) {
            if kind == TrackKind::Subtitle {
                subtitles.push(subtitle_track(track));
                notes.push(Note {
                    kind: NoteKind::Subtitle,
                    place: Place::Track(track.id.clone()),
                    reason: "OTIO has no track of subtitles: the track is kept for the studio \
                             alone, in the metadata of the timeline"
                        .into(),
                });
            } else {
                children.push(track_value(timeline, track, &mut notes));
            }
        }
    }
    let unknown_start = |media: &Media| !media.offline && media.start.is_none();
    if timeline.media.iter().any(unknown_start) {
        notes.push(Note {
            kind: NoteKind::SourceTimecode,
            place: Place::Timeline,
            reason: "the timecode of the sources is not known: each is counted from its first \
                     frame as 0, and another editor may place a clip otherwise in a source \
                     that has a timecode of its own"
                .into(),
        });
    }
    let mut own = Map::new();
    own.insert("format".into(), METADATA_FORMAT.into());
    own.insert("id".into(), timeline.id.clone().into());
    own.insert("rate".into(), json!({ "num": rate.num, "den": rate.den }));
    own.insert("width".into(), timeline.width.into());
    own.insert("height".into(), timeline.height.into());
    own.insert("sample_rate".into(), timeline.sample_rate.into());
    own.insert("drop_frame".into(), timeline.drop_frame.into());
    let order: Vec<&str> = timeline.tracks.iter().map(|t| t.id.as_str()).collect();
    own.insert("tracks".into(), json!(order));
    let media: Vec<Value> = timeline.media.iter().map(media_value).collect();
    own.insert("media".into(), Value::Array(media));
    own.insert("subtitles".into(), Value::Array(subtitles));
    if let Some(native) = &timeline.native {
        own.insert("native".into(), native.clone());
    }
    let markers: Vec<Value> = timeline
        .markers
        .iter()
        .map(|marker| marker_value(marker, frames(marker.at), frames(marker.length), rate))
        .collect();
    let value = json!({
        "OTIO_SCHEMA": "Timeline.1",
        "metadata": { OWN: own },
        "name": timeline.name,
        "global_start_time": time(frames(timeline.start), rate),
        "tracks": {
            "OTIO_SCHEMA": "Stack.1",
            "metadata": {},
            "name": "tracks",
            "source_range": null,
            "effects": [],
            "color": null,
            "markers": markers,
            "enabled": true,
            "children": children,
        },
    });
    (value, notes)
}

/// A count of frames as OTIO keeps every time: a double.
#[allow(
    clippy::cast_precision_loss,
    reason = "a count of frames within 2^53, as the project keeps every whole number"
)]
fn frames(count: i64) -> f64 {
    count as f64
}

/// A rate as OTIO keeps it: frames a second, as a double.
fn per_second(rate: Rate) -> f64 {
    f64::from(rate.num) / f64::from(rate.den.max(1))
}

/// A `RationalTime.1`: `value` frames of `rate`.
fn time(value: f64, rate: Rate) -> Value {
    json!({ "OTIO_SCHEMA": "RationalTime.1", "rate": per_second(rate), "value": value })
}

/// A `TimeRange.1` of `duration` frames from frame `start`, both of `rate`.
fn range(start: f64, duration: f64, rate: Rate) -> Value {
    json!({
        "OTIO_SCHEMA": "TimeRange.1",
        "duration": time(duration, rate),
        "start_time": time(start, rate),
    })
}

/// A time of a source as the studio keeps it: so many ticks of a scale.
fn ticks(time: Time) -> Value {
    json!({ "ticks": time.ticks, "scale": time.scale })
}

/// A setting of a clip as the studio keeps it: a number, or its value with its keys.
fn keyed(setting: &Keyed) -> Value {
    if setting.keys.is_empty() {
        return json!(setting.value);
    }
    let keys: Vec<Value> = setting
        .keys
        .iter()
        .map(|key| json!({ "at": ticks(key.at), "value": key.value }))
        .collect();
    json!({ "value": setting.value, "keys": keys })
}

fn transform_value(transform: &Transform) -> Value {
    json!({
        "x": keyed(&transform.x),
        "y": keyed(&transform.y),
        "scale": keyed(&transform.scale),
        "rotation": keyed(&transform.rotation),
        "opacity": keyed(&transform.opacity),
    })
}

fn crop_value(crop: &Crop) -> Value {
    json!({
        "left": keyed(&crop.left),
        "right": keyed(&crop.right),
        "top": keyed(&crop.top),
        "bottom": keyed(&crop.bottom),
        "softness": keyed(&crop.softness),
    })
}

/// What is under `metadata["clavilux"]` of a thing: its id, `more` of it, and what the
/// project keeps of it where that is known.
fn metadata(id: &str, more: Map<String, Value>, native: Option<&Value>) -> Value {
    let mut own = more;
    own.insert("id".into(), id.into());
    if let Some(native) = native {
        own.insert("native".into(), native.clone());
    }
    json!({ OWN: own })
}

/// Media as the metadata of the timeline keeps it: all that is known of it.
fn media_value(media: &Media) -> Value {
    let mut own = Map::new();
    own.insert("id".into(), media.id.clone().into());
    own.insert("name".into(), media.name.clone().into());
    own.insert("path".into(), media.path.clone().into());
    if let Some(duration) = media.duration {
        own.insert("duration".into(), ticks(duration));
    }
    if let Some(picture) = media.video {
        own.insert(
            "video".into(),
            json!({
                "width": picture.width,
                "height": picture.height,
                "rate": { "num": picture.rate.num, "den": picture.rate.den },
                "still": picture.still,
            }),
        );
    }
    if let Some(sound) = media.audio {
        own.insert(
            "audio".into(),
            json!({ "rate": sound.rate, "channels": sound.channels }),
        );
    }
    if let Some(start) = media.start {
        own.insert("start".into(), start.into());
        if media.drop_frame {
            own.insert("drop_frame".into(), true.into());
        }
    }
    if let Some(reel) = &media.reel {
        own.insert("reel".into(), reel.clone().into());
    }
    if media.offline {
        own.insert("offline".into(), true.into());
    }
    if let Some(native) = &media.native {
        own.insert("native".into(), native.clone());
    }
    Value::Object(own)
}

/// A marker as a `Marker.2`, from frame `start` for `length` frames of `rate`. What the
/// studio keeps of it, and OTIO has no field for, is in its metadata: its note, and its place
/// in frames of the timeline.
fn marker_value(marker: &Marker, start: f64, length: f64, rate: Rate) -> Value {
    let mut own = Map::new();
    own.insert("at".into(), marker.at.into());
    own.insert("length".into(), marker.length.into());
    own.insert("color".into(), marker.color.clone().into());
    own.insert("note".into(), marker.note.clone().into());
    json!({
        "OTIO_SCHEMA": "Marker.2",
        "metadata": { OWN: own },
        "name": marker.name,
        "comment": marker.note,
        "color": marker_color(&marker.color),
        "marked_range": range(start, length, rate),
    })
}

/// A track of subtitles as the metadata of the timeline keeps it.
fn subtitle_track(track: &Track) -> Value {
    let cues: Vec<Value> = track
        .placed()
        .filter_map(|(start, item)| match item {
            Item::Clip(clip) => Some((start, clip)),
            _ => None,
        })
        .map(|(start, clip)| {
            let text = match &clip.content {
                Content::Subtitle { text } => text.as_str(),
                _ => clip.name.as_str(),
            };
            let mut cue = Map::new();
            cue.insert("id".into(), clip.id.clone().into());
            cue.insert("start".into(), start.into());
            cue.insert("length".into(), clip.length.into());
            cue.insert("text".into(), text.into());
            cue.insert("name".into(), clip.name.clone().into());
            if let Some(native) = &clip.native {
                cue.insert("native".into(), native.clone());
            }
            Value::Object(cue)
        })
        .collect();
    let mut own = Map::new();
    own.insert("id".into(), track.id.clone().into());
    own.insert("name".into(), track.name.clone().into());
    own.insert("language".into(), track.language.clone().into());
    own.insert("enabled".into(), track.enabled.into());
    own.insert("locked".into(), track.locked.into());
    own.insert("cues".into(), Value::Array(cues));
    if let Some(native) = &track.native {
        own.insert("native".into(), native.clone());
    }
    Value::Object(own)
}

/// A track of picture or of sound as a `Track.1`.
fn track_value(timeline: &Timeline, track: &Track, notes: &mut Vec<Note>) -> Value {
    let children: Vec<Value> = track
        .items
        .iter()
        .map(|item| match item {
            Item::Clip(clip) => clip_value(timeline, track, clip, notes),
            Item::Gap(gap) => json!({
                "OTIO_SCHEMA": "Gap.1",
                "metadata": {},
                "name": "",
                "source_range": range(0.0, frames(gap.length), timeline.rate),
                "effects": [],
                "color": null,
                "markers": [],
                "enabled": true,
            }),
            Item::Transition(transition) => transition_value(timeline, track, transition, notes),
        })
        .collect();
    let mut more = Map::new();
    more.insert("locked".into(), track.locked.into());
    json!({
        "OTIO_SCHEMA": "Track.1",
        "metadata": metadata(&track.id, more, track.native.as_ref()),
        "name": track.name,
        "source_range": null,
        "effects": [],
        "color": null,
        "markers": [],
        "enabled": track.enabled,
        "children": children,
        "kind": if track.kind == TrackKind::Video { "Video" } else { "Audio" },
    })
}

/// The name of a kind of transition under `metadata["clavilux"]`.
fn transition_name(kind: TransitionKind) -> &'static str {
    match kind {
        TransitionKind::Dissolve => "dissolve",
        TransitionKind::Crossfade => "crossfade",
        TransitionKind::DipToBlack => "dip_to_black",
        TransitionKind::DipToWhite => "dip_to_white",
    }
}

/// A transition as a `Transition.1`.
fn transition_value(
    timeline: &Timeline,
    track: &Track,
    transition: &Transition,
    notes: &mut Vec<Note>,
) -> Value {
    let (name, standard) = match transition.kind {
        TransitionKind::Dissolve => ("Cross Dissolve", true),
        TransitionKind::Crossfade => ("Cross Fade", true),
        TransitionKind::DipToBlack => ("Dip to Black", false),
        TransitionKind::DipToWhite => ("Dip to White", false),
    };
    if !standard {
        notes.push(Note {
            kind: NoteKind::Transition,
            place: Place::Item {
                track: track.id.clone(),
                item: transition.id.clone(),
            },
            reason: format!(
                "OTIO has no dip: the transition is written as a custom one named {name}, \
                 which another editor may show as a dissolve or leave out"
            ),
        });
    }
    let mut more = Map::new();
    more.insert("kind".into(), transition_name(transition.kind).into());
    if transition.native.is_some() {
        more.insert(
            "standard".into(),
            json!({
                "name": name, "in_offset": time(frames(transition.before), timeline.rate),
                "out_offset": time(frames(transition.after), timeline.rate),
                "transition_type": if standard { "SMPTE_Dissolve" } else { "Custom" },
            }),
        );
    }
    json!({
        "OTIO_SCHEMA": "Transition.1",
        "metadata": metadata(&transition.id, more, transition.native.as_ref()),
        "name": name,
        "in_offset": time(frames(transition.before), timeline.rate),
        "out_offset": time(frames(transition.after), timeline.rate),
        "enabled": true,
        "transition_type": if standard { "SMPTE_Dissolve" } else { "Custom" },
    })
}

/// A clip as a `Clip.2`.
#[allow(
    clippy::too_many_lines,
    reason = "the fields of a clip, one after another"
)]
fn clip_value(timeline: &Timeline, track: &Track, clip: &Clip, notes: &mut Vec<Note>) -> Value {
    let mut note = |kind: NoteKind, reason: &str| {
        notes.push(Note {
            kind,
            place: Place::Item {
                track: track.id.clone(),
                item: clip.id.clone(),
            },
            reason: reason.into(),
        });
    };
    let mut more = Map::new();
    if let Some(link) = &clip.link {
        more.insert("link".into(), link.clone().into());
    }
    if clip.own_name.is_some() {
        more.insert("own_name".into(), true.into());
    }
    if let Some(transform) = &clip.transform {
        note(
            NoteKind::Transform,
            "transform is stored as Clavilux metadata only and other editors may ignore it",
        );
        more.insert("transform".into(), transform_value(transform));
    }
    if let Some(crop) = &clip.crop {
        note(
            NoteKind::Crop,
            "crop is stored as Clavilux metadata only and other editors may ignore it",
        );
        more.insert("crop".into(), crop_value(crop));
    }
    if let Some(composite) = &clip.composite {
        note(
            NoteKind::Composite,
            "composite is stored as Clavilux metadata only and other editors may ignore it",
        );
        more.insert("composite".into(), composite.clone().into());
    }
    if let Some(level) = &clip.level {
        note(
            NoteKind::ClipSound,
            "level is stored as Clavilux metadata only and other editors may ignore it",
        );
        more.insert("level".into(), keyed(level));
    }
    if let Some(pan) = &clip.pan {
        note(
            NoteKind::ClipSound,
            "pan is stored as Clavilux metadata only and other editors may ignore it",
        );
        more.insert("pan".into(), keyed(pan));
    }
    let missing = |name: &str, media: Option<&str>| {
        let own: Map<String, Value> = media
            .map(|id| ("id".to_owned(), Value::from(id)))
            .into_iter()
            .collect();
        let metadata = if own.is_empty() {
            json!({})
        } else {
            json!({ OWN: own })
        };
        json!({
            "OTIO_SCHEMA": "MissingReference.1",
            "metadata": metadata,
            "name": name,
            "available_range": null,
            "available_image_bounds": null,
        })
    };
    // What it shows, and the frames of its source that it begins at and lasts, with their rate.
    let length = frames(clip.length);
    let (reference, start, duration, rate) = match &clip.content {
        Content::Media { media, range } => {
            more.insert(
                "range".into(),
                json!({ "start": ticks(range.start), "duration": ticks(range.duration) }),
            );
            let found = timeline.media.iter().find(|m| m.id == *media);
            let picture = found.and_then(|m| m.video).filter(|picture| !picture.still);
            let first = found.and_then(|m| m.start).unwrap_or(0);
            let (start, rate) = match picture {
                Some(picture) => (
                    frames(first.saturating_add(range.first_frame(picture.rate))),
                    picture.rate,
                ),
                None => (
                    frames(first) + range.start_in_frames(timeline.rate),
                    timeline.rate,
                ),
            };
            let reference = match found {
                Some(found) if !found.offline => external(found, rate),
                Some(found) => missing(&found.name, Some(found.id.as_str())),
                None => missing(&clip.name, Some(media.as_str())),
            };
            let duration = length * per_second(rate) / per_second(timeline.rate);
            (reference, start, duration, rate)
        }
        Content::Title { text } => {
            more.insert("title".into(), text.clone().into());
            note(
                NoteKind::Generator,
                "OTIO has no title: it is written as a clip without media, and its text is \
                 kept for the studio alone",
            );
            (missing(&clip.name, None), 0.0, length, timeline.rate)
        }
        Content::Color { rgba } => {
            let [r, g, b, a] = *rgba;
            more.insert(
                "color".into(),
                format!("#{r:02x}{g:02x}{b:02x}{a:02x}").into(),
            );
            note(
                NoteKind::Generator,
                "the colour is written as a clip without media, and kept for the studio alone",
            );
            (missing(&clip.name, None), 0.0, length, timeline.rate)
        }
        Content::Subtitle { text } => {
            more.insert("subtitle".into(), text.clone().into());
            (missing(&clip.name, None), 0.0, length, timeline.rate)
        }
        Content::Multicam { .. } => {
            note(
                NoteKind::Nested,
                "OTIO has no multicam clip: it is written as a clip without media",
            );
            (missing(&clip.name, None), 0.0, length, timeline.rate)
        }
    };
    let warp = |scalar: f64| {
        json!({
            "OTIO_SCHEMA": "LinearTimeWarp.1",
            "metadata": {},
            "name": "",
            "effect_name": "LinearTimeWarp",
            "enabled": true,
            "time_scalar": scalar,
        })
    };
    let effects = match &clip.timing {
        Timing::Constant(speed) if clip.timing.is_as_source() || speed.is_freeze() => vec![],
        Timing::Constant(speed) => {
            more.insert(
                "speed".into(),
                json!({ "num": speed.num, "den": speed.den }),
            );
            vec![warp(frames(speed.num) / f64::from(speed.den.max(1)))]
        }
        Timing::Freeze => vec![json!({
            "OTIO_SCHEMA": "FreezeFrame.1",
            "metadata": {},
            "name": "",
            "effect_name": "FreezeFrame",
            "enabled": true,
            "time_scalar": 0.0,
        })],
        Timing::Variable(points) => {
            more.insert(
                "speed_points".into(),
                serde_json::to_value(points).unwrap_or_default(),
            );
            note(
                NoteKind::SpeedPoints,
                "OTIO has no speed that changes on the way: the clip is written at the one \
                 speed that shows the same range of its media, and its speed points are kept \
                 for the studio alone",
            );
            // The seconds of its media that it shows in each second of the timeline.
            let mean = match &clip.content {
                Content::Media { range, .. } if clip.length > 0 => {
                    in_frames(range.duration, timeline.rate) / length
                }
                _ => 1.0,
            };
            if mean > 0.0 && (mean - 1.0).abs() > f64::EPSILON {
                vec![warp(mean)]
            } else {
                vec![]
            }
        }
    };
    // A marker of a clip is at a place of its source, as OTIO has it: so far from where the
    // clip begins as it is from the first frame of the clip, in the frames of the range.
    let scale = per_second(rate) / per_second(timeline.rate);
    let markers: Vec<Value> = clip
        .markers
        .iter()
        .map(|marker| {
            let at = start + frames(marker.at) * scale;
            marker_value(marker, at, frames(marker.length) * scale, rate)
        })
        .collect();
    if clip.native.is_some() {
        // Preserve exactly what OTIO can describe, to detect subsequent edits by another editor.
        more.insert("standard".into(), json!({
            "name": clip.name, "enabled": clip.enabled, "source_range": range(start, duration, rate),
            "effects": effects, "markers": markers, "target_url": reference.get("target_url"),
        }));
    }
    let mut references = Map::new();
    references.insert(DEFAULT_MEDIA.into(), reference);
    json!({
        "OTIO_SCHEMA": "Clip.2",
        "metadata": metadata(&clip.id, more, clip.native.as_ref()),
        "name": clip.name,
        "source_range": range(start, duration, rate),
        "effects": effects,
        "color": null,
        "markers": markers,
        "enabled": clip.enabled,
        "media_references": references,
        "active_media_reference_key": DEFAULT_MEDIA,
    })
}

/// The file of `media` as an `ExternalReference.1`, its range counted in frames of `rate`: of
/// its picture, or of the timeline where it has none.
fn external(media: &Media, rate: Rate) -> Value {
    let mut own = Map::new();
    own.insert("id".into(), media.id.clone().into());
    let available = media.duration.map_or(Value::Null, |duration| {
        range(
            frames(media.start.unwrap_or(0)),
            in_frames(duration, rate),
            rate,
        )
    });
    json!({
        "OTIO_SCHEMA": "ExternalReference.1",
        "metadata": { OWN: own },
        "name": media.name,
        "available_range": available,
        "available_image_bounds": null,
        "target_url": file_url(&media.path),
    })
}

/// The path of a file as a `file:` URL (RFC 8089): `C:/media/a b.mov` as
/// `file:///C:/media/a%20b.mov`, `/media/a.mov` as `file:///media/a.mov`, and a path of a
/// share, `//server/share/a.mov`, as `file://server/share/a.mov`. A path that does not begin
/// at a root is written as it is, with the same characters escaped. Every byte of UTF-8 but
/// the letters and digits of ASCII and `-._~/:` is written as `%` and two digits.
#[must_use]
pub fn file_url(path: &str) -> String {
    let path = path.replace('\\', "/");
    let drive = {
        let bytes = path.as_bytes();
        bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
    };
    let prefix = if path.starts_with("//") {
        "file:"
    } else if path.starts_with('/') {
        "file://"
    } else if drive {
        "file:///"
    } else {
        ""
    };
    let mut url = String::from(prefix);
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/:".contains(&byte) {
            url.push(char::from(byte));
        } else {
            // Writing to a `String` never fails.
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}

/// The path that a `file:` URL names, as [`file_url`] wrote it, each `%` and two digits read
/// as its byte; what is no `file:` URL is taken for a path, with the same escapes read and
/// its backslashes made slashes, as the project writes a path.
#[must_use]
pub fn path_of_url(url: &str) -> String {
    // `file:///C:/a` and `file:///a` have no host; `file://server/share` has one.
    let local = |local: &str| {
        let bytes = local.as_bytes();
        let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
        if drive {
            local.to_owned()
        } else {
            format!("/{local}")
        }
    };
    let path = match url.strip_prefix("file:") {
        None => url.replace('\\', "/"),
        Some(rest) => {
            if let Some(path) = rest.strip_prefix("///") {
                local(path)
            } else if let Some(path) = rest.strip_prefix("//localhost/") {
                local(path)
            } else {
                rest.to_owned()
            }
        }
    };
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let [first, tail @ ..] = rest {
        let escaped = match (*first, tail) {
            (b'%', [high, low, ..]) => std::str::from_utf8(&[*high, *low])
                .ok()
                .and_then(|digits| u8::from_str_radix(digits, 16).ok()),
            _ => None,
        };
        if let Some(byte) = escaped {
            bytes.push(byte);
            rest = &tail[2..];
        } else {
            bytes.push(*first);
            rest = tail;
        }
    }
    let decoded = String::from_utf8_lossy(&bytes);
    let bytes = decoded.as_bytes();
    if bytes.len() >= 4
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphabetic()
        && &bytes[2..4] == b":/"
    {
        decoded[1..].to_owned()
    } else {
        decoded.into_owned()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeSet;

    use clavilux_model::retime::SignedSpeed;
    use clavilux_model::{Media as ModelMedia, Time, Timeline as ModelTimeline};

    use super::*;
    use crate::from_model;
    use crate::ir::{Gap, KeyPoint, Picture, Sound, SourceRange};

    const fn ticks(ticks: i64) -> Time {
        Time {
            ticks,
            scale: 24000,
        }
    }

    fn item(id: &str, length: i64, content: Content) -> Clip {
        let name = match &content {
            Content::Title { text } | Content::Subtitle { text } => text.clone(),
            _ => "a b.mov".to_owned(),
        };
        Clip::new(id, name, length, content)
    }

    /// `length` frames of the media of the demo from its frame `from`, which show `shown` of
    /// its frames.
    fn of_media(id: &str, from: i64, shown: i64, length: i64) -> Clip {
        let range = SourceRange {
            start: ticks(from * 1000),
            duration: ticks(shown * 1000),
        };
        let content = Content::Media {
            media: "m1".into(),
            range,
        };
        item(id, length, content)
    }

    fn track(id: &str, kind: TrackKind, name: &str, items: Vec<Item>) -> Track {
        Track {
            id: id.into(),
            kind,
            name: name.into(),
            enabled: true,
            locked: false,
            language: String::new(),
            items,
            native: None,
        }
    }

    /// A timeline made by hand, with nothing of a project behind it: a minute of media at 24
    /// frames a second, cut on a track of picture after a second of nothing, into a clip, a
    /// dissolve, a clip at twice its speed and a title that is not seen; its sound on a track
    /// of sound; and a subtitle.
    pub(crate) fn demo() -> Timeline {
        let clip = |clip: Clip| Item::Clip(Box::new(clip));
        let mut first = of_media("a", 48, 48, 48);
        first.link = Some("l1".into());
        let mut fast = of_media("b", 240, 48, 24);
        fast.timing = Timing::Constant(SignedSpeed { num: 2, den: 1 });
        let mut title = item(
            "t",
            24,
            Content::Title {
                text: "Hello".into(),
            },
        );
        title.enabled = false;
        let mut sound = of_media("c", 48, 96, 96);
        sound.link = Some("l1".into());
        let dissolve = Transition {
            id: "x1".into(),
            kind: TransitionKind::Dissolve,
            before: 6,
            after: 6,
            native: None,
        };
        let picture = vec![
            Item::Gap(Gap { length: 24 }),
            clip(first),
            Item::Transition(dissolve),
            clip(fast),
            clip(title),
        ];
        let said = item("q1", 20, Content::Subtitle { text: "Hi".into() });
        let mut subtitles = track(
            "S1",
            TrackKind::Subtitle,
            "Subtitles",
            vec![Item::Gap(Gap { length: 30 }), clip(said)],
        );
        subtitles.language = "en".into();
        Timeline {
            id: "t1".into(),
            name: "Demo".into(),
            rate: Rate { num: 24, den: 1 },
            width: 1920,
            height: 1080,
            sample_rate: 48000,
            start: 86400,
            drop_frame: false,
            tracks: vec![
                track("V1", TrackKind::Video, "Video 1", picture),
                track("A1", TrackKind::Audio, "Audio 1", vec![clip(sound)]),
                subtitles,
            ],
            media: vec![Media {
                duration: Some(ticks(1_440_000)),
                video: Some(Picture {
                    width: 1920,
                    height: 1080,
                    rate: Rate { num: 24, den: 1 },
                    still: false,
                }),
                audio: Some(Sound {
                    rate: 48000,
                    channels: 2,
                }),
                ..Media::named("m1", "a b.mov", "C:/media/a b.mov")
            }],
            markers: vec![],
            notes: vec![],
            native: None,
            multicams: vec![],
        }
    }

    /// The file of [`demo`], written by hand.
    const DEMO: &str = r#"{
  "OTIO_SCHEMA": "Timeline.1",
  "metadata": {
    "clavilux": {
      "format": 1,
      "id": "t1",
      "rate": { "num": 24, "den": 1 },
      "width": 1920,
      "height": 1080,
      "sample_rate": 48000,
      "drop_frame": false,
      "tracks": ["V1", "A1", "S1"],
      "media": [
        {
          "id": "m1",
          "name": "a b.mov",
          "path": "C:/media/a b.mov",
          "duration": { "ticks": 1440000, "scale": 24000 },
          "video": { "width": 1920, "height": 1080, "rate": { "num": 24, "den": 1 }, "still": false },
          "audio": { "rate": 48000, "channels": 2 }
        }
      ],
      "subtitles": [
        {
          "id": "S1",
          "name": "Subtitles",
          "language": "en",
          "enabled": true,
          "locked": false,
          "cues": [{ "id": "q1", "start": 30, "length": 20, "text": "Hi", "name": "Hi" }]
        }
      ]
    }
  },
  "name": "Demo",
  "global_start_time": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 86400.0 },
  "tracks": {
    "OTIO_SCHEMA": "Stack.1",
    "metadata": {},
    "name": "tracks",
    "source_range": null,
    "effects": [],
    "color": null,
    "markers": [],
    "enabled": true,
    "children": [
      {
        "OTIO_SCHEMA": "Track.1",
        "metadata": { "clavilux": { "id": "V1", "locked": false } },
        "name": "Video 1",
        "source_range": null,
        "effects": [],
        "color": null,
        "markers": [],
        "enabled": true,
        "children": [
          {
            "OTIO_SCHEMA": "Gap.1",
            "metadata": {},
            "name": "",
            "source_range": {
              "OTIO_SCHEMA": "TimeRange.1",
              "duration": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 24.0 },
              "start_time": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 0.0 }
            },
            "effects": [],
            "color": null,
            "markers": [],
            "enabled": true
          },
          {
            "OTIO_SCHEMA": "Clip.2",
            "metadata": {
              "clavilux": {
                "id": "a",
                "link": "l1",
                "range": {
                  "start": { "ticks": 48000, "scale": 24000 },
                  "duration": { "ticks": 48000, "scale": 24000 }
                }
              }
            },
            "name": "a b.mov",
            "source_range": {
              "OTIO_SCHEMA": "TimeRange.1",
              "duration": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 48.0 },
              "start_time": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 48.0 }
            },
            "effects": [],
            "color": null,
            "markers": [],
            "enabled": true,
            "media_references": {
              "DEFAULT_MEDIA": {
                "OTIO_SCHEMA": "ExternalReference.1",
                "metadata": { "clavilux": { "id": "m1" } },
                "name": "a b.mov",
                "available_range": {
                  "OTIO_SCHEMA": "TimeRange.1",
                  "duration": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 1440.0 },
                  "start_time": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 0.0 }
                },
                "available_image_bounds": null,
                "target_url": "file:///C:/media/a%20b.mov"
              }
            },
            "active_media_reference_key": "DEFAULT_MEDIA"
          },
          {
            "OTIO_SCHEMA": "Transition.1",
            "metadata": { "clavilux": { "id": "x1", "kind": "dissolve" } },
            "name": "Cross Dissolve",
            "in_offset": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 6.0 },
            "out_offset": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 6.0 },
            "enabled": true,
            "transition_type": "SMPTE_Dissolve"
          },
          {
            "OTIO_SCHEMA": "Clip.2",
            "metadata": {
              "clavilux": {
                "id": "b",
                "range": {
                  "start": { "ticks": 240000, "scale": 24000 },
                  "duration": { "ticks": 48000, "scale": 24000 }
                },
                "speed": { "num": 2, "den": 1 }
              }
            },
            "name": "a b.mov",
            "source_range": {
              "OTIO_SCHEMA": "TimeRange.1",
              "duration": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 24.0 },
              "start_time": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 240.0 }
            },
            "effects": [
              {
                "OTIO_SCHEMA": "LinearTimeWarp.1",
                "metadata": {},
                "name": "",
                "effect_name": "LinearTimeWarp",
                "enabled": true,
                "time_scalar": 2.0
              }
            ],
            "color": null,
            "markers": [],
            "enabled": true,
            "media_references": {
              "DEFAULT_MEDIA": {
                "OTIO_SCHEMA": "ExternalReference.1",
                "metadata": { "clavilux": { "id": "m1" } },
                "name": "a b.mov",
                "available_range": {
                  "OTIO_SCHEMA": "TimeRange.1",
                  "duration": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 1440.0 },
                  "start_time": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 0.0 }
                },
                "available_image_bounds": null,
                "target_url": "file:///C:/media/a%20b.mov"
              }
            },
            "active_media_reference_key": "DEFAULT_MEDIA"
          },
          {
            "OTIO_SCHEMA": "Clip.2",
            "metadata": { "clavilux": { "id": "t", "title": "Hello" } },
            "name": "Hello",
            "source_range": {
              "OTIO_SCHEMA": "TimeRange.1",
              "duration": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 24.0 },
              "start_time": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 0.0 }
            },
            "effects": [],
            "color": null,
            "markers": [],
            "enabled": false,
            "media_references": {
              "DEFAULT_MEDIA": {
                "OTIO_SCHEMA": "MissingReference.1",
                "metadata": {},
                "name": "Hello",
                "available_range": null,
                "available_image_bounds": null
              }
            },
            "active_media_reference_key": "DEFAULT_MEDIA"
          }
        ],
        "kind": "Video"
      },
      {
        "OTIO_SCHEMA": "Track.1",
        "metadata": { "clavilux": { "id": "A1", "locked": false } },
        "name": "Audio 1",
        "source_range": null,
        "effects": [],
        "color": null,
        "markers": [],
        "enabled": true,
        "children": [
          {
            "OTIO_SCHEMA": "Clip.2",
            "metadata": {
              "clavilux": {
                "id": "c",
                "link": "l1",
                "range": {
                  "start": { "ticks": 48000, "scale": 24000 },
                  "duration": { "ticks": 96000, "scale": 24000 }
                }
              }
            },
            "name": "a b.mov",
            "source_range": {
              "OTIO_SCHEMA": "TimeRange.1",
              "duration": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 96.0 },
              "start_time": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 48.0 }
            },
            "effects": [],
            "color": null,
            "markers": [],
            "enabled": true,
            "media_references": {
              "DEFAULT_MEDIA": {
                "OTIO_SCHEMA": "ExternalReference.1",
                "metadata": { "clavilux": { "id": "m1" } },
                "name": "a b.mov",
                "available_range": {
                  "OTIO_SCHEMA": "TimeRange.1",
                  "duration": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 1440.0 },
                  "start_time": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 0.0 }
                },
                "available_image_bounds": null,
                "target_url": "file:///C:/media/a%20b.mov"
              }
            },
            "active_media_reference_key": "DEFAULT_MEDIA"
          }
        ],
        "kind": "Audio"
      }
    ]
  }
}"#;

    fn read(exported: &Exported) -> Value {
        serde_json::from_str(&exported.text).unwrap()
    }

    #[test]
    fn a_timeline_is_written_as_the_file_that_was_written_by_hand() {
        let exported = export(&demo());
        let golden: Value = serde_json::from_str(DEMO).unwrap();
        assert_eq!(read(&exported), golden);
        assert!(exported.text.ends_with("}\n"));
        // What other programs do not get: the title, the subtitles, and where a source that
        // has a timecode of its own begins.
        let noted: Vec<_> = exported
            .notes
            .iter()
            .map(|note| (note.kind, note.place.clone()))
            .collect();
        let on_picture = |item: &str| Place::Item {
            track: "V1".into(),
            item: item.into(),
        };
        assert_eq!(
            noted,
            [
                (NoteKind::Generator, on_picture("t")),
                (NoteKind::Subtitle, Place::Track("S1".into())),
                (NoteKind::SourceTimecode, Place::Timeline),
            ]
        );
    }

    /// Every object of a file that says what it is, under any key.
    fn schemas(value: &Value, found: &mut BTreeSet<String>) {
        match value {
            Value::Object(fields) => {
                if let Some(Value::String(schema)) = fields.get("OTIO_SCHEMA") {
                    found.insert(schema.clone());
                }
                for (key, inner) in fields {
                    // What is kept for the studio is not OTIO's.
                    if key != "metadata" {
                        schemas(inner, found);
                    }
                }
            }
            Value::Array(items) => {
                for inner in items {
                    schemas(inner, found);
                }
            }
            _ => {}
        }
    }

    /// The timeline of the project that has every kind of thing of a cut, as it is exchanged.
    fn cut() -> (clavilux_model::Project, Timeline) {
        let mut project = from_model::tests::cut();
        project.timelines[0].start_timecode = clavilux_model::Timecode {
            frame: 90000,
            drop_frame: false,
        };
        let timeline = from_model::timeline(&project, "t1").unwrap();
        (project, timeline)
    }

    #[test]
    fn every_object_is_of_a_schema_that_otio_writes() {
        let (_, timeline) = cut();
        let document = read(&export(&timeline));
        let mut found = BTreeSet::new();
        schemas(&document, &mut found);
        let found: Vec<&str> = found.iter().map(String::as_str).collect();
        assert_eq!(
            found,
            [
                "Clip.2",
                "ExternalReference.1",
                "FreezeFrame.1",
                "Gap.1",
                "LinearTimeWarp.1",
                "MissingReference.1",
                "RationalTime.1",
                "Stack.1",
                "TimeRange.1",
                "Timeline.1",
                "Track.1",
                "Transition.1",
            ]
        );
        assert_eq!(document["OTIO_SCHEMA"], "Timeline.1");
        assert_eq!(document["name"], "Timeline 1");
        assert_eq!(document["global_start_time"]["value"], 90000.0);
        assert_eq!(document["global_start_time"]["rate"], 25.0);
        // The tracks of picture and of sound are the children of the stack, in that order.
        let tracks = document["tracks"]["children"].as_array().unwrap();
        let kinds: Vec<_> = tracks.iter().map(|track| &track["kind"]).collect();
        assert_eq!(kinds, ["Video", "Audio"]);
    }

    /// The child of a track of the file that the studio knows by `id`.
    fn child<'a>(document: &'a Value, id: &str) -> &'a Value {
        document["tracks"]["children"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|track| track["children"].as_array().unwrap())
            .find(|child| child["metadata"]["clavilux"]["id"] == id)
            .unwrap()
    }

    /// The start and the duration of the range of a clip of the file, and their rate.
    fn range_of(clip: &Value) -> (f64, f64, f64) {
        let range = &clip["source_range"];
        assert_eq!(range["start_time"]["rate"], range["duration"]["rate"]);
        (
            range["start_time"]["value"].as_f64().unwrap(),
            range["duration"]["value"].as_f64().unwrap(),
            range["duration"]["rate"].as_f64().unwrap(),
        )
    }

    #[test]
    fn a_clip_lasts_what_it_lasts_on_the_timeline_and_its_speed_is_an_effect() {
        let (_, timeline) = cut();
        let exported = export(&timeline);
        let document = read(&exported);
        // As its media is: no effect.
        let plain = child(&document, "c1");
        assert_eq!(range_of(plain), (0.0, 40.0, 25.0));
        assert_eq!(plain["effects"], json!([]));
        let reference = &plain["media_references"]["DEFAULT_MEDIA"];
        assert_eq!(reference["OTIO_SCHEMA"], "ExternalReference.1");
        assert_eq!(reference["target_url"], "file:///C:/media/talk.mp4");
        assert_eq!(reference["available_range"]["duration"]["value"], 250.0);
        // Twice as fast: from its frame 50, for the 25 frames that it lasts.
        let fast = child(&document, "c2");
        assert_eq!(range_of(fast), (50.0, 25.0, 25.0));
        assert_eq!(fast["effects"][0]["OTIO_SCHEMA"], "LinearTimeWarp.1");
        assert_eq!(fast["effects"][0]["time_scalar"], 2.0);
        // Backward: from the earliest frame that it shows.
        let backward = child(&document, "c4");
        assert_eq!(range_of(backward), (100.0, 50.0, 25.0));
        assert_eq!(backward["effects"][0]["time_scalar"], -1.0);
        // Held on one picture.
        let freeze = child(&document, "c5");
        assert_eq!(range_of(freeze), (150.0, 30.0, 25.0));
        assert_eq!(freeze["effects"][0]["OTIO_SCHEMA"], "FreezeFrame.1");
        assert_eq!(freeze["effects"][0]["time_scalar"], 0.0);
        // Speed points: 80 frames of its media in 40, and the points kept for the studio.
        let ramp = child(&document, "c6");
        assert_eq!(range_of(ramp), (0.0, 40.0, 25.0));
        assert_eq!(ramp["effects"][0]["OTIO_SCHEMA"], "LinearTimeWarp.1");
        assert_eq!(ramp["effects"][0]["time_scalar"], 2.0);
        assert_eq!(
            ramp["metadata"]["clavilux"]["speed_points"],
            json!([
                { "frame": 0, "speed": { "num": 1, "den": 1 } },
                { "frame": 20, "speed": { "num": 3, "den": 1 } },
            ])
        );
        // The transitions, by their frames before the cut and after it.
        let dissolve = child(&document, "x1");
        assert_eq!(dissolve["in_offset"]["value"], 5.0);
        assert_eq!(dissolve["out_offset"]["value"], 5.0);
        assert_eq!(dissolve["transition_type"], "SMPTE_Dissolve");
        let crossfade = child(&document, "x2");
        assert_eq!(crossfade["in_offset"]["value"], 0.0);
        assert_eq!(crossfade["out_offset"]["value"], 10.0);
        assert_eq!(crossfade["name"], "Cross Fade");
        let noted: Vec<_> = exported.notes.iter().map(|note| note.kind.name()).collect();
        assert_eq!(
            noted,
            ["generator", "speed_points", "subtitle", "source_timecode"]
        );
    }

    #[test]
    fn a_file_of_the_studio_is_read_back_as_the_timeline_that_it_was_written_from() {
        let (project, timeline) = cut();
        let document = read(&export(&timeline));
        let own = &document["metadata"]["clavilux"];
        assert_eq!(own["format"], METADATA_FORMAT);
        // The timeline, put together again of what each thing of the file keeps.
        let mut written = own["native"]["timeline"].clone();
        let mut tracks = vec![];
        for id in own["tracks"].as_array().unwrap() {
            let of_stack = document["tracks"]["children"]
                .as_array()
                .unwrap()
                .iter()
                .find(|track| track["metadata"]["clavilux"]["id"] == *id);
            let track = if let Some(of_stack) = of_stack {
                let mut track = of_stack["metadata"]["clavilux"]["native"].clone();
                let (mut clips, mut transitions) = (vec![], vec![]);
                for child in of_stack["children"].as_array().unwrap() {
                    let native = child["metadata"]["clavilux"]["native"].clone();
                    match child["OTIO_SCHEMA"].as_str().unwrap() {
                        "Clip.2" => clips.push(native),
                        "Transition.1" => transitions.push(native),
                        _ => {}
                    }
                }
                track["clips"] = clips.into();
                track["transitions"] = transitions.into();
                track
            } else {
                let kept = own["subtitles"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|track| track["id"] == *id)
                    .unwrap();
                let mut track = kept["native"].clone();
                let cues: Vec<Value> = kept["cues"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|cue| cue["native"].clone())
                    .collect();
                track["cues"] = cues.into();
                track
            };
            tracks.push(track);
        }
        written["tracks"] = tracks.into();
        let read: ModelTimeline = serde_json::from_value(written).unwrap();
        assert_eq!(read, *project.timelines[0]);
        let media: Vec<clavilux_model::Shared<ModelMedia>> = own["media"]
            .as_array()
            .unwrap()
            .iter()
            .map(|media| serde_json::from_value(media["native"].clone()).unwrap())
            .collect();
        assert_eq!(media, project.media);
        assert_eq!(own["native"]["schema"], clavilux_model::SCHEMA);
    }

    #[test]
    fn media_of_another_rate_is_counted_in_its_own_frames() {
        let mut timeline = demo();
        timeline.rate = Rate { num: 30, den: 1 };
        // 60 frames of the timeline are two seconds: 48 frames of the media.
        let clip = of_media("a", 48, 48, 60);
        timeline.tracks = vec![track(
            "V1",
            TrackKind::Video,
            "V1",
            vec![Item::Clip(Box::new(clip))],
        )];
        let document = read(&export(&timeline));
        assert_eq!(range_of(child(&document, "a")), (48.0, 48.0, 24.0));
        assert_eq!(document["global_start_time"]["rate"], 30.0);
    }

    #[test]
    fn sound_without_a_picture_is_counted_in_the_frames_of_the_timeline() {
        let mut timeline = demo();
        timeline.media[0].video = None;
        timeline.rate = Rate {
            num: 30000,
            den: 1001,
        };
        // Half a second into the media, for 30 frames.
        let clip = of_media("c", 12, 24, 30);
        timeline.tracks = vec![track(
            "A1",
            TrackKind::Audio,
            "A1",
            vec![Item::Clip(Box::new(clip))],
        )];
        let document = read(&export(&timeline));
        let (start, duration, rate) = range_of(child(&document, "c"));
        assert!((start - 0.5 * 30000.0 / 1001.0).abs() < 1e-9);
        assert!((duration - 30.0).abs() < 1e-12);
        assert!((rate - 30000.0 / 1001.0).abs() < 1e-12);
        let reference = &child(&document, "c")["media_references"]["DEFAULT_MEDIA"];
        let lasts = reference["available_range"]["duration"]["value"].as_f64();
        assert!((lasts.unwrap() - 60.0 * 30000.0 / 1001.0).abs() < 1e-9);
    }

    #[test]
    fn a_dip_is_a_custom_transition_and_is_noted() {
        let mut timeline = demo();
        for item in &mut timeline.tracks[0].items {
            if let Item::Transition(transition) = item {
                transition.kind = TransitionKind::DipToBlack;
            }
        }
        let exported = export(&timeline);
        let document = read(&exported);
        let dip = child(&document, "x1");
        assert_eq!(dip["transition_type"], "Custom");
        assert_eq!(dip["name"], "Dip to Black");
        assert_eq!(dip["metadata"]["clavilux"]["kind"], "dip_to_black");
        let note = &exported.notes[0];
        assert_eq!(note.kind, NoteKind::Transition);
        assert!(note.reason.contains("Dip to Black"));
    }

    #[test]
    fn a_colour_that_the_library_has_not_is_written_as_the_nearest_that_it_has() {
        assert_eq!(marker_color("FUCHSIA"), "MAGENTA");
        assert_eq!(marker_color("Sand"), "ORANGE");
        assert_eq!(marker_color("BLUE"), "BLUE");
        assert_eq!(marker_color(""), "RED");
        // Any other name is written as it is, and the colour itself is kept for the studio.
        assert_eq!(marker_color("TEAL"), "TEAL");
        let mut timeline = demo();
        timeline.markers = vec![Marker {
            at: 3,
            length: 0,
            color: "LAVENDER".into(),
            name: String::new(),
            note: String::new(),
        }];
        let written = &read(&export(&timeline))["tracks"]["markers"][0];
        assert_eq!(written["color"], "PURPLE");
        assert_eq!(written["metadata"]["clavilux"]["color"], "LAVENDER");
    }

    #[test]
    fn markers_are_written_at_their_frames_of_the_timeline_and_of_the_source() {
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
        // The second clip of picture shows its media from frame 240, at twice its speed.
        if let Item::Clip(clip) = &mut timeline.tracks[0].items[3] {
            clip.markers = vec![marker(6, 2, "GREEN", "Smile", "")];
        }
        let document = read(&export(&timeline));
        assert_eq!(
            document["tracks"]["markers"],
            json!([
                {
                    "OTIO_SCHEMA": "Marker.2",
                    "metadata": { "clavilux": {
                        "at": 30, "length": 0, "color": "BLUE", "note": "check the cut",
                    } },
                    "name": "Scene 2",
                    "comment": "check the cut",
                    "color": "BLUE",
                    "marked_range": {
                        "OTIO_SCHEMA": "TimeRange.1",
                        "duration": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 0.0 },
                        "start_time": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 30.0 },
                    },
                },
                {
                    "OTIO_SCHEMA": "Marker.2",
                    "metadata": { "clavilux": { "at": 100, "length": 12, "color": "", "note": "" } },
                    "name": "",
                    "comment": "",
                    "color": "RED",
                    "marked_range": {
                        "OTIO_SCHEMA": "TimeRange.1",
                        "duration": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 12.0 },
                        "start_time": { "OTIO_SCHEMA": "RationalTime.1", "rate": 24.0, "value": 100.0 },
                    },
                },
            ])
        );
        // Of a clip, in the frames of its range: 6 frames past its frame 240.
        let of_clip = &child(&document, "b")["markers"];
        assert_eq!(of_clip[0]["name"], "Smile");
        assert_eq!(of_clip[0]["color"], "GREEN");
        assert_eq!(of_clip[0]["marked_range"]["start_time"]["value"], 246.0);
        assert_eq!(of_clip[0]["marked_range"]["duration"]["value"], 2.0);
        assert_eq!(child(&document, "a")["markers"], json!([]));
    }

    #[test]
    fn what_other_formats_have_no_place_for_is_kept_in_the_metadata_of_a_clip() {
        let mut timeline = demo();
        if let Item::Clip(clip) = &mut timeline.tracks[0].items[1] {
            clip.own_name = Some("Opening".into());
            clip.name = "Opening".into();
            clip.transform = Some(Transform {
                x: Keyed {
                    value: 0.25,
                    keys: vec![
                        KeyPoint {
                            at: ticks(48000),
                            value: 0.25,
                        },
                        KeyPoint {
                            at: ticks(72000),
                            value: 0.5,
                        },
                    ],
                },
                y: Keyed::fixed(0.0),
                scale: Keyed::fixed(1.5),
                rotation: Keyed::fixed(0.0),
                opacity: Keyed::fixed(0.8),
            });
            clip.crop = Some(Crop {
                left: Keyed::fixed(0.1),
                right: Keyed::fixed(0.0),
                top: Keyed::fixed(0.0),
                bottom: Keyed::fixed(0.0),
                softness: Keyed::fixed(0.0),
            });
            clip.composite = Some("screen".into());
        }
        if let Item::Clip(clip) = &mut timeline.tracks[1].items[0] {
            clip.level = Some(Keyed::fixed(-6.0));
            clip.pan = Some(Keyed::fixed(0.5));
        }
        let document = read(&export(&timeline));
        let picture = child(&document, "a");
        assert_eq!(picture["name"], "Opening");
        let own = &picture["metadata"]["clavilux"];
        assert_eq!(own["own_name"], true);
        assert_eq!(
            own["transform"],
            json!({
                "x": { "value": 0.25, "keys": [
                    { "at": { "ticks": 48000, "scale": 24000 }, "value": 0.25 },
                    { "at": { "ticks": 72000, "scale": 24000 }, "value": 0.5 },
                ] },
                "y": 0.0, "scale": 1.5, "rotation": 0.0, "opacity": 0.8,
            })
        );
        assert_eq!(own["crop"]["left"], 0.1);
        assert_eq!(own["composite"], "screen");
        let sound = &child(&document, "c")["metadata"]["clavilux"];
        assert_eq!(
            (&sound["level"], &sound["pan"]),
            (&json!(-6.0), &json!(0.5))
        );
        assert!(sound.get("transform").is_none());
    }

    #[test]
    fn media_whose_file_is_not_there_is_a_missing_reference() {
        let mut timeline = demo();
        timeline.media[0].offline = true;
        timeline.media[0].duration = None;
        timeline.media[0].reel = Some("A001".into());
        let exported = export(&timeline);
        let document = read(&exported);
        let reference = &child(&document, "a")["media_references"]["DEFAULT_MEDIA"];
        assert_eq!(reference["OTIO_SCHEMA"], "MissingReference.1");
        assert_eq!(reference["name"], "a b.mov");
        assert_eq!(reference["metadata"]["clavilux"]["id"], "m1");
        let kept = &document["metadata"]["clavilux"]["media"][0];
        assert_eq!(kept["offline"], true);
        assert_eq!(kept["reel"], "A001");
        assert_eq!(kept["path"], "C:/media/a b.mov");
        assert!(kept.get("duration").is_none());
        // Its timecode is not asked for.
        assert!(!exported
            .notes
            .iter()
            .any(|note| note.kind == NoteKind::SourceTimecode));
        // Media whose length is not known is written without one.
        timeline.media[0].offline = false;
        let document = read(&export(&timeline));
        let reference = &child(&document, "a")["media_references"]["DEFAULT_MEDIA"];
        assert_eq!(reference["OTIO_SCHEMA"], "ExternalReference.1");
        assert_eq!(reference["available_range"], Value::Null);
    }

    #[test]
    fn a_path_is_written_as_a_file_url() {
        let urls = [
            ("C:/media/talk.mp4", "file:///C:/media/talk.mp4"),
            ("C:\\media\\a b.mov", "file:///C:/media/a%20b.mov"),
            ("/Volumes/Media/a#1.mov", "file:///Volumes/Media/a%231.mov"),
            ("//server/share/a.mov", "file://server/share/a.mov"),
            ("\\\\server\\share\\a.mov", "file://server/share/a.mov"),
            (
                "D:/素材/采访.mp4",
                "file:///D:/%E7%B4%A0%E6%9D%90/%E9%87%87%E8%AE%BF.mp4",
            ),
            ("clips/100%.mov", "clips/100%25.mov"),
        ];
        for (path, url) in urls {
            assert_eq!(file_url(path), url, "{path}");
            // And read back, with the slashes of a URL.
            assert_eq!(path_of_url(url), path.replace('\\', "/"), "{url}");
        }
        assert_eq!(path_of_url("file://localhost/media/a.mov"), "/media/a.mov");
        assert_eq!(path_of_url("file:///D%3A/a%2520b.mov"), "D:/a%20b.mov");
        assert_eq!(path_of_url(r"C:\media\100%.mov"), "C:/media/100%.mov");
    }
}
