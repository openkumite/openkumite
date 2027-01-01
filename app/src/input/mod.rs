//! Controller access shared by the launcher and the games.
// (a browser and Android number their gamepads themselves)
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub(crate) mod devices;
#[cfg_attr(target_arch = "wasm32", path = "web.rs")]
#[cfg_attr(target_os = "android", path = "android.rs")]
#[cfg_attr(not(any(target_arch = "wasm32", target_os = "android")), path = "desktop.rs")]
pub(crate) mod gamepad;
// (Android has the desktop's and the browser's own layouts, not used)
#[cfg_attr(target_os = "android", allow(dead_code))]
mod pad_layout;
#[cfg(target_os = "macos")]
mod system_mac;

/// Physical ports exposed by the current local modes. Network rosters use the negotiated size.
/// Players at one computer.
pub(crate) const LOCAL_PORTS: usize = 4;

/// Whether the on-screen pad shows. (in a browser from the first tap, which can come mid-fight)
pub(crate) fn touch() -> bool {
    #[cfg(target_arch = "wasm32")]
    return web_sys::window().is_some_and(|w| js_sys::Reflect::has(&w, &"__oktouch".into()).unwrap_or(false));
    #[cfg(not(target_arch = "wasm32"))]
    cfg!(target_os = "android")
}

#[cfg(target_arch = "wasm32")]
fn browser_pads() -> Option<js_sys::Array> {
    web_sys::window()?.navigator().get_gamepads().ok()
}

/// The page can bind Start for a raw device. A negative value means the
/// browser is learning a button, so the press must not reach the game.
#[cfg(target_arch = "wasm32")]
fn browser_buttons(pad: &web_sys::Gamepad) -> Vec<bool> {
    use wasm_bindgen::JsCast;
    let mut buttons: Vec<_> = pad.buttons().iter().map(|b| b.dyn_into::<web_sys::GamepadButton>().is_ok_and(|b| b.pressed())).collect();
    if pad.mapping() != web_sys::GamepadMappingType::Standard
        && let Some(start) = web_sys::window().and_then(|w| js_sys::Reflect::get(&w, &"__okRawStart".into()).ok()).and_then(|o| js_sys::Reflect::get_u32(&o, pad.index()).ok()).and_then(|b| b.as_f64())
    {
        pad_layout::map_raw_start(&mut buttons, start as i32);
    }
    buttons
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
type Hub = std::rc::Rc<std::cell::RefCell<Controllers>>;

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
struct Controllers {
    gilrs: Option<gilrs::Gilrs>,
    slots: devices::PadSlots<Id>,
}

/// A pad: gilrs's, or one only the system reads, by its controller's address.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Id {
    Hid(gilrs::GamepadId),
    #[cfg(target_os = "macos")]
    System(usize),
}

/// The user's SDL gamepad mappings, `gamecontrollerdb.txt`: beside the saves, else where OpenKumiteBeast had it.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn mappings_path() -> std::path::PathBuf {
    const NAME: &str = "gamecontrollerdb.txt";
    let ours = crate::save::save_dir().join(NAME);
    let config = std::env::var_os("APPDATA").or_else(|| std::env::var_os("XDG_CONFIG_HOME")).map(Into::into).or_else(|| Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(".config")));
    let beast = [Some(crate::save::save_dir().join("beast")), config.map(|c: std::path::PathBuf| c.join("openkumitebeast"))];
    beast.into_iter().flatten().map(|d| d.join(NAME)).find(|p| !ours.exists() && p.exists()).unwrap_or(ours)
}

// The active screen drains the event queue. Keep assignments while switching screens,
// and release the OS handle as soon as the last screen closes.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn controllers() -> Hub {
    thread_local! {
        static HUB: std::cell::RefCell<std::rc::Weak<std::cell::RefCell<Controllers>>> = Default::default();
    }
    HUB.with(|cached| {
        if let Some(hub) = cached.borrow().upgrade() {
            return hub;
        }
        let path = mappings_path();
        let user = match std::fs::read_to_string(&path) {
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    log::warn!("gamepads: could not read {}: {e}", path.display());
                }
                pad_layout::UserMappings::default()
            }
            Ok(text) => {
                let m = pad_layout::UserMappings::parse(&text, pad_layout::SDL_PLATFORM);
                for (line, e) in &m.errors {
                    log::warn!("gamepads: {}:{line}: {e}; line not used", path.display());
                }
                log::info!("gamepads: {} mapping(s) for {} from {} ({} for other systems left out)", m.pads.len(), pad_layout::SDL_PLATFORM, path.display(), m.other_platforms);
                m
            }
        };
        let env = std::env::var("SDL_GAMECONTROLLERCONFIG").map(|t| pad_layout::UserMappings::parse(&t, pad_layout::SDL_PLATFORM)).unwrap_or_default();
        for (line, e) in &env.errors {
            log::warn!("gamepads: SDL_GAMECONTROLLERCONFIG line {line}: {e}; gilrs will not use it");
        }
        // gilrs adds its bundled database and then SDL_GAMECONTROLLERCONFIG over these: a line of the user's file
        // counts for the pads the database does not know
        let gilrs = gilrs::GilrsBuilder::new().add_mappings(&(pad_layout::xbox_mappings() + &user.text)).build().map_err(|e| log::warn!("gamepads unavailable: {e}")).ok();
        let hub = std::rc::Rc::new(std::cell::RefCell::new(Controllers { gilrs, slots: Default::default() }));
        *cached.borrow_mut() = std::rc::Rc::downgrade(&hub);
        hub
    })
}
