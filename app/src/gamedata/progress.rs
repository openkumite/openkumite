//! How far a job is, for the screen: what it wrote of what its builder expects, and the time left at that rate.

use super::JobView;

impl JobView {
    /// The share done; never whole while it runs (what a builder expects is about right, not exact).
    pub fn share(&self) -> f32 {
        self.fraction.clamp(0.0, 0.99)
    }

    /// Seconds left (none until there is a rate to tell it by).
    pub fn left(&self) -> Option<f64> {
        let done = f64::from(self.share());
        (self.seconds > 5.0 && (0.03..0.99).contains(&done)).then_some(self.seconds * (1.0 - done) / done)
    }

    /// What it is doing: its last line.
    pub fn doing(&self) -> &str {
        self.log.iter().rev().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or_default()
    }
}

/// Seconds as minutes and seconds.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kumite_builders::Game;

    #[test]
    fn a_job_is_never_done_while_it_runs_and_tells_its_time() {
        static GAME: Game = Game { id: "one", name: "One", version: "1", data: 0, stage: None, inputs: &[] };
        let game = &GAME;
        let job = |fraction, seconds| JobView { game, seconds, log: vec!["[a] one".into(), " [b] two ".into(), " ".into()], fraction, cancelling: false };
        assert_eq!((job(1.7, 60.0).share(), job(1.7, 60.0).left()), (0.99, None));
        assert_eq!((job(0.25, 60.0).left(), job(0.25, 2.0).left(), job(0.0, 60.0).left()), (Some(180.0), None, None));
        assert_eq!(job(0.0, 0.0).doing(), "[b] two");
        assert_eq!(clock(125.4), "2:05");
    }
}
