//! Android (packaging/android): the game in its activity (OpenKumiteActivity.java, a NativeActivity), and the Game
//! data screen before it. The games are the player's own, never in the app: for each copy a game is made of they choose
//! the folder that holds it, or a .zip of it, with the system's picker, from Downloads, an SD card or a USB drive; the
//! activity copies what is needed into the app's files folder (assets.part), kept until the game's pak is made of it
//! (dataui.rs: into `/sdcard/Android/data/io.github.openkumite/files/assets/paks`, where `adb push` puts one too). The
//! save is in the app's internal folder; the log in logcat (tag `openkumite`).

use crate::dataui::Jobs;
use crate::debug::EguiLayer;
use crate::gamedata::{Abilities, Command, Screen, Slot};
use crate::games::{self, Launcher, Session};
use jni::objects::{JObject, JString};
use jni::{jni_sig, jni_str, JValue};
use kumite_builders::InputKind;
use kumite_render::Renderer;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{NativeKeyCode, PhysicalKey};
use winit::platform::android::activity::{AndroidApp, WindowManagerFlags};
use winit::platform::android::EventLoopBuilderExtAndroid;
use winit::window::{Window, WindowId};

/// Android's back (the gesture or the button).
pub const BACK: PhysicalKey = PhysicalKey::Unidentified(NativeKeyCode::Android(4));

/// The app's private files folder: the saves.
pub static FILES_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// The activity's entry.
#[allow(unsafe_code)] // (no_mangle: the name android-activity calls)
#[unsafe(no_mangle)]
fn android_main(android: AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_tag("openkumite").with_max_level(log::LevelFilter::Info));
    // (a panic the game does not catch would otherwise say nothing)
    std::panic::set_hook(Box::new(|p| log::error!("{p}")));
    android.set_window_flags(WindowManagerFlags::KEEP_SCREEN_ON | WindowManagerFlags::FULLSCREEN, WindowManagerFlags::empty());
    let _ = FILES_DIR.set(android.internal_data_path().unwrap_or_default());
    let files = android.external_data_path().unwrap_or_default();
    // (a copy cut off when the process ended: nothing copies it now)
    let _ = std::fs::remove_dir_all(files.join("assets.part"));
    let _ = std::fs::remove_dir_all(files.join(COPIES));
    let paks = std::fs::read_dir(files.join("assets/paks")).into_iter().flatten().flatten().map(|e| e.path());
    for unfinished in paks.filter(|p| p.extension().is_some_and(|x| x == "work" || x == "part")) {
        let _ = std::fs::remove_dir_all(&unfinished).or_else(|_| std::fs::remove_file(&unfinished));
    }
    let mut data = Data::new(&files, None, None);
    data.play();
    let mut root = Root { now: Now::Data(Box::new(data)), android: android.clone(), suspended: true, files };
    if let Now::Data(d) = &mut root.now
        && let Some(pak) = d.pak.take()
    {
        match games::open(pak, &[], None) {
            Ok(app) => root.now = Now::Game(app),
            Err(e) => d.set_message(format!("{e:#}")),
        }
    }
    match EventLoop::builder().with_android_app(android).build() {
        Ok(event_loop) => {
            if let Err(e) = event_loop.run_app(&mut root) {
                log::error!("{e}");
            }
        }
        Err(e) => log::error!("no event loop: {e}"),
    }
    // (Android keeps the process; android-activity cannot run android_main twice in one: launched again, it panics)
    std::process::exit(0);
}

/// The copies chosen, a folder each, until their pak is made.
const COPIES: &str = "import.part";

struct Root {
    android: AndroidApp,
    suspended: bool,
    /// The app's external files folder: assets/ (and assets.part/ while a copy goes).
    files: PathBuf,
    now: Now,
}

enum Now {
    Data(Box<Data>),
    Game(Session),
}

impl Root {
    /// From one screen to the other: the game asked for the Game data screen; the data copied, or the player back.
    fn switch(&mut self, event_loop: &ActiveEventLoop) {
        match &mut self.now {
            Now::Game(app) => {
                let Some(back) = games::return_to_data(app) else { return };
                let resume = back.renderer.is_none() && !back.suspended;
                let mut d = Data::new(&self.files, back.window, back.renderer);
                d.suspended = back.suspended;
                if let Some(message) = back.message {
                    d.set_message(message);
                }
                // Drop the game and its GPU surface before recreating the launcher renderer.
                self.now = Now::Data(Box::new(d));
                if resume && let Now::Data(d) = &mut self.now {
                    d.resumed(event_loop);
                }
            }
            Now::Data(d) if d.pak.is_some() && !d.suspended => {
                let Some(pak) = d.pak.take() else { return };
                let launcher = Launcher { window: &mut d.window, renderer: &mut d.renderer };
                match games::open(pak, &[], Some(launcher)) {
                    Ok(app) => self.now = Now::Game(app),
                    Err(e) => d.set_message(format!("The game did not start: {e:#}")),
                }
            }
            _ => {}
        }
    }
}

impl ApplicationHandler for Root {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.suspended = false;
        match &mut self.now {
            Now::Game(app) => app.resumed(event_loop),
            Now::Data(d) => d.resumed(event_loop),
        }
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.suspended = true;
        match &mut self.now {
            Now::Game(app) => app.suspended(event_loop),
            Now::Data(d) => {
                d.suspended = true;
                if let Some(pads) = &mut d.screen.gamepads {
                    pads.release_all();
                }
                if let Some(r) = d.renderer.as_mut() {
                    let _ = r.set_surface(None, 0, 0);
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        match &mut self.now {
            Now::Game(app) => app.window_event(event_loop, id, event),
            Now::Data(d) => d.window_event(event_loop, &self.android, &self.files, event),
        }
        self.switch(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // winit 0.30 wakes for Destroy but leaves the event loop running. NativeActivity
        // waits for android_main to return, so do not sleep again after onDestroy starts.
        // A temporary loss of the surface (Home, file picker) must remain resumable.
        if self.suspended && java(&self.android, |env, a| env.get_field(a, jni_str!("destroying"), jni_sig!("Z"))?.z()) == Some(true) {
            log::info!("Android activity destroyed, leaving native event loop");
            event_loop.exit();
            return;
        }
        if !self.suspended {
            crate::packages::tick(&self.files.join("assets"));
        }
        match &mut self.now {
            Now::Game(app) => app.about_to_wait(event_loop),
            Now::Data(d) if d.suspended => event_loop.set_control_flow(ControlFlow::Wait),
            Now::Data(d) => {
                event_loop.set_control_flow(ControlFlow::Poll);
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

/// The Game data screen (crate::gamedata): each game's state, the pickers and the copy (the activity's), the job;
/// back to the game.
struct Data {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    egui: Option<EguiLayer>,
    suspended: bool,
    jobs: Jobs,
    screen: Screen,
    /// What the picker is open for (none: a pak).
    picking: Option<Option<Slot>>,
    /// Copies made since the start: each has a folder of its own.
    copies: u32,
    /// Play this pak.
    pak: Option<crate::games::pak::File>,
}

/// The copy as the activity tells it.
struct Import {
    /// 0 none, 1 copying, 2 done, 3 failed.
    state: i32,
    done: i64,
    total: i64,
    error: Option<String>,
    /// The clipboard's text, asked for: told once.
    pasted: Option<String>,
}

/// What the activity's picker picks (OpenKumiteActivity.java's).
const PICK_ZIP: i32 = 1;
const PICK_FILES: i32 = 2;
const PICK_FOLDER: i32 = 3;
const PICK_PAK: i32 = 4;

/// What Android can do on the Game data screen: copies chosen by their folder or a .zip.
const CAN: Abilities = Abilities { quit: false, folders: true, copy: false, drop: false };

impl Data {
    fn new(files: &Path, window: Option<Arc<Window>>, renderer: Option<Renderer>) -> Self {
        let egui = renderer.as_ref().map(|r| EguiLayer::new(r.device(), r.overlay_format(), window.as_deref()));
        Self { window, renderer, egui, suspended: false, jobs: Jobs::new(&files.join("assets")), screen: Screen::new(), picking: None, copies: 0, pak: None }
    }

    /// Open the main game's pak, when it has one.
    fn play(&mut self) {
        if let Some(id) = self.jobs.main() {
            self.open(&id);
        }
    }

    fn open(&mut self, id: &str) {
        match self.jobs.open_pak(id) {
            Ok(pak) => self.pak = Some(pak),
            Err(e) => self.set_message(format!("{e:#}")),
        }
    }

    fn set_message(&mut self, m: String) {
        self.jobs.message = Some(m);
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let (Some(w), Some(r)) = (self.window.clone(), self.renderer.as_mut()) {
            if std::mem::take(&mut self.suspended) {
                let size = w.inner_size();
                if let Err(e) = r.set_surface(Some(w.into()), size.width, size.height) {
                    log::error!("the window's surface could not be made again: {e:#}");
                    event_loop.exit();
                }
            }
            return;
        }
        let window = match self.window.take().map(Ok).unwrap_or_else(|| event_loop.create_window(Window::default_attributes().with_title("OpenKumite")).map(Arc::new)) {
            Ok(w) => w,
            Err(e) => {
                log::error!("no window: {e}");
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        match Renderer::new(window.clone(), size.width, size.height) {
            Ok(r) => {
                self.egui = Some(EguiLayer::new(r.device(), r.overlay_format(), Some(&window)));
                self.renderer = Some(r);
                self.window = Some(window);
            }
            Err(e) => {
                log::error!("no renderer: {e:#}");
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, android: &AndroidApp, files: &Path, event: WindowEvent) {
        if let (Some(e), Some(w)) = (&mut self.egui, &self.window) {
            e.on_event(w, &event);
        }
        // back on the games' list: to the game, else out (not while copying or converting); elsewhere the screen's
        if let WindowEvent::KeyboardInput { event: KeyEvent { physical_key: BACK, state: ElementState::Pressed, repeat: false, .. }, .. } = &event {
            let copying = import(android).is_some_and(|i| i.state == 1);
            if self.screen.at_home() && !copying && !self.jobs.busy() && self.jobs.pending.is_none() && self.jobs.outcome.is_none() {
                if self.jobs.main().is_some() {
                    self.play();
                } else {
                    event_loop.exit();
                }
                return;
            }
        }
        self.screen.event(&event);
        match event {
            WindowEvent::Resized(s) => {
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(s.width, s.height);
                }
            }
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested if !self.suspended => self.redraw(android, files),
            _ => {}
        }
    }

    /// The files picked are copied: the pak kept, or the copy an input's from now on.
    fn copied(&mut self, files: &Path) {
        let copy = files.join("assets.part");
        let to = self.picking.take();
        // (each in a folder of its own: a new pick does not write over one that is still read)
        self.copies += 1;
        let scratch = files.join(COPIES).join(self.copies.to_string());
        let kept = std::fs::create_dir_all(files.join(COPIES)).and_then(|()| std::fs::rename(&copy, &scratch));
        let chosen = kept.map_err(anyhow::Error::from).and_then(|()| match to {
            Some(Some(slot)) => {
                let i = self.jobs.input(slot).ok_or_else(|| anyhow::anyhow!("There is no such game."))?;
                Ok(Some((slot, crate::dataui::input_in(&scratch, i.kind, i.types)?)))
            }
            Some(None) => Ok(None),
            None => anyhow::bail!("Choose it again."),
        });
        match chosen {
            Ok(Some((slot, path))) => self.jobs.choose(slot, path, Some(scratch)),
            Ok(None) => self.jobs.paks.add(scratch.join("game.pak"), Some(scratch)),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&copy);
                let _ = std::fs::remove_dir_all(&scratch);
                self.set_message(format!("{e:#}"));
            }
        }
    }

    /// The copy and the job followed, and the screen drawn.
    fn redraw(&mut self, android: &AndroidApp, files: &Path) {
        self.jobs.follow();
        let now = import(android);
        match &now {
            Some(i) if i.state == 2 => {
                java(android, |env, a| env.call_method(a, jni_str!("importSeen"), jni_sig!("()V"), &[]).map(|_| ()));
                self.copied(files);
            }
            Some(i) if i.state == 3 => {
                java(android, |env, a| env.call_method(a, jni_str!("importSeen"), jni_sig!("()V"), &[]).map(|_| ()));
                self.picking = None;
                self.jobs.message = i.error.clone();
            }
            _ => {}
        }
        let mut status = self.jobs.status(CAN);
        status.pasted = now.as_ref().and_then(|i| i.pasted.clone());
        status.picking = self.picking.flatten();
        status.copy = now.filter(|i| i.state == 1).map(|i| (i.done.max(0) as u64, i.total.max(0) as u64));
        let (Some(egui), Some(r)) = (self.egui.as_mut(), self.renderer.as_mut()) else { return };
        let screen = &mut self.screen;
        let mut commands = Vec::new();
        let mut frame = egui.run(self.window.as_deref(), r.size(), |ctx| commands = screen.frame(ctx, &status));
        if let Err(e) = r.render_with(&crate::gamedata::camera(), &[], &[], &[], None, &[], Some(&mut frame)) {
            log::error!("render: {e:#}");
        }
        drop(frame);
        for c in commands {
            let pick = match self.jobs.command(c) {
                Some(Command::Pick { slot, zip }) => self.jobs.input(slot).map(|i| {
                    self.picking = Some(Some(slot));
                    let what = match i.kind {
                        _ if zip => PICK_ZIP,
                        InputKind::Folder => PICK_FOLDER,
                        InputKind::Image => PICK_FILES,
                    };
                    (what, i.types.join(" "))
                }),
                Some(Command::PickPak) => {
                    self.picking = Some(None);
                    Some((PICK_PAK, String::new()))
                }
                Some(Command::Paste) => {
                    java(android, |env, a| env.call_method(a, jni_str!("paste"), jni_sig!("()V"), &[]).map(|_| ()));
                    None
                }
                Some(Command::PlayPak(id)) if !self.jobs.busy() => {
                    self.open(&id);
                    None
                }
                Some(Command::Settings) => {
                    if let (Some(w), Some(r)) = (&self.window, &self.renderer) {
                        self.screen.open_settings(crate::gamedata::settings::display(w, r), false);
                    }
                    None
                }
                Some(Command::Play) if !self.jobs.busy() => {
                    self.play();
                    None
                }
                _ => None,
            };
            if let Some((what, types)) = pick {
                self.jobs.message = None;
                java(android, |env, a| {
                    let types = env.new_string(&types)?;
                    env.call_method(a, jni_str!("pick"), jni_sig!("(ILjava/lang/String;)V"), &[JValue::Int(what), JValue::Object(&types)]).map(|_| ())
                });
            }
        }
    }
}

/// The copy as the activity tells it (None: it could not be asked).
fn import(android: &AndroidApp) -> Option<Import> {
    java(android, |env, a| {
        let text = |env: &mut jni::Env, o: JObject| Ok::<_, jni::errors::Error>(if o.is_null() { None } else { Some(env.cast_local::<JString>(o)?.try_to_string(env)?) });
        let error = env.get_field(a, jni_str!("importError"), jni_sig!("Ljava/lang/String;"))?.l()?;
        let error = text(env, error)?;
        let pasted = env.call_method(a, jni_str!("takePasted"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
        let pasted = text(env, pasted)?;
        let long = |env: &mut jni::Env, name| env.get_field(a, name, jni_sig!("J"))?.j();
        Ok(Import { state: env.get_field(a, jni_str!("importState"), jni_sig!("I"))?.i()?, done: long(env, jni_str!("importDone"))?, total: long(env, jni_str!("importTotal"))?, error, pasted })
    })
}

/// Run `f` on the activity (OpenKumiteActivity.java) from this thread (attached to the VM for it); a JNI failure, or
/// a Java exception it raised, logged: None.
#[allow(unsafe_code)] // JNI: the VM and the activity android-activity holds
fn java<T>(android: &AndroidApp, f: impl FnOnce(&mut jni::Env, &JObject) -> jni::errors::Result<T>) -> Option<T> {
    // SAFETY: android-activity's pointers to the process's Java VM and to its global reference of the activity, both
    // valid while the activity runs (this event loop)
    let vm = unsafe { jni::JavaVM::from_raw(android.vm_as_ptr().cast()) };
    let out = vm.attach_current_thread(|env| {
        let activity = unsafe { JObject::from_raw(env, android.activity_as_ptr().cast()) };
        f(env, &activity)
    });
    out.map_err(|e| log::error!("JNI: {e}")).ok()
}
