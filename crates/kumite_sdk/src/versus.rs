//! Two players' match that hides the network's delay: the engine guesses the other's pad, and when it guessed wrong the
//! game goes back to a state it kept and plays on from there. A match without a network goes through the same steps.
use super::{ask, call, Call};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// The command line asks for none.
    None,
    /// Both players are at this computer, or it plays back a match.
    Here,
    /// The other player is elsewhere; this one has this seat.
    Apart { seat: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    /// Keep the state as this frame's, and answer with its hash.
    Save(i32),
    /// Go back to the state kept as this frame's.
    Load(i32),
    Play([u16; 2]),
    /// This tick is over. `fresh`: it showed a frame not seen before.
    Done {
        fresh: bool,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// For the players.
    pub text: String,
    /// So many of the last frames may still turn out otherwise.
    pub pending: u32,
    /// A played back match is at its end.
    pub ended: bool,
}

pub trait Rollback: Clone {
    fn hash(&self) -> u64;
    fn play(&mut self, pads: [u16; 2]);
}

/// (more frames than the engine ever goes back)
const KEPT: usize = 24;

/// The states of a match that may be gone back to.
pub struct Versus<G> {
    pub kind: Kind,
    kept: VecDeque<(i32, G)>,
}

impl<G: Rollback> Versus<G> {
    /// `Ok(None)`: the command line asks for no such match.
    pub fn open(key: &str) -> Result<Option<Self>, String> {
        match ask::<Result<Kind, String>>(&Call::VersusOpen { key }).ok_or("The match was refused")?? {
            Kind::None => Ok(None),
            kind => Ok(Some(Self { kind, kept: VecDeque::new() })),
        }
    }

    /// One tick. True: `game` is at a frame not seen before. An error ends the match, and says why.
    pub fn tick(&mut self, game: &mut G, pads: [u16; 2]) -> Result<bool, String> {
        let (mut pads, mut hash) = (Some(pads), None);
        loop {
            let step = ask::<Result<Step, String>>(&Call::VersusNext { pads: pads.take(), hash: hash.take() }).ok_or("The match was refused")??;
            match step {
                Step::Save(frame) => {
                    hash = Some(game.hash());
                    self.kept.retain(|k| k.0 != frame);
                    if self.kept.len() == KEPT {
                        self.kept.pop_front();
                    }
                    self.kept.push_back((frame, game.clone()));
                }
                Step::Load(frame) => match self.kept.iter().find(|k| k.0 == frame) {
                    Some(k) => game.clone_from(&k.1),
                    None => return Err("A state to go back to is missing".into()),
                },
                Step::Play(pads) => game.play(pads),
                Step::Done { fresh } => return Ok(fresh),
            }
        }
    }

    pub fn status(&self) -> Status {
        ask(&Call::VersusStatus).unwrap_or_default()
    }
}

impl<G> Drop for Versus<G> {
    fn drop(&mut self) {
        call(&Call::VersusClose);
    }
}

#[cfg(all(test, not(target_os = "wasi")))]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct Sum(u64);
    impl Rollback for Sum {
        fn hash(&self) -> u64 {
            self.0
        }
        fn play(&mut self, pads: [u16; 2]) {
            self.0 = self.0 * 10 + u64::from(pads[0]);
        }
    }

    #[test]
    fn a_wrong_guess_is_played_again_from_the_state_kept() {
        let mut steps = VecDeque::from([
            Step::Save(0),
            Step::Play([1, 0]),
            Step::Save(1),
            Step::Play([2, 0]),
            Step::Done { fresh: true },
            Step::Load(1),
            Step::Play([3, 0]),
            Step::Save(2),
            Step::Done { fresh: false },
            Step::Load(9),
        ]);
        let mut hashes = Vec::new();
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = seen.clone();
        crate::set_handler(move |c| match c {
            Call::VersusOpen { .. } => postcard::to_allocvec(&Ok::<_, String>(Kind::Here)).ok(),
            Call::VersusNext { hash, .. } => {
                hashes.extend(hash);
                *log.borrow_mut() = hashes.clone();
                postcard::to_allocvec(&Ok::<_, String>(steps.pop_front()?)).ok()
            }
            _ => Some(Vec::new()),
        });
        let mut v = Versus::open("").ok().flatten().unwrap_or_else(|| unreachable!());
        let mut game = Sum(0);
        assert_eq!((v.tick(&mut game, [0; 2]), game.0), (Ok(true), 12));
        assert_eq!((v.tick(&mut game, [0; 2]), game.0), (Ok(false), 13));
        assert_eq!(*seen.borrow(), [0, 1, 13]);
        assert!(v.tick(&mut game, [0; 2]).is_err());
    }
}
