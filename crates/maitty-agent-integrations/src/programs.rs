//! Where Claude Code's and Codex's own command lines are on this computer, for asking about and
//! ending their sign-in (`account`).

use anyhow::{Result, bail};
use std::ffi::OsStr;
use std::path::PathBuf;

/// The folders a program of this computer is searched in: PATH as the system has it now, then where
/// installers put programs.
fn search_path() -> Result<std::ffi::OsString> {
    let path = maitty_host_programs::path_now();
    maitty_host_programs::with_installers(path.as_deref()).ok_or_else(|| anyhow::anyhow!("PATH is not set"))
}

pub(crate) fn claude_executable() -> Result<PathBuf> {
    #[cfg(windows)]
    {
        windows_claude_from(&search_path()?)
            .ok_or_else(|| anyhow::anyhow!("Claude Code is not installed: no claude.exe or claude.cmd on PATH"))
    }
    #[cfg(not(windows))]
    {
        executable_from_path("claude", &search_path()?)
    }
}

/// Where Claude Code is on Windows. Its native installer leaves a `claude.exe`, an npm install only
/// a `claude.cmd`; either runs it.
#[cfg(any(windows, test))]
fn windows_claude_from(path: &OsStr) -> Option<PathBuf> {
    match maitty_host_programs::find(&["claude.exe"], path) {
        Some(file) => Some(file.canonicalize().unwrap_or(file)),
        // A batch file runs through cmd, which cannot start one by a `\\?\` path, so it is not canonicalized.
        None => maitty_host_programs::find(&["claude.cmd"], path),
    }
}

pub(crate) fn codex_executable() -> Result<PathBuf> {
    #[cfg(windows)]
    {
        let path = search_path()?;
        executable_from_path("codex", &path).or_else(|error| {
            maitty_host_programs::npm_codex(&path)
                .and_then(|executable| executable.canonicalize().ok())
                .ok_or_else(|| error.context("Codex executable not found on PATH or in common Windows npm locations"))
        })
    }
    #[cfg(not(windows))]
    {
        executable_from_path("codex", &search_path()?)
    }
}

fn executable_from_path(tool: &str, path: &OsStr) -> Result<PathBuf> {
    let extensions: &[&str] = if cfg!(windows) { &["exe"] } else { &[""] };
    for directory in std::env::split_paths(path) {
        for extension in extensions {
            let name = if extension.is_empty() { tool.to_string() } else { format!("{tool}.{extension}") };
            let candidate = directory.join(name);
            if !maitty_host_programs::is_program(&candidate) {
                continue;
            }
            #[cfg(unix)]
            {
                let file_name = candidate
                    .file_name()
                    .ok_or_else(|| anyhow::anyhow!("Executable path has no file name"))?;
                let parent = candidate
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or(std::path::Path::new("."));
                return Ok(std::fs::canonicalize(parent)?.join(file_name));
            }
            #[cfg(windows)]
            return candidate.canonicalize().map_err(Into::into);
        }
    }
    bail!("{tool} is not installed as a native executable on PATH")
}

#[cfg(all(test, unix))]
mod executable_lookup_tests {
    use super::executable_from_path;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn preserves_a_mise_shim_name_when_resolving_codex() {
        let directory = maitty_test_support::TempFolder::new("mise-shim");
        let mise = directory.join("mise");
        std::fs::write(&mise, "#!/bin/sh\nprintf '%s\\n' \"$0\" \"$1\"\n").unwrap();
        std::fs::set_permissions(&mise, std::fs::Permissions::from_mode(0o755)).unwrap();
        let codex = directory.join("codex");
        symlink(&mise, &codex).unwrap();
        let path = std::env::join_paths([directory.path()]).unwrap();

        let executable = executable_from_path("codex", &path).unwrap();
        let output = std::process::Command::new(&executable).arg("app-server").output().unwrap();
        let expected = format!("{}\napp-server\n", std::path::absolute(&codex).unwrap().display());

        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    }
}

#[cfg(test)]
mod windows_claude_tests {
    use super::windows_claude_from;

    #[test]
    fn claude_is_found_on_path_then_in_its_installers_folder_then_as_an_npm_batch_file() {
        let root = maitty_test_support::TempFolder::new("claude-lookup");
        let (on_path, installed) = (root.join("bin"), root.join("home").join(".local").join("bin"));
        std::fs::create_dir_all(&on_path).unwrap();
        std::fs::create_dir_all(&installed).unwrap();
        let path = std::env::join_paths([&on_path, &installed]).unwrap();

        assert_eq!(windows_claude_from(&path), None);
        std::fs::write(on_path.join("claude.cmd"), b"").unwrap();
        assert_eq!(windows_claude_from(&path), Some(on_path.join("claude.cmd")));
        std::fs::write(installed.join("claude.exe"), b"").unwrap();
        assert_eq!(windows_claude_from(&path), installed.join("claude.exe").canonicalize().ok());
        std::fs::write(on_path.join("claude.exe"), b"").unwrap();
        assert_eq!(windows_claude_from(&path), on_path.join("claude.exe").canonicalize().ok());
    }
}
