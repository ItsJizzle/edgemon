//! The desktop's own colour picker, through the XDG Screenshot portal. On KDE
//! it is KWin that picks, so EdgeMon never sees the screen or the wallpaper
//! file: only the one colour clicked.

use ashpd::desktop::Color;

use crate::theme::Rgb;

/// Calls `done` with the colour clicked, or `None` if the pick was cancelled
/// or there is no picker.
pub fn pick<F>(done: F)
where
    F: FnOnce(Option<Rgb>) + Send + 'static,
{
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(runtime) => runtime,
            Err(error) => {
                eprintln!("edgemon: colour picker unavailable: {error}");
                return done(None);
            }
        };
        let picked = runtime.block_on(async { Color::pick().send().await?.response() });
        done(match picked {
            // The portal answers in sRGB, 0 to 1.
            Ok(c) => Some(Rgb::from_shares(c.red(), c.green(), c.blue())),
            Err(error) => {
                eprintln!("edgemon: no colour picked: {error}");
                None
            }
        });
    });
}
