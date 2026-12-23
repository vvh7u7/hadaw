use crate::dsp::oscillator::{Oscillator, Waveform};

use super::{
    AudioProcessor, Device, DeviceInfo, DeviceKind, ParameterId, ParameterInfo, ParameterKind,
    ParameterValue, ProcessContext, ProcessSpec,
};

pub const FREQUENCY_PARAMETER: ParameterId = ParameterId(1);
pub const AMPLITUDE_PARAMETER: ParameterId = ParameterId(2);
pub const WAVEFORM_PARAMETER: ParameterId = ParameterId(3);

/// Built-in oscillator instrument.
#[derive(Clone)]
pub struct OscillatorDevice {
    info: DeviceInfo,
    oscillator: Oscillator,
    parameters: Vec<ParameterInfo>,
}

impl OscillatorDevice {
    /// Creates a new oscillator device.
    pub fn new() -> Self {
        let sample_rate = 48_000.0;

        let parameters = vec![
            ParameterInfo::new(
                FREQUENCY_PARAMETER,
                "Frequency",
                ParameterKind::Float {
                    min: 20.0,
                    max: 20_000.0,
                    default: 440.0,
                    unit: Some("Hz".into()),
                },
            ),
            ParameterInfo::new(
                AMPLITUDE_PARAMETER,
                "Amplitude",
                ParameterKind::Float {
                    min: 0.0,
                    max: 1.0,
                    default: 0.2,
                    unit: None,
                },
            ),
            ParameterInfo::new(
                WAVEFORM_PARAMETER,
                "Waveform",
                ParameterKind::Choice {
                    options: vec![
                        "Sine".into(),
                        "Square".into(),
                        "Saw".into(),
                        "Triangle".into(),
                    ],
                    default: 0,
                },
            ),
        ];

        Self {
            info: DeviceInfo::new("Oscillator", "HaDAW", DeviceKind::Instrument),
            oscillator: Oscillator::new(sample_rate),
            parameters,
        }
    }

    pub fn set_frequency(&mut self, frequency: f32) {
        self.oscillator.set_frequency(frequency);
    }

    pub fn set_amplitude(&mut self, amplitude: f32) {
        self.oscillator.set_amplitude(amplitude);
    }

    pub fn set_waveform(&mut self, waveform: Waveform) {
        self.oscillator.set_waveform(waveform);
    }
}

impl Device for OscillatorDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn parameters(&self) -> &[ParameterInfo] {
        &self.parameters
    }

    fn get_parameter(&self, id: ParameterId) -> Option<ParameterValue> {
        match id {
            FREQUENCY_PARAMETER => Some(ParameterValue::Float(self.oscillator.frequency())),

            AMPLITUDE_PARAMETER => Some(ParameterValue::Float(self.oscillator.amplitude())),

            WAVEFORM_PARAMETER => {
                let index = match self.oscillator.waveform() {
                    Waveform::Sine => 0,
                    Waveform::Square => 1,
                    Waveform::Saw => 2,
                    Waveform::Triangle => 3,
                };

                Some(ParameterValue::Choice(index))
            }

            _ => None,
        }
    }

    fn set_parameter(
        &mut self,
        id: ParameterId,
        value: ParameterValue,
    ) -> Result<(), &'static str> {
        let parameter = self
            .parameters
            .iter()
            .find(|parameter| parameter.id == id)
            .ok_or("Unknown parameter")?;

        parameter.validate_value(&value)?;

        match (id, value) {
            (FREQUENCY_PARAMETER, ParameterValue::Float(value)) => {
                self.set_frequency(value);
            }

            (AMPLITUDE_PARAMETER, ParameterValue::Float(value)) => {
                self.set_amplitude(value);
            }

            (WAVEFORM_PARAMETER, ParameterValue::Choice(index)) => {
                let waveform = match index {
                    0 => Waveform::Sine,
                    1 => Waveform::Square,
                    2 => Waveform::Saw,
                    3 => Waveform::Triangle,
                    _ => return Err("Invalid waveform"),
                };

                self.set_waveform(waveform);
            }

            _ => return Err("Parameter value type mismatch"),
        }

        Ok(())
    }

    fn clone_box(&self) -> Option<Box<dyn Device>> {
        Some(Box::new(self.clone()))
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

// Tests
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
        let mut buffer = [0.0_f32; 128];

        // Process enough samples for amplitude smoothing to finish.
        for _ in 0..8 {
            device.process(&mut buffer, &context);
        }

        // Square waveform produces either +1.0 or -1.0.
        // After smoothing, the absolute amplitude must be 0.7.
        assert!((buffer[127].abs() - 0.7).abs() < 0.0001);
    }
}
