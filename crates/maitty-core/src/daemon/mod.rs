//! The daemon: owns every PTY and the workspace tree, survives clients detaching.
//!
//! All state lives in one event loop (`Daemon::run`). PTY reader threads, the process
//! scanner, background git work and client connections talk to it through a single
//! channel, so there is no locking around the model.

mod agent_commands;
mod agent_sign_in;
mod answering;
mod approvals;
mod branch_agent;
mod check;
pub use check::first_failing_line;
mod check_source;
mod check_stale;
mod claude_transcript;
mod closed_sessions;
mod workspaces;
mod clone;
mod commit;
mod commands;
mod contain;
pub(crate) use contain::children_die_with_us as contain_children;
mod conversation;
mod discard;
mod extensions;
mod failure;
mod folder_git;
mod folders;
mod git;
mod git_identity;
mod git_rule;
mod github;
mod helper_queue;
mod helpers;
pub mod hook_repair;
mod identity;
mod last_lines;
mod leftover_tickets;
mod machine_facts;
mod machine_updates;
mod pane_terminal;
mod permission_ask;
mod persist;
mod pr;
mod pr_list;
#[cfg(unix)]
mod provider_groups;
mod providers;
mod reopen;
mod pull_request;
mod repeats;
mod repo;
mod repo_index;
mod restore;
mod scan;
mod search;
mod secrets;
mod snooze;
mod specialists;
mod status;
mod sync;
mod term;
mod terminal_sends;
mod usage;
mod usage_store;
mod warm;
mod worktree_path;
mod worktrees;

use crate::brand::APP_COMMAND;
use status::*;
use worktrees::*;

use crate::config::{CompiledAgent, Config, same_path};
use crate::ipc;
use crate::layout::Node;
use crate::protocol::*;
use anyhow::Result;
use interprocess::local_socket::traits::tokio::Listener as _;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use term::{SpawnSpec, Term};
use tokio::sync::mpsc;

type ClientId = u64;

/// What a client that fell too far behind is told as it is let go.
const LAGGED_REASON: &str = "This window fell too far behind the service and was let go; it connects again for a fresh copy.";
/// How often the daemon looks at its timers (statuses, saves and git).
const TICK: Duration = Duration::from_millis(250);
const INTEGRATION_STARTUP_GRACE: Duration = Duration::from_secs(3);
/// How often each workspace's git state is read again.
const GIT_POLL_EVERY: Duration = Duration::from_secs(3);
/// How often a changed session is saved to disk.
const SAVE_EVERY: Duration = Duration::from_secs(2);
/// How often panes' processes are read while no client is attached.
const IDLE_SCAN_EVERY: Duration = Duration::from_secs(5);
/// How often panes' new output is saved to disk (what's lost if the server is killed).
const OUTPUT_SAVE_EVERY: Duration = Duration::from_secs(30);
/// A pane's CPU share is passed on when it has moved this many points.
const CPU_STEP: f32 = 5.0;
/// How long a pane started as an agent may take to show that agent's process.
const AGENT_SHOWS_WITHIN: Duration = Duration::from_secs(45);
/// The most follow-ups one agent can have waiting.
const QUEUE_MOST: usize = 20;
/// A helper just started counts as working this long: its agent hasn't reported yet.
const HELPER_SETTLES: Duration = Duration::from_secs(45);
/// How often the app-made worktrees whose folder is gone are forgotten, and how soon after
/// the server starts the first check is.
const VANISHED_CHECK_EVERY: Duration = Duration::from_secs(10 * 60);
const VANISHED_CHECK_FIRST: Duration = Duration::from_secs(60);
/// How long a closed session can still be brought back; its process runs until then.
pub(crate) const UNDO_WINDOW: Duration = Duration::from_secs(6);
/// How many process scans in a row must find no agent in a pane that had one before the agent is
/// taken to have left. Scans run about a second apart.
pub(crate) const AGENT_MISSING_SCANS: u8 = 3;
/// How long a pane the desktop app started as an agent is kept after that agent said its session
/// ended. `/clear` and `/resume` end a session and start the next in the same program within a
/// moment, so a pane is only closed when no agent came back in this long.
pub(crate) const AGENT_ENDED_GRACE: Duration = Duration::from_secs(3);
/// A daemon nothing ever used (no panes, no clients) exits after this.
const EXIT_WHEN_UNUSED_FOR: Duration = Duration::from_secs(30);
/// How long a pane or agent ending on its own is kept out of the saved session. A shutdown
/// or reboot kills agents and shells a moment before the server: a server still running
/// after this saw a real exit, one killed within it keeps every session for the next start.
const LOSS_HOLD: Duration = Duration::from_secs(15);
/// The longest that hold lasts while one thing after another ends. A shutdown is over well before
/// it; agents that come and go all day must not keep the session from ever being saved.
const LOSS_HOLD_AT_MOST: Duration = Duration::from_secs(60);
/// The most events handled before the clock and the windows get their turn: a pane that prints
/// faster than it is read never empties the queue.
const EVENTS_AT_ONCE: usize = 1024;

pub(crate) enum ConversationFileResponse {
    Entries(Vec<crate::conversation::ConversationFileEntry>),
    Content(String),
}

#[allow(clippy::large_enum_variant)]
pub enum Ev {
    /// A client said Hello: whether it attaches, its surface, and whether it wants every
    /// pane's replay up front.
    Connected(ClientId, mpsc::Sender<ServerMsg>, bool, Surface, bool),
    StructuredConnected {
        id: ClientId,
        tx: mpsc::Sender<ServerMsg>,
        attach: bool,
        claim: StructuredIdentity,
    },
    /// The connection's request comes from inside this pane (with this secret).
    From(ClientId, TermId, String),
    Msg(ClientId, ClientMsg),
    Disconnected(ClientId),
    Conversation(conversation::Event),
    ConversationValidated {
        token: u64,
        result: Result<conversation::transport::Launch, String>,
    },
    /// A background read of a followed pane's transcript finished (ADR 0003).
    FollowRead(Box<conversation::follow::Done>),
    /// The transcript of a saved session a chat was opened on has been read, or why it was not.
    SavedHistory(Box<conversation::follow::Saved>),
    /// A background look at a Claude pane's config folder finished (`hook_repair`).
    HookFolderChecked(Box<hook_repair::Checked>),
    ConversationStorage {
        id: crate::conversation::ConversationId,
        revision: Option<u64>,
        result: Result<(), String>,
    },
    ConversationChecksResolved {
        id: crate::conversation::ConversationId,
        generation: u64,
        run: u64,
        resolved: Vec<check_source::Resolved>,
        tree: Option<String>,
    },
    ConversationCheckRan {
        id: crate::conversation::ConversationId,
        generation: u64,
        run: u64,
        name: String,
        result: check::CheckRun,
    },
    ConversationChecksStale(Vec<conversation::checks::StaleFound>),
    SessionSaved {
        ticket: u64,
        text: String,
        result: Result<persist::SessionCommit, String>,
        barrier: Option<u64>,
    },
    Output(TermId, Vec<u8>),
    Exited(TermId),
    /// A pane's own process exited; true when it reported a failure.
    ProcessExited(TermId, bool),
    Scan(Vec<scan::Found>),
    Git(Vec<(WsId, Option<GitInfo>)>),
    /// Lines added and removed per checkout, read beside the git poll.
    Diffs(HashMap<PathBuf, (u32, u32, u32)>),
    /// What each pane's folder has checked out, with the folder it was read for.
    Heads(Vec<(TermId, PathBuf, Option<crate::gitfs::Head>)>),
    /// The folders chats were in when the poll began, and what those that answered have checked out.
    ChatHeads(Vec<PathBuf>, Vec<(PathBuf, Option<crate::gitfs::Head>)>),
    /// Panes whose output a background save could not write.
    OutputsUnsaved(Vec<TermId>),
    Prs(Vec<(pr::Place, pr::Read)>),
    WorktreeCreated {
        client: ClientId,
        branch: String,
        cmd: Option<String>,
        split: Option<TermId>,
        /// Whose agent asked, noted when it asked: its connection is usually gone by now.
        by: Option<helpers::Starter>,
        /// The repo's setup (its on_create hook) has run: open what was asked for.
        set_up: bool,
        result: Result<(PathBuf, String), String>,
    },
    /// The worktree a chat session on a branch starts in is made (or failed): start it, ADR 0003.
    ChatWorktreeCreated {
        client: ClientId,
        settings: crate::conversation::LaunchSettings,
        branch: String,
        /// The repo's setup (its on_create hook) has run.
        set_up: bool,
        result: Result<(PathBuf, String), String>,
    },
    /// The copy a fork starts on is made: its session id, or why not.
    ConversationForkMade {
        client: ClientId,
        settings: crate::conversation::LaunchSettings,
        result: Result<String, String>,
    },
    WorktreeRemoved {
        client: ClientId,
        path: PathBuf,
        result: Result<(), String>,
    },
    /// Numbers read from Codex's session files (`usage::poll_codex`).
    /// What Codex's session files say: usage, limits, and what runs under each pane's session.
    CodexUsage {
        facts: Vec<usage::CodexPaneFacts>,
        limits: Option<Vec<Limit>>,
    },
    /// The effort each agent's own files say it runs at (`usage::poll_effort`).
    AgentEffort(Vec<(TermId, Option<String>, Option<String>)>),
    /// A worktree made for an agent started from a shell (`Command::AgentWorktree`).
    AgentWorktreeMade {
        client: ClientId,
        result: Result<PathBuf, String>,
    },
    /// A worktree made for a branch asked from a folder (`Command::BranchWorktree`); `set_up`
    /// once the repo's setup hook has run in it.
    BranchWorktreeMade {
        client: ClientId,
        set_up: bool,
        result: Result<(PathBuf, String), String>,
    },
    /// What became of a worktree after you closed its last pane.
    WorktreeAutoRemoved {
        client: ClientId,
        path: PathBuf,
        result: Removal,
    },
    /// App-made worktrees whose folder is already gone.
    WorktreesVanished {
        gone: Vec<PathBuf>,
    },
    /// A clean-up you asked for is done: what went (and whether its merged branch went
    /// too), and what stayed and why; `answer_each` is the request's own.
    WorktreesTidied {
        client: ClientId,
        removed: Vec<TidyGone>,
        kept: Vec<TidyStay>,
        answer_each: bool,
    },
    WorktreeList {
        client: ClientId,
        result: Result<Vec<WorktreeEntry>, String>,
    },
    WorktreeStandingReady {
        client: ClientId,
        result: Result<Option<crate::tidy::Standing>, String>,
    },
    SearchReady {
        client: ClientId,
        hits: Vec<crate::protocol::SearchHit>,
    },
    CloneReady {
        client: ClientId,
        tag: u64,
        outcome: Result<String, String>,
    },
    /// A clone got a step further.
    CloneProgress {
        client: ClientId,
        tag: u64,
        phase: crate::protocol::ClonePhase,
        percent: u8,
    },
    GitHubAccountsReady {
        client: ClientId,
        tag: u64,
        report: crate::protocol::GitHubReport,
    },
    /// `gh` listed (or could not list) the open pull requests of the repository `folder` is in.
    PullRequestsListed {
        folder: PathBuf,
        answer: crate::protocol::GitHubAnswer<crate::protocol::ProjectPulls>,
    },
    /// A GitHub list `gh` was asked for off the loop, as the reply to send.
    Answered {
        client: ClientId,
        reply: Reply,
    },
    FoldersReady {
        client: ClientId,
        tag: u64,
        listing: crate::protocol::FolderListing,
    },
    /// A closed session's folder is ready to start it in, its worktree made again if it was gone:
    /// `cmd` is the agent's resume command to start there (`Command::ReopenClosedSession`), or None
    /// when the client starts it itself and is told the folder (`Command::ReadyClosedFolder`).
    ClosedSessionReady {
        client: ClientId,
        cmd: Option<String>,
        result: Result<reopen::Ready, String>,
    },
    HelperReadReady {
        client: ClientId,
        result: Result<crate::protocol::HelperRecord, String>,
    },
    SpecialistsReady {
        client: ClientId,
        list: crate::specialists::SpecialistList,
    },
    SavedConversationsReady {
        client: ClientId,
        tag: u64,
        found: crate::protocol::SavedConversations,
    },
    /// A search for repositories ended (`repo_index`).
    RepositoriesFound {
        found: repo_index::Found,
    },
    SideAnswerReady {
        client: ClientId,
        tag: u64,
        answer: crate::protocol::SideAnswer,
    },
    RepoReady {
        client: ClientId,
        tag: u64,
        result: Result<crate::repo::RepoReply, String>,
    },
    ConversationDiffReady {
        client: ClientId,
        id: crate::conversation::ConversationId,
        generation: u64,
        result: Result<crate::conversation::ConversationDiff, String>,
    },
    ConversationFilesReady {
        client: ClientId,
        id: crate::conversation::ConversationId,
        generation: u64,
        result: Result<ConversationFileResponse, String>,
    },
    /// A worktree hook ran: what to tell people.
    HookRan(String),
    /// A spare worktree for prewarming: (repo, result).
    SpareMade(PathBuf, Result<(PathBuf, String), String>),
    /// A worktree made for an agent to move into: (client, pane, branch, result).
    MoveReady {
        client: ClientId,
        term: TermId,
        branch: String,
        result: Result<(PathBuf, String), String>,
    },
    /// A status report, its sender checked (see `HookJob`).
    HookChecked {
        msg: ClientMsg,
        verdict: Option<bool>,
        chain: Vec<u32>,
        /// It came from an agent the pane's agent started (`scan::reports_from_nested_agent`).
        nested: bool,
    },
    /// A run's checkpoints, resolved and gated, and the worktree's tree as it started (see
    /// `Daemon::turn_ended`).
    ChecksResolved {
        term: TermId,
        run: u64,
        resolved: Vec<check_source::Resolved>,
        tree: Option<String>,
    },
    /// One checkpoint of run `run` ended.
    CheckRan {
        term: TermId,
        run: u64,
        name: String,
        result: check::CheckRun,
    },
    /// Passes the git poll found the files changed under.
    ChecksStale(Vec<check_stale::Found>),
    /// Which panes' worktrees have a repo checks file: (pane, the worktree looked in, found).
    RepoChecksFound(Vec<(TermId, PathBuf, bool)>),
    /// Check output tails a background save could not write.
    CheckOutputsUnsaved(Vec<TermId>),
}

/// How to put back what an automatic workspace changed.
enum AutoUndo {
    /// The pane moved out of `from_ws`/`from_tab` (beside `beside`).
    Moved {
        term: TermId,
        from_ws: WsId,
        from_tab: TabId,
        beside: Option<TermId>,
    },
    /// The pane was alone, so its workspace was re-homed; restore name and folder.
    Rehomed {
        ws: WsId,
        name: String,
        cwd: PathBuf,
    },
}

/// The last state a surface's clients were sent, as encoded bytes: the snapshot without its
/// panes, and each pane on its own.
struct SentState {
    rest: bytes::Bytes,
    terms: BTreeMap<TermId, bytes::Bytes>,
}

impl SentState {
    /// None when a part would not encode; the caller then sends the whole snapshot.
    fn encode(snap: &Snapshot) -> Option<Self> {
        let mut rest = snap.clone();
        rest.terms.clear();
        // The revision numbers the message, so it is no part of what the message says changed.
        rest.revision = 0;
        // What left is told once, with the message; it is no part of the state compared.
        rest.removed.clear();
        let rest = crate::protocol::encode(&rest).ok()?;
        let terms = snap
            .terms
            .iter()
            .map(|(id, term)| crate::protocol::encode(term).ok().map(|bytes| (*id, bytes)))
            .collect::<Option<BTreeMap<_, _>>>()?;
        Some(Self { rest, terms })
    }
}

struct Client {
    tx: mpsc::Sender<ServerMsg>,
    attach: bool,
    /// The app it is (from its handshake): decides which terminal sessions it may use.
    surface: Surface,
    /// The pane it acts from (its secret checked): what it may do is that pane's grants.
    /// None: you (the app's window, or a terminal outside the app).
    from: Option<TermId>,
    structured: Option<conversation::Owner>,
    rejected: bool,
    /// Its queue filled up (a stalled terminal, a slow SSH link): it's dropped, and can
    /// attach again for a fresh copy of everything.
    behind: std::cell::Cell<bool>,
}

/// A one-shot client (`send`, the MCP tools) types a message as its text, then Enter. An agent
/// still settling (one just resumed) can read that Enter as a new line, and the message sits in
/// its box: the Enter is watched as the app's own queued messages are (`Term::enter_again_due`),
/// unless the text was an agent command, whose menu a second Enter would answer.
fn watch_typed_enter(t: &mut term::Term, data: &[u8]) {
    if data == b"\r" {
        if !std::mem::take(&mut t.enter_after_command) {
            t.enter_sent = Some(t.last_input);
        }
    } else {
        t.enter_after_command = data.starts_with(b"/");
    }
}

/// Messages waiting for one client before it counts as too far behind.
const CLIENT_QUEUE: usize = 8192;

impl Client {
    fn push(&self, msg: ServerMsg) {
        if let Err(mpsc::error::TrySendError::Full(_)) = self.tx.try_send(msg) {
            self.behind.set(true);
        }
    }
}

struct Daemon {
    cfg: Config,
    agents: Vec<CompiledAgent>,
    /// Claude's config folder when no account or config names another; `None` skips the check
    /// that a saved session has a conversation.
    claude_folder: Option<PathBuf>,
    terms: HashMap<TermId, Term>,
    /// The pane host new panes start in, with `restore.keep_running` on (ADR 0022).
    pane_host: Option<Arc<crate::pane_host::Link>>,
    /// Panes the host kept running from before this daemon started, until the restore takes
    /// them up; what is left after it is ended.
    hosted: HashMap<TermId, crate::pane_host::HostedPane>,
    workspaces: Vec<WorkspaceInfo>,
    active_ws: Option<WsId>,
    next_id: u32,
    clients: HashMap<ClientId, Client>,
    /// The client a person last typed or acted in: the one told when a pane needs them, so several
    /// open windows do not each ring for one event.
    last_used: Option<ClientId>,
    tx: mpsc::Sender<Ev>,
    /// To the hook thread (see `hook_thread`).
    hook_jobs: std::sync::mpsc::Sender<HookJob>,
    scan: Arc<Mutex<scan::Shared>>,
    dirty: bool,
    had_terms: bool,
    empty_since: Instant,
    /// Background git work in flight; the server stays up until it lands.
    pending_ops: u32,
    /// Questions agents asked you: the question, who's waiting for the answer, and the
    /// pane's status before it asked.
    questions: Vec<(HumanQuestion, ClientId, Status)>,
    secrets: secrets::Secrets,
    /// The agents' sign-ins this daemon runs on a window's request.
    sign_ins: agent_sign_in::SignIns,
    prs: pr::Prs,
    /// Projects' open pull requests, as clients asked for them (`Query::PullRequests`).
    pr_lists: pr_list::Lists,
    last_secret_files: Instant,
    git_busy: bool,
    chat_heads: answering::ChatHeads,
    /// Lines added and removed against HEAD, by checkout (`git::diff_counts`).
    diff_counts: HashMap<PathBuf, (u32, u32, u32)>,
    last_git: Instant,
    last_save: Instant,
    last_output_save: Instant,
    last_saved: String,
    /// What each surface's attached clients last received (see `publish_state`).
    sent_state: HashMap<Surface, SentState>,
    /// How many states and pane deltas each surface's attached clients have been sent
    /// (`Snapshot::revision`).
    sent_revision: HashMap<Surface, u64>,
    /// The panes each surface's attached clients were last told of. Unlike `sent_state` it
    /// outlives an attach, so the whole state that follows one still says which panes left.
    listed: HashMap<Surface, BTreeSet<TermId>>,
    /// Why each pane that ended did, kept while a surface still lists it.
    ended: HashMap<TermId, RemovalReason>,
    /// The daemon was told to stop: a pane that ends from here on ended for that.
    stopping: bool,
    conversation_news: conversation::news::News,
    /// What was last noted for whoever replaces this server (see `restart`).
    last_activity: Option<crate::restart::Activity>,
    /// Where check output tails are kept.
    check_dir: PathBuf,
    /// Which checkpoints a project has and whether each may run (tests put in their own).
    resolver: check_source::Resolver,
    /// What you decided about repos' check commands, read once at start: a hand edit of the
    /// file counts only after a restart.
    approvals: approvals::Approvals,
    approvals_file: PathBuf,
    /// Who this daemon is to a window; see `identity`.
    id: String,
    /// The projects where you said sessions may always start helpers, read once at start.
    helper_projects: helpers::Projects,
    helper_projects_file: PathBuf,
    /// Worktrees the app created; closing the last thing in one removes it.
    made_worktrees: Vec<PathBuf>,
    conversations: Vec<crate::conversation::Conversation>,
    pending_starts: Vec<crate::conversation::PendingStart>,
    conversation_operations: Vec<crate::conversation::Operation>,
    refusals: failure::Refusals,
    /// Chat conversations that were running when the previous daemon went away, with the
    /// generation they were fenced to, and not started since: asleep until a client first reads
    /// one (`wake_conversation`) or a person resumes it. Each is started by the daemon once.
    resumable_conversations: Vec<(crate::conversation::ConversationId, u64)>,
    /// Chat conversations whose turn was cut: those of `resumable_conversations` that were
    /// Running, not mid-transfer, with a turn in flight, and those whose agent died mid-turn.
    cut_conversations: std::collections::BTreeSet<crate::conversation::ConversationId>,
    /// Conversations the daemon is resuming that get the continue message once the resume
    /// succeeds, with the generation that resume runs at.
    turns_to_continue: BTreeMap<crate::conversation::ConversationId, u64>,
    turn_continues: conversation::continue_turn::Continues,
    conversation_states: BTreeMap<crate::conversation::ConversationId, conversation::State>,
    /// Each chat's status as last listed and when it became that (unix seconds), for a row's age.
    /// Kept apart from `conversation_states` so the many places that set a status need not stamp it.
    conversation_since: HashMap<crate::conversation::ConversationId, (Status, u64)>,
    /// Conversations whose agent was stopped on purpose, so its exit is not a failure.
    conversation_ending: std::collections::BTreeSet<crate::conversation::ConversationId>,
    /// Chats whose saved history is being read off the daemon's thread, so a start of one is
    /// refused as already under way.
    saved_reads: std::collections::BTreeSet<crate::conversation::ConversationId>,
    /// Chats a failed saved-history read has already put back to sleep once, so one that keeps
    /// failing is not woken again by every read.
    wake_retried: std::collections::BTreeSet<crate::conversation::ConversationId>,
    /// Chats admitted on a Claude Code or Codex version nobody ran the adapter against; their capabilities
    /// are reported as advertised, not pinned.
    conversation_untested_cli: std::collections::BTreeSet<crate::conversation::ConversationId>,
    /// Chats closed with an undo window, and when each was: ended for real when the window passes.
    conversation_closing: std::collections::BTreeMap<crate::conversation::ConversationId, Instant>,
    /// Commands you approved "always in this project" for chats, read once at start.
    chat_allowed: conversation::allowed::Allowed,
    chat_allowed_file: PathBuf,
    conversation_requests: BTreeMap<u64, conversation::commands::Pending>,
    conversation_request_id: u64,
    conversation_barriers: BTreeMap<u64, u64>,
    conversation_histories:
        BTreeMap<crate::conversation::ConversationId, conversation::history::History>,
    /// Agents running in desktop panes, followed read-only through their own transcripts.
    followed: Vec<conversation::follow::Followed>,
    /// Follow-ups and held messages sent with an operation, so a retry is not typed twice.
    terminal_sends: terminal_sends::TerminalSends,
    /// Messages sent while a turn ran, per conversation, delivered in order as turns end.
    conversation_queues:
        BTreeMap<crate::conversation::ConversationId, Vec<conversation::commands::QueuedSend>>,
    /// The messages each conversation most recently acknowledged, newest last and bounded, so a
    /// retry of a send or a send-now for one of them is answered and never sent twice. The
    /// conversation's single receipt cannot do this once a message is sent out of turn.
    conversation_recent:
        BTreeMap<crate::conversation::ConversationId, std::collections::VecDeque<crate::conversation::Operation>>,
    /// The last conversation id given, so an id is not reused while the daemon lives.
    last_conversation_id: u64,
    /// The least a new conversation id may be: the time, so an id is not reused after this daemon
    /// either. Tests count from 1.
    conversation_clock: fn() -> u64,
    /// Tests read transcripts from a scratch "home" instead of the real one.
    #[cfg(test)]
    followed_home: Option<PathBuf>,
    /// Tests note why each pane snapshot was asked for instead of taking it.
    #[cfg(test)]
    pane_snapshots: Vec<String>,
    conversation_cache: Option<conversation::history_storage::Cache>,
    conversation_cache_dirty: std::collections::BTreeSet<crate::conversation::ConversationId>,
    conversation_cache_writes: BTreeMap<crate::conversation::ConversationId, u64>,
    session_path: PathBuf,
    session_saved_ticket: u64,
    /// Session writes dispatched and not yet reported back (see `dispatch_session_save`).
    saves_in_flight: u32,
    conversation_runtimes: conversation::Registry,
    conversation_history: conversation::history::Attachments,
    /// What sessions cost, as it was reported (when, US dollars), over the last day.
    /// Costs reported over the last day: (when, cost, agent, folder).
    spent: Vec<(u64, f64, String, String)>,
    /// Turns agents finished over the last day: (when, agent, folder, seconds working).
    turns: Vec<(u64, String, String, u64)>,
    /// Provider-reported usage per session per day, kept on disk (ADR 0009).
    usage_store: usage_store::UsageStore,
    /// Agent sessions that closed for good or crashed, kept on disk.
    closed_sessions: closed_sessions::ClosedSessions,
    /// The set of sessions open in each project when it was parked or closed.
    saved_workspaces: workspaces::Workspaces,
    /// What a pane whose output ended would record if its process turns out to have failed.
    unreaped: HashMap<TermId, ClosedSession>,
    codex_busy: bool,
    last_codex: Instant,
    effort_busy: bool,
    last_effort: Instant,
    /// The next pane runs its command once and ends with it (a popup).
    next_once: bool,
    /// The pane the next session is started for, when its connection can't say (the
    /// worktree it asked for took a while).
    next_starter: Option<helpers::Starter>,
    /// The session being started now goes into a worktree made for it, so it was let through
    /// when it was asked for and is not refused now (`helper_queue::must_wait`).
    starting_in_made_worktree: bool,
    /// The prewarmed agent: (repo, its worktree, its pane), and whether one is being made.
    spare: Option<(PathBuf, PathBuf, TermId)>,
    spare_making: bool,
    /// A spare being handed over: the next pane spawned in this folder is it.
    adopt: Option<(PathBuf, TermId)>,
    /// The spare's folder, handed over: its on_create hook already ran.
    adopted: Option<PathBuf>,
    /// An agent a window asked for ahead of its first message (`Command::Prewarm`).
    warm: Option<warm::Warm>,
    last_vanished_check: Instant,
    /// Where this server's panes' hooks note the reports they could not hand over, and when it
    /// last read them (`Daemon::note_lost_reports`).
    hook_drops_file: PathBuf,
    lost_reports_read: Instant,
    /// The git repositories found on this machine, for a window's folder picker.
    repo_index: repo_index::Index,
    /// The last automatic workspace move, for undo.
    auto_undo: Option<AutoUndo>,
    /// Saved panes this start could not bring back; the saved file they came from is kept.
    panes_not_restored: usize,
    /// When a pane's process or a pane's agent last ended on its own (see `LOSS_HOLD`).
    last_loss: Option<Instant>,
    /// When the run of losses `last_loss` belongs to began (see `LOSS_HOLD_AT_MOST`).
    losing_since: Option<Instant>,
    /// Background parts that panicked and are off until the daemon restarts (`Daemon::guarded`).
    broken_parts: BTreeSet<&'static str>,
}

/// The daemon's environment is every session's, and it keeps it across its own restarts. Started
/// from the desktop app's AppImage it would hand each pane the bundle's Python and libraries.
fn leave_the_app_bundle() {
    for (key, value) in maitty_shared::host_env::inherited_bundle_changes() {
        // SAFETY: `run` calls this first, before the runtime exists, so no other thread reads the environment.
        unsafe {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

pub fn run(on_start: impl FnOnce()) -> Result<()> {
    leave_the_app_bundle();
    crate::proc::ahead_of_the_panes();
    init_logging();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let ran = rt.block_on(async move {
        // The lock is what stops two racing starts; the connect check still catches a running
        // daemon of an older version, which does not take the lock.
        let _daemon_lock = ipc::lock_daemon()?;
        if ipc::connect().await.is_ok() {
            anyhow::bail!(
                concat!(
                    "a ",
                    env!("APP_COMMAND"),
                    " daemon is already running on {}"
                ),
                ipc::socket_id()
            );
        }
        let listener = ipc::listen()?;
        tracing::info!("daemon {} (protocol {PROTOCOL_VERSION}) listening on {}", env!("APP_VERSION"), ipc::socket_id());
        // Lets `<app> kill-server` from another version stop it (it can't talk to this one).
        let _ = std::fs::write(ipc::pid_file(), std::process::id().to_string());
        // A previous daemon that was killed could not stop its providers: this one holds the socket
        // now, so what that daemon left is stopped before anything is restored.
        #[cfg(unix)]
        {
            provider_groups::enable(ipc::providers_file());
            if let Err(error) = tokio::task::spawn_blocking(provider_groups::sweep_previous).await {
                tracing::warn!("sweeping providers a previous daemon left: {error}");
            }
        }
        let (tx, rx) = mpsc::channel::<Ev>(4096);

        let accept_tx = tx.clone();
        tokio::spawn(async move {
            let mut next: ClientId = 1;
            loop {
                match listener.accept().await {
                    Ok(stream) => {
                        let id = next;
                        next += 1;
                        tokio::spawn(serve(id, stream, accept_tx.clone()));
                    }
                    Err(e) => {
                        tracing::error!("accept failed: {e}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        });

        if let Ok(p) = std::fs::read_to_string(spare_file()) {
            let p = PathBuf::from(p.trim());
            tokio::task::spawn_blocking(move || drop_spare_dir(&p));
            save_spare(None);
        }
        // Files the removed Tickets feature left (ADR 0013); off the startup path, and a failure only logs.
        tokio::task::spawn_blocking(|| leftover_tickets::run_and_log(&crate::config::data_dir()));
        crate::login_path::resolve_at_start().await;
        let (cfg, err) = Config::load_or_default();
        if let Some(e) = err {
            tracing::warn!("config: {e}");
        }
        machine_updates::start_after_update(&cfg, &crate::config::data_dir());
        // Before the daemon ties its children to itself (`Daemon::new`), so a host it starts
        // is not one of them.
        // Also reached when it runs though the setting is off: it holds agents from before, and
        // resuming their conversations beside them would be two writers on one.
        let host_runs = tokio::task::spawn_blocking(|| crate::pane_host::running_host().is_some());
        let pane_host = if cfg.restore.keep_running || host_runs.await.unwrap_or(false) {
            let tx = tx.clone();
            tokio::task::spawn_blocking(move || open_pane_host(tx)).await.unwrap_or_else(|e| {
                tracing::warn!("opening the pane host: {e}");
                None
            })
        } else {
            None
        };
        let mut d = Daemon::new(cfg, tx, on_start);
        if let Some((link, panes)) = pane_host {
            d.take_up_host(link, panes);
        }
        match approvals::Approvals::load(&d.approvals_file) {
            Ok(a) => d.approvals = a,
            Err(e) => tracing::warn!("check approvals: {e:#}; every repo check asks again"),
        }
        match helpers::Projects::load(&d.helper_projects_file) {
            Ok(p) => d.helper_projects = p,
            Err(e) => tracing::warn!("helper projects: {e:#}; every project asks again"),
        }
        match conversation::allowed::Allowed::load(&d.chat_allowed_file) {
            Ok(a) => d.chat_allowed = a,
            Err(e) => tracing::warn!("chat allowed commands: {e:#}; every command asks again"),
        }
        d.drop_saved_outputs();
        let accepted = d.cfg.restore.enabled
            && persist::load().is_some_and(|saved| d.restore_startup(saved));
        d.end_unclaimed_hosted(accepted);
        if let Err(e) = d.initialize_conversation_cache().await {
            // Nothing is read from or written to the cache then, so what is on disk stays as it is.
            tracing::error!("chat history cache: {e:#}; chats read their history from their agent");
        }
        d.resume_conversations();
        d.run(rx).await;
        Ok(())
    });
    // Nobody reads a daemon's error output: the log is where a start that failed is explained.
    if let Err(error) = &ran {
        let error: &anyhow::Error = error;
        tracing::error!("the service stopped: {error:#}");
    }
    ran
}

/// Reach the pane host, starting it if none runs. Without it panes start in the daemon, as
/// with `restore.keep_running` off.
fn open_pane_host(tx: mpsc::Sender<Ev>) -> Option<(crate::pane_host::Link, Vec<crate::pane_host::HostedPane>)> {
    use crate::pane_host::Event;
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            tracing::warn!("no pane host, panes end with the server: {error}");
            return None;
        }
    };
    let opened = crate::pane_host::Link::open(&exe, move |event| {
        let ev = match event {
            Event::Output(id, data) => Ev::Output(id, data),
            Event::OutputEnded(id) => Ev::Exited(id),
            Event::Exited(id, failed) => Ev::ProcessExited(id, failed),
        };
        let _ = tx.blocking_send(ev);
    });
    match opened {
        Ok(opened) => Some(opened),
        Err(error) => {
            tracing::warn!("no pane host, panes end with the server: {error:#}");
            None
        }
    }
}

/// One git poll's answer, sent when it is dropped: a poll that panicked must not be the last one.
struct GitPoll {
    tx: mpsc::Sender<Ev>,
    read: Vec<(WsId, Option<GitInfo>)>,
}

impl Drop for GitPoll {
    fn drop(&mut self) {
        // Fails only when the daemon is gone.
        let _ = self.tx.blocking_send(Ev::Git(std::mem::take(&mut self.read)));
    }
}

/// What a caught panic said, for the log.
fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no message".into())
}

/// The daemon's log, in its data folder, and the one before it.
const LOG_FILE: &str = "daemon.log";
const OLD_LOG_FILE: &str = "daemon.log.1";
/// From this size a starting daemon begins a new log.
const LOG_MAX_BYTES: u64 = 8 * 1024 * 1024;

fn init_logging() {
    let dir = crate::config::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let log = dir.join(LOG_FILE);
    // One another daemon holds open may not move (Windows); it is moved another time.
    if std::fs::metadata(&log).is_ok_and(|held| held.len() > LOG_MAX_BYTES) {
        let _ = std::fs::rename(&log, dir.join(OLD_LOG_FILE));
    }
    if let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
    {
        let _ = tracing_subscriber::fmt()
            .with_writer(Mutex::new(file))
            .with_ansi(false)
            .with_env_filter(
                maitty_shared::brand::env_var("LOG")
                    .ok()
                    .and_then(|directives| tracing_subscriber::EnvFilter::try_new(directives).ok())
                    .unwrap_or_else(|| "info".into()),
            )
            .try_init();
    }
    // The daemon runs detached, so a panic's own report to stderr goes nowhere: the log keeps
    // where it happened, which `Daemon::guarded` cannot see once it has caught it.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("panic: {info}");
        default_hook(info);
    }));
}

async fn serve(
    id: ClientId,
    stream: interprocess::local_socket::tokio::Stream,
    ev: mpsc::Sender<Ev>,
) {
    let (mut r, mut w) = ipc::framed(stream);
    let (theirs, attach, from, structured, surface, replays) = match ipc::recv_client(&mut r).await
    {
        Ok(Some(ClientMsg::Hello {
            version,
            attach,
            from,
            structured,
            surface,
            replays,
        })) if from.is_none() || structured.is_none() => {
            (version, attach, from, structured, surface, replays)
        }
        _ => return,
    };
    if ipc::send(
        &mut w,
        &ServerMsg::Welcome {
            version: PROTOCOL_VERSION,
            compatible_since: crate::protocol::COMPATIBLE_SINCE,
        },
    )
    .await
    .is_err()
    {
        return;
    }
    let (tx, mut rx) = mpsc::channel::<ServerMsg>(CLIENT_QUEUE);
    let connected = match structured {
        Some(claim) => Ev::StructuredConnected {
            id,
            tx,
            attach,
            claim,
        },
        None => Ev::Connected(id, tx, attach, surface, replays),
    };
    if ev.send(connected).await.is_err() {
        return;
    }
    if let Some((term, token)) = from
        && ev.send(Ev::From(id, term, token)).await.is_err()
    {
        return;
    }
    let mut writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if !client_reads(&msg, theirs) {
                continue;
            }
            let bye = matches!(msg, ServerMsg::Bye);
            if ipc::send(&mut w, &msg).await.is_err() || bye {
                return;
            }
        }
        // The daemon let go of it (`drop_lagging_clients`): its queue was full, so the reason
        // can only go out here, after the backlog. Without it the window sees a bare drop.
        let _ = ipc::send(&mut w, &ServerMsg::Error(LAGGED_REASON.into())).await;
    });
    loop {
        tokio::select! {
            // Nothing more will be sent (the daemon let go of a client that fell behind, or
            // said goodbye): close the connection. Left half open, a window keeps sending
            // commands and is never told what they did, so it looks frozen.
            _ = &mut writer => break,
            msg = ipc::recv_client(&mut r) => match msg {
                Ok(Some(msg)) => {
                    if ev.send(Ev::Msg(id, msg)).await.is_err() {
                        break;
                    }
                }
                Err(e) if skips_unreadable(theirs, &e) => {
                    tracing::info!(
                        "client {id}: skipped a message from protocol v{theirs} that v{PROTOCOL_VERSION} does not know"
                    );
                }
                _ => break,
            },
        }
    }
    let _ = ev.send(Ev::Disconnected(id)).await;
    writer.abort();
}

/// Whether a client at `theirs` reads `msg`. An older client inside the compatibility window is
/// never sent a message added after it: it could not decode it, and would drop the connection.
fn client_reads(msg: &ServerMsg, theirs: u32) -> bool {
    theirs >= msg.introduced_in()
}

/// Whether a frame that would not decode is passed over instead of ending the connection: only
/// one from a newer client, which may send a request added after this daemon. From a client of
/// this version or older it means the stream is broken, and that connection ends.
fn skips_unreadable(theirs: u32, error: &anyhow::Error) -> bool {
    theirs > PROTOCOL_VERSION && maitty_ipc_transport::is_decode_error(error)
}

/// "removed 3 worktrees (1 merged branch went too); kept rate: it has uncommitted changes".
pub(super) fn tidied_note(removed: &[TidyGone], kept: &[TidyStay]) -> String {
    let mut parts = Vec::new();
    if !removed.is_empty() {
        let also = match removed.iter().filter(|gone| gone.branch_went).count() {
            0 => String::new(),
            1 => " (1 merged branch went too)".to_string(),
            n => format!(" ({n} merged branches went too)"),
        };
        parts.push(format!(
            "removed {} worktree{}{also}",
            removed.len(),
            if removed.len() == 1 { "" } else { "s" }
        ));
    }
    parts.extend(kept.iter().map(|stay| format!("kept {}: {}", stay.name, stay.why)));
    if parts.is_empty() {
        "nothing to clean up".into()
    } else {
        parts.join("; ")
    }
}

/// A clean-up's answer by the folders as they were asked for, for a client that shows it on each row.
fn tidied_answer(removed: Vec<TidyGone>, kept: Vec<TidyStay>) -> Reply {
    Reply::WorktreesTidied {
        removed: removed.into_iter().map(|gone| gone.asked).collect(),
        kept: kept.into_iter().map(|stay| (stay.asked, stay.why)).collect(),
    }
}

/// What a pane may do through the app (see `[mcp] grants`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Grant {
    Read,
    Write,
    Start,
    Respond,
    Admin,
}

impl Grant {
    fn name(self) -> &'static str {
        match self {
            Grant::Read => "read",
            Grant::Write => "write",
            Grant::Start => "start",
            Grant::Respond => "respond",
            Grant::Admin => "admin",
        }
    }
    fn says(self) -> &'static str {
        match self {
            Grant::Read => "read other panes",
            Grant::Write => "type into other panes",
            Grant::Start => "start sessions",
            Grant::Respond => "answer another agent's prompt or question",
            Grant::Admin => concat!("close other panes or stop ", env!("APP_COMMAND")),
        }
    }
}

impl Daemon {
    fn client_is_agent(&self, id: ClientId) -> bool {
        self.clients.get(&id).is_some_and(|client| {
            client.from.is_some() || client.structured.is_some() || client.rejected
        })
    }
    fn conversation_generation_current(&self, owner: conversation::Owner) -> bool {
        self.conversations
            .iter()
            .any(|record| record.id == owner.conversation && record.generation == owner.generation)
            || self.pending_starts.iter().any(|pending| {
                pending.id == owner.conversation && pending.generation == owner.generation
            })
    }
    fn structured_current(&self, owner: conversation::Owner) -> bool {
        self.conversation_runtimes.authenticates(owner)
            && self.conversation_generation_current(owner)
    }
    /// May this connection do `g` (to pane `target`)? You always may; a pane may do anything
    /// to itself, and the rest per its grants.
    pub(super) fn may(
        &self,
        client: ClientId,
        g: Grant,
        target: Option<TermId>,
    ) -> anyhow::Result<()> {
        if self
            .clients
            .get(&client)
            .is_some_and(|client| client.rejected)
        {
            anyhow::bail!("Structured runtime identity was rejected");
        }
        if self
            .clients
            .get(&client)
            .is_some_and(|client| client.structured.is_some())
        {
            if self.cfg.mcp.grants.iter().any(|grant| grant == g.name()) {
                return Ok(());
            }
            anyhow::bail!(
                "this structured runtime may not {} through {APP_COMMAND}",
                g.says()
            );
        }
        let Some(from) = self.clients.get(&client).and_then(|c| c.from) else {
            return Ok(());
        };
        if target == Some(from) && g != Grant::Admin {
            return Ok(());
        }
        let grants = self
            .terms
            .get(&from)
            .and_then(|t| t.grants.clone())
            .unwrap_or_else(|| self.cfg.mcp.grants.clone());
        // Letting agents approve prompts (Settings → Agents) is letting them respond.
        let respond_by_setting = g == Grant::Respond && self.cfg.mcp.approve != "never";
        if respond_by_setting || grants.iter().any(|x| x == g.name()) {
            return Ok(());
        }
        anyhow::bail!(
            "this pane may not {} through {APP_COMMAND} ({APP_COMMAND} grant {from} {} allows it)",
            g.says(),
            g.name()
        )
    }

    /// The grant a command needs.
    fn may_command(&self, client: ClientId, cmd: &Command) -> anyhow::Result<()> {
        let structured = self
            .clients
            .get(&client)
            .is_some_and(|client| client.structured.is_some());
        if structured
            && matches!(
                cmd,
                Command::ConversationStart { .. }
                    | Command::ConversationFork { .. }
                    | Command::NewTab { .. }
                    | Command::NewFleet { .. }
                    | Command::NewShip { .. }
                    | Command::Split { .. }
                    | Command::BranchWorktree { .. }
                    | Command::Popup { .. }
                    // A helper is an agent on a task. A bare shell is not one, and nothing a chat
                    // could do with it goes through the helper consent (ADR 0016).
                    | Command::NewWorkspace { cmd: None, .. }
                    | Command::NewWorktree { cmd: None, agent: None, .. }
            )
        {
            anyhow::bail!(
                "A chat may start only helpers: an agent on a task, in a new session or worktree"
            );
        }
        match cmd {
            Command::ConversationSend { .. } if structured => self.may(client, Grant::Write, None),
            Command::ConversationApprove { .. } | Command::ConversationAnswerInput { .. }
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only a human client can answer provider requests")
            }
            Command::ConversationApprove { .. } => self.may(client, Grant::Respond, None),
            Command::ConversationAnswerInput { .. } => self.may(client, Grant::Respond, None),
            Command::ConversationCancel { .. }
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only a human client can cancel a structured turn")
            }
            Command::ConversationCancel { .. } => self.may(client, Grant::Write, None),
            Command::ConversationEnd { .. }
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only a human client can end a conversation")
            }
            Command::ConversationEnd { .. } => self.may(client, Grant::Write, None),
            Command::ConversationClose { .. } | Command::ConversationUndoClose { .. }
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only a human client can close a conversation")
            }
            Command::ConversationClose { .. } | Command::ConversationUndoClose { .. } => {
                self.may(client, Grant::Write, None)
            }
            Command::ConversationAllowAlways { .. }
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only a human client can answer provider requests")
            }
            Command::ConversationAllowAlways { .. } => self.may(client, Grant::Respond, None),
            Command::ForgetAllowedCommand { .. } if self.client_is_agent(client) => {
                anyhow::bail!("taking back an approval is yours to do, not a pane's")
            }
            Command::ForgetAllowedCommand { .. } => self.may(client, Grant::Respond, None),
            Command::ConversationDequeue { .. }
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only a human client can remove a queued message")
            }
            Command::ConversationDequeue { .. } => self.may(client, Grant::Write, None),
            Command::ConversationSendNow { .. }
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only a human client can send a queued message now")
            }
            Command::ConversationSendNow { .. } => self.may(client, Grant::Write, None),
            Command::SetSetting { .. }
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only a human client can change settings")
            }
            Command::SetSetting { .. } => Ok(()),
            Command::ConversationSetPermissions { .. }
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only a person can change a chat's permissions, from the app")
            }
            // It can widen what an agent may do without asking, so it takes the grant to administer.
            Command::ConversationSetPermissions { .. } => self.may(client, Grant::Admin, None),
            Command::ConversationRename { .. }
            | Command::ConversationArchive { .. }
            | Command::ConversationActiveAt { .. }
            | Command::ConversationMarkSeen { .. }
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only a human client can rename or put away a conversation")
            }
            Command::ConversationRename { .. }
            | Command::ConversationArchive { .. }
            | Command::ConversationActiveAt { .. }
            | Command::ConversationMarkSeen { .. } => self.may(client, Grant::Write, None),
            Command::ConversationTerminalInput { .. }
            | Command::ConversationTerminalResize { .. }
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only a human client can type into a native conversation terminal")
            }
            Command::ConversationTerminalInput { .. }
            | Command::ConversationTerminalResize { .. } => self.may(client, Grant::Write, None),
            Command::TerminalInput { .. } | Command::TerminalResize { .. }
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only a human client can type into a terminal this way")
            }
            Command::TerminalInput { term, .. } | Command::TerminalResize { term, .. } => {
                self.may(client, Grant::Write, Some(*term))
            }
            Command::Prewarm { .. } | Command::DropPrewarm
                if structured
                    || self
                        .clients
                        .get(&client)
                        .is_some_and(|client| client.from.is_some()) =>
            {
                anyhow::bail!("Only an app window can keep an agent warm")
            }
            Command::Prewarm { .. } | Command::DropPrewarm => Ok(()),
            Command::ReopenClosedSession { .. } | Command::ReadyClosedFolder { .. } if self.client_is_agent(client) => {
                anyhow::bail!("reopening a closed session is yours to do, not a pane's")
            }
            Command::ReopenClosedSession { .. } | Command::ReadyClosedFolder { .. } => self.may(client, Grant::Start, None),
            Command::SaveWorkspace { .. } if self.client_is_agent(client) => {
                anyhow::bail!("saving a project's open sessions is yours to do, not a pane's")
            }
            Command::SaveWorkspace { .. } => Ok(()),
            Command::NewWorkspace { .. }
            | Command::NewTab { .. }
            | Command::NewFleet { .. }
            | Command::NewShip { .. }
            | Command::Split { .. }
            | Command::NewWorktree { .. }
            | Command::BranchWorktree { .. }
            | Command::Popup { .. } => self.may(client, Grant::Start, None),
            Command::ClosePane { term }
            | Command::CloseSession { term }
            | Command::UndoClose { term } => {
                self.may_use_terminal(client, *term)?;
                self.may(client, Grant::Admin, Some(*term)).or_else(|e| {
                    // Closing itself is fine.
                    if self.clients.get(&client).and_then(|c| c.from) == Some(*term) {
                        Ok(())
                    } else {
                        Err(e)
                    }
                })
            }
            Command::CloseWorkspace { ws } => {
                for term in self.workspace_panes(*ws) {
                    self.may_use_terminal(client, term)?;
                }
                self.may(client, Grant::Admin, None)
            }
            Command::CloseTab { ws, tab } => {
                let panes: Vec<TermId> = self
                    .workspaces
                    .iter()
                    .filter(|w| w.id == *ws)
                    .flat_map(|w| w.tabs.iter().filter(|t| t.id == *tab))
                    .flat_map(|t| t.layout.leaves())
                    .collect();
                for term in panes {
                    self.may_use_terminal(client, term)?;
                }
                self.may(client, Grant::Admin, None)
            }
            Command::RestoreSnapshot { .. } if self.client_is_agent(client) => {
                anyhow::bail!("restoring a snapshot is yours to do, not a pane's")
            }
            Command::RestoreSnapshot { term, .. } => {
                self.may_use_terminal(client, *term)?;
                self.may(client, Grant::Write, Some(*term))
            }
            // An agent edits its own files itself; a file the person edits in the window is theirs.
            Command::WriteFile { .. } | Command::SaveFile { .. } if self.client_is_agent(client) => {
                anyhow::bail!("editing a file is yours to do, not a pane's")
            }
            Command::WriteFile { term, .. } | Command::SaveFile { term, .. } => {
                self.may_use_terminal(client, *term)?;
                self.may(client, Grant::Write, Some(*term))
            }
            Command::RemoveWorktree { .. }
            | Command::CloseWorktree { .. }
            | Command::TidyWorktrees { .. }
            | Command::KillServer { .. } => self.may(client, Grant::Admin, None),
            // Typing into another pane, only later.
            Command::QueueFollowUp { term, .. }
            | Command::ClearQueue { term }
            | Command::DropQueued { term, .. } => {
                self.may(client, Grant::Write, Some(*term))
            }
            Command::SendWhenReady { term, .. } => {
                self.may_use_terminal(client, *term)?;
                self.may(client, Grant::Write, Some(*term))
            }
            Command::RerunCheck { term, .. } => self.may(client, Grant::Write, Some(*term)),
            // The pane's own claim never counts, so a pane may not accept its own failure.
            Command::OverrideCheck { term, .. } | Command::UndoOverride { term, .. } => {
                if self.clients.get(&client).and_then(|c| c.from) == Some(*term)
                    || self
                        .clients
                        .get(&client)
                        .and_then(|c| c.structured)
                        .is_some_and(|owner| {
                            self.terms.get(term).is_some_and(|pane| {
                                pane.conversation_id == Some(owner.conversation)
                            })
                        })
                {
                    anyhow::bail!("a pane may not override its own check; that is yours to decide");
                }
                self.may(client, Grant::Write, Some(*term))
            }
            Command::AnswerHuman { id, .. } => {
                let asker = self
                    .questions
                    .iter()
                    .find(|(q, ..)| q.id == *id)
                    .map(|(q, ..)| q.term);
                self.may(client, Grant::Respond, asker.filter(|_| false))
            }
            // Only you hand out grants.
            Command::Grant { .. } if self.client_is_agent(client) => {
                anyhow::bail!(concat!(
                    "grants are yours to give: run ",
                    env!("APP_COMMAND"),
                    " grant outside ",
                    env!("APP_COMMAND"),
                    "'s panes, or use the pane's menu"
                ))
            }
            // Approving a repo's command is approving what it runs: an agent may not.
            Command::ApproveCheck { .. } | Command::ForgetCheckApproval { .. }
                if self.client_is_agent(client) =>
            {
                anyhow::bail!("check approvals are yours to give, not a pane's")
            }
            Command::RequestSecret { term, .. }
                if self.clients.get(&client).and_then(|c| c.from) != Some(*term) =>
            {
                anyhow::bail!("only a pane asks for its own secret")
            }
            Command::AnswerSecret { .. } if self.client_is_agent(client) => {
                anyhow::bail!("a secret is yours to give, not a pane's")
            }
            Command::LinkPr { term, .. }
                if self
                    .clients
                    .get(&client)
                    .and_then(|c| c.from)
                    .is_some_and(|from| from != *term) =>
            {
                anyhow::bail!("a pane links only its own pull request")
            }
            Command::SpendSecret { .. } if !self.client_is_agent(client) => {
                anyhow::bail!("only an agent pane can spend a secret reference")
            }
            Command::SnoozePane { .. } if self.client_is_agent(client) => {
                anyhow::bail!("snoozing a session is yours to do, not a pane's")
            }
            // A session may not let itself (or another) start helpers.
            Command::AnswerHelpers { .. } | Command::AnswerChatHelpers { .. }
                if self.client_is_agent(client) =>
            {
                anyhow::bail!("starting helpers is yours to allow, not a pane's")
            }
            _ if structured => {
                anyhow::bail!("This control is not supported for structured runtime callers")
            }
            _ => Ok(()),
        }
    }
}

/// Discard the saved session (for `kill-server --forget` when the server couldn't be asked).
pub fn forget_session() {
    persist::forget();
}

/// Whether a saved session exists for the next daemon to restore.
pub fn session_is_saved() -> bool {
    persist::load().is_some()
}

/// Agents in the saved session: what a restart of a server that can't be asked would resume.
pub fn saved_agent_count() -> usize {
    persist::load().map_or(0, |s| {
        s.workspaces
            .iter()
            .flat_map(|w| &w.tabs)
            .flat_map(|t| t.panes.values())
            .filter(|p| p.agent.is_some())
            .count()
    })
}

impl Daemon {
    /// A daemon with no panes yet; its process scanner and hook thread are running.
    fn new(cfg: Config, tx: mpsc::Sender<Ev>, on_start: impl FnOnce()) -> Daemon {
        contain::children_die_with_us();
        // Clicking a notification opens its the app:// link (Windows needs to be told how).
        if !cfg!(test) {
            crate::reveal::register();
        }
        on_start();
        let agents = cfg.agent_defs();
        let scan = Arc::new(Mutex::new(scan::Shared {
            roots: Vec::new(),
            agents: agents.clone(),
            interval: Duration::from_millis(cfg.detection.scan_interval_ms),
        }));
        scan::start(scan.clone(), tx.clone());
        let hook_jobs = hook_thread(tx.clone());
        Daemon {
            cfg,
            agents,
            claude_folder: hook_repair::default_claude_folder(),
            terms: HashMap::new(),
            pane_host: None,
            hosted: HashMap::new(),
            workspaces: Vec::new(),
            active_ws: None,
            next_id: 1,
            clients: HashMap::new(),
            last_used: None,
            hook_jobs,
            tx,
            scan,
            dirty: false,
            had_terms: false,
            empty_since: Instant::now(),
            pending_ops: 0,
            questions: Vec::new(),
            secrets: secrets::Secrets::default(),
            sign_ins: agent_sign_in::SignIns::default(),
            prs: pr::Prs::default(),
            pr_lists: pr_list::Lists::default(),
            last_secret_files: Instant::now(),
            git_busy: false,
            chat_heads: Default::default(),
            diff_counts: HashMap::new(),
            last_git: crate::clock::ago(GIT_POLL_EVERY),
            last_save: Instant::now(),
            last_output_save: Instant::now(),
            last_saved: String::new(),
            sent_state: HashMap::new(),
            sent_revision: HashMap::new(),
            listed: HashMap::new(),
            ended: HashMap::new(),
            stopping: false,
            conversation_news: conversation::news::News::default(),
            last_activity: None,
            check_dir: persist::check_output_dir(),
            resolver: check_source::resolve,
            approvals: approvals::Approvals::default(),
            approvals_file: approvals::path(),
            id: if cfg!(test) {
                identity::generate()
            } else {
                identity::load_or_create(&identity::path())
            },
            helper_projects: helpers::Projects::default(),
            helper_projects_file: helpers::path(),
            made_worktrees: Vec::new(),
            conversations: Vec::new(),
            pending_starts: Vec::new(),
            conversation_operations: Vec::new(),
            refusals: failure::Refusals::default(),
            resumable_conversations: Vec::new(),
            cut_conversations: std::collections::BTreeSet::new(),
            turns_to_continue: BTreeMap::new(),
            turn_continues: conversation::continue_turn::Continues::default(),
            conversation_states: BTreeMap::new(),
            conversation_since: HashMap::new(),
            conversation_ending: std::collections::BTreeSet::new(),
            saved_reads: std::collections::BTreeSet::new(),
            wake_retried: std::collections::BTreeSet::new(),
            conversation_untested_cli: std::collections::BTreeSet::new(),
            conversation_closing: std::collections::BTreeMap::new(),
            chat_allowed: conversation::allowed::Allowed::default(),
            chat_allowed_file: conversation::allowed::path(),
            conversation_requests: BTreeMap::new(),
            conversation_request_id: 0,
            conversation_barriers: BTreeMap::new(),
            conversation_histories: BTreeMap::new(),
            followed: Vec::new(),
            terminal_sends: terminal_sends::TerminalSends::default(),
            conversation_queues: BTreeMap::new(),
            conversation_recent: BTreeMap::new(),
            last_conversation_id: 0,
            conversation_clock: if cfg!(test) { || 0 } else { term::seconds_since_2020 },
            #[cfg(test)]
            followed_home: None,
            #[cfg(test)]
            pane_snapshots: Vec::new(),
            conversation_cache: None,
            conversation_cache_dirty: Default::default(),
            conversation_cache_writes: Default::default(),
            session_path: if cfg!(test) {
                PathBuf::new()
            } else {
                persist::path()
            },
            session_saved_ticket: 0,
            saves_in_flight: 0,
            conversation_runtimes: conversation::Registry::default(),
            conversation_history: conversation::history::Attachments::default(),
            spent: Vec::new(),
            turns: Vec::new(),
            usage_store: if cfg!(test) {
                usage_store::UsageStore::in_memory()
            } else {
                usage_store::UsageStore::open(
                    usage_store::UsageStore::default_path(),
                    term::unix_now(),
                )
            },
            closed_sessions: if cfg!(test) {
                closed_sessions::ClosedSessions::in_memory()
            } else {
                closed_sessions::ClosedSessions::open(
                    closed_sessions::ClosedSessions::default_path(),
                )
            },
            saved_workspaces: if cfg!(test) {
                workspaces::Workspaces::in_memory()
            } else {
                workspaces::Workspaces::open(workspaces::Workspaces::default_path())
            },
            unreaped: HashMap::new(),
            codex_busy: false,
            last_codex: crate::clock::ago(Duration::from_secs(3600)),
            effort_busy: false,
            last_effort: crate::clock::ago(Duration::from_secs(3600)),
            next_once: false,
            next_starter: None,
            starting_in_made_worktree: false,
            spare: None,
            spare_making: false,
            warm: None,
            adopt: None,
            adopted: None,
            last_vanished_check: crate::clock::ago(VANISHED_CHECK_EVERY - VANISHED_CHECK_FIRST),
            hook_drops_file: crate::hook_drops::file(),
            lost_reports_read: Instant::now(),
            repo_index: repo_index::Index::default(),
            panes_not_restored: 0,
            last_loss: None,
            losing_since: None,
            auto_undo: None,
            broken_parts: BTreeSet::new(),
        }
    }

    /// Run one background part of the daemon so that a bug in it cannot end the daemon, and with
    /// it every session it owns. A part that panics is turned off until the daemon restarts (it
    /// would only panic again each tick), and every window is told once.
    fn guarded(&mut self, part: &'static str, work: impl FnOnce(&mut Self)) {
        if self.broken_parts.contains(part) {
            return;
        }
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(self)));
        if let Err(panic) = outcome {
            tracing::error!("{part} panicked and is off until the service restarts: {}", panic_text(&*panic));
            self.broken_parts.insert(part);
            self.broadcast(
                |_| true,
                ServerMsg::Notice(format!(
                    "{part} stopped after an internal error; your sessions are not affected. Restart the service to turn it back on."
                )),
            );
        }
    }

    /// Handle one event, so that a bug in handling it cannot end the daemon. Unlike a background
    /// part, event handling is never turned off: the next event may well be handled fine.
    fn handle_guarded(&mut self, ev: Ev) {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.handle(ev)));
        if let Err(panic) = outcome {
            tracing::error!("handling an event panicked; the event was dropped: {}", panic_text(&*panic));
            self.dirty = true;
        }
    }

    async fn run(&mut self, mut rx: mpsc::Receiver<Ev>) {
        let mut tick = tokio::time::interval(TICK);
        loop {
            tokio::select! {
                Some(ev) = rx.recv() => {
                    self.handle_guarded(ev);
                    // Drain what else is queued before broadcasting state once.
                    for _ in 1..EVENTS_AT_ONCE {
                        let Ok(ev) = rx.try_recv() else { break };
                        self.handle_guarded(ev);
                    }
                }
                _ = tick.tick() => {
                    self.sync_scan_interval();
                    self.finish_closes();
                    self.finish_chat_closes();
                    self.close_ended_agents();
                    self.guarded("Starting waiting helpers", Self::start_waiting_helpers);
                    self.expire_warm();
                    self.guarded("Waking snoozed sessions", |d| d.wake_snoozed(term::unix_now()));
                    self.update_statuses();
                    self.settled_alerts();
                    self.guarded("Phone alerts", Self::phone_alerts);
                    self.guarded("Auto-continue", Self::auto_continue);
                    self.guarded("Plan limits", Self::drop_ended_limits);
                    self.guarded("Codex session reading", Self::poll_codex);
                    self.guarded("Effort reading", Self::poll_effort);
                    self.guarded("Following terminal agents' chats", Self::follow_tick);
                    self.guarded("Hook watching", Self::hook_watch_tick);
                    self.guarded("Lost hook reports", Self::note_lost_reports);
                    self.deliver_queued();
                    self.guarded("Usage saving", |d| d.usage_store.save_if_due(term::unix_now()));
                    self.guarded("Git status", Self::poll_git);
                    self.guarded("Secret expiry", Self::sweep_secrets);
                    self.guarded("Pull request polling", Self::poll_prs);
                    if self.last_vanished_check.elapsed() >= VANISHED_CHECK_EVERY {
                        self.last_vanished_check = Instant::now();
                        self.guarded("Worktree clean-up", Self::forget_vanished_worktrees);
                    }
                    self.guarded("Activity publishing", Self::publish_activity);
                    if self.last_save.elapsed() > SAVE_EVERY {
                        self.last_save = Instant::now();
                        self.persist(false);
                        self.save_conversation_caches();
                    }
                    if self.last_output_save.elapsed() > OUTPUT_SAVE_EVERY && !self.losing() {
                        self.last_output_save = Instant::now();
                        self.save_outputs(false);
                    }
                }
            }
            self.publish_conversation_news();
            self.note_conversation_status_times();
            if self.dirty {
                self.dirty = false;
                self.sync_scan_roots();
                for surface in [Surface::Terminal, Surface::Desktop] {
                    // A snapshot is built only for a surface with someone attached to read it.
                    let attached = |client: &Client| client.attach && client.surface == surface;
                    if !self.clients.values().any(attached) {
                        continue;
                    }
                    let snap = self.snapshot_for(surface);
                    self.publish_state(surface, snap);
                }
            }
            if self.should_exit() {
                tracing::info!("no panes left; exiting");
                // The user closed everything, so start fresh next time.
                persist::forget();
                self.usage_store.save_now(term::unix_now());
                self.closed_sessions.save_now();
                self.saved_workspaces.save_now();
                self.broadcast(|_| true, ServerMsg::Bye);
                tokio::time::sleep(Duration::from_millis(100)).await;
                let _ = std::fs::remove_file(ipc::pid_file());
                crate::restart::clear();
                std::process::exit(0);
            }
        }
    }

    fn activity(&self) -> crate::restart::Activity {
        let live = || {
            self.terms
                .values()
                .filter(|t| !t.spare && t.closing.is_none())
        };
        // A pane the host keeps running goes on mid-turn while the next daemon starts, as long
        // as that one will take it up (`restore.keep_running` still on).
        let cut = |status: Status| {
            live()
                .filter(|t| t.status == status && !(self.cfg.restore.keep_running && t.hosted()))
                .count()
        };
        let structured: Vec<_> = self
            .conversation_summaries()
            .into_iter()
            .filter(|c| c.native_term.is_none())
            .collect();
        crate::restart::Activity {
            pid: std::process::id(),
            version: env!("APP_VERSION").into(),
            sessions: live().count() + structured.len(),
            working: cut(Status::Working)
                + structured
                    .iter()
                    .filter(|c| c.status == Status::Working)
                    .count(),
            waiting: cut(Status::Blocked)
                + structured
                    .iter()
                    .filter(|c| c.status == Status::Blocked)
                    .count(),
        }
    }

    /// Note how many sessions are mid-turn, so a newer the app can decide whether replacing
    /// this server needs asking (it may speak a protocol this one doesn't).
    fn publish_activity(&mut self) {
        let activity = self.activity();
        if self.last_activity.as_ref() != Some(&activity) && !cfg!(test) {
            crate::restart::publish(&activity);
            self.last_activity = Some(activity);
        }
    }

    /// Starts a search for repositories on a blocking thread; its end comes back as
    /// `Ev::RepositoriesFound`. The caller has already marked the index as searching.
    /// The first one starts on the first question, so a daemon nobody asks never walks the home folder.
    fn search_repositories(&self) {
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            // A search that panics still answers (with nothing), or every later ask would wait on it forever.
            let found = std::panic::catch_unwind(repo_index::search_home).unwrap_or_default();
            let _ = tx.blocking_send(Ev::RepositoriesFound { found });
        });
    }

    /// The repositories panes run in, each with when a pane there last had output or input.
    fn running_repositories(&self) -> Vec<repo_index::Running> {
        let now = term::unix_now();
        self.terms
            .values()
            .filter_map(|term| {
                let head = term.head.as_ref()?;
                let idle = term.last_output.max(term.last_input).elapsed().as_secs();
                Some(repo_index::Running { root: head.main_root.clone(), last_active: now.saturating_sub(idle) })
            })
            .collect()
    }

    /// Look at git again on the next tick (something just changed it).
    fn poll_git_soon(&mut self) {
        self.last_git = crate::clock::ago(GIT_POLL_EVERY);
    }

    fn should_exit(&self) -> bool {
        // A window still showing the app (empty projects, the splash) keeps it open: closing
        // the last pane mustn't close the app under you.
        if !self.terms.is_empty()
            || !self.conversations.is_empty()
            || !self.pending_starts.is_empty()
            || self.pending_ops > 0
            || self.clients.values().any(|c| c.attach)
            || self.losing()
        {
            return false;
        }
        // Exit once the last pane is closed and no window is left, or if nobody ever started one.
        self.had_terms
            || (self.clients.is_empty() && self.empty_since.elapsed() > EXIT_WHEN_UNUSED_FOR)
    }

    /// Send the surface's clients what changed since the last state they got: only the panes
    /// that differ when the rest of the snapshot is the same, the whole snapshot otherwise, and
    /// nothing when nothing visible changed. Compared as encoded bytes, so no field is left out.
    /// Each message sent carries the surface's next revision, and why each pane it drops left.
    fn publish_state(&mut self, surface: Surface, mut snap: Snapshot) {
        let attached = |client: &Client| client.attach && client.surface == surface;
        let revision = self.revision_of(surface) + 1;
        snap.revision = revision;
        snap.removed = self.left_since_last_message(surface, &snap);
        let listed: BTreeSet<TermId> = snap.terms.keys().copied().collect();
        let Some(encoded) = SentState::encode(&snap) else {
            self.sent_state.remove(&surface);
            self.sent_revision.insert(surface, revision);
            self.note_listed(surface, listed);
            self.broadcast(attached, ServerMsg::State(snap));
            return;
        };
        let message = match self.sent_state.get(&surface) {
            Some(previous) if previous.rest == encoded.rest => {
                let changed: Vec<TermInfo> = snap
                    .terms
                    .iter()
                    .filter(|(id, _)| previous.terms.get(id) != encoded.terms.get(id))
                    .map(|(_, term)| term.clone())
                    .collect();
                let removed: Vec<TermId> = previous
                    .terms
                    .keys()
                    .filter(|id| !encoded.terms.contains_key(id))
                    .copied()
                    .collect();
                (!changed.is_empty() || !removed.is_empty())
                    .then_some(ServerMsg::TermsChanged {
                        changed,
                        removed,
                        reasons: snap.removed.clone(),
                        revision,
                    })
            }
            _ => Some(ServerMsg::State(snap)),
        };
        self.sent_state.insert(surface, encoded);
        if let Some(message) = message {
            self.sent_revision.insert(surface, revision);
            self.note_listed(surface, listed);
            self.broadcast(attached, message);
        }
    }

    /// The panes `surface` was last told of that `snap` no longer lists, and why each left.
    fn left_since_last_message(
        &self,
        surface: Surface,
        snap: &Snapshot,
    ) -> BTreeMap<TermId, RemovalReason> {
        self.listed
            .get(&surface)
            .into_iter()
            .flatten()
            .filter(|id| !snap.terms.contains_key(id))
            .map(|id| (*id, self.removal_reason(*id, surface)))
            .collect()
    }

    /// Why a pane is not in `surface`'s list. `Unknown` for one that ended with no reason
    /// recorded, or that is hidden by nothing named here: said, never guessed.
    fn removal_reason(&self, term: TermId, surface: Surface) -> RemovalReason {
        match self.terms.get(&term) {
            None => self.ended.get(&term).copied().unwrap_or(RemovalReason::Unknown),
            Some(t) if t.owner != surface => RemovalReason::Moved,
            Some(t) if t.closing.is_some() => RemovalReason::Closed,
            Some(t) if t.spare => RemovalReason::PutAway,
            Some(_) => RemovalReason::Unknown,
        }
    }

    /// A client attached and was sent `snap`: its panes are now ones the surface was told of.
    /// With another client of the surface still attached they are added, so a removal that
    /// client is owed still reaches it; with none, they replace a list nobody holds any more.
    fn note_attached(&mut self, client: ClientId, surface: Surface, snap: &Snapshot) {
        let mut listed: BTreeSet<TermId> = snap.terms.keys().copied().collect();
        let others = self
            .clients
            .iter()
            .any(|(id, c)| *id != client && c.attach && c.surface == surface);
        if others {
            listed.extend(self.listed.get(&surface).into_iter().flatten());
        }
        self.note_listed(surface, listed);
    }

    fn note_listed(&mut self, surface: Surface, listed: BTreeSet<TermId>) {
        self.listed.insert(surface, listed);
        let listed = &self.listed;
        self.ended
            .retain(|term, _| listed.values().any(|ids| ids.contains(term)));
    }

    /// Remember why a pane ended, for the surfaces that still list it.
    fn note_ended(&mut self, term: TermId, reason: RemovalReason) {
        if self.listed.values().any(|ids| ids.contains(&term)) {
            let reason = if self.stopping { RemovalReason::DaemonStopping } else { reason };
            self.ended.insert(term, reason);
        }
    }

    fn revision_of(&self, surface: Surface) -> u64 {
        self.sent_revision.get(&surface).copied().unwrap_or(0)
    }

    fn broadcast(&self, filter: impl Fn(&Client) -> bool, msg: ServerMsg) {
        for c in self.clients.values().filter(|c| {
            !c.rejected
                && filter(c)
                && c.structured.is_none_or(|owner| {
                    self.structured_current(owner)
                        && self.cfg.mcp.grants.iter().any(|grant| grant == "read")
                })
        }) {
            c.push(msg.clone());
        }
    }

    /// Let go of clients whose queue filled up; their connection closes and they can attach
    /// again.
    fn drop_lagging_clients(&mut self) {
        self.clients.retain(|id, c| {
            if c.behind.get() {
                tracing::warn!("client {id} fell too far behind; dropping it");
            }
            !c.behind.get()
        });
    }

    fn send(&self, client: ClientId, msg: ServerMsg) {
        if let Some(c) = self.clients.get(&client) {
            if (c.rejected
                || c.structured
                    .is_some_and(|owner| !self.structured_current(owner)))
                && !matches!(&msg, ServerMsg::Error(_) | ServerMsg::Bye)
            {
                c.push(ServerMsg::Error(
                    "Structured runtime identity is stale or rejected".into(),
                ));
                return;
            }
            if let ServerMsg::Error(error) = &msg {
                self.refusals.note(error);
            }
            c.push(msg);
        }
    }

    // ---- persistence ---------------------------------------------------------------

    /// The first palette colour no workspace is using (cycling once all are taken).
    fn free_color(&self) -> u8 {
        self.free_color_among(&[])
    }

    /// How many colours the workspace palette has (at least one).
    fn palette_len(&self) -> u8 {
        self.cfg.ui.workspace_colors.len().clamp(1, 255) as u8
    }

    /// The first of `wanted` (palette indexes; empty means the whole palette) that no workspace
    /// uses, else the first free colour of the whole palette, else cycling.
    fn free_color_among(&self, wanted: &[u8]) -> u8 {
        let n = self.palette_len();
        let free = |c: &u8| !self.workspaces.iter().any(|w| w.color == *c);
        wanted
            .iter()
            .copied()
            .filter(|c| *c < n)
            .find(free)
            .or_else(|| (0..n).find(free))
            .unwrap_or((self.workspaces.len() % n as usize) as u8)
    }

    fn poll_git(&mut self) {
        if self.git_busy || self.last_git.elapsed() < GIT_POLL_EVERY {
            return;
        }
        let chats = self.chat_folders();
        if self.workspaces.is_empty() && chats.is_empty() {
            return;
        }
        let panes: Vec<(TermId, PathBuf)> = self.terms.values().map(|t| (t.id, t.cwd.clone())).collect();
        self.git_busy = true;
        self.last_git = Instant::now();
        self.probe_repo_checks(self.terms.keys().copied().collect::<Vec<_>>());
        let dirs: Vec<(WsId, PathBuf)> = self
            .workspaces
            .iter()
            .map(|w| (w.id, w.cwd.clone()))
            .collect();
        let dir_of: HashMap<WsId, PathBuf> = dirs.iter().cloned().collect();
        let checkouts: Vec<PathBuf> = {
            let mut tops: Vec<PathBuf> = self
                .terms
                .values()
                .filter_map(|t| t.head.as_ref().map(|h| h.top.clone()))
                .collect();
            tops.sort();
            tops.dedup();
            tops
        };
        let tx = self.tx.clone();
        let stale_probes = self.stale_probes();
        let conversation_stale_probes = self.conversation_stale_probes();
        tokio::task::spawn_blocking(move || {
            // Sent however this ends: without it git is never asked again.
            let mut done = GitPoll { tx: tx.clone(), read: Vec::new() };
            // Off the loop: a folder on a network drive that went away answers when it likes.
            // One that does not answer is left as it was, and does not keep the rest waiting.
            let heads = panes.into_iter().filter_map(|(term, cwd)| {
                let seen = answering::look(&cwd, answering::ASKED_WITHIN)?;
                Some((term, cwd, seen.head))
            });
            let _ = tx.blocking_send(Ev::Heads(heads.collect()));
            let read = chats
                .iter()
                .filter_map(|folder| Some((folder.clone(), answering::look(folder, answering::ASKED_WITHIN)?.head)))
                .collect();
            let _ = tx.blocking_send(Ev::ChatHeads(chats, read));
            check_stale::report(&stale_probes, &tx);
            conversation::checks::report_stale(&conversation_stale_probes, &tx);
            let mut res: Vec<(WsId, Option<GitInfo>)> = dirs
                .into_iter()
                .map(|(id, dir)| (id, git::status(&dir)))
                .collect();
            // One worktree listing per repository, shared by its workspaces.
            let mut lists: HashMap<PathBuf, Vec<WorktreeEntry>> = HashMap::new();
            for (_, info) in res.iter_mut() {
                let Some(g) = info else { continue };
                let list = lists
                    .entry(g.root.clone())
                    .or_insert_with(|| git::list_worktrees(&g.root).unwrap_or_default());
                g.worktrees = list.clone();
            }
            for (id, info) in res.iter_mut() {
                let Some(g) = info.as_mut().filter(|g| g.linked) else {
                    continue;
                };
                if let (Some(base), Some(dir)) = (
                    g.worktrees
                        .iter()
                        .find(|e| e.main)
                        .map(|e| e.branch.clone()),
                    dir_of.get(id),
                ) {
                    g.ahead = git::ahead_of(dir, &base);
                }
            }
            done.read = res;
            drop(done);
            let diffs: HashMap<PathBuf, (u32, u32, u32)> = checkouts
                .into_iter()
                .filter_map(|dir| git::diff_counts(&dir).map(|counts| (dir, counts)))
                .collect();
            let _ = tx.blocking_send(Ev::Diffs(diffs));
        });
    }

    // ---- events --------------------------------------------------------------------

    fn handle(&mut self, ev: Ev) {
        self.drop_lagging_clients();
        match ev {
            Ev::Connected(id, tx, attach, surface, replays) => {
                let c = Client {
                    tx,
                    attach,
                    surface,
                    from: None,
                    structured: None,
                    rejected: false,
                    behind: std::cell::Cell::new(false),
                };
                if attach {
                    let snap = self.snapshot_for(surface);
                    self.note_attached(id, surface, &snap);
                    c.push(ServerMsg::State(snap));
                    // The next change goes out in full: a delta against what the others saw
                    // could skip something this client's snapshot has not got.
                    self.sent_state.remove(&surface);
                    if replays {
                        for t in self.terms.values().filter(|t| self.shown_to(t.id, surface)) {
                            c.push(ServerMsg::Replay {
                                term: t.id,
                                cols: t.cols,
                                rows: t.rows,
                                data: t.replay_for(surface),
                            });
                        }
                    }
                }
                self.clients.insert(id, c);
            }
            Ev::StructuredConnected {
                id,
                tx,
                attach,
                claim,
            } => {
                let owner = self
                    .conversation_runtimes
                    .authenticate(&claim)
                    .filter(|owner| self.conversation_generation_current(*owner));
                let Some(owner) = owner else {
                    self.clients.insert(
                        id,
                        Client {
                            tx,
                            attach: false,
                            surface: Surface::Terminal,
                            from: None,
                            structured: None,
                            rejected: true,
                            behind: std::cell::Cell::new(false),
                        },
                    );
                    self.send(
                        id,
                        ServerMsg::Error(
                            "Structured runtime identity is invalid or no longer live".into(),
                        ),
                    );
                    return;
                };
                let c = Client {
                    tx,
                    attach,
                    surface: Surface::Terminal,
                    from: None,
                    structured: Some(owner),
                    rejected: false,
                    behind: std::cell::Cell::new(false),
                };
                self.clients.insert(id, c);
                if attach {
                    if let Err(error) = self.may(id, Grant::Read, None) {
                        self.send(id, ServerMsg::Error(format!("{error:#}")));
                        if let Some(client) = self.clients.get_mut(&id) {
                            client.rejected = true;
                            client.attach = false;
                        }
                        return;
                    }
                    let snap = self.snapshot_for(Surface::Terminal);
                    self.note_attached(id, Surface::Terminal, &snap);
                    self.send(id, ServerMsg::State(snap));
                    self.sent_state.remove(&Surface::Terminal);
                    for term in self
                        .terms
                        .values()
                        .filter(|t| self.shown_to(t.id, Surface::Terminal))
                    {
                        self.send(
                            id,
                            ServerMsg::Replay {
                                term: term.id,
                                cols: term.cols,
                                rows: term.rows,
                                data: term.replay(),
                            },
                        );
                    }
                }
            }
            Ev::From(id, term, token) => {
                // Only with the pane's secret: anything else can't claim to be it.
                let ok = self
                    .terms
                    .get(&term)
                    .is_some_and(|t| term::same_secret(&t.token, &token));
                if let Some(c) = self.clients.get_mut(&id) {
                    // A wrong secret still marks it as from a pane (it gets a pane's default
                    // grants), never as you.
                    c.from = Some(if ok { term } else { TermId::MAX });
                }
            }
            Ev::Disconnected(id) => {
                self.conversation_history.detach(id);
                self.clients.remove(&id);
                self.withdraw_secret_requests(id);
                // The agent that asked went away (cancelled, killed): its question goes too.
                let gone: Vec<(TermId, Status)> = self
                    .questions
                    .iter()
                    .filter(|(_, c, _)| *c == id)
                    .map(|(q, _, s)| (q.term, *s))
                    .collect();
                if !gone.is_empty() {
                    self.questions.retain(|(_, c, _)| *c != id);
                    for (term, before) in gone {
                        self.set_status(term, before, "its question was withdrawn");
                    }
                    self.dirty = true;
                }
            }
            Ev::Conversation(event) => self.conversation_event(event),
            Ev::ConversationValidated { token, result } => {
                self.conversation_validated(token, result)
            }
            Ev::SessionSaved {
                ticket,
                text,
                result,
                barrier,
            } => {
                self.saves_in_flight = self.saves_in_flight.saturating_sub(1);
                if matches!(result, Ok(persist::SessionCommit::Committed))
                    && ticket >= self.session_saved_ticket
                {
                    self.session_saved_ticket = ticket;
                    self.last_saved = text;
                }
                self.conversation_save_completed(barrier, result);
            }
            Ev::FollowRead(done) => self.follow_read_done(*done),
            Ev::SavedHistory(saved) => self.saved_history_read(*saved),
            Ev::HookFolderChecked(done) => self.hook_checked(*done),
            Ev::ConversationStorage {
                id,
                revision,
                result,
            } => {
                if let Some(revision) = revision {
                    if self.conversation_cache_writes.get(&id) == Some(&revision) {
                        self.conversation_cache_writes.remove(&id);
                    }
                    if result.is_ok()
                        && self
                            .conversation_histories
                            .get(&id)
                            .is_some_and(|h| h.revision == revision)
                    {
                        self.conversation_cache_dirty.remove(&id);
                    }
                }
                if let Err(error) = result {
                    self.conversation_states.entry(id).or_default().error = Some(error.clone());
                    self.broadcast(|client| client.attach, ServerMsg::Error(error));
                }
                if revision.is_some_and(|revision| {
                    self.conversation_histories
                        .get(&id)
                        .is_some_and(|h| h.revision > revision)
                }) {
                    self.cache_conversation(id);
                }
            }
            Ev::ConversationChecksResolved {
                id,
                generation,
                run,
                resolved,
                tree,
            } => self.conversation_checks_resolved(id, generation, run, resolved, tree),
            Ev::ConversationCheckRan {
                id,
                generation,
                run,
                name,
                result,
            } => self.conversation_check_ran(id, generation, run, &name, result),
            Ev::ConversationChecksStale(found) => self.conversation_checks_went_stale(found),
            Ev::Msg(id, msg) => self.message(id, msg),
            Ev::Output(tid, data) => {
                let Some(t) = self.terms.get_mut(&tid) else {
                    return;
                };
                if t.output(&data) {
                    t.refresh_head();
                    self.dirty = true;
                }
                if std::mem::take(&mut t.parser.callbacks_mut().title_changed) {
                    self.dirty = true;
                }
                if !t.parser.callbacks().marks.is_empty() {
                    t.take_marks();
                    self.dirty = true;
                }
                if let Some(text) = t.parser.callbacks_mut().copied.take() {
                    self.broadcast(|c| c.attach, ServerMsg::Clipboard { term: tid, text });
                }
                // A bell from a pane you aren't looking at marks it until you do.
                if self
                    .terms
                    .get_mut(&tid)
                    .is_some_and(|t| std::mem::take(&mut t.parser.callbacks_mut().rang))
                {
                    let seen = self.focused_term() == Some(tid) && self.has_viewer();
                    if let Some(t) = self.terms.get_mut(&tid)
                        && !seen
                        && !t.bell
                        && t.closing.is_none()
                    {
                        t.bell = true;
                        self.dirty = true;
                    }
                }
                self.broadcast(
                    |c| c.attach && self.shown_to(tid, c.surface),
                    ServerMsg::Output { term: tid, data },
                );
            }
            Ev::Exited(tid) => {
                // A legacy sleeping agent's process was stopped on purpose; its pane stays.
                if self.terms.get(&tid).is_some_and(|t| t.asleep) {
                    return;
                }
                if self.terms.contains_key(&tid) {
                    self.note_loss();
                    self.await_pane_exit(tid);
                    self.remove_term(tid, RemovalReason::Exited);
                }
            }
            Ev::ProcessExited(tid, failed) => {
                self.pane_process_exited(tid, failed);
                if self.terms.contains_key(&tid) {
                    self.note_loss();
                    self.remove_term(tid, RemovalReason::Exited);
                }
            }
            Ev::Scan(found) => {
                let mut started = Vec::new();
                let mut agent_ended = false;
                let mut ended_mid_turn = Vec::new();
                for f in found {
                    let Some(t) = self.terms.get_mut(&f.term) else {
                        continue;
                    };
                    // The scan runs every second, and a snapshot for the clock alone would have
                    // every client rebuild its view twice a second with nothing else changed. The
                    // why popover shows the age in minutes, so a new minute is worth a snapshot.
                    let observed_at = term::unix_now();
                    if t.last_process / 60 != observed_at / 60 {
                        self.dirty = true;
                    }
                    t.last_process = observed_at;
                    // Redraw for memory only when it moved by a few MB.
                    if t.mem.abs_diff(f.mem) > 4 << 20 {
                        t.mem = f.mem;
                        self.dirty = true;
                    }
                    // And for CPU only when it moved by a few points: it never sits still.
                    if (t.cpu - f.cpu).abs() >= CPU_STEP {
                        t.cpu = f.cpu;
                        self.dirty = true;
                    }
                    if t.process != f.process && !f.process.is_empty() {
                        t.process = f.process;
                        self.dirty = true;
                    }
                    if f.claude_dir.is_some() && t.claude_dir != f.claude_dir {
                        t.claude_dir = f.claude_dir.clone();
                    }
                    if t.remote != f.remote {
                        t.remote = f.remote;
                        self.dirty = true;
                    }
                    if !t.cwd_reported
                        && let Some(c) = f.cwd.filter(|c| *c != t.cwd && answering::is_dir(c))
                    {
                        t.cwd = c;
                        t.refresh_head();
                        self.dirty = true;
                    }
                    // One scan that finds no agent where there was one is not the agent leaving:
                    // a read of the process table can miss a process for a moment, and taking
                    // that as an exit dropped the pane's agent, its session and the chat that
                    // follows it. Only several scans in a row say it is gone; an agent that
                    // really ended has usually said so itself by then (`HookStatus::Gone`).
                    if t.agent.is_some() && f.agent.is_none() {
                        t.agent_missed = t.agent_missed.saturating_add(1);
                        if t.agent_missed < AGENT_MISSING_SCANS {
                            continue;
                        }
                    }
                    t.agent_missed = 0;
                    // Hooks own live sessions, not processes that have exited. Allow the
                    // process scanner to catch up to a newly loaded native integration.
                    let mut hook_expired = false;
                    if t.hooked && t.agent.is_some() {
                        if t.agent == f.agent {
                            t.hooked_process_seen = true;
                            continue;
                        }
                        let custom = !self
                            .agents
                            .iter()
                            .any(|a| Some(&a.name) == t.agent.as_ref());
                        if custom
                            || (!t.hooked_process_seen
                                && t.last_hook_at
                                    .is_some_and(|at| at.elapsed() < INTEGRATION_STARTUP_GRACE))
                        {
                            continue;
                        }
                        t.hooked = false;
                        t.hooked_process_seen = false;
                        t.subagents.clear();
                        t.done_held = None;
                        t.alert_due = None;
                        t.progress_off = None;
                        t.screen_blocked_from = None;
                        hook_expired = true;
                    }
                    // A sleeping agent has no process to find. It's still that agent: without
                    // this it turned into a terminal, and woke as a bare shell.
                    if t.asleep {
                        continue;
                    }
                    // Only a shell runs in a pane whose start is held; what it will be, and
                    // that it works, is the hold's to say until it starts.
                    if t.waiting.is_some() {
                        continue;
                    }
                    // A conversation pane's agent and exact session are assigned by the
                    // daemon when it starts the provider. Process-name detection is only a
                    // best-effort status signal; for example Codex can appear as `node`.
                    if t.conversation_id.is_some() && t.agent != f.agent {
                        continue;
                    }
                    // Started as this agent (woken, moved, restored) and its process isn't up
                    // yet: it is still that agent, not a shell that lost its name and its
                    // conversation.
                    if !hook_expired
                        && f.agent.is_none()
                        && t.agent.is_some()
                        && t.born.elapsed() < AGENT_SHOWS_WITHIN
                    {
                        continue;
                    }
                    if t.agent != f.agent {
                        if t.agent.is_none() && f.agent.is_some() {
                            // Where the agent really runs, even if the shell never said.
                            if let Some(c) = f.agent_cwd.clone().filter(|c| answering::is_dir(c)) {
                                t.cwd = c;
                                t.refresh_head();
                                // The shell's process folder is stale (PowerShell never moves
                                // it); don't let the next scan put it back.
                                t.cwd_reported = true;
                            }
                            started.push(f.term);
                        }
                        // An agent gone from its process tree mid-turn crashed or was killed:
                        // say so, or the pane quietly turns into a shell and nobody is told.
                        if f.agent.is_none()
                            && matches!(t.status, Status::Working | Status::Blocked)
                            && let Some(agent) = t.agent.clone()
                        {
                            ended_mid_turn.push((t.id, agent, t.status));
                        }
                        let new = if f.agent.is_some() {
                            Status::Idle
                        } else {
                            Status::None
                        };
                        // Written while the pane still names the agent that went, and once it
                        // names the one that started, so the log says which.
                        if f.agent.is_none() {
                            t.write_status(new, "");
                        }
                        t.last_turn_end = Instant::now();
                        if f.agent.is_none() {
                            t.session = None;
                            t.summary.clear();
                            agent_ended = true;
                            // An agent that left without saying so (killed, crashed, a resume that
                            // found nothing) leaves the same bare shell as one that said it: the
                            // pane it was started as ends with it, unless an agent is back or
                            // someone types (`Daemon::close_ended_agents`).
                            if t.agent.is_some()
                                && t.conversation_id.is_none()
                                && t.owner == Surface::Desktop
                                && t.began_as_agent
                                && !t.popup
                                && !t.spare
                            {
                                t.agent_ended.get_or_insert(Instant::now());
                            }
                        }
                        // Follow-ups were queued for the agent that went: never for the next.
                        if t.agent.is_some() && !t.queue.is_empty() {
                            tracing::info!("pane {}: dropped {} follow-up(s) queued for an agent that ended", t.id, t.queue.len());
                            t.queue.clear();
                            t.queue_sent = None;
                        }
                        t.agent = f.agent;
                        if t.agent.is_some() {
                            t.write_status(new, "process: an agent started");
                        }
                        t.hooked = false;
                        self.dirty = true;
                    }
                }
                if agent_ended {
                    self.note_loss();
                }
                for (term, agent, was) in ended_mid_turn {
                    let doing = if was == Status::Blocked { "waiting for you" } else { "working" };
                    tracing::warn!("pane {term}: {agent} exited while it was {doing}");
                    self.broadcast(
                        |_| true,
                        ServerMsg::Notice(format!(
                            "{agent} in pane {term} exited while it was {doing}: it may have crashed"
                        )),
                    );
                }
                if self.cfg.auto_workspace {
                    for term in started {
                        self.auto_workspace(term);
                    }
                }
            }
            Ev::Git(results) => {
                self.git_busy = false;
                for (id, info) in results {
                    if let Some(w) = self.workspaces.iter_mut().find(|w| w.id == id)
                        && w.git != info
                    {
                        w.git = info;
                        self.dirty = true;
                    }
                }
            }
            Ev::Heads(heads) => {
                for (id, cwd, head) in heads {
                    // A pane that moved meanwhile has read its own.
                    if let Some(t) = self.terms.get_mut(&id)
                        && t.cwd == cwd
                        && t.head != head
                    {
                        t.head = head;
                        self.dirty = true;
                    }
                }
            }
            Ev::ChatHeads(folders, read) => self.dirty |= self.chat_heads.polled(&folders, read),
            Ev::OutputsUnsaved(terms) => self.outputs_unsaved(&terms),
            Ev::Diffs(counts) => {
                if self.diff_counts != counts {
                    self.diff_counts = counts;
                    self.dirty = true;
                }
            }
            Ev::Prs(reads) => self.prs_read(reads),
            Ev::WorktreeCreated {
                client,
                branch,
                cmd,
                split,
                by,
                set_up,
                result,
            } => {
                // The repo's own setup comes first (an install, a .env), so what starts in the
                // new worktree starts with it ready, not halfway through. A spare was set up
                // when it was made.
                if !set_up
                    && let Ok((path, _)) = &result
                    && !self.adopted.as_ref().is_some_and(|a| same_path(a, path))
                    && let Some(job) = self.creation_hook(path)
                {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    self.send(
                        client,
                        ServerMsg::Notice(format!(
                            "setting up {name} before anything starts in it"
                        )),
                    );
                    let tx = self.tx.clone();
                    tokio::task::spawn_blocking(move || {
                        let _ = tx.blocking_send(Ev::HookRan(job()));
                        let _ = tx.blocking_send(Ev::WorktreeCreated {
                            client,
                            branch,
                            cmd,
                            split,
                            by,
                            set_up: true,
                            result,
                        });
                    });
                    return;
                }
                self.pending_ops -= 1;
                self.next_starter = by;
                self.starting_in_made_worktree = true;
                let as_pane = split.filter(|t| self.terms.contains_key(t));
                let opened = result.map_err(anyhow::Error::msg).and_then(|(path, repo)| {
                    match as_pane {
                        // Beside the pane it was asked from, in the same workspace.
                        Some(term) => {
                            let dir = if self.terms.get(&term).is_some_and(|t| t.cols >= 100) {
                                crate::layout::Dir::Right
                            } else {
                                crate::layout::Dir::Down
                            };
                            self.command(
                                client,
                                Command::Split {
                                    term,
                                    dir,
                                    cmd,
                                    cwd: Some(path.clone()),
                                },
                            )?;
                        }
                        None => {
                            let _ = &repo;
                            self.command(
                                client,
                                Command::NewWorkspace {
                                    cwd: Some(path.clone()),
                                    name: None,
                                    cmd,
                                },
                            )?;
                        }
                    }
                    Ok(path)
                });
                self.next_starter = None;
                self.starting_in_made_worktree = false;
                if let Ok(p) = &opened {
                    self.made_worktrees.push(p.clone());
                    if self.adopted.as_ref().is_some_and(|a| same_path(a, p)) {
                        self.adopted = None;
                    }
                }
                match opened {
                    Ok(path) => {
                        if as_pane.is_none()
                            && let Some(w) = self.workspaces.last_mut()
                        {
                            w.worktree = true;
                        }
                        self.poll_git_soon();
                        self.send(
                            client,
                            ServerMsg::Notice(format!("worktree {branch} at {}", path.display())),
                        );
                        self.send(client, ServerMsg::Reply(Reply::Ok));
                    }
                    Err(e) => self.send(client, ServerMsg::Error(format!("{e:#}"))),
                }
                self.dirty = true;
            }
            Ev::ChatWorktreeCreated {
                client,
                settings,
                branch,
                set_up,
                result,
            } => self.chat_worktree_created(client, settings, branch, set_up, result),
            Ev::ConversationForkMade { client, settings, result } => self.conversation_fork_made(client, settings, result),
            Ev::BranchWorktreeMade {
                client,
                set_up,
                result,
            } => self.branch_worktree_made(client, set_up, result),
            Ev::ClosedSessionReady { client, cmd, result } => {
                self.closed_session_ready(client, cmd, result)
            }
            Ev::AgentWorktreeMade { client, result } => {
                self.pending_ops -= 1;
                match result {
                    Ok(path) => {
                        if let Some(top) = answering::head(&path).map(|h| h.top) {
                            self.worktree_hook(&top, true);
                            self.made_worktrees.push(top);
                        }
                        self.poll_git_soon();
                        self.send(
                            client,
                            ServerMsg::Reply(Reply::Text(path.to_string_lossy().into_owned())),
                        );
                    }
                    Err(e) => self.send(client, ServerMsg::Error(e)),
                }
                self.dirty = true;
            }
            Ev::HookRan(msg) => self.broadcast(|_| true, ServerMsg::Notice(msg)),
            Ev::HookChecked {
                msg,
                verdict,
                chain,
                nested,
            } => {
                // An agent the pane's agent ran (a headless `claude -p`) says its own session
                // started and ended. Taken for the pane's, that moved the pane to the nested
                // session and then said the agent was gone, so the chat stopped showing the real
                // conversation. Its reports are not the pane's: the pane's agent says what it does.
                if nested {
                    if let ClientMsg::Hook { term, event, .. } = &msg {
                        tracing::debug!("pane {term}: ignoring {event} from an agent its agent started");
                    }
                    return;
                }
                self.apply_hook(msg, verdict, chain)
            }
            Ev::ChecksResolved {
                term,
                run,
                resolved,
                tree,
            } => self.checks_resolved(term, run, resolved, tree),
            Ev::CheckRan {
                term,
                run,
                name,
                result,
            } => self.check_ran(term, run, &name, result),
            Ev::ChecksStale(found) => self.checks_went_stale(found),
            Ev::RepoChecksFound(found) => self.repo_checks_found(found),
            Ev::CheckOutputsUnsaved(terms) => self.check_outputs_unsaved(&terms),
            Ev::SpareMade(repo, result) => {
                self.spare_making = false;
                match result {
                    Ok((path, _)) => {
                        save_spare(Some(&path));
                        self.worktree_hook(&path, true);
                        let cmd = self.cfg.worktree.prewarm.clone();
                        let (cols, rows) = self.guess_size();
                        match self.spawn(Some(&cmd), &path, cols, rows) {
                            Ok(term) => {
                                if let Some(t) = self.terms.get_mut(&term) {
                                    t.spare = true;
                                }
                                self.spare = Some((repo, path, term));
                            }
                            Err(e) => {
                                tracing::warn!("prewarm: {e:#}");
                                tokio::task::spawn_blocking(move || drop_spare_dir(&path));
                            }
                        }
                    }
                    Err(e) => tracing::warn!("prewarm: {e}"),
                }
            }
            Ev::WorktreeList { client, result } => match result {
                Ok(list) => self.send(client, ServerMsg::Reply(Reply::Worktrees(list))),
                Err(e) => self.send(client, ServerMsg::Error(e)),
            },
            Ev::WorktreeStandingReady { client, result } => match result {
                Ok(standing) => {
                    self.send(client, ServerMsg::Reply(Reply::WorktreeStanding(standing)))
                }
                Err(e) => self.send(client, ServerMsg::Error(e)),
            },
            Ev::SearchReady { client, hits } => {
                self.send(client, ServerMsg::Reply(Reply::Search(hits)));
            }
            Ev::FoldersReady {
                client,
                tag,
                listing,
            } => self.send(client, ServerMsg::Reply(Reply::Folders { tag, listing })),
            Ev::HelperReadReady { client, result } => match result {
                Ok(record) => self.send(client, ServerMsg::Reply(Reply::HelperRead(record))),
                Err(e) => self.send(client, ServerMsg::Error(e)),
            },
            Ev::SpecialistsReady { client, list } => {
                self.send(client, ServerMsg::Reply(Reply::Specialists(list)));
            }
            Ev::CloneReady {
                client,
                tag,
                outcome,
            } => self.send(client, ServerMsg::Reply(Reply::Cloned { tag, outcome })),
            Ev::CloneProgress {
                client,
                tag,
                phase,
                percent,
            } => self.send(
                client,
                ServerMsg::Reply(Reply::CloneProgress { tag, phase, percent }),
            ),
            Ev::GitHubAccountsReady {
                client,
                tag,
                report,
            } => self.send(client, ServerMsg::Reply(Reply::GitHubAccounts { tag, report })),
            Ev::PullRequestsListed { folder, answer } => {
                for (client, tag) in self.pr_lists.finished(&folder, &answer, Instant::now()) {
                    self.send(client, ServerMsg::Reply(Reply::PullRequests { tag, answer: answer.clone() }));
                }
            }
            Ev::Answered { client, reply } => self.send(client, ServerMsg::Reply(reply)),
            Ev::SavedConversationsReady { client, tag, found } => {
                self.send(client, ServerMsg::Reply(Reply::SavedConversations { tag, found }));
            }
            Ev::RepositoriesFound { found } => {
                let waiting = self.repo_index.finished(found, term::unix_now());
                if !waiting.is_empty() {
                    let found = self.repo_index.view(&self.running_repositories());
                    for (client, tag) in waiting {
                        self.send(client, ServerMsg::Reply(Reply::Repositories { tag, found: found.clone() }));
                    }
                }
            }
            Ev::SideAnswerReady { client, tag, answer } => {
                self.send(client, ServerMsg::Reply(Reply::SideAnswer { tag, answer }));
            }
            Ev::RepoReady {
                client,
                tag,
                result,
            } => match result {
                Ok(reply) => self.send(client, ServerMsg::Reply(Reply::Repo { tag, reply })),
                Err(e) => self.send(client, ServerMsg::Error(e)),
            },
            Ev::ConversationDiffReady {
                client,
                id,
                generation,
                result,
            } => {
                if !self.clients.contains_key(&client) {
                    return;
                }
                if !self.conversations.iter().any(|conversation| {
                    conversation.id == id && conversation.generation == generation
                }) {
                    self.send(
                        client,
                        ServerMsg::Error("Conversation changed while reading its diff".into()),
                    );
                    return;
                }
                match result {
                    Ok(diff) => self.send(client, ServerMsg::Reply(Reply::ConversationDiff(diff))),
                    Err(error) => self.send(client, ServerMsg::Error(error)),
                }
            }
            Ev::ConversationFilesReady {
                client,
                id,
                generation,
                result,
            } => {
                if !self.clients.contains_key(&client) {
                    return;
                }
                if !self.conversations.iter().any(|conversation| {
                    conversation.id == id && conversation.generation == generation
                }) {
                    self.send(
                        client,
                        ServerMsg::Error("Conversation changed while reading project files".into()),
                    );
                    return;
                }
                match result {
                    Ok(ConversationFileResponse::Entries(entries)) => {
                        self.send(client, ServerMsg::Reply(Reply::ConversationFiles(entries)))
                    }
                    Ok(ConversationFileResponse::Content(content)) => {
                        self.send(client, ServerMsg::Reply(Reply::ConversationFile(content)))
                    }
                    Err(error) => self.send(client, ServerMsg::Error(error)),
                }
            }
            Ev::MoveReady {
                client,
                term,
                branch,
                result,
            } => {
                self.pending_ops -= 1;
                match result {
                    Ok((path, _)) => {
                        self.made_worktrees.push(path.clone());
                        self.worktree_hook(&path, true);
                        if let Some(t) = self.terms.get_mut(&term) {
                            t.pending_move = Some(path.clone());
                        }
                        self.poll_git_soon();
                        self.send(
                            client,
                            ServerMsg::Notice(format!(
                                "Worktree `{branch}` is ready at {}. Finish this turn; {APP_COMMAND} then restarts you there, in this same conversation, and every later edit happens in that folder.",
                                path.display()
                            )),
                        );
                        self.send(client, ServerMsg::Reply(Reply::Ok));
                    }
                    Err(e) => self.send(client, ServerMsg::Error(e)),
                }
                self.dirty = true;
            }
            Ev::WorktreeAutoRemoved {
                client,
                path,
                result,
            } => {
                self.pending_ops -= 1;
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let msg = match &result {
                    Removal::Removed { with_branch: true } => {
                        format!("removed worktree {name} and its merged branch")
                    }
                    Removal::Removed { with_branch: false } => {
                        format!("removed worktree {name} (its branch is kept)")
                    }
                    Removal::Kept(why) | Removal::Unmerged(why) => {
                        format!("kept worktree {name}: {why}")
                    }
                };
                // The daemon log is the only record of why a folder went, or stayed.
                tracing::info!("{msg} ({}) after its last pane was closed", path.display());
                match result {
                    Removal::Unmerged(why) => {
                        self.send(client, ServerMsg::AskRemoveWorktree { path, name, why })
                    }
                    Removal::Removed { .. } | Removal::Kept(_) => {
                        self.send(client, ServerMsg::Notice(msg))
                    }
                }
                self.dirty = true;
            }
            Ev::WorktreesVanished { gone } => {
                self.made_worktrees
                    .retain(|m| !gone.iter().any(|g| same_path(g, m)));
            }
            Ev::WorktreesTidied {
                client,
                removed,
                kept,
                answer_each,
            } => {
                self.pending_ops -= 1;
                if answer_each {
                    self.send(client, ServerMsg::Reply(tidied_answer(removed, kept)));
                } else {
                    self.send(client, ServerMsg::Notice(tidied_note(&removed, &kept)));
                    self.send(client, ServerMsg::Reply(Reply::Ok));
                }
                self.poll_git_soon();
                self.dirty = true;
            }
            Ev::CodexUsage { facts, limits } => self.codex_usage(facts, limits),
            Ev::AgentEffort(found) => self.agent_effort(found),
            Ev::WorktreeRemoved {
                client,
                path,
                result,
            } => {
                self.pending_ops -= 1;
                match result {
                    Ok(()) => {
                        self.send(
                            client,
                            ServerMsg::Notice(format!("removed worktree {}", path.display())),
                        );
                        self.send(client, ServerMsg::Reply(Reply::Ok));
                    }
                    Err(e) => self.send(client, ServerMsg::Error(e)),
                }
            }
        }
    }

    fn message(&mut self, client: ClientId, msg: ClientMsg) {
        if self
            .clients
            .get(&client)
            .is_some_and(|client| client.rejected)
        {
            self.send(
                client,
                ServerMsg::Error("Structured runtime identity was rejected".into()),
            );
            return;
        }
        if let Some(owner) = self
            .clients
            .get(&client)
            .and_then(|client| client.structured)
            && !self.structured_current(owner)
        {
            self.send(
                client,
                ServerMsg::Error("Structured runtime identity is stale or revoked".into()),
            );
            return;
        }
        if matches!(msg, ClientMsg::Input { .. } | ClientMsg::Command(_)) {
            self.last_used = Some(client);
        }
        if self
            .clients
            .get(&client)
            .is_some_and(|client| client.structured.is_some())
        {
            let allowed = match &msg {
                ClientMsg::Query(_) => self.may(client, Grant::Read, None),
                ClientMsg::Resize { .. } => self.may(client, Grant::Write, None),
                ClientMsg::Hook { .. } | ClientMsg::Usage { .. } => Err(anyhow::anyhow!(
                    "Structured callers cannot report pane status or usage"
                )),
                _ => Ok(()),
            };
            if let Err(error) = allowed {
                self.send(client, ServerMsg::Error(format!("{error:#}")));
                return;
            }
        }
        match msg {
            ClientMsg::Hello { .. } => {}
            ClientMsg::WantReplay { term } => {
                let Some(surface) = self
                    .clients
                    .get(&client)
                    .filter(|c| c.attach)
                    .map(|c| c.surface)
                else {
                    return;
                };
                if let Err(error) = self.may(client, Grant::Read, Some(term)) {
                    self.send(client, ServerMsg::Error(format!("{error:#}")));
                    return;
                }
                if let Some(t) = self.terms.get(&term).filter(|t| t.owner == surface) {
                    let replay = ServerMsg::Replay {
                        term,
                        cols: t.cols,
                        rows: t.rows,
                        data: t.replay_for(surface),
                    };
                    self.send(client, replay);
                }
            }
            ClientMsg::Input { term, data } => {
                // Typing into another pane needs write; into one that's asking, respond.
                let asking = self
                    .terms
                    .get(&term)
                    .is_some_and(|t| t.status == Status::Blocked);
                if let Err(e) = self
                    .may_use_terminal(client, term)
                    .and_then(|_| self.may(client, Grant::Write, Some(term)))
                    .and_then(|_| {
                        if asking {
                            self.may(client, Grant::Respond, Some(term))
                        } else {
                            Ok(())
                        }
                    })
                {
                    self.send(client, ServerMsg::Error(format!("{e:#}")));
                    return;
                }
                match self.keeps_for_waiting(client, term, &data) {
                    Ok(true) => return,
                    Ok(false) => {}
                    Err(e) => {
                        self.send(client, ServerMsg::Error(format!("{e:#}")));
                        return;
                    }
                }
                if self.terms.get(&term).is_some_and(|t| t.asleep) {
                    // Wake it, and hand over what was typed once it's ready.
                    if let Some(new) = self.wake(term)
                        && let Some(t) = self.terms.get_mut(&new)
                    {
                        t.pending_input = Some((data, Instant::now() + Duration::from_secs(8)));
                    }
                } else {
                    let one_shot = self.clients.get(&client).is_some_and(|c| !c.attach);
                    if let Some(t) = self.terms.get_mut(&term) {
                        t.input(&data);
                        if one_shot {
                            watch_typed_enter(t, &data);
                        }
                    }
                }
            }
            ClientMsg::Resize { term, cols, rows } => {
                if let Err(e) = self.may_use_terminal(client, term) {
                    self.send(client, ServerMsg::Error(format!("{e:#}")));
                    return;
                }
                if let Some(t) = self.terms.get_mut(&term)
                    && (t.cols, t.rows) != (cols, rows)
                {
                    t.resize(cols, rows);
                    self.dirty = true;
                }
            }
            ClientMsg::Hook {
                term,
                ref token,
                pid,
                ..
            } => {
                // Only the pane's own processes may report its status. They carry its secret;
                // when the chain can be traced it must also lead back to the pane, so a desktop
                // app that inherited the pane's environment still can't. The chain is walked on
                // the hook thread (it's slow on Windows), in arrival order.
                let Some(pane) = self.terms.get(&term) else {
                    return;
                };
                if !term::same_secret(&pane.token, token) {
                    tracing::info!("ignoring a status report for pane {term} without its secret");
                    return;
                }
                let job = HookJob {
                    root: pane.pid.filter(|_| pid != 0),
                    pid,
                    known: pane.trusted.clone(),
                    msg,
                };
                if self.hook_jobs.send(job).is_err() {
                    tracing::error!("the hook thread is gone; status reports are lost");
                }
            }
            ClientMsg::Usage {
                term,
                token,
                usage,
                limits,
            } => {
                if self
                    .terms
                    .get(&term)
                    .is_some_and(|t| term::same_secret(&t.token, &token))
                {
                    self.report_usage(term, usage, limits);
                }
            }
            ClientMsg::Command(cmd) => {
                if let Err(e) = self.may_command(client, &cmd) {
                    self.send(client, ServerMsg::Error(format!("{e:#}")));
                    return;
                }
                match self.command(client, cmd) {
                    Ok(true) => self.send(client, ServerMsg::Reply(Reply::Ok)),
                    Ok(false) => {} // answered when the background work finishes
                    Err(e) => self.send(client, ServerMsg::Error(format!("{e:#}"))),
                }
                self.dirty = true;
            }
            ClientMsg::Query(q) => {
                let reply = match q {
                    Query::List
                        if self
                            .clients
                            .get(&client)
                            .is_some_and(|client| client.structured.is_some())
                            && self.may(client, Grant::Read, None).is_err() =>
                    {
                        ServerMsg::Error("Structured runtime lacks the read grant".into())
                    }
                    Query::ConversationRead { id, cursor, limit } => {
                        if let Err(error) = self.conversation_read(client, id, cursor, limit) {
                            self.send(client, ServerMsg::Error(format!("{error:#}")));
                        }
                        return;
                    }
                    Query::ConversationDiff { id, generation } => {
                        if let Err(error) = self.may(client, Grant::Read, None) {
                            self.send(client, ServerMsg::Error(format!("{error:#}")));
                            return;
                        }
                        let Some(conversation) =
                            self.conversations.iter().find(|item| item.id == id)
                        else {
                            self.send(client, ServerMsg::Error("No such conversation".into()));
                            return;
                        };
                        if conversation.generation != generation {
                            self.send(
                                client,
                                ServerMsg::Error("Conversation diff request is stale".into()),
                            );
                            return;
                        }
                        let dir = conversation
                            .binding
                            .worktree
                            .as_ref()
                            .unwrap_or(&conversation.binding.cwd)
                            .clone();
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let result =
                                git::conversation_diff(&dir).map_err(|error| format!("{error:#}"));
                            let _ = tx.blocking_send(Ev::ConversationDiffReady {
                                client,
                                id,
                                generation,
                                result,
                            });
                        });
                        return;
                    }
                    query @ Query::ConversationFiles { .. }
                    | query @ Query::ConversationFileRead { .. } => {
                        let (id, generation, path, list) = match query {
                            Query::ConversationFiles {
                                id,
                                generation,
                                path,
                            } => (id, generation, path, true),
                            Query::ConversationFileRead {
                                id,
                                generation,
                                path,
                            } => (id, generation, Some(path), false),
                            _ => unreachable!(),
                        };
                        if let Err(error) = self.may(client, Grant::Read, None) {
                            self.send(client, ServerMsg::Error(format!("{error:#}")));
                            return;
                        }
                        let Some(conversation) =
                            self.conversations.iter().find(|item| item.id == id)
                        else {
                            self.send(client, ServerMsg::Error("No such conversation".into()));
                            return;
                        };
                        if conversation.generation != generation {
                            self.send(
                                client,
                                ServerMsg::Error("Conversation file request is stale".into()),
                            );
                            return;
                        }
                        let dir = conversation
                            .binding
                            .worktree
                            .as_ref()
                            .unwrap_or(&conversation.binding.cwd)
                            .clone();
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let result = if list {
                                git::conversation_files(&dir, path.as_deref())
                                    .map(ConversationFileResponse::Entries)
                                    .map_err(|error| format!("{error:#}"))
                            } else {
                                git::conversation_file(&dir, path.as_deref().unwrap_or_default())
                                    .map(ConversationFileResponse::Content)
                                    .map_err(|error| format!("{error:#}"))
                            };
                            let _ = tx.blocking_send(Ev::ConversationFilesReady {
                                client,
                                id,
                                generation,
                                result,
                            });
                        });
                        return;
                    }
                    Query::ConversationTerminalScreen { id, generation } => {
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) {
                            self.send(
                                client,
                                ServerMsg::Error(
                                    "Only a human client can view a native conversation terminal"
                                        .into(),
                                ),
                            );
                            return;
                        }
                        if let Err(error) = self.may(client, Grant::Read, None) {
                            self.send(client, ServerMsg::Error(format!("{error:#}")));
                            return;
                        }
                        let screen = self.conversation_terminal_screen(id, generation);
                        match screen {
                            Ok(screen) => ServerMsg::Reply(Reply::Text(screen)),
                            Err(error) => ServerMsg::Error(format!("{error:#}")),
                        }
                    }
                    Query::ConversationTerminalReplay { id, generation } => {
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) {
                            self.send(
                                client,
                                ServerMsg::Error(
                                    "Only a human client can view a native conversation terminal"
                                        .into(),
                                ),
                            );
                            return;
                        }
                        if let Err(error) = self.may(client, Grant::Read, None) {
                            self.send(client, ServerMsg::Error(format!("{error:#}")));
                            return;
                        }
                        match self.conversation_terminal_replay(id, generation) {
                            Ok(replay) => ServerMsg::Reply(Reply::TerminalReplay(replay)),
                            Err(error) => ServerMsg::Error(format!("{error:#}")),
                        }
                    }
                    Query::TerminalScreen { .. } | Query::TerminalReplay { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can view a terminal this way".into())
                    }
                    Query::TerminalScreen { term } => match self
                        .may_use_terminal(client, term)
                        .and_then(|()| self.may(client, Grant::Read, Some(term)))
                        .and_then(|()| self.pane_screen(term))
                    {
                        Ok(screen) => ServerMsg::Reply(Reply::Text(screen)),
                        Err(error) => ServerMsg::Error(format!("{error:#}")),
                    },
                    Query::TerminalReplay { term } => match self
                        .may_use_terminal(client, term)
                        .and_then(|()| self.may(client, Grant::Read, Some(term)))
                        .and_then(|()| self.pane_replay(term))
                    {
                        Ok(replay) => ServerMsg::Reply(Reply::TerminalReplay(replay)),
                        Err(error) => ServerMsg::Error(format!("{error:#}")),
                    },
                    Query::PaneSearch { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can search terminals".into())
                    }
                    Query::UsageReport { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can read usage".into())
                    }
                    Query::WorktreeStanding { .. } if self.client_is_agent(client) => {
                        ServerMsg::Error("Only a human client can read where a worktree stands".into())
                    }
                    Query::WorktreeStanding { repo, folder } => {
                        let inactive_after = self.cfg.worktree.inactive_days;
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let result = worktree_standing(&repo, &folder, inactive_after);
                            let _ = tx.blocking_send(Ev::WorktreeStandingReady { client, result });
                        });
                        return;
                    }
                    Query::ClosedSessions if self.client_is_agent(client) => {
                        ServerMsg::Error("Only a human client can read the closed sessions".into())
                    }
                    Query::ClosedSessions => {
                        ServerMsg::Reply(Reply::ClosedSessions(self.closed_sessions.list().to_vec()))
                    }
                    Query::Workspace { .. } if self.client_is_agent(client) => {
                        ServerMsg::Error("Only a human client can read a project's open sessions".into())
                    }
                    Query::Workspace { project } => {
                        ServerMsg::Reply(Reply::Workspace(self.saved_workspaces.get(&project)))
                    }
                    Query::AllowedCommands if self.client_is_agent(client) => {
                        ServerMsg::Error("Only a human client can read the approved commands".into())
                    }
                    Query::AllowedCommands => {
                        // The file is shared by every daemon, so it is read as it is now.
                        match conversation::allowed::Allowed::load(&self.chat_allowed_file) {
                            Ok(fresh) => self.chat_allowed = fresh,
                            Err(e) => tracing::warn!("chat allowed commands: {e:#}"),
                        }
                        ServerMsg::Reply(Reply::AllowedCommands(
                            self.chat_allowed
                                .rules
                                .iter()
                                .map(|rule| crate::protocol::AllowedCommand {
                                    project: rule.project.clone(),
                                    command: rule.command.clone(),
                                    command_sha256: rule.command_sha256.clone(),
                                    at: rule.at,
                                })
                                .collect(),
                        ))
                    }
                    Query::Settings
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can read settings".into())
                    }
                    Query::Settings => {
                        ServerMsg::Reply(Reply::Settings(crate::shared_settings::read(&self.cfg)))
                    }
                    Query::UsageReport { period } => {
                        ServerMsg::Reply(Reply::UsageReport(self.usage_report(period)))
                    }
                    Query::ListFolders { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can list folders".into())
                    }
                    Query::ListFolders { path, tag } => {
                        if path.len() > folders::PATH_MAX_BYTES {
                            self.send(
                                client,
                                ServerMsg::Error("That path is too long to list".into()),
                            );
                            return;
                        }
                        let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let listing = folders::list(&path, home.as_deref());
                            let _ = tx.blocking_send(Ev::FoldersReady { client, tag, listing });
                        });
                        return;
                    }
                    Query::CreateFolder { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can make a folder".into())
                    }
                    Query::CreateFolder { parent, name, tag } => {
                        if parent.len() > folders::PATH_MAX_BYTES {
                            let outcome = crate::protocol::FolderCreated::NotAllowed {
                                reason: "That path is too long.".into(),
                            };
                            ServerMsg::Reply(Reply::FolderCreated { tag, outcome })
                        } else {
                            let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
                            let tx = self.tx.clone();
                            tokio::task::spawn_blocking(move || {
                                let outcome = folders::create(&parent, &name, home.as_deref());
                                let reply = Reply::FolderCreated { tag, outcome };
                                let _ = tx.blocking_send(Ev::Answered { client, reply });
                            });
                            return;
                        }
                    }
                    Query::HelperRead { .. } if self.client_is_agent(client) => {
                        ServerMsg::Error("Only a human client can read a helper's record".into())
                    }
                    Query::HelperRead { term, helper } => {
                        match self.helper_file(client, term, &helper) {
                            Ok(file) => {
                                let tx = self.tx.clone();
                                tokio::task::spawn_blocking(move || {
                                    let result = conversation::follow::user_home()
                                        .ok_or("The home folder is unknown")
                                        .and_then(|home| {
                                            conversation::helper_record::read(file, &home, usage::codex_helper_file)
                                                .map_err(|failure| failure.words())
                                        })
                                        .map(|record| crate::protocol::HelperRecord {
                                            term,
                                            helper,
                                            entries: record.entries,
                                            start_missing: record.start_missing,
                                        })
                                        .map_err(str::to_string);
                                    let _ = tx.blocking_send(Ev::HelperReadReady { client, result });
                                });
                            }
                            Err(e) => self.send(client, ServerMsg::Error(e.into())),
                        }
                        return;
                    }
                    Query::Specialists { .. } if self.client_is_agent(client) => {
                        ServerMsg::Error("Only a human client can list specialist agents".into())
                    }
                    Query::Specialists { term } => {
                        let cwd = self.folder_for(client, term, Grant::Read);
                        match cwd {
                            Ok(cwd) => {
                                let tx = self.tx.clone();
                                tokio::task::spawn_blocking(move || {
                                    let home = conversation::follow::user_home();
                                    let codex = usage::codex_home();
                                    let list = specialists::list(
                                        term,
                                        &cwd,
                                        home.as_deref(),
                                        codex.as_deref(),
                                    );
                                    let _ = tx.blocking_send(Ev::SpecialistsReady { client, list });
                                });
                            }
                            Err(error) => self.send(client, ServerMsg::Error(format!("{error:#}"))),
                        }
                        return;
                    }
                    Query::CloneRepo { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can clone a repository".into())
                    }
                    Query::AgentSignIn { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can sign an agent in".into())
                    }
                    Query::FolderGit { .. } | Query::MachineFacts { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can ask about a folder's branches or the machine".into())
                    }
                    Query::GitHubAccounts { .. } | Query::GitHubRepos { .. } | Query::GitHubOwners { .. } | Query::PullRequests { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can ask about this machine's GitHub account".into())
                    }
                    Query::AgentCommands { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can list an agent's commands on this machine".into())
                    }
                    Query::AgentCommands { agent, folder, tag } => {
                        let tx = self.tx.clone();
                        tokio::spawn(async move {
                            let answer = agent_commands::answer(agent, folder).await;
                            let reply = Reply::AgentCommands { tag, answer };
                            let _ = tx.send(Ev::Answered { client, reply }).await;
                        });
                        return;
                    }
                    Query::Repositories { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can list the repositories on this machine".into())
                    }
                    Query::Repositories { rescan, tag } => {
                        match self.repo_index.ask(client, tag, rescan) {
                            repo_index::Ask::Answer => {
                                let found = self.repo_index.view(&self.running_repositories());
                                ServerMsg::Reply(Reply::Repositories { tag, found })
                            }
                            repo_index::Ask::Wait => return,
                            repo_index::Ask::Search => {
                                self.search_repositories();
                                return;
                            }
                        }
                    }
                    Query::Extensions { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can change the extensions of this machine".into())
                    }
                    Query::Extensions { request, tag } => {
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let answer = extensions::answer(request);
                            let reply = Reply::Extensions { tag, answer };
                            let _ = tx.blocking_send(Ev::Answered { client, reply });
                        });
                        return;
                    }
                    Query::GitIdentities { .. } | Query::GitIdentityRule { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can ask or change who commits on this machine".into())
                    }
                    Query::GitIdentityRule { change, tag } => {
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let signed_in = |login: &str| github::accounts().accounts.iter().any(|account| account.login == login);
                            let outcome = git_rule::change(&git_identity::Place::real(), &change, signed_in);
                            let reply = Reply::GitIdentityRuleDone { tag, outcome };
                            let _ = tx.blocking_send(Ev::Answered { client, reply });
                        });
                        return;
                    }
                    Query::GitIdentities { tag } => {
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let report = git_identity::report(&git_identity::Place::real());
                            let reply = Reply::GitIdentities { tag, report };
                            let _ = tx.blocking_send(Ev::Answered { client, reply });
                        });
                        return;
                    }
                    Query::GitHubRepos { owner, search, tag } => {
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let answer = github::repos(owner.as_deref(), search.as_deref());
                            let reply = Reply::GitHubRepos { tag, answer };
                            let _ = tx.blocking_send(Ev::Answered { client, reply });
                        });
                        return;
                    }
                    Query::PullRequests { folder, fresh, tag } => {
                        let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
                        let resolved = (folder.len() <= folders::PATH_MAX_BYTES).then(|| folders::resolve(&folder, home.as_deref())).flatten();
                        let asked = match &resolved {
                            Some(folder) => self.pr_lists.ask(folder, fresh, (client, tag), Instant::now()),
                            None => pr_list::Ask::Answer(crate::protocol::GitHubAnswer::Failed("Choose the folder by its full path".into())),
                        };
                        match (asked, resolved) {
                            (pr_list::Ask::Answer(answer), _) => ServerMsg::Reply(Reply::PullRequests { tag, answer }),
                            (pr_list::Ask::Run, Some(folder)) => {
                                let tx = self.tx.clone();
                                tokio::task::spawn_blocking(move || {
                                    let answer = pr_list::list(&folder);
                                    let _ = tx.blocking_send(Ev::PullRequestsListed { folder, answer });
                                });
                                return;
                            }
                            (pr_list::Ask::Wait | pr_list::Ask::Run, _) => return,
                        }
                    }
                    Query::GitHubOwners { tag } => {
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let reply = Reply::GitHubOwners { tag, answer: github::owners() };
                            let _ = tx.blocking_send(Ev::Answered { client, reply });
                        });
                        return;
                    }
                    Query::AgentSignIn { agent: SignInAgent::Github, request: SignInRequest::SignOut, tag } => {
                        // A login still waiting for its code is over once the person signs out.
                        self.sign_ins.cancel(SignInAgent::Github);
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let reply = Reply::AgentSignIn { tag, agent: SignInAgent::Github, state: github::sign_out() };
                            let _ = tx.blocking_send(Ev::Answered { client, reply });
                        });
                        return;
                    }
                    Query::AgentSignIn { agent, request, tag } => {
                        let state = match request {
                            SignInRequest::Start => self.sign_ins.start(agent, agent_sign_in::cli_for(agent)),
                            SignInRequest::Cancel => self.sign_ins.cancel(agent),
                            SignInRequest::Read => self.sign_ins.read(agent),
                            // Only GitHub has a sign-out to run (answered above).
                            SignInRequest::SignOut => SignInState::Failed(SignInFailure::Unsupported),
                        };
                        ServerMsg::Reply(Reply::AgentSignIn { tag, agent, state })
                    }
                    Query::GitHubAccounts { tag } => {
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let report = github::accounts();
                            let _ = tx.blocking_send(Ev::GitHubAccountsReady { client, tag, report });
                        });
                        return;
                    }
                    Query::CloneRepo { address, parent, tag } => {
                        // Checked here too, so an address or a path that is far too long never
                        // reaches a thread.
                        if address.len() > clone::ADDRESS_MAX_BYTES || parent.len() > folders::PATH_MAX_BYTES {
                            self.send(
                                client,
                                ServerMsg::Reply(Reply::Cloned {
                                    tag,
                                    outcome: Err("That address or folder is too long".into()),
                                }),
                            );
                            return;
                        }
                        let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let progress = tx.clone();
                            let outcome = clone::clone(&address, &parent, home.as_deref(), clone::CLONE_LIMIT, |phase, percent| {
                                let _ = progress.blocking_send(Ev::CloneProgress { client, tag, phase, percent });
                            });
                            let _ = tx.blocking_send(Ev::CloneReady { client, tag, outcome });
                        });
                        return;
                    }
                    Query::FolderGit { folder, request, tag } => {
                        let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let outcome = folder_git::answer(&folder, &request, home.as_deref());
                            let _ = tx.blocking_send(Ev::Answered { client, reply: Reply::FolderGit { tag, outcome } });
                        });
                        return;
                    }
                    Query::MachineFacts { tag } => {
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let facts = machine_facts::collect();
                            let _ = tx.blocking_send(Ev::Answered { client, reply: Reply::MachineFacts { tag, facts } });
                        });
                        return;
                    }
                    Query::SavedConversations { .. } if self.client_is_agent(client) => {
                        ServerMsg::Error("Only a human client can list saved conversations".into())
                    }
                    Query::SavedConversations { agent, folder, tag } => {
                        let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
                        let Some(folder) = (folder.len() <= folders::PATH_MAX_BYTES)
                            .then(|| folders::resolve(&folder, home.as_deref()))
                            .flatten()
                        else {
                            self.send(
                                client,
                                ServerMsg::Error("A folder is an absolute path or starts with ~".into()),
                            );
                            return;
                        };
                        let stores = conversation::saved::Stores::of_this_user(home.as_deref());
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let found = conversation::saved::list(&agent, &folder, &stores);
                            let _ = tx.blocking_send(Ev::SavedConversationsReady { client, tag, found });
                        });
                        return;
                    }
                    Query::ImportableChats { .. } if self.client_is_agent(client) => {
                        ServerMsg::Error("Only a human client can list chats to import".into())
                    }
                    Query::ImportableChats { tag } => {
                        let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
                        let stores = conversation::saved::Stores::of_this_user(home.as_deref());
                        let held = self.held_agent_sessions();
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let chats = conversation::saved::importable(&stores, &held);
                            let _ = tx.blocking_send(Ev::Answered { client, reply: Reply::ImportableChats { tag, chats } });
                        });
                        return;
                    }
                    Query::ServiceLog if self.client_is_agent(client) => {
                        ServerMsg::Error("Only a human client can read the service log".into())
                    }
                    Query::ServiceLog => {
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let file = crate::config::data_dir().join(LOG_FILE);
                            // A log that cannot be read is said where the log would be.
                            let text = failure::log_end(&file, crate::protocol::SERVICE_LOG_MAX_BYTES)
                                .unwrap_or_else(|error| format!("(the log could not be read: {error})"));
                            let _ = tx.blocking_send(Ev::Answered { client, reply: Reply::Text(text) });
                        });
                        return;
                    }
                    Query::SideAnswer { .. } if self.client_is_agent(client) => {
                        ServerMsg::Error("Only a human client can ask beside a conversation".into())
                    }
                    Query::SideAnswer { id, ask, tag } => {
                        if let Err(error) = self.may(client, Grant::Read, None) {
                            self.send(client, ServerMsg::Error(format!("{error:#}")));
                            return;
                        }
                        let target = match conversation::side::refusal(&ask) {
                            Some(reason) => Err(crate::protocol::SideAnswer::Failed { reason }),
                            None => self.side_target(client, id),
                        };
                        let target = match target {
                            Ok(target) => target,
                            Err(answer) => {
                                self.send(client, ServerMsg::Reply(Reply::SideAnswer { tag, answer }));
                                return;
                            }
                        };
                        let tx = self.tx.clone();
                        tokio::spawn(async move {
                            let answer = conversation::side::answer(target, ask).await;
                            let _ = tx.send(Ev::SideAnswerReady { client, tag, answer }).await;
                        });
                        return;
                    }
                    Query::PaneSearch { query } => {
                        let query = query.trim().to_string();
                        if query.is_empty() || query.chars().count() > search::MAX_QUERY_CHARS {
                            self.send(
                                client,
                                ServerMsg::Error(format!(
                                    "A search is 1 to {} characters",
                                    search::MAX_QUERY_CHARS
                                )),
                            );
                            return;
                        }
                        let mut ids: Vec<TermId> = self
                            .terms
                            .keys()
                            .copied()
                            .filter(|term| {
                                self.may_use_terminal(client, *term).is_ok()
                                    && self.may(client, Grant::Read, Some(*term)).is_ok()
                            })
                            .collect();
                        ids.sort_unstable();
                        let panes: Vec<(TermId, Vec<u8>)> = ids
                            .into_iter()
                            .filter_map(|term| Some((term, self.terms.get(&term)?.replay())))
                            .collect();
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let hits = search::search(&panes, &query);
                            let _ = tx.blocking_send(Ev::SearchReady { client, hits });
                        });
                        return;
                    }
                    Query::Git { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can change a checkout this way".into())
                    }
                    Query::Git { term, request, tag } => {
                        let folder = self.folder_for(client, term, Grant::Write);
                        let folder = match folder {
                            Ok(folder) => folder,
                            Err(error) => {
                                self.send(client, ServerMsg::Error(format!("{error:#}")));
                                return;
                            }
                        };
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let outcome = sync::answer(&folder, &request);
                            let reply = Reply::GitDone { tag, outcome };
                            let _ = tx.blocking_send(Ev::Answered { client, reply });
                        });
                        return;
                    }
                    Query::DiscardFile { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error("Only a human client can discard a file's changes".into())
                    }
                    Query::DiscardFile { term, path, tag } => {
                        let folder = self.folder_for(client, term, Grant::Write);
                        let folder = match folder {
                            Ok(folder) => folder,
                            Err(error) => {
                                self.send(client, ServerMsg::Error(format!("{error:#}")));
                                return;
                            }
                        };
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let outcome = discard::answer(&folder, &path);
                            let reply = Reply::GitDone { tag, outcome };
                            let _ = tx.blocking_send(Ev::Answered { client, reply });
                        });
                        return;
                    }
                    Query::Repo { .. }
                        if self.clients.get(&client).is_some_and(|client| {
                            client.from.is_some() || client.structured.is_some()
                        }) =>
                    {
                        ServerMsg::Error(
                            "Only a human client can read a repository this way".into(),
                        )
                    }
                    Query::Repo { term, tag, request } => {
                        let root = self.folder_for(client, term, Grant::Read);
                        let root = match root {
                            Ok(root) => root,
                            Err(error) => {
                                self.send(client, ServerMsg::Error(format!("{error:#}")));
                                return;
                            }
                        };
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let result =
                                repo::answer(&root, &request).map_err(|e| format!("{e:#}"));
                            let _ = tx.blocking_send(Ev::RepoReady {
                                client,
                                tag,
                                result,
                            });
                        });
                        return;
                    }
                    Query::List => {
                        let surface = self.surface_of(client);
                        // A client that follows the updates and asks for the list missed one. The
                        // list can hold a change its surface was not sent yet, so the next change
                        // goes out in full: a delta would be against what was sent, not the list.
                        if self.clients.get(&client).is_some_and(|c| c.attach) {
                            self.sent_state.remove(&surface);
                        }
                        ServerMsg::Reply(Reply::List(self.snapshot_for(surface)))
                    }
                    Query::Read { term } if self.may(client, Grant::Read, Some(term)).is_err() => {
                        ServerMsg::Error(format!(
                            "{:#}",
                            self.may(client, Grant::Read, Some(term)).unwrap_err()
                        ))
                    }
                    Query::Read { term } => match self.terms.get(&term) {
                        Some(t) => ServerMsg::Reply(Reply::Text(t.parser.screen().contents())),
                        None => ServerMsg::Error(format!("no pane {term}")),
                    },
                    Query::CheckOutput { term, .. }
                        if self.may(client, Grant::Read, Some(term)).is_err() =>
                    {
                        ServerMsg::Error(format!(
                            "{:#}",
                            self.may(client, Grant::Read, Some(term)).unwrap_err()
                        ))
                    }
                    Query::CheckOutput { term, name } => {
                        match self.check_output(term, name.as_deref()) {
                            Some(output) => ServerMsg::Reply(Reply::Text(output.to_string())),
                            None => ServerMsg::Error(format!("no check output for pane {term}")),
                        }
                    }
                    Query::Worktrees { ws } => {
                        let Some(dir) = self
                            .workspaces
                            .iter()
                            .find(|w| w.id == ws)
                            .map(|w| w.cwd.clone())
                        else {
                            self.send(client, ServerMsg::Error(format!("no workspace {ws}")));
                            return;
                        };
                        let tx = self.tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let result = git::list_worktrees(&dir).map_err(|e| format!("{e:#}"));
                            let _ = tx.blocking_send(Ev::WorktreeList { client, result });
                        });
                        return;
                    }
                };
                self.send(client, reply);
            }
        }
    }

    fn has_viewer(&self) -> bool {
        self.clients.values().any(|c| c.attach)
    }

    fn focused_term(&self) -> Option<TermId> {
        let ws = self
            .active_ws
            .and_then(|id| self.workspaces.iter().find(|w| w.id == id))?;
        ws.tab().map(|t| t.focus)
    }

    /// Whether an app may see this pane. A pane that is gone is shown to nobody's list it can
    /// act on anyway, so only a pane we know to belong to the other app is hidden.
    /// Where a pane's helper keeps its record, from the pane's own verified reports: the helper
    /// must be one they named, in a pane this client is shown.
    fn helper_file(
        &self,
        client: ClientId,
        term: TermId,
        helper: &str,
    ) -> Result<conversation::helper_record::HelperFile, &'static str> {
        let t = self
            .terms
            .get(&term)
            .filter(|_| self.shown_to(term, self.surface_of(client)))
            .ok_or("No such pane")?;
        if !t.subagent_activity.iter().any(|a| a.id == helper) {
            return Err("The pane's agent reported no such helper");
        }
        let session = t.session.clone().ok_or("The pane's agent has not said which session it is")?;
        match t.agent.as_deref() {
            Some("claude") => Ok(conversation::helper_record::HelperFile::Claude {
                transcript: t.transcript.clone().ok_or("The pane's agent has not named its transcript")?,
                session,
                helper: helper.to_string(),
            }),
            Some("codex") => Ok(conversation::helper_record::HelperFile::Codex {
                parent: session,
                helper: helper.to_string(),
            }),
            _ => Err("Only Claude and Codex helpers keep a record Maiker can read"),
        }
    }

    fn shown_to(&self, term: TermId, surface: Surface) -> bool {
        self.terms.get(&term).is_none_or(|t| t.owner == surface)
    }

    /// The app a client is. Clients that never said are terminal clients.
    fn surface_of(&self, client: ClientId) -> Surface {
        self.clients
            .get(&client)
            .map(|c| c.surface)
            .unwrap_or_default()
    }

    /// Every pane in a workspace, across its tabs.
    fn workspace_panes(&self, ws: WsId) -> Vec<TermId> {
        self.workspaces
            .iter()
            .filter(|w| w.id == ws)
            .flat_map(|w| w.tabs.iter().flat_map(|t| t.layout.leaves()))
            .collect()
    }

    /// The state one app is shown: its own terminal sessions, the workspaces made of them, and
    /// its own native conversation terminals (ADR 0004).
    fn snapshot_for(&self, surface: Surface) -> Snapshot {
        let mut snap = self.snapshot();
        snap.revision = self.revision_of(surface);
        snap.terms.retain(|id, _| self.shown_to(*id, surface));
        snap.workspaces.retain(|ws| {
            ws.tabs.iter().all(|tab| {
                tab.layout
                    .leaves()
                    .iter()
                    .all(|t| self.shown_to(*t, surface))
            })
        });
        snap.conversations
            .retain(|c| c.native_term.is_none_or(|t| self.shown_to(t, surface)));
        if snap
            .active_ws
            .is_some_and(|id| !snap.workspaces.iter().any(|ws| ws.id == id))
        {
            snap.active_ws = snap.workspaces.first().map(|ws| ws.id);
        }
        snap
    }

    /// Lines added, lines removed and files changed in the checkout `t` is in; zero outside git or
    /// before the first read.
    fn diff_of(&self, t: &Term) -> (u32, u32, u32) {
        t.head
            .as_ref()
            .and_then(|h| self.diff_counts.get(&h.top))
            .copied()
            .unwrap_or((0, 0, 0))
    }

    fn snapshot(&self) -> Snapshot {
        let terms: BTreeMap<TermId, TermInfo> = self
            .terms
            .values()
            .filter(|t| !t.spare && t.closing.is_none())
            .map(|t| {
                (
                    t.id,
                    TermInfo {
                        conversation_id: t.conversation_id,
                        id: t.id,
                        cols: t.cols,
                        rows: t.rows,
                        title: t.title().to_string(),
                        process: t.process.clone(),
                        remote: t.remote.clone(),
                        popup: t.popup,
                        agent: t.agent.clone(),
                        hooked: t.hooked,
                        hook_problem: t.hook_problem.clone(),
                        // Asking for helpers needs you, whatever the agent's own hooks say meanwhile.
                        status: if t.helpers.asked.is_empty() {
                            t.status
                        } else {
                            Status::Blocked
                        },
                        cwd: t.cwd.clone(),
                        summary: t.summary.clone(),
                        name: if t.name.is_empty() {
                            t.first_prompt.clone()
                        } else {
                            t.name.clone()
                        },
                        model: t.model.clone(),
                        effort: t.effort.clone(),
                        label: t.label.clone(),
                        pinned: t.pinned,
                        archived: t.archived,
                        snoozed_until: t.snoozed_until,
                        mem: t.mem,
                        cpu: t.cpu,
                        bell: t.bell,
                        said: t.said.clone(),
                        last_lines: t.last_lines.clone(),
                        branch: t.head.as_ref().map(|h| h.branch.clone()),
                        diff_added: self.diff_of(t).0,
                        diff_files: self.diff_of(t).2,
                        diff_removed: self.diff_of(t).1,
                        linked: t.head.as_ref().is_some_and(|h| h.linked),
                        root: t.head.as_ref().map(|h| h.main_root.clone()),
                        top: t.head.as_ref().map(|h| h.top.clone()),
                        since: t.status_since,
                        status_why: t.status_why.clone(),
                        why_hook: t
                            .last_hook
                            .as_ref()
                            .map(|h| h.0.clone())
                            .unwrap_or_default(),
                        why_hook_at: t.last_hook.as_ref().map(|h| h.1).unwrap_or(0),
                        why_screen: t
                            .last_screen
                            .as_ref()
                            .map(|h| h.0.clone())
                            .unwrap_or_default(),
                        why_screen_at: t.last_screen.as_ref().map(|h| h.1).unwrap_or(0),
                        why_process_at: t.last_process,
                        quiet_since: t.quiet_since,
                        repeats: t.repeats,
                        pid: t.pid.unwrap_or(0),
                        asleep: t.asleep,
                        win32_input: t.win32_input,
                        usage: t.usage.clone(),
                        resume_at: t.resume_at,
                        checks: t.checks.infos(),
                        asking: if t.status == Status::Blocked {
                            crate::prompt::asking(&t.parser.screen().contents())
                        } else {
                            String::new()
                        },
                        interrupted: t.interrupted.clone().filter(|_| t.agent.is_none()),
                        ask: t.ask_now(),
                        exit: t.exit,
                        began_as_agent: t.began_as_agent,
                        timeline: t.timeline.iter().cloned().collect(),
                        subagents: t.subagents.iter().map(|(_, k)| k.clone()).collect(),
                        started_by: t.started_by,
                        started_by_chat: t.started_by_chat,
                        tab_of: t.tab_of.filter(|o| self.terms.contains_key(o)),
                        helper_ask: t.helpers.asked.clone(),
                        pr: self.pr_of(t),
                        queued: t.queue.iter().cloned().collect(),
                        waiting_for_slot: helper_queue::waiting_for_slot(t),
                        own_turn_over: t.own_turn_over,
                        subagent_activity: t.subagent_activity.clone(),
                        session: t.session.clone(),
                    },
                )
            })
            .collect();
        let workspaces = self.visible_workspaces();
        let active_ws = self
            .active_ws
            .filter(|id| workspaces.iter().any(|w| w.id == *id))
            .or_else(|| workspaces.first().map(|w| w.id));
        Snapshot {
            conversations: self.conversation_summaries(),
            daemon_version: env!("APP_VERSION").into(),
            daemon_id: Some(self.id.clone()),
            workspaces,
            active_ws,
            terms,
            questions: self.questions.iter().map(|(q, ..)| q.clone()).collect(),
            secret_requests: self.secrets.requests(),
            limits: self
                .usage_store
                .limits
                .iter()
                .map(|(a, l)| (a.clone(), l.clone()))
                .collect(),
            spent_today: self.spent_today(),
            today: usage::today(&self.turns, &self.spent, term::unix_now()),
            revision: 0,
            removed: BTreeMap::new(),
        }
    }

    /// With nobody attached, the process scan slows down: no one reads its evidence live, and
    /// a notification a few seconds later is the only thing that depends on it.
    fn sync_scan_interval(&self) {
        let every = Duration::from_millis(self.cfg.detection.scan_interval_ms);
        let wanted = if self.has_viewer() {
            every
        } else {
            every.max(IDLE_SCAN_EVERY)
        };
        self.scan.lock().unwrap().interval = wanted;
    }

    fn sync_scan_roots(&self) {
        let roots = self
            .terms
            .values()
            .filter_map(|t| t.pid.map(|p| (t.id, p)))
            .collect();
        self.scan.lock().unwrap().roots = roots;
    }

    fn next(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Claude, started by the app, learns how to move itself into a worktree (and may run
    /// just that command without asking).
    fn teach(&self, cmd: &str) -> String {
        let mut words = cmd.split_whitespace();
        let first = words.next().unwrap_or("");
        let is_claude = std::path::Path::new(first)
            .file_stem()
            .is_some_and(|s| s.eq_ignore_ascii_case("claude"));
        if !self.cfg.teach_agents || !is_claude || cmd.contains("--append-system-prompt") {
            return cmd.to_string();
        }
        let note = concat!(
            "You are running inside ",
            env!("APP_NAME"),
            ", a terminal where one person runs many coding agents. If the user asks you to do the work in a worktree (or on a separate branch so you don't touch their checkout), run `",
            env!("APP_COMMAND"),
            " worktree --move <short-branch-name>` with the Bash tool before editing anything, then end your turn: ",
            env!("APP_NAME"),
            " creates the worktree and restarts you there in this same conversation."
        );
        let rest = cmd[first.len()..].trim_start();
        format!(
            "{first} --append-system-prompt {} --allowedTools {} {rest}",
            self.cfg.quote_for_shell(note),
            self.cfg
                .quote_for_shell(concat!("Bash(", env!("APP_COMMAND"), " worktree:*)"))
        )
        .trim_end()
        .to_string()
    }

    /// Whose agent a start comes from, if it comes from one. Only a connection that proved it
    /// is that pane (its secret), or that chat's current runtime (its identity), counts: a
    /// session can't be hung on another by naming it.
    fn starter(&mut self, client: ClientId) -> Option<helpers::Starter> {
        use helpers::Starter;
        let noted = self.next_starter.take();
        let by = noted.or_else(|| {
            let client = self.clients.get(&client)?;
            client.from.map(Starter::Pane).or_else(|| {
                client
                    .structured
                    .filter(|owner| self.structured_current(*owner))
                    .map(|owner| Starter::Chat(owner.conversation))
            })
        })?;
        match by {
            Starter::Pane(term) => self.terms.contains_key(&term),
            Starter::Chat(id) => self.conversations.iter().any(|record| record.id == id),
        }
        .then_some(by)
    }

    /// Whose agent a start comes from, once it may start `task`. A session another agent starts
    /// is a helper (see `helpers.rs` for who may). How many of them work at once is bounded
    /// where the helper is made: a pane past the limit waits (`holds_start`), a chat is
    /// refused (`room_for_chat_helper`).
    fn starting(&mut self, client: ClientId, task: &str) -> Result<Option<helpers::Starter>> {
        // A worktree asked for earlier was let through then: don't strand it now.
        let let_through = self.next_starter.is_some();
        let by = self.starter(client);
        // A chat's runtime that is no longer the current one starts nothing, and is never read as
        // a person, who is not asked and not counted.
        if by.is_none()
            && !let_through
            && self
                .clients
                .get(&client)
                .is_some_and(|client| client.structured.is_some())
        {
            anyhow::bail!("This chat's runtime is no longer current, so it starts nothing");
        }
        if let Some(by) = by
            && !let_through
        {
            self.may_start_helper(by, task)?;
        }
        Ok(by)
    }

    /// A chat started as a helper is not held for a slot: past the limit it is refused, with
    /// what to do instead.
    fn room_for_chat_helper(&self, by: helpers::Starter) -> Result<()> {
        let most = self.cfg.helpers_at_once();
        let busy = self.busy_helpers(by, None);
        if busy >= most {
            anyhow::bail!(
                "{busy} helpers are already working, and {most} at once is the limit (Settings, Sessions). Wait for one to finish, then start this one."
            );
        }
        Ok(())
    }

    /// Whether a start from `by` in `cwd` is held for a free slot. Each helper runs builds and
    /// tests of its own, and an agent that starts ten takes the whole machine: past
    /// `sessions.helpers_at_once` of its starter's working at once, the next one waits
    /// (`helper_queue.rs`). What a person starts never waits, and a spare worktree about to be
    /// adopted already runs its agent, so it is never held either.
    fn holds_start(
        &self,
        by: Option<helpers::Starter>,
        cmd: Option<&str>,
        cwd: &std::path::Path,
    ) -> Result<bool> {
        let adopting = self
            .adopt
            .as_ref()
            .is_some_and(|(dir, term)| same_path(dir, cwd) && self.terms.contains_key(term));
        match by {
            Some(by) if !adopting => self.must_wait(by, cmd),
            _ => Ok(false),
        }
    }

    /// Make the pane for a start, note who started it and name a helper after its task. A start
    /// that `holds` is made as a plain shell, its command kept until a slot frees.
    fn start_or_hold(
        &mut self,
        by: Option<helpers::Starter>,
        holds: bool,
        cmd: Option<&str>,
        cwd: &std::path::Path,
        cols: u16,
        rows: u16,
    ) -> Result<TermId> {
        let term = self.spawn(cmd.filter(|_| !holds), cwd, cols, rows)?;
        self.started(term, by);
        if holds {
            self.hold_start(term, cmd);
        } else if by.is_some() {
            self.name_after_task(term, cmd);
        }
        Ok(term)
    }

    fn busy_helpers(
        &self,
        by: helpers::Starter,
        except: Option<crate::conversation::ConversationId>,
    ) -> usize {
        let native = self
            .terms
            .values()
            .filter(|t| {
                (by.pane().is_some_and(|pane| t.started_by == Some(pane))
                    || by.chat().is_some_and(|chat| t.started_by_chat == Some(chat)))
                    // One waiting for a slot reads as working, and holds none.
                    && t.waiting.is_none()
                    && (t.status == Status::Working || t.born.elapsed() < HELPER_SETTLES)
            })
            .count();
        // Only a pane starts a chat as its helper; a chat's own starts are sessions.
        let Some(by) = by.pane() else {
            return native;
        };
        native
            + self
                .conversation_states
                .iter()
                .filter(|(id, state)| {
                    Some(**id) != except
                        && state.started_by == Some(by)
                        && (self.conversation_runtimes.owns(**id)
                            || self
                                .conversation_requests
                                .values()
                                .any(|p| p.conversation() == **id))
                        && (state.status == Status::Working
                            || state
                                .started_at
                                .is_some_and(|at| at.elapsed() < HELPER_SETTLES))
                })
                .count()
    }

    /// The app a new session belongs to, which is the only app that lists it. A person's start
    /// belongs to the app they asked from. A helper belongs to the app its starter is in: an
    /// agent asks through the tool server, which is a terminal client whichever app the agent
    /// runs in, so going by the asking client would hide a desktop chat's helpers from it.
    fn owner_of_start(&self, client: ClientId, by: Option<helpers::Starter>) -> Surface {
        match by {
            Some(helpers::Starter::Chat(_)) => Surface::Desktop,
            Some(helpers::Starter::Pane(pane)) => self
                .terms
                .get(&pane)
                .map_or_else(|| self.surface_of(client), |t| t.owner),
            None => self.surface_of(client),
        }
    }

    /// Note whose agent started `term`.
    fn started(&mut self, term: TermId, by: Option<helpers::Starter>) {
        if let Some(t) = self.terms.get_mut(&term) {
            t.started_by = by.and_then(helpers::Starter::pane).filter(|b| *b != term);
            t.started_by_chat = by.and_then(helpers::Starter::chat);
        }
    }

    fn spawn(
        &mut self,
        cmd: Option<&str>,
        cwd: &std::path::Path,
        cols: u16,
        rows: u16,
    ) -> Result<TermId> {
        // An account's command is taught as the command inside it, and keeps its account.
        let (account, inner) = cmd.map(|c| self.cfg.split_account(c)).unwrap_or((None, ""));
        let taught = cmd.map(|_| {
            let taught = self.teach(inner);
            account
                .as_deref()
                .map(|a| self.cfg.as_account(a, &taught))
                .unwrap_or(taught)
        });
        let cmd = taught.as_deref();
        let id = self.next();
        if let Some((dir, term)) = self.adopt.take() {
            if same_path(&dir, cwd) && self.terms.contains_key(&term) {
                if let Some(t) = self.terms.get_mut(&term) {
                    t.spare = false;
                    t.resize(cols, rows);
                }
                return Ok(term);
            }
            self.adopt = Some((dir, term));
        }
        let once = std::mem::take(&mut self.next_once);
        let mut t = Term::spawn(
            &self.cfg,
            SpawnSpec {
                id,
                host: self.pane_host.as_ref().filter(|link| self.cfg.restore.keep_running && link.alive()),
                cmd,
                direct: None,
                cwd,
                cols,
                rows,
                once,
            },
            self.tx.clone(),
        )?;
        t.account = account;
        let agent_here = self.agent_in_cmd(inner);
        t.began_as_agent = agent_here.is_some();
        self.terms.insert(id, t);
        if agent_here.as_deref() == Some("claude") {
            let account = self.terms.get(&id).and_then(|t| t.account.clone());
            self.repair_hooks_for_spawn(id, account.as_deref());
        }
        self.had_terms = true;
        // Its worktree is looked at for a repo checks file with the git poll.
        self.poll_git_soon();
        Ok(id)
    }

    /// Size for a brand-new full-tab pane: whatever the focused pane has, as a guess the
    /// client corrects immediately.
    fn guess_size(&self) -> (u16, u16) {
        self.focused_term()
            .and_then(|t| self.terms.get(&t))
            .map(|t| (t.cols, t.rows))
            .unwrap_or((120, 32))
    }

    fn ws_mut(&mut self, id: WsId) -> Result<&mut WorkspaceInfo> {
        self.workspaces
            .iter_mut()
            .find(|w| w.id == id)
            .ok_or_else(|| anyhow::anyhow!("no workspace {id}"))
    }

    fn locate(&self, term: TermId) -> Option<(WsId, TabId)> {
        self.workspaces.iter().find_map(|w| {
            w.tabs
                .iter()
                .find(|t| t.layout.contains(term))
                .map(|t| (w.id, t.id))
        })
    }

    /// The workspaces as clients and saves should see them: sessions closing with an undo
    /// window are left out of every layout, and tabs and workspaces they leave empty with them.
    /// The real tree keeps the pane, so an undo puts it back where it was.
    pub(super) fn visible_workspaces(&self) -> Vec<WorkspaceInfo> {
        let hidden = |id: &TermId| self.terms.get(id).is_some_and(|t| t.closing.is_some());
        if !self.terms.values().any(|t| t.closing.is_some()) {
            return self.workspaces.clone();
        }
        let mut out = Vec::new();
        for w in &self.workspaces {
            let mut w = w.clone();
            w.tabs = std::mem::take(&mut w.tabs)
                .into_iter()
                .filter_map(|mut tab| {
                    for id in tab.layout.leaves().into_iter().filter(hidden) {
                        tab.layout =
                            std::mem::replace(&mut tab.layout, Node::Leaf(0)).remove(id)?;
                    }
                    if hidden(&tab.focus) {
                        tab.focus = tab.layout.first_leaf();
                    }
                    Some(tab)
                })
                .collect();
            if w.tabs.is_empty() {
                continue;
            }
            if !w.tabs.iter().any(|t| t.id == w.active_tab) {
                w.active_tab = w.tabs[0].id;
            }
            out.push(w);
        }
        out
    }

    /// Start ending a session: hide it, keep it running for `UNDO_WINDOW`.
    fn soft_close(&mut self, client: ClientId, term: TermId) {
        let Some(t) = self.terms.get_mut(&term) else {
            return;
        };
        // A conversation-backed terminal belongs to a conversation that outlives the window
        // and is listed on its own, so hiding the terminal would leave the two disagreeing.
        if t.conversation_id.is_some() {
            let tops = self.worktrees_of(&[term]);
            self.close_term(term);
            self.cleanup_worktrees(client, tops);
            return;
        }
        // A second close keeps the first one's clock.
        if t.closing.is_none() {
            t.closing = Some((Instant::now(), client));
            self.dirty = true;
        }
    }

    fn undo_close(&mut self, term: TermId) {
        if let Some(t) = self.terms.get_mut(&term)
            && t.closing.take().is_some()
        {
            self.dirty = true;
        }
    }

    /// End the panes the desktop app started as an agent whose agent has ended (`/exit`). Such a
    /// pane runs the agent inside a shell, which is left behind when the agent goes: the window
    /// then showed a session that had turned into a terminal. Only the agent's own report that
    /// its session ended starts this (`hook`, `HookStatus::Gone`), never a process scan that
    /// missed the agent, and a pane is kept when an agent came back (`/clear`) or someone has
    /// typed into the shell since.
    fn close_ended_agents(&mut self) {
        let due: Vec<(TermId, Instant)> = self
            .terms
            .values()
            .filter_map(|t| {
                t.agent_ended
                    .filter(|at| at.elapsed() >= AGENT_ENDED_GRACE)
                    .map(|at| (t.id, at))
            })
            .collect();
        for (term, ended) in due {
            let Some(t) = self.terms.get_mut(&term) else {
                continue;
            };
            t.agent_ended = None;
            if t.agent.is_some() || t.last_input > ended || t.closing.is_some() {
                continue;
            }
            // The agent's word that it ended is checked against what runs in the pane now: a
            // pane with anything but a shell in it is never closed here.
            if let Some((program, _)) = t.pid.and_then(scan::leaf_program)
                && !scan::is_shell(&program)
            {
                tracing::info!("pane {term}: kept, {program} still runs in it after its agent ended");
                continue;
            }
            tracing::info!("pane {term}: closed, the agent it was started as has ended");
            let tops = self.worktrees_of(&[term]);
            self.end_term(term, RemovalReason::Exited);
            // No client asked for this close, so there is none to tell what became of a worktree.
            self.cleanup_worktrees(ClientId::MAX, tops);
        }
    }

    /// End the sessions whose undo window has passed, as `ClosePane` ends one.
    fn finish_closes(&mut self) {
        let due: Vec<(TermId, ClientId)> = self
            .terms
            .values()
            .filter_map(|t| {
                t.closing
                    .filter(|(at, _)| at.elapsed() >= UNDO_WINDOW)
                    .map(|(_, by)| (t.id, by))
            })
            .collect();
        for (term, client) in due {
            let tops = self.worktrees_of(&[term]);
            self.close_term(term);
            self.cleanup_worktrees(client, tops);
        }
    }

    /// End a pane on purpose. To a list that showed it, a person closed it.
    fn close_term(&mut self, term: TermId) {
        self.remember_closed_pane(term);
        self.end_term(term, RemovalReason::Closed);
    }

    fn end_term(&mut self, term: TermId, reason: RemovalReason) {
        if let Some(t) = self.terms.get_mut(&term) {
            t.kill_tree();
        }
        self.remove_term(term, reason);
    }

    /// Drop a terminal and prune the tree: empty tabs and workspaces disappear.
    fn remove_term(&mut self, term: TermId, reason: RemovalReason) {
        self.note_ended(term, reason);
        if let Some(t) = self.terms.remove(&term) {
            t.close();
        }
        self.detach(term);
        if self.terms.is_empty() {
            self.empty_since = Instant::now();
        }
    }

    /// Take a pane out of whatever tab holds it, pruning emptied tabs and workspaces. The
    /// terminal itself keeps running.
    fn detach(&mut self, term: TermId) {
        self.dirty = true;
        for w in &mut self.workspaces {
            let mut i = 0;
            while i < w.tabs.len() {
                let tab = &mut w.tabs[i];
                if !tab.layout.contains(term) {
                    i += 1;
                    continue;
                }
                let layout = std::mem::replace(&mut tab.layout, Node::Leaf(0));
                match layout.remove(term) {
                    Some(l) => {
                        if tab.focus == term {
                            tab.focus = l.first_leaf();
                        }
                        tab.layout = l;
                        i += 1;
                    }
                    None => {
                        let removed = w.tabs.remove(i).id;
                        if w.active_tab == removed {
                            let next = i.min(w.tabs.len().saturating_sub(1));
                            w.active_tab = w.tabs.get(next).map(|t| t.id).unwrap_or(0);
                        }
                    }
                }
            }
        }
        let before = self
            .workspaces
            .iter()
            .position(|w| Some(w.id) == self.active_ws);
        self.workspaces.retain(|w| !w.tabs.is_empty());
        if self
            .active_ws
            .is_none_or(|id| !self.workspaces.iter().any(|w| w.id == id))
        {
            let i = before
                .unwrap_or(0)
                .min(self.workspaces.len().saturating_sub(1));
            self.active_ws = self.workspaces.get(i).map(|w| w.id);
        }
    }
}

/// Strip Windows' verbatim prefix (`\\?\C:\...`, `\\?\UNC\server\share`) that `canonicalize` adds; shells
/// and agents choke on it, and answer with the folder spelled without it.
pub(crate) fn clean_path(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(share) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{share}"));
    }
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => p,
    }
}

fn home() -> PathBuf {
    directories::BaseDirs::new()
        .map(|d| d.home_dir().to_path_buf())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

#[cfg(test)]
mod branch_agent_tests;
#[cfg(test)]
mod helper_queue_tests;
#[cfg(test)]
mod logic_tests;
#[cfg(test)]
mod status_writers;
#[cfg(test)]
mod wire_size_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn a_folder_is_spelled_as_a_shell_and_an_agent_spell_it() {
        for (verbatim, plain) in [
            (r"\\?\C:\work", r"C:\work"),
            (r"\\?\UNC\server\share\work", r"\\server\share\work"),
            ("/home/me/UNC", "/home/me/UNC"),
        ] {
            assert_eq!(super::clean_path(verbatim.into()), std::path::Path::new(plain));
        }
    }

    #[test]
    fn an_older_client_is_not_sent_what_it_cannot_read_and_a_newer_ones_unknown_request_is_skipped()
    {
        use super::{ClientMsg, PROTOCOL_VERSION, Reply, ServerMsg, client_reads, skips_unreadable};
        let msg = ServerMsg::Bye;
        assert!(client_reads(&msg, PROTOCOL_VERSION));
        assert!(client_reads(&msg, msg.introduced_in()));
        assert!(!client_reads(&msg, msg.introduced_in() - 1));

        // A message as old as the window goes to every client inside it.
        let progress = ServerMsg::Reply(Reply::CloneProgress { tag: 1, phase: crate::protocol::ClonePhase::Receiving, percent: 1 });
        assert!(client_reads(&progress, crate::protocol::COMPATIBLE_SINCE));
        assert!(client_reads(&progress, PROTOCOL_VERSION));
        // One added since has its own arm: a client from before it is inside the window and is not sent it.
        let pulls = ServerMsg::Reply(Reply::PullRequests { tag: 1, answer: crate::protocol::GitHubAnswer::NotInstalled });
        assert!(client_reads(&pulls, crate::protocol::PULL_REQUESTS_SINCE));
        assert!(!client_reads(&pulls, crate::protocol::PULL_REQUESTS_SINCE - 1));
        assert!(crate::protocol::speaks_with(crate::protocol::PULL_REQUESTS_SINCE - 1, 0));

        let unreadable = crate::protocol::decode::<ClientMsg>(&[0xc1]).unwrap_err();
        assert!(skips_unreadable(PROTOCOL_VERSION + 1, &unreadable));
        // From this version or an older one, a frame that will not decode is a broken stream.
        assert!(!skips_unreadable(PROTOCOL_VERSION, &unreadable));
        assert!(!skips_unreadable(PROTOCOL_VERSION - 1, &unreadable));
        assert!(!skips_unreadable(
            PROTOCOL_VERSION + 1,
            &anyhow::anyhow!("the pipe closed")
        ));
    }

    #[test]
    fn worktrees_of_trusted_repos_are_trusted() {
        let dir = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-trust-{}"),
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("claude.json");
        std::fs::write(
            &f,
            r#"{"projects":{"c:/code/app":{"hasTrustDialogAccepted":true}},"other":1}"#,
        )
        .unwrap();
        super::trust_in(
            &f,
            std::path::Path::new("C:/code/app"),
            std::path::Path::new("C:/code/app-worktrees/x"),
        );
        super::trust_in(
            &f,
            std::path::Path::new("C:/code/nope"),
            std::path::Path::new("C:/code/nope-wt"),
        );
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
        assert_eq!(
            v["projects"]["C:/code/app-worktrees/x"]["hasTrustDialogAccepted"],
            true
        );
        assert!(
            v["projects"].get("C:/code/nope-wt").is_none(),
            "never trusts what you didn't"
        );
        assert_eq!(v["other"], 1, "the rest of the file is kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_worktrees_trusted_at_once_are_both_trusted() {
        let dir = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-trust-both-{}"),
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("claude.json");
        for round in 0..30 {
            std::fs::write(
                &f,
                r#"{"projects":{"c:/code/app":{"hasTrustDialogAccepted":true}}}"#,
            )
            .unwrap();
            let start = std::sync::Arc::new(std::sync::Barrier::new(2));
            let trusts: Vec<_> = ["a", "b"]
                .into_iter()
                .map(|name| {
                    let (f, start) = (f.clone(), start.clone());
                    std::thread::spawn(move || {
                        start.wait();
                        super::trust_in(
                            &f,
                            std::path::Path::new("C:/code/app"),
                            &std::path::Path::new("C:/code/app-worktrees").join(name),
                        );
                    })
                })
                .collect();
            for trust in trusts {
                trust.join().unwrap();
            }
            let v: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
            for name in ["a", "b"] {
                assert_eq!(
                    v["projects"][format!("C:/code/app-worktrees/{name}")]["hasTrustDialogAccepted"],
                    true,
                    "round {round}: worktree {name} lost its trust"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
