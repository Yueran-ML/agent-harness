//! The flows between two pictures read back from the card (video spec §16.1), as Object Removal
//! reads them: the pictures are of a smooth texture of grey, the second the first moved, so that
//! the flows that should be found are known. Without an adapter the tests are skipped, unless
//! `COLUMBINA_REQUIRE_GPU` is 1.
//!
//! Bounds (guesses until run):
//!
//! | what | bound |
//! |---|---|
//! | the mean distance of the flows read within the pictures from the move, in pixels | 0.35 |

use std::sync::Arc;

use columbina_compose::flow::{read_flows, FlowReader};
use columbina_compose::{gpu_for_tests, ColorRange, YuvMatrix};
use columbina_media::{Alpha, NativePicture, PictureFormat};

const WIDTH: u32 = 256;
const HEIGHT: u32 = 192;

/// How far from the edges the texels that are held to the move lie, at least, in pixels: what
/// comes in from beyond an edge is in neither picture.
const INSIDE: f32 = 24.0;

/// How far the mean flow read may be from the move (see the table at the top).
const CLOSE: f32 = 0.35;

/// A number from -1 to 1 for the corner `(i, j)` of the cells of noise `seed`, the same each
/// time.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "corners of cells of a few pixels, and the bits of a hash"
)]
fn corner(i: f64, j: f64, seed: u64) -> f64 {
    let mut hash = (i as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (j as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ seed.wrapping_mul(0x1656_67B1_9E37_79F9);
    hash ^= hash >> 31;
    hash = hash.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    hash ^= hash >> 29;
    (hash >> 11) as f64 / (1_u64 << 53) as f64 * 2.0 - 1.0
}

/// Noise `seed` at `(x, y)`, in cells: the numbers of the corners of the cell about it, read
/// between them by smoothstep, from -1 to 1.
fn noise(x: f64, y: f64, seed: u64) -> f64 {
    let (left, up) = (x.floor(), y.floor());
    let smooth = |t: f64| t * t * (3.0 - 2.0 * t);
    let (across, down) = (smooth(x - left), smooth(y - up));
    let top = corner(left, up, seed) * (1.0 - across) + corner(left + 1.0, up, seed) * across;
    let bottom =
        corner(left, up + 1.0, seed) * (1.0 - across) + corner(left + 1.0, up + 1.0, seed) * across;
    top * (1.0 - down) + bottom * down
}

/// The texture at `(x, y)`, in pixels: grey of noise in cells of 32, 16 and 8 pixels, the larger
/// the stronger.
fn texture(x: f64, y: f64) -> f64 {
    let octaves = [(32.0, 0.18, 1), (16.0, 0.10, 2), (8.0, 0.05, 3)];
    0.5 + octaves
        .into_iter()
        .map(|(cell, strength, seed)| strength * noise(x / cell, y / cell, seed))
        .sum::<f64>()
}

/// An opaque picture of R'G'B'A of 16 bits of `width` × `height`: the texture moved `by` pixels
/// across and down.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "words from 0 to 65535"
)]
fn picture(width: u32, height: u32, by: (f64, f64)) -> Arc<NativePicture> {
    let mut luma = Vec::with_capacity((width * height * 8) as usize);
    for y in 0..height {
        for x in 0..width {
            let grey = texture(f64::from(x) - by.0, f64::from(y) - by.1);
            let word = (grey.clamp(0.0, 1.0) * 65535.0).round() as u16;
            for value in [word, word, word, u16::MAX] {
                luma.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    Arc::new(NativePicture {
        frame: 0,
        width,
        height,
        format: PictureFormat::Rgba64,
        bits: 16,
        matrix: YuvMatrix::Bt709,
        range: ColorRange::Full,
        chroma_location: 0,
        alpha: Alpha::Opaque,
        luma,
        chroma: Vec::new(),
        luma_stride: width as usize * PictureFormat::Rgba64.pixel_bytes(),
        chroma_stride: 0,
        ..NativePicture::default()
    })
}

#[test]
#[allow(
    clippy::cast_precision_loss,
    reason = "places of texels and counts of them made floats"
)]
fn the_flows_read_back_of_a_picture_moved_are_that_move_forward_and_its_opposite_backward() {
    let Some(gpu) = gpu_for_tests() else { return };
    let first = picture(WIDTH, HEIGHT, (0.0, 0.0));
    let second = picture(WIDTH, HEIGHT, (3.0, 2.0));
    let mut reader = FlowReader::new(&gpu).expect("the passes of flows are made");
    let flows = reader
        .read(&gpu, &first, &second)
        .expect("flows are read back");
    assert_eq!((flows.width, flows.height, flows.scale), (WIDTH, HEIGHT, 1));
    assert_eq!(flows.picture, (WIDTH, HEIGHT));
    assert_eq!(flows.forward.len(), (WIDTH * HEIGHT) as usize);
    let mut forward_off = 0.0_f32;
    let mut backward_off = 0.0_f32;
    let mut counted = 0.0_f32;
    for y in 0..flows.height {
        for x in 0..flows.width {
            let place = (x as f32 + 0.5, y as f32 + 0.5);
            let inside = place.0 >= INSIDE
                && place.1 >= INSIDE
                && place.0 <= WIDTH as f32 - INSIDE
                && place.1 <= HEIGHT as f32 - INSIDE;
            if !inside {
                continue;
            }
            let at = (y * flows.width + x) as usize;
            let [fx, fy] = flows.forward[at];
            let [bx, by] = flows.backward[at];
            forward_off += (fx - 3.0).hypot(fy - 2.0);
            backward_off += (bx + 3.0).hypot(by + 2.0);
            counted += 1.0;
        }
    }
    assert!(counted > 0.0);
    assert!(
        forward_off / counted <= CLOSE,
        "forward is {} off",
        forward_off / counted
    );
    assert!(
        backward_off / counted <= CLOSE,
        "backward is {} off",
        backward_off / counted
    );
    // A second pair read by the same reader, of the same size, its passes made once.
    let again = reader.read(&gpu, &second, &first).expect("read again");
    let middle = ((HEIGHT / 2) * WIDTH + WIDTH / 2) as usize;
    assert!((again.forward[middle][0] + 3.0).abs() < 1.0);
    assert_eq!(gpu.uncaught_errors().0, 0);
}

#[test]
fn pictures_that_are_not_laid_out_alike_have_no_flows_between_them() {
    let Some(gpu) = gpu_for_tests() else { return };
    let large = picture(WIDTH, HEIGHT, (0.0, 0.0));
    let small = picture(WIDTH / 2, HEIGHT / 2, (0.0, 0.0));
    assert_eq!(read_flows(&gpu, &large, &small), None);
    // Of a picture more than twice 2K across, a texel of the finest level is four pixels.
    let wide = picture(2 * 2048 + 64, 64, (0.0, 0.0));
    let flows = read_flows(&gpu, &wide, &wide).expect("flows of a picture of more than 2K");
    assert_eq!(flows.scale, 4);
    assert_eq!(flows.width, (2 * 2048 + 64_u32).div_ceil(4));
}
