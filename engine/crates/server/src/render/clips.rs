//! An export of each clip as a file of its own (`mode: "clips"`, the Individual Clips of
//! `DaVinci Resolve`'s Deliver page): which clips, what each film shows and how it is named.
//!
//! Each film is rendered as any film is, of a project of its own made of the snapshot: the
//! timeline with that clip alone on its track, without the transitions of the track, without
//! the other tracks of picture and the subtitles, and with the sound of the clips that are
//! linked with it alone. So a film has the clip as its track shows it (its source, its
//! composition, its stabilizer, its transform, its crop, its opacity and fades, its grade and
//! its group's), the timeline's grade and the output transform over it, and the sound of its
//! own linked clips through the tracks and the buses of the timeline; and nothing of what lies
//! on other tracks, of a transition into a neighbour, or of the subtitles.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clavilux_model::footage::footage;
use clavilux_model::{Clip, Project, Rate, Time, TrackKind};
use serde::Deserialize;
use serde_json::json;

use crate::rpc::Fault;

/// The `clips` of `render.start`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ClipsRequest {
    /// The tracks of picture whose clips are rendered; the lowest where it is left out.
    #[serde(default)]
    tracks: Option<Vec<String>>,
    /// The frames that each film has before the first frame of its clip and after its last,
    /// where the source of the clip has them; none where it is left out.
    #[serde(default)]
    handles: Option<u32>,
    /// What each file is named, without its extension; `{stem}_{index}` where it is left out.
    #[serde(default)]
    name: Option<String>,
}

/// The most frames of handles at each end of a clip, and the most clips of an export.
const MOST_HANDLES: u32 = 1000;
const MOST_CLIPS: usize = 4096;

/// The name of the files where none is asked for: that of the file named, and their number.
const NAME: &str = "{stem}_{index}";

/// The film of a clip: the project that shows that clip alone, the frames of its timeline that
/// are rendered (the clip, with its handles), the file, and the clip.
pub(super) struct Film {
    pub(super) project: Arc<Project>,
    pub(super) range: Range<i64>,
    pub(super) path: PathBuf,
    pub(super) clip: String,
}

/// A refusal of `mode` or `clips` of `render.start`.
pub(super) fn refused(message: impl Into<String>) -> Fault {
    Fault::params(message).with_data(json!({"reason": "clips"}))
}

/// The films of the clips of timeline `timeline` of `project` that `range` reaches, as
/// `request` asks: the clips that are on of the tracks named (of the lowest track of picture
/// where none is), in the order of their start and then of their tracks, each whole (a clip is
/// never rendered in part), each named after `path`, in its folder and with its extension.
///
/// # Errors
/// A track that is no track of picture of the timeline, or named twice; more handles than
/// 1000; a name that is empty, has a part that is none of `{stem}`, `{index}`, `{clip}`,
/// `{reel}` and `{track}`, or names a folder; no clip in the range, or more than 4096
/// (`-32602`, `{"reason": "clips"}`).
pub(super) fn films(
    project: &Project,
    timeline: usize,
    range: &Range<i64>,
    path: &Path,
    request: Option<ClipsRequest>,
) -> Result<Vec<Film>, Fault> {
    let request = request.unwrap_or_default();
    let whole = &project.timelines[timeline];
    let pictured = |id: &String| {
        whole
            .tracks
            .iter()
            .any(|track| track.kind == TrackKind::Video && track.id == *id)
    };
    let tracks: Vec<String> = match request.tracks {
        Some(tracks) => {
            for (at, id) in tracks.iter().enumerate() {
                if !pictured(id) || tracks[..at].contains(id) {
                    return Err(refused(format!(
                        "clips: track {id} is not a track of picture of the timeline, or is \
                         named twice"
                    )));
                }
            }
            tracks
        }
        None => whole
            .tracks
            .iter()
            .find(|track| track.kind == TrackKind::Video)
            .map(|track| track.id.clone())
            .into_iter()
            .collect(),
    };
    let handles = request.handles.unwrap_or(0);
    if handles > MOST_HANDLES {
        return Err(refused(format!(
            "clips: handles of 0 to {MOST_HANDLES} frames"
        )));
    }
    let pattern = request.name.as_deref().unwrap_or(NAME);
    // The clips, in the order of their start, and of their tracks where they start together.
    let mut chosen: Vec<(usize, &str, &Clip)> = Vec::new();
    for (order, id) in tracks.iter().enumerate() {
        let Some(track) = whole.tracks.iter().find(|track| track.id == *id) else {
            continue;
        };
        for clip in &track.clips {
            if clip.enabled && clip.start < range.end && clip.end() > range.start {
                chosen.push((order, id.as_str(), &**clip));
            }
        }
    }
    chosen.sort_by_key(|(order, _, clip)| (clip.start, *order));
    if chosen.is_empty() || chosen.len() > MOST_CLIPS {
        return Err(refused(format!(
            "clips: the range reaches {} clips of the tracks rendered; 1 to {MOST_CLIPS} are \
             rendered",
            chosen.len()
        )));
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let mut taken = BTreeSet::new();
    let mut made = Vec::with_capacity(chosen.len());
    for (index, (_, track, clip)) in chosen.into_iter().enumerate() {
        let label = named(pattern, &stem, index + 1, track, clip, project, timeline)?;
        // Told apart, whatever the case of their letters, as the names of subtitles are.
        let mut name = label.clone();
        let mut suffix = 2;
        while !taken.insert(name.to_lowercase()) {
            name = format!("{label}-{suffix}");
            suffix += 1;
        }
        let (alone, shown) = solo(project, timeline, track, clip, i64::from(handles));
        made.push(Film {
            project: Arc::new(alone),
            range: shown,
            path: path.with_file_name(format!("{name}.{extension}")),
            clip: clip.id.clone(),
        });
    }
    Ok(made)
}

/// The name of the file of the clip numbered `index` (from 1), without its extension, as
/// `pattern` says: `{stem}` is the name of the file that the export names, `{index}` the number
/// of the clip in three digits at the least, `{clip}` the name of the clip, `{reel}` the name
/// of its reel and `{track}` its track; what else it holds is written as it is. Made safe for
/// a name of a file, as the names of subtitles are, and `clip` where nothing is left.
fn named(
    pattern: &str,
    stem: &str,
    index: usize,
    track: &str,
    clip: &Clip,
    project: &Project,
    timeline: usize,
) -> Result<String, Fault> {
    let mut name = String::new();
    let mut rest = pattern;
    while let Some(at) = rest.find('{') {
        name.push_str(&rest[..at]);
        let Some(end) = rest[at..].find('}') else {
            return Err(refused("clips: a part of the name is closed by }"));
        };
        match &rest[at + 1..at + end] {
            "stem" => name.push_str(stem),
            "index" => write!(name, "{index:03}").expect("writing a String"),
            "clip" => {
                let own = &project.timelines[timeline];
                name.push_str(
                    &super::burn::clip_name(project, own, &clip.id, 0).unwrap_or_default(),
                );
            }
            "reel" => name.push_str(&reel_name(project, clip).unwrap_or_default()),
            "track" => name.push_str(track),
            other => {
                return Err(refused(format!(
                    "clips: {{{other}}} is no part of a name; a name is made of {{stem}}, \
                     {{index}}, {{clip}}, {{reel}} and {{track}}"
                )));
            }
        }
        rest = &rest[at + end + 1..];
    }
    name.push_str(rest);
    if pattern.is_empty() || pattern.contains(['/', '\\']) {
        return Err(refused(
            "clips: the name of the files is not empty and names no folder",
        ));
    }
    Ok(safe_name(&name))
}

/// `name` as the name of a file in any folder, on any system: the letters of every script are
/// kept, and each control character and each that Windows refuses in a name (`<>:"/\|?*`) is
/// `_`. It is of 120 characters at most, and neither begins nor ends with a dot or a space; one
/// that is left empty is `clip`. So it leads out of no folder.
pub(crate) fn safe_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .take(120)
        .map(|ch| {
            if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let safe = safe.trim_matches(['.', ' ']);
    if safe.is_empty() {
        "clip".to_owned()
    } else {
        safe.to_owned()
    }
}

/// The name of the reel of the source of `clip`, as a file is named after it: what its media
/// says (`facts.reel`); none of media that says none, and of a title or a colour.
fn reel_name(project: &Project, clip: &Clip) -> Option<String> {
    let media = clip.media()?;
    let found = project.media.iter().find(|item| item.id == *media)?;
    found.facts.reel.clone().filter(|reel| !reel.is_empty())
}

/// How many whole frames of `rate` the time `time` holds.
fn frames_in(time: Time, rate: Rate) -> i64 {
    let above = i128::from(time.ticks) * i128::from(rate.num);
    let below = i128::from(time.scale) * i128::from(rate.den);
    i64::try_from(above.div_euclid(below.max(1))).unwrap_or(0)
}

/// How many frames of handles `clip` can have before its first frame and after its last, of
/// `handles` asked for at each end, at `rate` frames a second: as many as its source has
/// before the place that the clip begins at and after the place that it ends at, and no more
/// before it than the timeline has frames. None of a clip that is not of media (a title and a
/// colour have no more than they show), and none of one that is retimed (whose speed is not
/// that of its source, that plays backwards, or that has speed points), whose source the
/// frames about it do not follow.
fn handles_of(clip: &Clip, project: &Project, rate: Rate, handles: i64) -> (i64, i64) {
    let (Some(source_in), Some(footage)) = (clip.source_in(), footage(project, clip)) else {
        return (0, 0);
    };
    let retimed = clip.speed.num != clip.speed.den || clip.reverse || clip.retime.is_some();
    if retimed || handles <= 0 {
        return (0, 0);
    }
    let before = frames_in(source_in, rate);
    // A frame less than the source says that it has: its last may be cut short.
    let after = frames_in(footage.duration, rate) - before - clip.length - 1;
    (
        handles.min(before).min(clip.start).max(0),
        handles.min(after).max(0),
    )
}

/// Make `clip` begin `front` frames earlier and end `back` frames later, in its source too:
/// whatever it is cut from, it begins as much earlier in it as it begins on the timeline. A
/// clip that is cut from nothing, a title or a colour, begins nowhere.
fn lengthen(clip: &mut Clip, rate: Rate, front: i64, back: i64) {
    if let Some(source_in) = clip.source_in_mut() {
        let ticks = i128::from(front) * i128::from(source_in.scale) * i128::from(rate.den)
            / i128::from(rate.num.max(1));
        source_in.ticks -= i64::try_from(ticks).unwrap_or(0);
    }
    clip.start -= front;
    clip.length += front + back;
}

/// The project that shows `clip` of track `track` of timeline `timeline` alone, and the frames
/// of that timeline that its film is: the clip, with `handles` frames before and after it
/// where it can have them ([`handles_of`]). The track of the clip is on and holds that clip
/// alone, without its transitions; the other tracks of picture hold nothing; the tracks of
/// sound hold the clips that are linked with the clip, lengthened as it is where they can be;
/// and the tracks of subtitles hold no cue.
fn solo(
    project: &Project,
    timeline: usize,
    track: &str,
    clip: &Clip,
    handles: i64,
) -> (Project, Range<i64>) {
    let mut alone = project.clone();
    let rate = alone.timelines[timeline].rate;
    let (front, back) = handles_of(clip, project, rate, handles);
    for each in &mut alone.timelines[timeline].tracks {
        each.transitions.clear();
        match each.kind {
            TrackKind::Video => {
                let own = each.id == track;
                each.clips.retain(|other| own && other.id == clip.id);
                if own {
                    each.enabled = true;
                }
                for other in &mut each.clips {
                    lengthen(other, rate, front, back);
                }
            }
            TrackKind::Audio => {
                each.clips
                    .retain(|other| clip.link.is_some() && other.link == clip.link);
                for other in &mut each.clips {
                    let (before, after) = handles_of(other, project, rate, handles);
                    let before = if other.start <= clip.start {
                        front.min(before)
                    } else {
                        0
                    };
                    let after = if other.end() >= clip.end() {
                        back.min(after)
                    } else {
                        0
                    };
                    lengthen(other, rate, before, after);
                }
            }
            TrackKind::Subtitle => each.cues.clear(),
        }
    }
    (alone, clip.start - front..clip.end() + back)
}

#[cfg(test)]
mod tests {
    use clavilux_model::{Source, Track};

    use super::*;

    /// The sample project, with a second clip of its media after the first on its track of
    /// picture, a second track of picture with a colour over both, and the range of all.
    fn project() -> (Project, Range<i64>) {
        let mut project = Project::sample();
        let timeline = &mut project.timelines[0];
        let at = timeline
            .tracks
            .iter()
            .position(|track| track.kind == TrackKind::Video)
            .unwrap();
        let first = timeline.tracks[at].clips[0].clone();
        let mut second = first.clone();
        second.id = "second".into();
        second.start = first.end();
        second.link = None;
        timeline.tracks[at].clips.push(second);
        let mut over = Track::new("V9", TrackKind::Video);
        let colour = Source::Color {
            color: clavilux_model::Rgba([10, 20, 30, 255]),
        };
        over.clips = clavilux_model::shared::shared(vec![Clip::new(
            "colour",
            colour,
            first.start,
            first.length,
        )]);
        timeline.tracks.push(over.into());
        let range = 0..clavilux_model::resolve::duration(&project.timelines[0]);
        (project, range)
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "a request as a plan takes it, which may be none"
    )]
    fn request(asked: serde_json::Value) -> Option<ClipsRequest> {
        Some(serde_json::from_value(asked).unwrap())
    }

    #[test]
    fn each_clip_of_the_tracks_rendered_is_a_film_of_itself_alone() {
        let (project, range) = project();
        let timeline = &project.timelines[0];
        let track = timeline
            .tracks
            .iter()
            .find(|track| track.kind == TrackKind::Video)
            .unwrap();
        let path = Path::new("C:/out/Cut.mov");
        // Left to itself: the clips of the lowest track of picture, in their order.
        let made = films(&project, 0, &range, path, None).unwrap();
        let ids: Vec<&str> = made.iter().map(|film| film.clip.as_str()).collect();
        let own: Vec<&str> = track.clips.iter().map(|clip| clip.id.as_str()).collect();
        assert_eq!(ids, own);
        let names: Vec<&Path> = made.iter().map(|film| film.path.as_path()).collect();
        assert_eq!(names[0], Path::new("C:/out/Cut_001.mov"));
        assert_eq!(names[1], Path::new("C:/out/Cut_002.mov"));
        for (film, clip) in made.iter().zip(&track.clips) {
            // The clip, whole; and of its timeline, its own track with it alone, no clip of
            // another track of picture, no transition, no cue, and of the sound the clips
            // linked with it alone.
            assert_eq!(film.range, clip.start..clip.end());
            let alone = &film.project.timelines[0];
            for each in &alone.tracks {
                assert!(each.transitions.is_empty() && each.cues.is_empty());
                match each.kind {
                    TrackKind::Video if each.id == track.id => {
                        assert_eq!(each.clips.len(), 1);
                        assert_eq!(each.clips[0], *clip);
                    }
                    TrackKind::Video => assert_eq!(
                        each.clips,
                        [] as [clavilux_model::Shared<clavilux_model::Clip>; 0]
                    ),
                    _ => assert!(each
                        .clips
                        .iter()
                        .all(|other| clip.link.is_some() && other.link == clip.link)),
                }
            }
        }
        // Both tracks of picture: the colour of the upper one too, after the clip that it
        // starts with (the tracks in the order they are named).
        let both = request(json!({"tracks": [track.id, "V9"], "name": "{track}-{clip}"}));
        let made = films(&project, 0, &range, path, both).unwrap();
        assert_eq!(made.len(), track.clips.len() + 1);
        assert_eq!(made[1].clip, "colour");
        // A colour has no name: the track alone is left of its name, without the dash.
        assert_eq!(made[1].path, Path::new("C:/out/V9-.mov"));
        // A range that reaches a clip renders the whole of it, and no other.
        let within = track.clips[1].start + 1..track.clips[1].start + 2;
        let made = films(&project, 0, &within, path, None).unwrap();
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].range, track.clips[1].start..track.clips[1].end());
        // What cannot be.
        for asked in [
            json!({"tracks": ["A1"]}),
            json!({"tracks": [track.id, track.id]}),
            json!({"tracks": []}),
            json!({"handles": 1001}),
            json!({"name": ""}),
            json!({"name": "{take}"}),
            json!({"name": "{clip"}),
            json!({"name": "a/{index}"}),
        ] {
            let fault = films(&project, 0, &range, path, request(asked.clone()))
                .err()
                .unwrap_or_else(|| panic!("{asked} is taken"));
            assert_eq!(fault.data.unwrap()["reason"], "clips", "{asked}");
        }
        assert!(serde_json::from_value::<ClipsRequest>(json!({"track": "V1"})).is_err());
    }

    #[test]
    fn files_are_named_by_their_pattern_made_safe_and_told_apart() {
        let (project, range) = project();
        let path = Path::new("C:/out/Cut.mxf");
        let names = |name: &str| -> Vec<String> {
            films(&project, 0, &range, path, request(json!({"name": name})))
                .unwrap()
                .iter()
                .map(|film| {
                    film.path
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect()
        };
        assert_eq!(names("{stem}_{index}"), ["Cut_001.mxf", "Cut_002.mxf"]);
        // The same name for both: told apart by a number.
        assert_eq!(names("shot"), ["shot.mxf", "shot-2.mxf"]);
        // What a name of a file cannot hold is an underscore, and its ends are trimmed.
        assert_eq!(names(" a:b*{index}. "), ["a_b_001.mxf", "a_b_002.mxf"]);
        // The reel is absent in this model, and a name of nothing is `clip`.
        assert_eq!(names("{reel}"), ["clip.mxf", "clip-2.mxf"]);
    }

    #[test]
    fn handles_are_the_frames_that_the_source_has_about_the_clip() {
        let (mut project, _) = project();
        let rate = project.timelines[0].rate;
        let at = project.timelines[0]
            .tracks
            .iter()
            .position(|track| track.kind == TrackKind::Video)
            .unwrap();
        // The clip begins 10 frames into its source, 20 frames into the timeline.
        let clip = {
            let clip = &mut project.timelines[0].tracks[at].clips[0];
            clip.start = 20;
            if let Source::Media { source_in, .. } = &mut clip.source {
                source_in.ticks =
                    10 * i64::from(source_in.scale) * i64::from(rate.den) / i64::from(rate.num);
            }
            clip.clone()
        };
        let source = frames_in(project.media[0].facts.duration, rate);
        let (front, back) = handles_of(&clip, &project, rate, 1000);
        assert_eq!(front, 10);
        assert_eq!(back, (source - 10 - clip.length - 1).max(0));
        assert_eq!(handles_of(&clip, &project, rate, 4).0, 4);
        assert_eq!(handles_of(&clip, &project, rate, 0), (0, 0));
        // A clip that is retimed has none, nor has a colour.
        let mut fast = clip.clone();
        fast.speed.num = 2 * fast.speed.den;
        assert_eq!(handles_of(&fast, &project, rate, 8), (0, 0));
        let mut back_to_front = clip.clone();
        back_to_front.reverse = true;
        assert_eq!(handles_of(&back_to_front, &project, rate, 8), (0, 0));
        // The film: the clip with its handles, begun as much earlier in its source.
        let track = project.timelines[0].tracks[at].id.clone();
        let (alone, shown) = solo(&project, 0, &track, &clip, 4);
        let back = 4_i64.min((source - 10 - clip.length - 1).max(0));
        assert_eq!(shown, 16..clip.end() + back);
        let longer = &alone.timelines[0].tracks[at].clips[0];
        assert_eq!((longer.start, longer.length), (16, clip.length + 4 + back));
        assert_eq!(
            frames_in(
                match &longer.source {
                    Source::Media { source_in, .. } => *source_in,
                    _ => panic!("media"),
                },
                rate
            ),
            6
        );
    }

    #[test]
    fn a_clip_made_longer_begins_as_much_earlier_in_whatever_it_is_cut_from() {
        let rate = Rate { num: 25, den: 1 };
        let begins = Time {
            ticks: 15360,
            scale: 15360,
        };
        // 4 frames of 25 a second, in ticks of 1/15360 of a second, rounded down.
        let earlier = 15360 - 4 * 15360 / 25;
        let mut of_media = Clip::of_media("c1", "m1", begins, 20, 10);
        let mut of_track = Clip::of_nested("c2", "t2", "V1", begins, 20, 10);
        for clip in [&mut of_media, &mut of_track] {
            lengthen(clip, rate, 4, 2);
            assert_eq!((clip.start, clip.length), (16, 16));
            assert_eq!(clip.source_in().map(|time| time.ticks), Some(earlier));
        }
        // A colour begins nowhere, and is made longer on the timeline alone.
        let colour = Source::Color {
            color: clavilux_model::Rgba([0, 0, 0, 255]),
        };
        let mut drawn = Clip::new("c3", colour, 20, 10);
        lengthen(&mut drawn, rate, 4, 2);
        assert_eq!((drawn.start, drawn.length), (16, 16));
        assert_eq!(drawn.source_in(), None);
        // The timeline that this clip is cut from is not in the project: it has no handles,
        // so it is not made longer.
        let project = Project::sample();
        assert_eq!(handles_of(&of_track, &project, rate, 8), (0, 0));
    }
}
