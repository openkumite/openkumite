//! Free Training's native settings and pause navigation. Window/text data comes
//! from the converter; no executable code or PS2 state is used by the runtime.
use crate::fight::{Buttons, Fight, Setup, State};
use glam::Vec3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Closed,
    Root,
    Cpu,
    Counter,
    Speed,
    Position,
    Ring,
    CharacterSelect,
    MainMenu,
}

impl Page {
    pub fn key(self) -> &'static str {
        match self {
            Self::Closed | Self::Root => "root",
            Self::Cpu => "cpu",
            Self::Counter => "counter",
            Self::Speed => "speed",
            Self::Position => "position",
            Self::Ring => "ring",
            Self::CharacterSelect => "character_select",
            Self::MainMenu => "main_menu",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Input {
    Start,
    Back,
    Confirm,
    Vertical(i32),
    Horizontal(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Ring(usize),
    Position(usize),
    CharacterSelect,
    MainMenu,
}

#[derive(Clone, Debug, Default)]
pub struct Training {
    pub page: Page,
    pub selected: usize,
    pub root_selected: usize,
    pub state: usize,
    pub reaction: usize,
    pub counter: usize,
    pub speed: usize,
    pub ring: usize,
    cpu_selected: usize,
    slow_phase: bool,
    jump_steps: Vec<(u32, u32)>,
    evade_steps: Vec<(u32, u32)>,
    sequence: Vec<(u32, u32)>,
    sequence_at: usize,
    sequence_left: u32,
    evaded_attack: Option<u64>,
    counters: Option<std::sync::Arc<CounterCommands>>,
    counter_pending: bool,
    counter_active: bool,
    counter_started: bool,
    counter_elapsed: u32,
    guard_remaining: Option<i32>,
    seed: u32,
    edge_positions: Option<[[f32; 3]; 2]>,
    saved_position: Option<Position>,
    pub can_save_position: bool,
}

#[derive(Clone, Debug)]
struct Position {
    places: [Vec3; 2],
    yaws: [f32; 2],
    camera: Option<crate::camera::Camera>,
}

type Sequence = Vec<(u32, u32)>;

#[derive(Clone, Debug)]
struct CounterCommands {
    attacks: Vec<Sequence>,
    punch: Sequence,
    low_punch: Sequence,
    throws: Vec<Sequence>,
    low_throws: Vec<Sequence>,
    mids: [Sequence; 2],
}

impl Training {
    pub fn load(ai: &serde_json::Value) -> anyhow::Result<Self> {
        let steps = |name: &str| -> anyhow::Result<Vec<(u32, u32)>> {
            let s = ai["objects"][name]["steps"].clone();
            let steps: Vec<(u32, u32)> = serde_json::from_value(s)?;
            anyhow::ensure!(!steps.is_empty() && steps.iter().all(|(_, n)| (1..=600).contains(n)), "invalid Training sequence {name}");
            Ok(steps)
        };
        Ok(Self { jump_steps: steps("CM_JUMP")?, evade_steps: steps("CM_YOKE_U")?, ..Default::default() })
    }

    /// entReversalMode's choices, including each character's two designated
    /// mid attacks and its throw/crouching-opponent fallback tables.
    pub fn load_counters(&mut self, ai: &serde_json::Value, character: usize) -> anyhow::Result<()> {
        use anyhow::Context;
        let objects = &ai["objects"];
        let sequence = |name: &str| -> anyhow::Result<Sequence> {
            let steps: Sequence = serde_json::from_value(objects[name]["steps"].clone()).with_context(|| format!("Training command {name}"))?;
            anyhow::ensure!(!steps.is_empty() && steps.iter().all(|(_, n)| (1..=600).contains(n)), "invalid Training command {name}");
            Ok(steps)
        };
        let entry = |name: &str| -> anyhow::Result<&str> { objects[name]["words"][character].as_str().context("missing character's Training counterattack table") };
        let table = |name: &str| -> anyhow::Result<Vec<Sequence>> {
            let rows = objects[entry(name)?]["words"].as_array().context("invalid Training counterattack table")?;
            let commands = rows.iter().take_while(|r| r.as_str() != Some("CM_no_act")).map(|r| sequence(r.as_str().context("invalid Training command name")?)).collect::<anyhow::Result<Vec<_>>>()?;
            anyhow::ensure!(!commands.is_empty(), "empty Training counterattack table");
            Ok(commands)
        };
        self.counters = Some(std::sync::Arc::new(CounterCommands {
            attacks: table("cpu_chara_nrm_tbl")?,
            punch: sequence(if character == 12 { "CM_BPK" } else { "CM_P" })?,
            low_punch: sequence("CM_DP")?,
            throws: table("ent_chara_nage_tbl")?,
            low_throws: table("ent_chara_sya_nage_tbl")?,
            mids: [sequence(entry("trn_cpu_mid_waza_fast_tbl")?)?, sequence(entry("trn_cpu_mid_waza_slow_tbl")?)?],
        }));
        self.seed = 1;
        Ok(())
    }

    pub fn active(&self) -> bool {
        self.page != Page::Closed
    }

    pub fn load_positions(&mut self, modes: &serde_json::Value) -> anyhow::Result<()> {
        let positions: [[f32; 3]; 2] = serde_json::from_value(modes["free_training"]["edge_positions"].clone())?;
        anyhow::ensure!(positions.iter().flatten().all(|v| v.is_finite() && v.abs() < 100.0), "invalid Training positions");
        self.edge_positions = Some(positions);
        Ok(())
    }

    pub fn refresh_position_state(&mut self, fight: &Fight) {
        self.can_save_position = fight.f.iter().all(|f| !f.air && matches!(f.state, State::Stand | State::Crouch | State::Walk | State::Guard));
    }

    pub fn clear_sequence(&mut self) {
        self.sequence.clear();
        self.sequence_at = 0;
        self.sequence_left = 0;
        self.evaded_attack = None;
        self.counter_pending = false;
        self.counter_active = false;
        self.counter_started = false;
        self.guard_remaining = None;
    }

    pub fn changed_ring(&mut self) {
        self.saved_position = None;
        self.clear_sequence();
    }

    /// frtrPositionSetting stores places, facing and camera, not an entire
    /// fight snapshot. Moving to a position always restarts both fighters.
    pub fn position(&mut self, command: usize, setup: &Setup, fight: &mut Fight, camera: &mut Option<crate::camera::Camera>) {
        self.refresh_position_state(fight);
        if command == 3 {
            if self.can_save_position {
                self.saved_position = Some(Position { places: [0, 1].map(|i| fight.f[i].pos), yaws: [0, 1].map(|i| fight.f[i].yaw), camera: camera.clone() });
            }
            return;
        }
        if command == 4 {
            if let Some(saved) = &self.saved_position {
                fight.reset_training_positions(setup, saved.places, saved.yaws);
                *camera = saved.camera.clone();
                self.clear_sequence();
            }
            return;
        }
        if command == 5 {
            self.saved_position = None;
        }
        let floor = setup.stage.floor_y;
        let places = if matches!(command, 1 | 2) {
            let Some(edge) = self.edge_positions else { return };
            // frtrPositionSetting changes the edge offset with the selected
            // training ring. The second preset mirrors and swaps the first.
            let offset = match self.ring {
                1 | 3 => -1.0,
                2 => -2.0,
                _ => 0.0,
            };
            let mut p = edge.map(|p| Vec3::new(p[0] + offset, floor, p[2]));
            if command == 2 {
                p = [p[1], p[0]].map(|p| Vec3::new(-p.x, p.y, p.z));
            }
            p
        } else if matches!(command, 0 | 5) {
            [Vec3::new(-1.0, floor, 0.0), Vec3::new(1.0, floor, 0.0)]
        } else {
            return;
        };
        // Native model yaw is the negative of the original s16 heading.
        fight.reset_training_positions(setup, places, [-core::f32::consts::FRAC_PI_2, core::f32::consts::FRAC_PI_2]);
        *camera = None;
        self.clear_sequence();
    }

    pub fn open(&mut self) {
        self.page = Page::Root;
        self.selected = self.root_selected;
    }

    /// Only completed branches are selectable while the remaining Training
    /// systems are being ported. In particular, no recording/display setting
    /// is presented as functional before its gameplay implementation exists.
    pub fn enabled(&self, page: Page, row: usize) -> bool {
        match page {
            Page::Root => matches!(row, 0 | 2 | 5 | 8 | 9) || row == 4 && self.edge_positions.is_some(),
            Page::Cpu => row == 0 || row == 1 && self.state < 2 || row == 3 && self.state < 2 && matches!(self.reaction, 3 | 4) && self.counters.is_some(),
            Page::Counter => row < 7,
            Page::Speed | Page::Ring => row < 4,
            Page::Position => row < 3 || row == 3 && self.can_save_position || matches!(row, 4 | 5) && self.saved_position.is_some(),
            Page::CharacterSelect | Page::MainMenu => row < 2,
            Page::Closed => false,
        }
    }

    pub fn input(&mut self, input: Input) -> Option<Action> {
        if !self.active() {
            return None;
        }
        match input {
            Input::Start => self.page = Page::Closed,
            Input::Back => {
                if self.page == Page::Counter {
                    self.page = Page::Cpu;
                    self.selected = self.cpu_selected;
                } else if self.page == Page::Cpu {
                    self.open();
                } else {
                    self.page = Page::Closed;
                }
            }
            Input::Vertical(delta) => {
                let count = match self.page {
                    Page::Root => 10,
                    Page::Cpu => 5,
                    Page::Counter => 7,
                    Page::Speed | Page::Ring => 4,
                    Page::Position => 6,
                    _ => 2,
                };
                let mut row = self.selected as i32 + delta.signum();
                while (0..count).contains(&row) {
                    if self.enabled(self.page, row as usize) {
                        self.selected = row as usize;
                        break;
                    }
                    row += delta.signum();
                }
                if self.page == Page::Root {
                    self.root_selected = self.selected;
                }
                if self.page == Page::Cpu {
                    self.cpu_selected = self.selected;
                }
            }
            Input::Horizontal(delta) if self.page == Page::Cpu && self.selected < 2 => {
                let (value, count) = if self.selected == 0 { (&mut self.state, 4) } else { (&mut self.reaction, 6) };
                *value = (*value as i32 + delta).clamp(0, count - 1) as usize;
                self.clear_sequence();
            }
            Input::Confirm => match self.page {
                Page::Cpu if self.selected == 3 && self.enabled(Page::Cpu, 3) => {
                    self.page = Page::Counter;
                    self.selected = self.counter;
                }
                Page::Counter => {
                    self.counter = self.selected;
                    self.clear_sequence();
                    self.page = Page::Cpu;
                    self.selected = self.cpu_selected;
                }
                Page::Root => {
                    self.page = match self.selected {
                        0 => Page::Cpu,
                        2 => Page::Speed,
                        4 => Page::Position,
                        5 => Page::Ring,
                        8 => Page::CharacterSelect,
                        9 => Page::MainMenu,
                        _ => return None,
                    };
                    self.selected = match self.page {
                        Page::Cpu => self.cpu_selected,
                        Page::Speed => self.speed,
                        Page::Ring => self.ring,
                        Page::Position => 0,
                        _ => 1,
                    };
                }
                Page::Speed => {
                    self.speed = self.selected;
                    self.page = Page::Closed;
                    self.slow_phase = false;
                }
                Page::Ring => {
                    self.ring = self.selected;
                    self.page = Page::Closed;
                    return Some(Action::Ring(self.ring));
                }
                Page::Position => {
                    if !self.enabled(Page::Position, self.selected) {
                        return None;
                    }
                    if matches!(self.selected, 0..=2 | 4) {
                        self.page = Page::Closed;
                    }
                    return Some(Action::Position(self.selected));
                }
                Page::CharacterSelect | Page::MainMenu => {
                    let action = if self.page == Page::CharacterSelect { Action::CharacterSelect } else { Action::MainMenu };
                    self.page = Page::Closed;
                    if self.selected == 0 {
                        return Some(action);
                    }
                }
                _ => {}
            },
            _ => {}
        }
        None
    }

    pub fn help(&self) -> usize {
        match self.page {
            Page::Root => 14 + self.selected,
            Page::Cpu => 126 + self.selected,
            Page::Counter => 134 + self.selected,
            Page::Speed => 152 + self.selected,
            Page::Ring => 190 + self.selected,
            Page::Position => 180 + self.selected,
            Page::CharacterSelect => 22,
            Page::MainMenu => 23,
            Page::Closed => 14,
        }
    }

    /// frtrSlowPlayCtrl toggles the simulation pause on alternate video
    /// frames. Selective modes inspect both fighters, including throw victims.
    pub fn advance(&mut self, fight: &Fight) -> bool {
        let slow = match self.speed {
            1 => fight.f.iter().any(|f| f.state == State::Attack),
            2 => fight.f.iter().any(|f| matches!(f.state, State::Throw | State::Thrown)),
            3 => true,
            _ => false,
        };
        if !slow {
            self.slow_phase = false;
            return true;
        }
        self.slow_phase = !self.slow_phase;
        self.slow_phase
    }

    /// Basic dummy behavior. Counter-hit practice generates an actual K/2P
    /// before impact (entCounterYarareMode), rather than modifying damage.
    /// Advanced character stances and CPU details still need their own port.
    pub fn dummy(&mut self, setup: &Setup, fight: &Fight) -> Buttons {
        let me = &fight.f[1];
        if self.state < 2 && matches!(self.reaction, 3 | 4) && self.counter != 0 {
            if me.state == State::Blockstun {
                if self.guard_remaining.is_none_or(|previous| me.stun > previous) {
                    self.counter_pending = true;
                }
                self.guard_remaining = Some(me.stun);
            } else {
                self.guard_remaining = None;
            }
            if self.counter_pending && (me.state == State::Blockstun && me.stun < 6 || me.state.free()) {
                if let Some(commands) = &self.counters {
                    self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    let pick = |list: &Vec<Sequence>| list[((self.seed >> 16) & 255) as usize % list.len()].clone();
                    self.sequence = match self.counter {
                        1 => pick(&commands.attacks),
                        2 => commands.punch.clone(),
                        3 => commands.low_punch.clone(),
                        4 => pick(if fight.f[0].crouch { &commands.low_throws } else { &commands.throws }),
                        5 | 6 => commands.mids[self.counter - 5].clone(),
                        _ => Vec::new(),
                    };
                    self.sequence_at = 0;
                    self.sequence_left = 0;
                    self.counter_active = true;
                    self.counter_started = false;
                    self.counter_elapsed = 0;
                }
                self.counter_pending = false;
            }
        }
        if self.counter_active {
            self.counter_elapsed += 1;
            self.counter_started |= matches!(me.state, State::Attack | State::Throw | State::Move);
            if matches!(me.state, State::Hitstun | State::Falling | State::Thrown) || self.counter_elapsed > 600 {
                self.clear_sequence();
            }
        }
        if self.sequence_at < self.sequence.len() {
            let (pad, frames) = self.sequence[self.sequence_at];
            if self.sequence_left == 0 {
                self.sequence_left = frames;
            }
            self.sequence_left -= 1;
            if self.sequence_left == 0 {
                self.sequence_at += 1;
            }
            let toward_right = fight.toward_right(1);
            return Buttons {
                up: pad & 128 != 0,
                down: pad & 64 != 0,
                g: pad & 1 != 0,
                p: pad & 2 != 0,
                k: pad & 4 != 0,
                right: pad & if toward_right { 16 } else { 32 } != 0,
                left: pad & if toward_right { 32 } else { 16 } != 0,
            };
        }
        if self.counter_active {
            // Do not restore held G while a buffered counter or its follow-up
            // is still executing: that would turn P into P+G or cancel it.
            if !me.state.free() || !self.counter_started && self.counter_elapsed < 60 {
                return Buttons::default();
            }
            self.counter_active = false;
        }
        if self.state == 2 && fight.f[1].state.free() && !self.jump_steps.is_empty() {
            self.sequence.clone_from(&self.jump_steps);
            self.sequence_at = 0;
            return self.dummy(setup, fight);
        }
        let crouch = self.state == 1;
        let mut pad = Buttons { down: crouch, ..Buttons::default() };
        if self.state >= 2 {
            return pad;
        }
        let opponent = &fight.f[0];
        let info = setup.info(0, &opponent.mot.name);
        let attacking = opponent.state == State::Attack && info.is_some_and(|m| opponent.mot.f <= m.hit_end.unwrap_or(0) as f32);
        match self.reaction {
            2 if attacking && fight.dist() <= 1.8 && info.is_some_and(|m| opponent.mot.f > (m.hit_start.unwrap_or(0) - 4) as f32) => {
                if crouch {
                    pad.p = true;
                } else {
                    pad.k = true;
                }
            }
            3 => pad.g = true,
            4 => {
                pad.g = true;
                if attacking {
                    pad.down = info.and_then(|m| m.attack).is_some_and(|a| matches!(a.hit_level, 3 | 5 | 12));
                }
            }
            5 if attacking && fight.f[1].state.free() && fight.dist() < 2.5 && info.is_some_and(|m| opponent.mot.f >= (m.hit_start.unwrap_or(0) - 7) as f32) => {
                let began = fight.frame.saturating_sub(opponent.mot.f as u64);
                if self.evaded_attack != Some(began) && !self.evade_steps.is_empty() {
                    self.evaded_attack = Some(began);
                    self.sequence.clone_from(&self.evade_steps);
                    self.sequence_at = 0;
                    return self.dummy(setup, fight);
                }
            }
            _ => {}
        }
        pad
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Input::*, Page, Training};

    #[test]
    fn training_menu_uses_its_own_navigation_and_resume_rules() {
        let mut t = Training::default();
        t.open();
        t.input(Confirm);
        assert_eq!(t.page, Page::Cpu);
        t.input(Horizontal(1));
        assert_eq!(t.state, 1);
        t.input(Back);
        assert_eq!(t.page, Page::Root);
        t.input(Vertical(1));
        assert_eq!(t.selected, 2);
        t.input(Confirm);
        t.input(Vertical(1));
        t.input(Confirm);
        assert_eq!(t.speed, 1);
        assert!(!t.active());
        t.open();
        assert_eq!(t.selected, 2);
        t.input(Vertical(1));
        t.input(Confirm);
        assert_eq!(t.page, Page::Ring);
        t.input(Vertical(1));
        assert_eq!(t.input(Confirm), Some(Action::Ring(1)));
        assert!(!t.active());
    }

    #[test]
    fn jump_disables_reactions_and_exits_default_to_no() {
        let mut t = Training { state: 2, ..Default::default() };
        t.open();
        t.input(Confirm);
        t.input(Vertical(1));
        assert_eq!(t.selected, 0);
        t.input(Start);
        assert!(!t.active());
        t.root_selected = 8;
        t.open();
        t.input(Confirm);
        assert_eq!(t.selected, 1);
        assert_eq!(t.input(Confirm), None);
        assert!(!t.active());
        t.open();
        t.input(Confirm);
        t.input(Vertical(-1));
        assert_eq!(t.input(Confirm), Some(Action::CharacterSelect));
    }

    #[test]
    fn counter_choice_returns_to_cpu_and_cannot_change_reactions_horizontally() {
        let commands = super::CounterCommands { attacks: Vec::new(), punch: Vec::new(), low_punch: Vec::new(), throws: Vec::new(), low_throws: Vec::new(), mids: Default::default() };
        let mut t = Training { reaction: 3, counters: Some(std::sync::Arc::new(commands)), ..Default::default() };
        t.open();
        t.input(Confirm);
        t.input(Vertical(1));
        t.input(Vertical(1));
        assert_eq!(t.selected, 3);
        t.input(Horizontal(1));
        assert_eq!(t.reaction, 3);
        t.input(Confirm);
        assert_eq!(t.page, Page::Counter);
        t.input(Vertical(1));
        t.input(Vertical(1));
        t.input(Confirm);
        assert_eq!((t.page, t.selected, t.counter), (Page::Cpu, 3, 2));
        t.input(Confirm);
        t.input(Vertical(1));
        t.input(Back);
        assert_eq!((t.page, t.counter), (Page::Cpu, 2), "back cancels the highlighted choice");
        t.state = 2;
        assert!(!t.enabled(Page::Cpu, 3));
    }
}
