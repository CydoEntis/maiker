//! The end of what an agent's process wrote to its error output: the only record of why it died
//! when it dies without saying so on its protocol.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::io::{AsyncRead, AsyncReadExt};

const CHUNK_BYTES: usize = 8192;
/// How many of the last lines are kept, and how much of each.
const MAX_LINES: usize = 20;
const MAX_LINE_CHARS: usize = 300;

/// The last lines an agent wrote to its error output, masked and bounded. Cloned into the task
/// that drains the pipe, so it can be read while that still runs.
#[derive(Clone, Default)]
pub(super) struct Tail(Arc<Mutex<Lines>>);

#[derive(Default)]
struct Lines {
    whole: VecDeque<String>,
    /// The line still being written, cut like a whole one.
    open: Vec<u8>,
}

impl Tail {
    /// Reads `stderr` to its end, keeping only its last lines.
    pub(super) async fn drain(self, mut stderr: impl AsyncRead + Unpin) -> std::io::Result<()> {
        let mut chunk = [0; CHUNK_BYTES];
        loop {
            let read = stderr.read(&mut chunk).await?;
            if read == 0 {
                return Ok(());
            }
            self.push(&chunk[..read]);
        }
    }

    fn push(&self, bytes: &[u8]) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let lines = &mut *held;
        for byte in bytes {
            if matches!(byte, b'\n' | b'\r') {
                let line = std::mem::take(&mut lines.open);
                if let Some(line) = shown(&line) {
                    if lines.whole.len() >= MAX_LINES {
                        lines.whole.pop_front();
                    }
                    lines.whole.push_back(line);
                }
            } else if lines.open.len() < MAX_LINE_CHARS * 4 {
                lines.open.push(*byte);
            }
        }
    }

    /// The kept lines, oldest first.
    pub(super) fn lines(&self) -> Vec<String> {
        let lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        lines.whole.iter().cloned().chain(shown(&lines.open)).collect()
    }

    /// The kept lines in the log, for a failure they may or may not explain.
    pub(super) fn log(&self, agent: &str) {
        let lines = self.lines();
        if !lines.is_empty() {
            tracing::warn!("{agent}'s error output ended with:\n  {}", lines.join("\n  "));
        }
    }

    /// `error` with the last thing the agent wrote before its process ended, when it wrote
    /// anything. Only for a process that ended: what a running one wrote last is often a warning
    /// that has nothing to do with the failure.
    pub(super) fn explain(&self, agent: &str, error: anyhow::Error) -> anyhow::Error {
        self.log(agent);
        match self.lines().last() {
            Some(last) => anyhow::anyhow!("{error:#}. {agent} said: {last}"),
            None => error,
        }
    }
}

/// The first line of what an agent printed, as it may be logged.
pub(super) fn one_line(printed: &str) -> String {
    printed.lines().find_map(|line| shown(line.as_bytes())).unwrap_or_default()
}

/// A line as it may be kept: one line of plain text, its secrets masked, cut short. `None` when
/// nothing is left of it.
fn shown(line: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(line);
    let plain = crate::hidden::sanitize(&text, false);
    // Masked before it is cut, so a secret cut in half is not left readable.
    let masked = super::mask_secrets(plain.trim());
    let cut: String = masked.chars().take(MAX_LINE_CHARS).collect();
    (!cut.is_empty()).then_some(cut)
}

#[cfg(test)]
mod tests {
    use super::{MAX_LINE_CHARS, MAX_LINES, Tail};

    #[tokio::test]
    async fn only_the_last_lines_are_kept_cut_and_masked() {
        let tail = Tail::default();
        let key = format!("sk-ant-{}", "a1B2c3D4".repeat(8));
        let mut text = (0..50).map(|n| format!("line {n}\n")).collect::<String>();
        text.push_str(&format!("{}\n\u{1b}[31mbad key {key}\u{1b}[0m\r\n\nunfinished", "x".repeat(5000)));
        tail.clone().drain(text.as_bytes()).await.unwrap();

        let lines = tail.lines();
        assert_eq!(lines.len(), MAX_LINES + 1, "{lines:?}");
        assert_eq!(lines.last().unwrap(), "unfinished");
        assert!(lines.iter().all(|line| line.chars().count() <= MAX_LINE_CHARS));
        assert!(lines.iter().any(|line| line.contains("bad key")));
        assert!(!lines.iter().any(|line| line.contains(&key) || line.contains('\u{1b}')));
    }

    #[test]
    fn an_error_names_what_the_agent_last_said_and_a_silent_agent_changes_nothing() {
        let tail = Tail::default();
        assert_eq!(tail.explain("Claude", anyhow::anyhow!("it stopped")).to_string(), "it stopped");
        tail.push(b"warming up\nInvalid configuration\n");
        assert_eq!(
            tail.explain("Claude", anyhow::anyhow!("it stopped")).to_string(),
            "it stopped. Claude said: Invalid configuration"
        );
    }
}
