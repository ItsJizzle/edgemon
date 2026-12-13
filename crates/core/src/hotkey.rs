//! Global hotkey through the XDG GlobalShortcuts portal, the Wayland way.
//! The app only suggests a key; the desktop asks the user and decides.

use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use ashpd::AppID;
use futures_util::StreamExt;

const SHORTCUT: &str = "toggle";

/// `app_id` must match an installed `<app_id>.desktop` file (scripts/run.sh writes it).
pub fn spawn<F>(app_id: &'static str, trigger: &'static str, on_press: F)
where
    F: Fn() + Send + 'static,
{
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(runtime) => runtime,
            Err(error) => return eprintln!("edgemon: hotkey unavailable: {error}"),
        };
        if let Err(error) = runtime.block_on(listen(app_id, trigger, on_press)) {
            eprintln!(
                "edgemon: hotkey unavailable: {error}\n\
                 edgemon: you can still bind the --toggle command in KDE's shortcut settings"
            );
        }
    });
}

async fn listen<F: Fn()>(app_id: &str, trigger: &str, on_press: F) -> ashpd::Result<()> {
    // Has to be the first portal call this program makes.
    ashpd::register_host_app(AppID::try_from(app_id)?).await?;

    let portal = GlobalShortcuts::new().await?;
    let session = portal.create_session(Default::default()).await?;
    let shortcut = NewShortcut::new(SHORTCUT, "Show or hide EdgeMon").preferred_trigger(trigger);
    let bound = portal
        .bind_shortcuts(&session, &[shortcut], None, Default::default())
        .await?
        .response()?;
    for shortcut in bound.shortcuts() {
        println!("edgemon: hotkey is {:?}", shortcut.trigger_description());
    }

    let mut presses = std::pin::pin!(portal.receive_activated().await?);
    while let Some(press) = presses.next().await {
        if press.shortcut_id() == SHORTCUT {
            on_press();
        }
    }
    println!("edgemon: the desktop ended the hotkey session");
    Ok(())
}
