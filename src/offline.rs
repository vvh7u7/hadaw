//! Preallocated offline block graph. Device snapshots, buffers, and DSP
//! preparation are completed by `new`, before `process_block` is called.

use crate::core::Project;
use crate::devices::{
    Device, DeviceId, DeviceKind, MidiEvent, ParameterId, ParameterValue, ProcessContext,
    ProcessSpec,
};
use crate::mixer::{Mixer, TrackMixState};
use crate::tracks::TrackId;

struct TrackRuntime {
    devices: Vec<DeviceRuntime>,
    buffer: Vec<f32>,
    source_buffer: Vec<f32>,
}

struct DeviceRuntime {
    id: DeviceId,
    device: Box<dyn Device>,
    kind: DeviceKind,
}

/// A preallocated, offline graph for processing a fixed-size audio block.
///
/// It owns runtime copies of the project devices. Project and registry are
/// only read while building the graph and are absent from `process_block`.
pub struct OfflineAudioGraph {
    tracks: Vec<TrackRuntime>,
    states: Vec<TrackMixState>,
    mixer: Mixer,
    context: ProcessContext,
    block_samples: usize,
    channels: usize,
    output: Vec<f32>,
}

impl OfflineAudioGraph {
    /// Builds and prepares the runtime graph from a project and an existing
    /// mixer. The block size is fixed for this graph's lifetime.
    pub fn new(project: &Project, mixer: Mixer, spec: ProcessSpec) -> Result<Self, &'static str> {
        spec.validate()?;
        let block_samples = spec
            .max_block_size
            .checked_mul(spec.channels)
            .ok_or("Audio block size overflow")?;

        let track_specs: Vec<_> = project
            .tracks()
            .iter()
            .map(|track| (track.id, track.devices.clone(), track.muted, track.solo))
            .collect();

        if mixer.channel_count() != track_specs.len() {
            return Err("Mixer channel count does not match project tracks");
        }

        let context = ProcessContext::from_spec(&spec);
        let mut tracks = Vec::with_capacity(track_specs.len());
        let mut states = Vec::with_capacity(track_specs.len());

        for (track_id, device_ids, muted, solo) in track_specs {
            let mut devices = Vec::with_capacity(device_ids.len());

            for device_id in device_ids {
                let source_device = project
                    .get_device(device_id)
                    .ok_or("Track references a missing device")?;
                let mut device = source_device
                    .clone_box()
                    .ok_or("Device does not support runtime snapshots")?;
                device.prepare(spec)?;
                let kind = device.info().kind;
                devices.push(DeviceRuntime {
                    id: device_id,
                    device,
                    kind,
                });
            }

            let mixer_channel = mixer
                .channel(tracks.len())
                .ok_or("Mixer channel does not match project tracks")?;
            if mixer_channel.track_id() != track_id {
                return Err("Mixer track order does not match project tracks");
            }

            tracks.push(TrackRuntime {
                devices,
                buffer: vec![0.0; block_samples],
                source_buffer: vec![0.0; block_samples],
            });
            states.push(TrackMixState::new(track_id, muted, solo));
        }

        Ok(Self {
            tracks,
            states,
            mixer,
            context,
            block_samples,
            channels: spec.channels,
            output: vec![0.0; block_samples],
        })
    }

    /// Processes exactly one configured block into the caller's output.
    /// Incorrect output sizes return an error without panicking.
    pub fn process_block(&mut self, output: &mut [f32]) -> Result<(), &'static str> {
        if output.len() > self.block_samples || output.len() % self.channels != 0 {
            return Err("Output buffer length does not match configured block size");
        }
        if output.is_empty() {
            return Ok(());
        }
        let active_samples = output.len();

        let context = self.context;
        let Self {
            tracks,
            states,
            mixer,
            output: master_storage,
            ..
        } = self;

        for track in tracks.iter_mut() {
            let bus = &mut track.buffer[..active_samples];
            bus.fill(0.0);
            for runtime in track.devices.iter_mut() {
                // Every source gets a clean scratch buffer, then contributes
                // additively to the track bus. Effects process that bus.
                if runtime.kind == DeviceKind::Instrument {
                    let source = &mut track.source_buffer[..active_samples];
                    source.fill(0.0);
                    runtime.device.process(source, &context);
                    for (bus, source) in bus.iter_mut().zip(source) {
                        *bus += *source;
                    }
                } else {
                    runtime.device.process(bus, &context);
                }
            }
        }

        let master = &mut master_storage[..active_samples];
        let inputs = tracks.iter().map(|track| &track.buffer[..active_samples]);
        mixer.process_with_states_interleaved_iter(inputs, states, master, self.channels)?;
        output.copy_from_slice(master);

        Ok(())
    }

    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }

    pub fn max_block_samples(&self) -> usize {
        self.block_samples
    }

    pub fn process_spec_channels(&self) -> usize {
        self.channels
    }

    pub fn set_track_gain(&mut self, track_id: TrackId, gain: f32) -> Result<(), &'static str> {
        self.mixer
            .channel_for_track_mut(track_id)
            .ok_or("Track does not exist in audio graph")?
            .set_gain(gain)
    }

    pub fn set_track_mix_state(
        &mut self,
        track_id: TrackId,
        muted: bool,
        solo: bool,
    ) -> Result<(), &'static str> {
        let state = self
            .states
            .iter_mut()
            .find(|state| state.track_id == track_id)
            .ok_or("Track does not exist in audio graph")?;
        state.muted = muted;
        state.solo = solo;
        Ok(())
    }

    pub fn set_device_parameter(
        &mut self,
        track_id: TrackId,
        device_id: DeviceId,
        parameter_id: ParameterId,
        value: ParameterValue,
    ) -> Result<(), &'static str> {
        let track = self
            .tracks
            .iter_mut()
            .zip(self.states.iter())
            .find(|(track, state)| {
                state.track_id == track_id
                    && track.devices.iter().any(|runtime| runtime.id == device_id)
            })
            .map(|(track, _)| track)
            .ok_or("Device does not exist in audio graph")?;
        let runtime = track
            .devices
            .iter_mut()
            .find(|runtime| runtime.id == device_id)
            .ok_or("Device does not exist in audio graph")?;
        runtime.device.set_parameter(parameter_id, value)
    }

    pub fn set_master_gain(&mut self, gain: f32) -> Result<(), &'static str> {
        self.mixer.set_master_gain(gain)
    }

    pub fn handle_midi(
        &mut self,
        track_id: TrackId,
        device_id: DeviceId,
        event: MidiEvent,
    ) -> Result<bool, &'static str> {
        let track = self
            .tracks
            .iter_mut()
            .zip(self.states.iter())
            .find(|(track, state)| {
                state.track_id == track_id
                    && track.devices.iter().any(|runtime| runtime.id == device_id)
            })
            .map(|(track, _)| track)
            .ok_or("Device does not exist in audio graph")?;
        let runtime = track
            .devices
            .iter_mut()
            .find(|runtime| runtime.id == device_id)
            .ok_or("Device does not exist in audio graph")?;
        Ok(runtime.device.handle_midi(event))
    }

    /// Clears runtime processor state when transport is stopped.
    pub fn reset_devices(&mut self) {
        for track in &mut self.tracks {
            for runtime in &mut track.devices {
                runtime.device.reset();
            }
        }
    }
}

#[cfg(test)]
#[allow(unused_mut)]
mod tests {
    use super::*;
    use crate::devices::{
        AudioProcessor, DeviceInfo, OscillatorDevice, ParameterId, ParameterInfo, ParameterValue,
    };
    use crate::mixer::Mixer;
    use crate::tracks::{TrackId, TrackType};

    const SPEC: ProcessSpec = ProcessSpec {
        sample_rate: 48_000.0,
        channels: 1,
        max_block_size: 4,
    };

    fn project_with_instruments(count: usize) -> (Project, Mixer, Vec<TrackId>) {
        let mut project = Project::new("offline test");
        let mut ids = Vec::with_capacity(count);
        for index in 0..count {
            let id = project.add_track(format!("Track {index}"), TrackType::Instrument);
            let device = project.register_device(OscillatorDevice::new()).unwrap();
            project.add_device_to_track(id, device).unwrap();
            ids.push(id);
        }
        let mixer = Mixer::new(&ids, SPEC.sample_rate).unwrap();
        (project, mixer, ids)
    }

    #[derive(Clone, Copy)]
    enum Operation {
        Add(f32),
        Multiply(f32),
    }

    #[derive(Clone)]
    struct TestEffect {
        info: DeviceInfo,
        operation: Operation,
    }

    impl TestEffect {
        fn new(operation: Operation) -> Self {
            Self {
                info: DeviceInfo::new("Test effect", "tests", DeviceKind::Effect),
                operation,
            }
        }
    }

    impl AudioProcessor for TestEffect {
        fn prepare(&mut self, spec: ProcessSpec) -> Result<(), &'static str> {
            spec.validate()
        }

        fn process(&mut self, buffer: &mut [f32], _context: &ProcessContext) {
            for sample in buffer {
                *sample = match self.operation {
                    Operation::Add(value) => *sample + value,
                    Operation::Multiply(value) => *sample * value,
                };
            }
        }

        fn reset(&mut self) {}
    }

    impl Device for TestEffect {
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
            Err("Test effect has no parameters")
        }

        fn clone_box(&self) -> Option<Box<dyn Device>> {
            Some(Box::new(self.clone()))
        }
    }

    fn add_effect(project: &mut Project, track: TrackId, effect: TestEffect) {
        let id = project.register_device(effect).unwrap();
        project.add_device_to_track(track, id).unwrap();
    }

    #[test]
    fn one_instrument_track_generates_signal() {
        let (mut project, mut mixer, _) = project_with_instruments(1);
        let mut graph = OfflineAudioGraph::new(&project, mixer, SPEC).unwrap();
        let mut output = [0.0; 4];

        graph.process_block(&mut output).unwrap();

        assert!(output.iter().any(|sample| sample.abs() > 0.01));
    }

    #[test]
    fn two_tracks_are_summed() {
        let (mut project_one, mut mixer_one, _) = project_with_instruments(1);
        let (mut project_two, mut mixer_two, _) = project_with_instruments(2);
        let mut one = OfflineAudioGraph::new(&project_one, mixer_one, SPEC).unwrap();
        let mut two = OfflineAudioGraph::new(&project_two, mixer_two, SPEC).unwrap();
        let mut output_one = [0.0; 4];
        let mut output_two = [0.0; 4];

        one.process_block(&mut output_one).unwrap();
        two.process_block(&mut output_two).unwrap();

        for (single, doubled) in output_one.into_iter().zip(output_two) {
            assert!((doubled - single * 2.0).abs() < 1e-5);
        }
    }

    #[test]
    fn two_instruments_on_one_track_are_summed() {
        let (mut project, mut mixer, ids) = project_with_instruments(1);
        let second = project.register_device(OscillatorDevice::new()).unwrap();
        project.add_device_to_track(ids[0], second).unwrap();
        let mut graph = OfflineAudioGraph::new(&project, mixer, SPEC).unwrap();
        let mut output = [0.0; 4];
        graph.process_block(&mut output).unwrap();

        assert!(output[2] > 0.0);
        assert!(output[2] > 0.04);
    }

    #[test]
    fn stereo_instrument_writes_both_channels() {
        let spec = ProcessSpec {
            channels: 2,
            ..SPEC
        };
        let mut project = Project::new("stereo");
        let id = project.add_track("Instrument", TrackType::Instrument);
        let device = project.register_device(OscillatorDevice::new()).unwrap();
        project.add_device_to_track(id, device).unwrap();
        let mixer = Mixer::new(&[id], spec.sample_rate).unwrap();
        let mut graph = OfflineAudioGraph::new(&project, mixer, spec).unwrap();
        let mut output = [0.0; 8];
        graph.process_block(&mut output).unwrap();

        for frame in output.chunks_exact(2) {
            assert_eq!(frame[0], frame[1]);
        }
    }

    #[test]
    fn track_gain_changes_output() {
        let (mut project, mut mixer, ids) = project_with_instruments(1);
        mixer
            .channel_for_track_mut(ids[0])
            .unwrap()
            .set_gain(0.5)
            .unwrap();
        let mut graph = OfflineAudioGraph::new(&project, mixer, SPEC).unwrap();
        let mut output = [0.0; 4];
        graph.process_block(&mut output).unwrap();

        let (reference_project, reference_mixer, _) = project_with_instruments(1);
        let mut reference =
            OfflineAudioGraph::new(&reference_project, reference_mixer, SPEC).unwrap();
        let mut reference_output = [0.0; 4];
        reference.process_block(&mut reference_output).unwrap();
        assert!(output[2] > 0.0 && output[2] < reference_output[2]);
    }

    #[test]
    fn master_gain_changes_output() {
        let (mut project, mut mixer, _) = project_with_instruments(1);
        mixer.set_master_gain(0.5).unwrap();
        let mut graph = OfflineAudioGraph::new(&project, mixer, SPEC).unwrap();
        let mut output = [0.0; 4];
        graph.process_block(&mut output).unwrap();

        let (reference_project, reference_mixer, _) = project_with_instruments(1);
        let mut reference =
            OfflineAudioGraph::new(&reference_project, reference_mixer, SPEC).unwrap();
        let mut reference_output = [0.0; 4];
        reference.process_block(&mut reference_output).unwrap();
        assert!(output[2] > 0.0 && output[2] < reference_output[2]);
    }

    #[test]
    fn mute_excludes_track_from_mix() {
        let (mut project, mut mixer, ids) = project_with_instruments(2);
        project.get_track_mut(ids[0]).unwrap().muted = true;
        let mut graph = OfflineAudioGraph::new(&project, mixer, SPEC).unwrap();
        let mut output = [0.0; 4];
        graph.process_block(&mut output).unwrap();

        let (one_project, one_mixer, _) = project_with_instruments(1);
        let mut one_graph = OfflineAudioGraph::new(&one_project, one_mixer, SPEC).unwrap();
        let mut one_output = [0.0; 4];
        one_graph.process_block(&mut one_output).unwrap();
        assert_eq!(output, one_output);
    }

    #[test]
    fn solo_excludes_other_tracks() {
        let (mut project, mut mixer, ids) = project_with_instruments(2);
        project.get_track_mut(ids[0]).unwrap().solo = true;
        let mut solo_graph = OfflineAudioGraph::new(&project, mixer, SPEC).unwrap();
        let mut solo_output = [0.0; 4];
        solo_graph.process_block(&mut solo_output).unwrap();
        drop(solo_graph);

        // Compare with a one-track graph at the same state and output level.
        let (one_project, one_mixer, _) = project_with_instruments(1);
        let mut one_graph = OfflineAudioGraph::new(&one_project, one_mixer, SPEC).unwrap();
        let mut one_output = [0.0; 4];
        one_graph.process_block(&mut one_output).unwrap();
        assert_eq!(solo_output, one_output);
    }

    #[test]
    fn device_order_is_preserved() {
        let (mut project, mut mixer, ids) = project_with_instruments(1);
        add_effect(&mut project, ids[0], TestEffect::new(Operation::Add(1.0)));
        add_effect(
            &mut project,
            ids[0],
            TestEffect::new(Operation::Multiply(2.0)),
        );
        let mut graph = OfflineAudioGraph::new(&project, mixer, SPEC).unwrap();
        let mut output = [0.0; 4];
        graph.process_block(&mut output).unwrap();

        // First oscillator sample is zero: (0 + 1) * 2 == 2.
        assert!((output[0] - 2.0).abs() < 1e-5);
    }

    #[test]
    fn consecutive_blocks_continue_processing() {
        let (mut project, mut mixer, _) = project_with_instruments(1);
        let mut graph = OfflineAudioGraph::new(&project, mixer, SPEC).unwrap();
        let mut first = [0.0; 4];
        let mut second = [0.0; 4];
        graph.process_block(&mut first).unwrap();
        graph.process_block(&mut second).unwrap();

        assert_ne!(first, second);
        assert!(second.iter().any(|sample| sample.abs() > 0.01));
    }

    #[test]
    fn wrong_block_size_returns_error_without_panicking() {
        let (mut project, mut mixer, _) = project_with_instruments(1);
        let mut graph = OfflineAudioGraph::new(&project, mixer, SPEC).unwrap();

        let mut output = [0.0; 5];
        assert!(graph.process_block(&mut output).is_err());
    }

    #[test]
    fn zero_tracks_produce_silence() {
        let mut project = Project::new("empty");
        let mut mixer = Mixer::new(&[], SPEC.sample_rate).unwrap();
        let mut graph = OfflineAudioGraph::new(&project, mixer, SPEC).unwrap();
        let mut output = [1.0; 4];

        assert_eq!(graph.track_count(), 0);
        graph.process_block(&mut output).unwrap();
        assert_eq!(output, [0.0; 4]);
    }
}
