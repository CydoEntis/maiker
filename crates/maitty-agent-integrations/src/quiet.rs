//! The one way this crate starts an agent's program: without an AppImage's bundle in its
//! environment (`maitty_shared::host_env`) and, on Windows, without a console window.

use std::ffi::OsStr;
use std::process::Command;

/// CREATE_NO_WINDOW: without it a console flashes on screen.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    for (key, value) in maitty_shared::host_env::inherited_bundle_changes() {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}
