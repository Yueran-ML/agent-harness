//! A timeline of a project made into what is exchanged ([`crate::ir`]).
//!
//! Everything of the cut is carried: the tracks in their order, each as its clips, the gaps
//! between them and its transitions; what each clip shows of its media, counted as the project
//! counts it ([`clavilux_model::span`]), and how it plays it, at one speed either way, held on
//! one picture, or along speed points; titles and colours; subtitles; and the media that the
//! clips are cut from.
//!
//! So is what more than one format has a place for: where the picture of a clip is put, how
//! it is cut and laid over what is below it, and the level and the pan of its sound, each as
//! its value and the points that it is keyed at, on the places of the source that the project
//! keeps keys on ([`clavilux_model::keyframes`]). A format that cannot write them says so in
//! the notes of its export.
//!
//! So are the markers of the timeline, at their frames, and those of each clip, which the
//! project keeps at places of the source of the clip ([`clavilux_model::marker`]): each is
//! given at the frame of the clip that shows its place, and lasts to the frame that shows
//! where it ends. A marker at a place that its clip does not show is not exchanged; the
//! project keeps it (`native`). A clip that has a name of its own is named by it. The media
//! says the timecode of its first frame and its reel where the project read them of its file.
//!
//! What a project has beyond that is told in the notes of the timeline, a note for each clip,
//! track or timeline that has it: compositions, grades, stabilizers, fades, the equalizer,
//! effects, pitch and channels of clips, the sound of tracks, the automation and the mixer of
//! the Fairlight page, the Retime Process, and how a title is drawn. Each thing carries what
//! the project keeps of it as well (`native`), for a format that has room for it.
//!
//! The number of the first frame of the timeline, and whether its timecode is drop-frame, are
//! those of the timecode that the project starts it at ([`clavilux_model::timecode`]).
//!
//! A clip that is cut from a track of another timeline is laid flat (`flatten`): no format
//! here has a clip of a timeline of the project, so it is written as the clips that it shows
//! of that track, each an ordinary clip of its own media, with its name, its timecode and its
//! reel, and a note says so. FCPXML has multicam clips: asked so ([`Nesting::Multicam`]), a
//! clip cut from the track of an angle of a multicam clip is exchanged as a clip of that
//! multicam clip instead ([`Content::Multicam`]), seen as the angle of its own track and heard
//! as the angle of the clip of sound linked to it, or the other way about for a clip of sound;
//! each multicam clip that is so cut from is carried once beside the timeline, with its angles
//! and the timeline that holds them ([`Timeline::multicams`]).

use clavilux_model::audio::{Equalizer, Strip};
use clavilux_model::keyframes::KeyClock;
use clavilux_model::project::{
    Crop as ModelCrop, Cue, Media as ModelMedia, Transform as ModelTransform,
};
use clavilux_model::retime::SignedSpeed;
use clavilux_model::{
    span, AudioParam, Clip as ModelClip, ClipPitch, Composite, Marker as ModelMarker, Param,
    Project, Rate, Source, Time, Timeline as ModelTimeline, TimelineAudio, Track as ModelTrack,
    TrackKind as ModelTrackKind, Transition as ModelTransition,
    TransitionKind as ModelTransitionKind, SCHEMA,
};
use serde_json::{json, Value};

use crate::ir::{
    Angle, Clip, Content, Crop, Gap, Item, KeyPoint, Keyed, Marker, Media, Multicam, Note,
    NoteKind, Picture, Place, Sound, SourceRange, Timeline, Timing, Track, TrackKind, Transform,
    Transition, TransitionKind,
};
use crate::timecode::{Counting, TimecodeError};

mod flatten;

use flatten::Piece;

/// Why a timeline cannot be made into what is exchanged.
#[derive(Debug, thiserror::Error)]
pub enum FromModelError {
    /// The project has no such timeline.
    #[error("the project has no timeline {0}")]
    NoTimeline(String),
    /// The rate of the timeline has no timecode, or none that is drop-frame.
    #[error(transparent)]
    Timecode(#[from] TimecodeError),
    /// A clip is cut from media that the project does not have, which no operation leaves so.
    #[error("clip {clip} is cut from media {media}, which the project does not have")]
    NoMedia {
        /// The clip.
        clip: String,
        /// The media that it names.
        media: String,
    },
    /// A clip of a track of another timeline was to be written as one clip, which none is: each
    /// is laid flat, as the clips that it shows (`flatten`). Kept so that a clip that slipped
    /// past that is refused, and not written as something that it is not.
    #[error("clip {clip} is cut from a track of another timeline and was not laid flat")]
    Nested {
        /// The clip.
        clip: String,
    },
    /// A thing of the project could not be written as the project writes it.
    #[error("the project cannot be written: {0}")]
    Native(#[from] serde_json::Error),
}

/// How a clip that is cut from a track of another timeline is exchanged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Nesting {
    /// Laid flat, as the clips that it shows there (`flatten`), as every format writes it.
    #[default]
    Flatten,
    /// As a clip of the multicam clip that it is cut from ([`Content::Multicam`]), as FCPXML
    /// writes one. A clip of a timeline that is no multicam clip, or of a track that is the
    /// track of no angle, is laid flat all the same.
    Multicam,
}

/// The timeline `id` of `project` as it is exchanged, with every clip of another timeline laid
/// flat ([`timeline_with`], [`Nesting::Flatten`]).
///
/// # Errors
/// The project has no such timeline; its rate has no timecode, or none that is drop-frame
/// where the timeline starts at one; or a clip names media that the project does not have.
pub fn timeline(project: &Project, id: &str) -> Result<Timeline, FromModelError> {
    timeline_with(project, id, Nesting::Flatten)
}

/// The timeline `id` of `project` as it is exchanged, with its clips of other timelines as
/// `nesting` says.
///
/// # Errors
/// As [`timeline`]; and of a multicam clip that a clip is cut from, as of the timeline.
pub fn timeline_with(
    project: &Project,
    id: &str,
    nesting: Nesting,
) -> Result<Timeline, FromModelError> {
    let timeline = project
        .timelines
        .iter()
        .find(|timeline| timeline.id == id)
        .ok_or_else(|| FromModelError::NoTimeline(id.to_owned()))?;
    let begins = timeline.start_timecode;
    Counting::of(timeline.rate, begins.drop_frame)?;
    let mut notes = timeline_notes(timeline);
    let mut tracks = Vec::with_capacity(timeline.tracks.len());
    for track in &timeline.tracks {
        tracks.push(track_of(project, timeline, track, nesting, &mut notes)?);
    }
    // The multicam clips that its clips are cut from, each once.
    let multicams = multicams_of(project, &tracks, &mut notes)?;
    // And the media that the clips of other timelines that are laid flat show.
    let through: std::collections::BTreeSet<&str> = tracks
        .iter()
        .flat_map(|track: &Track| &track.items)
        .filter_map(|item| {
            let Item::Clip(clip) = item else {
                return None;
            };
            let Content::Media { media, .. } = &clip.content else {
                return None;
            };
            Some(media.as_str())
        })
        .collect();
    let used = |media: &&clavilux_model::Shared<ModelMedia>| {
        through.contains(media.id.as_str())
            || timeline
                .tracks
                .iter()
                .flat_map(|track| &track.clips)
                .any(|clip| clip.media() == Some(&media.id))
    };
    let media = project
        .media
        .iter()
        .filter(used)
        .map(|media| media_of(media))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Timeline {
        id: timeline.id.clone(),
        name: timeline.name.clone(),
        rate: timeline.rate,
        width: timeline.width,
        height: timeline.height,
        sample_rate: timeline.sample_rate,
        start: begins.frame,
        drop_frame: begins.drop_frame,
        tracks,
        media,
        markers: timeline
            .markers
            .iter()
            .map(|marker| marker_of(marker, marker.at, marker.length))
            .collect(),
        notes,
        native: Some(native_timeline(project, timeline)?),
        multicams,
    })
}

/// The ids of the multicam clips that the clips of `tracks` are cut from, each once, in the
/// order of the tracks and of their clips.
fn multicam_ids(tracks: &[Track]) -> Vec<String> {
    let mut ids: Vec<String> = vec![];
    for item in tracks.iter().flat_map(|track| &track.items) {
        let Item::Clip(clip) = item else {
            continue;
        };
        if let Content::Multicam { multicam, .. } = &clip.content {
            if !ids.contains(multicam) {
                ids.push(multicam.clone());
            }
        }
    }
    ids
}

/// The multicam clips that the clips of `tracks` are cut from, as they are exchanged: each
/// with its angles and the timeline that holds them, whose notes join `notes`. An angle with
/// neither a track of picture nor one of sound, which no operation leaves so, is left out with
/// a note.
fn multicams_of(
    project: &Project,
    tracks: &[Track],
    notes: &mut Vec<Note>,
) -> Result<Vec<Multicam>, FromModelError> {
    let mut made = vec![];
    for id in multicam_ids(tracks) {
        let found = project
            .timelines
            .iter()
            .find(|timeline| timeline.id == id)
            .ok_or_else(|| FromModelError::NoTimeline(id.clone()))?;
        let mut inner = timeline_with(project, &id, Nesting::Flatten)?;
        notes.append(&mut inner.notes);
        let mut angles = vec![];
        let table = found.multicam.iter().flat_map(|multicam| &multicam.angles);
        for (index, angle) in table.enumerate() {
            if angle.video.is_none() && angle.audio.is_none() {
                notes.push(Note {
                    kind: NoteKind::Nested,
                    place: Place::Timeline,
                    reason: format!(
                        "the angle {} of the multicam clip \"{}\" has neither a track of \
                         picture nor one of sound: it is left out",
                        angle.name, found.name
                    ),
                });
                continue;
            }
            angles.push(Angle {
                id: angle_id(index),
                name: angle.name.clone(),
                video: angle.video.clone(),
                audio: angle.audio.clone(),
            });
        }
        made.push(Multicam {
            id: found.id.clone(),
            name: found.name.clone(),
            angles,
            timeline: inner,
        });
    }
    Ok(made)
}

/// The id that the angle at `index` among the angles of its multicam clip is exchanged by:
/// `a1` for the first.
fn angle_id(index: usize) -> String {
    format!("a{}", index + 1)
}

/// The multicam clip that `clip`, of `timeline`, is cut from, and the angles that it is seen
/// and heard as, by their ids: the angle of the track that it is cut from, and that of the
/// clip of the other kind linked to it that is cut from the same multicam clip, where there is
/// one. None where the timeline that it is cut from is no multicam clip, or its track is the
/// track of no angle of the kind of the clip.
fn angled<'a>(
    project: &'a Project,
    timeline: &ModelTimeline,
    clip: &ModelClip,
    of_picture: bool,
) -> Option<(&'a ModelTimeline, Option<String>, Option<String>)> {
    let (other, track) = clip.nested()?;
    let container = project.timelines.iter().find(|t| t.id == *other)?;
    let angles = &container.multicam.as_ref()?.angles;
    // The angle whose track of picture, or of sound, is `track`.
    let angle_of = |track: &str, picture: bool| {
        angles
            .iter()
            .position(|angle| {
                let of = if picture { &angle.video } else { &angle.audio };
                of.as_deref() == Some(track)
            })
            .map(angle_id)
    };
    let own = angle_of(track.as_str(), of_picture)?;
    let linked = clip.link.as_ref().and_then(|link| {
        timeline
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .filter(|c| c.id != clip.id && c.link.as_ref() == Some(link))
            .find_map(|c| {
                let (of, track) = c.nested()?;
                if *of != container.id {
                    return None;
                }
                angle_of(track.as_str(), !of_picture)
            })
    });
    let (video, audio) = if of_picture {
        (Some(own), linked)
    } else {
        (linked, Some(own))
    };
    Some((container, video, audio))
}

/// `clip`, cut from a track of another timeline, as a clip of the multicam clip that it is cut
/// from ([`Content::Multicam`]), where `nesting` asks for that and it is one ([`angled`]); none
/// where it is to be laid flat.
fn multicam_clip(
    project: &Project,
    timeline: &ModelTimeline,
    clip: &ModelClip,
    of_picture: bool,
    nesting: Nesting,
) -> Result<Option<Clip>, FromModelError> {
    if nesting != Nesting::Multicam {
        return Ok(None);
    }
    let Some((container, video, audio)) = angled(project, timeline, clip, of_picture) else {
        return Ok(None);
    };
    let Some(begins) = clip.source_in() else {
        return Ok(None);
    };
    let scale = begins.scale;
    let range = SourceRange {
        start: begins,
        duration: Time {
            ticks: span::source_span(clip, timeline.rate, scale),
            scale,
        },
    };
    let content = Content::Multicam {
        multicam: container.id.clone(),
        range,
        video,
        audio,
    };
    let made = dressed(
        project,
        timeline,
        clip,
        of_picture,
        container.name.clone(),
        content,
    )?;
    Ok(Some(made))
}

/// A marker of the project as it is exchanged, at frame `at` for `length` frames: its colour
/// by the name that `DaVinci` gives it, in capitals.
fn marker_of(marker: &ModelMarker, at: i64, length: i64) -> Marker {
    Marker {
        at,
        length,
        color: marker.color.name().to_ascii_uppercase(),
        name: marker.name.clone(),
        note: marker.note.clone(),
    }
}

/// The markers of a clip that it shows, each at the frame of the clip, counted from its
/// first, that shows its place, in the order of those frames. One that lasts, lasts to the
/// frame that shows where it ends, or to the end of the clip where that is not shown, and one
/// frame at the least.
fn clip_markers(clip: &ModelClip, rate: Rate) -> Vec<Marker> {
    let mut markers: Vec<Marker> = clip
        .markers
        .iter()
        .filter_map(|marker| {
            let at = clip.frame_showing(marker.at, rate)?;
            let (at, length) = if marker.length == 0 {
                (at, 0)
            } else {
                let end = clip
                    .frame_showing(marker.at.saturating_add(marker.length), rate)
                    .unwrap_or(if clip.reverse { 0 } else { clip.length });
                // A clip that plays backward shows the end before the start.
                (at.min(end), end.saturating_sub(at).abs().max(1))
            };
            Some(marker_of(marker, at, length))
        })
        .collect();
    markers.sort_by_key(|marker| marker.at);
    markers
}

/// What the project keeps of a timeline, without its tracks, with its schema and the groups
/// that its clips are graded in.
fn native_timeline(project: &Project, timeline: &ModelTimeline) -> Result<Value, FromModelError> {
    let mut own = serde_json::to_value(timeline)?;
    if let Some(fields) = own.as_object_mut() {
        fields.remove("tracks");
    }
    let grouped = |id: &str| {
        timeline
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .any(|clip| clip.group.as_deref() == Some(id))
    };
    let groups: Vec<_> = project
        .groups
        .iter()
        .filter(|group| grouped(&group.id))
        .collect();
    Ok(json!({
        "schema": SCHEMA,
        "timeline": own,
        "groups": serde_json::to_value(groups)?,
    }))
}

/// What a timeline has that is not exchanged.
fn timeline_notes(timeline: &ModelTimeline) -> Vec<Note> {
    let mut notes = vec![];
    if !timeline.grade.is_empty() {
        notes.push(Note {
            kind: NoteKind::TimelineGrade,
            place: Place::Timeline,
            reason: format!(
                "the grade of the timeline, of {}, is not carried",
                count(timeline.grade.nodes.len(), "node")
            ),
        });
    }
    let mixer = timeline.buses != clavilux_model::audio::first_buses()
        || !timeline.vcas.is_empty()
        || !timeline.track_groups.is_empty()
        || timeline.audio != TimelineAudio::default();
    if mixer {
        notes.push(Note {
            kind: NoteKind::Mixer,
            place: Place::Timeline,
            reason: "the buses, VCAs and groups of tracks of the timeline, and the settings of \
                     its sound, are not carried"
                .into(),
        });
    }
    notes
}

/// `count` of a thing named `name`, as it is said: "1 node", "3 nodes".
fn count(count: usize, name: &str) -> String {
    if count == 1 {
        format!("1 {name}")
    } else {
        format!("{count} {name}s")
    }
}

fn track_of(
    project: &Project,
    timeline: &ModelTimeline,
    track: &ModelTrack,
    nesting: Nesting,
    notes: &mut Vec<Note>,
) -> Result<Track, FromModelError> {
    let kind = match track.kind {
        ModelTrackKind::Video => TrackKind::Video,
        ModelTrackKind::Audio => TrackKind::Audio,
        ModelTrackKind::Subtitle => TrackKind::Subtitle,
    };
    let mut items = vec![];
    // The frame after the last item so far: what begins later begins after a gap.
    let mut end = 0_i64;
    if kind == TrackKind::Subtitle {
        for cue in &track.cues {
            room(&mut items, end, cue.start);
            items.push(Item::Clip(Box::new(subtitle_of(cue)?)));
            end = cue.start.saturating_add(cue.length);
        }
    } else {
        // Whether a clip of another timeline is laid flat on the track.
        let mut flattened = false;
        for clip in &track.clips {
            let of_picture = kind == TrackKind::Video;
            let of_multicam = if clip.nested().is_some() {
                multicam_clip(project, timeline, clip, of_picture, nesting)?
            } else {
                None
            };
            if let Some(made) = of_multicam {
                room(&mut items, end, clip.start);
                items.push(Item::Clip(Box::new(made)));
                end = clip.end();
            } else if clip.nested().is_some() {
                flattened = true;
                end = flat_items(project, timeline, track, clip, &mut items, end, notes)?;
            } else {
                room(&mut items, end, clip.start);
                let made = clip_of(project, timeline, clip, of_picture)?;
                items.push(Item::Clip(Box::new(made)));
                end = clip.end();
            }
            clip_notes(project, track, clip, notes);
            // A transition is between this clip and the one that begins where it ends.
            let after = track.transitions.iter().find(|t| t.left == clip.id);
            if let Some(transition) = after {
                if transition.kind == ModelTransitionKind::SmoothCut {
                    notes.push(Note {
                        kind: NoteKind::Transition,
                        place: Place::Item {
                            track: track.id.clone(),
                            item: transition.id.clone(),
                        },
                        reason: "Smooth Cut is exchanged as a dissolve".into(),
                    });
                }
                items.push(Item::Transition(transition_of(transition)?));
            }
        }
        if flattened {
            meet(&mut items, track, notes);
        }
    }
    track_notes(track, notes);
    let mut own = serde_json::to_value(track)?;
    if let Some(fields) = own.as_object_mut() {
        for on_it in ["clips", "transitions", "cues"] {
            fields.remove(on_it);
        }
    }
    Ok(Track {
        id: track.id.clone(),
        kind,
        name: track.name.clone(),
        enabled: track.enabled,
        locked: track.locked,
        language: track.language.clone(),
        items,
        native: Some(own),
    })
}

/// A gap on a track whose items end at `end`, up to `start` where something begins later.
fn room(items: &mut Vec<Item>, end: i64, start: i64) {
    if start > end {
        items.push(Item::Gap(Gap {
            length: start - end,
        }));
    }
}

/// The items that `clip`, cut from a track of another timeline, is written as on `track` of
/// `timeline`, after items that end at `end`: the clips that it shows there, each as an
/// ordinary clip of what it is cut from, the transitions between them that are carried, and
/// gaps where it shows nothing, to its end, which is answered (`flatten`). What is not
/// carried of it, and of the clips that it shows, is noted on it.
fn flat_items(
    project: &Project,
    timeline: &ModelTimeline,
    track: &ModelTrack,
    clip: &ModelClip,
    items: &mut Vec<Item>,
    end: i64,
    notes: &mut Vec<Note>,
) -> Result<i64, FromModelError> {
    let of_picture = track.kind == ModelTrackKind::Video;
    let (pieces, said) = flatten::pieces(project, timeline.rate, clip, of_picture);
    let place = || Place::Item {
        track: track.id.clone(),
        item: clip.id.clone(),
    };
    for (kind, reason) in said {
        notes.push(Note {
            kind,
            place: place(),
            reason,
        });
    }
    let mut end = end;
    for piece in pieces {
        match piece {
            Piece::Clip(made) => {
                room(items, end, made.start);
                let written = clip_of(project, timeline, &made, of_picture)?;
                items.push(Item::Clip(Box::new(written)));
                end = made.end();
                // What the clip that it shows has beyond the cut, said of it.
                let mut of_piece = vec![];
                clip_notes(project, track, &made, &mut of_piece);
                for note in of_piece {
                    notes.push(Note {
                        place: place(),
                        reason: format!("{}: {}", made.id, note.reason),
                        ..note
                    });
                }
            }
            Piece::Transition(transition) => {
                items.push(Item::Transition(transition_of(&transition)?));
            }
        }
    }
    room(items, end, clip.end());
    Ok(end.max(clip.end()))
}

/// The transitions of `track`, on which a clip of another timeline is laid flat, that are no
/// longer between two clips long enough to lie over, left out, with a note of each: the one
/// that is laid flat may begin, or end, in a gap.
fn meet(items: &mut Vec<Item>, track: &ModelTrack, notes: &mut Vec<Note>) {
    let lies = |at: usize| {
        let Item::Transition(transition) = &items[at] else {
            return true;
        };
        let before = at.checked_sub(1).and_then(|i| items.get(i));
        matches!(
            (before, items.get(at + 1)),
            (Some(Item::Clip(left)), Some(Item::Clip(right)))
                if transition.before <= left.length && transition.after <= right.length
        )
    };
    let fits: Vec<bool> = (0..items.len()).map(lies).collect();
    let mut at = 0;
    items.retain(|item| {
        let keep = fits[at];
        at += 1;
        if let (false, Item::Transition(transition)) = (keep, item) {
            notes.push(Note {
                kind: NoteKind::Transition,
                place: Place::Item {
                    track: track.id.clone(),
                    item: transition.id.clone(),
                },
                reason: "it is left out: a clip beside it is cut from a track of another \
                         timeline, and the clips that it is written as do not meet it"
                    .into(),
            });
        }
        keep
    });
}

/// What a track of sound has that is not exchanged.
fn track_notes(track: &ModelTrack, notes: &mut Vec<Note>) {
    if track.kind != ModelTrackKind::Audio {
        return;
    }
    let sound = &track.audio;
    let place = || Place::Track(track.id.clone());
    let plain = sound.strip == Strip::to_first_bus() || sound.strip == Strip::to_first_bus_if_any();
    if !plain || sound.mute || sound.solo {
        notes.push(Note {
            kind: NoteKind::TrackSound,
            place: place(),
            reason: "the strip of the track (its fader, pan, equalizer, dynamics, inserts, \
                     sends and outputs), its mute and its solo are not carried"
                .into(),
        });
    }
    if !sound.lanes.is_empty() {
        notes.push(Note {
            kind: NoteKind::Automation,
            place: place(),
            reason: format!(
                "the automation of the track, of {}, is not carried",
                count(sound.lanes.len(), "lane")
            ),
        });
    }
}

/// The first line of `text` that says something, or `otherwise`.
fn first_line(text: &str, otherwise: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or(otherwise)
        .to_owned()
}

fn subtitle_of(cue: &Cue) -> Result<Clip, FromModelError> {
    let content = Content::Subtitle {
        text: cue.text.clone(),
    };
    let name = first_line(&cue.text, "Subtitle");
    Ok(Clip {
        native: Some(serde_json::to_value(cue)?),
        ..Clip::new(cue.id.clone(), name, cue.length, content)
    })
}

/// The time of frame `frame` of `rate`, exactly: so many ticks of the frames of a second.
fn frame_time(frame: i64, rate: Rate) -> Time {
    Time {
        ticks: frame.saturating_mul(i64::from(rate.den)),
        scale: rate.num,
    }
}

/// A setting of the picture of a clip as its value at the first frame of the clip and its
/// keys, each at the place that the project keeps it at: a frame of what `clock` counts.
#[allow(
    clippy::cast_precision_loss,
    reason = "a frame within 2^53, as the project keeps every whole number"
)]
fn keyed(param: &Param, clock: &KeyClock, first: i64) -> Keyed {
    let keys = match param {
        Param::Fixed(_) => vec![],
        Param::Keys(keys) => keys
            .iter()
            .map(|key| KeyPoint {
                at: frame_time(key.frame, clock.rate()),
                value: key.value,
            })
            .collect(),
    };
    Keyed {
        value: param.value_at(first as f64),
        keys,
    }
}

/// A setting of the sound of a clip as its value where the clip begins in its source and its
/// keys, each at the time of the source that the project keeps it at.
#[allow(clippy::cast_precision_loss, reason = "a time to read a value at")]
fn keyed_sound(param: &AudioParam, begins: Option<Time>) -> Keyed {
    let keys = match param {
        AudioParam::Fixed(_) => vec![],
        AudioParam::Keys(keys) => keys
            .iter()
            .map(|key| KeyPoint {
                at: key.at,
                value: key.value,
            })
            .collect(),
    };
    let at = begins.map_or(0.0, |time| time.ticks as f64 / f64::from(time.scale.max(1)));
    Keyed {
        value: param.value_at(at),
        keys,
    }
}

/// A clip as it is exchanged: with what is of its picture where it is on a track of picture
/// (`of_picture`), and what is of its sound where it is on a track of sound, as the project
/// uses them.
fn clip_of(
    project: &Project,
    timeline: &ModelTimeline,
    clip: &ModelClip,
    of_picture: bool,
) -> Result<Clip, FromModelError> {
    let (name, content) = match &clip.source {
        Source::Media { media, source_in } => {
            let found = project
                .media
                .iter()
                .find(|m| m.id == *media)
                .ok_or_else(|| FromModelError::NoMedia {
                    clip: clip.id.clone(),
                    media: media.clone(),
                })?;
            let scale = source_in.scale;
            let range = SourceRange {
                start: *source_in,
                duration: clavilux_model::Time {
                    ticks: span::source_span(clip, timeline.rate, scale),
                    scale,
                },
            };
            let content = Content::Media {
                media: media.clone(),
                range,
            };
            (found.name.clone(), content)
        }
        Source::Title { text, .. } => (
            first_line(text, "Title"),
            Content::Title { text: text.clone() },
        ),
        Source::Color { color } => ("Solid Color".to_owned(), Content::Color { rgba: color.0 }),
        Source::Nested { .. } => {
            return Err(FromModelError::Nested {
                clip: clip.id.clone(),
            })
        }
    };
    dressed(project, timeline, clip, of_picture, name, content)
}

/// `clip` as it is exchanged, showing `content`, which is shown by `name` where the clip has
/// no name of its own: with what is of its picture where it is on a track of picture
/// (`of_picture`), and what is of its sound where it is on a track of sound.
fn dressed(
    project: &Project,
    timeline: &ModelTimeline,
    clip: &ModelClip,
    of_picture: bool,
    name: String,
    content: Content,
) -> Result<Clip, FromModelError> {
    // A name of its own is the name that it is shown by.
    let shown_by = clip.name.clone().unwrap_or(name);
    let mut made = Clip {
        enabled: clip.enabled,
        timing: timing_of(clip),
        link: clip.link.clone(),
        own_name: clip.name.clone(),
        markers: clip_markers(clip, timeline.rate),
        native: Some(serde_json::to_value(clip)?),
        ..Clip::new(clip.id.clone(), shown_by, clip.length, content)
    };
    if of_picture {
        let clock = KeyClock::of(clip, project, timeline.rate);
        let first = clock.at(clip.start);
        let of = |param: &Param| keyed(param, &clock, first);
        if clip.transform != ModelTransform::NONE {
            let transform = &clip.transform;
            made.transform = Some(Transform {
                x: of(&transform.x),
                y: of(&transform.y),
                scale: of(&transform.scale),
                rotation: of(&transform.rotation),
                opacity: of(&transform.opacity),
            });
        }
        if clip.crop != ModelCrop::NONE {
            let crop = &clip.crop;
            made.crop = Some(Crop {
                left: of(&crop.left),
                right: of(&crop.right),
                top: of(&crop.top),
                bottom: of(&crop.bottom),
                softness: of(&crop.softness),
            });
        }
        if clip.composite != Composite::Normal {
            // As the project names the mode: `screen`, `linear_dodge`.
            let named = serde_json::to_value(clip.composite)?;
            made.composite = named.as_str().map(str::to_owned);
        }
    } else {
        let begins = clip.source_in();
        if clip.gain_db != AudioParam::Fixed(0.0) {
            made.level = Some(keyed_sound(&clip.gain_db, begins));
        }
        if clip.pan != AudioParam::Fixed(0.0) {
            made.pan = Some(keyed_sound(&clip.pan, begins));
        }
    }
    Ok(made)
}

/// How a clip plays its source: its speed points where its speed changes on the way, one
/// picture where they are a freeze from end to end, and its one speed otherwise.
fn timing_of(clip: &ModelClip) -> Timing {
    let Some(retime) = &clip.retime else {
        return Timing::Constant(SignedSpeed::of(clip.speed, clip.reverse));
    };
    if let Some((speed, reverse)) = retime.as_constant() {
        return Timing::Constant(SignedSpeed::of(speed, reverse));
    }
    match retime.points.as_slice() {
        [only] if only.speed.is_freeze() => Timing::Freeze,
        points => Timing::Variable(points.to_vec()),
    }
}

fn transition_of(transition: &ModelTransition) -> Result<Transition, FromModelError> {
    // The frames of its left clip after the cut, and of its right clip before it.
    let (after, before) = transition.handles();
    Ok(Transition {
        id: transition.id.clone(),
        kind: match transition.kind {
            // Other editors know no Smooth Cut: it goes to them as the dissolve that it is
            // drawn as where it morphs nothing, and comes back whole where the file keeps its
            // native value.
            ModelTransitionKind::Dissolve | ModelTransitionKind::SmoothCut => {
                TransitionKind::Dissolve
            }
            ModelTransitionKind::DipBlack => TransitionKind::DipToBlack,
            ModelTransitionKind::DipWhite => TransitionKind::DipToWhite,
            ModelTransitionKind::Crossfade => TransitionKind::Crossfade,
        },
        before,
        after,
        native: Some(serde_json::to_value(transition)?),
    })
}

fn media_of(media: &ModelMedia) -> Result<Media, FromModelError> {
    let facts = &media.facts;
    Ok(Media {
        id: media.id.clone(),
        name: media.name.clone(),
        path: media.path.clone(),
        duration: Some(facts.duration),
        video: facts.video.as_ref().map(|video| Picture {
            width: video.width,
            height: video.height,
            rate: video.rate,
            still: video.still,
        }),
        audio: facts.audio.as_ref().map(|audio| Sound {
            rate: audio.rate,
            channels: audio.channels,
        }),
        // As its file says them, where the project read them: the number of its first
        // frame at the rate of its picture.
        start: facts.timecode.map(|timecode| timecode.frame),
        drop_frame: facts.timecode.is_some_and(|timecode| timecode.drop_frame),
        reel: facts.reel.clone(),
        offline: false,
        native: Some(serde_json::to_value(media)?),
    })
}

/// What a clip has that is not exchanged: of its picture on a track of picture, and of its
/// sound on a track of sound, as the project uses them.
fn clip_notes(project: &Project, track: &ModelTrack, clip: &ModelClip, notes: &mut Vec<Note>) {
    let mut note = |kind: NoteKind, reason: String| {
        notes.push(Note {
            kind,
            place: Place::Item {
                track: track.id.clone(),
                item: clip.id.clone(),
            },
            reason,
        });
    };
    if clip.fade_in != 0
        || clip.fade_out != 0
        || clip.audio_fade_in.is_some()
        || clip.audio_fade_out.is_some()
    {
        note(NoteKind::Fade, "its fades are not carried".into());
    }
    if track.kind == ModelTrackKind::Audio {
        let plain = clip.eq == Equalizer::clip()
            && clip.effects.is_empty()
            && !clip.pitch_correction
            && clip.pitch == ClipPitch::default()
            && clip.ai.sound.is_none()
            && clip.channels.is_none();
        if !plain {
            note(
                NoteKind::ClipSound,
                "its equalizer, effects, AI audio, pitch and channels are not carried".into(),
            );
        }
        return;
    }
    if clip.raw.is_some() {
        note(
            NoteKind::Effect,
            "clip camera RAW development is not carried".into(),
        );
    }
    if clip.ai.motion.is_some() {
        note(
            NoteKind::RetimeProcess,
            "clip motion estimation and range are not carried".into(),
        );
    }
    if clip.fusion.is_some() {
        note(
            NoteKind::Fusion,
            "its composition of the Fusion page is not carried: the clip is exchanged as its \
             source"
                .into(),
        );
    }
    if !clip.grade.is_empty() {
        note(
            NoteKind::Grade,
            format!(
                "its grade, of {}, is not carried: a CDL takes the Primaries of its first \
                 corrector alone, where one is written",
                count(clip.grade.nodes.len(), "node")
            ),
        );
    }
    let group = clip
        .group
        .as_ref()
        .and_then(|id| project.groups.iter().find(|group| group.id == *id))
        .filter(|group| !group.pre.is_empty() || !group.post.is_empty());
    if let Some(group) = group {
        note(
            NoteKind::GroupGrade,
            format!("the grades of its group, {}, are not carried", group.name),
        );
    }
    if clip.stabilize.is_some() {
        note(NoteKind::Stabilizer, "its stabilizer is not carried".into());
    }
    if clip.retime_process.shows_two() {
        note(
            NoteKind::RetimeProcess,
            "its Retime Process (Frame Blend or Optical Flow) is not carried".into(),
        );
    }
    if matches!(clip.source, Source::Title { .. }) {
        note(
            NoteKind::TitleStyle,
            "how the title is drawn (its font, size, colour, place, stroke, shadow, box and \
             runs) is not carried: its text is"
                .into(),
        );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use clavilux_model::grade::Node;
    use clavilux_model::retime::{Retime, RetimeProcess, SpeedPoint};
    use clavilux_model::{
        Alignment, Composition, MarkerColor, Rgba, Shared, Speed, Stabilize,
        Timecode as ModelTimecode,
    };

    use super::*;

    const SCALE: u32 = 15360;

    const fn ticks(ticks: i64) -> Time {
        Time {
            ticks,
            scale: SCALE,
        }
    }

    /// The sample project of the model, ten seconds of a talk at 25 frames a second, with
    /// `tracks` on its timeline.
    fn project_with(tracks: Vec<ModelTrack>) -> Project {
        let mut project = Project::sample();
        project.timelines[0].tracks = clavilux_model::shared::shared(tracks);
        project.next_id = 100;
        project
    }

    fn of_media(id: &str, source_in: i64, start: i64, length: i64) -> ModelClip {
        ModelClip::of_media(id, "m1", ticks(source_in), start, length)
    }

    /// A project that has every kind of thing of a cut: on `V1` a gap, two clips that meet in a
    /// dissolve, the second at twice its speed, a gap, a title, a clip that plays backward, a
    /// freeze frame and a clip with speed points; on `A1` two clips that meet in a crossfade;
    /// and on `S1` two subtitles.
    pub(crate) fn cut() -> Project {
        let mut fast = of_media("c2", 30720, 50, 25);
        fast.speed = Speed { num: 2, den: 1 };
        let title = ModelClip::new(
            "c3",
            Source::Title {
                text: "\nThe Talk\nA film".into(),
                style: title_style(),
            },
            80,
            20,
        );
        let mut backward = of_media("c4", 61440, 100, 50);
        backward.reverse = true;
        let mut freeze = of_media("c5", 92160, 150, 30);
        freeze.retime = Some(Retime::still());
        let mut ramp = of_media("c6", 0, 180, 40);
        ramp.retime = Some(Retime {
            points: vec![
                SpeedPoint {
                    frame: 0,
                    speed: SignedSpeed { num: 1, den: 1 },
                },
                SpeedPoint {
                    frame: 20,
                    speed: SignedSpeed { num: 3, den: 1 },
                },
            ],
        });
        let mut video = ModelTrack::new("V1", ModelTrackKind::Video).with_clips(vec![
            of_media("c1", 0, 10, 40),
            fast,
            title,
            backward,
            freeze,
            ramp,
        ]);
        video.transitions = vec![transition(
            "x1",
            ModelTransitionKind::Dissolve,
            "c1",
            "c2",
            Alignment::Center,
        )];
        let mut audio = ModelTrack::new("A1", ModelTrackKind::Audio).with_clips(vec![
            of_media("c7", 0, 0, 60),
            of_media("c8", 61440, 60, 40),
        ]);
        audio.transitions = vec![transition(
            "x2",
            ModelTransitionKind::Crossfade,
            "c7",
            "c8",
            Alignment::Start,
        )];
        let mut subtitles = ModelTrack::new("S1", ModelTrackKind::Subtitle);
        subtitles.language = "en".into();
        subtitles.cues = vec![
            Cue {
                id: "q1".into(),
                start: 12,
                length: 30,
                text: "Good evening.".into(),
                words: Vec::new(),
            },
            Cue {
                id: "q2".into(),
                start: 42,
                length: 20,
                text: "Thank you\nfor coming.".into(),
                words: Vec::new(),
            },
        ];
        project_with(vec![video, audio, subtitles])
    }

    fn title_style() -> clavilux_model::TitleStyle {
        serde_json::from_value(json!({
            "font": "", "size": 96, "color": "#ffffffff", "x": 0.5, "y": 0.5, "align": "center",
        }))
        .unwrap()
    }

    fn transition(
        id: &str,
        kind: ModelTransitionKind,
        left: &str,
        right: &str,
        align: Alignment,
    ) -> ModelTransition {
        serde_json::from_value(json!({
            "id": id, "kind": kind, "left": left, "right": right, "length": 10, "align": align,
        }))
        .unwrap()
    }

    fn exchanged(project: &Project) -> Timeline {
        timeline(project, "t1").unwrap()
    }

    /// The first timeline of `project` as it is exchanged where it starts at the timecode of
    /// frame `frame`, drop-frame or not.
    pub(crate) fn starting(project: &Project, frame: i64, drop_frame: bool) -> Timeline {
        let mut project = project.clone();
        project.timelines[0].start_timecode = ModelTimecode { frame, drop_frame };
        timeline(&project, "t1").unwrap()
    }

    /// The items of a track in short: `gap 10`, `clip c1 40`, `transition x1 5+5`.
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

    fn range(timeline: &Timeline, id: &str) -> (i64, i64) {
        match &clip(timeline, id).content {
            Content::Media { range, .. } => (range.start.ticks, range.duration.ticks),
            other => panic!("{id} is not cut from media: {other:?}"),
        }
    }

    #[test]
    fn the_project_of_the_test_is_one_that_the_model_takes() {
        let mut project = cut();
        project.validate().unwrap();
        assert_eq!(project, cut());
    }

    #[test]
    fn a_track_is_a_row_of_clips_gaps_and_transitions() {
        let timeline = exchanged(&cut());
        assert_eq!(
            (timeline.id.as_str(), timeline.name.as_str()),
            ("t1", "Timeline 1")
        );
        assert_eq!(timeline.rate, Rate { num: 25, den: 1 });
        assert_eq!((timeline.width, timeline.height), (1920, 1080));
        assert_eq!(timeline.sample_rate, 48000);
        let [video, audio, subtitles] = timeline.tracks.as_slice() else {
            panic!("three tracks");
        };
        assert_eq!((video.id.as_str(), video.kind), ("V1", TrackKind::Video));
        assert_eq!(
            row(video),
            [
                "gap 10",
                "clip c1 40",
                "transition x1 5+5",
                "clip c2 25",
                "gap 5",
                "clip c3 20",
                "clip c4 50",
                "clip c5 30",
                "clip c6 40",
            ]
        );
        assert_eq!((audio.id.as_str(), audio.kind), ("A1", TrackKind::Audio));
        // A crossfade that starts at the cut lies after it.
        assert_eq!(
            row(audio),
            ["clip c7 60", "transition x2 0+10", "clip c8 40"]
        );
        assert_eq!(
            (
                subtitles.id.as_str(),
                subtitles.kind,
                subtitles.language.as_str()
            ),
            ("S1", TrackKind::Subtitle, "en")
        );
        assert_eq!(row(subtitles), ["gap 12", "clip q1 30", "clip q2 20"]);
        assert_eq!(video.length(), 220);
        let kinds: Vec<_> = [video, audio]
            .iter()
            .flat_map(|track| &track.items)
            .filter_map(|item| match item {
                Item::Transition(transition) => Some(transition.kind),
                _ => None,
            })
            .collect();
        assert_eq!(kinds, [TransitionKind::Dissolve, TransitionKind::Crossfade]);
    }

    #[test]
    fn a_clip_shows_the_range_of_its_media_that_the_project_counts() {
        let timeline = exchanged(&cut());
        // 40 frames of 25 a second are 24576 ticks of 15360.
        assert_eq!(range(&timeline, "c1"), (0, 24576));
        assert_eq!(clip(&timeline, "c1").timing, Timing::AS_SOURCE);
        // 25 frames at twice the speed show 50 frames of the media, from 2 seconds in.
        assert_eq!(range(&timeline, "c2"), (30720, 30720));
        assert_eq!(
            clip(&timeline, "c2").timing,
            Timing::Constant(SignedSpeed { num: 2, den: 1 })
        );
        // Backward, it begins at the earliest place that it shows.
        assert_eq!(range(&timeline, "c4"), (61440, 30720));
        assert_eq!(
            clip(&timeline, "c4").timing,
            Timing::Constant(SignedSpeed { num: -1, den: 1 })
        );
        // A freeze frame shows one picture.
        assert_eq!(range(&timeline, "c5"), (92160, 0));
        assert_eq!(clip(&timeline, "c5").timing, Timing::Freeze);
        // 20 frames as the media is and 20 at three times its speed show 80 of its frames.
        assert_eq!(range(&timeline, "c6"), (0, 49152));
        let Timing::Variable(points) = &clip(&timeline, "c6").timing else {
            panic!("speed points");
        };
        assert_eq!(points.len(), 2);
        assert_eq!(
            (points[1].frame, points[1].speed),
            (20, SignedSpeed { num: 3, den: 1 })
        );
        for id in ["c1", "c2", "c4", "c5", "c6", "c7", "c8"] {
            assert_eq!(clip(&timeline, id).name, "talk.mp4", "{id}");
        }
    }

    #[test]
    fn titles_colours_and_subtitles_are_clips_without_media() {
        let mut project = cut();
        let colour = ModelClip::new(
            "c9",
            Source::Color {
                color: Rgba([0x10, 0x20, 0x30, 0xff]),
            },
            220,
            15,
        );
        project.timelines[0].tracks[0]
            .clips
            .push(Shared::new(colour));
        let timeline = exchanged(&project);
        let title = clip(&timeline, "c3");
        assert_eq!(title.name, "The Talk");
        assert_eq!(
            title.content,
            Content::Title {
                text: "\nThe Talk\nA film".into()
            }
        );
        let colour = clip(&timeline, "c9");
        assert_eq!(colour.name, "Solid Color");
        assert_eq!(
            colour.content,
            Content::Color {
                rgba: [0x10, 0x20, 0x30, 0xff]
            }
        );
        let subtitle = clip(&timeline, "q2");
        assert_eq!(subtitle.name, "Thank you");
        assert_eq!(
            subtitle.content,
            Content::Subtitle {
                text: "Thank you\nfor coming.".into()
            }
        );
    }

    #[test]
    fn the_media_of_the_clips_is_listed_once() {
        let mut project = cut();
        let mut unused = project.media[0].clone();
        unused.id = "m2".into();
        unused.name = "other.mov".into();
        project.media.push(unused);
        let timeline = exchanged(&project);
        let [media] = timeline.media.as_slice() else {
            panic!("one media");
        };
        assert_eq!(
            (media.id.as_str(), media.name.as_str(), media.path.as_str()),
            ("m1", "talk.mp4", "C:/media/talk.mp4")
        );
        assert_eq!(media.duration, Some(ticks(153_600)));
        assert!(!media.offline);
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
        assert_eq!((media.start, media.reel.as_deref()), (None, None));
    }

    #[test]
    fn the_start_and_the_kind_of_timecode_are_those_of_the_timeline() {
        let mut project = cut();
        // A timeline that says nothing starts at 00:00:00:00.
        let made = timeline(&project, "t1").unwrap();
        assert_eq!((made.start, made.drop_frame), (0, false));
        project.timelines[0].start_timecode = ModelTimecode::hour(Rate { num: 25, den: 1 });
        let made = timeline(&project, "t1").unwrap();
        assert_eq!((made.start, made.drop_frame), (90000, false));
        // 25 frames a second has no drop-frame timecode: no operation leaves a timeline so.
        project.timelines[0].start_timecode = ModelTimecode {
            frame: 0,
            drop_frame: true,
        };
        assert!(matches!(
            timeline(&project, "t1"),
            Err(FromModelError::Timecode(TimecodeError::NoDropFrame { .. }))
        ));
        project.timelines[0].rate = Rate {
            num: 30000,
            den: 1001,
        };
        assert!(timeline(&project, "t1").unwrap().drop_frame);
        assert!(matches!(
            timeline(&project, "t9"),
            Err(FromModelError::NoTimeline(id)) if id == "t9"
        ));
    }

    #[test]
    fn markers_names_and_the_timecode_of_media_are_carried() {
        let mut project = cut();
        let marker = |at: i64, length: i64, color: MarkerColor, name: &str| ModelMarker {
            length,
            color,
            name: name.into(),
            note: format!("of {name}"),
            ..ModelMarker::at("", at)
        };
        project.timelines[0].markers = vec![
            marker(12, 0, MarkerColor::Blue, "Start"),
            marker(60, 25, MarkerColor::Fuchsia, "Scene"),
        ];
        // The second clip of picture shows its media from two seconds in, at twice its
        // speed, for 25 frames: a marker three seconds into the media is shown 12 frames in,
        // since each frame of the clip shows two of the media; one that lasts half a second
        // lasts 6 frames there, to the frame that shows its end; and one before what is shown
        // is not exchanged.
        let fast = &mut project.timelines[0].tracks[0].clips[1];
        fast.name = Some("Fast".into());
        fast.markers = vec![
            marker(15360, 0, MarkerColor::Red, "Before"),
            marker(46080, 7680, MarkerColor::Green, "Look"),
        ];
        // A title counts its own frames.
        project.timelines[0].tracks[0].clips[2].markers =
            vec![marker(5, 3, MarkerColor::Cream, "Word")];
        project.media[0].facts.timecode = Some(ModelTimecode {
            frame: 90000,
            drop_frame: false,
        });
        project.media[0].facts.reel = Some("A001".into());
        let made = exchanged(&project);
        let said = |m: &Marker| {
            (
                m.at,
                m.length,
                m.color.clone(),
                m.name.clone(),
                m.note.clone(),
            )
        };
        let of = |at: i64, length: i64, color: &str, name: &str| {
            (
                at,
                length,
                color.to_owned(),
                name.to_owned(),
                format!("of {name}"),
            )
        };
        let of_timeline: Vec<_> = made.markers.iter().map(said).collect();
        assert_eq!(
            of_timeline,
            [of(12, 0, "BLUE", "Start"), of(60, 25, "FUCHSIA", "Scene")]
        );
        let fast = clip(&made, "c2");
        assert_eq!(
            (fast.name.as_str(), fast.own_name.as_deref()),
            ("Fast", Some("Fast"))
        );
        let of_clip: Vec<_> = fast.markers.iter().map(said).collect();
        assert_eq!(of_clip, [of(12, 6, "GREEN", "Look")]);
        let title = clip(&made, "c3");
        let of_title: Vec<_> = title.markers.iter().map(said).collect();
        assert_eq!(of_title, [of(5, 3, "CREAM", "Word")]);
        // A clip with no name of its own is named as its media is.
        let first = clip(&made, "c1");
        assert_eq!((first.name.as_str(), &first.own_name), ("talk.mp4", &None));
        assert_eq!(
            (made.media[0].start, made.media[0].reel.as_deref()),
            (Some(90000), Some("A001"))
        );
    }

    #[test]
    fn each_thing_carries_what_the_project_keeps_of_it() {
        let project = cut();
        let timeline = exchanged(&project);
        let model = &project.timelines[0];
        let own = timeline.native.as_ref().unwrap();
        assert_eq!(own["schema"], SCHEMA);
        assert_eq!(own["groups"], json!([]));
        // The timeline, without its tracks.
        let mut whole = serde_json::to_value(model).unwrap();
        whole.as_object_mut().unwrap().remove("tracks");
        assert_eq!(own["timeline"], whole);
        // A track, without what is on it; and each clip, transition and subtitle whole, so
        // that the project reads them back as they were.
        let video = timeline.tracks[0].native.as_ref().unwrap();
        assert_eq!(video["id"], "V1");
        assert!(video.get("clips").is_none() && video.get("transitions").is_none());
        let subtitles = timeline.tracks[2].native.as_ref().unwrap();
        assert_eq!(subtitles["language"], "en");
        assert!(subtitles.get("cues").is_none());
        for (track, of_model) in timeline.tracks.iter().zip(&model.tracks) {
            for item in &track.items {
                match item {
                    Item::Clip(clip) if track.kind == TrackKind::Subtitle => {
                        let cue: Cue =
                            serde_json::from_value(clip.native.clone().unwrap()).unwrap();
                        assert!(of_model.cues.contains(&cue));
                    }
                    Item::Clip(clip) => {
                        let read: ModelClip =
                            serde_json::from_value(clip.native.clone().unwrap()).unwrap();
                        assert!(of_model.clips.contains(&Shared::new(read)));
                    }
                    Item::Transition(transition) => {
                        let read: ModelTransition =
                            serde_json::from_value(transition.native.clone().unwrap()).unwrap();
                        assert!(of_model.transitions.contains(&read));
                    }
                    Item::Gap(_) => {}
                }
            }
        }
        let media: ModelMedia =
            serde_json::from_value(timeline.media[0].native.clone().unwrap()).unwrap();
        assert_eq!(media, *project.media[0]);
    }

    /// The notes of a timeline in short: the name of the kind and what it is of.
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

    #[test]
    fn a_cut_alone_leaves_nothing_but_the_look_of_its_title() {
        let timeline = exchanged(&cut());
        assert_eq!(noted(&timeline), [("title_style", "V1/c3".to_owned())]);
        assert!(timeline.notes[0].reason.contains("its text is"));
    }

    #[test]
    fn what_is_beyond_the_cut_is_noted_on_the_clip_that_has_it() {
        let mut project = cut();
        project.groups = vec![
            clavilux_model::Group::new("k1", "Interview"),
            clavilux_model::Group::new("k2", "Empty"),
        ];
        project.groups[0].pre.nodes.push(Node::corrector("n1"));
        let video = &mut project.timelines[0].tracks[0];
        {
            let first = &mut video.clips[0];
            first.fusion = Some(Composition::default());
            first.grade.nodes.push(Node::corrector("n1"));
            first.grade.nodes.push(Node::corrector("n2"));
            first.group = Some("k1".into());
            first.stabilize = Some(Stabilize::default());
            first.transform.scale = clavilux_model::Param::Fixed(1.5);
            first.crop.left = clavilux_model::Param::Fixed(0.1);
            first.composite = Composite::Screen;
            first.fade_in = 5;
            first.retime_process = RetimeProcess::OpticalFlow;
            // The sound of a clip of picture says nothing.
            first.gain_db = AudioParam::Fixed(-6.0);
        }
        // A group whose grades change nothing leaves nothing behind.
        video.clips[1].group = Some("k2".into());
        let audio = &mut project.timelines[0].tracks[1];
        audio.clips[0].gain_db = AudioParam::Fixed(-6.0);
        audio.clips[0].fade_out = 3;
        // The picture of a clip of sound says nothing.
        audio.clips[1].composite = Composite::Screen;
        audio.clips[1].pitch_correction = true;
        let timeline = exchanged(&project);
        let place = |text: &str| text.to_owned();
        assert_eq!(
            noted(&timeline),
            [
                ("fade", place("V1/c1")),
                ("fusion", place("V1/c1")),
                ("grade", place("V1/c1")),
                ("group_grade", place("V1/c1")),
                ("stabilizer", place("V1/c1")),
                ("retime_process", place("V1/c1")),
                ("title_style", place("V1/c3")),
                ("fade", place("A1/c7")),
                ("clip_sound", place("A1/c8")),
            ]
        );
        let reason = |kind: NoteKind| {
            let note = timeline.notes.iter().find(|note| note.kind == kind);
            note.unwrap().reason.as_str()
        };
        assert!(reason(NoteKind::Grade).contains("of 2 nodes"));
        assert!(reason(NoteKind::GroupGrade).contains("Interview"));
        // What more than one format has a place for is carried, and not noted: the picture
        // of a clip of picture, and the sound of a clip of sound.
        let first = clip(&timeline, "c1");
        let transform = first.transform.as_ref().unwrap();
        assert_eq!(transform.scale, Keyed::fixed(1.5));
        assert_eq!(transform.opacity, Keyed::fixed(1.0));
        assert_eq!(first.crop.as_ref().unwrap().left, Keyed::fixed(0.1));
        assert_eq!(first.composite.as_deref(), Some("screen"));
        assert_eq!((&first.level, &first.pan), (&None, &None));
        let sound = clip(&timeline, "c7");
        assert_eq!(sound.level, Some(Keyed::fixed(-6.0)));
        assert_eq!(sound.pan, None);
        let other = clip(&timeline, "c8");
        assert_eq!((&other.composite, &other.transform), (&None, &None));
        let plain = clip(&timeline, "c2");
        assert_eq!((&plain.transform, &plain.crop), (&None, &None));
        assert!(plain.markers.is_empty() && plain.own_name.is_none());
        assert_eq!(timeline.markers, Vec::<crate::ir::Marker>::new());
        // The groups that the clips are graded in go with the timeline.
        let groups = &timeline.native.as_ref().unwrap()["groups"];
        assert_eq!(groups.as_array().unwrap().len(), 2);
        assert_eq!(groups[0]["id"], "k1");
    }

    #[test]
    fn the_keys_of_a_setting_are_carried_at_the_places_that_the_project_keeps_them_at() {
        let mut project = cut();
        // The second clip of picture shows its media from frame 50: a key before it and one
        // within it, at frames of the media.
        let moved: Param = serde_json::from_value(json!({
            "keys": [
                { "frame": 40, "value": 0.0, "interp": "linear" },
                { "frame": 60, "value": 0.5, "interp": "hold" },
            ]
        }))
        .unwrap();
        project.timelines[0].tracks[0].clips[1].transform.x = moved.clone();
        // A title has no frames of a source: its keys count its own, of the timeline.
        project.timelines[0].tracks[0].clips[2].transform.x = moved;
        // The level of a clip of sound, keyed at times of its media.
        let level: AudioParam = serde_json::from_value(json!({
            "keys": [
                { "at": { "ticks": 0, "scale": 48000 }, "value": -12.0 },
                { "at": { "ticks": 96000, "scale": 48000 }, "value": 0.0 },
            ]
        }))
        .unwrap();
        project.timelines[0].tracks[1].clips[0].gain_db = level;
        let timeline = exchanged(&project);
        let x = &clip(&timeline, "c2").transform.as_ref().unwrap().x;
        // Half way from the one key to the other at its first frame, frame 50 of its media.
        assert!((x.value - 0.25).abs() < 1e-12);
        let at = |ticks: i64, scale: u32| Time { ticks, scale };
        assert_eq!(
            x.keys,
            [
                KeyPoint {
                    at: at(40, 25),
                    value: 0.0
                },
                KeyPoint {
                    at: at(60, 25),
                    value: 0.5
                },
            ]
        );
        let x = &clip(&timeline, "c3").transform.as_ref().unwrap().x;
        assert!(x.value.abs() < 1e-12);
        assert_eq!(x.keys[1].at, at(60, 25));
        let level = clip(&timeline, "c7").level.as_ref().unwrap();
        assert!((level.value + 12.0).abs() < 1e-12);
        assert_eq!(level.keys.len(), 2);
        assert_eq!(level.keys[1].at, at(96000, 48000));
    }

    #[test]
    fn the_grade_and_the_mixer_of_a_timeline_and_the_sound_of_its_tracks_are_noted() {
        let mut project = cut();
        let model = &mut project.timelines[0];
        model.grade.nodes.push(Node::corrector("n1"));
        model.audio.exclusive_solo = true;
        let audio = &mut model.tracks[1];
        audio.audio.strip.fader_db = -3.0;
        audio.audio.lanes.insert(
            "fader_db".into(),
            serde_json::from_value(json!({
                "points": [{ "at": { "ticks": 0, "scale": 48000 }, "value": -3.0 }],
            }))
            .unwrap(),
        );
        let timeline = exchanged(&project);
        assert_eq!(
            noted(&timeline),
            [
                ("timeline_grade", "timeline".to_owned()),
                ("mixer", "timeline".to_owned()),
                ("title_style", "V1/c3".to_owned()),
                ("track_sound", "A1".to_owned()),
                ("automation", "A1".to_owned()),
            ]
        );
        assert!(timeline.notes[0].reason.contains("of 1 node,"));
        assert!(timeline.notes[4].reason.contains("of 1 lane,"));
    }
}
