use crate::devices::DeviceId;
use crate::tracks::{TrackId, TrackType};

#[derive(Debug, Clone, PartialEq)]
pub enum AppCommand {
    AddTrack { name: String, track_type: TrackType },
    RemoveTrack { id: TrackId },
    RenameTrack { id: TrackId, name: String },
    SetTrackHeight { id: TrackId, height: f32 },
    AddOscillatorToTrack { track_id: TrackId },
    SetTrackMuted { id: TrackId, muted: bool },
    SetTrackSolo { id: TrackId, solo: bool },
    SetTrackArmed { id: TrackId, armed: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppCommandResult {
    TrackCreated(TrackId),
    TrackRemoved,
    TrackRenamed,
    TrackHeightChanged,
    DeviceAdded(DeviceId),
    TrackMuteChanged,
    TrackSoloChanged,
    TrackArmChanged,
}
