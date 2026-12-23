//! What a 3D picture is made of: vertices, the camera, lights. The renderer draws them, and a game in a pak sends them
//! (`kumite_sdk::gpu`): plain numbers, no graphics card here.
//!
//! Everything is in the converted assets' space: glTF metres, right-handed, y up.
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

/// A long array as one block of bytes.
mod block {
    use bytemuck::Pod;
    use serde::{de::Error, Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer, T: Pod, const N: usize>(a: &[T; N], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(bytemuck::cast_slice(a))
    }
    pub fn deserialize<'d, D: Deserializer<'d>, T: Pod, const N: usize>(d: D) -> Result<[T; N], D::Error> {
        let bytes = Vec::<u8>::deserialize(d)?;
        let mut a = [T::zeroed(); N];
        if bytes.len() != size_of::<[T; N]>() {
            return Err(D::Error::custom("an array of another length"));
        }
        bytemuck::cast_slice_mut(&mut a).copy_from_slice(&bytes);
        Ok(a)
    }
}

/// Debug line vertex: world position (metres), RGBA colour. Pairs of vertices form lines.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct LineVertex {
    pub pos: [f32; 3],
    pub color: [f32; 4],
}

/// A PS2 game's fighters with swaying nodes skin on up to 160 (Law's sleeves: nodes 134-147; Lei's coat: 159), and
/// the last one is the model's light 2; 10 KB of uniforms, within WebGL2's 16 KB. The shader's `bones` array is as long.
pub const MAX_BONES: usize = 161;

/// Vertex of a skinned character mesh (see the crate docs).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SkinVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub joints: [u16; 4],
    pub weights: [f32; 4],
    /// Bind-pose normal (zero: lit by the face's own normal).
    pub normal: [f32; 3],
    /// A PS2 game's fighters' depth bias, lighting and its two values (`SkinVertex::look`).
    /// Lighting 5 (a hemisphere-lit game): z is ambient share, w the blended depth alpha threshold (0 uses the default).
    pub look: [f32; 4],
}

/// Towards the fighters' light where the stage has none (metres' axes, y up; not normalised).
pub const DEFAULT_LIGHT: Vec3 = Vec3::new(0.35, 0.8, 0.5);

/// The fighters' shadows (0x8003AFCC): each fighter's shadow mesh moved along the light onto the floor, drawn in
/// one opaque colour after the stage, before the fighters; or (a PS2 game's, 0x340E28) the floor under it darkened.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    /// Towards the light (metres' axes, y up): the shadow falls the other way.
    pub toward: Vec3,
    /// The floor's height (metres).
    pub floor: f32,
    /// sRGB.
    pub colour: Vec3,
    /// A PS2 game's: the floor darkened by this much (0-1, of its displayed colour) once under each fighter's
    /// shadow, however its triangles overlap (the game draws the silhouette into a picture first); None: opaque.
    pub alpha: Option<f32>,
    /// The two fighters (metres) the shadow picture lies about (the PS2 draws one about each, 0x3424A8); None:
    /// about what the camera looks at.
    pub around: Option<[Vec3; 2]>,
}

/// A stage's light for the fighters (the original's per-stage table 0x80096C78, NCCS): the ambient, the key light's
/// colour and the direction towards it (metres' axes), the material colour (128 = 1); a fill straight from above in
/// `fill` (a PS1 game's: half the key colour).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StageLight {
    pub ambient: Vec3,
    pub key: Vec3,
    pub toward: Vec3,
    pub material: Vec3,
    pub fill: Vec3,
    /// A PS1 game's Hong Kong: the fill's colour goes from the first to the second and back, its phase on a 4096 turn
    /// stepped by the third a frame (0x80070F74).
    pub pulse: Option<([u8; 3], [u8; 3], u32)>,
    /// A PS2 game's: its two other lights (colour, towards each), and no fill from above.
    pub more: Option<[(Vec3, Vec3); 2]>,
}

/// Vertex of a static (stage) mesh: world position, atlas UV, RGBA modulation colour.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct StaticVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    /// A PS2 game's floor cell: its centre (x, z, metres, moved with the floor), its level of detail (0: every
    /// level) and the floor's count of levels; zeros elsewhere
    pub cell: [f32; 4],
    /// A PS2 game's arena: the normal and (w) how the microcode makes the texture coordinates from it (shader.wgsl
    /// `env_uv`; 0: as stored). Bit 4 enables fog; bit 5 enables a hemisphere-lit game's camera-distance fence alpha.
    pub normal: [f32; 4],
}

/// Camera in metre space (y up), like the web viewer.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    /// Horizontal reflection plane for blend 16 and reflective lit scenery.
    pub reflection: Option<f32>,
    /// Capture geometry below the water plane for refractive receivers.
    pub refraction: bool,
    pub eye: Vec3,
    pub target: Vec3,
    pub fov_y: f32,
    /// The picture stretched up and down by so much (a PS2 game: the PS2 projects as square pixels onto its 640 x 448
    /// screen, which a 4:3 television shows 480 / 448 as high).
    pub y_stretch: f32,
    /// The picture's middle moved right, in halves of the original's 4:3 width (a PS1 game's PS1 projects about x
    /// 192, OFX, of the 368 it shows).
    pub x_shift: f32,
    /// The picture's middle moved up, in halves of its height (a hemisphere-lit game's PS2 projects to line 240 of the 448
    /// it shows).
    pub y_shift: f32,
    /// The picture turned anticlockwise about the line of sight (radians).
    pub roll: f32,
    /// The backdrop drum's placement (world, metres) and its view-space Y scale.
    pub sky: Mat4,
    pub sky_y_scale: f32,
    /// Draw the drum before the stage meshes (the stage stages.json names) instead of after them.
    pub sky_first: bool,
    /// The drum's panels seen from behind are not drawn (the original hardware's NCLIP: one of the original's drums,
    /// which the camera can stand outside of); off for a drum around the camera (an extra stage's, Ball's strip).
    pub sky_cull: bool,
    /// The drum is a model drawn with depth (an arcade stage's, a PS2 game's arenas): one depth buffer for it, the
    /// floor and the fighters, so the floor hides what of the model lies under it (the arcade's helipad tower below
    /// the deck) and the model the fighters behind it. The arcade game sorts its faces instead, and so do the
    /// original's drums here; sorted by triangle, a model's large faces come out in the wrong order.
    pub sky_depth: bool,
    /// The stage's blended strips write depth too, as the PS2's (a two-light game: ZBUF ZMSK 0 until its shadows, which
    /// test against the floor's): written before the fighters, their colour as drawn.
    pub strips_depth: bool,
    /// The drum is an arcade stage's scene, which the arcade draws after its floor (OT 1010, the floor's tiles 1018 to
    /// 1021, 0x801D8FD0 / 0x801A96DC): its faces on the floor's level (the ground, 5 cm under it) over the floor, and
    /// its colours scaling its texels' bytes, 128 = 1, as the GPU does.
    pub sky_scene: bool,
    /// The drum's rows kept straight across the screen, as a panorama drawn in screen space (a PS1 game's, 0x80084560):
    /// a vertex's height over its depth, not over its distance (a drum of unit radius around the eye).
    pub sky_rows: bool,
    /// The stage's fill behind everything (sRGB 0..255), else the renderer's clear colour.
    pub background: Option<[u8; 3]>,
    /// The stage meshes' placement (the floor follows the fighters by whole map periods).
    pub floor: Mat4,
    /// The hit light on the fighters: colour × strength and its position (metres).
    pub hit_light: Option<([f32; 3], Vec3)>,
    /// Radius of a contact flash on world-space surfaces, in scene units.
    pub hit_radius: f32,
    /// Simulation tick for animated world-space surfaces.
    pub surface_tick: u32,
    /// A PS2 game's floor cells: their levels of detail and their window.
    pub floor_levels: Option<FloorLevels>,
    /// A PS2 game's arena fog: FOGCOL (sRGB 0..1) and the coefficient's line (255 + slope x depth in mm) and its
    /// floor (a PS2 game 0, a hemisphere-lit game its fog's 255 x (1 - density)).
    pub fog: Option<([f32; 3], [f32; 3])>,
    /// A two-light game's fog (0x2A5268, 0x2A5328): with `fog`, its line is A + B / depth in metres, clamped between the
    /// line's floor and this.
    pub fog_inverse: Option<f32>,
    /// Eddy's grass: the floor cells' vertices moved by a lattice ([`Grass`]).
    pub grass: Option<Grass>,
    /// A PS2 game's: the 3D pass drawn on the frame's sRGB bytes (textures, colours, blending and fog as the PS2's GS
    /// has them), where the frame has a plain view; else in its linear colour.
    pub gamma: bool,
    /// The stage meshes cut to x0..x1, z0..z1 (metres): the original's finite floor patch, where it shows.
    pub floor_clip: Option<[f32; 4]>,
    /// A PS1 game's floor colours per vertex ([`FloorShades`]).
    pub floor_shades: Option<FloorShades>,
    /// An arena with walls (the extra levels): both fighters (metres; on the floor they stand on) and a margin; stage
    /// surfaces above the lower one's floor in a tube from the camera to either fighter, nearer the camera than that fighter by more than the
    /// margin, are cut away, so walls and props between the camera and the fight do not hide it.
    pub cutaway: Option<([Vec3; 2], f32)>,
    /// With the cutaway: cut everything above the floor nearer the camera than the nearer fighter (less the margin),
    /// not just the tubes (the camera was raised over the walls).
    pub cutaway_all: bool,
    /// Stage surfaces above the floor beyond this z (metres; the camera's side of a route) are not drawn.
    pub near_cut: Option<f32>,
    /// A PS2 game's arena scenery (not its floor, nor a mesh whose vertices' `cell.w` is negative): a triangle with a
    /// corner nearer than this depth (metres; 0: none) is not drawn, as the microcode's z guard (VU1 block row
    /// 10.w, gp-0x67B0) drops it.
    pub scenery_cut: f32,
    /// The stage's light for the fighters (None: a plain key light).
    pub light: Option<StageLight>,
    /// The fighters' shadows on the floor (None: none).
    pub shadow: Option<Shadow>,
    /// A layered arena's turn about y in its place (radians): its reflections' ways are turned back by it (None: not
    /// a layered arena).
    pub env_turn: Option<f32>,
    /// The near and far clip distances (None: 0.05 and 400; a hemisphere-lit game's nlPerspective 0.1 and 1000).
    pub clip: Option<(f32, f32)>,
}

/// A PS2 game's floor cells (metres): a cell shows the level of detail its square's mean depth picks (0x340408: the
/// square `half` each way from its centre; past `limits[k]` level k + 2 when the floor has it); with a `window` of
/// cells of size `cell` (0: none), each cell is moved by whole windows into the window on `centre` (0x341218), and
/// not drawn further than `reach` from it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloorLevels {
    pub limits: [f32; 4],
    pub half: [f32; 2],
    pub cell: [f32; 2],
    pub window: [f32; 2],
    pub reach: f32,
    pub centre: [f32; 2],
}

/// A PS1 game's floor colours (128 = as drawn) at the vertices of its 11 x 11 grid round `centre` (x, z, metres): rows
/// of 11 from the least x, the rows from the greatest z, `tile` (m) apart; the floor beyond takes the nearest edge's.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloorShades {
    pub centre: [f32; 2],
    pub tile: f32,
    #[serde(with = "block")]
    pub shades: [u8; 121],
}

impl Camera {
    /// A camera with the backdrop at the origin.
    pub fn new(eye: Vec3, target: Vec3, fov_y: f32) -> Self {
        Self {
            reflection: None,
            refraction: false,
            eye,
            target,
            fov_y,
            y_stretch: 1.0,
            x_shift: 0.0,
            y_shift: 0.0,
            roll: 0.0,
            sky: Mat4::IDENTITY,
            sky_y_scale: 1.0,
            sky_first: false,
            sky_cull: true,
            sky_depth: false,
            strips_depth: false,
            sky_scene: false,
            sky_rows: false,
            background: None,
            floor: Mat4::IDENTITY,
            hit_light: None,
            hit_radius: 0.78,
            surface_tick: 0,
            floor_clip: None,
            floor_levels: None,
            fog: None,
            fog_inverse: None,
            gamma: false,
            grass: None,
            floor_shades: None,
            cutaway: None,
            cutaway_all: false,
            near_cut: None,
            scenery_cut: 0.0,
            light: None,
            shadow: None,
            env_turn: None,
            clip: None,
        }
    }

    /// The projection for a picture of `aspect` (width / height).
    pub fn projection(&self, aspect: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(self.x_shift * 4.0 / 3.0 / aspect, self.y_shift, 0.0)) * Mat4::from_scale(Vec3::new(1.0, self.y_stretch, 1.0)) * {
            let (near, far) = self.clip.unwrap_or((0.05, 400.0));
            glam::camera::rh::proj::directx::perspective(self.fov_y, aspect, near, far)
        }
    }

    /// The view matrix: a right-handed look-at, y up, then the roll.
    pub fn view(&self) -> Mat4 {
        Mat4::from_rotation_z(self.roll) * glam::camera::rh::view::look_at_mat4(self.eye, self.target, Vec3::Y)
    }
}

/// Eddy's grass lattice's corners at most (17 x 17).
pub const GRASS: usize = 289;

/// Eddy's grass (0x3D43A8, 0x3E13C8): the floor cells drawn through a lattice of x, z cells and y 0..`size` (m), a
/// top corner at each corner of the cells from `first` (x, z) by `cell`, `row` a row in `rows`, its move `moves` (m); a vertex
/// moves by its cell's top corners' moves (bilinearly) x its height / `size`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grass {
    pub first: [f32; 2],
    pub cell: [f32; 2],
    pub row: u32,
    pub rows: u32,
    pub size: f32,
    #[serde(with = "block")]
    pub moves: [[f32; 4]; GRASS],
}

/// Material interpretation for a lit mesh. Positions and
/// normals are in world space. StaticVertex.cell contains highlight strength,
/// highlight exponent, alpha role (0 coverage, 1 gloss, 2 skin gloss) and either local exposure
/// (actors, 1 for neutral lighting) or planar reflectivity (scenery).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Surface {
    /// Retain baked vertex lighting and receive shadows on the actual triangles.
    Scenery,
    /// Cast and receive shadows. Shade the posed normals with the camera lights.
    Actor,
    /// Depth-tested layer with continuous alpha. For layers, cell contains
    /// atlas columns, rows, ticks per frame and colour multiplier.
    Translucent,
    /// As above, adding light to the scene without occluding other geometry.
    Additive,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_is_read_as_it_was_sent() {
        let shades = std::array::from_fn(|i| i as u8);
        let grass = Grass { first: [1.; 2], cell: [2.; 2], row: 17, rows: 17, size: 0.5, moves: [[0.25; 4]; GRASS] };
        let cam = Camera { grass: Some(grass), floor_shades: Some(FloorShades { centre: [3.; 2], tile: 1., shades }), roll: -1., ..Camera::new(Vec3::X, Vec3::ZERO, 0.6) };
        let sent = postcard::to_allocvec(&cam).unwrap();
        assert_eq!(postcard::from_bytes::<Camera>(&sent).unwrap(), cam);
    }
}
