//! Files the player shares: a replay given away or taken in.
pub struct Kind {
    pub name: &'static str,
    pub ext: &'static str,
}
pub const REPLAY: Kind = Kind { name: "OpenKumite replay", ext: "okreplay" };

/// Where it went (None: the player changed their mind).
pub fn save(name: &str, kind: &Kind, bytes: &[u8]) -> anyhow::Result<Option<String>> {
    kumite_sdk::share_file(name, kind.name, kind.ext, bytes).map_err(anyhow::Error::msg)
}

/// The files the player picks arrive with a later tick ([`kumite_sdk::Event::File`]).
pub fn open(kind: &Kind) {
    kumite_sdk::choose_files(kind.name, kind.ext);
}
