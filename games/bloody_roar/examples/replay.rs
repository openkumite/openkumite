#![allow(clippy::needless_range_loop, clippy::too_many_arguments, clippy::type_complexity, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Headless replay check: re-simulates replay files and compares every checkpoint.
//!
//! Headless replay check: `replay ../okb_export FILE.okbr…` re-simulates each file as the app plays it back
//! (`session::replay::simulate`), compares every checkpoint and prints a summary per file; exit 0 when every file
//! plays in sync, 1 otherwise (2: usage).
//! `replay --trace ../okb_export FILE` (a replay or a `sim` / `fetest` STEPLOG step log): only the state hash after
//! every step on stdout (`frame hash`, as the STATEHASH trace), to diff across targets (game-state stage 7).
//! (A video of a replay: `openkumite BR2.pak --replay NAME --export-video --out FILE.mp4`.)

/// The trace of a replay or a step log: the lines `frame hash`, one per step, up to the end or the error.
async fn trace(assets: &bloody_roar_pak::assets::Assets, file: &[u8]) -> (String, Result<(), String>) {
    use bloody_roar_pak::session::{determinism_trace, hash, replay};
    let mut out = String::new();
    let mut put = |frame: u32, h: u64| {
        out += &determinism_trace::line(frame, h);
        out.push('\n');
    };
    let r = if determinism_trace::is_step_log(file) {
        match determinism_trace::StepLog::decode(file) {
            Ok(l) => determinism_trace::run(&l, assets, put).await.map(|_| ()),
            Err(e) => Err(e),
        }
    } else {
        match replay::Replay::decode(file) {
            Ok(r) => replay::simulate_async(assets, r, |s| put(s.frame, hash(s))).await.map(|_| ()),
            Err(e) => Err(e),
        }
    };
    (out, r)
}

fn main() {
    use bloody_roar_pak::session::replay::{simulate, Replay};
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // warnings on stderr (a replay of other game data: `replay::content_warning`)
    env_logger::Builder::new().parse_filters(&bloody_roar_pak::base::env::var("LOG").unwrap_or("warn".into())).init();
    let tracing = args.first().is_some_and(|a| a == "--trace");
    if tracing {
        args.remove(0);
    }
    if args.len() < 2 || tracing && args.len() != 2 {
        eprintln!("usage: replay EXPORT_DIR FILE.okbr…\n       replay --trace EXPORT_DIR FILE");
        std::process::exit(2);
    }
    let assets = bloody_roar_pak::assets::Assets::new(args[0].clone());
    if tracing {
        let (t, r) = match std::fs::read(&args[1]).map_err(|e| e.to_string()) {
            Ok(b) => pollster::block_on(trace(&assets, &b)),
            Err(e) => (String::new(), Err(e)),
        };
        print!("{t}");
        if let Err(e) = r {
            eprintln!("{}: FAIL: {e}", args[1]);
            std::process::exit(1);
        }
        return;
    }
    let mut bad = 0;
    for path in &args[1..] {
        let t = std::time::Instant::now();
        let r = match std::fs::read(path).map_err(|e| e.to_string()).and_then(|b| Replay::decode(&b).map(|r| (b.len(), r))) {
            Ok(x) => x,
            Err(e) => {
                println!("{path}: FAIL: {e}");
                bad += 1;
                continue;
            }
        };
        let (bytes, r) = r;
        let h = &r.header;
        let what = match &h.spec {
            Some(m) => format!(
                "{} {} vs {} stage {} {:?} rounds {}-{}",
                h.mode,
                bloody_roar_pak::assets::roster::code(m.chr[0]),
                bloody_roar_pak::assets::roster::code(m.chr[1]),
                m.stage,
                h.outcome,
                h.rounds[0],
                h.rounds[1]
            ),
            None => format!("{:?}", h.start.entry),
        };
        println!("{path}: {what}; engine {} v{}, {} steps (watched from {}), {} checkpoints, {bytes} bytes", r.engine, r.sim_version, h.frames, h.from, r.body.checks.len());
        match simulate(&assets, r, |_| {}) {
            Ok(s) => println!(
                "{path}: PASS: {} steps, {} checkpoints matched ({}), final hash {:016x}, {:.1} s",
                s.frames,
                s.checks,
                if s.strict { "full state + sync" } else { "sync only: another build" },
                s.hash,
                t.elapsed().as_secs_f64()
            ),
            Err(e) => {
                println!("{path}: FAIL: {e}");
                bad += 1;
            }
        }
    }
    std::process::exit(if bad > 0 { 1 } else { 0 });
}
