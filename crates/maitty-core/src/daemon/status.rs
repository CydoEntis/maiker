//! Agent status: hook reports (checked on their own thread) and screen detection.

use super::*;

/// A status report waiting for its process chain to be checked.
pub(super) struct HookJob {
    pub(super) msg: ClientMsg,
    pub(super) pid: u32,
    /// The pane's own process, when there's a chain to check.
    pub(super) root: Option<u32>,
    pub(super) known: std::collections::HashSet<u32>,
}

/// One thread checks status reports' process chains, in the order they came, and hands
/// them back to the daemon loop.
pub(super) fn hook_thread(tx: mpsc::Sender<Ev>) -> std::sync::mpsc::Sender<HookJob> {
    let (jobs, rx) = std::sync::mpsc::channel::<HookJob>();
    let spawned = std::thread::Builder::new()
        .name("hook-check".into())
        .spawn(move || {
            for job in rx {
                let (verdict, chain) = match job.root {
                    Some(root) => scan::descends_from(job.pid, root, &job.known),
                    None => (None, Vec::new()),
                };
                let nested = match (&job.msg, job.root) {
                    (ClientMsg::Hook { agent, .. }, Some(root)) => {
                        scan::reports_from_nested_agent(job.pid, root, agent)
                    }
                    _ => false,
                };
                if tx
                    .blocking_send(Ev::HookChecked {
                        msg: job.msg,
                        verdict,
                        chain,
                        nested,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
    if let Err(e) = spawned {
        tracing::error!("couldn't start the hook thread: {e}");
    }
    jobs
}

/// How long after your last key, with the pane quiet, a question that's no longer on screen
/// counts as dismissed.
pub(super) const QUESTION_GONE_AFTER: Duration = Duration::from_secs(2);
/// How long a "needs you" with no question anywhere on screen lasts (you typed nothing).
pub(super) const UNASKED_QUESTION_GONE_AFTER: Duration = Duration::from_secs(8);
/// A numbered choice an agent offers ("❯ 1. Yes", Codex's "› 1. …"): a question, whatever its wording.
static CHOICES: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?m)^[\s│┃]*[❯›>]?\s*1\.\s+\S").unwrap());
/// Codex can keep working while an asynchronous question waits in its composer.
static CODEX_QUEUED_QUESTION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(crate::config::CODEX_QUEUED_QUESTION_PATTERN).unwrap()
});
/// What an agent's conversation file is called before it exists (Claude's `<session>.jsonl`).
const TRANSCRIPT_EXTENSION: &str = "jsonl";
const CODEX_QUESTION_WHY: &str = "screen: Codex has an unanswered question";
/// Why a turn that ended without a turn-end report is read as cancelled; nothing was finished,
/// so nothing is checked.
pub(super) const CANCELLED_WHY: &str = "progress bar gone, no turn end: cancelled";
/// A finish restored from before a restart: shown as Done, but it was announced (and maybe
/// heard) by the daemon that saw it happen, so it must not ring again on every restart.
pub(super) const RESTORED_DONE_WHY: &str = "hook: SessionStart, done and unseen before the restart";
const SCREEN_IDLE_RECOVERY_WHY: &str = "screen: explicit idle prompt recovered a missed turn end";
/// The reason a Claude permission dialog gives a pane its needs-you (`hook_report`).
const CLAUDE_DIALOG_WHY: &str = "hook: PermissionRequest";
const SCREEN_STARTED_IDLE_WHY: &str = "screen: at its prompt, and no turn was started";

/// Whether a reason for working is the agent's title alone, which an agent also turns while it
/// starts up: unlike a hook or its live turn on screen, it does not show that a turn began.
fn title_only(why: &str) -> bool {
    why.starts_with("screen: ") && why.ends_with(" rule `osc_title_working`")
}
/// A "done" held while subagents run is let through once none has been heard from for this
/// long (one died without saying so). Background agents can run, and wait on CI, for a while.
/// After a queued follow-up goes in, the agent has this long to say it has started on it
/// before the next one may go (an agent with no hooks never says).
const QUEUED_TURN_STARTS_WITHIN: Duration = Duration::from_secs(60);
pub(super) const SUBAGENTS_QUIET_AT_MOST: Duration = Duration::from_secs(60 * 60);
/// A permission ping this soon after a "working" is Claude repeating one already answered.
const REPEATED_PROMPT_WITHIN: Duration = Duration::from_secs(5);
/// Agents whose hooks report only the end of a turn, until their lifecycle hooks show up
/// (`Term::lifecycle_hooks`).
const HOOKS_END_ONLY: &[&str] = &["codex"];
/// These adapters report every reply/dismissal, including custom extension dialogs.
const NATIVE_PROMPT_LIFECYCLE: &[&str] = &["pi", "omp", "mastracode", "opencode", "kilo", "kimi"];
const FULL_LIFECYCLE_HOOKS: &[&str] = &["pi", "omp", "mastracode", "opencode", "kilo", "kimi"];
/// Codex hook events that start or continue a turn, or ask for approval. Seeing one means its
/// lifecycle hooks are installed and trusted, so the screen is not needed for those states.
const CODEX_LIFECYCLE_EVENTS: &[&str] = &[
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PermissionRequest",
];
const VISIBLE_BLOCKER_WHY: &str = "screen: a live agent dialog needs you";
/// The progress indicator gone this long with no turn-end: the turn was cancelled (Esc).
const CANCELLED_AFTER: Duration = Duration::from_secs(2);
/// An agent read from its screen (no hooks) is done only once its screen has been still this
/// long: working ones redraw a timer every second.
const SCREEN_DONE_QUIET: Duration = Duration::from_secs(5);
/// A finish read off the screen after less "work" than this is a title blink, not a turn:
/// the status shows it but nobody is told. Codex's title flicks to working and its idle
/// prompt "recovers" the end two seconds later, which rang for nothing.
const SCREEN_FINISH_MIN_TURN_SECS: u64 = 5;

/// The longest hook event name a refused report is shown with.
const IGNORED_EVENT_MAX: usize = 64;
/// A refused report from a sender without the pane's secret: nothing it sent is repeated.
pub(super) const IGNORED_NO_SECRET: &str = "a status report without the pane's secret";

/// A hook's event as a refused report names it: its own name when it is a plain one (`Stop`,
/// `Notification:permission_prompt`), else `a report`, so a sender cannot put words in the history.
pub(super) fn event_word(event: &str) -> &str {
    let plain = !event.is_empty()
        && event.len() <= IGNORED_EVENT_MAX
        && event.chars().all(|c| c.is_ascii_alphanumeric() || ":_-".contains(c));
    if plain { event } else { "a report" }
}

/// Which end of an agent's turn a snapshot keeps: its start, whose commit the end counts from, or
/// its end, counted from that start.
#[derive(Debug, PartialEq)]
pub(super) enum TurnSnapshot {
    Began(TermId),
    Ended(TermId, String),
}

impl Daemon {
    /// Keep a refused report on `term` for its status history; the pane is sent again only when it is new.
    pub(super) fn ignore_report(&mut self, term: TermId, why: &str) {
        if let Some(t) = self.terms.get_mut(&term)
            && t.ignore_report(why)
        {
            self.dirty = true;
        }
    }

    /// A status report whose sender checked out (`verdict`: did its process chain lead to
    /// the pane; None when it couldn't be traced and the secret decides).
    pub(super) fn apply_hook(&mut self, msg: ClientMsg, verdict: Option<bool>, chain: Vec<u32>) {
        let ClientMsg::Hook {
            term,
            agent,
            status,
            session,
            cwd,
            prompt,
            said,
            subagent,
            event,
            pid,
            transcript,
            model,
            name,
            background,
            background_agents,
            background_reported,
            ask,
            call,
            ..
        } = msg
        else {
            return;
        };
        let helper_id = subagent.as_ref().map(|sa| sa.id.clone());
        match verdict {
            Some(false) => {
                tracing::info!(
                    "ignoring a status report for pane {term} from pid {pid} outside it"
                );
                self.ignore_report(term, &format!("hook: {} from a process outside the pane", event_word(&event)));
                return;
            }
            Some(true) => {
                if let Some(t) = self.terms.get_mut(&term) {
                    t.trusted.extend(chain);
                }
            }
            None => {}
        }
        let session_id = session.as_ref().filter(|s| {
            !s.is_empty()
                && s.len() < 128
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        });
        // Another session reporting while the pane's own agent is mid-turn is an agent it ran (a
        // headless `claude -p`) whose processes could not be read (`reports_from_nested_agent`):
        // the pane's agent cannot change sessions inside a turn. Taken for the pane's, its end
        // said the pane's agent was gone.
        if subagent.is_none()
            && let (Some(t), Some(id)) = (self.terms.get(&term), session_id)
            && t.status == Status::Working
            && !t.own_turn_over
            && t.session.as_deref().is_some_and(|own| own != id)
        {
            tracing::debug!("pane {term}: ignoring {event} from session {id} inside its own agent's turn");
            self.ignore_report(term, &format!("hook: {} from another session during this one's turn", event_word(&event)));
            return;
        }
        if let Some(t) = self.terms.get_mut(&term) {
            // A helper's first event can be the first reliable source of the parent ID.
            // Set the thread before recording its helper, or the later ID check clears it.
            // Ids end up in a shell command on restore: `session_id` keeps them boring.
            if let Some(id) = session_id {
                // A new session (/clear, /resume) has none of the old one's helpers.
                if t.session.as_deref() != Some(id) {
                    t.subagents.clear();
                    t.subagent_hooks_seen = false;
                    t.helper_work.clear();
                    let now = term::unix_now();
                    for activity in &mut t.subagent_activity {
                        if activity.state.active() {
                            activity.state = SubagentState::ConnectionLost;
                            activity.updated_at = now;
                            activity.latest_activity = Some(
                                "Parent session changed before child completion was reported"
                                    .into(),
                            );
                            self.dirty = true;
                        }
                    }
                }
                t.session = Some(id.clone());
            }
            // A new prompt starts a new turn: five of one call means in one turn.
            if matches!(event.as_str(), "UserPromptSubmit" | "BeforeAgent") {
                t.call_run.clear();
            }
            if let Some(call) = call.as_deref().and_then(super::repeats::parse_call) {
                t.call_run.push(call);
            }
            // Only the agent's own reports say where its own turn is: a helper's are its own.
            if subagent.is_none() {
                match status {
                    HookStatus::Done | HookStatus::Idle => t.own_turn_over = true,
                    HookStatus::Working | HookStatus::Blocked | HookStatus::Gone => t.own_turn_over = false,
                    HookStatus::Same => {}
                }
                // A turn has started on what was typed: the next queued follow-up waits for its
                // end, not out the minute (`QUEUED_TURN_STARTS_WITHIN`). Helpers can keep the pane
                // working throughout, so this is the only start there is to see.
                if event == "UserPromptSubmit" {
                    t.queue_sent = None;
                }
            }
            if let Some(sa) = subagent {
                if agent == "codex" && matches!(event.as_str(), "SubagentStart" | "SubagentStop") {
                    t.subagent_hooks_seen = true;
                }
                t.subagent_seen = Some(Instant::now());
                let current = t
                    .subagent_activity
                    .iter()
                    .find(|activity| activity.id == sa.id);
                let event_at = if sa.reported_at == 0 {
                    term::unix_now()
                } else {
                    sa.reported_at
                };
                let event_is_current = current.is_none_or(|activity| {
                    event_at > activity.updated_at
                        || (!sa.start && event_at == activity.updated_at)
                        || (sa.start && activity.state.active() && event_at == activity.updated_at)
                });
                // A helper's hooks are separate programs that stamp their own second, so what it
                // did last and that it finished can arrive in either order. Its word that it
                // finished stands whatever the stamps say, and only a start of its own
                // (`SubagentStart`) brings a finished helper back: news from inside it that
                // arrives afterwards is late, not a second run. Without this a finished helper
                // was listed as running again, then as stopped when the turn ended.
                let finished = current.is_some_and(|activity| {
                    matches!(
                        activity.state,
                        SubagentState::Completed | SubagentState::Failed | SubagentState::Cancelled
                    )
                });
                let late_news = sa.start && finished && event != "SubagentStart";
                let event_is_current = !late_news && (event_is_current || (!sa.start && current.is_some()));
                // A shell (or helper) a helper put in the background is that helper's work.
                if sa.start && !late_news && !sa.id.is_empty() && event == "PostToolUse" {
                    for task in &background {
                        if !t.helper_work.iter().any(|(helper, known)| *helper == sa.id && known == task) {
                            t.helper_work.push((sa.id.clone(), task.clone()));
                        }
                    }
                }
                // A helper whose turn ends while work it started still runs has paused, not
                // finished: Claude starts it again when that work ends. It stays listed, so its
                // parent stays working, until a stop with none of its own work left.
                let waiting_on_own_work = !sa.start
                    && !sa.id.is_empty()
                    && background_reported
                    && t.helper_work
                        .iter()
                        .any(|(helper, task)| *helper == sa.id && background.contains(task));
                if sa.start {
                    // Its start, or news from one already running (listed once; one
                    // missed while the app was away joins the list here).
                    if event_is_current
                        && (sa.id.is_empty() || !t.subagents.iter().any(|(id, _)| *id == sa.id))
                    {
                        t.subagents.push((sa.id.clone(), sa.kind.clone()));
                    }
                    if !sa.id.is_empty() && event_is_current {
                        let now = event_at;
                        if let Some(activity) =
                            t.subagent_activity.iter_mut().find(|a| a.id == sa.id)
                        {
                            activity.state = SubagentState::Working;
                            activity.updated_at = now;
                            activity.task = sa.task.clone().or_else(|| activity.task.clone());
                            activity.model = sa.model.clone().or_else(|| activity.model.clone());
                            activity.effort = sa.effort.clone().or_else(|| activity.effort.clone());
                            activity.latest_activity = sa
                                .activity
                                .clone()
                                .or_else(|| Some("Runtime reported child activity".into()));
                        } else {
                            t.subagent_activity.push(SubagentActivity {
                                id: sa.id.clone(),
                                name: sa.kind.clone(),
                                parent: t.session.clone(),
                                state: SubagentState::Working,
                                task: sa.task.clone(),
                                model: sa.model.clone(),
                                effort: sa.effort.clone(),
                                started_at: Some(now),
                                updated_at: now,
                                latest_activity: sa
                                    .activity
                                    .clone()
                                    .or_else(|| Some("Runtime reported child start".into())),
                                result: None,
                            });
                        }
                    }
                } else if waiting_on_own_work {
                    if !t.subagents.iter().any(|(id, _)| *id == sa.id) {
                        t.subagents.push((sa.id.clone(), sa.kind.clone()));
                    }
                } else if event_is_current
                    && let Some(i) = t
                        .subagents
                        .iter()
                        .position(|(id, _)| !sa.id.is_empty() && *id == sa.id)
                {
                    t.subagents.remove(i);
                } else if sa.id.is_empty() {
                    // A stop with no id can only be for the last one started.
                    t.subagents.pop();
                }
                // A stop for an id we never saw start (it began before the app was
                // listening) must not remove a different helper that is still running.
                tracing::debug!(
                    "pane {term}: {} helper(s) running after {event}",
                    t.subagents.len()
                );
                if !sa.start
                    && !sa.id.is_empty()
                    && event_is_current
                    && let Some(activity) = t.subagent_activity.iter_mut().find(|a| a.id == sa.id)
                {
                    activity.updated_at = event_at;
                    activity.task = sa.task.clone().or_else(|| activity.task.clone());
                    activity.model = sa.model.clone().or_else(|| activity.model.clone());
                    activity.effort = sa.effort.clone().or_else(|| activity.effort.clone());
                    if waiting_on_own_work {
                        activity.state = SubagentState::Working;
                        activity.latest_activity = Some("Waiting on its background work".into());
                    } else {
                        activity.state = SubagentState::Completed;
                        activity.latest_activity = sa
                            .activity
                            .or_else(|| Some("Runtime reported child stop".into()));
                    }
                }
                if !sa.start && !waiting_on_own_work {
                    t.helper_work.retain(|(helper, _)| *helper != sa.id);
                }
                self.dirty = true;
            }
            // The agent's own list of what still runs outranks our count of starts and stops:
            // a stop that never reached us must not leave a helper listed, or hold the turn. A
            // helper paused on work of its own that is still listed is not one of those.
            if event == "Stop" && background_reported && background_agents.is_empty() {
                let waiting = t.helpers_waiting_on(&background);
                self.dirty |= t.forget_unreported_subagents(
                    "The agent's turn ended with no helper running; its stop was never reported",
                    &waiting,
                );
            }
            // A turn over (or a new session) has no subagents left; a "done" while some
            // still run is held instead (see `hook`).
            if matches!(status, HookStatus::Gone)
                || (matches!(status, HookStatus::Idle) && event != "SessionStart")
            {
                t.subagents.clear();
                t.helper_work.clear();
                t.done_held = None;
                let now = term::unix_now();
                for activity in &mut t.subagent_activity {
                    if activity.state.active() {
                        activity.state = SubagentState::ConnectionLost;
                        activity.updated_at = now;
                        activity.latest_activity = Some(
                            "Parent session ended before child completion was reported".into(),
                        );
                        self.dirty = true;
                    }
                }
            }
            // The prompt a permission hook reports is the question, until the agent moves on. A
            // subagent's news (`Same`) and the ping that follows the prompt leave it alone.
            if event == "PermissionRequest" {
                t.ask = ask.and_then(|ask| super::permission_ask::clean_ask(ask, &agent));
                t.ask_agent = t.ask.as_ref().map(|_| agent.clone());
            } else if status != HookStatus::Same && !event.starts_with("Notification:") {
                t.ask = None;
            }
            if let Some(s) = said {
                t.said = s;
            }
            // Kept before the file exists: a new session's hook names it at SessionStart, and the agent
            // writes it only at the first prompt. Waiting for the file left a chat-first session with no
            // chat to type its first message in. A read checks the path itself (`follow::checked_path`).
            if let Some(tr) = transcript.filter(|p| p.extension().is_some_and(|ext| ext == TRANSCRIPT_EXTENSION) || p.is_file()) {
                t.transcript = Some(tr);
            }
            if let Some(p) = prompt.filter(|p| !p.trim().is_empty()) {
                if t.first_prompt.is_empty() {
                    t.first_prompt = p.clone();
                }
                t.summary = p;
            }
            if let Some(m) = model {
                t.model = m;
            }
            if let Some(n) = name {
                t.name = n;
            }
            // An agent stays in the group of the folder it started in: only its first
            // report places it, so its row doesn't jump as it works in other folders.
            if let Some(c) = cwd.filter(|c| !(t.hooked && t.agent.is_some()) && super::answering::is_dir(c)) {
                t.cwd = c;
                t.cwd_from_agent = true;
                t.refresh_head();
            }
        }
        if let Some(t) = self.terms.get_mut(&term) {
            let helper = helper_id.filter(|id| !id.is_empty());
            if status == HookStatus::Blocked {
                t.blocked_by_helper = helper;
            } else if status == HookStatus::Same
                && t.status == Status::Blocked
                && helper.is_some()
                && t.blocked_by_helper == helper
            {
                // The helper that asked something reports again: it was answered and works on.
                t.blocked_by_helper = None;
                self.set_status(term, Status::Working, "hook: the helper that asked carries on");
            }
        }
        self.hook_report(term, agent, status, &event, &background, &background_agents);
    }

    /// A report with no helper agents named, as the tests make them.
    #[cfg(test)]
    pub(super) fn hook(
        &mut self,
        term: TermId,
        agent: String,
        status: HookStatus,
        event: &str,
        background: &[String],
    ) {
        self.hook_report(term, agent, status, event, background, &[]);
    }

    fn hook_report(
        &mut self,
        term: TermId,
        agent: String,
        status: HookStatus,
        event: &str,
        background: &[String],
        background_agents: &[String],
    ) {
        tracing::debug!("hook for pane {term}: {event} -> {status:?}");
        if let Some(t) = self.terms.get_mut(&term) {
            let name = if event.is_empty() {
                "status report".to_string()
            } else {
                event.to_string()
            };
            t.last_hook = Some((name, term::unix_now()));
            t.last_hook_at = Some(Instant::now());
            // A report that arrived confirms the pane again (`Daemon::note_lost_reports`).
            if let Some(confirmed) = t.status_why.strip_suffix(super::hook_repair::UNCONFIRMED) {
                t.status_why = confirmed.to_string();
            }
            self.dirty = true;
        }
        if matches!(status, HookStatus::Done | HookStatus::Idle)
            && let Some(dest) = self
                .terms
                .get_mut(&term)
                .and_then(|t| t.pending_move.take())
        {
            self.relocate(term, &dest);
            return;
        }
        let Some(t) = self.terms.get_mut(&term) else {
            return;
        };
        t.screen_blocked_from = None;
        let now = Instant::now();
        // Claude stops when a turn waits on background work it started, and wakes itself when
        // that work ends: a pause, not a finish. A shell holds only the stop it began in (it
        // may be a server that never ends); a helper agent always ends and wakes it, so the
        // work is not over while one runs.
        let stopped = status == HookStatus::Done && event == "Stop";
        // Asked on a stop only, and on every stop: it also records what is running now.
        let began_work = stopped && t.paused_on_new_background_work(background);
        // A helper paused on a shell of its own wakes, then wakes this agent, like a running one.
        let paused = stopped
            && (began_work
                || !background_agents.is_empty()
                || !t.helpers_waiting_on(background).is_empty());
        if matches!(status, HookStatus::Done | HookStatus::Idle) {
            t.last_turn_end = now;
            if agent == "codex" {
                t.ended_activity = self
                    .agents
                    .iter()
                    .find(|a| a.name == "codex")
                    .and_then(|d| {
                        d.working.iter().find_map(|r| {
                            r.find(&t.tail_text(t.rows)).map(|m| m.as_str().to_owned())
                        })
                    });
            }
        }
        // Codex's notify runs as its own process and can arrive after the next turn has started.
        // Where its own Stop hook already reported the end, the late notice would end that turn.
        if agent == "codex" && event == "agent-turn-complete" && t.lifecycle_hooks {
            return;
        }
        let mut restored_done = false;
        let new = match status {
            HookStatus::Same => {
                // A subagent finished: if the turn was waiting on it, it's done now.
                if t.subagents.is_empty() && t.done_held.take().is_some() {
                    self.set_status(term, Status::Done, "hook: its last subagent finished");
                }
                self.dirty = true;
                return;
            }
            // Claude sometimes repeats a permission ping after you've already answered and it's
            // moved on: ignore one that comes right after a "working".
            HookStatus::Blocked
                if event == "Notification:permission_prompt"
                    && t.last_working_hook
                        .is_some_and(|w| w.elapsed() < REPEATED_PROMPT_WITHIN) =>
            {
                return;
            }
            // Done while subagents still run: hold it until they finish (or 3 minutes pass).
            HookStatus::Done if !t.subagents.is_empty() => {
                t.done_held = Some(now);
                // Claude wakes to read what its helpers found and stops again: that stop is
                // the finish to say, not the last helper's. Only a stop says so: Claude's "still
                // waiting for you" a minute later is no stop, and must not undo it.
                if stopped {
                    t.awaiting_background = paused;
                }
                self.dirty = true;
                return;
            }
            // A session starting again (after compaction, say) while its helpers still run is
            // the same turn carrying on, not an idle agent.
            HookStatus::Idle if event == "SessionStart" && !t.subagents.is_empty() => {
                self.dirty = true;
                return;
            }
            // After a restart, a session that was done and unseen comes back done.
            // Only the restored agent's own start says so: Codex reports none, and its first Idle
            // is an Esc, which is no finish.
            HookStatus::Idle if event == "SessionStart" && std::mem::take(&mut t.restore_unseen) => {
                restored_done = true;
                Status::Done
            }
            HookStatus::Gone => {
                t.hooked = false;
                t.lifecycle_hooks = false;
                t.hooked_process_seen = false;
                if t.conversation_id.is_none() {
                    t.agent = None;
                    t.session = None;
                    // Its follow-ups were for it: an agent started here next must not get them.
                    if !t.queue.is_empty() {
                        tracing::info!("pane {}: dropped {} follow-up(s) queued for an agent that ended", t.id, t.queue.len());
                        t.queue.clear();
                        t.queue_sent = None;
                    }
                    // A pane the desktop app started as this agent ends with it, unless an agent
                    // is back in a moment (`Daemon::close_ended_agents`).
                    if t.owner == Surface::Desktop && t.began_as_agent && !t.popup && !t.spare {
                        t.agent_ended = Some(now);
                    }
                }
                t.awaiting_background = false;
                t.background_known.clear();
                t.summary.clear();
                t.write_status(Status::None, "");
                self.dirty = true;
                self.note_loss();
                return;
            }
            // Claude's "still waiting for you", a minute after its turn ended, isn't a second
            // finish: one you've already looked at stays looked at (and doesn't alert again).
            HookStatus::Done if event == "Notification:idle_prompt" && t.status == Status::Idle => {
                return;
            }
            HookStatus::Working => Status::Working,
            HookStatus::Blocked => Status::Blocked,
            HookStatus::Idle => Status::Idle,
            HookStatus::Done => Status::Done,
        };
        t.hooked = true;
        // The agent reports again: a restore's "done and unseen" is over.
        t.restore_unseen = false;
        // An agent is reporting from the pane again: it did not end, it started over.
        t.agent_ended = None;
        // Any report after a typed message's Enter means the agent took it (or moved on).
        t.enter_sent = None;
        if agent == "codex" && CODEX_LIFECYCLE_EVENTS.contains(&event) {
            t.lifecycle_hooks = true;
        }
        if !agent.is_empty() {
            if t.agent.as_deref() != Some(&agent) {
                t.hooked_process_seen = false;
            }
            t.agent = Some(agent);
            t.take_resume_offer();
        }
        if new == Status::Working {
            t.last_working_hook = Some(now);
            // A helper's start is not the parent back at work: one that starts once the
            // turn is over is held like a turn end, and one more leaves a held end held.
            if event != "SubagentStart" {
                t.done_held = None;
            } else if matches!(t.status, Status::Idle | Status::Done) {
                t.done_held = Some(now);
            }
            t.progress_off = None;
        }
        if new != Status::Working {
            t.progress_off = None;
        }
        // Claude's repeated idle ping is not a turn end.
        let turn_end = status == HookStatus::Done && !event.starts_with("Notification:");
        let mut wake_up_ended = false;
        if turn_end {
            // A wake-up turn with no tool call ends without ever reporting working, so its
            // status doesn't change: it is still a turn to check and a finish to say.
            wake_up_ended = std::mem::replace(&mut t.awaiting_background, paused)
                && !paused
                && new == Status::Done
                && t.status == Status::Done;
            if wake_up_ended {
                t.turn_end_handled = false;
                t.after_snapshot_due = true;
            }
        }
        let why = if event.is_empty() {
            "status report"
        } else {
            event
        };
        let why = if restored_done {
            RESTORED_DONE_WHY.to_string()
        } else if paused {
            format!("hook: {why}, waiting on its background work")
        } else {
            format!("hook: {why}")
        };
        // A helper Claude starts again once its own background work ended is not the agent back
        // at work: the agent still wakes to read what it found, so its pause stands.
        let pause_stands = event == "SubagentStart" && t.awaiting_background;
        self.set_status(term, new, &why);
        if pause_stands && let Some(t) = self.terms.get_mut(&term) {
            t.awaiting_background = true;
        }
        // A turn-end report can arrive when the screen never showed the turn working, so the
        // status did not change. A paused turn is checked when the work really ends.
        if turn_end && !paused {
            self.turn_ended(term);
        }
        if wake_up_ended && !self.terms.get(&term).is_some_and(Term::check_running) {
            self.announce(term, Status::Done);
        }
        self.dirty = true;
    }

    /// Keep a pane's folder as its turn left it, at most once a turn: called where its checks
    /// start, and when it was cancelled, which starts none (a late turn end may follow).
    pub(super) fn snapshot_after_turn(&mut self, term: TermId) {
        let Some((agent, dir, base)) = self.terms.get_mut(&term).and_then(|t| {
            let due = std::mem::replace(&mut t.after_snapshot_due, false);
            let base = t.turn_base.take();
            Some((t.agent.clone().filter(|_| due)?, t.cwd.clone(), base))
        }) else {
            return;
        };
        let counted = base.map(|base| TurnSnapshot::Ended(term, base));
        self.snapshot_pane(format!("after {agent}'s turn"), dir, counted);
    }

    /// The snapshot a turn of `term` began from was kept: its end counts the files changed since.
    pub(super) fn turn_base_kept(&mut self, term: TermId, commit: String) {
        if let Some(t) = self.terms.get_mut(&term) {
            t.turn_base = Some(commit);
        }
    }

    /// Keep a pane's folder as it is now; `turn` says which end of a turn it is, so the files the
    /// turn changed can be counted. Tests only note it: they'd write refs into whatever repo they
    /// run from.
    fn snapshot_pane(&mut self, why: String, dir: std::path::PathBuf, turn: Option<TurnSnapshot>) {
        if !self.cfg.snapshots.enabled {
            return;
        }
        #[cfg(test)]
        {
            let _ = dir;
            self.pane_snapshots.push(why);
            self.turn_snapshots.extend(turn);
        }
        #[cfg(not(test))]
        self.snapshot_off_loop(why, dir, turn);
    }

    /// How many files a turn of `term` changed, now that its end snapshot is counted: it goes on the
    /// event that ended the turn, the newest finish or idle in its timeline.
    pub(super) fn turn_files_counted(&mut self, term: TermId, files: u32) {
        let Some(t) = self.terms.get_mut(&term) else { return };
        let ended = t.timeline.iter_mut().rev().find(|e| matches!(e.kind, TurnKind::Done | TurnKind::Idle));
        if let Some(event) = ended
            && event.files.is_none()
        {
            event.files = Some(files);
            self.dirty = true;
        }
    }

    /// Keep `dir`'s files as they are, off the loop. Outside git nothing is kept, and a
    /// snapshot that fails is a notice: neither holds the turn up. When the files equal the
    /// newest snapshot's, that one stands, so a turn's end and the next one's start, taken
    /// together, may be kept under either label.
    #[cfg(not(test))]
    fn snapshot_off_loop(&self, why: String, dir: std::path::PathBuf, turn: Option<TurnSnapshot>) {
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let kept = match crate::snapshot::take(&dir, &why) {
                Ok(Some(kept)) => kept,
                Ok(None) => return,
                Err(e) => {
                    let _ = tx.blocking_send(Ev::HookRan(format!("couldn't snapshot {}: {e}", dir.display())));
                    return;
                }
            };
            match turn {
                Some(TurnSnapshot::Began(term)) => {
                    let _ = tx.blocking_send(Ev::TurnBase { term, commit: kept.commit });
                }
                Some(TurnSnapshot::Ended(term, base)) => match crate::snapshot::files_between_commits(&dir, &base, &kept.commit) {
                    Ok(files) => {
                        let _ = tx.blocking_send(Ev::TurnFiles { term, files });
                    }
                    // Only the count is missing: the turn's snapshots are kept all the same.
                    Err(e) => tracing::warn!("couldn't count the files pane {term}'s turn changed: {e}"),
                },
                None => {}
            }
        });
    }


    pub(super) fn set_status(&mut self, term: TermId, new: Status, why: &str) {
        let Some(t) = self.terms.get_mut(&term) else {
            return;
        };
        // No agent runs in a pane whose start is held: the hold alone says what it is, and
        // nothing else read off its shell may (ADR 0003).
        if t.waiting.is_some() {
            return;
        }
        if let Some(seen) = why.strip_prefix("screen: ") {
            let now = term::unix_now();
            if t.last_screen
                .as_ref()
                .is_none_or(|(text, at)| text != seen || *at != now)
            {
                t.last_screen = Some((seen.to_string(), now));
                self.dirty = true;
            }
        }
        if new == Status::Working {
            t.awaiting_background = false;
        }
        if t.status == new {
            return;
        }
        let guessed_blink = new == Status::Done
            && why.starts_with("screen: ")
            && t.status == Status::Working
            && term::unix_now().saturating_sub(t.status_since) < SCREEN_FINISH_MIN_TURN_SECS;
        let turn = (t.status == Status::Working && t.agent.is_some()).then(|| {
            (
                t.agent.clone().unwrap_or_default(),
                t.place(),
                term::unix_now().saturating_sub(t.status_since),
                usage::session_key(t, self.usage_store.boot),
            )
        });
        // A turn is starting: the files as they are now are what it can be taken back to.
        let before_turn = (new == Status::Working)
            .then(|| t.agent.clone().map(|a| (a, t.cwd.clone())))
            .flatten();
        t.blocked_at = (new == Status::Blocked).then(Instant::now);
        // Only the latest reason is kept on the pane: the log is how a wrong alert is traced.
        t.write_status(new, why);
        if new == Status::Working {
            t.exit = None;
        }
        if new == Status::Working {
            t.turn_end_handled = false;
            t.after_snapshot_due = true;
        }
        // A title blink is not a turn end the history should show.
        if guessed_blink {
            t.after_snapshot_due = false;
        }
        self.dirty = true;
        let left_working = turn.is_some() && matches!(new, Status::Done | Status::Idle);
        let cancelled = left_working && why == CANCELLED_WHY;
        let turn_over = left_working && !cancelled && !t.awaiting_background;
        if new == Status::Blocked {
            self.needs_you(term);
        }
        if let Some((agent, place, secs, session)) = turn {
            self.note_turn(agent, place, secs, session);
        }
        if turn_over {
            self.turn_ended(term);
        }
        if cancelled {
            self.snapshot_after_turn(term);
        }
        if let Some((agent, dir)) = before_turn {
            self.snapshot_pane(format!("before {agent}'s turn"), dir, Some(TurnSnapshot::Began(term)));
        }
        // Whatever it was about to say is out of date now.
        if let Some(t) = self.terms.get_mut(&term) {
            // A finish the agent carried straight on from was never one: the finish that
            // stands is the first to count. One you looked at was heard, so it stays said.
            if t.alert_due.take().is_some_and(|(s, _)| s == Status::Done)
                && new == Status::Working
            {
                t.finish_said = None;
            }
            match new {
                // Its turn ended, or it stopped to ask: an agent whose hooks told us what it
                // said needs nothing more; for one that did not, its screen is all there is.
                Status::Done | Status::Blocked => {
                    t.last_lines = if t.said.trim().is_empty() {
                        t.screen_last_lines()
                    } else {
                        String::new()
                    };
                }
                // A turn under way has not said anything yet.
                Status::Working => t.last_lines.clear(),
                _ => {}
            }
            // A turn has started: the next queued follow-up waits for this one to end.
            if new == Status::Working {
                t.queue_sent = None;
                // The finish of something you asked for since is news again. An agent that
                // picked itself back up (a helper or a background job reported in) is still on
                // the same work, and a question asked again soon is not news either.
                if t.alerted.is_some_and(|(s, at)| s == Status::Done && t.last_input > at) {
                    t.alerted = None;
                }
            }
        }
        // A finish waits for its check: `check_settled` says it once the result is in.
        let held = new == Status::Done && self.terms.get(&term).is_some_and(Term::check_running);
        let restored = why == RESTORED_DONE_WHY;
        if matches!(new, Status::Blocked | Status::Done) && !held && !guessed_blink && !restored {
            self.announce(term, new);
        }
    }

    /// Tell one window that `term` needs attention: the one a person used last, else the newest
    /// that can hear it. Every window hearing it would make each play its own sound.
    pub(super) fn tell_attention(&self, term: TermId, status: Status) {
        let hears = |c: &Client| {
            c.attach && !c.rejected
        };
        let used = self
            .last_used
            .filter(|id| self.clients.get(id).is_some_and(hears));
        let newest = || {
            self.clients
                .iter()
                .filter(|(_, c)| hears(c))
                .map(|(id, _)| *id)
                .max()
        };
        if let Some(id) = used.or_else(newest) {
            self.send(id, ServerMsg::Attention { term, status });
        }
    }

    /// Tell a window `term` needs attention, and queue the desktop alert for it.
    pub(super) fn announce(&mut self, term: TermId, status: Status) {
        // A spare is shown nowhere, so nobody could find what the alert is about.
        if self.terms.get(&term).is_some_and(|t| t.spare) {
            return;
        }
        if status == Status::Done && self.terms.get(&term).is_some_and(|t| t.awaiting_background) {
            return;
        }
        // A finish is said once for what you asked. An agent that stops, picks itself back up
        // (a helper or a background job reported in) and stops again has nothing new to say
        // until something is typed into its pane, or long enough has passed to be news.
        if status == Status::Done
            && let Some(t) = self.terms.get_mut(&term)
        {
            let now = std::time::Instant::now();
            let said_already = t.finish_said.is_some_and(|at| {
                t.last_input <= at
                    && now.saturating_duration_since(at) < crate::alert::SAME_AGAIN_AFTER
            });
            if said_already {
                tracing::info!(
                    "pane {term}: finished again with nothing asked since: not said twice"
                );
                return;
            }
            t.finish_said = Some(now);
        }
        // Every sound a window plays starts here or in `check_settled`: log it, so a sound
        // nobody expected can be traced.
        tracing::info!("pane {term}: windows told {status:?} (they may play its sound)");
        self.tell_attention(term, status);
        if (status != Status::Done || !self.is_helper(term))
            && let Some(t) = self.terms.get_mut(&term)
            && let Some(delay) = crate::alert::settle_delay(status)
        {
            t.alert_due = Some((status, std::time::Instant::now() + delay));
        }
    }

    /// Whether another session's agent started this one (and is still there to hear of it).
    pub(super) fn is_helper(&self, term: TermId) -> bool {
        self.terms
            .get(&term)
            .and_then(|t| t.started_by)
            .is_some_and(|by| self.terms.contains_key(&by))
    }

    /// Pending alerts only ring while the matching attention status is still current.
    pub(super) fn settled_alerts(&mut self) {
        let now = std::time::Instant::now();
        let due: Vec<_> = self
            .terms
            .values()
            .filter(|t| !t.check_running())
            .filter_map(|t| {
                t.alert_due
                    .filter(|(_, at)| *at <= now)
                    .map(|(status, _)| (t.id, status))
            })
            .collect();
        for (term, status) in due {
            let still = self.terms.get_mut(&term).is_some_and(|t| {
                t.alert_due.take().is_some()
                    && (t.status == status
                        || (status == Status::Blocked && !t.helpers.asked.is_empty()))
            });
            if still {
                self.alert(
                    term,
                    status,
                    if status == Status::Blocked {
                        "needs you"
                    } else {
                        "finished"
                    },
                );
            }
        }
    }

    /// No window open: the server shows a desktop notification; needs-you also gets a sound.
    pub(super) fn alert(&mut self, term: TermId, status: Status, what: &str) {
        // A session being closed has nothing to tell anyone.
        if self.terms.get(&term).is_some_and(|t| t.closing.is_some()) {
            return;
        }
        let now = std::time::Instant::now();
        let last_any = self
            .terms
            .values()
            .filter_map(|t| {
                t.alerted
                    .filter(|(previous, _)| {
                        crate::alert::Kind::for_status(*previous)
                            == crate::alert::Kind::for_status(status)
                    })
                    .map(|(_, at)| at)
            })
            .max();
        if !self.has_viewer()
            && let Some(t) = self.terms.get_mut(&term)
            && crate::alert::should_alert(
                &status,
                t.alerted.as_ref().map(|(s, at)| (s, *at)),
                last_any,
                now,
            )
        {
            t.alerted = Some((status, now));
            let agent = t.agent.clone().unwrap_or_else(|| "an agent".into());
            let place = t.alert_place();
            let summary = t.summary.trim();
            let body = if summary.is_empty() {
                place
            } else {
                format!("{place} · {summary}")
            };
            tracing::info!("pane {term}: no window open, desktop alert: {agent} {what}");
            if let Some(kind) = crate::alert::Kind::for_status(status) {
                crate::alert::ring(&self.cfg.notify, kind);
            }
            crate::alert::notify_soon(
                &format!("{agent} {what}"),
                &body,
                Some(crate::reveal::link(term)),
            );
        }
    }

    /// Phone alerts for agents that have waited `phone_after` with nobody answering (or,
    /// when asked for, finished with nobody looking). Each status at most once.
    pub(super) fn phone_alerts(&mut self) {
        let n = &self.cfg.notify;
        if n.phone_topic.trim().is_empty() {
            return;
        }
        let now = term::unix_now();
        for t in self.terms.values_mut().filter(|t| t.closing.is_none() && !t.spare) {
            let Some(agent) = t.agent.clone() else {
                continue;
            };
            let wanted = t.status == Status::Blocked
                || (t.status == Status::Done
                    && n.phone_done
                    && !t.check_holds_done()
                    && !t.awaiting_background);
            if !wanted
                || t.phoned == t.status_since
                || now.saturating_sub(t.status_since) < n.phone_after
            {
                continue;
            }
            t.phoned = t.status_since;
            let place = t.alert_place();
            let (title, body) = crate::alert::phone_message(
                &agent,
                &place,
                t.status == Status::Blocked,
                &t.summary,
                n.phone_text,
            );
            let cfg = n.clone();
            std::thread::spawn(move || {
                if let Err(e) = crate::alert::phone(&cfg, &title, &body) {
                    tracing::warn!("phone alert didn't go: {e}");
                }
            });
        }
    }

    pub(super) fn update_statuses(&mut self) {
        // Nothing below is typed into a pane whose start is held: only a shell runs there,
        // which would run a message meant for its agent. What waits for it goes in once it starts.
        // A follow-up queued for an agent goes in when its turn is over: never into a question
        // it's asking, and one at a time (the next waits for the turn this one starts).
        for t in self.terms.values_mut().filter(|t| t.waiting.is_none()) {
            // Helpers running in the background keep the agent working, but its own turn is over
            // and it is at its prompt: a message waiting for it goes in, as one typed there would.
            let at_prompt = matches!(t.status, Status::Idle | Status::Done)
                || (t.status == Status::Working && t.own_turn_over && helpers_running(t));
            // An agent the process scan just missed may have exited (Codex says nothing when it
            // quits): the pane at rest could be its shell, which would run the message.
            let turn_over = at_prompt && t.agent.is_some() && t.agent_missed == 0 && !t.asleep;
            let last_taken = t
                .queue_sent
                .is_none_or(|at| at.elapsed() > QUEUED_TURN_STARTS_WITHIN);
            if turn_over
                && last_taken
                && t.pending_input.is_none()
                && let Some(next) = t.queue.pop_front()
            {
                let typed = queued_as_typed(&next, t.parser.screen().bracketed_paste());
                t.pending_input = Some((format!("{typed}\r").into_bytes(), Instant::now()));
                t.queue_sent = Some(Instant::now());
                self.dirty = true;
            }
        }
        for t in self.terms.values_mut().filter(|t| t.waiting.is_none()) {
            let agent_here = t.agent.is_some() && !t.asleep;
            let at_rest = matches!(t.status, Status::Idle | Status::Done);
            if t.pending_input.is_none()
                && let Some(held) = t.held_message.as_mut()
                && held.is_due(agent_here, at_rest, t.hooked, Instant::now())
                && let Some(held) = t.held_message.take()
            {
                let typed = queued_as_typed(&held.text, t.parser.screen().bracketed_paste());
                t.pending_input = Some((format!("{typed}\r").into_bytes(), Instant::now()));
                t.queue_sent = Some(Instant::now());
            }
        }
        // Messages typed to a sleeping agent: deliver once it's ready (its hooks say idle) or
        // after a few seconds.
        for t in self.terms.values_mut().filter(|t| t.waiting.is_none()) {
            let ready = matches!(t.status, Status::Idle | Status::Done) && t.hooked;
            // Nothing waiting goes into a question the agent asks, deadline or not: a message's
            // Enter, a beat after its text, would pick the menu's first answer (often "Yes") for a
            // helper that asked in between. It goes once the question is answered.
            let asking = t.status == Status::Blocked;
            if let Some((data, by)) = t.pending_input.take() {
                if !asking && (ready || Instant::now() >= by) {
                    // Text, then Enter a beat later, so it lands as a message, not a paste.
                    if data.len() > 1 && data.ends_with(b"\r") {
                        t.input(&data[..data.len() - 1]);
                        t.enter_after_command = data.starts_with(b"/");
                        t.pending_input = Some((b"\r".to_vec(), Instant::now()));
                    } else {
                        t.input(&data);
                        // The Enter of a message typed for the agent: checked on below. Not a
                        // command's: it may have opened a menu, which a second Enter would answer.
                        if data == b"\r" && !std::mem::take(&mut t.enter_after_command) {
                            t.enter_sent = Some(t.last_input);
                        }
                    }
                } else {
                    t.pending_input = Some((data, by));
                }
            }
        }
        // A message whose Enter the agent read as a new line is still in its box: Enter once more.
        for t in self.terms.values_mut() {
            let at_rest = matches!(t.status, Status::Idle | Status::Done);
            if t.enter_again_due(at_rest, Instant::now()) {
                tracing::info!("pane {}: the agent reported no prompt after Enter; pressing it again", t.id);
                t.enter_sent = None;
                t.input(b"\r");
            } else if t.enter_sent.is_some_and(|sent| sent.elapsed() >= term::ENTER_AGAIN_AFTER) {
                t.enter_sent = None;
            }
        }
        let window = Duration::from_millis(self.cfg.detection.working_window_ms);
        let grace = Duration::from_millis(self.cfg.detection.echo_grace_ms);
        let rows = self.cfg.detection.pattern_rows;
        let mut changes = Vec::new();
        let mut still_working = Vec::new();
        let mut screen_blocks = Vec::new();
        // However a helper came to be recorded as stopped, it is no longer counted as running below,
        // and a finish held for the last of them is said now, as its own stop report would have.
        let mut released = Vec::new();
        for t in self.terms.values_mut() {
            if t.drop_settled_subagents() {
                self.dirty = true;
                if t.subagents.is_empty() && !helpers_running(t) && t.done_held.take().is_some() {
                    released.push(t.id);
                }
            }
        }
        for id in released {
            self.set_status(id, Status::Done, "its last helper was recorded as stopped");
        }
        for t in self.terms.values() {
            let Some(name) = &t.agent else { continue };
            let def = self.agents.iter().find(|a| &a.name == name);
            let screen = t.tail_text(t.rows);
            let signal = if def.is_some_and(|d| d.builtin_screen) {
                maitty_agent_detection::detect(
                    name,
                    maitty_agent_detection::DetectionInput {
                        screen: &screen,
                        osc_title: t.live_title(Instant::now()),
                        osc_progress: &t.parser.callbacks().progress,
                    },
                )
            } else {
                maitty_agent_detection::Signal::default()
            };
            if signal.skip {
                continue;
            }
            let by_hooks = FULL_LIFECYCLE_HOOKS.contains(&name.as_str()) || t.lifecycle_hooks;
            if t.hooked && !by_hooks {
                if signal.visible_blocker
                    && signal.status == Some(Status::Blocked)
                    && t.last_output >= t.last_turn_end
                {
                    screen_blocks.push((t.id, t.status));
                    changes.push((t.id, Status::Blocked, VISIBLE_BLOCKER_WHY.into()));
                    continue;
                }
                if t.status == Status::Blocked && t.status_why == VISIBLE_BLOCKER_WHY {
                    changes.push((
                        t.id,
                        t.screen_blocked_from.unwrap_or(Status::Idle),
                        "screen: live dialog dismissed".into(),
                    ));
                    continue;
                }
            }
            if name == "codex"
                && !t.lifecycle_hooks
                && CODEX_QUEUED_QUESTION.is_match(&t.tail_text(rows))
            {
                changes.push((t.id, Status::Blocked, CODEX_QUESTION_WHY.into()));
                continue;
            }
            if name == "codex" && t.status == Status::Blocked && t.status_why == CODEX_QUESTION_WHY
            {
                let working = self
                    .agents
                    .iter()
                    .find(|a| &a.name == name)
                    .is_some_and(|d| d.working.iter().any(|r| r.is_match(&t.tail_text(rows))));
                changes.push((
                    t.id,
                    if working {
                        Status::Working
                    } else {
                        Status::Done
                    },
                    "screen: queued question answered".into(),
                ));
                continue;
            }
            // A missed lifecycle hook must not leave a completed turn or its children
            // visibly working when the agent's own screen explicitly shows its idle prompt.
            let has_active_children = !t.subagents.is_empty()
                || t.subagent_activity
                    .iter()
                    .any(|activity| activity.state.active());
            // Claude's input box shows all turn long, and its title says idle while its
            // turn-end hooks still run and between a turn's steps: the screen must also have
            // gone still, or this would finish (and ring) ahead of the hook, or over and over
            // through the turn of an agent with no hooks. An agent whose turn end is held
            // while a helper it reported still runs shows the same idle prompt, so the prompt
            // proves nothing until that helper stops or goes quiet for good.
            let held_on_helpers = t.done_held.is_some() && helpers_running(t);
            if signal.status == Some(Status::Idle)
                && signal.visible_idle
                && (t.status == Status::Working || has_active_children)
                && !held_on_helpers
                && t.last_output.elapsed() >= SCREEN_DONE_QUIET
            {
                let turn_seen = [t.turn_seen_at, t.last_working_hook]
                    .into_iter()
                    .flatten()
                    .any(|at| at >= t.last_turn_end);
                let (status, why) = match t.status {
                    // Only its title said it worked, and nothing started a turn: it was starting up.
                    Status::Working if title_only(&t.status_why) && !turn_seen => {
                        (Status::Idle, SCREEN_STARTED_IDLE_WHY)
                    }
                    Status::Working => (Status::Done, SCREEN_IDLE_RECOVERY_WHY),
                    other => (other, SCREEN_IDLE_RECOVERY_WHY),
                };
                changes.push((t.id, status, why.into()));
                continue;
            }
            // Any trusted adapter may report child agents without using lifecycle
            // hooks (Codex is discovered from its local session files). Keep the
            // parent visibly working while a recently observed child is active.
            if matches!(t.status, Status::Idle | Status::Done) && helpers_running(t) {
                still_working.push(t.id);
                continue;
            }
            if t.hooked {
                if t.status == Status::Working
                    && let Some(pattern) = self
                        .agents
                        .iter()
                        .find(|a| &a.name == name)
                        .and_then(|d| d.working.iter().find(|r| r.is_match(&t.tail_text(rows))))
                {
                    changes.push((t.id, t.status, format!("screen: matched `{pattern}`")));
                }
                // Subagents went quiet for good (one died without reporting): don't hold "done"
                // forever.
                if t.done_held
                    .is_some_and(|h| h.elapsed() > SUBAGENTS_QUIET_AT_MOST)
                    && t.subagent_seen
                        .is_none_or(|s| s.elapsed() > SUBAGENTS_QUIET_AT_MOST)
                {
                    changes.push((
                        t.id,
                        Status::Done,
                        "subagents went quiet".to_string(),
                    ));
                }
                // A question dismissed with Esc sends no hook at all. Once you've typed since
                // it was asked, the pane has gone quiet, and no question shows on screen, it's
                // over.
                if t.status == Status::Blocked
                    && !NATIVE_PROMPT_LIFECYCLE.contains(&name.as_str())
                    && t.blocked_at.is_some_and(|b| t.last_input > b)
                    && t.last_input.elapsed() > QUESTION_GONE_AFTER
                    && t.last_output.elapsed() > QUESTION_GONE_AFTER
                {
                    let text = t.tail_text(rows);
                    let asking = self
                        .agents
                        .iter()
                        .find(|a| &a.name == name)
                        .is_some_and(|d| d.blocked.iter().any(|r| r.is_match(&text)));
                    if !asking {
                        changes.push((
                            t.id,
                            Status::Idle,
                            "screen: you typed and the question went away".to_string(),
                        ));
                    }
                }
                // A permission ask that auto mode (or the agent) settled by itself also sends
                // no hook: a while on, with no question on screen at all, it's over. Not one
                // Claude's PermissionRequest hook reported for its own turn: that hook comes as
                // Claude shows its dialog, and a later hook (or your keys) says when it is
                // answered, so a dialog Claude rewords is not taken for one that went away. A
                // helper's ask can be settled where no hook reports it, so that one still can.
                let own_dialog = name == "claude"
                    && t.status_why == CLAUDE_DIALOG_WHY
                    && t.blocked_by_helper.is_none();
                if t.status == Status::Blocked
                    && !NATIVE_PROMPT_LIFECYCLE.contains(&name.as_str())
                    && !own_dialog
                    && t.blocked_at
                        .is_some_and(|b| b.elapsed() > UNASKED_QUESTION_GONE_AFTER)
                    && !self.questions.iter().any(|(q, ..)| q.term == t.id)
                {
                    let text = t.tail_text(rows);
                    let asking = CHOICES.is_match(&text)
                        || self
                            .agents
                            .iter()
                            .find(|a| &a.name == name)
                            .is_some_and(|d| d.blocked.iter().any(|r| r.is_match(&text)));
                    if !asking {
                        // A question asked mid-turn, or by a helper, settles into the work going on.
                        let still_going = t.hooked && (!t.own_turn_over || helpers_running(t));
                        changes.push((
                            t.id,
                            if still_going { Status::Working } else { Status::Done },
                            "screen: the question settled itself".to_string(),
                        ));
                    }
                }
                // The progress indicator went away and no turn-end came: cancelled (Esc).
                // A progress bar that is off while helpers run is the agent waiting on them.
                if t.status == Status::Working
                    && t.done_held.is_none()
                    && !helpers_running(t)
                    && t.progress_off
                        .is_some_and(|p| p.elapsed() > CANCELLED_AFTER)
                {
                    changes.push((t.id, Status::Idle, CANCELLED_WHY.to_string()));
                }
                // Agents whose hooks only say a turn ended (Codex's notify): the start of the
                // next turn shows on screen only.
                if HOOKS_END_ONLY.contains(&name.as_str())
                    && !t.lifecycle_hooks
                    && matches!(t.status, Status::Idle | Status::Done)
                    // Typed since it finished: not the last turn's line still on screen.
                    && let Some(d) = self.agents.iter().find(|a| &a.name == name)
                    && let Some(r) = d.working.iter().find(|r| r.is_match(&t.tail_text(rows)))
                    && (t.last_input > t.last_turn_end || (t.last_output > t.last_turn_end
                        && t.ended_activity.as_deref() != r.find(&t.tail_text(rows)).map(|m| m.as_str())))
                {
                    changes.push((
                        t.id,
                        Status::Working,
                        format!("screen: matched `{}`", r.as_str()),
                    ));
                }
                continue;
            }
            let text = t.tail_text(rows);
            let blocked = def.and_then(|d| d.blocked.iter().find(|r| r.is_match(&text)));
            let working: Option<String> = match def {
                Some(d) if !d.working.is_empty() => d
                    .working
                    .iter()
                    .find(|r| r.is_match(&text))
                    .map(|r| format!("screen: matched `{}`", r.as_str())),
                _ => (t.last_output.elapsed() < window
                    && t.last_output.saturating_duration_since(t.last_input) > grace)
                    .then(|| "screen: it's printing".to_string()),
            };
            // Its working line can leave the rows looked at while it still runs (a long block
            // printed under it): working until the screen has also gone still, so it doesn't
            // flip to done (and alert) and back on every check.
            let still_going =
                t.status == Status::Working && t.last_output.elapsed() < SCREEN_DONE_QUIET;
            let (new, why) = if let Some(status) = signal.status {
                // An idle prompt on screen is not the end by itself (Claude's shows all turn
                // long): the screen must have gone still too.
                let status = if status == Status::Idle && still_going {
                    Status::Working
                } else if status == Status::Idle
                    && matches!(t.status, Status::Working | Status::Done)
                {
                    Status::Done
                } else {
                    status
                };
                (status, format!("screen: {} rule `{}`", name, signal.rule))
            } else if let Some(r) = blocked {
                (Status::Blocked, format!("screen: matched `{}`", r.as_str()))
            } else if let Some(why) = working {
                (Status::Working, why)
            } else if still_going {
                (Status::Working, "screen: still printing".to_string())
            } else if matches!(t.status, Status::Working | Status::Done) {
                (Status::Done, "screen: went quiet after working".to_string())
            } else {
                (Status::Idle, "screen: quiet".to_string())
            };
            changes.push((t.id, new, why));
        }
        for id in still_working {
            if let Some(t) = self.terms.get_mut(&id) {
                t.done_held = Some(Instant::now());
            }
            self.set_status(
                id,
                Status::Working,
                "one of its own agents is still running",
            );
        }
        for (id, before) in screen_blocks {
            if let Some(t) = self.terms.get_mut(&id)
                && before != Status::Blocked
            {
                t.screen_blocked_from = Some(before);
            }
        }
        for (id, s, why) in changes {
            if why == SCREEN_IDLE_RECOVERY_WHY
                && let Some(t) = self.terms.get_mut(&id)
            {
                t.subagents.clear();
                t.subagent_seen = None;
                // A hold that ends here is the end of the work: no wake-up turn will say it.
                if t.done_held.take().is_some() {
                    t.awaiting_background = false;
                }
                self.dirty = true;
                let now = term::unix_now();
                for activity in &mut t.subagent_activity {
                    if activity.state.active() {
                        activity.state = SubagentState::ConnectionLost;
                        activity.updated_at = now;
                        activity.latest_activity = Some(
                            "Agent screen returned to its idle prompt before child completion was reported"
                                .into(),
                        );
                        self.dirty = true;
                    }
                }
            }
            if why == "subagents went quiet"
                && let Some(t) = self.terms.get_mut(&id)
            {
                t.awaiting_background = false;
                let now = term::unix_now();
                for activity in &mut t.subagent_activity {
                    if activity.state.active() {
                        activity.state = SubagentState::ConnectionLost;
                        activity.updated_at = now;
                        activity.latest_activity = Some(
                            "Runtime stopped reporting child activity; completion unconfirmed"
                                .into(),
                        );
                        self.dirty = true;
                    }
                }
            }
            if s != Status::Working
                && let Some(t) = self.terms.get_mut(&id)
                && t.status != s
            {
                if t.done_held.take().is_some() {
                    t.subagents.clear();
                }
                t.progress_off = None;
            }
            self.set_status(id, s, &why);
        }
        for (id, t) in &mut self.terms {
            // A helper waiting for a slot is silent because nothing runs in it, not because it hangs.
            let quiet = quiet_since(t, term::unix_now()).filter(|_| t.waiting.is_none());
            if quiet.is_some() != t.quiet_since.is_some() {
                t.quiet_since = quiet;
                self.dirty = true;
            }
            let repeats = repeat_count(t);
            if repeats != t.repeats {
                // The pane and the count only, never what the calls were.
                tracing::info!(
                    "pane {id} ({}): repeating {}",
                    t.agent.as_deref().unwrap_or("agent"),
                    repeats.map_or_else(|| "cleared".to_string(), |n| format!("{n}x"))
                );
                t.repeats = repeats;
                self.dirty = true;
            }
        }
    }
}

/// A working agent this long with no output and no hook report may be stuck. A live one
/// redraws its timer every second, so ten silent minutes is far past any slow step.
pub(super) const QUIET_AFTER: Duration = Duration::from_secs(10 * 60);

/// A queued follow-up as it is typed: several lines go in as one bracketed paste (a newline
/// typed bare would send the first line alone), else joined into one line.
pub(super) fn queued_as_typed(text: &str, bracketed: bool) -> String {
    if text.contains('\n') && bracketed {
        format!(
            "\x1b[200~{}\x1b[201~",
            text.replace("\r\n", "\n").replace('\n', "\r")
        )
    } else {
        text.replace(['\r', '\n'], " ")
    }
}

/// How many calls a working agent's repeat has reached. Only a working agent has a turn's
/// calls: leaving work, or the agent going, forgets them.
fn repeat_count(t: &mut term::Term) -> Option<u32> {
    if t.status != Status::Working || t.agent.is_none() {
        t.call_run.clear();
        return None;
    }
    t.call_run.repeats()
}

/// Whether a helper the agent reported is counted as running and was heard from within
/// `SUBAGENTS_QUIET_AT_MOST`.
fn helpers_running(t: &term::Term) -> bool {
    !t.subagents.is_empty()
        && t.subagent_seen
            .is_some_and(|s| s.elapsed() <= SUBAGENTS_QUIET_AT_MOST)
}

/// When a working agent went silent, if it has been silent past `QUIET_AFTER`. Never while
/// helpers it reported are running (it is waiting on them) or while it asks for helpers.
fn quiet_since(t: &term::Term, now: u64) -> Option<u64> {
    if t.status != Status::Working
        || t.agent.is_none()
        || helpers_running(t)
        || !t.helpers.asked.is_empty()
    {
        return None;
    }
    let silent = t.last_hook_at.map_or(t.last_output.elapsed(), |h| {
        h.elapsed().min(t.last_output.elapsed())
    });
    (silent >= QUIET_AFTER).then(|| now.saturating_sub(silent.as_secs()))
}
