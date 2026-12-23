//! Meeting by IP, with no signalling server: one hosts on a UDP port, the others join its address; they say hello
//! (the version, nickname, how many play there, a token). The guests talk to the host only: it passes their
//! rollback packets on to each other. Not in a browser (it has no raw UDP; it meets in a room, `online.rs`).
//! Over the internet the host's port must reach it (forwarded on its router, or a VPN such as Tailscale /
//! ZeroTier); on a local network it just works.
//!
//! `--host [PORT]` (default 7000) / `--join HOST[:PORT]`, with `--name NICK`, `--locals 1|2`.

use crate::link::Link;
#[cfg(not(browser))]
use crate::online::VERSION;
use anyhow::Result;

pub const DEFAULT_PORT: u16 = 7000;

/// Host on UDP `port`: the guests come to it.
#[cfg(not(browser))]
pub fn host(port: u16, name: &str, locals: u8) -> Result<Link> {
    Ok(Link::udp(sockets::host(port)?, None, VERSION, name, locals))
}

/// Join the host at `address` (HOST or HOST:PORT).
#[cfg(not(browser))]
pub fn join(address: &str, name: &str, locals: u8) -> Result<Link> {
    let address = if address.contains(':') { address.to_string() } else { format!("{address}:{DEFAULT_PORT}") };
    let (socket, host) = sockets::join(&address)?;
    log::info!("direct: joining {address}");
    Ok(Link::udp(socket, Some(host), VERSION, name, locals))
}

#[cfg(browser)]
pub fn host(_: u16, _: &str, _: u8) -> Result<Link> {
    anyhow::bail!("a browser meets others in a room, not by IP")
}
#[cfg(browser)]
pub fn join(_: &str, name: &str, locals: u8) -> Result<Link> {
    host(DEFAULT_PORT, name, locals)
}

/// The UDP sockets themselves, for a match's link or a game pak's.
#[cfg(not(any(browser, target_os = "wasi")))]
pub mod sockets {
    use anyhow::{Context, Result};
    use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};

    fn bind(port: u16) -> Result<UdpSocket> {
        crate::transport::bind(("0.0.0.0", port)).with_context(|| format!("UDP port {port}"))
    }
    pub fn host(port: u16) -> Result<UdpSocket> {
        let socket = bind(port)?;
        log::info!("direct: hosting on UDP {port} ({}:{port})", local_ip().map_or("?".to_string(), |ip| ip.to_string()));
        Ok(socket)
    }
    pub fn join(address: &str) -> Result<(UdpSocket, SocketAddr)> {
        let host = address.to_socket_addrs().with_context(|| address.to_string())?.find(|a| a.is_ipv4()).with_context(|| format!("{address}: no IPv4 address"))?;
        Ok((bind(0)?, host))
    }

    /// This computer's address on its network (the one the default route leaves by; nothing is sent).
    pub fn local_ip() -> Option<std::net::IpAddr> {
        let s = UdpSocket::bind("0.0.0.0:0").ok()?;
        s.connect("8.8.8.8:80").ok()?;
        s.local_addr().ok().map(|a| a.ip())
    }
}
#[cfg(target_os = "wasi")]
mod sockets {
    use crate::transport::{UdpSocket, HOST};
    use kumite_sdk::net::Meet;
    pub fn host(port: u16) -> anyhow::Result<UdpSocket> {
        Ok(UdpSocket::open(Meet::Host { port })?)
    }
    pub fn join(address: &str) -> anyhow::Result<(UdpSocket, std::net::SocketAddr)> {
        Ok((UdpSocket::open(Meet::Join { address })?, HOST))
    }
}
