//! `photo.layer_thumbnails` (photo spec §18, §17.5): small pictures of the layers of the current
//! version of a photo and of their masks, for the Layers panel, as Photoshop's panel shows them.
//!
//! - A pixel layer's thumbnail is its own pixels alone, through its transform, over transparency:
//!   a PNG of R'G'B'A of 8 bits, display sRGB of its linear Rec.2020, its alpha straight; read
//!   from a coarse level of the pyramids of its tiles, the mean of four points of each pixel.
//! - A mask's thumbnail is its values as a PNG of grey, alike.
//! - Both are framed as the photo is: its media's orientation, its frame's turns, flips,
//!   straightening and crop, and the rows that the legs of its reshape layer add (§6.7); a point
//!   beyond the picture shows its edge. So each lies in its row as the photo shows it, and is as
//!   large as the photo's own thumbnail.
//! - The grade layer's thumbnail is the photo's own, graded and framed (`Drawer::thumbnail`, as
//!   `photo.thumbnail` draws it); a version without layers has the grade layer alone, whose
//!   thumbnail is that.
//! - An adjustment, smoothing, liquify, beauty or reshape layer has no pixels of its own: its `png`
//!   is empty (the panel shows its kind), and its mask is drawn where it has one. A layer with
//!   neither a picture nor a mask drawn is left out, as is one whose pixels cannot be read, and
//!   the grade layer where there is no card to draw on.
//!
//! Each is `height` pixels high (64 unless asked, at most 256); all is done off the async thread.

use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use clavilux_model::layers::{Affine, Hash, Layer, LayerContent, GRADE_LAYER};
use clavilux_model::{Look, Project};
use clavilux_pixels::{
    read_r8, read_rgba, Digest, Format, PixelsError, Plane, Rect, Store, TileSet,
};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};

use super::draw::{photo_of, upright_of};
use super::geometry::{self, Dihedral, Framing};
use super::pictures::to_display;
use super::stack::{self, LegsMap};
use super::still::Wanted;
use super::Prober;
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};

/// How high the thumbnails are drawn unless asked.
const HEIGHT: u32 = 64;

/// The highest that they are drawn.
pub const MOST_HEIGHT: u32 = 256;

/// The points of each pixel of a thumbnail that are read, as shares of it across and down: its
/// value is their mean.
const POINTS: [(f64, f64); 4] = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)];

/// The highest level of a pyramid that is read.
const COARSEST: u32 = 30;

/// Whether `method` is one of this module's: `photo.layer_thumbnails`.
pub fn is_method(method: &str) -> bool {
    method == "photo.layer_thumbnails"
}

/// The params of `photo.layer_thumbnails`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    photo: String,
    #[serde(default = "sixty_four")]
    height: u32,
    /// The layers drawn, by their ids; every one where it is left out.
    #[serde(default)]
    layers: Option<Vec<String>>,
}

fn sixty_four() -> u32 {
    HEIGHT
}

impl Asked {
    /// The params of `method`.
    ///
    /// # Errors
    /// They are not what it takes (`-32602`), or the height is not from 1 to [`MOST_HEIGHT`]
    /// (`height`).
    fn read(method: &str, params: Option<&RawValue>) -> Result<Asked, Fault> {
        let asked: Asked = rpc::params(
            method,
            r#"{"photo": "p1", "height"?: 64, "layers"?: ["y1", ...]}"#,
            params,
        )?;
        if !(1..=MOST_HEIGHT).contains(&asked.height) {
            return Err(Fault::params(format!(
                "the thumbnails of layers are from 1 to {MOST_HEIGHT} pixels high, not {}",
                asked.height
            ))
            .with_data(json!({"reason": "height"})));
        }
        Ok(asked)
    }
}

/// `photo.layer_thumbnails`: the thumbnails of the layers of the current version of a photo,
/// drawn on a blocking task.
///
/// # Errors
/// The params are not what it takes (`-32602`), there is no such photo (`-32602`, `missing`), or
/// its picture cannot be read (`-32002`).
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    _kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked = Asked::read(method, params)?;
    let project = crate::session::snapshot(engine).await;
    let prober = Arc::clone(engine.prober());
    let pixels = Arc::clone(engine.pixels());
    let result =
        tokio::task::spawn_blocking(move || thumbnails(&prober, &pixels, &project, &asked))
            .await
            .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))??;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// A layer of a stack whose thumbnail is drawn.
#[derive(Debug, PartialEq)]
enum Row<'l> {
    /// The grade layer: the photo's own thumbnail.
    Grade,
    /// Another layer.
    Layer(&'l Layer),
}

/// The layers of `look` whose thumbnails are drawn, from the bottom up: those of `asked` where
/// some are asked for; of a version without layers, its grade layer alone.
fn rows_of<'l>(look: &'l Look, asked: Option<&[String]>) -> Vec<Row<'l>> {
    let wanted = |id: &str| asked.is_none_or(|asked| asked.iter().any(|one| one == id));
    if look.layers.is_empty() {
        return if wanted(GRADE_LAYER) {
            vec![Row::Grade]
        } else {
            Vec::new()
        };
    }
    look.layers
        .iter()
        .filter(|layer| wanted(layer.id.as_str()))
        .map(|layer| match layer.content {
            LayerContent::Grade => Row::Grade,
            _ => Row::Layer(layer),
        })
        .collect()
}

/// The thumbnails that `asked` asks of photo `asked.photo` of `project`: `{"photo", "version",
/// "layers": [{"layer", "width", "height", "png", "mask"?}]}`, from the bottom of its stack up.
/// The pixels of its layers are read from `pixels`; the grade layer's thumbnail is drawn by
/// `prober`. This blocks.
///
/// # Errors
/// There is no such photo (`-32602`, `missing`), or its picture cannot be read (`-32002`).
fn thumbnails(
    prober: &Prober,
    pixels: &Arc<Store>,
    project: &Project,
    asked: &Asked,
) -> Result<Value, Fault> {
    let (found, media) = photo_of(project, &asked.photo)?;
    let look = found.current().ok_or_else(|| {
        Fault::params(format!(
            "photo {} has no version {}",
            found.id, found.version
        ))
        .with_data(json!({"reason": "version"}))
    })?;
    let picture = prober
        .library()
        .picture(&Wanted::any(media, look.raw.as_ref()))?
        .still
        .size();
    let framed = Framed::of(picture, upright_of(media), look, asked.height);
    let made: Vec<Value> = rows_of(look, asked.layers.as_deref())
        .into_iter()
        .filter_map(|row| match row {
            Row::Grade => graded(prober, pixels, project, &asked.photo, asked.height),
            Row::Layer(layer) => thumbnail_of(pixels, &framed, layer),
        })
        .collect();
    Ok(json!({"photo": asked.photo, "version": found.version, "layers": made}))
}

/// The thumbnail of the grade layer of photo `photo` of `project`: the photo's own, graded and
/// framed, `height` pixels high, as `photo.thumbnail` draws it, its layers read from `pixels`;
/// none where it cannot be drawn (which is logged).
fn graded(
    prober: &Prober,
    pixels: &Arc<Store>,
    project: &Project,
    photo: &str,
    height: u32,
) -> Option<Value> {
    let drawn = prober.with(|drawer| {
        drawer.set_pixels(Arc::clone(pixels));
        drawer.thumbnail(project, photo, None, height)
    });
    match drawn {
        Ok(drawn) => Some(json!({
            "layer": GRADE_LAYER,
            "width": drawn["width"],
            "height": drawn["height"],
            "png": drawn["png"],
        })),
        Err(fault) => {
            crate::log::log(
                "layer_thumbnail",
                &json!({"photo": photo, "layer": GRADE_LAYER, "error": fault.message}),
            );
            None
        }
    }
}

/// How the thumbnails of a version are framed and read: as its photo is framed, made `size`
/// pixels.
#[derive(Clone, Debug)]
struct Framed {
    /// The size of each thumbnail.
    size: (u32, u32),
    /// The size of the picture as it is stored.
    picture: (u32, u32),
    /// How the grown picture is framed (§6.7).
    framing: Framing,
    /// The legs map of the version, where its legs grow the picture.
    legs: Option<Arc<LegsMap>>,
    /// The level of the pyramids that they are read from: the coarsest whose pixels are no
    /// larger than the points read.
    level: u32,
}

impl Framed {
    /// The framing of the thumbnails `height` pixels high of `look`, whose picture is of `picture`
    /// pixels as it is stored and is put upright by `upright`: of its grown picture, sized as
    /// `Drawer::thumbnail` sizes the photo's own.
    fn of(picture: (u32, u32), upright: Dihedral, look: &Look, height: u32) -> Framed {
        let grown = stack::canvas_size(picture, upright, look);
        let framing = Framing::new(grown, upright, &look.frame);
        let output = framing.output;
        let fits = (f64::from(height) / f64::from(output.1.max(1))).min(1.0);
        let grid = geometry::grid(output, fits);
        Framed {
            size: (grid.0.max(1), grid.1.min(height).max(1)),
            picture,
            framing,
            legs: stack::legs(look, picture, upright),
            level: geometry::level(2.0 * fits, false, COARSEST),
        }
    }

    /// The point of the picture (as it is stored, in its pixels) that point `at` of a thumbnail
    /// shows, held within the picture.
    fn picture_point(&self, at: (f64, f64)) -> (f64, f64) {
        let (output, size) = (self.framing.output, self.size);
        let on = (
            at.0 * f64::from(output.0) / f64::from(size.0.max(1)),
            at.1 * f64::from(output.1) / f64::from(size.1.max(1)),
        );
        let grown = self.framing.stored_of_output(on);
        let stored = self
            .legs
            .as_ref()
            .map_or(grown, |legs| legs.picture_of_grown(grown));
        (
            stored.0.clamp(0.0, f64::from(self.picture.0)),
            stored.1.clamp(0.0, f64::from(self.picture.1)),
        )
    }

    /// The mean of what `sample` gives at the points read of each pixel of a thumbnail (points of
    /// the picture as it is stored), row after row.
    fn each(&self, mut sample: impl FnMut((f64, f64)) -> [f32; 4]) -> Vec<[f32; 4]> {
        let (width, height) = self.size;
        let mut made = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0.0_f32; 4];
                for (across, down) in POINTS {
                    let value =
                        sample(self.picture_point((f64::from(x) + across, f64::from(y) + down)));
                    for (total, part) in sum.iter_mut().zip(value) {
                        *total += part;
                    }
                }
                made.push(sum.map(|total| total / 4.0));
            }
        }
        made
    }
}

/// The thumbnail of `layer` (not the grade layer) framed by `framed`, its pixels and its mask
/// read from `store`: `{"layer", "width", "height", "png", "mask"?}`, its `png` empty where it has
/// no pixels of its own or they cannot be read; none where neither a picture of it nor of its
/// mask is drawn.
fn thumbnail_of(store: &Store, framed: &Framed, layer: &Layer) -> Option<Value> {
    let png = match &layer.content {
        LayerContent::Pixel {
            pixels, transform, ..
        } => content_png(store, framed, pixels, transform),
        _ => None,
    };
    let mask = layer
        .mask
        .as_ref()
        .and_then(|mask| mask_png(store, framed, &mask.pixels));
    if png.is_none() && mask.is_none() {
        return None;
    }
    let mut made = Map::new();
    made.insert("layer".to_owned(), json!(layer.id));
    made.insert("width".to_owned(), json!(framed.size.0));
    made.insert("height".to_owned(), json!(framed.size.1));
    let png = png.map_or_else(String::new, |png| STANDARD.encode(png));
    made.insert("png".to_owned(), json!(png));
    if let Some(mask) = mask {
        made.insert("mask".to_owned(), json!(STANDARD.encode(mask)));
    }
    Some(Value::Object(made))
}

/// The thumbnail of a pixel layer whose tiles are the set `pixels`, placed by `transform`: its
/// own pixels alone, over transparency, as a PNG of R'G'B'A of 8 bits; none where they cannot be
/// read.
fn content_png(
    store: &Store,
    framed: &Framed,
    pixels: &Hash,
    transform: &Affine,
) -> Option<Vec<u8>> {
    let inverse = transform.inverse()?;
    let set = set_of(store, pixels, Format::Rgba16f)?;
    let level = layer_level(framed.level, transform);
    let plane = tolerant(&set, |set| {
        read_rgba(store, set, level_rect(set, level), level)
    })?;
    let step = f64::from(level).exp2();
    let means = framed.each(|point| {
        let (x, y) = inverse.apply(point);
        bilinear(&plane, x / step - 0.5, y / step - 0.5)
    });
    let rgba: Vec<u8> = means.into_iter().flat_map(shown).collect();
    crate::gallery::encode_rgba(framed.size.0, framed.size.1, &rgba).ok()
}

/// The thumbnail of the mask whose tiles are the set `mask`: its values as a PNG of grey of 8
/// bits; none where they cannot be read.
fn mask_png(store: &Store, framed: &Framed, mask: &Hash) -> Option<Vec<u8>> {
    let set = set_of(store, mask, Format::R8)?;
    let level = framed.level;
    let plane = tolerant(&set, |set| {
        read_r8(store, set, level_rect(set, level), level)
    })?;
    let step = f64::from(level).exp2();
    let means = framed.each(|(x, y)| {
        [
            held_bilinear(&plane, x / step - 0.5, y / step - 0.5),
            0.0,
            0.0,
            0.0,
        ]
    });
    let grey: Vec<u8> = means.iter().map(|mean| byte(mean[0] / 255.0)).collect();
    encode_grey(framed.size.0, framed.size.1, &grey)
}

/// The set that `hash` names in `store`, where it is of `format` and of cell 1.
fn set_of(store: &Store, hash: &Hash, format: Format) -> Option<Arc<TileSet>> {
    let digest = Digest::parse(&hash.0)?;
    let set = store.set(&digest).ok()?;
    (set.format == format && set.cell == 1).then_some(set)
}

/// What `read` reads of `set`, each tile of it that is not there taken as its fill (left out of
/// it, and read again); none where the set cannot be read so.
fn tolerant<T>(
    set: &TileSet,
    read: impl Fn(&TileSet) -> Result<Plane<T>, PixelsError>,
) -> Option<Plane<T>> {
    let mut reading = set.clone();
    for _ in 0..=set.tiles.len() {
        match read(&reading) {
            Ok(plane) => return Some(plane),
            Err(PixelsError::Missing(digest)) => {
                let gone: Vec<(u32, u32, Option<Digest>)> = reading
                    .tiles
                    .iter()
                    .filter(|placed| placed.2 == digest)
                    .map(|placed| (placed.0, placed.1, None))
                    .collect();
                if gone.is_empty() {
                    return None;
                }
                reading = reading.with(gone);
            }
            Err(_) => return None,
        }
    }
    None
}

/// All of the samples of `set` at `level` of its pyramid: each side halved so many times,
/// rounded up.
fn level_rect(set: &TileSet, level: u32) -> Rect {
    let halved = |side: u32| i64::from(side.div_ceil(1_u32 << level.min(31)).max(1));
    Rect {
        x0: 0,
        y0: 0,
        x1: halved(set.width),
        y1: halved(set.height),
    }
}

/// The level of the pyramid of a layer placed by `transform` whose pixels are about as large as
/// those of the picture's level `level`: a layer made larger by its transform is read at a finer
/// one, one made smaller at a coarser.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    reason = "a level of a pyramid, held to 0..=30, by the names of the coefficients"
)]
fn layer_level(level: u32, transform: &Affine) -> u32 {
    let [a, b, c, d, _, _] = transform.0;
    let made = f64::from(level) - 0.5 * (a * d - b * c).abs().log2();
    if made.is_finite() {
        made.floor().clamp(0.0, f64::from(COARSEST)) as u32
    } else {
        level
    }
}

/// `plane` at `(x, y)` of its own samples (sample (i, j) at (i, j)), between the four about it;
/// transparent beyond it.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a sample of a plane, of a picture's size"
)]
fn bilinear(plane: &Plane<[f32; 4]>, x: f64, y: f64) -> [f32; 4] {
    if !x.is_finite() || !y.is_finite() {
        return [0.0; 4];
    }
    let (left, top) = (x.floor(), y.floor());
    let (across, down) = ((x - left) as f32, (y - top) as f32);
    let (left, top) = (left as i64, top as i64);
    let at = |column: i64, row: i64| plane.get(column, row).unwrap_or([0.0; 4]);
    let (top_left, top_right) = (at(left, top), at(left + 1, top));
    let (bottom_left, bottom_right) = (at(left, top + 1), at(left + 1, top + 1));
    std::array::from_fn(|channel| {
        let upper = top_left[channel] + (top_right[channel] - top_left[channel]) * across;
        let lower = bottom_left[channel] + (bottom_right[channel] - bottom_left[channel]) * across;
        upper + (lower - upper) * down
    })
}

/// `plane` (of a mask) at `(x, y)` of its own samples, between the four about it, its edge
/// repeated beyond it.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a sample of a plane, of a picture's size"
)]
fn held_bilinear(plane: &Plane<u8>, x: f64, y: f64) -> f32 {
    if plane.width == 0 || plane.height == 0 || !x.is_finite() || !y.is_finite() {
        return 0.0;
    }
    let (left, top) = (x.floor(), y.floor());
    let (across, down) = ((x - left) as f32, (y - top) as f32);
    let (left, top) = (left as i64, top as i64);
    let at = |column: i64, row: i64| f32::from(plane.clamped(column, row));
    let upper = at(left, top) + (at(left + 1, top) - at(left, top)) * across;
    let lower = at(left, top + 1) + (at(left + 1, top + 1) - at(left, top + 1)) * across;
    upper + (lower - upper) * down
}

/// A premultiplied sample of linear Rec.2020 as R'G'B'A of 8 bits: display sRGB of its straight
/// colour, and its alpha; nothing where it has no alpha.
fn shown(sample: [f32; 4]) -> [u8; 4] {
    let alpha = sample[3];
    if alpha.is_nan() || alpha <= 0.0 {
        return [0; 4];
    }
    let [red, green, blue] =
        to_display([sample[0] / alpha, sample[1] / alpha, sample[2] / alpha, 1.0]);
    [byte(red), byte(green), byte(blue), byte(alpha)]
}

/// A value of 0 to 1 as a byte, rounded and held to 0..=255 (0 of one that is not a number).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to 0..=255 first"
)]
fn byte(value: f32) -> u8 {
    if value.is_nan() {
        0
    } else {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

/// A PNG of grey of 8 bits, `width` × `height`, of the values `grey` row after row; none where it
/// cannot be made.
pub(super) fn encode_grey(width: u32, height: u32, grey: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(grey))
        .ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    //! The bounds that these tests hold the bytes of thumbnails to, guessed before they were first
    //! run:
    //!
    //! | bound | what | guessed |
    //! |---|---|---|
    //! | `200` | the least red and alpha of a pixel of red, and of the white of a mask | 200 |
    //! | `40` | the most alpha of a pixel of nothing, and the most of the black of a mask | 40 |

    use std::io::Cursor;

    use clavilux_model::grade::{Composite, Grade};
    use clavilux_model::layers::Mask;
    use clavilux_pixels::{write_r8, write_rgba};

    use super::*;

    /// A layer `id` of `content`, opaque, Normal, shown, with the mask `mask`.
    fn layer(id: &str, content: LayerContent, mask: Option<Hash>) -> Layer {
        Layer {
            id: id.to_owned(),
            name: String::new(),
            content,
            opacity: 1.0,
            blend: Composite::Normal,
            visible: true,
            locked: false,
            mask: mask.map(|pixels| Mask {
                pixels,
                enabled: true,
            }),
        }
    }

    /// The grade layer, shown.
    fn grade_layer() -> Layer {
        layer(GRADE_LAYER, LayerContent::Grade, None)
    }

    /// A plane of `width` × `height` whose sample at (x, y) `sample` gives.
    fn plane_of<T: Copy + Default>(
        width: u32,
        height: u32,
        sample: impl Fn(u32, u32) -> T,
    ) -> Plane<T> {
        let mut plane = Plane::new(width, height, T::default());
        for y in 0..height {
            for x in 0..width {
                *plane.at_mut(x, y) = sample(x, y);
            }
        }
        plane
    }

    /// The set of the pixels `plane` put in `store`.
    fn stored_pixels(store: &Store, plane: &Plane<[f32; 4]>) -> Hash {
        let base = TileSet::new(Format::Rgba16f, plane.width, plane.height, 1);
        let set = write_rgba(store, &base, (0, 0), plane, true).unwrap();
        Hash(store.put_set(&set).unwrap().hex())
    }

    /// The set of the mask `plane` put in `store`.
    fn stored_mask(store: &Store, plane: &Plane<u8>) -> Hash {
        let base = TileSet::new(Format::R8, plane.width, plane.height, 1);
        let set = write_r8(store, &base, (0, 0), plane, true).unwrap();
        Hash(store.put_set(&set).unwrap().hex())
    }

    /// The width, the height and the colour type of the PNG written in base64 as `written`, and
    /// its samples.
    fn decoded(written: &Value) -> (u32, u32, png::ColorType, Vec<u8>) {
        let bytes = STANDARD.decode(written.as_str().unwrap()).unwrap();
        let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
        let mut samples = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut samples).unwrap();
        (info.width, info.height, info.color_type, samples)
    }

    /// The red, green, blue and alpha of pixel (x, y) of the samples of a PNG of R'G'B'A
    /// `width` wide.
    fn rgba_at(samples: &[u8], width: u32, (x, y): (u32, u32)) -> [u8; 4] {
        let at = (y as usize * width as usize + x as usize) * 4;
        [
            samples[at],
            samples[at + 1],
            samples[at + 2],
            samples[at + 3],
        ]
    }

    /// A store with a pixel layer `y1` of 120 × 80 red on its left half and nothing on its right,
    /// whose mask shows its top half; and the look of it and the grade layer.
    fn red_left(store: &Store) -> Look {
        let red = plane_of(120, 80, |x, _| {
            if x < 60 {
                [1.0, 0.0, 0.0, 1.0]
            } else {
                [0.0; 4]
            }
        });
        let top = plane_of(120, 80, |_, y| if y < 40 { 255_u8 } else { 0 });
        let pixels = stored_pixels(store, &red);
        let mask = stored_mask(store, &top);
        Look {
            layers: vec![
                layer(
                    "y1",
                    LayerContent::Pixel {
                        pixels,
                        transform: Affine::IDENTITY,
                        retouch: false,
                        generated: false,
                    },
                    Some(mask),
                ),
                grade_layer(),
            ],
            ..Look::new("v1")
        }
    }

    #[test]
    fn the_thumbnails_of_a_pixel_layer_and_of_its_mask_have_the_height_asked() {
        let store = Store::in_memory();
        let look = red_left(&store);
        let framed = Framed::of((120, 80), Dihedral::IDENTITY, &look, 32);
        assert_eq!(framed.size, (48, 32));
        let made = thumbnail_of(&store, &framed, &look.layers[0]).unwrap();
        assert_eq!(
            (&made["layer"], &made["width"], &made["height"]),
            (&json!("y1"), &json!(48), &json!(32))
        );
        let (width, height, colour, samples) = decoded(&made["png"]);
        assert_eq!((width, height, colour), (48, 32, png::ColorType::Rgba));
        let red = rgba_at(&samples, width, (5, 16));
        assert!(red[0] > 200 && red[3] > 200, "{red:?}");
        let nothing = rgba_at(&samples, width, (40, 16));
        assert!(nothing[3] < 40, "{nothing:?}");
        let (width, height, colour, samples) = decoded(&made["mask"]);
        assert_eq!((width, height, colour), (48, 32, png::ColorType::Grayscale));
        assert!(samples[4 * 48 + 24] > 200, "{}", samples[4 * 48 + 24]);
        assert!(samples[28 * 48 + 24] < 40, "{}", samples[28 * 48 + 24]);
    }

    #[test]
    fn the_thumbnails_of_a_photo_turned_by_its_media_are_turned_with_it() {
        let store = Store::in_memory();
        let look = red_left(&store);
        // A quarter turn clockwise: what is left of the picture as it is stored is at its top.
        let framed = Framed::of((120, 80), Dihedral::turned(90, false), &look, 32);
        assert_eq!(framed.size, (21, 32));
        let made = thumbnail_of(&store, &framed, &look.layers[0]).unwrap();
        let (width, height, _, samples) = decoded(&made["png"]);
        assert_eq!((width, height), (21, 32));
        let top = rgba_at(&samples, width, (10, 4));
        assert!(top[0] > 200 && top[3] > 200, "{top:?}");
        let bottom = rgba_at(&samples, width, (10, 28));
        assert!(bottom[3] < 40, "{bottom:?}");
    }

    #[test]
    fn a_layer_without_pixels_of_its_own_has_its_mask_drawn_and_none_without_a_mask() {
        let store = Store::in_memory();
        let look = red_left(&store);
        let framed = Framed::of((120, 80), Dihedral::IDENTITY, &look, 32);
        let mask = look.layers[0].mask.as_ref().unwrap().pixels.clone();
        let adjust = |mask: Option<Hash>| {
            layer(
                "y2",
                LayerContent::Adjust {
                    grade: Grade::default(),
                },
                mask,
            )
        };
        let masked = thumbnail_of(&store, &framed, &adjust(Some(mask))).unwrap();
        assert_eq!(masked["png"], json!(""));
        let (width, height, colour, _) = decoded(&masked["mask"]);
        assert_eq!((width, height, colour), (48, 32, png::ColorType::Grayscale));
        assert_eq!(thumbnail_of(&store, &framed, &adjust(None)), None);
        // Pixels that the store does not have, and no mask: nothing is drawn.
        let gone = layer(
            "y3",
            LayerContent::Pixel {
                pixels: Hash("cd".repeat(32)),
                transform: Affine::IDENTITY,
                retouch: false,
                generated: false,
            },
            None,
        );
        assert_eq!(thumbnail_of(&store, &framed, &gone), None);
    }

    #[test]
    fn the_layers_drawn_are_those_asked_from_the_bottom_up_and_a_version_of_none_has_its_grade() {
        assert_eq!(rows_of(&Look::new("v1"), None), [Row::Grade]);
        let none: Vec<Row<'_>> = Vec::new();
        assert_eq!(rows_of(&Look::new("v1"), Some(&["y1".to_owned()])), none);
        let above = layer(
            "y2",
            LayerContent::Pixel {
                pixels: Hash("ab".repeat(32)),
                transform: Affine::IDENTITY,
                retouch: false,
                generated: false,
            },
            None,
        );
        let look = Look {
            layers: vec![above.clone(), grade_layer(), above.clone()],
            ..Look::new("v1")
        };
        let asked = ["y2".to_owned(), GRADE_LAYER.to_owned()];
        assert_eq!(
            rows_of(&look, Some(&asked)),
            [Row::Layer(&above), Row::Grade, Row::Layer(&above)]
        );
    }

    #[test]
    fn a_height_of_none_or_of_more_than_256_is_refused() {
        let asked = |text: &str| {
            let raw = RawValue::from_string(text.to_owned()).unwrap();
            Asked::read("photo.layer_thumbnails", Some(&*raw))
        };
        assert_eq!(asked(r#"{"photo": "p1"}"#).unwrap().height, HEIGHT);
        assert_eq!(
            asked(r#"{"photo": "p1", "height": 256}"#).unwrap().height,
            256
        );
        for refused in [
            r#"{"photo": "p1", "height": 257}"#,
            r#"{"photo": "p1", "height": 0}"#,
        ] {
            let fault = asked(refused).unwrap_err();
            assert_eq!(fault.data, Some(json!({"reason": "height"})), "{refused}");
        }
    }

    #[test]
    fn the_grade_layer_has_the_photos_own_thumbnail_where_there_is_a_card() {
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        crate::photo::tests::png(&path, 120, 80, |x, y| {
            [
                u8::try_from(x * 2).unwrap(),
                u8::try_from(y * 3).unwrap(),
                90,
            ]
        });
        let store = Arc::new(Store::in_memory());
        let mut project = crate::photo::tests::project(&path, (120, 80), 0, false);
        project.photos[0].versions[0] = red_left(&store);
        let prober = Prober::new(
            crate::gpu::Graphics::new(),
            crate::photo::Library::default(),
            crate::grading::LutPlaces::with_library(dir.path(), vec![]),
        );
        let asked = Asked {
            photo: "p1".into(),
            height: 32,
            layers: None,
        };
        let answer = thumbnails(&prober, &store, &project, &asked).unwrap();
        assert_eq!(answer["version"], json!(0));
        let layers = answer["layers"].as_array().unwrap();
        let ids: Vec<&str> = layers
            .iter()
            .map(|made| made["layer"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["y1", GRADE_LAYER]);
        let (width, height, colour, _) = decoded(&layers[1]["png"]);
        assert_eq!((width, height, colour), (48, 32, png::ColorType::Rgba));
    }
}
