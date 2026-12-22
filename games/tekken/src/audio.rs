//! The game's sounds through the engine's speakers.
use kumite_assets::sound::{Sound, Track};
use std::collections::BTreeSet;
use std::path::Path;

/// `--sound-log`'s step, which the log lines say.
#[derive(Default)]
pub struct Capture {
    pub step: u64,
}

pub struct Audio {
    pub capture: Option<Capture>,
    pub music_volume: f32,
    pub sfx_volume: f32,
    /// Both speakers alike (Tekken Tag's SPEAKER OUT: MONO).
    pub mono: bool,
    /// The music's level while paused, and the steps it fades over.
    pub pause_level: (f32, u32),
    current: Option<Track>,
    /// The voices something was started on.
    voices: BTreeSet<u8>,
}

impl Default for Audio {
    /// (Tekken 3's XA to 30 of 127 over 20 frames: 0x8002B940 -> 0x8006BC98)
    fn default() -> Self {
        Self { capture: None, music_volume: 0.55, sfx_volume: 0.9, mono: false, pause_level: (30. / 127., 20), current: None, voices: BTreeSet::new() }
    }
}

impl Audio {
    pub fn capture() -> Self {
        Self { capture: Some(Capture::default()), ..Default::default() }
    }

    fn note(&self, what: std::fmt::Arguments) {
        if let Some(c) = &self.capture {
            log::info!("sound step {} {what}", c.step);
        }
    }

    /// Play a track from its start (nothing changes when it is already the current one); None stops the music.
    pub fn music(&mut self, track: Option<&Track>) {
        if self.current.as_ref() == track {
            return;
        }
        self.current = track.cloned();
        self.note(format_args!("music {track:?}"));
        kumite_sdk::music_file(track.and_then(|t| Some(kumite_sdk::MusicFile { path: t.file.to_str()?, gain: t.gain, looped: t.looped, start: t.start, loop_at: t.loop_at })));
    }

    /// Stereo at 48 kHz.
    pub fn pcm(&mut self, samples: &[f32]) {
        kumite_sdk::sound(samples);
    }

    pub fn sfx(&mut self, path: &Path, volume: f32, speed: f32) {
        self.sound(&Sound { file: path.to_path_buf(), volume, speed, voice: None, loop_at: None });
    }

    /// A sound with a voice keys that voice off first; one without a file only does that.
    pub fn sound(&mut self, s: &Sound) {
        self.note(format_args!("{s:?}"));
        if let Some(v) = s.voice {
            self.voices.insert(v);
        }
        let Some(path) = s.file.to_str() else { return };
        kumite_sdk::sound_file(kumite_sdk::SoundFile { path, volume: s.volume, speed: s.speed, voice: s.voice, loop_at: s.loop_at });
    }

    /// The voices keyed off as 0x8004B688 does (never 2 and 3; a pause's, `pause`, not 1, 6 and 7 either): a pause, a
    /// round, the fight's end.
    pub fn voices_off(&mut self, pause: bool) {
        let keep = |v: u8| v == 2 || v == 3 || (pause && matches!(v, 1 | 6 | 7));
        for v in std::mem::take(&mut self.voices) {
            if keep(v) {
                self.voices.insert(v);
            } else {
                self.note(format_args!("off {v}"));
                kumite_sdk::sound_file(kumite_sdk::SoundFile { path: "", volume: 0., speed: 1., voice: Some(v), loop_at: None });
            }
        }
    }

    pub fn toggle_mute(&mut self) -> bool {
        kumite_sdk::mute()
    }

    /// The music quieter (a pause), or not.
    pub fn duck(&mut self, on: bool) {
        kumite_sdk::levels(self.music_volume, self.sfx_volume, self.mono, self.pause_level);
        kumite_sdk::duck(on);
    }
}
