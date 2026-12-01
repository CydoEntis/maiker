//! Worktrees: making and trusting them, spares kept warm, hooks, cleanup.

use super::*;
use crate::brand::APP_COMMAND;

/// The repository a folder belongs to: its main checkout (worktrees resolve to the repo
/// they were made from). `None` outside git.
pub(super) fn repo_of(dir: &std::path::Path) -> Option<PathBuf> {
    let top = dir.ancestors().find(|a| a.join(".git").exists())?;
    let dot = top.join(".git");
    if dot.is_dir() {
        return Some(top.to_path_buf());
    }
    // A linked worktree: ".git" is a file "gitdir: <main>/.git/worktrees/<name>".
    let text = std::fs::read_to_string(&dot).ok()?;
    let gitdir = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    let main_git = gitdir
        .ancestors()
        .find(|a| a.file_name().is_some_and(|n| n == ".git"))?;
    main_git.parent().map(|p| p.to_path_buf())
}

/// Where the spare worktree is noted, so one left behind by a crash is cleaned up.
pub(super) fn spare_file() -> PathBuf {
    let label =
        maitty_shared::brand::env_var("SOCKET").unwrap_or_else(|_| "default".into());
    crate::config::data_dir().join(format!("spare-{label}.txt"))
}

pub(super) fn save_spare(path: Option<&std::path::Path>) {
    if cfg!(test) {
        return;
    }
    match path {
        Some(p) => {
            let _ = std::fs::write(spare_file(), p.to_string_lossy().as_bytes());
        }
        None => {
            let _ = std::fs::remove_file(spare_file());
        }
    }
}

/// Remove a spare worktree and its branch (it was never used, so nothing is lost).
pub(super) fn drop_spare_dir(path: &std::path::Path) {
    let branch = crate::gitfs::head(path).map(|h| h.branch);
    let repo = crate::gitfs::head(path).map(|h| h.main_root);
    let _ = git::remove_worktree(path, true, false);
    if let (Some(repo), Some(b)) = (repo, branch.filter(|b| b.starts_with("spare-"))) {
        let _ = std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["branch", "-D", &b])
            .output();
    }
}

/// Claude asks "do you trust this folder?" for every new folder, and every new worktree is
/// one. A worktree of a repo you already trust is trusted the same way (never otherwise).
pub(super) fn trust_like_repo(repo: &std::path::Path, worktree: &std::path::Path) {
    if let Some(home) = directories::BaseDirs::new() {
        trust_in(&home.home_dir().join(".claude.json"), repo, worktree);
    }
}

/// Make a worktree and trust it like its repo, both on the calling (background) thread:
/// Claude's file can be megabytes, and the trust must be in place before an agent starts
/// there.
pub(super) fn create_trusted_worktree(
    dir: &std::path::Path,
    branch: &str,
    base: Option<&str>,
    template: &str,
    from_default: bool,
) -> Result<(PathBuf, String), String> {
    // A base the caller named wins; `from_default` only fills in for one it did not.
    let default = base
        .is_none()
        .then_some(from_default)
        .filter(|on| *on)
        .and_then(|_| crate::gitfs::head(dir))
        .and_then(|h| git::default_base(&h.main_root));
    let base = base.or(default.as_deref());
    let made = git::create_worktree(dir, branch, base, template).map_err(|e| format!("{e:#}"))?;
    if let Some(h) = crate::gitfs::head(&made.0) {
        trust_like_repo(&h.main_root, &made.0);
    }
    Ok(made)
}

/// One recreation at a time: two sends to the same deleted folder would otherwise both prune
/// and add, and the second `add` would fail on the folder the first just made.
static RECREATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Make the deleted folder of a chat's worktree again from its branch, on the calling
/// (background) thread. Git still lists the missing folder, so it is pruned first; a branch that
/// is gone too is named, not guessed at.
///
/// `git worktree prune` is repository-wide: it also drops the records of other worktrees whose
/// folders are missing. That is acceptable because it only forgets bookkeeping for folders that
/// do not exist (no branch or commit is touched), and git would do the same on its own at the
/// next `git gc`.
pub(super) fn recreate_worktree(
    main: &std::path::Path,
    folder: &std::path::Path,
    branch: &str,
) -> anyhow::Result<()> {
    use anyhow::Context;
    // git on Windows cannot make a folder from a `\\?\` verbatim path, which a canonicalised
    // path carries; hand it the plain spelling.
    let (main, folder) = (super::clean_path(main.to_path_buf()), super::clean_path(folder.to_path_buf()));
    let (main, folder) = (main.as_path(), folder.as_path());
    let _one_at_a_time = RECREATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // Another send may have made it while this one waited for the lock.
    if folder.is_dir() {
        return Ok(());
    }
    if !main.is_dir() {
        anyhow::bail!("The repository at {} is gone, so the worktree for branch `{branch}` cannot be made again", main.display());
    }
    git::git(main, &["worktree", "prune"]).context("Pruning the missing worktree")?;
    if git::git(main, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_err() {
        anyhow::bail!("The branch `{branch}` of this chat's worktree no longer exists, so its folder cannot be made again");
    }
    let place = folder.to_str().context("The worktree folder's name is not text")?;
    git::git(main, &["worktree", "add", "--", place, branch])
        .with_context(|| format!("Making the worktree for branch `{branch}` again"))?;
    trust_like_repo(main, folder);
    Ok(())
}

/// A worktree of `project` for the new chat page's `branch`. Git checks a branch out in one place
/// only, so a branch that is already checked out (`dev` in the main checkout, or another chat's
/// worktree) gets a new branch cut from it under a made-up name: any number of chats can work off
/// `dev` side by side. A branch checked out nowhere is checked out itself, and an unknown name is
/// a new branch, as before.
pub(super) fn branch_worktree(
    project: &std::path::Path,
    branch: &str,
    base: Option<&str>,
    template: &str,
    from_default: bool,
) -> Result<(PathBuf, String), String> {
    let root = crate::gitfs::head(project).map_or_else(|| project.to_path_buf(), |h| h.main_root);
    // Asked for a copy of `base`: a new branch cut from it, whether or not `base` is free. A
    // branch only on the remote is named by its remote ref, which is all git can start from.
    if let Some(base) = base {
        let has = |r: &str| git::git(&root, &["show-ref", "--verify", "--quiet", r]).is_ok();
        let remote = format!("origin/{base}");
        let from = if !has(&format!("refs/heads/{base}")) && has(&format!("refs/remotes/{remote}")) {
            remote.as_str()
        } else {
            base
        };
        return create_trusted_worktree(project, branch, Some(from), template, from_default);
    }
    match base_for_busy_branch(&root, branch) {
        Some(base) => {
            let taken = git::branch_names_in_use(&root);
            let new = made_up_branch(&taken, seconds_now());
            create_trusted_worktree(project, &new, Some(&base), template, from_default)
        }
        None => create_trusted_worktree(project, branch, None, template, from_default),
    }
}

/// What to start a new branch from when `branch` cannot be checked out again: the branch itself
/// while a worktree has it checked out, else `None`. Only a local branch can be checked out twice
/// over, so a remote-only one is never busy.
pub(super) fn base_for_busy_branch(root: &std::path::Path, branch: &str) -> Option<String> {
    let listed = git::git(root, &["worktree", "list", "--porcelain"]).ok()?;
    let wanted = format!("branch refs/heads/{branch}");
    listed.lines().any(|line| line == wanted).then(|| branch.to_string())
}

fn seconds_now() -> usize {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as usize)
        .unwrap_or(0)
}

/// The first of `WT_NAMES`, counting on from `seed`, that is not in `taken`; with all of them
/// taken, one with a number added.
pub(super) fn made_up_branch(taken: &[String], seed: usize) -> String {
    let names = crate::gitfs::WT_NAMES;
    (0..names.len())
        .map(|i| names[(seed + i) % names.len()].to_string())
        .find(|b| !taken.contains(b))
        .unwrap_or_else(|| format!("{}-{}", names[seed % names.len()], seed % 1000))
}

/// A new worktree for an agent about to start in `dir`, a folder of the repo's main
/// checkout, on a made-up branch. Returns the folder to start in: the same subfolder of the
/// new worktree.
pub(super) fn agent_worktree(
    dir: &std::path::Path,
    template: &str,
    from_default: bool,
) -> Result<PathBuf, String> {
    let head = crate::gitfs::head(dir).ok_or("not in a git repository")?;
    let taken = git::branch_names_in_use(&head.main_root);
    let branch = made_up_branch(&taken, seconds_now());
    let (path, _) = create_trusted_worktree(&head.main_root, &branch, None, template, from_default)?;
    let sub = dir
        .strip_prefix(&head.top)
        .ok()
        .map(|s| path.join(s))
        .filter(|p| p.is_dir());
    Ok(sub.unwrap_or(path))
}

/// Worktrees can be made at once (two chats started together); each trust is a read, change
/// and swap of the same file, so one at a time in this process, or the later swap drops the
/// earlier trust.
static TRUST_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn trust_in(file: &std::path::Path, repo: &std::path::Path, worktree: &std::path::Path) {
    // A panic while holding it left no half-written file (the swap is a rename), so go on.
    let _one_at_a_time = TRUST_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Claude rewrites this file too: if it changed while we worked, start again from its
    // version rather than replace it.
    for _ in 0..3 {
        match trust_once(file, repo, worktree) {
            Trust::Raced => continue,
            Trust::Done => return,
        }
    }
    tracing::warn!(
        "{} kept changing; didn't mark {} trusted",
        file.display(),
        worktree.display()
    );
}

pub(super) enum Trust {
    Done,
    /// The file changed between reading it and swapping ours in.
    Raced,
}

pub(super) fn trust_once(
    file: &std::path::Path,
    repo: &std::path::Path,
    worktree: &std::path::Path,
) -> Trust {
    let file = file.to_path_buf();
    let Ok(text) = std::fs::read_to_string(&file) else {
        return Trust::Done;
    };
    let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Trust::Done;
    };
    let key = |p: &std::path::Path| {
        p.to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string()
    };
    let projects = v.get("projects");
    let trusted = |k: &str| {
        projects
            .and_then(|p| p.get(k))
            .and_then(|e| e.get("hasTrustDialogAccepted"))
            .and_then(|b| b.as_bool())
            == Some(true)
    };
    let (rk, wk) = (key(repo), key(worktree));
    // Claude's keys may differ in the drive letter's case.
    let repo_ok = trusted(&rk)
        || projects.and_then(|p| p.as_object()).is_some_and(|m| {
            m.iter().any(|(k, e)| {
                k.eq_ignore_ascii_case(&rk)
                    && e.get("hasTrustDialogAccepted").and_then(|b| b.as_bool()) == Some(true)
            })
        });
    if !repo_ok || trusted(&wk) {
        return Trust::Done;
    }
    let Some(map) = v.get_mut("projects").and_then(|p| p.as_object_mut()) else {
        return Trust::Done;
    };
    let entry = map.entry(wk).or_insert_with(|| serde_json::json!({}));
    if let Some(o) = entry.as_object_mut() {
        o.insert(
            "hasTrustDialogAccepted".into(),
            serde_json::Value::Bool(true),
        );
    }
    // Write beside and swap, so a reader never sees half a file; check it's still the
    // version we read right before swapping.
    let Ok(s) = serde_json::to_string_pretty(&v) else {
        return Trust::Done;
    };
    let staged = match crate::config::Staged::beside(&file, s) {
        Ok(staged) => staged,
        Err(e) => {
            tracing::warn!("couldn't update {}: {e}", file.display());
            return Trust::Done;
        }
    };
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
        return Trust::Raced;
    }
    if let Err(e) = staged.swap_in() {
        tracing::warn!("couldn't update {}: {e}", file.display());
    }
    Trust::Done
}

/// Claude files conversations under `~/.claude/projects/<folder slug>/<session>.jsonl`, the
/// slug being the folder with every non-alphanumeric character as `-`. Put a copy where a
/// resume in `dest` will look.
pub(super) fn copy_claude_transcript(src: &std::path::Path, session: &str, dest: &std::path::Path) {
    let Some(projects) = src.parent().and_then(|p| p.parent()) else {
        return;
    };
    let dir = projects.join(super::claude_transcript::folder_slug(dest));
    let to = dir.join(format!("{session}.jsonl"));
    if !to.exists() && std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::copy(src, &to);
    }
}

/// A worktree to remove in a clean-up: the folder it was asked for by, its top folder, and
/// whether to go ahead with uncommitted changes in it. The asked folder is what the answer names,
/// so the client finds its own row in it.
#[derive(Debug)]
pub(crate) struct TidyGo {
    pub asked: PathBuf,
    pub top: PathBuf,
    pub force: bool,
}

/// One that stays: the folder it was asked for by, its name, and why.
#[derive(Debug)]
pub(crate) struct TidyStay {
    pub asked: PathBuf,
    pub name: String,
    pub why: String,
}

/// One that went: the folder it was asked for by, and whether its merged branch went too.
#[derive(Debug)]
pub(crate) struct TidyGone {
    pub asked: PathBuf,
    pub branch_went: bool,
}

impl Daemon {
    /// Heuristic statuses for agents without hooks, and "seen" bookkeeping for everyone.
    /// Whether the spare can be what `cmd` asks for in `repo`: the same agent, with at most a
    /// task after it (returned, unquoted; empty for none).
    pub(super) fn spare_fits(&self, repo: &std::path::Path, cmd: &str) -> Option<String> {
        let warm = self.cfg.worktree.prewarm.trim();
        let (spare_repo, _, term) = self.spare.as_ref()?;
        if warm.is_empty() || !same_path(spare_repo, repo) || !self.terms.contains_key(term) {
            return None;
        }
        let cmd = cmd.trim();
        if cmd == warm {
            return Some(String::new());
        }
        let rest = cmd.strip_prefix(warm)?.strip_prefix(' ')?;
        // Only a task after the agent: undo the shell quoting and check it quotes back.
        let inner = rest.strip_prefix('\'')?.strip_suffix('\'')?;
        let task = inner.replace("''", "'").replace("'\\''", "'");
        (self.cfg.quote_for_shell(&task) == rest).then_some(task)
    }

    /// Get a spare ready in `repo`, if prewarming is on and there isn't one there already.
    pub(super) fn prewarm(&mut self, repo: PathBuf) {
        if self.cfg.worktree.prewarm.trim().is_empty() || self.spare_making {
            return;
        }
        if let Some((r, path, term)) = self.spare.take() {
            if same_path(&r, &repo) && self.terms.contains_key(&term) {
                self.spare = Some((r, path, term));
                return;
            }
            // Warm for the repo you're using now instead.
            self.close_term(term);
            let p = path.clone();
            tokio::task::spawn_blocking(move || drop_spare_dir(&p));
        }
        self.spare_making = true;
        let template = self.cfg.worktree.dir.clone();
        let from_default = self.cfg.worktree.base_on_default;
        let tx = self.tx.clone();
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let name = format!("spare-{:04x}", n & 0xffff);
        tokio::task::spawn_blocking(move || {
            let result = create_trusted_worktree(&repo, &name, None, &template, from_default);
            let _ = tx.blocking_send(Ev::SpareMade(repo, result));
        });
    }

    /// [`hook_job`] for a worktree just made.
    pub(super) fn creation_hook(&self, dir: &std::path::Path) -> Option<impl FnOnce() -> String + Send + 'static + use<>> {
        hook_job(dir, true, self.cfg.shell_command())
    }

    /// Run a worktree hook in the background and say how it went.
    pub(super) fn worktree_hook(&self, dir: &std::path::Path, create: bool) {
        let (dir, shell, tx) = (dir.to_path_buf(), self.cfg.shell_command(), self.tx.clone());
        tokio::task::spawn_blocking(move || {
            if let Some(job) = hook_job(&dir, create, shell) {
                let _ = tx.blocking_send(Ev::HookRan(job()));
            }
        });
    }

    /// The linked worktrees these terminals are in.
    pub(super) fn worktrees_of(&self, terms: &[TermId]) -> Vec<PathBuf> {
        terms
            .iter()
            .filter_map(|t| self.terms.get(t))
            .filter_map(|t| t.head.as_ref().filter(|h| h.linked).map(|h| h.top.clone()))
            .collect()
    }

    /// Now and then: forget the app-made worktrees whose folder is gone. Nothing is removed
    /// here; a folder goes only when you close its last pane or tick it in the clean-up list.
    pub(super) fn forget_vanished_worktrees(&mut self) {
        let made = self.made_worktrees.clone();
        if made.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let gone: Vec<PathBuf> = made.into_iter().filter(|p| !p.is_dir()).collect();
            let _ = tx.blocking_send(Ev::WorktreesVanished { gone });
        });
    }

    /// Whether any session, a pane or a chat not yet closed for good, is in this checkout.
    pub(super) fn runs_in(&self, top: &std::path::Path) -> bool {
        self.terms.values().any(|t| {
            t.head.as_ref().is_some_and(|h| same_path(&h.top, top)) || is_inside(&t.cwd, top)
        }) || self
            .conversations
            .iter()
            .filter(|c| self.chat_is_open(c.id, c.archived))
            .any(|c| folders_of_chat(c).any(|folder| is_inside(folder, top)))
    }

    /// A chat holds its folder while it is listed, still running, or inside its close's undo
    /// window; a closed chat's record stays, archived, so the flag alone does not say it ended.
    fn chat_is_open(&self, id: crate::conversation::ConversationId, archived: bool) -> bool {
        !archived
            || self.conversation_closing.contains_key(&id)
            || (self.conversation_runtimes.owns(id) && !self.conversation_ending.contains(&id))
    }

    /// The worktrees the app made that this chat works in.
    pub(super) fn worktrees_of_chat(
        &self,
        id: crate::conversation::ConversationId,
    ) -> Vec<PathBuf> {
        let Some(chat) = self.conversations.iter().find(|c| c.id == id) else {
            return Vec::new();
        };
        self.made_worktrees
            .iter()
            .filter(|made| folders_of_chat(chat).any(|folder| is_inside(folder, made)))
            .cloned()
            .collect()
    }

    /// A clean-up's worktrees, sorted into the ones to remove (folder, even with uncommitted
    /// changes) and the ones that stay, with why.
    pub(super) fn tidy_plan(&self, items: Vec<(PathBuf, bool)>) -> (Vec<TidyGo>, Vec<TidyStay>) {
        let mut go = Vec::new();
        let mut stay = Vec::new();
        let mut within = super::answering::ASKED_WITHIN;
        for (asked, force) in items {
            let path = clean_path(asked.clone());
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let kept = |why: &str| TidyStay {
                asked: asked.clone(),
                name: name.clone(),
                why: why.to_string(),
            };
            let Some(seen) = super::answering::look(&path, within) else {
                // The rest of a drive that is away is not waited for again.
                within = super::answering::NOTICED_WITHIN;
                stay.push(kept("its folder does not answer"));
                continue;
            };
            match seen.head.filter(|h| h.linked) {
                None => stay.push(kept("it isn't a worktree")),
                Some(h) if self.runs_in(&h.top) => stay.push(kept("something is running in it")),
                Some(h) => go.push(TidyGo {
                    asked,
                    top: h.top,
                    force,
                }),
            }
        }
        (go, stay)
    }

    /// After you close a pane or workspace: remove the worktrees the app made that nothing
    /// runs in any more, but only those that hold nothing of their own (clean, and every
    /// commit also on another branch). One with commits found nowhere else is offered to you;
    /// one with uncommitted changes stays.
    pub(super) fn cleanup_worktrees(&mut self, client: ClientId, tops: Vec<PathBuf>) {
        if !self.cfg.worktree.delete_with_last {
            return;
        }
        for top in tops {
            if !self.made_worktrees.iter().any(|m| same_path(m, &top)) {
                continue;
            }
            if self.runs_in(&top) {
                continue;
            }
            self.made_worktrees.retain(|m| !same_path(m, &top));
            let tx = self.tx.clone();
            self.pending_ops += 1;
            tokio::task::spawn_blocking(move || {
                let repo = crate::gitfs::head(&top).map(|h| h.main_root);
                // Inactivity never decides a removal: 0 skips reading it on the close path.
                let standing = crate::tidy::standing(&top, 0);
                let result = if standing.safe() {
                    // Give the closed programs a moment to let go of the folder (Windows locks it).
                    std::thread::sleep(Duration::from_millis(800));
                    let branch = git::branch_of(&top);
                    match git::remove_worktree(&top, false, false) {
                        // A branch already merged has nothing left in it: it goes too.
                        Ok(()) => Removal::Removed {
                            with_branch: repo
                                .zip(branch)
                                .is_some_and(|(repo, b)| git::delete_if_merged(&repo, &b)),
                        },
                        Err(e) => Removal::Kept(format!("{e:#}")),
                    }
                } else if standing.dirty > 0 {
                    Removal::Kept(format!(
                        "{}; remove it from the clean-up list when you're done",
                        standing.says()
                    ))
                } else {
                    Removal::Unmerged(standing.says())
                };
                let _ = tx.blocking_send(Ev::WorktreeAutoRemoved {
                    client,
                    path: top,
                    result,
                });
            });
        }
    }
}

/// Where the linked worktree at `folder` stands, for a client's worktree list; None when the
/// repository at `repo` lists it but its folder is gone. Git and `gh` run only in a worktree's top
/// folder that its repository lists, never in any folder a client names. Blocks: call it off the
/// loop.
pub(super) fn worktree_standing(
    repo: &std::path::Path,
    folder: &std::path::Path,
    inactive_after: u32,
) -> Result<Option<crate::tidy::Standing>, String> {
    let refused = || format!("{} isn't a worktree of {}", folder.display(), repo.display());
    if !folder.is_absolute() || !repo.is_absolute() {
        return Err("a worktree and its repository are absolute paths".into());
    }
    let listed = git::list_worktrees(repo)
        .map_err(|e| format!("{e:#}"))?
        .iter()
        .any(|w| !w.main && same_path(&w.path, folder));
    if !listed {
        return Err(refused());
    }
    if !folder.exists() {
        return Ok(None);
    }
    match crate::gitfs::head(folder).filter(|h| h.linked && same_path(&h.top, folder)) {
        Some(h) => Ok(Some(crate::tidy::standing(&h.top, inactive_after))),
        None => Err(refused()),
    }
}

/// A worktree hook (`on_create` / `on_remove` in the repo's .the app.toml) as a job to run. Reads the folder:
/// off the loop, unless it was made a moment ago.
pub(super) fn hook_job(
    dir: &std::path::Path,
    create: bool,
    shell: Vec<String>,
) -> Option<impl FnOnce() -> String + Send + 'static + use<>> {
    let proj = crate::project::load(dir);
    let cmd = if create {
        proj.hooks.on_create
    } else {
        proj.hooks.on_remove
    };
    if cmd.trim().is_empty() {
        return None;
    }
    let dir = dir.to_path_buf();
    let allowed = crate::project::allowed(&dir, &cmd);
    Some(move || {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !allowed {
            return format!(
                "{name}: this repo's {} wants to run `{cmd}`; run `{APP_COMMAND} allow` in the repo to let it",
                crate::project::FILE
            );
        }
        // A hook is the user's own script: it keeps finding the names it was written with.
        let mut values = vec![("WORKTREE", dir.display().to_string())];
        if let Some(h) = crate::gitfs::head(&dir) {
            values.push(("BRANCH", h.branch.clone()));
            values.push(("REPO", h.main_root.display().to_string()));
        }
        let named: Vec<(String, String)> = values
            .into_iter()
            .flat_map(|(key, value)| {
                maitty_shared::brand::env_names(key)
                    .into_iter()
                    .map(move |name| (name, value.clone()))
            })
            .collect();
        let vars: Vec<(&str, String)> = named
            .iter()
            .map(|(name, value)| (name.as_str(), value.clone()))
            .collect();
        let what = if create { "on_create" } else { "on_remove" };
        match crate::project::run_hook(&shell, &dir, &cmd, &vars) {
            Ok(()) => format!("{name}: {what} hook done ({cmd})"),
            Err(e) => format!("{name}: {what} hook failed: {e}"),
        }
    })
}

fn folders_of_chat(
    chat: &crate::conversation::Conversation,
) -> impl Iterator<Item = &std::path::Path> {
    std::iter::once(chat.binding.cwd.as_path()).chain(chat.binding.worktree.as_deref())
}

/// Whether `path` is `top` or a folder in it, spelled either way and in any case.
fn is_inside(path: &std::path::Path, top: &std::path::Path) -> bool {
    let normal = |p: &std::path::Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    let (path, top) = (normal(path), normal(top));
    path == top || path.starts_with(&format!("{top}\\"))
}

/// What became of a worktree after you closed its last pane.
#[derive(Debug, Clone, PartialEq)]
pub enum Removal {
    Removed {
        with_branch: bool,
    },
    /// Left alone, with the reason.
    Kept(String),
    /// Clean but holding commits found nowhere else: you are asked.
    Unmerged(String),
}
