//! Computers joined for the game's own messages: the engine finds them and carries the bytes, what they say is the
//! game's affair.
use super::{call, Call};
use serde::{Deserialize, Serialize};

/// How they find each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Meet<'a> {
    /// All who say the same room at the same server ([`super::Preferences::server`]).
    Room { server: &'a str, room: &'a str },
    /// The others come to this computer's port.
    Host { port: u16 },
    /// To the one at HOST:PORT.
    Join { address: &'a str },
    /// The first two who say the same room. They reach each other over their own network, or through the STUN and TURN
    /// (with its user and password) servers named here: no others are asked.
    Pair { server: &'a str, room: &'a str, stun: Option<&'a str>, turn: Option<(&'a str, &'a str, &'a str)> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    /// Somebody is there; the number names them from now on.
    Joined(u32),
    Left(u32),
    Got {
        peer: u32,
        sure: bool,
        #[serde(with = "super::whole")]
        data: Vec<u8>,
    },
    /// Nobody can come any more, and why.
    Failed(String),
}

/// [`Call::NetOpen`]
pub fn open(meet: Meet) -> Result<u64, String> {
    super::ask::<Result<u64, String>>(&Call::NetOpen(meet)).unwrap_or_else(|| Err("not possible here".into()))
}
/// [`Call::NetSend`]
pub fn send(peer: u32, sure: bool, data: &[u8]) {
    call(&Call::NetSend { peer, sure, data });
}
pub fn take() -> Vec<Event> {
    super::ask(&Call::NetTake).unwrap_or_default()
}
pub fn close() {
    call(&Call::NetClose);
}
