//! Dead or Alive 2 Hardcore's fighters and stages as they are drawn, in its matches and in Cross-fight.

use kumite_game::dead_or_alive::doa2;
mod notice;

use crate::gpu::{Camera, LineVertex, Renderer, SkinVertex, SkinnedModel, StageLight, StaticMesh, StaticVertex, Texture};
use glam::{Mat4, Vec3};
use kumite_assets::{Character, Stage};
use kumite_game::dead_or_alive::doa2::stage::Wall;
use kumite_game::dead_or_alive::doa2::vmath::Mat;
use std::path::Path;

/// A costume as drawn: one skinned model a picture (its primitives' vertices only), whether it is blended, and its
/// vertices' in the costume's.
pub fn body(r: &Renderer, ch: &Character) -> Vec<(bool, SkinnedModel, Vec<u32>)> {
    // (the costumes' texture coordinates run past 0..1: the face's, v from -0.8, wraps as the GS's REPEAT does)
    let tex: Vec<_> = ch.textures.iter().map(|t| r.texture_tiled(t.width, t.height, &t.rgba)).collect();
    let mut models = Vec::new();
    for (k, &[picture, start, end]) in ch.parts.iter().enumerate() {
        let (Some(t), Some(used)) = (tex.get(picture), ch.indices.get(start..end)) else { continue };
        let mut at = std::collections::BTreeMap::new();
        let (mut vertices, mut of): (Vec<SkinVertex>, Vec<u32>) = (Vec::new(), Vec::new());
        let indices: Vec<u32> = used
            .iter()
            .filter_map(|&i| {
                let v = ch.vertices.get(i as usize)?;
                let v = SkinVertex { pos: v.pos, uv: v.uv, joints: v.joints, weights: v.weights, normal: v.normal, look: v.look };
                Some(*at.entry(i).or_insert_with(|| {
                    vertices.push(v);
                    of.push(i);
                    vertices.len() as u32 - 1
                }))
            })
            .collect();
        // (the pack's materials are all blended: the costume's pictures' alpha cuts its hair and edges)
        let blended = if start >= ch.blend_from { 0 } else { indices.len() };
        let model = r.skinned(&vertices, &indices, blended, [blended; 2], t.clone());
        if let Some(&l) = ch.part_lights.get(k) {
            r.set_model_specular(&model, l);
        }
        models.push((blended == 0, model, of));
    }
    models
}

/// A costume's face targets (`<id>.face.json` beside its glb; none in packs before them) and the parts of `body` they
/// move.
pub fn face_of(glb: &Path, body: &[(bool, SkinnedModel, Vec<u32>)]) -> (doa2::face::Targets, Vec<usize>) {
    let v = kumite_fs::read(&glb.with_extension("face.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let t = doa2::face::Targets::from_json(&v.unwrap_or_default());
    let moved: std::collections::BTreeSet<u32> = t.moved().filter_map(|v| u32::try_from(v).ok()).collect();
    let parts = body.iter().enumerate().filter(|(_, b)| b.2.iter().any(|i| moved.contains(i))).map(|(i, _)| i).collect();
    (t, parts)
}

/// The costume's face, hands and chest drawn with the weights of `faces`, the poses of `hands` and the weight `chest`:
/// its parts' vertices and normals placed by the targets; the cloths' vertices (`cloth`: per vertex its place and
/// normal, on its first joint alone; the parts they are in) placed after.
#[allow(clippy::too_many_arguments)]
pub fn face(
    r: &Renderer,
    ch: &Character,
    body: &[(bool, SkinnedModel, Vec<u32>)],
    (targets, parts): &(doa2::face::Targets, Vec<usize>),
    faces: &[doa2::face::Morph; 2],
    hands: &[doa2::face::Hand; 2],
    chest: f32,
    cloth: (&[(u32, [f32; 3], Option<[f32; 3]>)], &[usize]),
) {
    if parts.is_empty() && cloth.1.is_empty() {
        return;
    }
    let mut pos: Vec<[f32; 3]> = ch.vertices.iter().map(|v| v.pos).collect();
    let mut nrm: Vec<[f32; 3]> = ch.vertices.iter().map(|v| v.normal).collect();
    targets.apply(faces, hands, chest, &mut pos, &mut nrm);
    let mut alone = vec![false; pos.len()];
    for &(i, p, n) in cloth.0 {
        if let (Some(at), Some(was)) = (pos.get_mut(i as usize), nrm.get_mut(i as usize)) {
            (*at, *was, alone[i as usize]) = (p, n.unwrap_or(*was), true);
        }
    }
    let mut all: Vec<usize> = parts.iter().chain(cloth.1).copied().collect();
    all.sort_unstable();
    all.dedup();
    for (_, m, of) in all.iter().filter_map(|&i| body.get(i)) {
        let v: Vec<SkinVertex> = of
            .iter()
            .filter_map(|&i| {
                let v = ch.vertices.get(i as usize)?;
                let (joints, weights) = if alone[i as usize] { ([v.joints[0], 0, 0, 0], [1.0, 0.0, 0.0, 0.0]) } else { (v.joints, v.weights) };
                Some(SkinVertex { pos: *pos.get(i as usize)?, uv: v.uv, joints, weights, normal: *nrm.get(i as usize)?, look: v.look })
            })
            .collect();
        r.update_vertices(m, 0, &v);
    }
}

/// The costume's cloths (`<id>.cloth.json` beside its glb; none in packs before them) and the body's parts their
/// vertices are in.
pub fn cloths_of(glb: &Path, body: &[(bool, SkinnedModel, Vec<u32>)]) -> (doa2::cloth::Cloths, Vec<usize>) {
    let v = kumite_fs::read(&glb.with_extension("cloth.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let c = doa2::cloth::Cloths::from_json(&v.unwrap_or_default());
    let moved: std::collections::BTreeSet<u32> = c.cloths.iter().flat_map(|c| c.verts.iter().flatten().flatten().copied()).collect();
    let parts = body.iter().enumerate().filter(|(_, b)| b.2.iter().any(|i| moved.contains(i))).map(|(i, _)| i).collect();
    (c, parts)
}

/// 0x22D530: each cloth point (columns 1..C) as its vertices, then 0x22CA50: the normals of the cloth's triangles (each
/// the sum of its triangles' (b - a) x (c - b), made unit, then copied), all placed in the bind pose so that their first
/// joint's `skin` matrix puts them where the game has them (it writes them in the bone's space).
pub fn cloth_places(c: &doa2::cloth::Cloths, ch: &Character, skin: &[Mat4]) -> Vec<(u32, [f32; 3], Option<[f32; 3]>)> {
    use std::collections::BTreeMap;
    let joint = |i: u32| ch.vertices.get(i as usize).and_then(|v| skin.get(usize::from(v.joints[0]))).copied().unwrap_or(Mat4::IDENTITY);
    let mut world: BTreeMap<u32, Vec3> = BTreeMap::new();
    for cl in &c.cloths {
        for (row, verts) in cl.rows.iter().zip(&cl.verts) {
            for (p, vs) in row.pts.iter().skip(1).zip(verts) {
                for &i in vs {
                    world.insert(i, Vec3::new(p.pos[0], p.pos[1], p.pos[2]));
                }
            }
        }
    }
    // the others the triangles take where the skin puts them
    let at = |world: &BTreeMap<u32, Vec3>, i: u32| {
        world.get(&i).copied().or_else(|| {
            let v = ch.vertices.get(i as usize)?;
            Some(v.joints.iter().zip(v.weights).map(|(&j, w)| skin.get(usize::from(j)).map_or(Vec3::ZERO, |m| m.transform_point3(Vec3::from(v.pos)) * w)).sum())
        })
    };
    let mut normal: BTreeMap<u32, Vec3> = BTreeMap::new();
    for cl in &c.cloths {
        let [clear, tris, copy] = &cl.normals;
        let first = |v: &Vec<Vec<u32>>, k: usize| v.get(k).and_then(|g| g.first()).copied();
        let mut sum: BTreeMap<u32, Vec3> = clear.iter().filter_map(|v| first(v, 0)).map(|i| (i, Vec3::ZERO)).collect();
        for t in tris {
            let Some(([a, b, c], [pa, pb, pc])) = (|| {
                let k = [first(t, 0)?, first(t, 1)?, first(t, 2)?];
                Some((k, [at(&world, k[0])?, at(&world, k[1])?, at(&world, k[2])?]))
            })() else {
                continue;
            };
            let n = (pb - pa).cross(pc - pb);
            for k in [a, b, c] {
                if let Some(s) = sum.get_mut(&k) {
                    *s += n;
                }
            }
        }
        let mut put = |g: &Vec<u32>, n: Vec3| g.iter().for_each(|&i| _ = normal.insert(i, n));
        for v in clear {
            if let (Some(g), Some(n)) = (v.first(), first(v, 0).and_then(|i| sum.get(&i))) {
                put(g, n.normalize_or_zero());
            }
        }
        for v in copy {
            let Some(n) = first(v, 0).and_then(|i| sum.get(&i)).map(|n| n.normalize_or_zero()) else { continue };
            v.iter().skip(1).for_each(|g| put(g, n));
        }
    }
    let keys: std::collections::BTreeSet<u32> = world.keys().chain(normal.keys()).copied().collect();
    keys.into_iter()
        .filter_map(|i| {
            let m = joint(i).inverse();
            let p = at(&world, i)?;
            Some((i, m.transform_point3(p).to_array(), normal.get(&i).map(|n| m.transform_vector3(*n).normalize_or_zero().to_array())))
        })
        .collect()
}

/// The lights the fighters are drawn with (kumite_game::dead_or_alive::doa2::light) as the renderer's: light 0 the key, 1 and 2 the others,
/// each towards the light.
pub fn fighter_light(l: &doa2::light::Lights) -> StageLight {
    let [a, b, c] = l.lights.map(|(way, colour)| (Vec3::from(colour), -Vec3::from(way)));
    StageLight { ambient: Vec3::from(l.ambient), key: a.0, toward: a.1, material: Vec3::ONE, fill: Vec3::ZERO, pulse: None, more: Some([b, c]) }
}

/// The fighter's `parts` lit by lights 0 and 1 of `own` where they are not the `stage`'s (0x2D3308 turns them after
/// the stage's draw).
pub fn own_lights(r: &Renderer, parts: &[(bool, SkinnedModel, Vec<u32>)], stage: &doa2::light::Lights, own: &doa2::light::Lights) {
    let l = (own.lights[..2] != stage.lights[..2]).then(|| [0, 1].map(|i| (-Vec3::from(own.lights[i].0), Vec3::from(own.lights[i].1))));
    for (_, m, _) in parts {
        r.set_model_two_lights(m, l);
    }
}

/// The fog of `f`'s stage on `cam` (kumite_game::dead_or_alive::doa2::light::Tables::fog; none in packs before it), after its field of view:
/// the VU's depth is the eye's times the tangent of half of it (0x48AFE0's w column: 0.3201 at 35.5 degrees).
pub fn set_fog(cam: &mut Camera, t: &doa2::light::Tables, f: &doa2::commands::Fight) {
    if let Some((colour, [a, b, floor], ceiling)) = t.fog(f) {
        let line = [a, b / (cam.fov_y * 0.5).tan(), floor];
        (cam.fog, cam.fog_inverse) = (Some((colour, line)), Some(ceiling));
    }
}

/// The stage as the game draws it: every chunk lifted 1 m (its draw matrix, 0x2A8900 called from 0x32E644, is a
/// translation by (0, 1, 0)): the fighters' and the camera's floor is at y = 1. The walls its draw code shows by the
/// eye (`walls`: stage_data's, kumite_game::dead_or_alive::doa2::stage) are kept with their vertices (`Scenery::shown`); a stage whose draw
/// code places its chunks itself (stage `number` 5's, 9's, 10's, 14's, 18's, 19's, 36's, 37's) keeps them all so, placed each frame (`Scenery::place`).
// shortcut: the lift is read from stage12's draws only; upgrade: check each stage's in an ee dump
pub fn stage(r: &Renderer, st: &Stage, walls: &[Wall], number: u8) -> Scenery {
    let tex: Vec<_> = st.textures.iter().map(|t| r.texture_tiled(t.width, t.height, &t.rgba)).collect();
    let mut out = Scenery { board: None, meshes: Vec::new(), walls: Vec::new(), parts: Vec::new(), order: Vec::new(), flips: Vec::new() };
    for m in st.sky.iter().chain(&st.meshes) {
        let Some(t) = tex.get(m.texture) else { continue };
        let pictures = m.frames.and_then(|(n, _)| tex.get(m.texture..m.texture + n)).map(<[_]>::to_vec);
        // (a lit batch: the shader lights it by the VU1's program (normal.w 128 more), its colour scale in the colour, the
        // highlight's colour x its scale and the lights' scale in the cell, 128 = 1)
        // (its program, character.md 12: 4, L328, no highlight and the lights' scale 1; 6, L3C8, the colour scale unlit)
        let lit = |v: &kumite_assets::Vertex, y: f32| match m.doa2_light {
            Some([_, _, r, g, b, _, _, _, _, 6.0]) => {
                StaticVertex { pos: [v.pos[0], v.pos[1] + y, v.pos[2]], uv: v.uv, color: [r / 128.0, g / 128.0, b / 128.0, v.color[3]], cell: v.cell, normal: v.normal }
            }
            Some([z, w, r, g, b, _, hr, hg, hb, program]) => {
                let (z, w) = if program == 4.0 { (0.0, 1.0) } else { (z, w) };
                StaticVertex {
                    pos: [v.pos[0], v.pos[1] + y, v.pos[2]],
                    uv: v.uv,
                    color: [r / 128.0, g / 128.0, b / 128.0, v.color[3]],
                    cell: [hr * z / 128.0, hg * z / 128.0, hb * z / 128.0, w],
                    normal: [v.normal[0], v.normal[1], v.normal[2], v.normal[3] + 128.0],
                }
            }
            None => StaticVertex { pos: [v.pos[0], v.pos[1] + y, v.pos[2]], uv: v.uv, color: v.color, cell: v.cell, normal: v.normal },
        };
        let v: Vec<StaticVertex> = m.vertices.iter().map(|v| lit(v, 1.0)).collect();
        let blend = m.chunk.and_then(|c| doa2::stage::blend(number, c)).unwrap_or(m.blend);
        // (of stage 20's, the chunks `twenty` places)
        if let Some(chunk) =
            m.chunk.filter(|&c| matches!(number, 2 | 5 | 9 | 10 | 13 | 14 | 18 | 19 | 24 | 36 | 37 | 38 | 44) || number == 20 && matches!(c, 48 | 50 | 58 | 59 | 61 | 62 | 63 | 65 | 66))
        {
            let v = m.vertices.iter().map(|v| lit(v, 0.0)).collect();
            // (stage 38's and 44's in their draw code's order, blended ones writing depth, as the GS's ZMSK 0 (M12's stage 44
            // GS dump); shortcut: 9's, 10's, 14's and 18's not, their listed (draw mode 2) chunks unported; upgrade with them)
            let in_order = matches!(number, 38 | 44);
            let list = in_order && m.doa2_list != 0;
            out.parts.push(Part { chunk, v, indices: m.indices.clone(), texture: t.clone(), blend, in_order, list, copies: Vec::new(), shown: 0 });
            out.flips.extend(pictures.map(|p| (true, out.parts.len() - 1, chunk, p)));
            continue;
        }
        let wall = m.chunk.and_then(|c| walls.iter().find(|w| w.chunk == c));
        // (a fading wall drawn through 0x2A9308: blended by its vertices' alpha)
        let blend = if wall.is_some_and(|w| w.fade) { 3 } else { blend };
        out.meshes.push(r.sorted_mesh(&v, &m.indices, t.clone()).blended(blend));
        out.flips.extend(pictures.zip(m.chunk).map(|(p, c)| (false, out.meshes.len() - 1, c, p)));
        if let Some(w) = wall {
            out.walls.push((out.meshes.len() - 1, w.clone(), v, 1.0));
        }
    }
    out
}

/// A stage's meshes and its walls: each wall mesh's index, wall, vertices and the alpha they are drawn with; and the
/// chunks its draw code moves.
pub struct Scenery {
    board: Option<notice::Notice>,
    meshes: Vec<StaticMesh>,
    walls: Vec<(usize, Wall, Vec<StaticVertex>, f32)>,
    parts: Vec<Part>,
    /// the parts' copies shown this frame (part, copy), in the draw code's order (blended ones write no depth: it decides)
    order: Vec<(usize, usize)>,
    /// the flip-books' (0x30A380) meshes (a part's: true; its index), chunks and pictures
    flips: Vec<(bool, usize, u32, Vec<std::sync::Arc<Texture>>)>,
}

/// A chunk's mesh the draw code moves: its vertices in the chunk's frame, and a copy for each time it is drawn
/// (with the matrix and alpha it was placed by), the first `shown` drawn this frame.
pub struct Part {
    chunk: u32,
    v: Vec<StaticVertex>,
    indices: Vec<u32>,
    texture: std::sync::Arc<Texture>,
    blend: u8,
    in_order: bool,
    /// a list's batches (0x2AA4F0's): drawn after the fighters and their shadows
    list: bool,
    copies: Vec<(StaticMesh, Mat, [f32; 4], f32)>,
    shown: usize,
}

impl Scenery {
    /// Each flip-book's picture: the `n(chunk)`th on from its first (`kumite_game::dead_or_alive::doa2::stage::flips`).
    pub fn flip(&mut self, n: impl Fn(u32) -> u32) {
        for (part, k, chunk, p) in &self.flips {
            let t = &p[n(*chunk) as usize % p.len()];
            match (part, self.parts.get_mut(*k), self.meshes.get_mut(*k)) {
                (true, Some(part), _) => {
                    part.texture = t.clone();
                    part.copies.iter_mut().for_each(|c| c.0.set_texture(t.clone()));
                }
                (false, _, Some(m)) => m.set_texture(t.clone()),
                _ => {}
            }
        }
    }

    /// The draw code's chunks this frame: (chunk table number, its matrix: the game's rows), each drawn so.
    pub fn place(&mut self, r: &Renderer, draws: &[(u32, Mat)]) {
        self.place_faded(r, draws, &[]);
    }

    pub fn place_rig(&mut self, r: &Renderer, storm: &doa2::stage::StormTables, fight: &doa2::commands::Fight, bolts: &[(u16, i32); 6], g: &doa2::ground::Ground) {
        let mut draws: Vec<_> = doa2::stage::thirty_eight(storm, fight, bolts, g).into_iter().map(|(c, m)| (c, m, 1.0)).collect();
        draws.extend(doa2::stage::water(fight));
        if fight.e2e0 == 44 {
            draws = draws.into_iter().filter_map(|(c, m, a)| Some((doa2::stage::forty_four(c)?, m, a))).collect();
        }
        let tints: Vec<[f32; 4]> = draws.iter().map(|d| [1.0, 1.0, 1.0, d.2]).collect();
        let draws: Vec<_> = draws.into_iter().map(|(c, m, _)| (c, m)).collect();
        self.place_scrolled(r, &draws, &tints, fight.rig.cloud_offsets(fight.e2e0));
    }

    /// `header`: what stands in the upper row, else the welcome scroll.
    pub fn notice(&mut self, r: &Renderer, names: [&str; 2], tick: u32, header: Option<&str>) {
        notice::Notice::update(&mut self.board, r, names, tick, header);
    }

    pub fn place_cage(&mut self, r: &Renderer, view: &doa2::stage::ThirtySix) {
        let draws = doa2::stage::thirty_six(view);
        let tints: Vec<[f32; 4]> = draws.iter().map(|d| [1.0, 1.0, 1.0, d.2]).collect();
        let draws: Vec<_> = draws.into_iter().map(|(c, m, _)| (c, m)).collect();
        self.place_faded(r, &draws, &tints);
    }

    /// `place`, each draw with its vertices' colour and alpha times its in `tints` (0x2A9308's alpha, 0x32A690's colour; none: 1).
    pub fn place_faded(&mut self, r: &Renderer, draws: &[(u32, Mat)], tints: &[[f32; 4]]) {
        self.place_scrolled(r, draws, tints, [0.; 2]);
    }

    pub fn place_scrolled(&mut self, r: &Renderer, draws: &[(u32, Mat)], tints: &[[f32; 4]], sky: [f32; 2]) {
        let mut order = Vec::new();
        for (k, p) in self.parts.iter_mut().enumerate() {
            let scroll = match p.chunk {
                153 => sky[0],
                154 => sky[1],
                _ => 0.,
            };
            p.shown = 0;
            for (d, (_, m)) in draws.iter().enumerate().filter(|d| d.1 .0 == p.chunk) {
                let a = tints.get(d).copied().unwrap_or([1.0; 4]);
                order.push((d, k, p.shown));
                let moved = |p: &Part| -> Vec<StaticVertex> {
                    p.v.iter()
                        .map(|v| {
                            let n = m.apply([v.normal[0], v.normal[1], v.normal[2]], 0.0);
                            let color = std::array::from_fn(|i| v.color[i] * a[i]);
                            StaticVertex { pos: m.point(v.pos), uv: [v.uv[0], v.uv[1] + scroll], normal: [n[0], n[1], n[2], v.normal[3]], color, ..*v }
                        })
                        .collect()
                };
                match p.copies.get_mut(p.shown) {
                    Some(c) if c.1 == *m && c.2 == a && c.3 == scroll => {}
                    Some(_) => {
                        let v = moved(p);
                        let c = &mut p.copies[p.shown];
                        r.move_mesh(&mut c.0, &v);
                        (c.1, c.2, c.3) = (*m, a, scroll);
                    }
                    None => {
                        let mesh = r.sorted_mesh(&moved(p), &p.indices, p.texture.clone()).blended(p.blend);
                        let mesh = if p.in_order { mesh.in_order() } else { mesh };
                        let mesh = if p.list { mesh.late() } else { mesh };
                        p.copies.push((mesh, *m, a, scroll));
                    }
                }
                p.shown += 1;
            }
        }
        order.sort_by_key(|o| o.0);
        self.order = order.into_iter().map(|o| (o.1, o.2)).collect();
    }

    /// The meshes the stage's draw code shows from the game's eye `eye` (0x64E480), fading walls faded.
    pub fn shown(&mut self, r: &Renderer, eye: [f32; 3]) -> Vec<&StaticMesh> {
        let mut hidden = vec![false; self.meshes.len()];
        for (k, w, v, drawn) in &mut self.walls {
            let Some(a) = w.alpha(eye) else {
                hidden[*k] = true;
                continue;
            };
            if a != *drawn {
                let faded: Vec<StaticVertex> = v.iter().map(|v| StaticVertex { color: [v.color[0], v.color[1], v.color[2], v.color[3] * a], ..*v }).collect();
                r.move_mesh(&mut self.meshes[*k], &faded);
                *drawn = a;
            }
        }
        let parts = self.order.iter().filter_map(|&(k, c)| self.parts.get(k)?.copies.get(c).map(|c| &c.0));
        self.meshes.iter().zip(hidden).filter(|m| !m.1).map(|m| m.0).chain(parts).chain(self.board.iter().map(|b| &b.mesh)).collect()
    }
}

/// A costume's shadow chunks: per place of its list's 0xFC the stored vertices and the triangles' corners.
pub type Shadows = Vec<Option<(Vec<[f32; 3]>, Vec<u32>)>>;

/// The costume's shadow chunks (`<id>.shadow.json` beside its glb; none in packs before them); a triangle with a corner
/// past the vertices is left out.
pub fn shadows_of(glb: &Path) -> Shadows {
    let v: Option<serde_json::Value> = kumite_fs::read(&glb.with_extension("shadow.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let chunk = |c: &serde_json::Value| -> Option<(Vec<[f32; 3]>, Vec<u32>)> {
        let pos: Vec<f32> = c["pos"].as_array()?.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect();
        let pos = pos.as_chunks::<3>().0.to_vec();
        let tris: Vec<u32> = c["tris"].as_array()?.iter().map(|x| x.as_u64().and_then(|i| u32::try_from(i).ok()).unwrap_or(u32::MAX)).collect();
        let tris = tris.as_chunks::<3>().0.iter().filter(|t| t.iter().all(|&i| (i as usize) < pos.len())).flatten().copied().collect();
        Some((pos, tris))
    };
    v.as_ref().and_then(|v| v.as_array()).map(|a| a.iter().map(chunk).collect()).unwrap_or_default()
}

/// 0x2A2410 for one side: its chunks at their places (kumite_game::dead_or_alive::doa2::shadow::places, rows as the game's), the frame's
/// factor (d / 2) / 128 (ALPHA_1 FIX, the frame's bytes) in every vertex.
pub fn shadow_chunks(s: &Shadows, places: &[(usize, doa2::vmath::Mat)], d: u8) -> Vec<Vec<LineVertex>> {
    let k = f32::from(d >> 1) / 128.0;
    places
        .iter()
        .filter_map(|(at, m)| {
            let (pos, tris) = s.get(*at)?.as_ref()?;
            Some(tris.iter().filter_map(|&i| pos.get(i as usize)).map(|&p| LineVertex { pos: m.point(p), color: [k, k, k, 1.0] }).collect())
        })
        .collect()
}

/// The costume's chains (`<id>.chains.json` beside its glb; none in packs before them) and the stage's ground
/// ([64E313] 0: its first).
pub fn chains_of(glb: &Path) -> doa2::chains::Chains {
    let v = kumite_fs::read(&glb.with_extension("chains.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    doa2::chains::Chains::from_json(&v.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use kumite_game::dead_or_alive::doa2;
    use kumite_game::dead_or_alive::doa2::light::{Director, Record, Tables};

    /// Stage 9's lights at its clock 0x72F against the PS2's (PCSX2's RAM at measurement M5's GS dump, review/doa2draw/
    /// m5/s09_gs.jsonl): the light table 0x532EA0 + 0x80 i keeps at +0x40 each light's way turned into the camera's space
    /// (0x2A5B68: 0x3797D0 by the eye's matrix; x right, y down, z ahead), which 0x2A5C70 turns into the drawn chunk's and
    /// negates for the VU1 program. Our way towards the light, negated and turned so, is the PS2's: the floor lit blue.
    #[test]
    fn stage9_lights_point_where_the_ps2s_do() {
        let r = |pitch, yaw, colour| Record { kind: 1, colour, pitch, yaw, ..Default::default() };
        let mut stages = vec![[Record::default(); 3]; 10];
        // (0x5CA3C0 + 0x90 x 9: common.json light.stages[9])
        stages[9] = [r(0, 0, [0.0; 3]), r(0x1000, 0xEC00, [1.3, 1.2, 1.0]), r(0xEE00, 0x9000, [0.23, 0.2, 0.04])];
        let t = Tables { stages, ..Default::default() };
        let f = doa2::commands::Fight { e2e0: 9, x30e8: 0x72F, ..Default::default() };
        let l = super::fighter_light(&Director::default().frame(&t, &f));
        let (eye, target) = (Vec3::new(-0.139_165_16, 1.824, 3.976_913_7), Vec3::new(-0.146_592_44, 1.824, 0.0));
        let ahead = (target - eye).normalize();
        let right = ahead.cross(Vec3::Y).normalize();
        let view = |w: Vec3| Vec3::new(w.dot(right), w.dot(ahead.cross(right)), w.dot(ahead));
        let more = l.more.unwrap_or_default()[0];
        for (toward, colour, want, want_colour) in [(l.toward, l.key, [-0.001, 0.942, -0.337], [0.0, 0.5, 1.5]), (more.1, more.0, [0.437, 0.383, 0.814], [1.3, 1.2, 1.0])] {
            let got = view(-toward);
            assert!(got.abs_diff_eq(want.into(), 0.002), "{got} vs the PS2's {want:?}");
            assert_eq!(colour, want_colour.into());
        }
    }
}
