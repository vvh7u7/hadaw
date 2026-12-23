use crate::core::Project;

use super::commands::{AppCommand, AppCommandResult};
use super::state::{AppState, DeviceState, TrackState};
use crate::devices::oscillator::{AMPLITUDE_PARAMETER, FREQUENCY_PARAMETER, WAVEFORM_PARAMETER};
use crate::devices::poly_synth::*;
use crate::devices::{OscillatorDevice, ParameterValue, PolySynthDevice};
use crate::mixer::{Mixer, TrackMixState};
use crate::tracks::TrackType;

fn float_value(value: Option<ParameterValue>, default: f32) -> f32 {
    match value {
        Some(ParameterValue::Float(value)) => value,
        _ => default,
    }
}

pub struct Application {
    project: Project,
    mixer: Mixer,
}

impl Application {
    pub fn new(project_name: impl Into<String>) -> Self {
        Self::with_sample_rate(project_name, 48_000.0).expect("Default sample rate must be valid")
    }

    pub fn mixer(&self) -> &Mixer {
        &self.mixer
    }

    pub fn with_sample_rate(
        project_name: impl Into<String>,
        sample_rate: f32,
    ) -> Result<Self, &'static str> {
        Ok(Self {
            project: Project::new(project_name),
            mixer: Mixer::new(&[], sample_rate)?,
        })
    }

    fn sync_mixer(&mut self) -> Result<(), &'static str> {
        let track_ids: Vec<_> = self.project.tracks().iter().map(|track| track.id).collect();

        self.mixer.sync_tracks(&track_ids)
    }

    /// Returns mute/solo states in the same order as mixer channels.
    pub fn track_mix_states(&self) -> Vec<TrackMixState> {
        self.project
            .tracks()
            .iter()
            .map(|track| TrackMixState::new(track.id, track.muted, track.solo))
            .collect()
    }

    pub fn execute(&mut self, command: AppCommand) -> Result<AppCommandResult, &'static str> {
        match command {
            AppCommand::AddTrack { name, track_type } => {
                if name.trim().is_empty() {
                    return Err("Track name cannot be empty");
                }

                let id = self.project.add_track(name, track_type);
                self.sync_mixer()?;

                Ok(AppCommandResult::TrackCreated(id))
            }

            AppCommand::RemoveTrack { id } => {
                self.project
                    .remove_track(id)
                    .ok_or("Track does not exist")?;

                self.sync_mixer()?;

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

            AppCommand::SetTrackGain { id, gain } => {
                // Check that the project track exists.
                if self.project.get_track(id).is_none() {
                    return Err("Track does not exist");
                }

                // Find the corresponding mixer channel.
                let channel = self
                    .mixer
                    .channel_for_track_mut(id)
                    .ok_or("Mixer channel does not exist")?;

                channel.set_gain(gain)?;

                Ok(AppCommandResult::TrackGainChanged)
            }

            AppCommand::SetMasterGain { gain } => {
                self.mixer.set_master_gain(gain)?;
                Ok(AppCommandResult::MasterGainChanged)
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

            AppCommand::AddPolySynthToTrack { track_id } => {
                let track = self
                    .project
                    .get_track(track_id)
                    .ok_or("Track does not exist")?;
                if track.track_type != TrackType::Instrument {
                    return Err("Synth can only be added to instrument tracks");
                }
                let device_id = self.project.register_device(PolySynthDevice::new())?;
                self.project.add_device_to_track(track_id, device_id)?;
                Ok(AppCommandResult::DeviceAdded(device_id))
            }

            AppCommand::RemoveDevice { id } => {
                self.project
                    .remove_device(id)
                    .ok_or("Device does not exist")?;
                Ok(AppCommandResult::DeviceRemoved)
            }

            AppCommand::SetDeviceParameter {
                track_id,
                device_id,
                parameter_id,
                value,
            } => {
                let track = self
                    .project
                    .get_track(track_id)
                    .ok_or("Track does not exist")?;
                if !track.devices.contains(&device_id) {
                    return Err("Device is not assigned to track");
                }
                self.project
                    .get_device_mut(device_id)
                    .ok_or("Device does not exist")?
                    .set_parameter(parameter_id, value)?;
                Ok(AppCommandResult::DeviceParameterChanged)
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

            AppCommand::SetBpm { bpm } => {
                self.project.settings.set_bpm(bpm)?;

                Ok(AppCommandResult::BpmChanged)
            }

            AppCommand::SetTimeSignature {
                numerator,
                denominator,
            } => {
                self.project
                    .settings
                    .set_time_signature(numerator, denominator)?;

                Ok(AppCommandResult::TimeSignatureChanged)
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
                        self.project.get_device(*device_id).map(|device| {
                            let value = |id| device.get_parameter(id);
                            DeviceState {
                                id: device_id.0,
                                name: device.info().name.clone(),
                                kind: format!("{:?}", device.info().kind),
                                is_poly_synth: device.info().name == "Poly Synth",
                                waveform: match value(if device.info().name == "Poly Synth" {
                                    SYNTH_WAVEFORM
                                } else {
                                    WAVEFORM_PARAMETER
                                }) {
                                    Some(ParameterValue::Choice(v)) => v as i32,
                                    _ => 0,
                                },
                                frequency: float_value(value(FREQUENCY_PARAMETER), 440.0),
                                amplitude: float_value(value(AMPLITUDE_PARAMETER), 0.2),
                                transpose: float_value(value(SYNTH_TRANSPOSE), 0.0),
                                volume: float_value(value(SYNTH_VOLUME), 0.2),
                                attack: float_value(value(SYNTH_ATTACK), 0.01),
                                decay: float_value(value(SYNTH_DECAY), 0.12),
                                sustain: float_value(value(SYNTH_SUSTAIN), 0.7),
                                release: float_value(value(SYNTH_RELEASE), 0.25),
                            }
                        })
                    })
                    .collect::<Vec<_>>();

                TrackState {
                    id: track.id,
                    name: track.name.clone(),
                    track_type: track.track_type,
                    device_count: devices.len(),
                    devices,
                    gain: self
                        .mixer
                        .channel_for_track(track.id)
                        .map(|channel| channel.gain())
                        .unwrap_or(1.0),
                    height: track.height,
                    muted: track.muted,
                    solo: track.solo,
                    armed: track.armed,
                }
            })
            .collect();

        AppState::new(
            self.project.name.clone(),
            self.project.settings.bpm,
            self.project.settings.time_signature.numerator,
            self.project.settings.time_signature.denominator,
            self.mixer.master_gain(),
            tracks,
        )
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
        assert_eq!(state.time_signature_numerator, 4);
        assert_eq!(state.time_signature_denominator, 4);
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
    fn application_can_add_and_remove_poly_synth() {
        let mut app = Application::new("Test Project");
        let track_id = app.project.add_track("Instrument", TrackType::Instrument);
        let device_id = match app
            .execute(AppCommand::AddPolySynthToTrack { track_id })
            .unwrap()
        {
            AppCommandResult::DeviceAdded(id) => id,
            other => panic!("Unexpected result: {other:?}"),
        };
        assert_eq!(app.project.devices().len(), 1);
        assert!(app.state().tracks[0].devices[0].is_poly_synth);

        assert_eq!(
            app.execute(AppCommand::RemoveDevice { id: device_id }),
            Ok(AppCommandResult::DeviceRemoved)
        );
        assert!(app.project.devices().is_empty());
        assert!(app.project.get_track(track_id).unwrap().devices.is_empty());
    }

    #[test]
    fn application_updates_poly_synth_parameter() {
        let mut app = Application::new("Test Project");
        let track_id = app.project.add_track("Instrument", TrackType::Instrument);
        let device_id = match app
            .execute(AppCommand::AddPolySynthToTrack { track_id })
            .unwrap()
        {
            AppCommandResult::DeviceAdded(id) => id,
            _ => panic!("Unexpected result"),
        };
        app.execute(AppCommand::SetDeviceParameter {
            track_id,
            device_id,
            parameter_id: SYNTH_VOLUME,
            value: ParameterValue::Float(0.65),
        })
        .unwrap();
        assert_eq!(app.state().tracks[0].devices[0].volume, 0.65);
    }

    #[test]
    fn application_state_keeps_device_order_and_oscillator_values() {
        let mut app = Application::new("Test Project");
        let track_id = app.project.add_track("Instrument", TrackType::Instrument);
        let oscillator_id = match app
            .execute(AppCommand::AddOscillatorToTrack { track_id })
            .unwrap()
        {
            AppCommandResult::DeviceAdded(id) => id,
            _ => panic!("Unexpected result"),
        };
        app.execute(AppCommand::SetDeviceParameter {
            track_id,
            device_id: oscillator_id,
            parameter_id: FREQUENCY_PARAMETER,
            value: ParameterValue::Float(880.0),
        })
        .unwrap();
        app.execute(AppCommand::SetDeviceParameter {
            track_id,
            device_id: oscillator_id,
            parameter_id: AMPLITUDE_PARAMETER,
            value: ParameterValue::Float(0.65),
        })
        .unwrap();
        let synth_id = match app
            .execute(AppCommand::AddPolySynthToTrack { track_id })
            .unwrap()
        {
            AppCommandResult::DeviceAdded(id) => id,
            _ => panic!("Unexpected result"),
        };

        let devices = &app.state().tracks[0].devices;
        assert_eq!(devices[0].id, oscillator_id.0);
        assert_eq!(devices[0].frequency, 880.0);
        assert_eq!(devices[0].amplitude, 0.65);
        assert_eq!(devices[1].id, synth_id.0);
    }

    #[test]
    fn removing_track_removes_unshared_devices() {
        let mut app = Application::new("Test Project");
        let track_id = app.project.add_track("Instrument", TrackType::Instrument);
        app.execute(AppCommand::AddPolySynthToTrack { track_id })
            .unwrap();
        app.execute(AppCommand::RemoveTrack { id: track_id })
            .unwrap();
        assert!(app.project.devices().is_empty());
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

    #[test]
    fn application_can_change_project_bpm() {
        let mut app = Application::new("Test Project");

        let result = app.execute(AppCommand::SetBpm { bpm: 128.5 });

        assert_eq!(result, Ok(AppCommandResult::BpmChanged));
        assert_eq!(app.state().bpm, 128.5);
    }

    #[test]
    fn application_rejects_invalid_project_bpm() {
        let mut app = Application::new("Test Project");

        for bpm in [f64::NAN, f64::INFINITY, 19.0, 1000.0] {
            let result = app.execute(AppCommand::SetBpm { bpm });

            assert!(result.is_err());
        }

        assert_eq!(app.state().bpm, 120.0);
    }

    #[test]
    fn application_can_change_time_signature() {
        let mut app = Application::new("Test Project");

        let result = app.execute(AppCommand::SetTimeSignature {
            numerator: 3,
            denominator: 4,
        });

        assert_eq!(result, Ok(AppCommandResult::TimeSignatureChanged));

        assert_eq!(app.project.settings.time_signature.numerator, 3);
        assert_eq!(app.project.settings.time_signature.denominator, 4);
    }

    #[test]
    fn application_rejects_invalid_time_signature() {
        let mut app = Application::new("Test Project");

        for (numerator, denominator) in [(0, 4), (33, 4), (4, 0), (4, 3), (4, 64)] {
            let result = app.execute(AppCommand::SetTimeSignature {
                numerator,
                denominator,
            });

            assert!(result.is_err());
        }

        assert_eq!(app.project.settings.time_signature.numerator, 4);
        assert_eq!(app.project.settings.time_signature.denominator, 4);
    }

    #[test]
    fn application_state_contains_updated_time_signature() {
        let mut app = Application::new("Test Project");

        app.execute(AppCommand::SetTimeSignature {
            numerator: 7,
            denominator: 8,
        })
        .unwrap();

        let state = app.state();

        assert_eq!(state.time_signature_numerator, 7);
        assert_eq!(state.time_signature_denominator, 8);
    }

    #[test]
    fn application_starts_with_empty_mixer() {
        let app = Application::new("Test Project");

        assert_eq!(app.mixer().channel_count(), 0);
    }

    #[test]
    fn adding_track_creates_mixer_channel() {
        let mut app = Application::new("Test Project");

        let id = match app
            .execute(AppCommand::AddTrack {
                name: "Track 1".into(),
                track_type: TrackType::Instrument,
            })
            .unwrap()
        {
            AppCommandResult::TrackCreated(id) => id,
            _ => panic!("Unexpected command result"),
        };

        assert_eq!(app.mixer().channel_count(), 1);
        assert!(app.mixer().channel_for_track(id).is_some());
    }

    #[test]
    fn removing_track_removes_mixer_channel() {
        let mut app = Application::new("Test Project");

        let id = app.project.add_track("Track 1", TrackType::Audio);
        app.sync_mixer().unwrap();

        app.execute(AppCommand::RemoveTrack { id }).unwrap();

        assert_eq!(app.mixer().channel_count(), 0);
        assert!(app.mixer().channel_for_track(id).is_none());
    }

    #[test]
    fn application_can_change_track_gain() {
        let mut app = Application::new("Test Project");

        let id = app.project.add_track("Track 1", TrackType::Audio);
        app.sync_mixer().unwrap();

        let result = app.execute(AppCommand::SetTrackGain { id, gain: 0.5 });

        assert_eq!(result, Ok(AppCommandResult::TrackGainChanged));
        assert_eq!(app.mixer().channel_for_track(id).unwrap().gain(), 0.5);
    }

    #[test]
    fn application_can_change_master_gain() {
        let mut app = Application::new("Test Project");

        assert_eq!(
            app.execute(AppCommand::SetMasterGain { gain: 0.5 }),
            Ok(AppCommandResult::MasterGainChanged)
        );
        assert_eq!(app.mixer().master_gain(), 0.5);
        assert_eq!(app.state().master_gain, 0.5);
    }

    #[test]
    fn application_rejects_gain_for_nonexistent_track() {
        let mut app = Application::new("Test Project");

        let result = app.execute(AppCommand::SetTrackGain {
            id: TrackId(999),
            gain: 0.5,
        });

        assert_eq!(result, Err("Track does not exist"));
    }

    #[test]
    fn application_rejects_non_finite_track_gain() {
        let mut app = Application::new("Test Project");

        let id = app.project.add_track("Track 1", TrackType::Audio);
        app.sync_mixer().unwrap();

        for gain in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let result = app.execute(AppCommand::SetTrackGain { id, gain });

            assert_eq!(result, Err("Channel gain must be finite"));
        }

        assert_eq!(app.mixer().channel_for_track(id).unwrap().gain(), 1.0);
    }

    #[test]
    fn application_clamps_track_gain_to_supported_range() {
        let mut app = Application::new("Test Project");

        let id = app.project.add_track("Track 1", TrackType::Audio);
        app.sync_mixer().unwrap();

        app.execute(AppCommand::SetTrackGain { id, gain: 3.0 })
            .unwrap();

        assert_eq!(app.mixer().channel_for_track(id).unwrap().gain(), 2.0);
    }

    #[test]
    fn track_mix_states_reflect_project_track_states() {
        let mut app = Application::new("Test Project");

        let first = match app
            .execute(AppCommand::AddTrack {
                name: "Track 1".into(),
                track_type: TrackType::Instrument,
            })
            .unwrap()
        {
            AppCommandResult::TrackCreated(id) => id,
            _ => panic!("Unexpected command result"),
        };

        let second = match app
            .execute(AppCommand::AddTrack {
                name: "Track 2".into(),
                track_type: TrackType::Audio,
            })
            .unwrap()
        {
            AppCommandResult::TrackCreated(id) => id,
            _ => panic!("Unexpected command result"),
        };

        app.execute(AppCommand::SetTrackMuted {
            id: first,
            muted: true,
        })
        .unwrap();

        app.execute(AppCommand::SetTrackSolo {
            id: second,
            solo: true,
        })
        .unwrap();

        let states = app.track_mix_states();

        assert_eq!(states.len(), 2);

        assert_eq!(states[0].track_id, first);
        assert!(states[0].muted);
        assert!(!states[0].solo);

        assert_eq!(states[1].track_id, second);
        assert!(!states[1].muted);
        assert!(states[1].solo);
    }

    #[test]
    fn track_mix_states_follow_project_track_order() {
        let mut app = Application::new("Test Project");

        let first = app
            .execute(AppCommand::AddTrack {
                name: "Track 1".into(),
                track_type: TrackType::Instrument,
            })
            .unwrap();

        let second = app
            .execute(AppCommand::AddTrack {
                name: "Track 2".into(),
                track_type: TrackType::Audio,
            })
            .unwrap();

        let first_id = match first {
            AppCommandResult::TrackCreated(id) => id,
            _ => panic!("Unexpected command result"),
        };

        let second_id = match second {
            AppCommandResult::TrackCreated(id) => id,
            _ => panic!("Unexpected command result"),
        };

        let states = app.track_mix_states();

        assert_eq!(states[0].track_id, first_id);
        assert_eq!(states[1].track_id, second_id);
    }
}
