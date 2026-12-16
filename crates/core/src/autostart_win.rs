//! Start at log in on Windows: a value under the user's own `Run` key. Turning
//! it off in Task Manager or Settings leaves the value and records that in a
//! second key, so both are read.

use std::io;

use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_ANY,
};

use crate::install;
use crate::win::wide;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
/// The installer writes and removes the same name.
const NAME: &str = "EdgeMon";
const MISSING: u32 = 2;

/// Tests use a name of their own.
fn name(app_id: &str) -> &str {
    match app_id {
        "app.edgemon.Native" => NAME,
        other => other,
    }
}

fn read(key: &str, value: &str) -> Option<Vec<u8>> {
    let (key, value) = (wide(key), wide(value));
    let mut data = vec![0u8; 2048];
    let mut size = data.len() as u32;
    // SAFETY: the buffer is as long as `size` says.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_ANY,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (read == 0).then(|| {
        data.truncate(size as usize);
        data
    })
}

fn delete(key: &str, value: &str) -> io::Result<()> {
    let (key, value) = (wide(key), wide(value));
    // SAFETY: both are null terminated.
    let done = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr()) };
    match done {
        0 | MISSING => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

/// The first byte is even while the entry is allowed to run.
fn switched_off(record: Option<Vec<u8>>) -> bool {
    record.is_some_and(|record| record.first().is_some_and(|byte| byte % 2 == 1))
}

pub fn enabled(app_id: &str) -> bool {
    let name = name(app_id);
    read(RUN, name).is_some() && !switched_off(read(APPROVED, name))
}

pub fn set(app_id: &str, on: bool) -> io::Result<()> {
    let name = name(app_id);
    if !on {
        delete(APPROVED, name)?;
        return delete(RUN, name);
    }
    let program = install::own_path()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no program path"))?;
    let command = wide(&format!("\"{}\"", program.display()));
    let (key, value) = (wide(RUN), wide(name));
    // SAFETY: the data is `command`, whose length is given in bytes.
    let done = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            REG_SZ,
            command.as_ptr().cast(),
            (command.len() * 2) as u32,
        )
    };
    if done != 0 {
        return Err(io::Error::from_raw_os_error(done as i32));
    }
    // A choice made earlier in Task Manager is replaced by this one.
    delete(APPROVED, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_on_and_off_is_remembered() {
        let id = format!("edgemon-test-{}", std::process::id());
        assert!(!enabled(&id));
        set(&id, true).unwrap();
        assert!(enabled(&id));
        let stored = read(RUN, &id).expect("the value");
        let text: Vec<u16> = stored.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let text = crate::win::from_wide(&text);
        assert!(text.starts_with('"') && text.ends_with(".exe\""), "{text}");
        set(&id, false).unwrap();
        set(&id, false).unwrap();
        assert!(!enabled(&id));
    }

    #[test]
    fn a_choice_made_in_task_manager_counts() {
        assert!(!switched_off(None));
        assert!(!switched_off(Some(vec![2, 0, 0, 0])));
        assert!(switched_off(Some(vec![3, 0, 0, 0])));
    }
}
