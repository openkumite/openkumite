//! The Game data screen (crate::gamedata) on the desktops and in a browser: the player makes game paks of their own
//! copies. Shown while the main game has no pak yet, and from a game's Game data button.
//!
//! Its host: natively the jobs on their thread (dataui.rs) and the system's file dialogs; in a browser the page
//! (gamedata/web.rs: web/index.html picks the files and runs the converter in a worker). [`Root`] is the program's
//! event loop: the screen or the game, handing the window and the renderer from one to the other (winit has one
//! event loop a process).

#[cfg(not(target_arch = "wasm32"))]
use crate::dataui::Jobs;
use crate::debug::EguiLayer;
#[cfg(not(target_arch = "wasm32"))]
use crate::gamedata::Abilities;
use crate::gamedata::{Command, Screen, Status};
use crate::games::{self, Launcher, Session};
#[cfg(not(target_arch = "wasm32"))]
use kumite_builders::{Input, InputKind};
use kumite_render::Renderer;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::{Window, WindowId};

pub struct Root {
    /// The game data's folder.
    root: PathBuf,
    args: Vec<String>,
    now: Now,
}

enum Now {
    Data(Box<Data>),
    Game(Session),
}

impl Root {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn run(mut self) -> anyhow::Result<()> {
        winit::event_loop::EventLoop::new()?.run_app(&mut self)?;
        // (the renderer may have to wait for the driver before it goes: not with a dead window on the screen)
        let window = match &self.now {
            Now::Data(d) => &d.window,
            Now::Game(app) => &app.window,
        };
        if let Some(w) = window {
            w.set_visible(false);
        }
        if let Now::Game(app) = &mut self.now {
            app.result()?;
        }
        Ok(())
    }

    pub fn game(root: PathBuf, args: Vec<String>, app: Session) -> Self {
        Self { root, args, now: Now::Game(app) }
    }

    /// The Game data screen first.
    pub fn data(root: PathBuf, args: Vec<String>) -> Self {
        let d = Data::new(&root, None, None);
        Self { root, args, now: Now::Data(Box::new(d)) }
    }

    /// From one to the other: the game asked for the screen; the screen's Play.
    fn switch(&mut self, event_loop: &ActiveEventLoop) {
        match &mut self.now {
            Now::Game(app) => {
                let Some(back) = games::return_to_data(app) else { return };
                // (a scripted run ends the program)
                #[cfg(not(target_arch = "wasm32"))]
                if std::env::args().any(|a| a == "--quit-after") {
                    event_loop.exit();
                    return;
                }
                let resume = back.renderer.is_none();
                let mut d = Data::new(&self.root, back.window, back.renderer);
                d.message = back.message;
                // Drop the game and its GPU surface before recreating the launcher renderer.
                self.now = Now::Data(Box::new(d));
                if resume && let Now::Data(d) = &mut self.now {
                    d.resumed(event_loop);
                }
            }
            Now::Data(d) => {
                let Some((pak, main)) = d.pak.take() else { return };
                #[cfg(target_arch = "wasm32")]
                d.host.leave();
                let launcher = Launcher { window: &mut d.window, renderer: &mut d.renderer };
                match games::open(pak, if main { &self.args } else { &[] }, Some(launcher)) {
                    Ok(app) => self.now = Now::Game(app),
                    Err(e) => d.message = Some(format!("The game did not start: {e:#}")),
                }
            }
        }
    }
}

impl ApplicationHandler for Root {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        match &mut self.now {
            Now::Game(app) => app.resumed(event_loop),
            Now::Data(d) => d.resumed(event_loop),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        match &mut self.now {
            Now::Game(app) => app.window_event(event_loop, id, event),
            Now::Data(d) => d.window_event(event_loop, event),
        }
        self.switch(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        crate::packages::tick(&self.root);
        match &mut self.now {
            Now::Game(app) => app.about_to_wait(event_loop),
            Now::Data(d) => {
                d.arrived();
                event_loop.set_control_flow(ControlFlow::wait_duration(std::time::Duration::from_millis(33)));
                if let Some(w) = &d.window {
                    w.request_redraw();
                }
            }
        }
        self.switch(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        if let Now::Game(app) = &mut self.now {
            app.exiting(event_loop);
        }
    }
}

/// The screen's host: the jobs natively, the page in a browser.
#[cfg(not(target_arch = "wasm32"))]
type Host = Jobs;
#[cfg(target_arch = "wasm32")]
type Host = crate::gamedata::web::WebHost;

struct Data {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    /// A browser's renderer, on its way (a browser cannot wait for the GPU).
    #[cfg(target_arch = "wasm32")]
    pending: std::rc::Rc<std::cell::RefCell<Option<Renderer>>>,
    /// The page's size the canvas was last fitted to (CSS pixels), and the frames since (asked again now and then until
    /// the canvas has it).
    #[cfg(target_arch = "wasm32")]
    page: [f64; 2],
    #[cfg(target_arch = "wasm32")]
    page_tries: u32,
    egui: Option<EguiLayer>,
    host: Host,
    screen: Screen,
    /// Why the game did not start (the screen says it).
    message: Option<String>,
    /// Play this pak; whether as the main game (the command line is its own).
    pak: Option<(crate::games::pak::File, bool)>,
    /// The window closed during a job: it is cancelled, the program ends when it has stopped.
    quit_after: bool,
}

/// What the desktops can do on the Game data screen.
#[cfg(not(target_arch = "wasm32"))]
const CAN: Abilities = Abilities { quit: true, folders: false, copy: true, drop: true };

impl Data {
    fn new(root: &Path, window: Option<Arc<Window>>, renderer: Option<Renderer>) -> Self {
        let egui = renderer.as_ref().map(|r| EguiLayer::new(r.device(), r.overlay_format(), window.as_deref()));
        #[cfg(not(target_arch = "wasm32"))]
        let host = Jobs::new(root);
        #[cfg(target_arch = "wasm32")]
        let host = {
            let _ = root;
            crate::gamedata::web::WebHost::new()
        };
        if let Some(w) = &window {
            w.set_title("OpenKumite: game data");
        }
        Self {
            window,
            renderer,
            #[cfg(target_arch = "wasm32")]
            pending: Default::default(),
            #[cfg(target_arch = "wasm32")]
            page: [0.0; 2],
            #[cfg(target_arch = "wasm32")]
            page_tries: 0,
            egui,
            host,
            screen: Screen::new().with_gamepads(),
            message: None,
            pak: None,
            quit_after: false,
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() && self.renderer.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("OpenKumite: game data").with_inner_size(winit::dpi::LogicalSize::new(960.0, 680.0));
        // in a browser: a canvas added to the page
        #[cfg(target_arch = "wasm32")]
        let attrs = winit::platform::web::WindowAttributesExtWebSys::with_append(attrs, true);
        let window = match self.window.take().map(Ok).unwrap_or_else(|| event_loop.create_window(attrs).map(Arc::new)) {
            Ok(w) => w,
            Err(e) => {
                log::error!("no window: {e}");
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        #[cfg(not(target_arch = "wasm32"))]
        match Renderer::new(window.clone(), size.width, size.height) {
            Ok(r) => {
                self.egui = Some(EguiLayer::new(r.device(), r.overlay_format(), Some(&window)));
                self.renderer = Some(r);
            }
            Err(e) => {
                log::error!("no renderer: {e:#}");
                event_loop.exit();
                return;
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let slot = self.pending.clone();
            let w = window.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match Renderer::new_async(w, size.width.max(1), size.height.max(1)).await {
                    Ok(r) => *slot.borrow_mut() = Some(r),
                    Err(e) => log::error!("renderer: {e:#}"),
                }
            });
        }
        self.window = Some(window);
    }

    /// A browser's renderer arrived: drawn with from now on; the canvas as large as the page (at the screen's pixel
    /// density: winit makes the canvas's pixels the size asked times it, the touches and the pointer in them).
    fn arrived(&mut self) {
        // (asked again until it holds: a canvas not yet on the page takes no size)
        #[cfg(target_arch = "wasm32")]
        if let (Some(w), Some(page)) = (&self.window, web_sys::window()) {
            let size = [page.inner_width().ok().and_then(|v| v.as_f64()), page.inner_height().ok().and_then(|v| v.as_f64())];
            if let [Some(cw), Some(ch)] = size {
                let sf = w.scale_factor();
                let have = w.inner_size();
                // (the canvas's pixels: the page's, or the page's times the pixel ratio; either holds)
                let fits = |s: f64| (have.width as f64 - cw * s).abs() < 2.0 && (have.height as f64 - ch * s).abs() < 2.0;
                self.page_tries = if self.page != [cw, ch] { 0 } else { self.page_tries + 1 };
                if !fits(1.0) && !fits(sf) && self.page_tries.is_multiple_of(15) {
                    let _ = w.request_inner_size(winit::dpi::LogicalSize::new(cw, ch));
                }
                self.page = [cw, ch];
                // the events' positions are the page's pixels times the ratio; the screen draws in the canvas's
                if cw > 0.0 && have.width > 0 {
                    self.screen.set_input_scale(Some((have.width as f64 / (cw * sf)) as f32));
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(mut r) = self.pending.borrow_mut().take() {
            if let Some(w) = &self.window {
                let s = w.inner_size();
                r.resize(s.width.max(1), s.height.max(1));
            }
            self.egui = Some(EguiLayer::new(r.device(), r.overlay_format(), self.window.as_deref()));
            self.renderer = Some(r);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        if let (Some(e), Some(w)) = (&mut self.egui, &self.window) {
            e.on_event(w, &event);
        }
        self.screen.event(&event);
        match event {
            WindowEvent::Resized(s) => {
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(s.width.max(1), s.height.max(1));
                }
            }
            // (during a job: it is cancelled first, the program ends when it has stopped)
            WindowEvent::CloseRequested if self.host.busy() => {
                self.host.cancel();
                self.quit_after = true;
            }
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => self.redraw(event_loop),
            _ => {}
        }
    }

    fn status(&mut self) -> Status {
        #[cfg(not(target_arch = "wasm32"))]
        let mut s = {
            self.host.follow();
            self.host.status(CAN)
        };
        #[cfg(target_arch = "wasm32")]
        let mut s = self.host.status();
        if let Some(m) = &self.message {
            s.message = Some(m.clone());
        }
        s
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        let status = self.status();
        if self.quit_after && !self.host.busy() {
            event_loop.exit();
            return;
        }
        let (Some(egui), Some(r)) = (self.egui.as_mut(), self.renderer.as_mut()) else { return };
        let screen = &mut self.screen;
        let mut commands = Vec::new();
        let mut frame = egui.run(self.window.as_deref(), r.size(), |ctx| {
            commands = screen.frame(ctx, &status);
            #[cfg(not(target_arch = "wasm32"))]
            for c in &commands {
                if let Command::Copy(text) = c {
                    ctx.copy_text(text.clone());
                }
            }
        });
        if let Err(e) = r.render_with(&crate::gamedata::camera(), &[], &[], &[], None, &[], Some(&mut frame)) {
            log::error!("render: {e:#}");
        }
        drop(frame);
        for c in commands {
            self.message = None;
            match self.host.command(c) {
                #[cfg(not(target_arch = "wasm32"))]
                Some(Command::Pick { slot, .. }) => {
                    if let Some(path) = self.host.input(slot).and_then(choose) {
                        self.host.choose(slot, path, None);
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                Some(Command::PickPak) => {
                    if let Some(path) = rfd::FileDialog::new().add_filter("Game pak or pak builder (.pak, .builder)", &["pak", "PAK", "builder", "BUILDER"]).pick_file() {
                        self.host.paks.add(path, None);
                    }
                }
                Some(c @ (Command::PlayPak(_) | Command::Play)) if !self.host.busy() => {
                    let (id, main) = match c {
                        Command::PlayPak(id) => (Some(id), false),
                        _ => (self.host.main(), true),
                    };
                    match id.map(|id| self.host.open_pak(&id)) {
                        Some(Ok(pak)) => self.pak = Some((pak, main)),
                        Some(Err(e)) => self.message = Some(format!("{e:#}")),
                        None => {}
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                Some(Command::Drop(Some(slot), paths)) => match self.host.input(slot).ok_or("There is no such game.".to_string()).and_then(|i| dropped(i, &paths)) {
                    Ok(path) => self.host.choose(slot, path, None),
                    Err(e) => self.host.message = Some(e),
                },
                #[cfg(not(target_arch = "wasm32"))]
                Some(Command::Paste) => self.screen.paste(&egui.clipboard()),
                Some(Command::Settings) => {
                    if let Some(w) = &self.window {
                        self.screen.open_settings(crate::gamedata::settings::display(w, r), false);
                    }
                }
                Some(Command::Quit) if !self.host.busy() => event_loop.exit(),
                _ => {}
            }
        }
    }
}

/// Files dropped for an input: the one to choose among them (a sheet over the files it names, an archive, ...), or the
/// folder (dropped, or the one a dropped file is in).
#[cfg(not(target_arch = "wasm32"))]
fn dropped(input: &Input, paths: &[PathBuf]) -> Result<PathBuf, String> {
    let first = paths.first().ok_or("Nothing was dropped.")?;
    let beside = || first.parent().map_or_else(|| first.clone(), Path::to_path_buf);
    if first.is_dir() {
        return crate::dataui::input_in(first, input.kind, input.types).map_err(|e| format!("{e:#}"));
    }
    if input.kind == InputKind::Folder {
        return Ok(beside());
    }
    // (a kind of its own: that file, or the files it holds)
    if !input.types.is_empty() {
        let wanted = paths.iter().find(|p| p.extension().is_some_and(|x| input.types.iter().any(|t| x.eq_ignore_ascii_case(t))));
        return Ok(wanted.cloned().unwrap_or_else(beside));
    }
    // (several files: the one to open among them, as the converters choose; the others beside it)
    struct Dropped<'a>(&'a [PathBuf]);
    let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    impl ok_converter_common::disc::Folder for Dropped<'_> {
        fn files(&self) -> Vec<(String, u64)> {
            self.0.iter().map(|p| (p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), std::fs::metadata(p).map_or(0, |m| m.len()))).collect()
        }
        fn file(&self, _: &str) -> Option<Arc<dyn ok_converter_common::io::DiscFile>> {
            None
        }
    }
    let main = ok_converter_common::disc::main_image(&Dropped(paths)).ok_or("That is no disc image (.cue, .bin, .chd, .iso, .ccd, .mds, .ecm, .pbp, or an archive of it).")?;
    Ok(paths.iter().find(|p| name(p) == main).unwrap_or(first).clone())
}

/// The disc images the dialog offers: a sheet with the files it names beside it, or one file.
#[cfg(not(target_arch = "wasm32"))]
const IMAGES: [&str; 19] = ["cue", "bin", "iso", "chd", "ccd", "img", "mds", "mdf", "ecm", "pbp", "zip", "7z", "tar", "gz", "tgz", "xz", "txz", "zst", "tzst"];

/// The system's dialog for the input: a file, or a folder.
#[cfg(not(target_arch = "wasm32"))]
fn choose(input: &Input) -> Option<PathBuf> {
    let d = rfd::FileDialog::new().set_title(format!("{}: {}", input.name, input.choose));
    if input.kind == InputKind::Folder {
        return d.pick_folder();
    }
    let (what, types) = if input.types.is_empty() { ("Disc image", &IMAGES[..]) } else { (input.name, input.types) };
    // (both cases: a dialog may tell them apart)
    let both: Vec<String> = types.iter().map(|t| t.to_string()).chain(types.iter().map(|t| t.to_uppercase())).collect();
    d.add_filter(format!("{what} (.{})", types.join(", .")), &both).pick_file()
}
