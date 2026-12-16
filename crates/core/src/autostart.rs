//! Starting EdgeMon when you log in: a small file the system reads. The file is
//! the setting, so there is nothing else to keep in step with it.
//!
//! A Mac reads `~/Library/LaunchAgents`, a Linux desktop `~/.config/autostart`,
//! and Windows a value under its `Run` key (`autostart_win.rs`).

use std::io;
use std::path::{Path, PathBuf};

use crate::install;

#[cfg(windows)]
#[path = "autostart_win.rs"]
mod win;

pub fn enabled(app_id: &str) -> bool {
    #[cfg(windows)]
    return win::enabled(app_id);
    #[cfg(not(windows))]
    file(app_id).is_some_and(|file| file.exists())
}

/// Takes effect at the next log in; nothing is started or stopped now.
pub fn set(app_id: &str, on: bool) -> io::Result<()> {
    #[cfg(windows)]
    return win::set(app_id, on);
    #[cfg(not(windows))]
    set_file(app_id, on)
}

#[cfg(not(windows))]
fn set_file(app_id: &str, on: bool) -> io::Result<()> {
    let missing = || io::Error::new(io::ErrorKind::NotFound, "no home folder or program path");
    let file = file(app_id).ok_or_else(missing)?;
    if on {
        let program = install::own_path().ok_or_else(missing)?;
        write(&file, &entry(app_id, &program))
    } else {
        remove(&file)
    }
}

/// A new download or a moved app should be what starts next time. Only a
/// packaged copy takes over, so running a build does not.
pub fn refresh(app_id: &str) {
    let Some(program) = install::own_path() else { return };
    if enabled(app_id) && packaged(&program) {
        if let Err(error) = set(app_id, true) {
            eprintln!("edgemon: start at login not updated: {error}");
        }
    }
}

fn packaged(program: &Path) -> bool {
    let path = program.to_string_lossy();
    // On Windows anything that is not a build in the source folder.
    let download = path.ends_with(".exe") && !path.contains(r"\target\");
    path.contains(".app/Contents/MacOS/") || path.ends_with(".AppImage") || download
}

#[cfg_attr(windows, allow(dead_code))]
fn file(app_id: &str) -> Option<PathBuf> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        Some(home()?.join("Library/LaunchAgents").join(format!("{app_id}.plist")))
    } else {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|folder| folder.is_absolute())
            .or_else(|| Some(home()?.join(".config")))?;
        Some(config.join("autostart").join(format!("{app_id}.desktop")))
    }
}

#[cfg_attr(windows, allow(dead_code))]
fn entry(app_id: &str, program: &Path) -> String {
    if cfg!(target_os = "macos") {
        launch_agent(app_id, program)
    } else {
        install::menu_entry(program, Path::new(app_id))
    }
}

/// The Mac's login item. `AssociatedBundleIdentifiers` makes System Settings
/// list it under EdgeMon's name rather than the program file's.
fn launch_agent(app_id: &str, program: &Path) -> String {
    let program = program
        .to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{app_id}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{program}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>LimitLoadToSessionType</key>
    <string>Aqua</string>
    <key>ProcessType</key>
    <string>Interactive</string>
    <key>AssociatedBundleIdentifiers</key>
    <string>{app_id}</string>
</dict>
</plist>
"#
    )
}

#[cfg_attr(windows, allow(dead_code))]
fn write(file: &Path, contents: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(file, contents)
}

/// Already gone counts as done.
#[cfg_attr(windows, allow(dead_code))]
fn remove(file: &Path) -> io::Result<()> {
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_login_item_starts_this_program() {
        let path = Path::new("/Apps & Tools/EdgeMon.app/Contents/MacOS/edgemon-native");
        let text = launch_agent("app.edgemon.Native", path);
        assert!(text.contains("<string>/Apps &amp; Tools/EdgeMon.app/Contents/MacOS/edgemon-native</string>"));
        assert!(text.contains("<key>RunAtLoad</key>\n    <true/>"));
        assert!(packaged(path));
        assert!(packaged(Path::new("/home/j/EdgeMon-x86_64.AppImage")));
        assert!(!packaged(Path::new("/home/j/edgemon/target/release/edgemon-native")));
        assert!(packaged(Path::new(r"C:\Apps\EdgeMon\EdgeMon.exe")));
        assert!(!packaged(Path::new(r"C:\edgemon\target\release\edgemon-native.exe")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_mac_accepts_the_login_item() {
        let file = std::env::temp_dir().join(format!("edgemon-{}.plist", std::process::id()));
        let program = Path::new("/Apps & <Tools>/EdgeMon.app/Contents/MacOS/edgemon-native");
        write(&file, &launch_agent("app.edgemon.Native", program)).unwrap();
        let check = std::process::Command::new("/usr/bin/plutil").arg("-lint").arg(&file).output();
        remove(&file).unwrap();
        assert!(check.unwrap().status.success());
    }

    #[test]
    fn switching_it_off_twice_is_fine() {
        let folder = std::env::temp_dir().join(format!("edgemon-autostart-{}", std::process::id()));
        let file = folder.join("sub/entry");
        write(&file, "hello").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "hello");
        remove(&file).unwrap();
        remove(&file).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
