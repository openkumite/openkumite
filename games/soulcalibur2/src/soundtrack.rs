//! ADX tracks hold minutes of stereo audio, decoded when they start.
use anyhow::Result;
use ok_soulcalibur2_converter::audio;
use std::path::Path;

pub struct Track {
    pub rate: u32,
    /// The frame a looped track goes back to.
    pub loop_at: Option<u32>,
    pub samples: Vec<i16>,
}
pub const GAIN: f32 = 0.65;

#[derive(Default)]
pub(super) struct Background {
    current: Option<usize>,
}
impl Background {
    pub fn reset(&mut self) -> bool {
        self.current.take().is_some()
    }
    pub fn update(&mut self, root: &Path, id: usize) {
        if self.current == Some(id) {
            return;
        }
        self.current = Some(id);
        match decode(root, id) {
            Ok(t) => kumite_sdk::music(t.rate, t.loop_at, GAIN, &t.samples),
            Err(e) => {
                kumite_sdk::music(48000, None, 1., &[]);
                kumite_sdk::log(&format!("music {id} unavailable: {e:#}"));
            }
        }
    }
}

pub fn decode(root: &Path, id: usize) -> Result<Track> {
    let data = kumite_fs::read(&root.join(format!("bgm/{id}.adx")))?;
    let mut pcm = audio::adx(&data)?;
    let mut loop_at = Some(0);
    // CRI ADX version 3 stores the loop as sample frames, before encoder padding.
    if let Some(header) = data.get(..40)
        && header[18] == 3
        && header[24..28] == [0, 0, 0, 1]
    {
        let begin = u32::from_be_bytes(header[28..32].try_into()?);
        let end = u32::from_be_bytes(header[36..40].try_into()?) as usize;
        if (begin as usize) < end && end <= pcm.samples.len() / 2 {
            loop_at = Some(begin);
            pcm.samples.truncate(end * 2);
        }
    }
    Ok(Track { rate: pcm.rate, loop_at, samples: pcm.samples })
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "requires OK_SC2"]
    fn decode_loop_points_before_playback() -> anyhow::Result<()> {
        let root = std::path::PathBuf::from(std::env::var_os("OK_SC2").unwrap());
        for id in [1, 2, 27, 41, 75] {
            let t = super::decode(&root, id)?;
            assert!(t.samples.len().is_multiple_of(2) && (t.loop_at.unwrap() as usize) < t.samples.len() / 2);
            assert!(t.samples.iter().any(|v| v.unsigned_abs() > 327));
        }
        Ok(())
    }
}
