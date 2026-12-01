//! Programs the desktop app starts.

use std::ffi::OsStr;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How often a program that was started is looked at for its end.
const POLL: Duration = Duration::from_millis(20);
/// CREATE_NO_WINDOW: without it a console flashes on screen.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A command for `program` that does not inherit an AppImage's bundle (`maitty_shared::host_env`).
pub fn host_command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    for (key, value) in maitty_shared::host_env::inherited_bundle_changes() {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    command
}

/// Runs `program` in `folder` with its arguments (never through a shell) and answers what it
/// printed, or the last line of what it complained about. It is stopped after `limit`.
pub fn run_program(program: &str, folder: &Path, args: &[&str], limit: Duration) -> Result<String, String> {
    if !folder.is_dir() {
        return Err("that folder is gone".into());
    }
    let mut command = host_command(program);
    command
        .args(args)
        .current_dir(folder)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    let mut child = command.spawn().map_err(|error| format!("could not run {program}: {error}"))?;
    // The pipes are drained on their own threads so a large answer cannot block git while we wait.
    let mut out = child.stdout.take().ok_or_else(|| format!("{program} gave no output"))?;
    let mut err = child.stderr.take().ok_or_else(|| format!("{program} gave no output"))?;
    let out = std::thread::spawn(move || {
        let mut text = String::new();
        out.read_to_string(&mut text).map(|_| text)
    });
    let err = std::thread::spawn(move || {
        let mut text = String::new();
        err.read_to_string(&mut text).map(|_| text)
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| format!("{program}: {error}"))? {
            break status;
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{program} took too long"));
        }
        std::thread::sleep(POLL);
    };
    let text = out.join().map_err(|_| format!("{program} output failed"))?.map_err(|error| format!("{program}: {error}"))?;
    if status.success() {
        return Ok(text);
    }
    let said = err.join().ok().and_then(Result::ok).unwrap_or_default();
    Err(complaint(&said))
}

/// The one line of what a program complained about that says what went wrong: git's `fatal:` or
/// `error:` line when it has one (what follows it is advice), else the last line.
fn complaint(said: &str) -> String {
    let lines = || said.lines().map(str::trim).filter(|line| !line.is_empty());
    lines()
        .find(|line| line.starts_with("fatal:") || line.starts_with("error:"))
        .or_else(|| lines().next_back())
        .unwrap_or("it failed")
        .to_string()
}
