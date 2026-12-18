use super::{AudioProcessor, DeviceInfo};

/// Common interface for all HaDAW devices.
///
/// A device represents a manageable component of the DAW.
/// It may be an instrument, an effect, a MIDI processor or a utility.
pub trait Device: AudioProcessor {
    /// Returns the device metadata.
    fn info(&self) -> &DeviceInfo;
}
