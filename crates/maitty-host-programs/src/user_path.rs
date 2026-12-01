//! The user's own PATH as Windows stores it, read and written through the registry: a program's
//! printed output passes through a code page, which loses every letter that page lacks.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, REG_EXPAND_SZ, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW,
    RegSetKeyValueW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};

const ENVIRONMENT: &str = "Environment";
/// How long one window may take to hear that the environment changed.
const TELL_MS: u32 = 1000;

/// The user's PATH with its `%VARIABLES%` as written, so writing it back keeps them. Empty when the
/// user has none; an error when it cannot be read, which is not the same.
pub fn read() -> io::Result<OsString> {
    read_from(ENVIRONMENT)
}

/// Replaces the user's PATH and tells running programs.
pub fn write(path: &OsStr) -> io::Result<()> {
    write_to(ENVIRONMENT, path)?;
    let what = wide(OsStr::new(ENVIRONMENT));
    // SAFETY: the text is NUL-terminated and outlives the call, which waits for each window at most
    // `TELL_MS`; the result is not asked for.
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, what.as_ptr() as isize, SMTO_ABORTIFHUNG, TELL_MS, std::ptr::null_mut());
    }
    Ok(())
}

fn read_from(key: &str) -> io::Result<OsString> {
    match value(HKEY_CURRENT_USER, key, RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND) {
        Err(ERROR_FILE_NOT_FOUND) => Ok(OsString::new()),
        other => other.map_err(os_error),
    }
}

fn write_to(key: &str, path: &OsStr) -> io::Result<()> {
    let (key, name, value) = (wide(OsStr::new(key)), wide(OsStr::new("Path")), wide(path));
    let bytes = u32::try_from(std::mem::size_of_val(value.as_slice())).map_err(io::Error::other)?;
    // SAFETY: every text is NUL-terminated and outlives the call; `value` has `bytes` bytes.
    let status = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_EXPAND_SZ, value.as_ptr().cast(), bytes) };
    if status == ERROR_SUCCESS { Ok(()) } else { Err(os_error(status)) }
}

/// The `Path` value under `key`, or the system's error code.
pub(crate) fn value(root: HKEY, key: &str, flags: u32) -> Result<OsString, u32> {
    let (key, name) = (wide(OsStr::new(key)), wide(OsStr::new("Path")));
    // Windows allows 32,767 characters in a variable, so one read always has room.
    let mut value = vec![0u16; 32 * 1024];
    let mut bytes = (value.len() * std::mem::size_of::<u16>()) as u32;
    // SAFETY: the names are NUL-terminated and `value` has `bytes` bytes; all outlive the call.
    let status = unsafe {
        RegGetValueW(root, key.as_ptr(), name.as_ptr(), flags, std::ptr::null_mut(), value.as_mut_ptr().cast(), &mut bytes)
    };
    if status != ERROR_SUCCESS {
        return Err(status);
    }
    let end = value.iter().position(|unit| *unit == 0).unwrap_or(value.len());
    Ok(OsString::from_wide(&value[..end]))
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

fn os_error(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::RegDeleteKeyW;

    #[test]
    fn a_path_with_any_letters_and_variables_comes_back_as_it_was_written() {
        let key = format!("Software\\host-programs-test-{}", std::process::id());
        let path = OsStr::new(r"C:\Users\José\npm;%USERPROFILE%\bin;C:\工具;C:\Ωμέγα");
        assert_eq!(read_from(&key).unwrap(), "");
        write_to(&key, path).unwrap();
        let read = read_from(&key);
        let name = wide(OsStr::new(&key));
        // SAFETY: the name is NUL-terminated and outlives the call.
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, name.as_ptr()) };
        assert_eq!(read.unwrap(), path);
    }
}
