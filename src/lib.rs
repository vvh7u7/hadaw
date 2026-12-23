pub mod app;
pub mod core;
pub mod devices;
mod dsp;
mod engine;
pub mod mixer;
pub mod offline;
mod scope;
pub mod tracks;
pub mod transport;

use app::{AppCommand, AppCommandResult, Application};
use devices::{DeviceId, MidiEvent, ParameterId, ParameterValue};
use engine::{Cmd, Engine};
use offline::OfflineAudioGraph;
use slint::{ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::time::Duration;
use std::{cell::RefCell, rc::Rc};
use tracks::TrackType;

slint::include_modules!();

fn update_track_list(ui: &MainWindow, app: &Application) {
    let state = app.state();

    let tracks: Vec<TrackView> = state
        .tracks
        .into_iter()
        .map(|track| {
            let track_type = match track.track_type {
                TrackType::Instrument => "Instrument",
                TrackType::Audio => "Audio",
                TrackType::Group => "Group",
            };

            TrackView {
                id: SharedString::from(track.id.0.to_string()),
                name: SharedString::from(track.name),
                track_type: SharedString::from(track_type),
                device_count: track.device_count as i32,
                height: track.height as f32,

                muted: track.muted,
                solo: track.solo,
                armed: track.armed,
                gain: track.gain,
            }
        })
        .collect();

    ui.set_tracks(ModelRc::from(Rc::new(VecModel::from(tracks))));
}

fn update_selected_track(ui: &MainWindow, app: &Application, selected_id: Option<u64>) {
    let Some(selected_id) = selected_id else {
        ui.set_selected_track_id(SharedString::default());
        ui.set_selected_track_name(SharedString::default());
        ui.set_selected_track_type(SharedString::default());
        ui.set_selected_track_device_count(0);
        ui.set_rename_text(SharedString::default());
        ui.set_selected_track_devices(ModelRc::from(Rc::new(VecModel::from(
            Vec::<DeviceView>::new(),
        ))));
        set_selected_device_view(ui, None);
        return;
    };

    let state = app.state();

    let Some(track) = state.tracks.iter().find(|track| track.id.0 == selected_id) else {
        return;
    };

    let track_type = match track.track_type {
        TrackType::Instrument => "Instrument",
        TrackType::Audio => "Audio",
        TrackType::Group => "Group",
    };

    ui.set_selected_track_id(SharedString::from(selected_id.to_string()));
    ui.set_selected_track_name(SharedString::from(track.name.clone()));
    ui.set_selected_track_type(SharedString::from(track_type));
    ui.set_selected_track_device_count(track.device_count as i32);
    ui.set_rename_text(SharedString::from(track.name.clone()));
    let devices: Vec<DeviceView> = track
        .devices
        .iter()
        .map(|device| DeviceView {
            id: SharedString::from(device.id.to_string()),
            name: SharedString::from(device.name.clone()),
            kind: SharedString::from(device.kind.clone()),
            is_poly_synth: device.is_poly_synth,
            waveform: device.waveform,
            frequency: device.frequency,
            amplitude: device.amplitude,
            transpose: device.transpose,
            volume: device.volume,
            attack: device.attack,
            decay: device.decay,
            sustain: device.sustain,
            release: device.release,
        })
        .collect();
    let current_device = ui.get_selected_device_id().to_string();
    let selected_device = devices
        .iter()
        .find(|device| device.id == current_device)
        .or_else(|| devices.first());
    set_selected_device_view(ui, selected_device);

    ui.set_selected_track_devices(ModelRc::from(Rc::new(VecModel::from(devices))));
}

fn ui_selected_track_id(ui: &MainWindow) -> Option<u64> {
    ui.get_selected_track_id().to_string().parse().ok()
}

fn ui_selected_device_id(ui: &MainWindow) -> Option<u64> {
    ui.get_selected_device_id().to_string().parse().ok()
}

fn set_selected_device_view(ui: &MainWindow, device: Option<&DeviceView>) {
    let Some(device) = device else {
        ui.set_selected_device_id(SharedString::default());
        ui.set_selected_device_name(SharedString::default());
        ui.set_selected_device_is_oscillator(false);
        ui.set_selected_device_is_poly_synth(false);
        ui.set_selected_device_waveform(0);
        ui.set_selected_device_frequency(440.0);
        ui.set_selected_device_amplitude(0.2);
        ui.set_selected_device_transpose(0.0);
        ui.set_selected_device_volume(0.2);
        ui.set_selected_device_attack(0.01);
        ui.set_selected_device_decay(0.12);
        ui.set_selected_device_sustain(0.7);
        ui.set_selected_device_release(0.25);
        return;
    };

    ui.set_selected_device_id(device.id.clone());
    ui.set_selected_device_name(device.name.clone());
    ui.set_selected_device_is_oscillator(device.name == "Oscillator");
    ui.set_selected_device_is_poly_synth(device.is_poly_synth);
    ui.set_selected_device_waveform(device.waveform);
    ui.set_selected_device_frequency(device.frequency);
    ui.set_selected_device_amplitude(device.amplitude);
    ui.set_selected_device_transpose(device.transpose);
    ui.set_selected_device_volume(device.volume);
    ui.set_selected_device_attack(device.attack);
    ui.set_selected_device_decay(device.decay);
    ui.set_selected_device_sustain(device.sustain);
    ui.set_selected_device_release(device.release);
}

fn queue_graph(engine: &Rc<RefCell<Engine>>, app: &Application) -> Result<(), &'static str> {
    let spec = engine.borrow().process_spec();
    let graph = OfflineAudioGraph::new(app.project(), app.mixer().clone(), spec)?;
    engine
        .borrow_mut()
        .send(Cmd::InstallGraph(Box::new(graph)))
        .map_err(|_| "Audio command queue is full")
}

fn update_mix_state(engine: &Rc<RefCell<Engine>>, app: &Application, track_id: u64) {
    if let Some(track) = app
        .state()
        .tracks
        .iter()
        .find(|track| track.id.0 == track_id)
    {
        let _ = engine
            .borrow_mut()
            .send(Cmd::SetTrackMixState(track.id, track.muted, track.solo));
    }
}

fn apply_device_parameter(
    app: &mut Application,
    engine: &Rc<RefCell<Engine>>,
    track_id: u64,
    device_id: u64,
    parameter_id: ParameterId,
    value: ParameterValue,
) {
    if app
        .execute(AppCommand::SetDeviceParameter {
            track_id: tracks::TrackId(track_id),
            device_id: DeviceId(device_id),
            parameter_id,
            value: value.clone(),
        })
        .is_ok()
    {
        let _ = engine.borrow_mut().send(Cmd::SetDeviceParameter(
            tracks::TrackId(track_id),
            DeviceId(device_id),
            parameter_id,
            value,
        ));
    }
}

pub fn run() {
    let ui = MainWindow::new().unwrap();

    let application = Rc::new(RefCell::new(Application::new("Project 01")));
    let initial_application = application.clone();
    let engine = Rc::new(RefCell::new(
        Engine::start_with_graph(move |spec| {
            let app = initial_application.borrow();
            OfflineAudioGraph::new(app.project(), app.mixer().clone(), spec)
        })
        .expect("audio init"),
    ));

    let timer = Timer::default();

    // Oscilloscope update
    let weak_ui = ui.as_weak();
    let scope_engine = engine.clone();

    timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
        let Some(ui) = weak_ui.upgrade() else {
            return;
        };

        scope_engine.borrow_mut().reclaim_retired();

        let mut buffer = [0.0_f32; 2048];

        let count = scope_engine.borrow_mut().read_scope_samples(&mut buffer);

        if count == 0 {
            return;
        }

        let points: Vec<f32> = buffer[..count].iter().step_by(3).copied().collect();

        ui.set_scope_samples(ModelRc::from(Rc::new(VecModel::from(points))));
    });

    // Transport
    let e = engine.clone();

    ui.on_toggle(move |playing| {
        let _ = e.borrow_mut().send(Cmd::Play(playing));
    });

    let e = engine.clone();
    ui.on_stop(move || {
        let _ = e.borrow_mut().send(Cmd::Stop);
    });

    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();
    ui.on_master_gain_changed(move |gain| {
        let mut app = app.borrow_mut();
        if app.execute(AppCommand::SetMasterGain { gain }).is_ok() {
            let actual_gain = app.mixer().master_gain();
            let _ = e.borrow_mut().send(Cmd::SetMasterGain(actual_gain));
            if let Some(ui) = weak_ui.upgrade() {
                ui.set_master_gain(actual_gain);
            }
        }
    });

    // Tempo
    let app = application.clone();
    let weak_ui = ui.as_weak();

    ui.on_tempo_changed(move |bpm| {
        let mut app = app.borrow_mut();

        let _ = app.execute(AppCommand::SetBpm { bpm: bpm as f64 });

        // Always restore the authoritative value from Application.
        let current_bpm = app.state().bpm as f32;

        if let Some(ui) = weak_ui.upgrade() {
            ui.set_tempo(current_bpm);
        }
    });

    // Time Signature
    let app = application.clone();
    let weak_ui = ui.as_weak();

    ui.on_time_signature_changed(move |numerator, denominator| {
        let mut app = app.borrow_mut();

        // Convert Slint integers to Rust values safely.
        let (Ok(numerator), Ok(denominator)) = (u8::try_from(numerator), u8::try_from(denominator))
        else {
            return;
        };

        // Apply the requested time signature.
        let _ = app.execute(AppCommand::SetTimeSignature {
            numerator,
            denominator,
        });

        // Always synchronize UI with the authoritative Application state.
        let state = app.state();

        if let Some(ui) = weak_ui.upgrade() {
            ui.set_time_signature_numerator(state.time_signature_numerator as i32);
            ui.set_time_signature_denominator(state.time_signature_denominator as i32);
        }
    });

    // Track Selection
    let app = application.clone();
    let weak_ui = ui.as_weak();

    ui.on_select_track(move |id| {
        let Ok(id) = id.parse::<u64>() else {
            return;
        };

        if let Some(ui) = weak_ui.upgrade() {
            let app = app.borrow();
            update_selected_track(&ui, &app, Some(id));
        }
    });

    let app = application.clone();
    let weak_ui = ui.as_weak();
    ui.on_select_device(move |value| {
        let (Some(ui), Ok(device_id)) = (weak_ui.upgrade(), value.parse::<u64>()) else {
            return;
        };
        let Some(track_id) = ui_selected_track_id(&ui) else {
            return;
        };
        let app = app.borrow();
        let belongs_to_track = app
            .project()
            .get_track(tracks::TrackId(track_id))
            .is_some_and(|track| track.devices.contains(&DeviceId(device_id)));
        if belongs_to_track {
            ui.set_selected_device_id(SharedString::from(device_id.to_string()));
            update_selected_track(&ui, &app, Some(track_id));
        }
    });

    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();
    ui.on_frequency_changed(move |frequency| {
        let Some(ui) = weak_ui.upgrade() else {
            return;
        };
        if let (Some(track), Some(device)) = (ui_selected_track_id(&ui), ui_selected_device_id(&ui))
        {
            let mut app = app.borrow_mut();
            apply_device_parameter(
                &mut app,
                &e,
                track,
                device,
                devices::oscillator::FREQUENCY_PARAMETER,
                ParameterValue::Float(frequency),
            );
            update_selected_track(&ui, &app, Some(track));
        }
    });

    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();
    ui.on_amplitude_changed(move |amplitude| {
        let Some(ui) = weak_ui.upgrade() else {
            return;
        };
        if let (Some(track), Some(device)) = (ui_selected_track_id(&ui), ui_selected_device_id(&ui))
        {
            let mut app = app.borrow_mut();
            apply_device_parameter(
                &mut app,
                &e,
                track,
                device,
                devices::oscillator::AMPLITUDE_PARAMETER,
                ParameterValue::Float(amplitude),
            );
            update_selected_track(&ui, &app, Some(track));
        }
    });

    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();
    ui.on_waveform_changed(move |waveform| {
        let Some(ui) = weak_ui.upgrade() else {
            return;
        };
        let (Some(track), Some(device)) = (ui_selected_track_id(&ui), ui_selected_device_id(&ui))
        else {
            return;
        };
        let is_synth = app
            .borrow()
            .project()
            .get_device(DeviceId(device))
            .is_some_and(|item| item.info().name == "Poly Synth");
        let choice = match (is_synth, waveform.as_str()) {
            (_, "Sine") => 0,
            (true, "Saw") => 1,
            (true, "Square") => 2,
            (false, "Square") => 1,
            (false, "Saw") => 2,
            (_, "Triangle") => 3,
            _ => 0,
        };
        let parameter_id = if is_synth {
            devices::poly_synth::SYNTH_WAVEFORM
        } else {
            devices::oscillator::WAVEFORM_PARAMETER
        };
        let mut app = app.borrow_mut();
        apply_device_parameter(
            &mut app,
            &e,
            track,
            device,
            parameter_id,
            ParameterValue::Choice(choice),
        );
        update_selected_track(&ui, &app, Some(track));
    });

    // Rename Track
    let app = application.clone();
    let weak_ui = ui.as_weak();

    ui.on_rename_track(move |name| {
        let Some(ui) = weak_ui.upgrade() else {
            return;
        };
        let Some(id) = ui_selected_track_id(&ui) else {
            return;
        };

        let mut app = app.borrow_mut();

        let result = app.execute(AppCommand::RenameTrack {
            id: tracks::TrackId(id),
            name: name.to_string(),
        });

        if result.is_ok() {
            update_track_list(&ui, &app);
        }
        update_selected_track(&ui, &app, Some(id));
    });

    // Add Oscillator
    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();

    ui.on_add_oscillator(move || {
        let Some(ui) = weak_ui.upgrade() else {
            return;
        };
        let Some(id) = ui_selected_track_id(&ui) else {
            return;
        };

        let mut app = app.borrow_mut();

        let result = app.execute(AppCommand::AddOscillatorToTrack {
            track_id: tracks::TrackId(id),
        });

        if let Ok(AppCommandResult::DeviceAdded(device_id)) = result {
            let _ = queue_graph(&e, &app);
            update_track_list(&ui, &app);
            ui.set_selected_device_id(SharedString::from(device_id.0.to_string()));
            update_selected_track(&ui, &app, Some(id));
        }
    });

    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();
    ui.on_add_poly_synth(move || {
        let Some(ui) = weak_ui.upgrade() else {
            return;
        };
        let Some(id) = ui_selected_track_id(&ui) else {
            return;
        };
        let mut app = app.borrow_mut();
        if let Ok(AppCommandResult::DeviceAdded(device_id)) =
            app.execute(AppCommand::AddPolySynthToTrack {
                track_id: tracks::TrackId(id),
            })
        {
            let _ = queue_graph(&e, &app);
            update_track_list(&ui, &app);
            ui.set_selected_device_id(SharedString::from(device_id.0.to_string()));
            update_selected_track(&ui, &app, Some(id));
        }
    });

    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();
    ui.on_remove_device(move |value| {
        let Some(ui) = weak_ui.upgrade() else {
            return;
        };
        let Ok(device_id) = value.parse::<u64>() else {
            return;
        };
        let mut app = app.borrow_mut();
        if app
            .execute(AppCommand::RemoveDevice {
                id: DeviceId(device_id),
            })
            .is_ok()
        {
            let _ = queue_graph(&e, &app);
            update_track_list(&ui, &app);
            update_selected_track(&ui, &app, ui_selected_track_id(&ui));
        }
    });

    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();
    ui.on_synth_parameter_changed(move |parameter, value| {
        let Some(ui) = weak_ui.upgrade() else {
            return;
        };
        let (Some(track), Some(device)) = (ui_selected_track_id(&ui), ui_selected_device_id(&ui))
        else {
            return;
        };
        let parameter_id = ParameterId(parameter as u32);
        let value = if parameter_id == devices::poly_synth::SYNTH_WAVEFORM {
            ParameterValue::Choice(value as usize)
        } else {
            ParameterValue::Float(value)
        };
        let mut app = app.borrow_mut();
        apply_device_parameter(&mut app, &e, track, device, parameter_id, value);
        update_selected_track(&ui, &app, Some(track));
    });

    let e = engine.clone();
    let weak_ui = ui.as_weak();
    ui.on_note_event(move |note, pressed| {
        let Some(ui) = weak_ui.upgrade() else {
            return;
        };
        let (Some(track), Some(device), Ok(note)) = (
            ui_selected_track_id(&ui),
            ui_selected_device_id(&ui),
            u8::try_from(note),
        ) else {
            return;
        };
        let event = if pressed {
            MidiEvent::NoteOn {
                note,
                velocity: 100,
            }
        } else {
            MidiEvent::NoteOff { note }
        };
        let _ = e
            .borrow_mut()
            .send(Cmd::Midi(tracks::TrackId(track), DeviceId(device), event));
    });

    // Add Instrument Track
    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();

    ui.on_add_instrument_track(move || {
        let mut app = app.borrow_mut();

        let count = app
            .state()
            .tracks
            .iter()
            .filter(|track| track.track_type == TrackType::Instrument)
            .count()
            + 1;

        let result = app.execute(AppCommand::AddTrack {
            name: format!("Instrument {count}"),
            track_type: TrackType::Instrument,
        });

        if let Ok(AppCommandResult::TrackCreated(track_id)) = result
            && let Some(ui) = weak_ui.upgrade()
        {
            let _ = queue_graph(&e, &app);
            update_track_list(&ui, &app);
            update_selected_track(&ui, &app, Some(track_id.0));
        }
    });

    // Add Audio Track
    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();

    ui.on_add_audio_track(move || {
        let mut app = app.borrow_mut();

        let count = app
            .state()
            .tracks
            .iter()
            .filter(|track| track.track_type == TrackType::Audio)
            .count()
            + 1;

        let result = app.execute(AppCommand::AddTrack {
            name: format!("Audio {count}"),
            track_type: TrackType::Audio,
        });

        if let Ok(AppCommandResult::TrackCreated(track_id)) = result
            && let Some(ui) = weak_ui.upgrade()
        {
            let _ = queue_graph(&e, &app);
            update_track_list(&ui, &app);
            update_selected_track(&ui, &app, Some(track_id.0));
        }
    });

    // Remove Track
    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();

    ui.on_remove_track(move |id| {
        let Some(ui) = weak_ui.upgrade() else {
            return;
        };
        let Ok(id) = id.parse::<u64>() else {
            return;
        };

        let mut app = app.borrow_mut();

        let result = app.execute(AppCommand::RemoveTrack {
            id: tracks::TrackId(id),
        });

        if result.is_ok() {
            let selected = if ui_selected_track_id(&ui) == Some(id) {
                app.state().tracks.first().map(|track| track.id.0)
            } else {
                ui_selected_track_id(&ui)
            };

            let _ = queue_graph(&e, &app);
            update_track_list(&ui, &app);
            update_selected_track(&ui, &app, selected);
        }
    });

    // Set Track Height
    let app = application.clone();
    let weak_ui = ui.as_weak();

    ui.on_set_track_height(move |id, height| {
        let Ok(id) = id.parse::<u64>() else {
            return;
        };

        let mut app = app.borrow_mut();

        let result = app.execute(AppCommand::SetTrackHeight {
            id: tracks::TrackId(id),
            height,
        });

        if result.is_ok()
            && let Some(ui) = weak_ui.upgrade()
        {
            update_track_list(&ui, &app);
        }
    });

    // Set Track Mute
    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();

    ui.on_set_track_muted(move |id, muted| {
        let Ok(id) = id.parse::<u64>() else {
            return;
        };

        let mut app = app.borrow_mut();

        let result = app.execute(AppCommand::SetTrackMuted {
            id: tracks::TrackId(id),
            muted,
        });

        if result == Ok(AppCommandResult::TrackMuteChanged)
            && let Some(ui) = weak_ui.upgrade()
        {
            update_mix_state(&e, &app, id);
            update_track_list(&ui, &app);
        }
    });

    // Set Track Solo
    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();

    ui.on_set_track_solo(move |id, solo| {
        let Ok(id) = id.parse::<u64>() else {
            return;
        };

        let mut app = app.borrow_mut();

        let result = app.execute(AppCommand::SetTrackSolo {
            id: tracks::TrackId(id),
            solo,
        });

        if result == Ok(AppCommandResult::TrackSoloChanged)
            && let Some(ui) = weak_ui.upgrade()
        {
            update_mix_state(&e, &app, id);
            update_track_list(&ui, &app);
        }
    });

    let app = application.clone();
    let e = engine.clone();
    let weak_ui = ui.as_weak();
    ui.on_set_track_gain(move |id, gain| {
        let Ok(id) = id.parse::<u64>() else {
            return;
        };
        let mut app = app.borrow_mut();
        if app
            .execute(AppCommand::SetTrackGain {
                id: tracks::TrackId(id),
                gain,
            })
            .is_ok()
        {
            let actual_gain = app
                .mixer()
                .channel_for_track(tracks::TrackId(id))
                .map(|channel| channel.gain())
                .unwrap_or(gain);
            let _ = e
                .borrow_mut()
                .send(Cmd::SetTrackGain(tracks::TrackId(id), actual_gain));
            if let Some(ui) = weak_ui.upgrade() {
                update_track_list(&ui, &app);
            }
        }
    });

    // Set Track Arm
    let app = application.clone();
    let weak_ui = ui.as_weak();

    ui.on_set_track_armed(move |id, armed| {
        let Ok(id) = id.parse::<u64>() else {
            return;
        };

        let mut app = app.borrow_mut();

        let result = app.execute(AppCommand::SetTrackArmed {
            id: tracks::TrackId(id),
            armed,
        });

        if result == Ok(AppCommandResult::TrackArmChanged)
            && let Some(ui) = weak_ui.upgrade()
        {
            update_track_list(&ui, &app);
        }
    });

    // Initial UI state
    {
        let app = application.borrow();
        let state = app.state();

        ui.set_tempo(app.state().bpm as f32);
        ui.set_master_gain(app.state().master_gain);

        ui.set_time_signature_numerator(state.time_signature_numerator as i32);
        ui.set_time_signature_denominator(state.time_signature_denominator as i32);

        update_track_list(&ui, &app);
    }

    ui.run().unwrap();
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    slint::android::init(app).unwrap();
    run();
}
