use super::*;
use crate::games::pak::Probe;
use kumite_net::NetInput;

struct Rng(u32);
impl Rng {
    fn next(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 % n
    }
}

/// Play::pressed, for a key without text.
fn press(p: &mut Play, c: KeyCode) {
    if p.game.party.is_some() {
        p.held.insert(c);
        p.tapped.insert(c);
        return;
    }
    if let Some((side, key)) = p.controls.menu_key(c)
        && (p.game.menu.screen != Screen::Battle || p.game.menu.mode == Mode::Demo || (p.game.menu.training() && p.game.paused) || matches!(key, Key::Start | Key::Back))
    {
        if p.game.menu.walking() && matches!(key, Key::Left | Key::Right | Key::Up | Key::Down) {
            p.held.insert(c);
            p.tapped.insert(c);
            return;
        }
        // (meant to differ: the pak forgets every held key when the training menu takes one)
        if p.game.menu.screen == Screen::Battle && p.game.paused && !matches!(key, Key::Start | Key::Back) {
            p.held.clear();
        }
        let player = if !p.game.menu.versus() && matches!(key, Key::Up | Key::Down | Key::Left | Key::Right) { 0 } else { side };
        p.command(player, key);
        return;
    }
    if p.game.menu.screen == Screen::Battle {
        p.held.insert(c);
        p.tapped.insert(c);
    }
}

#[test]
#[ignore = "OK_TOBAL2_EXPORT, OK_TOBAL2_PAK, OPENKUMITE_SAVE_DIR and a GPU"]
fn the_pak_plays_as_the_engine_did() {
    let path = |k| PathBuf::from(std::env::var_os(k).expect(k));
    let (root, pak, saves) = (path("OK_TOBAL2_EXPORT"), path("OK_TOBAL2_PAK"), path("OPENKUMITE_SAVE_DIR"));
    let ticks: u32 = std::env::var("OK_TICKS").map_or(3000, |s| s.parse().unwrap());
    let every = std::env::var("OK_EVERY").map_or(5, |s| s.parse().unwrap());
    let only = std::env::var("OK_MODE").ok();
    let clean = || {
        for f in std::fs::read_dir(&saves).unwrap().flatten() {
            if f.file_name().to_string_lossy().contains("tobal2") {
                std::fs::remove_file(f.path()).unwrap();
            }
        }
    };
    let mut r = Renderer::headless(800, 600).unwrap();
    let [mut one, mut two] = [(); 2].map(|_| EguiLayer::new(r.device(), r.overlay_format(), None));
    // the title's rows; the party modes: rows to PLAY, and changes of MODE
    let modes = [("tournament", 0, 0), ("vs", 1, 0), ("quest", 2, 0), ("training", 3, 0), ("options", 4, 0), ("free", 5, 0), ("teams", 5, 1), ("coop", 5, 2), ("demo", 9, 0)];
    let mut failed = Vec::new();
    for (mode, row, change) in modes {
        if only.as_deref().is_some_and(|m| !m.split(',').any(|m| m == mode)) {
            continue;
        }
        for seed in 1..=2u32 {
            clean();
            let mut old = Play::new(&root, &[]).unwrap();
            old.audio = None;
            old.prepare();
            let mut new = Probe::new(&pak);
            let codes = [
                KeyCode::ArrowUp,
                KeyCode::ArrowDown,
                KeyCode::ArrowLeft,
                KeyCode::ArrowRight,
                KeyCode::Enter,
                KeyCode::Escape,
                KeyCode::Space,
                KeyCode::KeyA,
                KeyCode::KeyB,
                KeyCode::KeyC,
                KeyCode::KeyD,
                KeyCode::KeyE,
                KeyCode::KeyF,
                KeyCode::KeyG,
                KeyCode::KeyH,
                KeyCode::KeyI,
                KeyCode::KeyJ,
                KeyCode::KeyK,
                KeyCode::KeyL,
                KeyCode::KeyN,
                KeyCode::KeyO,
                KeyCode::KeyP,
                KeyCode::KeyQ,
                KeyCode::KeyR,
                KeyCode::KeyS,
                KeyCode::KeyT,
                KeyCode::KeyU,
                KeyCode::KeyV,
                KeyCode::KeyW,
                KeyCode::KeyX,
                KeyCode::KeyY,
                KeyCode::KeyZ,
                KeyCode::Numpad0,
                KeyCode::Numpad1,
                KeyCode::Numpad2,
                KeyCode::Numpad3,
                KeyCode::Numpad4,
                KeyCode::Numpad5,
                KeyCode::Numpad6,
                KeyCode::Numpad7,
                KeyCode::Numpad8,
                KeyCode::Numpad9,
            ];
            let keys: Vec<(KeyCode, usize, Key)> = codes.into_iter().filter_map(|c| old.controls.menu_key(c).map(|(s, k)| (c, s, k))).collect();
            let of = |side, key| keys.iter().find(|k| k.1 == side && k.2 == key).unwrap_or_else(|| panic!("no key {side} {key:?}")).0;
            let mut start: Vec<KeyCode> = Vec::new();
            if row < 9 {
                start.extend(vec![of(0, Key::Down); row]);
                start.push(of(0, Key::Start));
            }
            if row == 5 {
                start.extend(vec![of(0, Key::Right); change]);
                if change != 1 {
                    // (two players: 4 + 1 goes round to 2)
                    start.extend([of(0, Key::Down), of(0, Key::Right), of(0, Key::Up)]);
                }
                start.push(of(0, Key::Up));
                start.push(of(0, Key::Button(0)));
            }
            let party = row == 5;
            let mut rng = Rng(seed.wrapping_mul(0x9e3779b9) ^ row as u32);
            let mut down: Vec<(KeyCode, u32)> = Vec::new();
            let (mut held, mut tapped) = (std::collections::HashSet::new(), std::collections::HashSet::new());
            let (mut screens, mut phases) = (std::collections::BTreeSet::new(), 0);
            let mut sparks = Vec::new();
            for t in 0..ticks {
                down.retain(|&(c, until)| {
                    if until <= t {
                        old.held.remove(&c);
                        held.remove(&c);
                    }
                    until > t
                });
                let mut events = Vec::new();
                let next = if t % 12 == 0 && (t / 12) < start.len() as u32 {
                    Some((start[(t / 12) as usize], 4))
                } else if t / 12 >= start.len() as u32 && row < 9 && rng.next(7) == 0 {
                    let (c, side, key) = keys[rng.next(keys.len() as u32) as usize];
                    // (a room is never opened, and leaving is rare)
                    let leaves = matches!(key, Key::Back) || (party && side == 0 && key == Key::Button(3));
                    (!(leaves && (party || rng.next(12) != 0))).then(|| (c, 1 + rng.next(30)))
                } else {
                    None
                };
                if let Some((c, n)) = next.filter(|(c, _)| !down.iter().any(|d| d.0 == *c)) {
                    down.push((c, t + n));
                    press(&mut old, c);
                    held.insert(c);
                    tapped.insert(c);
                    let (side, key) = old.controls.menu_key(c).unwrap();
                    events.push((side as u8, key));
                }
                old.elapsed = Duration::from_secs_f64(1. / 60.);
                old.clock = web_time::Instant::now();
                old.redraw().unwrap();
                let share = new.share();
                let pads = old.controls.t4_keyboard_pads(share, |c| held.contains(&c) || tapped.contains(&c)).map(|p| NetInput::of(p).0);
                tapped.clear();
                let (_, ended) = new.tick([pads[0], pads[1], 0, 0], events);
                if new.released() {
                    held.clear();
                }
                screens.insert(format!("{:?}{}", old.game.menu.screen, old.game.party.as_ref().map_or("", |p| if p.drawing().0.is_some() { "+party match" } else { "+party" })));
                if old.game_data || ended.is_some() {
                    if old.game_data != ended.is_some() {
                        failed.push(format!("{mode} {seed}: ended apart at {t}"));
                    }
                    break;
                }
                if t % every == 0 {
                    let size = r.size();
                    let g = &mut old.game;
                    let scene = g.scene.as_mut().unwrap();
                    let mut hud = one.run(None, size, |ctx| {
                        if let Some(party) = &g.party {
                            scene.party(ctx, &g.root, party, &g.menu).unwrap();
                        } else {
                            scene.paint(ctx, &g.fight, &g.menu, g.paused, g.countdown == 0, g.tick);
                            if g.menu.screen == Screen::Battle {
                                hud::status(ctx, &g.menu, &g.round, &g.fight, g.paused);
                            }
                        }
                    });
                    Scene::draw(&mut r, &mut hud).unwrap();
                    let a = r.capture().unwrap();
                    let b = new.shot(&mut r, &mut two);
                    phases += 1;
                    if a.rgba != b.rgba {
                        let n = a.rgba.as_chunks::<4>().0.iter().zip(b.rgba.as_chunks::<4>().0).filter(|(a, b)| a != b).count();
                        // (hit sparks: the last digit of a sine is the platform's in the old build)
                        if n <= 40 {
                            sparks.push((t, n));
                            continue;
                        }
                        failed.push(format!("{mode} {seed}: {n} pixels differ at tick {t} on {:?}", old.game.menu.screen));
                        crate::write_png(&saves.join(format!("{mode}{seed}-old.png")), &a).unwrap();
                        crate::write_png(&saves.join(format!("{mode}{seed}-new.png")), &b).unwrap();
                        break;
                    }
                }
            }
            let kept = crate::save::Records::load_tobal2().tobal2.map(|p| serde_json::to_value(p).unwrap());
            let pak = crate::save::pak_saved("tobal2", "progress").map(|b| serde_json::from_slice::<serde_json::Value>(&b).unwrap());
            if kept != pak {
                failed.push(format!("{mode} {seed}: saves differ {} {}", kept.is_some(), pak.is_some()));
            }
            println!("{mode} {seed}: {phases} pictures, saved {}, {screens:?} sparks {sparks:?}", pak.is_some());
        }
    }
    clean();
    assert!(failed.is_empty(), "{failed:#?}");
}
