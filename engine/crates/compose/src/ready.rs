//! Pictures that a frame gives back besides itself, for the render cache; and pictures made
//! before, that a frame is drawn from in their place.
//!
//! A frame is cut at two places, each of which is a texture of half floats that the rest of the
//! frame reads as it is:
//!
//! - what comes out of the composition of a clip ([`Read::Layer`]): the texture that its layer
//!   then lays on the canvas with its grade, its crop, its transform, its composite mode and
//!   its opacity. That texture is lent to the one frame ([`crate::Compositor`]'s spares) and
//!   the next one draws into it, so it is copied out in the commands of the frame itself,
//!   after the passes of the compositions and before the commands are given to the card; the
//!   copy is waited for afterwards, on whatever thread ([`Reading::wait`]);
//! - the canvas once every layer is on it, before the grade of the timeline, the subtitles
//!   and the output transform ([`Read::Canvas`]). A frame that is read there, or drawn from
//!   there, draws its subtitles in a pass of their own after the layers, which lays them over
//!   the canvas as the one pass did.
//!
//! A picture put back goes where it was read from, as it was read: a layer of
//! [`crate::Source::Ready`] into a texture of its size, laid by the same pass as the picture of
//! its composition; a canvas ([`crate::Compositor::put_canvas`]) into the canvas, written and
//! not drawn. So a frame drawn from what was read of it is the frame that was read, to the bit.

use std::sync::Arc;

use crate::compose::{wait_mapped, ComposeError};
use crate::gpu::Gpu;

/// A half float of 1: the alpha of an opaque pixel.
pub const OPAQUE_ALPHA: u16 = 0x3C00;

/// A picture made before, as a frame read it back: half floats as the card had them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ready {
    /// Its size in pixels.
    pub width: u32,
    pub height: u32,
    /// R, G, B and A of each pixel, `width × 4` a row, rows from the top down, IEEE 754
    /// binary16 as the card stores them, premultiplied; nothing clamped or rounded.
    pub halves: Vec<u16>,
    /// Of what comes out of a composition, the size of the composition ([`crate::Fusion`]'s
    /// `size`), which the picture is fitted to the canvas by, whatever size it was drawn at; of
    /// a canvas, its own size.
    pub nominal: (u32, u32),
    /// Of what comes out of a composition, whether the input transform of the layer was done to
    /// its source before the composition (else it is done with the grade, when the picture is
    /// laid); of a canvas, false.
    pub early: bool,
    /// Of what comes out of a composition, whether the source of the clip is a picture of
    /// media (else a title or a colour): which input transform the layer is given
    /// (`server/src/managed.rs`). Of a canvas, false.
    pub media: bool,
}

impl Ready {
    /// Whether it holds four half floats for each of its pixels.
    #[must_use]
    pub fn holds_its_size(&self) -> bool {
        self.halves.len() == self.width as usize * self.height as usize * 4
    }

    /// Whether every pixel of it is opaque: its alphas are all 1.
    #[must_use]
    pub fn is_opaque(&self) -> bool {
        self.halves
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == OPAQUE_ALPHA)
    }

    /// Its half floats as the card takes them: little end first.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        self.halves
            .iter()
            .flat_map(|half| half.to_le_bytes())
            .collect()
    }
}

/// What the next frame is asked to give back besides itself ([`crate::Compositor::read_back`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadBack {
    /// The layers, by their places in the scene, whose compositions are read: of a layer that
    /// has no composition, or one that shows its source as it is, nothing is read, as there is
    /// no picture of its own.
    pub layers: Vec<usize>,
    /// Whether the canvas is read once every layer is on it. Not of a frame that keeps its
    /// alpha, nor of what is drawn over the pictures of an export.
    pub canvas: bool,
}

/// What a reading is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Read {
    /// What comes out of the composition of the layer at this place in the scene.
    Layer(usize),
    /// The canvas once every layer is on it.
    Canvas,
}

/// A picture of a frame being copied off the card: waited for, and made a [`Ready`], by
/// [`Reading::wait`], on any thread. A frame that was drawn with stand-ins for what it should
/// have been (pipelines being made, flows that could not be found) gives back nothing.
pub struct Reading {
    /// What it is of.
    pub read: Read,
    gpu: Arc<Gpu>,
    buffer: wgpu::Buffer,
    /// The bytes of a row in the buffer: those of the pixels, and up to the alignment of a
    /// copy.
    row: u32,
    width: u32,
    height: u32,
    nominal: (u32, u32),
    early: bool,
    media: bool,
}

impl std::fmt::Debug for Reading {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Reading")
            .field("read", &self.read)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// What a reading is copied with, besides the texture: what it is of, and what the picture
/// that it is made into says of itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Of {
    pub(crate) read: Read,
    pub(crate) nominal: (u32, u32),
    pub(crate) early: bool,
    pub(crate) media: bool,
}

impl Reading {
    /// The copy of `texture`, a texture of half floats, into a buffer that can be read, put
    /// into `encoder`: what is in the texture when the commands of the encoder come to it.
    pub(crate) fn encode(
        gpu: &Arc<Gpu>,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        of: Of,
    ) -> Reading {
        let (width, height) = (texture.width(), texture.height());
        let row = (width * 8).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("columbina read of a picture for the cache"),
            size: u64::from(row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(height),
                },
            },
            texture.size(),
        );
        Reading {
            read: of.read,
            gpu: Arc::clone(gpu),
            buffer,
            row,
            width,
            height,
            nominal: of.nominal,
            early: of.early,
            media: of.media,
        }
    }

    /// Its size in pixels.
    #[must_use]
    pub const fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Wait until the card has copied the picture, and take it: the half floats as they are.
    /// It blocks the thread that calls it until the card has drawn the frame (for a frame of
    /// the monitor, a few milliseconds), so the player gives it to another thread.
    ///
    /// # Errors
    /// The card could not give it back (it was lost, or did not answer in time).
    pub fn wait(self) -> Result<Ready, ComposeError> {
        wait_mapped(&self.gpu, &[&self.buffer])?;
        let mapped = self
            .buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|error| ComposeError::Read(error.to_string()))?;
        let width = self.width as usize * 8;
        let mut halves = Vec::with_capacity(self.width as usize * 4 * self.height as usize);
        for line in mapped.chunks(self.row as usize) {
            for half in line[..width].as_chunks::<2>().0 {
                halves.push(u16::from_le_bytes(*half));
            }
        }
        drop(mapped);
        self.buffer.unmap();
        Ok(Ready {
            width: self.width,
            height: self.height,
            halves,
            nominal: self.nominal,
            early: self.early,
            media: self.media,
        })
    }
}

/// Write `ready` into `texture`, a texture of half floats of its size: at the beginning of the
/// commands that are next given to the card, before any of them.
pub(crate) fn write(gpu: &Gpu, texture: &wgpu::Texture, ready: &Ready) {
    gpu.queue().write_texture(
        texture.as_image_copy(),
        &ready.bytes(),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(ready.width * 8),
            rows_per_image: Some(ready.height),
        },
        texture.size(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_opaque_where_every_alpha_is_1() {
        let mut ready = Ready {
            width: 2,
            height: 1,
            halves: vec![1, 2, 3, OPAQUE_ALPHA, 4, 5, 6, OPAQUE_ALPHA],
            nominal: (2, 1),
            early: false,
            media: false,
        };
        assert!(ready.holds_its_size());
        assert!(ready.is_opaque());
        ready.halves[7] = 0x3800;
        assert!(!ready.is_opaque());
        ready.halves.pop();
        assert!(!ready.holds_its_size());
    }
}
