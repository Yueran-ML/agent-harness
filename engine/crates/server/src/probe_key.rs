//! The key of a node drawn off screen for Object Removal (video spec §16.1): [`Probe::draw_key`].
//!
//! The hole of a frame is the node's key (its windows, qualifier and Magic Mask) as the Highlight
//! BW mode draws it (`crate::highlight`): of the clip alone, at the frame of the timeline where it
//! shows the source frame wanted; its picture filling a canvas of the upright size of its source,
//! [`KEY_SIDE`] long at most ([`analysis_size`]); its transform, crop, composite mode and opacity
//! left out; and neither the grades after the clip's, nor the timeline's, nor the output transform
//! done. So the key lies over the upright picture of the clip's source, as the planes of a grade
//! do (§11.4). Where the clip's stabilizer moves its picture, what is drawn is put back where it
//! lies in the source, read through the stabilizer's matrix ([`unstabilized`]).
//!
//! The node's own effect is taken out of its grade before its key is drawn: the key is the node's
//! windows, qualifier and Magic Mask alone, never what its Object Removal shows (Show Mask would
//! show it whole).
//!
//! Where asked, the picture that comes into the node is drawn too, over the same canvas: the grade
//! cut at the node's input (`Place::Input`), in the working space of the timeline, as the node
//! sees it. It is what the fill of the hole is made of, so that a fill is of the colours of the
//! node's input.
//!
//! Of a node of a composition (`fusion`), the hole is the picture of the node linked into its
//! Matte input, drawn as the composition makes it at that node (unstabilized, ungraded), its red:
//! a mask node's picture is white premultiplied by its mask, so that its red is its alpha. The
//! picture is the clip's source, as its `MediaIn` gives it: no composition and no grade.

use std::sync::Arc;

use clavilux_compose::Stage;
use clavilux_model::fusion::Input as FusionInput;
use clavilux_model::grade::{Composite, NodeKind, Target as GradeTarget};
use clavilux_model::project::{Cropped, Placed, TrackKind};
use clavilux_model::stabilize::Matrix;
use clavilux_model::{resolve, Clip, Project, Timeline, VideoFacts};

use super::{Place, Probe};
use crate::highlight::{Highlight, Mode};
use crate::rpc::Fault;
use crate::snapshot::Snapshot;

/// The longest side of a key drawn for Object Removal, in pixels: the size of its analysis.
pub const KEY_SIDE: u32 = 1280;

/// What [`Probe::draw_key`] draws: the key of node `node` of the grade of clip `clip` of timeline
/// `timeline` (or, with `fusion`, the Matte input of node `node` of the clip's composition), at
/// frame `frame` of the timeline, where the clip shows the source frame wanted; and, where
/// `picture`, the picture that the node is given there.
#[derive(Clone, Copy, Debug)]
pub struct KeyOf<'a> {
    pub timeline: &'a str,
    pub clip: &'a str,
    pub node: &'a str,
    pub fusion: bool,
    pub frame: i64,
    pub picture: bool,
}

/// A key drawn by [`Probe::draw_key`]: over the upright picture of the clip's source, of `width`
/// × `height` pixels, row after row from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Keyed {
    pub width: u32,
    pub height: u32,
    /// How much of each pixel is of the key, from 0 (none) to 1 (full).
    pub key: Vec<f32>,
    /// Where it was asked: the R'G'B' of what comes into the node at each pixel, in the working
    /// space of the timeline.
    pub picture: Option<Vec<[f32; 3]>>,
}

/// What of a frame is drawn: the key, or the picture that the node is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Key,
    Picture,
}

impl Probe {
    /// Draw the key of a node of a clip at a frame of its timeline for Object Removal (see the
    /// module): the key of the node over the upright picture of the clip's source, and, where
    /// asked, the picture that comes into the node. This blocks, as [`Probe::draw`] does, for a
    /// draw or two.
    ///
    /// # Errors
    /// The timeline, the clip, its media or the node is not there, the clip is not seen at the
    /// frame, or the node of a composition has nothing linked into its Matte input (`-32602`);
    /// or the card could not draw the frame (`-32004`, `draw`).
    pub fn draw_key(&self, held: &impl Snapshot, of: &KeyOf<'_>) -> Result<Keyed, Fault> {
        let project = held.shared();
        let index = project
            .timelines
            .iter()
            .position(|found| found.id == of.timeline)
            .ok_or_else(|| {
                super::missing(
                    "timeline",
                    format!("there is no timeline {} in the project", of.timeline),
                )
            })?;
        let size = canvas_of(&project, &project.timelines[index], of)?;
        let key = self.alone(&project, index, of, size, What::Key)?;
        let picture = if of.picture {
            let drawn = self.alone(&project, index, of, size, What::Picture)?;
            Some(drawn.iter().map(|&[r, g, b, _]| [r, g, b]).collect())
        } else {
            None
        };
        Ok(Keyed {
            width: size.0,
            height: size.1,
            key: key.iter().map(|pixel| pixel[0].clamp(0.0, 1.0)).collect(),
            picture,
        })
    }

    /// The clip of `of` drawn alone over a canvas of `size` (see the module): its key, or the
    /// picture that its node is given; R, G, B and A of each pixel, over the upright picture of
    /// its source.
    ///
    /// # Errors
    /// As [`Probe::draw_key`].
    #[allow(
        clippy::cast_precision_loss,
        reason = "sides of pictures, far within 2^24"
    )]
    fn alone(
        &self,
        project: &Arc<Project>,
        index: usize,
        of: &KeyOf<'_>,
        size: (u32, u32),
        what: What,
    ) -> Result<Vec<[f32; 4]>, Fault> {
        let drawn_project = drawn_of(project, index, of, what)?;
        let timeline: &Timeline = &drawn_project.timelines[index];
        let (layers, stabilize) = layers_of(&drawn_project, timeline, of, what)?;
        let drawn = self.with_drawing(|gpu, drawing| {
            let mut told = crate::render::scene_of_told(
                &drawn_project,
                timeline,
                layers,
                &drawing.sources,
                &|_| None,
            )
            .map_err(|message| super::drawing(&message))?;
            drawing.grading.update(gpu, &drawn_project, index);
            super::hooked(drawing);
            if told.grade(&drawn_project, &drawing.grading, of.frame) || told.provisional {
                return Err(Fault::new(
                    crate::rpc::REFUSED,
                    "video effects are still being prepared; retry analysis",
                )
                .with_data(serde_json::json!({"reason": "provisional"})));
            }
            let crate::render::Told {
                mut scene,
                mut clips,
                ..
            } = told;
            if of.fusion {
                crate::grading::bypass(&mut scene);
            } else if what == What::Key {
                let matte = Highlight {
                    mode: Mode::Bw,
                    grade: GradeTarget::Clip {
                        timeline: of.timeline.into(),
                        clip: of.clip.into(),
                    },
                    node: of.node.into(),
                };
                let shown = matte.show(
                    &drawn_project,
                    index,
                    of.frame,
                    &drawing.grading,
                    &mut scene,
                    &mut clips,
                );
                if !shown {
                    return Err(super::missing(
                        "node",
                        format!("node {} gives no key in its grade", of.node),
                    ));
                }
            }
            scene.grade = Stage::default();
            scene.output = Stage::default();
            scene.subtitles.clear();
            scene.captions.clear();
            scene.width = size.0;
            scene.height = size.1;
            scene.units = size.1 as f32 / timeline.height.max(1) as f32;
            Ok((scene, drawing.grading.output().signal))
        })?;
        let floats = drawn
            .target
            .read_floats()
            .map_err(|error| super::drawing(&error.to_string()))?;
        let pixels = floats.as_chunks::<4>().0.to_vec();
        Ok(match stabilize {
            Some(matrix) => unstabilized(&pixels, size, &matrix),
            None => pixels,
        })
    }
}

/// The layers of the clip of `of` at its frame of `timeline` of `project`, drawn alone for
/// `what`: laid as they are, whole and opaque, not moved; of a node of a composition, made of the
/// composition at the node linked into its Matte input (for its key) or of none (for its picture),
/// and not stabilized. With them, the matrix of the stabilizer that moves the picture of the clip
/// of a grade, by which what is drawn is put back where it lies in the source.
///
/// # Errors
/// The clip is not one of picture of the timeline or is not seen at the frame, or the node of a
/// composition has nothing linked into its Matte input.
fn layers_of(
    project: &Project,
    timeline: &Timeline,
    of: &KeyOf<'_>,
    what: What,
) -> Result<(Vec<resolve::Layer>, Option<Matrix>), Fault> {
    let clip = clip_of(timeline, of.clip).ok_or_else(|| not_a_clip(of))?;
    let mut layers = crate::render::clip_layers(project, timeline, of.clip, of.frame);
    if layers.is_empty() {
        return Err(super::missing(
            "clip",
            format!(
                "clip {} is not seen at frame {} of the timeline",
                of.clip, of.frame
            ),
        ));
    }
    let matte = if of.fusion && what == What::Key {
        Some(matte_of(clip, of.node).ok_or_else(|| {
            super::missing(
                "matte",
                format!(
                    "nothing is linked into the Matte input of node {} of clip {}",
                    of.node, of.clip
                ),
            )
        })?)
    } else {
        None
    };
    let stabilize = layers
        .first()
        .and_then(|layer| layer.stabilize)
        .filter(|matrix| !of.fusion && clavilux_model::stabilize::moves(matrix));
    for layer in &mut layers {
        layer.transform = Placed::NONE;
        layer.crop = Cropped::NONE;
        layer.composite = Composite::Normal;
        layer.opacity = 1.0;
        if !of.fusion {
            continue;
        }
        layer.stabilize = None;
        layer.fusion = match matte {
            Some(matte) => {
                let fused = resolve::fused_for(timeline, project, clip, of.frame, Some(matte));
                Some(fused.ok_or_else(|| {
                    super::missing(
                        "node",
                        format!("there is no node {matte} in the composition"),
                    )
                })?)
            }
            None => None,
        };
    }
    Ok((layers, stabilize))
}

/// The project that the clip of `of` is drawn alone of, for `what`: for its key, the grade as it
/// is with the node's own effect taken out, and none after it; for the picture that its node is
/// given, the grade cut at the node's input; of a node of a composition, the project as it is
/// (the composition and the grade are left out of the layer itself).
///
/// # Errors
/// The grade, the clip or the node is not there, or the clip is not shown at the frame.
fn drawn_of(
    project: &Arc<Project>,
    index: usize,
    of: &KeyOf<'_>,
    what: What,
) -> Result<Arc<Project>, Fault> {
    if of.fusion {
        return Ok(Arc::clone(project));
    }
    let place = match what {
        What::Key => Place::Key,
        What::Picture => Place::Input,
    };
    let node = super::NodeAt {
        grade: GradeTarget::Clip {
            timeline: of.timeline.into(),
            clip: of.clip.into(),
        },
        node: of.node.into(),
        place,
        clip: None,
    };
    let (mut cut, _) = super::cut_at(project, index, of.frame, &node)?;
    if what == What::Key {
        if let Some(clip) = super::clip_mut(&mut cut, index, of.clip) {
            let found = clip.grade.nodes.iter_mut().find(|each| each.id == of.node);
            if let Some(NodeKind::Corrector(corrector)) = found.map(|each| &mut each.kind) {
                corrector.effect = None;
            }
        }
    }
    Ok(Arc::new(cut))
}

/// The clip of id `clip` of the tracks of picture of `timeline`.
fn clip_of<'t>(timeline: &'t Timeline, clip: &str) -> Option<&'t Clip> {
    timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .flat_map(|track| &track.clips)
        .find(|each| each.id == clip)
        .map(|each| &**each)
}

/// The refusal of a clip that is not one of picture of the timeline.
fn not_a_clip(of: &KeyOf<'_>) -> Fault {
    super::missing(
        "clip",
        format!(
            "there is no clip {} of picture in timeline {}",
            of.clip, of.timeline
        ),
    )
}

/// The node linked into the Matte input of node `node` of the composition of `clip`, by its id.
fn matte_of<'c>(clip: &'c Clip, node: &str) -> Option<&'c str> {
    clip.fusion
        .as_ref()?
        .links
        .iter()
        .find(|link| link.to == node && link.input == FusionInput::Matte)
        .map(|link| link.from.as_str())
}

/// The canvas that the clip of `of` is drawn alone over: the upright size of its source, made
/// [`KEY_SIDE`] long at most.
///
/// # Errors
/// The clip is not one of picture of the timeline, or shows no media with a picture.
fn canvas_of(project: &Project, timeline: &Timeline, of: &KeyOf<'_>) -> Result<(u32, u32), Fault> {
    let clip = clip_of(timeline, of.clip).ok_or_else(|| not_a_clip(of))?;
    let video = clip
        .media()
        .and_then(|id| project.media.iter().find(|media| media.id == *id))
        .and_then(|media| media.facts.video.as_ref())
        .ok_or_else(|| {
            super::missing(
                "clip",
                format!("clip {} shows no media with a picture", of.clip),
            )
        })?;
    Ok(analysis_size(video))
}

/// The size of the analysis of the pictures of media of `video` for Object Removal: its upright
/// size (turned as its rotation turns it) made [`KEY_SIDE`] long at most, never larger.
#[must_use]
pub fn analysis_size(video: &VideoFacts) -> (u32, u32) {
    let upright =
        clavilux_compose::geometry::shown_size((video.width, video.height), video.rotation);
    fitted(upright, KEY_SIDE)
}

/// `size` made `longest` long at most on its long side, its shape kept (each side rounded, at
/// least 1); as it is where it is no longer.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sides of pictures, of at most `longest`"
)]
pub fn fitted(size: (u32, u32), longest: u32) -> (u32, u32) {
    let long = size.0.max(size.1);
    if long <= longest {
        return (size.0.max(1), size.1.max(1));
    }
    let scale = f64::from(longest) / f64::from(long);
    let scaled = |length: u32| ((f64::from(length) * scale).round() as u32).clamp(1, longest);
    (scaled(size.0), scaled(size.1))
}

/// `pixels`, a picture of `size` drawn stabilized, put back where it lies in the source: each
/// pixel of what it gives is the drawn picture where `matrix` (in shares of the picture) puts that
/// pixel's centre, as the stabilizer moved it there, read between the four pixels about it;
/// nothing (every channel 0) where that is beyond the picture.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    reason = "places of pixels, far within 2^24, held within the picture, named by the letters \
              of the formulas of a homography"
)]
pub fn unstabilized(pixels: &[[f32; 4]], size: (u32, u32), matrix: &Matrix) -> Vec<[f32; 4]> {
    let (width, height) = (size.0 as usize, size.1 as usize);
    let mut out = vec![[0.0_f32; 4]; width * height];
    if pixels.len() != width * height || width == 0 || height == 0 {
        return out;
    }
    let read = |x: usize, y: usize| pixels[y * width + x];
    for y in 0..height {
        for x in 0..width {
            let place = [
                (x as f64 + 0.5) / width as f64,
                (y as f64 + 0.5) / height as f64,
            ];
            let w = matrix[2][0] * place[0] + matrix[2][1] * place[1] + matrix[2][2];
            if !w.is_finite() || w.abs() < 1e-12 {
                continue;
            }
            let u = (matrix[0][0] * place[0] + matrix[0][1] * place[1] + matrix[0][2]) / w;
            let v = (matrix[1][0] * place[0] + matrix[1][1] * place[1] + matrix[1][2]) / w;
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                continue;
            }
            let across = (u * width as f64 - 0.5).clamp(0.0, (width - 1) as f64);
            let down = (v * height as f64 - 0.5).clamp(0.0, (height - 1) as f64);
            let (left, top) = (across.floor() as usize, down.floor() as usize);
            let (right, bottom) = ((left + 1).min(width - 1), (top + 1).min(height - 1));
            let (s, t) = (
                (across - across.floor()) as f32,
                (down - down.floor()) as f32,
            );
            let mix = |a: [f32; 4], b: [f32; 4], k: f32| -> [f32; 4] {
                std::array::from_fn(|c| a[c] + (b[c] - a[c]) * k)
            };
            let upper = mix(read(left, top), read(right, top), s);
            let lower = mix(read(left, bottom), read(right, bottom), s);
            out[y * width + x] = mix(upper, lower, t);
        }
    }
    out
}

#[cfg(test)]
#[path = "probe_key_tests.rs"]
mod tests;
