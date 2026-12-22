#![allow(clippy::needless_range_loop, clippy::too_many_arguments, clippy::type_complexity, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `br3demo DATA DEMO`: a BR3 demo (`fight::br3::demo`) played on the ported game from the install `DATA`, headless
//! (fast). Prints what the run went through: its screens, movies and fights.
//!
//! Engine addition (a tool).

#[cfg(any(target_arch = "wasm32", target_os = "android"))]
fn main() {}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn main() {
    desktop::main();
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
mod desktop {
    use bloody_roar_pak::fight::br3::demo::{DemoRun, Event};
    use bloody_roar_pak::fight::br3::{GameFiles, Machine};
    use std::path::PathBuf;

    /// The install's files (the game's names in lower case; the movies); no memory card (one in memory).
    struct Install(PathBuf);

    impl GameFiles for Install {
        fn read(&self, name: &str) -> Option<Vec<u8>> {
            std::fs::read(self.0.join("game/image00").join(name.to_ascii_uppercase())).ok()
        }
        fn movie(&self, name: &str) -> Option<Vec<u8>> {
            std::fs::read(self.0.join("movies").join(format!("{}.PSS", name.to_ascii_uppercase()))).ok()
        }
    }

    const USAGE: &str = "br3demo DATA DEMO";

    pub(super) fn main() {
        env_logger::Builder::new().parse_filters(&std::env::var("OKB_BR3LOG").unwrap_or_else(|_| "warn".into())).init();
        let args: Vec<String> = std::env::args().skip(1).collect();
        let [data, demo] = &args[..] else { fail(USAGE) };
        let data = PathBuf::from(data);
        let demo = std::fs::read_to_string(demo)
            .map_err(|e| format!("{demo}: {e}"))
            .and_then(|t| bloody_roar_pak::fight::br3::demo::Demo::parse(&t).map_err(|e| format!("{demo}: {e}")))
            .unwrap_or_else(|e| fail(&e));
        let program = bloody_roar_pak::assets::br3::read_program(&data).unwrap_or_else(|e| fail(&format!("{}: {e}", data.display())));
        let mut m = Machine::new(&program, Box::new(Install(data.clone()))).unwrap_or_else(|e| fail(&e));
        if let Some(w) = std::env::var("OKB_BR3WATCH").ok().and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()) {
            bloody_roar_pak::fight::br3::ram::WATCH.store(w, std::sync::atomic::Ordering::Relaxed);
        }
        // OKB_BR3NANWATCH=lo,hi: the first NaNs written there logged with their backtraces (a debug switch, as br3vm's)
        if let Ok(v) = std::env::var("OKB_BR3NANWATCH") {
            let r: Vec<u32> = v.split(',').filter_map(|x| u32::from_str_radix(x.trim_start_matches("0x"), 16).ok()).collect();
            if r.len() == 2 {
                bloody_roar_pak::fight::br3::ram::NAN_WATCH_LO.store(r[0], std::sync::atomic::Ordering::Relaxed);
                bloody_roar_pak::fight::br3::ram::NAN_WATCH_HI.store(r[1], std::sync::atomic::Ordering::Relaxed);
            }
        }
        let t0 = std::time::Instant::now();
        let mut run = DemoRun::start(demo, &mut m);
        while run.running() {
            run.step(&mut m);
            m.sound_cmds.clear();
        }
        for e in &run.events {
            match e {
                Event::Screen(f, s) => println!("{f:>7} screen {s:?}"),
                Event::Movie(f, n) => println!("{f:>7} movie {n}"),
            }
        }
        println!("{} frames in {:.1} s: {} fights, movies {:?}", run.frame, t0.elapsed().as_secs_f64(), run.fights(), run.movies());
        let missing: Vec<String> = m.unported_calls.keys().map(|a| format!("{a:#x}")).collect();
        if !missing.is_empty() {
            println!("not ported: {}", missing.join(" "));
        }
    }

    fn fail(why: &str) -> ! {
        eprintln!("br3demo: {why}\nusage: {USAGE}");
        std::process::exit(2)
    }
}
