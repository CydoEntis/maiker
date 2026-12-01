//! Reads what Codex reports about a turn (`item/*`, `turn/*`, `error`) into what a history
//! keeps: cleaned, bounded, and with secret file content left out.

use maitty_provider::redact;
use maitty_provider::tool_input::{bound_input, clean_text, command_label};
use maitty_shared::conversation::history::{Content, IncompleteReason, ItemState, Role};
use serde_json::Value;

/// One thing Codex said about a turn, by the turn and item it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryEvent {
    ProviderError {
        message: String,
        will_retry: bool,
    },
    Item {
        turn: String,
        item: String,
        content: Content,
        state: ItemState,
        started_at_ms: Option<u64>,
        completed_at_ms: Option<u64>,
    },
    /// More text for an answer that is still being written.
    Delta {
        turn: String,
        item: String,
        delta: String,
    },
    TurnStatus {
        turn: String,
        state: ItemState,
        started_at_ms: Option<u64>,
        completed_at_ms: Option<u64>,
    },
}

type Result<T> = std::result::Result<T, IncompleteReason>;
const ERROR_MESSAGE_CHARS: usize = 1024;
/// A helper agent's title: the first line of the task it was given.
const HELPER_TITLE_CHARS: usize = 120;
/// Largest command output kept: a chat's page of history must hold any one item.
const MAX_COMMAND_OUTPUT_BYTES: usize = 100_000;
/// What stands in a message for a part that is not text.
const IMAGE_PART: &str = "[image]";
const OTHER_PART: &str = "[attachment]";
/// How much of an unknown item's type is kept: the name is the provider's, not ours.
const MAX_ITEM_KIND_CHARS: usize = 64;
/// Largest plan text kept for one plan item.
const MAX_PLAN_BYTES: usize = 64 * 1024;
/// Largest summary text kept for one reasoning item.
const MAX_REASONING_BYTES: usize = 64 * 1024;
/// The item a provider's own summary of the earlier conversation arrives as. It is kept as a tool
/// step of this kind, with the summary as its output.
pub const CONTEXT_SUMMARY_ITEM: &str = "contextSummary";

pub fn error_message(value: &Value) -> Result<String> {
    let message = text(value, "message")?;
    Ok(message.chars().take(ERROR_MESSAGE_CHARS).collect())
}
fn text<'a>(value: &'a Value, field: &str) -> Result<&'a str> {
    value
        .get(field)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(IncompleteReason::InvalidEvent)
}
fn status(value: &str) -> Result<ItemState> {
    match value {
        "inProgress" => Ok(ItemState::Running),
        "completed" => Ok(ItemState::Completed),
        "failed" | "declined" => Ok(ItemState::Failed),
        "interrupted" => Ok(ItemState::Interrupted),
        _ => Err(IncompleteReason::InvalidEvent),
    }
}
/// The answer of a server that does not know who asks.
const HTTP_UNAUTHORIZED: u64 = 401;

/// Whether Codex gave a turn up because nobody is signed in to it, or the sign-in is no longer good.
/// It names that as a reason of its own, or by the status its server answered with (seen on 0.166).
/// An `error` it will retry is not the end of the turn.
pub fn signed_out(method: &str, params: &Value) -> bool {
    let error = match method {
        "turn/completed" => params.pointer("/turn/error"),
        "error" if params.get("willRetry").and_then(Value::as_bool) == Some(false) => params.get("error"),
        _ => None,
    };
    match error.and_then(|error| error.get("codexErrorInfo")) {
        Some(Value::String(reason)) => reason == "unauthorized",
        Some(Value::Object(reasons)) => reasons
            .values()
            .any(|reason| reason.get("httpStatusCode").and_then(Value::as_u64) == Some(HTTP_UNAUTHORIZED)),
        _ => false,
    }
}

/// What `method` with `params` says about `thread`. `None` for a method that says nothing a
/// history keeps; an error when the event cannot be trusted.
pub fn event(thread: &str, method: &str, params: &Value) -> Result<Option<HistoryEvent>> {
    if !matches!(
        method,
        "item/started"
            | "error"
            | "item/completed"
            | "item/agentMessage/delta"
            | "turn/started"
            | "turn/completed"
    ) {
        return Ok(None);
    }
    if text(params, "threadId")? != thread {
        return Err(IncompleteReason::InvalidEvent);
    }
    if method == "error" {
        text(params, "turnId")?;
        let message = error_message(params.get("error").ok_or(IncompleteReason::InvalidEvent)?)?;
        let will_retry = params
            .get("willRetry")
            .and_then(Value::as_bool)
            .ok_or(IncompleteReason::InvalidEvent)?;
        return Ok(Some(HistoryEvent::ProviderError {
            message,
            will_retry,
        }));
    }
    if method.starts_with("turn/") {
        let turn = params.get("turn").ok_or(IncompleteReason::InvalidEvent)?;
        return Ok(Some(HistoryEvent::TurnStatus {
            turn: text(turn, "id")?.into(),
            state: status(text(turn, "status")?)?,
            started_at_ms: seconds_as_ms(turn, "startedAt"),
            completed_at_ms: seconds_as_ms(turn, "completedAt"),
        }));
    }
    let turn = text(params, "turnId")?.to_owned();
    if method == "item/agentMessage/delta" {
        let item = text(params, "itemId")?.into();
        let delta = params
            .get("delta")
            .and_then(Value::as_str)
            .ok_or(IncompleteReason::InvalidEvent)?
            .into();
        return Ok(Some(HistoryEvent::Delta { turn, item, delta }));
    }
    let item = params.get("item").ok_or(IncompleteReason::InvalidEvent)?;
    let item_id = text(item, "id")?.to_owned();
    let kind = text(item, "type")?;
    let content = match kind {
        "reasoning" => match reasoning_summary(item) {
            Some(text) => Content::Reasoning { text },
            None => return Ok(None),
        },
        "agentMessage" => Content::Message {
            role: Role::Assistant,
            text: item
                .get("text")
                .and_then(Value::as_str)
                .ok_or(IncompleteReason::InvalidEvent)?
                .into(),
        },
        "userMessage" => {
            let parts = item
                .get("content")
                .and_then(Value::as_array)
                .ok_or(IncompleteReason::InvalidEvent)?;
            let mut message = String::new();
            for part in parts {
                match part.get("type").and_then(Value::as_str) {
                    Some("text") => message.push_str(
                        part.get("text")
                            .and_then(Value::as_str)
                            .ok_or(IncompleteReason::InvalidEvent)?,
                    ),
                    Some("image" | "localImage") => message.push_str(IMAGE_PART),
                    _ => message.push_str(OTHER_PART),
                }
            }
            Content::Message {
                role: Role::User,
                text: message,
            }
        }
        "commandExecution" => Content::Tool {
            kind: kind.into(),
            label: command_label(item.get("command").and_then(Value::as_str).map(crate::shell::typed).as_deref()),
            output: cut(
                item.get("aggregatedOutput").and_then(Value::as_str).unwrap_or_default(),
                MAX_COMMAND_OUTPUT_BYTES,
                "output",
            ),
            // Claude's adapter sends the tool's input here; Codex commands have none.
            input: item.get("input").and_then(bound_input),
            exit_code: item.get("exitCode").and_then(Value::as_i64),
            duration_ms: item.get("durationMs").and_then(Value::as_u64),
        },
        "fileChange" => Content::Tool {
            kind: kind.into(),
            label: file_change_label(item),
            output: file_change_output(item),
            input: None,
            exit_code: None,
            duration_ms: None,
        },
        "plan" => Content::Tool {
            kind: kind.into(),
            label: "Plan".into(),
            output: bounded_plan(item.get("text").and_then(Value::as_str).unwrap_or_default()),
            input: None,
            exit_code: None,
            duration_ms: None,
        },
        // The transcript reader has already cleaned and bounded the text.
        CONTEXT_SUMMARY_ITEM => Content::Tool {
            kind: kind.into(),
            label: String::new(),
            output: item
                .get("text")
                .and_then(Value::as_str)
                .ok_or(IncompleteReason::InvalidEvent)?
                .into(),
            input: None,
            exit_code: None,
            duration_ms: None,
        },
        "collabAgentToolCall" => Content::Tool {
            kind: kind.into(),
            label: helper_title(item),
            output: String::new(),
            input: helper_input(item),
            exit_code: None,
            duration_ms: None,
        },
        // A helper starting or finishing (Codex 0.166); the helper itself is tracked apart
        // (`codex_helpers`), and its own events never reach this history.
        "subAgentActivity" => Content::Tool {
            kind: kind.into(),
            label: helper_activity_label(item),
            output: String::new(),
            input: None,
            exit_code: None,
            duration_ms: None,
        },
        // Codex adds item types between releases (ADR 0005): one this project has no row of its own
        // for is a plain step named by its type. Its raw object is never kept: it can hold
        // unrelated private state.
        _ => Content::Tool {
            kind: clean_text(kind).chars().take(MAX_ITEM_KIND_CHARS).collect(),
            label: other_item_label(kind, item),
            output: String::new(),
            input: None,
            exit_code: None,
            duration_ms: None,
        },
    };
    // A file edit may not carry a status on its first event; fall back to the event name.
    let by_event = if method == "item/started" { ItemState::Running } else { ItemState::Completed };
    let stated = item.get("status").and_then(Value::as_str);
    let state = match (kind, stated) {
        ("commandExecution", stated) => status(stated.ok_or(IncompleteReason::InvalidEvent)?)?,
        ("fileChange" | "collabAgentToolCall", Some(stated)) => status(stated)?,
        (_, Some(stated)) => status(stated).unwrap_or(by_event),
        _ => by_event,
    };
    Ok(Some(HistoryEvent::Item {
        turn,
        item: item_id,
        content,
        state,
        started_at_ms: params.get("startedAtMs").and_then(Value::as_u64),
        completed_at_ms: params.get("completedAtMs").and_then(Value::as_u64),
    }))
}

/// What a step with no row of its own acts on, for the types whose words are known.
fn other_item_label(kind: &str, item: &Value) -> String {
    let field = |name: &str| item.get(name).and_then(Value::as_str);
    let words = match kind {
        "webSearch" => field("query").map(str::to_owned),
        "mcpToolCall" => match (field("server"), field("tool")) {
            (Some(server), Some(tool)) => Some(format!("{server}: {tool}")),
            (None, tool) => tool.map(str::to_owned),
            (server, None) => server.map(str::to_owned),
        },
        _ => None,
    };
    words.map(|words| command_label(Some(&words))).unwrap_or_default()
}

/// A turn's `startedAt` / `completedAt`, which Codex reports in whole seconds.
fn seconds_as_ms(turn: &Value, field: &str) -> Option<u64> {
    turn.get(field)
        .and_then(Value::as_u64)
        .and_then(|seconds| seconds.checked_mul(1000))
}

fn bounded_plan(text: &str) -> String {
    bounded(text, MAX_PLAN_BYTES, "plan")
}

/// `text` with terminal escapes stripped, cut at `max_bytes` with a note naming `what` was cut.
fn bounded(text: &str, max_bytes: usize, what: &str) -> String {
    cut(&clean_text(text), max_bytes, what)
}

fn cut(text: &str, max_bytes: usize, what: &str) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n... {what} cut off", &text[..end])
}

/// The summary a Codex reasoning item publishes as plain text, its parts one paragraph each.
/// `None` when it has none: the reasoning itself (its `content`) is never read or kept.
fn reasoning_summary(item: &Value) -> Option<String> {
    let parts: Vec<&str> = item
        .get("summary")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }
    // Masked before the cut: a secret split by the cut would no longer match a pattern.
    let joined = parts.join("\n\n");
    let masked = redact::redact_text(&joined);
    Some(bounded(&masked, MAX_REASONING_BYTES, "reasoning"))
}

/// The first line of the task given to a helper agent, or the helper tool's name when the call
/// carries no prompt (waiting on or closing a helper).
fn helper_title(item: &Value) -> String {
    let first_line = item
        .get("prompt")
        .and_then(Value::as_str)
        .map(clean_text)
        .and_then(|prompt| {
            prompt
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(str::to_owned)
        });
    match first_line {
        Some(line) => line.chars().take(HELPER_TITLE_CHARS).collect(),
        None => item
            .get("tool")
            .and_then(Value::as_str)
            .map_or_else(|| "Helper agent".into(), clean_text),
    }
}

/// "Started helper review" or "Helper review finished", by the task name Codex gave it.
fn helper_activity_label(item: &Value) -> String {
    let name = item
        .get("agentPath")
        .and_then(Value::as_str)
        .and_then(|path| path.rsplit('/').find(|part| !part.is_empty()))
        .map(clean_text)
        .filter(|name| !name.is_empty())
        .map(|name| name.chars().take(HELPER_TITLE_CHARS).collect::<String>());
    let name = name.as_deref().unwrap_or("helper");
    match item.get("kind").and_then(Value::as_str) {
        Some("completed") => format!("Helper {name} finished"),
        _ => format!("Started helper {name}"),
    }
}

/// What a helper-agent call was asked to do, in the same shape Claude's `Task` input has.
fn helper_input(item: &Value) -> Option<Value> {
    let field = |name: &str| item.get(name).and_then(Value::as_str);
    let mut input = serde_json::Map::new();
    input.insert("description".into(), helper_title(item).into());
    for name in ["prompt", "tool", "model"] {
        if let Some(value) = field(name) {
            input.insert(name.into(), value.into());
        }
    }
    bound_input(&Value::Object(input))
}

/// Largest diff kept for one edit, so one huge file cannot bloat a conversation's history.
const MAX_FILE_CHANGE_OUTPUT_BYTES: usize = 100_000;

fn file_changes(item: &Value) -> &[Value] {
    item.get("changes")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn change_path(change: &Value) -> &str {
    change.get("path").and_then(Value::as_str).unwrap_or("file")
}

/// "Edited main.go" for one file, "Edited 3 files" for several.
fn file_change_label(item: &Value) -> String {
    match file_changes(item) {
        [] => "Edited files".into(),
        [only] => format!("Edited {}", change_path(only)),
        many => format!("Edited {} files", many.len()),
    }
}

/// How the provider describes a change: a plain word, or an object with a type.
fn change_kind(change: &Value) -> &str {
    let kind = change.get("kind");
    kind.and_then(Value::as_str)
        .or_else(|| {
            kind.and_then(|value| value.get("type"))
                .and_then(Value::as_str)
        })
        .unwrap_or("update")
}

/// The diffs of every changed file, each under a header naming the file.
fn file_change_output(item: &Value) -> String {
    let mut output = String::new();
    for change in file_changes(item) {
        if !output.is_empty() {
            output.push('\n');
        }
        output.push_str(&format!("{} ({})\n", change_path(change), change_kind(change)));
        // The content of a secret file never enters the history; its path and kind do.
        output.push_str(&redact::redact_diff(
            change_path(change),
            change.get("diff").and_then(Value::as_str).unwrap_or_default(),
        ));
    }
    if output.len() > MAX_FILE_CHANGE_OUTPUT_BYTES {
        let mut end = MAX_FILE_CHANGE_OUTPUT_BYTES;
        while !output.is_char_boundary(end) {
            end -= 1;
        }
        output.truncate(end);
        output.push_str("\n... diff cut off");
    }
    output
}

#[cfg(test)]
mod tests {
    use super::signed_out;
    use serde_json::json;

    #[test]
    fn a_turn_codex_gave_up_for_want_of_a_sign_in_is_told_from_any_other_failure() {
        let completed = |info: serde_json::Value| json!({"turn": {"error": {"message": "m", "codexErrorInfo": info}}});
        assert!(signed_out("turn/completed", &completed(json!("unauthorized"))));
        assert!(signed_out("turn/completed", &completed(json!({"httpConnectionFailed": {"httpStatusCode": 401}}))));
        for other in [json!("usageLimitExceeded"), json!({"httpConnectionFailed": {"httpStatusCode": 503}}), json!({"httpConnectionFailed": {"httpStatusCode": null}}), json!(null)] {
            assert!(!signed_out("turn/completed", &completed(other)));
        }
        assert!(!signed_out("turn/completed", &json!({"turn": {"error": null}})));
        let error = |will_retry: bool| json!({"willRetry": will_retry, "error": {"message": "m", "codexErrorInfo": "unauthorized"}});
        assert!(signed_out("error", &error(false)));
        assert!(!signed_out("error", &error(true)), "the turn goes on");
    }
}
