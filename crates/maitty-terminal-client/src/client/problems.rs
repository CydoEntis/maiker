//! The errors this window showed, newest first: what Settings › Problems lists and a report about
//! one of them holds. The rules are the desktop app's (`apps/gui/src/lib/problems.ts`): the same
//! code for the same words, one entry for a line shown again within ten minutes, the last 100 kept.
//! Only the words of an error are kept, never a message or an agent's output.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// The most problems kept.
pub(in crate::client) const MAX_PROBLEMS: usize = 100;
/// A problem shown again within this many seconds is the same one, so a line that stays on screen
/// is one entry.
const SAME_PROBLEM_SECS: u64 = 600;
/// The most of a title or a reason kept.
const MAX_CHARS: usize = 600;
/// How many of the problems before it a report holds.
pub(in crate::client) const LED_UP: usize = 20;
// FNV-1a, 32 bit: the same error has the same code wherever it is shown.
const FNV_OFFSET: u32 = 0x811c_9dc5;
const FNV_PRIME: u32 = 0x0100_0193;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::client) struct Problem {
    pub id: u64,
    /// When it was last shown, in seconds since 1970.
    pub at: u64,
    pub title: String,
    pub reason: String,
    /// Short and the same in the window and, for one the service named, its log.
    pub code: String,
    /// How many times it was shown in a row.
    pub count: u32,
}

/// The code in the words, as the service gave it (`E-` and four hex digits), or one made from them.
pub(in crate::client) fn problem_code(title: &str, reason: &str) -> String {
    static GIVEN: OnceLock<regex::Regex> = OnceLock::new();
    let given = GIVEN.get_or_init(|| regex::Regex::new(r"\bE-[0-9A-F]{4}\b").expect("a valid pattern"));
    if let Some(found) = given.find(&format!("{title} {reason}")) {
        return found.as_str().to_string();
    }
    let hash = format!("{title}\n{reason}")
        .chars()
        .fold(FNV_OFFSET, |hash, c| (hash ^ u32::from(c)).wrapping_mul(FNV_PRIME));
    format!("E-{:04X}", hash & 0xFFFF)
}

fn cut(words: &str) -> String {
    words.trim().chars().take(MAX_CHARS).collect()
}

/// Records an error that was shown at `now`, newest first. True when it is a new entry, not one
/// shown again.
pub(in crate::client) fn record(problems: &mut Vec<Problem>, title: &str, reason: &str, now: u64) -> bool {
    let (title, reason) = (cut(title), cut(reason));
    let again = problems
        .iter()
        .position(|held| held.title == title && held.reason == reason && now.saturating_sub(held.at) < SAME_PROBLEM_SECS);
    let problem = match again {
        Some(at) => {
            let held = problems.remove(at);
            Problem { at: now, count: held.count + 1, ..held }
        }
        None => Problem {
            id: problems.iter().map(|held| held.id).max().unwrap_or(0) + 1,
            at: now,
            code: problem_code(&title, &reason),
            title,
            reason,
            count: 1,
        },
    };
    problems.insert(0, problem);
    problems.truncate(MAX_PROBLEMS);
    again.is_none()
}

/// One problem in one line, as a report holds it.
pub(in crate::client) fn problem_line(problem: &Problem) -> String {
    let when = maitty_core::references::utc_iso(problem.at);
    let reason = if problem.reason.is_empty() {
        String::new()
    } else {
        format!(": {}", problem.reason)
    };
    let times = if problem.count > 1 {
        format!(" (shown {} times)", problem.count)
    } else {
        String::new()
    };
    format!("{when} {} {}{reason}{times}", problem.code, problem.title)
}

/// The lines of the problems shown before `problem`, oldest first, at most `LED_UP`.
pub(in crate::client) fn lines_before(problems: &[Problem], problem: &Problem) -> Vec<String> {
    let mut before: Vec<String> = problems
        .iter()
        .filter(|held| held.id != problem.id && held.at <= problem.at)
        .take(LED_UP)
        .map(problem_line)
        .collect();
    before.reverse();
    before
}

impl super::App {
    /// Records an error this window showed and gives its code. A new one is kept on disk with the
    /// window's other state; one shown again only counts.
    pub(in crate::client) fn note_problem(&mut self, title: &str, reason: &str) -> String {
        let now = super::screen::now_secs();
        let problems = &mut self.screen.saved.problems;
        let new = record(problems, title, reason, now);
        let code = problems.first().map(|p| p.code.clone()).unwrap_or_default();
        if new {
            self.screen.save();
        }
        code
    }

    pub(in crate::client) fn problem(&self, id: u64) -> Option<&Problem> {
        self.screen.saved.problems.iter().find(|p| p.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_words_have_the_same_code_and_a_code_the_service_gave_is_kept() {
        let code = problem_code("Could not send", "the service stopped");
        assert_eq!(code, problem_code("Could not send", "the service stopped"));
        assert_ne!(code, problem_code("Could not send", "the service stopped again"));
        assert!(code.starts_with("E-") && code.len() == 6 && code[2..].chars().all(|c| c.is_ascii_hexdigit()), "{code}");
        assert_eq!(problem_code("Your message did not send", "Claude Code ended (E-7F3A)"), "E-7F3A");
        assert_ne!(problem_code("XE-7F3A", ""), "E-7F3A", "only a code standing on its own counts");
    }

    #[test]
    fn a_code_matches_the_desktop_apps_for_the_same_words() {
        // FNV-1a of "boom\n" (problems.ts `problemCode`), its last four hex digits.
        assert_eq!(problem_code("boom", ""), "E-64E0");
    }

    #[test]
    fn a_problem_shown_again_soon_is_one_entry_with_a_count_and_one_later_is_new() {
        let mut problems = Vec::new();
        assert!(record(&mut problems, "Could not save", "disk full", 1_000));
        assert!(record(&mut problems, "Other", "", 1_010));
        assert!(!record(&mut problems, "Could not save", "disk full", 1_100));
        assert_eq!(problems.len(), 2);
        assert_eq!((problems[0].title.as_str(), problems[0].count, problems[0].at), ("Could not save", 2, 1_100));
        assert!(record(&mut problems, "Could not save", "disk full", 1_100 + SAME_PROBLEM_SECS));
        assert_eq!(problems.len(), 3);
        assert_ne!(problems[0].id, problems[1].id);
    }

    #[test]
    fn only_the_last_hundred_are_kept_and_long_words_are_cut() {
        let mut problems = Vec::new();
        for n in 0..150 {
            record(&mut problems, &format!("problem {n}"), "", n);
        }
        assert_eq!(problems.len(), MAX_PROBLEMS);
        assert_eq!(problems[0].title, "problem 149");
        record(&mut problems, &"x".repeat(5_000), "", 200);
        assert_eq!(problems[0].title.chars().count(), MAX_CHARS);
    }

    #[test]
    fn a_line_holds_the_time_the_code_the_words_and_the_count() {
        let mut problems = Vec::new();
        record(&mut problems, "Could not save", "disk full", 0);
        record(&mut problems, "Could not save", "disk full", 60);
        let line = problem_line(&problems[0]);
        assert!(line.starts_with("1970-01-01T00:01:00"), "{line}");
        assert!(line.ends_with(&format!("{} Could not save: disk full (shown 2 times)", problems[0].code)), "{line}");
    }

    #[test]
    fn a_report_holds_the_problems_before_it_oldest_first() {
        let mut problems = Vec::new();
        for n in 0..30 {
            record(&mut problems, &format!("p{n}"), "", n);
        }
        let about = problems[5].clone();
        let before = lines_before(&problems, &about);
        assert_eq!(before.len(), LED_UP);
        assert!(before.last().is_some_and(|l| l.ends_with(" p23")), "{before:?}");
        assert!(before.iter().all(|l| !l.ends_with(" p24")));
    }
}
