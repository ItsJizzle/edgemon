//! What a downloaded AppImage does for itself that `scripts/run.sh` does for a
//! build: know its own path, and put itself in the application menu.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

const ICON: &[u8] = include_bytes!("../../../assets/icon.png");

/// The program that starts EdgeMon again. Inside an AppImage the running file
/// is in a temporary folder that vanishes with the app, so it is the AppImage.
pub fn own_path() -> Option<PathBuf> {
    let running = std::env::current_exe().ok()?;
    Some(appimage_of(&running).unwrap_or_else(|| {
        // After a rebuild the running program's own path ends in " (deleted)".
        let path = running.to_string_lossy();
        PathBuf::from(path.trim_end_matches(" (deleted)"))
    }))
}

fn appimage_of(running: &Path) -> Option<PathBuf> {
    pick(running, std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR"))
}

/// Another program that is an AppImage passes these variables on to what it
/// starts, so they only count if the running file is inside that folder.
fn pick(running: &Path, appimage: Option<OsString>, folder: Option<OsString>) -> Option<PathBuf> {
    let folder = folder.filter(|folder| !folder.is_empty())?;
    running.starts_with(folder).then(|| appimage.map(PathBuf::from))?
}

/// Add EdgeMon and its icon to the menu. Only from an AppImage.
pub fn add_to_menu(app_id: &str) {
    let Ok(running) = std::env::current_exe() else { return };
    let Some(appimage) = appimage_of(&running) else { return };
    let Some(data) = data_folder() else { return };
    let icon = data.join(format!("icons/hicolor/512x512/apps/{app_id}.png"));
    let entry = data.join(format!("applications/{app_id}.desktop"));
    let text = menu_entry(&appimage, &icon);
    let written = write_if_changed(&icon, ICON).and_then(|()| write_if_changed(&entry, text.as_bytes()));
    if let Err(error) = written {
        eprintln!("edgemon: could not add EdgeMon to the menu: {error}");
    }
}

fn data_folder() -> Option<PathBuf> {
    let set = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    set.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")))
}

pub(crate) fn menu_entry(program: &Path, icon: &Path) -> String {
    // The menu entry rules: quote the path, escape what quotes do not cover, and
    // double any percent sign.
    let mut quoted = String::new();
    for c in program.to_string_lossy().chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push_str("\\\\");
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=EdgeMon\nComment=Edge-docked system monitor\n\
         Exec=\"{quoted}\"\nIcon={}\nTerminal=false\nCategories=System;Monitor;\n",
        icon.display()
    )
}

fn write_if_changed(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|old| old == contents) {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Option<OsString> {
        Some(value.into())
    }

    #[test]
    fn an_appimage_is_started_by_its_own_file() {
        let inside = Path::new("/tmp/.mount_Edge/usr/bin/edgemon-native");
        let found = pick(inside, text("/home/j/EdgeMon.AppImage"), text("/tmp/.mount_Edge"));
        assert_eq!(found, Some("/home/j/EdgeMon.AppImage".into()));
    }

    #[test]
    fn another_apps_variables_are_ignored() {
        let build = Path::new("/home/j/edgemon/target/release/edgemon-native");
        assert_eq!(pick(build, text("/opt/Editor.AppImage"), text("/tmp/.mount_Editor")), None);
        assert_eq!(pick(build, text("/opt/Editor.AppImage"), text("")), None);
        assert_eq!(pick(build, None, None), None);
    }

    #[test]
    fn the_menu_entry_quotes_awkward_paths() {
        let entry = menu_entry(Path::new("/home/j/My Apps/50% $x.AppImage"), Path::new("/i.png"));
        assert!(entry.contains("Exec=\"/home/j/My Apps/50%% \\\\$x.AppImage\"\n"), "{entry}");
        assert!(entry.contains("Icon=/i.png\n"));
    }
}
