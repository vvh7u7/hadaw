use crate::core::Project;

use super::commands::{AppCommand, AppCommandResult};
use super::state::{AppState, DeviceState, TrackState};
use crate::devices::OscillatorDevice;
use crate::tracks::TrackType;

pub struct Application {
    project: Project,
}

impl Application {
    pub fn new(project_name: impl Into<String>) -> Self {
        Self {
            project: Project::new(project_name),
        }
    }

    pub fn execute(&mut self, command: AppCommand) -> Result<AppCommandResult, &'static str> {
        match command {
            AppCommand::AddTrack { name, track_type } => {
                if name.trim().is_empty() {
                    return Err("Track name cannot be empty");
                }

                let id = self.project.add_track(name, track_type);

                Ok(AppCommandResult::TrackCreated(id))
            }

            AppCommand::RemoveTrack { id } => {
                self.project
                    .remove_track(id)
                    .ok_or("Track does not exist")?;

                Ok(AppCommandResult::TrackRemoved)
            }

            AppCommand::RenameTrack { id, name } => {
                if name.trim().is_empty() {
                    return Err("Track name cannot be empty");
                }

                let track = self
                    .project
                    .get_track_mut(id)
                    .ok_or("Track does not exist")?;

                track.name = name;

                Ok(AppCommandResult::TrackRenamed)
            }

            AppCommand::SetTrackHeight { id, height } => {
                if !height.is_finite()
                    || !(crate::tracks::Track::MIN_HEIGHT..=crate::tracks::Track::MAX_HEIGHT)
                        .contains(&height)
                {
                    return Err("Track height is outside the allowed range");
                }

                let track = self
                    .project
                    .get_track_mut(id)
                    .ok_or("Track does not exist")?;

                track.height = height;

                Ok(AppCommandResult::TrackHeightChanged)
            }

            AppCommand::AddOscillatorToTrack { track_id } => {
                let track = self
                    .project
                    .get_track(track_id)
                    .ok_or("Track does not exist")?;

                if track.track_type != TrackType::Instrument {
                    return Err("Oscillator can only be added to instrument tracks");
                }

                let device_id = self.project.register_device(OscillatorDevice::new())?;

                self.project.add_device_to_track(track_id, device_id)?;

                Ok(AppCommandResult::DeviceAdded(device_id))
            }

            AppCommand::SetTrackMuted { id, muted } => {
                let track = self
                    .project
                    .get_track_mut(id)
                    .ok_or("Track does not exist")?;

                track.muted = muted;

                Ok(AppCommandResult::TrackMuteChanged)
            }

            AppCommand::SetTrackSolo { id, solo } => {
                let track = self
                    .project
                    .get_track_mut(id)
                    .ok_or("Track does not exist")?;

                track.solo = solo;

                Ok(AppCommandResult::TrackSoloChanged)
            }

            AppCommand::SetTrackArmed { id, armed } => {
                let track = self
                    .project
                    .get_track_mut(id)
                    .ok_or("Track does not exist")?;

                track.armed = armed;

                Ok(AppCommandResult::TrackArmChanged)
            }
        }
    }

    pub fn state(&self) -> AppState {
        let tracks = self
            .project
            .tracks()
            .iter()
            .map(|track| {
                let devices = track
                    .devices
                    .iter()
                    .filter_map(|device_id| {
                        self.project
                            .get_device(*device_id)
                            .map(|device| DeviceState {
                                id: device_id.0,
                                name: device.info().name.clone(),
                            })
                    })
                    .collect::<Vec<_>>();

                TrackState {
                    id: track.id,
                    name: track.name.clone(),
                    track_type: track.track_type,
                    device_count: devices.len(),
                    devices,
                    height: track.height,
                    muted: track.muted,
                    solo: track.solo,
                    armed: track.armed,
                }
            })
            .collect();

        AppState::new(self.project.name.clone(), self.project.settings.bpm, tracks)
    }

    pub fn project(&self) -> &Project {
        &self.project
    }
}

// Tests
#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppCommandResult;
    use crate::tracks::{TrackId, TrackType};

    #[test]
    fn application_starts_with_empty_project() {
        let app = Application::new("Test Project");

        let state = app.state();

        assert_eq!(state.project_name, "Test Project");
        assert_eq!(state.bpm, 120.0);
        assert!(state.tracks.is_empty());
    }

    #[test]
    fn application_can_create_instrument_track() {
        let mut app = Application::new("Test Project");

        let result = app.execute(AppCommand::AddTrack {
            name: "Instrument 1".into(),
            track_type: TrackType::Instrument,
        });

        let id = match result.unwrap() {
            AppCommandResult::TrackCreated(id) => id,
            _ => panic!("Unexpected command result"),
        };

        let state = app.state();

        assert_eq!(state.tracks.len(), 1);
        assert_eq!(state.tracks[0].id, id);
        assert_eq!(state.tracks[0].name, "Instrument 1");
        assert_eq!(state.tracks[0].track_type, TrackType::Instrument);
    }

    #[test]
    fn application_can_create_audio_track() {
        let mut app = Application::new("Test Project");

        app.execute(AppCommand::AddTrack {
            name: "Audio 1".into(),
            track_type: TrackType::Audio,
        })
        .unwrap();

        let state = app.state();

        assert_eq!(state.tracks.len(), 1);
        assert_eq!(state.tracks[0].track_type, TrackType::Audio);
    }

    #[test]
    fn application_can_rename_track() {
        let mut app = Application::new("Test Project");

        let id = app.project.add_track("Old Name", TrackType::Instrument);

        app.execute(AppCommand::RenameTrack {
            id,
            name: "New Name".into(),
        })
        .unwrap();

        assert_eq!(app.state().tracks[0].name, "New Name");
    }

    #[test]
    fn application_can_remove_track() {
        let mut app = Application::new("Test Project");

        let id = app.project.add_track("Track 1", TrackType::Audio);

        app.execute(AppCommand::RemoveTrack { id }).unwrap();

        assert!(app.state().tracks.is_empty());
    }

    #[test]
    fn application_rejects_empty_track_name() {
        let mut app = Application::new("Test Project");

        let result = app.execute(AppCommand::AddTrack {
            name: "   ".into(),
            track_type: TrackType::Audio,
        });

        assert_eq!(result, Err("Track name cannot be empty"));
    }

    #[test]
    fn application_rejects_nonexistent_track() {
        let mut app = Application::new("Test Project");

        let result = app.execute(AppCommand::RemoveTrack { id: TrackId(999) });

        assert_eq!(result, Err("Track does not exist"));
    }

    #[test]
    fn application_can_add_oscillator_to_instrument_track() {
        let mut app = Application::new("Test Project");

        let track_id = app.project.add_track("Instrument 1", TrackType::Instrument);

        let result = app.execute(AppCommand::AddOscillatorToTrack { track_id });

        let device_id = match result.unwrap() {
            AppCommandResult::DeviceAdded(id) => id,
            _ => panic!("Unexpected command result"),
        };

        let track = app.project.get_track(track_id).unwrap();

        assert_eq!(track.devices, vec![device_id]);
        assert_eq!(track.devices.len(), 1);
        assert_eq!(app.project.devices().len(), 1);

        let device = app.project.get_device(device_id).unwrap();

        assert_eq!(device.info().name, "Oscillator");
    }

    #[test]
    fn application_rejects_oscillator_on_audio_track() {
        let mut app = Application::new("Test Project");

        let track_id = app.project.add_track("Audio 1", TrackType::Audio);

        let result = app.execute(AppCommand::AddOscillatorToTrack { track_id });

        assert_eq!(
            result,
            Err("Oscillator can only be added to instrument tracks")
        );

        assert_eq!(app.project.devices().len(), 0);
        assert!(app.project.get_track(track_id).unwrap().devices.is_empty());
    }

    #[test]
    fn application_rejects_oscillator_on_nonexistent_track() {
        let mut app = Application::new("Test Project");

        let result = app.execute(AppCommand::AddOscillatorToTrack {
            track_id: TrackId(999),
        });

        assert_eq!(result, Err("Track does not exist"));
        assert_eq!(app.project.devices().len(), 0);
    }

    #[test]
    fn new_track_has_default_height() {
        let mut app = Application::new("Test Project");

        app.execute(AppCommand::AddTrack {
            name: "Track 1".into(),
            track_type: TrackType::Audio,
        })
        .unwrap();

        assert_eq!(
            app.state().tracks[0].height,
            crate::tracks::Track::DEFAULT_HEIGHT
        );
    }

    #[test]
    fn application_can_change_track_height() {
        let mut app = Application::new("Test Project");

        let id = app.project.add_track("Track 1", TrackType::Audio);

        let result = app.execute(AppCommand::SetTrackHeight { id, height: 120.0 });

        assert_eq!(result, Ok(AppCommandResult::TrackHeightChanged));
        assert_eq!(app.state().tracks[0].height, 120.0);
    }

    #[test]
    fn application_rejects_invalid_track_height() {
        let mut app = Application::new("Test Project");

        let id = app.project.add_track("Track 1", TrackType::Audio);

        for height in [f32::NAN, f32::INFINITY, 20.0, 200.0] {
            let result = app.execute(AppCommand::SetTrackHeight { id, height });

            assert_eq!(result, Err("Track height is outside the allowed range"));
        }

        assert_eq!(
            app.state().tracks[0].height,
            crate::tracks::Track::DEFAULT_HEIGHT
        );
    }
}
