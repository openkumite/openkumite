//! What the tests of the real program share.
#![allow(dead_code)] // (each test uses a part)
#![allow(clippy::unwrap_used)] // tests: a failure stops them

use std::path::{Path, PathBuf};

/// The replays a run kept (`--keep-saves`) in the folder `save`: each one's id and text.
pub fn replays(save: &Path) -> Vec<(String, String)> {
    let files = std::fs::read_dir(save).into_iter().flatten().flatten().map(|e| e.path());
    let id = |p: &PathBuf| Some(p.file_name()?.to_str()?.split_once("-replay_")?.1.to_owned()).filter(|id| !id.ends_with(".bak"));
    let text = |p: &PathBuf| {
        let hex = std::fs::read_to_string(p).unwrap();
        let bytes = hex.as_bytes().chunks(2).map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap()).collect();
        String::from_utf8(bytes).unwrap()
    };
    let mut found: Vec<_> = files.filter_map(|p| Some((id(&p)?, text(&p)))).collect();
    found.sort(); // (the newest last)
    found
}

/// `run` for each of `jobs`, four at a time: their results in order.
pub fn four_at_a_time<J: Sync, R: Send>(jobs: &[J], run: impl Fn(&J) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let (i, Some(job)) = next_job(&next, jobs) {
                    let r = run(job);
                    done.lock().unwrap().push((i, r));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
}
fn next_job<'a, J>(next: &std::sync::atomic::AtomicUsize, jobs: &'a [J]) -> (usize, Option<&'a J>) {
    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    (i, jobs.get(i))
}
