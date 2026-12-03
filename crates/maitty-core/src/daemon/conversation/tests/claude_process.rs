//! A Claude chat's one process (`claude.rs`, `Kept`), with the scripted fake `claude`: every
//! message goes to the process that ran the last turn; a changed choice, a dead process or a
//! transcript written elsewhere gets a new one; between turns it says nothing, so it cannot change
//! status (ADR 0003); and an interrupt still reaches the turn it runs.

use super::*;
use maitty_provider::ProviderEvent;

/// Long enough for a stray event to arrive, short enough to keep the tests quick.
const QUIET: Duration = Duration::from_millis(300);

#[derive(Debug)]
struct LogLine {
    kind: String,
    pid: u32,
    arguments: String,
}

/// What the fake logged beside its executable, in order: `start`, `message` and `eof` lines.
async fn fake_log(executable: &Path) -> Vec<LogLine> {
    let path = executable.with_extension("log");
    let text = tokio::task::spawn_blocking(move || std::fs::read_to_string(path).unwrap_or_default())
        .await
        .unwrap();
    text.lines()
        .map(|line| {
            let mut parts = line.splitn(3, ' ');
            LogLine {
                kind: parts.next().unwrap().to_owned(),
                pid: parts.next().unwrap().parse().unwrap(),
                arguments: parts.next().unwrap_or_default().to_owned(),
            }
        })
        .collect()
}

fn pids(log: &[LogLine], kind: &str) -> Vec<u32> {
    log.iter().filter(|line| line.kind == kind).map(|line| line.pid).collect()
}

fn message(token: u64, model: Option<&str>) -> super::runtime::Command {
    let choice = crate::conversation::TurnChoice { model: model.map(str::to_owned), effort: None };
    super::runtime::Command { token, request: claude_message(choice) }
}

/// Reads the turn's events up to its end, and gives its id.
async fn finish_turn(received: &mut mpsc::Receiver<Ev>, owner: super::runtime::Owner) -> String {
    let mut turn = None;
    loop {
        match receive_claude_payload(received, owner).await {
            Payload::Event(ProviderEvent::TurnStarted { turn: started, .. }) => turn = Some(started),
            Payload::Event(ProviderEvent::TurnCompleted { state, .. }) => {
                assert_eq!(state, super::history::ItemState::Completed);
                return turn.expect("the turn started before it completed");
            }
            Payload::Event(_) | Payload::BackgroundAgents(_) | Payload::Response { result: Ok(_), .. } => {}
            _ => panic!("unexpected Claude turn payload"),
        }
    }
}

/// The adapter emits nothing while no turn runs: a process waiting for a message says nothing.
async fn assert_quiet(received: &mut mpsc::Receiver<Ev>) {
    assert!(
        tokio::time::timeout(QUIET, received.recv()).await.is_err(),
        "an event arrived while no turn ran"
    );
}

/// A Claude adapter whose first turn has ended and whose process waits for the next message.
struct Waiting {
    directory: crate::daemon::persist::ScratchDir,
    executable: PathBuf,
    owner: super::runtime::Owner,
    task: tokio::task::JoinHandle<()>,
    stop: mpsc::Sender<()>,
    requests: mpsc::Sender<super::runtime::Command>,
    received: mpsc::Receiver<Ev>,
    /// The chat's process, which ran the first turn.
    kept: u32,
}

impl Waiting {
    async fn new(scenario: Option<&str>) -> Self {
        let directory = crate::daemon::persist::scratch_dir();
        let (launch, owner) = claude_launch(directory.path(), scenario);
        let executable = launch.paths().1.to_path_buf();
        let (task, stop, requests, mut received) = start_claude_adapter(launch, owner).await;
        start_claude_thread(&requests, &mut received, owner).await;
        requests.send(message(3, None)).await.unwrap();
        if scenario.is_some_and(|name| name.starts_with("interrupt")) {
            interrupt(&requests, &mut received, owner).await;
        } else {
            finish_turn(&mut received, owner).await;
        }
        let log = fake_log(&executable).await;
        let started = pids(&log, "start");
        assert_eq!(started.len(), 1, "no process is started ahead: {log:?}");
        assert_eq!(pids(&log, "message"), started);
        assert!(pids(&log, "eof").is_empty(), "the process is kept after its turn: {log:?}");
        Self { directory, executable, owner, task, stop, requests, received, kept: started[0] }
    }

    /// Sends the second message and reads its turn to the end; gives the process that took it.
    async fn second_message(&mut self, model: Option<&str>) -> u32 {
        self.requests.send(message(5, model)).await.unwrap();
        finish_turn(&mut self.received, self.owner).await;
        pids(&fake_log(&self.executable).await, "message")[1]
    }

    /// Stops the adapter; the folder (with the fake's log) goes when the caller drops it.
    async fn stop(mut self) -> crate::daemon::persist::ScratchDir {
        stop_claude_adapter(self.task, self.stop, &mut self.received, self.owner).await;
        self.directory
    }
}

/// Interrupts the turn that was just sent, as Esc does, and reads it to its end.
async fn interrupt(
    requests: &mpsc::Sender<super::runtime::Command>,
    received: &mut mpsc::Receiver<Ev>,
    owner: super::runtime::Owner,
) {
    let mut turn = None;
    while turn.is_none() {
        match receive_claude_payload(received, owner).await {
            Payload::Event(ProviderEvent::TurnStarted { turn: started, .. }) => turn = Some(started),
            Payload::Event(_) | Payload::Response { result: Ok(_), .. } => {}
            _ => panic!("unexpected Claude turn payload"),
        }
    }
    // The fake answers only the interrupt it expects, `interrupt-4`.
    requests
        .send(super::runtime::Command {
            token: 4,
            request: super::runtime::Rpc::Interrupt {
                session: "fixture-session".into(),
                turn: turn.expect("the turn started"),
            },
        })
        .await
        .unwrap();
    let mut answered = false;
    loop {
        match receive_claude_payload(received, owner).await {
            Payload::Response { token: 4, result: Ok(value) } => {
                assert_eq!(value, json!({}));
                answered = true;
            }
            Payload::Event(ProviderEvent::TurnCompleted { .. }) => break,
            Payload::Event(_) | Payload::Response { result: Ok(_), .. } => {}
            _ => panic!("unexpected Claude interrupt payload"),
        }
    }
    assert!(answered, "the interrupt was answered");
}

#[tokio::test]
async fn a_tool_result_holding_a_large_picture_does_not_end_the_chat() {
    let mut chat = Waiting::new(Some("large-picture")).await;

    let second = chat.second_message(None).await;

    assert_eq!(second, chat.kept, "the process that read the picture takes the next message");
    chat.stop().await;
}

#[tokio::test]
async fn a_session_resumed_after_a_background_task_was_cut_off_takes_its_message() {
    let chat = Waiting::new(Some("resumed-cut-task")).await;

    chat.stop().await;
}

#[tokio::test]
async fn every_claude_message_goes_to_the_process_that_ran_the_last_turn() {
    let mut chat = Waiting::new(None).await;
    assert_quiet(&mut chat.received).await;

    assert_eq!(chat.second_message(None).await, chat.kept);
    assert_eq!(pids(&fake_log(&chat.executable).await, "start"), [chat.kept]);

    // Stopping the conversation stops its process by closing its input, as for any Claude process.
    let kept = chat.kept;
    let executable = chat.executable.clone();
    let directory = chat.stop().await;
    stopped(vec![kept]).await;
    let log = fake_log(&executable).await;
    assert_eq!(pids(&log, "eof"), [kept], "{log:?}");
    drop(directory);
}

#[tokio::test]
async fn permissions_changed_mid_chat_start_the_next_claude_process_with_them() {
    use crate::conversation::{ApprovalPolicy, Permissions, Sandbox};
    let mut chat = Waiting::new(None).await;

    let mut request = claude_message(Default::default());
    if let super::runtime::Rpc::Send { permissions, .. } = &mut request {
        *permissions = Some(Permissions { approval_policy: ApprovalPolicy::Never, sandbox: Sandbox::FullAccess });
    }
    chat.requests.send(super::runtime::Command { token: 5, request }).await.unwrap();
    finish_turn(&mut chat.received, chat.owner).await;
    let log = fake_log(&chat.executable).await;
    let sent_to = pids(&log, "message")[1];
    assert_ne!(sent_to, chat.kept, "the process started on the old permissions is not used: {log:?}");
    let started = log.iter().find(|line| line.kind == "start" && line.pid == sent_to).unwrap();
    assert!(started.arguments.contains("--permission-mode bypassPermissions"), "{started:?}");
    assert!(started.arguments.contains("--allow-dangerously-skip-permissions"), "{started:?}");
    assert!(pids(&log, "eof").contains(&chat.kept), "the old process was closed: {log:?}");
    // They hold for the turns after, which go to the process started with them.
    chat.requests.send(message(6, None)).await.unwrap();
    finish_turn(&mut chat.received, chat.owner).await;
    let log = fake_log(&chat.executable).await;
    assert_eq!(pids(&log, "message")[2], sent_to, "{log:?}");
    assert_eq!(pids(&log, "start").len(), 2, "{log:?}");
    chat.stop().await;
}

#[tokio::test]
async fn a_message_with_another_model_starts_a_new_claude_process() {
    let mut chat = Waiting::new(None).await;

    let sent_to = chat.second_message(Some("opus")).await;
    let log = fake_log(&chat.executable).await;
    assert_ne!(sent_to, chat.kept, "{log:?}");
    let started = log.iter().find(|line| line.kind == "start" && line.pid == sent_to).unwrap();
    assert!(started.arguments.contains("--model opus"), "{started:?}");
    assert!(pids(&log, "eof").contains(&chat.kept), "the old process was closed: {log:?}");
    chat.stop().await;
}

/// The turn the old process ended stays the last one that ended until the message's own does: a
/// turn made up for the news would show the chat as done, and run its checks, with the message out.
#[tokio::test]
async fn replacing_a_process_that_runs_a_task_says_so_in_the_turn_that_ended() {
    let mut chat = Waiting::new(Some("task-keeps-running")).await;

    chat.requests.send(message(5, Some("opus"))).await.unwrap();
    let (mut told, mut started) = (None, None);
    loop {
        match receive_claude_payload(&mut chat.received, chat.owner).await {
            Payload::Event(ProviderEvent::Item(item)) if format!("{:?}", item.content).contains("<task-id>a-task</task-id>") => {
                assert!(started.is_none(), "said before the message's turn starts");
                told = Some(item.turn);
            }
            Payload::Event(ProviderEvent::TurnStarted { turn, .. }) => {
                assert_eq!(started.replace(turn), None, "only the message starts a turn");
            }
            Payload::Event(ProviderEvent::TurnCompleted { turn, .. }) => {
                assert_eq!(Some(turn), started, "only the message's turn ends");
                break;
            }
            Payload::Event(_) | Payload::BackgroundAgents(false) | Payload::Response { result: Ok(_), .. } => {}
            _ => panic!("unexpected Claude turn payload"),
        }
    }
    let told = told.expect("the stopped task is said");
    assert_ne!(Some(&told), started.as_ref());
    assert_eq!(pids(&fake_log(&chat.executable).await, "start").len(), 2);
    // Stopping the chat ends the new process's task as well, in the turn that process ended.
    chat.stop.send(()).await.unwrap();
    loop {
        match receive_claude_payload(&mut chat.received, chat.owner).await {
            Payload::Event(ProviderEvent::Item(item)) => assert_eq!(Some(item.turn), started),
            Payload::Terminated { failure: None, reaped: true } => break,
            _ => panic!("unexpected payload as the chat stops"),
        }
    }
    chat.task.await.unwrap();
}

#[tokio::test]
async fn a_dead_waiting_claude_process_is_never_used_and_says_nothing() {
    let mut chat = Waiting::new(None).await;
    let kept = chat.kept;
    tokio::task::spawn_blocking(move || {
        let pid = sysinfo::Pid::from_u32(kept);
        let mut system = sysinfo::System::new();
        system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        assert!(system.process(pid).expect("the waiting process runs").kill());
    })
    .await
    .unwrap();
    stopped(vec![kept]).await;
    // Its end is not the conversation's: no status, no termination.
    assert_quiet(&mut chat.received).await;

    assert_ne!(chat.second_message(None).await, kept);
    chat.stop().await;
}

#[tokio::test]
async fn a_transcript_written_elsewhere_starts_a_new_claude_process() {
    let mut chat = Waiting::new(None).await;
    // The session resumed somewhere else (a terminal) while the chat waited.
    let root = std::fs::canonicalize(chat.directory.path()).unwrap();
    let transcript = root
        .join("projects")
        .join(super::saved::claude_folder_name(&root))
        .join("fixture-session.jsonl");
    let mut file = std::fs::OpenOptions::new().append(true).open(&transcript).unwrap();
    std::io::Write::write_all(&mut file, b"{\"type\":\"user\"}\n").unwrap();
    drop(file);

    assert_ne!(chat.second_message(None).await, chat.kept);
    let log = fake_log(&chat.executable).await;
    assert!(pids(&log, "eof").contains(&chat.kept), "the stale process was stopped: {log:?}");
    chat.stop().await;
}

/// Claude Code goes on writing its own housekeeping rows into the transcript after a turn ends, so a
/// longer file alone is not another program's work: replacing the process for it ended its helpers.
#[tokio::test]
async fn bookkeeping_the_process_wrote_after_its_turn_keeps_the_process() {
    let mut chat = Waiting::new(None).await;
    let root = std::fs::canonicalize(chat.directory.path()).unwrap();
    let transcript = root
        .join("projects")
        .join(super::saved::claude_folder_name(&root))
        .join("fixture-session.jsonl");
    let mut file = std::fs::OpenOptions::new().append(true).open(&transcript).unwrap();
    std::io::Write::write_all(&mut file, b"{\"type\":\"data-flow-records\"}\n{\"type\":\"tools-used\"}\n").unwrap();
    drop(file);

    assert_eq!(chat.second_message(None).await, chat.kept, "the same process takes the message");
    assert!(pids(&fake_log(&chat.executable).await, "eof").is_empty());
    chat.stop().await;
}

#[tokio::test]
async fn an_interrupt_reaches_a_later_turn_on_the_same_process() {
    let mut chat = Waiting::new(Some("interrupt")).await;

    chat.requests.send(message(5, None)).await.unwrap();
    interrupt(&chat.requests, &mut chat.received, chat.owner).await;
    let log = fake_log(&chat.executable).await;
    assert_eq!(pids(&log, "message")[1], chat.kept, "{log:?}");
    chat.stop().await;
}

#[tokio::test]
async fn the_late_end_of_a_stopped_command_starts_no_turn() {
    let mut chat = Waiting::new(Some("interrupt-late-task")).await;
    assert_quiet(&mut chat.received).await;

    chat.requests.send(message(5, None)).await.unwrap();
    interrupt(&chat.requests, &mut chat.received, chat.owner).await;
    chat.stop().await;
}
