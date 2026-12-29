//! Selections held to what they are: a shape is read from its JSON with its defaults and refused
//! out of its bounds; a rectangle of a straightened photo is the polygon of the picture under it,
//! and where the legs stretch the picture a shape follows them; masks are laid on the selection
//! as the largest, the selection less them and the smallest, and only the tiles that are not 0
//! are written; expanding, contracting, feathering and smoothing reach as far as they are asked;
//! the inverse of no selection is everything; the wand floods what is joined to the point, or
//! everything like it, and what it finds is taken to every pixel of the picture drawn there;
//! bounds are of the output; the grade of a colour range is one corrector holding the qualifier,
//! drawn below the grade layer without effects; the empty sets are of the picture and named alike
//! for the same size; a copy takes what is selected of a layer and its cut is one step that an
//! undo takes back; and, on a card, `selected` without persisting stages and applies nothing,
//! the wand on a photo selects one region or both, and the range of a qualifier on a gradient
//! selects the greys that it keys.
//!
//! The tests that draw need a graphics card (or the software adapter of the system): without one
//! they are skipped, as the photos' are (`clavilux_compose::gpu_for_tests`).
//!
//! Bounds of this file that are guesses until the tests run:
//!
//! | bound | test | why it is a guess |
//! |---|---|---|
//! | 100 to 156 at the edge of a square feathered by 10 | `expand_contract_feather_and_smooth_reach_as_far_as_asked` | a feather of σ 5 is three boxes of its variance, not the Gaussian |
//! | 0 at 20 pixels off that square | the same | how far those boxes reach (13 pixels by their sizes) |
//! | at most 4 pixels of a row between in and out after smoothing | the same | how the bytes of the blur round about 128 |
//! | 0.01 of a pixel, a point taken to the picture and back through the legs | `where_the_legs_stretch_the_picture_a_shape_follows_them_point_by_point` | how closely the legs map undoes itself |
//! | at least 200 inside the range, at most 50 outside | `the_range_of_a_qualifier_on_a_gradient_selects_the_greys_that_it_keys` | how the card rounds the key, and the qualifier's defaults of Matte Finesse |

use std::path::Path;

use clavilux_model::beauty::{Reshape, Style};
use clavilux_model::grade::{Composite, Param, QualifierMode, Range as Band};
use clavilux_model::layers::{LayerContent, Selection};
use clavilux_model::photo_effects::{Effects, SHARPEN_DEFAULT};
use clavilux_model::{Frame, History, Op};
use clavilux_pixels::{read_rgba, write_rgba, Placed};

use super::*;
use crate::photo::tests as photos;

/// A hash of the pixel store: the byte `n` written 32 times.
fn hash(n: u8) -> Hash {
    Hash(format!("{n:02x}").repeat(32))
}

/// A layer `id` of `content`, with nothing else set.
fn layer(id: &str, content: LayerContent) -> Layer {
    Layer {
        id: id.to_owned(),
        name: String::new(),
        content,
        opacity: 1.0,
        blend: Composite::Normal,
        visible: true,
        locked: false,
        mask: None,
    }
}

/// A pixel layer `id` of the set `pixels`, placed as it is.
fn pixel_layer(id: &str, pixels: Hash) -> Layer {
    layer(
        id,
        LayerContent::Pixel {
            pixels,
            transform: Affine::IDENTITY,
            retouch: false,
            generated: false,
        },
    )
}

/// The grade layer, shown.
fn grade_layer() -> Layer {
    layer(layers::GRADE_LAYER, LayerContent::Grade)
}

/// A plane of `size` that is 255 within `[x, y, width, height]` and 0 elsewhere.
fn square(size: (u32, u32), [x, y, width, height]: [u32; 4]) -> Plane<u8> {
    let mut plane = Plane::new(size.0, size.1, 0_u8);
    for row in y..y + height {
        for column in x..x + width {
            *plane.at_mut(column, row) = 255;
        }
    }
    plane
}

/// How a picture of `picture` pixels, upright as it is stored, framed by `frame`, is placed,
/// without legs.
fn placed(picture: (u32, u32), frame: &Frame) -> Placement {
    Placement::with(
        picture,
        Framing::new(picture, Dihedral::IDENTITY, frame),
        None,
    )
}

/// Options laying a mask on the selection by `mode`, not feathered.
fn laid(mode: Combine) -> Options {
    Options {
        mode,
        ..Options::default()
    }
}

fn read(shape: &Value) -> Result<Shape, Fault> {
    Shape::read(shape)
}

#[test]
fn a_shape_is_read_from_its_json_with_the_defaults_of_the_wand() {
    assert_eq!(
        read(&json!({"kind": "rect", "x": 1, "y": 2, "width": 30, "height": 40})).unwrap(),
        Shape::Rect([1.0, 2.0, 30.0, 40.0])
    );
    assert_eq!(
        read(&json!({"kind": "ellipse", "x": 0, "y": 0, "width": 5.5, "height": 4})).unwrap(),
        Shape::Ellipse([0.0, 0.0, 5.5, 4.0])
    );
    assert_eq!(
        read(&json!({"kind": "polygon", "points": [[0, 0], [10, 0], [5, 8]]})).unwrap(),
        Shape::Polygon(vec![[0.0, 0.0], [10.0, 0.0], [5.0, 8.0]])
    );
    assert_eq!(
        read(&json!({"kind": "wand", "x": 5, "y": 6})).unwrap(),
        Shape::Wand {
            at: [5.0, 6.0],
            tolerance: TOLERANCE,
            contiguous: true,
            all_layers: true,
            layer: None,
        }
    );
    assert_eq!(
        read(
            &json!({"kind": "wand", "x": 5, "y": 6, "tolerance": 0, "contiguous": false,
            "all_layers": false, "layer": "y3"})
        )
        .unwrap(),
        Shape::Wand {
            at: [5.0, 6.0],
            tolerance: 0,
            contiguous: false,
            all_layers: false,
            layer: Some("y3".into()),
        }
    );
    assert_eq!(
        read(&json!({"kind": "range", "qualifier": Qualifier::default()})).unwrap(),
        Shape::Range(Qualifier::default())
    );
    assert_eq!(
        read(&json!({"kind": "layer", "layer": "y3", "of": "alpha"})).unwrap(),
        Shape::Layer {
            layer: "y3".into(),
            alpha: true,
        }
    );
    assert_eq!(
        read(&json!({"kind": "layer", "layer": "y3", "of": "mask"})).unwrap(),
        Shape::Layer {
            layer: "y3".into(),
            alpha: false,
        }
    );
    assert_eq!(
        read(&json!({"kind": "modify", "by": "smooth", "px": 4})).unwrap(),
        Shape::Modify {
            by: Modify::Smooth,
            px: 4.0,
        }
    );
    for (shape, made) in [
        (json!({"kind": "all"}), Shape::All),
        (json!({"kind": "none"}), Shape::None),
        (json!({"kind": "invert"}), Shape::Invert),
    ] {
        assert_eq!(read(&shape).unwrap(), made, "{shape}");
    }
}

#[test]
fn a_shape_out_of_its_bounds_or_of_another_form_is_refused() {
    let reason = |shape: &Value| read(shape).unwrap_err().data.unwrap()["reason"].clone();
    assert_eq!(
        reason(&json!({"kind": "polygon", "points": [[0, 0], [1, 1]]})),
        "points"
    );
    let many = vec![[0.0, 0.0]; MOST_POINTS + 1];
    assert_eq!(
        reason(&json!({"kind": "polygon", "points": many})),
        "points"
    );
    assert_eq!(
        reason(&json!({"kind": "modify", "by": "expand", "px": -1})),
        "px"
    );
    assert_eq!(
        reason(&json!({"kind": "modify", "by": "contract", "px": 1001})),
        "px"
    );
    for wrong in [
        json!({"kind": "star"}),
        json!({"kind": "rect", "x": 0}),
        json!({"kind": "wand", "x": 0, "y": 0, "tolerance": 256}),
        json!({"kind": "layer", "layer": "y1", "of": "colour"}),
        json!({"kind": "modify", "by": "grow", "px": 1}),
        json!({"kind": "rect", "x": 0, "y": 0, "width": 1, "height": 1, "round": true}),
    ] {
        assert_eq!(reason(&wrong), "shape", "{wrong}");
    }
}

#[test]
fn the_methods_of_selections_are_this_modules() {
    for method in ["photo.select", "photo.selection.copy", "photo.empty"] {
        assert!(is_method(method), "{method}");
    }
    for method in ["photo.selection", "photo.selected", "photo.job"] {
        assert!(!is_method(method), "{method}");
    }
}

#[test]
fn a_rect_of_a_straightened_photo_is_a_polygon_of_the_picture() {
    let picture = (300, 200);
    let rect = [40.0, 30.0, 120.0, 60.0];
    let corners = [[40.0, 30.0], [160.0, 30.0], [160.0, 90.0], [40.0, 90.0]];
    // Not straightened, a rectangle of the output is that rectangle of the picture.
    let plain = placed(picture, &Frame::default());
    assert_eq!(
        shapes::rect(&plain, rect, true),
        raster::rect(300, 200, rect)
    );
    let straightened = placed(
        picture,
        &Frame {
            angle: 10.0,
            ..Frame::default()
        },
    );
    let on_picture: Vec<[f64; 2]> = corners
        .iter()
        .map(|corner| straightened.picture_of_output(*corner))
        .collect();
    // Each corner is where the frame takes it back.
    for (corner, at) in corners.iter().zip(&on_picture) {
        let stored = straightened
            .framing
            .stored_of_output((corner[0], corner[1]));
        assert!(
            (stored.0 - at[0]).abs() < 1e-6 && (stored.1 - at[1]).abs() < 1e-6,
            "{corner:?} is at {at:?}, not {stored:?}"
        );
    }
    // Its sides are turned on the picture: the top corners are not on one row of it.
    assert!((on_picture[0][1] - on_picture[1][1]).abs() > 1.0);
    let made = shapes::rect(&straightened, rect, true);
    assert_eq!(made, raster::polygon(300, 200, &on_picture));
    assert_ne!(made, raster::rect(300, 200, rect));
    // Made hard, every pixel is in or out.
    let hard = shapes::rect(&straightened, rect, false);
    assert!(hard.data.iter().all(|value| matches!(*value, 0 | 255)));
    assert_eq!(hard, shapes::hardened(made));
}

#[test]
fn where_the_legs_stretch_the_picture_a_shape_follows_them_point_by_point() {
    let reshape = Reshape {
        legs: 1.0,
        band: Some([100.0, 300.0]),
        ..Reshape::styled(Style::Natural, 1.0)
    };
    let look = Look {
        layers: vec![
            layer("y1", LayerContent::Reshape(Box::new(reshape))),
            grade_layer(),
        ],
        ..Look::new("Original")
    };
    let placement = Placement::new((200, 400), Dihedral::IDENTITY, &look);
    assert!(placement.legs.is_some());
    // The legs add 12 % of the band, 24 rows, at the bottom of the picture.
    assert_eq!(placement.framing.output, (200, 424));
    let corners = [[20.0, 50.0], [180.0, 50.0], [180.0, 350.0], [20.0, 350.0]];
    assert!(shapes::on_picture(&placement, &corners).len() > corners.len());
    for point in [[30.0, 60.0], [100.0, 250.0], [150.0, 410.0]] {
        let back = placement.output_of_picture(placement.picture_of_output(point));
        assert!(
            (back[0] - point[0]).abs() < 0.01 && (back[1] - point[1]).abs() < 0.01,
            "{point:?} came back at {back:?}"
        );
    }
    // Below the band, the rows of the output are those of the picture moved down by the growth.
    let below = placement.picture_of_output([100.0, 410.0]);
    assert!((below[1] - 386.0).abs() < 0.01, "{below:?}");
}

#[test]
fn add_subtract_and_intersect_lay_a_mask_on_the_selection_as_max_old_less_new_and_min() {
    let size = (100, 40);
    let old = square(size, [0, 0, 60, 40]);
    let new = square(size, [40, 0, 60, 40]);
    let at = |mask: &Option<Plane<u8>>| {
        mask.as_ref().map_or([0; 3], |mask| {
            [mask.at(10, 20), mask.at(50, 20), mask.at(90, 20)]
        })
    };
    let added = shapes::combine_planes(Some(&old), new.clone(), &laid(Combine::Add));
    assert_eq!(at(&added), [255, 255, 255]);
    let taken = shapes::combine_planes(Some(&old), new.clone(), &laid(Combine::Subtract));
    assert_eq!(at(&taken), [255, 0, 0]);
    let both = shapes::combine_planes(Some(&old), new.clone(), &laid(Combine::Intersect));
    assert_eq!(at(&both), [0, 255, 0]);
    let replaced = shapes::combine_planes(Some(&old), new.clone(), &laid(Combine::Replace));
    assert_eq!(replaced.as_ref(), Some(&new));
    // With no selection, adding is the mask, and taking away or keeping what both hold leaves
    // nothing.
    assert_eq!(
        shapes::combine_planes(None, new.clone(), &laid(Combine::Add)).as_ref(),
        Some(&new)
    );
    assert_eq!(
        shapes::combine_planes(None, new.clone(), &laid(Combine::Subtract)),
        None
    );
    assert_eq!(
        shapes::combine_planes(None, new.clone(), &laid(Combine::Intersect)),
        None
    );
    // Taking all of it away leaves no selection, not an empty one.
    assert_eq!(
        shapes::combine_planes(Some(&old), old.clone(), &laid(Combine::Subtract)),
        None
    );
    // Feathered first, the mask's edge is soft where it meets the selection's.
    let soft = Options {
        feather: 8.0,
        ..laid(Combine::Replace)
    };
    let feathered = shapes::combine_planes(None, new, &soft).unwrap();
    assert!((1..255).contains(&feathered.at(40, 20)));
}

#[test]
fn a_mask_combined_with_the_selection_is_written_with_only_the_tiles_that_are_not_0() {
    let store = Store::in_memory();
    let size = (600, 300);
    let old = square(size, [0, 0, 300, 300]);
    let selection = write_mask(&store, &old, true).unwrap();
    let new = square(size, [200, 0, 100, 100]);
    let hash = combined(
        &store,
        Some(&selection),
        &new,
        &laid(Combine::Subtract),
        true,
    )
    .unwrap()
    .unwrap();
    let mask = read_mask(&store, &hash, size).unwrap();
    assert_eq!(
        [
            mask.at(100, 50),
            mask.at(250, 50),
            mask.at(250, 200),
            mask.at(400, 50)
        ],
        [255, 0, 255, 0]
    );
    // Of the 3 × 2 tiles of the set, the third column is all 0, and left out.
    let set = store.set(&digest_of(&hash).unwrap()).unwrap();
    let columns: Vec<u32> = set.tiles.iter().map(|placed| placed.0).collect();
    assert!(columns.iter().all(|column| *column < 2), "{columns:?}");
    assert_eq!(
        (set.format, set.width, set.height, set.cell),
        (Format::R8, 600, 300, 1)
    );
    // The same mask in place of the selection is the same set; nothing is no selection.
    assert_eq!(
        combined(&store, None, &old, &Options::default(), true).unwrap(),
        Some(selection.clone())
    );
    assert_eq!(
        combined(
            &store,
            Some(&selection),
            &old,
            &laid(Combine::Subtract),
            true
        )
        .unwrap(),
        None
    );
    // Staged, the set is under a provisional hash, and nothing of it is on the disk.
    let staged = combined(&store, None, &new, &Options::default(), false)
        .unwrap()
        .unwrap();
    assert!(digest_of(&staged).unwrap().is_provisional());
    assert!(store.staging());
}

#[test]
fn expand_contract_feather_and_smooth_reach_as_far_as_asked() {
    let size = (100, 100);
    let mask = square(size, [30, 30, 40, 40]);
    assert_eq!(
        raster::bounds(&shapes::modified(&mask, Modify::Expand, 10.0)),
        Some([20, 20, 60, 60])
    );
    assert_eq!(
        raster::bounds(&shapes::modified(&mask, Modify::Contract, 10.0)),
        Some([40, 40, 20, 20])
    );
    let feathered = shapes::modified(&mask, Modify::Feather, 10.0);
    assert_eq!(feathered.at(50, 50), 255);
    assert!(
        (100..=156).contains(&feathered.at(30, 50)),
        "{}",
        feathered.at(30, 50)
    );
    assert_eq!(feathered.at(10, 50), 0);
    // Smoothing closes a hole of a pixel, and its edge stays a ramp of a pixel or so.
    let mut holed = mask.clone();
    *holed.at_mut(50, 50) = 0;
    let smoothed = shapes::modified(&holed, Modify::Smooth, 6.0);
    assert_eq!(smoothed.at(50, 50), 255);
    let between = (0..100)
        .filter(|x| (1..255).contains(&smoothed.at(*x, 50)))
        .count();
    assert!(
        between <= 4,
        "{between} pixels of a row are between in and out"
    );
    assert_eq!([smoothed.at(10, 50), smoothed.at(40, 50)], [0, 255]);
}

#[test]
fn the_invert_of_no_selection_is_everything_and_of_a_selection_the_rest() {
    assert_eq!(shapes::inverted(None, (8, 6)), Plane::new(8, 6, 255_u8));
    let mask = square((8, 6), [2, 2, 3, 3]);
    let inverse = shapes::inverted(Some(&mask), (8, 6));
    assert_eq!([inverse.at(0, 0), inverse.at(3, 3)], [255, 0]);
    // The inverse of everything selects nothing: no selection.
    let all = Plane::new(8, 6, 255_u8);
    assert_eq!(
        shapes::selecting(shapes::inverted(Some(&all), (8, 6))),
        None
    );
}

/// A picture of 30 × 10 as the wand compares it: red at its left and at its right, blue between.
fn two_reds() -> Plane<[u8; 4]> {
    let mut colours = Plane::new(30, 10, [200_u8, 30, 30, 255]);
    for y in 0..10 {
        for x in 10..20 {
            *colours.at_mut(x, y) = [20, 30, 200, 255];
        }
    }
    colours
}

#[test]
fn the_wand_floods_what_is_joined_to_the_point_and_where_not_contiguous_all_that_is_like_it() {
    let colours = two_reds();
    let row = |mask: &Plane<u8>| [mask.at(5, 5), mask.at(15, 5), mask.at(25, 5)];
    assert_eq!(
        row(&wand::region(&colours, (2, 2), 32, true, false)),
        [255, 0, 0]
    );
    assert_eq!(
        row(&wand::region(&colours, (2, 2), 32, false, false)),
        [255, 0, 255]
    );
    // Another red is like it within the tolerance, and not without.
    let mut shaded = two_reds();
    *shaded.at_mut(25, 5) = [220, 30, 30, 255];
    assert_eq!(
        wand::region(&shaded, (2, 2), 32, false, false).at(25, 5),
        255
    );
    assert_eq!(wand::region(&shaded, (2, 2), 10, false, false).at(25, 5), 0);
    // What is transparent is not like what is shown.
    *shaded.at_mut(26, 5) = [200, 30, 30, 0];
    assert_eq!(wand::region(&shaded, (2, 2), 32, false, false).at(26, 5), 0);
    // Anti-aliased, its edge is a ramp, and what is well inside it stays whole.
    let soft = wand::region(&colours, (2, 2), 32, true, true);
    assert_eq!(soft.at(4, 5), 255);
    assert!((1..255).contains(&soft.at(9, 5)), "{}", soft.at(9, 5));
}

#[test]
fn what_is_found_in_the_output_is_taken_to_every_pixel_of_the_picture_drawn_there() {
    let found = square((30, 10), [0, 0, 10, 10]);
    let plain = placed((30, 10), &Frame::default());
    assert_eq!(wand::to_picture(&found, &plain, 1.0, false), found);
    // Compared at half its size, a pixel of the output is 2 × 2 of the picture's.
    let half = square((15, 5), [0, 0, 5, 5]);
    assert_eq!(wand::to_picture(&half, &plain, 0.5, false), found);
    // Turned a quarter clockwise, the output is 10 wide and 30 high, and its top rows are the
    // left columns of the picture.
    let turned = placed(
        (30, 10),
        &Frame {
            turns: 1,
            ..Frame::default()
        },
    );
    assert_eq!(turned.framing.output, (10, 30));
    let top = square((10, 30), [0, 0, 10, 10]);
    assert_eq!(wand::to_picture(&top, &turned, 1.0, false), found);
    // A larger photo is compared at a power of 2 that holds it to 64 000 000 pixels.
    assert!((wand::scale_for((8000, 8000)) - 1.0).abs() < f64::EPSILON);
    assert!((wand::scale_for((12000, 9000)) - 0.5).abs() < f64::EPSILON);
}

#[test]
fn the_bounds_of_a_selection_are_said_in_output_pixels_within_the_photo() {
    let mask = square((30, 10), [0, 0, 10, 10]);
    let plain = placed((30, 10), &Frame::default());
    assert_eq!(plain.bounds_on_output(&mask), Some([0, 0, 10, 10]));
    let turned = placed(
        (30, 10),
        &Frame {
            turns: 1,
            ..Frame::default()
        },
    );
    assert_eq!(turned.bounds_on_output(&mask), Some([0, 0, 10, 10]));
    // A pixel (x, y) of the picture is drawn at (10 - y, x) of the turned output.
    let other = square((30, 10), [20, 2, 5, 3]);
    assert_eq!(turned.bounds_on_output(&other), Some([5, 20, 3, 5]));
    // Cropped away, it is off the photo.
    let cropped = placed(
        (30, 10),
        &Frame {
            crop: Some(clavilux_model::Rect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            }),
            ..Frame::default()
        },
    );
    assert_eq!(cropped.bounds_on_output(&other), None);
}

#[test]
fn the_grade_of_a_colour_range_is_one_corrector_holding_the_qualifier() {
    let qualifier = Qualifier {
        mode: QualifierMode::Lum,
        ..Qualifier::default()
    };
    let grade = range::grade_of(&qualifier);
    assert_eq!(grade.nodes.len(), 1);
    assert_eq!(grade.nodes[0].id, range::NODE);
    assert_eq!(
        grade.nodes[0]
            .as_corrector()
            .and_then(|corrector| corrector.qualifier.clone()),
        Some(qualifier)
    );
    assert!(grade.is_complete());
    assert!(grade.links_in_order());
}

#[test]
fn the_range_is_keyed_below_the_grade_layer_without_effects_and_the_project_is_not_changed() {
    let mut project = photos::project(Path::new("C:/photos/none.png"), (60, 40), 0, false);
    let look = project.photos[0].current_mut().unwrap();
    look.layers = vec![
        pixel_layer("y1", hash(1)),
        Layer {
            visible: false,
            ..grade_layer()
        },
        pixel_layer("y2", hash(2)),
    ];
    look.effects = Some(Effects {
        sharpen: Some(SHARPEN_DEFAULT),
        noise: None,
        vignette: None,
        grain: None,
    });
    let keyed = range::keyed(&project, "p1", &Qualifier::default()).unwrap();
    let look = keyed.photos[0].current().unwrap();
    assert_eq!(look.grade, range::grade_of(&Qualifier::default()));
    assert_eq!(look.effects, None);
    let kept: Vec<(&str, bool)> = look
        .layers
        .iter()
        .map(|layer| (layer.id.as_str(), layer.visible))
        .collect();
    assert_eq!(kept, [("y1", true), (layers::GRADE_LAYER, true)]);
    assert_eq!(project.photos[0].current().unwrap().layers.len(), 3);
    let missing = range::keyed(&project, "p9", &Qualifier::default()).unwrap_err();
    assert_eq!(missing.data.unwrap()["reason"], "missing");
}

#[test]
fn the_empty_sets_are_of_the_picture_their_hashes_stable_and_a_reveal_all_mask_has_no_tiles() {
    let store = Store::in_memory();
    let put = |set: &TileSet| store.put_set(set).unwrap();
    let pixels = empty::set_of(Format::Rgba16f, None, None, (600, 400)).unwrap();
    assert_eq!(
        (pixels.width, pixels.height, pixels.cell, pixels.fill),
        (600, 400, 1, 0)
    );
    assert_eq!(
        put(&pixels),
        put(&empty::set_of(Format::Rgba16f, Some(1), Some(0), (600, 400)).unwrap())
    );
    assert_ne!(
        put(&pixels),
        put(&empty::set_of(Format::Rgba16f, None, None, (601, 400)).unwrap())
    );
    let field = empty::set_of(Format::Rg16f, None, None, (600, 401)).unwrap();
    assert_eq!((field.width, field.height, field.cell), (151, 102, 4));
    let freeze = empty::set_of(Format::R8, Some(4), None, (600, 401)).unwrap();
    assert_eq!(
        (freeze.format, freeze.width, freeze.height, freeze.cell),
        (Format::R8, 151, 102, 4)
    );
    let reveal = empty::set_of(Format::R8, None, Some(255), (600, 400)).unwrap();
    assert_eq!((reveal.fill, reveal.cell), (255, 1));
    assert_eq!(reveal.tiles, [] as [Placed; 0]);
    assert_ne!(
        put(&reveal),
        put(&empty::set_of(Format::R8, None, None, (600, 400)).unwrap())
    );
    let reason = |format: Format, cell: Option<u32>, fill: Option<u8>| {
        empty::set_of(format, cell, fill, (10, 10))
            .unwrap_err()
            .data
            .unwrap()["reason"]
            .clone()
    };
    assert_eq!(reason(Format::Rgba16f, Some(4), None), "cell");
    assert_eq!(reason(Format::Rg16f, Some(1), None), "cell");
    assert_eq!(reason(Format::R8, Some(2), None), "cell");
    assert_eq!(reason(Format::Rgba16f, None, Some(255)), "fill");
    assert_eq!(reason(Format::R8, None, Some(128)), "fill");
}

#[test]
fn a_selection_op_is_written_as_the_protocol_writes_it_and_read_as_an_op() {
    let mask = hash(7);
    let op = selection_op("p1", Some(&mask));
    assert_eq!(
        op,
        json!({"op": "set_photo_selection", "photo": "p1", "selection": {"mask": mask.0}})
    );
    let read: Op = serde_json::from_value(op).unwrap();
    assert_eq!(
        read,
        Op::SetPhotoSelection {
            photo: "p1".into(),
            selection: Some(Selection { mask }),
        }
    );
    let none = selection_op("p1", None);
    assert_eq!(none["selection"], Value::Null);
    assert_eq!(
        serde_json::from_value::<Op>(none).unwrap(),
        Op::SetPhotoSelection {
            photo: "p1".into(),
            selection: None,
        }
    );
}

/// The colour of every pixel of the layers of the copies' tests: premultiplied, half opaque.
const COLOUR: [f32; 4] = [0.25, 0.125, 0.0625, 0.5];

/// A set of `rgba16f` of `size`, every pixel [`COLOUR`], stored in `store`; its hash.
fn painted(store: &Store, size: (u32, u32)) -> Hash {
    let plane = Plane::new(size.0, size.1, COLOUR);
    let empty = TileSet::new(Format::Rgba16f, size.0, size.1, 1);
    let set = write_rgba(store, &empty, (0, 0), &plane, true).unwrap();
    hash_of(store.put_set(&set).unwrap())
}

/// The pixels of the set `hash`, `size` of them from its top left.
fn pixels_of(store: &Store, hash: &Hash, size: (u32, u32)) -> Plane<[f32; 4]> {
    let set = store.set(&digest_of(hash).unwrap()).unwrap();
    let whole = Rect {
        x0: 0,
        y0: 0,
        x1: i64::from(size.0),
        y1: i64::from(size.1),
    };
    read_rgba(store, &set, whole, 0).unwrap()
}

#[test]
fn a_copy_takes_what_is_selected_of_a_layer_and_its_cut_leaves_the_rest() {
    let store = Store::in_memory();
    let size = (300, 200);
    let pixels = painted(&store, size);
    let selection = write_mask(&store, &square(size, [100, 50, 100, 100]), true).unwrap();
    let look = Look {
        layers: vec![pixel_layer("y1", pixels.clone()), grade_layer()],
        selection: Some(Selection { mask: selection }),
        ..Look::new("Original")
    };
    let copied = copy::of_layer(&store, &look, "y1", true).unwrap();
    let new = &copied.layer;
    assert_eq!(
        (
            new.id.as_str(),
            new.name.as_str(),
            new.opacity,
            new.visible,
            new.locked
        ),
        ("", "", 1.0, true, false)
    );
    assert_eq!(new.mask, None);
    let LayerContent::Pixel {
        pixels: taken,
        transform,
        retouch,
        generated,
    } = &new.content
    else {
        panic!("a copy is a pixel layer: {:?}", new.content)
    };
    assert_eq!(
        (*transform, *retouch, *generated),
        (Affine::IDENTITY, false, false)
    );
    let taken = pixels_of(&store, taken, size);
    assert_eq!(
        [taken.at(150, 100), taken.at(50, 100), taken.at(250, 20)],
        [COLOUR, [0.0; 4], [0.0; 4]]
    );
    let (cut, content) = copied.cut.clone().unwrap();
    assert_eq!(cut, "y1");
    let LayerContent::Pixel { pixels: left, .. } = &content else {
        panic!("a cut leaves a pixel layer: {content:?}")
    };
    let left = pixels_of(&store, left, size);
    assert_eq!(
        [left.at(150, 100), left.at(50, 100), left.at(250, 20)],
        [[0.0; 4], COLOUR, COLOUR]
    );
    // A copy that is not cut leaves the layer; with no selection, the whole of it is copied.
    assert_eq!(
        copy::of_layer(&store, &look, "y1", false).unwrap().cut,
        None
    );
    let unselected = Look {
        selection: None,
        ..look.clone()
    };
    let whole = copy::of_layer(&store, &unselected, "y1", false).unwrap();
    let LayerContent::Pixel { pixels: all, .. } = &whole.layer.content else {
        panic!("a copy is a pixel layer")
    };
    assert_eq!(all, &pixels);
    // What is not there, not of pixels, locked to be cut, or not selected at all is refused.
    let reason = |look: &Look, id: &str, cut: bool| {
        copy::of_layer(&store, look, id, cut)
            .err()
            .and_then(|fault| fault.data)
            .map(|data| data["reason"].clone())
    };
    assert_eq!(reason(&look, "y9", false), Some(json!("missing")));
    assert_eq!(
        reason(&look, layers::GRADE_LAYER, false),
        Some(json!("layer"))
    );
    let locked = Look {
        layers: vec![
            Layer {
                locked: true,
                ..pixel_layer("y1", pixels.clone())
            },
            grade_layer(),
        ],
        ..look.clone()
    };
    assert_eq!(reason(&locked, "y1", true), Some(json!("layer_locked")));
    assert_eq!(reason(&locked, "y1", false), None);
    let elsewhere = Look {
        selection: Some(Selection {
            mask: write_mask(&store, &square((600, 400), [400, 300, 50, 50]), true).unwrap(),
        }),
        ..look
    };
    assert_eq!(reason(&elsewhere, "y1", false), Some(json!("empty_layer")));
    assert_eq!(reason(&elsewhere, "y1", true), Some(json!("empty_layer")));
}

#[test]
fn a_cut_is_one_step_and_an_undo_puts_the_pixels_back() {
    let store = Store::in_memory();
    let size = (60, 40);
    let pixels = painted(&store, size);
    let project = photos::project(Path::new("C:/photos/none.png"), size, 0, false);
    let mut history = History::new(project);
    let add = json!({"op": "add_layer", "photo": "p1", "layer": pixel_layer("", pixels.clone())});
    history
        .apply(vec![serde_json::from_value(add).unwrap()], "desktop")
        .unwrap();
    let id = history.project().photos[0]
        .current()
        .unwrap()
        .layers
        .iter()
        .find(|layer| matches!(layer.content, LayerContent::Pixel { .. }))
        .unwrap()
        .id
        .clone();
    let selection = write_mask(&store, &square(size, [0, 0, 30, 40]), true).unwrap();
    history
        .apply(
            vec![serde_json::from_value(selection_op("p1", Some(&selection))).unwrap()],
            "desktop",
        )
        .unwrap();
    let before = history.project().clone();
    let look = before.photos[0].current().unwrap();
    let (cut, content) = copy::of_layer(&store, look, &id, true)
        .unwrap()
        .cut
        .unwrap();
    let op = copy::cut_op("p1", &cut, &content);
    history
        .apply(vec![serde_json::from_value(op).unwrap()], "desktop")
        .unwrap();
    let after = history.project().photos[0].current().unwrap();
    let changed = after.layers.iter().find(|layer| layer.id == id).unwrap();
    assert_eq!(changed.content, content);
    // One undo takes the whole cut back, and only it.
    history.undo("desktop").unwrap().unwrap();
    assert_eq!(*history.project(), before);
}

#[test]
fn selected_without_persisting_stages_the_mask_and_applies_nothing() {
    let Some(gpu) = clavilux_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grey.png");
    photos::png(&path, 60, 40, |_, _| [128, 128, 128]);
    let project = photos::project(&path, (60, 40), 0, false);
    let mut drawer = photos::drawer(gpu, dir.path());
    let store = Store::in_memory();
    let shape = Shape::Rect([10.0, 10.0, 20.0, 10.0]);
    let staged = selected(
        &store,
        &mut drawer,
        &project,
        "p1",
        &shape,
        &Options::default(),
        false,
    )
    .unwrap()
    .unwrap();
    assert!(digest_of(&staged).unwrap().is_provisional());
    assert!(store.staging());
    assert_eq!(project.photos[0].current().unwrap().selection, None);
    let mask = read_mask(&store, &staged, (60, 40)).unwrap();
    assert_eq!(
        [mask.at(15, 15), mask.at(5, 5), mask.at(35, 15)],
        [255, 0, 0]
    );
    // Persisted, the same mask is stored under its own hash.
    let stored = selected(
        &store,
        &mut drawer,
        &project,
        "p1",
        &shape,
        &Options::default(),
        true,
    )
    .unwrap()
    .unwrap();
    assert!(!digest_of(&stored).unwrap().is_provisional());
    assert_eq!(read_mask(&store, &stored, (60, 40)).unwrap(), mask);
    // What selects nothing is no selection; the point of the output is that of the picture.
    assert_eq!(
        selected(
            &store,
            &mut drawer,
            &project,
            "p1",
            &Shape::None,
            &Options::default(),
            false
        )
        .unwrap(),
        None
    );
    assert_eq!(
        picture_of_output(&project, &drawer, "p1", [12.5, 7.25]).unwrap(),
        [12.5, 7.25]
    );
}

#[test]
fn a_wand_click_on_a_photo_of_two_like_regions_selects_one_or_both() {
    let Some(gpu) = clavilux_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two.png");
    photos::png(&path, 64, 32, |x, _| {
        if (20..28).contains(&x) {
            [20, 30, 200]
        } else {
            [200, 30, 30]
        }
    });
    let project = photos::project(&path, (64, 32), 0, false);
    let mut drawer = photos::drawer(gpu, dir.path());
    let store = Store::in_memory();
    let hard = Options {
        antialias: false,
        ..Options::default()
    };
    for (contiguous, right) in [(true, 0), (false, 255)] {
        let wand = Shape::Wand {
            at: [5.0, 5.0],
            tolerance: TOLERANCE,
            contiguous,
            all_layers: true,
            layer: None,
        };
        let hash = selected(&store, &mut drawer, &project, "p1", &wand, &hard, true)
            .unwrap()
            .unwrap();
        let mask = read_mask(&store, &hash, (64, 32)).unwrap();
        assert_eq!(
            [mask.at(10, 16), mask.at(24, 16), mask.at(40, 16)],
            [255, 0, right],
            "contiguous {contiguous}"
        );
    }
    // A click off the photo finds nothing.
    let off = Shape::Wand {
        at: [-5.0, 5.0],
        tolerance: TOLERANCE,
        contiguous: true,
        all_layers: true,
        layer: None,
    };
    assert_eq!(
        selected(&store, &mut drawer, &project, "p1", &off, &hard, true).unwrap(),
        None
    );
}

#[test]
fn the_range_of_a_qualifier_on_a_gradient_selects_the_greys_that_it_keys() {
    let Some(gpu) = clavilux_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.png");
    photos::png(&path, 101, 8, |x, _| {
        let grey = u8::try_from(x * 255 / 100).unwrap();
        [grey, grey, grey]
    });
    let project = photos::project(&path, (101, 8), 0, false);
    let mut drawer = photos::drawer(gpu, dir.path());
    let store = Store::in_memory();
    let qualifier = Qualifier {
        mode: QualifierMode::Lum,
        lum: Band {
            low: Param::Fixed(40.0),
            high: Param::Fixed(60.0),
            ..Band::default()
        },
        ..Qualifier::default()
    };
    let hash = selected(
        &store,
        &mut drawer,
        &project,
        "p1",
        &Shape::Range(qualifier),
        &Options::default(),
        true,
    )
    .unwrap()
    .unwrap();
    let mask = read_mask(&store, &hash, (101, 8)).unwrap();
    assert!(mask.at(50, 4) >= 200, "{}", mask.at(50, 4));
    assert!(
        mask.at(10, 4) <= 50 && mask.at(90, 4) <= 50,
        "{} {}",
        mask.at(10, 4),
        mask.at(90, 4)
    );
}
