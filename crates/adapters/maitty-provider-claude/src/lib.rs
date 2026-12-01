use anyhow::{Context, Result};
use serde_json::Value;
use maitty_shared::conversation::TurnChoice;
use maitty_shared::conversation::history::ItemState;
use maitty_shared::protocol::Limit;
use std::ffi::OsString;

pub mod approvals;
mod hooks;
mod projection;
mod usage;
pub use hooks::{
    HookShell, JsonHookGroupOptions, STATUS_EVENTS, StatusLineFileChange, command_line, is_our_hook_group, is_our_name,
    is_our_statusline, json_hook_group, replace_json_hook_group, runs_our_hook, stale_hooks,
    status_from_hook, update_statusline,
};
pub use projection::{MAX_PENDING_TOOLS, TurnProjector};
pub use usage::UsageReader;

/// The largest line written to Claude Code.
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
/// `origin.kind` of the result of a turn Claude Code started itself to read a background task's end.
const TASK_NEWS_ORIGIN: &str = "task-notification";
/// How much of an unknown frame's type is kept for the log: the name is the provider's, not ours.
pub const MAX_UNKNOWN_KIND_CHARS: usize = 64;
/// What the log calls a line that is not a frame.
const NOT_A_FRAME: &str = "not a frame";
const VERIFIED_VERSIONS: &[&str] = &["2.1.312", "2.1.314", "2.1.316", "2.1.327", "2.1.330"];

#[derive(Debug, PartialEq)]
pub enum OutputFrame {
    /// Claude Code is not signed in, or its sign-in is no longer good; the turn's failed result follows.
    SignedOut,
    Initialized {
        session_id: String,
    },
    MessageStarted {
        message_id: String,
        model: String,
    },
    TextDelta {
        block_index: u64,
        text: String,
    },
    ToolInputDelta {
        block_index: u64,
        partial_json: String,
    },
    ContentBlockEnded {
        block_index: u64,
    },
    ControlRequest {
        request_id: String,
        request: Value,
    },
    ControlResponse {
        response: Value,
    },
    /// Claude Code takes back a request it made: the turn was stopped, or a hook answered it.
    ControlCancelled {
        request_id: String,
    },
    Result {
        session_id: String,
        is_error: bool,
        result: Option<String>,
        /// It ends a turn Claude Code started itself, not one a message asked for.
        task_news: bool,
    },
    UserReplay {
        text: String,
    },
    ToolUse {
        block_index: u64,
        id: String,
        name: String,
        input: Value,
    },
    ToolResults(Vec<ToolResult>),
    /// A message as Claude Code repeats it whole, after streaming it. It is the only sign of one
    /// that was not streamed (Claude Code falls back to asking for an answer in one piece).
    Assistant {
        message_id: String,
        texts: Vec<String>,
        tools: Vec<ToolCall>,
    },
    /// What Claude Code still runs in the background (helpers, background commands), listed again
    /// each time the list changes. Its process must live while any runs: closing it ends them.
    BackgroundTasks(Vec<BackgroundTask>),
    /// A background task ended. Claude Code tells the agent with a `<task-notification>` message
    /// and, when it is between turns, starts a turn of its own to read it.
    TaskEnded {
        task_id: String,
        status: String,
        /// The task's own report (a helper's answer), when Claude Code gives one.
        report: Option<String>,
    },
    /// How much of each plan limit is used.
    Limits(Vec<Limit>),
    Other,
    /// A frame type this adapter does not know. Claude Code adds output frames between releases;
    /// a frame that asks nothing is skipped (and logged by the caller), never a reason to end a
    /// turn. Requests that wait for an answer arrive as `ControlRequest` and stay strict.
    Unknown {
        kind: String,
    },
}

/// One task Claude Code runs in the background.
#[derive(Clone, Debug, PartialEq)]
pub struct BackgroundTask {
    pub id: String,
    pub description: String,
    /// A helper agent, rather than a background command.
    pub agent: bool,
}

/// How much of a background task's words is kept: a task's description and status are a line in
/// the chat; its report is the helper's answer, bounded like a tool's output.
const MAX_TASK_LINE_CHARS: usize = 200;
const MAX_TASK_STATUS_CHARS: usize = 32;

/// The `<task-notification>` message Claude Code shows the agent when a background task ends, in
/// the shape its transcript keeps, so a chat reads the same live and when read back. `task` is the
/// task as last listed, for its description.
pub fn task_notification_text(task_id: &str, task: Option<&BackgroundTask>, status: &str, report: Option<&str>) -> String {
    let what = match task {
        Some(task) if task.agent => format!("Agent \"{}\"", task.description),
        Some(task) => format!("Background command \"{}\"", task.description),
        None => "Background task".to_owned(),
    };
    let ended = if status == "completed" { "finished" } else { status };
    let result = report.map(|report| format!("<result>{report}</result>\n")).unwrap_or_default();
    format!("<task-notification>\n<task-id>{task_id}</task-id>\n<status>{status}</status>\n<summary>{what} {ended}</summary>\n{result}</task-notification>")
}

fn bounded_line(text: &str, limit: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(limit).collect()
}

/// The background task list. Read leniently: an entry with no id is left out, never a reason to
/// end the turn.
fn parse_background_tasks(frame: &Value) -> OutputFrame {
    let tasks = frame
        .get("tasks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|task| {
            Some(BackgroundTask {
                id: required_text(task, "task_id").ok()?,
                description: bounded_line(task.get("description").and_then(Value::as_str).unwrap_or_default(), MAX_TASK_LINE_CHARS),
                agent: task.get("task_type").and_then(Value::as_str) == Some("local_agent"),
            })
        })
        .collect();
    OutputFrame::BackgroundTasks(tasks)
}

/// Claude's names for the plan windows Maiker shows, and Maiker's own.
const LIMIT_WINDOWS: &[(&str, &str)] = &[("five_hour", "5h"), ("seven_day", "week")];
const PERCENT: f64 = 100.0;

/// The plan limits. Read leniently: a window without its figures is left out, never a reason to
/// end the turn.
fn parse_limits(frame: &Value) -> OutputFrame {
    let windows = &frame["rate_limit_info"]["unifiedWindows"];
    let limits: Vec<Limit> = LIMIT_WINDOWS
        .iter()
        .filter_map(|(key, name)| {
            let window = &windows[key];
            Some(Limit {
                name: (*name).to_owned(),
                used: (window["utilization"].as_f64()? * PERCENT) as f32,
                resets_at: window["resetsAt"].as_u64()?,
            })
        })
        .collect();
    if limits.is_empty() { OutputFrame::Other } else { OutputFrame::Limits(limits) }
}

fn parse_task_ended(frame: &Value) -> OutputFrame {
    let Ok(task_id) = required_text(frame, "task_id") else {
        return OutputFrame::Other;
    };
    let report = (frame.get("summary_is_report").and_then(Value::as_bool) == Some(true))
        .then(|| frame.get("summary").map(|summary| bounded_content_text(Some(summary))))
        .flatten();
    OutputFrame::TaskEnded {
        task_id,
        status: bounded_line(frame.get("status").and_then(Value::as_str).unwrap_or("stopped"), MAX_TASK_STATUS_CHARS),
        report,
    }
}

#[derive(Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: Value,
}

#[derive(Debug, PartialEq)]
pub struct ToolResult {
    pub id: String,
    pub output: String,
    pub is_error: bool,
}

/// Reads one line Claude Code printed. A line that only tells is skipped when it cannot be read
/// (ADR 0005), as is one that is not a frame at all, such as a warning a wrapper script prints; one
/// that asks, answers or ends a turn has to be whole.
pub fn parse_output_frame(line: &str) -> Result<OutputFrame> {
    anyhow::ensure!(
        line.len() <= maitty_provider::MAX_OUTPUT_FRAME_BYTES,
        "Claude output frame exceeds size limit"
    );
    let Ok(frame) = serde_json::from_str::<Value>(line) else {
        return Ok(OutputFrame::Unknown { kind: NOT_A_FRAME.to_owned() });
    };
    let Some(kind) = frame.get("type").and_then(Value::as_str) else {
        return Ok(OutputFrame::Unknown { kind: NOT_A_FRAME.to_owned() });
    };

    match kind {
        "system" if frame.get("subtype").and_then(Value::as_str) == Some("init") => {
            let session_id = required_text(&frame, "session_id")?;
            Ok(OutputFrame::Initialized { session_id })
        }
        "system" => Ok(match frame.get("subtype").and_then(Value::as_str) {
            Some("background_tasks_changed") => parse_background_tasks(&frame),
            Some("task_notification") => parse_task_ended(&frame),
            _ => OutputFrame::Other,
        }),
        "stream_event" => Ok(parse_stream_event(&frame).unwrap_or(OutputFrame::Other)),
        "control_request" => Ok(OutputFrame::ControlRequest {
            request_id: required_text(&frame, "request_id")?,
            request: frame
                .get("request")
                .cloned()
                .context("Claude control request has no request body")?,
        }),
        "control_response" => Ok(OutputFrame::ControlResponse {
            response: frame
                .get("response")
                .cloned()
                .context("Claude control response has no response body")?,
        }),
        "control_cancel_request" => Ok(match required_text(&frame, "request_id") {
            Ok(request_id) => OutputFrame::ControlCancelled { request_id },
            Err(_) => OutputFrame::Other,
        }),
        "result" => {
            let is_error = frame
                .get("is_error")
                .and_then(Value::as_bool)
                .context("Claude result has no error status")?;
            Ok(OutputFrame::Result {
                session_id: required_text(&frame, "session_id")?,
                is_error,
                result: frame
                    .get("result")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| is_error.then(|| result_errors(&frame)).flatten()),
                task_news: frame.pointer("/origin/kind").and_then(Value::as_str) == Some(TASK_NEWS_ORIGIN),
            })
        }
        "user" => Ok(parse_user_frame(&frame)),
        "rate_limit_event" => Ok(parse_limits(&frame)),
        "assistant" if frame.get("error").and_then(Value::as_str) == Some(AUTHENTICATION_FAILED) => Ok(OutputFrame::SignedOut),
        "assistant" => Ok(parse_assistant_frame(&frame).unwrap_or(OutputFrame::Other)),
        "tool_progress" => Ok(OutputFrame::Other),
        _ => Ok(OutputFrame::Unknown {
            kind: kind.chars().take(MAX_UNKNOWN_KIND_CHARS).collect(),
        }),
    }
}

/// An error result's reasons: Claude Code lists them in `errors` when it has no `result` text,
/// as when a turn fails during execution.
fn result_errors(frame: &Value) -> Option<String> {
    let reasons: Vec<&str> = frame
        .get("errors")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .collect();
    (!reasons.is_empty()).then(|| reasons.join("; "))
}

/// The `error` of the answer Claude Code writes itself when nobody is signed in (seen on 2.1.333).
const AUTHENTICATION_FAILED: &str = "authentication_failed";
/// What Claude Code shows as an answer it wrote itself, such as an API error, names this model.
const SYNTHETIC_MODEL: &str = "<synthetic>";

/// A message of the chat's own agent; a helper's is the helper's.
fn parse_assistant_frame(frame: &Value) -> Option<OutputFrame> {
    if frame.get("parent_tool_use_id").and_then(Value::as_str).is_some_and(|parent| !parent.is_empty()) {
        return None;
    }
    let message = frame.get("message")?;
    if message.get("model").and_then(Value::as_str) == Some(SYNTHETIC_MODEL) {
        return None;
    }
    let blocks = message.get("content")?.as_array()?;
    let of_type = |kind: &'static str| {
        blocks.iter().filter(move |block| block.get("type").and_then(Value::as_str) == Some(kind))
    };
    Some(OutputFrame::Assistant {
        message_id: required_text(message, "id").ok()?,
        texts: of_type("text")
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .collect(),
        tools: of_type("tool_use")
            .filter_map(|block| {
                Some(ToolCall {
                    id: required_text(block, "id").ok()?,
                    name: required_text(block, "name").ok()?,
                    input: block.get("input").cloned().unwrap_or_else(|| serde_json::json!({})),
                })
            })
            .collect(),
    })
}

fn parse_stream_event(frame: &Value) -> Result<OutputFrame> {
    let event = frame
        .get("event")
        .context("Claude stream event has no event body")?;
    if frame
        .get("parent_tool_use_id")
        .and_then(Value::as_str)
        .is_some_and(|parent| !parent.is_empty())
    {
        return Ok(OutputFrame::Other);
    }
    if event.get("type").and_then(Value::as_str) == Some("message_start") {
        let message = event
            .get("message")
            .context("Claude message start has no message body")?;
        return Ok(OutputFrame::MessageStarted {
            message_id: required_text(message, "id")?,
            model: required_text(message, "model")?,
        });
    }
    if event.get("type").and_then(Value::as_str) == Some("content_block_start")
        && event
            .get("content_block")
            .and_then(|block| block.get("type"))
            .and_then(Value::as_str)
            == Some("tool_use")
    {
        let block = &event["content_block"];
        return Ok(OutputFrame::ToolUse {
            block_index: event
                .get("index")
                .and_then(Value::as_u64)
                .context("Claude tool block has no valid index")?,
            id: required_text(block, "id")?,
            name: required_text(block, "name")?,
            input: block
                .get("input")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({})),
        });
    }
    if event.get("type").and_then(Value::as_str) == Some("content_block_stop") {
        return Ok(OutputFrame::ContentBlockEnded {
            block_index: event
                .get("index")
                .and_then(Value::as_u64)
                .context("Claude content block end has no valid index")?,
        });
    }
    if event.get("type").and_then(Value::as_str) != Some("content_block_delta") {
        return Ok(OutputFrame::Other);
    }
    let delta = event
        .get("delta")
        .context("Claude content delta has no delta body")?;
    let block_index = event
        .get("index")
        .and_then(Value::as_u64)
        .context("Claude text delta has no valid content block index")?;
    match delta.get("type").and_then(Value::as_str) {
        Some("text_delta") => {
            let text = delta
                .get("text")
                .and_then(Value::as_str)
                .context("Claude text delta has no text")?
                .to_owned();
            Ok(OutputFrame::TextDelta { block_index, text })
        }
        Some("input_json_delta") => {
            let partial_json = delta
                .get("partial_json")
                .and_then(Value::as_str)
                .context("Claude tool input delta has no partial JSON")?
                .to_owned();
            Ok(OutputFrame::ToolInputDelta {
                block_index,
                partial_json,
            })
        }
        _ => Ok(OutputFrame::Other),
    }
}

fn parse_user_frame(frame: &Value) -> OutputFrame {
    if frame
        .get("parent_tool_use_id")
        .and_then(Value::as_str)
        .is_some_and(|parent| !parent.is_empty())
    {
        return OutputFrame::Other;
    }
    let Some(content) = frame
        .get("message")
        .and_then(|message| message.get("content"))
        .and_then(Value::as_array)
    else {
        return OutputFrame::Other;
    };
    let tool_results: Vec<_> = content
        .iter()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"))
        .filter_map(|block| {
            Some(ToolResult {
                id: required_text(block, "tool_use_id").ok()?,
                output: bounded_content_text(block.get("content")),
                is_error: block
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect();
    if !tool_results.is_empty() {
        return OutputFrame::ToolResults(tool_results);
    }
    if frame.get("isReplay").and_then(Value::as_bool) != Some(true) {
        return OutputFrame::Other;
    }
    let text = content
        .iter()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|block| block.get("text").and_then(Value::as_str))
        .collect::<String>();
    OutputFrame::UserReplay { text }
}

/// Converts provider tool content to a bounded text preview.
pub fn bounded_content_text(content: Option<&Value>) -> String {
    const MAX_PREVIEW_BYTES: usize = 8192;
    let text = match content {
        Some(Value::String(text)) => text.clone(),
        Some(value) => value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        None => String::new(),
    };
    let mut end = text.len().min(MAX_PREVIEW_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut preview = text[..end].to_owned();
    if end < text.len() {
        preview.push_str("\n[Output truncated]");
    }
    preview
}

/// How Claude Code starts the result of a tool call the person refused or stopped: words for the
/// agent, not for the person, who knows what they did.
const STOPPED_BY_PERSON: &str = "The user doesn't want to proceed with this tool use.";
const TOOL_ERROR: (&str, &str) = ("<tool_use_error>", "</tool_use_error>");

/// How a tool call ended and what it printed, as the person reads it.
pub fn tool_outcome(output: String, is_error: bool) -> (String, ItemState) {
    if !is_error {
        return (output, ItemState::Completed);
    }
    if output.starts_with(STOPPED_BY_PERSON) {
        return (String::new(), ItemState::Interrupted);
    }
    match output.trim().strip_prefix(TOOL_ERROR.0) {
        Some(error) => (error.strip_suffix(TOOL_ERROR.1).unwrap_or(error).trim().to_owned(), ItemState::Failed),
        None => (output, ItemState::Failed),
    }
}

fn required_text(frame: &Value, field: &str) -> Result<String> {
    frame
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty() && !value.chars().any(char::is_control))
        .map(str::to_owned)
        .with_context(|| format!("Claude frame has no valid {field}"))
}

pub fn verified_version(version: &str) -> bool {
    VERIFIED_VERSIONS.contains(&version)
}

/// Flags `command_arguments_for_turn` passes, which `claude --help` must list.
const REQUIRED_FLAGS: &[&str] = &[
    "--input-format",
    "--output-format",
    "--include-partial-messages",
    "--replay-user-messages",
    "--verbose",
    "--permission-mode",
    "--session-id",
    "--resume",
];

/// The permission channel is `--permission-prompt-tool=stdio`; newer Claude Code lists it only as
/// part of `--permission-prompts`, so either name shows the channel exists.
const PERMISSION_CHANNEL_FLAGS: &[&str] = &["--permission-prompt-tool", "--permission-prompts"];

/// Whether a CLI is one the adapter's own run has been checked against (`VERIFIED_VERSIONS`) or
/// one it only found able to do what a chat needs.
#[derive(Debug, PartialEq, Eq)]
pub enum CliTag {
    Tested,
    Untested(String),
}

fn lists_flag(help: &str, flag: &str) -> bool {
    help.match_indices(flag).any(|(at, _)| {
        !help[at + flag.len()..]
            .chars()
            .next()
            .is_some_and(|next| next.is_ascii_alphanumeric() || next == '-')
    })
}

/// Decides from `claude --version` and `claude --help` whether a chat can run on this binary. Any
/// version that names itself and lists the flags the adapter passes is accepted: a new release
/// must not need an edit here. Frame and permission handling stay strict at run time.
pub fn check_cli(version_output: &str, help: &str) -> Result<CliTag> {
    let version = version_number(version_output)
        .filter(|version| version.starts_with(|c: char| c.is_ascii_digit()))
        .with_context(|| {
            format!("`claude --version` did not print a Claude Code version (it printed {:?})", version_output.trim())
        })?;
    let missing: Vec<&str> = REQUIRED_FLAGS.iter().copied().filter(|flag| !lists_flag(help, flag)).collect();
    anyhow::ensure!(
        missing.is_empty(),
        "Claude Code {version} cannot run structured chat: `claude --help` does not list {}. Update Claude Code, or use the terminal agent.",
        missing.join(", ")
    );
    anyhow::ensure!(
        PERMISSION_CHANNEL_FLAGS.iter().any(|flag| lists_flag(help, flag)),
        "Claude Code {version} cannot run structured chat: `claude --help` lists no way to answer permission prompts ({}). Update Claude Code, or use the terminal agent.",
        PERMISSION_CHANNEL_FLAGS.join(" or ")
    );
    Ok(if verified_version(version) { CliTag::Tested } else { CliTag::Untested(version.to_owned()) })
}

pub fn version_number(output: &str) -> Option<&str> {
    let output = output.trim();
    let output = output.strip_prefix("Claude Code ").unwrap_or(output);
    let version = output.strip_suffix(" (Claude Code)").unwrap_or(output);
    (!version.is_empty() && !version.chars().any(char::is_whitespace)).then_some(version)
}

pub fn session_id() -> Result<String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|error| anyhow::anyhow!("Create Claude session identity: {error}"))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = bytes.map(|byte| format!("{byte:02x}")).concat();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

pub fn command_arguments(
    session_id: &str,
    resume: bool,
    settings: &maitty_shared::conversation::LaunchSettings,
) -> Vec<OsString> {
    command_arguments_for_turn(session_id, resume, settings, &TurnChoice::default())
}

/// The launch arguments for one message. A picked model replaces the conversation's own for this
/// message and an effort adds `--effort`; a message whose arguments differ from those of the
/// chat's running process gets a new process, so the choice holds exactly as long as the caller
/// keeps sending it. Permission arguments never depend on it.
pub fn command_arguments_for_turn(
    session_id: &str,
    resume: bool,
    settings: &maitty_shared::conversation::LaunchSettings,
    choice: &TurnChoice,
) -> Vec<OsString> {
    let mut arguments = vec![
        "-p".into(),
        "--input-format".into(),
        "stream-json".into(),
        "--output-format".into(),
        "stream-json".into(),
        "--include-partial-messages".into(),
        "--verbose".into(),
        "--permission-prompt-tool=stdio".into(),
        "--replay-user-messages".into(),
    ];
    let permission_mode = match (settings.sandbox, settings.approval_policy) {
        (maitty_shared::conversation::Sandbox::FullAccess, _) => "bypassPermissions",
        (maitty_shared::conversation::Sandbox::ReadOnly, _) => "plan",
        (_, maitty_shared::conversation::ApprovalPolicy::Never) => "dontAsk",
        (
            _,
            maitty_shared::conversation::ApprovalPolicy::Untrusted
            | maitty_shared::conversation::ApprovalPolicy::OnRequest,
        ) => "default",
    };
    arguments.extend(["--permission-mode".into(), permission_mode.into()]);
    if settings.sandbox == maitty_shared::conversation::Sandbox::FullAccess {
        arguments.push("--allow-dangerously-skip-permissions".into());
    }
    if !resume {
        arguments.extend(["--session-id".into(), session_id.into()]);
    } else {
        arguments.push(format!("--resume={session_id}").into());
    }
    if let Some(model) = choice.model.as_deref().or(settings.model.as_deref()) {
        arguments.extend(["--model".into(), model.into()]);
    }
    if let Some(effort) = choice.effort.as_deref() {
        arguments.extend(["--effort".into(), effort.into()]);
    }
    arguments
}

/// What Claude Code can do in a chat, checked against the pinned version. It takes no message
/// into a running turn and has no history to ask for: its saved conversation is a file.
pub fn capabilities() -> maitty_shared::conversation::capabilities::Capabilities {
    use maitty_shared::conversation::capabilities::{Capabilities, Verified};
    Capabilities {
        resume: true,
        verified: Verified::Pinned,
        ..Capabilities::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BackgroundTask, OutputFrame, bounded_content_text, task_notification_text, command_arguments, parse_output_frame, session_id,
        CliTag, check_cli, verified_version, version_number,
    };
    use maitty_shared::conversation::{ApprovalPolicy, LaunchSettings, Provider, Sandbox};
    use maitty_shared::protocol::Limit;
    use std::path::PathBuf;

    #[test]
    fn a_tool_result_is_put_in_the_persons_words() {
        use super::{ItemState, tool_outcome};
        let outcome = |text: &str, error| tool_outcome(text.to_owned(), error);
        assert_eq!(outcome("hi", false), ("hi".into(), ItemState::Completed));
        assert_eq!(outcome("<tool_use_error>File not found</tool_use_error>", true), ("File not found".into(), ItemState::Failed));
        assert_eq!(outcome("Exit code 1\nboom", true), ("Exit code 1\nboom".into(), ItemState::Failed));
        let stopped = "The user doesn't want to proceed with this tool use. The tool use was rejected. STOP what you are doing";
        assert_eq!(outcome(stopped, true), (String::new(), ItemState::Interrupted));
        assert_eq!(outcome(stopped, false).0, stopped, "a tool that printed the words is shown as it is");
    }

    #[test]
    fn only_the_locally_verified_cli_version_read_from_its_output_is_supported() {
        assert!(verified_version("2.1.312"));
        assert!(verified_version("2.1.314"));
        assert!(verified_version("2.1.316"));
        assert!(verified_version("2.1.327"));
        assert!(verified_version("2.1.330"));
        assert!(!verified_version("2.1.313"));
        assert!(!verified_version("2.1.326"), "only the versions run through the adapter are listed");
        // The version is read from what `claude --version` prints.
        assert_eq!(version_number("2.1.314 (Claude Code)"), Some("2.1.314"));
        assert_eq!(version_number("Claude Code 2.1.312"), Some("2.1.312"));
        assert_eq!(version_number(" 2.1.313 "), Some("2.1.313"));
        assert_eq!(version_number("2.1.314 (unexpected)"), None);
    }

    const HELP: &str = "  -p, --print  Print\n  --input-format <format>\n  --output-format <format>\n  --include-partial-messages\n  --replay-user-messages\n  --verbose\n  --permission-mode <mode>\n  --session-id <uuid>\n  -r, --resume [value]\n  --permission-prompts <target>  (or --permission-prompt-tool)\n";

    #[test]
    fn a_newer_cli_that_lists_what_the_adapter_needs_starts_and_is_tagged_untested() {
        assert_eq!(check_cli("2.1.330 (Claude Code)", HELP).unwrap(), CliTag::Tested);
        assert_eq!(check_cli("2.1.331 (Claude Code)", HELP).unwrap(), CliTag::Untested("2.1.331".into()));
        assert_eq!(check_cli("9.0.0 (Claude Code)", HELP).unwrap(), CliTag::Untested("9.0.0".into()));
    }

    #[test]
    fn a_cli_missing_a_needed_flag_is_refused_naming_it() {
        let without = HELP.replace("--replay-user-messages", "--replay");
        let said = check_cli("2.1.400 (Claude Code)", &without).unwrap_err().to_string();
        assert!(said.contains("Claude Code") && said.contains("--replay-user-messages"), "{said}");
        let no_permission_channel = HELP.replace("--permission-prompts", "--x").replace("--permission-prompt-tool", "--y");
        assert!(check_cli("2.1.400 (Claude Code)", &no_permission_channel).is_err());
        // A longer flag does not stand in for the one the adapter passes.
        assert!(check_cli("2.1.400 (Claude Code)", &HELP.replace("--resume", "--resume-session-at")).is_err());
    }

    #[test]
    fn a_binary_that_is_not_claude_code_is_refused() {
        assert!(check_cli("not a version", HELP).is_err());
        assert!(check_cli("", HELP).is_err());
        assert!(check_cli("hello (Claude Code)", HELP).is_err());
        assert!(check_cli("2.1.330 (Claude Code)", "").is_err());
    }

    /// The frame is as Claude Code 2.1.332 sent it on a weekly-only plan.
    #[test]
    fn reads_the_plan_limits_claude_reports_in_a_turn() {
        let frame = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","resetsAt":1796407200,"rateLimitType":"seven_day","unifiedWindows":{"seven_day":{"utilization":0.25,"resetsAt":1796407200,"status":"allowed"}}},"session_id":"s"}"#;
        assert_eq!(
            parse_output_frame(frame).unwrap(),
            OutputFrame::Limits(vec![Limit { name: "week".into(), used: 25.0, resets_at: 1796407200 }])
        );
        for unread in [
            r#"{"type":"rate_limit_event"}"#,
            r#"{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"five_hour":{"utilization":null,"resetsAt":1}}}}"#,
        ] {
            assert_eq!(parse_output_frame(unread).unwrap(), OutputFrame::Other);
        }
    }

    #[test]
    fn parses_streamed_text_and_refuses_unknown_frame_types() {
        assert_eq!(
            parse_output_frame(r#"{"type":"stream_event","event":{"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"hello"}}}"#).unwrap(),
            OutputFrame::TextDelta { block_index: 2, text: "hello".into() }
        );
        assert_eq!(
            parse_output_frame(r#"{"type":"unknown_future_event"}"#).unwrap(),
            OutputFrame::Unknown { kind: "unknown_future_event".into() }
        );
    }

    #[test]
    fn reads_what_runs_in_the_background_and_how_it_ended() {
        // As Claude Code 2.1.332 sends them.
        assert_eq!(
            parse_output_frame(r#"{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"a9ae","run_id":"r","task_type":"local_agent","description":"Pong probe"},{"task_id":"","task_type":"local_bash"},{"task_id":"b1","task_type":"local_bash","description":"Sleep"}]}"#).unwrap(),
            OutputFrame::BackgroundTasks(vec![
                BackgroundTask { id: "a9ae".into(), description: "Pong probe".into(), agent: true },
                BackgroundTask { id: "b1".into(), description: "Sleep".into(), agent: false },
            ])
        );
        assert_eq!(
            parse_output_frame(r#"{"type":"system","subtype":"task_notification","task_id":"a9ae","status":"completed","summary":"pong","summary_is_report":true}"#).unwrap(),
            OutputFrame::TaskEnded { task_id: "a9ae".into(), status: "completed".into(), report: Some("pong".into()) }
        );
        assert_eq!(
            parse_output_frame(r#"{"type":"system","subtype":"task_notification","task_id":"b1","status":"failed","summary":"Sleep failed"}"#).unwrap(),
            OutputFrame::TaskEnded { task_id: "b1".into(), status: "failed".into(), report: None }
        );
        assert_eq!(parse_output_frame(r#"{"type":"system","subtype":"task_notification"}"#).unwrap(), OutputFrame::Other);
    }

    #[test]
    fn says_a_task_ended_the_way_claude_codes_transcript_does() {
        let helper = BackgroundTask { id: "a9ae".into(), description: "Pong probe".into(), agent: true };
        assert_eq!(
            task_notification_text("a9ae", Some(&helper), "completed", Some("pong")),
            "<task-notification>\n<task-id>a9ae</task-id>\n<status>completed</status>\n<summary>Agent \"Pong probe\" finished</summary>\n<result>pong</result>\n</task-notification>"
        );
        assert!(task_notification_text("b1", None, "stopped", None).contains("<summary>Background task stopped</summary>\n</task-notification>"));
    }

    #[test]
    fn an_error_result_carries_its_reason_from_result_or_errors() {
        let result = |line: &str| match parse_output_frame(line).unwrap() {
            OutputFrame::Result { result, .. } => result,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            result(r#"{"type":"result","subtype":"success","session_id":"s","is_error":true,"result":"API Error: 400 model not found"}"#).as_deref(),
            Some("API Error: 400 model not found")
        );
        assert_eq!(
            result(r#"{"type":"result","subtype":"error_during_execution","session_id":"s","is_error":true,"errors":["first", " ", "second"]}"#).as_deref(),
            Some("first; second")
        );
        assert_eq!(
            result(r#"{"type":"result","subtype":"error_during_execution","session_id":"s","is_error":true}"#),
            None
        );
        assert_eq!(
            result(r#"{"type":"result","session_id":"s","is_error":false,"errors":["ignored"]}"#),
            None,
            "a turn that did not fail has no reasons to give"
        );
    }

    #[test]
    fn tool_content_previews_are_bounded() {
        let preview = bounded_content_text(Some(&serde_json::json!("x".repeat(9000))));
        assert!(preview.ends_with("[Output truncated]"));
        assert!(preview.len() < 9000);
    }

    #[test]
    fn session_ids_are_unique_valid_uuids() {
        let first = session_id().unwrap();
        let second = session_id().unwrap();
        assert_eq!(first.len(), 36);
        assert_eq!(first.as_bytes()[14], b'4');
        assert!(matches!(first.as_bytes()[19], b'8'..=b'b'));
        assert_ne!(first, second);
    }

    #[test]
    fn an_answer_that_nobody_is_signed_in_is_told_from_an_answer() {
        let frame = |error: &str| parse_output_frame(&format!(
            r#"{{"type":"assistant","message":{{"id":"m","model":"<synthetic>","role":"assistant","content":[{{"type":"text","text":"Not logged in · Please run /login"}}]}},"parent_tool_use_id":null,"session_id":"s","error":"{error}"}}"#
        )).unwrap();
        assert_eq!(frame("authentication_failed"), OutputFrame::SignedOut);
        assert_eq!(frame("rate_limit"), OutputFrame::Other);
    }

    #[test]
    fn read_only_launch_arguments_select_plan_mode_and_the_model() {
        let settings = LaunchSettings {
            agent: None,
            provider: Provider::Claude,
            executable: PathBuf::from("claude"),
            config_root: PathBuf::from("config"),
            cwd: PathBuf::from("workspace"),
            model: Some("sonnet".into()),
            model_provider: None,
            approval_policy: ApprovalPolicy::OnRequest,
            sandbox: Sandbox::ReadOnly,
        };
        let arguments = command_arguments("session-1", false, &settings);
        let arguments = arguments
            .iter()
            .map(|argument| argument.to_string_lossy())
            .collect::<Vec<_>>();

        assert!(
            arguments
                .windows(2)
                .any(|pair| pair == ["--permission-mode", "plan"])
        );
        assert!(
            arguments
                .windows(2)
                .any(|pair| pair == ["--session-id", "session-1"])
        );
        assert!(
            arguments
                .windows(2)
                .any(|pair| pair == ["--model", "sonnet"])
        );
    }
}
