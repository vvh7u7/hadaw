mod engine;
mod dsp;

use engine::{Cmd, Engine};
use dsp::oscillator::Waveform;
use std::{cell::RefCell, rc::Rc};

slint::include_modules!();

pub fn run() {
    let ui = MainWindow::new().unwrap();

    let engine = Rc::new(RefCell::new(
        Engine::start().expect("audio init")
    ));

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
