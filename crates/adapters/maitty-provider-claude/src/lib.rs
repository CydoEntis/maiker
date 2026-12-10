use serde_json::Value;
use maitty_shared::conversation::history::ItemState;

mod hooks;
pub use hooks::{HookShell, JsonHookGroupOptions, STATUS_EVENTS, command_line, is_our_hook_group, is_our_name, is_our_statusline, json_hook_group, replace_json_hook_group, runs_our_hook, stale_hooks, status_from_hook, update_statusline};



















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













#[cfg(test)]
mod tests {
    use super::bounded_content_text;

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
    fn tool_content_previews_are_bounded() {
        let preview = bounded_content_text(Some(&serde_json::json!("x".repeat(9000))));
        assert!(preview.ends_with("[Output truncated]"));
        assert!(preview.len() < 9000);
    }



}
