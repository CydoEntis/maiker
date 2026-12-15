mod add_machine;
mod agent_move;
mod app_log;
mod file_send;
mod image_paste;
pub mod hub;
mod agent_auth;
mod agent_install;
mod reveal;
mod daemon_log;
mod diagnostics;
mod export;
mod highlight;
#[cfg(target_os = "linux")]
mod linux_gpu;
mod machine_update;
mod service_repair;
mod skills;
mod sounds;
mod machines;
mod changes;
mod new_chat;
mod markdown_file;
mod open_link;
mod opened_documents;
mod output_socket;
mod performance;
mod pull_requests;
pub mod routing;
pub mod streams;

use std::path::PathBuf;
mod terminal_stream;
mod tray;
mod worktrees;

use maitty_desktop_client::PaneCommand;
use tauri::Manager;

/// The daemon to start. A packaged app runs the shared per-user `maiker`, which it first brings
/// up to its own release (ADR 0004); a development build runs the one it just built.
fn daemon_executable(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    if cfg!(debug_assertions) {
        return bundled_daemon(app);
    }
    static SHARED: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
    let mut shared = SHARED
        .lock()
        .map_err(|_| "the daemon install lock was poisoned".to_string())?;
    if let Some(path) = shared.as_ref() {
        return Ok(path.clone());
    }
    let version = app.package_info().version.to_string();
    let path = maitty_desktop_client::ensure_shared_daemon(&bundled_daemon(app)?, &version)
        .map_err(|error| format!("{error:#}"))?;
    *shared = Some(path.clone());
    Ok(path)
}

/// The daemon file shipped inside the app: what gets installed, never what runs.
fn bundled_daemon(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let (file_name, development_path) = if cfg!(debug_assertions) {
        let file_name = format!(
            "binaries/{}-{}{suffix}",
            maitty_shared::brand::DAEMON_NAME,
            env!("APP_TARGET_TRIPLE")
        );
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(&file_name);
        (file_name, Some(path))
    } else {
        (format!("{}{suffix}", maitty_shared::brand::DAEMON_NAME), None)
    };
    if let Some(path) = development_path {
        return path
            .is_file()
            .then_some(path)
            .ok_or_else(|| "the bundled daemon executable is missing".into());
    }

    let mut candidates = Vec::new();
    if let Ok(path) = app
        .path()
        .resolve(file_name, tauri::path::BaseDirectory::Resource)
    {
        candidates.push(path);
    }
    if let Ok(gui_executable) = std::env::current_exe()
        && let Some(directory) = gui_executable.parent()
    {
        candidates.push(directory.join(format!(
            "{}-{}{suffix}",
            maitty_shared::brand::DAEMON_NAME,
            env!("APP_TARGET_TRIPLE")
        )));
        candidates.push(directory.join(format!("{}{suffix}", maitty_shared::brand::DAEMON_NAME)));
    }
    first_existing_daemon(&candidates)
        .ok_or_else(|| "the bundled daemon executable is missing".into())
}

fn first_existing_daemon(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|path| path.is_file()).cloned()
}

/// The agents whose status hooks the window may connect. Only these names ever reach
/// `maiker integrate`; the webview cannot choose what the host runs.
const CONNECTABLE_AGENTS: [&str; 3] = ["claude", "codex", "gemini"];

/// The config folder a window names for repairing one pane's Claude hooks: only Claude has one, and
/// it must be an absolute path with no `..`, so the webview cannot reach elsewhere by a trick.
fn connectable_config_dir(agent: &str, dir: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(dir);
    if agent != "claude" || !path.is_absolute() || path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(format!("{dir} is not a folder {agent} can be connected in"));
    }
    Ok(path)
}

/// Connect an agent's status hooks (`maiker integrate <agent>`), so its chat sees when it works,
/// needs you or is done.
#[tauri::command]
async fn connect_agent(app: tauri::AppHandle, agent: String, config_dir: Option<String>) -> Result<(), String> {
    if !CONNECTABLE_AGENTS.contains(&agent.as_str()) {
        return Err(format!("{agent} cannot be connected from here"));
    }
    let config_dir = config_dir.map(|dir| connectable_config_dir(&agent, &dir)).transpose()?;
    let executable = daemon_executable(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut command = maitty_desktop_client::host_command(executable);
        command
            .args(["integrate", agent.as_str()])
            .stdin(std::process::Stdio::null());
        // One pane's agent runs with its own config folder, which this app's environment does not name.
        if let Some(dir) = &config_dir {
            command.env("CLAUDE_CONFIG_DIR", dir);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let output = command
            .output()
            .map_err(|error| format!("Could not connect {agent}: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        let text = String::from_utf8_lossy(&output.stderr);
        let reason = text.lines().rev().find(|line| !line.trim().is_empty());
        Err(reason.map_or_else(|| format!("Could not connect {agent}."), str::to_string))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn list_sessions(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    maitty_desktop_client::list_sessions(daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// The specialist agent files a pane of this computer can see. Another machine's are not read in v1.
#[tauri::command]
async fn read_specialists(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    term: u32,
) -> Result<serde_json::Value, String> {
    maitty_desktop_client::read_specialists(term, wire.daemon(None, || daemon_executable(&app))?)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// Where a new session starts when no folder is chosen: your home folder, as the terminal app does.
#[tauri::command]
fn default_session_folder(app: tauri::AppHandle) -> Result<String, String> {
    app.path()
        .home_dir()
        .map(|home| home.display().to_string())
        .map_err(|error| error.to_string())
}

/// Raw bytes: as JSON, a replay would be a number per byte, several megabytes of text to parse.
#[tauri::command]
async fn terminal_replay(
    app: tauri::AppHandle,
    id: u64,
    generation: u64,
) -> Result<tauri::ipc::Response, String> {
    maitty_desktop_client::terminal_replay(id, generation, daemon_executable(&app)?)
        .await
        .map(tauri::ipc::Response::new)
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn send_terminal_input(
    app: tauri::AppHandle,
    id: u64,
    generation: u64,
    data: Vec<u8>,
) -> Result<String, String> {
    maitty_desktop_client::send_terminal_input(id, generation, data, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn resize_terminal(
    app: tauri::AppHandle,
    id: u64,
    generation: u64,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    maitty_desktop_client::resize_terminal(id, generation, cols, rows, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn pane_terminal_replay(
    app: tauri::AppHandle,
    term: u32,
) -> Result<tauri::ipc::Response, String> {
    maitty_desktop_client::pane_terminal_replay(term, daemon_executable(&app)?)
        .await
        .map(tauri::ipc::Response::new)
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn pane_terminal_resize(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    term: u32,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    // Another machine's pane is asked over that machine's line; this computer's, as ever.
    if routing::is_remote(machine) {
        return wire.command(machine, term, PaneCommand::Resize { cols, rows });
    }
    maitty_desktop_client::pane_terminal_resize(term, cols, rows, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// Which commit name and email git uses on a machine (this computer when `machine` is left out),
/// and the folders where a rule gives another. Read by that machine's daemon; nothing is written.
#[tauri::command]
async fn git_identities(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
) -> Result<serde_json::Value, String> {
    let daemon = wire.identities_daemon(machine, || daemon_executable(&app))?;
    maitty_desktop_client::git_identities(daemon)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// Previews, writes or removes a folder's GitHub account and commit identity rule on a machine (this
/// computer when `machine` is left out). `change` is a `GitRuleChange` as JSON; that machine's
/// daemon checks it and does it. Answers the lines, by file.
#[tauri::command]
async fn git_identity_rule(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    change: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let change: maitty_shared::protocol::GitRuleChange =
        serde_json::from_value(change).map_err(|error| format!("invalid rule change: {error}"))?;
    let daemon = wire.rule_daemon(machine, || daemon_executable(&app))?;
    maitty_desktop_client::git_identity_rule(change, daemon)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn repo_query(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    term: u32,
    question: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let question: maitty_shared::repo::RepoRequest =
        serde_json::from_value(question).map_err(|error| format!("invalid repository request: {error}"))?;
    let daemon = wire.repo_daemon(machine, &question, || daemon_executable(&app))?;
    maitty_desktop_client::repo_query(term, question, daemon)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// Saves an editor's text over an existing file of the checkout `term` is in, when it is still the `version`
/// the editor read. The daemon refuses anything but a plain file inside the checkout. A pane of another machine saves
/// only a markdown document, through that machine's own daemon (ADR 0014).
#[tauri::command]
async fn save_project_file(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    term: u32,
    path: String,
    contents: String,
    version: Option<String>,
) -> Result<serde_json::Value, String> {
    let daemon = wire.save_daemon(machine, &path, || daemon_executable(&app))?;
    maitty_desktop_client::save_project_file(term, path, contents, version, daemon)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// A worktree of the project at `folder` on `branch`, made by the daemon (trusted like its repo, the repo's
/// setup run, tracked for tidy-up). Answers its folder. The daemon of `machine` makes it (this computer's when
/// absent); the web view names no executable.
#[tauri::command]
async fn add_branch_worktree(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    folder: PathBuf,
    branch: String,
    base: Option<String>,
) -> Result<serde_json::Value, String> {
    // The project's own machine makes it, in its own checkout; another machine answers only with the new folder.
    maitty_desktop_client::branch_worktree(folder, branch, base, wire.worktree_daemon(machine, || daemon_executable(&app))?)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// The agent sessions that closed on this computer, for the Recent sessions list, each saying whether its folder is
/// still there; null when the service running is older. This computer's daemon only: a folder another machine names is
/// not on this disk.
#[tauri::command]
async fn closed_sessions() -> Result<serde_json::Value, String> {
    maitty_desktop_client::closed_sessions()
        .await
        .map_err(|error| format!("{error:#}"))
}

/// The Claude and Codex conversations saved on this computer that the service does not run, for Bring in sessions;
/// null when the service running is older. This computer's daemon only: the folders it names are on this disk.
#[tauri::command]
async fn importable_chats() -> Result<serde_json::Value, String> {
    maitty_desktop_client::importable_chats()
        .await
        .map_err(|error| format!("{error:#}"))
}

/// Stops a Claude or Codex session running outside Maiker, for Bring in sessions to resume it here; false when the service
/// running is older. This computer's daemon only: the process is on this computer.
#[tauri::command]
async fn stop_elsewhere(pid: u32, started: u64) -> Result<serde_json::Value, String> {
    maitty_desktop_client::stop_elsewhere(pid, started)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// Reopens a closed session from the Recent sessions list whose folder is gone: the daemon makes its worktree again
/// from the record it keeps and starts the agent there with its conversation. False when the service running is older.
/// This computer's daemon only, like `closed_sessions`.
#[tauri::command]
async fn reopen_closed_session(agent: String, session: String) -> Result<serde_json::Value, String> {
    maitty_desktop_client::reopen_closed_session(agent, session)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// Makes the removed folder of a closed or saved session again, from the record the daemon keeps, and starts nothing:
/// the window then starts the session there in the view Settings picks. The folder, or null when the service running is
/// older. This computer's daemon only, like `closed_sessions`.
#[tauri::command]
async fn ready_closed_folder(agent: String, session: String) -> Result<serde_json::Value, String> {
    maitty_desktop_client::ready_closed_folder(agent, session)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// Removes worktrees of the project with the daemon: each folder with whether to go on when it holds uncommitted
/// changes (they are lost). A branch is kept unless it is already merged, and a worktree something still runs in is
/// kept. Answers once it is done with what went and why each other one stayed (`maitty_desktop_client::tidy_worktrees`),
/// or null from an older service, so the caller looks again.
#[tauri::command]
async fn remove_worktrees(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    items: Vec<(PathBuf, bool)>,
) -> Result<serde_json::Value, String> {
    let daemon = wire.worktrees_daemon(machine, || daemon_executable(&app), maitty_machines::remote_worktrees::vet_worktrees_tidied)?;
    maitty_desktop_client::tidy_worktrees(items, daemon)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// A worktree on `branch` made off pane `term` by the daemon that owns the pane, which opens a session in it: this
/// computer's when `machine` is absent, else that machine's, so a project heading's New worktree works there too.
#[tauri::command]
async fn new_worktree_session(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    term: u32,
    branch: String,
    base: Option<String>,
) -> Result<serde_json::Value, String> {
    let daemon = wire.new_worktree_daemon(machine, || daemon_executable(&app))?;
    maitty_desktop_client::new_worktree_session(term, branch, base, daemon)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn search_panes(app: tauri::AppHandle, query: String) -> Result<serde_json::Value, String> {
    maitty_desktop_client::search_panes(query, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// What agents reported using over a period (`day`, `week` or `month`), from the daemon's
/// usage store on this computer.
#[tauri::command]
async fn usage_report(app: tauri::AppHandle, period: String) -> Result<serde_json::Value, String> {
    let period = match period.as_str() {
        "day" => maitty_shared::usage_report::UsagePeriod::Day,
        "week" => maitty_shared::usage_report::UsagePeriod::Week,
        "month" => maitty_shared::usage_report::UsagePeriod::Month,
        other => return Err(format!("unknown usage period: {other}")),
    };
    maitty_desktop_client::usage_report(period, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn start_shell_session(
    app: tauri::AppHandle,
    cwd: PathBuf,
) -> Result<serde_json::Value, String> {
    maitty_desktop_client::start_shell_session(cwd, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// Start an agent as the first command of a new terminal session (see `maitty_desktop_client::start_agent_session`).
#[tauri::command]
async fn start_agent_session(
    app: tauri::AppHandle,
    cwd: PathBuf,
    agent: String,
    flags: Vec<String>,
) -> Result<serde_json::Value, String> {
    maitty_desktop_client::start_agent_session(cwd, agent, flags, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// Start GitHub's own sign-in (`gh auth login`, see `maitty_desktop_client::GITHUB_SIGN_IN_COMMAND`) in a new
/// terminal session of a machine, this computer when `machine` is left out. The window chooses the machine and
/// nothing else: no word of the command comes from it.
#[tauri::command]
async fn start_github_sign_in(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
) -> Result<serde_json::Value, String> {
    if let Some(machine) = machine.filter(|machine| routing::is_remote(Some(*machine))) {
        return wire.github_sign_in(machine).map(|()| serde_json::Value::Null);
    }
    let home = app.path().home_dir().map_err(|error| error.to_string())?;
    maitty_desktop_client::start_github_sign_in(home, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// Rewinds the checkout `term` is in to one of its daemon's snapshots (this computer's, or `machine`'s
/// through its own daemon). That daemon keeps what is there now first, so the rewind can be undone,
/// refuses while an agent works in the checkout, and with `tell_agent` tells the pane's agent its files
/// were rewound. Answers `{"Restored": n}`.
#[tauri::command]
async fn restore_snapshot(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    term: u32,
    commit: String,
    tell_agent: bool,
) -> Result<serde_json::Value, String> {
    let daemon = wire.restore_daemon(machine, &commit, || daemon_executable(&app))?;
    maitty_desktop_client::restore_snapshot(term, commit, tell_agent, daemon)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn send_when_agent_ready(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    term: u32,
    text: String,
    operation: Option<u64>,
) -> Result<serde_json::Value, String> {
    // Another machine's line does not say which daemon version it reaches, so its sends stay unnamed.
    if routing::is_remote(machine) {
        let there = wire.daemon(machine, || daemon_executable(&app))?;
        return maitty_desktop_client::send_when_ready_there(term, text, there)
            .await
            .map_err(|error| format!("{error:#}"));
    }
    maitty_desktop_client::send_when_ready(term, text, operation, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn rename_terminal_session(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    term: u32,
    name: String,
) -> Result<serde_json::Value, String> {
    if routing::is_remote(machine) {
        let there = wire.daemon(machine, || daemon_executable(&app))?;
        return maitty_desktop_client::rename_terminal_session_there(term, name, there)
            .await
            .map_err(|error| format!("{error:#}"));
    }
    maitty_desktop_client::rename_terminal_session(term, name, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn mark_terminal_seen(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    term: u32,
) -> Result<serde_json::Value, String> {
    if routing::is_remote(machine) {
        return wire
            .command(machine, term, PaneCommand::Seen)
            .map(|()| serde_json::Value::Null);
    }
    maitty_desktop_client::mark_terminal_seen(term, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// The person's answer to a session that asked to start helpers: `allow`, `always` or `no`.
#[tauri::command]
async fn answer_helpers(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    term: u32,
    choice: String,
) -> Result<serde_json::Value, String> {
    let choice = maitty_desktop_client::helper_choice(&choice).map_err(|error| format!("{error:#}"))?;
    if routing::is_remote(machine) {
        return wire
            .command(machine, term, PaneCommand::AnswerHelpers(choice))
            .map(|()| serde_json::Value::Null);
    }
    maitty_desktop_client::answer_helpers(term, choice, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// The person's answer to a chat that asked to start helpers (ADR 0016): `allow`, `always` or `no`.
#[tauri::command]
async fn answer_chat_helpers(id: u64, choice: String) -> Result<serde_json::Value, String> {
    let choice = maitty_desktop_client::helper_choice(&choice).map_err(|error| format!("{error:#}"))?;
    maitty_desktop_client::answer_chat_helpers(id, choice)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// The person's answer to an agent's request for a secret: the value, or none to decline (ADR 0006). This
/// computer's daemon only; the value is passed on and not kept or logged.
#[tauri::command]
async fn answer_secret(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    id: u64,
    value: Option<String>,
) -> Result<serde_json::Value, String> {
    wire.require_local(machine, "Giving a secret")?;
    maitty_desktop_client::answer_secret(id, value, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// The files more than one of a project's checkouts changed (name, folder per checkout). This computer's only.
#[tauri::command]
async fn worktree_overlaps(
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    checkouts: Vec<(String, String)>,
) -> Result<Vec<maitty_shared::overlap::Overlap>, String> {
    wire.require_local(machine, "Worktrees")?;
    maitty_desktop_client::checkout_overlaps(checkouts.into_iter().map(|(name, folder)| (name, PathBuf::from(folder))).collect())
        .await
        .map_err(|error| format!("{error:#}"))
}

/// The brief a new agent starts with when the work of the agent in `term` is handed to it. This computer's panes only.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn handoff_brief(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    term: u32,
    agent: String,
    task: String,
    last_prompt: String,
    branch: Option<String>,
    checkout: String,
) -> Result<String, String> {
    wire.require_local(machine, "Handing off")?;
    maitty_desktop_client::handoff_brief(term, agent, task, last_prompt, branch, PathBuf::from(checkout), daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn close_session_with_undo(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    term: u32,
) -> Result<serde_json::Value, String> {
    if routing::is_remote(machine) {
        return wire
            .command(machine, term, PaneCommand::CloseSession)
            .map(|()| serde_json::Value::Null);
    }
    maitty_desktop_client::close_session_with_undo(term, daemon_executable(&app)?)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn close_conversation_with_undo(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    id: u64,
    generation: u64,
) -> Result<serde_json::Value, String> {
    maitty_desktop_client::close_conversation_with_undo(id, generation, wire.daemon(machine, || daemon_executable(&app))?)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// The window shows a finished chat: the daemon that runs it turns its done to idle.
#[tauri::command]
async fn mark_conversation_seen(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    id: u64,
) -> Result<serde_json::Value, String> {
    maitty_desktop_client::mark_conversation_seen(id, wire.daemon(machine, || daemon_executable(&app))?)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn rename_conversation(
    app: tauri::AppHandle,
    wire: tauri::State<'_, terminal_stream::Wire>,
    machine: Option<u16>,
    id: u64,
    title: String,
) -> Result<serde_json::Value, String> {
    maitty_desktop_client::rename_conversation(id, title, wire.daemon(machine, || daemon_executable(&app))?)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn daemon_restart_status() -> Result<serde_json::Value, String> {
    maitty_desktop_client::daemon_restart_status()
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn restart_mismatched_daemon(app: tauri::AppHandle, expected_protocol: u32) -> Result<(), String> {
    let file = service_repair::current_daemon_file(&app)?;
    maitty_desktop_client::restart_mismatched_daemon(expected_protocol, &file)
        .await
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn daemon_update_status(app: tauri::AppHandle) -> serde_json::Value {
    maitty_desktop_client::daemon_update_status(&app.package_info().version.to_string())
}

#[tauri::command]
async fn restart_stale_daemon(
    app: tauri::AppHandle,
    expected_version: String,
) -> Result<(), String> {
    let file = service_repair::current_daemon_file(&app)?;
    maitty_desktop_client::restart_stale_daemon(
        &app.package_info().version.to_string(),
        &expected_version,
        &file,
    )
    .await
    .map_err(|error| format!("{error:#}"))
}

pub fn run() {
    #[cfg(target_os = "linux")]
    linux_gpu::prefer_gpu_drawing();
    let mut builder = tauri::Builder::default();
    // First, so a second launch ends before anything else starts. A development build, or one pointed at a service of
    // its own, stays a window of its own beside the installed app.
    if !cfg!(debug_assertions) && maitty_shared::brand::env_var_os("SOCKET").is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            tray::show_window(app);
            let args = args.into_iter().skip(1).map(Into::into);
            opened_documents::offer(app, opened_documents::from_args(args, std::path::Path::new(&cwd)));
        }));
    }
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(machines::Machines(maitty_machines::local_machines::local_machines()))
        .manage(terminal_stream::StreamState::default())
        .manage(terminal_stream::MachineStates::default())
        .manage(terminal_stream::TerminalOutput::default())
        .manage(terminal_stream::Wire::default())
        .manage(performance::ProcessStats::default())
        .manage(add_machine::AddProbe::default())
        .manage(file_send::Transfers::default())
        .manage(opened_documents::OpenedDocuments::default())
        .setup(|app| {
            let cwd = std::env::current_dir().unwrap_or_default();
            opened_documents::offer(app.handle(), opened_documents::from_args(std::env::args_os().skip(1), &cwd));
            app_log::start(&app.package_info().version.to_string());
            // The development server's origin is let in only by a debug build.
            let dev_origin = cfg!(debug_assertions)
                .then(|| app.config().build.dev_url.as_ref().map(|url| url.origin().ascii_serialization()))
                .flatten();
            app.manage(output_socket::OutputSocket::start(dev_origin));
            terminal_stream::start(
                app.handle().clone(),
                app.state::<machines::Machines>().0.machines.clone(),
            );
            // Bringing the shared daemon up to this release copies a file and may run it. Done
            // here, on a thread of its own, the first command that needs the daemon finds it
            // ready and does not do that work on whichever thread it runs on.
            // The app works without its tray item, so one the system refuses is only said.
            if let Err(error) = tray::start(app.handle()) {
                tracing::warn!("adding the tray item: {error}");
            }
            let handle = app.handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                if let Err(error) = daemon_executable(&handle) {
                    tracing::error!("preparing the service: {error}");
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_sessions,
            tray::set_tray_sessions,
            connect_agent,
            agent_auth::agent_auth_status,
            agent_auth::agent_sign_out,
            new_chat::agents_installed,
            new_chat::git_branches,
            new_chat::git_switch_branch,
            add_branch_worktree,
            mark_conversation_seen,
            closed_sessions,
            importable_chats,
            stop_elsewhere,
            reopen_closed_session,
            ready_closed_folder,
            changes::git_commit_all,
            changes::git_discard_file,
            changes::git_create_pull_request,
            changes::git_sync,
            worktrees::worktree_standing,
            worktrees::kept_worktrees,
            worktrees::worktree_recreate,
            worktrees::worktree_merge,
            remove_worktrees,
            machines::list_machines,
            terminal_stream::list_machines_overview,
            terminal_stream::retry_machine,
            open_link::open_link,
            pull_requests::pull_requests,
            pull_requests::pull_request,
            markdown_file::read_markdown_file,
            opened_documents::take_opened_documents,
            daemon_log::open_daemon_log,
            daemon_log::export_daemon_log,
            app_log::log_problem,
            diagnostics::prepare_diagnostics,
            diagnostics::save_diagnostics,
            highlight::highlight_file,
            machine_update::update_machine,
            machine_update::restart_machine_service,
            machine_update::machine_activity,
            terminal_stream::start_session_on_machine,
            terminal_stream::remove_machine,
            terminal_stream::set_machine_grant,
            add_machine::list_ssh_hosts,
            add_machine::add_machine,
            add_machine::cancel_add_machine,
            add_machine::open_machine_login,
            agent_install::agent_install_command,
            agent_install::install_agent,
            reveal::reveal_in_explorer,
            file_send::send_files_to_machine,
            file_send::cancel_file_send,
            image_paste::save_pasted_image,
            export::save_export,
            image_paste::send_pasted_image,
            read_specialists,
            default_session_folder,
            terminal_stream::terminal_history,
            terminal_stream::watch_terminal_output,
            terminal_stream::list_folders,
            terminal_stream::create_folder,
            terminal_stream::ask_machine_list,
            terminal_stream::clone_repository,
            terminal_stream::cancel_clone,
            terminal_stream::folder_git,
            terminal_stream::agent_sign_in,
            terminal_stream::github_accounts,
            terminal_stream::github_repos,
            terminal_stream::github_owners,
            terminal_stream::get_shared_settings,
            terminal_stream::set_shared_setting,
            terminal_stream::set_newer_shared_setting,
            sounds::list_sounds,
            sounds::play_sound,
            output_socket::open_terminal_socket,
            terminal_replay,
            send_terminal_input,
            resize_terminal,
            pane_terminal_replay,
            terminal_stream::terminal_input,
            pane_terminal_resize,
            repo_query,
            skills::skills,
            skills::skill_file,
            save_project_file,
            git_identities,
            git_identity_rule,
            search_panes,
            usage_report,
            new_worktree_session,
            start_agent_session,
            start_github_sign_in,
            start_shell_session,
            rename_terminal_session,
            send_when_agent_ready,
            restore_snapshot,
            agent_move::move_agent,
            mark_terminal_seen,
            answer_helpers,
            answer_chat_helpers,
            answer_secret,
            handoff_brief,
            worktree_overlaps,
            close_session_with_undo,
            close_conversation_with_undo,
            rename_conversation,
            daemon_restart_status,
            restart_mismatched_daemon,
            daemon_update_status,
            restart_stale_daemon,
            service_repair::local_service_report,
            service_repair::repair_local_service,
            performance::performance_sample
        ])
        .build(tauri::generate_context!())
        .expect("Maiker desktop host failed")
        .run(|app, event| {
            // macOS hands an opened file over as an event, never as an argument.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = &event {
                tray::show_window(app);
                let args = urls.iter().map(|url| url.to_string().into());
                opened_documents::offer(app, opened_documents::from_args(args, std::path::Path::new("/")));
            }
            if let tauri::RunEvent::ExitRequested {
                code: Some(code),
                api,
                ..
            } = event
                && tray::close_instead_of_exit(app, code)
            {
                api.prevent_exit();
            }
        });
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_an_absolute_claude_folder_without_dot_dot_can_be_repaired_from_the_window() {
        // Windows has no absolute path without a drive letter, so the sample comes from the system.
        let absolute = std::env::temp_dir().join("agents").join("claude-home");
        let absolute = absolute.to_str().unwrap();
        assert!(super::connectable_config_dir("claude", absolute).is_ok());
        assert!(super::connectable_config_dir("claude", "relative/dir").is_err());
        assert!(super::connectable_config_dir("claude", &format!("{absolute}/../etc")).is_err());
        assert!(super::connectable_config_dir("codex", absolute).is_err());
    }

    use super::first_existing_daemon;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP_DIRECTORY: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn daemon_lookup_uses_the_first_existing_packaged_or_adjacent_binary() {
        let directory = std::env::temp_dir().join(format!(
            "{}-path-{}-{}",
            maitty_shared::brand::DAEMON_NAME,
            std::process::id(),
            NEXT_TEMP_DIRECTORY.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&directory).unwrap();

        let missing_resource = directory.join("resources").join("maiker.exe");
        let sidecar_name = format!("{}-x86_64-pc-windows-msvc.exe", maitty_shared::brand::DAEMON_NAME);
        let adjacent_sidecar = directory.join(&sidecar_name);
        let adjacent_daemon = directory.join("maiker.exe");
        std::fs::write(&adjacent_sidecar, []).unwrap();
        std::fs::write(&adjacent_daemon, []).unwrap();

        assert_eq!(
            first_existing_daemon(&[missing_resource, adjacent_sidecar.clone(), adjacent_daemon,]),
            Some(adjacent_sidecar)
        );

        let packaged_directory = directory.join("resources");
        std::fs::create_dir(&packaged_directory).unwrap();
        let packaged_daemon = packaged_directory.join("maiker.exe");
        std::fs::write(&packaged_daemon, []).unwrap();
        assert_eq!(
            first_existing_daemon(&[
                packaged_daemon.clone(),
                directory.join(&sidecar_name),
                directory.join("maiker.exe"),
            ]),
            Some(packaged_daemon.clone())
        );

        std::fs::remove_file(directory.join(&sidecar_name))
            .unwrap();
        std::fs::remove_file(directory.join("maiker.exe")).unwrap();
        std::fs::remove_file(packaged_daemon).unwrap();
        std::fs::remove_dir(packaged_directory).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
}
