use super::*;
use crate::paint::{Color, Painter, Rect, WHITE};
use kumite_game::tobal2::{
    fight::HEALTH,
    quest::{items::STOCK, DUNGEONS},
};
use kumite_sdk::Align;
const COLORS: [Color; 5] = [[255, 201, 63, 255], [111, 206, 255, 255], [172, 246, 111, 255], [255, 147, 210, 255], WHITE];
const GOLD: Color = COLORS[0];
const ACTIVE: Color = COLORS[2];
fn panel(m: &Menu) -> String {
    let Some(q) = m.progress.quest.as_ref() else { return String::new() };
    let a = &m.adventure;
    let n = a.row;
    let bag = &q.pack;
    if q.finished() {
        return "QUEST CLEARED".into();
    }
    if a.timer > 0 {
        return a.note.into();
    }
    let desc = match a.panel {
        Panel::Walk => return a.field.as_ref().and_then(|f| f.near(q)).map_or(q.place.name(), |(_, e)| e.label()).into(),
        Panel::Talk => return a.lines.get(a.line).cloned().unwrap_or_default(),
        Panel::Travel => [DUNGEONS[q.dungeon], "SHOP", "INN", "TEMPLE"][n].to_owned(),
        Panel::Shop => ["BUY", "SELL"][n].to_owned(),
        Panel::Status => ["BAG", "REST", "EQUIPMENT"][n].to_owned(),
        Panel::Rest => return "RESTING".into(),
        Panel::Buy => format!("{}   {} G", STOCK[n].name(), STOCK[n].price()),
        Panel::Equip => format!("SLOT {}   {}", n + 1, bag.gems[n].map_or("EMPTY", |i| i.name())),
        Panel::Bag | Panel::Sell | Panel::Choose(_) => format!("{}/8   {}", n + 1, bag.bag.get(n).map_or("EMPTY", |i| i.name())),
    };
    format!("‹  {desc}  ›")
}
impl Party {
    pub(crate) fn overlay(&self, p: &mut Painter, menu: &Menu, r: Rect) {
        let p = std::cell::RefCell::new(p);
        let k = r.h / 480.;
        let pos = |x: f32, y: f32| [r.x + x * k, r.y + y * k];
        let rect = |x, y, w: f32, h: f32, c| {
            let [x, y] = pos(x, y);
            p.borrow_mut().rect(Rect { x, y, w: w * k, h: h * k }, 2., c);
        };
        let dark = [7, 13, 35, 223];
        let label = |x, y, s: &str, h: f32, c| {
            p.borrow_mut().text(pos(x, y), Align::Left, s, h * k, c);
        };
        let mid = |y, s: &str, h: f32, c| {
            p.borrow_mut().text(pos(320., y), Align::Center, s, h * k, c);
        };
        let mode = match self.rule {
            Rule::Free => "FREE FOR ALL",
            Rule::Teams => "2 vs 2    •    P1 + P3   /   P2 + P4",
            Rule::Quest => "QUEST   /   CO-OP",
        };
        let seat = self.room.as_ref().and_then(|r| r.seat);
        match self.phase {
            Phase::Setup | Phase::Waiting => {
                rect(66., 37., 508., 395., dark);
                mid(75., "TOBAL 2    /    MULTIPLAYER", 24., GOLD);
                if self.phase == Phase::Waiting {
                    mid(155., mode, 18., WHITE);
                    mid(212., &format!("ROOM   {}", self.code()), 28., ACTIVE);
                    mid(260., &format!("{} / {}   PLAYERS", self.room.as_ref().map_or(0, |r| r.connected), self.count), 19., WHITE);
                    mid(372., "Waiting for all players    •    Back to leave", 15., COLORS[1]);
                    return;
                }
                let mut rows = vec![
                    ("MODE", mode.into()),
                    ("PLAYERS", self.count.to_string()),
                    if self.rule == Rule::Quest { ("CAMPAIGN", if self.resume { "CONTINUE OR START" } else { "NEW GAME" }.into()) } else { ("ARENA", format!("TOBAL 2    {}", STAGES[self.stage])) },
                    ("CONNECTION", ["LOCAL", "HOST", "JOIN"][self.method].into()),
                ];
                if self.method != 0 {
                    let mut code = String::new();
                    for (i, n) in self.code.iter().enumerate() {
                        code += &if i == self.digit && self.row == 4 { format!("[{n}] ") } else { format!(" {n}  ") };
                    }
                    rows.push(("ROOM", code));
                    rows.push(("SIGNAL", self.signal.chars().rev().take(34).collect::<Vec<_>>().into_iter().rev().collect()));
                }
                rows.push(("PLAY", ["SELECT FIGHTERS", "OPEN ROOM", "JOIN ROOM"][self.method].into()));
                for (i, (name, value)) in rows.iter().enumerate() {
                    let y = 125. + i as f32 * 36.;
                    let on = i == self.row;
                    if on {
                        rect(87., y - 16., 466., 32., [33, 62, 96, 255]);
                    }
                    label(104., y, name, 15., if on { GOLD } else { COLORS[1] });
                    label(239., y, value, if i == 5 && self.method != 0 { 14. } else { 16. }, if on { ACTIVE } else { WHITE });
                }
                let hint = if !self.note.is_empty() {
                    &self.note
                } else if self.editing {
                    "Type server address    •    Enter to finish"
                } else if self.row == 4 && self.method != 0 {
                    "Left / right digit    •    Middle +1    •    High -1"
                } else {
                    "Up / down   Move      Left / right   Change      Start   Confirm"
                };
                mid(397., &hint.chars().take(69).collect::<String>(), 14., WHITE);
            }
            Phase::Select => {
                rect(24., 24., 592., 56., dark);
                mid(51., mode, 20., GOLD);
                for (i, pick) in self.picks.iter().enumerate().take(self.count) {
                    let x = 23. + (i % 2) as f32 * 302.;
                    let y = 102. + (i / 2) as f32 * 139.;
                    rect(x + 118., y, 168., 111., dark);
                    let x = x + 124.;
                    label(x, y + 20., &format!("P{}  {}", i + 1, if seat == Some(i) { "YOU" } else { "" }), 15., COLORS[i]);
                    label(x, y + 49., &menu.name(pick.slot).chars().take(16).collect::<String>(), 16., WHITE);
                    let status = if self.ready[i] { "READY".into() } else { format!("{}   /   OUTFIT {}", pick.slot + 1, 1 + usize::from(pick.alternate)) };
                    label(x, y + 82., &status, 14., if self.ready[i] { ACTIVE } else { GOLD });
                }
                rect(24., 391., 592., 55., dark);
                mid(409., "Left / right   Fighter      Up / down   Jump ten      High   Outfit", 15., WHITE);
                mid(430., "Middle / Start   Ready      Guard   Cancel", 15., GOLD);
            }
            _ => {
                let Some(g) = &self.battle else { return };
                let w = 618. / g.players.len() as f32;
                for (i, a) in g.players.iter().enumerate() {
                    let x = 11. + i as f32 * w;
                    let quest = self.heroes.get(i).and_then(|m| m.progress.quest.as_ref());
                    let name = if i == self.count { "CPU".into() } else { format!("P{}", i + 1) };
                    let hp = if self.phase == Phase::Field { quest.map_or(a.hp, |q| i32::from(q.hp)) } else { a.hp };
                    let max = quest.map_or(HEALTH, |q| i32::from(q.pack.max_hp));
                    rect(x, 11., w - 4., 39., dark);
                    label(x + 6., 24., &format!("{name}   {}", a.name.chars().take(11).collect::<String>()), 13., COLORS[i]);
                    rect(x + 6., 36., (w - 16.) * (hp as f32 / max as f32).clamp(0., 1.), 7., if hp > max / 4 { ACTIVE } else { [255, 128, 128, 255] });
                }
                if self.phase == Phase::Field {
                    for (i, m) in self.heroes.iter().enumerate() {
                        let x = 11. + (i % 2) as f32 * 310.;
                        let y = 386. + (i / 2) as f32 * 43.;
                        let Some(q) = m.progress.quest.as_ref() else { continue };
                        rect(x, y, 306., 41., dark);
                        label(x + 6., y + 10., &format!("P{}    HP {}    FOOD {}    {} G    XP {}", i + 1, q.hp, q.pack.food, q.pack.gold, q.experience), 12., COLORS[i]);
                        let msg = panel(m);
                        if m.adventure.panel == Panel::Talk {
                            rect(x, 66. + (i / 2) as f32 * 137., 306., 126., dark);
                            label(x + 12., 125. + (i / 2) as f32 * 137., &msg, 15., COLORS[i]);
                        }
                        label(x + 6., y + 28., if m.adventure.panel == Panel::Talk { "Confirm to continue" } else { &msg }, 14., WHITE);
                    }
                } else if self.phase == Phase::Result {
                    rect(120., 188., 400., 98., dark);
                    let result = match (self.rule, g.winning_team) {
                        (Rule::Quest, Some(0)) => "VICTORY".into(),
                        (Rule::Quest, _) => "DEFEAT".into(),
                        (_, None) => "DRAW".into(),
                        (Rule::Teams, Some(t)) => format!("P{} + P{} WIN", t + 1, t + 3),
                        (_, Some(i)) => format!("P{} WINS", i + 1),
                    };
                    mid(220., &result, 26., GOLD);
                    mid(260., "P1   /   Start to continue", 16., WHITE);
                } else if self.rule != Rule::Quest {
                    mid(66., &format!("{}", 90 - g.ticks / 60), 20., GOLD);
                }
            }
        }
    }
}
