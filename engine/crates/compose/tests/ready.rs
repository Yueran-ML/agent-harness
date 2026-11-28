//! What a frame gives back for the render cache, and frames drawn from what was given back: a
//! layer drawn from the picture that its composition gave back is the layer that the
//! composition draws, and a frame drawn from the canvas that it gave back is the frame drawn
//! from its layers, to the bit, with and without a grade of the timeline and subtitles over
//! it. Without an adapter the tests are skipped, unless `COLUMBINA_REQUIRE_GPU` is 1.

use std::sync::Arc;

use columbina_compose::{
    gpu_for_tests, ColorOp, ColorRange, ComposeError, Composite, Compositor, Crop, Fusion, Gpu,
    LayerColor, Read, ReadBack, Ready, Scene, SceneLayer, Source, Stage, Target, Text, Transform,
    YuvCoding, YuvMatrix,
};
use columbina_media::{Alpha, NativePicture, PictureFormat};
use columbina_model::fusion::{Fused, FusedKind, FusedNode, Transformed};
use columbina_model::project::{Rgba, Styled, TextAlign};

const WIDTH: u32 = 16;
const HEIGHT: u32 = 8;

/// A picture of R'G'B'A of [`WIDTH`] × [`HEIGHT`], opaque, no two of whose pixels are of one
/// colour.
fn pattern() -> Arc<NativePicture> {
    let format = PictureFormat::Rgba64;
    let mut luma = Vec::new();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let words = [
                4096 + 3000 * x,
                8192 + 6000 * y,
                20000 + 1000 * ((x + y) % 5),
                65535,
            ];
            for word in words {
                luma.extend(u16::try_from(word).unwrap().to_le_bytes());
            }
        }
    }
    Arc::new(NativePicture {
        frame: 0,
        width: WIDTH,
        height: HEIGHT,
        format,
        bits: 16,
        matrix: YuvMatrix::Bt709,
        range: ColorRange::Full,
        chroma_location: 0,
        alpha: Alpha::Opaque,
        luma,
        chroma: Vec::new(),
        luma_stride: WIDTH as usize * format.pixel_bytes(),
        chroma_stride: 0,
        ..NativePicture::default()
    })
}

/// A layer of `source` as it is fitted, opaque, whole, laid as it is.
fn layer(source: Source) -> SceneLayer {
    SceneLayer {
        source,
        transform: Transform::NONE,
        opacity: 1.0,
        color: LayerColor {
            coding: YuvCoding {
                matrix: YuvMatrix::Bt709,
                range: ColorRange::Full,
            },
            ..LayerColor::default()
        },
        crop: Crop::NONE,
        composite: Composite::Normal,
    }
}

/// `layer`, its source `source`.
fn with_source(layer: &SceneLayer, source: Source) -> SceneLayer {
    SceneLayer {
        source,
        ..layer.clone()
    }
}

/// A stage of one operation of colour.
fn stage(body: &str) -> Stage {
    Stage {
        ops: vec![ColorOp {
            body: body.into(),
            ..ColorOp::default()
        }],
    }
}

/// A Transform as it is at first.
fn transform() -> Transformed {
    Transformed {
        center: [0.5, 0.5],
        size: 1.0,
        angle: 0.0,
        flip_horizontal: false,
        flip_vertical: false,
    }
}

/// What comes out of a composition of a clip whose source is `source`, of pictures of `size`:
/// a `MediaIn` flipped left for right, and moved and made smaller, so that the picture that
/// comes out is drawn through the textures of the composition and is not the source.
fn composed(source: Source, size: (u32, u32)) -> Source {
    let nodes = vec![
        FusedKind::MediaIn,
        FusedKind::Transform {
            input: Some(0),
            mask: None,
            settings: Transformed {
                flip_horizontal: true,
                ..transform()
            },
        },
        FusedKind::Transform {
            input: Some(1),
            mask: None,
            settings: Transformed {
                center: [0.4, 0.55],
                size: 0.8,
                ..transform()
            },
        },
    ]
    .into_iter()
    .enumerate()
    .map(|(at, kind)| FusedNode {
        id: format!("n{at}"),
        kind,
    })
    .collect();
    Source::Fused(Box::new(Fusion {
        source,
        composition: Fused {
            nodes,
            output: Some(2),
        },
        size,
        planes: std::collections::BTreeMap::new(),
    }))
}

/// The composition that a clip has at first: a `MediaIn` that the `MediaOut` shows.
fn first(source: Source, size: (u32, u32)) -> Source {
    Source::Fused(Box::new(Fusion {
        source,
        composition: Fused {
            nodes: vec![FusedNode {
                id: "n0".into(),
                kind: FusedKind::MediaIn,
            }],
            output: Some(0),
        },
        size,
        planes: std::collections::BTreeMap::new(),
    }))
}

fn title() -> Source {
    Source::Title(Text {
        text: "Ab".into(),
        style: Styled {
            font: String::new(),
            size: 6.0,
            color: Rgba([255, 200, 100, 255]),
            x: 0.5,
            y: 0.5,
            align: TextAlign::Center,
            stroke: None,
            shadow: None,
            background: None,
            spans: Vec::new(),
        },
    })
}

fn scene(layers: Vec<SceneLayer>) -> Scene {
    Scene {
        width: WIDTH,
        height: HEIGHT,
        layers,
        ..Scene::default()
    }
}

/// The half floats of a preview of `scene`, and what it gave back of what it was `asked`.
fn rendered(
    gpu: &Arc<Gpu>,
    compositor: &mut Compositor,
    scene: &Scene,
    asked: ReadBack,
) -> (Vec<u16>, Vec<(Read, Ready)>) {
    let target = Target::preview(gpu, scene.width, scene.height).unwrap();
    compositor.read_back(asked);
    compositor.render(scene, &target).unwrap();
    let given = compositor
        .readings()
        .into_iter()
        .map(|reading| {
            let read = reading.read;
            (read, reading.wait().unwrap())
        })
        .collect();
    (target.read_halves().unwrap(), given)
}

fn assert_no_errors(gpu: &Gpu) {
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

/// The layers of compositions of the tests, each over a colour: what each is, and the layer.
fn layers_of_compositions() -> Vec<(&'static str, SceneLayer)> {
    let picture = || Source::Picture(pattern(), 0);
    let fitted = layer(composed(picture(), (WIDTH, HEIGHT)));
    let moved = SceneLayer {
        transform: Transform {
            x: 2.0,
            y: -1.0,
            scale: 0.6,
            ..Transform::NONE
        },
        opacity: 0.5,
        crop: Crop {
            left: 0.1,
            top: 0.2,
            ..Crop::NONE
        },
        ..fitted.clone()
    };
    let blended = SceneLayer {
        composite: Composite::Multiply,
        ..fitted.clone()
    };
    let graded = SceneLayer {
        color: LayerColor {
            grade: stage("rgb = vec3<f32>(1.0) - rgb * 0.75;"),
            ..fitted.color.clone()
        },
        ..fitted.clone()
    };
    let turned = layer(composed(Source::Picture(pattern(), 90), (HEIGHT, WIDTH)));
    let of_a_title = layer(composed(title(), (WIDTH, HEIGHT)));
    vec![
        ("as it is fitted", fitted),
        ("moved, made smaller, cut and half seen", moved),
        ("blended by Multiply", blended),
        ("graded", graded),
        ("of a picture turned", turned),
        ("of a title", of_a_title),
    ]
}

#[test]
fn a_layer_drawn_from_what_its_composition_gave_back_is_the_layer_that_the_composition_draws() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let under = layer(Source::Color([0.2, 0.5, 0.7, 1.0]));
    for (what, fused) in layers_of_compositions() {
        let asked = ReadBack {
            layers: vec![1],
            canvas: false,
        };
        let drawn = scene(vec![under.clone(), fused.clone()]);
        let (wanted, given) = rendered(&gpu, &mut compositor, &drawn, asked);
        let [(read, made)] = <[(Read, Ready); 1]>::try_from(given).expect(what);
        assert_eq!(read, Read::Layer(1), "{what}");
        assert!(made.holds_its_size(), "{what}");
        let ready = with_source(&fused, Source::Ready(Arc::new(made)));
        let again = scene(vec![under.clone(), ready]);
        let (shown, _) = rendered(&gpu, &mut compositor, &again, ReadBack::default());
        assert_eq!(shown, wanted, "{what}");
    }
    assert_no_errors(&gpu);
}

#[test]
fn what_a_composition_gives_back_says_the_size_it_is_fitted_by_and_what_its_source_is() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let asked = || ReadBack {
        layers: vec![0],
        canvas: false,
    };
    let of_media = scene(vec![layer(composed(
        Source::Picture(pattern(), 90),
        (HEIGHT, WIDTH),
    ))]);
    let (_, given) = rendered(&gpu, &mut compositor, &of_media, asked());
    let [(_, made)] = <[(Read, Ready); 1]>::try_from(given).unwrap();
    assert_eq!(made.nominal, (HEIGHT, WIDTH));
    assert!(made.media);
    assert!(made.early);
    let of_a_title = scene(vec![layer(composed(title(), (WIDTH, HEIGHT)))]);
    let (_, given) = rendered(&gpu, &mut compositor, &of_a_title, asked());
    let [(_, made)] = <[(Read, Ready); 1]>::try_from(given).unwrap();
    assert!(!made.media);
    assert_no_errors(&gpu);
}

#[test]
fn a_layer_whose_composition_shows_its_source_as_it_is_gives_back_nothing() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let asked = ReadBack {
        layers: vec![0, 1],
        canvas: false,
    };
    let drawn = scene(vec![
        layer(first(Source::Picture(pattern(), 0), (WIDTH, HEIGHT))),
        layer(Source::Picture(pattern(), 0)),
    ]);
    let (_, given) = rendered(&gpu, &mut compositor, &drawn, asked);
    assert_eq!(given, [] as [(Read, Ready); 0]);
    assert_no_errors(&gpu);
}

#[test]
fn what_a_frame_is_asked_to_give_back_is_asked_of_that_frame_alone() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let drawn = scene(vec![layer(composed(
        Source::Picture(pattern(), 0),
        (WIDTH, HEIGHT),
    ))]);
    let asked = ReadBack {
        layers: vec![0],
        canvas: true,
    };
    let (_, given) = rendered(&gpu, &mut compositor, &drawn, asked);
    let reads: Vec<Read> = given.iter().map(|(read, _)| *read).collect();
    assert_eq!(reads, [Read::Layer(0), Read::Canvas]);
    let (_, given) = rendered(&gpu, &mut compositor, &drawn, ReadBack::default());
    assert_eq!(given, [] as [(Read, Ready); 0]);
    assert_no_errors(&gpu);
}

/// The scenes of the tests of the canvas: a colour, a composition over it, a layer blended
/// with them and a title; with and without a grade of the timeline, and with and without
/// subtitles.
fn scenes_of_canvases() -> Vec<(String, Scene)> {
    let mut scenes = Vec::new();
    for graded in [false, true] {
        for subtitled in [false, true] {
            let blended = SceneLayer {
                composite: Composite::Screen,
                opacity: 0.7,
                ..layer(Source::Picture(pattern(), 0))
            };
            let mut drawn = scene(vec![
                layer(Source::Color([0.1, 0.3, 0.6, 1.0])),
                layer(composed(Source::Picture(pattern(), 0), (WIDTH, HEIGHT))),
                blended,
                layer(title()),
            ]);
            if graded {
                drawn.grade = stage("rgb = rgb * 0.5 + vec3<f32>(0.1, 0.0, 0.2);");
            }
            if subtitled {
                drawn.subtitles = vec!["Hi".into()];
            }
            scenes.push((format!("graded {graded}, subtitled {subtitled}"), drawn));
        }
    }
    scenes
}

#[test]
fn a_frame_drawn_from_the_canvas_that_it_gave_back_is_the_frame_drawn_from_its_layers() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    for (what, drawn) in scenes_of_canvases() {
        let (wanted, _) = rendered(&gpu, &mut compositor, &drawn, ReadBack::default());
        // Cut between the layers and what is done over them, the frame is as it was.
        let asked = ReadBack {
            layers: Vec::new(),
            canvas: true,
        };
        let (cut, given) = rendered(&gpu, &mut compositor, &drawn, asked);
        assert_eq!(cut, wanted, "{what}: the frame that is read");
        let [(read, canvas)] = <[(Read, Ready); 1]>::try_from(given).expect(&what);
        assert_eq!(read, Read::Canvas, "{what}");
        assert_eq!((canvas.width, canvas.height), (WIDTH, HEIGHT), "{what}");
        assert!(canvas.is_opaque(), "{what}");
        // Drawn from the canvas, its layers are not drawn: without them, the frame is the same.
        let without = Scene {
            layers: Vec::new(),
            ..drawn.clone()
        };
        let target = Target::preview(&gpu, WIDTH, HEIGHT).unwrap();
        compositor.put_canvas(Arc::new(canvas));
        compositor.render(&without, &target).unwrap();
        assert_eq!(target.read_halves().unwrap(), wanted, "{what}");
    }
    assert_no_errors(&gpu);
}

#[test]
fn a_canvas_of_another_size_is_not_put_into_a_target() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let target = Target::preview(&gpu, WIDTH, HEIGHT).unwrap();
    compositor.put_canvas(Arc::new(Ready {
        width: WIDTH / 2,
        height: HEIGHT,
        halves: vec![0; (WIDTH / 2 * HEIGHT * 4) as usize],
        nominal: (WIDTH / 2, HEIGHT),
        early: false,
        media: false,
    }));
    let refused = compositor.render(&scene(Vec::new()), &target);
    assert!(
        matches!(refused, Err(ComposeError::Target(_))),
        "{refused:?}"
    );
    // And the frame after is drawn from its layers, as if nothing had been put.
    let drawn = scene(vec![layer(Source::Color([0.3, 0.6, 0.9, 1.0]))]);
    compositor.render(&drawn, &target).unwrap();
    let after = target.read_halves().unwrap();
    let (wanted, _) = rendered(&gpu, &mut compositor, &drawn, ReadBack::default());
    assert_eq!(after, wanted);
    assert_no_errors(&gpu);
}
