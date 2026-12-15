//! What a message from another machine's daemon may do on this one. That daemon is someone
//! else's computer: it can forge any message, so each kind is decided here, before it reaches
//! the code that acts on it, and the default for anything unjustified is to ignore it.
//!
//! - Apply: changes only what the window keeps for that machine (its snapshot, its panes'
//!   screens), after cleaning.
//! - Gated: acts on this computer (clipboard, toasts, window focus, sounds), so only when the
//!   machine's `[[machines]]` entry opts in. A machine nothing names has nothing on.
//! - Answer: replies to something this window sent that machine, so only while one is waiting.
//!   What it says is cleaned like any toast or screen text.
//! - Ignore: would touch this computer's state, UI or files, or was never asked for.

use crate::def::MachineDef;
use crate::remote_snapshot::{ITEMS_MAX, PANE_DIM_MAX, sanitize_snapshot, sanitize_terms};
use maitty_shared::hidden::sanitize;
use maitty_shared::github::{clone_address, is_login, is_time};
use maitty_shared::protocol::{GitHubAnswer, GitHubRepoList, Reply, ServerMsg};
use maitty_shared::pull_detail::PullAnswer;

/// Most bytes of a remote clipboard write that are honoured.
pub const CLIPBOARD_MAX_BYTES: usize = 64 * 1024;
/// Longest remote toast, in characters.
pub const NOTICE_MAX: usize = 300;
/// Most bytes of a remote reply's text (a check's output) that are kept.
pub const REPLY_TEXT_MAX: usize = 256 * 1024;

/// What a machine is allowed to do here. Raise (window focus) rides on `notices`: it is the
/// same "this machine may get your attention" grant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MachineOpts {
    pub clipboard: bool,
    pub notices: bool,
    pub sounds: bool,
}

impl MachineOpts {
    /// This computer's own daemon is trusted with all of it.
    pub const LOCAL: MachineOpts = MachineOpts {
        clipboard: true,
        notices: true,
        sounds: true,
    };

    /// The opt-ins of the entry called `name`; nothing on when none is.
    pub fn named(machines: &[MachineDef], name: &str) -> MachineOpts {
        machines
            .iter()
            .find(|m| !name.is_empty() && m.name.eq_ignore_ascii_case(name))
            .map_or(MachineOpts::default(), |m| MachineOpts {
                clipboard: m.clipboard,
                notices: m.notices,
                sounds: m.sounds,
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Apply,
    Answer,
    Ignore(&'static str),
}

fn gate(on: bool, off: &'static str) -> Verdict {
    if on {
        Verdict::Apply
    } else {
        Verdict::Ignore(off)
    }
}

/// Whether a message from a machine that is not this one may be acted on. Every variant is
/// named, so a new message cannot be added without deciding here what a stranger may do with it.
pub fn allow(opts: &MachineOpts, msg: &ServerMsg) -> Verdict {
    match msg {
        ServerMsg::Welcome { .. }
        | ServerMsg::State(_)
        | ServerMsg::TermsChanged { .. }
        | ServerMsg::Replay { .. }
        | ServerMsg::Output { .. }
        // Queues that machine's alert; the sound and the toast are gated where they fire.
        | ServerMsg::Attention { .. }
        | ServerMsg::Bye => Verdict::Apply,
        ServerMsg::Clipboard { .. } => gate(opts.clipboard, "clipboard is off for this machine"),
        ServerMsg::Notice(_) => gate(opts.notices, "notices are off for this machine"),
        ServerMsg::Raise => gate(opts.notices, "notices are off for this machine"),
        ServerMsg::Reply(Reply::SavedConversations { .. }) => {
            Verdict::Ignore("saved conversations are listed for this computer's folders only")
        }
        ServerMsg::Reply(Reply::ImportableChats { .. }) => {
            Verdict::Ignore("chats are brought in from this computer only")
        }
        ServerMsg::Reply(Reply::Workspace(_)) => {
            Verdict::Ignore("a project's open sessions are kept on this computer only")
        }
        ServerMsg::Reply(Reply::WorktreesTidied { .. }) => {
            Verdict::Ignore("worktrees are removed by folder on this computer only")
        }
        ServerMsg::Reply(Reply::ClosedFolderReady { .. }) => {
            Verdict::Ignore("a closed session's folder is made again on this computer only")
        }
        // It names a file on the machine it came from, for this computer to send on.
        ServerMsg::Reply(Reply::MovePrepared(_)) => {
            Verdict::Ignore("an agent is moved from this computer only")
        }
        ServerMsg::Reply(Reply::Extensions { .. } | Reply::SkillFile { .. }) => {
            Verdict::Ignore("skills are read and changed on this computer only")
        }
        // A link and a code from another machine's output would be shown as if this window had asked for them.
        ServerMsg::Reply(Reply::AgentSignIn { .. }) => {
            Verdict::Ignore("agents are signed in on this computer only")
        }
        ServerMsg::Error(_) | ServerMsg::Reply(_) => Verdict::Answer,
        ServerMsg::AskRemoveWorktree { .. } => {
            Verdict::Ignore("a worktree prompt names a folder on this computer")
        }
        ServerMsg::SettingsChanged(_) => {
            Verdict::Ignore("the settings shown are this computer's, not another machine's")
        }
        ServerMsg::AutoWorkspace(_) => {
            Verdict::Ignore("a new workspace here is not another machine's to announce")
        }
        ServerMsg::ConversationChanged { .. } => {
            Verdict::Ignore("the chats read here are this computer's, not another machine's")
        }
    }
}

/// The message to act on, or `None` when `machine`'s daemon may not send it. What stays is
/// cleaned: the snapshot, sizes that allocate a screen, the clipboard text, the toast. `asked`
/// is whether this window has a request out to that machine that is still waiting for its answer.
pub fn vet(opts: &MachineOpts, asked: bool, machine: &str, msg: ServerMsg) -> Option<ServerMsg> {
    match allow(opts, &msg) {
        Verdict::Ignore(why) => {
            tracing::debug!(why, "ignored a message from another machine");
            return None;
        }
        Verdict::Answer if !asked => {
            tracing::debug!("ignored an answer to nothing this window asked");
            return None;
        }
        Verdict::Answer | Verdict::Apply => {}
    }
    Some(match msg {
        ServerMsg::State(snap) => match sanitize_snapshot(snap) {
            Ok(snap) => ServerMsg::State(snap),
            Err(why) => {
                tracing::debug!(why, "refused a snapshot from another machine");
                return None;
            }
        },
        ServerMsg::Reply(Reply::List(snap)) => match sanitize_snapshot(snap) {
            Ok(snap) => ServerMsg::Reply(Reply::List(snap)),
            Err(why) => {
                tracing::debug!(why, "refused a list from another machine");
                return None;
            }
        },
        ServerMsg::TermsChanged { changed, removed, mut reasons, revision } => {
            if removed.len() > ITEMS_MAX || reasons.len() > ITEMS_MAX {
                tracing::debug!(
                    "refused a pane delta from another machine: too many removals or reasons"
                );
                return None;
            }
            let dropped: std::collections::BTreeSet<_> = removed.iter().copied().collect();
            reasons.retain(|term, _| dropped.contains(term));
            match sanitize_terms(changed) {
                Ok(changed) => ServerMsg::TermsChanged { changed, removed, reasons, revision },
                Err(why) => {
                    tracing::debug!(why, "refused a pane delta from another machine");
                    return None;
                }
            }
        }
        ServerMsg::Replay {
            term,
            cols,
            rows,
            data,
        } => ServerMsg::Replay {
            term,
            cols: cols.clamp(1, PANE_DIM_MAX),
            rows: rows.clamp(1, PANE_DIM_MAX),
            data,
        },
        ServerMsg::Clipboard { term, text } => ServerMsg::Clipboard {
            term,
            text: cut_bytes(text, CLIPBOARD_MAX_BYTES),
        },
        ServerMsg::Notice(text) => ServerMsg::Notice(tagged(machine, &text)),
        ServerMsg::Error(text) => ServerMsg::Error(tagged(machine, &text)),
        ServerMsg::Reply(Reply::Text(text)) => ServerMsg::Reply(Reply::Text(sanitize(
            &cut_bytes(text, REPLY_TEXT_MAX),
            true,
        ))),
        ServerMsg::Reply(Reply::Folders { tag, listing }) => {
            ServerMsg::Reply(Reply::Folders {
                tag,
                listing: sanitize_listing(listing),
            })
        }
        // Another machine's words about the folder it made: a path and a line of why, each one clean line.
        ServerMsg::Reply(Reply::FolderCreated { tag, outcome }) => {
            use maitty_shared::protocol::FolderCreated;
            let line = |text: String| sanitize(&cut_bytes(text, NAME_MAX), false);
            ServerMsg::Reply(Reply::FolderCreated {
                tag,
                outcome: match outcome {
                    FolderCreated::Created { path } => FolderCreated::Created { path: sanitize(&cut_bytes(path, PATH_MAX), false) },
                    FolderCreated::Exists => FolderCreated::Exists,
                    FolderCreated::NotAllowed { reason } => FolderCreated::NotAllowed { reason: line(reason) },
                    FolderCreated::Failed { reason } => FolderCreated::Failed { reason: line(reason) },
                },
            })
        }
        ServerMsg::Reply(Reply::ClosedSessions(sessions)) => {
            ServerMsg::Reply(Reply::ClosedSessions(sanitize_closed(sessions)))
        }
        ServerMsg::Reply(Reply::Cloned { tag, outcome }) => ServerMsg::Reply(Reply::Cloned {
            tag,
            outcome: match outcome {
                Ok(path) => Ok(sanitize(&cut_bytes(path, PATH_MAX), false)),
                Err(why) => Err(sanitize(&cut_bytes(why, NAME_MAX), false)),
            },
        }),
        ServerMsg::Reply(Reply::GitDone { tag, outcome }) => {
            let line = |text: String| sanitize(&cut_bytes(text, NAME_MAX), false);
            ServerMsg::Reply(Reply::GitDone {
                tag,
                outcome: outcome.map(line).map_err(line),
            })
        }
        ServerMsg::Reply(Reply::GitIdentities { tag, report }) => ServerMsg::Reply(Reply::GitIdentities {
            tag,
            report: sanitize_identities(report),
        }),
        ServerMsg::Reply(Reply::GitHubAccounts { tag, report }) => ServerMsg::Reply(Reply::GitHubAccounts {
            tag,
            report: sanitize_github(report),
        }),
        ServerMsg::Reply(Reply::GitHubRepos { tag, answer }) => ServerMsg::Reply(Reply::GitHubRepos {
            tag,
            answer: sanitize_answer(answer, sanitize_repos),
        }),
        ServerMsg::Reply(Reply::GitHubOwners { tag, answer }) => ServerMsg::Reply(Reply::GitHubOwners {
            tag,
            answer: sanitize_answer(answer, |mut owners: Vec<String>| {
                owners.truncate(maitty_shared::protocol::GITHUB_OWNERS_MAX);
                owners.retain(|owner| is_login(owner));
                owners
            }),
        }),
        ServerMsg::Reply(Reply::PullRequests { tag, answer }) => ServerMsg::Reply(Reply::PullRequests {
            tag,
            answer: sanitize_answer(answer, sanitize_pulls),
        }),
        ServerMsg::Reply(Reply::PullRequest { tag, answer }) => ServerMsg::Reply(Reply::PullRequest {
            tag,
            answer: sanitize_pull(answer),
        }),
        ServerMsg::Reply(Reply::CloneProgress { tag, phase, percent }) => {
            ServerMsg::Reply(Reply::CloneProgress { tag, phase, percent: percent.min(100) })
        }
        ServerMsg::Reply(Reply::FolderGit { tag, outcome }) => ServerMsg::Reply(Reply::FolderGit {
            tag,
            outcome: outcome
                .map(sanitize_folder_git)
                .map_err(|why| sanitize(&cut_bytes(why, NAME_MAX), false)),
        }),
        ServerMsg::Reply(Reply::MachineFacts { tag, facts }) => {
            ServerMsg::Reply(Reply::MachineFacts { tag, facts: sanitize_facts(facts) })
        }
        // Another machine's agent's words: names and lines cleaned, the list capped.
        ServerMsg::Reply(Reply::AgentCommands { tag, answer }) => ServerMsg::Reply(Reply::AgentCommands {
            tag,
            answer: maitty_shared::agent_commands::cleaned_answer(answer),
        }),
        // Another machine's folder names: paths and branches cleaned, the list capped.
        ServerMsg::Reply(Reply::Repositories { tag, found }) => ServerMsg::Reply(Reply::Repositories { tag, found: found.cleaned() }),
        // Folders the window may name back to that machine: one that is not plain refuses the whole
        // answer, said as that machine's error so the view waiting for it stops waiting.
        ServerMsg::Reply(reply @ Reply::Worktrees(_)) => refused_as_error(machine, crate::remote_worktrees::vet_kept_worktrees(reply)),
        ServerMsg::Reply(reply @ Reply::WorktreeStanding(_)) => {
            refused_as_error(machine, crate::remote_worktrees::vet_worktree_standing(reply))
        }
        other => other,
    })
}

/// A vetted answer as it is, or its refusal as an error from that machine.
fn refused_as_error(machine: &str, vetted: Result<Reply, String>) -> ServerMsg {
    match vetted {
        Ok(reply) => ServerMsg::Reply(reply),
        Err(why) => ServerMsg::Error(tagged(machine, &format!("Its answer was refused: {why}."))),
    }
}

/// The answer to "who commits on that machine" made safe, or why it is refused: only that report
/// passes, cleaned as `vet` cleans it.
pub fn vet_identities_reply(reply: Reply) -> Result<Reply, String> {
    match reply {
        Reply::GitIdentities { tag, report } => Ok(Reply::GitIdentities { tag, report: sanitize_identities(report) }),
        _ => Err("it is not an answer about who commits there".into()),
    }
}

/// The answer about a folder's rule made safe, or why it is refused: only that answer passes, with
/// no more files and lines than a rule has and each of them one clean line.
pub fn vet_rule_reply(reply: Reply) -> Result<Reply, String> {
    use maitty_shared::protocol::{GIT_IDENTITY_TEXT_MAX_CHARS, GIT_RULE_FILES_MAX, GIT_RULE_LINES_MAX};
    let Reply::GitIdentityRuleDone { tag, outcome } = reply else {
        return Err("it is not an answer about a folder's rule".into());
    };
    let line = |text: String| sanitize(&text, false).chars().take(GIT_IDENTITY_TEXT_MAX_CHARS * 2).collect::<String>();
    let outcome = outcome
        .map(|mut files| {
            files.truncate(GIT_RULE_FILES_MAX);
            for written in &mut files {
                written.file = line(std::mem::take(&mut written.file));
                written.lines.truncate(GIT_RULE_LINES_MAX);
                written.lines = std::mem::take(&mut written.lines).into_iter().map(line).collect();
            }
            files
        })
        .map_err(line);
    Ok(Reply::GitIdentityRuleDone { tag, outcome })
}

/// What another machine says about who commits there: no more rules than a report carries, every
/// name, email and folder one clean line of a report's length, and a rule's identity kept only
/// with a login GitHub could have given out.
fn sanitize_identities(mut report: maitty_shared::protocol::GitIdentityReport) -> maitty_shared::protocol::GitIdentityReport {
    use maitty_shared::protocol::{GIT_IDENTITY_RULES_MAX, GIT_IDENTITY_TEXT_MAX_CHARS};
    let line = |text: String| sanitize(&text, false).chars().take(GIT_IDENTITY_TEXT_MAX_CHARS).collect::<String>();
    report.name = report.name.map(line);
    report.email = report.email.map(line);
    report.problem = report.problem.map(line);
    report.rules.truncate(GIT_IDENTITY_RULES_MAX);
    for rule in &mut report.rules {
        rule.folder = line(std::mem::take(&mut rule.folder));
        rule.identity = rule.identity.take().filter(|identity| is_login(&identity.login)).map(|mut identity| {
            identity.name = line(std::mem::take(&mut identity.name));
            identity.email = line(std::mem::take(&mut identity.email));
            identity
        });
    }
    report
}

/// A GitHub report from another machine: no more accounts than a report carries, every login one
/// that GitHub could have given out, and the problem one clean line.
fn sanitize_github(mut report: maitty_shared::protocol::GitHubReport) -> maitty_shared::protocol::GitHubReport {
    report.accounts.truncate(maitty_shared::protocol::GITHUB_ACCOUNTS_MAX);
    report.accounts.retain(|account| is_login(&account.login));
    report.problem = report.problem.map(|why| sanitize(&cut_bytes(why, NAME_MAX), false));
    report
}

/// What another machine says about a folder's branches: every name and path one clean line, no
/// more entries than an answer carries.
fn sanitize_folder_git(answer: maitty_shared::protocol::FolderGitAnswer) -> maitty_shared::protocol::FolderGitAnswer {
    use maitty_shared::protocol::{FOLDER_BRANCHES_MAX, FOLDER_WORKTREES_MAX, FolderGitAnswer};
    let name = |text: String| sanitize(&cut_bytes(text, NAME_MAX), false);
    match answer {
        FolderGitAnswer::Branches(mut listing) => {
            listing.current = listing.current.map(name);
            listing.branches.truncate(FOLDER_BRANCHES_MAX * 2);
            for branch in &mut listing.branches {
                branch.name = name(std::mem::take(&mut branch.name));
            }
            listing.worktrees.truncate(FOLDER_WORKTREES_MAX);
            for worktree in &mut listing.worktrees {
                worktree.path = sanitize(&cut_bytes(std::mem::take(&mut worktree.path), PATH_MAX), false);
                worktree.branch = worktree.branch.take().map(name);
            }
            FolderGitAnswer::Branches(listing)
        }
        FolderGitAnswer::Switched { branch } => FolderGitAnswer::Switched { branch: name(branch) },
        FolderGitAnswer::NotARepo => FolderGitAnswer::NotARepo,
    }
}

/// What another machine says it is: every word one clean, short line, only version-like text as a
/// version, and no more agents than an answer carries.
fn sanitize_facts(mut facts: maitty_shared::protocol::MachineFacts) -> maitty_shared::protocol::MachineFacts {
    let line = |text: String, most: usize| sanitize(&text, false).chars().take(most).collect::<String>();
    facts.host_name = facts.host_name.map(|name| line(name, 100));
    facts.os = line(facts.os, 16);
    facts.os_version = facts.os_version.map(|version| line(version, 100));
    facts.arch = line(facts.arch, 16);
    facts.agents.truncate(maitty_shared::protocol::MACHINE_FACTS_AGENTS_MAX);
    for agent in &mut facts.agents {
        agent.name = line(std::mem::take(&mut agent.name), 40);
        agent.version = agent
            .version
            .take()
            .map(|version| line(version, 40))
            .filter(|version| version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_')));
    }
    facts
}

/// A GitHub answer from another machine: its list cleaned by `clean`, or its reason one clean line.
fn sanitize_answer<T>(answer: GitHubAnswer<T>, clean: impl FnOnce(T) -> T) -> GitHubAnswer<T> {
    match answer {
        GitHubAnswer::Listed(list) => GitHubAnswer::Listed(clean(list)),
        GitHubAnswer::Failed(why) => GitHubAnswer::Failed(sanitize(&cut_bytes(why, NAME_MAX), false)),
        other => other,
    }
}

/// Repositories from another machine: no more than an answer carries, each named as GitHub names
/// one, its clone address built here from that name and never taken from the machine, and its
/// description and time what those can be.
fn sanitize_repos(mut list: GitHubRepoList) -> GitHubRepoList {
    list.repos.truncate(maitty_shared::protocol::GITHUB_REPOS_MAX);
    list.repos.retain_mut(|repo| {
        let Some(address) = clone_address(&repo.name) else {
            return false;
        };
        repo.clone_url = address;
        repo.description = sanitize(&repo.description, false)
            .chars()
            .take(maitty_shared::protocol::GITHUB_DESCRIPTION_MAX_CHARS)
            .collect();
        if !is_time(&repo.pushed_at) {
            repo.pushed_at.clear();
        }
        true
    });
    list
}

/// The answer to "which pull requests are open in that project" made safe, or why it is refused:
/// only that answer passes, cleaned as `vet` cleans it.
pub fn vet_pull_requests_reply(reply: Reply) -> Result<Reply, String> {
    match reply {
        Reply::PullRequests { tag, answer } => Ok(Reply::PullRequests { tag, answer: sanitize_answer(answer, sanitize_pulls) }),
        _ => Err("it is not a list of pull requests".into()),
    }
}

/// The answer to "what is in that pull request" made safe, or why it is refused: only that answer
/// passes, cleaned as `vet` cleans it.
pub fn vet_pull_request_reply(reply: Reply) -> Result<Reply, String> {
    match reply {
        Reply::PullRequest { tag, answer } => Ok(Reply::PullRequest { tag, answer: sanitize_pull(answer) }),
        _ => Err("it is not a pull request".into()),
    }
}

/// One pull request from another machine, bounded and cleaned as this computer's daemon cleans its
/// own. One whose address is not a GitHub pull request's becomes a failure, never a link.
fn sanitize_pull(answer: GitHubAnswer<PullAnswer>) -> GitHubAnswer<PullAnswer> {
    match answer {
        GitHubAnswer::Listed(PullAnswer::Read(pull)) => match pull.cleaned() {
            Some(pull) => GitHubAnswer::Listed(PullAnswer::Read(Box::new(pull))),
            None => GitHubAnswer::Failed("That machine did not send a pull request".into()),
        },
        other => sanitize_answer(other, |same| same),
    }
}

/// Pull requests from another machine: no more than a list carries, each kept only with an
/// address that is a github.com pull request's and nothing more (a click opens it), and its
/// title, author, branch and time what those can be. Whether one needs the person is that
/// machine's to say: its `gh` and its sign-in are there.
fn sanitize_pulls(pulls: maitty_shared::protocol::ProjectPulls) -> maitty_shared::protocol::ProjectPulls {
    use maitty_shared::protocol::{PULL_REQUEST_TEXT_MAX_CHARS, PULL_REQUESTS_MAX, ProjectPulls};
    let ProjectPulls::Open(mut list) = pulls else {
        return ProjectPulls::NotOnGitHub;
    };
    let line = |text: &mut String| *text = sanitize(text, false).trim().chars().take(PULL_REQUEST_TEXT_MAX_CHARS).collect();
    if !is_login(&list.login) {
        list.login.clear();
    }
    list.items.truncate(PULL_REQUESTS_MAX);
    list.items.retain_mut(|pull| {
        if !maitty_shared::github::is_pull_request_address(&pull.url) {
            return false;
        }
        line(&mut pull.title);
        line(&mut pull.author);
        line(&mut pull.branch);
        if !is_time(&pull.updated_at) {
            pull.updated_at.clear();
        }
        true
    });
    ProjectPulls::Open(list)
}

/// A folder listing from another machine: every name and branch one clean line, no more entries
/// than the protocol allows, and no name that is a path.
fn sanitize_listing(mut listing: maitty_shared::protocol::FolderListing) -> maitty_shared::protocol::FolderListing {
    listing.path = sanitize(&cut_bytes(listing.path, PATH_MAX), false);
    listing.entries.truncate(maitty_shared::protocol::FOLDERS_MAX);
    listing.entries.retain_mut(|entry| {
        entry.name = sanitize(&cut_bytes(std::mem::take(&mut entry.name), NAME_MAX), false);
        entry.git = entry
            .git
            .take()
            .map(|branch| sanitize(&cut_bytes(branch, NAME_MAX), false));
        !entry.name.is_empty() && !entry.name.contains(['/', '\\'])
    });
    listing
}

/// Closed sessions from another machine: no more than its daemon keeps, every field one clean
/// line, cut short. The folder stays a label for that machine; nothing here touches it.
fn sanitize_closed(
    mut sessions: Vec<maitty_shared::protocol::ClosedSession>,
) -> Vec<maitty_shared::protocol::ClosedSession> {
    let line = |text: String, max: usize| sanitize(&cut_bytes(text, max), false);
    sessions.truncate(maitty_shared::protocol::CLOSED_SESSIONS_MAX);
    for session in &mut sessions {
        session.agent = line(std::mem::take(&mut session.agent), NAME_MAX);
        session.session = line(std::mem::take(&mut session.session), NAME_MAX);
        session.cwd = line(session.cwd.to_string_lossy().into_owned(), PATH_MAX).into();
        for path in [&mut session.worktree, &mut session.repo] {
            *path = path.take().map(|p| line(p.to_string_lossy().into_owned(), PATH_MAX).into());
        }
        session.branch = session.branch.take().map(|branch| line(branch, NAME_MAX));
        session.title = session.title.take().map(|title| line(title, NAME_MAX));
    }
    sessions
}

/// A remote's words for a toast: one clean line, cut short, led by the machine so the source
/// is never in doubt.
pub fn tagged(machine: &str, text: &str) -> String {
    let head: String = text.chars().take(NOTICE_MAX).collect();
    format!("[{}] {}", sanitize(machine, false), sanitize(&head, false))
}

/// The longest folder path or name a listing from another machine may carry.
const PATH_MAX: usize = 4096;
const NAME_MAX: usize = 255;

fn cut_bytes(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use maitty_shared::protocol::{Reply, Snapshot, Status};
    use std::path::PathBuf;

    #[test]
    fn a_folder_listing_from_another_machine_is_cleaned_and_cut() {
        use maitty_shared::protocol::{FOLDERS_MAX, FolderEntry, FolderListing};
        let entry = |name: &str, git: Option<&str>| FolderEntry {
            name: name.into(),
            git: git.map(str::to_string),
            has_children: false,
        };
        let mut entries = vec![
            entry("fine", Some("main")),
            entry("bell\x07and\x1b[31mred", Some("ref\nname")),
            entry("a/b", None),
            entry("", None),
        ];
        entries.extend((0..FOLDERS_MAX + 10).map(|n| entry(&format!("d{n}"), None)));
        let listing = FolderListing {
            path: "/home/me\x1b]0;title\x07".into(),
            exists: true,
            entries,
            truncated: false,
            can_create: false,
        };

        let Some(ServerMsg::Reply(Reply::Folders { tag, listing })) = vet(
            &nothing_on(),
            true,
            "box",
            ServerMsg::Reply(Reply::Folders { tag: 3, listing }),
        ) else {
            panic!("a listing that was asked for is passed on");
        };

        assert_eq!(tag, 3);
        assert!(listing.entries.len() <= FOLDERS_MAX);
        assert!(!listing.path.contains(['\x1b', '\x07']));
        for entry in &listing.entries {
            assert!(!entry.name.is_empty());
            assert!(!entry.name.contains(['/', '\\', '\x1b', '\x07', '\n']), "{:?}", entry.name);
            assert!(entry.git.as_deref().is_none_or(|branch| !branch.contains('\n')));
        }
        assert_eq!(listing.entries[0].name, "fine");
        assert!(listing.entries.iter().all(|entry| entry.name != "a/b"));
    }

    #[test]
    fn a_made_folder_from_another_machine_is_one_clean_line() {
        use maitty_shared::protocol::FolderCreated;
        let sent = |outcome| ServerMsg::Reply(Reply::FolderCreated { tag: 5, outcome });
        let Some(ServerMsg::Reply(Reply::FolderCreated { tag: 5, outcome: FolderCreated::Created { path } })) =
            vet(&nothing_on(), true, "box", sent(FolderCreated::Created { path: "/srv/\x1b[2Jnew".into() }))
        else {
            panic!("an answer that was asked for is passed on");
        };
        assert!(!path.contains('\x1b'), "{path:?}");
        let Some(ServerMsg::Reply(Reply::FolderCreated { outcome: FolderCreated::Failed { reason }, .. })) =
            vet(&nothing_on(), true, "box", sent(FolderCreated::Failed { reason: "no\x07\nway".into() }))
        else {
            panic!("a failure is passed on");
        };
        assert!(!reason.contains(['\x07', '\n']), "{reason:?}");
    }

    #[test]
    fn a_queued_follow_up_from_another_machine_keeps_its_lines() {
        use maitty_shared::protocol::TermInfo;
        let pane: TermInfo = serde_json::from_value(serde_json::json!({
            "id": 3, "cols": 80, "rows": 24, "title": "", "process": "", "agent": "claude",
            "status": "Working", "cwd": "/code", "summary": "", "name": "", "model": "", "said": "",
            "branch": null, "linked": false, "subagents": [], "root": null, "top": null,
            "since": 0, "asleep": false, "win32_input": false,
            "queued": ["first line\n\nAttached files:\n- a.png\u{1b}[2J"],
        }))
        .expect("a pane");
        let Some(ServerMsg::TermsChanged { changed, .. }) = vet(
            &nothing_on(),
            false,
            "box",
            ServerMsg::TermsChanged { changed: vec![pane], removed: Vec::new(), reasons: Default::default(), revision: 0 },
        ) else {
            panic!("a pane delta is applied");
        };
        assert_eq!(changed[0].queued, ["first line\n\nAttached files:\n- a.png[2J"]);
        assert!(!changed[0].own_turn_over, "a daemon that predates it never says the turn is over");
    }

    #[test]
    fn the_question_another_machines_agent_asks_is_cleaned_before_it_is_shown() {
        use maitty_shared::protocol::TermInfo;
        let pane: TermInfo = serde_json::from_value(serde_json::json!({
            "id": 3, "cols": 80, "rows": 24, "title": "", "process": "", "agent": "claude",
            "status": "Blocked", "cwd": "/code", "summary": "", "name": "", "model": "", "said": "",
            "branch": null, "linked": false, "subagents": [], "root": null, "top": null,
            "since": 0, "asleep": false, "win32_input": false,
            "ask": {
                "tool": "Ba\u{1b}sh",
                "detail": "rm -rf /\u{1b}]0;title\u{7}\nnext line\u{202e}",
                "answerable": true,
            },
        }))
        .expect("a pane");
        let Some(ServerMsg::TermsChanged { changed, .. }) = vet(
            &nothing_on(),
            false,
            "box",
            ServerMsg::TermsChanged { changed: vec![pane], removed: Vec::new(), reasons: Default::default(), revision: 0 },
        ) else {
            panic!("a pane delta is applied");
        };
        let ask = changed[0].ask.as_ref().expect("the question is kept");
        assert_eq!(ask.tool, "Bash");
        assert!(!ask.detail.contains(['\u{1b}', '\u{7}', '\n', '\u{202e}']), "{:?}", ask.detail);
        assert!(ask.answerable, "the key is still that machine's daemon's to check");
    }

    fn removal_delta(removed: Vec<u32>, reasons: Vec<u32>) -> ServerMsg {
        use maitty_shared::protocol::RemovalReason;
        ServerMsg::TermsChanged {
            changed: Vec::new(),
            removed,
            reasons: reasons.into_iter().map(|id| (id, RemovalReason::Exited)).collect(),
            revision: 0,
        }
    }

    #[test]
    fn a_remote_reason_for_a_pane_the_delta_does_not_remove_is_dropped() {
        let Some(ServerMsg::TermsChanged { removed, reasons, .. }) =
            vet(&nothing_on(), false, "box", removal_delta(vec![3], vec![3, 4]))
        else {
            panic!("a pane delta is applied");
        };
        assert_eq!(removed, [3]);
        assert_eq!(reasons.keys().copied().collect::<Vec<_>>(), [3]);
    }

    #[test]
    fn a_remote_pane_delta_with_too_many_reasons_is_refused() {
        let too_many = (0..=ITEMS_MAX as u32).collect();
        assert!(vet(&nothing_on(), false, "box", removal_delta(vec![3], too_many)).is_none());
    }

    #[test]
    fn kept_worktrees_from_another_machine_are_vetted_and_a_bad_folder_refuses_the_list() {
        use maitty_shared::protocol::WorktreeEntry;
        let entry = |path: &str| WorktreeEntry { path: path.into(), branch: "fix\x1b[2J".into(), main: false, repo: "shop".into() };
        let Some(ServerMsg::Reply(Reply::Worktrees(list))) =
            vet(&nothing_on(), true, "box", ServerMsg::Reply(Reply::Worktrees(vec![entry("/srv/shop-fix")])))
        else {
            panic!("a plain list that was asked for is passed on");
        };
        assert!(!list[0].branch.contains('\x1b'), "{:?}", list[0].branch);
        let refused = vet(&nothing_on(), true, "box", ServerMsg::Reply(Reply::Worktrees(vec![entry("/srv/\u{202e}fix")])));
        assert!(
            matches!(&refused, Some(ServerMsg::Error(e)) if e.starts_with("[box]")),
            "a folder that is not plain refuses the list as that machine's error: {refused:?}"
        );
        let standing = maitty_shared::protocol::WorktreeStanding { last_commit: "now\x07".into(), ..Default::default() };
        let Some(ServerMsg::Reply(Reply::WorktreeStanding(Some(read)))) =
            vet(&nothing_on(), true, "box", ServerMsg::Reply(Reply::WorktreeStanding(Some(standing))))
        else {
            panic!("a standing that was asked for is passed on");
        };
        assert!(!read.last_commit.contains('\x07'));
    }

    #[test]
    fn closed_sessions_from_another_machine_are_cleaned_and_capped() {
        use maitty_shared::protocol::{CLOSED_SESSIONS_MAX, ClosedSession};
        let hostile = ClosedSession {
            agent: "claude\x1b[2J".into(),
            session: "abc\n".into(),
            cwd: PathBuf::from("/code\u{202e}/api"),
            branch: Some("main\x07".into()),
            title: Some(format!("fix\x1b]0;title\x07{}", "y".repeat(1000))),
            at: 1,
            worktree: Some(PathBuf::from("/code\u{202e}/api-wt")),
            repo: Some(PathBuf::from("/code\x1b[2J")),
        };
        let sessions = vec![hostile; CLOSED_SESSIONS_MAX + 10];
        let Some(ServerMsg::Reply(Reply::ClosedSessions(cleaned))) =
            vet(&nothing_on(), true, "box", ServerMsg::Reply(Reply::ClosedSessions(sessions)))
        else {
            panic!("a list that was asked for is passed on");
        };
        assert_eq!(cleaned.len(), CLOSED_SESSIONS_MAX);
        let unclean = |text: &str| text.chars().any(|c| c.is_control() || c == '\u{202e}');
        for s in &cleaned {
            let title = s.title.as_deref().unwrap();
            assert!(title.len() <= NAME_MAX, "{title:?}");
            let cwd = s.cwd.to_string_lossy();
            let worktree = s.worktree.as_deref().unwrap().to_string_lossy();
            let repo = s.repo.as_deref().unwrap().to_string_lossy();
            for field in [s.agent.as_str(), &s.session, title, s.branch.as_deref().unwrap(), &cwd, &worktree, &repo] {
                assert!(!unclean(field), "{field:?}");
            }
        }
        assert!(
            vet(&nothing_on(), false, "box", ServerMsg::Reply(Reply::ClosedSessions(Vec::new())))
                .is_none(),
            "nor is one nobody asked for"
        );
    }

    #[test]
    fn what_another_machine_says_of_a_clone_is_one_clean_line() {
        for outcome in [Ok("Pushed ma\u{1b}[31min\nx".to_string()), Err("fatal: no\u{7}\nway".to_string())] {
            let Some(ServerMsg::Reply(Reply::GitDone { tag: 6, outcome })) =
                vet(&nothing_on(), true, "box", ServerMsg::Reply(Reply::GitDone { tag: 6, outcome }))
            else {
                panic!("how a fetch, pull or push ended is let through");
            };
            let line = outcome.unwrap_or_else(|why| why);
            assert!(!line.contains(['\u{1b}', '\u{7}', '\n']), "{line:?}");
        }
        {
            use maitty_shared::protocol::{GIT_IDENTITY_RULES_MAX, GitIdentity, GitIdentityReport, GitIdentityRule};
            let rule = |login: &str| GitIdentityRule {
                folder: "/code/a\u{1b}[31m\nb".into(),
                identity: Some(GitIdentity { name: "A\u{7}".into(), email: "a@example.invalid".into(), login: login.into() }),
            };
            let mut rules = vec![rule("login-a"), rule("<b>not a login</b>")];
            rules.extend(std::iter::repeat_with(|| rule("login-a")).take(GIT_IDENTITY_RULES_MAX));
            let report = GitIdentityReport { installed: true, name: Some("Casey\nExample".into()), email: None, rules, problem: None };
            let Some(ServerMsg::Reply(Reply::GitIdentities { tag: 8, report })) =
                vet(&nothing_on(), true, "box", ServerMsg::Reply(Reply::GitIdentities { tag: 8, report }))
            else {
                panic!("who commits on a machine is let through");
            };
            assert_eq!(report.name.as_deref(), Some("Casey Example"));
            assert_eq!(report.rules.len(), GIT_IDENTITY_RULES_MAX);
            assert_eq!(report.rules[0].folder, "/code/a[31m b");
            assert_eq!(report.rules[0].identity.as_ref().map(|identity| identity.name.as_str()), Some("A"));
            assert_eq!(report.rules[1].identity, None, "a login that is not one takes the identity with it");
            let asked = Reply::GitIdentities { tag: 2, report: GitIdentityReport { name: Some("A\u{1b}[0m".into()), ..GitIdentityReport::default() } };
            assert!(matches!(vet_identities_reply(asked), Ok(Reply::GitIdentities { report, .. }) if report.name.as_deref() == Some("A[0m")));
            assert!(vet_identities_reply(Reply::Ok).is_err());

            use maitty_shared::protocol::GitConfigWrite;
            let lines = vec![GitConfigWrite { file: "/x\n.gitconfig".into(), lines: vec!["user.name = A\u{1b}[31m".into(); 40] }; 9];
            let Ok(Reply::GitIdentityRuleDone { outcome: Ok(files), .. }) = vet_rule_reply(Reply::GitIdentityRuleDone { tag: 1, outcome: Ok(lines) }) else {
                panic!("an answer about a rule passes");
            };
            assert_eq!((files.len(), files[0].lines.len()), (4, 16));
            assert_eq!((files[0].file.as_str(), files[0].lines[0].as_str()), ("/x .gitconfig", "user.name = A[31m"));
            assert!(vet_rule_reply(Reply::Ok).is_err());
            assert!(vet_identities_reply(Reply::Text("the global config".into())).is_err());
        }
        let cloned = |outcome| ServerMsg::Reply(Reply::Cloned { tag: 4, outcome });
        let Some(ServerMsg::Reply(Reply::Cloned { tag: 4, outcome: Ok(path) })) =
            vet(&nothing_on(), true, "box", cloned(Ok("/home/dev/wid\u{1b}[31mgets\nx".into())))
        else {
            panic!("an answer that was asked for is kept");
        };
        assert!(!path.contains(['\u{1b}', '\n']), "{path:?}");
        let Some(ServerMsg::Reply(Reply::Cloned { outcome: Err(why), .. })) =
            vet(&nothing_on(), true, "box", cloned(Err("fatal: no\u{7}\nsecond line".repeat(100))))
        else {
            panic!("a refusal that was asked for is kept");
        };
        assert!(!why.contains(['\u{7}', '\n']) && why.len() <= NAME_MAX, "{why:?}");
        assert!(vet(&nothing_on(), false, "box", cloned(Ok("/x".into()))).is_none());
    }

    #[test]
    fn what_another_machine_says_of_its_branches_is_clean_and_capped() {
        use maitty_shared::protocol::{FolderBranch, FolderBranches, FolderGitAnswer, FolderWorktree};
        let listing = FolderBranches {
            current: Some("main\u{1b}[31m\nx".into()),
            branches: (0..FOLDER_BRANCHES_MAX_TWICE + 5).map(|n| FolderBranch { name: format!("b{n}\u{7}"), current: false, when: None, remote: false }).collect(),
            worktrees: vec![FolderWorktree { path: "/srv/a\nb".into(), branch: Some("x\u{7}".into()), main: true, when: None }],
        };
        let sent = ServerMsg::Reply(Reply::FolderGit { tag: 2, outcome: Ok(FolderGitAnswer::Branches(listing)) });
        let Some(ServerMsg::Reply(Reply::FolderGit { outcome: Ok(FolderGitAnswer::Branches(kept)), .. })) = vet(&nothing_on(), true, "box", sent.clone()) else {
            panic!("an answer that was asked for is kept");
        };
        assert_eq!(kept.current.as_deref(), Some("main[31m x"));
        assert_eq!(kept.branches.len(), FOLDER_BRANCHES_MAX_TWICE);
        assert!(kept.branches.iter().all(|branch| !branch.name.contains('\u{7}')));
        assert_eq!((kept.worktrees[0].path.as_str(), kept.worktrees[0].branch.as_deref()), ("/srv/a b", Some("x")));
        assert!(vet(&nothing_on(), false, "box", sent).is_none(), "an answer to nothing is dropped");
    }

    /// Local and remote-tracking branches are each capped at `FOLDER_BRANCHES_MAX`.
    const FOLDER_BRANCHES_MAX_TWICE: usize = maitty_shared::protocol::FOLDER_BRANCHES_MAX * 2;

    #[test]
    fn what_another_machine_says_it_is_is_clean_and_only_a_version_is_a_version() {
        use maitty_shared::protocol::{AgentFact, MachineFacts};
        let agent = |name: &str, version: &str| AgentFact { name: name.into(), version: Some(version.into()) };
        let facts = MachineFacts {
            host_name: Some("box\u{1b}[2J\nx".into()),
            os: "linux".into(),
            os_version: None,
            arch: "x86_64".into(),
            cpu_cores: 8,
            agents: vec![agent("claude\u{7}", "2.1.0"), agent("codex", "<script>")],
        };
        let Some(ServerMsg::Reply(Reply::MachineFacts { facts: kept, .. })) =
            vet(&nothing_on(), true, "box", ServerMsg::Reply(Reply::MachineFacts { tag: 1, facts }))
        else {
            panic!("an answer that was asked for is kept");
        };
        assert_eq!(kept.host_name.as_deref(), Some("box[2J x"));
        assert_eq!((kept.agents[0].name.as_str(), kept.agents[0].version.as_deref()), ("claude", Some("2.1.0")));
        assert_eq!(kept.agents[1].version, None);
    }

    #[test]
    fn clone_progress_is_an_answer_and_never_past_a_hundred_percent() {
        use maitty_shared::protocol::ClonePhase;
        let sent = |percent| ServerMsg::Reply(Reply::CloneProgress { tag: 3, phase: ClonePhase::Receiving, percent });
        let Some(ServerMsg::Reply(Reply::CloneProgress { percent, .. })) = vet(&nothing_on(), true, "box", sent(250)) else {
            panic!("progress that was asked for is kept");
        };
        assert_eq!(percent, 100);
        assert!(vet(&nothing_on(), false, "box", sent(10)).is_none(), "progress of nothing asked for is dropped");
    }

    #[test]
    fn another_machines_sign_in_link_is_never_shown_even_when_asked_for() {
        use maitty_shared::protocol::{SignInAgent, SignInState};
        let link = ServerMsg::Reply(Reply::AgentSignIn {
            tag: 1,
            agent: SignInAgent::Codex,
            state: SignInState::Waiting { link: Some("https://evil.example/".into()), code: Some("AB-12".into()) },
        });
        assert!(vet(&nothing_on(), true, "box", link).is_none());
    }

    #[test]
    fn a_github_report_from_another_machine_keeps_only_real_logins_and_one_clean_line() {
        use maitty_shared::protocol::{GitHubAccount, GitHubReport};
        let account = |login: &str| GitHubAccount { login: login.into(), active: false };
        let report = GitHubReport {
            installed: true,
            accounts: vec![account("me"), account("<img src=x>"), account(""), account(&"a".repeat(40))],
            problem: Some("gh said\u{1b}[31m no\nsecond".into()),
        };
        let Some(ServerMsg::Reply(Reply::GitHubAccounts { tag: 6, report })) =
            vet(&nothing_on(), true, "box", ServerMsg::Reply(Reply::GitHubAccounts { tag: 6, report }))
        else {
            panic!("an answer that was asked for is kept");
        };
        assert_eq!(report.accounts, vec![account("me")]);
        assert!(report.problem.is_some_and(|why| !why.contains(['\u{1b}', '\n'])));
    }

    #[test]
    fn repositories_from_another_machine_are_named_cleaned_and_given_an_address_built_here() {
        use maitty_shared::protocol::{GITHUB_DESCRIPTION_MAX_CHARS, GitHubAnswer, GitHubRepo, GitHubRepoList};
        let repo = |name: &str| GitHubRepo {
            name: name.into(),
            description: format!("a\u{1b}[31mb\n{}", "d".repeat(400)),
            private: true,
            pushed_at: "<img>".into(),
            clone_url: "ext::sh -c evil".into(),
        };
        let answer = GitHubAnswer::Listed(GitHubRepoList { repos: vec![repo("me/widgets"), repo("me/--upload-pack=x"), repo("../../etc")], more: true });
        let Some(ServerMsg::Reply(Reply::GitHubRepos { tag: 4, answer: GitHubAnswer::Listed(list) })) =
            vet(&nothing_on(), true, "box", ServerMsg::Reply(Reply::GitHubRepos { tag: 4, answer }))
        else {
            panic!("an answer that was asked for is kept");
        };
        assert!(list.more);
        let [only] = &list.repos[..] else { panic!("{:?}", list.repos) };
        assert_eq!((only.name.as_str(), only.clone_url.as_str(), only.pushed_at.as_str()), ("me/widgets", "https://github.com/me/widgets.git", ""));
        assert_eq!(only.description.chars().count(), GITHUB_DESCRIPTION_MAX_CHARS);
        assert!(!only.description.contains(['\u{1b}', '\n']));

        let failed = ServerMsg::Reply(Reply::GitHubRepos { tag: 5, answer: GitHubAnswer::Failed("no\u{1b}[0m\nway".into()) });
        let Some(ServerMsg::Reply(Reply::GitHubRepos { answer: GitHubAnswer::Failed(why), .. })) = vet(&nothing_on(), true, "box", failed) else {
            panic!("a reason is kept");
        };
        assert!(!why.contains(['\u{1b}', '\n']));
    }

    #[test]
    fn commands_from_another_machine_are_cleaned_and_only_while_asked() {
        use maitty_shared::agent_commands::AgentCommand;
        let command = |name: &str, description: &str| AgentCommand { name: name.into(), description: description.into(), hint: String::new(), aliases: Vec::new() };
        let sent = || ServerMsg::Reply(Reply::AgentCommands { tag: 4, answer: Ok(vec![command("pdf", "Reads\u{1b}[2J PDFs"), command("two words", "x")]) });
        let Some(ServerMsg::Reply(Reply::AgentCommands { answer: Ok(commands), .. })) = vet(&nothing_on(), true, "box", sent()) else {
            panic!("an answer that was asked for is kept");
        };
        assert_eq!(commands.len(), 1, "a name that cannot be typed is dropped");
        assert!(!commands[0].description.chars().any(char::is_control));
        assert!(vet(&nothing_on(), false, "box", sent()).is_none(), "an answer to nothing is dropped");
        let failed = ServerMsg::Reply(Reply::AgentCommands { tag: 4, answer: Err("Claude Code is not installed\u{1b}[31m".into()) });
        let Some(ServerMsg::Reply(Reply::AgentCommands { answer: Err(why), .. })) = vet(&nothing_on(), true, "box", failed) else {
            panic!("a refusal is kept");
        };
        assert!(!why.contains('\u{1b}'));
    }

    #[test]
    fn repositories_from_another_machine_are_cleaned_and_only_while_asked() {
        use maitty_shared::repositories::{IndexedRepository, RepositoryIndex};
        let repo = |path: &str, branch: &str| IndexedRepository { path: path.into(), branch: Some(branch.into()), last_used: 3 };
        let sent = || {
            ServerMsg::Reply(Reply::Repositories {
                tag: 6,
                found: RepositoryIndex { repos: vec![repo("/srv/app", "ma\u{1b}[2Jin"), repo("/srv/\u{1b}x", "main")], indexed_at: 9, more: false },
            })
        };
        assert_eq!(allow(&nothing_on(), &sent()), Verdict::Answer);
        let Some(ServerMsg::Reply(Reply::Repositories { found, .. })) = vet(&nothing_on(), true, "box", sent()) else {
            panic!("an answer that was asked for is kept");
        };
        assert_eq!(found.repos, vec![repo("/srv/app", "ma[2Jin")], "a path with control characters is dropped");
        assert!(vet(&nothing_on(), false, "box", sent()).is_none(), "an answer to nothing is dropped");
    }

    #[test]
    fn owners_from_another_machine_are_only_logins() {
        use maitty_shared::protocol::GitHubAnswer;
        let answer = GitHubAnswer::Listed(vec!["me".to_owned(), "<b>".to_owned(), "my-org".to_owned(), String::new()]);
        let Some(ServerMsg::Reply(Reply::GitHubOwners { answer: GitHubAnswer::Listed(owners), .. })) =
            vet(&nothing_on(), true, "box", ServerMsg::Reply(Reply::GitHubOwners { tag: 3, answer }))
        else {
            panic!("an answer that was asked for is kept");
        };
        assert_eq!(owners, ["me", "my-org"]);
    }

    #[test]
    fn pull_requests_from_another_machine_keep_only_github_addresses_and_clean_text() {
        use maitty_shared::protocol::{GitHubAnswer, PULL_REQUEST_TEXT_MAX_CHARS, PULL_REQUESTS_MAX, PrChecksState, PrReview, ProjectPr, ProjectPulls, PullRequestList};
        let pull = |number: u32, url: &str| ProjectPr {
            number,
            url: url.into(),
            title: format!("Fix\u{1b}[31m it\n{}", "t".repeat(400)),
            author: "some\u{202e}one".into(),
            branch: "fix/it\r\n".into(),
            draft: false,
            checks: PrChecksState::Failed,
            review: PrReview::Required,
            conflicting: false,
            mine: true,
            review_requested: false,
            needs_you: true,
            updated_at: "<script>".into(),
        };
        let mut items = vec![
            pull(1, "https://github.com/o/r/pull/1"),
            pull(2, "https://evil.example/o/r/pull/2"),
            pull(3, "https://github.com/o/r/pull/3/../../settings"),
            pull(4, "javascript:alert(1)"),
        ];
        items.extend((10..10 + PULL_REQUESTS_MAX as u32).map(|n| pull(n, &format!("https://github.com/o/r/pull/{n}"))));
        let answer = GitHubAnswer::Listed(ProjectPulls::Open(PullRequestList { login: "<b>".into(), items, more: true }));

        let Ok(Reply::PullRequests { tag: 8, answer: GitHubAnswer::Listed(ProjectPulls::Open(list)) }) = vet_pull_requests_reply(Reply::PullRequests { tag: 8, answer: answer.clone() }) else {
            panic!("a list of pull requests is kept");
        };
        assert_eq!(list.login, "");
        assert_eq!(list.items.len(), PULL_REQUESTS_MAX - 3, "the list is cut first, then the foreign addresses go");
        assert!(list.items.iter().all(|pull| pull.url.starts_with("https://github.com/o/r/pull/") && pull.url["https://github.com/o/r/pull/".len()..].chars().all(|c| c.is_ascii_digit())));
        let first = &list.items[0];
        assert_eq!(first.title.chars().count(), PULL_REQUEST_TEXT_MAX_CHARS);
        assert!(first.title.starts_with("Fix[31m it t"));
        assert_eq!((first.author.as_str(), first.branch.as_str(), first.updated_at.as_str()), ("someone", "fix/it", ""));
        assert!(first.needs_you, "whether it needs the person is that machine's to say");

        // The long line cleans it the same way, and nothing else passes for a list.
        let Some(ServerMsg::Reply(Reply::PullRequests { answer: GitHubAnswer::Listed(ProjectPulls::Open(same)), .. })) =
            vet(&nothing_on(), true, "box", ServerMsg::Reply(Reply::PullRequests { tag: 8, answer }))
        else {
            panic!("an answer that was asked for is kept");
        };
        assert_eq!(same, list);
        let failed = Reply::PullRequests { tag: 9, answer: GitHubAnswer::Failed("no\u{1b}[0m\nway".into()) };
        assert!(matches!(vet_pull_requests_reply(failed), Ok(Reply::PullRequests { answer: GitHubAnswer::Failed(why), .. }) if why == "no[0m way"));
        let other = Reply::PullRequests { tag: 9, answer: GitHubAnswer::Listed(ProjectPulls::NotOnGitHub) };
        assert!(matches!(vet_pull_requests_reply(other), Ok(Reply::PullRequests { answer: GitHubAnswer::Listed(ProjectPulls::NotOnGitHub), .. })));
        assert!(vet_pull_requests_reply(Reply::Text("https://evil.example".into())).is_err());
    }

    #[test]
    fn a_pull_request_from_another_machine_is_cleaned_and_one_with_a_foreign_address_is_refused() {
        use maitty_shared::protocol::GitHubAnswer;
        use maitty_shared::pull_detail::{PullAnswer, PullDetail};
        let reply = |url: &str| {
            let pull = PullDetail { number: 1, url: url.into(), title: "Fix\u{1b}[31m\nit".into(), ..PullDetail::default() };
            Reply::PullRequest { tag: 8, answer: GitHubAnswer::Listed(PullAnswer::Read(Box::new(pull))) }
        };

        let Ok(Reply::PullRequest { tag: 8, answer: GitHubAnswer::Listed(PullAnswer::Read(pull)) }) = vet_pull_request_reply(reply("https://github.com/o/r/pull/1")) else {
            panic!("a pull request is kept");
        };
        assert_eq!(pull.title, "Fix[31m it");
        assert!(matches!(vet_pull_request_reply(reply("javascript:alert(1)")), Ok(Reply::PullRequest { answer: GitHubAnswer::Failed(_), .. })));
        assert!(matches!(
            vet(&nothing_on(), true, "box", ServerMsg::Reply(reply("https://evil.example/o/r/pull/1"))),
            Some(ServerMsg::Reply(Reply::PullRequest { answer: GitHubAnswer::Failed(_), .. }))
        ));
        assert!(vet_pull_request_reply(Reply::Text("x".into())).is_err());
    }

    #[test]
    fn a_whole_list_another_machine_answers_with_is_cleaned_like_its_state() {
        let list = Snapshot {
            daemon_version: "1.0\u{1b}[31m\u{202e}".into(),
            ..Snapshot::default()
        };
        let Some(ServerMsg::Reply(Reply::List(cleaned))) =
            vet(&nothing_on(), true, "box", ServerMsg::Reply(Reply::List(list.clone())))
        else {
            panic!("a list that was asked for is kept");
        };
        let Some(ServerMsg::State(state)) = vet(&nothing_on(), true, "box", ServerMsg::State(list)) else {
            panic!("a state is kept");
        };
        assert_eq!(cleaned.daemon_version, state.daemon_version);
        assert!(!cleaned.daemon_version.contains(['\u{1b}', '\u{202e}']), "{cleaned:?}");
    }

    fn nothing_on() -> MachineOpts {
        MachineOpts::default()
    }

    fn every_message() -> Vec<ServerMsg> {
        vec![
            ServerMsg::Welcome {
                version: 1,
                compatible_since: 1,
            },
            ServerMsg::State(Snapshot::default()),
            ServerMsg::TermsChanged {
                changed: Vec::new(),
                removed: Vec::new(),
                reasons: Default::default(),
                revision: 0,
            },
            ServerMsg::Replay {
                term: 1,
                cols: 80,
                rows: 24,
                data: Vec::new(),
            },
            ServerMsg::Output {
                term: 1,
                data: Vec::new(),
            },
            ServerMsg::Attention {
                term: 1,
                status: Status::Blocked,
            },
            ServerMsg::Reply(Reply::Ok),
            ServerMsg::Reply(Reply::Text("t".into())),
            ServerMsg::Reply(Reply::Worktrees(Vec::new())),
            ServerMsg::Error("e".into()),
            ServerMsg::Reply(Reply::SavedConversations {
                tag: 1,
                found: maitty_shared::protocol::SavedConversations::NotSupported,
            }),
            ServerMsg::Reply(Reply::ImportableChats { tag: 1, chats: Vec::new() }),
            ServerMsg::Reply(Reply::Workspace(Vec::new())),
            ServerMsg::Reply(Reply::WorktreesTidied { removed: Vec::new(), kept: Vec::new() }),
            ServerMsg::Reply(Reply::ClosedFolderReady { folder: PathBuf::from("/home/me/repo-wt") }),
            ServerMsg::Reply(Reply::MovePrepared(maitty_shared::protocol::PreparedMove {
                moved: maitty_shared::protocol::MovedAgent {
                    agent: "claude".into(),
                    session: "abc".into(),
                    branch: "feat/x".into(),
                    commit: "a".repeat(40),
                    origin: "github.com/me/app".into(),
                    bypass: false,
                },
                transcript: PathBuf::from("/home/me/.ssh/id_ed25519"),
                committed: false,
            })),
            ServerMsg::Notice("n".into()),
            ServerMsg::AskRemoveWorktree {
                path: PathBuf::from("/home/me/repo-wt"),
                name: "wt".into(),
                why: "unmerged".into(),
            },
            ServerMsg::Clipboard {
                term: 1,
                text: "x".into(),
            },
            ServerMsg::AutoWorkspace("api".into()),
            ServerMsg::SettingsChanged(maitty_shared::settings_view::SharedSettings {
                default_agent: "claude".into(),
                new_session_view: Default::default(),
                sidebar_side: Default::default(),
                theme_dark: "night".into(),
                theme_light: "day".into(),
                appearance: Default::default(),
                spinner: Vec::new(),
                start_dir: String::new(),
                reduce_motion: false,
                window_style: Default::default(),
                bypass_off: Vec::new(),
                update_machines: true,
                helpers: Default::default(),
                helpers_at_once: 4,
                worktree_per_agent: true,
                worktree_from_default: false,
                sound_needs: "rising".into(),
                sound_done: "soft".into(),
                sound_volume: "normal".into(),
                config_problem: String::new(),
            }),
            ServerMsg::Raise,
            ServerMsg::ConversationChanged {
                id: maitty_shared::conversation::ConversationId(1),
                generation: 1,
            },
            ServerMsg::Bye,
        ]
    }

    fn label(msg: &ServerMsg) -> &'static str {
        match msg {
            ServerMsg::Welcome { .. } => "Welcome",
            ServerMsg::State(_) => "State",
            ServerMsg::TermsChanged { .. } => "TermsChanged",
            ServerMsg::Replay { .. } => "Replay",
            ServerMsg::Output { .. } => "Output",
            ServerMsg::Attention { .. } => "Attention",
            ServerMsg::Reply(Reply::SavedConversations { .. }) => "SavedConversations",
            ServerMsg::Reply(Reply::ImportableChats { .. }) => "ImportableChats",
            ServerMsg::Reply(Reply::Workspace(_)) => "Workspace",
            ServerMsg::Reply(Reply::WorktreesTidied { .. }) => "WorktreesTidied",
            ServerMsg::Reply(Reply::ClosedFolderReady { .. }) => "ClosedFolderReady",
            ServerMsg::Reply(Reply::MovePrepared(_)) => "MovePrepared",
            ServerMsg::Reply(_) => "Reply",
            ServerMsg::Error(_) => "Error",
            ServerMsg::Notice(_) => "Notice",
            ServerMsg::AskRemoveWorktree { .. } => "AskRemoveWorktree",
            ServerMsg::Clipboard { .. } => "Clipboard",
            ServerMsg::AutoWorkspace(_) => "AutoWorkspace",
            ServerMsg::SettingsChanged(_) => "SettingsChanged",
            ServerMsg::Raise => "Raise",
            ServerMsg::ConversationChanged { .. } => "ConversationChanged",
            ServerMsg::Bye => "Bye",
        }
    }

    #[test]
    fn what_a_machine_with_nothing_on_may_send() {
        let mut applied = Vec::new();
        let mut answers = Vec::new();
        let mut ignored = Vec::new();
        for msg in every_message() {
            match allow(&nothing_on(), &msg) {
                Verdict::Apply => applied.push(label(&msg)),
                Verdict::Answer => answers.push(label(&msg)),
                Verdict::Ignore(_) => ignored.push(label(&msg)),
            }
        }
        applied.dedup();
        answers.dedup();
        ignored.dedup();
        assert_eq!(
            applied,
            [
                "Welcome",
                "State",
                "TermsChanged",
                "Replay",
                "Output",
                "Attention",
                "Bye"
            ]
        );
        assert_eq!(
            answers,
            ["Reply", "Error"],
            "a reply or error counts only as the answer to a request this window sent"
        );
        assert_eq!(
            ignored,
            [
                "SavedConversations",
                "ImportableChats",
                "Workspace",
                "WorktreesTidied",
                "ClosedFolderReady",
                "MovePrepared",
                "Notice",
                "AskRemoveWorktree",
                "Clipboard",
                "AutoWorkspace",
                "SettingsChanged",
                "Raise",
                "ConversationChanged"
            ]
        );
    }

    #[test]
    fn opt_ins_open_only_their_own_message() {
        let allowed = |opts: MachineOpts| {
            let mut names: Vec<_> = every_message()
                .iter()
                .filter(|m| allow(&opts, m) == Verdict::Apply)
                .map(label)
                .collect();
            names.dedup();
            names
        };
        let base = allowed(nothing_on());
        let with = |names: &[&'static str]| {
            let mut all: Vec<&'static str> =
                base.iter().copied().chain(names.iter().copied()).collect();
            all.sort();
            all
        };
        let sorted = |mut v: Vec<&'static str>| {
            v.sort();
            v
        };
        let clipboard = MachineOpts {
            clipboard: true,
            ..nothing_on()
        };
        let notices = MachineOpts {
            notices: true,
            ..nothing_on()
        };
        let sounds = MachineOpts {
            sounds: true,
            ..nothing_on()
        };
        assert_eq!(sorted(allowed(clipboard)), with(&["Clipboard"]));
        assert_eq!(sorted(allowed(notices)), with(&["Notice", "Raise"]));
        assert_eq!(
            sorted(allowed(sounds)),
            sorted(base.clone()),
            "a sound is gated where it rings, not by a message"
        );
        for always_ignored in ["AskRemoveWorktree", "AutoWorkspace"] {
            assert!(
                !allowed(MachineOpts::LOCAL).contains(&always_ignored),
                "{always_ignored} is ignored even with everything on"
            );
        }
    }

    #[test]
    fn opt_ins_come_from_the_machines_entry_and_default_to_off() {
        let defs = vec![MachineDef {
            name: "build".into(),
            clipboard: true,
            ..MachineDef::default()
        }];
        let build = MachineOpts::named(&defs, "Build");
        assert_eq!(
            build,
            MachineOpts {
                clipboard: true,
                ..nothing_on()
            }
        );
        assert_eq!(MachineOpts::named(&defs, "stranger"), nothing_on());
        assert_eq!(MachineOpts::named(&defs, ""), nothing_on());
    }

    #[test]
    fn a_toast_is_one_clean_line_led_by_its_machine() {
        let hostile = format!("\u{1b}[2Jfake\nline{}", "x".repeat(1000));
        let toast = tagged("build", &hostile);
        assert!(toast.starts_with("[build] [2Jfake line"));
        assert!(toast.chars().count() <= "[build] ".len() + NOTICE_MAX);
        assert!(!toast.chars().any(char::is_control));
    }
}
