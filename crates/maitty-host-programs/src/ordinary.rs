//! Starting a program as the ordinary user from one that was opened as administrator.
//!
//! The service is one for the whole desktop. Started as administrator it would refuse every ordinary
//! program, the app itself among them, and letting them in would let any of them run commands as
//! administrator. So it is started with the rights the desktop has, whoever starts it.

use std::ffi::OsStr;
use std::io::{Error, Result};
use std::os::windows::ffi::OsStrExt;
use std::process::Command;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    DuplicateTokenEx, EqualSid, GetTokenInformation, SecurityImpersonation, TOKEN_ADJUST_DEFAULT,
    TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_ELEVATION_TYPE,
    TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenElevationType, TokenElevationTypeFull,
    TokenPrimary, TokenUser,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessWithTokenW, GetCurrentProcess, OpenProcess,
    OpenProcessToken, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTF_USESHOWWINDOW,
    STARTUPINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId, SW_HIDE};

use super::start_parts::{command_line, environment_block};

/// Starts `command` as the ordinary user when this process was raised to administrator by that same
/// user; false when it was not, or no desktop is there to take the rights from (an ssh login), and
/// the caller starts it as it starts any program. Its window, input and output are not kept.
pub fn spawn_when_raised(command: &Command, flags: u32) -> Result<bool> {
    let own = token_of(unsafe { GetCurrentProcess() }, TOKEN_QUERY)?;
    // With account control off there is one kind of token and nothing to lower.
    if elevation(&own)? != TokenElevationTypeFull {
        return Ok(false);
    }
    let Some(shell) = shell_process()? else {
        return Ok(false);
    };
    let shell = token_of(shell.0, TOKEN_QUERY | TOKEN_DUPLICATE)?;
    // Raised with someone else's password: the desktop is not this user's, and neither is its service.
    if !same_user(&own, &shell)? || elevation(&shell)? == TokenElevationTypeFull {
        return Ok(false);
    }
    start(&shell, command, flags)?;
    Ok(true)
}

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle was opened here and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}

fn checked(ok: i32) -> Result<()> {
    if ok == 0 { Err(Error::last_os_error()) } else { Ok(()) }
}

fn token_of(process: HANDLE, access: u32) -> Result<Owned> {
    let mut token: HANDLE = null_mut();
    // SAFETY: `process` is open and `token` outlives the call.
    checked(unsafe { OpenProcessToken(process, access, &mut token) })?;
    Ok(Owned(token))
}

/// The process that draws the desktop, when this session has one.
fn shell_process() -> Result<Option<Owned>> {
    // SAFETY: these take no memory of ours but `pid`, which outlives the call.
    let process = unsafe {
        let window = GetShellWindow();
        if window.is_null() {
            return Ok(None);
        }
        let mut pid = 0;
        if GetWindowThreadProcessId(window, &mut pid) == 0 {
            return Ok(None);
        }
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)
    };
    if process.is_null() { Err(Error::last_os_error()) } else { Ok(Some(Owned(process))) }
}

fn elevation(token: &Owned) -> Result<TOKEN_ELEVATION_TYPE> {
    let mut kind: TOKEN_ELEVATION_TYPE = 0;
    let mut written = 0;
    // SAFETY: the buffer is the size given and outlives the call.
    checked(unsafe {
        GetTokenInformation(
            token.0,
            TokenElevationType,
            (&raw mut kind).cast(),
            size_of::<TOKEN_ELEVATION_TYPE>() as u32,
            &mut written,
        )
    })?;
    Ok(kind)
}

fn information(token: &Owned, class: TOKEN_INFORMATION_CLASS) -> Result<Vec<u64>> {
    let mut needed = 0;
    // SAFETY: asks only for the size.
    unsafe { GetTokenInformation(token.0, class, null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(Error::last_os_error());
    }
    // Words, so what is read out of it is aligned.
    let mut buffer = vec![0u64; (needed as usize).div_ceil(size_of::<u64>())];
    // SAFETY: the buffer holds at least `needed` bytes and outlives the call.
    checked(unsafe { GetTokenInformation(token.0, class, buffer.as_mut_ptr().cast(), needed, &mut needed) })?;
    Ok(buffer)
}

fn same_user(one: &Owned, other: &Owned) -> Result<bool> {
    let (one, other) = (information(one, TokenUser)?, information(other, TokenUser)?);
    // SAFETY: both buffers start with a TOKEN_USER whose SID lies in the same buffer, and both live here.
    Ok(unsafe {
        let one = &*one.as_ptr().cast::<TOKEN_USER>();
        let other = &*other.as_ptr().cast::<TOKEN_USER>();
        EqualSid(one.User.Sid, other.User.Sid) != 0
    })
}

fn start(token: &Owned, command: &Command, flags: u32) -> Result<()> {
    let mut primary: HANDLE = null_mut();
    let access = TOKEN_QUERY
        | TOKEN_DUPLICATE
        | TOKEN_ASSIGN_PRIMARY
        | TOKEN_ADJUST_DEFAULT
        | TOKEN_ADJUST_SESSIONID;
    // SAFETY: `token` is open and `primary` outlives the call.
    checked(unsafe {
        DuplicateTokenEx(token.0, access, null(), SecurityImpersonation, TokenPrimary, &mut primary)
    })?;
    let primary = Owned(primary);
    let program = wide(command.get_program());
    let mut line = wide(&command_line(command)?);
    let environment = environment_block(std::env::vars_os(), command.get_envs());
    let environment: Vec<u16> = environment
        .iter()
        .flat_map(|entry| entry.encode_wide().chain([0]))
        .chain([0, 0])
        .collect();
    // SAFETY: all zero is an empty STARTUPINFOW and PROCESS_INFORMATION.
    let mut startup: STARTUPINFOW = unsafe { std::mem::zeroed() };
    startup.cb = size_of::<STARTUPINFOW>() as u32;
    startup.dwFlags = STARTF_USESHOWWINDOW;
    startup.wShowWindow = SW_HIDE as u16;
    // SAFETY: as above.
    let mut started: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: every pointer is to memory that outlives the call, each text ends in a zero, and the
    // environment in two.
    checked(unsafe {
        CreateProcessWithTokenW(
            primary.0,
            0,
            program.as_ptr(),
            line.as_mut_ptr(),
            flags | CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr().cast(),
            null(),
            &startup,
            &mut started,
        )
    })?;
    drop((Owned(started.hProcess), Owned(started.hThread)));
    Ok(())
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}
