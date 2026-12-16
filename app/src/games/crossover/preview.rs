//! Reuse the stage renderer for packs without menu backdrops. Leave the
//! scene unloaded while the cursor is scrolling rapidly over the grid.
use super::*;
pub(crate) struct Preview {
    key: String,
    since: Instant,
    scene: Option<Box<Scene>>,
    arena: Option<Box<cage::Arena>>,
    attempted: bool,
}
impl Preview {
    pub(crate) fn show(cache: &mut Option<Box<Self>>, r: &mut Renderer, ui: &mut dyn kumite_render::Overlay, root: &Path, key: &str, review: bool) -> Result<()> {
        if cache.as_ref().is_none_or(|p| p.key != key) {
            *cache = Some(Box::new(Self { key: key.to_owned(), since: Instant::now(), scene: None, arena: None, attempted: false }));
        }
        let p = cache.as_mut().context("missing Cross-fight preview")?;
        if !p.attempted && p.since.elapsed().as_millis() >= 140 {
            p.attempted = true;
            if let Some(id) = key.strip_prefix("ttt:").and_then(|k| k.parse().ok()) {
                p.scene = Some(Box::new(load::load_scene(r, &load::assets(root, Title::Ttt), id)));
            } else if let Some(n) = key.strip_prefix("doa2:stage").and_then(|k| k.parse().ok()) {
                p.arena = cage::Arena::preview(r, &load::assets(root, Title::Doa2), n).ok().map(Box::new);
            }
        }
        let floor = p.arena.as_ref().map_or(0., |arena| arena.preview_floor());
        let pair = [-Vec3::X, Vec3::X].map(|v| v.with_y(floor));
        let mut cam = Camera::new(Vec3::new(1.35, floor + 1.85, 4.5), Vec3::Y * (floor + if review { 2.35 } else { 1.04 }), 45f32.to_radians());
        let (sky, statics) = if let Some(s) = p.scene.as_mut() {
            stage_view(&mut cam, s, pair, false);
            scene_lighting(&mut cam, s);
            cam.cutaway = Some((pair, 0.35));
            cam.cutaway_all = true;
            (s.sky.iter().collect::<Vec<_>>(), s.statics.iter().collect::<Vec<_>>())
        } else if let Some(s) = p.arena.as_mut() {
            s.camera(&mut cam, pair, Vec3::Y * (floor + 0.95));
            (vec![], s.meshes(r, &cam, ["", ""], None))
        } else {
            (vec![], vec![])
        };
        r.render_with(&cam, &sky, &statics, &[], None, &[], Some(ui))?;
        Ok(())
    }
}
