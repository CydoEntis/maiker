//! Markdown files the system asked the app to open ("Open with Maiker", ADR 0024). They arrive as
//! launch arguments (Windows, Linux), from a second launch forwarded to this one, or as an event
//! (macOS). The host keeps them until the window takes them, so one that arrives before the window
//! is listening is not lost.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager, Url};

use crate::markdown_file::is_markdown;

/// Tells the window there is something to take.
const OPENED_EVENT: &str = "documents-opened";
/// More than this opened at once is not something a person did on purpose.
const MOST_WAITING: usize = 10;

#[derive(Default)]
pub struct OpenedDocuments(Mutex<Vec<String>>);

impl OpenedDocuments {
    fn add(&self, paths: Vec<String>) {
        if let Ok(mut waiting) = self.0.lock() {
            waiting.extend(paths);
            let spare = waiting.len().saturating_sub(MOST_WAITING);
            waiting.drain(..spare);
        }
    }
}

/// The Markdown files among a launch's arguments (without the program's own name), as full paths.
/// A relative one is under `cwd`, the folder that launch ran in; options are left alone.
pub fn from_args(args: impl IntoIterator<Item = OsString>, cwd: &Path) -> Vec<String> {
    args.into_iter()
        .filter_map(|arg| {
            let text = arg.to_str()?;
            if text.starts_with('-') {
                return None;
            }
            let path = if text.starts_with("file://") {
                Url::parse(text).ok()?.to_file_path().ok()?
            } else {
                cwd.join(text)
            };
            is_markdown(&path).then(|| path.to_str().map(str::to_string))?
        })
        .collect()
}

/// Keeps `paths` for the window, tells it, and brings it to the front.
pub fn offer(app: &AppHandle, paths: Vec<String>) {
    if !paths.is_empty() {
        app.state::<OpenedDocuments>().add(paths);
        if let Err(error) = app.emit(OPENED_EVENT, ()) {
            tracing::warn!("telling the window about an opened file: {error}");
        }
    }
}

/// The files waiting to be shown, which then no longer wait.
#[tauri::command]
pub fn take_opened_documents(opened: tauri::State<'_, OpenedDocuments>) -> Vec<String> {
    opened.0.lock().map(|mut waiting| std::mem::take(&mut *waiting)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn only_markdown_files_are_taken_from_the_arguments_and_made_full_paths() {
        let cwd = std::env::temp_dir();
        let full = cwd.join("a b.md");
        let url = Url::from_file_path(cwd.join("c d.markdown")).unwrap().to_string();
        let found = from_args(args(&["--flag.md", "run.exe", full.to_str().unwrap(), "notes.MD", &url]), &cwd);
        let expected = [full, cwd.join("notes.MD"), cwd.join("c d.markdown")];
        assert_eq!(found, expected.map(|path| path.to_str().unwrap().to_string()));
    }

    #[test]
    fn only_the_newest_few_wait_for_the_window() {
        let opened = OpenedDocuments::default();
        opened.add((0..MOST_WAITING + 2).map(|n| format!("/{n}.md")).collect());
        let waiting = opened.0.lock().unwrap();
        assert_eq!(waiting.len(), MOST_WAITING);
        assert_eq!(waiting.first().map(String::as_str), Some("/2.md"));
    }
}
