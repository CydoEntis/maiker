use super::{
    Event, Payload,
    commands::Pending,
    history::{Completeness, History},
};
#[cfg(test)]
use super::{Launch, transport::LaunchIdentity};
use crate::conversation::{ConversationId, RecoveryState};
use crate::daemon::{Daemon, Ev, ServerMsg};
use crate::protocol::Status;
use anyhow::{Result, bail};

const FILE_CHANGE_DIFF_ERROR: &str =
    "Codex sent an incomplete file-change diff; approval remains disabled";

fn cache_write_result(result: Result<bool>) -> Result<()> {
    // A false commit means a newer snapshot or a policy change already won.
    result.map(|_| ())
}

pub(super) fn reset_state_after_provider_ready(id: ConversationId, state: &mut super::State) {
    state.set_status(id, Status::Idle, "its provider is ready");
    state.blocked = false;
    state.clear_errors();
    state.approvals.clear();
    // A new process numbers its requests from the start again: an answer kept from the last one
    // would mark a new request answered, and nobody would be asked.
    state.answered_approvals.clear();
    state.file_change_previews.clear();
    state.unsupported_requests.clear();
    state.cancelling = None;
    state.active_turn = None;
    state.helper_requests.clear();
    state.agents_running = false;
}

/// What a conversation says when its turn failed or was cut short and its agent gave no reason,
/// naming the agent the person is talking to.
fn turn_failure(agent: &str, state: &super::history::ItemState) -> Option<String> {
    match state {
        super::history::ItemState::Failed => Some(format!("{agent}'s turn failed; it gave no reason")),
        super::history::ItemState::Interrupted => Some(format!("{agent}'s turn was interrupted")),
        _ => None,
    }
}

/// What the daemon needs to know about a reported event beside its history update.
struct Reported {
    /// The event ends the turn a person asked to stop.
    cancellation_finished: bool,
    /// The event is a turn's end, whatever state it ended in.
    completed: bool,
}

impl Daemon {
    /// The name of the agent a conversation runs, for the errors it reports.
    pub(super) fn conversation_agent(&self, id: ConversationId) -> String {
        self.conversations
            .iter()
            .find(|c| c.id == id)
            .map(|c| (c.binding.provider, c.binding.agent.as_deref()))
            .or_else(|| {
                self.pending_starts
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| (p.settings.provider, p.settings.agent.as_deref()))
            })
            .map_or_else(|| "Chat".into(), |(provider, agent)| provider.agent_label(agent))
    }

    pub(in crate::daemon) async fn initialize_conversation_cache(&mut self) -> Result<()> {
        let path = self.session_path.clone();
        let enabled = self.cfg.restore.enabled;
        let output = self.cfg.restore.output;
        let records = self.conversations.clone();
        let (cache, histories) = tokio::task::spawn_blocking(move || -> Result<_> {
            let cache = super::history_storage::Cache::for_session(&path, enabled, output)?;
            let mut histories = std::collections::BTreeMap::new();
            for c in records {
                if let Some(mut history) = cache.load_or_rebuild(c.id, &c.binding)? {
                    // A cache written before redaction existed may still hold secrets.
                    history.redact_stored();
                    history.reconnect()?;
                    histories.insert(c.id, history);
                }
            }
            Ok((cache, histories))
        })
        .await
        .map_err(|_| anyhow::anyhow!("Conversation cache initialization task failed"))??;
        self.conversation_cache = Some(cache);
        for (id, history) in &histories {
            self.conversation_states
                .entry(*id)
                .or_default()
                .history_revision = history.revision;
        }
        self.conversation_histories = histories;
        Ok(())
    }

    pub(in crate::daemon) fn configure_conversation_cache(&mut self) -> Result<()> {
        if !self.cfg.restore.enabled || !self.cfg.restore.output {
            self.conversation_histories.clear();
            self.conversation_cache_dirty.clear();
        }
        let Some(cache) = self.conversation_cache.as_ref() else {
            return Ok(());
        };
        let policy = cache.fence_policy(self.cfg.restore.enabled, self.cfg.restore.output)?;
        let cache = cache.clone();
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let result = cache.apply_policy(policy).map_err(|e| e.to_string());
            // Policy failures remain visible while the daemon has a reader.
            let _ = tx.blocking_send(Ev::ConversationStorage {
                id: ConversationId(0),
                revision: None,
                result,
            });
        });
        Ok(())
    }
    #[cfg(test)]
    pub(in crate::daemon) fn start_conversation(&mut self, launch: Launch) -> Result<()> {
        let LaunchIdentity::Existing(record) = &launch.identity else {
            bail!("Foundation launch requires complete identity");
        };
        if !self.conversations.iter().any(|c| c == &**record) {
            bail!("Structured launch does not match the daemon conversation registry");
        }
        if self
            .terms
            .values()
            .any(|t| t.conversation_id == Some(record.id))
        {
            bail!("A terminal still owns this conversation");
        }
        self.conversation_runtimes.start(launch, self.tx.clone())
    }

    /// Stop every provider process tree; see `Registry::stop_all`.
    pub(in crate::daemon) fn stop_conversations(&mut self) -> Vec<tokio::task::AbortHandle> {
        self.conversation_runtimes.stop_all()
    }

    #[cfg(test)]
    pub(in crate::daemon) fn dispose_conversation(&mut self, id: ConversationId) -> Result<()> {
        self.conversation_runtimes.dispose(id)
    }

    pub(in crate::daemon) fn conversation_event(&mut self, event: Event) {
        let id = event.owner.conversation;
        let generation = self
            .conversations
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.generation)
            .or_else(|| {
                self.pending_starts
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.generation)
            });
        let Some(generation) = generation else {
            // A start that was dropped while its agent ran: only the agent's own end still matters.
            if matches!(event.payload, Payload::Terminated { .. }) {
                self.conversation_runtimes.accept(&event, event.owner.generation);
                self.conversation_ending.remove(&id);
            }
            return;
        };
        if !self.conversation_runtimes.accept(&event, generation) {
            return;
        }
        let result = self.apply_conversation_event(id, generation, event.payload);
        if let Err(error) = result {
            let state = self.conversation_states.entry(id).or_default();
            state.set_status(id, Status::Blocked, "an event from its provider could not be applied");
            state.history_ready = false;
            state.error = Some(error.to_string());
            self.broadcast(
                |client| client.attach,
                ServerMsg::Error(format!("{} conversation {}: {error}", self.conversation_agent(id), id.0)),
            );
            if let Err(error) = self.conversation_runtimes.dispose(id) {
                tracing::warn!(%error,"Cannot dispose failed conversation runtime");
            }
        }
        self.dirty = true;
    }

    pub(super) fn apply_conversation_event(
        &mut self,
        id: ConversationId,
        generation: u64,
        payload: Payload,
    ) -> Result<()> {
        match payload {
            Payload::Ready => {
                if let Some(record) = self.conversations.iter_mut().find(|c| c.id == id) {
                    record.state = RecoveryState::Running;
                }
                if let Some(state) = self.conversation_states.get_mut(&id) {
                    reset_state_after_provider_ready(id, state);
                }
                self.conversation_history.reconnect(id)?;
                self.settle_earlier_delivery(id);
                self.conversation_ready(id)
            }
            Payload::Response { token, result } => {
                // An answer to a person's answer, or one that came after a person gave up on it.
                let Some(pending) = self.conversation_requests.get(&token) else {
                    if let Err(error) = result {
                        tracing::warn!(conversation = id.0, code = error.code, "a provider's answer came that nobody waits for");
                    }
                    return Ok(());
                };
                let client = pending.client();
                let response = self.conversation_response(token, result);
                if let (Some(client), Err(error)) = (client, &response) {
                    self.send(client, ServerMsg::Error(format!("{error:#}")));
                }
                response
            }
            // A daemon that is ending stops its agents itself. The chat was running, and has to be
            // saved as running, or the next daemon would never wake it.
            Payload::Terminated { .. } if self.stopping => Ok(()),
            Payload::Terminated { failure, reaped } => {
                let state = self.conversation_states.entry(id).or_default();
                state.agents_running = false;
                state.approvals.clear();
                state.file_change_previews.clear();
                state.unsupported_requests.clear();
                state.active_turn = None;
                state.helper_requests.clear();
                let as_asked = self.conversation_ending.remove(&id);
                if let Some(record) = self.conversations.iter_mut().find(|c| c.id == id) {
                    record.state = if failure.is_none() && reaped {
                        RecoveryState::Stopped
                    } else {
                        RecoveryState::RecoveryRequired
                    };
                }
                // An agent stopped on purpose is not a failure: leave it stopped and idle.
                if failure.is_none() && reaped && as_asked {
                    self.settle_requests(id, "The chat was ended before it was answered");
                    let state = self.conversation_states.entry(id).or_default();
                    state.cancelling = None;
                    state.blocked = false;
                    state.set_status(id, Status::Idle, "its provider stopped as asked");
                    state.clear_errors();
                    state.history_ready = false;
                    self.conversation_history.reconnect(id)?;
                    return Ok(());
                }
                let failed = failure.is_some();
                let reason = crate::daemon::failure::coded(&failure.unwrap_or_else(|| "Provider runtime disconnected".into()));
                if failed {
                    self.broadcast(
                        |client| client.attach,
                        ServerMsg::Error(format!("{} conversation {}: {reason}", self.conversation_agent(id), id.0)),
                    );
                }
                self.settle_requests(id, &reason);
                let state = self.conversation_states.entry(id).or_default();
                // A turn the agent died in: the transcript may stop partway through it, so the chat is
                // not taken up again from that transcript (`begin_claude_history_hydration`).
                let cut = state.turn_open();
                state.approvals.clear();
                state.file_change_previews.clear();
                state.unsupported_requests.clear();
                state.cancelling = None;
                state.set_status(id, Status::Blocked, "its provider stopped");
                state.error = Some(reason);
                state.history_ready = false;
                if cut {
                    self.cut_conversations.insert(id);
                }
                self.conversation_history.reconnect(id)?;
                Ok(())
            }
            Payload::Request {
                id: request,
                method,
                params,
            } => {
                use maitty_provider_codex::approvals;
                let request_id: crate::conversation::ProviderRequestId = request.into();
                let mut helper = None;
                if approvals::is_turn_request(&method) {
                    let thread = self
                        .conversations
                        .iter()
                        .find(|conversation| conversation.id == id)
                        .map(|conversation| conversation.binding.session_id.as_str());
                    helper = self.conversation_states.get(&id).and_then(|state| {
                        let asking = params.get("threadId").and_then(serde_json::Value::as_str)?;
                        state.helpers.iter().find(|helper| helper.id == asking).map(|helper| helper.name.clone())
                    });
                    let own = thread.is_some() && approvals::names(&params, thread, self.conversation_active_turn(id));
                    if !own && helper.is_none() {
                        // Not a turn anyone started here: it is refused, and the chat goes on.
                        tracing::warn!(conversation = id.0, %method, "refused a request that names no turn of this conversation");
                        return self.refuse_request(id, generation, request_id);
                    }
                }
                let known_changes = approvals::subject(&params).and_then(|subject| {
                    self.conversation_states
                        .get(&id)
                        .and_then(|state| state.file_change_previews.get(&subject))
                        .cloned()
                });
                let asked = approvals::approval_request(request_id.clone(), &method, &params, known_changes)
                    .map(|asked| {
                        let mut request = asked.request;
                        if let Some(helper) = &helper {
                            let why = request.reason.take().unwrap_or_default();
                            request.reason = Some(format!("Helper {helper}: {why}").trim_end_matches([':', ' ']).to_owned());
                        }
                        (request, asked.command_hash)
                    })
                    .ok_or((request_id.clone(), method));
                if helper.is_some() && asked.is_ok() {
                    self.conversation_states.entry(id).or_default().helper_requests.insert(request_id);
                }
                self.conversation_asked(id, asked)
            }
            Payload::Event(event) => self.conversation_provider_event(id, generation, event),
            Payload::BackgroundAgents(running) => {
                self.conversation_states.entry(id).or_default().set_agents_running(id, running);
                Ok(())
            }
            Payload::Usage(usage) => {
                self.report_chat_usage(id, usage);
                Ok(())
            }
            Payload::Notification { method, params } if method == maitty_provider_codex::USAGE_NOTIFICATION => {
                if let Some((thread, usage)) = maitty_provider_codex::reported_usage(&params)
                    && self.conversations.iter().any(|c| c.id == id && c.binding.session_id == thread)
                {
                    self.report_chat_usage(id, usage);
                }
                Ok(())
            }
            Payload::Limits(limits) => {
                self.report_limits("claude", limits);
                Ok(())
            }
            Payload::Notification { method, params } if method == maitty_provider_codex::LIMITS_NOTIFICATION => {
                self.report_limits("codex", maitty_provider_codex::reported_limits(&params));
                Ok(())
            }
            Payload::Notification { method, params } => {
                let thread = self
                    .conversations
                    .iter()
                    .find(|c| c.id == id)
                    .map(|c| c.binding.session_id.clone());
                let Some(thread) = thread else { return Ok(()) };
                if method == maitty_provider_codex::approvals::REQUEST_RESOLVED {
                    if let Some(request) = maitty_provider_codex::approvals::resolved_request(&params) {
                        self.conversation_request_withdrawn(id, &request);
                    }
                    return Ok(());
                }
                let helper = params
                    .get("threadId")
                    .and_then(serde_json::Value::as_str)
                    .filter(|named| *named != thread)
                    .filter(|named| {
                        self.conversation_states
                            .get(&id)
                            .is_some_and(|state| super::codex_helpers::is_helper(&state.helpers, named))
                    })
                    .map(str::to_owned);
                self.conversation_patch_updated(id, helper.as_deref().unwrap_or(&thread), &thread, &method, &params);
                if self.conversation_helper_event(id, generation, &thread, &method, &params) {
                    if method == "turn/completed"
                        && let Some(turn) = params.pointer("/turn/id").and_then(serde_json::Value::as_str)
                    {
                        self.conversation_requests_over(id, turn);
                    }
                    return Ok(());
                }
                // A thread that is neither this chat's nor a helper it has told of: not this history's.
                if params.get("threadId").and_then(serde_json::Value::as_str).is_some_and(|named| named != thread) {
                    tracing::debug!(conversation = id.0, %method, "skipped a Codex event of another thread");
                    return Ok(());
                }
                let cancellation_finished = method == "turn/completed"
                    && params.get("threadId").and_then(serde_json::Value::as_str)
                        == Some(thread.as_str())
                    && params
                        .get("turn")
                        .and_then(|turn| turn.get("id"))
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|turn_id| {
                            self.conversation_states
                                .get(&id)
                                .is_some_and(|state| state.cancelling.as_deref() == Some(turn_id))
                        });
                if cancellation_finished {
                    self.conversation_cancellation_finished(id);
                }
                if maitty_provider_codex::history::signed_out(&method, &params) {
                    self.conversation_states.entry(id).or_default().signed_out = true;
                }
                let update = super::history_provider::notification(id, &thread, &method, &params);
                let turn_error = || {
                    params
                        .get("turn")
                        .and_then(|turn| turn.get("error"))
                        .filter(|error| !error.is_null())
                        .map(super::history_provider::error_message)
                        .transpose()
                };
                self.conversation_reported(
                    id,
                    generation,
                    update,
                    Reported { cancellation_finished, completed: method == "turn/completed" },
                    turn_error,
                )
            }
        }
    }

    /// Fails everything that still waits on a conversation whose agent is gone.
    pub(super) fn settle_requests(&mut self, id: ConversationId, reason: &str) {
        let tokens: Vec<_> = self
            .conversation_requests
            .iter()
            .filter(|(_, pending)| pending.conversation() == id)
            .map(|(token, _)| *token)
            .collect();
        for token in tokens {
            if let Some(pending) = self.conversation_requests.remove(&token) {
                self.conversation_fail(pending, reason.to_owned());
            }
        }
    }

    /// Declines a request that cannot be put to a person. One that cannot even be declined is left:
    /// its agent may wait for it, and a person can stop the turn.
    fn refuse_request(&mut self, id: ConversationId, generation: u64, request: crate::conversation::ProviderRequestId) -> Result<()> {
        let decline = super::runtime::Rpc::Answer {
            request,
            decision: crate::conversation::ApprovalDecision::Decline,
            permissions: None,
        };
        if let Err(error) = self.conversation_runtimes.request(id, generation, 0, decline) {
            tracing::warn!(conversation = id.0, "a request could not be declined: {error:#}");
        }
        Ok(())
    }

    /// The provider took a request back, or someone else answered it.
    fn conversation_request_withdrawn(&mut self, id: ConversationId, request: &crate::conversation::ProviderRequestId) {
        let Some(state) = self.conversation_states.get_mut(&id) else {
            return;
        };
        if !state.approvals.contains_key(request) && !state.unsupported_requests.contains_key(request) {
            return;
        }
        state.drop_request(request);
        let status = state.status_after_request();
        state.set_status(id, status, "a request was taken back");
    }

    /// A turn that is not the conversation's own (a helper's) is over.
    fn conversation_requests_over(&mut self, id: ConversationId, turn: &str) {
        let Some(state) = self.conversation_states.get_mut(&id) else {
            return;
        };
        let waiting = state.approvals.len();
        state.drop_requests_of(turn);
        if state.approvals.len() < waiting {
            let status = state.status_after_request();
            state.set_status(id, status, "the turn that asked is over");
        }
    }

    /// Keeps the files a pending change touches, as Codex reports them on `reporting`'s thread: the
    /// conversation's own, or one of its helpers'.
    fn conversation_patch_updated(
        &mut self,
        id: ConversationId,
        reporting: &str,
        own: &str,
        method: &str,
        params: &serde_json::Value,
    ) {
        if method != "item/fileChange/patchUpdated"
            || params.get("threadId").and_then(serde_json::Value::as_str) != Some(reporting)
        {
            return;
        }
        let (Some(item_id), Some(turn_id), Some(changes)) = (
            params.get("itemId").and_then(serde_json::Value::as_str),
            params.get("turnId").and_then(serde_json::Value::as_str),
            params.get("changes").and_then(serde_json::Value::as_array),
        ) else {
            return;
        };
        if reporting == own && self.conversation_active_turn(id) != Some(turn_id) {
            return;
        }
        let key = (turn_id.to_owned(), item_id.to_owned());
        let state = self.conversation_states.entry(id).or_default();
        let changes = if let Some(changes) = maitty_provider::approval::file_change_previews(changes) {
            state.file_change_previews.insert(key, changes.clone());
            changes
        } else {
            state.file_change_previews.remove(&key);
            state.error = Some(FILE_CHANGE_DIFF_ERROR.into());
            Vec::new()
        };
        for approval in state.approvals.values_mut().filter(|approval| {
            approval.kind == crate::conversation::ApprovalRequestKind::FileChange
                && approval.item_id.as_deref() == Some(item_id)
                && approval.turn_id.as_deref() == Some(turn_id)
        }) {
            approval.changes = changes.clone();
            if !changes.is_empty() && approval.choices.is_empty() {
                approval.choices = vec![
                    crate::conversation::ApprovalDecision::Accept,
                    crate::conversation::ApprovalDecision::Decline,
                ];
            } else if changes.is_empty() {
                approval.choices.clear();
            }
        }
    }

    /// Takes in what a provider reported about a turn: the conversation's status and error
    /// follow it, and its history keeps it. `turn_error` reads the reason a turn gave for ending,
    /// and is asked only when a turn's status changed.
    fn conversation_reported(
        &mut self,
        id: ConversationId,
        generation: u64,
        update: Result<Option<super::history::Update>, super::history::IncompleteReason>,
        reported: Reported,
        turn_error: impl Fn() -> Result<Option<String>, super::history::IncompleteReason>,
    ) -> Result<()> {
        if !matches!(&update, Ok(None)) {
            for pending in self.conversation_requests.values_mut() {
                if let Pending::Hydration {
                    id: owner, changed, ..
                } = pending
                    && *owner == id
                {
                    *changed = true;
                }
            }
        }
        let failure = match &update {
            Ok(Some(super::history::Update::SetTurnStatus { state, .. })) => {
                turn_failure(&self.conversation_agent(id), state)
            }
            _ => None,
        };
        let state = self.conversation_states.entry(id).or_default();
        if let Ok(Some(super::history::Update::ProviderError {
            message,
            will_retry,
        })) = &update
        {
            state.turn_error = Some(message.clone());
            state.set_status(id, if *will_retry {
                Status::Working
            } else {
                Status::Blocked
            }, "its provider reported an error");
        }
        if matches!(
            &update,
            Err(_)
                | Ok(Some(super::history::Update::UpsertItem(
                    super::history::Entry {
                        content: super::history::Content::Unsupported { .. },
                        ..
                    }
                )))
        ) {
            state.history_ready = false;
            state.error =
                Some("Native history is incomplete or contains unsupported content".into());
        }
        if let Ok(Some(super::history::Update::SetTurnStatus {
            turn,
            state: turn_state,
            ..
        })) = &update
        {
            if *turn_state == super::history::ItemState::Running {
                state.active_turn = Some(turn.clone());
            } else {
                if state.active_turn.as_ref() == Some(turn) {
                    state.active_turn = None;
                }
                state.drop_requests_of(turn);
                // The agent got past what it left unanswered: its turn is over.
                let unanswered: Vec<_> = state.unsupported_requests.keys().cloned().collect();
                for request in unanswered {
                    state.drop_request(&request);
                }
            }
            let cancelled_turn = reported.cancellation_finished
                && *turn_state == super::history::ItemState::Interrupted;
            if cancelled_turn {
                state.clear_errors();
                state.set_status(id, Status::Idle, "its turn was cancelled");
            } else {
                // A turn that starts, or ends well, is past what went wrong in the one before;
                // only `turn_error` goes, so a lasting problem stays in `error`.
                state.turn_error = match &failure {
                    Some(failure) => Some(turn_error()?.unwrap_or_else(|| failure.clone())),
                    None => turn_error()?,
                };
                state.signed_out &= *turn_state == super::history::ItemState::Failed;
                state.set_status(id, if state.blocked || failure.is_some() || state.shown_error().is_some() {
                        Status::Blocked
                    } else if *turn_state == super::history::ItemState::Running {
                        Status::Working
                    } else {
                        Status::Done
                    }, "its turn changed");
                if state.status == Status::Done && state.agents_running {
                    state.hold_for_agents(id);
                }
            }
            if reported.completed {
                self.conversation_turn_ended(id, generation, turn.clone());
            }
        }
        self.conversation_history.apply(id, &update)?;
        if self.cfg.restore.enabled && self.cfg.restore.output {
            let history = self
                .conversation_histories
                .entry(id)
                .or_insert_with(|| History::new(id));
            let revision = history.revision;
            match update {
                Ok(Some(update)) => history.apply(update)?,
                Ok(None) => (),
                Err(reason) => {
                    history.set_completeness(Completeness::Incomplete(reason))?
                }
            }
            if history.revision != revision {
                self.cache_conversation(id);
            }
        }
        Ok(())
    }

    /// Takes in a request a provider made of a person, or one this project cannot answer, named
    /// by its request and method. The conversation waits either way.
    fn conversation_asked(
        &mut self,
        id: ConversationId,
        asked: Result<
            (crate::conversation::ApprovalRequest, Option<String>),
            (crate::conversation::ProviderRequestId, String),
        >,
    ) -> Result<()> {
        let state = self.conversation_states.entry(id).or_default();
        state.blocked = true;
        state.set_status(id, Status::Blocked, "it asked the person");
        let arrived = match asked {
            Ok((request, command_hash)) => {
                let request_id = request.request_id.clone();
                if let Some(hash) = command_hash {
                    state.command_hashes.insert(request_id.clone(), hash);
                }
                if state.approvals.insert(request_id.clone(), request).is_some() {
                    bail!("Codex reused a pending approval request ID");
                }
                if state.unsupported_requests.is_empty()
                    && state.error.as_deref() != Some(FILE_CHANGE_DIFF_ERROR)
                {
                    state.error = None;
                }
                // The turn goes on to ask: whatever its provider reported going wrong was got past.
                state.turn_error = None;
                state.signed_out = false;
                Some(request_id)
            }
            Err((request_id, method)) => {
                let message = format!(
                    "Provider request {method} is unsupported; {} left it unanswered",
                    crate::brand::APP_NAME
                );
                state
                    .unsupported_requests
                    .insert(request_id, message.clone());
                state.error = Some(message);
                None
            }
        };
        if let Some(arrived) = arrived {
            self.auto_approve_remembered(id, &arrived);
        }
        Ok(())
    }

    /// The turn a conversation runs: the one its runtime reported started, else the one that took
    /// the last message and has not been reported ended.
    pub(super) fn conversation_active_turn(&self, id: ConversationId) -> Option<&str> {
        let state = self.conversation_states.get(&id);
        if let Some(turn) = state.and_then(|state| state.active_turn.as_deref()) {
            return Some(turn);
        }
        let generation = self.conversations.iter().find(|c| c.id == id)?.generation;
        self.conversation_operations
            .iter()
            .find(|operation| operation.receipt.conversation == id && operation.receipt.generation == generation)
            .and_then(|operation| match &operation.receipt.delivery {
                crate::conversation::Delivery::Acknowledged { turn_id } => Some(turn_id.as_str()),
                crate::conversation::Delivery::SubmissionUncertain => None,
            })
            .filter(|turn| !state.is_some_and(|state| state.completed_turns.contains(*turn)))
    }

    /// Takes in what an adapter that speaks the provider contract reported.
    fn conversation_provider_event(
        &mut self,
        id: ConversationId,
        generation: u64,
        event: maitty_provider::ProviderEvent,
    ) -> Result<()> {
        use maitty_provider::ProviderEvent;
        // The helpers listed belong to one run of the provider.
        let state = self.conversation_states.entry(id).or_default();
        if state.helpers_generation != generation {
            state.helpers.clear();
            state.helpers_generation = generation;
        }
        match event {
            ProviderEvent::ApprovalRequested { request, command_hash } => {
                if request.turn_id.is_none() || request.turn_id.as_deref() != self.conversation_active_turn(id) {
                    tracing::warn!(conversation = id.0, "refused a request that names no turn of this conversation");
                    return self.refuse_request(id, generation, request.request_id);
                }
                self.conversation_asked(id, Ok((*request, command_hash)))
            }
            ProviderEvent::SignedOut => {
                self.conversation_states.entry(id).or_default().signed_out = true;
                Ok(())
            }
            ProviderEvent::RequestRefused { method } => {
                tracing::warn!(conversation = id.0, %method, "its adapter refused a request it does not offer");
                Ok(())
            }
            ProviderEvent::RequestWithdrawn { request } => {
                self.conversation_request_withdrawn(id, &request);
                Ok(())
            }
            ProviderEvent::UnsupportedRequest { request, method } => {
                self.conversation_asked(id, Err((request, method)))
            }
            event @ (ProviderEvent::Problem { .. }
            | ProviderEvent::Item(_)
            | ProviderEvent::TextDelta { .. }
            | ProviderEvent::TurnStarted { .. }
            | ProviderEvent::TurnCompleted { .. }
            | ProviderEvent::Unreadable { .. }) => {
                let (ended, error) = match &event {
                    ProviderEvent::TurnCompleted { turn, error, .. } => {
                        (Some(turn.clone()), error.clone())
                    }
                    _ => (None, None),
                };
                let cancellation_finished = ended.as_deref().is_some_and(|turn| {
                    self.conversation_states
                        .get(&id)
                        .is_some_and(|state| state.cancelling.as_deref() == Some(turn))
                });
                if cancellation_finished {
                    self.conversation_cancellation_finished(id);
                }
                let update = super::history_provider::provider_event(id, event);
                self.conversation_reported(
                    id,
                    generation,
                    update,
                    Reported { cancellation_finished, completed: ended.is_some() },
                    || Ok(error.clone()),
                )
            }
            other => bail!("Provider event reached the daemon outside its command: {other:?}"),
        }
    }

    /// A person's stop of a turn went through: nothing it asked is open any more.
    fn conversation_cancellation_finished(&mut self, id: ConversationId) {
        let Some(state) = self.conversation_states.get_mut(&id) else {
            return;
        };
        state.cancelling = None;
        state.approvals.clear();
        state.helper_requests.clear();
        state.file_change_previews.clear();
        state.unsupported_requests.clear();
        state.blocked = false;
        state.clear_errors();
    }

    /// Keeps the conversation's helpers (ADR 0010) from what its provider reports, and takes a
    /// helper's own events off the conversation: they are the helper's turns, not the
    /// conversation's, so they never reach its history or status. Returns whether the event was a
    /// helper's own. Helpers from an earlier generation are dropped.
    fn conversation_helper_event(
        &mut self,
        id: crate::conversation::ConversationId,
        generation: u64,
        thread: &str,
        method: &str,
        params: &serde_json::Value,
    ) -> bool {
        let now = crate::daemon::term::unix_now();
        let state = self.conversation_states.entry(id).or_default();
        if state.helpers_generation != generation {
            state.helpers.clear();
            state.helpers_generation = generation;
        }
        match params.get("threadId").and_then(serde_json::Value::as_str) {
            Some(other) if other != thread && super::codex_helpers::is_helper(&state.helpers, other) => {
                super::codex_helpers::helper_event(&mut state.helpers, other, method, params, now);
                true
            }
            Some(own) if own == thread && matches!(method, "item/started" | "item/completed") => {
                if let Some(item) = params.get("item") {
                    super::codex_helpers::activity(&mut state.helpers, item, None, now);
                }
                false
            }
            _ => false,
        }
    }

    pub(in crate::daemon) fn save_conversation_caches(&mut self) {
        let dirty: Vec<_> = self.conversation_cache_dirty.iter().copied().collect();
        for id in dirty {
            self.cache_conversation(id);
        }
    }

    pub(in crate::daemon) fn cache_conversation(&mut self, id: ConversationId) {
        if !self.cfg.restore.enabled || !self.cfg.restore.output {
            return;
        }
        self.conversation_cache_dirty.insert(id);
        if self.conversation_cache_writes.contains_key(&id) {
            return;
        }
        let Some(cache) = self.conversation_cache.as_ref() else {
            return;
        };
        let Some(c) = self.conversations.iter().find(|c| c.id == id) else {
            return;
        };
        let Some(history) = self.conversation_histories.get(&id) else {
            return;
        };
        let revision = history.revision;
        let ticket = match cache.prepare(&c.binding, history) {
            Ok(ticket) => ticket,
            Err(error) => {
                self.broadcast(
                    |client| client.attach,
                    ServerMsg::Error(format!("Conversation cache preparation failed: {error}")),
                );
                return;
            }
        };
        let cache = cache.clone();
        let tx = self.tx.clone();
        self.conversation_cache_writes.insert(id, revision);
        tokio::task::spawn_blocking(move || {
            let result = cache_write_result(cache.commit(ticket)).map_err(|e| e.to_string());
            // A closed daemon has no reader for a best-effort storage notification.
            let _ = tx.blocking_send(Ev::ConversationStorage {
                id,
                revision: Some(revision),
                result,
            });
        });
    }
}

#[cfg(test)]
mod turn_failure_tests {
    use super::super::history::ItemState;
    use super::turn_failure;

    #[test]
    fn a_turn_that_ended_badly_names_the_agent_it_ran_on() {
        assert_eq!(turn_failure("Claude", &ItemState::Failed).as_deref(), Some("Claude's turn failed; it gave no reason"));
        assert_eq!(turn_failure("opencode", &ItemState::Interrupted).as_deref(), Some("opencode's turn was interrupted"));
        assert_eq!(turn_failure("Codex", &ItemState::Completed), None);
        assert_eq!(turn_failure("Codex", &ItemState::Running), None);
    }
}

#[cfg(test)]
mod cache_write_tests {
    use super::cache_write_result;
    use crate::protocol::Status;

    #[test]
    fn a_superseded_or_disabled_cache_write_is_no_error_but_an_io_error_is_reported() {
        assert!(cache_write_result(Ok(false)).is_ok());
        let result = cache_write_result(Err(anyhow::anyhow!("disk failed")));
        assert_eq!(result.unwrap_err().to_string(), "disk failed");
    }

    #[test]
    fn reconnect_clears_the_old_provider_error_before_hydrating_history() {
        let mut state = super::super::State {
            status: Status::Blocked,
            blocked: true,
            error: Some("Codex stdout closed".into()),
            turn_error: Some("Codex's turn was interrupted".into()),
            ..Default::default()
        };

        super::reset_state_after_provider_ready(crate::conversation::ConversationId(1), &mut state);

        assert_eq!(state.status, Status::Idle);
        assert!(!state.blocked);
        assert!(state.shown_error().is_none());
        assert!(!state.history_ready);
    }
}
