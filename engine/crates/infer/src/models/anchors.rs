//! The anchors of `MediaPipe`'s single-shot detectors (what its `SsdAnchorsCalculator` makes of
//! the options of the graph of each detector), and the boxes that a detector's regressors and
//! scores give about them (its `TensorsToDetectionsCalculator`, with the output order reversed:
//! x before y, width before height).

use super::{sigmoid, Detection};

/// One anchor: its centre in the detector's square (0..1) and its size (1 where the size is
/// fixed).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The options that the anchors of a detector are made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// The side of the detector's square input, in pixels.
    pub size: u32,
    /// The stride of each layer, in pixels; layers of one stride share their cells.
    pub strides: &'static [u32],
    pub min_scale: f32,
    pub max_scale: f32,
    /// Where the centre of an anchor lies in its cell, in cells.
    pub offset: f32,
    /// The aspect of each anchor of a layer.
    pub aspects: &'static [f32],
    /// The aspect of one more anchor of each layer, of a scale between its own and the next
    /// layer's; none where 0.
    pub interpolated: f32,
    /// Whether every anchor is of size 1.
    pub fixed: bool,
}

/// `BlazeFace` of full range: one layer of stride 4 on 192 pixels, one anchor a cell
/// (48 × 48 = 2304).
pub const FACE: Options = Options {
    size: 192,
    strides: &[4],
    min_scale: 0.148_437_5,
    max_scale: 0.75,
    offset: 0.5,
    aspects: &[1.0],
    interpolated: 0.0,
    fixed: true,
};

/// The pose detector: five layers of strides 8, 16, 32, 32 and 32 on 224 pixels, two anchors a
/// cell of each layer (one interpolated, which `MediaPipe` adds unless told not to):
/// 28 × 28 × 2 + 14 × 14 × 2 + 7 × 7 × 6 = 2254.
pub const POSE: Options = Options {
    size: 224,
    strides: &[8, 16, 32, 32, 32],
    min_scale: 0.148_437_5,
    max_scale: 0.75,
    offset: 0.5,
    aspects: &[1.0],
    interpolated: 1.0,
    fixed: true,
};

/// Logits are clipped to this before they are made scores.
const CLIP: f32 = 100.0;

/// The scale of the anchors of layer `layer`: between the least and the most, by the layer's
/// place among them; their middle where there is one layer.
fn layer_scale(options: &Options, layer: usize) -> f32 {
    let count = options.strides.len();
    if count == 1 {
        return f32::midpoint(options.min_scale, options.max_scale);
    }
    options.min_scale + (options.max_scale - options.min_scale) * layer as f32 / (count - 1) as f32
}

/// The width and the height of an anchor of `scale` and `aspect`.
fn sized(scale: f32, aspect: f32) -> [f32; 2] {
    let root = aspect.sqrt();
    [scale * root, scale / root]
}

/// The anchors of `options`, in the order of the detector's outputs: the layers of one stride
/// together, then their cells row by row, then each anchor of a cell.
#[must_use]
pub fn anchors(options: &Options) -> Vec<Anchor> {
    let strides = options.strides;
    let mut anchors = Vec::new();
    let mut layer = 0;
    while layer < strides.len() {
        let stride = strides[layer];
        // The sizes of the anchors of a cell: of each layer of this stride in turn.
        let mut sizes: Vec<[f32; 2]> = Vec::new();
        let mut last = layer;
        while last < strides.len() && strides[last] == stride {
            let scale = layer_scale(options, last);
            for &aspect in options.aspects {
                sizes.push(sized(scale, aspect));
            }
            if options.interpolated > 0.0 {
                let next = if last + 1 == strides.len() {
                    1.0
                } else {
                    layer_scale(options, last + 1)
                };
                sizes.push(sized((scale * next).sqrt(), options.interpolated));
            }
            last += 1;
        }
        let cells = options.size.div_ceil(stride.max(1));
        for row in 0..cells {
            for column in 0..cells {
                let x = (column as f32 + options.offset) / cells as f32;
                let y = (row as f32 + options.offset) / cells as f32;
                for size in &sizes {
                    let [width, height] = if options.fixed { [1.0, 1.0] } else { *size };
                    anchors.push(Anchor {
                        x,
                        y,
                        width,
                        height,
                    });
                }
            }
        }
        layer = last;
    }
    anchors
}

/// What a detector's outputs are decoded with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decoding {
    /// The side of the square input in pixels, which is the scale of x, y, width and height.
    pub size: f32,
    /// The least score of a box kept.
    pub threshold: f32,
}

/// The boxes of a detector in the pixels of its square: of each anchor whose score
/// (`sigmoid` of its logit in `scores`, clipped to ±100) is at least the threshold, the box and
/// the `N` points of its row of `regressors` (x, y, width and height of the box, then x and y
/// of each point: offsets from the anchor's centre in pixels, the sizes in pixels, each times
/// the anchor's size). Nothing where the outputs are too short for the anchors.
#[must_use]
pub fn decoded<const N: usize>(
    regressors: &[f32],
    scores: &[f32],
    anchors: &[Anchor],
    decoding: Decoding,
) -> Vec<Detection<N>> {
    let count = anchors.len();
    if count == 0 || scores.len() < count {
        return Vec::new();
    }
    let coords = regressors.len() / count;
    if coords < 4 + 2 * N {
        return Vec::new();
    }
    let size = decoding.size;
    let mut found = Vec::new();
    for ((anchor, row), &logit) in anchors
        .iter()
        .zip(regressors.chunks_exact(coords))
        .zip(scores)
    {
        let score = sigmoid(logit.clamp(-CLIP, CLIP));
        if score < decoding.threshold {
            continue;
        }
        let (centre_x, centre_y) = (anchor.x * size, anchor.y * size);
        let x = row[0] * anchor.width + centre_x;
        let y = row[1] * anchor.height + centre_y;
        let width = row[2] * anchor.width;
        let height = row[3] * anchor.height;
        let mut points = [[0.0; 2]; N];
        for (k, point) in points.iter_mut().enumerate() {
            *point = [
                row[4 + 2 * k] * anchor.width + centre_x,
                row[5 + 2 * k] * anchor.height + centre_y,
            ];
        }
        found.push(Detection {
            rect: [x - width / 2.0, y - height / 2.0, width, height],
            score,
            points,
        });
    }
    found
}
