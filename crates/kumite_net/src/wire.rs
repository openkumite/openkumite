//! The real sockets behind a game pak's own network play (`kumite_sdk::net`). The game is not trusted: it reaches the
//! others in its rooms, those who come to this computer's port, or the one address the player joins.
use crate::lockstep::webrtc::Room;
use crate::transport::{PeerId, PeerState, WebRtcSocket};
use anyhow::{bail, ensure, Context, Result};
use kumite_sdk::net::{Event, Meet};
#[cfg(not(browser))]
use std::net::{SocketAddr, UdpSocket};

const MAX_PEERS: usize = 32;
/// The longest message, and the longest that is one UDP packet.
const MAX_SURE: usize = 1 << 18;
const MAX_PACKET: usize = 1 << 14;
/// Messages a tick: a game says a few to each player.
const MAX_SENDS: u32 = 512;

enum Socket {
    Rtc(Box<WebRtcSocket>, Vec<PeerId>),
    #[cfg(not(browser))]
    Udp {
        socket: UdpSocket,
        peers: Vec<SocketAddr>,
        guest: bool,
    },
}

pub struct Wire {
    socket: Socket,
    sends: u32,
    failed: bool,
}

impl Wire {
    /// `game`: whose rooms these are, apart from the other games'.
    pub fn open(game: &str, meet: Meet) -> Result<Self> {
        let socket = match meet {
            Meet::Room { server, room } => {
                ensure!(server.starts_with("ws://") || server.starts_with("wss://"), "the server's address starts with ws:// or wss://");
                ensure!((1..=64).contains(&room.len()) && room.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')), "a room's code is letters and digits");
                Socket::Rtc(Box::new(crate::transport::room(server, &format!("pak-{game}-{room}"))), Vec::new())
            }
            Meet::Pair { server, room, stun, turn } => {
                let room = Room::new(server, room).and_then(|r| r.with_ice(stun, turn)).map_err(anyhow::Error::msg)?;
                // (an empty list, not none: matchbox has servers of its own)
                let ice = room.ice.map_or_else(Default::default, |i| (i.urls, i.username, i.credential));
                let ice = matchbox_socket::RtcIceServerConfig { urls: ice.0, username: ice.1, credential: ice.2 };
                Socket::Rtc(Box::new(crate::transport::connect(format!("{}/pak-{game}-{}?next=2", room.signal, room.code), Some(ice), true).0), Vec::new())
            }
            #[cfg(not(browser))]
            Meet::Host { port } => {
                ensure!(port >= 1024, "UDP port {port} is the system's");
                Socket::Udp { socket: crate::direct::sockets::host(port)?, peers: Vec::new(), guest: false }
            }
            #[cfg(not(browser))]
            Meet::Join { address } => {
                let (socket, host) = crate::direct::sockets::join(address)?;
                ensure!(host.port() >= 1024, "UDP port {} is the system's", host.port());
                Socket::Udp { socket, peers: vec![host], guest: true }
            }
            #[cfg(browser)]
            _ => bail!("a browser joins rooms only"),
        };
        Ok(Self { socket, sends: 0, failed: false })
    }

    pub fn send(&mut self, peer: u32, sure: bool, data: &[u8]) -> Result<()> {
        self.sends += 1;
        ensure!(self.sends <= MAX_SENDS, "too many messages at once");
        let to = peer as usize;
        match &mut self.socket {
            Socket::Rtc(socket, ids) => {
                ensure!(data.len() <= if sure { MAX_SURE } else { MAX_PACKET }, "a message of {} bytes", data.len());
                let id = *ids.get(to).context("nobody has this number")?;
                // (gone meanwhile: the next event says so)
                let _ = socket.channel_mut(usize::from(sure)).try_send(data.into(), id);
            }
            #[cfg(not(browser))]
            Socket::Udp { socket, peers, .. } => {
                ensure!(data.len() <= MAX_PACKET, "a packet of {} bytes", data.len());
                if sure {
                    bail!("UDP loses packets");
                }
                // (a full buffer loses the packet, as the network may)
                let _ = socket.send_to(data, peers.get(to).context("nobody has this number")?);
            }
        }
        Ok(())
    }

    /// What happened since the last time.
    pub fn take(&mut self) -> Vec<Event> {
        self.sends = 0;
        let mut out = Vec::new();
        match &mut self.socket {
            _ if self.failed => {}
            Socket::Rtc(socket, ids) => {
                let Ok(changes) = socket.try_update_peers() else {
                    self.failed = true;
                    return vec![Event::Failed("CAN'T REACH THE ROOM SERVER".into())];
                };
                for (id, state) in changes {
                    match (ids.iter().position(|i| *i == id), state) {
                        (None, PeerState::Connected) if ids.len() < MAX_PEERS => {
                            ids.push(id);
                            out.push(Event::Joined(ids.len() as u32 - 1));
                        }
                        (Some(k), PeerState::Disconnected) => out.push(Event::Left(k as u32)),
                        _ => {}
                    }
                }
                for channel in [1, 0] {
                    for (from, b) in socket.channel_mut(channel).receive() {
                        if let Some(k) = ids.iter().position(|i| *i == from) {
                            out.push(Event::Got { peer: k as u32, sure: channel == 1, data: b.into() });
                        }
                    }
                }
            }
            #[cfg(not(browser))]
            Socket::Udp { socket, peers, guest } => {
                let mut buf = vec![0; MAX_PACKET];
                // (at most so many a tick: a flood cannot hold it; an error for an earlier packet is skipped)
                for _ in 0..MAX_SENDS {
                    let (n, from) = match socket.recv_from(&mut buf) {
                        Ok(r) => r,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(_) => continue,
                    };
                    let known = peers.iter().position(|p| *p == from);
                    if known.is_none() && (*guest || peers.len() >= MAX_PEERS) {
                        continue;
                    }
                    let peer = known.unwrap_or_else(|| {
                        peers.push(from);
                        peers.len() - 1
                    });
                    out.push(Event::Got { peer: peer as u32, sure: false, data: buf[..n].to_vec() });
                }
            }
        }
        out
    }
}

#[cfg(all(test, not(browser)))]
mod tests {
    #![allow(clippy::unwrap_used)] // tests: a failure stops them
    use super::*;

    fn wait(w: &mut Wire) -> Vec<Event> {
        for _ in 0..200 {
            let e = w.take();
            if !e.is_empty() {
                return e;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Vec::new()
    }

    #[test]
    fn a_guest_and_its_host_hear_each_other_and_nobody_else() {
        let port = 41_873;
        let mut host = Wire::open("demo", Meet::Host { port }).unwrap();
        let mut guest = Wire::open("demo", Meet::Join { address: &format!("127.0.0.1:{port}") }).unwrap();
        assert!(host.send(0, false, b"x").is_err());
        guest.send(0, false, b"hello").unwrap();
        assert_eq!(wait(&mut host), [Event::Got { peer: 0, sure: false, data: b"hello".to_vec() }]);
        host.send(0, false, b"welcome").unwrap();
        assert_eq!(wait(&mut guest), [Event::Got { peer: 0, sure: false, data: b"welcome".to_vec() }]);
        assert!(guest.send(1, false, b"x").is_err());
        assert!(guest.send(0, false, &vec![0; MAX_PACKET + 1]).is_err());
        assert!((0..MAX_SENDS + 1).any(|_| guest.send(0, false, b"").is_err()));
    }

    #[test]
    fn a_game_reaches_no_system_port_and_no_odd_server() {
        assert!(Wire::open("demo", Meet::Host { port: 53 }).is_err());
        assert!(Wire::open("demo", Meet::Join { address: "127.0.0.1:53" }).is_err());
        assert!(Wire::open("demo", Meet::Room { server: "http://example.com", room: "A" }).is_err());
        assert!(Wire::open("demo", Meet::Room { server: "ws://127.0.0.1:1", room: "../A" }).is_err());
        assert!(Wire::open("demo", Meet::Pair { server: "ws://127.0.0.1:1", room: "../A", stun: None, turn: None }).is_err());
        assert!(Wire::open("demo", Meet::Pair { server: "ws://127.0.0.1:1", room: "A", stun: Some("http://example.com"), turn: None }).is_err());
    }
}
