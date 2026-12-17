#[allow(dead_code)]
pub enum Cmd {
    Play(bool),
    SetFreq(f32),
    SetAmplitude(f32),
    SetWaveform(crate::dsp::oscillator::Waveform),
}

#[cfg(target_os = "android")]
mod imp {
    use super::Cmd;
    use crate::dsp::oscillator::Oscillator;
    use oboe::*;

    struct Synth {
        rx: rtrb::Consumer<Cmd>,
        playing: bool,
        oscillator: Oscillator,
    }

    impl AudioOutputCallback for Synth {
        type FrameType = (f32, Stereo);

        fn on_audio_ready(
            &mut self,
            _s: &mut dyn AudioOutputStreamSafe,
            out: &mut [(f32, f32)],
        ) -> DataCallbackResult {
            while let Ok(command) = self.rx.pop() {
                match command {
                    Cmd::Play(playing) => {
                        self.playing = playing;
                    }
                    Cmd::SetFreq(frequency) => {
                        self.oscillator.set_frequency(frequency);
                    }
                    Cmd::SetAmplitude(amplitude) => {
                        self.oscillator.set_amplitude(amplitude);
                    }
                    Cmd::SetWaveform(waveform) => {
                        self.oscillator.set_waveform(waveform);
                    }
                }
            }

            for frame in out.iter_mut() {
                let sample = if self.playing {
                    self.oscillator.next_sample()
                } else {
                    0.0
                };

                *frame = (sample, sample);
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
                .set_callback(Synth {
                    rx,
                    playing: false,
                    oscillator: Oscillator::new(48_000.0),
                })
                .open_stream()?;

            stream.start()?;

            Ok(Self {
                _stream: stream,
                tx,
            })
        }

        pub fn send(&mut self, command: Cmd) {
            let _ = self.tx.push(command);
        }
    }
}



#[cfg(not(target_os = "android"))]
mod imp {
    use super::Cmd;
    use crate::dsp::oscillator::Oscillator;

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{SampleFormat, Stream, StreamConfig};

    use std::sync::mpsc::{self, Receiver, Sender};

    struct Synth {
        rx: Receiver<Cmd>,
        playing: bool,
        oscillator: Oscillator,
    }

    pub struct Engine {
        _stream: Stream,
        tx: Sender<Cmd>,
    }

    impl Engine {
        pub fn start() -> Result<Self, String> {
            let host = cpal::default_host();

            let device = host
                .default_output_device()
                .ok_or("No audio output device found")?;

            let supported_config = device
                .default_output_config()
                .map_err(|e| e.to_string())?;

            let sample_rate = supported_config.sample_rate().0 as f32;
            let channels = supported_config.channels() as usize;
            let sample_format = supported_config.sample_format();

            let config: StreamConfig = supported_config.into();

            let (tx, rx) = mpsc::channel();

            let oscillator = Oscillator::new(sample_rate);

            let stream = match sample_format {
                SampleFormat::F32 => {
                    let mut synth = Synth {
                        rx,
                        playing: false,
                        oscillator,
                    };

                    device.build_output_stream(
                        &config,
                        move |output: &mut [f32], _| {
                            while let Ok(command) = synth.rx.try_recv() {
                                match command {
                                    Cmd::Play(value) => synth.playing = value,
                                    Cmd::SetFreq(value) => {
                                        synth.oscillator.set_frequency(value);
                                    }
                                    Cmd::SetAmplitude(value) => {
                                        synth.oscillator.set_amplitude(value);
                                    }
                                    Cmd::SetWaveform(value) => {
                                        synth.oscillator.set_waveform(value);
                                    }
                                }
                            }

                            for frame in output.chunks_mut(channels) {
                                let sample = if synth.playing {
                                    synth.oscillator.next_sample()
                                } else {
                                    0.0
                                };

                                for channel in frame {
                                    *channel = sample;
                                }
                            }
                        },
                        |error| eprintln!("Audio stream error: {error}"),
                        None,
                    )
                }

                _ => return Err(format!(
                    "Unsupported audio sample format: {sample_format:?}"
                )),
            }
                .map_err(|e| e.to_string())?;

            stream.play().map_err(|e| e.to_string())?;

            Ok(Self {
                _stream: stream,
                tx,
            })
        }

        pub fn send(&mut self, command: Cmd) {
            let _ = self.tx.send(command);
        }
    }
}


pub use imp::Engine;