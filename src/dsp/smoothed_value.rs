#[derive(Debug, Clone, Copy)]
pub struct SmoothedValue {
    current: f32,
    target: f32,
    step: f32,
    smoothing_samples: u32,
    remaining_samples: u32,
}

impl SmoothedValue {
    /// Creates a smoothed value.
    ///
    /// `sample_rate` must be positive and finite.
    /// `smoothing_time_ms` must be non-negative and finite.
    pub fn new(
        initial: f32,
        sample_rate: f32,
        smoothing_time_ms: f32,
    ) -> Result<Self, &'static str> {
        if !initial.is_finite() {
            return Err("Initial value must be finite");
        }

        let smoothing_samples = Self::calculate_samples(sample_rate, smoothing_time_ms)?;

        Ok(Self {
            current: initial,
            target: initial,
            step: 0.0,
            smoothing_samples,
            remaining_samples: 0,
        })
    }

    fn calculate_samples(sample_rate: f32, smoothing_time_ms: f32) -> Result<u32, &'static str> {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return Err("Sample rate must be positive and finite");
        }

        if !smoothing_time_ms.is_finite() || smoothing_time_ms < 0.0 {
            return Err("Smoothing time must be non-negative and finite");
        }

        let samples = (sample_rate as f64 * smoothing_time_ms as f64 / 1000.0).round();

        if samples > u32::MAX as f64 {
            return Err("Smoothing duration is too large");
        }

        Ok(samples as u32)
    }

    /// Sets a new target and starts a transition from the current value.
    pub fn set_target(&mut self, target: f32) -> Result<(), &'static str> {
        if !target.is_finite() {
            return Err("Target value must be finite");
        }

        self.target = target;
        self.remaining_samples = self.smoothing_samples;

        if self.remaining_samples == 0 {
            self.current = target;
            self.step = 0.0;
        } else {
            self.step = (self.target - self.current) / self.remaining_samples as f32;
        }

        Ok(())
    }

    /// Advances the transition by one sample and returns the new value.
    pub fn next_value(&mut self) -> f32 {
        if self.remaining_samples > 0 {
            self.current += self.step;
            self.remaining_samples -= 1;

            if self.remaining_samples == 0 {
                self.current = self.target;
                self.step = 0.0;
            }
        }

        self.current
    }

    /// Changes the smoothing duration.
    ///
    /// If a transition is active, it is recalculated from the current value.
    pub fn set_smoothing_time(
        &mut self,
        sample_rate: f32,
        smoothing_time_ms: f32,
    ) -> Result<(), &'static str> {
        let new_samples = Self::calculate_samples(sample_rate, smoothing_time_ms)?;

        self.smoothing_samples = new_samples;

        if self.remaining_samples > 0 {
            self.remaining_samples = new_samples;

            if new_samples == 0 {
                self.current = self.target;
                self.step = 0.0;
            } else {
                self.step = (self.target - self.current) / new_samples as f32;
            }
        }

        Ok(())
    }

    pub fn current(&self) -> f32 {
        self.current
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn is_smoothing(&self) -> bool {
        self.remaining_samples > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_at_initial_value() {
        let value = SmoothedValue::new(10.0, 1000.0, 10.0).unwrap();

        assert_eq!(value.current(), 10.0);
        assert_eq!(value.target(), 10.0);
        assert!(!value.is_smoothing());
    }

    #[test]
    fn changes_value_smoothly() {
        let mut value = SmoothedValue::new(0.0, 1000.0, 10.0).unwrap();

        value.set_target(10.0).unwrap();

        assert_eq!(value.next_value(), 1.0);
        assert_eq!(value.next_value(), 2.0);
        assert_eq!(value.next_value(), 3.0);

        for _ in 0..7 {
            value.next_value();
        }

        assert_eq!(value.current(), 10.0);
        assert!(!value.is_smoothing());
    }

    #[test]
    fn can_change_target_during_transition() {
        let mut value = SmoothedValue::new(0.0, 1000.0, 10.0).unwrap();

        value.set_target(10.0).unwrap();
        value.next_value();

        value.set_target(20.0).unwrap();

        assert_eq!(value.next_value(), 2.9);
    }

    #[test]
    fn zero_smoothing_time_changes_immediately() {
        let mut value = SmoothedValue::new(0.0, 1000.0, 0.0).unwrap();

        value.set_target(5.0).unwrap();

        assert_eq!(value.current(), 5.0);
        assert!(!value.is_smoothing());
    }

    #[test]
    fn negative_target_is_supported() {
        let mut value = SmoothedValue::new(10.0, 1000.0, 10.0).unwrap();

        value.set_target(-10.0).unwrap();

        assert!(value.next_value() < 10.0);
    }

    #[test]
    fn rejects_invalid_initial_value() {
        assert!(SmoothedValue::new(f32::NAN, 48000.0, 20.0).is_err());
        assert!(SmoothedValue::new(f32::INFINITY, 48000.0, 20.0).is_err());
    }

    #[test]
    fn rejects_invalid_sample_rate() {
        assert!(SmoothedValue::new(0.0, 0.0, 20.0).is_err());
        assert!(SmoothedValue::new(0.0, -48000.0, 20.0).is_err());
        assert!(SmoothedValue::new(0.0, f32::NAN, 20.0).is_err());
    }

    #[test]
    fn rejects_invalid_smoothing_time() {
        assert!(SmoothedValue::new(0.0, 48000.0, -1.0).is_err());
        assert!(SmoothedValue::new(0.0, 48000.0, f32::INFINITY).is_err());
    }

    #[test]
    fn rejects_non_finite_target() {
        let mut value = SmoothedValue::new(0.0, 48000.0, 20.0).unwrap();

        assert!(value.set_target(f32::NAN).is_err());
        assert!(value.set_target(f32::INFINITY).is_err());
        assert_eq!(value.target(), 0.0);
    }

    #[test]
    fn can_change_smoothing_time_during_transition() {
        let mut value = SmoothedValue::new(0.0, 1000.0, 10.0).unwrap();

        value.set_target(10.0).unwrap();
        value.next_value();

        value.set_smoothing_time(1000.0, 5.0).unwrap();

        for _ in 0..5 {
            value.next_value();
        }

        assert_eq!(value.current(), 10.0);
        assert!(!value.is_smoothing());
    }

    #[test]
    fn zero_smoothing_time_finishes_active_transition() {
        let mut value = SmoothedValue::new(0.0, 1000.0, 10.0).unwrap();

        value.set_target(10.0).unwrap();
        value.next_value();

        value.set_smoothing_time(1000.0, 0.0).unwrap();

        assert_eq!(value.current(), 10.0);
        assert!(!value.is_smoothing());
    }
}
