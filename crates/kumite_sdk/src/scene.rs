//! A 3D picture: meshes in world space (metres, y up), a camera, light, and one shadow.
use super::{call, Call};
use glam::Vec3;
use kumite_view::StageLight;
use serde::{Deserialize, Serialize};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    /// As the mesh's [`Surface`] reads it.
    pub material: [f32; 4],
    /// Its fourth number: 16, the vertex is in the fog, or 0.
    pub normal: [f32; 4],
}

/// How a mesh is lit, and what [`Vertex::material`] is for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Surface {
    /// Its colors are its light, shadows fall on it. Material: highlight strength, highlight exponent, what the
    /// texture's alpha is (0 coverage, 1 gloss, 2 skin's gloss), how much it mirrors.
    Scenery,
    /// Lit by the scene's lights, casts and takes shadows. Material: as scenery's, then its own exposure (1: none).
    Actor,
    /// Seen through by its texture's alpha. Material: the texture's columns and rows of pictures, ticks each picture
    /// stays, a factor of the color.
    Translucent,
    /// As the last, its light added to what is behind it.
    Additive,
}

/// How a mesh's texture is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Filter {
    /// Its sharp texels.
    Sharp,
    /// Smooth, near and far.
    Smooth,
    /// Smooth, its alpha a gloss that does not bleed into the color.
    Gloss,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Light {
    pub color: [f32; 3],
    /// Towards the light.
    pub toward: [f32; 3],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    /// Up and down, in radians.
    pub fov: f32,
    /// Nothing nearer or farther than this is seen.
    pub clip: [f32; 2],
    pub background: Option<[u8; 3]>,
    /// The fog's color, and its line: the picture's share (0 to 255) at the eye, its change a millimetre, the least.
    pub fog: Option<([f32; 3], [f32; 3])>,
    pub ambient: [f32; 3],
    /// A light from above.
    pub fill: [f32; 3],
    /// The first casts the shadow.
    pub lights: [Light; 3],
    pub shadow: Option<Shadow>,
    /// A light at a place, its color times its strength, and how far it reaches.
    pub flash: Option<([f32; 3], [f32; 3])>,
    pub flash_radius: f32,
    /// The height of a floor that mirrors.
    pub mirror: Option<f32>,
    /// The tick the moving textures are at.
    pub tick: u32,
    /// Drawn in this order.
    pub meshes: Vec<u32>,
    /// Triangles of light, their [`Vertex`] bytes, with this texture.
    #[serde(serialize_with = "sparks")]
    pub sparks: Option<(u32, Vec<u8>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    /// Towards the light.
    pub toward: [f32; 3],
    pub floor: f32,
    /// How dark, 0 to 1.
    pub alpha: f32,
    /// What it is drawn sharp around.
    pub around: [[f32; 3]; 2],
}

impl Scene {
    /// Its air and lights, on a camera of the renderer.
    pub fn light(&self, camera: &mut kumite_view::Camera) {
        let v = Vec3::from_array;
        camera.gamma = true;
        camera.clip = Some((self.clip[0], self.clip[1]));
        camera.background = self.background;
        camera.fog = self.fog;
        camera.surface_tick = self.tick;
        camera.reflection = self.mirror;
        let [key, a, b] = self.lights.map(|l| (v(l.color), v(l.toward)));
        camera.light = Some(StageLight { ambient: v(self.ambient), key: key.0, toward: key.1, material: Vec3::ONE, fill: v(self.fill), pulse: None, more: Some([a, b]) });
    }
    pub fn new(eye: [f32; 3], target: [f32; 3], fov: f32) -> Self {
        Self {
            eye,
            target,
            fov,
            clip: [0.05, 400.],
            background: None,
            fog: None,
            ambient: [1.; 3],
            fill: [0.; 3],
            lights: Default::default(),
            shadow: None,
            flash: None,
            flash_radius: 0.78,
            mirror: None,
            tick: 0,
            meshes: Vec::new(),
            sparks: None,
        }
    }
}

pub fn material(id: u32, size: [u32; 2], filter: Filter, rgba: &[u8]) -> bool {
    call(&Call::Material { id, size, filter, rgba }).is_some()
}

pub fn mesh(id: u32, material: u32, surface: Surface, moves: bool, vertices: &[Vertex], indices: &[u32]) -> bool {
    call(&Call::Mesh { id, material, surface, moves, vertices: bytemuck::cast_slice(vertices), indices: bytemuck::cast_slice(indices) }).is_some()
}

pub fn mesh_move(id: u32, vertices: &[Vertex]) -> bool {
    call(&Call::MeshMove { id, vertices: bytemuck::cast_slice(vertices) }).is_some()
}

pub fn show(scene: Option<Scene>) {
    call(&Call::Scene(scene));
}

fn sparks<S: serde::Serializer>(sparks: &Option<(u32, Vec<u8>)>, s: S) -> Result<S::Ok, S::Error> {
    struct Block<'a>(&'a [u8]);
    impl Serialize for Block<'_> {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_bytes(self.0)
        }
    }
    sparks.as_ref().map(|(id, points)| (id, Block(points))).serialize(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_read_as_it_was_sent() {
        let scene = Scene { sparks: Some((7, vec![0, 200, 255])), meshes: vec![1, 300], ..Scene::new([0., 1., 2.], [3.; 3], 0.6) };
        for call in [Call::Scene(Some(scene)), Call::Scene(None), Call::Mesh { id: 1, material: 2, surface: Surface::Actor, moves: true, vertices: &[9; 200], indices: &[1, 2] }] {
            assert_eq!(postcard::from_bytes::<Call>(&postcard::to_allocvec(&call).unwrap()).unwrap(), call);
        }
    }
}
