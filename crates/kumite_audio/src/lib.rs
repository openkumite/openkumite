//! Sound device and playback services.
mod mixed;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod native;
pub mod output;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use native::*;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use web::*;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Sound files that are on no disk (a game pak's), by the path they are played by.
static KEPT: Mutex<Option<HashMap<PathBuf, Arc<[u8]>>>> = Mutex::new(None);

/// From now on `path` plays these bytes.
pub fn keep(path: &Path, bytes: Vec<u8>) {
    if let Ok(mut kept) = KEPT.lock() {
        kept.get_or_insert_default().insert(path.to_path_buf(), bytes.into());
    }
}
pub fn forget(path: &Path) {
    if let Ok(mut kept) = KEPT.lock() {
        kept.as_mut().map(|k| k.remove(path));
    }
}
fn kept(path: &Path) -> Option<Arc<[u8]>> {
    KEPT.lock().ok()?.as_ref()?.get(path).cloned()
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
/// Decode and resample to interleaved stereo for offline captures.
pub fn decode_stereo(path: &Path, rate_out: usize) -> anyhow::Result<Vec<f32>> {
    use rodio::Source;
    let d = native::open(path)?;
    let (rate, ch) = (d.sample_rate().get() as usize, d.channels().get() as usize);
    Ok(resample(&d.collect::<Vec<f32>>(), ch, rate, rate_out))
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
/// `samples` of `ch` channels at `rate` as interleaved stereo at `rate_out`.
pub(crate) fn resample(samples: &[f32], ch: usize, rate: usize, rate_out: usize) -> Vec<f32> {
    let frames = samples.len() / ch.max(1);
    let at = |i: usize, c: usize| samples.get(i * ch + c.min(ch - 1)).copied().unwrap_or(0.0);
    let out_frames = frames * rate_out / rate.max(1);
    let mut out = Vec::with_capacity(out_frames * 2);
    for k in 0..out_frames {
        // (linear between the two nearest)
        let pos = k as f64 * rate as f64 / rate_out as f64;
        let (i, t) = (pos as usize, (pos.fract()) as f32);
        for c in 0..2 {
            out.push(at(i, c) * (1.0 - t) + at(i + 1, c) * t);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_file_plays_until_it_is_forgotten() -> anyhow::Result<()> {
        // a WAV of four samples, 16 bits, mono, 48 kHz
        let mut wav = b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\xbb\0\0\0\x77\x01\0\x02\0\x10\0data\x08\0\0\0".to_vec();
        wav.extend([0i16, 16384, -16384, 0].iter().flat_map(|s| s.to_le_bytes()));
        let path = Path::new("assets/kept-only-in-memory.wav");
        assert!(decode_stereo(path, 48_000).is_err());
        keep(path, wav);
        let played = decode_stereo(path, 48_000)?;
        assert!(played.len() == 8 && (played[2] - 0.5).abs() < 0.001 && played[2] == played[3], "{played:?}");
        forget(path);
        assert!(decode_stereo(path, 48_000).is_err());
        Ok(())
    }
}
