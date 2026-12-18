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
}

impl Track {
    pub fn new(id: TrackId, name: impl Into<String>, track_type: TrackType) -> Self {
        Self {
            id,
            name: name.into(),
            track_type,
            devices: Vec::new(),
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
