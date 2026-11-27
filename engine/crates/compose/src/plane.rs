//! Planes: bitmaps made on the processor that an operation of colour reads as textures (video
//! spec §11.1): the matte of a Magic Mask, a depth map, a map of surface normals, the fill of an
//! object removed, the regions of a face. Each is laid over the upright picture of the clip's
//! source, in its rows from the top, and is of one frame of that source.
//!
//! An operation names its planes ([`crate::ColorOp::planes`]) and reads them as `$U0`, `$U1`, …
//! (`texture_2d<f32>`, sampled with `$S`); the compositor puts each on the card once, by its
//! [`Plane::id`], and keeps the last [`KEPT`] it bound ([`Uploads`]), so that a plane given again
//! at the next frame, or by the next layer, is not sent to the card again.

use std::sync::{Arc, OnceLock};

use crate::Gpu;

/// How the bytes of a plane are laid: one channel or four, each of 8 bits (0 to 1) or a half
/// float (little-endian), pixel after pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaneFormat {
    /// One channel of 8 bits: a matte.
    R8,
    /// One channel of a half float: a depth.
    R16Float,
    /// Four channels of 8 bits: normals, regions.
    Rgba8,
    /// Four channels of half floats: a fill.
    Rgba16Float,
}

impl PlaneFormat {
    /// The bytes of a pixel.
    #[must_use]
    pub fn bytes_per_pixel(self) -> u32 {
        match self {
            PlaneFormat::R8 => 1,
            PlaneFormat::R16Float => 2,
            PlaneFormat::Rgba8 => 4,
            PlaneFormat::Rgba16Float => 8,
        }
    }

    /// The format of its texture on the card: each is read as floats that can be filtered.
    pub(crate) fn texture(self) -> wgpu::TextureFormat {
        match self {
            PlaneFormat::R8 => wgpu::TextureFormat::R8Unorm,
            PlaneFormat::R16Float => wgpu::TextureFormat::R16Float,
            PlaneFormat::Rgba8 => wgpu::TextureFormat::Rgba8Unorm,
            PlaneFormat::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
        }
    }
}

/// A bitmap made on the processor that an operation of colour (or a pass of a composition) reads
/// as a texture: over the upright picture of the clip's source, in its rows from the top.
#[derive(Clone, Debug)]
pub struct Plane {
    /// What it is (a digest of its series key, frame and settings): the compositor keeps an upload
    /// by it (the last 32), so a plane given again is not sent to the card again.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub format: PlaneFormat,
    pub bytes: Arc<[u8]>,
}

impl Plane {
    /// Whether it has pixels, and as many bytes as its size and format take.
    #[must_use]
    pub fn is_whole(&self) -> bool {
        let wanted = u64::from(self.width)
            * u64::from(self.height)
            * u64::from(self.format.bytes_per_pixel());
        self.width > 0 && self.height > 0 && u64::try_from(self.bytes.len()) == Ok(wanted)
    }
}

/// The id of the plane that stands where a node's plane is not there ([`none`]).
pub const NONE_ID: u64 = u64::MAX;

/// The plane bound where a node's plane is not there at the frame (or none was given): one pixel
/// of 0. The code that would read it is not done then (the header of its parameters says so,
/// `crate::grade`), so that the shader of a grade is the same whether its planes are there or
/// not, and nothing is compiled when one comes.
#[must_use]
pub fn none() -> Arc<Plane> {
    static NONE: OnceLock<Arc<Plane>> = OnceLock::new();
    Arc::clone(NONE.get_or_init(|| {
        Arc::new(Plane {
            id: NONE_ID,
            width: 1,
            height: 1,
            format: PlaneFormat::R8,
            bytes: vec![0_u8].into(),
        })
    }))
}

/// How many planes the compositor keeps on the card, the last that its frames bound.
pub const KEPT: usize = 32;

/// The planes put on the card, by their ids: the last [`KEPT`] that frames bound.
#[derive(Default)]
pub(crate) struct Uploads {
    /// The most recently bound last.
    kept: Vec<(u64, wgpu::TextureView)>,
    /// How many planes were put on the card since it was made.
    made: u64,
}

impl Uploads {
    /// The texture of `plane` on `gpu`: the one kept by its id, or one made of it now. A plane
    /// whose bytes are not of its size, or that is larger than the card takes, is bound as
    /// [`none`].
    pub(crate) fn view(&mut self, gpu: &Gpu, plane: &Plane) -> wgpu::TextureView {
        if let Some(at) = self.kept.iter().position(|(id, _)| *id == plane.id) {
            let entry = self.kept.remove(at);
            let view = entry.1.clone();
            self.kept.push(entry);
            return view;
        }
        let most = gpu.device().limits().max_texture_dimension_2d;
        if plane.id != NONE_ID && (!plane.is_whole() || plane.width > most || plane.height > most) {
            return self.view(gpu, &none());
        }
        let view = upload(gpu, plane);
        self.made += 1;
        if self.kept.len() >= KEPT {
            self.kept.remove(0);
        }
        self.kept.push((plane.id, view.clone()));
        view
    }

    /// How many planes were put on the card since it was made.
    pub(crate) fn made(&self) -> u64 {
        self.made
    }
}

/// `plane` put on the card, as a texture of its format that is sampled.
fn upload(gpu: &Gpu, plane: &Plane) -> wgpu::TextureView {
    let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("columbina plane"),
        size: wgpu::Extent3d {
            width: plane.width,
            height: plane.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: plane.format.texture(),
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue().write_texture(
        texture.as_image_copy(),
        &plane.bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(plane.width * plane.format.bytes_per_pixel()),
            rows_per_image: Some(plane.height),
        },
        texture.size(),
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plane(id: u64, width: u32, height: u32, format: PlaneFormat, bytes: usize) -> Plane {
        Plane {
            id,
            width,
            height,
            format,
            bytes: vec![7_u8; bytes].into(),
        }
    }

    #[test]
    fn a_plane_is_whole_where_its_bytes_are_those_of_its_size_and_format() {
        assert!(plane(1, 4, 2, PlaneFormat::R8, 8).is_whole());
        assert!(plane(1, 4, 2, PlaneFormat::R16Float, 16).is_whole());
        assert!(plane(1, 4, 2, PlaneFormat::Rgba8, 32).is_whole());
        assert!(plane(1, 4, 2, PlaneFormat::Rgba16Float, 64).is_whole());
        assert!(!plane(1, 4, 2, PlaneFormat::Rgba8, 31).is_whole());
        assert!(!plane(1, 0, 2, PlaneFormat::R8, 0).is_whole());
    }

    #[test]
    fn the_plane_of_nothing_is_one_pixel_of_0_and_is_shared() {
        let a = none();
        let b = none();
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(
            (a.id, a.width, a.height, a.format),
            (NONE_ID, 1, 1, PlaneFormat::R8)
        );
        assert_eq!(&*a.bytes, &[0_u8]);
        assert!(a.is_whole());
    }

    #[test]
    fn a_plane_given_again_by_its_id_is_put_on_the_card_once() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let mut uploads = Uploads::default();
        let first = plane(5, 2, 2, PlaneFormat::R8, 4);
        let _ = uploads.view(&gpu, &first);
        let _ = uploads.view(&gpu, &first.clone());
        assert_eq!(uploads.made(), 1);
        let _ = uploads.view(&gpu, &plane(6, 2, 2, PlaneFormat::Rgba8, 16));
        assert_eq!(uploads.made(), 2);
        // One that is not whole is bound as the plane of nothing, which is put on the card once.
        let _ = uploads.view(&gpu, &plane(7, 2, 2, PlaneFormat::Rgba8, 3));
        let _ = uploads.view(&gpu, &plane(8, 2, 2, PlaneFormat::Rgba8, 3));
        assert_eq!(uploads.made(), 3);
        // The last 32 are kept: the first, bound again after 32 others, is put on the card again.
        for id in 100..100 + KEPT as u64 {
            let _ = uploads.view(&gpu, &plane(id, 1, 1, PlaneFormat::R8, 1));
        }
        let made = uploads.made();
        let _ = uploads.view(&gpu, &first);
        assert_eq!(uploads.made(), made + 1);
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }
}
