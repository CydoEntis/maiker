//! Settling a message a gone Claude process left in doubt. Claude Code writes each message it reads
//! into the session's transcript, so once its process is gone the transcript says whether this one
//! arrived: nothing needs asking, and nothing is ever sent again from here.

use crate::conversation::{ConversationId, Delivery, Provider};
use crate::daemon::Daemon;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The most of the transcript's end that is read. A message that arrived is among the last rows; more
/// than this after it (a long tool output) and the answer stays unknown.
const TAIL_BYTES: u64 = 8 * 1024 * 1024;

/// The text of a transcript row that is a person's message: not a tool result, not a helper's.
fn message_text(row: &serde_json::Value) -> Option<String> {
    if row.get("type")?.as_str()? != "user" || row.get("isSidechain").and_then(serde_json::Value::as_bool) == Some(true) {
        return None;
    }
    match row.get("message")?.get("content")? {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Array(blocks) => match blocks.as_slice() {
            [block] if block.get("type").and_then(serde_json::Value::as_str) == Some("text") => {
                block.get("text")?.as_str().map(str::to_owned)
            }
            _ => None,
        },
        _ => None,
    }
}

/// Whether the transcript holds a message whose text has this digest: `Some(true)` when it does,
/// `Some(false)` when the whole file was read and it does not, `None` when it cannot be told (the
/// file cannot be read, or more of it precedes the part read than was looked at).
pub(super) fn transcript_holds(transcript: &Path, digest: &str) -> Option<bool> {
    let mut file = std::fs::File::open(transcript).ok()?;
    let length = file.metadata().ok()?.len();
    let start = length.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes).ok()?;
    // A cut first row is no row; only the part after its end is read.
    let rows = if start == 0 { &bytes[..] } else { bytes.iter().position(|b| *b == b'\n').map_or(&[][..], |at| &bytes[at + 1..]) };
    let found = rows.split(|byte| *byte == b'\n').filter_map(|row| serde_json::from_slice::<serde_json::Value>(row).ok()).filter_map(|row| message_text(&row)).any(|text| format!("{:x}", Sha256::digest(text.as_bytes())) == digest);
    if found {
        Some(true)
    } else {
        (start == 0).then_some(false)
    }
}

impl Daemon {
    /// A message sent to an earlier runtime of a Claude chat and left in doubt by it. Once the new
    /// runtime is up that process is gone, so its transcript is final: whether the message is in it
    /// or not, nothing is left in doubt and the chat takes messages again. The message itself is
    /// never sent from here; a window that failed to send it still has its text.
    pub(in crate::daemon) fn settle_earlier_delivery(&mut self, id: ConversationId) {
        let Some(record) = self.conversations.iter().find(|c| c.id == id) else { return };
        let Some(settings) = record.settings.as_ref().filter(|settings| settings.provider == Provider::Claude) else { return };
        let Some(transcript) = super::claude::transcript_path(&settings.config_root, &settings.cwd, &record.binding.session_id) else { return };
        let generation = record.generation;
        let Some(index) = self.conversation_operations.iter().position(|o| {
            o.receipt.conversation == id && o.receipt.delivery == Delivery::SubmissionUncertain && o.receipt.generation < generation
        }) else {
            return;
        };
        let operation = self.conversation_operations[index].receipt.operation;
        let Some(arrived) = transcript_holds(&transcript, &self.conversation_operations[index].digest) else {
            tracing::info!(chat = id.0, operation, "a message left in doubt by an earlier runtime stays so: its transcript cannot say");
            return;
        };
        self.conversation_operations.remove(index);
        self.dirty = true;
        tracing::info!(chat = id.0, operation, arrived, "settled a message an earlier runtime left in doubt from the transcript");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(text: &str) -> String {
        format!("{:x}", Sha256::digest(text.as_bytes()))
    }

    fn transcript(rows: &[&str]) -> (crate::daemon::persist::ScratchDir, std::path::PathBuf) {
        let directory = crate::daemon::persist::scratch_dir();
        std::fs::create_dir_all(directory.path()).unwrap();
        let path = directory.path().join("session.jsonl");
        std::fs::write(&path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
        (directory, path)
    }

    const MINE: &str = r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"fix the bug"}]}}"#;

    #[test]
    fn a_message_the_transcript_holds_arrived() {
        let (_keep, path) = transcript(&[r#"{"type":"queue-operation"}"#, MINE, r#"{"type":"assistant","message":{"content":[]}}"#]);
        assert_eq!(transcript_holds(&path, &digest("fix the bug")), Some(true));
    }

    #[test]
    fn a_message_the_whole_transcript_lacks_did_not() {
        let (_keep, path) = transcript(&[MINE]);
        assert_eq!(transcript_holds(&path, &digest("another message")), Some(false));
    }

    #[test]
    fn only_a_persons_own_message_counts() {
        let tool = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t","content":"fix the bug"}]}}"#;
        let helper = r#"{"type":"user","isSidechain":true,"message":{"content":[{"type":"text","text":"fix the bug"}]}}"#;
        let (_keep, path) = transcript(&[tool, helper]);
        assert_eq!(transcript_holds(&path, &digest("fix the bug")), Some(false));
    }

    #[test]
    fn a_message_kept_as_plain_text_counts() {
        let (_keep, path) = transcript(&[r#"{"type":"user","message":{"content":"fix the bug"}}"#]);
        assert_eq!(transcript_holds(&path, &digest("fix the bug")), Some(true));
    }

    #[test]
    fn an_unreadable_transcript_cannot_say() {
        let directory = crate::daemon::persist::scratch_dir();
        assert_eq!(transcript_holds(&directory.path().join("missing.jsonl"), &digest("x")), None);
    }

    #[test]
    fn a_long_transcript_with_no_such_message_in_its_end_cannot_say() {
        let padding = format!(r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"{}"}}]}}}}"#, "x".repeat(1024 * 1024));
        let rows = vec![padding.as_str(); 9];
        let (_keep, path) = transcript(&rows);
        assert_eq!(transcript_holds(&path, &digest("fix the bug")), None);
        // Found in the end it read, it is known whatever precedes.
        let mut with_mine = rows;
        with_mine.push(MINE);
        let (_keep, path) = transcript(&with_mine);
        assert_eq!(transcript_holds(&path, &digest("fix the bug")), Some(true));
    }
}
