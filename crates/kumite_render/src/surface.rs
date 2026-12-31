//! World-space meshes with per-pixel lighting and a shared depth range map.
//! The map is consumed during the opaque pass. The later skinned pass can
//! reuse the same allocation for its own shadow picture.
use super::{depth_format, Globals, RenderStats, Renderer, StaticMesh, StaticVertex, Surface};
use glam::Vec3;
use wgpu::*;

pub(super) struct Pipelines {
    shadow: RenderPipeline,
    /// For cut-outs, and for surfaces without a hole; each without and with skin, and of these without and with a blow's
    /// light.
    actor: [[[RenderPipeline; 2]; 2]; 2],
    /// ... each without and with a polish (a highlight, firelight, a mirror), and of these without and with the shadow.
    scenery: [[[RenderPipeline; 2]; 2]; 2],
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
        let make_for = |vs: &str, fs: &str, shadow: bool, blend: Option<BlendState>, has: [(&str, bool); 2]| {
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
                        constants: &[
                            ("coverage", f64::from(coverage && !solid)),
                            ("stored", f64::from(renderer.stored)),
                            ("display", f64::from(gamma)),
                            (has[0].0, f64::from(has[0].1)),
                            (has[1].0, f64::from(has[1].1)),
                        ],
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
        let make = |vs, fs, shadow, blend| make_for(vs, fs, shadow, blend, [("polish", true), ("shade", true)]);
        let kinds = |fs: [&str; 2], [a, b]: [&str; 2]| fs.map(|fs| [false, true].map(|x| [false, true].map(|y| make_for("vs_surface", fs, false, None, [(a, x), (b, y)]))));
        let glow = BlendState { color: BlendComponent { src_factor: BlendFactor::SrcAlpha, dst_factor: BlendFactor::One, operation: BlendOperation::Add }, alpha: BlendComponent::OVER };
        Self {
            shadow: make("vs_depth_range", "fs_depth_range", true, None),
            actor: kinds(["fs_actor", "fs_actor_solid"], ["skin", "flash"]),
            scenery: kinds(["fs_scenery", "fs_scenery_solid"], ["polish", "shade"]),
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
    pub(super) fn draw(&self, r: &Renderer, pass: &mut RenderPass<'_>, meshes: &[&StaticMesh], g: &Globals, cutaway: bool, smooth: usize, stats: &mut RenderStats) {
        let fire = g.fill[..3] != [0.0; 3];
        let flash = g.hit_colour[..3] != [0.0; 3];
        // (the looks around a pixel, a little more than there is)
        let look = 0.05 * 0.5 * g.shadow_map[2];
        let shades = |m: &StaticMesh| {
            let [x, y, to_x, to_y] = on_shadow_picture(m.bounds, g);
            let r = g.shadow_reach;
            g.shadow_map[3] > 0.0 && x - look <= r[2] && y - look <= r[3] && to_x + look >= r[0] && to_y + look >= r[1]
        };
        // (the fighters first: they stand before most of the scenery)
        for kind in [Surface::Actor, Surface::Scenery, Surface::Translucent, Surface::Additive] {
            let pipeline = |m: &StaticMesh| {
                let solid = m.gloss || m.texture.opaque();
                match kind {
                    Surface::Actor => &self.actor[usize::from(solid)][usize::from(m.skin)][usize::from(flash)],
                    Surface::Scenery => &self.scenery[usize::from(solid && !cutaway)][usize::from(fire || !m.matt)][usize::from(shades(m))],
                    Surface::Translucent => &self.translucent[usize::from(m.still)],
                    Surface::Additive => &self.additive[usize::from(m.still)],
                }
            };
            let mut set = None;
            pass.set_bind_group(0, &r.globals_group, &[]);
            pass.set_bind_group(2, &r.shadow_map_group, &[]);
            // The shader skips planar samples when no mirror was requested.
            pass.set_bind_group(3, r.reflection.as_ref().map_or(&r.shadow_map_group, |t| &t.group), &[]);
            for mesh in meshes.iter().filter(|m| m.surface == Some(kind)) {
                let wanted = pipeline(mesh);
                if set.is_none_or(|p| !std::ptr::eq(p, wanted)) {
                    set = Some(wanted);
                    pass.set_pipeline(wanted);
                }
                draw_mesh(pass, mesh, smooth, stats);
            }
        }
    }
}

/// Where what is within these bounds is on the shadow picture (the shader's `shadow_picture_at`): the least and the most uv.
fn on_shadow_picture([lo, hi]: [Vec3; 2], g: &Globals) -> [f32; 4] {
    let l = Vec3::new(g.shadow[0], 1.0, g.shadow[1]).normalize();
    let across = Vec3::new(l.z, 0.0, -l.x);
    let a = if across.length_squared() > 1e-12 { across.normalize() } else { Vec3::X };
    let middle = (lo + hi) * 0.5 - Vec3::new(g.shadow_map[0], g.shadow[2], g.shadow_map[1]);
    let [x, y] = [a, l.cross(a)].map(|axis| (middle.dot(axis) * g.shadow_map[2], ((hi - lo) * 0.5).dot(axis.abs()) * g.shadow_map[2]));
    [x.0 - x.1, y.0 - y.1, x.0 + x.1, y.0 + y.1].map(|q| 0.5 + 0.5 * q)
}

/// Where the fighters are on it, with what the filter spreads ([`Globals::shadow_reach`]).
pub(super) fn shadow_reach(meshes: &[&StaticMesh], g: &Globals) -> [f32; 4] {
    const SPREAD: f32 = 2.5 / super::SHADOW_MAP as f32;
    meshes
        .iter()
        .filter(|m| m.surface == Some(Surface::Actor))
        .map(|m| on_shadow_picture(m.bounds, g))
        .fold([2.0, 2.0, -1.0, -1.0], |r, q| [r[0].min(q[0] - SPREAD), r[1].min(q[1] - SPREAD), r[2].max(q[2] + SPREAD), r[3].max(q[3] + SPREAD)])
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
    fn a_fighter_without_skin_or_a_blow_looks_the_same() {
        let Ok(mut renderer) = Renderer::headless(64, 64) else { return };
        let mut cam = Camera::new(Vec3::new(0.5, 3., 2.), Vec3::ZERO, 0.8);
        cam.gamma = true;
        let paint = renderer.texture(2, 2, &[210, 90, 60, 255, 30, 200, 90, 200, 90, 90, 240, 255, 255, 255, 255, 140]);
        for hit in [None, Some(([0.; 3], Vec3::Y))] {
            for z in [0., 1.] {
                let mut q = quad(0., 0., 1., false).to_vec();
                for (v, uv) in q.iter_mut().zip([[0., 0.], [1., 0.], [1., 1.], [0., 1.]]) {
                    (v.uv, v.cell, v.normal) = (uv, [0.4, 14., z, 1.], [uv[0] - 0.5, 1., uv[1] - 0.4, 0.]);
                }
                let own = renderer.static_mesh(&q, &[0, 1, 2, 0, 2, 3], paint.clone()).lit_surface(Surface::Actor);
                q.push(StaticVertex { cell: [0.4, 14., 2., 1.], ..q[0] });
                let whole = renderer.static_mesh(&q, &[0, 1, 2, 0, 2, 3], paint.clone()).lit_surface(Surface::Actor);
                assert!(whole.skin && !own.skin);
                cam.hit_light = hit;
                let plain = picture(&mut renderer, &cam, &[&own]);
                assert!(plain.is_some());
                assert!(plain == picture(&mut renderer, &cam, &[&whole]));
                // (a blow too faint for a byte: the shader with its light)
                cam.hit_light = Some(([1e-7; 3], Vec3::Y));
                assert!(plain == picture(&mut renderer, &cam, &[&own]));
            }
        }
    }

    fn picture(r: &mut Renderer, cam: &Camera, meshes: &[&crate::StaticMesh]) -> Option<Vec<u8>> {
        r.render_with(cam, &[], meshes, &[], None, &[], None).ok()?;
        Some(r.capture().ok()?.rgba)
    }

    #[test]
    fn a_polished_floor_shows_the_same_when_only_its_part_is_reflected() {
        let Ok(mut renderer) = Renderer::headless(160, 100) else { return };
        let texels: Vec<u8> = (0..64u32).flat_map(|i| [(i * 37 % 256) as u8, (i * 91 % 256) as u8, (i * 53 % 256) as u8, 255]).collect();
        let paint = renderer.texture_filtered(8, 8, &texels);
        let indices = [0, 1, 2, 0, 2, 3];
        let floor = |r: &Renderer, half: f32| {
            let mut q = quad(0.4, 0., half, false);
            for v in &mut q {
                v.cell = [0.1, 30., 0., 0.6];
            }
            r.static_mesh(&q, &indices, paint.clone()).lit_surface(Surface::Scenery)
        };
        // walls and lamps around it, over and under the floor
        let mut around = vec![];
        for (i, x) in [-3., -1.5, 0., 1., 2.5, 9.].into_iter().enumerate() {
            let mut q = quad(0., 0., 0.5, false);
            for v in &mut q {
                v.pos = [x + v.pos[0], 0.6 + v.pos[2] * 2.2 - if i == 1 { 3. } else { 0. }, -1.5 + 0.5 * i as f32];
                v.uv = [v.pos[0], v.pos[1]];
            }
            around.push(renderer.static_mesh(&q, &indices, paint.clone()).lit_surface(if i == 3 { Surface::Actor } else { Surface::Scenery }));
        }
        // a mesh that is never seen but makes the whole of the reflection wanted
        let far = renderer.static_mesh(&quad(0., -500., 0.01, false), &indices, paint.clone());
        for (eye, half) in [(Vec3::new(0., 1.4, 4.), 1.2), (Vec3::new(1., 0.3, 3.), 40.), (Vec3::new(-2., 3., 1.), 2.)] {
            for samples in [1, 4] {
                renderer.set_settings(RenderSettings { msaa: samples, ..Default::default() });
                let mut cam = Camera::new(eye, Vec3::new(0., 0.5, 0.), 0.8);
                (cam.gamma, cam.reflection) = (true, Some(0.));
                let floor = floor(&renderer, half);
                let mut all: Vec<_> = around.iter().chain([&floor]).collect();
                let part = picture(&mut renderer, &cam, &all).unwrap();
                cam.reflection = None;
                assert!(part != picture(&mut renderer, &cam, &all).unwrap(), "no reflection");
                cam.reflection = Some(0.);
                all.push(&far);
                let whole = picture(&mut renderer, &cam, &all).unwrap();
                let most = part.iter().zip(&whole).map(|(a, b)| a.abs_diff(*b)).max();
                assert_eq!(most, Some(0), "from {eye}");
            }
        }
    }

    #[test]
    fn scenery_without_a_polish_or_a_shadow_looks_the_same() {
        let Ok(mut renderer) = Renderer::headless(96, 96) else { return };
        let mut cam = Camera::new(Vec3::new(0., 4., 3.), Vec3::ZERO, 0.8);
        cam.shadow = Some(Shadow { toward: Vec3::new(-0.3, 1., 0.2), floor: 0., colour: Vec3::ZERO, alpha: Some(0.45), around: None });
        cam.fog = Some(([0.2, 0.3, 0.5], [40., -0.05, 0.]));
        let texels: Vec<u8> = (0..64u32).flat_map(|i| [(i * 37 % 256) as u8, (i * 91 % 256) as u8, (i * 53 % 256) as u8, if i % 5 == 0 { 90 } else { 255 }]).collect();
        let paint = renderer.texture_filtered(8, 8, &texels);
        let solid: Vec<u8> = texels.chunks(4).flat_map(|t| [t[0], t[1], t[2], 255]).collect();
        let solid = renderer.texture_filtered(8, 8, &solid);
        let skin = renderer.texture(1, 1, &[200, 150, 120, 255]);
        let actor = renderer.static_mesh(&quad(0., 0.9, 0.43, true), &[0, 1, 2, 0, 2, 3], skin).lit_surface(Surface::Actor);
        // (at the fighters, beside their shadow and across its picture's edge)
        for x in [0., 1.2, 3.1, 5.5] {
            for texture in [&paint, &solid] {
                let mut q = quad(x, 0., 1.4, false).to_vec();
                for (v, uv) in q.iter_mut().zip([[0., 0.], [3., 0.2], [2.8, 3.], [0.1, 2.7]]) {
                    (v.uv, v.color, v.normal[3]) = (uv, [0.9, 0.7, 0.8, 1.], 16.);
                }
                let own = renderer.static_mesh(&q, &[0, 1, 2, 0, 2, 3], texture.clone()).lit_surface(Surface::Scenery);
                // the same with a polished corner that is never drawn, and that reaches everywhere: with all the work
                q.extend([-90., 90.].map(|at| StaticVertex { pos: [at; 3], cell: [1.; 4], ..q[0] }));
                let whole = renderer.static_mesh(&q, &[0, 1, 2, 0, 2, 3], texture.clone()).lit_surface(Surface::Scenery);
                assert!(own.matt && !whole.matt);
                for (samples, gamma) in [(1, false), (4, true)] {
                    renderer.set_settings(RenderSettings { msaa: samples, ..Default::default() });
                    cam.gamma = gamma;
                    cam.target = Vec3::X * x;
                    let mut picture = |mesh| {
                        renderer.render_with(&cam, &[], &[mesh, &actor], &[], None, &[], None).unwrap();
                        renderer.capture().unwrap().rgba
                    };
                    let (a, b) = (picture(&own), picture(&whole));
                    let far = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max();
                    assert_eq!(far, Some(0), "at {x}, {samples} samples");
                }
            }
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
