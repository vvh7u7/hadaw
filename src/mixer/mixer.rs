use crate::dsp::smoothed_value::SmoothedValue;
use crate::tracks::TrackId;

use super::channel::MixerChannel;
use super::mix_state::TrackMixState;

const MASTER_GAIN_SMOOTHING_MS: f32 = 20.0;
const MAX_GAIN: f32 = 2.0;

/// Mixes multiple audio buffers into one output buffer.
#[derive(Clone)]
pub struct Mixer {
    channels: Vec<MixerChannel>,
    master_gain: SmoothedValue,
    sample_rate: f32,
}

impl Mixer {
    /// Creates a mixer with channels associated with project tracks.
    pub fn new(track_ids: &[TrackId], sample_rate: f32) -> Result<Self, &'static str> {
        for (index, track_id) in track_ids.iter().enumerate() {
            if track_ids[..index].contains(track_id) {
                return Err("Duplicate track ID");
            }
        }

        let mut channels = Vec::with_capacity(track_ids.len());

        for track_id in track_ids {
            channels.push(MixerChannel::new(*track_id, sample_rate)?);
        }

        Ok(Self {
            channels,
            master_gain: SmoothedValue::new(1.0, sample_rate, MASTER_GAIN_SMOOTHING_MS)?,
            sample_rate,
        })
    }

    /// Synchronizes mixer channels with the current project tracks.
    ///
    /// Existing channels keep their gain settings.
    /// New tracks receive default gain.
    /// Removed tracks lose their mixer channels.
    pub fn sync_tracks(&mut self, track_ids: &[TrackId]) -> Result<(), &'static str> {
        // Validate IDs before modifying the mixer.
        for (index, track_id) in track_ids.iter().enumerate() {
            if track_ids[..index].contains(track_id) {
                return Err("Duplicate track ID");
            }
        }

        let mut old_channels = std::mem::take(&mut self.channels);
        let mut new_channels = Vec::with_capacity(track_ids.len());

        for track_id in track_ids {
            if let Some(index) = old_channels
                .iter()
                .position(|channel| channel.track_id() == *track_id)
            {
                // Preserve the existing channel and its gain.
                new_channels.push(old_channels.swap_remove(index));
            } else {
                // Create a channel for a new track.
                new_channels.push(MixerChannel::new(*track_id, self.sample_rate)?);
            }
        }

        self.channels = new_channels;

        Ok(())
    }

    pub fn channel_for_track(&self, track_id: TrackId) -> Option<&MixerChannel> {
        self.channels
            .iter()
            .find(|channel| channel.track_id() == track_id)
    }

    pub fn channel_for_track_mut(&mut self, track_id: TrackId) -> Option<&mut MixerChannel> {
        self.channels
            .iter_mut()
            .find(|channel| channel.track_id() == track_id)
    }

    pub fn channel_count(&self) -> usize {
        self.channels.len()
    }

    pub fn channel(&self, index: usize) -> Option<&MixerChannel> {
        self.channels.get(index)
    }

    pub fn channel_mut(&mut self, index: usize) -> Option<&mut MixerChannel> {
        self.channels.get_mut(index)
    }

    pub fn set_master_gain(&mut self, gain: f32) -> Result<(), &'static str> {
        if !gain.is_finite() {
            return Err("Master gain must be finite");
        }

        self.master_gain.set_target(gain.clamp(0.0, MAX_GAIN))
    }

    pub fn master_gain(&self) -> f32 {
        self.master_gain.target()
    }

    pub fn is_master_gain_smoothing(&self) -> bool {
        self.master_gain.is_smoothing()
    }

    /// Sums input buffers into the output buffer.
    ///
    /// Every input must have the same length as the output.
    /// All buffers must use the same channel layout.
    pub fn process(&mut self, inputs: &[&[f32]], output: &mut [f32]) -> Result<(), &'static str> {
        if inputs.len() != self.channels.len() {
            return Err("Input count does not match mixer channel count");
        }

        if inputs.iter().any(|input| input.len() != output.len()) {
            return Err("Input and output buffer lengths must match");
        }

        output.fill(0.0);

        for (channel, input) in self.channels.iter_mut().zip(inputs) {
            for (output_sample, input_sample) in output.iter_mut().zip(input.iter()) {
                let gain = channel.next_gain();
                *output_sample += *input_sample * gain;
            }
        }

        for sample in output.iter_mut() {
            *sample *= self.master_gain.next_value();
        }

        Ok(())
    }

    /// Processes audio using the current mute and solo states.
    ///
    /// The states must match mixer channels in both count and order.
    pub fn process_with_states(
        &mut self,
        inputs: &[&[f32]],
        states: &[TrackMixState],
        output: &mut [f32],
    ) -> Result<(), &'static str> {
        self.process_with_states_iter(inputs.iter().copied(), states, output)
    }

    /// Processes a sized iterator of track buffers without requiring the
    /// caller to allocate a temporary `Vec<&[f32]>` for each audio block.
    pub fn process_with_states_iter<'a, I>(
        &mut self,
        inputs: I,
        states: &[TrackMixState],
        output: &mut [f32],
    ) -> Result<(), &'static str>
    where
        I: Iterator<Item = &'a [f32]> + Clone + ExactSizeIterator,
    {
        self.process_with_states_interleaved_iter(inputs, states, output, 1)
    }

    /// Interleaved variant that advances gain smoothers once per frame.
    pub fn process_with_states_interleaved_iter<'a, I>(
        &mut self,
        inputs: I,
        states: &[TrackMixState],
        output: &mut [f32],
        channels: usize,
    ) -> Result<(), &'static str>
    where
        I: Iterator<Item = &'a [f32]> + Clone + ExactSizeIterator,
    {
        if channels == 0 || output.len() % channels != 0 {
            return Err("Interleaved buffer length must be divisible by channel count");
        }
        if inputs.len() != self.channels.len() {
            return Err("Input count does not match mixer channel count");
        }

        if states.len() != self.channels.len() {
            return Err("Track state count does not match mixer channel count");
        }

        if inputs.clone().any(|input| input.len() != output.len()) {
            return Err("Input and output buffer lengths must match");
        }

        for (channel, state) in self.channels.iter().zip(states) {
            if channel.track_id() != state.track_id {
                return Err("Track state order does not match mixer channels");
            }
        }

        let has_solo = states.iter().any(|state| state.solo);

        output.fill(0.0);

        for ((channel, input), state) in self.channels.iter_mut().zip(inputs).zip(states) {
            let audible = !state.muted && (!has_solo || state.solo);

            for (output_frame, input_frame) in output
                .chunks_exact_mut(channels)
                .zip(input.chunks_exact(channels))
            {
                let gain = channel.next_gain();

                if audible {
                    for (output_sample, input_sample) in
                        output_frame.iter_mut().zip(input_frame.iter())
                    {
                        *output_sample += *input_sample * gain;
                    }
                }
            }
        }

        for frame in output.chunks_exact_mut(channels) {
            let gain = self.master_gain.next_value();
            for sample in frame {
                *sample *= gain;
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::devices::{AudioProcessor, OscillatorDevice, ProcessContext, ProcessSpec};

    #[test]
    fn mixer_starts_with_default_channels() {
        let mixer = Mixer::new(&[TrackId(1), TrackId(2)], 48_000.0).unwrap();

        assert_eq!(mixer.channel_count(), 2);
        assert_eq!(mixer.master_gain(), 1.0);
        assert_eq!(mixer.channel(0).unwrap().gain(), 1.0);
    }

    #[test]
    fn mixer_finds_channel_by_track_id() {
        let mixer = Mixer::new(&[TrackId(10), TrackId(20)], 48_000.0).unwrap();

        assert_eq!(
            mixer.channel_for_track(TrackId(20)).unwrap().track_id(),
            TrackId(20)
        );

        assert!(mixer.channel_for_track(TrackId(999)).is_none());
    }

    #[test]
    fn mixer_can_change_channel_gain_by_track_id() {
        let mut mixer = Mixer::new(&[TrackId(10), TrackId(20)], 48_000.0).unwrap();

        mixer
            .channel_for_track_mut(TrackId(20))
            .unwrap()
            .set_gain(0.5)
            .unwrap();

        assert_eq!(mixer.channel_for_track(TrackId(20)).unwrap().gain(), 0.5);
    }

    #[test]
    fn mixer_sums_input_buffers() {
        let mut mixer = Mixer::new(&[TrackId(1), TrackId(2)], 48_000.0).unwrap();

        let input_a = [0.2, 0.3, -0.2];
        let input_b = [0.1, 0.2, 0.4];
        let inputs: [&[f32]; 2] = [&input_a, &input_b];
        let mut output = [0.0; 3];

        mixer.process(&inputs, &mut output).unwrap();

        assert_eq!(output, [0.3, 0.5, 0.2]);
    }

    #[test]
    fn interleaved_smoothing_advances_once_per_frame() {
        let states = [TrackMixState::new(TrackId(1), false, false)];
        let mut mono = Mixer::new(&[TrackId(1)], 1000.0).unwrap();
        let mut stereo = Mixer::new(&[TrackId(1)], 1000.0).unwrap();
        mono.channel_for_track_mut(TrackId(1))
            .unwrap()
            .set_gain(0.0)
            .unwrap();
        stereo
            .channel_for_track_mut(TrackId(1))
            .unwrap()
            .set_gain(0.0)
            .unwrap();

        let mono_input = [1.0; 10];
        let stereo_input = [1.0; 20];
        let mut mono_out = [0.0; 10];
        let mut stereo_out = [0.0; 20];
        mono.process_with_states_iter([mono_input.as_slice()].into_iter(), &states, &mut mono_out)
            .unwrap();
        stereo
            .process_with_states_interleaved_iter(
                [stereo_input.as_slice()].into_iter(),
                &states,
                &mut stereo_out,
                2,
            )
            .unwrap();

        for (mono_frame, stereo_frame) in mono_out.iter().zip(stereo_out.chunks_exact(2)) {
            assert_eq!(*mono_frame, stereo_frame[0]);
            assert_eq!(stereo_frame[0], stereo_frame[1]);
        }
        assert!(stereo.channel(0).unwrap().is_gain_smoothing());
    }

    #[test]
    fn channel_gain_changes_smoothly() {
        let mut mixer = Mixer::new(&[TrackId(1)], 48_000.0).unwrap();

        mixer.channel_mut(0).unwrap().set_gain(0.5).unwrap();

        assert!(mixer.channel(0).unwrap().is_gain_smoothing());

        let input = [1.0; 480];
        let inputs: [&[f32]; 1] = [&input];
        let mut output = [0.0; 480];

        mixer.process(&inputs, &mut output).unwrap();

        assert!(output[479] < 1.0);
        assert!(output[479] > 0.5);
    }

    #[test]
    fn master_gain_changes_output() {
        let mut mixer = Mixer::new(&[TrackId(1)], 48_000.0).unwrap();

        mixer.set_master_gain(0.5).unwrap();

        let input = [1.0; 960];
        let inputs: [&[f32]; 1] = [&input];
        let mut output = [0.0; 960];

        mixer.process(&inputs, &mut output).unwrap();

        assert!((output[959] - 0.5).abs() < 0.0001);
        assert!(!mixer.is_master_gain_smoothing());
    }

    #[test]
    fn rejects_wrong_input_count() {
        let mut mixer = Mixer::new(&[TrackId(1), TrackId(2)], 48_000.0).unwrap();

        let input = [0.5; 4];
        let inputs: [&[f32]; 1] = [&input];
        let mut output = [0.0; 4];

        assert_eq!(
            mixer.process(&inputs, &mut output),
            Err("Input count does not match mixer channel count")
        );
    }

    #[test]
    fn rejects_mismatched_buffer_lengths() {
        let mut mixer = Mixer::new(&[TrackId(1)], 48_000.0).unwrap();

        let input = [0.5; 3];
        let inputs: [&[f32]; 1] = [&input];
        let mut output = [0.0; 4];

        assert_eq!(
            mixer.process(&inputs, &mut output),
            Err("Input and output buffer lengths must match")
        );
    }

    #[test]
    fn accepts_zero_channels() {
        let mixer = Mixer::new(&[], 48_000.0).unwrap();

        assert_eq!(mixer.channel_count(), 0);
    }

    #[test]
    fn rejects_duplicate_track_ids() {
        assert_eq!(
            Mixer::new(&[TrackId(1), TrackId(1)], 48_000.0).err(),
            Some("Duplicate track ID")
        );
    }

    #[test]
    fn mixer_combines_two_oscillator_devices() {
        let spec = ProcessSpec {
            sample_rate: 48_000.0,
            channels: 1,
            max_block_size: 128,
        };

        let context = ProcessContext::from_spec(&spec);

        let mut oscillator_a = OscillatorDevice::new();
        let mut oscillator_b = OscillatorDevice::new();

        oscillator_a.prepare(spec).unwrap();
        oscillator_b.prepare(spec).unwrap();

        oscillator_a.set_frequency(440.0);
        oscillator_b.set_frequency(440.0);
        oscillator_a.set_amplitude(0.2);
        oscillator_b.set_amplitude(0.3);

        let mut buffer_a = [0.0_f32; 128];
        let mut buffer_b = [0.0_f32; 128];

        oscillator_a.process(&mut buffer_a, &context);
        oscillator_b.process(&mut buffer_b, &context);

        let mut mixer = Mixer::new(&[TrackId(1), TrackId(2)], spec.sample_rate).unwrap();

        let inputs: [&[f32]; 2] = [&buffer_a, &buffer_b];
        let mut output = [0.0_f32; 128];

        mixer.process(&inputs, &mut output).unwrap();

        for index in 0..128 {
            let expected = buffer_a[index] + buffer_b[index];

            assert!(
                (output[index] - expected).abs() < 0.0001,
                "Mismatch at sample {index}: expected {expected}, got {}",
                output[index]
            );
        }

        assert!(output.iter().any(|sample| sample.abs() > 0.01));
    }

    #[test]
    fn sync_tracks_adds_new_channels() {
        let mut mixer = Mixer::new(&[TrackId(1)], 48_000.0).unwrap();

        mixer.sync_tracks(&[TrackId(1), TrackId(2)]).unwrap();

        assert_eq!(mixer.channel_count(), 2);
        assert!(mixer.channel_for_track(TrackId(2)).is_some());
    }

    #[test]
    fn sync_tracks_removes_deleted_channels() {
        let mut mixer = Mixer::new(&[TrackId(1), TrackId(2)], 48_000.0).unwrap();

        mixer.sync_tracks(&[TrackId(1)]).unwrap();

        assert_eq!(mixer.channel_count(), 1);
        assert!(mixer.channel_for_track(TrackId(1)).is_some());
        assert!(mixer.channel_for_track(TrackId(2)).is_none());
    }

    #[test]
    fn sync_tracks_preserves_existing_gain() {
        let mut mixer = Mixer::new(&[TrackId(1), TrackId(2)], 48_000.0).unwrap();

        mixer
            .channel_for_track_mut(TrackId(2))
            .unwrap()
            .set_gain(0.5)
            .unwrap();

        mixer.sync_tracks(&[TrackId(2), TrackId(3)]).unwrap();

        assert_eq!(mixer.channel_count(), 2);
        assert_eq!(mixer.channel(0).unwrap().track_id(), TrackId(2));
        assert_eq!(mixer.channel(0).unwrap().gain(), 0.5);
        assert_eq!(mixer.channel(1).unwrap().track_id(), TrackId(3));
        assert_eq!(mixer.channel(1).unwrap().gain(), 1.0);
    }

    #[test]
    fn sync_tracks_rejects_duplicate_ids_without_changing_channels() {
        let mut mixer = Mixer::new(&[TrackId(1), TrackId(2)], 48_000.0).unwrap();

        let result = mixer.sync_tracks(&[TrackId(1), TrackId(1)]);

        assert_eq!(result, Err("Duplicate track ID"));
        assert_eq!(mixer.channel_count(), 2);
        assert!(mixer.channel_for_track(TrackId(1)).is_some());
        assert!(mixer.channel_for_track(TrackId(2)).is_some());
    }

    #[test]
    fn sync_tracks_allows_empty_project() {
        let mut mixer = Mixer::new(&[TrackId(1)], 48_000.0).unwrap();

        mixer.sync_tracks(&[]).unwrap();

        assert_eq!(mixer.channel_count(), 0);
    }

    #[test]
    fn muted_track_does_not_contribute_to_output() {
        let mut mixer = Mixer::new(&[TrackId(1), TrackId(2)], 48_000.0).unwrap();

        let input_a = [0.5; 4];
        let input_b = [0.3; 4];
        let inputs: [&[f32]; 2] = [&input_a, &input_b];

        let states = [
            TrackMixState::new(TrackId(1), true, false),
            TrackMixState::new(TrackId(2), false, false),
        ];

        let mut output = [0.0; 4];

        mixer
            .process_with_states(&inputs, &states, &mut output)
            .unwrap();

        assert_eq!(output, [0.3; 4]);
    }

    #[test]
    fn solo_track_silences_non_solo_tracks() {
        let mut mixer = Mixer::new(&[TrackId(1), TrackId(2)], 48_000.0).unwrap();

        let input_a = [0.5; 4];
        let input_b = [0.3; 4];
        let inputs: [&[f32]; 2] = [&input_a, &input_b];

        let states = [
            TrackMixState::new(TrackId(1), false, true),
            TrackMixState::new(TrackId(2), false, false),
        ];

        let mut output = [0.0; 4];

        mixer
            .process_with_states(&inputs, &states, &mut output)
            .unwrap();

        assert_eq!(output, [0.5; 4]);
    }

    #[test]
    fn muted_solo_track_remains_silent() {
        let mut mixer = Mixer::new(&[TrackId(1), TrackId(2)], 48_000.0).unwrap();

        let input_a = [0.5; 4];
        let input_b = [0.3; 4];
        let inputs: [&[f32]; 2] = [&input_a, &input_b];

        let states = [
            TrackMixState::new(TrackId(1), true, true),
            TrackMixState::new(TrackId(2), false, false),
        ];

        let mut output = [0.0; 4];

        mixer
            .process_with_states(&inputs, &states, &mut output)
            .unwrap();

        assert_eq!(output, [0.0; 4]);
    }

    #[test]
    fn rejects_track_states_in_wrong_order() {
        let mut mixer = Mixer::new(&[TrackId(1), TrackId(2)], 48_000.0).unwrap();

        let input = [0.5; 4];
        let inputs: [&[f32]; 2] = [&input, &input];

        let states = [
            TrackMixState::new(TrackId(2), false, false),
            TrackMixState::new(TrackId(1), false, false),
        ];

        let mut output = [0.0; 4];

        assert_eq!(
            mixer.process_with_states(&inputs, &states, &mut output),
            Err("Track state order does not match mixer channels")
        );
    }
}
