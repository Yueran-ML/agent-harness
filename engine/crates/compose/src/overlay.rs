//! What is written over a picture for a view alone, as a word of the viewer is (the name of a LUT
//! that cannot be read, Reference Manual 20, p. 3413): a line of text drawn on the processor as
//! subtitles are ([`label`]), and a frame copied with a block of pixels written over it on the
//! card ([`copy_with`]), so that nothing of the frame is read back; and a part of one picture
//! copied into another on the card ([`copy_part`]), as the photo monitor lays the parts of a
//! photo that a stroke changed into a copy of the picture that a view holds.

use std::sync::Arc;

use crate::{ComposeError, Gpu, Target};

/// A line of text, white letters outlined in black as subtitles are, `size` pixels high: its
/// width, height and pixels (R'G'B'A of 8 bits, premultiplied, row after row; none where it
/// would be more than 4096 × 2048 pixels).
#[must_use]
pub fn label(text: &str, size: f32) -> (u32, u32, Vec<[u8; 4]>) {
    crate::text::label(text, size)
}

/// `from` copied into `into`, a target of its size on its card, and the block of `size` pixels
/// of `halves` (half floats R, G, B, A, row after row) written over it at `at`, its left and top.
///
/// # Errors
/// The targets are not of a size, are of another card, or the block does not lie on the frame
/// or is not of its size.
pub fn copy_with(
    gpu: &Gpu,
    from: &Target,
    into: &Target,
    at: (u32, u32),
    size: (u32, u32),
    halves: &[u16],
) -> Result<(), ComposeError> {
    let frame = from.size();
    if into.size() != frame
        || !std::ptr::eq(from.gpu().as_ref(), gpu)
        || !std::ptr::eq(into.gpu().as_ref(), gpu)
    {
        return Err(ComposeError::Target(
            "a frame is copied into a target of its size, on its card".into(),
        ));
    }
    let within = |start: u32, length: u32, whole: u32| {
        start.checked_add(length).is_some_and(|end| end <= whole)
    };
    if size.0 == 0
        || size.1 == 0
        || !within(at.0, size.0, frame.0)
        || !within(at.1, size.1, frame.1)
        || halves.len() != size.0 as usize * size.1 as usize * 4
    {
        return Err(ComposeError::Target(format!(
            "a block of {}×{} at {}, {} does not lie on a frame of {}×{}, or is not of its size",
            size.0, size.1, at.0, at.1, frame.0, frame.1
        )));
    }
    let extent = |width, height| wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let mut encoder = gpu
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("columbina overlay"),
        });
    encoder.copy_texture_to_texture(
        from.texture().as_image_copy(),
        into.texture().as_image_copy(),
        extent(frame.0, frame.1),
    );
    gpu.queue().submit([encoder.finish()]);
    let bytes: Vec<u8> = halves.iter().flat_map(|half| half.to_le_bytes()).collect();
    gpu.queue().write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: into.texture(),
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: at.0,
                y: at.1,
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        &bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.0 * 8),
            rows_per_image: Some(size.1),
        },
        extent(size.0, size.1),
    );
    Ok(())
}

/// The block of `size` pixels of `from` whose left and top are at `from_at` copied into `into`, a
/// target of the same card, with its left and top at `at`, on the card: a part of a picture drawn
/// again laid into a copy of the picture, so that nothing is read back. A picture is copied whole
/// into another of its size from and at the origin, by its size.
///
/// # Errors
/// The targets are of another card, or are one, or the block is empty or does not lie on both.
pub fn copy_part(
    gpu: &Gpu,
    from: &Target,
    from_at: (u32, u32),
    into: &Target,
    at: (u32, u32),
    size: (u32, u32),
) -> Result<(), ComposeError> {
    if !std::ptr::eq(from.gpu().as_ref(), gpu)
        || !std::ptr::eq(into.gpu().as_ref(), gpu)
        || Arc::ptr_eq(from.texture(), into.texture())
    {
        return Err(ComposeError::Target(
            "a part is copied from a target into another, both of the card".into(),
        ));
    }
    let within = |start: u32, length: u32, whole: u32| {
        start.checked_add(length).is_some_and(|end| end <= whole)
    };
    let (source, frame) = (from.size(), into.size());
    if size.0 == 0
        || size.1 == 0
        || !within(from_at.0, size.0, source.0)
        || !within(from_at.1, size.1, source.1)
        || !within(at.0, size.0, frame.0)
        || !within(at.1, size.1, frame.1)
    {
        return Err(ComposeError::Target(format!(
            "a part of {}×{} from {}, {} of a picture of {}×{} does not lie at {}, {} of one of {}×{}",
            size.0, size.1, from_at.0, from_at.1, source.0, source.1, at.0, at.1, frame.0, frame.1
        )));
    }
    let mut read = from.texture().as_image_copy();
    read.origin = wgpu::Origin3d {
        x: from_at.0,
        y: from_at.1,
        z: 0,
    };
    let mut written = into.texture().as_image_copy();
    written.origin = wgpu::Origin3d {
        x: at.0,
        y: at.1,
        z: 0,
    };
    let mut encoder = gpu
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("columbina part"),
        });
    encoder.copy_texture_to_texture(
        read,
        written,
        wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue().submit([encoder.finish()]);
    Ok(())
}
