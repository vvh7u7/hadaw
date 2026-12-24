use std::f32::consts::TAU;

use super::smoothed_value::SmoothedValue;

const FREQUENCY_SMOOTHING_MS: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waveform {
    Sine,
    Square,
    Saw,
    Triangle,
}

#[derive(Clone)]
pub struct Oscillator {
    frequency: SmoothedValue,
    sample_rate: f32,
    phase: f32,
    waveform: Waveform,
    amplitude: SmoothedValue,
}

impl Oscillator {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            frequency: SmoothedValue::new(440.0, sample_rate, FREQUENCY_SMOOTHING_MS)
                .expect("Oscillator requires a valid sample rate"),
            sample_rate,
            phase: 0.0,
            waveform: Waveform::Sine,
            amplitude: SmoothedValue::new(0.2, sample_rate, FREQUENCY_SMOOTHING_MS)
                .expect("Oscillator requires a valid sample rate"),
        }
    }

    pub fn set_frequency(&mut self, frequency: f32) {
        let frequency = frequency.clamp(20.0, self.sample_rate * 0.5);

        self.frequency
            .set_target(frequency)
            .expect("Clamped oscillator frequency must be finite");
    }

    pub fn set_amplitude(&mut self, amplitude: f32) {
        let amplitude = amplitude.clamp(0.0, 1.0);

        self.amplitude
            .set_target(amplitude)
            .expect("Clamped oscillator amplitude must be finite");
    }

    pub fn set_waveform(&mut self, waveform: Waveform) {
        self.waveform = waveform;
    }

    pub fn next_sample(&mut self) -> f32 {
        let current_frequency = self.frequency.next_value();

        let sample = match self.waveform {
            Waveform::Sine => (self.phase * TAU).sin(),

            Waveform::Square => {
                if self.phase < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }

            Waveform::Saw => 2.0 * self.phase - 1.0,

            Waveform::Triangle => 1.0 - 4.0 * (self.phase - 0.5).abs(),
        };

        self.phase += current_frequency / self.sample_rate;

        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }

        sample * self.amplitude.next_value()
    }

    /// Changes the sample rate while preserving oscillator parameters.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let current = self.frequency.current().min(sample_rate * 0.5);
        let target = self.frequency.target().min(sample_rate * 0.5);

        self.sample_rate = sample_rate;

        self.frequency = SmoothedValue::new(current, sample_rate, FREQUENCY_SMOOTHING_MS)
            .expect("Oscillator requires a valid sample rate");

        self.frequency
            .set_target(target)
            .expect("Clamped oscillator frequency must be finite");

        self.amplitude
            .set_smoothing_time(sample_rate, FREQUENCY_SMOOTHING_MS)
            .expect("Oscillator requires a valid sample rate");

        self.phase = 0.0;
    }

    /// Resets the oscillator phase without changing its parameters.
    pub fn reset_phase(&mut self) {
        self.phase = 0.0;
    }

    pub fn frequency(&self) -> f32 {
        self.frequency.target()
    }

    pub fn amplitude(&self) -> f32 {
        self.amplitude.target()
    }

    pub fn waveform(&self) -> Waveform {
        self.waveform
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
    fn frequency_changes_smoothly() {
        let mut osc = Oscillator::new(48_000.0);

        osc.set_frequency(880.0);

        assert_eq!(osc.frequency.current(), 440.0);

        for _ in 0..480 {
            osc.next_sample();
        }

        assert!(osc.frequency.current() > 440.0);
        assert!(osc.frequency.current() < 880.0);

        for _ in 0..480 {
            osc.next_sample();
        }

        assert_eq!(osc.frequency.current(), 880.0);
        assert!(!osc.frequency.is_smoothing());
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

        assert_eq!(osc.amplitude(), 0.5);
        assert_eq!(osc.amplitude.current(), 0.2);
    }

    #[test]
    fn reset_phase_preserves_parameters() {
        let mut osc = Oscillator::new(48_000.0);

        osc.set_frequency(880.0);
        osc.set_amplitude(0.7);
        osc.set_waveform(Waveform::Square);

        osc.next_sample();
        osc.reset_phase();

        assert_eq!(osc.frequency(), 880.0);
        assert_eq!(osc.amplitude(), 0.7);
        assert_eq!(osc.waveform, Waveform::Square);
        assert_eq!(osc.phase, 0.0);
    }

    #[test]
    fn changing_sample_rate_preserves_parameters() {
        let mut osc = Oscillator::new(48_000.0);

        osc.set_frequency(880.0);
        osc.set_amplitude(0.7);
        osc.set_waveform(Waveform::Triangle);

        osc.set_sample_rate(44_100.0);

        assert_eq!(osc.sample_rate, 44_100.0);
        assert_eq!(osc.frequency(), 880.0);
        assert_eq!(osc.amplitude(), 0.7);
        assert_eq!(osc.waveform, Waveform::Triangle);
        assert_eq!(osc.phase, 0.0);
    }

    #[test]
    fn frequency_can_change_during_smoothing() {
        let mut osc = Oscillator::new(48_000.0);

        osc.set_frequency(880.0);

        for _ in 0..480 {
            osc.next_sample();
        }

        let intermediate = osc.frequency.current();

        osc.set_frequency(220.0);

        assert_eq!(osc.frequency.current(), intermediate);

        for _ in 0..960 {
            osc.next_sample();
        }

        assert_eq!(osc.frequency.current(), 220.0);
    }

    #[test]
    fn amplitude_changes_smoothly() {
        let mut osc = Oscillator::new(48_000.0);

        osc.set_amplitude(0.8);

        assert_eq!(osc.amplitude(), 0.8);
        assert_eq!(osc.amplitude.current(), 0.2);

        for _ in 0..480 {
            osc.next_sample();
        }

        assert!(osc.amplitude.current() > 0.2);
        assert!(osc.amplitude.current() < 0.8);

        for _ in 0..480 {
            osc.next_sample();
        }

        assert_eq!(osc.amplitude.current(), 0.8);
    }
}
