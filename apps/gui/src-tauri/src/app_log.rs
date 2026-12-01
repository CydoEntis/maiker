//! The desktop app's own log: `app.log` in the data folder, beside the service's. It is what the
//! window knew when something went wrong: each error it showed, the app's version, and a crash.
//! Nothing a person or an agent wrote goes in it. At most `MAX_BYTES` is kept, and the same again
//! from before.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The log's name in the data folder, and the one before it.
pub const LOG_FILE: &str = "app.log";
const OLD_LOG_FILE: &str = "app.log.1";
/// From this size a new log is begun.
const MAX_BYTES: u64 = 1024 * 1024;
/// What is logged when `LOG` does not say: this app's own news, and every library's warnings.
const DEFAULT_FILTER: &str = "warn,maitty_gui_lib=info,maitty_desktop_client=info,maitty_machines=info";
/// The longest line the window may log.
const MAX_LINE_CHARS: usize = 2000;
/// How many lines the window may log in `WINDOW`: a page that fails in a loop must not push out
/// what came before.
const MAX_LINES: u32 = 60;
const WINDOW: Duration = Duration::from_secs(60);

/// A log file that starts over when it is full.
struct Capped {
    folder: PathBuf,
    file: File,
    written: u64,
    limit: u64,
}

impl Capped {
    fn open(folder: &Path, limit: u64) -> io::Result<Capped> {
        std::fs::create_dir_all(folder)?;
        let file = OpenOptions::new().create(true).append(true).open(folder.join(LOG_FILE))?;
        let written = file.metadata()?.len();
        Ok(Capped { folder: folder.to_path_buf(), file, written, limit })
    }

    fn start_over(&mut self) -> io::Result<()> {
        let log = self.folder.join(LOG_FILE);
        // One another window holds open may not move (Windows). It grows until it can be.
        if std::fs::rename(&log, self.folder.join(OLD_LOG_FILE)).is_ok() {
            self.file = OpenOptions::new().create(true).append(true).open(log)?;
        }
        self.written = 0;
        Ok(())
    }
}

impl Write for Capped {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.written >= self.limit {
            self.start_over()?;
        }
        let count = self.file.write(bytes)?;
        self.written += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Starts the log. An app whose log cannot be opened works without one.
pub fn start(version: &str) {
    let file = match Capped::open(&maitty_desktop_client::data_dir(), MAX_BYTES) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("opening the app log: {error}");
            return;
        }
    };
    let filter = maitty_shared::brand::env_var("LOG").unwrap_or_else(|_| DEFAULT_FILTER.into());
    let started = tracing_subscriber::fmt()
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        .with_env_filter(filter)
        .try_init();
    if let Err(error) = started {
        eprintln!("starting the app log: {error}");
        return;
    }
    tracing::info!("desktop app {version} (protocol {}) started", maitty_shared::protocol::PROTOCOL_VERSION);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        tracing::error!("the app crashed: {panic}");
        before(panic);
    }));
}

/// How many lines the window logged lately.
struct Pace {
    since: Instant,
    lines: u32,
}

impl Pace {
    fn allows(&mut self, now: Instant) -> bool {
        if now.duration_since(self.since) >= WINDOW {
            *self = Pace { since: now, lines: 0 };
        }
        self.lines += 1;
        self.lines <= MAX_LINES
    }
}

static PACE: Mutex<Option<Pace>> = Mutex::new(None);

/// One line of the window's own words, as it may be kept: a single line, nothing hidden, cut.
fn one_line(said: &str) -> String {
    let cut: String = said.chars().take(MAX_LINE_CHARS).collect();
    maitty_shared::hidden::sanitize(&cut, false).trim().to_string()
}

/// Records an error the window showed. The window gives words only; where they go is fixed here.
#[tauri::command]
pub fn log_problem(line: String) {
    let now = Instant::now();
    let Ok(mut pace) = PACE.lock() else { return };
    if pace.get_or_insert(Pace { since: now, lines: 0 }).allows(now) {
        tracing::warn!(target: "maitty_gui_lib::window", "{}", crate::diagnostics::cleaned_here(&one_line(&line)));
    }
}

#[cfg(test)]
mod tests {
    use super::{Capped, LOG_FILE, MAX_LINES, OLD_LOG_FILE, Pace, WINDOW, one_line};
    use std::io::Write;
    use std::time::{Duration, Instant};

    #[test]
    fn a_full_log_starts_over_and_keeps_the_one_before() {
        let folder = std::env::temp_dir().join(format!("maitty-app-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut log = Capped::open(&folder, 10).unwrap();
        for line in ["first line\n", "second line\n", "third line\n"] {
            log.write_all(line.as_bytes()).unwrap();
        }
        drop(log);
        assert_eq!(std::fs::read_to_string(folder.join(LOG_FILE)).unwrap(), "third line\n");
        assert_eq!(std::fs::read_to_string(folder.join(OLD_LOG_FILE)).unwrap(), "second line\n");
        // A log found full by the next start is started over too.
        Capped::open(&folder, 10).unwrap().write_all(b"after\n").unwrap();
        assert_eq!(std::fs::read_to_string(folder.join(LOG_FILE)).unwrap(), "after\n");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_window_cannot_flood_the_log_or_forge_a_line() {
        let start = Instant::now();
        let mut pace = Pace { since: start, lines: 0 };
        assert!((0..MAX_LINES).all(|_| pace.allows(start)));
        assert!(!pace.allows(start + Duration::from_secs(1)));
        assert!(pace.allows(start + WINDOW));
        assert_eq!(one_line("failed\n2026-01-01 ERROR forged"), "failed 2026-01-01 ERROR forged");
        assert!(one_line(&"x".repeat(9000)).len() < 3000);
    }
}
