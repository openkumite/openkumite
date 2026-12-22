//! What the game keeps between sessions, in the engine's saves: the memory card, the preferences, the NETWORK menu's
//! settings, the PS2 game's memory card.
use crate::fight::br3::memcard::{CardEntry, CardStore, MemoryCard};

fn text(name: &str) -> Option<String> {
    String::from_utf8(kumite_sdk::saved(name)?).ok()
}
fn put(name: &str, data: &[u8]) -> bool {
    let kept = kumite_sdk::save(name, data);
    if !kept {
        log::warn!("could not save the {name}");
    }
    kept
}

/// The PlayStation games' memory card file.
pub fn card() -> Option<Vec<u8>> {
    kumite_sdk::saved("card").filter(|b| b.len() <= 1 << 20)
}
pub fn store_card(file: &[u8]) -> bool {
    put("card", file)
}
pub fn prefs() -> Option<String> {
    text("prefs")
}
pub fn store_prefs(text: Option<String>) {
    if let Some(text) = text {
        put("prefs", text.as_bytes());
    }
}
pub fn net() -> Option<String> {
    text("net").filter(|t| t.len() <= 16 << 10)
}
pub fn store_net(text: &str) {
    put("net", text.as_bytes());
}

/// The PS2 game's card in slot 1; a write counts once it is kept.
pub struct Card(MemoryCard);
impl Card {
    pub fn load() -> Self {
        Self(kumite_sdk::saved("card").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
    }
    fn change(&mut self, f: impl FnOnce(&mut MemoryCard) -> bool) -> bool {
        let mut next = self.0.clone();
        let kept = f(&mut next) && serde_json::to_vec(&next).is_ok_and(|b| put("card", &b));
        if kept {
            self.0 = next;
        }
        kept
    }
}
impl CardStore for Card {
    fn list(&self, dir: &str) -> Option<Vec<CardEntry>> {
        self.0.list(dir)
    }
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.read(path)
    }
    fn write(&mut self, path: &str, bytes: &[u8]) -> bool {
        self.change(|c| c.write(path, bytes))
    }
    fn make_dir(&mut self, path: &str) -> bool {
        self.change(|c| c.make_dir(path))
    }
    fn remove(&mut self, path: &str) -> bool {
        self.change(|c| c.remove(path))
    }
}
