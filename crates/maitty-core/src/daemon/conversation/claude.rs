use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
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

const PROCESS_EXIT_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a failed process is given to exit and have its last words read.
const LAST_WORDS_TIMEOUT: Duration = Duration::from_millis(500);
/// A cold start: the first run after a boot or an update, with a virus scanner reading the program.
const CLI_CHECK_TIMEOUT: Duration = Duration::from_secs(60);
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(30);
const INITIALIZE_REQUEST_ID: &str = "claude-initialize";
/// How long a chat's process waits for the next message before it is closed: an hour, so a person
/// who reads a reply and writes back finds it running, and idle chats do not each hold a Claude
/// Code process for good.
const IDLE_LIMIT: Duration = Duration::from_secs(60 * 60);
/// How long a process with background tasks waits for them before it is closed, which ends them:
/// a task that runs this long is stuck, and the process holds its memory.
const BACKGROUND_TIME_LIMIT: Duration = Duration::from_secs(2 * 60 * 60);
/// The most a transcript may have grown, and still be read for who wrote the growth. More than this
/// is the work of another program.
const MAX_BOOKKEEPING_BYTES: u64 = 4 * 1024 * 1024;
/// The transcript rows that carry the conversation. Every other row Claude Code writes (data-flow
/// records, tools used, queue operations) is its own housekeeping.
const CONVERSATION_ROW_TYPES: [&str; 2] = ["user", "assistant"];

struct Client {
    process: super::process::OwnedChild,
    /// `None` once closed.
    input: Option<FramedWrite<tokio::process::ChildStdin, LinesCodec>>,
    output: FramedRead<tokio::process::ChildStdout, LinesCodec>,
    stderr_task: Option<tokio::task::JoinHandle<std::io::Result<()>>>,
    said: super::agent_stderr::Tail,
    usage: maitty_provider_claude::UsageReader,
    /// What the latest frame said was used.
    reported: Option<maitty_provider::SessionUsage>,
    /// Every task this process has listed as running in the background. Claude Code also tells the
    /// end of a command a turn waited on, and no turn of its own follows that.
    background: BTreeSet<String>,
    /// The tasks it listed last. A process can list them before it takes its first message.
    listed: Vec<BackgroundTask>,
}

const CONFIG_ROOT: &str = "CLAUDE_CONFIG_DIR";

/// Has Claude Code read `root`. The folder it reads by itself is not named: named, even that one
/// takes the person's MCP servers and folder settings from `<root>/.claude.json` and not from the
/// `~/.claude.json` their own `claude` uses, so a chat would have none of their tools.
pub(super) fn set_config_root(command: &mut Command, root: &Path) {
    let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
    let inherited = std::env::var_os(CONFIG_ROOT).filter(|folder| !folder.is_empty());
    if is_own_root(root, home.as_deref(), inherited.is_some()) {
        command.env_remove(CONFIG_ROOT);
    } else {
        command.env(CONFIG_ROOT, root);
    }
}

/// Whether the person's own `claude` reads `root` with nothing naming it.
fn is_own_root(root: &Path, home: Option<&Path>, named: bool) -> bool {
    !named && home.is_some_and(|home| root == home.join(".claude"))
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
            .env_remove("CLAUDECODE")
            .args(arguments)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        set_config_root(&mut command, config_root);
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
        let said = super::agent_stderr::Tail::default();
        let stderr_task = tokio::spawn(said.clone().drain(stderr));
        Ok(Self {
            process,
            input: Some(FramedWrite::new(
                stdin,
                LinesCodec::new_with_max_length(MAX_FRAME_BYTES),
            )),
            output: FramedRead::new(stdout, LinesCodec::new_with_max_length(maitty_provider::MAX_OUTPUT_FRAME_BYTES)),
            stderr_task: Some(stderr_task),
            said,
            usage: Default::default(),
            reported: None,
            background: BTreeSet::new(),
            listed: Vec::new(),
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
            .map_err(frame_read_failure)?;
        self.reported = self.usage.read(&line);
        let frame = parse_output_frame(&line)?;
        if let OutputFrame::BackgroundTasks(listed) = &frame {
            self.background.extend(listed.iter().map(|task| task.id.clone()));
            self.listed.clone_from(listed);
        }
        Ok(frame)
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
                        if response.get("request_id").and_then(Value::as_str) != Some(INITIALIZE_REQUEST_ID) {
                            continue;
                        }
                        anyhow::ensure!(
                            response.get("subtype").and_then(Value::as_str) != Some("error"),
                            "Claude Code rejected adapter initialization"
                        );
                        return Ok(());
                    }
                    // Nobody can be asked before a turn is open, so it is refused, never granted.
                    OutputFrame::ControlRequest { request_id, request } => {
                        let subtype = control_subtype(&request);
                        tracing::warn!(subtype = %subtype, "refused a Claude request made while it starts");
                        self.write(&unsupported_control_response(&request_id, &subtype)).await?;
                    }
                    OutputFrame::Unknown { kind } => log_unknown_frame(&kind),
                    // Whatever else it says first (a task its last process ran was cut off, what it
                    // replays of a resumed session) is no answer to wait for.
                    _ => {}
                }
            }
        })
        .await
        .context("Claude Code initialization timed out")?
    }

    /// `error` with how the process ended and what it last said, when it ended. One that still
    /// runs gets a short wait, since its output closes a moment before it exits.
    async fn explain(&mut self, error: anyhow::Error) -> anyhow::Error {
        let Ok(Ok(status)) = tokio::time::timeout(LAST_WORDS_TIMEOUT, self.process.child.wait()).await else {
            self.said.log("Claude");
            return error;
        };
        if let Some(mut task) = self.stderr_task.take()
            && tokio::time::timeout(LAST_WORDS_TIMEOUT, &mut task).await.is_err()
        {
            // A program it started still holds the pipe: what was read so far is what there is.
            self.stderr_task = Some(task);
        }
        self.said.explain("Claude", error.context(format!("Claude Code ended ({status})")))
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

/// What a failed read of Claude Code's output says: a frame over the limit, or what the pipe
/// reported (bad text, a broken pipe), so the stopped chat names the real cause.
fn frame_read_failure(error: tokio_util::codec::LinesCodecError) -> anyhow::Error {
    match error {
        tokio_util::codec::LinesCodecError::MaxLineLengthExceeded => {
            anyhow::anyhow!("Claude Code sent a frame over the {} MB limit", maitty_provider::MAX_OUTPUT_FRAME_BYTES / (1024 * 1024))
        }
        tokio_util::codec::LinesCodecError::Io(error) => anyhow::anyhow!("Claude Code's output could not be read: {error}"),
    }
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

/// Whether what was appended to the transcript from byte `from` to `to` is only Claude Code's own
/// housekeeping. It goes on writing such rows after a turn ends, so a longer file alone does not
/// show that another program resumed the session; a conversation row, a row that cannot be read or
/// one still being written does.
async fn grew_only_by_bookkeeping(transcript: &Path, from: u64, to: u64) -> bool {
    let Some(size) = to.checked_sub(from).filter(|size| (1..=MAX_BOOKKEEPING_BYTES).contains(size)) else {
        return false;
    };
    let transcript = transcript.to_path_buf();
    let read = tokio::task::spawn_blocking(move || {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = std::fs::File::open(transcript)?;
        file.seek(SeekFrom::Start(from))?;
        let mut added = Vec::new();
        file.take(size).read_to_end(&mut added)?;
        Ok::<_, std::io::Error>(added)
    })
    .await;
    let Ok(Ok(added)) = read else { return false };
    let Some(rows) = added.strip_suffix(b"\n") else { return false };
    rows.split(|byte| *byte == b'\n').all(|row| {
        serde_json::from_slice::<Value>(row)
            .ok()
            .and_then(|row| row.get("type").and_then(Value::as_str).map(|kind| !CONVERSATION_ROW_TYPES.contains(&kind)))
            .unwrap_or(false)
    })
}

async fn transcript_length(transcript: &Path) -> std::io::Result<u64> {
    let transcript = transcript.to_path_buf();
    tokio::task::spawn_blocking(move || std::fs::metadata(transcript).map(|metadata| metadata.len()))
        .await
        .map_err(std::io::Error::other)?
}

/// A chat's Claude Code process between turns. One process takes every message of a chat, as
/// Claude Code's stream-json input does, so no message waits on its start-up (node, settings, MCP
/// servers, the transcript) and what it runs in the background lives across turns. Claude Code
/// says when a background task ends and then starts a turn of its own to read the news; those
/// turns are read here too.
struct Kept {
    client: Client,
    /// The arguments the next message would start a process with; a message that needs others
    /// gets a new process.
    arguments: Vec<OsString>,
    /// The last turn it ended.
    turn: String,
    tasks: Vec<BackgroundTask>,
    /// The session's transcript and its length when this process last ended a turn. Claude Code
    /// reads it only at start-up, so one that has grown since was written by another process (the
    /// session resumed elsewhere), and this one would answer without those turns. `None` when it
    /// cannot be read: such a process is kept for its background tasks but takes no message.
    transcript: Option<(PathBuf, u64)>,
    /// When it is closed to free its memory.
    expires: tokio::time::Instant,
}

impl Kept {
    async fn after_turn(ended: Ended, arguments: Vec<OsString>, transcript: Option<&Path>) -> Self {
        let Ended { client, turn, tasks } = ended;
        let mut kept = Self { client, arguments, turn, tasks, transcript: None, expires: tokio::time::Instant::now() };
        kept.idle(transcript).await;
        kept
    }

    /// Marks the end of a turn: the transcript now holds it, and the idle time starts again.
    async fn idle(&mut self, transcript: Option<&Path>) {
        self.transcript = match transcript {
            Some(path) => match transcript_length(path).await {
                Ok(length) => Some((path.to_path_buf(), length)),
                Err(error) => {
                    tracing::debug!(%error, "Claude transcript cannot be checked; the next message starts its own process");
                    None
                }
            },
            None => None,
        };
        self.renew();
    }

    /// A process that runs background tasks is not idle, but a task that runs past its limit is
    /// stuck, so it has a longer limit rather than none.
    fn renew(&mut self) {
        let limit = if self.tasks.is_empty() { IDLE_LIMIT } else { BACKGROUND_TIME_LIMIT };
        self.expires = tokio::time::Instant::now() + limit;
    }

    /// Why this process cannot take a message that needs `arguments`, or `None` when it can.
    async fn refusal(&mut self, arguments: &[OsString]) -> Option<String> {
        if self.arguments != arguments {
            return Some("the message needs other launch arguments".to_owned());
        }
        let Some((path, length)) = &mut self.transcript else {
            return Some("its transcript cannot be checked".to_owned());
        };
        match transcript_length(path).await {
            Ok(now) if now == *length => {}
            Ok(now) if grew_only_by_bookkeeping(path, *length, now).await => *length = now,
            Ok(_) => return Some("another program wrote to the transcript since its last turn".to_owned()),
            Err(error) => return Some(format!("the transcript cannot be checked: {error}")),
        }
        // Its answers can still be buffered after it died; a dead one is never handed a message.
        match self.client.process.child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => Some(format!("it exited ({status})")),
            Err(error) => Some(format!("its state cannot be read: {error}")),
        }
    }
}

/// What became of the kept process after one of its frames.
enum Tended {
    // Boxed: the process is far larger than the other outcomes.
    Kept(Box<Kept>),
    /// It was closed; the next message starts a new one.
    Closed,
    /// A person stopped the chat in a turn it started itself; how the process went.
    Stopped(Result<()>),
    Failed(anyhow::Error),
}

/// The next frame of the kept process, or `None` once it waited past its limit.
async fn next_kept(kept: &mut Option<Kept>) -> Option<Result<OutputFrame>> {
    let Some(kept) = kept else {
        return std::future::pending().await;
    };
    tokio::select! {
        () = tokio::time::sleep_until(kept.expires) => None,
        frame = kept.client.next() => Some(frame),
    }
}

/// Says in the chat that tasks were stopped because their process was closed, in the words Claude
/// Code uses when a task ends, so each shows as stopped rather than as still running. It is the
/// last word of `turn`, which has ended: a turn of its own would report the chat as done while the
/// message its process was closed for is still on its way.
async fn report_stopped(
    tasks: &[BackgroundTask],
    turn: &str,
    session: &str,
    owner: super::runtime::Owner,
    events: &tokio::sync::mpsc::Sender<crate::daemon::Ev>,
) {
    if tasks.is_empty() {
        return;
    }
    let item = match session_id() {
        Ok(item) => item,
        Err(error) => {
            tracing::warn!(error = %format!("{error:#}"), "Could not say in the chat that background tasks were stopped");
            return;
        }
    };
    let turn = TurnProjector::unprompted(session.to_owned(), turn.to_owned());
    let text = tasks
        .iter()
        .map(|task| task_notification_text(&task.id, Some(task), "stopped", None))
        .collect::<Vec<_>>()
        .join("\n");
    for event in turn.note(item, text) {
        if let Err(error) = super::runtime::emit(events, owner, super::runtime::Payload::Event(event)).await {
            tracing::warn!(error = %format!("{error:#}"), "Could not say in the chat that background tasks were stopped");
            return;
        }
    }
}

/// Tells the daemon whether sub agents run in the background; a background command is not one.
async fn report_agents(
    tasks: &[BackgroundTask],
    owner: super::runtime::Owner,
    events: &tokio::sync::mpsc::Sender<crate::daemon::Ev>,
) -> Result<()> {
    let running = tasks.iter().any(|task| task.agent);
    super::runtime::emit(events, owner, super::runtime::Payload::BackgroundAgents(running)).await
}

/// Closes the kept process, which ends what it runs in the background, and says so in the chat.
async fn close_kept(
    kept: Kept,
    reason: &str,
    session: &str,
    owner: super::runtime::Owner,
    events: &tokio::sync::mpsc::Sender<crate::daemon::Ev>,
) {
    // Info, not debug: closing a process ends the helpers it runs, so the log must say why.
    tracing::info!(reason, tasks = kept.tasks.len(), "Closing the chat's Claude process");
    report_stopped(&kept.tasks, &kept.turn, session, owner, events).await;
    if kept.tasks.iter().any(|task| task.agent)
        && let Err(error) = report_agents(&[], owner, events).await
    {
        tracing::warn!(error = %format!("{error:#}"), "Could not say that the chat's sub agents ended");
    }
    let mut client = kept.client;
    if let Err(error) = client.stop().await {
        // The client is dropped next, and its guard ends the process tree.
        tracing::warn!(error = %format!("{error:#}"), "the chat's Claude process did not stop cleanly");
    }
}

/// Handles what the kept process says between the person's messages: its task list, a task's end
/// (read in a turn Claude starts itself), or a turn it starts for news it already had.
async fn tend(
    mut kept: Box<Kept>,
    outcome: Option<Result<OutputFrame>>,
    transcript: Option<&Path>,
    channels: &mut Channels<'_>,
) -> Tended {
    let (session, owner, events) = (channels.session, channels.owner, channels.events);
    let frame = match outcome {
        None => {
            let reason = if kept.tasks.is_empty() { "it waited too long for a message" } else { "its background tasks ran past the time limit" };
            close_kept(*kept, reason, session, owner, events).await;
            return Tended::Closed;
        }
        Some(Err(error)) => {
            // Not the conversation's end: the next message starts a new process.
            tracing::warn!(error = %format!("{error:#}"), "the chat's Claude process stopped between turns");
            close_kept(*kept, "it stopped between turns", session, owner, events).await;
            return Tended::Closed;
        }
        Some(Ok(frame)) => frame,
    };
    let (note, first) = match frame {
        OutputFrame::BackgroundTasks(listed) => {
            kept.tasks = listed;
            kept.renew();
            if let Err(error) = report_agents(&kept.tasks, owner, events).await {
                return Tended::Failed(error);
            }
            return Tended::Kept(kept);
        }
        OutputFrame::TaskEnded { task_id, .. } if !kept.client.background.contains(&task_id) => {
            return Tended::Kept(kept);
        }
        OutputFrame::TaskEnded { task_id, status, report } => {
            let text = task_notification_text(&task_id, kept.tasks.iter().find(|task| task.id == task_id), &status, report.as_deref());
            (Some(text), None)
        }
        frame @ OutputFrame::MessageStarted { .. } => (None, Some(frame)),
        // An answer it did not stream. One with nothing to show is only the end of one that was.
        OutputFrame::Assistant { message_id, texts, tools } if !(texts.is_empty() && tools.is_empty()) => {
            (None, Some(OutputFrame::Assistant { message_id, texts, tools }))
        }
        OutputFrame::ControlRequest { request_id, request } => {
            // A background helper asking for a tool while no turn is open has nobody to ask:
            // it is refused, never granted, and the helper is told why.
            let subtype = control_subtype(&request);
            tracing::warn!(conversation = owner.conversation.0, subtype = %subtype, "refused a Claude request made between turns");
            let answer = if subtype == CAN_USE_TOOL {
                denied(&request_id, BETWEEN_TURNS)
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
        Ok(()) => {
            kept.turn = turn_id;
            kept.idle(transcript).await;
            Tended::Kept(kept)
        }
        Err(TurnFailure::Active { error, .. } | TurnFailure::BeforeStart { error, .. } | TurnFailure::Unsent { error, .. }) => {
            Tended::Failed(kept.client.explain(error).await)
        }
        Err(TurnFailure::Startup { failure, .. }) => Tended::Failed(failure.error),
        Err(TurnFailure::Stopped { .. }) => {
            report_stopped(&kept.tasks, &turn_id, session, owner, events).await;
            Tended::Stopped(kept.client.stop().await)
        }
    }
}

/// Ends the runtime of a chat a person stopped: no failure, unless its process would not go.
async fn end_stopped(cleanup: Result<()>, owner: super::runtime::Owner, events: &tokio::sync::mpsc::Sender<crate::daemon::Ev>) {
    let (failure, reaped) = match cleanup {
        Ok(()) => (None, true),
        Err(error) => (Some(format!("Claude process cleanup failed: {error:#}")), false),
    };
    let _ = super::runtime::emit(events, owner, super::runtime::Payload::Terminated { failure, reaped }).await;
}

/// What Claude is told when it asks with no turn open.
const BETWEEN_TURNS: &str = "The person can't be asked while the chat is between turns. Finish without this tool, or report what you need.";
const CAN_USE_TOOL: &str = "can_use_tool";

/// The kind of a control request, short enough for the log.
fn control_subtype(request: &Value) -> String {
    request.get("subtype").and_then(Value::as_str).unwrap_or_default().chars().take(MAX_UNKNOWN_KIND_CHARS).collect()
}

/// The answer that refuses a tool, with why, for the agent to read.
fn denied(request_id: &str, why: &str) -> Value {
    serde_json::json!({"type":"control_response","response":{"subtype":"success","request_id":request_id,"response":{"behavior":"deny","message":why}}})
}

/// Ends the runtime for a turn its process did not survive: the send's answer and the stopped
/// chat both say why.
async fn end_failed_turn(
    token: Option<u64>,
    error: anyhow::Error,
    not_sent: bool,
    owner: super::runtime::Owner,
    events: &tokio::sync::mpsc::Sender<crate::daemon::Ev>,
) {
    let reason = format!("{error:#}");
    tracing::warn!(conversation = owner.conversation.0, error = %reason, "Claude turn ended its process");
    if let Some(token) = token {
        let mut answer = super::transport::RpcError::adapter_failure(-32000).because(&reason);
        answer.not_sent = not_sent;
        let _ = super::runtime::emit(events, owner, super::runtime::Payload::Response { token, result: Err(answer) }).await;
    }
    let _ = super::runtime::emit(events, owner, super::runtime::Payload::Terminated { failure: Some(reason), reaped: true }).await;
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
    let mut kept: Option<Kept> = None;
    loop {
        tokio::select! {
            biased;
            _ = stop.recv() => {
                let cleanup = match kept.take() {
                    Some(kept) => {
                        report_stopped(&kept.tasks, &kept.turn, &session, owner, &events).await;
                        let mut client = kept.client;
                        client.stop().await
                    }
                    None => Ok(()),
                };
                end_stopped(cleanup, owner, &events).await;
                return;
            }
            command = requests.recv() => {
                let Some(command) = command else {
                    if let Some(kept) = kept.take() {
                        close_kept(kept, "the conversation's commands ended", &session, owner, &events).await;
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
                                kept: &mut kept,
                            },
                            command.token,
                            Message { session: target, text, choice },
                        ).await {
                            Ok((ended, choice)) => {
                                awaiting_first_message = false;
                                // It bets the next message keeps this model and effort.
                                let arguments = command_arguments_for_turn(&session, true, &settings, &choice);
                                kept = Some(Kept::after_turn(ended, arguments, transcript.as_deref()).await);
                            }
                            Err(TurnFailure::BeforeStart { token, error }) => {
                                let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Response {
                                    token,
                                    result: Err(super::transport::RpcError::adapter_failure(-32000).because(format!("{error:#}")).never_sent()),
                                }).await;
                                tracing::warn!(conversation = owner.conversation.0, error = %error, "Claude turn was rejected before launch");
                            }
                            Err(TurnFailure::Startup { token, failure }) => {
                                let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Response {
                                    token,
                                    result: Err(super::transport::RpcError::adapter_failure(-32000).because(format!("{:#}", failure.error)).never_sent()),
                                }).await;
                                tracing::warn!(conversation = owner.conversation.0, error = %format!("{:#}", failure.error), "Claude CLI failed to start");
                                super::runtime::retain_failed_startup(failure, owner, &events, &mut stop).await;
                                return;
                            }
                            Err(TurnFailure::Unsent { token, error, .. }) => {
                                end_failed_turn(Some(token), error, true, owner, &events).await;
                                return;
                            }
                            Err(TurnFailure::Active { token, error }) => {
                                end_failed_turn(token, error, false, owner, &events).await;
                                return;
                            }
                            Err(TurnFailure::Stopped { cleanup }) => {
                                end_stopped(cleanup, owner, &events).await;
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
            outcome = next_kept(&mut kept) => {
                let Some(current) = kept.take().map(Box::new) else { continue };
                let mut channels = Channels { session: &session, owner, events: &events, requests: &mut requests, stop: &mut stop };
                match tend(current, outcome, transcript.as_deref(), &mut channels).await {
                    Tended::Kept(current) => kept = Some(*current),
                    Tended::Closed => {}
                    Tended::Stopped(cleanup) => {
                        end_stopped(cleanup, owner, &events).await;
                        return;
                    }
                    Tended::Failed(error) => {
                        tracing::warn!(conversation = owner.conversation.0, error = %format!("{error:#}"), "Claude turn ended its process");
                        let _ = super::runtime::emit(&events, owner, super::runtime::Payload::Terminated { failure: Some(format!("{error:#}")), reaped: true }).await;
                        return;
                    }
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
    // A report that has only the log still says which Claude Code it was.
    tracing::info!("the chat's agent is {}", super::agent_stderr::one_line(&version));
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
        .current_dir(cwd)
        .kill_on_drop(true);
    set_config_root(command.as_std_mut(), config_root);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command
            .as_std_mut()
            .creation_flags(crate::proc::CREATE_NO_WINDOW);
    }
    let output = tokio::time::timeout(CLI_CHECK_TIMEOUT, command.output())
        .await
        .with_context(|| format!("Claude Code `{argument}` check timed out"))?
        .with_context(|| format!("Run Claude Code `{argument}`"))?;
    if !output.status.success() {
        let said = super::agent_stderr::Tail::default();
        said.clone().drain(output.stderr.as_slice()).await.context("Read Claude Code's error output")?;
        return Err(said.explain("Claude", anyhow::anyhow!("Claude Code `{argument}` check failed ({})", output.status)));
    }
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
    /// The process started, and failed before any of the message was written to it.
    Unsent {
        token: u64,
        error: anyhow::Error,
        /// It ended by itself, rather than being too slow or answering wrongly.
        ended: bool,
    },
    Active {
        token: Option<u64>,
        error: anyhow::Error,
    },
    /// A person stopped the chat, so this is no failure of its turn; `cleanup` is how its process
    /// went.
    Stopped {
        cleanup: Result<()>,
    },
}

impl TurnFailure {
    /// An active turn's failure with what its process said as it ended.
    async fn explained(self, client: &mut Client) -> Self {
        match self {
            Self::Active { token, error } => Self::Active { token, error: client.explain(error).await },
            other => other,
        }
    }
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
    /// The chat's process from its last turn, which takes the message when it can. Taken only once
    /// the message is known to be sendable, so a refused one leaves it waiting.
    kept: &'a mut Option<Kept>,
}

/// A process whose turn ended, with what it still runs.
struct Ended {
    client: Client,
    turn: String,
    tasks: Vec<BackgroundTask>,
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
) -> std::result::Result<(Ended, TurnChoice), TurnFailure> {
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
        kept,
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
    let arguments = || async {
        // A process that failed on the first message may have left Claude Code's file for this
        // session: the id is then taken, and the session can only be resumed.
        let resume = !awaiting_first_message
            || match transcript_path(&settings.config_root, cwd, session) {
                Some(transcript) => transcript_length(&transcript).await.is_ok(),
                None => false,
            };
        command_arguments_for_turn(session, resume, settings, &choice)
    };
    let args = arguments().await;
    let reused = match kept.take() {
        Some(mut current) => match current.refusal(&args).await {
            None => Some(Ended { client: current.client, turn: current.turn, tasks: current.tasks }),
            Some(reason) => {
                close_kept(current, &reason, session, owner, events).await;
                None
            }
        },
        None => None,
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
    let input = serde_json::json!({
        "type":"user",
        "message":{"role":"user","content":[{"type":"text","text":text}]}
    });
    // A new process for the message: started, initialized and handed it.
    let start_once = || async {
        let args = arguments().await;
        let mut client = Client::spawn(executable, cwd, &settings.config_root, &launch.environment, identity, &args)
            .await
            .map_err(|failure| TurnFailure::Startup { token, failure })?;
        if let Err(error) = client.initialize(session).await {
            let error = client.explain(error).await;
            let ended = matches!(client.process.child.try_wait(), Ok(Some(_)));
            return Err(TurnFailure::Unsent { token, error, ended });
        }
        // Part of it may have been read before a failed write, so this one is uncertain.
        if let Err(error) = client.write(&input).await {
            return Err(TurnFailure::Active { token: Some(token), error: client.explain(error).await });
        }
        Ok::<_, TurnFailure>(client)
    };
    // One that ended while starting is started once more: the message never left, so it cannot go
    // twice. Not for a person who stopped the chat meanwhile.
    let may_start_again = || stop.is_empty() && !stop.is_closed();
    let start = || async {
        match start_once().await {
            Err(TurnFailure::Unsent { error, ended: true, .. }) if may_start_again() => {
                tracing::warn!(conversation = owner.conversation.0, error = %format!("{error:#}"), "Claude ended while starting; starting it once more");
                start_once().await
            }
            started => started,
        }
    };
    let (mut client, mut tasks) = match reused {
        Some(Ended { mut client, turn: last_turn, tasks }) => match client.write(&input).await {
            Ok(()) => (client, tasks),
            Err(error) => {
                // It went away while it waited, before the message reached it: nothing was sent,
                // so the message goes to a new process instead of failing.
                tracing::warn!(error = %format!("{error:#}"), "the chat's Claude process could not take the message; starting a new one");
                report_stopped(&tasks, &last_turn, session, owner, events).await;
                drop(client);
                let client = start().await?;
                let listed = client.listed.clone();
                (client, listed)
            }
        },
        None => {
            let client = start().await?;
            let listed = client.listed.clone();
            (client, listed)
        }
    };
    let mut channels = Channels { session, owner, events, requests, stop };
    if let Err(failure) = drive_turn(&mut channels, &mut client, &mut projector, &turn_id, Some(token), &mut tasks).await {
        if matches!(failure, TurnFailure::Stopped { .. }) {
            report_stopped(&tasks, &turn_id, session, owner, events).await;
            return Err(TurnFailure::Stopped { cleanup: client.stop().await });
        }
        return Err(failure.explained(&mut client).await);
    }
    Ok((Ended { client, turn: turn_id, tasks }, choice))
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
                return Err(TurnFailure::Stopped { cleanup: Ok(()) });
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
                        // Claude took it back while the person answered.
                        let Some(input) = approvals.remove(&request_id) else {
                            tracing::info!(conversation = owner.conversation.0, "an answer came to a request Claude no longer waits on");
                            continue;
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
                            super::runtime::emit(events, owner, super::runtime::Payload::Response {
                                token: command.token,
                                result: Err(super::transport::RpcError::adapter_failure(-32001).because("that turn is over")),
                            }).await.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                            continue;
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
                            result: Err(super::transport::RpcError::adapter_failure(-32001).because("it is in the middle of a turn").never_sent()),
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
                    report_agents(tasks, owner, events).await.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                    continue;
                }
                if let OutputFrame::TaskEnded { task_id, status, report } = &frame {
                    let task = tasks.iter().find(|task| &task.id == task_id);
                    // Stopping a turn ends the command it was waiting on, which was never in the background.
                    if stopping && !client.background.contains(task_id) {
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
                    let subtype = control_subtype(request);
                    if subtype != CAN_USE_TOOL {
                        // A request this adapter cannot read is refused, never granted: Claude
                        // gets an error answer and carries on with its turn, as it does when an
                        // SDK host lacks a handler. Ending the turn here broke every chat each
                        // time a Claude Code release added a request kind.
                        tracing::warn!(conversation = owner.conversation.0, subtype = %subtype, "refused a Claude control request this adapter does not know");
                        client.write(&unsupported_control_response(request_id, &subtype))
                            .await
                            .map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                        continue;
                    }
                    let tool_name = request.get("tool_name").and_then(Value::as_str).unwrap_or_default();
                    let input = request.get("input").filter(|input| input.is_object()).cloned().unwrap_or_else(|| serde_json::json!({}));
                    if tool_name == "AskUserQuestion" {
                        client.write(&denied(request_id, "Ask the user in your response; chat accepts free-text replies."))
                            .await
                            .map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                        continue;
                    }
                    if approvals.len() >= MAX_PENDING_TOOLS || approvals.contains_key(request_id) {
                        tracing::warn!(conversation = owner.conversation.0, open = approvals.len(), "denied a Claude request: too many are open, or its id is taken");
                        client.write(&denied(request_id, "Too many requests are waiting for the person. Wait for them, then ask again."))
                            .await
                            .map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                        continue;
                    }
                    approvals.insert(request_id.clone(), input.clone());
                    let (request, command_hash) = approval_request(turn_id, request_id, request, tool_name, &input);
                    let asked = ProviderEvent::ApprovalRequested { request: Box::new(request), command_hash };
                    super::runtime::emit(events, owner, super::runtime::Payload::Event(asked)).await.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                    continue;
                }
                if let OutputFrame::ControlCancelled { request_id } = &frame {
                    if approvals.remove(request_id).is_some() {
                        let request = crate::conversation::ProviderRequestId::Text(request_id.clone());
                        let withdrawn = ProviderEvent::RequestWithdrawn { request };
                        super::runtime::emit(events, owner, super::runtime::Payload::Event(withdrawn)).await.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                    }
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
                // A resumed session ends a turn of its own, for the task it found cut off, before it takes the message.
                if matches!(frame, OutputFrame::Result { task_news: true, .. }) && pending_token.is_some() {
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
                if finished {
                    // A stop Claude had no time to answer came as the turn ended anyway.
                    for token in std::mem::take(&mut interrupts).into_values() {
                        super::runtime::emit(events, owner, super::runtime::Payload::Response {
                            token,
                            result: Ok(serde_json::json!({})),
                        }).await.map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                    }
                    // What a background helper asked has nobody to ask once the turn is over (ADR 0005).
                    for request_id in std::mem::take(&mut approvals).into_keys() {
                        client.write(&denied(&request_id, BETWEEN_TURNS))
                            .await
                            .map_err(|error| TurnFailure::Active { token: pending_token, error })?;
                    }
                    return Ok(());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_output_frame;
    use crate::conversation::{ApprovalPolicy, LaunchSettings, Provider, Sandbox};
    use crate::conversation::TurnChoice;
    use maitty_provider::MAX_OUTPUT_FRAME_BYTES;
    use maitty_provider_claude::{OutputFrame, command_arguments, command_arguments_for_turn};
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
    fn the_folder_claude_reads_by_itself_is_not_named_to_it() {
        use std::path::Path;
        let home = Path::new("/home/me");
        assert!(super::is_own_root(Path::new("/home/me/.claude"), Some(home), false));
        assert!(!super::is_own_root(Path::new("/home/me/.claude-work"), Some(home), false), "another account");
        assert!(!super::is_own_root(Path::new("/home/me/.claude"), Some(home), true), "named where this service runs");
        assert!(!super::is_own_root(Path::new("/home/me/.claude"), None, false));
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
    fn a_failed_read_says_whether_the_frame_was_too_large_or_the_pipe_failed() {
        use tokio_util::codec::LinesCodecError;
        let large = super::frame_read_failure(LinesCodecError::MaxLineLengthExceeded).to_string();
        assert_eq!(large, "Claude Code sent a frame over the 32 MB limit");
        let broken = std::io::Error::new(std::io::ErrorKind::InvalidData, "stream did not contain valid UTF-8");
        let pipe = super::frame_read_failure(LinesCodecError::Io(broken)).to_string();
        assert_eq!(pipe, "Claude Code's output could not be read: stream did not contain valid UTF-8");
    }

    #[test]
    fn rejects_oversized_stream_frames() {
        let frame = format!(
            "{{\"type\":\"assistant\",\"padding\":\"{}\"}}",
            "x".repeat(MAX_OUTPUT_FRAME_BYTES)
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
