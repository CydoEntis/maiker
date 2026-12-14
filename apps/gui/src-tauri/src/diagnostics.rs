//! A problem report, and Settings › Problems: one text a person can send to the maintainer when something went
//! wrong. `maitty_diagnostics` builds it from what is on disk and cleans it; this module adds what the
//! desktop app knows (its version, whether the service answers, the machines' names, another machine's log) and
//! the app's own log.
//!
//! The window asks for a preview, which builds the file once and keeps it; Save writes that same text
//! to a place the person picks in the system's own save dialog, so the window never names a path.
//! Nothing is ever sent from here.

use maitty_desktop_client::ServiceReach;
use maitty_diagnostics::{AppLog, Facts, Preview, RemoteLog, Reported, build, context_here, system_words};
use std::sync::Mutex;
use std::time::Duration;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

/// How long to wait for the service to answer; a stuck one must not stop the export.
const REACH_WAIT: Duration = Duration::from_secs(3);
/// This app's own log, as a report holds it.
const APP_LOG: AppLog = AppLog { title: "Desktop app log", file: crate::app_log::LOG_FILE, missing: "there is no app log yet" };

/// The bundle last prepared, which Save writes. Replaced by every preview.
static PREPARED: Mutex<Option<String>> = Mutex::new(None);

fn reach_words(reach: &ServiceReach) -> String {
    match reach {
        ServiceReach::Answering => "running and answering".into(),
        ServiceReach::OtherProtocol(version) => format!("running, speaks protocol {version} which this app does not"),
        ServiceReach::NotAnswering => "not answering".into(),
    }
}

/// The service log of another machine. One that is down or too old to be asked leaves it out.
async fn remote_log(wire: &crate::terminal_stream::Wire, machine: u16) -> Result<String, String> {
    let daemon = wire.log_daemon(Some(machine), || Err("that machine is this computer".into()))?;
    maitty_desktop_client::service_log(daemon).await.map_err(|error| format!("{error:#}"))
}

/// Reads what is there and builds the bundle for the window to preview. It asks the service nothing
/// beyond whether it takes a connection, and gives up on that after a few seconds.
#[tauri::command]
pub async fn prepare_diagnostics(
    app: tauri::AppHandle,
    machines: tauri::State<'_, crate::machines::Machines>,
    wire: tauri::State<'_, crate::terminal_stream::Wire>,
    reported: Option<Reported>,
) -> Result<Preview, String> {
    let remote_log = match reported.as_ref().and_then(|reported| reported.machine).filter(|machine| *machine != 0) {
        Some(machine) => Some(RemoteLog(remote_log(&wire, machine).await)),
        None => None,
    };
    let reach = tokio::time::timeout(REACH_WAIT, maitty_desktop_client::service_reach())
        .await
        .map_or_else(|_| "not answering (no reply in 3 seconds)".to_string(), |reach| reach_words(&reach));
    let service = maitty_desktop_client::service_facts();
    let facts = Facts {
        app_version: app.package_info().version.to_string(),
        service_version: service.as_ref().map(|s| s.version.clone()).filter(|v| !v.is_empty()),
        sessions: service.as_ref().map(|s| s.sessions),
        reach,
        system: system_words(),
        machines: machines.0.machines.iter().map(|m| m.name.clone()).collect(),
    };
    let preview = tauri::async_runtime::spawn_blocking(move || build(&facts, reported.as_ref(), remote_log, Some(&APP_LOG), &maitty_desktop_client::data_dir(), &context_here()))
        .await
        .map_err(|error| error.to_string())?;
    *PREPARED.lock().map_err(|_| "the prepared export is unavailable".to_string())? = Some(preview.text.clone());
    Ok(preview)
}

/// Asks where to save the bundle last prepared, in the system's save dialog, and writes it there.
/// Gives the place it went, or `None` when the person closed the dialog.
#[tauri::command]
pub async fn save_diagnostics(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let text = PREPARED
        .lock()
        .map_err(|_| "the prepared export is unavailable".to_string())?
        .clone()
        .ok_or("Prepare the export first.")?;
    let start = app.path().download_dir().ok();
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app.dialog().file().set_file_name(maitty_diagnostics::file_name()).add_filter("Text", &["txt"]);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        let Some(chosen) = dialog.blocking_save_file() else { return Ok(None) };
        let path = chosen.into_path().map_err(|error| format!("That place cannot be saved to: {error}"))?;
        let path = if path.extension().is_some() { path } else { path.with_extension("txt") };
        std::fs::write(&path, text).map_err(|error| format!("Could not save the file: {error}"))?;
        Ok(Some(path.display().to_string()))
    })
    .await
    .map_err(|error| error.to_string())?
}
