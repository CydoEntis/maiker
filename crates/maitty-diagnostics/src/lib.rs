//! A problem report: one text a person can send to the maintainer when something went wrong, built
//! the same way by both apps (the desktop app's host and the terminal app). Everything is read from
//! disk, so it works when the service is old, stale or not running. The text holds versions, the
//! system, whether the service answers, machine names, the end of the service's log and of the app's
//! own when it keeps one, the service's recent warnings and errors, and, when it is about one
//! problem, that problem, those before it and the log of the machine it happened on, all cleaned by
//! `redact`. It never holds chat or conversation content, session files, settings, environment
//! variables or any file this crate does not name. A file that cannot be cleaned is left out and the
//! preview says so. Nothing is ever sent from here: each app shows the text and saves it where the
//! person can see it.

pub mod redact;

use maitty_shared::brand::{APP_COMMAND, APP_NAME};
use redact::Context;
use serde::Serialize;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The service's log in its data folder (`init_logging` in the daemon).
pub const LOG_FILE: &str = "daemon.log";
/// How much of the end of the log is read for its tail.
const LOG_TAIL_BYTES: u64 = 256 * 1024;
/// The same in a report about one problem, which has to be short enough to paste.
const REPORT_TAIL_BYTES: u64 = 48 * 1024;
/// How much of the end of the log is searched for warnings and errors.
const PROBLEM_SEARCH_BYTES: u64 = 1024 * 1024;
/// The most warning and error lines shown, newest last.
const MAX_PROBLEMS: usize = 100;
/// The longest line kept; a longer one is cut.
const MAX_LINE_CHARS: usize = 1000;
/// The most of one problem's words taken from the window, and the most problems.
const MAX_WORDS_CHARS: usize = 4000;
const MAX_LED_UP: usize = 20;

/// The name a saved report is offered or written under.
pub fn file_name() -> String {
    format!("{APP_COMMAND}-report.txt")
}

/// What the app knows without reading the log.
pub struct Facts {
    pub app_version: String,
    pub service_version: Option<String>,
    pub sessions: Option<usize>,
    pub reach: String,
    pub system: String,
    pub machines: Vec<String>,
}

/// The app's own log in the data folder, for an app that keeps one: its title in the report, its
/// file name, and what is said when it is not there yet.
pub struct AppLog {
    pub title: &'static str,
    pub file: &'static str,
    pub missing: &'static str,
}

enum Outcome {
    Included(String),
    LeftOut(String),
}

struct Part {
    title: &'static str,
    outcome: Outcome,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPart {
    pub title: &'static str,
    pub included: bool,
    pub note: String,
}

/// What the window shows before anything is saved: each part and whether it is in, the one-paragraph
/// summary to paste into a chat, and the exact text of the file.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub parts: Vec<PreviewPart>,
    pub summary: String,
    pub text: String,
}

/// The problem a report is about, in the words the window showed, and what it showed before.
#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reported {
    pub problem: String,
    pub before: Vec<String>,
    /// The machine it happened on, by its number; none for this computer.
    pub machine: Option<u16>,
}

/// What another machine answered when asked for its service's log.
pub struct RemoteLog(pub Result<String, String>);

fn note_of(part: &Part) -> (bool, String) {
    match &part.outcome {
        Outcome::Included(text) => {
            let lines = text.lines().count();
            (true, format!("{lines} {}", if lines == 1 { "line" } else { "lines" }))
        }
        Outcome::LeftOut(why) => (false, format!("Left out: {why}")),
    }
}

fn facts_part(facts: &Facts) -> Part {
    let service = facts.service_version.as_deref().unwrap_or("not known (no activity file)");
    let sessions = facts.sessions.map_or_else(|| "not known".to_string(), |n| n.to_string());
    let text = format!(
        "App version: {}\nService version: {service}\nCLI version: not collected (the CLI is not run to read it)\nService: {}\nSessions held by the service: {sessions}\nProtocol: {} (oldest this build talks to: {})\nSystem: {}",
        facts.app_version,
        facts.reach,
        maitty_shared::protocol::PROTOCOL_VERSION,
        maitty_shared::protocol::COMPATIBLE_SINCE,
        facts.system,
    );
    Part { title: "Versions, system and service status", outcome: Outcome::Included(text) }
}

fn machines_part(names: &[String], context: &Context) -> Part {
    let text = if names.is_empty() {
        "No remote machines are set up.".to_string()
    } else {
        let listed = names.iter().map(|name| format!("- {}", redact::clean(name, context))).collect::<Vec<_>>().join("\n");
        format!("{listed}\n(Names only. Whether each is reachable is not checked here; the service log below records connection problems.)")
    };
    Part { title: "Remote machine names", outcome: Outcome::Included(text) }
}

fn cap_lines(text: &str) -> String {
    text.lines()
        .map(|line| match line.char_indices().nth(MAX_LINE_CHARS) {
            Some((at, _)) => format!("{}... (cut)", &line[..at]),
            None => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The end of the log, cleaned, or the reason it is not in the bundle.
fn read_log(data_dir: &Path, limit: u64, context: &Context) -> Result<String, String> {
    read_log_named(data_dir, LOG_FILE, "there is no service log yet", limit, context)
}

fn read_log_named(data_dir: &Path, name: &str, missing: &str, limit: u64, context: &Context) -> Result<String, String> {
    let file = data_dir.join(name);
    if !file.is_file() {
        return Err(missing.into());
    }
    let text = log_tail(&file, limit)?;
    if let Some(why) = redact::unsafe_to_clean(text.as_bytes()) {
        return Err(format!("the log could not be cleaned safely, since {why}"));
    }
    Ok(cap_lines(&redact::clean(&text, context)))
}

fn log_part(data_dir: &Path, limit: u64, context: &Context) -> Part {
    let outcome = match read_log(data_dir, limit, context) {
        Ok(text) => Outcome::Included(text),
        Err(why) => Outcome::LeftOut(why),
    };
    Part { title: "Service log (recent)", outcome }
}

fn app_log_part(app_log: &AppLog, data_dir: &Path, limit: u64, context: &Context) -> Part {
    let outcome = match read_log_named(data_dir, app_log.file, app_log.missing, limit, context) {
        Ok(text) => Outcome::Included(text),
        Err(why) => Outcome::LeftOut(why),
    };
    Part { title: app_log.title, outcome }
}

/// What the window said, cut and cleaned like everything else here.
fn words(said: &str, context: &Context) -> String {
    let cut: String = said.chars().take(MAX_WORDS_CHARS).collect();
    redact::clean(&maitty_shared::hidden::sanitize(&cut, true), context)
}

fn reported_parts(reported: &Reported, context: &Context) -> [Part; 2] {
    let from = reported.before.len().saturating_sub(MAX_LED_UP);
    let before: Vec<String> = reported.before[from..].iter().map(|said| words(said, context)).collect();
    [
        Part { title: "The problem", outcome: Outcome::Included(words(&reported.problem, context)) },
        Part {
            title: "Problems shown before it",
            outcome: if before.is_empty() { Outcome::LeftOut("there were none".into()) } else { Outcome::Included(before.join("\n")) },
        },
    ]
}

/// The end of `text`, from the start of a line.
fn end_of(text: &str) -> &str {
    let from = text.len().saturating_sub(REPORT_TAIL_BYTES as usize);
    let cut = (from..=text.len()).find(|at| text.is_char_boundary(*at)).unwrap_or(text.len());
    if cut == 0 { text } else { text[cut..].split_once('\n').map_or("", |(_, rest)| rest) }
}

fn remote_log_part(log: RemoteLog, context: &Context) -> Part {
    let outcome = match log.0 {
        Ok(text) => match redact::unsafe_to_clean(text.as_bytes()) {
            Some(why) => Outcome::LeftOut(format!("the log could not be cleaned safely, since {why}")),
            None => Outcome::Included(cap_lines(&redact::clean(end_of(&text), context))),
        },
        Err(why) => Outcome::LeftOut(redact::clean(&why, context)),
    };
    Part { title: "Service log of the machine it happened on", outcome }
}

fn problems_part(data_dir: &Path, context: &Context) -> Part {
    let outcome = match read_log(data_dir, PROBLEM_SEARCH_BYTES, context) {
        Ok(text) => {
            let problems: Vec<&str> = text.lines().filter(|l| l.contains(" WARN ") || l.contains(" ERROR ")).collect();
            let from = problems.len().saturating_sub(MAX_PROBLEMS);
            Outcome::Included(problems[from..].join("\n"))
        }
        Err(why) => Outcome::LeftOut(why),
    };
    Part { title: "Recent warnings and errors", outcome }
}

/// What the report says about itself, under its title line.
const HEADER: &str = "This was made by Report problem or Settings > Problems so a problem can be looked into without access to your computer.\n\
\n\
It holds: versions, your system's name and version, whether the {APP_NAME} service answers, the names of your remote\n\
machines, the problem and the ones shown before it, and the end of the service's and the app's own log.\n\
It does not hold: chats, conversations, prompts, tool output, file contents, session files, settings,\n\
environment variables, passwords, tokens, API keys or SSH keys.\n\
\n\
Removed from the text before it was saved: your home folder and user names in paths (shown as ~ or [user]),\n\
this computer's name ([this-computer]), IP addresses ([ip]), host names ([host]), values next to names such as\n\
token, password, secret, key or authorization, bearer tokens, web addresses' sign-in parts, private key blocks,\n\
and long keys in the shape of common services. This is automatic and not perfect: read it before you send it.\n\
A part that could not be cleaned safely is left out, and its section says why.";

fn render(parts: &[Part]) -> String {
    let mut text = format!("{APP_NAME} problem report\n{}", HEADER.replace("{APP_NAME}", APP_NAME));
    for part in parts {
        let body = match &part.outcome {
            Outcome::Included(body) => body.clone(),
            Outcome::LeftOut(why) => format!("(left out: {why})"),
        };
        text.push_str(&format!("\n\n===== {} =====\n{body}", part.title));
    }
    text.push('\n');
    text
}

fn summary_of(facts: &Facts, parts: &[Part]) -> String {
    let service = facts.service_version.as_deref().unwrap_or("unknown");
    let problems = parts
        .iter()
        .find(|p| p.title == "Recent warnings and errors")
        .and_then(|p| match &p.outcome {
            Outcome::Included(text) => Some(text.lines().count()),
            Outcome::LeftOut(_) => None,
        });
    let problems = problems.map_or_else(|| "warnings: not collected".to_string(), |n| format!("recent warnings and errors: {n}"));
    format!(
        "{APP_NAME} app {} | service {service} | {} | protocol {} (since {}) | {} | {problems}",
        facts.app_version,
        facts.reach,
        maitty_shared::protocol::PROTOCOL_VERSION,
        maitty_shared::protocol::COMPATIBLE_SINCE,
        facts.system,
    )
}

/// Builds the bundle for `facts` from the logs in `data_dir`: the service's, and the app's own when
/// it keeps one.
pub fn build(
    facts: &Facts,
    reported: Option<&Reported>,
    remote_log: Option<RemoteLog>,
    app_log: Option<&AppLog>,
    data_dir: &Path,
    context: &Context,
) -> Preview {
    let tail = if reported.is_some() { REPORT_TAIL_BYTES } else { LOG_TAIL_BYTES };
    let mut parts: Vec<Part> = Vec::new();
    if let Some(reported) = reported {
        parts.extend(reported_parts(reported, context));
    }
    parts.extend([
        facts_part(facts),
        machines_part(&facts.machines, context),
        problems_part(data_dir, context),
    ]);
    parts.extend(app_log.map(|app_log| app_log_part(app_log, data_dir, tail, context)));
    parts.extend(remote_log.map(|log| remote_log_part(log, context)));
    parts.push(log_part(data_dir, tail, context));
    Preview {
        summary: summary_of(facts, &parts),
        text: render(&parts),
        parts: parts
            .iter()
            .map(|part| {
                let (included, note) = note_of(part);
                PreviewPart { title: part.title, included, note }
            })
            .collect(),
    }
}

/// The end of the log as text, from the start of a line: at most `limit` bytes of it.
pub fn log_tail(file: &Path, limit: u64) -> Result<String, String> {
    let mut log = std::fs::File::open(file).map_err(|error| format!("Could not read the log: {error}"))?;
    let length = log.metadata().map_err(|error| format!("Could not read the log: {error}"))?.len();
    let start = length.saturating_sub(limit);
    log.seek(SeekFrom::Start(start)).map_err(|error| format!("Could not read the log: {error}"))?;
    let mut bytes = Vec::new();
    log.take(limit).read_to_end(&mut bytes).map_err(|error| format!("Could not read the log: {error}"))?;
    let text = String::from_utf8_lossy(&bytes);
    // A copy that starts partway through the log starts at its first whole line.
    let whole = if start == 0 { &text[..] } else { text.split_once('\n').map_or("", |(_, rest)| rest) };
    Ok(whole.to_string())
}

/// This computer's system, as a report names it.
pub fn system_words() -> String {
    let os = sysinfo::System::long_os_version().unwrap_or_else(|| std::env::consts::OS.to_string());
    let kernel = sysinfo::System::kernel_version().unwrap_or_else(|| "unknown".into());
    format!("{os}, kernel {kernel}, {}", std::env::consts::ARCH)
}

/// What text is cleaned with on this computer: its home folder and its name.
pub fn context_here() -> Context {
    Context {
        home: home_folder(),
        host: sysinfo::System::host_name(),
    }
}

fn home_folder() -> Option<String> {
    std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).ok()
}

/// A line of the window's own words cleaned for this computer, for the app's log.
pub fn cleaned_here(line: &str) -> String {
    static HERE: std::sync::OnceLock<Context> = std::sync::OnceLock::new();
    redact::clean(line, HERE.get_or_init(context_here))
}

#[cfg(test)]
mod tests;
