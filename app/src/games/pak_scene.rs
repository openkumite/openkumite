//! A pak's 3D picture (`kumite_sdk::scene`) on the renderer.
use anyhow::Result;
use glam::Vec3;
use kumite_render::{Camera, Overlay, Particles, Renderer, Shadow, StageLight, StaticMesh, StaticVertex, Texture};
use kumite_sdk::scene::{Filter, Scene, Surface, Vertex};
use std::{collections::HashMap, sync::Arc};

/// A game may ask for this much.
const MAX_SIDE: u32 = 4096;
const MAX_KEPT: usize = 16384;

/// What the game made since the last picture, checked, waiting for the renderer.
enum New {
    Material(u32, Option<([u32; 2], Filter, Vec<u8>)>),
    Mesh { id: u32, material: u32, surface: Surface, moves: bool, vertices: Vec<StaticVertex>, indices: Vec<u32> },
    Move(u32, Vec<StaticVertex>),
    Drop(u32),
}

#[derive(Default)]
pub(super) struct Loads {
    new: Vec<New>,
    materials: std::collections::HashSet<u32>,
    /// Each mesh's count of vertices, if it moves.
    meshes: HashMap<u32, Option<usize>>,
    pub scene: Option<Scene>,
    /// The game drew in 3D.
    pub used: bool,
}

fn vertices(bytes: &[u8]) -> Option<Vec<StaticVertex>> {
    // (the same numbers in the same order)
    const { assert!(size_of::<Vertex>() == size_of::<StaticVertex>()) };
    bytes.len().is_multiple_of(size_of::<Vertex>()).then(|| bytemuck::pod_collect_to_vec(bytes))
}

impl Loads {
    pub fn material(&mut self, id: u32, size: [u32; 2], filter: Filter, rgba: &[u8]) -> Option<()> {
        if size.contains(&0) {
            self.materials.remove(&id);
            self.new.push(New::Material(id, None));
            return Some(());
        }
        let fits = size.iter().all(|s| *s <= MAX_SIDE) && rgba.len() == size[0] as usize * size[1] as usize * 4;
        if !fits || (self.materials.len() >= MAX_KEPT && !self.materials.contains(&id)) {
            return None;
        }
        self.materials.insert(id);
        self.new.push(New::Material(id, Some((size, filter, rgba.to_vec()))));
        Some(())
    }

    pub fn mesh(&mut self, id: u32, material: u32, surface: Surface, moves: bool, points: &[u8], indices: &[u8]) -> Option<()> {
        if indices.is_empty() {
            self.meshes.remove(&id);
            self.new.push(New::Drop(id));
            return Some(());
        }
        let vertices = vertices(points)?;
        let (indices, []) = indices.as_chunks::<4>() else { return None };
        let indices: Vec<u32> = indices.iter().map(|i| u32::from_le_bytes(*i)).collect();
        let whole = indices.len().is_multiple_of(3) && indices.iter().all(|i| (*i as usize) < vertices.len());
        if !whole || !self.materials.contains(&material) || (self.meshes.len() >= MAX_KEPT && !self.meshes.contains_key(&id)) {
            return None;
        }
        self.meshes.insert(id, moves.then_some(vertices.len()));
        self.new.push(New::Mesh { id, material, surface, moves, vertices, indices });
        Some(())
    }

    pub fn mesh_move(&mut self, id: u32, points: &[u8]) -> Option<()> {
        let vertices = vertices(points)?;
        if *self.meshes.get(&id)? != Some(vertices.len()) {
            return None;
        }
        self.new.push(New::Move(id, vertices));
        Some(())
    }

    pub fn scene(&mut self, scene: Option<Scene>) -> Option<()> {
        if let Some(s) = &scene {
            // (a camera that is no camera must not reach the renderer)
            let numbers = s.eye.iter().chain(&s.target).chain(&s.clip).chain([&s.fov]);
            let sees = numbers.clone().all(|v| v.is_finite()) && (0.001..std::f32::consts::PI).contains(&s.fov) && s.clip[0] > 0. && s.clip[1] > s.clip[0] && s.eye != s.target;
            if !sees || s.meshes.len() > MAX_KEPT || s.sparks.as_ref().is_some_and(|(_, v)| !v.len().is_multiple_of(3 * size_of::<Vertex>())) {
                return None;
            }
            self.used = true;
        }
        self.scene = scene;
        Some(())
    }
}

#[derive(Default)]
pub(super) struct Space {
    materials: HashMap<u32, Arc<Texture>>,
    meshes: HashMap<u32, StaticMesh>,
}

impl Space {
    pub fn load(&mut self, r: &Renderer, loads: &mut Loads) {
        for new in loads.new.drain(..) {
            match new {
                New::Material(id, None) => drop(self.materials.remove(&id)),
                New::Material(id, Some(([w, h], filter, rgba))) => {
                    let texture = match filter {
                        Filter::Sharp => r.texture(w, h, &rgba),
                        Filter::Smooth => r.texture_filtered(w, h, &rgba),
                        Filter::Gloss => r.texture_gloss(w, h, &rgba),
                    };
                    self.materials.insert(id, texture);
                }
                New::Mesh { id, material, surface, moves, vertices, indices } => {
                    let Some(texture) = self.materials.get(&material).cloned() else { continue };
                    let mesh = if moves { r.dynamic_mesh(&vertices, &indices, texture) } else { r.static_mesh(&vertices, &indices, texture) };
                    self.meshes.insert(
                        id,
                        mesh.lit_surface(match surface {
                            Surface::Scenery => kumite_render::Surface::Scenery,
                            Surface::Actor => kumite_render::Surface::Actor,
                            Surface::Translucent => kumite_render::Surface::Translucent,
                            Surface::Additive => kumite_render::Surface::Additive,
                        }),
                    );
                }
                New::Move(id, vertices) => {
                    if let Some(mesh) = self.meshes.get_mut(&id) {
                        r.update_mesh(mesh, &vertices);
                    }
                }
                New::Drop(id) => drop(self.meshes.remove(&id)),
            }
        }
    }

    pub fn draw(&self, r: &mut Renderer, scene: Option<&Scene>, overlay: &mut dyn Overlay) -> Result<()> {
        let Some(s) = scene else {
            r.render_with(&Camera::new(Vec3::Z, Vec3::ZERO, 0.665), &[], &[], &[], None, &[], Some(overlay))?;
            return Ok(());
        };
        let v = Vec3::from_array;
        let mut camera = Camera::new(v(s.eye), v(s.target), s.fov);
        lighting(&mut camera, s);
        camera.hit_light = s.flash.map(|(color, at)| (color, v(at)));
        camera.hit_radius = s.flash_radius;
        camera.shadow = s.shadow.map(|d| Shadow { toward: v(d.toward), floor: d.floor, colour: Vec3::ZERO, alpha: Some(d.alpha), around: Some(d.around.map(v)) });
        let meshes: Vec<&StaticMesh> = s.meshes.iter().filter_map(|id| self.meshes.get(id)).collect();
        let sparks = s.sparks.as_ref().and_then(|(id, points)| Some((self.materials.get(id)?, vertices(points)?)));
        let particles = sparks.as_ref().filter(|(_, points)| !points.is_empty()).map(|(texture, points)| Particles {
            texture,
            alpha: &[],
            additive: &[],
            flat_alpha: &[],
            flat_add: &[],
            soft_alpha: &[],
            soft_add: points,
            sheets: &[],
            under: &[],
        });
        r.render_with(&camera, &[], &meshes, &[], particles.as_ref(), &[], Some(overlay))?;
        Ok(())
    }
}

/// The scene's air and lights, for Cross-fight's own camera too.
pub(super) fn lighting(camera: &mut Camera, s: &Scene) {
    let v = Vec3::from_array;
    camera.gamma = true;
    camera.clip = Some((s.clip[0], s.clip[1]));
    camera.background = s.background;
    camera.fog = s.fog;
    camera.surface_tick = s.tick;
    camera.reflection = s.mirror;
    let [key, a, b] = s.lights.map(|l| (v(l.color), v(l.toward)));
    camera.light = Some(StageLight { ambient: v(s.ambient), key: key.0, toward: key.1, material: Vec3::ONE, fill: v(s.fill), pulse: None, more: Some([a, b]) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_games_wrong_meshes_and_cameras_are_refused() {
        let mut l = Loads::default();
        let points = [Vertex::default(); 3];
        let bytes: &[u8] = bytemuck::cast_slice(&points);
        let index = |i: [u32; 3]| i.map(u32::to_le_bytes).concat();
        let mesh = |l: &mut Loads, points: &[u8], i: [u32; 3]| l.mesh(1, 7, Surface::Actor, true, points, &index(i));
        assert!(mesh(&mut l, bytes, [0, 1, 2]).is_none(), "no such material");
        assert!(l.material(7, [2, 1], Filter::Sharp, &[0; 7]).is_none() && l.material(7, [9000, 1], Filter::Sharp, &[0; 36000]).is_none());
        assert!(l.material(7, [2, 1], Filter::Sharp, &[0; 8]).is_some());
        assert!(mesh(&mut l, bytes, [0, 1, 3]).is_none() && mesh(&mut l, &bytes[1..], [0, 1, 2]).is_none());
        assert!(l.mesh_move(1, bytes).is_none(), "no such mesh");
        assert!(mesh(&mut l, bytes, [0, 1, 2]).is_some());
        assert!(l.mesh_move(1, bytes).is_some() && l.mesh_move(1, &bytes[..size_of::<Vertex>()]).is_none());
        let good = Scene::new([0., 0., 1.], [0.; 3], 0.6);
        for bad in [Scene { fov: f32::NAN, ..good.clone() }, Scene { eye: [0.; 3], ..good.clone() }, Scene { clip: [0., 1.], ..good.clone() }] {
            assert!(l.scene(Some(bad)).is_none());
        }
        assert!(l.scene(Some(good)).is_some() && l.used);
    }
}
