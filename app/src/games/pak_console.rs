//! A pak's calls to the console renderer (`kumite_sdk::console`): checked when they come, done when the next picture is
//! drawn, onto a picture that lies under the game's 2D.
use super::pak_gpu::{list, triangles, MAX_KEPT, MAX_SIDE};
use kumite_assets::console::{
    formats::{
        gltf_model::{self, ModelData},
        palette_model::{self, PaletteModel},
    },
    output::layout::Split,
};
use kumite_render::{
    console::{gs, ps2, ConsolePass, GpuModel, Instance, Palette, Shot},
    Renderer,
};
use kumite_sdk::console::{CloudImage, Frame, GsDraw, GsVertex, LitImage, LitMesh, LitVertex, Op, Picture, Ps2Frame, Way, MAX_JOINTS};
use std::collections::HashMap;

type Work = Box<dyn FnOnce(&mut ConsolePass, &mut Space)>;

enum Shown {
    Ps1(Box<Frame>),
    Ps2(Box<Ps2Frame>),
    Gs { vertices: Vec<GsVertex>, indices: Vec<u32>, draws: Vec<GsDraw>, clear: [f64; 3] },
}

/// What is known of a model: its vertices, its indices and the images it has.
#[derive(Clone, Copy)]
struct Known {
    vertices: usize,
    indices: usize,
    draws: usize,
    images: usize,
}

#[derive(Default)]
pub(super) struct Loads {
    work: Vec<Work>,
    models: HashMap<u32, Known>,
    /// The other kinds, by the drop of each.
    kept: [HashMap<u32, ()>; 6],
    /// The next picture, not drawn yet.
    frame: Option<Shown>,
    /// Its quads' depths.
    depths: Vec<f32>,
    /// Those of the picture the game makes now.
    next_depths: Vec<f32>,
    /// Its items drawn once a pixel, and the next one's.
    once: Vec<u32>,
    next_once: Vec<u32>,
    shows: bool,
}
const PALETTE: usize = 0;
const INSTANCE: usize = 1;
const PS2_MODEL: usize = 2;
const PS2_TEXTURE: usize = 3;
const PS2_INSTANCE: usize = 4;
const GS_TEXTURE: usize = 5;

/// The drawable picture, and its texels.
fn image(p: &Picture) -> Option<gltf_model::Image> {
    let [w, h] = p.size;
    let fits = [w, h].iter().all(|s| (1..=MAX_SIDE).contains(s)) && p.rgba.len() == w as usize * h as usize * 4;
    fits.then(|| gltf_model::Image { name: String::new(), width: w, height: h, rgba: p.rgba.to_vec() })
}
fn lit(i: &gltf_model::Image) -> LitImage<'_> {
    LitImage { width: i.width, height: i.height, rgba: &i.rgba }
}
fn within(first: u32, count: u32, indices: usize) -> bool {
    first.checked_add(count).is_some_and(|end| end as usize <= indices)
}
fn matrices(bytes: &[u8], most: usize) -> Option<Vec<glam::Mat4>> {
    list(bytes).filter(|j: &Vec<glam::Mat4>| j.len() <= most)
}

/// What the call is, for the log.
pub(super) fn named(op: &[u8]) -> String {
    postcard::from_bytes::<Op>(op).map_or_else(|e| e.to_string(), |op| super::pak::kind(&op))
}

impl Loads {
    /// The game draws with these calls.
    pub fn shows(&self) -> bool {
        self.shows
    }

    fn later(&mut self, work: impl FnOnce(&mut ConsolePass, &mut Space) + 'static) {
        self.work.push(Box::new(work));
    }
    fn keep(&mut self, kind: usize, id: u32) -> Option<()> {
        let kept = &mut self.kept[kind];
        (kept.len() < MAX_KEPT || kept.contains_key(&id)).then(|| {
            kept.insert(id, ());
        })
    }
    fn model(&mut self, id: u32, known: Known) -> Option<()> {
        (self.models.len() < MAX_KEPT || self.models.contains_key(&id)).then(|| {
            self.models.insert(id, known);
        })
    }

    pub fn take(&mut self, op: &[u8]) -> Option<()> {
        match postcard::from_bytes(op).ok()? {
            Op::Model { id, vertices, indices, draws, images } => {
                let vertices: Vec<gltf_model::Vertex> = list(vertices)?;
                let indices = triangles(indices, vertices.len())?;
                let images = images.iter().map(image).collect::<Option<Vec<_>>>()?;
                if !draws.iter().all(|d| within(d.first_index, d.count, indices.len()) && d.texture.is_none_or(|t| t < images.len()) && d.wall.is_none_or(|w| w < 8)) {
                    return None;
                }
                self.model(id, Known { vertices: vertices.len(), indices: indices.len(), draws: draws.len(), images: images.len() })?;
                let model = ModelData { vertices, indices, prims: draws, images, ..ModelData::empty() };
                self.later(move |r, s| drop(s.models.insert(id, r.upload(&model))));
            }
            Op::Indices { model, first, indices } => {
                let known = *self.models.get(&model)?;
                // (part of triangles)
                let indices: Vec<u32> = list(indices)?;
                if !within(first, u32::try_from(indices.len()).ok()?, known.indices) || indices.iter().any(|&i| i as usize >= known.vertices) {
                    return None;
                }
                self.later(move |r, s| {
                    if let Some(m) = s.models.get(&model) {
                        r.write_indices(m, first, &indices);
                    }
                });
            }
            Op::Lit { id, vertices, indices, draws, images, lightmap } => {
                let vertices: Vec<LitVertex> = list(vertices)?;
                let indices = triangles(indices, vertices.len())?;
                let images = images.iter().map(|i| i.as_ref().map_or(Some(None), |i| image(i).map(Some))).collect::<Option<Vec<_>>>()?;
                let lightmap = match lightmap {
                    Some(l) => Some(image(&l)?),
                    None => None,
                };
                // (its draws are checked as it is made)
                self.model(id, Known { vertices: vertices.len(), indices: 0, draws: 0, images: 0 })?;
                self.later(move |r, s| {
                    let images: Vec<_> = images.iter().map(|i| i.as_ref().map(lit)).collect();
                    let mesh = LitMesh { vertices: &vertices, indices: &indices, draws: &draws, images: &images, lightmap: lightmap.as_ref().map(lit) };
                    s.models.insert(id, r.upload_lit(&mesh));
                });
            }
            Op::Sky { id, faces } => {
                let faces = faces.iter().map(image).collect::<Option<Vec<_>>>()?;
                let side = faces[0].width;
                if faces.iter().any(|f| [f.width, f.height] != [side; 2]) {
                    return None;
                }
                self.model(id, Known { vertices: 0, indices: 0, draws: 0, images: 0 })?;
                self.later(move |r, s| {
                    if let Some(m) = r.upload_sky(&std::array::from_fn(|k| lit(&faces[k]))) {
                        s.models.insert(id, m);
                    }
                });
            }
            Op::Clouds { id, layers, height } => {
                let layers = layers.iter().map(|(p, at, add)| Some((image(p)?, *at, *add))).collect::<Option<Vec<_>>>()?;
                if layers.is_empty() {
                    return None;
                }
                self.model(id, Known { vertices: 0, indices: 0, draws: 0, images: 0 })?;
                self.later(move |r, s| {
                    let layers: Vec<_> = layers.iter().map(|(i, [scale, scroll], add)| CloudImage { image: lit(i), scale: *scale, scroll: *scroll, add: *add }).collect();
                    if let Some(m) = r.upload_clouds(&layers, height) {
                        s.models.insert(id, m);
                    }
                });
            }
            Op::ModelDrop(id) => {
                self.models.remove(&id);
                self.later(move |_, s| drop(s.models.remove(&id)));
            }
            Op::Palette { id, picture } => {
                let i = image(&picture)?;
                self.keep(PALETTE, id)?;
                self.later(move |r, s| drop(s.palettes.insert(id, r.palette(i.width, i.height, &i.rgba))));
            }
            Op::PaletteDrop(id) => {
                self.kept[PALETTE].remove(&id);
                self.later(move |_, s| drop(s.palettes.remove(&id)));
            }
            Op::Paletted { model, image, size: [w, h], index, palette, row } => {
                let fits = [w, h].iter().all(|s| (1..=MAX_SIDE).contains(s)) && index.len() == w as usize * h as usize;
                if !fits || image as usize >= self.models.get(&model)?.images || !self.kept[PALETTE].contains_key(&palette) {
                    return None;
                }
                let index = index.to_vec();
                self.later(move |r, s| {
                    if let (Some(m), Some(p)) = (s.models.get_mut(&model), s.palettes.get(&palette)) {
                        r.set_paletted(m, image as usize, w, h, &index, p, row);
                    }
                });
            }
            Op::PaletteRow { model, image, row } => self.later(move |r, s| {
                if let Some(m) = s.models.get(&model) {
                    r.set_palette_row(m, image as usize, row);
                }
            }),
            Op::Instance { id, way, view_proj, model, joints } => {
                let joints = matrices(joints, MAX_JOINTS)?;
                self.keep(INSTANCE, id)?;
                self.later(move |r, s| {
                    let i = s.instances.entry(id).or_insert_with(|| r.instance());
                    match way {
                        Way::Lit { light, hide, clut_sub } => r.set_instance_lit(i, view_proj, model, light.as_ref(), &joints, hide, clut_sub),
                        Way::Sub(sub) => r.set_instance_sub(i, view_proj, model, sub),
                        Way::Floor { sub, depth, cull } => r.set_instance_floor(i, view_proj, model, sub, depth, cull),
                        Way::Semi(sub) => r.set_instance_semi(i, view_proj, sub),
                        Way::Shadow { floor, shear, hide } => r.set_instance_shadow(i, view_proj, model, &joints, floor, shear, hide),
                        Way::ShadowProxies { floor, shear, hide, all, colour } => r.set_instance_shadow_proxies(i, view_proj, model, &joints, floor, shear, hide, all, colour),
                        Way::LitMesh { sub, t } => r.set_instance_lit_mesh(i, view_proj, model, sub, t),
                    }
                });
            }
            Op::InstanceOrder { id, range, late } => {
                if range.is_some_and(|(a, b)| a > b) {
                    return None;
                }
                self.later(move |_, s| {
                    if let Some(i) = s.instances.get(&id) {
                        i.set_ot(range, late);
                    }
                    s.last.insert(id, range.map_or(0, |r| r.1));
                });
            }
            Op::InstanceClip { id, box_: [eye, lo, hi] } => self.later(move |r, s| {
                if let Some(i) = s.instances.get(&id) {
                    r.set_instance_lit_clip(i, eye, lo, hi);
                }
            }),
            Op::InstanceDrop(id) => {
                self.kept[INSTANCE].remove(&id);
                self.later(move |_, s| {
                    s.instances.remove(&id);
                    s.last.remove(&id);
                });
            }
            Op::Vram { second, words } => {
                let words: Vec<u16> = list(words).filter(|w: &Vec<u16>| w.len() == 1024 * 512)?;
                self.later(move |r, _| if second { r.upload_vram_bank1(&words) } else { r.upload_vram(&words) });
            }
            Op::Frame(f) => {
                let many = [f.items.len(), f.quads.len(), f.overlay.len(), f.screen.len()].iter().any(|&n| n > MAX_KEPT * 4);
                if many || !(0.1..=8.).contains(&f.render_scale) || f.backdrop.is_some_and(|b| !(0..=480).contains(&b.rows)) {
                    return None;
                }
                (self.frame, self.shows) = (Some(Shown::Ps1(f)), true);
            }
            Op::Ps2Model { id, vertices, indices, draws, images } => {
                let vertices: Vec<gltf_model::Vertex> = list(vertices)?;
                let indices = triangles(indices, vertices.len())?;
                let images = images.iter().map(image).collect::<Option<Vec<_>>>()?;
                if !draws.iter().all(|d: &palette_model::Draw| within(d.first, d.count, indices.len())) {
                    return None;
                }
                self.keep(PS2_MODEL, id)?;
                let model = PaletteModel { vertices, indices, draws, images, ..PaletteModel::default() };
                self.later(move |r, s| drop(s.ps2_models.insert(id, r.upload_ps2(&model))));
            }
            Op::Ps2ModelDrop(id) => {
                self.kept[PS2_MODEL].remove(&id);
                self.later(move |_, s| drop(s.ps2_models.remove(&id)));
            }
            Op::Ps2Texture { id, nearest, picture } => {
                let i = image(&picture)?;
                self.keep(PS2_TEXTURE, id)?;
                self.later(move |r, s| drop(s.ps2_textures.insert(id, r.ps2_texture(i.width, i.height, &i.rgba, nearest))));
            }
            Op::Ps2TextureDrop(id) => {
                self.kept[PS2_TEXTURE].remove(&id);
                self.later(move |_, s| drop(s.ps2_textures.remove(&id)));
            }
            Op::Ps2Instance { id, view_proj, model, light, joints } => {
                let joints = matrices(joints, ps2::MAX_JOINTS)?;
                self.keep(PS2_INSTANCE, id)?;
                self.later(move |r, s| {
                    let i = s.ps2_instances.entry(id).or_insert_with(|| r.ps2_instance());
                    r.set_ps2_instance(i, view_proj, model, &joints, light);
                });
            }
            Op::Ps2InstanceDrop(id) => {
                self.kept[PS2_INSTANCE].remove(&id);
                self.later(move |_, s| drop(s.ps2_instances.remove(&id)));
            }
            Op::Ps2Frame(f) => {
                if [f.items.len(), f.quads.len(), f.rects.len(), f.textures.len()].iter().any(|&n| n > MAX_KEPT * 4) {
                    return None;
                }
                self.depths = std::mem::take(&mut self.next_depths);
                self.once = std::mem::take(&mut self.next_once);
                (self.frame, self.shows) = (Some(Shown::Ps2(f)), true);
            }
            Op::Ps2Depths(depths) => {
                self.next_depths = list(depths).filter(|d: &Vec<f32>| d.len() <= MAX_KEPT * 4 && d.iter().all(|z| (0.0..=1.0).contains(z)))?;
            }
            Op::Ps2Once(items) => {
                self.next_once = Some(items).filter(|i| i.len() <= MAX_KEPT * 4)?;
            }
            Op::GsTexture { id, picture } => {
                let i = image(&picture)?;
                self.keep(GS_TEXTURE, id)?;
                self.later(move |r, s| drop(s.gs_textures.insert(id, r.gs_texture(i.width, i.height, &i.rgba))));
            }
            Op::GsTextureDrop(id) => {
                self.kept[GS_TEXTURE].remove(&id);
                self.later(move |_, s| drop(s.gs_textures.remove(&id)));
            }
            Op::GsFrame(f) => {
                let vertices: Vec<GsVertex> = list(f.vertices)?;
                let indices = triangles(f.indices, vertices.len())?;
                let known = |t: Option<u32>| t.is_none_or(|t| self.kept[GS_TEXTURE].contains_key(&t));
                if f.draws.len() > MAX_KEPT || !f.draws.iter().all(|d: &GsDraw| within(d.first, d.count, indices.len()) && known(d.texture)) {
                    return None;
                }
                (self.frame, self.shows) = (Some(Shown::Gs { vertices, indices, draws: f.draws, clear: f.clear }), true);
            }
        }
        Some(())
    }

    /// The draws of the model `id`.
    fn draws(&self, id: u32) -> usize {
        self.models.get(&id).map_or(0, |m| m.draws)
    }
}

/// What the game made, on the graphics card.
#[derive(Default)]
pub(super) struct Space {
    models: HashMap<u32, GpuModel>,
    palettes: HashMap<u32, Palette>,
    instances: HashMap<u32, Instance>,
    /// The end of the draws an instance shows (`set_ot`).
    last: HashMap<u32, u32>,
    ps2_models: HashMap<u32, ps2::Ps2Model>,
    ps2_textures: HashMap<u32, ps2::Ps2Texture>,
    ps2_instances: HashMap<u32, ps2::Ps2Instance>,
    gs_textures: HashMap<u32, gs::GsTexture>,
}

/// The renderer and what it drew.
#[derive(Default)]
pub(super) struct Console {
    pass: Option<ConsolePass>,
    space: Space,
}

impl Console {
    pub fn shot(&self) -> Option<&Shot> {
        self.pass.as_ref()?.shot()
    }
    /// Draw the game's new picture, if there is one.
    pub fn draw(&mut self, r: &Renderer, loads: &mut Loads) -> Option<()> {
        if !loads.shows && loads.work.is_empty() {
            return None;
        }
        let pass = self.pass.get_or_insert_with(|| ConsolePass::beside(r));
        let [w, h] = r.size();
        if pass.size() != [w, h] {
            pass.resize(w, h);
        }
        for work in loads.work.drain(..) {
            work(pass, &mut self.space);
        }
        let s = &self.space;
        match loads.frame.take()? {
            Shown::Ps1(f) => {
                pass.set_fit(f.fit);
                (pass.walls_hidden, pass.afterimage, pass.backdrop) = (f.walls_hidden, f.afterimage, f.backdrop);
                (pass.render_scale, pass.scaled_at, pass.screen) = (f.render_scale, f.scaled_at, f.screen);
                pass.ambient = f.ambient.filter(|Split { rect: [x, y, w1, h1], .. }| x.checked_add(*w1).is_some_and(|r| r <= w) && y.checked_add(*h1).is_some_and(|b| b <= h));
                let shows = |&(m, i): &(u32, u32)| {
                    let seen = s.last.get(&i).is_none_or(|&end| end as usize <= loads.draws(m));
                    seen.then_some((s.models.get(&m)?, s.instances.get(&i)?))
                };
                let items: Vec<_> = f.items.iter().filter_map(shows).collect();
                pass.frame_capture(&items, &f.quads, &f.overlay, f.clear, false);
            }
            Shown::Ps2(f) => {
                let known = f.items.iter().enumerate().filter_map(|(at, (m, i))| Some((at as u32, (s.ps2_models.get(m)?, s.ps2_instances.get(i)?))));
                let (at, items): (Vec<u32>, Vec<_>) = known.unzip();
                // (their numbers among the items there are)
                let once: Vec<u32> = (0..).zip(&at).filter(|(_, at)| loads.once.contains(at)).map(|(k, _)| k).collect();
                let textures = f.textures.iter().map(|t| s.ps2_textures.get(t)).collect::<Option<Vec<_>>>()?;
                pass.ps2_depths(&loads.depths);
                pass.ps2_once(&once);
                pass.frame_ps2_quads(&items, &f.quads, &textures, f.clip, &f.rects, f.clear);
            }
            Shown::Gs { vertices, indices, draws, clear } => {
                let textures: Vec<_> = draws.iter().map(|d| s.gs_textures.get(&d.texture?)).collect();
                pass.frame_gs(&vertices, &indices, &draws, &textures, clear);
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kumite_sdk::console::Ps2Frame;

    #[test]
    fn gs_triangles_are_whole_and_their_textures_known() {
        use kumite_sdk::console::{GsBlend, GsDepth, GsFrame};
        let mut loads = Loads::default();
        let vertices = [GsVertex::default(); 3];
        let draw =
            GsDraw { first: 0, count: 3, texture: None, clamp: [false; 2], nearest: false, blend: GsBlend::Opaque, fix: None, once: false, depth: GsDepth::Always, depth_write: true, scissor: None };
        let mut take = |indices: &[u32], draw: GsDraw| {
            let f = GsFrame { vertices: bytemuck::cast_slice(&vertices), indices: bytemuck::cast_slice(indices), draws: vec![draw], clear: [0.; 3] };
            loads.take(&postcard::to_allocvec(&Op::GsFrame(f)).unwrap()).is_some()
        };
        assert!(take(&[0, 1, 2], draw));
        assert!(!take(&[0, 1, 3], draw), "no such vertex");
        assert!(!take(&[0, 1, 2], GsDraw { first: 1, ..draw }), "past the end");
        assert!(!take(&[0, 1, 2], GsDraw { first: u32::MAX, ..draw }));
        assert!(!take(&[0, 1, 2], GsDraw { texture: Some(7), ..draw }), "no such texture");
        let texture = Op::GsTexture { id: 7, picture: Picture { size: [1, 1], rgba: &[0; 4] } };
        assert!(loads.take(&postcard::to_allocvec(&texture).unwrap()).is_some());
        let f = GsFrame { vertices: bytemuck::cast_slice(&vertices), indices: bytemuck::cast_slice(&[0u32, 1, 2]), draws: vec![GsDraw { texture: Some(7), ..draw }], clear: [0.; 3] };
        assert!(loads.take(&postcard::to_allocvec(&Op::GsFrame(f)).unwrap()).is_some());
    }

    #[test]
    fn depths_are_the_next_pictures_only() {
        let mut loads = Loads::default();
        let mut take = |op: Op| loads.take(&postcard::to_allocvec(&op).unwrap()).map(|()| loads.depths.clone());
        let frame = || Op::Ps2Frame(Box::new(Ps2Frame { items: vec![], quads: vec![], textures: vec![], clip: None, rects: vec![], clear: [0.; 3] }));
        assert_eq!(take(Op::Ps2Depths(bytemuck::cast_slice(&[0f32, 0.5, 1.]))), Some(vec![]), "not before its picture");
        assert_eq!(take(frame()), Some(vec![0., 0.5, 1.]));
        assert_eq!(take(frame()), Some(vec![]));
        assert_eq!(take(Op::Ps2Once(vec![2])), Some(vec![]));
        for wrong in [-0.1, 1.1, f32::NAN] {
            assert_eq!(take(Op::Ps2Depths(bytemuck::cast_slice(&[wrong]))), None);
        }
        assert!(take(frame()).is_some());
        assert_eq!(loads.once, [2]);
        assert!(loads.take(&postcard::to_allocvec(&frame()).unwrap()).is_some());
        assert!(loads.once.is_empty());
    }
}
