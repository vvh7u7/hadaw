use crate::devices::{DeviceId, MidiEvent, ParameterId, ParameterValue, ProcessSpec};
use crate::offline::OfflineAudioGraph;
use crate::tracks::TrackId;
use crate::transport::clock::TransportClock;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI8, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[allow(dead_code)] // Legacy oscillator commands remain available for the fallback engine.
pub enum Cmd {
    Play(bool),
    Stop,
    SetFreq(f32),
    SetAmplitude(f32),
    SetWaveform(crate::dsp::oscillator::Waveform),
    SetBpm(f64),
    InstallGraph(Box<OfflineAudioGraph>),
    SetTrackGain(TrackId, f32),
    SetTrackMixState(TrackId, bool, bool),
    SetMasterGain(f32),
    SetDeviceParameter(TrackId, DeviceId, ParameterId, ParameterValue),
    Midi(TrackId, DeviceId, MidiEvent),
}

type GraphBuilder = Box<dyn FnOnce(ProcessSpec) -> Result<OfflineAudioGraph, &'static str>>;

const PLAY_PENDING_NONE: i8 = -1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum EngineState {
    Starting = 0,
    Running = 1,
    Failed = 2,
    ShuttingDown = 3,
    Stopped = 4,
}

impl EngineState {
    fn from_raw(value: u8) -> Self {
        match value {
            1 => Self::Running,
            2 => Self::Failed,
            3 => Self::ShuttingDown,
            4 => Self::Stopped,
            _ => Self::Starting,
        }
    }
}

/// UI-side callback liveness check. Three unchanged UI timer samples stop
/// recovery attempts; a later callback resumes them automatically.
#[derive(Default)]
pub(crate) struct CallbackWatch {
    last_count: usize,
    stalled_ticks: u8,
}

impl CallbackWatch {
    pub(crate) fn is_responsive(&mut self, count: usize, backend_failed: bool) -> bool {
        if count == self.last_count {
            self.stalled_ticks = self.stalled_ticks.saturating_add(1);
        } else {
            self.stalled_ticks = 0;
            self.last_count = count;
        }
        !backend_failed && self.stalled_ticks < 3
    }
}

/// Lock-free signals shared by the UI producer and the audio callback.
/// The callback only performs atomic loads/stores; it never allocates or locks.
struct EngineSignals {
    callback_count: AtomicUsize,
    backend_failed: AtomicBool,
    runtime_dirty: AtomicBool,
    generation: AtomicU64,
    pending_play: AtomicI8,
    panic: AtomicBool,
    shutdown_requested: AtomicBool,
    shutdown_acknowledged: AtomicBool,
    state: AtomicU8,
    runtime_error: AtomicBool,
    /// Latest accepted BPM. The callback reconciles this mailbox every block,
    /// so a full SPSC queue cannot lose a project transport value.
    transport_bpm_bits: AtomicU64,
    transport_position_ticks: AtomicU64,
    transport_playing: AtomicBool,
}

impl EngineSignals {
    fn new() -> Self {
        Self {
            callback_count: AtomicUsize::new(0),
            backend_failed: AtomicBool::new(false),
            runtime_dirty: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            pending_play: AtomicI8::new(PLAY_PENDING_NONE),
            panic: AtomicBool::new(false),
            shutdown_requested: AtomicBool::new(false),
            shutdown_acknowledged: AtomicBool::new(false),
            state: AtomicU8::new(EngineState::Running as u8),
            runtime_error: AtomicBool::new(false),
            transport_bpm_bits: AtomicU64::new(120.0_f64.to_bits()),
            transport_position_ticks: AtomicU64::new(0),
            transport_playing: AtomicBool::new(false),
        }
    }
}

/// Producer-side policy for the SPSC command queue. It preserves recovery
/// information when a command cannot be enqueued.
struct CommandSender {
    tx: Option<rtrb::Producer<Cmd>>,
    signals: Arc<EngineSignals>,
    closed: bool,
}

impl CommandSender {
    fn send(&mut self, command: Cmd) -> Result<(), Cmd> {
        if self.closed
            || EngineState::from_raw(self.signals.state.load(Ordering::Acquire))
                != EngineState::Running
        {
            return Err(command);
        }
        let Some(tx) = self.tx.as_mut() else {
            return Err(command);
        };
        if let Cmd::SetBpm(bpm) = &command {
            if !bpm.is_finite() || !(20.0..=999.0).contains(bpm) {
                return Err(command);
            }
            self.signals
                .transport_bpm_bits
                .store(bpm.to_bits(), Ordering::Release);
        }
        let is_install = matches!(&command, Cmd::InstallGraph(_));
        let is_project_state = matches!(
            &command,
            Cmd::InstallGraph(_)
                | Cmd::SetTrackGain(..)
                | Cmd::SetTrackMixState(..)
                | Cmd::SetMasterGain(..)
                | Cmd::SetDeviceParameter(..)
        );
        let is_play = matches!(&command, Cmd::Play(_));
        let is_stop = matches!(&command, Cmd::Stop);
        if is_stop {
            self.signals.generation.fetch_add(1, Ordering::AcqRel);
        }
        if is_project_state {
            self.signals.generation.fetch_add(1, Ordering::AcqRel);
        }
        match tx.push(command) {
            Ok(()) => {
                if is_install {
                    self.signals.runtime_dirty.store(false, Ordering::Release);
                }
                if is_play {
                    self.signals
                        .pending_play
                        .store(PLAY_PENDING_NONE, Ordering::Release);
                }
                if is_stop {
                    self.signals
                        .pending_play
                        .store(PLAY_PENDING_NONE, Ordering::Release);
                }
                Ok(())
            }
            Err(rtrb::PushError::Full(command)) => {
                if matches!(&command, Cmd::SetBpm(_)) {
                    // The latest-value mailbox is authoritative for BPM; the
                    // callback applies it without a timer retry or queue slot.
                    return Ok(());
                }
                match &command {
                    Cmd::InstallGraph(_)
                    | Cmd::SetTrackGain(..)
                    | Cmd::SetTrackMixState(..)
                    | Cmd::SetMasterGain(..)
                    | Cmd::SetDeviceParameter(..) => {
                        self.signals.runtime_dirty.store(true, Ordering::Release);
                    }
                    Cmd::Play(playing) => {
                        self.signals
                            .pending_play
                            .store(i8::from(*playing), Ordering::Release);
                    }
                    Cmd::Stop => {
                        self.signals.pending_play.store(0, Ordering::Release);
                        self.signals.panic.store(true, Ordering::Release);
                    }
                    Cmd::Midi(_, _, MidiEvent::NoteOff { .. } | MidiEvent::AllNotesOff) => {
                        // A broad reset is safer than leaving a voice latched.
                        self.signals.panic.store(true, Ordering::Release);
                    }
                    Cmd::Midi(..)
                    | Cmd::SetFreq(..)
                    | Cmd::SetAmplitude(..)
                    | Cmd::SetWaveform(..)
                    | Cmd::SetBpm(..) => {}
                }
                Err(command)
            }
        }
    }

    fn release(&mut self) {
        self.closed = true;
        self.tx.take();
    }
}

/// Requests callback detachment and drains graph ownership on the calling
/// control thread. A stopped/failed callback gets a bounded backend teardown
/// fallback rather than an unbounded wait.
fn detach_graphs_on_control_thread(
    commands: &mut CommandSender,
    signals: &EngineSignals,
    retired: &mut rtrb::Consumer<Box<OfflineAudioGraph>>,
) -> bool {
    commands.closed = true;
    signals
        .state
        .store(EngineState::ShuttingDown as u8, Ordering::Release);
    signals
        .pending_play
        .store(PLAY_PENDING_NONE, Ordering::Release);
    signals.shutdown_requested.store(true, Ordering::Release);

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        while let Ok(graph) = retired.pop() {
            drop(graph);
        }
        if signals.shutdown_acknowledged.load(Ordering::Acquire) {
            while let Ok(graph) = retired.pop() {
                drop(graph);
            }
            return true;
        }
        if signals.backend_failed.load(Ordering::Acquire) || Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

struct Synth {
    rx: rtrb::Consumer<Cmd>,
    retired_tx: rtrb::Producer<Box<OfflineAudioGraph>>,
    retired_pending: Option<Box<OfflineAudioGraph>>,
    graph: Option<Box<OfflineAudioGraph>>,
    legacy_oscillator: Option<crate::dsp::oscillator::Oscillator>,
    transport: TransportClock,
    playing: bool,
    scope: crate::scope::ScopeProducer,
    channels: usize,
    signals: Arc<EngineSignals>,
}

impl Synth {
    fn new(
        rx: rtrb::Consumer<Cmd>,
        retired_tx: rtrb::Producer<Box<OfflineAudioGraph>>,
        scope: crate::scope::ScopeProducer,
        channels: usize,
        transport: TransportClock,
        graph: Option<OfflineAudioGraph>,
        signals: Arc<EngineSignals>,
    ) -> Self {
        let legacy = graph.is_none();
        let sample_rate = transport.sample_rate() as f32;
        let graph = graph.map(Box::new);
        Self {
            rx,
            retired_tx,
            retired_pending: None,
            graph,
            legacy_oscillator: legacy.then(|| crate::dsp::oscillator::Oscillator::new(sample_rate)),
            transport,
            playing: false,
            scope,
            channels,
            signals,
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
                Cmd::Play(playing) => {
                    self.playing = playing;
                    if playing {
                        self.transport.start();
                    } else {
                        self.transport.stop();
                    }
                }
                Cmd::Stop => {
                    self.playing = false;
                    self.transport.stop();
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
                Cmd::SetBpm(bpm) => {
                    let _ = self.transport.set_bpm(bpm);
                }
                Cmd::InstallGraph(graph) => {
                    // Snapshots contain prepared devices with reset runtime
                    // state, so structural replacement deliberately cuts live
                    // voices instead of carrying state across graph versions.
                    if let Some(retired) = self.graph.replace(graph)
                        && let Err(rtrb::PushError::Full(retired)) = self.retired_tx.push(retired)
                    {
                        self.retired_pending = Some(retired);
                        break;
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

    fn reconcile_transport_bpm(&mut self) {
        let latest_bpm = f64::from_bits(self.signals.transport_bpm_bits.load(Ordering::Acquire));
        if latest_bpm != self.transport.bpm() {
            let _ = self.transport.set_bpm(latest_bpm);
        }
    }

    /// Moves every graph out of callback-owned storage without waiting. The
    /// control thread drains the retired SPSC concurrently and frees graphs.
    fn shutdown_callback(&mut self) {
        self.playing = false;
        self.transport.stop();

        if let Some(retired) = self.retired_pending.take()
            && let Err(rtrb::PushError::Full(retired)) = self.retired_tx.push(retired)
        {
            self.retired_pending = Some(retired);
            return;
        }

        for _ in 0..64 {
            let Ok(command) = self.rx.pop() else {
                break;
            };
            if let Cmd::InstallGraph(graph) = command
                && let Err(rtrb::PushError::Full(graph)) = self.retired_tx.push(graph)
            {
                self.retired_pending = Some(graph);
                return;
            }
        }
        if !self.rx.is_empty() {
            return;
        }

        if let Some(graph) = self.graph.take()
            && let Err(rtrb::PushError::Full(graph)) = self.retired_tx.push(graph)
        {
            self.retired_pending = Some(graph);
            return;
        }

        self.signals
            .shutdown_acknowledged
            .store(true, Ordering::Release);
    }

    fn process_interleaved(&mut self, output: &mut [f32]) {
        self.signals.callback_count.fetch_add(1, Ordering::Release);
        if self.signals.shutdown_requested.load(Ordering::Acquire) {
            self.shutdown_callback();
            output.fill(0.0);
            return;
        }
        if EngineState::from_raw(self.signals.state.load(Ordering::Acquire)) != EngineState::Running
        {
            output.fill(0.0);
            return;
        }
        self.process_commands();
        self.reconcile_transport_bpm();
        if self.signals.panic.swap(false, Ordering::AcqRel) {
            if let Some(graph) = &mut self.graph {
                graph.reset_devices();
            }
            if let Some(oscillator) = &mut self.legacy_oscillator {
                oscillator.reset_phase();
            }
        }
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

        if !self.signals.shutdown_requested.load(Ordering::Acquire)
            && EngineState::from_raw(self.signals.state.load(Ordering::Acquire))
                == EngineState::Running
        {
            self.transport.advance_frames(output.len() / self.channels);
            self.signals
                .transport_position_ticks
                .store(self.transport.absolute_ticks(), Ordering::Release);
            self.signals
                .transport_playing
                .store(self.transport.is_running(), Ordering::Release);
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

        fn on_error_before_close(
            &mut self,
            _stream: &mut dyn AudioOutputStreamSafe,
            _error: Error,
        ) {
            self.signals.backend_failed.store(true, Ordering::Release);
            self.signals.runtime_error.store(true, Ordering::Release);
            self.signals
                .state
                .store(EngineState::Failed as u8, Ordering::Release);
        }

        fn on_error_after_close(&mut self, _stream: &mut dyn AudioOutputStreamSafe, _error: Error) {
            self.signals.backend_failed.store(true, Ordering::Release);
            self.signals.runtime_error.store(true, Ordering::Release);
            self.signals
                .state
                .store(EngineState::Failed as u8, Ordering::Release);
        }
    }

    pub struct Engine {
        stream: Option<AudioStreamAsync<Output, Synth>>,
        commands: CommandSender,
        pub(super) signals: Arc<EngineSignals>,
        retired: ScopeRetired,
        scope: ScopeConsumer,
        spec: ProcessSpec,
        shutdown_complete: bool,
        startup_error: Option<String>,
    }

    type ScopeRetired = rtrb::Consumer<Box<OfflineAudioGraph>>;

    impl Engine {
        pub fn unavailable(error: String) -> Self {
            let (tx, rx) = rtrb::RingBuffer::new(1);
            drop(rx);
            let (_retired_tx, retired) = rtrb::RingBuffer::new(1);
            let (scope_tx, scope) = create_scope_buffer();
            drop(scope_tx);
            let signals = Arc::new(EngineSignals::new());
            signals.backend_failed.store(true, Ordering::Release);
            signals.runtime_error.store(true, Ordering::Release);
            signals
                .state
                .store(EngineState::Failed as u8, Ordering::Release);
            Self {
                stream: None,
                commands: CommandSender {
                    tx: Some(tx),
                    signals: signals.clone(),
                    closed: false,
                },
                signals,
                retired,
                scope,
                spec: ProcessSpec {
                    sample_rate: 48_000.0,
                    channels: 2,
                    max_block_size: 1024,
                },
                shutdown_complete: false,
                startup_error: Some(error),
            }
        }

        #[allow(dead_code)] // Keep the legacy entry point as a fallback.
        pub fn start() -> std::result::Result<Self, String> {
            Self::start_internal(None, 120.0)
        }

        pub fn start_with_graph<F>(
            builder: F,
            initial_bpm: f64,
        ) -> std::result::Result<Self, String>
        where
            F: FnOnce(ProcessSpec) -> std::result::Result<OfflineAudioGraph, &'static str>
                + 'static,
        {
            Self::start_internal(Some(Box::new(builder)), initial_bpm)
        }

        fn start_internal(
            builder: Option<GraphBuilder>,
            initial_bpm: f64,
        ) -> std::result::Result<Self, String> {
            let (tx, rx) = rtrb::RingBuffer::new(256);
            let (retired_tx, retired_rx) = rtrb::RingBuffer::new(8);
            let (scope_tx, scope_rx) = create_scope_buffer();
            let signals = Arc::new(EngineSignals::new());
            signals
                .state
                .store(EngineState::Starting as u8, Ordering::Release);
            signals
                .transport_bpm_bits
                .store(initial_bpm.to_bits(), Ordering::Release);
            let sample_rate = 48_000.0;
            let channels = 2;
            let spec = ProcessSpec {
                sample_rate,
                channels,
                max_block_size: 1024,
            };
            let transport =
                TransportClock::new(spec.sample_rate as f64, initial_bpm).map_err(str::to_owned)?;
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
                    channels,
                    transport,
                    graph,
                    signals.clone(),
                ))
                .open_stream()
                .map_err(|error| error.to_string())?;
            stream.start().map_err(|error| error.to_string())?;
            let _ = signals.state.compare_exchange(
                EngineState::Starting as u8,
                EngineState::Running as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            Ok(Self {
                stream: Some(stream),
                commands: CommandSender {
                    tx: Some(tx),
                    signals: signals.clone(),
                    closed: false,
                },
                signals,
                retired: retired_rx,
                scope: scope_rx,
                spec,
                shutdown_complete: false,
                startup_error: None,
            })
        }

        pub fn send(&mut self, command: Cmd) -> std::result::Result<(), Cmd> {
            self.commands.send(command)
        }

        pub fn callback_count(&self) -> usize {
            self.signals.callback_count.load(Ordering::Acquire)
        }

        pub fn backend_failed(&self) -> bool {
            self.signals.backend_failed.load(Ordering::Acquire)
        }

        pub fn state(&self) -> EngineState {
            EngineState::from_raw(self.signals.state.load(Ordering::Acquire))
        }

        pub fn transport_position_ticks(&self) -> u64 {
            self.signals
                .transport_position_ticks
                .load(Ordering::Acquire)
        }

        pub fn transport_is_playing(&self) -> bool {
            self.signals.transport_playing.load(Ordering::Acquire)
        }

        pub fn mark_runtime_failed(&self) {
            self.signals.backend_failed.store(true, Ordering::Release);
            self.signals.runtime_error.store(true, Ordering::Release);
            self.signals
                .state
                .store(EngineState::Failed as u8, Ordering::Release);
        }

        pub fn error_message(&self) -> Option<&str> {
            self.startup_error.as_deref().or_else(|| {
                self.signals
                    .runtime_error
                    .load(Ordering::Acquire)
                    .then_some("Audio backend stopped unexpectedly")
            })
        }

        pub fn runtime_dirty(&self) -> bool {
            self.signals.runtime_dirty.load(Ordering::Acquire)
        }

        pub fn runtime_generation(&self) -> u64 {
            self.signals.generation.load(Ordering::Acquire)
        }

        pub fn mark_runtime_dirty(&self) {
            self.signals.generation.fetch_add(1, Ordering::AcqRel);
            self.signals.runtime_dirty.store(true, Ordering::Release);
        }

        pub fn pending_play(&self) -> Option<bool> {
            match self.signals.pending_play.load(Ordering::Acquire) {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            }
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

        pub fn shutdown(&mut self) -> std::result::Result<(), String> {
            if self.shutdown_complete {
                self.reclaim_retired();
                return Ok(());
            }
            if self.stream.is_none() {
                self.commands.release();
                self.reclaim_retired();
                self.shutdown_complete = true;
                self.signals
                    .state
                    .store(EngineState::Stopped as u8, Ordering::Release);
                return Ok(());
            }

            let detached = detach_graphs_on_control_thread(
                &mut self.commands,
                &self.signals,
                &mut self.retired,
            );
            let stop_error = self
                .stream
                .as_mut()
                .and_then(|stream| stream.stop().err().map(|error| error.to_string()));
            self.stream.take();
            self.commands.release();
            self.reclaim_retired();
            self.shutdown_complete = true;
            self.signals
                .state
                .store(EngineState::Stopped as u8, Ordering::Release);

            if !detached {
                Err("Audio callback did not acknowledge graph detachment; backend teardown fallback used".into())
            } else if let Some(error) = stop_error {
                Err(format!("Audio stream stop failed: {error}"))
            } else {
                Ok(())
            }
        }
    }

    impl Drop for Engine {
        fn drop(&mut self) {
            let _ = self.shutdown();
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
        stream: Option<Stream>,
        commands: CommandSender,
        pub(super) signals: Arc<EngineSignals>,
        retired: rtrb::Consumer<Box<OfflineAudioGraph>>,
        scope: ScopeConsumer,
        spec: ProcessSpec,
        shutdown_complete: bool,
        startup_error: Option<String>,
    }

    impl Engine {
        pub fn unavailable(error: String) -> Self {
            let (tx, rx) = rtrb::RingBuffer::new(1);
            drop(rx);
            let (_retired_tx, retired) = rtrb::RingBuffer::new(1);
            let (scope_tx, scope) = create_scope_buffer();
            drop(scope_tx);
            let signals = Arc::new(EngineSignals::new());
            signals.backend_failed.store(true, Ordering::Release);
            signals.runtime_error.store(true, Ordering::Release);
            signals
                .state
                .store(EngineState::Failed as u8, Ordering::Release);
            Self {
                stream: None,
                commands: CommandSender {
                    tx: Some(tx),
                    signals: signals.clone(),
                    closed: false,
                },
                signals,
                retired,
                scope,
                spec: ProcessSpec {
                    sample_rate: 48_000.0,
                    channels: 2,
                    max_block_size: 1024,
                },
                shutdown_complete: false,
                startup_error: Some(error),
            }
        }

        #[allow(dead_code)] // Keep the legacy entry point as a fallback.
        pub fn start() -> Result<Self, String> {
            Self::start_internal(None, 120.0)
        }

        pub fn start_with_graph<F>(builder: F, initial_bpm: f64) -> Result<Self, String>
        where
            F: FnOnce(ProcessSpec) -> Result<OfflineAudioGraph, &'static str> + 'static,
        {
            Self::start_internal(Some(Box::new(builder)), initial_bpm)
        }

        fn start_internal(builder: Option<GraphBuilder>, initial_bpm: f64) -> Result<Self, String> {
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
            let transport =
                TransportClock::new(spec.sample_rate as f64, initial_bpm).map_err(str::to_owned)?;
            let graph = builder
                .map(|build| build(spec))
                .transpose()
                .map_err(str::to_owned)?;
            let (tx, rx) = rtrb::RingBuffer::new(256);
            let (retired_tx, retired_rx) = rtrb::RingBuffer::new(8);
            let (scope_tx, scope_rx) = create_scope_buffer();
            let signals = Arc::new(EngineSignals::new());
            signals
                .state
                .store(EngineState::Starting as u8, Ordering::Release);
            signals
                .transport_bpm_bits
                .store(initial_bpm.to_bits(), Ordering::Release);

            let stream = match sample_format {
                SampleFormat::F32 => {
                    let mut synth = Synth::new(
                        rx,
                        retired_tx,
                        scope_tx,
                        channels,
                        transport,
                        graph,
                        signals.clone(),
                    );
                    let error_signals = signals.clone();
                    device.build_output_stream(
                        &config,
                        move |output: &mut [f32], _| synth.process_interleaved(output),
                        move |error| {
                            error_signals.backend_failed.store(true, Ordering::Release);
                            error_signals.runtime_error.store(true, Ordering::Release);
                            error_signals
                                .state
                                .store(EngineState::Failed as u8, Ordering::Release);
                            eprintln!("Audio stream error: {error}");
                        },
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
            let _ = signals.state.compare_exchange(
                EngineState::Starting as u8,
                EngineState::Running as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            Ok(Self {
                stream: Some(stream),
                commands: CommandSender {
                    tx: Some(tx),
                    signals: signals.clone(),
                    closed: false,
                },
                signals,
                retired: retired_rx,
                scope: scope_rx,
                spec,
                shutdown_complete: false,
                startup_error: None,
            })
        }

        pub fn send(&mut self, command: Cmd) -> Result<(), Cmd> {
            self.commands.send(command)
        }

        pub fn callback_count(&self) -> usize {
            self.signals.callback_count.load(Ordering::Acquire)
        }

        pub fn backend_failed(&self) -> bool {
            self.signals.backend_failed.load(Ordering::Acquire)
        }

        pub fn state(&self) -> EngineState {
            EngineState::from_raw(self.signals.state.load(Ordering::Acquire))
        }

        pub fn transport_position_ticks(&self) -> u64 {
            self.signals
                .transport_position_ticks
                .load(Ordering::Acquire)
        }

        pub fn transport_is_playing(&self) -> bool {
            self.signals.transport_playing.load(Ordering::Acquire)
        }

        pub fn mark_runtime_failed(&self) {
            self.signals.backend_failed.store(true, Ordering::Release);
            self.signals.runtime_error.store(true, Ordering::Release);
            self.signals
                .state
                .store(EngineState::Failed as u8, Ordering::Release);
        }

        pub fn error_message(&self) -> Option<&str> {
            self.startup_error.as_deref().or_else(|| {
                self.signals
                    .runtime_error
                    .load(Ordering::Acquire)
                    .then_some("Audio backend stopped unexpectedly")
            })
        }

        pub fn runtime_dirty(&self) -> bool {
            self.signals.runtime_dirty.load(Ordering::Acquire)
        }

        pub fn runtime_generation(&self) -> u64 {
            self.signals.generation.load(Ordering::Acquire)
        }

        pub fn mark_runtime_dirty(&self) {
            self.signals.generation.fetch_add(1, Ordering::AcqRel);
            self.signals.runtime_dirty.store(true, Ordering::Release);
        }

        pub fn pending_play(&self) -> Option<bool> {
            match self.signals.pending_play.load(Ordering::Acquire) {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            }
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

        pub fn shutdown(&mut self) -> Result<(), String> {
            if self.shutdown_complete {
                self.reclaim_retired();
                return Ok(());
            }
            if self.stream.is_none() {
                self.commands.release();
                self.reclaim_retired();
                self.shutdown_complete = true;
                self.signals
                    .state
                    .store(EngineState::Stopped as u8, Ordering::Release);
                return Ok(());
            }

            let detached = detach_graphs_on_control_thread(
                &mut self.commands,
                &self.signals,
                &mut self.retired,
            );
            let stop_error = self
                .stream
                .as_ref()
                .and_then(|stream| stream.pause().err().map(|error| error.to_string()));
            self.stream.take();
            self.commands.release();
            self.reclaim_retired();
            self.shutdown_complete = true;
            self.signals
                .state
                .store(EngineState::Stopped as u8, Ordering::Release);

            if !detached {
                Err("Audio callback did not acknowledge graph detachment; backend teardown fallback used".into())
            } else if let Some(error) = stop_error {
                Err(format!("Audio stream pause failed: {error}"))
            } else {
                Ok(())
            }
        }
    }

    impl Drop for Engine {
        fn drop(&mut self) {
            let _ = self.shutdown();
        }
    }
}

pub use imp::Engine;

#[cfg(test)]
mod recovery_tests {
    use super::*;
    use crate::core::Project;
    use crate::devices::{
        AudioProcessor, Device, DeviceInfo, DeviceKind, ParameterId, ParameterInfo, ParameterValue,
        PolySynthDevice, ProcessContext, ProcessSpec,
    };
    use crate::mixer::Mixer;
    use crate::offline::OfflineAudioGraph;
    use crate::scope::create_scope_buffer;
    use crate::tracks::TrackType;
    use std::hash::{Hash, Hasher};
    use std::sync::atomic::AtomicU64;

    struct DropProbeDevice {
        info: DeviceInfo,
        thread_tag: Arc<AtomicU64>,
        report_drop: bool,
    }

    impl Drop for DropProbeDevice {
        fn drop(&mut self) {
            if self.report_drop {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                std::thread::current().id().hash(&mut hasher);
                self.thread_tag.store(hasher.finish(), Ordering::Release);
            }
        }
    }

    impl AudioProcessor for DropProbeDevice {
        fn prepare(&mut self, _spec: ProcessSpec) -> Result<(), &'static str> {
            Ok(())
        }

        fn process(&mut self, _buffer: &mut [f32], _context: &ProcessContext) {}

        fn reset(&mut self) {}
    }

    impl Device for DropProbeDevice {
        fn info(&self) -> &DeviceInfo {
            &self.info
        }

        fn parameters(&self) -> &[ParameterInfo] {
            &[]
        }

        fn get_parameter(&self, _id: ParameterId) -> Option<ParameterValue> {
            None
        }

        fn set_parameter(
            &mut self,
            _id: ParameterId,
            _value: ParameterValue,
        ) -> Result<(), &'static str> {
            Err("No parameters")
        }

        fn clone_box(&self) -> Option<Box<dyn Device>> {
            Some(Box::new(Self {
                info: self.info.clone(),
                thread_tag: self.thread_tag.clone(),
                report_drop: true,
            }))
        }
    }

    fn current_thread_tag() -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::thread::current().id().hash(&mut hasher);
        hasher.finish()
    }

    fn callback_once(mut synth: Synth) -> Synth {
        std::thread::spawn(move || {
            synth.process_interleaved(&mut [0.0; 128]);
            synth
        })
        .join()
        .unwrap()
    }

    fn probe_graph(spec: ProcessSpec, thread_tag: Arc<AtomicU64>) -> OfflineAudioGraph {
        let mut project = Project::new("probe");
        let track = project.add_track("Instrument", TrackType::Instrument);
        let device = project
            .register_device(DropProbeDevice {
                info: DeviceInfo::new("Drop Probe", "Tests", DeviceKind::Instrument),
                thread_tag,
                report_drop: false,
            })
            .unwrap();
        project.add_device_to_track(track, device).unwrap();
        OfflineAudioGraph::new(
            &project,
            Mixer::new(&[track], spec.sample_rate).unwrap(),
            spec,
        )
        .unwrap()
    }

    fn empty_graph(spec: ProcessSpec) -> OfflineAudioGraph {
        OfflineAudioGraph::new(
            &Project::new("test"),
            Mixer::new(&[], spec.sample_rate).unwrap(),
            spec,
        )
        .unwrap()
    }

    fn spec() -> ProcessSpec {
        ProcessSpec {
            sample_rate: 48_000.0,
            channels: 2,
            max_block_size: 64,
        }
    }

    fn test_synth(
        spec: ProcessSpec,
        bpm: f64,
        graph: Option<OfflineAudioGraph>,
    ) -> (Synth, CommandSender, rtrb::Consumer<Box<OfflineAudioGraph>>) {
        let (command_tx, command_rx) = rtrb::RingBuffer::new(16);
        let (retired_tx, retired_rx) = rtrb::RingBuffer::new(8);
        let (scope_tx, _scope_rx) = create_scope_buffer();
        let signals = Arc::new(EngineSignals::new());
        signals
            .transport_bpm_bits
            .store(bpm.to_bits(), Ordering::Release);
        let clock = TransportClock::new(spec.sample_rate as f64, bpm).unwrap();
        (
            Synth::new(
                command_rx,
                retired_tx,
                scope_tx,
                spec.channels,
                clock,
                graph,
                signals.clone(),
            ),
            CommandSender {
                tx: Some(command_tx),
                signals,
                closed: false,
            },
            retired_rx,
        )
    }

    fn process_frames(synth: &mut Synth, channels: usize, frames: usize) {
        let mut output = vec![0.0; frames * channels];
        synth.process_interleaved(&mut output);
    }

    #[test]
    fn transport_play_pause_resume_and_stop_preserve_position() {
        let spec = spec();
        let (mut synth, mut commands, _retired) = test_synth(spec, 120.0, None);

        assert!(commands.send(Cmd::Play(true)).is_ok());
        process_frames(&mut synth, spec.channels, 24_000);
        assert!(synth.transport.is_running());
        assert_eq!(synth.transport.absolute_ticks(), 960);
        assert_eq!(
            synth
                .signals
                .transport_position_ticks
                .load(Ordering::Acquire),
            960
        );
        assert!(synth.signals.transport_playing.load(Ordering::Acquire));

        assert!(commands.send(Cmd::Play(false)).is_ok());
        process_frames(&mut synth, spec.channels, 3_000);
        assert!(!synth.transport.is_running());
        assert_eq!(synth.transport.absolute_ticks(), 960);
        assert_eq!(
            synth
                .signals
                .transport_position_ticks
                .load(Ordering::Acquire),
            960
        );
        assert!(!synth.signals.transport_playing.load(Ordering::Acquire));

        assert!(commands.send(Cmd::Play(true)).is_ok());
        process_frames(&mut synth, spec.channels, 12_000);
        assert!(synth.transport.is_running());
        assert_eq!(synth.transport.absolute_ticks(), 1_440);
        assert!(synth.signals.transport_playing.load(Ordering::Acquire));

        assert!(commands.send(Cmd::Stop).is_ok());
        process_frames(&mut synth, spec.channels, 1_000);
        assert!(!synth.transport.is_running());
        assert_eq!(synth.transport.absolute_ticks(), 1_440);
        assert_eq!(
            synth
                .signals
                .transport_position_ticks
                .load(Ordering::Acquire),
            1_440
        );
        assert!(!synth.signals.transport_playing.load(Ordering::Acquire));
    }

    #[test]
    fn transport_advances_by_exact_frames_across_callback_sizes() {
        let spec = spec();
        let (mut one_callback, mut one_commands, _) = test_synth(spec, 120.0, None);
        let (mut many_callbacks, mut many_commands, _) = test_synth(spec, 120.0, None);
        assert!(one_commands.send(Cmd::Play(true)).is_ok());
        assert!(many_commands.send(Cmd::Play(true)).is_ok());

        process_frames(&mut one_callback, spec.channels, 24_000);
        for frames in [1, 7, 511, 2_048, 8_193, 13_240] {
            process_frames(&mut many_callbacks, spec.channels, frames);
        }

        assert_eq!(one_callback.transport.absolute_ticks(), 960);
        assert_eq!(many_callbacks.transport.absolute_ticks(), 960);
    }

    #[test]
    fn internal_graph_blocks_count_callback_frames_once_and_replacement_keeps_clock() {
        let spec = spec();
        let (mut synth, mut commands, mut retired) =
            test_synth(spec, 120.0, Some(empty_graph(spec)));
        assert!(commands.send(Cmd::Play(true)).is_ok());
        process_frames(&mut synth, spec.channels, 500);
        assert_eq!(synth.transport.absolute_ticks(), 20);

        assert!(
            commands
                .send(Cmd::InstallGraph(Box::new(empty_graph(spec))))
                .is_ok()
        );
        process_frames(&mut synth, spec.channels, 500);

        assert_eq!(synth.transport.absolute_ticks(), 40);
        assert_eq!(
            synth
                .signals
                .transport_position_ticks
                .load(Ordering::Acquire),
            40
        );
        drop(retired.pop().unwrap());
    }

    #[test]
    fn engine_getter_reads_latest_published_transport_position() {
        let engine = Engine::unavailable("mock device".into());
        engine
            .signals
            .transport_position_ticks
            .store(12_345, Ordering::Release);

        assert_eq!(engine.transport_position_ticks(), 12_345);
    }

    #[test]
    fn failed_and_shutdown_callbacks_do_not_publish_or_advance_position() {
        let spec = spec();
        let (mut failed_synth, mut failed_commands, _) = test_synth(spec, 120.0, None);
        assert!(failed_commands.send(Cmd::Play(true)).is_ok());
        process_frames(&mut failed_synth, spec.channels, 12_000);
        let last_position = failed_synth.transport.absolute_ticks();
        failed_synth
            .signals
            .state
            .store(EngineState::Failed as u8, Ordering::Release);
        process_frames(&mut failed_synth, spec.channels, 24_000);
        assert_eq!(failed_synth.transport.absolute_ticks(), last_position);
        assert_eq!(
            failed_synth
                .signals
                .transport_position_ticks
                .load(Ordering::Acquire),
            last_position
        );

        let (mut shutdown_synth, mut shutdown_commands, _) = test_synth(spec, 120.0, None);
        assert!(shutdown_commands.send(Cmd::Play(true)).is_ok());
        process_frames(&mut shutdown_synth, spec.channels, 12_000);
        let last_position = shutdown_synth.transport.absolute_ticks();
        shutdown_synth
            .signals
            .shutdown_requested
            .store(true, Ordering::Release);
        process_frames(&mut shutdown_synth, spec.channels, 24_000);
        assert_eq!(shutdown_synth.transport.absolute_ticks(), last_position);
        assert_eq!(
            shutdown_synth
                .signals
                .transport_position_ticks
                .load(Ordering::Acquire),
            last_position
        );
    }

    #[test]
    fn transport_uses_the_backend_sample_rate_and_project_bpm() {
        let spec = ProcessSpec {
            sample_rate: 44_100.0,
            channels: 2,
            max_block_size: 64,
        };
        let (mut synth, mut commands, _) = test_synth(spec, 90.0, None);
        assert!(commands.send(Cmd::Play(true)).is_ok());
        process_frames(&mut synth, spec.channels, 22_050);

        assert_eq!(synth.transport.absolute_ticks(), 720);
    }

    #[test]
    fn bpm_change_during_playback_preserves_absolute_position() {
        let spec = spec();
        let (mut synth, mut commands, _) = test_synth(spec, 120.0, None);
        assert!(commands.send(Cmd::Play(true)).is_ok());
        process_frames(&mut synth, spec.channels, 12_000);
        assert_eq!(synth.transport.absolute_ticks(), 480);

        assert!(commands.send(Cmd::SetBpm(60.0)).is_ok());
        process_frames(&mut synth, spec.channels, 24_000);

        assert_eq!(synth.transport.bpm(), 60.0);
        assert_eq!(synth.transport.absolute_ticks(), 960);
    }

    #[test]
    fn bpm_change_during_pause_does_not_advance_position() {
        let spec = spec();
        let (mut synth, mut commands, _) = test_synth(spec, 120.0, None);
        assert!(commands.send(Cmd::Play(true)).is_ok());
        process_frames(&mut synth, spec.channels, 12_000);
        assert!(commands.send(Cmd::Play(false)).is_ok());
        process_frames(&mut synth, spec.channels, 64);
        assert!(commands.send(Cmd::SetBpm(60.0)).is_ok());
        process_frames(&mut synth, spec.channels, 24_000);

        assert_eq!(synth.transport.bpm(), 60.0);
        assert_eq!(synth.transport.absolute_ticks(), 480);
    }

    #[test]
    fn rapid_bpm_commands_leave_the_latest_value_in_the_clock() {
        let spec = spec();
        let (command_tx, command_rx) = rtrb::RingBuffer::new(8);
        let (retired_tx, _retired_rx) = rtrb::RingBuffer::new(1);
        let (scope_tx, _scope_rx) = create_scope_buffer();
        let signals = Arc::new(EngineSignals::new());
        let mut synth = Synth::new(
            command_rx,
            retired_tx,
            scope_tx,
            spec.channels,
            TransportClock::new(spec.sample_rate as f64, 120.0).unwrap(),
            None,
            signals.clone(),
        );
        let mut sender = CommandSender {
            tx: Some(command_tx),
            signals,
            closed: false,
        };

        assert!(sender.send(Cmd::SetBpm(72.0)).is_ok());
        assert!(sender.send(Cmd::SetBpm(111.0)).is_ok());
        assert!(sender.send(Cmd::SetBpm(147.5)).is_ok());
        synth.process_interleaved(&mut []);

        assert_eq!(synth.transport.bpm(), 147.5);
    }

    #[test]
    fn full_command_queue_recovers_latest_bpm_without_retry_commands() {
        let spec = spec();
        let (command_tx, command_rx) = rtrb::RingBuffer::new(1);
        let (retired_tx, _retired_rx) = rtrb::RingBuffer::new(1);
        let (scope_tx, _scope_rx) = create_scope_buffer();
        let signals = Arc::new(EngineSignals::new());
        let mut synth = Synth::new(
            command_rx,
            retired_tx,
            scope_tx,
            spec.channels,
            TransportClock::new(spec.sample_rate as f64, 120.0).unwrap(),
            None,
            signals.clone(),
        );
        let mut sender = CommandSender {
            tx: Some(command_tx),
            signals: signals.clone(),
            closed: false,
        };

        assert!(sender.send(Cmd::Play(true)).is_ok());
        assert!(sender.send(Cmd::SetBpm(80.0)).is_ok());
        assert!(sender.send(Cmd::SetBpm(90.0)).is_ok());
        assert!(sender.send(Cmd::SetBpm(75.0)).is_ok());
        assert!(!signals.runtime_dirty.load(Ordering::Acquire));

        process_frames(&mut synth, spec.channels, 24_000);

        assert_eq!(synth.transport.bpm(), 75.0);
        assert_eq!(synth.transport.absolute_ticks(), 600);
    }

    #[test]
    fn failed_and_stopped_engines_do_not_update_bpm_recovery_state() {
        let (tx, _rx) = rtrb::RingBuffer::new(1);
        let signals = Arc::new(EngineSignals::new());
        let mut sender = CommandSender {
            tx: Some(tx),
            signals: signals.clone(),
            closed: false,
        };
        signals
            .state
            .store(EngineState::Failed as u8, Ordering::Release);
        assert!(sender.send(Cmd::SetBpm(90.0)).is_err());
        assert_eq!(
            f64::from_bits(signals.transport_bpm_bits.load(Ordering::Acquire)),
            120.0
        );
        signals
            .state
            .store(EngineState::Stopped as u8, Ordering::Release);
        assert!(sender.send(Cmd::SetBpm(100.0)).is_err());
        assert_eq!(
            f64::from_bits(signals.transport_bpm_bits.load(Ordering::Acquire)),
            120.0
        );
    }

    #[test]
    fn retry_clock_initialization_uses_current_project_bpm() {
        let spec = spec();
        let mut app = crate::app::Application::new("transport test");
        assert!(
            app.execute(crate::app::AppCommand::SetBpm { bpm: 132.5 })
                .is_ok()
        );
        let (synth, _, _) = test_synth(spec, app.state().bpm, None);

        assert_eq!(synth.transport.bpm(), 132.5);
    }

    #[test]
    fn full_queue_marks_runtime_dirty_and_returns_the_command() {
        let (tx, mut rx) = rtrb::RingBuffer::new(1);
        let signals = Arc::new(EngineSignals::new());
        let mut sender = CommandSender {
            tx: Some(tx),
            signals: signals.clone(),
            closed: false,
        };
        assert!(sender.send(Cmd::Play(true)).is_ok());

        let command = sender.send(Cmd::SetMasterGain(0.4)).unwrap_err();
        assert!(matches!(command, Cmd::SetMasterGain(value) if value == 0.4));
        assert!(signals.runtime_dirty.load(Ordering::Acquire));
        assert!(matches!(rx.pop().unwrap(), Cmd::Play(true)));
    }

    #[test]
    fn latest_parameter_value_is_preserved_after_queue_recovers() {
        let (tx, mut rx) = rtrb::RingBuffer::new(1);
        let signals = Arc::new(EngineSignals::new());
        let mut sender = CommandSender {
            tx: Some(tx),
            signals: signals.clone(),
            closed: false,
        };
        assert!(sender.send(Cmd::Play(true)).is_ok());

        assert!(
            sender
                .send(Cmd::SetDeviceParameter(
                    TrackId(1),
                    DeviceId(2),
                    ParameterId(3),
                    ParameterValue::Float(0.2),
                ))
                .is_err()
        );
        rx.pop().unwrap();
        assert!(
            sender
                .send(Cmd::SetDeviceParameter(
                    TrackId(1),
                    DeviceId(2),
                    ParameterId(3),
                    ParameterValue::Float(0.9),
                ))
                .is_ok()
        );

        assert!(matches!(
            rx.pop().unwrap(),
            Cmd::SetDeviceParameter(TrackId(1), DeviceId(2), ParameterId(3), ParameterValue::Float(value))
                if value == 0.9
        ));
        assert!(signals.runtime_dirty.load(Ordering::Acquire));
    }

    #[test]
    fn successful_graph_install_clears_dirty_state() {
        let (tx, mut rx) = rtrb::RingBuffer::new(1);
        let signals = Arc::new(EngineSignals::new());
        signals.runtime_dirty.store(true, Ordering::Release);
        let mut sender = CommandSender {
            tx: Some(tx),
            signals: signals.clone(),
            closed: false,
        };

        assert!(
            sender
                .send(Cmd::InstallGraph(Box::new(empty_graph(spec()))))
                .is_ok()
        );

        assert!(!signals.runtime_dirty.load(Ordering::Acquire));
        assert!(matches!(rx.pop().unwrap(), Cmd::InstallGraph(_)));
    }

    #[test]
    fn dropped_note_off_sets_callback_panic_and_resets_synth_voice() {
        let spec = spec();
        let mut project = Project::new("test");
        let track = project.add_track("Instrument", TrackType::Instrument);
        let device = project.register_device(PolySynthDevice::new()).unwrap();
        project.add_device_to_track(track, device).unwrap();
        let mixer = Mixer::new(&[track], spec.sample_rate).unwrap();
        let graph = OfflineAudioGraph::new(&project, mixer, spec).unwrap();

        let (tx, rx) = rtrb::RingBuffer::new(1);
        let (retired_tx, _retired_rx) = rtrb::RingBuffer::new(1);
        let (scope_tx, _scope_rx) = create_scope_buffer();
        let signals = Arc::new(EngineSignals::new());
        let mut sender = CommandSender {
            tx: Some(tx),
            signals: signals.clone(),
            closed: false,
        };
        assert!(
            sender
                .send(Cmd::Midi(
                    track,
                    device,
                    MidiEvent::NoteOn {
                        note: 60,
                        velocity: 127,
                    },
                ))
                .is_ok()
        );
        assert!(
            sender
                .send(Cmd::Midi(track, device, MidiEvent::NoteOff { note: 60 }))
                .is_err()
        );
        assert!(signals.panic.load(Ordering::Acquire));

        let mut synth = Synth::new(
            rx,
            retired_tx,
            scope_tx,
            spec.channels,
            TransportClock::new(spec.sample_rate as f64, 120.0).unwrap(),
            Some(graph),
            signals,
        );
        synth.playing = true;
        synth.transport.start();
        let mut output = [0.0_f32; 128];
        synth.process_interleaved(&mut output);

        assert!(output.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn graph_replacement_retires_old_graph_for_control_thread_drop() {
        let spec = spec();
        let old_tag = Arc::new(AtomicU64::new(0));
        let new_tag = Arc::new(AtomicU64::new(0));
        let (mut command_tx, command_rx) = rtrb::RingBuffer::new(2);
        let (retired_tx, mut retired_rx) = rtrb::RingBuffer::new(1);
        let (scope_tx, _scope_rx) = create_scope_buffer();
        let signals = Arc::new(EngineSignals::new());
        let synth = Synth::new(
            command_rx,
            retired_tx,
            scope_tx,
            spec.channels,
            TransportClock::new(spec.sample_rate as f64, 120.0).unwrap(),
            Some(probe_graph(spec, old_tag.clone())),
            signals,
        );
        assert!(
            command_tx
                .push(Cmd::InstallGraph(Box::new(probe_graph(
                    spec,
                    new_tag.clone()
                ))))
                .is_ok()
        );

        let synth = callback_once(synth);

        assert_eq!(old_tag.load(Ordering::Acquire), 0);
        drop(retired_rx.pop().unwrap());
        assert_eq!(old_tag.load(Ordering::Acquire), current_thread_tag());
        assert_eq!(new_tag.load(Ordering::Acquire), 0);
        drop(synth);
    }

    #[test]
    fn full_retired_queue_keeps_pending_graph_until_control_thread_drains_it() {
        let spec = spec();
        let filler_tag = Arc::new(AtomicU64::new(0));
        let old_tag = Arc::new(AtomicU64::new(0));
        let new_tag = Arc::new(AtomicU64::new(0));
        let (mut command_tx, command_rx) = rtrb::RingBuffer::new(2);
        let (mut retired_tx, mut retired_rx) = rtrb::RingBuffer::new(1);
        assert!(
            retired_tx
                .push(Box::new(probe_graph(spec, filler_tag.clone())))
                .is_ok()
        );
        let (scope_tx, _scope_rx) = create_scope_buffer();
        let signals = Arc::new(EngineSignals::new());
        let mut synth = Synth::new(
            command_rx,
            retired_tx,
            scope_tx,
            spec.channels,
            TransportClock::new(spec.sample_rate as f64, 120.0).unwrap(),
            Some(probe_graph(spec, old_tag.clone())),
            signals,
        );
        assert!(
            command_tx
                .push(Cmd::InstallGraph(Box::new(probe_graph(
                    spec,
                    new_tag.clone()
                ))))
                .is_ok()
        );

        synth = callback_once(synth);
        assert!(synth.retired_pending.is_some());
        assert_eq!(old_tag.load(Ordering::Acquire), 0);

        drop(retired_rx.pop().unwrap());
        synth = callback_once(synth);
        assert!(synth.retired_pending.is_none());
        drop(retired_rx.pop().unwrap());
        assert_eq!(filler_tag.load(Ordering::Acquire), current_thread_tag());
        assert_eq!(old_tag.load(Ordering::Acquire), current_thread_tag());
        assert_eq!(new_tag.load(Ordering::Acquire), 0);
    }

    #[test]
    fn shutdown_detaches_active_and_queued_graphs_without_a_timer_tick() {
        let spec = spec();
        let active_tag = Arc::new(AtomicU64::new(0));
        let queued_tag = Arc::new(AtomicU64::new(0));
        let (mut command_tx, command_rx) = rtrb::RingBuffer::new(2);
        let (retired_tx, mut retired_rx) = rtrb::RingBuffer::new(2);
        let (scope_tx, _scope_rx) = create_scope_buffer();
        let signals = Arc::new(EngineSignals::new());
        let mut synth = Synth::new(
            command_rx,
            retired_tx,
            scope_tx,
            spec.channels,
            TransportClock::new(spec.sample_rate as f64, 120.0).unwrap(),
            Some(probe_graph(spec, active_tag.clone())),
            signals.clone(),
        );
        assert!(
            command_tx
                .push(Cmd::InstallGraph(Box::new(probe_graph(
                    spec,
                    queued_tag.clone()
                ))))
                .is_ok()
        );

        signals.shutdown_requested.store(true, Ordering::Release);
        synth = callback_once(synth);

        assert!(signals.shutdown_acknowledged.load(Ordering::Acquire));
        assert!(synth.graph.is_none());
        assert_eq!(active_tag.load(Ordering::Acquire), 0);
        assert_eq!(queued_tag.load(Ordering::Acquire), 0);
        drop(retired_rx.pop().unwrap());
        drop(retired_rx.pop().unwrap());
        assert_eq!(active_tag.load(Ordering::Acquire), current_thread_tag());
        assert_eq!(queued_tag.load(Ordering::Acquire), current_thread_tag());
    }

    #[test]
    fn shutdown_retries_pending_graph_handoff_and_is_idempotent() {
        let spec = spec();
        let filler_tag = Arc::new(AtomicU64::new(0));
        let old_tag = Arc::new(AtomicU64::new(0));
        let new_tag = Arc::new(AtomicU64::new(0));
        let (mut command_tx, command_rx) = rtrb::RingBuffer::new(2);
        let (mut retired_tx, mut retired_rx) = rtrb::RingBuffer::new(1);
        assert!(
            retired_tx
                .push(Box::new(probe_graph(spec, filler_tag.clone())))
                .is_ok()
        );
        let (scope_tx, _scope_rx) = create_scope_buffer();
        let signals = Arc::new(EngineSignals::new());
        let mut synth = Synth::new(
            command_rx,
            retired_tx,
            scope_tx,
            spec.channels,
            TransportClock::new(spec.sample_rate as f64, 120.0).unwrap(),
            Some(probe_graph(spec, old_tag.clone())),
            signals.clone(),
        );
        assert!(
            command_tx
                .push(Cmd::InstallGraph(Box::new(probe_graph(
                    spec,
                    new_tag.clone()
                ))))
                .is_ok()
        );
        synth = callback_once(synth);
        assert!(synth.retired_pending.is_some());

        signals.shutdown_requested.store(true, Ordering::Release);
        synth = callback_once(synth);
        assert!(!signals.shutdown_acknowledged.load(Ordering::Acquire));
        drop(retired_rx.pop().unwrap());
        for _ in 0..4 {
            synth = callback_once(synth);
            while let Ok(graph) = retired_rx.pop() {
                drop(graph);
            }
            if signals.shutdown_acknowledged.load(Ordering::Acquire) {
                break;
            }
        }
        assert!(signals.shutdown_acknowledged.load(Ordering::Acquire));
        assert_eq!(filler_tag.load(Ordering::Acquire), current_thread_tag());
        assert_eq!(old_tag.load(Ordering::Acquire), current_thread_tag());
        assert_eq!(new_tag.load(Ordering::Acquire), current_thread_tag());

        let (tx, rx) = rtrb::RingBuffer::new(1);
        let mut sender = CommandSender {
            tx: Some(tx),
            signals: signals.clone(),
            closed: false,
        };
        let mut control_retired = rtrb::RingBuffer::new(1).1;
        assert!(detach_graphs_on_control_thread(
            &mut sender,
            &signals,
            &mut control_retired
        ));
        assert!(sender.send(Cmd::Play(true)).is_err());
        assert!(detach_graphs_on_control_thread(
            &mut sender,
            &signals,
            &mut control_retired
        ));
        assert!(rx.is_empty());
    }

    #[test]
    fn callback_watch_stops_retrying_when_callback_is_stalled() {
        let mut watch = CallbackWatch::default();
        assert!(watch.is_responsive(1, false));
        assert!(watch.is_responsive(1, false));
        assert!(watch.is_responsive(1, false));
        assert!(!watch.is_responsive(1, false));
        assert!(watch.is_responsive(2, false));
        assert!(!watch.is_responsive(2, true));
    }

    #[test]
    fn commands_are_rejected_until_running_and_after_failure() {
        let (tx, mut rx) = rtrb::RingBuffer::new(1);
        let signals = Arc::new(EngineSignals::new());
        signals
            .state
            .store(EngineState::Starting as u8, Ordering::Release);
        let mut sender = CommandSender {
            tx: Some(tx),
            signals: signals.clone(),
            closed: false,
        };

        assert!(sender.send(Cmd::Play(true)).is_err());
        assert!(rx.is_empty());
        signals
            .state
            .store(EngineState::Running as u8, Ordering::Release);
        assert!(sender.send(Cmd::Play(true)).is_ok());
        assert!(rx.pop().is_ok());
        signals
            .state
            .store(EngineState::Failed as u8, Ordering::Release);
        assert!(sender.send(Cmd::Stop).is_err());
        assert!(rx.is_empty());
    }

    #[test]
    fn unavailable_engine_rejects_commands_and_shutdown_is_idempotent() {
        let mut engine = Engine::unavailable("mock stream open failure".into());
        assert_eq!(engine.state(), EngineState::Failed);
        assert_eq!(engine.error_message(), Some("mock stream open failure"));
        assert!(engine.send(Cmd::Play(true)).is_err());

        assert!(engine.shutdown().is_ok());
        assert_eq!(engine.state(), EngineState::Stopped);
        assert!(engine.shutdown().is_ok());
    }

    #[test]
    fn runtime_backend_failure_is_visible_to_control_thread() {
        let engine = Engine::unavailable("mock startup".into());
        engine.mark_runtime_failed();
        assert_eq!(engine.state(), EngineState::Failed);
        assert_eq!(engine.error_message(), Some("mock startup"));
    }
}
