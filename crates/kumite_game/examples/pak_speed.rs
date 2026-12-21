//! Fight ticks timed the way rollback runs them, to compare the native build with the same code as WASM (the game
//! logic of a pak). Prints the times and a hash of the state, which must be equal on every platform.
//!
//! `cargo run --release -p kumite_game --example pak_speed -- tobal2|br3|br3x4 PACK [frames]`, and for WASM
//! `cargo build --release -p kumite_game --example pak_speed --target wasm32-wasip1`, run by wasmtime or Node's WASI.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // tests and tools: a failure stops them

use kumite_game::bloody_roar::fight::br3::demo::{Demo, DemoRun};
use kumite_game::bloody_roar::fight::br3::multi::MultiState;
use kumite_game::bloody_roar::fight::br3::ram::PAGE;
use kumite_game::bloody_roar::fight::br3::title::Screen;
use kumite_game::bloody_roar::fight::br3::{GameImage, Machine};
use kumite_game::tobal2::fight::{Fight, Pick};
use std::collections::VecDeque;
use std::hint::black_box;
use std::path::Path;
use std::time::Instant;

/// The ticks a rollback simulates again at most (`kumite_net::MAX_PREDICTION`).
const ROLLBACK: usize = 8;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn hash(h: &mut u64, bytes: &[u8]) {
    for w in bytes.chunks(8) {
        let mut b = [0; 8];
        b[..w.len()].copy_from_slice(w);
        *h = (*h ^ u64::from_le_bytes(b)).wrapping_mul(0x0100_0000_01b3).rotate_left(23);
    }
}

fn row(name: &str, mut v: Vec<f64>) {
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q) as usize];
    println!("{name:<10} median {:>8.3} ms   p99 {:>8.3} ms   max {:>8.3} ms", at(0.5), at(0.99), at(1.0));
}

fn report(tick: Vec<f64>, save: Vec<f64>, load: Vec<f64>, back: Vec<f64>, h: u64) {
    println!("{} ticks, state hash {h:016x}", tick.len());
    row("tick", tick);
    row("save", save);
    row("load", load);
    row("rollback", back);
}

fn tobal2(root: &Path, frames: usize) {
    let (mut tick, mut save, mut load) = (vec![], vec![], vec![]);
    let mut h = 0xcbf2_9ce4_8422_2325;
    let mut pair = 0;
    while tick.len() < frames {
        let mut f = Fight::matchup(root, [Pick::first(pair % 10), Pick::first((pair + 3) % 10)]).expect("the fight");
        pair += 1;
        while f.ended < 60 && tick.len() < frames {
            let pads = [f.cpu_level(0, 2), f.cpu_level(1, 2)];
            let t = Instant::now();
            f.step(pads);
            tick.push(ms(t));
            let t = Instant::now();
            let kept = black_box((f.players.clone(), f.projectiles));
            save.push(ms(t));
            let t = Instant::now();
            f.players.clone_from(&kept.0);
            f.projectiles = kept.1;
            load.push(ms(t));
            for p in &f.players {
                for x in [p.pos.x, p.pos.y, p.face.x, p.face.y] {
                    hash(&mut h, &x.to_le_bytes());
                }
                for x in &p.pose.points {
                    hash(&mut h, &x.x.to_le_bytes());
                    hash(&mut h, &x.y.to_le_bytes());
                    hash(&mut h, &x.z.to_le_bytes());
                }
                hash(&mut h, &[p.hp as u8, p.id as u8, p.frame as u8, p.stun]);
            }
        }
    }
    // one load, then every tick again with its save
    let one: Vec<f64> = tick.iter().zip(&save).map(|(t, s)| t + s).collect();
    let back = one.windows(ROLLBACK).zip(&load).map(|(w, l)| l + w.iter().sum::<f64>()).collect();
    report(tick, save, load, back, h);
}

/// Rollback saves of BR3's 32 MiB: `now` is the last save, and `undo` what each save's written pages held before it.
struct Saves {
    now: Vec<u8>,
    undo: VecDeque<Vec<(usize, Box<[u8]>)>>,
    /// a 4-fighter fight's round wins at each save (they are not in the RAM)
    multi: VecDeque<Option<MultiState>>,
}

impl Saves {
    fn save(&mut self, m: &mut Machine) {
        let ram = &mut m.ram;
        let mut before = Vec::new();
        for p in ram.take_touched() {
            let page = p * PAGE..(p + 1) * PAGE;
            before.push((p, self.now[page.clone()].into()));
            self.now[page.clone()].copy_from_slice(&ram.bytes[page]);
        }
        self.undo.push_back(before);
        self.multi.push_back(m.multi.clone());
        if self.undo.len() > ROLLBACK {
            self.undo.pop_front();
            self.multi.pop_front();
        }
    }
    /// Back to the save before the `ROLLBACK` last ones.
    fn load(&mut self, m: &mut Machine) {
        let ram = &mut m.ram;
        for p in ram.take_touched() {
            let page = p * PAGE..(p + 1) * PAGE;
            ram.bytes[page.clone()].copy_from_slice(&self.now[page]);
        }
        m.multi = self.multi.front().cloned().flatten();
        self.multi.truncate(1);
        while let Some(before) = self.undo.pop_back() {
            for (p, old) in before {
                let page = p * PAGE..(p + 1) * PAGE;
                self.now[page.clone()].copy_from_slice(&old);
                ram.bytes[page].copy_from_slice(&old);
            }
        }
    }
}

/// The game's own AI plays every fighter, so a tick depends on the state alone and can be run again.
fn br3(root: &Path, demo: &str, frames: usize) {
    let demo = Demo::parse(demo).expect("the demo");
    let program = ["SLUS_202.12", "SLES_502.03"].iter().find_map(|n| std::fs::read(root.join("game").join(n)).ok()).expect("the program");
    let mut m = Machine::new(&program, Box::new(GameImage(root.to_path_buf()))).expect("the machine");
    let mut run = DemoRun::start(demo, &mut m);
    let mut step = move |m: &mut Machine| {
        run.step(m);
        m.sound_cmds.clear();
    };
    // the VS screen first: nothing is simulated behind it
    let mut live = 0;
    while live < 60 {
        step(&mut m);
        live += usize::from(m.screen == Screen::Fight && !m.draws3d.is_empty());
    }
    m.ram.take_touched();
    let mut saves = Saves { now: m.ram.bytes.clone(), undo: VecDeque::new(), multi: VecDeque::from([m.multi.clone()]) };
    let (mut tick, mut save, mut load, mut back) = (vec![], vec![], vec![], vec![]);
    let (mut h, mut pages) = (0xcbf2_9ce4_8422_2325, 0);
    for n in 0..frames {
        let t = Instant::now();
        step(&mut m);
        tick.push(ms(t));
        let t = Instant::now();
        saves.save(&mut m);
        save.push(ms(t));
        pages = pages.max(saves.undo.back().map_or(0, Vec::len));
        assert!(m.screen == Screen::Fight, "the fight ended at frame {n}");
        if n % 10 != 9 {
            continue;
        }
        let (mut first, mut again) = (0, 0);
        hash(&mut first, &m.ram.bytes);
        let whole = Instant::now();
        saves.load(&mut m);
        load.push(ms(whole));
        for _ in 0..ROLLBACK {
            step(&mut m);
            saves.save(&mut m);
        }
        back.push(ms(whole));
        hash(&mut again, &m.ram.bytes);
        assert_eq!(first, again, "frame {n} came out different after a rollback");
        hash(&mut h, &m.ram.bytes);
    }
    println!("at most {} KiB written in a tick, {} rollbacks, all exact", pages * PAGE / 1024, back.len());
    report(tick, save, load, back, h);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, game, root, rest @ ..] = &args[..] else { panic!("pak_speed tobal2|br3|br3x4 PACK [frames]") };
    let frames = rest.first().and_then(|n| n.parse().ok()).unwrap_or(3000);
    match game.as_str() {
        "tobal2" => tobal2(Path::new(root), frames),
        "br3" => br3(Path::new(root), "frames 1\nstart fight 1,2 1\ncpu 0\ncpu 1\nseed 7", frames),
        "br3x4" => br3(Path::new(root), "frames 1\nstart multi ffa 12,1,13,14 4\nseed 7\nvariety 2", frames),
        _ => panic!("no such game: {game}"),
    }
}
