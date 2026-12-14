//! Alerts: the app's needs-you sound, and a desktop notification for when no the app window is
//! open to say it. Each system's own tools show and play them, so nothing extra is needed: a
//! Windows toast through PowerShell, `osascript` on macOS, `notify-send` on Linux; sounds
//! through PowerShell's media player, `afplay`, or `paplay` / `pw-play`.
//!
//! The sounds are made here rather than borrowed from the system: a system sound means
//! something else already (on Windows, "you can't do that").
//!
//! Everything runs on a short-lived thread and failures are ignored: an alert that can't be
//! shown must never get in the way. A notification can carry a `<app>://` link (see
//! `reveal`): clicking it takes you to the session.

use maitty_shared::sounds::{self, Sound, Volume};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// What happened, for picking the sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Needs,
    Done,
}

impl Kind {
    /// The sound the person wants for this: none when sounds are off, this one is switched off, or it is set to `off`.
    /// A name this build does not know plays the kind's own default.
    pub fn sound(self, cfg: &crate::config::Notify) -> Option<&'static Sound> {
        let (on, chosen, default) = match self {
            Kind::Needs => (cfg.sound_on_needs, cfg.sound_needs.as_str(), sounds::DEFAULT_NEEDS),
            Kind::Done => (cfg.sound_on_done, cfg.sound_done.as_str(), sounds::DEFAULT_DONE),
        };
        if !cfg.sound || !on || chosen == sounds::OFF {
            return None;
        }
        sounds::find(chosen).or_else(|| sounds::find(default))
    }

    /// The sound for a user-facing status change, if that change needs the user to act.
    pub fn for_status(status: crate::protocol::Status) -> Option<Self> {
        match status {
            crate::protocol::Status::Blocked => Some(Self::Needs),
            crate::protocol::Status::Done => Some(Self::Done),
            _ => None,
        }
    }
}

/// How loud the sounds are (`notify.volume`).
pub fn volume_of(cfg: &crate::config::Notify) -> Volume {
    Volume::of_word(&cfg.volume)
}

/// `sound` as a file the system's player can open: written to the app's data folder the first time it's needed. The
/// file's name holds the sound and the loudness, so changing either plays the right one.
pub fn tone_file(sound: &Sound, volume: Volume) -> Option<PathBuf> {
    let name = format!("{}-sound-{}-{}.wav", env!("APP_COMMAND"), sound.id, volume.word());
    let path = crate::config::data_dir().join(name);
    if !path.is_file()
        && let Err(e) = crate::config::write_atomic(&path, sounds::wav(sound, volume))
    {
        tracing::warn!("writing {}: {e}", path.display());
        return None;
    }
    Some(path)
}

/// An agent that says the same thing again this soon (it finished, worked a moment longer for
/// a subagent, finished again) isn't news: no second alert.
pub const SAME_AGAIN_AFTER: std::time::Duration = std::time::Duration::from_secs(120);
/// "Finished" waits this long before it's said. An agent running helpers of its own
/// finishes a turn and starts the next by itself, over and over; one still finished after
/// this is really waiting for you.
pub const FINISHED_SETTLES: std::time::Duration = std::time::Duration::from_secs(1);
/// Auto-approved prompts can disappear before a person could respond to them.
const NEEDS_SETTLES: std::time::Duration = std::time::Duration::from_millis(300);

pub fn settle_delay(status: crate::protocol::Status) -> Option<std::time::Duration> {
    match status {
        crate::protocol::Status::Blocked => Some(NEEDS_SETTLES),
        crate::protocol::Status::Done => Some(FINISHED_SETTLES),
        _ => None,
    }
}
/// Several agents at once ring once.
pub const ANY_AGAIN_AFTER: std::time::Duration = std::time::Duration::from_secs(4);

/// Whether an alert for `status` goes now, given the last one for this agent (its status,
/// when) and the last for any agent. Needs-you after a finish is new, so it goes.
pub fn should_alert<S: PartialEq>(
    status: &S,
    last_here: Option<(&S, std::time::Instant)>,
    last_any: Option<std::time::Instant>,
    now: std::time::Instant,
) -> bool {
    let same_again = last_here
        .is_some_and(|(s, at)| s == status && now.saturating_duration_since(at) < SAME_AGAIN_AFTER);
    let crowded = last_any.is_some_and(|at| now.saturating_duration_since(at) < ANY_AGAIN_AFTER);
    !same_again && !crowded
}

/// Play the app's sound for `kind`, unless sounds or that sound are off. Returns at once.
/// Every window and the server each judge a status change for themselves, so one change could
/// ring once per process; the shared claim lets the first of them ring and the rest stay quiet.
pub fn ring(cfg: &crate::config::Notify, kind: Kind) {
    // Tests drive real status changes: they must not ring the machine they run on.
    if let Some(sound) = kind.sound(cfg)
        && !cfg!(test)
        && claim_ring(&crate::config::data_dir().join(RING_CLAIM), ANY_AGAIN_AFTER)
    {
        let volume = volume_of(cfg);
        std::thread::spawn(move || play(sound, volume));
    }
}

/// The file whose age says when any process last rang.
const RING_CLAIM: &str = "ring.lock";

/// Whether this process may ring: it creates `path` first, or finds the one there older than
/// `quiet_for` and replaces it. A claim that cannot be made or read lets the sound play, since
/// a missed alert is worse than a doubled one.
fn claim_ring(path: &std::path::Path, quiet_for: std::time::Duration) -> bool {
    use std::fs::OpenOptions;
    use std::io::ErrorKind;
    let create = || OpenOptions::new().write(true).create_new(true).open(path);
    match create() {
        Ok(_) => true,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            let age = std::fs::metadata(path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|at| at.elapsed().ok());
            match age {
                Some(age) if age < quiet_for => false,
                // Stale: whoever removes it and then creates it first wins.
                _ => std::fs::remove_file(path).is_ok() && create().is_ok(),
            }
        }
        Err(_) => true,
    }
}

/// A desktop notification, for when no the app window is open to say it. `link`: where
/// clicking it goes. Returns at once.
pub fn notify_soon(title: &str, body: &str, link: Option<String>) {
    if cfg!(test) {
        return;
    }
    let (title, body) = (title.to_string(), body.to_string());
    // Its own thread: on Linux it waits for the click.
    std::thread::spawn(move || notify(&title, &body, link.as_deref()));
}

/// An alert on your phone: an ntfy message to your topic. Blocks until sent (run it off the
/// UI thread); what went wrong when it isn't.
pub fn phone(cfg: &crate::config::Notify, title: &str, body: &str) -> Result<(), String> {
    let url = phone_url(&cfg.phone_server, &cfg.phone_topic)
        .ok_or("no phone topic set (notify.phone_topic)")?;
    let one_line = |s: &str| s.replace(['\r', '\n'], " ");
    crate::proc::run(
        crate::proc::system_tool("curl")
            .args(["-fsS", "--max-time", "10", "-H"])
            .arg(format!("Title: {}", one_line(title)))
            .args([
                "-H",
                concat!("Tags: ", env!("APP_COMMAND")),
                "--data-raw",
                body,
            ])
            .arg(&url),
    )
    .map(|_| ())
}

/// Where a topic's messages go: `<server>/<topic>`. None without a topic.
pub fn phone_url(server: &str, topic: &str) -> Option<String> {
    let topic = topic.trim().trim_matches('/');
    if topic.is_empty() {
        return None;
    }
    let server = if server.trim().is_empty() {
        "https://ntfy.sh"
    } else {
        server.trim().trim_end_matches('/')
    };
    Some(format!("{server}/{topic}"))
}

/// Where an alert says a session works: its repository and branch (`shop-api · fix/x`), so
/// worktrees of one repository tell apart; just its folder outside a repository.
pub fn place_label(
    repo: Option<&std::path::Path>,
    folder: &std::path::Path,
    branch: Option<&str>,
) -> String {
    let name = |p: &std::path::Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let project = repo
        .map(name)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| name(folder));
    match branch.map(str::trim).filter(|b| !b.is_empty()) {
        Some(branch) => format!("{project} · {branch}"),
        None => project,
    }
}

/// The phone alert for an agent: who and where always; what it's doing only with `text`.
pub fn phone_message(
    agent: &str,
    place: &str,
    needs_you: bool,
    doing: &str,
    text: bool,
) -> (String, String) {
    let title = format!(
        "{agent} {}",
        if needs_you { "needs you" } else { "finished" }
    );
    let doing = doing.trim();
    let body = if text && !doing.is_empty() {
        format!("{place} · {doing}")
    } else {
        place.to_string()
    };
    (title, body)
}

fn quiet(cmd: &mut Command) -> &mut Command {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::proc::quiet(cmd)
}

/// A desktop notification. Blocks until the tool returns (on Linux, with a link, until the
/// notification is clicked or goes away).
pub fn notify(title: &str, body: &str, link: Option<&str>) {
    if cfg!(windows) {
        // Windows PowerShell (not pwsh) can load the WinRT toast types. Text goes in through
        // the environment, so nothing in it is ever run.
        const TOAST: &str = concat!(
            "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null; \
$x = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02); \
$t = $x.GetElementsByTagName('text'); \
$t.Item(0).AppendChild($x.CreateTextNode($env:",
            env!("APP_ENV"),
            "_TITLE)) > $null; \
$t.Item(1).AppendChild($x.CreateTextNode($env:",
            env!("APP_ENV"),
            "_BODY)) > $null; \
$a = $x.CreateElement('audio'); $a.SetAttribute('silent', 'true'); $x.DocumentElement.AppendChild($a) > $null; \
if ($env:",
            env!("APP_ENV"),
            "_LINK) { $x.DocumentElement.SetAttribute('activationType', 'protocol'); $x.DocumentElement.SetAttribute('launch', $env:",
            env!("APP_ENV"),
            "_LINK) }; \
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe').Show([Windows.UI.Notifications.ToastNotification]::new($x))"
        );
        let _ = quiet(Command::new("powershell.exe").args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            TOAST,
        ]))
        .env(concat!(env!("APP_ENV"), "_TITLE"), title)
        .env(concat!(env!("APP_ENV"), "_BODY"), body)
        .env(concat!(env!("APP_ENV"), "_LINK"), link.unwrap_or_default())
        .status();
    } else if cfg!(target_os = "macos") {
        // macOS's own notifications can't run anything when clicked; terminal-notifier can.
        if let (Some(link), Ok(exe)) = (link, std::env::current_exe())
            && on_path("terminal-notifier")
        {
            let sh = |s: &str| format!("'{}'", s.replace('\'', r"'\''"));
            let run = format!("{} reveal {}", sh(&exe.to_string_lossy()), sh(link));
            if quiet(
                Command::new("terminal-notifier")
                    .args(["-title", title, "-message", body, "-execute", &run]),
            )
            .status()
            .is_ok_and(|s| s.success())
            {
                return;
            }
        }
        // AppleScript strings: escape backslashes and quotes.
        let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            q(body),
            q(title)
        );
        let _ = quiet(Command::new("osascript").args(["-e", &script])).status();
    } else {
        // With a link: an action the notification runs when clicked, and wait to hear it.
        // notify-send before 0.7.9 doesn't know --action; then a plain one.
        if let (Some(link), Ok(exe)) = (link, std::env::current_exe()) {
            let out = crate::proc::quiet(Command::new("notify-send").args([
                concat!("--app-name=", env!("APP_COMMAND")),
                "--action=default=Open",
                "--wait",
                "--",
                title,
                body,
            ]))
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
            if let Ok(out) = out
                && out.status.success()
            {
                if String::from_utf8_lossy(&out.stdout).trim() == "default" {
                    let _ = quiet(Command::new(exe).args(["reveal", link])).status();
                }
                return;
            }
        }
        let _ = quiet(Command::new("notify-send").args([
            concat!("--app-name=", env!("APP_COMMAND")),
            "--",
            title,
            body,
        ]))
        .status();
    }
}

/// Whether a program is on PATH.
fn on_path(tool: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(tool).is_file()))
}

/// Play `sound`. Blocks until it has played.
pub fn play(sound: &Sound, volume: Volume) {
    let Some(file) = tone_file(sound, volume) else {
        return;
    };
    if cfg!(windows) {
        // MediaPlayer handles wav, mp3 and wma; it plays asynchronously, so wait a moment.
        const PLAY: &str = concat!(
            "Add-Type -AssemblyName PresentationCore; $p = New-Object System.Windows.Media.MediaPlayer; \
$p.Open([Uri]$env:",
            env!("APP_ENV"),
            "_SOUND); $p.Volume = 1; $p.Play(); Start-Sleep -Milliseconds 2500"
        );
        let _ = quiet(Command::new("powershell.exe").args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            PLAY,
        ]))
        .env(concat!(env!("APP_ENV"), "_SOUND"), &file)
        .status();
    } else if cfg!(target_os = "macos") {
        let _ = quiet(Command::new("afplay").arg(&file)).status();
    } else {
        for player in ["paplay", "pw-play"] {
            if quiet(Command::new(player).arg(&file))
                .status()
                .is_ok_and(|s| s.success())
            {
                return;
            }
        }
        let _ = quiet(Command::new("canberra-gtk-play").arg("-f").arg(&file)).status();
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_second_process_ringing_at_once_stays_quiet() {
        let dir = std::env::temp_dir().join(format!("ring-claim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let claim = dir.join("ring.lock");
        let _ = std::fs::remove_file(&claim);
        let spell = std::time::Duration::from_secs(60);
        assert!(claim_ring(&claim, spell), "the first rings");
        assert!(!claim_ring(&claim, spell), "the second, a moment later, does not");
        assert!(claim_ring(&claim, std::time::Duration::ZERO), "a claim older than the spell is taken over");
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    #[test]
    fn an_agent_rings_once_for_the_same_news_and_a_crowd_rings_once() {
        use std::time::{Duration, Instant};
        let now = Instant::now();
        assert!(
            should_alert(&"done", None, None, now),
            "first time: it goes"
        );
        assert!(
            !should_alert(
                &"done",
                Some((&"done", now - Duration::from_secs(30))),
                None,
                now
            ),
            "done again 30s later: quiet"
        );
        assert!(
            should_alert(
                &"needs",
                Some((&"done", now - Duration::from_secs(30))),
                None,
                now
            ),
            "needs you after done: it goes"
        );
        assert!(
            should_alert(
                &"done",
                Some((&"done", now - Duration::from_secs(300))),
                None,
                now
            ),
            "done again much later: it goes"
        );
        assert!(
            !should_alert(&"done", None, Some(now - Duration::from_secs(1)), now),
            "another agent just rang: one ding for both"
        );
    }

    #[test]
    fn a_phone_alert_says_who_and_where_and_the_task_only_when_asked() {
        assert_eq!(
            phone_url("", concat!(env!("APP_COMMAND"), "-x7k2")).as_deref(),
            Some(concat!("https://ntfy.sh/", env!("APP_COMMAND"), "-x7k2"))
        );
        assert_eq!(
            phone_url(
                "https://ntfy.example.com/",
                concat!(" /", env!("APP_COMMAND"), "-x7k2 ")
            )
            .as_deref(),
            Some(concat!(
                "https://ntfy.example.com/",
                env!("APP_COMMAND"),
                "-x7k2"
            ))
        );
        assert_eq!(phone_url("https://ntfy.sh", "  "), None, "no topic: off");
        let m = |text| phone_message("claude", "AeVox", true, "Run npm test?", text);
        assert_eq!(
            m(false),
            ("claude needs you".to_string(), "AeVox".to_string())
        );
        assert_eq!(m(true).1, "AeVox · Run npm test?");
        assert_eq!(
            phone_message("codex", "shop-api", false, "", true).0,
            "codex finished"
        );
    }

    #[test]
    fn an_alert_names_the_repository_and_branch() {
        use std::path::Path;
        let worktree = Path::new("/code/shop-api-worktrees/grey-wolf");
        assert_eq!(
            place_label(
                Some(Path::new("/code/shop-api")),
                worktree,
                Some("fix/early-alerts")
            ),
            "shop-api · fix/early-alerts",
            "a worktree reads as its repository"
        );
        assert_eq!(
            place_label(Some(Path::new("/code/shop-api")), worktree, Some("1a2b3c4")),
            "shop-api · 1a2b3c4",
            "detached: its short commit"
        );
        assert_eq!(
            place_label(None, Path::new("/home/me/notes"), None),
            "notes",
            "outside a repository: the folder"
        );
        assert_eq!(
            place_label(None, Path::new("/home/me/notes"), Some(" ")),
            "notes"
        );
    }

    #[test]
    fn each_sound_has_its_own_switch_and_the_main_one_silences_both() {
        let mut cfg = crate::config::Notify::default();
        let wanted = |cfg: &crate::config::Notify| (Kind::Needs.sound(cfg).is_some(), Kind::Done.sound(cfg).is_some());
        assert_eq!(wanted(&cfg), (true, true));
        cfg.sound_on_done = false;
        assert_eq!(wanted(&cfg), (true, false));
        (cfg.sound_on_done, cfg.sound_on_needs) = (true, false);
        assert_eq!(wanted(&cfg), (false, true));
        (cfg.sound_on_needs, cfg.sound) = (true, false);
        assert_eq!(wanted(&cfg), (false, false));
    }

    #[test]
    fn the_chosen_sound_plays_and_off_or_an_unknown_name_is_handled() {
        let mut cfg = crate::config::Notify::default();
        assert_eq!(Kind::Needs.sound(&cfg).map(|s| s.id), Some("rising"));
        assert_eq!(Kind::Done.sound(&cfg).map(|s| s.id), Some("soft"));
        cfg.sound_needs = "bell".into();
        assert_eq!(Kind::Needs.sound(&cfg).map(|s| s.id), Some("bell"));
        cfg.sound_needs = sounds::OFF.into();
        assert!(Kind::Needs.sound(&cfg).is_none(), "off plays nothing");
        cfg.sound_done = "from-a-newer-build".into();
        assert_eq!(Kind::Done.sound(&cfg).map(|s| s.id), Some("soft"), "an unknown name plays the default");
    }

    #[test]
    fn the_sound_and_the_volume_choose_the_file() {
        let sound = |id| sounds::find(id).expect("a built-in sound");
        let name = |sound, volume| tone_file(sound, volume).and_then(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()));
        assert_ne!(name(sound("bell"), Volume::Normal), name(sound("ping"), Volume::Normal));
        assert_ne!(name(sound("bell"), Volume::Quiet), name(sound("bell"), Volume::Loud));
        let mut cfg = crate::config::Notify::default();
        assert_eq!(volume_of(&cfg), Volume::Normal);
        for (word, volume) in [("quiet", Volume::Quiet), ("loud", Volume::Loud), ("?", Volume::Normal)] {
            cfg.volume = word.into();
            assert_eq!(volume_of(&cfg), volume, "{word}");
        }
    }
}
