//! The lens corrections of a photo on the card (photo plan P10): a part of a level of the
//! picture of a photo, corrected as `clavilux_media::lens::Correction` says, drawn by
//! `lens.wgsl` from a window of the level ([`LensPass::draw`]) and read back.
//!
//! The window is the whole area of the level that the part's pixels are read from
//! ([`window_of`]): the correction is looked up at a grid of points over the part and its edges,
//! of each colour, and the box about them is taken with a margin of four pixels and a fiftieth of
//! the part, for what the grid passes over between its points. So a tile of an export reads all
//! that it needs of the level, wherever the correction moves it from.

use std::sync::Arc;

use clavilux_media::lens::{Correction, Distortion, Tca};

use crate::{ComposeError, Gpu, Target};

/// The shader.
pub const SHADER: &str = include_str!("lens.wgsl");

/// The bytes of the uniform of `lens.wgsl`: 20 vectors of four floats.
pub const UNIFORM: usize = 20 * 16;

/// How many points across and down the window of a part is found by.
const GRID: u32 = 32;

/// A window of a level: where it begins in the level, its size, and its pixels, R, G, B and
/// alpha of half floats, row after row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub origin: (u32, u32),
    pub width: u32,
    pub height: u32,
    pub halves: Vec<u16>,
}

/// What a part of a level is drawn of: the level's size, how many pixels of the picture at its
/// own size each pixel of it is, across and down, and the part, `[x0, y0, x1, y1]` of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub level: (u32, u32),
    pub scale: (f64, f64),
    pub area: [u32; 4],
}

/// The area `[x0, y0, x1, y1]` of the level that `part` of the picture corrected by
/// `correction` reads (see the head of this module), within the level; the whole level where the
/// Transform puts a point of it behind the eye.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "places within the level"
)]
pub fn window_of(correction: &Correction, part: &Part) -> [u32; 4] {
    let [x0, y0, x1, y1] = part.area;
    let whole = [0, 0, part.level.0, part.level.1];
    let (mut low, mut high) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for row in 0..=GRID {
        for column in 0..=GRID {
            let x = f64::from(x0) + f64::from(x1 - x0) * f64::from(column) / f64::from(GRID);
            let y = f64::from(y0) + f64::from(y1 - y0) * f64::from(row) / f64::from(GRID);
            let point = (x * part.scale.0, y * part.scale.1);
            let Some(lookup) = correction.lookup(point) else {
                return whole;
            };
            for (sx, sy) in lookup.at {
                let (lx, ly) = (sx / part.scale.0, sy / part.scale.1);
                low = (low.0.min(lx), low.1.min(ly));
                high = (high.0.max(lx), high.1.max(ly));
            }
        }
    }
    if !(low.0.is_finite() && low.1.is_finite() && high.0.is_finite() && high.1.is_finite()) {
        return whole;
    }
    let margin = (
        4.0 + f64::from(x1 - x0) / 50.0,
        4.0 + f64::from(y1 - y0) / 50.0,
    );
    let (width, height) = (f64::from(part.level.0), f64::from(part.level.1));
    let left = (low.0 - margin.0).floor().clamp(0.0, width);
    let top = (low.1 - margin.1).floor().clamp(0.0, height);
    let right = (high.0 + margin.0).ceil().clamp(0.0, width);
    let bottom = (high.1 + margin.1).ceil().clamp(0.0, height);
    if right <= left || bottom <= top {
        // Nothing of the level: one pixel of it, which is read as outside where it is.
        let x = left.min(width - 1.0).max(0.0) as u32;
        let y = top.min(height - 1.0).max(0.0) as u32;
        return [x, y, x + 1, y + 1];
    }
    [left as u32, top as u32, right as u32, bottom as u32]
}

/// A vector of four floats, in the bytes of the card.
#[allow(clippy::cast_possible_truncation, reason = "the floats of the card")]
fn floats(bytes: &mut Vec<u8>, values: [f64; 4]) {
    for value in values {
        bytes.extend_from_slice(&(value as f32).to_le_bytes());
    }
}

/// The uniform of `lens.wgsl` (its `Lens`) of `correction`, drawing `part` from a window that
/// begins at `origin` of the level.
#[must_use]
pub fn uniform(correction: &Correction, part: &Part, origin: (u32, u32)) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(UNIFORM);
    let (width, height) = correction.size;
    floats(
        &mut bytes,
        [
            width,
            height,
            width.min(height) / 2.0,
            width.hypot(height) / 2.0,
        ],
    );
    floats(
        &mut bytes,
        [
            part.scale.0,
            part.scale.1,
            f64::from(origin.0),
            f64::from(origin.1),
        ],
    );
    floats(
        &mut bytes,
        [
            f64::from(part.area[0]),
            f64::from(part.area[1]),
            f64::from(part.level.0),
            f64::from(part.level.1),
        ],
    );
    let inverse = correction.inverse.unwrap_or([[0.0; 3]; 3]);
    for row in inverse {
        floats(&mut bytes, [row[0], row[1], row[2], 0.0]);
    }
    let [distortion, tca, vignetting] = correction.amounts;
    floats(
        &mut bytes,
        [distortion, tca, vignetting, correction.manual_distortion],
    );
    let profile = correction.profile;
    floats(
        &mut bytes,
        [
            correction.manual_vignetting,
            if correction.inverse.is_some() {
                1.0
            } else {
                0.0
            },
            profile.map_or(1.0, |profile| profile.scale),
            profile.map_or(1.0, |profile| profile.vignetting_scale),
        ],
    );
    let model = match profile.and_then(|profile| profile.distortion) {
        None => [0.0; 4],
        Some(Distortion::Poly3 { k1 }) => [1.0, k1, 0.0, 0.0],
        Some(Distortion::Poly5 { k1, k2 }) => [2.0, k1, k2, 0.0],
        Some(Distortion::Ptlens { a, b, c }) => [3.0, a, b, c],
    };
    floats(&mut bytes, model);
    let (red, blue) = match profile.and_then(|profile| profile.tca) {
        None => ([0.0; 4], [0.0; 4]),
        Some(Tca::Linear { kr, kb }) => ([1.0, kr, 0.0, 0.0], [kb, 0.0, 0.0, 0.0]),
        Some(Tca::Poly3 { red, blue }) => (
            [2.0, red[0], red[1], red[2]],
            [blue[0], blue[1], blue[2], 0.0],
        ),
    };
    floats(&mut bytes, red);
    floats(&mut bytes, blue);
    let embedded = correction.embedded.as_ref();
    let (vignette, vignette_dng) = match profile.and_then(|profile| profile.vignetting) {
        Some(model) => ([1.0, model.k[0], model.k[1], model.k[2]], [0.0; 4]),
        None => match embedded.and_then(|embedded| embedded.vignette) {
            Some(fix) => (
                [2.0, fix.k[0], fix.k[1], fix.k[2]],
                [fix.k[3], fix.k[4], fix.center.0, fix.center.1],
            ),
            None => ([0.0; 4], [0.0; 4]),
        },
    };
    floats(&mut bytes, vignette);
    floats(&mut bytes, vignette_dng);
    let warp = embedded.and_then(|embedded| embedded.warp.as_ref());
    #[allow(clippy::cast_precision_loss, reason = "one to four planes")]
    let head = warp.map_or([0.0; 4], |warp| {
        [1.0, warp.planes.len() as f64, warp.center.0, warp.center.1]
    });
    floats(&mut bytes, head);
    for plane in 0..3 {
        let of = warp.and_then(|warp| warp.planes.get(plane).copied());
        let (radial, tangential) = of.map_or(([0.0; 4], [0.0; 2]), |of| (of.radial, of.tangential));
        floats(&mut bytes, radial);
        floats(&mut bytes, [tangential[0], tangential[1], 0.0, 0.0]);
    }
    bytes
}

/// The pipeline of the lens corrections on a card.
#[derive(Debug)]
pub struct LensPass {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl LensPass {
    /// Make its pipeline on `gpu`.
    #[must_use]
    pub fn new(gpu: &Gpu) -> LensPass {
        let device = gpu.device();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("clavilux lens"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("clavilux lens"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("clavilux lens"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("clavilux lens"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_lens"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: crate::WORKING_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        LensPass { layout, pipeline }
    }

    /// Draw `part` of the picture corrected by `correction` from `window` of the level, and read
    /// it back: R, G, B and alpha in floats, row after row, of the size of the part.
    ///
    /// # Errors
    /// The window or the part is larger than the card takes, or the window does not hold its
    /// size ([`ComposeError::Target`]); the card was lost, or what it drew cannot be read back.
    #[allow(
        clippy::too_many_lines,
        reason = "the window uploaded, bound, drawn and read back, one after another"
    )]
    pub fn draw(
        &self,
        gpu: &Arc<Gpu>,
        correction: &Correction,
        part: &Part,
        window: &Window,
    ) -> Result<Vec<f32>, ComposeError> {
        let device = gpu.device();
        let queue = gpu.queue();
        let most = device.limits().max_texture_dimension_2d;
        let (width, height) = (
            part.area[2].saturating_sub(part.area[0]).max(1),
            part.area[3].saturating_sub(part.area[1]).max(1),
        );
        if window.width == 0
            || window.height == 0
            || window.width > most
            || window.height > most
            || window.halves.len() != window.width as usize * window.height as usize * 4
        {
            return Err(ComposeError::Target(format!(
                "a window of {}×{} of a level is not one that the card takes",
                window.width, window.height
            )));
        }
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let target = Target::preview(gpu, width, height)?;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("clavilux lens window"),
            size: wgpu::Extent3d {
                width: window.width,
                height: window.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let bytes: Vec<u8> = window
            .halves
            .iter()
            .flat_map(|half| half.to_le_bytes())
            .collect();
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(window.width * 8),
                rows_per_image: Some(window.height),
            },
            wgpu::Extent3d {
                width: window.width,
                height: window.height,
                depth_or_array_layers: 1,
            },
        );
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("clavilux lens"),
            size: UNIFORM as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&params, 0, &uniform(correction, part, window.origin));
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("clavilux lens"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });
        let output = target
            .texture()
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("clavilux lens"),
        });
        {
            let mut drawn = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clavilux lens"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &output,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            drawn.set_pipeline(&self.pipeline);
            drawn.set_bind_group(0, &group, &[]);
            drawn.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        let errors = [validation, internal, memory].map(|s| pollster::block_on(s.pop()));
        if let Some(error) = errors.into_iter().flatten().next() {
            return Err(ComposeError::Target(format!("lens correction: {error}")));
        }
        target.read_floats()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clavilux_media::lens::{Profiled, Vignetting};
    use clavilux_model::lens::{Lens as Settings, LensProfile, Transform};

    const UPRIGHT: [[f64; 2]; 2] = [[1.0, 0.0], [0.0, 1.0]];

    /// `code` parsed and validated by naga, as wgpu would.
    fn validated(code: &str) -> Result<(), String> {
        let module =
            naga::front::wgsl::parse_str(code).map_err(|error| error.emit_to_string(code))?;
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .map_err(|error| format!("{:?}", error.into_inner()))?;
        Ok(())
    }

    #[test]
    fn the_shader_of_the_lens_corrections_is_wgsl_that_the_card_takes() {
        validated(SHADER).unwrap_or_else(|why| panic!("{why}"));
    }

    #[test]
    fn the_shader_has_the_constants_of_the_correction_on_the_processor() {
        assert!(SHADER.contains(&format!(
            "MANUAL_DISTORTION: f32 = {:?};",
            clavilux_media::lens::MANUAL_DISTORTION
        )));
        assert!(SHADER.contains(&format!(
            "LEAST_FALLOFF: f32 = {:?};",
            clavilux_media::lens::LEAST_FALLOFF
        )));
    }

    fn barrel() -> Correction {
        let profile = Profiled {
            distortion: Some(Distortion::Poly5 { k1: -0.08, k2: 0.0 }),
            tca: Some(Tca::Linear {
                kr: 1.002,
                kb: 0.998,
            }),
            vignetting: Some(Vignetting {
                k: [-0.3, 0.0, 0.0],
            }),
            scale: 1.0,
            vignetting_scale: 1.0,
        };
        Correction::new(&Settings::default(), (96, 64), Some(profile), None, UPRIGHT)
    }

    #[test]
    fn the_uniform_is_laid_out_as_the_shader_reads_it() {
        let part = Part {
            level: (48, 32),
            scale: (2.0, 2.0),
            area: [4, 6, 20, 30],
        };
        let bytes = uniform(&barrel(), &part, (3, 5));
        assert_eq!(bytes.len(), UNIFORM);
        let float = |at: usize| {
            f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        assert_eq!([0, 4, 8].map(float), [96.0, 64.0, 32.0]);
        assert_eq!([16, 20, 24, 28].map(float), [2.0, 2.0, 3.0, 5.0]);
        assert_eq!([32, 36, 40, 44].map(float), [4.0, 6.0, 48.0, 32.0]);
        // No Transform.
        assert_eq!(float(7 * 16 + 4), 0.0);
        // Poly5, linear TCA, pa.
        assert_eq!([128, 132].map(float), [2.0, -0.08]);
        assert_eq!(float(144), 1.0);
        assert_eq!(float(160), 0.998);
        assert_eq!([176, 180].map(float), [1.0, -0.3]);
        // No warp.
        assert_eq!(float(208), 0.0);
    }

    #[test]
    fn the_window_of_a_part_holds_every_point_that_it_reads() {
        let correction = barrel();
        let part = Part {
            level: (96, 64),
            scale: (1.0, 1.0),
            area: [60, 10, 96, 40],
        };
        let [x0, y0, x1, y1] = window_of(&correction, &part);
        for y in 10..40 {
            for x in 60..96 {
                let point = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                for (sx, sy) in correction.lookup(point).expect("in front").at {
                    assert!(
                        sx >= f64::from(x0) - 0.5
                            && sx <= f64::from(x1) + 0.5
                            && sy >= f64::from(y0) - 0.5
                            && sy <= f64::from(y1) + 0.5,
                        "({x}, {y}) reads ({sx}, {sy}) outside {x0} {y0} {x1} {y1}"
                    );
                }
            }
        }
        assert!(x1 <= 96 && y1 <= 64);
    }

    #[test]
    fn the_window_of_a_part_under_a_strong_transform_is_within_the_level() {
        let settings = Settings {
            profile: LensProfile::None,
            transform: Transform {
                vertical: 1.0,
                scale: 0.5,
                ..Transform::default()
            },
            ..Settings::default()
        };
        let correction = Correction::new(&settings, (100, 100), None, None, UPRIGHT);
        let part = Part {
            level: (100, 100),
            scale: (1.0, 1.0),
            area: [0, 0, 100, 100],
        };
        let window = window_of(&correction, &part);
        assert!(window[2] <= 100 && window[3] <= 100);
    }

    /// The pixels of a level of `width` × `height` whose red is its column, green its row, blue
    /// 1 and alpha 1.
    fn ramp(width: u32, height: u32) -> Vec<u16> {
        let half = |value: f32| clavilux_media::photo::half(value);
        let mut halves = Vec::new();
        for y in 0..height {
            for x in 0..width {
                #[allow(clippy::cast_precision_loss, reason = "small numbers")]
                halves.extend([half(x as f32), half(y as f32), half(1.0), half(1.0)]);
            }
        }
        halves
    }

    #[test]
    fn the_card_corrects_a_part_as_the_processor_does() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let correction = barrel();
        let (width, height) = (96_u32, 64_u32);
        let level = ramp(width, height);
        let part = Part {
            level: (width, height),
            scale: (1.0, 1.0),
            area: [40, 8, 96, 56],
        };
        let [x0, y0, x1, y1] = window_of(&correction, &part);
        let mut halves = Vec::new();
        for y in y0..y1 {
            let first = (y * width + x0) as usize * 4;
            halves.extend_from_slice(&level[first..first + (x1 - x0) as usize * 4]);
        }
        let window = Window {
            origin: (x0, y0),
            width: x1 - x0,
            height: y1 - y0,
            halves,
        };
        let pass = LensPass::new(&gpu);
        let drawn = pass.draw(&gpu, &correction, &part, &window).expect("drawn");
        assert_eq!(drawn.len(), 56 * 48 * 4);
        // Each pixel's green, the row it is read from, is where the correction says, as the
        // processor works it out (within what half floats and floats of 32 bits hold).
        for (row, y) in (8..56).enumerate() {
            for (column, x) in (40..96).enumerate() {
                let lookup = correction
                    .lookup((f64::from(x) + 0.5, f64::from(y) + 0.5))
                    .expect("in front");
                let at = (row * 56 + column) * 4;
                let (_, sy) = lookup.at[1];
                let inside = lookup.at[1].0 >= 0.0 && lookup.at[1].0 <= f64::from(width);
                if inside && sy >= 0.0 && sy <= f64::from(height) {
                    let gain = lookup.gain[1];
                    let expected = (sy - 0.5).clamp(0.0, f64::from(height) - 1.0) * gain;
                    let found = f64::from(drawn[at + 1]);
                    assert!(
                        (found - expected).abs() < 0.05 * gain.max(1.0),
                        "({x}, {y}): {found} and {expected}"
                    );
                }
            }
        }
    }
}
