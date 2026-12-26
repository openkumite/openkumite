//! The engine's console renderer as a game calls it: 3D and 2D as the PS1's GPU (palettes, ordering tables, its four
//! blends, on a copy of its video memory) and the PS2's GS draw them. [`ConsolePass`] has the methods of
//! `kumite_render::console`'s, so that the same code can be drawn by either; what it draws lies under the game's 2D.
//!
//! A thing lives in the engine as long as it does here.
use super::{block, call, Call};
use glam::{Mat4, Vec3};
pub use kumite_assets::console::output::gpu::*;
use kumite_assets::console::{
    formats::{
        gltf_model::{self, ModelData},
        palette_model::{self, PaletteModel},
    },
    output::{
        backdrop::Backdrop,
        layout::{Fit, Split, Viewport},
        psx_quad::PsxQuad,
    },
};
use serde::{Deserialize, Serialize};
use std::cell::Cell;

/// The most joints a model has.
pub const MAX_JOINTS: usize = 64;

/// RGBA8.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picture<'a> {
    pub size: [u32; 2],
    #[serde(serialize_with = "block")]
    pub rgba: &'a [u8],
}

/// How an instance is drawn, as the `set_instance` of its name.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Way {
    Lit { light: Option<Lighting>, hide: [u32; 2], clut_sub: u8 },
    Sub(f32),
    Floor { sub: f32, depth: [f32; 4], cull: bool },
    Semi(f32),
    Shadow { floor: f32, shear: [f32; 2], hide: [u32; 2] },
    ShadowProxies { floor: f32, shear: [f32; 2], hide: [u32; 2], all: bool, colour: [f32; 3] },
    LitMesh { sub: f32, t: f32 },
}

/// Vertices, indices, joints and video memory are bytes: `gltf_model::Vertex`, [`LitVertex`], u32, [`Mat4`], u16.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Op<'a> {
    Model {
        id: u32,
        #[serde(serialize_with = "block")]
        vertices: &'a [u8],
        #[serde(serialize_with = "block")]
        indices: &'a [u8],
        draws: Vec<gltf_model::Prim>,
        images: Vec<Picture<'a>>,
    },
    Indices {
        model: u32,
        first: u32,
        #[serde(serialize_with = "block")]
        indices: &'a [u8],
    },
    Lit {
        id: u32,
        #[serde(serialize_with = "block")]
        vertices: &'a [u8],
        #[serde(serialize_with = "block")]
        indices: &'a [u8],
        draws: Vec<LitDraw>,
        images: Vec<Option<Picture<'a>>>,
        lightmap: Option<Picture<'a>>,
    },
    Sky {
        id: u32,
        faces: [Picture<'a>; 6],
    },
    /// Each: its image, scale and scroll, and whether it is added.
    Clouds {
        id: u32,
        layers: Vec<(Picture<'a>, [[f32; 2]; 2], bool)>,
        height: f32,
    },
    /// A model of any kind.
    ModelDrop(u32),
    Palette {
        id: u32,
        picture: Picture<'a>,
    },
    PaletteDrop(u32),
    /// A model's image drawn from palette numbers.
    Paletted {
        model: u32,
        image: u32,
        size: [u32; 2],
        #[serde(serialize_with = "block")]
        index: &'a [u8],
        palette: u32,
        row: [u32; 2],
    },
    PaletteRow {
        model: u32,
        image: u32,
        row: [u32; 2],
    },
    /// Where an instance is (made by its first one).
    Instance {
        id: u32,
        way: Way,
        view_proj: Mat4,
        model: Mat4,
        #[serde(serialize_with = "block")]
        joints: &'a [u8],
    },
    InstanceOrder {
        id: u32,
        range: Option<(u32, u32)>,
        late: bool,
    },
    InstanceClip {
        id: u32,
        box_: [Vec3; 3],
    },
    InstanceDrop(u32),
    /// The video memory (1024x512), or only the copy the second pair of fighters' effects read.
    Vram {
        second: bool,
        #[serde(serialize_with = "block")]
        words: &'a [u8],
    },
    Frame(Box<Frame>),
    Ps2Model {
        id: u32,
        #[serde(serialize_with = "block")]
        vertices: &'a [u8],
        #[serde(serialize_with = "block")]
        indices: &'a [u8],
        draws: Vec<palette_model::Draw>,
        images: Vec<Picture<'a>>,
    },
    Ps2ModelDrop(u32),
    Ps2Texture {
        id: u32,
        nearest: bool,
        picture: Picture<'a>,
    },
    Ps2TextureDrop(u32),
    Ps2Instance {
        id: u32,
        view_proj: Mat4,
        model: Mat4,
        light: Ps2Light,
        #[serde(serialize_with = "block")]
        joints: &'a [u8],
    },
    Ps2InstanceDrop(u32),
    Ps2Frame(Box<Ps2Frame>),
    /// How far each of the next [`Ps2Frame`]'s quads is (f32: 0 the nearest, over everything, 1 the farthest): the
    /// models before one hide it. An engine that takes this knows `palette_model::Blend::Over` too.
    Ps2Depths(#[serde(serialize_with = "block")] &'a [u8]),
    /// A texture for [`GsFrame`]s.
    GsTexture {
        id: u32,
        picture: Picture<'a>,
    },
    GsTextureDrop(u32),
    #[serde(borrow)]
    GsFrame(GsFrame<'a>),
    /// The items of the next [`Ps2Frame`] (their numbers in its list) whose alpha blended draws leave a pixel alone where
    /// one of them was drawn already: a shadow whose parts lie over each other darkens once.
    Ps2Once(Vec<u32>),
}

/// The picture, until the next one: triangles in their order, as the PS2's GS draws them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GsFrame<'a> {
    /// [`GsVertex`]
    #[serde(serialize_with = "block")]
    pub vertices: &'a [u8],
    /// u32, three to a triangle.
    #[serde(serialize_with = "block")]
    pub indices: &'a [u8],
    pub draws: Vec<GsDraw>,
    pub clear: [f64; 3],
}

/// The picture, until the next one: `ConsolePass::frame_capture`, and its fields then.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Frame {
    /// Models and their instances.
    pub items: Vec<(u32, u32)>,
    pub quads: Vec<PsxQuad>,
    pub overlay: Vec<([f32; 4], [f32; 4])>,
    pub screen: Vec<PsxQuad>,
    pub clear: [f64; 3],
    pub fit: Fit,
    pub walls_hidden: u8,
    pub afterimage: u8,
    pub backdrop: Option<Backdrop>,
    pub ambient: Option<Split>,
    pub render_scale: f32,
    pub scaled_at: Option<usize>,
}

/// As [`Frame`], `ConsolePass::frame_ps2_quads`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ps2Frame {
    pub items: Vec<(u32, u32)>,
    pub quads: Vec<Quad2>,
    pub textures: Vec<u32>,
    pub clip: Option<[f32; 4]>,
    pub rects: Vec<Rect>,
    pub clear: [f64; 3],
}

fn send(op: &Op) -> bool {
    postcard::to_allocvec(op).is_ok_and(|op| call(&Call::Console(&op)).is_some())
}

thread_local! {
    static NEXT: Cell<u32> = const { Cell::new(1) };
}
fn new_id() -> u32 {
    NEXT.replace(NEXT.get() + 1)
}

macro_rules! kept {
    ($($(#[$doc:meta])* $name:ident, $drop:ident;)*) => {$(
        $(#[$doc])*
        pub struct $name(u32);
        impl Drop for $name {
            fn drop(&mut self) {
                send(&Op::$drop(self.0));
            }
        }
    )*};
}
kept! {
    Palette, PaletteDrop;
    /// A model placed in the world for one frame.
    Instance, InstanceDrop;
    Ps2Model, Ps2ModelDrop;
    Ps2Texture, Ps2TextureDrop;
    Ps2Instance, Ps2InstanceDrop;
    GsTexture, GsTextureDrop;
}

pub struct GpuModel {
    id: u32,
    shadow: bool,
}
impl Drop for GpuModel {
    fn drop(&mut self) {
        send(&Op::ModelDrop(self.id));
    }
}
impl GpuModel {
    /// The model has shadow proxies (`Prim::shadow`).
    pub fn has_shadow_proxy(&self) -> bool {
        self.shadow
    }
}

impl GsTexture {
    /// For [`GsDraw::texture`].
    pub fn id(&self) -> u32 {
        self.0
    }
}

impl Instance {
    pub fn set_ot(&self, range: Option<(u32, u32)>, late: bool) {
        send(&Op::InstanceOrder { id: self.0, range, late });
    }
}

fn pictures(images: &[gltf_model::Image]) -> Vec<Picture<'_>> {
    images.iter().map(|i| Picture { size: [i.width, i.height], rgba: &i.rgba }).collect()
}
fn picture<'a>(i: &LitImage<'a>) -> Picture<'a> {
    Picture { size: [i.width, i.height], rgba: i.rgba }
}

/// The renderer; its fields are the next picture's.
pub struct ConsolePass {
    size: [u32; 2],
    vp: Viewport,
    insets: Option<[f32; 4]>,
    pub walls_hidden: u8,
    pub afterimage: u8,
    pub backdrop: Option<Backdrop>,
    pub ambient: Option<Split>,
    pub render_scale: f32,
    pub scaled_at: Option<usize>,
    pub hud_scale: f32,
    pub screen: Vec<PsxQuad>,
}

impl ConsolePass {
    /// For a picture of this size, in pixels.
    pub fn new(size: [u32; 2]) -> Self {
        Self { size, vp: Viewport::new(size, Fit::Fill), insets: None, walls_hidden: 0, afterimage: 0, backdrop: None, ambient: None, render_scale: 1., scaled_at: None, hud_scale: 1., screen: vec![] }
    }
    fn layout(&mut self, fit: Fit) {
        let vp = Viewport::new(self.size, fit);
        self.vp = self.insets.map_or(vp, |i| vp.with_insets(i));
    }
    pub fn resize(&mut self, w: u32, h: u32) {
        if w > 0 && h > 0 && self.size != [w, h] {
            self.size = [w, h];
            self.layout(self.vp.fit);
        }
    }
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    pub fn set_fit(&mut self, fit: Fit) {
        self.layout(fit);
    }
    pub fn set_hud_insets(&mut self, insets: [f32; 4]) {
        self.insets = Some(insets);
        self.layout(self.vp.fit);
    }
    pub fn viewport(&self) -> &Viewport {
        &self.vp
    }

    pub fn upload_vram(&mut self, words: &[u16]) {
        send(&Op::Vram { second: false, words: bytemuck::cast_slice(words) });
    }
    pub fn upload_vram_bank1(&mut self, words: &[u16]) {
        send(&Op::Vram { second: true, words: bytemuck::cast_slice(words) });
    }

    pub fn upload(&self, m: &ModelData) -> GpuModel {
        let id = new_id();
        send(&Op::Model { id, vertices: bytemuck::cast_slice(&m.vertices), indices: bytemuck::cast_slice(&m.indices), draws: m.prims.clone(), images: pictures(&m.images) });
        GpuModel { id, shadow: m.prims.iter().any(|p| p.shadow) }
    }
    pub fn write_indices(&self, m: &GpuModel, first: u32, indices: &[u32]) {
        send(&Op::Indices { model: m.id, first, indices: bytemuck::cast_slice(indices) });
    }
    pub fn upload_lit(&self, m: &LitMesh) -> GpuModel {
        let id = new_id();
        let images = m.images.iter().map(|i| i.as_ref().map(picture)).collect();
        send(&Op::Lit { id, vertices: bytemuck::cast_slice(m.vertices), indices: bytemuck::cast_slice(m.indices), draws: m.draws.to_vec(), images, lightmap: m.lightmap.as_ref().map(picture) });
        GpuModel { id, shadow: false }
    }
    pub fn upload_sky(&self, faces: &[LitImage; 6]) -> Option<GpuModel> {
        let id = new_id();
        send(&Op::Sky { id, faces: std::array::from_fn(|k| picture(&faces[k])) }).then_some(GpuModel { id, shadow: false })
    }
    pub fn upload_clouds(&self, layers: &[CloudImage], height: f32) -> Option<GpuModel> {
        // (a sky without clouds)
        if layers.is_empty() {
            return None;
        }
        let id = new_id();
        let layers = layers.iter().take(2).map(|l| (picture(&l.image), [l.scale, l.scroll], l.add)).collect();
        send(&Op::Clouds { id, layers, height }).then_some(GpuModel { id, shadow: false })
    }
    pub fn palette(&self, w: u32, h: u32, rgba: &[u8]) -> Palette {
        let id = new_id();
        send(&Op::Palette { id, picture: Picture { size: [w, h], rgba } });
        Palette(id)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn set_paletted(&self, m: &mut GpuModel, image: usize, w: u32, h: u32, index: &[u8], palette: &Palette, row: [u32; 2]) {
        send(&Op::Paletted { model: m.id, image: image as u32, size: [w, h], index, palette: palette.0, row });
    }
    pub fn set_palette_row(&self, m: &GpuModel, image: usize, row: [u32; 2]) {
        send(&Op::PaletteRow { model: m.id, image: image as u32, row });
    }

    pub fn instance(&self) -> Instance {
        Instance(new_id())
    }
    fn place(&self, i: &Instance, view_proj: Mat4, model: Mat4, joints: &[Mat4], way: Way) {
        let joints = bytemuck::cast_slice(&joints[..joints.len().min(MAX_JOINTS)]);
        send(&Op::Instance { id: i.0, way, view_proj, model, joints });
    }
    pub fn set_instance(&self, i: &Instance, view_proj: Mat4, model: Mat4, joints: &[Mat4]) {
        self.set_instance_lit(i, view_proj, model, None, joints, [0, u32::MAX], 0);
    }
    pub fn set_instance_sub(&self, i: &Instance, view_proj: Mat4, model: Mat4, sub: f32) {
        self.place(i, view_proj, model, &[], Way::Sub(sub));
    }
    pub fn set_instance_floor(&self, i: &Instance, view_proj: Mat4, model: Mat4, sub: f32, depth: [f32; 4], cull: bool) {
        self.place(i, view_proj, model, &[], Way::Floor { sub, depth, cull });
    }
    pub fn set_instance_semi(&self, i: &Instance, view_proj: Mat4, sub: f32) {
        self.place(i, view_proj, Mat4::IDENTITY, &[], Way::Semi(sub));
    }
    #[allow(clippy::too_many_arguments)]
    pub fn set_instance_lit(&self, i: &Instance, view_proj: Mat4, model: Mat4, light: Option<&Lighting>, joints: &[Mat4], hide: [u32; 2], clut_sub: u8) {
        self.place(i, view_proj, model, joints, Way::Lit { light: light.copied(), hide, clut_sub });
    }
    #[allow(clippy::too_many_arguments)]
    pub fn set_instance_shadow(&self, i: &Instance, view_proj: Mat4, model: Mat4, joints: &[Mat4], floor: f32, shear: [f32; 2], hide: [u32; 2]) {
        self.place(i, view_proj, model, joints, Way::Shadow { floor, shear, hide });
    }
    #[allow(clippy::too_many_arguments)]
    pub fn set_instance_shadow_proxies(&self, i: &Instance, view_proj: Mat4, model: Mat4, joints: &[Mat4], floor: f32, shear: [f32; 2], hide: [u32; 2], all: bool, colour: [f32; 3]) {
        self.place(i, view_proj, model, joints, Way::ShadowProxies { floor, shear, hide, all, colour });
    }
    pub fn set_instance_lit_mesh(&self, i: &Instance, view_proj: Mat4, model: Mat4, sub: f32, t: f32) {
        self.place(i, view_proj, model, &[], Way::LitMesh { sub, t });
    }
    pub fn set_instance_lit_clip(&self, i: &Instance, eye: Vec3, lo: Vec3, hi: Vec3) {
        send(&Op::InstanceClip { id: i.0, box_: [eye, lo, hi] });
    }

    pub fn frame(&mut self, items: &[(&GpuModel, &Instance)], clear: [f64; 3]) {
        self.frame_capture(items, &[], &[], clear, false);
    }
    /// (the engine makes the captures: never any here)
    pub fn frame_capture(&mut self, items: &[(&GpuModel, &Instance)], quads: &[PsxQuad], overlay: &[([f32; 4], [f32; 4])], clear: [f64; 3], _capture: bool) -> Option<(u32, u32, Vec<u8>)> {
        send(&Op::Frame(Box::new(Frame {
            items: items.iter().map(|(m, i)| (m.id, i.0)).collect(),
            quads: quads.to_vec(),
            overlay: overlay.to_vec(),
            screen: std::mem::take(&mut self.screen),
            clear,
            fit: self.vp.fit,
            walls_hidden: self.walls_hidden,
            afterimage: self.afterimage,
            backdrop: self.backdrop.take(),
            ambient: self.ambient,
            render_scale: self.render_scale,
            scaled_at: self.scaled_at.take(),
        })));
        None
    }

    pub fn upload_ps2(&mut self, m: &PaletteModel) -> Ps2Model {
        let id = new_id();
        send(&Op::Ps2Model { id, vertices: bytemuck::cast_slice(&m.vertices), indices: bytemuck::cast_slice(&m.indices), draws: m.draws.clone(), images: pictures(&m.images) });
        Ps2Model(id)
    }
    pub fn ps2_texture(&mut self, w: u32, h: u32, rgba: &[u8], nearest: bool) -> Ps2Texture {
        let id = new_id();
        send(&Op::Ps2Texture { id, nearest, picture: Picture { size: [w, h], rgba } });
        Ps2Texture(id)
    }
    pub fn ps2_instance(&mut self) -> Ps2Instance {
        Ps2Instance(new_id())
    }
    pub fn set_ps2_instance(&self, i: &Ps2Instance, view_proj: Mat4, model: Mat4, joints: &[Mat4], light: Ps2Light) {
        let joints = bytemuck::cast_slice(&joints[..joints.len().min(palette_model::MAX_PALETTE)]);
        send(&Op::Ps2Instance { id: i.0, view_proj, model, light, joints });
    }
    /// The depths of the next picture's quads ([`Op::Ps2Depths`]). False: this engine draws them over the models.
    pub fn ps2_depths(&mut self, depths: &[f32]) -> bool {
        send(&Op::Ps2Depths(bytemuck::cast_slice(depths)))
    }
    /// The next picture's items that are drawn once a pixel ([`Op::Ps2Once`]). False: this engine draws them as the others.
    pub fn ps2_once(&mut self, items: &[u32]) -> bool {
        send(&Op::Ps2Once(items.to_vec()))
    }
    pub fn frame_ps2(&mut self, items: &[(&Ps2Model, &Ps2Instance)], rects: &[Rect], clear: [f64; 3]) -> bool {
        self.frame_ps2_quads(items, &[], &[], None, rects, clear)
    }
    pub fn frame_ps2_quads(&mut self, items: &[(&Ps2Model, &Ps2Instance)], quads: &[Quad2], textures: &[&Ps2Texture], clip: Option<[f32; 4]>, rects: &[Rect], clear: [f64; 3]) -> bool {
        send(&Op::Ps2Frame(Box::new(Ps2Frame {
            items: items.iter().map(|(m, i)| (m.0, i.0)).collect(),
            quads: quads.to_vec(),
            textures: textures.iter().map(|t| t.0).collect(),
            clip,
            rects: rects.to_vec(),
            clear,
        })))
    }

    /// A texture of [`Self::frame_gs`]. None: this engine cannot draw as the GS.
    pub fn gs_texture(&self, w: u32, h: u32, rgba: &[u8]) -> Option<GsTexture> {
        let id = new_id();
        send(&Op::GsTexture { id, picture: Picture { size: [w, h], rgba } }).then_some(GsTexture(id))
    }
    /// The picture from the GS's triangles.
    pub fn frame_gs(&self, vertices: &[GsVertex], indices: &[u32], draws: Vec<GsDraw>, clear: [f64; 3]) -> bool {
        send(&Op::GsFrame(GsFrame { vertices: bytemuck::cast_slice(vertices), indices: bytemuck::cast_slice(indices), draws, clear }))
    }
}
