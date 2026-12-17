//! Native Versus pad recordings. No models, scripts or game state travel to
//! spectators. A slow reader can never block a player or submit input.
use super::{network, Fight, Game};
use anyhow::{ensure, Context, Result};
use kumite_net::NetInput;
use kumite_sim::input::Pad;
use std::{
    fs::File,
    io::{ErrorKind, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    time::Duration,
};

const MAGIC: &[u8; 8] = b"OKSC2R01";
const HEADER: usize = 16;
const LIMIT: usize = 60 * 60 * 2;
const SIZE: usize = 4;

pub(super) enum Stream {
    Send(Sender),
    Watch(Reader),
}
pub(super) struct Sender {
    bytes: Vec<u8>,
    committed: usize,
    file: Option<File>,
    listener: Option<TcpListener>,
    clients: Vec<(TcpStream, usize)>,
}
pub(super) struct Reader {
    input: Box<dyn Read>,
    header: [u8; HEADER],
    first: bool,
    data: [u8; HEADER],
    used: usize,
    pub ended: bool,
}
impl Stream {
    pub fn open(args: &[String], game: &Game) -> Result<Option<Self>> {
        let get = |key: &str| -> Result<Option<&str>> {
            let Some(i) = args.iter().position(|k| k == key) else { return Ok(None) };
            Ok(Some(args.get(i + 1).filter(|v| !v.starts_with("--")).context("missing replay path or spectator address")?))
        };
        let (save, serve, play, watch) = (get("--save-replay")?, get("--spectator-bind")?, get("--play-replay")?, get("--spectate")?);
        if save.or(serve).or(play).or(watch).is_none() {
            return Ok(None);
        }
        let mut header = [0; HEADER];
        header[..8].copy_from_slice(MAGIC);
        header[8..].copy_from_slice(&network::fingerprint(game)?.to_le_bytes());
        if play.or(watch).is_some() {
            ensure!(game.net.is_none() && save.or(serve).is_none() && !(play.is_some() && watch.is_some()), "a spectator cannot also participate or record");
            let input: Box<dyn Read> = if let Some(path) = play {
                Box::new(File::open(path)?)
            } else {
                let address = watch.context("missing spectator address")?.parse::<SocketAddr>()?;
                let socket = TcpStream::connect_timeout(&address, Duration::from_secs(5))?;
                socket.set_nonblocking(true)?;
                Box::new(socket)
            };
            return Ok(Some(Self::Watch(Reader { input, header, first: true, data: [0; HEADER], used: 0, ended: false })));
        }
        let listener = if let Some(addr) = serve {
            let s = TcpListener::bind(addr.parse::<SocketAddr>()?)?;
            s.set_nonblocking(true)?;
            Some(s)
        } else {
            None
        };
        let mut file = save.map(File::create_new).transpose()?;
        if let Some(f) = &mut file {
            f.write_all(&header)?;
        }
        Ok(Some(Self::Send(Sender { bytes: header.to_vec(), committed: HEADER, file, listener, clients: Vec::new() })))
    }
    pub fn step(&mut self, net: &mut Option<network::Versus>, fight: &mut Fight, pads: [Pad; 2]) -> Result<bool> {
        match self {
            Self::Watch(r) => {
                if let Some(p) = r.next()? {
                    fight.step(p);
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            Self::Send(s) => {
                let (fresh, stop) = if let Some(net) = net {
                    let advanced = net.step_recorded(fight, pads, |frame, p| s.write(frame as usize, p))?;
                    (advanced, HEADER + net.committed() as usize * SIZE)
                } else {
                    s.write((s.bytes.len() - HEADER) / SIZE, pads);
                    fight.step(pads);
                    (true, s.bytes.len())
                };
                if fresh {
                    s.publish(stop)?;
                }
                Ok(fresh)
            }
        }
    }
}
impl Sender {
    fn write(&mut self, frame: usize, pads: [Pad; 2]) {
        if frame >= LIMIT {
            return;
        }
        let i = HEADER + frame * SIZE;
        // GGRS may replay already committed inputs while checking a local session.
        if i < self.committed {
            return;
        }
        self.bytes.truncate(i);
        for p in pads {
            self.bytes.extend(NetInput::of(p).0.to_le_bytes());
        }
    }
    fn publish(&mut self, end: usize) -> Result<()> {
        let end = end.min(self.bytes.len()).max(self.committed);
        if let Some(f) = &mut self.file {
            f.write_all(&self.bytes[self.committed..end])?;
        }
        self.committed = end;
        if let Some(l) = &self.listener
            && self.clients.len() < 8
            && let Ok((socket, _)) = l.accept()
            && socket.set_nonblocking(true).is_ok()
        {
            self.clients.push((socket, 0));
        }
        self.clients.retain_mut(|(s, pos)| {
            if *pos == end {
                return true;
            }
            match s.write(&self.bytes[*pos..end]) {
                Ok(0) => false,
                Ok(n) => {
                    *pos += n;
                    true
                }
                Err(e) => matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
            }
        });
        Ok(())
    }
}
impl Reader {
    fn next(&mut self) -> Result<Option<[Pad; 2]>> {
        while !self.ended {
            let n = if self.first { HEADER } else { SIZE };
            match self.input.read(&mut self.data[self.used..n]) {
                Ok(0) => {
                    ensure!(!self.first && self.used == 0, "truncated Versus recording");
                    self.ended = true;
                    break;
                }
                Ok(bytes) => self.used += bytes,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            }
            if self.used != n {
                continue;
            }
            self.used = 0;
            if self.first {
                ensure!(self.data == self.header, "replay version, lineup, stage or packs do not match");
                self.first = false;
            } else {
                let pair = [0, 2].map(|i| NetInput(u16::from_le_bytes([self.data[i], self.data[i + 1]])));
                ensure!(pair.iter().all(|x| x.0 < 2048), "invalid controller word");
                return Ok(Some(pair.map(NetInput::pad)));
            }
        }
        Ok(None)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn source(data: Vec<u8>) -> Reader {
        Reader { input: Box::new(std::io::Cursor::new(data)), header: [0; HEADER], first: true, data: [0; HEADER], used: 0, ended: false }
    }
    #[test]
    fn corrected_inputs_once_and_early_eof() -> Result<()> {
        let mut send = Sender { bytes: vec![0; HEADER], committed: HEADER, file: None, listener: None, clients: Vec::new() };
        send.write(0, Default::default());
        send.write(1, Default::default());
        send.publish(HEADER + 4)?;
        let a = Pad { left: true, buttons: 5, ..Pad::default() };
        send.write(1, [a, a]);
        let mut reader = source(send.bytes);
        assert_eq!(reader.next()?.unwrap()[0].buttons, 0);
        let p = reader.next()?.unwrap()[0];
        assert!(p.left && p.buttons == 5);
        assert!(reader.next()?.is_none() && reader.ended);
        assert!(source(vec![1; HEADER]).next().is_err());
        assert!(source(vec![0; HEADER + 3]).next().is_err());
        Ok(())
    }
}
