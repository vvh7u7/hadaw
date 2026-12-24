use super::position::{MusicalPosition, TICKS_PER_QUARTER};
use crate::core::TimeSignature;

/// Musical clock driven by processed audio frames.
#[derive(Debug, Clone)]
pub struct TransportClock {
    sample_rate: f64,
    bpm: f64,
    running: bool,
    position_ticks: f64,
}

impl TransportClock {
    pub fn new(sample_rate: f64, bpm: f64) -> Result<Self, &'static str> {
        Self::validate_sample_rate(sample_rate)?;
        Self::validate_bpm(bpm)?;

        Ok(Self {
            sample_rate,
            bpm,
            running: false,
            position_ticks: 0.0,
        })
    }

    fn validate_sample_rate(sample_rate: f64) -> Result<(), &'static str> {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return Err("Sample rate must be positive and finite");
        }

        Ok(())
    }

    fn validate_bpm(bpm: f64) -> Result<(), &'static str> {
        if !bpm.is_finite() || !(20.0..=999.0).contains(&bpm) {
            return Err("BPM must be between 20 and 999");
        }

        Ok(())
    }

    pub fn start(&mut self) {
        self.running = true;
    }

    pub fn stop(&mut self) {
        self.running = false;
    }

    pub fn reset(&mut self) {
        self.position_ticks = 0.0;
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn bpm(&self) -> f64 {
        self.bpm
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    pub fn set_bpm(&mut self, bpm: f64) -> Result<(), &'static str> {
        Self::validate_bpm(bpm)?;
        self.bpm = bpm;

        Ok(())
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) -> Result<(), &'static str> {
        Self::validate_sample_rate(sample_rate)?;
        self.sample_rate = sample_rate;

        Ok(())
    }

    /// Advances the clock by the number of processed audio frames.
    pub fn advance_frames(&mut self, frames: usize) {
        if !self.running || frames == 0 {
            return;
        }

        let ticks_per_second = self.bpm * TICKS_PER_QUARTER as f64 / 60.0;

        let ticks_per_frame = ticks_per_second / self.sample_rate;

        self.position_ticks += frames as f64 * ticks_per_frame;
    }

    /// Returns the current position in whole musical ticks.
    pub fn absolute_ticks(&self) -> u64 {
        self.position_ticks.floor() as u64
    }

    pub fn position(&self, time_signature: TimeSignature) -> Result<MusicalPosition, &'static str> {
        MusicalPosition::from_ticks(self.absolute_ticks(), time_signature)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_clock() -> TransportClock {
        TransportClock::new(48_000.0, 120.0).unwrap()
    }

    #[test]
    fn clock_starts_stopped() {
        let clock = create_clock();

        assert!(!clock.is_running());
        assert_eq!(clock.absolute_ticks(), 0);
    }

    #[test]
    fn clock_advances_when_running() {
        let mut clock = create_clock();

        clock.start();
        clock.advance_frames(24_000);

        assert_eq!(clock.absolute_ticks(), 960);
    }

    #[test]
    fn clock_does_not_advance_when_stopped() {
        let mut clock = create_clock();

        clock.advance_frames(24_000);

        assert_eq!(clock.absolute_ticks(), 0);
    }

    #[test]
    fn clock_preserves_fractional_ticks_between_blocks() {
        let mut clock = create_clock();

        clock.start();

        for _ in 0..100 {
            clock.advance_frames(240);
        }

        assert_eq!(clock.absolute_ticks(), 960);
    }

    #[test]
    fn stop_preserves_position() {
        let mut clock = create_clock();

        clock.start();
        clock.advance_frames(24_000);
        clock.stop();
        clock.advance_frames(24_000);

        assert_eq!(clock.absolute_ticks(), 960);
    }

    #[test]
    fn reset_returns_to_start() {
        let mut clock = create_clock();

        clock.start();
        clock.advance_frames(24_000);
        clock.reset();

        assert_eq!(clock.absolute_ticks(), 0);
    }

    #[test]
    fn bpm_change_preserves_position() {
        let mut clock = create_clock();

        clock.start();
        clock.advance_frames(12_000);
        clock.set_bpm(60.0).unwrap();
        clock.advance_frames(24_000);

        assert_eq!(clock.absolute_ticks(), 960);
    }

    #[test]
    fn rejects_invalid_sample_rate() {
        assert!(TransportClock::new(0.0, 120.0).is_err());
        assert!(TransportClock::new(f64::NAN, 120.0).is_err());
    }

    #[test]
    fn rejects_invalid_bpm() {
        assert!(TransportClock::new(48_000.0, 0.0).is_err());
        assert!(TransportClock::new(48_000.0, 1000.0).is_err());
    }
}
