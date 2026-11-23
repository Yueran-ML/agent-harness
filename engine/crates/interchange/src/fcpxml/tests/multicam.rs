//! Multicam clips written as FCPXML (`mc-clip`, `media` with a `multicam`) and read back.

use columbina_model::shared::shared;
use columbina_model::{
    apply, Angle as ModelAngle, Clip as ModelClip, Multicam as ModelMulticam, Op, Project, Rate,
    SyncBy, Time, Timecode, Timeline as ModelTimeline, Track as ModelTrack,
    TrackKind as ModelTrackKind,
};
use serde_json::Value;

use super::{elements, first, named, names, parsed, said, Node};
use crate::fcpxml::{export, import, OWN};
use crate::from_model::{self, Nesting};
use crate::ir::{self, Content, Item, SourceRange};
use crate::to_model::{self, Beside, Candidate};

/// What a clip of a timeline is, in short: where it begins, how long it lasts, the media that
/// it is cut from, and where it begins in its source.
type Cut = (i64, i64, Option<String>, Option<Time>);

/// What a clip of a multicam clip is, in short: its track, where it begins, how long it lasts,
/// the track of the multicam clip that it is cut from, and where it begins there.
type Angled = (String, i64, i64, Option<String>, Option<Time>);

const PAL: Rate = Rate { num: 25, den: 1 };
/// The ticks of a second of the media of the sample.
const SCALE: u32 = 15360;
/// The ticks of a second of the multicam clip: 1024 to each of its frames.
const NESTED: u32 = 25 * 1024;

/// Frame `frames` of the media of the sample, of 25 a second.
fn media_at(frames: i64) -> Time {
    Time {
        ticks: PAL.ticks_of(frames, SCALE),
        scale: SCALE,
    }
}

/// Frame `frame` of the multicam clip.
fn angles_at(frame: i64) -> Time {
    Time {
        ticks: frame * 1024,
        scale: NESTED,
    }
}

/// The sample project with `wide.mov`, `m2`, beside its media, with a timecode of an hour and a
/// reel of its own; the multicam clip `t2`, "Angles", of two angles of 100 frames each:
/// "Close", on `V1` and `A1`, the media of the sample from its first frame, and "Wide", on `V2`
/// and `A2`, `wide.mov` from its frame 100. On `t1`, from frame 10, the picture of Wide with
/// the sound of Close, from frame 20 of the angles for 30 frames (`n1` and `n2`, linked); then
/// Close, seen and heard, from frame 50 of the angles for 20 frames (`n3` and `n4`, linked).
fn project() -> Project {
    let mut project = Project::sample();
    let mut wide = project.media[0].clone();
    wide.id = "m2".into();
    wide.name = "wide.mov".into();
    wide.path = "C:/media/wide.mov".into();
    wide.facts.timecode = Some(Timecode {
        frame: 90000,
        drop_frame: false,
    });
    wide.facts.reel = Some("B002".into());
    project.media.push(wide);
    let of_media =
        |id: &str, media: &str, from: i64| ModelClip::of_media(id, media, media_at(from), 0, 100);
    let mut angles = ModelTimeline::new("t2", "Angles", PAL);
    angles.tracks = shared(vec![
        ModelTrack::new("V1", ModelTrackKind::Video).with_clips(vec![of_media("a1", "m1", 0)]),
        ModelTrack::new("V2", ModelTrackKind::Video).with_clips(vec![of_media("a2", "m2", 100)]),
        ModelTrack::new("A1", ModelTrackKind::Audio).with_clips(vec![of_media("s1", "m1", 0)]),
        ModelTrack::new("A2", ModelTrackKind::Audio).with_clips(vec![of_media("s2", "m2", 100)]),
    ]);
    let angle = |name: &str, video: &str, audio: &str| ModelAngle {
        name: name.into(),
        video: Some(video.into()),
        audio: Some(audio.into()),
    };
    angles.multicam = Some(ModelMulticam {
        angles: vec![angle("Close", "V1", "A1"), angle("Wide", "V2", "A2")],
        sync: SyncBy::Timecode,
        bin: None,
    });
    project.timelines.push(angles.into());
    let cut = |id: &str, track: &str, first: i64, start: i64, length: i64, link: &str| {
        let mut clip = ModelClip::of_nested(id, "t2", track, angles_at(first), start, length);
        clip.link = Some(link.into());
        clip
    };
    project.timelines[0].tracks = shared(vec![
        ModelTrack::new("V1", ModelTrackKind::Video).with_clips(vec![
            cut("n1", "V2", 20, 10, 30, "l1"),
            cut("n3", "V1", 50, 40, 20, "l2"),
        ]),
        ModelTrack::new("A1", ModelTrackKind::Audio).with_clips(vec![
            cut("n2", "A1", 20, 10, 30, "l1"),
            cut("n4", "A1", 50, 40, 20, "l2"),
        ]),
    ]);
    project.next_id = 100;
    project
}

/// The cut of [`project`] as it is exchanged with its clips of the multicam clip as such.
fn with_multicams() -> ir::Timeline {
    from_model::timeline_with(&project(), "t1", Nesting::Multicam).unwrap()
}

/// The `mc-source`s of an `mc-clip`: the angle and what is taken of it, of each.
fn sources(clip: Node<'_>) -> Vec<(&str, &str)> {
    named(clip, "mc-source")
        .into_iter()
        .map(|source| {
            (
                source.attribute("angleID").unwrap_or(""),
                source.attribute("srcEnable").unwrap_or(""),
            )
        })
        .collect()
}

/// The elements of the file named `name`, in the order of the file.
fn every<'a>(document: &'a roxmltree::Document<'_>, name: &str) -> Vec<Node<'a>> {
    document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == name)
        .collect()
}

#[test]
fn the_project_of_the_tests_is_one_that_the_model_takes() {
    let mut checked = project();
    checked.validate().unwrap();
}

#[test]
fn a_clip_of_a_multicam_clip_is_exchanged_as_one_with_the_multicam_clip_beside_the_timeline() {
    let made = with_multicams();
    let [multicam] = made.multicams.as_slice() else {
        panic!("one multicam clip: {:?}", made.multicams);
    };
    assert_eq!(
        (multicam.id.as_str(), multicam.name.as_str()),
        ("t2", "Angles")
    );
    let angles: Vec<_> = multicam
        .angles
        .iter()
        .map(|angle| {
            (
                angle.id.as_str(),
                angle.name.as_str(),
                angle.video.as_deref(),
                angle.audio.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        angles,
        [
            ("a1", "Close", Some("V1"), Some("A1")),
            ("a2", "Wide", Some("V2"), Some("A2")),
        ]
    );
    // The timeline of the angles, with the media of its clips.
    assert_eq!(multicam.timeline.tracks.len(), 4);
    let media: Vec<&str> = multicam
        .timeline
        .media
        .iter()
        .map(|media| media.id.as_str())
        .collect();
    assert_eq!(media, ["m1", "m2"]);
    // The first clip of picture shows Wide and plays the sound of Close, linked to it, from
    // frame 20 of the angles for 30 frames.
    let Item::Clip(first) = &made.tracks[0].items[1] else {
        panic!("a clip after a gap: {:?}", made.tracks[0].items);
    };
    assert_eq!((first.id.as_str(), first.name.as_str()), ("n1", "Angles"));
    assert_eq!(
        first.content,
        Content::Multicam {
            multicam: "t2".into(),
            range: SourceRange {
                start: angles_at(20),
                duration: angles_at(30),
            },
            video: Some("a2".into()),
            audio: Some("a1".into()),
        }
    );
    // And nothing is said to be laid flat.
    assert!(!made
        .notes
        .iter()
        .any(|note| note.kind == ir::NoteKind::Nested));
}

#[test]
fn a_multicam_clip_is_written_as_an_mc_clip_of_the_media_that_holds_its_angles() {
    let exported = export(&with_multicams());
    let document = parsed(&exported.text);
    let resources = elements(first(&document, "resources"));
    assert_eq!(names(&resources), ["format", "asset", "asset", "media"]);
    let media = resources[3];
    assert_eq!(said(media, &["id", "name"]), ["r4", "Angles"]);
    let multicam = elements(media)[0];
    assert_eq!(multicam.tag_name().name(), "multicam");
    assert_eq!(
        said(multicam, &["format", "tcStart", "tcFormat"]),
        ["r1", "0s", "NDF"]
    );
    let angles = named(multicam, "mc-angle");
    let told: Vec<_> = angles
        .iter()
        .map(|angle| said(*angle, &["name", "angleID"]))
        .collect();
    assert_eq!(told, [["Close", "a1"], ["Wide", "a2"]]);
    // Each angle is a storyline of the clips of its picture, with those of its sound connected
    // below them, as the clips of a timeline are written: Wide shows `wide.mov` from its frame
    // 100, four seconds after the hour that its timecode begins at.
    let wide = elements(angles[1]);
    assert_eq!(names(&wide), ["asset-clip"]);
    let lies = ["ref", "offset", "start", "duration", "srcEnable"];
    assert_eq!(said(wide[0], &lies), ["r3", "0s", "3604s", "4s", "video"]);
    let below = named(wide[0], "spine");
    assert_eq!(said(below[0], &["lane", "offset"]), ["-1", "3604s"]);
    let heard = elements(below[0]);
    assert_eq!(said(heard[0], &lies), ["r3", "0s", "3604s", "4s", "audio"]);
    // The clips of the cut are mc-clips of it, in the time of the angles: the first from frame
    // 20 for 30 frames, the second from frame 50 for 20.
    // The spine of the sequence: the angles of the multicam resource, before it, have their own.
    let spine = elements(spine_of_sequence(&document));
    assert_eq!(names(&spine), ["gap", "mc-clip", "mc-clip"]);
    assert_eq!(
        said(
            spine[1],
            &["ref", "offset", "name", "start", "duration", "srcEnable"]
        ),
        ["r4", "2/5s", "Angles", "4/5s", "6/5s", "video"]
    );
    assert_eq!(
        said(spine[2], &["ref", "offset", "start", "duration"]),
        ["r4", "8/5s", "2s", "4/5s"]
    );
    // What the studio keeps of the timeline is not in a comment, which is said.
    assert!(!exported.text.contains(OWN));
    let kinds: Vec<&str> = exported.notes.iter().map(|note| note.kind.name()).collect();
    assert_eq!(kinds, ["nested"]);
}

#[test]
fn two_clips_of_one_multicam_clip_share_its_one_resource() {
    let text = export(&with_multicams()).text;
    let document = parsed(&text);
    assert_eq!(every(&document, "media").len(), 1);
    assert_eq!(every(&document, "multicam").len(), 1);
    let refs: Vec<&str> = every(&document, "mc-clip")
        .into_iter()
        .map(|clip| clip.attribute("ref").unwrap_or(""))
        .collect();
    assert_eq!(refs, ["r4", "r4", "r4", "r4"]);
}

#[test]
fn the_angles_that_a_clip_is_seen_and_heard_as_are_written() {
    let text = export(&with_multicams()).text;
    let document = parsed(&text);
    // The spine of the sequence: the angles of the multicam resource, before it, have their own.
    let spine = elements(spine_of_sequence(&document));
    // Wide is seen and Close heard; then Close is both.
    assert_eq!(sources(spine[1]), [("a2", "video"), ("a1", "audio")]);
    assert_eq!(sources(spine[2]), [("a1", "all")]);
    // The clips of sound, on the storyline below, play their sound alone, and name the angle
    // of the picture linked to them as well.
    let below = elements(named(spine[0], "spine")[0]);
    assert_eq!(names(&below), ["gap", "mc-clip", "mc-clip"]);
    assert_eq!(below[1].attribute("srcEnable"), Some("audio"));
    assert_eq!(sources(below[1]), [("a2", "video"), ("a1", "audio")]);
    assert_eq!(sources(below[2]), [("a1", "all")]);
}

#[test]
fn laid_flat_a_multicam_clip_is_written_as_it_was_before() {
    let project = project();
    let flat = from_model::timeline(&project, "t1").unwrap();
    // The switch lays it flat by the way that every format did and does.
    assert_eq!(
        from_model::timeline_with(&project, "t1", Nesting::Flatten).unwrap(),
        flat
    );
    assert_eq!(flat.multicams, Vec::<ir::Multicam>::new());
    let text = export(&flat).text;
    assert!(!text.contains("mc-clip") && !text.contains("<multicam"));
    assert!(text.contains(OWN));
    // And it is read back from what the studio kept of it, as before: the file is what the
    // studio writes of that, to the letter.
    let read = import(&text).unwrap();
    assert!(!read
        .notes
        .iter()
        .any(|note| note.reason.contains("was changed")));
    assert_eq!(read.tracks.len(), flat.tracks.len());
    assert_eq!(read.multicams, Vec::<ir::Multicam>::new());
}

#[test]
fn a_project_without_clips_of_multicam_clips_is_written_as_before() {
    let plain = from_model::tests::cut();
    let flat = from_model::timeline(&plain, "t1").unwrap();
    let asked = from_model::timeline_with(&plain, "t1", Nesting::Multicam).unwrap();
    assert_eq!(asked, flat);
    let text = export(&asked).text;
    assert_eq!(text, export(&flat).text);
    assert!(text.contains(OWN));
}

/// The project after `import`: its operations applied in their order, each name of the
/// transaction written as an id, `$clip1` as `id_clip1`, as the engine would give it one.
fn imported(project: &Project, import: &to_model::Import) -> Project {
    fn named(value: &mut Value) {
        match value {
            Value::String(text) if text.starts_with('$') => *text = text.replace('$', "id_"),
            Value::Array(items) => {
                for item in items {
                    named(item);
                }
            }
            Value::Object(fields) => {
                for field in fields.values_mut() {
                    named(field);
                }
            }
            _ => {}
        }
    }
    let mut ops = serde_json::to_value(&import.ops).unwrap();
    named(&mut ops);
    let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
    let mut project = project.clone();
    for op in ops {
        apply(&mut project, op).unwrap();
    }
    project
}

/// The clips of the track `id` of `timeline`, in short.
fn cuts(timeline: &ModelTimeline, id: &str) -> Vec<Cut> {
    timeline
        .tracks
        .iter()
        .filter(|track| track.id == id)
        .flat_map(|track| &track.clips)
        .map(|clip| {
            (
                clip.start,
                clip.length,
                clip.media().cloned(),
                clip.source_in(),
            )
        })
        .collect()
}

/// The clips of `timeline` that are cut from the multicam clip `from`, in short.
fn angled(timeline: &ModelTimeline, from: &str) -> Vec<Angled> {
    let mut found = vec![];
    for track in &timeline.tracks {
        for clip in &track.clips {
            let Some((other, inner)) = clip.nested() else {
                continue;
            };
            if other == from {
                found.push((
                    track.id.clone(),
                    clip.start,
                    clip.length,
                    Some(inner.clone()),
                    clip.source_in(),
                ));
            }
        }
    }
    found
}

#[test]
fn a_multicam_clip_written_and_read_back_has_its_angles_and_its_clips_where_they_were() {
    let project = project();
    let text = export(&with_multicams()).text;
    let read = import(&text).unwrap();
    // Read by its elements: the multicam clip of the file, with its two angles.
    let [multicam] = read.multicams.as_slice() else {
        panic!("one multicam clip: {:?}", read.multicams);
    };
    assert_eq!(multicam.name, "Angles");
    let candidates: Vec<Candidate> = project
        .media
        .iter()
        .map(|media| Candidate::of(columbina_model::Media::clone(media)))
        .collect();
    let made = to_model::import(&read, &candidates, &[]).unwrap();
    // The media is the project's: the multicam clip is added first, then the timeline that is
    // cut from it, in one transaction, and nothing is left out.
    let added: Vec<&str> = made
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::AddTimeline { timeline, .. } => Some(timeline.id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(added, ["$multicam1", to_model::TIMELINE]);
    assert_eq!(made.beside, Beside::default());
    let now = imported(&project, &made);
    let [_, was, angles, cut] = now.timelines.as_slice() else {
        panic!("four timelines");
    };
    // The multicam clip has the angles that it had, each with its tracks and their clips.
    let table = angles.multicam.as_ref().unwrap();
    let told: Vec<_> = table
        .angles
        .iter()
        .map(|angle| {
            (
                angle.name.as_str(),
                angle.video.as_deref(),
                angle.audio.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            ("Close", Some("V1"), Some("A1")),
            ("Wide", Some("V2"), Some("A2")),
        ]
    );
    assert_eq!(angles.name, "Angles");
    assert_eq!(angles.rate, PAL);
    for id in ["V1", "V2", "A1", "A2"] {
        assert_eq!(cuts(angles, id), cuts(was, id), "{id}");
    }
    // The cut has its clips of it where they were, each of the track of the angle that it
    // showed or played, from the same frame of the angles.
    let at = |track: &str, start: i64, length: i64, inner: &str, first: i64| {
        (
            track.to_owned(),
            start,
            length,
            Some(inner.to_owned()),
            Some(angles_at(first)),
        )
    };
    assert_eq!(
        angled(cut, &angles.id),
        [
            at("V1", 10, 30, "V2", 20),
            at("V1", 40, 20, "V1", 50),
            at("A1", 10, 30, "A1", 20),
            at("A1", 40, 20, "A1", 50),
        ]
    );
    assert_eq!(angled(cut, &angles.id), angled(&project.timelines[0], "t2"));
}

/// The spine of the sequence of `document`, not one of the angles of a multicam resource.
fn spine_of_sequence<'a>(document: &'a roxmltree::Document<'_>) -> Node<'a> {
    let sequence = first(document, "sequence");
    sequence
        .children()
        .find(|node| node.is_element() && node.tag_name().name() == "spine")
        .unwrap()
}
