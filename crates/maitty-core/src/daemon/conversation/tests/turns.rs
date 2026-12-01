//! Whose turn it is, and what may be asked, answered and stopped in it: the turns Claude starts by
//! itself, requests that outlive their turn, a stop that races the end, and waits that never end.

use super::*;
use crate::conversation::{ApprovalDecision, ConversationId, ProviderRequestId, RecoveryState};
use crate::protocol::{ClientMsg, Command, Reply, Status};

async fn checked(mut session: TestSession, check: impl for<'a> FnOnce(&'a mut TestSession) -> FixtureCheck<'a>) {
    let outcome = AssertUnwindSafe(check(&mut session)).catch_unwind().await;
    session.cleanup().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

fn send(id: ConversationId, generation: u64, operation: u64) -> ClientMsg {
    let text = "hello fake Claude".into();
    ClientMsg::Command(Command::ConversationSend { id, generation, operation, text, choice: None, send_anyway: false })
}

async fn ok(session: &mut TestSession, client: u64, command: Command) {
    let reply = exchange(session, client, ClientMsg::Command(command), None).await;
    assert!(matches!(reply, ServerMsg::Reply(Reply::Ok)), "{reply:?}");
}

fn ended(daemon: &Daemon, id: ConversationId, turns: usize) -> bool {
    let state = &daemon.conversation_states[&id];
    state.completed_turns.len() >= turns && state.status != Status::Working
}

/// A Codex chat whose own turn runs, and the way to report what its app-server sends.
async fn codex_turn(session: &mut TestSession) -> (ConversationId, String, super::super::runtime::Owner) {
    let TestSession { fixture, daemon, events } = session;
    daemon.start_conversation(fixture.launch("normal")).unwrap();
    let ready = next(events).await;
    let owner = ready.owner;
    daemon.handle(Ev::Conversation(ready));
    daemon.handle(Ev::Conversation(next(events).await));
    let thread = fixture.record.binding.session_id.clone();
    notify(daemon, owner, "turn/started", json!({"threadId": thread, "turn": {"id": "turn-1", "status": "inProgress"}}));
    (fixture.record.id, thread, owner)
}

fn notify(daemon: &mut Daemon, owner: super::super::runtime::Owner, method: &str, params: Value) {
    daemon.handle(Ev::Conversation(Event { owner, payload: Payload::Notification { method: method.into(), params } }));
}

fn ask_command(daemon: &mut Daemon, owner: super::super::runtime::Owner, request: &str, thread: &str, turn: &str) {
    let payload = Payload::Request {
        id: super::super::transport::RequestId::Text(request.into()),
        method: "item/commandExecution/requestApproval".into(),
        params: json!({"threadId": thread, "turnId": turn, "itemId": "cmd", "command": "echo hello"}),
    };
    daemon.handle(Ev::Conversation(Event { owner, payload }));
}

async fn codex_end(session: &mut TestSession, id: ConversationId) {
    session.daemon.dispose_conversation(id).unwrap();
    let event = next(&mut session.events).await;
    session.daemon.handle(Ev::Conversation(event));
    stopped(session.fixture.pids().await).await;
}

#[tokio::test]
async fn a_turn_claude_starts_itself_can_ask_and_be_answered() {
    let session = conversation_fixture("conversation-own-approval").await;
    checked(session, |session| Box::pin(async move {
        let (_, id, generation) = start_claude_chat(session, 700, "own-turn-approval").await;
        exchange(session, 701, send(id, generation, 1), None).await;
        handle_until(session, "its own turn asks", |d| !d.conversation_states[&id].approvals.is_empty() || d.conversation_states[&id].error.is_some()).await;
        assert_eq!(session.daemon.conversation_states[&id].shown_error(), None);

        let request_id = ProviderRequestId::Text("own-request".into());
        ok(session, 702, Command::ConversationApprove { id, generation, request_id, decision: ApprovalDecision::Accept }).await;

        handle_until(session, "its own turn ends", |d| ended(d, id, 2)).await;
        assert_eq!(session.daemon.conversation_states[&id].status, Status::Done);
        assert!(session.daemon.conversation_runtimes.owns(id));
    })).await;
}

#[tokio::test]
async fn a_turn_claude_starts_itself_can_be_stopped() {
    let session = conversation_fixture("conversation-own-interrupt").await;
    checked(session, |session| Box::pin(async move {
        let (_, id, generation) = start_claude_chat(session, 710, "own-turn-interrupt").await;
        exchange(session, 711, send(id, generation, 1), None).await;
        handle_until(session, "its own turn runs", |d| {
            let state = &d.conversation_states[&id];
            state.completed_turns.len() == 1 && state.status == Status::Working
        }).await;

        ok(session, 712, Command::ConversationCancel { id, generation }).await;

        handle_until(session, "its own turn is stopped", |d| ended(d, id, 2)).await;
        let state = &session.daemon.conversation_states[&id];
        assert_eq!((state.status, state.shown_error()), (Status::Idle, None));
        assert!(session.daemon.conversation_runtimes.owns(id));
    })).await;
}

#[tokio::test]
async fn a_request_for_a_turn_nobody_knows_is_refused_and_the_chat_goes_on() {
    with_fixture(|session| Box::pin(async move {
        let (id, thread, owner) = codex_turn(session).await;

        ask_command(&mut session.daemon, owner, "stray", &thread, "another-turn");
        ask_command(&mut session.daemon, owner, "stranger", "another-thread", "turn-1");

        let state = &session.daemon.conversation_states[&id];
        assert!(state.approvals.is_empty());
        assert_eq!((state.status, state.shown_error()), (Status::Working, None));
        assert!(session.daemon.conversation_runtimes.authenticates(owner), "the chat goes on");
        codex_end(session, id).await;
    })).await;
}

#[tokio::test]
async fn a_codex_helper_can_ask_and_be_answered_or_end_without_an_answer() {
    with_fixture(|session| Box::pin(async move {
        let (id, thread, owner) = codex_turn(session).await;
        let helper = json!({"type": "subAgentActivity", "id": "h", "kind": "started", "agentThreadId": "helper-thread", "agentPath": "/root/review"});
        notify(&mut session.daemon, owner, "item/started", json!({"threadId": thread, "turnId": "turn-1", "item": helper}));

        ask_command(&mut session.daemon, owner, "first", "helper-thread", "helper-turn");
        let first = ProviderRequestId::Text("first".into());
        let asked = session.daemon.conversation_states[&id].approvals[&first].clone();
        assert!(asked.reason.is_some_and(|reason| reason.contains("review")), "it says which helper asks");
        let generation = session.daemon.conversations.iter().find(|c| c.id == id).unwrap().generation;
        session.daemon.answer_approval(id, generation, first, ApprovalDecision::Accept).unwrap();
        assert_eq!(session.daemon.conversation_states[&id].status, Status::Working);

        ask_command(&mut session.daemon, owner, "second", "helper-thread", "helper-turn");
        assert_eq!(session.daemon.conversation_states[&id].status, Status::Blocked);
        notify(&mut session.daemon, owner, "turn/completed", json!({"threadId": "helper-thread", "turn": {"id": "helper-turn", "status": "completed"}}));
        let state = &session.daemon.conversation_states[&id];
        assert!(state.approvals.is_empty(), "the helper's turn is over");
        assert_eq!(state.status, Status::Working, "the chat's own turn still runs");
        codex_end(session, id).await;
    })).await;
}

#[tokio::test]
async fn a_request_goes_when_its_turn_ends_or_its_provider_settles_it() {
    with_fixture(|session| Box::pin(async move {
        let (id, thread, owner) = codex_turn(session).await;
        ask_command(&mut session.daemon, owner, "settled", &thread, "turn-1");
        notify(&mut session.daemon, owner, "serverRequest/resolved", json!({"threadId": thread, "requestId": "settled"}));
        let state = &session.daemon.conversation_states[&id];
        assert!(state.approvals.is_empty() && !state.blocked);
        assert_eq!(state.status, Status::Working);

        ask_command(&mut session.daemon, owner, "open", &thread, "turn-1");
        notify(&mut session.daemon, owner, "turn/completed", json!({"threadId": thread, "turn": {"id": "turn-1", "status": "completed"}}));
        let state = &session.daemon.conversation_states[&id];
        assert!(state.approvals.is_empty() && !state.blocked);
        assert_eq!((state.status, state.shown_error()), (Status::Done, None));
        codex_end(session, id).await;
    })).await;
}

#[tokio::test]
async fn an_answer_nobody_waits_on_does_not_end_the_chat() {
    with_fixture(|session| Box::pin(async move {
        let (id, _, owner) = codex_turn(session).await;
        let payload = Payload::Response { token: 0, result: Err(super::super::transport::RpcError::adapter_failure(-32001)) };
        session.daemon.handle(Ev::Conversation(Event { owner, payload }));
        assert_eq!(session.daemon.conversation_states[&id].shown_error(), None);
        assert!(session.daemon.conversation_runtimes.authenticates(owner));
        codex_end(session, id).await;
    })).await;
}

#[tokio::test]
async fn requests_claude_leaves_open_are_denied_and_taken_back() {
    let session = conversation_fixture("conversation-left-open").await;
    checked(session, |session| Box::pin(async move {
        let (executable, id, generation) = start_claude_chat(session, 720, "approvals-left-open").await;
        exchange(session, 721, send(id, generation, 1), None).await;
        handle_until(session, "the turn ends", |d| ended(d, id, 1) && !d.conversation_states[&id].blocked).await;
        let state = &session.daemon.conversation_states[&id];
        assert!(state.approvals.is_empty());
        assert_eq!((state.status, state.shown_error()), (Status::Done, None));
        let denied = tokio::time::timeout(Duration::from_secs(10), async {
            while !tokio::fs::read_to_string(executable.with_extension("log")).await.unwrap().contains("left-open denied") {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }).await;
        assert!(denied.is_ok(), "Claude is told nobody will answer");
    })).await;
}

#[tokio::test]
async fn a_stop_that_reaches_claude_as_its_turn_ends_leaves_nothing_waiting() {
    let session = conversation_fixture("conversation-late-answer").await;
    checked(session, |session| Box::pin(async move {
        let (_, id, generation) = start_claude_chat(session, 730, "interrupt-late-answer").await;
        exchange(session, 731, send(id, generation, 1), None).await;

        ok(session, 732, Command::ConversationCancel { id, generation }).await;

        handle_until(session, "the turn ends", |d| ended(d, id, 1) && d.conversation_requests.is_empty()).await;
        let state = &session.daemon.conversation_states[&id];
        assert!(state.cancelling.is_none() && state.history_ready);
        assert_eq!((state.status, state.shown_error()), (Status::Done, None));
    })).await;
}

#[tokio::test]
async fn a_stop_its_provider_refuses_because_the_turn_ended_locks_nothing() {
    let session = conversation_fixture("conversation-cancel").await;
    checked(session, |session| Box::pin(async move {
        std::fs::write(session.fixture.directory.path().join("interrupt-refuse"), "").unwrap();
        let (id, generation) = create(session).await;
        exchange(session, 740, send(id, generation, 1), None).await;

        ok(session, 741, Command::ConversationCancel { id, generation }).await;

        handle_until(session, "the turn ends", |d| ended(d, id, 1) && d.conversation_requests.is_empty()).await;
        let state = &session.daemon.conversation_states[&id];
        assert!(state.history_ready && state.cancelling.is_none());
        assert_eq!(state.shown_error(), None);
    })).await;
}

#[tokio::test]
async fn ending_a_claude_chat_in_the_middle_of_its_turn_is_no_failure() {
    let session = conversation_fixture("conversation-end-mid-turn").await;
    checked(session, |session| Box::pin(async move {
        let (_, id, generation) = start_claude_chat(session, 750, "approval").await;
        exchange(session, 751, send(id, generation, 1), None).await;
        handle_until(session, "it asks", |d| !d.conversation_states[&id].approvals.is_empty()).await;

        ok(session, 752, Command::ConversationEnd { id, generation }).await;

        handle_until(session, "it stops", |d| !d.conversation_runtimes.owns(id)).await;
        let state = &session.daemon.conversation_states[&id];
        assert_eq!((state.status, state.shown_error()), (Status::Idle, None));
        let record = session.daemon.conversations.iter().find(|c| c.id == id).unwrap();
        assert_eq!(record.state, RecoveryState::Stopped);
        assert!(!session.daemon.conversation_ending.contains(&id));
    })).await;
}

#[tokio::test]
async fn a_chat_whose_message_was_never_acknowledged_can_be_ended_and_started_again() {
    let session = conversation_fixture("conversation-hangs").await;
    checked(session, |session| Box::pin(async move {
        let (_, id, generation) = start_claude_chat(session, 760, "hangs-with-the-message").await;
        let (client, _replies) = mpsc::channel(64);
        session.daemon.handle(Ev::Connected(761, client, false, crate::protocol::Surface::Terminal, true));
        session.daemon.handle(Ev::Msg(761, send(id, generation, 1)));
        handle_until(session, "the message is handed over", |d| {
            d.conversation_requests.values().any(|pending| matches!(pending, super::super::commands::Pending::Sending { .. }))
        }).await;

        ok(session, 762, Command::ConversationEnd { id, generation }).await;

        handle_until(session, "it stops", |d| !d.conversation_runtimes.owns(id)).await;
        assert!(session.daemon.conversation_requests.is_empty(), "nothing waits on an agent that is gone");
        assert_eq!(session.daemon.conversation_states[&id].status, Status::Idle);
    })).await;
}

#[tokio::test]
async fn what_claude_says_before_it_answers_does_not_stop_it_starting() {
    let session = conversation_fixture("conversation-early").await;
    checked(session, |session| Box::pin(async move {
        let (_, id, generation) = start_claude_chat(session, 770, "early-frames").await;
        let sent = exchange(session, 771, send(id, generation, 1), None).await;
        assert!(matches!(sent, ServerMsg::Reply(Reply::ConversationSent(_))), "{sent:?}");
        handle_until(session, "the turn ends", |d| ended(d, id, 1)).await;
        assert_eq!(session.daemon.conversation_states[&id].shown_error(), None);
    })).await;
}

/// A chat with a message queued behind a running turn, whose turn then ended.
async fn with_a_message_due(session: &mut TestSession) -> (ConversationId, u64) {
    let (id, generation) = create(session).await;
    exchange(session, 780, send(id, generation, 1), None).await;
    let queued = exchange(session, 781, send(id, generation, 2), None).await;
    assert!(matches!(queued, ServerMsg::Reply(Reply::ConversationQueued(_))), "{queued:?}");
    exchange(session, 782, ClientMsg::Command(Command::ConversationCancel { id, generation }), None).await;
    handle_until(session, "the turn ends", |d| ended(d, id, 1) && d.conversation_requests.is_empty()).await;
    session.daemon.deliver_queued();
    (id, generation)
}

fn submitting(daemon: &Daemon) -> u64 {
    *daemon.conversation_requests.keys().next().expect("the message is being handed over")
}

#[tokio::test]
async fn a_queued_message_whose_save_fails_goes_back_to_the_queue() {
    let session = conversation_fixture("conversation-cancel").await;
    checked(session, |session| Box::pin(async move {
        let (id, _) = with_a_message_due(session).await;
        let token = submitting(&session.daemon);
        assert!(session.daemon.conversation_queues[&id].is_empty());

        session.daemon.conversation_barrier(token, Err("disk full".into()));

        let read = super::queue::read(session, 783, id).await;
        assert_eq!(super::queue::queued(&read), [(2, "hello fake Claude".to_owned())]);
    })).await;
}

#[tokio::test]
async fn a_queued_message_that_meets_a_turn_the_agent_just_opened_waits_for_its_end() {
    let session = conversation_fixture("conversation-cancel").await;
    checked(session, |session| Box::pin(async move {
        let (id, _) = with_a_message_due(session).await;
        let token = submitting(&session.daemon);
        // The agent opened a turn of its own while the message was being saved.
        let state = session.daemon.conversation_states.get_mut(&id).unwrap();
        state.active_turn = Some("own".into());
        state.status = Status::Working;

        session.daemon.conversation_barrier(token, Ok(crate::daemon::persist::SessionCommit::Committed));

        let read = super::queue::read(session, 784, id).await;
        assert_eq!(super::queue::queued(&read), [(2, "hello fake Claude".to_owned())]);
        let state = &session.daemon.conversation_states[&id];
        assert_eq!((state.status, state.shown_error()), (Status::Working, None));
    })).await;
}

/// The agent refuses a message it was handed in the middle of a turn it opened itself.
#[tokio::test]
async fn a_message_handed_over_in_the_middle_of_the_agents_own_turn_waits_for_its_end() {
    let session = conversation_fixture("conversation-cancel").await;
    checked(session, |session| Box::pin(async move {
        let (id, generation) = create(session).await;
        let receipt = crate::conversation::Receipt { conversation: id, generation, operation: 1, delivery: crate::conversation::Delivery::SubmissionUncertain };
        let client = 785;
        let (replies, mut kept) = mpsc::channel(8);
        session.daemon.handle(Ev::Connected(client, replies, false, crate::protocol::Surface::Terminal, true));
        session.daemon.conversation_send(client, id, generation, 1, "hello".into(), Default::default()).unwrap();
        let token = submitting(&session.daemon);
        session.daemon.conversation_requests.clear();
        session.daemon.conversation_requests.insert(token, super::super::commands::Pending::Sending { client, receipt, previous: None });
        session.daemon.conversation_states.get_mut(&id).unwrap().active_turn = Some("own".into());

        let refused = crate::daemon::conversation::transport::RpcError::adapter_failure(-32001).because("it is in the middle of a turn").never_sent();
        session.daemon.conversation_response(token, Err(refused)).unwrap();

        let read = super::queue::read(session, 786, id).await;
        assert_eq!(super::queue::queued(&read), [(1, "hello".to_owned())]);
        let state = &session.daemon.conversation_states[&id];
        assert!(state.history_ready && state.shown_error().is_none());
        let mut seen = Vec::new();
        while let Ok(message) = kept.try_recv() { seen.push(message); }
        assert!(seen.iter().any(|m| matches!(m, ServerMsg::Reply(Reply::ConversationQueued(q)) if q.operation == 1)), "{seen:?}");
    })).await;
}

#[tokio::test]
async fn a_new_agent_process_may_use_a_request_id_that_was_answered_before() {
    with_fixture(|session| Box::pin(async move {
        let (id, thread, owner) = codex_turn(session).await;
        ask_command(&mut session.daemon, owner, "1", &thread, "turn-1");
        let state = session.daemon.conversation_states.get_mut(&id).unwrap();
        let asked = state.approvals.values().next().unwrap().clone();
        state.record_answer(asked, ApprovalDecision::Accept);

        super::super::daemon::reset_state_after_provider_ready(id, session.daemon.conversation_states.get_mut(&id).unwrap());

        assert!(session.daemon.conversation_states[&id].answered_approvals.is_empty(), "they name requests of a process that is gone");
        codex_end(session, id).await;
    })).await;
}
