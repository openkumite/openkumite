//! Triangles as the PS2's GS draws them, for a game that makes them itself (`kumite_sdk::console::GsFrame`): in their
//! order, with its texture functions, its alpha test, its blending and its depth test (the nearer the larger).
//!
//! State: presentation (reads the state, never writes it)
//!
//! The picture's alpha is the last drawn pixel's, as in the GS's memory: `GsDraw::once` reads it.
use super::ConsolePass;
pub use kumite_assets::console::output::gpu::{GsBlend, GsDepth, GsDraw, GsLook, GsVertex};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

/// A texture ([`ConsolePass::gs_texture`]).
pub struct GsTexture(wgpu::BindGroup);

/// What a pipeline is made for.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Kind {
    blend: GsBlend,
    fix: bool,
    once: bool,
    depth: GsDepth,
    depth_write: bool,
}

pub(super) struct GsPipes {
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    textures: wgpu::BindGroupLayout,
    /// By clamp across (1), clamp down (2), nearest (4).
    samplers: Vec<wgpu::BindGroup>,
    white: wgpu::BindGroup,
    pipes: HashMap<Kind, wgpu::RenderPipeline>,
    vertices: Option<wgpu::Buffer>,
    indices: Option<wgpu::Buffer>,
}

impl GsPipes {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("gs"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/gs.wgsl").into()) });
        let group = |ty| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("gs"),
                entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None }],
            })
        };
        let textures = group(wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false });
        let sampler = group(wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering));
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("gs"), bind_group_layouts: &[Some(&textures), Some(&sampler)], immediate_size: 0 });
        let samplers = (0..8)
            .map(|k| {
                let edge = |bit: usize| if k & bit != 0 { wgpu::AddressMode::ClampToEdge } else { wgpu::AddressMode::Repeat };
                let filter = if k & 4 != 0 { wgpu::FilterMode::Nearest } else { wgpu::FilterMode::Linear };
                let s = device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("gs"),
                    address_mode_u: edge(1),
                    address_mode_v: edge(2),
                    mag_filter: filter,
                    min_filter: filter,
                    ..Default::default()
                });
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("gs"),
                    layout: &sampler,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Sampler(&s) }],
                })
            })
            .collect();
        let white = Self::texture(device, queue, &textures, [1, 1], &[255; 4]);
        Self { shader, layout, textures, samplers, white, pipes: HashMap::new(), vertices: None, indices: None }
    }

    fn texture(device: &wgpu::Device, queue: &wgpu::Queue, layout: &wgpu::BindGroupLayout, [width, height]: [u32; 2], rgba: &[u8]) -> wgpu::BindGroup {
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("gs"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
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
        let view = texture.create_view(&Default::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("gs"), layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }] })
    }

    /// Make the pipeline for `kind`, if it is not there.
    fn prepare(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, kind: Kind) {
        if self.pipes.contains_key(&kind) {
            return;
        }
        use wgpu::{BlendFactor::*, BlendOperation::*};
        // (without a fixed alpha the shader has multiplied by the pixel's)
        let source = match (kind.once, kind.fix) {
            (true, _) => OneMinusDstAlpha,
            (false, true) => Constant,
            (false, false) => One,
        };
        let color = |src_factor, dst_factor, operation| wgpu::BlendComponent { src_factor, dst_factor, operation };
        let color = match kind.blend {
            GsBlend::Opaque | GsBlend::Keep => color(One, Zero, Add),
            GsBlend::Over => color(if kind.fix { Constant } else { One }, if kind.fix { OneMinusConstant } else { OneMinusSrcAlpha }, Add),
            GsBlend::Add => color(source, One, Add),
            GsBlend::Sub => color(source, One, ReverseSubtract),
            GsBlend::Scale => color(Zero, if kind.fix { Constant } else { SrcAlpha }, Add),
        };
        let blend = wgpu::BlendState { color, alpha: wgpu::BlendComponent { src_factor: One, dst_factor: Zero, operation: Add } };
        let times = !kind.fix && matches!(kind.blend, GsBlend::Over | GsBlend::Add | GsBlend::Sub);
        let attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Unorm8x4, 3 => Unorm8x4, 4 => Uint8x4];
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gs"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs"),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: size_of::<GsVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some(if times { "fs_times" } else { "fs" }),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(blend), write_mask: if kind.blend == GsBlend::Keep { wgpu::ColorWrites::ALPHA } else { wgpu::ColorWrites::ALL } })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: crate::depth_format(device),
                depth_write_enabled: Some(kind.depth_write),
                depth_compare: Some(match kind.depth {
                    GsDepth::Always => wgpu::CompareFunction::Always,
                    GsDepth::GreaterEqual => wgpu::CompareFunction::GreaterEqual,
                    GsDepth::Greater => wgpu::CompareFunction::Greater,
                }),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        self.pipes.insert(kind, pipe);
    }
}

fn kind(d: &GsDraw) -> Kind {
    let once = d.once && matches!(d.blend, GsBlend::Add | GsBlend::Sub);
    Kind { blend: d.blend, fix: d.fix.is_some() && !once, once, depth: d.depth, depth_write: d.depth_write }
}

/// `bytes` in the buffer `kept`, made anew when they do not fit.
fn write(device: &wgpu::Device, queue: &wgpu::Queue, kept: &mut Option<wgpu::Buffer>, usage: wgpu::BufferUsages, bytes: &[u8]) {
    let fits = kept.as_ref().filter(|b| b.size() >= bytes.len() as u64).is_some();
    if !fits {
        *kept = Some(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gs"),
            size: (bytes.len() as u64).next_power_of_two().max(4096),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }
    if let Some(b) = kept {
        queue.write_buffer(b, 0, bytes);
    }
}

impl ConsolePass {
    fn gs(&mut self) -> &mut GsPipes {
        let (device, queue) = (&self.engine.device, &self.engine.queue);
        self.gs.get_or_insert_with(|| GsPipes::new(device, queue))
    }

    /// A texture of `w` x `h` RGBA8 texels, its alpha as the GS has it (128 = 1).
    pub fn gs_texture(&mut self, w: u32, h: u32, rgba: &[u8]) -> GsTexture {
        self.gs();
        let layout = &self.gs().textures.clone();
        GsTexture(GsPipes::texture(&self.engine.device, &self.engine.queue, layout, [w, h], rgba))
    }

    /// One frame of triangles, presented. `textures`: each draw's. False when there was nothing to draw into.
    pub fn frame_gs(&mut self, vertices: &[GsVertex], indices: &[u32], draws: &[GsDraw], textures: &[Option<&GsTexture>], clear: [f64; 3]) -> bool {
        let Some(out) = self.ps2_target() else { return false };
        let size = [self.engine.config.width.max(1), self.engine.config.height.max(1)];
        let (manual, format) = (self.manual_srgb, self.engine.config.format);
        self.gs();
        let depth = self.ps2_depth(size);
        let (device, queue) = (&self.engine.device, &self.engine.queue);
        let Some(p) = &mut self.gs else { return false };
        for d in draws {
            p.prepare(device, format, kind(d));
        }
        write(device, queue, &mut p.vertices, wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(vertices));
        write(device, queue, &mut p.indices, wgpu::BufferUsages::INDEX, bytemuck::cast_slice(indices));
        let view = out.texture().create_view(&Default::default());
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("gs frame") });
        {
            let c = |v: f64| if manual { v } else { v.powf(2.2) };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("gs"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: c(clear[0]), g: c(clear[1]), b: c(clear[2]), a: 0.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: crate::depth_format(device).has_stencil_aspect().then_some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: wgpu::StoreOp::Discard }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let (Some(v), Some(i)) = (&p.vertices, &p.indices) {
                pass.set_vertex_buffer(0, v.slice(..));
                pass.set_index_buffer(i.slice(..), wgpu::IndexFormat::Uint32);
            }
            // (what is set stays, so only changes are)
            let (mut piped, mut sampled, mut cut, mut fixed) = (None, None, None, None);
            for (d, t) in draws.iter().zip(textures) {
                let k = kind(d);
                let Some(pipe) = p.pipes.get(&k).filter(|_| d.count > 0) else { continue };
                if piped.replace(k) != Some(k) {
                    pass.set_pipeline(pipe);
                }
                pass.set_bind_group(0, t.map_or(&p.white, |t| &t.0), &[]);
                let s = usize::from(d.clamp[0]) | usize::from(d.clamp[1]) << 1 | usize::from(d.nearest) << 2;
                if sampled.replace(s) != Some(s) {
                    pass.set_bind_group(1, &p.samplers[s], &[]);
                }
                if let Some(fix) = d.fix.filter(|fix| fixed.replace(*fix) != Some(*fix)) {
                    let a = f64::from(fix) / 128.;
                    pass.set_blend_constant(wgpu::Color { r: a, g: a, b: a, a });
                }
                let [x0, y0, x1, y1] = d.scissor.unwrap_or([0., 0., size[0] as f32, size[1] as f32]).map(|v| v.round().max(0.) as u32);
                let (x1, y1) = (x1.min(size[0]), y1.min(size[1]));
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                if cut.replace([x0, y0, x1, y1]) != Some([x0, y0, x1, y1]) {
                    pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                }
                pass.draw_indexed(d.first..d.first + d.count, 0, 0..1);
            }
        }
        self.ps2_finish(enc, out);
        true
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    const DRAW: GsDraw =
        GsDraw { first: 0, count: 6, texture: None, clamp: [true; 2], nearest: true, blend: GsBlend::Opaque, fix: None, once: false, depth: GsDepth::GreaterEqual, depth_write: true, scissor: None };

    /// The middle of a picture of full-size squares: (depth, colour, look, draw) each.
    fn middle(pass: &mut ConsolePass, squares: &[(f32, [u8; 4], GsLook, GsDraw)], texture: [u8; 4]) -> [u8; 3] {
        let t = pass.gs_texture(1, 1, &texture);
        let (mut v, mut i, mut draws) = (vec![], vec![], vec![]);
        for (z, color, look, d) in squares {
            let n = v.len() as u32;
            // (w = 2: a depth is the quotient)
            v.extend([[-1., -1.], [1., -1.], [-1., 1.], [1., 1.]].map(|[x, y]: [f32; 2]| GsVertex { pos: [x * 2., y * 2., z * 2., 2.], color: *color, look: look.bytes(), ..Default::default() }));
            draws.push(GsDraw { first: i.len() as u32, ..*d });
            i.extend([0, 1, 2, 2, 1, 3].map(|k| n + k));
        }
        let textures = vec![Some(&t); draws.len()];
        pass.ps2_capture = true;
        assert!(pass.frame_gs(&v, &i, &draws, &textures, [0.; 3]));
        let (w, h, rgba) = pass.ps2_shot.take().unwrap();
        let at = ((h / 2 * w + w / 2) * 4) as usize;
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    }

    #[test]
    fn as_the_gs_draws() {
        let Ok(r) = crate::Renderer::headless(16, 16) else {
            eprintln!("headless GPU unavailable");
            return;
        };
        let pass = &mut ConsolePass::beside(&r);
        let plain = GsLook::default();
        let grey = (0.5, [100, 100, 100, 128], plain, DRAW);
        let near = |a: [u8; 3], b: [u8; 3]| assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1), "{a:?} {b:?}");
        let mut on = |z, c, look, d, b| near(middle(pass, &[grey, (z, c, look, d)], [200, 100, 50, 64]), b);
        // depth: the larger is the nearer
        on(0.4, [9; 4], plain, DRAW, [100; 3]);
        on(0.5, [9; 4], plain, DRAW, [9; 3]);
        on(0.5, [9; 4], plain, GsDraw { depth: GsDepth::Greater, ..DRAW }, [100; 3]);
        on(0.4, [9; 4], plain, GsDraw { depth: GsDepth::Always, ..DRAW }, [9; 3]);
        // blending, by the pixel's alpha and by a fixed one
        let by = |blend, fix| GsDraw { blend, fix, ..DRAW };
        on(1., [200, 0, 0, 64], plain, by(GsBlend::Over, None), [150, 50, 50]);
        on(1., [200, 0, 0, 0], plain, by(GsBlend::Over, Some(64)), [150, 50, 50]);
        on(1., [100, 0, 0, 64], plain, by(GsBlend::Add, None), [150, 100, 100]);
        on(1., [100, 0, 0, 0], plain, by(GsBlend::Sub, Some(64)), [50, 100, 100]);
        on(1., [100, 0, 0, 0], plain, by(GsBlend::Scale, Some(64)), [50; 3]);
        on(1., [100, 0, 0, 0], plain, by(GsBlend::Keep, None), [100; 3]);
        // the texture's functions and the alpha test
        let look = |f, texture_alpha, above| GsLook { texture: Some(f), texture_alpha, above };
        on(1., [64, 128, 128, 128], look(0, true, None), DRAW, [100, 100, 50]);
        on(1., [64, 128, 128, 128], look(1, true, None), DRAW, [200, 100, 50]);
        on(1., [64, 128, 128, 20], look(3, true, None), DRAW, [120, 120, 70]);
        on(1., [64, 128, 128, 128], look(0, true, Some(63)), DRAW, [100, 100, 50]);
        on(1., [128, 0, 128, 128], look(0, true, Some(64)), DRAW, [100; 3]);
        on(1., [128, 0, 128, 128], look(0, false, Some(64)), DRAW, [200, 0, 50]);
        // a shadow's parts darken once, and not where the picture's alpha is 1
        let shadow = (1., [40, 40, 40, 128], plain, GsDraw { once: true, depth: GsDepth::Always, ..by(GsBlend::Sub, None) });
        near(middle(pass, &[grey, shadow], [0; 4]), [100; 3]);
        near(middle(pass, &[(0.5, [100, 100, 100, 0], plain, DRAW), shadow, shadow], [0; 4]), [60; 3]);
        near(middle(pass, &[grey, (1., [9; 4], plain, GsDraw { scissor: Some([0., 0., 4., 16.]), ..DRAW })], [0; 4]), [100; 3]);
    }
}
