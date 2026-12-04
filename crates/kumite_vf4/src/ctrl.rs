//! The command recognizer: a fighter's CTRL bytecode (`gameplay/ctrl_<costume>.bin.json`), run every frame over a
//! 64-frame pad history (interpreter 0x19b168, per-frame pipeline 0x198d80 in SLUS_203.23; docs/ctrl_vm.md; Evolution's handlers
//! `rctc_*`, dispatched by the table at 0x548828 of SLUS_206.16). Its
//! output is a motion request word (F+0x5c). Ported from vf4conv's gallery (ctrl_vm.js); list mode (cancel lists)
//! and the timed scripts are not there yet.

use serde_json::Value;
use std::collections::BTreeMap;

const RING: usize = 64;
// pad bits as the game samples them: G 1, P 2, K 4; directions side-relative: forward 0x10, back 0x20, down 0x40,
// up 0x80
const FWD: u32 = 0x10;
const BACK: u32 = 0x20;
const D594: u32 = 0x80;
const D596: u32 = 0x40;
/// hold-counter table 0x390c88 {counter index, acc mask, direction}
const HOLD: [[u32; 3]; 16] = [
    [0, 0, 0],
    [1, 8, 0],
    [2, 32, 0],
    [3, 128, 0],
    [4, 8192, 0],
    [5, 512, 0],
    [6, 2048, 0],
    [7, 32768, 0],
    [0, 2, 128],
    [0, 2, 64],
    [0, 2, 512],
    [0, 2, 256],
    [0, 2, 384],
    [0, 2, 640],
    [0, 2, 320],
    [0, 2, 576],
];

fn expand(m: u32) -> u32 {
    (m & 0xff) | if m & 0x100 != 0 { FWD } else { 0 } | if m & 0x200 != 0 { BACK } else { 0 } | if m & 0x400 != 0 { D594 } else { 0 } | if m & 0x800 != 0 { D596 } else { 0 }
}

fn bit_of(i: u32) -> u32 {
    match i {
        0..=7 => 1 << i,
        8 => FWD,
        9 => BACK,
        10 => D594,
        11 => D596,
        _ => 0,
    }
}

#[derive(Clone, Copy, Default, Debug)]
struct Entry {
    flags: u32,
    raw: u32,
    rel: u32,
    sticky: u32,
    newp: u32,
    cnt: [i32; 9],
    dir: u32,
    events: u32,
    any_dir: i32,
}

#[derive(Clone, Debug)]
struct Ins {
    op: i32,
    imm: [u32; 3],
    args: Vec<u32>,
}

/// The script (shared by both sides when they are the same character).
#[derive(Debug, Default)]
pub struct Script {
    code: BTreeMap<u32, Ins>,
    entry: u32,
    /// the script a caught attack runs (`rct_main` 0x1f4af8: the stance's entry +8, the catch's bits in the acc)
    reversal: Option<u32>,
}

impl Script {
    pub fn new(v: &Value) -> Self {
        let sec = &v["sections"][0];
        let arg = |a: &Value| a.as_u64().or_else(|| a["target"].as_u64()).or_else(|| a["id"].as_u64()).unwrap_or(0) as u32;
        let code = sec["code"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| {
                let imm = [0, 1, 2].map(|k| i["imm"][k].as_u64().unwrap_or(0) as u32);
                Some((i["off"].as_u64()? as u32, Ins { op: i["op"].as_i64()? as i32, imm, args: i["args"].as_array().into_iter().flatten().map(arg).collect() }))
            })
            .collect();
        Self { code, entry: sec["entries"][0].as_u64().unwrap_or(0) as u32, reversal: sec["entries"][2].as_u64().map(|e| e as u32) }
    }
}

/// What the scripts read of a fighter (its struct's fields) on this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct View {
    pub motion_id: u32,
    pub frame: i32,
    pub len: i32,
    pub crouch: bool,
    pub side: usize,
    pub ko: bool,
    pub female: bool,
    pub char_id: u32,
    pub attacking: bool,
    pub active: bool,
    pub airborne: bool,
    pub down: bool,
    pub back_turned: bool,
    pub hit_start: i32,
    pub hit_end: i32,
    pub recovery_end: i32,
    pub dist: f32,
    pub throw_hit: bool,
    /// the opponent stands, walks, guards or attacks (op 48)
    pub upright: bool,
}

impl View {
    pub fn field(&self, off: u32, c197: u32) -> u32 {
        match off {
            8 => self.motion_id,
            10 => self.frame as u32,
            0x12 | 0x2e8 | 0x2f0 => self.len as u32,
            0x18 => (u32::from(self.crouch) * 0x10) | ((self.side as u32) * 0x20) | (u32::from(self.ko) * 0x400) | (u32::from(self.female) * 0x4000),
            0x20 => {
                u32::from(self.attacking && self.active)
                    | (u32::from(self.attacking && !self.active) * 4)
                    | (u32::from(self.airborne) * 0x40)
                    | (u32::from(self.down) * 0x400)
                    | (u32::from(self.crouch) * 0x2000)
            }
            0x10c => u32::from(self.throw_hit),
            0x197 => c197,
            0x1ec => u32::from(self.back_turned),
            // (Evolution's motion fields: F+0x2d4 hit_start, 0x2d6 hit_end, 0x2d8 recovery_end)
            0x2ea | 0x2d4 => self.hit_start as u32,
            0x2d6 => self.hit_end as u32,
            0x2d8 => self.recovery_end as u32,
            0x2ec => self.hit_end as u32,
            0x2ee => self.recovery_end as u32,
            _ => 0,
        }
    }
}

/// One fighter's recognizer state (cloned with the fight: rollback-safe).
#[derive(Clone, Debug)]
pub struct Vm {
    ring: [Entry; RING],
    head: usize,
    follow: Option<u32>,
    resume_at: i32,
    prev_held: u32,
    stored: u32,
    stored_at: usize,
    span: usize,
    c197: u32,
    /// the throw a grab makes when it connects (F+0x1fc, `rctc_nage_set` 0x1ef970; `rcc_attack_hit_sub_nage`
    /// 0x1f9100 requests it)
    pub nage: u32,
    /// the reversal a catch keeps (`rctc_kaeshi_set` 0x1efee0: F+0x324)
    pub kaeshi: u32,
}

impl Default for Vm {
    fn default() -> Self {
        Self { ring: [Entry::default(); RING], head: 0, follow: None, resume_at: 0, prev_held: 0, stored: 0, stored_at: 0, span: 0, c197: 0, nage: 0, kaeshi: 0 }
    }
}

fn s16(v: u32) -> i32 {
    v as u16 as i16 as i32
}

impl Vm {
    fn newest(&self) -> usize {
        (self.head + RING - 1) % RING
    }

    /// Sampling (0x198eb0): the pad's held, pressed and released bits, the sticky direction, the hold counters.
    fn sample(&mut self, pad: u32, crouch: bool) -> Entry {
        let prev = self.ring[self.newest()];
        let held = pad & 0xff;
        let mut e = Entry { raw: held, newp: held & !self.prev_held, rel: self.prev_held & !held, ..Entry::default() };
        let abs = if held & FWD != 0 { 0x100 } else { 0 } | if held & BACK != 0 { 0x200 } else { 0 } | if held & D594 != 0 { 0x400 } else { 0 } | if held & D596 != 0 { 0x800 } else { 0 };
        let mut st = held;
        if held & 0x30 == 0 {
            st |= prev.sticky & 0x30;
        }
        if held & 0xc0 == 0 {
            st |= prev.sticky & 0xc0;
        }
        e.sticky = st;
        e.dir = (held | abs) & 0x3c0;
        let (p, k, g) = (held & 2 != 0, held & 4 != 0, held & 1 != 0);
        let combos = [false, p && !k && !g, k && !p && !g, g && !p && !k, p && k && !g, p && g && !k, k && g && !p, p && k && g];
        e.any_dir = if held & 0xf0 != 0 { prev.any_dir + 1 } else { 0 };
        e.cnt[0] = if held & 0xf0 != 0 && held & 0xf0 == prev.raw & 0xf0 { prev.cnt[0] + 1 } else { i32::from(held & 0xf0 != 0) };
        let mut ev = 0;
        if held & 0xf0 != 0 {
            ev |= 1;
        } else if prev.raw & 0xf0 != 0 {
            ev |= 2;
        }
        const EVB: [u32; 8] = [0, 4, 0x10, 0x40, 0x1000, 0x100, 0x400, 0x4000];
        for i in 1..8 {
            if combos[i] {
                e.cnt[i] = prev.cnt[i] + 1;
                ev |= EVB[i];
            } else if prev.cnt[i] > 0 {
                e.cnt[i] = if prev.events & (EVB[i] << 1) != 0 { 0 } else { prev.cnt[i] };
                ev |= EVB[i] << 1;
            }
        }
        e.events = ev;
        // counters and direction keep their value on the release frame
        if ev & 2 != 0 {
            e.cnt[0] = prev.cnt[0];
            e.dir = prev.dir;
            e.any_dir = prev.any_dir;
        }
        e.flags = if crouch { 0x10 } else { 0 };
        self.prev_held = held;
        self.ring[self.head] = e;
        self.head = (self.head + 1) % RING;
        e
    }

    /// A branch record's input condition `idx` on the newest frame (table 0x5161e8: 1..9 not holding a button set,
    /// 10..17 pressing one, 32..39 holding one; 0 none). shortcut: the direction conditions (18..31, 40..53) never
    /// pass; port them with the table's direction values
    pub fn input(&self, idx: u8) -> bool {
        const SETS: [u32; 9] = [7, 0x30, 2, 4, 1, 6, 3, 5, 7];
        const PRESS: [u32; 8] = [2, 4, 1, 6, 3, 5, 7, 8];
        let e = self.ring[self.newest()];
        match idx {
            0 => true,
            1..=9 => e.raw & SETS[usize::from(idx - 1)] == 0,
            10..=17 => e.newp & 0xf == PRESS[usize::from(idx - 10)],
            32..=39 => e.raw & 0xf == PRESS[usize::from(idx - 32)],
            _ => false,
        }
    }

    /// One frame (0x1998b0 / 0x199a18): `pad` side-relative; `busy` in a motion only a follow-up may cancel,
    /// `locked` no command at all. The request word, if one.
    pub fn frame(&mut self, s: &Script, pad: u32, me: &View, opp: &View, busy: bool, locked: bool) -> Option<u32> {
        let e = self.sample(pad, me.crouch);
        if locked {
            (self.follow, self.resume_at, self.stored) = (None, 0, 0);
            return None;
        }
        // press combining: a press is withheld one frame and merged with the next frame's presses
        let mut b = e.newp & 0xf;
        self.span = self.newest();
        if self.stored != 0 {
            b |= self.stored;
            self.stored = 0;
            self.span = self.stored_at;
        } else if b != 0 && b != 7 && b != 0xf {
            self.stored = b;
            self.stored_at = self.newest();
            b = 0;
        }
        if !busy && self.resume_at == 0 {
            self.follow = None;
        }
        // resume a buffered follow-up when the motion reaches the stored frame
        if let (Some(at), true) = (self.follow, self.resume_at != 0) {
            let fr = me.frame + 1;
            if fr < self.resume_at && fr < me.len {
                return None;
            }
            self.follow = None;
            self.resume_at = 0;
            return self.run(s, at, 0, me, opp);
        }
        if busy && self.follow.is_none() {
            return None;
        }
        let scr = self.follow.unwrap_or(s.entry);
        // G handling (0x19a458): G alone, and P / K pressed while holding G (throws)
        if b == 1 {
            if let Some(r) = self.run(s, scr, 1, me, opp) {
                return Some(r);
            }
        }
        if e.raw & 1 != 0 && b & 6 != 0 && !busy {
            if let Some(r) = self.run(s, scr, (b & 6) | 0x100_0000, me, opp) {
                return Some(r);
            }
        }
        // triggers on the newest frame: releases, button presses, direction change (0x19a0d8)
        if e.events & 0xa2aa != 0 {
            if let Some(r) = self.run(s, scr, e.events | 0x800_0000, me, opp) {
                return Some(r);
            }
        }
        if b != 0 {
            if let Some(r) = self.run(s, scr, b, me, opp) {
                return Some(r);
            }
        }
        if e.dir != 0 && (e.newp | e.rel) & 0xf0 != 0 {
            return self.run(s, scr, 0, me, opp);
        }
        None
    }

    /// A caught attack's reversal (`rct_main` 0x1f4ac8): the request the stance's reversal script makes of the
    /// catch's bits (`rcc_kaeshi_check`'s F+0x280).
    pub fn reversal(&mut self, s: &Script, bits: u32, me: &View, opp: &View) -> Option<u32> {
        self.run(s, s.reversal?, bits, me, opp)
    }

    /// One run of the interpreter (0x19b168) from `pc` with the accumulator `acc`.
    fn run(&mut self, s: &Script, pc: u32, acc: u32, me: &View, opp: &View) -> Option<u32> {
        #[derive(Clone, Copy)]
        struct Snap {
            cur: usize,
            held: u32,
            press: u32,
            last: u32,
            tol: u32,
            tolcnt: i32,
            window: i32,
            flags: u32,
        }
        let newest = self.newest();
        let e = self.ring[newest];
        let mut v = Snap { cur: newest, held: e.raw & 0xf0, press: e.newp & 0xf0, last: e.raw & 0xf0, tol: 0, tolcnt: 0, window: 0, flags: e.flags };
        let (mut pc, mut acc) = (pc, acc);
        let mut stack: Vec<(bool, u32, Snap)> = Vec::new();
        let mut req: Option<u32> = None;
        let span_len = (newest + RING - self.span) % RING;
        // 0: go on, 1/2: request made, 3/4: end, 5: request (class 0x12)
        for _ in 0..4000 {
            let ins = s.code.get(&pc)?;
            let (op, im) = (ins.op, ins.imm);
            let a = |i: usize| ins.args.get(i).copied().unwrap_or(0);
            let imm8 = im[0] as u8 as i8 as i32;
            let imm16 = (im[1] | (im[2] << 8)) & 0xffff;
            let mut r = 0;
            // the fail / step / accept moves of the matcher
            macro_rules! fail {
                () => {{
                    match stack.pop() {
                        Some((restore, alt, snap)) => {
                            pc = alt;
                            if restore {
                                v = snap;
                            }
                            0
                        }
                        None => 3,
                    }
                }};
            }
            macro_rules! step {
                () => {{
                    if v.window <= 0 || v.cur == usize::MAX {
                        fail!()
                    } else {
                        v.window -= 1;
                        v.cur = (v.cur + RING - 1) % RING;
                        let h = self.ring[v.cur];
                        v.flags = h.flags;
                        v.held = h.raw & 0xf0;
                        let in_span = (newest + RING - v.cur) % RING <= span_len;
                        // a P / K press older than the trigger aborts
                        if !in_span && h.newp & 6 != 0 {
                            fail!()
                        } else {
                            v.press = h.newp & 0xf0;
                            0
                        }
                    }
                }};
            }
            macro_rules! accept {
                ($n:expr) => {{
                    v.last = v.held;
                    v.tol = 0;
                    v.tolcnt = 0;
                    pc += $n;
                    0
                }};
            }
            macro_rules! mismatch {
                () => {{
                    if v.held == v.last {
                        step!()
                    } else if v.tol == 0 {
                        fail!()
                    } else if v.tol == v.last {
                        if v.tolcnt < 1 || v.held & !v.tol != 0 {
                            fail!()
                        } else {
                            v.tolcnt -= 1;
                            v.tol = v.held;
                            v.last = v.held;
                            step!()
                        }
                    } else if v.held == 0 {
                        v.last = 0;
                        step!()
                    } else if v.held & !v.tol != 0 {
                        fail!()
                    } else {
                        v.tol = v.held;
                        v.last = v.held;
                        v.tolcnt -= 1;
                        step!()
                    }
                }};
            }
            let field = |who: &View, off: u32| who.field(off, self.c197);
            match op {
                0 => r = 3,
                1 => {
                    self.follow = Some(a(0));
                    self.resume_at = 0;
                    r = 3;
                }
                2 | 3 => {
                    req = Some(a(0));
                    self.resume_at = 0;
                    r = if op == 2 { 1 } else { 2 };
                }
                4 => r = if v.held == expand(imm16) { accept!(4) } else { mismatch!() },
                5 => {
                    v.tol = expand(imm16);
                    v.tolcnt = imm8;
                    pc += 4;
                    if !(v.held == v.last || v.held & !v.tol == 0) {
                        r = fail!();
                    }
                }
                6 => r = if v.held & bit_of(im[0]) != 0 { accept!(4) } else { mismatch!() },
                7 => r = if v.held & bit_of(im[0]) == 0 { accept!(4) } else { mismatch!() },
                8 => {
                    let t = expand(imm16);
                    r = if v.press == 0 {
                        step!()
                    } else if v.press == t && v.held == t {
                        accept!(4)
                    } else {
                        fail!()
                    }
                }
                9 => {
                    r = if v.press != 0 && v.press & bit_of(im[0]) != 0 { accept!(4) } else { step!() };
                }
                10 | 11 => {
                    if stack.len() < 32 {
                        stack.push((op == 10, a(0), v));
                    }
                    pc += 8;
                }
                12 => {
                    self.follow = Some(a(0));
                    pc += 8;
                }
                13 => {
                    v.window = imm8;
                    pc += 4;
                }
                14 => {
                    self.follow = Some(pc + 4);
                    self.resume_at = 0x7fff;
                    pc += 4;
                }
                15 | 71 | 64 => {
                    self.follow = None;
                    self.resume_at = 0;
                    pc += 4;
                }
                16 => {
                    let val = s16(field(me, a(0)).wrapping_add(imm16));
                    pc += 8;
                    if me.frame + 1 < val {
                        self.follow = Some(pc);
                        self.resume_at = val;
                        r = if req.is_some() { 1 } else { 4 };
                    } else if self.follow == Some(pc) {
                        self.follow = None;
                    }
                }
                17 => {
                    let val = s16(field(me, a(0)).wrapping_add(imm16));
                    pc += 8;
                    if val < me.frame + 1 {
                        r = fail!();
                    }
                }
                18 | 25 | 37 | 58 | 63 | 72 => {
                    // (37: a meter's bits the game has none of here; 58, 63, 72: no effect on the request)
                    if op == 37 {
                        r = fail!();
                    } else {
                        pc += 4;
                    }
                }
                19 => pc = a(0),
                20 => {
                    if acc == a(0) {
                        pc += 8;
                    } else {
                        r = fail!();
                    }
                }
                21 => pc = if acc == a(0) { a(1) } else { pc + 12 },
                22 => {
                    if acc < a(0) {
                        r = fail!();
                    } else {
                        pc += 8;
                    }
                }
                23 => {
                    if acc > a(0) {
                        r = fail!();
                    } else {
                        pc += 8;
                    }
                }
                24 => {
                    let st = self.ring[v.cur].sticky;
                    pc = if st & FWD != 0 {
                        a(0)
                    } else if st & BACK != 0 {
                        a(1)
                    } else {
                        a(2)
                    };
                }
                26 => pc += 12,
                27..=30 => {
                    let who = if op >= 29 { opp } else { me };
                    let set = field(who, a(0)) & (1 << (im[0] & 31)) != 0;
                    if (op == 27 || op == 29) == set {
                        pc += 8;
                    } else {
                        r = fail!();
                    }
                }
                31 => {
                    acc = field(me, a(0));
                    pc += 8;
                }
                32 => {
                    if a(0) == 0x197 {
                        self.c197 = acc & 0xff;
                    }
                    pc += 8;
                }
                33 => {
                    acc = field(opp, a(0));
                    pc += 8;
                }
                34 | 47 | 73 | 74 => pc += 8,
                35 => {
                    if me.dist > f32::from_bits(a(0)) {
                        r = fail!();
                    } else {
                        pc += 8;
                    }
                }
                36 => {
                    if me.dist < f32::from_bits(a(0)) {
                        r = fail!();
                    } else {
                        pc += 8;
                    }
                }
                // meter-gated moves (a resource not modelled)
                38 => r = fail!(),
                39 => {
                    if acc & (1 << (im[0] & 31)) != 0 {
                        pc += 4;
                    } else {
                        r = fail!();
                    }
                }
                40 => {
                    if acc & (1 << (im[0] & 31)) == 0 {
                        pc += 4;
                    } else {
                        r = fail!();
                    }
                }
                41 => pc = if acc & a(0) != 0 { a(1) } else { pc + 12 },
                42 => pc = if acc & a(0) != 0 { pc + 12 } else { a(1) },
                43 | 44 | 65 => {
                    let t = HOLD.get(im[0] as usize).copied().unwrap_or(HOLD[0]);
                    let h = self.ring[v.cur];
                    let c = h.cnt.get(t[0] as usize).copied().unwrap_or(0);
                    let n = imm16 as i32;
                    let ok = if op == 65 {
                        acc & t[1] != 0 && c > 0 && c <= n && if im[0] < 8 { im[0] != 3 || c >= 2 } else { c + n >= h.any_dir && h.dir == t[2] }
                    } else {
                        acc & t[1] != 0 && n <= c && (im[0] < 8 || h.dir == t[2])
                    };
                    if op == 43 {
                        if ok {
                            pc += 4;
                        } else {
                            r = fail!();
                        }
                    } else {
                        pc = if ok { a(0) } else { pc + 8 };
                    }
                }
                45 => {
                    req = Some(0x1200_0000u32.wrapping_add(a(0)));
                    r = 5;
                }
                46 => {
                    req = Some(a(0));
                    r = 1;
                }
                48 => {
                    if opp.upright {
                        pc += 4;
                    } else {
                        r = fail!();
                    }
                }
                // Evolution's rctc_kaeshi_set (VF4's 49 set F+0x330)
                49 => {
                    self.kaeshi = a(0);
                    r = 1;
                }
                50 => {
                    if self.ring[v.cur].cnt[0] < me.frame {
                        r = fail!();
                    } else {
                        pc += 4;
                    }
                }
                // (Shun's drinks: none drunk)
                51 => {
                    if imm8 <= 0 {
                        pc += 4;
                    } else {
                        r = fail!();
                    }
                }
                52 => {
                    acc = a(0);
                    pc += 8;
                }
                53 => {
                    acc = acc.wrapping_add(a(0));
                    pc += 8;
                }
                // ring edge distances: no ring edge near (99 m)
                54 | 56 => {
                    pc += 8;
                    if 99.0 > f32::from_bits(a(0)) {
                        r = fail!();
                    }
                }
                55 | 57 => {
                    pc += 8;
                    if 99.0 < f32::from_bits(a(0)) {
                        r = fail!();
                    }
                }
                // rctc_nage_set: the grab (+4) is requested, the throw (+8) kept for its hit (the direct throw when
                // F+0x1d4 has the slot's bit is skipped under 0x747f90 & 0x100, set in every saved state)
                59 => {
                    req = Some(a(0));
                    self.nage = a(1);
                    self.follow = (a(2) != 0).then_some(a(2));
                    self.resume_at = 0;
                    r = 1;
                }
                60 | 61 => {
                    if (op == 60) == me.female {
                        req = Some(a(0));
                        r = 1;
                    } else {
                        pc += 8;
                    }
                }
                62 => {
                    if me.char_id == im[0] {
                        req = Some(a(0));
                        r = 1;
                    } else {
                        pc += 8;
                    }
                }
                66 | 67 => {
                    r = if v.flags & (1 << (im[0] & 31)) != 0 {
                        pc += 4;
                        0
                    } else {
                        step!()
                    };
                }
                68 => pc = if me.motion_id as i32 == s16(imm16) { a(0) } else { pc + 8 },
                69 => {
                    if self.ring[v.cur].sticky & bit_of(im[0]) != 0 {
                        pc += 4;
                    } else {
                        r = fail!();
                    }
                }
                70 => {
                    if v.held & BACK != 0 {
                        pc += 4;
                    } else {
                        r = fail!();
                    }
                }
                // Evolution's (SLUS_206.16 table 0x548828): rctc_wazanum 0x1eef80, _if 0x1eeed0, _lr 0x1eee30 note
                // the move's number (0x325520: the CPU's memory, the training lists) and go on
                75 => pc += 4,
                76 | 77 => pc += 8,
                _ => return None,
            }
            match r {
                3 | 4 => return req,
                0 => {}
                _ => return req,
            }
        }
        None
    }
}

/// What a request word (F+0x5c) asks for (docs/move_input.md): high byte the class. Classes 1 stand / crouch and 4
/// guard are the engine's own handling (None); 2 movement (dashes, evades: basic table rows); 3 jump; 0x14 rolls;
/// 0, 5 (throw), 0x0e, 0x12 a global motion id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Basic(usize),
    Motion(u32),
}

pub fn resolve(word: u32) -> Option<Request> {
    let (cls, fl, n) = (word >> 24, (word >> 16) & 0xff, word & 0xffff);
    match cls {
        0 => (n != 0).then_some(Request::Motion(n)),
        2 => {
            let d = fl & 7;
            if fl & 0x20 != 0 {
                if fl & 8 != 0 {
                    return Some(Request::Basic(if d == 5 { 36 } else { 32 }));
                }
                return Some(Request::Basic(match d {
                    3 => 23,
                    4 => 24,
                    5 => 25,
                    _ => 22,
                }));
            }
            (fl & 0x10 != 0).then_some(Request::Basic(if d == 4 { 27 } else { 26 }))
        }
        3 => Some(if n != 0 { Request::Motion(n & 0x1fff) } else { Request::Basic(if fl & 4 != 0 { 40 } else { 39 }) }),
        0x14 => Some(if n != 0 {
            Request::Motion(n & 0x1fff)
        } else {
            Request::Basic(if fl & 1 != 0 {
                77
            } else if fl & 2 != 0 {
                78
            } else if fl & 4 != 0 {
                79
            } else {
                80
            })
        }),
        5 | 0x0e | 0x12 => Some(Request::Motion(n & 0x1fff)),
        _ => None,
    }
}
