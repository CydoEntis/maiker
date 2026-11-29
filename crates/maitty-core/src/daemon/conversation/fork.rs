//! A new chat that starts from an earlier message of one (`Command::ConversationFork`): Claude Code
//! copies its own session up to there (`--resume <id> --fork-session --resume-session-at <line>`) and
//! the copy opens as any saved session does. The original is only read.
//!
//! The copy is made by asking for its name (`/rename`), which Claude Code answers without the model:
//! a session is written to disk only once it was asked something.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use super::follow_transcript::{Format, Transcript};
use super::side::{Target, is_claude_session};
use crate::conversation::{ConversationId, LaunchSettings, Permissions, Provider, StartTarget};
use crate::daemon::{ClientId, Daemon, Ev, Grant, ServerMsg};
use crate::protocol::{FORK_MESSAGE_MAX_BYTES, SideAnswer};

/// How long Claude Code has to copy a session: start-up and no model call.
const FORK_TIMEOUT: Duration = Duration::from_secs(60);

/// The longest name a fork is given.
const TITLE_MAX_CHARS: usize = 80;

/// What a person asked for a fork to start from.
pub(in crate::daemon) struct ForkAsk {
    /// The message as the chat shows it; the fork holds everything before it.
    pub said: String,
    /// How many later messages of the person's say exactly the same.
    pub same_after: u32,
    pub title: String,
}

/// `title` as one line that can be typed after `/rename`.
fn one_line(title: &str) -> String {
    let line: String = title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let line: String = line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(TITLE_MAX_CHARS).collect();
    let line = line.trim();
    if line.is_empty() { "Fork".into() } else { line.to_owned() }
}

/// The line of the session `asked` starts after: the one the message answers to, on the branch of the
/// session that is current (a session rewound in its terminal keeps the dropped one in its file).
fn line_before(transcript: impl BufRead, asked: &ForkAsk) -> Result<String> {
    let mut reader = Transcript::new(Format::Claude, "fork");
    let mut parents: HashMap<String, Option<String>> = HashMap::new();
    let mut messages: Vec<(String, String)> = Vec::new();
    let mut last: Option<String> = None;
    for (number, line) in transcript.lines().enumerate() {
        let line = line.context("Could not read the saved conversation")?;
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        let text = |field: &str| value.get(field).and_then(serde_json::Value::as_str).map(str::to_owned);
        for note in reader.feed(number as u64, &line) {
            let item = &note.params["item"];
            if item["type"] == "userMessage" && let (Some(id), Some(said)) = (item["id"].as_str(), item["content"][0]["text"].as_str()) {
                messages.push((id.to_owned(), said.trim().to_owned()));
            }
        }
        if value["isSidechain"] == true {
            continue;
        }
        if let Some(uuid) = text("uuid") {
            parents.insert(uuid.clone(), text("parentUuid").or_else(|| text("logicalParentUuid")));
            last = Some(uuid);
        }
    }
    let mut current = HashSet::new();
    while let Some(uuid) = last {
        last = parents.get(&uuid).cloned().flatten();
        if !current.insert(uuid) {
            break;
        }
    }
    let said = asked.said.trim();
    let message = messages
        .iter()
        .rev()
        .filter(|(id, text)| text == said && current.contains(id))
        .nth(asked.same_after as usize)
        .context("That message is not in Claude Code's saved conversation, so there is nothing to start from")?;
    parents
        .get(&message.0)
        .cloned()
        .flatten()
        .filter(|uuid| is_claude_session(uuid))
        .context("Nothing was said before that message; start a new session instead")
}

fn arguments(session: &str, fork: &str, at: &str) -> Vec<OsString> {
    ["-p", "--resume", session, "--fork-session", "--session-id", fork, "--resume-session-at", at]
        .map(OsString::from)
        .into()
}

/// Copies `target`'s session up to the message `asked` names; the copy's id.
async fn fork(target: Target, config_root: &Path, transcript: PathBuf, asked: ForkAsk) -> Result<String> {
    let title = one_line(&asked.title);
    let at = tokio::task::spawn_blocking(move || {
        let file = std::fs::File::open(&transcript).context("Claude Code has no saved conversation for this chat yet")?;
        line_before(std::io::BufReader::new(file), &asked)
    })
    .await??;
    let id = maitty_provider_claude::session_id()?;
    let copy = super::claude::transcript_path(config_root, &target.cwd, &id).context("No file for the copy")?;
    super::side::run_beside(&target, &arguments(&target.session, &id, &at), &format!("/rename {title}"), FORK_TIMEOUT)
        .await
        .map_err(anyhow::Error::msg)?;
    if !tokio::task::spawn_blocking(move || copy.is_file()).await? {
        bail!("Claude Code did not copy the conversation; update Claude Code and try again");
    }
    Ok(id)
}

impl Daemon {
    /// Copies conversation `id` up to a message and starts a chat on the copy. The reply is the new
    /// conversation's own `ConversationStarted`.
    pub(in crate::daemon) fn conversation_fork(&mut self, client: ClientId, id: ConversationId, permissions: Permissions, asked: ForkAsk) -> Result<()> {
        if self.client_is_agent(client) {
            bail!("Only a human client can fork a conversation");
        }
        self.may(client, Grant::Start, None)?;
        if asked.said.len() > FORK_MESSAGE_MAX_BYTES {
            bail!("That message is too long to start from");
        }
        let target = self.side_target(client, id).map_err(|answer| match answer {
            SideAnswer::Failed { reason } => anyhow::Error::msg(reason),
            _ => anyhow::anyhow!("Only a Claude Code chat can be forked"),
        })?;
        let followed = self.followed.iter().find(|f| f.id == id).and_then(|f| f.side_parts().1.map(Path::to_path_buf));
        let own = self.conversations.iter().find(|c| c.id == id).and_then(|c| c.settings.clone());
        let Some(config_root) = target.config_root.clone() else {
            bail!("Claude Code has not named this conversation yet; try again after its first reply");
        };
        let transcript = match followed {
            Some(transcript) => transcript,
            None => super::claude::transcript_path(&config_root, &target.cwd, &target.session)
                .context("Claude Code has no saved conversation for this chat yet")?,
        };
        let settings = own.unwrap_or_else(|| LaunchSettings {
            agent: None,
            provider: Provider::Claude,
            executable: target.executable.clone(),
            config_root: config_root.clone(),
            cwd: target.cwd.clone(),
            model: None,
            model_provider: None,
            approval_policy: permissions.approval_policy,
            sandbox: permissions.sandbox,
        });
        let tx = self.tx.clone();
        self.pending_ops += 1;
        tokio::spawn(async move {
            let result = fork(target, &config_root, transcript, asked).await.map_err(|error| format!("{error:#}"));
            // A closed daemon has no one to start the chat for.
            let _ = tx.send(Ev::ConversationForkMade { client, settings, result }).await;
        });
        Ok(())
    }

    pub(in crate::daemon) fn conversation_fork_made(&mut self, client: ClientId, settings: LaunchSettings, result: Result<String, String>) {
        self.pending_ops -= 1;
        let started = result
            .map_err(anyhow::Error::msg)
            .and_then(|thread_id| self.conversation_start(client, StartTarget::Session { settings, thread_id }));
        if let Err(error) = started {
            self.send(client, ServerMsg::Error(format!("{error:#}")));
        }
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uuid(n: u32) -> String {
        format!("00000000-0000-4000-8000-{n:012}")
    }

    fn line(kind: &str, n: u32, parent: Option<u32>, text: &str) -> String {
        let content = if kind == "user" { serde_json::json!(text) } else { serde_json::json!([{ "type": "text", "text": text }]) };
        serde_json::json!({
            "type": kind, "uuid": uuid(n), "parentUuid": parent.map(uuid),
            "message": { "role": kind, "content": content, "stop_reason": "end_turn" },
        })
        .to_string()
    }

    fn find(lines: &[String], said: &str, same_after: u32) -> Result<String> {
        line_before(lines.join("\n").as_bytes(), &ForkAsk { said: said.into(), same_after, title: String::new() })
    }

    #[test]
    fn a_fork_starts_after_the_line_the_message_answered() {
        let lines = [
            line("user", 1, None, "hello"),
            line("assistant", 2, Some(1), "hi"),
            line("user", 3, Some(2), "again"),
            line("assistant", 4, Some(3), "ok"),
            line("user", 5, Some(4), "again"),
            line("assistant", 6, Some(5), "ok"),
        ];
        assert_eq!(find(&lines, "again", 0).unwrap(), uuid(4));
        assert_eq!(find(&lines, " again\n", 1).unwrap(), uuid(2));
        assert!(find(&lines, "again", 2).is_err());
        assert!(find(&lines, "never said", 0).is_err());
        let first = find(&lines, "hello", 0).unwrap_err().to_string();
        assert!(first.contains("Nothing was said before"), "{first}");
    }

    #[test]
    fn a_message_on_a_branch_that_was_dropped_is_not_found() {
        let lines = [
            line("user", 1, None, "hello"),
            line("assistant", 2, Some(1), "hi"),
            line("user", 3, Some(2), "dropped"),
            line("assistant", 4, Some(3), "ok"),
            line("user", 5, Some(2), "kept"),
            line("assistant", 6, Some(5), "ok"),
        ];
        assert_eq!(find(&lines, "kept", 0).unwrap(), uuid(2));
        assert!(find(&lines, "dropped", 0).is_err());
    }

    #[test]
    fn a_fork_resumes_the_session_at_the_line_under_an_id_of_its_own() {
        assert_eq!(
            arguments("s", "f", "l"),
            ["-p", "--resume", "s", "--fork-session", "--session-id", "f", "--resume-session-at", "l"]
        );
    }

    #[test]
    fn a_fork_is_named_on_one_line() {
        assert_eq!(one_line("Fork of\n/quit  now"), "Fork of /quit now");
        assert_eq!(one_line(" \n"), "Fork");
        assert_eq!(one_line(&"a".repeat(500)).len(), TITLE_MAX_CHARS);
    }
}
