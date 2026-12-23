use crate::tracks::{TrackId, TrackType};

#[derive(Debug, Clone, PartialEq)]
pub struct AppState {
    pub project_name: String,
    pub bpm: f64,
    pub time_signature_numerator: u8,
    pub time_signature_denominator: u8,
    pub master_gain: f32,
    pub tracks: Vec<TrackState>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrackState {
    pub id: TrackId,
    pub name: String,
    pub track_type: TrackType,
    pub device_count: usize,
    pub devices: Vec<DeviceState>,
    pub gain: f32,
    pub height: f32,
    pub muted: bool,
    pub solo: bool,
    pub armed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceState {
    pub id: u64,
    pub name: String,
    pub kind: String,
    pub is_poly_synth: bool,
    pub waveform: i32,
    pub frequency: f32,
    pub amplitude: f32,
    pub transpose: f32,
    pub volume: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

impl AppState {
    pub fn new(
        project_name: String,
        bpm: f64,
        time_signature_numerator: u8,
        time_signature_denominator: u8,
        master_gain: f32,
        tracks: Vec<TrackState>,
    ) -> Self {
        Self {
            project_name,
            bpm,
            time_signature_numerator,
            time_signature_denominator,
            master_gain,
            tracks,
        }
    }
}
