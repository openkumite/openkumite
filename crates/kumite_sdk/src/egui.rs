//! egui inside a game: its menus are drawn by egui's own code in the pak, and the engine gets finished triangles.
use super::{call, Call, Draw, Mix, SheetLook, Wrap};
use egui::{epaint::Primitive, Context, Shape, TextureFilter};
use std::sync::Arc;

/// See [`behind`].
struct Behind;
/// See [`mixed`].
struct Mixed {
    picture: u32,
    mix: Mix,
}

fn mark(painter: &egui::Painter, rect: egui::Rect, callback: Arc<dyn std::any::Any + Send + Sync>) {
    painter.add(Shape::Callback(egui::epaint::PaintCallback { rect, callback }));
}

/// What this picture has so far goes behind the 3D models. (call it last in an `Order::Background` layer)
pub fn behind(painter: &egui::Painter) {
    mark(painter, egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(1.)), Arc::new(Behind));
}

/// Whether the shape is [`behind`]'s mark.
pub fn is_behind(shape: &Shape) -> bool {
    matches!(shape, Shape::Callback(c) if c.callback.is::<Behind>())
}

/// A whole picture of [`super::mixed`] over `rect`.
pub fn mixed(painter: &egui::Painter, rect: egui::Rect, picture: u32, mix: Mix) {
    mark(painter, rect, Arc::new(Mixed { picture, mix }));
}

/// egui's window for a game.
#[derive(Default)]
pub struct Screen {
    pub ctx: Context,
    /// What the next picture answers ([`Screen::hear`]).
    events: Vec<egui::Event>,
}

impl Screen {
    /// The mouse's or a finger's event, for buttons and lists. True: egui's, not the game's.
    pub fn hear(&mut self, e: &super::Event) -> bool {
        use super::Event as E;
        self.events.push(match e {
            E::Pointer(at) => egui::Event::PointerMoved((*at).into()),
            E::PointerButton { at, right, down } => {
                let button = if *right { egui::PointerButton::Secondary } else { egui::PointerButton::Primary };
                egui::Event::PointerButton { pos: (*at).into(), button, pressed: *down, modifiers: Default::default() }
            }
            E::PointerGone => egui::Event::PointerGone,
            E::Wheel(by) => egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: -egui::Vec2::from(*by),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Default::default(),
            },
            E::Text(t) if self.ctx.egui_wants_keyboard_input() => egui::Event::Text(t.clone()),
            _ => return false,
        });
        self.ctx.egui_wants_pointer_input()
    }

    /// Draw one picture. `size`: the window, in points ([`super::Game::draw`]'s).
    pub fn run(&mut self, size: [f32; 2], mut ui: impl FnMut(&Context)) {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
            max_texture_side: Some(4096),
            events: std::mem::take(&mut self.events),
            ..Default::default()
        };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(super::scale());
        let mut out = self.ctx.run_ui(raw, |root| ui(&root.ctx().clone()));
        for (id, deltas) in out.textures_delta.set.drain() {
            for d in deltas {
                let egui::ImageData::Color(image) = &d.image;
                let smooth = [d.options.magnification, d.options.minification].map(|f| f == TextureFilter::Linear);
                let wrap = match d.options.wrap_mode {
                    egui::TextureWrapMode::ClampToEdge => Wrap::Clamp,
                    egui::TextureWrapMode::Repeat => Wrap::Repeat,
                    egui::TextureWrapMode::MirroredRepeat => Wrap::Mirror,
                };
                let side = |n: [usize; 2]| n.map(|n| n as u32);
                call(&Call::Sheet { id: number(id), at: d.pos.map(side), size: side(image.resolution()), look: SheetLook { smooth, wrap }, rgba: bytemuck::cast_slice(image.pixels()) });
            }
        }
        let mut picture = Vec::new();
        let mut clip = None;
        for job in self.ctx.tessellate(out.shapes, out.pixels_per_point) {
            if clip != Some(job.clip_rect) {
                let c = job.clip_rect;
                clip = Some(c);
                picture.push(Draw::Clip(Some([c.min.x, c.min.y, c.width(), c.height()])));
            }
            match job.primitive {
                Primitive::Mesh(m) => {
                    picture.push(Draw::Mesh { sheet: number(m.texture_id), vertices: bytemuck::cast_slice(&m.vertices).to_vec(), indices: bytemuck::cast_slice(&m.indices).to_vec() })
                }
                Primitive::Callback(c) => {
                    if c.callback.is::<Behind>() {
                        picture.push(Draw::Behind);
                    } else if let Some(&Mixed { picture: id, mix }) = c.callback.downcast_ref() {
                        picture.push(Draw::Mixed { picture: id, at: [c.rect.min.x, c.rect.min.y, c.rect.width(), c.rect.height()], mix });
                    }
                }
                // (the window is painted anew for each picture)
                Primitive::Clear(_) => {}
            }
        }
        super::draw(picture);
        for id in out.textures_delta.free.drain() {
            call(&Call::Sheet { id: number(id), at: None, size: [0; 2], look: SheetLook { smooth: [true; 2], wrap: Wrap::Clamp }, rgba: &[] });
        }
    }
}

fn number(id: egui::TextureId) -> u64 {
    match id {
        egui::TextureId::Managed(n) | egui::TextureId::User(n) => n,
    }
}
