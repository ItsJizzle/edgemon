//! The Windows side of `ipc.rs`: a named pipe that only this computer can
//! reach, named for the user's desktop session.

use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::io::FromRawHandle;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, WaitNamedPipeW, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;

use crate::command::Command;
use crate::win::wide;

fn name(variant: &str) -> String {
    let mut session = 0;
    // SAFETY: fills in the number for this process.
    unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
    let user = std::env::var("USERNAME").unwrap_or_default();
    let user: String = user.chars().filter(|c| c.is_alphanumeric()).collect();
    format!(r"\\.\pipe\edgemon-{variant}-{session}-{user}")
}

/// True if a running copy took the command.
pub fn send(variant: &str, command: Command) -> bool {
    let path = name(variant);
    for _ in 0..20 {
        match std::fs::OpenOptions::new().write(true).open(&path) {
            Ok(mut pipe) => return writeln!(pipe, "{}", command.to_wire()).is_ok(),
            // It is there, and busy with another caller.
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                let path = wide(&path);
                // SAFETY: the name is null terminated.
                unsafe { WaitNamedPipeW(path.as_ptr(), 500) };
            }
            Err(_) => return false,
        }
    }
    false
}

fn instance(path: &[u16], first: bool) -> io::Result<HANDLE> {
    let first = if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
    // SAFETY: the name is null terminated; the default security lets only this
    // user and administrators write.
    let pipe = unsafe {
        CreateNamedPipeW(
            path.as_ptr(),
            PIPE_ACCESS_INBOUND | first,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            0,
            1024,
            0,
            std::ptr::null(),
        )
    };
    if pipe == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        Ok(pipe)
    }
}

pub fn serve<F>(variant: &str, on_command: F) -> io::Result<()>
where
    F: Fn(Command) + Send + 'static,
{
    let path = wide(&name(variant));
    let mut waiting = instance(&path, true)? as usize;
    std::thread::spawn(move || loop {
        let pipe = waiting as HANDLE;
        // SAFETY: a handle made by `instance` and not yet closed. A caller who
        // came in before the call counts as connected, also one who has already
        // written and gone: what they wrote is still there to read.
        let connected = unsafe {
            ConnectNamedPipe(pipe, std::ptr::null_mut()) != 0
                || matches!(GetLastError(), ERROR_PIPE_CONNECTED | ERROR_NO_DATA)
        };
        // The next one is made before this one goes, so there is always one.
        let next = instance(&path, false);
        if connected {
            // SAFETY: the file now owns the handle and closes it.
            let file = unsafe { std::fs::File::from_raw_handle(pipe.cast()) };
            let mut line = String::new();
            if BufReader::new(file).read_line(&mut line).is_ok() {
                if let Some(command) = Command::from_wire(&line) {
                    on_command(command);
                }
            }
        } else {
            // SAFETY: not handed to a file, so closed here.
            unsafe { CloseHandle(pipe) };
        }
        match next {
            Ok(next) => waiting = next as usize,
            Err(error) => {
                eprintln!("edgemon: commands like --toggle stopped working: {error}");
                return;
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn a_command_reaches_the_running_copy() {
        let variant = format!("test-{}", std::process::id());
        assert!(!send(&variant, Command::Toggle), "nothing is running yet");
        let (sender, heard) = channel();
        serve(&variant, move |command| {
            let _ = sender.send(command);
        })
        .expect("a pipe");
        assert!(serve(&variant, |_| {}).is_err(), "only one copy may listen");
        for command in [Command::Toggle, Command::Menu, Command::Quit] {
            assert!(send(&variant, command));
            assert_eq!(heard.recv_timeout(Duration::from_secs(5)), Ok(command));
        }
    }
}
