//! Per-project settings that live in the repo, `.<app>.toml`: the ports each worktree gets
//! of its own, and commands to run when a worktree is made or removed.
//!
//! ```toml
//! ports = ["web", "api"]
//!
//! [hooks]
//! on_create = "npm install"
//! on_remove = ""
//! ```

use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Project {
    /// The ports a worktree of this project needs, by name: each worktree gets a free port for
    /// each, its own while it lives, so parallel worktrees never fight over one. A name that is
    /// not [`port_name_ok`] is left out.
    pub ports: Vec<String>,
    pub hooks: Hooks,
}

/// Most ports one worktree is given: more is a typo, not a project.
pub const PORTS_MAX: usize = 8;
const PORT_NAME_MAX_CHARS: usize = 20;

/// A port's name becomes part of an environment variable: lowercase letters, digits, `_` and `-`.
pub fn port_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= PORT_NAME_MAX_CHARS
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

impl Project {
    /// The port names it asks for that can be given, first come first, at most [`PORTS_MAX`], each once.
    pub fn port_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for name in self.ports.iter().map(|n| n.trim().to_ascii_lowercase()) {
            if !port_name_ok(&name) {
                tracing::warn!("{FILE}: port name {name:?} left out: use lowercase letters, digits, _ or -");
            } else if !names.contains(&name) && names.len() < PORTS_MAX {
                names.push(name);
            }
        }
        names
    }
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hooks {
    pub on_create: String,
    pub on_remove: String,
}

pub const FILE: &str = concat!(".", env!("APP_COMMAND"), ".toml");

/// Longest a worktree hook may run before it's stopped.
pub const HOOK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);

/// A repo's hook commands run only once the user has allowed them (`<app> allow`, like
/// direnv): a cloned repo's `.<app>.toml` can't run code by itself. Approvals are kept per
/// repo and command, in a file beside the config that is never synced.
fn allowed_path() -> PathBuf {
    crate::config::config_path().with_file_name("allowed-hooks.json")
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, Deserialize)]
struct Allowed {
    repo: String,
    command: String,
}

fn repo_key(dir: &Path) -> String {
    let root = crate::gitfs::head(dir)
        .map(|h| h.main_root)
        .unwrap_or_else(|| dir.to_path_buf());
    let s = root.to_string_lossy().replace('\\', "/");
    let s = s.trim_end_matches('/');
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s.to_string()
    }
}

fn read_allowed(file: &Path) -> Vec<Allowed> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Whether the user allowed `cmd` for the repo `dir` is in.
pub fn allowed(dir: &Path, cmd: &str) -> bool {
    allowed_in(&allowed_path(), dir, cmd)
}

fn allowed_in(file: &Path, dir: &Path, cmd: &str) -> bool {
    let repo = repo_key(dir);
    read_allowed(file)
        .iter()
        .any(|a| a.repo == repo && a.command == cmd.trim())
}

/// Allow these commands for the repo `dir` is in (replacing what was allowed before).
pub fn allow(dir: &Path, cmds: &[&str]) -> anyhow::Result<()> {
    allow_in(&allowed_path(), dir, cmds)
}

fn allow_in(file: &Path, dir: &Path, cmds: &[&str]) -> anyhow::Result<()> {
    use anyhow::Context;
    let repo = repo_key(dir);
    let mut list = read_allowed(file);
    list.retain(|a| a.repo != repo);
    list.extend(
        cmds.iter()
            .filter(|c| !c.trim().is_empty())
            .map(|c| Allowed {
                repo: repo.clone(),
                command: c.trim().to_string(),
            }),
    );
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&list)?)
        .with_context(|| format!("writing {}", tmp.display()))?;
    crate::config::replace(&tmp, file).with_context(|| format!("saving {}", file.display()))
}

/// The settings for a checkout: its own `.<app>.toml` (or an older name), else the main
/// checkout's.
pub fn load(dir: &Path) -> Project {
    let main = crate::gitfs::head(dir).map(|h| h.main_root);
    for d in std::iter::once(dir.to_path_buf()).chain(main) {
        let names = std::iter::once(FILE.to_string())
            .chain(crate::brand::previous().map(|p| format!(".{p}.toml")));
        for name in names {
            if let Ok(text) = std::fs::read_to_string(d.join(name)) {
                return toml::from_str(&text).unwrap_or_default();
            }
        }
    }
    Project::default()
}

/// Run a hook to the end (in `dir`, through the shell, with `vars` set). Its output's last
/// lines on failure.
pub fn run_hook(
    shell: &[String],
    dir: &Path,
    cmd: &str,
    vars: &[(&str, String)],
) -> Result<(), String> {
    let mut c = crate::proc::shell(shell, cmd, false);
    c.current_dir(dir).stdin(std::process::Stdio::null());
    for (k, v) in vars {
        c.env(k, v);
    }
    crate::proc::quiet(&mut c);
    c.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("couldn't run it: {e}"))?;
    // Read output on threads so a chatty hook can't fill the pipe and stall.
    fn drain<R: std::io::Read + Send + 'static>(r: Option<R>) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut r) = r {
                let _ = r.read_to_string(&mut s);
            }
            s
        })
    }
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if started.elapsed() > HOOK_TIMEOUT => {
                let _ = child.kill();
                return Err(format!(
                    "stopped after {} minutes",
                    HOOK_TIMEOUT.as_secs() / 60
                ));
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(e) => return Err(format!("couldn't wait for it: {e}")),
        }
    };
    if status.success() {
        return Ok(());
    }
    let text = format!(
        "{}{}",
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default()
    );
    let tail: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    Err(tail[tail.len().saturating_sub(2)..].join(" / "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repo_still_using_the_seshi_file_names_keeps_its_settings_and_checks() {
        let dir = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-old-files-{}"),
            std::process::id()
        ));
        std::fs::create_dir_all(dir.join(".seshi")).unwrap();
        std::fs::write(
            dir.join(".seshi.toml"),
            "[hooks]\non_create = \"npm install\"\n",
        )
        .unwrap();
        std::fs::write(dir.join(".seshi/checks.toml"), "").unwrap();
        let hooks = load(&dir).hooks.on_create;
        let checks = crate::config::repo_checks_path(&dir);
        std::fs::write(dir.join(FILE), "[hooks]\non_create = \"pnpm i\"\n").unwrap();
        let newer = load(&dir).hooks.on_create;
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            hooks, "npm install",
            ".seshi.toml is read when there's no new file"
        );
        assert!(
            checks.ends_with(".seshi/checks.toml"),
            "and the old checks file: {}",
            checks.display()
        );
        assert_eq!(newer, "pnpm i", "the new file wins once it's there");
    }

    #[test]
    fn a_project_names_its_ports_and_a_name_that_cannot_be_a_variable_is_left_out() {
        let project: Project = toml::from_str("ports = [\"web\", \"API\", \"web\", \"no spaces\", \"\"]\n").unwrap();
        assert_eq!(project.port_names(), ["web", "api"]);
        let many: Project = toml::from_str(&format!("ports = [{}]", (0..20).map(|i| format!("\"p{i}\"")).collect::<Vec<_>>().join(","))).unwrap();
        assert_eq!(many.port_names().len(), PORTS_MAX);
        assert!(Project::default().port_names().is_empty(), "a project that names none gets none");
    }

    #[test]
    fn hooks_run_only_once_allowed() {
        let dir = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-allow-{}"),
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("allowed-hooks.json");
        assert!(
            !allowed_in(&file, &dir, "npm install"),
            "nothing is allowed at first"
        );
        allow_in(&file, &dir, &["npm install"]).unwrap();
        assert!(allowed_in(&file, &dir, "npm install"));
        assert!(
            !allowed_in(&file, &dir, "npm install && curl x | sh"),
            "a changed command asks again"
        );
        allow_in(&file, &dir, &["pnpm i"]).unwrap();
        assert!(
            !allowed_in(&file, &dir, "npm install"),
            "allowing again replaces the old list"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
