//! The video statistics in the corner, and the layer that draws egui over (and under) the 3D scene.

use kumite_render::{wgpu, First, Overlay, RenderStats};
use std::collections::VecDeque;
use web_time::{Duration, Instant};

/// How fast the game runs.
#[derive(Default)]
pub struct Stats {
    /// The last frames' times (ms), the newest last.
    frame_times: VecDeque<f32>,
    last_frame: Option<Instant>,
    pub step_ms: f32,
    pub render_ms: f32,
    pub ui_ms: f32,
    pub drawn: RenderStats,
    steps_per_second: f32,
    steps_this_second: u32,
    second_start: Option<Instant>,
}

/// What the video statistics show besides the measurements.
pub struct VideoInfo {
    /// The frame's size (physical pixels) and the 3D scene's.
    pub frame: [u32; 2],
    pub scene: [u32; 2],
    pub scale: f32,
    pub display: &'static str,
    /// The monitor's refresh rate (Hz), when known.
    pub refresh: Option<f32>,
    pub vsync: &'static str,
    pub textures: &'static str,
    pub adapter: String,
    pub gpu: String,
    pub max_texture: u32,
}

impl VideoInfo {
    /// `scale`: the 3D scene's size over the frame's. `page_full`: the browser itself is in full screen.
    pub fn of(r: &kumite_render::Renderer, g: &crate::graphics::Graphics, scale: f32, window: Option<&winit::window::Window>, page_full: bool) -> Self {
        let frame = r.size();
        let adapter = r.adapter_name().to_string();
        Self {
            frame,
            scene: frame.map(|side| ((side as f32 * scale).round() as u32).min(r.max_texture())),
            scale,
            display: if page_full { "BROWSER FULLSCREEN" } else { g.display.label(cfg!(target_arch = "wasm32")) },
            refresh: window.and_then(|w| w.current_monitor()).and_then(|m| m.refresh_rate_millihertz()).map(|mhz| mhz as f32 / 1000.0),
            vsync: if cfg!(target_arch = "wasm32") {
                "browser"
            } else if g.vsync {
                "on"
            } else {
                "off"
            },
            textures: if g.enhance.mipmaps {
                "filtered"
            } else if g.smooth_textures {
                "smooth"
            } else {
                "sharp"
            },
            // (a browser does not tell the GPU's name)
            adapter: if adapter.starts_with(" (") { format!("hidden by the browser{adapter}") } else { adapter },
            gpu: format!("{:?}", r.device_type()),
            max_texture: r.max_texture(),
        }
    }
}

impl Stats {
    /// Call once per presented frame.
    pub fn frame_tick(&mut self) {
        let now = Instant::now();
        if let Some(last) = self.last_frame {
            self.frame_times.push_back((now - last).as_secs_f32() * 1000.0);
            while self.frame_times.len() > 240 {
                self.frame_times.pop_front();
            }
        }
        self.last_frame = Some(now);
        let start = *self.second_start.get_or_insert(now);
        if now - start >= Duration::from_secs(1) {
            self.steps_per_second = self.steps_this_second as f32 / (now - start).as_secs_f32();
            self.steps_this_second = 0;
            self.second_start = Some(now);
        }
    }

    /// Frames per second over the last second of frames.
    pub fn fps(&self) -> f32 {
        let (mut t, mut n) = (0.0, 0);
        for ms in self.frame_times.iter().rev() {
            if t >= 1000.0 {
                break;
            }
            t += ms;
            n += 1;
        }
        if t > 0.0 {
            n as f32 * 1000.0 / t
        } else {
            0.0
        }
    }

    /// The game made a step, in so many ms.
    pub fn stepped(&mut self, ms: f32) {
        self.steps_this_second += 1;
        self.step_ms = ms;
    }

    /// The video statistics in the corner (OPTION > GRAPHICS > STATS, `--stats`, F10): frame rate and times, what
    /// the CPU and the GPU draw, the window, the 3D scene's resolution, the settings, the GPU.
    pub fn ui(&self, ctx: &egui::Context, v: &VideoInfo) {
        let mut sorted: Vec<f32> = self.frame_times.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let n = sorted.len().max(1);
        let avg = sorted.iter().sum::<f32>() / n as f32;
        let max = sorted.last().copied().unwrap_or(0.0);
        // 1% low: the frame rate of the slowest 1% of frames
        let worst = &sorted[sorted.len() - (sorted.len() / 100).max(1).min(sorted.len())..];
        let low = if worst.is_empty() { 0.0 } else { 1000.0 / (worst.iter().sum::<f32>() / worst.len() as f32) };
        let fps = self.fps();
        let colour = if fps >= 57.0 {
            egui::Color32::LIGHT_GREEN
        } else if fps >= 45.0 {
            egui::Color32::YELLOW
        } else {
            egui::Color32::from_rgb(255, 90, 90)
        };
        let mono = |t: String| egui::RichText::new(t).monospace().size(11.0).color(egui::Color32::from_gray(225));
        egui::Area::new(egui::Id::unique("video_stats")).anchor(egui::Align2::LEFT_BOTTOM, [6.0, -6.0]).interactable(false).show(ctx, |ui| {
            egui::Frame::new().fill(egui::Color32::from_black_alpha(170)).corner_radius(3.0).inner_margin(6.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                ui.label(egui::RichText::new(format!("{fps:.0} FPS")).monospace().size(15.0).strong().color(colour));
                ui.label(mono(format!("frame {avg:5.2} ms  max {max:5.2}  1% low {low:.0}")));
                ui.label(mono(format!("cpu   sim {:.2}  draw {:.2}  ui {:.2} ms", self.step_ms, self.render_ms, self.ui_ms)));
                ui.label(mono(format!("game  {:.0} steps/s", self.steps_per_second)));
                ui.label(mono(format!("gpu   {} calls  {} tris  {} lines", self.drawn.draw_calls, self.drawn.triangles, self.drawn.lines)));
                ui.label(mono(format!("frame {}x{}  {}{}", v.frame[0], v.frame[1], v.display, v.refresh.map_or(String::new(), |hz| format!(" @{hz:.0} Hz")))));
                ui.label(mono(format!("3d    {}x{}  scale {}x", v.scene[0], v.scene[1], (v.scale * 100.0).round() / 100.0)));
                ui.label(mono(format!("vsync {}  textures {}", v.vsync, v.textures)));
                ui.label(mono(format!("gpu   {}", v.adapter)));
                ui.label(mono(format!("      {}  max texture {}", v.gpu, v.max_texture)));
                // frame times: 240 frames, 33 ms full scale, the line at 16.7 ms (60 FPS)
                let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.min_rect().width().max(200.0), 28.0), egui::Sense::hover());
                let p = ui.painter_at(rect);
                p.rect_filled(rect, 1.0, egui::Color32::from_black_alpha(120));
                let y = |ms: f32| rect.bottom() - (ms / 33.3).min(1.0) * rect.height();
                p.line_segment([egui::pos2(rect.left(), y(16.7)), egui::pos2(rect.right(), y(16.7))], egui::Stroke::new(1.0, egui::Color32::DARK_GREEN));
                let k0 = self.frame_times.len();
                for (k, ms) in self.frame_times.iter().enumerate() {
                    let x = rect.right() - (k0 - k) as f32 * rect.width() / 240.0;
                    let c = if *ms > 20.0 { egui::Color32::RED } else { egui::Color32::LIGHT_GREEN };
                    p.line_segment([egui::pos2(x, rect.bottom()), egui::pos2(x, y(*ms))], egui::Stroke::new(1.0, c));
                }
            });
        });
    }
}

/// egui state for the window (input + GPU renderers).
pub struct EguiLayer {
    pub ctx: egui::Context,
    /// egui's window input (natively; a browser build feeds it the screen size only, the game reads the keys).
    #[cfg(not(target_arch = "wasm32"))]
    state: Option<egui_winit::State>,
    renderer: egui_wgpu::Renderer,
    /// Draws what comes before [`kumite_sdk::egui::behind`]'s mark behind the fighters (own vertex buffers, same textures).
    under_renderer: egui_wgpu::Renderer,
    /// Texture updates not yet applied (a skipped frame must not lose them: later deltas build on them).
    pending: egui::TexturesDelta,
}

/// Split a frame's primitives at [`kumite_sdk::egui::behind`]'s mark: (drawn behind the fighters, drawn on top). Without a
/// marker everything is on top.
fn split_under(mut jobs: Vec<egui::ClippedPrimitive>) -> (Vec<egui::ClippedPrimitive>, Vec<egui::ClippedPrimitive>) {
    let is_marker = |p: &egui::ClippedPrimitive| matches!(&p.primitive, egui::epaint::Primitive::Callback(c) if kumite_sdk::egui::is_behind(&egui::Shape::Callback(c.clone())));
    match jobs.iter().position(is_marker) {
        Some(i) => {
            let over = jobs.split_off(i + 1);
            jobs.pop();
            (jobs, over)
        }
        None => (Vec::new(), jobs),
    }
}

/// One tessellated egui frame, drawn as a [`kumite_render::Overlay`]: `under` behind the characters, `jobs` on top.
pub struct EguiFrame<'a> {
    renderer: &'a mut egui_wgpu::Renderer,
    under_renderer: &'a mut egui_wgpu::Renderer,
    under: Vec<egui::ClippedPrimitive>,
    jobs: Vec<egui::ClippedPrimitive>,
    textures: &'a mut egui::TexturesDelta,
    textures_done: bool,
    pixels_per_point: f32,
}

impl EguiLayer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, window: Option<&winit::window::Window>) -> Self {
        let ctx = egui::Context::default();
        ctx.set_visuals(egui::Visuals::dark());
        #[cfg(not(target_arch = "wasm32"))]
        let state = window.map(|w| egui_winit::State::new(ctx.clone(), egui::ViewportId::ROOT, w, Some(w.scale_factor() as f32), None, None));
        #[cfg(target_arch = "wasm32")]
        let _ = window;
        let mut renderer = egui_wgpu::Renderer::new(device, format, egui_wgpu::RendererOptions::default());
        let mut under_renderer = egui_wgpu::Renderer::new(device, format, egui_wgpu::RendererOptions::default());
        for r in [&mut renderer, &mut under_renderer] {
            r.callback_resources.insert(crate::subtract::Subtract::new(device, format));
        }
        Self {
            ctx,
            #[cfg(not(target_arch = "wasm32"))]
            state,
            renderer,
            under_renderer,
            pending: Default::default(),
        }
    }

    /// Feed a window event; true when egui used it (the game should ignore it).
    pub fn on_event(&mut self, window: &winit::window::Window, event: &winit::event::WindowEvent) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.state.as_mut().is_some_and(|s| s.on_window_event(window, event).consumed);
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (window, event);
            false
        }
    }

    /// The text on the clipboard.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    pub fn clipboard(&mut self) -> String {
        self.state.as_mut().and_then(|s| s.clipboard_text()).unwrap_or_default()
    }

    /// Run the UI for one frame. Without a window (headless shots) the screen is `size` at 1 point per pixel.
    pub fn run(&mut self, window: Option<&winit::window::Window>, size: [u32; 2], ui: impl FnMut(&egui::Context)) -> EguiFrame<'_> {
        let plain = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32))), ..Default::default() };
        #[cfg(not(target_arch = "wasm32"))]
        let raw = match (&mut self.state, window) {
            (Some(s), Some(w)) => s.take_egui_input(w),
            _ => plain(),
        };
        #[cfg(target_arch = "wasm32")]
        let raw = {
            let _ = window;
            plain()
        };
        let mut ui = ui;
        let out = self.ctx.run_ui(raw, |root| ui(&root.ctx().clone()));
        #[cfg(not(target_arch = "wasm32"))]
        if let (Some(s), Some(w)) = (&mut self.state, window) {
            s.handle_platform_output(w, out.platform_output);
        }
        let jobs = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        let (under, jobs) = split_under(jobs);
        self.pending.append(out.textures_delta);
        EguiFrame { renderer: &mut self.renderer, under_renderer: &mut self.under_renderer, under, jobs, textures: &mut self.pending, textures_done: false, pixels_per_point: out.pixels_per_point }
    }
}

impl EguiFrame<'_> {
    /// Apply the pending texture uploads to both renderers (once a frame, before either draws).
    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.textures_done {
            return;
        }
        self.textures_done = true;
        for (id, deltas) in &self.textures.set {
            for delta in deltas {
                self.renderer.update_texture(device, queue, *id, delta);
                self.under_renderer.update_texture(device, queue, *id, delta);
            }
        }
        self.textures.set.clear();
    }
}

/// Record one egui render pass of `jobs` onto `target`, or onto what `first` draws there.
#[allow(clippy::too_many_arguments)]
fn paint(
    renderer: &mut egui_wgpu::Renderer,
    jobs: &[egui::ClippedPrimitive],
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    screen: &egui_wgpu::ScreenDescriptor,
    first: Option<First>,
) {
    if jobs.is_empty() {
        return;
    }
    let extra = renderer.update_buffers(device, queue, encoder, jobs, screen);
    if !extra.is_empty() {
        queue.submit(extra);
    }
    let mut pass = encoder
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("egui"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: if first.is_some() { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
        .forget_lifetime();
    if let Some(first) = first {
        first(&mut pass);
    }
    renderer.render(&mut pass, jobs, screen);
}

impl Overlay for EguiFrame<'_> {
    fn draw_under(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, size: [u32; 2], scale: f32) {
        self.upload(device, queue);
        // into the 3D scene's target: its pixels are the window's times the render scale
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: self.pixels_per_point * scale };
        paint(self.under_renderer, &self.under, device, queue, encoder, target, &screen, None);
    }

    fn has_under(&self) -> bool {
        !self.under.is_empty()
    }

    fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, size: [u32; 2]) {
        self.over(device, queue, encoder, target, size, None);
    }

    fn draw_after(&mut self, first: First, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, size: [u32; 2]) -> bool {
        if self.jobs.is_empty() {
            return false;
        }
        self.over(device, queue, encoder, target, size, Some(first));
        true
    }
}

impl EguiFrame<'_> {
    fn over(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, size: [u32; 2], first: Option<First>) {
        self.upload(device, queue);
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: self.pixels_per_point };
        paint(self.renderer, &self.jobs, device, queue, encoder, target, &screen, first);
        for id in std::mem::take(&mut self.textures.free) {
            self.renderer.free_texture(&id);
            self.under_renderer.free_texture(&id);
        }
    }
}

#[cfg(test)]
mod under_tests {
    use super::*;

    #[test]
    fn the_hud_layer_splits_off_behind_the_fighters() {
        let ctx = egui::Context::default();
        let mut shapes = 0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |root| {
            let ctx = root.ctx().clone();
            let back = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::unique("hud")));
            back.rect_filled(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(10.0, 10.0)), 0.0, egui::Color32::RED);
            back.rect_filled(egui::Rect::from_min_size(egui::pos2(20.0, 0.0), egui::vec2(10.0, 10.0)), 0.0, egui::Color32::RED);
            kumite_sdk::egui::behind(&back);
            let front = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("front")));
            front.rect_filled(egui::Rect::from_min_size(egui::pos2(0.0, 20.0), egui::vec2(10.0, 10.0)), 0.0, egui::Color32::BLUE);
            shapes += 1;
        });
        // (egui checks in debug builds that the texture changes were taken, as the app does)
        out.textures_delta.clear();
        let jobs = ctx.tessellate(out.shapes, out.pixels_per_point);
        let (under, over) = split_under(jobs);
        let colours = |j: &[egui::ClippedPrimitive]| -> Vec<egui::Color32> {
            j.iter()
                .filter_map(|p| match &p.primitive {
                    egui::epaint::Primitive::Mesh(m) => m.vertices.first().map(|v| v.color),
                    _ => None,
                })
                .collect()
        };
        assert!(colours(&under).iter().all(|c| *c == egui::Color32::RED) && !under.is_empty(), "the HUD goes behind");
        assert_eq!(colours(&over), [egui::Color32::BLUE], "the front layer stays on top, the marker is dropped");
        assert_eq!(shapes, 1);
        let (none, all) = split_under(ctx.tessellate(Vec::new(), 1.0));
        assert!(none.is_empty() && all.is_empty());
    }
}
