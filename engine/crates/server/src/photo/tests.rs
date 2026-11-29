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

mod detail {
    use columbina_compose::photo_effects::{self, Detail};
    use columbina_compose::{ColorOp, Gpu};
    use columbina_model::color_management::{ColorSettings, Preset, Science};
    use columbina_model::photo_effects::{Effects, Noise, Sharpen};

    use super::*;

    fn rec2020(detail: &Detail) -> Vec<ColorOp> {
        photo_effects::detail_ops_with_luma(detail, columbina_compose::scopes::REC2020_LUMA)
    }

    fn project_with_detail(path: &Path, space: &str, noise: bool) -> Project {
        let mut project = project(path, (96, 64), 0, false);
        project.color = ColorSettings {
            science: if space == "Rec.709 Gamma 2.4" {
                Science::Yrgb
            } else {
                Science::YrgbManaged
            },
            preset: Preset::Custom,
            automatic: false,
            timeline: space.into(),
            ..ColorSettings::default()
        };
        project.photos[0].current_mut().unwrap().effects = Some(Effects {
            sharpen: (!noise).then_some(Sharpen {
                amount: 1.5,
                radius: 2.0,
                detail: 0.7,
                masking: 0.3,
            }),
            noise: noise.then_some(Noise {
                luminance: 0.8,
                luminance_detail: 0.3,
                luminance_contrast: 0.2,
                color: 0.9,
                color_detail: 0.2,
                color_smoothness: 0.8,
            }),
            ..Effects::default()
        });
        project
    }

    fn drawn_bits(drawer: &mut Drawer, project: &Project, output: Output) -> Vec<u32> {
        let request = Request {
            output,
            ..Request::whole("p1", 1.0)
        };
        floats(drawer, project, &request)
            .0
            .into_iter()
            .map(f32::to_bits)
            .collect()
    }

    fn compare(gpu: &Arc<Gpu>, dir: &Path, project: &Project, is_709: bool) {
        let mut actual = drawer(Arc::clone(gpu), dir);
        let mut legacy = drawer(Arc::clone(gpu), dir);
        legacy.detail_reference = Some(photo_effects::detail_ops);
        let mut expected = drawer(Arc::clone(gpu), dir);
        expected.detail_reference = Some(if is_709 {
            photo_effects::detail_ops
        } else {
            rec2020
        });
        for output in [Output::Shown, Output::Graded, Output::Working] {
            let result = drawn_bits(&mut actual, project, output);
            let wanted = drawn_bits(&mut expected, project, output);
            assert_eq!(result.len(), wanted.len());
            for (at, (actual, expected)) in result.iter().zip(&wanted).enumerate() {
                assert_eq!(actual, expected, "sample {at}, Rec.709: {is_709}");
            }
            let before = drawn_bits(&mut legacy, project, output);
            if is_709 {
                assert_eq!(result, before);
            } else {
                assert_ne!(result, before);
            }
        }
    }

    #[test]
    fn the_drawer_keeps_rec709_detail_bits_and_uses_rec2020_weights_in_other_working_spaces() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        eprintln!("photo detail adapter: {} ({})", gpu.name(), gpu.backend());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("detail.png");
        png(&path, 96, 64, |x, y| {
            [
                u8::try_from((x * 37 + y * 11) % 256).unwrap(),
                u8::try_from((x * 7 + y * 53) % 256).unwrap(),
                u8::try_from((x * 19 + y * 3) % 256).unwrap(),
            ]
        });
        for noise in [false, true] {
            let before = project_with_detail(&path, "Rec.709 Gamma 2.4", noise);
            let after = project_with_detail(&path, "Rec.2020 Gamma 2.4", noise);
            compare(&gpu, dir.path(), &before, true);
            compare(&gpu, dir.path(), &after, false);
            // Changing the colour program invalidates the existing thumbnail cache too.
            let mut cached = drawer(Arc::clone(&gpu), dir.path());
            cached.thumbnail(&before, "p1", None, 64).unwrap();
            let count = cached.drawn;
            let next = cached.thumbnail(&after, "p1", None, 64).unwrap();
            assert_eq!(cached.drawn, count + 1);
            let mut reference = drawer(Arc::clone(&gpu), dir.path());
            reference.detail_reference = Some(rec2020);
            assert_eq!(next, reference.thumbnail(&after, "p1", None, 64).unwrap());
        }
    }
}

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
        frames: crate::presentation::Registry::default(),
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
        frames: crate::presentation::Registry::default(),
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

/// Photos with layers drawn (spec §6): a version of no layers or of its grade layer alone is
/// drawn as before to the bit, as is one whose layers change nothing; a stack drawn in tiles is
/// the stack drawn whole; the layers above the grade layer are not graded, nor corrected by the
/// matrix of a draft of camera raw; a photo with a stack and its thumbnail agree; a pending look
/// is drawn and never kept as a thumbnail; the legs grow the picture; the zone-L composite stops
/// below the layer given; a picture for a model is upright, its affine taking it back to the
/// picture; an adjustment layer grades as the grade of its version would, its media turned or
/// not; and the effects of a version change it alike in tiles.
///
/// The bounds that are guesses until the tests are run: `4e-3` between a tile and the whole (the
/// tolerance of the tiles of photos), but `8e-3` for a stack with an adjustment layer (measured at
/// the first run: 4.9e-3, see `a_stack_drawn_in_tiles_is_the_stack_drawn_whole`), `0.9` and
/// `0.1` for a colour seen as red or blue and `0.02`
/// for a grey, `0.05` for what a vignette darkens, `1e-2` between an adjustment layer and the
/// grade of its version (half floats through the working space and back), `1e-3` between a layer
/// above the grade layer of a draft and of the sharp picture, `0.02` between a draft of camera raw
/// and the picture developed, `0.05` for how much brighter a stop makes it, and `200`, `60` and
/// `8` for the bytes of a thumbnail seen as red or as a grey.
mod layers {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use columbina_media::columbina_libraw::synthetic::Dng;
    use columbina_model::beauty::{Reshape, Style};
    use columbina_model::grade::{Composite, Grade, Kind, Link, Node, NodeKind, Param};
    use columbina_model::layers::{Affine, Hash, Layer, LayerContent, Mask, Smooth, GRADE_LAYER};
    use columbina_model::photo::{Frame, Rect as Crop};
    use columbina_model::photo_effects::{Effects, Sharpen, Vignette, VignetteStyle};
    use columbina_model::raw::{CameraRaw, RawValue};
    use columbina_model::Project;
    use columbina_pixels::{
        write_field, write_r8, write_rgba, Format, Plane, Rect, Store, TileSet,
    };

    use super::{
        drawer, floats, framed, graded, grey_window_blurred, pixel, png, project, same_bits,
        sliders_of_the_photo_tab,
    };
    use crate::photo::draw::{Output, Quality, Request};
    use crate::photo::pending::{Pending, Tint};
    use crate::photo::stack::{self, StackParts};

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

    /// The grade layer, shown.
    fn grade_layer() -> Layer {
        layer(GRADE_LAYER, LayerContent::Grade)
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

    /// The set of `plane` (cell 1) put in `store`.
    fn pixels_of(store: &Store, plane: &Plane<[f32; 4]>) -> Hash {
        let base = TileSet::new(Format::Rgba16f, plane.width, plane.height, 1);
        let set = write_rgba(store, &base, (0, 0), plane, true).unwrap();
        Hash(store.put_set(&set).unwrap().hex())
    }

    /// The mask of `plane` (cell 1) put in `store`.
    fn mask_of(store: &Store, plane: &Plane<u8>) -> Hash {
        let base = TileSet::new(Format::R8, plane.width, plane.height, 1);
        let set = write_r8(store, &base, (0, 0), plane, true).unwrap();
        Hash(store.put_set(&set).unwrap().hex())
    }

    /// A field over a picture of `picture` pixels that shows at each point what is `by` from it.
    fn field_of(store: &Store, picture: (u32, u32), by: [f32; 2]) -> Hash {
        let corners = (picture.0.div_ceil(4) + 1, picture.1.div_ceil(4) + 1);
        let base = TileSet::new(Format::Rg16f, corners.0, corners.1, 4);
        let plane = Plane::new(corners.0, corners.1, by);
        let set = write_field(store, &base, (0, 0), &plane, true).unwrap();
        Hash(store.put_set(&set).unwrap().hex())
    }

    /// `project` with the layers of the current version of photo `p1` set to `layers`.
    fn layered(project: &Project, layers: Vec<Layer>) -> Project {
        let mut project = project.clone();
        project.photos[0].current_mut().unwrap().layers = layers;
        project
    }

    /// A grade of one corrector that takes every colour out.
    fn greyed() -> Grade {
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

    /// Whether `rgb` is seen as red.
    fn red(rgb: [f32; 3]) -> bool {
        rgb[0] > 0.9 && rgb[1] < 0.1 && rgb[2] < 0.1
    }

    /// Whether `rgb` is seen as a grey.
    fn grey(rgb: [f32; 3]) -> bool {
        (rgb[0] - rgb[1]).abs() < 0.02 && (rgb[1] - rgb[2]).abs() < 0.02
    }

    /// The largest difference between what `project` draws of `p1` at `scale` whole and in tiles
    /// of 64.
    fn tiled_against_whole(
        drawer: &mut crate::photo::Drawer,
        project: &Project,
        scale: f64,
    ) -> f32 {
        let (all, (width, height)) = floats(drawer, project, &Request::whole("p1", scale));
        let mut tiled = vec![f32::NAN; all.len()];
        let size = drawer
            .draw_tiled(project, "p1", scale, Output::Shown, 64, |tile| {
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
        all.iter()
            .zip(&tiled)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max)
    }

    /// A still of 60 × 40 of a ramp, graded with a window and a blur.
    fn graded_ramp(path: &std::path::Path) -> Project {
        png(path, 60, 40, |x, y| {
            [
                u8::try_from(x * 4).unwrap(),
                u8::try_from(y * 6).unwrap(),
                90,
            ]
        });
        graded(&project(path, (60, 40), 0, false), grey_window_blurred())
    }

    #[test]
    fn a_version_of_no_layers_or_of_its_grade_layer_alone_and_no_effects_is_drawn_as_before() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let plain = graded_ramp(&dir.path().join("still.png"));
        let mut drawer = drawer(gpu, dir.path());
        let whole = Request::whole("p1", 1.0);
        let (before, _) = floats(&mut drawer, &plain, &whole);
        // The grade layer alone, shown, and effects of no group.
        let mut alone = layered(&plain, vec![grade_layer()]);
        alone.photos[0].current_mut().unwrap().effects = Some(Effects {
            sharpen: None,
            noise: None,
            vignette: None,
            grain: None,
        });
        let (after, _) = floats(&mut drawer, &alone, &whole);
        assert!(same_bits(&before, &after));
        // The grade layer alone, hidden: the photo without its grade.
        let hidden = layered(
            &plain,
            vec![Layer {
                visible: false,
                ..grade_layer()
            }],
        );
        let (ungraded, _) = floats(&mut drawer, &hidden, &whole);
        let (no_grade, _) = floats(&mut drawer, &graded(&plain, Grade::default()), &whole);
        assert!(same_bits(&ungraded, &no_grade));
        assert!(
            !same_bits(&ungraded, &before),
            "the grade changes the photo"
        );
    }

    #[test]
    fn layers_that_change_nothing_draw_the_photo_as_it_was_and_tiles_not_there_are_told() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let plain = graded_ramp(&dir.path().join("still.png"));
        let mut drawer = drawer(gpu, dir.path());
        drawer.set_pixels(Arc::new(Store::in_memory()));
        let whole = Request::whole("p1", 1.0);
        let (before, _) = floats(&mut drawer, &plain, &whole);
        // An adjustment layer of no node.
        let empty = layered(
            &plain,
            vec![
                layer(
                    "y1",
                    LayerContent::Adjust {
                        grade: Grade::default(),
                    },
                ),
                grade_layer(),
            ],
        );
        let drawn = drawer.draw(&empty, &whole).unwrap();
        assert!(!drawn.missing_pixels);
        assert!(same_bits(&before, &drawn.target.read_floats().unwrap()));
        // A pixel layer whose tiles the store does not have: drawn as nothing, and told.
        let gone = layered(
            &plain,
            vec![
                pixel_layer("y1", Hash("cd".repeat(32)), Affine::IDENTITY),
                grade_layer(),
            ],
        );
        let drawn = drawer.draw(&gone, &whole).unwrap();
        assert!(drawn.missing_pixels);
        assert!(same_bits(&before, &drawn.target.read_floats().unwrap()));
    }

    #[test]
    fn a_stack_drawn_in_tiles_is_the_stack_drawn_whole() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        png(&path, 300, 200, |x, y| {
            let stripes = if (x / 3 + y / 5) % 2 == 0 { 20 } else { 0 };
            [
                u8::try_from(40 + x * 120 / 299).unwrap() + stripes,
                u8::try_from(30 + y).unwrap(),
                60,
            ]
        });
        let store = Arc::new(Store::in_memory());
        // A small translucent layer turned and made larger, under a soft mask; the sliders of the
        // Photo tab as an adjustment; smoothing; and a warp.
        let mut soft = Plane::new(300, 200, 0_u8);
        for y in 0..200 {
            for x in 0..300 {
                *soft.at_mut(x, y) = u8::try_from(x * 255 / 299).unwrap();
            }
        }
        let mut turned = pixel_layer(
            "y1",
            pixels_of(&store, &Plane::new(60, 40, [0.4, 0.2, 0.05, 0.8])),
            Affine([1.4, 0.6, -0.6, 1.4, 90.0, 20.0]),
        );
        turned.mask = Some(Mask {
            pixels: mask_of(&store, &soft),
            enabled: true,
        });
        let adjust = layer(
            "y2",
            LayerContent::Adjust {
                grade: sliders_of_the_photo_tab(),
            },
        );
        let smooth = layer(
            "y3",
            LayerContent::Smooth(Smooth {
                strength: 0.5,
                texture: 0.9,
                radius: 4.0,
            }),
        );
        let warp = layer(
            "y4",
            LayerContent::Liquify {
                field: field_of(&store, (300, 200), [5.0, -3.0]),
                freeze: None,
            },
        );
        let stacked = layered(
            &graded(&project(&path, (300, 200), 0, false), grey_window_blurred()),
            vec![turned, adjust, smooth, warp, grade_layer()],
        );
        let mut drawer = drawer(gpu, dir.path());
        drawer.set_pixels(Arc::clone(&store));
        // Measured at the first run: 4.9e-3 at 1 and 9.8e-4 at 0.5, in the red of the stripes
        // near the bottom left, where it is near black. The adjustment layer is drawn on the card
        // and read back in half floats, where a tile and the whole may differ by a step (some
        // 5e-4 of a green of 0.66); the input transform takes some 0.59 of green from red into
        // sRGB, whose curve is 12.92 times as steep near black, and so a step there comes out
        // as some 4e-3 of that red.
        for scale in [1.0, 0.5] {
            let worst = tiled_against_whole(&mut drawer, &stacked, scale);
            assert!(worst < 8e-3, "at {scale}, a tile differs by {worst}");
        }
        let drawn = drawer.draw(&stacked, &Request::whole("p1", 1.0)).unwrap();
        assert!(!drawn.missing_pixels);
    }

    #[test]
    fn an_adjustment_layer_grades_what_is_below_it_as_the_grade_of_its_version_would() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        png(&path, 60, 40, |x, y| {
            [
                u8::try_from(x * 4).unwrap(),
                u8::try_from(y * 6).unwrap(),
                90,
            ]
        });
        let mut drawer = drawer(gpu, dir.path());
        let whole = Request::whole("p1", 1.0);
        // Its media turned a quarter or not: the window of the grade on the upright picture.
        for rotation in [0, 90] {
            let plain = project(&path, (60, 40), rotation, false);
            let (version, size) =
                floats(&mut drawer, &graded(&plain, grey_window_blurred()), &whole);
            let adjusted = layered(
                &plain,
                vec![
                    layer(
                        "y1",
                        LayerContent::Adjust {
                            grade: grey_window_blurred(),
                        },
                    ),
                    grade_layer(),
                ],
            );
            let (layer_drawn, layer_size) = floats(&mut drawer, &adjusted, &whole);
            assert_eq!(layer_size, size);
            let worst = version
                .iter()
                .zip(&layer_drawn)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f32, f32::max);
            assert!(worst < 1e-2, "turned {rotation}: {worst}");
        }
    }

    #[test]
    fn the_layers_above_the_grade_layer_are_not_graded() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        png(&path, 40, 30, |_, _| [40, 80, 200]);
        let store = Arc::new(Store::in_memory());
        let left = pixels_of(&store, &Plane::new(20, 30, [1.0, 0.0, 0.0, 1.0]));
        let project = layered(
            &graded(&project(&path, (40, 30), 0, false), greyed()),
            vec![grade_layer(), pixel_layer("y1", left, Affine::IDENTITY)],
        );
        let mut drawer = drawer(gpu, dir.path());
        drawer.set_pixels(Arc::clone(&store));
        let (drawn, (width, _)) = floats(&mut drawer, &project, &Request::whole("p1", 1.0));
        let (over, under) = (
            pixel(&drawn, width, (5, 10)),
            pixel(&drawn, width, (30, 10)),
        );
        assert!(red(over), "{over:?}");
        assert!(grey(under), "{under:?}");
    }

    #[test]
    fn a_layer_above_the_grade_layer_of_a_draft_of_camera_raw_is_not_corrected_by_its_matrix() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.dng");
        let mut dng = Dng::plain(64, 48);
        dng.samples = vec![1024; 64 * 48];
        std::fs::write(&path, dng.bytes()).unwrap();
        let store = Arc::new(Store::in_memory());
        let left = pixels_of(&store, &Plane::new(32, 48, [0.25, 0.25, 0.25, 1.0]));
        let plain = project(&path, (64, 48), 0, false);
        // A stop brighter, with a grey layer over its left half above the grade layer.
        let mut brighter = layered(
            &plain,
            vec![grade_layer(), pixel_layer("y1", left, Affine::IDENTITY)],
        );
        brighter.photos[0].current_mut().unwrap().raw = Some(CameraRaw(BTreeMap::from([(
            "exposure".to_owned(),
            RawValue::Number(1.0),
        )])));
        let mut drawer = drawer(gpu, dir.path());
        drawer.set_pixels(Arc::clone(&store));
        let sharp = Request::whole("p1", 0.5);
        // The picture as shot is kept, so that the draft of a stop brighter is drawn from it and
        // the matrix that corrects it; then the picture developed a stop brighter.
        let (as_shot, (width, _)) = floats(&mut drawer, &plain, &sharp);
        let (draft, _) = floats(
            &mut drawer,
            &brighter,
            &Request {
                quality: Quality::Draft,
                ..sharp.clone()
            },
        );
        let (developed, _) = floats(&mut drawer, &brighter, &sharp);
        let luma = |rgb: [f32; 3]| rgb[0] + rgb[1] + rgb[2];
        // The photo's own pixels: the draft corrected by the matrix, as bright as developed.
        let (shot, drafted, made) = (
            pixel(&as_shot, width, (24, 12)),
            pixel(&draft, width, (24, 12)),
            pixel(&developed, width, (24, 12)),
        );
        assert!(
            luma(drafted) > luma(shot) + 0.05,
            "{shot:?} then {drafted:?}"
        );
        for (drafted, made) in drafted.iter().zip(made) {
            assert!((drafted - made).abs() < 0.02, "{drafted} against {made}");
        }
        // The layer's: the same in the draft as in the picture developed, the matrix not done to
        // them.
        let (drafted, made) = (
            pixel(&draft, width, (4, 12)),
            pixel(&developed, width, (4, 12)),
        );
        for (drafted, made) in drafted.iter().zip(made) {
            assert!((drafted - made).abs() < 1e-3, "{drafted} against {made}");
        }
    }

    #[test]
    fn a_photo_with_a_stack_and_its_thumbnail_agree() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        png(&path, 40, 20, |_, _| [128, 128, 128]);
        let store = Arc::new(Store::in_memory());
        let left = pixels_of(&store, &Plane::new(20, 20, [1.0, 0.0, 0.0, 1.0]));
        let plain = project(&path, (40, 20), 0, false);
        let stacked = layered(
            &plain,
            vec![pixel_layer("y1", left, Affine::IDENTITY), grade_layer()],
        );
        let mut drawer = drawer(gpu, dir.path());
        drawer.set_pixels(Arc::clone(&store));
        let (drawn, (width, _)) = floats(&mut drawer, &stacked, &Request::whole("p1", 1.0));
        assert!(red(pixel(&drawn, width, (5, 10))));
        assert!(grey(pixel(&drawn, width, (30, 10))));
        // Its thumbnail shows the layer where the photo drawn shows it.
        let thumbnail = drawer.thumbnail(&stacked, "p1", None, 10).unwrap();
        let bytes = STANDARD.decode(thumbnail["png"].as_str().unwrap()).unwrap();
        let small = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert_eq!((small.width(), small.height()), (20, 10));
        let [r, g, b] = small.get_pixel(2, 5).0;
        assert!(r > 200 && g < 60 && b < 60, "{:?}", [r, g, b]);
        let [r, g, b] = small.get_pixel(17, 5).0;
        assert!(r.abs_diff(g) < 8 && g.abs_diff(b) < 8, "{:?}", [r, g, b]);
        // The version without its layer has a thumbnail of its own.
        let unlayered = drawer.thumbnail(&plain, "p1", None, 10).unwrap();
        assert_ne!(unlayered["png"], thumbnail["png"]);
    }

    #[test]
    fn a_pending_look_is_drawn_and_never_kept_as_a_thumbnail() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        png(&path, 40, 20, |_, _| [128, 128, 128]);
        let plain = project(&path, (40, 20), 0, false);
        let store = Arc::new(Store::in_memory());
        let red_layer = pixel_layer(
            "y1",
            pixels_of(&store, &Plane::new(40, 20, [1.0, 0.0, 0.0, 1.0])),
            Affine::IDENTITY,
        );
        let mut drawer = drawer(gpu, dir.path());
        drawer.set_pixels(Arc::clone(&store));
        let first = drawer.thumbnail(&plain, "p1", None, 10).unwrap();
        let mut look = plain.photos[0].current().unwrap().clone();
        look.layers = vec![red_layer, grade_layer()];
        let pending = Arc::new(Pending {
            photo: "p1".into(),
            version: 0,
            look,
            serial: 1,
            dirty: None,
            tint: None,
        });
        let drawn_before = drawer.drawn;
        let (shown, (width, _)) = floats(
            &mut drawer,
            &plain,
            &Request {
                pending: Some(Arc::clone(&pending)),
                ..Request::whole("p1", 1.0)
            },
        );
        assert!(red(pixel(&shown, width, (5, 5))));
        // The thumbnail is the version's, kept as it was: nothing more is drawn for it.
        assert_eq!(drawer.thumbnail(&plain, "p1", None, 10).unwrap(), first);
        assert_eq!(drawer.drawn, drawn_before + 1);
        // A pending look of another version is not drawn.
        let (other, _) = floats(
            &mut drawer,
            &plain,
            &Request {
                pending: Some(Arc::new(Pending {
                    version: 1,
                    ..(*pending).clone()
                })),
                ..Request::whole("p1", 1.0)
            },
        );
        assert!(grey(pixel(&other, width, (5, 5))));
        // A tint over the left half, blue and whole: drawn over the photo as it is shown.
        let mut left = Plane::new(40, 20, 0_u8);
        for y in 0..20 {
            for x in 0..20 {
                *left.at_mut(x, y) = 255;
            }
        }
        let tinted = Pending {
            tint: Some(Tint {
                mask: mask_of(&store, &left),
                colour: [0.0, 0.0, 1.0],
                alpha: 1.0,
            }),
            ..(*pending).clone()
        };
        let (tinted, _) = floats(
            &mut drawer,
            &plain,
            &Request {
                pending: Some(Arc::new(tinted)),
                ..Request::whole("p1", 1.0)
            },
        );
        let blue = pixel(&tinted, width, (3, 10));
        assert!(blue[2] > 0.9 && blue[0] < 0.1, "{blue:?}");
        assert!(red(pixel(&tinted, width, (35, 10))));
    }

    #[test]
    fn the_legs_grow_the_photo_and_not_where_the_reshape_layer_is_hidden() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        png(&path, 40, 200, |_, y| [u8::try_from(y).unwrap(), 60, 60]);
        let reshape = Reshape {
            band: Some([60.0, 180.0]),
            legs: 1.0,
            ..Reshape::styled(Style::Natural, 1.0)
        };
        let grown = layered(
            &project(&path, (40, 200), 0, false),
            vec![
                layer("y1", LayerContent::Reshape(Box::new(reshape))),
                grade_layer(),
            ],
        );
        let mut drawer = drawer(gpu, dir.path());
        // round(0.12 × 120) = 14 rows more.
        assert_eq!(drawer.output_size(&grown, "p1").unwrap(), (40, 214));
        let drawn = drawer.draw(&grown, &Request::whole("p1", 1.0)).unwrap();
        assert_eq!(drawn.target.size(), (40, 214));
        let mut hidden = grown.clone();
        hidden.photos[0].current_mut().unwrap().layers[0].visible = false;
        assert_eq!(drawer.output_size(&hidden, "p1").unwrap(), (40, 200));
    }

    #[test]
    fn the_composite_below_a_layer_stops_below_it_and_layers_done_over_a_base_are_laid_on_it() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        png(&path, 40, 30, |_, _| [128, 128, 128]);
        let store = Store::in_memory();
        let left = pixel_layer(
            "y1",
            pixels_of(&store, &Plane::new(20, 30, [1.0, 0.0, 0.0, 1.0])),
            Affine::IDENTITY,
        );
        let right = pixel_layer(
            "y2",
            pixels_of(&store, &Plane::new(20, 30, [0.0, 0.0, 1.0, 1.0])),
            Affine([1.0, 0.0, 0.0, 1.0, 20.0, 0.0]),
        );
        let project = layered(
            &project(&path, (40, 30), 0, false),
            vec![left, right.clone(), grade_layer()],
        );
        let look = project.photos[0].current().unwrap();
        let mut drawer = drawer(gpu, dir.path());
        let mut parts = StackParts {
            store: &store,
            drawer: &mut drawer,
            project: &project,
            photo: "p1",
            look,
        };
        let whole = Rect {
            x0: 0,
            y0: 0,
            x1: 40,
            y1: 30,
        };
        let below_right = stack::composite_until(&mut parts, 1, whole, 0).unwrap();
        assert_eq!(below_right.at(5, 5), [1.0, 0.0, 0.0, 1.0]);
        let ground = below_right.at(30, 5);
        assert!(
            ground[0] < 0.5 && (ground[0] - ground[2]).abs() < 1e-3,
            "{ground:?}"
        );
        let both = stack::composite_until(&mut parts, 3, whole, 0).unwrap();
        assert_eq!(both.at(30, 5), [0.0, 0.0, 1.0, 1.0]);
        // Beyond the picture, its edge.
        let beyond = stack::composite_until(
            &mut parts,
            1,
            Rect {
                x0: -3,
                y0: 0,
                x1: 2,
                y1: 1,
            },
            0,
        )
        .unwrap();
        assert_eq!(beyond.at(0, 0), [1.0, 0.0, 0.0, 1.0]);
        // The right layer done over a base of its place.
        let base = Plane::new(20, 30, [0.2, 0.2, 0.2, 1.0]);
        let on = Rect {
            x0: 20,
            y0: 0,
            x1: 40,
            y1: 30,
        };
        let merged = stack::apply_layers(&mut parts, base, &[&right], on, 0).unwrap();
        assert_eq!(merged.at(3, 3), [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn a_picture_for_a_model_is_upright_and_its_affine_takes_it_back_to_the_picture() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        // Red near the top left as it is stored; its media turns it a quarter clockwise.
        png(&path, 40, 20, |x, y| {
            if (2..4).contains(&x) && (2..4).contains(&y) {
                [255, 0, 0]
            } else {
                [128, 128, 128]
            }
        });
        let project = project(&path, (40, 20), 90, false);
        let look = project.photos[0].current().unwrap();
        let store = Store::in_memory();
        let mut drawer = drawer(gpu, dir.path());
        let mut parts = StackParts {
            store: &store,
            drawer: &mut drawer,
            project: &project,
            photo: "p1",
            look,
        };
        let pictured = crate::photo::pictures::display_plane(&mut parts, None, 64).unwrap();
        assert_eq!((pictured.plane.width, pictured.plane.height), (20, 40));
        let mut found = 0;
        for y in 0..pictured.plane.height {
            for x in 0..pictured.plane.width {
                let rgb = pictured.plane.at(x, y);
                if rgb[0] > 0.9 && rgb[1] < 0.2 {
                    found += 1;
                    let at = pictured
                        .to_picture
                        .apply((f64::from(x) + 0.5, f64::from(y) + 0.5));
                    assert!(
                        (2.0..4.0).contains(&at.0) && (2.0..4.0).contains(&at.1),
                        "{x}, {y} of the plane is {at:?} of the picture"
                    );
                }
            }
        }
        assert_eq!(found, 4);
        // At the level whose longer side is no more than 16: 40, 20, then 10.
        let small = crate::photo::pictures::display_plane(&mut parts, None, 16).unwrap();
        assert_eq!((small.plane.width, small.plane.height), (5, 10));
        // The top right corner of the upright plane is the top left of the picture as stored.
        let corner = small.to_picture.apply((5.0, 0.0));
        assert!(corner.0.abs() < 1e-9 && corner.1.abs() < 1e-9, "{corner:?}");
    }

    #[test]
    fn the_effects_of_a_version_darken_its_corners_alike_in_tiles() {
        let Some(gpu) = columbina_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        png(&path, 300, 200, |x, y| {
            [
                u8::try_from(100 + x / 4).unwrap(),
                u8::try_from(100 + y / 4).unwrap(),
                150,
            ]
        });
        let plain = framed(
            &project(&path, (300, 200), 0, false),
            Frame {
                crop: Some(Crop {
                    x: 10.0,
                    y: 20.0,
                    width: 170.0,
                    height: 260.0,
                }),
                turns: 1,
                ..Frame::default()
            },
        );
        let mut effected = plain.clone();
        effected.photos[0].current_mut().unwrap().effects = Some(Effects {
            sharpen: Some(Sharpen {
                amount: 1.0,
                radius: 1.5,
                detail: 0.5,
                masking: 0.0,
            }),
            noise: None,
            vignette: Some(Vignette {
                style: VignetteStyle::HighlightPriority,
                amount: -1.0,
                midpoint: 0.3,
                roundness: 0.0,
                feather: 0.6,
                highlights: 0.0,
            }),
            grain: None,
        });
        let mut drawer = drawer(gpu, dir.path());
        let whole = Request::whole("p1", 1.0);
        let (before, (width, height)) = floats(&mut drawer, &plain, &whole);
        let (after, _) = floats(&mut drawer, &effected, &whole);
        assert_eq!((width, height), (170, 260));
        let luma = |rgb: [f32; 3]| rgb[0] + rgb[1] + rgb[2];
        for corner in [
            (1, 1),
            (width - 2, 1),
            (1, height - 2),
            (width - 2, height - 2),
        ] {
            let (was, is) = (pixel(&before, width, corner), pixel(&after, width, corner));
            assert!(
                luma(is) < luma(was) - 0.05,
                "{corner:?}: {was:?} then {is:?}"
            );
        }
        let middle = (width / 2, height / 2);
        let (was, is) = (pixel(&before, width, middle), pixel(&after, width, middle));
        assert!((luma(is) - luma(was)).abs() < 0.05, "{was:?} then {is:?}");
        let worst = tiled_against_whole(&mut drawer, &effected, 1.0);
        assert!(worst < 4e-3, "a tile differs by {worst}");
    }
}
