//! Reading one Markdown file anywhere on this computer, for a file the person asked to see: a link
//! they Cmd/Ctrl-clicked in a terminal, or a file their system opened with the app (ADR 0024).
//! The path is untrusted (terminal output names it), so it is checked here: an absolute local path,
//! a Markdown name both as written and once links are followed, a regular file, text, and at most
//! [`MAX_BYTES`]. Nothing is written.

use std::io::Read;
use std::path::{Path, PathBuf};

/// The same cap the service puts on a project file it shows.
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_PATH_CHARS: usize = 4096;
const EXTENSIONS: [&str; 3] = ["md", "markdown", "mdx"];

#[derive(Debug, serde::Serialize)]
pub struct MarkdownFile {
    /// Where the file really is, with links followed.
    path: String,
    text: String,
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| EXTENSIONS.iter().any(|known| extension.eq_ignore_ascii_case(known)))
}

/// A Windows path to another computer or a device. Only looking at one makes Windows sign in to
/// whatever server the path names, so it is refused before the disk is touched.
fn is_network_or_device(path: &str) -> bool {
    let mut start = path.chars();
    matches!((start.next(), start.next()), (Some('\\' | '/'), Some('\\' | '/')))
}

/// The path as asked, with `~` put in, when it names a Markdown file by a full local path.
fn asked_path(text: &str, home: Option<&Path>, windows: bool) -> Result<PathBuf, String> {
    if text.is_empty() || text.chars().count() > MAX_PATH_CHARS || text.chars().any(char::is_control) {
        return Err("That is not a path.".into());
    }
    let under_home = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\"));
    let path = match under_home {
        Some(rest) => home.ok_or("Your home folder is not known.")?.join(rest),
        None => PathBuf::from(text),
    };
    if windows && is_network_or_device(&path.to_string_lossy()) {
        return Err("Files on a network path are not opened here.".into());
    }
    if !path.is_absolute() {
        return Err("Give the full path.".into());
    }
    if !is_markdown(&path) {
        return Err("Only Markdown files open from outside a project.".into());
    }
    Ok(path)
}

/// `canonicalize` answers `\\?\C:\…` on Windows, which nobody writes.
fn plain(path: &Path) -> Result<String, String> {
    let text = path.to_str().ok_or("That file's name is not text.")?;
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.starts_with("UNC\\") => Err("Files on a network path are not opened here.".into()),
        Some(rest) => Ok(rest.to_string()),
        None => Ok(text.to_string()),
    }
}

fn read(text: &str, home: Option<&Path>) -> Result<MarkdownFile, String> {
    let asked = asked_path(text, home, cfg!(windows))?;
    let real = asked.canonicalize().map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => "That file does not exist.".to_string(),
        _ => format!("Could not open that file: {error}"),
    })?;
    // A link named `notes.md` must not hand over whatever it points to.
    if !is_markdown(&real) {
        return Err("Only Markdown files open from outside a project.".into());
    }
    let path = plain(&real)?;
    let failed = |error: std::io::Error| format!("Could not read that file: {error}");
    // Asked before opening: opening a pipe waits for someone to write to it.
    if !std::fs::metadata(&real).map_err(failed)?.is_file() {
        return Err("That path is not a file.".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&real)
        .map_err(failed)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    // The window knows these two refusals by their words (`CannotShow.tsx`).
    if bytes.len() as u64 > MAX_BYTES {
        return Err("This file is too large to preview".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "The selected file is not UTF-8 text".to_string())?;
    Ok(MarkdownFile { path, text })
}

/// The text of a Markdown file of this computer. Rejects with the reason.
#[tauri::command]
pub async fn read_markdown_file(path: String) -> Result<MarkdownFile, String> {
    tauri::async_runtime::spawn_blocking(move || read(&path, std::env::home_dir().as_deref()))
        .await
        .map_err(|error| format!("Could not read that file: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("markdown-file-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn file(&self, name: &str, bytes: &[u8]) -> String {
            let path = self.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path.to_str().unwrap().to_string()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_markdown_file_is_read_by_its_full_path_or_from_home_spaces_and_all() {
        let folder = Folder::new("read");
        let full = folder.file("My Plan.MD", b"# Plan");
        assert_eq!(read(&full, None).unwrap().text, "# Plan");
        assert_eq!(read("~/My Plan.MD", Some(&folder.0)).unwrap().text, "# Plan");
    }

    #[test]
    fn anything_but_a_full_path_to_a_markdown_text_file_is_refused() {
        let folder = Folder::new("refused");
        let secret = folder.file("id_rsa", b"secret");
        let binary = folder.file("binary.md", &[0xff, 0xfe, 0x00]);
        let huge = folder.file("huge.md", &vec![b'a'; MAX_BYTES as usize + 1]);
        let directory = folder.0.join("folder.md");
        std::fs::create_dir(&directory).unwrap();
        for bad in ["", "notes.md", "../notes.md", "/a\nb.md", secret.as_str(), directory.to_str().unwrap()] {
            assert!(read(bad, None).is_err(), "{bad:?}");
        }
        assert!(read(&binary, None).unwrap_err().contains("not UTF-8 text"));
        assert!(read(&huge, None).unwrap_err().contains("too large to preview"));
        assert!(read(folder.0.join("gone.md").to_str().unwrap(), None).unwrap_err().contains("does not exist"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_with_a_markdown_name_does_not_hand_over_another_kind_of_file() {
        let folder = Folder::new("link");
        let secret = folder.file("id_rsa", b"secret");
        let link = folder.0.join("notes.md");
        std::os::unix::fs::symlink(secret, &link).unwrap();
        assert!(read(link.to_str().unwrap(), None).unwrap_err().contains("Only Markdown"));
    }

    #[test]
    fn a_windows_network_or_device_path_is_refused_before_the_disk_is_touched() {
        for bad in [r"\\server\share\a.md", "//server/share/a.md", r"\\?\UNC\server\a.md", r"\\.\pipe\a.md"] {
            assert!(asked_path(bad, None, true).unwrap_err().contains("network"), "{bad}");
        }
        assert!(plain(Path::new(r"\\?\UNC\server\share\a.md")).is_err());
        assert_eq!(plain(Path::new(r"\\?\C:\notes\a.md")).unwrap(), r"C:\notes\a.md");
    }
}
