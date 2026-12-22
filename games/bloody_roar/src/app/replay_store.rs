//! The replay files: the store, its rotation, import.
//!
//! Engine addition.
//!
//! The replays among the game's saves (`r_<date><time><fighters>`). Each finished match is added (`Store::add`), then
//! the rotation keeps the newest `KEEP_LAST` and every KEEP-marked one. The list reads the headers (`Store::list`,
//! newest first). EXPORT and IMPORT go through the engine's file dialogs; a recording the store has already is not
//! added again.

use crate::session::replay::{Header, Replay};

/// Match files kept besides the KEEP-marked ones.
pub const KEEP_LAST: usize = 20;

/// A replay of the store, as the list shows it.
#[derive(Clone, Debug)]
pub struct Item {
    /// its save's name
    pub key: String,
    pub header: Header,
    /// when it was written (seconds since 1970; 0 when unknown)
    pub written: u64,
}

/// The list's order: newest first (the header's time, then when it was written, then the name).
pub fn sort_newest(items: &mut [Item]) {
    items.sort_by(|a, b| (b.header.time, b.written, &b.key).cmp(&(a.header.time, a.written, &a.key)));
}

/// The rotation: the items beyond the newest `keep` that are not KEEP-marked, oldest first.
pub fn rotated_out(items: &[Item], keep: usize) -> Vec<String> {
    let mut v: Vec<&Item> = items.iter().filter(|i| !i.header.keep).collect();
    v.sort_by(|a, b| (a.header.time, a.written, &a.key).cmp(&(b.header.time, b.written, &b.key)));
    let n = v.len().saturating_sub(keep);
    v[..n].iter().map(|i| i.key.clone()).collect()
}

/// `<date>-<time UTC>_<P1>-<P2>`, e.g. `20231114-221320_YUG-ALI` (no extension).
pub fn base_name(r: &Replay) -> String {
    let (y, mo, d, h, mi, s) = utc(r.header.time);
    let sides = r
        .header
        .spec
        .map(|m| m.chr.map(|c| if (c as usize) < crate::assets::roster::SELECTABLE { crate::assets::roster::code(c) } else { "X" }))
        .map(|[a, b]| format!("_{a}-{b}"))
        // a team battle (engine addition): its four codes
        .or_else(|| r.header.team.map(|t| format!("_{}", t.chr.map(|c| if (c as usize) < crate::assets::roster::SELECTABLE { crate::assets::roster::code(c) } else { "X" }).join("-"))));
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}{}", sides.unwrap_or_default())
}

/// A replay's name as its save's: `r_`, then its letters and digits, small (at most 28 with four fighters: a save's name
/// has 32).
fn save_name(base: &str) -> String {
    PREFIX.chars().chain(base.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase())).collect()
}

/// Seconds since 1970 as the UTC date and time (year, month, day, hour, minute, second).
pub fn utc(t: u64) -> (i64, u32, u32, u32, u32, u32) {
    // days to the civil date (H. Hinnant's algorithm)
    let z = (t / 86_400) as i64 + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    let s = (t % 86_400) as u32;
    (y, m, d, s / 3600, s / 60 % 60, s % 60)
}

/// An imported file's replay: every check of a replay file (a newer one is refused with its message), then
/// marked KEEP (an imported replay is older than the newest matches; the rotation would drop it at once).
pub fn import(bytes: &[u8]) -> Result<Replay, String> {
    let mut r = Replay::decode(bytes)?;
    r.header.keep = true;
    Ok(r)
}

/// The same recording (its name and KEEP mark aside): the version, when it was saved, its part and every step.
pub fn same(a: &Replay, b: &Replay) -> bool {
    let (x, y) = (&a.header, &b.header);
    (a.sim_version, x.time, x.frames, x.from, x.fight_from) == (b.sim_version, y.time, y.frames, y.from, y.fight_from) && (a.body.inputs == b.body.inputs && a.body.checks == b.body.checks)
}

/// What an IMPORT did with a file.
#[derive(Debug, PartialEq, Eq)]
pub enum Imported {
    /// added under this name
    Added(String),
    /// the store has it already (under this name)
    There(String),
}

impl Store {
    /// IMPORT of a file's bytes: validated in full (`import`), then added unless the store has the same recording.
    pub fn import(&mut self, bytes: &[u8]) -> Result<Imported, String> {
        let r = import(bytes)?;
        let (h, items) = (&r.header, self.list());
        let like = items.iter().filter(|i| (i.header.time, i.header.frames, i.header.from) == (h.time, h.frames, h.from));
        for i in like {
            if self.read(&i.key).and_then(|b| Replay::decode(&b)).is_ok_and(|o| same(&o, &r)) {
                return Ok(Imported::There(i.key.clone()));
            }
        }
        self.add(&r).map(Imported::Added)
    }
}

/// The replay with a new name (trimmed; empty = none) or KEEP mark, re-encoded (the header is checked again).
pub fn edit(bytes: &[u8], f: impl FnOnce(&mut Header)) -> Result<Vec<u8>, String> {
    let mut r = Replay::decode(bytes)?;
    f(&mut r.header);
    if let Some(n) = &mut r.header.name {
        *n = n.trim().to_string();
    }
    if r.header.name.as_ref().is_some_and(|n| n.is_empty()) {
        r.header.name = None;
    }
    let b = r.encode();
    Replay::decode_header(&b)?;
    Ok(b)
}

/// The replay files' extension outside the game.
pub const EXT: &str = "okbr";
/// What a replay's save starts with.
const PREFIX: &str = "r_";

#[derive(Clone, Copy)]
pub struct Store;

impl Store {
    /// The replays, newest first.
    pub fn list(&self) -> Vec<Item> {
        let mut v: Vec<Item> = kumite_sdk::saves()
            .into_iter()
            .filter(|n| n.starts_with(PREFIX))
            .filter_map(|key| {
                let (_, _, header) = Replay::decode_header(&self.read(&key).ok()?).ok()?;
                Some(Item { key, header, written: 0 })
            })
            .collect();
        sort_newest(&mut v);
        v
    }

    pub fn read(&self, key: &str) -> Result<Vec<u8>, String> {
        let b = kumite_sdk::saved(key).filter(|_| key.starts_with(PREFIX)).ok_or_else(|| format!("no replay {key:?}"))?;
        if b.len() > crate::session::replay::MAX_BYTES {
            return Err(format!("larger than {} bytes", crate::session::replay::MAX_BYTES));
        }
        Ok(b)
    }

    pub fn write(&mut self, key: &str, b: &[u8]) -> Result<(), String> {
        if kumite_sdk::save(key, b) {
            Ok(())
        } else {
            Err("no room to keep it".into())
        }
    }

    pub fn remove(&mut self, key: &str) -> Result<(), String> {
        kumite_sdk::remove_save(key);
        Ok(())
    }

    /// A new replay under a name of its own, then the rotation; its name.
    pub fn add(&mut self, r: &Replay) -> Result<String, String> {
        let there = kumite_sdk::saves();
        let base = save_name(&base_name(r));
        let key = std::iter::once(base.clone()).chain((2..).map(|k| format!("{base}{k}"))).find(|n| !there.contains(n)).unwrap_or(base);
        self.write(&key, &r.encode())?;
        for old in rotated_out(&self.list(), KEEP_LAST) {
            self.remove(&old)?;
        }
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend::options::Prefs;
    use crate::session::replay::Recorder;
    use crate::session::{GameState, SessionStart};

    #[test]
    fn utc_dates() {
        assert_eq!(utc(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(utc(1_700_000_000), (2023, 11, 14, 22, 13, 20));
        assert_eq!(utc(951_782_400), (2000, 2, 29, 0, 0, 0));
        assert_eq!(utc(1_793_491_199), (2026, 10, 31, 23, 59, 59));
    }

    fn replay(time: u64) -> Replay {
        Recorder::new(&SessionStart::default(), Prefs::default(), [0, 1]).replay(&GameState::default(), time)
    }

    /// The engine's saves, in memory.
    fn engine() {
        let mut kept = std::collections::BTreeMap::<String, Vec<u8>>::new();
        kumite_sdk::set_handler(move |c| match c {
            kumite_sdk::Call::Saves => postcard::to_allocvec(&kept.keys().collect::<Vec<_>>()).ok(),
            kumite_sdk::Call::SaveRead(n) => kept.get(n).cloned(),
            kumite_sdk::Call::SaveWrite { name, data } => {
                assert!(name.len() <= 32 && name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_'), "{name}");
                kept.insert(name.into(), data.into());
                Some(vec![])
            }
            kumite_sdk::Call::SaveRemove(n) => kept.remove(n).map(|_| vec![]),
            _ => None,
        });
    }

    /// The rotation keeps the newest 20 and every KEEP-marked one; other saves are left alone.
    #[test]
    fn rotation_keeps_last_and_marked() {
        engine();
        let mut st = Store;
        assert!(kumite_sdk::save("card", b"a card") && kumite_sdk::save("r_junk", b"not a replay"));
        for k in 0..30u64 {
            let mut r = replay(1_000 + k);
            r.header.keep = k == 2 || k == 25;
            st.add(&r).expect("saved");
        }
        let mut left: Vec<(u64, bool)> = st.list().iter().map(|i| (i.header.time - 1_000, i.header.keep)).collect();
        left.sort();
        // (25 is marked: 20 more)
        let want: Vec<(u64, bool)> = std::iter::once((2, true)).chain((9..30).map(|k| (k, k == 25))).collect();
        assert_eq!(left, want);
        assert!(kumite_sdk::saved("card").is_some() && kumite_sdk::saved("r_junk").is_some());
        // the same second twice: another name
        assert_eq!(st.add(&replay(1_029)).unwrap(), "r_197001010017092");
        assert_eq!(save_name("20231114-221320_YUG-ALI-BAK-ULI").len(), 28);
    }

    /// A replay of an earlier build (a `.br2r` fixture) imported is listed.
    #[test]
    fn an_earlier_replay_file_is_listed() {
        engine();
        let old = include_bytes!("../../../../crates/kumite_game/src/bloody_roar/session/fixtures/menu_v1.br2r");
        assert!(matches!(Store.import(old), Ok(Imported::Added(_))));
        assert_eq!(Store.list().len(), 1);
    }

    /// The list is newest first; the rotation drops the oldest unmarked beyond `keep`, whatever the order given.
    #[test]
    fn list_order_and_rotation() {
        let item = |key: &str, time: u64, written: u64, keep: bool| {
            let mut header = Header { time, keep, ..Default::default() };
            header.frames = 0;
            Item { key: key.into(), header, written }
        };
        let mut v = vec![item("b", 10, 5, false), item("a", 30, 0, true), item("c", 10, 7, false), item("d", 20, 0, false), item("e", 5, 0, false)];
        sort_newest(&mut v);
        assert_eq!(v.iter().map(|i| i.key.as_str()).collect::<Vec<_>>(), ["a", "d", "c", "b", "e"]);
        assert_eq!(rotated_out(&v, 2), ["e", "b"]);
        assert_eq!(rotated_out(&v, 0), ["e", "b", "c", "d"]);
        assert!(rotated_out(&v, 4).is_empty());
    }

    /// KEEP and RENAME written back to the file; a name too long or a damaged file is refused.
    #[test]
    fn edit_header() {
        let b = replay(5).encode();
        let k = edit(&b, |h| h.keep = true).unwrap();
        let (_, _, h) = Replay::decode_header(&k).unwrap();
        assert!(h.keep && h.name.is_none());
        let n = edit(&k, |h| h.name = Some("  MY BEST KO  ".into())).unwrap();
        let (_, _, h) = Replay::decode_header(&n).unwrap();
        assert_eq!((h.keep, h.name.as_deref()), (true, Some("MY BEST KO")));
        let n = edit(&n, |h| h.name = Some("   ".into())).unwrap();
        assert!(Replay::decode_header(&n).unwrap().2.name.is_none());
        let max = crate::session::replay::MAX_NAME;
        assert!(edit(&b, |h| h.name = Some("A".repeat(max))).is_ok());
        assert!(edit(&b, |h| h.name = Some("A".repeat(max + 1))).is_err());
        let mut bad = b.clone();
        bad[20] ^= 1;
        assert!(edit(&bad, |h| h.keep = true).is_err());
    }

    /// IMPORT takes only valid files this build plays (marked KEEP); damaged, foreign and newer files are refused
    /// with their reason.
    #[test]
    fn import_validates() {
        let r = replay(7);
        let ok = import(&r.encode()).expect("valid");
        assert!(ok.header.keep);
        assert!(import(b"").is_err() && import(b"PK\x03\x04 a zip").is_err_and(|e| e.contains("not a replay")));
        let mut b = r.encode();
        let n = b.len();
        b[n - 1] ^= 0xFF;
        assert!(import(&b).is_err_and(|e| e.contains("damaged")));
        let mut newer = r.clone();
        newer.sim_version = crate::session::SIM_VERSION + 1;
        assert_eq!(import(&newer.encode()).unwrap_err(), format!("recorded with a newer version (v{}), update the game", crate::session::SIM_VERSION + 1));
        let mut truncated = r.encode();
        truncated.truncate(truncated.len() / 2);
        assert!(import(&truncated).is_err());
        // the same recording again (renamed, its mark changed): already there, nothing added; another one is
        engine();
        let mut st = Store;
        assert!(matches!(st.import(&r.encode()), Ok(Imported::Added(_))) && st.import(b"junk").is_err());
        let again = edit(&r.encode(), |h| h.name = Some("COPY".into())).unwrap();
        assert!(matches!(st.import(&again), Ok(Imported::There(_))));
        assert!(matches!(st.import(&replay(9).encode()), Ok(Imported::Added(_))));
        assert!(st.list().len() == 2 && st.list().iter().all(|i| i.header.keep));
        assert!(st.read("card").is_err() && st.read("").is_err());
    }
}
