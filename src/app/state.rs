use crate::tracks::{TrackId, TrackType};

#[derive(Debug, Clone, PartialEq)]
pub struct AppState {
    pub project_name: String,
    pub bpm: f64,
    pub time_signature_numerator: u8,
    pub time_signature_denominator: u8,
    pub tracks: Vec<TrackState>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrackState {
    pub id: TrackId,
    pub name: String,
    pub track_type: TrackType,
    pub device_count: usize,
    pub devices: Vec<DeviceState>,
    pub height: f32,
    pub muted: bool,
    pub solo: bool,
    pub armed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceState {
    pub id: u64,
    pub name: String,
}

impl AppState {
    pub fn new(
        project_name: String,
        bpm: f64,
        time_signature_numerator: u8,
        time_signature_denominator: u8,
        tracks: Vec<TrackState>,
    ) -> Self {
        Self {
            project_name,
            bpm,
            time_signature_numerator,
            time_signature_denominator,
            tracks,
        }
    }
}
