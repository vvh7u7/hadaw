pub mod device;
pub mod oscillator;
pub mod parameters;
pub mod poly_synth;
pub mod processor;
pub mod registry;

pub use device::{Device, MidiEvent};
pub use oscillator::OscillatorDevice;
pub use parameters::{ParameterId, ParameterInfo, ParameterKind, ParameterValue};
pub use poly_synth::PolySynthDevice;
pub use processor::{AudioProcessor, ProcessContext, ProcessSpec};
pub use registry::DeviceRegistry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeviceId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Instrument,
    Effect,
    MidiProcessor,
    Utility,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub name: String,
    pub manufacturer: String,
    pub kind: DeviceKind,
}

impl DeviceInfo {
    pub fn new(name: impl Into<String>, manufacturer: impl Into<String>, kind: DeviceKind) -> Self {
        Self {
            name: name.into(),
            manufacturer: manufacturer.into(),
            kind,
        }
    }
}
