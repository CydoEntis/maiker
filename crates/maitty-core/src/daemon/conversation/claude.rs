use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::codec::{FramedRead, FramedWrite, LinesCodec};

use crate::conversation::TurnChoice;
use maitty_provider::ProviderEvent;
use maitty_provider_claude::approvals::approval_request;
use maitty_provider_claude::{
    BackgroundTask, MAX_FRAME_BYTES, MAX_PENDING_TOOLS, MAX_UNKNOWN_KIND_CHARS, OutputFrame, TurnProjector,
    CliTag, check_cli, command_arguments_for_turn, parse_output_frame, session_id, task_notification_text,
};

/// Skip an output frame Claude Code added after this adapter was written. It asks for nothing,
/// so the turn goes on; the log says what was skipped, so a frame worth showing can be added.
fn log_unknown_frame(kind: &str) {
    tracing::warn!(kind = %kind, "skipped a Claude Code output frame this adapter does not know");
}

/// The answer to a control request this adapter cannot read: an error, so nothing is granted.
fn unsupported_control_response(request_id: &str, subtype: &str) -> Value {
    serde_json::json!({
        "type": "control_response",
        "response": {
            "subtype": "error",
            "request_id": request_id,
            "error": format!("Maiker's chat does not support the '{subtype}' control request"),
        }
    })
}

const STDERR_CHUNK_BYTES: usize = 8192;
const PROCESS_EXIT_TIMEOUT: Duration = Duration::from_secs(2);
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(30);
const INITIALIZE_REQUEST_ID: &str = "claude-initialize";
/// How long a process started for the next message waits for it before it is stopped: long
/// enough to read a reply and write the next message, short enough that idle chats do not each
/// hold a Claude Code process.
const WARM_IDLE_LIMIT: Duration = Duration::from_secs(10 * 60);
/// How long a process kept for its background tasks waits for them before it is closed, which
/// ends them: a task that runs this long is stuck, and the process holds its memory.
const BACKGROUND_TIME_LIMIT: Duration = Duration::from_secs(2 * 60 * 60);

struct Client {
    process: super::process::OwnedChild,
    /// `None` once closed.
    input: Option<FramedWrite<tokio::process::ChildStdin, LinesCodec>>,
    output: FramedRead<tokio::process::ChildStdout, LinesCodec>,
    stderr_task: Option<tokio::task::JoinHandle<std::io::Result<()>>>,
    usage: maitty_provider_claude::UsageReader,
    /// What the latest frame said was used.
    reported: Option<maitty_provider::SessionUsage>,
}

impl Client {
    async fn spawn(
        executable: &Path,
        cwd: &Path,
        config_root: &Path,
        environment: &[(OsString, OsString)],
        identity: &crate::protocol::StructuredIdentity,
        arguments: &[OsString],
    ) -> std::result::Result<Self, super::transport::StartupFailure> {
        let mut command = Command::new(executable);
        command
            .env_clear()
            .envs(environment.iter().filter_map(|(key, value)| {
                let name = key.to_string_lossy();
                (!crate::ipc::is_identity_env(&name) && !name.eq_ignore_ascii_case("CODEX_HOME"))
                    .then_some((key, value))
            }))
            .env("CLAUDE_CONFIG_DIR", config_root)
            .env_remove("CLAUDECODE")
            .args(arguments)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        super::transport::identify(&mut command, identity);
        crate::proc::quiet(&mut command);
        let mut process = super::process::OwnedChild::spawn(command)
            .await
            .map_err(|failure| {
                super::transport::StartupFailure::spawn(failure, "Launch Claude Code CLI")
            })?;
        let (Some(stdin), Some(stdout), Some(stderr)) = (
            process.child.stdin.take(),
            process.child.stdout.take(),
            process.child.stderr.take(),
        ) else {
            return Err(super::transport::StartupFailure::dispose(
                process,
                anyhow::anyhow!("Claude Code CLI pipes are unavailable"),
            )
            .await);
        };
        let stderr_task = tokio::spawn(discard_stderr(stderr));
        Ok(Self {
            process,
            input: Some(FramedWrite::new(
                stdin,
                LinesCodec::new_with_max_length(MAX_FRAME_BYTES),
            )),
            output: FramedRead::new(stdout, LinesCodec::new_with_max_length(MAX_FRAME_BYTES)),
            stderr_task: Some(stderr_task),
            usage: Default::default(),
            reported: None,
        })
    }

    async fn write(&mut self, value: &Value) -> Result<()> {
        self.input
            .as_mut()
            .context("Claude Code input is already closed")?
            .send(serde_json::to_string(value)?)
            .await
            .context("Write Claude Code stream input")
    }

    async fn next(&mut self) -> Result<OutputFrame> {
        let line = self
            .output
            .next()
            .await
            .context("Claude Code stdout closed before a complete frame")?
            .context("Read Claude Code stream frame")
            .map_err(|_| anyhow::anyhow!("Claude Code stream frame is invalid or too large"))?;
        self.reported = self.usage.read(&line);
        parse_output_frame(&line)
    }

    async fn initialize(&mut self, expected_session: &str) -> Result<()> {
        self.request_initialize().await?;
        self.initialized(expected_session).await
    }

    async fn request_initialize(&mut self) -> Result<()> {
        self.write(&serde_json::json!({
            "type":"control_request",
            "request_id":INITIALIZE_REQUEST_ID,
            "request":{"subtype":"initialize","hooks":null}
        }))
        .await
    }

    async fn initialized(&mut self, expected_session: &str) -> Result<()> {
        tokio::time::timeout(INITIALIZE_TIMEOUT, async {
            loop {
                match self.next().await? {
                    OutputFrame::Initialized { session_id } => {
                        anyhow::ensure!(
                            session_id == expected_session,
                            "Claude initialized a different session than the requested identity"
                        );
                    }
                    OutputFrame::ControlResponse { response } => {
                        anyhow::ensure!(
                            response.get("request_id").and_then(Value::as_str)
                                == Some(INITIALIZE_REQUEST_ID)
                                && response.get("subtype").and_then(Value::as_str) != Some("error"),
                            "Claude Code rejected adapter initialization"
                        );
                        return Ok(());
                    }
                    OutputFrame::Other | OutputFrame::Limits(_) => {}
                    OutputFrame::Unknown { kind } => log_unknown_frame(&kind),
                    _ => {
                        bail!("Claude Code sent an unexpected frame during adapter initialization")
                    }
                }
            }
        })
        .await
        .context("Claude Code initialization timed out")?
    }

    async fn stop(&mut self) -> Result<()> {
        if let Some(mut input) = self.input.take() {
            SinkExt::<String>::close(&mut input)
                .await
                .context("Close Claude Code input")?;
            // Shutting a child's stdin down does not close it (a no-op on Unix); only dropping the
            // pipe ends Claude Code's input, so it exits on its own instead of being killed.
            drop(input);
        }
        let _ = tokio::time::timeout(PROCESS_EXIT_TIMEOUT, self.process.child.wait()).await;
        self.process
            .stop()
            .await
            .context("Dispose Claude Code process tree")?;
        if let Some(stderr_task) = self.stderr_task.take() {
            stderr_task
                .await
                .context("Join Claude Code stderr reader")?
                .context("Read Claude Code stderr")?;
        }
        Ok(())
    }
}

async fn discard_stderr(mut stderr: impl AsyncRead + Unpin) -> std::io::Result<()> {
    let mut chunk = [0; STDERR_CHUNK_BYTES];
    while stderr.read(&mut chunk).await? != 0 {}
    Ok(())
}

/// A `claude` process started for the conversation's next message once a turn has ended, so the
/// message does not wait on Claude Code's start-up (node, settings, MCP servers, the transcript).
/// It has been asked to initialize and sent nothing of the conversation, so stopping it loses
/// nothing. Its output is read only once a message is handed to it, so until then it cannot
/// change status.
struct Warm {
    client: Client,
    /// The exact arguments it was started with; a message that needs others gets a new process.
    arguments: Vec<OsString>,
    /// Claude Code reads the transcript once, at start-up, and only touches its time while it
    /// waits. A transcript that has grown since (the session resumed elsewhere) means this
    /// process would answer without those turns.
    transcript: PathBuf,
    transcript_length: u64,
    /// When it is stopped to free its memory if no message has come.
    expires: tokio::time::Instant,
}

/// Where Claude Code keeps this session's transcript. `None` for a session id that is not a plain
/// file name, so no path outside the folder is ever looked at.
pub(super) fn transcript_path(config_root: &Path, cwd: &Path, session: &str) -> Option<PathBuf> {
    (!session.is_empty() && session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then(
        || {
            config_root
                .join("projects")
                .join(super::saved::claude_folder_name(&super::saved::real_folder(cwd)))
                .join(format!("{session}.jsonl"))
        },
    )
}

async fn transcript_length(transcript: &Path) -> std::io::Result<u64> {
    let transcript = transcript.to_path_buf();
    tokio::task::spawn_blocking(move || std::fs::metadata(transcript).map(|metadata| metadata.len()))
        .await
        .map_err(std::io::Error::other)?
}

/// Starts the process for the next message. Without a transcript to check it against, none is
/// started: the message then starts its own, as before.
async fn prewarm(
    launch: &super::transport::Launch,
    settings: &crate::conversation::LaunchSettings,
    transcript: Option<&Path>,
    identity: &crate::protocol::StructuredIdentity,
    arguments: Vec<OsString>,
) -> Option<Warm> {
    let transcript = transcript?.to_path_buf();
    let transcript_length = match transcript_length(&transcript).await {
        Ok(length) => length,
        Err(error) => {
            tracing::debug!(%error, "Claude transcript cannot be checked; the next message starts its own process");
            return None;
        }
    };
    let (_, executable, cwd) = launch.paths();
    let mut client = match Client::spawn(
        executable,
        cwd,
        &settings.config_root,
        &launch.environment,
        identity,
        &arguments,
    )
    .await
    {
        Ok(client) => client,
        Err(failure) => {
            // A process left behind is dropped here, and its guard ends its tree.
            tracing::warn!(error = %failure.error, "Claude process for the next message failed to start; the message starts its own");
            return None;
        }
    };
    if let Err(error) = client.request_initialize().await {
        retire(client, &format!("it refused initialization: {error:#}")).await;
        return None;
    }
    Some(Warm {
        client,
        arguments,
        transcript,
        transcript_length,
        expires: tokio::time::Instant::now() + WARM_IDLE_LIMIT,
    })
}

/// Hands over the waiting process when it can take this message: started with exactly these
/// arguments, not idle too long, the transcript unchanged, initialized and still running. Any
/// other is stopped, and the caller starts a new one.
async fn take_warm(
    warm: &mut Option<Warm>,
    arguments: &[OsString],
    session: &str,
) -> Option<Client> {
    let mut warm = warm.take()?;
    let unusable = if warm.arguments != arguments {
        "the message needs other launch arguments".to_owned()
    } else if tokio::time::Instant::now() >= warm.expires {
        "it waited too long for a message".to_owned()
    } else {
        match transcript_length(&warm.transcript).await {
            Ok(length) if length != warm.transcript_length => {
                "the transcript changed since it started".to_owned()
            }
            Err(error) => format!("the transcript cannot be checked: {error}"),
            Ok(_) => match warm.client.initialized(session).await {
                Err(error) => format!("it did not initialize: {error:#}"),
                // Its answers can still be buffered after it died; a dead one is never handed on.
                Ok(()) => match warm.client.process.child.try_wait() {
                    Ok(None) => return Some(warm.client),
                    Ok(Some(status)) => format!("it exited ({status})"),
                    Err(error) => format!("its state cannot be read: {error}"),
                },
            },
        }
    };
    retire(warm.client, &unusable).await;
    None
}

/// Resolves when the waiting process has to go: its idle time is up, or it exited.
async fn expired(warm: &mut Option<Warm>) -> String {
    let Some(warm) = warm else {
        return std::future::pending().await;
    };
    tokio::select! {
        () = tokio::time::sleep_until(warm.expires) => "it waited too long for a message".to_owned(),
        status = warm.client.process.child.wait() => match status {
            Ok(status) => format!("it exited ({status})"),
            Err(error) => format!("its exit cannot be read: {error}"),
        },
    }
}

/// Stops a waiting process that will not be used.
async fn retire(mut client: Client, reason: &str) {
    tracing::debug!(reason, "Stopping the Claude process started for the next message");
    if let Err(error) = client.stop().await {
        // The client is dropped next, and its guard ends the process tree.
        tracing::warn!(error = %format!("{error:#}"), "Claude process started for the next message did not stop cleanly");
    }
}

/// A conversation's process kept after its turn because tasks it started still run in the
/// background (helpers, background commands): closing its input would end them. Claude Code says
/// when each ends and then starts a turn of its own to read the news; the person's next message
/// is written to it too when it needs no other launch arguments. It is closed once nothing runs.
struct Lingering {
    client: Client,
    /// The arguments the next message would start a process with.
    arguments: Vec<OsString>,
    tasks: Vec<BackgroundTask>,
    expires: tokio::time::Instant,
}

/// What became of the kept process after one of its frames.
enum Tended {
    // Boxed: the process is far larger than the other outcomes.
    Kept(Box<Lingering>),
    /// It was closed. `prewarm` holds the next message's arguments when it closed because its tasks
    /// were done, so a process can wait for that message as after any turn.
    Closed { prewarm: Option<Vec<OsString>> },
    Failed(anyhow::Error),
}

/// The next frame of the kept process, or `None` once it waited past the time limit.
async fn next_lingering(lingering: &mut Option<Lingering>) -> Option<Result<OutputFrame>> {
    let Some(kept) = lingering else {
        return std::future::pending().await;
    };
    tokio::select! {
        () = tokio::time::sleep_until(kept.expires) => None,
        frame = kept.client.next() => Some(frame),
    }
}

/// Says in the chat that tasks were stopped because their process was closed, in the words Claude
/// Code uses when a task ends, so each shows as stopped rather than as still running.
async fn report_stopped(
    tasks: &[BackgroundTask],
    session: &str,
    owner: super::runtime::Owner,
    events: &tokio::sync::mpsc::Sender<crate::daemon::Ev>,
) {
    if tasks.is_empty() {
        return;
    }
    let (turn_id, item) = match (session_id(), session_id()) {
        (Ok(turn_id), Ok(item)) => (turn_id, item),
        (Err(error), _) | (_, Err(error)) => {
            tracing::warn!(error = %format!("{error:#}"), "Could not say in the chat that background tasks were stopped");
            return;
        }
    };
    let turn = TurnProjector::unprompted(session.to_owned(), turn_id);
    let text = tasks
        .iter()
        .map(|task| task_notification_text(&task.id, Some(task), "stopped", None))
        .collect::<Vec<_>>()
        .join("\n");
    for event in turn.begin().into_iter().chain(turn.note(item, text)).chain(turn.close()) {
        if let Err(error) = super::runtime::emit(events, owner, super::runtime::Payload::Event(event)).await {
            tracing::warn!(error = %format!("{error:#}"), "Could not say in the chat that background tasks were stopped");
            return;
        }
    }
}

/// Closes the kept process before its tasks are done, which ends them, and says so in the chat.
async fn close_lingering(
    kept: Lingering,
    reason: &str,
    session: &str,
    owner: super::runtime::Owner,
    events: &tokio::sync::mpsc::Sender<crate::daemon::Ev>,
) {
    tracing::info!(reason, tasks = kept.tasks.len(), "Closing the Claude process kept for background tasks");
    report_stopped(&kept.tasks, session, owner, events).await;
    let mut client = kept.client;
    if let Err(error) = client.stop().await {
        // The client is dropped next, and its guard ends the process tree.
        tracing::warn!(error = %format!("{error:#}"), "Claude process kept for background tasks did not stop cleanly");
    }
}

/// Closes the kept process once nothing runs in it; until then it is kept.
async fn settle(kept: Box<Lingering>) -> Tended {
    if !kept.tasks.is_empty() {
        return Tended::Kept(kept);
    }
    let Lingering { mut client, arguments, .. } = *kept;
    match client.stop().await {
        Ok(()) => Tended::Closed { prewarm: Some(arguments) },
        Err(error) => Tended::Failed(error.context("Claude process cleanup failed")),
    }
}

/// Handles what the kept process says between the person's messages: its task list, a task's end
/// (read in a turn Claude starts itself), or a turn it starts for news it already had.
async fn tend(
    mut kept: Box<Lingering>,
    outcome: Option<Result<OutputFrame>>,
    channels: &mut Channels<'_>,
) -> Tended {
    let (session, owner, events) = (channels.session, channels.owner, channels.events);
    let frame = match outcome {
        None => {
            close_lingering(*kept, "its background tasks ran past the time limit", session, owner, events).await;
            return Tended::Closed { prewarm: None };
        }
        Some(Err(error)) => {
            // The next message starts a new process, as after any turn.
            tracing::warn!(error = %format!("{error:#}"), "Claude process kept for background tasks stopped");
            report_stopped(&kept.tasks, session, owner, events).await;
            retire(kept.client, "it stopped while it ran background tasks").await;
            return Tended::Closed { prewarm: None };
        }
        Some(Ok(frame)) => frame,
    };
    let (note, first) = match frame {
        OutputFrame::BackgroundTasks(listed) => {
            kept.tasks = listed;
            return settle(kept).await;
        }
        OutputFrame::TaskEnded { task_id, status, report } => {
            let text = task_notification_text(&task_id, kept.tasks.iter().find(|task| task.id == task_id), &status, report.as_deref());
            (Some(text), None)
        }
        frame @ OutputFrame::MessageStarted { .. } => (None, Some(frame)),
        OutputFrame::ControlRequest { request_id, request } => {
            // A background helper asking for a tool while no turn is open has nobody to ask:
            // it is refused, never granted, and the helper is told why.
            let subtype: String = request.get("subtype").and_then(Value::as_str).unwrap_or_default().chars().take(MAX_UNKNOWN_KIND_CHARS).collect();
            tracing::warn!(conversation = owner.conversation.0, subtype = %subtype, "refused a Claude request made between turns");
            let answer = if subtype == "can_use_tool" {
                serde_json::json!({"type":"control_response","response":{"subtype":"success","request_id":request_id,"response":{"behavior":"deny","message":"The person can't be asked while the chat is between turns. Finish without this tool, or report what you need."}}})
            } else {
                unsupported_control_response(&request_id, &subtype)
            };
            return match kept.client.write(&answer).await {
                Ok(()) => Tended::Kept(kept),
                Err(error) => Tended::Failed(error),
            };
        }
        OutputFrame::Unknown { kind } => {
            log_unknown_frame(&kind);
            return Tended::Kept(kept);
        }
        OutputFrame::Limits(limits) => {
            return match super::runtime::emit(events, owner, super::runtime::Payload::Limits(limits)).await {
                Ok(()) => Tended::Kept(kept),
                Err(error) => Tended::Failed(error),
            };
        }
        _ => return Tended::Kept(kept),
    };
    let turn_id = match session_id() {
        Ok(turn_id) => turn_id,
        Err(error) => return Tended::Failed(error),
    };
    let mut projector = TurnProjector::unprompted(session.to_owned(), turn_id.clone());
    let mut opened = projector.begin();
    if let Some(text) = note {
        match session_id() {
            Ok(item) => opened.extend(projector.note(item, text)),
            Err(error) => return Tended::Failed(error),
        }
    }
    if let Some(frame) = first {
        match projector.project(frame) {
            Ok(projected) => opened.extend(projected),
            Err(error) => return Tended::Failed(error),
        }
    }
    for event in opened {
        if let Err(error) = super::runtime::emit(events, owner, super::runtime::Payload::Event(event)).await {
            return Tended::Failed(error);
        }
    }
    match drive_turn(channels, &mut kept.client, &mut projector, &turn_id, None, &mut kept.tasks).await {
        Ok(()) => settle(kept).await,
        Err(TurnFailure::Active { error, .. } | TurnFailure::BeforeStart { error, .. }) => Tended::Failed(error),
        Err(TurnFailure::Startup { failure, .. }) => Tended::Failed(failure.error),
    }
}

pub(super) async fn run(
    launch: super::transport::Launch,
    owner: super::runtime::Owner,
    identity: crate::protocol::StructuredIdentity,
    events: tokio::sync::mpsc::Sender<crate::daemon::Ev>,
    mut stop: tokio::sync::mpsc::Receiver<()>,
    mut requests: tokio::sync::mpsc::Receiver<super::runtime::Command>,
) {
    // A person may change the permissions while the chat runs; each turn's process starts with them.
    let Some(mut settings) = launch.settings().cloned() else {
        let _ = super::runtime::emit(
            &events,
            owner,
            super::runtime::Payload::Terminated {
                failure: Some("Claude launch settings are missing".into()),
                reaped: true,
            },
        )
        .await;
        return;
    };
    let (session, mut awaiting_first_message) = match &launch.identity {
        super::transport::LaunchIdentity::Pending(pending) => (
            pending.thread_id.clone().map_or_else(session_id, Ok),
            pending.thread_id.is_none(),
        ),
        super::transport::LaunchIdentity::Existing(conversation) => (
            Ok(conversation.binding.session_id.clone()),
            conversation.awaiting_first_user_message,
        ),
    };
    let session = match session {
        Ok(session) => session,
        Err(error) => {
            let _ = super::runtime::emit(
                &events,
                owner,
                super::runtime::Payload::Terminated {
                    failure: Some(format!("{error:#}")),
                    reaped: true,
                },
            )
            .await;
            return;
        }
    };
    if super::runtime::emit(&events, owner, super::runtime::Payload::Ready)
        .await
        .is_err()
    {
        return;
    }

    let transcript = transcript_path(&settings.config_root, launch.paths().2, &session);
    let mut warm: Option<Warm> = None;
    let mut lingering: Option<Lingering> = None;
    loop {
        tokio::select! {
            biased;
            _ = stop.recv() => {
                if let Some(kept) = &lingering {
                    report_stopped(&kept.tasks, &session, owner, &events).await;
                }
                // At most one of them holds a process.
                let cleanup = match (warm.take().map(|warm| warm.client), lingering.take().map(|kept| kept.client)) {
                    (Some(mut client), _) | (None, Some(mut client)) => client.stop().await,
                    (None, None) => Ok(()),
                };
                let (failure, reaped) = match cleanup {
                    Ok(()) => (None, true),
                    Err(error) => (Some(format!("Claude process cleanup failed: {error:#}")), false),
                };
                let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Terminated { failure, reaped }).await;
                return;
            }
            command = requests.recv() => {
                let Some(command) = command else {
                    if let Some(warm) = warm.take() {
                        retire(warm.client, "the conversation's commands ended").await;
                    }
                    if let Some(kept) = lingering.take() {
                        close_lingering(kept, "the conversation's commands ended", &session, owner, &events).await;
                    }
                    let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Terminated { failure: Some("Claude command channel closed".into()), reaped: true }).await;
                    return;
                };
                match command.request {
                    super::runtime::Rpc::Open { .. } => {
                        let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Response {
                            token: command.token,
                            result: Ok(serde_json::json!({"thread":{"id":session}})),
                        }).await;
                    }
                    super::runtime::Rpc::ReadHistory { .. } => {
                        let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Response {
                            token: command.token,
                            result: Ok(serde_json::json!({"data":[],"nextCursor":null})),
                        }).await;
                    }
                    super::runtime::Rpc::Send { session: target, text, choice, permissions, .. } => {
                        if let Some(permissions) = permissions {
                            permissions.apply_to(&mut settings);
                        }
                        match run_turn(
                            TurnContext {
                                launch: &launch,
                                settings: &settings,
                                session: &session,
                                identity: &identity,
                                awaiting_first_message,
                                owner,
                                events: &events,
                                requests: &mut requests,
                                stop: &mut stop,
                                warm: &mut warm,
                                lingering: &mut lingering,
                            },
                            command.token,
                            Message { session: target, text, choice },
                        ).await {
                            Ok((mut client, choice, tasks)) => {
                                awaiting_first_message = false;
                                let arguments = command_arguments_for_turn(&session, true, &settings, &choice);
                                if !tasks.is_empty() {
                                    // Closing its input now would end what still runs in the background.
                                    lingering = Some(Lingering { client, arguments, tasks, expires: tokio::time::Instant::now() + BACKGROUND_TIME_LIMIT });
                                    continue;
                                }
                                if let Err(error) = client.stop().await {
                                    let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Terminated { failure: Some(format!("Claude process cleanup failed: {error:#}")), reaped: false }).await;
                                    return;
                                }
                                // Started only after the last process exited, so it loads the
                                // whole transcript; it bets the next message keeps this model and effort.
                                warm = prewarm(&launch, &settings, transcript.as_deref(), &identity, arguments).await;
                            }
                            Err(TurnFailure::BeforeStart { token, error }) => {
                                let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Response {
                                    token,
                                    result: Err(super::transport::RpcError::adapter_failure(-32000)),
                                }).await;
                                tracing::warn!(conversation = owner.conversation.0, error = %error, "Claude turn was rejected before launch");
                            }
                            Err(TurnFailure::Startup { token, failure }) => {
                                let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Response {
                                    token,
                                    result: Err(super::transport::RpcError::adapter_failure(-32000)),
                                }).await;
                                tracing::warn!(conversation = owner.conversation.0, error = %failure.error, "Claude CLI failed to start");
                                super::runtime::retain_failed_startup(failure, owner, &events, &mut stop).await;
                                return;
                            }
                            Err(TurnFailure::Active { token, error }) => {
                                if let Some(token) = token {
                                    let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Response {
                                        token,
                                        result: Err(super::transport::RpcError::adapter_failure(-32000)),
                                    }).await;
                                }
                                // The chat only says the process ended; the log keeps why.
                                tracing::warn!(conversation = owner.conversation.0, error = %format!("{error:#}"), "Claude turn ended its process");
                                let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Terminated { failure: Some(format!("{error:#}")), reaped: true }).await;
                                return;
                            }
                        }
                    }
                    super::runtime::Rpc::Answer { .. } | super::runtime::Rpc::AnswerInput { .. } | super::runtime::Rpc::Interrupt { .. } | super::runtime::Rpc::Steer { .. } => {
                        let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Response {
                            token: command.token,
                            result: Err(super::transport::RpcError::adapter_failure(-32001)),
                        }).await;
                    }
                }
            }
            outcome = next_lingering(&mut lingering) => {
                let Some(kept) = lingering.take().map(Box::new) else { continue };
                let mut channels = Channels { session: &session, owner, events: &events, requests: &mut requests, stop: &mut stop };
                match tend(kept, outcome, &mut channels).await {
                    Tended::Kept(kept) => lingering = Some(*kept),
                    Tended::Closed { prewarm: Some(arguments) } => {
                        warm = prewarm(&launch, &settings, transcript.as_deref(), &identity, arguments).await;
                    }
                    Tended::Closed { prewarm: None } => {}
                    Tended::Failed(error) => {
                        tracing::warn!(conversation = owner.conversation.0, error = %format!("{error:#}"), "Claude turn ended its process");
                        let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Terminated { failure: Some(format!("{error:#}")), reaped: true }).await;
                        return;
                    }
                }
            }
            reason = expired(&mut warm) => {
                if let Some(warm) = warm.take() {
                    retire(warm.client, &reason).await;
                }
            }
        }
    }
}

/// Runs `claude --version` and `claude --help` the way a chat's own process runs, and decides from
/// them whether a chat can run on this binary (`check_cli`). Called when a chat is admitted, so a
/// refusal leaves no conversation behind.
pub(super) async fn probe_cli(
    executable: &Path,
    cwd: &Path,
    config_root: &Path,
    environment: &[(OsString, OsString)],
) -> Result<CliTag> {
    let version = cli_output(executable, "--version", cwd, config_root, environment).await?;
    let help = cli_output(executable, "--help", cwd, config_root, environment).await?;
    check_cli(&version, &help)
}

async fn cli_output(
    executable: &Path,
    argument: &str,
    cwd: &Path,
    config_root: &Path,
    environment: &[(OsString, OsString)],
) -> Result<String> {
    let mut command = tokio::process::Command::new(executable);
    command
        .arg(argument)
        .env_clear()
        .envs(
            environment
                .iter()
                .filter(|(key, _)| {
                    !crate::ipc::is_identity_env(&key.to_string_lossy())
                        && !["CODEX_HOME", "CLAUDECODE"]
                            .iter()
                            .any(|name| key.to_string_lossy().eq_ignore_ascii_case(name))
                })
                .map(|(key, value)| (key.clone(), value.clone())),
        )
        .env("CLAUDE_CONFIG_DIR", config_root)
        .current_dir(cwd)
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command
            .as_std_mut()
            .creation_flags(crate::proc::CREATE_NO_WINDOW);
    }
    let output = tokio::time::timeout(PROCESS_EXIT_TIMEOUT * 5, command.output())
        .await
        .with_context(|| format!("Claude Code `{argument}` check timed out"))?
        .with_context(|| format!("Run Claude Code `{argument}`"))?;
    anyhow::ensure!(output.status.success(), "Claude Code `{argument}` check failed");
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

enum TurnFailure {
    BeforeStart {
        token: u64,
        error: anyhow::Error,
    },
    Startup {
        token: u64,
        failure: super::transport::StartupFailure,
    },
    Active {
        token: Option<u64>,
        error: anyhow::Error,
    },
}

struct TurnContext<'a> {
    launch: &'a super::transport::Launch,
    settings: &'a crate::conversation::LaunchSettings,
    session: &'a str,
    /// Given to every process a message starts, so its tools are known as this chat.
    identity: &'a crate::protocol::StructuredIdentity,
    awaiting_first_message: bool,
    owner: super::runtime::Owner,
    events: &'a tokio::sync::mpsc::Sender<crate::daemon::Ev>,
    requests: &'a mut tokio::sync::mpsc::Receiver<super::runtime::Command>,
    stop: &'a mut tokio::sync::mpsc::Receiver<()>,
    /// Taken only once the message is known to be sendable, so a refused one leaves it waiting.
    warm: &'a mut Option<Warm>,
    /// Likewise: the process kept for background tasks, which the message goes to when it can.
    lingering: &'a mut Option<Lingering>,
}

/// A person's message for a session, with the model and effort picked for it.
struct Message {
    session: String,
    text: String,
    choice: TurnChoice,
}

async fn run_turn(
    context: TurnContext<'_>,
    token: u64,
    message: Message,
) -> std::result::Result<(Client, TurnChoice, Vec<BackgroundTask>), TurnFailure> {
    let TurnContext {
        launch,
        settings,
        session,
        identity,
        awaiting_first_message,
        owner,
        events,
        requests,
        stop,
        warm,
        lingering,
    } = context;
    let Message { session: target, text, choice } = message;
    if target != session {
        return Err(TurnFailure::BeforeStart {
            token,
            error: anyhow::anyhow!("Claude send targets a different session identity"),
        });
    }
    if text.is_empty() {
        return Err(TurnFailure::BeforeStart {
            token,
            error: anyhow::anyhow!("Claude send has no text input"),
        });
    }
    let (_, executable, cwd) = launch.paths();
    // Checked again here because the model and effort end up on a command line.
    choice
        .validate()
        .map_err(|error| TurnFailure::BeforeStart { token, error: anyhow::Error::msg(error) })?;
    let args = command_arguments_for_turn(session, !awaiting_first_message, settings, &choice);
    // The process kept for background tasks takes the message when it can, so they live on.
    let (kept_client, mut tasks) = match lingering.take() {
        Some(kept) if kept.arguments == args => (Some(kept.client), kept.tasks),
        Some(kept) => {
            close_lingering(kept, "the message needs other launch arguments", session, owner, events).await;
            (None, Vec::new())
        }
        None => (None, Vec::new()),
    };
    let mut client = match kept_client {
        Some(client) => client,
        None => match take_warm(warm, &args, session).await {
            Some(client) => client,
            None => {
                let mut client = Client::spawn(
                    executable,
                    cwd,
                    &settings.config_root,
                    &launch.environment,
                    identity,
                    &args,
                )
                .await
                .map_err(|failure| TurnFailure::Startup { token, failure })?;
                if let Err(error) = client.initialize(session).await {
                    return Err(TurnFailure::Active {
                        token: Some(token),
                        error,
                    });
                }
                client
            }
        },
    };
    let turn_id = session_id().map_err(|error| TurnFailure::Active {
        token: Some(token),
        error,
    })?;
    let user_item_id = session_id().map_err(|error| TurnFailure::Active {
        token: Some(token),
        error,
    })?;
    let mut projector = TurnProjector::new(
        session.to_owned(),
        turn_id.clone(),
        text.clone(),
        user_item_id,
    );
    if let Err(error) = client
        .write(&serde_json::json!({
            "type":"user",
            "message":{"role":"user","content":[{"type":"text","text":text}]}
        }))
        .await
    {
        return Err(TurnFailure::Active {
            token: Some(token),
            error,
        });
    }
    let mut channels = Channels { session, owner, events, requests, stop };
    drive_turn(&mut channels, &mut client, &mut projector, &turn_id, Some(token), &mut tasks).await?;
    Ok((client, choice, tasks))
}

/// What a turn talks to besides its process: the conversation's identity and channels.
struct Channels<'a> {
    session: &'a str,
    owner: super::runtime::Owner,
    events: &'a tokio::sync::mpsc::Sender<crate::daemon::Ev>,
    requests: &'a mut tokio::sync::mpsc::Receiver<super::runtime::Command>,
    stop: &'a mut tokio::sync::mpsc::Receiver<()>,
}

/// Reads one turn to its result: the person's own (`pending_token` answers their send once Claude
/// shows it took the message) or one Claude Code started itself (no token). Background tasks
/// that start or end meanwhile are kept in `tasks`, and the news of one that ended is shown in
/// the turn.
async fn drive_turn(
    channels: &mut Channels<'_>,
    client: &mut Client,
    projector: &mut TurnProjector,
    turn_id: &str,
    mut pending_token: Option<u64>,
    tasks: &mut Vec<BackgroundTask>,
) -> std::result::Result<(), TurnFailure> {
    let Channels { session, owner, events, requests, stop } = channels;
    let (session, owner, events) = (*session, *owner, *events);
    let mut approvals = BTreeMap::new();
    let mut interrupts = BTreeMap::new();
    let mut stopping = false;
    loop {
        tokio::select! {
            biased;
            _ = stop.recv() => {
                return Err(TurnFailure::Active { token: pending_token, error: anyhow::anyhow!("Claude conversation stopped during a turn") });
            }
            command = requests.recv() => {
                let Some(command) = command else {
                    return Err(TurnFailure::Active { token: pending_token, error: anyhow::anyhow!("Claude command channel closed during a turn") });
                };
                match command.request {
                    super::runtime::Rpc::Answer { request, decision, .. } => {
                        let crate::conversation::ProviderRequestId::Text(request_id) = request else {
                            return Err(TurnFailure::Active { token: pending_token, error: anyhow::anyhow!("Claude approval ID is not textual") });
                        };
                        let Some(input) = approvals.remove(&request_id) else {
                            return Err(TurnFailure::Active { token: pending_token, error: anyhow::anyhow!("Claude approval is stale") });
                        };
                        use crate::conversation::ApprovalDecision;
                        let (behavior, message) = match decision {
                            ApprovalDecision::Accept => ("allow", None),
                            ApprovalDecision::Decline => ("deny", Some("The user declined this action.")),
                            ApprovalDecision::AcceptForSession | ApprovalDecision::Cancel => return Err(TurnFailure::Active { token: pending_token, error: anyhow::anyhow!("Unsupported Claude approval decision") }),
                        };
                        let mut answer = serde_json::json!({"behavior":behavior,"updatedInput":input});
                        if let Some(message) = message { answer["message"] = Value::String(message.into()); }
                        client.write(&serde_json::json!({"type":"control_response","response":{"subtype":"success","request_id":request_id,"response":answer}}))
                            .await
                            .map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                    }
                    super::runtime::Rpc::Interrupt { session: target, turn } => {
                        if target != session || turn != turn_id {
                            return Err(TurnFailure::Active { token: pending_token, error: anyhow::anyhow!("Claude interruption targets a stale turn") });
                        }
                        let request_id = format!("interrupt-{}", command.token);
                        interrupts.insert(request_id.clone(), command.token);
                        stopping = true;
                        client.write(&serde_json::json!({"type":"control_request","request_id":request_id,"request":{"subtype":"interrupt"}}))
                            .await
                            .map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                    }
                    super::runtime::Rpc::Send { .. } => {
                        super::runtime::emit(events, owner, super::runtime::Payload::Response {
                            token: command.token,
                            result: Err(super::transport::RpcError::adapter_failure(-32001)),
                        }).await.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                    }
                    _ => return Err(TurnFailure::Active { token: pending_token, error: anyhow::anyhow!("Unsupported Claude command during an active turn") }),
                }
            }
            frame = client.next() => {
                let frame = frame.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                // Claude Code (2.1.325, 2.1.327) sends its `init` only once the message is in, after
                // the initialize answer, so the session it names is checked here too.
                if let OutputFrame::Initialized { session_id } = &frame
                    && session_id.as_str() != session
                {
                    return Err(TurnFailure::Active { token: pending_token, error: anyhow::anyhow!("Claude initialized a different session than the requested identity") });
                }
                if let OutputFrame::Unknown { kind } = &frame {
                    log_unknown_frame(kind);
                    continue;
                }
                if let Some(usage) = client.reported.take() {
                    super::runtime::emit(events, owner, super::runtime::Payload::Usage(usage)).await.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                }
                if let OutputFrame::Limits(limits) = frame {
                    super::runtime::emit(events, owner, super::runtime::Payload::Limits(limits)).await.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                    continue;
                }
                if let OutputFrame::BackgroundTasks(listed) = frame {
                    *tasks = listed;
                    continue;
                }
                if let OutputFrame::TaskEnded { task_id, status, report } = &frame {
                    let task = tasks.iter().find(|task| &task.id == task_id);
                    // Stopping a turn ends the command it was waiting on, which was never in the background.
                    if stopping && task.is_none() {
                        continue;
                    }
                    let text = task_notification_text(task_id, task, status, report.as_deref());
                    let item = session_id().map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                    for event in projector.note(item, text) {
                        super::runtime::emit(events, owner, super::runtime::Payload::Event(event)).await.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                    }
                    continue;
                }
                if let OutputFrame::ControlRequest { request_id, request } = &frame {
                    let subtype = request.get("subtype").and_then(Value::as_str).unwrap_or_default();
                    if subtype != "can_use_tool" {
                        // A request this adapter cannot read is refused, never granted: Claude
                        // gets an error answer and carries on with its turn, as it does when an
                        // SDK host lacks a handler. Ending the turn here broke every chat each
                        // time a Claude Code release added a request kind.
                        let subtype: String = subtype.chars().take(MAX_UNKNOWN_KIND_CHARS).collect();
                        tracing::warn!(conversation = owner.conversation.0, subtype = %subtype, "refused a Claude control request this adapter does not know");
                        client.write(&unsupported_control_response(request_id, &subtype))
                            .await
                            .map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                        continue;
                    }
                    let tool_name = request.get("tool_name").and_then(Value::as_str).unwrap_or_default();
                    let input = request.get("input").filter(|input| input.is_object()).cloned().unwrap_or_else(|| serde_json::json!({}));
                    if tool_name == "AskUserQuestion" {
                        client.write(&serde_json::json!({"type":"control_response","response":{"subtype":"success","request_id":request_id,"response":{"behavior":"deny","message":"Ask the user in your response; chat accepts free-text replies."}}}))
                            .await
                            .map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                        continue;
                    }
                    if approvals.len() >= MAX_PENDING_TOOLS || approvals.insert(request_id.clone(), input.clone()).is_some() {
                        return Err(TurnFailure::Active { token: pending_token, error: anyhow::anyhow!("Claude approval request queue overflow or ID reuse") });
                    }
                    let (request, command_hash) = approval_request(turn_id, request_id, request, tool_name, &input);
                    let asked = ProviderEvent::ApprovalRequested { request: Box::new(request), command_hash };
                    super::runtime::emit(events, owner, super::runtime::Payload::Event(asked)).await.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                    continue;
                }
                if let OutputFrame::ControlResponse { response } = &frame
                    && let Some(request_id) = response.get("request_id").and_then(Value::as_str)
                {
                        if let Some(token) = interrupts.remove(request_id) {
                            projector.interrupt_acknowledged();
                            super::runtime::emit(events, owner, super::runtime::Payload::Response {
                                token,
                                result: Ok(serde_json::json!({})),
                            }).await.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                        }
                        continue;
                }
                if matches!(frame, OutputFrame::Result { .. }) && pending_token.is_some() && !projector.takes_answer_as_receipt() {
                    return Err(TurnFailure::Active { token: pending_token, error: anyhow::anyhow!("Claude completed without echoing the submitted prompt; delivery is uncertain") });
                }
                let finished = matches!(frame, OutputFrame::Result { .. });
                let projected = projector.project(frame).map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                for event in projected {
                    match event {
                        // The delivery receipt answers the send itself, in the shape the
                        // daemon reads every provider's send answer in.
                        ProviderEvent::Delivered { turn } => {
                            let acknowledged = pending_token.take().context("Claude acknowledgement token was already consumed")
                                .map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                            super::runtime::emit(events, owner, super::runtime::Payload::Response {
                                token: acknowledged,
                                result: Ok(serde_json::json!({"turn":{"id":turn,"status":"inProgress","items":[]}})),
                            }).await.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                        }
                        event => {
                            super::runtime::emit(events, owner, super::runtime::Payload::Event(event))
                                .await
                                .map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                        }
                    }
                }
                if finished { return Ok(()); }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_output_frame;
    use crate::conversation::{ApprovalPolicy, LaunchSettings, Provider, Sandbox};
    use crate::conversation::TurnChoice;
    use maitty_provider_claude::{
        MAX_FRAME_BYTES, OutputFrame, command_arguments, command_arguments_for_turn,
    };
    use serde_json::json;
    use std::path::PathBuf;

    fn settings(approval_policy: ApprovalPolicy, sandbox: Sandbox) -> LaunchSettings {
        LaunchSettings {
            agent: None,
            provider: Provider::Claude,
            executable: PathBuf::from("claude"),
            config_root: PathBuf::from("config"),
            cwd: PathBuf::from("workspace"),
            model: Some("sonnet".into()),
            model_provider: None,
            approval_policy,
            sandbox,
        }
    }

    #[test]
    fn full_access_skips_claude_permission_checks_and_says_so() {
        let args = command_arguments(
            "session-1",
            false,
            &settings(ApprovalPolicy::Never, Sandbox::FullAccess),
        );
        let args: Vec<_> = args.iter().map(|arg| arg.to_string_lossy()).collect();
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--permission-mode", "bypassPermissions"])
        );
        assert!(args.iter().any(|arg| arg == "--allow-dangerously-skip-permissions"));
    }

    #[test]
    fn routes_claude_approvals_to_the_agent_sdk_stdio_channel() {
        let args = command_arguments(
            "session-1",
            false,
            &settings(ApprovalPolicy::OnRequest, Sandbox::WorkspaceWrite),
        );
        let args: Vec<_> = args.iter().map(|arg| arg.to_string_lossy()).collect();
        assert!(
            args.iter()
                .any(|argument| argument == "--permission-prompt-tool=stdio")
        );
    }

    #[test]
    fn a_picked_model_and_effort_reach_the_next_message_and_leave_permissions_alone() {
        let launch = settings(ApprovalPolicy::OnRequest, Sandbox::ReadOnly);
        let plain = command_arguments("s", true, &launch);
        let picked = command_arguments_for_turn(
            "s",
            true,
            &launch,
            &TurnChoice { model: Some("opus".into()), effort: Some("max".into()) },
        );
        let text = |args: &[std::ffi::OsString]| -> Vec<String> {
            args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect()
        };
        let (plain, picked) = (text(&plain), text(&picked));
        assert!(picked.windows(2).any(|pair| pair == ["--model", "opus"]));
        assert!(picked.windows(2).any(|pair| pair == ["--effort", "max"]));
        assert_eq!(picked.iter().filter(|arg| *arg == "--model").count(), 1);
        assert!(!plain.iter().any(|arg| arg == "--effort"));
        let without_choice = |args: &[String]| -> Vec<String> {
            let mut kept = Vec::new();
            let mut skip = false;
            for arg in args {
                if skip { skip = false; continue; }
                if arg == "--model" || arg == "--effort" { skip = true; continue; }
                kept.push(arg.clone());
            }
            kept
        };
        // Everything but the model and effort, permissions included, is identical.
        assert_eq!(without_choice(&plain), without_choice(&picked));
    }

    #[test]
    fn resume_uses_the_exact_existing_provider_session_id() {
        let args = command_arguments(
            "provider-session-exact",
            true,
            &settings(ApprovalPolicy::Never, Sandbox::WorkspaceWrite),
        );
        let args: Vec<_> = args.iter().map(|arg| arg.to_string_lossy()).collect();
        assert!(
            args.iter()
                .any(|arg| arg == "--resume=provider-session-exact")
        );
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--permission-mode", "dontAsk"])
        );
        assert!(!args.iter().any(|arg| arg == "--session-id"));
    }

    #[test]
    fn each_frame_claude_streams_is_read_with_the_identity_it_carries() {
        let request =
            json!({"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"git status"}});
        let control = json!({"type":"control_request","request_id":"request-8","request":request})
            .to_string();
        let cases = [
            (
                r#"{"type":"system","subtype":"init","session_id":"session-1"}"#,
                OutputFrame::Initialized { session_id: "session-1".into() },
            ),
            (
                r#"{"type":"stream_event","event":{"type":"message_start","message":{"id":"msg-1","model":"claude-sonnet"}}}"#,
                OutputFrame::MessageStarted { message_id: "msg-1".into(), model: "claude-sonnet".into() },
            ),
            (
                r#"{"type":"stream_event","event":{"type":"content_block_delta","index":3,"delta":{"type":"input_json_delta","partial_json":"{\"command\":"}}}"#,
                OutputFrame::ToolInputDelta { block_index: 3, partial_json: "{\"command\":".into() },
            ),
            (
                r#"{"type":"stream_event","event":{"type":"content_block_stop","index":3}}"#,
                OutputFrame::ContentBlockEnded { block_index: 3 },
            ),
            (
                r#"{"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"tool-1","name":"Bash","input":{"command":"pwd"}}}}"#,
                OutputFrame::ToolUse {
                    block_index: 1,
                    id: "tool-1".into(),
                    name: "Bash".into(),
                    input: json!({"command":"pwd"}),
                },
            ),
            // A helper's nested stream is not this conversation's.
            (
                r#"{"type":"stream_event","parent_tool_use_id":"tool-1","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"private child output"}}}"#,
                OutputFrame::Other,
            ),
            // The body of an approval request is kept whole, to answer it natively.
            (
                control.as_str(),
                OutputFrame::ControlRequest { request_id: "request-8".into(), request },
            ),
        ];
        for (line, frame) in cases {
            assert_eq!(parse_output_frame(line).unwrap(), frame, "{line}");
        }
    }

    #[test]
    fn bounds_tool_output_and_preserves_error_state() {
        let frame = json!({
            "type": "user",
            "message": {"content": [{
                "type": "tool_result",
                "tool_use_id": "tool-1",
                "content": "x".repeat(9000),
                "is_error": true
            }]}
        });
        let OutputFrame::ToolResults(results) = parse_output_frame(&frame.to_string()).unwrap()
        else {
            panic!("tool result frame was not recognized");
        };
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, "tool-1");
        assert!(results[0].is_error);
        assert!(results[0].output.ends_with("[Output truncated]"));
        assert!(results[0].output.len() < 9000);
    }

    #[test]
    fn rejects_oversized_stream_frames() {
        let frame = format!(
            "{{\"type\":\"assistant\",\"padding\":\"{}\"}}",
            "x".repeat(MAX_FRAME_BYTES)
        );
        assert!(parse_output_frame(&frame).is_err());
    }

    #[test]
    fn fails_closed_on_malformed_identity_and_unknown_frame_types() {
        assert!(
            parse_output_frame(r#"{"type":"result","session_id":"","is_error":false}"#).is_err()
        );
        assert_eq!(
            parse_output_frame(r#"{"type":"unknown_future_event"}"#).unwrap(),
            OutputFrame::Unknown { kind: "unknown_future_event".into() }
        );
    }
}
