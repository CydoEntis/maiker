//! What the text of an agent's saved transcript lines is: Claude and Codex both write more as
//! "the user said" than the person typed.

use serde_json::Value;

/// How Claude Code begins what it writes as the user itself: its record that a turn was stopped,
/// a slash command and its output, and notes for the agent.
const NOT_TYPED_PREFIXES: [&str; 5] = [
    "[Request interrupted by user",
    "<command-name>",
    "<command-message>",
    "<local-command-",
    "<system-reminder>",
];

/// Whether the text of a Claude "user" line is something the person typed.
pub(super) fn was_typed(text: &str) -> bool {
    let start = text.trim_start();
    !NOT_TYPED_PREFIXES.iter().any(|prefix| start.starts_with(prefix))
}

/// A message with the `<pasted_content id="…">` / `</pasted_content id="…">` markers Claude Code puts
/// around pasted text removed: they say where the paste was, not what the person said, and the
/// pasted text itself stays as written.
pub(super) fn without_paste_tags(text: &str) -> String {
    const MARKERS: [&str; 2] = ["<pasted_content", "</pasted_content"];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = MARKERS.iter().filter_map(|marker| rest.find(marker)).min() {
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        let Some(end) = after.find('>') else {
            // An unfinished tag is the person's own text: keep it.
            out.push_str(after);
            return out;
        };
        rest = &after[end + 1..];
        // The line break that put the marker on a line of its own goes with it.
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    out.push_str(rest);
    out
}

/// What opens a user-role message that Codex adds itself, not the person.
const CODEX_CONTEXT_PREFIXES: [&str; 3] = ["# AGENTS.md instructions", "<environment_context>", "<user_instructions>"];

/// Whether a user-role response item is context Codex injected, which no chat should show as said.
pub(super) fn is_codex_context(payload: &Value) -> bool {
    payload.get("content").and_then(Value::as_array).is_some_and(|parts| {
        parts.iter().filter_map(|part| part.get("text").and_then(Value::as_str)).any(|text| {
            let text = text.trim_start();
            CODEX_CONTEXT_PREFIXES.iter().any(|prefix| text.starts_with(prefix))
        })
    })
}

pub(super) fn codex_text(payload: &Value) -> String {
    payload
        .get("content")
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect::<String>()
        })
        .unwrap_or_default()
}
