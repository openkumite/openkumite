//! What the console renderer takes beside models: lights, lightmapped meshes, the PS2 game's 2D layer.
//!
//! State: none
//!
//! Engine additions: plain data, so that a pak's logic can hand it to the engine's renderer.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// A lit model's light set (`fighter_lighting::Lights` in glTF space, 1.0 = 0x1000): the GTE's light matrix (rows: the
/// directions of lights 1..3), colour matrix (rows R, G, B; columns lights 1..3) and back colour.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Lighting {
    pub dir: [[f32; 3]; 3],
    pub colour: [[f32; 3]; 3],
    pub back: [f32; 3],
}

/// A vertex: position (the model's space), texture and lightmap coordinates, colour (gamma, 1 = as the texture), the
/// texture's scroll per second.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LitVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub lm: [f32; 2],
    pub color: [f32; 4],
    pub scroll: [f32; 2],
}

/// How a surface goes over what is behind it (`LitDraw::blend`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LitBlend {
    Opaque,
    /// alpha under ½ not drawn
    Mask,
    /// alpha blended, no depth write
    Alpha,
    /// added, no depth write
    Add,
}

/// A run of triangles: indices `first..first + count`, the base and glow textures (indices into `LitMesh::images`;
/// None: grey / none), lit by the lightmap or not.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct LitDraw {
    pub first: u32,
    pub count: u32,
    pub base: Option<usize>,
    pub glow: Option<usize>,
    pub lightmap: bool,
    pub blend: LitBlend,
    pub cull: bool,
}

/// An RGBA8 image.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct LitImage<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

/// What `upload_lit` takes.
pub struct LitMesh<'a> {
    pub vertices: &'a [LitVertex],
    pub indices: &'a [u32],
    /// drawn in this order within each pass (opaque and masked first, then the blended)
    pub draws: &'a [LitDraw],
    pub images: &'a [Option<LitImage<'a>>],
    pub lightmap: Option<LitImage<'a>>,
}

/// One cloud layer of a sky (`ConsolePass::upload_clouds`): its image, its coordinates st · `scale` + t · `scroll`
/// (`formats::q3_map::CloudLayer`), added or replacing what is under it.
pub struct CloudImage<'a> {
    pub image: LitImage<'a>,
    pub scale: [f32; 2],
    pub scroll: [f32; 2],
    pub add: bool,
}

/// A rectangle of the 2D layer: x0, y0, x1, y1 in window pixels from the top left, and its colour (gamma, alpha).
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Rect {
    pub r: [f32; 4],
    pub col: [f32; 4],
}

/// How a 2D quad goes over what is behind it (the GS's ALPHA forms the game uses).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuadBlend {
    Opaque,
    /// (Cs − Cd)·As + Cd
    Alpha,
    /// Cs·As + Cd
    Add,
    /// Cd − Cs·As (an engine that takes the quads' depths knows it)
    Sub,
}

/// A textured 2D quad (the PS2 game's sprites): corners in window pixels (top left, top right, bottom left, bottom
/// right), UVs 0..1, the colour it modulates the texture with (1.0 = the GS's 0x80), its texture (an index into the
/// frame's textures; None: white), its blend.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Quad2 {
    pub xy: [[f32; 2]; 4],
    pub uv: [[f32; 2]; 4],
    /// each corner's colour (in `xy`'s order; 1.0 = the GS's 0x80, the alpha to 2.0 as its blends take it)
    pub col: [[f32; 4]; 4],
    pub tex: Option<usize>,
    pub blend: QuadBlend,
}

/// A model's light: the direction towards it (world space), the ambient and diffuse terms, a brightness over all.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Ps2Light {
    pub dir: Vec3,
    pub ambient: f32,
    pub diffuse: f32,
    pub bright: f32,
    /// the game's own vertex lighting (the game gives its lights), done per vertex from the normals
    /// turned by their joint: rows 0..2 the directions towards the lights, 3..5 their colours, 6 the ambient, 7 (x:
    /// 1 = on, y: the lit colour's scale, z: its clamp in the colour's units); all zero: off. Its x 2: fogged too, `dir`
    /// the fog's colour (gamma) and `ambient` + `diffuse` / the depth (clip w) how much of an unlit model's own colour is left,
    /// clamped to 0..1, and rows 0 and 1's w move the texture (u, v) (an engine without it draws neither). Row 7's w is not the
    /// light's: above 0 it is every vertex's alpha (a blend by the GS's FIX, which a fade changes each frame)
    pub game: [[f32; 4]; 8],
}

impl Default for Ps2Light {
    fn default() -> Self {
        Ps2Light { dir: Vec3::new(-0.35, 0.8, 0.5).normalize(), ambient: 0.62, diffuse: 0.55, bright: 1.0, game: [[0.0; 4]; 8] }
    }
}

/// A corner of the triangles the GS draws ([`GsFrame`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GsVertex {
    /// In clip space: x, y, z and w (1 / the GS's Q). z / w: 0 the farthest, 1 the nearest, as the GS counts.
    pub pos: [f32; 4],
    /// Texture coordinates, 0..1 over the texture.
    pub uv: [f32; 2],
    /// Red, green, blue, alpha as the GS takes them (128 = as the texture; without one 255 is full; alpha 128 = 1).
    pub color: [u8; 4],
    /// The fog's colour, and how much of it (255 = only it).
    pub fog: [u8; 4],
    /// [`GsLook`]'s bytes.
    pub look: [u8; 4],
}

/// How the GS makes a pixel's colour, the same for all corners of a triangle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GsLook {
    /// The texture's function (TFX: modulate, decal, highlight, highlight 2). None: no texture.
    pub texture: Option<u8>,
    /// The texture's alpha counts (TCC).
    pub texture_alpha: bool,
    /// Only pixels with more alpha than this are drawn.
    pub above: Option<u8>,
}
impl GsLook {
    pub fn bytes(self) -> [u8; 4] {
        let f = self.texture.map_or(0, |f| f & 3 | 4) | u8::from(self.texture_alpha) << 3 | u8::from(self.above.is_some()) << 4;
        [f, self.above.unwrap_or(0), 0, 0]
    }
}

/// How the pixels go over what is there (the GS's ALPHA forms). "Alpha" is the pixel's, or the draw's `fix`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GsBlend {
    Opaque,
    /// (Cs − Cd)·A + Cd
    Over,
    /// Cs·A + Cd
    Add,
    /// Cd − Cs·A
    Sub,
    /// Cd·A
    Scale,
    /// Cd: only the depth and the alpha are written
    Keep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GsDepth {
    Always,
    /// As near or nearer.
    GreaterEqual,
    /// Nearer.
    Greater,
}

/// A run of triangles drawn alike: indices `first..first + count`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GsDraw {
    pub first: u32,
    pub count: u32,
    /// The texture's id. Its colours are 0..255 and its alpha as the GS has it (128 = 1).
    pub texture: Option<u32>,
    /// It ends at its edges, across and down (else it repeats).
    pub clamp: [bool; 2],
    pub nearest: bool,
    pub blend: GsBlend,
    /// The alpha to blend with (128 = 1; None: the pixel's).
    pub fix: Option<u8>,
    /// Added or subtracted only where the picture's alpha is not 1 yet: a shadow whose parts lie over each other
    /// darkens once (the GS's destination alpha test).
    pub once: bool,
    pub depth: GsDepth,
    pub depth_write: bool,
    /// In window pixels: left, top, right, bottom.
    pub scissor: Option<[f32; 4]>,
}
