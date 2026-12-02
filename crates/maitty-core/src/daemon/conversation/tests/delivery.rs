//! Whether a prompt was delivered: receipts, uncertainty and the durable-save barrier.

use super::*;

#[tokio::test]
async fn structured_delivery_stays_uncertain_after_provider_disconnect_and_restart() {
    let mut s = conversation_fixture("conversation-disconnect").await;
    let outcome = AssertUnwindSafe(async {
        let (id, generation) = create(&mut s).await;
        let reply = exchange(
            &mut s,
            120,
            crate::protocol::ClientMsg::Command(crate::protocol::Command::ConversationSend {
                id,
                generation,
                operation: 1,
                text: "Synthetic uncertain prompt".into(),
                choice: None,
                send_anyway: false,
            }),
            None,
        )
        .await;
        assert!(matches!(reply, ServerMsg::Error(_)));
        let retry = exchange(
            &mut s,
            121,
            crate::protocol::ClientMsg::Command(crate::protocol::Command::ConversationSend {
                id,
                generation,
                operation: 1,
                text: "Synthetic uncertain prompt".into(),
                choice: None,
                send_anyway: false,
            }),
            None,
        )
        .await;
        assert!(matches!(retry,ServerMsg::Error(ref e) if e.contains("uncertain")));
        let path = s.daemon.session_path.clone();
        let saved: crate::daemon::persist::Saved = tokio::task::spawn_blocking(move || {
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
        })
        .await
        .unwrap();
        assert_eq!(
            saved.conversation_operations[0].receipt.delivery,
            crate::conversation::Delivery::SubmissionUncertain
        );
        s.daemon.restore(saved);
        let recovered = s.daemon.conversations[0].generation;
        assert!(recovered > generation);
        let next = exchange(
            &mut s,
            122,
            crate::protocol::ClientMsg::Command(crate::protocol::Command::ConversationSend {
                id,
                generation: recovered,
                operation: 2,
                text: "Synthetic next prompt".into(),
                choice: None,
                send_anyway: false,
            }),
            None,
        )
        .await;
        assert!(matches!(next,ServerMsg::Error(ref e) if e.contains("uncertain")));
        let path = s.fixture.directory.path().join("requests");
        let count = tokio::task::spawn_blocking(move || {
            std::fs::read_to_string(path).unwrap().lines().count()
        })
        .await
        .unwrap();
        assert_eq!(count, 1);
    })
    .catch_unwind()
    .await;
    s.cleanup().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

#[tokio::test]
async fn the_longest_message_is_sent_and_a_longer_one_is_refused_in_words() {
    use crate::protocol::{CHAT_MESSAGE_MAX_BYTES, ClientMsg, Command};
    let mut s = conversation_fixture("conversation").await;
    let outcome = AssertUnwindSafe(async {
        let (id, generation) = create(&mut s).await;
        let send = |operation, bytes| {
            ClientMsg::Command(Command::ConversationSend {
                id,
                generation,
                operation,
                text: "x".repeat(bytes),
                choice: None,
                send_anyway: false,
            })
        };
        let refused = exchange(&mut s, 175, send(1, CHAT_MESSAGE_MAX_BYTES + 1), None).await;
        assert!(matches!(refused, ServerMsg::Error(ref why) if why.contains("too long to send")), "{refused:?}");
        let sent = exchange(&mut s, 176, send(1, CHAT_MESSAGE_MAX_BYTES), None).await;
        assert!(matches!(sent, ServerMsg::Reply(crate::protocol::Reply::ConversationSent(_))), "{sent:?}");
    })
    .catch_unwind()
    .await;
    s.cleanup().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

#[tokio::test]
async fn structured_failed_ack_persistence_never_returns_an_acknowledged_retry() {
    let mut s = conversation_fixture("conversation").await;
    let outcome=AssertUnwindSafe(async {
        let (id,generation)=create(&mut s).await;
        let (client,mut replies)=mpsc::channel(8);s.daemon.handle(Ev::Connected(170,client,false, crate::protocol::Surface::Terminal, true));
        s.daemon.conversation_send(170,id,generation,1,"Synthetic ack fault".into(), Default::default()).unwrap();
        loop {
            let event=tokio::time::timeout(Duration::from_secs(20),s.events.recv()).await.unwrap().unwrap();
            let submission=matches!(&event,Ev::Conversation(Event {payload:Payload::Response {token,..},..}) if matches!(s.daemon.conversation_requests.get(token),Some(super::commands::Pending::Sending {..})));
            if submission {
                let temporary=s.daemon.session_path.with_extension("json.tmp");
                tokio::task::spawn_blocking(move||std::fs::create_dir(temporary).unwrap()).await.unwrap();
                s.daemon.handle(event);break;
            }
            s.daemon.handle(event);
        }
        assert!(matches!(drive_reply(&mut s,&mut replies).await,ServerMsg::Error(_)));
        assert_eq!(s.daemon.conversation_operations[0].receipt.delivery,crate::conversation::Delivery::SubmissionUncertain);
        let retry=exchange(&mut s,171,crate::protocol::ClientMsg::Command(crate::protocol::Command::ConversationSend {id,generation,operation:1,text:"Synthetic ack fault".into(),choice:None, send_anyway: false }),None).await;
        assert!(matches!(retry,ServerMsg::Error(ref e) if e.contains("uncertain")));
    }).catch_unwind().await;
    s.cleanup().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

#[tokio::test]
async fn structured_newer_full_commit_releases_two_matching_conversation_barriers() {
    let mut s = conversation_fixture("conversation").await;
    let second = Fixture::new().await;
    let root = second.directory.path().to_path_buf();
    tokio::task::spawn_blocking(move || std::fs::write(root.join("mode"), "conversation").unwrap())
        .await
        .unwrap();
    let outcome = AssertUnwindSafe(async {
        let (first, generation) = create(&mut s).await;
        let b = &second.record.binding;
        let target =
            crate::conversation::StartTarget::Create(crate::conversation::LaunchSettings {
                agent: None,
                provider: crate::conversation::Provider::Codex,
                executable: b.executable.clone(),
                config_root: b.config_root.clone(),
                cwd: b.cwd.clone(),
                model: None,
                model_provider: None,
                approval_policy: crate::conversation::ApprovalPolicy::OnRequest,
                sandbox: crate::conversation::Sandbox::ReadOnly,
            });
        let second_id = match exchange(
            &mut s,
            190,
            crate::protocol::ClientMsg::Command(crate::protocol::Command::ConversationStart {
                target,
                branch: None,
            }),
            None,
        )
        .await
        {
            ServerMsg::Reply(crate::protocol::Reply::ConversationStarted { id, .. }) => id,
            other => panic!("{other:?}"),
        };
        let (first_client, mut first_replies) = mpsc::channel(8);
        s.daemon.handle(Ev::Connected(191, first_client, false, crate::protocol::Surface::Terminal, true));
        let (second_client, mut second_replies) = mpsc::channel(8);
        s.daemon.handle(Ev::Connected(192, second_client, false, crate::protocol::Surface::Terminal, true));
        s.daemon
            .conversation_send(191, first, generation, 1, "Synthetic first".into(), Default::default())
            .unwrap();
        s.daemon
            .conversation_send(192, second_id, 1, 1, "Synthetic second".into(), Default::default())
            .unwrap();
        let mut saves = Vec::new();
        while saves.len() < 2 {
            let event = tokio::time::timeout(Duration::from_secs(20), s.events.recv())
                .await
                .unwrap()
                .unwrap();
            if matches!(event, Ev::SessionSaved { .. }) {
                saves.push(event);
            } else {
                s.daemon.handle(event);
            }
        }
        saves.sort_by_key(|event| match event {
            Ev::SessionSaved { ticket, .. } => std::cmp::Reverse(*ticket),
            _ => unreachable!(),
        });
        for event in saves {
            s.daemon.handle(event);
        }
        assert!(matches!(
            drive_reply(&mut s, &mut first_replies).await,
            ServerMsg::Reply(crate::protocol::Reply::ConversationSent(_))
        ));
        assert!(matches!(
            drive_reply(&mut s, &mut second_replies).await,
            ServerMsg::Reply(crate::protocol::Reply::ConversationSent(_))
        ));
        assert_eq!(s.daemon.conversation_operations.len(), 2);
        s.daemon.dispose_conversation(second_id).unwrap();
        while s.daemon.conversation_runtimes.owns(second_id) {
            let event = tokio::time::timeout(Duration::from_secs(20), s.events.recv())
                .await
                .unwrap()
                .unwrap();
            s.daemon.handle(event);
        }
    })
    .catch_unwind()
    .await;
    // Drop any second provider guard before deleting its executable after a failed assertion.
    let second_id = crate::conversation::ConversationId(2);
    if s.daemon.conversation_runtimes.owns(second_id)
        && s.daemon.dispose_conversation(second_id).is_ok()
    {
        while s.daemon.conversation_runtimes.owns(second_id) {
            let event = tokio::time::timeout(Duration::from_secs(20), s.events.recv())
                .await
                .unwrap()
                .unwrap();
            s.daemon.handle(event);
        }
    }
    let pidfile = second.directory.path().join("pids");
    if tokio::task::spawn_blocking(move || pidfile.exists())
        .await
        .unwrap()
    {
        stopped(second.pids().await).await;
    }
    s.settle_background().await;
    second.cleanup().await;
    s.cleanup().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

fn claude_message(id: crate::conversation::ConversationId, generation: u64, operation: u64, send_anyway: bool) -> crate::protocol::ClientMsg {
    crate::protocol::ClientMsg::Command(crate::protocol::Command::ConversationSend {
        id,
        generation,
        operation,
        text: "hello fake Claude".into(),
        choice: None,
        send_anyway,
    })
}

/// The chat started again on its own session, as a person's next message does for a stopped one.
async fn resumed(session: &mut TestSession, client: u64, id: crate::conversation::ConversationId) -> u64 {
    let generation = session.daemon.conversations.iter().find(|c| c.id == id).unwrap().generation;
    let start = crate::protocol::ClientMsg::Command(crate::protocol::Command::ConversationStart {
        target: crate::conversation::StartTarget::Conversation { id, generation },
        branch: None,
    });
    match exchange(session, client, start, None).await {
        ServerMsg::Reply(crate::protocol::Reply::ConversationStarted { generation, .. }) => generation,
        other => panic!("{other:?}"),
    }
}

async fn let_claude_work(executable: PathBuf) {
    tokio::task::spawn_blocking(move || std::fs::write(executable.with_extension("scenario"), "").unwrap()).await.unwrap();
}

/// An agent that dies before any of the message reached it leaves no doubt about the message: the
/// person is told why, and the same message goes out once the agent works again.
#[tokio::test]
async fn a_message_that_never_reached_its_agent_says_why_and_can_be_sent_again() {
    let mut session = conversation_fixture("conversation-dies-starting").await;
    let outcome = AssertUnwindSafe(async {
        let (executable, id, generation) = start_claude_chat(&mut session, 700, "dies-starting").await;
        let refused = exchange(&mut session, 701, claude_message(id, generation, 1, false), None).await;
        let ServerMsg::Error(reason) = &refused else { panic!("{refused:?}") };
        assert!(reason.contains("Claude said: Invalid API key"), "{reason}");
        assert!(reason.contains("Claude Code ended") && reason.contains("(E-"), "{reason}");
        assert!(session.daemon.conversation_operations.is_empty(), "nothing is unsure about a message that never left");
        handle_until(&mut session, "the chat stops", |daemon| !daemon.conversation_runtimes.owns(id)).await;

        let_claude_work(executable).await;
        let generation = resumed(&mut session, 702, id).await;
        let sent = exchange(&mut session, 703, claude_message(id, generation, 1, false), None).await;
        assert!(matches!(sent, ServerMsg::Reply(crate::protocol::Reply::ConversationSent(_))), "{sent:?}");
    })
    .catch_unwind()
    .await;
    session.cleanup().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

/// An agent that dies while starting is started once more before anyone is told: the message had
/// not left, so it goes exactly once.
#[tokio::test]
async fn an_agent_that_dies_while_starting_is_started_once_more_with_the_message() {
    let mut session = conversation_fixture("conversation-dies-starting-once").await;
    let outcome = AssertUnwindSafe(async {
        let (executable, id, generation) = start_claude_chat(&mut session, 705, "dies-starting-once").await;
        let sent = exchange(&mut session, 706, claude_message(id, generation, 1, false), None).await;
        assert!(matches!(sent, ServerMsg::Reply(crate::protocol::Reply::ConversationSent(_))), "{sent:?}");
        let log = tokio::fs::read_to_string(executable.with_extension("log")).await.unwrap();
        let count = |kind: &str| log.lines().filter(|line| line.starts_with(kind)).count();
        assert_eq!((count("start "), count("message ")), (2, 1), "{log}");
    })
    .catch_unwind()
    .await;
    session.cleanup().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

/// A message that may have arrived holds the chat until a person says to send anyway. Nobody else may.
#[tokio::test]
async fn only_a_person_may_send_past_a_message_that_may_have_arrived() {
    let mut session = conversation_fixture("conversation-dies-with-message").await;
    let outcome = AssertUnwindSafe(async {
        let (executable, id, generation) = start_claude_chat(&mut session, 710, "dies-with-the-message").await;
        let failed = exchange(&mut session, 711, claude_message(id, generation, 1, false), None).await;
        assert!(matches!(&failed, ServerMsg::Error(reason) if reason.contains("Segmentation fault")), "{failed:?}");
        handle_until(&mut session, "the chat stops", |daemon| !daemon.conversation_runtimes.owns(id)).await;

        let_claude_work(executable).await;
        let generation = resumed(&mut session, 712, id).await;
        let held = exchange(&mut session, 713, claude_message(id, generation, 2, false), None).await;
        assert!(matches!(&held, ServerMsg::Error(reason) if reason.contains("remains uncertain")), "{held:?}");
        let daemons_own = session.daemon.conversation_send(
            super::super::commands::DAEMON_REQUESTER,
            id,
            generation,
            2, "hello fake Claude".into(),
            super::super::commands::SendChoice { send_anyway: true, ..Default::default() },
        );
        assert!(daemons_own.is_err_and(|error| error.to_string().contains("remains uncertain")), "the daemon never resends by itself");

        let sent = exchange(&mut session, 714, claude_message(id, generation, 2, true), None).await;
        assert!(matches!(sent, ServerMsg::Reply(crate::protocol::Reply::ConversationSent(_))), "{sent:?}");
    })
    .catch_unwind()
    .await;
    session.cleanup().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

/// A second message sent while the first is still on its way waits its turn: the first one's fate
/// is not in doubt, it is only not answered yet. An agent that takes seconds to start made every
/// quick second message fail.
#[tokio::test]
async fn a_message_sent_while_another_is_on_its_way_waits_behind_it() {
    let mut session = conversation_fixture("conversation").await;
    let outcome = AssertUnwindSafe(async {
        let (id, generation) = create(&mut session).await;
        let (client, mut replies) = mpsc::channel(8);
        session.daemon.handle(Ev::Connected(720, client, false, crate::protocol::Surface::Terminal, true));
        session.daemon.conversation_send(720, id, generation, 1, "Synthetic first".into(), Default::default()).unwrap();
        session.daemon.conversation_send(720, id, generation, 2, "Synthetic second".into(), Default::default()).unwrap();
        let queued = drive_reply(&mut session, &mut replies).await;
        assert!(matches!(queued, ServerMsg::Reply(crate::protocol::Reply::ConversationQueued(ref q)) if q.operation == 2), "{queued:?}");
        let sent = drive_reply(&mut session, &mut replies).await;
        assert!(matches!(sent, ServerMsg::Reply(crate::protocol::Reply::ConversationSent(ref r)) if r.operation == 1), "{sent:?}");
    })
    .catch_unwind()
    .await;
    session.cleanup().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

/// Makes a conversation whose first message was left in doubt, then runs it as a Claude chat on its
/// next generation, with `rows` as the session's transcript (none: no file).
async fn doubted_claude_chat(rows: Option<&str>) -> (TestSession, crate::conversation::ConversationId) {
    // The fake agent that drops its connection after taking a message, which leaves it in doubt.
    let mut s = conversation_fixture("conversation-disconnect").await;
    let (id, generation) = create(&mut s).await;
    let reply = exchange(
        &mut s,
        120,
        crate::protocol::ClientMsg::Command(crate::protocol::Command::ConversationSend {
            id,
            generation,
            operation: 1,
            text: "Synthetic uncertain prompt".into(),
            choice: None,
            send_anyway: false,
        }),
        None,
    )
    .await;
    assert!(matches!(reply, ServerMsg::Error(_)));
    assert_eq!(s.daemon.conversation_operations[0].receipt.delivery, crate::conversation::Delivery::SubmissionUncertain);
    let root = crate::daemon::persist::scratch_dir_for_this_thread();
    let cwd = root.join("work");
    std::fs::create_dir_all(&cwd).unwrap();
    let record = s.daemon.conversations.iter_mut().find(|c| c.id == id).unwrap();
    let settings = record.settings.as_mut().unwrap();
    settings.provider = crate::conversation::Provider::Claude;
    settings.config_root = std::fs::canonicalize(&root).unwrap();
    settings.cwd = std::fs::canonicalize(&cwd).unwrap();
    record.generation += 1;
    if let Some(rows) = rows {
        let path = super::claude::transcript_path(&settings.config_root, &settings.cwd, &record.binding.session_id).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, rows).unwrap();
    }
    (s, id)
}

const DOUBTED: &str = "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"Synthetic uncertain prompt\"}]}}\n";

#[tokio::test]
async fn a_message_an_earlier_claude_runtime_left_in_doubt_is_settled_by_its_transcript() {
    for (name, rows) in [("arrived", DOUBTED), ("absent", "{\"type\":\"queue-operation\"}\n")] {
        let (mut s, id) = doubted_claude_chat(Some(rows)).await;
        s.daemon.settle_earlier_delivery(id);
        assert!(s.daemon.conversation_operations.is_empty(), "{name}: nothing is left in doubt");
        s.cleanup().await;
    }
}

#[tokio::test]
async fn a_message_stays_in_doubt_when_the_transcript_cannot_say() {
    let (mut s, id) = doubted_claude_chat(None).await;
    s.daemon.settle_earlier_delivery(id);
    assert_eq!(s.daemon.conversation_operations.len(), 1, "no transcript, so nothing is decided");
    s.cleanup().await;
}

#[tokio::test]
async fn a_message_sent_to_the_current_runtime_is_never_settled_from_a_transcript() {
    let (mut s, id) = doubted_claude_chat(Some(DOUBTED)).await;
    s.daemon.conversations.iter_mut().find(|c| c.id == id).unwrap().generation -= 1;
    s.daemon.settle_earlier_delivery(id);
    assert_eq!(s.daemon.conversation_operations.len(), 1, "its process may still be writing");
    s.cleanup().await;
}
