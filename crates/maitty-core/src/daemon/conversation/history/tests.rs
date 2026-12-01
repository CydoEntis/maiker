use super::*;
use serde_json::json;

pub(in crate::daemon::conversation) fn entry(index: usize) -> Entry {
    Entry {
        source: SourceId {
            conversation: ConversationId(1),
            turn: "turn".into(),
            item: index.to_string(),
        },
        content: Content::Message {
            role: Role::Assistant,
            text: format!("synthetic {index}"),
        },
        state: ItemState::Completed,
        started_at_ms: None,
        completed_at_ms: None,
    }
}
#[test]
fn completion_replay_replaces_the_stable_item_in_its_original_position() {
    let mut h = History::new(ConversationId(1));
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    h.apply(Update::UpsertItem(entry(2))).unwrap();
    let revision = h.revision;
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    assert_eq!(h.revision, revision);
    let mut changed = entry(1);
    changed.state = ItemState::Failed;
    h.apply(Update::UpsertItem(changed.clone())).unwrap();
    assert_eq!(
        h.read(None, 10, MAX_READ_BYTES).unwrap().entries,
        vec![changed, entry(2)]
    );
}
#[test]
fn identical_delta_chunks_are_legitimate_until_authoritative_completion() {
    let mut a = Attachments::default();
    a.attach(7, ConversationId(1));
    for _ in 0..2 {
        a.notification(
            ConversationId(1),
            "native",
            "item/agentMessage/delta",
            &json!({"threadId":"native","turnId":"turn","itemId":"1","delta":"same"}),
        )
        .unwrap();
    }
    let h = a.get(7).unwrap();
    assert_eq!(
        h.entries[0].content,
        Content::Message {
            role: Role::Assistant,
            text: "samesame".into()
        }
    );
    assert!(h.durable().entries.is_empty());
    a.reconnect(ConversationId(1)).unwrap();
    assert!(a.get(7).unwrap().entries.is_empty());
    a.notification(ConversationId(1), "native", "item/completed", &json!({"threadId":"native","turnId":"turn","item":{"id":"1","type":"agentMessage","text":"authoritative"}})).unwrap();
    assert_eq!(a.get(7).unwrap().entries.len(), 1);
    a.detach(7);
    assert!(a.get(7).is_none());
    a.attach(8, ConversationId(1));
    assert!(a.get(8).unwrap().entries.is_empty());
}
#[test]
fn turn_status_has_an_independent_stable_row_even_without_items() {
    let mut h = History::new(ConversationId(1));
    h.apply(Update::SetTurnStatus {
        turn: "turn".into(),
        state: ItemState::Running,
        started_at_ms: None,
        completed_at_ms: None,
    })
    .unwrap();
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    h.apply(Update::SetTurnStatus {
        turn: "turn".into(),
        state: ItemState::Failed,
        started_at_ms: None,
        completed_at_ms: None,
    })
    .unwrap();
    assert_eq!(h.entries.len(), 2);
    assert_eq!(h.entries[0].state, ItemState::Failed);
    assert_eq!(h.entries[1].state, ItemState::Completed);
}

#[test]
fn interrupting_a_turn_marks_its_running_tools_interrupted() {
    let mut history = History::new(ConversationId(1));
    let tool = |turn: &str| Entry {
        source: SourceId {
            conversation: ConversationId(1),
            turn: turn.into(),
            item: "command".into(),
        },
        content: Content::Tool {
            kind: "commandExecution".into(),
            output: String::new(),
            label: "Run command".into(),
            input: None,
            exit_code: None,
            duration_ms: None,
        },
        state: ItemState::Running,
        started_at_ms: None,
        completed_at_ms: None,
    };
    history
        .apply(Update::UpsertItem(tool("interrupted")))
        .unwrap();
    history.apply(Update::UpsertItem(tool("active"))).unwrap();

    history
        .apply(Update::SetTurnStatus {
            turn: "interrupted".into(),
            state: ItemState::Interrupted,
            started_at_ms: None,
            completed_at_ms: None,
        })
        .unwrap();

    assert_eq!(history.entries[0].state, ItemState::Interrupted);
    assert_eq!(history.entries[1].state, ItemState::Running);
}

#[test]
fn cursor_exhaustion_never_claims_native_completeness() {
    let mut h = History::new(ConversationId(1));
    assert_eq!(
        h.read(None, 1, MAX_READ_BYTES).unwrap().completeness,
        Completeness::Unknown
    );
    h.set_completeness(Completeness::Loading).unwrap();
    for i in 0..3 {
        h.apply(Update::UpsertItem(entry(i))).unwrap();
    }
    let first = h.read(None, 2, MAX_READ_BYTES).unwrap();
    let last = h.read(first.next.as_ref(), 2, MAX_READ_BYTES).unwrap();
    assert_eq!(last.entries, vec![entry(2)]);
    assert!(last.next.is_none());
    assert_eq!(last.completeness, Completeness::Loading);
    h.set_completeness(Completeness::Complete).unwrap();
    assert_eq!(
        h.read(first.next.as_ref(), 2, MAX_READ_BYTES),
        Err(ReadError::StaleCursor)
    );
}
#[test]
fn cursor_is_invalidated_by_content_updates_and_other_conversations() {
    let mut h = History::new(ConversationId(1));
    h.apply(Update::UpsertItem(entry(0))).unwrap();
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    let first = h.read(None, 1, MAX_READ_BYTES).unwrap();
    let other = History::new(ConversationId(2));
    assert_eq!(
        other.read(first.next.as_ref(), 1, MAX_READ_BYTES),
        Err(ReadError::StaleCursor)
    );
    let mut changed = entry(1);
    changed.state = ItemState::Failed;
    h.apply(Update::UpsertItem(changed)).unwrap();
    assert_eq!(
        h.read(first.next.as_ref(), 1, MAX_READ_BYTES),
        Err(ReadError::StaleCursor)
    );
}
#[test]
fn a_page_stays_within_its_bounds_and_an_entry_larger_than_them_is_a_page_of_its_own() {
    let mut h = History::new(ConversationId(1));
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    h.apply(Update::UpsertItem(entry(2))).unwrap();
    let one = h.read(None, 1, MAX_READ_BYTES).unwrap();
    let limit = serde_json::to_vec(&one).unwrap().len();
    let page = h.read(None, 2, limit).unwrap();
    assert_eq!(page.entries.len(), 1);
    assert!(serde_json::to_vec(&page).unwrap().len() <= limit);
    let alone = h.read(None, 2, 1).unwrap();
    assert_eq!(alone.entries, vec![entry(1)], "whole, whatever its size");
    let rest = h.read(alone.next.as_ref(), 2, 1).unwrap();
    assert_eq!(rest.entries, vec![entry(2)]);
    assert_eq!(rest.next, None);
    assert_eq!(
        h.read(None, 0, MAX_READ_BYTES),
        Err(ReadError::InvalidLimit)
    );
}
fn saying(index: usize, text: String) -> Entry {
    Entry {
        content: Content::Message { role: Role::User, text },
        ..entry(index)
    }
}
#[test]
fn the_longest_message_is_read_whole_with_what_is_around_it() {
    let longest = "\u{1}".repeat(crate::protocol::CHAT_MESSAGE_MAX_BYTES);
    let mut h = History::new(ConversationId(1));
    for said in [entry(1), saying(2, longest), entry(3)] {
        h.apply(Update::UpsertItem(said)).unwrap();
    }
    let mut read = Vec::new();
    let mut cursor = None;
    loop {
        let page = h.read(cursor.as_ref(), 10, MAX_READ_BYTES).unwrap();
        read.extend(page.entries);
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(read, h.entries);
}
#[test]
fn an_entry_too_large_to_show_is_cut_and_says_so() {
    let mut h = History::new(ConversationId(1));
    h.apply(Update::UpsertItem(saying(1, "é".repeat(MAX_ENTRY_BYTES)))).unwrap();
    h.apply(Update::UpsertItem(Entry {
        content: Content::Tool {
            kind: "Write".into(),
            output: "done".into(),
            label: "a file".into(),
            input: Some(json!({ "content": "x".repeat(MAX_ENTRY_BYTES) })),
            exit_code: None,
            duration_ms: None,
        },
        ..entry(2)
    }))
    .unwrap();
    let first = h.read(None, 10, MAX_READ_BYTES).unwrap();
    let Content::Message { text, .. } = &first.entries[0].content else { panic!("{first:?}") };
    assert!(text.starts_with('é') && text.ends_with(CUT_NOTE));
    assert!(serde_json::to_vec(&first.entries).unwrap().len() <= MAX_ENTRY_BYTES + 2);
    let second = h.read(first.next.as_ref(), 10, MAX_READ_BYTES).unwrap();
    assert!(matches!(&second.entries[0].content, Content::Tool { input: None, output, .. } if output == "done"));
    assert_eq!(second.next, None);
}
#[test]
fn wrong_thread_and_unsupported_input_mark_history_incomplete_without_raw_payload() {
    let mut a = Attachments::default();
    a.attach(1, ConversationId(1));
    a.notification(
        ConversationId(1),
        "native",
        "item/completed",
        &json!({"threadId":"other"}),
    )
    .unwrap();
    assert_eq!(
        a.get(1).unwrap().completeness,
        Completeness::Incomplete(IncompleteReason::InvalidEvent)
    );
    a.notification(ConversationId(1), "native", "item/completed", &json!({"threadId":"native","turnId":"turn","item":{"id":"1","type":"userMessage","content":[{"type":"image","url":"synthetic"}]}})).unwrap();
    assert!(matches!(
        &a.get(1).unwrap().entries[0].content,
        Content::Message { text, .. } if text == "[image]"
    ));
}
#[test]
fn authoritative_hydration_replaces_drafts_in_native_order() {
    let mut h = History::new(ConversationId(1));
    h.apply(Update::AppendDelta {
        source: entry(1).source,
        delta: "uncertain".into(),
    })
    .unwrap();
    h.reconnect().unwrap();
    h.hydrate(vec![entry(20), entry(1)], Completeness::Complete)
        .unwrap();
    let page = h.read(None, 10, MAX_READ_BYTES).unwrap();
    assert_eq!(page.entries, vec![entry(20), entry(1)]);
    assert_eq!(page.completeness, Completeness::Complete);
    assert!(
        h.hydrate(vec![entry(1), entry(1)], Completeness::Complete)
            .is_err()
    );
}
#[test]
fn provider_tool_lifecycle_replaces_one_row_and_preserves_failed_status() {
    let mut a = Attachments::default();
    a.attach(1, ConversationId(1));
    for (method, status) in [
        ("item/started", "inProgress"),
        ("item/completed", "failed"),
        ("item/completed", "failed"),
    ] {
        a.notification(ConversationId(1), "native", method, &json!({"threadId":"native","turnId":"turn","item":{"id":"1","type":"commandExecution","command":"pwsh -NoProfile -Command Write-Output smoke","aggregatedOutput":"synthetic output","status":status}})).unwrap();
    }
    assert_eq!(a.get(1).unwrap().entries.len(), 1);
    assert_eq!(a.get(1).unwrap().entries[0].state, ItemState::Failed);
    assert!(matches!(
        &a.get(1).unwrap().entries[0].content,
        Content::Tool { label, .. } if label == "pwsh -NoProfile -Command Write-Output smoke"
    ));
    a.notification(ConversationId(1), "native", "item/completed", &json!({"threadId":"native","turnId":"turn","item":{"id":"2","type":"unknownTool","secret":"not retained"}})).unwrap();
    let unknown = &a.get(1).unwrap().entries[1];
    assert!(matches!(&unknown.content, Content::Tool { kind, .. } if kind == "unknownTool"));
    assert!(!format!("{unknown:?}").contains("not retained"));
    assert!(!matches!(a.get(1).unwrap().completeness, Completeness::Incomplete(_)));
    a.notification(
        ConversationId(1),
        "native",
        "turn/completed",
        &json!({"threadId":"native","turn":{"id":"turn","status":"completed"}}),
    )
    .unwrap();
    a.notification(ConversationId(1), "native", "ignored", &json!({}))
        .unwrap();
}

#[test]
fn a_token_that_straddles_the_reasoning_cut_is_masked_before_it() {
    let token = format!("ghp_{}", "aB3d".repeat(9));
    // The token starts a few bytes before the 64 KiB cut, so cutting first would leave a prefix
    // no pattern matches.
    let text = format!("{} {token}", "x".repeat(64 * 1024 - 10));
    let mut attachments = Attachments::default();
    attachments.attach(1, ConversationId(1));
    attachments
        .notification(
            ConversationId(1),
            "native",
            "item/completed",
            &json!({"threadId": "native", "turnId": "turn", "item": {
                "id": "thought", "type": "reasoning", "summary": [text], "content": []
            }}),
        )
        .unwrap();
    let Content::Reasoning { text } = &attachments.get(1).unwrap().entries[0].content else {
        panic!("not a reasoning item");
    };
    assert!(!text.contains("ghp_"), "{}", &text[text.len().saturating_sub(60)..]);
}

#[test]
fn a_codex_reasoning_summary_is_kept_as_its_own_item_and_hidden_reasoning_is_not() {
    let mut attachments = Attachments::default();
    attachments.attach(1, ConversationId(1));
    let mut completed = |item: serde_json::Value| {
        attachments
            .notification(
                ConversationId(1),
                "native",
                "item/completed",
                &json!({"threadId": "native", "turnId": "turn", "item": item}),
            )
            .unwrap();
    };

    completed(json!({
        "id": "private",
        "type": "reasoning",
        "summary": [],
        "content": ["raw reasoning that is never read"],
    }));
    completed(json!({
        "id": "thought",
        "type": "reasoning",
        "summary": ["**Weighing two fixes**", "The parser one is smaller.\u{1b}[31m"],
        "content": [],
    }));

    let history = attachments.get(1).unwrap();
    assert_eq!(history.entries.len(), 1);
    assert_eq!(history.entries[0].source.item, "thought");
    assert_eq!(history.entries[0].state, ItemState::Completed);
    assert_eq!(
        history.entries[0].content,
        Content::Reasoning {
            text: "**Weighing two fixes**\n\nThe parser one is smaller.".into()
        }
    );
    assert_eq!(history.completeness, Completeness::Unknown);
}

#[test]
fn authoritative_items_ignore_replayed_deltas_and_starts_and_hydration_dies_with_attachment() {
    let mut h = History::new(ConversationId(1));
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    h.apply(Update::AppendDelta {
        source: entry(1).source,
        delta: "replayed".into(),
    })
    .unwrap();
    assert_eq!(h.entries, vec![entry(1)]);
    // A completed item cannot regress when its start is replayed.
    let mut started = entry(1);
    started.state = ItemState::Running;
    h.apply(Update::UpsertItem(started)).unwrap();
    assert_eq!(h.entries, vec![entry(1)]);
    let mut a = Attachments::default();
    a.attach(4, ConversationId(1));
    a.hydrate_native(4, h.clone()).unwrap();
    assert_eq!(a.get(4).unwrap().entries, vec![entry(1)]);
    a.detach(4);
    assert!(a.hydrate_native(4, h).is_err());
}
#[test]
fn hydrated_active_prefix_survives_following_delta() {
    let mut h = History::new(ConversationId(1));
    let mut active = entry(1);
    active.state = ItemState::Running;
    active.content = Content::Message {
        role: Role::Assistant,
        text: "synthetic prefix".into(),
    };
    h.hydrate(vec![active], Completeness::Complete).unwrap();
    h.apply(Update::AppendDelta {
        source: entry(1).source,
        delta: " suffix".into(),
    })
    .unwrap();
    assert_eq!(
        h.entries[0].content,
        Content::Message {
            role: Role::Assistant,
            text: "synthetic prefix suffix".into()
        }
    );
}
#[test]
fn hydrated_active_content_never_enters_a_complete_durable_projection() {
    let mut h = History::new(ConversationId(1));
    let mut active = entry(1);
    active.state = ItemState::Running;
    h.hydrate(vec![active], Completeness::Complete).unwrap();
    let saved = h.durable();
    assert!(saved.entries.is_empty());
    assert_ne!(saved.completeness, Completeness::Complete);
}
#[test]
fn empty_delta_preserves_content_and_existing_cursor() {
    let mut h = History::new(ConversationId(1));
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    h.apply(Update::UpsertItem(entry(2))).unwrap();
    let cursor = h.read(None, 1, MAX_READ_BYTES).unwrap().next.unwrap();
    let before = h.clone();
    h.apply(Update::AppendDelta {
        source: entry(3).source,
        delta: String::new(),
    })
    .unwrap();
    assert_eq!(h, before);
    assert_eq!(
        h.read(Some(&cursor), 2, MAX_READ_BYTES).unwrap().entries,
        vec![entry(2)]
    );
}
#[test]
fn an_exhausted_revision_refuses_every_change_and_leaves_content_and_cursors_alone() {
    // The last available revision is used once, without wrapping.
    let mut h = History::new(ConversationId(1));
    h.revision = u64::MAX - 1;
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    assert_eq!(h.revision, u64::MAX);
    let before = h.clone();
    assert_eq!(
        h.set_completeness(Completeness::Complete),
        Err(IncompleteReason::RevisionExhausted)
    );
    assert_eq!(h, before);
    assert_eq!(
        h.apply(Update::AppendDelta {
            source: entry(2).source,
            delta: "synthetic".into()
        }),
        Err(IncompleteReason::RevisionExhausted)
    );
    assert_eq!(h, before);
    assert_eq!(
        h.hydrate(vec![entry(3)], Completeness::Complete),
        Err(IncompleteReason::RevisionExhausted)
    );
    assert_eq!(h, before);
    assert_eq!(h.reconnect(), Err(IncompleteReason::RevisionExhausted));
    assert_eq!(h, before);

    // A cursor taken before the refusal still reads.
    let mut h = History::new(ConversationId(1));
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    h.apply(Update::UpsertItem(entry(2))).unwrap();
    h.revision = u64::MAX;
    let cursor = h.read(None, 1, MAX_READ_BYTES).unwrap().next.unwrap();
    let before = h.clone();
    assert_eq!(
        h.apply(Update::UpsertItem(entry(3))),
        Err(IncompleteReason::RevisionExhausted)
    );
    assert_eq!(h, before);
    assert_eq!(
        h.read(Some(&cursor), 1, MAX_READ_BYTES).unwrap().entries,
        vec![entry(2)]
    );
}
#[test]
fn an_attachment_at_or_near_its_last_revision_is_never_partly_changed() {
    // An imported history whose revisions are spent cannot replace an attachment.
    let mut attachments = Attachments::default();
    attachments.attach(1, ConversationId(1));
    let mut original = History::new(ConversationId(1));
    original.apply(Update::UpsertItem(entry(1))).unwrap();
    attachments.hydrate_native(1, original).unwrap();
    let before = attachments.get(1).unwrap().clone();
    for revision in [u64::MAX, u64::MAX - 1] {
        let mut imported = History::new(ConversationId(1));
        imported.apply(Update::UpsertItem(entry(2))).unwrap();
        imported.revision = revision;
        if revision == u64::MAX {
            assert!(attachments.hydrate_native(1, imported.clone()).is_err());
            assert_eq!(attachments.get(1), Some(&before));
        }
        assert!(attachments.hydrate_cached(1, imported).is_err());
        assert_eq!(attachments.get(1), Some(&before));
    }

    // A cached history near the end uses only the revisions left, then refuses a reconnect.
    let mut attachments = Attachments::default();
    attachments.attach(1, ConversationId(1));
    let mut imported = History::new(ConversationId(1));
    imported.apply(Update::UpsertItem(entry(1))).unwrap();
    imported.revision = u64::MAX - 2;
    attachments.hydrate_cached(1, imported).unwrap();
    let h = attachments.get(1).unwrap();
    assert_eq!(h.revision, u64::MAX);
    assert_eq!(h.entries, vec![entry(1)]);
    let before = h.clone();
    assert_eq!(
        attachments.reconnect(ConversationId(1)),
        Err(IncompleteReason::RevisionExhausted)
    );
    assert_eq!(attachments.get(1), Some(&before));

    // One spent attachment stops a notification or reconnect for every attachment of the conversation.
    let mut attachments = Attachments::default();
    for attachment in [1, 2] {
        attachments.attach(attachment, ConversationId(1));
    }
    attachments.histories.get_mut(&2).unwrap().revision = u64::MAX;
    let first = attachments.get(1).unwrap().clone();
    let second = attachments.get(2).unwrap().clone();
    assert_eq!(attachments.notification(ConversationId(1), "native", "item/completed", &json!({"threadId":"native","turnId":"turn","item":{"id":"1","type":"agentMessage","text":"synthetic"}})), Err(IncompleteReason::RevisionExhausted));
    assert_eq!(attachments.get(1), Some(&first));
    assert_eq!(attachments.get(2), Some(&second));
    assert_eq!(
        attachments.reconnect(ConversationId(1)),
        Err(IncompleteReason::RevisionExhausted)
    );
    assert_eq!(attachments.get(1), Some(&first));
    assert_eq!(attachments.get(2), Some(&second));
}

fn running(index: usize) -> Entry {
    let mut running = entry(index);
    running.state = ItemState::Running;
    running
}

fn sources(page: &Page) -> Vec<String> {
    page.entries.iter().map(|e| e.source.item.clone()).collect()
}

#[test]
fn a_resume_cursor_reads_only_what_was_added_or_changed_since() {
    let mut h = History::new(ConversationId(1));
    for i in 0..5 {
        h.apply(Update::UpsertItem(entry(i))).unwrap();
    }
    let first = h.read(None, 128, MAX_READ_BYTES).unwrap();
    assert_eq!(first.entries.len(), 5);
    assert!(!first.reset);
    let resume = first.resume.clone().unwrap();

    // Nothing happened: nothing comes back.
    let quiet = h.read(Some(&resume), 128, MAX_READ_BYTES).unwrap();
    assert!(quiet.entries.is_empty() && quiet.next.is_none() && !quiet.reset);

    // An old row changes in place and a new one is added.
    let mut changed = entry(1);
    changed.state = ItemState::Failed;
    h.apply(Update::UpsertItem(changed.clone())).unwrap();
    h.apply(Update::UpsertItem(entry(5))).unwrap();
    let news = h.read(Some(&resume), 128, MAX_READ_BYTES).unwrap();
    assert_eq!(news.entries, vec![changed, entry(5)]);
    assert!(!news.reset);

    // A message growing by deltas is a change of that row alone.
    let again = news.resume.clone().unwrap();
    h.apply(Update::AppendDelta {
        source: running(7).source,
        delta: "x".into(),
    })
    .unwrap();
    assert_eq!(
        sources(&h.read(Some(&again), 128, MAX_READ_BYTES).unwrap()),
        ["7"]
    );
}

#[test]
fn a_turn_ending_marks_the_rows_it_closed_as_changed() {
    let mut h = History::new(ConversationId(1));
    h.apply(Update::UpsertItem(running(1))).unwrap();
    h.apply(Update::UpsertItem(entry(2))).unwrap();
    let resume = h.read(None, 128, MAX_READ_BYTES).unwrap().resume.unwrap();

    h.apply(Update::SetTurnStatus {
        turn: "turn".into(),
        state: ItemState::Interrupted,
        started_at_ms: None,
        completed_at_ms: None,
    })
    .unwrap();

    let page = h.read(Some(&resume), 128, MAX_READ_BYTES).unwrap();
    assert!(
        page.entries
            .iter()
            .any(|e| e.source.item == "1" && e.state == ItemState::Interrupted)
    );
}

#[test]
fn a_delta_read_pages_and_a_change_made_between_its_pages_is_not_missed() {
    let mut h = History::new(ConversationId(1));
    for i in 0..6 {
        h.apply(Update::UpsertItem(entry(i))).unwrap();
    }
    let resume = h.read(None, 128, MAX_READ_BYTES).unwrap().resume.unwrap();
    for i in 0..6 {
        let mut changed = entry(i);
        changed.state = ItemState::Failed;
        h.apply(Update::UpsertItem(changed)).unwrap();
    }

    let first = h.read(Some(&resume), 2, MAX_READ_BYTES).unwrap();
    assert_eq!(sources(&first), ["0", "1"]);
    // Row 0, already delivered, changes again while the later pages are being fetched.
    let mut again = entry(0);
    again.state = ItemState::Interrupted;
    h.apply(Update::UpsertItem(again.clone())).unwrap();
    let second = h.read(first.next.as_ref(), 2, MAX_READ_BYTES).unwrap();
    let third = h.read(second.next.as_ref(), 2, MAX_READ_BYTES).unwrap();
    assert_eq!(sources(&second), ["2", "3"]);
    assert_eq!(sources(&third), ["4", "5"]);
    assert!(third.next.is_none());

    // The cursor to read from next starts where the first page did, so row 0's second change shows.
    let after = h.read(third.resume.as_ref(), 128, MAX_READ_BYTES).unwrap();
    assert_eq!(after.entries, vec![again]);
}

#[test]
fn a_history_that_was_rebuilt_answers_a_resume_cursor_with_a_reset_from_the_start() {
    // A reconnect that drops nothing keeps a resume cursor valid.
    let mut h = History::new(ConversationId(1));
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    let resume = h.read(None, 128, MAX_READ_BYTES).unwrap().resume.unwrap();
    h.reconnect().unwrap();
    assert!(!h.read(Some(&resume), 128, MAX_READ_BYTES).unwrap().reset);

    // One that drops a running row is a reset.
    let mut h = History::new(ConversationId(1));
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    h.apply(Update::UpsertItem(running(2))).unwrap();
    let resume = h.read(None, 128, MAX_READ_BYTES).unwrap().resume.unwrap();

    h.reconnect().unwrap();

    let page = h.read(Some(&resume), 128, MAX_READ_BYTES).unwrap();
    assert!(page.reset);
    assert_eq!(sources(&page), ["1"]);
    // The new cursor works.
    let next = h.read(page.resume.as_ref(), 128, MAX_READ_BYTES).unwrap();
    assert!(!next.reset && next.entries.is_empty());
}

#[test]
fn a_resume_cursor_from_another_run_of_the_daemon_is_a_reset_not_a_guess() {
    let mut h = History::new(ConversationId(1));
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    let mut resume = h.read(None, 128, MAX_READ_BYTES).unwrap().resume.unwrap();
    resume.epoch += 1_000_000;
    let ahead = Cursor {
        revision: h.revision + 50,
        ..resume.clone()
    };

    assert!(h.read(Some(&resume), 128, MAX_READ_BYTES).unwrap().reset);
    assert!(h.read(Some(&ahead), 128, MAX_READ_BYTES).unwrap().reset);
}

#[test]
fn a_cursor_of_another_generation_starts_over_and_says_so() {
    let mut h = History::new(ConversationId(1));
    h.apply(Update::UpsertItem(entry(1))).unwrap();
    let first = h.read_generation(3, None, 128, MAX_READ_BYTES).unwrap();
    assert_eq!(first.resume.as_ref().unwrap().generation, 3);

    let page = h
        .read_generation(4, first.resume.as_ref(), 128, MAX_READ_BYTES)
        .unwrap();

    assert!(page.reset);
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.resume.unwrap().generation, 4);
}

#[test]
fn cursors_and_pages_from_before_epochs_still_decode_and_work() {
    let cursor: Cursor = serde_json::from_value(json!({
        "generation": 1, "conversation": 1, "revision": 1, "next_position": 0
    }))
    .unwrap();
    assert_eq!((cursor.epoch, cursor.delta, cursor.snapshot), (0, false, 0));
    let page: Page = serde_json::from_value(json!({
        "entries": [], "next": null, "completeness": "Complete"
    }))
    .unwrap();
    assert!(page.resume.is_none() && !page.reset);

    // A full read that began before epochs: its continuation cursor carries epoch 0.
    let mut h = History::new(ConversationId(1));
    for i in 0..3 {
        h.apply(Update::UpsertItem(entry(i))).unwrap();
    }
    let first = h.read(None, 2, MAX_READ_BYTES).unwrap();
    let legacy = Cursor {
        epoch: 0,
        ..first.next.unwrap()
    };
    assert_eq!(
        sources(&h.read(Some(&legacy), 2, MAX_READ_BYTES).unwrap()),
        ["2"]
    );
}

fn fake_token() -> String {
    format!("{}{}", "ghp_", "aB3d".repeat(9))
}

fn message_text(history: &History, item: usize) -> String {
    match &history.entries[item].content {
        Content::Message { text, .. } => text.clone(),
        other => panic!("not a message: {other:?}"),
    }
}

#[test]
fn a_token_split_across_streamed_deltas_is_masked_once_whole() {
    let token = fake_token();
    let (first, second) = token.split_at(20);
    let source = entry(1).source;
    let mut h = History::new(ConversationId(1));
    for delta in [format!("key {first}"), format!("{second} done")] {
        h.apply(Update::AppendDelta { source: source.clone(), delta }).unwrap();
    }
    assert_eq!(message_text(&h, 0), "key [redacted] done");
}

#[test]
fn entries_hydrated_or_loaded_from_an_older_cache_are_masked() {
    let mut stored = entry(1);
    stored.content = Content::Message {
        role: Role::Assistant,
        text: format!("old cache {}", fake_token()),
    };
    let mut h = History::new(ConversationId(1));
    h.hydrate(vec![stored.clone()], Completeness::Complete).unwrap();
    assert_eq!(message_text(&h, 0), "old cache [redacted]");

    // A history written before redaction existed decodes, and is masked when loaded.
    let mut old: History = serde_json::from_value(json!({
        "conversation": 1, "revision": 3, "completeness": "Complete",
        "entries": [{
            "source": {"conversation": 1, "turn": "t", "item": "i"},
            "content": {"Tool": {"kind": "commandExecution", "output": format!("x {}", fake_token()),
                                 "label": "ls", "input": {"file_path": ".env", "content": "A=1"}}},
            "state": "Completed"
        }]
    }))
    .unwrap();
    old.redact_stored();
    let Content::Tool { output, input, .. } = &old.entries[0].content else {
        panic!("a tool row");
    };
    assert_eq!(output, "x [redacted]");
    assert_eq!(input.as_ref().unwrap()["content"], "[content of a secret file omitted]");
}

/// The largest whole number a web page keeps exactly. The desktop app reads the cursor with a
/// schema that refuses anything above it, and a cursor goes back to the daemon as it came, so a
/// larger epoch makes every history read fail.
const LARGEST_EXACT_JS_INTEGER: u64 = 9_007_199_254_740_991;

#[test]
fn a_cursor_the_desktop_app_reads_stays_inside_what_a_web_page_holds_exactly() {
    let history = History::new(ConversationId(1));
    let page = history
        .read(None, 10, MAX_READ_BYTES)
        .expect("an empty history reads");
    let cursor = page.resume.as_ref().expect("a read hands back a cursor to resume from");
    assert!(
        cursor.epoch != 0 && cursor.epoch <= LARGEST_EXACT_JS_INTEGER,
        "epoch {} is out of range for a web page",
        cursor.epoch
    );
    assert!(super::fresh_epoch() <= LARGEST_EXACT_JS_INTEGER);
}
