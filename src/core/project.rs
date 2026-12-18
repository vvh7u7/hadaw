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
    next_track_id: u64,
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            settings: ProjectSettings::default(),
            tracks: Vec::new(),
            next_track_id: 1,
        }
    }

    pub fn add_track(&mut self, name: impl Into<String>, track_type: TrackType) -> TrackId {
        let id = TrackId(self.next_track_id);

        self.next_track_id += 1;

        self.tracks.push(Track::new(id, name, track_type));

        id
    }

    pub fn remove_track(&mut self, id: TrackId) -> Option<Track> {
        let index = self.tracks.iter().position(|track| track.id == id)?;

        Some(self.tracks.remove(index))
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
}
