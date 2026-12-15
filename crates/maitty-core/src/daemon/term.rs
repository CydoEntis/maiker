//! One pseudoterminal and the process in it. Reading happens on a dedicated thread that
//! feeds the daemon's event loop; everything else is touched only from the loop.

use super::Ev;
use crate::config::Config;
use crate::protocol::{
    ExitInfo, IgnoredReport, Interrupted, PermissionAsk, Status, SubagentActivity, SubagentState, Surface, TermId, TurnEvent, WorktreePort,
    TurnKind,
};
use anyhow::{Context, Result};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Far past any real screen.
const MAX_COLS: u16 = 2000;
const MAX_ROWS: u16 = 1000;
const MAX_PENDING_MARKS: usize = 64;
/// How long a spinner in an agent's title may stand still before it no longer says the agent
/// works: a turning one changes many times a second.
pub(super) const TITLE_SPINNER_STILL: Duration = Duration::from_secs(10);

/// The glyphs agents turn in their titles while they work: braille dots, and Claude Code's half
/// circles (2.1.228+).
fn is_spinner(glyph: char) -> bool {
    matches!(glyph, '\u{2800}'..='\u{28FF}' | '\u{25D0}'..='\u{25D3}')
}
/// The timeline's word for a status: none for a pane with no agent, or a value this build does not know.
fn turn_kind(status: Status) -> Option<TurnKind> {
    match status {
        Status::Working => Some(TurnKind::Working),
        Status::Blocked => Some(TurnKind::NeedsYou),
        Status::Done => Some(TurnKind::Done),
        Status::Idle => Some(TurnKind::Idle),
        Status::None | Status::Unknown => None,
    }
}

/// How much of the ring a desktop pane is replayed: it keeps about ten thousand lines of scrollback.
const DESKTOP_REPLAY_BYTES: usize = 1 << 20;
pub(super) const TIMELINE_KEPT: usize = 60;
/// How many refused status reports a pane keeps to show (`Term::ignore_report`).
pub(super) const IGNORED_KEPT: usize = 20;

#[derive(Default)]
pub struct Callbacks {
    pub title: String,
    pub title_changed: bool,
    /// When the title last changed to a different text: a spinner in it that has stopped
    /// turning is not a turn under way (`Term::live_title`).
    pub title_set_at: Option<Instant>,
    /// Text the program copied (OSC 52), waiting to go to the user's clipboard.
    pub copied: Option<String>,
    /// The program rang the bell.
    pub rang: bool,
    pub progress: String,
    /// Prompt marks the shell sent (OSC 133), waiting to be put on the pane's timeline: the
    /// letter (A prompt, C command start, D command end) and what followed it.
    pub marks: Vec<(u8, String)>,
}

impl vt100::Callbacks for Callbacks {
    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        if params.first() == Some(&b"133".as_slice())
            && let Some(mark) = params.get(1).and_then(|part| part.first())
            && matches!(mark, b'A' | b'C' | b'D')
        {
            // Bounded: a pane nobody reads must not grow without end.
            if self.marks.len() < MAX_PENDING_MARKS {
                let rest = params
                    .get(2)
                    .map(|part| String::from_utf8_lossy(part).into_owned());
                self.marks.push((*mark, rest.unwrap_or_default()));
            }
            return;
        }
        if params.first() == Some(&b"9".as_slice()) && params.get(1) == Some(&b"4".as_slice()) {
            self.progress = params
                .iter()
                .skip(1)
                .map(|part| String::from_utf8_lossy(part))
                .collect::<Vec<_>>()
                .join(";");
        }
    }
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        let title = String::from_utf8_lossy(title).trim().to_string();
        if title != self.title {
            self.title_set_at = Some(Instant::now());
        }
        self.title = title;
        self.title_changed = true;
    }

    fn audible_bell(&mut self, _: &mut vt100::Screen) {
        self.rang = true;
    }

    fn copy_to_clipboard(&mut self, _: &mut vt100::Screen, _ty: &[u8], data: &[u8]) {
        // Plain text only, and not absurdly large (like herdr: 192 KiB).
        if data.len() <= 256 * 1024
            && let Some(bytes) = base64_decode(data)
            && let Ok(text) = String::from_utf8(bytes)
        {
            self.copied = Some(text);
        }
    }
}

fn base64_decode(s: &[u8]) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a') as u32 + 26,
            b'0'..=b'9' => (c - b'0') as u32 + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        })
    };
    let clean: Vec<u8> = s
        .iter()
        .copied()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
        .collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..chunk.len().saturating_sub(1)]);
    }
    Some(out)
}

pub struct Term {
    pub id: TermId,
    pub conversation_id: Option<crate::conversation::ConversationId>,
    pty: Pty,
    /// To the pane's input thread (see `input_thread`).
    writer: std::sync::mpsc::SyncSender<InputChunk>,
    pub pid: Option<u32>,
    pub process_exited: bool,
    /// The daemon stopped its process on purpose (`kill_tree`), so a failed exit is no crash.
    pub killed: bool,
    /// The daemon's own view of the screen, for status patterns and `<app> read`.
    pub parser: vt100::Parser<Callbacks>,
    ring: VecDeque<u8>,
    ring_cap: usize,
    /// Output since it was last saved to disk.
    pub output_changed: bool,
    pub cols: u16,
    pub rows: u16,
    pub process: String,
    /// The machine an ssh-like client in the pane is connected to.
    pub remote: Option<String>,
    /// A floating pane (`<app> popup`), in no workspace.
    pub popup: bool,
    /// The app that started it. Only that app may list, type into or resize it (ADR 0004).
    pub owner: Surface,
    pub agent: Option<String>,
    pub status: Status,
    /// When the status last changed (unix seconds), for "working 3m".
    pub status_since: u64,
    /// What set the status: a hook's event, a pattern on screen, you.
    pub status_why: String,
    /// What happened in the pane lately, oldest first (`Term::note`).
    pub timeline: VecDeque<TurnEvent>,
    /// Status reports for this pane the daemon refused lately, oldest first (`Term::ignore_report`).
    pub ignored_reports: VecDeque<IgnoredReport>,
    /// The ports of the worktree it was started in, set in its environment (MAITTY-692).
    pub ports: Vec<WorktreePort>,
    /// An agent that was mid-turn when the daemon restarted; see `TermInfo::interrupted`.
    pub interrupted: Option<Interrupted>,
    /// The conversation id of the agent `interrupted` offers back. The pane runs a shell, so it is
    /// not `session`; closing the pane keeps it in Recent so it can still be reopened.
    pub interrupted_session: Option<String>,
    /// The last command's failure; see `ExitInfo`. In memory only.
    pub exit: Option<ExitInfo>,
    /// The permission prompt the agent's own hook said it is stopped on, cleaned; kept only
    /// while the pane needs you (`Term::ask_now`). In memory only.
    pub ask: Option<PermissionAsk>,
    /// The agent whose hook reported `ask`: the screen check for it follows this, not `agent`,
    /// which a later report can change or clear while the prompt is still up.
    pub ask_agent: Option<String>,
    /// The last hook it reported (its event) and the last thing the screen showed that
    /// changed its status, each with when (unix seconds): the evidence "why" lays out.
    pub last_hook: Option<(String, u64)>,
    pub last_hook_at: Option<Instant>,
    pub hooked_process_seen: bool,
    pub last_screen: Option<(String, u64)>,
    pub last_process: u64,
    /// The status (by when it began) a phone alert went out for, so it goes once.
    pub phoned: u64,
    /// The last desktop alert the server rang for it (no window open): its status, when.
    pub alerted: Option<(Status, std::time::Instant)>,
    /// The queued attention status and when it can ring if still current.
    pub alert_due: Option<(Status, std::time::Instant)>,
    /// When the windows were last told this pane finished, while that finish stands: one that
    /// did not last long enough to be said is forgotten.
    pub finish_said: Option<std::time::Instant>,
    /// Hooks reported for this agent session: trust them over heuristics.
    pub hooked: bool,
    /// The config folder the pane's Claude runs with, read off its process (`scan`); in memory only.
    pub claude_dir: Option<PathBuf>,
    /// Why its hooks never report, when the daemon knows (`hook_repair`); in memory only.
    pub hook_problem: Option<crate::protocol::HookProblem>,
    pub hook_watch: super::hook_repair::HookWatch,
    pub last_output: Instant,
    pub last_input: Instant,
    /// The command the pane was started with (None for a plain shell).
    pub cmd: Option<String>,
    /// The pane was started as an agent (its command is an agent's), not as a shell that an agent
    /// was typed into later. Set once at start and kept across restarts: it is what lets the
    /// daemon end the shell an ended agent leaves behind, and lets a window tell that shell from
    /// a terminal the person opened (`Daemon::close_ended_agents`).
    pub began_as_agent: bool,
    /// Agent session id from hooks, for resuming after a restart.
    pub session: Option<String>,
    /// The effort the agent's own files say it runs at (`usage::poll_effort`); not kept across a restart.
    pub effort: Option<String>,
    /// The model and effort the agent last said it runs, kept across a restart so a resume comes back on them
    /// (`Daemon::resume_cmd`). Unlike `effort`, a read that finds nothing leaves it as it was.
    pub runs_with: crate::conversation::TurnChoice,
    pub cwd: PathBuf,
    /// The agent's last prompt, for its card.
    pub summary: String,
    /// The agent's last message.
    pub said: String,
    /// The pane's last lines when its turn ended, kept only while `said` is empty.
    pub last_lines: String,
    /// Git facts for `cwd`: branch, and whether it's a linked worktree.
    pub head: Option<crate::gitfs::Head>,
    /// Running subagents: (id, kind).
    pub subagents: Vec<(String, String)>,
    /// Codex's native lifecycle hooks have become authoritative for this thread.
    pub subagent_hooks_seen: bool,
    /// Runtime-reported child lifecycle, retained after completion for inspection.
    pub subagent_activity: Vec<SubagentActivity>,
    /// The shell reports its directory itself (OSC 7 / 9;9); trust that over process scans.
    pub cwd_reported: bool,
    /// `cwd` came from the running agent; process scans leave it alone until that agent ends.
    pub cwd_from_agent: bool,
    /// Stopped by an older the app version; resumes when focused.
    pub asleep: bool,
    /// Text and background colour answered to OSC 10 / 11 queries.
    colors: ((u8, u8, u8), (u8, u8, u8)),
    /// The program asked to be told when the colours turn light or dark (mode 2031).
    color_updates: bool,
    /// ConPTY turned on win32-input-mode (`ESC [ ? 9001 h`).
    pub win32_input: bool,
    /// "Done" arrived while subagents were still running: hold it until they finish.
    pub done_held: Option<Instant>,
    /// The agent's own turn is over (its own stop, not a helper's), though helpers it started
    /// may still keep it working: it is back at its prompt and takes a message.
    pub own_turn_over: bool,
    /// The helper whose question (a permission ask) the agent's "needs you" is: its next news
    /// means it was answered and carries on.
    pub blocked_by_helper: Option<String>,
    /// The text whose Enter is pending was an agent command (`/resume`): many open a menu and
    /// report no prompt, so a second Enter would pick from it.
    pub enter_after_command: bool,
    /// Its turn stopped with background work still in flight: done for now, but it carries on
    /// by itself when that work ends, so the finish isn't announced.
    pub awaiting_background: bool,
    /// The background tasks still running at its last stop: one of those (a dev server) is no
    /// reason to hold a later turn's finish.
    pub background_known: Vec<String>,
    /// Background work a helper started itself: (helper id, task id). A helper whose turn ends
    /// while one of these runs is waiting on it, not finished: it wakes when the work ends.
    pub helper_work: Vec<(String, String)>,
    /// When a subagent last showed signs of life (started, used a tool, asked something).
    pub subagent_seen: Option<Instant>,
    /// The agent's progress indicator (OSC 9;4) went away: an Esc-cancel ends no turn by hook.
    pub progress_off: Option<Instant>,
    /// When a hook last said "working" (late duplicate permission pings are ignored).
    pub last_working_hook: Option<Instant>,
    /// The last turn-end hook (or pane start), compared to input without wall-clock rounding.
    pub last_turn_end: Instant,
    /// When Enter was last typed outside a question: what starts a turn in an agent with no
    /// hooks. A working read off its title alone with none since the last turn end was the agent
    /// starting up, and ends idle, not done.
    pub turn_seen_at: Option<Instant>,
    /// This turn's end has been acted on (its check started or declined); the screen and the
    /// hook can both report one turn ending. A new working turn clears it.
    pub turn_end_handled: bool,
    /// This turn's folder is still to be kept as it ends. Cleared once kept, and for a
    /// finish guessed from a title blink; a new turn sets it, as `turn_end_handled` clears.
    pub after_snapshot_due: bool,
    /// The snapshot this turn's files began from (the one taken, or found unchanged, as it began),
    /// so its end can count the files it changed. None until that snapshot is kept.
    pub turn_base: Option<String>,
    /// Activity present at turn end must not reopen that turn unless its live footer changes.
    pub ended_activity: Option<String>,
    pub screen_blocked_from: Option<Status>,
    /// Working with no output and no hook report since then (unix seconds): may be stuck.
    pub quiet_since: Option<u64>,
    /// The tail of this turn's tool calls, as fingerprints; never saved.
    pub call_run: super::repeats::CallRun,
    /// How many calls a repeat has reached (`CallRun::repeats`), while the agent works.
    pub repeats: Option<u32>,
    /// When it last started needing you (cleared when it stops).
    pub blocked_at: Option<Instant>,
    /// Processes known to run inside this pane (trusted to report its status).
    pub trusted: std::collections::HashSet<u32>,
    /// A secret only this pane's processes have (<APP>_PANE_TOKEN).
    pub token: String,
    /// What it may do through the app, if you set it for this pane (else `[mcp] grants`).
    pub grants: Option<Vec<String>>,
    /// The pane whose agent started this one, if one did.
    pub started_by: Option<TermId>,
    /// The chat whose agent started this one, if one did (ADR 0016); never set with `started_by`.
    pub started_by_chat: Option<crate::conversation::ConversationId>,
    /// The session whose tab this pane is in, when not its own.
    pub tab_of: Option<TermId>,
    /// Whether this pane's agent may start helpers, and what it is waiting on you for.
    pub helpers: super::helpers::HelperState,
    /// Finished and not seen before a restart: stays "done" once it's back.
    pub restore_unseen: bool,
    /// Typed while it was asleep: delivered once it's back up (or after a few seconds).
    pub pending_input: Option<(Vec<u8>, Instant)>,
    /// A message for the agent starting here, typed in once it takes input (`SendWhenReady`).
    pub held_message: Option<HeldMessage>,
    /// Its start is held until the session that started it has a free slot
    /// (`helper_queue.rs`); only a shell runs here until then.
    pub waiting: Option<super::helper_queue::Waiting>,
    /// Its branch has had commits that were nowhere else: once they are somewhere else,
    /// its work is merged (a branch that never had any is merely new).
    /// The account it runs as, if its command says one (`<app> account <name> -- …`).
    pub account: Option<String>,
    /// Follow-ups to type into it when its turn is over, next first.
    pub queue: std::collections::VecDeque<String>,
    /// When the last of them went in: the next waits for the turn that one starts.
    pub queue_sent: Option<Instant>,
    /// The agent's conversation file (from hooks).
    pub transcript: Option<PathBuf>,
    /// Context and cost, as the agent last reported them.
    pub usage: crate::protocol::Usage,
    /// Stopped by a plan limit: "continue" goes at this time (unix seconds).
    pub resume_at: Option<u64>,
    /// Its project's checkpoints: their latest results and the failures the user overrode.
    pub checks: super::check::Checks,
    /// When the app last said "continue" to it.
    pub continued: Option<Instant>,
    /// A worktree this agent moves into when its turn ends.
    pub pending_move: Option<PathBuf>,
    /// A prewarmed agent waiting in a spare worktree: not shown anywhere until it's used.
    pub spare: bool,
    /// How many process scans in a row found no agent here while the pane has one
    /// (`AGENT_MISSING_SCANS`).
    pub agent_missed: u8,
    /// When the agent this pane was started as said its session ended (its own hook), while the
    /// pane still waits to end with it; see `Daemon::close_ended_agents`. In memory only.
    pub agent_ended: Option<Instant>,
    /// When the Enter that ends a message the daemon typed for the agent was sent, while the agent
    /// has not yet reported anything since; see `enter_again_due`. In memory only.
    pub enter_sent: Option<Instant>,
    /// Closed with an undo window: when, and by which client. Hidden from snapshots and saves
    /// while its process keeps running, until `finish_closes` ends it or `UndoClose` clears this.
    pub closing: Option<(Instant, super::ClientId)>,
    /// Memory used by what runs in it (bytes), from the process scan.
    pub mem: u64,
    /// CPU used by what runs in it, as a share of the whole machine (0 to 100).
    pub cpu: f32,
    /// When this pane was started.
    pub born: Instant,
    /// It rang the bell while you weren't looking at it.
    pub bell: bool,
    /// Codex has sent a lifecycle hook (a prompt, a tool, an approval), so its turns start and
    /// stop by hook and the screen is no longer read for them. A pane whose hooks are not
    /// installed or not trusted never sets it and keeps the screen guess.
    pub lifecycle_hooks: bool,
    /// The name given in the agent (/rename), its first prompt, and its model.
    pub name: String,
    pub first_prompt: String,
    /// Rename pane.
    pub label: String,
    /// Pinned to the top of its project (Pin pane).
    pub pinned: bool,
    /// Put away from the project lists; it keeps running (Archive pane).
    pub archived: bool,
    /// The merged pull request it was put away for (`sessions.put_away_merged`): once brought
    /// back, the same merge never puts it away again.
    pub put_away_for: Option<String>,
    /// Snoozed until this time (unix seconds); cleared then, or when it needs you.
    pub snoozed_until: Option<u64>,
    pub model: String,
}

/// Where a pane's terminal is: in this daemon, or in the pane host, which keeps it running
/// while the daemon restarts (ADR 0022).
enum Pty {
    Local {
        master: Box<dyn MasterPty + Send>,
        killer: Box<dyn ChildKiller + Send + Sync>,
    },
    Hosted(Arc<crate::pane_host::Link>),
}

/// A hosted pane's input, written through the host.
struct HostInput {
    link: Arc<crate::pane_host::Link>,
    id: TermId,
}

impl Write for HostInput {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if !self.link.alive() {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        self.link.send(crate::pane_host::ToHost::Write { id: self.id, data: data.to_vec() });
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub struct SpawnSpec<'a> {
    pub id: TermId,
    /// The pane host to start it in; none starts it in this daemon.
    pub host: Option<&'a Arc<crate::pane_host::Link>>,
    pub cmd: Option<&'a str>,
    pub direct: Option<DirectCommand>,
    pub cwd: &'a Path,
    pub cols: u16,
    pub rows: u16,
    /// Run the command and end with it (a popup), rather than keep a shell after.
    pub once: bool,
    /// More environment for it: the ports of the worktree it starts in.
    pub env: &'a [(String, String)],
}

pub struct DirectCommand {
    pub executable: PathBuf,
    pub args: Vec<std::ffi::OsString>,
    pub environment: Vec<(std::ffi::OsString, std::ffi::OsString)>,
}

#[derive(Debug, PartialEq)]
enum Query {
    CursorPosition,
    Status,
    PrimaryAttributes,
    SecondaryAttributes,
    /// OSC 10 / 11 "?", ended by ST (true) or BEL.
    Foreground(bool),
    Background(bool),
    /// "Are you light or dark?" (`CSI ? 996 n`).
    ColorScheme,
}

const QUERIES: &[(&[u8], Query)] = &[
    (b"\x1b]10;?\x07", Query::Foreground(false)),
    (b"\x1b]10;?\x1b\\", Query::Foreground(true)),
    (b"\x1b]11;?\x07", Query::Background(false)),
    (b"\x1b]11;?\x1b\\", Query::Background(true)),
    (b"\x1b[?996n", Query::ColorScheme),
    (b"\x1b[6n", Query::CursorPosition),
    (b"\x1b[5n", Query::Status),
    (b"\x1b[0c", Query::PrimaryAttributes),
    (b"\x1b[c", Query::PrimaryAttributes),
    (b"\x1b[>0c", Query::SecondaryAttributes),
    (b"\x1b[>c", Query::SecondaryAttributes),
];

/// Earliest terminal query in `data`: (offset, length, kind).
fn find_query(data: &[u8]) -> Option<(usize, usize, &'static Query)> {
    let mut i = 0;
    while let Some(p) = data[i..].iter().position(|&b| b == 0x1b) {
        let at = i + p;
        for (seq, q) in QUERIES {
            if data[at..].starts_with(seq) {
                return Some((at, seq.len(), q));
            }
        }
        i = at + 1;
    }
    None
}

/// The report of a light or dark terminal for a background colour (`CSI ? 997 ; 1 n` dark, `; 2 n` light).
fn color_scheme_report((r, g, b): (u8, u8, u8)) -> Vec<u8> {
    let light = 299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) > 127_500;
    if light { b"\x1b[?997;2n".to_vec() } else { b"\x1b[?997;1n".to_vec() }
}

/// The last working-directory report in `data`: OSC 7 (`file://host/path`, most shells
/// and prompts) or OSC 9;9 (Windows Terminal's convention, oh-my-posh, starship).
fn find_cwd_report(data: &[u8]) -> Option<PathBuf> {
    let text = String::from_utf8_lossy(data);
    let mut found = None;
    for (intro, url) in [("\x1b]7;", true), ("\x1b]9;9;", false)] {
        let mut rest = &text[..];
        while let Some(i) = rest.find(intro) {
            rest = &rest[i + intro.len()..];
            let end = rest.find(['\x07', '\x1b']).unwrap_or(rest.len());
            let body = &rest[..end];
            let path = if url {
                from_file_url(body)
            } else {
                Some(body.trim_matches('"').to_string())
            };
            if let Some(p) = path.filter(|p| !p.is_empty()) {
                found = Some(PathBuf::from(p));
            }
        }
    }
    found
}

fn from_file_url(url: &str) -> Option<String> {
    let rest = url.strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    let raw = path.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex = (raw[i] == b'%' && i + 2 < raw.len())
            .then(|| {
                std::str::from_utf8(&raw[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
            })
            .flatten();
        match hex {
            Some(b) => {
                bytes.push(b);
                i += 3;
            }
            None => {
                bytes.push(raw[i]);
                i += 1;
            }
        }
    }
    let s = String::from_utf8_lossy(&bytes).into_owned();
    // "/C:/Users/x" -> "C:/Users/x"
    let b = s.as_bytes();
    if b.len() >= 3 && b[0] == b'/' && b[2] == b':' {
        return Some(s[1..].to_string());
    }
    Some(s)
}

/// Build the argv for a pane: a plain shell, or a command run inside one so PATH lookups,
/// `.cmd` shims and aliases work, and the pane falls back to the shell when it exits.
/// PowerShell doesn't tell the terminal where it is. This wraps whatever prompt the user's
/// profile set up so each prompt also reports the directory (OSC 9;9, the Windows Terminal
/// convention), which keeps the sidebar, splits and restores in the right folder. Runs after
/// the profile; uses no double quotes so it survives Windows argument quoting.
const PWSH_CWD_HOOK: &str = concat!(
    "$global:__",
    env!("APP_COMMAND"),
    "Prompt = $function:prompt; \
function global:prompt { [Console]::Write([char]27 + ']133;A' + [char]7); $l = $executionContext.SessionState.Path.CurrentLocation; \
if ($l.Provider.Name -eq 'FileSystem') { [Console]::Write([char]27 + ']9;9;' + [char]34 + $l.ProviderPath + [char]34 + [char]7) }; \
& $global:__",
    env!("APP_COMMAND"),
    "Prompt }"
);

/// The agents the app knows by name, which get a worktree even when no quick agent is set up.
const BUILT_IN_AGENTS: [&str; 4] = ["claude", "codex", "gemini", "opencode"];

/// The program a quick agent's command runs, when it is a plain name looked up on `PATH`
/// (not a path, not one that starts with `VAR=value`): `claude` for `claude --model {prompt}`.
/// It, not the agent's own name, is what gets typed into a shell: an agent named `work` that
/// runs `claude` is started by typing `claude`.
fn quick_agent_program(command: &str) -> Option<&str> {
    let program = command.split_whitespace().next()?;
    let plain = program
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    plain.then_some(program)
}

/// Agents that, typed into a pane's shell in a repo's main checkout, start in a new
/// worktree of their own: the built-in ones and the programs the quick-prompt agents run.
fn worktree_agents(cfg: &Config) -> Vec<String> {
    if !cfg.worktree.per_agent {
        return Vec::new();
    }
    let mut names: Vec<String> = BUILT_IN_AGENTS.iter().map(|n| n.to_string()).collect();
    for a in &cfg.quick.agents {
        if let Some(program) = quick_agent_program(&a.command)
            && !names.iter().any(|n| n == program)
        {
            names.push(program.to_string());
        }
    }
    names
}

/// This program's path, for the shell functions written into a pane's start-up file. An update
/// replaces the file while the daemon still runs the old image, and the kernel then names the
/// running one `<path> (deleted)`: written as it is, every agent function called a program that
/// does not exist until the daemon was restarted. The installed path is the one that is there.
fn own_exe() -> String {
    crate::installed_executable::installed_executable()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| env!("APP_COMMAND").into())
}

/// For each agent, a shell function that asks the app for the folder to start in (`<app>
/// agent-dir`), goes there, then runs the real agent. PowerShell's has no double quotes
/// (see `PWSH_CWD_HOOK`). The real agent is run with `DONE_VAR` set, so the launcher it
/// reaches through PATH (`crate::shim`) does not ask a second time; PowerShell's skips the
/// launcher folder instead.
fn agent_functions(shell: &str, agents: &[String], exe: &str) -> String {
    let done = crate::shim::DONE_VAR;
    match shell {
        "pwsh" | "powershell" => {
            let exe = exe.replace('\'', "''");
            let shim = crate::shim::dir().display().to_string().replace('\'', "''");
            agents
                .iter()
                .map(|a| {
                    // An agent that always needs the launcher goes through it, told that the folder is
                    // settled: the launcher adds the flag that keeps its pane its own.
                    if crate::shim::always_launched().any(|launched| launched == a.as_str()) {
                        return format!(
                            "; function global:{a} {{ $d = & '{exe}' agent-dir {a} @args; if ($d) {{ Set-Location -LiteralPath $d }}; \
$env:{done} = '1'; try {{ & '{exe}' agent-launch {a} @args }} finally {{ Remove-Item Env:{done} }} }}"
                        );
                    }
                    format!(
                        "; function global:{a} {{ $d = & '{exe}' agent-dir {a} @args; if ($d) {{ Set-Location -LiteralPath $d }}; \
& (Get-Command {a} -CommandType Application,ExternalScript | Where-Object {{ -not $_.Source.StartsWith('{shim}', [StringComparison]::OrdinalIgnoreCase) }} | Select-Object -First 1) @args }}"
                    )
                })
                .collect()
        }
        "fish" => {
            let exe = exe.replace('\\', "\\\\").replace('\'', "\\'");
            agents.iter().map(|a| format!("function {a}; set -l d ('{exe}' agent-dir {a} $argv); if test -n \"$d\"; cd $d; end; env {done}=1 {a} $argv; end\n")).collect()
        }
        _ => {
            let exe = exe.replace('\'', "'\\''");
            agents.iter().map(|a| format!("{a}() {{ local d; d=$('{exe}' agent-dir {a} \"$@\") && [ -n \"$d\" ] && cd \"$d\"; {done}=1 command {a} \"$@\"; }}\n")).collect()
        }
    }
}

/// The rc file a plain bash pane starts with: yours, then the agent functions. Rewritten
/// when it changes.
fn bash_rc(agents: &[String]) -> Option<PathBuf> {
    let path = crate::config::data_dir()
        .join("shell")
        .join(concat!(env!("APP_COMMAND"), ".bashrc"));
    let text = format!(
        concat!(
            "# Written by ",
            env!("APP_COMMAND"),
            " for its bash panes: your ~/.bashrc, then agents started in their own worktrees.\n\
[ -f ~/.bashrc ] && . ~/.bashrc\n{}{}"
        ),
        agent_functions("bash", agents, &own_exe()),
        crate::shim::keep_first("bash", &crate::shim::dir())
    );
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        std::fs::create_dir_all(path.parent()?).ok()?;
        std::fs::write(&path, text).ok()?;
    }
    Some(path)
}

/// What the app's zsh panes read first (as their `$ZDOTDIR/.zshenv`): your own `ZDOTDIR` put
/// back (so zsh goes on to your `.zshrc` as usual), your `.zshenv`, then the agent functions.
fn zsh_env(agents: &[String]) -> String {
    format!(
        concat!("# Written by ", env!("APP_COMMAND"), " for its zsh panes: your own startup files, then agents started in their own worktrees.
if [ -n \"${{", env!("APP_ENV"), "_ZDOTDIR+x}}\" ]; then ZDOTDIR=\"$", env!("APP_ENV"), "_ZDOTDIR\"; else unset ZDOTDIR; fi
unset ", env!("APP_ENV"), "_ZDOTDIR
[ -f \"${{ZDOTDIR:-$HOME}}/.zshenv\" ] && . \"${{ZDOTDIR:-$HOME}}/.zshenv\"
{}{}"),
        agent_functions("zsh", agents, &own_exe()),
        crate::shim::keep_first("zsh", &crate::shim::dir())
    )
}

/// The folder a plain zsh pane gets as its `ZDOTDIR` (holding `zsh_env`). Rewritten when it
/// changes.
fn zsh_dir(agents: &[String]) -> Option<PathBuf> {
    let dir = crate::config::data_dir().join("shell").join("zsh");
    let path = dir.join(".zshenv");
    let text = zsh_env(agents);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&path, text).ok()?;
    }
    Some(dir)
}

fn argv(cfg: &Config, cmd: Option<&str>, once: bool) -> Vec<String> {
    let mut shell = cfg.shell_command();
    let cmd = cmd.filter(|c| !c.trim().is_empty());
    let exe = Path::new(&shell[0])
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    // Once: the shell runs the command and ends with it (so the pane does too).
    if once && let Some(c) = cmd {
        let flag = match exe.as_str() {
            "pwsh" | "powershell" => "-Command",
            "cmd" => "/C",
            "nu" => "-c",
            _ => "-ic",
        };
        shell.extend([flag.to_string(), c.to_string()]);
        return shell;
    }
    let agents = worktree_agents(cfg);
    let plain = shell.len() == 1;
    match (exe.as_str(), cmd) {
        ("pwsh" | "powershell", cmd) if cfg.shell_integration => {
            let hook = format!(
                "{PWSH_CWD_HOOK}{}",
                agent_functions(&exe, &agents, &own_exe())
            );
            let script = match cmd {
                Some(c) => format!("{hook}; {c}"),
                None => hook,
            };
            shell.extend(["-NoExit".into(), "-Command".into(), script]);
        }
        ("bash", None) if plain && !agents.is_empty() => {
            if let Some(rc) = bash_rc(&agents) {
                shell.extend(["--rcfile".into(), rc.display().to_string()]);
            }
        }
        ("fish", None) if plain && !agents.is_empty() => shell.extend([
            "-C".into(),
            format!(
                "{}{}",
                agent_functions("fish", &agents, &own_exe()),
                crate::shim::keep_first("fish", &crate::shim::dir())
            ),
        ]),
        (_, None) => {}
        ("pwsh" | "powershell", Some(c)) => {
            shell.extend(["-NoExit".into(), "-Command".into(), c.into()])
        }
        ("cmd", Some(c)) => shell.extend(["/K".into(), c.into()]),
        ("nu", Some(c)) => shell.extend(["-e".into(), c.into()]),
        (_, Some(c)) => {
            let sh = shell[0].clone();
            shell.extend(["-ic".into(), format!("{c}; exec {sh}")]);
        }
    }
    shell
}

/// Sets `key` on a pane under every name it has had (ADR 0012).
fn set_pane_env(cmd: &mut CommandBuilder, key: &str, value: impl AsRef<std::ffi::OsStr>) {
    for name in maitty_shared::brand::env_names(key) {
        cmd.env(name, value.as_ref());
    }
}

/// A pane works on this machine: `--remote` routing the daemon was started under (its host,
/// ssh program and remote command) must not make the pane's own `maiker` reach another one.
fn remove_remote_route(cmd: &mut CommandBuilder) {
    for key in crate::ipc::remote_route_env() {
        cmd.env_remove(key);
    }
}

/// How long an agent with no hooks is given to finish starting before a held message goes in.
/// One with hooks says when it is up, and is not kept waiting.
const UNHOOKED_AGENT_STARTS_WITHIN: std::time::Duration = std::time::Duration::from_secs(20);
/// How long an agent with hooks may take to report a prompt it was sent, before the Enter is pressed again.
pub const ENTER_AGAIN_AFTER: std::time::Duration = std::time::Duration::from_secs(3);

/// A message held for the agent that is starting in a pane.
pub struct HeldMessage {
    pub text: String,
    /// When the agent was first seen running here; the pane may still be a shell when the
    /// message arrives.
    agent_seen: Option<Instant>,
}

impl HeldMessage {
    pub fn new(text: &str) -> HeldMessage {
        HeldMessage {
            text: text.to_string(),
            agent_seen: None,
        }
    }

    /// Whether the agent takes input now. Never while it works or asks something: a message
    /// typed into a start-up question would answer it.
    pub fn is_due(&mut self, agent_here: bool, at_rest: bool, hooked: bool, now: Instant) -> bool {
        if !agent_here {
            self.agent_seen = None;
            return false;
        }
        let seen = *self.agent_seen.get_or_insert(now);
        at_rest && (hooked || now.duration_since(seen) >= UNHOOKED_AGENT_STARTS_WITHIN)
    }
}

#[cfg(test)]
mod held_message_tests {
    use super::{HeldMessage, UNHOOKED_AGENT_STARTS_WITHIN};
    use std::time::Instant;

    #[test]
    fn a_held_message_waits_for_the_agent_to_be_running_and_at_rest() {
        let now = Instant::now();
        let mut held = HeldMessage::new("fix the parser");
        assert!(!held.is_due(false, true, true, now), "still a shell");
        assert!(!held.is_due(true, false, true, now), "working, or asking something");
        assert!(held.is_due(true, true, true, now), "its hooks say it is up");
    }

    #[test]
    fn an_agent_without_hooks_is_given_time_to_start_first() {
        let start = Instant::now();
        let mut held = HeldMessage::new("fix the parser");
        assert!(!held.is_due(true, true, false, start));
        let later = start + UNHOOKED_AGENT_STARTS_WITHIN;
        assert!(!held.is_due(true, false, false, later), "never into a question");
        assert!(held.is_due(true, true, false, later));
    }

    #[test]
    fn the_wait_starts_again_when_the_agent_went_away_and_came_back() {
        let start = Instant::now();
        let mut held = HeldMessage::new("fix the parser");
        assert!(!held.is_due(true, true, false, start));
        let later = start + UNHOOKED_AGENT_STARTS_WITHIN;
        assert!(!held.is_due(false, true, false, later));
        assert!(!held.is_due(true, true, false, later), "seen again only now");
    }
}

impl Term {
    /// The folder it works in, by name: its checkout's, else where its shell is.
    pub fn place(&self) -> String {
        let dir = self
            .head
            .as_ref()
            .map(|h| h.top.clone())
            .unwrap_or_else(|| self.cwd.clone());
        dir.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Whether a turn that stopped with `running` background tasks is only paused: one of them
    /// began since the last stop, and the agent wakes itself when it ends.
    pub fn paused_on_new_background_work(&mut self, running: &[String]) -> bool {
        let paused = running.iter().any(|id| !self.background_known.contains(id));
        self.background_known = running.to_vec();
        paused
    }

    /// The helpers that started work of their own that is among `running`: each wakes when its
    /// work ends, so it has not finished.
    pub fn helpers_waiting_on(&self, running: &[String]) -> Vec<String> {
        let mut waiting: Vec<String> = Vec::new();
        for (helper, task) in &self.helper_work {
            if running.contains(task) && !waiting.contains(helper) {
                waiting.push(helper.clone());
            }
        }
        waiting
    }

    /// Drops every helper still counted as running but those in `keep`, with `why` as each one's
    /// last word. True when there was one.
    pub fn forget_unreported_subagents(&mut self, why: &str, keep: &[String]) -> bool {
        let before = self.subagents.len();
        self.subagents.retain(|(id, _)| keep.contains(id));
        self.helper_work.retain(|(helper, _)| keep.contains(helper));
        let mut forgot = self.subagents.len() != before;
        let now = unix_now();
        for activity in self
            .subagent_activity
            .iter_mut()
            .filter(|a| a.state.active() && !keep.contains(&a.id))
        {
            activity.state = SubagentState::ConnectionLost;
            activity.updated_at = now;
            activity.latest_activity = Some(why.to_string());
            forgot = true;
        }
        forgot
    }

    /// Stops counting a helper whose own record says it is no longer running (it stopped, failed or was lost). A
    /// helper still counted held its session as working for up to an hour, listed as stopped. True when one was dropped.
    pub fn drop_settled_subagents(&mut self) -> bool {
        let before = self.subagents.len();
        let records = &self.subagent_activity;
        self.subagents
            .retain(|(id, _)| records.iter().find(|record| record.id == *id).is_none_or(|record| record.state.active()));
        self.subagents.len() != before
    }

    /// Where its alerts say it works: repository and branch, else its folder.
    pub fn alert_place(&self) -> String {
        match &self.head {
            Some(h) => crate::alert::place_label(Some(&h.main_root), &h.top, Some(&h.branch)),
            None => crate::alert::place_label(None, &self.cwd, None),
        }
    }

    pub fn spawn(cfg: &Config, spec: SpawnSpec, tx: mpsc::Sender<Ev>) -> Result<Term> {
        let token = new_secret()?;
        let size = PtySize {
            rows: spec.rows.max(2),
            cols: spec.cols.max(2),
            pixel_width: 0,
            pixel_height: 0,
        };

        let shell_args = spec
            .direct
            .is_none()
            .then(|| argv(cfg, spec.cmd, spec.once));
        let direct_label = spec
            .direct
            .as_ref()
            .map(|command| command.executable.display().to_string());
        let mut cmd = if let Some(command) = &spec.direct {
            let mut cmd = CommandBuilder::new(command.executable.as_os_str());
            cmd.args(&command.args);
            cmd
        } else {
            let args = shell_args
                .as_ref()
                .expect("shell args exist without a direct command");
            let mut cmd = CommandBuilder::new(&args[0]);
            cmd.args(&args[1..]);
            cmd
        };
        if super::answering::look(spec.cwd, super::answering::ASKED_WITHIN).is_some_and(|seen| seen.is_dir) {
            cmd.cwd(spec.cwd);
        }
        if let Some(path) = crate::login_path::resolved() {
            cmd.env("PATH", path);
        }
        #[cfg(test)]
        if spec.direct.is_none() {
            crate::test_support::hide_agents(&mut cmd);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        for k in [
            "WT_SESSION",
            "WT_PROFILE_ID",
            "ITERM_SESSION_ID",
            "WEZTERM_PANE",
            "WEZTERM_EXECUTABLE",
            "KITTY_WINDOW_ID",
            "KITTY_PID",
            "TMUX",
            "TMUX_PANE",
            "ZELLIJ",
            "ZELLIJ_SESSION_NAME",
            "ZELLIJ_PANE_ID",
            "STY",
            "LC_TERMINAL",
            "LC_TERMINAL_VERSION",
            "TERM_SESSION_ID",
            "VSCODE_INJECTION",
            "CLAUDE_CODE_CHILD_SESSION",
        ] {
            cmd.env_remove(k);
        }
        cmd.env("TERM_PROGRAM", env!("APP_COMMAND"));
        cmd.env("TERM_PROGRAM_VERSION", env!("APP_VERSION"));
        // Under every name the variables have had: a `maitty` of an older build in the pane
        // (an installed hook, the far end of an ssh) still finds them (ADR 0012).
        cmd.env(env!("APP_ENV"), "1");
        for prefix in maitty_shared::brand::previous_env_prefixes() {
            cmd.env(prefix, "1");
        }
        set_pane_env(&mut cmd, "TERM_ID", spec.id.to_string());
        set_pane_env(&mut cmd, "PANE_TOKEN", &token);
        remove_remote_route(&mut cmd);
        if let Ok(sock) = maitty_shared::brand::env_var("SOCKET") {
            set_pane_env(&mut cmd, "SOCKET", sock);
        }
        // zsh has no flag for another rc file: a plain zsh pane starts from the app's ZDOTDIR,
        // whose .zshenv hands back to yours and adds the agent functions (as bash's --rcfile).
        let stem = shell_args
            .as_ref()
            .map(|args| Path::new(&args[0]))
            .unwrap_or_else(|| Path::new(""))
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let agents = worktree_agents(cfg);
        if stem == "zsh"
            && shell_args.as_ref().is_some_and(|args| args.len() == 1)
            && !agents.is_empty()
            && let Some(dir) = zsh_dir(&agents)
        {
            if let Ok(own) = std::env::var("ZDOTDIR") {
                cmd.env(concat!(env!("APP_ENV"), "_ZDOTDIR"), own);
            }
            cmd.env("ZDOTDIR", dir);
        }
        for (k, v) in &cfg.env {
            cmd.env(k, v);
        }
        for (k, v) in spec.env {
            cmd.env(k, v);
        }
        if let Some(command) = &spec.direct {
            for key in crate::ipc::structured_env() {
                cmd.env_remove(key);
            }
            for (key, value) in &command.environment {
                cmd.env(key, value);
            }
        }
        // A shell finds the agents' launchers first, whatever shell it is. One started with a
        // command (an agent the app starts or resumes) finds them too, for the flags some
        // agents need to report from their own pane, but never asks for a worktree: it was
        // started where it should run.
        if spec.direct.is_none() && !spec.once {
            let plain = spec.cmd.is_none_or(|c| c.trim().is_empty());
            let mut launched = agents.clone();
            for agent in crate::shim::always_launched() {
                if !launched.iter().any(|name| name == agent) {
                    launched.push(agent.to_string());
                }
            }
            match crate::shim::install(&launched, &own_exe()) {
                Ok(Some(dir)) => {
                    let path = crate::shim::path_with(&dir, cmd.get_env("PATH"));
                    cmd.env("PATH", path);
                    if !plain {
                        cmd.env(crate::shim::DONE_VAR, "1");
                    }
                }
                Ok(None) => {}
                Err(e) => tracing::warn!("agent launchers not set up: {e}"),
            }
        }

        let id = spec.id;
        let ring_cap = cfg.replay_bytes.max(64 * 1024);
        let process_executable = spec
            .direct
            .as_ref()
            .map(|command| command.executable.as_path())
            .unwrap_or_else(|| Path::new(&shell_args.as_ref().expect("shell args")[0]));
        let process = process_executable
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (pty, pid, writer) = if let Some(link) = spec.host {
            let keep = crate::pane_host::Keep { token: token.clone(), process: process.clone() };
            let pid = link
                .spawn(id, &cmd, size.rows, size.cols, ring_cap, &keep)
                .map_err(|error| spawn_failed(direct_label.as_deref(), shell_args.as_deref().unwrap_or_default(), &error))?;
            let writer = input_thread(Box::new(HostInput { link: link.clone(), id }));
            (Pty::Hosted(link.clone()), pid, writer)
        } else {
            let pair = native_pty_system().openpty(size).context("opening pty")?;
            let mut child = pair
                .slave
                .spawn_command(cmd)
                .map_err(|error| spawn_failed(direct_label.as_deref(), shell_args.as_deref().unwrap_or_default(), &error))?;
            drop(pair.slave);
            let pid = child.process_id();
            let killer = child.clone_killer();
            let mut reader = pair.master.try_clone_reader()?;
            let writer = input_thread(pair.master.take_writer()?);
            let out_tx = tx.clone();
            std::thread::Builder::new()
                .name(format!("pty-read-{id}"))
                .spawn(move || {
                    let mut buf = vec![0u8; 64 * 1024];
                    loop {
                        match reader.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                if out_tx
                                    .blocking_send(Ev::Output(id, buf[..n].to_vec()))
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        }
                    }
                    let _ = out_tx.blocking_send(Ev::Exited(id));
                })?;
            // ConPTY keeps the output pipe open after the child exits, so wait on the child too.
            std::thread::Builder::new()
                .name(format!("pty-wait-{id}"))
                .spawn(move || {
                    let failed = child.wait().is_ok_and(|status| !status.success());
                    let _ = tx.blocking_send(Ev::ProcessExited(id, failed));
                })?;
            (Pty::Local { master: pair.master, killer }, pid, writer)
        };
        let mut t = Term::with(cfg, id, pty, writer, pid, size, process, token, spec.cwd);
        t.cmd = spec
            .cmd
            .filter(|c| !c.trim().is_empty())
            .map(str::to_string)
            .or(direct_label);
        Ok(t)
    }

    /// A pane the pane host kept running while the daemon restarted (ADR 0022), its screen
    /// rebuilt from the output the host kept. Its id and secret are the ones it was started
    /// with: the program in it still has them.
    pub fn adopt(
        cfg: &Config,
        link: &Arc<crate::pane_host::Link>,
        hosted: crate::pane_host::HostedPane,
        cwd: &Path,
    ) -> Result<Term> {
        let keep: crate::pane_host::Keep =
            rmp_serde::from_slice(&hosted.keep).context("reading what the pane host kept")?;
        let size = PtySize { rows: hosted.rows.max(2), cols: hosted.cols.max(2), pixel_width: 0, pixel_height: 0 };
        let id = hosted.id;
        let writer = input_thread(Box::new(HostInput { link: link.clone(), id }));
        let mut t = Term::with(cfg, id, Pty::Hosted(link.clone()), writer, hosted.pid, size, keep.process, keep.token, cwd);
        t.replay_kept(&hosted.output);
        Ok(t)
    }

    /// Feed output that was already answered (a hosted pane's, kept while no daemon ran) to the
    /// screen and the ring, answering none of its queries: their answers went long ago.
    fn replay_kept(&mut self, data: &[u8]) {
        self.parser.process(data);
        self.ring.extend(data);
        let excess = self.ring.len().saturating_sub(self.ring_cap);
        self.ring.drain(..excess);
    }

    #[allow(clippy::too_many_arguments)]
    fn with(
        cfg: &Config,
        id: TermId,
        pty: Pty,
        writer: std::sync::mpsc::SyncSender<InputChunk>,
        pid: Option<u32>,
        size: PtySize,
        process: String,
        token: String,
        cwd: &Path,
    ) -> Term {
        let now = Instant::now();
        Term {
            id,
            pty,
            writer,
            pid,
            process_exited: false,
            killed: false,
            parser: vt100::Parser::new_with_callbacks(
                size.rows,
                size.cols,
                0,
                Callbacks::default(),
            ),
            ring: VecDeque::new(),
            ring_cap: cfg.replay_bytes.max(64 * 1024),
            output_changed: false,
            cols: size.cols,
            rows: size.rows,
            process,
            remote: None,
            popup: false,
            owner: Surface::Terminal,
            agent: None,
            status: Status::None,
            status_since: unix_now(),
            status_why: String::new(),
            timeline: VecDeque::new(),
            ignored_reports: VecDeque::new(),
            ports: Vec::new(),
            interrupted: None,
            interrupted_session: None,
            exit: None,
            ask: None,
            ask_agent: None,
            last_hook: None,
            last_hook_at: None,
            hooked_process_seen: false,
            last_screen: None,
            last_process: 0,
            phoned: 0,
            alerted: None,
            alert_due: None,
            finish_said: None,
            hooked: false,
            claude_dir: None,
            hook_problem: None,
            hook_watch: Default::default(),
            last_output: now,
            last_input: now,
            began_as_agent: false,
            cmd: None,
            session: None,
            effort: None,
            runs_with: crate::conversation::TurnChoice::default(),
            cwd: cwd.to_path_buf(),
            summary: String::new(),
            said: String::new(),
            last_lines: String::new(),
            head: super::answering::head(cwd),
            subagents: Vec::new(),
            subagent_hooks_seen: false,
            subagent_activity: Vec::new(),
            cwd_reported: false,
            cwd_from_agent: false,
            asleep: false,
            win32_input: false,
            done_held: None,
            own_turn_over: false,
            blocked_by_helper: None,
            enter_after_command: false,
            awaiting_background: false,
            background_known: Vec::new(),
            helper_work: Vec::new(),
            subagent_seen: None,
            grants: None,
            started_by: None,
            started_by_chat: None,
            tab_of: None,
            helpers: Default::default(),
            progress_off: None,
            last_working_hook: None,
            last_turn_end: now,
            turn_seen_at: None,
            turn_end_handled: false,
            after_snapshot_due: true,
            turn_base: None,
            ended_activity: None,
            screen_blocked_from: None,
            quiet_since: None,
            call_run: super::repeats::CallRun::default(),
            repeats: None,
            blocked_at: None,
            trusted: std::collections::HashSet::new(),
            token,
            restore_unseen: false,
            pending_input: None,
            held_message: None,
            waiting: None,
            account: None,
            conversation_id: None,
            queue: Default::default(),
            queue_sent: None,
            transcript: None,
            usage: Default::default(),
            resume_at: None,
            checks: Default::default(),
            continued: None,
            pending_move: None,
            spare: false,
            agent_missed: 0,
            agent_ended: None,
            enter_sent: None,
            closing: None,
            mem: 0,
            cpu: 0.0,
            born: Instant::now(),
            bell: false,
            lifecycle_hooks: false,
            name: String::new(),
            first_prompt: String::new(),
            label: String::new(),
            pinned: false,
            archived: false,
            put_away_for: None,
            snoozed_until: None,
            model: String::new(),
            colors: crate::theme::Theme::named(&cfg.theme).terminal_foreground_background_rgb(),
            color_updates: false,
        }
    }

    /// Returns true when the reported working directory changed.
    pub fn output(&mut self, data: &[u8]) -> bool {
        self.process_answering_queries(data);
        // Agents show progress with OSC 9;4 (0 = none, 1-4 = busy). It going away without a
        // "turn ended" hook is how an Esc-cancel looks.
        let txt = String::from_utf8_lossy(data);
        if let Some(i) = txt.rfind("\x1b]9;4;") {
            match txt[i + 6..].chars().next() {
                Some('0') => {
                    if self.status == Status::Working {
                        self.progress_off.get_or_insert_with(Instant::now);
                    }
                }
                Some('1'..='4') => self.progress_off = None,
                _ => {}
            }
        }
        let mut cwd_changed = false;
        // Same for a folder the pane reports while an agent runs in it.
        if let Some(dir) = find_cwd_report(data)
            && self.agent.is_none()
        {
            self.cwd_reported = true;
            if dir != self.cwd {
                self.cwd = dir;
                cwd_changed = true;
            }
        }
        self.ring.extend(data);
        self.output_changed = true;
        let excess = self.ring.len().saturating_sub(self.ring_cap);
        if excess > 0 {
            self.ring.drain(..excess);
        }
        self.last_output = Instant::now();
        cwd_changed
    }

    /// Feed output to the emulator, answering terminal queries as we reach them. The daemon
    /// is the terminal as far as the program is concerned, and some programs block until
    /// answered: ConPTY itself sends `ESC[6n` at startup and waits for the cursor report.
    fn process_answering_queries(&mut self, data: &[u8]) {
        let last = |pat: &[u8]| data.windows(pat.len()).rposition(|w| w == pat);
        match (last(b"\x1b[?9001h"), last(b"\x1b[?9001l")) {
            (Some(h), l) if l.is_none_or(|l| h > l) => self.win32_input = true,
            (_, Some(_)) => self.win32_input = false,
            _ => {}
        }
        match (last(b"\x1b[?2031h"), last(b"\x1b[?2031l")) {
            (Some(h), l) if l.is_none_or(|l| h > l) => self.color_updates = true,
            (_, Some(_)) => self.color_updates = false,
            _ => {}
        }
        let mut rest = data;
        while let Some((at, len, query)) = find_query(rest) {
            self.parser.process(&rest[..at + len]);
            let reply = match query {
                Query::CursorPosition => {
                    let (row, col) = self.parser.screen().cursor_position();
                    format!("\x1b[{};{}R", row + 1, col + 1).into_bytes()
                }
                Query::Status => b"\x1b[0n".to_vec(),
                Query::ColorScheme => color_scheme_report(self.colors.1),
                Query::PrimaryAttributes => b"\x1b[?62;22c".to_vec(),
                Query::SecondaryAttributes => b"\x1b[>0;10;1c".to_vec(),
                // "What colour is your text / background?": the theme's, so programs pick
                // the right light / dark look.
                Query::Foreground(st) | Query::Background(st) => {
                    let (r, g, b) = if matches!(query, Query::Foreground(_)) {
                        self.colors.0
                    } else {
                        self.colors.1
                    };
                    let n = if matches!(query, Query::Foreground(_)) {
                        10
                    } else {
                        11
                    };
                    let end = if *st { "\x1b\\" } else { "\x07" };
                    format!("\x1b]{n};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}{end}")
                        .into_bytes()
                }
            };
            queue_input(&self.writer, InputChunk::now(reply));
            rest = &rest[at + len..];
        }
        self.parser.process(rest);
    }

    /// An agent runs here again, so the offer to resume the one a restart stopped is used up. Left in place it came
    /// back when that agent exited, and the pane was paused and deaf to the keyboard for good.
    pub fn take_resume_offer(&mut self) {
        self.interrupted = None;
        self.interrupted_session = None;
    }

    /// The theme changed: answer colour questions with the new colours from now on, and tell a program that asked to
    /// be told, so one that matches the terminal (Claude Code's Auto theme) changes with it.
    pub fn set_colors(&mut self, colors: ((u8, u8, u8), (u8, u8, u8))) {
        if self.colors == colors {
            return;
        }
        self.colors = colors;
        if self.color_updates {
            queue_input(&self.writer, InputChunk::now(color_scheme_report(colors.1)));
        }
    }

    #[cfg(test)]
    pub fn ring_push_for_test(&mut self, data: &[u8]) {
        self.ring.extend(data);
    }

    /// The output kept for replay, as one piece (for saving it).
    pub fn kept_output(&self) -> Vec<u8> {
        let (a, b) = self.ring.as_slices();
        [a, b].concat()
    }

    /// Put the output of the pane this one replaces (before the server restarted) above its
    /// own, so its history is still there to scroll back through. The old screen is pushed
    /// up into history and a line marks where the restart was; modes the old program left
    /// on (its full screen, mouse, a scroll region) are turned off first.
    pub fn seed_output(&mut self, old: &[u8]) {
        let mut seed = old.to_vec();
        seed.extend_from_slice(b"\x1b[0m\x1b[?1049l\x1b[r\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?2004l\x1b[?25h");
        seed.extend_from_slice(format!("\x1b[{};1H", self.rows).as_bytes());
        seed.extend(std::iter::repeat_n(b"\r\n".as_slice(), self.rows as usize).flatten());
        seed.extend_from_slice(
            concat!(
                "\x1b[2m-- ",
                env!("APP_COMMAND"),
                " restarted here: what's above is from before --\x1b[0m\r\n"
            )
            .as_bytes(),
        );
        seed.extend(self.ring.drain(..));
        let excess = seed.len().saturating_sub(self.ring_cap);
        self.ring = seed.into_iter().skip(excess).collect();
        // A full ring was cut from the front at an arbitrary byte, so start it at a clean line.
        if excess > 0 || self.ring.len() >= self.ring_cap {
            let cut = clean_start(self.ring.make_contiguous());
            self.ring.drain(..cut);
        }
    }

    /// The one place a pane's status changes, with when and why: each change is logged, so a
    /// wrong status or alert can be traced. `Daemon::set_status` wraps it with a turn's
    /// bookkeeping (alerts, snapshots, counts); a reset that starts or ends no turn (an agent
    /// starting or leaving, a held start) calls it alone. A test in `status_writers` keeps every
    /// other write out.
    pub(super) fn write_status(&mut self, new: Status, why: &str) {
        if self.status != new {
            tracing::info!(
                "pane {} ({}): {:?} -> {new:?}: {why}",
                self.id,
                self.agent.as_deref().unwrap_or("no agent"),
                self.status
            );
            // The status history a person reads (MAITTY-696): every change with what set it. A pane with no
            // agent (`None`) has no status to show, so its reset is not a line of its own.
            if let Some(kind) = turn_kind(new) {
                self.note(kind, why);
            }
        }
        self.status = new;
        self.status_why = why.to_string();
        self.status_since = unix_now();
    }

    /// Put an event on the timeline. The same kind twice in a row (a hook repeating itself) is
    /// one event, and only the latest `TIMELINE_KEPT` are kept.
    pub fn note(&mut self, kind: TurnKind, detail: &str) {
        if self
            .timeline
            .back()
            .is_some_and(|last| last.kind == kind && last.detail == detail)
        {
            return;
        }
        if self.timeline.len() == TIMELINE_KEPT {
            self.timeline.pop_front();
        }
        self.timeline.push_back(TurnEvent {
            at: unix_now(),
            kind,
            detail: detail.to_string(),
            files: None,
        });
    }

    /// Keep a status report the daemon refused, so the status history shows it as ignored (ADR 0003). The same
    /// refusal twice in a row (a report repeating itself) is one line, and only the latest `IGNORED_KEPT` are kept.
    /// `why` is the daemon's own words: a sender without the pane's secret must not write into what a person reads.
    /// Returns whether anything new was kept, so a flood of one refusal does not resend the pane each time.
    pub fn ignore_report(&mut self, why: &str) -> bool {
        if self.ignored_reports.back().is_some_and(|last| last.why == why) {
            return false;
        }
        if self.ignored_reports.len() == IGNORED_KEPT {
            self.ignored_reports.pop_front();
        }
        self.ignored_reports.push_back(IgnoredReport { at: unix_now(), why: why.to_string() });
        true
    }

    /// Keep a failed command's exit code (the shell's `D;<code>` mark). A zero exit, or a mark
    /// without a readable code, leaves nothing: the only evidence is the shell's own report.
    fn record_exit(&mut self, rest: &str) {
        self.exit = rest
            .trim()
            .parse::<i32>()
            .ok()
            .filter(|code| *code != 0)
            .map(|code| ExitInfo {
                code: Some(code),
                at: unix_now(),
            });
        if self.exit.is_some() {
            self.snoozed_until = None;
        }
    }

    /// Move the shell's prompt marks (OSC 133) onto the timeline.
    pub fn take_marks(&mut self) {
        for (mark, rest) in std::mem::take(&mut self.parser.callbacks_mut().marks) {
            match mark {
                b'A' => self.note(TurnKind::Prompt, ""),
                b'C' => {
                    self.exit = None;
                    self.note(TurnKind::CommandStarted, "");
                }
                _ => {
                    self.record_exit(&rest);
                    self.note(TurnKind::CommandFinished, &rest);
                }
            }
        }
    }

    pub fn replay(&self) -> Vec<u8> {
        self.replay_tail(usize::MAX)
    }

    /// The replay a surface gets: the desktop window keeps far less scrollback than the ring
    /// holds, so it is sent only the end of it.
    pub fn replay_for(&self, surface: crate::protocol::Surface) -> Vec<u8> {
        match surface {
            crate::protocol::Surface::Desktop => self.replay_tail(DESKTOP_REPLAY_BYTES),
            crate::protocol::Surface::Terminal => self.replay(),
        }
    }

    /// The last `limit` bytes of the ring, then the screen as it is now. Restoring the screen
    /// after the history means a ring that starts mid-escape-sequence or spans resizes still
    /// ends on the right picture, so the cut can fall anywhere.
    pub(super) fn replay_tail(&self, limit: usize) -> Vec<u8> {
        let (a, b) = self.ring.as_slices();
        let skip = (a.len() + b.len()).saturating_sub(limit);
        let mut out = Vec::with_capacity((a.len() + b.len()).min(limit) + 4096);
        out.extend_from_slice(&a[skip.min(a.len())..]);
        out.extend_from_slice(&b[skip.saturating_sub(a.len()).min(b.len())..]);
        // A full-screen program's switch to the alternate screen may be older than the cut. A
        // view left on its main screen would ignore the program's switch back when it exits and
        // keep its last frame, so the view is put on the screen the pane is on, with the main
        // screen it returns to underneath.
        if self.parser.screen().alternate_screen() {
            out.extend_from_slice(b"\x1b[?1049l");
            out.extend(self.parser.screen().main_contents_formatted());
            out.extend_from_slice(b"\x1b[?1049h");
        }
        out.extend_from_slice(b"\x1b[0m\x1b[2J\x1b[H");
        out.extend(self.parser.screen().state_formatted());
        out
    }

    /// Whether the Enter after a message the daemon typed should be pressed once more. An Enter
    /// that reaches an agent together with the text, because the agent was still starting or the
    /// machine was busy, is read as a new line in its box, and the message sits there unsent
    /// while the chat shows it as sent. An agent with hooks reports a prompt the moment it is
    /// submitted and that report clears `enter_sent`, so none after `ENTER_AGAIN_AFTER` means the
    /// message was not submitted. Never when something was typed into the pane since: a second
    /// Enter would send what the person is writing.
    pub fn enter_again_due(&self, at_rest: bool, now: Instant) -> bool {
        self.enter_sent.is_some_and(|sent| {
            self.hooked
                && self.agent.is_some()
                && at_rest
                && self.last_input <= sent
                && now.duration_since(sent) >= ENTER_AGAIN_AFTER
        })
    }

    pub fn input(&mut self, data: &[u8]) {
        self.last_input = Instant::now();
        // An answer to a question is not a new turn.
        if self.status != Status::Blocked && data.contains(&b'\r') {
            self.turn_seen_at = Some(self.last_input);
        }
        // A pane asking something reads each key as one choice. Keys sent a beat apart can still
        // reach this daemon together (a link that holds small packets back, such as SSH from
        // Windows), and an agent that reads them in one go takes them as typed text: a form's
        // answers were lost that way. While it asks, each write keeps its own beat.
        let chunk = InputChunk {
            bytes: data.to_vec(),
            apart: self.status == Status::Blocked,
        };
        queue_input(&self.writer, chunk);
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        // The screen is held cell by cell, so an absurd size would run the daemon out of memory.
        let (cols, rows) = (cols.clamp(2, MAX_COLS), rows.clamp(2, MAX_ROWS));
        if (cols, rows) == (self.cols, self.rows) {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        match &self.pty {
            Pty::Local { master, .. } => {
                let _ = master.resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                });
            }
            Pty::Hosted(link) => link.send(crate::pane_host::ToHost::Resize { id: self.id, rows, cols }),
        }
        self.parser.screen_mut().set_size(rows, cols);
    }

    /// The top of its git worktree, or its folder outside git.
    pub fn worktree(&self) -> PathBuf {
        self.head
            .as_ref()
            .map_or_else(|| self.cwd.clone(), |h| h.top.clone())
    }

    /// Re-read the git branch for the current folder. Returns true if it changed.
    pub fn refresh_head(&mut self) -> bool {
        let head = super::answering::head(&self.cwd);
        let changed = head != self.head;
        self.head = head;
        changed
    }

    /// Stop everything the pane runs: the shell and what it started (an agent is usually a
    /// child of the shell, and on Windows it would otherwise keep the terminal open). Runs
    /// on its own thread so nothing waits on it.
    pub fn kill_tree(&mut self) {
        self.killed = true;
        let mut killer = match &self.pty {
            Pty::Local { killer, .. } => killer.clone_killer(),
            Pty::Hosted(link) => {
                link.send(crate::pane_host::ToHost::Kill { id: self.id });
                return;
            }
        };
        let pid = self.pid;
        std::thread::spawn(move || {
            let result = crate::pane_host::kill_tree(pid);
            // The tree kill's own result has no reader: the pane is going either way, so the
            // shell's handle is killed too.
            drop(result);
            let _ = killer.kill();
        });
    }

    /// Whether the pane host holds its terminal, so it outlives this daemon.
    pub fn hosted(&self) -> bool {
        matches!(self.pty, Pty::Hosted(_))
    }

    /// Let the pane go for good: a hosted one is ended and forgotten by the host; a local one
    /// ends as its terminal closes. Closing a terminal can block on Windows until its programs
    /// let go, so it is dropped on a thread of its own.
    pub fn close(self) {
        if let Pty::Hosted(link) = &self.pty {
            link.send(crate::pane_host::ToHost::Forget { id: self.id });
        }
        std::thread::spawn(move || drop(self));
    }

    pub fn title(&self) -> &str {
        &self.parser.callbacks().title
    }

    /// What the agent last said, as its screen shows it: the lines above its input line.
    pub fn screen_last_lines(&self) -> String {
        super::last_lines::of_screen(&self.tail_text(super::last_lines::ROWS))
    }

    /// The title as evidence of the agent's state: a spinner leading it that has not turned for
    /// `TITLE_SPINNER_STILL` is dropped. Codex can leave its startup spinner in the title while it
    /// sits at its prompt, which read as a turn that never ends.
    pub fn live_title(&self, now: Instant) -> &str {
        let callbacks = self.parser.callbacks();
        let title = callbacks.title.as_str();
        let still = callbacks
            .title_set_at
            .is_none_or(|at| now.duration_since(at) >= TITLE_SPINNER_STILL);
        match title.chars().next() {
            Some(glyph) if still && is_spinner(glyph) => title[glyph.len_utf8()..].trim_start(),
            _ => title,
        }
    }

    /// The bottom `n` rows for status patterns, joining soft wraps but keeping hard newlines.
    pub fn tail_text(&self, n: u16) -> String {
        let screen = self.parser.screen();
        let rows: Vec<String> = screen.rows(0, self.cols).collect();
        let start = rows.len().saturating_sub(n as usize);
        let mut text = String::new();
        for (i, row) in rows.iter().enumerate().skip(start) {
            if i > start && !screen.row_wrapped((i - 1) as u16) {
                text.push('\n');
            }
            text.push_str(row);
        }
        text
    }
}

/// Seconds since the unix epoch.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}



/// Writes waiting for a pane's input. A pane that stops reading loses what doesn't fit,
/// rather than stalling the daemon (and every other pane) on a blocked write.
const INPUT_QUEUE: usize = 1024;

/// How long apart the input thread writes keys for a pane that asks something, so the agent
/// reads each on its own even when it is slow to redraw between them.
const KEYS_APART: Duration = Duration::from_millis(80);

/// Bytes for a pane's input, and whether they must reach it a beat after the write before.
pub(super) struct InputChunk {
    bytes: Vec<u8>,
    apart: bool,
}

impl InputChunk {
    fn now(bytes: Vec<u8>) -> Self {
        Self { bytes, apart: false }
    }
}

/// How long to wait before writing a chunk: what is left of `KEYS_APART` since the last write,
/// when the chunk must be apart; nothing otherwise.
fn wait_before(apart: bool, last_write: Option<Instant>, now: Instant) -> Duration {
    match last_write {
        Some(last) if apart => KEYS_APART.saturating_sub(now.saturating_duration_since(last)),
        _ => Duration::ZERO,
    }
}

/// A thread that owns the pane's input and writes what it's sent, so a program that isn't
/// reading blocks only this thread. It ends when the pane goes (the sender drops, or the
/// write fails because the terminal closed).
fn input_thread(mut w: Box<dyn Write + Send>) -> std::sync::mpsc::SyncSender<InputChunk> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<InputChunk>(INPUT_QUEUE);
    let spawned = std::thread::Builder::new()
        .name("pane-input".into())
        .spawn(move || {
            let mut last_write = None;
            for chunk in rx {
                std::thread::sleep(wait_before(chunk.apart, last_write, Instant::now()));
                if w.write_all(&chunk.bytes).and_then(|_| w.flush()).is_err() {
                    break;
                }
                last_write = Some(Instant::now());
            }
        });
    if let Err(e) = spawned {
        tracing::error!("couldn't start a pane's input thread: {e}");
    }
    tx
}

/// Hand bytes to the pane's input thread without waiting; false when they were dropped.
fn queue_input(tx: &std::sync::mpsc::SyncSender<InputChunk>, data: InputChunk) -> bool {
    match tx.try_send(data) {
        Ok(()) => true,
        Err(std::sync::mpsc::TrySendError::Full(_)) => {
            tracing::warn!("a pane isn't reading its input; dropped some");
            false
        }
        Err(std::sync::mpsc::TrySendError::Disconnected(_)) => false,
    }
}

/// A pane's secret: 128 bits from the OS's random source, as hex.
pub fn new_secret() -> Result<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b)
        .map_err(|e| anyhow::anyhow!("no randomness for the pane secret: {e}"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Compare secrets without stopping at the first difference, so timing says nothing; an
/// empty secret never matches.
pub fn same_secret(a: &str, b: &str) -> bool {
    !a.is_empty()
        && a.len() == b.len()
        && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// How many leading bytes of output cut at a random byte to drop so what's left starts at a
/// line, not mid-character or mid-escape-sequence. Looks only a short way for a newline, and
/// otherwise just drops the stray bytes of a split UTF-8 character.
fn clean_start(buf: &[u8]) -> usize {
    const LOOK: usize = 4096;
    if let Some(nl) = buf.iter().take(LOOK).position(|&b| b == b'\n') {
        return nl + 1;
    }
    buf.iter().take_while(|&&b| b & 0xC0 == 0x80).count()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_program_that_asks_is_told_whether_the_terminal_is_light_or_dark() {
        assert_eq!(super::find_query(b"\x1b[?996n").map(|(_, _, q)| q), Some(&super::Query::ColorScheme));
        assert_eq!(super::color_scheme_report((0x16, 0x16, 0x18)), b"\x1b[?997;1n");
        assert_eq!(super::color_scheme_report((0xfb, 0xf8, 0xf2)), b"\x1b[?997;2n");
    }

    #[test]
    fn a_pane_is_told_its_identity_under_the_current_and_the_old_names() {
        let mut cmd = super::CommandBuilder::new("sh");
        super::set_pane_env(&mut cmd, "PANE_TOKEN", "secret");
        let names = maitty_shared::brand::env_names("PANE_TOKEN");
        assert!(names.len() >= 2, "{names:?}");
        for name in names {
            assert_eq!(
                cmd.get_env(&name).and_then(|v| v.to_str()),
                Some("secret"),
                "{name}"
            );
        }
    }

    #[test]
    fn a_pane_does_not_inherit_the_remote_routing() {
        let mut cmd = super::CommandBuilder::new("sh");
        for key in crate::ipc::remote_route_env() {
            cmd.env(key, "box");
        }
        cmd.env("KEEP", "1");
        super::remove_remote_route(&mut cmd);
        for key in crate::ipc::remote_route_env() {
            assert!(cmd.get_env(&key).is_none(), "{key} reached the pane");
        }
        assert!(cmd.get_env("KEEP").is_some());
    }

    #[test]
    fn a_cut_history_starts_at_a_clean_line() {
        let cut = "ʼ".as_bytes()[1..].to_vec();
        let mut mid_char = cut.clone();
        mid_char.extend_from_slice(b"abc");
        assert_eq!(
            super::clean_start(&mid_char),
            1,
            "a split character's tail is dropped"
        );
        let mut mid_escape = b"8;5;1mtext\r\nnext line".to_vec();
        assert_eq!(
            super::clean_start(&mid_escape),
            12,
            "a half escape sequence goes with its line"
        );
        mid_escape.clear();
        assert_eq!(super::clean_start(&mid_escape), 0);
        assert_eq!(
            super::clean_start(b"whole line\r\n"),
            12,
            "a clean start loses only its first line"
        );
    }

    #[test]
    fn a_zsh_pane_hands_back_to_your_files_then_wraps_agents() {
        let env = super::zsh_env(&["claude".into()]);
        assert!(
            env.contains(concat!(
                "preexec_functions+=(__",
                env!("APP_COMMAND"),
                "_path)"
            )),
            "the launchers stay first on PATH: {env}"
        );
        let restore = env
            .find(concat!("ZDOTDIR=\"$", env!("APP_ENV"), "_ZDOTDIR\""))
            .expect("your ZDOTDIR put back");
        let yours = env.find(".zshenv\" ] && .").expect("your .zshenv read");
        let wrap = env.find("claude() {").expect("claude wrapped");
        assert!(
            restore < yours && yours < wrap,
            "yours first, then the wrapper: {env}"
        );
        assert!(
            env.contains("agent-dir claude"),
            "it asks the app where to start: {env}"
        );
    }

    #[test]
    fn a_pane_shell_starts_agents_through_app() {
        let cfg = crate::config::Config::default();
        let ps = super::agent_functions(
            "pwsh",
            &["claude".into()],
            concat!(r"C:\it's\", env!("APP_COMMAND"), r".exe"),
        );
        assert!(
            ps.contains("function global:claude")
                && ps.contains(concat!(
                    "& 'C:\\it''s\\",
                    env!("APP_COMMAND"),
                    ".exe' agent-dir claude @args"
                )),
            "{ps}"
        );
        assert!(
            !ps.contains('"'),
            "no double quotes: they don't survive Windows argument quoting"
        );
        assert!(!ps.contains("agent-launch"), "claude runs as it is: {ps}");
        let codex = super::agent_functions("powershell", &["codex".into()], r"C:\app.exe");
        assert!(
            codex.contains("& 'C:\\app.exe' agent-launch codex @args") && !codex.contains('"'),
            "a codex that skips the launcher shares another pane's server: {codex}"
        );
        let names = super::worktree_agents(&cfg);
        assert!(names.contains(&"claude".to_string()) && names.contains(&"codex".to_string()));
        assert!(
            names.contains(&"gemini".to_string()),
            "the built-in agents need no quick-agent entry"
        );
        let no_integration = crate::config::Config {
            shell_integration: false,
            ..Default::default()
        };
        assert_eq!(
            super::worktree_agents(&no_integration),
            names,
            "PowerShell folder tracking does not decide whether agents get a worktree"
        );
        let mut off = crate::config::Config::default();
        off.worktree.per_agent = false;
        assert!(
            super::worktree_agents(&off).is_empty(),
            "off: agents start where they're typed"
        );
    }

    #[test]
    fn a_quick_agent_is_started_by_the_program_it_runs_not_by_its_name() {
        let quick = |name: &str, command: &str| crate::config::QuickAgent {
            name: name.into(),
            command: command.into(),
            ..Default::default()
        };
        let mut cfg = crate::config::Config::default();
        cfg.quick.agents = vec![
            quick("work", "claude --model sonnet {prompt}"),
            quick("aider", "aider --yes {prompt}"),
            quick("pinned", "~/bin/claude {prompt}"),
            quick("env", "CLAUDE_CONFIG_DIR=~/.claude-work claude {prompt}"),
            quick("empty", ""),
        ];
        let names = super::worktree_agents(&cfg);
        assert!(
            names.contains(&"aider".to_string()),
            "a program that isn't built in is added: {names:?}"
        );
        assert_eq!(
            names.iter().filter(|n| *n == "claude").count(),
            1,
            "claude once, however many agents run it: {names:?}"
        );
        for not in [
            "work",
            "pinned",
            "env",
            "empty",
            "~/bin/claude",
            "CLAUDE_CONFIG_DIR=~/.claude-work",
        ] {
            assert!(
                !names.contains(&not.to_string()),
                "{not} is not something you type: {names:?}"
            );
        }
        assert_eq!(
            super::quick_agent_program("codex exec {prompt}"),
            Some("codex")
        );
        assert_eq!(super::quick_agent_program("  claude "), Some("claude"));
        assert_eq!(
            super::quick_agent_program("/usr/bin/claude x"),
            None,
            "a path can't be shadowed by PATH"
        );
    }

    /// The bash function really goes to the folder the app names, then runs the real agent.
    #[cfg(unix)]
    #[test]
    fn the_bash_function_starts_the_agent_where_app_says() {
        let tmp = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-fn-{}"),
            std::process::id()
        ));
        let bin = tmp.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = |name: &str, body: &str| {
            let p = bin.join(name);
            crate::test_support::write_program(&p, &format!("#!/bin/sh\n{body}\n"));
            p
        };
        let exe = fake(env!("APP_COMMAND"), &format!("echo {}", tmp.display()));
        fake("claude", "echo \"ran in $PWD with $*\"");
        let script = format!(
            "{}claude hi there",
            super::agent_functions("bash", &["claude".into()], &exe.display().to_string())
        );
        let out = std::process::Command::new("bash")
            .arg("-c")
            .arg(script)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            out.trim(),
            format!("ran in {} with hi there", tmp.display())
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// What a bash or zsh pane reads parses, with every shell's quoting of an awkward path.
    #[cfg(unix)]
    #[test]
    fn the_startup_text_for_a_pane_is_valid_shell() {
        let agents = ["claude".to_string(), "codex".to_string()];
        let text = format!(
            "{}{}",
            super::agent_functions("bash", &agents, concat!("/it's/", env!("APP_COMMAND"))),
            crate::shim::keep_first("bash", Path::new("/da ta/it's/bin"))
        );
        let out = std::process::Command::new("bash")
            .arg("-n")
            .arg("-c")
            .arg(&text)
            .output();
        if let Ok(out) = out {
            assert!(
                out.status.success(),
                "{text}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        assert!(
            text.contains(concat!(env!("APP_ENV"), "_DIR_DONE=1 command claude")),
            "{text}"
        );
    }

    #[test]
    fn a_pane_that_never_reads_doesnt_block() {
        // A writer that never returns, like a program that has stopped reading its input.
        struct Stuck(std::sync::mpsc::Receiver<()>);
        impl std::io::Write for Stuck {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                let _ = self.0.recv();
                Ok(0)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (_hold, rx) = std::sync::mpsc::channel();
        let tx = super::input_thread(Box::new(Stuck(rx)));
        let start = std::time::Instant::now();
        let big = vec![b'x'; 1024];
        let mut dropped = false;
        for _ in 0..super::INPUT_QUEUE + 10 {
            dropped |= !super::queue_input(&tx, super::InputChunk::now(big.clone()));
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "never waits on the pane"
        );
        assert!(
            dropped,
            "past the queue, input is dropped instead of waited for"
        );
    }

    #[test]
    fn keys_for_a_pane_that_asks_are_written_a_beat_apart() {
        use super::{KEYS_APART, wait_before};
        use std::time::{Duration, Instant};
        let now = Instant::now();
        let just = now.checked_sub(Duration::from_millis(5)).unwrap_or(now);
        assert!(wait_before(true, Some(just), now) > KEYS_APART / 2, "two keys that came together are spread");
        assert_eq!(wait_before(false, Some(just), now), Duration::ZERO, "plain typing never waits");
        assert_eq!(wait_before(true, None, now), Duration::ZERO, "the first key goes at once");
        let long_ago = now.checked_sub(KEYS_APART * 2).unwrap_or(now);
        assert_eq!(wait_before(true, Some(long_ago), now), Duration::ZERO, "nor one that already came a beat later");
    }

    #[test]
    fn pane_secrets_are_random_and_compared_whole() {
        let (a, b) = (super::new_secret().unwrap(), super::new_secret().unwrap());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
        assert!(super::same_secret(&a, &a.clone()));
        assert!(!super::same_secret(&a, &b));
        assert!(!super::same_secret("", ""), "no secret is never a match");
    }

    use super::*;

    #[test]
    fn terminal_queries_are_found_and_clipboard_writes_reach_the_callbacks() {
        assert_eq!(find_query(b"ab\x1b[6ncd").map(|q| (q.0, q.1)), Some((2, 4)));
        assert_eq!(find_query(b"\x1b[31m\x1b[c").map(|q| q.0), Some(5));
        assert!(find_query(b"\x1b[1;5A").is_none());
        assert_eq!(base64_decode(b"aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        let (at, len, q) = find_query(b"abc\x1b]11;?\x1b\\rest").unwrap();
        assert_eq!((at, len, q), (3, 8, &Query::Background(true)));
        let (_, _, q) = find_query(b"\x1b]10;?\x07").unwrap();
        assert_eq!(q, &Query::Foreground(false));
        // OSC 52 from a program lands in the callbacks.
        let mut p = vt100::Parser::new_with_callbacks(5, 20, 0, Callbacks::default());
        p.process(b"\x1b]52;c;aGVsbG8=\x07");
        assert_eq!(p.callbacks_mut().copied.take().as_deref(), Some("hello"));
    }

    #[test]
    fn cwd_reports() {
        assert_eq!(
            find_cwd_report(b"x\x1b]7;file://host/home/me/a%20b\x07y"),
            Some(PathBuf::from("/home/me/a b"))
        );
        assert_eq!(
            find_cwd_report(b"\x1b]7;file://pc/C:/dev/x\x1b\\"),
            Some(PathBuf::from("C:/dev/x"))
        );
        assert_eq!(
            find_cwd_report(b"\x1b]9;9;\"C:\\dev\\y\"\x07"),
            Some(PathBuf::from(r"C:\dev\y"))
        );
        assert_eq!(find_cwd_report(b"plain output"), None);
    }
}

/// Why a session's program did not start, in plain words: a missing program is named as one that
/// is not installed (or not on the service's PATH), anything else keeps the OS's reason.
fn spawn_failed(executable: Option<&str>, shell_args: &[String], error: &anyhow::Error) -> anyhow::Error {
    let missing = error
        .chain()
        .any(|cause| cause.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound));
    // The program as a person types it (`claude`), not its full path.
    let named = executable.map(|path| {
        std::path::Path::new(path)
            .file_stem()
            .map_or_else(|| path.to_string(), |stem| stem.to_string_lossy().into_owned())
    });
    match named.as_deref() {
        Some(program) if missing => anyhow::anyhow!(
            "{program} is not installed, or this service cannot find it on its PATH. Install it, or run `{program}` once in a terminal to check."
        ),
        Some(program) => anyhow::anyhow!("Could not start {program}: {error:#}"),
        None => anyhow::anyhow!("Could not start the shell ({}): {error:#}", shell_args.join(" ")),
    }
}
