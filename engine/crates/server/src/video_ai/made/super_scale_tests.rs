//! The tests of Super Scale (video spec §10.4): what a scaled file is made by and named, which
//! record is current and which file is read, which file is ever deleted, the mix by Sharpness,
//! Lanczos and the frames of 4:2:2, what the project and an export want, and an export that asks
//! and waits on jobs that stand in for the model's, with no model, card or file of media.
//!
//! Guessed bounds (each a guess until the verification pass runs them):
//!
//! | test | bound | why |
//! |---|---|---|
//! | `lanczos_keeps_a_flat_picture_flat_and_makes_its_rows_band_by_band_as_whole` | `1e-5` | sums of floats of six taps |
//! | `the_estimate_of_the_time_left_waits_for_eight_pictures` | `1e-9` | durations of whole milliseconds |

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use columbina_model::super_scale::{OutputScale, OutputSuperScale};

use super::*;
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
fn a_scaled_file_is_deleted_only_in_the_generated_folder_of_the_project_and_named_as_made() {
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
        assert!(!delete(project, "m1", kept), "{}", kept.display());
        assert!(kept.is_file(), "{}", kept.display());
    }
    // Named through `..`, or not absolute: never, whatever it names.
    let around = generated.join("..").join(FOLDER).join(&name);
    assert!(!delete(project, "m1", &around));
    assert!(!delete(project, "m1", Path::new(&name)));
    assert!(inside.is_file());
    // A folder of such a name is no file.
    let folder = generated.join(file_name("m1", 3, &settings).unwrap());
    std::fs::create_dir(&folder).unwrap();
    assert!(!delete(project, "m1", &folder));
    assert!(folder.is_dir());
    // The file that the job made, in the project's own folder: deleted.
    assert!(deletable(project, "m1", &inside));
    assert!(delete(project, "m1", &inside));
    assert!(!inside.exists());
    // A file in the generated folder of another project is not of this one.
    let elsewhere = tempfile::tempdir().unwrap();
    let theirs = elsewhere.path().join(FOLDER);
    std::fs::create_dir_all(&theirs).unwrap();
    let their_file = theirs.join(&name);
    std::fs::write(&their_file, b"a file").unwrap();
    assert!(!delete(project, "m1", &their_file));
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
