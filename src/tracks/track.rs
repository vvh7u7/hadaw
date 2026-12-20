use crate::devices::DeviceId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TrackId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackType {
    Instrument,
    Audio,
    Group,
}

#[derive(Debug, Clone)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    pub track_type: TrackType,
    pub devices: Vec<DeviceId>,
    pub muted: bool,
    pub solo: bool,
    pub armed: bool,

    // Presentation settings
    pub height: f32,
}

impl Track {
    pub const DEFAULT_HEIGHT: f32 = 72.0;
    pub const MIN_HEIGHT: f32 = 48.0;
    pub const MAX_HEIGHT: f32 = 180.0;

    pub fn new(id: TrackId, name: impl Into<String>, track_type: TrackType) -> Self {
        Self {
            id,
            name: name.into(),
            track_type,
            devices: Vec::new(),
            height: Self::DEFAULT_HEIGHT,
            muted: false,
            solo: false,
            armed: false,
        }
    }

    pub fn add_device(&mut self, device_id: DeviceId) {
        self.devices.push(device_id);
    }

    pub fn remove_device(&mut self, device_id: DeviceId) -> bool {
        if let Some(index) = self.devices.iter().position(|id| *id == device_id) {
            self.devices.remove(index);
            true
        } else {
            false
        }
    }
}
