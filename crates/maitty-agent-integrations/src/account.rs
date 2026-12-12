//! Whether an agent's own account is signed in, and signing it out, for both apps' Settings. The
//! agent's own command line is asked (`claude auth status`, `codex login status`) and told
//! (`claude auth logout`, `codex logout`): nothing here keeps or reads a credential. Each program
//! is the one found on PATH, its arguments are constants, and a caller supplies only which agent.
//! Signing in is the agent's own login, which the daemon runs (`Query::AgentSignIn`).

use serde::Serialize;
use std::io::Read;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// The agent answers at once; this covers a slow start (its start-up checks).
const ASK_TIMEOUT: Duration = Duration::from_secs(15);
/// How often a program that was asked is looked at for its end.
const POLL: Duration = Duration::from_millis(20);
/// The most of an account's name or a status line that is shown.
const MAX_WORDS_CHARS: usize = 120;

/// An agent whose account can be asked about and signed out here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccountAgent {
    Claude,
    Codex,
}

impl AccountAgent {
    pub const ALL: [AccountAgent; 2] = [AccountAgent::Claude, AccountAgent::Codex];

    /// The agent a name stands for; nothing else parses.
    pub fn parse(id: &str) -> Option<AccountAgent> {
        AccountAgent::ALL.into_iter().find(|agent| agent.id() == id)
    }

    pub fn id(self) -> &'static str {
        match self {
            AccountAgent::Claude => "claude",
            AccountAgent::Codex => "codex",
        }
    }
}

/// What an agent says about its account. `signed_in` is `None` when it could not be asked.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AuthStatus {
    pub installed: bool,
    #[serde(rename = "signedIn")]
    pub signed_in: Option<bool>,
    /// Who is signed in, as the agent says it (an email, or how it signed in); empty when it does not say.
    pub account: String,
    /// The plan, when the agent names one; empty otherwise.
    pub plan: String,
}

/// One line of text for a window: no control characters, no line breaks, cut to a length.
fn one_line(raw: &str) -> String {
    let words: Vec<&str> = raw.split(|c: char| c.is_whitespace() || c.is_control()).filter(|word| !word.is_empty()).collect();
    words.join(" ").chars().take(MAX_WORDS_CHARS).collect()
}

/// Claude Code's `auth status --json`.
fn claude_status(output: &str) -> AuthStatus {
    let Ok(reply) = serde_json::from_str::<serde_json::Value>(output.trim()) else {
        return AuthStatus { installed: true, ..Default::default() };
    };
    let text = |key: &str| one_line(reply.get(key).and_then(serde_json::Value::as_str).unwrap_or_default());
    AuthStatus {
        installed: true,
        signed_in: reply.get("loggedIn").and_then(serde_json::Value::as_bool),
        account: text("email"),
        plan: text("subscriptionType"),
    }
}

/// Codex's `login status`: one line saying how it is logged in, and a failing exit when it is not.
fn codex_status(succeeded: bool, output: &str) -> AuthStatus {
    let line = one_line(output.lines().find(|line| !line.trim().is_empty()).unwrap_or_default());
    let signed_in = succeeded && line.to_lowercase().starts_with("logged in");
    AuthStatus { installed: true, signed_in: Some(signed_in), account: if signed_in { line } else { String::new() }, plan: String::new() }
}

/// An agent's program and the words that ask about, and end, its sign-in.
struct Account {
    executable: anyhow::Result<PathBuf>,
    ask: &'static [&'static str],
    end: &'static [&'static str],
}

fn program(agent: AccountAgent) -> Account {
    match agent {
        AccountAgent::Claude => Account { executable: crate::programs::claude_executable(), ask: &["auth", "status", "--json"], end: &["auth", "logout"] },
        AccountAgent::Codex => Account { executable: crate::programs::codex_executable(), ask: &["login", "status"], end: &["logout"] },
    }
}

/// Runs the agent with fixed words and gives back whether it succeeded and what it printed. It is
/// stopped after `ASK_TIMEOUT`. Blocks: call it off any UI thread.
fn run(executable: PathBuf, words: &'static [&'static str]) -> Result<(bool, String), String> {
    let mut command = crate::quiet::command(executable);
    command
        .args(words)
        // Claude Code will not start inside another Claude Code session, and the app may have been started from one.
        .env_remove("CLAUDECODE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| format!("Could not run the agent: {error}"))?;
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let deadline = Instant::now() + ASK_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                if let Err(error) = child.kill() {
                    tracing::debug!("the agent had already ended: {error}");
                }
                if let Err(error) = child.wait() {
                    tracing::warn!("could not wait for the agent: {error}");
                }
                return Err("The agent did not answer in time".to_string());
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(error) => return Err(format!("Could not run the agent: {error}")),
        }
    };
    let read = |pipe: std::thread::JoinHandle<std::io::Result<Vec<u8>>>| match pipe.join() {
        Ok(Ok(bytes)) => Ok(bytes),
        Ok(Err(error)) => Err(format!("Could not run the agent: {error}")),
        Err(_) => Err("Could not run the agent: its output could not be read".to_string()),
    };
    let (stdout, stderr) = (read(out)?, read(err)?);
    let printed = if stdout.is_empty() { &stderr } else { &stdout };
    Ok((status.success(), String::from_utf8_lossy(printed).into_owned()))
}

/// Reads a pipe to its end on a thread of its own, so a long answer cannot stall the agent while
/// it is waited for.
fn drain(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<std::io::Result<Vec<u8>>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            pipe.read_to_end(&mut bytes)?;
        }
        Ok(bytes)
    })
}

/// Whether the agent is installed and signed in, as the agent itself says. Blocks for as long as
/// the agent takes to answer, at most `ASK_TIMEOUT`.
pub fn status(agent: AccountAgent) -> Result<AuthStatus, String> {
    let account = program(agent);
    let Ok(executable) = account.executable else {
        return Ok(AuthStatus::default());
    };
    let (succeeded, printed) = run(executable, account.ask)?;
    Ok(match agent {
        AccountAgent::Claude => claude_status(&printed),
        AccountAgent::Codex => codex_status(succeeded, &printed),
    })
}

/// Signs the agent's account out, with the agent's own command. Sessions already running keep
/// what they loaded until they are restarted. Blocks like `status`.
pub fn sign_out(agent: AccountAgent) -> Result<(), String> {
    let account = program(agent);
    let executable = account.executable.map_err(|error| format!("{error:#}"))?;
    let (succeeded, printed) = run(executable, account.end)?;
    if succeeded { Ok(()) } else { Err(format!("The agent did not sign out: {}", one_line(&printed))) }
}

#[cfg(test)]
mod tests {
    use super::{AccountAgent, AuthStatus, claude_status, codex_status};

    #[test]
    fn claude_says_who_is_signed_in_and_on_which_plan() {
        let status = claude_status(r#"{"loggedIn":true,"email":"me@example.com","subscriptionType":"max","orgId":"x"}"#);
        assert_eq!(status, AuthStatus { installed: true, signed_in: Some(true), account: "me@example.com".into(), plan: "max".into() });
        assert_eq!(claude_status(r#"{"loggedIn":false}"#).signed_in, Some(false));
    }

    #[test]
    fn an_answer_that_cannot_be_read_says_nothing_about_the_account() {
        assert_eq!(claude_status("not json"), AuthStatus { installed: true, ..Default::default() });
    }

    #[test]
    fn codex_is_signed_in_when_it_says_so_and_exits_well() {
        let status = codex_status(true, "\nLogged in using ChatGPT\n");
        assert_eq!((status.signed_in, status.account.as_str()), (Some(true), "Logged in using ChatGPT"));
        assert_eq!(codex_status(false, "Not logged in").signed_in, Some(false));
        assert_eq!(codex_status(true, "something else").signed_in, Some(false));
    }

    #[test]
    fn only_an_agent_with_an_account_command_is_asked() {
        assert!(AccountAgent::parse("claude").is_some() && AccountAgent::parse("codex").is_some());
        assert!(AccountAgent::parse("gemini").is_none());
        assert!(AccountAgent::parse("claude; rm -rf /").is_none());
    }

    #[test]
    fn a_line_from_the_agent_carries_no_control_characters() {
        let line = super::one_line("a\u{1b}[31m\tb\n c");
        assert!(!line.chars().any(char::is_control), "{line:?}");
    }
}
