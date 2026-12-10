//! The traces' named fields (doa2core re/ctrace.py, re/ftrace.py) into commands::Side / Fight.
#![allow(clippy::unwrap_used, clippy::panic, dead_code)]

use kumite_doa2::commands::{Fight, Input, Ring, Side, Was};
use serde_json::Value;

/// An entry's "out" as re/compact.py stores it (only what changed, `{index: value}`, nested) put back on its input.
pub fn patched(base: &Value, patch: &Value) -> Value {
    let Value::Object(p) = patch else { return patch.clone() };
    let mut v = base.clone();
    for (k, x) in p {
        let at = match &mut v {
            Value::Array(a) => k.parse::<usize>().ok().and_then(|i| a.get_mut(i)),
            Value::Object(o) => o.get_mut(k),
            _ => None,
        };
        let at = at.unwrap_or_else(|| panic!("patch {k} has no place"));
        *at = patched(at, x);
    }
    v
}

/// A ring as the traces list it: 16 x (frames, held, new, mash), then the newest index.
pub fn ring(v: &Value) -> Ring {
    let r: Vec<u16> = v.as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u16).collect();
    let mut ring = Ring { newest: r[64] as u8, ..Ring::default() };
    for (e, v) in ring.at.iter_mut().zip(r.chunks(4)) {
        *e = Input { frames: v[0], held: v[1], new: v[2], mash: v[3] };
    }
    ring
}

pub fn side(names: &[String], v: &[Value], ring: Ring) -> Side {
    let mut s = Side { ring, ..Side::default() };
    for (k, x) in names.iter().zip(v) {
        let n = x.as_i64().unwrap();
        match k.as_str() {
            "chr" => s.chr = n as u8,
            "b2" => s.b2 = n as u8,
            "health" => s.health = n as u16,
            "b26" => s.b26 = n as u16,
            "gd40" => s.gd40 = n as u16,
            "fb90" => s.fb90 = n as u8,
            "b0" => s.b0 = n as u8,
            "b59" => s.b59 = n as u8,
            "gdc8" => s.gdc8 = n as u16,
            "gdb0" => s.gdb0 = n as u16,
            "gd00" => s.gd00 = n as u16,
            "gd08" => s.gd08 = n as u16,
            "gd10" => s.gd10 = n as u16,
            "gd18" => s.gd18 = n as u16,
            "gd38" => s.gd38 = n as u8,
            "gd50" => s.gd50 = n as u16,
            "gd58" => s.gd58 = n as u8,
            "gd60" => s.gd60 = n as u8,
            "gd68" => s.gd68 = n as u8,
            "gb98" => s.gb98 = n as u32,
            "g70" => s.g70 = n as u16,
            "fac0" => s.fac0 = n as u16,
            "gcb0" => s.gcb0 = n as u8,
            "gcf8" => s.gcf8 = n as u16,
            "held" => s.held = n as u16,
            "before" => s.before = n as u16,
            "pressed" => s.pressed = n as u16,
            "mash" => s.mash = n as u16,
            "action" => s.action = n as u16,
            "next" => s.next = n as u16,
            "b32" => s.b32 = n as u8,
            "state" => s.state = n as u8,
            "b34" => s.b34 = n as u8,
            "b35" => s.b35 = n as u8,
            "b37" => s.b37 = n as u8,
            "b39" => s.b39 = n as u8,
            "b3a" => s.b3a = n as i8,
            "b3b" => s.b3b = n as u8,
            "b41" => s.b41 = n as u8,
            "b42" => s.b42 = n as u8,
            "b44" => s.b44 = n as u8,
            "b48" => s.b48 = n as u8,
            "b4a" => s.b4a = n as u8,
            "b4b" => s.b4b = n as u8,
            "b50" => s.b50 = n as u16,
            "b5a" => s.b5a = n as u8,
            "b5b" => s.b5b = n as u8,
            "b62" => s.b62 = n as u8,
            "f10" => s.f10 = f32::from_bits(n as u32),
            "facing" => s.facing = n as u8,
            "gbd0" => s.gbd0 = n as u32,
            "gd8" => s.gd8 = n as u16,
            "gbe0" => s.gbe0 = n as u32,
            "gf8" => s.gf8 = n as i32,
            "gc00" => s.gc00 = n as i32,
            "gc10" => s.gc10 = n as i32,
            "gc38" => s.gc38 = n as u8,
            "gc40" => s.gc40 = n as u8,
            "g48" => s.g48 = n as u16,
            "g50" => s.g50 = n as u16,
            "gc58" => s.gc58 = n as u8,
            "gc60" => s.gc60 = n as u8,
            "gc68" => s.gc68 = n as u8,
            "g78" => s.g78 = n as u16,
            "g80" => s.g80 = n as u16,
            "g90" => s.g90 = n as i16,
            "g98" => s.g98 = n as i16,
            "ga0" => s.ga0 = n as u8,
            "gcb8" => s.gcb8 = n as i16,
            "gcc0" => s.gcc0 = n as i16,
            "gcc8" => s.gcc8 = n as u8,
            "gcd0" => s.gcd0 = n as u8,
            "count" => s.count = n as i8,
            "gd30" => s.gd30 = n as u8,
            "gd48" => s.gd48 = n as u16,
            "gd70" => s.gd70 = n as u8,
            "gd78" => s.gd78 = n as u8,
            "gd80" => s.gd80 = n as i16,
            "gd98" => s.gd98 = n as i16,
            "gda0" => s.gda0 = n as u8,
            "gdd0" => s.gdd0 = f32::from_bits(n as u32),
            "x2e78" => s.x2e78 = n as u8,
            "fc00" => s.fc00 = n as u8,
            "f9a2" => s.f9a2 = n as u8,
            "e3a8" => s.e3a8 = n as u8,
            "e248" => s.e248 = n as u8,
            q if q.starts_with("queue") => s.queue[usize::from(q.as_bytes()[5] - b'0')] = n as u16,
            other => panic!("field {other}"),
        }
    }
    s
}

pub fn fight(names: &[String], v: &[Value], sides: [Side; 2]) -> Fight {
    let mut f = Fight { sides, ..Fight::default() };
    for (k, x) in names.iter().zip(v) {
        let n = x.as_i64().unwrap();
        match k.as_str() {
            "c84" => f.c84 = n as u8,
            "mode" => f.mode = n as u8,
            "c8a" => f.c8a = n as u8,
            "d91" => f.d91 = n as u8,
            "d92" => f.d92 = n as u8,
            "e45a" => f.e45a = n as u8,
            "e452" => f.e452 = n as u8,
            "e4e1" => f.e4e1 = n as u8,
            "dbe8" => f.dbe8 = n as i32,
            "dbec" => f.dbec = n as i32,
            "dbf0" => f.dbf0 = n as i32,
            "dbf4" => f.dbf4 = n as i32,
            "action" => f.action = n as u16,
            "x5b1a10" => f.x5b1a10 = n as u8,
            "ef60" => f.ef60 = n as u8,
            "db90" => f.db90 = n as u32,
            "dd7c" => f.dd7c = n as u16,
            "e460" => f.e460 = n as u16,
            e if e.starts_with("e51") => f.e51[usize::from_str_radix(&e[3..], 16).unwrap() / 2] = n as u16,
            "e4dc" => f.e4dc = n as u8,
            "dd54" => f.dd54 = n as u8,
            "dd4c" => f.dd4c = n as u8,
            "e4e4" => f.e4e4 = n as u8,
            "e2e2" => f.e2e2 = n as u8,
            "e34d" => f.e34d = n as u8,
            "e358" => f.e358 = n as u8,
            "ed7d" => f.ed7d = n as u8,
            "dda2" => f.dda2 = n as i16,
            "dda4" => f.dda4 = n as u16,
            "dd7a" => f.dd7a = n as i8,
            "dd7b" => f.dd7b = n as i8,
            "ee28" => f.ee28 = n as i32,
            other => panic!("field {other}"),
        }
    }
    f
}

/// The RAM a unit trace (doa2core re/utrace.py) holds: its ranges, each unit's input (the first whole, then runs
/// against the one before) and its output (runs against its input).
pub struct Ram(pub std::collections::BTreeMap<u32, u8>);

impl Ram {
    /// Puts `[addr, hex]` runs (or a `{addr: hex}` whole dump) on this RAM.
    pub fn put(&mut self, v: &Value) {
        let mut put = |a: &str, h: &str| {
            let a = u32::from_str_radix(a, 16).unwrap();
            for (i, b) in (0..h.len()).step_by(2).enumerate() {
                self.0.insert(a + i as u32, u8::from_str_radix(&h[b..b + 2], 16).unwrap());
            }
        };
        match v {
            Value::Object(m) => m.iter().for_each(|(a, h)| put(a, h.as_str().unwrap())),
            Value::Array(runs) => runs.iter().for_each(|r| put(r[0].as_str().unwrap(), r[1].as_str().unwrap())),
            _ => panic!("ram {v}"),
        }
    }
    pub fn u8(&self, a: u32) -> u8 {
        self.0.get(&a).copied().unwrap_or(0)
    }
    pub fn u16(&self, a: u32) -> u16 {
        u16::from_le_bytes([self.u8(a), self.u8(a + 1)])
    }
    pub fn u32(&self, a: u32) -> u32 {
        u32::from_le_bytes([self.u8(a), self.u8(a + 1), self.u8(a + 2), self.u8(a + 3)])
    }

    /// The fight as commands::Fight names it (the fields the state machines and the move start use; others 0).
    pub fn fight(&self) -> Fight {
        let mut f = Fight::default();
        for p in 0..2u32 {
            let b = 0x48C310 + 0x68 * p;
            let (h, w) = (|o: u32| self.u16(o + 2 * p), |o: u32| self.u8(o + p));
            let s = &mut f.sides[p as usize];
            let r = 0x3B8478 + 0x82 * p;
            s.ring.newest = self.u8(r + 0x80);
            for (i, e) in s.ring.at.iter_mut().enumerate() {
                let e0 = r + 8 * i as u32;
                *e = Input { frames: self.u16(e0), held: self.u16(e0 + 2), new: self.u16(e0 + 4), mash: self.u16(e0 + 6) };
            }
            (s.b0, s.chr, s.b2, s.f10) = (self.u8(b), self.u8(b + 1), self.u8(b + 2), f32::from_bits(self.u32(b + 0x10)));
            (s.b14, s.b1c, s.health, s.b22, s.b26, s.b2c) = (self.u32(b + 0x14), self.u32(b + 0x1C), self.u16(b + 0x20), self.u16(b + 0x22), self.u16(b + 0x26), self.u16(b + 0x2C));
            (s.action, s.next, s.b32, s.state, s.b34, s.b35, s.b37) =
                (self.u16(b + 0x2E), self.u16(b + 0x30), self.u8(b + 0x32), self.u8(b + 0x33), self.u8(b + 0x34), self.u8(b + 0x35), self.u8(b + 0x37));
            (s.b39, s.b3a, s.b3b, s.b3c, s.b3f, s.b41, s.b42, s.b43, s.b44) =
                (self.u8(b + 0x39), self.u8(b + 0x3A) as i8, self.u8(b + 0x3B), self.u8(b + 0x3C), self.u8(b + 0x3F), self.u8(b + 0x41), self.u8(b + 0x42), self.u8(b + 0x43), self.u8(b + 0x44));
            (s.b45, s.b46, s.b48, s.b4a, s.b4b, s.b4e, s.b50) = (self.u8(b + 0x45), self.u8(b + 0x46), self.u8(b + 0x48), self.u8(b + 0x4A), self.u8(b + 0x4B), self.u16(b + 0x4E), self.u16(b + 0x50));
            (s.b52, s.b54, s.b59, s.b5a, s.b5b, s.b60, s.b61, s.b62) =
                (self.u8(b + 0x52), self.u8(b + 0x54), self.u8(b + 0x59), self.u8(b + 0x5A), self.u8(b + 0x5B), self.u8(b + 0x60), self.u8(b + 0x61), self.u8(b + 0x62));
            for (was, at) in [(&mut s.was, 0x5AE4D0), (&mut s.was2, 0x5AE5A0)] {
                let c = at + 0x68 * p;
                *was = Was {
                    b3b: self.u8(c + 0x3B),
                    state: self.u8(c + 0x33),
                    action: self.u16(c + 0x2E),
                    b14: self.u32(c + 0x14),
                    b1c: self.u32(c + 0x1C),
                    b2c: self.u16(c + 0x2C),
                    b64: self.u8(c + 0x64),
                };
            }
            (s.fa80, s.faa8, s.fac0, s.fac8, s.fb30, s.fb38, s.fb40, s.fd00) = (h(0x64FA80), h(0x64FAA8), h(0x64FAC0), h(0x64FAC8), h(0x64FB30), h(0x64FB38), h(0x64FB40), h(0x64FD00));
            (s.fae0, s.fae8, s.fb08, s.fb18, s.fb28, s.fb48, s.fb58, s.fb68, s.fb78) =
                (w(0x64FAE0), w(0x64FAE8), w(0x64FB08), w(0x64FB18), w(0x64FB28) as i8, w(0x64FB48), w(0x64FB58), w(0x64FB68), w(0x64FB78));
            (s.fba0, s.fba8, s.fbb0, s.fbb8, s.fbf0, s.fbf8, s.fc00, s.fc10, s.fc98, s.fca0, s.fcf0) =
                (w(0x64FBA0), w(0x64FBA8), w(0x64FBB0), w(0x64FBB8), w(0x64FBF0), w(0x64FBF8), w(0x64FC00), w(0x64FC10), w(0x64FC98), w(0x64FCA0), w(0x64FCF0));
            (s.x2e70, s.x2e78, s.x2e80, s.x2ea0, s.x2eb8, s.e310) = (w(0x652E70), w(0x652E78), w(0x652E80), w(0x652EA0), w(0x652EB8), w(0x64E310));
            s.gb98 = self.u32(0x64DB98 + 4 * p);
            let fl = |a: u32| [0, 4, 8].map(|o| f32::from_bits(self.u32(a + o)));
            (s.b18, s.b38, s.b58, s.pos, s.x770) = (self.u32(b + 0x18), self.u8(b + 0x38), self.u8(b + 0x58), fl(b + 4), fl(0x5AE770 + 16 * p));
            s.f9a2 = self.u8(0x48F9A2 + p);
            (s.fa90, s.fbd0) = (self.u32(0x64FA90 + 4 * p), self.u8(0x64FBD0 + 2 * p));
            (s.fad0, s.fb70, s.fbe0, s.fc40, s.fc50, s.fc58, s.fc90) = (w(0x64FAD0), w(0x64FB70), w(0x64FBE0), w(0x64FC40), w(0x64FC50), w(0x64FC58), w(0x64FC90));
            (s.x2e88, s.x2e90, s.x2e98) = (w(0x652E88), w(0x652E90), w(0x652E98));
            let half = u32::from(s.b61 & 0xFE) ^ 2;
            (s.e350, s.x12d0) = (self.u16(0x64E350 + 4 * p + half), self.u16(0x4912D0 + 10 * p + half) as i16);
            let r = 0x4FADC8 + 0x30 * p;
            (s.h00, s.h16, s.h24, s.h28, s.h2c) = (self.u8(r), self.u16(r + 0x16), self.u32(r + 0x24), self.u8(r + 0x28), self.u8(r + 0x2C));
        }
        (f.fa70, f.x2eb2, f.e4d5, f.e5a9, f.ef5c, f.rng) = (self.u16(0x64FA70), self.u8(0x652EB2), self.u8(0x64E4D5), self.u8(0x64E5A9), self.u32(0x64EF5C), self.u32(0x64F9E8));
        (f.e45c, f.fd08, f.e460) = (f32::from_bits(self.u32(0x64E45C)), f32::from_bits(self.u32(0x64FD08)), self.u16(0x64E460));
        for (i, e) in f.e51.iter_mut().enumerate() {
            *e = self.u16(0x64E510 + 2 * i as u32);
        }
        f.e45a = self.u8(0x64E45A);
        (f.e2e0, f.e32d) = (self.u8(0x64E2E0 + u32::from(self.u8(0x64E34E))), self.u8(0x64E32D));
        (f.e4e1, f.e2e2, f.e34d, f.e358, f.ef60, f.db90) = (self.u8(0x64E4E1), self.u8(0x64E2E2), self.u8(0x64E34D), self.u8(0x64E358), self.u8(0x64EF60), self.u32(0x64DB90));
        f
    }
}
