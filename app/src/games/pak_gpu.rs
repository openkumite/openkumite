//! A pak's calls to the renderer (`kumite_sdk::gpu`): checked when they come, done when the next picture is drawn.
use anyhow::Result;
use kumite_render::{Camera, LineVertex, Overlay, Particles, RenderStats, Renderer, SkinVertex, SkinnedModel, StaticMesh, StaticVertex, Texture};
use kumite_sdk::gpu::{Effects, MeshKind, MeshLook, ModelLook, Op, Sampling, Sheet, View};
use std::{collections::HashMap, sync::Arc};

/// A game may ask for this much.
pub(super) const MAX_SIDE: u32 = 4096;
/// (the most seen in one arena: 49,480 meshes, its debris)
pub(super) const MAX_KEPT: usize = 1 << 17;

type Work = Box<dyn FnOnce(&mut Renderer, &mut Space)>;

/// The camera and what it sees, by the game's numbers.
struct Seen {
    camera: Camera,
    sky: Vec<u32>,
    meshes: Vec<u32>,
    models: Vec<u32>,
    lines: Vec<LineVertex>,
    particles: Option<Sprites>,
}

/// A picture's particles, by the game's numbers.
struct Sprites {
    texture: u32,
    main: [Vec<StaticVertex>; 6],
    sheets: Vec<(u32, Vec<StaticVertex>)>,
    under: Vec<(u32, Vec<StaticVertex>)>,
}

#[derive(Default)]
pub(super) struct Loads {
    work: Vec<Work>,
    /// The size of each texture, the count of each mesh's vertices, and of each model's and of its shadow's.
    textures: HashMap<u32, [u32; 2]>,
    meshes: HashMap<u32, usize>,
    models: HashMap<u32, [usize; 2]>,
    view: Option<Seen>,
    /// The next view's.
    particles: Option<Sprites>,
    /// Smooth textures and the samples of a pixel, as the game was made for.
    pub look: (bool, u32),
    /// The tick shown, for motion between it and the one before; whether the game stands still.
    pub motion: Option<(u64, bool)>,
}

pub(super) fn list<T: bytemuck::Pod>(bytes: &[u8]) -> Option<Vec<T>> {
    let whole = bytes.len().is_multiple_of(size_of::<T>());
    whole.then(|| bytes.chunks_exact(size_of::<T>()).map(bytemuck::pod_read_unaligned).collect())
}

/// Triangles of these vertices.
pub(super) fn triangles(bytes: &[u8], vertices: usize) -> Option<Vec<u32>> {
    list::<u32>(bytes).filter(|i| i.len().is_multiple_of(3) && i.iter().all(|i| (*i as usize) < vertices))
}

fn corners(bytes: &[u8]) -> Option<Vec<StaticVertex>> {
    list(bytes).filter(|v: &Vec<StaticVertex>| v.len().is_multiple_of(3))
}
fn sheets(all: &[Sheet]) -> Option<Vec<(u32, Vec<StaticVertex>)>> {
    (all.len() <= MAX_KEPT).then(|| all.iter().map(|s| Some((s.texture, corners(s.vertices)?))).collect())?
}

fn room<T>(kept: &HashMap<u32, T>, id: u32) -> bool {
    kept.len() < MAX_KEPT || kept.contains_key(&id)
}

/// (a camera that is no camera must not reach the renderer)
fn sees(c: &Camera) -> bool {
    let near = c.clip.is_none_or(|(near, far)| near > 0. && far > near && far.is_finite());
    c.eye.is_finite() && c.target.is_finite() && c.eye != c.target && (0.001..std::f32::consts::PI).contains(&c.fov_y) && near
}

impl Loads {
    /// The game draws with these calls.
    pub fn shows(&self) -> bool {
        self.view.is_some()
    }

    /// It makes something, or shows it.
    pub fn used(&self) -> bool {
        self.shows() || !self.work.is_empty()
    }

    fn later(&mut self, work: impl FnOnce(&mut Renderer, &mut Space) + 'static) {
        self.work.push(Box::new(work));
    }

    pub fn take(&mut self, op: Op) -> Option<()> {
        match op {
            Op::Texture { id, size: [w, h], sampling, rgba } => {
                let fits = [w, h].iter().all(|s| (1..=MAX_SIDE).contains(s)) && rgba.len() == w as usize * h as usize * 4;
                if !fits || !room(&self.textures, id) {
                    return None;
                }
                self.textures.insert(id, [w, h]);
                let rgba = rgba.to_vec();
                self.later(move |r, s| {
                    let texture = match sampling {
                        Sampling::Sharp => r.texture(w, h, &rgba),
                        Sampling::Smooth => r.texture_smooth(w, h, &rgba),
                        Sampling::SmoothTiled => r.texture_smooth_tiled(w, h, &rgba),
                        Sampling::SmoothClamped => r.texture_smooth_clamped(w, h, &rgba),
                        Sampling::Tiled(repeat) => r.texture_addressed(w, h, &rgba, repeat),
                        Sampling::Filtered => r.texture_filtered(w, h, &rgba),
                        Sampling::Gloss => r.texture_gloss(w, h, &rgba),
                    };
                    s.textures.insert(id, texture);
                });
            }
            Op::TexturePart { id, part: [x, y, w, h], rgba } => {
                let [tw, th] = *self.textures.get(&id)?;
                let inside = w > 0 && h > 0 && x.checked_add(w)? <= tw && y.checked_add(h)? <= th;
                if !inside || rgba.len() != w as usize * h as usize * 4 {
                    return None;
                }
                let rgba = rgba.to_vec();
                self.later(move |r, s| {
                    if let Some(t) = s.textures.get(&id) {
                        r.update_texture(t, [x, y, w, h], &rgba);
                    }
                });
            }
            Op::TextureDrop(id) => {
                self.textures.remove(&id);
                self.later(move |_, s| drop(s.textures.remove(&id)));
            }
            Op::Model { id, texture, blend_from, layers, vertices, indices } => {
                let vertices: Vec<SkinVertex> = list(vertices)?;
                let indices = triangles(indices, vertices.len())?;
                if indices.is_empty() || !self.textures.contains_key(&texture) || !room(&self.models, id) {
                    return None;
                }
                self.models.insert(id, [vertices.len(), 0]);
                self.later(move |r, s| {
                    let Some(t) = s.textures.get(&texture) else { return };
                    let model = r.skinned(&vertices, &indices, blend_from as usize, layers.map(|l| l as usize), t.clone());
                    s.models.insert(id, model);
                });
            }
            Op::ModelVertices { id, shadow, first, vertices } => {
                let vertices: Vec<SkinVertex> = list(vertices)?;
                let first = first as usize;
                if first.checked_add(vertices.len())? > self.models.get(&id)?[usize::from(shadow)] {
                    return None;
                }
                self.later(move |r, s| match s.models.get(&id) {
                    Some(m) if shadow => r.update_shadow_vertices(m, first, &vertices),
                    Some(m) => r.update_vertices(m, first, &vertices),
                    None => {}
                });
            }
            Op::ModelBones { id, bones } => {
                let bones = list(bones)?;
                self.models.get(&id)?;
                self.later(move |r, s| {
                    if let Some(m) = s.models.get(&id) {
                        r.update_bones(m, &bones);
                    }
                });
            }
            Op::ModelShadow { id, vertices, indices } => {
                let vertices: Vec<SkinVertex> = list(vertices)?;
                let indices = triangles(indices, vertices.len())?;
                self.models.get_mut(&id)?[1] = if indices.is_empty() { 0 } else { vertices.len() };
                self.later(move |r, s| {
                    if let Some(m) = s.models.get_mut(&id) {
                        r.set_shadow(m, &vertices, &indices);
                    }
                });
            }
            Op::ModelLook(id, look) => {
                self.models.get(&id)?;
                self.later(move |r, s| {
                    let Some(m) = s.models.get(&id) else { return };
                    match look {
                        ModelLook::Light(l) => r.set_model_light(m, l),
                        ModelLook::Specular(l) => r.set_model_specular(m, l),
                        ModelLook::TwoLights(l) => r.set_model_two_lights(m, l),
                        ModelLook::ShadowToward(v) => r.set_model_shadow(m, v),
                        ModelLook::Fill(f) => r.set_fill(m, f),
                        ModelLook::Early(on) => m.set_early(on),
                    }
                });
            }
            Op::ModelDrop(id) => {
                self.models.remove(&id);
                self.later(move |_, s| drop(s.models.remove(&id)));
            }
            Op::Mesh { id, texture, kind, vertices, indices } => {
                let vertices: Vec<StaticVertex> = list(vertices)?;
                let indices = triangles(indices, vertices.len())?;
                if indices.is_empty() || !self.textures.contains_key(&texture) || !room(&self.meshes, id) {
                    return None;
                }
                self.meshes.insert(id, vertices.len());
                self.later(move |r, s| {
                    let Some(t) = s.textures.get(&texture).cloned() else { return };
                    let mesh = match kind {
                        MeshKind::Static => r.static_mesh(&vertices, &indices, t),
                        MeshKind::Dynamic => r.dynamic_mesh(&vertices, &indices, t),
                        MeshKind::Sorted => r.sorted_mesh(&vertices, &indices, t),
                    };
                    s.meshes.insert(id, (kind, mesh));
                });
            }
            Op::MeshVertices { id, vertices } => {
                let vertices: Vec<StaticVertex> = list(vertices)?;
                if *self.meshes.get(&id)? != vertices.len() {
                    return None;
                }
                self.later(move |r, s| match s.meshes.get_mut(&id) {
                    Some((MeshKind::Sorted, m)) => r.move_mesh(m, &vertices),
                    Some((_, m)) => r.update_mesh(m, &vertices),
                    None => {}
                });
            }
            Op::MeshLook(id, look) => {
                self.meshes.get(&id)?;
                self.later(move |_, s| {
                    let Some((kind, m)) = s.meshes.remove(&id) else { return };
                    let mut m = match look {
                        MeshLook::Blended(b) => m.blended(b),
                        MeshLook::Shadowed(on) => m.shadowed(on),
                        MeshLook::Ordered(on) => m.ordered(on),
                        MeshLook::InOrder => m.in_order(),
                        MeshLook::Late => m.late(),
                        MeshLook::First(on) => m.first(on),
                        MeshLook::Reflecting(plane) => m.reflecting(plane),
                        MeshLook::Lit(surface) => m.lit_surface(surface),
                        MeshLook::Hidden(_) | MeshLook::Texture(_) => m,
                    };
                    match look {
                        MeshLook::Hidden(on) => m.set_hidden(on),
                        MeshLook::Texture(t) => {
                            if let Some(t) = s.textures.get(&t) {
                                m.set_texture(t.clone());
                            }
                        }
                        _ => {}
                    }
                    s.meshes.insert(id, (kind, m));
                });
            }
            Op::MeshDrop(id) => {
                self.meshes.remove(&id);
                self.later(move |_, s| drop(s.meshes.remove(&id)));
            }
            Op::Volumes { counts, vertices } => {
                let all: Vec<LineVertex> = list(vertices)?;
                let mut rest = &all[..];
                let mut chunks = Vec::new();
                for n in counts {
                    let (chunk, after) = rest.split_at_checked(n as usize).filter(|_| n.is_multiple_of(3))?;
                    chunks.push(chunk.to_vec());
                    rest = after;
                }
                self.later(move |r, _| r.set_shadow_volumes(chunks));
            }
            Op::Blobs(vertices) => {
                let vertices = corners(vertices)?;
                self.later(move |r, _| r.set_blob_shadows(vertices));
            }
            Op::View(view) => {
                let View { camera, sky, meshes, models, lines } = *view;
                let lines = list(lines).filter(|l: &Vec<LineVertex>| l.len().is_multiple_of(2))?;
                if !sees(&camera) || [&sky, &meshes, &models].iter().any(|v| v.len() > MAX_KEPT) {
                    return None;
                }
                self.view = Some(Seen { camera, sky, meshes, models, lines, particles: self.particles.take() });
            }
            Op::Look { smooth, samples } => self.look = (smooth, samples),
            Op::Motion { step, still } => self.motion = Some((step, still)),
            Op::Particles(p) => {
                let Effects { main, sheets: more, under } = *p;
                let texture = main[0].texture;
                let main = main.map(|s| corners(s.vertices));
                if main.iter().any(Option::is_none) || !more.len().is_multiple_of(3) {
                    return None;
                }
                self.particles = Some(Sprites { texture, main: main.map(Option::unwrap_or_default), sheets: sheets(&more)?, under: sheets(&under)? });
            }
            Op::Backdrop(pictures) => {
                let pictures = sheets(&pictures)?;
                self.later(move |r, s| r.set_backdrop(pictures.into_iter().filter_map(|(t, v)| Some((s.textures.get(&t)?.clone(), v))).collect()));
            }
            Op::Negative(from) => self.later(move |r, _| r.set_negative(from)),
        }
        Some(())
    }
}

/// What the game made, on the graphics card.
#[derive(Default)]
pub(super) struct Space {
    textures: HashMap<u32, Arc<Texture>>,
    meshes: HashMap<u32, (MeshKind, StaticMesh)>,
    models: HashMap<u32, SkinnedModel>,
}

impl Space {
    pub fn load(&mut self, r: &mut Renderer, loads: &mut Loads) {
        for work in loads.work.drain(..) {
            work(r, self);
        }
    }

    /// None: the game shows nothing this way.
    pub fn draw(&self, r: &mut Renderer, loads: &Loads, overlay: &mut dyn Overlay) -> Result<Option<RenderStats>> {
        let Some(v) = &loads.view else { return Ok(None) };
        let meshes = |ids: &[u32]| -> Vec<&StaticMesh> { ids.iter().filter_map(|id| Some(&self.meshes.get(id)?.1)).collect() };
        let models: Vec<&SkinnedModel> = v.models.iter().filter_map(|id| self.models.get(id)).collect();
        let texture = |id: u32| self.textures.get(&id).cloned();
        // shortcut: a picture's particles are copied once more here, until a game has so many that it shows
        let (mut more, mut under, mut main) = (Vec::new(), Vec::new(), None);
        if let Some(p) = &v.particles {
            more.extend(p.sheets.as_chunks::<3>().0.iter().filter_map(|[a, b, c]| Some((texture(a.0)?, a.1.clone(), b.1.clone(), c.1.clone()))));
            under.extend(p.under.iter().filter_map(|(t, v)| Some((texture(*t)?, v.clone()))));
            main = texture(p.texture).map(|t| (t, &p.main));
        }
        let particles = main.as_ref().map(|(texture, [alpha, additive, flat_alpha, flat_add, soft_alpha, soft_add])| Particles {
            texture,
            alpha,
            additive,
            flat_alpha,
            flat_add,
            soft_alpha,
            soft_add,
            sheets: &more,
            under: &under,
        });
        r.render_with(&v.camera, &meshes(&v.sky), &meshes(&v.meshes), &models, particles.as_ref(), &v.lines, Some(overlay)).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn a_games_wrong_models_and_views_are_refused() {
        let mut l = Loads::default();
        let points = [SkinVertex::default(); 3];
        let vertices: &[u8] = bytemuck::cast_slice(&points);
        let index = |i: [u32; 3]| i.map(u32::to_le_bytes).concat();
        let model = |l: &mut Loads, vertices: &[u8], i: [u32; 3]| l.take(Op::Model { id: 1, texture: 7, blend_from: 9, layers: [9; 2], vertices, indices: &index(i) });
        let texture = |l: &mut Loads, size, rgba: &[u8]| l.take(Op::Texture { id: 7, size, sampling: Sampling::Sharp, rgba });
        assert!(model(&mut l, vertices, [0, 1, 2]).is_none(), "no such texture");
        assert!(texture(&mut l, [2, 1], &[0; 7]).is_none() && texture(&mut l, [0, 1], &[]).is_none() && texture(&mut l, [2, 1], &[0; 8]).is_some());
        assert!(l.take(Op::TexturePart { id: 7, part: [1, 0, u32::MAX, 1], rgba: &[] }).is_none());
        assert!(l.take(Op::TexturePart { id: 7, part: [1, 0, 1, 1], rgba: &[0; 4] }).is_some());
        assert!(model(&mut l, vertices, [0, 1, 3]).is_none() && model(&mut l, &vertices[1..], [0, 1, 2]).is_none());
        assert!(model(&mut l, vertices, [0, 1, 2]).is_some());
        let part = |l: &mut Loads, first, shadow| l.take(Op::ModelVertices { id: 1, shadow, first, vertices });
        assert!(part(&mut l, 0, false).is_some() && part(&mut l, 1, false).is_none() && part(&mut l, 0, true).is_none(), "it has no shadow");
        let sheet = Sheet { texture: 7, vertices: &[] };
        let particles = |sheets| Op::Particles(Box::new(Effects { main: [sheet; 6], sheets, under: vec![] }));
        assert!(l.take(particles(vec![sheet; 2])).is_none() && l.take(particles(vec![sheet; 3])).is_some());
        assert!(l.take(Op::Backdrop(vec![Sheet { texture: 7, vertices: &[0; 5] }])).is_none());
        assert!(l.take(Op::Volumes { counts: vec![3], vertices: &[] }).is_none());
        let view = |camera| Op::View(Box::new(View { camera, sky: vec![], meshes: vec![], models: vec![1], lines: &[] }));
        assert!(l.take(view(Camera::new(Vec3::NAN, Vec3::ZERO, 1.))).is_none() && l.take(view(Camera::new(Vec3::X, Vec3::X, 1.))).is_none() && !l.shows());
        assert!(l.take(view(Camera::new(Vec3::X, Vec3::ZERO, 1.))).is_some() && l.shows());
    }
}
