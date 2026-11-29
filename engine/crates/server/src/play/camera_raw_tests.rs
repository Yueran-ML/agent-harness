//! Camera raw read through the pool of readers, by a source that is written here: it develops
//! pictures that tell their frame, their tier and their exposure, remembers what it was asked,
//! and fails when it is told to, as a plugin whose process has ended does. DNGs alone are read
//! by the source of `CinemaDNG`, of files that their test writes.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use columbina_media::columbina_libraw::synthetic::Dng;
use columbina_media::raw::{picture_of, Cancel, RawAudio, RawFacts, RawFrame};
use columbina_media::Hardware;
use columbina_model::project::{Clip, Timeline, Track, TrackKind};
use columbina_model::resolve::{self, Content};
use columbina_model::shared::shared;
use columbina_model::{apply, Facts, Op};
use serde_json::json;

use super::super::ahead::{Request, TrackReader, Want};
use super::super::sources::Sources;
use super::*;

/// What the source was asked a frame with: its number, its tier and its settings.
type Asked = (i64, Tier, String);

#[derive(Default)]
struct Shared {
    asked: Mutex<Vec<Asked>>,
    failing: AtomicBool,
}

impl Shared {
    fn failure(&self) -> Option<MediaError> {
        self.failing
            .load(Ordering::Acquire)
            .then(|| MediaError::Plugin {
                plugin: "fake-raw".to_owned(),
                message: "its process ended".to_owned(),
            })
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// A source of camera raw that reads the files of one extension.
struct FakeSource {
    extension: &'static str,
    shared: Arc<Shared>,
}

/// What it says of every clip: 48 frames of 64 by 36, developed at three tiers in words, with
/// an exposure and a tint that may be set.
fn facts() -> RawFacts {
    let spec = |value: serde_json::Value| serde_json::from_value::<SettingSpec>(value).unwrap();
    RawFacts {
        facts: Facts {
            duration: Time {
                ticks: 48,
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
        frames: 48,
        sizes: vec![
            (Tier::Full, 64, 36),
            (Tier::Half, 32, 18),
            (Tier::Quarter, 16, 9),
        ],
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

impl RawSource for FakeSource {
    fn id(&self) -> &'static str {
        "fake-raw"
    }

    fn name(&self) -> &'static str {
        "Fake RAW"
    }

    fn extensions(&self) -> Vec<String> {
        vec![self.extension.to_owned()]
    }

    fn probe(&self, _: &Path) -> Result<RawFacts, MediaError> {
        Ok(facts())
    }

    fn open(&self, _: &Path) -> Result<Box<dyn RawClip>, MediaError> {
        if let Some(failure) = self.shared.failure() {
            return Err(failure);
        }
        Ok(Box::new(FakeClip {
            facts: facts(),
            shared: Arc::clone(&self.shared),
        }))
    }
}

struct FakeClip {
    facts: RawFacts,
    shared: Arc<Shared>,
}

impl RawClip for FakeClip {
    fn facts(&self) -> &RawFacts {
        &self.facts
    }

    /// Every pixel is red of 1000 at no exposure, and twice that a stop; green of the number of
    /// the frame; and blue of what the tier divides the size by.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "small numbers, made for the test"
    )]
    fn frame(&self, request: &RawRequest<'_>) -> Result<RawFrame, MediaError> {
        if let Some(failure) = self.shared.failure() {
            return Err(failure);
        }
        self.shared
            .asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((request.frame, request.tier, request.settings.key()));
        let (width, height) = self
            .facts
            .size(request.tier)
            .ok_or_else(|| MediaError::Unsupported("no such tier".into()))?;
        let exposure = if let Some(SettingValue::Number(stops)) = request.settings.0.get("exposure")
        {
            *stops
        } else {
            0.0
        };
        let red = (1000.0 * exposure.exp2()).round() as u16;
        let pixel = [
            red,
            request.frame as u16,
            request.tier.divisor() as u16,
            u16::MAX,
        ];
        let data: Vec<u8> = (0..width * height)
            .flat_map(|_| pixel.into_iter().flat_map(u16::to_le_bytes))
            .collect();
        Ok(RawFrame {
            picture: picture_of(request.frame, width, height, request.pixels, data)?,
            tier: request.tier,
            color: raw::RawColor::default(),
        })
    }

    fn audio(&self, _: i64, _: u32, _: Option<&Cancel>) -> Result<RawAudio, MediaError> {
        Err(MediaError::Unsupported("it has no sound".into()))
    }
}

/// What the tests read: a pool whose camera raw is read by a source of `extension`, that
/// source's memory, the sample project with its media at `path` under the id `id`, and the
/// clip of the project that shows that media.
struct Bench {
    sources: Sources,
    raws: Raws,
    registry: Arc<Registry>,
    shared: Arc<Shared>,
    project: Project,
    clip: String,
}

fn source(extension: &'static str, shared: &Arc<Shared>) -> Arc<dyn RawSource> {
    Arc::new(FakeSource {
        extension,
        shared: Arc::clone(shared),
    })
}

fn bench(id: &str, path: &str, installed: bool) -> Bench {
    let shared = Arc::new(Shared::default());
    let registry = Arc::new(Registry::new());
    if installed {
        registry.set(vec![source("fraw", &shared)], Vec::new());
    }
    let raws = Raws::of(Arc::clone(&registry));
    let sources = Sources::new(Hardware::Off, Arc::new(|_, _| {})).with_raws(raws.clone());
    let mut project = Project::sample();
    let (clip, old) = project.timelines[0]
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find_map(|clip| Some((clip.id.clone(), clip.media()?.clone())))
        .expect("the sample has a clip of media");
    // The media of the sample under another id and at another path: its clips follow it.
    let text = serde_json::to_string(&project)
        .unwrap()
        .replace(&format!("\"{old}\""), &format!("\"{id}\""));
    project = serde_json::from_str(&text).unwrap();
    let media = project
        .media
        .iter_mut()
        .find(|media| media.id == id)
        .expect("the media was named anew");
    path.clone_into(&mut media.path);
    assert!(
        media.facts.video.is_some(),
        "the sample's media has a picture"
    );
    Bench {
        sources,
        raws,
        registry,
        shared,
        project,
        clip,
    }
}

impl Bench {
    fn media(&self) -> &Media {
        &self.project.media[0]
    }

    /// The tick of its media that the frame `frame` of it begins at.
    fn tick(&self, frame: i64) -> i64 {
        let media = self.media();
        let rate = media.facts.video.as_ref().unwrap().rate;
        rate.ticks_of(frame, media.facts.duration.scale)
    }

    /// Read the frame `frame` of the media as the clip shows it, shown at `shown`.
    fn read(&self, frame: i64, shown: Option<(u32, u32)>) -> Result<Read, MediaError> {
        self.sources
            .picture_of(
                Some(&self.project),
                self.media(),
                &self.clip,
                self.tick(frame),
                false,
                false,
                shown,
            )
            .map(|read| read.expect("camera raw is never busy"))
    }

    /// Set what the clip sets of its camera raw.
    fn set_clip(&mut self, raw: &serde_json::Value) {
        let op: Op = serde_json::from_value(json!({
            "op": "set_clip_raw", "timeline": self.project.timelines[0].id,
            "clip": self.clip, "raw": raw,
        }))
        .unwrap();
        apply(&mut self.project, op).unwrap();
    }

    /// Why its media is noted as not to be shown, if it is.
    fn noted(&self) -> Option<Unavailable> {
        unavailable()
            .into_iter()
            .find(|noted| noted.media == self.media().id)
    }
}

#[test]
fn a_clip_of_camera_raw_is_read_through_its_source_by_the_pool_that_reads_every_file() {
    let bench = bench("raw-plays", "A001_C003.fraw", true);
    let read = bench.read(3, None).unwrap();
    assert_eq!(read.picture.frame, 3);
    assert_eq!((read.picture.width, read.picture.height), (64, 36));
    assert_eq!(read.picture.rgba(0, 0), [1000, 3, 1, u16::MAX]);
    assert!(read.exact);
    assert_eq!(read.provenance.requested_frame, 3);
    assert_eq!(read.provenance.decoded_frame, 3);
    assert_eq!(read.raw.as_ref().map(|raw| raw.tier), Some(Tier::Full));
    // The frames that follow are asked of the same clip, each once.
    for frame in 4..8 {
        assert_eq!(bench.read(frame, None).unwrap().picture.frame, frame);
    }
    let frames: Vec<i64> = bench.shared.asked().iter().map(|asked| asked.0).collect();
    assert_eq!(frames, [3, 4, 5, 6, 7]);
    assert_eq!(bench.noted(), None);
}

#[test]
fn media_that_no_source_of_camera_raw_claims_is_left_to_libav() {
    let bench = bench("raw-not", "talk.mp4", true);
    let read = bench
        .raws
        .picture(Some(&bench.project), bench.media(), &bench.clip, 0, None);
    assert!(read.is_none());
    assert_eq!(bench.shared.asked(), [] as [Asked; 0]);
}

#[test]
fn a_dng_taken_in_as_a_still_of_tiff_is_refused_and_not_shown_as_the_first_of_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = Dng::plain(32, 24).bytes();
    for number in 1..=3 {
        std::fs::write(dir.path().join(format!("IMG_{number:04}.dng")), &bytes).unwrap();
    }
    // As an engine that read a DNG with libav took in the second.
    let second = dir.path().join("IMG_0002.dng");
    let mut bench = bench("raw-old-dng", &second.to_string_lossy(), false);
    let video = bench.project.media[0].facts.video.as_mut().unwrap();
    video.codec = "tiff".into();
    video.still = true;
    let error = bench.read(0, None).err().unwrap();
    assert_eq!(error.reason(), "unsupported");
    assert!(error.to_string().contains("Photo page"), "{error}");
    assert_eq!(bench.raws.developed(), 0);
    // Media of the same file that is no still is the sequence of the three, from its first.
    let video = bench.project.media[0].facts.video.as_mut().unwrap();
    video.still = false;
    let read = bench.read(0, None).unwrap();
    assert_eq!(read.provenance.requested_frame, 0);
    assert_eq!((read.picture.width, read.picture.height), (32, 24));
    assert_eq!(bench.raws.developed(), 1);
}

#[test]
fn a_frame_is_kept_by_its_settings_so_that_a_change_of_them_develops_it_anew() {
    let mut bench = bench("raw-settings", "A001_C004.fraw", true);
    let first = bench.read(5, None).unwrap();
    let again = bench.read(5, None).unwrap();
    assert!(Arc::ptr_eq(&first.picture, &again.picture), "it was kept");
    assert_eq!(bench.raws.developed(), 1);
    // A stop more on the clip: another key, and another picture.
    bench.set_clip(&json!({"exposure": 1.0}));
    let brighter = bench.read(5, None).unwrap();
    assert_eq!(brighter.picture.rgba(0, 0), [2000, 5, 1, u16::MAX]);
    assert_eq!(first.picture.rgba(0, 0), [1000, 5, 1, u16::MAX]);
    assert_eq!(bench.raws.developed(), 2);
    // What the source does not describe, or would not take, is not sent: the same key.
    bench.set_clip(&json!({"exposure": 1.0, "sharpness": 3, "tint": "blue"}));
    let same = bench.read(5, None).unwrap();
    assert!(Arc::ptr_eq(&brighter.picture, &same.picture));
    assert_eq!(bench.raws.developed(), 2);
    // Taken away again, the first frame is still kept by its own key.
    bench.set_clip(&json!(null));
    let back = bench.read(5, None).unwrap();
    assert!(Arc::ptr_eq(&first.picture, &back.picture));
    let settings: Vec<String> = bench
        .shared
        .asked()
        .into_iter()
        .map(|asked| asked.2)
        .collect();
    assert_eq!(settings, ["{}", r#"{"exposure":1.0}"#]);
}

#[test]
fn the_settings_of_the_media_and_of_the_project_are_in_force_under_those_of_the_clip() {
    let mut bench = bench("raw-levels", "A001_C005.fraw", true);
    let media = bench.media().id.clone();
    for op in [
        json!({"op": "set_raw_default", "source": "fake-raw", "raw": {"exposure": 2.0}}),
        json!({"op": "set_media_raw", "id": media, "raw": {"tint": "red"}}),
    ] {
        apply(&mut bench.project, serde_json::from_value(op).unwrap()).unwrap();
    }
    assert_eq!(bench.read(0, None).unwrap().picture.rgba(0, 0)[0], 4000);
    bench.set_clip(&json!({"exposure": -1.0}));
    assert_eq!(bench.read(0, None).unwrap().picture.rgba(0, 0)[0], 500);
    let settings: Vec<String> = bench
        .shared
        .asked()
        .into_iter()
        .map(|asked| asked.2)
        .collect();
    assert_eq!(
        settings,
        [
            r#"{"exposure":2.0,"tint":"red"}"#,
            r#"{"exposure":-1.0,"tint":"red"}"#
        ]
    );
}

#[test]
fn a_picture_shown_at_half_the_size_is_developed_at_the_half_tier_and_kept_apart() {
    let bench = bench("raw-tiers", "A001_C006.fraw", true);
    let half = bench.read(2, Some((32, 18))).unwrap();
    assert_eq!((half.picture.width, half.picture.height), (32, 18));
    assert_eq!(half.picture.rgba(0, 0), [1000, 2, 2, u16::MAX]);
    let raw = half.raw.as_ref().unwrap();
    assert_eq!(raw.tier, Tier::Half);
    assert!(raw.fits(Some((32, 18))) && raw.fits(Some((20, 10))));
    assert!(!raw.fits(Some((33, 18))) && !raw.fits(Some((16, 9))) && !raw.fits(None));
    // The same frame at the whole size is another key: neither is given for the other.
    let whole = bench.read(2, None).unwrap();
    assert_eq!(whole.picture.width, 64);
    let quarter = bench.read(2, Some((16, 9))).unwrap();
    assert_eq!(quarter.picture.width, 16);
    // Larger than the clip is, it is developed whole: shown, so not at the best that a render
    // asks (no size), and kept apart from it; shown larger again, it is the same picture.
    let shown = bench.read(2, Some((1920, 1080))).unwrap();
    assert_eq!(shown.picture.width, 64);
    assert!(!Arc::ptr_eq(&shown.picture, &whole.picture));
    let larger = bench.read(2, Some((3840, 2160))).unwrap();
    assert!(Arc::ptr_eq(&shown.picture, &larger.picture));
    let tiers: Vec<Tier> = bench.shared.asked().iter().map(|asked| asked.1).collect();
    assert_eq!(tiers, [Tier::Half, Tier::Full, Tier::Quarter, Tier::Full]);
    assert_eq!(tier_of(&facts().sizes, Some((17, 9))), Tier::Half);
}

#[test]
fn a_file_whose_plugin_is_not_installed_is_refused_by_its_name_until_the_plugin_is_there() {
    let bench = bench("raw-missing", "A001_C007.braw", false);
    let error = bench.read(0, None).err().unwrap();
    assert_eq!(error.reason(), "needs_plugin");
    assert_eq!(
        error.to_string(),
        "it is Blackmagic RAW, which the plugin Blackmagic RAW (blackmagic-raw) reads, and that \
         plugin is not installed"
    );
    let noted = bench.noted().unwrap();
    assert_eq!(
        (noted.reason, noted.plugin.as_str()),
        ("needs_plugin", "blackmagic-raw")
    );
    // The plugin is installed and found: the same project, never opened again, reads the file.
    bench
        .registry
        .set(vec![source("braw", &bench.shared)], Vec::new());
    assert_eq!(bench.read(0, None).unwrap().picture.frame, 0);
    assert_eq!(bench.noted(), None);
    // And it is taken away again: what was open is not read behind its back.
    bench.registry.set(Vec::new(), Vec::new());
    assert_eq!(bench.read(1, None).err().unwrap().reason(), "needs_plugin");
    assert_eq!(bench.shared.asked().len(), 1);
}

#[test]
fn a_plugin_that_ends_is_reported_by_what_it_failed_with_and_read_again_once_it_runs() {
    let bench = bench("raw-fails", "A001_C008.fraw", true);
    assert_eq!(bench.read(0, None).unwrap().picture.frame, 0);
    bench.shared.failing.store(true, Ordering::Release);
    // A frame that was developed is still there; one that was not is an error, not a picture.
    assert_eq!(bench.read(0, None).unwrap().picture.frame, 0);
    let error = bench.read(1, None).err().unwrap();
    assert_eq!(error.reason(), "plugin");
    assert_eq!(
        error.to_string(),
        "the plugin fake-raw failed: its process ended"
    );
    let noted = bench.noted().unwrap();
    assert_eq!(
        (noted.reason, noted.plugin.as_str()),
        ("plugin", "fake-raw")
    );
    assert_eq!(noted.message, error.to_string());
    bench.shared.failing.store(false, Ordering::Release);
    assert_eq!(bench.read(1, None).unwrap().picture.frame, 1);
    assert_eq!(bench.noted(), None);
}

#[test]
fn a_track_that_reads_ahead_never_gives_a_frame_of_another_tier_than_what_is_shown_now() {
    let bench = bench("raw-ahead", "A001_C009.fraw", true);
    let project = Arc::new(bench.project.clone());
    let track = project.timelines[0]
        .tracks
        .iter()
        .position(|track| track.kind == TrackKind::Video)
        .expect("the sample has a track of picture");
    // What the track shows at its first frame, as the reader plans it.
    let snapshot = resolve::Snapshot::of(Arc::clone(&project), 0).unwrap();
    let mut want = None;
    for layer in snapshot.video_of_track_at(track, 0) {
        if let Content::Media { media, tick } = layer.content {
            want = Some(Want {
                clip: layer.clip,
                media,
                tick,
                frame: 0,
            });
        }
    }
    let want = want.expect("the track shows media at its first frame");
    let reader = TrackReader::new(bench.sources.clone(), 64 * 1024 * 1024).unwrap();
    let asked = |shown: Option<(u32, u32)>| Request {
        project: Arc::clone(&project),
        timeline: 0,
        index: None,
        track,
        frame: 0,
        speed: 1,
        proxies: false,
        scrubbing: false,
        generation: 1,
        shown,
        cached: None,
        spanned: None,
    };
    // Shown at half the size of the clip, it is read ahead at the half tier.
    reader.request(asked(Some((32, 18))));
    let half = reader
        .wait(1, &want, true, Duration::from_secs(5))
        .expect("read ahead")
        .unwrap();
    assert_eq!(half.raw.as_ref().map(|raw| raw.tier), Some(Tier::Half));
    assert_eq!(half.picture.width, 32);
    // Shown larger, with nothing of the project changed: the half frame that is kept is not
    // given, and the frame is developed whole.
    reader.request(asked(Some((64, 36))));
    let whole = reader
        .wait(1, &want, true, Duration::from_secs(5))
        .expect("read ahead")
        .unwrap();
    assert_eq!(whole.raw.as_ref().map(|raw| raw.tier), Some(Tier::Full));
    assert_eq!(whole.picture.width, 64);
    // And small again, the half frame is given again, from what the pool kept.
    reader.request(asked(Some((32, 18))));
    let again = reader
        .wait(1, &want, true, Duration::from_secs(5))
        .expect("read ahead")
        .unwrap();
    assert!(Arc::ptr_eq(&again.picture, &half.picture));
}

#[test]
fn a_clip_inside_another_timeline_is_read_ahead_by_its_own_id_with_its_own_raw_settings() {
    let bench = bench("raw-nested", "A001_C011.fraw", true);
    let mut project = bench.project.clone();
    let track = project.timelines[0]
        .tracks
        .iter()
        .position(|track| track.kind == TrackKind::Video)
        .expect("the sample has a track of picture");
    // The clip of the sample, moved to the same place on track `V9` of a timeline of its own,
    // `t9`; and in its place on the sample's timeline, `c91`, cut from that track from its
    // first frame over as many frames, so that each frame shows what it showed.
    let clips = std::mem::take(&mut project.timelines[0].tracks[track].clips);
    let end = clips.iter().map(|clip| clip.end()).max().unwrap_or(0);
    let mut other = Timeline::new("t9", "Angles", project.timelines[0].rate);
    other.width = project.timelines[0].width;
    other.height = project.timelines[0].height;
    let scale = columbina_model::footage::nested_scale(other.rate).unwrap();
    let begins = columbina_model::Time { ticks: 0, scale };
    other.tracks = shared(vec![
        Track::new("V9", TrackKind::Video).with_clips(columbina_model::shared::unshared(clips))
    ]);
    project.timelines.push(other.into());
    project.timelines[0].tracks[track].clips =
        vec![Clip::of_nested("c91", "t9", "V9", begins, 0, end).into()];
    // A stop more on the clip inside, set by its own id on its own timeline.
    let op: Op = serde_json::from_value(json!({
        "op": "set_clip_raw", "timeline": "t9", "clip": bench.clip, "raw": {"exposure": 1.0},
    }))
    .unwrap();
    apply(&mut project, op).unwrap();
    let project = Arc::new(project);
    // What the track of the sample shows at its first frame: a picture of `t9`, made of the
    // clip inside, by its own id.
    let snapshot = resolve::Snapshot::of(Arc::clone(&project), 0).unwrap();
    let layers = snapshot.video_of_track_at(track, 0);
    let Some(Content::Nested(nested)) = layers.first().map(|layer| layer.content.clone()) else {
        panic!("the track shows a picture of the other timeline: {layers:?}");
    };
    assert_eq!(layers[0].clip, "c91");
    let inside = nested.layers.first().expect("the clip inside is seen");
    assert_eq!(inside.clip, bench.clip);
    let Content::Media { media, tick } = inside.content.clone() else {
        panic!("{:?}", inside.content);
    };
    let want = Want {
        clip: inside.clip.clone(),
        media,
        tick,
        frame: 0,
    };
    // The reader of the track reads it ahead, developed with the settings of the clip inside.
    let reader = TrackReader::new(bench.sources.clone(), 64 * 1024 * 1024).unwrap();
    reader.request(Request {
        project: Arc::clone(&project),
        timeline: 0,
        index: None,
        track,
        frame: 0,
        speed: 1,
        proxies: false,
        scrubbing: false,
        generation: 1,
        shown: None,
        cached: None,
        spanned: None,
    });
    let read = reader
        .wait(1, &want, true, Duration::from_secs(5))
        .expect("read ahead")
        .unwrap();
    assert_eq!(read.picture.rgba(0, 0)[0], 2000);
    assert_eq!(read.provenance.clip, bench.clip);
    let settings: Vec<String> = bench
        .shared
        .asked()
        .into_iter()
        .map(|asked| asked.2)
        .collect();
    // Every frame read ahead is read with the inner clip's own settings.
    assert_ne!(settings, [] as [String; 0]);
    assert!(
        settings.iter().all(|asked| asked == r#"{"exposure":1.0}"#),
        "{settings:?}"
    );
}

#[test]
fn an_export_develops_camera_raw_whole_with_the_settings_of_its_clip_and_never_reads_its_proxy() {
    let mut bench = bench("raw-export", "A001_C009.fraw", true);
    bench.set_clip(&json!({"exposure": 1.0}));
    let id = bench.media().id.clone();
    let media = bench
        .project
        .media
        .iter_mut()
        .find(|media| media.id == id)
        .expect("the media is there");
    // A proxy of camera raw that playback may read: an export reads the media itself.
    media.proxy = Some(columbina_model::Proxy {
        path: "C:/nowhere/cache/proxies/raw-export-000000000000-r000000000000.mov".to_owned(),
        width: 32,
        height: 18,
        codec: "hevc".to_owned(),
        digest_of_source: media.identity.digest.clone(),
    });
    // As `crate::render` reads the picture of a layer of media: no proxies, at no size shown.
    let read = bench.read(0, None).unwrap();
    assert_eq!(read.source, Source::Original);
    assert_eq!(read.raw.as_ref().map(|raw| raw.tier), Some(Tier::Full));
    assert_eq!(read.picture.width, 64);
    let asked = bench.shared.asked();
    assert_eq!(
        asked.last().map(|asked| (asked.1, asked.2.clone())),
        Some((Tier::Full, r#"{"exposure":1.0}"#.to_owned()))
    );
}
