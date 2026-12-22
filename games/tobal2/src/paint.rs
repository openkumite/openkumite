//! The picture as a list of the SDK's shapes, and the small amount of layout the overlays need.
use kumite_sdk::{Align, Draw, Row};

pub type Color = [u8; 4];
pub const WHITE: Color = [255; 4];
pub const BLACK: Color = [0, 0, 0, 255];

#[derive(Clone, Copy)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub fn centered([x, y]: [f32; 2], w: f32, h: f32) -> Self {
        Self { x: x - w / 2., y: y - h / 2., w, h }
    }
    pub fn center(self) -> [f32; 2] {
        [self.x + self.w / 2., self.y + self.h / 2.]
    }
}

#[derive(Default)]
pub struct Painter(pub Vec<Draw>);
impl Painter {
    pub fn rect(&mut self, r: Rect, round: f32, color: Color) {
        self.0.push(Draw::Rect { at: [r.x, r.y, r.w, r.h], round, color });
    }
    pub fn image(&mut self, texture: u32, r: Rect) {
        self.0.push(Draw::Image { texture, at: [r.x, r.y, r.w, r.h], from: [0., 0., 1., 1.], tint: WHITE });
    }
    pub fn text(&mut self, at: [f32; 2], align: Align, text: impl Into<String>, size: f32, color: Color) {
        self.0.push(Draw::Text { text: text.into(), at, size, align, row: Row::Middle, mono: false, color });
    }
    /// `at`: the top left corner.
    pub fn mono(&mut self, at: [f32; 2], text: &str, size: f32, color: Color) {
        self.0.push(Draw::Text { text: text.into(), at, size, align: Align::Left, row: Row::Top, mono: true, color });
    }
}
