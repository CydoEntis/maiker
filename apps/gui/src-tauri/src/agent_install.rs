//! Installing a coding agent on this computer from the window. The allowlist, the install itself
//! and the version check are `maitty_agent_integrations::install` (shared with the terminal app):
//! the window sends an agent's name and nothing else, sees the exact command before it runs
//! (`agent_install_command`), and hears its output while it runs (`install-progress`).
//! See docs/SECURITY.md, "installing an agent from the desktop", which both apps follow.

use maitty_agent_integrations::install::{self, InstallAgent};
use tauri::Emitter;

/// What the window hears while an install runs.
const PROGRESS_EVENT: &str = "install-progress";

fn installable(agent: &str) -> Result<InstallAgent, String> {
    InstallAgent::parse(agent).ok_or_else(|| format!("That is not an agent {} can install.", maitty_shared::brand::APP_NAME))
}

/// The command an agent's install will run on this computer, to show before it runs.
#[tauri::command]
pub fn agent_install_command(agent: String) -> Result<String, String> {
    Ok(install::command(installable(&agent)?))
}

/// What an install came to. `version` is null when it finished but the program was not found
/// afterwards (often a folder not on this app's PATH yet: a new terminal will see it).
#[derive(Debug, serde::Serialize, PartialEq, Eq)]
pub struct Installed {
    pub version: Option<String>,
}

#[derive(Clone, serde::Serialize)]
struct Progress {
    agent: String,
    percent: Option<u8>,
    line: String,
}

fn emit(app: &tauri::AppHandle, agent: InstallAgent, progress: install::Progress) {
    let progress = Progress { agent: agent.id().to_string(), percent: progress.percent, line: progress.line };
    if let Err(error) = app.emit(PROGRESS_EVENT, progress) {
        tracing::warn!("could not tell the window how the install is going: {error}");
    }
}

/// Install `agent` with its documented command, streaming its output as `install-progress`, then
/// ask the program for its version. Runs off the UI thread. Rejects with the reason.
#[tauri::command]
pub async fn install_agent(app: tauri::AppHandle, agent: String) -> Result<Installed, String> {
    let agent = installable(&agent)?;
    tauri::async_runtime::spawn_blocking(move || {
        let version = install::install(agent, |progress| emit(&app, agent, progress))?;
        Ok(Installed { version })
    })
    .await
    .map_err(|error| format!("The install stopped unexpectedly: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::agent_install_command;

    #[test]
    fn only_an_agent_the_app_installs_has_a_command() {
        assert!(agent_install_command("claude".into()).is_ok());
        assert!(agent_install_command("copilot".into()).is_err());
    }
}
