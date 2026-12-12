//! Whether an agent's own account is signed in, and signing it out, for Settings › Agents. The
//! asking and telling is `maitty_agent_integrations::account` (shared with the terminal app): the
//! agent's own command line with constant arguments, and no credential kept or read. The webview
//! supplies only the agent's name. Signing in is the agent's own login, run by the daemon
//! (`Query::AgentSignIn`).

use maitty_agent_integrations::account::{self, AccountAgent, AuthStatus};

/// The agent the webview named, when it is one with an account to manage.
fn account_agent(agent: &str) -> Result<AccountAgent, String> {
    AccountAgent::parse(agent).ok_or_else(|| format!("{agent} has no account to manage from here"))
}

/// Runs a blocking question to the agent off the async runtime's threads.
async fn off_the_runtime<T: Send + 'static>(ask: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(ask)
        .await
        .map_err(|error| format!("Could not run the agent: {error}"))?
}

/// Whether the agent is installed and signed in, as the agent itself says.
#[tauri::command]
pub async fn agent_auth_status(agent: String) -> Result<AuthStatus, String> {
    let agent = account_agent(&agent)?;
    off_the_runtime(move || account::status(agent)).await
}

/// Signs the agent's account out, with the agent's own command. Sessions already running keep
/// what they loaded until they are restarted.
#[tauri::command]
pub async fn agent_sign_out(agent: String) -> Result<(), String> {
    let agent = account_agent(&agent)?;
    off_the_runtime(move || account::sign_out(agent)).await
}

#[cfg(test)]
mod tests {
    use super::account_agent;

    #[test]
    fn only_an_agent_with_an_account_command_is_asked() {
        assert!(account_agent("claude").is_ok() && account_agent("codex").is_ok());
        assert!(account_agent("gemini").is_err());
        assert!(account_agent("claude; rm -rf /").is_err());
    }
}
