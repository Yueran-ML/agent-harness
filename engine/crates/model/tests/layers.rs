//! The layer stack of a version of a photo, what is selected of its picture and its effects: how
//! each is written (only where it is set, so that a project without them is written as before),
//! what each operation does, gives back as done and as its inverse, and refuses; where a layer
//! goes; the locks; the analyses that the engine fills in; the grade of an adjustment layer; copy
//! settings of the new parts; the beauty and reshape settings and the band of the legs; the hashes
//! that an operation names; and the steps that a history keeps.
//!
//! Bounds of this file that are guesses: none. Every number checked is worked out exactly from
//! the rules (the rows of the legs, the values of the styles, the places of points turned
//! upright), and the counts are the model's own constants.

#![allow(
    clippy::needless_pass_by_value,
    clippy::too_many_lines,
    reason = "an operation is given as a client gives it; a chain of steps, or refusals"
)]

use clavilux_model::beauty::{
    Beauty, BeautyItem, Blemishes, FaceBeauty, FaceShape, Reshape, ReshapeItem, Spot, Style,
};
use clavilux_model::grade::{BasicChange, Composite, Interp, Key, Kind, Link, Node, Param};
use clavilux_model::layers::{
    adjust_grade, growth, hashes, hashes_of_op, Affine, Hash, Layer, LayerContent, Mask, Needs,
    Selection, Smooth, GRADE_LAYER, MOST_LAYERS,
};
use clavilux_model::lens::{Lens, LensProfile, Transform, Upright};
use clavilux_model::photo_analysis::{band_of, Analysis, Person, ANALYSIS_VERSION};
use clavilux_model::photo_effects::{Effects, Sharpen, GRAIN_DEFAULT, SHARPEN_DEFAULT};
use clavilux_model::photo_settings::{CopiedFrame, Settings};
use clavilux_model::{
    apply, apply_done, expand, Edit, EditError, Frame, Grade, History, Look, Media, Op, OpError,
    Photo, PhotoPlace, Project, Rect, Target, TransactionError,
};
use serde_json::json;

/// A still of `width` by `height` pixels, turned by `rotation` to be shown upright.
fn still(id: &str, width: u32, height: u32, rotation: i16) -> Media {
    let mut media = Media::clone(&Project::sample().media[0]);
    media.id = id.into();
    media.name = format!("{id}.jpg");
    media.path = format!("C:/photos/{id}.jpg");
    media.facts.audio = None;
    let video = media.facts.video.as_mut().unwrap();
    video.still = true;
    (video.width, video.height, video.rotation) = (width, height, rotation);
    video.codec = "mjpeg".into();
    media
}

/// The sample project with the stills m5 (600 by 400) and m6 (400 by 300, turned a quarter), the
/// photos p10 and p12 of m5 and p11 of m6, which nobody touched; `next_id` is 20.
fn studio() -> Project {
    let mut project = Project::sample();
    project.media.push(still("m5", 600, 400, 0).into());
    project.media.push(still("m6", 400, 300, 90).into());
    project.photos.push(Photo::new("p10", "m5").into());
    project.photos.push(Photo::new("p11", "m6").into());
    project.photos.push(Photo::new("p12", "m5").into());
    project.next_id = 20;
    valid(&project);
    project
}

/// Check that `project` is one that is read as it is.
fn valid(project: &Project) {
    let mut copy = project.clone();
    copy.validate().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(&copy, project);
    let text = serde_json::to_string(project).unwrap();
    assert_eq!(
        &Project::from_value(serde_json::from_str(&text).unwrap()).unwrap(),
        project
    );
}

/// Apply `op`, and check that its inverse takes it back to the project as it was, that the
/// inverse of the inverse is the operation as it was done, that doing that again makes the same
/// project, and that all three are read back as they are written. Gives what was done and the
/// inverse.
fn applied(project: &mut Project, op: Op) -> (Op, Op) {
    let before = project.clone();
    let (done, inverse) = apply_done(project, op.clone()).unwrap_or_else(|e| panic!("{op:?}: {e}"));
    valid(project);
    let after = project.clone();
    let mut undone = after.clone();
    let again = apply(&mut undone, inverse.clone()).unwrap_or_else(|e| panic!("{inverse:?}: {e}"));
    let mut expected = before;
    expected.next_id = after.next_id;
    assert_eq!(undone, expected, "{op:?} then {inverse:?}");
    assert_eq!(again, done, "{op:?}");
    apply(&mut undone, again).unwrap();
    assert_eq!(undone, after, "{op:?} done again");
    for one in [&op, &done, &inverse] {
        let text = serde_json::to_string(one).unwrap();
        assert_eq!(&serde_json::from_str::<Op>(&text).unwrap(), one, "{text}");
    }
    (done, inverse)
}

/// Apply `op`, which is refused, and check that it changed nothing.
fn refused(project: &mut Project, op: Op) -> OpError {
    let before = project.clone();
    let Err(error) = apply(project, op.clone()) else {
        panic!("{op:?} is refused")
    };
    assert_eq!(*project, before, "{op:?}");
    error
}

fn range(what: &'static str) -> OpError {
    OpError::OutOfRange { what }
}

/// A hash of the pixel store: the byte `n` written 32 times.
fn hash(n: u8) -> Hash {
    Hash(format!("{n:02x}").repeat(32))
}

/// The content of a pixel layer of the set `n`, placed as it is.
fn pixels(n: u8) -> LayerContent {
    LayerContent::Pixel {
        pixels: hash(n),
        transform: Affine::IDENTITY,
        retouch: false,
        generated: false,
    }
}

/// The content of the pixel layer that the retouching tools paint into.
fn retouch(n: u8) -> LayerContent {
    LayerContent::Pixel {
        pixels: hash(n),
        transform: Affine::IDENTITY,
        retouch: true,
        generated: false,
    }
}

fn smoothing() -> LayerContent {
    LayerContent::Smooth(Smooth {
        strength: 0.5,
        texture: 0.75,
        radius: 12.0,
    })
}

fn liquify(n: u8) -> LayerContent {
    LayerContent::Liquify {
        field: hash(n),
        freeze: None,
    }
}

fn beauty(analysis: Option<Hash>) -> LayerContent {
    LayerContent::Beauty(Box::new(Beauty {
        analysis,
        ..Beauty::styled(Style::Natural, 1.0)
    }))
}

fn reshape(analysis: Option<Hash>) -> LayerContent {
    LayerContent::Reshape(Box::new(Reshape {
        analysis,
        ..Reshape::styled(Style::Natural, 1.0)
    }))
}

/// A corrector `id` between the source and the output.
fn one_corrector(id: &str) -> Grade {
    Grade {
        nodes: vec![Node::corrector(id)],
        links: vec![Link::rgb("source", id), Link::rgb(id, "output")],
    }
}

fn adjust(grade: Grade) -> LayerContent {
    LayerContent::Adjust { grade }
}

/// A layer of `content` as a client adds it: with no id.
fn new_layer(content: LayerContent) -> Layer {
    Layer::new("", content)
}

fn add(photo: &str, layer: Layer, index: Option<usize>) -> Op {
    Op::AddLayer {
        photo: photo.into(),
        layer,
        index,
    }
}

fn remove(photo: &str, layer: &str) -> Op {
    Op::RemoveLayer {
        photo: photo.into(),
        layer: layer.into(),
    }
}

fn move_to(photo: &str, layer: &str, index: usize) -> Op {
    Op::MoveLayer {
        photo: photo.into(),
        layer: layer.into(),
        index,
    }
}

/// What a `set_layer` sets, each field that is given.
#[derive(Default)]
#[allow(clippy::option_option, reason = "left out and null are told apart")]
struct Change {
    name: Option<String>,
    opacity: Option<f64>,
    blend: Option<Composite>,
    visible: Option<bool>,
    locked: Option<bool>,
    mask: Option<Option<Mask>>,
    content: Option<LayerContent>,
}

fn set(photo: &str, layer: &str, change: Change) -> Op {
    Op::SetLayer {
        photo: photo.into(),
        layer: layer.into(),
        name: change.name,
        opacity: change.opacity,
        blend: change.blend,
        visible: change.visible,
        locked: change.locked,
        mask: change.mask,
        content: change.content,
    }
}

/// Add `content` to photo `photo` where its kind goes, and give the id that it was given.
fn added(project: &mut Project, photo: &str, content: LayerContent) -> String {
    let (done, _) = applied(project, add(photo, new_layer(content), None));
    let Op::AddLayer { layer, .. } = done else {
        panic!("{done:?}")
    };
    layer.id
}

fn version<'a>(project: &'a Project, photo: &str) -> &'a Look {
    project
        .photos
        .iter()
        .find(|p| p.id == photo)
        .and_then(|p| p.current())
        .unwrap()
}

/// The kinds of the layers of the current version of `photo`, from the bottom.
fn kinds<'a>(project: &'a Project, photo: &str) -> Vec<&'a str> {
    version(project, photo)
        .layers
        .iter()
        .map(|layer| layer.content.kind())
        .collect()
}

/// The ids of the layers of the current version of `photo`, from the bottom.
fn ids<'a>(project: &'a Project, photo: &str) -> Vec<&'a str> {
    version(project, photo)
        .layers
        .iter()
        .map(|layer| layer.id.as_str())
        .collect()
}

fn layer_of<'a>(project: &'a Project, photo: &str, id: &str) -> &'a Layer {
    version(project, photo)
        .layers
        .iter()
        .find(|layer| layer.id == id)
        .unwrap()
}

fn paste(photos: &[&str], settings: Settings) -> Edit {
    Edit::PastePhotoSettings {
        photos: photos.iter().map(|p| (*p).to_owned()).collect(),
        settings: Box::new(settings),
    }
}

/// The names of `ops`, as they are written.
fn names(ops: &[Op]) -> Vec<String> {
    ops.iter()
        .map(|op| {
            serde_json::to_value(op).unwrap()["op"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// How they are written
// ---------------------------------------------------------------------------------------------

#[test]
fn a_look_and_a_lens_without_the_new_fields_are_written_byte_for_byte_as_before() {
    let look = Look::new("Version 1");
    assert_eq!(
        serde_json::to_string(&look).unwrap(),
        r#"{"name":"Version 1","grade":{"nodes":[],"links":[{"from":"source","to":"output","kind":"rgb","input":0}]},"frame":{"crop":null,"angle":0.0,"turns":0,"flip_horizontal":false,"flip_vertical":false}}"#
    );
    assert_eq!(
        serde_json::to_string(&Lens::default()).unwrap(),
        r#"{"profile":{"kind":"auto"},"distortion":1.0,"tca":1.0,"vignetting":1.0,"manual_distortion":0.0,"manual_vignetting":0.0,"transform":{"vertical":0.0,"horizontal":0.0,"rotate":0.0,"scale":1.0,"aspect":0.0}}"#
    );
    // A lens written before Constrain and Upright were known is read with neither.
    let read: Lens = serde_json::from_str(
        r#"{"profile":{"kind":"none"},"distortion":1,"tca":1,"vignetting":1,"manual_distortion":0,"manual_vignetting":0,"transform":{"vertical":0,"horizontal":0,"rotate":0,"scale":1,"aspect":0}}"#,
    )
    .unwrap();
    assert_eq!(
        read,
        Lens {
            profile: LensProfile::None,
            ..Lens::default()
        }
    );
}

#[test]
fn constrain_and_upright_are_written_where_set_and_leave_a_lens_that_changes_nothing_as_it_is() {
    let lens = Lens {
        profile: LensProfile::None,
        constrain: true,
        transform: Transform {
            upright: Some(Upright::Vertical),
            ..Transform::default()
        },
        ..Lens::default()
    };
    let written = serde_json::to_value(&lens).unwrap();
    assert_eq!(written["constrain"], true);
    assert_eq!(written["transform"]["upright"], "vertical");
    assert_eq!(serde_json::from_value::<Lens>(written).unwrap(), lens);
    // The five numbers of the Transform tell whether it moves the picture, whichever mode set
    // them; and a lens that changes nothing changes nothing constrained.
    assert_eq!(
        [lens.transform.is_identity(), lens.is_identity()],
        [true, true]
    );
    let turned = Transform {
        rotate: 1.5,
        upright: Some(Upright::Level),
        ..Transform::default()
    };
    assert!(!turned.is_identity());
    for (mode, name) in [
        (Upright::Auto, "auto"),
        (Upright::Level, "level"),
        (Upright::Vertical, "vertical"),
        (Upright::Full, "full"),
    ] {
        assert_eq!(serde_json::to_value(mode).unwrap(), name);
    }
}

#[test]
fn a_layer_is_written_with_only_what_is_set_and_read_back_as_it_was() {
    let plain = Layer::new("y12", pixels(1));
    assert_eq!(
        serde_json::to_value(&plain).unwrap(),
        json!({"id": "y12", "content": {"kind": "pixel", "pixels": hash(1).0}})
    );
    let full = Layer {
        name: "Sky".into(),
        opacity: 0.5,
        blend: Composite::Multiply,
        visible: false,
        locked: true,
        mask: Some(Mask {
            pixels: hash(2),
            enabled: false,
        }),
        ..Layer::new(
            "y13",
            LayerContent::Pixel {
                pixels: hash(1),
                transform: Affine([1.0, 0.0, 0.0, 1.0, 10.0, -5.5]),
                retouch: true,
                generated: true,
            },
        )
    };
    let written = serde_json::to_value(&full).unwrap();
    assert_eq!(
        written,
        json!({
            "id": "y13", "name": "Sky",
            "content": {
                "kind": "pixel", "pixels": hash(1).0,
                "transform": [1.0, 0.0, 0.0, 1.0, 10.0, -5.5], "retouch": true, "generated": true,
            },
            "opacity": 0.5, "blend": "multiply", "visible": false, "locked": true,
            "mask": {"pixels": hash(2).0, "enabled": false},
        })
    );
    assert_eq!(serde_json::from_value::<Layer>(written).unwrap(), full);
    // Each kind by its name.
    let all = [
        (LayerContent::Grade, "grade"),
        (pixels(1), "pixel"),
        (adjust(Grade::default()), "adjust"),
        (smoothing(), "smooth"),
        (liquify(3), "liquify"),
        (beauty(None), "beauty"),
        (reshape(None), "reshape"),
    ];
    for (content, kind) in all {
        let written = serde_json::to_value(&content).unwrap();
        assert_eq!(written["kind"], kind, "{written}");
        assert_eq!(content.kind(), kind);
        assert_eq!(
            serde_json::from_value::<LayerContent>(written).unwrap(),
            content
        );
    }
    // What is not known is refused.
    assert!(serde_json::from_value::<Layer>(
        json!({"id": "y1", "content": {"kind": "grade"}, "colour": 1})
    )
    .is_err());
    assert!(serde_json::from_value::<LayerContent>(
        json!({"kind": "smooth", "strength": 0.5, "texture": 0.5, "radius": 2, "grain": 1})
    )
    .is_err());
}

#[test]
fn a_reshape_layer_is_written_protected_at_level_2_unless_set_to_1() {
    let level_2 = Reshape::styled(Style::Natural, 1.0);
    assert_eq!(level_2.protect, 2);
    let written = serde_json::to_value(&level_2).unwrap();
    assert_eq!(written.get("protect"), None);
    assert_eq!(
        written.get("strength"),
        None,
        "a strength of 1 is not written"
    );
    assert_eq!(serde_json::from_value::<Reshape>(written).unwrap(), level_2);
    let level_1 = Reshape {
        protect: 1,
        ..level_2.clone()
    };
    let written = serde_json::to_value(&level_1).unwrap();
    assert_eq!(written["protect"], 1);
    assert_eq!(serde_json::from_value::<Reshape>(written).unwrap(), level_1);
    // A copy of the settings follows the same rules.
    let copy = level_2.copied();
    assert_eq!(serde_json::to_value(&copy).unwrap().get("protect"), None);
    assert_eq!(
        serde_json::to_value(level_1.copied()).unwrap()["protect"],
        1
    );
}

#[test]
fn a_look_with_layers_a_selection_effects_and_a_generated_picture_is_written_with_them() {
    let mut project = studio();
    let look = &mut project.photos[0].versions[0];
    look.layers = vec![Layer::new("y5", pixels(1)), Layer::grade()];
    look.selection = Some(Selection { mask: hash(2) });
    look.effects = Some(Effects {
        sharpen: Some(SHARPEN_DEFAULT),
        ..Effects::default()
    });
    look.generated = true;
    let written = serde_json::to_value(&project.photos[0].versions[0]).unwrap();
    assert_eq!(
        written["layers"],
        json!([
            {"id": "y5", "content": {"kind": "pixel", "pixels": hash(1).0}},
            {"id": "grade", "content": {"kind": "grade"}},
        ])
    );
    assert_eq!(written["selection"], json!({"mask": hash(2).0}));
    assert_eq!(written["effects"]["sharpen"]["amount"], 0.4);
    assert_eq!(written["generated"], true);
    valid(&project);
    // Without them, nothing of them is written.
    let bare = serde_json::to_value(Look::new("Version 1")).unwrap();
    for field in ["layers", "selection", "effects", "generated"] {
        assert_eq!(bare.get(field), None, "{field}");
    }
}

#[test]
fn a_project_that_is_read_raises_next_id_above_its_layers_and_the_nodes_of_their_grades() {
    let mut project = studio();
    let mut grade = one_corrector("n40");
    // Links out of order, as a file may have them.
    grade.links.reverse();
    project.photos[0].versions[0].layers = vec![
        Layer::new("y30", adjust(grade)),
        Layer::new("y50", pixels(1)),
        Layer::grade(),
    ];
    project.validate().unwrap();
    assert_eq!(project.next_id, 51);
    let LayerContent::Adjust { grade } = &version(&project, "p10").layers[0].content else {
        panic!("an adjustment layer")
    };
    assert_eq!(grade, &one_corrector("n40"), "its links are put in order");
    valid(&project);
}

// ---------------------------------------------------------------------------------------------
// The operations
// ---------------------------------------------------------------------------------------------

#[test]
fn the_first_layer_makes_the_stack_with_the_grade_layer_and_is_given_back_with_its_id_and_place() {
    let mut project = studio();
    let (done, inverse) = applied(&mut project, add("p10", new_layer(pixels(1)), None));
    assert_eq!(
        done,
        add("p10", Layer::new("y20", pixels(1)), Some(0)),
        "done with the id that the engine gave and the place it put the layer at"
    );
    assert_eq!(inverse, remove("p10", "y20"));
    assert_eq!(ids(&project, "p10"), ["y20", GRADE_LAYER]);
    assert_eq!(layer_of(&project, "p10", GRADE_LAYER), &Layer::grade());
    assert_eq!(project.next_id, 21);
    // The other versions and photos are as they were.
    assert_eq!(version(&project, "p12").layers, [] as [Layer; 0]);
    // Taken away, the version is as it was before it had layers, and is written so.
    let mut undone = project.clone();
    apply(&mut undone, inverse).unwrap();
    assert_eq!(version(&undone, "p10").layers, [] as [Layer; 0]);
    let written = serde_json::to_value(version(&undone, "p10")).unwrap();
    assert_eq!(written.get("layers"), None);
}

#[test]
fn a_pixel_layer_added_at_1_to_a_version_of_no_layers_goes_above_the_grade_layer() {
    let mut project = studio();
    let (done, _) = applied(&mut project, add("p10", new_layer(pixels(1)), Some(1)));
    assert_eq!(done, add("p10", Layer::new("y20", pixels(1)), Some(1)));
    assert_eq!(ids(&project, "p10"), [GRADE_LAYER, "y20"]);
    // Taken away, the stack is emptied; its inverse puts it back above the grade layer.
    let (_, inverse) = applied(&mut project, remove("p10", "y20"));
    assert_eq!(inverse, add("p10", Layer::new("y20", pixels(1)), Some(1)));
    assert_eq!(kinds(&project, "p10"), [] as [&str; 0]);
    // Only pixel layers lie above the grade layer.
    assert_eq!(
        refused(&mut project, add("p10", new_layer(smoothing()), Some(1))),
        range("layer_above_grade")
    );
}

#[test]
fn the_last_layer_taken_away_empties_the_stack_only_where_the_grade_layer_is_shown() {
    let mut project = studio();
    let first = added(&mut project, "p10", pixels(1));
    let second = added(&mut project, "p10", pixels(2));
    assert_eq!(ids(&project, "p10"), [first.as_str(), &second, GRADE_LAYER]);
    applied(&mut project, remove("p10", &first));
    let (_, inverse) = applied(&mut project, remove("p10", &second));
    assert_eq!(kinds(&project, "p10"), [] as [&str; 0]);
    assert_eq!(
        inverse,
        add("p10", Layer::new(second.as_str(), pixels(2)), Some(0))
    );
    // Where the grade layer is hidden, it stays alone, hidden.
    let third = added(&mut project, "p10", pixels(3));
    applied(
        &mut project,
        set(
            "p10",
            GRADE_LAYER,
            Change {
                visible: Some(false),
                ..Change::default()
            },
        ),
    );
    let (_, inverse) = applied(&mut project, remove("p10", &third));
    assert_eq!(kinds(&project, "p10"), ["grade"]);
    assert!(!layer_of(&project, "p10", GRADE_LAYER).visible);
    assert_eq!(
        inverse,
        add("p10", Layer::new(third.as_str(), pixels(3)), Some(0))
    );
    // A layer added to it goes where its kind goes, beside the hidden grade layer.
    let fourth = added(&mut project, "p10", smoothing());
    assert_eq!(ids(&project, "p10"), [fourth.as_str(), GRADE_LAYER]);
}

#[test]
fn a_layer_added_without_a_place_goes_where_its_kind_goes() {
    let mut project = studio();
    let beauty_layer = added(&mut project, "p10", beauty(None));
    assert_eq!(kinds(&project, "p10"), ["beauty", "grade"]);
    let reshape_layer = added(&mut project, "p10", reshape(None));
    assert_eq!(kinds(&project, "p10"), ["beauty", "reshape", "grade"]);
    let liquify_layer = added(&mut project, "p10", liquify(4));
    assert_eq!(
        kinds(&project, "p10"),
        ["beauty", "reshape", "liquify", "grade"]
    );
    // The Retouch layer goes directly below the lowest warp below the grade layer.
    let retouch_layer = added(&mut project, "p10", retouch(5));
    assert_eq!(
        ids(&project, "p10"),
        [
            beauty_layer.as_str(),
            &retouch_layer,
            &reshape_layer,
            &liquify_layer,
            GRADE_LAYER
        ]
    );
    // The other kinds go directly below the grade layer.
    let adjust_layer = added(&mut project, "p10", adjust(Grade::default()));
    let pixel_layer = added(&mut project, "p10", pixels(6));
    let smooth_layer = added(&mut project, "p10", smoothing());
    assert_eq!(
        ids(&project, "p10")[4..],
        [
            adjust_layer.as_str(),
            &pixel_layer,
            &smooth_layer,
            GRADE_LAYER
        ]
    );
    // Without a warp the retouch goes below the grade. Beauty and reshape go
    // above the untransformed photo pixels but below the retouch.
    let lone_pixel = added(&mut project, "p12", pixels(1));
    let lone_retouch = added(&mut project, "p12", retouch(2));
    assert_eq!(
        ids(&project, "p12"),
        [lone_pixel.as_str(), &lone_retouch, GRADE_LAYER]
    );
    let reshape_id = added(&mut project, "p12", reshape(None));
    assert_eq!(
        ids(&project, "p12"),
        [lone_pixel.as_str(), &reshape_id, &lone_retouch, GRADE_LAYER]
    );
    let beauty_id = added(&mut project, "p12", beauty(None));
    assert_eq!(
        ids(&project, "p12"),
        [
            lone_pixel.as_str(),
            &beauty_id,
            &reshape_id,
            &lone_retouch,
            GRADE_LAYER
        ]
    );
}

#[test]
fn set_layer_sets_what_is_given_and_its_inverse_sets_it_back() {
    let mut project = studio();
    let id = added(&mut project, "p10", pixels(1));
    let (done, inverse) = applied(
        &mut project,
        set(
            "p10",
            &id,
            Change {
                name: Some("Sky".into()),
                opacity: Some(0.25),
                blend: Some(Composite::Screen),
                visible: Some(false),
                mask: Some(Some(Mask {
                    pixels: hash(9),
                    enabled: true,
                })),
                content: Some(pixels(2)),
                ..Change::default()
            },
        ),
    );
    assert_eq!(
        done,
        set(
            "p10",
            &id,
            Change {
                name: Some("Sky".into()),
                opacity: Some(0.25),
                blend: Some(Composite::Screen),
                visible: Some(false),
                mask: Some(Some(Mask {
                    pixels: hash(9),
                    enabled: true,
                })),
                content: Some(pixels(2)),
                ..Change::default()
            },
        )
    );
    assert_eq!(
        inverse,
        set(
            "p10",
            &id,
            Change {
                name: Some(String::new()),
                opacity: Some(1.0),
                blend: Some(Composite::Normal),
                visible: Some(true),
                mask: Some(None),
                content: Some(pixels(1)),
                ..Change::default()
            },
        )
    );
    let layer = layer_of(&project, "p10", &id);
    assert_eq!(
        (
            layer.name.as_str(),
            layer.opacity,
            layer.blend,
            layer.visible
        ),
        ("Sky", 0.25, Composite::Screen, false)
    );
    // A mask of `null` takes the mask away.
    applied(
        &mut project,
        set(
            "p10",
            &id,
            Change {
                mask: Some(None),
                ..Change::default()
            },
        ),
    );
    assert_eq!(layer_of(&project, "p10", &id).mask, None);
    // Setting a layer to what it is makes no step.
    let same = set(
        "p10",
        &id,
        Change {
            opacity: Some(0.25),
            ..Change::default()
        },
    );
    assert_eq!(nothing_done(&project, same), Some(TransactionError::Empty));
}

/// What a transaction of `op` alone is refused for, sent to a history of `project`: `empty`
/// where it changes nothing.
fn nothing_done(project: &Project, op: Op) -> Option<TransactionError> {
    let mut history = History::new(project.clone());
    history
        .change(
            vec![clavilux_model::Change::Op(op)],
            "desktop",
            |change, _| change,
        )
        .err()
}

#[test]
fn a_layer_moves_among_the_layers_without_it_and_back() {
    let mut project = studio();
    let first = added(&mut project, "p10", pixels(1));
    let second = added(&mut project, "p10", smoothing());
    assert_eq!(ids(&project, "p10"), [first.as_str(), &second, GRADE_LAYER]);
    let (done, inverse) = applied(&mut project, move_to("p10", &first, 1));
    assert_eq!(done, move_to("p10", &first, 1));
    assert_eq!(inverse, move_to("p10", &first, 0));
    assert_eq!(ids(&project, "p10"), [second.as_str(), &first, GRADE_LAYER]);
    // The grade layer moves too; and a pixel layer may then lie above it.
    applied(&mut project, move_to("p10", GRADE_LAYER, 1));
    assert_eq!(ids(&project, "p10"), [second.as_str(), GRADE_LAYER, &first]);
    // Moving to where it is changes nothing.
    let (done, inverse) = applied(&mut project, move_to("p10", &first, 2));
    assert_eq!(done, inverse);
    // Past the end, or a layer that is not a pixel layer above the grade layer, is refused.
    assert_eq!(
        refused(&mut project, move_to("p10", &first, 3)),
        OpError::OutOfList { at: 3, len: 2 }
    );
    assert_eq!(
        refused(&mut project, move_to("p10", &second, 2)),
        range("layer_above_grade")
    );
}

#[test]
fn the_grade_layer_is_never_added_taken_away_or_set_but_for_whether_it_is_shown() {
    let mut project = studio();
    let id = added(&mut project, "p10", pixels(1));
    assert_eq!(
        refused(
            &mut project,
            add("p10", new_layer(LayerContent::Grade), None)
        ),
        range("layer_kind")
    );
    assert_eq!(
        refused(
            &mut project,
            add("p10", Layer::new(GRADE_LAYER, pixels(2)), None)
        ),
        range("layer_kind")
    );
    assert_eq!(
        refused(&mut project, remove("p10", GRADE_LAYER)),
        range("layer_kind")
    );
    for change in [
        Change {
            opacity: Some(0.5),
            ..Change::default()
        },
        Change {
            name: Some("Grade".into()),
            ..Change::default()
        },
        Change {
            locked: Some(true),
            ..Change::default()
        },
        Change {
            mask: Some(Some(Mask {
                pixels: hash(3),
                enabled: true,
            })),
            ..Change::default()
        },
        Change {
            blend: Some(Composite::Add),
            ..Change::default()
        },
    ] {
        assert_eq!(
            refused(&mut project, set("p10", GRADE_LAYER, change)),
            range("layer_kind")
        );
    }
    applied(
        &mut project,
        set(
            "p10",
            GRADE_LAYER,
            Change {
                visible: Some(false),
                ..Change::default()
            },
        ),
    );
    assert!(!layer_of(&project, "p10", GRADE_LAYER).visible);
    // A content of another kind is refused.
    assert_eq!(
        refused(
            &mut project,
            set(
                "p10",
                &id,
                Change {
                    content: Some(smoothing()),
                    ..Change::default()
                },
            ),
        ),
        range("layer_kind")
    );
}

#[test]
fn every_refusal_of_a_stack_names_what_is_wrong() {
    let mut project = studio();
    let first = added(&mut project, "p10", pixels(1));
    let bad_pixels = |pixels: &str| {
        new_layer(LayerContent::Pixel {
            pixels: Hash(pixels.into()),
            transform: Affine::IDENTITY,
            retouch: false,
            generated: false,
        })
    };
    let transformed = |transform: Affine| {
        new_layer(LayerContent::Pixel {
            pixels: hash(1),
            transform,
            retouch: false,
            generated: false,
        })
    };
    let refusals = vec![
        (add("p10", bad_pixels("abc"), None), range("hash")),
        (
            add("p10", bad_pixels(&"AB".repeat(32)), None),
            range("hash"),
        ),
        (
            add(
                "p10",
                Layer {
                    opacity: 1.5,
                    ..new_layer(pixels(2))
                },
                None,
            ),
            range("layer_opacity"),
        ),
        (
            add(
                "p10",
                Layer {
                    opacity: f64::NAN,
                    ..new_layer(pixels(2))
                },
                None,
            ),
            range("layer_opacity"),
        ),
        (
            add(
                "p10",
                Layer {
                    name: "x".repeat(101),
                    ..new_layer(pixels(2))
                },
                None,
            ),
            range("label"),
        ),
        (
            add("p10", transformed(Affine([0.0; 6])), None),
            range("layer_transform"),
        ),
        (
            add(
                "p10",
                transformed(Affine([2.0e6, 0.0, 0.0, 1.0, 0.0, 0.0])),
                None,
            ),
            range("layer_transform"),
        ),
        (
            add(
                "p10",
                transformed(Affine([1.0, 0.0, 0.0, f64::INFINITY, 0.0, 0.0])),
                None,
            ),
            range("layer_transform"),
        ),
        (
            add(
                "p10",
                new_layer(LayerContent::Smooth(Smooth {
                    strength: 0.5,
                    texture: 0.5,
                    radius: 0.1,
                })),
                None,
            ),
            range("smooth"),
        ),
        (
            add(
                "p10",
                new_layer(LayerContent::Beauty(Box::new(Beauty {
                    smoothing: 0.9,
                    ..Beauty::styled(Style::Refined, 1.0)
                }))),
                None,
            ),
            range("beauty"),
        ),
        (
            add(
                "p10",
                new_layer(LayerContent::Reshape(Box::new(Reshape {
                    protect: 3,
                    ..Reshape::styled(Style::Natural, 1.0)
                }))),
                None,
            ),
            range("reshape"),
        ),
        (
            add(
                "p10",
                new_layer(LayerContent::Reshape(Box::new(Reshape {
                    band: Some([300.0, 100.0]),
                    ..Reshape::styled(Style::Natural, 1.0)
                }))),
                None,
            ),
            range("reshape"),
        ),
        (
            add("p10", new_layer(beauty(Some(Hash("beef".into())))), None),
            range("hash"),
        ),
        (
            add("p10", new_layer(adjust(Grade::default())), Some(2)),
            range("layer_above_grade"),
        ),
        (
            add("p10", new_layer(pixels(2)), Some(3)),
            OpError::OutOfList { at: 3, len: 2 },
        ),
        (
            add("p10", Layer::new(first.as_str(), pixels(2)), None),
            OpError::Taken {
                what: "layer",
                id: first.clone(),
            },
        ),
        (
            add("p10", Layer::new("y500", pixels(2)), None),
            OpError::Reserved { id: "y500".into() },
        ),
        (
            add("p10", Layer::new("$new", pixels(2)), None),
            OpError::Dollar { id: "$new".into() },
        ),
        (
            add("p99", new_layer(pixels(2)), None),
            OpError::Missing {
                what: "photo",
                id: "p99".into(),
            },
        ),
        (
            remove("p10", "y99"),
            OpError::Missing {
                what: "layer",
                id: "y99".into(),
            },
        ),
        (
            Op::SetPhotoSelection {
                photo: "p10".into(),
                selection: Some(Selection {
                    mask: Hash("zz".into()),
                }),
            },
            range("hash"),
        ),
        (
            Op::SetPhotoEffects {
                photo: "p10".into(),
                effects: Some(Effects {
                    sharpen: Some(Sharpen {
                        amount: 2.0,
                        ..SHARPEN_DEFAULT
                    }),
                    ..Effects::default()
                }),
            },
            range("effects"),
        ),
        (
            Op::AddNode {
                grade: Target::Layer {
                    photo: "p10".into(),
                    layer: first.clone(),
                },
                node: Node::corrector(""),
                index: None,
                links: vec![],
            },
            range("layer_grade"),
        ),
    ];
    for (op, error) in refusals {
        assert_eq!(refused(&mut project, op.clone()), error, "{op:?}");
    }
    // A second beauty layer, or a second reshape layer.
    added(&mut project, "p10", beauty(None));
    added(&mut project, "p10", reshape(None));
    assert_eq!(
        refused(&mut project, add("p10", new_layer(beauty(None)), None)),
        range("layer_unique")
    );
    assert_eq!(
        refused(&mut project, add("p10", new_layer(reshape(None)), None)),
        range("layer_unique")
    );
}

#[test]
fn every_refusal_of_the_layers_says_what_is_wrong_in_a_sentence_of_its_own() {
    let whats = [
        "hash",
        "layers",
        "layer_kind",
        "layer_opacity",
        "layer_transform",
        "layer_above_grade",
        "layer_unique",
        "layer_locked",
        "layer_grade",
        "layer_media",
        "smooth",
        "beauty",
        "reshape",
        "effects",
    ];
    let sentences: std::collections::HashSet<String> = whats
        .into_iter()
        .map(|what| range(what).to_string())
        .collect();
    assert_eq!(sentences.len(), whats.len());
    for what in whats {
        assert_ne!(
            range(what).to_string(),
            format!("the {what} is out of its range")
        );
    }
}

#[test]
fn a_look_given_whole_is_refused_where_its_stack_is_not_one() {
    let mut project = studio();
    let with = |layers: Vec<Layer>| Op::AddVersion {
        photo: "p10".into(),
        look: Some(Look {
            layers,
            ..Look::new("Layered")
        }),
        index: None,
    };
    let refusals = vec![
        (vec![Layer::new("y5", pixels(1))], range("layer_kind")),
        (vec![Layer::grade(), Layer::grade()], range("layer_kind")),
        (
            vec![
                Layer::new("y5", pixels(1)),
                Layer {
                    opacity: 0.5,
                    ..Layer::grade()
                },
            ],
            range("layer_kind"),
        ),
        (
            vec![
                Layer::new("y5", pixels(1)),
                Layer::new("y5", pixels(2)),
                Layer::grade(),
            ],
            OpError::Taken {
                what: "layer",
                id: "y5".into(),
            },
        ),
        (
            vec![Layer::new(GRADE_LAYER, pixels(1)), Layer::grade()],
            range("layer_kind"),
        ),
        (
            vec![Layer::new(String::new(), pixels(1)), Layer::grade()],
            OpError::NoId,
        ),
        (
            vec![Layer::grade(), Layer::new("y5", smoothing())],
            range("layer_above_grade"),
        ),
    ];
    for (layers, error) in refusals {
        assert_eq!(
            refused(&mut project, with(layers.clone())),
            error,
            "{layers:?}"
        );
    }
    // One of a stack that is one is kept, its ids as they are.
    let (done, _) = applied(
        &mut project,
        with(vec![Layer::new("y5", pixels(1)), Layer::grade()]),
    );
    let Op::AddVersion {
        look: Some(look), ..
    } = done
    else {
        panic!("{done:?}")
    };
    assert_eq!(look.layers, [Layer::new("y5", pixels(1)), Layer::grade()]);
}

#[test]
fn a_version_has_at_most_100_layers_beside_the_grade_layer() {
    let mut project = studio();
    for n in 0..MOST_LAYERS {
        let n = u8::try_from(n % 250).unwrap();
        apply(&mut project, add("p10", new_layer(pixels(n)), None)).unwrap();
    }
    assert_eq!(version(&project, "p10").layers.len(), MOST_LAYERS + 1);
    assert_eq!(
        refused(&mut project, add("p10", new_layer(pixels(1)), None)),
        range("layers")
    );
    valid(&project);
}

#[test]
fn a_locked_layer_keeps_its_mask_opacity_blend_and_content_but_takes_an_analysis() {
    let mut project = studio();
    let id = added(&mut project, "p10", beauty(Some(hash(1))));
    applied(
        &mut project,
        set(
            "p10",
            &id,
            Change {
                locked: Some(true),
                ..Change::default()
            },
        ),
    );
    let smoother = LayerContent::Beauty(Box::new(Beauty {
        analysis: Some(hash(1)),
        smoothing: 0.5,
        ..Beauty::styled(Style::Natural, 1.0)
    }));
    for change in [
        Change {
            opacity: Some(0.5),
            ..Change::default()
        },
        Change {
            blend: Some(Composite::Lighten),
            ..Change::default()
        },
        Change {
            mask: Some(Some(Mask {
                pixels: hash(4),
                enabled: true,
            })),
            ..Change::default()
        },
        Change {
            mask: Some(None),
            ..Change::default()
        },
        Change {
            content: Some(smoother.clone()),
            ..Change::default()
        },
    ] {
        assert_eq!(
            refused(&mut project, set("p10", &id, change)),
            range("layer_locked")
        );
    }
    assert_eq!(
        refused(&mut project, remove("p10", &id)),
        range("layer_locked")
    );
    // Its analysis changes, as the engine fills it in: a content that differs in it alone.
    let (done, _) = applied(
        &mut project,
        set(
            "p10",
            &id,
            Change {
                content: Some(beauty(Some(hash(2)))),
                ..Change::default()
            },
        ),
    );
    assert_eq!(
        done,
        set(
            "p10",
            &id,
            Change {
                content: Some(beauty(Some(hash(2)))),
                ..Change::default()
            },
        )
    );
    assert_eq!(
        layer_of(&project, "p10", &id).content.analysis(),
        Some(&hash(2))
    );
    // Its name and whether it is shown change.
    applied(
        &mut project,
        set(
            "p10",
            &id,
            Change {
                name: Some("Skin".into()),
                visible: Some(false),
                ..Change::default()
            },
        ),
    );
    // Unlocked and set in one change, and set and locked in one: the inverse of each is taken.
    let (_, inverse) = applied(
        &mut project,
        set(
            "p10",
            &id,
            Change {
                locked: Some(false),
                opacity: Some(0.5),
                ..Change::default()
            },
        ),
    );
    assert_eq!(
        inverse,
        set(
            "p10",
            &id,
            Change {
                opacity: Some(1.0),
                locked: Some(true),
                ..Change::default()
            },
        )
    );
    assert_eq!(layer_of(&project, "p10", &id).opacity, 0.5);
    // A layer is not added locked: its inverse, which takes it away, would be refused.
    assert_eq!(
        refused(
            &mut project,
            add(
                "p10",
                Layer {
                    locked: true,
                    ..new_layer(pixels(3))
                },
                None,
            ),
        ),
        range("layer_locked")
    );
}

#[test]
fn a_beauty_or_reshape_content_of_no_analysis_keeps_the_layers_own_and_is_done_with_it() {
    let mut project = studio();
    let beauty_layer = added(&mut project, "p10", beauty(Some(hash(1))));
    let reshape_layer = added(&mut project, "p10", reshape(Some(hash(1))));
    let smoother = Beauty {
        smoothing: 0.5,
        ..Beauty::styled(Style::Natural, 1.0)
    };
    let (done, inverse) = applied(
        &mut project,
        set(
            "p10",
            &beauty_layer,
            Change {
                content: Some(LayerContent::Beauty(Box::new(smoother.clone()))),
                ..Change::default()
            },
        ),
    );
    let kept = LayerContent::Beauty(Box::new(Beauty {
        analysis: Some(hash(1)),
        ..smoother
    }));
    assert_eq!(layer_of(&project, "p10", &beauty_layer).content, kept);
    assert_eq!(
        done,
        set(
            "p10",
            &beauty_layer,
            Change {
                content: Some(kept),
                ..Change::default()
            },
        ),
        "the done names the analysis that the layer kept"
    );
    assert_eq!(
        inverse,
        set(
            "p10",
            &beauty_layer,
            Change {
                content: Some(beauty(Some(hash(1)))),
                ..Change::default()
            },
        )
    );
    // So does a reshape layer.
    let legs = Reshape {
        legs: 0.5,
        ..Reshape::styled(Style::Natural, 1.0)
    };
    applied(
        &mut project,
        set(
            "p10",
            &reshape_layer,
            Change {
                content: Some(LayerContent::Reshape(Box::new(legs))),
                ..Change::default()
            },
        ),
    );
    assert_eq!(
        layer_of(&project, "p10", &reshape_layer).content.analysis(),
        Some(&hash(1))
    );
    // A content of no analysis as the layer is, but for it, changes nothing and makes no step.
    let same = set(
        "p10",
        &beauty_layer,
        Change {
            content: Some(LayerContent::Beauty(Box::new(Beauty {
                smoothing: 0.5,
                ..Beauty::styled(Style::Natural, 1.0)
            }))),
            ..Change::default()
        },
    );
    assert_eq!(nothing_done(&project, same), Some(TransactionError::Empty));
}

#[test]
fn set_photo_selection_and_set_photo_effects_set_them_whole_and_effects_of_no_group_are_none() {
    let mut project = studio();
    let select = |selection: Option<Selection>| Op::SetPhotoSelection {
        photo: "p10".into(),
        selection,
    };
    let (done, inverse) = applied(&mut project, select(Some(Selection { mask: hash(3) })));
    assert_eq!(done, select(Some(Selection { mask: hash(3) })));
    assert_eq!(inverse, select(None));
    assert_eq!(
        version(&project, "p10").selection,
        Some(Selection { mask: hash(3) })
    );
    applied(&mut project, select(None));
    assert_eq!(version(&project, "p10").selection, None);
    let effects = |effects: Option<Effects>| Op::SetPhotoEffects {
        photo: "p10".into(),
        effects,
    };
    let grain = Effects {
        grain: Some(GRAIN_DEFAULT),
        ..Effects::default()
    };
    let (_, inverse) = applied(&mut project, effects(Some(grain.clone())));
    assert_eq!(inverse, effects(None));
    assert_eq!(version(&project, "p10").effects, Some(grain.clone()));
    // Effects of no group are kept, and done, as none.
    let (done, inverse) = applied(&mut project, effects(Some(Effects::default())));
    assert_eq!(done, effects(None));
    assert_eq!(inverse, effects(Some(grain)));
    assert_eq!(version(&project, "p10").effects, None);
    // Both must be written.
    for text in [
        json!({"op": "set_photo_selection", "photo": "p10"}),
        json!({"op": "set_photo_effects", "photo": "p10"}),
    ] {
        assert!(serde_json::from_value::<Op>(text).is_err());
    }
    let none: Op =
        serde_json::from_value(json!({"op": "set_photo_effects", "photo": "p10", "effects": null}))
            .unwrap();
    assert_eq!(none, effects(None));
}

#[test]
fn a_version_with_layers_or_a_selection_keeps_the_still_that_it_starts_from() {
    let mut project = studio();
    let to_m6 = || Op::SetVersion {
        photo: "p10".into(),
        index: 0,
        name: None,
        media: Some(Some("m6".into())),
        live_video: None,
        preset: None,
    };
    let id = added(&mut project, "p10", pixels(1));
    assert_eq!(refused(&mut project, to_m6()), range("layer_media"));
    applied(&mut project, remove("p10", &id));
    applied(
        &mut project,
        Op::SetPhotoSelection {
            photo: "p10".into(),
            selection: Some(Selection { mask: hash(2) }),
        },
    );
    assert_eq!(refused(&mut project, to_m6()), range("layer_media"));
    applied(
        &mut project,
        Op::SetPhotoSelection {
            photo: "p10".into(),
            selection: None,
        },
    );
    applied(&mut project, to_m6());
    assert_eq!(version(&project, "p10").media.as_deref(), Some("m6"));
}

#[test]
fn the_legs_grow_the_picture_that_a_crop_may_reach_into_whether_the_layer_is_shown_or_not() {
    let mut project = studio();
    // The legs stretched over rows 100 to 300 at a half: 0.12 × 0.5 × 200 = 12 rows more.
    let legs = Reshape {
        legs: 0.5,
        band: Some([100.0, 300.0]),
        person: Some("b1".into()),
        edited: vec![ReshapeItem::Legs],
        ..Reshape::styled(Style::Natural, 1.0)
    };
    let id = added(
        &mut project,
        "p10",
        LayerContent::Reshape(Box::new(legs.clone())),
    );
    assert_eq!(growth(version(&project, "p10")), 12);
    let tall = Frame {
        crop: Some(Rect {
            x: 0.0,
            y: 0.0,
            width: 600.0,
            height: 412.0,
        }),
        ..Frame::default()
    };
    applied(
        &mut project,
        Op::SetPhotoFrame {
            photo: "p10".into(),
            frame: tall.clone(),
        },
    );
    // Hidden, the layer still grows the picture: nothing is refused.
    applied(
        &mut project,
        set(
            "p10",
            &id,
            Change {
                visible: Some(false),
                ..Change::default()
            },
        ),
    );
    assert_eq!(growth(version(&project, "p10")), 12);
    // Taken away, or with shorter legs, it would leave the crop off the picture.
    assert_eq!(
        refused(&mut project, remove("p10", &id)),
        range("photo_frame")
    );
    let shorter = Reshape { legs: 0.25, ..legs };
    assert_eq!(
        refused(
            &mut project,
            set(
                "p10",
                &id,
                Change {
                    content: Some(LayerContent::Reshape(Box::new(shorter))),
                    ..Change::default()
                },
            ),
        ),
        range("photo_frame")
    );
    // A crop past the grown picture is refused.
    let taller = Frame {
        crop: Some(Rect {
            height: 413.0,
            ..tall.crop.unwrap()
        }),
        ..Frame::default()
    };
    assert_eq!(
        refused(
            &mut project,
            Op::SetPhotoFrame {
                photo: "p10".into(),
                frame: taller,
            },
        ),
        range("photo_frame")
    );
}

// ---------------------------------------------------------------------------------------------
// The grade of an adjustment layer
// ---------------------------------------------------------------------------------------------

#[test]
fn the_grade_of_an_adjustment_layer_is_changed_by_the_operations_of_grades_without_keys() {
    let mut project = studio();
    let id = added(&mut project, "p10", adjust(Grade::default()));
    let target = Target::Layer {
        photo: "p10".into(),
        layer: id.clone(),
    };
    let written = serde_json::to_value(&target).unwrap();
    assert_eq!(
        written,
        json!({"level": "layer", "photo": "p10", "layer": id.as_str()})
    );
    assert_eq!(serde_json::from_value::<Target>(written).unwrap(), target);
    let (done, _) = applied(
        &mut project,
        Op::AddNode {
            grade: target.clone(),
            node: Node::corrector(""),
            index: None,
            links: vec![Link::rgb("source", ""), Link::rgb("", "output")],
        },
    );
    let Op::AddNode { node, .. } = done else {
        panic!("{done:?}")
    };
    let grade = adjust_grade(&project, "p10", &id).unwrap();
    assert_eq!(grade.nodes.len(), 1);
    assert_eq!(grade.nodes[0].id, node.id);
    assert!(grade.is_complete());
    // The version's own grade is as it was.
    assert_eq!(version(&project, "p10").grade, Grade::default());
    applied(
        &mut project,
        Op::SetNode {
            grade: target.clone(),
            id: node.id.clone(),
            label: Some("Warm".into()),
            enabled: None,
            locked: None,
            pos: None,
            params: Some(json!({"primaries": {"saturation": 70}})),
        },
    );
    // Keys are refused, as a photo's are.
    let keys = Param::Keys(vec![
        Key {
            frame: 0,
            value: 40.0,
            interp: Interp::Linear,
        },
        Key {
            frame: 10,
            value: 60.0,
            interp: Interp::Linear,
        },
    ]);
    assert_eq!(
        refused(
            &mut project,
            Op::SetKeys {
                grade: target.clone(),
                id: node.id.clone(),
                path: "primaries.saturation".into(),
                param: keys,
            },
        ),
        range("photo_keys")
    );
    // Of a layer that is not there, or locked.
    assert_eq!(
        refused(
            &mut project,
            Op::SetGrade {
                grade: Target::Layer {
                    photo: "p10".into(),
                    layer: "y99".into(),
                },
                value: Grade::default(),
            },
        ),
        OpError::Missing {
            what: "layer",
            id: "y99".into(),
        }
    );
    applied(
        &mut project,
        set(
            "p10",
            &id,
            Change {
                locked: Some(true),
                ..Change::default()
            },
        ),
    );
    assert_eq!(
        refused(
            &mut project,
            Op::SetGrade {
                grade: target,
                value: Grade::default(),
            },
        ),
        range("layer_locked")
    );
}

#[test]
fn the_sliders_of_the_photo_tab_with_a_layer_make_the_node_of_that_layers_grade_first() {
    let mut project = studio();
    let id = added(&mut project, "p10", adjust(one_corrector("n7")));
    let sliders = |exposure: f64, layer: Option<&str>| Edit::SetPhotoBasic {
        photo: "p10".into(),
        settings: BasicChange {
            exposure: Some(exposure),
            ..BasicChange::default()
        },
        layer: layer.map(Into::into),
    };
    let made = expand(&mut project, sliders(0.5, Some(&id))).unwrap();
    assert_eq!(names(&made.done), ["add_node"]);
    valid(&project);
    let grade = adjust_grade(&project, "p10", &id).unwrap();
    let tab = grade.photo_node().expect("a node of the Photo tab").clone();
    assert_eq!(tab.kind.kind(), Kind::Photo);
    assert_eq!(grade.nodes[1].id, "n7");
    assert!(grade.is_complete());
    // The version's own grade has none.
    assert_eq!(version(&project, "p10").grade, Grade::default());
    // Moved again, it is set where it is.
    let again = expand(&mut project, sliders(1.0, Some(&id))).unwrap();
    assert_eq!(names(&again.done), ["set_node"]);
    let grade = adjust_grade(&project, "p10", &id).unwrap();
    assert_eq!(
        grade.photo_node().map(|node| node.id.as_str()),
        Some(tab.id.as_str())
    );
    // Of a pixel layer it is refused.
    let pixel_layer = added(&mut project, "p10", pixels(1));
    let before = project.clone();
    assert_eq!(
        expand(&mut project, sliders(0.5, Some(&pixel_layer))).map(|_| ()),
        Err(EditError::Op(range("layer_grade")))
    );
    assert_eq!(project, before);
    // It is read with its layer, and without one as before.
    let edit: Edit = serde_json::from_value(json!({
        "edit": "set_photo_basic", "photo": "p10", "settings": {"exposure": 1}, "layer": id.as_str(),
    }))
    .unwrap();
    assert_eq!(edit, sliders(1.0, Some(&id)));
    let written = serde_json::to_value(sliders(1.0, None)).unwrap();
    assert_eq!(written.get("layer"), None);
}

// ---------------------------------------------------------------------------------------------
// Copy settings
// ---------------------------------------------------------------------------------------------

#[test]
fn copy_settings_pastes_the_lens_the_effects_and_the_beauty_and_reshape_layers_where_they_change() {
    let mut project = studio();
    let lens = Lens {
        manual_distortion: 0.25,
        ..Lens::default()
    };
    let effects = Effects {
        grain: Some(GRAIN_DEFAULT),
        ..Effects::default()
    };
    apply(
        &mut project,
        Op::SetPhotoLens {
            photo: "p10".into(),
            lens: Some(lens.clone()),
        },
    )
    .unwrap();
    apply(
        &mut project,
        Op::SetPhotoEffects {
            photo: "p10".into(),
            effects: Some(effects.clone()),
        },
    )
    .unwrap();
    let own_beauty = Beauty {
        analysis: Some(hash(7)),
        faces: vec![FaceBeauty {
            face: "f1".into(),
            off: false,
            smoothing: Some(0.5),
            brighten: None,
            eyes: None,
            teeth: None,
        }],
        spots: vec![Spot {
            x: 10.0,
            y: 20.0,
            radius: 3.0,
        }],
        ..Beauty::styled(Style::Natural, 1.0)
    };
    let own_reshape = Reshape {
        analysis: Some(hash(7)),
        legs: 0.5,
        band: Some([100.0, 300.0]),
        person: Some("b1".into()),
        faces: vec![FaceShape {
            face: "f1".into(),
            off: true,
            eyes: None,
            face_slim: None,
            chin: None,
        }],
        ..Reshape::styled(Style::Natural, 1.0)
    };
    added(
        &mut project,
        "p10",
        LayerContent::Beauty(Box::new(own_beauty.clone())),
    );
    added(
        &mut project,
        "p10",
        LayerContent::Reshape(Box::new(own_reshape.clone())),
    );
    let settings = Settings {
        lens: Some(Some(lens.clone())),
        effects: Some(Some(effects.clone())),
        beauty: Some(Some(own_beauty.copied())),
        reshape: Some(Some(own_reshape.copied())),
        ..Settings::default()
    };
    // Onto a photo of none of them: each made, the layers new, of none of what is of a picture.
    let pasted = expand(&mut project, paste(&["p12"], settings.clone())).unwrap();
    assert_eq!(
        names(&pasted.done),
        [
            "set_photo_lens",
            "set_photo_effects",
            "add_layer",
            "add_layer"
        ]
    );
    valid(&project);
    let look = version(&project, "p12");
    assert_eq!(look.lens.as_ref(), Some(&lens));
    assert_eq!(look.effects.as_ref(), Some(&effects));
    assert_eq!(kinds(&project, "p12"), ["beauty", "reshape", "grade"]);
    assert_eq!(
        look.layers[0].content,
        LayerContent::Beauty(Box::new(Beauty::from_copy(&own_beauty.copied())))
    );
    let LayerContent::Reshape(made) = &look.layers[1].content else {
        panic!("a reshape layer")
    };
    assert_eq!(
        (
            made.analysis.as_ref(),
            made.band,
            made.person.as_ref(),
            made.legs
        ),
        (None, None, None, 0.5)
    );
    assert_eq!(made.faces, [] as [FaceShape; 0]);
    // Onto the photo copied: its own layers keep what is of its picture, the spots dropped.
    let onto_itself = expand(&mut project, paste(&["p10"], settings.clone())).unwrap();
    assert_eq!(names(&onto_itself.done), ["set_layer"]);
    let LayerContent::Beauty(kept) = &version(&project, "p10").layers[0].content else {
        panic!("a beauty layer")
    };
    assert_eq!(kept.analysis, Some(hash(7)));
    assert_eq!(kept.faces, own_beauty.faces);
    assert_eq!(kept.spots, [] as [Spot; 0]);
    let again = expand(&mut project, paste(&["p10"], settings)).unwrap();
    assert_eq!(again.done, [] as [Op; 0]);
    // Of none, the layers are taken away, and the stack with them; effects of no group are none.
    let none = Settings {
        lens: Some(None),
        effects: Some(Some(Effects::default())),
        beauty: Some(None),
        reshape: Some(None),
        ..Settings::default()
    };
    let taken = expand(&mut project, paste(&["p12"], none)).unwrap();
    assert_eq!(
        names(&taken.done),
        [
            "set_photo_lens",
            "set_photo_effects",
            "remove_layer",
            "remove_layer"
        ]
    );
    let look = version(&project, "p12");
    assert_eq!((look.lens.as_ref(), look.effects.as_ref()), (None, None));
    assert_eq!(look.layers, [] as [Layer; 0]);
    valid(&project);
}

#[test]
fn a_frame_pasted_with_a_reshape_layer_is_put_on_the_picture_as_its_legs_grow_it() {
    let mut project = studio();
    let legs = Reshape {
        legs: 0.5,
        band: Some([100.0, 300.0]),
        person: Some("b1".into()),
        ..Reshape::styled(Style::Natural, 1.0)
    };
    added(
        &mut project,
        "p10",
        LayerContent::Reshape(Box::new(legs.clone())),
    );
    added(
        &mut project,
        "p12",
        LayerContent::Reshape(Box::new(legs.clone())),
    );
    let tall = Frame {
        crop: Some(Rect {
            x: 0.0,
            y: 0.0,
            width: 600.0,
            height: 412.0,
        }),
        ..Frame::default()
    };
    applied(
        &mut project,
        Op::SetPhotoFrame {
            photo: "p12".into(),
            frame: tall.clone(),
        },
    );
    // p12, cropped into the rows its legs add, is given p10's settings without the legs and the
    // whole frame of a picture that is not grown: the frame goes first, the legs after it.
    let settings = Settings {
        frame: Some(CopiedFrame::of(&Frame::default(), 600, 400)),
        reshape: Some(Some(Reshape { legs: 0.0, ..legs }.copied())),
        ..Settings::default()
    };
    let pasted = expand(&mut project, paste(&["p12"], settings)).unwrap();
    assert_eq!(names(&pasted.done), ["set_photo_frame", "set_layer"]);
    assert_eq!(version(&project, "p12").frame, Frame::default());
    assert_eq!(growth(version(&project, "p12")), 0);
    valid(&project);
    // And the other way: the legs first, then the frame on the picture that they grow.
    let back = Settings {
        frame: Some(CopiedFrame::of(&tall, 600, 412)),
        reshape: Some(Some(version_reshape(&project, "p10").copied())),
        ..Settings::default()
    };
    let pasted = expand(&mut project, paste(&["p12"], back)).unwrap();
    assert_eq!(names(&pasted.done), ["set_layer", "set_photo_frame"]);
    assert_eq!(version(&project, "p12").frame, tall);
    valid(&project);
}

/// The reshape layer of the current version of `photo`.
fn version_reshape<'a>(project: &'a Project, photo: &str) -> &'a Reshape {
    version(project, photo)
        .layers
        .iter()
        .find_map(|layer| match &layer.content {
            LayerContent::Reshape(reshape) => Some(&**reshape),
            _ => None,
        })
        .unwrap()
}

#[test]
fn settings_are_checked_with_their_new_parts() {
    let range_of = |mut settings: Settings| settings.check();
    assert_eq!(
        range_of(Settings {
            lens: Some(Some(Lens {
                distortion: 3.0,
                ..Lens::default()
            })),
            ..Settings::default()
        }),
        Err(range("lens"))
    );
    assert_eq!(
        range_of(Settings {
            effects: Some(Some(Effects {
                grain: Some(clavilux_model::photo_effects::Grain {
                    amount: -0.5,
                    ..GRAIN_DEFAULT
                }),
                ..Effects::default()
            })),
            ..Settings::default()
        }),
        Err(range("effects"))
    );
    let mut copy = Beauty::styled(Style::Refined, 1.0).copied();
    copy.texture = 0.5;
    assert_eq!(
        range_of(Settings {
            beauty: Some(Some(copy)),
            ..Settings::default()
        }),
        Err(range("beauty"))
    );
    let mut copy = Reshape::styled(Style::Refined, 1.0).copied();
    copy.chin = -1.5;
    assert_eq!(
        range_of(Settings {
            reshape: Some(Some(copy)),
            ..Settings::default()
        }),
        Err(range("reshape"))
    );
    // Each is read as a client writes it, `null` apart from left out.
    let read: Settings = serde_json::from_value(json!({"lens": null, "beauty": null})).unwrap();
    assert_eq!(
        (read.lens, read.beauty, read.effects),
        (Some(None), Some(None), None)
    );
}

// ---------------------------------------------------------------------------------------------
// Beauty, reshaping and analyses
// ---------------------------------------------------------------------------------------------

#[test]
fn the_legs_grow_the_picture_by_twelve_hundredths_of_their_band_at_most() {
    let at = |legs: f64, band: Option<[f64; 2]>| {
        Reshape {
            legs,
            band,
            ..Reshape::styled(Style::Natural, 1.0)
        }
        .grow()
    };
    assert_eq!(at(0.5, Some([100.0, 600.0])), 30);
    assert_eq!(at(1.0, Some([0.0, 1000.0])), 120);
    // Rounded: 0.12 × 0.3 × 250 = 9.
    assert_eq!(at(0.3, Some([50.0, 300.0])), 9);
    assert_eq!(at(1.0, None), 0);
    assert_eq!(at(0.0, Some([0.0, 1000.0])), 0);
}

#[test]
fn one_click_gives_each_item_the_value_of_its_style_times_the_strength_within_its_cap() {
    let natural = Beauty::styled(Style::Natural, 1.0);
    assert_eq!(
        [
            natural.smoothing,
            natural.texture,
            natural.brighten,
            natural.eyes,
            natural.teeth
        ],
        [0.35, 1.0, 0.15, 0.25, 0.30]
    );
    assert_eq!((natural.blemishes, natural.moles), (Blemishes::Red, false));
    let refined = Beauty::styled(Style::Refined, 1.0);
    assert_eq!(
        [
            refined.smoothing,
            refined.texture,
            refined.brighten,
            refined.eyes,
            refined.teeth
        ],
        [0.60, 0.90, 0.30, 0.45, 0.50]
    );
    assert_eq!(refined.blemishes, Blemishes::RedAndDark);
    // At half the strength, each is half as much, but the texture.
    let half = Beauty::styled(Style::Refined, 0.5);
    assert_eq!(
        [
            half.smoothing,
            half.texture,
            half.brighten,
            half.eyes,
            half.teeth
        ],
        [0.60 * 0.5, 0.90, 0.30 * 0.5, 0.45 * 0.5, 0.50 * 0.5]
    );
    assert_eq!(half.check(), Ok(()));
    // The face alone is reshaped: its eyes and its width.
    let shapes = |style| {
        let made = Reshape::styled(style, 1.0);
        [made.eyes, made.face, made.chin, made.body, made.legs]
    };
    assert_eq!(shapes(Style::Natural), [0.20, 0.20, 0.0, 0.0, 0.0]);
    assert_eq!(shapes(Style::Refined), [0.40, 0.40, 0.0, 0.0, 0.0]);
    assert_eq!(Reshape::styled(Style::Refined, 1.0).check(), Ok(()));
}

#[test]
fn a_new_style_or_strength_keeps_the_items_set_by_hand() {
    let mine = Beauty {
        smoothing: 0.8,
        edited: vec![BeautyItem::Smoothing],
        ..Beauty::styled(Style::Natural, 1.0)
    };
    let refined = mine.restyled(Some(Style::Refined), 1.0);
    assert_eq!(refined.style, Some(Style::Refined));
    assert_eq!((refined.smoothing, refined.brighten), (0.8, 0.30));
    assert_eq!(refined.blemishes, Blemishes::RedAndDark);
    // With no style, every item is kept; the strength is told.
    let unstyled = mine.restyled(None, 0.5);
    assert_eq!(
        unstyled,
        Beauty {
            style: None,
            strength: 0.5,
            ..mine.clone()
        }
    );
    let shape = Reshape {
        legs: 0.6,
        band: Some([10.0, 20.0]),
        edited: vec![ReshapeItem::Legs],
        ..Reshape::styled(Style::Natural, 1.0)
    };
    let stronger = shape.restyled(Some(Style::Refined), 0.5);
    assert_eq!(
        (stronger.eyes, stronger.face, stronger.legs),
        (0.40 * 0.5, 0.40 * 0.5, 0.6)
    );
    assert_eq!(stronger.band, Some([10.0, 20.0]));
    // A copy of the settings makes a layer of them, of nothing of a picture.
    let copied = Beauty::from_copy(&mine.copied());
    assert_eq!(copied, mine);
    let shaped = Reshape::from_copy(&shape.copied());
    assert_eq!(
        shaped,
        Reshape {
            band: None,
            ..shape
        }
    );
}

/// An analysis of a picture of `picture` pixels, turned upright by `upright`, with `people`.
fn analysis(picture: [u32; 2], upright: [u32; 2], people: Vec<Person>) -> Analysis {
    Analysis {
        version: ANALYSIS_VERSION,
        key: "ab".repeat(32),
        picture,
        upright,
        models: std::collections::BTreeMap::new(),
        faces: vec![],
        people,
        parts: None,
    }
}

/// A person `id` of a rectangle of `size` pixels whose hips are at stored columns `hips` and
/// ankles at `ankles`, the ankles as visible as `visible`.
fn person(id: &str, size: f64, hips: [f64; 2], ankles: [f64; 2], visible: f64) -> Person {
    let mut keypoints = vec![[0.0, 0.0, 1.0, 1.0]; 33];
    keypoints[23] = [hips[0], 500.0, 0.9, 1.0];
    keypoints[24] = [hips[1], 520.0, 0.9, 1.0];
    keypoints[27] = [ankles[0], 500.0, visible, 1.0];
    keypoints[28] = [ankles[1], 520.0, visible, 1.0];
    Person {
        id: id.into(),
        score: 0.9,
        rect: [0.0, 0.0, size, size],
        keypoints,
        mask: None,
    }
}

#[test]
fn the_band_of_the_legs_is_in_rows_of_the_picture_turned_upright() {
    // Stored 400 wide and 1000 high, turned a quarter clockwise to be upright: a row of the
    // upright picture is a column of the picture as it is stored.
    let turned = analysis(
        [400, 1000],
        [1, 0],
        vec![
            person("b1", 300.0, [200.0, 220.0], [700.0, 720.0], 0.9),
            person("b2", 100.0, [100.0, 100.0], [300.0, 300.0], 0.9),
        ],
    );
    assert_eq!(turned.upright_of([200.0, 500.0]), [500.0, 200.0]);
    // The hips at row 210, the ankles at 710: the legs 500 rows long, the band from a tenth down.
    assert_eq!(band_of(&turned, None), Some(([260.0, 710.0], "b1".into())));
    assert_eq!(
        band_of(&turned, Some("b2")),
        Some(([120.0, 300.0], "b2".into()))
    );
    assert_eq!(band_of(&turned, Some("b9")), None);
    // An ankle hardly seen, or ankles above the hips, give none.
    let hidden = analysis(
        [400, 1000],
        [1, 0],
        vec![person("b1", 300.0, [200.0, 220.0], [700.0, 720.0], 0.3)],
    );
    assert_eq!(band_of(&hidden, None), None);
    let upside = analysis(
        [400, 1000],
        [1, 0],
        vec![person("b1", 300.0, [700.0, 720.0], [200.0, 220.0], 0.9)],
    );
    assert_eq!(band_of(&upside, None), None);
    // Of a picture stored upright, the rows are its own: the hips at row 310, the ankles at 810.
    let mut standing = person("b1", 300.0, [0.0, 0.0], [0.0, 0.0], 0.9);
    standing.keypoints[23] = [100.0, 300.0, 0.9, 1.0];
    standing.keypoints[24] = [120.0, 320.0, 0.9, 1.0];
    standing.keypoints[27] = [100.0, 800.0, 0.9, 1.0];
    standing.keypoints[28] = [120.0, 820.0, 0.9, 1.0];
    let plain = analysis([400, 1000], [0, 0], vec![standing]);
    assert_eq!(band_of(&plain, None), Some(([360.0, 810.0], "b1".into())));
}

#[test]
fn an_analysis_names_the_masks_of_its_people_and_its_parts_and_is_read_as_it_is_written() {
    let mut masked = person("b1", 10.0, [1.0, 1.0], [2.0, 2.0], 1.0);
    masked.mask = Some(hash(1));
    let mut made = analysis([10, 10], [0, 0], vec![masked]);
    made.parts = Some(clavilux_model::photo_analysis::Parts {
        background: hash(2),
        hair: hash(3),
        body_skin: hash(4),
        face_skin: hash(5),
        clothes: hash(6),
        others: hash(7),
    });
    assert_eq!(
        made.sets(),
        [
            &hash(1),
            &hash(2),
            &hash(3),
            &hash(4),
            &hash(5),
            &hash(6),
            &hash(7)
        ]
    );
    assert_eq!(made.person("b1").map(|p| p.id.as_str()), Some("b1"));
    assert_eq!(made.face("f1"), None);
    let text = serde_json::to_string(&made).unwrap();
    assert_eq!(serde_json::from_str::<Analysis>(&text).unwrap(), made);
}

// ---------------------------------------------------------------------------------------------
// Hashes and steps
// ---------------------------------------------------------------------------------------------

#[test]
fn every_hash_that_an_operation_names_is_given_with_what_its_place_needs() {
    let masked = Layer {
        mask: Some(Mask {
            pixels: hash(2),
            enabled: true,
        }),
        ..new_layer(pixels(1))
    };
    assert_eq!(
        hashes_of_op(&add("p10", masked.clone(), None)),
        [(&hash(1), Needs::Pixel), (&hash(2), Needs::Mask)]
    );
    let frozen = new_layer(LayerContent::Liquify {
        field: hash(3),
        freeze: Some(hash(4)),
    });
    assert_eq!(
        hashes_of_op(&add("p10", frozen.clone(), None)),
        [(&hash(3), Needs::Field), (&hash(4), Needs::Freeze)]
    );
    let analysed = add("p10", new_layer(beauty(Some(hash(5)))), None);
    assert_eq!(hashes_of_op(&analysed), [(&hash(5), Needs::Analysis)]);
    let set_both = set(
        "p10",
        "y20",
        Change {
            content: Some(reshape(Some(hash(6)))),
            mask: Some(Some(Mask {
                pixels: hash(7),
                enabled: false,
            })),
            ..Change::default()
        },
    );
    assert_eq!(
        hashes_of_op(&set_both),
        [(&hash(6), Needs::Analysis), (&hash(7), Needs::Mask)]
    );
    let unmasked = set(
        "p10",
        "y20",
        Change {
            mask: Some(None),
            ..Change::default()
        },
    );
    assert_eq!(hashes_of_op(&unmasked), [] as [(&Hash, Needs); 0]);
    let selected = Op::SetPhotoSelection {
        photo: "p10".into(),
        selection: Some(Selection { mask: hash(8) }),
    };
    assert_eq!(hashes_of_op(&selected), [(&hash(8), Needs::Mask)]);
    // Looks carried whole: of a version added, and of photos added.
    let look = Look {
        layers: vec![masked, frozen, Layer::grade()],
        selection: Some(Selection { mask: hash(9) }),
        ..Look::new("Layered")
    };
    let all = [
        (&hash(1), Needs::Pixel),
        (&hash(2), Needs::Mask),
        (&hash(3), Needs::Field),
        (&hash(4), Needs::Freeze),
        (&hash(9), Needs::Mask),
    ];
    let version_added = Op::AddVersion {
        photo: "p10".into(),
        look: Some(look.clone()),
        index: None,
    };
    assert_eq!(hashes_of_op(&version_added), all);
    let mut photo = Photo::new("", "m5");
    photo.versions[0] = look.clone();
    let photos_added = Op::AddPhotos {
        photos: vec![PhotoPlace {
            photo,
            index: None,
            albums: vec![],
        }],
    };
    assert_eq!(hashes_of_op(&photos_added), all);
    assert_eq!(
        hashes(&look),
        [&hash(1), &hash(2), &hash(3), &hash(4), &hash(9)]
    );
    // The others name none.
    for op in [
        remove("p10", "y20"),
        move_to("p10", "y20", 0),
        Op::SetPhotoEffects {
            photo: "p10".into(),
            effects: None,
        },
    ] {
        assert_eq!(hashes_of_op(&op), [] as [(&Hash, Needs); 0], "{op:?}");
    }
}

#[test]
fn the_steps_of_a_history_are_those_that_can_be_undone_and_redone_each_done_and_its_inverse() {
    let mut history = History::new(studio());
    history
        .apply(vec![add("p10", new_layer(pixels(1)), None)], "desktop")
        .unwrap();
    history
        .apply(
            vec![set(
                "p10",
                "y20",
                Change {
                    opacity: Some(0.5),
                    ..Change::default()
                },
            )],
            "desktop",
        )
        .unwrap();
    history.undo("desktop").unwrap().unwrap();
    let steps: Vec<Op> = history.steps().cloned().collect();
    assert_eq!(
        steps,
        [
            add("p10", Layer::new("y20", pixels(1)), Some(0)),
            remove("p10", "y20"),
            set(
                "p10",
                "y20",
                Change {
                    opacity: Some(0.5),
                    ..Change::default()
                },
            ),
            set(
                "p10",
                "y20",
                Change {
                    opacity: Some(1.0),
                    ..Change::default()
                },
            ),
        ]
    );
    // A new step lets go of what could be redone.
    history
        .apply(
            vec![Op::SetPhotoSelection {
                photo: "p10".into(),
                selection: Some(Selection { mask: hash(2) }),
            }],
            "desktop",
        )
        .unwrap();
    assert_eq!(history.steps().count(), 4);
}
