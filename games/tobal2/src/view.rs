//! Present a single nearest-filtered console frame at 4:3 on all hosts.
use super::{
    art::Art,
    frame::MatchScene,
    hud,
    menu::{Menu, Screen},
    paint::{Painter, Rect, BLACK},
    raster::{Pixel, H, W},
};
use anyhow::Result;
use kumite_game::tobal2::fight::Fight;
use std::path::Path;

pub struct Scene {
    game: MatchScene,
    art: Art,
}
impl Scene {
    pub fn new(root: &Path, f: &Fight) -> Result<Self> {
        let mut scene = Self { game: MatchScene::load(root)?, art: Art::load(root)? };
        scene.select(root, f, 632)?;
        Ok(scene)
    }
    pub fn select(&mut self, root: &Path, f: &Fight, id: usize) -> Result<()> {
        self.game.environment(root, id)?;
        self.game.select(root, f)
    }
    pub fn field(&mut self, root: &Path, menu: &Menu) -> Result<()> {
        self.game.field(root, menu)
    }
    pub fn paint(&mut self, p: &mut Painter, view: [f32; 2], f: &Fight, menu: &Menu, paused: bool, ready: bool, tick: u32) {
        let pixels = if menu.screen == Screen::Battle { self.game.battle(f, menu, ready) } else { self.game.menu(&self.art, menu, f, tick) };
        let screen = present(p, view, pixels);
        if menu.screen == Screen::Battle {
            hud::controls(p, f, menu, paused, screen);
        }
    }
    pub fn party(&mut self, p: &mut Painter, view: [f32; 2], root: &Path, party: &super::party::Party, m: &Menu) -> Result<()> {
        let pixels = self.game.party_frame(root, party, &self.art)?;
        let screen = present(p, view, pixels);
        party.overlay(p, m, screen);
        Ok(())
    }
}
fn present(p: &mut Painter, view: [f32; 2], pixels: &[Pixel]) -> Rect {
    kumite_sdk::texture(0, [W as u32, H as u32], false, pixels.as_flattened());
    let aspect = 4. / 3.;
    let h = view[1].min(view[0] / aspect);
    let screen = Rect::centered(view.map(|v| v / 2.), h * aspect, h);
    p.rect(Rect { x: 0., y: 0., w: view[0], h: view[1] }, 0., BLACK);
    p.image(0, screen);
    screen
}
