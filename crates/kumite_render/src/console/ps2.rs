//! The PS2 game's models (engine addition, `formats::palette_model`): a pipeline family of its own, so
//! every draw of the main game keeps its shaders bit for bit.
//!
//! State: presentation (reads the state, never writes it)
//!
//! `ConsolePass::upload_ps2` makes a `Ps2Model` (vertices in the glTF layout, its draws with their blend, filter and
//! lighting, its textures with the material's filter: decoded from sRGB for the lit draws, their stored values as the
//! GS filters them for the unlit); `set_ps2_instance` places one
//! for a frame with its joint palette (up to `MAX_JOINTS`: the PS2 fighters have ~130 bones, past the main pipeline's
//! 64) and its light; `frame_ps2` draws a list of them into the window with a depth buffer of its own, the opaque and
//! masked draws of every model first, then the blended and added ones in the list's order, then a 2D layer of
//! coloured rectangles (`Rect`, window pixels: text and panels), and presents. Shaders: `shaders/ps2.wgsl`.

use super::{ConsolePass, Target};
use glam::Mat4;
use kumite_assets::console::formats::palette_model::{Blend, PaletteModel};
pub use kumite_assets::console::output::gpu::{Ps2Light, Quad2, QuadBlend, Rect};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

/// The joint palette's size (`shaders/ps2.wgsl`, `formats::palette_model::MAX_PALETTE`): 192 × 64 bytes keeps an
/// instance's uniform under WebGL2's 16 KiB.
pub const MAX_JOINTS: usize = 192;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    view_proj: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    light: [f32; 4],
    params: [f32; 4],
    game: [[f32; 4]; 8],
}

/// What a draw sees of the instances' buffer: the uniform and the whole palette (`shaders/ps2.wgsl`'s `Inst`).
const INSTANCE_BYTES: usize = size_of::<Uniform>() + MAX_JOINTS * size_of::<Mat4>();

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FlatVertex {
    pos: [f32; 2],
    col: [f32; 4],
}

/// A 2D quad's texture on the GS (`ConsolePass::ps2_texture`).
pub struct Ps2Texture {
    bind: wgpu::BindGroup,
    pub bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct QuadVertex {
    /// clip space, its depth (0 the nearest)
    pos: [f32; 3],
    uv: [f32; 2],
    col: [f32; 4],
}

#[derive(Clone, Copy)]
struct Ps2Draw {
    first: u32,
    count: u32,
    /// texture slot: None = white
    tex: Option<usize>,
    nearest: bool,
    blend: Blend,
    lit: bool,
}

pub struct Ps2Model {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    draws: Vec<Ps2Draw>,
    /// the palette's joints its vertices name
    joints: usize,
    /// per image: [for the unlit draws (its stored values), for the lit ones (decoded from sRGB)], each [bilinear, nearest]
    textures: Vec<[Option<[wgpu::BindGroup; 2]>; 2]>,
    /// GPU bytes (textures, buffers)
    pub bytes: [u64; 2],
}

/// Where a model is drawn: its uniform and its palette, on the GPU with the frame that draws it.
#[derive(Default)]
pub struct Ps2Instance {
    uniform: Option<Uniform>,
    joints: Vec<Mat4>,
}

/// The frame's instances one after another, each with no more joints than its model has: one upload a frame.
struct Instances {
    buf: wgpu::Buffer,
    /// what a draw sees, by its offset (made when an instance first lies there)
    binds: HashMap<u32, wgpu::BindGroup>,
}

/// `inst` for a model of `joints` joints, appended to `bytes`: its offset, a multiple of `align`.
fn pack(bytes: &mut Vec<u8>, inst: &Ps2Instance, joints: usize, align: usize) -> u32 {
    bytes.resize(bytes.len().next_multiple_of(align), 0);
    let at = bytes.len();
    bytes.extend_from_slice(bytemuck::bytes_of(&inst.uniform.unwrap_or_else(bytemuck::Zeroable::zeroed)));
    let given = &inst.joints[..inst.joints.len().min(joints)];
    bytes.extend_from_slice(bytemuck::cast_slice(given));
    // (a joint not given stands still)
    for _ in given.len()..joints {
        bytes.extend_from_slice(bytemuck::bytes_of(&Mat4::IDENTITY));
    }
    at as u32
}

/// The pipelines (per blend × [unlit, lit]), the 2D layer's, the layouts, samplers, the white texture and the depth
/// buffer (made for the window's size).
pub(super) struct Ps2Pipes {
    pipes: Vec<[wgpu::RenderPipeline; 2]>,
    flat: wgpu::RenderPipeline,
    inst_layout: wgpu::BindGroupLayout,
    instances: Option<Instances>,
    tex_layout: wgpu::BindGroupLayout,
    linear: wgpu::Sampler,
    nearest: wgpu::Sampler,
    white: wgpu::BindGroup,
    depth: Option<([u32; 2], wgpu::TextureView)>,
    flat_buf: Option<wgpu::Buffer>,
    /// the 2D quads: `QUAD_PIPES`; their vertices; the white texture (gamma)
    quad_pipes: Vec<wgpu::RenderPipeline>,
    quad_buf: Option<wgpu::Buffer>,
    /// the next frame's quads' depths (`ConsolePass::ps2_depths`)
    depths: Vec<f32>,
    /// `Blend::Alpha` as `ConsolePass::ps2_once` says, [unlit, lit]; and the next frame's items drawn so
    once_pipes: [wgpu::RenderPipeline; 2],
    once: Vec<u32>,
    quad_white: wgpu::BindGroup,
}

/// The 2D quads' pipelines: the fragment stage and how its colour goes over what is there. 0 opaque, 1 blended, 2 added,
/// 3 taken away; 4 and 5 after 1 where the alpha is past 1.
const QUAD_PIPES: [(&str, Option<(wgpu::BlendFactor, wgpu::BlendFactor, wgpu::BlendOperation)>); 6] = {
    use wgpu::{BlendFactor as F, BlendOperation as O};
    [
        ("fs_quad", None),
        ("fs_quad_alpha", Some((F::SrcAlpha, F::OneMinusSrcAlpha, O::Add))),
        ("fs_quad_add", Some((F::One, F::One, O::Add))),
        ("fs_quad_add", Some((F::One, F::One, O::ReverseSubtract))),
        ("fs_quad_past", Some((F::One, F::SrcAlpha, O::Subtract))),
        ("fs_quad_rest", Some((F::One, F::One, O::Add))),
    ]
};

fn blend_index(b: Blend) -> usize {
    match b {
        Blend::Opaque => 0,
        Blend::Mask => 1,
        Blend::Alpha => 2,
        Blend::Add => 3,
        Blend::Sub => 4,
        Blend::Over => 5,
    }
}

impl Ps2Pipes {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Ps2Pipes {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("ps2"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/ps2.wgsl").into()) });
        let inst_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ps2 instance"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ps2 texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("ps2"), bind_group_layouts: &[Some(&inst_layout), Some(&tex_layout)], immediate_size: 0 });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4, 4 => Uint32x4, 5 => Float32x4];
        let vlayout =
            wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<kumite_assets::console::formats::gltf_model::Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs };
        // (the GS's destination alpha bit: a solid surface sets the mark, the pass's reference; once a pixel: only where
        // nothing was marked, then marked)
        let mark = wgpu::StencilFaceState { pass_op: wgpu::StencilOperation::Replace, ..Default::default() };
        let first = wgpu::StencilFaceState { compare: wgpu::CompareFunction::Equal, pass_op: wgpu::StencilOperation::IncrementClamp, ..Default::default() };
        let pipe = |b: Blend, lit: bool, once: bool| {
            let fs = match (b, lit) {
                (Blend::Mask, false) => "fs_mask",
                (Blend::Mask, true) => "fs_lit_mask",
                (Blend::Over, false) => "fs_over",
                (Blend::Over, true) => "fs_lit_over",
                (Blend::Add | Blend::Sub, false) => "fs_add",
                (_, false) => "fs",
                (_, true) => "fs_lit",
            };
            let blend = match b {
                Blend::Opaque | Blend::Mask => None,
                Blend::Alpha | Blend::Over => Some(wgpu::BlendState::ALPHA_BLENDING),
                Blend::Add | Blend::Sub => Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: if lit { wgpu::BlendFactor::SrcAlpha } else { wgpu::BlendFactor::One },
                        dst_factor: wgpu::BlendFactor::One,
                        operation: if b == Blend::Sub { wgpu::BlendOperation::ReverseSubtract } else { wgpu::BlendOperation::Add },
                    },
                    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
                }),
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ps2"),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), buffers: &[Some(vlayout.clone())], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: depth_format(device),
                    depth_write_enabled: Some(matches!(b, Blend::Opaque | Blend::Mask | Blend::Over)),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: match b {
                        _ if once => wgpu::StencilState { front: first, back: first, read_mask: 0xff, write_mask: 0xff },
                        Blend::Opaque | Blend::Mask => wgpu::StencilState { front: mark, back: mark, read_mask: 0xff, write_mask: 0xff },
                        _ => Default::default(),
                    },
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipes = [Blend::Opaque, Blend::Mask, Blend::Alpha, Blend::Add, Blend::Sub, Blend::Over].iter().map(|&b| [false, true].map(|lit| pipe(b, lit, false))).collect();
        let once_pipes = [false, true].map(|lit| pipe(Blend::Alpha, lit, true));
        let quad_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ps2 quad"),
            // group 1 as the models' textures (the shader module is shared); group 0 unused
            bind_group_layouts: &[None, Some(&tex_layout)],
            immediate_size: 0,
        });
        let flat_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("ps2 flat"), bind_group_layouts: &[], immediate_size: 0 });
        let fattrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4];
        let flat = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ps2 flat"),
            layout: Some(&flat_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_flat"),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<FlatVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &fattrs })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_flat"),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format(device),
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = |f: wgpu::FilterMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("ps2"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: f,
                min_filter: f,
                ..Default::default()
            })
        };
        let (linear, nearest) = (sampler(wgpu::FilterMode::Linear), sampler(wgpu::FilterMode::Nearest));
        let white = super::targets::make_texture(device, queue, &tex_layout, &linear, 1, 1, &[255; 4]);
        let qattrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4];
        let lin = !format.has_srgb_suffix();
        let quad_pipes = QUAD_PIPES
            .iter()
            .map(|&(fragment, blend)| {
                let blend = blend.map(|(src_factor, dst_factor, operation)| wgpu::BlendState {
                    color: wgpu::BlendComponent { src_factor, dst_factor, operation },
                    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
                });
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("ps2 quad"),
                    layout: Some(&quad_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_quad"),
                        buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<QuadVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &qattrs })],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(fragment),
                        targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                        compilation_options: wgpu::PipelineCompilationOptions { constants: &[("LINEAR", f64::from(u8::from(!lin)))], ..Default::default() },
                    }),
                    primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: depth_format(device),
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                })
            })
            .collect();
        let quad_white = Self::texture_gamma(device, queue, &tex_layout, &nearest, 1, 1, &[255; 4]);
        Ps2Pipes {
            pipes,
            flat,
            inst_layout,
            instances: None,
            tex_layout,
            linear,
            nearest,
            white,
            depth: None,
            flat_buf: None,
            quad_pipes,
            quad_buf: None,
            depths: Vec::new(),
            once_pipes,
            once: Vec::new(),
            quad_white,
        }
    }

    /// A texture kept in gamma (the GS's colours, modulated as they are).
    fn texture_gamma(device: &wgpu::Device, queue: &wgpu::Queue, layout: &wgpu::BindGroupLayout, sampler: &wgpu::Sampler, w: u32, h: u32, rgba: &[u8]) -> wgpu::BindGroup {
        let tex = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("ps2 2d"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                texture_binding_view_dimension: None,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            rgba,
        );
        let view = tex.create_view(&Default::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ps2 2d"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            ],
        })
    }
}

/// The PS2 pictures' depth buffer: always with stencil bits (`ConsolePass::ps2_once`). Not every phone has them beside
/// 32-bit depth; beside 24 bits, the GS's own depth, every device does.
pub(super) fn depth_format(device: &wgpu::Device) -> wgpu::TextureFormat {
    if device.features().contains(wgpu::Features::DEPTH32FLOAT_STENCIL8) {
        wgpu::TextureFormat::Depth32FloatStencil8
    } else {
        wgpu::TextureFormat::Depth24PlusStencil8
    }
}

impl ConsolePass {
    fn ps2(&mut self) -> &mut Ps2Pipes {
        let (device, queue, format) = (&self.engine.device, &self.engine.queue, self.engine.config.format);
        self.ps2.get_or_insert_with(|| Ps2Pipes::new(device, queue, format))
    }

    /// A PS2 model on the GPU (module header).
    pub fn upload_ps2(&mut self, m: &PaletteModel) -> Ps2Model {
        self.ps2();
        let p = self.ps2.as_ref().expect("made above");
        let vbuf =
            self.engine.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("ps2 vertices"), contents: bytemuck::cast_slice(&m.vertices), usage: wgpu::BufferUsages::VERTEX });
        let ibuf =
            self.engine.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("ps2 indices"), contents: bytemuck::cast_slice(&m.indices), usage: wgpu::BufferUsages::INDEX });
        let (device, queue) = (&self.engine.device, &self.engine.queue);
        let bind = |i: &kumite_assets::console::formats::gltf_model::Image, format| {
            let tex = device.create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: Some("ps2"),
                    size: wgpu::Extent3d { width: i.width, height: i.height, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    texture_binding_view_dimension: None,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &i.rgba,
            );
            let view = tex.create_view(&Default::default());
            [&p.linear, &p.nearest].map(|s| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("ps2"),
                    layout: &p.tex_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(s) },
                    ],
                })
            })
        };
        // (an image is on the GPU as its draws take it, twice if both kinds do)
        let mut tex = 0;
        let textures = m
            .images
            .iter()
            .enumerate()
            .map(|(n, i)| {
                [(true, wgpu::TextureFormat::Rgba8Unorm), (false, wgpu::TextureFormat::Rgba8UnormSrgb)].map(|(unlit, format)| {
                    m.draws.iter().any(|d| d.image == Some(n) && d.unlit == unlit).then(|| {
                        tex += 4 * u64::from(i.width) * u64::from(i.height);
                        bind(i, format)
                    })
                })
            })
            .collect();
        let draws = m.draws.iter().map(|d| Ps2Draw { first: d.first, count: d.count, tex: d.image.filter(|&i| i < m.images.len()), nearest: d.nearest, blend: d.blend, lit: !d.unlit }).collect();
        let joints = m.vertices.iter().flat_map(|v| v.joints).max().map_or(0, |j| (j as usize + 1).min(MAX_JOINTS));
        Ps2Model { bytes: [tex, vbuf.size() + ibuf.size()], vbuf, ibuf, draws, joints, textures }
    }

    /// A 2D quad's texture (RGBA8 in gamma; `nearest` or bilinear sampling).
    pub fn ps2_texture(&mut self, w: u32, h: u32, rgba: &[u8], nearest: bool) -> Ps2Texture {
        self.ps2();
        let p = self.ps2.as_ref().expect("made above");
        let bind = Ps2Pipes::texture_gamma(&self.engine.device, &self.engine.queue, &p.tex_layout, if nearest { &p.nearest } else { &p.linear }, w, h, rgba);
        Ps2Texture { bind, bytes: 4 * w as u64 * h as u64 }
    }

    /// Places `inst` for the next frame: its camera, model matrix, joint palette (past `MAX_JOINTS`: dropped) and light.
    pub fn set_ps2_instance(&self, inst: &mut Ps2Instance, view_proj: Mat4, model: Mat4, joints: &[Mat4], light: Ps2Light) {
        inst.uniform = Some(Uniform {
            view_proj: view_proj.to_cols_array_2d(),
            model: model.to_cols_array_2d(),
            light: [light.dir.x, light.dir.y, light.dir.z, 0.0],
            params: [light.ambient, light.diffuse, light.bright, if self.manual_srgb { 1.0 } else { 0.0 }],
            game: light.game,
        });
        inst.joints.clear();
        inst.joints.extend_from_slice(&joints[..joints.len().min(MAX_JOINTS)]);
    }

    /// One frame of PS2 models and the 2D layer, presented (module header). False when there was no surface texture
    /// (nothing drawn).
    pub fn frame_ps2(&mut self, items: &[(&Ps2Model, &Ps2Instance)], rects: &[Rect], clear: [f64; 3]) -> bool {
        self.frame_ps2_quads(items, &[], &[], None, rects, clear)
    }

    /// How far each of the next frame's quads is (0 the nearest, over everything, 1 the farthest): a nearer model hides
    /// it. Those not given: 0.
    pub fn ps2_depths(&mut self, depths: &[f32]) {
        self.ps2().depths = depths.to_vec();
    }

    /// The next frame's items (their numbers in its list) whose `Blend::Alpha` draws leave a pixel alone where one of
    /// them was drawn already: shadows whose parts lie over each other darken once (the GS's destination alpha test).
    /// Nor do they darken a solid surface without a texture.
    pub fn ps2_once(&mut self, items: &[u32]) {
        self.ps2().once = items.to_vec();
    }

    /// `frame_ps2` with 2D quads drawn after the models and before the rectangles, in their order (`Quad2`).
    /// `clip`: the quads' scissor (x0, y0, x1, y1 in window pixels; the GS's drawing area).
    pub fn frame_ps2_quads(&mut self, items: &[(&Ps2Model, &Ps2Instance)], quads: &[Quad2], textures: &[&Ps2Texture], clip: Option<[f32; 4]>, rects: &[Rect], clear: [f64; 3]) -> bool {
        let Some(out) = self.ps2_target() else { return false };
        let size = [self.engine.config.width.max(1), self.engine.config.height.max(1)];
        let manual = self.manual_srgb;
        let depth = self.ps2_depth(size);
        let p = self.ps2.as_mut().expect("made above");
        // the models' instances
        let align = self.engine.device.limits().min_uniform_buffer_offset_alignment as usize;
        let mut placed = Vec::new();
        let offsets: Vec<u32> = items.iter().map(|(m, inst)| pack(&mut placed, inst, m.joints, align)).collect();
        if !items.is_empty() {
            // (a draw's view reaches past the last one's joints)
            let need = (placed.len() + INSTANCE_BYTES) as u64;
            if p.instances.as_ref().is_none_or(|i| i.buf.size() < need) {
                let buf = self.engine.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("ps2 instances"),
                    size: need.next_power_of_two(),
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                p.instances = Some(Instances { buf, binds: HashMap::new() });
            }
            if let Some(Instances { buf, binds }) = &mut p.instances {
                self.engine.queue.write_buffer(buf, 0, &placed);
                for &offset in &offsets {
                    binds.entry(offset).or_insert_with(|| {
                        self.engine.device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("ps2 instance"),
                            layout: &p.inst_layout,
                            entries: &[wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: buf, offset: offset.into(), size: std::num::NonZeroU64::new(INSTANCE_BYTES as u64) }),
                            }],
                        })
                    });
                }
            }
        }
        // the 2D layer: two triangles per rectangle, window pixels → clip space; colours given in gamma space,
        // linearised for an sRGB surface
        let lin = |c: f32| if manual { c } else { c.powf(2.2) };
        let mut flat: Vec<FlatVertex> = Vec::with_capacity(rects.len() * 6);
        for r in rects {
            let x = |v: f32| v / size[0] as f32 * 2.0 - 1.0;
            let y = |v: f32| 1.0 - v / size[1] as f32 * 2.0;
            let col = [lin(r.col[0]), lin(r.col[1]), lin(r.col[2]), r.col[3]];
            let [x0, y0, x1, y1] = [x(r.r[0]), y(r.r[1]), x(r.r[2]), y(r.r[3])];
            for pos in [[x0, y0], [x1, y0], [x1, y1], [x0, y0], [x1, y1], [x0, y1]] {
                flat.push(FlatVertex { pos, col });
            }
        }
        let bytes: &[u8] = bytemuck::cast_slice(&flat);
        if !bytes.is_empty() && p.flat_buf.as_ref().is_none_or(|b| b.size() < bytes.len() as u64) {
            p.flat_buf = Some(self.engine.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ps2 flat"),
                size: (bytes.len() as u64).next_power_of_two().max(4096),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(b) = p.flat_buf.as_ref().filter(|_| !bytes.is_empty()) {
            self.engine.queue.write_buffer(b, 0, bytes);
        }
        // the 2D quads: two triangles each, window pixels → clip space
        let mut qv: Vec<QuadVertex> = Vec::with_capacity(quads.len() * 6);
        let (depths, once) = (std::mem::take(&mut p.depths), std::mem::take(&mut p.once));
        for (i, q) in quads.iter().enumerate() {
            let z = depths.get(i).copied().unwrap_or(0.0);
            let x = |v: f32| v / size[0] as f32 * 2.0 - 1.0;
            let y = |v: f32| 1.0 - v / size[1] as f32 * 2.0;
            let c: [QuadVertex; 4] = std::array::from_fn(|k| QuadVertex { pos: [x(q.xy[k][0]), y(q.xy[k][1]), z], uv: q.uv[k], col: q.col[k] });
            qv.extend([c[0], c[1], c[3], c[0], c[3], c[2]]);
        }
        let qbytes: &[u8] = bytemuck::cast_slice(&qv);
        if !qbytes.is_empty() && p.quad_buf.as_ref().is_none_or(|b| b.size() < qbytes.len() as u64) {
            p.quad_buf = Some(self.engine.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ps2 quads"),
                size: (qbytes.len() as u64).next_power_of_two().max(4096),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(b) = p.quad_buf.as_ref().filter(|_| !qbytes.is_empty()) {
            self.engine.queue.write_buffer(b, 0, qbytes);
        }
        let view = out.texture().create_view(&Default::default());
        let mut enc = self.engine.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("ps2 frame") });
        {
            let c = |v: f64| if manual { v } else { v.powf(2.2) };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ps2"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: c(clear[0]), g: c(clear[1]), b: c(clear[2]), a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: wgpu::StoreOp::Discard }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            // the models inside the quads' clip too (the PS2 game's 4:3 picture)
            if let Some(c) = clip {
                let x0 = (c[0].max(0.0) as u32).min(size[0] - 1);
                let y0 = (c[1].max(0.0) as u32).min(size[1] - 1);
                let x1 = (c[2].max(0.0) as u32).clamp(x0 + 1, size[0]);
                let y1 = (c[3].max(0.0) as u32).clamp(y0 + 1, size[1]);
                pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            }
            // the opaque and masked draws of every model (and the see-through ones that write their depth), then the blended and added ones
            for pass_blended in [false, true] {
                for (i, ((m, _), offset)) in items.iter().zip(&offsets).enumerate() {
                    let once = once.contains(&(i as u32));
                    let blended = |d: &&Ps2Draw| matches!(d.blend, Blend::Alpha | Blend::Add | Blend::Sub) == pass_blended;
                    let Some(bind) = p.instances.as_ref().and_then(|i| i.binds.get(offset)).filter(|_| m.draws.iter().any(|d| blended(&d))) else { continue };
                    pass.set_bind_group(0, bind, &[]);
                    pass.set_vertex_buffer(0, m.vbuf.slice(..));
                    pass.set_index_buffer(m.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    for d in m.draws.iter().filter(blended) {
                        pass.set_pipeline(&if once && d.blend == Blend::Alpha { &p.once_pipes } else { &p.pipes[blend_index(d.blend)] }[d.lit as usize]);
                        pass.set_stencil_reference(u32::from(d.tex.is_none() && !pass_blended));
                        let tex = d.tex.and_then(|t| m.textures[t][d.lit as usize].as_ref()).map_or(&p.white, |t| &t[d.nearest as usize]);
                        pass.set_bind_group(1, tex, &[]);
                        pass.draw_indexed(d.first..d.first + d.count, 0, 0..1);
                    }
                }
            }
            if let Some(b) = p.quad_buf.as_ref().filter(|_| !quads.is_empty()) {
                if let Some(c) = clip {
                    let x0 = (c[0].max(0.0) as u32).min(size[0] - 1);
                    let y0 = (c[1].max(0.0) as u32).min(size[1] - 1);
                    let x1 = (c[2].max(0.0) as u32).clamp(x0 + 1, size[0]);
                    let y1 = (c[3].max(0.0) as u32).clamp(y0 + 1, size[1]);
                    pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                }
                pass.set_vertex_buffer(0, b.slice(..qbytes.len() as u64));
                for (k, q) in quads.iter().enumerate() {
                    let pipes: &[usize] = match q.blend {
                        QuadBlend::Opaque => &[0],
                        QuadBlend::Alpha if q.col.iter().any(|c| c[3] > 1.0) => &[1, 4, 5],
                        QuadBlend::Alpha => &[1],
                        QuadBlend::Add => &[2],
                        QuadBlend::Sub => &[3],
                    };
                    let t = q.tex.and_then(|i| textures.get(i)).map_or(&p.quad_white, |t| &t.bind);
                    pass.set_bind_group(1, t, &[]);
                    for &pipe in pipes {
                        pass.set_pipeline(&p.quad_pipes[pipe]);
                        pass.draw(6 * k as u32..6 * k as u32 + 6, 0..1);
                    }
                }
                pass.set_scissor_rect(0, 0, size[0], size[1]);
            }
            if let Some(b) = p.flat_buf.as_ref().filter(|_| !flat.is_empty()) {
                pass.set_pipeline(&p.flat);
                pass.set_vertex_buffer(0, b.slice(..bytes.len() as u64));
                pass.draw(0..flat.len() as u32, 0..1);
            }
        }
        self.ps2_finish(enc, out);
        true
    }

    /// What the next frame is drawn into. None: nothing to draw into.
    pub(super) fn ps2_target(&mut self) -> Option<Target> {
        if !self.acquire() || self.out.is_none() {
            // no surface (the window hidden): the writes the caller queued this frame (instances' uniforms, new
            // textures) flushed all the same, else wgpu keeps their staging memory until a submit, frame after frame
            self.engine.queue.submit(std::iter::empty());
            let _ = self.engine.device.poll(wgpu::PollType::Poll);
            return None;
        }
        self.out.take()
    }

    /// The depth buffer for a frame of `size`.
    pub(super) fn ps2_depth(&mut self, size: [u32; 2]) -> wgpu::TextureView {
        self.ps2();
        let (p, device) = (self.ps2.as_mut().expect("made above"), &self.engine.device);
        if p.depth.as_ref().is_none_or(|(s, _)| *s != size) {
            p.depth = None;
        }
        let make = || {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ps2 depth"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: depth_format(device),
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                texture_binding_view_dimension: None,
                view_formats: &[],
            });
            (size, texture.create_view(&Default::default()))
        };
        p.depth.get_or_insert_with(make).1.clone()
    }

    /// Submit a frame drawn into `out`, and show it.
    pub(super) fn ps2_finish(&mut self, mut enc: wgpu::CommandEncoder, out: Target) {
        // a debug capture: the frame copied out before it is presented
        let (w, h) = (self.engine.config.width, self.engine.config.height);
        let row = (w * 4).div_ceil(256) * 256;
        let readback = (std::mem::take(&mut self.ps2_capture) && self.engine.config.usage.contains(wgpu::TextureUsages::COPY_SRC)).then(|| {
            let buf = self.engine.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: (row * h) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            enc.copy_texture_to_buffer(
                out.texture().as_image_copy(),
                wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            buf
        });
        // the windowless renderer: the frame copied into its next readback buffer (`offscreen`, a video's frames)
        #[cfg(not(target_arch = "wasm32"))]
        let video = self.offscreen.as_mut().and_then(|o| o.copy(&mut enc, out.texture()));
        #[cfg_attr(target_arch = "wasm32", allow(unused_variables))]
        let submitted = self.engine.queue.submit([enc.finish()]);
        #[cfg(not(target_arch = "wasm32"))]
        if let (Some(o), Some(k)) = (&mut self.offscreen, video) {
            o.submitted(k, submitted);
        }
        if let Target::Surface(t) = out {
            self.engine.present(t);
        }
        let _ = self.engine.device.poll(wgpu::PollType::Poll);
        if let Some(buf) = readback {
            self.ps2_shot = self.read_rgba(&buf, w, h, row);
        }
    }

    /// A read-back buffer of the surface (`row` bytes a line) as RGBA8.
    fn read_rgba(&self, buf: &wgpu::Buffer, w: u32, h: u32, row: u32) -> Option<(u32, u32, Vec<u8>)> {
        let (tx, rx) = std::sync::mpsc::channel();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.engine.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().ok()?.ok()?;
        let data = buf.slice(..).get_mapped_range().ok()?;
        let bgra = matches!(self.engine.config.format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let line = &data[(y * row) as usize..(y * row + w * 4) as usize];
            for px in line.as_chunks::<4>().0 {
                if bgra {
                    rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
                } else {
                    rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
            }
        }
        Some((w, h, rgba))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use kumite_assets::console::formats::{
        gltf_model::{Image, Vertex},
        palette_model::Draw,
    };

    #[test]
    fn a_shadows_parts_darken_once() {
        let Ok(r) = crate::Renderer::headless(16, 16) else {
            eprintln!("headless GPU unavailable");
            return;
        };
        let pass = &mut ConsolePass::beside(&r);
        // a square over the whole picture, half black
        let corner = |[x, y]: [f32; 2]| Vertex { pos: [x, y, 0.5], normal: [0.; 3], uv: [0.; 2], color: [0., 0., 0., 0.5], joints: [0; 4], weights: [1., 0., 0., 0.] };
        let model = PaletteModel {
            vertices: [[-1., -1.], [1., -1.], [-1., 1.], [1., 1.]].map(corner).to_vec(),
            indices: vec![0, 1, 2, 2, 1, 3],
            draws: vec![Draw { first: 0, count: 6, image: None, blend: Blend::Alpha, nearest: false, unlit: true }],
            images: vec![],
            nodes: vec![],
            skins: vec![],
            clips: Default::default(),
            clip_names: vec![],
            palette: 1,
        };
        let model = pass.upload_ps2(&model);
        let mut inst = Ps2Instance::default();
        pass.set_ps2_instance(&mut inst, Mat4::IDENTITY, Mat4::IDENTITY, &[Mat4::IDENTITY], Ps2Light { ambient: 1., bright: 1., ..Default::default() });
        let mut shown = |once: &[u32]| {
            pass.ps2_once(once);
            pass.ps2_capture = true;
            assert!(pass.frame_ps2_quads(&[(&model, &inst); 3], &[], &[], None, &[], [0.8; 3]));
            pass.ps2_shot.take().unwrap().2[(8 * 16 + 8) * 4]
        };
        let near = |a: u8, b: f32| assert!((f32::from(a) - b * 255.).abs() <= 2., "{a} {b}");
        near(shown(&[]), 0.1);
        near(shown(&[0, 1, 2]), 0.4);
        // (the third is no shadow; and it was for that frame only)
        near(shown(&[0, 1]), 0.2);
        near(shown(&[]), 0.1);
        // the instance's alpha in place of the vertices'
        let mut game = [[0.; 4]; 8];
        game[7][3] = 0.25;
        pass.set_ps2_instance(&mut inst, Mat4::IDENTITY, Mat4::IDENTITY, &[Mat4::IDENTITY], Ps2Light { ambient: 1., bright: 1., game, ..Default::default() });
        pass.ps2_capture = true;
        assert!(pass.frame_ps2_quads(&[(&model, &inst)], &[], &[], None, &[], [0.8; 3]));
        near(pass.ps2_shot.take().unwrap().2[(8 * 16 + 8) * 4], 0.6);
        // no shadow on a solid surface without a texture (0.2 grey behind, in the picture of 0.8); one with is darkened
        let solid = |image: Option<usize>| PaletteModel {
            vertices: [[-1., -1.], [1., -1.], [-1., 1.], [1., 1.]].map(|p| Vertex { color: [0.2, 0.2, 0.2, 1.], ..corner(p) }).to_vec(),
            indices: vec![0, 1, 2, 2, 1, 3],
            draws: vec![Draw { first: 0, count: 6, image, blend: Blend::Opaque, nearest: false, unlit: true }],
            images: vec![Image { name: String::new(), width: 1, height: 1, rgba: vec![255; 4] }],
            nodes: vec![],
            skins: vec![],
            clips: Default::default(),
            clip_names: vec![],
            palette: 1,
        };
        let mut plain = Ps2Instance::default();
        pass.set_ps2_instance(&mut plain, Mat4::IDENTITY, Mat4::IDENTITY, &[Mat4::IDENTITY], Ps2Light { ambient: 1., bright: 1., ..Default::default() });
        for (image, left) in [(None, 0.2), (Some(0), 0.15)] {
            let floor = pass.upload_ps2(&solid(image));
            pass.ps2_once(&[1]);
            pass.ps2_capture = true;
            assert!(pass.frame_ps2_quads(&[(&floor, &plain), (&model, &inst)], &[], &[], None, &[], [0.8; 3]));
            near(pass.ps2_shot.take().unwrap().2[(8 * 16 + 8) * 4], left);
        }
        // half in a white fog (1 deep: 0.25 + 0.25 / 1 of its own colour left)
        game[7] = [2., 1., 2., 0.];
        let fog = Ps2Light { dir: glam::Vec3::ONE, ambient: 0.25, diffuse: 0.25, bright: 1., game };
        pass.set_ps2_instance(&mut inst, Mat4::IDENTITY, Mat4::IDENTITY, &[Mat4::IDENTITY], fog);
        pass.ps2_capture = true;
        assert!(pass.frame_ps2_quads(&[(&model, &inst)], &[], &[], None, &[], [0.8; 3]));
        near(pass.ps2_shot.take().unwrap().2[(8 * 16 + 8) * 4], 0.65);
        // the texture (black, then white) moved by half of it, not in the fog
        let mut split = solid(Some(0));
        split.images[0] = Image { name: String::new(), width: 2, height: 1, rgba: vec![0, 0, 0, 255, 255, 255, 255, 255] };
        split.vertices.iter_mut().for_each(|v| v.uv = [0.25, 0.5]);
        let split = pass.upload_ps2(&split);
        for (u, left) in [(0., 0.), (0.5, 0.2)] {
            game[0][3] = u;
            pass.set_ps2_instance(&mut inst, Mat4::IDENTITY, Mat4::IDENTITY, &[Mat4::IDENTITY], Ps2Light { ambient: 1., diffuse: 0., bright: 1., game, ..fog });
            pass.ps2_capture = true;
            assert!(pass.frame_ps2_quads(&[(&split, &inst)], &[], &[], None, &[], [0.8; 3]));
            near(pass.ps2_shot.take().unwrap().2[(8 * 16 + 8) * 4], left);
        }
    }

    #[test]
    fn a_quads_alpha_goes_past_one() {
        let Ok(r) = crate::Renderer::headless(16, 16) else {
            eprintln!("headless GPU unavailable");
            return;
        };
        let pass = &mut ConsolePass::beside(&r);
        let mut shown = |grey: f32, alpha: f32, blend: QuadBlend| {
            let xy = [[0., 0.], [16., 0.], [0., 16.], [16., 16.]];
            pass.ps2_capture = true;
            assert!(pass.frame_ps2_quads(&[], &[Quad2 { xy, uv: [[0.; 2]; 4], col: [[grey, grey, grey, alpha]; 4], tex: None, blend }], &[], None, &[], [0.4; 3]));
            pass.ps2_shot.take().unwrap().2[(8 * 16 + 8) * 4]
        };
        let near = |a: u8, b: f32| assert!((f32::from(a) - b * 255.).abs() <= 2., "{a} {b}");
        // (Cs - Cd) x A + Cd
        near(shown(0.6, 0.5, QuadBlend::Alpha), 0.5);
        near(shown(0.6, 1.5, QuadBlend::Alpha), 0.7);
        near(shown(0.75, 1.5, QuadBlend::Alpha), 0.925);
        near(shown(0.1, 1.5, QuadBlend::Alpha), 0.);
        near(shown(0.2, 1.75, QuadBlend::Add), 0.75);
        near(shown(0.1, 1.75, QuadBlend::Sub), 0.225);
    }

    #[test]
    fn an_added_models_alpha_goes_past_one() {
        let Ok(r) = crate::Renderer::headless(16, 16) else {
            eprintln!("headless GPU unavailable");
            return;
        };
        let pass = &mut ConsolePass::beside(&r);
        let corner = |[x, y]: [f32; 2]| Vertex { pos: [x, y, 0.5], normal: [0.; 3], uv: [0.; 2], color: [0.2, 0.2, 0.2, 1.75], joints: [0; 4], weights: [1., 0., 0., 0.] };
        let model = PaletteModel {
            vertices: [[-1., -1.], [1., -1.], [-1., 1.], [1., 1.]].map(corner).to_vec(),
            indices: vec![0, 1, 2, 2, 1, 3],
            draws: vec![Draw { first: 0, count: 6, image: None, blend: Blend::Add, nearest: false, unlit: true }],
            images: vec![],
            nodes: vec![],
            skins: vec![],
            clips: Default::default(),
            clip_names: vec![],
            palette: 1,
        };
        let model = pass.upload_ps2(&model);
        let mut inst = Ps2Instance::default();
        pass.set_ps2_instance(&mut inst, Mat4::IDENTITY, Mat4::IDENTITY, &[Mat4::IDENTITY], Ps2Light { ambient: 1., bright: 1., ..Default::default() });
        pass.ps2_capture = true;
        assert!(pass.frame_ps2(&[(&model, &inst)], &[], [0.4; 3]));
        let shown = pass.ps2_shot.take().unwrap().2[(8 * 16 + 8) * 4];
        assert!((f32::from(shown) - 0.75 * 255.).abs() <= 2., "{shown}");
    }

    #[test]
    fn an_instance_takes_its_models_joints() {
        let two = Mat4::from_scale(glam::Vec3::splat(2.0));
        let inst = |joints: &[Mat4]| Ps2Instance { uniform: Some(Uniform { params: [7.0; 4], ..bytemuck::Zeroable::zeroed() }), joints: joints.to_vec() };
        let mut bytes = Vec::new();
        let head = size_of::<Uniform>();
        // more joints than the model names, then fewer
        assert_eq!(pack(&mut bytes, &inst(&[two; 3]), 1, 256), 0);
        assert_eq!(bytes.len(), head + 64);
        let at = pack(&mut bytes, &inst(&[two]), 2, 256) as usize;
        assert_eq!(at, (head + 64).next_multiple_of(256));
        assert_eq!(bytes[at + head..], *bytemuck::cast_slice::<Mat4, u8>(&[two, Mat4::IDENTITY]));
        assert_eq!(bytes[at..at + head], bytes[..head]);
    }
}
