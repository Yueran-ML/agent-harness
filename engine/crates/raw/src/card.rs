//! The developing of a mosaic on the graphics card: the stages of [`mod@crate::develop`] and of
//! [`crate::demosaic`] as passes of `develop.wgsl`, held to the processor's by the tests of
//! `tests/card.rs`.
//!
//! The mosaic is uploaded as it is, a word of 16 bits a site (`R16Uint`, which every card
//! has), through the table of its file where it has one: a quarter of what a developed picture
//! of half floats would take to upload. Each pass is one triangle drawn over the whole of its
//! target, whose shader reads the texels about each pixel by their places:
//!
//! - the mosaic into the balanced plane (`fs_balance`: [`crate::develop::linear`] and
//!   [`crate::develop::balanced`]), a float of 32 bits a site;
//! - the demosaic: one pass of the superpixels, two of the direction of least change, seven of
//!   Menon's, between textures of floats of 32 bits, so that nothing is rounded between them;
//!   behind X-Trans, one pass of its cells, or two of its whole size (its green, then its red
//!   and blue: [`crate::demosaic::xtrans`]);
//! - the matrix, in the last pass of each demosaic, into the developed picture ([`OUTPUT`]:
//!   half floats, as the compositor's pictures of linear light are).
//!
//! The edges are those of the processor: see the head of `develop.wgsl`.
//!
//! The textures of a developing are made for it and dropped after it, and the pipelines are
//! made as the [`Developer`] is: who draws frames with it is to keep the textures by their
//! sizes and to make the developer before the first frame.

use crate::develop::{area_of, Demosaic, Develop, Highlights, Sensor};
use crate::mosaic::{Area, Cfa, Mosaic, RawError};

/// The shaders of the developing.
pub const SHADER: &str = include_str!("develop.wgsl");

/// The format of a developed picture: red, green, blue and an alpha of 1, in half floats.
pub const OUTPUT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// The format of the mosaic on the card.
const SOURCE: wgpu::TextureFormat = wgpu::TextureFormat::R16Uint;

/// The format of the balanced plane, and of the green of the direction of least change.
const PLANE: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

/// The format of what the passes of Menon's demosaicing hand on.
const WORK: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// The bytes of the uniform of `develop.wgsl`: five vectors of floats and four of words.
const UNIFORM: usize = 144;

/// A pass of `develop.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    Balance,
    Superpixel,
    Green,
    Directional,
    MenonGreens,
    MenonDecide,
    MenonSites,
    MenonOthers,
    RefineGreen,
    RefineSites,
    RefineOthers,
    XTransCells,
    XTransGreen,
    XTrans,
}

impl Pass {
    /// Every pass, in the order of their declaration.
    const ALL: [Pass; 14] = [
        Pass::Balance,
        Pass::Superpixel,
        Pass::Green,
        Pass::Directional,
        Pass::MenonGreens,
        Pass::MenonDecide,
        Pass::MenonSites,
        Pass::MenonOthers,
        Pass::RefineGreen,
        Pass::RefineSites,
        Pass::RefineOthers,
        Pass::XTransCells,
        Pass::XTransGreen,
        Pass::XTrans,
    ];

    /// The fragment shader of the pass.
    const fn entry(self) -> &'static str {
        match self {
            Self::Balance => "fs_balance",
            Self::Superpixel => "fs_superpixel",
            Self::Green => "fs_green",
            Self::Directional => "fs_directional",
            Self::MenonGreens => "fs_menon_greens",
            Self::MenonDecide => "fs_menon_decide",
            Self::MenonSites => "fs_menon_sites",
            Self::MenonOthers => "fs_menon_others",
            Self::RefineGreen => "fs_refine_green",
            Self::RefineSites => "fs_refine_sites",
            Self::RefineOthers => "fs_refine_others",
            Self::XTransCells => "fs_xtrans_cells",
            Self::XTransGreen => "fs_xtrans_green",
            Self::XTrans => "fs_xtrans",
        }
    }

    /// The format of what the pass draws into.
    const fn target(self) -> wgpu::TextureFormat {
        match self {
            Self::Balance | Self::Green | Self::XTransGreen => PLANE,
            Self::Superpixel
            | Self::Directional
            | Self::RefineOthers
            | Self::XTransCells
            | Self::XTrans => OUTPUT,
            Self::MenonGreens
            | Self::MenonDecide
            | Self::MenonSites
            | Self::MenonOthers
            | Self::RefineGreen
            | Self::RefineSites => WORK,
        }
    }

    /// The passes of a demosaic after the plane is made, behind a Bayer pattern or behind
    /// X-Trans, the last of which draws the developed picture.
    const fn of(demosaic: Demosaic, xtrans: bool) -> &'static [Pass] {
        match demosaic {
            Demosaic::Superpixel if xtrans => &[Pass::XTransCells],
            Demosaic::Directional | Demosaic::Menon if xtrans => &[Pass::XTransGreen, Pass::XTrans],
            Demosaic::Superpixel => &[Pass::Superpixel],
            Demosaic::Directional => &[Pass::Green, Pass::Directional],
            Demosaic::Menon => &[
                Pass::MenonGreens,
                Pass::MenonDecide,
                Pass::MenonSites,
                Pass::MenonOthers,
                Pass::RefineGreen,
                Pass::RefineSites,
                Pass::RefineOthers,
            ],
        }
    }

    /// The formats of the textures that the passes of a demosaic hand on between them, each
    /// pass drawing into the one that it does not read.
    const fn between(demosaic: Demosaic, xtrans: bool) -> &'static [wgpu::TextureFormat] {
        match demosaic {
            Demosaic::Superpixel => &[],
            Demosaic::Menon if !xtrans => &[WORK, WORK],
            Demosaic::Directional | Demosaic::Menon => &[PLANE],
        }
    }
}

/// What a pass reads.
struct Inputs<'a> {
    /// The uniform.
    params: &'a wgpu::Buffer,
    /// The mosaic.
    source: &'a wgpu::TextureView,
    /// The balanced plane, once it is made.
    plane: Option<&'a wgpu::TextureView>,
    /// What the pass before made, where the pass reads it.
    work: Option<&'a wgpu::TextureView>,
}

/// The pipelines that develop mosaics on a device.
#[derive(Debug)]
pub struct Developer {
    layout: wgpu::BindGroupLayout,
    /// The pipeline of each pass, in the order of `Pass::ALL`.
    pipelines: [wgpu::RenderPipeline; 14],
    /// A texel that is bound where a pass reads nothing.
    nothing: wgpu::TextureView,
}

impl Developer {
    /// Make the pipelines on a device.
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "the layout and the pipelines of the passes, made together"
    )]
    pub fn new(device: &wgpu::Device) -> Developer {
        let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        // Floats of 32 bits are not filtered, and nothing here is.
        let unfiltered = wgpu::TextureSampleType::Float { filterable: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("columbina develop"),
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
                texture(1, wgpu::TextureSampleType::Uint),
                texture(2, unfiltered),
                texture(3, unfiltered),
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("columbina develop"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("columbina develop"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipelines = Pass::ALL.map(|pass| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(pass.entry()),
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
                    entry_point: Some(pass.entry()),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: pass.target(),
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let nothing = texture_of(
            device,
            "columbina develop nothing",
            (1, 1),
            WORK,
            wgpu::TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&wgpu::TextureViewDescriptor::default());
        Developer {
            layout,
            pipelines,
            nothing,
        }
    }

    /// A mosaic developed on the card, as [`crate::develop()`] develops it on the processor:
    /// a texture of [`OUTPUT`], of the size of the area of the mosaic or of half of it (a third
    /// behind X-Trans, [`Demosaic::size_behind`]), which can be bound, drawn into and copied
    /// from. The passes are submitted to the queue before this returns; nothing is waited for.
    ///
    /// # Errors
    /// As [`crate::develop::linear`]; and [`RawError::TooLarge`]: the mosaic is wider or
    /// higher than the textures of the device may be.
    #[allow(
        clippy::too_many_lines,
        reason = "the textures of a developing and its passes, made and drawn together"
    )]
    pub fn develop(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mosaic: &Mosaic,
        sensor: &Sensor,
        develop: &Develop,
    ) -> Result<wgpu::Texture, RawError> {
        let area = area_of(mosaic, sensor)?;
        let most = device.limits().max_texture_dimension_2d;
        if mosaic.width > most || mosaic.height > most {
            return Err(RawError::TooLarge {
                width: mosaic.width,
                height: mosaic.height,
                most,
            });
        }
        let cfa = mosaic.cfa.shifted(area.left as usize, area.top as usize);
        let xtrans = cfa.xtrans().is_some();
        let source = uploaded(device, queue, mosaic, sensor);
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("columbina develop"),
            size: UNIFORM as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&params, 0, &uniform(sensor, develop, cfa, area));

        let drawn = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let view =
            |texture: &wgpu::Texture| texture.create_view(&wgpu::TextureViewDescriptor::default());
        let whole = (area.width, area.height);
        let plane = view(&texture_of(
            device,
            "columbina develop plane",
            whole,
            PLANE,
            drawn,
        ));
        let between: Vec<wgpu::TextureView> = Pass::between(develop.demosaic, xtrans)
            .iter()
            .map(|format| {
                view(&texture_of(
                    device,
                    "columbina develop work",
                    whole,
                    *format,
                    drawn,
                ))
            })
            .collect();
        let (width, height) =
            develop
                .demosaic
                .size_behind(cfa, area.width as usize, area.height as usize);
        let output = texture_of(
            device,
            "columbina developed",
            (width as u32, height as u32),
            OUTPUT,
            drawn | wgpu::TextureUsages::COPY_SRC,
        );
        let output_view = view(&output);
        let source_view = view(&source);

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("columbina develop"),
        });
        let first = Inputs {
            params: &params,
            source: &source_view,
            plane: None,
            work: None,
        };
        self.run(device, &mut encoder, Pass::Balance, &first, &plane);
        let passes = Pass::of(develop.demosaic, xtrans);
        // Which of the textures between the passes the pass before drew into.
        let mut read: Option<usize> = None;
        for (at, pass) in passes.iter().enumerate() {
            let write = usize::from(read == Some(0));
            let target = if at + 1 == passes.len() {
                &output_view
            } else {
                &between[write]
            };
            let inputs = Inputs {
                params: &params,
                source: &source_view,
                plane: Some(&plane),
                work: read.map(|index| &between[index]),
            };
            self.run(device, &mut encoder, *pass, &inputs, target);
            read = Some(write);
        }
        queue.submit([encoder.finish()]);
        Ok(output)
    }

    /// Draw a pass over the whole of its target.
    fn run(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        pass: Pass,
        inputs: &Inputs<'_>,
        target: &wgpu::TextureView,
    ) {
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("columbina develop"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: inputs.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(inputs.source),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(
                        inputs.plane.unwrap_or(&self.nothing),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        inputs.work.unwrap_or(&self.nothing),
                    ),
                },
            ],
        });
        let mut drawn = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(pass.entry()),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        drawn.set_pipeline(&self.pipelines[pass as usize]);
        drawn.set_bind_group(0, &group, &[]);
        drawn.draw(0..3, 0..1);
    }
}

/// A texture of one level and one sample.
fn texture_of(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

/// The mosaic on the card: its codes, through the table of its file where it has one.
fn uploaded(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mosaic: &Mosaic,
    sensor: &Sensor,
) -> wgpu::Texture {
    let table = sensor.linearization.as_ref();
    let mut bytes = Vec::with_capacity(mosaic.samples.len() * 2);
    for code in &mosaic.samples {
        let code = table.map_or(*code, |table| table.value(*code));
        bytes.extend_from_slice(&code.to_le_bytes());
    }
    let texture = texture_of(
        device,
        "columbina develop mosaic",
        (mosaic.width, mosaic.height),
        SOURCE,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    );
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
            bytes_per_row: Some(mosaic.width * 2),
            rows_per_image: Some(mosaic.height),
        },
        wgpu::Extent3d {
            width: mosaic.width,
            height: mosaic.height,
            depth_or_array_layers: 1,
        },
    );
    texture
}

/// The uniform of `develop.wgsl` (its `Develop`), in the bytes of the card. Behind X-Trans its
/// `sites` are the first four sites of the pattern, which the shader does not read, and its
/// `xtrans` the whole pattern ([`packed`]).
fn uniform(sensor: &Sensor, develop: &Develop, cfa: Cfa, area: Area) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(UNIFORM);
    let [red, green, blue] = develop.gains;
    floats(&mut bytes, sensor.levels.black);
    floats(&mut bytes, [red, green, blue, sensor.levels.white]);
    for row in develop.matrix {
        floats(&mut bytes, [row[0], row[1], row[2], 0.0]);
    }
    words(
        &mut bytes,
        cfa.sites().map(|channel| channel.index() as u32),
    );
    let recover = u32::from(develop.highlights == Highlights::Recover);
    words(&mut bytes, [area.left, area.top, recover, 0]);
    let xtrans = u32::from(cfa.xtrans().is_some());
    words(&mut bytes, [area.width, area.height, xtrans, 0]);
    words(&mut bytes, packed(cfa));
    bytes
}

/// The colours of the 36 sites of an X-Trans pattern, row after row, two bits a site (0 red,
/// 1 green, 2 blue) from the lowest, sixteen sites a word; nothing of a Bayer pattern.
fn packed(cfa: Cfa) -> [u32; 4] {
    let mut words = [0_u32; 4];
    if let Some(pattern) = cfa.xtrans() {
        for site in 0..36 {
            let colour = pattern.channel(site % 6, site / 6).index() as u32;
            words[site / 16] |= colour << ((site % 16) * 2);
        }
    }
    words
}

/// A vector of four floats, in the bytes of the card.
fn floats(bytes: &mut Vec<u8>, values: [f32; 4]) {
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
}

/// A vector of four words, in the bytes of the card.
fn words(bytes: &mut Vec<u8>, values: [u32; 4]) {
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour::IDENTITY;
    use crate::mosaic::{Channel, SensorLevels, XTrans};
    use crate::CameraColour;

    #[test]
    fn the_uniform_is_laid_out_as_the_shader_reads_it() {
        let sensor = Sensor {
            levels: SensorLevels {
                black: [1.0, 2.0, 3.0, 4.0],
                white: 1000.0,
            },
            linearization: None,
            area: None,
            as_shot: [1.0; 3],
            colour: CameraColour::ToXyzD65(IDENTITY),
            gain: 1.0,
        };
        let develop = Develop {
            gains: [2.0, 1.0, 1.5],
            highlights: Highlights::Recover,
            demosaic: Demosaic::Menon,
            matrix: [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]],
        };
        let area = Area {
            left: 1,
            top: 3,
            width: 20,
            height: 10,
        };
        let bytes = uniform(&sensor, &develop, Cfa::Grbg, area);
        assert_eq!(bytes.len(), UNIFORM);
        let float = |at: usize| {
            f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let word = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        assert_eq!([0, 4, 8, 12].map(float), [1.0, 2.0, 3.0, 4.0]);
        assert_eq!([16, 20, 24, 28].map(float), [2.0, 1.0, 1.5, 1000.0]);
        assert_eq!([32, 36, 40].map(float), [1.0, 2.0, 3.0]);
        assert_eq!([48, 52, 56].map(float), [4.0, 5.0, 6.0]);
        assert_eq!([64, 68, 72].map(float), [7.0, 8.0, 9.0]);
        // Green, red, blue, green.
        assert_eq!([80, 84, 88, 92].map(word), [1, 0, 2, 1]);
        assert_eq!([96, 100, 104].map(word), [1, 3, 1]);
        assert_eq!([112, 116, 120].map(word), [20, 10, 0]);
        assert_eq!([128, 132, 136, 140].map(word), [0; 4]);
    }

    #[test]
    fn an_xtrans_pattern_is_handed_to_the_shader_two_bits_a_site() {
        let letters = ["ggrggb", "ggbggr", "brgrbg", "ggbggr", "ggrggb", "rbgbrg"];
        let rows: [[Channel; 6]; 6] = letters.map(|row| {
            let bytes = row.as_bytes();
            std::array::from_fn(|at| match bytes[at] {
                b'r' => Channel::Red,
                b'g' => Channel::Green,
                _ => Channel::Blue,
            })
        });
        let cfa = Cfa::XTrans(XTrans::new(rows).unwrap());
        let words = packed(cfa);
        for site in 0..36_usize {
            let colour = (words[site / 16] >> ((site % 16) * 2)) & 3;
            assert_eq!(
                colour as usize,
                cfa.channel(site % 6, site / 6).index(),
                "{site}"
            );
        }
        assert_eq!(words[2] >> 8, 0);
        assert_eq!(words[3], 0);
        let sensor = Sensor {
            levels: SensorLevels::uniform(0.0, 1.0),
            linearization: None,
            area: None,
            as_shot: [1.0; 3],
            colour: CameraColour::ToXyzD65(IDENTITY),
            gain: 1.0,
        };
        let develop = Develop {
            gains: [1.0; 3],
            highlights: Highlights::Clip,
            demosaic: Demosaic::Menon,
            matrix: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        };
        let area = Area {
            left: 0,
            top: 0,
            width: 12,
            height: 12,
        };
        let bytes = uniform(&sensor, &develop, cfa, area);
        let word = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        assert_eq!([112, 116, 120].map(word), [12, 12, 1]);
        assert_eq!([128, 132, 136, 140].map(word), words);
    }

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
    fn the_shader_of_the_developing_is_wgsl_that_the_card_takes() {
        validated(SHADER).unwrap_or_else(|why| panic!("{why}"));
    }

    #[test]
    fn every_pass_has_a_shader_of_its_name_and_each_demosaic_ends_in_the_picture() {
        for (at, pass) in Pass::ALL.into_iter().enumerate() {
            assert_eq!(pass as usize, at);
            let entry = format!("fn {}(", pass.entry());
            assert!(SHADER.contains(&entry), "{entry}");
        }
        for demosaic in Demosaic::ALL {
            for xtrans in [false, true] {
                let passes = Pass::of(demosaic, xtrans);
                assert_eq!(passes.last().copied().map(Pass::target), Some(OUTPUT));
                // Each pass but the last draws into a texture between them, of its format.
                for (at, pass) in passes.iter().enumerate().take(passes.len() - 1) {
                    let between = Pass::between(demosaic, xtrans);
                    assert_eq!(pass.target(), between[at % between.len()], "{pass:?}");
                }
            }
        }
    }
}
