/// Audio processing configuration.
///
/// Describes the audio format used by the processor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessSpec {
    /// Audio sample rate in Hz.
    pub sample_rate: f32,

    /// Number of audio channels.
    pub channels: usize,

    /// Maximum number of frames processed in one block.
    pub max_block_size: usize,
}

impl ProcessSpec {
    /// Validates the audio processing configuration.
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.sample_rate.is_finite() || self.sample_rate <= 0.0 {
            return Err("Sample rate must be finite and greater than zero");
        }

        if self.channels == 0 {
            return Err("Channel count must be greater than zero");
        }

        if self.max_block_size == 0 {
            return Err("Maximum block size must be greater than zero");
        }

        Ok(())
    }
}

/// Context supplied during audio processing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessContext {
    /// Current audio sample rate in Hz.
    pub sample_rate: f32,

    /// Number of audio channels.
    pub channels: usize,
}

impl ProcessContext {
    /// Creates a processing context from an audio specification.
    pub fn from_spec(spec: &ProcessSpec) -> Self {
        Self {
            sample_rate: spec.sample_rate,
            channels: spec.channels,
        }
    }
}

/// Common interface for real-time audio processors.
///
/// The buffer contains interleaved audio samples.
///
/// Instruments may generate samples into the buffer.
/// Effects may modify the samples already present in it.
///
/// Implementations must avoid allocations, blocking operations
/// and other unpredictable work inside `process()`.
pub trait AudioProcessor: Send {
    /// Prepares the processor before audio processing starts.
    fn prepare(&mut self, spec: ProcessSpec) -> Result<(), &'static str>;

    /// Processes an audio buffer in place.
    fn process(&mut self, buffer: &mut [f32], context: &ProcessContext);

    /// Resets the internal processing state.
    fn reset(&mut self);
}


// Tests
#[cfg(test)]
mod tests {
    use super::*;

    fn valid_spec() -> ProcessSpec {
        ProcessSpec {
            sample_rate: 48_000.0,
            channels: 2,
            max_block_size: 512,
        }
    }

    #[test]
    fn valid_process_spec_is_accepted() {
        assert!(valid_spec().validate().is_ok());
    }

    #[test]
    fn zero_sample_rate_is_rejected() {
        let mut spec = valid_spec();
        spec.sample_rate = 0.0;

        assert!(spec.validate().is_err());
    }

    #[test]
    fn invalid_sample_rate_is_rejected() {
        let mut spec = valid_spec();
        spec.sample_rate = f32::NAN;

        assert!(spec.validate().is_err());
    }

    #[test]
    fn zero_channels_are_rejected() {
        let mut spec = valid_spec();
        spec.channels = 0;

        assert!(spec.validate().is_err());
    }

    #[test]
    fn zero_block_size_is_rejected() {
        let mut spec = valid_spec();
        spec.max_block_size = 0;

        assert!(spec.validate().is_err());
    }

    #[test]
    fn context_matches_process_spec() {
        let spec = valid_spec();
        let context = ProcessContext::from_spec(&spec);

        assert_eq!(context.sample_rate, spec.sample_rate);
        assert_eq!(context.channels, spec.channels);
    }
}
