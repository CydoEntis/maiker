use maitty_shared::conversation::ConversationId;
mod host_env;
mod ipc;
mod service_repair;
mod shared_daemon;
use anyhow::{Context, Result, bail};
pub use host_env::{host_command, run_program};
pub use ipc::data_dir;
pub use service_repair::{local_service_report, repair_local_service};
pub use shared_daemon::{ensure_shared_daemon, shared_daemon_path};
use maitty_shared::protocol::{COMPATIBLE_SINCE, ClientMsg, Command, Query, Reply, ServerMsg};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

/// The most one keystroke message may carry.
pub const MAX_TERMINAL_INPUT_BYTES: usize = 16 * 1024;
/// The longest message the daemon is asked to hold for a starting agent.
const MAX_HELD_MESSAGE_BYTES: usize = 256 * 1024;
const APP_COMMAND: &str = env!("APP_COMMAND");
const APP_NAME: &str = env!("APP_NAME");

/// What the window may ask a pane's daemon to do, whichever machine the pane is on. One place
/// makes each message, so this computer's panes and another machine's are asked the same way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneCommand {
    Input(Vec<u8>),
    WantReplay,
    Resize { cols: u16, rows: u16 },
    Rename(String),
    /// A message for the agent starting in the pane, held by its daemon until the agent takes input.
    SendWhenReady(String),
    Pin(bool),
    Archive(bool),
    /// Out of the way until a time (unix seconds), or awake again (`None`).
    Snooze(Option<u64>),
    Seen,
    /// Restart an agent in place so it loads hooks it missed.
    Reload,
    Close,
    /// End the session after an undo window; `UndoClose` inside it brings the session back.
    CloseSession,
    UndoClose,
    /// The person's answer to a session that asked to start helpers.
    AnswerHelpers(maitty_shared::protocol::HelperChoice),
    /// Run the pane's check `name` again (None: all of them).
    RerunCheck { name: Option<String> },
    /// Accept a failed check as it is (None: the headline one), for the reason given (it may be empty).
    OverrideCheck { name: Option<String>, reason: String },
    /// Take an override back: the check reads as failed again.
    UndoOverride { name: Option<String> },
    /// The person's answer to a repo-supplied check command, as shown (`command` is hashed here, so the
    /// daemon refuses the answer if a different command waits by then).
    ApproveCheck {
        name: String,
        choice: maitty_shared::protocol::ApprovalChoice,
        command: String,
    },
}

impl PaneCommand {
    /// The message that asks `term`'s daemon.
    pub fn message(self, term: u32) -> ClientMsg {
        match self {
            PaneCommand::Input(data) => ClientMsg::Input { term, data },
            PaneCommand::WantReplay => ClientMsg::WantReplay { term },
            PaneCommand::Resize { cols, rows } => {
                ClientMsg::Command(Command::TerminalResize { term, cols, rows })
            }
            PaneCommand::Rename(name) => ClientMsg::Command(Command::RenamePane { term, name }),
            PaneCommand::SendWhenReady(text) => {
                ClientMsg::Command(Command::SendWhenReady { term, text, operation: None })
            }
            PaneCommand::Pin(pinned) => ClientMsg::Command(Command::PinPane { term, pinned }),
            PaneCommand::Archive(archived) => {
                ClientMsg::Command(Command::ArchivePane { term, archived })
            }
            PaneCommand::Snooze(until) => ClientMsg::Command(Command::SnoozePane { term, until }),
            PaneCommand::Seen => ClientMsg::Command(Command::MarkSeen { term }),
            PaneCommand::Reload => ClientMsg::Command(Command::ReloadAgent { term }),
            PaneCommand::Close => ClientMsg::Command(Command::ClosePane { term }),
            PaneCommand::CloseSession => ClientMsg::Command(Command::CloseSession { term }),
            PaneCommand::UndoClose => ClientMsg::Command(Command::UndoClose { term }),
            PaneCommand::AnswerHelpers(choice) => {
                ClientMsg::Command(Command::AnswerHelpers { term, choice })
            }
            PaneCommand::RerunCheck { name } => ClientMsg::Command(Command::RerunCheck { term, name }),
            PaneCommand::OverrideCheck { name, reason } => {
                ClientMsg::Command(Command::OverrideCheck { term, name, reason })
            }
            PaneCommand::UndoOverride { name } => {
                ClientMsg::Command(Command::UndoOverride { term, name })
            }
            PaneCommand::ApproveCheck { name, choice, command } => {
                ClientMsg::Command(Command::ApproveCheck {
                    term,
                    name,
                    choice,
                    command_sha256: maitty_shared::protocol::command_hash(&command),
                })
            }
        }
    }
}

pub async fn list_sessions(daemon_executable: PathBuf) -> Result<Value> {
    let reply = request(ClientMsg::Query(Query::List), daemon_executable).await?;
    match reply {
        Reply::List(snapshot) => Ok(serde_json::to_value(snapshot)?),
        _ => bail!("The Maiker service gave an answer this app does not understand (session list). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// Report whether a local daemon speaks an older protocol and can be replaced by this build.
pub async fn daemon_restart_status() -> Result<Value> {
    let daemon_protocol = match ipc::open_for_user().await {
        Err(error) => ipc::other_version(&error)
            .ok_or_else(|| error.context("Could not ask the Maiker service which version it is"))?,
        Ok((reader, writer)) => {
            drop((reader, writer));
            bail!("the local {APP_NAME} service is already compatible with this GUI")
        }
    };
    let activity = read_activity();
    let session_count = activity
        .as_ref()
        .map_or_else(saved_agent_count, |activity| activity.sessions);
    Ok(json!({
        "daemonProtocol": daemon_protocol,
        "guiProtocol": maitty_shared::protocol::PROTOCOL_VERSION,
        "canRestart": can_restart_mismatched_daemon(
            daemon_protocol,
            activity.as_ref(),
            session_file().is_file(),
        ),
        "sessionCount": session_count,
        "activeTurnCount": activity.as_ref().map(Activity::busy),
    }))
}

/// What the local service's activity file says about it, read from disk: it works when the service
/// is old or stuck. `None` when there is no file, or it belongs to a process that is not the pid file's.
pub struct ServiceFacts {
    pub version: String,
    pub sessions: usize,
}

pub fn service_facts() -> Option<ServiceFacts> {
    read_activity().map(|a| ServiceFacts { version: a.version, sessions: a.sessions })
}

/// Whether the local service takes a connection from this build, without starting one.
pub enum ServiceReach {
    Answering,
    /// It runs and speaks this protocol version, which this build does not.
    OtherProtocol(u32),
    NotAnswering,
}

pub async fn service_reach() -> ServiceReach {
    match ipc::open_for_user().await {
        Ok(_) => ServiceReach::Answering,
        Err(error) => ipc::other_version(&error).map_or(ServiceReach::NotAnswering, ServiceReach::OtherProtocol),
    }
}

/// An older daemon may be replaced when its sessions are saved on disk (the next daemon
/// restores them) or when it provably has none. One that owns sessions it isn't saving
/// would lose them, so it is left running.
fn can_restart_mismatched_daemon(
    daemon_protocol: u32,
    activity: Option<&Activity>,
    sessions_saved: bool,
) -> bool {
    daemon_protocol < maitty_shared::protocol::PROTOCOL_VERSION
        && sessions_survive_restart(activity, sessions_saved)
}

/// Whether stopping the daemon loses nothing: its sessions are saved on disk, or it has none.
fn sessions_survive_restart(activity: Option<&Activity>, sessions_saved: bool) -> bool {
    sessions_saved || activity.is_some_and(|activity| activity.sessions == 0)
}

/// Whether the local daemon runs an older release than this app though the two still talk to each
/// other. Such a daemon is never replaced unasked (it may hold running sessions), so the window
/// says so and offers the restart.
pub fn daemon_update_status(app_version: &str) -> Value {
    update_status(
        read_activity().as_ref(),
        app_version,
        session_file().is_file(),
    )
}

fn update_status(activity: Option<&Activity>, app_version: &str, sessions_saved: bool) -> Value {
    let behind = activity.is_some_and(|a| shared_daemon::is_older(&a.version, app_version));
    json!({
        "daemonVersion": activity.map(|a| a.version.as_str()).filter(|_| behind),
        "behind": behind,
        "canRestart": behind && sessions_survive_restart(activity, sessions_saved),
        "sessionCount": activity.map_or(0, |a| a.sessions),
        "activeTurnCount": activity.map(Activity::busy),
    })
}

fn validate_restart_activity(activity: Option<&Activity>, sessions_saved: bool) -> Result<()> {
    if sessions_survive_restart(activity, sessions_saved) {
        return Ok(());
    }
    match activity {
        Some(activity) => bail!(
            "the older Maiker service owns {} sessions but isn't saving them, so a restart would lose them; it was left running",
            activity.sessions
        ),
        None => bail!(
            "couldn't verify that the older Maiker service's sessions are saved; it was left running"
        ),
    }
}

#[derive(serde::Deserialize)]
struct Activity {
    pid: u32,
    /// Empty for a daemon from before it published its version.
    #[serde(default)]
    version: String,
    sessions: usize,
    working: usize,
    waiting: usize,
}

impl Activity {
    fn busy(&self) -> usize {
        self.working + self.waiting
    }
}

fn read_activity() -> Option<Activity> {
    let pid_path = ipc::pid_file();
    let activity_path = pid_path.with_extension("activity");
    let activity: Activity = serde_json::from_slice(&std::fs::read(activity_path).ok()?).ok()?;
    let pid = std::fs::read_to_string(pid_path)
        .ok()?
        .trim()
        .parse::<u32>()
        .ok()?;
    (activity.pid == pid).then_some(activity)
}

/// Where the daemon keeps this socket's saved sessions, which the next daemon restores.
fn session_file() -> PathBuf {
    let label = maitty_shared::brand::env_var("SOCKET").unwrap_or_else(|_| "default".into());
    ipc::data_dir().join(format!("session-{label}.json"))
}

fn saved_agent_count() -> usize {
    let Ok(saved) = std::fs::read(session_file()) else {
        return 0;
    };
    let Ok(saved) = serde_json::from_slice::<Value>(&saved) else {
        return 0;
    };
    saved
        .get("workspaces")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|workspace| workspace.get("tabs").and_then(Value::as_array))
        .flatten()
        .filter_map(|tab| tab.get("panes").and_then(Value::as_object))
        .flat_map(|panes| panes.values())
        .filter(|pane| pane.get("agent").is_some_and(|agent| !agent.is_null()))
        .count()
}

/// The process the pid file names as this socket's daemon.
fn daemon_pid() -> Option<u32> {
    std::fs::read_to_string(ipc::pid_file())
        .ok()
        .and_then(|value| value.trim().parse::<u32>().ok())
}

/// The daemon process the pid file names, once it is confirmed to be this product's.
fn identified_daemon_pid() -> Result<u32> {
    daemon_pid()
        .filter(|pid| is_app_daemon(*pid))
        .ok_or_else(|| {
            anyhow::anyhow!("couldn't identify the local {APP_NAME} ({APP_COMMAND}) daemon process")
        })
}

/// Ends a process by its id: the last resort for a service that cannot be asked to stop.
fn kill_process(pid: u32) -> Result<()> {
    let mut command = if cfg!(windows) {
        let mut command = std::process::Command::new("taskkill");
        command.args(["/PID", &pid.to_string(), "/F"]);
        command
    } else {
        let mut command = std::process::Command::new("kill");
        command.arg(pid.to_string());
        command
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let status = command
        .status()
        .context("stopping the old daemon process")?;
    anyhow::ensure!(
        status.success(),
        "couldn't stop the old daemon process {pid}"
    );
    Ok(())
}

fn is_app_daemon(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        std::fs::read(format!("/proc/{pid}/cmdline"))
            .is_ok_and(|command_line| is_daemon_command_line(&command_line))
    }
    #[cfg(not(target_os = "linux"))]
    {
        // Another program that took the number when the daemon died must never be stopped.
        let (program, first) = process_command(pid);
        is_daemon_invocation(&program, first.as_deref())
    }
}

/// A process's program and first argument, as bytes; empty when it cannot be read.
#[cfg(not(target_os = "linux"))]
fn process_command(pid: u32) -> (Vec<u8>, Option<Vec<u8>>) {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let pid = Pid::from_u32(pid);
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    let Some(process) = system.process(pid) else {
        return (Vec::new(), None);
    };
    let command = process.cmd();
    (
        command.first().map(|program| program.as_encoded_bytes().to_vec()).unwrap_or_default(),
        command.get(1).map(|argument| argument.as_encoded_bytes().to_vec()),
    )
}

/// Whether a process's NUL-separated command line is this product's daemon: the terminal app's
/// program, or the copy the desktop app bundles (named `DAEMON_NAME` or a name it had before, and
/// with the target triple when it runs from a development build), started with `daemon`.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn is_daemon_command_line(command_line: &[u8]) -> bool {
    let mut args = command_line.split(|byte| *byte == 0);
    let program = args.next().unwrap_or_default();
    is_daemon_invocation(program, args.next())
}

const EXE_SUFFIX: &[u8] = b".exe";

/// Whether a program (a path or a bare name) started with this first argument is this product's
/// daemon. One rule for stopping a daemon and for listing them.
pub fn is_daemon_invocation(program: &[u8], first_argument: Option<&[u8]>) -> bool {
    let file = program
        .rsplit(|byte| matches!(byte, b'/' | b'\\'))
        .next()
        .unwrap_or_default();
    // Windows names the program with its extension.
    let name = match file.len().checked_sub(EXE_SUFFIX.len()) {
        Some(stem) if file[stem..].eq_ignore_ascii_case(EXE_SUFFIX) => &file[..stem],
        _ => file,
    };
    let bundled = |bundled: &str| {
        name == bundled.as_bytes()
            || name
                .strip_prefix(bundled.as_bytes())
                .is_some_and(|rest| rest.starts_with(b"-"))
    };
    (name == APP_COMMAND.as_bytes()
        || std::iter::once(maitty_shared::brand::DAEMON_NAME)
            .chain(maitty_shared::brand::previous_daemon_names())
            .any(bundled))
        && first_argument == Some(b"daemon".as_slice())
}

/// Stop only the exact older local daemon the user confirmed replacing.
pub async fn restart_mismatched_daemon(expected_protocol: u32, daemon_executable: &Path) -> Result<()> {
    let daemon_protocol = match ipc::open_for_user().await {
        Err(error) => ipc::other_version(&error)
            .ok_or_else(|| error.context("Could not ask the Maiker service which version it is"))?,
        Ok((reader, writer)) => {
            drop((reader, writer));
            bail!("the local {APP_NAME} service is already compatible with this GUI")
        }
    };
    validate_restart_confirmation(daemon_protocol, expected_protocol)?;
    stop_local_daemon(Some(daemon_executable), false).await
}

/// Stop the exact older release the user confirmed replacing. It must still be the version the
/// prompt named and still older than this app, so a daemon another window already replaced is
/// never stopped by a stale prompt.
pub async fn restart_stale_daemon(app_version: &str, expected_version: &str, daemon_executable: &Path) -> Result<()> {
    let activity = read_activity();
    let running = activity.as_ref().map_or("", |a| a.version.as_str());
    anyhow::ensure!(
        running == expected_version && shared_daemon::is_older(running, app_version),
        "the local {APP_NAME} service changed since the restart prompt opened"
    );
    stop_local_daemon(Some(daemon_executable), false).await
}

/// Stop the local daemon, after checking that its sessions are saved or that it has none (unless
/// `discard_unsaved`: the person was told they would be lost), and wait until it lets go of the
/// socket. With `graceful` (a current daemon file) it is asked to save and stop first, the way
/// `kill-server` does, and its process is ended only if that did not work in time.
async fn stop_local_daemon(graceful: Option<&Path>, discard_unsaved: bool) -> Result<()> {
    if !discard_unsaved {
        validate_restart_activity(read_activity().as_ref(), session_file().is_file())?;
    }
    let stopped = identified_daemon_pid()?;
    if let Some(executable) = graceful {
        service_repair::ask_to_stop(executable).await;
        if wait_until_gone(stopped, 1).await {
            return Ok(());
        }
    }
    tokio::task::spawn_blocking(move || kill_process(stopped))
        .await
        .context(format!("waiting for the local {APP_NAME} service to stop"))??;
    if wait_until_gone(stopped, 50).await {
        return Ok(());
    }
    bail!(
        "the old {APP_NAME} service (process {stopped}) did not stop within 5 seconds, so it still holds the local service socket"
    )
}

/// Looks up to `tries` times, 100 ms apart, for the stopped daemon to let go of the socket.
async fn wait_until_gone(stopped: u32, tries: u32) -> bool {
    for _ in 0..tries {
        let listening = ipc::is_running().await;
        let named = daemon_pid();
        if stopped_daemon_is_gone(stopped, listening, named) {
            // A daemon that already took over wrote its own pid file: only the stopped one's goes.
            if named == Some(stopped) {
                ipc::remove_pid_file();
            }
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

/// Whether the stopped daemon let go of the socket. Something listening is not proof that it
/// has not: this app's own connections start the next daemon the moment the old one drops, and
/// only one daemon holds a socket, so a pid file naming another process means the old one is gone.
fn stopped_daemon_is_gone(stopped: u32, listening: bool, named: Option<u32>) -> bool {
    !listening || named.is_some_and(|pid| pid != stopped)
}

fn validate_restart_confirmation(daemon_protocol: u32, expected_protocol: u32) -> Result<()> {
    anyhow::ensure!(
        daemon_protocol == expected_protocol,
        "the local {APP_NAME} service changed since the restart prompt opened"
    );
    anyhow::ensure!(
        daemon_protocol < maitty_shared::protocol::PROTOCOL_VERSION,
        "the local {APP_NAME} service is newer than this GUI; update the GUI before reconnecting"
    );
    Ok(())
}




/// The Claude Code and Codex agent files of a pane's project and its user's home, read-only (ADR
/// 0010), as JSON for the window.
pub async fn read_specialists(term: u32, daemon: impl Into<Daemon>) -> Result<Value> {
    match request(ClientMsg::Query(Query::Specialists { term }), daemon).await? {
        Reply::Specialists(list) => Ok(serde_json::to_value(list)?),
        _ => bail!("The Maiker service gave an answer this app does not understand (specialists). Restart the service in Settings, or update the app so both are the same version."),
    }
}




pub async fn terminal_replay(
    id: u64,
    generation: u64,
    daemon_executable: PathBuf,
) -> Result<Vec<u8>> {
    let reply = request(
        ClientMsg::Query(Query::ConversationTerminalReplay {
            id: maitty_shared::conversation::ConversationId(id),
            generation,
        }),
        daemon_executable,
    )
    .await?;
    match reply {
        Reply::TerminalReplay(replay) => Ok(replay),
        _ => bail!("The Maiker service gave an answer this app does not understand (terminal replay). Restart the service in Settings, or update the app so both are the same version."),
    }
}

pub async fn send_terminal_input(
    id: u64,
    generation: u64,
    data: Vec<u8>,
    daemon_executable: PathBuf,
) -> Result<String> {
    anyhow::ensure!(
        !data.is_empty() && data.len() <= MAX_TERMINAL_INPUT_BYTES,
        "Terminal input must contain between 1 and {MAX_TERMINAL_INPUT_BYTES} bytes"
    );
    let (mut reader, mut writer) = ipc::open_or_spawn_for_user(&daemon_executable)
        .await
        .context("Could not reach the Maiker service")?;
    ipc::send_message(
        &mut writer,
        &ClientMsg::Command(Command::ConversationTerminalInput {
            id: maitty_shared::conversation::ConversationId(id),
            generation,
            data,
        }),
    )
    .await?;
    match receive_reply(&mut reader).await? {
        Reply::Ok => {}
        _ => bail!("The Maiker service gave an answer this app does not understand (terminal input). Restart the service in Settings, or update the app so both are the same version."),
    }
    ipc::send_message(
        &mut writer,
        &ClientMsg::Query(Query::ConversationTerminalScreen {
            id: maitty_shared::conversation::ConversationId(id),
            generation,
        }),
    )
    .await?;
    receive_reply(&mut reader)
        .await
        .and_then(|reply| match reply {
            Reply::Text(screen) => Ok(screen),
            _ => bail!("The Maiker service gave an answer this app does not understand (terminal screen). Restart the service in Settings, or update the app so both are the same version."),
        })
}

pub async fn resize_terminal(
    id: u64,
    generation: u64,
    cols: u16,
    rows: u16,
    daemon_executable: PathBuf,
) -> Result<()> {
    let reply = request(
        ClientMsg::Command(Command::ConversationTerminalResize {
            id: maitty_shared::conversation::ConversationId(id),
            generation,
            cols,
            rows,
        }),
        daemon_executable,
    )
    .await?;
    match reply {
        Reply::Ok => Ok(()),
        _ => bail!("The Maiker service gave an answer this app does not understand (terminal resize). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// What the checkout has changed and not committed, as the handoff brief lists it. Git is run as a program
/// with fixed arguments, never through a shell. The branch's committed changes are not listed here, and the
/// brief says so.
fn uncommitted_changes(checkout: &std::path::Path) -> std::result::Result<maitty_shared::handoff::Changed, String> {
    let status = run_git(checkout, &["status", "--porcelain", "-z", "--untracked-files=all"])?;
    let mut files = maitty_shared::handoff::uncommitted(&status);
    files.sort();
    files.dedup();
    Ok(maitty_shared::handoff::Changed { files, committed_unknown: Some("only uncommitted files are listed here".into()) })
}

/// Runs git with fixed arguments in `dir`; its output, or the line it complained with.
fn run_git(dir: &std::path::Path, args: &[&str]) -> std::result::Result<String, String> {
    const LIMIT: Duration = Duration::from_secs(20);
    run_program("git", dir, args, LIMIT)
}

/// The files that more than one of these checkouts (name, folder) changed since their branches parted. Git runs
/// off the caller's thread; a checkout git cannot read is left out.
pub async fn checkout_overlaps(checkouts: Vec<(String, PathBuf)>) -> Result<Vec<maitty_shared::overlap::Overlap>> {
    tokio::task::spawn_blocking(move || maitty_shared::overlap::between(&checkouts, &run_git))
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))
}

/// The text a new agent starts with when the work of the agent in pane `term` is handed to it: the task, the
/// branch, the uncommitted files and the end of the screen. This computer's panes only.
pub async fn handoff_brief(
    term: u32,
    agent: String,
    task: String,
    last_prompt: String,
    branch: Option<String>,
    checkout: PathBuf,
    daemon_executable: PathBuf,
) -> Result<String> {
    let screen = pane_terminal_screen(term, daemon_executable).await?;
    let folder = checkout.clone();
    let changed = tokio::task::spawn_blocking(move || uncommitted_changes(&folder))
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    Ok(maitty_shared::handoff::brief(
        &maitty_shared::handoff::Facts { pane: term, agent, task, last_prompt, branch, checkout, changed, screen },
        env!("APP_COMMAND"),
    ))
}

/// The visible screen of a terminal session, by its pane number.
async fn pane_terminal_screen(term: u32, daemon_executable: PathBuf) -> Result<String> {
    let reply = request(
        ClientMsg::Query(Query::TerminalScreen { term }),
        daemon_executable,
    )
    .await?;
    match reply {
        Reply::Text(screen) => Ok(screen),
        _ => bail!("The Maiker service gave an answer this app does not understand (terminal screen). Restart the service in Settings, or update the app so both are the same version."),
    }
}

pub async fn pane_terminal_replay(term: u32, daemon_executable: PathBuf) -> Result<Vec<u8>> {
    let reply = request(
        ClientMsg::Query(Query::TerminalReplay { term }),
        daemon_executable,
    )
    .await?;
    match reply {
        Reply::TerminalReplay(replay) => Ok(replay),
        _ => bail!("The Maiker service gave an answer this app does not understand (terminal replay). Restart the service in Settings, or update the app so both are the same version."),
    }
}

pub async fn pane_terminal_resize(
    term: u32,
    cols: u16,
    rows: u16,
    daemon_executable: PathBuf,
) -> Result<()> {
    let reply = request(
        PaneCommand::Resize { cols, rows }.message(term),
        daemon_executable,
    )
    .await?;
    match reply {
        Reply::Ok => Ok(()),
        _ => bail!("The Maiker service gave an answer this app does not understand (terminal resize). Restart the service in Settings, or update the app so both are the same version."),
    }
}





/// This computer's daemon as a live line for the panes this app owns (replays, then output),
/// started when none answers. The caller reads and writes it.
pub async fn open_terminal_line(daemon_executable: PathBuf) -> Result<(ipc::Reader, ipc::Writer)> {
    ipc::open_stream_for_user(&daemon_executable)
        .await
        .context("Could not reach the Maiker service")
}


/// Start a plain shell in a folder. The user types what they want to run in it.
pub async fn start_shell_session(cwd: PathBuf, daemon_executable: PathBuf) -> Result<Value> {
    let cwd = cwd.canonicalize().context("The start folder is not there. It may have been moved or deleted")?;
    if !cwd.is_dir() {
        bail!("The start folder is a file, not a folder. Pick a folder to start in.");
    }
    let reply = request(
        ClientMsg::Command(Command::NewWorkspace {
            cwd: Some(cwd),
            name: None,
            cmd: None,
        }),
        daemon_executable,
    )
    .await?;
    match reply {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (shell session). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// Run a command line in a new terminal session on this computer, named `name`. For a login that
/// needs a person (ssh asking for a password or a host key): the person answers in the pane.
pub async fn start_command_session(
    command: String,
    name: String,
    daemon_executable: PathBuf,
) -> Result<Value> {
    let reply = request(
        ClientMsg::Command(Command::NewWorkspace {
            cwd: None,
            name: Some(name),
            cmd: Some(command),
        }),
        daemon_executable,
    )
    .await?;
    match reply {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (reply to a command session). Restart the service in Settings, or update the app so both are the same version."),
    }
}


/// The agents a window may start by name, and the program each one runs.
const STARTABLE_AGENTS: [&str; 3] = ["claude", "codex", "gemini"];

/// The command line for an agent and its launch flags. Only a known agent runs, and a flag is one plain word
/// (letters, digits and `. _ : = @ / + -`), so nothing the window sends can add a second command.
fn agent_command(agent: &str, flags: &[String]) -> Result<String> {
    if !STARTABLE_AGENTS.contains(&agent) {
        bail!("{agent} cannot be started from here");
    }
    let plain = |word: &str| {
        !word.is_empty()
            && word
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._:=@/+-".contains(c))
    };
    if let Some(bad) = flags.iter().find(|word| !plain(word)) {
        bail!("{bad:?} is not a valid launch flag");
    }
    Ok(std::iter::once(agent).chain(flags.iter().map(String::as_str)).collect::<Vec<_>>().join(" "))
}

/// Start an agent as the first command of a new terminal session in a folder. The pane is the shell with the
/// agent already running in it, as if it had been typed, without waiting for the shell to be ready for typing.
pub async fn start_agent_session(
    cwd: PathBuf,
    agent: String,
    flags: Vec<String>,
    daemon_executable: PathBuf,
) -> Result<Value> {
    let command = agent_command(&agent, &flags)?;
    let cwd = cwd.canonicalize().context("The start folder is not there. It may have been moved or deleted")?;
    if !cwd.is_dir() {
        bail!("The start folder is a file, not a folder. Pick a folder to start in.");
    }
    let reply = request(
        ClientMsg::Command(Command::NewWorkspace {
            cwd: Some(cwd),
            name: None,
            cmd: Some(command),
        }),
        daemon_executable,
    )
    .await?;
    match reply {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (agent session). Restart the service in Settings, or update the app so both are the same version."),
    }
}

pub use maitty_shared::protocol::GITHUB_SIGN_IN_COMMAND;

/// The request that starts a terminal session in `cwd` running GitHub's sign-in, for this computer's daemon or
/// another machine's.
pub fn github_sign_in_message(cwd: PathBuf) -> ClientMsg {
    ClientMsg::Command(Command::NewWorkspace {
        cwd: Some(cwd),
        name: None,
        cmd: Some(GITHUB_SIGN_IN_COMMAND.to_owned()),
    })
}

/// Start GitHub's sign-in as the first command of a new terminal session on this computer, in `home`.
pub async fn start_github_sign_in(home: PathBuf, daemon_executable: PathBuf) -> Result<Value> {
    match request(github_sign_in_message(home), daemon_executable).await? {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (terminal session). Restart the service in Settings, or update the app so both are the same version."),
    }
}




/// Whether a daemon at `daemon_version` reads `message`. An older one passes over what it cannot read and never answers.
fn daemon_reads(message: &ClientMsg, daemon_version: u32) -> bool {
    daemon_version >= message.introduced_in()
}

/// Ask the running daemon for something it may be too old to know: true when it was asked and said yes.
async fn ask_if_known(message: ClientMsg) -> Result<bool> {
    answered_within(REQUEST_TIMEOUT, async {
        let (mut connection, version) = ipc::open_for_user_knowing_version()
            .await
            .context("Could not reach the Maiker service")?;
        if !daemon_reads(&message, version) {
            return Ok(false);
        }
        match ask(&mut connection, &message).await? {
            Reply::Ok => Ok(true),
            _ => bail!("The Maiker service gave an answer this app does not understand. Restart the service in Settings, or update the app so both are the same version."),
        }
    })
    .await
}

/// Ask the running daemon a question newer than the oldest daemon this app talks to. An older one would
/// never answer it, so it is refused in words instead of left to time out.
async fn ask_running_daemon_if_it_reads(message: &ClientMsg) -> Result<Reply> {
    answered_within(REQUEST_TIMEOUT, async {
        let (mut connection, version) = ipc::open_for_user_knowing_version()
            .await
            .context("Could not reach the Maiker service")?;
        refuse_unless_daemon_reads(message, version)?;
        ask(&mut connection, message).await
    })
    .await
}

/// Change a shared setting whose key is newer than the oldest daemon this app talks to (the helper settings). An
/// older daemon cannot read the key and would pass over it without a word, so it is refused in words; the running
/// one answers that it took the change, or says why not.
pub async fn set_newer_shared_setting(
    key: maitty_shared::settings_view::SettingKey,
    value: maitty_shared::settings_view::SettingValue,
) -> Result<()> {
    let message = ClientMsg::Command(Command::SetSetting { key, value });
    match ask_running_daemon_if_it_reads(&message).await? {
        Reply::Ok => Ok(()),
        _ => bail!("The Maiker service gave an answer this app does not understand (a setting). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// Refuses `message` in words when the running daemon is too old to read it, for a request sent on another
/// connection (the window's own line), which cannot tell the daemon's version itself.
pub async fn refuse_unless_running_daemon_reads(message: &ClientMsg) -> Result<()> {
    answered_within(REQUEST_TIMEOUT, async {
        let (_connection, version) = ipc::open_for_user_knowing_version()
            .await
            .context("Could not reach the Maiker service")?;
        refuse_unless_daemon_reads(message, version)
    })
    .await
}

/// Whether a repository question is newer than the oldest daemon this app talks to, so the running daemon's
/// version is checked before it is asked.
fn repo_question_needs_version(message: &ClientMsg) -> bool {
    message.introduced_in() > COMPATIBLE_SINCE
}

/// Refuses `message` in words when a daemon at `daemon_version` would never answer it.
fn refuse_unless_daemon_reads(message: &ClientMsg, daemon_version: u32) -> Result<()> {
    if !daemon_reads(message, daemon_version) {
        bail!(
            "the Maiker service running is older than this app and cannot answer this yet: restart it (Settings › Daemon)"
        );
    }
    Ok(())
}

/// What may be held for a starting agent: some words, and not more than the daemon is asked to keep.
fn held_message(text: String) -> Result<PaneCommand> {
    if text.trim().is_empty() {
        bail!("there is no message to hold");
    }
    if text.len() > MAX_HELD_MESSAGE_BYTES {
        bail!("the message is too long to hold for the agent");
    }
    Ok(PaneCommand::SendWhenReady(text))
}

pub async fn send_when_ready(
    term: u32,
    text: String,
    operation: Option<u64>,
    daemon_executable: PathBuf,
) -> Result<Value> {
    let reply = send_named(held_message(text)?.message(term), operation, daemon_executable).await?;
    match reply {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (reply to a held message). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// `send_when_ready` on another machine's daemon, on a line of its own, so that an answer comes back:
/// a message handed to the machine's long line is lost without a word when that line is already dead.
pub async fn send_when_ready_there(term: u32, text: String, there: Daemon) -> Result<Value> {
    match request(held_message(text)?.message(term), there).await? {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The machine gave an answer this app does not understand (reply to a held message). Update Maiker on both computers to the same version."),
    }
}

/// Sends a held message to this computer's daemon, named by `operation` when that daemon
/// honours it, so a retry is acknowledged instead of typed twice.
async fn send_named(
    message: ClientMsg,
    operation: Option<u64>,
    daemon_executable: PathBuf,
) -> Result<Reply> {
    let Some(operation) = operation else {
        return request(message, daemon_executable).await;
    };
    answered_within(REQUEST_TIMEOUT, async {
        match ipc::open_for_user_knowing_version().await {
            Ok((mut connection, version)) => {
                ask(&mut connection, &named_send(message, operation, version)).await
            }
            // No daemon is running: the one `request` starts has no earlier send to match a retry against.
            Err(error) if ipc::other_version(&error).is_none() => {
                request(message, daemon_executable).await
            }
            Err(error) => Err(error),
        }
    })
    .await
}

/// `message` carrying `operation` when a daemon at `daemon_version` honours it. An older daemon reads
/// the field and ignores it, so a retry there would be typed twice: it is sent the message unnamed.
fn named_send(message: ClientMsg, operation: u64, daemon_version: u32) -> ClientMsg {
    let mut named = message.clone();
    if let ClientMsg::Command(Command::SendWhenReady { operation: slot, .. }) = &mut named {
        *slot = Some(operation);
    }
    if daemon_reads(&named, daemon_version) {
        named
    } else {
        message
    }
}

pub async fn rename_terminal_session(
    term: u32,
    name: String,
    daemon_executable: PathBuf,
) -> Result<Value> {
    let reply = request(PaneCommand::Rename(name).message(term), daemon_executable).await?;
    match reply {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (rename). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// `rename_terminal_session` on another machine's daemon, answered like `send_when_ready_there`.
pub async fn rename_terminal_session_there(term: u32, name: String, there: Daemon) -> Result<Value> {
    match request(PaneCommand::Rename(name).message(term), there).await? {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The machine gave an answer this app does not understand (rename). Update Maiker on both computers to the same version."),
    }
}

/// A read-only question about the repository a pane is in, asked of the daemon that owns the
/// pane; that daemon scopes it to the pane's own checkout. A question newer than the oldest local
/// daemon this app talks to is refused in words when the running one is older.
pub async fn repo_query(term: u32, question: maitty_shared::repo::RepoRequest, daemon: impl Into<Daemon>) -> Result<Value> {
    let message = ClientMsg::Query(Query::Repo {
        term,
        tag: 0,
        request: question,
    });
    let reply = match daemon.into() {
        Daemon::Local(_) if repo_question_needs_version(&message) => ask_running_daemon_if_it_reads(&message).await?,
        daemon => request(message, daemon).await.map_err(|error| said_of_a_chat(term, error))?,
    };
    match reply {
        Reply::Repo { reply, .. } => Ok(serde_json::to_value(reply)?),
        _ => bail!("The Maiker service gave an answer this app does not understand (repository). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// Save an editor's text over an existing file of the checkout `term` is in, when the file is still
/// the `version` the editor read (`None`: overwrite). The answer is `{"Saved": {"version"}}` or
/// `"ChangedOnDisk"`, as the daemon gave it; this computer's daemon from before saving is refused in words (a
/// machine's is never older than this app: the window turns that away when it connects).
pub async fn save_project_file(term: u32, path: String, contents: String, version: Option<String>, daemon: impl Into<Daemon>) -> Result<Value> {
    let message = ClientMsg::Command(Command::SaveFile {
        term,
        tag: 0,
        path,
        contents,
        version,
    });
    let reply = match daemon.into() {
        Daemon::Local(_) => ask_running_daemon_if_it_reads(&message).await?,
        daemon => request(message, daemon).await?,
    };
    match reply {
        Reply::Repo {
            reply: reply @ (maitty_shared::repo::RepoReply::Saved { .. } | maitty_shared::repo::RepoReply::ChangedOnDisk),
            ..
        } => Ok(serde_json::to_value(reply)?),
        _ => bail!("daemon returned an unexpected save reply"),
    }
}

/// Another machine's daemon from before `CHAT_FOLDER_SINCE` takes a chat's folder for a pane it does
/// not have; its answer says what to do about it instead.
fn said_of_a_chat(place: u32, error: anyhow::Error) -> anyhow::Error {
    if maitty_shared::protocol::chat_in(place).is_some() && format!("{error:#}").contains("no pane") {
        return anyhow::anyhow!("the Maiker service there is older than this app and cannot read a chat's folder yet: update Maiker on that machine");
    }
    error
}

/// Which commit name and email git uses on a daemon's machine, and its folder rules, as a
/// `GitIdentityReport` in JSON. The daemon reads them and writes nothing.
pub async fn git_identities(daemon: impl Into<Daemon>) -> Result<Value> {
    match request(ClientMsg::Query(Query::GitIdentities { tag: 0 }), daemon).await? {
        Reply::GitIdentities { report, .. } => Ok(serde_json::to_value(report)?),
        _ => bail!("The Maiker service gave an answer this app does not understand (answer about who commits). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// Preview, write or remove a folder's rule on a daemon's machine. The lines it would write, wrote
/// or took away, by file, as JSON; or an error whose text is the daemon's one line saying why not.
pub async fn git_identity_rule(change: maitty_shared::protocol::GitRuleChange, daemon: impl Into<Daemon>) -> Result<Value> {
    match request(ClientMsg::Query(Query::GitIdentityRule { change, tag: 0 }), daemon).await? {
        Reply::GitIdentityRuleDone { outcome: Ok(files), .. } => Ok(serde_json::to_value(files)?),
        Reply::GitIdentityRuleDone { outcome: Err(why), .. } => bail!("{why}"),
        _ => bail!("The Maiker service gave an answer this app does not understand (answer about a folder's rule). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// List or remove skills on this computer, as `Result<ExtReply, ExtError>` in JSON. A daemon
/// older than the question is refused in words.
pub async fn skills(request: maitty_shared::extensions::ExtRequest) -> Result<Value> {
    match ask_running_daemon_if_it_reads(&ClientMsg::Query(Query::Extensions { request, tag: 0 })).await? {
        Reply::Extensions { answer, .. } => Ok(serde_json::to_value(answer)?),
        _ => bail!("The Maiker service gave an answer this app does not understand (skills). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// The text of one skill's `SKILL.md` on this computer, as `Result<String, ExtError>` in JSON.
pub async fn skill_file(target: maitty_shared::extensions::ExtTarget) -> Result<Value> {
    match ask_running_daemon_if_it_reads(&ClientMsg::Query(Query::SkillFile { target, tag: 0 })).await? {
        Reply::SkillFile { answer, .. } => Ok(serde_json::to_value(answer)?),
        _ => bail!("The Maiker service gave an answer this app does not understand (a skill's file). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// How long an answer to `request` is waited for: a little longer than the daemon gives it, so
/// the daemon's own "stopped after" line is what arrives.
fn git_request_timeout(request: &maitty_shared::protocol::GitRequest) -> Duration {
    use maitty_shared::protocol::{GIT_COMMIT_LIMIT_SECS, GIT_SYNC_LIMIT_SECS, GitRequest};
    const SLACK_SECS: u64 = 15;
    Duration::from_secs(SLACK_SECS + match request {
        GitRequest::Commit { .. } => GIT_COMMIT_LIMIT_SECS,
        GitRequest::Fetch | GitRequest::Pull | GitRequest::Push | GitRequest::PullRequest => GIT_SYNC_LIMIT_SECS,
    })
}

/// Have the daemon that owns pane `term` do `request` to the checkout the pane is in. The line
/// saying what happened, or an error whose text is the daemon's one line saying why not.
pub async fn git_request(term: u32, request: maitty_shared::protocol::GitRequest, daemon: impl Into<Daemon>) -> Result<String> {
    let limit = git_request_timeout(&request);
    let asked = ClientMsg::Query(Query::Git { term, request, tag: 0 });
    match request_within(asked, daemon, limit).await? {
        Reply::GitDone { outcome: Ok(line), .. } => Ok(line),
        Reply::GitDone { outcome: Err(why), .. } => bail!("{why}"),
        _ => bail!("The Maiker service gave an answer this app does not understand (git). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// Have the daemon that owns pane `term` discard the uncommitted changes of the one file `path`
/// in the checkout the pane is in. The line saying what it did, or an error whose text is the
/// daemon's one line saying why not. This computer's daemon may be older than the app and would
/// never answer, so it is refused in words; another machine's is on this version or not used.
pub async fn discard_file(term: u32, path: String, daemon: impl Into<Daemon>) -> Result<String> {
    let limit = Duration::from_secs(maitty_shared::discard::DISCARD_LIMIT_SECS + DISCARD_SLACK_SECS);
    let asked = ClientMsg::Query(Query::DiscardFile { term, path, tag: 0 });
    let reply = match daemon.into() {
        Daemon::Local(_) => {
            answered_within(limit, async {
                let (mut connection, version) = ipc::open_for_user_knowing_version()
                    .await
                    .context("Could not reach the Maiker service")?;
                refuse_unless_daemon_reads(&asked, version)?;
                ask(&mut connection, &asked).await
            })
            .await?
        }
        remote => request_within(asked, remote, limit).await?,
    };
    match reply {
        Reply::GitDone { outcome: Ok(line), .. } => Ok(line),
        Reply::GitDone { outcome: Err(why), .. } => bail!("{why}"),
        _ => bail!("The Maiker service gave an answer this app does not understand (discard). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// How much longer than the daemon gives a discard its answer is waited for, so the daemon's own
/// "stopped after" line is what arrives.
const DISCARD_SLACK_SECS: u64 = 15;

/// `git worktree add` for `branch` next to the repository `term` is in (new from `base`, or the
/// repo's HEAD); the daemon opens it as a new session. `branch` names an existing branch to
/// check it out instead. `daemon` is the one that owns the pane: this computer's, or another
/// machine's, whose list is asked of it for the pane's workspace.
pub async fn new_worktree_session(
    term: u32,
    branch: String,
    base: Option<String>,
    daemon: impl Into<Daemon>,
) -> Result<Value> {
    let daemon = daemon.into();
    let snapshot = match request(ClientMsg::Query(Query::List), daemon.clone()).await? {
        Reply::List(snapshot) => snapshot,
        _ => bail!("The Maiker service gave an answer this app does not understand (session list). Restart the service in Settings, or update the app so both are the same version."),
    };
    let ws = snapshot
        .workspaces
        .iter()
        .find(|workspace| {
            workspace
                .tabs
                .iter()
                .any(|tab| tab.layout.leaves().contains(&term))
        })
        .map(|workspace| workspace.id)
        .with_context(|| format!("pane {term} is not open"))?;
    let reply = request(
        ClientMsg::Command(Command::NewWorktree {
            ws,
            branch,
            base,
            cmd: None,
            split: None,
            from: None,
            agent: None,
            prompt: None,
        }),
        daemon,
    )
    .await?;
    match reply {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (worktree). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// How long removing worktrees may take: the daemon answers once every folder is gone, and deleting a large
/// checkout (a `node_modules`, a build folder) is slow, on Windows above all.
const TIDY_WORKTREES_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Remove worktrees (a folder and whether to go on with uncommitted changes in it, which are lost). The daemon
/// keeps one something still runs in, and answers once it is done: `{removed: [folder], kept: [{path, why}]}`, by
/// the folders as they were asked for, or null from a daemon before `WORKTREES_TIDIED_SINCE`, which does not say,
/// so the caller looks again.
pub async fn tidy_worktrees(items: Vec<(PathBuf, bool)>, daemon: impl Into<Daemon>) -> Result<Value> {
    let message = ClientMsg::Command(Command::TidyWorktrees { items, answer_each: true });
    tidied_json(request_within(message, daemon, TIDY_WORKTREES_TIMEOUT).await?)
}

/// Every worktree a daemon keeps in its worktrees folder, each repository's list with its main
/// checkout first (`Query::KeptWorktrees`). This computer's service too old to answer is refused in
/// words; another machine's is always this app's version.
pub async fn kept_worktrees(daemon: impl Into<Daemon>) -> Result<Value> {
    let message = ClientMsg::Query(Query::KeptWorktrees);
    let reply = match daemon.into() {
        Daemon::Local(_) => ask_running_daemon_if_it_reads(&message).await?,
        remote => request(message, remote).await?,
    };
    match reply {
        Reply::Worktrees(list) => Ok(serde_json::to_value(list)?),
        _ => bail!("The Maiker service gave an answer this app does not understand (worktrees). Restart the service in Settings, or update the app so both are the same version."),
    }
}

fn tidied_json(reply: Reply) -> Result<Value> {
    match reply {
        Reply::WorktreesTidied { removed, kept } => Ok(json!({
            "removed": removed.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>(),
            "kept": kept.iter().map(|(path, why)| json!({ "path": path.to_string_lossy(), "why": why })).collect::<Vec<_>>(),
        })),
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (worktree). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// Where the worktree at `folder` of the repository at `repo` stands, as its machine's daemon
/// reads it (`gh` and `worktree.inactive_days` included), with `missing` set when git still lists
/// it but its folder is gone. This computer's daemon built before the question is told so in
/// words, since it would never answer; another machine's is always this app's version.
pub async fn worktree_standing(repo: PathBuf, folder: PathBuf, daemon: impl Into<Daemon>) -> Result<Value> {
    let message = ClientMsg::Query(Query::WorktreeStanding { repo, folder });
    let remote @ Daemon::Remote(_) = daemon.into() else {
        return local_worktree_standing(message).await;
    };
    match request(message, remote).await? {
        Reply::WorktreeStanding(standing) => standing_shown(standing),
        _ => bail!("The Maiker service gave an answer this app does not understand (worktree standing). Restart the service in Settings, or update the app so both are the same version."),
    }
}

async fn local_worktree_standing(message: ClientMsg) -> Result<Value> {
    answered_within(REQUEST_TIMEOUT, async {
        let (mut connection, version) = ipc::open_for_user_knowing_version()
            .await
            .context("Could not reach the Maiker service")?;
        if !daemon_reads(&message, version) {
            bail!(
                "the Maiker service running is older than this app and cannot say where a worktree stands: restart it (Settings › Daemon)"
            );
        }
        match ask(&mut connection, &message).await? {
            Reply::WorktreeStanding(standing) => standing_shown(standing),
            _ => bail!("The Maiker service gave an answer this app does not understand (worktree standing). Restart the service in Settings, or update the app so both are the same version."),
        }
    })
    .await
}

fn standing_shown(standing: Option<maitty_shared::protocol::WorktreeStanding>) -> Result<Value> {
    let missing = standing.is_none();
    let mut shown = serde_json::to_value(standing.unwrap_or_default())?;
    shown["missing"] = Value::Bool(missing);
    Ok(shown)
}

/// How long a worktree for a branch may take, connecting included. The repo's setup hook runs
/// before the daemon answers (it may take ten minutes), so the usual request limit is too short.
const BRANCH_WORKTREE_TIMEOUT: Duration = Duration::from_secs(11 * 60);

/// A worktree of `project` on `branch`, made by the daemon of the machine the project is on, the
/// way every other one is: trusted like its repo, the repo's setup run, tracked for tidy-up. The
/// answer is its folder there, the place to start an agent. This computer's daemon built before the
/// command is told so in words, since it would never answer; another machine's is on this version
/// or not used.
///
/// With `base`, `branch` is a new branch cut from it, so the worktree is a copy of `base` and never `base` itself.
pub async fn branch_worktree(project: PathBuf, branch: String, base: Option<String>, daemon: impl Into<Daemon>) -> Result<Value> {
    let message = ClientMsg::Command(Command::BranchWorktree { project, branch, base });
    let reply = match daemon.into() {
        Daemon::Local(_) => {
            answered_within(BRANCH_WORKTREE_TIMEOUT, async {
                let (mut connection, version) = ipc::open_for_user_knowing_version()
                    .await
                    .context("Could not reach the Maiker service")?;
                if !daemon_reads(&message, version) {
                    bail!(
                        "the Maiker service running is older than this app and cannot make a worktree yet: restart it (Settings › Daemon), then try again"
                    );
                }
                ask(&mut connection, &message).await
            })
            .await?
        }
        remote => request_within(message, remote, BRANCH_WORKTREE_TIMEOUT).await?,
    };
    match reply {
        Reply::Text(folder) => Ok(Value::String(folder)),
        _ => bail!("The Maiker service gave an answer this app does not understand (worktree). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// Where `query` appears in what the app's terminal sessions printed recently.
pub async fn search_panes(query: String, daemon_executable: PathBuf) -> Result<Value> {
    let reply = request(
        ClientMsg::Query(Query::PaneSearch { query }),
        daemon_executable,
    )
    .await?;
    match reply {
        Reply::Search(hits) => Ok(serde_json::to_value(hits)?),
        _ => bail!("The Maiker service gave an answer this app does not understand (search). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// What agents reported using over `period`: totals, per session and per day.
pub async fn usage_report(
    period: maitty_shared::usage_report::UsagePeriod,
    daemon_executable: PathBuf,
) -> Result<Value> {
    let reply = request(
        ClientMsg::Query(Query::UsageReport { period }),
        daemon_executable,
    )
    .await?;
    match reply {
        Reply::UsageReport(report) => Ok(serde_json::to_value(report)?),
        _ => bail!("The Maiker service gave an answer this app does not understand (usage). Restart the service in Settings, or update the app so both are the same version."),
    }
}






/// End a terminal session with an undo window: the daemon hides it at once and closes it after
/// the window unless `undo_close_terminal_session` comes first.
pub async fn close_session_with_undo(term: u32, daemon_executable: PathBuf) -> Result<Value> {
    let reply = request(PaneCommand::CloseSession.message(term), daemon_executable).await?;
    match reply {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (close). Restart the service in Settings, or update the app so both are the same version."),
    }
}






/// The user looked at a pane: the daemon turns a finished agent's done into idle.
/// The words the window uses for each answer to a helper request.
pub fn helper_choice(word: &str) -> Result<maitty_shared::protocol::HelperChoice> {
    use maitty_shared::protocol::HelperChoice;
    match word {
        "allow" => Ok(HelperChoice::Allow),
        "always" => Ok(HelperChoice::Always),
        "no" => Ok(HelperChoice::No),
        _ => bail!("unknown answer to a helper request"),
    }
}

pub async fn answer_helpers(
    term: u32,
    choice: maitty_shared::protocol::HelperChoice,
    daemon_executable: PathBuf,
) -> Result<Value> {
    let reply = request(PaneCommand::AnswerHelpers(choice).message(term), daemon_executable).await?;
    match reply {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (helper answer). Restart the service in Settings, or update the app so both are the same version."),
    }
}



/// The open pull requests of the repository `folder` is in, from the daemon of the machine the folder is on, where
/// `gh` and its sign-in are; `fresh` asks past the list that daemon keeps for a minute. This computer's daemon may
/// be older than the question and is then refused in words; another machine's is on this version or not used.
/// The daemon gives `gh` less time than a request has, so the usual limit is enough.
pub async fn pull_requests(
    folder: String,
    fresh: bool,
    daemon: impl Into<Daemon>,
) -> Result<maitty_shared::protocol::GitHubAnswer<maitty_shared::protocol::ProjectPulls>> {
    let message = ClientMsg::Query(Query::PullRequests { folder, fresh, tag: 0 });
    let reply = match daemon.into() {
        Daemon::Local(_) => ask_running_daemon_if_it_reads(&message).await?,
        remote => request(message, remote).await?,
    };
    match reply {
        Reply::PullRequests { answer, .. } => Ok(answer),
        _ => bail!("The Maiker service gave an answer this app does not understand (pull requests). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// Pull request `number` of the repository `folder` is in, in full, asked of the same daemon `pull_requests` asks.
/// The daemon gives its calls of `gh` less time than a request has.
pub async fn pull_request(
    folder: String,
    number: u32,
    fresh: bool,
    daemon: impl Into<Daemon>,
) -> Result<maitty_shared::protocol::GitHubAnswer<maitty_shared::pull_detail::PullAnswer>> {
    let message = ClientMsg::Query(Query::PullRequest { folder, number, fresh, tag: 0 });
    let reply = match daemon.into() {
        Daemon::Local(_) => ask_running_daemon_if_it_reads(&message).await?,
        remote => request(message, remote).await?,
    };
    match reply {
        Reply::PullRequest { answer, .. } => Ok(answer),
        _ => bail!("The Maiker service gave an answer this app does not understand (pull request). Restart the service in Settings, or update the app so both are the same version."),
    }
}

/// How long a report waits for a daemon's log: an older daemon never answers.
const SERVICE_LOG_TIMEOUT: Duration = Duration::from_secs(4);

/// The end of another machine's service log. This computer's is read from its file, which works
/// when its service does not.
pub async fn service_log(daemon: impl Into<Daemon>) -> Result<String> {
    match request_within(ClientMsg::Query(Query::ServiceLog), daemon, SERVICE_LOG_TIMEOUT).await? {
        Reply::Text(log) => Ok(log),
        _ => bail!("the answer was not a log"),
    }
}

/// The person's answer to a chat that asked to start helpers (ADR 0016). A service too old to
/// read the command is refused in words here.
pub async fn answer_chat_helpers(
    conversation: u64,
    choice: maitty_shared::protocol::HelperChoice,
) -> Result<Value> {
    let message = ClientMsg::Command(Command::AnswerChatHelpers {
        conversation: maitty_shared::conversation::ConversationId(conversation),
        choice,
    });
    match ask_running_daemon_if_it_reads(&message).await? {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (helper answer). Restart the service in Settings, or update the app so both are the same version."),
    }
}




/// The person's answer to an agent's request for a secret (`value`: the secret, or None to decline). The value
/// goes into the message as `SecretText`, which prints as `<hidden>`, and is not kept or logged here.
pub async fn answer_secret(id: u64, value: Option<String>, daemon_executable: PathBuf) -> Result<Value> {
    let message = ClientMsg::Command(Command::AnswerSecret {
        id,
        value: value.map(maitty_shared::protocol::SecretText),
    });
    match request(message, daemon_executable).await? {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (secret). Restart the service in Settings, or update the app so both are the same version."),
    }
}

pub async fn mark_terminal_seen(term: u32, daemon_executable: PathBuf) -> Result<Value> {
    let reply = request(PaneCommand::Seen.message(term), daemon_executable).await?;
    match reply {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (mark-seen reply). Restart the service in Settings, or update the app so both are the same version."),
    }
}







pub async fn rename_conversation(
    id: u64,
    title: String,
    daemon: impl Into<Daemon>,
) -> Result<Value> {
    let reply = request(
        ClientMsg::Command(Command::ConversationRename {
            id: maitty_shared::conversation::ConversationId(id),
            title,
        }),
        daemon,
    )
    .await?;
    match reply {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (rename). Restart the service in Settings, or update the app so both are the same version."),
    }
}


/// The window shows a finished chat, so its done becomes idle. This computer's daemon from before the command is
/// not asked (it would never answer) and the chat keeps its done; another machine's is on this version.
pub async fn mark_conversation_seen(id: u64, daemon: impl Into<Daemon>) -> Result<Value> {
    let message = ClientMsg::Command(Command::ConversationMarkSeen {
        id: maitty_shared::conversation::ConversationId(id),
    });
    match daemon.into() {
        Daemon::Local(_) => {
            ask_if_known(message).await?;
        }
        remote => match request(message, remote).await? {
            Reply::Ok => {}
            _ => bail!("The Maiker service gave an answer this app does not understand (seen). Restart the service in Settings, or update the app so both are the same version."),
        },
    }
    Ok(Value::Null)
}





/// Close a chat with an undo window: the daemon hides it at once and ends it when the window passes.
pub async fn close_conversation_with_undo(id: u64, generation: u64, daemon: impl Into<Daemon>) -> Result<Value> {
    let reply = request(
        ClientMsg::Command(Command::ConversationClose {
            id: maitty_shared::conversation::ConversationId(id),
            generation,
        }),
        daemon,
    )
    .await?;
    match reply {
        Reply::Ok => Ok(Value::Null),
        _ => bail!("The Maiker service gave an answer this app does not understand (close). Restart the service in Settings, or update the app so both are the same version."),
    }
}







/// The agent sessions this computer's daemon recorded as closed, newest first, each with `folder_present`: whether its
/// folder is still there, looked at off the async workers. Null when the daemon running is older than the question.
pub async fn closed_sessions() -> Result<Value> {
    let message = ClientMsg::Query(Query::ClosedSessions);
    answered_within(REQUEST_TIMEOUT, async {
        let (mut connection, version) = ipc::open_for_user_knowing_version()
            .await
            .context("Could not reach the Maiker service")?;
        if !daemon_reads(&message, version) {
            return Ok(Value::Null);
        }
        match ask(&mut connection, &message).await? {
            Reply::ClosedSessions(list) => with_folder_presence(list, FOLDER_LOOK_LIMIT, |path| path.is_dir()).await,
            _ => bail!("The Maiker service gave an answer this app does not understand (closed sessions). Restart the service in Settings, or update the app so both are the same version."),
        }
    })
    .await
}

/// The conversations Claude and Codex saved in any folder of this computer that the daemon does not run,
/// newest first, as the daemon's `ImportableChat` list, for Bring in sessions. Null when the daemon running is
/// older than the question: it would never answer.
pub async fn importable_chats() -> Result<Value> {
    let message = ClientMsg::Query(Query::ImportableChats { tag: 0 });
    answered_within(REQUEST_TIMEOUT, async {
        let (mut connection, version) = ipc::open_for_user_knowing_version()
            .await
            .context("Could not reach the Maiker service")?;
        if !daemon_reads(&message, version) {
            return Ok(Value::Null);
        }
        match ask(&mut connection, &message).await? {
            Reply::ImportableChats { chats, .. } => Ok(serde_json::to_value(chats)?),
            _ => bail!("The Maiker service gave an answer this app does not understand (sessions to bring in). Restart the service in Settings, or update the app so both are the same version."),
        }
    })
    .await
}

/// Have this computer's daemon reopen a closed session it keeps, making its worktree again when the folder is gone.
/// The daemon starts the agent itself. False when the daemon running is from before this and was not asked.
pub async fn reopen_closed_session(agent: String, session: String) -> Result<Value> {
    let asked = ask_if_known(reopen_closed_message(agent, session)).await?;
    Ok(Value::Bool(asked))
}

/// Have this computer's daemon stop the Claude or Codex `pid`, started at `started`, that runs outside its panes, so its
/// conversation can be resumed here. True once it is gone; false when the daemon running is from before this and was
/// not asked. The daemon's refusal is the error.
pub async fn stop_elsewhere(pid: u32, started: u64) -> Result<Value> {
    let asked = ask_if_known(ClientMsg::Command(Command::StopElsewhere { pid, started })).await?;
    Ok(Value::Bool(asked))
}

fn reopen_closed_message(agent: String, session: String) -> ClientMsg {
    ClientMsg::Command(Command::ReopenClosedSession { agent, session })
}

/// Have this computer's daemon make the removed folder of a closed or saved session it keeps again, starting nothing,
/// so the window starts the session there in the view it shows. The folder as a string, or null when the daemon running
/// is from before this and was not asked.
pub async fn ready_closed_folder(agent: String, session: String) -> Result<Value> {
    let message = ClientMsg::Command(Command::ReadyClosedFolder { agent, session });
    answered_within(REQUEST_TIMEOUT, async {
        let (mut connection, version) = ipc::open_for_user_knowing_version()
            .await
            .context("Could not reach the Maiker service")?;
        if !daemon_reads(&message, version) {
            return Ok(Value::Null);
        }
        match ask(&mut connection, &message).await? {
            Reply::ClosedFolderReady { folder } => Ok(Value::String(folder.to_string_lossy().into_owned())),
            _ => bail!("The Maiker service gave an answer this app does not understand (closed session's folder). Restart the service in Settings, or update the app so both are the same version."),
        }
    })
    .await
}



/// The sessions this computer's daemon kept open in `project`, each with `folder_present` as `closed_sessions` gives it,
/// so the window knows which to start in place and which the daemon has to make again. Null when the daemon running is
/// older than the question.
pub async fn workspace(project: PathBuf) -> Result<Value> {
    let message = ClientMsg::Query(Query::Workspace { project });
    answered_within(REQUEST_TIMEOUT, async {
        let (mut connection, version) = ipc::open_for_user_knowing_version()
            .await
            .context("Could not reach the Maiker service")?;
        if !daemon_reads(&message, version) {
            return Ok(Value::Null);
        }
        match ask(&mut connection, &message).await? {
            Reply::Workspace(list) => with_folder_presence(list, FOLDER_LOOK_LIMIT, |path| path.is_dir()).await,
            _ => bail!("The Maiker service gave an answer this app does not understand (saved workspace). Restart the service in Settings, or update the app so both are the same version."),
        }
    })
    .await
}

/// How long the closed sessions' folders are looked for, all of them together.
const FOLDER_LOOK_LIMIT: Duration = Duration::from_secs(2);

/// Each closed or saved session as JSON with `folder_present`. The folders are looked at side by side on blocking threads, and
/// one that has not answered by `limit` (a network share that is gone can hang for a long time) reads as missing.
async fn with_folder_presence(
    list: Vec<maitty_shared::protocol::ClosedSession>,
    limit: Duration,
    look: impl Fn(&std::path::Path) -> bool + Send + Sync + Clone + 'static,
) -> Result<Value> {
    let deadline = tokio::time::Instant::now() + limit;
    let looks: Vec<_> = list
        .iter()
        .map(|closed| {
            let (cwd, look) = (closed.cwd.clone(), look.clone());
            tokio::task::spawn_blocking(move || look(&cwd))
        })
        .collect();
    let mut rows = Vec::with_capacity(list.len());
    for (closed, folder_look) in list.into_iter().zip(looks) {
        let folder_present = match tokio::time::timeout_at(deadline, folder_look).await {
            Ok(answer) => answer.context("looking for a closed session's folder")?,
            Err(_) => false,
        };
        let mut row = serde_json::to_value(closed)?;
        row["folder_present"] = Value::Bool(folder_present);
        rows.push(row);
    }
    Ok(Value::Array(rows))
}



/// What a new conversation may do. The provider enforces it; Maiker only picks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permissions {
    ReadOnly,
    WorkspaceWrite,
    /// No sandbox and no approval prompts. Chosen only on request.
    FullAccess,
}

impl Permissions {
    pub fn parse(text: &str) -> Result<Self> {
        match text {
            "read-only" => Ok(Self::ReadOnly),
            "workspace-write" => Ok(Self::WorkspaceWrite),
            "full-access" => Ok(Self::FullAccess),
            other => bail!("unknown permissions {other:?}"),
        }
    }

}




















/// The folders a program of this computer is searched in: PATH as the system has it now, then where
/// installers put programs.
fn search_path() -> Result<std::ffi::OsString> {
    let path = maitty_host_programs::path_now();
    maitty_host_programs::with_installers(path.as_deref()).ok_or_else(|| anyhow::anyhow!("PATH is not set"))
}

pub fn claude_executable() -> Result<PathBuf> {
    #[cfg(windows)]
    {
        windows_claude_from(&search_path()?)
            .ok_or_else(|| anyhow::anyhow!("Claude Code is not installed: no claude.exe or claude.cmd on PATH"))
    }
    #[cfg(not(windows))]
    {
        executable_from_path("claude", &search_path()?)
    }
}

/// Where Claude Code is on Windows. Its native installer leaves a `claude.exe`, an npm install only
/// a `claude.cmd`; either runs it, so neither leaves the window without Claude Code's own model list.
#[cfg(any(windows, test))]
fn windows_claude_from(path: &std::ffi::OsStr) -> Option<PathBuf> {
    match maitty_host_programs::find(&["claude.exe"], path) {
        Some(file) => Some(file.canonicalize().unwrap_or(file)),
        // A batch file runs through cmd, which cannot start one by a `\\?\` path, so it is not canonicalized.
        None => maitty_host_programs::find(&["claude.cmd"], path),
    }
}


pub fn codex_app_server_executable() -> Result<PathBuf> {
    #[cfg(windows)]
    {
        windows_codex_app_server_executable()
    }
    #[cfg(not(windows))]
    {
        executable_from_path("codex", &search_path()?)
    }
}

#[cfg(windows)]
fn windows_codex_app_server_executable() -> Result<PathBuf> {
    let path = search_path()?;
    executable_from_path("codex", &path).or_else(|error| {
        maitty_host_programs::npm_codex(&path)
            .and_then(|executable| executable.canonicalize().ok())
            .ok_or_else(|| error.context("Codex executable not found on PATH or in common Windows npm locations"))
    })
}


fn executable_from_path(tool: &str, path: &std::ffi::OsStr) -> Result<PathBuf> {
    let extensions: &[&str] = if cfg!(windows) { &["exe"] } else { &[""] };
    for directory in std::env::split_paths(path) {
        for extension in extensions {
            let name = if extension.is_empty() {
                tool.to_string()
            } else {
                format!("{tool}.{extension}")
            };
            let candidate = directory.join(name);
            if !maitty_host_programs::is_program(&candidate) {
                continue;
            }
            #[cfg(unix)]
            {
                let file_name = candidate
                    .file_name()
                    .ok_or_else(|| anyhow::anyhow!("Executable path has no file name"))?;
                let parent = candidate
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or(std::path::Path::new("."));
                return Ok(std::fs::canonicalize(parent)?.join(file_name));
            }
            #[cfg(windows)]
            return candidate.canonicalize().map_err(Into::into);
        }
    }
    bail!("{tool} is not installed as a native executable on PATH")
}

/// How long one request may take, connecting included. The slowest answers (a diff of a large
/// tree, a new checkout) take seconds; a daemon that says nothing for this long is stuck, and the
/// window must be told so instead of waiting on it for ever.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// Connections kept open between questions, so each one does not connect and say hello again:
/// an open chat asks several times a second. Only a `Query` uses them. It changes nothing, so
/// when a kept connection turns out to be dead (its daemon restarted) the question is simply
/// asked again on a new one; a command asked twice could act twice.
static IDLE_CONNECTIONS: IdleConnections = std::sync::Mutex::new(Vec::new());
const MAX_IDLE_CONNECTIONS: usize = 4;
/// Another machine's lines are ssh processes, so fewer are kept for each.
const MAX_IDLE_REMOTE_CONNECTIONS: usize = 2;

/// One line to a daemon: what it reads, what it writes.
type Connection = (ipc::Reader, ipc::Writer);
/// Kept lines, the one used last at the end.
type IdleConnections = std::sync::Mutex<Vec<Kept>>;

struct Kept {
    connection: Connection,
    since: std::time::Instant,
    /// The chat whose history this line reads. The daemon follows one chat on each line: asked for
    /// another, it starts the first one over, and every read of it begins from nothing.
    reads: Option<ConversationId>,
}

/// The kept line to ask `about` on: the one that reads that chat, else one that reads none. A line of
/// another chat's is taken only when there is no room for one more; `None` opens a new one.
fn take_kept(idle: &mut Vec<Kept>, keep_at_most: usize, about: Option<ConversationId>) -> Option<Kept> {
    idle.retain(|kept| kept.since.elapsed() < KEPT_FOR);
    let same = idle.iter().rposition(|kept| kept.reads == about);
    let free = || idle.iter().rposition(|kept| kept.reads.is_none());
    let any = || (about.is_none() || idle.len() >= keep_at_most).then(|| idle.len().checked_sub(1)).flatten();
    same.or_else(free).or_else(any).map(|at| idle.remove(at))
}

/// A kept line unused for longer is closed rather than tried. An open chat asks every few seconds,
/// so a line that sat this long most likely outlived a sleep or a network change, and a line to
/// another machine that died that way says nothing until ssh's own check gives up (45 s).
const KEPT_FOR: Duration = Duration::from_secs(30);
/// How long a question waits on a kept line before it is asked again on a new one. It is a
/// `Query`, so asking twice changes nothing; a live line answers a page well within this.
const KEPT_ANSWER_WITHIN: Duration = Duration::from_secs(8);

/// Where a request goes: this computer's daemon, started when none answers, or another machine's.
#[derive(Clone)]
pub enum Daemon {
    Local(PathBuf),
    Remote(RemoteDaemon),
}

impl From<PathBuf> for Daemon {
    fn from(daemon_executable: PathBuf) -> Daemon {
        Daemon::Local(daemon_executable)
    }
}

type Opening = Pin<Box<dyn Future<Output = Result<Connection>> + Send>>;

/// Another machine's daemon, reached over lines the caller knows how to open. The host makes the
/// lines (the ssh line, attach only, ADR 0007) and says how to vet a reply, so this crate holds no
/// ssh and trusts nothing a remote says: every reply goes through `vet` before anything reads it.
#[derive(Clone)]
pub struct RemoteDaemon {
    /// Whose list it is in and the machine's number there, which never names another machine.
    key: RemoteKey,
    name: String,
    open: Arc<dyn Fn() -> Opening + Send + Sync>,
    vet: Arc<dyn Fn(Reply) -> Result<Reply, String> + Send + Sync>,
}

impl RemoteDaemon {
    pub fn new(
        key: RemoteKey,
        name: String,
        open: impl Fn() -> Opening + Send + Sync + 'static,
        vet: impl Fn(Reply) -> Result<Reply, String> + Send + Sync + 'static,
    ) -> RemoteDaemon {
        RemoteDaemon {
            key,
            name,
            open: Arc::new(open),
            vet: Arc::new(vet),
        }
    }

    async fn request(&self, message: ClientMsg, limit: Duration) -> Result<Reply> {
        let idle = remote_idle(self.key);
        let asked = ask_reusing(&idle, MAX_IDLE_REMOTE_CONNECTIONS, &message, || {
            (self.open)()
        });
        let reply = match tokio::time::timeout(limit, asked).await {
            Ok(answer) => answer.with_context(|| format!("asking {}", self.name))?,
            Err(_) => bail!(
                "{} did not answer within {} seconds",
                self.name,
                limit.as_secs()
            ),
        };
        (self.vet)(reply).map_err(|why| anyhow::anyhow!("{} sent an answer that was refused: {why}", self.name))
    }
}

/// The lines kept for each machine, by its number for this run. A machine's number is never
/// reused (ADR 0007), so one machine's lines cannot serve another.
static REMOTE_IDLE: std::sync::Mutex<BTreeMap<RemoteKey, Arc<IdleConnections>>> =
    std::sync::Mutex::new(BTreeMap::new());

/// A machine as the kept lines know it: the list it is in (each machines hub numbers its own from
/// 1) and its number there.
pub type RemoteKey = (u64, u16);

fn remote_idle(key: RemoteKey) -> Arc<IdleConnections> {
    let mut all = REMOTE_IDLE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    all.entry(key).or_default().clone()
}

/// Close the lines kept for a machine that was taken out of the list.
pub fn forget_remote(key: RemoteKey) {
    REMOTE_IDLE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&key);
}

/// Whether asking `query` a second time, after a kept line failed or went quiet while the first
/// may still be running, changes nothing. Only these go out on kept lines: a commit, push or pull
/// request asked twice would act twice. Every variant is listed so a new one must be decided.
fn safe_to_ask_twice(query: &Query) -> bool {
    match query {
        Query::Git { .. }
        | Query::DiscardFile { .. }
        | Query::GitIdentityRule { .. }
        | Query::CloneRepo { .. }
        | Query::FolderGit { .. }
        | Query::CreateFolder { .. }
        | Query::Extensions { .. }
        | Query::SideAnswer { .. } => false,
        Query::Settings
        | Query::AllowedCommands
        | Query::ConversationRead { .. }
        | Query::ConversationDiff { .. }
        | Query::ConversationFiles { .. }
        | Query::ConversationFileRead { .. }
        | Query::ConversationTerminalScreen { .. }
        | Query::ConversationTerminalReplay { .. }
        | Query::TerminalScreen { .. }
        | Query::TerminalReplay { .. }
        | Query::Repo { .. }
        | Query::PaneSearch { .. }
        | Query::UsageReport { .. }
        | Query::ListFolders { .. }
        | Query::AgentSignIn { .. }
        | Query::MachineFacts { .. }
        | Query::GitHubAccounts { .. }
        | Query::GitHubRepos { .. }
        | Query::GitHubOwners { .. }
        | Query::PullRequests { .. }
        | Query::PullRequest { .. }
        | Query::SkillFile { .. }
        | Query::AgentCommands { .. }
        | Query::Repositories { .. }
        | Query::GitIdentities { .. }
        | Query::SavedConversations { .. }
        | Query::ImportableChats { .. }
        | Query::ServiceLog
        | Query::List
        | Query::HelperRead { .. }
        | Query::Specialists { .. }
        | Query::Read { .. }
        | Query::Worktrees { .. }
        | Query::WorktreeStanding { .. }
        | Query::KeptWorktrees
        | Query::CheckOutput { .. }
        | Query::ClosedSessions
        | Query::Workspace { .. } => true,
    }
}

async fn ask(connection: &mut Connection, message: &ClientMsg) -> Result<Reply> {
    ipc::send_message(&mut connection.1, message).await?;
    receive_reply(&mut connection.0).await
}

/// Ask `message`: on a kept connection when it is a question, else on one from `open`. At most
/// `keep_at_most` are kept.
async fn ask_reusing<Open, Opening>(
    idle: &IdleConnections,
    keep_at_most: usize,
    message: &ClientMsg,
    open: Open,
) -> Result<Reply>
where
    Open: FnOnce() -> Opening,
    Opening: std::future::Future<Output = Result<Connection>>,
{
    ask_reusing_within(idle, keep_at_most, message, open, KEPT_ANSWER_WITHIN).await
}

/// `ask_reusing`, giving a kept line `kept_wait` to answer before the question goes on a new one.
async fn ask_reusing_within<Open, Opening>(
    idle: &IdleConnections,
    keep_at_most: usize,
    message: &ClientMsg,
    open: Open,
    kept_wait: Duration,
) -> Result<Reply>
where
    Open: FnOnce() -> Opening,
    Opening: std::future::Future<Output = Result<Connection>>,
{
    let reusable = matches!(message, ClientMsg::Query(query) if safe_to_ask_twice(query));
    let about = match message {
        ClientMsg::Query(Query::ConversationRead { id, .. }) => Some(*id),
        _ => None,
    };
    let keep = |connection: Connection, read_before: Option<ConversationId>| {
        if let Ok(mut idle) = idle.lock()
            && idle.len() < keep_at_most
        {
            idle.push(Kept { connection, since: std::time::Instant::now(), reads: about.or(read_before) });
        }
    };
    let kept = if reusable {
        idle.lock().ok().and_then(|mut idle| take_kept(&mut idle, keep_at_most, about))
    } else {
        None
    };
    // The daemon refusing a question is an answer on a line that works: the line is kept and the
    // refusal returned, not asked again on a new one (on another machine, a new ssh process).
    if let Some(mut kept) = kept
        && let Ok(Ok(answer)) = tokio::time::timeout(kept_wait, ask_answer(&mut kept.connection, message)).await
    {
        keep(kept.connection, kept.reads);
        return answer.map_err(|refused| anyhow::anyhow!(refused));
    }
    let mut fresh = open().await?;
    let answer = ask_answer(&mut fresh, message).await?;
    if reusable {
        keep(fresh, None);
    }
    answer.map_err(|refused| anyhow::anyhow!(refused))
}

async fn request(message: ClientMsg, daemon: impl Into<Daemon>) -> Result<Reply> {
    request_within(message, daemon, REQUEST_TIMEOUT).await
}

/// `request`, for a question the daemon may take up to `limit` to answer.
async fn request_within(message: ClientMsg, daemon: impl Into<Daemon>, limit: Duration) -> Result<Reply> {
    match daemon.into() {
        Daemon::Local(daemon_executable) => {
            answered_within(
                limit,
                ask_reusing(&IDLE_CONNECTIONS, MAX_IDLE_CONNECTIONS, &message, || async {
                    ipc::open_or_spawn_for_user(&daemon_executable)
                        .await
                        .context("Could not reach the Maiker service")
                }),
            )
            .await
        }
        Daemon::Remote(remote) => remote.request(message, limit).await,
    }
}

#[cfg(test)]
mod kept_connection_tests {
    use super::{Connection, Daemon, IdleConnections, MAX_IDLE_CONNECTIONS, RemoteDaemon, ask_reusing, forget_remote, request};
    use maitty_shared::protocol::{ClientMsg, Command, Query, Reply, ServerMsg};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A connection to a daemon that answers everything with `Ok`, until `answers` have gone out.
    fn daemon_answering(answers: usize) -> Connection {
        let (ours, theirs) = tokio::io::duplex(64 * 1024);
        let (their_read, their_write) = tokio::io::split(theirs);
        let (mut reader, mut writer) = maitty_ipc_transport::framed_parts(their_read, their_write);
        tokio::spawn(async move {
            for _ in 0..answers {
                let Ok(Some(_)) = maitty_ipc_transport::receive::<ClientMsg>(&mut reader).await
                else {
                    return;
                };
                if maitty_ipc_transport::send(&mut writer, &ServerMsg::Reply(Reply::Ok))
                    .await
                    .is_err()
                {
                    return;
                }
            }
        });
        let (our_read, our_write) = tokio::io::split(ours);
        maitty_ipc_transport::framed_parts(our_read, our_write)
    }

    fn question() -> ClientMsg {
        ClientMsg::Query(Query::Settings)
    }

    fn kept(connection: Connection, since: std::time::Instant) -> super::Kept {
        super::Kept { connection, since, reads: None }
    }

    fn read_of(chat: u64) -> ClientMsg {
        ClientMsg::Query(Query::ConversationRead { id: super::ConversationId(chat), cursor: None, limit: 1 })
    }

    #[tokio::test]
    async fn each_chat_is_read_on_a_line_of_its_own() {
        let idle = IdleConnections::default();
        let opened = Arc::new(AtomicUsize::new(0));
        for message in [read_of(1), read_of(2), question(), read_of(1), read_of(2), read_of(1)] {
            let opened = opened.clone();
            let reply = ask_reusing(&idle, MAX_IDLE_CONNECTIONS, &message, || async move {
                opened.fetch_add(1, Ordering::SeqCst);
                Ok(daemon_answering(usize::MAX))
            })
            .await;
            assert!(matches!(reply, Ok(Reply::Ok)));
        }
        assert_eq!(opened.load(Ordering::SeqCst), 2, "one line for each chat, and the question on either");
        let mut reads: Vec<_> = idle.lock().unwrap().iter().filter_map(|kept| kept.reads.map(|id| id.0)).collect();
        reads.sort_unstable();
        assert_eq!(reads, [1, 2], "a question in between leaves a chat its line");
    }

    #[tokio::test]
    async fn no_more_lines_are_kept_than_allowed_however_many_chats_are_read() {
        let idle = IdleConnections::default();
        for chat in 0..10 {
            ask_reusing(&idle, MAX_IDLE_CONNECTIONS, &read_of(chat), || async { Ok(daemon_answering(usize::MAX)) })
                .await
                .unwrap();
        }
        assert_eq!(idle.lock().unwrap().len(), MAX_IDLE_CONNECTIONS);
    }

    #[tokio::test]
    async fn a_second_question_goes_out_on_the_connection_the_first_one_opened() {
        let idle = IdleConnections::default();
        let opened = Arc::new(AtomicUsize::new(0));
        for _ in 0..3 {
            let opened = opened.clone();
            let reply = ask_reusing(&idle, MAX_IDLE_CONNECTIONS, &question(), || async move {
                opened.fetch_add(1, Ordering::SeqCst);
                Ok(daemon_answering(usize::MAX))
            })
            .await;
            assert!(matches!(reply, Ok(Reply::Ok)));
        }
        assert_eq!(opened.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_question_on_a_kept_connection_whose_daemon_went_away_is_asked_again_on_a_new_one() {
        let idle = IdleConnections::default();
        let opened = Arc::new(AtomicUsize::new(0));
        for _ in 0..2 {
            let opened = opened.clone();
            let reply = ask_reusing(&idle, MAX_IDLE_CONNECTIONS, &question(), || async move {
                opened.fetch_add(1, Ordering::SeqCst);
                // Each daemon answers once and is gone.
                Ok(daemon_answering(1))
            })
            .await;
            assert!(matches!(reply, Ok(Reply::Ok)));
        }
        assert_eq!(opened.load(Ordering::SeqCst), 2);
    }

    /// A remote machine whose lines each answer everything with `Ok`; `opened` counts the lines made.
    fn remote(key: u16, opened: &Arc<AtomicUsize>, vet_ok: bool) -> RemoteDaemon {
        let opened = opened.clone();
        RemoteDaemon::new(
            (0, key),
            "box".into(),
            move || {
                opened.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Ok(daemon_answering(usize::MAX)) })
            },
            move |reply| if vet_ok { Ok(reply) } else { Err("not a reply it may give".into()) },
        )
    }

    #[tokio::test]
    async fn a_remote_machines_questions_reuse_its_own_lines_and_no_other_machines() {
        let (first, second) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        for _ in 0..3 {
            request(question(), Daemon::Remote(remote(60_001, &first, true))).await.unwrap();
        }
        request(question(), Daemon::Remote(remote(60_002, &second, true))).await.unwrap();
        assert_eq!(first.load(Ordering::SeqCst), 1);
        assert_eq!(second.load(Ordering::SeqCst), 1, "a line kept for one machine never serves another");

        forget_remote((0, 60_001));
        request(question(), Daemon::Remote(remote(60_001, &first, true))).await.unwrap();
        assert_eq!(first.load(Ordering::SeqCst), 2, "a machine taken out of the list keeps no lines");
        forget_remote((0, 60_001));
        forget_remote((0, 60_002));
    }

    #[tokio::test]
    async fn an_answer_the_host_will_not_vet_is_an_error_not_a_reply() {
        let opened = Arc::new(AtomicUsize::new(0));
        let failure = request(question(), Daemon::Remote(remote(60_003, &opened, false)))
            .await
            .unwrap_err();
        assert!(format!("{failure:#}").contains("refused"), "{failure:#}");
        forget_remote((0, 60_003));
    }

    /// A line whose far end takes questions and never answers, like an ssh line that died quietly.
    fn silent_line() -> Connection {
        let (ours, theirs) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move {
            let _held = theirs;
            std::future::pending::<()>().await;
        });
        let (our_read, our_write) = tokio::io::split(ours);
        maitty_ipc_transport::framed_parts(our_read, our_write)
    }

    #[tokio::test]
    async fn a_kept_line_that_went_quiet_is_given_up_quickly_and_the_question_asked_on_a_new_one() {
        let idle = IdleConnections::default();
        idle.lock().unwrap().push(kept(silent_line(), std::time::Instant::now()));
        let wait = std::time::Duration::from_millis(50);

        let reply = super::ask_reusing_within(&idle, MAX_IDLE_CONNECTIONS, &question(), || async { Ok(daemon_answering(1)) }, wait).await;

        assert!(matches!(reply, Ok(Reply::Ok)), "asked again on a new line");
        assert!(super::KEPT_ANSWER_WITHIN < super::REQUEST_TIMEOUT / 2, "well before the request gives up");
    }

    #[tokio::test]
    async fn a_kept_line_that_sat_too_long_is_not_tried() {
        let idle = IdleConnections::default();
        let long_ago = std::time::Instant::now().checked_sub(super::KEPT_FOR * 2).expect("a clock that far back");
        idle.lock().unwrap().push(kept(silent_line(), long_ago));
        let opened = Arc::new(AtomicUsize::new(0));
        let counted = opened.clone();

        let reply = ask_reusing(&idle, MAX_IDLE_CONNECTIONS, &question(), || async move {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(daemon_answering(1))
        })
        .await;

        assert!(matches!(reply, Ok(Reply::Ok)));
        assert_eq!(opened.load(Ordering::SeqCst), 1);
    }

    /// A daemon that refuses every question with an error, and keeps the line.
    fn daemon_refusing() -> Connection {
        let (ours, theirs) = tokio::io::duplex(64 * 1024);
        let (their_read, their_write) = tokio::io::split(theirs);
        let (mut reader, mut writer) = maitty_ipc_transport::framed_parts(their_read, their_write);
        tokio::spawn(async move {
            while let Ok(Some(_)) = maitty_ipc_transport::receive::<ClientMsg>(&mut reader).await {
                let refused = ServerMsg::Error("no such conversation".into());
                if maitty_ipc_transport::send(&mut writer, &refused).await.is_err() {
                    return;
                }
            }
        });
        let (our_read, our_write) = tokio::io::split(ours);
        maitty_ipc_transport::framed_parts(our_read, our_write)
    }

    #[tokio::test]
    async fn a_refusal_on_a_kept_line_is_the_answer_and_opens_no_new_line() {
        let idle = IdleConnections::default();
        idle.lock().unwrap().push(kept(daemon_refusing(), std::time::Instant::now()));
        let opened = Arc::new(AtomicUsize::new(0));
        for _ in 0..3 {
            let counted = opened.clone();
            let reply = ask_reusing(&idle, MAX_IDLE_CONNECTIONS, &question(), || async move {
                counted.fetch_add(1, Ordering::SeqCst);
                Ok(daemon_refusing())
            })
            .await;
            assert_eq!(reply.unwrap_err().to_string(), "no such conversation");
        }
        assert_eq!(opened.load(Ordering::SeqCst), 0, "the one line answered every time");
    }

    #[tokio::test]
    async fn a_push_never_goes_out_on_a_kept_line_so_it_is_never_sent_twice() {
        use maitty_shared::protocol::GitRequest;
        let idle = IdleConnections::default();
        idle.lock().unwrap().push(kept(silent_line(), std::time::Instant::now()));
        let push = ClientMsg::Query(Query::Git { term: 1, request: GitRequest::Push, tag: 0 });
        let wait = std::time::Duration::from_millis(50);

        let reply = super::ask_reusing_within(&idle, MAX_IDLE_CONNECTIONS, &push, || async { Ok(daemon_answering(1)) }, wait).await;

        assert!(matches!(reply, Ok(Reply::Ok)));
        assert_eq!(idle.lock().unwrap().len(), 1, "the kept line was left alone, and the new one not kept");
    }

    #[tokio::test]
    async fn a_command_never_goes_out_on_a_kept_connection_and_leaves_none_behind() {
        let idle = IdleConnections::default();
        idle.lock().unwrap().push(kept(daemon_answering(0), std::time::Instant::now()));
        let command = ClientMsg::Command(Command::SelectWorkspace { ws: 1 });

        let reply = ask_reusing(&idle, MAX_IDLE_CONNECTIONS, &command, || async { Ok(daemon_answering(1)) }).await;

        assert!(matches!(reply, Ok(Reply::Ok)));
        assert_eq!(idle.lock().unwrap().len(), 1, "only the one that was there");
    }
}

async fn answered_within<T>(
    limit: Duration,
    request: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    match tokio::time::timeout(limit, request).await {
        Ok(answer) => answer,
        Err(_) => bail!(
            "the local daemon did not answer within {} seconds",
            limit.as_secs()
        ),
    }
}

#[cfg(test)]
mod request_timeout_tests {
    use super::answered_within;
    use std::time::Duration;

    #[tokio::test]
    async fn a_request_the_daemon_never_answers_fails_instead_of_waiting_for_ever() {
        let stuck = std::future::pending::<anyhow::Result<()>>();

        let error = answered_within(Duration::from_millis(20), stuck)
            .await
            .unwrap_err();

        assert!(error.to_string().contains("did not answer"), "{error}");
    }
}

/// Ask `message` and tell the daemon's refusal (the inner `Err`, the line still good) from a line
/// that failed (the outer one).
async fn ask_answer(connection: &mut Connection, message: &ClientMsg) -> Result<std::result::Result<Reply, String>> {
    ipc::send_message(&mut connection.1, message).await?;
    loop {
        match ipc::receive_server(&mut connection.0).await? {
            Some(ServerMsg::Reply(reply)) => return Ok(Ok(reply)),
            Some(ServerMsg::Error(error)) => return Ok(Err(error)),
            Some(ServerMsg::Bye) | None => bail!("The Maiker service closed the connection before answering. Try again; if it keeps happening, restart it in Settings."),
            Some(_) => continue,
        }
    }
}

async fn receive_reply(reader: &mut ipc::Reader) -> Result<Reply> {
    loop {
        match ipc::receive_server(reader).await? {
            Some(ServerMsg::Reply(reply)) => return Ok(reply),
            Some(ServerMsg::Error(error)) => bail!(error),
            Some(ServerMsg::Bye) => bail!("The Maiker service closed the connection before answering. Try again; if it keeps happening, restart it in Settings."),
            Some(_) => continue,
            None => bail!("The Maiker service closed the connection before answering. Try again; if it keeps happening, restart it in Settings."),
        }
    }
}

#[cfg(test)]
mod restart_confirmation_tests {
    use super::{
        Activity, can_restart_mismatched_daemon, is_daemon_command_line, stopped_daemon_is_gone,
        update_status, validate_restart_activity, validate_restart_confirmation,
    };

    #[test]
    fn a_daemon_that_took_over_the_socket_means_the_stopped_one_is_gone() {
        assert!(stopped_daemon_is_gone(7, false, Some(7)));
        assert!(stopped_daemon_is_gone(7, false, None));
        assert!(stopped_daemon_is_gone(7, true, Some(8)));
        assert!(!stopped_daemon_is_gone(7, true, Some(7)));
        assert!(!stopped_daemon_is_gone(7, true, None));
    }

    #[test]
    fn the_daemon_to_restart_may_be_the_terminal_apps_or_the_one_the_desktop_app_bundles() {
        let command = env!("APP_COMMAND");
        let daemon = maitty_shared::brand::DAEMON_NAME;
        // A service started before the rename keeps its old name until it is restarted.
        let old = maitty_shared::brand::previous_daemon_names()
            .next()
            .expect("the old bundled name is carried");
        let line = |program: &str, args: &str| format!("{program}\0{args}\0").into_bytes();
        for program in [
            format!("/home/me/.local/bin/{command}"),
            command.to_string(),
            format!("/tmp/.mount_AppXyZ/usr/bin/{daemon}"),
            format!("/repo/target/debug/{daemon}-x86_64-unknown-linux-gnu"),
            format!("/tmp/.mount_AppXyZ/usr/bin/{old}"),
            format!("/repo/target/debug/{old}-x86_64-unknown-linux-gnu"),
            format!(r"C:\Users\me\AppData\Local\Maiker\{command}.exe"),
            format!(r"C:\Program Files\Maiker\{daemon}.EXE"),
            format!(r"C:\Program Files\Maiker\{old}.EXE"),
        ] {
            assert!(is_daemon_command_line(&line(&program, "daemon")), "{program}");
        }
        for (program, args) in [
            (format!("/usr/bin/not{command}"), "daemon"),
            (format!("/usr/bin/{daemon}x"), "daemon"),
            (format!("/usr/bin/{command}"), "mcp"),
            (format!("/usr/bin/{command}"), ""),
            ("/usr/bin/bash".to_string(), "daemon"),
        ] {
            assert!(!is_daemon_command_line(&line(&program, args)), "{program} {args}");
        }
        assert!(!is_daemon_command_line(b""));
    }

    #[test]
    fn accepts_only_the_confirmed_older_protocol() {
        let current = maitty_shared::protocol::PROTOCOL_VERSION;
        assert!(validate_restart_confirmation(current - 1, current - 1).is_ok());
        assert!(validate_restart_confirmation(current - 2, current - 1).is_err());
        assert!(validate_restart_confirmation(current + 1, current + 1).is_err());
    }

    fn activity(sessions: usize, working: usize, waiting: usize) -> Activity {
        Activity {
            pid: 1,
            version: "0.71.0".into(),
            sessions,
            working,
            waiting,
        }
    }

    #[test]
    fn an_older_service_with_saved_sessions_can_be_replaced_even_mid_turn() {
        let older = maitty_shared::protocol::PROTOCOL_VERSION - 1;
        assert!(can_restart_mismatched_daemon(
            older,
            Some(&activity(4, 1, 1)),
            true
        ));
        assert!(can_restart_mismatched_daemon(older, None, true));
    }

    #[test]
    fn an_older_service_with_no_sessions_can_be_replaced() {
        let older = maitty_shared::protocol::PROTOCOL_VERSION - 1;
        assert!(can_restart_mismatched_daemon(
            older,
            Some(&activity(0, 0, 0)),
            false
        ));
    }

    #[test]
    fn sessions_that_are_not_saved_are_never_thrown_away() {
        let older = maitty_shared::protocol::PROTOCOL_VERSION - 1;
        assert!(!can_restart_mismatched_daemon(
            older,
            Some(&activity(2, 0, 0)),
            false
        ));
        assert!(!can_restart_mismatched_daemon(older, None, false));
        assert!(validate_restart_activity(Some(&activity(2, 0, 0)), false).is_err());
        assert!(validate_restart_activity(None, false).is_err());
        assert!(validate_restart_activity(Some(&activity(2, 1, 0)), true).is_ok());
        assert!(validate_restart_activity(Some(&activity(0, 0, 0)), false).is_ok());
    }

    #[test]
    fn a_daemon_a_release_behind_is_reported_with_what_a_restart_costs() {
        let status = update_status(Some(&activity(11, 1, 0)), "0.72.0", true);

        assert_eq!(status["behind"], true);
        assert_eq!(status["daemonVersion"], "0.71.0");
        assert_eq!(status["canRestart"], true, "its sessions are saved");
        assert_eq!(status["sessionCount"], 11);
        assert_eq!(status["activeTurnCount"], 1);
    }

    #[test]
    fn a_behind_daemon_whose_sessions_are_not_saved_is_reported_but_not_restartable() {
        let status = update_status(Some(&activity(3, 0, 0)), "0.72.0", false);

        assert_eq!(status["behind"], true);
        assert_eq!(status["canRestart"], false);
    }

    #[test]
    fn a_daemon_on_this_release_or_newer_or_silent_is_not_behind() {
        for version in ["0.72.0", "0.73.0", ""] {
            let mut current = activity(2, 0, 0);
            current.version = version.into();
            let status = update_status(Some(&current), "0.72.0", true);
            assert_eq!(status["behind"], false, "{version:?}");
            assert_eq!(status["canRestart"], false, "{version:?}");
        }
        assert_eq!(update_status(None, "0.72.0", true)["behind"], false);
    }

    #[test]
    fn a_newer_service_is_never_replaced_by_an_older_gui() {
        assert!(!can_restart_mismatched_daemon(
            maitty_shared::protocol::PROTOCOL_VERSION + 1,
            Some(&activity(0, 0, 0)),
            true
        ));
    }
}

#[cfg(all(test, unix))]
mod executable_lookup_tests {
    use super::executable_from_path;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn preserves_a_mise_shim_name_when_resolving_codex() {
        let directory = std::env::temp_dir().join(format!(
            "{}-mise-shim-{}-{}",
            env!("APP_COMMAND"),
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let mise = directory.join("mise");
        std::fs::write(&mise, "#!/bin/sh\nprintf '%s\\n' \"$0\" \"$1\"\n").unwrap();
        std::fs::set_permissions(&mise, std::fs::Permissions::from_mode(0o755)).unwrap();
        let codex = directory.join("codex");
        symlink(&mise, &codex).unwrap();
        let path = std::env::join_paths([&directory]).unwrap();

        let executable = executable_from_path("codex", &path).unwrap();
        let output = std::process::Command::new(&executable)
            .arg("app-server")
            .output()
            .unwrap();
        let expected = format!(
            "{}\napp-server\n",
            std::path::absolute(&codex).unwrap().display()
        );

        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
        std::fs::remove_dir_all(directory).unwrap();
    }
}

#[cfg(test)]
mod windows_claude_tests {
    use super::windows_claude_from;

    fn folder(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("{}-{name}-{}", env!("APP_COMMAND"), std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn claude_is_found_on_path_then_in_its_installers_folder_then_as_an_npm_batch_file() {
        let root = folder("claude-lookup");
        let (on_path, installed) = (root.join("bin"), root.join("home").join(".local").join("bin"));
        std::fs::create_dir_all(&on_path).unwrap();
        std::fs::create_dir_all(&installed).unwrap();
        let path = std::env::join_paths([&on_path, &installed]).unwrap();

        assert_eq!(windows_claude_from(&path), None);
        std::fs::write(on_path.join("claude.cmd"), b"").unwrap();
        assert_eq!(windows_claude_from(&path), Some(on_path.join("claude.cmd")));
        std::fs::write(installed.join("claude.exe"), b"").unwrap();
        assert_eq!(windows_claude_from(&path), installed.join("claude.exe").canonicalize().ok());
        std::fs::write(on_path.join("claude.exe"), b"").unwrap();
        assert_eq!(windows_claude_from(&path), on_path.join("claude.exe").canonicalize().ok());
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod agent_command_tests {
    use super::agent_command;

    #[test]
    fn the_github_sign_in_is_one_fixed_line_whatever_folder_it_starts_in() {
        use super::{ClientMsg, Command, github_sign_in_message};
        for folder in ["~", "/home/dev", "; rm -rf ~"] {
            let ClientMsg::Command(Command::NewWorkspace { cwd, name, cmd }) = github_sign_in_message(folder.into()) else {
                panic!("a sign-in is a new terminal session");
            };
            assert_eq!(cmd.as_deref(), Some("gh auth login --web --git-protocol https"));
            assert_eq!((cwd, name), (Some(folder.into()), None));
        }
    }

    fn words(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn an_agent_and_its_flags_make_one_command_line() {
        assert_eq!(agent_command("claude", &[]).unwrap(), "claude");
        assert_eq!(
            agent_command("claude", &words(&["--model", "opus", "--effort", "high"])).unwrap(),
            "claude --model opus --effort high"
        );
        assert_eq!(
            agent_command("codex", &words(&["-c", "model_reasoning_effort=high"])).unwrap(),
            "codex -c model_reasoning_effort=high"
        );
    }

    #[test]
    fn an_unknown_agent_or_a_flag_that_could_add_a_command_is_refused() {
        assert!(agent_command("rm", &[]).is_err());
        for bad in ["a;b", "$(x)", "a b", "`x`", "a&&b", "a|b", "", "a\nb"] {
            assert!(agent_command("claude", &words(&[bad])).is_err(), "{bad:?} was allowed");
        }
    }


    #[test]
    fn a_discard_is_refused_in_words_for_a_daemon_from_before_it_and_never_asked_twice() {
        use super::{ClientMsg, Query, refuse_unless_daemon_reads, safe_to_ask_twice};
        use maitty_shared::protocol::{COMPATIBLE_SINCE, DISCARD_FILE_SINCE, PROTOCOL_VERSION};
        let query = Query::DiscardFile { term: 3, path: "a.txt".into(), tag: 0 };
        assert!(!safe_to_ask_twice(&query), "a discard asked again after the first landed would report a failure");
        let discard = ClientMsg::Query(query);
        let refused = refuse_unless_daemon_reads(&discard, COMPATIBLE_SINCE).expect_err("a daemon at the window's start cannot read it");
        assert!(refused.to_string().contains("older than this app"), "{refused}");
        assert!(refuse_unless_daemon_reads(&discard, DISCARD_FILE_SINCE).is_ok());
        assert!(refuse_unless_daemon_reads(&discard, PROTOCOL_VERSION).is_ok());
    }


    #[test]
    fn a_clean_up_answers_by_folder_or_null_from_a_service_that_does_not_say() {
        use super::{Reply, tidied_json};
        let answer = Reply::WorktreesTidied {
            removed: vec!["/code/shop-old".into()],
            kept: vec![("/code/shop-busy".into(), "something is running in it".into())],
        };
        assert_eq!(
            tidied_json(answer).unwrap(),
            serde_json::json!({ "removed": ["/code/shop-old"], "kept": [{ "path": "/code/shop-busy", "why": "something is running in it" }] })
        );
        assert_eq!(tidied_json(Reply::Ok).unwrap(), serde_json::Value::Null);
        assert!(tidied_json(Reply::Text("?".into())).is_err());
    }


    #[test]
    fn a_folder_is_made_ready_only_by_a_service_that_reads_it_and_an_older_one_reopens_instead() {
        use super::{ClientMsg, Command, daemon_reads, reopen_closed_message};
        use maitty_shared::protocol::{COMPATIBLE_SINCE, PROTOCOL_VERSION, READY_CLOSED_FOLDER_SINCE};
        let ready = ClientMsg::Command(Command::ReadyClosedFolder { agent: "claude".into(), session: "abc".into() });
        assert!(!daemon_reads(&ready, READY_CLOSED_FOLDER_SINCE - 1));
        assert!(daemon_reads(&ready, READY_CLOSED_FOLDER_SINCE));
        assert!(daemon_reads(&ready, PROTOCOL_VERSION));
        // What the window falls back to with an older service is as old as the window.
        assert!(daemon_reads(&reopen_closed_message("claude".into(), "abc".into()), COMPATIBLE_SINCE));
    }

    #[test]
    fn a_helper_setting_is_refused_in_words_to_a_daemon_from_before_it() {
        use super::{ClientMsg, Command, refuse_unless_daemon_reads};
        use maitty_shared::protocol::{COMPATIBLE_SINCE, HELPER_SETTINGS_SINCE};
        use maitty_shared::settings_view::{SettingKey, SettingValue};
        let limit = ClientMsg::Command(Command::SetSetting {
            key: SettingKey::HelpersAtOnce,
            value: SettingValue::Text("8".into()),
        });
        let refused = refuse_unless_daemon_reads(&limit, HELPER_SETTINGS_SINCE - 1).unwrap_err();
        assert!(refused.to_string().contains("older than this app"), "{refused:#}");
        assert!(refuse_unless_daemon_reads(&limit, HELPER_SETTINGS_SINCE).is_ok());
        let older_key = ClientMsg::Command(Command::SetSetting {
            key: SettingKey::UpdateMachines,
            value: SettingValue::Bool(true),
        });
        assert!(refuse_unless_daemon_reads(&older_key, COMPATIBLE_SINCE).is_ok());
    }

    #[test]
    fn a_terminal_send_carries_its_operation_only_to_a_daemon_that_honours_it() {
        use super::{ClientMsg, Command, held_message, named_send};
        use maitty_shared::protocol::PROTOCOL_VERSION;
        // The window draws operations within a JavaScript number's exact integers; the largest arrives whole.
        const LARGEST: u64 = (1 << 53) - 1;
        assert_eq!(serde_json::from_str::<u64>("9007199254740991").unwrap(), LARGEST);
        let held = held_message("fix it".into()).unwrap().message(3);
        assert!(matches!(
            named_send(held, LARGEST, PROTOCOL_VERSION),
            ClientMsg::Command(Command::SendWhenReady { term: 3, operation: Some(LARGEST), .. })
        ));
    }



    #[test]
    fn a_worktree_standing_reaches_the_app_with_missing_said() {
        use super::standing_shown;
        use maitty_shared::protocol::WorktreeStanding;
        let stale = WorktreeStanding {
            dirty: 0,
            branch: Some("task".into()),
            merged: false,
            last_commit: "5 weeks ago".into(),
            inactive_days: Some(30),
        };
        assert_eq!(
            standing_shown(Some(stale)).unwrap(),
            serde_json::json!({ "dirty": 0, "branch": "task", "merged": false, "last_commit": "5 weeks ago", "inactive_days": 30, "missing": false })
        );
        let gone = standing_shown(None).unwrap();
        assert_eq!((gone["missing"].as_bool(), gone["inactive_days"].is_null()), (Some(true), true));
    }



    fn closed_in(cwd: std::path::PathBuf) -> maitty_shared::protocol::ClosedSession {
        maitty_shared::protocol::ClosedSession {
            agent: "claude".into(),
            session: "abc-123".into(),
            cwd,
            branch: Some("dev".into()),
            title: Some("Fix the parser".into()),
            at: 1_700_000_000,
            worktree: None,
            repo: None,
        }
    }

    #[tokio::test]
    async fn a_closed_session_says_whether_its_folder_is_still_there() {
        let here = std::env::temp_dir();
        let gone = here.join("maitty-closed-session-folder-that-was-removed");
        let list = vec![closed_in(here), closed_in(gone)];
        let rows = super::with_folder_presence(list, super::FOLDER_LOOK_LIMIT, |path| path.is_dir())
            .await
            .unwrap();
        assert_eq!(rows[0]["folder_present"], true);
        assert_eq!(rows[1]["folder_present"], false);
        assert_eq!(rows[0]["session"], "abc-123");
        assert_eq!(rows[0]["branch"], "dev");
    }

    #[tokio::test]
    async fn a_folder_that_does_not_answer_in_time_reads_as_missing_and_holds_up_nothing() {
        use std::time::Duration;
        let hung = std::path::PathBuf::from("//dead-share/app");
        let list = vec![closed_in(hung.clone()), closed_in(hung.clone()), closed_in(std::env::temp_dir())];
        let limit = Duration::from_millis(100);
        let started = std::time::Instant::now();
        let rows = super::with_folder_presence(list, limit, move |path| {
            if path == hung {
                std::thread::sleep(Duration::from_secs(2));
            }
            true
        })
        .await
        .unwrap();
        assert!(started.elapsed() < Duration::from_secs(1), "the looks run side by side under one deadline");
        assert_eq!(rows[0]["folder_present"], false);
        assert_eq!(rows[1]["folder_present"], false);
        assert_eq!(rows[2]["folder_present"], true);
    }

}

#[cfg(test)]
mod pane_command_tests {
    use super::*;

    #[test]
    fn each_pane_command_is_one_message_for_its_pane() {
        let cases = [
            (
                PaneCommand::Input(b"ls\r".to_vec()),
                ClientMsg::Input {
                    term: 4,
                    data: b"ls\r".to_vec(),
                },
            ),
            (PaneCommand::WantReplay, ClientMsg::WantReplay { term: 4 }),
            (
                PaneCommand::Resize {
                    cols: 100,
                    rows: 30,
                },
                ClientMsg::Command(Command::TerminalResize {
                    term: 4,
                    cols: 100,
                    rows: 30,
                }),
            ),
            (
                PaneCommand::Rename("build".into()),
                ClientMsg::Command(Command::RenamePane {
                    term: 4,
                    name: "build".into(),
                }),
            ),
            (
                PaneCommand::SendWhenReady("fix the parser".into()),
                ClientMsg::Command(Command::SendWhenReady {
                    term: 4,
                    text: "fix the parser".into(),
                    operation: None,
                }),
            ),
            (
                PaneCommand::Pin(true),
                ClientMsg::Command(Command::PinPane {
                    term: 4,
                    pinned: true,
                }),
            ),
            (
                PaneCommand::Archive(false),
                ClientMsg::Command(Command::ArchivePane {
                    term: 4,
                    archived: false,
                }),
            ),
            (
                PaneCommand::Snooze(Some(1_000)),
                ClientMsg::Command(Command::SnoozePane {
                    term: 4,
                    until: Some(1_000),
                }),
            ),
            (
                PaneCommand::Snooze(None),
                ClientMsg::Command(Command::SnoozePane {
                    term: 4,
                    until: None,
                }),
            ),
            (
                PaneCommand::Seen,
                ClientMsg::Command(Command::MarkSeen { term: 4 }),
            ),
            (
                PaneCommand::Close,
                ClientMsg::Command(Command::ClosePane { term: 4 }),
            ),
            (
                PaneCommand::CloseSession,
                ClientMsg::Command(Command::CloseSession { term: 4 }),
            ),
            (
                PaneCommand::UndoClose,
                ClientMsg::Command(Command::UndoClose { term: 4 }),
            ),
        ];
        for (command, expected) in cases {
            let shown = format!("{command:?}");
            assert_eq!(
                serde_json::to_string(&command.message(4)).unwrap(),
                serde_json::to_string(&expected).unwrap(),
                "{shown}"
            );
        }
    }
}

#[cfg(test)]
mod handoff_tests {
    use super::*;

    #[test]
    fn the_brief_lists_uncommitted_files_and_says_the_commits_are_not_listed() {
        let folder = std::env::temp_dir().join(format!("maitty-handoff-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("a folder");
        let git = |args: &[&str]| assert!(std::process::Command::new("git").args(args).current_dir(&folder).status().expect("git").success());
        git(&["init", "-q"]);
        std::fs::write(folder.join("b.txt"), "x").expect("a file");
        std::fs::write(folder.join("a.txt"), "x").expect("a file");
        let changed = uncommitted_changes(&folder).expect("a status");
        assert_eq!(changed.files, ["a.txt", "b.txt"]);
        assert!(changed.committed_unknown.is_some());
        assert!(uncommitted_changes(&folder.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
