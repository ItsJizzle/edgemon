//! EdgeMon drawn by a web page inside Tauri.

#[cfg(target_os = "linux")]
mod layer;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use edgemon_core::cpu;
use edgemon_core::{Command, Controller, Effect};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

const VARIANT: &str = "tauri";
const APP_ID: &str = "app.edgemon.Tauri";
// Not Ctrl+Alt+T: KDE already uses that for Konsole.
const TRIGGER: &str = "CTRL+ALT+y";

struct Shared {
    controller: Mutex<Controller>,
    /// Label of the window on screen, `None` while hidden.
    window: Mutex<Option<String>>,
    opened: AtomicU32,
    load: Mutex<f32>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Serialize, Clone)]
struct View {
    edge: &'static str,
    vertical: bool,
    pinned: bool,
    reserve: bool,
    thickness: u32,
    load: f32,
}

#[tauri::command]
fn get_state(app: AppHandle) -> View {
    let shared = app.state::<Shared>();
    let config = lock(&shared.controller).config.clone();
    let load = *lock(&shared.load);
    View {
        edge: config.edge.name(),
        vertical: config.edge.is_vertical(),
        pinned: config.pinned,
        reserve: config.reserve,
        thickness: config.thickness,
        load,
    }
}

/// A button in the page. Async so the window it came from can be replaced safely.
#[tauri::command]
async fn act(app: AppHandle, name: String) {
    if let Some(command) = Command::parse(&name, None) {
        dispatch(&app, command);
    }
}

fn dispatch(app: &AppHandle, command: Command) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || apply(&handle, command));
}

/// Main thread only.
fn apply(app: &AppHandle, command: Command) {
    #[cfg(target_os = "linux")]
    let screens = layer::screens();
    #[cfg(not(target_os = "linux"))]
    let screens: Vec<String> = Vec::new();

    let effect = lock(&app.state::<Shared>().controller).apply(command, &screens);
    let result = match effect {
        Effect::Nothing => Ok(()),
        Effect::Show => open(app),
        Effect::Hide => close(app),
        Effect::Rebuild => close(app).and_then(|()| open(app)),
        Effect::Quit => {
            app.exit(0);
            Ok(())
        }
    };
    if let Err(error) = result {
        eprintln!("edgemon: window error: {error}");
    }
}

/// Each open uses a new label, so it never collides with one still closing.
fn open(app: &AppHandle) -> tauri::Result<()> {
    let shared = app.state::<Shared>();
    let config = lock(&shared.controller).config.clone();
    let label = format!("strip-{}", shared.opened.fetch_add(1, Ordering::Relaxed));
    let (width, height) = config.float_size();

    let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
        .title("EdgeMon")
        .visible(false)
        .focused(false)
        .decorations(!config.pinned)
        .resizable(!config.pinned)
        .inner_size(width.into(), height.into())
        .build()?;

    #[cfg(target_os = "linux")]
    if config.pinned && !layer::dock(&window.gtk_window()?, &config) {
        eprintln!("edgemon: this desktop has no layer-shell, so the strip cannot dock");
    }

    window.show()?;
    *lock(&shared.window) = Some(label);
    Ok(())
}

fn close(app: &AppHandle) -> tauri::Result<()> {
    let label = lock(&app.state::<Shared>().window).take();
    match label.and_then(|label| app.get_webview_window(&label)) {
        // Destroying the window, not just hiding it, stops the page's own work.
        Some(window) => window.destroy(),
        None => Ok(()),
    }
}

/// Reads the load once a second, but only while the strip is on screen.
fn sample(app: AppHandle, mock: bool) {
    std::thread::spawn(move || {
        let mut source = cpu::source(mock);
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let shared = app.state::<Shared>();
            let Some(label) = lock(&shared.window).clone() else {
                continue;
            };
            let load = source.percent();
            *lock(&shared.load) = load;
            let _ = app.emit_to(label.as_str(), "load", load);
        }
    });
}

fn main() {
    let Some(launch) = edgemon_core::start(VARIANT) else {
        return;
    };
    let mock = launch.mock;

    tauri::Builder::default()
        .manage(Shared {
            controller: Mutex::new(launch.controller),
            window: Mutex::new(None),
            opened: AtomicU32::new(0),
            load: Mutex::new(0.0),
        })
        .invoke_handler(tauri::generate_handler![get_state, act])
        .setup(move |app| {
            let handle = app.handle().clone();
            open(&handle)?;
            sample(handle.clone(), mock);
            edgemon_core::serve(VARIANT, APP_ID, TRIGGER, move |command| {
                dispatch(&handle, command)
            });
            Ok(())
        })
        // Closed by the user or the desktop, not by us: treat it as hidden.
        .on_window_event(|window, event| {
            if let WindowEvent::Destroyed = event {
                let shared = window.state::<Shared>();
                let mut current = lock(&shared.window);
                if current.as_deref() == Some(window.label()) {
                    *current = None;
                    lock(&shared.controller).visible = false;
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("EdgeMon could not start")
        .run(|_app, event| {
            // Keep running while hidden; only `app.exit` (Quit) ends the program.
            if let RunEvent::ExitRequested { code: None, api, .. } = event {
                api.prevent_exit();
            }
        });
}
