use super::{AudioProcessor, DeviceInfo, ParameterId, ParameterInfo, ParameterValue};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidiEvent {
    NoteOn { note: u8, velocity: u8 },
    NoteOff { note: u8 },
    AllNotesOff,
}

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

    /// Creates an independent runtime copy for an audio graph snapshot.
    /// Devices that do not support snapshots may keep the default `None`.
    fn clone_box(&self) -> Option<Box<dyn Device>> {
        None
    }

    /// Sends a compact musical event to devices that consume MIDI-like input.
    fn handle_midi(&mut self, _event: MidiEvent) -> bool {
        false
    }
}
