//! The photo monitor's side of the tools of the Photo page (photo spec §7.4–§7.6, §7.9b), held to
//! what it is to do: it says that pixels are missing only where some are; a rectangle of the
//! picture that a stroke changed is mapped to the grid it is drawn on and grown, and the parts so
//! found are drawn together where that costs no more; the changes of a stroke add up until they
//! are drawn; a pending look goes only as a project of the revision of its commit is drawn, at
//! once where the commit was refused, and the look of a stroke begun while another is applied
//! stays as that one lands; a stroke is handed on with the revision of its first press; a binding
//! ends, saying why, as its pointer is lost and as another photo is shown, and the view is given
//! back the page's own marks then; and a partial redraw never hands the view a picture that it
//! holds, and keeps the picture held where nothing changed.
//!
//! Those that draw need a graphics card (or the system's software adapter): without one they are
//! skipped, as the compositor's are (`columbina_compose::gpu_for_tests`). None has been run yet.
//!
//! The bounds of these tests that are guesses until they are run:
//!
//! | test | bound | why |
//! | --- | --- | --- |
//! | `a_partial_redraw_never_hands_the_view_a_picture_it_holds_and_keeps_that_picture_where_nothing_changed` | the pixels of `x ≥ 96` are those held, to the bit | the parts reach 40 picture pixels about a change at `x` 8 to 16 (16 + 4 pixels of level 1), worked out by hand; 96 leaves room |
//! | the same | within `2e-3` of the photo drawn whole with the look of the stroke, inside the change | as a photo drawn in tiles is held to the photo drawn whole |
//! | the same | three targets in the pool after the fourth partial redraw | the sample project shows no Color Viewer LUT, so that the picture drawn whole is the drawer's own and not one of the pool |

use std::path::Path;

use columbina_model::grade::{Kind, Link, Node, NodeKind, Param};
use columbina_model::photo::{Frame, Photo};
use columbina_model::Media;
use columbina_view::Button;

use super::*;
use crate::photo::draw::Output;
use crate::photo::tools::{Paint, ToolEvent, ToolMarks};

/// How far a pixel drawn in part may be from the same pixel drawn whole (a guess, see the table).
const PART_FROM_WHOLE: f32 = 2e-3;

/// A project with a still of `width` × `height` at `path` (its media `m9`), each pixel what
/// `pixel` gives, and a photo `p1` of it.
pub(super) fn photo_project(
    path: &Path,
    (width, height): (u32, u32),
    pixel: impl Fn(u32, u32) -> [u8; 3],
) -> Project {
    image::RgbImage::from_fn(width, height, |x, y| image::Rgb(pixel(x, y)))
        .save(path)
        .unwrap();
    let mut project = Project::sample();
    let mut media: Media = Media::clone(&project.media[0]);
    media.id = "m9".into();
    media.path = path.to_string_lossy().into_owned();
    media.name = "still.png".into();
    let video = media.facts.video.as_mut().unwrap();
    video.still = true;
    video.width = width;
    video.height = height;
    video.rotation = 0;
    video.mirror = false;
    video.color = None;
    project.media.push(media.into());
    project.photos.push(Photo::new("p1", "m9").into());
    project
}

/// A grade of one corrector that takes the colour away.
fn desaturated() -> Grade {
    let mut node = Node::new("n1", Kind::Corrector);
    let NodeKind::Corrector(settings) = &mut node.kind else {
        unreachable!("a corrector")
    };
    settings.primaries.saturation = Param::Fixed(0.0);
    Grade {
        nodes: vec![node],
        links: vec![Link::rgb("source", "n1"), Link::rgb("n1", "output")],
    }
}

/// The worker of a photo monitor that no view is attached to, its LUTs looked for in `dir`, that
/// gives the view `page` back as the page's own marks; and what sends it orders.
pub(super) fn worker(dir: &Path, page: Option<Arc<Marks>>) -> (Worker, mpsc::Sender<Order>) {
    let (orders, inbox) = mpsc::channel();
    let graphics = Graphics::new();
    let parts = Parts {
        graphics: Arc::clone(&graphics),
        library: Library::default(),
        places: LutPlaces::with_library(dir, vec![]),
        view: Arc::default(),
        frames: crate::presentation::Registry::default(),
        held: Arc::new(AtomicBool::new(false)),
        scopes: Scopes::new(false, graphics),
        release: Arc::new(|| {}),
        page_marks: Arc::new(move || page.clone()),
    };
    (Worker::new(parts, inbox, Arc::default()), orders)
}

/// What a tool and its sink were given and told, in order.
#[derive(Default)]
struct Heard {
    /// What the tool was given: `pointer down`, `action Cancel` and the like.
    given: Mutex<Vec<String>>,
    /// The states told, with their binding.
    states: Mutex<Vec<(u64, Value)>>,
    /// The strokes handed on to be applied: their binding, and the revision of their press.
    commits: Mutex<Vec<(u64, u64)>>,
}

impl Heard {
    fn given(&self) -> Vec<String> {
        lock(&self.given).clone()
    }

    fn states(&self) -> Vec<(u64, Value)> {
        lock(&self.states).clone()
    }

    fn commits(&self) -> Vec<(u64, u64)> {
        lock(&self.commits).clone()
    }
}

/// A tool that changes nothing of itself, and says what it is given: a release ends its stroke,
/// handed on to be applied (as nothing).
struct Plain {
    heard: Arc<Heard>,
}

impl Tool for Plain {
    fn pointer(
        &mut self,
        _: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        lock(&self.heard.given).push(format!("pointer {}", event.kind.name()));
        if event.kind != PointerKind::Up {
            return Ok(Changed::Nothing);
        }
        Ok(Changed::Commit(nothing_applied()))
    }

    fn options(&mut self, _: &mut ToolContext<'_>, _: &Value) -> Result<Changed, ToolRefusal> {
        Ok(Changed::Nothing)
    }

    fn action(&mut self, _: &mut ToolContext<'_>, action: Action) -> Result<Changed, ToolRefusal> {
        lock(&self.heard.given).push(format!("action {action:?}"));
        Ok(Changed::Nothing)
    }

    fn marks(&self, _: &ToolContext<'_>) -> ToolMarks {
        ToolMarks::default()
    }

    fn cursor(&self) -> Cursor {
        Cursor::None
    }
}

/// What a binding tells the binder through, here kept in what it heard.
struct Sink {
    heard: Arc<Heard>,
}

impl ToolSink for Sink {
    fn state(&self, binding: u64, value: Value) {
        lock(&self.heard.states).push((binding, value));
    }

    fn commit(&self, binding: u64, _: Commit, revision: u64) {
        lock(&self.heard.commits).push((binding, revision));
    }

    fn job(&self, binding: u64, kind: String, _: Value, _: Option<String>) {
        lock(&self.heard.states).push((binding, json!({ "job": kind })));
    }
}

/// The tool [`Plain`] bound on photo `p1` as `binding`, telling `heard`, as the session leaves a
/// binding.
fn bind_plain(worker: &mut Worker, binding: u64, heard: &Arc<Heard>) {
    worker.bound = Some(Bound {
        binding,
        photo: "p1".into(),
        spec: ToolSpec {
            kind: "brush".into(),
            layer: None,
            paint: Paint::Pixels,
            name: None,
            options: json!({}),
        },
        tool: Box::new(Plain {
            heard: Arc::clone(heard),
        }),
        sink: Arc::new(Sink {
            heard: Arc::clone(heard),
        }),
        store: Arc::new(Store::in_memory()),
        phase: Phase::Idle,
        down: None,
        handed: 0,
        landed: 0,
        cursor: None,
        continuation: None,
        ended_at_budget: false,
    });
}

/// A stroke done: what a tool hands on to be applied, here as nothing.
fn nothing_applied() -> Commit {
    Commit {
        finish: Box::new(|_: &EngineParts| Ok::<_, ToolRefusal>(Vec::<Value>::new())),
        check: Box::new(|_: &Project| true),
        staged: Vec::new(),
    }
}

/// The left button pressed, the pointer moved with it held, or released, at `x` of the grid.
pub(super) fn pointer(kind: PointerKind, x: f64) -> Pointer {
    Pointer {
        kind,
        button: (kind != PointerKind::Move).then_some(Button::Left),
        buttons: u8::from(kind != PointerKind::Up),
        delta: 0,
        clicks: u8::from(kind == PointerKind::Down),
        middle_moved: false,
        picture: Some((x, 4.5)),
        presentation: None,
        inside: true,
        window: (0, 0),
        shift: false,
        ctrl: false,
        alt: false,
        pen: None,
    }
}

/// The bits of each float, to compare pictures to the bit.
fn bits(floats: &[f32]) -> Vec<u32> {
    floats.iter().copied().map(f32::to_bits).collect()
}

#[test]
fn a_face_clicked_through_the_monitor_is_told_to_the_page_and_cleared_without_an_edit() {
    use crate::photo::stack::beauty::samples;
    use columbina_model::beauty::{Beauty, Style};
    use columbina_model::layers::{Hash, LayerContent};

    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut project = photo_project(&dir.path().join("still.png"), (64, 48), |_, _| [128; 3]);
    let store = Arc::new(Store::in_memory());
    let mut analysis = samples::analysis((64, 48), vec![samples::face("f1", [32.0, 24.0], 20.0)]);
    analysis.key = crate::photo::store::analysis_key(&project, "p1").unwrap();
    let beauty = Beauty {
        analysis: Some(Hash(
            store
                .put_analysis(&serde_json::to_vec(&analysis).unwrap())
                .unwrap()
                .hex(),
        )),
        ..Beauty::styled(Style::Natural, 0.0)
    };
    let mut layer = columbina_model::layers::Layer::grade();
    layer.id = "y1".into();
    layer.content = LayerContent::Beauty(Box::new(beauty));
    project.photos[0].current_mut().unwrap().layers =
        vec![layer, columbina_model::layers::Layer::grade()];
    let project = Arc::new(project);
    let (mut worker, _orders) = worker(dir.path(), None);
    worker.photo = Some("p1".into());
    worker.project = Some(Arc::clone(&project));
    let heard = Arc::new(Heard::default());
    let mut turn = Turn::default();
    worker
        .bind(
            7,
            "p1",
            ToolSpec {
                kind: "faces".into(),
                layer: None,
                paint: Paint::Pixels,
                name: None,
                options: json!({}),
            },
            Arc::new(Sink {
                heard: Arc::clone(&heard),
            }),
            Arc::clone(&store),
            &mut turn,
        )
        .unwrap();
    let clicked = Pointer {
        picture: Some((32.0, 24.0)),
        ..pointer(PointerKind::Down, 32.0)
    };
    worker.pointer(1, clicked, &mut turn);
    assert_eq!(
        heard.states().last(),
        Some(&(7, json!({"phase": "idle", "face": "f1"})))
    );
    worker.pointer(
        1,
        Pointer {
            picture: Some((2.0, 2.0)),
            ..clicked
        },
        &mut turn,
    );
    assert_eq!(
        heard.states().last(),
        Some(&(7, json!({"phase": "idle", "face": null})))
    );
    worker.pointer(1, clicked, &mut turn);
    worker
        .ask(7, &mut turn, |tool, context| {
            tool.action(context, Action::Reset)
        })
        .unwrap();
    assert_eq!(
        heard.states().last(),
        Some(&(7, json!({"phase": "idle", "face": null})))
    );
    assert_eq!(heard.commits(), Vec::<(u64, u64)>::new());
    assert!(Arc::ptr_eq(worker.project.as_ref().unwrap(), &project));
    assert!(worker.pended.is_none());
    assert!(!store.staging());
}

#[test]
fn what_is_told_of_a_photo_says_that_pixels_are_missing_only_where_some_are() {
    let told = Told {
        photo: Some("p1".into()),
        version: Some(0),
        ..Told::default()
    };
    assert_eq!(
        told.written(),
        json!({"monitor": "timeline", "photo": "p1", "version": 0})
    );
    let missing = Told {
        missing_pixels: true,
        ..told
    };
    assert_eq!(
        missing.written(),
        json!({"monitor": "timeline", "photo": "p1", "version": 0, "missing_pixels": true})
    );
}

#[test]
fn a_rectangle_of_the_picture_covers_the_area_of_the_grid_it_is_drawn_on_grown_and_a_pixel_more() {
    let framed = Framed {
        framing: Framing::new((100, 50), geometry::Dihedral::IDENTITY, &Frame::default()),
        legs: None,
        finest: 0,
        coarsest: 6,
    };
    // Picture pixels 10 to 15 grown by 2 are 8 to 17; half as large, 4 to 8.5; a pixel more
    // about them, 3 to 10.
    assert_eq!(
        area_of([10.0, 10.0, 5.0, 5.0], 2.0, &framed, 0.5, (50, 25)),
        Some(Area {
            x: 3,
            y: 3,
            width: 7,
            height: 7
        })
    );
    // Held to the grid.
    assert_eq!(
        area_of([90.0, 40.0, 30.0, 30.0], 0.0, &framed, 1.0, (100, 50)),
        Some(Area {
            x: 89,
            y: 39,
            width: 11,
            height: 11
        })
    );
    // Nothing of it on the grid, or no rectangle: none.
    for rect in [
        [200.0, 0.0, 5.0, 5.0],
        [-20.0, 0.0, 5.0, 5.0],
        [f64::NAN, 0.0, 5.0, 5.0],
        [0.0, 0.0, -1.0, 5.0],
    ] {
        assert_eq!(
            area_of(rect, 0.0, &framed, 1.0, (100, 50)),
            None,
            "{rect:?}"
        );
    }
}

#[test]
fn areas_that_overlap_are_drawn_as_one_those_far_apart_each_alone_and_many_as_one() {
    let area = |x, y, width, height| Area {
        x,
        y,
        width,
        height,
    };
    // Two that overlap: the area that holds both has fewer pixels than the two together.
    assert_eq!(
        merged(vec![area(0, 0, 10, 10), area(5, 0, 10, 10)]),
        vec![area(0, 0, 15, 10)]
    );
    // Two far apart: each alone.
    assert_eq!(
        merged(vec![area(0, 0, 10, 10), area(100, 100, 10, 10)]),
        vec![area(0, 0, 10, 10), area(100, 100, 10, 10)]
    );
    // More of them than are drawn apart: one that holds them all.
    let many: Vec<Area> = (0..10).map(|at| area(at * 100, 0, 10, 10)).collect();
    assert_eq!(merged(many), vec![area(0, 0, 910, 10)]);
    // What two cover both.
    assert_eq!(
        overlap(area(0, 0, 10, 10), area(5, 5, 10, 10)),
        Some(area(5, 5, 5, 5))
    );
    assert_eq!(overlap(area(0, 0, 10, 10), area(10, 0, 10, 10)), None);
}

#[test]
fn the_changes_of_a_stroke_add_up_until_they_are_drawn_and_each_look_shown_is_numbered_anew() {
    let dir = tempfile::tempdir().unwrap();
    let project = Arc::new(photo_project(
        &dir.path().join("still.png"),
        (64, 48),
        |_, _| [90, 90, 90],
    ));
    let (mut worker, _orders) = worker(dir.path(), None);
    worker.photo = Some("p1".into());
    worker.project = Some(Arc::clone(&project));
    let heard = Arc::new(Heard::default());
    bind_plain(&mut worker, 7, &heard);
    let look = project.photos[0].versions[0].clone();
    let mut turn = Turn::default();
    worker.changed(
        Changed::Pending {
            look: look.clone(),
            dirty: vec![[1.0, 2.0, 3.0, 4.0]],
            tint: None,
        },
        &mut turn,
    );
    let first = worker.pending_of("p1").unwrap();
    worker.changed(
        Changed::Pending {
            look,
            dirty: vec![[5.0, 6.0, 7.0, 8.0]],
            tint: None,
        },
        &mut turn,
    );
    let second = worker.pending_of("p1").unwrap();
    // Drawn in part, at the end of the turn.
    assert!(turn.parts);
    assert_eq!(turn.whole, None);
    assert!(second.serial > first.serial);
    let both = Some(vec![[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]]);
    assert_eq!(second.dirty, both);
    assert_eq!(worker.pended.as_ref().unwrap().dirty, both);
    assert_eq!((second.photo.as_str(), second.version), ("p1", 0));
    // The stroke is under way from its first look, and the binder is told so once.
    assert_eq!(heard.states(), vec![(7, json!({"phase": "stroke"}))]);
    assert_eq!(worker.bound.as_ref().unwrap().phase, Phase::Stroke);
}

#[test]
fn a_pending_look_goes_only_as_a_project_of_the_revision_of_its_commit_is_drawn_and_at_once_where_it_was_refused(
) {
    let dir = tempfile::tempdir().unwrap();
    let project = Arc::new(photo_project(
        &dir.path().join("still.png"),
        (64, 48),
        |_, _| [90, 90, 90],
    ));
    let (mut worker, _orders) = worker(dir.path(), None);
    worker.photo = Some("p1".into());
    let mut turn = Turn::default();
    assert!(worker.take(Order::Project(Arc::clone(&project), 3), &mut turn));
    let heard = Arc::new(Heard::default());
    bind_plain(&mut worker, 7, &heard);
    let look = project.photos[0].versions[0].clone();
    let pend = |worker: &mut Worker, turn: &mut Turn| {
        worker.changed(
            Changed::Pending {
                look: look.clone(),
                dirty: vec![[0.0, 0.0, 4.0, 4.0]],
                tint: None,
            },
            turn,
        );
    };
    pend(&mut worker, &mut turn);
    // The stroke handed on: its look stays, as the stroke is applied.
    worker.changed(Changed::Commit(nothing_applied()), &mut turn);
    assert_eq!(heard.commits(), vec![(7, 3)]);
    assert_eq!(worker.bound.as_ref().unwrap().phase, Phase::Committing);
    // Applied at revision 5 (the session tells the binder so, not the monitor).
    worker.committed(7, Some(5), &mut turn);
    assert_eq!(heard.states(), vec![(7, json!({"phase": "stroke"}))]);
    assert_eq!(worker.bound.as_ref().unwrap().phase, Phase::Idle);
    // A project of revision 4 is drawn with the look of the stroke still.
    assert!(worker.take(Order::Project(Arc::clone(&project), 4), &mut turn));
    worker.settle_pending();
    assert!(worker.pending_of("p1").is_some());
    // Of revision 5: kept until it is drawn, and gone as it is.
    assert!(worker.take(Order::Project(Arc::clone(&project), 5), &mut turn));
    assert!(worker.pending_of("p1").is_some());
    worker.settle_pending();
    assert!(worker.pending_of("p1").is_none());
    // Refused: gone at once, and the version drawn as it is.
    let mut turn = Turn::default();
    pend(&mut worker, &mut turn);
    worker.changed(Changed::Commit(nothing_applied()), &mut turn);
    worker.committed(7, None, &mut turn);
    assert!(worker.pending_of("p1").is_none());
    assert!(turn.whole.is_some());
}

#[test]
fn the_look_of_a_stroke_begun_while_another_is_applied_stays_as_that_one_lands() {
    let dir = tempfile::tempdir().unwrap();
    let project = Arc::new(photo_project(
        &dir.path().join("still.png"),
        (64, 48),
        |_, _| [90, 90, 90],
    ));
    let (mut worker, _orders) = worker(dir.path(), None);
    worker.photo = Some("p1".into());
    let mut turn = Turn::default();
    assert!(worker.take(Order::Project(Arc::clone(&project), 3), &mut turn));
    let heard = Arc::new(Heard::default());
    bind_plain(&mut worker, 7, &heard);
    let look = project.photos[0].versions[0].clone();
    let pend = |worker: &mut Worker, turn: &mut Turn, x: f64| {
        worker.changed(
            Changed::Pending {
                look: look.clone(),
                dirty: vec![[x, 0.0, 4.0, 4.0]],
                tint: None,
            },
            turn,
        );
    };
    // The first stroke handed on, and the second begun before it is applied: the tool lays the
    // second on the first, and the look shown holds both.
    pend(&mut worker, &mut turn, 0.0);
    worker.changed(Changed::Commit(nothing_applied()), &mut turn);
    pend(&mut worker, &mut turn, 20.0);
    let second = worker.pending_of("p1").unwrap();
    // The first applied at revision 4: the look of the second stays, past its drawing.
    worker.committed(7, Some(4), &mut turn);
    assert!(worker.take(Order::Project(Arc::clone(&project), 4), &mut turn));
    worker.settle_pending();
    let shown = worker.pending_of("p1").unwrap();
    assert!(Arc::ptr_eq(&shown, &second));
    assert_eq!(worker.pended.as_ref().unwrap().until, None);
    // The second handed on and applied at revision 5: its look goes as that is drawn.
    worker.changed(Changed::Commit(nothing_applied()), &mut turn);
    assert_eq!(worker.pended.as_ref().unwrap().commit, Some(2));
    worker.committed(7, Some(5), &mut turn);
    assert_eq!(worker.pended.as_ref().unwrap().until, Some(5));
    assert!(worker.take(Order::Project(Arc::clone(&project), 5), &mut turn));
    worker.settle_pending();
    assert!(worker.pending_of("p1").is_none());
    let bound = worker.bound.as_ref().unwrap();
    assert_eq!(
        (bound.handed, bound.landed, bound.phase),
        (2, 2, Phase::Idle)
    );
    // Each handed on with the revision of when it began (the second after revision 4 came).
    assert_eq!(heard.commits(), vec![(7, 3), (7, 4)]);
    // The binder was told of each stroke under way.
    assert_eq!(
        heard.states(),
        vec![
            (7, json!({"phase": "stroke"})),
            (7, json!({"phase": "stroke"}))
        ]
    );
}

#[test]
fn an_unbind_from_the_pointer_lost_ends_the_binding_and_says_ended_with_the_reason_pointer() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _orders) = worker(dir.path(), None);
    let heard = Arc::new(Heard::default());
    bind_plain(&mut worker, 7, &heard);
    let mut turn = Turn::default();
    // The loss of another binding's pointer ends nothing.
    assert!(worker.take(
        Order::Tool(ToolOrder::Unbind {
            binding: Some(8),
            reason: "pointer",
        }),
        &mut turn
    ));
    assert!(worker.bound.is_some());
    assert_eq!(heard.states(), Vec::<(u64, Value)>::new());
    // Its own: ended, and the binder told why.
    assert!(worker.take(
        Order::Tool(ToolOrder::Unbind {
            binding: Some(7),
            reason: "pointer",
        }),
        &mut turn
    ));
    assert!(worker.bound.is_none());
    assert_eq!(
        heard.states(),
        vec![(7, json!({"phase": "ended", "reason": "pointer"}))]
    );
    // A pointer that comes after it is no one's.
    assert!(worker.take(
        Order::Pointer(1, pointer(PointerKind::Down, 1.0)),
        &mut turn
    ));
    assert_eq!(heard.given(), Vec::<String>::new());
    // An order of a binding that ended is refused as such.
    let (reply, mut answer) = oneshot::channel();
    assert!(worker.take(
        Order::Tool(ToolOrder::Set {
            binding: 7,
            options: json!({"size": 10}),
            reply,
        }),
        &mut turn
    ));
    assert_eq!(answer.try_recv().unwrap().unwrap_err().reason, "binding");
}

#[test]
fn a_tool_is_bound_only_on_the_photo_shown() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _orders) = worker(dir.path(), None);
    let heard = Arc::new(Heard::default());
    let refused = worker
        .bind(
            3,
            "p1",
            ToolSpec {
                kind: "brush".into(),
                layer: None,
                paint: Paint::Pixels,
                name: None,
                options: json!({}),
            },
            Arc::new(Sink {
                heard: Arc::clone(&heard),
            }),
            Arc::new(Store::in_memory()),
            &mut Turn::default(),
        )
        .unwrap_err();
    assert_eq!(refused.reason, "photo");
    assert!(worker.bound.is_none());
}

#[test]
fn the_page_s_own_marks_are_given_back_once_the_tool_is_unbound() {
    let dir = tempfile::tempdir().unwrap();
    let project = Arc::new(photo_project(
        &dir.path().join("still.png"),
        (64, 48),
        |_, _| [90, 90, 90],
    ));
    let page = Arc::new(Marks {
        picture: (64, 48),
        lines: vec![vec![[1.0, 1.0], [9.0, 9.0]]],
        ..Marks::default()
    });
    let (mut worker, _orders) = worker(dir.path(), Some(Arc::clone(&page)));
    worker.photo = Some("p1".into());
    worker.project = Some(project);
    let heard = Arc::new(Heard::default());
    bind_plain(&mut worker, 7, &heard);
    // While the tool is bound the monitor owns the marks (none made yet: no picture was handed to
    // the view).
    worker.mark();
    assert!(worker.owns_marks);
    assert_eq!(worker.marks, None);
    // Unbound, and no selection shown: the page's own again, and the ants stopped.
    let mut turn = Turn::default();
    assert!(worker.take(
        Order::Tool(ToolOrder::Unbind {
            binding: None,
            reason: "pointer",
        }),
        &mut turn
    ));
    worker.mark();
    assert!(!worker.owns_marks);
    assert_eq!(worker.marks, Some(page));
    assert_eq!(worker.ants_at, None);
}

#[test]
fn showing_another_photo_ends_the_binding_and_says_ended_with_the_reason_photo() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut project = photo_project(&dir.path().join("still.png"), (64, 48), |x, _| {
        [u8::try_from(x * 3).unwrap(), 60, 60]
    });
    project.photos.push(Photo::new("p2", "m9").into());
    let project = Arc::new(project);
    let (mut worker, _orders) = worker(dir.path(), None);
    let mut turn = Turn::default();
    worker
        .show(
            Some("p1".into()),
            Arc::clone(&project),
            Shows::default(),
            &mut turn,
        )
        .unwrap();
    let heard = Arc::new(Heard::default());
    bind_plain(&mut worker, 7, &heard);
    worker.bound.as_mut().unwrap().phase = Phase::Stroke;
    // The same photo shown again: the binding stays.
    worker
        .show(
            Some("p1".into()),
            Arc::clone(&project),
            Shows::default(),
            &mut turn,
        )
        .unwrap();
    assert!(worker.bound.is_some());
    // Another: ended, the stroke under way cancelled (the tool let go of what it staged).
    worker
        .show(
            Some("p2".into()),
            Arc::clone(&project),
            Shows::default(),
            &mut turn,
        )
        .unwrap();
    assert!(worker.bound.is_none());
    assert_eq!(heard.given(), ["action Cancel"]);
    assert_eq!(
        heard.states(),
        vec![(7, json!({"phase": "ended", "reason": "photo"}))]
    );
}

#[test]
fn a_pending_look_is_drawn_until_a_project_of_the_revision_of_its_commit_is_and_the_scopes_wait_for_the_sharp_picture(
) {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let project = Arc::new(photo_project(
        &dir.path().join("still.png"),
        (64, 48),
        |x, _| [200, u8::try_from(x * 3).unwrap(), 40],
    ));
    let (mut worker, _orders) = worker(dir.path(), None);
    let mut turn = Turn::default();
    assert!(worker.take(Order::Project(Arc::clone(&project), 3), &mut turn));
    worker
        .show(
            Some("p1".into()),
            Arc::clone(&project),
            Shows::default(),
            &mut turn,
        )
        .unwrap();
    let heard = Arc::new(Heard::default());
    bind_plain(&mut worker, 7, &heard);
    let measured = Arc::clone(&worker.current.as_ref().unwrap().1);
    let grey = Look {
        grade: desaturated(),
        ..project.photos[0].versions[0].clone()
    };
    worker.changed(
        Changed::Pending {
            look: grey,
            dirty: vec![[0.0, 0.0, 64.0, 48.0]],
            tint: None,
        },
        &mut turn,
    );
    // Drawn as a draft with the stroke: the scopes keep the picture they had.
    worker.draw(Quality::Draft).unwrap();
    assert!(Arc::ptr_eq(&worker.current.as_ref().unwrap().1, &measured));
    // Sharp: they are given it.
    worker.draw(Quality::Sharp).unwrap();
    assert!(!Arc::ptr_eq(&worker.current.as_ref().unwrap().1, &measured));
    // Handed on and applied at revision 5: drawn with the look of the stroke until a project of
    // revision 5 is.
    worker.changed(Changed::Commit(nothing_applied()), &mut turn);
    worker.committed(7, Some(5), &mut turn);
    assert!(worker.take(Order::Project(Arc::clone(&project), 4), &mut turn));
    worker.draw(Quality::Draft).unwrap();
    assert!(worker.pending_of("p1").is_some());
    assert!(worker.take(Order::Project(Arc::clone(&project), 5), &mut turn));
    assert!(worker.pending_of("p1").is_some());
    worker.draw(Quality::Draft).unwrap();
    assert!(worker.pending_of("p1").is_none());
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "the picture held, then three partial redraws in turn, each checked"
)]
fn a_partial_redraw_never_hands_the_view_a_picture_it_holds_and_keeps_that_picture_where_nothing_changed(
) {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (width, height) = (256_usize, 64_usize);
    let project = Arc::new(photo_project(
        &dir.path().join("still.png"),
        (256, 64),
        |x, _| [200, u8::try_from(x).unwrap(), 40],
    ));
    let (mut worker, _orders) = worker(dir.path(), None);
    let mut turn = Turn::default();
    worker
        .show(
            Some("p1".into()),
            Arc::clone(&project),
            Shows::default(),
            &mut turn,
        )
        .unwrap();
    let heard = Arc::new(Heard::default());
    bind_plain(&mut worker, 7, &heard);
    let look = project.photos[0].versions[0].clone();
    let grey = Look {
        grade: desaturated(),
        ..look.clone()
    };
    // The first look of a stroke, drawn whole as a draft: the picture that the view holds.
    worker.changed(
        Changed::Pending {
            look,
            dirty: Vec::new(),
            tint: None,
        },
        &mut turn,
    );
    worker.draw(Quality::Draft).unwrap();
    let held = Arc::clone(&worker.presented.as_ref().unwrap().target);
    let holds = Arc::clone(held.texture());
    let before = held.read_floats().unwrap();
    // The next takes the colour away within 8 to 16 of the picture, each way.
    worker.changed(
        Changed::Pending {
            look: grey,
            dirty: vec![[8.0, 8.0, 8.0, 8.0]],
            tint: None,
        },
        &mut turn,
    );
    assert!(worker.draw_parts().unwrap(), "drawn in part");
    let first = Arc::clone(&worker.presented.as_ref().unwrap().target);
    assert!(!Arc::ptr_eq(&first, &held));
    assert!(!Arc::ptr_eq(first.texture(), &holds));
    // What the view held was not written.
    assert_eq!(bits(&held.read_floats().unwrap()), bits(&before));
    let after = first.read_floats().unwrap();
    assert_eq!(after.len(), width * height * 4);
    let at = |x: usize, y: usize| (y * width + x) * 4;
    // Far from the change, the picture that was held, to the bit.
    for y in 0..height {
        for x in 96..width {
            assert_eq!(
                bits(&after[at(x, y)..at(x, y) + 4]),
                bits(&before[at(x, y)..at(x, y) + 4]),
                "at {x}, {y}"
            );
        }
    }
    // Within it, the photo as it is drawn whole with the look of the stroke.
    let mut drawer = Drawer::new(
        gpu,
        Library::default(),
        LutPlaces::with_library(dir.path(), vec![]),
    );
    let whole = drawer
        .draw(
            &project,
            &Request {
                photo: "p1".into(),
                scale: 1.0,
                area: None,
                quality: Quality::Draft,
                output: Output::Shown,
                showing: Showing::Graded,
                pending: worker.pending_of("p1"),
                tint: None,
            },
        )
        .unwrap()
        .target
        .read_floats()
        .unwrap();
    for y in 8..16 {
        for x in 8..16 {
            for channel in 0..3 {
                let (part, all) = (after[at(x, y) + channel], whole[at(x, y) + channel]);
                assert!(
                    (part - all).abs() <= PART_FROM_WHOLE,
                    "at {x}, {y}: {part} drawn in part, {all} whole"
                );
            }
            assert_ne!(
                bits(&after[at(x, y)..at(x, y) + 3]),
                bits(&before[at(x, y)..at(x, y) + 3]),
                "at {x}, {y}: the colour is taken away"
            );
        }
    }
    // The view holds the first now: the next partial redraw is into another.
    let holds_first = Arc::clone(first.texture());
    let more = |worker: &mut Worker, turn: &mut Turn| {
        worker.changed(
            Changed::Pending {
                look: Look {
                    grade: desaturated(),
                    ..project.photos[0].versions[0].clone()
                },
                dirty: vec![[200.0, 30.0, 4.0, 4.0]],
                tint: None,
            },
            turn,
        );
        assert!(worker.draw_parts().unwrap(), "drawn in part");
        Arc::clone(&worker.presented.as_ref().unwrap().target)
    };
    let second = more(&mut worker, &mut turn);
    assert!(!Arc::ptr_eq(&second, &first));
    // Handed the second, the view still holds the first a moment: the third is neither.
    let third = more(&mut worker, &mut turn);
    assert!(!Arc::ptr_eq(&third, &second) && !Arc::ptr_eq(&third, &first));
    // Once the view lets go of the first, it is taken again, and no other is made.
    let first_at = Arc::as_ptr(&first);
    drop(holds_first);
    drop(first);
    let fourth = more(&mut worker, &mut turn);
    assert!(std::ptr::eq(Arc::as_ptr(&fourth), first_at));
    assert_eq!(worker.viewed.len(), 3);
}

#[test]
fn a_stroke_is_handed_on_with_the_revision_of_its_first_press() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let project = Arc::new(photo_project(
        &dir.path().join("still.png"),
        (64, 48),
        |_, _| [90, 90, 90],
    ));
    let (mut worker, _orders) = worker(dir.path(), None);
    let mut turn = Turn::default();
    assert!(worker.take(Order::Project(Arc::clone(&project), 3), &mut turn));
    worker
        .show(
            Some("p1".into()),
            Arc::clone(&project),
            Shows::default(),
            &mut turn,
        )
        .unwrap();
    let heard = Arc::new(Heard::default());
    bind_plain(&mut worker, 7, &heard);
    assert!(worker.take(
        Order::Pointer(1, pointer(PointerKind::Down, 10.0)),
        &mut turn
    ));
    // The project changes under the stroke: its press was at revision 3.
    assert!(worker.take(Order::Project(Arc::clone(&project), 4), &mut turn));
    assert!(worker.take(Order::Pointer(1, pointer(PointerKind::Up, 12.0)), &mut turn));
    assert_eq!(heard.given(), ["pointer down", "pointer up"]);
    assert_eq!(heard.commits(), vec![(7, 3)]);
    // The session tells the binder that it is committing, and how it ends: not the monitor.
    assert_eq!(heard.states(), Vec::<(u64, Value)>::new());
    assert_eq!(worker.bound.as_ref().unwrap().phase, Phase::Committing);
    // A press again before it is applied: the next stroke is the tool's at once.
    assert!(worker.take(
        Order::Pointer(1, pointer(PointerKind::Down, 30.0)),
        &mut turn
    ));
    assert_eq!(
        heard.given(),
        ["pointer down", "pointer up", "pointer down"]
    );
}
