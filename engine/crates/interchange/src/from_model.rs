//! A timeline of a project made into what is exchanged ([`crate::ir`]).
//!
//! Everything of the cut is carried: the tracks in their order, each as its clips, the gaps
//! between them and its transitions; what each clip shows of its media, counted as the project
//! counts it ([`columbina_model::span`]), and how it plays it, at one speed either way, held on
//! one picture, or along speed points; titles and colours; subtitles; and the media that the
//! clips are cut from.
//!
//! What a project has beyond the cut is told in the notes of the timeline, a note for each
//! clip, track or timeline that has it: compositions, grades, stabilizers, where a picture is
//! put and how it is cut and laid over others, fades, the sound of clips and tracks, the
//! automation and the mixer of the Fairlight page, the Retime Process, and how a title is
//! drawn. Each thing carries what the project keeps of it as well (`native`), for a format that
//! has room for it.
//!
//! The model has no start timecode yet, so the number of the first frame of the timeline and
//! whether its timecode is drop-frame are given here ([`Settings`]).

use columbina_model::audio::{Equalizer, Strip};
use columbina_model::project::{Crop, Cue, Media as ModelMedia, Transform};
use columbina_model::retime::SignedSpeed;
use columbina_model::{
    span, AudioParam, Clip as ModelClip, ClipPitch, Composite, Project, Source,
    Timeline as ModelTimeline, TimelineAudio, Track as ModelTrack, TrackKind as ModelTrackKind,
    Transition as ModelTransition, TransitionKind as ModelTransitionKind, SCHEMA,
};
use serde_json::{json, Value};

use crate::ir::{
    Clip, Content, Gap, Item, Media, Note, NoteKind, Picture, Place, Sound, SourceRange, Timeline,
    Timing, Track, TrackKind, Transition, TransitionKind,
};
use crate::timecode::{Counting, TimecodeError};

/// What a timeline is exchanged with that the project does not keep yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Settings {
    /// The number of the first frame of the timeline as its timecode counts it: 0 for
    /// `00:00:00:00`.
    pub start: i64,
    /// Whether its timecode is drop-frame.
    pub drop_frame: bool,
}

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
    /// A thing of the project could not be written as the project writes it.
    #[error("the project cannot be written: {0}")]
    Native(#[from] serde_json::Error),
}

/// The timeline `id` of `project` as it is exchanged.
///
/// # Errors
/// The project has no such timeline; its rate has no timecode, or none that is drop-frame
/// where `settings` asks for it; or a clip names media that the project does not have.
pub fn timeline(
    project: &Project,
    id: &str,
    settings: Settings,
) -> Result<Timeline, FromModelError> {
    let timeline = project
        .timelines
        .iter()
        .find(|timeline| timeline.id == id)
        .ok_or_else(|| FromModelError::NoTimeline(id.to_owned()))?;
    Counting::of(timeline.rate, settings.drop_frame)?;
    let mut notes = timeline_notes(timeline);
    let mut tracks = Vec::with_capacity(timeline.tracks.len());
    for track in &timeline.tracks {
        tracks.push(track_of(project, timeline, track, &mut notes)?);
    }
    let used = |media: &&ModelMedia| {
        timeline
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .any(|clip| clip.media() == Some(&media.id))
    };
    let media = project
        .media
        .iter()
        .filter(used)
        .map(media_of)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Timeline {
        id: timeline.id.clone(),
        name: timeline.name.clone(),
        rate: timeline.rate,
        width: timeline.width,
        height: timeline.height,
        sample_rate: timeline.sample_rate,
        start: settings.start,
        drop_frame: settings.drop_frame,
        tracks,
        media,
        notes,
        native: Some(native_timeline(project, timeline)?),
    })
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
    let mixer = timeline.buses != columbina_model::audio::first_buses()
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
    let room = |items: &mut Vec<Item>, end: i64, start: i64| {
        if start > end {
            items.push(Item::Gap(Gap {
                length: start - end,
            }));
        }
    };
    if kind == TrackKind::Subtitle {
        for cue in &track.cues {
            room(&mut items, end, cue.start);
            items.push(Item::Clip(Box::new(subtitle_of(cue)?)));
            end = cue.start.saturating_add(cue.length);
        }
    } else {
        for clip in &track.clips {
            room(&mut items, end, clip.start);
            items.push(Item::Clip(Box::new(clip_of(project, timeline, clip)?)));
            end = clip.end();
            clip_notes(project, track, clip, notes);
            // A transition is between this clip and the one that begins where it ends.
            let after = track.transitions.iter().find(|t| t.left == clip.id);
            if let Some(transition) = after {
                items.push(Item::Transition(transition_of(transition)?));
            }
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
    Ok(Clip {
        id: cue.id.clone(),
        name: first_line(&cue.text, "Subtitle"),
        length: cue.length,
        enabled: true,
        content: Content::Subtitle {
            text: cue.text.clone(),
        },
        timing: Timing::AS_SOURCE,
        link: None,
        native: Some(serde_json::to_value(cue)?),
    })
}

fn clip_of(
    project: &Project,
    timeline: &ModelTimeline,
    clip: &ModelClip,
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
                duration: columbina_model::Time {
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
    };
    Ok(Clip {
        id: clip.id.clone(),
        name,
        length: clip.length,
        enabled: clip.enabled,
        content,
        timing: timing_of(clip),
        link: clip.link.clone(),
        native: Some(serde_json::to_value(clip)?),
    })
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
            ModelTransitionKind::Dissolve => TransitionKind::Dissolve,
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
        duration: facts.duration,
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
        // The project reads neither the timecode of a source nor its reel yet.
        start: None,
        reel: None,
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
        let plain = clip.gain_db == AudioParam::Fixed(0.0)
            && clip.pan == AudioParam::Fixed(0.0)
            && clip.eq == Equalizer::clip()
            && clip.effects.is_empty()
            && !clip.pitch_correction
            && clip.pitch == ClipPitch::default()
            && clip.channels.is_none();
        if !plain {
            note(
                NoteKind::ClipSound,
                "its level and pan, their keys, its equalizer, effects, pitch and channels are \
                 not carried"
                    .into(),
            );
        }
        return;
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
    if clip.transform != Transform::NONE {
        note(
            NoteKind::Transform,
            "where its picture is put (its place, size, turn and opacity, and their keys) is \
             not carried"
                .into(),
        );
    }
    if clip.crop != Crop::NONE {
        note(NoteKind::Crop, "its cropping is not carried".into());
    }
    if clip.composite != Composite::Normal {
        note(
            NoteKind::Composite,
            "its composite mode is not carried: it is laid over the tracks below it as Normal \
             lays it"
                .into(),
        );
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
    use columbina_model::grade::Node;
    use columbina_model::retime::{Retime, RetimeProcess, SpeedPoint};
    use columbina_model::{Alignment, Composition, Rate, Rgba, Speed, Stabilize, Time};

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
        project.timelines[0].tracks = tracks;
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
            },
            Cue {
                id: "q2".into(),
                start: 42,
                length: 20,
                text: "Thank you\nfor coming.".into(),
            },
        ];
        project_with(vec![video, audio, subtitles])
    }

    fn title_style() -> columbina_model::TitleStyle {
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
        timeline(project, "t1", Settings::default()).unwrap()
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
        project.timelines[0].tracks[0].clips.push(colour);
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
        assert_eq!(media.duration, ticks(153_600));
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
    fn the_start_and_the_kind_of_timecode_are_given() {
        let mut project = cut();
        let settings = Settings {
            start: 90000,
            drop_frame: false,
        };
        let made = timeline(&project, "t1", settings).unwrap();
        assert_eq!((made.start, made.drop_frame), (90000, false));
        // 25 frames a second has no drop-frame timecode.
        let dropping = Settings {
            start: 0,
            drop_frame: true,
        };
        assert!(matches!(
            timeline(&project, "t1", dropping),
            Err(FromModelError::Timecode(TimecodeError::NoDropFrame { .. }))
        ));
        project.timelines[0].rate = Rate {
            num: 30000,
            den: 1001,
        };
        assert!(timeline(&project, "t1", dropping).unwrap().drop_frame);
        assert!(matches!(
            timeline(&project, "t9", Settings::default()),
            Err(FromModelError::NoTimeline(id)) if id == "t9"
        ));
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
                        assert!(of_model.clips.contains(&read));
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
        assert_eq!(media, project.media[0]);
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
            columbina_model::Group::new("k1", "Interview"),
            columbina_model::Group::new("k2", "Empty"),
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
            first.transform.scale = columbina_model::Param::Fixed(1.5);
            first.crop.left = columbina_model::Param::Fixed(0.1);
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
                ("transform", place("V1/c1")),
                ("crop", place("V1/c1")),
                ("composite", place("V1/c1")),
                ("retime_process", place("V1/c1")),
                ("title_style", place("V1/c3")),
                ("fade", place("A1/c7")),
                ("clip_sound", place("A1/c7")),
                ("clip_sound", place("A1/c8")),
            ]
        );
        let reason = |kind: NoteKind| {
            let note = timeline.notes.iter().find(|note| note.kind == kind);
            note.unwrap().reason.as_str()
        };
        assert!(reason(NoteKind::Grade).contains("of 2 nodes"));
        assert!(reason(NoteKind::GroupGrade).contains("Interview"));
        // The groups that the clips are graded in go with the timeline.
        let groups = &timeline.native.as_ref().unwrap()["groups"];
        assert_eq!(groups.as_array().unwrap().len(), 2);
        assert_eq!(groups[0]["id"], "k1");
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
