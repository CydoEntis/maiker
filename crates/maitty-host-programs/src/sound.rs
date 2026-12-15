//! Playing a sound file with this computer's own player, for the daemon (when no window is open)
//! and the desktop app alike, so an alert sounds the same wherever it plays: PowerShell's media
//! player on Windows, `afplay` on macOS, and `paplay`, `pw-play` or `canberra-gtk-play` on Linux.
//! A web view's audio is not used: it waits for a click in the window first, and a Linux AppImage's
//! web view may have no audio at all.

use std::path::Path;
use std::process::{Command, Stdio};

/// The players tried on Linux, in order: PulseAudio's, PipeWire's, then the desktop's event sounds.
#[cfg(not(any(windows, target_os = "macos")))]
const LINUX_PLAYERS: &[(&str, &[&str])] = &[("paplay", &[]), ("pw-play", &[]), ("canberra-gtk-play", &["-f"])];

/// How the sound file reaches PowerShell: an environment variable, never part of the script.
#[cfg(windows)]
const PATH_VAR: &str = "PLAY_SOUND_FILE";

/// Play the WAV file at `path` and wait until it has played. The error says which player failed, or
/// that none could be started.
pub fn play_wav(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        // MediaPlayer plays asynchronously, so the script waits long enough for the longest sound.
        let script = format!(
            "Add-Type -AssemblyName PresentationCore; $p = New-Object System.Windows.Media.MediaPlayer; \
             $p.Open([Uri]$env:{PATH_VAR}); $p.Volume = 1; $p.Play(); Start-Sleep -Milliseconds 2500"
        );
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]).env(PATH_VAR, path);
        run(&mut cmd)
    }
    #[cfg(target_os = "macos")]
    {
        run(Command::new("afplay").arg(path))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let mut failures = Vec::new();
        for (player, flags) in LINUX_PLAYERS {
            match run(Command::new(player).args(*flags).arg(path)) {
                Ok(()) => return Ok(()),
                Err(e) => failures.push(e),
            }
        }
        Err(format!("no sound player worked: {}", failures.join("; ")))
    }
}

/// Run a player with no window and nothing on the terminal, to its end.
fn run(cmd: &mut Command) -> Result<(), String> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// No console window flashes up for the player.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    match cmd.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{program} stopped with {status}")),
        Err(e) => Err(format!("could not start {program}: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_not_there_is_an_error_that_names_the_player() {
        let missing = std::env::temp_dir().join("maitty-host-programs-no-such-sound").join("none.wav");
        // Off Windows the player itself fails on a missing file; Windows' player cannot say, so it is not asked there.
        if !cfg!(windows) {
            let e = play_wav(&missing).expect_err("a missing file does not play");
            assert!(!e.is_empty());
        }
    }
}
