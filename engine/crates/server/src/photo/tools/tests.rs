//! The tools of photos held to what they are: a pointer of the view mapped to the picture through
//! the frame, the legs map, the warps above its target and a pixel layer's transform, and back;
//! the dabs of a stroke spaced along its line, their flow accumulated and the stroke held to its
//! opacity; the eraser lowering alpha; a mask stroke on a layer without a mask making one mask of
//! Reveal All with the stroke in it, in one `set_layer`; one stroke, one transaction; a stroke
//! dropped leaving nothing staged; a stroke of a layer changed meanwhile refused as stale; the
//! Retouch layer planned below the lowest warp; the marching ants of a selection on the grid; the
//! registry of bindings let go as a connection leaves and as a tool's pointer is lost; and the
//! Laplace correction of a seam.
//!
//! The tests through a tool's `ToolContext` need a graphics card (its drawer): without one they
//! are skipped, as the compositor's are (`clavilux_compose::gpu_for_tests`).
//!
//! Bounds of these tests, guessed until they have run:
//!
//! | bound | of | value |
//! |---|---|---|
//! | `NEAR` | a point through the framing and back (as `geometry`'s own tests) | 1e-6 |
//! | `LEGS` | a point through the legs map (guessed) | 1e-3 |
//! | `HALF` | a sample written as a half float and read back (guessed) | 1e-3 |
//! | `SEAM` | the Laplace correction of two ramps after `CYCLES` V-cycles (guessed) | 1e-3 |
//! | `ANTS` | an ant of a rectangle from its corner, in samples traced (as `outline`'s test) | 0.5 |

use std::path::Path;
use std::sync::{Arc, Mutex};

use clavilux_model::beauty::{Reshape, Style};
use clavilux_model::grade::{Composite, Grade};
use clavilux_model::layers::{Affine, Hash, Layer, LayerContent, Mask};
use clavilux_model::{apply, Frame, Look, Op, Project};
use clavilux_pixels::{
    read_r8, read_rgba, write_field, write_r8, write_rgba, Digest, Format, Kind as Stored, Plane,
    Rect, Store, TileSet,
};
use clavilux_view::{Button, Cursor, Pen, Pointer, PointerKind};
use serde_json::{json, Value};

use super::brush::{finish_stroke, BrushOptions, Expected, Landing, Painted, Shape};
use super::input::{self, Mapping};
use super::session::{self, Bindings, Bound, Teller};
use super::stroke::{self, Dabber, Lay, Stroke, Tip};
use super::{
    marks, ops, target, Action, Changed, Commit, Paint, ToolContext, ToolEvent, ToolMarks,
    ToolSink, ToolSpec,
};
use crate::photo::geometry::{Dihedral, Framing};
use crate::photo::{retouch, stack};

const NEAR: f64 = 1e-6;
const LEGS: f64 = 1e-3;
const HALF: f32 = 1e-3;
const SEAM: f32 = 1e-3;
const ANTS: f64 = 0.5;

fn near(a: [f64; 2], b: [f64; 2], within: f64) -> bool {
    (a[0] - b[0]).abs() < within && (a[1] - b[1]).abs() < within
}

/// A hash of the store's shape, made of `digit` (that names nothing, where nothing reads it).
fn hash(digit: char) -> Hash {
    Hash(digit.to_string().repeat(64))
}

pub(super) fn layer(id: &str, content: LayerContent) -> Layer {
    Layer {
        id: id.into(),
        name: String::new(),
        content,
        opacity: 1.0,
        blend: Composite::Normal,
        visible: true,
        locked: false,
        mask: None,
    }
}

pub(super) fn grade() -> Layer {
    layer("grade", LayerContent::Grade)
}

fn pixel(pixels: Hash) -> LayerContent {
    LayerContent::Pixel {
        pixels,
        transform: Affine::IDENTITY,
        retouch: false,
        generated: false,
    }
}

fn look_of(layers: Vec<Layer>) -> Look {
    Look {
        layers,
        ..Look::new("Original")
    }
}

/// A project whose photo `p1` has `look` as its current version.
fn project_of(look: Look) -> Project {
    let mut project = crate::photo::tests::project(Path::new("unused.png"), (64, 48), 0, false);
    let photo = project
        .photos
        .iter_mut()
        .find(|photo| photo.id == "p1")
        .expect("the photo");
    *photo.current_mut().expect("a version") = look;
    project
}

fn store() -> Arc<Store> {
    Arc::new(Store::in_memory())
}

/// An `rgba16f` set of `size`, every sample `fill`, stored.
fn rgba_set(store: &Store, size: (u32, u32), fill: [f32; 4]) -> Hash {
    let set = write_rgba(
        store,
        &TileSet::new(Format::Rgba16f, size.0, size.1, 1),
        (0, 0),
        &Plane::new(size.0, size.1, fill),
        true,
    )
    .unwrap();
    Hash(store.put_set(&set).unwrap().hex())
}

/// An `r8` set of `mask`'s size, its samples, stored.
pub(super) fn r8_set(store: &Store, mask: &Plane<u8>) -> Hash {
    let set = write_r8(
        store,
        &TileSet::new(Format::R8, mask.width, mask.height, 1),
        (0, 0),
        mask,
        true,
    )
    .unwrap();
    Hash(store.put_set(&set).unwrap().hex())
}

/// A liquify field over a picture of `picture`, every corner sample displaced by `by`, stored.
pub(super) fn field_set(store: &Store, picture: (u32, u32), by: [f32; 2]) -> Hash {
    let (width, height) = (picture.0.div_ceil(4) + 1, picture.1.div_ceil(4) + 1);
    let set = write_field(
        store,
        &TileSet::new(Format::Rg16f, width, height, 4),
        (0, 0),
        &Plane::new(width, height, by),
        true,
    )
    .unwrap();
    Hash(store.put_set(&set).unwrap().hex())
}

fn digest(hash: &Hash) -> Digest {
    Digest::parse(&hash.0).expect("a digest")
}

fn rgba_at(store: &Store, set: &Digest, (x, y): (i64, i64)) -> [f32; 4] {
    let set = store.set(set).unwrap();
    let rect = Rect {
        x0: x,
        y0: y,
        x1: x + 1,
        y1: y + 1,
    };
    read_rgba(store, &set, rect, 0).unwrap().data[0]
}

fn r8_at(store: &Store, set: &Digest, (x, y): (i64, i64)) -> u8 {
    let set = store.set(set).unwrap();
    let rect = Rect {
        x0: x,
        y0: y,
        x1: x + 1,
        y1: y + 1,
    };
    read_r8(store, &set, rect, 0).unwrap().data[0]
}

/// A pointer of the view of `kind` at `picture` (grid pixels), of the mouse.
pub(super) fn pointer(kind: PointerKind, picture: (f64, f64)) -> Pointer {
    Pointer {
        kind,
        button: (kind == PointerKind::Down || kind == PointerKind::Up).then_some(Button::Left),
        buttons: u8::from(kind != PointerKind::Up),
        delta: 0,
        clicks: u8::from(kind == PointerKind::Down),
        middle_moved: false,
        picture: Some(picture),
        presentation: None,
        inside: true,
        window: (0, 0),
        shift: false,
        ctrl: false,
        alt: false,
        pen: None,
    }
}

/// An event of a tool of `kind` at `at` on every place of the picture.
fn event(kind: PointerKind, button: Option<Button>, at: [f64; 2]) -> ToolEvent {
    ToolEvent {
        kind,
        output: at,
        at,
        at_target: at,
        on_layer: at,
        pressure: 1.0,
        tilt: [0.0; 2],
        eraser: false,
        button,
        shift: false,
        ctrl: false,
        alt: false,
        clicks: 1,
    }
}

#[test]
fn a_pointer_is_mapped_from_the_grid_to_the_picture_through_turns_flips_straightening_and_crop_and_back(
) {
    let store = store();
    let look = Look::new("Original");
    let stored = (400, 200);
    let frames = [
        (Dihedral::IDENTITY, Frame::default()),
        (
            Dihedral::IDENTITY,
            Frame {
                turns: 1,
                ..Frame::default()
            },
        ),
        (
            Dihedral::turned(90, false),
            Frame {
                turns: 1,
                ..Frame::default()
            },
        ),
        (
            Dihedral::IDENTITY,
            Frame {
                flip_horizontal: true,
                ..Frame::default()
            },
        ),
        (
            Dihedral::IDENTITY,
            Frame {
                angle: 12.5,
                ..Frame::default()
            },
        ),
        (
            Dihedral::turned(90, true),
            Frame {
                turns: 3,
                flip_vertical: true,
                angle: -7.0,
                crop: Some(clavilux_model::Rect {
                    x: 20.0,
                    y: 40.0,
                    width: 150.0,
                    height: 300.0,
                }),
                ..Frame::default()
            },
        ),
    ];
    for (upright, frame) in frames {
        let framing = Framing::new(stored, upright, &frame);
        let mapping = Mapping {
            look: &look,
            framing: &framing,
            legs: None,
            store: &store,
            reshape: None,
        };
        for grid in [(0.5, 0.5), (17.25, 3.5), (120.0, 95.0)] {
            let mapped = input::mapped(&pointer(PointerKind::Move, grid), &mapping, None);
            let stored_point = framing.stored_of_output(grid);
            assert!(near(mapped.output, [grid.0, grid.1], NEAR), "{frame:?}");
            assert!(
                near(mapped.at, [stored_point.0, stored_point.1], NEAR),
                "{frame:?}"
            );
            assert!(near(mapped.at_target, mapped.at, NEAR));
            assert!(
                near(mapping.grid_point(mapped.at, 1.0), [grid.0, grid.1], NEAR),
                "{frame:?}: back to the grid"
            );
        }
    }
}

#[test]
fn a_pointer_on_a_photo_turned_or_shown_at_half_is_where_the_picture_is_and_carries_its_pen() {
    let store = store();
    let look = Look::new("Original");
    let stored = (400, 200);
    // Turned a quarter: the top right of the photo, 200 wide, is the picture's top left.
    let turned = Framing::new(
        stored,
        Dihedral::IDENTITY,
        &Frame {
            turns: 1,
            ..Frame::default()
        },
    );
    let mapping = Mapping {
        look: &look,
        framing: &turned,
        legs: None,
        store: &store,
        reshape: None,
    };
    let corner = input::mapped(&pointer(PointerKind::Move, (199.5, 0.5)), &mapping, None);
    assert!(near(corner.at, [0.5, 0.5], NEAR), "{:?}", corner.at);
    // A photo longer than 16384 is shown at half: a grid pixel is two of the photo's.
    let long = Framing::new((32768, 1000), Dihedral::IDENTITY, &Frame::default());
    let mapping = Mapping {
        framing: &long,
        ..mapping
    };
    let halved = input::mapped(&pointer(PointerKind::Move, (100.0, 50.0)), &mapping, None);
    assert!(near(halved.output, [200.0, 100.0], NEAR));
    assert!(near(halved.at, [200.0, 100.0], NEAR));
    // The pen's pressure and tilt are taken; the mouse presses fully.
    let mut pressed = pointer(PointerKind::Down, (10.0, 10.0));
    assert!((input::mapped(&pressed, &mapping, None).pressure - 1.0).abs() < 1e-6);
    pressed.pen = Some(Pen {
        pressure: 0.25,
        tilt: [10.0, -5.0],
        eraser: false,
        barrel: false,
    });
    let pen = input::mapped(&pressed, &mapping, None);
    assert!((pen.pressure - 0.25).abs() < 1e-6 && (pen.tilt[0] - 10.0).abs() < 1e-6);
    // No place on the picture: no number anywhere.
    let mut nowhere = pointer(PointerKind::Move, (0.0, 0.0));
    nowhere.picture = None;
    assert!(input::mapped(&nowhere, &mapping, None).at[0].is_nan());
}

#[test]
fn the_legs_map_takes_a_point_below_the_band_up_by_the_rows_that_it_adds() {
    let store = store();
    let reshape = Reshape {
        legs: 1.0,
        band: Some([100.0, 200.0]),
        ..Reshape::styled(Style::Natural, 1.0)
    };
    assert_eq!(reshape.grow(), 12);
    let look = look_of(vec![
        layer("y1", LayerContent::Reshape(Box::new(reshape))),
        grade(),
    ]);
    let picture = (400, 300);
    let grown = stack::canvas_size(picture, Dihedral::IDENTITY, &look);
    assert_eq!(grown, (400, 312));
    let legs = stack::legs(&look, picture, Dihedral::IDENTITY).expect("the legs grow it");
    let framing = Framing::new(grown, Dihedral::IDENTITY, &look.frame);
    let mapping = Mapping {
        look: &look,
        framing: &framing,
        legs: Some(&*legs),
        store: &store,
        reshape: None,
    };
    assert_eq!(mapping.picture_size(), picture);
    // Above the band as it is; below it, up by the 12 rows that the legs add.
    let above = input::mapped(&pointer(PointerKind::Move, (50.5, 50.5)), &mapping, None);
    assert!(near(above.at, [50.5, 50.5], LEGS), "{:?}", above.at);
    let below = input::mapped(&pointer(PointerKind::Move, (50.5, 280.5)), &mapping, None);
    assert!(near(below.at, [50.5, 268.5], LEGS), "{:?}", below.at);
    assert!(near(mapping.grid_point(below.at, 1.0), [50.5, 280.5], LEGS));
}

#[test]
fn a_point_is_taken_through_a_liquify_layer_above_the_target_and_into_a_pixel_layer_by_its_transform(
) {
    let store = store();
    let picture = (64, 48);
    let field = field_set(&store, picture, [5.0, -3.0]);
    let moved = Affine([1.0, 0.0, 0.0, 1.0, 10.0, 20.0]);
    let liquify = layer(
        "y2",
        LayerContent::Liquify {
            field,
            freeze: None,
        },
    );
    let look = look_of(vec![
        layer(
            "y1",
            LayerContent::Pixel {
                pixels: hash('1'),
                transform: moved,
                retouch: false,
                generated: false,
            },
        ),
        liquify.clone(),
        grade(),
    ]);
    let framing = Framing::new(picture, Dihedral::IDENTITY, &Frame::default());
    let mapping = Mapping {
        look: &look,
        framing: &framing,
        legs: None,
        store: &store,
        reshape: None,
    };
    let at = (20.5, 30.5);
    let mapped = input::mapped(&pointer(PointerKind::Move, at), &mapping, Some("y1"));
    assert!(near(mapped.at, [20.5, 30.5], NEAR));
    assert!(
        near(mapped.at_target, [25.5, 27.5], NEAR),
        "{:?}",
        mapped.at_target
    );
    assert!(
        near(mapped.on_layer, [15.5, 7.5], NEAR),
        "{:?}",
        mapped.on_layer
    );
    // The liquify layer itself, or no target: nothing above it warps.
    for target in [Some("y2"), None] {
        let plain = input::mapped(&pointer(PointerKind::Move, at), &mapping, target);
        assert!(near(plain.at_target, [20.5, 30.5], NEAR));
    }
    // A mask of a fifth lets a fifth of the displacement through; hidden, none of it.
    let fifth = r8_set(&store, &Plane::new(64, 48, 51));
    let masked = look_of(vec![
        look.layers[0].clone(),
        Layer {
            mask: Some(Mask {
                pixels: fifth,
                enabled: true,
            }),
            ..liquify.clone()
        },
        grade(),
    ]);
    let mapping = Mapping {
        look: &masked,
        ..mapping
    };
    let through = input::mapped(&pointer(PointerKind::Move, at), &mapping, Some("y1"));
    assert!(
        near(through.at_target, [21.5, 29.9], 1e-4),
        "{:?}",
        through.at_target
    );
    let hidden = look_of(vec![
        look.layers[0].clone(),
        Layer {
            visible: false,
            ..liquify
        },
        grade(),
    ]);
    let mapping = Mapping {
        look: &hidden,
        ..mapping
    };
    let still = input::mapped(&pointer(PointerKind::Move, at), &mapping, Some("y1"));
    assert!(near(still.at_target, [20.5, 30.5], NEAR));
}

#[test]
fn dabs_are_placed_every_spacing_along_the_line_the_first_at_the_down() {
    let along =
        |dabs: &[([f64; 2], f64)]| -> Vec<f64> { dabs.iter().map(|dab| dab.0[0]).collect() };
    let mut dabber = Dabber::new(10.0, 0.0);
    let first = dabber.add([0.0, 0.0], 1.0);
    assert_eq!(first.len(), 1);
    assert!(near(first[0].0, [0.0, 0.0], NEAR));
    let next = along(&dabber.add([25.0, 0.0], 1.0));
    assert_eq!(next.len(), 2);
    assert!(
        (next[0] - 10.0).abs() < NEAR && (next[1] - 20.0).abs() < NEAR,
        "{next:?}"
    );
    // The spacing goes on across points, each dab with the pressure where it lies.
    let last = dabber.add([50.0, 0.0], 0.0);
    let places = along(&last);
    assert_eq!(places.len(), 3, "{places:?}");
    for (got, want) in places.iter().zip([30.0, 40.0, 50.0]) {
        assert!((got - want).abs() < NEAR, "{places:?}");
    }
    assert!((last[0].1 - 0.8).abs() < NEAR, "{last:?}");
    // Smoothed, the line lags behind the pointer.
    let mut smoothed = Dabber::new(10.0, 0.5);
    smoothed.add([0.0, 0.0], 1.0);
    let lagging = along(&smoothed.add([100.0, 0.0], 1.0));
    assert_eq!(lagging.len(), 5, "{lagging:?}");
    assert!(lagging.iter().all(|x| *x <= 50.0 + NEAR));
    // A point of no number places nothing.
    assert_eq!(smoothed.add([f64::NAN, 0.0], 1.0).len(), 0);
}

#[test]
fn a_dab_covers_wholly_within_its_hardness_and_its_pressure_sizes_it() {
    assert!((stroke::coverage(0.0, 10.0, 0.5) - 1.0).abs() < 1e-12);
    assert!((stroke::coverage(5.0, 10.0, 0.5) - 1.0).abs() < 1e-12);
    assert!((stroke::coverage(7.5, 10.0, 0.5) - 0.5).abs() < 1e-12);
    assert!(stroke::coverage(10.0, 10.0, 0.5).abs() < 1e-12);
    assert!(stroke::coverage(12.0, 10.0, 1.0).abs() < 1e-12);
    let tip = Tip {
        radius: 20.0,
        hardness: 0.8,
        flow: 0.5,
        pressure_size: true,
        pressure_opacity: false,
    };
    let (radius, alpha) = tip.at(0.5);
    assert!((radius - 10.0).abs() < 1e-12 && (alpha - 0.5).abs() < 1e-12);
    // At no pressure, a twentieth of the radius; lighter, where the pressure says so.
    assert!((tip.at(0.0).0 - 1.0).abs() < 1e-12);
    let lighter = Tip {
        pressure_opacity: true,
        ..tip
    };
    assert!((lighter.at(0.5).1 - 0.25).abs() < 1e-12);
}

#[test]
fn the_flow_of_dabs_accumulates_within_a_stroke_and_the_stroke_is_held_to_its_opacity() {
    let store = store();
    let mut stroke = Stroke::new(
        Arc::clone(&store),
        TileSet::new(Format::Rgba16f, 64, 64, 1),
        Affine::IDENTITY,
        Lay::Colour([1.0; 3]),
        0.5,
        None,
    );
    // Two dabs over the same pixel, each of flow 0.5: its buffer 0.5, then 0.75, laid at 0.5.
    stroke.dab([32.0, 32.0], 10.0, 0.5, 1.0);
    stroke.dab([32.0, 32.0], 10.0, 0.5, 1.0);
    let staged = stroke.stage().unwrap().expect("staged");
    let centre = rgba_at(&store, &staged.set, (32, 32));
    assert!((centre[3] - 0.375).abs() < HALF, "{centre:?}");
    assert!((centre[0] - 0.375).abs() < HALF, "{centre:?}");
    assert_ne!(staged.dirty, Vec::<[f64; 4]>::new());
    // However many more, never past the opacity.
    for _ in 0..40 {
        stroke.dab([32.0, 32.0], 10.0, 0.5, 1.0);
    }
    let staged = stroke.stage().unwrap().expect("staged");
    let centre = rgba_at(&store, &staged.set, (32, 32));
    assert!((centre[3] - 0.5).abs() < HALF, "{centre:?}");
    // Outside the dab, nothing.
    assert_eq!(rgba_at(&store, &staged.set, (2, 2)), [0.0; 4]);
    // Nothing new: nothing staged.
    assert_eq!(stroke.stage().unwrap(), None);
}

#[test]
fn the_eraser_lowers_alpha_where_it_dabs_and_leaves_the_rest() {
    let store = store();
    let opaque = rgba_set(&store, (64, 64), [0.2, 0.4, 0.6, 1.0]);
    let base = store.set(&digest(&opaque)).unwrap().as_ref().clone();
    let mut stroke = Stroke::new(
        Arc::clone(&store),
        base,
        Affine::IDENTITY,
        Lay::Erase,
        1.0,
        None,
    );
    stroke.dab([32.0, 32.0], 8.0, 1.0, 0.5);
    let staged = stroke.stage().unwrap().expect("staged");
    let centre = rgba_at(&store, &staged.set, (32, 32));
    assert!(
        centre[3].abs() < HALF && centre[0].abs() < HALF,
        "{centre:?}"
    );
    // At its soft edge, some of it.
    let edge = rgba_at(&store, &staged.set, (38, 32));
    assert!(edge[3] > HALF && edge[3] < 1.0 - HALF, "{edge:?}");
    // Beyond it, as it was.
    let far = rgba_at(&store, &staged.set, (2, 2));
    assert!(
        (far[3] - 1.0).abs() < HALF && (far[1] - 0.4).abs() < HALF,
        "{far:?}"
    );
}

#[test]
fn a_mask_stroke_on_a_layer_without_a_mask_makes_one_reveal_all_mask_with_the_stroke_in_it_in_one_set_layer(
) {
    let store = store();
    let pixels = rgba_set(&store, (64, 48), [0.0; 4]);
    let look = look_of(vec![layer("y1", pixel(pixels)), grade()]);
    let found = target::mask_target_of(&look, Some("y1")).unwrap();
    assert_eq!(found.mask, None);
    let start = target::reveal_all((64, 48));
    assert_eq!((start.fill, start.width, start.height), (255, 64, 48));
    let mut stroke = Stroke::new(
        Arc::clone(&store),
        start,
        Affine::IDENTITY,
        Lay::Value(0.0),
        1.0,
        None,
    );
    stroke.dab([20.0, 20.0], 5.0, 1.0, 1.0);
    let finished = stroke.finish().unwrap();
    let landing = Landing::default();
    let ops = finish_stroke(
        &store,
        "p1",
        "y1",
        finished.set,
        &Shape::Mask { enabled: true },
        &Expected::Was(Painted::Mask(None)),
        &landing,
    )
    .unwrap();
    assert_eq!(ops.len(), 1, "{ops:?}");
    assert_eq!(ops[0]["op"], "set_layer");
    let mask: Mask = serde_json::from_value(ops[0]["mask"].clone()).unwrap();
    let set = digest(&mask.pixels);
    assert!(!set.is_provisional());
    // A mask of the picture's size that shows everything but where the stroke hid it.
    let written = store.set(&set).unwrap();
    assert_eq!((written.fill, written.width, written.height), (255, 64, 48));
    assert_eq!(r8_at(&store, &set, (20, 20)), 0);
    assert_eq!(r8_at(&store, &set, (60, 40)), 255);
    assert_eq!(landing.get(), Some(Painted::Mask(Some(mask.clone()))));
    // The model takes it as the one op of the stroke.
    let mut project = project_of(look);
    let op: Op = serde_json::from_value(ops[0].clone()).unwrap();
    apply(&mut project, op).unwrap();
    let photo = project
        .photos
        .iter()
        .find(|photo| photo.id == "p1")
        .unwrap();
    assert_eq!(photo.current().unwrap().layers[0].mask, Some(mask));
}

#[test]
fn one_stroke_is_one_transaction_of_one_set_layer_naming_the_persisted_set() {
    let store = store();
    let pixels = rgba_set(&store, (64, 48), [0.0; 4]);
    let content = pixel(pixels.clone());
    let look = look_of(vec![layer("y1", content.clone()), grade()]);
    let base = store.set(&digest(&pixels)).unwrap().as_ref().clone();
    let mut stroke = Stroke::new(
        Arc::clone(&store),
        base,
        Affine::IDENTITY,
        Lay::Colour([1.0, 0.0, 0.0]),
        1.0,
        None,
    );
    for x in [10.0, 14.0, 18.0, 22.0] {
        stroke.dab([x, 20.0], 4.0, 1.0, 0.8);
        stroke.stage().unwrap();
    }
    let finished = stroke.finish().unwrap();
    assert!(finished.sets.len() >= 2, "{}", finished.sets.len());
    let shape = Shape::Pixels {
        transform: Affine::IDENTITY,
        retouch: false,
        generated: false,
    };
    let landing = Landing::default();
    let ops = finish_stroke(
        &store,
        "p1",
        "y1",
        finished.set,
        &shape,
        &Expected::Was(Painted::Content(content)),
        &landing,
    )
    .unwrap();
    assert_eq!(ops.len(), 1, "{ops:?}");
    let written: LayerContent = serde_json::from_value(ops[0]["content"].clone()).unwrap();
    let LayerContent::Pixel { pixels: real, .. } = &written else {
        panic!("a pixel layer");
    };
    let real = digest(real);
    assert!(!real.is_provisional() && store.has(Stored::Set, &real));
    assert!((rgba_at(&store, &real, (14, 20))[0] - 1.0).abs() < HALF);
    let mut project = project_of(look);
    apply(
        &mut project,
        serde_json::from_value(ops[0].clone()).unwrap(),
    )
    .unwrap();
    // A stroke that painted nothing applies nothing.
    let nothing = finish_stroke(
        &store,
        "p1",
        "y1",
        None,
        &shape,
        &Expected::Was(Painted::Content(written.clone())),
        &Landing::default(),
    )
    .unwrap();
    assert_eq!(nothing, Vec::<Value>::new());
}

#[test]
fn esc_drops_the_stroke_and_unstages_what_it_staged() {
    let store = store();
    let mut stroke = Stroke::new(
        Arc::clone(&store),
        TileSet::new(Format::Rgba16f, 64, 64, 1),
        Affine::IDENTITY,
        Lay::Colour([1.0; 3]),
        1.0,
        None,
    );
    stroke.dab([10.0, 10.0], 4.0, 1.0, 1.0);
    stroke.stage().unwrap().expect("staged");
    assert!(store.staging());
    drop(stroke);
    assert!(!store.staging());
    // A stroke ended holds what it staged until what it left is let go of.
    let mut stroke = Stroke::new(
        Arc::clone(&store),
        TileSet::new(Format::Rgba16f, 64, 64, 1),
        Affine::IDENTITY,
        Lay::Erase,
        1.0,
        None,
    );
    stroke.dab([10.0, 10.0], 4.0, 1.0, 1.0);
    let finished = stroke.finish().unwrap();
    assert!(store.staging());
    drop(finished);
    assert!(!store.staging());
}

#[test]
fn a_stroke_whose_layer_changed_meanwhile_is_stale() {
    let content = pixel(hash('a'));
    let look = look_of(vec![layer("y1", content.clone()), grade()]);
    let project = project_of(look.clone());
    let expected = Expected::Was(Painted::Content(content.clone()));
    assert!(expected.holds(&project, "p1", "y1", Paint::Pixels, 0));
    // Its pixels changed by another, or the layer locked, or another version current, or gone.
    let changed = project_of(look_of(vec![layer("y1", pixel(hash('b'))), grade()]));
    assert!(!expected.holds(&changed, "p1", "y1", Paint::Pixels, 0));
    let locked = project_of(look_of(vec![
        Layer {
            locked: true,
            ..layer("y1", content.clone())
        },
        grade(),
    ]));
    assert!(!expected.holds(&locked, "p1", "y1", Paint::Pixels, 0));
    assert!(!expected.holds(&project, "p1", "y1", Paint::Pixels, 1));
    assert!(!expected.holds(&project, "p1", "y9", Paint::Pixels, 0));
    // Its mask is what a mask stroke reads.
    let unmasked = Expected::Was(Painted::Mask(None));
    assert!(unmasked.holds(&project, "p1", "y1", Paint::Mask, 0));
    // A stroke begun before the one before it landed expects what that one applied, once known.
    let landing = Arc::new(Landing::default());
    let after = Expected::After(Arc::clone(&landing));
    assert!(!after.holds(&changed, "p1", "y1", Paint::Pixels, 0));
    landing.put(Painted::Content(pixel(hash('b'))));
    assert!(after.holds(&changed, "p1", "y1", Paint::Pixels, 0));
    assert!(!after.holds(&project, "p1", "y1", Paint::Pixels, 0));
}

#[test]
fn the_retouch_layer_is_planned_below_the_lowest_warp_below_the_grade_layer() {
    let liquify = layer(
        "y2",
        LayerContent::Liquify {
            field: hash('2'),
            freeze: None,
        },
    );
    let adjust = layer(
        "y3",
        LayerContent::Adjust {
            grade: Grade::default(),
        },
    );
    // An empty stack: the first place, which adding makes [it, grade].
    let empty = target::retouch_layer_of(&Look::new("Original"), None);
    assert_eq!((empty.layer, empty.index), (None, 0));
    // Below the liquify layer, not below the adjustment layer above it.
    let look = look_of(vec![
        layer("y1", pixel(hash('1'))),
        liquify.clone(),
        adjust,
        grade(),
    ]);
    let planned = target::retouch_layer_of(&look, None);
    assert_eq!((planned.id(), planned.index), (None, 1));
    // The model puts a retouch layer added without a place where it was planned.
    let mut project = project_of(look.clone());
    let made = target::made_layer(
        target::RETOUCH,
        LayerContent::Pixel {
            pixels: hash('4'),
            transform: Affine::IDENTITY,
            retouch: true,
            generated: false,
        },
    );
    let op: Op = serde_json::from_value(ops::add_layer_json("p1", &made, None)).unwrap();
    apply(&mut project, op).unwrap();
    let photo = project
        .photos
        .iter()
        .find(|photo| photo.id == "p1")
        .unwrap();
    assert_eq!(photo.current().unwrap().layers[1].name, target::RETOUCH);
    // Below the lowest of two warps.
    let reshape = layer(
        "y5",
        LayerContent::Reshape(Box::new(Reshape::styled(Style::Natural, 1.0))),
    );
    let two = look_of(vec![
        reshape,
        layer("y1", pixel(hash('1'))),
        liquify,
        grade(),
    ]);
    assert_eq!(target::retouch_layer_of(&two, None).index, 0);
    // One marked retouch is taken; the layer given, where it is an unlocked pixel layer, first.
    let marked = look_of(vec![
        layer(
            "y6",
            LayerContent::Pixel {
                pixels: hash('6'),
                transform: Affine::IDENTITY,
                retouch: true,
                generated: false,
            },
        ),
        layer("y7", pixel(hash('7'))),
        grade(),
    ]);
    let found = target::retouch_layer_of(&marked, None);
    assert_eq!((found.id(), found.index), (Some("y6"), 0));
    let given = target::retouch_layer_of(&marked, Some("y7"));
    assert_eq!((given.id(), given.index), (Some("y7"), 1));
    let mut locked = marked.clone();
    locked.layers[1].locked = true;
    assert_eq!(
        target::retouch_layer_of(&locked, Some("y7")).id(),
        Some("y6")
    );
}

#[test]
fn the_ants_of_a_rectangle_selection_are_its_outline_on_the_grid() {
    let store = store();
    let mut mask = Plane::new(64, 48, 0_u8);
    for y in 8..20 {
        for x in 10..30 {
            *mask.at_mut(x, y) = 255;
        }
    }
    let selection = r8_set(&store, &mask);
    let look = Look::new("Original");
    let framing = Framing::new(
        (64, 48),
        Dihedral::IDENTITY,
        &Frame {
            turns: 1,
            ..Frame::default()
        },
    );
    let mapping = Mapping {
        look: &look,
        framing: &framing,
        legs: None,
        store: &store,
        reshape: None,
    };
    // The rectangle (10, 8) to (30, 20) of the picture, turned a quarter on a grid of 48 × 64:
    // (x, y) is drawn at (48 − y, x). Marching squares cut each corner by half a sample of the
    // level traced, so a point of the ants is that near a corner.
    let corners = [[40.0, 10.0], [40.0, 30.0], [28.0, 30.0], [28.0, 10.0]];
    for level in [0, 1] {
        let ants = marks::ants_of(&store, &selection, level, &|point| {
            mapping.grid_point(point, 1.0)
        });
        let within = ANTS * f64::from(1_u32 << level) + NEAR;
        assert_eq!(ants.len(), 1, "at level {level}: {ants:?}");
        for point in &ants[0] {
            assert!(
                corners.iter().any(|corner| near(*corner, *point, within)),
                "at level {level}: {point:?}"
            );
        }
        for corner in corners {
            assert!(ants[0].iter().any(|point| near(corner, *point, within)));
        }
    }
    // With the ring of a tool, the view's marks of the grid.
    let ants = marks::ants_of(&store, &selection, 0, &|point| {
        mapping.grid_point(point, 1.0)
    });
    let tool = ToolMarks {
        rings: vec![([10.0, 8.0], 5.0)],
        ..ToolMarks::default()
    };
    let drawn = marks::marks_on_grid(&tool, &ants, 2.0, &mapping);
    assert_eq!(drawn.picture, (48, 64));
    assert!(near(drawn.rings[0].centre, [40.0, 10.0], NEAR));
    assert!((drawn.rings[0].radius - 5.0).abs() < NEAR);
    assert_eq!(drawn.ants, ants);
    assert!((drawn.ants_phase - 2.0).abs() < 1e-6);
    // A mask that is not there has no ants.
    let none = marks::ants_of(&store, &hash('c'), 0, &|point| point);
    assert_eq!(none, Vec::<Vec<[f64; 2]>>::new());
}

#[test]
fn the_registry_unbinds_a_connections_tools_as_it_leaves_and_a_tool_whose_pointer_is_lost() {
    let mut bindings = Bindings::default();
    let first = bindings.number();
    let second = bindings.number();
    assert_ne!(first, second);
    let bound = |connection| Bound {
        connection,
        photo: "p1".into(),
        kind: "brush".into(),
    };
    bindings.insert(first, bound(7));
    bindings.insert(second, bound(8));
    bindings.took(7);
    bindings.took(8);
    // Connection 7 leaves: its tool, and its pointer, go; 8's stay.
    assert_eq!(bindings.leave(7), vec![first]);
    assert!(bindings.let_go(7));
    assert!(!bindings.let_go(7));
    assert_eq!(bindings.get(first), None);
    assert_eq!(bindings.get(second), Some(&bound(8)));
    // 8's pointer taken by another: its tool unbound, reason pointer, once.
    let registry = Arc::new(Mutex::new(bindings));
    let told: Arc<Mutex<Vec<(u64, &'static str)>>> = Arc::default();
    let unbind = {
        let told = Arc::clone(&told);
        Arc::new(move |binding: u64, reason: &'static str| {
            told.lock().unwrap().push((binding, reason));
        }) as Arc<dyn Fn(u64, &'static str) + Send + Sync>
    };
    let lost = session::lost(Arc::clone(&registry), 8, second, unbind);
    lost();
    lost();
    assert_eq!(*told.lock().unwrap(), vec![(second, "pointer")]);
    let mut bindings = registry.lock().unwrap();
    assert_eq!(bindings.get(second), None);
    assert!(!bindings.let_go(8));
}

#[test]
fn the_state_of_a_tool_is_told_with_its_binding_photo_and_kind() {
    let teller = Teller {
        connection: 7,
        photo: "p1".into(),
        kind: "brush".into(),
    };
    assert_eq!(
        teller.stated(3, json!({"phase": "stroke"})),
        json!({"phase": "stroke", "binding": 3, "photo": "p1", "kind": "brush"})
    );
    assert!(session::is_method("photo.tool.action") && !session::is_method("photo.tools"));
}

#[test]
fn seam_corrected_leaves_the_boundary_values_equal_on_the_processor() {
    let side = 64_u16;
    let ramp = |across: f32, down: f32| Plane {
        width: u32::from(side),
        height: u32::from(side),
        data: (0..side)
            .flat_map(|y| {
                (0..side).map(move |x| {
                    let value = across * f32::from(x) / 64.0 + down * f32::from(y) / 64.0;
                    [value, 0.5 * value, 0.25, 1.0]
                })
            })
            .collect(),
    };
    let dest = ramp(0.6, 0.2);
    let source = ramp(-0.3, 0.5);
    let mut mask = Plane::new(64, 64, 0_u8);
    for y in 0..64_u16 {
        for x in 0..64_u16 {
            let (dx, dy) = (f32::from(x) - 32.0, f32::from(y) - 32.0);
            if dx.hypot(dy) < 16.0 {
                *mask.at_mut(u32::from(x), u32::from(y)) = 255;
            }
        }
    }
    let laid = retouch::seam_corrected(None, &dest, &source, &mask);
    // Outside the mask the destination; inside, the source corrected by a harmonic g whose
    // boundary is D − S: of two ramps a ramp, so that the result is D throughout.
    assert_eq!((laid.width, laid.height), (64, 64));
    for (at, (got, want)) in laid.data.iter().zip(&dest.data).enumerate() {
        for channel in 0..4 {
            assert!(
                (got[channel] - want[channel]).abs() < SEAM,
                "at {at}: {got:?} against {want:?}"
            );
        }
    }
    // Planes of other sizes: the destination as it is.
    let small = Plane::new(8, 8, [0.0_f32; 4]);
    assert_eq!(retouch::seam_corrected(None, &dest, &small, &mask), dest);
}

#[test]
fn a_patch_is_written_into_a_new_retouch_layer_by_its_mask_and_then_into_that_layer() {
    let store = store();
    let patch = Plane::new(8, 8, [0.5_f32, 0.25, 0.125, 1.0]);
    let mut mask = Plane::new(8, 8, 0_u8);
    for y in 0..8 {
        for x in 0..4 {
            *mask.at_mut(x, y) = 255;
        }
    }
    let written = retouch::write_patch(
        &store,
        "p1",
        &Look::new("Original"),
        None,
        "Retouch",
        (100, 50),
        &patch,
        &mask,
        false,
        true,
    )
    .unwrap();
    assert_eq!(written.layer, None);
    assert_eq!(written.op["op"], "add_layer");
    assert_eq!(written.op["layer"]["name"], "Retouch");
    let LayerContent::Pixel {
        pixels,
        transform,
        retouch: marked,
        ..
    } = &written.content
    else {
        panic!("a pixel layer");
    };
    assert!(transform.is_identity() && *marked);
    let set = digest(pixels);
    let inside = rgba_at(&store, &set, (101, 52));
    assert!((inside[0] - 0.5).abs() < HALF && (inside[3] - 1.0).abs() < HALF);
    assert_eq!(rgba_at(&store, &set, (106, 52)), [0.0; 4]);
    // Written again, into the layer it made.
    let look = look_of(vec![layer("y1", written.content.clone()), grade()]);
    let again = retouch::write_patch(
        &store,
        "p1",
        &look,
        None,
        "Retouch",
        (0, 0),
        &patch,
        &Plane::new(8, 8, 255),
        true,
        false,
    )
    .unwrap();
    assert_eq!(again.layer.as_deref(), Some("y1"));
    assert_eq!(again.op["op"], "set_layer");
    assert_eq!(again.op["content"]["generated"], true);
    // Staged, not persisted.
    let LayerContent::Pixel { pixels, .. } = &again.content else {
        panic!("a pixel layer");
    };
    assert!(digest(pixels).is_provisional());
}

#[test]
fn ops_are_written_as_the_model_reads_them() {
    let content = pixel(hash('1'));
    let written = [
        ops::add_layer_json("p1", &layer("", content.clone()), Some(1)),
        ops::set_content_json("p1", "y1", &content),
        ops::set_mask_json(
            "p1",
            "y1",
            Some(&Mask {
                pixels: hash('2'),
                enabled: false,
            }),
        ),
        ops::set_mask_json("p1", "y1", None),
        ops::set_selection_json("p1", Some(&hash('3'))),
        ops::set_selection_json("p1", None),
    ];
    for op in &written {
        let read: Result<Op, _> = serde_json::from_value(op.clone());
        assert!(read.is_ok(), "{op}: {read:?}");
    }
    assert_eq!(written[3]["mask"], Value::Null);
    assert_eq!(written[5]["selection"], Value::Null);
    assert_eq!(written[4]["selection"]["mask"], json!(hash('3').0));
}

#[test]
fn brush_options_merge_what_is_given_and_refuse_what_is_out_of_bounds() {
    let defaults = BrushOptions::defaults(Paint::Pixels);
    assert!((defaults.hardness - 0.8).abs() < 1e-12 && (defaults.size - 40.0).abs() < 1e-12);
    assert!((BrushOptions::defaults(Paint::Mask).hardness - 0.5).abs() < 1e-12);
    let merged = defaults
        .merged(&json!({"size": 120, "colour": [1, 0.5, 0]}))
        .unwrap();
    assert!((merged.size - 120.0).abs() < 1e-12 && (merged.flow - 1.0).abs() < 1e-12);
    assert!((merged.colour[1] - 0.5).abs() < 1e-12);
    assert_eq!(defaults.merged(&Value::Null).unwrap(), defaults);
    for wrong in [
        json!({"size": 0}),
        json!({"hardness": 2}),
        json!({"colour": [1, 2, 0]}),
        json!({"wet": true}),
        json!([1]),
    ] {
        assert_eq!(
            defaults.merged(&wrong).map_err(|refusal| refusal.reason),
            Err("options"),
            "{wrong}"
        );
    }
}

/// A sink that keeps what it is told.
#[derive(Default)]
struct FakeSink {
    told: Mutex<Vec<(u64, Value)>>,
    commits: Mutex<Vec<(u64, Commit, u64)>>,
    jobs: Mutex<Vec<(u64, String)>>,
}

impl ToolSink for FakeSink {
    fn state(&self, binding: u64, value: Value) {
        self.told.lock().unwrap().push((binding, value));
    }

    fn commit(&self, binding: u64, commit: Commit, revision: u64) {
        self.commits
            .lock()
            .unwrap()
            .push((binding, commit, revision));
    }

    fn job(&self, binding: u64, kind: String, _params: Value, _name: Option<String>) {
        self.jobs.lock().unwrap().push((binding, kind));
    }
}

#[test]
fn a_brush_stroke_through_the_tool_shows_a_pending_look_and_commits_once() {
    let Some(gpu) = clavilux_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let store = store();
    let pixels = rgba_set(&store, (64, 48), [0.0; 4]);
    let look = look_of(vec![layer("y1", pixel(pixels)), grade()]);
    let project = Arc::new(project_of(look.clone()));
    let mut drawer = crate::photo::tests::drawer(gpu, dir.path());
    let framing = Framing::new((64, 48), Dihedral::IDENTITY, &look.frame);
    let mut serial = 0;
    let mut context = ToolContext {
        photo: "p1",
        project: &project,
        revision: 1,
        look: &look,
        store: &store,
        drawer: &mut drawer,
        framing: &framing,
        legs: None,
        device_per_picture: 1.0,
        serial: &mut serial,
    };
    let spec = ToolSpec {
        kind: "brush".into(),
        layer: Some("y1".into()),
        paint: Paint::Pixels,
        name: None,
        options: json!({"size": 10, "colour": [1, 1, 1]}),
    };
    let mut tool = super::make(&spec, &mut context).unwrap();
    assert_eq!(tool.cursor(), Cursor::None);
    let down = event(PointerKind::Down, Some(Button::Left), [20.5, 20.5]);
    let Changed::Pending { look: shown, .. } = tool.pointer(&mut context, &down).unwrap() else {
        panic!("a pending look");
    };
    let LayerContent::Pixel { pixels: staged, .. } = &shown.layers[0].content else {
        panic!("a pixel layer");
    };
    assert!(digest(staged).is_provisional());
    let up = event(PointerKind::Up, Some(Button::Left), [20.5, 20.5]);
    let Changed::Commit(commit) = tool.pointer(&mut context, &up).unwrap() else {
        panic!("a commit");
    };
    assert_eq!(commit.staged, Vec::<Digest>::new());
    assert!((commit.check)(project.as_ref()));
    // The monitor hands the commit to the sink, once for the stroke.
    let sink = FakeSink::default();
    sink.state(1, json!({"phase": "stroke"}));
    sink.commit(1, commit, 1);
    sink.job(1, "remove".into(), json!({}), None);
    assert_eq!(sink.commits.lock().unwrap().len(), 1);
    assert_eq!(sink.told.lock().unwrap()[0].0, 1);
    assert_eq!(sink.jobs.lock().unwrap()[0].1, "remove");
    // The ring of the brush, and its hardness within it.
    assert_eq!(tool.marks(&context).rings.len(), 2);
    // A stroke dropped by Esc commits nothing.
    tool.pointer(&mut context, &down).unwrap();
    assert!(matches!(
        tool.action(&mut context, Action::Cancel).unwrap(),
        Changed::Marks
    ));
    assert!(matches!(
        tool.pointer(&mut context, &up).unwrap(),
        Changed::Marks
    ));
    drop(tool);
    drop(sink);
    assert!(!store.staging());
    // Another kind is no brush.
    let other = ToolSpec {
        kind: "smudge".into(),
        ..spec
    };
    assert_eq!(
        super::make(&other, &mut context)
            .err()
            .map(|refusal| refusal.reason),
        Some("kind")
    );
}
