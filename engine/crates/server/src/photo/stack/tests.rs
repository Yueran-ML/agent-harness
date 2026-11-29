//! The stack held to the spec on the processor (§6.2–§6.7, §6.10), with no card: the blends are
//! the maths of the composite modes, a mask of 0 and a hidden layer leave what is below them, what
//! cannot be read is told, and read again only once it is let go of, a mask of an analysis can be
//! read only as the layers read one, how far a warp reaches is remembered each time that its field
//! is used, and left as it is by a reshape layer that does not fit, a warp is lessened by its
//! opacity and its mask, a move by whole pixels lands exactly, smoothing of no strength changes
//! nothing, an adjustment of no node is left out, a part of the stack drawn alone is that part of
//! the whole, a mask of the picture's size has no seam at its right edge at a coarse level, the
//! legs stretch what is below the grade layer alike and grow the picture, and a picture for a
//! model is upright with an affine back to the picture. With a card alone, for its drawer: a part
//! that flatten writes holds what its warps take from beyond it.
//!
//! The bounds that are guesses until the tests are run, in one place:
//!
//! | bound | what | why |
//! |---|---|---|
//! | `1e-3` | a warped ramp against its formula | Catmull–Rom gives a ramp back but for rounding |
//! | `4e-3` | a part of the stack against the whole | the tolerance of the tiles of photos |
//! | `0.99`, `0.01` | the band of the legs, white and black | half floats about the band's ends |
//! | `1e-6` | a blend against its formula | `f32` arithmetic in another order |

use std::sync::Arc;

use columbina_compose::grade::layout;
use columbina_compose::grade::maths::{self, Constants};
use columbina_compose::scopes::REC2020_LUMA;
use columbina_compose::{ColorOp, Part, Stage, Transform};
use columbina_media::{photo, NativePicture};
use columbina_model::beauty::{Beauty, Reshape, Style};
use columbina_model::grade::{Composite, Grade, Kind, Link, Node};
use columbina_model::layers::{Affine, Hash, Layer, LayerContent, Mask, Smooth};
use columbina_model::Look;
use columbina_pixels::{
    write_field, write_r8, write_rgba, Digest, Format, Plane, Rect, Store, Tile, TileSet,
};

use super::cache::{self, StackCache};
use super::compose::{self, Doing, Place, Run};
use super::reshape::ReshapeField;
use super::{canvas_size, composite_complete, layer_of, legs, Above, Shape, StackParts, Zone};
use crate::photo::geometry::{Dihedral, Placed};
use crate::rpc::Fault;

/// What the tests' stacks read with: no drawer. An adjustment layer doubles the colours below it,
/// and is counted.
#[derive(Default)]
struct Bare {
    adjusted: usize,
}

impl Doing for Bare {
    fn adjust(
        &mut self,
        _layer: &str,
        _grade: &Grade,
        c: &Plane<[f32; 4]>,
        _place: Place,
        _shape: Shape,
    ) -> Result<Option<Plane<[f32; 4]>>, Fault> {
        self.adjusted += 1;
        Ok(Some(Plane {
            width: c.width,
            height: c.height,
            data: c
                .data
                .iter()
                .map(|pixel| [pixel[0] * 2.0, pixel[1] * 2.0, pixel[2] * 2.0, pixel[3]])
                .collect(),
        }))
    }

    fn beauty(
        &mut self,
        _beauty: &Beauty,
        _c: &mut Plane<[f32; 4]>,
        _place: Place,
        _missing: &mut bool,
    ) -> Result<bool, Fault> {
        Ok(false)
    }

    fn reshape(&mut self, _reshape: &Reshape) -> Result<Option<Arc<ReshapeField>>, Fault> {
        Ok(None)
    }

    fn picture_key(&mut self) -> Option<String> {
        None
    }
}

/// A layer `id` of `content`, opaque, Normal, shown, with no mask.
fn layer(id: &str, content: LayerContent) -> Layer {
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

/// The grade layer.
fn grade_layer() -> Layer {
    layer(columbina_model::layers::GRADE_LAYER, LayerContent::Grade)
}

/// The set of `plane` (cell 1) put in `store`, by its hash.
fn pixels_of(store: &Store, plane: &Plane<[f32; 4]>) -> Hash {
    let base = TileSet::new(Format::Rgba16f, plane.width, plane.height, 1);
    let set = write_rgba(store, &base, (0, 0), plane, true).unwrap();
    Hash(store.put_set(&set).unwrap().hex())
}

/// The mask of `plane` (cell 1) put in `store`, by its hash.
fn mask_of(store: &Store, plane: &Plane<u8>) -> Hash {
    let base = TileSet::new(Format::R8, plane.width, plane.height, 1);
    let set = write_r8(store, &base, (0, 0), plane, true).unwrap();
    Hash(store.put_set(&set).unwrap().hex())
}

/// The field of `plane` (corners of cells of 4) put in `store`, by its hash.
fn field_of(store: &Store, plane: &Plane<[f32; 2]>) -> Hash {
    let base = TileSet::new(Format::Rg16f, plane.width, plane.height, 4);
    let set = write_field(store, &base, (0, 0), plane, true).unwrap();
    Hash(store.put_set(&set).unwrap().hex())
}

/// A pixel layer `id` of the set `pixels`, placed by `transform`.
fn pixel_layer(id: &str, pixels: Hash, transform: Affine) -> Layer {
    layer(
        id,
        LayerContent::Pixel {
            pixels,
            transform,
            retouch: false,
            generated: false,
        },
    )
}

/// The whole of a picture of `width` × `height` at level 0.
fn whole(width: u32, height: u32) -> Place {
    Place {
        rect: Rect {
            x0: 0,
            y0: 0,
            x1: i64::from(width),
            y1: i64::from(height),
        },
        level: 0,
    }
}

/// The picture of `width` × `height` pixels of the tests, upright as it is stored.
fn shape(width: u32, height: u32) -> Shape {
    Shape {
        picture: (width, height),
        upright: Dihedral::IDENTITY,
    }
}

/// `layers` done to `c` over `place` of a picture of `picture` pixels, read from `store`; and
/// whether something could not be read.
fn done(
    store: &Store,
    doing: &mut Bare,
    layers: &[&Layer],
    c: Plane<[f32; 4]>,
    place: Place,
) -> (Plane<[f32; 4]>, bool) {
    let mut cache = StackCache::default();
    let (width, height) = super::cache::size_of(place.rect);
    let picture = (width << place.level, height << place.level);
    let mut run = Run::new(store, &mut cache, shape(picture.0, picture.1));
    let made = compose::layers(&mut run, doing, layers, c, place).unwrap();
    (made, run.missing)
}

/// An opaque picture whose red is its column and whose green is its row, in 256ths (each a half
/// float exactly).
#[allow(clippy::cast_precision_loss, reason = "a few hundred")]
fn ramp(width: u32, height: u32) -> Plane<[f32; 4]> {
    let mut plane = Plane::new(width, height, [0.0_f32; 4]);
    for y in 0..height {
        for x in 0..width {
            *plane.at_mut(x, y) = [x as f32 / 256.0, y as f32 / 256.0, 0.5, 1.0];
        }
    }
    plane
}

/// An opaque picture whose red is its column, as it is.
#[allow(clippy::cast_precision_loss, reason = "a few dozen")]
fn across(width: u32, height: u32) -> Plane<[f32; 4]> {
    let mut plane = Plane::new(width, height, [0.0_f32; 4]);
    for y in 0..height {
        for x in 0..width {
            *plane.at_mut(x, y) = [x as f32, 0.0, 0.0, 1.0];
        }
    }
    plane
}

/// The largest difference of any channel of two pictures.
fn worst(a: &Plane<[f32; 4]>, b: &Plane<[f32; 4]>) -> f32 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    a.data
        .iter()
        .zip(&b.data)
        .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs()))
        .fold(0.0, f32::max)
}

#[test]
fn a_normal_layer_over_an_opaque_picture_is_the_formula_of_the_spec() {
    let below = [0.2, 0.4, 0.6, 1.0];
    // Premultiplied: a straight colour of 0.6, 0.2 and 0.1 at half its alpha.
    let over = [0.3, 0.1, 0.05, 0.5];
    for share in [0.0_f32, 0.25, 1.0] {
        let got = compose::laid(below, over, share, 0);
        let alpha = over[3] * share;
        let straight = [over[0] / over[3], over[1] / over[3], over[2] / over[3]];
        for (channel, value) in got.iter().take(3).enumerate() {
            let wanted = alpha * straight[channel] + (1.0 - alpha) * below[channel];
            assert!((value - wanted).abs() < 1e-6, "{share}: {got:?}");
        }
        assert!(
            (got[3] - 1.0).abs() < 1e-6,
            "an opaque picture stays opaque"
        );
    }
}

#[test]
fn each_of_the_27_blends_of_opaque_layers_is_the_maths_of_the_composite_modes() {
    let constants = Constants {
        luma: REC2020_LUMA,
        s_curve: false,
    };
    let samples = [
        ([0.2, 0.5, 0.8], [0.7, 0.3, 0.1]),
        ([0.9, 0.9, 0.9], [0.05, 0.6, 0.4]),
        ([0.0, 0.25, 1.0], [1.0, 0.5, 0.0]),
    ];
    for mode in 0..27 {
        for (below, over) in samples {
            let got = compose::laid(
                [below[0], below[1], below[2], 1.0],
                [over[0], over[1], over[2], 1.0],
                1.0,
                mode,
            );
            let wanted = maths::composite(&constants, mode, below, over);
            for (value, wanted) in got.iter().zip(wanted) {
                assert!((value - wanted).abs() < 1e-6, "mode {mode}: {got:?}");
            }
            assert!((got[3] - 1.0).abs() < 1e-6);
        }
    }
    // The numbers are those of the model's modes.
    assert_eq!(layout::composite(Composite::Normal), 0);
    assert_eq!(layout::composite(Composite::VividLight), 26);
}

#[test]
fn a_layer_whose_mask_is_0_or_that_is_hidden_leaves_what_is_below_it() {
    let store = Store::in_memory();
    let (width, height) = (40, 30);
    let below = ramp(width, height);
    let red = pixels_of(&store, &Plane::new(width, height, [1.0, 0.0, 0.0, 1.0]));
    let none = mask_of(&store, &Plane::new(width, height, 0_u8));
    let mut masked = pixel_layer("y1", red.clone(), Affine::IDENTITY);
    masked.mask = Some(Mask {
        pixels: none,
        enabled: true,
    });
    let place = whole(width, height);
    let (made, missing) = done(
        &store,
        &mut Bare::default(),
        &[&masked],
        below.clone(),
        place,
    );
    assert_eq!(made, below);
    assert!(!missing);
    // Its mask not enabled: the layer as if it had none.
    masked.mask.as_mut().unwrap().enabled = false;
    let (made, _) = done(
        &store,
        &mut Bare::default(),
        &[&masked],
        below.clone(),
        place,
    );
    assert_eq!(made.at(5, 5), [1.0, 0.0, 0.0, 1.0]);
    // Hidden: not among the layers below the grade layer that are drawn.
    let mut hidden = pixel_layer("y2", red, Affine::IDENTITY);
    hidden.visible = false;
    let look = Look {
        layers: vec![hidden, grade_layer()],
        ..Look::new("Version 1")
    };
    assert_eq!(super::below(&look), [] as [&Layer; 0]);
}

#[test]
fn a_set_that_is_not_there_is_drawn_as_nothing_and_told() {
    let store = Store::in_memory();
    let (width, height) = (16, 16);
    let below = ramp(width, height);
    let gone = Hash("ab".repeat(32));
    let missing_layer = pixel_layer("y1", gone, Affine::IDENTITY);
    let (made, missing) = done(
        &store,
        &mut Bare::default(),
        &[&missing_layer],
        below.clone(),
        whole(width, height),
    );
    assert_eq!(made, below);
    assert!(missing);
}

#[test]
fn a_field_of_a_tile_of_another_kind_moves_nothing_and_is_told() {
    let store = Store::in_memory();
    let (width, height) = (16, 16);
    let below = ramp(width, height);
    let tile = store.put_tile(&Tile::filled(Format::R8, 7)).unwrap();
    let set = TileSet::over_picture(Format::Rg16f, (width, height), 4).with([(0, 0, Some(tile))]);
    let warp = layer(
        "y1",
        LayerContent::Liquify {
            field: Hash(store.put_set(&set).unwrap().hex()),
            freeze: None,
        },
    );
    let (made, missing) = done(
        &store,
        &mut Bare::default(),
        &[&warp],
        below.clone(),
        whole(width, height),
    );
    assert_eq!(made, below);
    assert!(missing);
}

#[test]
fn what_was_not_there_is_read_again_only_once_it_is_let_go_of() {
    let (store, elsewhere) = (Store::in_memory(), Store::in_memory());
    let (width, height) = (64, 16);
    let below = across(width, height);
    // A field that shows at each pixel what is 8 pixels to its right, whose tile comes later.
    let base = TileSet::over_picture(Format::Rg16f, (width, height), 4);
    let right = Plane::new(base.width, base.height, [8.0_f32, 0.0]);
    let set = write_field(&elsewhere, &base, (0, 0), &right, true).unwrap();
    let tile = elsewhere.tile(&set.tiles[0].2).unwrap();
    let warp = layer(
        "y1",
        LayerContent::Liquify {
            field: Hash(store.stage_set(set).hex()),
            freeze: None,
        },
    );
    // The column that column 4 shows, and whether something could not be read.
    let drawn = |cache: &mut StackCache| {
        let mut run = Run::new(&store, cache, shape(width, height));
        let (mut doing, place) = (Bare::default(), whole(width, height));
        let made = compose::layers(&mut run, &mut doing, &[&warp], below.clone(), place).unwrap();
        (made.at(4, 8)[0].round(), run.missing)
    };
    // The key that an analysis names, which comes later too, and whether it could not be read.
    let json = br#"{"key":"a picture"}"#;
    let analysis = Hash(Digest::of(json).hex());
    let key = |cache: &mut StackCache| {
        let mut missing = false;
        let key = cache.analysis_key(&store, &analysis, &mut missing);
        (key, missing)
    };
    let mut cache = StackCache::default();
    assert_eq!(drawn(&mut cache), (4.0, true));
    assert_eq!(key(&mut cache), (None, true));
    store.put_tile(&tile).unwrap();
    store.put_analysis(json).unwrap();
    assert_eq!(drawn(&mut cache), (4.0, true));
    assert_eq!(key(&mut cache), (None, true));
    cache.forget_lost();
    assert_eq!(drawn(&mut cache), (12.0, false));
    assert_eq!(key(&mut cache), (Some("a picture".to_owned()), false));
}

#[test]
fn a_mask_of_an_analysis_can_be_read_only_as_the_layers_read_one() {
    let store = Store::in_memory();
    let mask = TileSet::over_picture(Format::R8, (16, 16), 4);
    let of = |tile: Digest| mask.with([(0, 0, Some(tile))]);
    let readable = |set: TileSet| cache::readable(&store, &Hash(store.stage_set(set).hex()));
    let tile = store.put_tile(&Tile::filled(Format::R8, 7)).unwrap();
    assert!(readable(mask.clone()));
    assert!(readable(of(tile)));
    // Of another format, of pixels, and of a tile of another format or that is not there.
    let other = store.put_tile(&Tile::zeroed(Format::Rg16f)).unwrap();
    for set in [
        TileSet::over_picture(Format::Rg16f, (16, 16), 4),
        TileSet::over_picture(Format::R8, (16, 16), 1),
        of(other),
        of(Digest::of(b"no tile")),
    ] {
        assert!(!readable(set.clone()), "{set:?}");
    }
    assert!(!cache::readable(&store, &Hash("ab".repeat(32))));
}

#[test]
fn how_far_a_field_reaches_is_remembered_each_time_that_it_is_used() {
    let store = Store::in_memory();
    let field = field_of(&store, &Plane::new(5, 5, [31.0_f32, 0.0]));
    let key = cache::field_key(&field);
    let (mut kept, mut missing) = (StackCache::default(), false);
    // As it is read and as it is kept, each after a drawer that lacked its tile.
    for _ in 0..2 {
        cache::remember_reach(&key, 0.0);
        assert!(kept.field(&store, &field, &mut missing).is_some());
        assert_eq!(cache::known_reach(&key), Some(31.0));
    }
    assert!(!missing);
}

#[test]
fn a_reshape_layer_that_does_not_fit_leaves_how_far_it_is_known_to_reach() {
    let store = Store::in_memory();
    let (width, height) = (16, 16);
    let below = ramp(width, height);
    // Of an analysis that is not there, and of one of another picture.
    let another = store.put_analysis(br#"{"key":"another"}"#).unwrap();
    for (analysis, unread) in [("56".repeat(32), true), (another.hex(), false)] {
        let reshape = Reshape {
            analysis: Some(Hash(analysis)),
            ..Reshape::styled(Style::Natural, 0.37)
        };
        let key = cache::reshape_key(&reshape);
        let warp = layer("y1", LayerContent::Reshape(Box::new(reshape)));
        // Not known; and then as another drawer, or a draw of another version, found it.
        for known in [None, Some(40.0)] {
            if let Some(reach) = known {
                cache::remember_reach(&key, reach);
            }
            let (made, missing) = done(
                &store,
                &mut Bare::default(),
                &[&warp],
                below.clone(),
                whole(width, height),
            );
            assert_eq!(made, below);
            assert_eq!(missing, unread);
            assert_eq!(cache::known_reach(&key), known);
        }
    }
}

#[test]
fn a_part_that_flatten_writes_holds_what_its_warps_take_from_beyond_it() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    let (width, height) = (160, 20);
    crate::photo::tests::png(&path, width, height, |x, _| {
        [u8::try_from(x).unwrap(), 90, 160]
    });
    // A field that shows at each pixel what is 37 pixels to its right: further than a field that
    // was never read is taken to reach in a picture as small.
    let store = Store::in_memory();
    let corners = (width.div_ceil(4) + 1, height.div_ceil(4) + 1);
    let field = field_of(&store, &Plane::new(corners.0, corners.1, [37.0_f32, 0.0]));
    let key = cache::field_key(&field);
    let warp = LayerContent::Liquify {
        field,
        freeze: None,
    };
    let mut project = crate::photo::tests::project(&path, (width, height), 0, false);
    project.photos[0].current_mut().unwrap().layers = vec![layer("y1", warp), grade_layer()];
    let mut drawer = crate::photo::tests::drawer(gpu, dir.path());
    let mut parts = StackParts {
        store: &store,
        drawer: &mut drawer,
        project: &project,
        photo: "p1",
        look: project.photos[0].current().unwrap(),
    };
    let all = whole(width, height).rect;
    let left = Rect { x1: 80, ..all };
    let plain = composite_complete(&mut parts, 0, all, 0).unwrap();
    // Never read; and then kept by the drawer, after another drawer that lacked its tile.
    assert_eq!(cache::known_reach(&key), None);
    for _ in 0..2 {
        let part = composite_complete(&mut parts, 1, left, 0).unwrap();
        for x in [0, 40, 79] {
            let (got, wanted) = (part.at(x, 10)[0], plain.at(x + 37, 10)[0]);
            assert!((got - wanted).abs() < 4e-3, "at {x}: {got}, not {wanted}");
        }
        cache::remember_reach(&key, 0.0);
    }
}

#[test]
#[allow(clippy::cast_precision_loss, reason = "columns of a few dozen")]
fn a_warp_of_opacity_0_leaves_what_is_below_it_and_one_of_half_a_mask_moves_it_half_as_far() {
    let store = Store::in_memory();
    let (width, height) = (64, 16);
    let below = across(width, height);
    // A field that shows at each pixel what is 8 pixels to its right.
    let corners = (width.div_ceil(4) + 1, height.div_ceil(4) + 1);
    let field = field_of(&store, &Plane::new(corners.0, corners.1, [8.0_f32, 0.0]));
    let mut warp = layer(
        "y1",
        LayerContent::Liquify {
            field,
            freeze: None,
        },
    );
    warp.opacity = 0.0;
    let place = whole(width, height);
    let (made, _) = done(&store, &mut Bare::default(), &[&warp], below.clone(), place);
    assert_eq!(made, below);
    // At full opacity, 8 pixels; at half, 4.
    for (opacity, by) in [(1.0, 8.0_f32), (0.5, 4.0)] {
        warp.opacity = opacity;
        let (made, _) = done(&store, &mut Bare::default(), &[&warp], below.clone(), place);
        for x in 4..40 {
            let got = made.at(x, 8)[0];
            assert!(
                (got - (x as f32 + by)).abs() < 1e-3,
                "{opacity} at {x}: {got}"
            );
        }
    }
    // A mask of half (128 of 255) moves them as far as its share of the displacement.
    warp.opacity = 1.0;
    warp.mask = Some(Mask {
        pixels: mask_of(&store, &Plane::new(width, height, 128_u8)),
        enabled: true,
    });
    let (made, _) = done(&store, &mut Bare::default(), &[&warp], below, place);
    let by = 8.0 * 128.0 / 255.0;
    for x in 4..40 {
        let got = made.at(x, 8)[0];
        assert!((got - (x as f32 + by)).abs() < 1e-3, "masked at {x}: {got}");
    }
}

#[test]
fn a_pixel_layer_moved_by_whole_pixels_lands_exactly_where_it_is_moved() {
    let store = Store::in_memory();
    let (width, height) = (300, 40);
    let content = ramp(20, 10);
    let moved = pixel_layer(
        "y1",
        pixels_of(&store, &content),
        Affine([1.0, 0.0, 0.0, 1.0, 37.0, 12.0]),
    );
    let black = Plane::new(width, height, [0.0, 0.0, 0.0, 1.0]);
    let (made, missing) = done(
        &store,
        &mut Bare::default(),
        &[&moved],
        black,
        whole(width, height),
    );
    assert!(!missing);
    for y in 0..10 {
        for x in 0..20 {
            assert_eq!(made.at(x + 37, y + 12), content.at(x, y), "at {x}, {y}");
        }
    }
    assert_eq!(made.at(36, 12), [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(made.at(57, 12), [0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn a_pixel_layer_over_a_base_is_the_blend_of_each_of_its_pixels_at_its_opacity() {
    let store = Store::in_memory();
    let (width, height) = (24, 12);
    let base = ramp(width, height);
    // A half transparent picture, premultiplied, of values a half float holds exactly.
    let mut top = Plane::new(width, height, [0.0_f32; 4]);
    for y in 0..height {
        for x in 0..width {
            let alpha = if (x + y) % 2 == 0 { 0.5 } else { 1.0 };
            *top.at_mut(x, y) = [0.25 * alpha, 0.75 * alpha, 0.5 * alpha, alpha];
        }
    }
    let mut over = pixel_layer("y1", pixels_of(&store, &top), Affine::IDENTITY);
    over.opacity = 0.75;
    over.blend = Composite::Multiply;
    let (made, _) = done(
        &store,
        &mut Bare::default(),
        &[&over],
        base.clone(),
        whole(width, height),
    );
    let multiply = layout::composite(Composite::Multiply);
    for y in 0..height {
        for x in 0..width {
            let wanted = compose::laid(base.at(x, y), top.at(x, y), 0.75, multiply);
            assert_eq!(made.at(x, y), wanted, "at {x}, {y}");
        }
    }
}

#[test]
fn a_smoothing_layer_of_no_strength_that_keeps_all_its_texture_leaves_the_picture_as_it_is() {
    let store = Store::in_memory();
    let (width, height) = (48, 32);
    let below = ramp(width, height);
    let smooth = layer(
        "y1",
        LayerContent::Smooth(Smooth {
            strength: 0.0,
            texture: 1.0,
            radius: 12.0,
        }),
    );
    let (made, _) = done(
        &store,
        &mut Bare::default(),
        &[&smooth],
        below.clone(),
        whole(width, height),
    );
    assert_eq!(made, below);
}

/// A grade of one corrector that changes nothing of its own: what makes an adjustment layer more
/// than nothing.
fn one_node() -> Grade {
    Grade {
        nodes: vec![Node::new("n1", Kind::Corrector)],
        links: vec![Link::rgb("source", "n1"), Link::rgb("n1", "output")],
    }
}

#[test]
fn an_adjustment_of_no_node_is_left_out_and_one_is_done_where_its_mask_lets_it() {
    let store = Store::in_memory();
    let (width, height) = (20, 10);
    let below = ramp(width, height);
    let empty = layer(
        "y1",
        LayerContent::Adjust {
            grade: Grade::default(),
        },
    );
    let mut doing = Bare::default();
    let (made, _) = done(
        &store,
        &mut doing,
        &[&empty],
        below.clone(),
        whole(width, height),
    );
    assert_eq!(made, below);
    assert_eq!(doing.adjusted, 0, "a grade of no node is not drawn");
    // One that doubles the colours, masked to the left half: the right half as it was.
    let mut half = Plane::new(width, height, 0_u8);
    for y in 0..height {
        for x in 0..width / 2 {
            *half.at_mut(x, y) = 255;
        }
    }
    let mut adjust = layer("y2", LayerContent::Adjust { grade: one_node() });
    adjust.mask = Some(Mask {
        pixels: mask_of(&store, &half),
        enabled: true,
    });
    let (made, _) = done(
        &store,
        &mut doing,
        &[&adjust],
        below.clone(),
        whole(width, height),
    );
    assert_eq!(doing.adjusted, 1);
    let left = below.at(3, 4);
    assert_eq!(
        made.at(3, 4),
        [left[0] * 2.0, left[1] * 2.0, left[2] * 2.0, left[3]]
    );
    assert_eq!(made.at(15, 4), below.at(15, 4));
}

#[test]
fn a_mask_and_a_layer_of_the_pictures_size_meet_its_right_edge_at_a_coarse_level_with_no_seam() {
    let store = Store::in_memory();
    let (width, height) = (300, 20);
    let white = pixels_of(&store, &Plane::new(width, height, [1.0, 1.0, 1.0, 1.0]));
    let mut over = pixel_layer("y1", white, Affine::IDENTITY);
    over.mask = Some(Mask {
        pixels: mask_of(&store, &Plane::new(width, height, 255_u8)),
        enabled: true,
    });
    // At level 2 the picture is 75 × 5; its last column is the mean of the columns 296 to 299,
    // all of them inside the picture, the layer and the mask.
    let (across, down) = super::level_size((width, height), 2);
    assert_eq!((across, down), (75, 5));
    let black = Plane::new(across, down, [0.0, 0.0, 0.0, 1.0]);
    let place = Place {
        rect: Rect {
            x0: 0,
            y0: 0,
            x1: i64::from(across),
            y1: i64::from(down),
        },
        level: 2,
    };
    let (made, _) = done(&store, &mut Bare::default(), &[&over], black, place);
    for y in 0..down {
        assert_eq!(made.at(across - 1, y), [1.0, 1.0, 1.0, 1.0], "row {y}");
        assert_eq!(made.at(across - 1, y), made.at(0, y));
    }
}

/// A look whose reshape layer stretches the legs over `band` by `legs`, below its grade layer.
fn legs_look(band: [f64; 2], legs: f64) -> Look {
    let reshape = Reshape {
        band: Some(band),
        legs,
        ..Reshape::styled(Style::Natural, 1.0)
    };
    Look {
        layers: vec![
            layer("y1", LayerContent::Reshape(Box::new(reshape))),
            grade_layer(),
        ],
        ..Look::new("Version 1")
    }
}

#[test]
fn the_picture_grows_by_the_rows_of_the_legs_and_not_where_the_reshape_layer_is_hidden() {
    // round(0.12 × 1 × 120) = 14 rows.
    let mut look = legs_look([60.0, 180.0], 1.0);
    assert_eq!(canvas_size((32, 200), Dihedral::IDENTITY, &look), (32, 214));
    // Turned a quarter by its media, the rows of the upright picture are columns as it is stored.
    let turned = Dihedral::turned(90, false);
    assert_eq!(canvas_size((200, 32), turned, &look), (214, 32));
    let map = legs(&look, (200, 32), turned).unwrap();
    assert!(map.stretches_columns());
    // A point and back again.
    for point in [(10.5, 3.5), (150.25, 20.0), (199.5, 31.5)] {
        let there = map.grown_of_picture(point);
        let back = map.picture_of_grown(there);
        assert!(
            (back.0 - point.0).abs() < 1e-6 && (back.1 - point.1).abs() < 1e-6,
            "{point:?}: {back:?}"
        );
    }
    // Hidden: the picture as it is.
    look.layers[0].visible = false;
    assert_eq!(canvas_size((32, 200), Dihedral::IDENTITY, &look), (32, 200));
    assert!(legs(&look, (32, 200), Dihedral::IDENTITY).is_none());
    // No band, or no legs: nothing grows.
    assert_eq!(
        canvas_size(
            (32, 200),
            Dihedral::IDENTITY,
            &legs_look([60.0, 180.0], 0.0)
        ),
        (32, 200)
    );
}

/// The red of the first pixel of each row of `picture`, a picture of half floats.
fn reds_of(picture: &NativePicture) -> Vec<f32> {
    (0..picture.height as usize)
        .map(|row| {
            let at = row * picture.luma_stride;
            photo::float_of_half(u16::from_le_bytes([picture.luma[at], picture.luma[at + 1]]))
        })
        .collect()
}

#[test]
fn a_mask_stays_where_the_background_is_under_the_stretch_of_the_legs() {
    let store = Store::in_memory();
    let (width, height) = (32, 200);
    let band = 100..120_u32;
    // White rows 100 to 119 of the background; and a black background with a white layer
    // masked to the same rows.
    let mut background = Plane::new(width, height, [0.0, 0.0, 0.0, 1.0]);
    let mut rows = Plane::new(width, height, 0_u8);
    for y in band.clone() {
        for x in 0..width {
            *background.at_mut(x, y) = [1.0, 1.0, 1.0, 1.0];
            *rows.at_mut(x, y) = 255;
        }
    }
    let mut white = pixel_layer(
        "y2",
        pixels_of(&store, &Plane::new(width, height, [1.0, 1.0, 1.0, 1.0])),
        Affine::IDENTITY,
    );
    white.mask = Some(Mask {
        pixels: mask_of(&store, &rows),
        enabled: true,
    });
    let (masked, _) = done(
        &store,
        &mut Bare::default(),
        &[&white],
        Plane::new(width, height, [0.0, 0.0, 0.0, 1.0]),
        whole(width, height),
    );
    assert_eq!(masked, background);
    // Stretched by the legs, both alike.
    let look = legs_look([60.0, 180.0], 1.0);
    let map = legs(&look, (width, height), Dihedral::IDENTITY).unwrap();
    assert_eq!(map.grown(), (32, 214));
    let zone = Zone {
        rect: Rect {
            x0: 0,
            y0: 0,
            x1: i64::from(width),
            y1: i64::from(height),
        },
        source: [0, 0, width, 214],
        mirror: false,
        legs: Some(Arc::clone(&map)),
        shape: shape(width, height),
    };
    let plain = compose::finish(&background, &zone, 0);
    let laid = compose::finish(&masked, &zone, 0);
    assert_eq!((plain.width, plain.height), (32, 214));
    assert_eq!(plain.luma, laid.luma);
    // The band is where the legs take its rows.
    for (row, red) in (0_u32..).zip(reds_of(&laid)) {
        let shows = map.picture_of_grown((16.0, f64::from(row) + 0.5)).1;
        if (101.0..119.0).contains(&shows) {
            assert!(red > 0.99, "row {row} shows {shows}: {red}");
        } else if !(99.0..121.0).contains(&shows) {
            assert!(red < 0.01, "row {row} shows {shows}: {red}");
        }
    }
    // Below the band, the rows shifted by those grown.
    assert_eq!(reds_of(&laid)[213], 0.0);
}

#[test]
fn a_part_of_the_stack_drawn_alone_is_that_part_of_the_stack_drawn_whole() {
    let store = Store::in_memory();
    let (width, height) = (160, 96);
    let background = ramp(width, height);
    // A small layer turned and made larger, a smoothing, and a warp that pushes everything 6
    // pixels to the left and 3 up.
    let turned = pixel_layer(
        "y1",
        pixels_of(&store, &Plane::new(30, 20, [0.2, 0.1, 0.4, 0.8])),
        Affine([1.2, 0.5, -0.5, 1.2, 40.0, 10.0]),
    );
    let smooth = layer(
        "y2",
        LayerContent::Smooth(Smooth {
            strength: 0.6,
            texture: 0.8,
            radius: 3.0,
        }),
    );
    let corners = (width.div_ceil(4) + 1, height.div_ceil(4) + 1);
    let warp = layer(
        "y3",
        LayerContent::Liquify {
            field: field_of(&store, &Plane::new(corners.0, corners.1, [6.0_f32, 3.0])),
            freeze: None,
        },
    );
    let look = Look {
        layers: vec![turned, smooth, warp, grade_layer()],
        ..Look::new("Version 1")
    };
    let layers = super::below(&look);
    let all = whole(width, height);
    let (drawn, _) = done(
        &store,
        &mut Bare::default(),
        &layers,
        background.clone(),
        all,
    );
    let units = 96.0 / 1080.0;
    let reach = i64::from(super::reach(&look, 0, units));
    assert!(reach >= 6, "the reach holds the warp: {reach}");
    for part in [
        Rect {
            x0: 0,
            y0: 0,
            x1: 50,
            y1: 40,
        },
        Rect {
            x0: 50,
            y0: 20,
            x1: 160,
            y1: 70,
        },
        Rect {
            x0: 100,
            y0: 60,
            x1: 160,
            y1: 96,
        },
    ] {
        let grown = Rect {
            x0: (part.x0 - reach).max(0),
            y0: (part.y0 - reach).max(0),
            x1: (part.x1 + reach).min(i64::from(width)),
            y1: (part.y1 + reach).min(i64::from(height)),
        };
        let below = compose::cut(&background, all.rect, grown);
        let (made, _) = done(
            &store,
            &mut Bare::default(),
            &layers,
            below,
            Place {
                rect: grown,
                level: 0,
            },
        );
        let alone = compose::cut(&made, grown, part);
        let whole_part = compose::cut(&drawn, all.rect, part);
        let difference = worst(&alone, &whole_part);
        assert!(difference < 4e-3, "{part:?} differs by {difference}");
    }
}

#[test]
fn a_layer_above_the_grade_layer_is_laid_ungraded_with_the_input_it_is_given() {
    let picture = NativePicture {
        width: 4,
        height: 4,
        ..NativePicture::default()
    };
    let placed = Placed {
        source: [0, 0, 4, 4],
        transform: Transform::NONE,
        mirror: true,
        rotation: 90,
        part: Part {
            within: [0.0, 0.0, 1.0, 1.0],
            turns: 0,
            flip_horizontal: false,
            flip_vertical: false,
            upright: (4.0, 4.0),
            units: 1.0,
        },
    };
    let input = Stage {
        ops: vec![ColorOp::default()],
    };
    let made = layer_of(
        Above {
            picture,
            blend: Composite::Screen,
        },
        &placed,
        &input,
    );
    assert!(made.color.grade.is_identity(), "no grade");
    assert_eq!(made.color.input.ops.len(), 1);
    assert!(made.color.unclamped);
    assert_eq!(made.composite, Composite::Screen);
    assert_eq!(made.transform, placed.transform);
    assert!((made.opacity - 1.0).abs() < f32::EPSILON);
}

#[test]
fn a_picture_for_a_model_is_upright_and_display_srgb() {
    // A picture of 3 × 2 stored, its media turned a quarter clockwise: upright it is 2 × 3, and
    // what was at its top left is at its top right.
    let mut stored = Plane::new(3, 2, [0.0_f32, 0.0, 0.0, 1.0]);
    *stored.at_mut(0, 0) = [1.0, 1.0, 1.0, 1.0];
    let upright = Dihedral::turned(90, false);
    let plane = crate::photo::pictures::upright_display(&stored, upright);
    assert_eq!((plane.width, plane.height), (2, 3));
    assert!(
        plane
            .at(1, 0)
            .iter()
            .all(|value| (value - 1.0).abs() < 1e-3),
        "{:?}",
        plane.at(1, 0)
    );
    assert_eq!(plane.at(0, 0), [0.0, 0.0, 0.0]);
    // Display sRGB and back.
    let grey = crate::photo::pictures::to_display([0.18, 0.18, 0.18, 1.0]);
    assert!((grey[0] - 0.461).abs() < 2e-3, "{grey:?}");
    let back = crate::photo::pictures::from_display(grey);
    assert!((back[0] - 0.18).abs() < 1e-3, "{back:?}");
}

#[test]
fn the_zone_of_a_part_is_the_part_grown_by_the_reach_within_the_picture() {
    let look = Look {
        layers: vec![
            layer(
                "y1",
                LayerContent::Smooth(Smooth {
                    strength: 0.5,
                    texture: 1.0,
                    radius: 10.0,
                }),
            ),
            grade_layer(),
        ],
        ..Look::new("Version 1")
    };
    let reach = i64::from(super::reach(&look, 0, 1.0));
    assert!(
        reach >= 30,
        "three deviations of the smoothing at least: {reach}"
    );
    let zone = Zone::of(
        &look,
        shape(400, 300),
        [100, 100, 200, 150],
        false,
        None,
        0,
        1.0,
    );
    assert_eq!(
        zone.rect,
        Rect {
            x0: 100 - reach,
            y0: 100 - reach,
            x1: 200 + reach,
            y1: 150 + reach,
        }
    );
    let edge = Zone::of(&look, shape(400, 300), [0, 0, 50, 300], false, None, 0, 1.0);
    assert_eq!((edge.rect.x0, edge.rect.y0, edge.rect.y1), (0, 0, 300));
    // At a coarser level, it is in that level's pixels.
    let coarse = Zone::of(
        &look,
        shape(400, 300),
        [10, 10, 20, 20],
        false,
        None,
        1,
        0.5,
    );
    assert!(coarse.rect.x1 <= 200 && coarse.rect.y1 <= 150);
}
