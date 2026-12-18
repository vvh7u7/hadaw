use crate::dsp::oscillator::{Oscillator, Waveform};

use super::{AudioProcessor, Device, DeviceInfo, DeviceKind, ProcessContext, ProcessSpec};

/// Built-in oscillator instrument.
pub struct OscillatorDevice {
    info: DeviceInfo,
    oscillator: Oscillator,
}

impl OscillatorDevice {
    /// Creates a new oscillator device.
    pub fn new() -> Self {
        let sample_rate = 48_000.0;

        Self {
            info: DeviceInfo::new("Oscillator", "HaDAW", DeviceKind::Instrument),
            oscillator: Oscillator::new(sample_rate),
        }
    }

    /// Changes the oscillator frequency.
    pub fn set_frequency(&mut self, frequency: f32) {
        self.oscillator.set_frequency(frequency);
    }

    /// Changes the oscillator amplitude.
    pub fn set_amplitude(&mut self, amplitude: f32) {
        self.oscillator.set_amplitude(amplitude);
    }

    /// Changes the oscillator waveform.
    pub fn set_waveform(&mut self, waveform: Waveform) {
        self.oscillator.set_waveform(waveform);
    }
}

impl Default for OscillatorDevice {
    fn default() -> Self {
        Self::new()
    }
}

impl Device for OscillatorDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
}

impl AudioProcessor for OscillatorDevice {
    fn prepare(&mut self, spec: ProcessSpec) -> Result<(), &'static str> {
        spec.validate()?;

        self.oscillator.set_sample_rate(spec.sample_rate);

        Ok(())
    }

    fn process(&mut self, buffer: &mut [f32], context: &ProcessContext) {
        if context.channels == 0 {
            return;
        }

        // Generate one sample per frame and copy it to every channel.
        for frame in buffer.chunks_mut(context.channels) {
            let sample = self.oscillator.next_sample();

            for channel in frame {
                *channel = sample;
            }
        }
    }

    fn reset(&mut self) {
        self.oscillator.reset_phase();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oscillator_device_has_correct_metadata() {
        let device = OscillatorDevice::new();

        assert_eq!(device.info().name, "Oscillator");
        assert_eq!(device.info().manufacturer, "HaDAW");
        assert_eq!(device.info().kind, DeviceKind::Instrument);
    }

    #[test]
    fn oscillator_device_accepts_valid_configuration() {
        let mut device = OscillatorDevice::new();

        let spec = ProcessSpec {
            sample_rate: 44_100.0,
            channels: 2,
            max_block_size: 512,
        };

        assert!(device.prepare(spec).is_ok());
    }

    #[test]
    fn oscillator_device_rejects_invalid_configuration() {
        let mut device = OscillatorDevice::new();

        let spec = ProcessSpec {
            sample_rate: 0.0,
            channels: 2,
            max_block_size: 512,
        };

        assert!(device.prepare(spec).is_err());
    }

    #[test]
    fn oscillator_device_generates_stereo_audio() {
        let mut device = OscillatorDevice::new();

        let spec = ProcessSpec {
            sample_rate: 48_000.0,
            channels: 2,
            max_block_size: 128,
        };

        device.prepare(spec).unwrap();
        device.set_amplitude(1.0);

        let context = ProcessContext::from_spec(&spec);
        let mut buffer = [0.0_f32; 128];

        device.process(&mut buffer, &context);

        assert!(buffer.iter().all(|sample| sample.is_finite()));

        for frame in buffer.chunks_exact(2) {
            assert_eq!(frame[0], frame[1]);
        }

        assert!(buffer.iter().any(|sample| *sample != 0.0));
    }

    #[test]
    fn reset_preserves_device_parameters() {
        let mut device = OscillatorDevice::new();

        let spec = ProcessSpec {
            sample_rate: 48_000.0,
            channels: 1,
            max_block_size: 128,
        };

        device.prepare(spec).unwrap();

        device.set_amplitude(0.7);
        device.set_frequency(880.0);
        device.set_waveform(Waveform::Square);

        device.reset();

        let context = ProcessContext::from_spec(&spec);
        let mut buffer = [0.0_f32; 1];

        device.process(&mut buffer, &context);

        // Square waveform starts at +1.0, multiplied by amplitude.
        assert!((buffer[0] - 0.7).abs() < 0.0001);
    }
}
