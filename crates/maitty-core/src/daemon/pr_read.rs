//! One pull request in full (`Query::PullRequest`), as this machine's GitHub command line (`gh`)
//! reads it: `gh pr view` for what it says and `gh pr diff` for what it changes. Nothing is
//! written: no comment, review or merge.
//!
//! As with the list (`pr_list`, whose gate also holds these asks), a client asks and never a
//! timer, and all it puts on `gh`'s command line is the number. What `gh` prints is bounded here
//! before it is kept, and cleaned by `PullDetail::cleaned`.

use super::github::{active_login, first_line, gh};
use super::pr::{RawCheck, named_check, pull_request_url, review_of};
use super::pr_list::NOT_ON_GITHUB;
use crate::proc::{RunError, run_keeping};
use crate::protocol::{GitHubAnswer, PULL_REQUEST_TEXT_MAX_CHARS, PULL_REQUESTS_LIMIT_SECS};
use maitty_shared::hidden::sanitize;
use maitty_shared::pull_detail::{
    PULL_FILES_MAX, PULL_PATCH_MAX_BYTES, PullAnswer, PullCheck, PullDetail, PullFile, PullPatch, PullRemark, PullRemarkKind, PullState,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

const READ_LIMIT: Duration = Duration::from_secs(PULL_REQUESTS_LIMIT_SECS);
/// The most bytes of what `gh` prints that are read, for the pull request and for its diff.
const OUTPUT_MAX_BYTES: u64 = 8 * 1024 * 1024;
const JSON_FIELDS: &str = "number,url,title,author,state,isDraft,mergeable,reviewDecision,baseRefName,headRefName,body,statusCheckRollup,comments,reviews,files,changedFiles,additions,deletions,createdAt";
/// The line each file's part of a unified diff starts with. No line of a hunk can: those start
/// with a space, `+`, `-` or `\`.
const FILE_START: &str = "diff --git ";
/// What `gh` says when GitHub will not make a diff for a pull request this big.
const DIFF_TOO_BIG: [&str; 2] = ["http 406", "diff exceeded"];

/// Pull request `number` of the repository `folder` is in. Blocks while `gh` runs.
pub(super) fn read(folder: &Path, number: u32) -> GitHubAnswer<PullAnswer> {
    read_from(OsStr::new("gh"), folder, number, READ_LIMIT)
}

/// What a run of `gh pr …` printed, and whether there was more than is read.
struct Said {
    text: String,
    cut: bool,
}

/// Why a run of `gh pr …` gave nothing.
enum Refused {
    NotInstalled,
    NotOnGitHub,
    Failed(String),
}

fn ask(program: &OsStr, folder: &Path, args: &[&str], limit: Duration) -> Result<Said, Refused> {
    let mut command = gh(program);
    // git's own words are matched below (`NOT_ON_GITHUB`): keep them in English.
    command.current_dir(folder).env("LC_ALL", "C").args(args);
    let (ran, cut) = match run_keeping(&mut command, limit, OUTPUT_MAX_BYTES) {
        Ok(ran) => ran,
        Err(RunError::Missing) => return Err(Refused::NotInstalled),
        Err(RunError::Start(why)) => return Err(Refused::Failed(format!("couldn't run gh: {why}"))),
        Err(RunError::TimedOut) => return Err(Refused::Failed("gh did not answer in time".into())),
    };
    if ran.success {
        return Ok(Said { text: ran.stdout, cut });
    }
    let said = ran.stderr.to_ascii_lowercase();
    if NOT_ON_GITHUB.iter().any(|mark| said.contains(mark)) {
        return Err(Refused::NotOnGitHub);
    }
    Err(Refused::Failed(first_line(&ran.stderr).map_or_else(|| "gh could not read the pull request".to_owned(), line)))
}

/// One clean line of what a program said.
fn line(text: &str) -> String {
    sanitize(text, false).trim().chars().take(PULL_REQUEST_TEXT_MAX_CHARS).collect()
}

fn read_from(program: &OsStr, folder: &Path, number: u32, limit: Duration) -> GitHubAnswer<PullAnswer> {
    if !folder.is_dir() {
        return GitHubAnswer::Failed(format!("There is no folder {}", folder.to_string_lossy().replace('\\', "/")));
    }
    if let Err(answer) = active_login::<PullAnswer>(program) {
        return answer;
    }
    let number = number.to_string();
    // Both at once, so the pair takes no longer than one request may.
    let (view, diff) = std::thread::scope(|scope| {
        let diff = scope.spawn(|| ask(program, folder, &["pr", "diff", &number], limit));
        let view = ask(program, folder, &["pr", "view", &number, "--json", JSON_FIELDS], limit);
        (view, diff.join().unwrap_or_else(|_| Err(Refused::Failed("gh could not read the diff".into()))))
    });
    let view = match view {
        Ok(view) => view,
        Err(Refused::NotInstalled) => return GitHubAnswer::NotInstalled,
        Err(Refused::NotOnGitHub) => return GitHubAnswer::Listed(PullAnswer::NotOnGitHub),
        Err(Refused::Failed(why)) => return GitHubAnswer::Failed(why),
    };
    // Without its diff a pull request can still be read, so that failure is part of the answer.
    let (diff, problem) = match diff {
        Ok(said) => (Some(said), None),
        Err(Refused::Failed(why)) if DIFF_TOO_BIG.iter().any(|mark| why.to_ascii_lowercase().contains(mark)) => {
            (None, Some("This pull request is too large for GitHub to send its diff".to_owned()))
        }
        Err(Refused::Failed(why)) => (None, Some(why)),
        Err(_) => (None, Some("gh could not read the diff".to_owned())),
    };
    match parse(&view.text, diff.as_ref(), problem) {
        Some(pull) => GitHubAnswer::Listed(PullAnswer::Read(Box::new(pull))),
        None => GitHubAnswer::Failed("gh did not give the pull request".into()),
    }
}

/// A pull request as `gh pr view --json …` writes one. GitHub writes `null` where it has nothing.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    number: u32,
    url: String,
    title: Option<String>,
    author: Option<RawWho>,
    state: Option<String>,
    is_draft: Option<bool>,
    mergeable: Option<String>,
    review_decision: Option<String>,
    base_ref_name: Option<String>,
    head_ref_name: Option<String>,
    body: Option<String>,
    status_check_rollup: Option<Vec<RawCheck>>,
    comments: Option<Vec<RawRemark>>,
    reviews: Option<Vec<RawRemark>>,
    files: Option<Vec<RawFile>>,
    changed_files: Option<u32>,
    additions: Option<u32>,
    deletions: Option<u32>,
    created_at: Option<String>,
}

#[derive(Deserialize)]
struct RawWho {
    login: Option<String>,
}

/// A comment (`createdAt`) or a review (`state`, `submittedAt`).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRemark {
    author: Option<RawWho>,
    body: Option<String>,
    state: Option<String>,
    created_at: Option<String>,
    submitted_at: Option<String>,
}

#[derive(Deserialize)]
struct RawFile {
    path: String,
    additions: Option<u32>,
    deletions: Option<u32>,
}

fn login(who: Option<RawWho>) -> String {
    who.and_then(|who| who.login).unwrap_or_default()
}

fn remark(raw: RawRemark, review: bool) -> Option<PullRemark> {
    let kind = match raw.state.as_deref() {
        _ if !review => PullRemarkKind::Comment,
        // A review its author has not sent yet.
        Some("PENDING") => return None,
        Some("APPROVED") => PullRemarkKind::Approved,
        Some("CHANGES_REQUESTED") => PullRemarkKind::ChangesRequested,
        Some("COMMENTED") => PullRemarkKind::Reviewed,
        Some("DISMISSED") => PullRemarkKind::Dismissed,
        _ => PullRemarkKind::Unknown,
    };
    Some(PullRemark {
        author: login(raw.author),
        kind,
        body: raw.body.unwrap_or_default(),
        body_cut: false,
        at: raw.submitted_at.or(raw.created_at).unwrap_or_default(),
    })
}

/// The pull request in a `gh pr view --json …` answer with its `diff`, or with `problem` where
/// there is none. `None` when the text is not a pull request.
fn parse(json: &str, diff: Option<&Said>, problem: Option<String>) -> Option<PullDetail> {
    let raw: Raw = serde_json::from_str(json).ok()?;
    let checks = raw
        .status_check_rollup
        .unwrap_or_default()
        .iter()
        .map(|check| {
            let (name, state) = named_check(check);
            PullCheck { name: name.to_owned(), state }
        })
        .collect();
    let mut remarks: Vec<PullRemark> = raw
        .comments
        .into_iter()
        .flatten()
        .filter_map(|comment| remark(comment, false))
        .chain(raw.reviews.into_iter().flatten().filter_map(|review| remark(review, true)))
        .collect();
    // GitHub's times sort as text.
    remarks.sort_by(|a, b| a.at.cmp(&b.at));
    let files = files(raw.files.unwrap_or_default(), diff);
    let files_total = raw.changed_files.unwrap_or(0).max(u32::try_from(files.len()).unwrap_or(u32::MAX));
    PullDetail {
        number: raw.number,
        url: pull_request_url(&raw.url).ok()?,
        title: raw.title.unwrap_or_default(),
        author: login(raw.author),
        state: match raw.state.as_deref() {
            Some("OPEN") => PullState::Open,
            Some("MERGED") => PullState::Merged,
            Some("CLOSED") => PullState::Closed,
            _ => PullState::Unknown,
        },
        draft: raw.is_draft.unwrap_or(false),
        base: raw.base_ref_name.unwrap_or_default(),
        head: raw.head_ref_name.unwrap_or_default(),
        body: raw.body.unwrap_or_default(),
        body_cut: false,
        review: review_of(raw.review_decision.as_deref()),
        conflicting: raw.mergeable.as_deref() == Some("CONFLICTING"),
        checks,
        remarks,
        remarks_left_out: 0,
        files,
        files_total,
        additions: raw.additions.unwrap_or(0),
        deletions: raw.deletions.unwrap_or(0),
        diff_problem: problem,
        created_at: raw.created_at.unwrap_or_default(),
    }
    .cleaned()
}

/// The changed files: those of the diff in its order, then any GitHub lists that the diff does
/// not reach.
fn files(listed: Vec<RawFile>, diff: Option<&Said>) -> Vec<PullFile> {
    let counts: HashMap<&str, (u32, u32)> =
        listed.iter().map(|file| (file.path.as_str(), (file.additions.unwrap_or(0), file.deletions.unwrap_or(0)))).collect();
    let mut sections = diff.map_or_else(Vec::new, |said| sections(&said.text));
    // A diff that was cut off ends in the middle of a file.
    let broken = diff.is_some_and(|said| said.cut).then(|| sections.len().saturating_sub(1));
    sections.truncate(PULL_FILES_MAX);
    let mut files: Vec<PullFile> = sections
        .into_iter()
        .enumerate()
        .map(|(at, section)| {
            let mut file = file_of(section);
            if let Some(&(additions, deletions)) = counts.get(file.path.as_str()) {
                (file.additions, file.deletions) = (additions, deletions);
            }
            if broken == Some(at) {
                (file.patch, file.shown) = (String::new(), PullPatch::TooLarge);
            }
            file
        })
        .collect();
    let seen: std::collections::HashSet<String> = files.iter().map(|file| file.path.clone()).collect();
    let missing = if broken.is_some() { PullPatch::TooLarge } else { PullPatch::Missing };
    let rest = listed.into_iter().filter(|file| !seen.contains(&file.path)).map(|file| PullFile {
        additions: file.additions.unwrap_or(0),
        deletions: file.deletions.unwrap_or(0),
        path: file.path,
        patch: String::new(),
        shown: missing,
    });
    files.extend(rest.take(PULL_FILES_MAX.saturating_sub(files.len())));
    files
}

/// A unified diff cut into the part for each file.
fn sections(diff: &str) -> Vec<&str> {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(diff.match_indices('\n').map(|(at, _)| at + 1))
        .filter(|&at| diff[at..].starts_with(FILE_START))
        .collect();
    starts.iter().enumerate().map(|(n, &start)| &diff[start..starts.get(n + 1).copied().unwrap_or(diff.len())]).collect()
}

/// One file's part of a diff: its path, its counts, and the text to show.
fn file_of(section: &str) -> PullFile {
    let mut in_hunk = false;
    let (mut additions, mut deletions) = (0u32, 0u32);
    let (mut old, mut new, mut renamed) = (None, None, None);
    let mut binary = false;
    for text in section.lines() {
        if text.starts_with("@@") {
            in_hunk = true;
        } else if in_hunk {
            match text.as_bytes().first() {
                Some(b'+') => additions = additions.saturating_add(1),
                Some(b'-') => deletions = deletions.saturating_add(1),
                _ => {}
            }
        } else if let Some(path) = text.strip_prefix("--- ") {
            old = side(path, "a/");
        } else if let Some(path) = text.strip_prefix("+++ ") {
            new = side(path, "b/");
        } else if let Some(path) = text.strip_prefix("rename to ").or_else(|| text.strip_prefix("copy to ")) {
            renamed = Some(unquote(path));
        } else if text.starts_with("Binary files ") || text.starts_with("GIT binary patch") {
            binary = true;
        }
    }
    // A file with no `---`/`+++` lines (binary, or only its mode changed) is named by its first
    // line, `diff --git a/<path> b/<path>`.
    let first = || {
        let names = section.lines().next().unwrap_or_default().strip_prefix(FILE_START).unwrap_or_default();
        names.rfind(" b/").map(|at| names[at + 3..].to_owned()).unwrap_or_else(|| names.to_owned())
    };
    let path = new.or(renamed).or(old).unwrap_or_else(first);
    let shown = match (binary, in_hunk) {
        (true, _) => PullPatch::Binary,
        (false, true) => PullPatch::Shown,
        (false, false) => PullPatch::NoLines,
    };
    // One too long to be passed on is not copied.
    let (patch, shown) = if section.len() > PULL_PATCH_MAX_BYTES {
        (String::new(), PullPatch::TooLarge)
    } else {
        (section.trim_end_matches('\n').to_owned(), shown)
    };
    PullFile { path, additions, deletions, patch, shown }
}

/// The path on a `---` or `+++` line; `None` for the side a file is not on (`/dev/null`).
fn side(text: &str, prefix: &str) -> Option<String> {
    // git ends a name that has a space in it with a tab.
    let name = unquote(text.trim_end_matches(['\t', '\r']));
    name.strip_prefix(prefix).map(str::to_owned)
}

/// A path as git writes it, which puts one with unusual bytes in quotes and escapes them.
fn unquote(text: &str) -> String {
    let Some(inner) = text.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) else {
        return text.to_owned();
    };
    let mut bytes = Vec::with_capacity(inner.len());
    let mut rest = inner.as_bytes().iter().copied().peekable();
    while let Some(byte) = rest.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        match rest.next() {
            Some(first @ b'0'..=b'7') => {
                let mut value = u32::from(first - b'0');
                for _ in 0..2 {
                    if let Some(next @ b'0'..=b'7') = rest.peek().copied() {
                        value = value * 8 + u32::from(next - b'0');
                        rest.next();
                    }
                }
                bytes.push(value as u8);
            }
            Some(b't') => bytes.push(b'\t'),
            Some(b'n') => bytes.push(b'\n'),
            Some(other) => bytes.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{PrChecksState, PrReview};
    use std::path::PathBuf;

    const SIGNED_IN: &str = r#"{"hosts":{"github.com":[{"state":"success","active":true,"host":"github.com","login":"me"}]}}"#;
    const NOBODY: &str = r#"{"hosts":{}}"#;

    const VIEWED: &str = r#"{
        "number":12,"url":"https://github.com/o/r/pull/12","title":"Fix the cart","author":{"login":"ana"},"state":"OPEN",
        "isDraft":false,"mergeable":"MERGEABLE","reviewDecision":"CHANGES_REQUESTED","baseRefName":"main","headRefName":"fix/cart",
        "body":"Why it broke.\r\n","createdAt":"2026-01-01T00:00:00Z","additions":3,"deletions":1,"changedFiles":4,
        "statusCheckRollup":[{"name":"test","status":"COMPLETED","conclusion":"FAILURE"},{"context":"ci","state":"SUCCESS"}],
        "comments":[{"author":{"login":"bo"},"body":"Second","createdAt":"2026-01-03T00:00:00Z"}],
        "reviews":[{"author":{"login":"cy"},"body":"First","state":"CHANGES_REQUESTED","submittedAt":"2026-01-02T00:00:00Z"},
                   {"author":{"login":"me"},"body":"Not sent","state":"PENDING","submittedAt":null}],
        "files":[{"path":"src/cart.rs","additions":2,"deletions":1},{"path":"logo.png","additions":0,"deletions":0},{"path":"later.rs","additions":1,"deletions":0}]
    }"#;

    const DIFF: &str = "diff --git a/src/cart.rs b/src/cart.rs\nindex 1..2 100644\n--- a/src/cart.rs\n+++ b/src/cart.rs\n@@ -1,2 +1,3 @@\n a\n--- not a header\n+b\n+++ not one either\ndiff --git a/logo.png b/logo.png\nnew file mode 100644\nBinary files /dev/null and b/logo.png differ\n";

    fn said(text: &str, cut: bool) -> Said {
        Said { text: text.into(), cut }
    }

    #[test]
    fn a_pull_request_is_read_with_its_checks_its_talk_in_order_and_each_files_diff() {
        let pull = parse(VIEWED, Some(&said(DIFF, false)), None).unwrap();

        assert_eq!((pull.number, pull.title.as_str(), pull.author.as_str(), pull.state), (12, "Fix the cart", "ana", PullState::Open));
        assert_eq!((pull.head.as_str(), pull.base.as_str(), pull.body.as_str()), ("fix/cart", "main", "Why it broke.\n"));
        assert_eq!(pull.review, PrReview::ChangesRequested);
        let checks: Vec<_> = pull.checks.iter().map(|check| (check.name.as_str(), check.state)).collect();
        assert_eq!(checks, [("test", PrChecksState::Failed), ("ci", PrChecksState::Passed)]);
        let talk: Vec<_> = pull.remarks.iter().map(|remark| (remark.author.as_str(), remark.kind)).collect();
        assert_eq!(talk, [("cy", PullRemarkKind::ChangesRequested), ("bo", PullRemarkKind::Comment)]);
        let files: Vec<_> = pull.files.iter().map(|file| (file.path.as_str(), file.additions, file.deletions, file.shown)).collect();
        assert_eq!(files, [("src/cart.rs", 2, 1, PullPatch::Shown), ("logo.png", 0, 0, PullPatch::Binary), ("later.rs", 1, 0, PullPatch::Missing)]);
        assert!(pull.files[0].patch.starts_with("diff --git a/src/cart.rs") && pull.files[0].patch.ends_with("+++ not one either"));
        assert_eq!(pull.files_total, 4);
        assert_eq!(parse("not a pull request", None, None), None);
    }

    #[test]
    fn a_diff_names_each_file_whatever_happened_to_it() {
        let diff = "diff --git a/old.txt b/old.txt\ndeleted file mode 100644\n--- a/old.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n\
                    diff --git a/a.txt b/b c.txt\nsimilarity index 100%\nrename from a.txt\nrename to b c.txt\n\
                    diff --git \"a/caf\\303\\251\" \"b/caf\\303\\251\"\n--- \"a/caf\\303\\251\"\n+++ \"b/caf\\303\\251\"\n@@ -1 +1 @@\n-x\n+y\n\
                    diff --git a/run.sh b/run.sh\nold mode 100644\nnew mode 100755\n";

        let files = files(Vec::new(), Some(&said(diff, false)));

        let read: Vec<_> = files.iter().map(|file| (file.path.as_str(), file.shown)).collect();
        assert_eq!(read, [("old.txt", PullPatch::Shown), ("b c.txt", PullPatch::NoLines), ("café", PullPatch::Shown), ("run.sh", PullPatch::NoLines)]);
        assert_eq!((files[0].additions, files[0].deletions), (0, 1));
    }

    #[test]
    fn a_huge_diff_is_bounded_and_says_which_files_are_left_out() {
        let big = format!("diff --git a/big b/big\n--- a/big\n+++ b/big\n@@ -0,0 +1 @@\n+{}\n", "x".repeat(PULL_PATCH_MAX_BYTES));
        let many: String = (0..PULL_FILES_MAX + 5).map(|n| format!("diff --git a/{n} b/{n}\n--- a/{n}\n+++ b/{n}\n@@ -0,0 +1 @@\n+x\n")).collect();

        let one = files(Vec::new(), Some(&said(&big, false)));
        assert_eq!((one[0].shown, one[0].patch.len(), one[0].additions), (PullPatch::TooLarge, 0, 1));
        assert_eq!(files(Vec::new(), Some(&said(&many, false))).len(), PULL_FILES_MAX);

        // The file the output was cut in, and the ones after it, are too large to show.
        let listed = vec![RawFile { path: "after".into(), additions: Some(1), deletions: None }];
        let cut = files(listed, Some(&said(DIFF, true)));
        let read: Vec<_> = cut.iter().map(|file| (file.path.as_str(), file.shown)).collect();
        assert_eq!(read, [("src/cart.rs", PullPatch::Shown), ("logo.png", PullPatch::TooLarge), ("after", PullPatch::TooLarge)]);
    }

    /// A program called `gh`, in a folder of its own: it prints `auth` for `auth …`, and for
    /// `pr view` and `pr diff` writes what it was asked beside itself and says what it was given.
    fn fake_gh(root: &Path, auth: &str, view: &str, diff: (&str, &str, i32)) -> PathBuf {
        std::fs::create_dir_all(root).unwrap();
        for (name, text) in [("auth.txt", auth), ("view.txt", view), ("diff.txt", diff.0), ("diff-err.txt", diff.1)] {
            std::fs::write(root.join(name), text).unwrap();
        }
        let status = diff.2;
        if cfg!(windows) {
            let program = root.join("gh.cmd");
            let script = format!(
                "@echo off\r\nif \"%1\"==\"auth\" (\r\n  type \"%~dp0auth.txt\"\r\n  exit /b 0\r\n)\r\nif \"%2\"==\"view\" (\r\n  >\"%~dp0view-args.txt\" echo %*\r\n  type \"%~dp0view.txt\"\r\n  exit /b 0\r\n)\r\n>\"%~dp0diff-args.txt\" echo %*\r\ntype \"%~dp0diff.txt\"\r\ntype \"%~dp0diff-err.txt\" 1>&2\r\nexit /b {status}\r\n"
            );
            std::fs::write(&program, script).unwrap();
            program
        } else {
            let program = root.join("gh");
            let script = format!(
                "#!/bin/sh\nhere=\"$(dirname \"$0\")\"\nif [ \"$1\" = auth ]; then cat \"$here/auth.txt\"; exit 0; fi\nif [ \"$2\" = view ]; then echo \"$@\" > \"$here/view-args.txt\"; cat \"$here/view.txt\"; exit 0; fi\necho \"$@\" > \"$here/diff-args.txt\"\ncat \"$here/diff.txt\"\ncat \"$here/diff-err.txt\" >&2\nexit {status}\n"
            );
            crate::test_support::write_program(&program, &script);
            program
        }
    }

    fn asked(root: &Path, which: &str) -> String {
        std::fs::read_to_string(root.join(which)).unwrap_or_default().replace('"', "").trim().to_owned()
    }

    #[test]
    fn gh_is_asked_for_the_number_alone_and_only_reads() {
        let root = crate::daemon::persist::scratch_dir();
        let bin = root.path().join("bin");
        let program = fake_gh(&bin, SIGNED_IN, VIEWED, (DIFF, "", 0));

        let GitHubAnswer::Listed(PullAnswer::Read(pull)) = read_from(program.as_os_str(), root.path(), 12, READ_LIMIT) else {
            panic!("a signed-in machine reads the pull request");
        };

        assert_eq!(pull.files.len(), 3);
        assert_eq!(asked(&bin, "view-args.txt"), format!("pr view 12 --json {JSON_FIELDS}"));
        assert_eq!(asked(&bin, "diff-args.txt"), "pr diff 12");
    }

    #[test]
    fn a_pull_request_is_still_read_when_github_will_not_send_its_diff() {
        let root = crate::daemon::persist::scratch_dir();
        let refused = ("", "could not find pull request diff: HTTP 406: Sorry, the diff exceeded the maximum number of lines (20000)", 1);
        let program = fake_gh(&root.path().join("bin"), SIGNED_IN, VIEWED, refused);

        let GitHubAnswer::Listed(PullAnswer::Read(pull)) = read_from(program.as_os_str(), root.path(), 12, READ_LIMIT) else {
            panic!("the description is still there");
        };

        assert_eq!(pull.diff_problem.as_deref(), Some("This pull request is too large for GitHub to send its diff"));
        assert_eq!(pull.files.len(), 3);
        assert!(pull.files.iter().all(|file| file.shown == PullPatch::Missing));
    }

    #[test]
    fn a_machine_without_gh_or_a_sign_in_and_an_answer_that_is_not_one_each_say_so() {
        let root = crate::daemon::persist::scratch_dir();
        std::fs::create_dir_all(root.path()).unwrap();
        let missing = root.path().join("no-such-program");
        assert_eq!(read_from(missing.as_os_str(), root.path(), 1, READ_LIMIT), GitHubAnswer::NotInstalled);

        let program = fake_gh(&root.path().join("out"), NOBODY, VIEWED, (DIFF, "", 0));
        assert_eq!(read_from(program.as_os_str(), root.path(), 1, READ_LIMIT), GitHubAnswer::NotSignedIn);
        assert_eq!(asked(&root.path().join("out"), "view-args.txt"), "", "gh is asked for nothing");

        let program = fake_gh(&root.path().join("odd"), SIGNED_IN, "{}", (DIFF, "", 0));
        assert!(matches!(read_from(program.as_os_str(), root.path(), 1, READ_LIMIT), GitHubAnswer::Failed(_)));
        assert!(matches!(read_from(program.as_os_str(), &root.path().join("gone"), 1, READ_LIMIT), GitHubAnswer::Failed(_)));
    }
}
