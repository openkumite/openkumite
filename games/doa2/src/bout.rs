//! A match on DOA2's rules, from its choices (round::start), then `doa2::frame` every 60th of a second (rounds, K.O.,
//! replay, win as the game runs them), drawn from the fight's own bones and camera, 16:9 (the game's vertical field of
//! view kept: Hor+).
//! Sound (audio/sound.json): the sounds the move scripts ask for (the queue 0x531870, equal to the game's per frame),
//! the announcer by the messages [64E4F1] / [64E4F3] the round sets, the VS music by the game's rotation.
//! The CPU (`doa2::cpu`, the game's own AI) is at the options' NORMAL.
//! shortcut: no menus of the game's own, the sounds' pans (0x2B0B18) and stage sounds (stage banks, danger zones) not
//! played; upgrade: the game's menu.json.
use crate::gpu::{Camera, Renderer, SkinnedModel};
use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use kumite_assets::sound::{Sound, Track};
use kumite_assets::{Character, Stage};
use kumite_game::dead_or_alive::doa2;
use kumite_game::dead_or_alive::doa2::chooser::{Common, Fighter};
use kumite_game::dead_or_alive::doa2::commands::Fight;
use kumite_game::dead_or_alive::doa2::ground::Ground;
use kumite_sdk::{button, ui::Painter};
use serde_json::Value;
use std::path::Path;

/// The fighters: their fight data's name, costume prefix, character id (the game's, 0x5A5AE0 + 1 a side) and name.
pub const ROSTER: [(&str, &str, u8, &str); 14] = [
    ("kasumi", "kas", 5, "KASUMI"),
    ("ayane", "aya", 13, "AYANE"),
    ("zack", "zac", 0, "ZACK"),
    ("tina", "tin", 1, "TINA"),
    ("janlee", "jan", 2, "JANN LEE"),
    ("karate", "kte", 3, "EIN"),
    ("ryu", "ryu", 4, "RYU HAYABUSA"),
    ("genfu", "gen", 6, "GEN FU"),
    ("hika", "hik", 7, "HELENA"),
    ("bayman", "bay", 8, "LEON"),
    ("bass", "bas", 9, "BASS"),
    ("leifang", "lei", 12, "LEI FANG"),
    ("tengu", "tng", 17, "TENGU"),
    ("sambo", "sam", 24, "BAYMAN"),
];

/// What the pack offers: each fighter's costumes (the game's numbers) and their folders (`zac01`), the stages (`stageNN`).
pub struct Choices {
    pub(crate) costumes: Vec<Vec<u8>>,
    pub(crate) folders: Vec<Vec<String>>,
    pub(crate) stages: Vec<String>,
}

impl Choices {
    pub fn of(root: &Path) -> Result<Choices> {
        let m = doa2::manifest(root)?;
        let list = |k: &str| -> Vec<String> { m[k].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
        let (fighters, stages) = (list("fighters"), list("stages"));
        // (a costume's folder by 0x2EF710's table, common.json "costumes": the game's rows whose folder is the fighter's own
        // and not an earlier row's (the others fall back on kas00, aya00, bay01); folder NN = costume NN in packs before it)
        let common: Value = serde_json::from_slice(&kumite_fs::read(&root.join("gameplay/common.json"))?).context("gameplay/common.json: not JSON")?;
        let folders: Vec<Vec<String>> = ROSTER
            .iter()
            .map(|r| match common["costumes"][usize::from(r.2)].as_array() {
                Some(rows) => rows.iter().map(|f| f.as_str().unwrap_or_default().to_string()).collect(),
                None => (0..100).map(|n| format!("{}{n:02}", r.1)).collect(),
            })
            .collect();
        let costumes = ROSTER
            .iter()
            .zip(&folders)
            .map(|(r, f)| (0..f.len()).filter(|&c| f[c].starts_with(r.1) && fighters.contains(&f[c]) && !f[..c].contains(&f[c])).filter_map(|c| u8::try_from(c).ok()).collect())
            .collect();
        // (only the stages whose ground reads: stage25's does not yet)
        let index: Value = serde_json::from_slice(&kumite_fs::read(&root.join("stage_data/index.json"))?).context("stage_data/index.json: not JSON")?;
        let reads = |st: &String| -> Option<()> {
            let data = kumite_fs::read(&root.join("stage_data").join(index[st.as_str()]["file"].as_str()?)).ok()?;
            Ground::new(&index[st.as_str()]["ground"][0], &data).map(|_| ())
        };
        // (the arenas of VERSUS's stage list, stage_data's "vs"; all in packs before it: stage 14, a 3 m set, is not one)
        let old = index.as_object().is_some_and(|i| i.values().all(|e| e.get("vs").is_none()));
        let stages: Vec<String> = stages.into_iter().filter(|st| (old || index[st.as_str()]["vs"] == true) && reads(st).is_some()).collect();
        anyhow::ensure!(!stages.is_empty(), "the Dead or Alive 2 pack has no stages");
        Ok(Choices { costumes, folders, stages })
    }

    /// The fighter and the costume drawn from this folder.
    pub(crate) fn costume(&self, folder: &str) -> Option<(usize, u8)> {
        let k = ROSTER.iter().position(|r| folder.starts_with(r.1))?;
        Some((k, *self.costumes[k].iter().find(|&&c| self.folders[k][usize::from(c)] == folder)?))
    }
}

/// A match's choices: roster indexes, costume numbers, a stage of [`Choices::stages`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Pick {
    pub fighter: [usize; 2],
    pub costume: [u8; 2],
    pub stage: usize,
}

/// A side's PS2 pad bits (0x5A5AE4 +4: active high) from the engine's: the directions, and the four buttons by their
/// places on the pad (KEY CONFIGURATION's square / triangle / cross / circle = DOA2's FREE / P / F+P / K); L1 / L2 are
/// L and R1 / R2 are F+P+K in the PS2 driver's configuration.
pub(crate) fn ps2(pad: u16) -> u16 {
    let [f, p, fp, k] = button::ATTACKS;
    let [l1, l2, r1, r2] = button::SHOULDERS;
    let bits = [(button::LEFT, 0x8000), (button::DOWN, 0x4000), (button::RIGHT, 0x2000), (button::UP, 0x1000), (f, 0x80), (p, 0x10), (fp, 0x40), (k, 0x20), (l1, 4), (l2, 1), (r1, 8), (r2, 2)];
    bits.iter().fold(0, |v, &(b, x)| if pad & b != 0 { v | x } else { v })
}

/// The same from a pad script's.
pub(crate) fn ps2_pad(p: kumite_sim::input::Pad) -> u16 {
    let bit = |on: bool, b: u16| if on { b } else { 0 };
    ps2(bit(p.left, button::LEFT) | bit(p.down, button::DOWN) | bit(p.right, button::RIGHT) | bit(p.up, button::UP) | u16::from(p.buttons & 15))
}

pub(crate) fn play_sound(s: &Sound) {
    if let Some(path) = s.file.to_str() {
        kumite_sdk::sound_file(kumite_sdk::SoundFile { path, volume: s.volume, speed: s.speed, voice: s.voice, loop_at: s.loop_at });
    }
}

pub(crate) fn play_music(track: Option<&Track>) {
    kumite_sdk::music_file(track.and_then(|t| Some(kumite_sdk::MusicFile { path: t.file.to_str()?, gain: t.gain, looped: t.looped, start: t.start, loop_at: t.loop_at })));
}

/// The PS2's levels over OpenKumite's volumes (music 0.55, effects 0.9), measured in PCSX2 (doa2core RE.md M3): a
/// bank sample plays at about 0.74 of its split x sample volume, the music at 0.92 of full scale.
const SE_LEVEL: f64 = 0.74 / 0.9;
const MUSIC_LEVEL: f32 = 0.92 / 0.55;
/// Cross-fight mixes this track with voices and impacts from other games.
/// Match the Night Rig recording, 7.7 dB below the standalone DOA2 mix.
const CROSSOVER_MUSIC_LEVEL: f32 = 0.38 / 0.55;

/// What a VS fight plays: the converter's audio/sound.json (FORMATS.md "Sound"); without it the fight is silent.
pub struct Sounds {
    dir: std::path::PathBuf,
    j: Value,
}

impl Sounds {
    pub fn load(root: &Path) -> Option<Sounds> {
        let dir = root.join("audio");
        match kumite_fs::read(&dir.join("sound.json")).map_err(anyhow::Error::from).and_then(|b| Ok(serde_json::from_slice(&b)?)) {
            Ok(j) => Some(Sounds { dir, j }),
            Err(e) => {
                kumite_sdk::log(&format!("DOA2 sound: {e:#}"));
                None
            }
        }
    }

    fn sound(&self, file: &Value, volume: f64, speed: f64) -> Option<Sound> {
        Some(Sound { file: self.dir.join(file.as_str()?), volume: volume as f32, speed: speed as f32, voice: None, loop_at: None })
    }

    /// A streamed sound by its ROM_00.BIN file index (0x2B23A8 / 0x2B2410).
    fn file(&self, index: u32) -> Option<Sound> {
        self.sound(&self.j["files"][index.to_string()], 1.0, 1.0)
    }

    /// Sound `id` (0x2B0928 / 0x2B0A88) in a fight of characters `chr`: 0x8000 + k the English stream k; below 0x37
    /// fight_se1's note id + 12, below 0x1000 fight_se2's; else the bank whose sound id is id & 0xFF00 (a fighter's
    /// voices; the stage's are not exported), note (id + 12) & 0x7F.
    pub fn of(&self, id: u32, chr: [u8; 2]) -> Vec<Sound> {
        if id >= 0x8000 {
            let index = self.j["streams"][(id & 0x7FFF) as usize].as_u64();
            return index.and_then(|i| self.file(i as u32)).into_iter().collect();
        }
        let bank = match id {
            0..0x37 => Some("fight_se1"),
            0x37..0x1000 => Some("fight_se2"),
            _ => chr.iter().map(|c| &self.j["voices"][c.to_string()]).find(|v| v["id"].as_u64() == Some(u64::from(id & 0xFF00))).and_then(|v| v["bank"].as_str()),
        };
        let Some(bank) = bank else { return Vec::new() };
        let layers = self.j["banks"][bank][((id + 12) & 0x7F).to_string()].as_array().cloned().unwrap_or_default();
        layers.iter().filter_map(|l| self.sound(&l["file"], l["gain"].as_f64()? * SE_LEVEL, l["speed"].as_f64()?)).collect()
    }

    pub fn crossover_music(&self) -> Option<Track> {
        let mut track = self.music(0)?;
        track.gain = CROSSOVER_MUSIC_LEVEL;
        Some(track)
    }

    /// The music of the `n`th VS match: [64E32A] steps through 0x4F0E28's 12 characters, each one's track 0x4F08C8
    /// (0x276658 with [64E4E0] 1: VS).
    pub fn music(&self, n: u32) -> Option<Track> {
        let chr = self.j["vs_bgm"][(n % 12) as usize].as_u64()?;
        let bgm = self.j["bgm_of_chr"][chr as usize].as_u64()?;
        let stem = self.j["bgm"][bgm as usize].as_str()?;
        Some(Track { gain: MUSIC_LEVEL, ..Track::plain(&self.dir.join(format!("music/{stem}.flac")), true) })
    }
}

/// The announcer's file (ROM_00.BIN index, sound/sys/) when the round shows message [64E4F3] (0x2D52B4.., 0x2D5430:
/// K.O., time over, double K.O., the perfect ones) or [64E4F1] (0x270238: GET READY, FIGHT; 0x269564: WINNER).
fn announced(e4f1: u8, e4f3: u8, was: (u8, u8)) -> Option<u32> {
    let by_e4f3 = match e4f3 {
        5 => Some(0x507),
        7 => Some(0x508),
        0xC => Some(0x500),
        0xE => Some(0x505),
        0xF => Some(0x506),
        _ => None,
    };
    let by_e4f1 = match e4f1 {
        4 => Some(0x50B),
        8 => Some(0x509),
        _ => None,
    };
    by_e4f3.filter(|_| e4f3 != was.1).or(by_e4f1.filter(|_| e4f1 != was.0))
}

/// A match: the fight and what draws it.
pub struct Bout {
    d: [Fighter; 2],
    c: Common,
    /// The stage's grounds by [64E313] (its tiers).
    grounds: Vec<Ground>,
    pub f: Fight,
    before: [u16; 2],
    chars: [Character; 2],
    /// The costumes' chains (cords, ponytails, ...), moved each frame as 0x22B538 does (None until the first).
    chains: [doa2::chains::Chains; 2],
    chains_on: bool,
    /// The costumes' cloths (skirts, coat tails, Tengu's fan), moved with the chains, and the body parts they are in.
    cloths: [(doa2::cloth::Cloths, Vec<usize>); 2],
    bodies: [Vec<(bool, SkinnedModel, Vec<u32>)>; 2],
    /// The costumes' face and hand targets (`<id>.face.json`; none in packs before them), the parts they move and the
    /// weights and hands they were last drawn with.
    faces: [(doa2::face::Targets, Vec<usize>); 2],
    faces_shown: [Option<([[f32; 24]; 2], [doa2::face::Hand; 2], f32)>; 2],
    scenery: crate::front::Scenery,
    lower_hall: Option<crate::front::Scenery>,
    /// stage 9's clock [6530E8] before the frame (kumite_game::dead_or_alive::doa2::stage::Nine::of)
    clock: i32,
    /// stage 9's intro tables (its data file's; None: drawn without the intro)
    intro: Option<doa2::stage::Intro>,
    /// Unpaused game ticks for stage 14's flip-books and stage 5's fans.
    drawn: u32,
    notice_tick: u32,
    /// stage 10's curtain lights 0x682FE0 (1 lit; kumite_game::dead_or_alive::doa2::stage::ten_lights)
    lit: [u8; 9],
    /// stage 37's gates' height (None: before the stage's load)
    // shortcut: kept from the match's first round (the game's load sets it each round, 0 once a round is won: it has sunk by then)
    gate: Option<f32>,
    /// stage 19's fences' fade [gp+0x8E0] and the round it was loaded in (0x335198: each round)
    // shortcut: [gp+0x8FB] taken as [64E4DF] 0 (0x339F38's [64E4DA] case not kept)
    fade19: Option<(u8, u8)>,
    fences: Vec<(u32, doa2::vmath::Mat, f32)>,
    /// stage 38's draw tables (the stage's "storm")
    storm: doa2::stage::StormTables,
    /// stage 38's bolts before the frame (kumite_game::dead_or_alive::doa2::stage::thirty_eight)
    bolts: [(u16, i32); 6],
    /// the fighters' lights' task (kumite_game::dead_or_alive::doa2::light) and the stage's and the fighters' lights after the last frame
    light: doa2::light::Director,
    lights: Option<[doa2::light::Lights; 2]>,
    /// the costumes' shadow chunks, [652D94] (the shadows' level) and the last frame's way and darkness (kumite_game::dead_or_alive::doa2::shadow)
    shadows: [crate::front::Shadows; 2],
    shadow_level: u16,
    shade: Option<([f32; 4], u8)>,
    pub names: [&'static str; 2],
    sounds: Option<Sounds>,
    /// [64E4F1] / [64E4F3] the frame before (the announcer speaks on a change)
    said: (u8, u8),
    /// the HUD task (its last frame's sprites) and their pictures (None: the pack has no hud/)
    hud: doa2::hud::Hud,
    art: Option<crate::hud::Hud>,
}

impl Bout {
    pub fn load(r: &Renderer, root: &Path, ch: &Choices, pick: Pick, seed: u32, cpu: [bool; 2]) -> Result<Bout> {
        let json = |name: &str| -> Result<Value> { serde_json::from_slice(&kumite_fs::read(&root.join(name))?).with_context(|| format!("{name}: not JSON")) };
        let index = json("motion/index.json")?;
        let mot = |name: &str| -> Result<doa2::mot::Mot> {
            let file = index[name].as_str().with_context(|| format!("motion/index.json: no {name}"))?;
            Ok(doa2::mot::Mot(kumite_fs::read(&root.join("motion").join(file))?))
        };
        let who = pick.fighter.map(|k| ROSTER.get(k).copied().unwrap_or(ROSTER[0]));
        let fighter = |k: usize| -> Result<Fighter> {
            let mut d = Fighter::from_json(&json(&format!("gameplay/{}.json", who[k].0))?).with_context(|| format!("gameplay/{}.json: not a fighter's", who[k].0))?;
            d.mot = mot(who[k].0)?;
            Ok(d)
        };
        let mut d = [fighter(0)?, fighter(1)?];
        let mut c = Common::from_json(&json("gameplay/common.json")?).context("gameplay/common.json: not the common tables")?;
        c.mot = mot("common")?;
        c.camera.bytes = kumite_fs::read(&root.join("gameplay/camera.bin"))?;
        let stage = ch.stages.get(pick.stage).context("no such stage")?;
        let index = json("stage_data/index.json")?;
        let st = &index[stage.as_str()];
        let data = kumite_fs::read(&root.join("stage_data").join(st["file"].as_str().with_context(|| format!("stage_data: no {stage}"))?))?;
        let mut grounds: Vec<Ground> = st["ground"].as_array().into_iter().flatten().filter_map(|g| Ground::new(g, &data)).collect();
        anyhow::ensure!(!grounds.is_empty(), "stage_data: {stage} has no ground");
        let number: u8 = stage.trim_start_matches("stage").parse().with_context(|| format!("{stage}: not a stage number"))?;
        let folder = |k: usize| ch.folders.get(pick.fighter[k]).and_then(|f| f.get(usize::from(pick.costume[k]))).cloned().unwrap_or_default();
        let ids = [folder(0), folder(1)];
        let setup = doa2::setup(root, [&ids[0], &ids[1]], stage)?;
        let m = doa2::round::Match { chr: who.map(|w| w.2), costume: pick.costume, stage: number, seed, blink: [54, 120], cpu };
        let f = doa2::round::start(&m, &c, &grounds[0]);
        let chars = [Character::load(&setup.fighters[0])?, Character::load(&setup.fighters[1])?];
        let chains = setup.fighters.each_ref().map(|f| crate::front::chains_of(f));
        let bodies = [crate::front::body(r, &chars[0]), crate::front::body(r, &chars[1])];
        let faces = [0, 1].map(|k| crate::front::face_of(&setup.fighters[k], &bodies[k]));
        let cloths = [0, 1].map(|k| crate::front::cloths_of(&setup.fighters[k], &bodies[k]));
        let shadows = setup.fighters.each_ref().map(|f| crate::front::shadows_of(f));
        (d[0].chest, d[1].chest) = (faces[0].0.chest, faces[1].0.chest);
        let scenery = crate::front::stage(r, &Stage::load(&setup.stage)?, &doa2::stage::walls(&st["walls"]), number);
        // The lower arena isn't a separate VERSUS choice. Older packs
        // without a complete second map still support the upper floor.
        let lower_hall = if number == 12 && grounds.len() == 4 {
            let lower = &index["stage13"];
            let load = || -> Option<_> {
                let map = kumite_fs::read(&root.join("stage_data").join(lower["file"].as_str()?)).ok()?;
                let tiers: Vec<_> = lower["ground"].as_array()?.iter().map(|g| Ground::new(g, &map)).collect::<Option<_>>()?;
                if tiers.len() != 4 {
                    return None;
                }
                let stage = Stage::load(&root.join("models/stage/stage13.glb")).ok()?;
                Some((tiers, crate::front::stage(r, &stage, &doa2::stage::walls(&lower["walls"]), 13)))
            };
            load().map(|(tiers, stage)| {
                grounds.extend(tiers);
                stage
            })
        } else {
            None
        };
        let clock = f.x30e8;
        let storm = doa2::stage::StormTables::from_json(&st["storm"]).unwrap_or_default();
        let art = crate::hud::Hud::load(root, who.map(|w| w.2));
        if art.is_none() {
            kumite_sdk::log("hud/index.json: missing or not the HUD's (convert the game again): no HUD");
        }
        Ok(Bout {
            d,
            c,
            grounds,
            f,
            before: [0; 2],
            chars,
            chains,
            chains_on: false,
            cloths,
            shadows,
            shadow_level: 0xFF,
            shade: None,
            bodies,
            faces,
            faces_shown: [None; 2],
            scenery,
            lower_hall,
            clock,
            intro: if number == 9 { doa2::stage::Intro::new(&data) } else { None },
            drawn: 0,
            notice_tick: 0,
            lit: [1; 9],
            gate: None,
            fade19: None,
            fences: Vec::new(),
            storm,
            bolts: Default::default(),
            light: Default::default(),
            lights: None,
            names: who.map(|w| w.3),
            sounds: Sounds::load(root),
            said: (0xFF, 0xFF),
            hud: doa2::hud::Hud { widths: art.as_ref().map(|a| a.widths()).unwrap_or_default(), ..Default::default() },
            art,
        })
    }

    /// One frame from both sides' PS2 pad bits.
    pub fn step(&mut self, held: [u16; 2]) {
        let pads = [0, 1].map(|p| doa2::input::Pad::from_pad(held[p], self.before[p]));
        self.before = held;
        (self.clock, self.bolts) = (self.f.x30e8, self.f.s38.bolts);
        doa2::frame(&mut self.f, [&self.d[0], &self.d[1]], &self.c, &self.grounds, pads, Some(&mut self.hud));
        // A redraw can present the same tick twice or skip one entirely.
        if self.f.e452 == 0 {
            self.drawn = self.drawn.wrapping_add(1);
        }
        match self.f.e2e0 {
            10 => doa2::stage::ten_lights(&mut self.lit, &self.f),
            37 => self.gate = Some(doa2::stage::thirty_seven_gate(self.gate, &self.f)),
            19 => {
                let (f, s) = (&self.f, &self.f.s19);
                let zone = |p: [f32; 3]| doa2::camera::zone19(f.e313, p[0], p[2]);
                let x8e0 = self.fade19.filter(|d| d.0 == f.e4ce).map_or(0, |d| d.1);
                let t = doa2::stage::Nineteen {
                    eye: f.cam.e480,
                    yaw: f.cam.e46c,
                    zone: s.zone[0],
                    zones: [zone(f.sides[0].pos), zone(f.sides[1].pos)],
                    e4e1: f.e4e1,
                    e32d: f.e32d,
                    // ([64E337] is not kept: 0 in a fight)
                    e337: 0,
                    x8e0,
                    x8fb: u8::from(f.e4df == 0),
                    x8fc: s.pieces.x8fc,
                    x8fd: s.pieces.x8fd,
                    obj: s.obj,
                };
                let (draws, fading) = doa2::stage::nineteen(&t);
                // 0x338470: the fences' fade counts to 40 while [gp+0x8E1], else back to 0
                self.fences = draws;
                if f.e452 == 0 {
                    self.fade19 = Some((f.e4ce, if fading { (x8e0 + 1).min(40) } else { x8e0.saturating_sub(1) }));
                }
            }
            _ => {}
        }
        if self.f.e2e0 == 36 && self.f.e452 == 0 {
            self.notice_tick = self.notice_tick.wrapping_add(1);
        }
        self.lights = self.c.light.as_ref().map(|t| [doa2::light::stage(t, &self.f), self.light.frame(t, &self.f)]);
        self.shade = self.c.light.as_ref().and_then(|t| doa2::shadow::light(&self.f, &doa2::light::records(t, &self.f)[1], &mut self.shadow_level));
        // (the ground the fight is on after the frame, as kumite_game::dead_or_alive::doa2::frame takes it)
        let g = &self.grounds[doa2::ground_index(&self.f, &self.grounds)];
        // shortcut: the chains reset once, at the match's first frame; upgrade: where the game resets them (rounds?)
        // (0x234EE0: a side off the stage, +0x53 0 (the other's intro turn, the loser in the win pose), is neither
        // drawn nor its chains stepped)
        for (p, c) in self.chains.iter_mut().enumerate().filter(|(p, _)| self.f.sides[*p].b53 != 0) {
            let bones = &self.f.sides[p].sk.bones;
            let inv: Vec<_> = bones.iter().take(15).map(doa2::vmath::Mat::rigid_inverse).collect();
            if self.chains_on {
                c.step(bones, &inv, g);
            } else {
                c.reset(bones, &inv, g);
            }
            let cl = &mut self.cloths[p].0;
            let body = doa2::cloth::Body { bones, inv: &inv, held: cl.held(bones) };
            cl.frame(!self.chains_on, &body, g, &self.f.sides[p]);
        }
        self.chains_on = true;
    }

    /// What the last frame made heard: both sides' sounds queued (0x29CA40, at most 4 each), the announcer.
    pub fn heard(&mut self) -> Vec<Sound> {
        let Some(s) = &self.sounds else { return Vec::new() };
        let chr = [self.f.sides[0].chr, self.f.sides[1].chr];
        let mut v: Vec<Sound> = self.f.sides.iter().flat_map(|d| d.sc.sounds.iter().take(d.sc.sn as usize).flat_map(|&id| s.of(id, chr))).collect();
        v.extend(announced(self.f.e4f1, self.f.e4f3, self.said).and_then(|i| s.file(i)));
        self.said = (self.f.e4f1, self.f.e4f3);
        v
    }

    /// The music of this match, the `n`th of the session.
    pub fn music(&self, n: u32) -> Option<Track> {
        self.sounds.as_ref()?.music(n)
    }

    /// The match is over: its end's menu (0x26E6B8) is up.
    pub fn over(&self) -> bool {
        matches!(self.f.win.0, 6 | 7)
    }

    /// FNV-1a of the fight's state (its Debug text: every field; the replay ring's is empty).
    pub fn hash(&self) -> u64 {
        format!("{:?}", self.f).bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3))
    }

    pub fn draw(&mut self, r: &mut Renderer) -> Result<()> {
        for k in 0..2 {
            // (the game's bone matrices are row vectors: their rows are glam's columns)
            let bones = &self.f.sides[k].sk.bones;
            let mut nodes: Vec<Mat4> = (0..self.chars[k].nodes.len()).map(|b| bones.get(b).map_or(Mat4::IDENTITY, |m| Mat4::from_cols_slice(&m.0.concat()))).collect();
            let inv: Vec<_> = bones.iter().take(15).map(doa2::vmath::Mat::rigid_inverse).collect();
            for (j, m) in self.chains[k].joints(bones, &inv) {
                if let Some(n) = nodes.get_mut(j) {
                    *n = Mat4::from_cols_slice(&m.0.concat());
                }
            }
            let skin = self.chars[k].skin_matrices(&nodes, Mat4::IDENTITY);
            for (_, m, _) in &self.bodies[k] {
                r.update_bones(m, &skin);
            }
            // the face's, hands' and chest's vertices moved by their weights and poses when they change (0x238D70: the
            // channel's +0x130; the hands' +0x44); the cloths' each frame
            let hands = self.f.hands[k].map(|h| h.shown());
            let shown = Some((self.f.faces[k].map(|m| m.weights), hands, self.f.chests[k].out));
            let (cl, parts) = &self.cloths[k];
            if shown != self.faces_shown[k] || !parts.is_empty() {
                self.faces_shown[k] = shown;
                let placed = crate::front::cloth_places(cl, &self.chars[k], &skin);
                crate::front::face(r, &self.chars[k], &self.bodies[k], &self.faces[k], &self.f.faces[k], &hands, self.f.chests[k].out, (&placed, parts));
            }
        }
        let cam = &self.f.cam;
        let mut camera = Camera::new(Vec3::from(cam.e480), Vec3::from(cam.e490), cam.e4a0.to_radians());
        // (the game's frame starts with a black 640x448 sprite: behind the stage is black)
        camera.background = Some([0, 0, 0]);
        // (the GS modulates, fogs and blends the VU1's byte colours: the frame's bytes)
        camera.gamma = true;
        camera.clip = Some(doa2::stage::CLIP);
        camera.strips_depth = true;
        camera.light = self.lights.as_ref().map(|l| crate::front::fighter_light(&l[0]));
        if let Some([stage, own]) = &self.lights {
            for b in &self.bodies {
                crate::front::own_lights(r, b, stage, own);
            }
        }
        if let Some(t) = &self.c.light {
            crate::front::set_fog(&mut camera, t, &self.f);
        }
        match self.f.e2e0 {
            9 => {
                let mut draws = doa2::stage::nine(&doa2::stage::Nine::of(&self.f, self.clock), self.intro.as_ref());
                let mut tints = vec![[1.0; 4]; draws.len()];
                if let Some((c, m, t)) = doa2::stage::flare(self.f.x30e8, &self.f.cam) {
                    draws.push((c, m));
                    tints.push(t);
                }
                self.scenery.place_faded(r, &draws, &tints);
            }
            2 => {
                // shortcut: the flares' random numbers from the frame's last state, not those 0x317758 took mid-frame (the
                // fight keeps no copy: camera::stage_task only takes them); upgrade if their flicker must match
                let mut g = doa2::commands::Fight { rng: self.f.rng, ..Default::default() };
                let rand: [f32; 24] = std::array::from_fn(|_| g.rng_f());
                let draws = doa2::stage::two(&self.f.cam, (self.f.e4df != 0).then_some(&rand));
                let tints: Vec<[f32; 4]> = draws.iter().map(|d| [1.0, 1.0, 1.0, d.2]).collect();
                let draws: Vec<_> = draws.into_iter().map(|(c, m, _)| (c, m)).collect();
                self.scenery.place_faded(r, &draws, &tints);
            }
            14 => self.scenery.place(r, &doa2::stage::fourteen(self.drawn)),
            20 => self.scenery.place(r, &doa2::stage::twenty(&self.f.cam)),
            24 => {
                let draws = doa2::stage::twenty_four(&self.f.cam);
                let tints: Vec<[f32; 4]> = draws.iter().map(|d| [1.0, 1.0, 1.0, d.2]).collect();
                let draws: Vec<_> = draws.into_iter().map(|(c, m, _)| (c, m)).collect();
                self.scenery.place_faded(r, &draws, &tints);
            }
            // shortcut: the flip-book's counter and the blades' turns start at 0 (the stage's load sets them by rand)
            5 => {
                let spin = [(self.drawn << 9) as i32; 5];
                let five = doa2::stage::Five { flip: self.drawn, s5: self.f.s5, spin, yaw: self.f.cam.e46c, eye: cam.e480 };
                self.scenery.place(r, &doa2::stage::five(&five));
            }
            10 => {
                let t = doa2::stage::Ten { eye: cam.e480, yaw: cam.e46c as u16, fighters: [self.f.sides[0].pos, self.f.sides[1].pos], lit: self.lit };
                let (draws, fades) = (doa2::stage::ten(&t), doa2::stage::ten_fades(&t));
                let tints: Vec<[f32; 4]> = draws.iter().map(|d| [1.0, 1.0, 1.0, fades.iter().find(|f| f.0 == d.0).map_or(1.0, |f| f.1)]).collect();
                self.scenery.place_faded(r, &draws, &tints);
            }
            18 => self.scenery.place(r, &doa2::stage::eighteen(self.drawn, self.f.cam.e46c)),
            37 => {
                let gate = self.gate.unwrap_or_else(|| doa2::stage::thirty_seven_gate(None, &self.f));
                let s = &self.f.s37;
                let draws = doa2::stage::thirty_seven(&doa2::stage::ThirtySeven { eye: cam.e480, to: cam.e490, gate, glow: s.glow, flicker: s.flicker });
                // (0x35D908: chunk 51 by 0x2A9BC8 at the flicker's alpha)
                let tints: Vec<[f32; 4]> = draws.iter().map(|d| [1.0, 1.0, 1.0, if d.0 == 51 { s.flicker } else { 1.0 }]).collect();
                self.scenery.place_faded(r, &draws, &tints);
            }
            19 => {
                let draws = &self.fences;
                let tints: Vec<[f32; 4]> = draws.iter().map(|d| [1.0, 1.0, 1.0, d.2]).collect();
                let draws: Vec<_> = draws.iter().map(|&(c, m, _)| (c, m)).collect();
                self.scenery.place_faded(r, &draws, &tints);
            }
            36 => {
                let door = self.f.cage.map_or(0.0, doa2::stage::Cage::pose);
                self.scenery.notice(r, self.names, self.notice_tick, None);
                self.scenery.place_cage(r, &doa2::stage::ThirtySix { eye: cam.e480, to: cam.e490, yaw: cam.e46c, door });
            }
            38 | 44 => {
                let g = &self.grounds[doa2::ground_index(&self.f, &self.grounds)];
                self.scenery.place_rig(r, &self.storm, &self.f, &self.bolts, g);
            }
            _ => {}
        }
        let (stage, n) = (self.f.e2e0, self.drawn.wrapping_sub(1));
        let scenery = if stage == 13 { self.lower_hall.as_mut().unwrap_or(&mut self.scenery) } else { &mut self.scenery };
        if stage == 13 {
            scenery.place(r, &doa2::stage::thirteen(cam.e480));
        }
        scenery.flip(|c| doa2::stage::flips(stage, n, c));
        let statics = scenery.shown(r, cam.e480);
        // 0x23ECB0: the drawn sides' shadows (shortcut: [64F2C0 + p] / [64F2C8 + 4p], a side faded under 0.1, not ported)
        let g = &self.grounds[doa2::ground_index(&self.f, &self.grounds)];
        let chunks = self.shade.map_or_else(Vec::new, |(way, d)| {
            (0..2)
                .filter(|&p| self.f.sides[p].b53 != 0)
                .flat_map(|p| doa2::shadow::places(&self.f.sides[p].sk.bones, way, g, self.f.e2e0).map(|at| crate::front::shadow_chunks(&self.shadows[p], &at, d)).unwrap_or_default())
                .collect()
        });
        r.set_shadow_volumes(chunks);
        // both fighters' opaque parts before any blended one
        let on = |p: &usize| self.f.sides[*p].b53 != 0;
        let mut models: Vec<&(bool, SkinnedModel, Vec<u32>)> = self.bodies.iter().enumerate().filter(|(p, _)| on(p)).flat_map(|(_, b)| b).collect();
        models.sort_by_key(|m| m.0);
        let models: Vec<&SkinnedModel> = models.into_iter().map(|m| &m.1).collect();
        r.render_with(&camera, &[], &statics, &models, None, &[], None)?;
        Ok(())
    }

    /// The HUD (crate::hud).
    pub fn hud(&mut self, painter: &Painter) {
        if let Some(a) = self.art.as_mut() {
            a.draw(painter, &self.hud.sprites);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossover_changes_only_the_music_gain() {
        let sounds = Sounds { dir: "audio".into(), j: serde_json::json!({"vs_bgm": [0], "bgm_of_chr": [0], "bgm": ["theme"]}) };
        let mut cross = sounds.crossover_music().unwrap();
        let original = sounds.music(0).unwrap();
        assert!((0.55 * cross.gain - 0.38).abs() < 1e-6);
        assert!((0.55 * original.gain - 0.92).abs() < 1e-6);
        cross.gain = original.gain;
        assert_eq!(cross, original);
    }

    #[test]
    fn the_pad_bits_are_the_ps2_drivers() {
        // left + up, square (FREE) + circle (K)
        let p = kumite_sim::input::Pad { left: true, up: true, buttons: 1 | 8, ..Default::default() };
        assert_eq!(ps2_pad(p), 0x8000 | 0x1000 | 0x80 | 0x20);
        assert_eq!(button::SHOULDERS.map(ps2), [4, 1, 8, 2]);
    }
}
