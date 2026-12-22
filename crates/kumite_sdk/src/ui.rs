//! Menus and gauges drawn with egui's own geometry and colors: a [`Painter`] with the calls of egui's that games use.
use super::{Align, Draw, Row};
pub use ecolor::Color32;
pub use emath::{pos2, vec2, Align2, Pos2, Rect, Vec2};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontId {
    pub size: f32,
    mono: bool,
}
impl FontId {
    pub fn proportional(size: f32) -> Self {
        Self { size, mono: false }
    }
    pub fn monospace(size: f32) -> Self {
        Self { size, mono: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureId(u32);

/// A texture the engine keeps as long as this.
#[derive(Clone)]
pub struct Texture(Rc<Kept>);
struct Kept {
    id: u32,
    size: Cell<[u32; 2]>,
    smooth: bool,
}
thread_local! {
    static NEXT: Cell<u32> = const { Cell::new(1) };
}
impl Texture {
    pub fn new(size: [u32; 2], smooth: bool, rgba: &[u8]) -> Self {
        let id = NEXT.replace(NEXT.get() + 1);
        super::texture(id, size, smooth, rgba);
        Self(Rc::new(Kept { id, size: Cell::new(size), smooth }))
    }
    /// Another picture in its place.
    pub fn set(&self, size: [u32; 2], rgba: &[u8]) {
        super::texture(self.0.id, size, self.0.smooth, rgba);
        self.0.size.set(size);
    }
    pub fn id(&self) -> TextureId {
        TextureId(self.0.id)
    }
    pub fn size(&self) -> [u32; 2] {
        self.0.size.get()
    }
}
impl Drop for Kept {
    fn drop(&mut self) {
        super::texture(self.id, [0; 2], false, &[]);
    }
}

/// Collects a picture; [`Painter::show`] gives it to the engine.
pub struct Painter {
    /// The window, in points.
    pub screen: Rect,
    list: RefCell<Vec<Draw>>,
}

fn at(r: Rect) -> [f32; 4] {
    [r.min.x, r.min.y, r.width(), r.height()]
}

impl Painter {
    pub fn new([w, h]: [f32; 2]) -> Self {
        Self { screen: Rect::from_min_size(Pos2::ZERO, vec2(w, h)), list: RefCell::default() }
    }
    pub fn show(self) {
        super::draw(self.list.into_inner());
    }
    /// What has no call of its own here.
    pub fn add(&self, draw: Draw) {
        self.list.borrow_mut().push(draw);
    }
    pub fn rect_filled(&self, r: Rect, round: f32, color: Color32) {
        self.list.borrow_mut().push(Draw::Rect { at: at(r), round, color: color.to_srgba_unmultiplied() });
    }
    /// Its outline, inside its edges.
    pub fn rect_stroke(&self, r: Rect, round: f32, width: f32, color: Color32) {
        self.list.borrow_mut().push(Draw::Frame { at: at(r), round, width, color: color.to_srgba_unmultiplied() });
    }
    /// `uv`: the part of the texture, 0 to 1.
    pub fn image(&self, texture: TextureId, r: Rect, uv: Rect, tint: Color32) {
        self.list.borrow_mut().push(Draw::Image { texture: texture.0, at: at(r), from: at(uv), tint: tint.to_srgba_unmultiplied() });
    }
    /// An image whose light, `tint`'s color of it, is added.
    pub fn light(&self, texture: TextureId, r: Rect, uv: Rect, tint: Color32) {
        self.list.borrow_mut().push(Draw::Light { texture: texture.0, at: at(r), from: at(uv), tint: [tint.r(), tint.g(), tint.b()] });
    }
    /// A texture between four corners, from the left top on clockwise.
    pub fn quad(&self, texture: TextureId, corners: [Pos2; 4], uv: Rect, tint: Color32) {
        self.list.borrow_mut().push(Draw::Quad { texture: texture.0, corners: corners.map(Into::into), from: at(uv), tint: tint.to_array() });
    }
    pub fn polygon(&self, corners: Vec<Pos2>, color: Color32) {
        self.list.borrow_mut().push(Draw::Polygon { corners: corners.into_iter().map(Into::into).collect(), color: color.to_srgba_unmultiplied() });
    }
    pub fn line(&self, ends: [Pos2; 2], width: f32, color: Color32) {
        self.list.borrow_mut().push(Draw::Line { ends: ends.map(Into::into), width, color: color.to_srgba_unmultiplied() });
    }
    /// What `draw` adds shows only inside `r`.
    pub fn clipped(&self, r: Rect, draw: impl FnOnce()) {
        self.list.borrow_mut().push(Draw::Clip(Some(at(r))));
        draw();
        self.list.borrow_mut().push(Draw::Clip(None));
    }
    pub fn text(&self, pos: Pos2, align: Align2, text: impl Into<String>, font: FontId, color: Color32) {
        let across = match align.x() {
            emath::Align::Min => Align::Left,
            emath::Align::Center => Align::Center,
            emath::Align::Max => Align::Right,
        };
        let row = match align.y() {
            emath::Align::Min => Row::Top,
            emath::Align::Center => Row::Middle,
            emath::Align::Max => Row::Bottom,
        };
        self.list.borrow_mut().push(Draw::Text { text: text.into(), at: [pos.x, pos.y], size: font.size, align: across, row, mono: font.mono, color: color.to_srgba_unmultiplied() });
    }
    /// Lines no wider than `width`, their block's middle at `pos`.
    pub fn paragraph(&self, pos: Pos2, text: impl Into<String>, size: f32, width: f32, color: Color32) {
        self.list.borrow_mut().push(Draw::Paragraph { text: text.into(), at: [pos.x, pos.y], size, width, color: color.to_srgba_unmultiplied() });
    }
}
