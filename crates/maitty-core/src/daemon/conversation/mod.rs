mod agent_stderr;
pub(super) mod allowed;
mod branch_start;
pub(super) mod checks;
mod codex_helpers;
mod claude;
pub(super) mod commands;
pub(super) mod continue_turn;
mod daemon;
mod dialect_runtime;
pub(super) mod follow;
pub(super) mod fork;
pub(in crate::daemon) mod follow_transcript;
pub(super) mod helper_record;
pub(super) mod history;
mod history_provider;
pub(super) mod news;
pub(super) mod history_storage;
mod process;
pub(super) mod saved;
mod settle;
pub(super) mod side;
mod runtime;
pub(super) mod transport;

/// `text` with token- and key-shaped strings masked, for text that leaves the daemon outside a
/// conversation's history (a permission prompt's subject).
pub(in crate::daemon) fn mask_secrets(text: &str) -> String {
    redact::redact_text(text).into_owned()
}

use maitty_provider::{redact, tool_input};
pub(in crate::daemon) use runtime::Owner;
use runtime::Payload;
pub(super) use runtime::{Event, Registry};
#[cfg(test)]
pub(super) use transport::Launch;

#[derive(Default)]
pub(super) struct State {
    pub(super) status: crate::protocol::Status,
    /// Sub agents the agent runs in the background, as its runtime reports them: while they run,
    /// a turn that ends well leaves the chat working.
    pub(super) agents_running: bool,
    /// The chat is working only for those sub agents: the agent's own turn is over and it takes a
    /// message. Any other status change clears it.
    pub(super) own_turn_over: bool,
    pub(super) checks: crate::daemon::check::Checks,
    pub(super) completed_turns: std::collections::BTreeSet<String>,
    /// A problem that outlives turns, such as a history that cannot be read or a request left
    /// unanswered: only what fixes it clears it.
    pub(super) error: Option<String>,
    /// Why the latest turn failed or was cut short, or what its provider reported going wrong in
    /// it. Kept apart from `error` so the next turn that starts, or ends well, clears it without
    /// hiding a problem that outlives turns.
    pub(super) turn_error: Option<String>,
    /// The latest turn failed because nobody is signed in to the agent. Goes with `turn_error`.
    pub(super) signed_out: bool,
    pub(super) blocked: bool,
    pub(super) history_ready: bool,
    pub(super) history_revision: u64,
    pub(super) started_by: Option<crate::protocol::TermId>,
    pub(super) started_at: Option<std::time::Instant>,
    pub(super) approvals: std::collections::BTreeMap<
        crate::conversation::ProviderRequestId,
        crate::conversation::ApprovalRequest,
    >,
    /// The hash of each command request's text exactly as the provider sent it, by request: what a
    /// remembered approval holds to (the text shown has secrets hidden). Never sent to a client.
    pub(super) command_hashes:
        std::collections::BTreeMap<crate::conversation::ProviderRequestId, String>,
    pub(super) file_change_previews:
        std::collections::BTreeMap<(String, String), Vec<crate::conversation::FileChangePreview>>,
    pub(super) unsupported_requests:
        std::collections::BTreeMap<crate::conversation::ProviderRequestId, String>,
    pub(super) cancelling: Option<String>,
    /// The turn the conversation's own runtime reported started and not yet ended. A turn an agent
    /// starts by itself has no receipt, so this is the only thing that names it.
    pub(super) active_turn: Option<String>,
    /// The message being handed to the agent, until the agent has it: what goes back to the queue
    /// when it turns out it never left.
    pub(super) delivering: Option<commands::QueuedSend>,
    /// The requests in `approvals` a helper of this conversation made, in a turn of its own.
    pub(super) helper_requests: std::collections::BTreeSet<crate::conversation::ProviderRequestId>,
    /// Permissions a person changed since the agent last started a turn: handed to it with the
    /// next message, then cleared.
    pub(super) new_permissions: Option<crate::conversation::Permissions>,
    /// Approvals a person already answered, oldest first and capped, so a viewer that restarts
    /// can still show what was decided. Held in memory only: they follow the daemon's life.
    pub(super) answered_approvals: std::collections::VecDeque<crate::conversation::AnsweredApproval>,
    /// The helpers the provider reported starting, at `helpers_generation` (ADR 0010). Display
    /// only: they never set `status`.
    pub(super) helpers: Vec<crate::protocol::SubagentActivity>,
    pub(super) helpers_generation: u64,
    /// Whether this chat's agent may start helper sessions, and what it waits on the person for
    /// (ADR 0016). Not the provider's own `helpers` above.
    pub(in crate::daemon) helper_consent: crate::daemon::helpers::HelperState,
}

/// How many answered approvals a conversation keeps; the oldest are dropped first.
const MAX_ANSWERED_APPROVALS: usize = 64;

impl State {
    /// The one place a chat's status changes: each change is logged with its reason, so a wrong
    /// status or alert can be traced (the pane's is `Term::write_status`). A test in
    /// `status_writers` keeps every other write out.
    pub(super) fn set_status(
        &mut self,
        id: crate::conversation::ConversationId,
        new: crate::protocol::Status,
        why: &str,
    ) {
        if self.status != new {
            tracing::info!("chat {}: {:?} -> {new:?}: {why}", id.0, self.status);
        }
        self.status = new;
        self.own_turn_over = false;
    }

    /// Keeps the chat working for its background sub agents once its own turn is over.
    pub(super) fn hold_for_agents(&mut self, id: crate::conversation::ConversationId) {
        self.set_status(id, crate::protocol::Status::Working, "its sub agents are still running");
        self.own_turn_over = true;
    }

    /// The agent is in a turn of its own, or a message is on its way to it: a new one waits.
    pub(super) fn turn_open(&self) -> bool {
        self.status == crate::protocol::Status::Working && !self.own_turn_over
    }

    /// Takes in whether background sub agents run. A turn in progress decides the status itself.
    pub(super) fn set_agents_running(&mut self, id: crate::conversation::ConversationId, running: bool) {
        use crate::protocol::Status;
        self.agents_running = running;
        if running && self.status == Status::Done && self.active_turn.is_none() {
            self.hold_for_agents(id);
        } else if !running && self.own_turn_over {
            self.set_status(id, Status::Done, "its sub agents ended");
        }
    }

    /// Remembers that `request` was answered with `decision`.
    pub(super) fn record_answer(
        &mut self,
        request: crate::conversation::ApprovalRequest,
        decision: crate::conversation::ApprovalDecision,
    ) {
        let answered_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok());
        if self.answered_approvals.len() >= MAX_ANSWERED_APPROVALS {
            self.answered_approvals.pop_front();
        }
        self.answered_approvals.push_back(crate::conversation::AnsweredApproval {
            request,
            decision,
            answered_at_ms,
        });
    }

    /// Takes a request off the conversation: it was answered, taken back, or its turn is over.
    pub(super) fn drop_request(&mut self, request: &crate::conversation::ProviderRequestId) {
        self.approvals.remove(request);
        self.command_hashes.remove(request);
        self.helper_requests.remove(request);
        if let Some(message) = self.unsupported_requests.remove(request)
            && self.error.as_ref() == Some(&message)
        {
            self.error = None;
        }
        self.blocked = !self.approvals.is_empty() || !self.unsupported_requests.is_empty();
    }

    /// Takes off what was asked in `turn`, which is over, so nobody waits for an answer to it.
    pub(super) fn drop_requests_of(&mut self, turn: &str) {
        let gone: Vec<_> = self
            .approvals
            .iter()
            .filter(|(_, request)| request.turn_id.as_deref() == Some(turn))
            .map(|(id, _)| id.clone())
            .collect();
        for request in gone {
            self.drop_request(&request);
        }
    }

    /// What the conversation does once a request is off it.
    pub(super) fn status_after_request(&self) -> crate::protocol::Status {
        use crate::protocol::Status;
        match (self.blocked, &self.active_turn) {
            (true, _) => Status::Blocked,
            (false, Some(_)) => Status::Working,
            // Not reported started yet, or a provider that never says: an answer keeps it going.
            (false, None) if matches!(self.status, Status::Working | Status::Blocked) => Status::Working,
            (false, None) => self.status,
        }
    }

    /// The problem a reader is shown: one that outlives turns first, since it is what needs
    /// fixing, else why the latest turn failed.
    pub(super) fn shown_error(&self) -> Option<&str> {
        self.error.as_deref().or(self.turn_error.as_deref())
    }

    /// Nothing is wrong any more: neither a lasting problem nor the latest turn's.
    pub(super) fn clear_errors(&mut self) {
        self.error = None;
        self.turn_error = None;
        self.signed_out = false;
    }

    /// The agent's turn is over and only its checks are still running.
    pub(super) fn being_checked(&self) -> bool {
        use crate::protocol::Status;
        matches!(self.status, Status::Done | Status::Idle) && self.checks.running() && !self.checks.waits_on_person()
    }

    /// The status a client is told. A check holds back done: while it runs the chat still works,
    /// and it needs the person only once a check failed or waits for their approval.
    pub(super) fn effective_status(&self) -> crate::protocol::Status {
        use crate::protocol::Status;
        let checked = matches!(self.status, Status::Done | Status::Idle);
        if self.shown_error().is_some()
            || !self.helper_consent.asked.is_empty()
            || (checked && self.checks.waits_on_person())
        {
            Status::Blocked
        } else if self.being_checked() {
            Status::Working
        } else {
            self.status
        }
    }
}

#[cfg(test)]
mod tests;
