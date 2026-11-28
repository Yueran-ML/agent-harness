//! The photos of a project, their versions and the albums that they are kept in (schema 6): what
//! each operation does, what it gives back as done and as its inverse, what it refuses, how the
//! grade of a photo is changed by the operations and edits of grades, and how the sliders of the
//! Photo tab make and set its node of the Photo tab, first in its grade.
//!
//! Bounds of this file that were guesses, measured at the first run (2026-11-28); each held and
//! is kept:
//!
//! | test | bound | measured |
//! |---|---|---|
//! | random operations on photos | each operation of the layers, the selection and the effects done 5 times in 3000 | the least of the six is move_layer, 13 times (remove_layer 18, set_layer 21, add_layer 100, set_photo_selection 121, set_photo_effects 128); the least of every kind is remove_version, 8; 1502 refused (at least 100) |

#![allow(
    clippy::needless_pass_by_value,
    clippy::too_many_lines,
    reason = "an operation is given as a client gives it; a chain of steps, or refusals"
)]

use columbina_model::beauty::{Beauty, Reshape, Style};
use columbina_model::grade::window::tracking::WindowTracking;
use columbina_model::grade::{
    Basic, BasicChange, Interp, Key, Kind, Link, Node, NodeKind, Param, Port, Window, WindowShape,
};
use columbina_model::layers::{Affine, Hash, Smooth};
use columbina_model::photo::{
    Location, Taken, FIRST_VERSION, LATEST_TIME, LONGEST_CAPTION, LONGEST_TITLE, MOST_ALBUM_DEPTH,
    MOST_OFFSET, MOST_STARS,
};
use columbina_model::photo_effects::{Effects, GRAIN_DEFAULT};
use columbina_model::{
    apply, apply_done, Album, AlbumPlace, Change, Composite, Edit, Flag, Frame, Grade, History,
    Label, Layer, LayerContent, Look, Mask, Media, Op, OpError, Photo, PhotoChange, PhotoPlace,
    Project, Rect, Selection, Target, TransactionError,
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

/// The sample project with three stills: m5 of 6000 by 4000, m6 of 4000 by 3000 turned a
/// quarter (3000 by 4000 upright), and m7 of 300 by 200; and the video m1, which is no still.
fn studio() -> Project {
    let mut project = Project::sample();
    project.media.push(still("m5", 6000, 4000, 0).into());
    project.media.push(still("m6", 4000, 3000, 90).into());
    project.media.push(still("m7", 300, 200, 0).into());
    project.next_id = 10;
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
    assert!(project.next_id >= before.next_id);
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

fn missing(what: &'static str, id: &str) -> OpError {
    OpError::Missing {
        what,
        id: id.into(),
    }
}

/// A photo of `media` as a client adds it: with no id, one version and nothing set.
fn new_photo(media: &str) -> PhotoPlace {
    PhotoPlace {
        photo: Photo::new("", media),
        index: None,
        albums: vec![],
    }
}

fn into(album: &str, at: Option<usize>) -> AlbumPlace {
    AlbumPlace {
        album: album.into(),
        at,
    }
}

fn ids(project: &Project) -> Vec<&str> {
    project.photos.iter().map(|p| p.id.as_str()).collect()
}

fn album<'a>(project: &'a Project, id: &str) -> &'a Album {
    project.albums.iter().find(|a| a.id == id).unwrap()
}

/// The ids of the albums of the project, in their order.
fn album_order(project: &Project) -> Vec<&str> {
    project.albums.iter().map(|a| a.id.as_str()).collect()
}

/// An album `id`, named so, inside `parent`.
fn inside(id: &str, parent: &str) -> Album {
    Album {
        parent: Some(parent.into()),
        ..Album::new(id, id)
    }
}

fn photo<'a>(project: &'a Project, id: &str) -> &'a Photo {
    project.photos.iter().find(|p| p.id == id).unwrap()
}

fn photo_target(id: &str) -> Target {
    Target::Photo { photo: id.into() }
}

fn add_album(project: &mut Project, name: &str, photos: &[&str]) -> String {
    add_album_in(project, None, name, photos)
}

/// Add an album named `name` inside `parent`, after the albums there, holding `photos`; and
/// give its id.
fn add_album_in(
    project: &mut Project,
    parent: Option<&str>,
    name: &str,
    photos: &[&str],
) -> String {
    let (done, _) = applied(
        project,
        Op::AddAlbum {
            album: Album {
                id: String::new(),
                name: name.into(),
                parent: parent.map(Into::into),
                photos: photos.iter().map(|&p| p.into()).collect(),
            },
            index: None,
            descendants: vec![],
        },
    );
    let Op::AddAlbum { album, .. } = done else {
        panic!("{done:?}")
    };
    album.id
}

/// The studio with albums l10 ("Trip") and l11 ("Picks"), and photos p12 (m5), p13 (m6) and p14
/// (m7): l10 holds all three in order, l11 holds p14 and p12.
fn library() -> Project {
    let mut project = studio();
    assert_eq!(add_album(&mut project, "Trip", &[]), "l10");
    assert_eq!(add_album(&mut project, "Picks", &[]), "l11");
    let mut photos = vec![new_photo("m5"), new_photo("m6"), new_photo("m7")];
    for placed in &mut photos {
        placed.albums = vec![into("l10", None)];
    }
    photos[2].albums.push(into("l11", None));
    applied(&mut project, Op::AddPhotos { photos });
    assert_eq!(ids(&project), ["p12", "p13", "p14"]);
    applied(
        &mut project,
        Op::PutPhotos {
            album: "l11".into(),
            photos: vec!["p12".into()],
            at: None,
        },
    );
    assert_eq!(album(&project, "l10").photos, ["p12", "p13", "p14"]);
    assert_eq!(album(&project, "l11").photos, ["p14", "p12"]);
    project
}

fn corrector(id: &str, saturation: f64) -> Node {
    let mut node = Node::corrector(id);
    let NodeKind::Corrector(settings) = &mut node.kind else {
        unreachable!("a corrector")
    };
    settings.primaries.saturation = Param::Fixed(saturation);
    node
}

fn one_node(node: Node) -> Grade {
    let id = node.id.clone();
    Grade {
        nodes: vec![node],
        links: vec![Link::rgb("source", id.clone()), Link::rgb(id, "output")],
    }
}

fn keys() -> Param {
    Param::Keys(vec![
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
    ])
}

fn cropped(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame {
        crop: Some(Rect {
            x,
            y,
            width,
            height,
        }),
        ..Frame::default()
    }
}

// ---------------------------------------------------------------------------------------------
// The project
// ---------------------------------------------------------------------------------------------

#[test]
fn a_project_with_photos_and_albums_is_written_with_them_and_one_without_leaves_them_out() {
    let empty = serde_json::to_value(studio()).unwrap();
    assert!(empty.get("photos").is_none() && empty.get("albums").is_none());
    assert_eq!(empty["schema"], 6);

    let project = library();
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(written["schema"], 6);
    assert_eq!(
        written["albums"],
        json!([
            {"id": "l10", "name": "Trip", "photos": ["p12", "p13", "p14"]},
            {"id": "l11", "name": "Picks", "photos": ["p14", "p12"]},
        ])
    );
    assert_eq!(
        written["photos"][0],
        json!({
            "id": "p12",
            "media": "m5",
            "versions": [{
                "name": "Version 1",
                "grade": {"nodes": [], "links": [{"from": "source", "to": "output", "kind": "rgb", "input": 0}]},
                "frame": {"crop": null, "angle": 0.0, "turns": 0, "flip_horizontal": false, "flip_vertical": false},
            }],
            "version": 0,
            "rating": 0,
            "flag": "none",
            "label": null,
        })
    );
    assert_eq!(Project::from_value(written).unwrap(), project);
}

#[test]
fn a_project_whose_photos_or_albums_the_operations_could_not_have_made_is_refused() {
    let project = library();
    let refuse = |change: &dyn Fn(&mut serde_json::Value), what: &str, id: &str, why: &str| {
        let mut value = serde_json::to_value(&project).unwrap();
        change(&mut value);
        let error = Project::from_value(value).unwrap_err().to_string();
        assert!(error.contains(&format!("{what} {id}")), "{error}");
        assert!(error.contains(why), "{error}");
    };
    refuse(
        &|v| v["photos"][0]["media"] = "m9".into(),
        "photo",
        "p12",
        "no media m9",
    );
    refuse(
        &|v| v["photos"][0]["media"] = "m1".into(),
        "photo",
        "p12",
        "still",
    );
    refuse(
        &|v| v["photos"][1]["versions"] = json!([]),
        "photo",
        "p13",
        "version",
    );
    refuse(
        &|v| v["photos"][1]["version"] = 1.into(),
        "photo",
        "p13",
        "version",
    );
    refuse(
        &|v| v["photos"][2]["rating"] = 6.into(),
        "photo",
        "p14",
        "rating",
    );
    refuse(
        &|v| v["photos"][1]["id"] = "p12".into(),
        "photo",
        "p12",
        "held",
    );
    refuse(&|v| v["photos"][1]["id"] = "".into(), "photo", "", "no id");
    refuse(
        &|v| {
            v["photos"][0]["versions"][0]["frame"]["crop"] =
                json!({"x": 0, "y": 0, "width": 6001, "height": 10});
        },
        "photo",
        "p12",
        "frame",
    );
    refuse(
        &|v| v["albums"][0]["photos"][0] = "p99".into(),
        "album",
        "l10",
        "no photo p99",
    );
    refuse(
        &|v| v["albums"][1]["photos"][1] = "p14".into(),
        "album",
        "l11",
        "once",
    );
    refuse(
        &|v| v["albums"][1]["id"] = "l10".into(),
        "album",
        "l10",
        "held",
    );
    refuse(
        &|v| v["albums"][1]["name"] = "x".repeat(101).into(),
        "album",
        "l11",
        "label",
    );
    // A grade of a photo with keys, or with a window that is tracked.
    let mut keyed = corrector("n3", 50.0);
    if let NodeKind::Corrector(c) = &mut keyed.kind {
        c.primaries.saturation = keys();
    }
    let keyed = serde_json::to_value(one_node(keyed)).unwrap();
    refuse(
        &|v| v["photos"][0]["versions"][0]["grade"] = keyed.clone(),
        "photo",
        "p12",
        "keys",
    );
    let mut node = Node::corrector("n3");
    if let NodeKind::Corrector(c) = &mut node.kind {
        let mut window = Window::new("w1", WindowShape::circular());
        window.tracking = Some(WindowTracking::default());
        c.windows.push(window);
    }
    let tracked = serde_json::to_value(one_node(node)).unwrap();
    refuse(
        &|v| v["photos"][0]["versions"][0]["grade"] = tracked.clone(),
        "photo",
        "p12",
        "tracked",
    );
    // A field that is not known.
    let mut value = serde_json::to_value(&project).unwrap();
    value["photos"][0]["stars"] = 2.into();
    assert!(Project::from_value(value).is_err());
}

#[test]
fn a_project_that_is_read_raises_next_id_above_the_ids_of_its_photos_albums_and_nodes() {
    let mut project = library();
    project.photos[0].versions[0].grade = one_node(corrector("n40", 60.0));
    project.albums[0].id = "l30".into();
    project.photos[2].id = "p20".into();
    project.albums[1].photos[0] = "p20".into();
    project.albums[0].photos[2] = "p20".into();
    let mut value = serde_json::to_value(&project).unwrap();
    value["next_id"] = 1.into();
    let read = Project::from_value(value).unwrap();
    assert_eq!(read.next_id, 41);
    let mut value = serde_json::to_value(&project).unwrap();
    value["photos"][0]["versions"][0]["grade"] = serde_json::to_value(Grade::default()).unwrap();
    value["next_id"] = 1.into();
    assert_eq!(Project::from_value(value).unwrap().next_id, 31);
}

#[test]
fn media_that_a_photo_is_of_is_not_taken_away_and_stays_a_still() {
    let mut project = library();
    assert_eq!(
        refused(&mut project, Op::RemoveMedia { id: "m6".into() }),
        OpError::InUse {
            what: "media",
            id: "m6".into(),
            by: "p13".into(),
        }
    );
    let error = refused(
        &mut project,
        Op::SetMedia {
            id: "m6".into(),
            still: Some(false),
            width: None,
            height: None,
            rotation: None,
            mirror: None,
            name: None,
            bin: None,
            mark_in: None,
            mark_out: None,
        },
    );
    assert_eq!(error, range("photo_media"));
    // Once its photo is taken away, it is taken away as any media no clip uses.
    applied(
        &mut project,
        Op::RemovePhotos {
            photos: vec!["p13".into()],
        },
    );
    applied(&mut project, Op::RemoveMedia { id: "m6".into() });
}

#[test]
fn the_picture_of_a_still_is_set_anew_only_where_the_frames_of_its_photos_still_fit() {
    let mut project = library();
    // p13 of m6 (3000 by 4000 upright), framed turned a quarter: a crop of 3900 by 2950 of
    // 4000 by 3000.
    let mut frame = cropped(100.0, 50.0, 3900.0, 2950.0);
    frame.turns = 1;
    applied(
        &mut project,
        Op::SetPhotoFrame {
            photo: "p13".into(),
            frame,
        },
    );
    let set = |rotation: i16, mirror: Option<bool>| Op::SetMedia {
        id: "m6".into(),
        still: None,
        width: None,
        height: None,
        rotation: Some(rotation),
        mirror,
        name: None,
        bin: None,
        mark_in: None,
        mark_out: None,
    };
    // As it is stored, 4000 by 3000 upright, the crop of the photo turned a quarter is wider
    // than the picture: refused, and the project is as it was.
    refused(&mut project, set(0, None));
    // Turned the other way and mirrored, of the same size upright: set, and put back as it was.
    let (_, inverse) = applied(&mut project, set(270, Some(true)));
    assert_eq!(inverse, set(90, Some(false)));
    let video = project.media.iter().find(|media| media.id == "m6").unwrap();
    let video = video.facts.video.as_ref().unwrap();
    assert_eq!((video.rotation, video.mirror), (270, true));
}

// ---------------------------------------------------------------------------------------------
// Adding and taking away photos
// ---------------------------------------------------------------------------------------------

#[test]
fn photos_are_added_with_the_ids_the_engine_gives_into_an_album_at_a_place() {
    let mut project = studio();
    let trip = add_album(&mut project, "Trip", &[]);
    applied(
        &mut project,
        Op::AddPhotos {
            photos: vec![new_photo("m7")],
        },
    );
    applied(
        &mut project,
        Op::PutPhotos {
            album: trip.clone(),
            photos: vec!["p11".into()],
            at: None,
        },
    );
    // Two photos put into the album before the one it holds, and in the list of the project
    // before it too, each where it goes once the one before it is in.
    let mut first = new_photo("m5");
    first.index = Some(0);
    first.albums = vec![into(&trip, Some(0))];
    let mut second = new_photo("m6");
    second.index = Some(1);
    second.albums = vec![into(&trip, Some(1))];
    second.photo.rating = 3;
    second.photo.label = Some(Label::Teal);
    let next = project.next_id;
    let (done, inverse) = applied(
        &mut project,
        Op::AddPhotos {
            photos: vec![first, second],
        },
    );
    assert_eq!(project.next_id, next + 2);
    assert_eq!(ids(&project), ["p12", "p13", "p11"]);
    assert_eq!(album(&project, &trip).photos, ["p12", "p13", "p11"]);
    assert_eq!(photo(&project, "p13").rating, 3);
    assert_eq!(photo(&project, "p12").versions[0].name, FIRST_VERSION);
    assert_eq!(
        inverse,
        Op::RemovePhotos {
            photos: vec!["p13".into(), "p12".into()],
        }
    );
    let Op::AddPhotos { photos } = done else {
        panic!("{done:?}")
    };
    assert_eq!(photos[0].photo.id, "p12");
    assert_eq!((photos[0].index, photos[1].index), (Some(0), Some(1)));
    assert_eq!(photos[1].albums, [into(&trip, Some(1))]);
}

#[test]
fn photos_added_at_the_end_are_given_back_as_done_at_their_places_with_their_albums_in_order() {
    let mut project = library();
    let mut placed = new_photo("m7");
    // Named out of the order of the albums, and at their ends.
    placed.albums = vec![into("l11", None), into("l10", None)];
    placed.photo.id = "mine".into();
    let (done, _) = applied(
        &mut project,
        Op::AddPhotos {
            photos: vec![placed],
        },
    );
    let Op::AddPhotos { photos } = done else {
        panic!("{done:?}")
    };
    assert_eq!(photos[0].photo.id, "mine");
    assert_eq!(photos[0].index, Some(3));
    assert_eq!(
        photos[0].albums,
        [into("l10", Some(3)), into("l11", Some(2))]
    );
}

#[test]
fn photos_that_could_not_be_added_are_refused_whole() {
    let mut project = library();
    let add = |photos: Vec<PhotoPlace>| Op::AddPhotos { photos };
    let with = |change: &dyn Fn(&mut PhotoPlace)| {
        let mut placed = new_photo("m5");
        change(&mut placed);
        // The first is right: the second is what is refused, and the first is not added.
        add(vec![new_photo("m7"), placed])
    };
    assert_eq!(refused(&mut project, add(vec![])), range("photos"));
    assert_eq!(
        refused(&mut project, with(&|p| p.photo.media = "m9".into())),
        missing("media", "m9")
    );
    assert_eq!(
        refused(&mut project, with(&|p| p.photo.media = "m1".into())),
        range("photo_media")
    );
    assert_eq!(
        refused(&mut project, with(&|p| p.photo.versions.clear())),
        range("versions")
    );
    assert_eq!(
        refused(&mut project, with(&|p| p.photo.version = 1)),
        range("versions")
    );
    assert_eq!(
        refused(&mut project, with(&|p| p.photo.rating = MOST_STARS + 1)),
        range("rating")
    );
    assert_eq!(
        refused(
            &mut project,
            with(&|p| p.photo.versions[0].frame = cropped(0.0, 0.0, 6000.0, 4000.5))
        ),
        range("photo_frame")
    );
    assert_eq!(
        refused(
            &mut project,
            with(&|p| p.photo.versions[0].name = "x".repeat(101))
        ),
        range("label")
    );
    assert_eq!(
        refused(&mut project, with(&|p| p.photo.id = "p12".into())),
        OpError::Taken {
            what: "photo",
            id: "p12".into(),
        }
    );
    assert_eq!(
        refused(&mut project, with(&|p| p.photo.id = "p99".into())),
        OpError::Reserved { id: "p99".into() }
    );
    assert_eq!(
        refused(&mut project, with(&|p| p.photo.id = "$p".into())),
        OpError::Dollar { id: "$p".into() }
    );
    assert_eq!(
        refused(&mut project, with(&|p| p.albums = vec![into("l9", None)])),
        missing("album", "l9")
    );
    assert_eq!(
        refused(
            &mut project,
            with(&|p| p.albums = vec![into("l10", None), into("l10", Some(0))])
        ),
        range("album_photos")
    );
    // The first goes in, so the list is one longer for the second.
    assert_eq!(
        refused(&mut project, with(&|p| p.index = Some(5))),
        OpError::OutOfList { at: 5, len: 4 }
    );
    assert_eq!(
        refused(
            &mut project,
            with(&|p| p.albums = vec![into("l11", Some(3))])
        ),
        OpError::OutOfList { at: 3, len: 2 }
    );
    let mut keyed = corrector("n3", 50.0);
    if let NodeKind::Corrector(c) = &mut keyed.kind {
        c.primaries.saturation = keys();
    }
    assert_eq!(
        refused(
            &mut project,
            with(&|p| p.photo.versions[0].grade = one_node(keyed.clone()))
        ),
        range("photo_keys")
    );
    // Two photos of one id.
    let mut twice = new_photo("m5");
    twice.photo.id = "mine".into();
    assert_eq!(
        refused(&mut project, add(vec![twice.clone(), twice])),
        OpError::Taken {
            what: "photo",
            id: "mine".into(),
        }
    );
}

#[test]
fn photos_are_taken_away_from_the_project_and_from_every_album_and_put_back_where_they_were() {
    let mut project = library();
    let mut more = new_photo("m5");
    more.albums = vec![into("l11", Some(1))];
    applied(&mut project, Op::AddPhotos { photos: vec![more] });
    assert_eq!(ids(&project), ["p12", "p13", "p14", "p15"]);
    assert_eq!(album(&project, "l11").photos, ["p14", "p15", "p12"]);
    let before = project.clone();
    let (done, inverse) = applied(
        &mut project,
        Op::RemovePhotos {
            photos: vec!["p12".into(), "p14".into()],
        },
    );
    assert_eq!(ids(&project), ["p13", "p15"]);
    assert_eq!(album(&project, "l10").photos, ["p13"]);
    assert_eq!(album(&project, "l11").photos, ["p15"]);
    assert_eq!(
        done,
        Op::RemovePhotos {
            photos: vec!["p12".into(), "p14".into()],
        }
    );
    // Put back the last first, each where it was once the one before it was taken away.
    let Op::AddPhotos { photos } = inverse else {
        panic!("{inverse:?}")
    };
    assert_eq!(photos[0].photo, *before.photos[2]);
    assert_eq!(photos[0].index, Some(1));
    assert_eq!(
        photos[0].albums,
        [into("l10", Some(1)), into("l11", Some(0))]
    );
    assert_eq!(photos[1].photo, *before.photos[0]);
    assert_eq!(photos[1].index, Some(0));
    assert_eq!(
        photos[1].albums,
        [into("l10", Some(0)), into("l11", Some(2))]
    );
}

#[test]
fn photos_that_are_not_there_or_named_twice_are_not_taken_away() {
    let mut project = library();
    let remove = |photos: &[&str]| Op::RemovePhotos {
        photos: photos.iter().map(|&p| p.into()).collect(),
    };
    assert_eq!(refused(&mut project, remove(&[])), range("photos"));
    assert_eq!(
        refused(&mut project, remove(&["p12", "p99"])),
        missing("photo", "p99")
    );
    assert_eq!(
        refused(&mut project, remove(&["p12", "p13", "p12"])),
        range("photos")
    );
}

// ---------------------------------------------------------------------------------------------
// Ratings, flags, labels and frames
// ---------------------------------------------------------------------------------------------

fn change(id: &str) -> PhotoChange {
    PhotoChange::of(id)
}

#[test]
fn the_ratings_flags_and_labels_of_several_photos_are_set_at_once_and_each_set_back() {
    let mut project = library();
    applied(
        &mut project,
        Op::SetPhotos {
            photos: vec![PhotoChange {
                rating: Some(2),
                label: Some(Some(Label::Navy)),
                ..change("p13")
            }],
        },
    );
    let (done, inverse) = applied(
        &mut project,
        Op::SetPhotos {
            photos: vec![
                PhotoChange {
                    rating: Some(5),
                    flag: Some(Flag::Pick),
                    ..change("p12")
                },
                PhotoChange {
                    rating: Some(5),
                    label: Some(None),
                    ..change("p13")
                },
            ],
        },
    );
    assert_eq!(
        (photo(&project, "p12").rating, photo(&project, "p12").flag),
        (5, Flag::Pick)
    );
    assert_eq!(
        (photo(&project, "p13").rating, photo(&project, "p13").label),
        (5, None)
    );
    assert_eq!(
        inverse,
        Op::SetPhotos {
            photos: vec![
                PhotoChange {
                    rating: Some(0),
                    flag: Some(Flag::None),
                    ..change("p12")
                },
                PhotoChange {
                    rating: Some(2),
                    label: Some(Some(Label::Navy)),
                    ..change("p13")
                },
            ],
        }
    );
    // A label taken away is written as null, and the settings not given are left out.
    let written = serde_json::to_value(&done).unwrap();
    assert_eq!(
        written,
        json!({"op": "set_photos", "photos": [
            {"id": "p12", "rating": 5, "flag": "pick"},
            {"id": "p13", "rating": 5, "label": null},
        ]})
    );
    assert_eq!(serde_json::from_value::<Op>(written).unwrap(), done);

    assert_eq!(
        refused(
            &mut project,
            Op::SetPhotos {
                photos: vec![PhotoChange {
                    rating: Some(6),
                    ..change("p12")
                }],
            }
        ),
        range("rating")
    );
    assert_eq!(
        refused(&mut project, Op::SetPhotos { photos: vec![] }),
        range("photos")
    );
    assert_eq!(
        refused(
            &mut project,
            Op::SetPhotos {
                photos: vec![change("p12"), change("p12")],
            }
        ),
        range("photos")
    );
    assert_eq!(
        refused(
            &mut project,
            Op::SetPhotos {
                photos: vec![change("p99")],
            }
        ),
        missing("photo", "p99")
    );
}

#[test]
fn the_frame_of_the_current_version_is_set_whole_within_its_picture_as_it_is_turned() {
    let mut project = library();
    // m6 is 3000 by 4000 upright; turned a quarter, 4000 by 3000.
    let mut frame = cropped(100.0, 50.0, 3900.0, 2950.0);
    frame.turns = 1;
    frame.angle = -3.5;
    frame.flip_horizontal = true;
    let (_, inverse) = applied(
        &mut project,
        Op::SetPhotoFrame {
            photo: "p13".into(),
            frame: frame.clone(),
        },
    );
    assert_eq!(
        inverse,
        Op::SetPhotoFrame {
            photo: "p13".into(),
            frame: Frame::default(),
        }
    );
    let look = photo(&project, "p13").current().unwrap();
    assert_eq!(look.frame, frame);
    assert_eq!(look.frame.output_size(3000, 4000), (3900, 2950));
    // Upright, the crop is wider than the picture.
    frame.turns = 0;
    assert_eq!(
        refused(
            &mut project,
            Op::SetPhotoFrame {
                photo: "p13".into(),
                frame: frame.clone(),
            }
        ),
        range("photo_frame")
    );
    frame.turns = 2;
    frame.crop = None;
    frame.angle = 45.5;
    assert_eq!(
        refused(
            &mut project,
            Op::SetPhotoFrame {
                photo: "p13".into(),
                frame,
            }
        ),
        range("photo_frame")
    );
    assert_eq!(
        refused(
            &mut project,
            Op::SetPhotoFrame {
                photo: "p99".into(),
                frame: Frame::default(),
            }
        ),
        missing("photo", "p99")
    );
}

// ---------------------------------------------------------------------------------------------
// Versions
// ---------------------------------------------------------------------------------------------

#[test]
fn a_version_is_added_as_a_copy_of_the_current_one_and_the_current_one_stays_current() {
    let mut project = library();
    applied(
        &mut project,
        Op::SetGrade {
            grade: photo_target("p12"),
            value: one_node(corrector("n3", 70.0)),
        },
    );
    let (done, inverse) = applied(
        &mut project,
        Op::AddVersion {
            photo: "p12".into(),
            look: None,
            index: Some(0),
        },
    );
    let p = photo(&project, "p12");
    assert_eq!(p.versions.len(), 2);
    assert_eq!(p.version, 1, "the current one moved along");
    assert_eq!(p.versions[0].name, "Version 2");
    assert_eq!(p.versions[0].grade, p.versions[1].grade);
    assert_eq!(
        inverse,
        Op::RemoveVersion {
            photo: "p12".into(),
            index: 0,
        }
    );
    assert_eq!(
        done,
        Op::AddVersion {
            photo: "p12".into(),
            look: Some(p.versions[0].clone()),
            index: Some(0),
        }
    );
    // A look given whole, at the end: the current one stays where it is.
    let (done, _) = applied(
        &mut project,
        Op::AddVersion {
            photo: "p12".into(),
            look: Some(Look::new("Warm")),
            index: None,
        },
    );
    assert_eq!(photo(&project, "p12").version, 1);
    assert!(matches!(done, Op::AddVersion { index: Some(2), .. }));
    // Another copy is named past the names that are taken.
    applied(
        &mut project,
        Op::SetVersion {
            photo: "p12".into(),
            index: 2,
            name: Some("Version 4".into()),
            media: None,
            live_video: None,
            preset: None,
        },
    );
    applied(
        &mut project,
        Op::AddVersion {
            photo: "p12".into(),
            look: None,
            index: None,
        },
    );
    assert_eq!(photo(&project, "p12").versions[3].name, "Version 5");
}

#[test]
fn a_version_given_whole_is_checked_as_a_look_of_its_photo_is() {
    let mut project = library();
    let add = |look: Look, index| Op::AddVersion {
        photo: "p14".into(),
        look: Some(look),
        index,
    };
    let mut wide = Look::new("Wide");
    wide.frame = cropped(0.0, 0.0, 301.0, 200.0);
    assert_eq!(refused(&mut project, add(wide, None)), range("photo_frame"));
    let mut keyed = corrector("n3", 50.0);
    if let NodeKind::Corrector(c) = &mut keyed.kind {
        c.primaries.saturation = keys();
    }
    let mut look = Look::new("Keyed");
    look.grade = one_node(keyed);
    assert_eq!(refused(&mut project, add(look, None)), range("photo_keys"));
    let mut look = Look::new("Later");
    look.grade = one_node(corrector("n99", 50.0));
    assert_eq!(
        refused(&mut project, add(look, None)),
        OpError::Reserved { id: "n99".into() }
    );
    assert_eq!(
        refused(&mut project, add(Look::new("Far"), Some(2))),
        OpError::OutOfList { at: 2, len: 1 }
    );
    assert_eq!(
        refused(&mut project, add(Look::new("x".repeat(101)), None)),
        range("label")
    );
}

#[test]
fn a_version_that_is_not_the_current_one_is_taken_away_and_put_back_where_it_was() {
    let mut project = library();
    for name in ["B", "C"] {
        applied(
            &mut project,
            Op::AddVersion {
                photo: "p13".into(),
                look: Some(Look::new(name)),
                index: None,
            },
        );
    }
    applied(
        &mut project,
        Op::ChooseVersion {
            photo: "p13".into(),
            index: 2,
        },
    );
    let (_, inverse) = applied(
        &mut project,
        Op::RemoveVersion {
            photo: "p13".into(),
            index: 0,
        },
    );
    let p = photo(&project, "p13");
    assert_eq!(p.versions.len(), 2);
    assert_eq!((p.version, p.current().unwrap().name.as_str()), (1, "C"));
    assert_eq!(
        inverse,
        Op::AddVersion {
            photo: "p13".into(),
            look: Some(Look::new(FIRST_VERSION)),
            index: Some(0),
        }
    );
    assert_eq!(
        refused(
            &mut project,
            Op::RemoveVersion {
                photo: "p13".into(),
                index: 1,
            }
        ),
        range("version")
    );
    assert_eq!(
        refused(
            &mut project,
            Op::RemoveVersion {
                photo: "p13".into(),
                index: 2,
            }
        ),
        OpError::OutOfList { at: 2, len: 2 }
    );
    assert_eq!(
        refused(
            &mut project,
            Op::ChooseVersion {
                photo: "p13".into(),
                index: 2,
            }
        ),
        OpError::OutOfList { at: 2, len: 2 }
    );
    assert_eq!(
        refused(
            &mut project,
            Op::SetVersion {
                photo: "p13".into(),
                index: 5,
                name: Some("D".into()),
                media: None,
                live_video: None,
                preset: None,
            }
        ),
        OpError::OutOfList { at: 5, len: 2 }
    );
    let (done, inverse) = applied(
        &mut project,
        Op::SetVersion {
            photo: "p13".into(),
            index: 0,
            name: Some("Bee".into()),
            media: None,
            live_video: None,
            preset: None,
        },
    );
    assert_eq!(
        inverse,
        Op::SetVersion {
            photo: "p13".into(),
            index: 0,
            name: Some("B".into()),
            media: None,
            live_video: None,
            preset: None,
        }
    );
    assert!(matches!(done, Op::SetVersion { .. }));
}

#[test]
fn the_grade_of_a_photo_is_that_of_its_current_version() {
    let mut project = library();
    applied(
        &mut project,
        Op::AddVersion {
            photo: "p12".into(),
            look: None,
            index: None,
        },
    );
    applied(
        &mut project,
        Op::ChooseVersion {
            photo: "p12".into(),
            index: 1,
        },
    );
    applied(
        &mut project,
        Op::AddNode {
            grade: photo_target("p12"),
            node: corrector("", 30.0),
            index: None,
            links: vec![Link::rgb("source", ""), Link::rgb("", "output")],
        },
    );
    let p = photo(&project, "p12");
    assert!(p.versions[0].grade.is_empty());
    assert_eq!(p.versions[1].grade.nodes.len(), 1);
    // Choosing the first again, its grade is the one the operations change.
    applied(
        &mut project,
        Op::ChooseVersion {
            photo: "p12".into(),
            index: 0,
        },
    );
    applied(
        &mut project,
        Op::SetGrade {
            grade: photo_target("p12"),
            value: one_node(corrector("n3", 80.0)),
        },
    );
    let p = photo(&project, "p12");
    assert_eq!(p.versions[0].grade.nodes[0].id, "n3");
    assert_ne!(p.versions[1].grade.nodes[0].id, "n3");
}

// ---------------------------------------------------------------------------------------------
// Grades of photos
// ---------------------------------------------------------------------------------------------

#[test]
fn the_operations_of_grades_change_the_grade_of_a_photo_and_refuse_it_keys() {
    let mut project = library();
    let target = photo_target("p14");
    let (done, _) = applied(
        &mut project,
        Op::AddNode {
            grade: target.clone(),
            node: corrector("", 50.0),
            index: None,
            links: vec![Link::rgb("source", ""), Link::rgb("", "output")],
        },
    );
    let Op::AddNode { node, .. } = done else {
        panic!("{done:?}")
    };
    let id = node.id;
    applied(
        &mut project,
        Op::SetNode {
            grade: target.clone(),
            id: id.clone(),
            label: Some("Base".into()),
            enabled: None,
            locked: None,
            pos: None,
            params: Some(json!({"primaries": {"saturation": 65.0}})),
        },
    );
    applied(
        &mut project,
        Op::SetKeys {
            grade: target.clone(),
            id: id.clone(),
            path: "primaries.contrast".into(),
            param: Param::Fixed(1.2),
        },
    );
    let grade = &photo(&project, "p14").versions[0].grade;
    let NodeKind::Corrector(c) = &grade.nodes[0].kind else {
        panic!("a corrector")
    };
    assert_eq!(c.primaries.saturation, Param::Fixed(65.0));
    assert_eq!(c.primaries.contrast, Param::Fixed(1.2));

    // Whatever would give a setting keys is refused.
    assert_eq!(
        refused(
            &mut project,
            Op::SetKeys {
                grade: target.clone(),
                id: id.clone(),
                path: "primaries.saturation".into(),
                param: keys(),
            }
        ),
        range("photo_keys")
    );
    assert_eq!(
        refused(
            &mut project,
            Op::SpliceKeys {
                grade: target.clone(),
                id: id.clone(),
                path: "primaries.saturation".into(),
                at: 0,
                remove: 0,
                keys: vec![Key {
                    frame: 3,
                    value: 20.0,
                    interp: Interp::Hold,
                }],
            }
        ),
        range("photo_keys")
    );
    assert_eq!(
        refused(
            &mut project,
            Op::SetNode {
                grade: target.clone(),
                id: id.clone(),
                label: None,
                enabled: None,
                locked: None,
                pos: None,
                params: Some(json!({"primaries": {"saturation": {"keys": [
                    {"frame": 0, "value": 1.0, "interp": "linear"}
                ]}}})),
            }
        ),
        range("photo_keys")
    );
    let mut keyed = corrector("n3", 50.0);
    if let NodeKind::Corrector(c) = &mut keyed.kind {
        c.primaries.saturation = keys();
    }
    assert_eq!(
        refused(
            &mut project,
            Op::SetGrade {
                grade: target.clone(),
                value: one_node(keyed.clone()),
            }
        ),
        range("photo_keys")
    );
    assert_eq!(
        refused(
            &mut project,
            Op::AddNode {
                grade: target.clone(),
                node: keyed,
                index: None,
                links: vec![],
            }
        ),
        range("photo_keys")
    );
    // And so is a window that is tracked.
    let mut window = Window::new("w1", WindowShape::circular());
    window.tracking = Some(WindowTracking::default());
    assert_eq!(
        refused(
            &mut project,
            Op::SetNode {
                grade: target.clone(),
                id: id.clone(),
                label: None,
                enabled: None,
                locked: None,
                pos: None,
                params: Some(json!({ "windows": [window] })),
            }
        ),
        range("photo_tracking")
    );
    // A grade of a photo that is not there.
    assert_eq!(
        refused(
            &mut project,
            Op::SetGrade {
                grade: photo_target("p99"),
                value: Grade::default(),
            }
        ),
        missing("photo", "p99")
    );
    // A clip's grade still takes keys.
    applied(
        &mut project,
        Op::SetGrade {
            grade: Target::Clip {
                timeline: "t1".into(),
                clip: "c1".into(),
            },
            value: one_node({
                let mut node = corrector("n3", 50.0);
                if let NodeKind::Corrector(c) = &mut node.kind {
                    c.primaries.saturation = keys();
                }
                node
            }),
        },
    );
}

#[test]
fn a_grade_is_copied_from_a_clip_to_photos_and_one_with_keys_is_refused() {
    let mut project = library();
    let clip = Target::Clip {
        timeline: "t1".into(),
        clip: "c1".into(),
    };
    applied(
        &mut project,
        Op::SetGrade {
            grade: clip.clone(),
            value: one_node(corrector("n3", 75.0)),
        },
    );
    let mut history = History::new(project);
    history
        .edit(
            vec![Edit::CopyGrade {
                from: clip.clone(),
                to: vec![photo_target("p12"), photo_target("p13")],
                preserve_nodes: None,
                keyframes: None,
                keep_photo_node: false,
            }],
            "desktop",
        )
        .unwrap();
    for id in ["p12", "p13"] {
        let grade = &photo(history.project(), id).versions[0].grade;
        assert_eq!(grade.nodes.len(), 1, "{id}");
        let NodeKind::Corrector(c) = &grade.nodes[0].kind else {
            panic!("a corrector")
        };
        assert_eq!(c.primaries.saturation, Param::Fixed(75.0));
    }
    // From a photo to a clip, as from any grade.
    history
        .edit(
            vec![Edit::CopyGrade {
                from: photo_target("p14"),
                to: vec![clip.clone()],
                preserve_nodes: None,
                keyframes: None,
                keep_photo_node: false,
            }],
            "desktop",
        )
        .unwrap();
    // A grade with keys has no frames to put them at on a photo.
    let mut keyed = corrector("n3", 50.0);
    if let NodeKind::Corrector(c) = &mut keyed.kind {
        c.primaries.saturation = keys();
    }
    history
        .change(
            vec![Change::Op(Op::SetGrade {
                grade: clip.clone(),
                value: one_node(keyed),
            })],
            "desktop",
            |change, _| change,
        )
        .unwrap();
    let error = history
        .edit(
            vec![Edit::CopyGrade {
                from: clip,
                to: vec![photo_target("p12")],
                preserve_nodes: None,
                keyframes: None,
                keep_photo_node: false,
            }],
            "desktop",
        )
        .unwrap_err();
    assert!(error.to_string().contains("take no keys"), "{error}");
}

// ---------------------------------------------------------------------------------------------
// Albums
// ---------------------------------------------------------------------------------------------

#[test]
fn albums_are_added_with_their_photos_renamed_moved_and_taken_away_leaving_their_photos() {
    let mut project = library();
    let (done, inverse) = applied(
        &mut project,
        Op::AddAlbum {
            album: Album {
                id: String::new(),
                name: "Best".into(),
                parent: None,
                photos: vec!["p13".into(), "p12".into()],
            },
            index: Some(0),
            descendants: vec![],
        },
    );
    assert_eq!(inverse, Op::RemoveAlbum { id: "l15".into() });
    assert_eq!(
        done,
        Op::AddAlbum {
            album: Album {
                id: "l15".into(),
                name: "Best".into(),
                parent: None,
                photos: vec!["p13".into(), "p12".into()],
            },
            index: Some(0),
            descendants: vec![],
        }
    );
    let (_, inverse) = applied(
        &mut project,
        Op::SetAlbum {
            id: "l15".into(),
            name: Some("Best of".into()),
            photos: Some(vec!["p14".into()]),
        },
    );
    assert_eq!(
        inverse,
        Op::SetAlbum {
            id: "l15".into(),
            name: Some("Best".into()),
            photos: Some(vec!["p13".into(), "p12".into()]),
        }
    );
    let (_, inverse) = applied(
        &mut project,
        Op::MoveAlbum {
            id: "l15".into(),
            parent: None,
            index: 2,
        },
    );
    let order: Vec<&str> = project.albums.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(order, ["l10", "l11", "l15"]);
    assert_eq!(
        inverse,
        Op::MoveAlbum {
            id: "l15".into(),
            parent: None,
            index: 0,
        }
    );
    let (_, inverse) = applied(&mut project, Op::RemoveAlbum { id: "l10".into() });
    assert_eq!(ids(&project), ["p12", "p13", "p14"]);
    assert!(matches!(inverse, Op::AddAlbum { index: Some(0), .. }));

    let set = |photos: &[&str]| Op::SetAlbum {
        id: "l11".into(),
        name: None,
        photos: Some(photos.iter().map(|&p| p.into()).collect()),
    };
    assert_eq!(
        refused(&mut project, set(&["p12", "p12"])),
        range("album_photos")
    );
    assert_eq!(
        refused(&mut project, set(&["p99"])),
        missing("photo", "p99")
    );
    assert_eq!(
        refused(
            &mut project,
            Op::MoveAlbum {
                id: "l11".into(),
                parent: None,
                index: 0,
            }
        ),
        range("album index")
    );
    assert_eq!(
        refused(
            &mut project,
            Op::MoveAlbum {
                id: "l11".into(),
                parent: None,
                index: 2,
            }
        ),
        range("album index")
    );
    assert_eq!(
        refused(
            &mut project,
            Op::AddAlbum {
                album: Album::new("l11", "Again"),
                index: None,
                descendants: vec![],
            }
        ),
        OpError::Taken {
            what: "album",
            id: "l11".into(),
        }
    );
    assert_eq!(
        refused(
            &mut project,
            Op::AddAlbum {
                album: Album::new("l50", "Later"),
                index: None,
                descendants: vec![],
            }
        ),
        OpError::Reserved { id: "l50".into() }
    );
    assert_eq!(
        refused(
            &mut project,
            Op::AddAlbum {
                album: Album::new("", "Far"),
                index: Some(9),
                descendants: vec![],
            }
        ),
        OpError::OutOfList { at: 9, len: 2 }
    );
    assert_eq!(
        refused(&mut project, Op::RemoveAlbum { id: "l10".into() }),
        missing("album", "l10")
    );
}

#[test]
fn photos_are_put_into_an_album_taken_out_and_moved_as_the_album_is_then_set() {
    let mut project = library();
    let (done, inverse) = applied(
        &mut project,
        Op::TakePhotos {
            album: "l10".into(),
            photos: vec!["p14".into(), "p12".into()],
        },
    );
    assert_eq!(album(&project, "l10").photos, ["p13"]);
    assert_eq!(
        ids(&project),
        ["p12", "p13", "p14"],
        "they stay in the project"
    );
    assert_eq!(
        done,
        Op::SetAlbum {
            id: "l10".into(),
            name: None,
            photos: Some(vec!["p13".into()]),
        }
    );
    assert_eq!(
        inverse,
        Op::SetAlbum {
            id: "l10".into(),
            name: None,
            photos: Some(vec!["p12".into(), "p13".into(), "p14".into()]),
        }
    );
    let (done, _) = applied(
        &mut project,
        Op::PutPhotos {
            album: "l10".into(),
            photos: vec!["p14".into(), "p12".into()],
            at: Some(0),
        },
    );
    assert_eq!(album(&project, "l10").photos, ["p14", "p12", "p13"]);
    assert!(matches!(done, Op::SetAlbum { .. }));
    applied(
        &mut project,
        Op::MovePhotos {
            album: "l10".into(),
            photos: vec!["p13".into(), "p14".into()],
            at: 1,
        },
    );
    assert_eq!(album(&project, "l10").photos, ["p12", "p13", "p14"]);

    let put = |photos: &[&str], at| Op::PutPhotos {
        album: "l11".into(),
        photos: photos.iter().map(|&p| p.into()).collect(),
        at,
    };
    assert_eq!(
        refused(&mut project, put(&["p14"], None)),
        range("album_photos")
    );
    assert_eq!(refused(&mut project, put(&[], None)), range("photos"));
    assert_eq!(
        refused(&mut project, put(&["p13", "p13"], None)),
        range("photos")
    );
    assert_eq!(
        refused(&mut project, put(&["p99"], None)),
        missing("photo", "p99")
    );
    assert_eq!(
        refused(&mut project, put(&["p13"], Some(3))),
        OpError::OutOfList { at: 3, len: 2 }
    );
    assert_eq!(
        refused(
            &mut project,
            Op::TakePhotos {
                album: "l11".into(),
                photos: vec!["p13".into()],
            }
        ),
        range("album_photos")
    );
    assert_eq!(
        refused(
            &mut project,
            Op::MovePhotos {
                album: "l11".into(),
                photos: vec!["p12".into()],
                at: 2,
            }
        ),
        OpError::OutOfList { at: 2, len: 1 }
    );
    assert_eq!(
        refused(
            &mut project,
            Op::TakePhotos {
                album: "l9".into(),
                photos: vec!["p12".into()],
            }
        ),
        missing("album", "l9")
    );
}

// ---------------------------------------------------------------------------------------------
// Live photos, versions of other stills, and what is written of photos
// ---------------------------------------------------------------------------------------------

#[test]
fn a_live_photo_plays_a_video_and_a_version_starts_from_another_still() {
    let mut project = library();
    let mut video = Project::sample().media[0].clone();
    video.id = "m8".into();
    project.media.push(video);
    project.media.push(still("m9", 400, 300, 0).into());
    // p12 a live photo, playing m8.
    let live = |id: Option<&str>| Op::SetPhotos {
        photos: vec![PhotoChange {
            live_video: Some(id.map(Into::into)),
            ..PhotoChange::of("p12")
        }],
    };
    let (_, inverse) = applied(&mut project, live(Some("m8")));
    assert_eq!(inverse, live(None));
    assert_eq!(refused(&mut project, live(Some("m6"))), range("live_video"));
    assert_eq!(
        refused(&mut project, live(Some("m90"))),
        missing("media", "m90")
    );
    // Apple's edit of it, a version of its own: the still m9, playing its own live video.
    let edit = Look {
        media: Some("m9".into()),
        live_video: Some("m8".into()),
        ..Look::new("Apple edit")
    };
    applied(
        &mut project,
        Op::AddVersion {
            photo: "p12".into(),
            look: Some(edit),
            index: None,
        },
    );
    applied(
        &mut project,
        Op::ChooseVersion {
            photo: "p12".into(),
            index: 1,
        },
    );
    // Its frame is one of the picture of m9, 400 by 300.
    let frame = |width, height| Op::SetPhotoFrame {
        photo: "p12".into(),
        frame: cropped(0.0, 0.0, width, height),
    };
    applied(&mut project, frame(400.0, 300.0));
    assert_eq!(
        refused(&mut project, frame(401.0, 300.0)),
        range("photo_frame")
    );
    // Media that a photo uses so is not taken away.
    for id in ["m8", "m9"] {
        assert_eq!(
            refused(&mut project, Op::RemoveMedia { id: id.into() }),
            OpError::InUse {
                what: "media",
                id: id.into(),
                by: "p12".into(),
            }
        );
    }
    let version = |index, media: Option<Option<&str>>, live: Option<Option<&str>>| Op::SetVersion {
        photo: "p12".into(),
        index,
        name: None,
        media: media.map(|id| id.map(Into::into)),
        live_video: live.map(|id| id.map(Into::into)),
        preset: None,
    };
    // The version starts from the photo's own still again, of which its frame is one too.
    let (_, inverse) = applied(&mut project, version(1, Some(None), None));
    assert_eq!(inverse, version(1, Some(Some("m9")), None));
    // A crop of the whole of m5, 6000 by 4000, is none of m9.
    applied(
        &mut project,
        Op::ChooseVersion {
            photo: "p12".into(),
            index: 0,
        },
    );
    applied(&mut project, frame(6000.0, 4000.0));
    assert_eq!(
        refused(&mut project, version(0, Some(Some("m9")), None)),
        range("photo_frame")
    );
    assert_eq!(
        refused(&mut project, version(0, Some(Some("m8")), None)),
        range("photo_media")
    );
    assert_eq!(
        refused(&mut project, version(0, None, Some(Some("m9")))),
        range("live_video")
    );
    let (_, inverse) = applied(&mut project, version(1, None, Some(None)));
    assert_eq!(inverse, version(1, None, Some(Some("m8"))));
    // A photo added with a still as its live video, or a version of a video, is refused.
    let mut placed = new_photo("m5");
    placed.photo.live_video = Some("m9".into());
    assert_eq!(
        refused(
            &mut project,
            Op::AddPhotos {
                photos: vec![placed]
            }
        ),
        range("live_video")
    );
    let mut placed = new_photo("m5");
    placed.photo.versions[0].media = Some("m8".into());
    assert_eq!(
        refused(
            &mut project,
            Op::AddPhotos {
                photos: vec![placed]
            }
        ),
        range("photo_media")
    );
}

#[test]
fn keywords_titles_captions_and_when_and_where_are_set_on_several_photos_and_set_back() {
    let mut project = library();
    let taken = Taken {
        utc: 1_700_000_000,
        offset: Some(-300),
    };
    let place = Location {
        latitude: 40.7,
        longitude: -74.0,
        altitude: Some(10.0),
    };
    let words = |list: &[&str]| list.iter().map(|&w| w.to_owned()).collect::<Vec<_>>();
    let (done, inverse) = applied(
        &mut project,
        Op::SetPhotos {
            photos: vec![
                PhotoChange {
                    keywords: Some(words(&["New York", "人物/Ada"])),
                    title: Some("Bridge".into()),
                    time: Some(Some(taken)),
                    ..PhotoChange::of("p12")
                },
                PhotoChange {
                    caption: Some("At dusk".into()),
                    place: Some(Some(place)),
                    keywords: Some(words(&["Dusk"])),
                    ..PhotoChange::of("p13")
                },
            ],
        },
    );
    let p12 = photo(&project, "p12");
    assert_eq!(p12.keywords, words(&["New York", "人物/Ada"]));
    assert_eq!((p12.title.as_str(), p12.time), ("Bridge", Some(taken)));
    assert_eq!(photo(&project, "p13").place, Some(place));
    assert_eq!(
        inverse,
        Op::SetPhotos {
            photos: vec![
                PhotoChange {
                    keywords: Some(vec![]),
                    title: Some(String::new()),
                    time: Some(None),
                    ..PhotoChange::of("p12")
                },
                PhotoChange {
                    caption: Some(String::new()),
                    place: Some(None),
                    keywords: Some(vec![]),
                    ..PhotoChange::of("p13")
                },
            ],
        }
    );
    assert_eq!(
        serde_json::to_value(&done).unwrap()["photos"][0],
        json!({
            "id": "p12", "keywords": ["New York", "人物/Ada"], "title": "Bridge",
            "time": {"utc": 1_700_000_000, "offset": -300},
        })
    );
    // Written into the project only where they are there.
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(
        written["photos"][1]["place"],
        json!({"latitude": 40.7, "longitude": -74.0, "altitude": 10.0})
    );
    assert!(written["photos"][2].get("keywords").is_none());
    assert!(written["photos"][2].get("title").is_none());
    // Each out of its bounds is refused.
    let wrong = |change: PhotoChange| Op::SetPhotos {
        photos: vec![change],
    };
    for (change, what) in [
        (
            PhotoChange {
                keywords: Some(words(&["a", "a"])),
                ..PhotoChange::of("p14")
            },
            "keywords",
        ),
        (
            PhotoChange {
                keywords: Some(words(&[""])),
                ..PhotoChange::of("p14")
            },
            "keywords",
        ),
        (
            PhotoChange {
                title: Some("t".repeat(LONGEST_TITLE + 1)),
                ..PhotoChange::of("p14")
            },
            "title",
        ),
        (
            PhotoChange {
                caption: Some("c".repeat(LONGEST_CAPTION + 1)),
                ..PhotoChange::of("p14")
            },
            "caption",
        ),
        (
            PhotoChange {
                time: Some(Some(Taken {
                    utc: LATEST_TIME + 1,
                    offset: None,
                })),
                ..PhotoChange::of("p14")
            },
            "photo_time",
        ),
        (
            PhotoChange {
                time: Some(Some(Taken {
                    utc: 0,
                    offset: Some(MOST_OFFSET + 1),
                })),
                ..PhotoChange::of("p14")
            },
            "photo_time",
        ),
        (
            PhotoChange {
                place: Some(Some(Location {
                    latitude: 91.0,
                    longitude: 0.0,
                    altitude: None,
                })),
                ..PhotoChange::of("p14")
            },
            "photo_place",
        ),
    ] {
        assert_eq!(refused(&mut project, wrong(change)), range(what), "{what}");
    }
    // One change of several that goes wrong changes none of them.
    assert_eq!(
        refused(
            &mut project,
            Op::SetPhotos {
                photos: vec![
                    PhotoChange {
                        title: Some("Fine".into()),
                        ..PhotoChange::of("p12")
                    },
                    PhotoChange {
                        keywords: Some(words(&["x", "x"])),
                        ..PhotoChange::of("p13")
                    },
                ],
            }
        ),
        range("keywords")
    );
}

// ---------------------------------------------------------------------------------------------
// Albums inside albums
// ---------------------------------------------------------------------------------------------

/// The library with Paris (l15) and Lyon (l16) inside Trip (l10), Lyon first, and the Louvre
/// (l17) inside Paris, holding p13; Picks (l11) at the top after Trip.
fn nested() -> Project {
    let mut project = library();
    assert_eq!(add_album_in(&mut project, Some("l10"), "Paris", &[]), "l15");
    let (done, inverse) = applied(
        &mut project,
        Op::AddAlbum {
            album: Album {
                parent: Some("l10".into()),
                ..Album::new("", "Lyon")
            },
            index: Some(0),
            descendants: vec![],
        },
    );
    assert_eq!(inverse, Op::RemoveAlbum { id: "l16".into() });
    assert_eq!(
        done,
        Op::AddAlbum {
            album: Album {
                parent: Some("l10".into()),
                ..Album::new("l16", "Lyon")
            },
            index: Some(0),
            descendants: vec![],
        }
    );
    assert_eq!(
        add_album_in(&mut project, Some("l15"), "Louvre", &["p13"]),
        "l17"
    );
    assert_eq!(album_order(&project), ["l10", "l16", "l15", "l17", "l11"]);
    project
}

#[test]
fn albums_inside_albums_are_kept_in_the_order_of_their_tree_beside_one_another_as_placed() {
    let mut project = nested();
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(
        written["albums"][1],
        json!({"id": "l16", "name": "Lyon", "parent": "l10", "photos": []})
    );
    assert!(written["albums"][0].get("parent").is_none());
    // An album at the top goes after those there, the albums inside them and all.
    assert_eq!(add_album(&mut project, "Rome", &[]), "l18");
    assert_eq!(
        album_order(&project),
        ["l10", "l16", "l15", "l17", "l11", "l18"]
    );
    let into = |parent: &str, index| Op::AddAlbum {
        album: Album {
            parent: Some(parent.into()),
            ..Album::new("", "Nice")
        },
        index,
        descendants: vec![],
    };
    assert_eq!(
        refused(&mut project, into("l99", None)),
        missing("album", "l99")
    );
    assert_eq!(
        refused(&mut project, into("l10", Some(3))),
        OpError::OutOfList { at: 3, len: 2 }
    );
    applied(&mut project, into("l10", Some(1)));
    let lyon = project.albums.iter().position(|a| a.id == "l16").unwrap();
    assert_eq!(project.albums[lyon + 1].name, "Nice");
}

#[test]
fn an_album_is_taken_away_with_the_albums_inside_it_and_put_back_where_they_were() {
    let mut project = nested();
    let before = project.clone();
    let (done, inverse) = applied(&mut project, Op::RemoveAlbum { id: "l15".into() });
    assert_eq!(done, Op::RemoveAlbum { id: "l15".into() });
    assert_eq!(album_order(&project), ["l10", "l16", "l11"]);
    assert_eq!(ids(&project), ["p12", "p13", "p14"], "their photos stay");
    assert_eq!(
        inverse,
        Op::AddAlbum {
            album: album(&before, "l15").clone(),
            index: Some(1),
            descendants: vec![album(&before, "l17").clone()],
        }
    );
    // The whole tree of an album at the top, in its order.
    let mut project = nested();
    let (_, inverse) = applied(&mut project, Op::RemoveAlbum { id: "l10".into() });
    assert_eq!(album_order(&project), ["l11"]);
    let Op::AddAlbum {
        album: top,
        index,
        descendants,
    } = inverse
    else {
        panic!("{inverse:?}")
    };
    assert_eq!((top.id.as_str(), index), ("l10", Some(0)));
    let below: Vec<&str> = descendants.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(below, ["l16", "l15", "l17"]);
}

#[test]
fn an_album_is_moved_with_the_albums_inside_it_into_another_or_to_the_top_never_into_itself() {
    let mut project = nested();
    // Paris, with the Louvre, to the top level, first.
    let (done, inverse) = applied(
        &mut project,
        Op::MoveAlbum {
            id: "l15".into(),
            parent: Some(None),
            index: 0,
        },
    );
    assert_eq!(album_order(&project), ["l15", "l17", "l10", "l16", "l11"]);
    assert_eq!(album(&project, "l15").parent, None);
    assert_eq!(album(&project, "l17").parent.as_deref(), Some("l15"));
    assert_eq!(
        done,
        Op::MoveAlbum {
            id: "l15".into(),
            parent: Some(None),
            index: 0,
        }
    );
    assert_eq!(
        inverse,
        Op::MoveAlbum {
            id: "l15".into(),
            parent: Some(Some("l10".into())),
            index: 1,
        }
    );
    // Picks into Lyon.
    let (_, inverse) = applied(
        &mut project,
        Op::MoveAlbum {
            id: "l11".into(),
            parent: Some(Some("l16".into())),
            index: 0,
        },
    );
    assert_eq!(album(&project, "l11").parent.as_deref(), Some("l16"));
    assert_eq!(
        inverse,
        Op::MoveAlbum {
            id: "l11".into(),
            parent: Some(None),
            index: 2,
        }
    );
    // Trip, with all inside it, first among the albums beside it, its parent left out.
    let (_, inverse) = applied(
        &mut project,
        Op::MoveAlbum {
            id: "l10".into(),
            parent: None,
            index: 0,
        },
    );
    assert_eq!(album_order(&project), ["l10", "l16", "l11", "l15", "l17"]);
    assert_eq!(
        inverse,
        Op::MoveAlbum {
            id: "l10".into(),
            parent: None,
            index: 1,
        }
    );
    let into = |id: &str, parent: Option<&str>, index| Op::MoveAlbum {
        id: id.into(),
        parent: Some(parent.map(Into::into)),
        index,
    };
    // Never into itself, or into an album inside it.
    for itself in ["l10", "l16", "l11"] {
        assert_eq!(
            refused(&mut project, into("l10", Some(itself), 0)),
            range("album_cycle"),
            "{itself}"
        );
    }
    assert_eq!(
        refused(&mut project, into("l17", Some("l99"), 0)),
        missing("album", "l99")
    );
    // Where it is, or past the albums beside it there.
    assert_eq!(
        refused(&mut project, into("l10", None, 0)),
        range("album index")
    );
    assert_eq!(
        refused(&mut project, into("l17", Some("l16"), 2)),
        range("album index")
    );
}

#[test]
fn albums_are_at_most_16_levels_inside_one_another() {
    let mut project = library();
    // Trip, l10, at level 1, and an album inside the one before at each level down to 16.
    let mut chain = vec!["l10".to_owned()];
    for level in 2..=MOST_ALBUM_DEPTH {
        let id = add_album_in(
            &mut project,
            Some(chain[level - 2].as_str()),
            &format!("Level {level}"),
            &[],
        );
        chain.push(id);
    }
    let deeper = Op::AddAlbum {
        album: Album {
            parent: Some(chain[MOST_ALBUM_DEPTH - 1].clone()),
            ..Album::new("", "Too deep")
        },
        index: None,
        descendants: vec![],
    };
    assert_eq!(refused(&mut project, deeper), range("album_depth"));
    // Picks, with an album inside it, goes no lower than below level 14.
    add_album_in(&mut project, Some("l11"), "Inside", &[]);
    let under = |level: usize| Op::MoveAlbum {
        id: "l11".into(),
        parent: Some(Some(chain[level - 1].clone())),
        index: 0,
    };
    applied(&mut project, under(MOST_ALBUM_DEPTH - 2));
    assert_eq!(
        refused(&mut project, under(MOST_ALBUM_DEPTH - 1)),
        range("album_depth")
    );
    // And so is an album put back with albums inside it.
    let back = Op::AddAlbum {
        album: Album {
            parent: Some(chain[MOST_ALBUM_DEPTH - 2].clone()),
            ..Album::new("rome", "Rome")
        },
        index: None,
        descendants: vec![inside("forum", "rome")],
    };
    assert_eq!(refused(&mut project, back), range("album_depth"));
}

#[test]
fn an_album_is_added_with_the_albums_inside_it_only_as_a_tree_under_it_with_their_ids() {
    let mut project = library();
    let (done, inverse) = applied(
        &mut project,
        Op::AddAlbum {
            album: inside("lyon", "l10"),
            index: None,
            descendants: vec![
                inside("fourviere", "lyon"),
                inside("quai", "lyon"),
                inside("night", "fourviere"),
            ],
        },
    );
    assert_eq!(inverse, Op::RemoveAlbum { id: "lyon".into() });
    // Given back in the order of their tree.
    let Op::AddAlbum { descendants, .. } = done else {
        panic!("{done:?}")
    };
    let below: Vec<&str> = descendants.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(below, ["fourviere", "night", "quai"]);
    assert_eq!(
        album_order(&project),
        ["l10", "lyon", "fourviere", "night", "quai", "l11"]
    );
    let add = |album: Album, descendants: Vec<Album>| Op::AddAlbum {
        album,
        index: None,
        descendants,
    };
    let rome = || Album::new("rome", "Rome");
    // An album with no id has nothing for those inside it to be inside.
    assert_eq!(
        refused(
            &mut project,
            add(Album::new("", "New"), vec![inside("x1", "")])
        ),
        range("album_descendants")
    );
    // One that is not inside it or inside one before it, or that has no id.
    for wrong in [
        vec![inside("x1", "l10")],
        vec![inside("x2", "x1"), inside("x1", "rome")],
        vec![inside("", "rome")],
    ] {
        assert_eq!(
            refused(&mut project, add(rome(), wrong)),
            range("album_descendants")
        );
    }
    // Ids held by another album, given twice, or not made yet.
    assert_eq!(
        refused(&mut project, add(rome(), vec![inside("quai", "rome")])),
        OpError::Taken {
            what: "album",
            id: "quai".into(),
        }
    );
    assert_eq!(
        refused(
            &mut project,
            add(rome(), vec![inside("x1", "rome"), inside("x1", "rome")])
        ),
        OpError::Taken {
            what: "album",
            id: "x1".into(),
        }
    );
    assert_eq!(
        refused(&mut project, add(rome(), vec![inside("l90", "rome")])),
        OpError::Reserved { id: "l90".into() }
    );
}

#[test]
fn a_project_is_read_with_its_albums_in_the_order_of_their_tree_and_refused_with_a_loop() {
    let project = nested();
    let mut value = serde_json::to_value(&project).unwrap();
    // Written in another order, it is read in that of the tree, the albums beside one another
    // in the order that they were written in.
    value["albums"].as_array_mut().unwrap().reverse();
    let read = Project::from_value(value).unwrap();
    assert_eq!(album_order(&read), ["l11", "l10", "l15", "l17", "l16"]);
    let refuse = |change: &dyn Fn(&mut serde_json::Value), why: &str| {
        let mut value = serde_json::to_value(&project).unwrap();
        change(&mut value);
        let error = Project::from_value(value).unwrap_err().to_string();
        assert!(error.contains(why), "{error}");
    };
    // Inside an album that is not there, or inside itself.
    refuse(
        &|v| v["albums"][4]["parent"] = "l99".into(),
        "album l11: there is no album l99",
    );
    refuse(
        &|v| v["albums"][0]["parent"] = "l17".into(),
        "inside itself",
    );
    refuse(
        &|v| v["albums"][0]["parent"] = "l10".into(),
        "inside itself",
    );
    // Too deep.
    let chain: Vec<serde_json::Value> = (1..=MOST_ALBUM_DEPTH + 1)
        .map(|k| {
            json!({
                "id": format!("d{k}"), "name": "Deep",
                "parent": (k > 1).then(|| format!("d{}", k - 1)), "photos": [],
            })
        })
        .collect();
    refuse(
        &|v| v["albums"] = chain.clone().into(),
        &format!("album d{}: albums are at most", MOST_ALBUM_DEPTH + 1),
    );
}

// ---------------------------------------------------------------------------------------------
// The history
// ---------------------------------------------------------------------------------------------

#[test]
fn a_drag_of_a_crop_is_one_step_and_a_change_to_what_is_there_is_none() {
    let mut history = History::new(library());
    let mut names = |change: Change, _: &[Op]| change;
    for width in [5000.0, 5200.0, 5400.0] {
        history
            .change_in_gesture(
                vec![Change::Op(Op::SetPhotoFrame {
                    photo: "p12".into(),
                    frame: cropped(0.0, 0.0, width, 3000.0),
                })],
                "desktop",
                &mut names,
                "crop",
                false,
            )
            .unwrap();
    }
    history.end_gesture();
    let frame = |history: &History| photo(history.project(), "p12").versions[0].frame.clone();
    assert_eq!(frame(&history), cropped(0.0, 0.0, 5400.0, 3000.0));
    history.undo("desktop").unwrap().unwrap();
    assert_eq!(frame(&history), Frame::default());
    history.redo("desktop").unwrap().unwrap();
    assert_eq!(frame(&history), cropped(0.0, 0.0, 5400.0, 3000.0));

    // A rating set to what it is, or an album moved to where its photos are, makes no step.
    let same = vec![Change::Op(Op::SetPhotos {
        photos: vec![PhotoChange {
            rating: Some(0),
            ..change("p13")
        }],
    })];
    let error = history.change(same, "desktop", |c, _| c).unwrap_err();
    assert!(matches!(error, TransactionError::Empty), "{error}");
    let same = vec![Change::Op(Op::MovePhotos {
        album: "l10".into(),
        photos: vec!["p12".into()],
        at: 0,
    })];
    let error = history.change(same, "desktop", |c, _| c).unwrap_err();
    assert!(matches!(error, TransactionError::Empty), "{error}");
}

#[test]
fn photos_removed_and_added_in_one_transaction_are_undone_and_redone_with_the_same_ids() {
    let mut history = History::new(library());
    let before = history.project().clone();
    let changed = history
        .change(
            vec![
                Change::Op(Op::RemovePhotos {
                    photos: vec!["p13".into()],
                }),
                Change::Op(Op::AddPhotos {
                    photos: vec![PhotoPlace {
                        albums: vec![into("l11", Some(0))],
                        ..new_photo("m6")
                    }],
                }),
            ],
            "agent",
            |c, _| c,
        )
        .unwrap();
    let after = history.project().clone();
    assert_eq!(ids(&after), ["p12", "p14", "p15"]);
    assert_eq!(album(&after, "l11").photos, ["p15", "p14", "p12"]);
    // A copy that applies what was done keeps the engine's project.
    let mut copy = before.clone();
    copy.next_id = changed.applied.next_id;
    for op in &changed.applied.done {
        apply(&mut copy, op.clone()).unwrap();
    }
    assert_eq!(copy, after);
    history.undo("agent").unwrap().unwrap();
    assert_eq!(
        history.project(),
        &Project {
            next_id: after.next_id,
            ..before
        }
    );
    history.redo("agent").unwrap().unwrap();
    assert_eq!(history.project(), &after);
}

// ---------------------------------------------------------------------------------------------
// Random operations
// ---------------------------------------------------------------------------------------------

/// `n` as a number of pixels or degrees, below 1000.
fn number(n: usize) -> f64 {
    f64::from(u32::try_from(n % 1000).unwrap())
}

/// An operation on photos and albums of `project` made of `n`, one of each kind in turn: of
/// things that are there mostly, and now and then of things that are not, or out of range.
fn op_of(project: &Project, n: [usize; 4]) -> Op {
    let photos: Vec<String> = project.photos.iter().map(|p| p.id.clone()).collect();
    let albums: Vec<String> = project.albums.iter().map(|a| a.id.clone()).collect();
    let pick = |items: &[String], k: usize, bogus: &str| -> String {
        if k.is_multiple_of(13) || items.is_empty() {
            bogus.into()
        } else {
            items[k % items.len()].clone()
        }
    };
    // One or two of `items` in a row from a place of `k`, and now and then one that is not
    // there, or none.
    let some = |items: &[String], k: usize| -> Vec<String> {
        let mut chosen: Vec<String> = if items.is_empty() {
            vec![]
        } else {
            (0..items.len().min(1 + k % 2))
                .map(|at| items[(k / 2 + at) % items.len()].clone())
                .collect()
        };
        if k.is_multiple_of(17) {
            chosen.push("p99".into());
        }
        chosen
    };
    let media = ["m5", "m6", "m7", "m1"];
    // Now and then the video, which is no still.
    let kinds = if n[3].is_multiple_of(11) { 4 } else { 3 };
    let label = Label::ALL[n[2] % Label::ALL.len()];
    let photo_id = pick(&photos, n[1], "p99");
    let album_id = pick(&albums, n[2], "l99");
    // The photos of that album, and those that it does not hold: most changes of an album are
    // of the photos that it holds, or puts in those that it does not.
    let held: Vec<String> = project
        .albums
        .iter()
        .find(|a| a.id == album_id)
        .map(|a| a.photos.clone())
        .unwrap_or_default();
    let outside: Vec<String> = photos
        .iter()
        .filter(|id| !held.contains(id))
        .cloned()
        .collect();
    let versions = project
        .photos
        .iter()
        .find(|p| p.id == photo_id)
        .map_or(1, |p| p.versions.len());
    // The layers of its current version, and now and then one that is not there.
    let layers: Vec<String> = project
        .photos
        .iter()
        .find(|p| p.id == photo_id)
        .and_then(|p| p.current())
        .map(|look| look.layers.iter().map(|layer| layer.id.clone()).collect())
        .unwrap_or_default();
    let layer_id = pick(&layers, n[3], "y99");
    match n[0] % 22 {
        0 | 1 => Op::AddPhotos {
            photos: (0..=n[1] % 3)
                .map(|k| PhotoPlace {
                    photo: Photo {
                        rating: u8::try_from((n[2] + k) % 7).unwrap(),
                        ..Photo::new("", media[(n[3] + k) % kinds])
                    },
                    index: n[2]
                        .is_multiple_of(3)
                        .then_some((n[3] + k) % (photos.len() + 2)),
                    albums: if albums.is_empty() || n[3].is_multiple_of(4) {
                        vec![]
                    } else {
                        vec![AlbumPlace {
                            album: albums[(n[3] + k) % albums.len()].clone(),
                            at: n[1].is_multiple_of(2).then_some(k),
                        }]
                    },
                })
                .collect(),
        },
        2 => Op::RemovePhotos {
            photos: some(&photos, n[1]),
        },
        3 => Op::SetPhotos {
            photos: some(&photos, n[1])
                .into_iter()
                .map(|id| PhotoChange {
                    rating: n[2]
                        .is_multiple_of(2)
                        .then_some(u8::try_from(n[3] % 7).unwrap()),
                    flag: n[3].is_multiple_of(3).then_some(Flag::Reject),
                    label: (n[2] % 3 == 1).then_some(n[3].is_multiple_of(2).then_some(label)),
                    // Now and then a keyword twice, a time out of its bounds, or a still as the
                    // live video, which are refused.
                    keywords: (n[3] % 4 == 1).then(|| {
                        (0..n[2] % 3)
                            .map(|k| format!("k{}", (n[1] + k * (1 + n[3] % 2)) % 4))
                            .collect()
                    }),
                    title: n[1].is_multiple_of(5).then(|| format!("T{}", n[3] % 3)),
                    caption: (n[1] % 7 == 1).then(String::new),
                    time: (n[2] % 5 == 1).then_some(
                        (!n[3].is_multiple_of(3)).then_some(Taken {
                            utc: i64::try_from(n[1]).unwrap() - 1_000_000,
                            offset: n[3]
                                .is_multiple_of(2)
                                .then_some(60 * i32::try_from(n[2] % 30).unwrap()),
                        }),
                    ),
                    place: (n[2] % 5 == 2).then_some((!n[3].is_multiple_of(3)).then_some(
                        Location {
                            latitude: number(n[1] % 100) - 5.0,
                            longitude: number(n[3] % 360) - 180.0,
                            altitude: None,
                        },
                    )),
                    live_video: (n[3] % 5 == 3).then_some(
                        (!n[2].is_multiple_of(3)).then(|| ["m1", "m5"][n[1] % 2].to_owned()),
                    ),
                    ..PhotoChange::of(id)
                })
                .collect(),
        },
        4 => Op::SetPhotoFrame {
            photo: photo_id,
            frame: Frame {
                crop: n[2].is_multiple_of(2).then_some(Rect {
                    x: number(n[3] % 50),
                    y: number(n[2] % 40),
                    width: number(100 + n[3] % 250),
                    height: number(100 + n[2] % 150),
                }),
                angle: number(n[3] % 100) - 50.0,
                turns: u8::try_from(n[2] % 5).unwrap(),
                flip_horizontal: n[3].is_multiple_of(2),
                flip_vertical: n[2].is_multiple_of(3),
            },
        },
        5 => Op::AddVersion {
            photo: photo_id,
            // Now and then of another still, or of a video, which is refused.
            look: n[2].is_multiple_of(2).then(|| Look {
                media: n[1].is_multiple_of(3).then(|| media[n[3] % 4].to_owned()),
                ..Look::new(format!("Look {}", n[3] % 5))
            }),
            index: n[3].is_multiple_of(2).then_some(n[2] % (versions + 2)),
        },
        6 => Op::RemoveVersion {
            photo: photo_id,
            index: n[2] % (versions + 1),
        },
        7 => Op::SetVersion {
            photo: photo_id,
            index: n[2] % (versions + 1),
            name: n[1].is_multiple_of(2).then(|| format!("Look {}", n[3] % 4)),
            media: (n[1] % 3 == 1)
                .then(|| (!n[3].is_multiple_of(3)).then(|| media[n[2] % 4].to_owned())),
            live_video: (n[1] % 4 == 2).then(|| n[3].is_multiple_of(2).then(|| "m1".to_owned())),
            preset: None,
        },
        8 => Op::ChooseVersion {
            photo: photo_id,
            index: n[2] % (versions + 1),
        },
        9 => Op::AddAlbum {
            album: Album {
                id: if n[3].is_multiple_of(9) {
                    "l1".into()
                } else {
                    String::new()
                },
                name: format!("Album {}", n[1] % 5),
                // Inside another album one time in two, now and then one that is not there.
                parent: n[1].is_multiple_of(2).then(|| pick(&albums, n[3], "l99")),
                photos: some(&photos, n[2]),
            },
            index: n[3].is_multiple_of(2).then_some(n[2] % 3),
            descendants: vec![],
        },
        10 => Op::RemoveAlbum { id: album_id },
        11 => Op::SetAlbum {
            id: album_id,
            name: n[1]
                .is_multiple_of(2)
                .then(|| format!("Album {}", n[3] % 5)),
            photos: n[3].is_multiple_of(2).then(|| some(&photos, n[1])),
        },
        12 => Op::MoveAlbum {
            // Into another album, to the top level, or where it is; now and then into one
            // inside it, or itself, which is refused.
            parent: match n[1] % 3 {
                0 => Some(Some(pick(&albums, n[3], "l99"))),
                1 => Some(None),
                _ => None,
            },
            id: album_id,
            index: n[3] % 3,
        },
        13 => Op::PutPhotos {
            album: album_id,
            photos: some(
                if n[3].is_multiple_of(7) {
                    &held
                } else {
                    &outside
                },
                n[1],
            ),
            at: n[3].is_multiple_of(2).then_some(n[3] % 4),
        },
        14 => Op::TakePhotos {
            album: album_id,
            photos: some(
                if n[3].is_multiple_of(7) {
                    &outside
                } else {
                    &held
                },
                n[1],
            ),
        },
        15 => Op::MovePhotos {
            album: album_id,
            photos: some(&held, n[1]),
            at: n[3] % 4,
        },
        16 => Op::AddLayer {
            photo: photo_id,
            layer: Layer {
                opacity: if n[1].is_multiple_of(5) { 0.5 } else { 1.0 },
                ..Layer::new("", layer_content(n[2], n[3]))
            },
            // Now and then at a place of its own, past the end now and then.
            index: n[1].is_multiple_of(3).then_some(n[3] % (layers.len() + 2)),
        },
        17 => Op::RemoveLayer {
            photo: photo_id,
            layer: layer_id,
        },
        18 => Op::SetLayer {
            photo: photo_id,
            layer: layer_id,
            name: n[1]
                .is_multiple_of(2)
                .then(|| format!("Layer {}", n[3] % 3)),
            opacity: n[2].is_multiple_of(3).then(|| number(n[3] % 3) / 2.0),
            blend: (n[1] % 5 == 3).then_some(Composite::Multiply),
            visible: (n[3] % 4 == 1).then_some(n[1].is_multiple_of(2)),
            locked: (n[2] % 5 == 2).then_some(n[3].is_multiple_of(2)),
            mask: (n[1] % 3 == 1).then(|| {
                n[2].is_multiple_of(2).then(|| Mask {
                    pixels: hash_of(n[3]),
                    enabled: true,
                })
            }),
            // Now and then a content, of another kind (which is refused) or of its own.
            content: n[3].is_multiple_of(7).then(|| layer_content(n[2], n[1])),
        },
        19 => Op::MoveLayer {
            photo: photo_id,
            layer: layer_id,
            index: n[2] % (layers.len() + 1),
        },
        20 => Op::SetPhotoSelection {
            photo: photo_id,
            selection: n[2].is_multiple_of(2).then(|| Selection {
                mask: hash_of(n[3]),
            }),
        },
        // Effects of a group, of none (which are kept as none), or none.
        _ => Op::SetPhotoEffects {
            photo: photo_id,
            effects: match n[2] % 3 {
                0 => None,
                1 => Some(Effects {
                    grain: Some(GRAIN_DEFAULT),
                    ..Effects::default()
                }),
                _ => Some(Effects::default()),
            },
        },
    }
}

/// A hash of the pixel store made of `n`: its last byte written 32 times.
fn hash_of(n: usize) -> Hash {
    Hash(format!("{:02x}", n % 256).repeat(32))
}

/// The content of a layer made of `kind` and `n`: pixels, the pixels that the retouching tools
/// paint into (moved to the right), smoothing, an adjustment of no node, beauty as Natural sets it,
/// or a reshaping as Refined sets it whose legs grow the picture by 6 rows.
fn layer_content(kind: usize, n: usize) -> LayerContent {
    match kind % 6 {
        0 => LayerContent::Pixel {
            pixels: hash_of(n),
            transform: Affine::IDENTITY,
            retouch: false,
            generated: false,
        },
        1 => LayerContent::Pixel {
            pixels: hash_of(n),
            transform: Affine([1.0, 0.0, 0.0, 1.0, number(n % 50), 0.0]),
            retouch: true,
            generated: false,
        },
        2 => LayerContent::Smooth(Smooth {
            strength: 0.5,
            texture: 0.75,
            radius: 12.0,
        }),
        3 => LayerContent::Adjust {
            grade: Grade::default(),
        },
        4 => LayerContent::Beauty(Box::new(Beauty::styled(Style::Natural, 1.0))),
        _ => LayerContent::Reshape(Box::new(Reshape {
            legs: 0.5,
            band: Some([0.0, 100.0]),
            ..Reshape::styled(Style::Refined, 1.0)
        })),
    }
}

#[test]
fn random_operations_on_photos_are_taken_back_by_their_inverses_or_change_nothing() {
    let mut project = studio();
    let mut done_by_kind = std::collections::BTreeMap::<String, usize>::new();
    let mut refusals = 0;
    let mut n: u64 = 0x2545_f491_4f6c_dd1d;
    for _ in 0..3000 {
        let mut next = || {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            usize::try_from(n >> 40).unwrap()
        };
        let op = op_of(&project, [next(), next(), next(), next()]);
        let before = project.clone();
        if let Ok((done, inverse)) = apply_done(&mut project, op.clone()) {
            let name = serde_json::to_value(&op).unwrap()["op"]
                .as_str()
                .unwrap()
                .to_owned();
            *done_by_kind.entry(name).or_default() += 1;
            valid(&project);
            let after = project.clone();
            let mut undone = after.clone();
            let again = apply(&mut undone, inverse.clone())
                .unwrap_or_else(|e| panic!("{inverse:?} of {op:?}: {e}"));
            assert_eq!(
                undone,
                Project {
                    next_id: after.next_id,
                    ..before
                },
                "{op:?}"
            );
            assert_eq!(again, done, "{op:?}");
            apply(&mut undone, again).unwrap();
            assert_eq!(undone, after, "{op:?}");
        } else {
            assert_eq!(project, before, "{op:?}");
            refusals += 1;
        }
    }
    // Every kind, the six of the layers, selections and effects among them; each done 5 times at
    // least (measured at the first run: the least of the six is move_layer, 13 times, and the
    // least of every kind remove_version, 8).
    assert_eq!(done_by_kind.len(), 21, "{done_by_kind:?}");
    assert!(
        done_by_kind.values().all(|&count| count >= 5),
        "{done_by_kind:?}"
    );
    assert!(refusals >= 100, "{refusals} refused");
    assert!(!project.photos.is_empty() || !project.albums.is_empty());
}

// ---------------------------------------------------------------------------------------------
// The node of the Photo tab
// ---------------------------------------------------------------------------------------------

/// The edit that sets sliders of the Photo tab of `photo`.
fn sliders(photo: &str, change: BasicChange) -> Edit {
    Edit::SetPhotoBasic {
        photo: photo.into(),
        settings: change,
        layer: None,
    }
}

/// A change of Exposure alone.
fn exposure(stops: f64) -> BasicChange {
    BasicChange {
        exposure: Some(stops),
        ..BasicChange::default()
    }
}

/// The settings of the node of the Photo tab of the grade of `photo`.
fn basic_of(project: &Project, photo_id: &str) -> Basic {
    let grade = &photo(project, photo_id).current().unwrap().grade;
    match &grade.photo_node().expect("a node of the Photo tab").kind {
        NodeKind::Photo(basic) => (**basic).clone(),
        _ => unreachable!("a node of the Photo tab"),
    }
}

/// A node of the Photo tab with `exposure`, its id `id`.
fn photo_node(id: &str, exposure: f64) -> Node {
    let mut node = Node::new(id, Kind::Photo);
    node.kind = NodeKind::Photo(Box::new(Basic {
        exposure,
        ..Basic::default()
    }));
    node
}

/// Work `edit` out, which is refused, and check that it changed nothing; give why.
fn edit_refused(project: &mut Project, edit: Edit) -> OpError {
    let before = project.clone();
    let Err(error) = columbina_model::expand(project, edit.clone()) else {
        panic!("{edit:?} is refused")
    };
    assert_eq!(*project, before, "{edit:?}");
    match error {
        columbina_model::EditError::Op(error) => error,
        other => panic!("{edit:?}: {other}"),
    }
}

/// A grade of a node of the Photo tab `tab` with `exposure` and, after it, a corrector `node`
/// of `saturation`.
fn tab_then(tab: &str, exposure: f64, node: &str, saturation: f64) -> Grade {
    let mut grade = Grade {
        nodes: vec![photo_node(tab, exposure), corrector(node, saturation)],
        links: vec![
            Link::rgb("source", tab),
            Link::rgb(tab, node),
            Link::rgb(node, "output"),
        ],
    };
    grade.sort_links();
    grade
}

/// The saturation of the corrector `node` of `grade`.
fn saturation_of(grade: &Grade, node: &str) -> Param {
    match &grade.node(node).expect("the corrector").kind {
        NodeKind::Corrector(c) => c.primaries.saturation.clone(),
        _ => unreachable!("a corrector"),
    }
}

#[test]
fn a_photo_that_keeps_its_node_of_the_photo_tab_takes_the_rest_of_a_copied_grade_after_it() {
    let mut project = library();
    let clip = Target::Clip {
        timeline: "t1".into(),
        clip: "c1".into(),
    };
    // A clip of one corrector; p12 and p13 with sliders of their own and a corrector after them.
    for (grade, value) in [
        (clip.clone(), one_node(corrector("clipped", 75.0))),
        (photo_target("p12"), tab_then("tab12", 1.0, "after12", 20.0)),
        (
            photo_target("p13"),
            tab_then("tab13", -1.0, "after13", 30.0),
        ),
    ] {
        applied(&mut project, Op::SetGrade { grade, value });
    }
    let copy = |from: &Target, to: Vec<Target>, preserve_nodes: Option<u32>| Edit::CopyGrade {
        from: from.clone(),
        to,
        preserve_nodes,
        keyframes: None,
        keep_photo_node: true,
    };
    let mut history = History::new(project);

    // A clip's grade (a still of a clip): p13 keeps its sliders, the copy after them; p14, which
    // has none, takes the copy whole.
    history
        .edit(
            vec![copy(
                &clip,
                vec![photo_target("p13"), photo_target("p14")],
                None,
            )],
            "desktop",
        )
        .unwrap();
    let p13 = &photo(history.project(), "p13").versions[0].grade;
    assert_eq!(
        p13.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        ["tab13", "clipped"]
    );
    assert!((basic_of(history.project(), "p13").exposure + 1.0).abs() < 1e-12);
    assert_eq!(saturation_of(p13, "clipped"), Param::Fixed(75.0));
    assert!(p13.is_complete());
    assert_eq!(
        p13.link_into("tab13", Port::Rgb, 0)
            .map(|l| l.from.as_str()),
        Some("source")
    );
    assert_eq!(
        p13.link_into("clipped", Port::Rgb, 0)
            .map(|l| l.from.as_str()),
        Some("tab13")
    );
    assert_eq!(
        photo(history.project(), "p14").versions[0].grade,
        one_node(corrector("clipped", 75.0))
    );

    // A photo's grade (a still of a photo): its node of the Photo tab does not come with it, and
    // the target's sliders stay; the target without one takes the rest alone.
    history
        .edit(
            vec![copy(
                &photo_target("p12"),
                vec![photo_target("p13"), photo_target("p14")],
                None,
            )],
            "desktop",
        )
        .unwrap();
    let p13 = &photo(history.project(), "p13").versions[0].grade;
    assert_eq!(
        p13.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        ["tab13", "after12"]
    );
    assert!((basic_of(history.project(), "p13").exposure + 1.0).abs() < 1e-12);
    assert!(p13.is_complete());
    let p14 = &photo(history.project(), "p14").versions[0].grade;
    assert!(p14.photo_node().is_none());
    assert_eq!(
        p14.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        ["after12"]
    );
    assert!(p14.is_complete());

    // Nodes preserved are counted after the node of the Photo tab: p13 keeps it and its first
    // node after it, in place of the first node of the copy.
    history
        .edit(
            vec![copy(&clip, vec![photo_target("p13")], Some(1))],
            "desktop",
        )
        .unwrap();
    let p13 = &photo(history.project(), "p13").versions[0].grade;
    assert_eq!(
        p13.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        ["tab13", "after12"]
    );
    assert_eq!(saturation_of(p13, "after12"), Param::Fixed(20.0));
    valid(history.project());

    // Of no effect on a clip: a photo's grade goes there without its node of the Photo tab, as
    // it always does.
    history
        .edit(
            vec![copy(&photo_target("p13"), vec![clip.clone()], None)],
            "desktop",
        )
        .unwrap();
    let on_clip = &history.project().timelines[0]
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|c| c.id == "c1")
        .unwrap()
        .grade;
    assert_eq!(
        on_clip
            .nodes
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
        ["after12"]
    );

    // Written only where it is true, and read so.
    let edit = copy(&clip, vec![photo_target("p13")], None);
    let written = serde_json::to_value(&edit).unwrap();
    assert_eq!(written["keep_photo_node"], true);
    assert_eq!(serde_json::from_value::<Edit>(written).unwrap(), edit);
    let without = Edit::CopyGrade {
        from: clip,
        to: vec![photo_target("p13")],
        preserve_nodes: None,
        keyframes: None,
        keep_photo_node: false,
    };
    assert!(serde_json::to_value(&without)
        .unwrap()
        .get("keep_photo_node")
        .is_none());
}

#[test]
fn the_first_slider_moved_gives_a_photo_its_node_of_the_photo_tab_first_and_undo_takes_it_away() {
    let mut project = library();
    // p12 has a corrector of its own already, which the source feeds.
    let (done, _) = applied(
        &mut project,
        Op::AddNode {
            grade: photo_target("p12"),
            node: corrector("", 70.0),
            index: None,
            links: vec![Link::rgb("source", ""), Link::rgb("", "output")],
        },
    );
    let Op::AddNode { node, .. } = done else {
        panic!("{done:?}")
    };
    let graded = node.id;
    let before = project.clone();
    let mut history = History::new(project);
    let change = BasicChange {
        exposure: Some(1.0),
        shadows: Some(30.0),
        ..BasicChange::default()
    };
    let made = history
        .edit(vec![sliders("p12", change)], "desktop")
        .unwrap();
    // One `add_node`, first, with the settings, taking what the source fed.
    let [Op::AddNode {
        grade, node, index, ..
    }] = made.applied.done.as_slice()
    else {
        panic!("{:?}", made.applied.done)
    };
    assert_eq!(*grade, photo_target("p12"));
    assert_eq!(*index, Some(0));
    let id = node.id.clone();
    assert_eq!(node.kind.kind(), Kind::Photo);
    let project = history.project();
    valid(project);
    let grade = &photo(project, "p12").versions[0].grade;
    assert_eq!(grade.nodes[0].id, id);
    assert_eq!(grade.nodes[1].id, graded);
    assert_eq!(
        grade.links,
        vec![
            Link::rgb(id.clone(), graded.clone()),
            Link::rgb("source", id.clone()),
            Link::rgb(graded.clone(), "output"),
        ]
    );
    assert!(grade.is_complete());
    assert_eq!(
        basic_of(project, "p12"),
        Basic {
            exposure: 1.0,
            shadows: 30.0,
            ..Basic::default()
        }
    );
    // The next slider moved sets the node that is there, the others kept.
    let set = history
        .edit(
            vec![sliders(
                "p12",
                BasicChange {
                    contrast: Some(-20.0),
                    exposure: Some(0.5),
                    ..BasicChange::default()
                },
            )],
            "desktop",
        )
        .unwrap();
    assert_eq!(
        set.applied.done,
        vec![Op::SetNode {
            grade: photo_target("p12"),
            id: id.clone(),
            label: None,
            enabled: None,
            locked: None,
            pos: None,
            params: Some(json!({"exposure": 0.5, "contrast": -20.0})),
        }]
    );
    assert_eq!(
        basic_of(history.project(), "p12"),
        Basic {
            exposure: 0.5,
            shadows: 30.0,
            contrast: -20.0,
            ..Basic::default()
        }
    );
    // Undone, the node is taken away again, and what the source fed is as it was.
    history.undo("desktop").unwrap().unwrap();
    history.undo("desktop").unwrap().unwrap();
    let mut expected = before.clone();
    expected.next_id = history.project().next_id;
    assert_eq!(*history.project(), expected);
    // Redone, it is made again with its id.
    history.redo("desktop").unwrap().unwrap();
    assert_eq!(
        photo(history.project(), "p12").versions[0].grade.nodes[0].id,
        id
    );
    // A grade of no node is given the node alone, between the source and the output.
    let mut history = History::new(before);
    history
        .edit(vec![sliders("p13", exposure(-2.0))], "desktop")
        .unwrap();
    let grade = &photo(history.project(), "p13").versions[0].grade;
    let id = grade.nodes[0].id.clone();
    assert_eq!(grade.nodes.len(), 1);
    assert_eq!(
        grade.links,
        vec![Link::rgb("source", id.clone()), Link::rgb(id, "output")]
    );
    valid(history.project());
}

#[test]
fn a_drag_of_a_slider_of_the_photo_tab_is_one_step_to_undo() {
    let project = library();
    let before = project.clone();
    let mut history = History::new(project);
    let mut keep = |change: Change, _: &[Op]| change;
    for (at, stops) in [0.3, 0.6, 0.9, 1.2].into_iter().enumerate() {
        let changed = history
            .change_in_gesture(
                vec![Change::Edit(sliders("p14", exposure(stops)))],
                "desktop",
                &mut keep,
                "exposure",
                false,
            )
            .unwrap();
        assert_eq!(changed.merged, at > 0, "{at}");
        let op = &changed.applied.done[0];
        if at == 0 {
            assert!(matches!(op, Op::AddNode { .. }), "{op:?}");
        } else {
            assert!(matches!(op, Op::SetNode { .. }), "{op:?}");
        }
    }
    assert_eq!(history.end_gesture(), Some(true));
    assert!((basic_of(history.project(), "p14").exposure - 1.2).abs() < 1e-12);
    // One undo takes the whole drag back, the node with it.
    history.undo("desktop").unwrap().unwrap();
    let mut expected = before;
    expected.next_id = history.project().next_id;
    assert_eq!(*history.project(), expected);
}

#[test]
fn the_node_of_the_photo_tab_stays_first_once_and_fed_by_the_source() {
    let mut project = library();
    let target = photo_target("p12");
    columbina_model::expand(&mut project, sliders("p12", exposure(1.0))).unwrap();
    valid(&project);
    let p = photo(&project, "p12").versions[0].grade.nodes[0].id.clone();
    let place = range("photo_node_place");
    // A node put before it.
    assert_eq!(
        refused(
            &mut project,
            Op::AddNode {
                grade: target.clone(),
                node: corrector("", 60.0),
                index: Some(0),
                links: vec![],
            }
        ),
        place
    );
    assert_eq!(
        edit_refused(
            &mut project,
            Edit::AddSerial {
                grade: target.clone(),
                node: "source".into(),
                windows: vec![],
            }
        ),
        place
    );
    // A corrector after it is as any node is.
    columbina_model::expand(
        &mut project,
        Edit::AddSerial {
            grade: target.clone(),
            node: p.clone(),
            windows: vec![],
        },
    )
    .unwrap();
    valid(&project);
    let after = photo(&project, "p12").versions[0].grade.nodes[1].id.clone();
    // The source into another node beside it.
    assert_eq!(
        refused(
            &mut project,
            Op::Connect {
                grade: target.clone(),
                link: Link::rgb("source", after),
            }
        ),
        place
    );
    // A second one.
    assert_eq!(
        refused(
            &mut project,
            Op::AddNode {
                grade: target.clone(),
                node: photo_node("", 0.5),
                index: None,
                links: vec![],
            }
        ),
        place
    );
    // Taken out of the tree, it leaves the grade not complete, as any node does.
    columbina_model::expand(
        &mut project,
        Edit::ExtractNode {
            grade: target.clone(),
            node: p.clone(),
        },
    )
    .unwrap();
    valid(&project);
    let grade = &photo(&project, "p12").versions[0].grade;
    assert_eq!(grade.nodes[0].id, p);
    assert!(!grade.is_complete());
    // Its settings take no keys: a photo has no frames.
    assert_eq!(
        refused(
            &mut project,
            Op::SetKeys {
                grade: target.clone(),
                id: p.clone(),
                path: "exposure".into(),
                param: Param::Fixed(2.0),
            }
        ),
        missing("setting", "exposure")
    );
    assert!(matches!(
        refused(
            &mut project,
            Op::SetNode {
                grade: target.clone(),
                id: p.clone(),
                label: None,
                enabled: None,
                locked: None,
                pos: None,
                params: Some(json!({"exposure": {"keys": [
                    {"frame": 0, "value": 1.0, "interp": "linear"}
                ]}})),
            }
        ),
        OpError::Params { .. }
    ));
    // Settings out of their bounds, none at all, a photo that is not there, a node locked.
    assert_eq!(
        edit_refused(&mut project, sliders("p12", exposure(5.5))),
        range("exposure")
    );
    assert_eq!(
        edit_refused(
            &mut project,
            sliders(
                "p12",
                BasicChange {
                    dehaze: Some(-101.0),
                    ..BasicChange::default()
                }
            )
        ),
        range("dehaze")
    );
    assert_eq!(
        edit_refused(&mut project, sliders("p12", BasicChange::default())),
        range("settings")
    );
    assert_eq!(
        edit_refused(&mut project, sliders("p99", exposure(1.0))),
        missing("photo", "p99")
    );
    applied(
        &mut project,
        Op::SetNode {
            grade: target.clone(),
            id: p.clone(),
            label: None,
            enabled: None,
            locked: Some(true),
            pos: None,
            params: None,
        },
    );
    assert_eq!(
        edit_refused(&mut project, sliders("p12", exposure(2.0))),
        OpError::NodeLocked { node: p }
    );
    // A look added with the node anywhere but first.
    let mut look = Look::new("Late");
    look.grade = Grade {
        nodes: vec![corrector("n3", 40.0), photo_node("n4", 1.0)],
        links: vec![
            Link::rgb("source", "n3"),
            Link::rgb("n3", "n4"),
            Link::rgb("n4", "output"),
        ],
    };
    assert_eq!(
        refused(
            &mut project,
            Op::AddVersion {
                photo: "p13".into(),
                look: Some(look),
                index: None,
            }
        ),
        place
    );
}

#[test]
fn only_a_photo_has_the_node_of_the_photo_tab() {
    let mut project = library();
    let clip = Target::Clip {
        timeline: "t1".into(),
        clip: "c1".into(),
    };
    let alone = Grade {
        nodes: vec![photo_node("n3", 1.0)],
        links: vec![Link::rgb("source", "n3"), Link::rgb("n3", "output")],
    };
    let outside = range("photo_node");
    assert_eq!(
        refused(
            &mut project,
            Op::SetGrade {
                grade: clip,
                value: alone.clone(),
            }
        ),
        outside
    );
    assert_eq!(
        refused(
            &mut project,
            Op::AddNode {
                grade: Target::Timeline {
                    timeline: "t1".into(),
                },
                node: photo_node("", 1.0),
                index: Some(0),
                links: vec![Link::rgb("source", ""), Link::rgb("", "output")],
            }
        ),
        outside
    );
    // Nor is a project read with one elsewhere.
    let mut written = serde_json::to_value(&project).unwrap();
    written["timelines"][0]["grade"] = serde_json::to_value(&alone).unwrap();
    assert!(Project::from_value(written).is_err());
    // A photo's grade has it, as a client may add it.
    let mut look = Look::new(FIRST_VERSION);
    look.grade = alone;
    let mut photo = Photo::new("", "m7");
    photo.versions = vec![look];
    applied(
        &mut project,
        Op::AddPhotos {
            photos: vec![PhotoPlace {
                photo,
                index: None,
                albums: vec![],
            }],
        },
    );
}

#[test]
fn a_version_and_a_copied_grade_keep_the_node_of_the_photo_tab_first() {
    let mut history = History::new(library());
    // p12: the node of the Photo tab and a corrector after it; p14: a node of its own.
    history
        .edit(
            vec![
                sliders("p12", exposure(1.0)),
                sliders("p14", exposure(-1.0)),
            ],
            "desktop",
        )
        .unwrap();
    let p12 = photo(history.project(), "p12").versions[0].grade.nodes[0]
        .id
        .clone();
    history
        .edit(
            vec![Edit::AddSerial {
                grade: photo_target("p12"),
                node: p12.clone(),
                windows: vec![],
            }],
            "desktop",
        )
        .unwrap();
    let mut project = history.project().clone();
    // A version added as a copy of the current one has it, first.
    applied(
        &mut project,
        Op::AddVersion {
            photo: "p12".into(),
            look: None,
            index: None,
        },
    );
    let copy = &photo(&project, "p12").versions[1].grade;
    assert_eq!(copy.nodes[0].kind.kind(), Kind::Photo);
    assert_eq!(copy, &photo(&project, "p12").versions[0].grade);
    let mut history = History::new(project);
    // Copied to another photo, the grade keeps it first.
    history
        .edit(
            vec![Edit::CopyGrade {
                from: photo_target("p12"),
                to: vec![photo_target("p13")],
                preserve_nodes: None,
                keyframes: None,
                keep_photo_node: false,
            }],
            "desktop",
        )
        .unwrap();
    let grade = &photo(history.project(), "p13").versions[0].grade;
    assert_eq!(grade.nodes.len(), 2);
    assert_eq!(
        grade.photo_node().map(|n| n.id.as_str()),
        Some(p12.as_str())
    );
    assert!((basic_of(history.project(), "p13").exposure - 1.0).abs() < 1e-12);
    // Kept, the first node of p14 takes the place of that of p12, its settings and all.
    history
        .edit(
            vec![Edit::CopyGrade {
                from: photo_target("p12"),
                to: vec![photo_target("p14")],
                preserve_nodes: Some(1),
                keyframes: None,
                keep_photo_node: false,
            }],
            "desktop",
        )
        .unwrap();
    assert!((basic_of(history.project(), "p14").exposure + 1.0).abs() < 1e-12);
    assert_eq!(
        photo(history.project(), "p14").versions[0]
            .grade
            .nodes
            .len(),
        2
    );
    // Copied to a clip, it goes without its node of the Photo tab, the rest fed by the source.
    let clip = Target::Clip {
        timeline: "t1".into(),
        clip: "c1".into(),
    };
    history
        .edit(
            vec![Edit::CopyGrade {
                from: photo_target("p12"),
                to: vec![clip.clone()],
                preserve_nodes: None,
                keyframes: None,
                keep_photo_node: false,
            }],
            "desktop",
        )
        .unwrap();
    let on_clip = &history.project().timelines[0]
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|c| c.id == "c1")
        .unwrap()
        .grade;
    assert_eq!(on_clip.nodes.len(), 1);
    assert_eq!(on_clip.nodes[0].kind.kind(), Kind::Corrector);
    assert!(on_clip.is_complete());
    assert_eq!(
        on_clip
            .link_into(&on_clip.nodes[0].id, Port::Rgb, 0)
            .map(|l| l.from.as_str()),
        Some("source")
    );
    // Appended to a photo, its node of the Photo tab is left out: p14 keeps its own, first.
    history
        .edit(
            vec![Edit::AppendNodeGraph {
                from: photo_target("p13"),
                to: vec![photo_target("p14"), clip],
                keyframes: None,
            }],
            "desktop",
        )
        .unwrap();
    let grade = &photo(history.project(), "p14").versions[0].grade;
    assert_eq!(grade.nodes.len(), 3);
    assert_eq!(
        grade
            .nodes
            .iter()
            .filter(|n| n.kind.kind() == Kind::Photo)
            .count(),
        1
    );
    assert!((basic_of(history.project(), "p14").exposure + 1.0).abs() < 1e-12);
    assert!(grade.is_complete());
    valid(history.project());
}
