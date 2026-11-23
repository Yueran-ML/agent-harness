//! Proxies of camera raw, without `ffmpeg`: the settings that are baked into them and named by
//! their key, which proxy is read, the arguments that encode them from developed frames, and the
//! frames written, developed as the fake plugin (`media/fake-plugin/fake.rs`) develops them by a
//! source written here that draws its pictures.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};

use columbina_media::raw::{
    picture_of, Cancel, RawAudio, RawClip, RawColor, RawFacts, RawFrame, RawPixels, RawRequest,
    RawSettings, SettingSpec, Tier,
};
use columbina_media::{MediaError, Rate};
use columbina_model::raw::{CameraRaw, RawValue};
use columbina_model::{Facts, Project, Proxy, Time};
use serde_json::json;

use super::{
    arguments, current, file_name, key_in_name, key_of, known, numbers_of, sizes, Develop,
};
use crate::proxy::Recipe;

#[path = "../../../media/fake-plugin/fake.rs"]
mod fake;

/// Settings of camera raw of numbers.
fn camera(settings: &[(&str, f64)]) -> CameraRaw {
    CameraRaw(
        settings
            .iter()
            .map(|&(id, value)| (id.to_owned(), RawValue::Number(value)))
            .collect::<BTreeMap<_, _>>(),
    )
}

/// The sample project, its first media item with a picture read by the fake plugin when it was
/// taken in; and the id of that media.
fn project() -> (Project, String) {
    let mut project = Project::sample();
    let media = project
        .media
        .iter_mut()
        .find(|media| media.facts.video.is_some())
        .expect("the sample has media with a picture");
    media.read_by = Some("fake-raw".to_owned());
    let id = media.id.clone();
    (project, id)
}

/// The key that the proxy of media `id` of a project is made with.
fn key(project: &Project, id: &str) -> String {
    known(project)
        .get(id)
        .expect("the media is camera raw")
        .key
        .clone()
}

#[test]
fn the_settings_baked_into_a_proxy_of_camera_raw_are_those_of_its_media_over_the_project_and_not_those_of_a_clip(
) {
    let (mut project, id) = project();
    let before = key(&project, &id);
    let clip = project
        .timelines
        .iter_mut()
        .flat_map(|timeline| &mut timeline.tracks)
        .flat_map(|track| &mut track.clips)
        .find(|clip| clip.media().is_some_and(|media| *media == id))
        .expect("the sample has a clip of the media");
    clip.raw = Some(camera(&[("exposure", 3.0)]));
    assert_eq!(key(&project, &id), before);
    project
        .raw
        .insert("fake-raw".to_owned(), camera(&[("exposure", 2.0)]));
    let defaulted = key(&project, &id);
    assert_ne!(defaulted, before);
    // A default of another source is not of this media.
    project
        .raw
        .insert("other-raw".to_owned(), camera(&[("exposure", 1.0)]));
    assert_eq!(key(&project, &id), defaulted);
    let media = project
        .media
        .iter_mut()
        .find(|media| media.id == id)
        .expect("the media is there");
    media.raw = Some(camera(&[("exposure", -1.0), ("tint", 0.0)]));
    let known = known(&project);
    assert_ne!(known[&id].key, defaulted);
    assert_eq!(
        known[&id].settings,
        camera(&[("exposure", -1.0), ("tint", 0.0)])
    );
    // Media that no plugin read is no camera raw.
    assert_eq!(known.len(), 1);
}

#[test]
fn a_proxy_of_camera_raw_is_named_by_the_key_of_its_settings_and_is_one_of_the_proxies() {
    let name = file_name("m1", "0123456789abcdef", "a1b2c3d4e5f6");
    assert_eq!(name, "m1-0123456789ab-ra1b2c3d4e5f6.mov");
    assert!(crate::proxy::proxy_name(&name));
    assert_eq!(
        key_in_name(&format!("C:/p/cache/proxies/{name}")),
        Some("a1b2c3d4e5f6")
    );
    assert_eq!(key_in_name("C:/p/cache/proxies/m1-0123456789ab.mov"), None);
    // An id of media that ends as a key does not make an ordinary proxy one of camera raw.
    assert_eq!(key_in_name("x-ra1b2c3d4e5f6-0123456789ab.mov"), None);
    assert!(crate::proxy::proxy_name("x-ra1b2c3d4e5f6-0123456789ab.mov"));
    assert!(!crate::proxy::proxy_name("m1-0123456789ab-rnothex.mov"));
    assert_eq!(key_of(&CameraRaw::default()).len(), 12);
}

#[test]
fn a_proxy_of_camera_raw_is_read_only_while_the_settings_that_it_was_developed_with_are_in_force() {
    let (mut project, id) = project();
    let made = key(&project, &id);
    let at = project
        .media
        .iter()
        .position(|media| media.id == id)
        .expect("the media is there");
    let digest = project.media[at].identity.digest.clone();
    let proxy = |name: String| Proxy {
        path: format!("C:/p/cache/proxies/{name}"),
        width: 64,
        height: 36,
        codec: "hevc".to_owned(),
        digest_of_source: digest.clone(),
    };
    project.media[at].proxy = Some(proxy(file_name(&id, &digest, &made)));
    assert!(current(Some(&project), &project.media[at]));
    project
        .raw
        .insert("fake-raw".to_owned(), camera(&[("exposure", 2.0)]));
    assert!(!current(Some(&project), &project.media[at]));
    // An ordinary proxy is read whatever is set of camera raw.
    project.media[at].proxy = Some(proxy(crate::proxy::file_name(&id, &digest)));
    assert!(current(Some(&project), &project.media[at]));
}

#[test]
fn the_proxy_of_camera_raw_is_encoded_from_developed_frames_on_its_input_and_never_from_its_file() {
    let args = arguments(
        Recipe::Prores,
        (32, 18),
        (32, 18),
        Rate { num: 24, den: 1 },
        std::path::Path::new("/p/cache/proxies/m1.mov.part"),
        None,
    );
    let text = args.join(" ");
    assert!(
        text.contains(
            "-f rawvideo -pix_fmt rgba64le -video_size 32x18 -framerate 24/1 \
             -protocol_whitelist pipe -i pipe:0"
        ),
        "{text}"
    );
    assert!(text.contains("scale=32:18:flags=bicubic:out_color_matrix=bt709:out_range=tv"));
    assert!(text.contains("-pix_fmt yuv422p10le -colorspace bt709 -color_range tv"));
    assert!(text.contains("-c:v prores_ks"));
    assert_eq!(args.iter().filter(|arg| *arg == "-i").count(), 1);
    assert_eq!(
        args.last().map(String::as_str),
        Some("file:/p/cache/proxies/m1.mov.part")
    );
    let nvenc = arguments(
        Recipe::Nvenc,
        (64, 36),
        (64, 36),
        Rate {
            num: 24000,
            den: 1001,
        },
        std::path::Path::new("/p/m1.mov.part"),
        None,
    )
    .join(" ");
    assert!(nvenc.contains("-framerate 24000/1001"));
    assert!(nvenc.contains("-pix_fmt p010le"));
    assert!(nvenc.contains("-profile:v main10"));
}

#[test]
fn a_proxy_of_camera_raw_is_developed_at_the_smallest_tier_that_covers_its_size() {
    let mut facts = fake_facts(&fake::Clip::default());
    facts.sizes = vec![
        (Tier::Full, 3840, 2160),
        (Tier::Half, 1920, 1080),
        (Tier::Quarter, 960, 540),
    ];
    assert_eq!(
        sizes(&facts, (3840, 2160)),
        ((1920, 1080), Tier::Half, Some((1920, 1080)))
    );
    facts.sizes = vec![
        (Tier::Full, 6144, 3456),
        (Tier::Half, 3072, 1728),
        (Tier::Quarter, 1536, 864),
    ];
    assert_eq!(
        sizes(&facts, (6144, 3456)),
        ((1920, 1080), Tier::Half, Some((3072, 1728)))
    );
    // A clip no larger than a proxy is developed whole.
    facts.sizes = vec![(Tier::Full, 64, 36), (Tier::Half, 32, 18)];
    assert_eq!(
        sizes(&facts, (64, 36)),
        ((64, 36), Tier::Full, Some((64, 36)))
    );
}

#[test]
fn a_proxy_has_its_frames_numbered_from_zero_as_the_clip_has() {
    assert_eq!(
        numbers_of(48),
        ((0..8).collect::<Vec<i64>>(), (40..48).collect::<Vec<i64>>())
    );
    assert_eq!(numbers_of(3), (vec![0, 1, 2], vec![0, 1, 2]));
}

/// A clip developed as the fake plugin develops it, in-process; what it was asked is kept.
struct Drawn {
    clip: fake::Clip,
    facts: RawFacts,
    asked: Mutex<Vec<(i64, Tier, String)>>,
}

/// What the fake plugin says of a clip: its tiers, in words, with an exposure and a tint.
fn fake_facts(clip: &fake::Clip) -> RawFacts {
    let spec = |value: serde_json::Value| serde_json::from_value::<SettingSpec>(value).unwrap();
    RawFacts {
        facts: Facts {
            duration: Time {
                ticks: clip.frames,
                scale: 24,
            },
            video: None,
            audio: None,
            timecode: None,
            reel: None,
            time_reference: None,
        },
        source: "fake-raw".to_owned(),
        format: "fraw".to_owned(),
        frames: clip.frames,
        sizes: [Tier::Full, Tier::Half, Tier::Quarter]
            .into_iter()
            .map(|tier| {
                let (width, height) = clip.size(tier.divisor());
                (tier, width, height)
            })
            .collect(),
        pixels: vec![RawPixels::Rgba16],
        sound: None,
        metadata: BTreeMap::new(),
        settings: vec![
            spec(json!({"id": "exposure", "type": "number", "min": -5, "max": 5})),
            spec(json!({"id": "tint", "type": "choice",
                        "options": [{"value": "none"}, {"value": "red"}]})),
        ],
        camera: RawSettings::default(),
        sidecar: None,
        targets: Vec::new(),
    }
}

impl RawClip for Drawn {
    fn facts(&self) -> &RawFacts {
        &self.facts
    }

    fn frame(&self, request: &RawRequest<'_>) -> Result<RawFrame, MediaError> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((request.frame, request.tier, request.settings.key()));
        let look = fake::Look::of(&request.settings.to_json());
        let divisor = request.tier.divisor();
        let data = fake::pixels(&self.clip, request.frame, divisor, look, false);
        let (width, height) = self.clip.size(divisor);
        Ok(RawFrame {
            picture: picture_of(request.frame, width, height, request.pixels, data)?,
            tier: request.tier,
            color: RawColor::default(),
        })
    }

    fn audio(&self, _: i64, _: u32, _: Option<&Cancel>) -> Result<RawAudio, MediaError> {
        Err(MediaError::Unsupported("the clip has no sound".to_owned()))
    }
}

#[test]
fn the_frames_of_a_proxy_are_developed_at_its_tier_with_the_settings_of_its_media_and_written_rows_packed(
) {
    // 100 pixels wide, so that the rows of a frame of half the width (400 bytes) are padded to
    // 448 in the picture, and not in what is written.
    let made = fake::Clip {
        width: 100,
        height: 36,
        frames: 3,
        ..fake::Clip::default()
    };
    let drawn = Drawn {
        clip: made.clone(),
        facts: fake_facts(&made),
        asked: Mutex::default(),
    };
    let settings = crate::play::camera_raw::sent(
        &camera(&[("exposure", 1.0), ("unknown", 4.0)]),
        &drawn.facts.settings,
    );
    let develop = Develop {
        clip: &drawn,
        tier: Tier::Half,
        size: made.size(2),
        settings: &settings,
        frames: 3,
    };
    let mut written = Vec::new();
    develop
        .feed(&mut written, &AtomicBool::new(false))
        .expect("every frame is developed");
    let look = fake::Look {
        exposure: 1.0,
        ..fake::Look::default()
    };
    let expected: Vec<u8> = (0..3)
        .flat_map(|frame| fake::pixels(&made, frame, 2, look, false))
        .collect();
    assert_eq!(written, expected);
    let asked = drawn
        .asked
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    // A setting that the source does not describe is not sent.
    let key = RawSettings::of_json(&json!({"exposure": 1.0})).key();
    assert_eq!(
        asked,
        (0..3)
            .map(|frame| (frame, Tier::Half, key.clone()))
            .collect::<Vec<_>>()
    );
    // A frame of another size than its tier says is no frame of the proxy.
    let wrong = Develop {
        size: (64, 36),
        ..develop
    };
    assert!(wrong
        .feed(&mut Vec::new(), &AtomicBool::new(false))
        .is_err());
    // A proxy that is stopped develops nothing more.
    let mut nothing = Vec::new();
    assert!(develop.feed(&mut nothing, &AtomicBool::new(true)).is_err());
    assert_eq!(nothing, Vec::<u8>::new());
}
