//! The CPU opponent: Evolution's pad sequences (`CM_*`, [pad, frames] steps, `cpu_csw_control` 0x2e40e0 plays them
//! as the CPU's pad) from its per-character attack table (`cpu_chara_nrm_tbl` -> `cpu_<chr>_tbl`; the pack's
//! `gameplay/cpu_ai.json`). Walks in past `CPU_FORWARD_DIST` (1.5 m, `cpu_forward_mode`), attacks within 2.1 m
//! (`cpu_attack_check` 0x2e1cc0) at a rate, guards against attacks.
//! shortcut: the choice between modes and sequences is random here, not `cpu_*_mode`'s state machine with its
//! memory of the player's moves (`ai_memory`, `cpu_rate_tbl`, difficulty); port those for the arcade.

use serde_json::Value;

/// pad bits as the sequences hold them (the CTRL's side-relative ones): G 1, P 2, K 4, forward 0x10, back 0x20,
/// down 0x40, up 0x80
pub const G: u32 = 1;
pub const FWD: u32 = 0x10;
/// CPU_FORWARD_DIST 0x4b63b8
const FORWARD_DIST: f32 = 1.5;
/// cpu_attack_check's distance (0x40066666)
const ATTACK_DIST: f32 = 2.1;

#[derive(Clone, Debug)]
pub struct Cpu {
    table: Vec<Vec<(u32, u32)>>,
    steps: Vec<(u32, u32)>,
    at: usize,
    left: u32,
    wait: i32,
    guard: i32,
    seed: u32,
}

impl Cpu {
    /// Character `char_id`'s CPU from `cpu_ai.json`; None when it has no attack table there.
    pub fn new(cpu_ai: &Value, char_id: usize, seed: u32) -> Option<Self> {
        let o = &cpu_ai["objects"];
        let tbl = o["cpu_chara_nrm_tbl"]["words"].get(char_id)?.as_str()?;
        let steps = |name: &str| -> Option<Vec<(u32, u32)>> { o[name]["steps"].as_array().map(|s| s.iter().filter_map(|p| Some((p[0].as_u64()? as u32, p[1].as_u64()? as u32))).collect()) };
        let table: Vec<_> = o[tbl]["words"].as_array()?.iter().filter_map(Value::as_str).filter(|n| *n != "CM_no_act").filter_map(steps).filter(|s| !s.is_empty()).collect();
        (!table.is_empty()).then_some(Self { table, steps: Vec::new(), at: 0, left: 0, wait: 30, guard: 0, seed })
    }

    fn rand(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        self.seed >> 16
    }

    /// This frame's pad (side-relative bits), `dist` apart, `free` to act, the opponent `attacking`.
    pub fn pad(&mut self, dist: f32, free: bool, attacking: bool) -> u32 {
        if self.at < self.steps.len() {
            let (pad, frames) = self.steps[self.at];
            if self.left == 0 {
                self.left = frames.max(1);
            }
            self.left -= 1;
            if self.left == 0 {
                self.at += 1;
            }
            return pad;
        }
        if self.guard > 0 {
            self.guard -= 1;
            return G;
        }
        if !free {
            return 0;
        }
        if attacking && dist < ATTACK_DIST && self.rand().is_multiple_of(2) {
            self.guard = 20;
            return G;
        }
        if dist > FORWARD_DIST {
            return FWD;
        }
        self.wait -= 1;
        if self.wait > 0 {
            return 0;
        }
        self.wait = 10 + (self.rand() % 40) as i32;
        let k = self.rand() as usize % self.table.len();
        self.steps = self.table[k].clone();
        (self.at, self.left) = (0, 0);
        self.pad(dist, free, attacking)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table of two sequences: walks in from afar, plays a whole sequence's steps for their frames once near.
    #[test]
    fn walks_in_then_plays_its_sequences() {
        let ai = serde_json::json!({"objects": {
            "cpu_chara_nrm_tbl": {"words": ["cpu_x_tbl"]},
            "cpu_x_tbl": {"words": ["CM_P_K", "CM_no_act"]},
            "CM_P_K": {"steps": [[2, 2], [0, 1], [4, 1]]},
        }});
        let mut c = Cpu::new(&ai, 0, 1).unwrap();
        assert_eq!(c.pad(3.0, true, false), FWD);
        let pads: Vec<u32> = (0..60).map(|_| c.pad(1.0, true, false)).collect();
        let at = pads.iter().position(|&p| p == 2).unwrap();
        assert_eq!(&pads[at..at + 4], &[2, 2, 0, 4]);
    }
}
