//! Sound a game mixes itself, tick by tick: it is asked for what the device will play next.
use crate::output;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

/// How much is kept ahead of the device: two ticks and some, as a tick may come late.
const AHEAD: f64 = if cfg!(all(target_arch = "wasm32", target_os = "unknown")) { 0.06 } else { 0.04 };

#[derive(Default)]
struct Queue {
    /// The device's, once it plays.
    rate: u32,
    samples: VecDeque<f32>,
}
impl Queue {
    fn fill(&mut self, out: &mut [f32], channels: usize, rate: u32) {
        if self.rate != rate {
            self.rate = rate;
            self.samples.clear();
        }
        for frame in out.chunks_mut(channels.max(1)) {
            frame.fill(0.);
            let pair = [(); 2].map(|()| self.samples.pop_front().unwrap_or(0.));
            match frame {
                [one] => *one = (pair[0] + pair[1]) / 2.,
                [l, r, ..] => [*l, *r] = pair,
                [] => {}
            }
        }
    }
    fn wanted(&self) -> Option<(u32, u32)> {
        let ahead = (f64::from(self.rate) * AHEAD) as usize;
        (self.rate > 0).then(|| (self.rate, ahead.saturating_sub(self.samples.len() / 2) as u32))
    }
}

#[derive(Default)]
pub(crate) struct Mixed {
    queue: Arc<Mutex<Queue>>,
    device: Option<output::Stream>,
}
impl Mixed {
    /// Frames a second, and how many are wanted now. None: nothing plays (yet).
    pub fn wanted(&self) -> Option<(u32, u32)> {
        self.device.as_ref()?;
        self.queue.lock().ok()?.wanted()
    }
    pub fn play(&mut self, rate: u32, samples: &[f32]) {
        if self.device.is_none() {
            let queue = self.queue.clone();
            self.device = output::play(move |out, channels, rate| match queue.lock() {
                Ok(mut q) => q.fill(out, channels, rate),
                Err(_) => out.fill(0.),
            });
        }
        if let Ok(mut q) = self.queue.lock()
            && q.rate == rate
        {
            q.samples.extend(samples);
        }
    }
}

#[test]
fn it_asks_for_what_is_missing_and_plays_silence_without_it() {
    let mut q = Queue::default();
    let mut out = [1.; 6];
    q.fill(&mut out, 2, 48_000);
    assert!(out == [0.; 6]);
    let ahead = (48_000. * AHEAD) as u32;
    assert_eq!(q.wanted(), Some((48_000, ahead)));
    q.samples.extend([0.5, -0.5, 0.25, 0.75]);
    assert_eq!(q.wanted(), Some((48_000, ahead - 2)));
    q.fill(&mut out, 3, 48_000);
    assert_eq!(out, [0.5, -0.5, 0., 0.25, 0.75, 0.]);
}
