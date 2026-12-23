//! Window and pad events shared by the portable match hosts.
use winit::window::Window;

#[cfg(target_arch = "wasm32")]
pub fn page(window: Option<&Window>, previous: &mut [f64; 2]) {
    if let (Some(w), Some(page)) = (window, web_sys::window())
        && let (Some(cw), Some(ch)) = (page.inner_width().ok().and_then(|v| v.as_f64()), page.inner_height().ok().and_then(|v| v.as_f64()))
        && *previous != [cw, ch]
        && cw > 0.
        && ch > 0.
    {
        *previous = [cw, ch];
        let _ = w.request_inner_size(winit::dpi::LogicalSize::new(cw, ch));
    }
}

/// A pointer's place in the canvas's own pixels: the browser gives it in the screen's, which are finer when the canvas
/// has the page's.
#[cfg(target_arch = "wasm32")]
pub fn placed(mut event: winit::event::WindowEvent, window: Option<&Window>, page_width: f64) -> winit::event::WindowEvent {
    use winit::event::WindowEvent;
    let Some(w) = window.filter(|_| page_width > 0.) else { return event };
    let k = f64::from(w.inner_size().width) / (page_width * w.scale_factor());
    match &mut event {
        WindowEvent::CursorMoved { position: p, .. } => (p.x, p.y) = (p.x * k, p.y * k),
        WindowEvent::Touch(winit::event::Touch { location: p, .. }) => (p.x, p.y) = (p.x * k, p.y * k),
        _ => {}
    }
    event
}

/// True: the event was the on-screen pad's, or its editor's (`ui`), and not the game's.
#[cfg(target_os = "android")]
pub fn input(pads: &mut crate::gamepad::Gamepads, ui: Option<&mut crate::debug::EguiLayer>, w: Option<&Window>, event: &winit::event::WindowEvent) -> bool {
    use winit::event::{ElementState, WindowEvent};
    let editing = pads.touch.get_mut().edit.is_some();
    match event {
        WindowEvent::KeyboardInput { event, .. } if event.physical_key == crate::android::BACK => {
            if editing && event.state == ElementState::Pressed {
                close(pads);
            }
            editing
        }
        WindowEvent::KeyboardInput { device_id, event, .. } => pads.key(*device_id, event.physical_key, event.state == ElementState::Pressed, event.repeat) || editing,
        WindowEvent::Touch(t) => {
            let Some(w) = w else { return false };
            let size = w.inner_size();
            let taken = pads.finger(t.id, t.phase, t.location.x as f32, t.location.y as f32, size.width as f32, size.height as f32, w.scale_factor() as f32);
            if !taken
                && editing
                && let Some(ui) = ui
            {
                ui.on_event(w, event);
            }
            taken || editing
        }
        _ => false,
    }
}

#[cfg(target_os = "android")]
pub fn draw(pads: &crate::gamepad::Gamepads, ctx: &egui::Context, size: [u32; 2]) {
    let mut touch = pads.touch.borrow_mut();
    let [w, h] = size.map(|v| v as f32);
    if touch.shown || touch.edit.is_some() {
        touch.draw(ctx, w, h);
    }
    let done = touch.edit.is_some() && crate::touchpad::panel(ctx, &mut touch, w, h);
    drop(touch);
    if done {
        close(pads);
    }
}

/// The on-screen pad's editor closed, its layout saved.
#[cfg(target_os = "android")]
fn close(pads: &crate::gamepad::Gamepads) {
    pads.touch.borrow_mut().edit = None;
    if let Err(e) = pads.save_touch() {
        log::warn!("the touch controls could not be saved: {e:#}");
    }
}
