//! A problem report: what this computer is and what EdgeMon can read on it,
//! saved to the desktop for the person to send on. Nothing is sent anywhere.

use std::path::PathBuf;

use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// How much of the log goes in, counted from its end.
const LOG: usize = 16 * 1024;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The desktop, which may not be where the user's folder suggests.
fn desktop() -> Option<PathBuf> {
    // SAFETY: the returned text ends in a zero and is freed here.
    unsafe {
        let mut path = std::ptr::null_mut();
        let found = SHGetKnownFolderPath(&FOLDERID_Desktop, 0, std::ptr::null_mut(), &mut path);
        let text = (found == 0 && !path.is_null()).then(|| {
            let length = (0..).take_while(|i| *path.add(*i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(path, length))
        });
        CoTaskMemFree(path.cast_const().cast());
        text.map(PathBuf::from)
    }
}

/// The last part of a text file, if there is one.
fn tail(path: Option<PathBuf>) -> String {
    let text = path.and_then(|path| std::fs::read_to_string(path).ok()).unwrap_or_default();
    let mut from = text.len().saturating_sub(LOG);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    text[from..].to_string()
}

fn text() -> String {
    let settings = edgemon_core::Config::path("native");
    format!(
        "EdgeMon {} problem report\n\n{}\nScreens:\n{}\n\nSettings:\n{}\n\nLog:\n{}\n",
        env!("CARGO_PKG_VERSION"),
        edgemon_core::system_report(),
        crate::win32::describe_screens().join("\n"),
        tail(settings),
        tail(crate::console::log_path()),
    )
}

/// Save the report and open it.
pub fn write() {
    let folder = desktop().unwrap_or_else(std::env::temp_dir);
    let path = folder.join("EdgeMon-report.txt");
    // Windows line endings, so it reads well in any editor.
    let text = text().replace("\r\n", "\n").replace('\n', "\r\n");
    if let Err(error) = std::fs::write(&path, text) {
        eprintln!("edgemon: could not save the report: {error}");
        return;
    }
    println!("edgemon: report saved to {}", path.display());
    // Tests only want the file.
    if std::env::args().any(|arg| arg == "--quiet") {
        return;
    }
    let (open, path) = (wide("open"), wide(&path.to_string_lossy()));
    // SAFETY: both strings end in a zero and outlive the call.
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            open.as_ptr(),
            path.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}
