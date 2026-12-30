//! Device policy lives here. File players and generated PCM use the same native sink.
//! A pull source renders small, fixed blocks without allocating or locking per sample.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod native {
    use rodio::{ChannelCount, SampleRate, Source};

    #[cfg(not(target_os = "android"))]
    use rodio::MixerDeviceSink as Sink;
    use std::sync::{Arc, Weak};
    pub type Device = Arc<Sink>;

    /// rodio's sink, but closed as Android needs it: up to Android 11 a stream closed while it plays can still call for
    /// samples, from an object already destroyed ("Pure virtual function called!", the whole app gone). Oboe's way round
    /// it: stop it, and wait a little, first.
    #[cfg(target_os = "android")]
    pub struct Sink {
        mixer: rodio::mixer::Mixer,
        rate: SampleRate,
        stream: rodio::cpal::Stream,
    }
    #[cfg(target_os = "android")]
    impl Sink {
        fn open() -> anyhow::Result<Self> {
            use anyhow::Context;
            use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
            let device = rodio::cpal::default_host().default_output_device().context("no output device")?;
            let config = device.default_output_config()?;
            let channels = ChannelCount::new(config.channels()).context("an output of no channels")?;
            let rate = SampleRate::new(config.sample_rate()).context("an output of no rate")?;
            let (mixer, mut samples) = rodio::mixer::mixer(channels, rate);
            let fill = move |out: &mut [f32], _: &_| out.iter_mut().for_each(|s| *s = samples.next().unwrap_or(0.));
            let stream = device.build_output_stream(config.config(), fill, |e| log::warn!("audio: {e}"), None)?;
            stream.play()?;
            Ok(Self { mixer, rate, stream })
        }
        pub fn mixer(&self) -> &rodio::mixer::Mixer {
            &self.mixer
        }
    }
    #[cfg(target_os = "android")]
    impl Drop for Sink {
        fn drop(&mut self) {
            use rodio::cpal::traits::StreamTrait;
            if let Err(e) = self.stream.pause() {
                log::warn!("audio: {e}");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[cfg(target_os = "android")]
    fn open_sink() -> anyhow::Result<Sink> {
        Sink::open()
    }
    #[cfg(not(target_os = "android"))]
    fn open_sink() -> anyhow::Result<Sink> {
        let mut sink = rodio::DeviceSinkBuilder::open_default_sink()?;
        sink.log_on_drop(false);
        Ok(sink)
    }
    #[cfg(target_os = "android")]
    fn rate(sink: &Sink) -> SampleRate {
        sink.rate
    }
    #[cfg(not(target_os = "android"))]
    fn rate(sink: &Sink) -> SampleRate {
        sink.config().sample_rate()
    }

    /// File playback and generated samples share one mixer while their lifetimes overlap.
    /// The final session releasing its handle also releases the device on suspend.
    pub fn open() -> anyhow::Result<Device> {
        thread_local! {
            static ACTIVE:std::cell::RefCell<Weak<Sink>> = Default::default();
        }
        ACTIVE.with(|active| {
            if let Some(device) = active.borrow().upgrade() {
                return Ok(device);
            }
            let device = Arc::new(open_sink()?);
            *active.borrow_mut() = Arc::downgrade(&device);
            Ok(device)
        })
    }

    /// Dropping this player stops the generator even if file playback keeps the device open.
    pub struct Stream {
        _player: rodio::Player,
        _device: Device,
    }

    const BLOCK: usize = 256;
    struct Pcm<F> {
        fill: F,
        rate: SampleRate,
        data: [f32; BLOCK],
        pos: usize,
    }
    impl<F: FnMut(&mut [f32], usize, u32)> Iterator for Pcm<F> {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            if self.pos == BLOCK {
                (self.fill)(&mut self.data, 2, self.rate.get());
                self.pos = 0;
            }
            self.pos += 1;
            Some(self.data[self.pos - 1])
        }
    }
    impl<F: FnMut(&mut [f32], usize, u32)> Source for Pcm<F> {
        fn current_span_len(&self) -> Option<usize> {
            None
        }
        fn channels(&self) -> ChannelCount {
            ChannelCount::MIN.saturating_add(1)
        }
        fn sample_rate(&self) -> SampleRate {
            self.rate
        }
        fn total_duration(&self) -> Option<std::time::Duration> {
            None
        }
    }
    pub fn play(fill: impl FnMut(&mut [f32], usize, u32) + Send + 'static) -> Option<Stream> {
        let sink = open().map_err(|e| log::warn!("audio: {e}")).ok()?;
        let rate = rate(&sink);
        let player = rodio::Player::connect_new(sink.mixer());
        player.append(Pcm { fill, rate, data: [0.; BLOCK], pos: BLOCK });
        Some(Stream { _player: player, _device: sink })
    }

    #[test]
    fn pcm_fills_one_stereo_block_at_a_time() {
        use std::cell::Cell;
        let calls = Cell::new(0usize);
        let Some(rate) = SampleRate::new(48000) else { return };
        let mut source = Pcm {
            rate,
            pos: BLOCK,
            data: [0.; BLOCK],
            fill: |b: &mut [f32], c, r| {
                assert_eq!((c, r), (2, 48000));
                calls.set(calls.get() + 1);
                b.fill(calls.get() as f32);
            },
        };
        assert_eq!(source.channels().get(), 2);
        assert_eq!(source.by_ref().take(BLOCK).sum::<f32>(), BLOCK as f32);
        assert_eq!(calls.get(), 1);
        assert_eq!(source.next(), Some(2.0));
    }
}
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use native::*;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub type Stream = cpal::Stream;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn play(mut fill: impl FnMut(&mut [f32], usize, u32) + Send + 'static) -> Option<Stream> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let device = cpal::default_host().default_output_device()?;
    let config = device.default_output_config().ok()?;
    let channels = config.channels() as usize;
    let rate = config.sample_rate();
    let stream = device.build_output_stream(config.config(), move |out: &mut [f32], _| fill(out, channels, rate), |e| log::warn!("audio: {e}"), None).ok()?;
    stream.play().ok()?;
    Some(stream)
}
