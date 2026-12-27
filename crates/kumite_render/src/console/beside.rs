//! The pass drawn beside another renderer's frame: into a picture of its own, which then lies under that frame's 2D.
//!
//! State: presentation (reads the state, never writes it)
use super::ConsolePass;
use crate::{Overlay, Renderer};

/// What the pass draws with: a graphics card of its own renderer (`owner`), or of one it is beside.
pub(super) struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub config: wgpu::SurfaceConfiguration,
    pub owner: Option<Box<Renderer>>,
}

impl Gpu {
    pub fn acquire_surface(&self) -> Result<wgpu::SurfaceTexture, &'static str> {
        self.owner.as_ref().ok_or("no surface")?.acquire_surface()
    }
    pub fn present(&self, frame: wgpu::SurfaceTexture) {
        self.queue.present(frame);
    }
    /// Change the owner; its configuration is this one's.
    pub fn own<T>(&mut self, f: impl FnOnce(&mut Renderer) -> T) -> Option<T> {
        let owner = self.owner.as_mut()?;
        let r = f(owner);
        self.config = owner.config.clone();
        Some(r)
    }
}

/// The pass's own picture, and how it goes onto a frame of the same size.
pub struct Shot {
    layout: wgpu::BindGroupLayout,
    pipe: wgpu::RenderPipeline,
    pub(super) picture: Option<(wgpu::Texture, wgpu::BindGroup)>,
}

impl Shot {
    fn new(device: &wgpu::Device, onto: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("console picture"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("console picture"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/beside.wgsl").into()) });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("console picture"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&layout)], immediate_size: 0 })),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                // (the picture is in gamma values: a target that encodes gets them linear)
                entry_point: Some(if onto.has_srgb_suffix() { "fs_linear" } else { "fs" }),
                compilation_options: Default::default(),
                targets: &[Some(onto.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { layout, pipe, picture: None }
    }

    pub(super) fn resize(&mut self, device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("console picture"),
            size: wgpu::Extent3d { width: config.width, height: config.height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: config.format,
            usage: config.usage,
            texture_binding_view_dimension: None,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
        });
        self.picture = Some((texture, bind));
    }
}

/// A frame's 2D with the pass's picture under it.
pub struct Under<'a> {
    pub shot: &'a Shot,
    pub over: &'a mut dyn Overlay,
}
impl Overlay for Under<'_> {
    fn covers(&self) -> bool {
        self.shot.picture.is_some()
    }
    fn draw_under(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, size: [u32; 2], scale: f32) {
        self.over.draw_under(device, queue, encoder, target, size, scale);
    }
    fn has_under(&self) -> bool {
        self.over.has_under()
    }
    fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, size: [u32; 2]) {
        if let Some((_, bind)) = &self.shot.picture {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("console picture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    // (it covers all: what is there need not be read back)
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.shot.pipe);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        }
        self.over.draw(device, queue, encoder, target, size);
    }
}

impl ConsolePass {
    /// Draws into a picture of its own ([`Self::shot`]), with `r`'s graphics card and at its size.
    pub fn beside(r: &Renderer) -> Self {
        let mut config = r.config.clone();
        // (WebGL draws into this format, not into BGRA)
        config.format = wgpu::TextureFormat::Rgba8Unorm;
        config.view_formats.clear();
        config.usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        let mut shot = Shot::new(&r.device, r.overlay_format());
        shot.resize(&r.device, &config);
        let mut pass = Self::with(Gpu { device: r.device.clone(), queue: r.queue.clone(), config, owner: None });
        pass.shot = Some(shot);
        pass
    }

    /// What was drawn ([`Self::beside`]).
    pub fn shot(&self) -> Option<&Shot> {
        self.shot.as_ref()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::Camera;

    struct Nothing;
    impl Overlay for Nothing {
        fn draw(&mut self, _: &wgpu::Device, _: &wgpu::Queue, _: &mut wgpu::CommandEncoder, _: &wgpu::TextureView, _: [u32; 2]) {}
    }

    #[test]
    fn its_picture_lies_on_the_frame_colour_for_colour() -> anyhow::Result<()> {
        let Ok(mut r) = Renderer::headless(64, 48) else {
            eprintln!("headless GPU unavailable");
            return Ok(());
        };
        let mut pass = ConsolePass::beside(&r);
        for size in [[64, 48], [80, 60]] {
            r.resize(size[0], size[1]);
            pass.resize(size[0], size[1]);
            pass.frame_ps2(&[], &[], [1.0, 0.5, 0.25]);
            let shot = pass.shot().ok_or_else(|| anyhow::anyhow!("no picture"))?;
            r.render_with(&Camera::new(glam::Vec3::Z, glam::Vec3::ZERO, 0.665), &[], &[], &[], None, &[], Some(&mut Under { shot, over: &mut Nothing }))?;
            let shown = r.capture()?;
            assert_eq!([shown.width, shown.height], size);
            let middle = (size[1] / 2 * size[0] + size[0] / 2) as usize * 4;
            let px = &shown.rgba[middle..middle + 3];
            assert!(px.iter().zip([255u8, 128, 64]).all(|(a, b)| a.abs_diff(b) <= 1), "{px:?}");
        }
        Ok(())
    }
}
