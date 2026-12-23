use crate::devices::{DeviceId, ParameterId, ParameterValue};
use crate::tracks::{TrackId, TrackType};

#[derive(Debug, Clone, PartialEq)]
pub enum AppCommand {
    AddTrack {
        name: String,
        track_type: TrackType,
    },
    RemoveTrack {
        id: TrackId,
    },
    RenameTrack {
        id: TrackId,
        name: String,
    },
    SetTrackHeight {
        id: TrackId,
        height: f32,
    },
    SetTrackGain {
        id: TrackId,
        gain: f32,
    },
    SetMasterGain {
        gain: f32,
    },
    AddOscillatorToTrack {
        track_id: TrackId,
    },
    AddPolySynthToTrack {
        track_id: TrackId,
    },
    RemoveDevice {
        id: DeviceId,
    },
    SetDeviceParameter {
        track_id: TrackId,
        device_id: DeviceId,
        parameter_id: ParameterId,
        value: ParameterValue,
    },
    SetTrackMuted {
        id: TrackId,
        muted: bool,
    },
    SetTrackSolo {
        id: TrackId,
        solo: bool,
    },
    SetTrackArmed {
        id: TrackId,
        armed: bool,
    },
    SetBpm {
        bpm: f64,
    },
    SetTimeSignature {
        numerator: u8,
        denominator: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppCommandResult {
    TrackCreated(TrackId),
    TrackRemoved,
    TrackRenamed,
    TrackHeightChanged,
    TrackGainChanged,
    MasterGainChanged,
    DeviceAdded(DeviceId),
    DeviceRemoved,
    DeviceParameterChanged,
    TrackMuteChanged,
    TrackSoloChanged,
    TrackArmChanged,
    BpmChanged,
    TimeSignatureChanged,
}
