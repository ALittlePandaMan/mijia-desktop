#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
fn main() {
    #[cfg(windows)]
    if let Some(code) = mijia_desktop::notifications::worker_argument() {
        std::process::exit(code);
    }
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--telemetry-build-digest")) {
        if let Some(digest) = option_env!("MIJIA_TELEMETRY_PAYLOAD_SHA256") {
            println!("{digest}");
            return;
        }
        std::process::exit(2);
    }
    #[cfg(windows)]
    if let Some(code) = mijia_desktop::app_update::portable::helper_argument() {
        std::process::exit(code);
    }
    mijia_desktop::run();
}
