//! Live terminal output for the window, from every machine. The hub holds a line to this
//! computer's daemon (machine 0) and one to each configured machine; this forwards what they
//! push to the window as events and frames, and keeps each pane's history so a view that opens
//! later can catch up and then continue from the next chunk without a gap or a repeat.
//!
//! A PTY read is often a few bytes and every message is a trip through the web view, so output
//! waits briefly and one frame carries what gathered (`streams.rs` holds the rules, including
//! how little another machine may take). Frames go over the raw channel the window opens with
//! `watch_terminal_output`, as bytes rather than JSON. This computer's state goes out as
//! `sessions-changed` when it changes, so the window need not poll; a change to some panes
//! arrives as a delta and is merged, so the window always gets a whole snapshot. Another
//! machine's goes out as `machine-sessions-changed`, and each machine's connection state as
//! `machine-state`.
//!
//! The stream attaches without replays: a pane's replay is asked for over the stream when a view
//! opens on it (`terminal_history`), so panes nobody looks at cost nothing to carry.

use crate::hub::{Hub, HubHandle, LocalDial, MACHINE_STATE_EVENT, MachineState, StateWords, Update, describe};
use crate::routing::{self, machine_of};
use crate::streams::{Out, Streams};
use maitty_desktop_client::PaneCommand;
use maitty_machines::link::Timing;
use maitty_machines::machine_config::Grant;
use maitty_machines::machine_ids::MachineIds;
use maitty_machines::{MachineDef, MachineId, Outgoing};
use maitty_shared::agent_commands::AgentCommand;
use maitty_shared::protocol::{COMPATIBLE_SINCE, ClientMsg, Command, FolderListing, GitHubAnswer, GitHubRepoList, GitHubReport, Query, SignInAgent, SignInFailure, SignInRequest, SignInState, Snapshot, Status, TermId};
use maitty_shared::settings_view::{Appearance, NewSessionView, SettingKey, SettingValue, SharedSettings, SidebarSide};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::ipc::{Channel, Response};
use tauri::{AppHandle, Emitter, Manager};

/// Carries this computer's `Snapshot` (what `list_sessions` returns) as it changes, or `null`
/// when the line dropped and the window should ask for the list itself.
const SESSIONS_EVENT: &str = "sessions-changed";
/// Carries another machine's whole snapshot as it changes: `{machine, snapshot}`.
const MACHINE_SESSIONS_EVENT: &str = "machine-sessions-changed";
/// Carries what another machine said went wrong with a request: `{machine, text}`.
/// Carries the number of a machine that was removed from the list.
const MACHINE_REMOVED_EVENT: &str = "machine-removed";
/// Carries what an opted-in machine wants shown: `{machine, text}`.
const MACHINE_NOTICE_EVENT: &str = "machine-notice";
/// Carries text an opted-in machine asks to be copied: `{machine, text}`.
const MACHINE_CLIPBOARD_EVENT: &str = "machine-clipboard";
/// Carries a daemon's decision to alert for a pane: `{machine, term, status}` (`blocked` or `done`).
const SESSION_ATTENTION_EVENT: &str = "session-attention";
/// Says a conversation of this computer's daemon changed: `{conversation, generation}`.
const CONVERSATION_CHANGED_EVENT: &str = "conversation-changed";
const MACHINE_ERROR_EVENT: &str = "machine-error";
const FOLDER_LISTING_EVENT: &str = "folder-listing";
/// How a machine's making of a folder ended: `{machine, tag, outcome}`.
const FOLDER_CREATED_EVENT: &str = "folder-created";
/// How a clone a window asked for ended.
const REPOSITORY_CLONED_EVENT: &str = "repository-cloned";
/// How far a clone has got, any number of times before it ends: `{machine, tag, phase, percent}`.
const CLONE_PROGRESS_EVENT: &str = "clone-progress";
/// What a folder's branches request found or did on a machine: `{machine, tag, state, why, listing, branch}`.
const FOLDER_GIT_EVENT: &str = "folder-git";
/// Who a machine says is signed in to GitHub there: `{machine, tag, report}`.
const GITHUB_ACCOUNTS_EVENT: &str = "github-accounts";
/// The repositories a machine's GitHub account can clone: `{machine, tag, state, why, listed}`.
const GITHUB_REPOS_EVENT: &str = "github-repos";
/// Whose repositories a machine can list: the same shape, `listed` a list of logins.
const GITHUB_OWNERS_EVENT: &str = "github-owners";
/// Longer than any owner or search the daemon takes.
const MOST_GITHUB_WORD_BYTES: usize = 256;
/// The slash commands and skills an agent takes on a machine: `{machine, tag, answer}`, `answer` `{Ok}` or `{Err}`.
const AGENT_COMMANDS_EVENT: &str = "agent-commands";
/// Where an agent's sign-in stands on this computer: `{machine, tag, agent, state, link, code, failure}`.
const AGENT_SIGN_IN_EVENT: &str = "agent-sign-in";
/// A machine's home folder, as its daemon reads it.
const REMOTE_HOME: &str = "~";
/// Longest repository address the daemon accepts.
const MOST_ADDRESS_BYTES: usize = 2048;
/// The shared settings, whenever the daemon says them: the answer to a question, or a change.
const SHARED_SETTINGS_EVENT: &str = "shared-settings";

/// The longest folder path sent to another machine.
const MOST_FOLDER_BYTES: usize = 4096;

const NOT_CONNECTED: &str = "The terminal is not connected to the daemon";

#[derive(Default)]
pub struct StreamState(Mutex<Streams>);

/// Each machine's last state, for a window that was not there to hear it change.
#[derive(Default)]
pub struct MachineStates(Mutex<BTreeMap<u16, MachineState>>);

impl MachineStates {
    /// Whether the machine called `name` (any case) is `connected` now.
    pub fn is_connected(&self, name: &str) -> bool {
        self.0.lock().is_ok_and(|states| {
            states
                .values()
                .any(|state| state.name.eq_ignore_ascii_case(name) && state.state == "connected")
        })
    }
}

/// A machine as the window finds it when it starts: its state, and the snapshot it last gave.
#[derive(Clone, Serialize, Debug)]
pub struct MachineOverview {
    #[serde(flatten)]
    pub state: MachineState,
    pub snapshot: Option<Box<Snapshot>>,
}

/// The overview of every machine but this computer, which the window asks for itself.
pub fn overview(states: &MachineStates, streams: &Streams) -> Vec<MachineOverview> {
    let Ok(states) = states.0.lock() else {
        return Vec::new();
    };
    states
        .values()
        .filter(|state| state.machine != MachineId::LOCAL.0)
        .map(|state| MachineOverview {
            snapshot: streams
                .last_snapshot(MachineId(state.machine))
                .map(|snapshot| Box::new(snapshot.clone())),
            state: state.clone(),
        })
        .collect()
}

/// Start a terminal session in a folder of another machine.
#[tauri::command]
pub fn start_session_on_machine(
    wire: tauri::State<'_, Wire>,
    machine: u16,
    folder: String,
) -> Result<(), String> {
    wire.new_session(machine, &folder)
}

/// Dial a machine now, and let a daemon that was refused be looked at again.
#[tauri::command]
pub fn retry_machine(wire: tauri::State<'_, Wire>, name: String) -> Result<(), String> {
    wire.0
        .get()
        .ok_or_else(|| NOT_CONNECTED.to_string())?
        .retry(&name);
    Ok(())
}

/// Take a machine out of the list: its entry leaves `config.local.toml` first, and only when
/// that worked is its connection stopped and its record forgotten. The machine, its sessions and
/// the layout saved under its name are not touched.
#[tauri::command]
pub async fn remove_machine(wire: tauri::State<'_, Wire>, name: String) -> Result<(), String> {
    let handle = wire.0.get().ok_or_else(|| NOT_CONNECTED.to_string())?;
    let file = maitty_machines::local_machines::config_path().with_file_name("config.local.toml");
    let entry = name.clone();
    tauri::async_runtime::spawn_blocking(move || remove_entry(&file, &entry))
        .await
        .map_err(|error| format!("Could not remove {name}: {error}"))??;
    handle.remove(&name);
    Ok(())
}

/// Allow or stop one of a machine's powers over this computer. The entry in `config.local.toml`
/// is written first; only when that worked does the host start or stop acting on what the machine
/// sends, and the window is told the machine's new state.
#[tauri::command]
pub async fn set_machine_grant(
    app: AppHandle,
    wire: tauri::State<'_, Wire>,
    name: String,
    grant: String,
    on: bool,
) -> Result<(), String> {
    let handle = wire.handle()?.clone();
    let grant = Grant::parse(&grant).ok_or_else(|| format!("{grant} is not something a machine can be allowed"))?;
    if handle.id_of(&name).is_none() {
        return Err(format!("{name} is not one of this computer's machines"));
    }
    let file = maitty_machines::local_machines::config_path().with_file_name("config.local.toml");
    let entry = name.clone();
    tauri::async_runtime::spawn_blocking(move || write_grant(&file, &entry, grant, on))
        .await
        .map_err(|error| format!("Could not change {name}: {error}"))??;
    if let Some(machine) = handle.set_grant(&name, grant, on)
        && let Ok(mut states) = app.state::<MachineStates>().0.lock()
        && let Some(state) = states.get_mut(&machine.0)
    {
        let opts = handle.opts_of(machine);
        (state.clipboard, state.notices, state.sounds) = (opts.clipboard, opts.notices, opts.sounds);
        let _ = app.emit(MACHINE_STATE_EVENT, state.clone());
    }
    Ok(())
}

/// Write one grant of the entry named `name` in the machine file.
fn write_grant(file: &std::path::Path, name: &str, grant: Grant, on: bool) -> Result<(), String> {
    match maitty_machines::machine_config::set_grant(file, name, grant, on) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!(
            "{name} is not in config.local.toml, so it cannot be changed here."
        )),
        Err(error) => Err(format!("Could not change {name}: {error:#}")),
    }
}

/// Delete the entry named `name` from the machine file.
fn remove_entry(file: &std::path::Path, name: &str) -> Result<(), String> {
    match maitty_machines::machine_config::remove_machine(file, name) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!(
            "{name} is not in config.local.toml, so it cannot be removed here."
        )),
        Err(error) => Err(format!("Could not remove {name}: {error:#}")),
    }
}

#[tauri::command]
pub fn list_machines_overview(
    states: tauri::State<'_, MachineStates>,
    streams: tauri::State<'_, StreamState>,
) -> Vec<MachineOverview> {
    match streams.0.lock() {
        Ok(streams) => overview(&states, &streams),
        Err(_) => Vec::new(),
    }
}

/// The window's channel for output frames. None until the window asks; a window that reloads
/// asks again and takes the place of the old one.
#[derive(Default)]
pub struct TerminalOutput(Mutex<Option<Channel<Response>>>);

/// The least time between two asks of one machine for its list made through `ask_machine_list`,
/// so a window that asks in a loop cannot flood the machine with `Query::List`.
pub const WINDOW_LIST_ASK_EVERY: Duration = Duration::from_secs(5);

/// Where typed keys and requests for a replay go: to the machine's line, through the hub.
/// Empty until the hub has started. Also holds when the window last asked each machine for its
/// list.
#[derive(Default)]
pub struct Wire(OnceLock<HubHandle>, Mutex<BTreeMap<MachineId, Instant>>);

impl Wire {
    #[cfg(test)]
    pub fn reaching(handle: HubHandle) -> Wire {
        let wire = Wire::default();
        let _ = wire.0.set(handle);
        wire
    }

    /// Where a conversation request goes: this computer's daemon (`local` says where it is), or
    /// another machine's, over request lines of its own beside its long one (ADR 0007). A
    /// machine that is down or was refused takes nothing, and what it answers is vetted before
    /// anything reads it.
    pub fn daemon(
        &self,
        machine: Option<u16>,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        self.daemon_vetting(machine, local, maitty_machines::remote_chat::vet_chat_reply)
    }

    /// Where a problem report asks for a machine's service log: `daemon`, taking only a log from it.
    pub fn log_daemon(
        &self,
        machine: Option<u16>,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        self.daemon_vetting(machine, local, maitty_machines::remote_chat::vet_service_log)
    }

    /// The name of another machine the window names by number, for a step that reaches it by name
    /// (a file sent over its ssh line): refused for this computer and for one not connected.
    pub fn remote_name(&self, machine: Option<u16>) -> Result<String, String> {
        if !routing::is_remote(machine) {
            return Err("that is this computer".into());
        }
        let id = machine_of(machine);
        let handle = self.handle()?;
        if !handle.takes_requests(id) {
            return Err(refusal(handle, id));
        }
        handle.name_of(id).ok_or_else(|| refusal(handle, id))
    }

    /// Where a request for a branch's worktree goes: `daemon`, taking only the new folder, one
    /// plain absolute path, from another machine.
    pub fn worktree_daemon(
        &self,
        machine: Option<u16>,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        self.daemon_vetting(machine, local, maitty_machines::remote_chat::vet_worktree_reply)
    }

    /// Where a request of the worktrees view goes (the worktrees a machine keeps, where one stands,
    /// removing some): `daemon`, taking from another machine only the answer `vet` passes
    /// (`maitty_machines::remote_worktrees`). Merging and recreating run this computer's git, so
    /// they never come here.
    pub fn worktrees_daemon(
        &self,
        machine: Option<u16>,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
        vet: fn(maitty_shared::protocol::Reply) -> Result<maitty_shared::protocol::Reply, String>,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        self.daemon_vetting(machine, local, vet)
    }

    /// Where a new worktree made off a pane goes (`new_worktree_session`, a project heading's New
    /// worktree): the daemon that owns the pane, taking from another machine only its list, to find
    /// the pane's workspace, and the acknowledgement that the worktree was made.
    pub fn new_worktree_daemon(
        &self,
        machine: Option<u16>,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        self.daemon_vetting(machine, local, maitty_machines::remote_chat::vet_new_worktree_reply)
    }

    /// Where a question about a pane's repository goes. This computer's daemon answers any of
    /// them; another machine's is asked only what `remote_repo::may_ask` allows (what changed and
    /// its diff, a folder's listing, a markdown document), and any other question is refused here
    /// in the words the window uses for a feature that needs the files.
    pub fn repo_daemon(
        &self,
        machine: Option<u16>,
        question: &maitty_shared::repo::RepoRequest,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        if routing::is_remote(machine) && !maitty_machines::remote_repo::may_ask(question) {
            self.require_local(machine, "Inspect")?;
        }
        let asked = question.clone();
        self.daemon_vetting(machine, local, move |reply| maitty_machines::remote_repo::vet_repo_reply(&asked, reply))
    }


    /// Where saving a markdown document goes: this computer's daemon, or another machine's, which
    /// answers with the new version or that the file changed, and nothing else. Any other kind of
    /// file on another machine is refused here in the window's words for a feature that needs the files.
    pub fn save_daemon(
        &self,
        machine: Option<u16>,
        path: &str,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        if routing::is_remote(machine) && !maitty_machines::remote_repo::may_save(path) {
            self.require_local(machine, "Editing a file other than a markdown document")?;
        }
        self.daemon_vetting(machine, local, maitty_machines::remote_repo::vet_save_reply)
    }

    /// Where `request` for a pane's checkout on another machine is asked: that machine's daemon,
    /// whose answer is one cleaned line of the kind `request` has. This computer runs its own git
    /// instead.
    pub fn git_daemon(
        &self,
        machine: Option<u16>,
        request: &maitty_shared::protocol::GitRequest,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        let not_here = || Err("This computer's checkouts are not asked of its daemon".to_string());
        let asked = request.clone();
        self.daemon_vetting(machine, not_here, move |reply| maitty_machines::remote_repo::vet_git_reply(&asked, reply))
    }

    /// Where a rewind of a pane's checkout goes: this computer's daemon, or another machine's when
    /// it names one of that daemon's snapshots by its whole commit id, whose answer is how many
    /// files changed and nothing else (ADR 0014).
    pub fn restore_daemon(
        &self,
        machine: Option<u16>,
        commit: &str,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        if routing::is_remote(machine) && !maitty_machines::remote_repo::may_restore(commit) {
            return Err("That is not one of this checkout's snapshots".into());
        }
        self.daemon_vetting(machine, local, maitty_machines::remote_repo::vet_restore_reply)
    }

    /// Where discarding one file's changes in a pane's checkout on another machine is asked: that
    /// machine's daemon, whose answer is one cleaned line. This computer runs its own git instead.
    pub fn discard_daemon(&self, machine: Option<u16>) -> Result<maitty_desktop_client::Daemon, String> {
        let not_here = || Err("This computer's checkouts are not asked of its daemon".to_string());
        self.daemon_vetting(machine, not_here, maitty_machines::remote_repo::vet_discard_reply)
    }

    /// Where "who commits on this machine" is asked: this computer's daemon, or another machine's,
    /// whose answer is that report and nothing else, cleaned.
    pub fn identities_daemon(
        &self,
        machine: Option<u16>,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        self.daemon_vetting(machine, local, maitty_machines::remote_policy::vet_identities_reply)
    }

    /// Where a folder's rule is previewed, written or removed: this computer's daemon, or another
    /// machine's, whose answer is the lines of that rule and nothing else, cleaned.
    pub fn rule_daemon(
        &self,
        machine: Option<u16>,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        self.daemon_vetting(machine, local, maitty_machines::remote_policy::vet_rule_reply)
    }

    /// Where a question about a project's pull requests goes: `daemon`, taking only a cleaned list of
    /// pull requests from another machine.
    pub fn pull_requests_daemon(
        &self,
        machine: Option<u16>,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        self.daemon_vetting(machine, local, maitty_machines::remote_policy::vet_pull_requests_reply)
    }

    /// Where a question about one pull request goes: `daemon`, taking only a cleaned pull request from
    /// another machine.
    pub fn pull_request_daemon(
        &self,
        machine: Option<u16>,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        self.daemon_vetting(machine, local, maitty_machines::remote_policy::vet_pull_request_reply)
    }

    /// `daemon`, with `vet` deciding what another machine's daemon may answer.
    fn daemon_vetting(
        &self,
        machine: Option<u16>,
        local: impl FnOnce() -> Result<std::path::PathBuf, String>,
        vet: impl Fn(maitty_shared::protocol::Reply) -> Result<maitty_shared::protocol::Reply, String> + Send + Sync + 'static,
    ) -> Result<maitty_desktop_client::Daemon, String> {
        use maitty_desktop_client::{Daemon, RemoteDaemon};
        if !routing::is_remote(machine) {
            return local().map(Daemon::Local);
        }
        let id = machine_of(machine);
        let handle = self.handle()?;
        if !handle.takes_requests(id) {
            return Err(refusal(handle, id));
        }
        let route = handle.route(id).ok_or_else(|| refusal(handle, id))?;
        let name = handle.name_of(id).ok_or_else(|| refusal(handle, id))?;
        Ok(Daemon::Remote(RemoteDaemon::new(
            handle.line_key(id),
            name,
            move || {
                let route = route.clone();
                Box::pin(async move { maitty_machines::open_remote(&route, crate::hub::request_dial()?).await })
            },
            vet,
        )))
    }

    /// Refuse a request about a pane's files when the pane is on another machine.
    pub fn require_local(&self, machine: Option<u16>, label: &str) -> Result<(), String> {
        routing::require_local(machine, label, |id| {
            self.0.get().and_then(|handle| handle.name_of(id))
        })
    }

    /// The hub's handle, or why there is none yet.
    pub fn handle(&self) -> Result<&HubHandle, String> {
        self.0.get().ok_or_else(|| NOT_CONNECTED.to_string())
    }

    fn send(&self, machine: MachineId, msg: ClientMsg) -> Result<(), String> {
        let handle = self.0.get().ok_or_else(|| NOT_CONNECTED.to_string())?;
        handle
            .send(Outgoing { machine, msg })
            .map_err(|_| refusal(handle, machine))
    }

    /// Start GitHub's own sign-in in a terminal session on another machine, in its home folder. The
    /// machine is the only thing chosen here: the command is `GITHUB_SIGN_IN_COMMAND`.
    pub fn github_sign_in(&self, machine: u16) -> Result<(), String> {
        if !routing::is_remote(Some(machine)) {
            return Err("This computer starts its own sessions".to_string());
        }
        self.send(
            MachineId(machine),
            maitty_desktop_client::github_sign_in_message(std::path::PathBuf::from(REMOTE_HOME)),
        )
    }

    /// Start a terminal session in `folder` on another machine. The folder is a path there: one
    /// that does not exist opens in that machine's home folder, so `~` is a fair default.
    /// Refused, naming the machine, when it has no line.
    pub fn new_session(&self, machine: u16, folder: &str) -> Result<(), String> {
        if !routing::is_remote(Some(machine)) {
            return Err("This computer starts its own sessions".to_string());
        }
        let folder = folder.trim();
        if folder.is_empty() || folder.len() > MOST_FOLDER_BYTES || folder.chars().any(char::is_control) {
            return Err("Type a folder on that machine, such as ~ or /srv/app".to_string());
        }
        self.send(
            MachineId(machine),
            ClientMsg::Command(Command::NewWorkspace {
                cwd: Some(std::path::PathBuf::from(folder)),
                name: None,
                cmd: None,
            }),
        )
    }

    /// Ask another machine's daemon for its whole list; it comes back as `machine-sessions-changed`.
    /// The window asks while it holds a row of that machine that a list left out with no reason,
    /// so the answer can confirm the row is gone. Refused, naming the machine, when it has no line.
    /// An ask within `WINDOW_LIST_ASK_EVERY` of the last one that went out is dropped: the list
    /// asked for is on its way.
    pub fn ask_machine_list(&self, machine: u16) -> Result<(), String> {
        self.ask_machine_list_at(machine, Instant::now())
    }

    pub(crate) fn ask_machine_list_at(&self, machine: u16, now: Instant) -> Result<(), String> {
        if !routing::is_remote(Some(machine)) {
            return Err("This computer's list is read with list_sessions".to_string());
        }
        let handle = self.handle()?;
        let id = MachineId(machine);
        let mut asked = self.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if asked.get(&id).is_some_and(|at| now.saturating_duration_since(*at) < WINDOW_LIST_ASK_EVERY) {
            return Ok(());
        }
        handle.ask_list(id).map_err(|_| refusal(handle, id))?;
        asked.insert(id, now);
        Ok(())
    }

    /// Ask a machine's daemon (this computer's when none is named) for the folders inside `path`.
    /// The answer comes back as a `folder-listing` event carrying `tag`.
    pub fn list_folders(&self, machine: Option<u16>, path: &str, tag: u64) -> Result<(), String> {
        let path = path.trim();
        if path.is_empty() || path.len() > MOST_FOLDER_BYTES || path.chars().any(char::is_control) {
            return Err("Type a folder, such as ~ or /srv/app".to_string());
        }
        self.send(
            machine_of(machine),
            ClientMsg::Query(Query::ListFolders {
                path: path.to_string(),
                tag,
            }),
        )
    }

    /// Ask a machine's daemon (this computer's when none is named) to make the folder `name` directly inside
    /// `parent`. The daemon decides what a good name and parent are; only what could not be a request is refused
    /// here. The answer comes back as a `folder-created` event carrying `tag`.
    pub fn create_folder(&self, machine: Option<u16>, parent: &str, name: &str, tag: u64) -> Result<(), String> {
        if parent.is_empty() || parent.len() > MOST_FOLDER_BYTES || parent.chars().any(char::is_control) {
            return Err("Choose the folder to make it in first".to_string());
        }
        if name.is_empty() || name.len() > MOST_FOLDER_BYTES || name.chars().any(char::is_control) {
            return Err("That name cannot be sent".to_string());
        }
        self.send(
            machine_of(machine),
            ClientMsg::Query(Query::CreateFolder { parent: parent.to_string(), name: name.to_string(), tag }),
        )
    }

    /// Ask a machine's daemon (this computer's when none is named) to clone the repository at
    /// `address` into a new folder inside `parent`. The daemon decides whether the address is one it
    /// will clone; only what could not be a request at all is refused here. The answer comes back
    /// as a `repository-cloned` event carrying `tag`.
    pub fn clone_repository(&self, machine: Option<u16>, address: &str, parent: &str, tag: u64) -> Result<(), String> {
        let (address, parent) = (address.trim(), parent.trim());
        if address.is_empty() || address.len() > MOST_ADDRESS_BYTES || address.chars().any(char::is_control) {
            return Err("Give the address of the repository to clone".to_string());
        }
        if parent.is_empty() || parent.len() > MOST_FOLDER_BYTES || parent.chars().any(char::is_control) {
            return Err("Choose the folder to clone into".to_string());
        }
        self.send(
            machine_of(machine),
            ClientMsg::Query(Query::CloneRepo {
                address: address.to_string(),
                parent: parent.to_string(),
                tag,
            }),
        )
    }

    /// Ask a machine's daemon (this computer's when none is named) to stop the clone this window started with `tag`.
    /// It goes on the same line as the clone, since a daemon keeps each clone by the connection that asked for it.
    /// The clone's own answer then says it was cancelled.
    pub fn cancel_clone(&self, machine: Option<u16>, tag: u64) -> Result<(), String> {
        self.send(machine_of(machine), ClientMsg::Command(Command::CancelClone { tag }))
    }

    /// Ask a machine's daemon (this computer's when none is named) to list a folder's branches, or to switch,
    /// make or check out one. The daemon checks the folder and every name; only what could not be a request is
    /// refused here. The answer comes back as a `folder-git` event carrying `tag`.
    pub fn folder_git(&self, machine: Option<u16>, folder: &str, request: maitty_shared::protocol::FolderGitRequest, tag: u64) -> Result<(), String> {
        if folder.is_empty() || folder.len() > MOST_FOLDER_BYTES || folder.chars().any(char::is_control) {
            return Err("Choose the folder by its full path".to_string());
        }
        self.send(machine_of(machine), ClientMsg::Query(Query::FolderGit { folder: folder.to_owned(), request, tag }))
    }

    /// Ask this computer's daemon to start, stop or read an agent's sign-in. The answer comes back as an
    /// `agent-sign-in` event carrying `tag`. The window sends only which agent and which of the three; the
    /// daemon owns the command and what it prints.
    pub fn agent_sign_in(&self, agent: SignInAgent, request: SignInRequest, tag: u64) -> Result<(), String> {
        self.send(MachineId::LOCAL, ClientMsg::Query(Query::AgentSignIn { agent, request, tag }))
    }

    /// Ask a machine's daemon (this computer's when none is named) who is signed in to GitHub there.
    /// The answer comes back as a `github-accounts` event carrying `tag`.
    pub fn github_accounts(&self, machine: Option<u16>, tag: u64) -> Result<(), String> {
        self.send(machine_of(machine), ClientMsg::Query(Query::GitHubAccounts { tag }))
    }

    /// Ask a machine's daemon (this computer's when none is named) for the repositories its GitHub
    /// account can clone: `owner`'s, or its own when none is named, narrowed by `search`. The
    /// daemon judges both; only what could not be a request is refused here. The answer comes back
    /// as a `github-repos` event carrying `tag`.
    pub fn github_repos(&self, machine: Option<u16>, owner: Option<&str>, search: Option<&str>, tag: u64) -> Result<(), String> {
        let word = |text: Option<&str>| -> Result<Option<String>, String> {
            match text.map(str::trim).filter(|text| !text.is_empty()) {
                Some(text) if text.len() > MOST_GITHUB_WORD_BYTES || text.chars().any(char::is_control) => {
                    Err("That owner or search cannot be sent".to_string())
                }
                text => Ok(text.map(str::to_owned)),
            }
        };
        let (owner, search) = (word(owner)?, word(search)?);
        self.send(machine_of(machine), ClientMsg::Query(Query::GitHubRepos { owner, search, tag }))
    }


    /// Ask a machine's daemon (this computer's when none is named) whose repositories it can list.
    /// The answer comes back as a `github-owners` event carrying `tag`.
    pub fn github_owners(&self, machine: Option<u16>, tag: u64) -> Result<(), String> {
        self.send(machine_of(machine), ClientMsg::Query(Query::GitHubOwners { tag }))
    }

    /// Ask this computer's daemon for the shared settings. The answer comes back as a
    /// `shared-settings` event, the same one a change anywhere raises.
    pub fn shared_settings(&self) -> Result<(), String> {
        self.send(MachineId::LOCAL, ClientMsg::Query(Query::Settings))
    }

    /// Ask this computer's daemon to change one shared setting. The daemon checks the value and
    /// tells every client; this window learns of it from the `shared-settings` event.
    /// A key newer than the oldest daemon in the window is refused here: the line does not wait
    /// for an answer, and an older daemon would pass over it in silence (`set_newer_shared_setting`).
    pub fn set_shared_setting(&self, key: SettingKey, value: SettingValue) -> Result<(), String> {
        let message = ClientMsg::Command(Command::SetSetting { key, value });
        if message.introduced_in() > COMPATIBLE_SINCE {
            return Err("That setting is changed with set_newer_shared_setting".to_string());
        }
        self.send(MachineId::LOCAL, message)
    }

    /// Ask the daemon of `term`'s machine (this computer when none is named) to do `command`.
    /// The machine's line takes it without waiting; its answer is taken, if it comes, by the hub.
    /// Refused, naming the machine, when the machine has no line.
    pub fn command(
        &self,
        machine: Option<u16>,
        term: u32,
        command: PaneCommand,
    ) -> Result<(), String> {
        self.send(machine_of(machine), routing::message(term, command))
    }
}

/// Why a machine took nothing: it is down, or it is not one of ours.
fn refusal(handle: &HubHandle, machine: MachineId) -> String {
    if machine == MachineId::LOCAL {
        return NOT_CONNECTED.to_string();
    }
    match handle.name_of(machine) {
        Some(name) => not_connected_words(&name, handle.last_said(machine).as_ref()),
        None => format!(
            "Machine {} is not one of this computer's machines",
            machine.0
        ),
    }
}

/// Why `name` took nothing, from what its state last said: the sentence a person acts on when
/// there is one, else what is happening to its line. A state that still says connected means its
/// line ended a moment ago and the next state is on its way.
fn not_connected_words(name: &str, said: Option<&StateWords>) -> String {
    let Some(said) = said else {
        return format!("{name} is not connected");
    };
    if let Some(why) = &said.why {
        return format!("{name} is not connected. {why}");
    }
    match (said.kind, said.attempt) {
        ("connected", _) => format!("{name}'s line just dropped; it is being made again"),
        ("reconnecting", Some(attempt)) => format!("{name} is not connected; reconnecting (try {attempt})"),
        ("connecting" | "reconnecting", _) => format!("{name} is not connected; still connecting"),
        (kind, _) => format!("{name} is not connected ({kind})"),
    }
}

/// Each frame: the machine as 2 big-endian bytes, the pane as 4, the sequence number as 8, one
/// byte that is 1 for a replay, then the output. The view decodes it in
/// `apps/gui/src/api/terminalStream.ts`.
#[tauri::command]
pub fn watch_terminal_output(
    output: tauri::State<'_, TerminalOutput>,
    on_chunk: Channel<Response>,
) {
    if let Ok(mut channel) = output.0.lock() {
        *channel = Some(on_chunk);
    }
}

/// The folders inside `path` on a machine (this computer when `machine` is left out). Nothing is
/// returned here: the answer arrives as a `folder-listing` event with the same `tag`.
#[tauri::command]
pub fn list_folders(
    wire: tauri::State<'_, Wire>,
    machine: Option<u16>,
    path: String,
    tag: u64,
) -> Result<(), String> {
    wire.list_folders(machine, &path, tag)
}

/// Makes the folder `name` directly inside `parent` on a machine (this computer when `machine` is left out). Nothing
/// is returned here: the answer arrives as a `folder-created` event with the same `tag`.
#[tauri::command]
pub fn create_folder(
    wire: tauri::State<'_, Wire>,
    machine: Option<u16>,
    parent: String,
    name: String,
    tag: u64,
) -> Result<(), String> {
    wire.create_folder(machine, &parent, &name, tag)
}

/// Asks another machine for its whole list; it arrives as `machine-sessions-changed`.
#[tauri::command]
pub fn ask_machine_list(wire: tauri::State<'_, Wire>, machine: u16) -> Result<(), String> {
    wire.ask_machine_list(machine)
}

/// Clones the repository at `address` into a new folder inside `parent` on a machine (this
/// computer when `machine` is left out). Nothing is returned here: how it ended arrives as a
/// `repository-cloned` event with the same `tag`.
#[tauri::command]
pub fn clone_repository(
    wire: tauri::State<'_, Wire>,
    machine: Option<u16>,
    address: String,
    parent: String,
    tag: u64,
) -> Result<(), String> {
    wire.clone_repository(machine, &address, &parent, tag)
}

/// Stops the clone started with `tag` on a machine (this computer when `machine` is left out); its
/// `repository-cloned` event then says it was cancelled. This computer's service may be older than
/// the app and never read the request, so it is refused in words there instead. Another machine's
/// line is only used when its service is this app's version.
#[tauri::command]
pub async fn cancel_clone(wire: tauri::State<'_, Wire>, machine: Option<u16>, tag: u64) -> Result<(), String> {
    if !routing::is_remote(machine) {
        maitty_desktop_client::refuse_unless_running_daemon_reads(&ClientMsg::Command(Command::CancelClone { tag }))
            .await
            .map_err(|error| format!("{error:#}"))?;
    }
    wire.cancel_clone(machine, tag)
}

/// Lists a folder's branches on a machine (this computer when `machine` is left out), or switches, makes or checks out
/// one. The answer arrives as a `folder-git` event with the same `tag`.
#[tauri::command]
pub fn folder_git(
    wire: tauri::State<'_, Wire>,
    machine: Option<u16>,
    folder: String,
    request: maitty_shared::protocol::FolderGitRequest,
    tag: u64,
) -> Result<(), String> {
    wire.folder_git(machine, &folder, request, tag)
}

/// Starts, stops or reads an agent's sign-in on this computer. The answer arrives as an `agent-sign-in` event
/// with the same `tag`.
#[tauri::command]
pub fn agent_sign_in(wire: tauri::State<'_, Wire>, agent: SignInAgent, request: SignInRequest, tag: u64) -> Result<(), String> {
    wire.agent_sign_in(agent, request, tag)
}

/// Asks a machine (this computer when `machine` is left out) who is signed in to GitHub there. The
/// answer arrives as a `github-accounts` event with the same `tag`.
#[tauri::command]
pub fn github_accounts(wire: tauri::State<'_, Wire>, machine: Option<u16>, tag: u64) -> Result<(), String> {
    wire.github_accounts(machine, tag)
}

/// Asks a machine (this computer when `machine` is left out) for the repositories its GitHub account
/// can clone. The answer arrives as a `github-repos` event with the same `tag`.
#[tauri::command]
pub fn github_repos(
    wire: tauri::State<'_, Wire>,
    machine: Option<u16>,
    owner: Option<String>,
    search: Option<String>,
    tag: u64,
) -> Result<(), String> {
    wire.github_repos(machine, owner.as_deref(), search.as_deref(), tag)
}

/// Asks a machine (this computer when `machine` is left out) whose repositories it can list. The
/// answer arrives as a `github-owners` event with the same `tag`.
#[tauri::command]
pub fn github_owners(wire: tauri::State<'_, Wire>, machine: Option<u16>, tag: u64) -> Result<(), String> {
    wire.github_owners(machine, tag)
}


/// Asks the daemon for the shared settings; the answer arrives as a `shared-settings` event.
#[tauri::command]
pub fn get_shared_settings(wire: tauri::State<'_, Wire>) -> Result<(), String> {
    wire.shared_settings()
}

/// Changes one shared setting. `key` is the setting's name in config.toml terms (`default_agent`,
/// `new_session_view`, `sidebar_side`, `theme_dark`, `theme_light`, `appearance`, `spinner`,
/// `start_dir`, `reduce_motion`) and `value` the kind it takes; anything else is
/// refused here, and the daemon checks the value again.
#[tauri::command]
pub fn set_shared_setting(
    wire: tauri::State<'_, Wire>,
    key: String,
    value: serde_json::Value,
) -> Result<(), String> {
    let (key, value) = setting_from_wire(&key, value)?;
    wire.set_shared_setting(key, value)
}

/// Changes a shared setting on this computer's daemon, which may be older than this app and not know the key
/// (`helpers`, `helpers_at_once`). The running daemon's version is read first: one too old is refused in words, since
/// it would pass over the request without answering. The new value arrives as a `shared-settings` event like any
/// change.
#[tauri::command]
pub async fn set_newer_shared_setting(key: String, value: serde_json::Value) -> Result<(), String> {
    let (key, value) = setting_from_wire(&key, value)?;
    maitty_desktop_client::set_newer_shared_setting(key, value)
        .await
        .map_err(|error| format!("{error:#}"))
}

/// The typed setting a name and a JSON value stand for.
pub(crate) fn setting_from_wire(
    key: &str,
    value: serde_json::Value,
) -> Result<(SettingKey, SettingValue), String> {
    fn text(value: serde_json::Value) -> Result<String, String> {
        match value {
            serde_json::Value::String(text) => Ok(text),
            _ => Err("This setting takes text".to_string()),
        }
    }
    fn word<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, String> {
        serde_json::from_value(value).map_err(|_| "That is not one of this setting's values".to_string())
    }
    Ok(match key {
        "default_agent" => (SettingKey::DefaultAgent, SettingValue::Text(text(value)?)),
        "theme_dark" => (SettingKey::ThemeDark, SettingValue::Text(text(value)?)),
        "theme_light" => (SettingKey::ThemeLight, SettingValue::Text(text(value)?)),
        "start_dir" => (SettingKey::StartDir, SettingValue::Text(text(value)?)),
        "new_session_view" => (
            SettingKey::NewSessionView,
            SettingValue::NewSessionView(word::<NewSessionView>(value)?),
        ),
        "sidebar_side" => (
            SettingKey::SidebarSide,
            SettingValue::SidebarSide(word::<SidebarSide>(value)?),
        ),
        "appearance" => (
            SettingKey::Appearance,
            SettingValue::Appearance(word::<Appearance>(value)?),
        ),
        "update_machines" => match value {
            serde_json::Value::Bool(on) => (SettingKey::UpdateMachines, SettingValue::Bool(on)),
            _ => return Err("This setting takes true or false".to_string()),
        },
        "reduce_motion" => match value {
            serde_json::Value::Bool(on) => (SettingKey::ReduceMotion, SettingValue::Bool(on)),
            _ => return Err("This setting takes true or false".to_string()),
        },
        "spinner" => (SettingKey::Spinner, SettingValue::List(word::<Vec<String>>(value)?)),
        "bypass_off" => (SettingKey::BypassOff, SettingValue::List(word::<Vec<String>>(value)?)),
        // Both travel as the word config.toml holds; the daemon checks it against what Settings offers.
        "sound_needs" => (SettingKey::SoundNeeds, SettingValue::Text(text(value)?)),
        "sound_done" => (SettingKey::SoundDone, SettingValue::Text(text(value)?)),
        "sound_volume" => (SettingKey::SoundVolume, SettingValue::Text(text(value)?)),
        "worktree_per_agent" => match value {
            serde_json::Value::Bool(on) => (SettingKey::WorktreePerAgent, SettingValue::Bool(on)),
            _ => return Err("This setting takes true or false".to_string()),
        },
        "worktree_from_default" => match value {
            serde_json::Value::Bool(on) => (SettingKey::WorktreeFromDefault, SettingValue::Bool(on)),
            _ => return Err("This setting takes true or false".to_string()),
        },
        "helpers" => (SettingKey::Helpers, SettingValue::Text(text(value)?)),
        "helpers_at_once" => match value.as_u64() {
            Some(limit) => (SettingKey::HelpersAtOnce, SettingValue::Text(limit.to_string())),
            None => return Err("This setting takes a whole number".to_string()),
        },
        _ => return Err("That is not a shared setting".to_string()),
    })
}

/// `machine` is left out for this computer's own panes.
///
/// Not `async` on purpose: Tauri runs a plain command on the main thread, one request at a time in
/// the order they arrive, so keys the window sends without waiting for each reply still reach the
/// pane in the order they were typed. An `async` command runs on any worker and could swap two.
/// The body only queues the bytes (`Wire::command` does not wait), so the main thread is not held.
#[tauri::command]
pub fn terminal_input(
    wire: tauri::State<'_, Wire>,
    machine: Option<u16>,
    term: u32,
    data: Vec<u8>,
) -> Result<(), String> {
    let largest = maitty_desktop_client::MAX_TERMINAL_INPUT_BYTES;
    if data.is_empty() || data.len() > largest {
        return Err(format!(
            "Terminal input must contain between 1 and {largest} bytes"
        ));
    }
    wire.command(machine, term, PaneCommand::Input(data))
}

/// What a view needs to open on a pane: the sequence number it ends at (`SEQ_BYTES`, big-endian),
/// then everything shown so far. Empty when the pane has no history yet: its daemon has then been
/// asked for its replay over the stream, and it arrives as the next frame for that pane. An error
/// when the stream is down, so the view asks the daemon itself. Raw bytes, because as JSON a
/// megabyte of output is several of text to parse.
#[tauri::command]
pub async fn terminal_history(
    streams: tauri::State<'_, StreamState>,
    wire: tauri::State<'_, Wire>,
    machine: Option<u16>,
    term: u32,
) -> Result<Response, String> {
    let machine = machine_of(machine);
    let body = streams
        .0
        .lock()
        .map_err(|_| "The terminal history is unavailable".to_string())?
        .history(machine, term);
    if let Some(body) = body {
        return Ok(Response::new(body));
    }
    wire.command(Some(machine.0), term, PaneCommand::WantReplay)?;
    Ok(Response::new(Vec::new()))
}

/// Read every machine's line for as long as the app runs, reconnecting when one drops.
pub fn start(app: AppHandle, defs: Vec<MachineDef>) {
    tauri::async_runtime::spawn(async move {
        let local: LocalDial = {
            let app = app.clone();
            Arc::new(move || {
                let executable = super::daemon_executable(&app);
                Box::pin(async move {
                    maitty_desktop_client::open_terminal_line(
                        executable.map_err(anyhow::Error::msg)?,
                    )
                    .await
                })
            })
        };
        let mut hub = Hub::start(
            &defs,
            maitty_machines::SSH_PROGRAM,
            MachineIds::file_in(&maitty_desktop_client::data_dir()),
            Timing::DEFAULT,
            Some(local),
        );
        let handle = hub.handle();
        let _ = app.state::<Wire>().0.set(handle.clone());
        loop {
            let due = app
                .state::<StreamState>()
                .0
                .lock()
                .ok()
                .and_then(|streams| streams.due());
            let update = match due {
                None => hub.next().await,
                Some(at) => {
                    // Waiting for the next update is safe to cut short: the hub keeps what it took.
                    match tokio::time::timeout_at(tokio::time::Instant::from_std(at), hub.next())
                        .await
                    {
                        Ok(update) => update,
                        Err(_elapsed) => {
                            let now = Instant::now();
                            let done = streams(&app, |streams| flush(streams, &handle, now));
                            perform(&app, done.unwrap_or_default());
                            continue;
                        }
                    }
                }
            };
            apply(&app, &handle, update);
        }
    });
}

fn streams<T>(app: &AppHandle, f: impl FnOnce(&mut Streams) -> T) -> Option<T> {
    app.state::<StreamState>()
        .0
        .lock()
        .ok()
        .map(|mut s| f(&mut s))
}

/// What the window is to be given because of one thing the hub reported.
pub enum Reaction {
    /// A machine's connection changed state.
    State(MachineState),
    /// A frame of output for the window's channel.
    Frame(Vec<u8>),
    /// What another machine said went wrong with a request.
    Error { machine: MachineId, text: String },
    /// What another machine, opted in to notices, wants shown.
    Notice { machine: MachineId, text: String },
    /// Text an opted-in machine asks to be copied.
    Clipboard { machine: MachineId, text: String },
    /// A daemon decided a pane needs a person, and told this window.
    Attention {
        machine: MachineId,
        term: TermId,
        status: Status,
    },
    /// A machine was taken out of the list.
    /// `lines` names the request lines kept for it, closed with it.
    Removed { machine: MachineId, lines: maitty_desktop_client::RemoteKey },
    /// The shared settings of this computer's daemon.
    Settings(SharedSettings),
    /// A conversation of this computer's daemon changed.
    ConversationChanged { conversation: u64, generation: u64 },
    /// A machine's answer about a folder, for the window that asked.
    Folders {
        machine: MachineId,
        tag: u64,
        listing: FolderListing,
    },
    /// How a machine's making of a folder ended, for the window that asked.
    FolderCreated {
        machine: MachineId,
        tag: u64,
        outcome: maitty_shared::protocol::FolderCreated,
    },
    /// How a machine's clone ended, for the window that asked.
    Cloned {
        machine: MachineId,
        tag: u64,
        outcome: Result<String, String>,
    },
    /// How far a machine's clone has got, for the window that asked.
    CloneProgress {
        machine: MachineId,
        tag: u64,
        phase: maitty_shared::protocol::ClonePhase,
        percent: u8,
    },
    /// What a machine found or did in a folder's branches, for the window that asked.
    FolderGit {
        machine: MachineId,
        tag: u64,
        outcome: Result<maitty_shared::protocol::FolderGitAnswer, String>,
    },
    /// Where this computer's agent sign-in stands, for the window that asked.
    AgentSignIn {
        tag: u64,
        agent: SignInAgent,
        state: SignInState,
    },
    /// Who a machine says is signed in to GitHub there, for the window that asked.
    GitHubAccounts {
        machine: MachineId,
        tag: u64,
        report: GitHubReport,
    },
    /// The repositories a machine's GitHub account can clone, for the window that asked.
    GitHubRepos {
        machine: MachineId,
        tag: u64,
        answer: GitHubAnswer<GitHubRepoList>,
    },
    /// Whose repositories a machine can list, for the window that asked.
    GitHubOwners {
        machine: MachineId,
        tag: u64,
        answer: GitHubAnswer<Vec<String>>,
    },
    /// The slash commands and skills an agent takes on a machine, for the window that asked.
    AgentCommands {
        machine: MachineId,
        tag: u64,
        answer: Result<Vec<AgentCommand>, String>,
    },
    /// A machine's whole snapshot, or none when this computer's line ended.
    Sessions {
        machine: MachineId,
        snapshot: Option<Box<Snapshot>>,
    },
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

/// What one update from the hub does: to the history and snapshots held for the window, to the
/// machines (a replay asked for again), and what the window is to be told. No window is involved,
/// so all of it is tested without one.
pub fn react(
    streams: &mut Streams,
    handle: &HubHandle,
    update: Update,
    now: Instant,
) -> Vec<Reaction> {
    let outs = match update {
        Update::State {
            machine,
            name,
            state,
        } => {
            let route = handle.route(machine);
            let mut told = describe(machine, &name, &state, route.as_ref());
            // The state machine has no word for it: a refusal reads as unreachable there.
            if handle.is_refused(machine) {
                told.state = "refused";
            }
            if told.state == "needs-login" {
                // A login the person can do: the same line the add flow opens in a session. A route
                // that cannot make one (a custom transport) leaves the window with the fix text only.
                told.login_command = route.as_ref().and_then(|route| route.first_login_command().ok());
            }
            told.target = route.as_ref().and_then(|route| route.target().map(str::to_owned));
            let opts = handle.opts_of(machine);
            (told.clipboard, told.notices, told.sounds) = (opts.clipboard, opts.notices, opts.sounds);
            told.since = handle.down_since(machine, state.is_connected(), now_ms());
            if state.is_connected() {
                // Typing the machine could not take while it was down, now it can be said.
                told.unsent = Some(handle.take_unsent(machine)).filter(|n| *n > 0);
            }
            handle.note_state(machine, StateWords { kind: told.state, why: told.why.clone(), attempt: told.attempt });
            return vec![Reaction::State(told)];
        }
        Update::Removed { machine } => {
            streams.forget(machine);
            return vec![Reaction::Removed { machine, lines: handle.line_key(machine) }];
        }
        Update::LineUp { machine } => {
            // Panes a view was watching are asked for again; the replay that comes puts each
            // view back in step.
            for term in streams.line_up(machine) {
                // A write that fails here shows up as the line ending.
                let _ = handle.send(Outgoing {
                    machine,
                    msg: ClientMsg::WantReplay { term },
                });
            }
            Vec::new()
        }
        Update::Messages { machine, msgs } => msgs
            .into_iter()
            .flat_map(|msg| streams.on_message(machine, msg, now))
            .collect(),
        Update::LineEnded { machine } => streams.line_ended(machine, now),
    };
    reactions(handle, outs)
}

/// Give the window what has waited long enough.
pub fn flush(streams: &mut Streams, handle: &HubHandle, now: Instant) -> Vec<Reaction> {
    reactions(handle, streams.flush(now))
}

fn reactions(handle: &HubHandle, outs: Vec<Out>) -> Vec<Reaction> {
    outs.into_iter()
        .filter_map(|out| match out {
            Out::Frame(frame) => Some(Reaction::Frame(frame)),
            Out::Error { machine, text } => Some(Reaction::Error { machine, text }),
            Out::Notice { machine, text } => Some(Reaction::Notice { machine, text }),
            Out::Clipboard { machine, text } => Some(Reaction::Clipboard { machine, text }),
            Out::Attention { machine, term, status } => Some(Reaction::Attention { machine, term, status }),
            Out::Settings(settings) => Some(Reaction::Settings(settings)),
            Out::ConversationChanged { conversation, generation } => {
                Some(Reaction::ConversationChanged { conversation, generation })
            }
            Out::Folders { machine, tag, listing } => Some(Reaction::Folders { machine, tag, listing }),
            Out::FolderCreated { machine, tag, outcome } => Some(Reaction::FolderCreated { machine, tag, outcome }),
            Out::Cloned { machine, tag, outcome } => Some(Reaction::Cloned { machine, tag, outcome }),
            Out::CloneProgress { machine, tag, phase, percent } => Some(Reaction::CloneProgress { machine, tag, phase, percent }),
            Out::FolderGit { machine, tag, outcome } => Some(Reaction::FolderGit { machine, tag, outcome }),
            Out::AgentSignIn { tag, agent, state } => Some(Reaction::AgentSignIn { tag, agent, state }),
            Out::GitHubAccounts { machine, tag, report } => Some(Reaction::GitHubAccounts { machine, tag, report }),
            Out::GitHubRepos { machine, tag, answer } => Some(Reaction::GitHubRepos { machine, tag, answer }),
            Out::GitHubOwners { machine, tag, answer } => Some(Reaction::GitHubOwners { machine, tag, answer }),
            Out::AgentCommands { machine, tag, answer } => Some(Reaction::AgentCommands { machine, tag, answer }),
            Out::Sessions { machine, snapshot } => Some(Reaction::Sessions { machine, snapshot }),
            Out::WantReplay { machine, term } => {
                let _ = handle.send(Outgoing {
                    machine,
                    msg: ClientMsg::WantReplay { term },
                });
                None
            }
            Out::WantList { machine } => {
                // A write that fails here shows up as the line ending, and the list comes whole
                // with the next line.
                let _ = handle.ask_list(machine);
                None
            }
        })
        .collect()
}

fn apply(app: &AppHandle, handle: &HubHandle, update: Update) {
    let now = Instant::now();
    let done = streams(app, |streams| react(streams, handle, update, now));
    perform(app, done.unwrap_or_default());
}

#[derive(Clone, Serialize)]
struct AttentionPayload {
    machine: u16,
    term: TermId,
    status: &'static str,
}

#[derive(Clone, Serialize)]
struct ConversationChangedPayload {
    conversation: u64,
    generation: u64,
}

#[derive(Clone, Serialize)]
struct MachineError {
    machine: u16,
    text: String,
}

#[derive(Clone, Serialize)]
struct FolderAnswer {
    machine: u16,
    tag: u64,
    listing: FolderListing,
}

#[derive(Clone, Serialize)]
struct CreatedAnswer {
    machine: u16,
    tag: u64,
    outcome: maitty_shared::protocol::FolderCreated,
}

/// One of `folder` and `refused` is set: where the clone is, or why there is none.
/// How far a clone has got as the window reads it: `phase` is `counting`, `compressing`, `receiving`, `resolving` or
/// `checking-out`; `percent` is of that phase.
#[derive(Clone, Serialize)]
struct CloneProgressAnswer {
    machine: u16,
    tag: u64,
    phase: maitty_shared::protocol::ClonePhase,
    percent: u8,
}

/// What a folder's branches request did as the window reads it: `state` is `branches`, `not-a-repo`, `switched` or
/// `failed`; `listing` is set for `branches`, `branch` for `switched` and `why` for `failed`.
#[derive(Clone, Serialize, Debug, PartialEq)]
struct FolderGitOut {
    machine: u16,
    tag: u64,
    state: &'static str,
    why: Option<String>,
    listing: Option<maitty_shared::protocol::FolderBranches>,
    branch: Option<String>,
}

fn folder_git_out(machine: MachineId, tag: u64, outcome: Result<maitty_shared::protocol::FolderGitAnswer, String>) -> FolderGitOut {
    use maitty_shared::protocol::FolderGitAnswer;
    let (state, why, listing, branch) = match outcome {
        Ok(FolderGitAnswer::Branches(listing)) => ("branches", None, Some(listing), None),
        Ok(FolderGitAnswer::NotARepo) => ("not-a-repo", None, None, None),
        Ok(FolderGitAnswer::Switched { branch }) => ("switched", None, None, Some(branch)),
        Err(why) => ("failed", Some(why), None, None),
    };
    FolderGitOut { machine: machine.0, tag, state, why, listing, branch }
}

#[derive(Clone, Serialize)]
struct CloneAnswer {
    machine: u16,
    tag: u64,
    folder: Option<String>,
    refused: Option<String>,
}

/// An agent's sign-in as the window reads it. `state` is `idle`, `waiting`, `signed-in` or `failed`; `link` and
/// `code` are set only for `waiting` (and only once the agent printed them), `failure` only for `failed`.
#[derive(Clone, Serialize, Debug, PartialEq)]
struct AgentSignInAnswer {
    machine: u16,
    tag: u64,
    agent: SignInAgent,
    state: &'static str,
    link: Option<String>,
    code: Option<String>,
    failure: Option<&'static str>,
}

fn agent_sign_in_answer(tag: u64, agent: SignInAgent, state: SignInState) -> AgentSignInAnswer {
    let (state, link, code, failure) = match state {
        SignInState::Idle => ("idle", None, None, None),
        SignInState::Waiting { link, code } => ("waiting", link, code, None),
        SignInState::SignedIn => ("signed-in", None, None, None),
        SignInState::Failed(why) => (
            "failed",
            None,
            None,
            Some(match why {
                SignInFailure::NotInstalled => "not-installed",
                SignInFailure::Unsupported => "unsupported",
                SignInFailure::CouldNotStart => "could-not-start",
                SignInFailure::TimedOut => "timed-out",
                SignInFailure::Ended => "ended",
            }),
        ),
    };
    AgentSignInAnswer { machine: MachineId::LOCAL.0, tag, agent, state, link, code, failure }
}

#[derive(Clone, Serialize)]
struct GitHubAccountsAnswer {
    machine: u16,
    tag: u64,
    report: GitHubReport,
}

/// A GitHub list as the window reads it: `state` is `listed`, `not-installed`, `not-signed-in` or
/// `failed`; `why` is set for `failed` and `listed` for `listed`.
#[derive(Clone, Serialize, Debug, PartialEq)]
struct GitHubListAnswer<T> {
    machine: u16,
    tag: u64,
    state: &'static str,
    why: Option<String>,
    listed: Option<T>,
}

/// An answer to a tagged question as the window reads it: the machine, the question's tag and what came back.
#[derive(Clone, Serialize, Debug, PartialEq)]
struct TaggedAnswer<T> {
    machine: u16,
    tag: u64,
    answer: T,
}

fn github_list_answer<T>(machine: MachineId, tag: u64, answer: GitHubAnswer<T>) -> GitHubListAnswer<T> {
    let (state, why, listed) = match answer {
        GitHubAnswer::Listed(listed) => ("listed", None, Some(listed)),
        GitHubAnswer::NotInstalled => ("not-installed", None, None),
        GitHubAnswer::NotSignedIn => ("not-signed-in", None, None),
        GitHubAnswer::Failed(why) => ("failed", Some(why), None),
    };
    GitHubListAnswer {
        machine: machine.0,
        tag,
        state,
        why,
        listed,
    }
}

#[derive(Clone, Serialize)]
struct MachineSessions {
    machine: u16,
    snapshot: Option<Box<Snapshot>>,
}

fn perform(app: &AppHandle, reactions: Vec<Reaction>) {
    for reaction in reactions {
        match reaction {
            Reaction::State(told) => {
                if let Ok(mut states) = app.state::<MachineStates>().0.lock() {
                    states.insert(told.machine, told.clone());
                }
                let _ = app.emit(MACHINE_STATE_EVENT, told);
            }
            Reaction::Notice { machine, text } => {
                let _ = app.emit(
                    MACHINE_NOTICE_EVENT,
                    MachineError {
                        machine: machine.0,
                        text,
                    },
                );
            }
            Reaction::Attention { machine, term, status } => {
                let status = match status {
                    Status::Blocked => "blocked",
                    Status::Done => "done",
                    _ => continue,
                };
                let _ = app.emit(
                    SESSION_ATTENTION_EVENT,
                    AttentionPayload {
                        machine: machine.0,
                        term,
                        status,
                    },
                );
            }
            Reaction::Clipboard { machine, text } => {
                let _ = app.emit(
                    MACHINE_CLIPBOARD_EVENT,
                    MachineError {
                        machine: machine.0,
                        text,
                    },
                );
            }
            Reaction::Settings(settings) => {
                let _ = app.emit(SHARED_SETTINGS_EVENT, settings);
            }
            Reaction::ConversationChanged { conversation, generation } => {
                let _ = app.emit(
                    CONVERSATION_CHANGED_EVENT,
                    ConversationChangedPayload {
                        conversation,
                        generation,
                    },
                );
            }
            Reaction::Folders { machine, tag, listing } => {
                let _ = app.emit(
                    FOLDER_LISTING_EVENT,
                    FolderAnswer {
                        machine: machine.0,
                        tag,
                        listing,
                    },
                );
            }
            Reaction::FolderCreated { machine, tag, outcome } => {
                let _ = app.emit(FOLDER_CREATED_EVENT, CreatedAnswer { machine: machine.0, tag, outcome });
            }
            Reaction::Cloned { machine, tag, outcome } => {
                let (folder, refused) = match outcome {
                    Ok(folder) => (Some(folder), None),
                    Err(why) => (None, Some(why)),
                };
                let _ = app.emit(
                    REPOSITORY_CLONED_EVENT,
                    CloneAnswer {
                        machine: machine.0,
                        tag,
                        folder,
                        refused,
                    },
                );
            }
            Reaction::CloneProgress { machine, tag, phase, percent } => {
                let _ = app.emit(CLONE_PROGRESS_EVENT, CloneProgressAnswer { machine: machine.0, tag, phase, percent });
            }
            Reaction::FolderGit { machine, tag, outcome } => {
                let _ = app.emit(FOLDER_GIT_EVENT, folder_git_out(machine, tag, outcome));
            }
            Reaction::AgentSignIn { tag, agent, state } => {
                let _ = app.emit(AGENT_SIGN_IN_EVENT, agent_sign_in_answer(tag, agent, state));
            }
            Reaction::GitHubAccounts { machine, tag, report } => {
                let _ = app.emit(
                    GITHUB_ACCOUNTS_EVENT,
                    GitHubAccountsAnswer {
                        machine: machine.0,
                        tag,
                        report,
                    },
                );
            }
            Reaction::GitHubRepos { machine, tag, answer } => {
                let _ = app.emit(GITHUB_REPOS_EVENT, github_list_answer(machine, tag, answer));
            }
            Reaction::GitHubOwners { machine, tag, answer } => {
                let _ = app.emit(GITHUB_OWNERS_EVENT, github_list_answer(machine, tag, answer));
            }
            Reaction::AgentCommands { machine, tag, answer } => {
                let _ = app.emit(AGENT_COMMANDS_EVENT, TaggedAnswer { machine: machine.0, tag, answer });
            }
            Reaction::Removed { machine, lines } => {
                maitty_desktop_client::forget_remote(lines);
                if let Ok(mut states) = app.state::<MachineStates>().0.lock() {
                    states.remove(&machine.0);
                }
                let _ = app.emit(MACHINE_REMOVED_EVENT, machine.0);
            }
            Reaction::Error { machine, text } => {
                let _ = app.emit(
                    MACHINE_ERROR_EVENT,
                    MachineError {
                        machine: machine.0,
                        text,
                    },
                );
            }
            Reaction::Frame(frame) => {
                // The window's own socket first: the channel waits for the host's main loop and
                // the web view's next event, which is what held a pane a step behind (ticket 35).
                let frame = match app.state::<crate::output_socket::OutputSocket>().send(frame) {
                    Ok(()) => {
                        crate::performance::count_terminal_frame_sent();
                        continue;
                    }
                    Err(frame) => frame,
                };
                let channel = app
                    .state::<TerminalOutput>()
                    .0
                    .lock()
                    .ok()
                    .and_then(|channel| channel.clone());
                // A window that has not asked yet, or is gone, has nothing to show; the next one
                // opens from the history.
                if let Some(channel) = channel {
                    let _ = channel.send(Response::new(frame));
                    crate::performance::count_terminal_frame_sent();
                }
            }
            Reaction::Sessions { machine, snapshot } if machine == MachineId::LOCAL => {
                let _ = app.emit(SESSIONS_EVENT, snapshot);
            }
            Reaction::Sessions { machine, snapshot } => {
                let _ = app.emit(
                    MACHINE_SESSIONS_EVENT,
                    MachineSessions {
                        machine: machine.0,
                        snapshot,
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maitty_shared::protocol::ServerMsg;
    use maitty_shared::settings_view::WindowStyle;

    #[test]
    fn a_machine_that_takes_nothing_says_why_from_its_last_state() {
        let said = |kind, why: Option<&str>, attempt| StateWords { kind, why: why.map(str::to_owned), attempt };
        assert_eq!(not_connected_words("kingdom", None), "kingdom is not connected");
        assert_eq!(
            not_connected_words("kingdom", Some(&said("unreachable", Some("kingdom does not answer on port 22."), None))),
            "kingdom is not connected. kingdom does not answer on port 22."
        );
        assert_eq!(
            not_connected_words("kingdom", Some(&said("reconnecting", None, Some(3)))),
            "kingdom is not connected; reconnecting (try 3)"
        );
        assert_eq!(
            not_connected_words("kingdom", Some(&said("connected", None, None))),
            "kingdom's line just dropped; it is being made again"
        );
    }

    #[test]
    fn a_github_list_reaches_the_window_as_one_of_four_named_states() {
        let said = |answer: GitHubAnswer<Vec<String>>| serde_json::to_value(github_list_answer(MachineId(3), 9, answer)).unwrap();
        assert_eq!(
            said(GitHubAnswer::Listed(vec!["me".into()])),
            serde_json::json!({"machine": 3, "tag": 9, "state": "listed", "why": null, "listed": ["me"]})
        );
        assert_eq!(said(GitHubAnswer::NotInstalled)["state"], "not-installed");
        assert_eq!(said(GitHubAnswer::NotSignedIn)["state"], "not-signed-in");
        let failed = said(GitHubAnswer::Failed("rate limited".into()));
        assert_eq!((failed["state"].as_str(), failed["why"].as_str()), (Some("failed"), Some("rate limited")));
    }

    #[test]
    fn an_agent_sign_in_reaches_the_window_as_one_flat_answer_and_asks_by_name() {
        let said = |state| serde_json::to_value(agent_sign_in_answer(5, SignInAgent::Codex, state)).unwrap();
        assert_eq!(
            said(SignInState::Waiting { link: Some("https://auth.example/d".into()), code: Some("AB-12".into()) }),
            serde_json::json!({"machine": 0, "tag": 5, "agent": "codex", "state": "waiting", "link": "https://auth.example/d", "code": "AB-12", "failure": null})
        );
        assert_eq!(said(SignInState::SignedIn)["state"], "signed-in");
        assert_eq!(said(SignInState::Failed(SignInFailure::TimedOut))["failure"], "timed-out");
        let (agent, request): (SignInAgent, SignInRequest) = (serde_json::from_value("claude".into()).unwrap(), serde_json::from_value("cancel".into()).unwrap());
        assert_eq!((agent, request), (SignInAgent::Claude, SignInRequest::Cancel));
        assert!(serde_json::from_value::<SignInAgent>("rm".into()).is_err());
    }

    #[test]
    fn github_is_asked_for_by_name_and_signed_out_by_request() {
        let (agent, request): (SignInAgent, SignInRequest) = (serde_json::from_value("github".into()).unwrap(), serde_json::from_value("sign-out".into()).unwrap());
        assert_eq!((agent, request), (SignInAgent::Github, SignInRequest::SignOut));
        let said = serde_json::to_value(agent_sign_in_answer(1, SignInAgent::Github, SignInState::Waiting { link: Some("https://github.com/login/device".into()), code: Some("1A2B-3C4D".into()) })).unwrap();
        assert_eq!((said["agent"].as_str(), said["code"].as_str()), (Some("github"), Some("1A2B-3C4D")));
    }

    #[test]
    fn a_folders_branches_reach_the_window_as_one_flat_answer_in_one_of_four_states() {
        use maitty_shared::protocol::{FolderBranch, FolderBranches, FolderGitAnswer, FolderGitRequest};
        let said = |outcome| serde_json::to_value(folder_git_out(MachineId(2), 4, outcome)).unwrap();
        let listing = FolderBranches { current: Some("main".into()), branches: vec![FolderBranch { name: "origin/x".into(), current: false, when: Some(9), remote: true }], worktrees: Vec::new() };
        let branches = said(Ok(FolderGitAnswer::Branches(listing)));
        assert_eq!((branches["state"].as_str(), branches["listing"]["branches"][0]["remote"].as_bool()), (Some("branches"), Some(true)));
        assert_eq!(said(Ok(FolderGitAnswer::NotARepo))["state"], "not-a-repo");
        assert_eq!(said(Ok(FolderGitAnswer::Switched { branch: "x".into() }))["branch"], "x");
        let failed = said(Err("a branch named 'x' already exists".into()));
        assert_eq!((failed["state"].as_str(), failed["why"].as_str()), (Some("failed"), Some("a branch named 'x' already exists")));
        let asked: FolderGitRequest = serde_json::from_value(serde_json::json!({"CheckoutRemote": {"remote_branch": "origin/x"}})).unwrap();
        assert_eq!(asked, FolderGitRequest::CheckoutRemote { remote_branch: "origin/x".into() });
        assert_eq!(serde_json::from_value::<FolderGitRequest>("Branches".into()).unwrap(), FolderGitRequest::Branches);
    }

    fn state(machine: u16, name: &str, kind: &'static str) -> MachineState {
        MachineState {
            machine,
            name: name.into(),
            state: kind,
            why: None,
            failure: None,
            fix_command: None,
            said: None,
            login_command: None,
            target: None,
            attempt: None,
            unsent: None,
            since: None,
            clipboard: false,
            notices: false,
            sounds: false,
        }
    }

    #[test]
    fn a_grant_is_written_to_the_entry_and_a_missing_entry_says_so() {
        let dir = std::env::temp_dir().join(format!("maitty-gui-grant-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.local.toml");
        std::fs::write(&file, "[[machines]]\nname = 'box'\ntarget = 'box'\n").unwrap();
        write_grant(&file, "BOX", Grant::Notices, true).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("notices = true"));
        let missing = write_grant(&file, "ghost", Grant::Notices, true).unwrap_err();
        assert!(missing.contains("not in config.local.toml"), "{missing}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn removing_an_entry_takes_only_that_machine_out_of_the_file() {
        let dir = std::env::temp_dir().join(format!("maitty-gui-remove-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.local.toml");
        std::fs::write(
            &file,
            "[[machines]]\nname = 'box'\ntarget = 'box'\n\n# mine\n[[machines]]\nname = 'build'\ntarget = 'build'\n",
        )
        .unwrap();
        remove_entry(&file, "BOX").unwrap();
        let left = std::fs::read_to_string(&file).unwrap();
        assert!(left.contains("# mine") && left.contains("build") && !left.contains("'box'"), "{left}");
        let again = remove_entry(&file, "box").unwrap_err();
        assert!(again.contains("not in config.local.toml"), "{again}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_window_that_starts_late_is_told_each_machine_and_the_snapshot_it_last_gave() {
        let states = MachineStates::default();
        {
            let mut held = states.0.lock().unwrap();
            held.insert(0, state(0, "local", "connected"));
            held.insert(1, state(1, "box", "connected"));
            held.insert(2, state(2, "build", "needs-login"));
        }
        let mut streams = Streams::default();
        let now = Instant::now();
        streams.on_message(MachineId(1), ServerMsg::State(Snapshot::default()), now);

        let told = overview(&states, &streams);
        assert_eq!(
            told.iter()
                .map(|m| m.state.name.as_str())
                .collect::<Vec<_>>(),
            ["box", "build"],
            "this computer is not among them"
        );
        assert!(told[0].snapshot.is_some());
        assert!(
            told[1].snapshot.is_none(),
            "a machine never heard from has none"
        );
        let json = serde_json::to_value(&told[0]).unwrap();
        assert_eq!(json["machine"], 1);
        assert_eq!(json["state"], "connected");
        assert!(json.get("snapshot").is_some());
    }

    #[test]
    fn a_shared_setting_is_typed_by_its_name_and_a_wrong_kind_is_refused() {
        use serde_json::json;
        assert_eq!(
            setting_from_wire("sidebar_side", json!("right")).unwrap(),
            (SettingKey::SidebarSide, SettingValue::SidebarSide(SidebarSide::Right))
        );
        assert_eq!(
            setting_from_wire("reduce_motion", json!(true)).unwrap(),
            (SettingKey::ReduceMotion, SettingValue::Bool(true))
        );
        assert_eq!(
            setting_from_wire("start_dir", json!("/srv")).unwrap(),
            (SettingKey::StartDir, SettingValue::Text("/srv".to_string()))
        );
        assert_eq!(
            setting_from_wire("spinner", json!(["a", "b"])).unwrap(),
            (SettingKey::Spinner, SettingValue::List(vec!["a".to_string(), "b".to_string()]))
        );
        assert_eq!(
            setting_from_wire("bypass_off", json!(["codex"])).unwrap(),
            (SettingKey::BypassOff, SettingValue::List(vec!["codex".to_string()]))
        );
        assert_eq!(
            setting_from_wire("helpers", json!("never")).unwrap(),
            (SettingKey::Helpers, SettingValue::Text("never".into()))
        );
        assert_eq!(
            setting_from_wire("helpers_at_once", json!(8)).unwrap(),
            (SettingKey::HelpersAtOnce, SettingValue::Text("8".into()))
        );
        assert!(setting_from_wire("helpers_at_once", json!("8")).is_err());
        assert!(setting_from_wire("helpers_at_once", json!(2.5)).is_err());
        assert!(setting_from_wire("sidebar_side", json!("top")).is_err());
        assert!(setting_from_wire("window_style", json!("flat")).is_err(), "the window has one style");
        assert!(setting_from_wire("reduce_motion", json!("yes")).is_err());
        assert!(setting_from_wire("start_dir", json!(3)).is_err());
        assert!(setting_from_wire("machines", json!("x")).is_err(), "only the shared keys are reachable");
    }

    #[test]
    fn only_this_computers_settings_reach_the_window() {
        let settings = SharedSettings {
            default_agent: "claude".to_string(),
            new_session_view: NewSessionView::Chat,
            sidebar_side: SidebarSide::Left,
            theme_dark: "Midnight".to_string(),
            theme_light: "Paper".to_string(),
            appearance: Appearance::Dark,
            spinner: vec![],
            start_dir: String::new(),
            reduce_motion: false,
            window_style: WindowStyle::Flat,
            bypass_off: vec![],
            update_machines: true,
            helpers: maitty_shared::settings_view::HelpersMay::Ask,
            helpers_at_once: 4,
            worktree_per_agent: true,
            worktree_from_default: false,
            sound_needs: "rising".into(),
            sound_done: "soft".into(),
            sound_volume: "normal".into(),
            config_problem: String::new(),
        };
        let mut streams = Streams::default();
        let now = Instant::now();
        let local = streams.on_message(MachineId::LOCAL, ServerMsg::SettingsChanged(settings.clone()), now);
        assert!(matches!(local.as_slice(), [Out::Settings(told)] if *told == settings));
        let answer = streams.on_message(
            MachineId::LOCAL,
            ServerMsg::Reply(maitty_shared::protocol::Reply::Settings(settings.clone())),
            now,
        );
        assert!(matches!(answer.as_slice(), [Out::Settings(_)]));
        let other = streams.on_message(MachineId(1), ServerMsg::SettingsChanged(settings), now);
        assert!(other.is_empty(), "another machine's settings are not shown");
    }

    #[test]
    fn a_changed_conversation_is_told_for_this_computer_only() {
        let changed = || ServerMsg::ConversationChanged {
            id: maitty_shared::conversation::ConversationId(7),
            generation: 2,
        };
        let mut streams = Streams::default();
        let now = Instant::now();
        let local = streams.on_message(MachineId::LOCAL, changed(), now);
        assert!(matches!(
            local.as_slice(),
            [Out::ConversationChanged {
                conversation: 7,
                generation: 2
            }]
        ));
        let other = streams.on_message(MachineId(1), changed(), now);
        assert!(other.is_empty(), "another machine's chats are not read here");
    }
}
