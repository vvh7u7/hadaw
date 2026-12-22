pub mod app;
pub mod core;
pub mod devices;
mod dsp;
mod engine;
pub mod mixer;
mod scope;
pub mod tracks;
pub mod transport;

use app::{AppCommand, AppCommandResult, Application};
//use devices::DeviceId;
use dsp::oscillator::Waveform;
use engine::{Cmd, Engine};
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
        })
        .collect();

    ui.set_selected_track_devices(ModelRc::from(Rc::new(VecModel::from(devices))));
}

pub fn run() {
    let ui = MainWindow::new().unwrap();

    let engine = Rc::new(RefCell::new(Engine::start().expect("audio init")));
    let application = Rc::new(RefCell::new(Application::new("Project 01")));
    let selected_track_id = Rc::new(RefCell::new(None::<u64>));

    let timer = Timer::default();

    // Oscilloscope update
    let weak_ui = ui.as_weak();
    let scope_engine = engine.clone();

    timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
        let Some(ui) = weak_ui.upgrade() else {
            return;
        };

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
        e.borrow_mut().send(Cmd::Play(playing));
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

    // Oscillator controls
    let e = engine.clone();

    // Track Selection
    let selected = selected_track_id.clone();
    let app = application.clone();
    let weak_ui = ui.as_weak();

    ui.on_select_track(move |id| {
        let Ok(id) = id.parse::<u64>() else {
            return;
        };

        *selected.borrow_mut() = Some(id);

        if let Some(ui) = weak_ui.upgrade() {
            let app = app.borrow();
            update_selected_track(&ui, &app, Some(id));
        }
    });

    ui.on_frequency_changed(move |frequency| {
        e.borrow_mut().send(Cmd::SetFreq(frequency));
    });

    let e = engine.clone();

    ui.on_amplitude_changed(move |amplitude| {
        e.borrow_mut().send(Cmd::SetAmplitude(amplitude));
    });

    let e = engine.clone();

    ui.on_waveform_changed(move |waveform| {
        let waveform = match waveform.as_str() {
            "Sine" => Waveform::Sine,
            "Square" => Waveform::Square,
            "Saw" => Waveform::Saw,
            "Triangle" => Waveform::Triangle,
            _ => Waveform::Sine,
        };

        e.borrow_mut().send(Cmd::SetWaveform(waveform));
    });

    // Rename Track
    let app = application.clone();
    let selected = selected_track_id.clone();
    let weak_ui = ui.as_weak();

    ui.on_rename_track(move |name| {
        let Some(id) = *selected.borrow() else {
            return;
        };

        let mut app = app.borrow_mut();

        let result = app.execute(AppCommand::RenameTrack {
            id: tracks::TrackId(id),
            name: name.to_string(),
        });

        if let Some(ui) = weak_ui.upgrade() {
            if result.is_ok() {
                update_track_list(&ui, &app);
            }

            // Refresh Inspector.
            // Also restores the previous name if validation failed.
            update_selected_track(&ui, &app, Some(id));
        }
    });

    // Add Oscillator
    let app = application.clone();
    let selected = selected_track_id.clone();
    let weak_ui = ui.as_weak();

    ui.on_add_oscillator(move || {
        let Some(id) = *selected.borrow() else {
            return;
        };

        let mut app = app.borrow_mut();

        let result = app.execute(AppCommand::AddOscillatorToTrack {
            track_id: tracks::TrackId(id),
        });

        if result.is_ok()
            && let Some(ui) = weak_ui.upgrade()
        {
            update_track_list(&ui, &app);
            update_selected_track(&ui, &app, Some(id));
        }
    });

    // Add Instrument Track
    let app = application.clone();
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

        if result.is_ok()
            && let Some(ui) = weak_ui.upgrade()
        {
            update_track_list(&ui, &app);
        }
    });

    // Add Audio Track
    let app = application.clone();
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

        if result.is_ok()
            && let Some(ui) = weak_ui.upgrade()
        {
            update_track_list(&ui, &app);
        }
    });

    // Remove Track
    let app = application.clone();
    let selected = selected_track_id.clone();
    let weak_ui = ui.as_weak();

    ui.on_remove_track(move |id| {
        let Ok(id) = id.parse::<u64>() else {
            return;
        };

        let mut app = app.borrow_mut();

        let result = app.execute(AppCommand::RemoveTrack {
            id: tracks::TrackId(id),
        });

        if result.is_ok() {
            let mut selected = selected.borrow_mut();

            if *selected == Some(id) {
                *selected = None;
            }

            if let Some(ui) = weak_ui.upgrade() {
                update_selected_track(&ui, &app, *selected);
                update_track_list(&ui, &app);
            }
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
            update_track_list(&ui, &app);
        }
    });

    // Set Track Solo
    let app = application.clone();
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
            update_track_list(&ui, &app);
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
