//! Moving an agent to another machine (ADR 0026). This computer's daemon gets it ready
//! (`Command::PrepareMove`): between its turns, the work not yet committed is committed and its
//! branch is pushed to `origin`. The other machine's daemon carries it on (`Command::TakeMove`): it
//! fetches the branch from its own `origin`, which must be the same repository, makes a new
//! worktree of it, puts the conversation file the window sent where the agent looks for it, and
//! starts the agent's own resume there. The window closes the original only once the new session
//! runs, so a move that fails anywhere leaves the agent where it was.

use super::sync::Git;
use super::*;
use crate::brand::APP_NAME;
use std::path::Path;

/// The agents that can move: each keeps its conversation in one file its resume reads.
const MOVABLE: [&str; 2] = ["claude", "codex"];

/// The longest conversation id taken, in bytes.
const SESSION_ID_MAX: usize = 128;

/// The longest repository address taken, in bytes.
const ORIGIN_MAX: usize = 512;

/// The largest conversation file taken: the most the window sends as one file.
const TRANSCRIPT_MAX_BYTES: u64 = 100 * 1024 * 1024;

/// How long the note telling the moved agent where it is waits for it to take input.
const NOTE_WAIT: Duration = Duration::from_secs(45);

/// What a moved agent's day folder is named from: `rollout-YYYY-MM-DD…`.
const CODEX_DATE_LEN: usize = "YYYY-MM-DD".len();

/// The repository a remote address names, as host and path (`github.com/me/app`), the same for
/// every way of writing it (`git@github.com:me/app.git`, `https://user:token@github.com/me/app`,
/// `ssh://git@github.com:22/me/app`). A local path is kept as written. It never holds a user name
/// or password, so it can be sent to another machine.
pub(super) fn repository_address(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() || url.chars().any(char::is_control) {
        return None;
    }
    let (host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        if scheme.eq_ignore_ascii_case("file") {
            (None, rest)
        } else {
            let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
            let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
            (Some(host.split_once(':').map_or(host, |(host, _port)| host)), path)
        }
    } else if let Some((before, path)) = url.split_once(':').filter(|(before, _)| before.len() > 1 && !before.contains(['/', '\\'])) {
        // git's short form, `user@host:path`; a Windows drive (`C:`) is a single letter.
        (Some(before.rsplit_once('@').map_or(before, |(_, host)| host)), path)
    } else {
        (None, url)
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path).trim_end_matches('/');
    let address = match host {
        Some(host) if host.is_empty() || path.is_empty() => return None,
        Some(host) => format!("{host}/{path}"),
        None if path.is_empty() => return None,
        None => path.to_owned(),
    };
    // Hosts ignore case, and so do the forges people push to.
    Some(address.to_lowercase())
}

/// Whether `id` is a conversation id as the agents write them: letters, digits, `-` and `_`.
fn plain_id(id: &str) -> bool {
    (1..=SESSION_ID_MAX).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Whether `commit` is a full commit id.
fn full_commit(commit: &str) -> bool {
    matches!(commit.len(), 40 | 64) && commit.chars().all(|c| c.is_ascii_hexdigit())
}

/// Why `agent` cannot move, or `None` when it can.
fn not_movable(agent: &str) -> Option<String> {
    (!MOVABLE.contains(&agent)).then(|| format!("moving {agent} to another machine is not supported yet: Claude Code and Codex can move"))
}

/// What the agent is told once it runs on the other machine.
fn moved_note(folder: &Path, branch: &str) -> String {
    format!(
        "You've been moved to another machine, into the git worktree at {} on branch {branch}. Work that was not committed was committed there first. Your conversation continues here; make every further change in this folder. Carry on with the task.",
        folder.display()
    )
}

/// The first of `candidates` that is a file, else the one file Claude keeps for `session` under
/// any of its project folders.
fn claude_file(candidates: &[PathBuf], projects: Option<&Path>, session: &str) -> Option<PathBuf> {
    if let Some(found) = candidates.iter().find(|path| path.is_file()) {
        return Some(found.clone());
    }
    let file = format!("{session}.jsonl");
    std::fs::read_dir(projects?)
        .ok()?
        .flatten()
        .map(|entry| entry.path().join(&file))
        .find(|path| path.is_file())
}

/// Commits what is not committed in `folder`, pushes its branch to `origin`, and says what the
/// other machine needs: the branch, its commit, the repository, and whether a commit was made.
fn push_for_move(folder: &Path) -> Result<(String, String, String, bool), String> {
    let limit = Duration::from_secs(GIT_COMMIT_LIMIT_SECS + GIT_SYNC_LIMIT_SECS);
    let git = Git::new(folder, limit);
    let branch = git.branch().ok_or("its checkout is on no branch, so there is no branch to carry its work")?;
    let url = git
        .run(&["remote", "get-url", "origin"])
        .map_err(|_| "its checkout has no remote named origin to send its branch through".to_owned())?;
    let origin = repository_address(&url).ok_or("origin's address could not be read")?;
    let committed = !git.run(&["status", "--porcelain"])?.is_empty();
    if committed {
        let message = format!("{APP_NAME}: work in progress, moved to another machine");
        super::commit::commit(&git, &message, None).map_err(|why| format!("its work could not be committed: {why}"))?;
    }
    let mut push = vec!["push"];
    if !git.has_upstream() {
        push.push("-u");
    }
    push.extend(["origin", branch.as_str()]);
    git.run(&push).map_err(|why| format!("{branch} could not be pushed to origin: {why}"))?;
    let commit = git.run(&["rev-parse", "HEAD"])?;
    Ok((branch, commit, origin, committed))
}

/// Where the agent on this machine looks for a conversation moved here: `name` is the file's own
/// name, which says which conversation it is (and, for Codex, its day).
fn destination(
    agent: &str,
    name: &str,
    session: &str,
    folder: &Path,
    claude: Option<&Path>,
    codex_sessions: Option<&Path>,
) -> Result<PathBuf, String> {
    let wrong = || format!("the conversation file sent is not {agent}'s conversation {session}");
    if agent == "claude" {
        if name != format!("{session}.jsonl") {
            return Err(wrong());
        }
        let config = claude.ok_or("Claude Code's folder was not found on this machine")?;
        return Ok(super::claude_transcript::claude_transcript_path(config, folder, session));
    }
    // Codex files a conversation by day: `rollout-2026-12-15T10-11-12-<id>.jsonl`.
    let suffix = format!("-{session}.jsonl");
    let date = name.strip_prefix("rollout-").filter(|_| name.ends_with(&suffix)).and_then(|rest| rest.get(..CODEX_DATE_LEN)).ok_or_else(wrong)?;
    let parts: Vec<&str> = date.split('-').collect();
    if parts.len() != 3 || !parts.iter().all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit())) {
        return Err(wrong());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Err(wrong());
    }
    let sessions = codex_sessions.ok_or("Codex's folder was not found on this machine")?;
    Ok(sessions.join(parts[0]).join(parts[1]).join(parts[2]).join(name))
}

/// Whether `from` is an upload: a plain file in one of `pastes`, the folders a window's upload
/// lands in, no larger than any upload.
fn check_upload(from: &Path, pastes: &[PathBuf]) -> Result<(), String> {
    let sent = || "the conversation file sent was not found where uploads land".to_owned();
    let parent = from.parent().and_then(|dir| dir.canonicalize().ok()).ok_or_else(sent)?;
    if !pastes.iter().filter_map(|dir| dir.canonicalize().ok()).any(|dir| dir == parent) {
        return Err(sent());
    }
    let meta = std::fs::symlink_metadata(from).map_err(|_| sent())?;
    if !meta.is_file() || meta.len() > TRANSCRIPT_MAX_BYTES {
        return Err(sent());
    }
    Ok(())
}

/// Puts the uploaded conversation `from` at `to`, then removes the upload. A file already at `to`
/// is the agent's own and is kept.
fn place(from: &Path, to: &Path, pastes: &[PathBuf]) -> Result<(), String> {
    check_upload(from, pastes)?;
    if !to.exists() {
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
        }
        std::fs::copy(from, to).map_err(|e| format!("could not put its conversation at {}: {e}", to.display()))?;
    }
    if let Err(error) = std::fs::remove_file(from) {
        tracing::warn!("move: could not remove the uploaded conversation {}: {error}", from.display());
    }
    Ok(())
}

/// The folders a window's upload lands in on this machine (`PASTE_SCRIPT`): under
/// `$XDG_CACHE_HOME`, else `~/.cache`. Both are taken, since the service may run with another
/// environment than the ssh login that uploaded.
pub(super) fn paste_folders() -> Vec<PathBuf> {
    let xdg = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|dir| dir.is_absolute());
    let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().join(".cache"));
    xdg.into_iter().chain(home).map(|base| base.join(APP_COMMAND).join("pastes")).collect()
}

/// Everything a take needs, gathered on the loop and used off it.
struct Carry {
    moved: MovedAgent,
    transcript: PathBuf,
    candidates: Vec<PathBuf>,
    template: String,
    claude: Option<PathBuf>,
    codex_sessions: Option<PathBuf>,
    pastes: Vec<PathBuf>,
}

/// The main checkout among `candidates` whose `origin` is the repository `origin` names.
fn checkout_of(candidates: &[PathBuf], origin: &str) -> Option<PathBuf> {
    let mut seen: Vec<PathBuf> = Vec::new();
    for dir in candidates {
        let Some(root) = crate::gitfs::head(dir).map(|head| head.main_root) else { continue };
        if seen.iter().any(|known| same_path(known, &root)) {
            continue;
        }
        seen.push(root.clone());
        let url = git::git(&root, &["remote", "get-url", "origin"]).ok();
        if url.as_deref().and_then(repository_address).as_deref() == Some(origin) {
            return Some(root);
        }
    }
    None
}

/// Fetches the moved branch into the checkout of its repository here, makes a worktree of it, and
/// puts its conversation in place. The worktree's folder.
fn carry(job: &Carry) -> Result<PathBuf, String> {
    let moved = &job.moved;
    let branch = moved.branch.as_str();
    let root = checkout_of(&job.candidates, &moved.origin).ok_or_else(|| {
        format!("this machine has no checkout of {} open in {APP_NAME}: clone it here, or open a session in it, first", moved.origin)
    })?;
    let name = job.transcript.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let name = name.strip_prefix(MOVE_UPLOAD_PREFIX).unwrap_or_default();
    // Everything about the upload is checked before a worktree is made, so a bad one leaves nothing.
    check_upload(&job.transcript, &job.pastes)?;
    destination(&moved.agent, name, &moved.session, &root, job.claude.as_deref(), job.codex_sessions.as_deref())?;
    let git = Git::new(&root, Duration::from_secs(GIT_SYNC_LIMIT_SECS));
    let remote = format!("refs/remotes/origin/{branch}");
    git.run(&["fetch", "origin", &format!("+refs/heads/{branch}:{remote}")])
        .map_err(|why| format!("{branch} could not be fetched from origin here: {why}"))?;
    let holds = |tip: &str| git.run(&["merge-base", "--is-ancestor", &moved.commit, tip]).is_ok();
    if !holds(&remote) {
        return Err(format!("origin's {branch} here does not have the work that was pushed: is origin the same repository on both machines?"));
    }
    let local = format!("refs/heads/{branch}");
    if git.run(&["show-ref", "--verify", "--quiet", &local]).is_ok() && !holds(&local) {
        // Behind what was pushed: brought up to it, which git refuses while it is checked out.
        if git.run(&["merge-base", "--is-ancestor", &local, &remote]).is_err() {
            return Err(format!("{branch} here has commits that are not on origin: push or remove them, then move it again"));
        }
        git.run(&["branch", "-f", branch, &remote]).map_err(|why| format!("{branch} here could not be brought up to date: {why}"))?;
    }
    let (made, _) = create_trusted_worktree(&root, branch, None, &job.template, false)?;
    let folder = clean_path(made.canonicalize().map_err(|e| format!("the new worktree is not there: {e}"))?);
    let to = destination(&moved.agent, name, &moved.session, &folder, job.claude.as_deref(), job.codex_sessions.as_deref())?;
    place(&job.transcript, &to, &job.pastes)?;
    Ok(folder)
}

impl Daemon {
    /// `Command::PrepareMove`: checked here, then committed and pushed off the loop; answered with
    /// `Reply::MovePrepared` once that is done.
    pub(super) fn prepare_move(&mut self, client: ClientId, term: TermId) -> anyhow::Result<()> {
        let t = self.terms.get(&term).ok_or_else(|| anyhow::anyhow!("no pane {term}"))?;
        let agent = t.agent.clone().ok_or_else(|| anyhow::anyhow!("there is no agent running in it to move"))?;
        if let Some(why) = not_movable(&agent) {
            anyhow::bail!("{why}");
        }
        if matches!(t.status, Status::Working | Status::Blocked) {
            anyhow::bail!("it is in the middle of a turn: wait for it to finish, then move it");
        }
        let session = t.session.clone().filter(|id| plain_id(id)).ok_or_else(|| anyhow::anyhow!("its conversation is not known yet: send it a message, then move it"))?;
        let bypass = t.cmd.as_deref().is_some_and(|cmd| self.cfg.started_bypassed(&agent, cmd));
        let folder = t.cwd.clone();
        let account_env = t.account.as_deref().and_then(|a| self.cfg.account(a)).map(|a| &a.env);
        let claude = hook_repair::folder_at_spawn(account_env, &self.cfg.env).or_else(|| self.claude_folder.clone());
        let candidates: Vec<PathBuf> = t
            .transcript
            .iter()
            .cloned()
            .chain(claude.as_deref().map(|config| super::claude_transcript::claude_transcript_path(config, &folder, &session)))
            .collect();
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let file = if agent == "claude" {
                claude_file(&candidates, claude.map(|config| config.join("projects")).as_deref(), &session)
            } else {
                super::usage::codex_file_for(&session)
            };
            let result = file
                .ok_or_else(|| "its conversation file was not found on this computer".to_owned())
                .and_then(|transcript| {
                    let (branch, commit, origin, committed) = push_for_move(&folder)?;
                    Ok(PreparedMove { moved: MovedAgent { agent, session, branch, commit, origin, bypass }, transcript, committed })
                });
            let _ = tx.blocking_send(Ev::MovePrepared { client, result });
        });
        Ok(())
    }

    /// `Command::TakeMove`: what was sent is checked here, the checkout is found and the worktree
    /// made off the loop, and the agent is started once the worktree's setup has run.
    pub(super) fn take_move(&mut self, client: ClientId, moved: MovedAgent, transcript: String) -> anyhow::Result<()> {
        if let Some(why) = not_movable(&moved.agent) {
            anyhow::bail!("{why}");
        }
        if !self.agents.iter().any(|a| a.name == moved.agent && a.resume.is_some()) {
            anyhow::bail!("{} cannot resume a conversation on this machine", moved.agent);
        }
        if !plain_id(&moved.session) {
            anyhow::bail!("that is not a conversation id");
        }
        if let Some(problem) = branch_agent::branch_problem(&moved.branch) {
            anyhow::bail!("{problem}");
        }
        if !full_commit(&moved.commit) {
            anyhow::bail!("that is not a commit id");
        }
        if moved.origin.is_empty() || moved.origin.len() > ORIGIN_MAX || moved.origin.chars().any(|c| c.is_control() || c.is_whitespace()) {
            anyhow::bail!("that is not a repository's address");
        }
        let transcript = PathBuf::from(transcript);
        if !transcript.is_absolute() {
            anyhow::bail!("the conversation file sent is not where uploads land");
        }
        let candidates: Vec<PathBuf> = self
            .workspaces
            .iter()
            .map(|w| w.cwd.clone())
            .chain(self.terms.values().map(|t| t.cwd.clone()))
            .chain(self.repo_index.known_paths())
            .collect();
        let job = Carry {
            moved,
            transcript,
            candidates,
            template: self.cfg.worktree.dir.clone(),
            claude: hook_repair::folder_at_spawn(None, &self.cfg.env).or_else(|| self.claude_folder.clone()),
            codex_sessions: self.codex_sessions.clone(),
            pastes: self.pastes.clone(),
        };
        let tx = self.tx.clone();
        self.pending_ops += 1;
        tokio::task::spawn_blocking(move || {
            let result = carry(&job);
            let _ = tx.blocking_send(Ev::MoveCarried { client, moved: job.moved, set_up: false, result });
        });
        Ok(())
    }

    /// A moved agent's worktree is made: its setup runs first, as for any new worktree, then the
    /// agent's own resume starts in it and the window is answered with the folder.
    pub(super) fn move_carried(&mut self, client: ClientId, moved: MovedAgent, set_up: bool, result: Result<PathBuf, String>) {
        if !set_up
            && let Ok(folder) = &result
            && let Some(job) = self.creation_hook(folder)
        {
            let tx = self.tx.clone();
            tokio::task::spawn_blocking(move || {
                let _ = tx.blocking_send(Ev::HookRan(job()));
                let _ = tx.blocking_send(Ev::MoveCarried { client, moved, set_up: true, result });
            });
            return;
        }
        self.pending_ops -= 1;
        let started = result.map_err(anyhow::Error::msg).and_then(|folder| {
            self.made_worktrees.push(folder.clone());
            self.start_moved(client, &moved, &folder)?;
            Ok(folder)
        });
        match started {
            Ok(folder) => {
                self.poll_git_soon();
                self.send(client, ServerMsg::Reply(Reply::Text(folder.to_string_lossy().into_owned())));
            }
            Err(error) => self.send(client, ServerMsg::Error(format!("{error:#}"))),
        }
        self.dirty = true;
    }

    /// Starts the moved agent's resume in `folder`, as a session of its own, and tells it where it is.
    fn start_moved(&mut self, client: ClientId, moved: &MovedAgent, folder: &Path) -> anyhow::Result<()> {
        let def = self.agents.iter().find(|a| a.name == moved.agent).ok_or_else(|| anyhow::anyhow!("{} is not set up on this machine", moved.agent))?;
        let cmd = self.resume_base(def, Some(&moved.session), None, Some(folder)).ok_or_else(|| anyhow::anyhow!("{} cannot resume a conversation on this machine", moved.agent))?;
        let cmd = if moved.bypass { self.cfg.with_bypass(&moved.agent, &cmd) } else { cmd };
        self.command(client, Command::NewWorkspace { cwd: Some(folder.to_path_buf()), name: None, cmd: Some(cmd) })?;
        let term = self.workspaces.last().map(|w| w.tabs[0].focus);
        if let Some(t) = term.and_then(|term| self.terms.get_mut(&term)) {
            // Only once it is up (its hooks say so), never into a startup question.
            t.pending_input = Some((format!("{}\r", moved_note(folder, &moved.branch)).into_bytes(), Instant::now() + NOTE_WAIT));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_of_writing_a_repository_is_one_address_without_its_password() {
        let same = [
            "git@github.com:Me/App.git",
            "https://github.com/me/app",
            "https://me:ghp_secret@github.com/me/app.git/",
            "ssh://git@github.com:22/me/app.git",
            "git://github.com/me/app",
        ];
        for url in same {
            assert_eq!(repository_address(url).as_deref(), Some("github.com/me/app"), "{url}");
        }
        assert_eq!(repository_address("/srv/git/app.git").as_deref(), Some("srv/git/app"));
        assert_eq!(repository_address("file:///srv/git/app").as_deref(), Some("srv/git/app"));
        assert_eq!(repository_address(r"C:\git\app.git").as_deref(), Some(r"c:\git\app"));
        for nothing in ["", "   ", "https://github.com/", "git@github.com:", "a\nb"] {
            assert_eq!(repository_address(nothing), None, "{nothing:?}");
        }
    }

    #[test]
    fn only_claude_and_codex_move_and_only_plain_ids_are_taken() {
        assert!(not_movable("claude").is_none() && not_movable("codex").is_none());
        assert!(not_movable("gemini").unwrap().contains("not supported yet"));
        assert!(plain_id("8f2c-41aa_b") && !plain_id("-x") && !plain_id("../x") && !plain_id(""));
        assert!(full_commit(&"a".repeat(40)) && !full_commit("abc123") && !full_commit(&"g".repeat(40)));
    }

    #[test]
    fn a_moved_conversation_goes_where_its_agent_looks_for_it() {
        let folder = Path::new("/home/me/app-worktrees/feat-x");
        let claude = Path::new("/home/me/.claude");
        let to = destination("claude", "abc.jsonl", "abc", folder, Some(claude), None).unwrap();
        assert_eq!(to, super::super::claude_transcript::claude_transcript_path(claude, folder, "abc"));
        assert!(destination("claude", "other.jsonl", "abc", folder, Some(claude), None).is_err());
        assert!(destination("claude", "abc.jsonl", "abc", folder, None, None).unwrap_err().contains("not found"));

        let sessions = Path::new("/home/me/.codex/sessions");
        let name = "rollout-2026-12-15T10-11-12-abc.jsonl";
        let to = destination("codex", name, "abc", folder, None, Some(sessions)).unwrap();
        assert_eq!(to, sessions.join("2026").join("12").join("15").join(name));
        for wrong in ["rollout-2026-12-15T10-11-12-xyz.jsonl", "abc.jsonl", "rollout-20x6-12-15-abc.jsonl", "rollout-2026-12-15/../-abc.jsonl"] {
            assert!(destination("codex", wrong, "abc", folder, None, Some(sessions)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn only_an_upload_is_placed_and_a_conversation_already_there_is_kept() {
        let root = maitty_test_support::TempFolder::new("move-place");
        let pastes = root.path().join("pastes");
        std::fs::create_dir_all(&pastes).unwrap();
        let elsewhere = root.path().join("elsewhere.jsonl");
        std::fs::write(&elsewhere, "secret").unwrap();
        let to = root.path().join("claude").join("abc.jsonl");
        assert!(place(&elsewhere, &to, std::slice::from_ref(&pastes)).is_err(), "a file outside the upload folder");
        assert!(!to.exists());

        let sent = pastes.join("paste-move-abc.jsonl");
        std::fs::write(&sent, "moved").unwrap();
        place(&sent, &to, std::slice::from_ref(&pastes)).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "moved");
        assert!(!sent.exists(), "the upload is cleared once placed");

        std::fs::write(&sent, "again").unwrap();
        place(&sent, &to, std::slice::from_ref(&pastes)).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "moved", "never over a conversation already there");
    }
}
