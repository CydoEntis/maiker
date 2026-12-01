//! What a turn's failure leaves on a conversation: the next turn that starts, or ends well, takes
//! it away, and a problem that outlives turns (a history that cannot be read) stays through both.

use super::*;
use crate::protocol::{ClientMsg, Command, Query, Reply, Status};

/// Codex's own turn events, as its app-server sends them for one thread.
fn turn(thread: &str, method: &str, id: &str, status: &str, error: Option<&str>) -> Payload {
    let error = error.map_or(serde_json::Value::Null, |message| json!({ "message": message }));
    Payload::Notification {
        method: method.into(),
        params: json!({"threadId": thread, "turn": {"id": id, "status": status, "items": [], "error": error}}),
    }
}

fn provider_error(thread: &str, turn: &str, message: &str, will_retry: bool) -> Payload {
    Payload::Notification {
        method: "error".into(),
        params: json!({"threadId": thread, "turnId": turn, "willRetry": will_retry, "error": {"message": message}}),
    }
}

#[tokio::test]
async fn a_turn_that_starts_or_ends_well_clears_the_last_turns_error_but_not_an_unreadable_history() {
    with_fixture(move |session| {
        Box::pin(async move {
            let TestSession { fixture: f, daemon: d, events: rx } = session;
            d.start_conversation(f.launch("normal")).unwrap();
            let ready = next(rx).await;
            let owner = ready.owner;
            d.handle(Ev::Conversation(ready));
            d.handle(Ev::Conversation(next(rx).await));
            let id = f.record.id;
            let thread = f.record.binding.session_id.clone();
            let report = |d: &mut Daemon, payload: Payload| d.handle(Ev::Conversation(Event { owner, payload }));
            let seen = |d: &Daemon| {
                let state = &d.conversation_states[&id];
                (state.effective_status(), state.shown_error().map(str::to_owned))
            };

            // The first turn fails with its reason.
            report(d, turn(&thread, "turn/started", "turn-a", "inProgress", None));
            report(d, provider_error(&thread, "turn-a", "Synthetic provider failure", false));
            report(d, turn(&thread, "turn/completed", "turn-a", "failed", Some("Model not found")));
            assert_eq!(seen(d), (Status::Blocked, Some("Model not found".into())));

            assert!(!d.conversation_states[&id].signed_out, "another failure is not a missing sign-in");

            // The next one starting takes it away, and ending well leaves the chat done.
            report(d, turn(&thread, "turn/started", "turn-b", "inProgress", None));
            assert_eq!(seen(d), (Status::Working, None), "a turn under way is past the last one's failure");
            report(d, turn(&thread, "turn/completed", "turn-b", "completed", None));
            assert_eq!(d.conversation_states[&id].status, Status::Done);
            assert_eq!(d.conversation_states[&id].shown_error(), None);

            // A turn Codex gave up because nobody is signed in says so, until the next one starts.
            report(d, turn(&thread, "turn/started", "turn-out", "inProgress", None));
            report(d, Payload::Notification {
                method: "turn/completed".into(),
                params: json!({"threadId": thread, "turn": {"id": "turn-out", "status": "failed", "items": [],
                    "error": {"message": "unexpected status 401 Unauthorized", "codexErrorInfo": {"httpConnectionFailed": {"httpStatusCode": 401}}}}}),
            });
            assert!(d.conversation_states[&id].signed_out);
            report(d, turn(&thread, "turn/started", "turn-in", "inProgress", None));
            assert!(!d.conversation_states[&id].signed_out, "tried again");
            report(d, turn(&thread, "turn/completed", "turn-in", "completed", None));

            // A problem the provider got past within the turn goes when the turn ends well.
            report(d, turn(&thread, "turn/started", "turn-c", "inProgress", None));
            report(d, provider_error(&thread, "turn-c", "Reconnecting... 1/5", true));
            assert_eq!(seen(d), (Status::Blocked, Some("Reconnecting... 1/5".into())));
            report(d, turn(&thread, "turn/completed", "turn-c", "completed", None));
            assert_eq!(d.conversation_states[&id].status, Status::Done);
            assert_eq!(d.conversation_states[&id].shown_error(), None);

            // A history that cannot be read outlives the turns around it, failed or not.
            report(d, turn(&thread, "turn/started", "turn-d", "inProgress", None));
            report(d, Payload::Notification {
                method: "item/completed".into(),
                params: json!({"threadId": thread, "turnId": "turn-d", "item": {"type": "agentMessage", "id": "x"}}),
            });
            let unreadable = d.conversation_states[&id].shown_error().map(str::to_owned);
            assert!(unreadable.as_deref().is_some_and(|error| error.contains("history is incomplete")), "{unreadable:?}");
            report(d, turn(&thread, "turn/completed", "turn-d", "failed", Some("Model not found")));
            assert_eq!(seen(d), (Status::Blocked, unreadable.clone()), "the lasting problem is the one shown");
            report(d, turn(&thread, "turn/started", "turn-e", "inProgress", None));
            report(d, turn(&thread, "turn/completed", "turn-e", "completed", None));
            let state = &d.conversation_states[&id];
            assert_eq!((state.effective_status(), state.shown_error().map(str::to_owned)), (Status::Blocked, unreadable));
            assert!(!state.history_ready);

            d.dispose_conversation(id).unwrap();
            d.handle(Ev::Conversation(next(rx).await));
            stopped(f.pids().await).await;
        })
    })
    .await;
}

/// A newer Codex reports an item this project has no row of its own for: the chat goes on.
#[tokio::test]
async fn an_item_type_nobody_knows_does_not_lock_a_codex_chat() {
    with_fixture(move |session| {
        Box::pin(async move {
            let TestSession { fixture: f, daemon: d, events: rx } = session;
            d.start_conversation(f.launch("normal")).unwrap();
            let ready = next(rx).await;
            let owner = ready.owner;
            d.handle(Ev::Conversation(ready));
            d.handle(Ev::Conversation(next(rx).await));
            let id = f.record.id;
            let thread = f.record.binding.session_id.clone();
            let report = |d: &mut Daemon, payload: Payload| d.handle(Ev::Conversation(Event { owner, payload }));

            report(d, turn(&thread, "turn/started", "turn-a", "inProgress", None));
            for item in [
                json!({"type": "somethingNew", "id": "x", "private": "never kept"}),
                json!({"type": "webSearch", "id": "y", "query": "rust"}),
                json!({"type": "userMessage", "id": "z", "content": [{"type": "text", "text": "look "}, {"type": "localImage", "path": "a.png"}]}),
            ] {
                report(d, Payload::Notification { method: "item/completed".into(), params: json!({"threadId": thread, "turnId": "turn-a", "item": item}) });
            }
            report(d, Payload::Notification { method: "item/completed".into(), params: json!({"threadId": "another-thread"}) });
            report(d, turn(&thread, "turn/completed", "turn-a", "completed", None));

            assert_eq!(d.conversation_states[&id].shown_error(), None);
            assert_eq!(d.conversation_states[&id].status, Status::Done);

            d.dispose_conversation(id).unwrap();
            d.handle(Ev::Conversation(next(rx).await));
            stopped(f.pids().await).await;
        })
    })
    .await;
}

#[tokio::test]
async fn a_codex_line_over_a_mebibyte_does_not_end_its_chat() {
    let mut session = conversation_fixture("conversation-large-output").await;
    let outcome = AssertUnwindSafe(async {
        let (id, generation) = create(&mut session).await;
        let message = ClientMsg::Command(Command::ConversationSend { id, generation, operation: 1, text: "Synthetic prompt".into(), choice: None, send_anyway: false });
        let sent = exchange(&mut session, 640, message, None).await;
        assert!(matches!(sent, ServerMsg::Reply(Reply::ConversationSent(_))), "{sent:?}");
        handle_until(&mut session, "the turn ends", |daemon| daemon.conversation_states[&id].status == Status::Done).await;

        let read = exchange(&mut session, 641, ClientMsg::Query(Query::ConversationRead { id, cursor: None, limit: 128 }), None).await;
        let ServerMsg::Reply(Reply::ConversationRead(page)) = read else { panic!("{read:?}") };
        assert_eq!(page.error, None);
        assert!(session.daemon.conversation_runtimes.owns(id));
    })
    .catch_unwind()
    .await;
    session.cleanup().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}
