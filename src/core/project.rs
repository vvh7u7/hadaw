use crate::devices::{Device, DeviceId, DeviceRegistry};
use crate::tracks::{Track, TrackId, TrackType};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeSignature {
    pub numerator: u8,
    pub denominator: u8,
}

impl TimeSignature {
    pub fn new(numerator: u8, denominator: u8) -> Result<Self, &'static str> {
        if numerator == 0 || numerator > 32 {
            return Err("Invalid time signature numerator");
        }

        if denominator == 0 || denominator > 32 || !denominator.is_power_of_two() {
            return Err("Invalid time signature denominator");
        }

        Ok(Self {
            numerator,
            denominator,
        })
    }
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self {
            numerator: 4,
            denominator: 4,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProjectSettings {
    pub bpm: f64,
    pub time_signature: TimeSignature,
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            bpm: 120.0,
            time_signature: TimeSignature::default(),
        }
    }
}

impl ProjectSettings {
    pub fn set_bpm(&mut self, bpm: f64) -> Result<(), &'static str> {
        if !bpm.is_finite() || !(20.0..=999.0).contains(&bpm) {
            return Err("BPM must be between 20 and 999");
        }

        self.bpm = bpm;

        Ok(())
    }

    pub fn set_time_signature(
        &mut self,
        numerator: u8,
        denominator: u8,
    ) -> Result<(), &'static str> {
        self.time_signature = TimeSignature::new(numerator, denominator)?;

        Ok(())
    }
}

#[derive(Debug)]
pub struct Project {
    pub name: String,
    pub settings: ProjectSettings,

    tracks: Vec<Track>,
    devices: DeviceRegistry,
    next_track_id: u64,
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            settings: ProjectSettings::default(),
            tracks: Vec::new(),
            devices: DeviceRegistry::new(),
            next_track_id: 1,
        }
    }

    // Track management

    pub fn add_track(&mut self, name: impl Into<String>, track_type: TrackType) -> TrackId {
        let id = TrackId(self.next_track_id);

        self.next_track_id += 1;

        self.tracks.push(Track::new(id, name, track_type));

        id
    }

    pub fn remove_track(&mut self, id: TrackId) -> Option<Track> {
        let index = self.tracks.iter().position(|track| track.id == id)?;
        let removed = self.tracks.remove(index);
        for device_id in removed.devices.iter().copied() {
            let still_used = self
                .tracks
                .iter()
                .any(|track| track.devices.contains(&device_id));
            if !still_used {
                self.devices.remove(device_id);
            }
        }
        Some(removed)
    }

    pub fn get_track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|track| track.id == id)
    }

    pub fn get_track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|track| track.id == id)
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }

    // Device management

    pub fn register_device<D: Device + 'static>(
        &mut self,
        device: D,
    ) -> Result<DeviceId, &'static str> {
        self.devices.register(device)
    }

    pub fn get_device(&self, id: DeviceId) -> Option<&dyn Device> {
        self.devices.get(id)
    }

    pub fn get_device_mut(&mut self, id: DeviceId) -> Option<&mut dyn Device> {
        self.devices.get_mut(id)
    }

    pub fn devices(&self) -> &DeviceRegistry {
        &self.devices
    }

    pub fn add_device_to_track(
        &mut self,
        track_id: TrackId,
        device_id: DeviceId,
    ) -> Result<(), &'static str> {
        if !self.devices.contains(device_id) {
            return Err("Device does not exist");
        }

        let track = self.get_track_mut(track_id).ok_or("Track does not exist")?;

        if track.devices.contains(&device_id) {
            return Err("Device is already assigned to this track");
        }

        track.add_device(device_id);

        Ok(())
    }

    pub fn remove_device(&mut self, id: DeviceId) -> Option<Box<dyn Device>> {
        let removed = self.devices.remove(id)?;

        for track in &mut self.tracks {
            track.remove_device(id);
        }

        Some(removed)
    }
}

// Tests
#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::OscillatorDevice;

    fn create_test_device() -> OscillatorDevice {
        OscillatorDevice::new()
    }

    #[test]
    fn project_starts_without_tracks_or_devices() {
        let project = Project::new("Test Project");

        assert_eq!(project.track_count(), 0);
        assert!(project.devices().is_empty());
    }

    #[test]
    fn project_can_register_device() {
        let mut project = Project::new("Test Project");

        let id = project.register_device(create_test_device()).unwrap();

        let device = project.get_device(id).unwrap();

        assert_eq!(device.info().name, "Oscillator");
        assert_eq!(project.devices().len(), 1);
    }

    #[test]
    fn project_can_assign_device_to_track() {
        let mut project = Project::new("Test Project");

        let track_id = project.add_track("Instrument Track", TrackType::Instrument);

        let device_id = project.register_device(create_test_device()).unwrap();

        let result = project.add_device_to_track(track_id, device_id);

        assert!(result.is_ok());

        let track = project.get_track(track_id).unwrap();

        assert_eq!(track.devices, vec![device_id]);
    }

    #[test]
    fn project_rejects_nonexistent_device() {
        let mut project = Project::new("Test Project");

        let track_id = project.add_track("Instrument Track", TrackType::Instrument);

        let result = project.add_device_to_track(track_id, DeviceId(999));

        assert_eq!(result, Err("Device does not exist"));
    }

    #[test]
    fn project_rejects_nonexistent_track() {
        let mut project = Project::new("Test Project");

        let device_id = project.register_device(create_test_device()).unwrap();

        let result = project.add_device_to_track(TrackId(999), device_id);

        assert_eq!(result, Err("Track does not exist"));
    }

    #[test]
    fn project_rejects_duplicate_device_assignment() {
        let mut project = Project::new("Test Project");

        let track_id = project.add_track("Instrument Track", TrackType::Instrument);

        let device_id = project.register_device(create_test_device()).unwrap();

        project.add_device_to_track(track_id, device_id).unwrap();

        let result = project.add_device_to_track(track_id, device_id);

        assert_eq!(result, Err("Device is already assigned to this track"));
    }

    #[test]
    fn removing_device_clears_track_references() {
        let mut project = Project::new("Test Project");

        let first_track = project.add_track("Track 1", TrackType::Instrument);

        let second_track = project.add_track("Track 2", TrackType::Instrument);

        let device_id = project.register_device(create_test_device()).unwrap();

        project.add_device_to_track(first_track, device_id).unwrap();
        project
            .add_device_to_track(second_track, device_id)
            .unwrap();

        let removed = project.remove_device(device_id);

        assert!(removed.is_some());
        assert!(project.get_device(device_id).is_none());

        assert!(project.get_track(first_track).unwrap().devices.is_empty());

        assert!(project.get_track(second_track).unwrap().devices.is_empty());
    }
}
