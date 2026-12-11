//! One pull request in full (`Query::PullRequest`), for reading it inside the app: what it says,
//! its checks, its comments and reviews, and its changed files with their diffs.
//!
//! All of it is what people on GitHub wrote. `PullDetail::cleaned` is the one place that bounds
//! it and takes out what could mislead a screen; the daemon that reads it runs it, and so does
//! whoever receives it from another machine.

use crate::github::{is_pull_request_address, is_time};
use crate::hidden::{is_invisible, sanitize};
use crate::protocol::{PULL_REQUEST_TEXT_MAX_CHARS, PrChecksState, PrReview};
use serde::{Deserialize, Serialize};

/// The most characters of a description that are passed on.
pub const PULL_BODY_MAX_CHARS: usize = 60_000;
/// The most characters of one comment or review that are passed on.
pub const PULL_REMARK_MAX_CHARS: usize = 10_000;
/// The most comments and reviews one answer carries: the newest.
pub const PULL_REMARKS_MAX: usize = 100;
/// The most checks one answer carries.
pub const PULL_CHECKS_MAX: usize = 100;
/// The most changed files one answer carries.
pub const PULL_FILES_MAX: usize = 300;
/// The most bytes of one file's diff; a longer one is left out whole.
pub const PULL_PATCH_MAX_BYTES: usize = 200 * 1024;
/// The most bytes of diff one answer carries, over all its files.
pub const PULL_DIFF_MAX_BYTES: usize = 2 * 1024 * 1024;
/// The longest path of a changed file, in characters.
const PATH_MAX_CHARS: usize = 1024;
/// Stands where a diff holds a character that draws as nothing or reorders the line.
const HIDDEN_MARK: char = '\u{fffd}';

/// What `Query::PullRequest` found once `gh` is there and signed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullAnswer {
    /// The folder is in no repository that GitHub hosts.
    NotOnGitHub,
    Read(Box<PullDetail>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PullState {
    Open,
    Merged,
    Closed,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullDetail {
    pub number: u32,
    /// `https://github.com/<owner>/<repo>/pull/<number>` and nothing more.
    pub url: String,
    pub title: String,
    /// Who opened it; empty when unknown.
    pub author: String,
    pub state: PullState,
    pub draft: bool,
    /// The branch it goes into.
    pub base: String,
    /// The branch it comes from.
    pub head: String,
    /// The description, as the markdown its author wrote.
    pub body: String,
    /// True when the description is longer than what is given.
    pub body_cut: bool,
    pub review: PrReview,
    pub conflicting: bool,
    pub checks: Vec<PullCheck>,
    /// Comments and reviews, oldest first.
    pub remarks: Vec<PullRemark>,
    /// How many older comments and reviews are not given.
    pub remarks_left_out: u32,
    pub files: Vec<PullFile>,
    /// How many files it changes, which can be more than are given.
    pub files_total: u32,
    pub additions: u32,
    pub deletions: u32,
    /// One line saying why there are no diffs at all, when there are none.
    pub diff_problem: Option<String>,
    /// As GitHub writes a time; empty when unknown.
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullCheck {
    pub name: String,
    /// `Running`, `Failed` or `Passed`.
    pub state: PrChecksState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PullRemarkKind {
    /// A comment on the conversation.
    Comment,
    /// A review that approved.
    Approved,
    /// A review that asked for changes.
    ChangesRequested,
    /// A review that did neither.
    Reviewed,
    /// A review that was set aside.
    Dismissed,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRemark {
    /// Empty when unknown.
    pub author: String,
    pub kind: PullRemarkKind,
    /// Markdown; empty for a review that said nothing besides its verdict.
    pub body: String,
    pub body_cut: bool,
    /// As GitHub writes a time; empty when unknown.
    pub at: String,
}

/// Why a changed file has a diff to show, or has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PullPatch {
    Shown,
    Binary,
    /// Renamed or its mode changed, with no line changed.
    NoLines,
    /// Longer than an answer carries.
    TooLarge,
    /// GitHub gave no diff for it.
    Missing,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullFile {
    pub path: String,
    pub additions: u32,
    pub deletions: u32,
    /// Its part of the unified diff, git's header lines included; empty unless `shown` is `Shown`,
    /// `Binary` or `NoLines`.
    pub patch: String,
    pub shown: PullPatch,
}

/// One line, no longer than a list passes on.
fn line(text: &str) -> String {
    sanitize(text, false).trim().chars().take(PULL_REQUEST_TEXT_MAX_CHARS).collect()
}

/// Text of several lines, keeping its line breaks and tabs and nothing else that is not drawn,
/// at most `most` characters. The flag says it was cut.
fn text(raw: &str, most: usize) -> (String, bool) {
    let mut kept = raw.chars().filter(|&c| c == '\n' || c == '\t' || !(c.is_control() || is_invisible(c)));
    let out: String = kept.by_ref().take(most).collect();
    let cut = kept.next().is_some();
    (out, cut)
}

/// A diff made safe to draw. A hidden character is shown as a mark rather than dropped, so a
/// reader can tell the line is not what it looks like.
fn patch_text(raw: &str) -> String {
    raw.chars()
        .filter(|&c| c != '\r')
        .map(|c| match c {
            '\n' | '\t' => c,
            c if c.is_control() || is_invisible(c) => HIDDEN_MARK,
            c => c,
        })
        .collect()
}

fn time(raw: String) -> String {
    if is_time(&raw) { raw } else { String::new() }
}

impl PullDetail {
    /// The same pull request, bounded and safe to draw. `None` when its address is not a GitHub
    /// pull request's, since a click opens it. Running it again changes nothing.
    pub fn cleaned(mut self) -> Option<Self> {
        if !is_pull_request_address(&self.url) {
            return None;
        }
        self.title = line(&self.title);
        self.author = line(&self.author);
        self.base = line(&self.base);
        self.head = line(&self.head);
        let (body, cut) = text(&self.body, PULL_BODY_MAX_CHARS);
        self.body = body;
        self.body_cut |= cut;
        self.created_at = time(self.created_at);
        self.diff_problem = self.diff_problem.map(|why| line(&why));

        self.checks.truncate(PULL_CHECKS_MAX);
        for check in &mut self.checks {
            check.name = line(&check.name);
        }

        let over = self.remarks.len().saturating_sub(PULL_REMARKS_MAX);
        self.remarks.drain(..over);
        self.remarks_left_out = self.remarks_left_out.saturating_add(u32::try_from(over).unwrap_or(u32::MAX));
        for remark in &mut self.remarks {
            remark.author = line(&remark.author);
            let (body, cut) = text(&remark.body, PULL_REMARK_MAX_CHARS);
            remark.body = body;
            remark.body_cut |= cut;
            remark.at = time(std::mem::take(&mut remark.at));
        }

        self.files.truncate(PULL_FILES_MAX);
        let mut room = PULL_DIFF_MAX_BYTES;
        for file in &mut self.files {
            file.path = sanitize(&file.path, false).chars().take(PATH_MAX_CHARS).collect();
            if file.patch.is_empty() {
                continue;
            }
            // Measured before and after cleaning: a mark is longer than the character it stands for.
            let clean = if file.patch.len() > PULL_PATCH_MAX_BYTES { None } else { Some(patch_text(&file.patch)) };
            match clean.filter(|patch| patch.len() <= PULL_PATCH_MAX_BYTES.min(room)) {
                Some(patch) => {
                    room -= patch.len();
                    file.patch = patch;
                }
                None => {
                    file.patch = String::new();
                    file.shown = PullPatch::TooLarge;
                }
            }
        }
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull() -> PullDetail {
        PullDetail { number: 1, url: "https://github.com/o/r/pull/1".into(), ..PullDetail::default() }
    }

    fn file(patch: String) -> PullFile {
        PullFile { path: "a\u{202e}.rs".into(), additions: 1, deletions: 0, patch, shown: PullPatch::Shown }
    }

    #[test]
    fn what_people_wrote_is_bounded_and_nothing_hidden_gets_through() {
        let remark = PullRemark { author: "an\u{1b}a\n".into(), kind: PullRemarkKind::Comment, body: "r".repeat(PULL_REMARK_MAX_CHARS + 1), body_cut: false, at: "<b>".into() };
        let raw = PullDetail {
            title: format!("Fix\u{1b}[31m it\n{}", "t".repeat(400)),
            body: "one\r\n\ttwo\u{200b}\u{1b}".into(),
            checks: vec![PullCheck { name: "te\u{7}st".into(), state: PrChecksState::Passed }; PULL_CHECKS_MAX + 1],
            remarks: vec![remark; PULL_REMARKS_MAX + 2],
            files: vec![file("@@ -1 +1 @@\r\n+\ta\u{202e}b\u{1b}\n".into()); PULL_FILES_MAX + 1],
            created_at: "yesterday".into(),
            ..pull()
        };

        let clean = raw.cleaned().unwrap();

        assert_eq!(clean.title.chars().count(), PULL_REQUEST_TEXT_MAX_CHARS);
        assert!(clean.title.starts_with("Fix[31m it t"));
        assert_eq!((clean.body.as_str(), clean.body_cut, clean.created_at.as_str()), ("one\n\ttwo", false, ""));
        assert_eq!((clean.checks.len(), clean.checks[0].name.as_str()), (PULL_CHECKS_MAX, "test"));
        assert_eq!((clean.remarks.len(), clean.remarks_left_out), (PULL_REMARKS_MAX, 2));
        let first = &clean.remarks[0];
        assert_eq!((first.author.as_str(), first.body.len(), first.body_cut, first.at.as_str()), ("ana", PULL_REMARK_MAX_CHARS, true, ""));
        assert_eq!(clean.files.len(), PULL_FILES_MAX);
        assert_eq!(clean.files[0].path, "a.rs");
        assert_eq!(clean.files[0].patch, "@@ -1 +1 @@\n+\ta\u{fffd}b\u{fffd}\n");
        assert_eq!(clean.clone().cleaned(), Some(clean), "cleaning twice changes nothing");
    }

    #[test]
    fn a_diff_too_long_for_one_file_or_for_the_answer_is_left_out_whole() {
        let mut files = vec![file("x".repeat(PULL_PATCH_MAX_BYTES + 1))];
        files.extend((0..PULL_DIFF_MAX_BYTES / PULL_PATCH_MAX_BYTES + 1).map(|_| file("x".repeat(PULL_PATCH_MAX_BYTES))));

        let clean = PullDetail { files, ..pull() }.cleaned().unwrap();

        assert_eq!((clean.files[0].patch.len(), clean.files[0].shown), (0, PullPatch::TooLarge));
        assert_eq!(clean.files[1].shown, PullPatch::Shown);
        assert_eq!(clean.files.last().unwrap().shown, PullPatch::TooLarge);
        assert!(clean.files.iter().map(|file| file.patch.len()).sum::<usize>() <= PULL_DIFF_MAX_BYTES);
    }

    #[test]
    fn an_address_that_is_not_a_pull_requests_is_refused() {
        for url in ["javascript:alert(1)", "https://evil.example/o/r/pull/1", ""] {
            assert_eq!(PullDetail { url: url.into(), ..pull() }.cleaned(), None, "{url:?}");
        }
    }
}
