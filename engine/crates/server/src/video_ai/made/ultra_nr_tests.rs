//! The tests of `UltraNR` (video spec §10.5): the mix of synthetic pictures and its threads,
//! the resizing of a denoised picture, Analyze of synthetic noise, and what the seam finds by
//! mode, with no model and no card.
//!
//! Guessed bounds (each a guess until the verification pass runs them):
//!
//! | test | bound | why |
//! |---|---|---|
//! | `analyze_finds_the_noise_of_a_flat_picture_within_its_guess` | luma within 15 % of `2 × 255 × σ`, chroma below 0.05 | the median of some 3 800 residuals of Gaussian noise; grey noise has no chroma |
//! | `analyze_looks_for_the_flattest_block_of_the_picture` | luma below 1 | the flat half holds no noise |
//! | `analyze_measures_the_patch_given_in_the_upright_picture` | as the first | as the first |
//! | the mixes and the resizing | `1e-3`, `2e-3` | what half floats keep of values of 0..1 |

use std::sync::atomic::AtomicBool;

use columbina_model::grade::ai::{MotionEffects, NrRadius, SpatialMode};
use columbina_model::grade::{Link, Node, NodeKind, OUTPUT, SOURCE};
use columbina_model::{Corrector, Grade, Time};

use super::*;
use crate::play::sources::Provenance;
use crate::video_ai::jobs::VideoJobs;

/// Whether `a` and `b` are within `tolerance` of each other.
fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

/// The settings of `UltraNR` of these thresholds, link and blend.
fn nr(luma: f64, chroma: f64, linked: bool, blend: f64) -> SpatialNr {
    SpatialNr {
        mode: SpatialMode::Ultra,
        radius: NrRadius::Medium,
        luma,
        chroma,
        linked,
        blend,
        patch: None,
    }
}

/// A picture of R'G'B'A of `width` × `height`, of `at(x, y)` at each pixel.
fn rgba(width: u32, height: u32, mut at: impl FnMut(u32, u32) -> [f32; 4]) -> Plane<[f32; 4]> {
    let mut data = Vec::with_capacity(width as usize * height as usize);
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

/// A picture of R'G'B' of `width` × `height`, of `at(x, y)` at each pixel.
fn rgb(width: u32, height: u32, at: impl Fn(u32, u32) -> [f32; 3]) -> Plane<[f32; 3]> {
    let four = rgba(width, height, |x, y| {
        let [red, green, blue] = at(x, y);
        [red, green, blue, 1.0]
    });
    rgb_of(&four)
}

/// The picture read of the tests: 37 × 23, of colours that change across and down.
fn read_picture() -> Plane<[f32; 4]> {
    rgba(37, 23, |x, y| {
        let (x, y) = (x as f32 / 36.0, y as f32 / 22.0);
        [x, f32::midpoint(x, y), y, 1.0]
    })
}

/// The denoised picture of the tests, of the size of [`read_picture`]: other colours, of values
/// that half floats keep as they are.
fn denoised_picture() -> Plane<[f32; 3]> {
    rgb(37, 23, |x, y| {
        let at = |value: u32| float_of_half(half(value as f32 / 64.0));
        [at(x % 64), at((x + y) % 64), at((2 * y) % 64)]
    })
}

/// The halves of a mix as R'G'B' floats.
fn floats_of(halves: &[u16]) -> Vec<[f32; 3]> {
    halves
        .as_chunks::<3>()
        .0
        .iter()
        .map(|pixel| pixel.map(float_of_half))
        .collect()
}

/// Whether every pixel of `got` is within `tolerance` of `want` of the same place.
fn all_close(got: &[[f32; 3]], want: &[[f32; 3]], tolerance: f64) -> bool {
    got.len() == want.len()
        && got.iter().zip(want).all(|(a, b)| {
            a.iter()
                .zip(b)
                .all(|(a, b)| close(f64::from(*a), f64::from(*b), tolerance))
        })
}

/// The R'G'B' of the pixels of a picture of R'G'B'A.
fn rgb_pixels(plane: &Plane<[f32; 4]>) -> Vec<[f32; 3]> {
    rgb_of(plane).data
}

/// The luma of a pixel, by BT.709's weights.
fn luma_of([red, green, blue]: [f32; 3]) -> f64 {
    f64::from(KR * red + KG * green + KB * blue)
}

#[test]
fn the_mix_is_the_same_whatever_the_number_of_threads() {
    let read = read_picture();
    let denoised = denoised_picture();
    let made = picture_of(&denoised);
    for settings in [
        nr(10.0, 40.0, false, 0.0),
        nr(25.0, 25.0, true, 30.0),
        nr(100.0, 0.0, false, 100.0),
    ] {
        let weights = Weights::of(&settings);
        let one = mix(&read, &Denoised::Floats(&denoised), weights, 1);
        for threads in [2, 3, 7, 8, 64] {
            assert_eq!(
                mix(&read, &Denoised::Floats(&denoised), weights, threads),
                one,
                "{threads} threads"
            );
        }
        // The halves of a made picture mix as the floats that they hold.
        assert_eq!(mix(&read, &Denoised::Halves(&made), weights, 3), one);
    }
}

#[test]
fn the_weights_of_a_node_are_its_thresholds_over_full_at_held_to_one_and_its_blend() {
    assert_eq!(
        Weights::of(&nr(5.0, 50.0, false, 20.0)),
        Weights {
            luma: 0.2,
            chroma: 1.0,
            kept: 0.2
        }
    );
    // Linked, the chroma's threshold is the luma's.
    assert_eq!(
        Weights::of(&nr(5.0, 50.0, true, 0.0)),
        Weights {
            luma: 0.2,
            chroma: 0.2,
            kept: 0.0
        }
    );
    assert_eq!(
        Weights::of(&nr(100.0, 100.0, false, 100.0)),
        Weights {
            luma: 1.0,
            chroma: 1.0,
            kept: 1.0
        }
    );
}

#[test]
fn thresholds_of_naught_keep_the_picture_read_and_full_ones_take_the_denoised() {
    let read = read_picture();
    let denoised = denoised_picture();
    let source = Denoised::Floats(&denoised);
    let none = floats_of(&mix(
        &read,
        &source,
        Weights::of(&nr(0.0, 0.0, false, 0.0)),
        2,
    ));
    assert!(all_close(&none, &rgb_pixels(&read), 1e-3));
    for full in [25.0, 60.0, 100.0] {
        let all = floats_of(&mix(
            &read,
            &source,
            Weights::of(&nr(full, full, false, 0.0)),
            2,
        ));
        assert!(all_close(&all, &denoised.data, 1e-3), "{full}");
    }
    // Half of FULL_AT: half of the way, in luma and chroma alike.
    let half_way = floats_of(&mix(
        &read,
        &source,
        Weights::of(&nr(12.5, 12.5, false, 0.0)),
        2,
    ));
    let middle: Vec<[f32; 3]> = rgb_pixels(&read)
        .iter()
        .zip(&denoised.data)
        .map(|(a, b)| [0, 1, 2].map(|channel| f32::midpoint(a[channel], b[channel])))
        .collect();
    assert!(all_close(&half_way, &middle, 1e-3));
}

#[test]
fn nr_blend_mixes_the_picture_read_back() {
    let read = read_picture();
    let denoised = denoised_picture();
    let source = Denoised::Floats(&denoised);
    let kept = floats_of(&mix(
        &read,
        &source,
        Weights::of(&nr(25.0, 25.0, false, 100.0)),
        4,
    ));
    assert!(all_close(&kept, &rgb_pixels(&read), 1e-3));
    let half_back = floats_of(&mix(
        &read,
        &source,
        Weights::of(&nr(25.0, 25.0, false, 50.0)),
        4,
    ));
    let middle: Vec<[f32; 3]> = rgb_pixels(&read)
        .iter()
        .zip(&denoised.data)
        .map(|(a, b)| [0, 1, 2].map(|channel| f32::midpoint(a[channel], b[channel])))
        .collect();
    assert!(all_close(&half_back, &middle, 1e-3));
}

#[test]
fn unlinked_thresholds_move_luma_and_chroma_each_by_its_own_and_linked_ones_by_the_luma() {
    let read = read_picture();
    let denoised = denoised_picture();
    let source = Denoised::Floats(&denoised);
    let shown = rgb_pixels(&read);
    // Luma alone: the luma of the denoised, the chroma (R' − Y', B' − Y') of the picture read.
    let luma = floats_of(&mix(
        &read,
        &source,
        Weights::of(&nr(25.0, 0.0, false, 0.0)),
        2,
    ));
    for ((got, read), denoised) in luma.iter().zip(&shown).zip(&denoised.data) {
        assert!(close(luma_of(*got), luma_of(*denoised), 1e-3));
        for channel in [0, 2] {
            let chroma = |pixel: [f32; 3]| f64::from(pixel[channel]) - luma_of(pixel);
            assert!(close(chroma(*got), chroma(*read), 2e-3));
        }
    }
    // Chroma alone: the luma of the picture read.
    let chroma = floats_of(&mix(
        &read,
        &source,
        Weights::of(&nr(0.0, 25.0, false, 0.0)),
        2,
    ));
    for (got, read) in chroma.iter().zip(&shown) {
        assert!(close(luma_of(*got), luma_of(*read), 1e-3));
    }
    // Linked, a chroma threshold of naught is the luma's: all of the denoised picture.
    let linked = floats_of(&mix(
        &read,
        &source,
        Weights::of(&nr(25.0, 0.0, true, 0.0)),
        2,
    ));
    assert!(all_close(&linked, &denoised.data, 1e-3));
}

#[test]
fn the_tents_of_a_side_add_up_to_one_and_lie_within_it() {
    for (from, to) in [
        (1, 5),
        (5, 1),
        (7, 3),
        (3, 7),
        (1920, 960),
        (960, 1920),
        (1080, 1080),
    ] {
        let taps = tents(from, to);
        assert_eq!(taps.len(), to as usize, "{from} to {to}");
        for (start, weights) in &taps {
            let sum: f32 = weights.iter().sum();
            assert!(close(f64::from(sum), 1.0, 1e-5), "{from} to {to}: {sum}");
            assert!(start + weights.len() <= from as usize, "{from} to {to}");
        }
    }
}

#[test]
fn a_denoised_picture_is_resized_to_the_picture_read() {
    let flat = picture_of(&rgb(8, 6, |_, _| [0.25, 0.5, 0.75]));
    for (width, height) in [(3, 2), (13, 9), (8, 6)] {
        let resized = resized(&flat, width, height);
        assert_eq!((resized.width, resized.height), (width, height));
        assert!(resized
            .data
            .iter()
            .all(|pixel| close(f64::from(pixel[0]), 0.25, 1e-3)
                && close(f64::from(pixel[1]), 0.5, 1e-3)
                && close(f64::from(pixel[2]), 0.75, 1e-3)));
    }
    // A ramp made half as wide: each pixel is the ramp at its middle.
    let ramp = picture_of(&rgb(8, 1, |x, _| [x as f32 / 7.0; 3]));
    let half_as_wide = resized(&ramp, 4, 1);
    for at in [1_usize, 2] {
        let centre = 2.0 * at as f64 + 0.5;
        let value = f64::from(half_as_wide.data[at][0]);
        assert!(close(value, centre / 7.0, 2e-3), "{at}: {value}");
    }
}

/// A source of noise of the tests, the same at every run: xorshift and Box–Muller.
struct Noise(u64);

impl Noise {
    /// Uniform in 0..1, never 0.
    fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
    }

    /// Of the normal distribution of mean 0 and deviation 1.
    fn gaussian(&mut self) -> f64 {
        let (a, b) = (self.uniform(), self.uniform());
        (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
    }
}

/// Grey of 0.5 with grey noise of deviation `sigma` where `noisy(x, y)`, the same added to R',
/// G' and B'; `width` × `height`.
fn noisy_grey(
    width: u32,
    height: u32,
    sigma: f64,
    noisy: impl Fn(u32, u32) -> bool,
) -> Plane<[f32; 4]> {
    let mut noise = Noise(0x9e37_79b9_7f4a_7c15);
    rgba(width, height, |x, y| {
        let grain = if noisy(x, y) {
            (noise.gaussian() * sigma) as f32
        } else {
            0.0
        };
        let value = 0.5 + grain;
        [value, value, value, 1.0]
    })
}

#[test]
fn analyze_finds_the_noise_of_a_flat_picture_within_its_guess() {
    let sigma = 3.0 / 255.0;
    let picture = noisy_grey(256, 192, sigma, |_, _| true);
    let found = analyze(&picture, 0, false, None).unwrap();
    let expected = sigma * 255.0 * 2.0;
    assert!(
        close(found.luma, expected, 0.15 * expected),
        "{} against {expected}",
        found.luma
    );
    assert!(found.chroma < 0.05, "{}", found.chroma);
    // The block of 64 × 64 it measured, in shares of the picture, on the grid of 16.
    let [x, y, width, height] = found.patch;
    assert!(close(width, 64.0 / 256.0, 1e-9) && close(height, 64.0 / 192.0, 1e-9));
    assert!(close((x * 256.0) % 16.0, 0.0, 1e-9) && close((y * 192.0) % 16.0, 0.0, 1e-9));
}

#[test]
fn analyze_looks_for_the_flattest_block_of_the_picture() {
    // A checkerboard on the left half, grey with no noise on the right.
    let picture = rgba(256, 128, |x, y| {
        let value = if x < 128 {
            if (x + y) % 2 == 0 {
                0.1
            } else {
                0.9
            }
        } else {
            0.5
        };
        [value, value, value, 1.0]
    });
    let found = analyze(&picture, 0, false, None).unwrap();
    assert!(found.patch[0] >= 0.5, "{:?}", found.patch);
    assert!(found.luma < 1.0, "{}", found.luma);
}

#[test]
fn analyze_measures_the_patch_given_in_the_upright_picture() {
    // 64 wide and 128 high as stored, noisy above and flat below; turned a quarter clockwise,
    // the top of what is stored is the right of the upright picture.
    let sigma = 3.0 / 255.0;
    let picture = noisy_grey(64, 128, sigma, |_, y| y < 64);
    let expected = sigma * 255.0 * 2.0;
    let left = analyze(&picture, 90, false, Some([0.0, 0.0, 0.5, 1.0])).unwrap();
    assert!(left.luma < 1.0, "{}", left.luma);
    let given = [0.0, 0.0, 0.5, 1.0];
    assert!(
        left.patch
            .iter()
            .zip(given)
            .all(|(got, want)| close(*got, want, 1e-12)),
        "{:?}",
        left.patch
    );
    let right = analyze(&picture, 90, false, Some([0.5, 0.0, 0.5, 1.0])).unwrap();
    assert!(
        close(right.luma, expected, 0.15 * expected),
        "{} against {expected}",
        right.luma
    );
    // Not turned, the noise is above.
    let above = analyze(&picture, 0, false, Some([0.0, 0.0, 1.0, 0.5])).unwrap();
    assert!(close(above.luma, expected, 0.15 * expected));
}

#[test]
fn a_patch_of_fewer_than_three_pixels_a_side_or_not_of_numbers_is_refused() {
    let picture = noisy_grey(64, 64, 0.0, |_, _| false);
    for patch in [
        [0.0, 0.0, 0.01, 0.5],
        [0.5, 0.5, 0.5, 0.0],
        [f64::NAN, 0.0, 0.5, 0.5],
        [0.0, f64::INFINITY, 0.5, 0.5],
    ] {
        assert!(
            analyze(&picture, 0, false, Some(patch)).is_err(),
            "{patch:?}"
        );
    }
    assert!(analyze(&picture, 0, false, Some([0.0, 0.0, 0.5, 0.5])).is_ok());
}

/// A clip of the sample like `clip` whose grade sends its source into a node with `nr`.
fn with_ultra_nr(clip: &Clip, nr: SpatialNr) -> Clip {
    let corrector = Corrector {
        motion: Some(MotionEffects { spatial: Some(nr) }),
        ..Corrector::default()
    };
    let node = Node {
        kind: NodeKind::Corrector(Box::new(corrector)),
        ..Node::corrector("n1")
    };
    let mut grade = Grade {
        nodes: vec![node],
        links: vec![Link::rgb(SOURCE, "n1"), Link::rgb("n1", OUTPUT)],
    };
    grade.sort_links();
    Clip {
        grade,
        ..clip.clone()
    }
}

/// What a reader gives of `picture`, source frame `frame` of the original of `media`, for c1.
fn read_of(picture: Arc<NativePicture>, media: &Media, frame: i64) -> Read {
    let tick = Time {
        ticks: frame * 614,
        scale: 15360,
    };
    Read {
        picture,
        exact: true,
        source: crate::transport::Source::Original,
        rotation: 0,
        provenance: Provenance {
            clip: "c1".into(),
            media: media.id.clone(),
            identity: media.identity.clone(),
            source: crate::transport::Source::Original,
            proxy_version: 0,
            requested_tick: tick,
            requested_frame: frame,
            decoded_frame: frame,
            decoded_tick: tick,
        },
        raw: None,
        scaled_pending: false,
    }
}

/// The picture read of [`read_picture`] as a picture of the file (R'G'B'A of half floats), of
/// frame `frame`.
fn read_native(frame: i64) -> Arc<NativePicture> {
    let like = NativePicture {
        frame,
        ..NativePicture::default()
    };
    Arc::new(Picture::of(&read_picture()).native(&like))
}

#[test]
fn denoised_is_off_without_ultra_nr_or_of_camera_raw_and_pending_while_the_hooks_are_off() {
    let project = Project::sample();
    let plain: &Clip = &project.timelines[0].tracks[0].clips[0];
    let media: &Media = &project.media[0];
    let read = read_of(read_native(4), media, 4);
    let hooks = Hooks::default();
    for wanted in [Wanted::Preview, Wanted::Export] {
        assert!(matches!(
            denoised(&hooks, &project, plain, media, &read, wanted),
            Found::Off
        ));
        let clip = with_ultra_nr(plain, nr(20.0, 20.0, true, 0.0));
        assert!(matches!(
            denoised(&hooks, &project, &clip, media, &read, wanted),
            Found::Pending
        ));
        let mut raw = media.clone();
        raw.read_by = Some("acme-raw".into());
        assert!(matches!(
            denoised(&hooks, &project, &clip, &raw, &read, wanted),
            Found::Off
        ));
    }
}

#[test]
fn a_draw_takes_what_is_made_and_else_stands_in_and_asks_in_a_preview_or_makes_it_in_an_export() {
    let made = || picture_of(&rgb(2, 2, |_, _| [0.5; 3]));
    let asked = std::cell::Cell::new(0);
    let making = std::cell::Cell::new(0);
    let ask = || asked.set(asked.get() + 1);
    let make = || {
        making.set(making.get() + 1);
        Some(made())
    };
    for wanted in [Wanted::Preview, Wanted::Export] {
        assert!(matches!(
            decided(Stored::Made(made()), wanted, ask, make),
            Decided::Made(_)
        ));
        assert!(matches!(
            decided(Stored::Nothing, wanted, ask, make),
            Decided::AsRead
        ));
    }
    assert_eq!((asked.get(), making.get()), (0, 0));
    assert!(matches!(
        decided(Stored::Missing, Wanted::Preview, ask, make),
        Decided::Pending
    ));
    assert_eq!((asked.get(), making.get()), (1, 0));
    assert!(matches!(
        decided(Stored::Missing, Wanted::Export, ask, make),
        Decided::Made(_)
    ));
    assert_eq!((asked.get(), making.get()), (1, 1));
    // An export whose picture could not be made stands in.
    assert!(matches!(
        decided(Stored::Missing, Wanted::Export, ask, || None),
        Decided::Pending
    ));
}

#[test]
fn denoised_mixes_what_the_series_holds_keeps_the_mix_and_asks_its_job_where_it_holds_none() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let playing = Arc::new(AtomicBool::new(false));
    let jobs = Arc::new(VideoJobs::new());
    let parts = VideoParts::for_tests(dir.path(), Arc::clone(&jobs), &runtime, &playing);
    let hooks = Hooks::default();
    hooks.attach(&parts);
    let project = Project::sample();
    let settings = nr(10.0, 20.0, false, 30.0);
    let clip = with_ultra_nr(&project.timelines[0].tracks[0].clips[0], settings.clone());
    let media: &Media = &project.media[0];
    let made = picture_of(&denoised_picture());
    let id = series_of(media, parts.ai.device_of(MODEL));
    let series = Series::open(&parts.stores, &id, CHUNK, ENCODING).unwrap();
    series.put(4, &made.to_bytes()).unwrap();
    series.flush().unwrap();
    // Held: the two mixed, at the size of what was read, where it was read.
    let read = read_of(read_native(4), media, 4);
    let Found::Ready(shown) = denoised(&hooks, &project, &clip, media, &read, Wanted::Preview)
    else {
        panic!("the denoised picture is held");
    };
    let mixed = mix(
        &media_io::coded(&read.picture),
        &Denoised::Halves(&made),
        Weights::of(&settings),
        1,
    );
    let expected = Picture {
        width: 37,
        height: 23,
        halves: mixed,
    }
    .native(&read.picture);
    assert_eq!(*shown, expected);
    // Drawn again, the mix that this thread kept.
    let Found::Ready(again) = denoised(&hooks, &project, &clip, media, &read, Wanted::Preview)
    else {
        panic!("the denoised picture is held");
    };
    assert!(Arc::ptr_eq(&shown, &again));
    // Not held: a stand-in in a preview, and the job of the clip asked as the engine's own.
    let other = read_of(read_native(5), media, 5);
    assert!(matches!(
        denoised(&hooks, &project, &clip, media, &other, Wanted::Preview),
        Found::Pending
    ));
    let listed = jobs.list();
    assert!(listed.iter().any(|job| job["kind"] == KIND), "{listed:?}");
    // An item kept empty (a picture that could not be read): shown as it was read.
    series.put(6, &[]).unwrap();
    let empty = read_of(read_native(6), media, 6);
    let Found::Ready(as_read) = denoised(&hooks, &project, &clip, media, &empty, Wanted::Export)
    else {
        panic!("an empty item is shown as read");
    };
    assert!(Arc::ptr_eq(&as_read, &empty.picture));
}

#[test]
fn the_job_s_frames_are_those_the_clip_shows_or_those_asked_within_the_media() {
    let project = Project::sample();
    let timeline: &Timeline = &project.timelines[0];
    let clip: &Clip = &timeline.tracks[0].clips[0];
    let media: &Media = &project.media[0];
    // c1 shows frames 0 to 99 of m1, one a frame.
    assert_eq!(
        frames_of(&project, timeline, clip, media, None).runs(),
        [[0, 99]]
    );
    // Asked: within the media, whose 10 s at 25 frames a second are frames 0 to 249.
    assert_eq!(
        frames_of(&project, timeline, clip, media, Some([-5, 10])).runs(),
        [[0, 10]]
    );
    assert_eq!(
        frames_of(&project, timeline, clip, media, Some([240, 900])).runs(),
        [[240, 249]]
    );
    // What a series holds of what is wanted, and what it lacks.
    let wanted = Ranges::from(vec![[0, 9], [20, 29]]);
    let held = Ranges::from(vec![[5, 24]]);
    assert_eq!(gaps_of(&wanted, &held), [[0, 4], [25, 29]]);
    assert_eq!(within(&wanted, &held).runs(), [[5, 9], [20, 24]]);
}

#[test]
fn the_project_wants_a_job_of_each_clip_of_ultra_nr_on_a_track_of_picture_that_is_on() {
    let mut project = Project::sample();
    assert_eq!(wanted(&project), [] as [Value; 0]);
    let with = with_ultra_nr(
        &project.timelines[0].tracks[0].clips[0],
        nr(20.0, 20.0, true, 0.0),
    );
    project.timelines[0].tracks[0].clips[0] = with.into();
    assert_eq!(
        wanted(&project),
        [json!({"kind": "ultra_nr", "timeline": "t1", "clip": "c1"})]
    );
    // A track that is off, or media of camera raw, wants none.
    project.timelines[0].tracks[0].enabled = false;
    assert_eq!(wanted(&project), [] as [Value; 0]);
    project.timelines[0].tracks[0].enabled = true;
    project.media[0].read_by = Some("acme-raw".into());
    assert_eq!(wanted(&project), [] as [Value; 0]);
}
