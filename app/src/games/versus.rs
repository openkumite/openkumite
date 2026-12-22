//! The engine's side of a pak's match of two: online, recorded or played back.
use anyhow::{Context, Result};
use kumite_net::driver;
use kumite_net::duel::{Network, Rollback};
use ok_pak_common::input::Pad;
use std::rc::Rc;

/// A pak's match: the game keeps its states itself ([`kumite_sdk::versus`]).
struct Outside;
impl Rollback for Outside {
    type Game = ();
    type State = ();
    fn checkpoint((): &()) {}
    fn rewind((): &mut (), (): &()) {}
    fn checksum((): &(), _: u64) -> u64 {
        0
    }
    fn step_pads((): &mut (), _: [Pad; 2]) {}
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
                anyhow::ensure!(net.is_none() && save.or(serve).is_none() && !(play.is_some() && watch.is_some()), "a spectator cannot also participate or record");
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
        if let With::Net(n) = &mut self.link
            && let Some(session) = n.session()
            && let Some(request) = self.asked.pop_front()
        {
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
