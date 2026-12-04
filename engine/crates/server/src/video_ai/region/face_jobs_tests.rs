//! Real queued face requests, decoded media and persisted meshes, with only the models faked.

use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use columbina_model::grade::{Grade, Link, NodeKind, Port, OUTPUT, SOURCE};
use columbina_model::retime::RetimeProcess;
use columbina_model::{Speed, Time, TrackKind};

use super::*;
use crate::test_media::{self, Sample};
use crate::video_ai::draw::Wanted;
use crate::video_ai::jobs::VideoJobs;

/// A fixed visible face whose axes are nondegenerate, in the decoded picture's pixels.
fn mesh_of(picture: &Plane<[f32; 3]>) -> Mesh {
    let mut points = vec![[0.5, 0.5, 0.0]; POINTS];
    points[landmark::RIGHT_EYE[0]] = [0.47, 0.45, 0.0];
    points[landmark::LEFT_EYE[0]] = [0.53, 0.45, 0.0];
    points[landmark::FOREHEAD] = [0.5, 0.3, 0.0];
    points[landmark::CHIN] = [0.5, 0.75, 0.0];
    points[landmark::RIGHT_SIDE] = [0.44, 0.5, 0.0];
    points[landmark::LEFT_SIDE] = [0.56, 0.5, 0.0];
    for point in &mut points {
        point[0] *= picture.width as f32;
        point[1] *= picture.height as f32;
    }
    Mesh {
        points,
        presence: 0.9,
    }
}

struct Fixed;

impl Finder for Fixed {
    fn faces(&mut self, picture: &Plane<[f32; 3]>, _: i64) -> Result<Vec<FaceBox>, InferError> {
        Ok(vec![box_of(&mesh_of(picture))])
    }

    fn mesh(
        &mut self,
        picture: &Plane<[f32; 3]>,
        _: i64,
        _: &FaceBox,
    ) -> Result<Option<Mesh>, InferError> {
        Ok(Some(mesh_of(picture)))
    }
}

/// A short clip between two dissolves: its body spans 4..8, its visible handles 2..10.
fn project_of(path: &std::path::Path, speed: Speed, reverse: bool, rate: Rate) -> Project {
    let mut project = Project::sample();
    project.media[0].path = path.to_string_lossy().into_owned();
    project.media[0].facts = columbina_media::probe(path).unwrap();
    let video = project.media[0].facts.video.as_ref().unwrap();
    let first = if video.still { 0 } else { 20 };
    // The source of a clip of media is counted in the media's scale, which the media's frames
    // are read in (`span::media_frame`).
    let scale = project.media[0].facts.duration.scale;
    let source = Time {
        ticks: video.rate.ticks_of(first, scale),
        scale,
    };
    let mut node = Node::corrector("n1");
    let NodeKind::Corrector(corrector) = &mut node.kind else {
        unreachable!()
    };
    corrector.effect = Some(NodeEffect::FaceRefinement(Box::new(FaceRefinement {
        face: Some(FacePick {
            frame: first,
            point: [0.5, 0.5],
        }),
        ..FaceRefinement::default()
    })));
    let timeline = &mut project.timelines[0];
    timeline.rate = rate;
    timeline
        .tracks
        .retain(|track| track.kind == TrackKind::Video);
    let track = &mut timeline.tracks[0];
    let clip = &mut track.clips[0];
    clip.start = 4;
    clip.length = 4;
    *clip.source_in_mut().unwrap() = source;
    clip.speed = speed;
    clip.reverse = reverse;
    clip.retime_process = RetimeProcess::FrameBlend;
    clip.grade = Grade {
        nodes: vec![node],
        links: [(SOURCE, "n1"), ("n1", OUTPUT)]
            .map(|(from, to)| Link {
                from: from.into(),
                to: to.into(),
                kind: Port::Rgb,
                input: 0,
            })
            .to_vec(),
    };
    let mut before = Clip::clone(clip);
    before.id = "before".into();
    before.start = 0;
    before.grade = Grade::default();
    let mut after = before.clone();
    after.id = "after".into();
    after.start = 8;
    track.clips.push(before.into());
    track.clips.push(after.into());
    track.transitions = [("before", "c1"), ("c1", "after")]
        .map(|(left, right)| {
            serde_json::from_value(json!({
                "id": format!("{left}-{right}"), "kind": "dissolve", "left": left,
                "right": right, "length": 4, "align": "center",
            }))
            .unwrap()
        })
        .to_vec();
    project
}

struct Queued {
    jobs: Arc<VideoJobs>,
    parts: Arc<VideoParts>,
    hooks: Hooks,
    ended: Receiver<Value>,
    _runtime: tokio::runtime::Runtime,
    _dir: tempfile::TempDir,
}

impl Queued {
    fn new(project: Project) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let jobs = Arc::new(VideoJobs::with_runner(
            Arc::new(|context, params| run_with(context, params, &mut Fixed, |_| true)),
            Arc::new(lane),
            Arc::new(|_| {}),
        ));
        let mut parts = VideoParts::for_tests(
            dir.path(),
            Arc::clone(&jobs),
            &runtime,
            &Arc::new(AtomicBool::new(false)),
        );
        Arc::get_mut(&mut parts).unwrap().stores =
            Arc::new(crate::video_ai::store::Stores::open(dir.path()));
        *parts.state.blocking_lock() = crate::session::State::with_project_for_tests(project);
        let hooks = Hooks::default();
        hooks.attach(&parts);
        let (send, ended) = mpsc::channel();
        VideoJobs::attach_with(
            &jobs,
            &parts,
            Box::new(move |_, note| {
                if note.method == "video.job.finished" {
                    send.send(note.params.clone()).unwrap();
                }
            }),
            Arc::new(|_| Vec::new()),
        );
        Self {
            jobs,
            parts,
            hooks,
            ended,
            _runtime: runtime,
            _dir: dir,
        }
    }

    fn track(&self, direction: &str, frame: i64) -> Value {
        let id = self
            .jobs
            .ask(
                Kind::Desktop,
                json!({
                    "kind": "face_track", "target": {
                        "grade": {"level": "clip", "timeline": "t1", "clip": "c1"}, "node": "n1",
                    }, "direction": direction, "frame": frame,
                }),
            )
            .unwrap();
        // Guessed until verification: decoding and tracking at most twelve synthetic frames.
        let ended = self.ended.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(ended["job"], id);
        assert_eq!(ended["outcome"], "done", "{ended}");
        ended
    }
}

impl Drop for Queued {
    fn drop(&mut self) {
        self.jobs.stop();
    }
}

#[test]
fn a_queued_face_track_covers_both_transition_handles_and_blend_frames() {
    let Some(media) = test_media::media(Sample::Fhd) else {
        return;
    };
    let rate = columbina_media::probe(&media.path)
        .unwrap()
        .video
        .unwrap()
        .rate;
    for (speed, reverse, timeline_rate) in [
        (Speed::ONE, false, rate),
        (Speed::ONE, true, rate),
        (Speed { num: 1, den: 2 }, false, rate),
        (Speed::ONE, false, Rate { num: 30, den: 1 }),
    ] {
        check_tracked_project(project_of(&media.path, speed, reverse, timeline_rate));
    }
}

#[test]
fn a_queued_face_track_of_a_still_has_one_frame_even_across_transitions() {
    let Some(media) = test_media::media(Sample::RampPng) else {
        return;
    };
    check_tracked_project(project_of(
        &media.path,
        Speed::ONE,
        false,
        Rate { num: 25, den: 1 },
    ));
}

fn check_tracked_project(project: Project) {
    let queue = Queued::new(project);
    let project = queue.parts.state.blocking_lock().snapshot();
    let target = json!({"grade": {"level": "clip", "timeline": "t1", "clip": "c1"}, "node": "n1"});
    let effect = effect_of(&project, &target).unwrap();
    let pick = effect.face.face.as_ref().unwrap();
    let required = super::super::shown_frames(&project, effect.timeline, effect.clip, effect.media);
    let id = series_id(&queue.parts.ai, effect.media, pick, effect.face.generation);
    let series = Series::open(&queue.parts.stores, &id, CHUNK, ENCODING).unwrap();
    let first = required.runs().first().unwrap()[0];
    let last = required.runs().last().unwrap()[1];
    if effect.media.facts.video.as_ref().unwrap().still {
        assert_eq!(required.runs(), [[0, 0]]);
    } else {
        let body =
            columbina_model::keyframes::KeyClock::of(effect.clip, &project, effect.timeline.rate)
                .shown()
                .unwrap();
        assert!(
            first < body.0 && last > body.1,
            "both transition handles extend the clip body"
        );
        queue.track("one_forward", pick.frame);
        assert!(
            series.get(first).unwrap().is_none(),
            "a single step must not become a full track"
        );
    }
    queue.track("both", pick.frame);
    for frame in first..=last {
        assert!(
            series.get(frame).unwrap().is_some(),
            "source frame {frame} is persisted"
        );
        let found = |wanted, kind| {
            plane(
                &queue.hooks,
                &PlaneAsk {
                    project: &project,
                    timeline: "t1",
                    clip: effect.clip,
                    node: "n1",
                    fusion: false,
                    media: effect.media,
                    frame,
                    stabilize: None,
                    kind,
                    wanted,
                },
                effect.face,
            )
        };
        for kind in [PlaneKind::FaceRegions, PlaneKind::FaceDetail] {
            let Found::Ready(preview) = found(Wanted::Preview, kind) else {
                panic!("preview frame {frame}")
            };
            let Found::Ready(export) = found(Wanted::Export, kind) else {
                panic!("export frame {frame}")
            };
            assert!(preview.is_whole());
            assert_eq!(preview.bytes, export.bytes);
        }
    }
}
