//! What the Worktrees view does with this computer's git: merge a worktree into the branch its
//! main checkout has out, and make a worktree whose folder was deleted by hand again. Both block,
//! so they run off the UI thread, and both refuse rather than guess: nothing is committed on the
//! person's behalf, and a folder is made only where git already lists a worktree.

use crate::proc::git;
use std::path::{Path, PathBuf};

/// What git calls the checkout's branch when it is on no branch.
const DETACHED: &str = "HEAD";

fn branch_of(folder: &Path) -> Option<String> {
    let branch = git(folder, &["rev-parse", "--abbrev-ref", "HEAD"]).ok()?;
    let branch = branch.trim();
    (!branch.is_empty() && branch != DETACHED).then(|| branch.to_string())
}

fn changed_files(folder: &Path) -> Result<usize, String> {
    Ok(git(folder, &["status", "--porcelain"])?
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count())
}

/// A linked worktree has a git folder of its own beside the one it shares; the main checkout's
/// two are the same.
fn is_linked(folder: &Path) -> Result<bool, String> {
    let own = git(
        folder,
        &["rev-parse", "--path-format=absolute", "--git-dir"],
    )?;
    let shared = git(
        folder,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    Ok(own.trim() != shared.trim())
}

/// The folders git lists as the repository's worktrees, the main checkout first.
fn listed(folder: &Path) -> Result<Vec<PathBuf>, String> {
    Ok(git(folder, &["worktree", "list", "--porcelain"])?
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
        .collect())
}

/// Merges the worktree at `folder` into the branch its main checkout has out (no fast-forward,
/// so the merge shows as one), leaving the main checkout as it was when that fails. A worktree
/// or main checkout with uncommitted changes is refused. Says what was merged into what.
pub fn merge_into_main(folder: &Path) -> Result<String, String> {
    if !is_linked(folder)? {
        return Err("This is the main checkout, so there is nothing to merge it into.".into());
    }
    let branch = branch_of(folder).ok_or_else(|| {
        "This worktree is on no branch, so there is nothing to merge. Make a branch there first.".to_string()
    })?;
    if changed_files(folder)? > 0 {
        return Err(format!(
            "{branch} has uncommitted changes. Commit them first, then merge."
        ));
    }
    let main = listed(folder)?
        .into_iter()
        .next()
        .ok_or_else(|| "Git did not say where the main checkout is.".to_string())?;
    let base = branch_of(&main).ok_or_else(|| {
        "The main checkout is on no branch, so there is nothing to merge into. Check out a branch there first.".to_string()
    })?;
    if changed_files(&main)? > 0 {
        return Err(format!(
            "The main checkout has uncommitted changes. Commit or stash them in {}, then merge.",
            main.display()
        ));
    }
    let message = format!("Merge {branch}");
    if let Err(error) = git(&main, &["merge", "--no-ff", "-m", &message, &branch]) {
        // Leave the main checkout as it was, not half merged.
        let _ = git(&main, &["merge", "--abort"]);
        return Err(format!(
            "Could not merge {branch} into {base}: git stopped ({error}). Resolve it in the worktree, then merge again."
        ));
    }
    Ok(format!("Merged {branch} into {base}"))
}

/// Whether two paths name one place, though the folder itself may be gone: the folder holding it
/// is compared as the filesystem names it (git spells a Windows path with `/`, and a temp folder
/// can carry a short user name), then its own name.
fn same_place(a: &Path, b: &Path) -> bool {
    let place = |path: &Path| Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?));
    a == b || place(a).is_some_and(|a| place(b).is_some_and(|b| a == b))
}

/// Makes the worktree at `folder`, whose folder was deleted by hand, again on `branch`, from the
/// repository at `main`. Only a folder git itself lists for that repository is made, so this
/// cannot put a checkout anywhere new.
pub fn recreate(main: &Path, folder: &Path, branch: &str) -> Result<String, String> {
    if folder.exists() {
        return Err("That folder is already there, so there is nothing to make again.".into());
    }
    if branch.is_empty() || branch.starts_with('-') || branch.starts_with('(') {
        return Err("It was on no branch, so there is nothing to make it from.".into());
    }
    if !listed(main)?.iter().any(|path| same_place(path, folder)) {
        return Err("Git does not list a worktree there. Read the list again.".into());
    }
    // The stale record would make git refuse a second worktree at the same path.
    git(main, &["worktree", "prune"])?;
    let place = folder
        .to_str()
        .ok_or_else(|| "The folder's name is not text git can be given.".to_string())?;
    git(main, &["worktree", "add", "--", place, branch])
        .map_err(|error| format!("Git could not make {branch} again: {error}"))?;
    Ok(format!("Made {branch} again at {place}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repository with one commit on `main` and a worktree on `task`, in a folder of its own.
    fn repo(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("worktree-ops-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let main = root.join("repo");
        std::fs::create_dir_all(&main).unwrap();
        let run = |dir: &Path, args: &[&str]| git(dir, args).unwrap();
        run(&main, &["init", "-q", "-b", "main"]);
        run(&main, &["config", "user.email", "t@t"]);
        run(&main, &["config", "user.name", "t"]);
        std::fs::write(main.join("a.txt"), "a").unwrap();
        run(&main, &["add", "."]);
        run(&main, &["commit", "-qm", "one"]);
        let wt = root.join("task");
        run(
            &main,
            &["worktree", "add", "-q", "-b", "task", wt.to_str().unwrap()],
        );
        (root, main, wt)
    }

    #[test]
    fn a_merge_takes_only_committed_work_into_the_main_checkouts_branch() {
        let (root, main, wt) = repo("merge");
        std::fs::write(wt.join("b.txt"), "b").unwrap();
        let refused = merge_into_main(&wt).unwrap_err();
        assert!(refused.contains("uncommitted"), "{refused}");
        git(&wt, &["add", "."]).unwrap();
        git(&wt, &["commit", "-qm", "two"]).unwrap();
        assert_eq!(merge_into_main(&wt).unwrap(), "Merged task into main");
        assert!(main.join("b.txt").exists(), "the work is on main now");
        assert!(
            merge_into_main(&main).is_err(),
            "the main checkout is never merged into itself"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_a_folder_git_still_lists_is_made_again() {
        let (root, main, wt) = repo("recreate");
        assert!(
            recreate(&main, &wt, "task").is_err(),
            "a folder still there is left alone"
        );
        std::fs::remove_dir_all(&wt).unwrap();
        let elsewhere = root.join("elsewhere");
        assert!(
            recreate(&main, &elsewhere, "task").is_err(),
            "nothing is made where git lists none"
        );
        assert!(
            recreate(&main, &wt, "(abc1234)").is_err(),
            "a detached one has no branch to make"
        );
        assert!(
            recreate(&main, &wt, "task")
                .unwrap()
                .starts_with("Made task again")
        );
        assert_eq!(branch_of(&wt).as_deref(), Some("task"));
        assert!(!elsewhere.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
