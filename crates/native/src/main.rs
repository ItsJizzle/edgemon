//! EdgeMon drawn natively with iced, docked with wlr-layer-shell.

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod cards;
#[cfg(target_os = "linux")]
mod controls;
#[cfg(target_os = "linux")]
mod icons;
#[cfg(target_os = "linux")]
mod media;

#[cfg(target_os = "linux")]
fn main() -> Result<(), iced_exwlshell::Error> {
    app::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("The native Phase 0 build is Linux only.");
}
