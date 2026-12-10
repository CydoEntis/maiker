//! A session renamed inside Claude Code (`/rename`) renames its pane. The name is a
//! `custom-title` line in the transcript that the pane's own status hooks named (ADR 0003).

use crate::daemon::{Daemon, Ev};
use crate::protocol::{Surface, TermId};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The most one look reads; a longer stretch is picked up by the next ones.
const MAX_READ_BYTES: u64 = 4 * 1024 * 1024;
const TITLE_MAX_CHARS: usize = 80;

/// How far into one session's transcript the daemon has looked.
pub(in crate::daemon) struct Watched {
    session: String,
    /// `None` until the first look, which starts at the end of the file: a name given in the
    /// window since the file was written must not be put back by a restart.
    offset: Option<u64>,
    reading: bool,
}

pub(crate) struct TitleSeen {
    term: TermId,
    session: String,
    offset: Option<u64>,
    title: Option<String>,
}

impl Daemon {
    /// Starts a background look at each followed transcript. Called on the daemon's tick.
    pub(in crate::daemon) fn titles_tick(&mut self) {
        let Some(home) = super::user_home() else { return };
        let wanted: Vec<(TermId, String, PathBuf)> = self
            .terms
            .values()
            .filter(|t| {
                t.owner == Surface::Desktop
                    && t.remote.is_none()
                    && !t.popup
                    && !t.spare
                    && !t.asleep
                    && !t.process_exited
                    // Hook-verified (process chain or pane token), the same trust status has.
                    && t.hooked
                    && t.agent.as_deref() == Some("claude")
            })
            .filter_map(|t| Some((t.id, t.session.clone()?, t.transcript.clone()?)))
            .collect();
        self.watched_titles.retain(|term, _| wanted.iter().any(|(id, _, _)| id == term));
        for (term, session, path) in wanted {
            let watched = self.watched_titles.entry(term).or_insert_with(|| Watched {
                session: session.clone(),
                offset: None,
                reading: false,
            });
            if watched.session != session {
                *watched = Watched { session: session.clone(), offset: None, reading: false };
            }
            if watched.reading {
                continue;
            }
            watched.reading = true;
            let (offset, home, tx) = (watched.offset, home.clone(), self.tx.clone());
            tokio::task::spawn_blocking(move || {
                let (offset, title) = match checked_path(&path, &session, &home) {
                    Some(real) => read_title(&real, offset),
                    None => (offset, None),
                };
                let _ = tx.blocking_send(Ev::TitleRead(TitleSeen { term, session, offset, title }));
            });
        }
    }

    pub(in crate::daemon) fn title_read(&mut self, read: TitleSeen) {
        let Some(watched) = self.watched_titles.get_mut(&read.term) else { return };
        if watched.session != read.session {
            return;
        }
        watched.reading = false;
        watched.offset = read.offset;
        if let Some(title) = read.title
            && let Some(pane) = self.terms.get_mut(&read.term)
            && pane.label != title
        {
            pane.label = title;
            self.dirty = true;
        }
    }
}

/// The real path of `path` if it may be read as `session`'s transcript. The path came from a hook
/// report, so it is not trusted: it must be a file named for the session, inside the home folder
/// once symbolic links are followed, so a pane cannot point the daemon at another file.
fn checked_path(path: &Path, session: &str, home: &Path) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).ok()?;
    let home = std::fs::canonicalize(home).ok()?;
    let named_for_session = real.file_name()?.to_str()?.strip_suffix(".jsonl")? == session;
    (named_for_session && real.starts_with(home) && real.is_file()).then_some(real)
}

/// The newest name written since `offset`, and where the next look starts: after the last whole
/// line, so a line still being written is read again.
fn read_title(path: &Path, offset: Option<u64>) -> (Option<u64>, Option<String>) {
    let Ok(mut file) = std::fs::File::open(path) else { return (offset, None) };
    let Ok(length) = file.metadata().map(|m| m.len()) else { return (offset, None) };
    let Some(from) = offset.filter(|from| *from <= length) else {
        return (Some(length), None);
    };
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(from)).is_err() || file.take(MAX_READ_BYTES).read_to_end(&mut bytes).is_err() {
        return (offset, None);
    }
    let whole = match bytes.iter().rposition(|byte| *byte == b'\n') {
        Some(end) => end + 1,
        // One line longer than a whole read holds no name worth waiting for.
        None if bytes.len() as u64 == MAX_READ_BYTES => bytes.len(),
        None => 0,
    };
    let title = String::from_utf8_lossy(&bytes[..whole]).lines().rev().find_map(title_of);
    (Some(from + whole as u64), title)
}

/// The name a transcript line gives, as one clean line: every window shows it.
fn title_of(line: &str) -> Option<String> {
    let line: Value = serde_json::from_str(line).ok()?;
    if line.get("type")?.as_str()? != "custom-title" {
        return None;
    }
    let title: String = line.get("customTitle")?.as_str()?.chars().filter(|c| !c.is_control()).take(TITLE_MAX_CHARS).collect();
    Some(title.trim().to_owned()).filter(|title| !title.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_name_written_after_the_first_look_is_reported_once_its_line_is_whole() {
        let dir = std::env::temp_dir().join(format!("titles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("abc.jsonl");
        let line = |title: &str| format!("{{\"type\":\"custom-title\",\"customTitle\":\"{title}\"}}\n");
        std::fs::write(&path, line("old")).unwrap();
        let (offset, title) = read_title(&path, None);
        assert_eq!(title, None);

        let mut text = line("old") + &line("new");
        text.push_str("{\"type\":\"custom-title\",");
        std::fs::write(&path, &text).unwrap();
        let (offset, title) = read_title(&path, offset);
        assert_eq!(title.as_deref(), Some("new"));
        assert_eq!(offset, Some((line("old") + &line("new")).len() as u64));

        assert_eq!(checked_path(&path, "abc", &dir), Some(std::fs::canonicalize(&path).unwrap()));
        assert_eq!(checked_path(&path, "other", &dir), None);
        assert_eq!(checked_path(&path, "abc", &dir.join("elsewhere")), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
