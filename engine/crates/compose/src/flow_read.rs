//! The flows between two pictures read back from the card (video spec §16.1), for Object
//! Removal, which carries the pixels of the frames about a hole along them on the processor.
//!
//! They are the flows that a layer retimed by Optical Flow is moved along (the parent module):
//! found by the same passes of Dense Inverse Search on the same pyramid of the two pictures' luma,
//! but into a texture of their own, which is copied back into memory, so that nothing of the
//! flows that the compositor keeps for its layers changes, or is kept for these. A [`FlowReader`]
//! makes the pipelines of the passes once (they take a while) and reads pair after pair;
//! [`read_flows`] reads one pair by a reader of its own.
//!
//! What comes back is of the finest level of the pyramid ([`FlowField`]), at each of its texels
//! how far a point of the first picture moves to be in the second, and a point of the second to
//! be in the first, in pixels of the pictures as they are stored; [`FlowField::upright`] lays
//! them over a grid of the upright picture, turned and mirrored as the picture is shown.

use clavilux_media::clavilux_raw::Developer;
use clavilux_media::photo::float_of_half;
use clavilux_media::{NativePicture, PictureFormat};

use super::{levels, Card, Pictures, FORMAT};
use crate::color::YuvCoding;
use crate::compose::wait_mapped;
use crate::geometry::quarter_turns;
use crate::gpu::Gpu;
use crate::yuv;

/// The bytes of a texel of the flows: four half floats.
const TEXEL_BYTES: u32 = 8;

/// The flows between two pictures of one size, read back from the card.
#[derive(Clone, Debug, PartialEq)]
pub struct FlowField {
    /// The texels across and down: those of the finest level of the pyramid of the pictures.
    pub width: u32,
    pub height: u32,
    /// How many pixels of the pictures a texel is, across and down.
    pub scale: u16,
    /// The width and height of the pictures in pixels, as they are stored.
    pub picture: (u32, u32),
    /// At each texel, row after row: how far a point of the first picture moves to be in the
    /// second, in pixels of the pictures.
    pub forward: Vec<[f32; 2]>,
    /// And how far a point of the second moves to be in the first.
    pub backward: Vec<[f32; 2]>,
}

impl FlowField {
    /// The flows at `place`, in pixels of the pictures as they are stored from their top left
    /// corner: forward and backward, `[fx, fy, bx, by]`, read between the four texels about it,
    /// those at the edges held, as `flow_between.wgsl` reads them.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "places of texels, far within 2^24, held within the texels"
    )]
    pub fn at(&self, place: [f32; 2]) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [0.0; 4];
        }
        let scale = f32::from(self.scale.max(1));
        let most = [(self.width - 1) as f32, (self.height - 1) as f32];
        let texel = [
            (place[0] / scale - 0.5).clamp(0.0, most[0]),
            (place[1] / scale - 0.5).clamp(0.0, most[1]),
        ];
        let low = texel.map(f32::floor);
        let blend = [texel[0] - low[0], texel[1] - low[1]];
        let (x0, y0) = (low[0] as u32, low[1] as u32);
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let read = |x: u32, y: u32| {
            let at = y as usize * self.width as usize + x as usize;
            let (forward, backward) = (self.forward[at], self.backward[at]);
            [forward[0], forward[1], backward[0], backward[1]]
        };
        let mix =
            |a: [f32; 4], b: [f32; 4], t: f32| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        let top = mix(read(x0, y0), read(x1, y0), blend[0]);
        let bottom = mix(read(x0, y1), read(x1, y1), blend[0]);
        mix(top, bottom, blend[1])
    }

    /// The flows over a grid of `grid` cells laid over the upright picture, the pictures being
    /// turned `rotation` degrees clockwise to be shown, and mirrored left to right before where
    /// `mirrored` is (as the media's facts say, and as `flow_between.wgsl` turns them): forward and
    /// backward at the centre of each cell, row after row, as moves in cells of the grid.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "places of cells and pixels, far within 2^24"
    )]
    pub fn upright(
        &self,
        rotation: i16,
        mirrored: bool,
        grid: (u32, u32),
    ) -> (Vec<[f32; 2]>, Vec<[f32; 2]>) {
        let turns = quarter_turns(rotation);
        let (width, height) = (grid.0 as f32, grid.1 as f32);
        let picture = (self.picture.0.max(1) as f32, self.picture.1.max(1) as f32);
        let count = grid.0 as usize * grid.1 as usize;
        let mut forward = Vec::with_capacity(count);
        let mut backward = Vec::with_capacity(count);
        for y in 0..grid.1 {
            for x in 0..grid.0 {
                let shown = [(x as f32 + 0.5) / width, (y as f32 + 0.5) / height];
                let stored = stored_of(shown, turns, mirrored);
                let [fx, fy, bx, by] = self.at([stored[0] * picture.0, stored[1] * picture.1]);
                let moved = |by: [f32; 2]| {
                    let share = shown_move([by[0] / picture.0, by[1] / picture.1], turns, mirrored);
                    [share[0] * width, share[1] * height]
                };
                forward.push(moved([fx, fy]));
                backward.push(moved([bx, by]));
            }
        }
        (forward, backward)
    }
}

/// Where `shown`, a place in the pictures as they are shown (shares from 0 to 1 across and
/// down), is in the pictures as they are stored, in shares: turned back by `turns` quarter turns
/// clockwise, then mirrored back where `mirrored` (`flow_stored` of `flow_between.wgsl`).
fn stored_of(shown: [f32; 2], turns: u32, mirrored: bool) -> [f32; 2] {
    let [x, y] = shown;
    let mut stored = match turns & 3 {
        1 => [y, 1.0 - x],
        2 => [1.0 - x, 1.0 - y],
        3 => [1.0 - y, x],
        _ => [x, y],
    };
    if mirrored {
        stored[0] = 1.0 - stored[0];
    }
    stored
}

/// A move `share` in the pictures as they are stored, in shares of them, as a move in the
/// pictures as they are shown: mirrored where `mirrored`, then turned by `turns` quarter turns
/// clockwise (`flow_shown_move` of `flow_between.wgsl`).
fn shown_move(share: [f32; 2], turns: u32, mirrored: bool) -> [f32; 2] {
    let [mut x, y] = share;
    if mirrored {
        x = -x;
    }
    match turns & 3 {
        1 => [-y, x],
        2 => [-x, -y],
        3 => [y, -x],
        _ => [x, y],
    }
}

/// What reads the flows between pairs of pictures back from one card: the pipelines of the passes
/// made once, and what develops pictures of camera raw on it.
pub struct FlowReader {
    card: Card,
    developer: Option<Developer>,
    /// How many pairs it has read: the clock by which what the passes work in is kept.
    reads: u64,
}

impl std::fmt::Debug for FlowReader {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FlowReader")
            .field("reads", &self.reads)
            .finish_non_exhaustive()
    }
}

impl FlowReader {
    /// A reader of flows on `gpu`, its passes made (each on a thread of its own: FXC takes a while
    /// over each).
    ///
    /// # Errors
    /// The shader or a pipeline of the passes cannot be made, as where the card does not take it.
    pub fn new(gpu: &Gpu) -> Result<FlowReader, String> {
        Ok(FlowReader {
            card: Card::new(gpu)?,
            developer: None,
            reads: 0,
        })
    }

    /// The flows between `first` and `second`, two pictures laid out alike (of one size, sampling,
    /// depth and alpha), on `gpu`, the card that the reader was made on: their planes put on the
    /// card (a mosaic of camera raw developed there), the flows found as a layer's are, copied back
    /// and waited for. None where the two are not laid out alike or cannot be put on the card, or
    /// where the card cannot hold what the passes work in or does not give the flows back.
    pub fn read(
        &mut self,
        gpu: &Gpu,
        first: &NativePicture,
        second: &NativePicture,
    ) -> Option<FlowField> {
        self.read_checked(gpu, first, second).ok().flatten()
    }

    /// Like `read`, distinguishing device, upload and readback errors from unequal layouts.
    ///
    /// # Errors
    /// Returns the device or readback failure, including a lost device.
    pub fn read_checked(
        &mut self,
        gpu: &Gpu,
        first: &NativePicture,
        second: &NativePicture,
    ) -> Result<Option<FlowField>, String> {
        if let Some(error) = gpu.lost_reason() {
            return Err(error);
        }
        let layout = yuv::check(first)?;
        if yuv::check(second)? != layout {
            return Ok(None);
        }
        let most = gpu.device().limits().max_texture_dimension_2d;
        if first.width > most || first.height > most {
            return Err(format!("optical flow texture exceeds device limit {most}"));
        }
        let texel = layout.texel(gpu.has_sixteen_norm());
        let one = self
            .planes_of(gpu, layout, texel, first)
            .ok_or("first optical flow upload failed")?;
        let other = self
            .planes_of(gpu, layout, texel, second)
            .ok_or("second optical flow upload failed")?;
        let decoded = yuv::picture_params([0.0; 4], layout, texel, YuvCoding::of_native(first), 0);
        let size = (first.width, first.height);
        let (scale, pyramid) = levels(size.0, size.1);
        let finest = (pyramid[0].width, pyramid[0].height);
        let device = gpu.device();
        let texture = read_texture(device, finest);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.reads += 1;
        let pictures = Pictures {
            first: &one.luma,
            second: &other.luma,
            texel,
            size,
            decoded: &decoded,
        };
        let job = self
            .card
            .job(gpu, &pictures, self.reads, &view, self.reads)
            .ok_or("cannot prepare optical flow job")?;
        let row = (finest.0 * TEXEL_BYTES).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("clavilux flows read back"),
            size: u64::from(row) * u64::from(finest.1),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("clavilux flows read back"),
        });
        self.card.encode(&mut encoder, std::slice::from_ref(&job));
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(finest.1),
                },
            },
            texture.size(),
        );
        gpu.queue().submit([encoder.finish()]);
        self.card.forget(self.reads);
        wait_mapped(gpu, &[&buffer]).map_err(|error| error.to_string())?;
        let field = {
            let mapped = buffer
                .slice(..)
                .get_mapped_range()
                .map_err(|e| e.to_string())?;
            field_of(&mapped, row as usize, finest, scale, size)
        };
        buffer.unmap();
        Ok(Some(field))
    }

    /// Planes of `layout` read as `texel`s, with `picture` in them: its planes uploaded, or its
    /// mosaic developed into them. None where it cannot be put there.
    fn planes_of(
        &mut self,
        gpu: &Gpu,
        layout: yuv::Layout,
        texel: yuv::Texel,
        picture: &NativePicture,
    ) -> Option<yuv::PlaneTextures> {
        let device = gpu.device();
        let textures = yuv::plane_textures(
            device,
            picture.width,
            picture.height,
            layout.format,
            layout.alpha_plane(),
            texel,
        );
        let put = if picture.format == PictureFormat::Mosaic {
            let developer = self.developer.get_or_insert_with(|| Developer::new(device));
            yuv::develop_into(device, gpu.queue(), developer, &textures, picture)
        } else {
            yuv::upload(gpu.queue(), &textures, picture)
        };
        put.ok().map(|()| textures)
    }
}

/// The flows between `first` and `second` on `gpu` (video spec §16.1), as [`FlowReader::read`]
/// reads them, by a reader made for them alone: a caller that reads many pairs keeps a
/// [`FlowReader`], whose passes are made once.
#[must_use]
pub fn read_flows(gpu: &Gpu, first: &NativePicture, second: &NativePicture) -> Option<FlowField> {
    FlowReader::new(gpu).ok()?.read(gpu, first, second)
}

/// A texture of flows of `size` that the passes write and that can be copied back.
fn read_texture(device: &wgpu::Device, size: (u32, u32)) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("clavilux flows read back"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// The flows of `finest` texels copied back into `mapped`, `row` bytes from a row to the next:
/// each texel's four half floats, forward in the first two and backward in the last two; a value
/// that is not a number is taken as no move.
fn field_of(
    mapped: &[u8],
    row: usize,
    finest: (u32, u32),
    scale: u16,
    picture: (u32, u32),
) -> FlowField {
    let (width, height) = (finest.0 as usize, finest.1 as usize);
    let mut forward = Vec::with_capacity(width * height);
    let mut backward = Vec::with_capacity(width * height);
    let bytes = width * TEXEL_BYTES as usize;
    for line in mapped.chunks(row).take(height) {
        for texel in line[..bytes.min(line.len())].as_chunks::<8>().0 {
            let value = |at: usize| {
                let read = float_of_half(u16::from_le_bytes([texel[at], texel[at + 1]]));
                if read.is_finite() {
                    read
                } else {
                    0.0
                }
            };
            forward.push([value(0), value(2)]);
            backward.push([value(4), value(6)]);
        }
    }
    FlowField {
        width: finest.0,
        height: finest.1,
        scale,
        picture,
        forward,
        backward,
    }
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    clippy::cast_precision_loss,
    reason = "flows of whole numbers and halves compared to the bit, and places made floats"
)]
mod tests {
    use super::*;

    /// A field of `width` × `height` texels of a picture `scale` times as large, each texel's
    /// flows made by `flow` of its place.
    fn field(
        width: u32,
        height: u32,
        scale: u16,
        flow: impl Fn(u32, u32) -> [f32; 4],
    ) -> FlowField {
        let mut forward = Vec::new();
        let mut backward = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let [fx, fy, bx, by] = flow(x, y);
                forward.push([fx, fy]);
                backward.push([bx, by]);
            }
        }
        FlowField {
            width,
            height,
            scale,
            picture: (width * u32::from(scale), height * u32::from(scale)),
            forward,
            backward,
        }
    }

    #[test]
    fn the_flows_at_a_place_are_read_between_the_texels_about_it_those_at_the_edges_held() {
        let flows = field(2, 1, 2, |x, _| [2.0 * x as f32, 0.0, -1.0, x as f32]);
        // Between the centres of the two texels, at 1 and 3 pixels across.
        assert_eq!(flows.at([2.0, 1.0]), [1.0, 0.0, -1.0, 0.5]);
        assert_eq!(flows.at([1.0, 1.0]), [0.0, 0.0, -1.0, 0.0]);
        // Beyond the centres at the edges, the edges.
        assert_eq!(flows.at([-5.0, 9.0]), [0.0, 0.0, -1.0, 0.0]);
        assert_eq!(flows.at([4.0, 2.0]), [2.0, 0.0, -1.0, 1.0]);
        let none = field(0, 0, 1, |_, _| [1.0; 4]);
        assert_eq!(none.at([0.0, 0.0]), [0.0; 4]);
    }

    #[test]
    fn upright_flows_are_turned_and_mirrored_as_the_picture_is_shown() {
        // A move of a pixel across, and one down, of a picture of 4 × 2.
        let flows = field(4, 2, 1, |_, _| [1.0, 0.0, 0.0, 1.0]);
        // Turned a quarter clockwise: shown 2 × 4, what moved across moves down.
        let (forward, backward) = flows.upright(90, false, (2, 4));
        assert_eq!(forward.len(), 8);
        for (forward, backward) in forward.iter().zip(&backward) {
            assert_eq!(*forward, [0.0, 1.0]);
            assert_eq!(*backward, [-1.0, 0.0]);
        }
        // Mirrored, not turned: across is the other way.
        let (forward, _) = flows.upright(0, true, (4, 2));
        assert_eq!(forward[0], [-1.0, 0.0]);
        // Of a grid half the size, a move of a pixel is half a cell.
        let (forward, backward) = flows.upright(0, false, (2, 1));
        assert_eq!(forward[0], [0.5, 0.0]);
        assert_eq!(backward[1], [0.0, 0.5]);
        // Turned a quarter the other way.
        let (forward, _) = flows.upright(-90, false, (2, 4));
        assert_eq!(forward[3], [0.0, -1.0]);
    }

    #[test]
    fn each_cell_of_an_upright_grid_reads_the_flows_where_it_lies_in_the_picture_as_stored() {
        // Each texel's flow is its own place: turned half round, the cell at the top left reads
        // the texel at the bottom right, and its move is turned too.
        let flows = field(4, 2, 1, |x, y| [x as f32, y as f32, 0.0, 0.0]);
        let (forward, _) = flows.upright(180, false, (4, 2));
        for y in 0..2_u32 {
            for x in 0..4_u32 {
                let got = forward[(y * 4 + x) as usize];
                assert_eq!(got, [x as f32 - 3.0, y as f32 - 1.0], "({x}, {y})");
            }
        }
        assert_eq!(stored_of([0.25, 0.75], 1, false), [0.75, 0.75]);
        assert_eq!(stored_of([0.25, 0.75], 0, true), [0.75, 0.75]);
        assert_eq!(shown_move([0.5, 0.25], 3, false), [0.25, -0.5]);
    }

    #[test]
    fn halves_copied_back_are_read_by_rows_and_what_is_not_a_number_is_no_move() {
        let half = |value: f32| clavilux_media::photo::half(value).to_le_bytes();
        // Two texels a row, a row of 32 bytes (16 of them beyond the texels), two rows.
        let mut mapped = vec![0_u8; 64];
        let texel = |at: usize, values: [f32; 4], mapped: &mut Vec<u8>| {
            for (k, value) in values.iter().enumerate() {
                mapped[at + 2 * k..at + 2 * k + 2].copy_from_slice(&half(*value));
            }
        };
        texel(0, [1.0, 2.0, -1.0, -2.0], &mut mapped);
        texel(8, [0.5, 0.0, 0.25, 0.0], &mut mapped);
        texel(32, [f32::NAN, 3.0, 0.0, 0.0], &mut mapped);
        let flows = field_of(&mapped, 32, (2, 2), 4, (8, 8));
        assert_eq!(
            flows.forward,
            [[1.0, 2.0], [0.5, 0.0], [0.0, 3.0], [0.0, 0.0]]
        );
        assert_eq!(flows.backward[0], [-1.0, -2.0]);
        assert_eq!(flows.backward[1], [0.25, 0.0]);
        assert_eq!((flows.width, flows.height, flows.scale), (2, 2, 4));
    }
}
