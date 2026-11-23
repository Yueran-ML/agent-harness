//! The sync by sound as a job: pairs matched with progress and stopped between them, a job that
//! was cancelled claims nothing, and the features of a file are read back from the cache of
//! the project.
//!
//! Bounds (guesses until run): the lag found to within 2 samples at 8000 a second.

use columbina_model::Project;

use super::*;

/// A sound of `seconds` seconds at [`ANALYSIS_RATE`] that rises sharply here and there, as
/// speech does: bursts of a tone, each of its own length, between silences.
#[allow(clippy::cast_precision_loss, reason = "the phase of a tone of a test")]
fn bursts(seconds: usize) -> Vec<f32> {
    let rate = usize::try_from(ANALYSIS_RATE).unwrap();
    let mut sound = vec![0.0_f32; seconds * rate];
    let mut at = rate / 10;
    let mut n: usize = 1;
    while at < sound.len() {
        let long = rate / 20 + (n * 7919) % (rate / 5);
        for (k, sample) in sound.iter_mut().skip(at).take(long).enumerate() {
            let phase = (k * (300 + n % 7 * 90)) as f32 / rate as f32;
            *sample = 0.5 * (phase * std::f32::consts::TAU).sin();
        }
        at += long + rate / 10 + (n * 104_729) % (rate / 3);
        n += 1;
    }
    sound
}

/// The sample's media `m1` as `id`, of sound alone in a file at `path`.
fn heard(id: &str, path: &Path) -> Media {
    let mut media = Media::clone(&Project::sample().media[0]);
    id.clone_into(&mut media.id);
    media.path = path.to_string_lossy().into_owned();
    media.facts.video = None;
    media
}

/// A WAV of floats of one channel at [`ANALYSIS_RATE`], of `sound`.
fn wav(path: &Path, sound: &[f32]) {
    let data = u32::try_from(sound.len() * 4).unwrap();
    let mut bytes = Vec::with_capacity(44 + sound.len() * 4);
    bytes.extend(b"RIFF");
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(3_u16.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(ANALYSIS_RATE.to_le_bytes());
    bytes.extend((ANALYSIS_RATE * 4).to_le_bytes());
    bytes.extend(4_u16.to_le_bytes());
    bytes.extend(32_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data.to_le_bytes());
    for sample in sound {
        bytes.extend(sample.to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn every_pair_of_three_media_is_matched_once_the_first_earlier_in_the_list() {
    assert_eq!(every_pair(3), [(0, 1), (0, 2), (1, 2)]);
    assert_eq!(every_pair(1), [] as [(usize, usize); 0]);
}

#[test]
fn the_pairs_are_matched_one_by_one_and_a_match_that_is_stopped_stops_between_them() {
    let rate = usize::try_from(ANALYSIS_RATE).unwrap();
    let event = bursts(30);
    let later = 5 * rate + 300;
    let second = event[later..].to_vec();
    let third = event[2 * rate..].to_vec();
    let dir = tempfile::tempdir().unwrap();
    let media = [
        heard("m1", &dir.path().join("a.wav")),
        heard("m2", &dir.path().join("b.wav")),
        heard("m3", &dir.path().join("c.wav")),
    ];
    let wanted = every_pair(3);
    let mut sounds = InMemory::new(vec![Some(event), Some(second), Some(third)]);
    let mut told = 0;
    let mut unsynced = Vec::new();
    let pairs = matched(&media, &mut sounds, &wanted, &mut unsynced, &mut || {
        told += 1;
        true
    })
    .unwrap();
    assert_eq!(told, 3);
    assert_eq!(pairs.len(), 3);
    assert_eq!(unsynced, [] as [Unsynced; 0]);
    let Outcome::Aligned(first) = pairs[0].outcome else {
        panic!("the first pair is aligned: {:?}", pairs[0].outcome);
    };
    let off = first.lag.ticks - i64::try_from(later).unwrap();
    assert!(off.abs() <= 2, "{off}");
    // Stopped after the first pair: no other is matched.
    let mut asked = 0;
    let stopped = matched(&media, &mut sounds, &wanted, &mut unsynced, &mut || {
        asked += 1;
        false
    });
    assert_eq!(stopped, Err(Stopped));
    assert_eq!(asked, 1);
}

#[test]
fn media_without_sound_is_told_and_its_pairs_are_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut silent = heard("m2", &dir.path().join("b.wav"));
    silent.facts.audio = None;
    let media = [heard("m1", &dir.path().join("a.wav")), silent];
    let mut sounds = InMemory::new(vec![Some(bursts(10)), None]);
    let mut unsynced = Vec::new();
    let pairs = matched(
        &media,
        &mut sounds,
        &every_pair(2),
        &mut unsynced,
        &mut || true,
    )
    .unwrap();
    assert_eq!(pairs, [] as [Pair; 0]);
    assert_eq!(unsynced, [(1, "no_audio")]);
}

#[test]
fn a_job_that_was_cancelled_claims_nothing_and_one_claimed_cannot_be_cancelled() {
    let stop = Arc::new(AtomicBool::new(false));
    jobs()
        .running()
        .insert("sync-test-a".to_owned(), Arc::clone(&stop));
    let params = RawValue::from_string(r#"{"job": "sync-test-a"}"#.to_owned()).unwrap();
    assert_eq!(cancel(Some(&*params)).unwrap(), json!({}));
    assert!(!claimed("sync-test-a", &stop));
    jobs().running().remove("sync-test-a");

    let going = Arc::new(AtomicBool::new(false));
    jobs()
        .running()
        .insert("sync-test-b".to_owned(), Arc::clone(&going));
    assert!(claimed("sync-test-b", &going));
    let params = RawValue::from_string(r#"{"job": "sync-test-b"}"#.to_owned()).unwrap();
    let refused = cancel(Some(&*params)).unwrap_err();
    assert_eq!(
        refused.data,
        Some(json!({"reason": "missing", "job": "sync-test-b"}))
    );
}

#[test]
fn the_features_of_a_file_are_kept_in_the_cache_and_read_back_from_it_the_second_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.wav");
    wav(&path, &bursts(12));
    let media = heard("m1", &path);
    let mut read = 0_u64;
    let first = features_of(dir.path(), &media, &mut |count| {
        read += count;
        true
    })
    .unwrap()
    .unwrap();
    assert!(read >= 12 * u64::from(ANALYSIS_RATE), "{read}");
    assert_eq!(
        std::fs::read_dir(dir.path().join("cache").join(CACHE))
            .unwrap()
            .count(),
        1
    );
    // The file is silence now: what is read the second time is what was kept, and none of the
    // file is read.
    wav(
        &path,
        &vec![0.0; 12 * usize::try_from(ANALYSIS_RATE).unwrap()],
    );
    let mut again = 0_u64;
    let second = features_of(dir.path(), &media, &mut |count| {
        again += count;
        true
    })
    .unwrap()
    .unwrap();
    assert_eq!(again, 0);
    assert_eq!(second, first);
}

#[test]
fn reading_the_features_of_a_file_stops_where_it_is_told_to_and_keeps_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.wav");
    wav(&path, &bursts(12));
    let media = heard("m1", &path);
    let stopped = features_of(dir.path(), &media, &mut |_| false);
    assert_eq!(stopped, Err(Stopped));
    let kept = dir.path().join("cache").join(CACHE);
    let count = std::fs::read_dir(&kept).map_or(0, Iterator::count);
    assert_eq!(count, 0);
}

#[test]
fn a_window_of_a_file_is_the_samples_of_that_range() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.wav");
    let sound = bursts(6);
    wav(&path, &sound);
    let media = heard("m1", &path);
    let mut files = Files {
        paths: vec![PathBuf::from(&media.path)],
        features: vec![None],
        decoders: vec![None],
    };
    let range = 20_000..36_000;
    let window = files.window(0, range.clone()).unwrap();
    assert_eq!(window.len(), range.len());
    let most = window
        .iter()
        .zip(&sound[range])
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    // Bound (a guess until run): a float WAV at the analysis rate is read as it was written.
    assert!(most < 1e-4, "{most}");
}
