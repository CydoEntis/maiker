//! Where programs are on this computer, for the daemon and the desktop app alike: the PATH as the
//! system has it now, the folders installers use, and what counts as a program that can be started.

#[cfg(windows)]
pub mod ordinary;
pub mod sound;
#[cfg(any(windows, test))]
mod start_parts;
#[cfg(windows)]
pub mod user_path;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// This process's PATH, then what the system's own PATH has and it lacks. Windows changes the
/// system's when something is installed, and a running program keeps the one it started with.
pub fn path_now() -> Option<OsString> {
    with_system(std::env::var_os("PATH"), &system_path())
}

/// `current` with the entries of `system` it lacks after it.
fn with_system(current: Option<OsString>, system: &[OsString]) -> Option<OsString> {
    if system.is_empty() {
        return current;
    }
    let more = system.iter().flat_map(std::env::split_paths);
    joined(current.as_deref(), more).or(current)
}

/// `path`, then each of `more` it does not list. None when nothing is left, or an entry cannot be
/// put in a PATH.
fn joined(path: Option<&OsStr>, more: impl Iterator<Item = PathBuf>) -> Option<OsString> {
    let mut entries: Vec<PathBuf> = Vec::new();
    for entry in path.into_iter().flat_map(std::env::split_paths).chain(more) {
        if !entry.as_os_str().is_empty() && !entries.iter().any(|known| same_folder(known, &entry)) {
            entries.push(entry);
        }
    }
    if entries.is_empty() {
        return None;
    }
    std::env::join_paths(entries).ok()
}

fn same_folder(one: &Path, other: &Path) -> bool {
    if cfg!(windows) { one.as_os_str().eq_ignore_ascii_case(other.as_os_str()) } else { one == other }
}

/// `path` followed by the folders installers use: a program installed a moment ago is found though
/// no PATH lists its folder yet.
pub fn with_installers(path: Option<&OsStr>) -> Option<OsString> {
    joined(path, installer_dirs().into_iter())
}

/// The folders agents' own installers, npm and Homebrew put programs in.
pub fn installer_dirs() -> Vec<PathBuf> {
    let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
    let windows = cfg!(windows).then(|| WindowsDirs {
        app_data: std::env::var_os("APPDATA").map(PathBuf::from),
        local_app_data: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
    });
    installer_dirs_of(home.as_deref(), windows)
}

struct WindowsDirs {
    app_data: Option<PathBuf>,
    local_app_data: Option<PathBuf>,
}

fn installer_dirs_of(home: Option<&Path>, windows: Option<WindowsDirs>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = home {
        dirs.extend([".local/bin", ".opencode/bin", ".claude/local", ".bun/bin"].map(|under| home.join(under)));
    }
    match windows {
        Some(windows) => {
            dirs.extend(windows.app_data.map(|data| data.join("npm")));
            // Codex's own Windows installer.
            dirs.extend(windows.local_app_data.map(|data| data.join("Programs").join("OpenAI").join("Codex").join("bin")));
        }
        None => dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from)),
    }
    dirs
}

/// Whether `file` is a program that can be started by its path. A Windows Store alias is a file that
/// cannot: it has the name of a program, opens the Store's app, and resolves to nothing.
pub fn is_program(file: &Path) -> bool {
    file.is_file() && !(cfg!(windows) && (is_store_alias(file) || file.canonicalize().is_err()))
}

/// Whether `file` is in the folder the Windows Store keeps its aliases in.
fn is_store_alias(file: &Path) -> bool {
    let folder = file.parent().unwrap_or(Path::new("")).to_string_lossy().replace('/', "\\").to_lowercase();
    folder.trim_end_matches('\\').ends_with("\\microsoft\\windowsapps")
}

/// The first of `names` in the folders of `path` that is a program. A name is looked for in every
/// folder before the next name is.
pub fn find(names: &[&str], path: &OsStr) -> Option<PathBuf> {
    names.iter().find_map(|name| {
        std::env::split_paths(path)
            .filter(|folder| !folder.as_os_str().is_empty())
            .map(|folder| folder.join(name))
            .find(|file| is_program(file))
    })
}

/// The `codex.exe` npm put under a package in or above one of the folders of `path`: npm, pnpm and
/// Volta put only a `codex.cmd` on PATH, and the app server is started as a program.
pub fn npm_codex(path: &OsStr) -> Option<PathBuf> {
    const PACKAGES: [(&str, &str); 2] =
        [("codex-win32-x64", "x86_64-pc-windows-msvc"), ("codex-win32-arm64", "aarch64-pc-windows-msvc")];
    // This computer's own kind first: an ARM computer can run the other one too.
    let own = usize::from(cfg!(target_arch = "aarch64"));
    let folders: Vec<PathBuf> = std::env::split_paths(path).chain(node_dirs()).collect();
    [own, 1 - own].iter().find_map(|kind| {
        let (package, triple) = PACKAGES[*kind];
        let layouts = [
            format!("node_modules/@openai/codex/node_modules/@openai/{package}"),
            format!("node_modules/@openai/{package}"),
            "node_modules/@openai/codex".to_owned(),
        ];
        folders.iter().flat_map(|folder| folder.ancestors()).find_map(|folder| {
            layouts
                .iter()
                .map(|layout| folder.join(layout).join("vendor").join(triple).join("bin").join("codex.exe"))
                .find(|file| file.is_file())
        })
    })
}

/// Where Node.js itself is when no PATH lists it.
fn node_dirs() -> impl Iterator<Item = PathBuf> {
    let under = |name: &str, folder: &str| std::env::var_os(name).map(|dir| PathBuf::from(dir).join(folder));
    [std::env::var_os("NVM_SYMLINK").map(PathBuf::from), under("ProgramFiles", "nodejs")].into_iter().flatten()
}

/// The system's PATH and the user's, as Windows keeps them now, with their variables filled in.
#[cfg(windows)]
fn system_path() -> Vec<OsString> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    [
        registry_path(HKEY_LOCAL_MACHINE, "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment"),
        registry_path(HKEY_CURRENT_USER, "Environment"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(not(windows))]
fn system_path() -> Vec<OsString> {
    Vec::new()
}

#[cfg(windows)]
fn registry_path(root: windows_sys::Win32::System::Registry::HKEY, key: &str) -> Option<OsString> {
    // A value with `%VARIABLES%` is read as plain text, filled in.
    user_path::value(root, key, windows_sys::Win32::System::Registry::RRF_RT_REG_SZ).ok().filter(|path| !path.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join(folders: &[&Path]) -> OsString {
        std::env::join_paths(folders).unwrap()
    }

    fn file(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }

    #[test]
    fn what_the_system_lists_since_the_start_is_found_after_what_this_process_has() {
        let (one, two, three) = (Path::new("/one"), Path::new("/two"), Path::new("/three"));
        let now = with_system(Some(join(&[one, two])), &[join(&[two, three]), join(&[one])]).unwrap();
        assert_eq!(now, join(&[one, two, three]));
        assert_eq!(with_system(Some(join(&[one])), &[]), Some(join(&[one])), "nothing more is known");
        assert_eq!(with_system(None, &[join(&[one])]), Some(join(&[one])));
    }

    #[test]
    fn a_name_is_looked_for_everywhere_before_the_next_one() {
        let dir = maitty_test_support::TempFolder::new("host-programs");
        let (first, second) = (dir.path().join("a"), dir.path().join("b"));
        file(&first.join("claude.cmd"));
        file(&second.join("claude.exe"));
        let path = join(&[&first, &second]);
        assert_eq!(find(&["claude.exe", "claude.cmd"], &path), Some(second.join("claude.exe")));
        assert_eq!(find(&["claude.cmd"], &path), Some(first.join("claude.cmd")));
        assert_eq!(find(&["codex.exe"], &path), None);
    }

    #[test]
    fn a_store_alias_is_told_by_its_folder() {
        for alias in [r"C:\Users\José\AppData\Local\Microsoft\WindowsApps\Claude.exe", "C:/Users/x/AppData/Local/Microsoft/WindowsApps/codex.exe"] {
            // `\` is no separator off Windows, so the folder is cut by hand.
            let folder = alias.rsplit_once(['\\', '/']).unwrap().0;
            assert!(is_store_alias(&Path::new(folder).join("x.exe")), "{alias}");
        }
        assert!(!is_store_alias(Path::new("C:/Users/x/.local/bin/claude.exe")));
    }

    #[test]
    fn the_installers_folders_are_searched_after_the_path() {
        let home = Path::new("/home/x");
        let unix = installer_dirs_of(Some(home), None);
        assert!(unix.contains(&home.join(".local/bin")) && unix.contains(&PathBuf::from("/opt/homebrew/bin")));
        let windows = WindowsDirs { app_data: Some("/roaming".into()), local_app_data: Some("/local".into()) };
        let dirs = installer_dirs_of(Some(home), Some(windows));
        assert!(dirs.contains(&Path::new("/roaming").join("npm")));
        assert!(dirs.contains(&Path::new("/local").join("Programs").join("OpenAI").join("Codex").join("bin")));
    }

    #[test]
    fn npm_codex_is_found_for_either_kind_of_computer_and_under_every_layout() {
        for (layout, triple) in [
            ("node_modules/@openai/codex/node_modules/@openai/codex-win32-x64", "x86_64-pc-windows-msvc"),
            ("node_modules/@openai/codex-win32-arm64", "aarch64-pc-windows-msvc"),
            ("node_modules/@openai/codex", "x86_64-pc-windows-msvc"),
        ] {
            let dir = maitty_test_support::TempFolder::new("host-programs");
            let program = dir.path().join(layout).join("vendor").join(triple).join("bin").join("codex.exe");
            file(&program);
            let bin = dir.path().join("bin");
            assert_eq!(npm_codex(&join(&[&bin])), Some(program), "{layout}");
        }
    }
}
