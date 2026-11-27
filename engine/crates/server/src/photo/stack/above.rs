//! The layers above the grade layer (spec §6.5, D2): pixel layers alone, each drawn as a layer of
//! the scene of its own after the photo's, ungraded. Its picture is its samples over the part of
//! the picture that zone L is made over, its mask and opacity made its alpha, cut to what is drawn
//! and stretched by the legs as zone L is (`super::compose::finish`); it is put where the photo's
//! layer is, turned and placed alike, and laid over it by its blend. Its input transform is the
//! one that the photo's layer has before a draft of camera raw corrects it, so that its pixels are
//! taken into the space of the grades as they would be below the grade layer.

use columbina_compose::{Composite, Crop, LayerColor, SceneLayer, Source, Stage, YuvCoding};
use columbina_media::NativePicture;
use columbina_model::layers::{Layer, LayerContent};
use columbina_pixels::Plane;

use super::compose::{by_rows, Place, Run};
use super::{masks, pixel};
use crate::photo::geometry::Placed;

/// The picture of a layer above the grade layer, and how it is laid over what is under it.
#[derive(Clone, Debug)]
pub struct Above {
    /// Its pixels where the photo's layer has its own, R'G'B'A of half floats, alpha straight.
    pub picture: NativePicture,
    /// Its blend.
    pub blend: Composite,
}

/// The samples of each of `layers` (pixel layers above the grade layer, shown) over `place`,
/// premultiplied, their masks and opacities in their alpha, with the blend of each; nothing of
/// one that shows nowhere.
pub(super) fn planes(
    run: &mut Run<'_>,
    layers: &[&Layer],
    place: Place,
) -> Vec<(Plane<[f32; 4]>, Composite)> {
    let mut made = Vec::new();
    for layer in layers {
        let LayerContent::Pixel {
            pixels, transform, ..
        } = &layer.content
        else {
            continue;
        };
        let shares = masks::shares(run, layer, place);
        if shares.is_nothing() {
            continue;
        }
        let mut samples = pixel::samples(run, pixels, transform, place);
        let width = samples.width as usize;
        by_rows(&mut samples.data, width, |row, line| {
            for (column, sample) in line.iter_mut().enumerate() {
                let share = shares.at(row * width + column);
                *sample = sample.map(|value| value * share);
            }
        });
        made.push((samples, layer.blend));
    }
    made
}

/// The layer of the scene that draws `above` where `placed` puts the photo's layer, coloured by
/// `input` (the photo's input transform, before the matrix of a draft of camera raw), ungraded.
#[must_use]
pub fn layer_of(above: Above, placed: &Placed, input: &Stage) -> SceneLayer {
    SceneLayer {
        color: LayerColor {
            coding: YuvCoding::of_native(&above.picture),
            input: input.clone(),
            grade: Stage::default(),
            unclamped: true,
        },
        source: Source::Picture(std::sync::Arc::new(above.picture), placed.rotation),
        transform: placed.transform,
        opacity: 1.0,
        crop: Crop::NONE,
        composite: above.blend,
    }
}
