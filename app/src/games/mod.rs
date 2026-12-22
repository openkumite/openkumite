//! One active game session, shared by desktop, browser and Android.
//! Platform launchers retain their own disc pickers and Game data screens.

pub(crate) mod crossover;
#[cfg(any(target_arch = "wasm32", target_os = "android"))]
pub(crate) mod mobile;
mod native;
pub(crate) mod pak;
mod pak_console;
mod pak_gpu;
mod pak_scene;
mod pak_services;
mod versus;

use anyhow::Result;
use kumite_catalog::Game;
use kumite_render::Renderer;
use std::{path::PathBuf, sync::Arc};
use winit::window::Window;

/// Borrow the launcher's resources so a failed load can give them back.
pub(crate) struct Launcher<'a> {
    pub window: &'a mut Option<Arc<Window>>,
    pub renderer: &'a mut Option<Renderer>,
}

impl Launcher<'_> {
    /// Keep the window in Game data until the new session owns a complete surface.
    fn surface(&mut self) -> Result<(Arc<Window>, Renderer)> {
        let window = self.window.as_ref().ok_or_else(|| anyhow::anyhow!("The game window is unavailable"))?;
        let renderer = self.renderer.take().ok_or_else(|| anyhow::anyhow!("The renderer is not ready"))?;
        Ok((window.clone(), renderer))
    }
}

pub(crate) struct ReturnToData {
    pub window: Option<Arc<Window>>,
    pub renderer: Option<Renderer>,
    pub message: Option<String>,
    #[cfg(target_os = "android")]
    pub suspended: bool,
}

/// The game that is running.
pub(crate) type Session = Box<pak::Play>;

/// Play an installed game: a cold start and Play use the same selection.
pub(crate) fn start(game: Game, root: PathBuf, args: &[String], launcher: Option<Launcher<'_>>) -> Result<Session> {
    open(pak::File::installed(game, root)?, args, launcher)
}

/// Play a game pak.
pub(crate) fn open(pak: pak::File, args: &[String], launcher: Option<Launcher<'_>>) -> Result<Session> {
    let mut app = Box::new(pak::Play::new(pak, args)?);
    if let Some(mut l) = launcher {
        let (w, r) = l.surface()?;
        app.attach(w, r);
    }
    Ok(app)
}

/// The game was left for the Game data screen: what that screen goes on with.
pub(crate) fn return_to_data(app: &mut Session) -> Option<ReturnToData> {
    app.game_data.then(|| ReturnToData {
        window: app.window.take(),
        renderer: app.renderer.take(),
        message: app.message.take(),
        #[cfg(target_os = "android")]
        suspended: app.suspended,
    })
}
