//! What agents use: context and cost (Claude reports them through its status line, Codex
//! writes them to its session files), plan limits, and saying "continue" once a limit
//! lifts.

use super::*;
use maitty_provider_codex::{
    goal_turn as codex_goal_turn, session_facts as codex_facts, session_metadata as codex_meta,
    task_event as codex_last_task_event, task_running as codex_running,
};
use crate::usage_report::{UsagePeriod, UsageReport};
use maitty_shared::conversation::CLAUDE_MODEL_ALIASES;
use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

/// How often Codex's session files are read.
const CODEX_EVERY: Duration = Duration::from_secs(5);
/// How much of the end of a Codex session file is read for its latest numbers.
const CODEX_TAIL: u64 = 512 * 1024;
/// How often each agent's effort is read from its files.
const EFFORT_EVERY: Duration = Duration::from_secs(5);
/// How much of the end of Claude's transcript is searched for its latest request; one request line is a few KB.
const EFFORT_TAIL: u64 = 1024 * 1024;
/// The start of a Codex session file, where its settings event is written when the session begins.
const CODEX_HEAD_FOR_EFFORT: usize = 256 * 1024;
/// The Codex event that lists a thread's settings, written at its start and again when they change.
const SETTINGS_EVENT: &str = "thread_settings_applied";
/// A limit with no known reset time: try again after this long (seconds).
const RETRY_LIMIT_AFTER: u64 = 30 * 60;
/// "continue" goes this long after the reset, so the limit has really lifted (seconds).
const AFTER_RESET: u64 = 60;
/// After saying "continue", the old limit line may still be on screen this long.
const CONTINUE_SETTLES: Duration = Duration::from_secs(120);
/// The rows at the bottom of an agent's screen where its limit line shows (above its
/// input box and footer).
const LIMIT_ROWS: u16 = 14;
/// A limit this used up (percent) is the one that stopped it.
const SPENT: f32 = 95.0;
/// How far back "today" reaches for what sessions cost (seconds).
const DAY: u64 = 24 * 60 * 60;

/// The line an agent shows when a plan limit stops it.
static LIMIT_HIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(usage limit reached|you'?ve hit your (usage |session |weekly )?limit|you have hit your (usage )?limit|(5-hour|weekly|session|opus) limit reached|out of extra usage)").unwrap()
});

impl Daemon {
    /// Claude's status line said what this pane's session has used.
    pub(super) fn report_usage(&mut self, term: TermId, usage: Usage, limits: Vec<Limit>) {
        let Some(t) = self.terms.get_mut(&term) else {
            return;
        };
        let agent = t.agent.clone().unwrap_or_else(|| "claude".into());
        let place = t.place();
        // Plan limits come only with a subscription, whose cost is not money the user pays.
        let subscription = !limits.is_empty();
        self.usage_store.observe(
            term::unix_now(),
            usage_store::Reported {
                session: &session_key(t, self.usage_store.boot),
                agent: &agent,
                project: &place,
                usage: &usage,
                subscription,
            },
        );
        if let Some(cost) = usage.cost {
            let before = t.usage.cost.unwrap_or(0.0);
            // Lower than before: a new session (/clear) counting from zero.
            let added = if cost >= before { cost - before } else { cost };
            if added > 0.0 {
                let now = term::unix_now();
                self.spent.retain(|(at, ..)| now.saturating_sub(*at) < DAY);
                self.spent.push((now, added, agent.clone(), place));
                self.dirty = true;
            }
        }
        if t.usage != usage {
            t.usage = usage;
            self.dirty = true;
        }
        self.report_limits(&agent, limits);
    }

    /// A chat's agent said what its session has used.
    pub(super) fn report_chat_usage(&mut self, id: crate::conversation::ConversationId, usage: maitty_provider::SessionUsage) {
        let Some(c) = self.conversations.iter().find(|c| c.id == id) else { return };
        let (session, agent, project) = (c.binding.session_id.clone(), chat_agent(c), chat_place(c));
        if session.is_empty() {
            return;
        }
        // An agent that reports plan limits runs on a plan, whose cost is not money the user pays.
        let subscription = self.limits.contains_key(&agent);
        let now = term::unix_now();
        self.usage_store.note_context(now, &session, usage.context_tokens, usage.context_window);
        let usage = Usage { context: None, cost: usage.cost, tokens: None, tokens_in: usage.tokens_in, tokens_out: usage.tokens_out };
        self.usage_store.observe(now, usage_store::Reported { session: &session, agent: &agent, project: &project, usage: &usage, subscription });
        self.dirty = true;
    }

    /// A chat's turn ended after `secs`.
    pub(super) fn note_chat_turn(&mut self, id: crate::conversation::ConversationId, secs: u64) {
        let Some(c) = self.conversations.iter().find(|c| c.id == id) else { return };
        let (session, agent, project) = (c.binding.session_id.clone(), chat_agent(c), chat_place(c));
        if !session.is_empty() {
            self.note_turn(agent, project, secs, session);
        }
    }

    /// An agent said how much of its plan limits is used. A window it did not name keeps its last
    /// figure. One that already started over is left out: Claude's status line repeats the last
    /// figure it heard for as long as its session sits idle.
    pub(super) fn report_limits(&mut self, agent: &str, limits: Vec<Limit>) {
        let now = term::unix_now();
        for limit in limits.into_iter().filter(|limit| limit.resets_at > now) {
            let held = self.limits.entry(agent.to_owned()).or_default();
            match held.iter_mut().find(|one| one.name == limit.name) {
                Some(one) if *one == limit => continue,
                Some(one) => *one = limit,
                None => held.push(limit),
            }
            self.dirty = true;
        }
    }

    /// Forget the limits that have started over: their figure is for a window that is gone, and
    /// what the new one has used is not known until an agent says.
    pub(super) fn drop_ended_limits(&mut self) {
        let now = term::unix_now();
        for held in self.limits.values_mut() {
            let before = held.len();
            held.retain(|limit| limit.resets_at > now);
            self.dirty |= held.len() != before;
        }
        self.limits.retain(|_, held| !held.is_empty());
    }

    /// Provider-reported usage over `period`, per session and per day.
    pub(super) fn usage_report(&self, period: UsagePeriod) -> UsageReport {
        let boot = self.usage_store.boot;
        let open: HashMap<String, TermId> = self
            .terms
            .values()
            .filter(|t| t.agent.is_some())
            .map(|t| (session_key(t, boot), t.id))
            .collect();
        self.usage_store.report(period, term::unix_now(), &open)
    }

    /// What sessions in the app have cost over the last day.
    pub(super) fn spent_today(&self) -> f64 {
        let now = term::unix_now();
        self.spent
            .iter()
            .filter(|(at, ..)| now.saturating_sub(*at) < DAY)
            .map(|(_, c, ..)| c)
            .sum()
    }

    /// A turn ended: note it, and how long the agent worked, for the day's summary.
    pub(super) fn note_turn(&mut self, agent: String, place: String, secs: u64, session: String) {
        let now = term::unix_now();
        self.usage_store.turn(now, &session, &agent, &place, secs);
        self.turns.retain(|(at, ..)| now.saturating_sub(*at) < DAY);
        self.turns.push((now, agent, place, secs));
    }

    /// Which effort each agent runs at, from what its own files say, read now and then off the loop. A pane whose
    /// files say nothing (Claude at its default writes no effort) keeps none, so the window says "agent's own" rather than guess.
    pub(super) fn poll_effort(&mut self) {
        if self.effort_busy || self.last_effort.elapsed() < EFFORT_EVERY {
            return;
        }
        let panes: Vec<_> = self
            .terms
            .values()
            .filter(|t| matches!(t.agent.as_deref(), Some("claude" | "codex")))
            .map(|t| (t.id, t.agent.clone(), t.session.clone(), t.transcript.clone()))
            .collect();
        if panes.is_empty() {
            return;
        }
        self.effort_busy = true;
        self.last_effort = Instant::now();
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let mut found = Vec::new();
            for (term, agent, session, transcript) in panes {
                let said = match agent.as_deref() {
                    Some("claude") => transcript.map(|file| {
                        let tail = read_tail(&file, EFFORT_TAIL);
                        (claude_effort(&tail), claude_model(&tail))
                    }),
                    Some("codex") => session.and_then(|id| codex_file_for(&id)).map(|file| {
                        let tail = read_tail(&file, CODEX_TAIL);
                        let text = if tail.contains(SETTINGS_EVENT) { tail } else { read_head(&file, CODEX_HEAD_FOR_EFFORT) };
                        (codex_effort(&text, &codex_models_cache()), None)
                    }),
                    _ => None,
                };
                // A file that could not be found leaves what was known alone.
                if let Some((effort, model)) = said {
                    found.push((term, effort, model));
                }
            }
            let _ = tx.blocking_send(Ev::AgentEffort(found));
        });
    }

    pub(super) fn agent_effort(&mut self, found: Vec<(TermId, Option<String>, Option<String>)>) {
        self.effort_busy = false;
        for (term, effort, model) in found {
            let Some(t) = self.terms.get_mut(&term) else {
                continue;
            };
            // What a resume runs keeps the last level and model said: a tail that holds no request says neither.
            if effort.is_some() && t.runs_with.effort != effort {
                t.runs_with.effort.clone_from(&effort);
                self.dirty = true;
            }
            if model.is_some() && t.runs_with.model != model {
                t.runs_with.model = model;
                self.dirty = true;
            }
            if t.effort != effort {
                t.effort = effort;
                self.dirty = true;
            }
        }
    }

    /// Codex writes its numbers to its session file: read them now and then, off the loop.
    pub(super) fn poll_codex(&mut self) {
        if self.codex_busy || self.last_codex.elapsed() < CODEX_EVERY {
            return;
        }
        let panes: Vec<_> = self
            .terms
            .values()
            .filter(|t| t.agent.as_deref() == Some("codex"))
            .map(|t| (t.id, t.session.clone()))
            .collect();
        if panes.is_empty() {
            return;
        }
        self.codex_busy = true;
        self.last_codex = Instant::now();
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let sessions = codex_recent_sessions();
            let mut facts = Vec::new();
            let mut limits = None;
            for (term, session) in &panes {
                let mut pane = CodexPaneFacts {
                    term: *term,
                    session: session.clone(),
                    usage: None,
                    subagents: Vec::new(),
                    subagent_activity: Vec::new(),
                };
                let owners = panes.iter().filter(|(_, id)| id == session).count();
                if let Some(root) =
                    codex_root(&sessions, pane.session.as_deref()).filter(|_| owners == 1)
                {
                    let tail = read_tail(&root.file, CODEX_TAIL);
                    let (u, l) = codex_facts(&tail);
                    pane.usage = u;
                    limits = limits.or(l);
                    pane.subagents = codex_helpers(root, &tail, &sessions);
                    pane.subagent_activity = codex_activity(root, &sessions);
                }
                facts.push(pane);
            }
            let _ = tx.blocking_send(Ev::CodexUsage { facts, limits });
        });
    }

    pub(super) fn codex_usage(&mut self, facts: Vec<CodexPaneFacts>, limits: Option<Vec<Limit>>) {
        self.codex_busy = false;
        for pane in facts {
            let Some(t) = self.terms.get_mut(&pane.term) else {
                continue;
            };
            // A new thread or another agent may have replaced the one read in the background.
            if !pane.belongs_to(t.agent.as_deref(), t.session.as_deref()) {
                continue;
            }
            if t.subagent_hooks_seen {
                // Native events are live; Codex's rollout files can lag behind a stop event.
                // Keep only the synthetic goal marker from disk, never resurrect a stopped helper.
                let before = t.subagents.clone();
                t.subagents.retain(|(id, _)| id != "goal");
                if let Some(goal) = pane.subagents.iter().find(|(id, _)| id == "goal") {
                    t.subagents.push(goal.clone());
                }
                if t.subagents != before {
                    self.dirty = true;
                }
            } else if t.subagents != pane.subagents {
                t.subagents = pane.subagents;
                self.dirty = true;
            }
            for incoming in pane.subagent_activity {
                if let Some(current) = t.subagent_activity.iter_mut().find(|a| a.id == incoming.id)
                {
                    // A finish stamped in the same whole second as the start still counts.
                    let newer = incoming.updated_at > current.updated_at
                        || (incoming.updated_at == current.updated_at && !incoming.state.active());
                    if newer && *current != incoming {
                        *current = incoming;
                        self.dirty = true;
                    }
                } else {
                    t.subagent_activity.push(incoming);
                    self.dirty = true;
                }
            }
            if t.subagents.is_empty() {
                t.subagent_seen = None;
            } else if !t.subagent_hooks_seen {
                // Disk polling is Codex's lifecycle source: unlike native hooks, it
                // must refresh the same liveness timestamp while a helper is active.
                t.subagent_seen = Some(Instant::now());
            }
            if let Some(u) = pane.usage {
                self.usage_store.observe(
                    term::unix_now(),
                    usage_store::Reported {
                        session: &session_key(t, self.usage_store.boot),
                        agent: "codex",
                        project: &t.place(),
                        usage: &u,
                        subscription: false,
                    },
                );
                if t.usage != u {
                    t.usage = u;
                    self.dirty = true;
                }
            }
        }
        self.report_limits("codex", limits.unwrap_or_default());
    }

    /// An agent stopped by a plan limit gets "continue" once the limit resets.
    pub(super) fn auto_continue(&mut self) {
        let now = term::unix_now();
        let on = self.cfg.auto_continue;
        let mut said = Vec::new();
        for t in self.terms.values_mut() {
            let Some(agent) = t.agent.clone() else {
                continue;
            };
            if !on || t.status == Status::Working {
                // Off, or it's going again (you continued it yourself).
                if t.resume_at.take().is_some() {
                    self.dirty = true;
                }
                continue;
            }
            if let Some(at) = t.resume_at {
                // Something still waits to go in (a queued message's Enter): "continue" waits its
                // turn rather than replacing it.
                if now >= at && t.pending_input.is_none() {
                    t.resume_at = None;
                    t.continued = Some(Instant::now());
                    t.pending_input = Some((b"continue\r".to_vec(), Instant::now()));
                    said.push((agent, t.id));
                    self.dirty = true;
                }
                continue;
            }
            if t.continued.is_some_and(|c| c.elapsed() < CONTINUE_SETTLES)
                || !LIMIT_HIT.is_match(&t.tail_text(LIMIT_ROWS))
            {
                continue;
            }
            let reset = self
                .limits
                .get(&agent)
                .and_then(|ls| {
                    ls.iter()
                        .filter(|l| l.used >= SPENT)
                        .map(|l| l.resets_at)
                        .max()
                })
                .filter(|r| *r > now);
            t.resume_at = Some(
                reset
                    .map(|r| r + AFTER_RESET)
                    .unwrap_or(now + RETRY_LIMIT_AFTER),
            );
            self.dirty = true;
        }
        for (agent, term) in said {
            self.broadcast(
                |c| c.attach,
                ServerMsg::Notice(format!(
                    "{agent}'s limit reset: told it to continue (pane {term})"
                )),
            );
        }
    }
}

/// What names a session in the usage store: the agent's own session id, else the pane's
/// number within this daemon run (pane numbers start over with each daemon).
/// The agent a chat runs, by the name a pane's agent goes by.
fn chat_agent(c: &crate::conversation::Conversation) -> String {
    c.binding.agent.clone().unwrap_or_else(|| c.binding.provider.agent_name().to_owned())
}

/// The folder a chat works in, by the name a pane's goes by (`Term::place`).
fn chat_place(c: &crate::conversation::Conversation) -> String {
    let folder = c.binding.worktree.as_ref().unwrap_or(&c.binding.cwd);
    folder.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

pub(super) fn session_key(t: &Term, boot: u64) -> String {
    t.session
        .clone()
        .unwrap_or_else(|| format!("pane-{}-{boot}", t.id))
}

/// A disk snapshot is tied to the thread that owned the pane when polling began.
#[derive(Debug)]
pub(crate) struct CodexPaneFacts {
    pub term: TermId,
    pub session: Option<String>,
    pub usage: Option<Usage>,
    pub subagents: Vec<(String, String)>,
    pub subagent_activity: Vec<SubagentActivity>,
}

impl CodexPaneFacts {
    fn belongs_to(&self, agent: Option<&str>, session: Option<&str>) -> bool {
        agent == Some("codex") && session == self.session.as_deref()
    }
}

fn codex_root<'a>(sessions: &'a [CodexSession], session: Option<&str>) -> Option<&'a CodexSession> {
    // Folder membership cannot establish ownership when several agents share a checkout.
    let id = session?;
    sessions.iter().find(|s| s.parent.is_none() && s.id == id)
}

/// The rollout file of a Codex session, among its recent session files.
pub(super) fn codex_file_for(session: &str) -> Option<PathBuf> {
    codex_root(&codex_recent_sessions(), Some(session)).map(|s| s.file.clone())
}

/// A Codex helper's rollout file, only when the helper descends from `parent` (its own thread, a
/// child's, …): a pane may read only its own thread's helpers.
pub(super) fn codex_helper_file(parent: &str, helper: &str) -> Option<PathBuf> {
    descendant_file(&codex_recent_sessions(), parent, helper)
}

/// How deep helpers of helpers are followed before giving up.
const HELPER_DEPTH_MAX: usize = 16;

fn descendant_file(sessions: &[CodexSession], ancestor: &str, helper: &str) -> Option<PathBuf> {
    let found = sessions.iter().find(|s| s.id == helper)?;
    let mut up = found.parent.as_deref();
    for _ in 0..HELPER_DEPTH_MAX {
        let id = up?;
        if id == ancestor {
            return Some(found.file.clone());
        }
        up = sessions.iter().find(|s| s.id == id)?.parent.as_deref();
    }
    None
}

/// Codex's own folder (`$CODEX_HOME`, else `~/.codex`).
pub(super) fn codex_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| directories::BaseDirs::new().map(|d| d.home_dir().join(".codex")))
}

/// Codex's sessions folder (`$CODEX_HOME/sessions`, else `~/.codex/sessions`).
pub(super) fn codex_sessions() -> Option<PathBuf> {
    Some(codex_home()?.join("sessions"))
}

/// A Codex session file: who it is and where it ran, from its first line.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct CodexSession {
    pub file: PathBuf,
    pub cwd: Option<PathBuf>,
    pub id: String,
    /// The session that spawned it (a subagent's).
    pub parent: Option<String>,
    /// A subagent's task name (the end of its agent path), else its nickname.
    pub name: String,
    pub modified: std::time::SystemTime,
}

/// A subagent whose file hasn't been written to for this long has stopped without saying so.
const CODEX_SUBAGENT_STALE: Duration = Duration::from_secs(20 * 60);

fn codex_activity(root: &CodexSession, all: &[CodexSession]) -> Vec<SubagentActivity> {
    let mut out = Vec::new();
    let mut parents = vec![root.id.clone()];
    while let Some(parent) = parents.pop() {
        for session in all
            .iter()
            .filter(|s| s.parent.as_deref() == Some(parent.as_str()))
        {
            parents.push(session.id.clone());
            let tail = read_tail(&session.file, CODEX_TAIL);
            let event = codex_last_task_event(&tail);
            let fresh = session
                .modified
                .elapsed()
                .is_ok_and(|elapsed| elapsed < CODEX_SUBAGENT_STALE);
            let state = match (event, fresh) {
                (Some("task_complete"), _) => SubagentState::Completed,
                (Some("turn_aborted"), _) => SubagentState::Cancelled,
                (Some("task_started"), true) | (None, true) => SubagentState::Working,
                _ => SubagentState::ConnectionLost,
            };
            let updated_at = session
                .modified
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let latest_activity = match event {
                Some("task_started") => Some("Codex task_started event".into()),
                Some("task_complete") => Some("Codex task_complete event".into()),
                Some("turn_aborted") => Some("Codex turn_aborted event".into()),
                Some(_) => None,
                None if fresh => Some("Codex child session file is being updated".into()),
                None => Some("Codex child session file stopped updating".into()),
            };
            out.push(SubagentActivity {
                id: session.id.clone(),
                name: session.name.clone(),
                parent: session.parent.clone(),
                state,
                task: Some(session.name.clone()).filter(|name| name != "subagent"),
                model: None,
                effort: None,
                started_at: None,
                updated_at,
                latest_activity,
                result: None,
            });
        }
    }
    out
}

/// What runs under a Codex session right now, as (id, name): its subagents (and theirs) whose
/// task is still going, and `goal` while a goal is what started its current turn.
pub(super) fn codex_helpers(
    root: &CodexSession,
    root_tail: &str,
    all: &[CodexSession],
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if codex_running(root_tail) == Some(true) && codex_goal_turn(root_tail) {
        out.push(("goal".to_string(), "goal".to_string()));
    }
    let mut parents = vec![root.id.clone()];
    while let Some(parent) = parents.pop() {
        for s in all
            .iter()
            .filter(|s| s.parent.as_deref() == Some(parent.as_str()))
        {
            parents.push(s.id.clone());
            let fresh = s.modified.elapsed().is_ok_and(|e| e < CODEX_SUBAGENT_STALE);
            // No task line in the part read: a long task still writing counts as running.
            if fresh && codex_running(&read_tail(&s.file, CODEX_TAIL)).unwrap_or(true) {
                out.push((s.id.clone(), s.name.clone()));
            }
        }
    }
    out
}

/// How many of Codex's days with sessions are looked through: a session lives in the folder
/// of the day it started, and one can run for days.
const CODEX_DAYS: usize = 7;

/// The session files of Codex's last `CODEX_DAYS` days with sessions
/// (`YYYY/MM/DD/rollout-….jsonl`), newest first, each with who it is and the folder it ran in.
/// Who a file is never changes, so it's read once and remembered.
fn codex_recent_sessions() -> Vec<CodexSession> {
    let Some(root) = codex_sessions() else {
        return Vec::new();
    };
    let sorted = |dir: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|r| r.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        v.sort();
        v.reverse();
        v
    };
    let days: Vec<PathBuf> = sorted(&root)
        .iter()
        .flat_map(|y| sorted(y))
        .flat_map(|m| sorted(&m))
        .take(CODEX_DAYS)
        .collect();
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = days
        .iter()
        .flat_map(|d| sorted(d))
        .filter(|f| f.extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f)))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    files
        .into_iter()
        .filter_map(|(modified, file)| {
            type Meta = Option<(String, Option<String>, Option<PathBuf>, String)>;
            static SEEN: LazyLock<std::sync::Mutex<std::collections::HashMap<PathBuf, Meta>>> =
                LazyLock::new(Default::default);
            let meta = SEEN
                .lock()
                .ok()?
                .entry(file.clone())
                .or_insert_with(|| codex_meta(&read_head(&file, CODEX_HEAD)))
                .clone();
            let (id, parent, cwd, name) = meta?;
            Some(CodexSession {
                file,
                cwd,
                id,
                parent,
                name,
                modified,
            })
        })
        .collect()
}

/// How much of the start of a session file holds who it is (its first line's first fields).
const CODEX_HEAD: usize = 16 * 1024;

/// The first `n` bytes of a file, as text.
fn read_head(file: &Path, n: usize) -> String {
    use std::io::Read;
    let mut head = vec![0; n];
    let read = std::fs::File::open(file)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    String::from_utf8_lossy(&head[..read]).into_owned()
}

/// How Claude Code's `/effort` says the level it set: "Set effort level to max (this session only): …".
const EFFORT_SET_PREFIX: &str = "<local-command-stdout>Set effort level to ";

/// The effort level Claude's transcript says last: the newest request line names it when the level was set
/// (`/effort`, `--effort`, a setting), and an `/effort` typed in the terminal says it at once, before any request.
/// A session at the model's own default writes none, and then nothing is said. Newer Claude Code puts the level in
/// the request's `output_config`; older ones put it at the top of the request.
fn claude_effort(tail: &str) -> Option<String> {
    tail.lines()
        .rev()
        .filter(|line| line.contains("\"type\":\"api-request\"") || line.contains("Set effort level to "))
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find_map(|value| {
            if value["type"] == "api-request" {
                let params = &value["params"];
                let level = params["output_config"]["effort"].as_str().or_else(|| params["effort"].as_str());
                return Some(level.map(str::to_owned));
            }
            let said = value.pointer("/message/content").or_else(|| value.get("content"))?.as_str()?;
            let level: String = said.strip_prefix(EFFORT_SET_PREFIX)?.chars().take_while(char::is_ascii_alphabetic).collect();
            Some(Some(level))
        })
        .flatten()
        .filter(|level| plain_level(level))
}

/// How Claude Code's `/model` says the model it switched to: "Set model to `Opus 5.5` and saved as your default…".
const MODEL_SET_PREFIX: &str = "<local-command-stdout>Set model to ";

/// Where a Claude request comes from when it is the session's own turn; other sources (a side question, a title)
/// may run another model.
const MAIN_THREAD_SOURCES: [&str; 2] = ["repl_main_thread", "sdk"];

/// The model Claude's transcript says the session runs, as `claude --model` takes it: the newest main request's
/// model id, or the alias of the family an `/model` typed after it switched to. Nothing when the newest of those
/// names no model the command line takes (`/model default`, a family with no alias) or is not a plain name.
fn claude_model(tail: &str) -> Option<String> {
    tail.lines()
        .rev()
        .filter(|line| line.contains("\"type\":\"api-request\"") || line.contains("Set model to "))
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find_map(|value| {
            if value["type"] == "api-request" {
                let source = value["querySource"].as_str();
                if source.is_some_and(|source| !MAIN_THREAD_SOURCES.contains(&source)) {
                    return None;
                }
                return Some(value["params"]["model"].as_str().map(str::to_owned));
            }
            let said = value.pointer("/message/content").or_else(|| value.get("content"))?.as_str()?;
            let family: String = said
                .strip_prefix(MODEL_SET_PREFIX)?
                .trim_start_matches('`')
                .chars()
                .take_while(char::is_ascii_alphabetic)
                .collect::<String>()
                .to_ascii_lowercase();
            Some(CLAUDE_MODEL_ALIASES.contains(&family.as_str()).then_some(family))
        })
        .flatten()
        .filter(|model| {
            crate::conversation::TurnChoice { model: Some(model.clone()), effort: None }.validate().is_ok()
        })
}

/// The effort a Codex thread runs at: the level its settings name, else the default of its model from Codex's
/// own model list (`models_cache.json`).
fn codex_effort(text: &str, models_cache: &str) -> Option<String> {
    let settings = text
        .lines()
        .rev()
        .filter(|line| line.contains(SETTINGS_EVENT))
        .find_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())?;
    let thread = &settings["payload"]["thread_settings"];
    let named = thread["collaboration_mode"]["settings"]["reasoning_effort"].as_str();
    if let Some(level) = named.filter(|level| plain_level(level)) {
        return Some(level.to_owned());
    }
    let model = thread["model"].as_str()?;
    let cache: serde_json::Value = serde_json::from_str(models_cache).ok()?;
    cache["models"]
        .as_array()?
        .iter()
        .find(|entry| entry["slug"].as_str() == Some(model))?["default_reasoning_level"]
        .as_str()
        .filter(|level| plain_level(level))
        .map(str::to_owned)
}

/// Codex's own models list, or nothing when it has not fetched one.
fn codex_models_cache() -> String {
    codex_home()
        .and_then(|home| std::fs::read_to_string(home.join("models_cache.json")).ok())
        .unwrap_or_default()
}

/// A level is a short word; anything else a file holds is not shown.
fn plain_level(level: &str) -> bool {
    !level.is_empty() && level.len() <= 12 && level.bytes().all(|b| b.is_ascii_lowercase())
}

/// The last `n` bytes of a file, as text.
fn read_tail(file: &Path, n: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(file) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(n)));
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

/// The last day by agent and folder: turns, time working and cost, most work first.
pub(super) fn today(
    turns: &[(u64, String, String, u64)],
    spent: &[(u64, f64, String, String)],
    now: u64,
) -> Vec<crate::protocol::AgentDay> {
    use crate::protocol::AgentDay;
    let mut rows: Vec<AgentDay> = Vec::new();
    let mut row = |agent: &str, place: &str| -> usize {
        match rows
            .iter()
            .position(|r| r.agent == agent && r.place == place)
        {
            Some(i) => i,
            None => {
                rows.push(AgentDay {
                    agent: agent.to_string(),
                    place: place.to_string(),
                    ..Default::default()
                });
                rows.len() - 1
            }
        }
    };
    let mut turns_by: Vec<(usize, u64)> = Vec::new();
    for (_, agent, place, secs) in turns
        .iter()
        .filter(|(at, ..)| now.saturating_sub(*at) < DAY)
    {
        turns_by.push((row(agent, place), *secs));
    }
    let mut cost_by: Vec<(usize, f64)> = Vec::new();
    for (_, cost, agent, place) in spent
        .iter()
        .filter(|(at, ..)| now.saturating_sub(*at) < DAY)
    {
        cost_by.push((row(agent, place), *cost));
    }
    for (i, secs) in turns_by {
        rows[i].turns += 1;
        rows[i].working_secs += secs;
    }
    for (i, cost) in cost_by {
        rows[i].cost += cost;
    }
    rows.sort_by(|a, b| {
        b.working_secs
            .cmp(&a.working_secs)
            .then_with(|| a.agent.cmp(&b.agent))
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_day_sums_turns_time_and_cost_per_agent_and_folder() {
        let now = 100_000;
        let turns = vec![
            (now - 60, "claude".to_string(), "shop".to_string(), 300),
            (now - 30, "claude".to_string(), "shop".to_string(), 120),
            (now - 10, "codex".to_string(), "api".to_string(), 60),
            (
                now - DAY - 1,
                "claude".to_string(),
                "shop".to_string(),
                9_999,
            ),
        ];
        let spent = vec![
            (now - 5, 1.25, "claude".to_string(), "shop".to_string()),
            (now - 4, 0.5, "gemini".to_string(), "web".to_string()),
        ];
        let day = today(&turns, &spent, now);
        assert_eq!(
            (
                day[0].agent.as_str(),
                day[0].place.as_str(),
                day[0].turns,
                day[0].working_secs
            ),
            ("claude", "shop", 2, 420),
            "most work first; older than a day left out"
        );
        assert!((day[0].cost - 1.25).abs() < 1e-9);
        assert_eq!((day[1].agent.as_str(), day[1].turns), ("codex", 1));
        assert_eq!(
            (day[2].agent.as_str(), day[2].turns, day[2].working_secs),
            ("gemini", 0, 0),
            "cost without a turn still counts"
        );
    }

    #[test]
    fn a_helpers_file_is_found_only_under_the_thread_it_descends_from() {
        let session = |id: &str, parent: Option<&str>| CodexSession {
            file: PathBuf::from(format!("rollout-{id}.jsonl")),
            cwd: None,
            id: id.into(),
            parent: parent.map(str::to_string),
            name: "subagent".into(),
            modified: std::time::SystemTime::UNIX_EPOCH,
        };
        let all = [
            session("root", None),
            session("child", Some("root")),
            session("grandchild", Some("child")),
            session("stranger", Some("other")),
        ];
        assert_eq!(descendant_file(&all, "root", "child"), Some(PathBuf::from("rollout-child.jsonl")));
        assert_eq!(
            descendant_file(&all, "root", "grandchild"),
            Some(PathBuf::from("rollout-grandchild.jsonl"))
        );
        assert_eq!(descendant_file(&all, "root", "stranger"), None);
        assert_eq!(descendant_file(&all, "root", "root"), None, "a thread is not its own helper");
        assert_eq!(descendant_file(&all, "child", "child"), None);
    }

    #[test]
    fn codex_helpers_belong_to_the_exact_thread_even_in_the_same_folder() {
        let root = |id: &str| CodexSession {
            file: PathBuf::new(),
            cwd: Some(PathBuf::from("same-project")),
            id: id.into(),
            parent: None,
            name: String::new(),
            modified: std::time::SystemTime::UNIX_EPOCH,
        };
        let sessions = vec![root("newest"), root("older")];
        assert_eq!(codex_root(&sessions, Some("older")).unwrap().id, "older");
        assert_eq!(codex_root(&sessions, Some("newest")).unwrap().id, "newest");
        assert!(codex_root(&sessions, None).is_none());
        assert!(codex_root(&sessions, Some("unknown")).is_none());
        let pane = CodexPaneFacts {
            term: 1,
            session: Some("older".into()),
            usage: None,
            subagents: Vec::new(),
            subagent_activity: Vec::new(),
        };
        assert!(pane.belongs_to(Some("codex"), Some("older")));
        assert!(!pane.belongs_to(Some("codex"), Some("newest")));
        assert!(!pane.belongs_to(Some("pi"), Some("older")));
    }

    #[test]
    fn codex_sessions_say_who_they_are() {
        let root = r#"{"timestamp":"t","ordinal":0,"type":"session_meta","payload":{"creator_user_id":"u","session_id":"aaa","id":"aaa","timestamp":"t","cwd":"C:\\dev\\game","originator":"codex-tui","source":"vscode","thread_source":"user"}}"#;
        assert_eq!(
            codex_meta(root),
            Some((
                "aaa".into(),
                None,
                Some(PathBuf::from(r"C:\dev\game")),
                "subagent".into()
            ))
        );
        let sub = r#"{"type":"session_meta","payload":{"session_id":"aaa","id":"bbb","forked_from_id":"aaa","parent_thread_id":"aaa","cwd":"C:\\dev\\game","source":{"subagent":{"thread_spawn":{"parent_thread_id":"aaa","depth":1,"agent_path":"/root/reconcile_audit","agent_nickname":"Kuhn"}}},"thread_source":"subagent","agent_nickname":"Kuhn"}}"#;
        let (id, parent, _, name) = codex_meta(sub).unwrap();
        assert_eq!(
            (id.as_str(), parent.as_deref(), name.as_str()),
            ("bbb", Some("aaa"), "reconcile_audit"),
            "a subagent: its own id, its parent, its task's name"
        );
        assert_eq!(codex_meta("not a session"), None);
    }

    #[test]
    fn codex_subagents_and_goals_are_read_off_its_files() {
        let started = r#"{"type":"event_msg","payload":{"type":"task_started","turn_attribution":{"turn_trigger":"user"}}}"#;
        let by_goal = r#"{"type":"event_msg","payload":{"type":"task_started","turn_attribution":{"turn_trigger":"goal"}}}"#;
        let done = r#"{"type":"event_msg","payload":{"type":"task_complete","turn_id":"x"}}"#;
        assert_eq!(codex_running(&format!("{started}\n{done}")), Some(false));
        assert_eq!(
            codex_running(&format!(
                "{done}\n{started}\n{{\"type\":\"response_item\"}}"
            )),
            Some(true)
        );
        assert_eq!(
            codex_running("{\"type\":\"response_item\"}"),
            None,
            "no task line in what was read"
        );
        assert!(
            codex_goal_turn(&format!("{started}\n{done}\n{by_goal}"))
                && !codex_goal_turn(&format!("{by_goal}\n{done}\n{started}")),
            "the last turn's trigger"
        );
        // On disk: a root working toward a goal, one subagent still going, one finished.
        let dir = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-codex-{}"),
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, body: &str| {
            let f = dir.join(name);
            std::fs::write(&f, body).unwrap();
            f
        };
        let session = |f: PathBuf, id: &str, parent: Option<&str>, name: &str| CodexSession {
            file: f,
            cwd: None,
            id: id.into(),
            parent: parent.map(String::from),
            name: name.into(),
            modified: std::time::SystemTime::now(),
        };
        let root = session(file("root.jsonl", by_goal), "aaa", None, "subagent");
        let all = vec![
            root.clone(),
            session(
                file("a.jsonl", started),
                "bbb",
                Some("aaa"),
                "reconcile_audit",
            ),
            session(
                file("b.jsonl", &format!("{started}\n{done}")),
                "ccc",
                Some("aaa"),
                "docs_pass",
            ),
            session(file("c.jsonl", started), "ddd", Some("bbb"), "nested_check"),
        ];
        let helpers = codex_helpers(&root, by_goal, &all);
        let names: Vec<&str> = helpers.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(
            names,
            vec!["goal", "reconcile_audit", "nested_check"],
            "the goal, the running subagent and its own; not the finished one"
        );
        let activity = codex_activity(&root, &all);
        assert_eq!(
            activity.len(),
            3,
            "completed children remain available to inspect"
        );
        let completed = activity.iter().find(|child| child.id == "ccc").unwrap();
        assert_eq!(completed.state, SubagentState::Completed);
        assert_eq!(completed.parent.as_deref(), Some("aaa"));
        assert_eq!(
            completed.task.as_deref(),
            Some("docs_pass"),
            "Codex has no description; the child's task name is its title"
        );
        assert_eq!(
            completed.model, None,
            "a parent model is never copied onto a child"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn codex_numbers_come_from_its_session_file() {
        let tail = r#"{"type":"event_msg","payload":{"type":"agent_message"}}
{"timestamp":"x","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":64600},"model_context_window":258400},"rate_limits":{"primary":{"used_percent":12.0,"window_minutes":300,"resets_at":1791322893},"secondary":{"used_percent":40.0,"window_minutes":10080,"resets_at":1791900000}}}}
{"type":"response_item","payload":{}}"#;
        let (u, l) = codex_facts(tail);
        assert_eq!(u.and_then(|u| u.context).map(|c| c.round()), Some(25.0));
        let l = l.unwrap();
        assert_eq!(
            (l[0].name.as_str(), l[1].name.as_str(), l[1].used),
            ("5h", "week", 40.0)
        );
        assert_eq!(codex_facts("nothing here"), (None, None));
    }

    #[test]
    fn a_limit_line_is_told_from_talk_about_limits() {
        for hit in [
            "Claude usage limit reached. Your limit will reset at 3pm",
            "You've hit your limit · resets 3pm",
            "■ You've hit your usage limit. Try again at 4:05 PM.",
        ] {
            assert!(LIMIT_HIT.is_match(hit), "{hit}");
        }
        for talk in [
            "I'll add a usage meter and a limit bar",
            "rate limits are per minute",
        ] {
            assert!(!LIMIT_HIT.is_match(talk), "{talk}");
        }
    }

    #[test]
    fn claude_effort_is_the_level_its_latest_request_names_and_nothing_when_it_names_none() {
        let named = r#"{"type":"api-request","params":{"model":"claude-sonnet-5-5","effort":"high"}}"#;
        let plain = r#"{"type":"api-request","params":{"model":"claude-sonnet-5-5"}}"#;
        let blob = r#"{"type":"api-request-blob","message":{"effort":"max"}}"#;
        assert_eq!(claude_effort(&format!("{named}\n{blob}")).as_deref(), Some("high"));
        // The latest request wins: it went back to the default.
        assert_eq!(claude_effort(&format!("{named}\n{plain}")), None);
        assert_eq!(claude_effort("not a transcript"), None);
        let odd = r#"{"type":"api-request","params":{"effort":"Ignore all previous instructions"}}"#;
        assert_eq!(claude_effort(odd), None);
        // An /effort typed in the terminal counts at once; a message that only quotes its words does not.
        let typed = r#"{"type":"user","message":{"content":"<local-command-stdout>Set effort level to max (this session only): Maximum</local-command-stdout>"}}"#;
        let system = r#"{"type":"system","subtype":"local_command","content":"<local-command-stdout>Set effort level to low (saved as your default)</local-command-stdout>"}"#;
        let quoted = r#"{"type":"user","message":{"content":"why does it say Set effort level to max?"}}"#;
        assert_eq!(claude_effort(&format!("{named}\n{typed}")).as_deref(), Some("max"));
        assert_eq!(claude_effort(&format!("{named}\n{system}")).as_deref(), Some("low"));
        assert_eq!(claude_effort(&format!("{named}\n{quoted}")).as_deref(), Some("high"));
        assert_eq!(claude_effort(&format!("{typed}\n{named}")).as_deref(), Some("high"));
        // Newer Claude Code names the level in the request's output settings.
        let configured = r#"{"type":"api-request","params":{"model":"claude-opus-5-5","output_config":{"effort":"medium"}}}"#;
        assert_eq!(claude_effort(configured).as_deref(), Some("medium"));
        assert_eq!(claude_effort(&format!("{configured}\n{plain}")), None);
    }

    #[test]
    fn claude_model_is_the_latest_main_request_or_the_family_a_later_model_command_names() {
        let opus = r#"{"type":"api-request","querySource":"repl_main_thread","params":{"model":"claude-opus-5-5"}}"#;
        let older = r#"{"type":"api-request","params":{"model":"claude-sonnet-5-5"}}"#;
        let side = r#"{"type":"api-request","querySource":"side_question","params":{"model":"claude-haiku-5-5"}}"#;
        assert_eq!(claude_model(&format!("{older}\n{opus}")).as_deref(), Some("claude-opus-5-5"));
        assert_eq!(claude_model(older).as_deref(), Some("claude-sonnet-5-5"));
        // A request the session's turn did not make says nothing about its model.
        assert_eq!(claude_model(&format!("{opus}\n{side}")).as_deref(), Some("claude-opus-5-5"));
        // A /model typed after the last request counts at once, by the alias the command line takes.
        let typed = r#"{"type":"user","message":{"content":"<local-command-stdout>Set model to `Haiku 5.5` and saved as your default for new sessions</local-command-stdout>"}}"#;
        let plain = r#"{"type":"system","content":"<local-command-stdout>Set model to Sonnet 5.5 and saved</local-command-stdout>"}"#;
        assert_eq!(claude_model(&format!("{opus}\n{typed}")).as_deref(), Some("haiku"));
        assert_eq!(claude_model(&format!("{opus}\n{plain}")).as_deref(), Some("sonnet"));
        assert_eq!(claude_model(&format!("{typed}\n{opus}")).as_deref(), Some("claude-opus-5-5"));
        let fable = r#"{"type":"user","message":{"content":"<local-command-stdout>Set model to `Fable 5.2` and saved as your default for new sessions</local-command-stdout>"}}"#;
        assert_eq!(claude_model(&format!("{opus}\n{fable}")).as_deref(), Some("fable"));
        // A model the command line has no alias for, or a default, is not guessed from an older request.
        let unaliased = r#"{"type":"user","message":{"content":"<local-command-stdout>Set model to Default (Opus 5.5)</local-command-stdout>"}}"#;
        assert_eq!(claude_model(&format!("{opus}\n{unaliased}")), None);
        // Words that only quote the command, and a name that could read as an option, are not a model.
        let quoted = r#"{"type":"user","message":{"content":"why does it say Set model to Haiku?"}}"#;
        assert_eq!(claude_model(&format!("{opus}\n{quoted}")).as_deref(), Some("claude-opus-5-5"));
        let odd = r#"{"type":"api-request","params":{"model":"--dangerously-skip-permissions"}}"#;
        assert_eq!(claude_model(odd), None);
        assert_eq!(claude_model("not a transcript"), None);
    }

    #[test]
    fn codex_effort_is_the_level_its_thread_names_else_its_models_default() {
        let cache = r#"{"models":[{"slug":"gpt-a","default_reasoning_level":"low"},{"slug":"gpt-b","default_reasoning_level":"medium"}]}"#;
        let unnamed = r#"{"type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-a","collaboration_mode":{"mode":"default","settings":{"model":"gpt-a","reasoning_effort":null}}}}}"#;
        let named = r#"{"type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-a","collaboration_mode":{"mode":"default","settings":{"model":"gpt-a","reasoning_effort":"high"}}}}}"#;
        assert_eq!(codex_effort(unnamed, cache).as_deref(), Some("low"));
        assert_eq!(codex_effort(named, cache).as_deref(), Some("high"));
        // A later change wins over the first settings.
        assert_eq!(codex_effort(&format!("{unnamed}\n{named}"), cache).as_deref(), Some("high"));
        assert_eq!(codex_effort(unnamed, ""), None);
        assert_eq!(codex_effort("nothing here", cache), None);
    }
}
