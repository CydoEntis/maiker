//! The parser's notes put together into the entries a helper's record shows.

use crate::conversation::ConversationId;
use crate::conversation::history::{Content, Entry, ItemState, Role, SourceId};
use maitty_provider::redact;
use maitty_provider_codex::history::{HistoryEvent, event};
use serde_json::Value;

pub(super) struct History {
    conversation: ConversationId,
    pub entries: Vec<Entry>,
}

impl History {
    pub fn new(conversation: ConversationId) -> Self {
        Self { conversation, entries: Vec::new() }
    }

    /// Takes one note. One the adapter cannot read adds nothing; the rest of the record still shows.
    pub fn take(&mut self, thread: &str, method: &str, params: &Value) {
        let Ok(Some(event)) = event(thread, method, params) else {
            return;
        };
        let conversation = self.conversation;
        let source = |turn, item| SourceId { conversation, turn, item };
        match event {
            HistoryEvent::ProviderError { .. } => {}
            HistoryEvent::Item { turn, item, content, state, started_at_ms, completed_at_ms } => {
                self.upsert(Entry { source: source(turn, item), content, state, started_at_ms, completed_at_ms });
            }
            HistoryEvent::Delta { turn, item, delta } => self.append(source(turn, item), &delta),
            HistoryEvent::TurnStatus { turn, state, started_at_ms, completed_at_ms } => {
                if matches!(state, ItemState::Failed | ItemState::Interrupted) {
                    for entry in &mut self.entries {
                        if entry.source.turn == turn && entry.state == ItemState::Running {
                            entry.state = state.clone();
                        }
                    }
                }
                self.upsert(Entry {
                    source: source(turn, String::new()),
                    content: Content::TurnStatus,
                    state,
                    started_at_ms,
                    completed_at_ms,
                });
            }
        }
    }

    fn upsert(&mut self, mut entry: Entry) {
        redact::redact_entry(&mut entry);
        let Some(old) = self.entries.iter_mut().find(|old| old.source == entry.source) else {
            self.entries.push(entry);
            return;
        };
        // A finished item wins over a replay of its start.
        if entry.state == ItemState::Running && old.state != ItemState::Running {
            return;
        }
        // A completion carries no start time.
        entry.started_at_ms = entry.started_at_ms.or(old.started_at_ms);
        *old = entry;
    }

    fn append(&mut self, source: SourceId, delta: &str) {
        if !self.entries.iter().any(|entry| entry.source == source) {
            self.upsert(Entry {
                source: source.clone(),
                content: Content::Message { role: Role::Assistant, text: String::new() },
                state: ItemState::Running,
                started_at_ms: None,
                completed_at_ms: None,
            });
        }
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.source == source)
            && entry.state == ItemState::Running
            && let Content::Message { text, .. } = &mut entry.content
        {
            text.push_str(delta);
            // A secret can arrive split across deltas, so the whole text is masked again.
            redact::redact_in_place(text);
        }
    }
}
