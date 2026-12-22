//! The choice as rows: the keys, the mouse, a finger or a pad go through them, and an online room is entered here.
use super::*;

const GREY: Color32 = Color32::from_rgb(150, 146, 140);
const DIM: Color32 = Color32::from_rgb(80, 78, 74);
const RED: Color32 = Color32::from_rgb(255, 107, 107);

pub(super) struct Row {
    pub text: String,
    pub on: bool,
    pub act: Action,
    pub right: Option<(String, Color32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Nav {
    By(isize, isize),
    Go,
    Back,
}

#[derive(Default)]
pub(super) struct Rows {
    pub pointer: Option<Pos2>,
    focus: usize,
    /// The next page's chosen row (none: its first).
    on: Option<Option<Action>>,
    nav: Vec<Nav>,
    hits: Vec<Rect>,
    /// The row a press began on.
    pressed: Option<usize>,
}
impl Rows {
    pub fn go(&mut self, on: Option<Action>) {
        self.on = Some(on);
    }
    fn hit(&self) -> Option<usize> {
        let at = self.pointer?;
        self.hits.iter().position(|r| r.contains(at))
    }
}

/// The row `by` away from row `at`, of `keys` letters in lines of [`COLUMNS`] and then one row a line.
fn step(at: usize, (x, y): (isize, isize), keys: usize, len: usize) -> usize {
    let (at, keys, len, wide) = (at as isize, keys as isize, len as isize, COLUMNS as isize);
    let to = if at < keys {
        match at + x + y * wide {
            to if y > 0 && to >= keys => keys,
            to => to,
        }
    } else {
        at + x + y
    };
    to.rem_euclid(len.max(1)) as usize
}

impl Menu {
    pub(super) fn poll_rows(&mut self, pads: &mut Gamepads) {
        for (_, button, _) in pads.poll() {
            self.rows.nav.push(match button {
                PadButton::Up => Nav::By(0, -1),
                PadButton::Down => Nav::By(0, 1),
                PadButton::Left => Nav::By(-1, 0),
                PadButton::Right => Nav::By(1, 0),
                PadButton::South | PadButton::Start => Nav::Go,
                PadButton::East | PadButton::Select | PadButton::Home => Nav::Back,
                _ => continue,
            });
        }
    }
    pub(super) fn key_row(&mut self, code: KeyCode, text: Option<&str>) {
        use KeyCode::*;
        if self.keyboard() {
            if code == Backspace {
                self.select(Action::Delete);
                return;
            }
            if let Some(t) = text.filter(|t| t.chars().any(|c| c.is_ascii_graphic())) {
                self.typed(t);
                return;
            }
        }
        self.rows.nav.push(match code {
            ArrowUp | KeyW => Nav::By(0, -1),
            ArrowDown | KeyS | Tab => Nav::By(0, 1),
            ArrowLeft | KeyA => Nav::By(-1, 0),
            ArrowRight | KeyD => Nav::By(1, 0),
            Enter | NumpadEnter | Space => Nav::Go,
            Escape | Backspace | BrowserBack => Nav::Back,
            _ => return,
        });
    }
    pub(super) fn point_row(&mut self, touch: Touch) {
        let hit = self.rows.hit();
        match touch {
            Touch::Down => self.rows.pressed = hit,
            Touch::Gone => self.rows.pressed = None,
            Touch::Move => {}
            Touch::Up => {
                if self.rows.pressed.take() == hit && hit.is_some() {
                    self.rows.nav.push(Nav::Go);
                }
            }
        }
        if let Some(k) = hit {
            self.rows.focus = k;
        }
    }

    pub(super) fn frame_rows(&mut self, ctx: &egui::Context, message: Option<&str>) -> Option<Next> {
        let mut next = None;
        for nav in std::mem::take(&mut self.rows.nav) {
            let rows = self.rows();
            self.settle(&rows);
            match nav {
                Nav::By(x, y) => {
                    // (at most once around, past what cannot be chosen)
                    for _ in 0..rows.len() {
                        self.rows.focus = step(self.rows.focus, (x, y), letters(&rows), rows.len());
                        if rows[self.rows.focus].on {
                            break;
                        }
                    }
                }
                Nav::Back => next = self.back_row(),
                Nav::Go => {
                    if let Some(act) = rows.get(self.rows.focus).filter(|r| r.on).map(|r| r.act) {
                        next = self.select(act);
                    }
                }
            }
            if next.is_some() || self.show_picker() {
                break;
            }
        }
        let rows = self.rows();
        self.settle(&rows);
        self.paint_rows(ctx, &rows, message);
        next
    }
    /// The chosen row, on a page just opened too.
    fn settle(&mut self, rows: &[Row]) {
        if let Some(on) = self.rows.on.take() {
            self.rows.focus = on.and_then(|a| rows.iter().position(|r| r.act == a)).unwrap_or(0);
        }
        self.rows.focus = self.rows.focus.min(rows.len().saturating_sub(1));
    }

    fn paint_rows(&mut self, ctx: &egui::Context, rows: &[Row], message: Option<&str>) {
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::background());
        painter.rect_filled(screen, 0.0, Color32::BLACK);
        // (laid out for 640 x 480)
        let u = (screen.width() / 640.0).min(screen.height() / 480.0).clamp(0.6, 3.0);
        let cx = screen.center().x;
        let col = (screen.width() - 32.0).min(600.0 * u);
        let left = cx - col / 2.0;
        let mut y = painter.text(pos2(cx, screen.top() + 26.0 * u), Align2::CENTER_TOP, "CROSS-FIGHT", display(46.0 * u), GOLD).bottom() + 18.0 * u;
        let small = (17.0 * u).max(13.0);
        let input = self.input();
        for (s, c) in [(Some(self.prompt()), GREY), (input.as_deref(), GOLD), (message, RED)] {
            let Some(s) = s else { continue };
            let g = painter.layout(s.to_owned(), text(small), c, col);
            let h = g.size().y;
            painter.galley(pos2(cx - g.size().x / 2.0, y), g, c);
            y += h + 6.0 * u;
        }
        let keys = letters(rows);
        let grid = keys.div_ceil(COLUMNS);
        let lines = (rows.len() - keys + grid) as f32;
        let top = (y + 10.0 * u).max(screen.bottom() - 42.0 * u - lines * 40.0 * u);
        // (rows that would run off the screen: closer together)
        let row_h = ((screen.bottom() - 38.0 * u - top) / lines.max(1.0)).clamp(14.0 * u, 40.0 * u);
        let label = (28.0 * u).min(row_h * 0.86);
        let small = small.min(row_h * 0.86);
        self.rows.hits.clear();
        for (k, r) in rows.iter().enumerate() {
            let chosen = k == self.rows.focus && r.on;
            let colour = |chosen_is| {
                if !r.on {
                    DIM
                } else if chosen {
                    chosen_is
                } else {
                    Color32::WHITE
                }
            };
            if k < keys {
                let cell = col / COLUMNS as f32;
                let rect = Rect::from_min_size(pos2(left + (k % COLUMNS) as f32 * cell, top + (k / COLUMNS) as f32 * row_h), vec2(cell, row_h));
                self.rows.hits.push(rect);
                painter.rect_filled(rect.shrink(2. * u), 3., if chosen { GOLD } else { Color32::from_gray(45) });
                painter.text(rect.center(), Align2::CENTER_CENTER, &r.text, text(label), colour(Color32::BLACK));
                continue;
            }
            let rect = Rect::from_center_size(pos2(cx, top + ((k - keys + grid) as f32 + 0.5) * row_h), vec2(col, row_h));
            self.rows.hits.push(rect);
            if chosen {
                painter.rect_filled(rect.shrink2(vec2(0.0, 3.0 * u)), 2.0 * u, Color32::from_gray(64));
            }
            if let Some((note, c)) = &r.right {
                painter.text(pos2(left + 12.0 * u, rect.center().y), Align2::LEFT_CENTER, &r.text, display(label), colour(GOLD));
                painter.text(pos2(left + col - 12.0 * u, rect.center().y), Align2::RIGHT_CENTER, note, text(small), if r.on { *c } else { DIM });
            } else {
                painter.text(rect.center(), Align2::CENTER_CENTER, &r.text, display(label), colour(GOLD));
            }
        }
    }
}

/// The page's letters come first.
fn letters(rows: &[Row]) -> usize {
    rows.iter().take_while(|r| matches!(r.act, Action::Key(_))).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_move_in_lines_and_rows_one_by_one() {
        // 41 letters, then DELETE, CLEAR, DONE
        assert_eq!(step(3, (0, 1), 41, 44), 13);
        assert_eq!(step(35, (0, 1), 41, 44), 41);
        assert_eq!(step(41, (0, 1), 41, 44), 42);
        assert_eq!(step(43, (0, 1), 41, 44), 0);
        assert_eq!(step(0, (-1, 0), 41, 44), 43);
        assert_eq!(step(1, (0, 1), 0, 3), 2);
    }

    #[test]
    fn a_room_is_typed_chosen_and_left_by_keys_and_mouse() {
        let ctx = egui::Context::default();
        let mut m = Menu::new(
            [Game::T4, Game::Br3].map(|game| Roster { game, fighters: vec![Character { label: "A".into(), choices: vec![format!("{}:0:1", game.part().kind())] }] }).into(),
            vec![("Cage".into(), "doa2:stage36".into())],
        );
        m.picker.list = true;
        let run = |m: &mut Menu| {
            let mut next = None;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 720.))), ..Default::default() }, |ui| next = m.frame(&ui.ctx().clone(), None));
            // (no renderer takes the letters' texture)
            out.textures_delta.clear();
            next
        };
        run(&mut m);
        m.select(Action::Online);
        m.select(Action::EditRoom(false));
        for c in ["a", "b", "?", "7"] {
            m.key(KeyCode::KeyA, false, Some(c));
        }
        m.key(KeyCode::Backspace, false, None);
        assert_eq!(m.room, "AB");
        m.key(KeyCode::Escape, false, None);
        assert_eq!(run(&mut m), None);
        let at = m.rows().iter().position(|r| r.act == Action::Connect(false)).unwrap();
        let at = m.rows.hits[at].center();
        m.pointer(None, Some(at), Touch::Down);
        m.pointer(None, Some(at), Touch::Up);
        let Some(Next::Fight(args)) = run(&mut m) else { panic!("no match") };
        assert!(args.windows(2).any(|w| w == ["--online", "AB"]) && !args.contains(&"--host-room".to_owned()));
    }
}
