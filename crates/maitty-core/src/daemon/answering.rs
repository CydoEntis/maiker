//! Looking at a folder without letting one that does not answer hold the daemon's loop. A folder
//! on a network drive that went away (after sleep, or a VPN drop) answers nothing for minutes, and
//! everything waits on that loop.

use crate::gitfs::{self, Head};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, LazyLock, Mutex, mpsc};
use std::time::{Duration, Instant};

/// How long something the daemon notices by itself (output, a hook, a scan) waits for a folder.
/// What is missed is read again by the next git poll.
pub(super) const NOTICED_WITHIN: Duration = Duration::from_millis(200);
/// How long something a person asked for, or a restore, waits: long enough for a disk to spin up.
pub(super) const ASKED_WITHIN: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Seen {
    pub is_dir: bool,
    pub head: Option<Head>,
}

/// The folders that outlived a look, and when that look began. Each has a thread waiting on it, so
/// another look starts none: it waits for that answer, for as long as it would have waited had it
/// begun with it. So a person's start still waits for a disk a notice gave up on, and only the
/// first look at a drive that is away waits at all.
static WAITED_ON: LazyLock<Mutex<HashMap<PathBuf, Instant>>> = LazyLock::new(Mutex::default);
/// One of them answered.
static ANSWERED: Condvar = Condvar::new();

/// What is at `dir`; `None` when it does not answer within `within`.
pub(super) fn look(dir: &Path, within: Duration) -> Option<Seen> {
    look_with(dir, within, |dir| Seen { is_dir: dir.is_dir(), head: gitfs::head(dir) })
}

fn look_with(dir: &Path, within: Duration, read: impl Fn(&Path) -> Seen + Send + 'static) -> Option<Seen> {
    // Two looks at once are two answers; only one that outlived its wait keeps others from asking.
    let mut waiting = waited_on();
    while let Some(began) = waiting.get(dir) {
        let left = within.checked_sub(began.elapsed())?;
        waiting = ANSWERED.wait_timeout(waiting, left).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
    }
    drop(waiting);
    let began = Instant::now();
    let (tell, answer) = mpsc::channel();
    let asked = dir.to_path_buf();
    let spawned = std::thread::Builder::new().name("look-at-folder".into()).spawn({
        let dir = asked.clone();
        move || {
            let _ = tell.send(read(&dir));
            waited_on().remove(&dir);
            ANSWERED.notify_all();
        }
    });
    if let Err(error) = spawned {
        tracing::warn!("cannot look at {}: {error}", dir.display());
        return None;
    }
    if let Ok(seen) = answer.recv_timeout(within) {
        return Some(seen);
    }
    let mut waited_on = waited_on();
    // Under the lock the thread needs to take it off again, so an answer that just came is
    // either seen here or takes the folder off after this.
    if let Ok(seen) = answer.try_recv() {
        return Some(seen);
    }
    waited_on.insert(asked, began);
    drop(waited_on);
    tracing::warn!("{} does not answer", dir.display());
    None
}

fn waited_on() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Instant>> {
    WAITED_ON.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The folder's checkout, when it answers soon enough to be read on the loop.
pub(super) fn head(dir: &Path) -> Option<Head> {
    look(dir, NOTICED_WITHIN).and_then(|seen| seen.head)
}

/// Whether the daemon's own notice of a folder can be taken: it is one, and it answers.
pub(super) fn is_dir(dir: &Path) -> bool {
    look(dir, NOTICED_WITHIN).is_some_and(|seen| seen.is_dir)
}

/// `dir` when it is a folder, for something a person asked to start there. One that does not
/// answer is said, rather than taken for one that is not there and started somewhere else.
pub(super) fn folder(dir: PathBuf) -> anyhow::Result<Option<PathBuf>> {
    Ok(asked(&dir)?.is_dir.then_some(dir))
}

/// The checkout `dir` is in, for something a person asked to do with it.
pub(super) fn asked_head(dir: &Path) -> anyhow::Result<Option<Head>> {
    Ok(asked(dir)?.head)
}

fn asked(dir: &Path) -> anyhow::Result<Seen> {
    look(dir, ASKED_WITHIN)
        .ok_or_else(|| anyhow::anyhow!("{} does not answer; check that its drive is connected, then try again", dir.display()))
}

/// What each chat's folder has checked out. The list of chats is sent too often to read them each
/// time: a folder is read when it is first listed, and after that beside the git poll.
#[derive(Default)]
pub(super) struct ChatHeads(Mutex<HashMap<PathBuf, Option<Head>>>);

impl ChatHeads {
    /// The last known checkout of `folder`.
    pub(super) fn of(&self, folder: &Path) -> Option<Head> {
        let mut known = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(head) = known.get(folder) {
            return head.clone();
        }
        let head = look(folder, NOTICED_WITHIN)?.head;
        known.insert(folder.to_path_buf(), head.clone());
        head
    }

    /// Takes in what the poll read of `folders`, the ones chats are in now. A folder that did not
    /// answer is not in `read` and stays as it was. Whether anything changed.
    pub(super) fn polled(&mut self, folders: &[PathBuf], read: Vec<(PathBuf, Option<Head>)>) -> bool {
        let known = self.0.get_mut().unwrap_or_else(|poisoned| poisoned.into_inner());
        known.retain(|folder, _| folders.contains(folder));
        let mut changed = false;
        for (folder, head) in read {
            changed |= known.get(&folder) != Some(&head);
            known.insert(folder, head);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const THERE: Seen = Seen { is_dir: true, head: None };

    #[test]
    fn a_folder_that_answers_is_seen() {
        let dir = maitty_test_support::TempFolder::new("answering");
        assert_eq!(look(dir.path(), ASKED_WITHIN), Some(THERE));
        assert_eq!(folder(dir.path().join("missing")).unwrap(), None);
    }

    #[test]
    fn a_chats_checkout_is_kept_until_a_poll_reads_another() {
        let dir = maitty_test_support::TempFolder::new("chat-heads");
        let folder = dir.path().to_path_buf();
        let on = |branch: &str| {
            std::fs::create_dir_all(folder.join(".git")).unwrap();
            std::fs::write(folder.join(".git").join("HEAD"), format!("ref: refs/heads/{branch}\n")).unwrap();
            gitfs::head(&folder)
        };
        let mut heads = ChatHeads::default();
        let first = on("one");
        assert_eq!(heads.of(&folder), first);
        let second = on("two");
        assert_eq!(heads.of(&folder), first, "not read again for a list");
        let folders = [folder.clone()];
        assert!(!heads.polled(&folders, Vec::new()), "one that did not answer stays");
        assert!(heads.polled(&folders, vec![(folder.clone(), second.clone())]));
        assert_eq!(heads.of(&folder), second);
        let third = on("three");
        heads.polled(&[], Vec::new());
        assert_eq!(heads.of(&folder), third, "a folder no chat is in is forgotten");
    }

    #[test]
    fn a_folder_that_hangs_is_given_up_on_asked_once_and_seen_again_when_it_answers() {
        let dir = Path::new("/a/drive/that/went/away");
        let (release, held) = mpsc::channel::<()>();
        let held = Arc::new(Mutex::new(held));
        let reads = Arc::new(AtomicUsize::new(0));
        let hang = {
            let (held, reads) = (held.clone(), reads.clone());
            move |_: &Path| {
                reads.fetch_add(1, Ordering::SeqCst);
                let _ = held.lock().unwrap().recv();
                THERE
            }
        };
        assert_eq!(look_with(dir, Duration::from_millis(50), hang.clone()), None);
        assert_eq!(look_with(dir, ASKED_WITHIN, hang), None);
        assert_eq!(reads.load(Ordering::SeqCst), 1, "waited for the look that is out, not asked again");
        let again = Instant::now();
        assert!(folder(dir.to_path_buf()).unwrap_err().to_string().contains("does not answer"));
        assert!(again.elapsed() < ASKED_WITHIN, "refused at once, not waited for again");
        release.send(()).unwrap();
        let seen = std::iter::repeat_with(|| {
            std::thread::sleep(Duration::from_millis(10));
            look_with(dir, ASKED_WITHIN, |_| THERE)
        })
        .take(500)
        .find_map(|seen| seen);
        assert_eq!(seen, Some(THERE));
    }

    #[test]
    fn a_start_waits_for_a_slow_folder_that_a_notice_gave_up_on() {
        let dir = Path::new("/a/disk/that/spins/up");
        let slow = |_: &Path| {
            std::thread::sleep(Duration::from_millis(300));
            THERE
        };
        assert_eq!(look_with(dir, Duration::from_millis(10), slow), None);
        assert_eq!(look_with(dir, ASKED_WITHIN, |_| THERE), Some(THERE));
    }
}
