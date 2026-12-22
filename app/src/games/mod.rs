//! One active game session, shared by desktop, browser and Android.
//! Platform launchers retain their own disc pickers and Game data screens.

pub mod bloody_roar;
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
use kumite_catalog::{Family, Game};
use kumite_render::Renderer;
use std::{path::PathBuf, sync::Arc};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::ActiveEventLoop,
    window::{Window, WindowId},
};

/// Borrow the launcher's resources so a failed load can give them back.
pub(crate) struct Launcher<'a> {
    pub event_loop: &'a ActiveEventLoop,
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

pub(crate) enum Session {
    BloodyRoar(Box<bloody_roar::Play>),
    Pak(Box<pak::Play>),
}

// Keep each game's large temporary values out of the other games' startup
// stacks.
#[inline(never)]
fn start_native<G>(launcher: Option<Launcher<'_>>, create: impl FnOnce() -> Result<native::Host<G>>) -> Result<Box<native::Host<G>>>
where
    native::Host<G>: native::Runtime,
{
    let mut app = Box::new(create()?);
    if let Some(mut l) = launcher {
        let (w, r) = l.surface()?;
        app.attach(w, r);
    }
    Ok(app)
}

impl Session {
    /// Cold start and Play use the same selection. A completed batch command returns None.
    pub fn start(game: Game, root: PathBuf, args: &[String], launcher: Option<Launcher<'_>>) -> Result<Option<Self>> {
        let session = match game.family() {
            Family::BloodyRoar => {
                let mut play = Box::new(bloody_roar::Play::new(game, root, args.to_vec()));
                if let Some(mut l) = launcher {
                    let (w, r) = l.surface()?;
                    play.window = Some(w);
                    play.renderer = Some(r);
                    play.resumed(l.event_loop);
                }
                Self::BloodyRoar(play)
            }
            Family::Tekken | Family::DeadOrAlive | Family::Tobal | Family::Soulcalibur | Family::VirtuaFighter => Self::open(pak::File::installed(game, root)?, args, launcher)?,
        };
        Ok(Some(session))
    }

    /// Play a game pak.
    pub fn open(pak: pak::File, args: &[String], launcher: Option<Launcher<'_>>) -> Result<Self> {
        Ok(Self::Pak(start_native(launcher, || pak::Play::new(pak, args))?))
    }

    pub fn return_to_data(&mut self) -> Option<ReturnToData> {
        match self {
            Self::BloodyRoar(app) if app.game_data => Some(ReturnToData {
                window: app.window.take(),
                renderer: app.take_renderer(),
                message: app.message.take(),
                #[cfg(target_os = "android")]
                suspended: app.suspended,
            }),
            Self::Pak(app) if app.game_data => Some(ReturnToData {
                window: app.window.take(),
                renderer: app.renderer.take(),
                message: app.message.take(),
                #[cfg(target_os = "android")]
                suspended: app.suspended,
            }),
            _ => None,
        }
    }

    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    pub fn result(&mut self) -> Result<()> {
        match self {
            Self::Pak(app) => app.result(),
            _ => Ok(()),
        }
    }

    fn handler(&mut self) -> &mut dyn ApplicationHandler {
        match self {
            Self::BloodyRoar(app) => app.as_mut(),
            Self::Pak(app) => app.as_mut(),
        }
    }
}

impl ApplicationHandler for Session {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        self.handler().resumed(el);
    }

    fn suspended(&mut self, el: &ActiveEventLoop) {
        self.handler().suspended(el);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.handler().window_event(el, id, event);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.handler().about_to_wait(el);
    }

    fn exiting(&mut self, el: &ActiveEventLoop) {
        self.handler().exiting(el);
    }
}
