//! Showing the service's log from the window, and saving a copy of it to send to someone: when the
//! service has stopped or misbehaved, the log is the only record of why.

use std::path::{Path, PathBuf};
use tauri::Manager;

/// The name a copy of the log is saved under (a number is added when it is taken).
const COPY_NAME: &str = "maiker-log.txt";
/// The most of the log's end a copy holds: what happened lately is what is asked for, and it has
/// to fit what an export may be.
const COPY_BYTES: u64 = 4 * 1024 * 1024;

use maitty_diagnostics::log_tail;

/// Saves a copy of the end of the service's log in the Downloads folder, never over a file that is
/// there, shows it in the file manager and says where it is. The window names nothing: the log,
/// the folder and the file name are the host's.
#[tauri::command]
pub async fn export_daemon_log(app: tauri::AppHandle) -> Result<String, String> {
    let folder = app.path().download_dir().map_err(|error| format!("There is no Downloads folder to save it in: {error}"))?;
    tauri::async_runtime::spawn_blocking(move || {
        let file = log_path(&maitty_desktop_client::data_dir());
        if !file.is_file() {
            return Err("There is no log yet.".to_string());
        }
        let saved = crate::export::save_in(&folder, COPY_NAME, &log_tail(&file, COPY_BYTES)?)?;
        // Shown when the system can; the path is told either way.
        if let Err(error) = crate::reveal::show(&saved) {
            tracing::warn!("showing the saved log: {error}");
        }
        Ok(saved.display().to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// The file the service writes (`init_logging` in the daemon), in the data folder.
const LOG_FILE: &str = "daemon.log";

fn log_path(data_dir: &Path) -> PathBuf {
    data_dir.join(LOG_FILE)
}

/// Opens the folder holding the service's log with the log selected. Refused when there is no log yet.
#[tauri::command]
pub fn open_daemon_log() -> Result<(), String> {
    let file = log_path(&maitty_desktop_client::data_dir());
    if !file.is_file() {
        return Err("There is no log yet.".into());
    }
    crate::reveal::show(&file)
}

#[cfg(test)]
mod tests {
    use super::log_tail;

    #[test]
    fn a_copy_holds_the_end_of_the_log_from_a_whole_line() {
        let folder = std::env::temp_dir().join(format!("maitty-log-tail-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("daemon.log");
        std::fs::write(&file, "first line\nsecond line\nthird line\n").unwrap();

        assert_eq!(log_tail(&file, 1024).unwrap(), "first line\nsecond line\nthird line\n");
        // Cut inside the second line: the copy starts at the third.
        assert_eq!(log_tail(&file, 15).unwrap(), "third line\n");
        assert!(log_tail(&folder.join("missing.log"), 1024).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
