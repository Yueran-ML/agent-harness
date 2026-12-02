//! A picture made of a scene of its own (`Source::Scene`): what a track of another timeline
//! shows, of a clip cut from it. Its scene is composed first, into a canvas of its size that is
//! black at first, and that canvas is laid as the picture of the layer, fitted to the canvas as
//! a picture of its size is. Without an adapter the tests are skipped, unless
//! `COLUMBINA_REQUIRE_GPU` is 1.

use std::sync::Arc;

use columbina_compose::{
    gpu_for_tests, Composite, Compositor, Crop, Gpu, Inner, LayerColor, Scene, SceneLayer, Source,
    Target, Transform,
};

/// The colour of the layer inside.
const OVER: [f32; 4] = [0.9, 0.6, 0.1, 1.0];

/// The most that a value of the card may be off `wanted`: the canvases are of half floats,
/// which a card may round toward 0, and a picture made of a scene goes through two of them.
fn most(wanted: f32) -> f32 {
    4e-3 * wanted.abs().max(1.0)
}

/// The values of a frame read back from a preview.
struct Frame {
    width: u32,
    values: Vec<f32>,
}

impl Frame {
    fn of(gpu: &Arc<Gpu>, compositor: &mut Compositor, scene: &Scene) -> Frame {
        let target = Target::preview(gpu, scene.width, scene.height).unwrap();
        compositor.render(scene, &target).unwrap();
        Frame {
            width: scene.width,
            values: target.read_floats().unwrap(),
        }
    }

    /// The values of the pixel at (x, y): R, G, B and A.
    fn at(&self, x: u32, y: u32) -> [f32; 4] {
        let at = (y * self.width + x) as usize * 4;
        self.values[at..at + 4].try_into().unwrap()
    }
}

/// A layer of `source` as it is fitted, at `opacity`, whole, laid as it is.
fn layer(source: Source, opacity: f32) -> SceneLayer {
    SceneLayer {
        source,
        transform: Transform::NONE,
        opacity,
        color: LayerColor::default(),
        crop: Crop::NONE,
        composite: Composite::Normal,
    }
}

/// A scene of `size` of `layers`.
fn scene(size: (u32, u32), layers: Vec<SceneLayer>) -> Scene {
    Scene {
        width: size.0,
        height: size.1,
        layers,
        ..Scene::default()
    }
}

/// A picture made of a scene of `size` whose one layer is [`OVER`] at `opacity`.
fn inner(size: (u32, u32), opacity: f32) -> Source {
    let made = scene(size, vec![layer(Source::Color(OVER), opacity)]);
    Source::Scene(Box::new(Inner {
        scene: made,
        clips: vec!["c3".into()],
        sources: vec![None],
        stabilize: vec![None],
        frame: 0,
    }))
}

/// Whether `got` is `wanted`, each value within [`most`] of it.
fn near(got: [f32; 4], wanted: [f32; 4]) -> bool {
    got.iter()
        .zip(wanted)
        .all(|(got, wanted)| (got - wanted).abs() <= most(wanted))
}

#[test]
fn a_picture_made_of_a_scene_of_the_shape_of_the_canvas_covers_it_as_its_layers_do() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    // Of half the size and the same shape: fitted to the whole canvas.
    let nested = Frame::of(
        &gpu,
        &mut compositor,
        &scene((64, 32), vec![layer(inner((32, 16), 1.0), 1.0)]),
    );
    let plain = Frame::of(
        &gpu,
        &mut compositor,
        &scene((64, 32), vec![layer(Source::Color(OVER), 1.0)]),
    );
    for (x, y) in [(0, 0), (31, 15), (63, 31), (10, 20)] {
        assert!(
            near(nested.at(x, y), plain.at(x, y)),
            "at ({x}, {y}): {:?} and {:?}",
            nested.at(x, y),
            plain.at(x, y)
        );
    }
}

#[test]
fn a_picture_made_of_a_scene_is_black_where_its_layers_leave_its_canvas() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    // A layer at half its opacity inside: over the black of the canvas inside, and not over
    // what is under the picture outside, which is white.
    let white = Source::Color([1.0, 1.0, 1.0, 1.0]);
    let frame = Frame::of(
        &gpu,
        &mut compositor,
        &scene(
            (64, 32),
            vec![layer(white, 1.0), layer(inner((64, 32), 0.5), 1.0)],
        ),
    );
    let half = [OVER[0] * 0.5, OVER[1] * 0.5, OVER[2] * 0.5, 1.0];
    assert!(near(frame.at(20, 10), half), "{:?}", frame.at(20, 10));
}

#[test]
fn a_picture_made_of_a_scene_of_another_shape_is_fitted_to_the_canvas_as_a_picture_is() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    // A square inside a canvas twice as wide as high: in the middle, with the white under it
    // beside it.
    let white = Source::Color([1.0, 1.0, 1.0, 1.0]);
    let frame = Frame::of(
        &gpu,
        &mut compositor,
        &scene(
            (64, 32),
            vec![layer(white, 1.0), layer(inner((16, 16), 1.0), 1.0)],
        ),
    );
    assert!(near(frame.at(32, 16), OVER), "{:?}", frame.at(32, 16));
    assert!(
        near(frame.at(2, 16), [1.0, 1.0, 1.0, 1.0]),
        "{:?}",
        frame.at(2, 16)
    );
    assert!(
        near(frame.at(61, 16), [1.0, 1.0, 1.0, 1.0]),
        "{:?}",
        frame.at(61, 16)
    );
}
