//! The sound of camera raw, read as the sound of any file, through the fake plugin of the tests
//! (`fake-plugin/fake.rs`, which cargo builds with these tests): its samples are the tone of the
//! fake exactly, from wherever they are sought; whoever reads sound by the path of a file finds
//! its one stream through the source that claims it; it is made mono, or another rate, when it
//! is asked so; and a plugin that reads no sound, or that dies as its sound is read, is told of
//! by the file, and its pictures are still developed.
//!
//! The bounds of this file, each a guess until it is first run:
//!
//! | what | bound |
//! |---|---|
//! | a mono sound made of left and right, against `0.7071 (L + R)` | 1e-6 |
//! | the amplitude of a tone of 0.5 made 44.1 kHz, by the Goertzel filter | 5e-3 |
//! | what is left of the other tone in a channel made 44.1 kHz | 1e-3 |

#[path = "../fake-plugin/fake.rs"]
mod fake;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use columbina_media::plugin::{Backoff, Launch, Plugin, PluginSource};
use columbina_media::raw::{self, RawPixels, RawRequest, RawSettings, RawSource, Tier};
use columbina_media::{
    sounds, AudioDecoder, AudioFormat, AudioStreams, SoundStream, Sounds, Unheard,
};
use serde_json::{json, Value};

/// A mono sound made of left and right, against `0.7071 (L + R)`.
const MONO: f32 = 1e-6;
/// The amplitude of a tone of 0.5 made 44.1 kHz.
const AMPLITUDE: f64 = 5e-3;
/// What is left of the other tone in a channel made 44.1 kHz.
const LEFT_OVER: f64 = 1e-3;

/// A fake plugin in a folder of its own, where its clips are made too.
struct Fake {
    dir: tempfile::TempDir,
    source: Arc<PluginSource>,
}

/// A fake plugin started with `args`.
fn fake(args: &[&str]) -> Fake {
    let dir = tempfile::tempdir().unwrap();
    let program = PathBuf::from(env!("CARGO_BIN_EXE_columbina-media-fake-plugin"));
    let mut launch = Launch::new("fake-raw", program, dir.path().to_owned());
    "Fake RAW".clone_into(&mut launch.name);
    launch.extensions = vec!["fraw".to_owned()];
    launch.args = args.iter().map(|&arg| arg.to_owned()).collect();
    launch.backoff = Backoff {
        first: Duration::from_millis(200),
        most: Duration::from_secs(2),
    };
    let source = Arc::new(PluginSource::new(Plugin::new(launch)));
    Fake { dir, source }
}

impl Fake {
    /// A clip of its folder, which its file says as `said` does.
    fn clip(&self, name: &str, said: &Value) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, said.to_string()).unwrap();
        path
    }

    /// The clip of two seconds of stereo that every member of is left out of, its sound open.
    fn sound(&self, format: Option<AudioFormat>) -> AudioDecoder {
        let clip = self.source.open(&self.clip("a.fraw", &json!({}))).unwrap();
        AudioDecoder::of_raw(clip, format).unwrap()
    }
}

/// Everything that a decoder gives from where it is: the first sample, and the floats.
fn all(decoder: &mut AudioDecoder) -> (i64, Vec<f32>) {
    let mut first = None;
    let mut data = Vec::new();
    while let Some(run) = decoder.next().unwrap() {
        first.get_or_insert(run.start);
        data.extend(run.data);
    }
    (first.unwrap_or(0), data)
}

/// The tone of the fake from the sample `from` to `to`, in `channels` channels, as bits.
fn tone(from: i64, to: i64, channels: u16) -> Vec<u32> {
    (from..to)
        .flat_map(|at| (0..channels).map(move |channel| fake::sample(at, channel).to_bits()))
        .collect()
}

/// Floats as bits, which compare exactly.
fn bits(data: &[f32]) -> Vec<u32> {
    data.iter().copied().map(f32::to_bits).collect()
}

/// The amplitude of the sine of `hertz` in samples at `rate`, by the Goertzel filter.
#[allow(clippy::cast_precision_loss, reason = "a few seconds of samples")]
fn amplitude(wave: &[f32], hertz: f64, rate: f64) -> f64 {
    let step = std::f64::consts::TAU * hertz / rate;
    let coefficient = 2.0 * step.cos();
    let (mut before, mut last) = (0.0_f64, 0.0_f64);
    for &sample in wave {
        let next = f64::from(sample) + coefficient * last - before;
        before = last;
        last = next;
    }
    let power = last * last + before * before - coefficient * last * before;
    2.0 * power.max(0.0).sqrt() / wave.len() as f64
}

/// Channel `channel` of interleaved samples of `channels` channels.
fn channel(data: &[f32], channels: usize, channel: usize) -> Vec<f32> {
    data.iter()
        .skip(channel)
        .step_by(channels)
        .copied()
        .collect()
}

/// Wait until `done`, for 10 s at most.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What is noted of the sound of `path`.
fn unheard_of(path: &Path) -> Option<Unheard> {
    columbina_media::unheard()
        .into_iter()
        .find(|unheard| unheard.path == path)
}

#[test]
fn the_sound_of_a_clip_of_camera_raw_is_the_tone_of_its_plugin_sample_for_sample() {
    let fake = fake(&[]);
    let mut decoder = fake.sound(None);
    let stereo = AudioFormat {
        rate: 48000,
        channels: 2,
    };
    assert_eq!((decoder.format(), decoder.source()), (stereo, stereo));
    assert_eq!(decoder.start().ticks, 0, "it starts with its first picture");
    // 48 frames at 24 a second: two seconds, every sample of them.
    let (start, data) = all(&mut decoder);
    assert_eq!(start, 0);
    assert_eq!(bits(&data), tone(0, 96_000, 2));
    // Sought, the first sample given is the one sought, wherever it is.
    for sought in [47_999, 4096, 95_990, 1] {
        decoder.seek(sought).unwrap();
        let run = decoder.next().unwrap().unwrap();
        assert_eq!(run.start, sought);
        let end = (sought + 100).min(96_000);
        let length = usize::try_from(end - sought).unwrap() * 2;
        assert_eq!(bits(&run.data[..length]), tone(sought, end, 2), "{sought}");
    }
    // Before its first sample, silence up to it.
    decoder.seek(-10).unwrap();
    let run = decoder.next().unwrap().unwrap();
    assert_eq!((run.start, run.data.len()), (-10, 20));
    assert!(run.data.iter().all(|&sample| sample == 0.0));
    assert_eq!(decoder.next().unwrap().unwrap().start, 0);
    // Past its end, nothing.
    decoder.seek(96_000).unwrap();
    assert_eq!(decoder.next().unwrap(), None);
}

#[test]
fn the_sound_of_camera_raw_is_made_mono_or_another_rate_when_it_is_asked_so() {
    let fake = fake(&[]);
    let stereo = all(&mut fake.sound(None)).1;
    let mono = AudioFormat {
        rate: 48000,
        channels: 1,
    };
    let (_, made) = all(&mut fake.sound(Some(mono)));
    assert_eq!(made.len(), 96_000);
    for (made, pair) in made.iter().zip(stereo.as_chunks::<2>().0) {
        let mean = std::f32::consts::FRAC_1_SQRT_2 * (pair[0] + pair[1]);
        assert!((made - mean).abs() <= MONO, "{made} is not {mean}");
    }
    // At 44.1 kHz: as long, each tone in its channel as loud as it was, and nothing of the other.
    let cd = AudioFormat {
        rate: 44100,
        channels: 2,
    };
    let mut decoder = fake.sound(Some(cd));
    assert_eq!(decoder.format(), cd);
    let (start, made) = all(&mut decoder);
    assert_eq!((start, made.len()), (0, 88_200 * 2));
    // A second from a tenth of a second in.
    let second = &made[4410 * 2..48_510 * 2];
    let (left, right) = (channel(second, 2, 0), channel(second, 2, 1));
    assert!((amplitude(&left, 440.0, 44100.0) - 0.5).abs() <= AMPLITUDE);
    assert!((amplitude(&right, 880.0, 44100.0) - 0.5).abs() <= AMPLITUDE);
    assert!(amplitude(&left, 880.0, 44100.0) <= LEFT_OVER);
    assert!(amplitude(&right, 440.0, 44100.0) <= LEFT_OVER);
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "the sources of the process are set by one test alone, and asked each thing in turn"
)]
fn whoever_reads_sound_by_the_path_of_a_file_of_camera_raw_reads_it_through_its_source() {
    // The sources of the process are set here and nowhere else in this file.
    let reading = fake(&[]);
    raw::shared().set(
        vec![Arc::clone(&reading.source) as Arc<dyn RawSource>],
        Vec::new(),
    );
    let path = reading.clip("A001.fraw", &json!({}));
    // Its one stream, numbered 0, as its plugin says it.
    assert_eq!(
        sounds(&path).unwrap(),
        Sounds {
            best: Some(0),
            streams: vec![SoundStream {
                index: 0,
                channels: 2,
                layout: None,
                rate: 48000,
                codec: "pcm_s24le".to_owned(),
            }],
        }
    );
    assert_eq!(columbina_media::sound_start(&path).unwrap().ticks, 0);
    assert_eq!(columbina_media::video_start(&path).unwrap().ticks, 0);
    let first = |decoder: &mut AudioDecoder| bits(&decoder.next().unwrap().unwrap().data);
    let mut opened = AudioDecoder::open(&path, None).unwrap();
    assert_eq!(first(&mut opened), tone(0, 4096, 2));
    let mut unmixed = AudioDecoder::open_unmixed(&path, 0, None).unwrap();
    assert_eq!(first(&mut unmixed), tone(0, 4096, 2));
    let mut stream = AudioDecoder::open_stream(&path, 0, None).unwrap();
    assert_eq!(first(&mut stream), tone(0, 4096, 2));
    for other in [
        AudioDecoder::open_stream(&path, 1, None).err().unwrap(),
        AudioDecoder::open_unmixed(&path, 1, None).err().unwrap(),
    ] {
        assert_eq!(other.reason(), "no_streams");
    }
    let mut streams = AudioStreams::open_unmixed(&path, &[1, 0], None).unwrap();
    assert_eq!(
        (streams.len(), streams.place(0), streams.place(1)),
        (1, Some(0), None)
    );
    assert_eq!(streams.start().ticks, 0);
    assert_eq!(
        bits(&streams.next(0).unwrap().unwrap().data),
        tone(0, 4096, 2)
    );
    let none = AudioStreams::open_unmixed(&path, &[1], None).unwrap();
    assert_eq!((none.len(), none.place(0)), (0, None));
    assert_eq!(unheard_of(&path), None);

    // A plugin that reads no sound: its pictures are developed, and its sound is refused, why
    // kept by the file.
    let old = fake(&["--no-audio"]);
    raw::shared().set(
        vec![Arc::clone(&old.source) as Arc<dyn RawSource>],
        Vec::new(),
    );
    let path = old.clip("A002.fraw", &json!({}));
    let error = AudioDecoder::open(&path, None).err().unwrap();
    assert_eq!(error.reason(), "unsupported");
    assert_eq!(error.to_string(), "the plugin of the clip reads no sound");
    assert_eq!(
        unheard_of(&path),
        Some(Unheard {
            path: path.clone(),
            reason: "unsupported",
            plugin: None,
            message: "the plugin of the clip reads no sound".to_owned(),
        })
    );
    let settings = RawSettings::default();
    let developed = raw::shared()
        .open(&path)
        .unwrap()
        .frame(&RawRequest {
            frame: 0,
            tier: Tier::Full,
            pixels: RawPixels::Rgba16,
            settings: &settings,
            target: None,
            cancel: None,
            best: false,
        })
        .unwrap();
    assert_eq!(
        (developed.picture.width, developed.picture.height),
        (64, 36)
    );
    // Its facts still say the sound that the file holds.
    assert_eq!(
        columbina_media::probe(&path)
            .unwrap()
            .audio
            .unwrap()
            .channels,
        2
    );

    // A plugin that dies as the sound is read: the read fails, saying so, and the file is
    // noted; once the plugin is started again, its sound is read again, and nothing is noted.
    let dir = tempfile::tempdir().unwrap();
    let once = dir.path().join("crashed");
    let dying = fake(&[
        "--crash-at-sample",
        "5000",
        "--once",
        once.to_str().unwrap(),
    ]);
    raw::shared().set(
        vec![Arc::clone(&dying.source) as Arc<dyn RawSource>],
        Vec::new(),
    );
    let path = dying.clip("A003.fraw", &json!({}));
    let mut decoder = AudioDecoder::open(&path, None).unwrap();
    assert_eq!(decoder.next().unwrap().unwrap().start, 0);
    let error = decoder.next().unwrap_err();
    assert_eq!(error.reason(), "plugin", "{error}");
    let noted = unheard_of(&path).unwrap();
    assert_eq!(
        (noted.reason, noted.plugin.as_deref()),
        ("plugin", Some("fake-raw"))
    );
    let mut again = None;
    wait_until("the sound is read again", || {
        again = decoder.next().ok().flatten();
        again.is_some()
    });
    let again = again.unwrap();
    assert_eq!(again.start, 4096);
    assert_eq!(bits(&again.data), tone(4096, 8192, 2));
    assert_eq!(unheard_of(&path), None);
    raw::shared().set(Vec::new(), Vec::new());
}
