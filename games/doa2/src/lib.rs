//! Dead or Alive 2 Hardcore (alpha) as a game pak: the fighter and stage select, the matches and their picture. The
//! match's rules are `kumite_game::dead_or_alive::doa2`; the disc's data is the pak's `assets`.
pub mod bout;
pub mod front;
mod hud;
mod select;

#[cfg(feature = "native")]
pub(crate) use kumite_render as gpu;
#[cfg(not(feature = "native"))]
pub(crate) use kumite_sdk::gpu;
pub use select::Play;

/// None: it could not start, and said so.
#[cfg(not(feature = "native"))]
pub struct Doa2(Option<Box<Play>>);
#[cfg(not(feature = "native"))]
fn told<T>(r: anyhow::Result<T>) -> Option<T> {
    r.map_err(|e| kumite_sdk::exit(&format!("Dead or Alive 2 stopped. {e:#}"))).ok()
}
#[cfg(not(feature = "native"))]
impl kumite_sdk::Game for Doa2 {
    fn new() -> Self {
        kumite_fs::set_source(|path| kumite_sdk::file(path.to_str()?), |path| kumite_sdk::file_size(path.to_str()?));
        // the PS2's picture: its textures filtered as the GS's TEX1 has them for the 3D (MMAG 1 bilinear;
        // measurement M12's stage 38 frame: all but the HUD's 44 vertices)
        gpu::Renderer { size: [1.; 2] }.look(true, 1);
        Self(told(Play::new(std::path::Path::new("assets"), &kumite_sdk::args())).map(Box::new))
    }
    fn tick(&mut self, input: &kumite_sdk::Input) {
        if let Some(play) = &mut self.0 {
            told(play.tick(&gpu::Renderer { size: [1.; 2] }, input));
        }
    }
    fn draw(&mut self, size: [f32; 2]) {
        if let Some(play) = &mut self.0 {
            told(play.draw(&mut gpu::Renderer { size }, size));
        }
    }
}
// (the engine also links this crate, for Cross-fight: only a pak exports the game)
#[cfg(all(target_os = "wasi", not(feature = "native")))]
kumite_sdk::game!(Doa2);
