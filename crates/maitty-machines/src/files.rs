//! Reading and writing the small state files the machine code keeps.

use crate::brand::APP_COMMAND;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Write a file so a reader (or a crash) never sees half of it: write a temporary file
/// beside it, then swap it in.
pub fn write_atomic(path: &Path, data: impl AsRef<[u8]>) -> std::io::Result<()> {
    Staged::beside(path, data)?.swap_in()
}

/// A file's new content, written beside it and not yet in its place. Dropped without `swap_in`, it goes.
pub struct Staged {
    tmp: PathBuf,
    target: PathBuf,
}

impl Staged {
    /// Write `data` beside `path`, on disk before this returns: a rename that survives a power cut
    /// must not name a file whose content did not. A linked file (dotfiles) stays a link.
    pub fn beside(path: &Path, data: impl AsRef<[u8]>) -> std::io::Result<Staged> {
        // The daemon and the terminal app write the same files; one name for both would let one
        // swap in what the other had half written.
        static WRITES: AtomicU64 = AtomicU64::new(0);
        let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let number = WRITES.fetch_add(1, Ordering::Relaxed);
        let tmp = target.with_file_name(format!(".{name}.{APP_COMMAND}-{}-{number}-tmp", std::process::id()));
        let staged = Staged { tmp, target };
        let mut file = std::fs::File::create(&staged.tmp)?;
        // Before the content: a private file must not be readable for a moment.
        keep_mode(&staged.target, &staged.tmp)?;
        file.write_all(data.as_ref())?;
        file.sync_all()?;
        Ok(staged)
    }

    pub fn swap_in(self) -> std::io::Result<()> {
        replace(&self.tmp, &self.target)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        // Already gone once it was swapped in.
        let _ = std::fs::remove_file(&self.tmp);
    }
}

/// `rename` over a file that exists. On Windows a virus scanner, a backup or an indexer holds a file
/// for a moment, and what it holds cannot be replaced: that is waited out. Blocks for up to a second.
pub fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    let started = std::time::Instant::now();
    loop {
        match std::fs::rename(from, to) {
            Err(error) if held_for_a_moment(&error) && started.elapsed() < HELD_FOR_AT_MOST => std::thread::sleep(HELD_POLL),
            done => return done,
        }
    }
}

const HELD_FOR_AT_MOST: Duration = Duration::from_secs(1);
const HELD_POLL: Duration = Duration::from_millis(25);

#[cfg(windows)]
fn held_for_a_moment(error: &std::io::Error) -> bool {
    const ACCESS_DENIED: i32 = 5;
    const SHARING_VIOLATION: i32 = 32;
    matches!(error.raw_os_error(), Some(ACCESS_DENIED | SHARING_VIOLATION))
}

#[cfg(not(windows))]
fn held_for_a_moment(_error: &std::io::Error) -> bool {
    false
}

/// Gives the new file the old one's permissions, so swapping it in never widens a private
/// file (a 0600 agent config) to the default mode.
#[cfg(unix)]
fn keep_mode(old: &Path, new: &Path) -> std::io::Result<()> {
    match std::fs::metadata(old) {
        Ok(meta) => std::fs::set_permissions(new, meta.permissions()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(not(unix))]
fn keep_mode(_old: &Path, _new: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Read a JSON state file; one that's there but won't parse is kept as `<name>.bak` (so a
/// bad write or a hand edit loses nothing) and the defaults are used.
pub fn read_state<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(text) = std::fs::read_to_string(path) else {
        return T::default();
    };
    match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let bak = path.with_file_name(format!("{name}.bak"));
            tracing::warn!(
                "{} doesn't parse ({e}); kept it as {}",
                path.display(),
                bak.display()
            );
            let _ = std::fs::copy(path, &bak);
            T::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Staged, write_atomic};

    fn names(dir: &std::path::Path) -> Vec<String> {
        std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn what_is_staged_and_not_swapped_in_leaves_nothing() {
        let folder = maitty_test_support::TempFolder::new("staged");
        let file = folder.path().join("a.json");
        write_atomic(&file, "one").unwrap();
        drop(Staged::beside(&file, "two").unwrap());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one");
        assert_eq!(names(folder.path()), ["a.json"]);
    }

    #[test]
    fn two_writes_at_once_do_not_share_a_file() {
        let folder = maitty_test_support::TempFolder::new("staged-two");
        let file = folder.path().join("a.json");
        let first = Staged::beside(&file, "one").unwrap();
        let second = Staged::beside(&file, "two").unwrap();
        first.swap_in().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one");
        second.swap_in().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_private_file_stays_a_link_and_private() {
        use std::os::unix::fs::PermissionsExt;
        let folder = maitty_test_support::TempFolder::new("linked");
        let real = folder.path().join("dotfiles.toml");
        std::fs::write(&real, "one").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = folder.path().join("config.toml");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, "two").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "two");
        assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
