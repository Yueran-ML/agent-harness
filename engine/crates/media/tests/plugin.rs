//! The host of plugins, driven through the fake plugin (`fake-plugin/fake.rs`, which cargo builds
//! with these tests): a plugin started, asked for what its clips hold, their frames at every
//! tier and with settings, their sound and their sidecars; requests at once, cancelled, timed
//! out; a plugin that crashes, hangs, writes what is no message, lies about the size of a
//! frame, or greets wrongly; and that no process of one is left behind.

#[path = "../fake-plugin/fake.rs"]
mod fake;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use columbina_media::plugin::{Backoff, Launch, Plugin, PluginSource, State};
use columbina_media::raw::{
    Cancel, RawClip, RawPixels, RawRequest, RawSettings, RawSource, Registry, SettingValue, Tier,
};
use columbina_media::{probe, probe_in, Hardware, MediaError, Rate, Time, VideoDecoder};
use serde_json::{json, Value};

/// A fake plugin in a folder of its own, where its clips are made too.
struct Fake {
    dir: tempfile::TempDir,
    plugin: Arc<Plugin>,
    source: PluginSource,
}

/// How the fake plugin is started with `args`, in `dir`.
fn launch(dir: &Path, args: &[&str]) -> Launch {
    let program = PathBuf::from(env!("CARGO_BIN_EXE_columbina-media-fake-plugin"));
    let mut launch = Launch::new("fake-raw", program, dir.to_owned());
    "Fake RAW".clone_into(&mut launch.name);
    launch.extensions = vec!["fraw".to_owned()];
    launch.args = args.iter().map(|&arg| arg.to_owned()).collect();
    launch.backoff = Backoff {
        first: Duration::from_millis(200),
        most: Duration::from_secs(2),
    };
    launch
}

/// A fake plugin started with `args`, its launch changed by `tune`.
fn fake_with(args: &[&str], tune: impl FnOnce(&mut Launch)) -> Fake {
    let dir = tempfile::tempdir().unwrap();
    let mut launch = launch(dir.path(), args);
    tune(&mut launch);
    let plugin = Plugin::new(launch);
    let source = PluginSource::new(Arc::clone(&plugin));
    Fake {
        dir,
        plugin,
        source,
    }
}

fn fake(args: &[&str]) -> Fake {
    fake_with(args, |_| {})
}

impl Fake {
    /// A file in its folder.
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// A clip of its folder, which its file says as `said` does.
    fn clip(&self, name: &str, said: &Value) -> PathBuf {
        let path = self.path(name);
        std::fs::write(&path, said.to_string()).unwrap();
        path
    }

    /// The clip that every member of is left out of, open.
    fn open(&self) -> Box<dyn RawClip> {
        self.source.open(&self.clip("a.fraw", &json!({}))).unwrap()
    }

    /// The ids of its processes that run.
    fn pids(&self) -> Vec<u32> {
        self.plugin.status().pids
    }
}

/// A frame asked at the whole size, in words, with no settings.
fn whole(frame: i64, settings: &RawSettings) -> RawRequest<'_> {
    RawRequest {
        frame,
        tier: Tier::Full,
        pixels: RawPixels::Rgba16,
        settings,
        target: None,
        cancel: None,
        best: false,
    }
}

/// What a plugin failed with.
fn failure(error: &MediaError) -> String {
    assert_eq!(error.reason(), "plugin", "{error}");
    error.to_string()
}

/// How long a file is, 0 where it is not there.
fn length(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |file| file.len())
}

/// Wait until `done`, for 10 s at most.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Whether a file stops growing: the process that beats into it has ended.
fn stops_growing(path: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let before = length(path);
        std::thread::sleep(Duration::from_millis(200));
        if length(path) == before {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
    }
}

#[test]
fn a_plugin_is_started_when_it_is_first_asked_and_says_what_it_can_do() {
    let fake = fake(&[]);
    let status = fake.plugin.status();
    assert_eq!((status.state, status.pids.len()), (State::Installed, 0));
    assert_eq!(status.hello, None);
    assert_eq!(fake.source.id(), "fake-raw");
    assert_eq!(fake.source.name(), "Fake RAW");
    assert_eq!(fake.source.extensions(), ["fraw"]);
    // Asked for what a clip holds, it is started.
    let path = fake.clip("a.fraw", &json!({}));
    fake.source.probe(&path).unwrap();
    let status = fake.plugin.status();
    assert_eq!((status.state, status.pids.len()), (State::Running, 1));
    assert_eq!(status.problem, None);
    let hello = status.hello.unwrap();
    assert_eq!(hello.plugin.name, "Fake RAW");
    assert_eq!(hello.tiers(), Tier::ALL);
    assert_eq!(hello.pixels(), RawPixels::ALL);
    assert_eq!(hello.gpu.active.as_deref(), Some("fake-gpu"));
    let settings: Vec<&str> = hello.settings.iter().map(|spec| spec.id.as_str()).collect();
    assert_eq!(settings, ["exposure", "tint", "flip", "lift"]);
    // What it says of itself is what the fake plugin writes, read whole.
    assert_eq!(
        serde_json::to_value(&*hello).unwrap()["targets"],
        fake::greeting(false, true)["targets"]
    );
    // Asked again, it is the same process.
    let pids = fake.pids();
    fake.source.probe(&path).unwrap();
    assert_eq!(fake.pids(), pids);
}

#[test]
fn a_plugin_that_may_not_use_the_graphics_card_is_told_so() {
    let fake = fake_with(&[], |launch| launch.gpu = false);
    let hello = fake.plugin.start().unwrap();
    assert!(hello.gpu.decodes);
    assert_eq!(hello.gpu.active, None);
}

#[test]
fn what_a_plugin_says_of_a_clip_is_the_facts_of_its_media() {
    let fake = fake(&[]);
    let path = fake.clip(
        "b.fraw",
        &json!({"width": 100, "height": 50, "frames": 30, "num": 30000, "den": 1001,
                "channels": 1, "timecode": 108_000, "reel": "B007"}),
    );
    let read = fake.source.probe(&path).unwrap();
    let video = read.facts.video.as_ref().unwrap();
    assert_eq!((video.width, video.height, video.bits), (100, 50, 12));
    assert_eq!(
        video.rate,
        Rate {
            num: 30000,
            den: 1001
        }
    );
    assert_eq!(video.codec, "fraw");
    assert_eq!(
        (video.still, video.rotation, video.mirror),
        (false, 0, false)
    );
    assert_eq!(
        read.facts.duration,
        Time {
            ticks: 30 * 1001,
            scale: 30000
        }
    );
    assert_eq!(
        read.facts.timecode.map(|timecode| timecode.frame),
        Some(108_000)
    );
    assert_eq!(read.facts.reel.as_deref(), Some("B007"));
    let audio = read.facts.audio.as_ref().unwrap();
    assert_eq!((audio.rate, audio.channels), (48000, 1));
    assert_eq!(
        (read.source.as_str(), read.format.as_str(), read.frames),
        ("fake-raw", "fraw", 30)
    );
    // The sizes of the tiers are those that the plugin says: the whole divided, rounded up.
    assert_eq!(
        read.sizes,
        [
            (Tier::Full, 100, 50),
            (Tier::Half, 50, 25),
            (Tier::Quarter, 25, 13),
            (Tier::Eighth, 13, 7)
        ]
    );
    assert_eq!(read.metadata["camera_type"], "Fake Cinema Camera");
    assert_eq!(
        read.camera.0["tint"],
        SettingValue::Choice("none".to_owned())
    );
    assert_eq!(read.sidecar, None);
    assert_eq!(read.targets[0].id, "linear_rec2020");
    // The same is read as the facts of any media, by the registry that holds the plugin.
    let registry = Registry::new();
    registry.set(
        vec![Arc::new(PluginSource::new(Arc::clone(&fake.plugin)))],
        Vec::new(),
    );
    assert_eq!(probe_in(&registry, &path).unwrap(), read.facts);
}

#[test]
fn files_that_are_no_clips_are_refused_as_media_is() {
    let fake = fake(&[]);
    let missing = fake.source.probe(&fake.path("gone.fraw")).unwrap_err();
    assert_eq!(missing.reason(), "not_found");
    let broken = fake.path("broken.fraw");
    std::fs::write(&broken, "not a clip").unwrap();
    let error = fake.source.probe(&broken).unwrap_err();
    assert_eq!(error.reason(), "not_media");
    assert!(fake.source.open(&broken).is_err());
    // A plugin that refuses a file goes on.
    assert_eq!(fake.plugin.status().state, State::Running);
    // A size that no camera has is not believed, and the plugin that said it is ended.
    let vast = fake.clip("vast.fraw", &json!({"width": 100_000}));
    let error = fake.source.probe(&vast).unwrap_err();
    assert!(
        failure(&error).contains("it answered what it was not asked (a picture of 100000x36)"),
        "{error}"
    );
}

#[test]
fn a_frame_of_each_tier_is_the_picture_of_that_tier_with_its_number() {
    let fake = fake(&[]);
    let clip = fake.open();
    let made = fake::Clip::default();
    let settings = RawSettings::default();
    for (tier, divisor, width, height) in [
        (Tier::Full, 1, 64, 36),
        (Tier::Half, 2, 32, 18),
        (Tier::Quarter, 4, 16, 9),
        (Tier::Eighth, 8, 8, 5),
    ] {
        assert_eq!(clip.facts().size(tier), Some((width, height)));
        for number in [0, 5, 47] {
            let frame = clip
                .frame(&RawRequest {
                    tier,
                    ..whole(number, &settings)
                })
                .unwrap();
            let picture = &frame.picture;
            assert_eq!(
                (picture.frame, picture.width, picture.height, frame.tier),
                (number, width, height, tier)
            );
            // The first pixel says the frame and the tier; the last is the end of both ramps.
            let said = u16::try_from(number).unwrap();
            assert_eq!(picture.rgba(0, 0), [said, divisor, 0, 65535]);
            assert_eq!(
                picture.rgba(width - 1, height - 1),
                [65535, 65535, said * 257, 65535]
            );
            let expected = fake::pixels(
                &made,
                number,
                u32::from(divisor),
                fake::Look::default(),
                false,
            );
            assert!(picture.luma == expected, "{tier:?}, the frame {number}");
            assert_eq!(frame.color.gamut.as_deref(), Some("rec709"));
        }
    }
}

#[test]
fn the_settings_of_a_frame_change_its_picture() {
    let fake = fake(&[]);
    let clip = fake.open();
    let made = fake::Clip::default();
    let with = |settings: Value, pixels: RawPixels, target: Option<&str>| {
        let settings = RawSettings::of_json(&settings);
        clip.frame(&RawRequest {
            pixels,
            target,
            ..whole(7, &settings)
        })
        .unwrap()
    };
    let plain = with(json!({}), RawPixels::Rgba16, None).picture;
    assert_eq!(plain.rgba(63, 35), [65535, 65535, 7 * 257, 65535]);
    // A stop down halves every value; a stop up doubles it, cut at the most of a word.
    let darker = with(json!({"exposure": -1}), RawPixels::Rgba16, None).picture;
    assert_eq!(darker.rgba(63, 35), [32768, 32768, 900, 65535]);
    let brighter = with(json!({"exposure": 1}), RawPixels::Rgba16, None).picture;
    assert_eq!(brighter.rgba(63, 35), [65535, 65535, 2 * 7 * 257, 65535]);
    // Red alone; and the picture mirrored, its first pixel still its number.
    let red = with(json!({"tint": "red"}), RawPixels::Rgba16, None).picture;
    assert_eq!(red.rgba(63, 35), [65535, 0, 0, 65535]);
    let flipped = with(json!({"flip": true}), RawPixels::Rgba16, None).picture;
    assert_eq!(flipped.rgba(63, 35), [0, 65535, 7 * 257, 65535]);
    assert_eq!(flipped.rgba(1, 0), plain.rgba(62, 0));
    assert_eq!(flipped.rgba(0, 0), [7, 1, 0, 65535]);
    // In half floats nothing is cut: a stop up is twice the whole.
    let floats = with(json!({"exposure": 1}), RawPixels::RgbaF16, None);
    assert_eq!(
        floats.picture.format,
        columbina_media::PictureFormat::RgbaF16
    );
    assert_eq!(
        floats.picture.rgba(63, 35)[0],
        fake::half(2.0),
        "twice the whole"
    );
    let look = fake::Look {
        exposure: 1.0,
        ..fake::Look::default()
    };
    assert_eq!(floats.picture.luma, fake::pixels(&made, 7, 1, look, true));
    // Asked for by name, the colours are those of the target, whatever the settings say of
    // them.
    let target = with(
        json!({"tint": "red"}),
        RawPixels::RgbaF16,
        Some("linear_rec2020"),
    );
    assert_eq!(
        (target.color.gamut.as_deref(), target.color.gamma.as_deref()),
        (Some("rec2020"), Some("linear"))
    );
    assert_eq!(
        target.picture.luma,
        fake::pixels(&made, 7, 1, fake::Look::default(), true)
    );
}

#[test]
fn what_a_clip_does_not_have_is_refused_without_asking_its_plugin() {
    let fake = fake(&[]);
    let clip = fake.open();
    let settings = RawSettings::default();
    for number in [-1, 48, i64::MAX] {
        let error = clip.frame(&whole(number, &settings)).unwrap_err();
        assert!(
            matches!(error, MediaError::OutOfRange { frame, last: Some(47) } if frame == number),
            "{error}"
        );
    }
    let error = clip
        .frame(&RawRequest {
            target: Some("log_c"),
            ..whole(0, &settings)
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "the clip is not developed to log_c");
    assert_eq!(error.reason(), "unsupported");
}

#[test]
fn several_frames_are_developed_at_once() {
    // Each frame takes half a second: four at once take about that, and one after another two
    // seconds.
    let fake = fake(&["--slow-ms", "500"]);
    let clip: Arc<dyn RawClip> = Arc::from(fake.open());
    let started = Instant::now();
    let asking: Vec<_> = (0..4)
        .map(|number| {
            let clip = Arc::clone(&clip);
            std::thread::spawn(move || {
                let settings = RawSettings::default();
                clip.frame(&whole(number, &settings)).unwrap().picture.frame
            })
        })
        .collect();
    let numbers: Vec<i64> = asking
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    assert_eq!(numbers, [0, 1, 2, 3]);
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(fake.pids().len(), 1);
}

#[test]
fn a_frame_that_is_cancelled_ends_at_once_and_its_plugin_goes_on() {
    // Each frame takes two seconds: one that is cancelled ends long before.
    let fake = fake(&["--slow-ms", "2000"]);
    let clip = fake.open();
    let pids = fake.pids();
    let cancel = Cancel::new();
    let canceller = {
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            cancel.cancel();
        })
    };
    let settings = RawSettings::default();
    let started = Instant::now();
    let error = clip
        .frame(&RawRequest {
            cancel: Some(&cancel),
            ..whole(3, &settings)
        })
        .unwrap_err();
    assert!(matches!(error, MediaError::Cancelled), "{error}");
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "{:?}",
        started.elapsed()
    );
    canceller.join().unwrap();
    // The plugin was told, and gave the frame up; it is the same process, and develops on.
    let frame = clip.frame(&whole(4, &settings)).unwrap();
    assert_eq!(frame.picture.rgba(0, 0)[0], 4);
    assert_eq!(fake.pids(), pids);
}

#[test]
fn a_plugin_that_crashes_fails_its_frames_and_is_started_again_after_its_wait() {
    // A wait that a busy machine does not outlast before the frame that is to fail within it.
    let wait = Duration::from_secs(2);
    let fake = fake_with(&["--crash-at", "5", "--once", "once"], |launch| {
        launch.backoff.first = wait;
    });
    let clip = fake.open();
    let settings = RawSettings::default();
    assert_eq!(clip.frame(&whole(4, &settings)).unwrap().picture.frame, 4);
    let first = fake.pids();
    // The frame at which it crashes fails, and says that the plugin ended.
    let error = clip.frame(&whole(5, &settings)).unwrap_err();
    assert!(failure(&error).contains("it ended"), "{error}");
    // Within its wait, every frame fails at once, saying when it is started again.
    let started = Instant::now();
    let error = clip.frame(&whole(6, &settings)).unwrap_err();
    assert!(
        failure(&error).contains("it is started again in "),
        "{error}"
    );
    assert!(started.elapsed() < wait, "{:?}", started.elapsed());
    let status = fake.plugin.status();
    assert_eq!((status.state, status.pids.len()), (State::Failed, 0));
    assert!(status.problem.unwrap().contains("it ended"));
    // After it, the clip is opened in a new process, which develops the frame.
    std::thread::sleep(wait + Duration::from_millis(100));
    let frame = clip.frame(&whole(5, &settings)).unwrap();
    assert_eq!(frame.picture.rgba(0, 0)[0], 5);
    let second = fake.pids();
    assert_eq!(second.len(), 1);
    assert_ne!(second, first);
    assert_eq!(fake.plugin.status().problem, None);
}

#[test]
fn a_plugin_that_hangs_is_ended_when_the_time_of_its_frame_is_out() {
    let fake = fake_with(
        &["--hang-at", "3", "--once", "once", "--heartbeat", "beat"],
        |launch| launch.timeouts.frame = Duration::from_millis(400),
    );
    let clip = fake.open();
    let settings = RawSettings::default();
    let started = Instant::now();
    let error = clip.frame(&whole(3, &settings)).unwrap_err();
    let took = started.elapsed();
    assert_eq!(
        failure(&error),
        "the plugin fake-raw failed: it did not answer frame in time, and was ended"
    );
    assert!(
        took >= Duration::from_millis(400) && took < Duration::from_secs(5),
        "{took:?}"
    );
    // Its process is gone, not left to hang.
    assert_eq!(fake.pids(), [] as [u32; 0]);
    assert!(stops_growing(&fake.path("beat")));
    // And another is started, once its wait is over.
    wait_until("the plugin is started again", || {
        clip.frame(&whole(3, &settings)).is_ok()
    });
    assert_eq!(fake.pids().len(), 1);
}

#[test]
fn what_is_no_message_where_an_answer_is_to_be_ends_the_plugin() {
    let fake = fake(&["--garbage-at", "2", "--once", "once"]);
    let clip = fake.open();
    let settings = RawSettings::default();
    let error = clip.frame(&whole(2, &settings)).unwrap_err();
    assert!(
        failure(&error).contains("it wrote what is no message of the protocol"),
        "{error}"
    );
    wait_until("the plugin is started again", || {
        clip.frame(&whole(2, &settings)).is_ok()
    });
}

#[test]
fn a_frame_of_another_size_than_was_asked_is_not_believed() {
    // A picture of half the width, with the bytes of one: it is read, and refused.
    let fake = fake(&["--lie-at", "2", "--once", "once"]);
    let clip = fake.open();
    let settings = RawSettings::default();
    let error = clip.frame(&whole(2, &settings)).unwrap_err();
    assert_eq!(
        failure(&error),
        "the plugin fake-raw failed: it answered what it was not asked (the frame 2 of 32x36 in \
         rgba16, of 9216 bytes, where the frame 2 of 64x36 in rgba16 was asked), and was ended"
    );
    assert_eq!(fake.pids(), [] as [u32; 0]);
    wait_until("the plugin is started again", || {
        clip.frame(&whole(2, &settings)).is_ok()
    });
    // More bytes than the picture that was asked has: not one of them is read.
    let fake = self::fake(&["--bloat-at", "2", "--once", "once"]);
    let clip = fake.open();
    let error = clip.frame(&whole(2, &settings)).unwrap_err();
    assert!(
        failure(&error).contains("a payload of 18448 bytes, where 18432 is the most"),
        "{error}"
    );
}

#[test]
fn a_plugin_that_greets_wrongly_cannot_be_used_and_is_not_started_again() {
    for (way, why) in [
        (
            "wrong-id",
            "it says that it is the plugin \"another-raw\", and its manifest says \"fake-raw\"",
        ),
        (
            "major-2",
            "it speaks version 2 of the protocol of plugins, and this engine speaks version 1",
        ),
        (
            "refuse",
            "it refused the greeting of this engine: the fake plugin greets no engine",
        ),
    ] {
        let fake = fake_with(&["--hello", way, "--heartbeat", "beat"], |_| {});
        let error = fake.plugin.start().unwrap_err();
        assert_eq!(
            failure(&error),
            format!("the plugin fake-raw failed: it cannot be used: {why}")
        );
        let status = fake.plugin.status();
        assert_eq!((status.state, status.pids.len()), (State::Unusable, 0));
        assert_eq!(status.problem.as_deref(), Some(why));
        // Its process was ended, and none is started when it is asked again.
        assert!(stops_growing(&fake.path("beat")), "{way}");
        let before = length(&fake.path("beat"));
        assert!(fake.plugin.start().is_err());
        assert_eq!(length(&fake.path("beat")), before, "{way}");
    }
    // A manifest that claims files that the plugin does not read.
    let fake = fake_with(&[], |launch| launch.extensions.push("braw".to_owned()));
    let error = fake.plugin.start().unwrap_err();
    assert!(
        failure(&error)
            .contains("its manifest claims files of .braw, which it does not say that it reads"),
        "{error}"
    );
}

#[test]
fn a_plugin_that_does_not_greet_in_time_or_greets_with_no_message_failed() {
    let silent = fake_with(&["--hello", "silent"], |launch| {
        launch.timeouts.hello = Duration::from_millis(400);
    });
    let started = Instant::now();
    let error = silent.plugin.start().unwrap_err();
    assert_eq!(
        failure(&error),
        "the plugin fake-raw failed: it did not answer hello in time, and was ended"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(silent.plugin.status().state, State::Failed);
    let garbage = fake(&["--hello", "garbage"]);
    let error = garbage.plugin.start().unwrap_err();
    assert!(
        failure(&error).contains("it wrote what is no message of the protocol"),
        "{error}"
    );
    assert_eq!(garbage.plugin.status().state, State::Failed);
}

#[test]
fn a_plugin_that_answers_one_request_at_a_time_runs_as_a_few_processes() {
    let fake = fake(&["--serial", "--slow-ms", "1000"]);
    let path = fake.clip("a.fraw", &json!({}));
    let clips: Vec<Arc<dyn RawClip>> = (0..3)
        .map(|_| Arc::from(fake.source.open(&path).unwrap()))
        .collect();
    // Each clip was opened in a process of its own: as many as the plugin says may run.
    let mut pids = fake.pids();
    pids.sort_unstable();
    pids.dedup();
    assert_eq!(pids.len(), 3);
    // So their frames are developed at once, though each process develops one at a time: in
    // about a second, and one after another in three.
    let started = Instant::now();
    let asking: Vec<_> = clips
        .iter()
        .enumerate()
        .map(|(at, clip)| {
            let clip = Arc::clone(clip);
            let number = i64::try_from(at).unwrap();
            std::thread::spawn(move || {
                let settings = RawSettings::default();
                clip.frame(&whole(number, &settings)).unwrap().picture.frame
            })
        })
        .collect();
    let numbers: Vec<i64> = asking
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    assert_eq!(numbers, [0, 1, 2]);
    assert!(
        started.elapsed() < Duration::from_millis(2500),
        "{:?}",
        started.elapsed()
    );
    // A fourth clip is opened in the first process again.
    let _fourth = fake.source.open(&path).unwrap();
    assert_eq!(fake.pids().len(), 3);
}

#[test]
fn the_sound_of_a_clip_is_read_in_samples() {
    let fake = fake(&[]);
    let clip = fake.open();
    let sound = clip.facts().sound.unwrap();
    // 48 frames at 24 a second: two seconds.
    assert_eq!(
        (sound.rate, sound.channels, sound.frames),
        (48000, 2, 96000)
    );
    let read = clip.audio(1000, 480, None).unwrap();
    assert_eq!((read.start, read.rate, read.channels), (1000, 48000, 2));
    let expected: Vec<u32> = (1000..1480)
        .flat_map(|at| [fake::sample(at, 0), fake::sample(at, 1)])
        .map(f32::to_bits)
        .collect();
    let bits: Vec<u32> = read.samples.iter().copied().map(f32::to_bits).collect();
    assert_eq!(bits, expected);
    // At the end there are fewer than were asked for; beyond it, none.
    let last = clip.audio(95_990, 480, None).unwrap();
    assert_eq!(last.samples.len(), 10 * 2);
    assert_eq!(clip.audio(96_000, 480, None).unwrap().samples.len(), 0);
    let error = clip.audio(96_001, 1, None).unwrap_err();
    assert_eq!(error.reason(), "out_of_range");
    // A clip without sound has none to read.
    let silent = fake
        .source
        .open(&fake.clip("silent.fraw", &json!({"channels": 0})))
        .unwrap();
    assert_eq!(silent.facts().facts.audio, None);
    assert_eq!(
        silent.audio(0, 1, None).unwrap_err().reason(),
        "unsupported"
    );
}

#[test]
fn the_sidecar_of_a_clip_is_read_and_written_through_its_plugin() {
    let fake = fake(&[]);
    let path = fake.clip("a.fraw", &json!({}));
    assert_eq!(fake.source.sidecar(&path).unwrap(), None);
    let settings = RawSettings::of_json(&json!({"exposure": 0.5, "tint": "red"}));
    fake.source.write_sidecar(&path, &settings).unwrap();
    // It is a file beside the clip, which the plugin wrote.
    let beside = fake::sidecar_path(&path);
    let written: Value = serde_json::from_str(&std::fs::read_to_string(beside).unwrap()).unwrap();
    assert_eq!(written, json!({"exposure": 0.5, "tint": "red"}));
    assert_eq!(fake.source.sidecar(&path).unwrap(), Some(settings.clone()));
    // And what it says is told with the clip.
    assert_eq!(fake.source.probe(&path).unwrap().sidecar, Some(settings));
}

#[test]
fn what_a_plugin_writes_on_stderr_is_logged_with_its_name() {
    let logged = Arc::new(Mutex::new(Vec::new()));
    let fake = fake_with(&["--say", "FakeRaw: 1 device found"], |launch| {
        let logged = Arc::clone(&logged);
        launch.log = Some(Arc::new(move |event: &str, fields: &Value| {
            logged
                .lock()
                .unwrap()
                .push((event.to_owned(), fields.clone()));
        }));
    });
    fake.plugin.start().unwrap();
    let pid = fake.pids()[0];
    wait_until("what it said is logged", || {
        logged
            .lock()
            .unwrap()
            .iter()
            .any(|(event, _)| event == "plugin_said")
    });
    let logged = logged.lock().unwrap().clone();
    let said = logged
        .iter()
        .find(|(event, _)| event == "plugin_said")
        .unwrap();
    assert_eq!(
        said.1,
        json!({"plugin": "fake-raw", "pid": pid, "line": "FakeRaw: 1 device found"})
    );
    let started = logged
        .iter()
        .find(|(event, _)| event == "plugin_started")
        .unwrap();
    assert_eq!(started.1["version"], "0.1.0");
}

#[test]
fn a_plugin_that_is_stopped_or_let_go_leaves_no_process_behind() {
    // Told to end, it ends.
    let fake = fake(&["--heartbeat", "beat"]);
    fake.plugin.start().unwrap();
    wait_until("the plugin runs", || length(&fake.path("beat")) > 0);
    fake.plugin.stop();
    assert!(stops_growing(&fake.path("beat")));
    assert_eq!(fake.plugin.status().state, State::Stopped);
    assert!(failure(&fake.plugin.start().unwrap_err()).contains("it was stopped"));
    // One that does not end when it is told, nor when its stdin closes, is ended.
    let lingering = fake_with(&["--linger", "--heartbeat", "beat"], |launch| {
        launch.timeouts.bye = Duration::from_millis(300);
    });
    lingering.plugin.start().unwrap();
    wait_until("the plugin runs", || length(&lingering.path("beat")) > 0);
    let started = Instant::now();
    lingering.plugin.stop();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(stops_growing(&lingering.path("beat")));
    // And one that is let go with its clips is ended as they go.
    let dropped = self::fake(&["--heartbeat", "beat"]);
    let clip = dropped.open();
    let beat = dropped.path("beat");
    wait_until("the plugin runs", || length(&beat) > 0);
    let Fake {
        dir,
        plugin,
        source,
    } = dropped;
    drop((clip, source, plugin));
    assert!(stops_growing(&beat));
    drop(dir);
}

#[test]
fn camera_raw_is_never_given_to_libav() {
    let fake = fake(&[]);
    let registry = Registry::new();
    registry.set(
        vec![Arc::new(PluginSource::new(Arc::clone(&fake.plugin)))],
        Vec::new(),
    );
    // A file of a format that a plugin of this registry reads is read by it, whatever its
    // case; one that no plugin reads is libav's, which finds no media in it.
    let clip = fake.clip("A001.FRAW", &json!({}));
    assert_eq!(
        probe_in(&registry, &clip).unwrap().video.unwrap().codec,
        "fraw"
    );
    let text = fake.clip("a.txt", &json!({}));
    assert_eq!(
        probe_in(&registry, &text).unwrap_err().reason(),
        "not_media"
    );
    // Blackmagic RAW, whose plugin is not there: refused by the name of the plugin, by
    // whatever would read it. The file here is an MP4 by its bytes, which libav would open.
    let braw = fake.path("A001_C012.braw");
    std::fs::write(&braw, b"\0\0\0\x18ftypmp42").unwrap();
    let message = "it is Blackmagic RAW, which the plugin Blackmagic RAW (blackmagic-raw) reads, \
                   and that plugin is not installed";
    for error in [
        probe_in(&registry, &braw).unwrap_err(),
        probe(&braw).unwrap_err(),
        VideoDecoder::open(&braw, Hardware::Auto).err().unwrap(),
        registry.open(&braw).err().unwrap(),
    ] {
        assert_eq!(error.reason(), "needs_plugin");
        assert_eq!(error.to_string(), message);
    }
    // One that is not there is not there, whatever would read it.
    let gone = fake.path("gone.braw");
    assert_eq!(probe(&gone).unwrap_err().reason(), "not_found");
    assert_eq!(
        probe_in(&registry, &gone).unwrap_err().reason(),
        "not_found"
    );
    // Where a plugin is installed and cannot be used, the refusal says why.
    registry.set(
        Vec::new(),
        vec![(
            "blackmagic-raw".to_owned(),
            "its manifest names no program".to_owned(),
        )],
    );
    let error = probe_in(&registry, &braw).unwrap_err();
    assert!(
        error
            .to_string()
            .ends_with("and that plugin cannot be used: its manifest names no program"),
        "{error}"
    );
}
