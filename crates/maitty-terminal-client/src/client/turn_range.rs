//! Which of the daemon's snapshots (`RepoRequest::Snapshots`) an agent turn's changes run
//! between, and the last finished turn a pane's timeline holds. The desktop app picks the
//! snapshots the same way (`apps/gui/src/features/inspect/turnRange.ts`).

use crate::protocol::{TurnEvent, TurnKind};
use maitty_shared::repo::RepoSnapshot;

/// How long after a turn's start or end its snapshot may be stamped. The daemon takes it off its
/// loop once it hears of the start or end, so its time trails the turn's by the git work; a later
/// turn's snapshots come after more than that.
pub const SNAPSHOT_SKEW_MS: u64 = 3000;
/// A turn's start may claim this share of its length (one in this many), so a short turn's own
/// end snapshot is not read as its start.
const START_SHARE_DIVISOR: u64 = 2;
const MS_PER_SECOND: u64 = 1000;

/// When a turn ran, in unix milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnSpan {
    pub started_at_ms: u64,
    pub ended_at_ms: u64,
}

/// The snapshots a turn's diff runs between, or the side that has none to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnRange {
    Between { from: String, to: String },
    /// No snapshot was taken by the turn's start.
    MissingBefore,
    /// None newer than the start's was taken by the turn's end.
    MissingAfter,
}

impl TurnRange {
    /// Why the turn's own changes cannot be shown, in words; None when they can.
    pub fn missing(&self) -> Option<&'static str> {
        match self {
            TurnRange::Between { .. } => None,
            TurnRange::MissingBefore => Some("no snapshot from before this turn is kept"),
            TurnRange::MissingAfter => Some("no snapshot from after this turn is kept"),
        }
    }
}

/// Snapshots oldest first. The daemon lists them newest first, exact to the millisecond; the
/// stable sort keeps that order within a second.
fn oldest_first(snapshots: &[RepoSnapshot]) -> Vec<&RepoSnapshot> {
    let mut sorted: Vec<&RepoSnapshot> = snapshots.iter().rev().collect();
    sorted.sort_by_key(|snapshot| snapshot.at);
    sorted
}

/// The last snapshot by `ms`. A snapshot's time keeps whole seconds; read as milliseconds it is
/// the earliest it could have been taken.
fn last_by<'a>(sorted: &[&'a RepoSnapshot], ms: u64) -> Option<&'a RepoSnapshot> {
    sorted.iter().rev().find(|snapshot| snapshot.at.saturating_mul(MS_PER_SECOND) <= ms).copied()
}

/// The snapshots a turn's diff runs between: the last one taken by its start and the last one
/// taken by its end, either of which may carry another turn's label. Only a turn that ended is
/// asked about, so no newer snapshot by its end means the end snapshot is missing (not taken, or
/// not yet), not that nothing changed.
pub fn turn_range(snapshots: &[RepoSnapshot], turn: TurnSpan) -> TurnRange {
    let sorted = oldest_first(snapshots);
    let length = turn.ended_at_ms.saturating_sub(turn.started_at_ms);
    let start_slack = SNAPSHOT_SKEW_MS.min(length / START_SHARE_DIVISOR);
    let Some(before) = last_by(&sorted, turn.started_at_ms + start_slack) else {
        return TurnRange::MissingBefore;
    };
    match last_by(&sorted, turn.ended_at_ms + SNAPSHOT_SKEW_MS) {
        Some(after) if !std::ptr::eq(after, before) => {
            TurnRange::Between { from: before.commit.clone(), to: after.commit.clone() }
        }
        _ => TurnRange::MissingAfter,
    }
}

/// The last turn the timeline saw end: from the first `Working` after the turn before it ended
/// to the `Done` or `Idle` that ended it. A stop for you (`NeedsYou`) is part of the turn.
pub fn last_turn(timeline: &[TurnEvent]) -> Option<TurnSpan> {
    let mut started: Option<u64> = None;
    let mut last = None;
    for event in timeline {
        match event.kind {
            TurnKind::Working => {
                started.get_or_insert(event.at);
            }
            TurnKind::Done | TurnKind::Idle => {
                if let Some(start) = started.take() {
                    last = Some(TurnSpan {
                        started_at_ms: start.saturating_mul(MS_PER_SECOND),
                        ended_at_ms: event.at.saturating_mul(MS_PER_SECOND),
                    });
                }
            }
            _ => {}
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1000;

    fn snap(commit: &str, at: u64) -> RepoSnapshot {
        RepoSnapshot { commit: commit.into(), at, why: "before claude's turn".into() }
    }

    fn turn(start: u64, end: u64) -> TurnSpan {
        TurnSpan { started_at_ms: start * SECOND, ended_at_ms: end * SECOND }
    }

    fn between(from: &str, to: &str) -> TurnRange {
        TurnRange::Between { from: from.into(), to: to.into() }
    }

    /// Newest first, as the daemon lists them.
    fn two_turns() -> Vec<RepoSnapshot> {
        vec![snap("after2", 161), snap("before2", 150), snap("after1", 131), snap("before1", 100)]
    }

    #[test]
    fn a_turn_runs_from_the_last_snapshot_by_its_start_to_the_last_by_its_end() {
        assert_eq!(turn_range(&two_turns(), turn(100, 130)), between("before1", "after1"));
        assert_eq!(turn_range(&two_turns(), turn(150, 160)), between("before2", "after2"));
    }

    #[test]
    fn a_snapshot_taken_a_moment_after_its_event_counts_up_to_the_skew() {
        let late = [snap("after", 123), snap("before", 102)];
        let ends = |end_ms| TurnSpan { started_at_ms: 100 * SECOND, ended_at_ms: end_ms };
        assert_eq!(turn_range(&late, ends(123 * SECOND - SNAPSHOT_SKEW_MS)), between("before", "after"));
        assert_eq!(turn_range(&late, ends(123 * SECOND - SNAPSHOT_SKEW_MS - 1)), TurnRange::MissingAfter);
    }

    #[test]
    fn a_snapshots_whole_seconds_are_the_earliest_it_could_have_been_taken() {
        let span = TurnSpan { started_at_ms: 100_900, ended_at_ms: 129_100 };
        assert_eq!(turn_range(&[snap("after", 132), snap("before", 100)], span), between("before", "after"));
    }

    #[test]
    fn a_turn_starts_from_an_older_snapshot_when_the_tree_had_not_changed_since() {
        let kept = [snap("after2", 161), snap("after1", 131), snap("before1", 100)];
        assert_eq!(turn_range(&kept, turn(150, 160)), between("after1", "after2"));
    }

    #[test]
    fn the_end_snapshot_is_missing_when_none_is_newer_than_the_start_one_by_the_end() {
        assert_eq!(turn_range(&[snap("after1", 131), snap("before1", 100)], turn(150, 160)), TurnRange::MissingAfter);
        assert_eq!(turn_range(&[snap("later", 200), snap("before", 100)], turn(100, 130)), TurnRange::MissingAfter);
    }

    #[test]
    fn a_short_turns_own_end_snapshot_is_never_its_start() {
        assert_eq!(turn_range(&[snap("after", 102), snap("before", 100)], turn(100, 102)), between("before", "after"));
    }

    #[test]
    fn the_start_snapshot_is_missing_when_none_was_taken_by_the_start() {
        assert_eq!(turn_range(&[snap("later", 200)], turn(100, 130)), TurnRange::MissingBefore);
        assert_eq!(turn_range(&[], turn(100, 130)), TurnRange::MissingBefore);
        assert_eq!(TurnRange::MissingBefore.missing(), Some("no snapshot from before this turn is kept"));
    }

    fn event(at: u64, kind: TurnKind) -> TurnEvent {
        TurnEvent { at, kind, detail: String::new(), files: None }
    }

    #[test]
    fn the_last_turn_runs_from_its_first_working_to_the_done_that_ended_it() {
        use TurnKind::*;
        let timeline = [
            event(10, Working),
            event(20, Done),
            event(30, Working),
            event(35, NeedsYou),
            event(40, Working),
            event(50, Done),
            event(60, Idle),
            event(70, Prompt),
        ];
        assert_eq!(last_turn(&timeline), Some(turn(30, 50)), "a stop for you is part of the turn");
    }

    #[test]
    fn a_turn_still_running_is_not_the_last_turn_and_none_ended_is_none() {
        use TurnKind::*;
        assert_eq!(last_turn(&[event(10, Working), event(20, Idle), event(30, Working)]), Some(turn(10, 20)));
        assert_eq!(last_turn(&[event(30, Working)]), None);
        assert_eq!(last_turn(&[]), None);
    }
}
