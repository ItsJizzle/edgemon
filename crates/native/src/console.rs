//! Where printed messages go on Windows. EdgeMon has no console window of its
//! own: run from a terminal it prints there, and started from the desktop it
//! writes to `log.txt` beside the settings.

use std::fs::OpenOptions;
use std::os::windows::io::IntoRawHandle;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::System::Console::{
    AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE,
    STD_OUTPUT_HANDLE,
};

/// The log starts again once it is this large.
const LARGEST: u64 = 256 * 1024;

pub fn log_path() -> Option<PathBuf> {
    let config = edgemon_core::Config::path("native")?;
    Some(config.with_file_name("log.txt"))
}

pub fn set_up() {
    // SAFETY: only asks for and sets this process's standard handles.
    unsafe {
        let given = |which| {
            let handle = GetStdHandle(which);
            !handle.is_null() && handle != INVALID_HANDLE_VALUE
        };
        // Already sent to a file or another program.
        if given(STD_OUTPUT_HANDLE) || AttachConsole(ATTACH_PARENT_PROCESS) != 0 {
            return;
        }
        let Some(path) = log_path() else { return };
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        if std::fs::metadata(&path).is_ok_and(|file| file.len() > LARGEST) {
            let _ = std::fs::remove_file(&path);
        }
        if let Ok(file) = OpenOptions::new().create(true).append(true).open(path) {
            // Kept open for as long as the program runs.
            let handle = file.into_raw_handle() as _;
            SetStdHandle(STD_OUTPUT_HANDLE, handle);
            SetStdHandle(STD_ERROR_HANDLE, handle);
        }
    }
}
