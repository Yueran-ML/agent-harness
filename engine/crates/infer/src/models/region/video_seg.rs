//! The predictor of masks through a video (spec §8.4 `region/video_seg`, research §3.13): one
//! loop for `EdgeTAM` and SAM 2.1 Hiera-T, whose exports of `jax-image-tools` are four graphs of
//! one contract that leave the memory bank to the host, kept here as SAM 2's video predictor
//! keeps it (read, not copied).
//!
//! - `vision_encoder` takes the frame stretched to 1024 × 1024 and normalised as `ImageNet`'s;
//!   it gives the features of the mask decoder at three resolutions and their positions, once
//!   a frame for all its objects ([`encode`]).
//! - `memory_attention` conditions the frame's features on an object's memory: the blocks of
//!   its memories (each of `tokens_per_memory` tokens of 64) and its object pointers (each of
//!   256 split into `tokens_per_pointer` tokens of 64), given apart, each with its positions.
//! - `mask_decoder` gives, of the features (as they are, or conditioned) and the clicks, three
//!   masks of the object at 256² and at 1024², the overlap that it predicts of each, the
//!   object's pointer and the logit of whether the object is in the frame.
//! - `memory_encoder` makes the memory of a frame of its features as they are and of its mask
//!   made a share (the logistic of each logit; 0 or 1 where the mask is of clicks), scaled and
//!   shifted as the export's `constants.json` says.
//!
//! A frame with clicks of an object (a conditioning frame) is segmented from its clicks alone
//! (or from a box, [`step_box`]), as SAM 2's predictor segments a frame clicked before it is
//! tracked, and its memory is kept as long as the track is. A frame without is segmented from
//! the memory: every conditioning frame's, the latest frames tracked (`num_maskmem` − 1 of
//! them), and the object pointers of the conditioning frames behind the frame and of the latest
//! frames tracked, the nearest first, up to `max_object_pointers_in_encoder` in all, each with
//! the sine encoding of its distance in frames where `constants.json` asks for it (SAM 2.1) and
//! with zeros where it does not (`EdgeTAM`). Of the three masks, the one of the highest predicted
//! overlap is taken; an object whose logit is not above 0 is not in the frame, its mask
//! [`NOT_SEEN`] everywhere and its memory made of an empty mask.
//!
//! Frames tracked backward (each before the one tracked before it) go through the same loop,
//! the conditioning frames after them being behind them. A track knows its way once it has
//! tracked two frames; at the first, the frame is taken to go away from the conditioning frame
//! nearest it. A track that turns keeps, of the frames that it tracked the other way, only those
//! behind the frame that it turns at and within reach of it (`num_maskmem` − 1 frames for their
//! memories, `max_object_pointers_in_encoder` − 1 for their pointers), as SAM 2 finds the
//! memories of a frame by their distance from it; its conditioning frames it keeps always.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::path::Path;

use columbina_pixels::Plane;
use serde::Deserialize;

use super::{any_floats, floats_named, taken};
use crate::error::InferError;
use crate::models::letterbox::resized;
use crate::models::{broken, nchw, sigmoid, Run};
use crate::tensor::Input;

/// The side of the square that the vision encoder is given a frame stretched to, and of the
/// masks of high resolution.
pub const SIDE: u32 = 1024;

/// The side of the masks of low resolution, which [`step`] gives.
pub const MASK: usize = 256;

/// The side of the grid of the frame's features.
pub const GRID: usize = 64;

/// The channels of the frame's features and of an object pointer.
pub const CHANNELS: usize = 256;

/// The channels of a token of the memory (of a block or of a pointer).
pub const MEMORY: usize = 64;

/// The logit of every pixel of the mask of an object that is not in the frame.
pub const NOT_SEEN: f32 = -10.0;

/// The labels of the decoder's points: a click that adds, one that takes away, the top left and
/// the bottom right corner of a box, and no click at all (SAM 2's prompt encoder's).
const ADDS: f32 = 1.0;
const TAKES_AWAY: f32 = 0.0;
const TOP_LEFT: f32 = 2.0;
const BOTTOM_RIGHT: f32 = 3.0;
const NO_CLICK: f32 = -1.0;

/// The means and deviations of `ImageNet`'s channels, which the frame is normalised by.
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const DEVIATION: [f32; 3] = [0.229, 0.224, 0.225];

/// The samples of the two features of high resolution: 32 channels of 256², 64 of 128².
const HIGH_0: usize = 32 * 256 * 256;
const HIGH_1: usize = 64 * 128 * 128;

/// The tokens of the frame's features, and their samples.
const TOKENS: usize = GRID * GRID;
const FEATURES: usize = CHANNELS * TOKENS;

/// The samples of a mask of low and of high resolution.
const LOW: usize = MASK * MASK;
const HIGH: usize = SIDE as usize * SIDE as usize;

/// The temperature of the sine encoding of a pointer's distance, as SAM 2's.
const TEMPERATURE: f32 = 10_000.0;

/// The geometry of the memory bank, as an export's `constants.json` gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// The memories at a frame (`num_maskmem`, 7): the conditioning frames' as one, and the
    /// latest frames tracked, one less than it.
    pub memories: usize,
    /// The most object pointers at a frame (`max_object_pointers_in_encoder`, 16).
    pub pointers: usize,
    /// The tokens that a pointer of 256 is split into (`tokens_per_pointer`, 4).
    pub tokens_per_pointer: usize,
    /// The tokens of a block of memory (`spatial_tokens_per_memory_block`: 512 of `EdgeTAM`,
    /// 4096 of SAM 2.1).
    pub tokens_per_memory: usize,
    /// Whether a pointer is given the sine encoding of its distance
    /// (`enable_temporal_pos_encoding_for_object_pointers`: of SAM 2.1, not of `EdgeTAM`).
    pub temporal_pointers: bool,
    /// The scale and the shift of a mask made a share for the memory encoder
    /// (`sigmoid_scale_for_mem_enc` 20, `sigmoid_bias_for_mem_enc` −10).
    pub sigmoid_scale: f32,
    pub sigmoid_bias: f32,
}

/// The keys of `constants.json` that the geometry is of (the others are left alone).
#[derive(Deserialize)]
struct Constants {
    num_maskmem: usize,
    max_object_pointers_in_encoder: usize,
    tokens_per_pointer: usize,
    spatial_tokens_per_memory_block: usize,
    enable_temporal_pos_encoding_for_object_pointers: bool,
    sigmoid_scale_for_mem_enc: f32,
    sigmoid_bias_for_mem_enc: f32,
}

impl Geometry {
    /// The geometry of the `constants.json` at `constants` (a data file of the model's entry,
    /// checked by the runtime before it is given).
    ///
    /// # Errors
    /// [`InferError::Io`] where it cannot be read; [`InferError::Corrupt`] where it is not as
    /// [`Geometry::parse`] takes it.
    pub fn read(constants: &Path) -> Result<Geometry, InferError> {
        Geometry::parse(&std::fs::read_to_string(constants)?)
    }

    /// The geometry of the text of a `constants.json`.
    ///
    /// # Errors
    /// [`InferError::Corrupt`] where it is not JSON, lacks a key of the geometry, or holds one
    /// that the loop cannot run: no memory, no pointer, no tokens of a block, or tokens of a
    /// pointer that do not split it into tokens of [`MEMORY`].
    pub fn parse(text: &str) -> Result<Geometry, InferError> {
        let corrupt = |reason: String| InferError::Corrupt(format!("constants.json ({reason})"));
        let constants: Constants =
            serde_json::from_str(text).map_err(|error| corrupt(error.to_string()))?;
        let geometry = Geometry {
            memories: constants.num_maskmem,
            pointers: constants.max_object_pointers_in_encoder,
            tokens_per_pointer: constants.tokens_per_pointer,
            tokens_per_memory: constants.spatial_tokens_per_memory_block,
            temporal_pointers: constants.enable_temporal_pos_encoding_for_object_pointers,
            sigmoid_scale: constants.sigmoid_scale_for_mem_enc,
            sigmoid_bias: constants.sigmoid_bias_for_mem_enc,
        };
        if geometry.memories == 0 || geometry.pointers == 0 {
            return Err(corrupt("no memory or no object pointer".to_owned()));
        }
        if geometry.tokens_per_memory == 0 {
            return Err(corrupt("no tokens of a block of memory".to_owned()));
        }
        if !geometry.splits_pointers() {
            return Err(corrupt(format!(
                "{} tokens of a pointer of {CHANNELS}",
                geometry.tokens_per_pointer
            )));
        }
        Ok(geometry)
    }

    /// Whether its tokens of a pointer split a pointer of [`CHANNELS`] into tokens of
    /// [`MEMORY`].
    fn splits_pointers(&self) -> bool {
        self.tokens_per_pointer * MEMORY == CHANNELS
    }
}

/// The four graphs of the predictor, each run on its inputs in the registry's order.
#[derive(Clone, Copy)]
pub struct Graphs<'a> {
    /// `vision_encoder`.
    pub vision: Run<'a>,
    /// `memory_attention`.
    pub attention: Run<'a>,
    /// `mask_decoder`.
    pub decoder: Run<'a>,
    /// `memory_encoder`.
    pub memory: Run<'a>,
}

/// What the vision encoder made of one frame, shared by its objects.
#[derive(Clone)]
pub struct Encoded {
    /// `high_res_0` `[1, 32, 256, 256]` and `high_res_1` `[1, 64, 128, 128]`, as it gave them.
    high: [Vec<f32>; 2],
    /// `image_embeddings` and `image_pe` laid out token first, `[4096, 1, 256]`, as the memory
    /// attention takes them.
    current: Vec<f32>,
    current_pe: Vec<f32>,
    /// `image_embeddings` `[1, 256, 64, 64]`, as it gave them: what the decoder is given of a
    /// conditioning frame and the memory encoder of every frame.
    embeddings: Vec<f32>,
}

impl fmt::Debug for Encoded {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Encoded")
            .field("embeddings", &self.embeddings.len())
            .finish_non_exhaustive()
    }
}

/// What the memory encoder made of one frame: its tokens and their positions, each laid out
/// token first, `[tokens][64]`.
#[derive(Clone)]
struct Block {
    features: Vec<f32>,
    positions: Vec<f32>,
}

/// A conditioning frame: its memory and the object's pointer there.
#[derive(Clone)]
struct Conditioning {
    block: Block,
    pointer: Vec<f32>,
}

/// What the tracker keeps of one object: its memory bank, kept by the host. The memories of
/// its conditioning frames stay as long as it does; of the frames tracked without clicks, the
/// latest `memories − 1` and the pointers of the latest `pointers − 1`.
#[derive(Clone)]
pub struct Track {
    id: String,
    conditioning: BTreeMap<i64, Conditioning>,
    /// The memories of the latest frames tracked, the latest last.
    recent: VecDeque<(i64, Block)>,
    /// The object pointers of the latest frames tracked, the latest last.
    pointers: VecDeque<(i64, Vec<f32>)>,
    /// The frame tracked last.
    last: Option<i64>,
    /// Whether the frames tracked go backward (each before the one tracked before it): known
    /// once two frames are tracked.
    backward: Option<bool>,
}

impl fmt::Debug for Track {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Track")
            .field("id", &self.id)
            .field("conditioning", &self.conditioning())
            .field("recent", &self.recent())
            .field("backward", &self.backward)
            .finish_non_exhaustive()
    }
}

impl Track {
    /// The track of the object `id`, with no memory.
    #[must_use]
    pub fn new(id: &str) -> Track {
        Track {
            id: id.to_owned(),
            conditioning: BTreeMap::new(),
            recent: VecDeque::new(),
            pointers: VecDeque::new(),
            last: None,
            backward: None,
        }
    }

    /// The object's id.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The conditioning frames whose memories it keeps, in order.
    #[must_use]
    pub fn conditioning(&self) -> Vec<i64> {
        self.conditioning.keys().copied().collect()
    }

    /// The frames tracked without clicks whose memories it keeps, the latest last.
    #[must_use]
    pub fn recent(&self) -> Vec<i64> {
        self.recent.iter().map(|(frame, _)| *frame).collect()
    }

    /// The frames tracked without clicks whose object pointers it keeps, the latest last.
    #[must_use]
    pub fn recent_pointers(&self) -> Vec<i64> {
        self.pointers.iter().map(|(frame, _)| *frame).collect()
    }

    /// The conditioning frame nearest `frame`, the earlier of two as near.
    fn nearest(&self, frame: i64) -> Option<i64> {
        self.conditioning
            .keys()
            .copied()
            .min_by_key(|&kept| (kept.abs_diff(frame), kept))
    }

    /// Whether `frame` is tracked backward: as the frames tracked go, or, before the way is
    /// known, where it lies before the conditioning frame nearest it.
    fn is_backward(&self, frame: i64) -> bool {
        self.backward
            .unwrap_or_else(|| self.nearest(frame).is_some_and(|near| frame < near))
    }

    /// Takes the way that `frame` lies from the frame tracked last. Where it turns from the way
    /// that the frames went, the frames tracked the other way are kept only where they lie
    /// behind `frame` the new way and within reach of it: `memories − 1` frames for their
    /// memories, `pointers − 1` for their pointers.
    fn turn(&mut self, frame: i64, geometry: &Geometry) {
        let Some(last) = self.last else {
            return;
        };
        if last == frame {
            return;
        }
        let backward = frame < last;
        if self.backward.is_some_and(|went| went != backward) {
            let behind = |kept: i64, reach: usize| {
                let lies_behind = if backward { kept > frame } else { kept < frame };
                lies_behind && kept.abs_diff(frame) < reach as u64
            };
            self.recent
                .retain(|(kept, _)| behind(*kept, geometry.memories));
            self.pointers
                .retain(|(kept, _)| behind(*kept, geometry.pointers));
        }
        self.backward = Some(backward);
    }

    /// The memory at a frame tracked without clicks, token first: every conditioning frame's
    /// block, then those of the latest frames tracked, the oldest first; and their positions.
    fn blocks(&self) -> (Vec<f32>, Vec<f32>) {
        let mut features = Vec::new();
        let mut positions = Vec::new();
        let kept = self.conditioning.values().map(|frame| &frame.block);
        for block in kept.chain(self.recent.iter().map(|(_, block)| block)) {
            features.extend_from_slice(&block.features);
            positions.extend_from_slice(&block.positions);
        }
        (features, positions)
    }

    /// The object pointers at `frame` and their distances from it, in frames: those of the
    /// conditioning frames behind it, the nearest first (of none behind it, that of the nearest
    /// conditioning frame), then those of the latest frames tracked, the latest first; at most
    /// `most` in all.
    fn pointers_at(&self, frame: i64, most: usize) -> Vec<(u64, &[f32])> {
        let backward = self.is_backward(frame);
        let behind = |kept: i64| {
            if backward {
                kept >= frame
            } else {
                kept <= frame
            }
        };
        let mut chosen: Vec<(u64, &[f32])> = self
            .conditioning
            .iter()
            .filter(|(kept, _)| behind(**kept))
            .map(|(kept, conditioning)| (kept.abs_diff(frame), conditioning.pointer.as_slice()))
            .collect();
        chosen.sort_by_key(|&(distance, _)| distance);
        if chosen.is_empty() {
            let nearest = self.nearest(frame).and_then(|near| {
                self.conditioning
                    .get(&near)
                    .map(|kept| (near.abs_diff(frame), kept.pointer.as_slice()))
            });
            chosen.extend(nearest);
        }
        chosen.extend(
            self.pointers
                .iter()
                .rev()
                .map(|(kept, pointer)| (kept.abs_diff(frame), pointer.as_slice())),
        );
        chosen.truncate(most);
        chosen
    }

    /// What the memory attention is given at `frame`, tracked without clicks.
    fn bank(&self, frame: i64, geometry: &Geometry) -> Result<Bank, InferError> {
        if !geometry.splits_pointers() {
            return Err(broken(format!(
                "the predictor's geometry splits a pointer of {CHANNELS} into {} tokens",
                geometry.tokens_per_pointer
            )));
        }
        let (memory, memory_pe) = self.blocks();
        let span = geometry.pointers.saturating_sub(1).max(1) as f32;
        let mut pointers = Vec::new();
        let mut pointers_pe = Vec::new();
        for (distance, pointer) in self.pointers_at(frame, geometry.pointers) {
            pointers.extend_from_slice(pointer);
            let position = if geometry.temporal_pointers {
                sine(distance as f32 / span, MEMORY)
            } else {
                vec![0.0; MEMORY]
            };
            for _ in 0..geometry.tokens_per_pointer {
                pointers_pe.extend_from_slice(&position);
            }
        }
        Ok(Bank {
            memory,
            memory_pe,
            pointers,
            pointers_pe,
        })
    }

    /// Keeps the memory and the object pointer of `frame`, tracked without clicks: the latest
    /// `memories − 1` memories and `pointers − 1` pointers stay, the older go.
    fn keep(&mut self, frame: i64, block: Block, pointer: Vec<f32>, geometry: &Geometry) {
        self.recent.retain(|(kept, _)| *kept != frame);
        self.pointers.retain(|(kept, _)| *kept != frame);
        self.recent.push_back((frame, block));
        self.pointers.push_back((frame, pointer));
        while self.recent.len() > geometry.memories.saturating_sub(1) {
            self.recent.pop_front();
        }
        while self.pointers.len() > geometry.pointers.saturating_sub(1) {
            self.pointers.pop_front();
        }
        self.last = Some(frame);
    }

    /// Keeps the memory and the object pointer of `frame`, clicked: a conditioning frame, no
    /// longer one of those tracked without clicks.
    fn condition(&mut self, frame: i64, block: Block, pointer: Vec<f32>) {
        self.recent.retain(|(kept, _)| *kept != frame);
        self.pointers.retain(|(kept, _)| *kept != frame);
        self.conditioning
            .insert(frame, Conditioning { block, pointer });
    }
}

/// What the memory attention is given of an object's memory, token first: the blocks and
/// their positions, the pointers and theirs.
struct Bank {
    memory: Vec<f32>,
    memory_pe: Vec<f32>,
    pointers: Vec<f32>,
    pointers_pe: Vec<f32>,
}

/// What the decoder is given of the clicks: x and y of each in the pixels of 1024, and its
/// label (1 adds, 0 takes away, 2 and 3 are the corners of a box, −1 is no click).
struct Prompt {
    points: Vec<f32>,
    labels: Vec<f32>,
}

impl Prompt {
    /// The clicks, points in shares of the frame.
    fn of(clicks: &[([f32; 2], bool)]) -> Prompt {
        let side = SIDE as f32;
        Prompt {
            points: clicks
                .iter()
                .flat_map(|&([x, y], _)| [x * side, y * side])
                .collect(),
            labels: clicks
                .iter()
                .map(|&(_, adds)| if adds { ADDS } else { TAKES_AWAY })
                .collect(),
        }
    }

    /// A box (x, y, width and height in shares of the frame), as SAM 2 gives one: its top left
    /// corner and its bottom right.
    fn of_box(rect: [f32; 4]) -> Prompt {
        let side = SIDE as f32;
        let [x, y, width, height] = rect;
        Prompt {
            points: vec![x * side, y * side, (x + width) * side, (y + height) * side],
            labels: vec![TOP_LEFT, BOTTOM_RIGHT],
        }
    }

    /// No click, as SAM 2 gives a frame tracked: one point at the corner labelled −1.
    fn none() -> Prompt {
        Prompt {
            points: vec![0.0, 0.0],
            labels: vec![NO_CLICK],
        }
    }
}

/// What the decoder gave of the mask of the highest predicted overlap.
struct Decoded {
    /// Its logits at 256².
    logits: Vec<f32>,
    /// Its logits at 1024².
    high: Vec<f32>,
    /// The object's pointer, 256.
    pointer: Vec<f32>,
    /// Whether the object is in the frame: its logit above 0.
    seen: bool,
}

/// What the vision encoder makes of `picture` (display sRGB 0..1, of any size): stretched to
/// [`SIDE`] × [`SIDE`], normalised as `ImageNet`'s, channels first.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// its outputs are not of the encoder's sizes.
pub fn encode(picture: &Plane<[f32; 3]>, graphs: &Graphs<'_>) -> Result<Encoded, InferError> {
    let image = resized(picture, SIDE, SIDE);
    let mut outputs = (graphs.vision)(vec![nchw(&image, MEAN, DEVIATION)])?;
    let what = "the vision encoder of the predictor";
    let high_0 = taken(&mut outputs, "high_res_0", 0, HIGH_0, what)?;
    let high_1 = taken(&mut outputs, "high_res_1", 1, HIGH_1, what)?;
    let embeddings = taken(&mut outputs, "image_embeddings", 2, FEATURES, what)?;
    let positions = taken(&mut outputs, "image_pe", 3, FEATURES, what)?;
    Ok(Encoded {
        high: [high_0, high_1],
        current: token_first(&embeddings, CHANNELS, TOKENS),
        current_pe: token_first(&positions, CHANNELS, TOKENS),
        embeddings,
    })
}

/// The mask of `track`'s object at `frame`, and whether the object is in the frame there: of
/// its clicks there (points in shares, `true` adds and `false` takes away) where it has some,
/// a conditioning frame; else of its memory. The mask is the 256² logits of the one of the
/// highest predicted overlap, [`NOT_SEEN`] everywhere where the object is not in the frame
/// (its logit not above 0). The memory of the frame is made and kept. A track with no
/// conditioning frame is not seen anywhere and runs nothing.
///
/// # Errors
/// What a run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where its
/// outputs are not of the graphs' sizes, or where `geometry` does not split a pointer into
/// tokens of [`MEMORY`].
pub fn step(
    encoded: &Encoded,
    track: &mut Track,
    frame: i64,
    clicks: &[([f32; 2], bool)],
    graphs: &Graphs<'_>,
    geometry: &Geometry,
) -> Result<(Vec<f32>, bool), InferError> {
    if clicks.is_empty() {
        tracked(encoded, track, frame, graphs, geometry)
    } else {
        prompted(encoded, track, frame, Prompt::of(clicks), graphs, geometry)
    }
}

/// As [`step`] of a frame whose object is given by a box instead of clicks (x, y, width and
/// height in shares, as the box of Smart Reframe's Reference Point is given): a conditioning
/// frame, the box given to the decoder as SAM 2 gives one, its top left corner labelled 2 and
/// its bottom right labelled 3.
///
/// # Errors
/// As [`step`].
pub fn step_box(
    encoded: &Encoded,
    track: &mut Track,
    frame: i64,
    rect: [f32; 4],
    graphs: &Graphs<'_>,
    geometry: &Geometry,
) -> Result<(Vec<f32>, bool), InferError> {
    prompted(
        encoded,
        track,
        frame,
        Prompt::of_box(rect),
        graphs,
        geometry,
    )
}

/// The sine encoding of a position, as SAM 2 encodes the distance of an object pointer: of
/// `dims` values, the sines of `position / T^(2 ⌊i / 2⌋ / (dims / 2))` for i below `dims / 2`,
/// then their cosines, T being 10 000.
#[must_use]
pub fn sine(position: f32, dims: usize) -> Vec<f32> {
    let half = dims / 2;
    let angles: Vec<f32> = (0..half)
        .map(|index| position / TEMPERATURE.powf((2 * (index / 2)) as f32 / half as f32))
        .collect();
    angles
        .iter()
        .copied()
        .map(f32::sin)
        .chain(angles.iter().copied().map(f32::cos))
        .collect()
}

/// A frame with clicks or a box: decoded of its features as they are and the prompt, its memory
/// made of its mask made 0 and 1, kept as a conditioning frame.
fn prompted(
    encoded: &Encoded,
    track: &mut Track,
    frame: i64,
    prompt: Prompt,
    graphs: &Graphs<'_>,
    geometry: &Geometry,
) -> Result<(Vec<f32>, bool), InferError> {
    let decoded = decode(graphs, encoded.embeddings.clone(), encoded, prompt)?;
    let mask = for_memory(&decoded, true, geometry);
    let block = remember(graphs, encoded, mask, geometry)?;
    let Decoded {
        logits,
        pointer,
        seen,
        ..
    } = decoded;
    track.condition(frame, block, pointer);
    Ok(answer(logits, seen))
}

/// A frame without clicks: its features conditioned on the track's memory and decoded with no
/// click, its memory made of its mask's shares, kept as the latest frame tracked.
fn tracked(
    encoded: &Encoded,
    track: &mut Track,
    frame: i64,
    graphs: &Graphs<'_>,
    geometry: &Geometry,
) -> Result<(Vec<f32>, bool), InferError> {
    if track.conditioning.is_empty() {
        return Ok(unseen());
    }
    track.turn(frame, geometry);
    let bank = track.bank(frame, geometry)?;
    let conditioned = attend(graphs, encoded, bank)?;
    let decoded = decode(graphs, conditioned, encoded, Prompt::none())?;
    let mask = for_memory(&decoded, false, geometry);
    let block = remember(graphs, encoded, mask, geometry)?;
    let Decoded {
        logits,
        pointer,
        seen,
        ..
    } = decoded;
    track.keep(frame, block, pointer, geometry);
    Ok(answer(logits, seen))
}

/// The frame's features conditioned on `bank` by the memory attention, `[1, 256, 64, 64]`.
fn attend(graphs: &Graphs<'_>, encoded: &Encoded, bank: Bank) -> Result<Vec<f32>, InferError> {
    let tokens = bank.memory.len() / MEMORY;
    let pointers = bank.pointers.len() / MEMORY;
    let inputs = vec![
        Input::F32 {
            shape: vec![TOKENS, 1, CHANNELS],
            data: encoded.current.clone(),
        },
        Input::F32 {
            shape: vec![TOKENS, 1, CHANNELS],
            data: encoded.current_pe.clone(),
        },
        Input::F32 {
            shape: vec![tokens, 1, MEMORY],
            data: bank.memory,
        },
        Input::F32 {
            shape: vec![tokens, 1, MEMORY],
            data: bank.memory_pe,
        },
        Input::F32 {
            shape: vec![pointers, 1, MEMORY],
            data: bank.pointers,
        },
        Input::F32 {
            shape: vec![pointers, 1, MEMORY],
            data: bank.pointers_pe,
        },
    ];
    let mut outputs = (graphs.attention)(inputs)?;
    taken(
        &mut outputs,
        "conditioned",
        0,
        FEATURES,
        "the memory attention of the predictor",
    )
}

/// The mask of the highest predicted overlap that the decoder gives of `features` (the
/// frame's, as they are or conditioned) and `prompt`, with the object's pointer and whether it
/// is in the frame.
fn decode(
    graphs: &Graphs<'_>,
    features: Vec<f32>,
    encoded: &Encoded,
    prompt: Prompt,
) -> Result<Decoded, InferError> {
    let what = "the mask decoder of the predictor";
    let count = prompt.labels.len();
    let inputs = vec![
        Input::F32 {
            shape: vec![1, CHANNELS, GRID, GRID],
            data: features,
        },
        Input::F32 {
            shape: vec![1, 32, 256, 256],
            data: encoded.high[0].clone(),
        },
        Input::F32 {
            shape: vec![1, 64, 128, 128],
            data: encoded.high[1].clone(),
        },
        Input::F32 {
            shape: vec![1, 1, count, 2],
            data: prompt.points,
        },
        Input::F32 {
            shape: vec![1, 1, count],
            data: prompt.labels,
        },
    ];
    let mut outputs = (graphs.decoder)(inputs)?;
    let overlaps = any_floats(&outputs, "iou_scores", 2, what)?;
    let masks = overlaps.len();
    if masks == 0 {
        return Err(broken(format!("{what}: no mask")));
    }
    let best = highest(overlaps);
    let score = floats_named(&outputs, "object_score_logits", 4, 1, what)?[0];
    let low = taken(&mut outputs, "pred_masks", 0, masks * LOW, what)?;
    let high = taken(&mut outputs, "high_res_masks", 1, masks * HIGH, what)?;
    let pointer = taken(&mut outputs, "object_pointer", 3, CHANNELS, what)?;
    Ok(Decoded {
        logits: low[best * LOW..(best + 1) * LOW].to_vec(),
        high: high[best * HIGH..(best + 1) * HIGH].to_vec(),
        pointer,
        seen: score > 0.0,
    })
}

/// The place of the highest of `values`, the first of the highest (0 where none is above any).
fn highest(values: &[f32]) -> usize {
    let mut best = (0, f32::NEG_INFINITY);
    for (index, &value) in values.iter().enumerate() {
        if value > best.1 {
            best = (index, value);
        }
    }
    best.0
}

/// What the memory encoder is given of a decoded mask, `[1, 1, 1024, 1024]`: each logit made a
/// share (1 above 0 and 0 elsewhere where `binary`, the logistic of it where not), scaled and
/// shifted as `geometry` says; the shift alone where the object is not in the frame, its mask
/// empty.
fn for_memory(decoded: &Decoded, binary: bool, geometry: &Geometry) -> Vec<f32> {
    let (scale, bias) = (geometry.sigmoid_scale, geometry.sigmoid_bias);
    if !decoded.seen {
        return vec![bias; HIGH];
    }
    decoded
        .high
        .iter()
        .map(|&logit| {
            let share = if binary {
                f32::from(logit > 0.0)
            } else {
                sigmoid(logit)
            };
            share * scale + bias
        })
        .collect()
}

/// The memory of a frame: its features as they are and `mask` (of [`for_memory`]) through the
/// memory encoder, its tokens and their positions laid out token first.
fn remember(
    graphs: &Graphs<'_>,
    encoded: &Encoded,
    mask: Vec<f32>,
    geometry: &Geometry,
) -> Result<Block, InferError> {
    let what = "the memory encoder of the predictor";
    let side = SIDE as usize;
    let inputs = vec![
        Input::F32 {
            shape: vec![1, CHANNELS, GRID, GRID],
            data: encoded.embeddings.clone(),
        },
        Input::F32 {
            shape: vec![1, 1, side, side],
            data: mask,
        },
    ];
    let mut outputs = (graphs.memory)(inputs)?;
    let tokens = geometry.tokens_per_memory;
    let features = taken(&mut outputs, "memory", 0, MEMORY * tokens, what)?;
    let positions = taken(&mut outputs, "memory_pe", 1, MEMORY * tokens, what)?;
    Ok(Block {
        features: token_first(&features, MEMORY, tokens),
        positions: token_first(&positions, MEMORY, tokens),
    })
}

/// Samples laid out `[channels][tokens]` laid out `[tokens][channels]`.
fn token_first(values: &[f32], channels: usize, tokens: usize) -> Vec<f32> {
    let mut laid = vec![0.0; channels * tokens];
    for channel in 0..channels {
        for token in 0..tokens {
            laid[token * channels + channel] = values[channel * tokens + token];
        }
    }
    laid
}

/// The answer of a step: the logits, or [`NOT_SEEN`] everywhere where the object is not in the
/// frame.
fn answer(logits: Vec<f32>, seen: bool) -> (Vec<f32>, bool) {
    if seen {
        (logits, true)
    } else {
        unseen()
    }
}

/// The answer of a step whose object is not in the frame.
fn unseen() -> (Vec<f32>, bool) {
    (vec![NOT_SEEN; LOW], false)
}
