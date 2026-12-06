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
    arguments, current, file_name, key_in_name, key_of, known, numbers_of, sizes, Develop, Unfed,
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
    // VideoToolbox encodes the developed frames, and decodes nothing.
    let videotoolbox = arguments(
        Recipe::VideoToolbox,
        (64, 36),
        (64, 36),
        Rate { num: 24, den: 1 },
        std::path::Path::new("/p/m1.mov.part"),
        None,
    )
    .join(" ");
    assert!(!videotoolbox.contains("-hwaccel"), "{videotoolbox}");
    assert!(videotoolbox.contains("-pix_fmt p010le"), "{videotoolbox}");
    assert!(
        videotoolbox.contains("-c:v hevc_videotoolbox -profile:v main10 -g 1"),
        "{videotoolbox}"
    );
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

/// What is wrong with the frames of a clip from a frame on: they cannot be developed, or each
/// holds fewer bytes than its rows.
#[derive(Clone, Copy, Debug)]
enum Spoilt {
    Undeveloped,
    Short,
}

/// A clip developed as `drawn` develops it, but whose frames from `from` on are `spoilt`.
struct Spoiling<'a> {
    drawn: &'a Drawn,
    from: i64,
    spoilt: Spoilt,
}

impl RawClip for Spoiling<'_> {
    fn facts(&self) -> &RawFacts {
        self.drawn.facts()
    }

    fn frame(&self, request: &RawRequest<'_>) -> Result<RawFrame, MediaError> {
        if request.frame < self.from {
            return self.drawn.frame(request);
        }
        match self.spoilt {
            Spoilt::Undeveloped => Err(MediaError::Read("the plugin ended".to_owned())),
            Spoilt::Short => {
                let mut developed = self.drawn.frame(request)?;
                let row = developed.picture.luma_stride;
                developed.picture.luma.truncate(row);
                Ok(developed)
            }
        }
    }

    fn audio(
        &self,
        frame: i64,
        samples: u32,
        cancel: Option<&Cancel>,
    ) -> Result<RawAudio, MediaError> {
        self.drawn.audio(frame, samples, cancel)
    }
}

/// An input that was closed, as that of an `ffmpeg` that ended: nothing can be written to it.
struct Closed;

impl std::io::Write for Closed {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_frames_of_a_proxy_that_stop_say_whether_a_frame_could_not_be_written() {
    /// The three frames of `clip`, of 64 × 36, as a proxy develops them.
    fn develop<'a>(clip: &'a dyn RawClip, settings: &'a RawSettings) -> Develop<'a> {
        Develop {
            clip,
            tier: Tier::Full,
            size: (64, 36),
            settings,
            frames: 3,
        }
    }
    let made = fake::Clip {
        frames: 3,
        ..fake::Clip::default()
    };
    let drawn = Drawn {
        clip: made.clone(),
        facts: fake_facts(&made),
        asked: Mutex::default(),
    };
    let settings = RawSettings::default();
    let going = AtomicBool::new(false);
    // A frame that cannot be developed, that holds fewer bytes than its rows, or that is of
    // another size than its tier is the source's, and a proxy that is stopped is stopped: none is
    // a frame that could not be written.
    for (spoilt, why) in [
        (
            Spoilt::Undeveloped,
            "the frame 1 cannot be developed: the plugin ended",
        ),
        (
            Spoilt::Short,
            "the frame 1 cannot be written: the picture holds fewer bytes than its rows",
        ),
    ] {
        let spoiling = Spoiling {
            drawn: &drawn,
            from: 1,
            spoilt,
        };
        assert_eq!(
            develop(&spoiling, &settings).feed(&mut Vec::new(), &going),
            Err(Unfed::Developing(why.to_owned())),
            "{spoilt:?}"
        );
    }
    let wrong = Develop {
        size: (32, 18),
        ..develop(&drawn, &settings)
    };
    assert_eq!(
        wrong.feed(&mut Vec::new(), &going),
        Err(Unfed::Developing(
            "the frame 0 was developed at 64x36, not 32x18".to_owned()
        ))
    );
    assert_eq!(
        develop(&drawn, &settings).feed(&mut Vec::new(), &AtomicBool::new(true)),
        Err(Unfed::Developing("the proxy was stopped".to_owned()))
    );
    // A frame that cannot be written to the input is told so.
    assert_eq!(
        develop(&drawn, &settings).feed(&mut Closed, &going),
        Err(Unfed::Writing(format!(
            "the frame 0 cannot be written: {}",
            std::io::Error::from(std::io::ErrorKind::BrokenPipe)
        )))
    );
}

/// The proxies of camera raw made by a fake `ffmpeg`, a script of the shell: what becomes of a
/// proxy whose frames cannot all be written to it, and what is remembered of its encoders.
#[cfg(unix)]
mod fed {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use columbina_media::raw::{RawSettings, Tier};
    use columbina_media::{Rate, Time, VideoFacts};
    use columbina_model::Proxy;

    use super::{fake, fake_facts, Drawn, Spoiling, Spoilt};
    use crate::proxy::raw::{arguments, encode_by_recipes, run_fed, Develop, ENDING};
    use crate::proxy::tests::{NO_CARD, NO_ENCODER};
    use crate::proxy::{
        encoders, recipes, Encoder, Hooks, Job, Made, Note, Proxies, Ran, Recipe, Setup,
    };

    /// What the fake `ffmpeg` does where its encoder of VideoToolbox is to make the proxy, as an
    /// `ffmpeg` on a Mac whose graphics have no encoder of HEVC does: it reads a few frames (three
    /// of 256 × 144, of 8 bytes a pixel), says that the encoder could make no compression
    /// session, and ends with 187.
    fn no_encoder() -> String {
        format!(
            "head -c {} > /dev/null\ncat >&2 <<'SAID'\n{}\nSAID\nexit 187",
            3 * 256 * 144 * 8,
            NO_ENCODER.join("\n")
        )
    }

    /// What it does where its encoder of NVENC is to make the proxy, as an `ffmpeg` on a computer
    /// with no card of NVIDIA does: it reads some of the first frame, says that NVENC could not
    /// be opened, and ends with 1.
    fn no_card() -> String {
        format!(
            "head -c 65536 > /dev/null\ncat >&2 <<'SAID'\n{}\nSAID\nexit 1",
            NO_CARD.join("\n")
        )
    }

    /// What it does where it reads every frame and ends well, having written nothing.
    const READS_ALL: &str = "cat > /dev/null\nexit 0";

    /// What it does where it reads some of the first frame and ends well, saying nothing.
    const READS_SOME: &str = "head -c 65536 > /dev/null\nexit 0";

    /// What it does where it reads some of the first frame and ends well, saying something.
    const ENDS_WELL_SAYING_SOMETHING: &str =
        "head -c 65536 > /dev/null\necho 'nothing more is read' >&2\nexit 0";

    /// What it does where it reads some of the first frame and fails, saying nothing.
    const FAILS_SILENTLY: &str = "head -c 65536 > /dev/null\nexit 1";

    /// What it does where it neither reads its input nor ends.
    const NEITHER_READS_NOR_ENDS: &str = "exec sleep 30";

    /// What it does where it says something, closes its input at once, and does not end.
    const CLOSES_ITS_INPUT: &str = "echo 'no frame is read' >&2\nexec 0<&-\nexec sleep 30";

    /// What it does where it reads every frame that it is given, and fails once its input ends,
    /// saying why.
    const FAILS_ONCE_ITS_INPUT_ENDS: &str =
        "cat > /dev/null\necho 'its input ended too soon' >&2\nexit 1";

    /// What it does where it reads every frame that it is given, says something once its input
    /// ends, and does not end.
    const SAYS_SOMETHING_ONCE_ITS_INPUT_ENDS: &str =
        "cat > /dev/null\necho 'its input ended' >&2\nexec sleep 30";

    /// The encoder of HEVC of VideoToolbox, as `ffmpeg -encoders` lists it.
    const VIDEOTOOLBOX: &str =
        " V....D hevc_videotoolbox    VideoToolbox H.265 Encoder (codec hevc)";

    /// The encoder of HEVC of NVENC, as `ffmpeg -encoders` lists it.
    const NVENC: &str = " V....D hevc_nvenc           NVIDIA NVENC hevc encoder (codec hevc)";

    /// A fake `ffmpeg` in `dir` that says that it has the encoders of VideoToolbox and of
    /// ProRes, and does `videotoolbox` where it is to encode by VideoToolbox, as
    /// `fake_ffmpeg_of` makes it.
    fn fake_ffmpeg(dir: &Path, videotoolbox: &str, prores: &str) -> (PathBuf, PathBuf) {
        fake_ffmpeg_of(dir, VIDEOTOOLBOX, videotoolbox, prores)
    }

    /// A fake `ffmpeg` in `dir` that says that it has an encoder of HEVC (`hevc`, as
    /// `ffmpeg -encoders` lists it) and that of ProRes, writes the arguments of each run that
    /// makes a proxy into a file of its calls, a line each, and then does `by_hevc` where it is
    /// to encode by that encoder of HEVC, and `prores` where it is to encode in ProRes. Gives the
    /// fake and the file of its calls.
    fn fake_ffmpeg_of(dir: &Path, hevc: &str, by_hevc: &str, prores: &str) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;

        let name = hevc
            .split_whitespace()
            .nth(1)
            .expect("the encoder is named");
        let calls = dir.join("calls");
        let ffmpeg = dir.join("ffmpeg");
        let script = format!(
            "#!/bin/sh\n\
             case \" $* \" in\n\
             *\" -encoders \"*)\n\
             echo '{hevc}'\n\
             echo ' VFS... prores_ks            Apple ProRes (iCodec Pro) (codec prores)'\n\
             exit 0\n\
             ;;\n\
             esac\n\
             echo \"$*\" >> '{}'\n\
             case \" $* \" in\n\
             *\" {name} \"*)\n\
             {by_hevc}\n\
             ;;\n\
             *)\n\
             {prores}\n\
             ;;\n\
             esac\n",
            calls.display()
        );
        std::fs::write(&ffmpeg, script).unwrap();
        std::fs::set_permissions(&ffmpeg, std::fs::Permissions::from_mode(0o755)).unwrap();
        (ffmpeg, calls)
    }

    /// The encoder of each run that the fake made a proxy by, in order.
    fn encoders_called(calls: &Path) -> Vec<&'static str> {
        std::fs::read_to_string(calls)
            .unwrap_or_default()
            .lines()
            .map(|line| {
                if line.contains(" hevc_videotoolbox ") {
                    "hevc_videotoolbox"
                } else if line.contains(" hevc_nvenc ") {
                    "hevc_nvenc"
                } else if line.contains(" prores_ks ") {
                    "prores_ks"
                } else {
                    panic!("a run by no encoder of the fake: {line}")
                }
            })
            .collect()
    }

    /// The maker of proxies of a project in `dir` by `ffmpeg`, by the recipes of `encoder` alone
    /// where it is given, and whose `ffmpeg` may write no frame for `watchdog`.
    fn maker(dir: &Path, ffmpeg: &Path, encoder: Option<Encoder>, watchdog: Duration) -> Proxies {
        let setup = Setup {
            ffmpeg: Some(ffmpeg.to_owned()),
            encoder,
            watchdog,
            ..Setup::default()
        };
        Proxies::new(&setup, &dir.join("project"))
    }

    /// The job of the proxy of a clip of camera raw of 24 frames.
    fn job() -> Job {
        Job {
            media: "m1".to_owned(),
            source: PathBuf::from("/media/A001_C003.fraw"),
            digest: "0".repeat(64),
            video: VideoFacts {
                still: false,
                width: 256,
                height: 144,
                rate: Rate { num: 24, den: 1 },
                codec: "fraw".to_owned(),
                bits: 16,
                rotation: 0,
                mirror: false,
                color: None,
            },
            duration: Time {
                ticks: 24,
                scale: 24,
            },
            checked: true,
            fresh: false,
            asked: true,
        }
    }

    /// What the maker calls in the engine: nothing is told or set.
    fn hooks() -> Hooks {
        Hooks {
            notify: Box::new(|_: &Note| {}),
            made: Box::new(|_: &str, _: &Proxy| Made::Set),
            twin: Box::new(|_: &str| None),
        }
    }

    /// A clip of the fake plugin of 256 × 144 and 24 frames, each of which is larger, in words of
    /// 16 bits, than what a pipe of the system holds.
    fn drawn() -> Drawn {
        let clip = fake::Clip {
            width: 256,
            height: 144,
            frames: 24,
            ..fake::Clip::default()
        };
        Drawn {
            facts: fake_facts(&clip),
            clip,
            asked: Mutex::default(),
        }
    }

    /// Run the fake `ffmpeg` on the frames of `develop` by `recipe`, as the maker of `proxies`
    /// does.
    fn run(proxies: &Proxies, ffmpeg: &Path, recipe: Recipe, develop: &Develop<'_>) -> Ran {
        let inner = proxies.inner.as_ref().unwrap();
        let part = inner.dir.join("m1-000000000000-ra1b2c3d4e5f6.mov.part");
        let args = arguments(
            recipe,
            develop.size,
            develop.size,
            Rate { num: 24, den: 1 },
            &part,
            None,
        );
        run_fed(
            inner,
            ffmpeg,
            &args,
            recipe,
            &job(),
            &hooks(),
            &AtomicBool::new(false),
            &Arc::new(Mutex::new(None)),
            &mut 0.0,
            develop,
        )
    }

    /// Why a run failed, which it must have.
    fn failed(ran: Ran) -> String {
        match ran {
            Ran::Failed(message) => message,
            Ran::Wrote(frames) => panic!("it wrote {frames} frames"),
            Ran::Stuck => panic!("it was stuck"),
        }
    }

    #[test]
    fn an_ffmpeg_that_ended_before_its_frames_were_written_says_why_and_its_encoder_is_not_tried_again(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (ffmpeg, calls) = fake_ffmpeg(dir.path(), &no_encoder(), READS_ALL);
        let proxies = maker(dir.path(), &ffmpeg, None, crate::proxy::WATCHDOG);
        let inner = proxies.inner.as_ref().unwrap();
        let drawn = drawn();
        let settings = RawSettings::default();
        let develop = Develop {
            clip: &drawn,
            tier: Tier::Full,
            size: drawn.clip.size(1),
            settings: &settings,
            frames: 24,
        };
        let made = |key: &str| {
            encode_by_recipes(
                inner,
                &ffmpeg,
                &hooks(),
                &job(),
                &AtomicBool::new(false),
                &Arc::new(Mutex::new(None)),
                &develop,
                develop.size,
                key,
            )
        };
        // VideoToolbox failed as its ffmpeg said, not as the frames that could no longer be
        // written to it; ProRes read every frame, and wrote no proxy.
        let Err(failure) = made("a1b2c3d4e5f6") else {
            panic!("a proxy was made");
        };
        assert!(
            failure.message.starts_with(
                "the proxy cannot be made: hevc_videotoolbox: ffmpeg ended with exit status: \
                 187: [hevc_videotoolbox @ 0x7874c78a80] Cannot create compression session: \
                 -12903; prores_ks: "
            ),
            "{}",
            failure.message
        );
        assert!(inner.videotoolbox_failed.load(Ordering::Acquire));
        assert!(!inner.nvenc_failed.load(Ordering::Acquire));
        // The next proxy of camera raw is not tried by VideoToolbox.
        assert!(made("0f0e0d0c0b0a").is_err());
        assert_eq!(
            encoders_called(&calls),
            ["hevc_videotoolbox", "prores_ks", "prores_ks"]
        );
    }

    #[test]
    fn nvenc_that_ended_before_the_frames_of_camera_raw_were_written_says_why_and_is_not_tried_again(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (ffmpeg, calls) = fake_ffmpeg_of(dir.path(), NVENC, &no_card(), READS_ALL);
        let proxies = maker(dir.path(), &ffmpeg, None, crate::proxy::WATCHDOG);
        let inner = proxies.inner.as_ref().unwrap();
        let drawn = drawn();
        let settings = RawSettings::default();
        let develop = Develop {
            clip: &drawn,
            tier: Tier::Full,
            size: drawn.clip.size(1),
            settings: &settings,
            frames: 24,
        };
        let made = |key: &str| {
            encode_by_recipes(
                inner,
                &ffmpeg,
                &hooks(),
                &job(),
                &AtomicBool::new(false),
                &Arc::new(Mutex::new(None)),
                &develop,
                develop.size,
                key,
            )
        };
        // NVENC failed as its ffmpeg said (which is what `proxy_recipe_failed` logs of it), not
        // as the frame that could no longer be written to it.
        let Err(failure) = made("a1b2c3d4e5f6") else {
            panic!("a proxy was made");
        };
        let nvenc = failure
            .message
            .strip_prefix("the proxy cannot be made: hevc_nvenc: ")
            .and_then(|rest| rest.split_once("; prores_ks: "))
            .map(|(nvenc, _)| nvenc);
        assert_eq!(
            nvenc,
            Some(format!("ffmpeg ended with exit status: 1: {}", NO_CARD[0]).as_str()),
            "{}",
            failure.message
        );
        assert!(inner.nvenc_failed.load(Ordering::Acquire));
        assert!(!inner.videotoolbox_failed.load(Ordering::Acquire));
        // The next proxy of camera raw is not tried by NVENC.
        assert!(made("0f0e0d0c0b0a").is_err());
        assert_eq!(
            encoders_called(&calls),
            ["hevc_nvenc", "prores_ks", "prores_ks"]
        );
        // Nor is an ordinary proxy, whose recipes are chosen as here, by NVENC or by CUDA.
        assert_eq!(
            recipes(
                &encoders(inner, &ffmpeg),
                inner.nvenc_failed.load(Ordering::Acquire),
                inner.videotoolbox_failed.load(Ordering::Acquire),
                inner.setup.encoder,
            ),
            [Recipe::Prores]
        );
    }

    #[test]
    fn a_frame_that_cannot_be_written_to_an_ffmpeg_that_did_not_fail_saying_why_is_why_it_failed() {
        let dir = tempfile::tempdir().unwrap();
        let drawn = drawn();
        let settings = RawSettings::default();
        let develop = Develop {
            clip: &drawn,
            tier: Tier::Full,
            size: drawn.clip.size(1),
            settings: &settings,
            frames: 24,
        };
        // One that read some of the first frame and ended well, saying nothing or something, or
        // failed saying nothing.
        for (case, prores) in [
            ("ended well", READS_SOME),
            ("ended well, saying something", ENDS_WELL_SAYING_SOMETHING),
            ("silent", FAILS_SILENTLY),
        ] {
            let (ffmpeg, _) = fake_ffmpeg(dir.path(), &no_encoder(), prores);
            let proxies = maker(dir.path(), &ffmpeg, None, crate::proxy::WATCHDOG);
            let message = failed(run(&proxies, &ffmpeg, Recipe::Prores, &develop));
            assert!(
                message.starts_with("the frame 0 cannot be written: "),
                "{case}: {message}"
            );
        }
        // One that read every frame and ended well wrote what it wrote: here nothing, and no
        // frame was told.
        let (ffmpeg, _) = fake_ffmpeg(dir.path(), &no_encoder(), READS_ALL);
        let proxies = maker(dir.path(), &ffmpeg, None, crate::proxy::WATCHDOG);
        assert!(matches!(
            run(&proxies, &ffmpeg, Recipe::Prores, &develop),
            Ran::Wrote(0)
        ));
    }

    #[test]
    fn an_ffmpeg_that_does_not_end_once_its_frames_cannot_be_written_is_killed_in_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let drawn = drawn();
        let settings = RawSettings::default();
        let develop = Develop {
            clip: &drawn,
            tier: Tier::Full,
            size: drawn.clip.size(1),
            settings: &settings,
            frames: 24,
        };
        // A frame that cannot be developed, for one that neither reads its input nor ends; a
        // frame that cannot be written, for one that closed its input, saying something, and does
        // not end. Each is killed, and what it said is not taken as why.
        let wrong = Develop {
            size: (64, 36),
            ..develop
        };
        for (prores, develop, why) in [
            (
                NEITHER_READS_NOR_ENDS,
                &wrong,
                "the frame 0 was developed at 256x144, not 64x36",
            ),
            (
                CLOSES_ITS_INPUT,
                &develop,
                "the frame 0 cannot be written: ",
            ),
        ] {
            let (ffmpeg, _) = fake_ffmpeg(dir.path(), &no_encoder(), prores);
            let proxies = maker(dir.path(), &ffmpeg, None, crate::proxy::WATCHDOG);
            let started = Instant::now();
            let message = failed(run(&proxies, &ffmpeg, Recipe::Prores, develop));
            assert!(message.starts_with(why), "{prores}: {message}");
            assert!(started.elapsed() < Duration::from_secs(15), "{prores}");
        }
        // One that neither reads the frames nor ends is stopped by the watchdog, as any that
        // writes no frame is.
        let (ffmpeg, _) = fake_ffmpeg(dir.path(), &no_encoder(), NEITHER_READS_NOR_ENDS);
        let proxies = maker(dir.path(), &ffmpeg, None, Duration::from_secs(1));
        let started = Instant::now();
        assert!(matches!(
            run(&proxies, &ffmpeg, Recipe::Prores, &develop),
            Ran::Stuck
        ));
        assert!(started.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn a_frame_that_cannot_be_developed_is_why_it_failed_whatever_ffmpeg_says_once_its_input_ends()
    {
        let dir = tempfile::tempdir().unwrap();
        let drawn = drawn();
        let spoiling = Spoiling {
            drawn: &drawn,
            from: 3,
            spoilt: Spoilt::Undeveloped,
        };
        let settings = RawSettings::default();
        let develop = Develop {
            clip: &spoiling,
            tier: Tier::Full,
            size: drawn.clip.size(1),
            settings: &settings,
            frames: 24,
        };
        // One that fails once its input ends, saying why, and one that says something then and
        // does not end, are killed at once: what they say is not taken as why, and they are not
        // given a while to end by themselves, as one that a frame could not be written to is.
        for prores in [
            FAILS_ONCE_ITS_INPUT_ENDS,
            SAYS_SOMETHING_ONCE_ITS_INPUT_ENDS,
        ] {
            let (ffmpeg, _) = fake_ffmpeg(dir.path(), &no_encoder(), prores);
            let proxies = maker(dir.path(), &ffmpeg, None, crate::proxy::WATCHDOG);
            let started = Instant::now();
            let message = failed(run(&proxies, &ffmpeg, Recipe::Prores, &develop));
            let took = started.elapsed();
            assert_eq!(
                message, "the frame 3 cannot be developed: the plugin ended",
                "{prores}"
            );
            assert!(took < ENDING, "{prores}: {took:?}");
        }
    }
}
