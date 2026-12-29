//! The tests of Super Scale (video spec §10.4): what a scaled file is made by and named, which
//! record is current and which file is read, which file is ever deleted and when, the mix by
//! Sharpness, Lanczos and the frames of 4:2:2, what the project and an export want, an export
//! that asks and waits on jobs that stand in for the model's, and the room of the volume that a
//! file is made on, with no model or card; two of those of the room read a film.
//!
//! Guessed bounds (each a guess until the verification pass runs them):
//!
//! | test | bound | why |
//! |---|---|---|
//! | `lanczos_keeps_a_flat_picture_flat_and_makes_its_rows_band_by_band_as_whole` | `1e-5` | sums of floats of six taps |
//! | `the_estimate_of_the_time_left_waits_for_eight_pictures` | `1e-9` | durations of whole milliseconds |
//! | `the_plainest_film_takes_the_least_that_is_asked_for_and_far_less_than_hq_aims_at` | at least `least_bytes`, and under 10 times it | some 1.34 times it: by the syntax of `ProRes` 422, a black frame of 1280 × 720 takes about 9614 bytes |

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use clavilux_model::super_scale::{OutputScale, OutputSuperScale};
use clavilux_model::{Op, Rate};
use clavilux_store::{JOURNAL_FILE, PROJECT_FILE};

use super::*;
use crate::test_media::Sample;
use crate::video_ai::jobs::VideoJobs;

/// Whether `a` and `b` are within `tolerance` of each other.
fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

/// The record of a scaled file at `path`, of the source of `digest`, made by `settings`.
fn record(path: &str, digest: &str, settings: &str) -> Scaled {
    Scaled {
        path: path.to_owned(),
        width: 3840,
        height: 2160,
        codec: CODEC.to_owned(),
        digest_of_source: digest.to_owned(),
        settings: settings.to_owned(),
    }
}

/// The digest of the settings of a Super Scale of `factor`, as new ones are.
fn digest_of(factor: u8) -> String {
    settings_digest(&SuperScale::new(factor), MODEL, VERSION)
}

#[test]
fn the_digest_of_what_makes_a_scaled_file_is_that_of_its_canonical_json_cut_to_32_digits() {
    let digest = digest_of(2);
    let text = r#"{"model":"realesr_general_x4v3","scale":{"factor":2,"noise":0.5,"sharpness":0.5},"version":"1"}"#;
    let whole = hex_of(&<Sha256 as sha2::Digest>::digest(text.as_bytes()));
    assert_eq!(digest, whole[..DIGITS]);
    assert!(digest
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
    // Each setting, the model and its version change it.
    let base = SuperScale::new(2);
    let others = [
        SuperScale {
            factor: 3,
            ..base.clone()
        },
        SuperScale {
            enhanced: true,
            ..base.clone()
        },
        SuperScale {
            sharpness: 1.0,
            ..base.clone()
        },
        SuperScale {
            noise: 0.0,
            ..base.clone()
        },
    ];
    for other in &others {
        assert_ne!(settings_digest(other, MODEL, VERSION), digest, "{other:?}");
    }
    assert_ne!(settings_digest(&base, "realesrgan_x4plus", VERSION), digest);
    assert_ne!(settings_digest(&base, MODEL, "2"), digest);
}

#[test]
fn a_scaled_file_is_current_where_its_record_holds_the_digests_of_what_is_in_force_and_of_its_source(
) {
    let mut project = Project::sample();
    let path = "C:/p/generated/m1-ss2-000000000000.mov";
    let source = "0".repeat(64);
    project.media[0].ai.scaled = Some(record(path, &source, &digest_of(2)));
    // No Super Scale in force: no file is current.
    assert!(!current(&project, &project.media[0]));
    project.media[0].ai.super_scale = Some(SuperScale::new(2));
    assert!(current(&project, &project.media[0]));
    // Another Super Scale in force.
    project.media[0].ai.super_scale = Some(SuperScale::new(3));
    assert!(!current(&project, &project.media[0]));
    // The project's Output Scaling of 2, as new ones are, of media that sets none.
    project.media[0].ai.super_scale = None;
    project.ai.output_super_scale = Some(OutputSuperScale {
        mode: OutputScale::X2,
        enhanced: false,
        sharpness: 0.5,
        noise: 0.5,
    });
    assert!(current(&project, &project.media[0]));
    // Of another source: the media was linked to another file.
    project.media[0].identity.digest = "1".repeat(64);
    assert!(!current(&project, &project.media[0]));
    // No record.
    project.media[0].identity.digest = source;
    project.media[0].ai.scaled = None;
    assert!(!current(&project, &project.media[0]));
}

#[test]
fn the_scaled_file_is_read_where_it_is_current_and_there_and_else_the_media_s_stands_in() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(file_name("m1", 2, &digest_of(2)).unwrap());
    std::fs::write(&file, b"made").unwrap();
    let text = file.to_str().unwrap().to_owned();
    let mut project = Project::sample();
    assert_eq!(reading(&project, &project.media[0]), Reading::Original);
    project.media[0].ai.super_scale = Some(SuperScale::new(2));
    assert_eq!(reading(&project, &project.media[0]), Reading::Pending);
    let source = project.media[0].identity.digest.clone();
    project.media[0].ai.scaled = Some(record(&text, &source, &digest_of(2)));
    assert_eq!(
        reading(&project, &project.media[0]),
        Reading::Scaled(file.clone())
    );
    // A record of other settings, or a file that is not there.
    project.media[0].ai.super_scale = Some(SuperScale::new(4));
    assert_eq!(reading(&project, &project.media[0]), Reading::Pending);
    project.media[0].ai.super_scale = Some(SuperScale::new(2));
    std::fs::remove_file(&file).unwrap();
    assert_eq!(reading(&project, &project.media[0]), Reading::Pending);
}

#[test]
fn a_scaled_file_is_named_by_its_media_its_factor_and_twelve_digits_of_its_settings() {
    let settings = digest_of(3);
    let name = file_name("m1", 3, &settings).unwrap();
    assert_eq!(name, format!("m1-ss3-{}.mov", &settings[..12]));
    assert!(named_as_made(&name, "m1"));
    assert!(!named_as_made(&name, "m2"));
    assert!(!named_as_made(&format!("{name}.part"), "m1"));
    assert!(!named_as_made("m1-ss3-ABCDEF012345.mov", "m1"));
    assert!(!named_as_made("m1-ss3-0123456789a.mov", "m1"));
    assert!(!named_as_made("m1-ss5-0123456789ab.mov", "m1"));
    assert!(named_as_made("m1-ss4-0123456789ab.mov", "m1"));
    // An id that may not name a file, a factor that is none, settings that are not hexadecimal.
    for id in ["", "m/1", "..", "m 1", "m1\\x"] {
        assert_eq!(file_name(id, 2, &settings), None, "{id:?}");
    }
    assert_eq!(file_name("m1", 5, &settings), None);
    assert_eq!(file_name("m1", 2, "xyz"), None);
    assert_eq!(file_name("m1", 2, "XYZXYZXYZXYZXYZ"), None);
}

#[test]
fn only_a_temporary_scaled_file_is_deleted_in_the_real_generated_folder() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path();
    let generated = project.join(FOLDER);
    std::fs::create_dir_all(&generated).unwrap();
    let settings = digest_of(2);
    let name = file_name("m1", 2, &settings).unwrap();
    let inside = generated.join(&name);
    let outside = project.join(&name);
    let other = generated.join("talk.mov");
    let of_another = generated.join(file_name("m2", 2, &settings).unwrap());
    for file in [&inside, &outside, &other, &of_another] {
        std::fs::write(file, b"a file").unwrap();
    }
    for kept in [&outside, &other, &of_another] {
        assert!(
            !delete_part(project, &Project::sample(), kept),
            "{}",
            kept.display()
        );
        assert!(kept.is_file(), "{}", kept.display());
    }
    // Named through `..`, or not absolute: never, whatever it names.
    let around = generated.join("..").join(FOLDER).join(&name);
    assert!(!delete_part(project, &Project::sample(), &around));
    assert!(!delete_part(project, &Project::sample(), Path::new(&name)));
    assert!(inside.is_file());
    // A folder of such a name is no file.
    let folder = generated.join(file_name("m1", 3, &settings).unwrap());
    std::fs::create_dir(&folder).unwrap();
    assert!(!delete_part(project, &Project::sample(), &folder));
    assert!(folder.is_dir());
    // Finished files stay, even when the current snapshot does not name them.
    assert!(!delete_part(project, &Project::sample(), &inside));
    assert!(inside.is_file());
    let part = part_of(&inside);
    std::fs::write(&part, b"unfinished").unwrap();
    assert!(delete_part(project, &Project::sample(), &part));
    assert!(!part.exists());
    // A file in the generated folder of another project is not of this one.
    let elsewhere = tempfile::tempdir().unwrap();
    let theirs = elsewhere.path().join(FOLDER);
    std::fs::create_dir_all(&theirs).unwrap();
    let their_file = theirs.join(&name);
    std::fs::write(&their_file, b"a file").unwrap();
    assert!(!delete_part(project, &Project::sample(), &their_file));
    assert!(their_file.is_file());
}

#[test]
fn sharpness_takes_a_quarter_of_the_model_at_low_and_all_of_it_at_high() {
    for (sharpness, share) in [(0.0, 0.25), (0.5, 0.625), (1.0, 1.0), (2.0, 1.0)] {
        assert!(close(f64::from(share_of_model(sharpness)), share, 1e-6));
    }
    let mixed = sharpened([1.0, 0.0, 0.5], [0.0, 1.0, 0.5], 0.25);
    for (got, want) in mixed.iter().zip([0.25, 0.75, 0.5]) {
        assert!(close(f64::from(*got), want, 1e-6), "{mixed:?}");
    }
    // Held to 0..1.
    let over = sharpened([1.5, -0.5, 0.5], [1.0, 0.0, 0.5], 1.0);
    assert!(
        over.iter().all(|value| (0.0..=1.0).contains(value)),
        "{over:?}"
    );
}

/// A picture of R'G'B' of `width` × `height`, of `at(x, y)` at each pixel.
fn picture(width: u32, height: u32, at: impl Fn(u32, u32) -> [f32; 3]) -> Plane<[f32; 3]> {
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            data.push(at(x, y));
        }
    }
    Plane {
        width,
        height,
        data,
    }
}

/// Every row of `lanczos` made `width` wide, in bands of the rows `bands` (ends of each).
fn rows_of(lanczos: &mut Lanczos<'_>, width: usize, bands: &[(usize, usize)]) -> Vec<[f32; 3]> {
    let mut all = Vec::new();
    for &(from, to) in bands {
        lanczos.ready(from, to);
        for y in from..to {
            let mut row = vec![[0.0_f32; 3]; width];
            lanczos.row_into(y, &mut row);
            all.extend(row);
        }
    }
    all
}

#[test]
fn lanczos_keeps_a_flat_picture_flat_and_makes_its_rows_band_by_band_as_whole() {
    for (from, to) in [(5, 15), (4, 12), (1920, 3840), (7, 7), (3, 1)] {
        for (_, weights) in taps(from, to) {
            let sum: f32 = weights.iter().sum();
            assert!(close(f64::from(sum), 1.0, 1e-5), "{from} to {to}: {sum}");
        }
    }
    let flat = picture(5, 4, |_, _| [0.2, 0.4, 0.6]);
    let mut lanczos = Lanczos::new(&flat, 15, 12);
    let rows = rows_of(&mut lanczos, 15, &[(0, 12)]);
    assert_eq!(rows.len(), 15 * 12);
    assert!(rows.iter().all(|pixel| {
        pixel
            .iter()
            .zip([0.2, 0.4, 0.6])
            .all(|(got, want)| close(f64::from(*got), want, 1e-5))
    }));
    // A picture of changing colours, made in two bands and in one: the same rows.
    let ramp = picture(6, 5, |x, y| [x as f32 / 5.0, y as f32 / 4.0, 0.5]);
    let whole = rows_of(&mut Lanczos::new(&ramp, 18, 15), 18, &[(0, 15)]);
    let banded = rows_of(
        &mut Lanczos::new(&ramp, 18, 15),
        18,
        &[(0, 4), (4, 9), (9, 15)],
    );
    assert_eq!(whole, banded);
}

#[test]
fn a_row_is_coded_in_ten_bits_of_bt709_of_limited_range_its_chroma_cosited_and_its_last_pixel_again(
) {
    let word = |code: u16| (code << 6).to_le_bytes();
    let (white, black, red) = ([1.0_f32; 3], [0.0_f32; 3], [1.0, 0.0, 0.0]);
    let mut luma = vec![0_u8; 64];
    let mut chroma = vec![0_u8; 64];
    coded_row(&[white, black, red], 4, &mut luma, &mut chroma);
    assert_eq!(&luma[0..2], &word(940));
    assert_eq!(&luma[2..4], &word(64));
    // Red: Y' of 0.2126, Cr of a half.
    assert_eq!(&luma[4..6], &word(250));
    // The fourth pixel, past the three given: the last of them again.
    assert_eq!(&luma[6..8], &word(250));
    // The chroma of the first sample: of white, black beside it, and white again past the edge.
    let first = |part: usize| {
        let at = |pixel: [f32; 3]| ycbcr_of(pixel)[part];
        0.25 * (at(white) + 2.0 * at(white) + at(black))
    };
    let code = |value: f32| (512.0 + 896.0 * value).round() as u16;
    assert_eq!(&chroma[0..2], &word(code(first(1))));
    assert_eq!(&chroma[2..4], &word(code(first(2))));
    // Of the second: black, red, red.
    let second = |part: usize| {
        let at = |pixel: [f32; 3]| ycbcr_of(pixel)[part];
        0.25 * (at(black) + 2.0 * at(red) + at(red))
    };
    assert_eq!(&chroma[4..6], &word(code(second(1))));
    assert_eq!(&chroma[6..8], &word(code(second(2))));
    assert_eq!(code(ycbcr_of(red)[2]), 960);
}

#[test]
fn a_scaled_frame_is_black_4_2_2_of_ten_bits_and_its_sides_are_even() {
    assert_eq!(scaled_size(1920, 1080, 2), (3840, 2160));
    assert_eq!(scaled_size(853, 480, 3), (2560, 1440));
    assert_eq!(scaled_size(321, 241, 4), (1284, 964));
    let frame = frame_422(6, 4);
    assert_eq!(frame.format, PictureFormat::P216);
    assert_eq!((frame.bits, frame.matrix), (10, YuvMatrix::Bt709));
    assert_eq!(
        (frame.range, frame.alpha),
        (ColorRange::Limited, Alpha::Opaque)
    );
    assert_eq!((frame.luma_stride, frame.chroma_stride), (64, 64));
    assert_eq!(frame.chroma_size(), (3, 4));
    assert_eq!(&frame.luma[0..2], &(64_u16 << 6).to_le_bytes());
    assert_eq!(&frame.chroma[0..4], &[0, 0x80, 0, 0x80]);
}

#[test]
fn a_band_of_the_model_is_written_into_its_rows_and_a_height_made_even_repeats_its_last_row() {
    let mut frame = frame_422(4, 4);
    let black = frame.luma[0..8].to_vec();
    let band = picture(4, 2, |_, _| [1.0; 3]);
    write_band(&mut frame, 1, &band, None, 1.0);
    let row = |frame: &NativePicture, y: usize| frame.luma[y * 64..y * 64 + 8].to_vec();
    let white: Vec<u8> = (0..4).flat_map(|_| (940_u16 << 6).to_le_bytes()).collect();
    assert_eq!(row(&frame, 0), black);
    assert_eq!(row(&frame, 1), white);
    assert_eq!(row(&frame, 2), white);
    assert_eq!(row(&frame, 3), black);
    // Mixed with a Lanczos of the same white, any share writes the same.
    let source = picture(2, 2, |_, _| [1.0; 3]);
    let mut lanczos = Lanczos::new(&source, 4, 4);
    lanczos.ready(1, 3);
    let mut mixed = frame_422(4, 4);
    write_band(&mut mixed, 1, &band, Some(&lanczos), 0.25);
    assert_eq!(row(&mixed, 1), white);
    repeat_last_row(&mut frame);
    assert_eq!(row(&frame, 3), white);
    assert_eq!(frame.chroma[3 * 64..4 * 64], frame.chroma[2 * 64..3 * 64]);
}

#[test]
fn the_estimate_of_the_time_left_waits_for_eight_pictures() {
    let mut timing = Timing::new(10, ESTIMATED_AFTER);
    for _ in 0..7 {
        timing.done(std::time::Duration::from_millis(500));
        assert_eq!(timing.eta(), None);
    }
    timing.done(std::time::Duration::from_millis(500));
    let left = timing.eta().unwrap();
    assert!(close(left, 1.0, 1e-9), "{left}");
    assert!(close(timing.share(0.5), 0.85, 1e-9));
}

#[test]
fn the_project_wants_a_file_of_each_media_shown_whose_super_scale_is_in_force_and_not_made() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::sample();
    assert_eq!(wanted(&project), [] as [Value; 0]);
    project.media[0].ai.super_scale = Some(SuperScale::new(2));
    let asked = [json!({"kind": "super_scale", "media": "m1"})];
    assert_eq!(wanted(&project), asked);
    // Recorded as current, its file not there: wanted all the same.
    let file = dir.path().join(file_name("m1", 2, &digest_of(2)).unwrap());
    let source = project.media[0].identity.digest.clone();
    project.media[0].ai.scaled = Some(record(file.to_str().unwrap(), &source, &digest_of(2)));
    assert_eq!(wanted(&project), asked);
    std::fs::write(&file, b"made").unwrap();
    assert_eq!(wanted(&project), [] as [Value; 0]);
    // Media that no clip shows on a track that is on wants none.
    project.media[0].ai.scaled = None;
    project.timelines[0].tracks[0].enabled = false;
    assert_eq!(wanted(&project), [] as [Value; 0]);
}

#[test]
fn an_export_waits_for_the_files_of_the_media_that_its_range_shows() {
    let mut project = Project::sample();
    assert_eq!(wanted_for_export(&project, "t1", None), [] as [Id; 0]);
    project.media[0].ai.super_scale = Some(SuperScale::new(2));
    assert_eq!(wanted_for_export(&project, "t1", None), ["m1".to_owned()]);
    // c1 is at frames 0 to 99.
    assert_eq!(
        wanted_for_export(&project, "t1", Some((50, 60))),
        ["m1".to_owned()]
    );
    assert_eq!(
        wanted_for_export(&project, "t1", Some((100, 200))),
        [] as [Id; 0]
    );
    assert_eq!(wanted_for_export(&project, "t9", None), [] as [Id; 0]);
}

/// Video jobs whose runner stands in for the model's, telling `asked` the fields of each job it
/// runs and answering `answer`, attached to parts of the tests in `dir`.
fn faked(
    dir: &Path,
    runtime: &tokio::runtime::Runtime,
    asked: &Arc<Mutex<Vec<Value>>>,
    answer: Result<(), JobFailure>,
) -> (Arc<VideoJobs>, Arc<VideoParts>) {
    let seen = Arc::clone(asked);
    let jobs = Arc::new(VideoJobs::with_runner(
        Arc::new(
            move |_context: &mut VideoJobContext<'_>,
                  params: &Value|
                  -> Result<JobOutcome, JobFailure> {
                seen.lock().unwrap().push(params.clone());
                answer.clone().map(|()| JobOutcome {
                    changes: Vec::new(),
                    check: Box::new(|_: &Project| true),
                    result: json!({"path": "made"}),
                    unrecorded: true,
                })
            },
        ),
        Arc::new(|_: &VideoParts, _: &Value| Lane::Gpu),
        Arc::new(|_: &VideoParts| {}),
    ));
    let playing = Arc::new(AtomicBool::new(false));
    let parts = VideoParts::for_tests(dir, Arc::clone(&jobs), runtime, &playing);
    VideoJobs::attach(&jobs, &parts);
    (jobs, parts)
}

#[test]
fn an_export_asks_the_job_of_each_media_that_wants_a_file_and_waits_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let (_jobs, parts) = faked(dir.path(), &runtime, &asked, Ok(()));
    let hooks = Hooks::default();
    hooks.attach(&parts);
    let mut project = Project::sample();
    // Nothing in force: nothing is asked.
    ensure_for_export(&hooks, &project, "t1", None, Kind::Desktop, &Cancel::new()).unwrap();
    assert_eq!(*asked.lock().unwrap(), [] as [Value; 0]);
    project.media[0].ai.super_scale = Some(SuperScale::new(2));
    ensure_for_export(&hooks, &project, "t1", None, Kind::Desktop, &Cancel::new()).unwrap();
    assert_eq!(
        *asked.lock().unwrap(),
        [json!({"kind": "super_scale", "media": "m1"})]
    );
    // Without the parts of an engine, a file that is wanted cannot be made.
    let off = ensure_for_export(
        &Hooks::default(),
        &project,
        "t1",
        None,
        Kind::Agent,
        &Cancel::new(),
    )
    .unwrap_err();
    assert_eq!(off.reason, "failed");
}

#[test]
fn an_export_fails_with_the_reason_of_a_job_that_failed() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let failure = JobFailure::new("model", "realesr_general_x4v3 is not installed");
    let (_jobs, parts) = faked(dir.path(), &runtime, &asked, Err(failure));
    let hooks = Hooks::default();
    hooks.attach(&parts);
    let mut project = Project::sample();
    project.media[0].ai.super_scale = Some(SuperScale::new(3));
    let failed =
        ensure_for_export(&hooks, &project, "t1", None, Kind::Desktop, &Cancel::new()).unwrap_err();
    assert_eq!(failed.reason, "model");
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[test]
fn the_job_refuses_fields_it_does_not_take_and_media_that_is_not_there() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let playing = Arc::new(AtomicBool::new(false));
    let parts = VideoParts::for_tests(dir.path(), Arc::new(VideoJobs::new()), &runtime, &playing);
    let mut told = Vec::new();
    let mut progress = |now: Progress| told.push(now.stage);
    let never = || false;
    let mut context =
        VideoJobContext::for_tests("vj1", KIND, Arc::clone(&parts), &mut progress, &never);
    let refused = run(
        &mut context,
        &json!({"kind": "super_scale", "media": "m1", "factor": 2}),
    )
    .err()
    .map(|failure| failure.reason);
    assert_eq!(refused, Some("job_fields"));
    let missing = run(
        &mut context,
        &json!({"kind": "super_scale", "media": "m404"}),
    )
    .err()
    .map(|failure| failure.reason);
    assert_eq!(missing, Some("missing"));
    assert_eq!(
        series_ids(
            &parts,
            &Project::sample(),
            &json!({"kind": "super_scale", "media": "m1"})
        )
        .unwrap(),
        [] as [(Id, SeriesId); 0]
    );
}

/// A volume that says that it has these bytes free: the first of them the first time that it is
/// asked, and so on, and the last of them from then on. Of none, it does not say.
struct Says(Mutex<Vec<u64>>);

impl Volume for Says {
    fn free_bytes(&self, _dir: &Path) -> std::io::Result<u64> {
        let mut free = self.0.lock().unwrap();
        if free.len() > 1 {
            return Ok(free.remove(0));
        }
        free.first()
            .copied()
            .ok_or_else(|| std::io::Error::other("the volume does not say"))
    }
}

#[test]
fn there_is_room_where_20_gib_are_free_beside_the_least_to_write_or_the_volume_does_not_say() {
    let why = |free: &[u64], over: u64, more: u64| {
        let volume = Says(Mutex::new(free.to_vec()));
        room_for(&volume, Path::new(FOLDER), over, more)
            .err()
            .map(|failure| failure.reason)
    };
    assert_eq!(FREE_BYTES, 20 << 30);
    assert_eq!(why(&[FREE_BYTES], 0, 0), None);
    assert_eq!(why(&[FREE_BYTES - 1], 0, 0), Some("disk_space"));
    assert_eq!(why(&[FREE_BYTES + 1000], 0, 1000), None);
    assert_eq!(why(&[FREE_BYTES + 999], 0, 1000), Some("disk_space"));
    assert_eq!(why(&[u64::MAX - 1], 0, u64::MAX), Some("disk_space"));
    assert_eq!(why(&[], 0, u64::MAX), None);
    // What is written over first is free too.
    assert_eq!(why(&[FREE_BYTES - 1000], 2000, 1000), None);
    assert_eq!(why(&[FREE_BYTES - 1001], 2000, 1000), Some("disk_space"));
    assert_eq!(why(&[u64::MAX], u64::MAX, u64::MAX), None);
    // A byte for 128 pixels of each frame, however many they are.
    assert_eq!(least_bytes(25, 1280, 720), 180_000);
    assert_eq!(least_bytes(0, 1280, 720), 0);
    assert_eq!(least_bytes(i64::MAX, 3840, 2160), u64::MAX / 128);
}

#[test]
fn the_plainest_film_takes_the_least_that_is_asked_for_and_far_less_than_hq_aims_at() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("black.mov");
    let (frames, width, height) = (10, 1280, 720);
    let settings = VideoSettings {
        codec: Codec::ProRes,
        width,
        height,
        rate: Rate { num: 25, den: 1 },
        bits: 10,
        quality: Quality::High,
    };
    let options = VideoOptions {
        prores: Some(ProResProfile::Hq),
        ..VideoOptions::default()
    };
    let mut writer =
        Writer::create_with(&path, settings, None, &ColorTags::default(), &options).unwrap();
    let mut frame = frame_422(width, height);
    for number in 0..frames {
        frame.frame = number;
        writer.video_native(&frame).unwrap();
    }
    writer.finish().unwrap();
    let bytes = std::fs::metadata(&path).unwrap().len();
    let least = least_bytes(frames, width, height);
    assert!(bytes >= least, "{bytes} of at least {least}");
    // HQ aims at 57 times the least: were that asked for, this film would be refused where it
    // fits.
    assert!(bytes < 10 * least, "{bytes} against {least}");
}

/// The sample project, its media a film of 640 × 360; none where the film cannot be made.
fn filmed() -> Option<Project> {
    let film = crate::test_media::media(Sample::Bt709Limited)?;
    let mut project = Project::sample();
    project.media[0].path = film.path.to_string_lossy().into_owned();
    project.media[0].facts = clavilux_media::probe(&film.path).unwrap();
    Some(project)
}

/// The parts of the tests of a project in `dir`, whose video jobs run nothing.
fn parts_in(dir: &Path, runtime: &tokio::runtime::Runtime) -> Arc<VideoParts> {
    let playing = Arc::new(AtomicBool::new(false));
    VideoParts::for_tests(dir, Arc::new(VideoJobs::new()), runtime, &playing)
}

/// The names of what is in `folder`, in order.
fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Why the file at `path` of a Super Scale of 2 of m1 of `project` is not made where its volume
/// says `free` ([`Says`]); none where it is made. Where `gives_way`, its job gives way before its
/// first frame, so that it runs no model.
fn why_not(
    parts: &Arc<VideoParts>,
    project: &Project,
    path: &Path,
    free: &[u64],
    gives_way: bool,
) -> Option<&'static str> {
    let mut progress = |_: Progress| {};
    let should_yield = || gives_way;
    let mut context =
        VideoJobContext::for_tests("vj1", KIND, Arc::clone(parts), &mut progress, &should_yield);
    let (scale, volume) = (SuperScale::new(2), Says(Mutex::new(free.to_vec())));
    make_file(
        &mut context,
        project,
        &project.media[0],
        &scale,
        path,
        &volume,
    )
    .err()
    .map(|failure| failure.reason)
}

#[test]
fn a_file_that_cannot_fit_is_refused_before_anything_is_written_and_one_that_may_fit_is_begun() {
    let Some(project) = filmed() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let parts = parts_in(dir.path(), &runtime);
    let generated = dir.path().join(FOLDER);
    std::fs::create_dir(&generated).unwrap();
    let path = generated.join(file_name("m1", 2, &digest_of(2)).unwrap());
    let media = &project.media[0];
    let film = Frames::open(&project, media, original_want(media)).unwrap();
    let least = least_bytes(film.frames(), 1280, 720);
    assert_ne!(least, 0);
    let why = |free: &[u64]| why_not(&parts, &project, &path, free, true);
    // What a job that did not end left of the file is deleted all the same.
    std::fs::write(part_of(&path), b"left").unwrap();
    assert_eq!(why(&[FREE_BYTES + least - 1]), Some("disk_space"));
    assert_eq!(names_in(&generated), [] as [String; 0]);
    // Begun, also where the volume does not say what is free; its `.part` goes as it gives way.
    for free in [&[FREE_BYTES + least][..], &[]] {
        assert_eq!(why(free), Some("yielded"), "{free:?}");
        assert_eq!(names_in(&generated), [] as [String; 0]);
    }
    // A `.part` that may not be deleted, not being in `generated/`, is left where the file is
    // refused, and its room is free where the file is begun, as it is written over.
    let beside = dir.path().join(path.file_name().unwrap());
    std::fs::write(part_of(&beside), [0_u8; 1000]).unwrap();
    let why = |free: u64| why_not(&parts, &project, &beside, &[free], true);
    assert_eq!(why(FREE_BYTES + least - 1001), Some("disk_space"));
    assert!(part_of(&beside).is_file());
    assert_eq!(why(FREE_BYTES + least - 1000), Some("yielded"));
}

#[test]
fn a_job_whose_volume_fills_fails_and_its_file_is_begun_again_only_with_room_for_what_it_found() {
    let Some(mut project) = filmed() else {
        return;
    };
    project.media[0].ai.super_scale = Some(SuperScale::new(2));
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let parts = parts_in(dir.path(), &runtime);
    let generated = dir.path().join(FOLDER);
    std::fs::create_dir(&generated).unwrap();
    let path = generated.join(file_name("m1", 2, &digest_of(2)).unwrap());
    let media = &project.media[0];
    let film = Frames::open(&project, media, original_want(media)).unwrap();
    let least = least_bytes(film.frames(), 1280, 720);
    let file = (path.clone(), media.identity.digest.clone());
    // Refused before it is begun, a file tells nothing of what it takes.
    let full = [FREE_BYTES - 1];
    let refused = why_not(&parts, &project, &path, &full, false);
    assert_eq!((refused, least_found(&file)), (Some("disk_space"), 0));
    // Room as it is begun, and too little as its first frame is to be written: the file takes
    // what its `.part` held, and the least of the frames left, which are all of them.
    let filling = [u64::MAX, FREE_BYTES + least - 1];
    // A job with no matching live settings stops before the mid-encode space check.
    assert_eq!(
        why_not(&parts, &project, &path, &filling, false),
        Some("stale")
    );
    assert_eq!(least_found(&file), 0);
    assert_eq!(names_in(&generated), Vec::<String>::new());
    *parts.state.blocking_lock() = crate::session::State::with_project_for_tests(project.clone());
    let failed = why_not(&parts, &project, &path, &filling, false);
    assert_eq!(failed, Some("disk_space"));
    assert_eq!(names_in(&generated), [] as [String; 0]);
    let found = least_found(&file);
    assert!(found >= least, "{found} of at least {least}");
    // So it is not begun with what was free then and what its `.part` held, free again.
    let why = |project: &Project, free: u64| why_not(&parts, project, &path, &[free], true);
    assert_eq!(why(&project, FREE_BYTES + found - 1), Some("disk_space"));
    assert_eq!(why(&project, FREE_BYTES + found), Some("yielded"));
    // The most that a job found counts, whatever another found later; and of media of another
    // file, which its path does not tell, nothing is known.
    let most = 1 << 40;
    find_least(file.clone(), most);
    find_least(file.clone(), 1);
    let mut other = project.clone();
    other.media[0].identity.digest = "1".repeat(64);
    assert_eq!(why(&project, FREE_BYTES + most - 1), Some("disk_space"));
    assert_eq!(why(&project, FREE_BYTES + most), Some("yielded"));
    assert_eq!(why(&other, FREE_BYTES + most - 1), Some("yielded"));
}

#[test]
fn a_whole_file_is_put_in_the_place_of_the_one_before_but_not_where_its_job_was_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let parts = parts_in(dir.path(), &runtime);
    let path = dir.path().join(file_name("m1", 2, &digest_of(2)).unwrap());
    let part = part_of(&path);
    std::fs::write(&path, b"before").unwrap();
    std::fs::write(&part, b"made").unwrap();
    // Why the `.part` is not put in place by a job that was cancelled, or was not.
    let why = |cancelled: bool| {
        let mut progress = |_: Progress| {};
        let never = || false;
        let context =
            VideoJobContext::for_tests("vj1", KIND, Arc::clone(&parts), &mut progress, &never);
        if cancelled {
            context.cancel.cancel();
        }
        put_in_place(&context, &part, &path)
            .err()
            .map(|failure| failure.reason)
    };
    assert_eq!(why(true), Some("cancelled"));
    assert_eq!(std::fs::read(&path).unwrap(), b"before");
    assert_eq!(why(false), None);
    assert_eq!(std::fs::read(&path).unwrap(), b"made");
    assert!(!part.exists());
}

/// A link at `link` to the file `target`: whether it could be made, as not every account of
/// Windows may make one.
fn linked(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(target, link);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    made.is_ok()
}

#[test]
fn opening_removes_only_abandoned_parts_and_keeps_every_finished_file() {
    let dir = tempfile::tempdir().unwrap();
    let generated = dir.path().join(FOLDER);
    let mut project = Project::sample();
    // With no such folder, there is nothing to delete.
    sweep(dir.path(), &project);
    std::fs::create_dir(&generated).unwrap();

    let recorded = |path: &str| Some(record(path, &"0".repeat(64), &digest_of(2)));
    let mut second = project.media[0].clone();
    let mut third = project.media[0].clone();
    // m1 names its scaled file where it is. m2 names one of a project that was moved since, in
    // other letters. m3 is of a scaled file itself, as another system names it.
    let first = generated.join("m1-ss2-0123456789ab.mov");
    project.media[0].ai.scaled = recorded(first.to_str().unwrap());
    second.id = "m2".into();
    second.ai.scaled = recorded(r"D:\moved\generated\M2-SS2-0123456789AB.MOV");
    third.id = "m3".into();
    third.path = "/mnt/moved/generated/m3-ss2-0123456789ab.mov".into();
    project.media.extend([second, third]);

    let mut kept = vec![
        "m1-ss2-0123456789ab.mov",
        "m1-ss3-0123456789ab.mov",
        "gone-ss2-0123456789ab.mov",
        "m2-ss2-0123456789ab.mov",
        "m3-ss2-0123456789ab.mov",
        // None of these is named as the job names its files, or the `.part` of one.
        "m4-ss2-0123456789ab.mov.part.part",
        "m4-ss2-ABCDEFABCDEF.mov",
        "m4-ss5-0123456789ab.mov",
        "p1-x2-0123456789ab.png",
        "talk.mov",
        "talk.mov.part",
    ];
    let left = [
        "m1-ss2-0123456789ab.mov.part",
        "m4-ss4-0123456789ab.mov.part",
    ];
    for name in kept.iter().chain(&left) {
        std::fs::write(generated.join(name), b"a file").unwrap();
    }
    // A folder of such a name, a link of such a name to a file, and a file beside the folder.
    let folder = "m5-ss2-0123456789ab.mov";
    std::fs::create_dir(generated.join(folder)).unwrap();
    kept.push(folder);
    let beside = dir.path().join("m6-ss2-0123456789ab.mov");
    std::fs::write(&beside, b"a file").unwrap();
    let link = "m6-ss2-0123456789ab.mov";
    if linked(&beside, &generated.join(link)) {
        kept.push(link);
    }
    kept.sort_unstable();

    // A project of no media, as one whose file is missing is opened, tells nothing of them.
    let all = names_in(&generated);
    sweep(dir.path(), &Project::new());
    assert_eq!(names_in(&generated), all);
    sweep(dir.path(), &project);
    assert_eq!(names_in(&generated), kept);
    assert!(beside.is_file());
}

#[test]
fn a_whole_file_stays_with_missing_older_partial_or_unreadable_project_and_journal() {
    let dir = tempfile::tempdir().unwrap();
    let generated = dir.path().join(FOLDER);
    std::fs::create_dir(&generated).unwrap();
    let whole = "Talk-ss2-0123456789ab.mov";
    // What stays of the file, and of a `.part` of it, as a project is opened whose media name
    // neither: a record of the file may have been taken away just then.
    let left = || {
        for name in [whole, "Talk-ss2-0123456789ab.mov.part"] {
            std::fs::write(generated.join(name), b"a file").unwrap();
        }
        sweep(dir.path(), &Project::sample());
        names_in(&generated)
    };
    let [project, journal] = [PROJECT_FILE, JOURNAL_FILE].map(|name| dir.path().join(name));
    // Neither is there; then both are, and say a file of other media.
    assert_eq!(left(), [whole]);
    let other = br#"{"path":"E:\\film\\generated\\m7-ss2-0123456789ab.mov"}"#;
    std::fs::write(&project, other).unwrap();
    std::fs::write(&journal, other).unwrap();
    assert_eq!(left(), [whole]);
    // `project.json` says it, by the path that it was recorded by, and in other letters.
    let said = br#"{"path":"E:\\film\\generated\\TALK-SS2-0123456789AB.MOV"}"#;
    std::fs::write(&project, said).unwrap();
    assert_eq!(left(), [whole]);
    // An older or partially synced snapshot may omit the record. Neither deletes the file.
    std::fs::write(&project, other).unwrap();
    assert_eq!(left(), [whole]);
    std::fs::write(&project, b"{\"media\":[").unwrap();
    std::fs::write(&journal, b"unfinished journal record").unwrap();
    assert_eq!(left(), [whole]);
    let recorded = b"\xff{\"path\":\"/mnt/film/generated/Talk-ss2-0123456789ab.mov\"}";
    std::fs::write(&journal, recorded).unwrap();
    assert_eq!(left(), [whole]);
    // What cannot be read, as a folder in its place, may say it.
    std::fs::remove_file(&journal).unwrap();
    std::fs::create_dir(&journal).unwrap();
    assert_eq!(left(), [whole]);
    // All finished files stay, including those absent from both files or named after a JSON escape.
    let [second, third] = ["Talk-ss3-0123456789ab.mov", "Talk-ss4-0123456789ab.mov"];
    for name in [second, third] {
        std::fs::write(generated.join(name), b"a file").unwrap();
    }
    let escaped = br#"{"path":"E:\u005cfilm\u005cgenerated\u005cTalk-ss3-0123456789ab.mov"}"#;
    std::fs::remove_dir(&journal).unwrap();
    std::fs::write(&journal, escaped).unwrap();
    std::fs::write(&project, said).unwrap();
    assert_eq!(left(), [whole, second, third]);
}

#[cfg(windows)]
#[test]
fn a_temporary_file_held_by_another_program_stays_without_stopping_the_sweep() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = tempfile::tempdir().unwrap();
    let generated = dir.path().join(FOLDER);
    std::fs::create_dir(&generated).unwrap();
    let names = [
        "m1-ss2-0123456789ab.mov.part",
        "m2-ss2-0123456789ab.mov.part",
    ];
    for name in names {
        std::fs::write(generated.join(name), b"unfinished").unwrap();
    }
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(generated.join(names[0]))
        .unwrap();
    sweep(dir.path(), &Project::sample());
    assert_eq!(names_in(&generated), [names[0]]);
    drop(held);
    sweep(dir.path(), &Project::sample());
    assert_eq!(names_in(&generated), [] as [String; 0]);
}

/// On macOS a file that is open can be deleted, but not one that is locked, as the Finder locks it
/// (the flag `uchg`): it stays as a file held by another program does on Windows.
#[cfg(target_os = "macos")]
#[test]
fn a_temporary_file_locked_in_the_finder_stays_without_stopping_the_sweep() {
    let dir = tempfile::tempdir().unwrap();
    let generated = dir.path().join(FOLDER);
    std::fs::create_dir(&generated).unwrap();
    let names = [
        "m1-ss2-0123456789ab.mov.part",
        "m2-ss2-0123456789ab.mov.part",
    ];
    for name in names {
        std::fs::write(generated.join(name), b"unfinished").unwrap();
    }
    let lock = |flag: &str| {
        let done = std::process::Command::new("/usr/bin/chflags")
            .arg(flag)
            .arg(generated.join(names[0]))
            .status()
            .unwrap();
        assert!(done.success(), "chflags {flag}");
    };
    lock("uchg");
    sweep(dir.path(), &Project::sample());
    let left = names_in(&generated);
    // Unlocked before anything is asserted, so that the folder can be deleted in any case.
    lock("nouchg");
    assert_eq!(left, [names[0]]);
    sweep(dir.path(), &Project::sample());
    assert_eq!(names_in(&generated), [] as [String; 0]);
}

#[test]
fn nothing_is_deleted_where_generated_is_a_link_to_another_folder() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let names = ["m1-ss2-0123456789ab.mov", "m1-ss2-0123456789ab.mov.part"];
    for name in names {
        std::fs::write(elsewhere.path().join(name), b"a file").unwrap();
    }
    let link = dir.path().join(FOLDER);
    #[cfg(windows)]
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(elsewhere.path())
        .output()
        .is_ok_and(|output| output.status.success());
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(elsewhere.path(), &link).is_ok();
    assert!(made, "the link is made");
    assert_eq!(names_in(&link), names);
    sweep(dir.path(), &Project::sample());
    assert!(!delete_part(
        dir.path(),
        &Project::sample(),
        &link.join(names[0])
    ));
    assert_eq!(names_in(elsewhere.path()), names);
    let _ = std::fs::remove_dir(&link);
}

/// The change that has m1 name `scaled` as the file that Super Scale made of it.
fn set_scaled(scaled: &Value) -> Value {
    json!({"op": "set_media_ai", "id": "m1", "scaled": scaled})
}

/// The change that adds media `film` whose own file is the one at `path`.
fn taken_in(path: &str) -> Value {
    let mut film = serde_json::to_value(&*Project::sample().media[0]).unwrap();
    film["id"] = json!("film");
    film["path"] = json!(path);
    json!({"op": "add_media", "media": film})
}

/// Make each of `changes` to the project of `parts`: each a step of the desktop, or a change of
/// the engine's own, which is none.
fn change(parts: &VideoParts, changes: &[Value], steps: bool) {
    let mut state = parts.state.blocking_lock();
    for change in changes {
        let change = change.clone();
        if steps {
            state.apply_for(Kind::Desktop, vec![change]).unwrap();
        } else {
            let op: Op = serde_json::from_value(change).unwrap();
            state.apply_engine_own(vec![op]).unwrap();
        }
    }
}

#[test]
fn a_finished_file_stays_after_records_are_removed_with_or_without_undo() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let generated = dir.path().join(FOLDER);
    std::fs::create_dir(&generated).unwrap();
    let path = generated.join(file_name("m1", 2, &digest_of(2)).unwrap());
    let text = path.to_str().unwrap();
    // Whether the file is left once these changes were made, each a step or none.
    let left = |changes: &[Value], steps: bool| {
        let parts = parts_in(dir.path(), &runtime);
        change(&parts, changes, steps);
        std::fs::write(&path, b"made").unwrap();
        sweep(dir.path(), &parts.state.blocking_lock().snapshot());
        path.is_file()
    };
    assert!(left(&[], true));
    let scaled = serde_json::to_value(record(text, &"0".repeat(64), &digest_of(2))).unwrap();
    let (given, taken) = (set_scaled(&scaled), set_scaled(&Value::Null));
    // Named by a record, and by one that an undo gives back.
    assert!(left(std::slice::from_ref(&given), false));
    assert!(left(&[given.clone(), taken.clone()], true));
    // Even a removal without an undo step leaves the finished file for recovery.
    assert!(left(&[given, taken], false));
    // As the file of media itself, and of media that an undo adds again.
    let (added, removed) = (taken_in(text), json!({"op": "remove_media", "id": "film"}));
    assert!(left(std::slice::from_ref(&added), false));
    assert!(left(&[added.clone(), removed.clone()], true));
    assert!(left(&[added, removed], false));
    // Sweeping again keeps the same finished file.
    let parts = parts_in(dir.path(), &runtime);
    std::fs::write(&path, b"made").unwrap();
    sweep(dir.path(), &parts.state.blocking_lock().snapshot());
    assert!(path.is_file());
}

#[test]
fn recording_a_replacement_keeps_both_finished_files_for_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let generated = dir.path().join(FOLDER);
    std::fs::create_dir(&generated).unwrap();
    let [before, after] =
        [2, 3].map(|factor| generated.join(file_name("m1", factor, &digest_of(factor)).unwrap()));
    let [old, new] = [(&before, 2), (&after, 3)].map(|(path, factor)| {
        let scaled = record(path.to_str().unwrap(), &"0".repeat(64), &digest_of(factor));
        set_scaled(&serde_json::to_value(scaled).unwrap())
    });
    let scale = json!({"op": "set_media_ai", "id": "m1", "super_scale": SuperScale::new(3)});
    // The old file is named by nothing else; by media whose own file it is; and by a step.
    for (other, step, left) in [
        (None, false, true),
        (Some(taken_in(before.to_str().unwrap())), false, true),
        (None, true, true),
    ] {
        let parts = parts_in(dir.path(), &runtime);
        for path in [&before, &after] {
            std::fs::write(path, b"made").unwrap();
        }
        change(&parts, std::slice::from_ref(&old), step);
        change(&parts, other.as_slice(), false);
        change(&parts, std::slice::from_ref(&scale), false);
        change(&parts, std::slice::from_ref(&new), false);
        sweep(dir.path(), &parts.state.blocking_lock().snapshot());
        assert_eq!(before.is_file(), left, "{other:?} {step}");
        assert!(after.is_file());
    }
}
