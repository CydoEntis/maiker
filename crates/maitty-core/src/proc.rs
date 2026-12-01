//! Running other programs: without a console window flashing up on Windows, with their
//! output or their error as text, and command lines through the user's shell.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A system tool by its usual Windows home (System32 has curl and a tar that reads zips),
/// so a Git Bash or MSYS one earlier on PATH isn't picked instead.
pub fn system_tool(name: &str) -> Command {
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        let p = Path::new(&root)
            .join("System32")
            .join(format!("{name}.exe"));
        if p.is_file() {
            return Command::new(p);
        }
    }
    Command::new(name)
}

/// Windows: start a console program without opening a console window.
#[cfg(windows)]
pub use maitty_machines::CREATE_NO_WINDOW;

/// Whether a program is on PATH (with Windows' own extensions).
pub fn on_path(tool: &str) -> bool {
    let exts: &[&str] = if cfg!(windows) {
        &["exe", "cmd", "bat", "com"]
    } else {
        &[""]
    };
    crate::login_path::effective_path().is_some_and(|path| {
        std::env::split_paths(&path).any(|directory| {
            exts.iter().any(|extension| {
                if extension.is_empty() {
                    directory.join(tool).is_file()
                } else {
                    directory.join(format!("{tool}.{extension}")).is_file()
                }
            })
        })
    })
}

pub(crate) fn resolve_executable_path(path: &Path) -> anyhow::Result<PathBuf> {
    resolve_executable_in(path, crate::login_path::effective_path().as_deref())
}

/// `path` made absolute; a bare name is first searched for on `search`, so a program only a
/// login profile put on PATH is found.
pub(crate) fn resolve_executable_in(
    path: &Path,
    search: Option<&OsStr>,
) -> anyhow::Result<PathBuf> {
    #[cfg(unix)]
    {
        if let Some(found) = bare_name(path)
            .zip(search)
            .and_then(|(name, search)| crate::shim::find_on_path(name, search, Path::new(""), &[]))
        {
            return Ok(std::fs::canonicalize(found)?);
        }
        let file_name = path
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("Executable path has no file name"))?;
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        Ok(std::fs::canonicalize(parent)?.join(file_name))
    }
    #[cfg(windows)]
    {
        // A batch file runs through cmd, which cannot start one by a `\\?\` path, so what is found
        // keeps the plain path it was found by.
        let found = bare_name(path).zip(search).and_then(|(name, search)| {
            let names: Vec<String> = if path.extension().is_some() {
                vec![name.to_owned()]
            } else {
                ["exe", "cmd", "bat"].iter().map(|extension| format!("{name}.{extension}")).collect()
            };
            maitty_host_programs::find(&names.iter().map(String::as_str).collect::<Vec<_>>(), search)
        });
        match found {
            Some(found) => Ok(found),
            None => Ok(path.canonicalize()?),
        }
    }
}

fn bare_name(path: &Path) -> Option<&str> {
    let mut parts = path.components();
    match (parts.next(), parts.next()) {
        (Some(std::path::Component::Normal(name)), None) => name.to_str(),
        _ => None,
    }
}

/// Don't open a console window for this program (Windows; nothing elsewhere).
pub fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Run to the end: its output on success, else the first line of what it said went wrong.
pub fn run(cmd: &mut Command) -> Result<String, String> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let out = quiet(cmd)
        .output()
        .map_err(|e| format!("couldn't run {program}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(failure_line(&program, &String::from_utf8_lossy(&out.stderr)))
    }
}

/// `run`, stopped at `limit`: for a program that talks to the network and could hang for good
/// (a `gh` waiting on a dead connection), where whoever waits for it would wait with it.
pub fn run_bounded(cmd: &mut Command, limit: std::time::Duration) -> Result<String, String> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    match run_within(cmd, limit) {
        Ok(ran) if ran.success => Ok(ran.stdout),
        Ok(ran) => Err(failure_line(&program, &ran.stderr)),
        Err(RunError::Missing) => Err(format!("couldn't run {program}: it is not installed")),
        Err(RunError::Start(e)) => Err(format!("couldn't run {program}: {e}")),
        Err(RunError::TimedOut) => Err(format!("{program} gave no answer within {} s", limit.as_secs())),
    }
}

/// The line of a failed program's error output that says what went wrong.
fn failure_line(program: &str, err: &str) -> String {
    // git says "warning: …" before the "error:" / "fatal:" line that matters.
    let line = err
        .lines()
        .find(|l| l.starts_with("error") || l.starts_with("fatal"))
        .or_else(|| err.lines().find(|l| !l.trim().is_empty()))
        .unwrap_or("")
        .trim()
        .to_string();
    if line.is_empty() {
        format!("{program} failed")
    } else {
        line
    }
}

/// What a program that ran to its end left behind.
#[derive(Debug)]
pub struct Ran {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Why a program did not run to its end.
#[derive(Debug, PartialEq, Eq)]
pub enum RunError {
    /// There is no such program on this machine.
    Missing,
    Start(String),
    TimedOut,
}

/// Run to the end or to `limit`, whichever is first, without a console window and with nothing to
/// read from. A program stopped at the limit is killed. Blocks.
pub fn run_within(cmd: &mut Command, limit: std::time::Duration) -> Result<Ran, RunError> {
    use std::io::Read;
    use std::process::Stdio;
    // Short at first: most of what runs here ends within a few milliseconds.
    const FIRST_POLL: std::time::Duration = std::time::Duration::from_millis(2);
    const POLL: std::time::Duration = std::time::Duration::from_millis(50);
    let mut child = quiet(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => RunError::Missing,
            _ => RunError::Start(error.to_string()),
        })?;
    // Both are read as they are written, so a program that says a lot cannot fill a pipe and stall.
    fn reader(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            // What could not be read is not kept; the exit status still decides the outcome.
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut text);
            }
            String::from_utf8_lossy(&text).into_owned()
        })
    }
    let (out, err) = (reader(child.stdout.take()), reader(child.stderr.take()));
    let started = std::time::Instant::now();
    let mut wait = FIRST_POLL;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= limit => {
                // Both can fail only when the program has just ended by itself, which is what is wanted.
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunError::TimedOut);
            }
            Ok(None) => {
                std::thread::sleep(wait);
                wait = (wait * 2).min(POLL);
            }
            Err(error) => return Err(RunError::Start(error.to_string())),
        }
    };
    Ok(Ran {
        success: status.success(),
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
    })
}

/// `git -C <dir> <args>`. Its messages are kept in English, since callers match some of
/// them.
pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    run(Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("LC_ALL", "C"))
}

/// A command line run through the user's shell (`shell` as from `Config::shell_command`).
/// PowerShell needs `&` to run a quoted path. `interactive`: it runs in a terminal and may
/// ask the user things; otherwise PowerShell is told not to.
pub fn shell(shell: &[String], line: &str, interactive: bool) -> Command {
    let program = shell.first().map(String::as_str).unwrap_or("sh");
    let mut c = Command::new(program);
    match shell_name(program).as_str() {
        "pwsh" | "powershell" => {
            let line = powershell_line(line);
            c.arg("-NoProfile");
            if !interactive {
                c.arg("-NonInteractive");
            }
            c.args(["-Command", &line]);
        }
        "cmd" => {
            c.args(["/C", line]);
        }
        _ => {
            c.args(["-c", line]);
        }
    }
    c
}

fn shell_name(program: &str) -> String {
    Path::new(program)
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Whether `shell` (as from `Config::shell_command`) is PowerShell.
pub fn is_powershell(shell: &[String]) -> bool {
    matches!(
        shell_name(shell.first().map_or("sh", String::as_str)).as_str(),
        "pwsh" | "powershell"
    )
}

/// `line` as PowerShell runs it: a quoted path needs `&` in front.
pub fn powershell_line(line: &str) -> String {
    if line.starts_with('"') {
        format!("& {line}")
    } else {
        line.to_string()
    }
}

/// Put this process ahead of what runs in the app's panes. Agents' builds and tests take every
/// core they can; at the same priority the window can't get a turn to switch session or
/// draw, and the app looks hung while nothing in it is wrong.
///
/// Windows only: there a process above normal still starts its children at normal, so the
/// panes are not raised with it. Elsewhere raising a process needs rights the app doesn't ask
/// for, and a child would inherit it.
pub fn ahead_of_the_panes() {
    #[cfg(windows)]
    // SAFETY: both calls take this process's own pseudo-handle, which is always valid.
    unsafe {
        use windows_sys::Win32::System::Threading::{
            ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass,
        };
        SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn app_runs_ahead_of_its_panes_and_they_stay_normal() {
        use windows_sys::Win32::System::Threading::{
            ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetPriorityClass,
        };
        ahead_of_the_panes();
        // SAFETY: this process's own pseudo-handle.
        assert_eq!(
            unsafe { GetPriorityClass(GetCurrentProcess()) },
            ABOVE_NORMAL_PRIORITY_CLASS
        );
        // What it starts is at normal priority (Windows only hands down the low classes).
        let out = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-Process -Id $PID).PriorityClass",
            ])
            .output()
            .expect("powershell runs");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "Normal");
    }

    #[test]
    fn a_bounded_run_that_hangs_is_stopped_and_says_so() {
        let mut hang = if cfg!(windows) {
            let mut c = Command::new("powershell.exe");
            c.args(["-NoProfile", "-NonInteractive", "-Command", "Start-Sleep -Seconds 30"]);
            c
        } else {
            let mut c = Command::new("sleep");
            c.arg("30");
            c
        };
        let started = std::time::Instant::now();
        let outcome = run_bounded(&mut hang, std::time::Duration::from_millis(300));
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        assert!(outcome.is_err_and(|e| e.contains("gave no answer within")));
    }

    fn args(c: &Command) -> Vec<String> {
        c.get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn shell_lines_for_each_shell() {
        let pwsh = vec!["pwsh.exe".to_string()];
        assert_eq!(
            args(&shell(&pwsh, "npm i", false)),
            ["-NoProfile", "-NonInteractive", "-Command", "npm i"]
        );
        assert_eq!(
            args(&shell(&pwsh, "\"C:/x y/run.ps1\"", true)),
            ["-NoProfile", "-Command", "& \"C:/x y/run.ps1\""]
        );
        assert_eq!(
            args(&shell(&["cmd.exe".to_string()], "dir", false)),
            ["/C", "dir"]
        );
        assert_eq!(
            args(&shell(&["/bin/zsh".to_string()], "ls", false)),
            ["-c", "ls"]
        );
    }

    #[test]
    fn errors_are_the_first_thing_it_said() {
        let dir = std::env::temp_dir();
        let e = git(
            &dir.join(concat!(env!("APP_COMMAND"), "-no-such-repo")),
            &["status"],
        )
        .unwrap_err();
        assert!(!e.is_empty() && !e.contains('\n'), "{e}");
    }
}
