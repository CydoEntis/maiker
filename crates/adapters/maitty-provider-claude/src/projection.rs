use crate::{OutputFrame, bounded_content_text};
use anyhow::{Result, bail};
use maitty_provider::tool_input::{bound_input, command_label};
use maitty_provider::{Item, ProviderEvent};
use maitty_shared::conversation::history::{Content, ItemState, Role};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

struct ProjectedTool {
    id: String,
    name: String,
    initial_input: Value,
    /// The complete input, known once the tool block ends; kept for the completion event.
    input: Value,
    partial_input: String,
    /// More input came than is kept: the step is shown by its name alone.
    cut: bool,
    command: String,
}

pub struct TurnProjector {
    thread_id: String,
    turn_id: String,
    submitted_text: String,
    user_item_id: String,
    /// When this turn began (Unix ms). Claude reports no times, so the daemon-side clock stands in.
    started_at_ms: u64,
    acknowledged: bool,
    /// The message was a slash command Claude answered without replaying it.
    command_unreplayed: bool,
    /// Claude acknowledged an interrupt of this turn, so an error result is the stop, not a failure.
    interrupted: bool,
    active_message_id: Option<String>,
    assistant_text: BTreeMap<String, String>,
    started_messages: BTreeSet<String>,
    tools_by_block: BTreeMap<u64, ProjectedTool>,
    tools_by_id: BTreeMap<String, ProjectedTool>,
    /// The messages and tool calls that arrived as a stream, which Claude Code then repeats whole.
    streamed: BTreeSet<String>,
}

impl TurnProjector {
    pub fn new(
        thread_id: String,
        turn_id: String,
        submitted_text: String,
        user_item_id: String,
    ) -> Self {
        Self {
            thread_id,
            turn_id,
            submitted_text,
            user_item_id,
            started_at_ms: now_ms(),
            acknowledged: false,
            command_unreplayed: false,
            interrupted: false,
            active_message_id: None,
            assistant_text: BTreeMap::new(),
            started_messages: BTreeSet::new(),
            tools_by_block: BTreeMap::new(),
            tools_by_id: BTreeMap::new(),
            streamed: BTreeSet::new(),
        }
    }

    /// A turn Claude Code starts on its own, between the person's messages: to read that a
    /// background task ended, or to go on with what such news asked of it. Nobody sent it, so it
    /// has no delivery receipt; `begin` starts it.
    pub fn unprompted(thread_id: String, turn_id: String) -> Self {
        let mut projector = Self::new(thread_id, turn_id, String::new(), String::new());
        projector.acknowledged = true;
        projector
    }

    /// The start of an unprompted turn.
    pub fn begin(&self) -> Vec<ProviderEvent> {
        vec![ProviderEvent::TurnStarted {
            turn: self.turn_id.clone(),
            started_at_ms: Some(whole_seconds(self.started_at_ms)),
        }]
    }

    /// A message Claude Code gives the agent in this turn rather than the person: the news that a
    /// background task ended. It is kept on the user's side, as Claude Code's transcript keeps it.
    pub fn note(&self, item_id: String, text: String) -> Vec<ProviderEvent> {
        let message = Content::Message { role: Role::User, text };
        vec![
            self.started(item_id.clone(), message.clone()),
            self.ended(item_id, message, ItemState::Completed),
        ]
    }

    /// Ends a turn that will see no result from Claude: one that only says what became of tasks
    /// whose process was closed.
    pub fn close(&self) -> Vec<ProviderEvent> {
        vec![ProviderEvent::TurnCompleted {
            turn: self.turn_id.clone(),
            state: ItemState::Completed,
            error: None,
            started_at_ms: Some(whole_seconds(self.started_at_ms)),
            completed_at_ms: Some(whole_seconds(now_ms())),
        }]
    }

    #[cfg(test)]
    fn acknowledged(&self) -> bool {
        self.acknowledged
    }

    /// Records that Claude acknowledged an interrupt of this turn. Claude then ends the turn with an
    /// error result (`error_during_execution`, seen on Claude Code 2.1.325 and 2.1.327), which is the
    /// person's stop: it is reported as interrupted, not as a failure.
    pub fn interrupt_acknowledged(&mut self) {
        self.interrupted = true;
    }

    /// Whether Claude's answer stands in for the replay of this message. Claude runs a slash
    /// command itself and, in a resumed session, answers without replaying it (seen on Claude Code
    /// 2.1.330), so the answer is the only proof it took the message. Any other message must be
    /// replayed before it counts as delivered.
    pub fn takes_answer_as_receipt(&self) -> bool {
        !self.acknowledged && self.submitted_text.trim_start().starts_with('/')
    }

    /// The turn's start, the person's message and the delivery receipt, once Claude has shown it
    /// took the message.
    fn receipt(&mut self, text: String) -> Vec<ProviderEvent> {
        self.acknowledged = true;
        let message = Content::Message { role: Role::User, text };
        vec![
            ProviderEvent::TurnStarted {
                turn: self.turn_id.clone(),
                started_at_ms: Some(whole_seconds(self.started_at_ms)),
            },
            self.started(self.user_item_id.clone(), message.clone()),
            self.ended(self.user_item_id.clone(), message, ItemState::Completed),
            ProviderEvent::Delivered { turn: self.turn_id.clone() },
        ]
    }

    /// What one line of Claude's output says about the turn, in the order it happened. What only
    /// draws the turn is read leniently (ADR 0005): a step that cannot be read is left out or shown
    /// without its detail. Only whose turn it is, and that it was delivered, are held to.
    pub fn project(&mut self, frame: OutputFrame) -> Result<Vec<ProviderEvent>> {
        let mut events = Vec::new();
        let answers = matches!(
            frame,
            OutputFrame::MessageStarted { .. } | OutputFrame::Assistant { .. } | OutputFrame::Result { .. }
        );
        if answers && self.takes_answer_as_receipt() {
            self.command_unreplayed = true;
            events.extend(self.receipt(self.submitted_text.clone()));
        }
        match frame {
            OutputFrame::UserReplay { text } if !self.acknowledged => {
                anyhow::ensure!(
                    text == self.submitted_text,
                    "Claude replayed a different user message"
                );
                events.extend(self.receipt(text));
            }
            OutputFrame::UserReplay { .. } => {}
            OutputFrame::MessageStarted { message_id, .. } => {
                // A message that was cut off and asked for again leaves its calls unfinished, and
                // the next one numbers its blocks from the start.
                self.tools_by_block.clear();
                self.streamed.insert(message_id.clone());
                self.active_message_id = Some(message_id);
            }
            OutputFrame::TextDelta { text, .. } => {
                if let Some(message_id) = self.active_message_id.clone() {
                    events.extend(self.says(message_id, text));
                }
            }
            OutputFrame::Assistant { message_id, texts, tools } => {
                if !self.streamed.contains(&message_id) {
                    for text in texts {
                        events.extend(self.says(message_id.clone(), text));
                    }
                }
                for tool in tools {
                    if self.streamed.insert(tool.id.clone()) {
                        events.push(self.calls(ProjectedTool::new(tool.id, tool.name, tool.input)));
                    }
                }
            }
            OutputFrame::ToolUse {
                block_index,
                id,
                name,
                input,
            } => {
                if self.tools_by_block.len() >= MAX_PENDING_TOOLS {
                    return Ok(events);
                }
                self.streamed.insert(id.clone());
                self.tools_by_block.insert(block_index, ProjectedTool::new(id, name, input));
            }
            OutputFrame::ToolInputDelta {
                block_index,
                partial_json,
            } => {
                // Blocks that are not calls of ours (a tool the API runs itself) stream input too.
                if let Some(tool) = self.tools_by_block.get_mut(&block_index) {
                    tool.take_input(&partial_json);
                }
            }
            OutputFrame::ContentBlockEnded { block_index } => {
                if let Some(tool) = self.tools_by_block.remove(&block_index) {
                    events.push(self.calls(tool));
                }
            }
            OutputFrame::ToolResults(results) => {
                for result in results {
                    let Some(tool) = self.tools_by_id.remove(&result.id) else {
                        continue;
                    };
                    let (output, state) = crate::tool_outcome(result.output, result.is_error);
                    events.push(self.ended(result.id, tool.step(output), state));
                }
            }
            OutputFrame::SignedOut => events.push(ProviderEvent::SignedOut),
            OutputFrame::ControlRequest { .. } => {
                bail!("Claude control request reached the turn projection")
            }
            OutputFrame::Result {
                session_id,
                is_error,
                result,
                ..
            } => {
                anyhow::ensure!(
                    session_id == self.thread_id,
                    "Claude returned a different session identity"
                );
                // A command Claude ran itself streams no message: what it printed is only here.
                if self.command_unreplayed && self.started_messages.is_empty() && !is_error
                    && let Some(output) = result.as_ref().filter(|text| !text.is_empty())
                {
                    let id = format!("{}-command-output", self.turn_id);
                    events.push(self.started(id.clone(), answer(String::new())));
                    events.push(self.ended(id, answer(output.clone()), ItemState::Completed));
                }
                // Each message keeps what it streamed. The result's text is only the turn's last
                // message (or, on an error, why it failed), so giving it to every message of a
                // turn that spoke between tools repeated the last one in place of the others.
                for (message_id, streamed_text) in std::mem::take(&mut self.assistant_text) {
                    events.push(self.ended(message_id, answer(streamed_text), ItemState::Completed));
                }
                let state = match (is_error, self.interrupted) {
                    (true, true) => ItemState::Interrupted,
                    (true, false) => ItemState::Failed,
                    (false, _) => ItemState::Completed,
                };
                let error = (state == ItemState::Failed)
                    .then(|| result.as_deref().map(str::trim).filter(|text| !text.is_empty()))
                    .flatten()
                    .map(|text| text.chars().take(ERROR_MESSAGE_CHARS).collect());
                events.push(ProviderEvent::TurnCompleted {
                    turn: self.turn_id.clone(),
                    state,
                    error,
                    started_at_ms: Some(whole_seconds(self.started_at_ms)),
                    completed_at_ms: Some(whole_seconds(now_ms())),
                });
            }
            OutputFrame::Initialized { .. }
            | OutputFrame::ControlResponse { .. }
            | OutputFrame::ControlCancelled { .. }
            | OutputFrame::Other
            | OutputFrame::Limits(_)
            | OutputFrame::BackgroundTasks(_)
            | OutputFrame::TaskEnded { .. }
            | OutputFrame::Unknown { .. } => {}
        }
        Ok(events)
    }

    /// More of what a message says.
    fn says(&mut self, message_id: String, text: String) -> Vec<ProviderEvent> {
        let mut events = Vec::new();
        if self.started_messages.insert(message_id.clone()) {
            events.push(self.started(message_id.clone(), answer(String::new())));
        }
        self.assistant_text.entry(message_id.clone()).or_default().push_str(&text);
        events.push(ProviderEvent::TextDelta { turn: self.turn_id.clone(), item: message_id, text });
        events
    }

    /// A tool call whose input has all arrived.
    fn calls(&mut self, mut tool: ProjectedTool) -> ProviderEvent {
        tool.finish_input();
        let started = self.started(tool.id.clone(), tool.step(String::new()));
        self.tools_by_id.insert(tool.id.clone(), tool);
        started
    }

    fn started(&self, id: String, content: Content) -> ProviderEvent {
        ProviderEvent::Item(Item {
            turn: self.turn_id.clone(),
            id,
            content,
            state: ItemState::Running,
            started_at_ms: Some(now_ms()),
            completed_at_ms: None,
        })
    }

    fn ended(&self, id: String, content: Content, state: ItemState) -> ProviderEvent {
        ProviderEvent::Item(Item {
            turn: self.turn_id.clone(),
            id,
            content,
            state,
            started_at_ms: None,
            completed_at_ms: Some(now_ms()),
        })
    }
}

impl ProjectedTool {
    fn new(id: String, name: String, initial_input: Value) -> Self {
        Self {
            id,
            name,
            initial_input,
            input: Value::Null,
            partial_input: String::new(),
            cut: false,
            command: String::new(),
        }
    }

    /// Takes in more of the streamed input, up to what a step keeps. The call itself is Claude
    /// Code's to run and its approval carries the input in full, so this only decides what is shown.
    fn take_input(&mut self, partial_json: &str) {
        if self.cut || self.partial_input.len() + partial_json.len() > MAX_TOOL_INPUT_BYTES {
            self.cut = true;
            self.partial_input = String::new();
            return;
        }
        self.partial_input.push_str(partial_json);
    }

    fn finish_input(&mut self) {
        self.input = if self.cut {
            Value::Null
        } else if self.partial_input.is_empty() {
            std::mem::take(&mut self.initial_input)
        } else {
            serde_json::from_str(&self.partial_input).unwrap_or_default()
        };
        self.command = match self.input.get("command").and_then(Value::as_str) {
            Some(command) => command.to_owned(),
            None => format!("{} {}", self.name, bounded_content_text(Some(&self.input))),
        };
    }

    /// The tool call as a step of the turn, with what it has printed so far.
    fn step(&self, output: String) -> Content {
        Content::Tool {
            kind: TOOL_STEP.into(),
            label: command_label(Some(&self.command)),
            output,
            input: bound_input(&self.input),
            exit_code: None,
            duration_ms: None,
        }
    }
}

fn answer(text: String) -> Content {
    Content::Message { role: Role::Assistant, text }
}

/// A turn's times are kept in whole seconds, as every provider's saved history reports them, so
/// a turn reads the same live and after it is read back.
fn whole_seconds(ms: u64) -> u64 {
    ms / 1000 * 1000
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default()
}

pub const MAX_PENDING_TOOLS: usize = 64;
/// The longest reason a failed turn passes on: it is a line under the chat, not a log.
const ERROR_MESSAGE_CHARS: usize = 1024;
const MAX_TOOL_INPUT_BYTES: usize = 64 * 1024;
/// The kind every tool call is kept under: the history shows a tool call as a command step.
const TOOL_STEP: &str = "commandExecution";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn projector() -> TurnProjector {
        TurnProjector::new(
            "session-1".into(),
            "turn-1".into(),
            "show status".into(),
            "user-1".into(),
        )
    }

    fn command(text: &str) -> TurnProjector {
        TurnProjector::new("session-1".into(), "turn-1".into(), text.into(), "user-1".into())
    }

    #[test]
    fn a_slash_command_claude_ran_itself_is_delivered_by_its_answer_and_shows_what_it_printed() {
        let mut projector = command("/cost");

        let events = projector.project(result(false, Some("14% of the week used"))).unwrap();

        assert!(matches!(events.first(), Some(ProviderEvent::TurnStarted { turn, .. }) if turn == "turn-1"));
        assert!(matches!(&item(&events[2]).content, Content::Message { role: Role::User, text } if text == "/cost"));
        assert_eq!(events[3], ProviderEvent::Delivered { turn: "turn-1".into() });
        let printed = item(&events[5]);
        assert!(matches!(&printed.content, Content::Message { role: Role::Assistant, text } if text == "14% of the week used"));
        assert!(matches!(events.last(), Some(ProviderEvent::TurnCompleted { state: ItemState::Completed, .. })));
    }

    #[test]
    fn a_slash_command_claude_answers_as_a_message_is_delivered_when_the_answer_starts() {
        let mut projector = command("/bw");

        let events = projector
            .project(OutputFrame::MessageStarted { message_id: "message-1".into(), model: "model".into() })
            .unwrap();

        assert_eq!(events.last(), Some(&ProviderEvent::Delivered { turn: "turn-1".into() }));
        assert!(projector.acknowledged());
        assert!(!projector.takes_answer_as_receipt());
    }

    #[test]
    fn an_ordinary_message_is_never_delivered_by_an_answer_alone() {
        let mut projector = projector();

        let events = projector.project(result(false, Some("done"))).unwrap();

        assert!(!projector.takes_answer_as_receipt());
        assert!(!projector.acknowledged());
        assert!(!events.iter().any(|event| matches!(event, ProviderEvent::Delivered { .. })));
    }

    fn result(is_error: bool, text: Option<&str>) -> OutputFrame {
        OutputFrame::Result {
            session_id: "session-1".into(),
            is_error,
            result: text.map(str::to_owned),
            task_news: false,
        }
    }

    fn item(event: &ProviderEvent) -> &Item {
        let ProviderEvent::Item(item) = event else {
            panic!("{event:?}");
        };
        item
    }

    #[test]
    fn acknowledges_only_the_exact_submitted_message_once() {
        let mut projector = projector();
        assert!(
            projector
                .project(OutputFrame::UserReplay {
                    text: "different prompt".into()
                })
                .is_err()
        );
        assert!(!projector.acknowledged());

        let events = projector
            .project(OutputFrame::UserReplay {
                text: "show status".into(),
            })
            .unwrap();
        assert!(matches!(events.first(), Some(ProviderEvent::TurnStarted { turn, .. }) if turn == "turn-1"));
        assert_eq!(events.last(), Some(&ProviderEvent::Delivered { turn: "turn-1".into() }));
        assert!(projector.acknowledged());
        // The submitted message enters the turn as the person's own.
        let message = Content::Message { role: Role::User, text: "show status".into() };
        assert_eq!((&item(&events[1]).content, &item(&events[1]).state), (&message, &ItemState::Running));
        assert_eq!((&item(&events[2]).content, &item(&events[2]).state), (&message, &ItemState::Completed));
        assert_eq!(item(&events[2]).id, "user-1");
        assert!(
            projector
                .project(OutputFrame::UserReplay {
                    text: "show status".into()
                })
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn projects_tool_input_only_after_the_complete_json_arrives() {
        let mut projector = projector();
        projector
            .project(OutputFrame::ToolUse {
                block_index: 2,
                id: "tool-1".into(),
                name: "Bash".into(),
                input: json!({}),
            })
            .unwrap();
        assert!(
            projector
                .project(OutputFrame::ToolInputDelta {
                    block_index: 2,
                    partial_json: "{\"command\":\"pwd\"}".into(),
                })
                .unwrap()
                .is_empty()
        );
        let started = projector
            .project(OutputFrame::ContentBlockEnded { block_index: 2 })
            .unwrap();
        assert!(matches!(
            started.as_slice(),
            [ProviderEvent::Item(Item { content: Content::Tool { label, .. }, state: ItemState::Running, .. })] if label == "pwd"
        ));

        let completed = projector
            .project(OutputFrame::ToolResults(vec![crate::ToolResult {
                id: "tool-1".into(),
                output: "done".into(),
                is_error: false,
            }]))
            .unwrap();
        assert!(matches!(
            completed.as_slice(),
            [ProviderEvent::Item(Item { content: Content::Tool { output, .. }, state: ItemState::Completed, .. })] if output == "done"
        ));
    }

    #[test]
    fn a_tool_step_carries_its_full_input_and_times_through_start_and_completion() {
        let mut projector = projector();
        projector
            .project(OutputFrame::ToolUse {
                block_index: 0,
                id: "tool-1".into(),
                name: "TodoWrite".into(),
                input: json!({}),
            })
            .unwrap();
        projector
            .project(OutputFrame::ToolInputDelta {
                block_index: 0,
                partial_json: r#"{"todos":[{"content":"ship","status":"pending"}]}"#.into(),
            })
            .unwrap();
        let todos = Some(json!({"todos":[{"content":"ship","status":"pending"}]}));
        let started = projector
            .project(OutputFrame::ContentBlockEnded { block_index: 0 })
            .unwrap();
        let completed = projector
            .project(OutputFrame::ToolResults(vec![crate::ToolResult {
                id: "tool-1".into(),
                output: "ok".into(),
                is_error: false,
            }]))
            .unwrap();
        let (begin, end) = (item(&started[0]), item(&completed[0]));
        let input = |item: &Item| match &item.content {
            Content::Tool { input, .. } => input.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(input(begin), todos);
        assert_eq!(input(end), todos);
        assert!(begin.started_at_ms.unwrap() > 0);
        assert!(end.completed_at_ms.unwrap() >= begin.started_at_ms.unwrap());
    }

    #[test]
    fn a_failed_tool_call_is_a_failed_step() {
        let mut projector = projector();
        projector
            .project(OutputFrame::ToolUse { block_index: 0, id: "tool-1".into(), name: "Bash".into(), input: json!({"command":"false"}) })
            .unwrap();
        projector.project(OutputFrame::ContentBlockEnded { block_index: 0 }).unwrap();

        let completed = projector
            .project(OutputFrame::ToolResults(vec![crate::ToolResult { id: "tool-1".into(), output: "no".into(), is_error: true }]))
            .unwrap();

        assert_eq!(item(&completed[0]).state, ItemState::Failed);
    }

    #[test]
    fn an_error_result_after_an_acknowledged_interrupt_is_an_interrupted_turn() {
        let status = |interrupted: bool, is_error: bool| {
            let mut projector = projector();
            if interrupted {
                projector.interrupt_acknowledged();
            }
            let events = projector.project(result(is_error, None)).unwrap();
            let Some(ProviderEvent::TurnCompleted { state, .. }) = events.last() else {
                panic!("turn completion");
            };
            state.clone()
        };
        assert_eq!(status(true, true), ItemState::Interrupted);
        assert_eq!(status(false, true), ItemState::Failed, "an error nobody asked for is a failure");
        assert_eq!(status(true, false), ItemState::Completed, "a turn that ended before the stop is complete");
    }

    #[test]
    fn a_failed_turn_says_why_and_keeps_its_streamed_answer() {
        let mut projector = projector();
        projector
            .project(OutputFrame::MessageStarted { message_id: "message-1".into(), model: "model".into() })
            .unwrap();
        projector.project(OutputFrame::TextDelta { block_index: 0, text: "partial".into() }).unwrap();

        let events = projector.project(result(true, Some(" API Error: 529 overloaded \n"))).unwrap();

        let answer: Vec<&str> = events.iter().filter_map(|event| match event {
            ProviderEvent::Item(Item { content: Content::Message { role: Role::Assistant, text }, state: ItemState::Completed, .. }) => Some(text.as_str()),
            _ => None,
        }).collect();
        assert_eq!(answer, ["partial"], "the reason is not the answer");
        assert!(matches!(
            events.last(),
            Some(ProviderEvent::TurnCompleted { state: ItemState::Failed, error: Some(error), .. }) if error == "API Error: 529 overloaded"
        ));
    }

    #[test]
    fn every_message_of_a_turn_keeps_its_own_text_when_the_turn_ends() {
        let mut projector = projector();
        for (message_id, text) in [("message-1", "I'll start the helpers."), ("message-2", "Four helpers are running.")] {
            projector
                .project(OutputFrame::MessageStarted { message_id: message_id.into(), model: "model".into() })
                .unwrap();
            projector.project(OutputFrame::TextDelta { block_index: 0, text: text.into() }).unwrap();
        }

        let events = projector.project(result(false, Some("Four helpers are running."))).unwrap();

        let ended: Vec<(&str, &str)> = events.iter().filter_map(|event| match event {
            ProviderEvent::Item(Item { id, content: Content::Message { role: Role::Assistant, text }, state: ItemState::Completed, .. }) => Some((id.as_str(), text.as_str())),
            _ => None,
        }).collect();
        assert_eq!(ended, [("message-1", "I'll start the helpers."), ("message-2", "Four helpers are running.")]);
    }

    #[test]
    fn a_turn_reason_is_given_only_for_a_failure_and_is_bounded() {
        let error = |interrupted: bool, text: &str| {
            let mut projector = projector();
            if interrupted {
                projector.interrupt_acknowledged();
            }
            match projector.project(result(true, Some(text))).unwrap().pop() {
                Some(ProviderEvent::TurnCompleted { error, .. }) => error,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(error(true, "stopped"), None, "a stop a person asked for is no error");
        assert_eq!(error(false, "  "), None, "a blank reason is none");
        assert_eq!(error(false, &"x".repeat(5000)).map(|e| e.chars().count()), Some(ERROR_MESSAGE_CHARS));
    }

    #[test]
    fn turn_events_carry_the_turn_times_in_whole_seconds() {
        let mut projector = projector();
        let started = projector
            .project(OutputFrame::UserReplay {
                text: "show status".into(),
            })
            .unwrap();
        let ProviderEvent::TurnStarted { started_at_ms: Some(began), .. } = &started[0] else {
            panic!("turn start");
        };
        let finished = projector.project(result(false, None)).unwrap();
        let Some(ProviderEvent::TurnCompleted { started_at_ms: Some(start), completed_at_ms: Some(end), .. }) = finished.last() else {
            panic!("turn completion");
        };
        assert!(*began > 0 && began % 1000 == 0 && end % 1000 == 0);
        assert!((start, end >= start) == (began, true));
    }

    #[test]
    fn a_control_request_never_reaches_the_projection() {
        let request = OutputFrame::ControlRequest { request_id: "request-1".into(), request: json!({}) };

        assert!(projector().project(request).is_err());
    }

    #[test]
    fn a_turn_claude_starts_itself_has_no_receipt_and_carries_the_news_that_started_it() {
        let mut turn = TurnProjector::unprompted("session-1".into(), "turn-2".into());
        assert!(matches!(turn.begin().as_slice(), [ProviderEvent::TurnStarted { turn, .. }] if turn == "turn-2"));
        let note = turn.note("note-1".into(), "<task-notification>x</task-notification>".into());
        assert!(matches!(&note[1], ProviderEvent::Item(Item { turn, content: Content::Message { role: Role::User, .. }, state: ItemState::Completed, .. }) if turn == "turn-2"));
        let mut events = Vec::new();
        for frame in [
            OutputFrame::UserReplay { text: "anything".into() },
            OutputFrame::MessageStarted { message_id: "m1".into(), model: "claude".into() },
            OutputFrame::TextDelta { block_index: 0, text: "Done.".into() },
            OutputFrame::Result { session_id: "session-1".into(), is_error: false, result: Some("Done.".into()), task_news: false },
        ] {
            events.extend(turn.project(frame).unwrap());
        }
        assert!(!events.iter().any(|event| matches!(event, ProviderEvent::Delivered { .. } | ProviderEvent::TurnStarted { .. })));
        assert!(matches!(events.last(), Some(ProviderEvent::TurnCompleted { state: ItemState::Completed, .. })));
        assert!(matches!(turn.close().as_slice(), [ProviderEvent::TurnCompleted { turn, .. }] if turn == "turn-2"));
    }

    fn parsed(line: serde_json::Value) -> OutputFrame {
        crate::parse_output_frame(&line.to_string()).unwrap()
    }

    fn tool_start(block_index: u64, id: &str) -> OutputFrame {
        OutputFrame::ToolUse { block_index, id: id.into(), name: "Write".into(), input: json!({}) }
    }

    fn tool_result(id: &str) -> OutputFrame {
        OutputFrame::ToolResults(vec![crate::ToolResult { id: id.into(), output: "done".into(), is_error: false }])
    }

    #[test]
    fn a_tool_call_too_long_to_keep_is_a_step_without_its_detail() {
        let mut projector = projector();
        projector.project(tool_start(0, "tool-1")).unwrap();
        let piece = "x".repeat(MAX_TOOL_INPUT_BYTES / 2 + 1);
        for partial_json in [format!("{{\"content\":\"{piece}"), format!("{piece}\"}}")] {
            projector.project(OutputFrame::ToolInputDelta { block_index: 0, partial_json }).unwrap();
        }

        let started = projector.project(OutputFrame::ContentBlockEnded { block_index: 0 }).unwrap();

        assert!(matches!(&item(&started[0]).content, Content::Tool { label, input: None, .. } if label == "Write "));
        let completed = projector.project(tool_result("tool-1")).unwrap();
        assert_eq!(item(&completed[0]).state, ItemState::Completed);
    }

    #[test]
    fn a_tool_call_whose_input_is_not_json_is_a_step_without_its_detail() {
        let mut projector = projector();
        projector.project(tool_start(0, "tool-1")).unwrap();
        projector.project(OutputFrame::ToolInputDelta { block_index: 0, partial_json: "{\"a\":".into() }).unwrap();

        let started = projector.project(OutputFrame::ContentBlockEnded { block_index: 0 }).unwrap();

        assert!(matches!(&item(&started[0]).content, Content::Tool { label, input: None, .. } if label == "Write "));
    }

    #[test]
    fn input_and_results_of_calls_nobody_saw_start_are_left_out() {
        let mut projector = projector();
        for frame in [
            OutputFrame::ToolInputDelta { block_index: 3, partial_json: "{}".into() },
            OutputFrame::ContentBlockEnded { block_index: 3 },
            tool_result("tool-9"),
            OutputFrame::TextDelta { block_index: 0, text: "outside a message".into() },
        ] {
            assert_eq!(projector.project(frame).unwrap(), []);
        }
    }

    #[test]
    fn a_call_cut_off_by_a_retried_answer_does_not_reach_into_the_next_message() {
        let mut projector = projector();
        projector.project(tool_start(0, "tool-1")).unwrap();
        projector.project(OutputFrame::ToolInputDelta { block_index: 0, partial_json: "{\"a\":".into() }).unwrap();

        projector.project(OutputFrame::MessageStarted { message_id: "message-2".into(), model: "model".into() }).unwrap();

        assert_eq!(projector.project(OutputFrame::ContentBlockEnded { block_index: 0 }).unwrap(), []);
    }

    #[test]
    fn calls_past_the_pending_limit_are_left_out_rather_than_ending_the_turn() {
        let mut projector = projector();
        for index in 0..=MAX_PENDING_TOOLS as u64 {
            projector.project(tool_start(index, &format!("tool-{index}"))).unwrap();
        }
        assert_eq!(projector.project(OutputFrame::ContentBlockEnded { block_index: MAX_PENDING_TOOLS as u64 }).unwrap(), []);
        assert_eq!(projector.project(OutputFrame::ContentBlockEnded { block_index: 0 }).unwrap().len(), 1);
    }

    #[test]
    fn an_answer_that_was_never_streamed_is_read_whole() {
        let mut projector = projector();
        let assistant = |content: serde_json::Value| {
            parsed(json!({"type":"assistant","message":{"id":"message-1","model":"claude","content":content}}))
        };

        let text = projector.project(assistant(json!([{"type":"text","text":"Looking."}]))).unwrap();
        let call = projector
            .project(assistant(json!([{"type":"tool_use","id":"tool-1","name":"Bash","input":{"command":"pwd"}}])))
            .unwrap();

        assert!(matches!(&text[1], ProviderEvent::TextDelta { item, text, .. } if item == "message-1" && text == "Looking."));
        assert!(matches!(&item(&call[0]).content, Content::Tool { label, .. } if label == "pwd"));
        assert_eq!(item(&projector.project(tool_result("tool-1")).unwrap()[0]).state, ItemState::Completed);
    }

    #[test]
    fn an_answer_that_was_streamed_is_not_read_twice() {
        let mut projector = projector();
        projector.project(OutputFrame::MessageStarted { message_id: "message-1".into(), model: "claude".into() }).unwrap();
        projector.project(OutputFrame::TextDelta { block_index: 0, text: "Looking.".into() }).unwrap();
        projector.project(tool_start(1, "tool-1")).unwrap();

        let whole = parsed(json!({"type":"assistant","message":{"id":"message-1","model":"claude","content":[
            {"type":"text","text":"Looking."},{"type":"tool_use","id":"tool-1","name":"Write","input":{}}]}}));
        assert_eq!(projector.project(whole).unwrap(), []);

        assert_eq!(projector.project(OutputFrame::ContentBlockEnded { block_index: 1 }).unwrap().len(), 1);
    }

    #[test]
    fn words_claude_code_puts_in_its_agents_mouth_are_not_an_answer() {
        // An error it reports is the turn's reason, and a helper's message is the helper's own.
        for frame in [
            json!({"type":"assistant","error":"overloaded","message":{"id":"m","model":"<synthetic>","content":[{"type":"text","text":"Overloaded"}]}}),
            json!({"type":"assistant","parent_tool_use_id":"tool-1","message":{"id":"m","model":"claude","content":[{"type":"text","text":"helper"}]}}),
        ] {
            assert_eq!(projector().project(parsed(frame)).unwrap(), []);
        }
        // Nor is the one that says nobody is signed in, which is said as that alone.
        let signed_out = json!({"type":"assistant","error":"authentication_failed","message":{"id":"m","model":"<synthetic>","content":[{"type":"text","text":"Please run /login"}]}});
        assert_eq!(projector().project(parsed(signed_out)).unwrap(), [ProviderEvent::SignedOut]);
    }

    #[test]
    fn stream_lines_missing_a_field_or_not_json_are_left_out() {
        for line in [
            "npm warn deprecated".to_owned(),
            "[]".to_owned(),
            json!({"no":"type"}).to_string(),
            json!({"type":"stream_event"}).to_string(),
            json!({"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"tool_use"}}}).to_string(),
            json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta"}}}).to_string(),
            json!({"type":"stream_event","event":{"type":"message_start","message":{}}}).to_string(),
            json!({"type":"user","message":{"content":[{"type":"tool_result"}]}}).to_string(),
        ] {
            let frame = crate::parse_output_frame(&line);
            assert!(matches!(frame, Ok(OutputFrame::Other | OutputFrame::Unknown { .. })), "{line}: {frame:?}");
        }
    }
}
