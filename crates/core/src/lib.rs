//! Settings, commands, the hotkey and the sensors. No drawing code lives here.

pub mod autostart;
pub mod command;
pub mod config;
pub mod controller;
#[cfg(target_os = "linux")]
pub mod coolercontrol;
pub mod fans;
pub mod history;
#[cfg(target_os = "linux")]
pub mod hotkey;
// The Mac build only needs part of it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod install;
pub mod ipc;
pub mod media;
#[cfg(target_os = "linux")]
pub mod mpris;
#[cfg(target_os = "linux")]
pub mod picker;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub mod mac_media;
#[cfg(windows)]
mod win;
#[cfg(windows)]
pub mod win_media;
pub mod sensors;
pub mod theme;

pub use command::{Command, Page};
pub use config::{Config, Edge};
pub use controller::{Controller, Effect};

/// What a build needs to know to run.
pub struct Launch {
    pub controller: Controller,
    pub mock: bool,
}

const HELP: &str = "\
Options (with EdgeMon already running, these control it):
  --toggle        hide or show the strip
  --menu          open or close the menu
  --page NAME     open a menu page: cards, themes, position or settings
  --show, --hide
  --dock SIDE     left, right, top or bottom
  --edge          move to the next side
  --pin           switch between docked and floating
  --reserve       reserve screen space on/off (docked only)
  --size          next thickness
  --screen        next monitor
  --dial NAME     next reading on a dial: cpu, gpu, ram, vram or disk
  --card NAME     show or hide a card: clock, media, cpu, gpu, ram, vram,
                  disk, network, fans, uptime, processes or apps (Mac)
  --graph NAME    a card as a line graph, or back: cpu, gpu, ram, vram, disk,
                  network or fans
  --theme         next theme
  --pick WHICH    wallpaper theme: pick its main or second colour
  --details       extra readings under the dials, on/off
  --auto-hide     Mac: hide while a window covers the strip, on/off
  --centre        cards in the middle of the strip, on/off
  --clock         the clock in 24 or 12 hours (or click it)
  --boost         fan boost on/off (needs CoolerControl set up)
  --fan-auto      boost by itself when hot, on/off
  --next-fan-mode switch to your next CoolerControl Mode
  --fan-restore   end a boost left on by a crash
  --card-up NAME  move a card one place earlier
  --quit
  --mock          fake readings (only when starting)
  --sensors       print the readings once and exit
  --report        Windows: save a problem report to the desktop";

/// Read the command line. If EdgeMon is already running, pass the command to it
/// and return `None` (the caller should just exit).
pub fn start(variant: &str) -> Option<Launch> {
    let mut args = std::env::args().skip(1);
    let mut mock = false;
    let mut command = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--mock" => mock = true,
            #[cfg(target_os = "linux")]
            "--fan-restore" => {
                if let Err(error) = coolercontrol::restore(variant) {
                    eprintln!("edgemon: could not undo the fan boost: {error}");
                    std::process::exit(1);
                }
                return None;
            }
            "--sensors" => {
                print_sensors();
                return None;
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return None;
            }
            other => {
                let name = other.trim_start_matches("--");
                let value = match name {
                    "dock" | "dial" | "graph" | "card" | "card-up" | "pick" | "thickness"
                    | "screen-number" | "page" => args.next(),
                    _ => None,
                };
                command = Command::parse(name, value.as_deref());
                if command.is_none() {
                    eprintln!("Unknown option: {other}\n\n{HELP}");
                    return None;
                }
            }
        }
    }

    // A bare second launch just shows the running strip.
    if ipc::send(variant, command.unwrap_or(Command::Show)) {
        return None;
    }
    if command == Some(Command::Quit) {
        println!("EdgeMon ({variant}) is not running.");
        return None;
    }

    let mut controller = Controller::load(variant);
    if let Some(command) = command {
        if !matches!(command, Command::Toggle | Command::Hide) {
            controller.apply(command, &[]);
        }
    }
    Some(Launch { controller, mock })
}

/// What a problem report says about this computer and its readings. Song
/// titles are left out: they are nobody's business.
#[cfg(windows)]
pub fn system_report() -> String {
    format!(
        "{}\nGraphics: {:#?}\n{:#?}\nA music or video player found: {}\n",
        win::version(),
        win::graphics(),
        win::Win::new().read_once(),
        win_media::read_once().is_some(),
    )
}

/// Two samples a second apart, so load and power have something to average.
fn print_sensors() {
    #[cfg(not(windows))]
    {
        let mut source = sensors::source(false);
        source.read(true);
        std::thread::sleep(std::time::Duration::from_secs(1));
        println!("{:#?}", source.read(true));
    }
    #[cfg(windows)]
    {
        println!("Graphics: {:#?}", win::graphics());
        // Waits for LibreHardwareMonitor, which answers on its own thread.
        println!("{:#?}", win::Win::new().read_once());
    }
    #[cfg(target_os = "linux")]
    println!("Playing: {:#?}", mpris::read_once());
    #[cfg(target_os = "macos")]
    println!("Playing: {:#?}", mac_media::read_once());
    #[cfg(windows)]
    println!("Playing: {:#?}", win_media::read_once());
}

/// Start listening for `--toggle` and friends, and for the global hotkey.
pub fn serve<F>(variant: &'static str, app_id: &'static str, trigger: &'static str, send: F)
where
    F: Fn(Command) + Clone + Send + 'static,
{
    if let Err(error) = ipc::serve(variant, send.clone()) {
        eprintln!("edgemon: commands like --toggle will not work: {error}");
    }
    #[cfg(target_os = "linux")]
    {
        // Before the hotkey: KDE wants the menu entry to exist when it is asked.
        install::add_to_menu(app_id);
        hotkey::spawn(app_id, trigger, move || send(Command::Toggle));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (app_id, trigger, send);
}
