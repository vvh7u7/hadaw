mod engine;
use engine::{Cmd, Engine};
use std::{cell::RefCell, rc::Rc};

slint::include_modules!();

#[allow(dead_code)]
fn run_app() {
    let ui = MainWindow::new().unwrap();
    let engine = Rc::new(RefCell::new(Engine::start().expect("audio init")));

    let e = engine.clone();
    ui.on_toggle(move |on| e.borrow_mut().send(Cmd::Play(on)));

    ui.run().unwrap();
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    slint::android::init(app).unwrap();
    run_app();
}