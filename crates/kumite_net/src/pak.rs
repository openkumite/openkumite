//! The sockets of a room inside a game pak: the engine has the real ones (`kumite_sdk::net`) and carries the bytes.
use kumite_sdk::net::{self, Event, Meet};
use std::net::{Ipv4Addr, SocketAddr};

/// What the engine drew for this computer.
pub trait Drawn {
    fn token(&self) -> u64;
}
impl Drawn for WebRtcSocket {
    fn token(&self) -> u64 {
        self.token
    }
}
impl Drawn for UdpSocket {
    fn token(&self) -> u64 {
        self.token
    }
}

/// Another computer: the number the engine gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerId(u32);
impl std::fmt::Display for PeerId {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerState {
    Connected,
    Disconnected,
}

/// WebRTC's two channels: 0 loses, 1 arrives in order.
pub struct WebRtcSocket {
    token: u64,
    got: [Vec<(PeerId, Vec<u8>)>; 2],
    /// Why nobody can come any more.
    over: Option<String>,
}
pub struct Channel<'a> {
    sure: bool,
    got: &'a mut Vec<(PeerId, Vec<u8>)>,
}
impl WebRtcSocket {
    /// Who came and who left since the last time.
    pub fn try_update_peers(&mut self) -> Result<Vec<(PeerId, PeerState)>, String> {
        let mut changes = Vec::new();
        for e in net::take() {
            match e {
                Event::Joined(p) => changes.push((PeerId(p), PeerState::Connected)),
                Event::Left(p) => changes.push((PeerId(p), PeerState::Disconnected)),
                Event::Got { peer, sure, data } => self.got[usize::from(sure)].push((PeerId(peer), data)),
                Event::Failed(why) => self.over = Some(why),
            }
        }
        self.over.clone().map_or(Ok(changes), Err)
    }
    /// Known as soon as the engine opened the room.
    pub fn id(&self) -> Option<u64> {
        self.over.is_none().then_some(self.token)
    }
    pub fn close(&mut self) {
        net::close();
    }
    pub fn channel_mut(&mut self, k: usize) -> Channel<'_> {
        Channel { sure: k == 1, got: &mut self.got[k.min(1)] }
    }
}
impl Channel<'_> {
    pub fn try_send(&mut self, data: Vec<u8>, to: PeerId) -> Result<(), ()> {
        net::send(to.0, self.sure, &data);
        Ok(())
    }
    pub fn receive(&mut self) -> Vec<(PeerId, Vec<u8>)> {
        std::mem::take(self.got)
    }
}
impl Drop for WebRtcSocket {
    fn drop(&mut self) {
        net::close();
    }
}
pub fn room(server: &str, room: &str) -> WebRtcSocket {
    meet(Meet::Room { server, room })
}
pub fn meet(meet: Meet) -> WebRtcSocket {
    let (token, over) = net::open(meet).map_or_else(|e| (1, Some(e)), |token| (token, None));
    WebRtcSocket { token, got: Default::default(), over }
}

/// A UDP socket. An address is a computer's number: the engine knows the real one.
pub struct UdpSocket {
    token: u64,
    got: std::cell::RefCell<std::collections::VecDeque<(u32, Vec<u8>)>>,
}
/// The one a guest goes to.
pub const HOST: SocketAddr = at(0);
const fn at(peer: u32) -> SocketAddr {
    SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::from_bits(peer)), 1)
}
impl UdpSocket {
    pub fn open(meet: Meet) -> std::io::Result<Self> {
        Ok(Self { token: net::open(meet).map_err(std::io::Error::other)?, got: Default::default() })
    }
    pub fn recv_from(&self, buf: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
        let mut got = self.got.borrow_mut();
        if got.is_empty() {
            got.extend(net::take().into_iter().filter_map(|e| if let Event::Got { peer, data, .. } = e { Some((peer, data)) } else { None }));
        }
        let (peer, data) = got.pop_front().ok_or(std::io::ErrorKind::WouldBlock)?;
        let n = data.len().min(buf.len());
        buf[..n].copy_from_slice(&data[..n]);
        Ok((n, at(peer)))
    }
    pub fn send_to(&self, data: &[u8], to: SocketAddr) -> std::io::Result<usize> {
        if let std::net::IpAddr::V4(ip) = to.ip() {
            net::send(ip.to_bits(), false, data);
        }
        Ok(data.len())
    }
}
impl Drop for UdpSocket {
    fn drop(&mut self) {
        net::close();
    }
}
