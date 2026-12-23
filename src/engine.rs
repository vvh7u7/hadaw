use crate::devices::{DeviceId, MidiEvent, ParameterId, ParameterValue, ProcessSpec};
use crate::offline::OfflineAudioGraph;
use crate::tracks::TrackId;

#[allow(dead_code)] // Legacy oscillator commands remain available for the fallback engine.
pub enum Cmd {
    Play(bool),
    Stop,
    SetFreq(f32),
    SetAmplitude(f32),
    SetWaveform(crate::dsp::oscillator::Waveform),
    InstallGraph(Box<OfflineAudioGraph>),
    SetTrackGain(TrackId, f32),
    SetTrackMixState(TrackId, bool, bool),
    SetMasterGain(f32),
    SetDeviceParameter(TrackId, DeviceId, ParameterId, ParameterValue),
    Midi(TrackId, DeviceId, MidiEvent),
}

type GraphBuilder = Box<dyn FnOnce(ProcessSpec) -> Result<OfflineAudioGraph, &'static str>>;

struct Synth {
    rx: rtrb::Consumer<Cmd>,
    retired_tx: rtrb::Producer<Box<OfflineAudioGraph>>,
    retired_pending: Option<Box<OfflineAudioGraph>>,
    graph: Option<Box<OfflineAudioGraph>>,
    legacy_oscillator: Option<crate::dsp::oscillator::Oscillator>,
    playing: bool,
    scope: crate::scope::ScopeProducer,
    channels: usize,
}

impl Synth {
    fn new(
        rx: rtrb::Consumer<Cmd>,
        retired_tx: rtrb::Producer<Box<OfflineAudioGraph>>,
        scope: crate::scope::ScopeProducer,
        sample_rate: f32,
        channels: usize,
        graph: Option<OfflineAudioGraph>,
    ) -> Self {
        let legacy = graph.is_none();
        let graph = graph.map(Box::new);
        Self {
            rx,
            retired_tx,
            retired_pending: None,
            graph,
            legacy_oscillator: legacy.then(|| crate::dsp::oscillator::Oscillator::new(sample_rate)),
            playing: false,
            scope,
            channels,
        }
    }

    fn process_commands(&mut self) {
        if let Some(retired) = self.retired_pending.take() {
            match self.retired_tx.push(retired) {
                Ok(()) => {}
                Err(rtrb::PushError::Full(retired)) => {
                    self.retired_pending = Some(retired);
                    return;
                }
            }
        }

        for _ in 0..64 {
            let Ok(command) = self.rx.pop() else {
                break;
            };
            match command {
                Cmd::Play(playing) => self.playing = playing,
                Cmd::Stop => {
                    self.playing = false;
                    if let Some(graph) = &mut self.graph {
                        graph.reset_devices();
                    }
                }
                Cmd::SetFreq(value) => {
                    if let Some(oscillator) = &mut self.legacy_oscillator {
                        oscillator.set_frequency(value);
                    }
                }
                Cmd::SetAmplitude(value) => {
                    if let Some(oscillator) = &mut self.legacy_oscillator {
                        oscillator.set_amplitude(value);
                    }
                }
                Cmd::SetWaveform(value) => {
                    if let Some(oscillator) = &mut self.legacy_oscillator {
                        oscillator.set_waveform(value);
                    }
                }
                Cmd::InstallGraph(graph) => {
                    if let Some(retired) = self.graph.replace(graph) {
                        if let Err(rtrb::PushError::Full(retired)) = self.retired_tx.push(retired) {
                            self.retired_pending = Some(retired);
                            break;
                        }
                    }
                    self.legacy_oscillator = None;
                }
                Cmd::SetTrackGain(id, gain) => {
                    if let Some(graph) = &mut self.graph {
                        let _ = graph.set_track_gain(id, gain);
                    }
                }
                Cmd::SetTrackMixState(id, muted, solo) => {
                    if let Some(graph) = &mut self.graph {
                        let _ = graph.set_track_mix_state(id, muted, solo);
                    }
                }
                Cmd::SetMasterGain(gain) => {
                    if let Some(graph) = &mut self.graph {
                        let _ = graph.set_master_gain(gain);
                    }
                }
                Cmd::SetDeviceParameter(track, device, parameter, value) => {
                    if let Some(graph) = &mut self.graph {
                        let _ = graph.set_device_parameter(track, device, parameter, value);
                    }
                }
                Cmd::Midi(track, device, event) => {
                    if let Some(graph) = &mut self.graph {
                        let _ = graph.handle_midi(track, device, event);
                    }
                }
            }
        }
    }

    fn process_interleaved(&mut self, output: &mut [f32]) {
        self.process_commands();
        if let Some(graph) = &mut self.graph {
            if !self.playing {
                output.fill(0.0);
            } else {
                let max_samples = graph.max_block_samples();
                let mut offset = 0;
                while offset < output.len() {
                    let remaining = output.len() - offset;
                    let aligned = remaining - remaining % self.channels;
                    if aligned == 0 {
                        output[offset..].fill(0.0);
                        break;
                    }
                    let count = aligned.min(max_samples);
                    let count = count - count % self.channels;
                    if graph
                        .process_block(&mut output[offset..offset + count])
                        .is_err()
                    {
                        output[offset..offset + count].fill(0.0);
                    }
                    offset += count;
                }
            }
        } else if let Some(oscillator) = &mut self.legacy_oscillator {
            for frame in output.chunks_mut(self.channels) {
                let sample = if self.playing {
                    oscillator.next_sample()
                } else {
                    0.0
                };
                frame.fill(sample);
            }
        } else {
            output.fill(0.0);
        }

        for frame in output.chunks_exact(self.channels) {
            let mono = frame.iter().sum::<f32>() / self.channels as f32;
            self.scope.push(mono);
        }
    }
}

#[cfg(target_os = "android")]
mod imp {
    use super::*;
    use crate::scope::{ScopeConsumer, create_scope_buffer};
    use oboe::*;

    impl AudioOutputCallback for Synth {
        type FrameType = (f32, Stereo);

        fn on_audio_ready(
            &mut self,
            _stream: &mut dyn AudioOutputStreamSafe,
            output: &mut [(f32, f32)],
        ) -> DataCallbackResult {
            const MAX_FRAMES: usize = 1024;
            let mut interleaved = [0.0_f32; MAX_FRAMES * 2];
            for frames in output.chunks_mut(MAX_FRAMES) {
                let samples = frames.len() * 2;
                self.process_interleaved(&mut interleaved[..samples]);
                for (frame, pair) in frames
                    .iter_mut()
                    .zip(interleaved[..samples].chunks_exact(2))
                {
                    *frame = (pair[0], pair[1]);
                }
            }
            DataCallbackResult::Continue
        }
    }

    pub struct Engine {
        _stream: AudioStreamAsync<Output, Synth>,
        tx: rtrb::Producer<Cmd>,
        retired: ScopeRetired,
        scope: ScopeConsumer,
        spec: ProcessSpec,
    }

    type ScopeRetired = rtrb::Consumer<Box<OfflineAudioGraph>>;

    impl Engine {
        #[allow(dead_code)] // Keep the legacy entry point as a fallback.
        pub fn start() -> std::result::Result<Self, String> {
            Self::start_internal(None)
        }

        pub fn start_with_graph<F>(builder: F) -> std::result::Result<Self, String>
        where
            F: FnOnce(ProcessSpec) -> std::result::Result<OfflineAudioGraph, &'static str>
                + 'static,
        {
            Self::start_internal(Some(Box::new(builder)))
        }

        fn start_internal(builder: Option<GraphBuilder>) -> std::result::Result<Self, String> {
            let (tx, rx) = rtrb::RingBuffer::new(256);
            let (retired_tx, retired_rx) = rtrb::RingBuffer::new(8);
            let (scope_tx, scope_rx) = create_scope_buffer();
            let sample_rate = 48_000.0;
            let channels = 2;
            let spec = ProcessSpec {
                sample_rate,
                channels,
                max_block_size: 1024,
            };
            let graph = builder
                .map(|build| build(spec))
                .transpose()
                .map_err(str::to_owned)?;

            let mut stream = AudioStreamBuilder::default()
                .set_performance_mode(PerformanceMode::LowLatency)
                .set_sharing_mode(SharingMode::Exclusive)
                .set_format::<f32>()
                .set_channel_count::<Stereo>()
                .set_sample_rate(48_000)
                .set_callback(Synth::new(
                    rx,
                    retired_tx,
                    scope_tx,
                    sample_rate,
                    channels,
                    graph,
                ))
                .open_stream()
                .map_err(|error| error.to_string())?;
            stream.start().map_err(|error| error.to_string())?;
            Ok(Self {
                _stream: stream,
                tx,
                retired: retired_rx,
                scope: scope_rx,
                spec,
            })
        }

        pub fn send(&mut self, command: Cmd) -> std::result::Result<(), Cmd> {
            self.tx.push(command).map_err(|error| match error {
                rtrb::PushError::Full(command) => command,
            })
        }

        pub fn reclaim_retired(&mut self) {
            while self.retired.pop().is_ok() {}
        }

        pub fn read_scope_samples(&mut self, output: &mut [f32]) -> usize {
            self.scope.read_samples(output)
        }

        pub fn process_spec(&self) -> ProcessSpec {
            self.spec
        }
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use super::*;
    use crate::scope::{ScopeConsumer, create_scope_buffer};
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{SampleFormat, Stream, StreamConfig};

    pub struct Engine {
        _stream: Stream,
        tx: rtrb::Producer<Cmd>,
        retired: rtrb::Consumer<Box<OfflineAudioGraph>>,
        scope: ScopeConsumer,
        spec: ProcessSpec,
    }

    impl Engine {
        #[allow(dead_code)] // Keep the legacy entry point as a fallback.
        pub fn start() -> Result<Self, String> {
            Self::start_internal(None)
        }

        pub fn start_with_graph<F>(builder: F) -> Result<Self, String>
        where
            F: FnOnce(ProcessSpec) -> Result<OfflineAudioGraph, &'static str> + 'static,
        {
            Self::start_internal(Some(Box::new(builder)))
        }

        fn start_internal(builder: Option<GraphBuilder>) -> Result<Self, String> {
            let host = cpal::default_host();
            let device = host
                .default_output_device()
                .ok_or("No audio output device found")?;
            let supported = device.default_output_config().map_err(|e| e.to_string())?;
            let sample_rate = supported.sample_rate().0 as f32;
            let channels = supported.channels() as usize;
            let sample_format = supported.sample_format();
            let config: StreamConfig = supported.into();
            let spec = ProcessSpec {
                sample_rate,
                channels,
                max_block_size: 1024,
            };
            let graph = builder
                .map(|build| build(spec))
                .transpose()
                .map_err(str::to_owned)?;
            let (tx, rx) = rtrb::RingBuffer::new(256);
            let (retired_tx, retired_rx) = rtrb::RingBuffer::new(8);
            let (scope_tx, scope_rx) = create_scope_buffer();

            let stream = match sample_format {
                SampleFormat::F32 => {
                    let mut synth =
                        Synth::new(rx, retired_tx, scope_tx, sample_rate, channels, graph);
                    device.build_output_stream(
                        &config,
                        move |output: &mut [f32], _| synth.process_interleaved(output),
                        |error| eprintln!("Audio stream error: {error}"),
                        None,
                    )
                }
                _ => {
                    return Err(format!(
                        "Unsupported audio sample format: {sample_format:?}"
                    ));
                }
            }
            .map_err(|error| error.to_string())?;
            stream.play().map_err(|error| error.to_string())?;
            Ok(Self {
                _stream: stream,
                tx,
                retired: retired_rx,
                scope: scope_rx,
                spec,
            })
        }

        pub fn send(&mut self, command: Cmd) -> Result<(), Cmd> {
            self.tx.push(command).map_err(|error| match error {
                rtrb::PushError::Full(command) => command,
            })
        }

        pub fn reclaim_retired(&mut self) {
            while self.retired.pop().is_ok() {}
        }

        pub fn read_scope_samples(&mut self, output: &mut [f32]) -> usize {
            self.scope.read_samples(output)
        }

        pub fn process_spec(&self) -> ProcessSpec {
            self.spec
        }
    }
}

pub use imp::Engine;
