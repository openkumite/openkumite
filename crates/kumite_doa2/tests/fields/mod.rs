//! The traces' named fields (doa2core re/ctrace.py, re/ftrace.py) into commands::Side / Fight.
#![allow(clippy::unwrap_used, clippy::panic, dead_code)]

use kumite_doa2::commands::{Fight, Input, Ring, Side};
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
