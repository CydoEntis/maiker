//! One turn's changes in the Changes view: what the agent's last finished turn changed, between
//! the snapshots the daemon took around it. The pane's own machine is asked for its snapshots
//! (`RepoRequest::Snapshots`), then for the diff between the two around the turn
//! (`RepoRequest::DiffRange`); both answers come back as messages and nothing here runs git.
//! A commit takes the working tree, so nothing is committed, ticked or discarded from here.
//! `R` rewinds the checkout to the snapshot before the turn, through the same machine: it asks which
//! files that changes (`RepoRequest::RestoreFiles`), asks you, then restores (`RestoreSnapshot`), and
//! that machine's daemon tells the agent.

use super::changes_more::{diff_review_files, next_tag};
use super::turn_range::{TurnRange, TurnSpan, last_turn, turn_range};
use super::*;
use maitty_shared::repo::{RepoReply, RepoRequest};

/// The key that shows the last turn's changes, and all of them again.
pub const TURN: char = 'a';
/// The key that rewinds the checkout to before the turn shown.
pub const REWIND: char = 'R';
/// How long the pane's machine is given to answer before its daemon is taken to be too old to.
const TURN_WAIT: Duration = Duration::from_secs(30);

/// The Changes view showing one turn's changes instead of the working tree's.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnChanges {
    /// The pane whose machine keeps the snapshots.
    pub term: ClientTerm,
    pub span: TurnSpan,
    /// The question sent and not answered yet: the snapshots, then the range's diff.
    pub asked: Option<(u64, Instant)>,
    /// Each file's diff lines, in the review's file order, once the range's diff came.
    pub patches: Vec<Vec<String>>,
    /// The working tree's review, shown again (and read again) when the turn is left.
    pub tree: Option<Box<tasks::Review>>,
    /// The snapshot taken before the turn, once the snapshots were read: what a rewind goes back to.
    pub from: Option<String>,
    /// What is asked now is part of a rewind, so a failure is said as one.
    pub rewinding: bool,
}

impl App {
    /// `a`: the agent's last finished turn's changes, or, while they show, all changes again.
    pub(super) fn toggle_turn(&mut self, v: &mut views::ChangesView) {
        if v.extra.turn.is_some() {
            return self.leave_turn(v);
        }
        if v.review.is_none() {
            return self.notify("still reading the changes".into(), false);
        }
        if let Some(busy) = &v.extra.busy {
            return self.notify(format!("still {busy}"), false);
        }
        let Some(term) = v.term else {
            return self.notify("no agent works here, so there is no turn to show".into(), true);
        };
        let Some(span) = self.term_info(term).and_then(|info| last_turn(&info.timeline)) else {
            let who = if v.agent.is_empty() { "the agent".to_string() } else { v.agent.clone() };
            return self.notify(format!("{who} has not finished a turn here yet"), false);
        };
        let tag = next_tag();
        self.send(term.machine, ClientMsg::Query(Query::Repo { term: term.term, tag, request: RepoRequest::Snapshots }));
        v.extra.line = None;
        v.extra.turn = Some(TurnChanges {
            term,
            span,
            asked: Some((tag, Instant::now())),
            patches: Vec::new(),
            tree: v.review.take().map(Box::new),
            from: None,
            rewinding: false,
        });
    }

    /// `R` while a turn's changes show: which files a rewind to before it would change, asked of
    /// the pane's machine; the answer opens the confirm. Refused while the agent works.
    pub(super) fn ask_rewind(&mut self, v: &mut views::ChangesView) {
        let Some(turn) = v.extra.turn.as_mut() else { return };
        if turn.asked.is_some() {
            return self.notify("still reading the turn's changes".into(), false);
        }
        let Some(from) = turn.from.clone() else {
            return self.notify("no snapshot from before this turn is kept, so it can't be rewound".into(), true);
        };
        if self.term_info(turn.term).is_some_and(|info| info.status == crate::protocol::Status::Working) {
            return self.notify(super::menu::RESTORE_WHILE_WORKING.into(), true);
        }
        let tag = next_tag();
        turn.asked = Some((tag, Instant::now()));
        turn.rewinding = true;
        let request = RepoRequest::RestoreFiles { commit: from };
        self.send(turn.term.machine, ClientMsg::Query(Query::Repo { term: turn.term.term, tag, request }));
    }

    /// You confirmed the rewind: the pane's machine restores, and its answer comes back to the turn.
    pub(super) fn start_rewind(&mut self, term: ClientTerm, commit: String) {
        let tag = next_tag();
        let mut asked = false;
        self.with_changes(|_, v| {
            if let Some(turn) = v.extra.turn.as_mut().filter(|turn| turn.term == term) {
                turn.asked = Some((tag, Instant::now()));
                turn.rewinding = true;
                asked = true;
            }
        });
        if !asked {
            return self.notify("the turn's changes were closed, so nothing was rewound".into(), true);
        }
        self.notify("rewinding…".into(), false);
        let restore = Command::RestoreSnapshot { term: term.term, tag, commit, tell_agent: true };
        self.send(term.machine, ClientMsg::Command(restore));
    }

    /// Back to the working tree: its review as it was shown, read again at once.
    pub(super) fn leave_turn(&mut self, v: &mut views::ChangesView) {
        let Some(turn) = v.extra.turn.take() else { return };
        v.review = turn.tree.map(|tree| *tree);
        v.extra.line = None;
        if v.extra.remote.is_some() {
            self.ask_remote_diff_of(v);
        } else if let Some(r) = &v.review {
            self.load_changes(v.dir.clone(), r.task.clone());
        }
    }

    /// Whether `tag` from `machine` answers the open view's question about a turn.
    pub(super) fn turn_waits(&self, machine: MachineId, tag: u64) -> bool {
        matches!(&self.view, Some(View::Changes(v))
            if v.extra.turn.as_ref().is_some_and(|turn| turn.term.machine == machine
                && turn.asked.is_some_and(|(t, _)| t == tag)))
    }

    /// The open Changes view, for a step that may need the whole app too; it is put back after.
    fn with_changes(&mut self, step: impl FnOnce(&mut Self, &mut views::ChangesView)) {
        match self.view.take() {
            Some(View::Changes(mut v)) => {
                step(self, &mut v);
                self.view = Some(View::Changes(v));
            }
            other => self.view = other,
        }
    }

    /// An answer about the turn arrived: the snapshots pick the range, whose diff then shows.
    pub(super) fn turn_arrived(&mut self, reply: RepoReply) {
        self.with_changes(|app, v| {
            let Some(turn) = v.extra.turn.as_mut() else { return };
            turn.asked = None;
            match reply {
                RepoReply::Snapshots(snapshots) => match turn_range(&snapshots, turn.span) {
                    TurnRange::Between { from, to } => {
                        turn.from = Some(from.clone());
                        let tag = next_tag();
                        turn.asked = Some((tag, Instant::now()));
                        let request = RepoRequest::DiffRange { from, to, path: None };
                        app.send(turn.term.machine, ClientMsg::Query(Query::Repo { term: turn.term.term, tag, request }));
                    }
                    missing => {
                        app.leave_turn(v);
                        let why = missing.missing().unwrap_or_default();
                        app.notify(format!("showing every change: {why}"), false);
                    }
                },
                RepoReply::Diff(diff) => {
                    let (files, patches) = diff_review_files(&diff);
                    let Some(tree) = turn.tree.as_deref() else { return };
                    turn.patches = patches;
                    v.review = Some(tasks::Review {
                        task: tree.task.clone(),
                        merge_base: tree.merge_base.clone(),
                        to_push: tree.to_push,
                        files,
                        sel: 0,
                        diff: Vec::new(),
                        diff_sel: None,
                        scroll: 0,
                        confirm: None,
                    });
                    if let (Some(first), Some(r)) = (v.order().first().copied(), v.review.as_mut()) {
                        r.sel = first;
                    }
                    Self::held_diff_for_selection(v);
                    if diff.truncated {
                        app.notify(format!("only the first {} changed files are shown", diff.files.len()), false);
                    }
                }
                RepoReply::RestoreFiles { paths, total } => {
                    turn.rewinding = false;
                    let Some(commit) = turn.from.clone() else { return };
                    if total == 0 {
                        return app.notify("the files are already as they were before this turn".into(), false);
                    }
                    let agent = if v.agent.is_empty() { "The agent".to_string() } else { v.agent.clone() };
                    app.menu_act(super::menu::Act::Rewind { term: turn.term, commit, agent, paths, total });
                }
                // The agent is told by its daemon (`tell_agent`), so it hears it whichever client rewound.
                RepoReply::Restored(changed) => {
                    app.leave_turn(v);
                    app.notify(
                        format!("Rewound {changed} file{} · Snapshots… has what was there, to take it back", if changed == 1 { "" } else { "s" }),
                        false,
                    );
                }
                _ => {
                    app.leave_turn(v);
                    app.notify("the turn's changes came back as something else".into(), true);
                }
            }
        });
    }

    /// `machine` refused a request: a question about the turn there is not coming.
    pub(super) fn turn_failed(&mut self, machine: MachineId, why: &str) {
        self.with_changes(|app, v| {
            let Some(turn) = v.extra.turn.as_mut().filter(|turn| turn.term.machine == machine && turn.asked.is_some()) else {
                return;
            };
            // A refused rewind changed nothing: the turn stays shown, and the refusal is said as every error is.
            if turn.rewinding {
                turn.asked = None;
                turn.rewinding = false;
                return;
            }
            app.leave_turn(v);
            app.notify(format!("couldn't read the turn's changes: {why}"), true);
        });
    }

    /// Called after every event: a question about the turn not answered in time is given up.
    pub(super) fn turn_tick(&mut self) {
        let late = matches!(&self.view, Some(View::Changes(v))
            if v.extra.turn.as_ref().is_some_and(|turn| turn.asked.is_some_and(|(_, at)| at.elapsed() >= TURN_WAIT)));
        if !late {
            return;
        }
        self.with_changes(|app, v| {
            app.leave_turn(v);
            app.notify("the turn's changes were not read in time: update maiker where the pane runs".into(), true);
        });
        self.dirty = true;
    }
}
