//! Pointer samples through the real tools, budget boundary, commit, and undo history.

use columbina_model::layers::{Affine, Hash, Layer, LayerContent};
use columbina_pixels::{read_rgba, Digest, Format, Rect, TileSet, TILE};

use super::monitor_tests::{photo_project, pointer, worker};
use super::*;
use crate::photo::jobs::Jobs;
use crate::photo::tools::Paint;

#[derive(Default)]
struct Capture {
    commits: Mutex<VecDeque<Commit>>,
    jobs: Mutex<Vec<Value>>,
}

impl ToolSink for Capture {
    fn state(&self, _: u64, _: Value) {}
    fn commit(&self, _: u64, commit: Commit, _: u64) {
        lock(&self.commits).push_back(commit);
    }
    fn job(&self, _: u64, kind: String, params: Value, _: Option<String>) {
        lock(&self.jobs).push(json!({"kind": kind, "params": params}));
    }
}

struct Harness {
    _dir: tempfile::TempDir,
    _runtime: tokio::runtime::Runtime,
    _orders: mpsc::Sender<Order>,
    worker: Worker,
    parts: EngineParts,
    sink: Arc<Capture>,
}

impl Harness {
    fn new(kind: &str) -> Option<Self> {
        columbina_compose::gpu_for_tests()?;
        let dir = tempfile::tempdir().unwrap();
        let mut project = photo_project(&dir.path().join("still.png"), (TILE * 2, 32), |_, _| {
            [128; 3]
        });
        let pixels = Arc::new(Store::in_memory());
        let set = TileSet::new(Format::Rgba16f, TILE * 2, 32, 1);
        let mut layer = Layer::grade();
        layer.id = "y1".into();
        layer.content = LayerContent::Pixel {
            pixels: Hash(pixels.put_set(&set).unwrap().hex()),
            transform: Affine::IDENTITY,
            retouch: true,
            generated: false,
        };
        project.photos[0].current_mut().unwrap().layers = vec![layer, Layer::grade()];
        let project = Arc::new(project);
        let (mut worker, orders) = worker(dir.path(), None);
        worker.photo = Some("p1".into());
        worker.project = Some(Arc::clone(&project));
        let sink = Arc::new(Capture::default());
        worker
            .bind(
                7,
                "p1",
                ToolSpec {
                    kind: kind.into(),
                    layer: Some("y1".into()),
                    paint: Paint::Pixels,
                    name: None,
                    options: json!({"size": 2, "hardness": 1, "colour": [1, 1, 1]}),
                },
                sink.clone(),
                Arc::clone(&pixels),
                &mut Turn::default(),
            )
            .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let parts = EngineParts {
            state: Arc::new(tokio::sync::Mutex::new(
                crate::session::State::with_project_for_tests(Project::clone(&project)),
            )),
            pixels,
            ai: Arc::new(columbina_infer::Runtime::new(
                columbina_infer::Paths::from_env(),
            )),
            prober: Arc::new(crate::photo::Prober::new(
                Graphics::new(),
                Library::default(),
                LutPlaces::with_library(dir.path(), vec![]),
            )),
            jobs: Arc::new(Jobs::new()),
            project: dir.path().to_path_buf(),
            runtime: runtime.handle().clone(),
        };
        Some(Self {
            _dir: dir,
            _runtime: runtime,
            _orders: orders,
            worker,
            parts,
            sink,
        })
    }

    fn pointer(&mut self, kind: PointerKind, x: f64) {
        self.worker
            .take(Order::Pointer(1, pointer(kind, x)), &mut Turn::default());
    }

    fn land(&mut self) {
        let commit = lock(&self.sink.commits).pop_front().expect("a commit");
        let revision = tools::commit::run(&self.parts, commit).unwrap();
        let project = self.parts.state.blocking_lock().snapshot();
        self.worker
            .take(Order::Project(project, revision), &mut Turn::default());
        self.worker.take(
            Order::Tool(ToolOrder::Committed {
                binding: 7,
                revision: Some(revision),
            }),
            &mut Turn::default(),
        );
    }

    fn alpha(&self, x: u32) -> f32 {
        let project = self.parts.state.blocking_lock().snapshot();
        let LayerContent::Pixel { pixels, .. } =
            &project.photos[0].current().unwrap().layers[0].content
        else {
            panic!("pixels")
        };
        let set = self
            .parts
            .pixels
            .set(&Digest::parse(&pixels.0).unwrap())
            .unwrap();
        read_rgba(
            &self.parts.pixels,
            &set,
            Rect {
                x0: i64::from(x),
                y0: 4,
                x1: i64::from(x + 1),
                y1: 5,
            },
            0,
        )
        .unwrap()
        .data[0][3]
    }
}

#[test]
fn a_brush_split_at_the_budget_resumes_and_both_sides_undo_as_separate_steps() {
    let Some(mut run) = Harness::new("brush") else {
        return;
    };
    run.pointer(PointerKind::Down, 8.5);
    assert_eq!(lock(&run.sink.commits).len(), 0);
    run.worker.most_staged = run.parts.pixels.staged_bytes() + 1;
    // Let the tool's existing 16 ms preview cadence stage the second tile.
    std::thread::sleep(Duration::from_millis(20));
    run.pointer(PointerKind::Move, f64::from(TILE) + 8.5);
    assert_eq!(lock(&run.sink.commits).len(), 1);
    let held = run.parts.pixels.staged_bytes();
    run.pointer(PointerKind::Move, f64::from(TILE) + 40.5);
    assert_eq!(
        run.parts.pixels.staged_bytes(),
        held,
        "no new staging before persistence"
    );
    run.worker.most_staged = columbina_pixels::MOST_STAGED;
    run.land();
    run.pointer(PointerKind::Up, f64::from(TILE) + 40.5);
    assert_eq!(lock(&run.sink.commits).len(), 1);
    run.land();
    assert!(!run.parts.pixels.staging());
    assert!(run.alpha(8) > 0.0 && run.alpha(TILE + 40) > 0.0);
    run.parts.state.blocking_lock().undo_for_tests();
    assert!(run.alpha(8) > 0.0);
    assert_eq!(run.alpha(TILE + 40), 0.0);
    run.parts.state.blocking_lock().undo_for_tests();
    assert_eq!(run.alpha(8), 0.0);
    assert_eq!(run.alpha(TILE + 40), 0.0);
}

#[test]
fn cancelling_after_a_budget_commit_keeps_that_step_and_drops_only_the_continuation() {
    for waiting in [false, true] {
        let Some(mut run) = Harness::new("brush") else {
            return;
        };
        run.worker.most_staged = 1;
        run.pointer(PointerKind::Down, 8.5);
        assert_eq!(lock(&run.sink.commits).len(), 1);
        run.pointer(PointerKind::Move, 40.5);
        run.worker.most_staged = columbina_pixels::MOST_STAGED;
        if !waiting {
            run.land();
        }
        let (reply, _) = oneshot::channel();
        run.worker.take(
            Order::Tool(ToolOrder::Action {
                binding: 7,
                action: Action::Cancel,
                reply,
            }),
            &mut Turn::default(),
        );
        if waiting {
            run.land();
        }
        run.pointer(PointerKind::Up, 40.5);
        assert_eq!(lock(&run.sink.commits).len(), 0);
        assert!(run.alpha(8) > 0.0);
        assert_eq!(run.alpha(40), 0.0);
        assert!(!run.parts.pixels.staging());
        run.parts.state.blocking_lock().undo_for_tests();
        assert_eq!(run.alpha(8), 0.0);
    }
}

#[test]
fn remove_ends_once_at_the_budget_and_ignores_the_rest_of_that_drag() {
    let Some(mut run) = Harness::new("remove") else {
        return;
    };
    run.worker.most_staged = 1;
    run.pointer(PointerKind::Down, 8.5);
    run.pointer(PointerKind::Move, 24.5);
    assert_eq!(lock(&run.sink.jobs).len(), 1);
    assert_eq!(lock(&run.sink.jobs)[0]["kind"], "remove");
    assert!(lock(&run.sink.jobs)[0]["params"]["mask"].is_string());
    run.pointer(PointerKind::Move, 40.5);
    run.pointer(PointerKind::Up, 40.5);
    assert_eq!(lock(&run.sink.jobs).len(), 1);
    assert_eq!(lock(&run.sink.commits).len(), 0);
    assert!(!run.parts.pixels.staging());
}
