//! What the side panel's Changes tab does to a session's checkout: commit what changed, sync
//! with the remote, open a pull request for the branch, and discard one file's changes (by the
//! rules of `maitty_shared::discard`, the same a daemon follows). On this computer each runs git (and
//! GitHub's `gh`) as programs with their arguments, off the UI thread; for a session on another
//! machine that machine's daemon is asked to (`on_machine`). Only when the user presses the button.

use maitty_desktop_client::run_program;
use std::path::Path;
use std::time::Duration;

/// A commit can run the repository's own hooks (formatters, tests), so it gets longer than a question.
const COMMIT_TIMEOUT: Duration = Duration::from_secs(120);
/// A push and `gh` both talk to the network.
const NETWORK_TIMEOUT: Duration = Duration::from_secs(60);
const QUICK: Duration = Duration::from_secs(5);
/// What git calls the checkout's branch when it is on no branch.
const DETACHED: &str = "HEAD";

/// A path the commit may name: inside the checkout, never an option or an escape from it.
fn commit_path(path: &str) -> Result<&str, String> {
    let escapes = Path::new(path).components().any(|part| matches!(part, std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_)));
    if path.is_empty() || path.starts_with('-') || path.contains('\0') || escapes {
        return Err(format!("`{path}` is not a file of this checkout"));
    }
    Ok(path)
}

/// Stages the changes and commits them; answers the new commit's short hash. With `paths` only those
/// files go in, whatever else is staged stays out; without, everything that changed does.
fn commit_all(folder: &Path, message: &str, paths: Option<&[String]>) -> Result<String, String> {
    let message = message.trim();
    if message.is_empty() {
        return Err("write a commit message first".into());
    }
    match paths {
        None => {
            run_program("git", folder, &["add", "-A"], QUICK)?;
            run_program("git", folder, &["commit", "-m", message], COMMIT_TIMEOUT)?;
        }
        Some([]) => return Err("pick at least one file to commit".into()),
        Some(paths) => {
            let named = paths.iter().map(|path| commit_path(path)).collect::<Result<Vec<_>, _>>()?;
            let mut add = vec!["add", "-A", "--"];
            add.extend(&named);
            run_program("git", folder, &add, QUICK)?;
            // `--only` is what a path on `git commit` means; saying it keeps other staged files out.
            let mut commit = vec!["commit", "--only", "-m", message, "--"];
            commit.extend(&named);
            run_program("git", folder, &commit, COMMIT_TIMEOUT)?;
        }
    }
    Ok(run_program("git", folder, &["rev-parse", "--short", "HEAD"], QUICK)?.trim().to_string())
}

/// The branch the checkout is on.
fn current_branch(folder: &Path) -> Result<String, String> {
    let branch = run_program("git", folder, &["rev-parse", "--abbrev-ref", "HEAD"], QUICK)?.trim().to_string();
    if branch.is_empty() || branch == DETACHED {
        return Err("this checkout is on no branch, so there is nothing to open a pull request from".into());
    }
    Ok(branch)
}

/// The address `gh pr create` prints: the last line that is one.
fn pull_request_url(printed: &str) -> Option<String> {
    printed.lines().rev().map(str::trim).find(|line| line.starts_with("https://")).map(str::to_string)
}

/// Pushes the checkout's branch and opens a pull request for it with `gh`, titled and described
/// from its commits; answers the pull request's address.
fn create_pull_request(folder: &Path) -> Result<String, String> {
    let branch = current_branch(folder)?;
    let origin_head = run_program("git", folder, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"], QUICK).ok();
    if let Some(why) = maitty_shared::repo::no_pull_request_from(&branch, origin_head.as_deref()) {
        return Err(why);
    }
    run_program("git", folder, &["push", "-u", "origin", &branch], NETWORK_TIMEOUT)?;
    let printed = match run_program("gh", folder, &["pr", "create", "--fill", "--head", &branch], NETWORK_TIMEOUT) {
        Ok(printed) => printed,
        Err(error) if error.starts_with("could not run gh") => {
            return Err("the branch was pushed, but GitHub's gh program is needed to open the pull request (https://cli.github.com)".into());
        }
        // Asked twice, gh refuses and ends with the address of the one that is already open: that is the answer.
        Err(error) if error.contains("/pull/") => error,
        Err(error) => return Err(error),
    };
    pull_request_url(&printed).ok_or_else(|| "gh did not say where the pull request is".to_string())
}

/// What the Changes tab's remote button asks of the checkout's remote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncAction {
    /// Learn what the remote has; no branch moves.
    Fetch,
    /// Bring the branch up to its upstream when that is only a fast-forward.
    Pull,
    /// Send the branch, setting its upstream on `origin` the first time.
    Push,
}

/// Fetches, pulls (fast-forward only) or pushes the checkout; answers a line to show.
fn sync(folder: &Path, action: SyncAction) -> Result<String, String> {
    match action {
        SyncAction::Fetch => {
            run_program("git", folder, &["fetch", "--prune"], NETWORK_TIMEOUT)?;
            Ok("Fetched".into())
        }
        SyncAction::Pull => {
            let before = run_program("git", folder, &["rev-parse", "HEAD"], QUICK)?;
            run_program("git", folder, &["pull", "--ff-only"], NETWORK_TIMEOUT)?;
            let after = run_program("git", folder, &["rev-parse", "HEAD"], QUICK)?;
            Ok(if before == after { "Already up to date".into() } else { "Pulled".into() })
        }
        SyncAction::Push => {
            let branch = current_branch(folder).map_err(|_| "this checkout is on no branch, so there is nothing to push".to_string())?;
            if run_program("git", folder, &["rev-parse", "--abbrev-ref", "@{upstream}"], QUICK).is_ok() {
                run_program("git", folder, &["push"], NETWORK_TIMEOUT)?;
            } else {
                run_program("git", folder, &["push", "-u", "origin", &branch], NETWORK_TIMEOUT)?;
            }
            Ok(format!("Pushed {branch}"))
        }
    }
}

/// This computer's git, each run stopped at a limit, and its disk: what a discard runs against here.
struct Here;

impl maitty_shared::discard::Checkout for Here {
    fn git(&self, folder: &Path, args: &[&str]) -> Result<String, String> {
        run_program("git", folder, args, Duration::from_secs(maitty_shared::discard::DISCARD_LIMIT_SECS))
    }

    fn on_disk(&self, path: &Path) -> maitty_shared::discard::OnDisk {
        use maitty_shared::discard::OnDisk;
        // `symlink_metadata` does not follow a link, so a link is seen as one wherever it points.
        match std::fs::symlink_metadata(path) {
            Err(_) => OnDisk::Missing,
            Ok(found) if found.file_type().is_symlink() => OnDisk::Link,
            Ok(found) if found.is_dir() => OnDisk::Folder,
            Ok(_) => OnDisk::File,
        }
    }

    fn remove_file(&self, path: &Path) -> Result<(), String> {
        std::fs::remove_file(path).map_err(|error| format!("could not delete the file: {error}"))
    }
}

/// Discards the uncommitted changes of the one file `path` in `folder`'s checkout; answers a line
/// saying what was done, or one saying why nothing was.
fn discard_file(folder: &Path, path: &str) -> Result<String, String> {
    maitty_shared::discard::discard_file(&Here, folder, path)
        .map(|done| done.to_string())
        .map_err(|why| why.to_string())
}

/// Has the daemon of another machine do `request` to the checkout its pane `term` is in. The
/// line it answers, already cleaned and checked against what was asked, or its line saying why not.
async fn on_machine(
    wire: &crate::terminal_stream::Wire,
    machine: Option<u16>,
    term: Option<u32>,
    request: maitty_shared::protocol::GitRequest,
) -> Result<String, String> {
    let term = term.ok_or("This session has no terminal on its machine to say which checkout is meant")?;
    let daemon = wire.git_daemon(machine, &request)?;
    maitty_desktop_client::git_request(term, request, daemon)
        .await
        .map_err(|error| format!("{error:#}"))
}

impl From<SyncAction> for maitty_shared::protocol::GitRequest {
    fn from(action: SyncAction) -> Self {
        match action {
            SyncAction::Fetch => Self::Fetch,
            SyncAction::Pull => Self::Pull,
            SyncAction::Push => Self::Push,
        }
    }
}

/// Fetches, pulls or pushes a checkout: `folder`'s on this computer, or the one pane `term` is in
/// on another machine, where that machine's daemon runs git and answers the same lines.
#[tauri::command]
pub async fn git_sync(
    wire: tauri::State<'_, crate::terminal_stream::Wire>,
    machine: Option<u16>,
    folder: String,
    action: SyncAction,
    term: Option<u32>,
) -> Result<String, String> {
    if crate::routing::is_remote(machine) {
        return on_machine(&wire, machine, term, action.into()).await;
    }
    tauri::async_runtime::spawn_blocking(move || sync(Path::new(&folder), action))
        .await
        .map_err(|error| error.to_string())?
}

/// Commits changes with `message`, all of them or only `paths`: in `folder`'s checkout on this
/// computer, or in the one pane `term` is in on another machine. Answers the commit's short id.
#[tauri::command]
pub async fn git_commit_all(
    wire: tauri::State<'_, crate::terminal_stream::Wire>,
    machine: Option<u16>,
    folder: String,
    message: String,
    paths: Option<Vec<String>>,
    term: Option<u32>,
) -> Result<String, String> {
    if crate::routing::is_remote(machine) {
        let request = maitty_shared::protocol::GitRequest::Commit { message, paths };
        // The daemon answers the short id, a space and the subject; the window shows the id.
        let line = on_machine(&wire, machine, term, request).await?;
        return Ok(line.split(' ').next().unwrap_or_default().to_string());
    }
    tauri::async_runtime::spawn_blocking(move || commit_all(Path::new(&folder), &message, paths.as_deref()))
        .await
        .map_err(|error| error.to_string())?
}

/// Discards the uncommitted changes of one file, `path` from the top of the repository: in
/// `folder`'s checkout on this computer, or in the one pane `term` is in on another machine, where
/// that machine's daemon does it by the same rules. A file that is new is removed for good.
#[tauri::command]
pub async fn git_discard_file(
    wire: tauri::State<'_, crate::terminal_stream::Wire>,
    machine: Option<u16>,
    folder: String,
    path: String,
    term: Option<u32>,
) -> Result<String, String> {
    if crate::routing::is_remote(machine) {
        let term = term.ok_or("This session has no terminal on its machine to say which checkout is meant")?;
        let daemon = wire.discard_daemon(machine)?;
        return maitty_desktop_client::discard_file(term, path, daemon)
            .await
            .map_err(|error| format!("{error:#}"));
    }
    tauri::async_runtime::spawn_blocking(move || discard_file(Path::new(&folder), &path))
        .await
        .map_err(|error| error.to_string())?
}

/// Pushes a branch and opens a pull request for it: `folder`'s on this computer, or that of the
/// checkout pane `term` is in on another machine, with that machine's `gh`. Answers its address.
#[tauri::command]
pub async fn git_create_pull_request(
    wire: tauri::State<'_, crate::terminal_stream::Wire>,
    machine: Option<u16>,
    folder: String,
    term: Option<u32>,
) -> Result<String, String> {
    if crate::routing::is_remote(machine) {
        return on_machine(&wire, machine, term, maitty_shared::protocol::GitRequest::PullRequest).await;
    }
    tauri::async_runtime::spawn_blocking(move || create_pull_request(Path::new(&folder)))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(folder: &Path, args: &[&str]) -> String {
        run_program("git", folder, args, QUICK).expect("git")
    }

    /// A repository with one commit, in a folder of its own.
    fn repository(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("maitty-changes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("a folder");
        git(&folder, &["init", "-q", "-b", "main"]);
        git(&folder, &["config", "user.email", "test@example.invalid"]);
        git(&folder, &["config", "user.name", "Test"]);
        git(&folder, &["config", "commit.gpgsign", "false"]);
        // Windows runners set `core.autocrlf`, which writes restored files back with CRLF; the
        // tests compare bytes, so the repository keeps what was written.
        git(&folder, &["config", "core.autocrlf", "false"]);
        std::fs::write(folder.join("a.txt"), "one\n").expect("a file");
        git(&folder, &["add", "-A"]);
        git(&folder, &["commit", "-q", "-m", "start"]);
        folder
    }

    #[test]
    fn a_commit_takes_every_change_and_answers_its_hash() {
        let folder = repository("commit");
        std::fs::write(folder.join("a.txt"), "two\n").expect("a change");
        std::fs::write(folder.join("new.txt"), "new\n").expect("a new file");
        let hash = commit_all(&folder, "  change a and add new  ", None).expect("the commit");
        assert_eq!(git(&folder, &["rev-parse", "--short", "HEAD"]).trim(), hash);
        assert_eq!(git(&folder, &["log", "-1", "--format=%s"]).trim(), "change a and add new");
        assert_eq!(git(&folder, &["status", "--porcelain"]).trim(), "", "nothing is left uncommitted");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_commit_of_chosen_files_leaves_the_rest_out() {
        let folder = repository("only");
        std::fs::write(folder.join("a.txt"), "two\n").expect("a change");
        std::fs::write(folder.join("new.txt"), "new\n").expect("a new file");
        std::fs::write(folder.join("other.txt"), "other\n").expect("another new file");
        git(&folder, &["add", "other.txt"]);
        commit_all(&folder, "only the new one", Some(&["new.txt".to_string()])).expect("the commit");
        assert_eq!(git(&folder, &["show", "--name-only", "--format=", "HEAD"]).trim(), "new.txt");
        let left = git(&folder, &["status", "--porcelain"]);
        assert!(left.contains("a.txt") && left.contains("other.txt"), "the rest is still waiting: {left}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_commit_names_only_files_inside_the_checkout() {
        let folder = repository("paths");
        for bad in ["../x", "/etc/passwd", "-A", ""] {
            assert!(commit_all(&folder, "m", Some(&[bad.to_string()])).is_err(), "{bad}");
        }
        assert_eq!(commit_all(&folder, "m", Some(&[])), Err("pick at least one file to commit".into()));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_discard_puts_an_edited_file_back_and_removes_a_new_one() {
        let folder = repository("discard");
        std::fs::write(folder.join("a.txt"), "edited\n").expect("a change");
        std::fs::write(folder.join("new file.txt"), "new\n").expect("a new file");
        std::fs::write(folder.join("staged.txt"), "staged\n").expect("a new file");
        git(&folder, &["add", "--", "staged.txt"]);
        std::fs::write(folder.join("kept.txt"), "kept\n").expect("a new file");

        for path in ["a.txt", "new file.txt", "staged.txt"] {
            let done = discard_file(&folder, path).expect(path);
            assert!(done.contains(path) && !done.contains('\n'), "{done}");
        }
        assert_eq!(std::fs::read_to_string(folder.join("a.txt")).expect("the file"), "one\n");
        assert_eq!(git(&folder, &["status", "--porcelain"]).trim(), "?? kept.txt", "only the named files were touched");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_discard_refuses_what_is_not_one_changed_file_of_the_checkout() {
        let folder = repository("discard-refuse");
        std::fs::create_dir_all(folder.join("sub")).expect("a folder");
        std::fs::write(folder.join("sub/inner.txt"), "inner\n").expect("a new file");
        let before = git(&folder, &["status", "--porcelain", "--untracked-files=all"]);
        for bad in ["../x", "/etc/passwd", "C:\\Windows\\win.ini", "sub\\inner.txt", ".git/config", "-A", "", "sub", "a.txt"] {
            let why = discard_file(&folder, bad).expect_err(bad);
            assert!(!why.is_empty() && !why.contains('\n'), "{bad:?}: {why}");
        }
        assert_eq!(git(&folder, &["status", "--porcelain", "--untracked-files=all"]), before);
        assert!(folder.join(".git/config").is_file());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_commit_needs_a_message_and_something_to_commit() {
        let folder = repository("refuse");
        assert_eq!(commit_all(&folder, "   ", None), Err("write a commit message first".into()));
        assert!(commit_all(&folder, "nothing changed", None).is_err(), "git refuses an empty commit");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_checkout_on_no_branch_has_no_pull_request_to_open() {
        let folder = repository("detached");
        assert_eq!(current_branch(&folder), Ok("main".into()));
        git(&folder, &["checkout", "-q", "--detach"]);
        assert!(create_pull_request(&folder).is_err_and(|error| error.contains("on no branch")));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_push_with_nowhere_to_go_says_what_git_said_went_wrong() {
        let folder = repository("no-remote");
        git(&folder, &["checkout", "-q", "-b", "topic"]);
        let error = create_pull_request(&folder).expect_err("there is no origin");
        assert!(error.starts_with("fatal:") && error.contains("origin"), "{error}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_push_sets_the_upstream_and_a_pull_only_fast_forwards() {
        let mine = repository("sync-mine");
        let remote = std::env::temp_dir().join(format!("maitty-changes-sync-remote-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&remote);
        std::fs::create_dir_all(&remote).expect("a folder");
        git(&remote, &["init", "-q", "--bare", "-b", "main"]);
        git(&mine, &["remote", "add", "origin", remote.to_str().expect("a path")]);
        assert_eq!(sync(&mine, SyncAction::Push), Ok("Pushed main".into()));
        assert_eq!(git(&mine, &["rev-parse", "--abbrev-ref", "@{upstream}"]).trim(), "origin/main");
        assert_eq!(sync(&mine, SyncAction::Fetch), Ok("Fetched".into()));
        assert_eq!(sync(&mine, SyncAction::Pull), Ok("Already up to date".into()));
        // Someone else pushes; a pull brings it in.
        let other = repository("sync-other");
        git(&other, &["remote", "add", "origin", remote.to_str().expect("a path")]);
        git(&other, &["pull", "-q", "origin", "main", "--no-rebase", "--allow-unrelated-histories", "--no-edit"]);
        std::fs::write(other.join("b.txt"), "two\n").expect("a file");
        git(&other, &["add", "-A"]);
        git(&other, &["commit", "-q", "-m", "two"]);
        git(&other, &["push", "-q", "origin", "main"]);
        assert_eq!(sync(&mine, SyncAction::Pull), Ok("Pulled".into()));
        assert!(mine.join("b.txt").is_file());
        git(&mine, &["checkout", "-q", "--detach"]);
        assert!(sync(&mine, SyncAction::Push).is_err_and(|error| error.contains("on no branch")));
        for folder in [&mine, &other, &remote] {
            let _ = std::fs::remove_dir_all(folder);
        }
    }

    #[test]
    fn the_pull_request_address_is_the_last_one_gh_printed() {
        assert_eq!(
            pull_request_url("Creating pull request for a into main\n\nhttps://github.com/o/r/pull/7\n"),
            Some("https://github.com/o/r/pull/7".into())
        );
        assert_eq!(pull_request_url("nothing here"), None);
    }
}
