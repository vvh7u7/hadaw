#[allow(dead_code)]
pub enum Cmd { Play(bool), SetFreq(f32) }

#[cfg(target_os = "android")]
mod imp {
    use super::Cmd;
    use oboe::*;
    use std::f32::consts::TAU;

    struct Synth {
        rx: rtrb::Consumer<Cmd>,
        playing: bool,
        freq: f32,
        phase: f32,
        sr: f32,
    }

    impl AudioOutputCallback for Synth {
        type FrameType = (f32, Stereo);

        fn on_audio_ready(
            &mut self,
            _s: &mut dyn AudioOutputStreamSafe,
            out: &mut [(f32, f32)],
        ) -> DataCallbackResult {
            while let Ok(c) = self.rx.pop() {
                match c {
                    Cmd::Play(p) => self.playing = p,
                    Cmd::SetFreq(f) => self.freq = f,
                }
            }
            let step = self.freq / self.sr;
            for frame in out.iter_mut() {
                let s = if self.playing { (self.phase * TAU).sin() * 0.2 } else { 0.0 };
                *frame = (s, s);
                self.phase += step;
                if self.phase >= 1.0 { self.phase -= 1.0; }
            }
            DataCallbackResult::Continue
        }
    }

    pub struct Engine {
        _stream: AudioStreamAsync<Output, Synth>,
        tx: rtrb::Producer<Cmd>,
    }

    impl Engine {
        pub fn start() -> std::result::Result<Self, oboe::Error> {
            let (tx, rx) = rtrb::RingBuffer::new(256);
            let mut stream = AudioStreamBuilder::default()
                .set_performance_mode(PerformanceMode::LowLatency)
                .set_sharing_mode(SharingMode::Exclusive)
                .set_format::<f32>()
                .set_channel_count::<Stereo>()
                .set_sample_rate(48_000)
                .set_callback(Synth { rx, playing: false, freq: 440.0, phase: 0.0, sr: 48_000.0 })
                .open_stream()?;
            stream.start()?;
            Ok(Self { _stream: stream, tx })
        }

        pub fn send(&mut self, c: Cmd) { let _ = self.tx.push(c); }
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use super::Cmd;

    pub struct Engine;

    impl Engine {
        pub fn start() -> Result<Self, String> { Ok(Self) }
        pub fn send(&mut self, _c: Cmd) {}
    }
}

pub use imp::Engine;