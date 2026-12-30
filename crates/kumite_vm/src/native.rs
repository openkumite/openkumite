use super::{dispatch, range, Host, MAX_MEMORY, NO_FOLDER, OK, UNSUPPORTED};
use anyhow::{anyhow, Result};
use std::{path::Path, time::Duration};
use wasmtime::{Cache, CacheConfig, Caller, Config, Engine, Extern, ExternType, Instance, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, Val};

/// A game stuck in one call is stopped after this many beats. Loading a match may take a while on a phone.
const BEATS: u64 = if cfg!(test) { 5 } else { 600 };
const BEAT: Duration = Duration::from_millis(100);

struct State<H> {
    host: H,
    reply: Vec<u8>,
    ticks: u64,
    limits: StoreLimits,
}

/// While this lives, an ARM processor makes every NaN the one the compiler would put in its place (0x7FC00000,
/// 0x7FF8000000000000): FPCR's "default NaN". The compiler's check of each result makes a game's step take three times
/// as long there. Other processors have no such switch: their code has the checks.
struct Nans(#[cfg(target_arch = "aarch64")] u64);

impl Nans {
    #[cfg(target_arch = "aarch64")]
    #[allow(unsafe_code)]
    fn same() -> Self {
        let before: u64;
        // SAFETY: the bit only changes which NaN this thread's operations make, which Rust leaves open
        unsafe {
            std::arch::asm!("mrs {}, fpcr", out(reg) before, options(nomem, nostack, preserves_flags));
            std::arch::asm!("msr fpcr, {}", in(reg) before | 1 << 25, options(nomem, nostack, preserves_flags));
        }
        Self(before)
    }
    #[cfg(not(target_arch = "aarch64"))]
    fn same() -> Self {
        Self()
    }
}

#[cfg(target_arch = "aarch64")]
impl Drop for Nans {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: as it was before `same`
        unsafe { std::arch::asm!("msr fpcr, {}", in(reg) self.0, options(nomem, nostack, preserves_flags)) }
    }
}

/// A game's code, compiled.
pub struct Code {
    engine: Engine,
    module: Module,
}

impl Code {
    /// `kept`: the folder where compiled code is kept for the next time.
    pub fn new(logic: &[u8], kept: Option<&Path>) -> Result<Self> {
        let mut config = Config::new();
        // (the same numbers on every processor, NaN's bits included: ARM makes the same NaN itself, [`Nans`])
        config.cranelift_nan_canonicalization(!cfg!(target_arch = "aarch64")).epoch_interruption(true);
        if let Some(folder) = kept {
            let mut c = CacheConfig::new();
            c.with_directory(folder);
            // (without it the game only starts more slowly)
            match Cache::new(c) {
                Ok(cache) => drop(config.cache(Some(cache))),
                Err(e) => log::warn!("The compiled game is not kept: {e:#}"),
            }
        }
        let engine = Engine::new(&config).map_err(error)?;
        let module = Module::new(&engine, logic).map_err(error)?;
        Ok(Self { engine, module })
    }
}

pub struct Vm<H: Host> {
    store: Store<State<H>>,
    instance: Instance,
}

fn error(e: wasmtime::Error) -> anyhow::Error {
    anyhow!("{e:#}")
}

fn memory<H: Host>(c: &mut Caller<'_, State<H>>) -> wasmtime::Result<Memory> {
    match c.get_export("memory") {
        Some(Extern::Memory(m)) => Ok(m),
        _ => Err(wasmtime::Error::msg("the game has no memory")),
    }
}

fn outside() -> wasmtime::Error {
    wasmtime::Error::msg("the game named memory it does not have")
}

/// Fill the game's memory (a WASI result).
fn put<H: Host>(c: &mut Caller<'_, State<H>>, at: i32, data: &[u8]) -> wasmtime::Result<i32> {
    let bytes = memory(c)?.data_mut(c);
    let r = range(at, data.len(), bytes.len()).ok_or_else(outside)?;
    bytes[r].copy_from_slice(data);
    Ok(OK)
}

fn link<H: Host>(engine: &Engine, module: &Module) -> wasmtime::Result<Linker<State<H>>> {
    let mut l = Linker::<State<H>>::new(engine);
    l.func_wrap("kumite", "call", |mut c: Caller<'_, State<H>>, ptr: i32, len: i32| -> wasmtime::Result<i32> {
        let (bytes, state) = memory(&mut c)?.data_and_store_mut(&mut c);
        let r = range(ptr, len as u32 as usize, bytes.len()).ok_or_else(outside)?;
        Ok(dispatch(&mut state.host, &bytes[r], &mut state.reply))
    })?;
    l.func_wrap("kumite", "reply", |mut c: Caller<'_, State<H>>, ptr: i32| -> wasmtime::Result<()> {
        let reply = std::mem::take(&mut c.data_mut().reply);
        put(&mut c, ptr, &reply).map(drop)
    })?;
    // every WASI call refuses, but the few below
    let wasi = "wasi_snapshot_preview1";
    l.allow_shadowing(true);
    for i in module.imports().filter(|i| i.module() == wasi) {
        if let ExternType::Func(ty) = i.ty() {
            l.func_new(wasi, i.name(), ty, |_, _, out| {
                out.iter_mut().for_each(|v| *v = Val::I32(UNSUPPORTED));
                Ok(())
            })?;
        }
    }
    l.func_wrap(wasi, "clock_time_get", |mut c: Caller<'_, State<H>>, _: i32, _: i64, at: i32| {
        let now = super::clock(c.data().ticks);
        put(&mut c, at, &now.to_le_bytes())
    })?;
    l.func_wrap(wasi, "random_get", |mut c: Caller<'_, State<H>>, at: i32, len: i32| -> wasmtime::Result<i32> {
        let bytes = memory(&mut c)?.data_mut(&mut c);
        let r = range(at, len as u32 as usize, bytes.len()).ok_or_else(outside)?;
        bytes[r].fill(0x5a);
        Ok(OK)
    })?;
    for name in ["environ_sizes_get", "args_sizes_get"] {
        l.func_wrap(wasi, name, |mut c: Caller<'_, State<H>>, a: i32, b: i32| {
            put(&mut c, a, &[0; 4])?;
            put(&mut c, b, &[0; 4])
        })?;
    }
    for name in ["environ_get", "args_get"] {
        l.func_wrap(wasi, name, |_: i32, _: i32| OK)?;
    }
    l.func_wrap(wasi, "fd_prestat_get", |_: i32, _: i32| NO_FOLDER)?;
    l.func_wrap(wasi, "proc_exit", |code: i32| -> wasmtime::Result<()> { Err(wasmtime::Error::msg(format!("the game stopped itself ({code})"))) })?;
    Ok(l)
}

impl<H: Host> Vm<H> {
    // (async as the browser's is)
    #[allow(clippy::unused_async)]
    pub async fn new(logic: &[u8], host: H) -> Result<Self> {
        Self::of(&Code::new(logic, None)?, host)
    }

    pub fn of(Code { engine, module }: &Code, host: H) -> Result<Self> {
        let state = State { host, reply: Vec::new(), ticks: 0, limits: StoreLimitsBuilder::new().memory_size(MAX_MEMORY).memories(1).tables(1).table_elements(1 << 20).build() };
        let mut store = Store::new(engine, state);
        store.limiter(|s| &mut s.limits);
        store.set_epoch_deadline(BEATS);
        let weak = engine.weak();
        std::thread::spawn(move || {
            while let Some(engine) = weak.upgrade() {
                engine.increment_epoch();
                drop(engine);
                std::thread::sleep(BEAT);
            }
        });
        let _nans = Nans::same();
        let instance = link(engine, module).and_then(|l| l.instantiate(&mut store, module)).map_err(error)?;
        let mut vm = Self { store, instance };
        if vm.instance.get_func(&mut vm.store, "_initialize").is_some() {
            vm.run("_initialize", None)?;
        }
        Ok(vm)
    }

    pub fn api(&mut self) -> Result<u32> {
        let f = self.instance.get_typed_func::<(), i32>(&mut self.store, "kumite_api").map_err(error)?;
        self.store.set_epoch_deadline(BEATS);
        let _nans = Nans::same();
        f.call(&mut self.store, ()).map(|v| v as u32).map_err(error)
    }

    pub fn run(&mut self, name: &str, size: Option<[f32; 2]>) -> Result<()> {
        self.store.set_epoch_deadline(BEATS);
        let _nans = Nans::same();
        let run = match size {
            None => self.instance.get_typed_func::<(), ()>(&mut self.store, name).and_then(|f| f.call(&mut self.store, ())),
            Some([w, h]) => self.instance.get_typed_func::<(f32, f32), ()>(&mut self.store, name).and_then(|f| f.call(&mut self.store, (w, h))),
        };
        run.map_err(error)
    }

    pub fn ticked(&mut self) {
        self.store.data_mut().ticks += 1;
    }

    pub fn host<R>(&mut self, f: impl FnOnce(&mut H) -> R) -> R {
        f(&mut self.store.data_mut().host)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // tests: a failure stops them
    use crate::{Host, Vm};
    use kumite_sdk::Call;

    #[derive(Default)]
    struct Log(Vec<String>);
    impl Host for Log {
        fn call(&mut self, call: Call) -> Option<Vec<u8>> {
            match call {
                Call::Log(s) => self.0.push(s.into()),
                Call::FileSize(_) => return Some(vec![1, 2, 3]),
                _ => return None,
            }
            Some(Vec::new())
        }
    }

    /// A game of these lines, its version right.
    fn vm(lines: &str) -> anyhow::Result<Vm<Log>> {
        let text = format!(
            r#"(module
            (import "kumite" "call" (func $call (param i32 i32) (result i32)))
            (import "kumite" "reply" (func $reply (param i32)))
            (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
            (import "wasi_snapshot_preview1" "clock_time_get" (func $clock (param i32 i64 i32) (result i32)))
            (import "wasi_snapshot_preview1" "fd_prestat_get" (func $folder (param i32 i32) (result i32)))
            (import "wasi_snapshot_preview1" "random_get" (func $random (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (func (export "kumite_start"))
            {lines})"#
        );
        pollster::block_on(Vm::new(&wat::parse_str(text)?, Log::default()))
    }
    const API: &str = r#"(func (export "kumite_api") (result i32) (i32.const 1))"#;

    fn tick(body: &str) -> anyhow::Result<Vm<Log>> {
        let mut v = vm(&format!(r#"{API} (func (export "kumite_tick") {body})"#))?;
        v.start()?;
        v.tick()?;
        Ok(v)
    }

    fn fails(body: &str, with: &str) {
        let e = tick(body).err().map(|e| format!("{e:#}")).unwrap_or_default();
        assert!(e.contains(with), "{body}: {e:?}");
    }

    #[test]
    fn a_game_calls_the_engine_and_takes_the_reply() {
        // Call::Log("hi"): variant 0, length 2
        let mut v = tick(r#"(i32.store (i32.const 8) (i32.const 0x69680200)) (drop (call $call (i32.const 8) (i32.const 4)))"#).unwrap();
        assert_eq!(v.host(|h| h.0.clone()), ["hi"]);
        // the reply's 3 bytes are read back
        let size = postcard::to_allocvec(&Call::FileSize("")).unwrap();
        assert_eq!(size.len(), 2);
        tick(&format!(
            r#"(i32.store (i32.const 8) (i32.const {}))
            (if (i32.ne (call $call (i32.const 8) (i32.const 2)) (i32.const 3)) (then unreachable))
            (call $reply (i32.const 16))
            (if (i32.ne (i32.load (i32.const 16)) (i32.const 0x030201)) (then unreachable))"#,
            size[0]
        ))
        .unwrap();
    }

    #[test]
    fn a_games_clock_is_its_ticks() {
        // (the first tick asks for the time again: it stands still; an hour and a tick, in nanoseconds)
        let now = "(drop (call $clock (i32.const 1) (i64.const 0) (i32.const 32))) (if (i64.ne (i64.load (i32.const 32)) (i64.const 3600016666666)) (then unreachable))";
        tick(&format!("{now} {now}")).unwrap();
        // asked for a folder, there is none: the library goes on, its file calls fail
        tick("(if (i32.ne (call $folder (i32.const 3) (i32.const 32)) (i32.const 8)) (then unreachable))").unwrap();
    }

    /// Every operation makes the same NaN on every processor, whatever NaNs it is given (computers online compare the
    /// games' numbers bit by bit).
    #[test]
    fn a_nan_has_the_same_bits_everywhere() {
        // (read from memory: the compiler cannot work them out; 32 on: a NaN of other bits, below 0, 48 on: -1)
        let load = "(i32.store (i32.const 32) (i32.const 0xFFA00001)) (i32.store (i32.const 48) (i32.const 0xBF800000))
            (i64.store (i32.const 64) (i64.const 0xFFF4000000000001)) (i64.store (i32.const 72) (i64.const 0xBFF0000000000000))";
        let (n, m) = ("(f32.load (i32.const 32))", "(f32.load (i32.const 48))");
        let (dn, dm) = ("(f64.load (i32.const 64))", "(f64.load (i32.const 72))");
        let check32 = |x: String| format!("(if (i32.ne (i32.reinterpret_f32 {x}) (i32.const 0x7FC00000)) (then unreachable))");
        let check64 = |x: String| format!("(if (i64.ne (i64.reinterpret_f64 {x}) (i64.const 0x7FF8000000000000)) (then unreachable))");
        let mut body = load.to_string();
        for op in ["add", "sub", "mul", "div", "min", "max"] {
            for (a, b) in [(n, m), (m, n), (n, n)] {
                body += &check32(format!("(f32.{op} {a} {b})"));
                body += &check32(format!("(f32x4.extract_lane 2 (f32x4.{op} (f32x4.splat {a}) (f32x4.splat {b})))"));
            }
            for (a, b) in [(dn, dm), (dm, dn), (dn, dn)] {
                body += &check64(format!("(f64.{op} {a} {b})"));
                body += &check64(format!("(f64x2.extract_lane 1 (f64x2.{op} (f64x2.splat {a}) (f64x2.splat {b})))"));
            }
        }
        for op in ["sqrt", "ceil", "floor", "trunc", "nearest"] {
            body += &check32(format!("(f32.{op} {n})"));
            body += &check64(format!("(f64.{op} {dn})"));
            body += &check32(format!("(f32x4.extract_lane 1 (f32x4.{op} (f32x4.splat {n})))"));
        }
        body += &check32(format!("(f32.sqrt {m})"));
        body += &check64(format!("(f64.sqrt {dm})"));
        body += &check32(format!("(f32.sub (f32.div {m} (f32.const 0)) (f32.div {m} (f32.const 0)))"));
        body += &check32(format!("(f32.demote_f64 {dn})"));
        body += &check64(format!("(f64.promote_f32 {n})"));
        tick(&body).unwrap();
        // a sign alone changes no other bit
        tick(&format!("{load} (if (i32.ne (i32.reinterpret_f32 (f32.neg {n})) (i32.const 0x7FA00001)) (then unreachable))")).unwrap();
    }

    #[test]
    fn a_bad_game_is_stopped_and_not_the_engine() {
        fails("(drop (call $call (i32.const 65530) (i32.const 100)))", "memory it does not have");
        fails("(drop (call $call (i32.const -1) (i32.const -1)))", "memory it does not have");
        fails("(drop (call $random (i32.const 65530) (i32.const 100)))", "memory it does not have");
        fails("(loop $l (br $l))", "interrupt");
        fails("unreachable", "unreachable");
        // more memory than allowed is refused, unknown calls and files too
        tick("(if (i32.ne (memory.grow (i32.const 20000)) (i32.const -1)) (then unreachable))").unwrap();
        tick("(i32.store (i32.const 8) (i32.const 99)) (if (i32.ne (call $call (i32.const 8) (i32.const 1)) (i32.const -1)) (then unreachable))").unwrap();
        let open = "(call $open (i32.const 3) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i64.const 0) (i64.const 0) (i32.const 0) (i32.const 0))";
        tick(&format!("(if (i32.ne {open} (i32.const 52)) (then unreachable))")).unwrap();
    }

    #[test]
    fn a_game_for_another_engine_is_refused() {
        let e = |r: anyhow::Result<Vm<Log>>| r.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(e(vm(r#"(func (export "kumite_api") (result i32) (i32.const 9))"#)).contains("version 9"));
        assert!(!e(vm("")).is_empty());
        assert!(!e(pollster::block_on(Vm::new(b"\0asm\x01\0\0\0", Log::default()))).is_empty());
        assert!(!e(pollster::block_on(Vm::new(b"junk", Log::default()))).is_empty());
    }
}
