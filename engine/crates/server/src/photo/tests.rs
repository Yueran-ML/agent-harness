//! Photos drawn on the card, held to what they are: a photo drawn in tiles is the photo drawn
//! whole, each setting of a frame puts the pixels of the picture where it should, a photo wider
//! than the card draws at once is drawn in tiles, a thumbnail is drawn again only when what makes
//! it changes, and the photo monitor shows a photo in place of its timeline, uncropped or compared
//! with a look before it, and lets it go.
//!
//! These need a graphics card (or the software adapter of the system): without one they are
//! skipped, as the compositor's are (`columbina_compose::gpu_for_tests`).

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use columbina_compose::Gpu;
use columbina_model::grade::{Grade, Kind, Link, Node, NodeKind, Param, Window, WindowShape};
use columbina_model::photo::{Frame, Photo, Rect};
use columbina_model::{Media, Project};
use serde_json::json;

use super::draw::{Output, Quality, Request};
use super::geometry::Area;
use super::{Drawer, Library};
use crate::gpu::Graphics;
use crate::grading::LutPlaces;
use crate::scopes::{Scopes, Shown};

/// A picture of `width` × `height` written as a PNG of 8 bits at `path`, each pixel what
/// `pixel` gives.
pub(super) fn png(path: &Path, width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) {
    image::RgbImage::from_fn(width, height, |x, y| image::Rgb(pixel(x, y)))
        .save(path)
        .unwrap();
}

/// A project with a still of `width` × `height` at `path`, its media `m9` turned and mirrored
/// as `rotation` and `mirror` say, and a photo `p1` of it.
pub(super) fn project(
    path: &Path,
    (width, height): (u32, u32),
    rotation: i16,
    mirror: bool,
) -> Project {
    let mut project = Project::sample();
    let mut media: Media = Media::clone(&project.media[0]);
    media.id = "m9".into();
    media.path = path.to_string_lossy().into_owned();
    media.name = "still.png".into();
    let video = media.facts.video.as_mut().unwrap();
    video.still = true;
    video.width = width;
    video.height = height;
    video.rotation = rotation;
    video.mirror = mirror;
    video.color = None;
    project.media.push(media.into());
    project.photos.push(Photo::new("p1", "m9").into());
    project
}

/// The frame of the current version of photo `p1` set to `frame`.
pub(super) fn framed(project: &Project, frame: Frame) -> Project {
    let mut project = project.clone();
    project.photos[0].current_mut().unwrap().frame = frame;
    project
}

/// The grade of the current version of photo `p1` set to `grade`.
pub(super) fn graded(project: &Project, grade: Grade) -> Project {
    let mut project = project.clone();
    project.photos[0].current_mut().unwrap().grade = grade;
    project
}

/// A grade of one corrector: grey inside a round window left of the middle, and blurred.
pub(super) fn grey_window_blurred() -> Grade {
    let mut node = Node::new("n1", Kind::Corrector);
    let NodeKind::Corrector(settings) = &mut node.kind else {
        unreachable!("a corrector")
    };
    settings.primaries.saturation = Param::Fixed(0.0);
    let mut window = Window::new("w1", WindowShape::circular());
    window.transform.pan = Param::Fixed(30.0);
    settings.windows.push(window);
    settings.blur.radius.r = Param::Fixed(0.7);
    settings.blur.radius.g = Param::Fixed(0.7);
    settings.blur.radius.b = Param::Fixed(0.7);
    Grade {
        nodes: vec![node],
        links: vec![Link::rgb("source", "n1"), Link::rgb("n1", "output")],
    }
}

pub(super) fn drawer(gpu: Arc<Gpu>, dir: &Path) -> Drawer {
    Drawer::new(
        gpu,
        Library::default(),
        LutPlaces::with_library(dir, vec![]),
    )
}

/// The floats of what `request` draws of `project`, and its size.
fn floats(drawer: &mut Drawer, project: &Project, request: &Request) -> (Vec<f32>, (u32, u32)) {
    let drawn = drawer.draw(project, request).unwrap();
    let size = drawn.target.size();
    (drawn.target.read_floats().unwrap(), size)
}

fn pixel(floats: &[f32], width: u32, (x, y): (u32, u32)) -> [f32; 3] {
    let at = (y as usize * width as usize + x as usize) * 4;
    [floats[at], floats[at + 1], floats[at + 2]]
}

#[test]
fn a_photo_drawn_in_tiles_is_the_photo_drawn_whole() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    png(&path, 300, 200, |x, y| {
        [
            u8::try_from(x * 255 / 299).unwrap(),
            u8::try_from(y * 255 / 199).unwrap(),
            128,
        ]
    });
    // Turned, flipped, straightened and cropped; graded with a window and a blur, whose
    // neighbourhoods reach across the tiles.
    let project = graded(
        &framed(
            &project(&path, (300, 200), 0, false),
            Frame {
                crop: Some(Rect {
                    x: 10.0,
                    y: 20.0,
                    width: 170.0,
                    height: 260.0,
                }),
                angle: 7.5,
                turns: 1,
                flip_horizontal: true,
                flip_vertical: false,
            },
        ),
        grey_window_blurred(),
    );
    let mut drawer = drawer(gpu, dir.path());
    for (scale, own_size) in [(1.0, true), (0.5, false)] {
        let whole = Request::whole("p1", scale);
        let (all, (width, height)) = floats(&mut drawer, &project, &whole);
        if own_size {
            assert_eq!((width, height), (170, 260));
            // The window greys some of it, and leaves the rest in colour.
            let pixels: Vec<[f32; 3]> = (0..width * height)
                .map(|at| pixel(&all, width, (at % width, at / width)))
                .collect();
            assert!(pixels
                .iter()
                .any(|p| (p[0] - p[1]).abs() < 0.01 && p[0] > 0.05));
            assert!(pixels.iter().any(|p| (p[0] - p[1]).abs() > 0.1));
        }
        let mut tiled = vec![f32::NAN; all.len()];
        let size = drawer
            .draw_tiled(&project, "p1", scale, Output::Shown, 64, |tile| {
                for row in 0..tile.area.height {
                    for column in 0..tile.area.width {
                        let from = (row as usize * tile.area.width as usize + column as usize) * 4;
                        let to = ((tile.area.y + row) as usize * width as usize
                            + (tile.area.x + column) as usize)
                            * 4;
                        tiled[to..to + 4].copy_from_slice(&tile.rgba[from..from + 4]);
                    }
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(size, (width, height));
        assert!(
            tiled.iter().all(|value| !value.is_nan()),
            "the tiles cover the photo"
        );
        let worst = all
            .iter()
            .zip(&tiled)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(worst < 4e-3, "at {scale}, a tile differs by {worst}");
    }
    assert_eq!(gpu_errors(&drawer), 0);
}

fn gpu_errors(drawer: &Drawer) -> u64 {
    drawer.gpu().uncaught_errors().0
}

/// A grade of the node of the Photo tab with every slider that reads the pixels about each one
/// moved (Highlights, Shadows, Texture, Clarity, Dehaze), and a blurred corrector after it.
fn sliders_of_the_photo_tab() -> Grade {
    let mut photo = Node::new("p", Kind::Photo);
    photo.kind = NodeKind::Photo(Box::new(columbina_model::grade::Basic {
        exposure: 0.3,
        highlights: -70.0,
        shadows: 60.0,
        texture: 70.0,
        clarity: 50.0,
        dehaze: 40.0,
        ..columbina_model::grade::Basic::default()
    }));
    let mut blurred = grey_window_blurred();
    blurred.nodes.insert(0, photo);
    blurred.links = vec![
        Link::rgb("source", "p"),
        Link::rgb("p", "n1"),
        Link::rgb("n1", "output"),
    ];
    blurred.sort_links();
    blurred
}

#[test]
fn a_photo_with_the_sliders_of_the_photo_tab_drawn_in_tiles_is_the_photo_drawn_whole() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    // A pale sky over a darker ground with stripes: haze, regions and detail on every tile.
    png(&path, 300, 200, |x, y| {
        let stripes = if (x / 3 + y / 5) % 2 == 0 { 20 } else { 0 };
        if y < 90 {
            [200, 205, 215]
        } else {
            let ground = u8::try_from(40 + x * 120 / 299).unwrap() + stripes;
            [ground, ground - 10, 30]
        }
    });
    let project = graded(
        &framed(
            &project(&path, (300, 200), 0, false),
            Frame {
                crop: Some(Rect {
                    x: 5.0,
                    y: 10.0,
                    width: 280.0,
                    height: 180.0,
                }),
                angle: -4.0,
                turns: 0,
                flip_horizontal: false,
                flip_vertical: true,
            },
        ),
        sliders_of_the_photo_tab(),
    );
    let mut drawer = drawer(gpu, dir.path());
    // The sliders change the photo.
    let plain = graded(&project, Grade::default());
    let (moved, _) = floats(&mut drawer, &project, &Request::whole("p1", 1.0));
    let (still, _) = floats(&mut drawer, &plain, &Request::whole("p1", 1.0));
    let changed = moved
        .iter()
        .zip(&still)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(changed > 0.05, "the sliders change only {changed}");
    for scale in [1.0, 0.5] {
        let (all, (width, _)) = floats(&mut drawer, &project, &Request::whole("p1", scale));
        let mut tiled = vec![f32::NAN; all.len()];
        drawer
            .draw_tiled(&project, "p1", scale, Output::Shown, 64, |tile| {
                for row in 0..tile.area.height {
                    for column in 0..tile.area.width {
                        let from = (row as usize * tile.area.width as usize + column as usize) * 4;
                        let to = ((tile.area.y + row) as usize * width as usize
                            + (tile.area.x + column) as usize)
                            * 4;
                        tiled[to..to + 4].copy_from_slice(&tile.rgba[from..from + 4]);
                    }
                }
                Ok(())
            })
            .unwrap();
        assert!(tiled.iter().all(|value| !value.is_nan()));
        let worst = all
            .iter()
            .zip(&tiled)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(worst < 4e-3, "at {scale}, a tile differs by {worst}");
    }
    assert_eq!(gpu_errors(&drawer), 0);
}

#[test]
#[allow(
    clippy::too_many_lines,
    clippy::type_complexity,
    reason = "one case after another, each a tuple"
)]
fn each_setting_of_a_frame_puts_the_pixels_of_the_picture_where_it_should() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    // Grey, with red in its top left corner as it is stored.
    png(&path, 40, 20, |x, y| {
        if x < 4 && y < 4 {
            [255, 0, 0]
        } else {
            [128, 128, 128]
        }
    });
    let red = |rgb: [f32; 3]| rgb[0] > 0.9 && rgb[1] < 0.1 && rgb[2] < 0.1;
    let grey = |rgb: [f32; 3]| rgb.iter().all(|v| (v - 0.502).abs() < 0.02);
    let black = |rgb: [f32; 3]| rgb.iter().all(|v| v.abs() < 0.01);
    let plain = project(&path, (40, 20), 0, false);
    let mut drawer = drawer(gpu, dir.path());
    // (what is set, the size of the photo, where the red is, where it is grey)
    let cases: Vec<(Project, (u32, u32), (u32, u32), (u32, u32))> = vec![
        (plain.clone(), (40, 20), (1, 1), (38, 18)),
        (
            framed(
                &plain,
                Frame {
                    turns: 1,
                    ..Frame::default()
                },
            ),
            (20, 40),
            (18, 1),
            (1, 1),
        ),
        (
            framed(
                &plain,
                Frame {
                    flip_horizontal: true,
                    ..Frame::default()
                },
            ),
            (40, 20),
            (38, 1),
            (1, 1),
        ),
        (
            framed(
                &plain,
                Frame {
                    flip_vertical: true,
                    ..Frame::default()
                },
            ),
            (40, 20),
            (1, 18),
            (1, 1),
        ),
        // Turned by its media (its EXIF), as a frame turns it.
        (
            project(&path, (40, 20), 90, false),
            (20, 40),
            (18, 1),
            (1, 1),
        ),
        // Mirrored by its media.
        (project(&path, (40, 20), 0, true), (40, 20), (38, 1), (1, 1)),
        // Cropped: the red is in its corner, a pixel of it.
        (
            framed(
                &plain,
                Frame {
                    crop: Some(Rect {
                        x: 3.0,
                        y: 3.0,
                        width: 10.0,
                        height: 6.0,
                    }),
                    ..Frame::default()
                },
            ),
            (10, 6),
            (0, 0),
            (5, 3),
        ),
    ];
    for (at, (project, size, reds, greys)) in cases.into_iter().enumerate() {
        let (drawn, got) = floats(&mut drawer, &project, &Request::whole("p1", 1.0));
        assert_eq!(got, size, "case {at}");
        assert!(
            red(pixel(&drawn, size.0, reds)),
            "case {at}: {:?}",
            pixel(&drawn, size.0, reds)
        );
        assert!(
            grey(pixel(&drawn, size.0, greys)),
            "case {at}: {:?}",
            pixel(&drawn, size.0, greys)
        );
    }
    // Straightened: the corners that the turn brings in are empty, and the middle stays.
    let straightened = framed(
        &plain,
        Frame {
            angle: 45.0,
            ..Frame::default()
        },
    );
    let (drawn, size) = floats(&mut drawer, &straightened, &Request::whole("p1", 1.0));
    assert_eq!(size, (40, 20));
    assert!(black(pixel(&drawn, 40, (0, 0))));
    assert!(black(pixel(&drawn, 40, (39, 19))));
    assert!(grey(pixel(&drawn, 40, (20, 10))));
    // Drawn at half its size, the photo is half as large, each side rounded.
    let (_, half) = floats(&mut drawer, &plain, &Request::whole("p1", 0.5));
    assert_eq!(half, (20, 10));
    // An area of it alone, where the red is.
    let (part, size) = floats(
        &mut drawer,
        &plain,
        &Request {
            area: Some(Area {
                x: 0,
                y: 0,
                width: 3,
                height: 3,
            }),
            ..Request::whole("p1", 1.0)
        },
    );
    assert_eq!(size, (3, 3));
    assert!(red(pixel(&part, 3, (2, 2))));
    // A photo that is not there.
    let missing = drawer
        .draw(&plain, &Request::whole("p9", 1.0))
        .err()
        .unwrap();
    assert_eq!(missing.data.unwrap()["reason"], "missing");
    assert_eq!(gpu_errors(&drawer), 0);
}

#[test]
fn a_photo_wider_than_the_card_draws_at_once_is_drawn_in_tiles_and_refused_whole() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let most = gpu.device().limits().max_texture_dimension_2d;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.png");
    let width = most + 100;
    png(&path, width, 2, |x, _| {
        let code = u8::try_from(x % 256).unwrap();
        [code, code, code]
    });
    let project = project(&path, (width, 2), 0, false);
    let mut drawer = drawer(gpu, dir.path());
    let whole = drawer
        .draw(&project, &Request::whole("p1", 1.0))
        .err()
        .unwrap();
    assert_eq!(whole.data.unwrap()["reason"], "size");
    let mut tiles = Vec::new();
    let size = drawer
        .draw_tiled(
            &project,
            "p1",
            1.0,
            Output::Shown,
            super::geometry::TILE,
            |tile| {
                // The last pixel of each tile is the code of its column, as the file has it.
                let last = tile.area.width - 1;
                let column = tile.area.x + last;
                let at = last as usize * 4;
                let wanted = f32::from(u8::try_from(column % 256).unwrap()) / 255.0;
                assert!(
                    (tile.rgba[at] - wanted).abs() < 0.01,
                    "column {column}: {} against {wanted}",
                    tile.rgba[at]
                );
                tiles.push(tile.area);
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(size, (width, 2));
    assert_eq!(tiles.len(), width.div_ceil(super::geometry::TILE) as usize);
    assert_eq!(tiles.last().unwrap().x + tiles.last().unwrap().width, width);
    // The view shows it made 16384 long, at most.
    assert!(super::geometry::shown_scale((width, 2)) < 1.0 || width <= 16384);
}

#[test]
fn a_thumbnail_is_drawn_again_only_when_its_frame_its_grade_or_its_file_changes() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    png(&path, 40, 20, |x, _| {
        if x < 20 {
            [200, 40, 40]
        } else {
            [40, 40, 200]
        }
    });
    let plain = project(&path, (40, 20), 0, false);
    let mut drawer = drawer(gpu, dir.path());
    let first = drawer.thumbnail(&plain, "p1", None, 10).unwrap();
    assert_eq!(
        (first["width"].clone(), first["height"].clone()),
        (json!(20), json!(10))
    );
    assert_eq!(first["photo"], "p1");
    assert!(first["png"].as_str().is_some_and(|png| !png.is_empty()));
    let drawn = drawer.drawn;
    // Again: nothing is drawn, and nothing read.
    assert_eq!(drawer.thumbnail(&plain, "p1", None, 10).unwrap(), first);
    assert_eq!(drawer.drawn, drawn);
    assert_eq!(drawer.library().decoded(), 1);
    // Another grade: drawn again.
    let greyed = graded(&plain, grey_window_blurred());
    let grey = drawer.thumbnail(&greyed, "p1", None, 10).unwrap();
    assert_eq!(drawer.drawn, drawn + 1);
    assert_ne!(grey["png"], first["png"]);
    // Another frame: drawn again, of its size.
    let turned = framed(
        &plain,
        Frame {
            turns: 1,
            ..Frame::default()
        },
    );
    let upright = drawer.thumbnail(&turned, "p1", None, 10).unwrap();
    assert_eq!(drawer.drawn, drawn + 2);
    assert_eq!(
        (upright["width"].clone(), upright["height"].clone()),
        (json!(5), json!(10))
    );
    // Within a box: as large as fits in it.
    let boxed = drawer.thumbnail(&plain, "p1", Some(8), 10).unwrap();
    assert_eq!(
        (boxed["width"].clone(), boxed["height"].clone()),
        (json!(8), json!(4))
    );
    // The file written again, of another size: read again, and drawn again.
    std::thread::sleep(Duration::from_millis(20));
    png(&path, 60, 20, |_, _| [90, 90, 90]);
    let again = drawer.thumbnail(&plain, "p1", None, 10).unwrap();
    assert_eq!(drawer.library().decoded(), 2);
    assert_eq!(again["width"], json!(30));
    // A photo that is not there is refused.
    assert!(drawer.thumbnail(&plain, "p9", None, 10).is_err());
}

#[test]
fn a_draft_is_drawn_from_a_coarser_level_and_is_near_the_sharp_picture() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    png(&path, 512, 256, |x, y| {
        [u8::try_from(x / 2).unwrap(), u8::try_from(y).unwrap(), 100]
    });
    let plain = project(&path, (512, 256), 0, false);
    let mut drawer = drawer(gpu, dir.path());
    let sharp = Request::whole("p1", 0.25);
    let draft = Request {
        quality: Quality::Draft,
        ..sharp.clone()
    };
    let (sharp, size) = floats(&mut drawer, &plain, &sharp);
    let (draft, draft_size) = floats(&mut drawer, &plain, &draft);
    assert_eq!(size, (128, 64));
    assert_eq!(draft_size, size, "a draft is of the size asked for");
    // A smooth ramp is much the same from either level.
    let worst = sharp
        .iter()
        .zip(&draft)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 0.03, "{worst}");
}

#[tokio::test]
async fn the_monitor_shows_a_photo_in_place_of_its_timeline_and_lets_it_go() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    png(&path, 40, 20, |_, _| [128, 128, 128]);
    let project = Arc::new(project(&path, (40, 20), 0, false));
    let graphics = Graphics::new();
    let held = Arc::new(AtomicBool::new(false));
    let released = Arc::new(AtomicUsize::new(0));
    let monitor = super::Monitor::new(super::monitor::Parts {
        graphics: Arc::clone(&graphics),
        library: Library::default(),
        places: LutPlaces::with_library(dir.path(), vec![]),
        view: Arc::default(),
        held: Arc::clone(&held),
        scopes: Scopes::new(false, graphics),
        release: Arc::new({
            let released = Arc::clone(&released);
            move || {
                released.fetch_add(1, Ordering::SeqCst);
            }
        }),
        page_marks: Arc::new(|| None::<Arc<columbina_view::marks::Marks>>),
    });
    assert_eq!(
        monitor.told(),
        json!({"monitor": "timeline", "photo": null})
    );
    let told = monitor
        .show(Some("p1".into()), Arc::clone(&project))
        .await
        .unwrap();
    assert_eq!(told["photo"], "p1");
    assert_eq!(
        (told["width"].clone(), told["height"].clone()),
        (json!(40), json!(20))
    );
    assert_eq!(told["scale"], 1.0);
    assert!(
        held.load(Ordering::SeqCst),
        "the timeline hands its view nothing"
    );
    assert_eq!(monitor.showing().as_deref(), Some("p1"));
    // The scopes measure the photo whole.
    let Shown::Target { target, frame, .. } = monitor.shown().await.unwrap() else {
        panic!("a frame drawn")
    };
    assert_eq!((target.size(), frame), ((40, 20), 0));
    // A photo that is not there is refused, and the one shown stays.
    assert!(monitor
        .show(Some("p9".into()), Arc::clone(&project))
        .await
        .is_err());
    // None: the timeline again.
    let told = monitor.show(None, Arc::clone(&project)).await.unwrap();
    assert!(told["photo"].is_null());
    assert!(!held.load(Ordering::SeqCst));
    assert_eq!(released.load(Ordering::SeqCst), 1);
    assert!(monitor.shown().await.is_err());
    // Shown again, then taken away from the project: the timeline again.
    monitor
        .show(Some("p1".into()), Arc::clone(&project))
        .await
        .unwrap();
    let mut without = (*project).clone();
    without.photos.clear();
    monitor.project_changed(Arc::new(without), 1);
    let until = Instant::now() + Duration::from_secs(10);
    while monitor.showing().is_some() {
        assert!(
            Instant::now() < until,
            "the photo taken away is still shown"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!held.load(Ordering::SeqCst));
    assert_eq!(released.load(Ordering::SeqCst), 2);
    monitor.stop();
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
async fn the_monitor_shows_a_photo_uncropped_and_compared_with_a_look_before_it() {
    use super::compare::{Before, Compare, Layout, Shows};
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    png(&path, 40, 20, |x, _| [u8::try_from(x * 6).unwrap(), 64, 64]);
    // A quarter turn makes a canvas of 20 by 40, of which 10 by 20 is kept.
    let frame = Frame {
        crop: Some(Rect {
            x: 2.0,
            y: 5.0,
            width: 10.0,
            height: 20.0,
        }),
        turns: 1,
        ..Frame::default()
    };
    let mut cropped = framed(&project(&path, (40, 20), 0, false), frame.clone());
    let mut second = cropped.photos[0].versions[0].clone();
    second.name = "Second".into();
    cropped.photos[0].versions.push(second);
    let project = Arc::new(cropped);
    let graphics = Graphics::new();
    let monitor = super::Monitor::new(super::monitor::Parts {
        graphics: Arc::clone(&graphics),
        library: Library::default(),
        places: LutPlaces::with_library(dir.path(), vec![]),
        view: Arc::default(),
        held: Arc::new(AtomicBool::new(false)),
        scopes: Scopes::new(false, graphics),
        release: Arc::new(|| {}),
        page_marks: Arc::new(|| None::<Arc<columbina_view::marks::Marks>>),
    });
    let size = |told: &serde_json::Value| (told["width"].clone(), told["height"].clone());
    let told = monitor
        .show(Some("p1".into()), Arc::clone(&project))
        .await
        .unwrap();
    assert_eq!(size(&told), (json!(10), json!(20)));
    assert!(told.get("uncropped").is_none() && told.get("compare").is_none());
    let Shown::Target { target, .. } = monitor.shown().await.unwrap() else {
        panic!("a frame drawn")
    };
    let alone = target.size();
    // Uncropped: the canvas that the crop is a rectangle of, the project as it was.
    let uncropped = Shows {
        uncropped: true,
        ..Shows::default()
    };
    let told = monitor
        .show_as(Some("p1".into()), Arc::clone(&project), uncropped)
        .await
        .unwrap();
    assert_eq!(size(&told), (json!(20), json!(40)));
    assert_eq!(told["uncropped"], true);
    assert_eq!(project.photos[0].versions[0].frame.crop, frame.crop);
    // Compared with the file and with the other version, as both layouts lay them: the photo's
    // own size told, and the scopes measure the photo alone, as without a comparison.
    for before in [Before::Original, Before::Version(1), Before::Version(0)] {
        for layout in [Layout::Split, Layout::SideBySide] {
            let compared = Compare { before, layout };
            let told = monitor
                .show_as(
                    Some("p1".into()),
                    Arc::clone(&project),
                    Shows {
                        compare: Some(compared),
                        ..Shows::default()
                    },
                )
                .await
                .unwrap();
            assert_eq!(told["compare"], serde_json::to_value(compared).unwrap());
            assert_eq!(size(&told), (json!(10), json!(20)));
            assert!(told.get("uncropped").is_none());
            let Shown::Target { target, .. } = monitor.shown().await.unwrap() else {
                panic!("a frame drawn")
            };
            assert_eq!(target.size(), alone, "{compared:?}");
        }
    }
    // A version that is not there is refused, and what is shown stays.
    let refused = monitor
        .show_as(
            Some("p1".into()),
            Arc::clone(&project),
            Shows {
                compare: Some(Compare {
                    before: Before::Version(2),
                    layout: Layout::Split,
                }),
                ..Shows::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, crate::rpc::INVALID_PARAMS);
    assert_eq!(refused.data.unwrap()["reason"], "version");
    assert_eq!(monitor.told()["compare"]["before"], json!({"version": 0}));
    // The version compared with taken away: the photo as it is.
    let mut fewer = (*project).clone();
    fewer.photos[0].versions.truncate(1);
    monitor
        .show_as(
            Some("p1".into()),
            Arc::new(fewer.clone()),
            Shows {
                compare: Some(Compare {
                    before: Before::Version(0),
                    layout: Layout::Split,
                }),
                ..Shows::default()
            },
        )
        .await
        .unwrap();
    let mut other = fewer;
    let first = other.photos[0].versions[0].clone();
    other.photos[0].versions.push(first);
    monitor
        .show_as(
            Some("p1".into()),
            Arc::new(other.clone()),
            Shows {
                compare: Some(Compare {
                    before: Before::Version(1),
                    layout: Layout::Split,
                }),
                ..Shows::default()
            },
        )
        .await
        .unwrap();
    other.photos[0].versions.truncate(1);
    monitor.project_changed(Arc::new(other), 1);
    let until = Instant::now() + Duration::from_secs(10);
    while monitor.told().get("compare").is_some() {
        assert!(Instant::now() < until, "the comparison is still shown");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(monitor.showing().as_deref(), Some("p1"));
    monitor.stop();
}

/// A picture that a look shows on: a sky that pales towards the horizon, skin in light and in
/// shade, foliage, a ramp of grey and a sweep of hues.
fn chart(width: u32, height: u32) -> impl Fn(u32, u32) -> [u8; 3] {
    move |x, y| {
        let (u, v) = (
            f64::from(x) / f64::from(width),
            f64::from(y) / f64::from(height),
        );
        let mix = |a: [f64; 3], b: [f64; 3], t: f64| -> [u8; 3] {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "values of 0 to 255"
            )]
            let byte = |k: usize| (a[k] + (b[k] - a[k]) * t).round().clamp(0.0, 255.0) as u8;
            [byte(0), byte(1), byte(2)]
        };
        if v < 0.4 {
            mix([62.0, 112.0, 186.0], [196.0, 214.0, 232.0], v / 0.4)
        } else if v < 0.75 && u < 0.5 {
            mix([226.0, 178.0, 150.0], [128.0, 84.0, 66.0], u / 0.5)
        } else if v < 0.75 {
            let leaf = if (x / 4 + y / 3) % 3 == 0 { 30.0 } else { 0.0 };
            mix(
                [48.0 + leaf, 96.0 + leaf, 40.0],
                [120.0, 150.0, 70.0],
                (u - 0.5) / 0.5,
            )
        } else if v < 0.875 {
            mix([0.0; 3], [255.0; 3], u)
        } else {
            let hue = u * 6.0;
            let part = hue.fract();
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a sixth of the hues, 0 to 5"
            )]
            let sixth = hue as u32;
            let [red, green, blue] = match sixth {
                0 => [1.0, part, 0.0],
                1 => [1.0 - part, 1.0, 0.0],
                2 => [0.0, 1.0, part],
                3 => [0.0, 1.0 - part, 1.0],
                4 => [part, 0.0, 1.0],
                _ => [1.0, 0.0, 1.0 - part],
            };
            mix([0.0; 3], [255.0 * red, 255.0 * green, 255.0 * blue], 1.0)
        }
    }
}

/// The project as the edit `apply_photo_preset` of the preset of the studio `id` at `amount`
/// leaves it.
fn with_preset(project: &Project, id: &str, amount: f64) -> Project {
    let found = columbina_model::photo_preset::builtin::find(id).unwrap();
    let mut applied = project.clone();
    columbina_model::expand(
        &mut applied,
        columbina_model::Edit::ApplyPhotoPreset {
            photos: vec!["p1".into()],
            preset: columbina_model::photo_preset::Preset {
                id: found.id(),
                name: found.name.into(),
                look: found.look,
            },
            amount,
        },
    )
    .unwrap();
    applied
}

/// Whether two pictures of floats are the same, to the bit.
fn same_bits(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits())
}

#[test]
fn a_preset_draws_the_photo_as_it_was_at_0_and_its_preview_as_applying_it_draws_it() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    png(&path, 240, 160, chart(240, 160));
    let mut plain = project(&path, (240, 160), 0, false);
    plain.next_id = 100;
    // A photo adjusted already: sliders of the Photo tab and a corrector of its own.
    let adjusted = graded(&plain, sliders_of_the_photo_tab());
    let mut drawer = drawer(gpu, dir.path());
    let whole = Request::whole("p1", 1.0);
    for base in [plain, adjusted] {
        let (before, _) = floats(&mut drawer, &base, &whole);
        for id in [
            "builtin:film_cinema",
            "builtin:landscape_sky",
            "builtin:bw_selenium",
            "builtin:portrait_soft",
        ] {
            // At 0 the photo is drawn as it was, to the bit.
            let (at_zero, _) = floats(&mut drawer, &with_preset(&base, id, 0.0), &whole);
            assert!(same_bits(&before, &at_zero), "{id} at 0");
            // The preview of a card is the photo as applying the preset draws it, to the bit.
            let found = columbina_model::photo_preset::builtin::find(id).unwrap();
            let preset = crate::photo_presets::Saved {
                id: found.id(),
                name: found.name.into(),
                look: found.look,
            };
            for amount in [35.0, 100.0] {
                let (applied, _) = floats(&mut drawer, &with_preset(&base, id, amount), &whole);
                let tried = super::calls::previewed(&base, "p1", &preset, amount).unwrap();
                let (previewed, _) = floats(&mut drawer, &tried, &whole);
                assert!(same_bits(&applied, &previewed), "{id} at {amount}");
                assert!(
                    applied
                        .iter()
                        .zip(&before)
                        .any(|(a, b)| (a - b).abs() > 0.01),
                    "{id} at {amount} changes the photo"
                );
            }
        }
    }
    assert_eq!(gpu_errors(&drawer), 0);
}

/// Each preset of the studio drawn on the chart, a PNG of each in the folder that
/// `COLUMBINA_PRESET_SHEET` names, to be looked at by eye; nothing without it.
#[test]
fn the_presets_of_the_studio_are_drawn_on_a_chart_where_they_are_asked_for() {
    let Some(folder) = std::env::var_os("COLUMBINA_PRESET_SHEET") else {
        return;
    };
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let folder = std::path::PathBuf::from(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    let (width, height) = (360, 240);
    png(&path, width, height, chart(width, height));
    let plain = project(&path, (width, height), 0, false);
    let mut drawer = drawer(gpu, dir.path());
    let whole = Request::whole("p1", 1.0);
    let mut write = |name: &str, project: &Project| {
        let (all, (across, down)) = floats(&mut drawer, project, &whole);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "values of 0 to 255"
        )]
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let picture = image::RgbImage::from_fn(across, down, |x, y| {
            let [red, green, blue] = pixel(&all, across, (x, y));
            image::Rgb([byte(red), byte(green), byte(blue)])
        });
        picture.save(folder.join(format!("{name}.png"))).unwrap();
    };
    write("original", &plain);
    for preset in columbina_model::photo_preset::builtin::all() {
        write(preset.key, &with_preset(&plain, &preset.id(), 100.0));
    }
}
