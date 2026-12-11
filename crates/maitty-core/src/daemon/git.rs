//! Git plumbing for workspaces: branch / dirty status, and worktree create / remove.
//! Everything here blocks; callers run it on a blocking thread.

use crate::protocol::{GitInfo, WorktreeEntry};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use super::worktree_path;

const MAX_DIFF_FILES: usize = 100;
const MAX_DIFF_BYTES: usize = 2 * 1024 * 1024;
const MAX_UNTRACKED_FILE_BYTES: u64 = 256 * 1024;
/// From this many new files a throwaway index and one `git diff` beat a git process per file, which
/// is what made the Changes tab slow on a branch with many new files (measured: about 21 ms each).
const UNTRACKED_BATCH_FROM: usize = 4;
const MAX_FILE_BROWSER_ENTRIES: usize = 500;
const MAX_FILE_BROWSER_BYTES: u64 = 2 * 1024 * 1024;

/// The longest one read of the git poll may take. The poll waits for it, so a git stuck on a network
/// drive would be the last one this daemon asks.
const POLL_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// `git` for the poll: given up on at `POLL_LIMIT`.
fn git_polled(dir: &Path, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).args(args).env("LC_ALL", "C");
    match crate::proc::run_bounded(&mut cmd, POLL_LIMIT) {
        Ok(out) => Ok(out.trim_end().to_string()),
        Err(error) => bail!("git {}: {error}", args.join(" ")),
    }
}

pub(super) fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("git");
    // Its messages are matched below: keep them in English whatever the user's locale.
    cmd.arg("-C").arg(dir).args(args).env("LC_ALL", "C");
    crate::proc::quiet(&mut cmd);
    let out = cmd.output().context("running git")?;
    if !out.status.success() {
        bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

fn abs(dir: &Path, p: &str) -> PathBuf {
    let p = PathBuf::from(p);
    if p.is_absolute() { p } else { dir.join(p) }
}

pub fn status(dir: &Path) -> Option<GitInfo> {
    let out = git_polled(dir, &["status", "--porcelain=v2", "--branch"]).ok()?;
    let mut branch = String::new();
    let mut dirty = 0;
    for line in out.lines() {
        if let Some(b) = line.strip_prefix("# branch.head ") {
            branch = b.to_string();
        } else if !line.starts_with('#') && !line.is_empty() {
            dirty += 1;
        }
    }
    if branch == "(detached)" {
        branch = git_polled(dir, &["rev-parse", "--short", "HEAD"]).unwrap_or(branch);
    }
    let dirs = git_polled(dir, &["rev-parse", "--git-dir", "--git-common-dir"]).ok()?;
    let mut it = dirs.lines();
    let git_dir = abs(dir, it.next()?);
    let common = abs(dir, it.next()?);
    let linked = git_dir.canonicalize().ok() != common.canonicalize().ok();
    let root = repo_root_of_common(&common).unwrap_or_else(|| dir.to_path_buf());
    let root = crate::daemon::clean_path(root);
    let repo = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some(GitInfo {
        repo,
        branch,
        dirty,
        linked,
        root,
        worktrees: Vec::new(),
        ahead: 0,
    })
}

/// The main checkout `dir` belongs to when `dir` is a linked worktree; None for a main checkout, a folder outside git, or
/// a worktree whose repository is gone.
pub fn main_checkout_of_worktree(dir: &Path) -> Option<PathBuf> {
    let dirs = git_polled(dir, &["rev-parse", "--git-dir", "--git-common-dir"]).ok()?;
    let mut it = dirs.lines();
    let git_dir = abs(dir, it.next()?).canonicalize().ok()?;
    let common = abs(dir, it.next()?);
    if git_dir == common.canonicalize().ok()? {
        return None;
    }
    repo_root_of_common(&common).map(crate::daemon::clean_path)
}

/// The main checkout's root: the parent of the common `.git` directory.
fn repo_root_of_common(common: &Path) -> Option<PathBuf> {
    let c = common.canonicalize().ok()?;
    if c.file_name().is_some_and(|n| n == ".git") {
        c.parent().map(Path::to_path_buf)
    } else {
        Some(c)
    }
}

/// Every worktree of the repository `dir` belongs to, main checkout first.
pub fn list_worktrees(dir: &Path) -> Result<Vec<WorktreeEntry>> {
    let common = abs(
        dir,
        &git_polled(dir, &["rev-parse", "--git-common-dir"]).context("not a git repository")?,
    );
    let root = repo_root_of_common(&common).context("finding the repository root")?;
    let repo = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let out = git_polled(&root, &["worktree", "list", "--porcelain"])?;
    let mut list = Vec::new();
    for block in out.split("\n\n") {
        let mut path = None;
        let mut branch = String::new();
        let mut head = String::new();
        let mut bare = false;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = Some(PathBuf::from(p.replace('/', std::path::MAIN_SEPARATOR_STR)));
            } else if let Some(b) = line.strip_prefix("branch ") {
                branch = b.trim_start_matches("refs/heads/").to_string();
            } else if let Some(h) = line.strip_prefix("HEAD ") {
                head = h.chars().take(7).collect();
            } else if line == "bare" {
                bare = true;
            }
        }
        let Some(path) = path else { continue };
        if bare {
            continue;
        }
        if branch.is_empty() {
            branch = format!("({head})");
        }
        let main = path.canonicalize().ok() == root.canonicalize().ok();
        let path = crate::daemon::clean_path(path);
        list.push(WorktreeEntry {
            path,
            branch,
            main,
            repo: repo.clone(),
        });
    }
    list.sort_by_key(|w| !w.main);
    Ok(list)
}

/// Create a worktree for `branch` (new from `base`/HEAD, or the existing local / remote
/// branch). Returns (path, repo name).
/// What a new branch should start from, for a repository whose main checkout is at `root`: the
/// remote's default branch (as of the last fetch), else a local `main` or `master`. None when it
/// has neither, and the branch then starts from HEAD.
pub fn default_base(root: &Path) -> Option<String> {
    let has = |r: &str| git(root, &["show-ref", "--verify", "--quiet", r]).is_ok();
    git(
        root,
        &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"],
    )
    .ok()
    .map(|r| r.trim().to_string())
    .filter(|r| !r.is_empty() && has(&format!("refs/remotes/{r}")))
    .or_else(|| {
        ["main", "master"]
            .into_iter()
            .find(|b| has(&format!("refs/heads/{b}")))
            .map(String::from)
    })
}

pub fn create_worktree(
    dir: &Path,
    branch: &str,
    base: Option<&str>,
    template: &str,
) -> Result<(PathBuf, String)> {
    // A test that reaches here with the default template would leave folders in the real home; it must pass its own
    // template, or call `create_worktree_in` with a temporary home.
    #[cfg(test)]
    assert!(
        !template.contains("{home}"),
        "a test must not create a worktree under the real home folder: set `worktree.dir` or use `create_worktree_in`"
    );
    let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
    create_worktree_in(dir, branch, base, template, home.as_deref())
}

/// `create_worktree` with the home folder `{home}` stands for given, so a test can use its own.
fn create_worktree_in(
    dir: &Path,
    branch: &str,
    base: Option<&str>,
    template: &str,
    home: Option<&Path>,
) -> Result<(PathBuf, String)> {
    let branch = branch.trim();
    if branch.is_empty() || branch.starts_with('-') || branch.contains(char::is_whitespace) {
        bail!("`{branch}` is not a branch name that can be used: it must not be empty, start with `-` or hold spaces.");
    }
    let common = abs(
        dir,
        &git(dir, &["rev-parse", "--git-common-dir"]).context("not a git repository")?,
    );
    let root = repo_root_of_common(&common).context("finding the repository root")?;
    let repo = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".into());
    let placed = worktree_path::place(template, &root, home, branch)?;
    let project_dir = placed.project_dir;
    let path = placed.path;
    let path = crate::daemon::clean_path(path);
    if path.exists() {
        bail!(
            "Could not make a worktree for branch `{branch}`: its folder {} is already there. Remove that folder, or pick another branch name.",
            path.display()
        );
    }
    let has = |r: &str| git(&root, &["show-ref", "--verify", "--quiet", r]).is_ok();
    let existing = has(&format!("refs/heads/{branch}"))
        || (base.is_none() && has(&format!("refs/remotes/origin/{branch}")));
    // A branch with no commits has nothing to start from; say so before git's own message does.
    if !existing
        && base.is_none()
        && git(&root, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_err()
    {
        bail!(
            "this repository has no commits yet, so there is nothing to start a worktree from; make a first commit and it will work"
        );
    }
    if let Some(project_dir) = &project_dir {
        worktree_path::claim(project_dir, &root)?;
    }
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let p = path.to_string_lossy().into_owned();
    if existing {
        // Existing branch (git sets up tracking for a remote-only one).
        git(&root, &["worktree", "add", &p, branch]).map_err(|e| worktree_add_failed(branch, &e))?;
    } else {
        let mut args = vec!["worktree", "add", "-b", branch, &p];
        // Cut from a remote branch, the new one would otherwise track it and `git pull` would
        // pull the default branch into it.
        if base.is_some_and(|b| has(&format!("refs/remotes/{b}"))) {
            args.insert(2, "--no-track");
        }
        if let Some(b) = base {
            // A base that looks like an option would be read as one.
            if b.starts_with('-') {
                bail!("`{b}` is not a branch a worktree can start from. Pick a branch from the list.");
            }
            args.push(b);
        }
        git(&root, &args).map_err(|e| worktree_add_failed(branch, &e))?;
    }
    Ok((path, repo))
}

/// Git's refusal to add a worktree, in plain words with what to do; for a case not listed, git's
/// own last line follows the sentence.
fn worktree_add_failed(branch: &str, error: &anyhow::Error) -> anyhow::Error {
    let said = format!("{error:#}");
    if said.contains("is already checked out") || said.contains("is already used by worktree") {
        anyhow::anyhow!("Branch `{branch}` is already open in another folder, and git opens a branch in one place only. Pick another branch, or start a new worktree off it.")
    } else if said.contains("a branch named") && said.contains("already exists") {
        anyhow::anyhow!("A branch named `{branch}` already exists. Pick it from the branch list, or choose another name.")
    } else if said.contains("invalid reference") || said.contains("not a valid") {
        anyhow::anyhow!("Branch `{branch}` was not found. Fetch the repository, or pick a branch from the list.")
    } else {
        let last = said.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("").trim();
        // `git()` puts the command before git's own words; only git's words are worth reading.
        let words = last.split_once(": ").filter(|_| last.starts_with("git ")).map_or(last, |(_, said)| said);
        let reason = words.trim_start_matches("fatal: ").trim_start_matches("error: ");
        anyhow::anyhow!("Git could not make a worktree for branch `{branch}`: {reason}")
    }
}

/// Branch names a made-up one must avoid: the local branches and `origin`'s, since
/// `create_worktree` checks out an existing remote branch of the same name.
pub fn branch_names_in_use(dir: &Path) -> Vec<String> {
    const LOCAL: &str = "refs/heads/";
    const REMOTE: &str = "refs/remotes/origin/";
    git(
        dir,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads",
            "refs/remotes/origin",
        ],
    )
    .map(|s| {
        s.lines()
            .filter_map(|r| r.strip_prefix(LOCAL).or_else(|| r.strip_prefix(REMOTE)))
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

/// Commits on HEAD of `dir` that `base` doesn't have.
pub fn ahead_of(dir: &Path, base: &str) -> u32 {
    git_polled(dir, &["rev-list", "--count", &format!("{base}..HEAD")])
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

/// Lines added, lines removed and files changed in the working tree against HEAD, for the
/// sidebar's `+N -N` and the pane's `changes N`. Untracked files are not counted, as with any
/// `git diff`. `None`: not a repository, or no commit to compare with.
pub fn diff_counts(dir: &Path) -> Option<(u32, u32, u32)> {
    git_polled(dir, &["diff", "--numstat", "--no-ext-diff", "HEAD", "--"])
        .ok()
        .map(|out| parse_numstat(&out))
}

/// Sum `git diff --numstat` lines. A binary file shows `-` for both counts and adds no lines,
/// but is still a changed file.
fn parse_numstat(out: &str) -> (u32, u32, u32) {
    out.lines().filter(|line| !line.is_empty()).fold((0, 0, 0), |(added, removed, files), line| {
        let mut cols = line.split('\t');
        let count = |c: Option<&str>| c.and_then(|c| c.parse::<u32>().ok()).unwrap_or(0);
        (
            added.saturating_add(count(cols.next())),
            removed.saturating_add(count(cols.next())),
            files.saturating_add(1),
        )
    })
}

/// Read the current working-tree diff for a conversation's checkout.
pub fn conversation_diff(dir: &Path) -> Result<crate::conversation::ConversationDiff> {
    git(dir, &["rev-parse", "--show-toplevel"]).context("opening the project Git repository")?;

    let has_head = git(dir, &["rev-parse", "--verify", "HEAD"]).is_ok();
    let (untracked, omitted_files) = untracked_to_diff(dir)?;
    if has_head && untracked.len() >= UNTRACKED_BATCH_FROM {
        let patch = diff_head_with_new_files(dir, &untracked)?;
        return Ok(bounded_diff(&patch, omitted_files));
    }

    let mut patch = if has_head {
        git(
            dir,
            &[
                "diff",
                "--no-ext-diff",
                "--no-color",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "--unified=3",
                "HEAD",
                "--",
            ],
        )?
    } else {
        let staged = git(
            dir,
            &[
                "diff",
                "--no-ext-diff",
                "--no-color",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "--unified=3",
                "--cached",
                "--",
            ],
        )?;
        let unstaged = git(
            dir,
            &[
                "diff",
                "--no-ext-diff",
                "--no-color",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "--unified=3",
                "--",
            ],
        )?;
        format!("{staged}{unstaged}")
    };

    for path in &untracked {
        let output = run_untracked_diff(dir, path)
            .with_context(|| format!("reading untracked file diff for {path}"))?;
        if !patch.is_empty() && !patch.ends_with('\n') {
            patch.push('\n');
        }
        patch.push_str(&String::from_utf8_lossy(&output));
    }

    Ok(bounded_diff(&patch, omitted_files))
}

/// The untracked files worth diffing, and how many were left out (links and files too big to show).
fn untracked_to_diff(dir: &Path) -> Result<(Vec<String>, usize)> {
    let listed = git(dir, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    let mut shown = Vec::new();
    let mut omitted = 0;
    for path in listed.split('\0').filter(|path| !path.is_empty()) {
        let metadata = std::fs::symlink_metadata(dir.join(path))
            .with_context(|| format!("reading untracked file metadata for {path}"))?;
        if metadata.file_type().is_symlink() || metadata.len() > MAX_UNTRACKED_FILE_BYTES {
            omitted += 1;
        } else {
            shown.push(path.to_string());
        }
    }
    Ok((shown, omitted))
}

/// A copy of the real index that is deleted when it goes out of scope, so marking files as
/// intent-to-add never touches the one the person's own git uses.
struct ScratchIndex(PathBuf);

impl ScratchIndex {
    fn copy_of_index(dir: &Path) -> Result<Self> {
        let real = git(dir, &["rev-parse", "--git-path", "index"])?;
        let real = if Path::new(&real).is_absolute() {
            PathBuf::from(real)
        } else {
            dir.join(real)
        };
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let scratch = std::env::temp_dir().join(format!("maitty-index-{}-{nanos}", std::process::id()));
        // A repository with no index yet (nothing ever staged) starts from an empty one.
        if real.is_file() {
            std::fs::copy(&real, &scratch).context("copying the index")?;
        }
        Ok(Self(scratch))
    }

    fn git(&self, dir: &Path, args: &[&str], stdin: Option<&[u8]>) -> Result<String> {
        use std::io::Write;
        use std::process::Stdio;
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("LC_ALL", "C")
            .env("GIT_INDEX_FILE", &self.0);
        crate::proc::quiet(&mut command);
        if stdin.is_some() {
            command.stdin(Stdio::piped());
        }
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().context("running git")?;
        if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(bytes).context("sending paths to git")?;
        }
        let out = child.wait_with_output().context("running git")?;
        if !out.status.success() {
            bail!(
                "git {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }
}

impl Drop for ScratchIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The working tree against HEAD with every new file included, in one `git diff`: the new files are
/// marked intent-to-add in a scratch copy of the index, which makes git show them as added files.
fn diff_head_with_new_files(dir: &Path, untracked: &[String]) -> Result<String> {
    let index = ScratchIndex::copy_of_index(dir)?;
    let mut paths = Vec::new();
    for path in untracked {
        paths.extend_from_slice(path.as_bytes());
        paths.push(0);
    }
    index.git(
        dir,
        &["add", "--intent-to-add", "--pathspec-from-file=-", "--pathspec-file-nul"],
        Some(&paths),
    )?;
    index.git(
        dir,
        &[
            "diff",
            "--no-ext-diff",
            "--no-color",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--unified=3",
            "HEAD",
            "--",
        ],
        None,
    )
}

/// A patch as the files it touches, cut to the sizes a client is sent. `omitted_files` counts
/// files left out before it got here.
pub(super) fn bounded_diff(
    patch: &str,
    omitted_files: usize,
) -> crate::conversation::ConversationDiff {
    let mut files = parse_diff_files(patch);
    files.sort_by(|left, right| left.path.cmp(&right.path));
    let total_files = files.len() + omitted_files;
    let mut bytes = 0;
    let mut additions = 0;
    let mut deletions = 0;
    let mut shown = Vec::new();
    let mut truncated = omitted_files > 0;
    for file in files {
        let size = file.patch.len();
        if shown.len() == MAX_DIFF_FILES || bytes + size > MAX_DIFF_BYTES {
            truncated = true;
            continue;
        }
        bytes += size;
        additions += file.additions;
        deletions += file.deletions;
        shown.push(file);
    }

    crate::conversation::ConversationDiff {
        files: shown,
        additions,
        deletions,
        total_files,
        truncated,
    }
}

pub fn conversation_files(
    root: &Path,
    relative: Option<&str>,
) -> Result<Vec<crate::conversation::ConversationFileEntry>> {
    let directory = resolve_conversation_path(root, relative.unwrap_or(""))?;
    if !directory.is_dir() {
        bail!("The selected project path is not a directory");
    }
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(directory).context("reading project directory")? {
        let entry = entry.context("reading project directory entry")?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name == ".git" {
            continue;
        }
        let metadata = std::fs::symlink_metadata(entry.path()).context("reading project entry")?;
        if metadata.file_type().is_symlink() || (!metadata.is_dir() && !metadata.is_file()) {
            continue;
        }
        entries.push(crate::conversation::ConversationFileEntry {
            name: name.to_string(),
            is_directory: metadata.is_dir(),
        });
        if entries.len() > MAX_FILE_BROWSER_ENTRIES {
            bail!("This folder has too many entries to show safely");
        }
    }
    entries.sort_by(|left, right| {
        right
            .is_directory
            .cmp(&left.is_directory)
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(entries)
}

pub fn conversation_file(root: &Path, relative: &str) -> Result<String> {
    let path = resolve_conversation_path(root, relative)?
        .canonicalize()
        .context("resolving project file")?;
    let metadata = std::fs::metadata(&path).context("reading project file metadata")?;
    if !metadata.is_file() {
        bail!("The selected project path is not a file");
    }
    if metadata.len() > MAX_FILE_BROWSER_BYTES {
        bail!("This file is too large to preview");
    }
    let content = std::fs::read(path).context("reading project file")?;
    String::from_utf8(content).context("The selected file is not UTF-8 text")
}

/// A file's version: its length and an FNV-1a hash of its bytes, as one opaque word. A save names
/// the version it read, so a file an agent changed since is noticed (a touch that changes no byte is not).
pub fn file_version(bytes: &[u8]) -> String {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    let hash = bytes.iter().fold(OFFSET, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(PRIME));
    format!("{}-{hash:016x}", bytes.len())
}

/// A project file's text with the version of the bytes it was read from.
pub fn conversation_file_stamped(root: &Path, relative: &str) -> Result<(String, String)> {
    let path = resolve_conversation_path(root, relative)?
        .canonicalize()
        .context("resolving project file")?;
    let metadata = std::fs::metadata(&path).context("reading project file metadata")?;
    if !metadata.is_file() {
        bail!("The selected project path is not a file");
    }
    if metadata.len() > MAX_FILE_BROWSER_BYTES {
        bail!("This file is too large to preview");
    }
    let bytes = std::fs::read(path).context("reading project file")?;
    let version = file_version(&bytes);
    let text = String::from_utf8(bytes).context("The selected file is not UTF-8 text")?;
    Ok((text, version))
}

/// How a save ended when it did not fail: written (with the new version), or refused because the
/// file is no longer what the editor read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    Written(String),
    ChangedOnDisk,
}

/// Replaces an existing project file's text (see `repo::write_file`). Nothing is created: a path that is
/// not already a regular file is refused, so a typo cannot make a new file.
pub fn conversation_write(root: &Path, relative: &str, contents: &str) -> Result<()> {
    conversation_save(root, relative, contents, None).map(|_| ())
}

/// `conversation_write`, but with `expect` set the file must still have that version: the bytes on
/// disk are compared just before the swap, and a different version is `ChangedOnDisk`, nothing written.
/// (A change in the instant between that check and the swap is not caught: no lock is held on files an
/// agent edits.)
pub fn conversation_save(root: &Path, relative: &str, contents: &str, expect: Option<&str>) -> Result<Saved> {
    use std::io::Write;
    use std::path::Component;

    if Path::new(relative).components().next() == Some(Component::Normal(".git".as_ref())) {
        bail!("Files under .git are not edited here");
    }
    if contents.len() as u64 > MAX_FILE_BROWSER_BYTES {
        bail!("This text is too large to save here");
    }
    let path = resolve_conversation_path(root, relative)?;
    let metadata = std::fs::symlink_metadata(&path).context("That file is not there")?;
    if !metadata.is_file() {
        bail!("The selected project path is not a file");
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .context("The project path is invalid")?;
    let staged = path.with_file_name(format!(".{name}.{}.saving", std::process::id()));
    let unchanged = || -> std::io::Result<bool> {
        match expect {
            None => Ok(true),
            Some(version) => Ok(file_version(&std::fs::read(&path)?) == version),
        }
    };
    let written = (|| -> std::io::Result<bool> {
        let mut file = std::fs::File::create(&staged)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        std::fs::set_permissions(&staged, metadata.permissions())?;
        if !unchanged()? {
            return Ok(false);
        }
        std::fs::rename(&staged, &path)?;
        Ok(true)
    })();
    match written {
        Ok(true) => Ok(Saved::Written(file_version(contents.as_bytes()))),
        Ok(false) => {
            let _ = std::fs::remove_file(&staged);
            Ok(Saved::ChangedOnDisk)
        }
        Err(error) => {
            let _ = std::fs::remove_file(&staged);
            Err(error).context("saving the file")
        }
    }
}

pub(super) fn resolve_conversation_path(root: &Path, relative: &str) -> Result<PathBuf> {
    use std::path::Component;

    let root = root
        .canonicalize()
        .context("opening the conversation project")?;
    let relative = Path::new(relative);
    if relative.is_absolute()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        bail!("The project path is invalid");
    }

    let mut path = root.clone();
    for component in relative.components() {
        let Component::Normal(name) = component else {
            unreachable!()
        };
        path.push(name);
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            // Moved or deleted since the tree was listed: said in words, not as the system's error.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                bail!("{} is no longer there: it was moved or deleted. Refresh the file list.", relative.display())
            }
            Err(error) => return Err(error).context("reading project path"),
        };
        if metadata.file_type().is_symlink() {
            bail!("Symbolic links cannot be opened in the file browser");
        }
    }
    if !path.starts_with(&root) {
        bail!("The project path is outside the conversation checkout");
    }
    Ok(path)
}

fn run_untracked_diff(dir: &Path, path: &str) -> Result<Vec<u8>> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args([
            "diff",
            "--no-index",
            "--no-ext-diff",
            "--no-color",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--unified=3",
            "--",
            "/dev/null",
            path,
        ])
        .env("LC_ALL", "C");
    crate::proc::quiet(&mut command);
    let Output {
        status,
        stdout,
        stderr,
    } = command
        .output()
        .context("running git diff for an untracked file")?;
    if !status.success() && status.code() != Some(1) {
        bail!(
            "git diff for untracked file failed: {}",
            String::from_utf8_lossy(&stderr).trim()
        );
    }
    Ok(stdout)
}

fn parse_diff_files(diff: &str) -> Vec<crate::conversation::ConversationDiffFile> {
    let mut files = Vec::new();
    let mut path = None;
    let mut patch = String::new();
    for line in diff.split_inclusive('\n') {
        if let Some(header) = line.strip_prefix("diff --git ") {
            if let Some(file) = finish_diff_file(path.take(), std::mem::take(&mut patch)) {
                files.push(file);
            }
            path = header
                .split_once(" b/")
                .map(|(_, path)| path.trim_end_matches('\n').to_owned());
        } else if let Some(header) = line.strip_prefix("diff --cc ") {
            if let Some(file) = finish_diff_file(path.take(), std::mem::take(&mut patch)) {
                files.push(file);
            }
            path = Some(header.trim_end_matches('\n').to_owned());
        }
        patch.push_str(line);
    }
    if let Some(file) = finish_diff_file(path, patch) {
        files.push(file);
    }
    files
}

fn finish_diff_file(
    path: Option<String>,
    patch: String,
) -> Option<crate::conversation::ConversationDiffFile> {
    let path = path?;
    if patch.is_empty() {
        return None;
    }
    let additions = patch
        .lines()
        .filter(|line| line.starts_with('+') && !line.starts_with("+++"))
        .count();
    let deletions = patch
        .lines()
        .filter(|line| line.starts_with('-') && !line.starts_with("---"))
        .count();
    let binary = patch.lines().any(|line| line.starts_with("Binary files "));
    Some(crate::conversation::ConversationDiffFile {
        path,
        additions,
        deletions,
        patch,
        binary,
    })
}

/// The branch a checkout is on (None when detached).
pub fn branch_of(dir: &Path) -> Option<String> {
    git(dir, &["rev-parse", "--abbrev-ref", "HEAD"])
        .ok()
        .map(|b| b.trim().to_string())
        .filter(|b| b != "HEAD")
}

/// Delete `branch` if it's merged (`git branch -d` refuses otherwise). Whether it went.
pub fn delete_if_merged(repo: &Path, branch: &str) -> bool {
    !branch.starts_with('-') && git(repo, &["branch", "-d", branch]).is_ok()
}

/// Remove a linked worktree (and optionally its branch). Retries briefly: on Windows the
/// panes' processes may still hold the directory for a moment after being killed.
pub fn remove_worktree(path: &Path, force: bool, delete_branch: bool) -> Result<()> {
    let common = abs(path, &git(path, &["rev-parse", "--git-common-dir"])?);
    let root = repo_root_of_common(&common).context("finding the repository root")?;
    let branch = git(path, &["rev-parse", "--abbrev-ref", "HEAD"])
        .ok()
        .filter(|b| b != "HEAD");
    if root.canonicalize().ok() == path.canonicalize().ok() {
        bail!("This is the project's main folder, not a worktree, so it is not removed. Only worktrees can be removed.");
    }
    let p = path.to_string_lossy().into_owned();
    let mut args = vec!["worktree", "remove", &p];
    if force {
        args.push("--force");
    }
    let mut last = None;
    for _ in 0..10 {
        match git(&root, &args) {
            Ok(_) => {
                // Tidy the folder that held it (`<project>`, or the old `<repo>-worktrees`) once its
                // last worktree is gone.
                if let Some(parent) = path.parent() {
                    worktree_path::tidy(parent);
                }
                if delete_branch && let Some(b) = branch {
                    git(&root, &["branch", "-D", &b])?;
                }
                return Ok(());
            }
            Err(e) if e.to_string().contains("modified or untracked") => return Err(e),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    Err(last.unwrap_or_else(|| {
        anyhow::anyhow!("Git could not remove the worktree. Close anything still using that folder, then try again.")
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numstat_lines_add_up_and_a_binary_file_counts_for_nothing() {
        assert_eq!(parse_numstat(""), (0, 0, 0));
        assert_eq!(parse_numstat("3\t1\tsrc/a.rs\n10\t0\tb.rs"), (13, 1, 2));
        assert_eq!(parse_numstat("-\t-\timage.png\n2\t2\tc.rs"), (2, 2, 2));
    }

    fn git_at(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git should run");
        assert!(
            output.status.success(),
            "git command failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn diff_counts_count_tracked_changes_only_and_say_nothing_outside_a_repository() {
        let repository = crate::daemon::persist::scratch_dir();
        std::fs::create_dir_all(repository.path()).expect("repository directory");
        assert_eq!(diff_counts(repository.path()), None);
        git_at(repository.path(), &["init", "--quiet"]);
        git_at(repository.path(), &["config", "user.name", "Test User"]);
        git_at(
            repository.path(),
            &["config", "user.email", "test@example.invalid"],
        );
        std::fs::write(repository.path().join("a.txt"), "one\ntwo\n").expect("file");
        git_at(repository.path(), &["add", "--all"]);
        git_at(repository.path(), &["commit", "--quiet", "-m", "baseline"]);
        assert_eq!(diff_counts(repository.path()), Some((0, 0, 0)));

        std::fs::write(repository.path().join("a.txt"), "one\nthree\nfour\n").expect("edit");
        std::fs::write(repository.path().join("untracked.txt"), "x\n").expect("untracked");
        assert_eq!(diff_counts(repository.path()), Some((2, 1, 1)));
    }

    #[test]
    fn conversation_diff_includes_tracked_and_untracked_changes_but_not_ignored_files() {
        let repository = crate::daemon::persist::scratch_dir();
        std::fs::create_dir_all(repository.path()).expect("repository directory");
        git_at(repository.path(), &["init", "--quiet"]);
        // Many users set diff.mnemonicPrefix (c/ and w/ instead of a/ and b/); the diff must not depend on it.
        git_at(
            repository.path(),
            &["config", "diff.mnemonicPrefix", "true"],
        );
        git_at(repository.path(), &["config", "user.name", "Test User"]);
        git_at(
            repository.path(),
            &["config", "user.email", "test@example.invalid"],
        );
        std::fs::write(repository.path().join(".gitignore"), "ignored.txt\n").expect("ignore file");
        std::fs::write(repository.path().join("tracked.txt"), "before\nsame\n")
            .expect("tracked file");
        git_at(repository.path(), &["add", "--all"]);
        git_at(repository.path(), &["commit", "--quiet", "-m", "baseline"]);

        std::fs::write(repository.path().join("tracked.txt"), "after\nsame\n")
            .expect("changed tracked file");
        std::fs::write(repository.path().join("new.txt"), "untracked\n").expect("untracked file");
        std::fs::write(repository.path().join("ignored.txt"), "ignored\n").expect("ignored file");

        let diff = conversation_diff(repository.path()).expect("working tree diff");
        assert_eq!(diff.total_files, 2);
        assert_eq!((diff.additions, diff.deletions), (2, 1));
        assert!(!diff.truncated);
        assert_eq!(
            diff.files
                .iter()
                .map(|file| file.path.as_str())
                .collect::<Vec<_>>(),
            ["new.txt", "tracked.txt"]
        );
    }

    #[test]
    fn many_new_files_are_diffed_together_and_leave_the_real_index_alone() {
        let repository = crate::daemon::persist::scratch_dir();
        std::fs::create_dir_all(repository.path()).expect("repository directory");
        git_at(repository.path(), &["init", "--quiet"]);
        git_at(repository.path(), &["config", "user.name", "Test User"]);
        git_at(repository.path(), &["config", "user.email", "test@example.invalid"]);
        std::fs::write(repository.path().join(".gitignore"), "ignored.txt
").expect("ignore file");
        std::fs::write(repository.path().join("tracked.txt"), "before
").expect("tracked file");
        git_at(repository.path(), &["add", "--all"]);
        git_at(repository.path(), &["commit", "--quiet", "-m", "baseline"]);

        std::fs::write(repository.path().join("tracked.txt"), "after
").expect("edit");
        std::fs::write(repository.path().join("ignored.txt"), "ignored
").expect("ignored file");
        std::fs::create_dir_all(repository.path().join("src/deep")).expect("folders");
        let new_files = ["a.txt", "b.txt", "with space.txt", "src/c.txt", "src/deep/d.txt", "e.txt"];
        for name in new_files {
            std::fs::write(repository.path().join(name), "one
two
").expect("new file");
        }
        assert!(new_files.len() >= UNTRACKED_BATCH_FROM);
        let status_before = git(repository.path(), &["status", "--porcelain"]).expect("status");

        let diff = conversation_diff(repository.path()).expect("working tree diff");

        let mut expected: Vec<&str> = new_files.to_vec();
        expected.push("tracked.txt");
        expected.sort_unstable();
        assert_eq!(
            diff.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(),
            expected
        );
        assert_eq!(diff.total_files, 7);
        assert_eq!((diff.additions, diff.deletions), (13, 1));
        assert!(diff.files.iter().all(|file| !file.patch.is_empty()));
        assert_eq!(
            git(repository.path(), &["status", "--porcelain"]).expect("status"),
            status_before,
            "the new files must still be untracked, not marked in the person's index"
        );
    }

    #[test]
    fn conversation_file_browser_lists_and_reads_only_relative_project_files() {
        let project = crate::daemon::persist::scratch_dir();
        std::fs::create_dir_all(project.path().join("src")).expect("project directories");
        std::fs::write(project.path().join("README.md"), "project notes\n").expect("project file");
        std::fs::write(project.path().join("src/lib.rs"), "pub fn ready() {}\n")
            .expect("source file");
        std::fs::create_dir(project.path().join(".git")).expect("git metadata directory");

        let entries = conversation_files(project.path(), None).expect("project entries");
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["src", "README.md"]
        );
        assert_eq!(
            conversation_file(project.path(), "src/lib.rs").expect("file contents"),
            "pub fn ready() {}\n"
        );
        assert!(conversation_file(project.path(), "../outside.txt").is_err());
        assert!(conversation_file(project.path(), "").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn conversation_file_browser_refuses_symbolic_links() {
        let project = crate::daemon::persist::scratch_dir();
        let outside = crate::daemon::persist::scratch_dir();
        std::fs::create_dir_all(project.path()).expect("project directory");
        std::fs::create_dir_all(outside.path()).expect("outside directory");
        std::fs::write(outside.path().join("secret.txt"), "private\n").expect("outside file");
        std::os::unix::fs::symlink(outside.path(), project.path().join("linked"))
            .expect("symbolic link");

        assert!(
            conversation_files(project.path(), None)
                .expect("entries")
                .is_empty()
        );
        assert!(conversation_file(project.path(), "linked/secret.txt").is_err());
    }

    #[test]
    fn branch_names_in_use_counts_local_and_origin_branches_but_not_other_refs() {
        let repository = crate::daemon::persist::scratch_dir();
        std::fs::create_dir_all(repository.path()).expect("repository directory");
        let at = repository.path();
        git_at(at, &["init", "--quiet"]);
        git_at(at, &["config", "user.name", "Test User"]);
        git_at(at, &["config", "user.email", "test@example.invalid"]);
        git_at(at, &["commit", "--quiet", "--allow-empty", "-m", "first"]);
        git_at(at, &["branch", "feat/local"]);
        git_at(
            at,
            &["update-ref", "refs/remotes/origin/swift-lynx", "HEAD"],
        );
        git_at(at, &["update-ref", "refs/remotes/upstream/other", "HEAD"]);
        git_at(at, &["tag", "v1"]);

        let names = branch_names_in_use(at);

        assert!(names.contains(&"feat/local".to_string()), "{names:?}");
        assert!(names.contains(&"swift-lynx".to_string()), "{names:?}");
        assert!(!names.contains(&"other".to_string()), "{names:?}");
        assert!(!names.contains(&"v1".to_string()), "{names:?}");
    }

    fn head_of(dir: &Path) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .expect("git should run");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn a_worktree_with_a_base_starts_fresh_instead_of_reusing_an_origin_branch_of_that_name() {
        let tmp = crate::daemon::persist::scratch_dir();
        let repo = tmp.path().join("shop");
        std::fs::create_dir_all(&repo).expect("repository directory");
        git_at(&repo, &["init", "--quiet"]);
        git_at(&repo, &["config", "user.name", "Test User"]);
        git_at(&repo, &["config", "user.email", "test@example.invalid"]);
        git_at(&repo, &["remote", "add", "origin", "https://example.invalid/shop.git"]);
        git_at(&repo, &["commit", "--quiet", "--allow-empty", "-m", "old"]);
        let old = head_of(&repo);
        git_at(&repo, &["update-ref", "refs/remotes/origin/swift-lynx", "HEAD"]);
        git_at(&repo, &["commit", "--quiet", "--allow-empty", "-m", "new"]);
        let new = head_of(&repo);
        let template = "{repo_parent}/{repo}-worktrees/{branch}";

        let (reused, _) = create_worktree(&repo, "swift-lynx", None, template).expect("worktree");
        assert_eq!(head_of(&reused), old, "no base: the old origin branch is checked out");
        git_at(&repo, &["worktree", "remove", "--force", reused.to_str().expect("path")]);
        git_at(&repo, &["branch", "-D", "swift-lynx"]);

        let (fresh, _) = create_worktree(&repo, "swift-lynx", Some("HEAD"), template).expect("worktree");
        assert_eq!(head_of(&fresh), new, "a base: a new branch from the current checkout");
    }
}

#[cfg(test)]
mod central_worktrees {
    use super::*;

    const CENTRAL: &str = "{home}/.maiker/worktrees/{project}/{branch}";

    fn repo_named(parent: &Path, name: &str) -> PathBuf {
        let repo = parent.join(name);
        std::fs::create_dir_all(&repo).expect("repository directory");
        for args in [
            vec!["init", "--quiet"],
            vec!["config", "user.name", "Test User"],
            vec!["config", "user.email", "test@example.invalid"],
            vec!["commit", "--quiet", "--allow-empty", "-m", "first"],
        ] {
            let out = Command::new("git").arg("-C").arg(&repo).args(&args).output().expect("git should run");
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        }
        repo
    }

    #[test]
    fn a_worktree_is_made_under_home_by_project_and_removed_with_its_folder() {
        let tmp = crate::daemon::persist::scratch_dir();
        let home = tmp.path().join("home");
        let repo = repo_named(&tmp.path().join("code"), "shop");

        let (path, name) = create_worktree_in(&repo, "fix-login", None, CENTRAL, Some(&home)).expect("worktree");
        assert_eq!(name, "shop");
        assert_eq!(path, home.join(".maiker").join("worktrees").join("shop").join("fix-login"));
        assert!(path.join(".git").exists(), "a real checkout");
        assert!(
            list_worktrees(&repo).expect("list").iter().any(|w| w.path.canonicalize().ok() == path.canonicalize().ok()),
            "git lists it, so merge, remove and tidy find it"
        );

        remove_worktree(&path, false, true).expect("remove");
        assert!(!home.join(".maiker").join("worktrees").join("shop").exists(), "the project folder goes with its last worktree");
    }

    #[test]
    fn two_repositories_with_one_folder_name_keep_separate_project_folders() {
        let tmp = crate::daemon::persist::scratch_dir();
        let home = tmp.path().join("home");
        let first = repo_named(&tmp.path().join("a"), "shop");
        let second = repo_named(&tmp.path().join("b"), "shop");

        let (one, _) = create_worktree_in(&first, "x", None, CENTRAL, Some(&home)).expect("first");
        let (two, _) = create_worktree_in(&second, "x", None, CENTRAL, Some(&home)).expect("second");
        assert_ne!(one.parent(), two.parent(), "{one:?} {two:?}");
        assert!(two.parent().and_then(Path::file_name).is_some_and(|n| n.to_string_lossy().starts_with("shop-")));
        let (again, _) = create_worktree_in(&first, "y", None, CENTRAL, Some(&home)).expect("first again");
        assert_eq!(again.parent(), one.parent(), "the first repository keeps its folder");
    }

    #[test]
    fn a_worktree_made_next_to_the_repository_is_still_listed_and_removed() {
        let tmp = crate::daemon::persist::scratch_dir();
        let repo = repo_named(tmp.path(), "shop");
        let (old, _) = create_worktree_in(&repo, "old-one", None, "{repo_parent}/{repo}-worktrees/{branch}", None).expect("worktree");
        // Compared as resolved paths: Windows may hand the temp folder back in its short 8.3 form.
        assert_eq!(old.canonicalize().ok(), tmp.path().join("shop-worktrees").join("old-one").canonicalize().ok());
        assert!(list_worktrees(&repo).expect("list").iter().any(|w| w.path.canonicalize().ok() == old.canonicalize().ok()));
        remove_worktree(&old, false, true).expect("remove");
        assert!(!tmp.path().join("shop-worktrees").exists());
    }
}
