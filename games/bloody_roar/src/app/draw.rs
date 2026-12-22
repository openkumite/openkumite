//! Drawing a frame (`draw`): the fight, or the front end over the kept demo stage; the fight on screen (`game`).

use super::overlay::front_prims;
use super::App;
use crate::output;
use crate::present::fight_scene;

impl App {
    /// The fight on screen: the state's, its data and its view.
    pub(super) fn game(&self) -> Option<fight_scene::Game<'_>> {
        fight_scene::Game::of(self.store.fight.as_deref(), self.state.fight.as_ref(), self.view.as_ref())
    }

    /// Draw the state: the fight, or the front end (over the kept demo stage while it wants one).
    pub(super) fn draw(&mut self) {
        let overlay = self.overlay_prims();
        // netplay before its session: the connect screen
        if self.net_ui.before_session() {
            self.draw_net_screen(&overlay);
            return;
        }
        let hide_hud = self.player.as_ref().is_some_and(|pb| !pb.ctl.hud);
        if let Some(v) = &mut self.view {
            v.overlay = overlay.clone();
            v.hide_hud = hide_hud;
        }
        let game = fight_scene::Game::of(self.store.fight.as_deref(), self.state.fight.as_ref(), self.view.as_ref());
        let r = &mut self.renderer;
        // the team battle (engine addition; started by OKB_TEAM until its menus come)
        if let Some(t) = fight_scene::TeamGame::of(self.store.fight.as_deref(), self.state.team.as_deref(), self.view.as_ref(), self.state.team_config.as_ref().map(|c| &c.menu)) {
            t.draw_capture(r, false);
            return;
        }
        if let Some(g) = game {
            g.draw_capture(r, false);
            return;
        }
        let Some(f) = &self.state.front else { return };
        r.afterimage = 0;
        let backdrop = fight_scene::Game::of(self.store.backdrop.as_deref(), self.state.backdrop.as_ref(), self.backdrop_view.as_ref());
        // the kept demo stage's VRAM (fonts included) stays up while the ranking shows it
        if let (None, Some(data)) = (&self.state.backdrop, &self.store.front)
            && self.vram_view.sync(f, data, &self.store.files)
        {
            r.upload_vram(&self.vram_view.vram.words);
        }
        let mut prims = front_prims(&self.browser, &self.net_ui.menu, f);
        prims.extend(overlay);
        r.ambient = output::layout::ambient_split(&prims, r.viewport());
        let quads = output::layout::to_quads(&prims, r.viewport());
        match (backdrop, f.backdrop_cam()) {
            (Some(g), Some(cam)) => g.draw_stage(r, cam, f.frame_no() as u64, &quads, false),
            _ => r.frame_capture(&[], &quads, &[], [0.0; 3], false),
        };
    }
}
