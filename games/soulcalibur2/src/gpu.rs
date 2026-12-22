//! Where the models' meshes go: the engine's calls in the pak, the renderer itself in Cross-fight, which draws the same
//! fighters and arenas.
//! shortcut: the trait goes when Cross-fight has a pak.
use glam::{Mat4, Vec3};
use kumite_sdk::scene::{self, Filter, Scene, Surface, Vertex};
use std::cell::Cell;

/// A texture's width, height, texels and how it is read.
pub type Picture<'a> = (u32, u32, &'a [u8], Filter);

pub trait Gpu {
    type Mesh;
    fn mesh(&self, picture: Picture<'_>, surface: Surface, moves: bool, vertices: &[Vertex], indices: &[u32]) -> Self::Mesh;
    fn update(&self, mesh: &mut Self::Mesh, vertices: &[Vertex]);
}

thread_local! {
    static NEXT: Cell<u32> = const { Cell::new(1) };
}

#[derive(Default)]
pub struct Sdk {
    /// The picture's width over its height.
    pub aspect: f32,
}

/// The engine keeps it as long as this.
pub struct SdkMaterial(u32);
impl SdkMaterial {
    pub fn id(&self) -> u32 {
        self.0
    }
}
impl Drop for SdkMaterial {
    fn drop(&mut self) {
        scene::material(self.0, [0; 2], Filter::Sharp, &[]);
    }
}
pub struct SdkMesh(SdkMaterial);
impl SdkMesh {
    pub fn id(&self) -> u32 {
        self.0.id()
    }
}
impl Drop for SdkMesh {
    fn drop(&mut self) {
        scene::mesh(self.id(), 0, Surface::Actor, false, &[], &[]);
    }
}

impl Sdk {
    pub fn material(&self, w: u32, h: u32, rgba: &[u8]) -> SdkMaterial {
        material((w, h, rgba, Filter::Sharp))
    }
}
fn material((w, h, rgba, filter): Picture<'_>) -> SdkMaterial {
    let id = NEXT.replace(NEXT.get() + 1);
    scene::material(id, [w, h], filter, rgba);
    SdkMaterial(id)
}

impl Gpu for Sdk {
    type Mesh = SdkMesh;
    // (each mesh has its own texture, under the same number)
    fn mesh(&self, picture: Picture<'_>, surface: Surface, moves: bool, vertices: &[Vertex], indices: &[u32]) -> SdkMesh {
        let material = material(picture);
        scene::mesh(material.id(), material.id(), surface, moves, vertices, indices);
        SdkMesh(material)
    }
    fn update(&self, mesh: &mut SdkMesh, vertices: &[Vertex]) {
        scene::mesh_move(mesh.id(), vertices);
    }
}

/// World to clip space, as the engine draws the scene.
pub fn projection(s: &Scene, aspect: f32) -> Mat4 {
    glam::camera::rh::proj::directx::perspective(s.fov, aspect, s.clip[0], s.clip[1]) * glam::camera::rh::view::look_at_mat4(Vec3::from(s.eye), Vec3::from(s.target), Vec3::Y)
}

// (in Cross-fight's pak)
impl Gpu for kumite_sdk::gpu::Renderer {
    type Mesh = kumite_sdk::gpu::StaticMesh;
    fn mesh(&self, (w, h, rgba, filter): Picture<'_>, surface: Surface, moves: bool, vertices: &[Vertex], indices: &[u32]) -> Self::Mesh {
        let texture = match filter {
            Filter::Sharp => self.texture(w, h, rgba),
            Filter::Smooth => self.texture_filtered(w, h, rgba),
            Filter::Gloss => self.texture_gloss(w, h, rgba),
        };
        let vertices = bytemuck::cast_slice(vertices);
        let mesh = if moves { self.dynamic_mesh(vertices, indices, texture) } else { self.static_mesh(vertices, indices, texture) };
        mesh.lit_surface(match surface {
            Surface::Scenery => kumite_sdk::gpu::Surface::Scenery,
            Surface::Actor => kumite_sdk::gpu::Surface::Actor,
            Surface::Translucent => kumite_sdk::gpu::Surface::Translucent,
            Surface::Additive => kumite_sdk::gpu::Surface::Additive,
        })
    }
    fn update(&self, mesh: &mut Self::Mesh, vertices: &[Vertex]) {
        self.update_mesh(mesh, bytemuck::cast_slice(vertices));
    }
}
