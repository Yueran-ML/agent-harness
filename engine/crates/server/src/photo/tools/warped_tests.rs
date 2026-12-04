//! Real view pointers through binding, mapping, and the operation/job that a tool produces.

use std::sync::Arc;

use columbina_model::beauty::{Reshape, Style};
use columbina_model::layers::{Affine, Hash, LayerContent, Mask};
use columbina_model::{Frame, Project};
use columbina_pixels::{Digest, Format, Plane, Rect, Store, TileSet};
use columbina_view::{Button, Pointer, PointerKind};
use serde_json::{json, Value};

use super::marquee::tests::Fixture;
use super::{input, Changed, Paint, Tool, ToolSpec};
use crate::photo::jobs::{EngineParts, Jobs};
use crate::photo::stack::{beauty::samples, reshape, StackParts};

const SIZE: (u32, u32) = (512, 512);

fn pointer(kind: PointerKind, at: [f64; 2], alt: bool) -> Pointer {
    Pointer {
        kind,
        picture: Some((at[0], at[1])),
        button: Some(Button::Left),
        alt,
        ..super::tests::pointer(kind, (at[0], at[1]))
    }
}

fn send(fixture: &mut Fixture, tool: &mut dyn Tool, pointer: &Pointer) -> Changed {
    send_to(fixture, tool, pointer, Some("y1"))
}

fn send_to(
    fixture: &mut Fixture,
    tool: &mut dyn Tool,
    pointer: &Pointer,
    target: Option<&str>,
) -> Changed {
    let mut context = fixture.context();
    let event = input::event_of(pointer, &mut context, target);
    tool.pointer(&mut context, &event).unwrap()
}

fn remove_mask(fixture: &mut Fixture, chosen: Option<&str>, from: [f64; 2]) -> Hash {
    let spec = ToolSpec {
        kind: "remove".into(),
        layer: chosen.map(str::to_owned),
        paint: Paint::Pixels,
        name: None,
        options: json!({"size": 2}),
    };
    let mut tool = super::make(&spec, &mut fixture.context()).unwrap();
    let to = [from[0], from[1] + 8.0];
    for (kind, at) in [(PointerKind::Down, from), (PointerKind::Move, to)] {
        send_to(fixture, tool.as_mut(), &pointer(kind, at, false), chosen);
    }
    let Changed::Job { params, .. } = send_to(
        fixture,
        tool.as_mut(),
        &pointer(PointerKind::Up, to, false),
        chosen,
    ) else {
        panic!("the remove job");
    };
    Hash(params["mask"].as_str().unwrap().into())
}

#[test]
fn the_first_remove_stroke_and_a_chosen_retouch_both_follow_liquify_to_the_job_mask() {
    for (existing, chosen) in [(false, None), (true, None), (true, Some("y1"))] {
        let Some(mut fixture) = Fixture::new(SIZE, &Frame::default(), |_, _| [128; 3]) else {
            return;
        };
        scene(&mut fixture, true);
        Arc::make_mut(&mut fixture.project).photos[0]
            .current_mut()
            .unwrap()
            .layers
            .retain(|layer| {
                !matches!(layer.content, LayerContent::Reshape(_)) && (existing || layer.id != "y1")
            });
        let actual = remove_mask(&mut fixture, chosen, [100.5, 120.5]);
        Arc::make_mut(&mut fixture.project).photos[0]
            .current_mut()
            .unwrap()
            .layers
            .retain(|layer| !matches!(layer.content, LayerContent::Liquify { .. }));
        let expected = remove_mask(&mut fixture, chosen, [107.5, 115.5]);
        assert_eq!(
            samples_of(&fixture.store, &actual, true),
            samples_of(&fixture.store, &expected, true),
            "existing={existing}, chosen={chosen:?}"
        );
        assert!(!fixture.store.staging());
    }
}

/// The ordinary finish callback, using the same store and source picture as the pointer.
fn finish(fixture: &Fixture, commit: super::Commit) -> Vec<Value> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let parts = EngineParts {
        state: Arc::new(tokio::sync::Mutex::new(
            crate::session::State::with_project_for_tests(Project::clone(&fixture.project)),
        )),
        pixels: Arc::clone(&fixture.store),
        ai: Arc::new(columbina_infer::Runtime::new(
            columbina_infer::Paths::from_env(),
        )),
        prober: Arc::new(crate::photo::Prober::new(
            crate::gpu::Graphics::new(),
            crate::photo::Library::default(),
            crate::grading::LutPlaces::with_library(dir.path(), vec![]),
        )),
        jobs: Arc::new(Jobs::new()),
        project: dir.path().to_path_buf(),
        runtime: runtime.handle().clone(),
    };
    parts
        .prober
        .with(|drawer| {
            drawer.set_pixels(Arc::clone(&fixture.store));
            Ok(())
        })
        .unwrap();
    let ops = (commit.finish)(&parts).unwrap();
    assert!((commit.check)(&fixture.project));
    fixture.store.unstage(&commit.staged);
    ops
}

fn set(store: &Store, format: Format) -> Hash {
    Hash(
        store
            .put_set(&TileSet::new(format, SIZE.0, SIZE.1, 1))
            .unwrap()
            .hex(),
    )
}

/// A real analysis, with a strong face warp, and a Retouch layer below it.
fn scene(fixture: &mut Fixture, liquify: bool) -> Reshape {
    let mut analysis = samples::analysis(SIZE, vec![samples::face("f1", [256.0, 256.0], 360.0)]);
    analysis.key = crate::photo::store::analysis_key(&fixture.project, "p1").unwrap();
    let shape = Reshape {
        analysis: Some(Hash(
            fixture
                .store
                .put_analysis(&serde_json::to_vec(&analysis).unwrap())
                .unwrap()
                .hex(),
        )),
        eyes: 0.0,
        face: 1.0,
        ..Reshape::styled(Style::Natural, 1.0)
    };
    let mut warp = super::tests::layer("y2", LayerContent::Reshape(Box::new(shape.clone())));
    warp.opacity = 0.75;
    warp.mask = Some(Mask {
        pixels: super::tests::r8_set(&fixture.store, &Plane::new(SIZE.0, SIZE.1, 128)),
        enabled: true,
    });
    let mut layers = vec![
        super::tests::layer(
            "y1",
            LayerContent::Pixel {
                pixels: set(&fixture.store, Format::Rgba16f),
                transform: Affine::IDENTITY,
                retouch: true,
                generated: false,
            },
        ),
        warp,
    ];
    if liquify {
        layers.push(super::tests::layer(
            "y3",
            LayerContent::Liquify {
                field: super::tests::field_set(&fixture.store, SIZE, [7.0, -5.0]),
                freeze: None,
            },
        ));
    }
    layers.push(super::tests::grade());
    Arc::make_mut(&mut fixture.project).photos[0]
        .current_mut()
        .unwrap()
        .layers = layers;
    fixture.drawer.set_pixels(Arc::clone(&fixture.store));
    shape
}

/// Choose a pixel centre whose displacement is large enough to distinguish the two places,
/// by reading the exact drawing field rather than guessing its strength.
fn places(fixture: &mut Fixture, shape: &Reshape, liquify: bool) -> ([f64; 2], [f64; 2]) {
    let mut context = fixture.context();
    let made = reshape::field(&mut StackParts::of(&mut context), shape)
        .unwrap()
        .unwrap();
    let shift = if liquify { [7.0, -5.0] } else { [0.0; 2] };
    let mut best = ([0.0; 2], [0.0; 2], 0.0_f64);
    for y in 64..448 {
        for x in 64..448 {
            let at = [f64::from(x) + 0.5, f64::from(y) + 0.5];
            let above = [at[0] + shift[0], at[1] + shift[1]];
            let d = made.field.at(above[0], above[1]);
            let expected = [
                above[0] + d[0] * 0.75 * 128.0 / 255.0,
                above[1] + d[1] * 0.75 * 128.0 / 255.0,
            ];
            // Separate the erroneous liquify-only placement from the actual placement.
            let distance = d[0].hypot(d[1]);
            if distance > best.2 {
                best = (at, expected, distance);
            }
        }
    }
    assert!(best.2 > 0.0, "the actual field moves a point");
    (best.0, best.1)
}

fn pixels_of(ops: &[Value]) -> Hash {
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0]["op"], "set_layer");
    serde_json::from_value(ops[0]["content"]["pixels"].clone()).unwrap()
}

/// Every resulting sample is compared, including the edges of the brush or removal mask.
fn samples_of(store: &Store, pixels: &Hash, mask: bool) -> Vec<f32> {
    let set = store.set(&Digest::parse(&pixels.0).unwrap()).unwrap();
    if mask {
        columbina_pixels::read_r8(store, &set, Rect::of_size(SIZE.0, SIZE.1), 0)
            .unwrap()
            .data
            .into_iter()
            .map(f32::from)
            .collect()
    } else {
        columbina_pixels::read_rgba(store, &set, Rect::of_size(SIZE.0, SIZE.1), 0)
            .unwrap()
            .data
            .into_iter()
            .flatten()
            .collect()
    }
}

fn stroke(fixture: &mut Fixture, kind: &str, start: [f64; 2], end: [f64; 2]) -> Hash {
    let spec = ToolSpec {
        kind: kind.into(),
        layer: Some("y1".into()),
        paint: Paint::Pixels,
        name: None,
        options: json!({"size": 2, "hardness": 1, "colour": [1, 1, 1]}),
    };
    let mut tool = super::make(&spec, &mut fixture.context()).unwrap();
    if kind == "heal" {
        send(
            fixture,
            tool.as_mut(),
            &pointer(PointerKind::Down, [30.5, 30.5], true),
        );
        send(
            fixture,
            tool.as_mut(),
            &pointer(PointerKind::Up, [30.5, 30.5], true),
        );
    }
    send(
        fixture,
        tool.as_mut(),
        &pointer(PointerKind::Down, start, false),
    );
    send(
        fixture,
        tool.as_mut(),
        &pointer(PointerKind::Move, end, false),
    );
    match send(
        fixture,
        tool.as_mut(),
        &pointer(PointerKind::Up, end, false),
    ) {
        Changed::Commit(commit) => pixels_of(&finish(fixture, commit)),
        Changed::Job { kind, params, .. } => {
            assert_eq!(kind, "remove");
            Hash(params["mask"].as_str().expect("the dragged mask").into())
        }
        other => panic!("a commit or job, got {other:?}"),
    }
}

#[test]
fn brush_heal_and_remove_follow_the_drawn_reshape_and_liquify_from_pointer_to_operation() {
    for liquify in [false, true] {
        for kind in ["brush", "heal", "remove"] {
            let Some(mut fixture) = Fixture::new(SIZE, &Frame::default(), |_, _| [128; 3]) else {
                return;
            };
            let shape = scene(&mut fixture, liquify);
            let (at, expected) = places(&mut fixture, &shape, liquify);
            let end = [at[0], at[1] + 8.0];
            let expected_end = input::Mapping::of(&fixture.context()).through_warps(end, 1);
            let actual = stroke(&mut fixture, kind, at, end);
            let actual = samples_of(&fixture.store, &actual, kind == "remove");
            // Same real tool and pointers, on the unwarped target at the drawing's coordinates.
            Arc::make_mut(&mut fixture.project).photos[0]
                .current_mut()
                .unwrap()
                .layers
                .retain(|layer| {
                    !matches!(
                        layer.content,
                        LayerContent::Reshape(_) | LayerContent::Liquify { .. }
                    )
                });
            let wanted = stroke(&mut fixture, kind, expected, expected_end);
            let wanted = samples_of(&fixture.store, &wanted, kind == "remove");
            assert!(wanted.iter().any(|value| *value > 0.0));
            assert_eq!(actual, wanted, "{kind}, liquify={liquify}");
            assert!(!fixture.store.staging());
        }
    }
}

#[test]
fn a_pointer_stays_put_when_drawing_omits_the_reshape() {
    for omitted in ["hidden", "missing", "mismatched", "zero"] {
        let Some(mut fixture) = Fixture::new(SIZE, &Frame::default(), |_, _| [128; 3]) else {
            return;
        };
        let shape = scene(&mut fixture, false);
        let (at, _) = places(&mut fixture, &shape, false);
        let layer = &mut Arc::make_mut(&mut fixture.project).photos[0]
            .current_mut()
            .unwrap()
            .layers[1];
        let LayerContent::Reshape(settings) = &mut layer.content else {
            unreachable!()
        };
        match omitted {
            "hidden" => layer.visible = false,
            "missing" => settings.analysis = None,
            "mismatched" => {
                let analysis = samples::analysis(SIZE, vec![]);
                settings.analysis = Some(Hash(
                    fixture
                        .store
                        .put_analysis(&serde_json::to_vec(&analysis).unwrap())
                        .unwrap()
                        .hex(),
                ));
            }
            "zero" => settings.face = 0.0,
            _ => unreachable!(),
        }
        let actual = stroke(&mut fixture, "brush", at, at);
        Arc::make_mut(&mut fixture.project).photos[0]
            .current_mut()
            .unwrap()
            .layers
            .remove(1);
        let plain = stroke(&mut fixture, "brush", at, at);
        assert_eq!(
            samples_of(&fixture.store, &actual, false),
            samples_of(&fixture.store, &plain, false),
            "{omitted}"
        );
    }
}
