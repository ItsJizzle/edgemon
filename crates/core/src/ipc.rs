//! A second launch such as `--toggle` talks to the running copy over a local socket.

use crate::command::Command;

#[cfg(unix)]
mod unix {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;

    use super::Command;

    fn socket(variant: &str) -> PathBuf {
        std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("edgemon-{variant}.sock"))
    }

    /// True if a running copy took the command.
    pub fn send(variant: &str, command: Command) -> bool {
        match UnixStream::connect(socket(variant)) {
            Ok(mut stream) => writeln!(stream, "{}", command.to_wire()).is_ok(),
            Err(_) => false,
        }
    }

    pub fn serve<F>(variant: &str, on_command: F) -> std::io::Result<()>
    where
        F: Fn(Command) + Send + 'static,
    {
        let path = socket(variant);
        // `send` already failed, so anything left here is from a crashed run.
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                if BufReader::new(stream).read_line(&mut line).is_ok() {
                    if let Some(command) = Command::from_wire(&line) {
                        on_command(command);
                    }
                }
            }
        });
        Ok(())
    }
}

#[cfg(unix)]
pub use unix::{send, serve};

#[cfg(not(unix))]
pub fn send(_variant: &str, _command: Command) -> bool {
    false
}

#[cfg(not(unix))]
pub fn serve<F>(_variant: &str, _on_command: F) -> std::io::Result<()>
where
    F: Fn(Command) + Send + 'static,
{
    Err(std::io::Error::other("not built for this system yet"))
}
