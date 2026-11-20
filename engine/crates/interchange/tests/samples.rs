//! The readers of OTIO and of EDLs, on files of the `OpenTimelineIO` project: the test data of
//! its SVG adapter and of its CMX 3600 adapter, kept in `tests/samples` as they were taken
//! (see the `NOTICE` there). They are data: nothing of them is run.
//!
//! Every sample is read without a failure, and what a reader makes of several is told by
//! hand.

use columbina_interchange::edl::{self, EdlError, Options};
use columbina_interchange::ir::{Content, Item, Note, Timeline, Timing, Track, TrackKind};
use columbina_interchange::otio;
use columbina_model::retime::SignedSpeed;
use columbina_model::{Rate, Time};

/// The samples of OTIO: of the SVG adapter, and the one of the CMX 3600 adapter.
const OTIO: [(&str, &str); 5] = [
    ("simple_cut.otio", include_str!("samples/simple_cut.otio")),
    ("transition.otio", include_str!("samples/transition.otio")),
    (
        "multiple_track.otio",
        include_str!("samples/multiple_track.otio"),
    ),
    (
        "media_ref_handling.otio",
        include_str!("samples/media_ref_handling.otio"),
    ),
    ("enabled.otio", include_str!("samples/enabled.otio")),
];

/// The samples of EDLs, of the CMX 3600 adapter, each with the frames a second that it is
/// read at: 24, which the adapter reads them at, but for the one that says 25.
const EDL: [(&str, u32, &str); 10] = [
    ("25fps.edl", 25, include_str!("samples/25fps.edl")),
    (
        "avid_example.edl",
        24,
        include_str!("samples/avid_example.edl"),
    ),
    ("cdl.edl", 24, include_str!("samples/cdl.edl")),
    (
        "dissolve_test.edl",
        24,
        include_str!("samples/dissolve_test.edl"),
    ),
    ("gap_test.edl", 24, include_str!("samples/gap_test.edl")),
    (
        "multi_audio.edl",
        24,
        include_str!("samples/multi_audio.edl"),
    ),
    (
        "nucoda_example.edl",
        24,
        include_str!("samples/nucoda_example.edl"),
    ),
    (
        "premiere_example.edl",
        24,
        include_str!("samples/premiere_example.edl"),
    ),
    (
        "speed_effects_small.edl",
        24,
        include_str!("samples/speed_effects_small.edl"),
    ),
    ("wipe_test.edl", 24, include_str!("samples/wipe_test.edl")),
];

fn sample(name: &str) -> Timeline {
    let (_, text) = OTIO.iter().find(|(sample, _)| *sample == name).unwrap();
    otio::import(text).unwrap()
}

fn list(name: &str) -> edl::Read {
    let (_, rate, text) = EDL.iter().find(|(sample, _, _)| *sample == name).unwrap();
    let options = Options {
        rate: Rate { num: *rate, den: 1 },
        start: None,
    };
    edl::import(text, &options).unwrap()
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

/// The clips of a timeline, in the order of its tracks: each its name, the name of its media,
/// and the frames of 24 a second (25 where `scale` is) that it begins at in it and shows.
fn clips(timeline: &Timeline, scale: u32) -> Vec<(String, String, i64, i64)> {
    let media = |id: &str| timeline.media.iter().find(|media| media.id == id).unwrap();
    timeline
        .tracks
        .iter()
        .flat_map(|track| &track.items)
        .filter_map(|item| match item {
            Item::Clip(clip) => Some(clip),
            _ => None,
        })
        .map(|clip| match &clip.content {
            Content::Media { media: id, range } => {
                assert_eq!((range.start.scale, range.duration.scale), (scale, scale));
                (
                    clip.name.clone(),
                    media(id).name.clone(),
                    range.start.ticks,
                    range.duration.ticks,
                )
            }
            other => panic!("{} is not cut from media: {other:?}", clip.name),
        })
        .collect()
}

fn kinds(timeline: &Timeline) -> Vec<&'static str> {
    timeline.notes.iter().map(|note| note.kind.name()).collect()
}

fn of(name: &str, media: &str, from: i64, shown: i64) -> (String, String, i64, i64) {
    (name.to_owned(), media.to_owned(), from, shown)
}

#[test]
fn every_sample_is_read_without_a_failure() {
    for (name, text) in OTIO {
        let timeline = otio::import(text).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(!timeline.tracks.is_empty(), "{name}");
        // And what was read is written and read again as it was.
        let again = otio::import(&otio::export(&timeline).text).unwrap();
        let without_notes = |timeline: &Timeline| Timeline {
            notes: vec![],
            ..timeline.clone()
        };
        assert_eq!(without_notes(&again), without_notes(&timeline), "{name}");
    }
    for (name, rate, text) in EDL {
        let options = Options {
            rate: Rate { num: rate, den: 1 },
            start: None,
        };
        let read = edl::import(text, &options).unwrap_or_else(|error| panic!("{name}: {error}"));
        let clips = read.timeline.tracks.iter().flat_map(|track| &track.items);
        assert!(clips.count() > 0, "{name}");
    }
}

#[test]
fn a_simple_cut_is_four_clips_of_four_files() {
    let timeline = sample("simple_cut.otio");
    assert_eq!(timeline.name, "Figure 1 - Simple Cut List");
    assert_eq!(
        (timeline.rate, timeline.start),
        (Rate { num: 24, den: 1 }, 0)
    );
    let [track] = timeline.tracks.as_slice() else {
        panic!("one track");
    };
    assert_eq!(
        (track.id.as_str(), track.name.as_str(), track.kind),
        ("V1", "Track-001", TrackKind::Video)
    );
    assert_eq!(
        row(track),
        ["clip c1 3", "clip c2 6", "clip c3 4", "clip c4 6"]
    );
    // The last has no range of its own: it shows all of its media, which begins at its frame
    // 100.
    assert_eq!(
        clips(&timeline, 24),
        [
            of("Clip-001", "Media-001", 3, 3),
            of("Clip-002", "Media-002", 2, 6),
            of("Clip-003", "Media-003", 0, 4),
            of("Clip-004", "Media-004", 0, 6),
        ]
    );
    let media: Vec<_> = timeline
        .media
        .iter()
        .map(|m| (m.path.as_str(), m.start, m.duration, m.offline))
        .collect();
    let frames = |ticks: i64| Some(Time { ticks, scale: 24 });
    assert_eq!(
        media,
        [
            ("/folder/titles.mov", Some(0), frames(8), false),
            ("/folder/wind-up.mov", Some(0), frames(8), false),
            ("/folder/punchline.mov", Some(0), frames(8), false),
            ("/folder/credits.mov", Some(100), frames(6), false),
        ]
    );
    // A clip named otherwise than its media has a name of its own.
    let Item::Clip(first) = &track.items[0] else {
        panic!("a clip");
    };
    assert_eq!(first.own_name.as_deref(), Some("Clip-001"));
    assert!(timeline.notes.is_empty() && timeline.markers.is_empty());
}

#[test]
fn a_transition_lies_about_its_cut_by_its_offsets() {
    let timeline = sample("transition.otio");
    let [track] = timeline.tracks.as_slice() else {
        panic!("one track");
    };
    // A track with no name is named by its id.
    assert_eq!((track.id.as_str(), track.name.as_str()), ("V1", "V1"));
    assert_eq!(
        row(track),
        [
            "clip c1 3",
            "clip c2 6",
            "transition x1 2+3",
            "clip c3 4",
            "clip c4 6",
        ]
    );
    // The third begins at frame 3 of a source whose media begins at its frame 1.
    assert_eq!(clips(&timeline, 24)[2], of("Clip-003", "Media-003", 2, 4));
    assert_eq!(timeline.media[2].start, Some(1));
    assert_eq!(timeline.notes, Vec::<Note>::new());
}

#[test]
fn tracks_are_read_from_the_lowest_up_with_their_gaps_and_the_range_that_they_show() {
    let timeline = sample("multiple_track.otio");
    let ids: Vec<_> = timeline
        .tracks
        .iter()
        .map(|track| track.id.as_str())
        .collect();
    assert_eq!(ids, ["V1", "V2", "V3"]);
    assert_eq!(
        row(&timeline.tracks[0]),
        ["clip c1 3", "clip c2 6", "gap 4", "clip c3 6"]
    );
    assert_eq!(row(&timeline.tracks[1]), ["gap 7", "clip c4 9"]);
    // The third track shows itself from seven frames before its first: a gap of seven.
    assert_eq!(row(&timeline.tracks[2]), ["gap 7", "clip c5 9"]);
    // Two clips of one file are of one media, named as its reference names it.
    let names: Vec<_> = timeline.media.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        names,
        ["triangle.mp4", "Media-002", "Media-004", "Media-003"]
    );
    assert_eq!(
        clips(&timeline, 24)[3..],
        [
            of("Clip-003", "Media-003", 0, 9),
            of("Clip-005", "Media-003", 0, 9),
        ]
    );
}

#[test]
fn a_sequence_of_images_and_a_missing_reference_are_media_that_is_offline() {
    let timeline = sample("media_ref_handling.otio");
    assert_eq!(
        row(&timeline.tracks[0]),
        ["clip c1 3", "clip c2 6", "clip c3 4", "clip c4 6"]
    );
    let media: Vec<_> = timeline
        .media
        .iter()
        .map(|m| (m.path.as_str(), m.offline))
        .collect();
    assert_eq!(
        media,
        [
            ("/show/seq/shot/rndr/show_shot..exr", true),
            ("/show/seq/shot/fx/fx_shot.exr", true),
            ("/folder/punchline.mov", false),
            ("/folder/credits.mov", false),
        ]
    );
    assert_eq!(kinds(&timeline), ["offline", "offline"]);
    // A reference that is missing has no file: its media is named by its clip.
    let timeline = sample("enabled.otio");
    assert_eq!(row(&timeline.tracks[0]), ["clip c1 3", "clip c2 3"]);
    assert_eq!(row(&timeline.tracks[1]), ["gap 3", "clip c3 3"]);
    let media: Vec<_> = timeline
        .media
        .iter()
        .map(|m| (m.name.as_str(), m.path.as_str(), m.offline))
        .collect();
    assert_eq!(
        media,
        [
            ("Clip-001", "", true),
            ("Clip-002", "", true),
            ("Clip-003", "", true),
        ]
    );
    assert_eq!(timeline.notes, Vec::<Note>::new());
}

#[test]
fn a_dissolve_and_a_wipe_of_an_edl_begin_at_their_cut() {
    for (name, wipe) in [("dissolve_test.edl", false), ("wipe_test.edl", true)] {
        let read = list(name);
        let timeline = &read.timeline;
        assert_eq!(timeline.start, 86400, "{name}");
        assert_eq!(
            row(&timeline.tracks[0]),
            ["clip c1 9", "transition x1 0+10", "clip c2 10", "clip c3 1"],
            "{name}"
        );
        // 01:00:04:05 and 01:00:08:08 of the reel TST, whose media is counted from
        // 00:00:00:00.
        assert_eq!(
            clips(timeline, 24),
            [
                of("clip_A", "clip_A", 86501, 9),
                of("clip_B", "clip_B", 86600, 10),
                of("clip_B", "clip_B", 86610, 1),
            ],
            "{name}"
        );
        assert!(timeline
            .media
            .iter()
            .all(|m| m.reel.as_deref() == Some("TST")));
        assert_eq!(
            kinds(timeline),
            if wipe { vec!["transition"] } else { vec![] }
        );
    }
}

#[test]
fn the_speed_of_an_event_is_its_m2() {
    let read = list("speed_effects_small.edl");
    let timeline = &read.timeline;
    assert_eq!(timeline.name, "Speed_Effects_Test_2018.02.13");
    assert_eq!(
        row(&timeline.tracks[0]),
        [
            "clip c1 126",
            "gap 12114",
            "clip c2 17",
            "clip c3 1",
            "clip c4 18",
            "gap 4324",
            "clip c5 36",
        ]
    );
    let timings: Vec<Timing> = timeline.tracks[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Clip(clip) => Some(clip.timing.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        timings,
        [
            Timing::AS_SOURCE,
            Timing::Freeze,
            Timing::Freeze,
            Timing::AS_SOURCE,
            // 47.6 frames a second of 24.
            Timing::Constant(SignedSpeed {
                num: 1983,
                den: 1000
            }),
        ]
    );
    let shown = clips(timeline, 24);
    assert_eq!(
        shown[0],
        of("Z677_4C (ANIM10)", "Z677_4C (ANIM10)", 86445, 126)
    );
    assert_eq!((shown[1].2, shown[1].3), (86661, 0));
    assert_eq!((shown[4].2, shown[4].3), (86544, 70));
    assert_eq!(timeline.notes, Vec::<Note>::new());
}

#[test]
fn the_cdl_of_an_event_is_kept_however_it_is_written() {
    let read = list("cdl.edl");
    assert_eq!(row(&read.timeline.tracks[0]), ["clip c1 31", "clip c2 31"]);
    // The one with stars alone and the one with colons say the same.
    let graded: Vec<_> = read.cdls.keys().map(String::as_str).collect();
    assert_eq!(graded, ["c1", "c2"]);
    assert_eq!(read.cdls["c1"], read.cdls["c2"]);
    let cdl = read.cdls["c1"];
    assert_eq!(cdl.slope, [0.1, 0.2, 0.3]);
    assert_eq!(cdl.offset, [1.0, -0.0122, 0.0305]);
    assert_eq!(cdl.power, [1.0, 0.0, 1.0]);
    assert!((cdl.saturation - 0.9).abs() < f64::EPSILON);
    // Both are of one file, which has no reel.
    let [media] = read.timeline.media.as_slice() else {
        panic!("one media");
    };
    assert_eq!(
        (
            media.name.as_str(),
            media.path.as_str(),
            media.reel.as_deref()
        ),
        ("ZZ100_501 (LAY3)", "ZZ100_501.LAY3.01", None)
    );
}

#[test]
fn the_record_says_where_the_clips_lie_and_what_is_between_them() {
    // Comments with no star, and gaps between the events.
    let read = list("gap_test.edl");
    assert_eq!(
        row(&read.timeline.tracks[0]),
        ["clip c1 24", "gap 16", "clip c2 24", "gap 38", "clip c3 24"]
    );
    let names: Vec<_> = clips(&read.timeline, 24).into_iter().map(|c| c.0).collect();
    assert_eq!(names, ["shot1", "shot2", "shot3"]);
    // The timeline begins at its first event where that is not at the start of an hour.
    let read = list("avid_example.edl");
    assert_eq!(read.timeline.start, 86243);
    assert_eq!(row(&read.timeline.tracks[0]), ["clip c1 31", "clip c2 50"]);
    assert_eq!(
        read.timeline.media[0].path,
        "S:\\path\\to\\ZZ100_501.take_1.0001.exr"
    );
    assert_eq!(read.timeline.media[0].reel.as_deref(), Some("ZZ100_50"));
    let read = list("nucoda_example.edl");
    assert_eq!(
        read.timeline.media[1].path,
        "S:\\path\\to\\ZZ100_502A.take_2.0101.exr"
    );
    // The reel `AX` is no reel: the clip is known by its name.
    let read = list("premiere_example.edl");
    let media: Vec<_> = read
        .timeline
        .media
        .iter()
        .map(|m| (m.name.as_str(), m.reel.as_deref()))
        .collect();
    assert_eq!(
        media,
        [
            ("ZZ100_501.take_1.0001.exr", None),
            ("ZZ100_502A.take_2.0101.exr", None),
        ]
    );
    // 25 frames a second: the four events follow one another.
    let read = list("25fps.edl");
    assert_eq!(
        row(&read.timeline.tracks[0]),
        ["clip c1 161", "clip c2 200", "clip c3 86", "clip c4 49"]
    );
    assert_eq!(
        clips(&read.timeline, 25)[3],
        of("sq001_s004", "sq001_s004", 90000, 49)
    );
}

#[test]
fn sound_alone_is_put_on_its_track_and_its_other_channels_are_noted() {
    let read = list("multi_audio.edl");
    let timeline = &read.timeline;
    assert_eq!(timeline.name, "MultiAudio");
    let [picture, sound] = timeline.tracks.as_slice() else {
        panic!("two tracks");
    };
    assert_eq!(picture.items, Vec::<Item>::new());
    assert_eq!((sound.id.as_str(), sound.kind), ("A1", TrackKind::Audio));
    assert_eq!(row(sound), ["clip c1 81982"]);
    assert_eq!(kinds(timeline), ["channels"]);
    assert!(timeline.media[0].video.is_none() && timeline.media[0].audio.is_some());
    // A file of 25 frames a second read at 24, which does not count its frame 24, is refused
    // with the line of the event that has it.
    let (_, _, text) = EDL
        .iter()
        .find(|(name, _, _)| *name == "25fps.edl")
        .unwrap();
    let options = Options {
        rate: Rate { num: 24, den: 1 },
        start: None,
    };
    assert!(matches!(
        edl::import(text, &options),
        Err(EdlError::Malformed { line: 13, .. })
    ));
}
