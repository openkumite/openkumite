//! DOA2's fight HUD drawn: kumite_game::dead_or_alive::doa2::hud's sprites from the game's own pictures (the pack's hud/index.json:
//! {"sprites": {id: S}, "fighters": {chr: [portrait, name, ..]}, "glows": {clut: {id: S}}}, S = [png, u, v, du, dv,
//! w, h]) on the 640 x 448
//! frame shown 4:3; on a wider window each sprite keeps its distance to its edge (P1's left, P2's right, the timer and
//! messages centred).

use anyhow::Context;
use kumite_game::dead_or_alive::doa2::hud::{Edge, Pic, Sprite};
use kumite_sdk::ui::{pos2, vec2, Color32, Painter, Rect, Texture};
use kumite_sdk::{Draw, Mix};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A picture: its png, the texels drawn (u, v, du, dv) and its size on the frame (w, h).
type Art = (String, [f32; 4], [f32; 2]);

fn art(v: &Value) -> Option<Art> {
    let n = |k: usize| v.get(k).and_then(Value::as_f64).map(|x| x as f32);
    Some((v.get(0)?.as_str()?.to_string(), [n(1)?, n(2)?, n(3)?, n(4)?], [n(5)?, n(6)?]))
}

fn told<T>(png: &str, r: anyhow::Result<T>) -> Option<T> {
    r.map_err(|e| kumite_sdk::log(&format!("hud/{png}: {e:#}"))).ok()
}

/// A PNG's size and RGBA texels.
fn picture(path: &Path) -> anyhow::Result<([u32; 2], Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(kumite_fs::read(path)?));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size().context("too large")?];
    let info = reader.next_frame(&mut buf)?;
    buf.truncate(info.buffer_size());
    if info.color_type == png::ColorType::GrayscaleAlpha {
        buf = buf.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect();
    }
    Ok(([info.width, info.height], buf))
}

pub struct Hud {
    dir: PathBuf,
    sprites: HashMap<u16, Art>,
    /// the small font's glows by (id, CLUT entry)
    glows: HashMap<(u16, u8), Art>,
    /// the two sides' portrait and name
    fighters: [[Option<Art>; 2]; 2],
    tex: HashMap<String, Option<Texture>>,
    /// the messages' pictures: their number in the engine
    bright: HashMap<(String, [u32; 4]), Option<u32>>,
}

impl Hud {
    /// The HUD of fighters `chr` (char_index), None without the pack's hud/.
    pub fn load(root: &Path, chr: [u8; 2]) -> Option<Hud> {
        let dir = root.join("hud");
        let index: Value = kumite_fs::read(&dir.join("index.json")).ok().and_then(|d| serde_json::from_slice(&d).ok())?;
        let sprites = index["sprites"].as_object()?.iter().filter_map(|(k, v)| Some((k.parse().ok()?, art(v)?))).collect();
        let fighters = chr.map(|c| [0, 1].map(|k| art(&index["fighters"][c.to_string()][k])));
        let mut glows = HashMap::new();
        for (clut, by) in index["glows"].as_object().into_iter().flatten() {
            for (id, v) in by.as_object().into_iter().flatten() {
                if let (Ok(clut), Ok(id), Some(a)) = (clut.parse(), id.parse(), art(v)) {
                    glows.insert((id, clut), a);
                }
            }
        }
        Some(Hud { dir, sprites, glows, fighters, tex: HashMap::new(), bright: HashMap::new() })
    }

    /// The sprites' widths by id in 1/16 pixels (their definitions' +8).
    pub fn widths(&self) -> Vec<i32> {
        (0..0xD11).map(|id| self.sprites.get(&id).map_or(0, |a| (a.2[0] * 16.0) as i32)).collect()
    }

    fn texture(&mut self, png: &str) -> Option<Texture> {
        let dir = &self.dir;
        self.tex.entry(png.to_string()).or_insert_with(|| told(png, picture(&dir.join(png))).map(|(size, rgba)| Texture::new(size, true, &rgba))).clone()
    }

    /// The texels `part` (x, y, width, height) of a picture, for the engine's blend.
    fn bright(&mut self, png: &str, part: [u32; 4]) -> Option<u32> {
        let (dir, next) = (&self.dir, self.bright.len() as u32 + 1);
        *self.bright.entry((png.to_string(), part)).or_insert_with(|| {
            let ([w, h], rgba) = told(png, picture(&dir.join(png)))?;
            let [x, y, dw, dh] = part;
            let (dw, dh) = (dw.min(w.saturating_sub(x)), dh.min(h.saturating_sub(y)));
            let rows = (y..y + dh).flat_map(|row| rgba[((row * w + x) * 4) as usize..][..(dw * 4) as usize].iter().copied());
            let cut: Vec<u8> = rows.collect();
            kumite_sdk::mixed(next, [dw, dh], &cut).then_some(next)
        })
    }

    /// Draw `sprites` (the queue's order) as the GS gets them: by layer, front the highest (8), in a layer the first
    /// queued in front.
    pub fn draw(&mut self, painter: &Painter, sprites: &[Sprite]) {
        let mut window = painter.screen;
        // (room for the touch controls' top row)
        if kumite_sdk::preferences().touch {
            window.min.y += 28_f32.min(window.height() * 0.08);
        }
        // the largest 4:3 area, centred, and the room beside it
        let w = window.width().min(window.height() * 4.0 / 3.0);
        let r = Rect::from_center_size(window.center(), vec2(w, w * 3.0 / 4.0));
        let wide = (window.width() - w) / 2.0;
        let mut order: Vec<&Sprite> = sprites.iter().rev().collect();
        order.sort_by_key(|s| s.layer);
        for s in order {
            let a = match s.pic {
                Pic::Id(id) => self.sprites.get(&id).cloned(),
                Pic::Glow(id, clut) => self.glows.get(&(id, clut)).cloned(),
                Pic::Fighter(p, k) => self.fighters.get(p).and_then(|f| f[k].clone()),
            };
            let Some((png, [u, v, du, dv], [w, h])) = a else { continue };
            let (w, h) = (w * s.sx, h * s.sy);
            let x0 = s.x - w * f32::from(s.anchor & 15) / 2.0;
            let y0 = s.y - h * f32::from(s.anchor >> 4) / 2.0;
            let shift = match s.edge {
                Edge::Left => -wide,
                Edge::Centre => 0.0,
                Edge::Right => wide,
            };
            let at = |x: f32, y: f32| pos2(r.left() + shift + x * r.width() / 640.0, r.top() + y * r.height() / 448.0);
            let (p0, p1) = (at(x0, y0), at(x0 + w, y0 + h));
            // (alpha over 1, the messages': the GS's blend, the background inverted under the letters)
            if s.alpha > 1.0 {
                if let Some(picture) = self.bright(&png, [u, v, du, dv].map(|n| n as u32)) {
                    painter.add(Draw::Mixed { picture, at: [p0.x, p0.y, p1.x - p0.x, p1.y - p0.y], mix: Mix::Double });
                }
                continue;
            }
            let Some(t) = self.texture(&png) else { continue };
            let [tw, th] = t.size().map(|n| n.max(1) as f32);
            let (mut u0, mut v0, mut u1, mut v1) = (u / tw, v / th, (u + du) / tw, (v + dv) / th);
            if p0.x > p1.x {
                (u0, u1) = (u1, u0);
            }
            if p0.y > p1.y {
                (v0, v1) = (v1, v0);
            }
            let tint = Color32::from_white_alpha((s.alpha.clamp(0.0, 1.0) * 255.0) as u8);
            painter.image(t.id(), Rect::from_two_pos(p0, p1), Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)), tint);
        }
    }
}
