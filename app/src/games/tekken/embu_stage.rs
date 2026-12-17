//! A Tag Theater arena for the VF4 cast. Only the arena is read from
//! Tag. The choreography, shot timeline and sound stay on the T3 pack.
use crate::{scene_lights, stage_lights, Renderer, Scene, SceneSource};
use anyhow::{ensure, Context, Result};
use std::path::{Path, PathBuf};

pub(crate) struct TagStage {
    root: PathBuf,
    arena: usize,
    people: Option<serde_json::Value>,
}

impl TagStage {
    pub(crate) fn load(base: &Path, pack: Option<PathBuf>, choice: &str) -> Result<Option<Self>> {
        let index = match choice {
            "t3" => {
                ensure!(pack.is_none(), "use --ttt-pack with --embu-stage ttt or ttt2");
                return Ok(None);
            }
            "ttt" => 0,
            "ttt2" => 1,
            _ => anyhow::bail!("--embu-stage expects t3, ttt or ttt2"),
        };
        let pack = pack.unwrap_or_else(|| base.join("packs/ttt"));
        let root = if pack.join("assets").is_dir() { pack.join("assets") } else { pack };
        let meta = root.join("gamedata/endings.json");
        let bytes = kumite_fs::read(&meta).with_context(|| format!("missing Tekken Tag Theater data at {}. Install the Tag pack or pass --ttt-pack DIR", meta.display()))?;
        let table: serde_json::Value = serde_json::from_slice(&bytes).context("reading Tag Theater data")?;
        let embu = &table["embu"];
        let arena = embu["arenas"][index].as_u64().and_then(|n| usize::try_from(n).ok()).context("missing Tag EMBU arena")?;
        let file = root.join(format!("stages/stage_{arena:02}.glb"));
        ensure!(kumite_fs::exists(&file), "missing Tag EMBU stage model {}", file.display());
        let people = embu["people"].get(index).filter(|v| !v.is_null()).cloned();
        Ok(Some(Self { root, arena, people }))
    }

    pub(crate) fn scene(&self, r: &Renderer) -> Result<Scene> {
        let gd = self.root.join("gamedata");
        let source = SceneSource { assets: &kumite_assets::Assets { root: self.root.clone() }, tag: true, arcade_stages: false, stage_lights: &stage_lights(&gd), scene_lights: &scene_lights(&gd) };
        let mut scene = source.stage_scene(r, self.arena);
        ensure!(!scene.sky.is_empty() || !scene.statics.is_empty(), "unable to render Tag EMBU arena {}", self.arena);
        // VF4 materials scale the incident ambient light by their own
        // ambient share (typically half). Restore the Tag fill and soften
        // the contrast for the shots facing away from the key light.
        if let Some(light) = scene.light.as_mut() {
            light.ambient = light.ambient * 2.0 + glam::Vec3::splat(45.0 / 128.0);
            light.key *= 0.83;
        }
        // Theater has its own crowd and leaves arena 4's fight-only
        // lightning channels unarmed.
        scene.people = self.people.as_ref().map_or_else(Vec::new, |p| source.people(r, self.arena, Some(p)));
        if let Some(weather) = scene.weather.as_mut() {
            weather.without_lightning();
        }
        log::info!("Tekken Tag EMBU arena {} with {} background performers", self.arena, scene.people.len());
        Ok(scene)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_default_show_needs_no_tag_pack() {
        let base = Path::new("");
        assert!(TagStage::load(base, None, "t3").unwrap().is_none());
        assert!(TagStage::load(base, Some(base.into()), "t3").is_err());
        assert!(TagStage::load(base, None, "ttt3").is_err());
    }

    #[test]
    fn theater_uses_the_arena_and_cast_for_each_selection() -> Result<()> {
        let base = std::env::temp_dir().join(format!("openkumite-tag-embu-{}", std::process::id()));
        let pack = base.join("packs/ttt");
        let root = pack.join("assets");
        std::fs::create_dir_all(root.join("gamedata"))?;
        std::fs::create_dir_all(root.join("stages"))?;
        std::fs::write(root.join("gamedata/endings.json"), br#"{"embu":{"arenas":[6,11],"people":[null,{"set":30}]}}"#)?;
        std::fs::write(root.join("stages/stage_06.glb"), [])?;
        let first = TagStage::load(&base, None, "ttt")?.unwrap();
        assert_eq!(first.arena, 6);
        assert!(first.people.is_none());
        assert!(TagStage::load(&base, None, "ttt2").is_err());
        std::fs::write(root.join("stages/stage_11.glb"), [])?;
        for path in [pack, root] {
            let second = TagStage::load(&base, Some(path), "ttt2")?.unwrap();
            assert_eq!(second.arena, 11);
            assert_eq!(second.people.unwrap()["set"], 30);
        }
        std::fs::remove_dir_all(base)?;
        Ok(())
    }
}
