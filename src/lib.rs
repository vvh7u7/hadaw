mod engine;
mod dsp;
mod scope;

use engine::{Cmd, Engine};
use dsp::oscillator::Waveform;
use std::{cell::RefCell, rc::Rc};
use slint::{ModelRc, Timer, TimerMode, VecModel};
use std::time::Duration;

slint::include_modules!();

pub fn run() {
    let ui = MainWindow::new().unwrap();

    let engine = Rc::new(RefCell::new(
        Engine::start().expect("audio init")
    ));

    let timer = Timer::default();

    let weak_ui = ui.as_weak();
    let scope_engine = engine.clone();

    timer.start(
        TimerMode::Repeated,
        Duration::from_millis(33),
        move || {
            let Some(ui) = weak_ui.upgrade() else {
                return;
            };

            let mut buffer = [0.0_f32; 2048];

            let count = scope_engine
                .borrow_mut()
                .read_scope_samples(&mut buffer);

            if count == 0 {
                return;
            }

            let points: Vec<f32> = buffer[..count]
                .iter()
                .step_by(3)
                .copied()
                .collect();

            ui.set_scope_samples(
                ModelRc::from(Rc::new(VecModel::from(points)))
            );
        },
    );

    let e = engine.clone();
    ui.on_toggle(move |playing| {
        e.borrow_mut().send(Cmd::Play(playing));
    });

    let e = engine.clone();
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

    ui.run().unwrap();
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    slint::android::init(app).unwrap();
    run();
}
