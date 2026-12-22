//! The select (P1: up / down a row, left / right its choice, START or a button: fight; Back: the launcher) and the
//! fight (Back: the select). The MODE row: PLAY (P2 the CPU), VERSUS (P2 a player; `--vs` starts there) or WATCH (both
//! the CPU). A command line that ends (`--frames`, `--shot`) without pads (`--pads`) plays matches one after another:
//! `--p1 kas00 --p2 aya00 --stage stage09` the first, `--stage stage09,stage10` the stages in turn, each next one other
//! fighters, costumes and stage; `--seed S` the first one's random seed, `--hash-log N` the fight's hash every N
//! frames, `--pad1 SCRIPT` P1 a player with that pad script ("f*30,n*5,1"; buttons 1 FREE, 2 P, 3 F+P, 4 K).
use crate::bout::{ps2, Bout, Choices, Pick, ROSTER};
use crate::gpu::{Camera, Renderer};
use anyhow::Result;
use glam::Vec3;
use kumite_sdk::ui::{pos2, Align2, Color32, FontId, Painter};
use kumite_sdk::{Input, Key};
use std::path::{Path, PathBuf};

const VERSUS: usize = 1;
const WATCH: usize = 2;

/// The matches a command line asks for.
struct Run {
    /// The stages in turn; none: each next one 7 on.
    stages: Vec<usize>,
    seed: u32,
    pad1: Option<Vec<kumite_sim::input::Pad>>,
    hash_every: Option<u32>,
    step: u32,
    /// The ticks since the match's end: the next comes after a second.
    after: u32,
}

pub struct Play {
    root: PathBuf,
    choices: Choices,
    pick: Pick,
    /// The select's row (P1 fighter, P1 costume, P2 fighter, P2 costume, stage, mode).
    row: usize,
    mode: usize,
    bout: Option<Bout>,
    /// Ticks since the start (the match's seed: how long the select took, as the game's is).
    ticks: u32,
    /// The VS matches started (the music's rotation).
    matches: u32,
    message: Option<String>,
    run: Option<Run>,
}

fn turn(v: usize, n: usize, by: isize) -> usize {
    (v as isize + by).rem_euclid(n.max(1) as isize) as usize
}

impl Play {
    pub fn new(root: &Path, args: &[String]) -> Result<Self> {
        let choices = Choices::of(root)?;
        let has = |name: &str| args.iter().any(|a| a == name);
        let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
        let mut pick = Pick { fighter: [0, 1], costume: [0, 0], stage: 9 % choices.stages.len() };
        let mut run = None;
        if (has("--frames") || has("--shot")) && !has("--pads") {
            // (`--p1 zac01`: the costume drawn from that folder)
            for (k, side) in ["--p1", "--p2"].into_iter().enumerate() {
                if let Some((fighter, costume)) = arg(side).and_then(|id| choices.costume(id)) {
                    (pick.fighter[k], pick.costume[k]) = (fighter, costume);
                }
            }
            let stages: Vec<usize> = arg("--stage").map(|s| s.split(',').filter_map(|s| choices.stages.iter().position(|x| x == s)).collect()).unwrap_or_default();
            pick.stage = stages.first().copied().unwrap_or(0);
            run = Some(Run {
                stages,
                seed: arg("--seed").and_then(|s| s.parse().ok()).unwrap_or(0xE3FB_C9E7),
                pad1: arg("--pad1").map(|s| kumite_game::tekken::parse_script(s)).transpose()?,
                hash_every: arg("--hash-log").and_then(|n| n.parse().ok()).filter(|n| *n > 0),
                step: 0,
                after: 0,
            });
        }
        Ok(Self { root: root.to_path_buf(), choices, pick, row: 0, mode: usize::from(has("--vs")), bout: None, ticks: 0, matches: 0, message: None, run })
    }

    fn fight(&mut self, r: &Renderer) {
        let (seed, cpu) = match &self.run {
            Some(run) => (run.seed.wrapping_add(self.matches), [run.pad1.is_none(), true]),
            None => (self.ticks.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F), [self.mode == WATCH, self.mode != VERSUS]),
        };
        match Bout::load(r, &self.root, &self.choices, self.pick, seed, cpu) {
            Ok(b) => {
                kumite_sdk::log(&format!("DOA2 match {}: {} vs {} on {}", self.matches + 1, b.names[0], b.names[1], self.choices.stages[self.pick.stage]));
                crate::bout::play_music(b.music(self.matches).as_ref());
                kumite_sdk::share_keyboard(self.mode == VERSUS);
                kumite_sdk::release_keys();
                self.matches += 1;
                (self.bout, self.message) = (Some(b), None);
            }
            Err(e) => self.message = Some(format!("The fight did not start: {e:#}")),
        }
    }

    fn leave(&mut self) {
        self.bout = None;
        crate::bout::play_music(None);
        kumite_sdk::share_keyboard(false);
        kumite_sdk::release_keys();
    }

    /// True: fight.
    fn menu(&mut self, key: Key) -> bool {
        match key {
            Key::Up => self.row = turn(self.row, 6, -1),
            Key::Down => self.row = turn(self.row, 6, 1),
            Key::Left | Key::Right => {
                let by = if key == Key::Left { -1 } else { 1 };
                let side = usize::from(matches!(self.row, 2 | 3));
                match self.row {
                    0 | 2 => {
                        self.pick.fighter[side] = turn(self.pick.fighter[side], ROSTER.len(), by);
                        self.pick.costume[side] = self.choices.costumes[self.pick.fighter[side]].first().copied().unwrap_or(0);
                    }
                    1 | 3 => {
                        let have = &self.choices.costumes[self.pick.fighter[side]];
                        let at = have.iter().position(|&c| c == self.pick.costume[side]).unwrap_or(0);
                        self.pick.costume[side] = have.get(turn(at, have.len(), by)).copied().unwrap_or(0);
                    }
                    4 => self.pick.stage = turn(self.pick.stage, self.choices.stages.len(), by),
                    _ => self.mode = turn(self.mode, 3, by),
                }
            }
            Key::Start | Key::Button(_) => return true,
            Key::Back => kumite_sdk::exit(""),
        }
        false
    }

    pub fn tick(&mut self, r: &Renderer, input: &Input) -> Result<()> {
        self.ticks = self.ticks.wrapping_add(1);
        if self.run.is_some() {
            return self.run_on(r);
        }
        if self.bout.is_some() {
            if input.keys.iter().any(|(_, key)| *key == Key::Back) {
                self.leave();
                return Ok(());
            }
        } else {
            if input.keys.iter().any(|(_, key)| self.menu(*key)) {
                self.fight(r);
            }
            return Ok(());
        }
        // (the CPU's side: no pad, as in ee's traces)
        let pads = [if self.mode == WATCH { 0 } else { ps2(input.pads[0]) }, if self.mode == VERSUS { ps2(input.pads[1]) } else { 0 }];
        if let Some(b) = &mut self.bout {
            b.step(pads);
            b.heard().iter().for_each(crate::bout::play_sound);
            if b.over() {
                self.leave();
            }
        }
        Ok(())
    }

    fn run_on(&mut self, r: &Renderer) -> Result<()> {
        if self.bout.is_none() {
            self.fight(r);
        }
        if let Some(why) = self.message.take() {
            anyhow::bail!(why);
        }
        let (Some(run), Some(b)) = (&mut self.run, &mut self.bout) else { return Ok(()) };
        b.step([run.pad1.as_ref().and_then(|p| p.get(run.step as usize)).map_or(0, |p| crate::bout::ps2_pad(*p)), 0]);
        b.heard().iter().for_each(crate::bout::play_sound);
        run.step += 1;
        if run.hash_every.is_some_and(|n| run.step.is_multiple_of(n)) {
            kumite_sdk::log(&format!("HASH {} {:016x}", run.step, b.hash()));
        }
        run.after += u32::from(b.over());
        if run.after == 60 {
            // the next match: other fighters, costumes, stage
            run.after = 0;
            self.bout = None;
            let (n, pick) = (self.matches as usize, &mut self.pick);
            pick.fighter = [(pick.fighter[0] + 3) % ROSTER.len(), (pick.fighter[1] + 5) % ROSTER.len()];
            for k in 0..2 {
                let have = &self.choices.costumes[pick.fighter[k]];
                pick.costume[k] = have.get(n % have.len().max(1)).copied().unwrap_or(0);
            }
            pick.stage = if run.stages.is_empty() { (pick.stage + 7) % self.choices.stages.len() } else { run.stages[n % run.stages.len()] };
        }
        Ok(())
    }

    pub fn draw(&mut self, r: &mut Renderer, size: [f32; 2]) -> Result<()> {
        let painter = Painter::new(size);
        match &mut self.bout {
            Some(b) => {
                b.draw(r)?;
                b.hud(&painter);
            }
            None => {
                r.render_with(&Camera::new(Vec3::ZERO, Vec3::Z, 1.0), &[], &[], &[], None, &[], None)?;
                self.select(&painter);
            }
        }
        painter.show();
        Ok(())
    }

    fn select(&self, p: &Painter) {
        let rect = p.screen;
        p.rect_filled(rect, 0.0, Color32::from_rgb(12, 10, 16));
        let u = rect.height() / 720.0;
        let font = |s: f32| FontId::proportional(s * u);
        let c = rect.center().x;
        p.text(pos2(c, 70.0 * u), Align2::CENTER_CENTER, "DEAD OR ALIVE 2 HARDCORE (ALPHA)", font(40.0), Color32::from_rgb(242, 193, 78));
        let p2 = if self.mode == VERSUS { "P2" } else { "P2 (CPU)" };
        let p1 = if self.mode == WATCH { "P1 (CPU)" } else { "P1" };
        let rows = [
            (p1, ROSTER[self.pick.fighter[0]].3.to_string()),
            ("P1 COSTUME", (self.pick.costume[0] + 1).to_string()),
            (p2, ROSTER[self.pick.fighter[1]].3.to_string()),
            ("P2 COSTUME", (self.pick.costume[1] + 1).to_string()),
            ("STAGE", self.choices.stages.get(self.pick.stage).map_or(String::new(), |s| s.to_uppercase())),
            ("MODE", ["PLAY", "VERSUS", "WATCH"][self.mode].to_string()),
        ];
        let dim = Color32::from_rgb(150, 146, 140);
        for (k, (label, value)) in rows.iter().enumerate() {
            let y = (180.0 + 70.0 * k as f32) * u;
            let colour = if k == self.row { Color32::WHITE } else { dim };
            p.text(pos2(c - 40.0 * u, y), Align2::RIGHT_CENTER, *label, font(30.0), colour);
            let v = if k == self.row { format!("<  {value}  >") } else { value.clone() };
            p.text(pos2(c + 40.0 * u, y), Align2::LEFT_CENTER, v, font(30.0), colour);
        }
        let help = if kumite_sdk::preferences().touch {
            "UP / DOWN   ROW     LEFT / RIGHT   CHANGE     START   FIGHT"
        } else {
            "UP / DOWN: row   LEFT / RIGHT: change   START or a button: FIGHT   ESC: back"
        };
        p.text(pos2(c, rect.bottom() - 60.0 * u), Align2::CENTER_CENTER, help, font(20.0), dim);
        if let Some(m) = &self.message {
            p.text(pos2(c, rect.bottom() - 110.0 * u), Align2::CENTER_CENTER, m, font(20.0), Color32::from_rgb(255, 107, 107));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_turn_through_what_the_pak_has() {
        let choices = Choices { costumes: (0..ROSTER.len()).map(|_| vec![0, 3]).collect(), folders: vec![], stages: vec!["stage05".into(), "stage09".into()] };
        let mut p = Play { root: PathBuf::new(), choices, pick: Pick::default(), row: 0, mode: 0, bout: None, ticks: 0, matches: 0, message: None, run: None };
        assert!(!p.menu(Key::Left) && p.pick.fighter == [ROSTER.len() - 1, 0]);
        let _ = p.menu(Key::Down) || p.menu(Key::Right);
        assert_eq!(p.pick.costume, [3, 0]);
        let _ = p.menu(Key::Up) || p.menu(Key::Right);
        assert_eq!((p.pick.fighter[0], p.pick.costume[0]), (0, 0), "another fighter wears the first costume");
        let _ = p.menu(Key::Up) || p.menu(Key::Left);
        assert_eq!((p.row, p.mode), (5, WATCH));
        assert!(p.menu(Key::Start));
    }
}
