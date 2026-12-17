use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waveform {
    Sine,
    Square,
    Saw,
    Triangle,
}

pub struct Oscillator {
    frequency: f32,
    sample_rate: f32,
    phase: f32,
    waveform: Waveform,
    amplitude: f32,
}

impl Oscillator {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            frequency: 440.0,
            sample_rate,
            phase: 0.0,
            waveform: Waveform::Sine,
            amplitude: 0.2,
        }
    }

    pub fn set_frequency(&mut self, frequency: f32) {
        self.frequency = frequency.clamp(20.0, self.sample_rate * 0.5);
    }

    pub fn set_amplitude(&mut self, amplitude: f32) {
        self.amplitude = amplitude.clamp(0.0, 1.0);
    }

    pub fn set_waveform(&mut self, waveform: Waveform) {
        self.waveform = waveform;
    }

    pub fn next_sample(&mut self) -> f32 {
        let sample = match self.waveform {
            Waveform::Sine => {
                (self.phase * TAU).sin()
            }

            Waveform::Square => {
                if self.phase < 0.5 { 1.0 } else { -1.0 }
            }

            Waveform::Saw => {
                2.0 * self.phase - 1.0
            }

            Waveform::Triangle => {
                1.0 - 4.0 * (self.phase - 0.5).abs()
            }
        };

        self.phase += self.frequency / self.sample_rate;

        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }

        sample * self.amplitude
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oscillator_generates_samples() {
        let mut osc = Oscillator::new(48_000.0);

        for _ in 0..1000 {
            let sample = osc.next_sample();

            assert!(sample.is_finite());
            assert!(sample.abs() <= 0.2);
        }
    }

    #[test]
    fn frequency_is_clamped() {
        let mut osc = Oscillator::new(48_000.0);

        osc.set_frequency(30_000.0);

        assert_eq!(osc.frequency, 24_000.0);
    }

    #[test]
    fn all_waveforms_generate_valid_samples() {
        let waveforms = [
            Waveform::Sine,
            Waveform::Square,
            Waveform::Saw,
            Waveform::Triangle,
        ];

        for waveform in waveforms {
            let mut osc = Oscillator::new(48_000.0);
            osc.set_waveform(waveform);

            for _ in 0..1000 {
                let sample = osc.next_sample();

                assert!(sample.is_finite());
                assert!(sample.abs() <= 0.2);
            }
        }
    }

    #[test]
    fn amplitude_can_be_changed() {
        let mut osc = Oscillator::new(48_000.0);

        osc.set_amplitude(0.5);

        assert_eq!(osc.amplitude, 0.5);
    }
}