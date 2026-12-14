//! EdgeMon drawn natively with iced. Docked with wlr-layer-shell on Linux, and
//! as a borderless window on macOS.

// Shared by both systems.
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod art;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod cards;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod controls;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod graph;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod icons;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod media;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod panel;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod shelf;
/// The GitHub page's pictures; see `scripts/showcase.py`.
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod showcase;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod strip;

#[cfg(target_os = "linux")]
mod app;

#[cfg(target_os = "macos")]
mod appkit;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod room;
#[cfg(target_os = "macos")]
mod shortcut;

#[cfg(target_os = "linux")]
fn main() -> Result<(), iced_exwlshell::Error> {
    app::run()
}

#[cfg(target_os = "macos")]
fn main() -> iced::Result {
    mac::run()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {
    eprintln!("EdgeMon does not run on this system yet.");
}
