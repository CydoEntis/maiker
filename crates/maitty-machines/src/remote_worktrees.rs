//! What another machine's daemon may answer to the window's worktrees view (ADR 0007): the
//! worktrees it keeps, where one stands, and how a removal went. Each folder in an answer is one
//! the window may name back to that machine, so a folder that is not plain refuses the answer
//! rather than being cleaned into another; every other string is made safe to draw.

use crate::remote_chat::{cleaned, is_plain_folder};
use crate::remote_snapshot::ITEMS_MAX;
use maitty_shared::protocol::{Reply, WorktreeEntry};
use std::path::Path;

fn plain(path: &Path) -> bool {
    path.to_str().is_some_and(is_plain_folder)
}

/// The worktrees another machine keeps (`Query::KeptWorktrees`), or why they are refused.
pub fn vet_kept_worktrees(reply: Reply) -> Result<Reply, String> {
    let Reply::Worktrees(list) = reply else { return Err("it is not a list of worktrees".into()) };
    if list.len() > ITEMS_MAX {
        return Err("it lists more worktrees than an answer may hold".into());
    }
    if !list.iter().all(|entry| plain(&entry.path)) {
        return Err("a worktree's folder is not a plain absolute path".into());
    }
    let list: Vec<WorktreeEntry> = cleaned(list)?;
    Ok(Reply::Worktrees(list))
}

/// Where one of another machine's worktrees stands (`Query::WorktreeStanding`), or why it is refused.
pub fn vet_worktree_standing(reply: Reply) -> Result<Reply, String> {
    match reply {
        Reply::WorktreeStanding(standing) => Ok(Reply::WorktreeStanding(cleaned(standing)?)),
        _ => Err("it is not where a worktree stands".into()),
    }
}

/// How removing worktrees on another machine went (`Command::TidyWorktrees`), or why it is refused.
pub fn vet_worktrees_tidied(reply: Reply) -> Result<Reply, String> {
    match reply {
        Reply::WorktreesTidied { removed, kept } => {
            if removed.len() + kept.len() > ITEMS_MAX {
                return Err("it names more worktrees than an answer may hold".into());
            }
            if !removed.iter().chain(kept.iter().map(|(path, _)| path)).all(|path| plain(path)) {
                return Err("a worktree's folder is not a plain absolute path".into());
            }
            let kept: Vec<(std::path::PathBuf, String)> = cleaned(kept)?;
            Ok(Reply::WorktreesTidied { removed, kept })
        }
        _ => Err("it is not how a removal went".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maitty_shared::protocol::WorktreeStanding;

    fn entry(path: &str) -> WorktreeEntry {
        WorktreeEntry { path: path.into(), branch: "fix\u{1b}[2J".into(), main: false, repo: "shop".into() }
    }

    #[test]
    fn kept_worktrees_pass_with_their_names_made_safe() {
        let Ok(Reply::Worktrees(list)) = vet_kept_worktrees(Reply::Worktrees(vec![entry("/home/me/.maiker/worktrees/shop/fix")])) else {
            panic!("a plain list is refused");
        };
        assert_eq!(list[0].path, Path::new("/home/me/.maiker/worktrees/shop/fix"));
        assert!(!list[0].branch.contains('\u{1b}'), "{:?}", list[0].branch);
    }

    #[test]
    fn a_folder_that_is_not_plain_or_another_answer_is_refused() {
        assert!(vet_kept_worktrees(Reply::Worktrees(vec![entry("relative/fix")])).is_err());
        assert!(vet_kept_worktrees(Reply::Worktrees(vec![entry("/home/me/fix\u{202e}")])).is_err());
        assert!(vet_kept_worktrees(Reply::Text("/home/me".into())).is_err());
        assert!(vet_kept_worktrees(Reply::Worktrees((0..=ITEMS_MAX).map(|_| entry("/a")).collect())).is_err());
        assert!(vet_worktree_standing(Reply::Ok).is_err());
        assert!(vet_worktrees_tidied(Reply::WorktreesTidied { removed: vec!["/a\nb".into()], kept: Vec::new() }).is_err());
    }

    #[test]
    fn a_standing_and_a_removal_pass_with_their_words_made_safe() {
        let standing = WorktreeStanding { last_commit: "2 days ago\u{7}".into(), ..WorktreeStanding::default() };
        let Ok(Reply::WorktreeStanding(Some(read))) = vet_worktree_standing(Reply::WorktreeStanding(Some(standing))) else {
            panic!("a standing is refused");
        };
        assert!(!read.last_commit.contains('\u{7}'));
        let tidied = Reply::WorktreesTidied { removed: vec!["/a".into()], kept: vec![("/b".into(), "busy\u{1b}".into())] };
        let Ok(Reply::WorktreesTidied { removed, kept }) = vet_worktrees_tidied(tidied) else { panic!("a removal is refused") };
        assert_eq!(removed, vec![std::path::PathBuf::from("/a")]);
        assert!(!kept[0].1.contains('\u{1b}'));
    }
}
