use anyhow::Result;
use std::path::{Path, PathBuf};

/// Resolve the installed app if an update temporarily moved the running executable aside.
pub fn installed_executable() -> Result<PathBuf> {
    Ok(installed_path(&std::env::current_exe()?))
}

/// The service program: the daemon, its pane host and the command-line tools agents run all
/// come from it. The terminal UI is a program of its own beside it (`<command>-tui`), so a start,
/// a hook or a remote update from the terminal UI names the service, never the UI.
pub fn service_executable() -> Result<PathBuf> {
    Ok(service_path(&installed_executable()?))
}

/// `exe` itself, or the service beside it when `exe` is the terminal UI.
pub fn service_path(exe: &Path) -> PathBuf {
    let stem = exe.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
    if stem == concat!(env!("APP_COMMAND"), "-tui") {
        exe.with_file_name(format!("{}{}", env!("APP_COMMAND"), std::env::consts::EXE_SUFFIX))
    } else {
        exe.to_path_buf()
    }
}

/// Updates may have moved the running image aside while replacing this path.
pub fn installed_path(exe: &Path) -> PathBuf {
    let name = exe.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if name.starts_with(concat!(env!("APP_COMMAND"), ".old")) && name.ends_with(".exe") {
        exe.with_file_name(concat!(env!("APP_COMMAND"), ".exe"))
    } else if let Some(path) = exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        PathBuf::from(path)
    } else {
        exe.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use super::{installed_path, service_path};
    use std::path::Path;

    #[test]
    fn the_terminal_ui_names_the_service_beside_it() {
        let folder = Path::new("bin");
        let tui = folder.join(format!(
            "{}-tui{}",
            env!("APP_COMMAND"),
            std::env::consts::EXE_SUFFIX
        ));
        let service = folder.join(format!(
            "{}{}",
            env!("APP_COMMAND"),
            std::env::consts::EXE_SUFFIX
        ));
        assert_eq!(service_path(&tui), service);
        assert_eq!(service_path(&service), service);
        let test_binary = folder.join("some_test-0123");
        assert_eq!(service_path(&test_binary), test_binary);
    }

    #[test]
    fn finds_the_replacement_when_the_running_exe_was_moved() {
        assert_eq!(
            installed_path(Path::new(concat!(env!("APP_COMMAND"), ".old.exe"))),
            Path::new(concat!(env!("APP_COMMAND"), ".exe"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn removes_the_deleted_suffix_from_a_running_exe() {
        assert_eq!(
            installed_path(Path::new("/opt/maiker (deleted)")),
            Path::new("/opt/maiker")
        );
    }
}
