use std::sync::atomic::{AtomicBool, Ordering};

static VERBOSE: AtomicBool = AtomicBool::new(false);

pub fn set_verbose(v: bool) {
    VERBOSE.store(v, Ordering::Relaxed);
}

pub fn log(message: impl AsRef<str>) {
    println!("[unreal-zed-lib] {}", message.as_ref());
}

pub fn debug(message: impl AsRef<str>) {
    if VERBOSE.load(Ordering::Relaxed) {
        println!("[unreal-zed-lib:debug] {}", message.as_ref());
    }
}

pub fn error(message: impl AsRef<str>) {
    eprintln!("[unreal-zed-lib] ERROR: {}", message.as_ref());
}
