//! The debug F-keys (`debug_key`).
//!
//! Engine addition.
//!
//! The debug F-keys (`debug_key`): the overlay, the state's cheats, the support report, pause and speed,
//! SCREEN MODE. The engine has the screenshots (F12) and the statistics (F10).

use super::{input, App};
use crate::frontend::options;
use crate::session::Cheat;
use kumite_settings::KeyCode;

impl App {
    /// A key: the debug tools' (with `--debug`), or the players' pads.
    pub(super) fn key(&mut self, k: KeyCode, down: bool, repeat: bool) {
        if matches!(k, KeyCode::ShiftLeft | KeyCode::ShiftRight) {
            self.shift = down;
        }
        if self.tools.is_some() && (self.tool_key(k, down, repeat) || down && !repeat && self.debug_key(k)) {
            return;
        }
        let [one, two] = &mut self.latch;
        for (held, latch, bit) in [(&mut self.keys, one, input::key_bit(k)), (&mut self.keys2, two, input::key_bit2(k))] {
            if down {
                *held |= bit;
                if !repeat {
                    *latch |= bit;
                }
            } else {
                *held &= !bit;
            }
        }
    }

    /// F-keys of the debug tools; true when the key was used.
    pub(super) fn debug_key(&mut self, k: KeyCode) -> bool {
        let toast = |s: &mut Self, t: String| {
            log::info!("debug: {t}");
            s.toast = Some((t, 180));
        };
        // netplay: the cheats, the app's pause and the speed would change one side only
        if self.net.is_some() && matches!(k, KeyCode::F2 | KeyCode::F3 | KeyCode::F4 | KeyCode::F6 | KeyCode::F9 | KeyCode::F10 | KeyCode::F11) {
            toast(self, "debug keys are off in netplay".into());
            return true;
        }
        match k {
            KeyCode::F1 => self.overlay = !self.overlay,
            // the state's cheats go into the next step
            KeyCode::F2 | KeyCode::F3 => {
                let i = if k == KeyCode::F2 { 1 } else { 0 };
                if self.state.fight.is_some() {
                    self.cheats.push(Cheat::OneHp(i));
                    toast(self, format!("P{} at 1 HP: the next hit is a KO", i + 1));
                }
            }
            KeyCode::F4 => {
                if self.state.fight.is_some() {
                    self.cheats.push(Cheat::Timer);
                    toast(self, "round timer set to 1 s".into());
                }
            }
            KeyCode::F6 => {
                if self.state.fight.is_some() {
                    self.cheats.push(Cheat::Gauges);
                    toast(self, "beast gauges full".into());
                }
            }
            KeyCode::F8 => match kumite_sdk::share_file("bloody_roar_report", "Text", "txt", self.state_text().as_bytes()) {
                Ok(Some(at)) => toast(self, format!("report saved to {at}")),
                Ok(None) => {}
                Err(e) => toast(self, format!("report not saved: {e}")),
            },
            KeyCode::F9 => self.toggle_pause(),
            KeyCode::F10 => {
                self.fast = !self.fast;
                let t = format!("speed x{}", if self.fast { 4 } else { 1 });
                toast(self, t);
            }
            // GRAPHICS → SCREEN MODE
            KeyCode::F5 => {
                use options::Aspect;
                let aspect = if self.prefs.aspect == Aspect::Wide { Aspect::Four3 } else { Aspect::Wide };
                self.apply_prefs(options::Prefs { aspect, ..self.prefs });
                toast(self, format!("aspect {}", if aspect == Aspect::Four3 { "4:3 (original)" } else { "WIDE" }));
            }
            KeyCode::F11 => {
                if self.state.front.is_some() {
                    self.cheats.push(Cheat::Unlock);
                    toast(self, "everything unlocked (movies and pictures too)".into());
                }
            }
            _ => return false,
        }
        true
    }
}
