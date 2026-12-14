//! State for the pane menu and settings screen. Drawing lives in render.rs;
//! the key handling that needs the whole app lives in mod.rs.

use crate::config::Config;
use anyhow::{Context, Result};

// ---- settings --------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Bool,
    /// A switch that reads the other way round: on means the stored flag is false (Reduce
    /// motion over the stored `motion`).
    BoolOff,
    Choice(&'static [&'static str]),
    #[allow(dead_code)]
    Number {
        step: f64,
        min: f64,
        max: f64,
    },
    Int {
        step: i64,
        min: i64,
        max: i64,
    },
    Text,
    Key,
    /// A program: the ones of these installed here to pick from (and "default"); Enter
    /// types any other.
    Program(&'static [&'static str]),
    /// A folder: Enter opens the folder browser to pick one.
    Folder,
    Spinner,
    /// An amount in US dollars, 0 for none: the arrows step it, Enter types one.
    Dollars,
}

/// How far the arrows move a dollar amount.
const DOLLARS_STEP: f64 = 10.0;
const CENTS_PER_DOLLAR: f64 = 100.0;

/// Editors the app offers when they're installed.
pub const EDITORS: &[&str] = &[
    "code",
    "cursor",
    "zed",
    "nvim",
    "vim",
    "hx",
    "micro",
    "nano",
    "emacs",
    "subl",
    "notepad++",
    "notepad",
];
/// Shells the app offers when they're installed.
pub const SHELLS: &[&str] = &[
    "pwsh",
    "powershell",
    "cmd",
    "bash",
    "zsh",
    "fish",
    "nu",
    "elvish",
    "xonsh",
];

/// The choices for a program setting: "default" first, then the candidates installed here,
/// then the current value if it's something else. Looked up once per run (PATH doesn't
/// change under us).
pub fn program_options(cands: &'static [&'static str], current: &str) -> Vec<String> {
    use std::sync::{Mutex, OnceLock};
    static FOUND: OnceLock<Mutex<std::collections::HashMap<usize, Vec<String>>>> = OnceLock::new();
    let key = cands.as_ptr() as usize;
    let installed = FOUND
        .get_or_init(Default::default)
        .lock()
        .map(|mut m| {
            m.entry(key)
                .or_insert_with(|| {
                    cands
                        .iter()
                        .filter(|c| crate::proc::on_path(c))
                        .map(|c| c.to_string())
                        .collect()
                })
                .clone()
        })
        .unwrap_or_default();
    let mut out = vec!["default".to_string()];
    out.extend(installed);
    if !current.is_empty() && !out.iter().any(|o| o == current) {
        out.push(current.to_string());
    }
    out
}

#[derive(Debug)]
pub struct Setting {
    pub path: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    /// Which page of the settings view it's on.
    pub cat: Cat,
    /// One plain sentence: what it changes.
    pub help: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cat {
    General,
    Appearance,
    Alerts,
    /// The configured machines, one row each; not a list of settings.
    Machines,
    Agents,
    /// The version and its update: not a list of settings.
    About,
    // The pages below the design's six: kept so no setting becomes unreachable.
    Sessions,
    Check,
    Keys,
    /// The errors this window showed, each with its report: not a list of settings.
    Problems,
}

impl Cat {
    pub const ALL: [Cat; 10] = [
        Cat::General,
        Cat::Appearance,
        Cat::Alerts,
        Cat::Machines,
        Cat::Agents,
        Cat::About,
        Cat::Sessions,
        Cat::Check,
        Cat::Keys,
        Cat::Problems,
    ];

    /// How many pages the design lists; the rest follow under a rule.
    pub const DESIGNED: usize = 6;

    pub fn label(self) -> &'static str {
        match self {
            Cat::General => "General",
            Cat::Sessions => "Sessions",
            Cat::Appearance => "Appearance",
            Cat::Alerts => "Notifications",
            Cat::Machines => "Machines",
            Cat::Agents => "Agents",
            Cat::About => "About",
            Cat::Check => "Check",
            Cat::Keys => "Keys",
            Cat::Problems => "Problems",
        }
    }
}

pub const SETTINGS: &[Setting] = &[
    // General
    Setting {
        path: "ui.update_check",
        label: "Check for updates",
        kind: Kind::Bool,
        cat: Cat::General,
        help: concat!(
            "On start, and every few hours while open, look for a newer ",
            env!("APP_COMMAND"),
            ". The Update button installs it."
        ),
    },
    Setting {
        path: "updates.machines",
        label: "Update remote machines too",
        kind: Kind::Bool,
        cat: Cat::General,
        help: "After this computer updates, each machine follows once its agents are idle. Off: press u on each in Machines.",
    },
    Setting {
        path: "updates.install_when_idle",
        label: "Install updates when idle",
        kind: Kind::Bool,
        cat: Cat::General,
        help: "Never while an agent is working or waiting on you, nor within five minutes of typing, nor while this window is in front.",
    },
    Setting {
        path: "updates.restart_service_when_idle",
        label: "Restart the service when idle",
        kind: Kind::Bool,
        cat: Cat::General,
        help: "After an update, an older service restarts by itself once no agent is working or waiting on you. Sessions come back.",
    },
    Setting {
        path: "ui.splash",
        label: "Splash screen",
        kind: Kind::Bool,
        cat: Cat::General,
        help: concat!(
            "Show the ",
            env!("APP_COMMAND"),
            " and what happened while you were away when you start."
        ),
    },
    Setting {
        path: "ui.splash_animation",
        label: "Splash animation",
        kind: Kind::Choice(&["cold start", "always", "never"]),
        cat: Cat::General,
        help: "The wordmark falls into place. cold start: the first start of a version, or when nothing is running. Off with Motion off.",
    },
    Setting {
        path: "prefix",
        label: "Leader key",
        kind: Kind::Key,
        cat: Cat::General,
        help: "Press it, let go, then a key. Enter, then press the new leader.",
    },
    Setting {
        path: "ui.mouse",
        label: "Mouse",
        kind: Kind::Bool,
        cat: Cat::Appearance,
        help: "Click, right-click and scroll. Every action keeps its key too. Hold Shift to select text with your terminal.",
    },
    Setting {
        path: "ui.alt_keys",
        label: "Alt+letter shortcuts",
        kind: Kind::Bool,
        cat: Cat::General,
        help: "Alt+n shell, a session, x close, s / d split, r rename, without the leader. Change them in Settings › Keys.",
    },
    Setting {
        path: "ui.alt_arrows",
        label: "Alt+arrows move between panes",
        kind: Kind::Bool,
        cat: Cat::General,
        help: "Without the leader. Turn it off if your shell jumps words with Alt+arrows.",
    },
    Setting {
        path: "ui.which_key",
        label: "Leader waits for next key",
        kind: Kind::Bool,
        cat: Cat::General,
        help: "After the leader, list every key if you pause. Off: the Menu and ? list them.",
    },
    Setting {
        path: "shell",
        label: "Shell",
        kind: Kind::Program(SHELLS),
        cat: Cat::General,
        help: "The shell new sessions run. Empty: pwsh / powershell on Windows, $SHELL elsewhere.",
    },
    Setting {
        path: "editor",
        label: "Editor",
        kind: Kind::Program(EDITORS),
        cat: Cat::General,
        help: concat!(
            "Opens files from ",
            env!("APP_COMMAND"),
            ". Empty: $VISUAL, $EDITOR, then code. nvim, hx, … open inside ",
            env!("APP_COMMAND"),
            "."
        ),
    },
    Setting {
        path: "ui.start_dir",
        label: "Start folder",
        kind: Kind::Folder,
        cat: Cat::General,
        help: concat!(
            "Where plain `",
            env!("APP_COMMAND"),
            "` opens, and the shell after you close everything. Empty: where you run it. ~ is home."
        ),
    },
    Setting {
        path: "shell_integration",
        label: "PowerShell folder tracking",
        kind: Kind::Bool,
        cat: Cat::General,
        help: concat!(
            "Lets ",
            env!("APP_COMMAND"),
            " see where PowerShell sessions cd to."
        ),
    },
    // Appearance
    Setting {
        path: "appearance",
        label: "Theme",
        kind: Kind::Choice(crate::config::APPEARANCES),
        cat: Cat::Appearance,
        help: "Which theme shows: your dark one or your light one. Pick each below.",
    },
    Setting {
        path: "theme_dark",
        label: "Dark theme",
        kind: Kind::Choice(crate::theme::BUILTIN),
        cat: Cat::Appearance,
        help: "Enter to search and preview dark themes. Enter in the browser applies your choice.",
    },
    Setting {
        path: "theme_light",
        label: "Light theme",
        kind: Kind::Choice(crate::theme::BUILTIN),
        cat: Cat::Appearance,
        help: "Enter to search and preview light themes. Enter in the browser applies your choice.",
    },
    Setting {
        path: "ui.sidebar_position",
        label: "Sidebar side",
        kind: Kind::Choice(&["left", "right"]),
        cat: Cat::Appearance,
        help: "Which edge the sidebar sits on.",
    },
    Setting {
        path: "ui.padding",
        label: "Padding",
        kind: Kind::Choice(crate::config::SIZES),
        cat: Cat::Appearance,
        help: "Space round the whole screen.",
    },
    Setting {
        path: "ui.background",
        label: "Background",
        kind: Kind::Choice(&["terminal", "solid"]),
        cat: Cat::Appearance,
        help: concat!(
            "terminal: your terminal's background shows through. solid: ",
            env!("APP_COMMAND"),
            " paints every cell."
        ),
    },
    Setting {
        path: "ui.motion",
        label: "Reduce motion",
        kind: Kind::BoolOff,
        cat: Cat::Appearance,
        help: "Holds slides, glides and fades still. Always on over SSH.",
    },
    Setting {
        path: "ui.gap",
        label: "Gap",
        kind: Kind::Choice(crate::config::SIZES),
        cat: Cat::Appearance,
        help: "Space between floating panes, in rows stacked and columns side by side.",
    },
    Setting {
        path: "ui.rounded",
        label: "Corners",
        kind: Kind::Choice(crate::config::Rounding::NAMES),
        cat: Cat::Appearance,
        help: "Pills also rounds chips and rows (needs a Nerd Font). Folded is GUI only; a GUI set to Folded uses Rounded here.",
    },
    Setting {
        path: "ui.dim",
        label: "Dim unfocused",
        kind: Kind::Choice(crate::config::DIMS),
        cat: Cat::Appearance,
        help: "How far the panes you're not in fade. Their colours stay recognisable.",
    },
    Setting {
        path: "ui.focus_border",
        label: "Focus border",
        kind: Kind::Choice(&["accent", "bright", "none"]),
        cat: Cat::Appearance,
        help: "How the pane you're in is outlined.",
    },
    Setting {
        path: "ui.cursor",
        label: "Cursor",
        kind: Kind::Choice(crate::config::CURSOR_SHAPES),
        cat: Cat::Appearance,
        help: "The caret where a pane's program picks none: block, underline or line. vim keeps its own.",
    },
    Setting {
        path: "ui.cursor_blink",
        label: "Cursor blink",
        kind: Kind::Bool,
        cat: Cat::Appearance,
        help: "Blink that caret. No effect with your terminal's own cursor.",
    },
    Setting {
        path: "ui.glyphs",
        label: "Status glyphs",
        kind: Kind::Choice(&["dots", "unicode"]),
        cat: Cat::Appearance,
        help: "dots: a coloured dot and a word per session. unicode: a shape per state.",
    },
    Setting {
        path: "ui.spinner",
        label: "Working spinner",
        kind: Kind::Spinner,
        cat: Cat::Appearance,
        help: "How a working agent's mark moves: Snake, Pulse, Braille and more. Other status icons keep their meaning.",
    },
    // Sessions
    Setting {
        path: "sessions.agent",
        label: "Default agent",
        kind: Kind::Choice(crate::config::NEW_AGENTS),
        cat: Cat::General,
        help: concat!("Used for new sessions. You can still pick per session. last used is the last one you started from ", env!("APP_NAME"), "."),
    },
    Setting {
        path: "sessions.where",
        label: "Where",
        kind: Kind::Choice(crate::config::NEW_WHERE),
        cat: Cat::Sessions,
        help: "new worktree: its own branch, so sessions side by side don't collide.",
    },
    Setting {
        path: "ui.sidebar_tabs",
        label: "Tabs in the sidebar",
        kind: Kind::Choice(crate::config::SIDEBAR_TABS),
        cat: Cat::Sessions,
        help: "A session's tabs as lines under its row. busy: only those working or needing you, and the one on screen.",
    },
    Setting {
        path: "worktree.per_agent",
        label: "Own worktree for new sessions",
        kind: Kind::Bool,
        cat: Cat::General,
        help: "Each new session gets its own branch folder, so two sessions never edit the same files.",
    },
    Setting {
        path: "worktree.base_on_default",
        label: "Branch from default branch",
        kind: Kind::Bool,
        cat: Cat::Sessions,
        help: "A new worktree branches from origin's default branch, not the branch the main folder is on.",
    },
    Setting {
        path: "worktree.command",
        label: "Start in new worktrees",
        kind: Kind::Text,
        cat: Cat::Sessions,
        help: "A command to run in every new worktree (e.g. claude). Empty: a shell.",
    },
    Setting {
        path: "worktree.delete_with_last",
        label: "Remove worktree with last agent",
        kind: Kind::Bool,
        cat: Cat::Sessions,
        help: concat!(
            "Closing the last thing in a worktree ",
            env!("APP_COMMAND"),
            " made removes its folder; the branch stays. Merged and clean goes; unmerged asks."
        ),
    },
    Setting {
        path: "restore.enabled",
        label: "Restore sessions at startup",
        kind: Kind::Bool,
        cat: Cat::General,
        help: "Reopens every session that was open, at the same place.",
    },
    Setting {
        path: "restore.agents",
        label: "Resume agents",
        kind: Kind::Bool,
        cat: Cat::Sessions,
        help: "Restart agents in their last conversation (claude --resume, codex resume).",
    },
    Setting {
        path: "restore.resume_without_asking",
        label: "Resume without asking",
        kind: Kind::Bool,
        cat: Cat::Sessions,
        help: "After a restart, resume every agent it stopped instead of asking which in Resume sessions.",
    },
    Setting {
        path: "restore.commands",
        label: "Re-run commands",
        kind: Kind::Bool,
        cat: Cat::Sessions,
        help: "Run again the commands sessions were started with (lazygit, a dev server, ...).",
    },
    Setting {
        path: "restore.output",
        label: "Keep each pane's recent output",
        kind: Kind::Bool,
        cat: Cat::Sessions,
        help: "Saved to disk so it's there after a restart. May include secrets shown on screen; off deletes it.",
    },
    Setting {
        path: "restore.keep_running",
        label: "Keep panes running",
        kind: Kind::Bool,
        cat: Cat::Sessions,
        help: "Panes live on while the server restarts (an update, a crash). From the next start; kill-server --forget ends them.",
    },
    Setting {
        path: "scrollback",
        label: "Scrollback lines",
        kind: Kind::Int {
            step: 1000,
            min: 1000,
            max: 100_000,
        },
        cat: Cat::Sessions,
        help: "How much history each session keeps for scrolling and search.",
    },
    // Alerts
    Setting {
        path: "notify.sound",
        label: "Alert sounds",
        kind: Kind::Bool,
        cat: Cat::Alerts,
        help: "Every alert sound, on or off. Off silences the two below.",
    },
    Setting {
        path: "notify.sound_on_needs",
        label: "Sound when an agent needs you",
        kind: Kind::Bool,
        cat: Cat::Alerts,
        help: "A sound when an agent you are not looking at asks you something. Pick which one below.",
    },
    Setting {
        path: "notify.sound_on_done",
        label: "Sound when an agent finishes",
        kind: Kind::Bool,
        cat: Cat::Alerts,
        help: "A sound when an agent you are not looking at finishes. Once per request: not again when it picks itself back up.",
    },
    Setting {
        path: "notify.sound_needs",
        label: "Needs-you sound",
        kind: Kind::Choice(maitty_shared::sounds::CHOICES),
        cat: Cat::Alerts,
        help: "Which sound plays when an agent needs you. Off silences just this one.",
    },
    Setting {
        path: "notify.sound_done",
        label: "Finished sound",
        kind: Kind::Choice(maitty_shared::sounds::CHOICES),
        cat: Cat::Alerts,
        help: "Which sound plays when an agent you are not looking at finishes. Off silences just this one.",
    },
    Setting {
        path: "notify.volume",
        label: "Sound volume",
        kind: Kind::Choice(maitty_settings::config::VOLUMES),
        cat: Cat::Alerts,
        help: "How loud the alert sounds are.",
    },
    Setting {
        path: "notify.phone_topic",
        label: "Phone alerts (ntfy topic)",
        kind: Kind::Text,
        cat: Cat::Alerts,
        help: concat!(
            "Subscribe to a hard-to-guess topic in the free ntfy app and put it here. Empty is off. ",
            env!("APP_COMMAND"),
            " test-alert tries it."
        ),
    },
    Setting {
        path: "notify.phone_after",
        label: "Phone: after waiting (s)",
        kind: Kind::Int {
            step: 30,
            min: 0,
            max: 3600,
        },
        cat: Cat::Alerts,
        help: "Only once an agent has waited this long unanswered, so it stays quiet while you're at your desk.",
    },
    Setting {
        path: "notify.phone_done",
        label: "Phone: when one finishes too",
        kind: Kind::Bool,
        cat: Cat::Alerts,
        help: "Also when an agent finishes and nobody has looked (after the same wait).",
    },
    Setting {
        path: "notify.phone_text",
        label: "Phone: say what it's doing",
        kind: Kind::Bool,
        cat: Cat::Alerts,
        help: "Put the agent's task in the alert. Off: just which agent and where. On ntfy.sh the topic is the only secret.",
    },
    // Agents
    Setting {
        path: "detection.working_window_ms",
        label: "Working window (ms)",
        kind: Kind::Int {
            step: 250,
            min: 250,
            max: 10_000,
        },
        cat: Cat::Agents,
        help: "For agents without hooks: output this recent counts as working.",
    },
    Setting {
        path: "sessions.helpers",
        label: "Sessions may start helpers",
        kind: Kind::Choice(crate::config::HELPERS_MAY),
        cat: Cat::Agents,
        help: "ask: the first time, the row asks you once (1 allow · 2 always in this project · 3 no). always and never answer for you.",
    },
    Setting {
        path: "sessions.helpers_at_once",
        label: "Helpers at once",
        kind: Kind::Choice(crate::config::HELPERS_AT_ONCE),
        cat: Cat::Agents,
        help: "Per session. Extra helpers wait their turn.",
    },
    Setting {
        path: "ui.subagent_count",
        label: "Subagents in the sidebar",
        kind: Kind::Bool,
        cat: Cat::Agents,
        help: "Lists the subagents of an agent's current turn under its row, as its hooks report them.",
    },
    Setting {
        path: "auto_continue",
        label: "Continue after a limit",
        kind: Kind::Bool,
        cat: Cat::Agents,
        help: "An agent stopped by its plan limit is told \"continue\" once the limit resets.",
    },
    Setting {
        path: "monthly_budget",
        label: "Monthly budget",
        kind: Kind::Dollars,
        cat: Cat::Agents,
        help: "In US dollars. Usage and cost (u) shows the last 30 days' reported cost against it. Enter types an amount; 0 is none.",
    },
    Setting {
        path: "permissions.bypass.claude",
        label: "Bypass Permissions · Claude",
        kind: Kind::Bool,
        cat: Cat::Agents,
        help: "On: Claude starts with --dangerously-skip-permissions, never asking. Off: it asks first.",
    },
    Setting {
        path: "permissions.bypass.codex",
        label: "Bypass Permissions · Codex",
        kind: Kind::Bool,
        cat: Cat::Agents,
        help: "On: Codex starts with no sandbox and no approvals. Off: it asks first.",
    },
    Setting {
        path: "permissions.bypass.gemini",
        label: "Bypass Permissions · Gemini",
        kind: Kind::Bool,
        cat: Cat::Agents,
        help: "On: Gemini starts with --yolo, approving every tool. Off: it asks first.",
    },
    Setting {
        path: "mcp.approve",
        label: "Agents may approve prompts",
        kind: Kind::Choice(&["never", "safe", "always"]),
        cat: Cat::Agents,
        help: concat!(
            "Through ",
            env!("APP_COMMAND"),
            " mcp. safe: only commands on [mcp] safe (tests, lint, git status…). Saying no is always allowed."
        ),
    },
    Setting {
        path: "mcp.scope",
        label: "Agents can reach",
        kind: Kind::Choice(&["project", "all"]),
        cat: Cat::Agents,
        help: concat!(
            "project: only sessions in the calling agent's own repo. Set up with: ",
            env!("APP_COMMAND"),
            " integrate mcp"
        ),
    },
];

pub fn in_cat(cat: Cat) -> Vec<&'static Setting> {
    SETTINGS.iter().filter(|s| s.cat == cat).collect()
}

/// The effective value of a setting (defaults included), as TOML.
/// A setting that is picked in the theme browser rather than stepped through.
pub fn is_theme_row(path: &str) -> bool {
    matches!(path, "theme_dark" | "theme_light")
}

pub fn current(cfg: &Config, path: &str) -> Option<toml::Value> {
    let mut v = toml::Value::try_from(cfg).ok()?;
    for part in path.split('.') {
        v = v.get(part)?.clone();
    }
    Some(v)
}

/// Whether a switch setting reads as on (the flag, or its opposite for `BoolOff`).
pub fn is_on(cfg: &Config, s: &Setting) -> bool {
    let flag = current(cfg, s.path)
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    flag != (s.kind == Kind::BoolOff)
}

pub fn display(cfg: &Config, s: &Setting) -> String {
    if s.kind == Kind::Spinner {
        return crate::config::spinner_name(&cfg.ui.spinner).into();
    }
    match (s.kind, current(cfg, s.path)) {
        (Kind::Key, Some(toml::Value::String(k))) => k
            .parse::<crate::keys::KeySpec>()
            .map(|k| k.to_string())
            .unwrap_or(k),
        (Kind::Bool | Kind::BoolOff, Some(toml::Value::Boolean(_))) => {
            (if is_on(cfg, s) { "on" } else { "off" }).into()
        }
        (Kind::Number { .. }, Some(toml::Value::Float(f))) => format!("{f:.2}"),
        (Kind::Dollars, Some(v)) => {
            let dollars = v.as_float().unwrap_or(0.0);
            if dollars > 0.0 { format!("${dollars:.2}") } else { "none".into() }
        }
        (Kind::Text, Some(toml::Value::String(t))) if t.is_empty() => "(shell)".into(),
        (_, Some(toml::Value::String(t))) => t,
        (_, Some(other)) => other.to_string(),
        (_, None) => String::new(),
    }
}

/// The value one step left (`dir` -1) or right (+1) of the current one.
pub fn step(cfg: &Config, s: &Setting, dir: i64) -> Option<toml_edit::Value> {
    let cur = current(cfg, s.path)?;
    Some(match s.kind {
        Kind::Bool | Kind::BoolOff => (!cur.as_bool()?).into(),
        Kind::Choice(opts) => {
            let i = opts
                .iter()
                .position(|o| Some(*o) == cur.as_str())
                .unwrap_or(0) as i64;
            let n = opts.len() as i64;
            // The arrows stop at the first and the last choice instead of wrapping round.
            opts[(i + dir).clamp(0, n - 1) as usize].into()
        }
        Kind::Number { step, min, max } => {
            let v = cur.as_float().unwrap_or(0.0) + step * dir as f64;
            ((v.clamp(min, max) * 100.0).round() / 100.0).into()
        }
        Kind::Int { step, min, max } => (cur.as_integer().unwrap_or(0) + step * dir)
            .clamp(min, max)
            .into(),
        Kind::Program(cands) => {
            let now = cur.as_str().unwrap_or_default().to_string();
            let opts = program_options(cands, &now);
            let i = opts.iter().position(|o| *o == now).unwrap_or(0) as i64;
            let next = &opts[(i + dir).clamp(0, opts.len() as i64 - 1) as usize];
            (if next == "default" { "" } else { next.as_str() }).into()
        }
        Kind::Dollars => {
            let v = cur.as_float().unwrap_or(0.0) + DOLLARS_STEP * dir as f64;
            let max = crate::config::MONTHLY_BUDGET_MAX;
            ((v.clamp(0.0, max) * CENTS_PER_DOLLAR).round() / CENTS_PER_DOLLAR).into()
        }
        Kind::Text | Kind::Key | Kind::Folder | Kind::Spinner => return None,
    })
}

/// A dollar amount as the field shows it to edit: `12.50`, or empty for none.
pub fn dollars_text(cfg: &Config, s: &Setting) -> String {
    match current(cfg, s.path).and_then(|v| v.as_float()) {
        Some(d) if d > 0.0 => format!("{d:.2}"),
        _ => String::new(),
    }
}

/// What was typed for a dollar amount, as the desktop's budget box reads it: empty is none, a
/// leading `$` is allowed, and anything but a plain amount with at most two decimals, up to the
/// largest budget, is refused.
pub fn parse_dollars(text: &str) -> Option<f64> {
    let cleaned = text.trim().trim_start_matches('$').trim();
    if cleaned.is_empty() {
        return Some(0.0);
    }
    let (whole, cents) = cleaned.split_once('.').unwrap_or((cleaned, ""));
    let digits = |part: &str| part.chars().all(|c| c.is_ascii_digit());
    let plain = !whole.is_empty() && digits(whole) && digits(cents) && cents.len() <= 2 && !cleaned.ends_with('.');
    let value: f64 = cleaned.parse().ok().filter(|_| plain)?;
    (value <= crate::config::MONTHLY_BUDGET_MAX).then_some(value)
}

/// Write one setting into config.toml, keeping the rest of the file (comments included).
pub fn write(path: &str, value: toml_edit::Value) -> Result<()> {
    let parts: Vec<&str> = path.split('.').collect();
    write_at(&parts, value)
}

/// Write a value at a path of keys (a key may contain dots, like the `.` shortcut).
pub fn write_at(parts: &[&str], mut value: toml_edit::Value) -> Result<()> {
    edit_config(|doc| {
        let (leaf, tables) = parts.split_last().context("empty setting path")?;
        let mut table = doc.as_table_mut();
        for part in tables {
            if !table.contains_key(part) {
                // Implicit: `[keys.prefix]` without an empty `[keys]` above it.
                let mut new = toml_edit::Table::new();
                new.set_implicit(true);
                table.insert(part, toml_edit::Item::Table(new));
            }
            table = table[*part]
                .as_table_mut()
                .with_context(|| format!("`{part}` in config.toml is not a table"))?;
        }
        if let Some(old) = table.get_mut(leaf).and_then(toml_edit::Item::as_value_mut) {
            // Replacing the whole entry discards comments attached to its key and value.
            *value.decor_mut() = old.decor().clone();
            *old = value;
        } else {
            table.insert(leaf, toml_edit::value(value));
        }
        Ok(())
    })
}

/// Change config.toml through `edit`, keeping the rest of the file (comments included).
pub fn edit_config(edit: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<()>) -> Result<()> {
    crate::config::edit_config(edit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_budget_is_typed_as_the_desktops_box_reads_it() {
        assert_eq!(parse_dollars(""), Some(0.0), "empty is no budget");
        assert_eq!(parse_dollars(" $50 "), Some(50.0));
        assert_eq!(parse_dollars("12.50"), Some(12.5));
        for wrong in ["12.505", "-5", "abc", "1e3", "5.", ".5", "1000001"] {
            assert_eq!(parse_dollars(wrong), None, "{wrong}");
        }
        let s = SETTINGS.iter().find(|s| s.path == "monthly_budget").expect("the budget setting");
        let mut cfg = Config::default();
        assert_eq!(display(&cfg, s), "none");
        assert_eq!(dollars_text(&cfg, s), "");
        assert_eq!(step(&cfg, s, -1).map(|v| v.to_string()), Some("0.0".into()), "never below none");
        cfg.monthly_budget = 12.5;
        assert_eq!(display(&cfg, s), "$12.50");
        assert_eq!(dollars_text(&cfg, s), "12.50");
        assert_eq!(step(&cfg, s, 1).map(|v| v.to_string()), Some("22.5".into()));
    }

    #[test]
    fn settings_step_and_display() {
        let cfg = Config::default();
        assert!(
            SETTINGS.iter().all(|s| s.path != "sleep_after"),
            "automatic agent sleep is no longer configurable"
        );
        assert!(
            SETTINGS.iter().all(|s| s.path != "ui.wake_animation"),
            "wake animations are no longer configurable"
        );
        for s in SETTINGS.iter().filter(|s| s.path != "shell") {
            // `shell` is unset by default (the app picks one), so it has no value yet.
            assert!(
                current(&cfg, s.path).is_some(),
                "missing setting {}",
                s.path
            );
        }
        let lines = SETTINGS.iter().find(|s| s.path == "scrollback").unwrap();
        assert_eq!(
            step(&cfg, lines, 1).unwrap().as_integer(),
            Some(cfg.scrollback as i64 + 1000)
        );
        let side = SETTINGS
            .iter()
            .find(|s| s.path == "ui.sidebar_position")
            .unwrap();
        assert_eq!(step(&cfg, side, 1).unwrap().as_str(), Some("right"));
        // Left is the first choice: an arrow left stays on it instead of wrapping to the last.
        assert_eq!(step(&cfg, side, -1).unwrap().as_str(), Some("left"));
        let leader = SETTINGS.iter().find(|s| s.path == "prefix").unwrap();
        assert_eq!(display(&cfg, leader), "C-Space");
    }

    #[test]
    fn write_keeps_comments() {
        let dir = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-settings-{}"),
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        std::fs::write(
            &file,
            "# my notes\ntheme = \"tokyo-night\"\n\n[ui]\n# my ui notes\nsidebar = true\n",
        )
        .unwrap();
        // SAFETY: tests touching <APP>_CONFIG run in this one test only.
        unsafe { std::env::set_var(concat!(env!("APP_ENV"), "_CONFIG"), &file) };
        write("ui.which_key_delay_ms", 500.into()).unwrap();
        write("worktree.command", "claude".into()).unwrap();
        let (tx, _) = super::super::mpsc::unbounded_channel();
        let (bg_tx, mut bg_rx) = super::super::mpsc::unbounded_channel();
        let mut app = super::super::App::new(Config::load().unwrap(), tx, None, bg_tx);
        app.splash = false;
        app.open_themes_on(true);
        app.on_paste("github light".into());
        app.on_key(super::super::KeyEvent::new(
            super::super::KeyCode::Enter,
            super::super::KeyModifiers::NONE,
        ));
        assert!(matches!(
            app.mode,
            super::super::Mode::Themes { saving: true, .. }
        ));
        app.on_bg(bg_rx.blocking_recv().unwrap());
        assert_eq!(app.cfg.theme_light, "github-light");
        assert_eq!(
            app.cfg.theme, "tokyo-night",
            "a light pick leaves the dark theme they had showing"
        );
        assert_eq!(app.theme.bg, crate::theme::Theme::named("tokyo-night").bg);
        assert!(matches!(app.mode, super::super::Mode::ScreenSettings(_)));
        let out = std::fs::read_to_string(&file).unwrap();
        assert!(out.contains("theme_light = \"github-light\""));
        // A directory cannot be a config file: failed saves retain the browser and applied theme.
        unsafe { std::env::set_var(concat!(env!("APP_ENV"), "_CONFIG"), &dir) };
        app.open_themes_on(false);
        app.on_paste("dracula".into());
        app.on_key(super::super::KeyEvent::new(
            super::super::KeyCode::Enter,
            super::super::KeyModifiers::NONE,
        ));
        app.on_bg(bg_rx.blocking_recv().unwrap());
        assert_eq!(app.cfg.theme, "tokyo-night");
        assert!(
            matches!(&app.mode, super::super::Mode::Themes { query, saving: false, .. } if query == "dracula")
        );
        // SAFETY: this existing config-save test owns <APP>_CONFIG; all prior jobs have completed.
        unsafe { std::env::set_var(concat!(env!("APP_ENV"), "_CONFIG"), &file) };
        app.open_spinners();
        app.spinner_pick(3);
        app.on_key(super::super::KeyEvent::new(
            super::super::KeyCode::Enter,
            super::super::KeyModifiers::NONE,
        ));
        assert!(matches!(&app.mode, super::super::Mode::Spinners(v) if v.saving));
        app.on_bg(bg_rx.blocking_recv().unwrap());
        assert_eq!(app.cfg.ui.spinner, ["|", "/", "-", "\\"]);
        assert_eq!(Config::load().unwrap().ui.spinner, app.cfg.ui.spinner);
        // An arrow on a theme row applies the next theme at once and keeps it in the file.
        let dark = super::super::themes::matching("", false);
        let before = dark.iter().position(|n| *n == app.cfg.theme_dark || crate::theme::canonical(&app.cfg.theme_dark) == *n).unwrap_or(0);
        app.step_theme(false, 1);
        assert_eq!(app.cfg.theme_dark, dark[(before + 1).min(dark.len() - 1)]);
        // At the last theme an arrow right stops there; at the first an arrow left stops there.
        let at = |app: &super::super::App| dark.iter().position(|n| crate::theme::canonical(&app.cfg.theme_dark) == *n).unwrap();
        let mut trail = Vec::new();
        for _ in 0..dark.len() + 2 {
            let was = at(&app);
            app.step_theme(false, 1);
            trail.push(app.cfg.theme_dark.clone());
            assert!(at(&app) == (was + 1).min(dark.len() - 1), "one step right from {was}: {trail:?}");
        }
        assert_eq!(at(&app), dark.len() - 1, "the list does not wrap");
        for _ in 0..dark.len() + 2 {
            let was = at(&app);
            app.step_theme(false, -1);
            assert!(at(&app) == was.saturating_sub(1), "one step left from {was} landed on {} ({}): {dark:?}", at(&app), app.cfg.theme_dark);
        }
        assert_eq!(at(&app), 0, "the list does not wrap");
        assert_eq!(app.theme.bg, crate::theme::Theme::named(&app.cfg.theme_dark).bg);
        assert_eq!(Config::load().unwrap().theme_dark, app.cfg.theme_dark);
        // An arrow on the spinner row applies the next spinner at once, stopping at the ends.
        let at = crate::config::SPINNERS.iter().position(|(n, _)| *n == crate::config::spinner_name(&app.cfg.ui.spinner)).unwrap();
        app.step_spinner(1);
        let want: Vec<String> = crate::config::SPINNERS[(at + 1).min(crate::config::SPINNERS.len() - 1)].1.iter().map(|f| (*f).into()).collect();
        assert_eq!(app.cfg.ui.spinner, want);
        assert_eq!(Config::load().unwrap().ui.spinner, want);
        let saved_spinner = app.cfg.ui.spinner.clone();
        // SAFETY: the spinner save job completed before changing this test's isolated path.
        unsafe { std::env::set_var(concat!(env!("APP_ENV"), "_CONFIG"), &dir) };
        app.open_spinners();
        app.on_key(super::super::KeyEvent::new(
            super::super::KeyCode::End,
            super::super::KeyModifiers::NONE,
        ));
        app.on_key(super::super::KeyEvent::new(
            super::super::KeyCode::Enter,
            super::super::KeyModifiers::NONE,
        ));
        app.on_bg(bg_rx.blocking_recv().unwrap());
        assert_eq!(
            app.cfg.ui.spinner, saved_spinner,
            "a failed save keeps the applied choice"
        );
        assert!(matches!(&app.mode, super::super::Mode::Spinners(v) if !v.saving));
        // SAFETY: the failed save job completed before restoring the isolated test file.
        unsafe { std::env::set_var(concat!(env!("APP_ENV"), "_CONFIG"), &file) };
        app.on_key(super::super::KeyEvent::new(
            super::super::KeyCode::Enter,
            super::super::KeyModifiers::NONE,
        ));
        app.on_bg(bg_rx.blocking_recv().unwrap());
        assert_eq!(
            app.cfg.ui.spinner,
            crate::config::BARS_FRAMES,
            "the picked style survives a failed save and applies on retry"
        );
        let legacy_frames = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];
        write(
            "ui.spinner",
            legacy_frames
                .into_iter()
                .collect::<toml_edit::Array>()
                .into(),
        )
        .unwrap();
        assert_eq!(
            Config::load().unwrap().ui.spinner,
            legacy_frames,
            "custom frames must not be silently migrated"
        );
        unsafe { std::env::remove_var(concat!(env!("APP_ENV"), "_CONFIG")) };
        assert!(
            out.contains("# my notes") && out.contains("# my ui notes"),
            "{out}"
        );
        assert!(out.contains("which_key_delay_ms = 500"), "{out}");
        assert!(
            out.contains("[worktree]") && out.contains("command = \"claude\""),
            "{out}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
