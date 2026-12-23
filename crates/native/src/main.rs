//! EdgeMon drawn natively with iced. Docked with wlr-layer-shell on Linux, and
//! as a borderless window on macOS and Windows.
// No console window behind the app. `--help` and the like still print.
#![cfg_attr(windows, windows_subsystem = "windows")]

// Shared by both systems.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod art;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod apps;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod cards;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod controls;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod graph;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod icons;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod media;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod panel;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod shelf;
/// The GitHub page's pictures; see `scripts/showcase.py`.
#[cfg(all(test, any(target_os = "linux", target_os = "macos", windows)))]
mod showcase;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod strip;

#[cfg(target_os = "linux")]
mod app;

#[cfg(any(target_os = "macos", windows))]
mod desktop;
#[cfg(any(target_os = "macos", windows))]
mod shortcut;

#[cfg(target_os = "macos")]
mod appkit;
#[cfg(target_os = "macos")]
mod dodge;
#[cfg(target_os = "macos")]
mod room;
#[cfg(target_os = "macos")]
mod running;

#[cfg(windows)]
mod console;
#[cfg(windows)]
mod report;
#[cfg(windows)]
mod win32;

#[cfg(target_os = "linux")]
fn main() -> Result<(), iced_exwlshell::Error> {
    app::run()
}

#[cfg(target_os = "macos")]
fn main() -> iced::Result {
    desktop::run()
}

#[cfg(windows)]
fn main() -> iced::Result {
    console::set_up();
    if std::env::args().any(|arg| arg == "--report") {
        report::write();
        return Ok(());
    }
    let result = desktop::run();
    if let Err(error) = &result {
        eprintln!("edgemon: could not start: {error}");
    }
    result
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn main() {
    eprintln!("EdgeMon does not run on this system yet.");
}
