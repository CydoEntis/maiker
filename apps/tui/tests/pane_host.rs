//! With `restore.keep_running` on, a pane's shell is the same process after the server restarts
//! (ADR 0022): the pane host held it while no server ran, and the next server took it up.

use maitty_test_support::Sandbox;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const WITHIN: Duration = Duration::from_secs(60);

fn run(mut command: Command) -> Output {
    command.stdin(Stdio::null());
    maitty_test_support::output_within(command, WITHIN)
}

fn maiker(sandbox: &Sandbox, args: &[&str]) -> String {
    let mut command = sandbox.maiker();
    command.args(args);
    let out = run(command);
    assert!(out.status.success(), "maiker {args:?}: {}", maitty_test_support::text(&out.stderr));
    maitty_test_support::text(&out.stdout)
}

/// Each session's pane in `ls --json`: these tests split nothing, so a tab's focus is its pane.
/// None while no server answers.
fn panes(sandbox: &Sandbox) -> Vec<String> {
    let mut command = sandbox.maiker();
    command.args(["ls", "--json"]);
    maitty_test_support::text(&run(command).stdout)
        .split("\"focus\":")
        .skip(1)
        .map(|id| id.trim_start().chars().take_while(char::is_ascii_digit).collect())
        .collect()
}

/// Open a session in the sandbox's folder, and its pane's id once it is listed.
fn new_pane(sandbox: &Sandbox) -> String {
    let before = panes(sandbox);
    maiker(sandbox, &["new", &sandbox.dir.display().to_string()]);
    let started = Instant::now();
    loop {
        if let Some(pane) = panes(sandbox).into_iter().find(|pane| !before.contains(pane)) {
            return pane;
        }
        assert!(started.elapsed() < WITHIN, "no pane appeared");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A server that keeps its panes running when it stops.
fn keep_running() -> (Sandbox, EndHost) {
    let mut sandbox = Sandbox::new();
    let config = sandbox.dir.join("config.toml");
    let mut text = std::fs::read_to_string(&config).unwrap_or_default();
    text.push_str("\n[restore]\nkeep_running = true\n");
    std::fs::write(&config, text).unwrap();
    let end_host = EndHost(sandbox.maiker());
    sandbox.start_daemon();
    (sandbox, end_host)
}

/// A line that prints `marker` and the shell's own process id: `$$` in a POSIX shell, `$PID` in
/// PowerShell.
fn print_pid(marker: &str) -> String {
    if cfg!(windows) { format!("echo \"{marker}$PID\"") } else { format!("echo {marker}$$") }
}

/// Type `line` into the pane until its screen shows the process id after `marker`: a shell
/// still starting up can drop what is typed before its prompt.
fn ask_pid(sandbox: &Sandbox, pane: &str, line: &str, marker: &str) -> String {
    let started = Instant::now();
    loop {
        maiker(sandbox, &["send", "--pane", pane, line]);
        let asked = Instant::now();
        while asked.elapsed() < Duration::from_secs(5) {
            let screen = maiker(sandbox, &["read", pane]);
            if let Some(pid) = shell_pid(&screen, marker) {
                return pid;
            }
            assert!(started.elapsed() < WITHIN, "never saw {marker}; the screen:\n{screen}");
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// The number after `marker-` on the screen's last line that has one.
fn shell_pid(screen: &str, marker: &str) -> Option<String> {
    screen
        .lines()
        .rev()
        .find_map(|line| line.split(marker).nth(1))
        .map(|rest| rest.chars().take_while(char::is_ascii_digit).collect::<String>())
        .filter(|pid| !pid.is_empty())
}

/// Ends the pane host and its panes however the test ends: a plain `kill-server`, which the
/// sandbox runs, leaves them running for the next server.
struct EndHost(Command);

impl Drop for EndHost {
    fn drop(&mut self) {
        let mut command = std::mem::replace(&mut self.0, Command::new(""));
        command.args(["kill-server", "--forget"]);
        let _ = run(command);
    }
}

#[test]
fn a_panes_shell_is_the_same_process_after_the_server_restarts() {
    let (mut sandbox, _end_host) = keep_running();
    let pane = new_pane(&sandbox);
    let before = ask_pid(&sandbox, &pane, &print_pid("before-"), "before-");

    let doctor = maiker(&sandbox, &["doctor"]);
    assert!(doctor.contains("holding 1 pane"), "doctor names the host:\n{doctor}");
    let stopped = maiker(&sandbox, &["kill-server"]);
    assert!(stopped.contains("1 pane keeps running"), "kill-server says what it left:\n{stopped}");
    sandbox.start_daemon();

    let after = ask_pid(&sandbox, &pane, &print_pid("after-"), "after-");
    let screen = maiker(&sandbox, &["read", &pane]);
    assert_eq!(before, after, "the same shell answered; the screen:\n{screen}");
    assert!(!screen.contains("restarted here"), "the pane was not started again; the screen:\n{screen}");
}

/// The host takes orders only from the server, and a server started in one of its own panes (an
/// update typed there) is still the server: it takes up every pane.
#[test]
fn a_server_started_from_inside_a_kept_pane_takes_up_the_panes() {
    let (sandbox, _end_host) = keep_running();
    let (starter, other) = (new_pane(&sandbox), new_pane(&sandbox));
    ask_pid(&sandbox, &starter, &print_pid("ready-"), "ready-");
    let before = ask_pid(&sandbox, &other, &print_pid("before-"), "before-");

    // It waits until the server below is gone, then is the next one, in the pane's foreground.
    let exe = env!("CARGO_BIN_EXE_maiker");
    let gone = sandbox.dir.join("gone");
    let line = if cfg!(windows) {
        format!("while (-not (Test-Path '{}')) {{ Start-Sleep -Milliseconds 100 }}; & '{exe}' daemon", gone.display())
    } else {
        format!("while [ ! -e '{}' ]; do sleep 0.1; done; '{exe}' daemon", gone.display())
    };
    maiker(&sandbox, &["send", "--pane", &starter, &line]);
    maiker(&sandbox, &["kill-server"]);
    std::fs::write(&gone, "").unwrap();

    let started = Instant::now();
    while !panes(&sandbox).contains(&other) {
        assert!(started.elapsed() < WITHIN, "the server in the pane did not take the panes up");
        std::thread::sleep(Duration::from_millis(200));
    }
    let after = ask_pid(&sandbox, &other, &print_pid("after-"), "after-");
    let screen = maiker(&sandbox, &["read", &other]);
    assert_eq!(before, after, "the same shell answered; the screen:\n{screen}");
    assert!(!screen.contains("restarted here"), "the pane was not started again; the screen:\n{screen}");
}

/// Enough to catch one lost among others, and few enough for a loaded CI machine.
const MANY: usize = 8;

/// `MANY` sessions, each in a folder of its own, with the shell process each one runs.
fn many_panes(sandbox: &Sandbox) -> Vec<(String, std::path::PathBuf, String)> {
    (0..MANY)
        .map(|n| {
            let folder = sandbox.dir.join(format!("project-{n}"));
            std::fs::create_dir_all(&folder).unwrap();
            let before = panes(sandbox);
            maiker(sandbox, &["new", &folder.display().to_string()]);
            let started = Instant::now();
            let pane = loop {
                if let Some(pane) = panes(sandbox).into_iter().find(|pane| !before.contains(pane)) {
                    break pane;
                }
                assert!(started.elapsed() < WITHIN, "no pane appeared");
                std::thread::sleep(Duration::from_millis(100));
            };
            let pid = ask_pid(sandbox, &pane, &print_pid("before-"), "before-");
            (pane, folder, pid)
        })
        .collect()
}

#[test]
fn every_session_is_the_same_process_after_the_server_restarts() {
    let (mut sandbox, _end_host) = keep_running();
    let sessions = many_panes(&sandbox);

    maiker(&sandbox, &["kill-server"]);
    sandbox.start_daemon();

    assert_eq!(panes(&sandbox).len(), MANY, "every session is listed again");
    for (pane, folder, before) in sessions {
        let after = ask_pid(&sandbox, &pane, &print_pid("after-"), "after-");
        assert_eq!(before, after, "pane {pane} in {} is the same shell", folder.display());
    }
}

#[test]
fn every_session_comes_back_in_its_folder_when_processes_are_not_kept() {
    let mut sandbox = Sandbox::new();
    sandbox.start_daemon();
    let sessions = many_panes(&sandbox);

    maiker(&sandbox, &["kill-server"]);
    sandbox.start_daemon();

    let started = Instant::now();
    let listed = loop {
        let mut command = sandbox.maiker();
        command.args(["ls", "--json"]);
        let listed = maitty_test_support::text(&run(command).stdout);
        if panes(&sandbox).len() == MANY {
            break listed;
        }
        assert!(started.elapsed() < WITHIN, "not every session came back:\n{listed}");
        std::thread::sleep(Duration::from_millis(100));
    };
    for (_, folder, _) in sessions {
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        assert!(listed.contains(&name), "{name} is missing:\n{listed}");
    }
}
