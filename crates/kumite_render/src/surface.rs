//! World-space meshes with per-pixel lighting and a shared depth range map.
//! The map is consumed during the opaque pass. The later skinned pass can
//! reuse the same allocation for its own shadow picture.
use super::{depth_format, RenderStats, Renderer, StaticMesh, StaticVertex, Surface};
use wgpu::*;

pub(super) struct Pipelines {
    shadow: RenderPipeline,
    /// For cut-outs, and for surfaces without a hole.
    actor: [RenderPipeline; 2],
    scenery: [RenderPipeline; 2],
    /// For pictures that move, and for still ones.
    translucent: [RenderPipeline; 2],
    additive: [RenderPipeline; 2],
}

impl Pipelines {
    pub(super) fn new(renderer: &Renderer, format: TextureFormat, gamma: bool) -> Self {
        let device = &renderer.device;
        // The world-space pass uses no screen-linear varyings. Use the GLES
        // compatible declaration on all backends.
        let mut source = super::scene_shader(Backend::Gl).into_owned();
        source.push_str(include_str!("surface.wgsl"));
        let shader = device.create_shader_module(ShaderModuleDescriptor { label: Some("world lighting"), source: ShaderSource::Wgsl(source.into()) });
        let globals = Some(&renderer.globals_layout);
        let texture = Some(&renderer.texture_layout);
        let layout = |groups: &[Option<&BindGroupLayout>]| device.create_pipeline_layout(&PipelineLayoutDescriptor { label: None, bind_group_layouts: groups, immediate_size: 0 });
        let map = layout(&[globals, texture]);
        let lit = layout(&[globals, texture, texture, texture]);
        let vb = VertexBufferLayout {
            array_stride: std::mem::size_of::<StaticVertex>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4],
        };
        let make = |vs: &str, fs: &str, shadow: bool, blend: Option<BlendState>| {
            let max = BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::One, operation: BlendOperation::Max };
            let count = if shadow { 1 } else { renderer.settings.msaa };
            let coverage = count > 1 && blend.is_none();
            let solid = fs.ends_with("_solid");
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(if shadow { &map } else { &lit }),
                vertex: VertexState { module: &shader, entry_point: Some(vs), compilation_options: Default::default(), buffers: &[Some(vb.clone())] },
                primitive: PrimitiveState::default(),
                depth_stencil: (!shadow).then(|| DepthStencilState {
                    format: depth_format(device),
                    depth_write_enabled: Some(blend.is_none()),
                    depth_compare: Some(CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: MultisampleState { count, alpha_to_coverage_enabled: coverage && !solid, ..Default::default() },
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: PipelineCompilationOptions {
                        constants: &[("coverage", f64::from(coverage && !solid)), ("stored", f64::from(renderer.stored)), ("display", f64::from(gamma))],
                        ..Default::default()
                    },
                    targets: &[Some(ColorTargetState {
                        format: if shadow { TextureFormat::Rgba8Unorm } else { format },
                        blend: shadow.then_some(BlendState { color: max, alpha: max }).or(blend),
                        write_mask: if coverage || blend.is_some() { ColorWrites::COLOR } else { ColorWrites::ALL },
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let glow = BlendState { color: BlendComponent { src_factor: BlendFactor::SrcAlpha, dst_factor: BlendFactor::One, operation: BlendOperation::Add }, alpha: BlendComponent::OVER };
        Self {
            shadow: make("vs_depth_range", "fs_depth_range", true, None),
            actor: ["fs_actor", "fs_actor_solid"].map(|fs| make("vs_surface", fs, false, None)),
            scenery: ["fs_scenery", "fs_scenery_solid"].map(|fs| make("vs_surface", fs, false, None)),
            translucent: ["fs_layer", "fs_layer_still"].map(|fs| make("vs_surface", fs, false, Some(BlendState::ALPHA_BLENDING))),
            additive: ["fs_layer", "fs_layer_still"].map(|fs| make("vs_surface", fs, false, Some(glow))),
        }
    }

    pub(super) fn project(&self, r: &Renderer, enc: &mut CommandEncoder, meshes: &[&StaticMesh], smooth: usize, stats: &mut RenderStats) {
        let view = r.shadow_map.create_view(&Default::default());
        let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
            label: Some("world-space shadow depth range"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations { load: LoadOp::Clear(Color::TRANSPARENT), store: StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.shadow);
        pass.set_bind_group(0, &r.globals_group, &[]);
        for mesh in meshes.iter().filter(|m| m.surface == Some(Surface::Actor)) {
            draw_mesh(&mut pass, mesh, smooth, stats);
        }
    }

    /// `cutaway`: scenery is cut away before the fighters, so it has holes.
    pub(super) fn draw(&self, r: &Renderer, pass: &mut RenderPass<'_>, meshes: &[&StaticMesh], cutaway: bool, smooth: usize, stats: &mut RenderStats) {
        // (the fighters first: they stand before most of the scenery)
        for (kind, pipelines) in [
            (Surface::Actor, [&self.actor[0], &self.actor[1]]),
            (Surface::Scenery, [&self.scenery[0], &self.scenery[usize::from(!cutaway)]]),
            (Surface::Translucent, [&self.translucent[0], &self.translucent[1]]),
            (Surface::Additive, [&self.additive[0], &self.additive[1]]),
        ] {
            let sheet = matches!(kind, Surface::Translucent | Surface::Additive);
            let mut plain = false;
            pass.set_pipeline(pipelines[0]);
            pass.set_bind_group(0, &r.globals_group, &[]);
            pass.set_bind_group(2, &r.shadow_map_group, &[]);
            // The shader skips planar samples when no mirror was requested.
            pass.set_bind_group(3, r.reflection.as_ref().map_or(&r.shadow_map_group, |t| &t.group), &[]);
            for mesh in meshes.iter().filter(|m| m.surface == Some(kind)) {
                if plain != if sheet { mesh.still } else { mesh.gloss || mesh.texture.opaque() } {
                    plain = !plain;
                    pass.set_pipeline(pipelines[usize::from(plain)]);
                }
                draw_mesh(pass, mesh, smooth, stats);
            }
        }
    }
}

fn draw_mesh(pass: &mut RenderPass<'_>, mesh: &StaticMesh, smooth: usize, stats: &mut RenderStats) {
    pass.set_bind_group(1, mesh.texture.surface_group(smooth), &[]);
    pass.set_vertex_buffer(0, mesh.vbuf.slice(..));
    pass.set_index_buffer(mesh.ibuf.slice(..), IndexFormat::Uint32);
    pass.draw_indexed(0..mesh.count, 0, 0..1);
    stats.draw_calls += 1;
    stats.triangles += mesh.count / 3;
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::Surface;
    use crate::{Camera, RenderSettings, Renderer, Shadow, StaticVertex};
    use glam::Vec3;

    fn quad(x: f32, y: f32, half: f32, gloss: bool) -> [StaticVertex; 4] {
        [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|[u, v]| StaticVertex {
            pos: [x + u * half, y, v * half],
            uv: [0.5; 2],
            color: [1.; 4],
            normal: [0., 1., 0., 0.],
            cell: [0., 8., if gloss { 1. } else { 0. }, 0.],
        })
    }

    #[test]
    fn contact_light_reaches_the_foot_only_with_a_wide_radius() {
        let Ok(mut renderer) = Renderer::headless(64, 64) else { return };
        let mut cam = Camera::new(Vec3::new(0., 4., 0.01), Vec3::ZERO, 0.8);
        let indices = [0, 1, 2, 0, 2, 3];
        let paint = renderer.texture(1, 1, &[128, 128, 128, 255]);
        let leg = renderer.static_mesh(&quad(0., 0., 1., true), &indices, paint).lit_surface(Surface::Actor);
        let pixel = |r: &mut Renderer, c: &Camera| {
            r.render_with(c, &[], &[&leg], &[], None, &[], None).unwrap();
            let i = (32 * 64 + 32) * 4;
            let rgba = r.capture().unwrap().rgba;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        let neutral = pixel(&mut renderer, &cam);
        cam.hit_light = Some(([1., 0.9, 0.], Vec3::Y * 1.4));
        assert_eq!(pixel(&mut renderer, &cam), neutral);
        cam.hit_radius = 2.8;
        let wide = pixel(&mut renderer, &cam);
        assert!(wide[0] > neutral[0] + 45 && wide[1] > neutral[1] + 45);
        assert_eq!(wide[2], neutral[2]);
        cam.hit_light = None;
        assert_eq!(pixel(&mut renderer, &cam), neutral);
    }

    #[test]
    fn warm_fill_lights_the_actor_and_floor_even_with_extra_lamps() {
        let Ok(mut renderer) = Renderer::headless(64, 64) else { return };
        let mut cam = Camera::new(Vec3::new(0., 4., 0.01), Vec3::ZERO, 0.8);
        let light = crate::StageLight { ambient: Vec3::splat(0.40), key: Vec3::ZERO, toward: Vec3::Y, material: Vec3::ONE, fill: Vec3::ZERO, pulse: None, more: Some([(Vec3::ZERO, Vec3::Y); 2]) };
        for surface in [Surface::Actor, Surface::Scenery] {
            let tex = renderer.texture(1, 1, &[128, 128, 128, 255]);
            let mesh = renderer.static_mesh(&quad(0., 0., 1., true), &[0, 1, 2, 0, 2, 3], tex).lit_surface(surface);
            let mut sample = |fill| {
                cam.light = Some(crate::StageLight { fill, ..light });
                renderer.render_with(&cam, &[], &[&mesh], &[], None, &[], None).unwrap();
                let i = (32 * 64 + 32) * 4;
                let data = renderer.capture().unwrap().rgba;
                [data[i], data[i + 1], data[i + 2]]
            };
            let before = sample(Vec3::ZERO);
            let warm = sample(Vec3::new(0.2, 0.1, 0.));
            assert!(warm[0] > before[0] + 12 && warm[1] > before[1] + 5, "{before:?} => {warm:?}");
            assert_eq!(before[2], warm[2]);
        }
    }

    #[test]
    fn stage_layers_respect_depth_and_animation_clock() {
        let Ok(mut renderer) = Renderer::headless(64, 64) else { return };
        let mut cam = Camera::new(Vec3::new(0., 4., 0.01), Vec3::ZERO, 0.8);
        let indices = [0, 1, 2, 0, 2, 3];
        let paint = renderer.texture(1, 1, &[70, 70, 70, 255]);
        let atlas = renderer.texture(2, 1, &[220, 0, 0, 128, 0, 220, 0, 128]);
        let base = renderer.static_mesh(&quad(0., 0., 1., true), &indices, paint).lit_surface(Surface::Scenery);
        let sheet = |height, kind| {
            let mut q = quad(0., height, 1., false);
            for v in &mut q {
                v.cell = [2., 1., 2., 1.];
                v.color[3] = 0.5;
            }
            renderer.static_mesh(&q, &indices, atlas.clone()).lit_surface(kind)
        };
        let flame = sheet(0.3, Surface::Additive);
        let mist = sheet(0.1, Surface::Translucent);
        let hidden = sheet(-0.1, Surface::Additive);
        let sample = |r: &mut Renderer, c: &Camera, extra: &crate::StaticMesh| {
            r.render_with(c, &[], &[extra, &base], &[], None, &[], None).unwrap();
            let i = (32 * 64 + 32) * 4;
            let rgba = r.capture().unwrap().rgba;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        for samples in [1, 4] {
            renderer.set_settings(RenderSettings { msaa: samples, ..Default::default() });
            cam.gamma = samples == 4;
            cam.surface_tick = 0;
            let [r, g, b] = sample(&mut renderer, &cam, &flame);
            assert!(r > g + 25 && r < 210 && g.abs_diff(70) < 3 && b.abs_diff(70) < 3);
            assert!(sample(&mut renderer, &cam, &hidden).iter().all(|p| p.abs_diff(70) < 3));
            let overlay = sample(&mut renderer, &cam, &mist);
            assert!(overlay[0] > 80 && overlay[1] < 68 && overlay[1] > 38);
            cam.surface_tick = 1;
            assert_eq!(sample(&mut renderer, &cam, &flame), [r, g, b]);
            cam.surface_tick = 2;
            assert_eq!(sample(&mut renderer, &cam, &flame), [g, r, b]);
        }
    }

    #[test]
    fn a_picture_that_gets_a_hole_is_no_longer_solid() {
        let Ok(mut renderer) = Renderer::headless(64, 64) else { return };
        let mut cam = Camera::new(Vec3::new(0., 4., 0.01), Vec3::ZERO, 0.8);
        cam.gamma = true;
        cam.background = Some([0; 3]);
        cam.light = Some(crate::StageLight { ambient: Vec3::ONE, key: Vec3::ZERO, toward: Vec3::Y, material: Vec3::ONE, fill: Vec3::ZERO, pulse: None, more: None });
        for kind in [Surface::Scenery, Surface::Actor] {
            let paint = renderer.texture(1, 1, &[200, 200, 200, 255]);
            let mesh = renderer.static_mesh(&quad(0., 0., 1., false), &[0, 1, 2, 0, 2, 3], paint.clone()).lit_surface(kind);
            let mut seen = || {
                renderer.render_with(&cam, &[], &[&mesh], &[], None, &[], None).unwrap();
                renderer.capture().unwrap().rgba[(32 * 64 + 32) * 4]
            };
            assert!(seen() > 50);
            renderer.update_texture(&paint, [0, 0, 1, 1], &[200, 200, 200, 0]);
            let mut seen = || {
                renderer.render_with(&cam, &[], &[&mesh], &[], None, &[], None).unwrap();
                renderer.capture().unwrap().rgba[(32 * 64 + 32) * 4]
            };
            assert_eq!(seen(), 0);
        }
    }

    #[test]
    fn scenery_before_a_fighter_is_cut_away() {
        let Ok(mut renderer) = Renderer::headless(64, 64) else { return };
        let mut cam = Camera::new(Vec3::new(0., 4., 0.01), Vec3::ZERO, 0.8);
        cam.gamma = true;
        cam.background = Some([0; 3]);
        let paint = renderer.texture(1, 1, &[200, 200, 200, 255]);
        let bars = renderer.static_mesh(&quad(0., 2., 1., true), &[0, 1, 2, 0, 2, 3], paint).lit_surface(Surface::Scenery);
        let mut seen = |cam: &Camera| {
            renderer.render_with(cam, &[], &[&bars], &[], None, &[], None).unwrap();
            renderer.capture().unwrap().rgba[(32 * 64 + 32) * 4]
        };
        assert!(seen(&cam) > 50);
        cam.cutaway = Some(([Vec3::ZERO; 2], 0.35));
        assert_eq!(seen(&cam), 0);
        // (beside the fighters it only thins out)
        cam.cutaway = Some(([Vec3::X * 2.6; 2], 0.35));
        renderer.render_with(&cam, &[], &[&bars], &[], None, &[], None).unwrap();
        let rgba = renderer.capture().unwrap().rgba;
        let middle: Vec<_> = (28..36).flat_map(|y| (28..36).map(move |x| (y * 64 + x) * 4)).map(|i| rgba[i] > 50).collect();
        assert!(middle.contains(&true) && middle.contains(&false));
    }

    #[test]
    fn full_fog_colours_actors_and_sheets_and_keeps_their_strength() {
        let Ok(mut renderer) = Renderer::headless(64, 64) else { return };
        let mut cam = Camera::new(Vec3::new(0., 4., 0.01), Vec3::ZERO, 0.8);
        cam.gamma = true;
        cam.background = Some([0; 3]);
        cam.fog = Some(([0., 0., 1.], [0.; 3]));
        let red = renderer.texture(1, 1, &[255, 0, 0, 255]);
        for (kind, strength, blue) in [(Surface::Scenery, 1., 255u8), (Surface::Actor, 1., 255), (Surface::Translucent, 0.5, 128), (Surface::Additive, 0.5, 128)] {
            let mut q = quad(0., 0., 1., true);
            for v in &mut q {
                v.normal[3] = 16.;
                v.color[3] = strength;
                v.cell = [1.; 4];
            }
            let mesh = renderer.static_mesh(&q, &[0, 1, 2, 0, 2, 3], red.clone()).lit_surface(kind);
            renderer.render_with(&cam, &[], &[&mesh], &[], None, &[], None).unwrap();
            let i = (32 * 64 + 32) * 4;
            let rgba = renderer.capture().unwrap().rgba;
            assert!(rgba[i] < 3 && rgba[i + 2].abs_diff(blue) < 4, "{kind:?} {:?}", &rgba[i..i + 3]);
        }
    }

    #[test]
    fn projected_shadow_follows_visible_surfaces_and_respects_alpha() {
        let Ok(mut renderer) = Renderer::headless(96, 96) else { return };
        let mut cam = Camera::new(Vec3::new(0., 4., 0.01), Vec3::ZERO, 0.8);
        let indices = [0, 1, 2, 0, 2, 3];
        let paint = renderer.texture(1, 1, &[180, 180, 180, 255]);
        let clear = renderer.texture(1, 1, &[255, 255, 255, 0]);
        let mut actor = renderer.dynamic_mesh(&quad(-0.9, 0.9, 0.43, true), &indices, clear.clone()).lit_surface(Surface::Actor);
        let mut skin = quad(-0.9, 0.9, 0.43, true);
        for vertex in &mut skin {
            vertex.cell = [0.07, 17., 2., 1.];
        }
        let skin = renderer.static_mesh(&skin, &indices, clear.clone()).lit_surface(Surface::Actor);
        let hole = renderer.static_mesh(&quad(-0.9, 0.9, 0.43, false), &indices, clear).lit_surface(Surface::Actor);
        let floor = |y| renderer.static_mesh(&quad(0., y, 2., false), &indices, paint.clone()).lit_surface(Surface::Scenery);
        let low = floor(0.);
        let step = floor(0.22);
        let high = floor(1.2);
        let pixel = |r: &mut Renderer, c: &Camera, meshes: &[&crate::StaticMesh]| {
            r.render_with(c, &[], meshes, &[], None, &[], None).unwrap();
            r.capture().unwrap().rgba[(48 * 96 + 48) * 4]
        };
        for samples in [1, 4] {
            renderer.set_settings(RenderSettings { msaa: samples, ..Default::default() });
            cam.gamma = samples == 4;
            cam.shadow = Some(Shadow { toward: Vec3::new(-1., 1., 0.), floor: 0., colour: Vec3::ZERO, alpha: Some(0.45), around: None });
            let untouched = pixel(&mut renderer, &cam, &[&low]);
            assert!(untouched.abs_diff(180) < 3);
            assert!(pixel(&mut renderer, &cam, &[&low, &actor]) < untouched - 50);
            // Zero gloss still casts a solid shadow on exposed skin.
            assert!(pixel(&mut renderer, &cam, &[&low, &skin]) < untouched - 50);
            assert!(pixel(&mut renderer, &cam, &[&step, &actor]) < untouched - 50);
            assert_eq!(pixel(&mut renderer, &cam, &[&high, &actor]), untouched);
            assert_eq!(pixel(&mut renderer, &cam, &[&low, &hole]), untouched);
            // The projection must follow a new pose and leave no stale shadow.
            renderer.update_mesh(&mut actor, &quad(1.2, 0.9, 0.43, true));
            assert_eq!(pixel(&mut renderer, &cam, &[&low, &actor]), untouched);
            renderer.update_mesh(&mut actor, &quad(-0.9, 0.9, 0.43, true));
            cam.shadow = None;
            assert_eq!(pixel(&mut renderer, &cam, &[&low, &actor]), untouched);
        }
    }
}
