//! The sound of an export, written and read back: the graph's bus to the bit as floats, PCM of
//! 24 bits, the rate of the timeline and the channels of the bus, a range with its preroll,
//! Audio Normalization, FLAC, MP3 and Opus, a film with a track for each bus or for each
//! channel, and what is refused.

use std::path::Path;
use std::sync::Arc;

use clavilux_audio::graph::{Graph, Options, Purpose};
use clavilux_media::{probe, AudioDecoder, Samples};
use clavilux_model::audio::BusFormat;
use clavilux_model::{Project, Time, TrackKind};
use serde_json::json;

use super::super::{Plan, Request, Worker};
use crate::play::mix::Feed;
use crate::rpc;
use crate::test_media::{self, Sample};

/// The sample project with its track of sound only, its clip the whole of `sample` (2 s at 25
/// frames a second) from the start of the timeline.
fn project_of(sample: Sample) -> Option<Project> {
    let made = test_media::media(sample)?;
    Some(project_with(&made.path))
}

/// [`project_of`] the media at `path`.
fn project_with(path: &Path) -> Project {
    let mut project = Project::sample();
    let facts = probe(path).unwrap();
    project.media[0].path = path.to_string_lossy().into_owned();
    project.media[0].facts = facts.clone();
    let timeline = &mut project.timelines[0];
    timeline
        .tracks
        .retain(|track| track.kind == TrackKind::Audio);
    let clip = &mut timeline.tracks[0].clips[0];
    clip.source = clavilux_model::Source::Media {
        media: "m1".into(),
        source_in: Time {
            ticks: 0,
            scale: facts.duration.scale,
        },
    };
    clip.start = 0;
    clip.length = 50;
    project
}

/// A request of `render.start` read from `request`, of timeline t1, written to `name` in `dir`.
fn request(dir: &Path, name: &str, mut request: serde_json::Value) -> Request {
    request["timeline"] = json!("t1");
    request["path"] = json!(dir.join(name));
    serde_json::from_value(request).unwrap()
}

/// The worker that exported `project` as `asked` to `name` in `dir`.
fn export(dir: &Path, project: &Project, name: &str, asked: serde_json::Value) -> Worker {
    let mut worker = super::super::tests::worker(dir);
    worker.plan = Plan::new(project.clone(), request(dir, name, asked), dir).unwrap();
    worker.run().unwrap();
    worker
}

/// Every sample of `path`, in its own channels and order.
fn read_back(path: &Path) -> Vec<f32> {
    let facts = probe(path).unwrap();
    let stream = facts.audio.unwrap().streams.unwrap()[0].index;
    let mut decoder = AudioDecoder::open_unmixed(path, stream as usize, None).unwrap();
    let mut data = vec![];
    while let Some(Samples { data: run, .. }) = decoder.next().unwrap() {
        data.extend(run);
    }
    data
}

/// `frames` samples of output `bus` of the graph of export of `project` from `at`, interleaved.
fn graph_of(project: &Project, bus: &str, at: i64, frames: usize) -> Vec<f32> {
    let mut graph = Graph::build(project, 0, Options::new(4096, Purpose::Export)).unwrap();
    let mut feed = Feed::new(Arc::new(project.clone()), 0, graph.clips(), false);
    let output = graph.output_of(bus).unwrap();
    graph.start(at, &mut feed).unwrap();
    let channels = graph.output(output).channels();
    let mut out = vec![];
    let mut done = 0;
    while done < frames {
        let count = (frames - done).min(4096);
        graph.process(&mut feed, count).unwrap();
        for n in 0..count {
            for channel in 0..channels {
                out.push(graph.output(output).channel(channel)[n]);
            }
        }
        done += count;
    }
    out
}

/// One step of PCM of 24 bits.
const STEP: f32 = 1.0 / 8_388_608.0;

#[test]
fn the_sound_alone_is_exported_as_floats_to_the_bit_of_the_graph_hot_and_all() {
    let Some(mut project) = project_of(Sample::LeftRight) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // +16 dB: over 1, which floats keep.
    project.timelines[0].tracks[0].clips[0].gain_db = 16.0.into();
    let worker = export(
        dir.path(),
        &project,
        "mix.wav",
        json!({"video": null, "audio": {"codec": "pcm_f32le"}}),
    );
    assert_eq!(worker.encoder.as_deref(), Some("pcm_f32le"));
    let path = dir.path().join("mix.wav");
    let audio = probe(&path).unwrap().audio.unwrap();
    assert_eq!((audio.rate, audio.channels), (48_000, 2));
    let got = read_back(&path);
    let want = graph_of(&project, "B1", 0, 96_000);
    assert_eq!(got.len(), want.len());
    assert!(got
        .iter()
        .zip(&want)
        .all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!(got.iter().any(|sample| sample.abs() > 1.0), "not clipped");
    // PCM of 24 bits: the same, clipped.
    export(dir.path(), &project, "mix24.wav", json!({"video": null}));
    let path = dir.path().join("mix24.wav");
    assert_eq!(probe(&path).unwrap().audio.unwrap().codec, "pcm_s24le");
    let fixed = read_back(&path);
    assert_eq!(fixed.len(), want.len());
    for (got, want) in fixed.iter().zip(&want) {
        assert!((got - want.clamp(-1.0, 1.0)).abs() <= STEP, "{got} {want}");
    }
}

#[test]
fn the_rate_follows_the_timeline_and_the_channels_the_bus() {
    let Some(mut project) = project_of(Sample::SixSines) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let timeline = &mut project.timelines[0];
    timeline.sample_rate = 96_000;
    timeline.buses[0].format = BusFormat::FiveOne;
    timeline.tracks[0].audio.format = clavilux_model::audio::TrackFormat::FiveOne;
    timeline.tracks[0].audio.channels = 6;
    export(dir.path(), &project, "six.wav", json!({"video": null}));
    let path = dir.path().join("six.wav");
    let audio = probe(&path).unwrap().audio.unwrap();
    assert_eq!((audio.rate, audio.channels), (96_000, 6));
    assert_eq!(audio.layout.as_deref(), Some("5.1"));
    // Each channel of the bus at its speaker.
    let got = read_back(&path);
    let want = graph_of(&project, "B1", 0, 192_000);
    assert_eq!(got.len(), want.len());
    assert!(want.iter().step_by(6).any(|sample| sample.abs() > 0.05));
    for (got, want) in got.iter().zip(&want) {
        assert!((got - want).abs() <= STEP);
    }
    // AAC at 320 kb/s in MPEG-4 audio, six channels, at another rate than the timeline's.
    export(
        dir.path(),
        &project,
        "six.m4a",
        json!({"video": null, "audio": {"codec": "aac", "bitrate": 320_000, "rate": 48_000}}),
    );
    let audio = probe(&dir.path().join("six.m4a")).unwrap().audio.unwrap();
    assert_eq!(
        (audio.codec.as_str(), audio.rate, audio.channels),
        ("aac", 48_000, 6)
    );
}

#[test]
fn a_range_is_exported_with_its_preroll_as_the_whole_has_it() {
    let Some(mut project) = project_of(Sample::LeftRight) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let strip = &mut project.timelines[0].tracks[0].audio.strip;
    strip.eq.on = true;
    strip.dynamics.on = true;
    strip.dynamics.compressor.on = true;
    let floats = json!({"video": null, "audio": {"codec": "pcm_f32le"}});
    export(dir.path(), &project, "whole.wav", floats.clone());
    let mut range = floats;
    range["range"] = json!({"from": 30, "to": 50});
    export(dir.path(), &project, "range.wav", range);
    let whole = read_back(&dir.path().join("whole.wav"));
    let range = read_back(&dir.path().join("range.wav"));
    assert_eq!(range.len(), 2 * 38_400);
    assert_eq!(&whole[2 * 57_600..], &range[..]);
}

/// A clip with speed points is heard along them (T10c): what is exported is the graph's bus, to
/// the bit; the way up is what the clip of one speed plays there, the freeze is silent, and the
/// way back plays the way up, the last sample first.
#[test]
fn a_clip_with_speed_points_is_exported_along_them() {
    use clavilux_model::retime::{Retime, SignedSpeed, SpeedPoint};
    let Some(plain) = project_of(Sample::LeftRight) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let floats = json!({"video": null, "audio": {"codec": "pcm_f32le"}});
    export(dir.path(), &plain, "plain.wav", floats.clone());
    // 20 frames forward, a freeze of 10, and 20 frames back to where the clip began: 38400,
    // 19200 and 38400 samples of the timeline.
    let mut project = plain.clone();
    project.timelines[0].tracks[0].clips[0].set_mapping(Some(Retime {
        points: [(0, 1), (20, 0), (30, -1)]
            .into_iter()
            .map(|(frame, num)| SpeedPoint {
                frame,
                speed: SignedSpeed { num, den: 1 },
            })
            .collect(),
    }));
    export(dir.path(), &project, "points.wav", floats);
    let got = read_back(&dir.path().join("points.wav"));
    let want = graph_of(&project, "B1", 0, 96_000);
    assert_eq!(got.len(), want.len());
    assert!(got
        .iter()
        .zip(&want)
        .all(|(a, b)| a.to_bits() == b.to_bits()));
    let plain = read_back(&dir.path().join("plain.wav"));
    assert_eq!(plain.len(), got.len());
    // Two channels: sample `n` of the timeline is at `2 * n`.
    let (up, rest) = got.split_at(2 * 38_400);
    let (held, back) = rest.split_at(2 * 19_200);
    assert!(up.iter().any(|sample| sample.abs() > 0.05), "sound");
    assert!(up
        .iter()
        .zip(&plain)
        .all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!(!held.iter().any(|sample| sample.abs() > 0.0), "a freeze");
    // Going back at its own speed, each sample reads a whole sample of the media: sample
    // `57600 + d` of the timeline the one that sample `38399 - d` read on the way up.
    assert!(back.iter().any(|sample| sample.abs() > 0.05), "sound");
    for (d, frame) in back.as_chunks::<2>().0.iter().enumerate() {
        let was = &plain[2 * (38_399 - d)..2 * (38_400 - d)];
        for (now, was) in frame.iter().zip(was) {
            assert!((now - was).abs() < 1e-6, "sample {d} of the way back");
        }
    }
}

#[test]
fn audio_normalization_brings_the_export_to_its_standard_and_tells_what_it_did() {
    let Some(project) = project_of(Sample::LeftRight) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let worker = export(
        dir.path(),
        &project,
        "loud.wav",
        json!({"video": null, "audio": {"codec": "pcm_f32le",
            "normalize": {"standard": "spotify", "mode": "optimize"}}}),
    );
    let told = worker.normalization.clone().unwrap();
    assert_eq!(told["standard"], "spotify");
    assert_eq!(told["met"], true, "{told}");
    let got = read_back(&dir.path().join("loud.wav"));
    let left: Vec<f32> = got.iter().step_by(2).copied().collect();
    let right: Vec<f32> = got.iter().skip(1).step_by(2).copied().collect();
    let reading = clavilux_audio::analysis::analyze(
        48_000,
        clavilux_audio::Layout::Stereo,
        true,
        &[&left, &right],
    );
    let integrated = reading.integrated.unwrap();
    assert!((integrated + 14.0).abs() <= 0.1, "{integrated}");
    assert!(reading.true_peak <= -1.0, "{}", reading.true_peak);
    assert!((told["after"]["integrated"].as_f64().unwrap() - integrated).abs() < 0.05);
    assert!(worker.message.is_none(), "{:?}", worker.message);
}

#[test]
#[allow(clippy::too_many_lines, reason = "each refusal in turn")]
fn what_the_sound_of_an_export_cannot_be_is_refused_with_its_reason() {
    let project = Project::sample();
    let dir = tempfile::tempdir().unwrap();
    let refused = |name: &str, asked: serde_json::Value| {
        let Err(fault) = Plan::new(
            project.clone(),
            request(dir.path(), name, asked),
            dir.path(),
        ) else {
            panic!("{name} was not refused");
        };
        assert_eq!(fault.code, rpc::INVALID_PARAMS, "{name}");
        fault
            .data
            .map_or(json!(null), |data| data["reason"].clone())
    };
    let film =
        |audio: serde_json::Value| json!({"codec": "h264", "quality": "high", "audio": audio});
    // The sound alone with a codec of picture, into a film's container; a picture into WAV.
    assert_eq!(
        refused("a.wav", json!({"video": null, "codec": "h264"})),
        json!(null)
    );
    assert_eq!(refused("a.mp4", json!({"video": null})), json!(null));
    assert_eq!(
        refused("a.wav", json!({"codec": "h264", "quality": "high"})),
        json!(null)
    );
    assert_eq!(refused("a.mov", json!({"codec": "h264"})), json!(null));
    assert_eq!(
        refused("a.wav", json!({"video": null, "audio": {"codec": "aac"}})),
        "audio_codec"
    );
    assert_eq!(
        refused("a.mp4", film(json!({"codec": "pcm_s24le"}))),
        "audio_codec"
    );
    assert_eq!(refused("a.mov", film(json!({"bus": "B9"}))), "bus");
    assert_eq!(
        refused("a.mov", film(json!({"bitrate": 100_000}))),
        "bitrate"
    );
    assert_eq!(
        refused(
            "a.mov",
            film(json!({"codec": "pcm_f32le", "bitrate": 192_000}))
        ),
        "bitrate"
    );
    assert_eq!(refused("a.mov", film(json!({"rate": 7}))), "rate");
    // AAC at a rate that MPEG-4 has no index for; PCM takes it.
    assert_eq!(refused("a.mov", film(json!({"rate": 192_000}))), "rate");
    assert_eq!(refused("a.mov", film(json!({"rate": 50_000}))), "rate");
    for rate in [7350, 44_100, 96_000] {
        assert!(Plan::new(
            project.clone(),
            request(dir.path(), "b.mov", film(json!({"rate": rate}))),
            dir.path()
        )
        .is_ok());
    }
    assert!(Plan::new(
        project.clone(),
        request(
            dir.path(),
            "c.mov",
            film(json!({"codec": "pcm_s24le", "rate": 50_000}))
        ),
        dir.path()
    )
    .is_ok());
    assert_eq!(
        refused(
            "a.mov",
            film(json!({"normalize": {"standard": "loud", "mode": "optimize"}}))
        ),
        "standard"
    );
    assert_eq!(
        refused(
            "a.mov",
            film(json!({"normalize": {"standard": "spotify", "mode": "optimize", "target": 5.0}}))
        ),
        "target"
    );
    // FLAC, MP3 and Opus: each in the files that hold it, MP3 and Opus at their own rates,
    // FLAC at no rate of bits, and each the sound of its own file where none is asked for.
    let alone = |audio: serde_json::Value| json!({"video": null, "audio": audio});
    for (leaf, asked, said) in [
        ("a.mov", film(json!({"codec": "flac"})), "audio_codec"),
        ("a.mov", film(json!({"codec": "opus"})), "audio_codec"),
        ("a.flac", alone(json!({"codec": "mp3"})), "audio_codec"),
        ("a.mp3", alone(json!({"codec": "aac"})), "audio_codec"),
        ("a.wav", alone(json!({"codec": "flac"})), "audio_codec"),
        (
            "a.mp4",
            film(json!({"codec": "opus", "rate": 44_100})),
            "rate",
        ),
        (
            "a.mp4",
            film(json!({"codec": "mp3", "rate": 22_050})),
            "rate",
        ),
        (
            "a.mp4",
            film(json!({"codec": "flac", "bitrate": 192_000})),
            "bitrate",
        ),
        (
            "a.mp4",
            film(json!({"codec": "mp3", "bitrate": 100_000})),
            "bitrate",
        ),
        // Several buses, or a track for each channel: of a film alone, a bus once and one of
        // the timeline's outputs, and not beside `bus`; Audio Normalization is of one bus.
        ("a.wav", alone(json!({"split_channels": true})), "tracks"),
        (
            "a.wav",
            alone(json!({"buses": ["B1"], "split_channels": true})),
            "tracks",
        ),
        ("a.mov", film(json!({"bus": "B1", "buses": ["B1"]})), "bus"),
        ("a.mov", film(json!({"buses": []})), "bus"),
        ("a.mov", film(json!({"buses": ["B1", "B1"]})), "bus"),
        ("a.mov", film(json!({"buses": ["B9"]})), "bus"),
    ] {
        assert_eq!(refused(leaf, asked.clone()), said, "{leaf}: {asked}");
    }
    let rated = 192_000;
    for (leaf, codec) in [
        ("b.flac", clavilux_media::AudioCodec::Flac),
        ("b.mp3", clavilux_media::AudioCodec::Mp3 { bitrate: rated }),
        (
            "b.opus",
            clavilux_media::AudioCodec::Opus { bitrate: rated },
        ),
    ] {
        let plan = Plan::new(
            project.clone(),
            request(dir.path(), leaf, json!({"video": null})),
            dir.path(),
        )
        .unwrap();
        let sound = plan.sound.unwrap();
        assert_eq!(sound.codec, codec, "{leaf}");
        // One bus, one track, and no name: as the sound alone always was.
        assert!(sound.more.is_empty() && sound.names.is_empty() && !sound.split);
    }
    // A bus of six channels is not written as MP3 or Opus, which have two, but as a track
    // for each of its channels; AAC and FLAC have its six.
    let mut six = project.clone();
    six.timelines[0].buses[0].format = BusFormat::FiveOne;
    let plan_of = |asked: serde_json::Value| {
        Plan::new(six.clone(), request(dir.path(), "s.mp4", asked), dir.path())
    };
    for codec in ["mp3", "opus"] {
        let Err(fault) = plan_of(film(json!({"codec": codec}))) else {
            panic!("six channels of {codec}");
        };
        assert_eq!(fault.data.unwrap()["reason"], "channels", "{codec}");
        let Ok(split) = plan_of(film(json!({"codec": codec, "split_channels": true}))) else {
            panic!("a track for each channel of {codec}");
        };
        let sound = split.sound.unwrap();
        assert!(sound.split && sound.names.len() == 1, "{codec}");
    }
    assert!(plan_of(film(json!({"codec": "flac"}))).is_ok());
    assert!(plan_of(film(json!({"codec": "aac"}))).is_ok());
    // The buses of `buses` are the first and those after it, named after themselves.
    let mut two = project.clone();
    let mut second = two.timelines[0].buses[0].clone();
    second.id = "B2".into();
    second.name = "Second".into();
    two.timelines[0].buses.push(second);
    let first = two.timelines[0].buses[0].name.clone();
    let plan = Plan::new(
        two.clone(),
        request(dir.path(), "t.mov", film(json!({"buses": ["B2", "B1"]}))),
        dir.path(),
    )
    .unwrap();
    let sound = plan.sound.unwrap();
    assert_eq!(
        (sound.bus.as_str(), &sound.more[..]),
        ("B2", &["B1".to_owned()][..])
    );
    assert_eq!(sound.names, ["Second".to_owned(), first]);
    let Err(fault) = Plan::new(
        two,
        request(
            dir.path(),
            "t.mov",
            film(json!({"buses": ["B1", "B2"],
                "normalize": {"standard": "spotify", "mode": "normalize"}})),
        ),
        dir.path(),
    ) else {
        panic!("Audio Normalization of two buses");
    };
    assert_eq!(fault.data.unwrap()["reason"], "normalize");
    // MXF holds PCM of 24 bits at 48 kHz, which is its sound where none is asked for,
    // whatever the rate of the timeline; and no other.
    let mxf =
        |audio: serde_json::Value| json!({"codec": "dnxhr", "quality": "high", "audio": audio});
    for (audio, said) in [
        (json!({"codec": "aac"}), "audio_codec"),
        (json!({"codec": "pcm_f32le"}), "audio_codec"),
        (json!({"rate": 44_100}), "rate"),
        (json!({"codec": "pcm_s24le", "rate": 96_000}), "rate"),
    ] {
        assert_eq!(refused("a.mxf", mxf(audio.clone())), said, "{audio}");
    }
    let mut slower = project.clone();
    slower.timelines[0].sample_rate = 44_100;
    for (project, audio) in [
        (&project, json!({})),
        (&slower, json!({})),
        (&project, json!({"codec": "pcm_s24le", "rate": 48_000})),
    ] {
        let plan = Plan::new(
            project.clone(),
            request(dir.path(), "d.mxf", mxf(audio)),
            dir.path(),
        )
        .unwrap();
        let sound = plan.sound.unwrap();
        assert_eq!(
            (sound.codec, sound.rate),
            (clavilux_media::AudioCodec::PcmS24, 48_000)
        );
    }
    // A video of anything but null is not read.
    assert!(serde_json::from_value::<Request>(
        json!({"timeline": "t1", "path": "C:/a.wav", "video": {"codec": "h264"}})
    )
    .is_err());
}

#[test]
fn the_speakers_of_each_format_of_a_bus() {
    use clavilux_audio::Layout;
    assert_eq!(super::speakers(Layout::Stereo), (0x3, vec![0, 1]));
    assert_eq!(super::speakers(Layout::Mono), (0x4, vec![0]));
    assert_eq!(
        super::speakers(Layout::Surround51),
        (0x3F, vec![0, 1, 2, 3, 4, 5])
    );
    // 7.1 of SMPTE (L R C LFE Lss Rss Lrs Rrs) in libav's order (FL FR FC LFE BL BR SL SR).
    assert_eq!(
        super::speakers(Layout::Surround71),
        (0x63F, vec![0, 1, 2, 3, 6, 7, 4, 5])
    );
    assert_eq!(super::speakers(Layout::Lcrs), (0x107, vec![0, 1, 2, 3]));
}

/// The sample project with no sound and no bus: its tracks of picture only, its buses gone.
fn silent_without_buses() -> Project {
    let mut project = Project::sample();
    let timeline = &mut project.timelines[0];
    timeline
        .tracks
        .retain(|track| track.kind == TrackKind::Video);
    timeline.buses.clear();
    timeline.audio.monitor = None;
    project
}

#[test]
fn a_film_of_a_timeline_without_sound_or_buses_is_exported_without_its_sound() {
    let dir = tempfile::tempdir().unwrap();
    let film = json!({"codec": "prores", "quality": "high"});
    let plan = Plan::new(
        silent_without_buses(),
        request(dir.path(), "a.mov", film.clone()),
        dir.path(),
    );
    assert!(plan.is_ok(), "{:?}", plan.err().map(|fault| fault.message));
    // Its sound asked for, there is no bus to take it from.
    let mut asked = film;
    asked["audio"] = json!({"codec": "aac"});
    let Err(fault) = Plan::new(
        silent_without_buses(),
        request(dir.path(), "b.mov", asked),
        dir.path(),
    ) else {
        panic!("sound of no bus");
    };
    assert_eq!(fault.data.unwrap()["reason"], "bus");
}

#[test]
fn audio_normalization_of_a_film_without_sound_is_told_and_not_done() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::sample();
    project.timelines[0]
        .tracks
        .retain(|track| track.kind == TrackKind::Video);
    let mut worker = super::super::tests::worker(dir.path());
    worker.plan = Plan::new(
        project,
        request(
            dir.path(),
            "a.mov",
            json!({"codec": "prores", "quality": "high",
                "audio": {"normalize": {"standard": "ebu-r128", "mode": "optimize"}}}),
        ),
        dir.path(),
    )
    .unwrap();
    let project = Arc::clone(&worker.plan.project);
    let mix = worker.mix(&project, &project.timelines[0]).unwrap();
    assert!(
        mix.is_some(),
        "an explicitly requested audio track must be kept"
    );
    let message = worker.message.clone().unwrap_or_default();
    assert!(message.contains("no sound to normalize"), "{message}");
    assert!(worker.normalization.is_none());
}

/// A WAV of 16 bits in stereo at 48 kHz, 2 s, silent but for an impulse of 0.5 at sample 1000.
fn impulse(path: &Path) {
    let frames: u32 = 96_000;
    let data = frames * 4;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend(b"RIFF");
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(48_000_u32.to_le_bytes());
    bytes.extend(192_000_u32.to_le_bytes());
    bytes.extend(4_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data.to_le_bytes());
    for n in 0..frames {
        let code: i16 = if n == 1000 { 16_384 } else { 0 };
        bytes.extend(code.to_le_bytes());
        bytes.extend(code.to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn an_impulse_on_a_track_with_a_limiter_and_one_on_a_track_without_meet_on_their_sample() {
    use clavilux_model::audio::fx::LimiterFx;
    use clavilux_model::{Effect, Insert};
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("impulse.wav");
    impulse(&media);
    let mut project = project_with(&media);
    let timeline = &mut project.timelines[0];
    let mut second = timeline.tracks[0].clone();
    second.id = "A2".into();
    second.clips[0].id = "c9".into();
    // The Limiter looks 64 samples ahead; the impulse is under its ceiling, and passes.
    second.audio.strip.inserts.push(Insert {
        id: "fx1".into(),
        on: true,
        effect: Effect::Limiter(LimiterFx::default()),
    });
    timeline.tracks.push(second);
    export(
        dir.path(),
        &project,
        "both.wav",
        json!({"video": null, "audio": {"codec": "pcm_f32le"}}),
    );
    let got = read_back(&dir.path().join("both.wav"));
    let left: Vec<f32> = got.iter().step_by(2).copied().collect();
    let loud: Vec<usize> = (0..left.len()).filter(|&n| left[n].abs() > 1e-6).collect();
    assert_eq!(loud, [1000], "the two impulses at one sample");
    assert!((left[1000] - 1.0).abs() < 1e-6, "{}", left[1000]);
}

#[test]
fn render_progress_tells_each_pass_that_measures_the_sound() {
    let Some(project) = project_of(Sample::LeftRight) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let notes = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut worker = super::super::tests::worker(dir.path());
    let told = Arc::clone(&notes);
    worker.notify = Arc::new(move |note| told.lock().unwrap().push(note.clone()));
    worker.plan = Plan::new(
        project,
        request(
            dir.path(),
            "loud.wav",
            json!({"video": null, "audio": {"normalize": {"standard": "spotify", "mode": "normalize"}}}),
        ),
        dir.path(),
    )
    .unwrap();
    worker.run().unwrap();
    worker.tell("done");
    let notes = notes.lock().unwrap();
    let measuring: Vec<&serde_json::Value> = notes
        .iter()
        .filter_map(|note| note.get("measuring"))
        .collect();
    assert!(!measuring.is_empty(), "{notes:?}");
    assert_eq!(measuring[0]["pass"], 1);
    assert_eq!(measuring[0]["passes"], 1);
    assert!(measuring[0]["frames"].as_i64().unwrap() > 0);
    // Once it writes, it measures no more.
    let last = notes.last().unwrap();
    assert!(last.get("measuring").is_none(), "{last}");
    assert!(last.get("normalization").is_some(), "{last}");
}

/// A film holds a track of sound for each bus that is asked for by `buses`, named after its
/// bus, or one of one channel for each channel of a bus, named after the bus and its speaker:
/// each as the graph gives that bus. One bus asked for as it always was is the film that was
/// always written, byte for byte.
#[test]
#[allow(clippy::too_many_lines, reason = "each way to ask for tracks in turn")]
fn a_film_holds_a_track_for_each_bus_or_for_each_channel_as_it_is_asked() {
    let Some(mut project) = project_of(Sample::LeftRight) else {
        return;
    };
    if clavilux_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let timeline = &mut project.timelines[0];
    (timeline.width, timeline.height) = (64, 36);
    // A second main output, which nothing feeds: its track is silence.
    let mut second = timeline.buses[0].clone();
    second.id = "B2".into();
    second.name = "Second".into();
    timeline.buses.push(second);
    let first = timeline.buses[0].name.clone();
    // Five frames at 25 a second: 9600 instants of two channels.
    let film = |audio: serde_json::Value| {
        json!({"codec": "prores", "quality": "small", "range": {"from": 0, "to": 5},
            "audio": audio})
    };
    let want = graph_of(&project, "B1", 0, 9600);
    assert!(want.iter().any(|sample| sample.abs() > 0.05));
    let streams = |path: &Path| clavilux_media::sounds(path).unwrap().streams;
    let read = |path: &Path, stream: usize| {
        let mut decoder = AudioDecoder::open_unmixed(path, stream, None).unwrap();
        let mut data: Vec<f32> = vec![];
        while let Some(Samples { data: run, .. }) = decoder.next().unwrap() {
            data.extend(run);
        }
        data
    };
    let names = |path: &Path, name: &str| {
        let bytes = std::fs::read(path).unwrap();
        bytes
            .windows(name.len())
            .any(|window| window == name.as_bytes())
    };
    // Two buses: two tracks of two channels, the first the bus as the graph gives it.
    export(
        dir.path(),
        &project,
        "buses.mov",
        film(json!({"buses": ["B1", "B2"], "codec": "pcm_s24le"})),
    );
    let path = dir.path().join("buses.mov");
    let found = streams(&path);
    let said: Vec<(u16, &str)> = found
        .iter()
        .map(|stream| (stream.channels, stream.codec.as_str()))
        .collect();
    assert_eq!(said, [(2, "pcm_s24le"), (2, "pcm_s24le")]);
    let got = read(&path, found[0].index);
    assert_eq!(got.len(), want.len());
    for (got, want) in got.iter().zip(&want) {
        assert!((got - want.clamp(-1.0, 1.0)).abs() <= STEP, "{got} {want}");
    }
    let silent = read(&path, found[1].index);
    assert_eq!(silent.len(), want.len());
    assert!(silent.iter().all(|sample| sample.abs() <= STEP));
    assert!(names(&path, &first) && names(&path, "Second"));
    // A track for each channel: two of one channel, the left and then the right.
    export(
        dir.path(),
        &project,
        "split.mov",
        film(json!({"split_channels": true, "codec": "pcm_s24le"})),
    );
    let path = dir.path().join("split.mov");
    let found = streams(&path);
    let said: Vec<(u16, &str)> = found
        .iter()
        .map(|stream| (stream.channels, stream.codec.as_str()))
        .collect();
    assert_eq!(said, [(1, "pcm_s24le"), (1, "pcm_s24le")]);
    for (channel, stream) in found.iter().enumerate() {
        let got = read(&path, stream.index);
        assert_eq!(got.len(), want.len() / 2, "channel {channel}");
        for (got, want) in got.iter().zip(want.iter().skip(channel).step_by(2)) {
            assert!((got - want.clamp(-1.0, 1.0)).abs() <= STEP, "{got} {want}");
        }
    }
    assert!(names(&path, &format!("{first} L")) && names(&path, &format!("{first} R")));
    // One bus, asked for by `bus` or not at all, is one track without a name: the same film.
    export(
        dir.path(),
        &project,
        "plain.mov",
        film(json!({"codec": "pcm_s24le"})),
    );
    export(
        dir.path(),
        &project,
        "named.mov",
        film(json!({"bus": "B1", "codec": "pcm_s24le"})),
    );
    let plain = std::fs::read(dir.path().join("plain.mov")).unwrap();
    assert_eq!(plain, std::fs::read(dir.path().join("named.mov")).unwrap());
    assert_eq!(streams(&dir.path().join("plain.mov")).len(), 1);
    assert!(!names(&dir.path().join("plain.mov"), &first));
}

/// The sound alone is written as FLAC, MP3 or Opus into the file of each, by the encoder of
/// each, as long as the range is.
#[test]
fn the_sound_alone_is_exported_as_flac_mp3_and_opus() {
    let Some(project) = project_of(Sample::LeftRight) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let want = graph_of(&project, "B1", 0, 96_000);
    for (leaf, encoder, codec) in [
        ("mix.flac", "flac", "flac"),
        ("mix.mp3", "libmp3lame", "mp3"),
        ("mix.opus", "libopus", "opus"),
    ] {
        let worker = export(dir.path(), &project, leaf, json!({"video": null}));
        assert_eq!(worker.encoder.as_deref(), Some(encoder), "{leaf}");
        let path = dir.path().join(leaf);
        let audio = probe(&path).unwrap().audio.unwrap();
        assert_eq!(
            (audio.codec.as_str(), audio.rate, audio.channels),
            (codec, 48_000, 2),
            "{leaf}"
        );
        let got = read_back(&path);
        if codec == "flac" {
            // Without loss: the bus as the graph gives it, to a step of 24 bits.
            assert_eq!(got.len(), want.len());
            for (got, want) in got.iter().zip(&want) {
                assert!((got - want.clamp(-1.0, 1.0)).abs() <= STEP, "{got} {want}");
            }
        } else {
            // To the frames of the codec: their delay and their padding.
            let instants = got.len() / 2;
            assert!(
                (96_000 - 2_400..=96_000 + 4_800).contains(&instants),
                "{leaf}: {instants}"
            );
        }
    }
}
