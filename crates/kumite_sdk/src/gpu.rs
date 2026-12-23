//! The engine's renderer as a game calls it: skinned models, stage meshes, a camera with everything it can do. The
//! types have the methods of `kumite_render`'s, so that the same code can be drawn by either ([`scene`](super::scene)
//! is the simpler way: meshes in the world, lit).
//!
//! A thing lives in the engine as long as it does here.
use super::{block, call, Call};
use glam::{Mat4, Vec3, Vec4};
pub use kumite_view::*;
use serde::{Deserialize, Serialize};
use std::{cell::Cell, convert::Infallible, sync::Arc};

/// How a texture is read: sharp unless the player's settings smooth it, or always smooth; repeated or clamped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sampling {
    Sharp,
    Smooth,
    SmoothTiled,
    SmoothClamped,
    /// Sharp, repeated across and down, or not.
    Tiled([bool; 2]),
    /// Smooth from afar too.
    Filtered,
    /// As the last, its alpha a gloss.
    Gloss,
}

/// Which vertices of a mesh may change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeshKind {
    Static,
    Dynamic,
    /// They may, and its triangles are drawn from the farthest to the nearest.
    Sorted,
}

/// One change to how a mesh is drawn, as the method of its name.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum MeshLook {
    Blended(u8),
    Shadowed(bool),
    Ordered(bool),
    InOrder,
    Late,
    First(bool),
    Hidden(bool),
    Reflecting(Vec4),
    Lit(Surface),
    Texture(u32),
}

/// One change to how a model is drawn, as the method of its name.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ModelLook {
    Light(Option<StageLight>),
    Specular([f32; 11]),
    TwoLights(Option<[(Vec3, Vec3); 2]>),
    ShadowToward(Option<Vec3>),
    Fill(Option<(Vec3, Vec3)>),
    Early(bool),
}

/// Vertices and indices are the bytes of [`SkinVertex`], [`StaticVertex`], [`LineVertex`] and u32.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Op<'a> {
    Texture {
        id: u32,
        size: [u32; 2],
        sampling: Sampling,
        #[serde(serialize_with = "block")]
        rgba: &'a [u8],
    },
    /// The texels of a rectangle (x, y, width, height) anew.
    TexturePart {
        id: u32,
        part: [u32; 4],
        #[serde(serialize_with = "block")]
        rgba: &'a [u8],
    },
    TextureDrop(u32),
    Model {
        id: u32,
        texture: u32,
        blend_from: u32,
        layers: [u32; 2],
        #[serde(serialize_with = "block")]
        vertices: &'a [u8],
        #[serde(serialize_with = "block")]
        indices: &'a [u8],
    },
    ModelVertices {
        id: u32,
        /// The model's shadow's.
        shadow: bool,
        first: u32,
        #[serde(serialize_with = "block")]
        vertices: &'a [u8],
    },
    /// `Mat4`s by joint.
    ModelBones {
        id: u32,
        #[serde(serialize_with = "block")]
        bones: &'a [u8],
    },
    ModelShadow {
        id: u32,
        #[serde(serialize_with = "block")]
        vertices: &'a [u8],
        #[serde(serialize_with = "block")]
        indices: &'a [u8],
    },
    ModelLook(u32, ModelLook),
    ModelDrop(u32),
    Mesh {
        id: u32,
        texture: u32,
        kind: MeshKind,
        #[serde(serialize_with = "block")]
        vertices: &'a [u8],
        #[serde(serialize_with = "block")]
        indices: &'a [u8],
    },
    /// All of them.
    MeshVertices {
        id: u32,
        #[serde(serialize_with = "block")]
        vertices: &'a [u8],
    },
    MeshLook(u32, MeshLook),
    MeshDrop(u32),
    /// The next picture's shadow volumes: how many vertices each has, and all of them.
    Volumes {
        counts: Vec<u32>,
        #[serde(serialize_with = "block")]
        vertices: &'a [u8],
    },
    /// The next picture's dark patches on the floor.
    Blobs(#[serde(serialize_with = "block")] &'a [u8]),
    /// What the camera sees, under the picture ([`Call::Draw`]). It stays until the next one.
    View(Box<View<'a>>),
    /// How this game's textures look unless the player chose: smooth, and how many samples a pixel has (0: the
    /// engine decides).
    Look {
        smooth: bool,
        samples: u32,
    },
    /// The tick this picture shows: with the player's smooth motion, fighters and camera are drawn between it and the
    /// one before. `still`: the game waits, so as it is.
    Motion {
        step: u64,
        still: bool,
    },
    /// The next [`Op::View`]'s particles.
    Particles(Box<Effects<'a>>),
    /// The pictures behind the next views, in order: triangles across a 4:3 picture (x and y -1..1, y up).
    Backdrop(Vec<Sheet<'a>>),
    /// A colour the next views' pictures are taken from.
    Negative(Option<[f32; 3]>),
}

/// Triangles of [`StaticVertex`] in a texture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sheet<'a> {
    pub texture: u32,
    #[serde(serialize_with = "block")]
    pub vertices: &'a [u8],
}

/// [`Particles`], as bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effects<'a> {
    /// `alpha`, `additive`, `flat_alpha`, `flat_add`, `soft_alpha`, `soft_add`, all of one texture.
    #[serde(borrow)]
    pub main: [Sheet<'a>; 6],
    /// Three of each picture: blended, added, taken off.
    pub sheets: Vec<Sheet<'a>>,
    pub under: Vec<Sheet<'a>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View<'a> {
    pub camera: Camera,
    pub sky: Vec<u32>,
    pub meshes: Vec<u32>,
    pub models: Vec<u32>,
    #[serde(serialize_with = "block")]
    pub lines: &'a [u8],
}

fn send(op: Op) -> bool {
    call(&Call::Gpu(op)).is_some()
}

thread_local! {
    static NEXT: Cell<u32> = const { Cell::new(1) };
}
fn new_id() -> u32 {
    NEXT.replace(NEXT.get() + 1)
}

pub struct Texture(u32);
impl Drop for Texture {
    fn drop(&mut self) {
        send(Op::TextureDrop(self.0));
    }
}

pub struct SkinnedModel {
    id: u32,
    texture: Arc<Texture>,
}
impl Drop for SkinnedModel {
    fn drop(&mut self) {
        send(Op::ModelDrop(self.id));
    }
}
impl SkinnedModel {
    pub fn set_early(&self, on: bool) {
        send(Op::ModelLook(self.id, ModelLook::Early(on)));
    }
    pub fn texture(&self) -> &Texture {
        &self.texture
    }
}

pub struct StaticMesh {
    id: u32,
    _texture: Arc<Texture>,
}
impl Drop for StaticMesh {
    fn drop(&mut self) {
        send(Op::MeshDrop(self.id));
    }
}
impl StaticMesh {
    fn look(self, look: MeshLook) -> Self {
        send(Op::MeshLook(self.id, look));
        self
    }
    pub fn blended(self, blend: u8) -> Self {
        self.look(MeshLook::Blended(blend))
    }
    pub fn shadowed(self, on: bool) -> Self {
        self.look(MeshLook::Shadowed(on))
    }
    pub fn ordered(self, on: bool) -> Self {
        self.look(MeshLook::Ordered(on))
    }
    pub fn in_order(self) -> Self {
        self.look(MeshLook::InOrder)
    }
    pub fn late(self) -> Self {
        self.look(MeshLook::Late)
    }
    pub fn first(self, on: bool) -> Self {
        self.look(MeshLook::First(on))
    }
    pub fn reflecting(self, plane: Vec4) -> Self {
        self.look(MeshLook::Reflecting(plane))
    }
    pub fn lit_surface(self, surface: Surface) -> Self {
        self.look(MeshLook::Lit(surface))
    }
    pub fn set_hidden(&mut self, hidden: bool) {
        send(Op::MeshLook(self.id, MeshLook::Hidden(hidden)));
    }
    pub fn set_texture(&mut self, texture: Arc<Texture>) {
        send(Op::MeshLook(self.id, MeshLook::Texture(texture.0)));
        self._texture = texture;
    }
}

/// Drawn over the finished picture by the engine itself: a game has none.
pub type Overlay = Infallible;

/// One picture's effects, as `kumite_render::Particles` has them.
pub struct Particles<'a> {
    pub texture: &'a Texture,
    pub alpha: &'a [StaticVertex],
    pub additive: &'a [StaticVertex],
    /// Without a texture, drawn first, in this order.
    pub flat_alpha: &'a [StaticVertex],
    pub flat_add: &'a [StaticVertex],
    /// Blended by the texture's alpha, nothing cut away, drawn last.
    pub soft_alpha: &'a [StaticVertex],
    pub soft_add: &'a [StaticVertex],
    /// More pictures: each one's blended, added and taken-off triangles.
    pub sheets: &'a [(Arc<Texture>, Vec<StaticVertex>, Vec<StaticVertex>, Vec<StaticVertex>)],
    /// Blended before the fighters.
    pub under: &'a [(Arc<Texture>, Vec<StaticVertex>)],
}

fn sheet<'a>(texture: &Texture, vertices: &'a [StaticVertex]) -> Sheet<'a> {
    Sheet { texture: texture.0, vertices: bytemuck::cast_slice(vertices) }
}

pub struct Renderer {
    /// The window, in points.
    pub size: [f32; 2],
}

impl Renderer {
    pub fn aspect(&self) -> f32 {
        self.size[0] / self.size[1]
    }
    /// `k`: 1 while the game waits. (how much of the next tick is gone is otherwise the engine's to know)
    pub fn set_motion(&self, step: u64, k: f32) {
        send(Op::Motion { step, still: k >= 1. });
    }
    /// The window, in pixels.
    pub fn size(&self) -> [u32; 2] {
        self.size.map(|v| (v * super::scale()).round() as u32)
    }
    /// The longest side of a texture.
    pub fn max_texture(&self) -> u32 {
        4096
    }
    pub fn set_negative(&mut self, from: Option<[f32; 3]>) {
        send(Op::Negative(from));
    }
    pub fn set_backdrop(&mut self, pictures: Vec<(Arc<Texture>, Vec<StaticVertex>)>) {
        send(Op::Backdrop(pictures.iter().map(|(t, v)| sheet(t, v)).collect()));
    }
    pub fn look(&self, smooth: bool, samples: u32) {
        send(Op::Look { smooth, samples });
    }

    fn make(&self, width: u32, height: u32, rgba: &[u8], sampling: Sampling) -> Arc<Texture> {
        let id = new_id();
        send(Op::Texture { id, size: [width, height], sampling, rgba });
        Arc::new(Texture(id))
    }
    pub fn texture(&self, width: u32, height: u32, rgba: &[u8]) -> Arc<Texture> {
        self.make(width, height, rgba, Sampling::Sharp)
    }
    pub fn texture_smooth(&self, width: u32, height: u32, rgba: &[u8]) -> Arc<Texture> {
        self.make(width, height, rgba, Sampling::Smooth)
    }
    pub fn texture_smooth_tiled(&self, width: u32, height: u32, rgba: &[u8]) -> Arc<Texture> {
        self.make(width, height, rgba, Sampling::SmoothTiled)
    }
    pub fn texture_smooth_clamped(&self, width: u32, height: u32, rgba: &[u8]) -> Arc<Texture> {
        self.make(width, height, rgba, Sampling::SmoothClamped)
    }
    pub fn texture_tiled(&self, width: u32, height: u32, rgba: &[u8]) -> Arc<Texture> {
        self.make(width, height, rgba, Sampling::Tiled([true; 2]))
    }
    pub fn texture_addressed(&self, width: u32, height: u32, rgba: &[u8], repeat: [bool; 2]) -> Arc<Texture> {
        self.make(width, height, rgba, Sampling::Tiled(repeat))
    }
    pub fn texture_filtered(&self, width: u32, height: u32, rgba: &[u8]) -> Arc<Texture> {
        self.make(width, height, rgba, Sampling::Filtered)
    }
    pub fn texture_gloss(&self, width: u32, height: u32, rgba: &[u8]) -> Arc<Texture> {
        self.make(width, height, rgba, Sampling::Gloss)
    }
    pub fn update_texture(&self, texture: &Texture, part: [u32; 4], rgba: &[u8]) {
        send(Op::TexturePart { id: texture.0, part, rgba });
    }

    pub fn skinned(&self, vertices: &[SkinVertex], indices: &[u32], blend_from: usize, layers: [usize; 2], texture: Arc<Texture>) -> SkinnedModel {
        let id = new_id();
        send(Op::Model { id, texture: texture.0, blend_from: blend_from as u32, layers: layers.map(|l| l as u32), vertices: bytemuck::cast_slice(vertices), indices: bytemuck::cast_slice(indices) });
        SkinnedModel { id, texture }
    }
    pub fn update_vertices(&self, model: &SkinnedModel, first: usize, vertices: &[SkinVertex]) {
        send(Op::ModelVertices { id: model.id, shadow: false, first: first as u32, vertices: bytemuck::cast_slice(vertices) });
    }
    pub fn update_shadow_vertices(&self, model: &SkinnedModel, first: usize, vertices: &[SkinVertex]) {
        send(Op::ModelVertices { id: model.id, shadow: true, first: first as u32, vertices: bytemuck::cast_slice(vertices) });
    }
    pub fn update_bones(&self, model: &SkinnedModel, bones: &[Mat4]) {
        send(Op::ModelBones { id: model.id, bones: bytemuck::cast_slice(bones) });
    }
    pub fn set_shadow(&self, model: &mut SkinnedModel, vertices: &[SkinVertex], indices: &[u32]) {
        send(Op::ModelShadow { id: model.id, vertices: bytemuck::cast_slice(vertices), indices: bytemuck::cast_slice(indices) });
    }
    pub fn set_model_light(&self, model: &SkinnedModel, light: Option<StageLight>) {
        send(Op::ModelLook(model.id, ModelLook::Light(light)));
    }
    pub fn set_model_specular(&self, model: &SkinnedModel, light: [f32; 11]) {
        send(Op::ModelLook(model.id, ModelLook::Specular(light)));
    }
    pub fn set_model_two_lights(&self, model: &SkinnedModel, lights: Option<[(Vec3, Vec3); 2]>) {
        send(Op::ModelLook(model.id, ModelLook::TwoLights(lights)));
    }
    pub fn set_model_shadow(&self, model: &SkinnedModel, toward: Option<Vec3>) {
        send(Op::ModelLook(model.id, ModelLook::ShadowToward(toward)));
    }
    pub fn set_fill(&self, model: &SkinnedModel, fill: Option<(Vec3, Vec3)>) {
        send(Op::ModelLook(model.id, ModelLook::Fill(fill)));
    }

    fn mesh(&self, kind: MeshKind, vertices: &[StaticVertex], indices: &[u32], texture: Arc<Texture>) -> StaticMesh {
        let id = new_id();
        send(Op::Mesh { id, texture: texture.0, kind, vertices: bytemuck::cast_slice(vertices), indices: bytemuck::cast_slice(indices) });
        StaticMesh { id, _texture: texture }
    }
    pub fn static_mesh(&self, vertices: &[StaticVertex], indices: &[u32], texture: Arc<Texture>) -> StaticMesh {
        self.mesh(MeshKind::Static, vertices, indices, texture)
    }
    pub fn dynamic_mesh(&self, vertices: &[StaticVertex], indices: &[u32], texture: Arc<Texture>) -> StaticMesh {
        self.mesh(MeshKind::Dynamic, vertices, indices, texture)
    }
    pub fn sorted_mesh(&self, vertices: &[StaticVertex], indices: &[u32], texture: Arc<Texture>) -> StaticMesh {
        self.mesh(MeshKind::Sorted, vertices, indices, texture)
    }
    pub fn update_mesh(&self, mesh: &mut StaticMesh, vertices: &[StaticVertex]) {
        send(Op::MeshVertices { id: mesh.id, vertices: bytemuck::cast_slice(vertices) });
    }
    pub fn move_mesh(&self, mesh: &mut StaticMesh, vertices: &[StaticVertex]) {
        self.update_mesh(mesh, vertices);
    }

    pub fn set_blob_shadows(&mut self, vertices: Vec<StaticVertex>) {
        send(Op::Blobs(bytemuck::cast_slice(&vertices)));
    }
    pub fn set_shadow_volumes(&mut self, chunks: Vec<Vec<LineVertex>>) {
        send(Op::Volumes { counts: chunks.iter().map(|c| c.len() as u32).collect(), vertices: bytemuck::cast_slice(&chunks.concat()) });
    }

    #[allow(clippy::too_many_arguments)] // as the renderer's
    pub fn render_with(
        &mut self,
        camera: &Camera,
        sky: &[&StaticMesh],
        meshes: &[&StaticMesh],
        models: &[&SkinnedModel],
        particles: Option<&Particles>,
        lines: &[LineVertex],
        _overlay: Option<&mut Overlay>,
    ) -> Result<(), Infallible> {
        if let Some(p) = particles {
            let main = [p.alpha, p.additive, p.flat_alpha, p.flat_add, p.soft_alpha, p.soft_add].map(|v| sheet(p.texture, v));
            let sheets = p.sheets.iter().flat_map(|(t, over, add, off)| [over, add, off].map(|v| sheet(t, v))).collect();
            send(Op::Particles(Box::new(Effects { main, sheets, under: p.under.iter().map(|(t, v)| sheet(t, v)).collect() })));
        }
        let ids = |m: &[&StaticMesh]| m.iter().map(|m| m.id).collect();
        send(Op::View(Box::new(View { camera: *camera, sky: ids(sky), meshes: ids(meshes), models: models.iter().map(|m| m.id).collect(), lines: bytemuck::cast_slice(lines) })));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn a_model_is_made_drawn_and_dropped() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        super::super::set_handler(move |c| {
            let Call::Gpu(op) = c else { return None };
            log.borrow_mut().push(match op {
                Op::Texture { id, size: [2, 1], rgba, .. } if rgba == [7; 8] => format!("texture {id}"),
                Op::Model { texture, vertices, indices, .. } => format!("model of {texture}: {} {}", vertices.len() / size_of::<SkinVertex>(), indices.len()),
                Op::View(v) => format!("view {} {:?}", v.models.len(), v.camera.eye),
                Op::ModelDrop(_) => "model drop".into(),
                Op::TextureDrop(_) => "texture drop".into(),
                other => format!("{other:?}"),
            });
            Some(vec![])
        });
        let mut r = Renderer { size: [4., 3.] };
        let model = r.skinned(&[SkinVertex::default(); 3], &[0, 1, 2], 3, [3; 2], r.texture(2, 1, &[7; 8]));
        assert!(r.render_with(&Camera::new(Vec3::X, Vec3::ZERO, 1.), &[], &[], &[&model], None, &[], None).is_ok());
        drop(model);
        let id = seen.borrow()[0].trim_start_matches("texture ").to_owned();
        assert_eq!(*seen.borrow(), [format!("texture {id}"), format!("model of {id}: 3 12"), "view 1 Vec3(1.0, 0.0, 0.0)".into(), "model drop".into(), "texture drop".into()]);
    }
}
