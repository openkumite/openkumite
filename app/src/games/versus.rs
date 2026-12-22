//! The game owns simulation and checkpoints. GGRS owns pad order and the
//! prediction window. Only a new display frame may advance audio and effects.
use anyhow::{bail, ensure, Context, Result};
use kumite_sim::input::Pad;
use web_time::Instant;

pub(super) trait Rollback {
    type State: 'static;
    fn checkpoint(&self) -> Self::State;
    fn rewind(&mut self, saved: &Self::State);
    fn checksum(&self, seed: u64) -> u64;
    fn step_pads(&mut self, pads: [Pad; 2]);
}
fn arg(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find(|pair| pair[0] == key).map(|pair| pair[1].clone())
}
use kumite_net::driver::{self, NetPlay};
use kumite_net::{
    driver::NetAddr,
    link::{Link, LinkSocket},
    lockstep::webrtc::Room,
    online, LobbyMsg,
};
use std::{cell::RefCell, rc::Rc};

enum State<T: 'static> {
    Waiting { link: Rc<RefCell<Link>>, since: Instant, status: String, local: usize },
    Playing(Box<NetPlay<Rc<T>>>),
}

pub(super) struct Network<G: Rollback> {
    state: State<G::State>,
    seed: u64,
    rewinds: u64,
    pub peer: bool,
}

impl<G: Rollback> Network<G> {
    pub fn local(&self) -> usize {
        match &self.state {
            State::Waiting { local, .. } => *local,
            State::Playing(s) => s.local[0],
        }
    }
    pub fn open(args: &[String], namespace: &str, fingerprint: impl FnOnce() -> Result<u64>) -> Result<Option<Self>> {
        let direct = args.iter().any(|a| a.starts_with("--net-"));
        let online = args.iter().any(|a| a == "--online");
        ensure!(online || !args.iter().any(|a| matches!(a.as_str(), "--signal" | "--host-room")), "specify --online CODE");
        if !direct && !online {
            return Ok(None);
        }
        let seed = fingerprint()?;
        if online {
            ensure!(!direct, "choose WebRTC or direct networking");
            let code = arg(args, "--online").context("--online CODE")?;
            let signal = arg(args, "--signal").unwrap_or_else(|| online::DEFAULT_SIGNAL.into());
            let room = Room::new(&signal, &code).map_err(anyhow::Error::msg)?;
            let host = args.iter().any(|a| a == "--host-room");
            let local = usize::from(!host);
            let mut link = online::room_link(&room.signal, &format!("ok-{namespace}-{}?next=2", room.code), if host { "P1" } else { "P2" }, 1, host);
            link.assets = format!("{namespace}-v1-{seed:016x}");
            let status = format!("Room {}   P{}   Waiting for P{}...", room.code, local + 1, 2 - local);
            let state = State::Waiting { link: Rc::new(RefCell::new(link)), since: Instant::now(), status, local };
            return Ok(Some(Self { state, seed, rewinds: 0, peer: true }));
        }
        let sync = args.iter().any(|a| a == "--net-synctest");
        let udp = args.iter().any(|a| matches!(a.as_str(), "--net-peer" | "--net-local" | "--net-player"));
        ensure!(sync != udp, "choose --net-synctest N or --net-local PORT --net-peer ADDRESS:PORT --net-player 0|1");
        ensure!(sync || arg(args, "--net-player").is_some(), "both peers must specify --net-player 0 or 1");
        let session = NetPlay::from_args(args)?.context("incomplete network arguments")?;
        Ok(Some(Self { state: State::Playing(Box::new(session)), seed, rewinds: 0, peer: udp }))
    }

    // Freeze the simulation until the shared link accepts the other build, lineup
    // and pack fingerprints. Only then can GGRS snapshot the room's seat order.
    fn connect(&mut self) -> Result<()> {
        let State::Waiting { link, since, local, .. } = &self.state else { return Ok(()) };
        ensure!(since.elapsed().as_secs() < 60, "Room timed out. Check the server, room code, host and lineup.");
        let mut room = link.borrow_mut();
        for (token, msg) in room.take() {
            match msg {
                LobbyMsg::Refused(reason) => bail!("{reason}. Check the fighters, outfits, stage, rules and packs."),
                LobbyMsg::Hello { host, locals, .. } => {
                    ensure!(host != room.host && locals == 1, "Choose one host and one guest");
                    room.seats = if room.host { vec![room.token, token] } else { vec![token, room.token] };
                    drop(room);
                    let socket = LinkSocket::open(link.clone(), 1);
                    let mut players = [None, None];
                    players[1 - *local] = Some(NetAddr::Seat((1 - *local) as u8));
                    self.state = State::Playing(Box::new(NetPlay::p2p(socket, &players)?));
                    return Ok(());
                }
                _ => {}
            }
        }
        if let Some(e) = &room.failed {
            bail!("Could not join room: {e}");
        }
        Ok(())
    }

    pub fn step(&mut self, game: &mut G, pads: [Pad; 2]) -> Result<bool> {
        self.step_recorded(game, pads, |_, _| {})
    }
    /// Predicted steps may roll back. Wait this many frames before announcing a result.
    pub fn pending(&self) -> usize {
        match &self.state {
            State::Playing(s) => (s.frame() - s.committed()).max(0) as usize,
            State::Waiting { .. } => 0,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn committed(&self) -> i32 {
        match &self.state {
            State::Playing(s) => s.committed(),
            State::Waiting { .. } => 0,
        }
    }
    /// What this tick asks for: nothing while the other player is waited for.
    fn requests(&mut self, pads: [Pad; 2]) -> Result<driver::Requests<Rc<G::State>>> {
        self.connect()?;
        let State::Playing(session) = &mut self.state else { return Ok(Vec::new()) };
        let local = session.local[0];
        let requests = session.tick(if self.peer { &pads[local..=local] } else { &pads });
        let status = &session.status;
        ensure!(session.gone.is_none(), "peer disconnected, {status}");
        ensure!(!status.starts_with("DESYNC") && !status.starts_with("SYNC TEST FAILED"), "{status}. Check game versions, fighter packs, lineup, stage and rules");
        Ok(requests)
    }
    pub fn step_recorded(&mut self, game: &mut G, pads: [Pad; 2], mut record: impl FnMut(i32, [Pad; 2])) -> Result<bool> {
        let requests = self.requests(pads)?;
        let State::Playing(session) = &mut self.state else { return Ok(false) };
        let seed = self.seed;
        let (n, fresh) = driver::apply_indexed(
            session,
            game,
            requests,
            |g| (Rc::new(g.checkpoint()), g.checksum(seed)),
            |g, state| {
                g.rewind(&state);
                true
            },
            &mut |g, input, frame| {
                let pads = [input[0], input[1]];
                record(frame, pads);
                g.step_pads(pads)
            },
        );
        self.rewinds += n.saturating_sub(usize::from(fresh)) as u64;
        Ok(fresh)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn report(&self, game: &G) -> serde_json::Value {
        let State::Playing(session) = &self.state else { return serde_json::json!({"status":"waiting"}) };
        serde_json::json!({"frame":session.frame(),"checksum":format!("{:016x}",game.checksum(self.seed)),"resimulated":self.rewinds,"status":session.status})
    }
    fn status(&self) -> &str {
        match &self.state {
            State::Waiting { status, .. } => status,
            State::Playing(session) => &session.status,
        }
    }
    pub fn draw(&self, ctx: &egui::Context) {
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("versus_net")));
        let at = ctx.content_rect().center_bottom() - egui::vec2(0., 6.);
        let status = self.status();
        let font = egui::FontId::proportional(15.);
        p.text(at + egui::vec2(1., 1.), egui::Align2::CENTER_BOTTOM, status, font.clone(), egui::Color32::BLACK);
        p.text(at, egui::Align2::CENTER_BOTTOM, status, font, egui::Color32::WHITE);
    }
}

/// A pak's match: the game keeps its states itself ([`kumite_sdk::versus`]).
struct Outside;
impl Rollback for Outside {
    type State = ();
    fn checkpoint(&self) {}
    fn rewind(&mut self, (): &()) {}
    fn checksum(&self, _: u64) -> u64 {
        0
    }
    fn step_pads(&mut self, _: [Pad; 2]) {}
}

enum With {
    Net(Network<Outside>),
    /// A match that is only recorded.
    #[cfg(not(target_arch = "wasm32"))]
    Here,
    #[cfg(not(target_arch = "wasm32"))]
    Watch(kumite_net::recording::Reader),
}

pub(super) struct PakMatch {
    link: With,
    /// Mixed into each state's hash: other rules or another line-up on the other side show at once.
    seed: u64,
    #[cfg(not(target_arch = "wasm32"))]
    record: Option<kumite_net::recording::Sender>,
    asked: std::collections::VecDeque<driver::Request<Rc<()>>>,
    saving: Option<(driver::Cell<Rc<()>>, i32)>,
    /// A match without a network: this tick's pads.
    pads: Option<[Pad; 2]>,
    fresh: bool,
}

impl PakMatch {
    /// None: the command line asks for no match of two. `seed`: the game, its version and what the players chose.
    pub fn open(args: &[String], id: &str, seed: u64) -> Result<Option<Self>> {
        let net = Network::<Outside>::open(args, &format!("pak-{id}"), || Ok(seed))?;
        #[cfg(not(target_arch = "wasm32"))]
        let (record, watch) = {
            use kumite_net::recording::{Reader, Sender};
            let get = |key: &str| -> Result<Option<&str>> {
                let Some(i) = args.iter().position(|k| k == key) else { return Ok(None) };
                Ok(Some(args.get(i + 1).filter(|v| !v.starts_with("--")).context("missing replay path or spectator address")?))
            };
            let (save, serve, play, watch) = (get("--save-replay")?, get("--spectator-bind")?, get("--play-replay")?, get("--spectate")?);
            let mut header = *b"OKPAKR01\0\0\0\0\0\0\0\0";
            header[8..].copy_from_slice(&seed.to_le_bytes());
            if play.or(watch).is_some() {
                ensure!(net.is_none() && save.or(serve).is_none() && !(play.is_some() && watch.is_some()), "a spectator cannot also participate or record");
                (None, Some(Reader::open(header, play, watch)?))
            } else {
                (save.or(serve).is_some().then(|| Sender::open(header, save, serve)).transpose()?, None)
            }
        };
        #[cfg(target_arch = "wasm32")]
        let link = net.map(With::Net);
        #[cfg(not(target_arch = "wasm32"))]
        let link = net.map(With::Net).or_else(|| watch.map(With::Watch)).or_else(|| record.is_some().then_some(With::Here));
        Ok(link.map(|link| Self {
            link,
            seed,
            #[cfg(not(target_arch = "wasm32"))]
            record,
            asked: Default::default(),
            saving: None,
            pads: None,
            fresh: false,
        }))
    }

    pub fn kind(&self) -> kumite_sdk::versus::Kind {
        use kumite_sdk::versus::Kind;
        match &self.link {
            With::Net(n) if n.peer => Kind::Apart { seat: n.local() as u8 },
            _ => Kind::Here,
        }
    }

    /// Another computer plays or sends it: it takes its time.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    pub fn apart(&self) -> bool {
        match &self.link {
            With::Net(n) => n.peer,
            With::Here => false,
            With::Watch(r) => !r.ended(),
        }
    }

    pub fn status(&self) -> kumite_sdk::versus::Status {
        let (text, pending, ended) = match &self.link {
            With::Net(n) => (n.status().to_owned(), n.pending() as u32, false),
            #[cfg(not(target_arch = "wasm32"))]
            With::Here => (String::new(), 0, false),
            #[cfg(not(target_arch = "wasm32"))]
            With::Watch(r) => (String::new(), 0, r.ended()),
        };
        kumite_sdk::versus::Status { text, pending, ended }
    }

    pub fn next(&mut self, pads: Option<[Pad; 2]>, hash: Option<u64>) -> Result<kumite_sdk::versus::Step> {
        use kumite_sdk::versus::Step;
        if let Some((cell, frame)) = self.saving.take() {
            cell.save(frame, Some(Rc::new(())), Some(u128::from(hash.context("The game kept no state")? ^ self.seed)));
        }
        if let Some(pads) = pads {
            self.fresh = false;
            match &mut self.link {
                With::Net(n) => self.asked = n.requests(pads)?.into(),
                #[cfg(not(target_arch = "wasm32"))]
                With::Here => self.pads = Some(pads),
                #[cfg(not(target_arch = "wasm32"))]
                With::Watch(r) => self.pads = r.read_pads()?,
            }
        }
        let step = |pads: [Pad; 2]| Step::Play(pads.map(|p| kumite_net::NetInput::of(p).0));
        if let Some(pads) = self.pads.take() {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(s) = &mut self.record {
                s.write(s.frames(), pads);
                s.publish(s.frames())?;
            }
            self.fresh = true;
            return Ok(step(pads));
        }
        if let (Some(request), With::Net(Network { state: State::Playing(session), .. })) = (self.asked.pop_front(), &mut self.link) {
            return Ok(match session.ask(request) {
                driver::Asked::Save(cell, frame) => {
                    self.saving = Some((cell, frame));
                    Step::Save(frame)
                }
                driver::Asked::Load(frame) => Step::Load(frame),
                driver::Asked::Play { pads, frame, fresh } => {
                    self.fresh = fresh;
                    #[cfg(not(target_arch = "wasm32"))]
                    if let Some(s) = &mut self.record {
                        s.write(frame as usize, pads);
                    }
                    #[cfg(target_arch = "wasm32")]
                    let _ = frame;
                    step(pads)
                }
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let (true, Some(s), With::Net(n)) = (self.fresh, &mut self.record, &self.link) {
            s.publish(n.committed() as usize)?;
        }
        Ok(Step::Done { fresh: self.fresh })
    }
}
