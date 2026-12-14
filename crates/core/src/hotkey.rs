//! Global hotkey through the XDG GlobalShortcuts portal, the Wayland way.
//! The app only suggests a key; the desktop asks the user and decides. So the
//! menu can only show the key, and open the desktop's own window to change it.

use std::sync::Mutex;

use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use ashpd::AppID;
use futures_util::stream::{self, StreamExt};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

const SHORTCUT: &str = "toggle";

/// What the desktop has said about the key.
#[derive(Debug, Clone, Default)]
pub struct Status {
    /// The key as the desktop words it; `None` if it has not given one.
    pub keys: Option<String>,
    /// Whether the desktop can be asked to show its window for changing it.
    pub changeable: bool,
}

static STATUS: Mutex<Status> = Mutex::new(Status { keys: None, changeable: false });
/// Asks from the menu, on their way to the hotkey's thread.
static ASKS: Mutex<Option<UnboundedSender<()>>> = Mutex::new(None);

pub fn status() -> Status {
    STATUS.lock().map(|status| status.clone()).unwrap_or_default()
}

/// Open the desktop's window for this app's shortcuts.
pub fn configure() {
    if let Some(asks) = ASKS.lock().ok().and_then(|slot| slot.clone()) {
        let _ = asks.send(());
    }
}

fn keep(words: &str) {
    if let Ok(mut status) = STATUS.lock() {
        status.keys = Some(words.to_string()).filter(|words| !words.is_empty());
    }
}

enum Event {
    Pressed(String),
    Changed(Option<String>),
    Configure,
}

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
        keep(shortcut.trigger_description());
    }
    // The window for changing keys arrived in version 2 of the interface.
    if let Ok(mut status) = STATUS.lock() {
        status.changeable = portal.version() >= 2;
    }
    let (sender, mut asks) = unbounded_channel();
    if let Ok(mut slot) = ASKS.lock() {
        *slot = Some(sender);
    }

    let presses = portal.receive_activated().await?;
    let presses = presses.map(|press| Event::Pressed(press.shortcut_id().to_string()));
    let changes = portal.receive_shortcuts_changed().await?.map(|change| {
        let ours = change.shortcuts().iter().find(|shortcut| shortcut.id() == SHORTCUT);
        Event::Changed(ours.map(|shortcut| shortcut.trigger_description().to_string()))
    });
    let asks = stream::poll_fn(move |context| asks.poll_recv(context)).map(|()| Event::Configure);
    let mut events = std::pin::pin!(stream::select(presses, stream::select(changes, asks)));
    while let Some(event) = events.next().await {
        match event {
            Event::Pressed(id) if id == SHORTCUT => on_press(),
            Event::Pressed(_) => {}
            Event::Changed(Some(words)) => keep(&words),
            Event::Changed(None) => {}
            Event::Configure => {
                if let Err(error) =
                    portal.configure_shortcuts(&session, None, Default::default()).await
                {
                    eprintln!("edgemon: the desktop would not open its shortcut window: {error}");
                }
            }
        }
    }
    println!("edgemon: the desktop ended the hotkey session");
    Ok(())
}
