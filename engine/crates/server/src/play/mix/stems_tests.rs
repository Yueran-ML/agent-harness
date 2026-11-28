//! The reader of a clip's stems: the original where a block is not made, the stems mixed in
//! where it is, made the rate of the timeline where that is not 48 kHz, the Leveler's envelope
//! after the mix, and the feeds that open it.
//!
//! Bounds of these tests, guessed until they are run:
//!
//! | bound | what |
//! |---|---|
//! | `2e-3` | half the original at 48 kHz, made 44.1 kHz by `media_io::resample`, is within this of half the original that swresample made 44.1 kHz, sample by sample (two windowed sincs of a tone of 1 kHz and one of 500 Hz) |
//! | `1e-5` | a gain of the envelope is within this of what it should be |

use std::path::Path;
use std::sync::Arc;

use columbina_ai::sound::mix::Mix;
use columbina_audio::feed::{ClipFeed, ClipSource};
use columbina_model::audio::sound_ai::{DialogueLeveler, SoundAi, VoiceIsolation};
use columbina_model::{Media, Project};

use super::{steps, ClipReader, StemsReader};
use crate::play::mix::reader::{Layout, Reader};
use crate::play::mix::{Feed, Readers};
use crate::video_ai::sound::plan::{
    leveler_id, stems_id, Plan, Process, ENCODING, LEVELER_CHUNK, RATE, STEMS_CHUNK,
};
use crate::video_ai::store::{Series, SeriesId, Stores};

/// How near half the original, made 44.1 kHz by the reader of the stems, is to half the original
/// that swresample made 44.1 kHz.
const RESAMPLED: f32 = 2e-3;

/// How near a gain of the envelope is to what it should be.
const GAIN: f32 = 1e-5;

/// The voice of Voice Isolation, not strong.
const VOICE: Process = Process::Voice { strong: false };

/// A WAV of 16 bits, stereo, at 48 kHz, of `frames` frames that `sample` gives.
fn wav(path: &Path, frames: u32, sample: impl Fn(u32) -> [i16; 2]) {
    let data = frames * 4;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend(b"RIFF");
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(48000_u32.to_le_bytes());
    bytes.extend((48000_u32 * 4).to_le_bytes());
    bytes.extend(4_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data.to_le_bytes());
    for n in 0..frames {
        for side in sample(n) {
            bytes.extend(side.to_le_bytes());
        }
    }
    std::fs::write(path, bytes).unwrap();
}

/// A tone of 1 kHz at half the full scale on the left, of 500 Hz at a quarter on the right.
#[allow(clippy::cast_possible_truncation, reason = "the samples of a test")]
fn tone(n: u32) -> [i16; 2] {
    let at = f64::from(n) / 48_000.0;
    let left = (std::f64::consts::TAU * 1_000.0 * at).sin() * 16_384.0;
    let right = (std::f64::consts::TAU * 500.0 * at).sin() * 8_192.0;
    [left as i16, right as i16]
}

/// The tone of `seconds` seconds in a WAV in `dir`; none where the media of the tests cannot be
/// made (libav is not there).
fn toned(dir: &Path, seconds: u32) -> Option<std::path::PathBuf> {
    crate::test_media::media(crate::test_media::Sample::Wav)?;
    let path = dir.join(format!("tone-{seconds}.wav"));
    wav(&path, seconds * 48_000, tone);
    Some(path)
}

/// The sample project whose media is the file at `path`, its clip `c2` on track A1 with `sound`.
fn project_of(path: &Path, sound: Option<SoundAi>) -> Project {
    let mut project = Project::sample();
    project.media[0].path = path.to_string_lossy().into_owned();
    project.media[0].facts = columbina_media::probe(path).unwrap();
    project.timelines[0].tracks[1].clips[0].ai.sound = sound;
    project
}

/// The media of the file at `path`.
fn media_of(path: &Path) -> Media {
    Media::clone(&project_of(path, None).media[0])
}

/// Each of `items` put into the series of `id`, of chunks of `chunk`, each a run of samples
/// written as the series keeps them.
fn put(stores: &Stores, id: &SeriesId, chunk: u32, items: &[(i64, &[f32])]) {
    let series = Series::open(stores, id, chunk, ENCODING).unwrap();
    for (item, samples) in items {
        let bytes: Vec<u8> = samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        series.put(*item, &bytes).unwrap();
    }
    series.flush().unwrap();
}

/// The plan of Voice Isolation of `amount` (0 to 1) of `media` in two channels.
fn isolating(media: &Media, amount: f32) -> Plan {
    Plan {
        process: Some(VOICE),
        stems: Some(stems_id(media, &VOICE, RATE, 2)),
        leveler: None,
        mix: Mix::Isolation { amount },
    }
}

/// The stereo reader of `media` at `rate`.
fn reader_of(media: &Media, rate: u32) -> Reader {
    Reader::new(media, rate, &Layout::Auto(2)).unwrap()
}

#[test]
fn the_steps_of_a_rate_last_as_long_at_48_khz_and_at_it() {
    assert_eq!(steps(48_000), (1, 1));
    assert_eq!(steps(44_100), (160, 147));
    assert_eq!(steps(96_000), (1, 2));
    assert_eq!(steps(32_000), (3, 2));
}

#[test]
fn a_block_not_made_yet_gives_the_original_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = toned(dir.path(), 2) else {
        return;
    };
    let media = media_of(&path);
    let stores = Arc::new(Stores::in_memory());
    let mut reader = StemsReader::new(
        reader_of(&media, RATE),
        isolating(&media, 1.0),
        Arc::clone(&stores),
        RATE,
    );
    let read = reader.read(1_000..5_800).unwrap();
    let original = reader_of(&media, RATE).read(1_000..5_800).unwrap();
    assert!(original.iter().any(|sample| sample.abs() > 0.1));
    assert_eq!(read, original);
}

#[test]
fn where_its_block_is_made_the_stems_are_mixed_in_and_after_it_the_original_is_heard() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = toned(dir.path(), 12) else {
        return;
    };
    let media = media_of(&path);
    let stores = Arc::new(Stores::in_memory());
    // A voice of silence in the first block of 10 s; the second not made.
    let silence = vec![0.0; 480_000 * 2];
    let id = stems_id(&media, &VOICE, RATE, 2);
    put(&stores, &id, STEMS_CHUNK, &[(0, &silence)]);
    let mut reader = StemsReader::new(
        reader_of(&media, RATE),
        isolating(&media, 1.0),
        stores,
        RATE,
    );
    let read = reader.read(478_000..482_000).unwrap();
    let original = reader_of(&media, RATE).read(478_000..482_000).unwrap();
    assert_eq!(read[..4_000], vec![0.0; 4_000]);
    assert_eq!(read[4_000..], original[4_000..]);
    assert!(original[4_000..].iter().any(|sample| sample.abs() > 0.1));
}

#[test]
fn a_block_that_holds_other_stems_or_channels_is_not_mixed() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = toned(dir.path(), 2) else {
        return;
    };
    let media = media_of(&path);
    let stores = Arc::new(Stores::in_memory());
    // Three samples: not a whole number of stereo frames of one stem.
    let id = stems_id(&media, &VOICE, RATE, 2);
    put(&stores, &id, STEMS_CHUNK, &[(0, &[0.0, 0.0, 0.0])]);
    let mut reader = StemsReader::new(
        reader_of(&media, RATE),
        isolating(&media, 1.0),
        stores,
        RATE,
    );
    let read = reader.read(0..960).unwrap();
    assert_eq!(read, reader_of(&media, RATE).read(0..960).unwrap());
}

#[test]
fn on_a_timeline_of_44_1_khz_the_stems_are_made_its_rate_where_the_read_lies() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = toned(dir.path(), 2) else {
        return;
    };
    let media = media_of(&path);
    // The voice is half the original at 48 kHz: the isolated voice at 44.1 kHz is half the
    // original at 44.1 kHz, sample for sample, if it lies where it should.
    let whole = reader_of(&media, RATE).read(0..96_000).unwrap();
    let voice: Vec<f32> = whole.iter().map(|sample| 0.5 * sample).collect();
    let stores = Arc::new(Stores::in_memory());
    put(
        &stores,
        &stems_id(&media, &VOICE, RATE, 2),
        STEMS_CHUNK,
        &[(0, &voice)],
    );
    let mut reader = StemsReader::new(
        reader_of(&media, 44_100),
        isolating(&media, 1.0),
        stores,
        44_100,
    );
    for range in [4_410..48_510, 22_050..23_000, 60_000..88_200] {
        let read = reader.read(range.clone()).unwrap();
        let original = reader_of(&media, 44_100).read(range.clone()).unwrap();
        assert_eq!(read.len(), original.len());
        let farthest = read
            .iter()
            .zip(&original)
            .map(|(read, original)| (read - 0.5 * original).abs())
            .fold(0.0, f32::max);
        assert!(farthest < RESAMPLED, "{range:?}: {farthest}");
        assert!(original.iter().any(|sample| sample.abs() > 0.1));
    }
}

#[test]
fn the_envelope_of_the_leveler_is_applied_after_the_mix_and_a_block_of_it_not_made_is_0_db() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = toned(dir.path(), 3) else {
        return;
    };
    let media = media_of(&path);
    let stores = Arc::new(Stores::in_memory());
    let settings = DialogueLeveler::default();
    let id = leveler_id(&media, &settings, RATE);
    // Twice as loud for the first 1.1 s.
    let twice = [20.0 * 2.0_f32.log10()];
    let items: Vec<(i64, &[f32])> = (0..=10).map(|block| (block, &twice[..])).collect();
    put(&stores, &id, LEVELER_CHUNK, &items);
    let plan = Plan {
        process: None,
        stems: None,
        leveler: Some(id),
        mix: Mix::None,
    };
    let mut reader = StemsReader::new(reader_of(&media, RATE), plan, stores, RATE);
    let read = reader.read(0..4_800).unwrap();
    let original = reader_of(&media, RATE).read(0..4_800).unwrap();
    for (read, original) in read.iter().zip(&original) {
        assert!((read - 2.0 * original).abs() < GAIN, "{read} {original}");
    }
    // At 2 s, no block of it is made: the original.
    let later = reader.read(96_000..100_800).unwrap();
    assert_eq!(
        later,
        reader_of(&media, RATE).read(96_000..100_800).unwrap()
    );
}

#[test]
fn a_reader_of_stems_takes_a_new_plan_and_gives_back_the_media_s_reader_alone() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = toned(dir.path(), 2) else {
        return;
    };
    let media = media_of(&path);
    let stores = Arc::new(Stores::in_memory());
    let plain = ClipReader::new(reader_of(&media, RATE));
    assert_eq!(plain.plan(), None);
    // Without a store (the hooks are off), no stems.
    let plain = plain.planned(Some(isolating(&media, 1.0)), None, RATE);
    assert_eq!(plain.plan(), None);
    let stems = plain.planned(Some(isolating(&media, 1.0)), Some(&stores), RATE);
    assert_eq!(stems.plan(), Some(&isolating(&media, 1.0)));
    let half = stems.planned(Some(isolating(&media, 0.5)), Some(&stores), RATE);
    assert_eq!(half.plan(), Some(&isolating(&media, 0.5)));
    let mut back = half.planned(None, Some(&stores), RATE);
    assert_eq!(back.plan(), None);
    assert_eq!(
        back.read(0..960).unwrap(),
        reader_of(&media, RATE).read(0..960).unwrap()
    );
}

/// The parts of video AI of an engine of the sample project in `dir`, attached to the hooks
/// given; and the runtime whose handle they hold.
fn attached(
    dir: &Path,
) -> (
    crate::video_ai::Hooks,
    Arc<crate::video_ai::VideoParts>,
    tokio::runtime::Runtime,
) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let graphics = crate::gpu::Graphics::new();
    let luts = crate::grading::LutPlaces::with_library(dir, vec![]);
    let parts = Arc::new(crate::video_ai::VideoParts {
        state: Arc::new(tokio::sync::Mutex::new(crate::session::State::for_tests())),
        pixels: Arc::new(columbina_pixels::Store::in_memory()),
        ai: Arc::new(columbina_infer::Runtime::new(
            columbina_infer::Paths::from_env(),
        )),
        stores: Arc::new(Stores::in_memory()),
        jobs: Arc::new(crate::video_ai::jobs::VideoJobs::new()),
        project: dir.to_path_buf(),
        runtime: runtime.handle().clone(),
        permit: crate::background::Permit::new(),
        playing: Arc::new(|| false),
        graphics: Arc::clone(&graphics),
        probe: Arc::new(crate::probe::Probe::new(graphics, luts)),
    });
    let hooks = crate::video_ai::Hooks::default();
    hooks.attach(&parts);
    (hooks, parts, runtime)
}

/// What `feed` gives of clip 0 from sample 4800 for 960 samples: its left and its right.
fn heard(feed: &mut Feed) -> (Vec<f32>, Vec<f32>) {
    let (mut left, mut right) = (vec![0.0; 960], vec![0.0; 960]);
    feed.read(0, 4_800..5_760, &mut [&mut left[..], &mut right[..]])
        .unwrap();
    (left, right)
}

#[test]
fn a_feed_given_the_hooks_and_a_pooled_feed_read_a_clip_through_its_stems() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = toned(dir.path(), 2) else {
        return;
    };
    let (hooks, parts, _runtime) = attached(dir.path());
    let isolated = SoundAi {
        voice_isolation: Some(VoiceIsolation {
            on: true,
            amount: 100.0,
            strong: false,
        }),
        ..SoundAi::default()
    };
    let project = Arc::new(project_of(&path, Some(isolated)));
    // A voice of silence: the clip isolated is silent where its block is made.
    let silence = vec![0.0; 96_000 * 2];
    let id = stems_id(&project.media[0], &VOICE, RATE, 2);
    put(&parts.stores, &id, STEMS_CHUNK, &[(0, &silence)]);
    let sources = [ClipSource {
        clip: "c2".into(),
        track: "A1".into(),
        media: "m1".into(),
        channels: 2,
        heard: true,
    }];
    // Without the hooks, the clip as it is.
    let mut plain = Feed::new(Arc::clone(&project), 0, &sources, false);
    let (left, right) = heard(&mut plain);
    assert!(left.iter().any(|sample| sample.abs() > 0.1));
    assert!(right.iter().any(|sample| sample.abs() > 0.05));
    assert!(plain
        .readers
        .values()
        .all(|(reader, _, _)| reader.plan().is_none()));
    // Given the hooks: through its stems.
    let mut given = Feed::new(Arc::clone(&project), 0, &sources, false).with_video(hooks.clone());
    assert_eq!(heard(&mut given), (vec![0.0; 960], vec![0.0; 960]));
    assert!(given
        .readers
        .values()
        .all(|(reader, _, _)| reader.plan().is_some()));
    // Of a pool that has them: the same.
    let pool = Arc::new(Readers::with_video(hooks));
    let mut pooled = Feed::new(Arc::clone(&project), 0, &sources, true).pooled(&pool);
    assert_eq!(heard(&mut pooled), (vec![0.0; 960], vec![0.0; 960]));
    // A reader that the pool kept is taken by the next feed, and given its plan.
    drop(pooled);
    let mut again = Feed::new(project, 0, &sources, true).pooled(&pool);
    assert_eq!(heard(&mut again), (vec![0.0; 960], vec![0.0; 960]));
}

#[test]
fn hooks_that_are_not_attached_read_the_clip_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = toned(dir.path(), 2) else {
        return;
    };
    let isolated = SoundAi {
        voice_isolation: Some(VoiceIsolation {
            on: true,
            amount: 100.0,
            strong: false,
        }),
        ..SoundAi::default()
    };
    let project = Arc::new(project_of(&path, Some(isolated)));
    let sources = [ClipSource {
        clip: "c2".into(),
        track: "A1".into(),
        media: "m1".into(),
        channels: 2,
        heard: true,
    }];
    let off = crate::video_ai::Hooks::default();
    let mut feed = Feed::new(Arc::clone(&project), 0, &sources, false).with_video(off);
    let mut plain = Feed::new(project, 0, &sources, false);
    assert_eq!(heard(&mut feed), heard(&mut plain));
}
