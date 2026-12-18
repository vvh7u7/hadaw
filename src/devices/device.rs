use super::{AudioProcessor, DeviceInfo, ParameterId, ParameterInfo, ParameterValue};

/// Common interface for all HaDAW devices.
pub trait Device: AudioProcessor {
    /// Returns device metadata.
    fn info(&self) -> &DeviceInfo;

    /// Returns descriptions of all available parameters.
    fn parameters(&self) -> &[ParameterInfo];

    /// Returns the current value of a parameter.
    fn get_parameter(&self, id: ParameterId) -> Option<ParameterValue>;

    /// Changes a parameter value.
    fn set_parameter(&mut self, id: ParameterId, value: ParameterValue)
    -> Result<(), &'static str>;
}
