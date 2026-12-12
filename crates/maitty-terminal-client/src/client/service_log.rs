//! This computer's service log, and a copy of its end to send to someone: when the service
//! stopped or misbehaved, the log is the only record of why. The copy is the desktop's
//! Settings › Machines › Save a copy (its host's `daemon_log.rs`): the same name, the same size,
//! in Downloads, never over a file that is there.

use anyhow::{Context, Result, bail};
use std::fs::OpenOptions;
use maitty_diagnostics::log_tail;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// The name a copy is saved under; a number is added when it is taken.
const COPY_STEM: &str = concat!(env!("APP_COMMAND"), "-log");
const COPY_EXTENSION: &str = "txt";
/// The most of the log's end a copy holds: what happened lately is what is asked for.
const COPY_BYTES: u64 = 4 * 1024 * 1024;
/// How many numbered names are tried when the name is taken.
const MAX_NUMBERED: u32 = 200;

/// The file the service writes, beside its other files in the data folder.
pub(super) fn path() -> PathBuf {
    crate::config::data_dir().join(maitty_diagnostics::LOG_FILE)
}

/// Save a copy of the end of the service's log in the Downloads folder and say where it went.
/// Reads and writes files: run it off the UI thread.
pub(super) fn save_copy() -> Result<PathBuf> {
    save_copy_in(&path(), &downloads()?)
}

/// The person's Downloads folder, where a copy to send someone goes.
pub(super) fn downloads() -> Result<PathBuf> {
    directories::UserDirs::new()
        .and_then(|dirs| dirs.download_dir().map(Path::to_path_buf))
        .context("There is no Downloads folder to save it in.")
}

fn save_copy_in(log: &Path, folder: &Path) -> Result<PathBuf> {
    if !log.is_file() {
        bail!("There is no log yet.");
    }
    save_new(folder, COPY_STEM, &log_tail(log, COPY_BYTES).map_err(anyhow::Error::msg)?)
}

/// Write `text` into `folder` as `<stem>.txt`, or a numbered name when that is taken: a file that is
/// there is never written over.
pub(super) fn save_new(folder: &Path, stem: &str, text: &str) -> Result<PathBuf> {
    for number in 1..=MAX_NUMBERED {
        let name = if number == 1 {
            format!("{stem}.{COPY_EXTENSION}")
        } else {
            format!("{stem} ({number}).{COPY_EXTENSION}")
        };
        let file = folder.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&file) {
            Ok(mut created) => {
                created.write_all(text.as_bytes()).with_context(|| format!("writing {}", file.display()))?;
                return Ok(file);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("creating {}", file.display())),
        }
    }
    bail!("{} already holds {MAX_NUMBERED} files named {stem}: remove some and save again.", folder.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_holds_the_end_of_the_log_from_a_whole_line_and_never_replaces_a_file() {
        let folder = maitty_test_support::TempFolder::new("service-log-copy");
        let log = folder.path().join("daemon.log");
        std::fs::write(&log, "first line\nsecond line\nthird line\n").unwrap();
        assert_eq!(log_tail(&log, 1024).unwrap(), "first line\nsecond line\nthird line\n");
        // Cut inside the second line: the copy starts at the third.
        assert_eq!(log_tail(&log, 15).unwrap(), "third line\n");

        let first = save_copy_in(&log, folder.path()).unwrap();
        let second = save_copy_in(&log, folder.path()).unwrap();
        assert_eq!(first.file_name().unwrap(), concat!(env!("APP_COMMAND"), "-log.txt"));
        assert_eq!(second.file_name().unwrap(), concat!(env!("APP_COMMAND"), "-log (2).txt"));
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "first line\nsecond line\nthird line\n");

        let missing = format!("{:#}", save_copy_in(&folder.path().join("none.log"), folder.path()).unwrap_err());
        assert_eq!(missing, "There is no log yet.");
    }
}
