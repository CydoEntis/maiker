//! Clean up worktrees: every worktree of a repo, why each is still there, and which to
//! remove. The ones that hold nothing of their own come ticked, and so do inactive ones without
//! uncommitted changes; the rest are yours to tick. Nothing goes before you confirm.
//! This computer's worktrees are read with git here; another machine's daemon says where each
//! of its own stands (`Query::WorktreeStanding`), one at a time since its answer names none.

use super::*;
use crate::client::Bg;
use crate::client::design::{BtnKind, path_key};
use crate::client::menu::{Act, Confirm};
use crate::protocol::{ClientMsg, Query};
use crate::tidy::Standing;

#[derive(Debug, Clone, PartialEq)]
pub struct TidyRow {
    pub path: PathBuf,
    pub name: String,
    pub branch: String,
    /// Sessions in it right now: with any, it stays.
    pub sessions: usize,
    pub standing: Standing,
    pub ticked: bool,
}

impl TidyRow {
    /// Nothing runs in it, so it can be picked.
    pub fn free(&self) -> bool {
        self.sessions == 0
    }

    fn why(&self) -> String {
        match self.sessions {
            0 => self.standing.says(),
            1 => "in use: 1 session".into(),
            n => format!("in use: {n} sessions"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TidyView {
    pub repo: PathBuf,
    /// The project's name, for the heading.
    pub name: String,
    /// None while git is still being asked about each one.
    pub rows: Option<Vec<TidyRow>>,
    pub sel: usize,
    /// The machine the worktrees are on.
    pub machine: MachineId,
    /// Another machine's worktrees still to be asked about, the first being asked now, and the
    /// ones it has answered for.
    pub asking: Vec<TidyRow>,
    pub answered: Vec<TidyRow>,
}

impl TidyView {
    fn picked(&self) -> Vec<&TidyRow> {
        self.rows
            .iter()
            .flatten()
            .filter(|r| r.ticked && r.free())
            .collect()
    }
}

impl App {
    /// The clean-up list for project `pi`. Each worktree is looked at off the UI thread.
    pub(in crate::client) fn tidy_open(&mut self, pi: usize) {
        let model = self.screen_model();
        let Some(p) = model.get(pi).filter(|p| p.git) else {
            self.notify(
                "worktrees belong to a git repo: this folder isn't one".into(),
                true,
            );
            return;
        };
        let machine = p.machine;
        let found: Vec<(PathBuf, String, String, usize)> = p
            .wts
            .iter()
            .filter(|w| !w.main)
            .map(|w| {
                (
                    w.path.clone(),
                    w.name.clone(),
                    w.branch.clone(),
                    self.sessions_in(machine, &w.path),
                )
            })
            .collect();
        // Opened from the project, not from the Worktrees view: Esc closes it.
        self.screen.kept_return = None;
        self.tidy_start(p.path.clone(), p.name.clone(), machine, found);
    }

    /// The sessions `machine` runs in the worktree at `dir`. Counted from the server's own list:
    /// a pane folded into a split has no row, and must still keep its worktree.
    pub(in crate::client) fn sessions_in(&self, machine: MachineId, dir: &Path) -> usize {
        self.snap_of(machine)
            .map(|s| &s.terms)
            .into_iter()
            .flat_map(|terms| terms.values())
            .filter(|t| {
                t.top
                    .as_deref()
                    .is_some_and(|top| path_key(top) == path_key(dir))
            })
            .count()
    }

    /// The clean-up list of the repository at `repo` on `machine`, for these worktrees (folder,
    /// name, branch, sessions in it): this computer's are read with git off the UI thread,
    /// another machine's daemon is asked about each.
    pub(in crate::client) fn tidy_start(
        &mut self,
        repo: PathBuf,
        name: String,
        machine: MachineId,
        found: Vec<(PathBuf, String, String, usize)>,
    ) {
        let inactive_after = self.cfg.worktree.inactive_days;
        let mut view = TidyView {
            repo: repo.clone(),
            name,
            rows: None,
            sel: 0,
            machine,
            asking: Vec::new(),
            answered: Vec::new(),
        };
        if machine != MachineId::LOCAL {
            view.asking = found
                .into_iter()
                .map(|(path, name, branch, sessions)| TidyRow { path, name, branch, sessions, standing: Standing::default(), ticked: false })
                .collect();
            if view.asking.is_empty() {
                view.rows = Some(Vec::new());
            }
            self.tidy_ask_next(&view);
            self.mode = Mode::Tidy(Box::new(view));
            return;
        }
        self.mode = Mode::Tidy(Box::new(view));
        self.spawn_bg(move || {
            let mut rows: Vec<TidyRow> = found
                .into_iter()
                // Git still lists a worktree whose folder was deleted, but there is nothing to
                // remove: it is left out, as another machine's daemon leaves it out.
                .filter(|(path, ..)| path.exists())
                .map(|(path, name, branch, sessions)| {
                    let standing = crate::tidy::standing(&path, inactive_after);
                    let ticked = comes_ticked(sessions, &standing);
                    TidyRow {
                        path,
                        name,
                        branch,
                        sessions,
                        standing,
                        ticked,
                    }
                })
                .collect();
            // What can go first, what's in use last.
            rows.sort_by_key(|r| (!r.ticked, !r.free(), r.name.to_lowercase()));
            Bg::Tidy(repo, rows)
        });
    }

    /// The clean-up list for the project you're in (or the sidebar cursor's).
    pub(in crate::client) fn tidy_open_here(&mut self) {
        let model = self.screen_model();
        let key = self
            .screen
            .cursor
            .and_then(|c| {
                model
                    .iter()
                    .find(|p| p.sessions().any(|s| s.key == c))
                    .map(|p| p.key.clone())
            })
            .or(self.screen.proj.clone());
        match model
            .iter()
            .position(|p| Some(&p.key) == key.as_ref() && p.git)
            .or_else(|| model.iter().position(|p| p.git))
        {
            Some(pi) => self.tidy_open(pi),
            None => self.notify("no git repo is open to clean up".into(), true),
        }
    }

    /// Asks another machine where the first worktree still to go stands.
    fn tidy_ask_next(&self, v: &TidyView) {
        if let Some(next) = v.asking.first() {
            self.send(v.machine, ClientMsg::Query(Query::WorktreeStanding { repo: v.repo.clone(), folder: next.path.clone() }));
        }
    }

    /// Another machine's answer for the worktree asked about. None: git lists it but its folder
    /// is gone, so there is nothing to remove and it is left out.
    pub(in crate::client) fn tidy_standing_arrived(&mut self, machine: MachineId, standing: Option<Standing>) {
        let Mode::Tidy(v) = &mut self.mode else {
            return;
        };
        if v.machine != machine || v.asking.is_empty() {
            return;
        }
        let mut row = v.asking.remove(0);
        if let Some(standing) = standing {
            row.ticked = comes_ticked(row.sessions, &standing);
            row.standing = standing;
            v.answered.push(row);
        }
        if v.asking.is_empty() {
            let mut rows = std::mem::take(&mut v.answered);
            rows.sort_by_key(|r| (!r.ticked, !r.free(), r.name.to_lowercase()));
            v.rows = Some(rows);
            v.sel = 0;
        } else {
            let v = (**v).clone();
            self.tidy_ask_next(&v);
        }
    }

    /// Another machine refused to say where a worktree stands: the list shows what it did say.
    pub(in crate::client) fn tidy_failed(&mut self, machine: MachineId) {
        if let Mode::Tidy(v) = &mut self.mode
            && v.machine == machine
            && !v.asking.is_empty()
        {
            v.asking.clear();
            let mut rows = std::mem::take(&mut v.answered);
            rows.sort_by_key(|r| (!r.ticked, !r.free(), r.name.to_lowercase()));
            v.rows = Some(rows);
        }
    }

    pub(in crate::client) fn tidy_loaded(&mut self, repo: PathBuf, rows: Vec<TidyRow>) {
        if let Mode::Tidy(v) = &mut self.mode
            && v.repo == repo
        {
            v.rows = Some(rows);
            v.sel = 0;
        }
    }

    pub(in crate::client) fn on_tidy_key(&mut self, mut v: TidyView, k: &KeyEvent) {
        let n = v.rows.as_ref().map(Vec::len).unwrap_or(0);
        match k.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.kept_back(None);
                return;
            }
            KeyCode::Up | KeyCode::Char('k') => v.sel = v.sel.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => v.sel = (v.sel + 1).min(n.saturating_sub(1)),
            KeyCode::Char(' ') => {
                let i = v.sel;
                tidy_toggle(&mut v, i);
            }
            KeyCode::Char('a') => v
                .rows
                .iter_mut()
                .flatten()
                .for_each(|r| r.ticked = comes_ticked(r.sessions, &r.standing)),
            KeyCode::Char('n') => v.rows.iter_mut().flatten().for_each(|r| r.ticked = false),
            KeyCode::Enter => return self.tidy_ask(v),
            _ => {}
        }
        self.mode = Mode::Tidy(Box::new(v));
    }

    /// A click on row `i`: it's the selected one, and its tick flips.
    pub(in crate::client) fn tidy_click(&mut self, i: usize) {
        if let Mode::Tidy(v) = &mut self.mode {
            v.sel = i;
            tidy_toggle(v, i);
        }
    }

    /// Ask before removing what's ticked, saying plainly when work would be lost.
    pub(in crate::client) fn tidy_ask(&mut self, v: TidyView) {
        let picked = v.picked();
        if picked.is_empty() {
            self.notify("nothing is ticked".into(), true);
            self.mode = Mode::Tidy(Box::new(v));
            return;
        }
        let note = tidy_note(&picked);
        let items: Vec<(PathBuf, bool)> = picked
            .iter()
            .map(|r| (r.path.clone(), r.standing.dirty > 0))
            .collect();
        self.mode = Mode::Confirm(Box::new(Confirm {
            title: "Clean up worktrees".into(),
            sub: String::new(),
            what: format!(
                "{} worktree{}",
                picked.len(),
                if picked.len() == 1 { "" } else { "s" }
            ),
            detail: v.name.clone(),
            note,
            list: picked
                .iter()
                .map(|r| match (r.standing.dirty, r.standing.merged) {
                    (0, true) => r.name.clone(),
                    (0, false) if r.standing.branch.is_none() => {
                        format!("{} (commits on no branch)", r.name)
                    }
                    (0, false) => format!("{} (not merged)", r.name),
                    (n, _) => format!("{} ({n} uncommitted)", r.name),
                })
                .collect(),
            yes: "Remove".into(),
            key: '\n',
            danger: true,
            act: Act::Tidy(v.machine, items),
        }));
    }
}

/// An inactive worktree is offered for removal only when nothing would be lost: no uncommitted
/// changes, and a branch to keep its unmerged commits (a detached one's go with its folder).
fn comes_ticked(sessions: usize, standing: &Standing) -> bool {
    sessions == 0
        && (standing.safe()
            || (standing.inactive_days.is_some()
                && standing.dirty == 0
                && standing.branch.is_some()))
}

/// What removing the picked worktrees loses, in a sentence each.
fn tidy_note(picked: &[&TidyRow]) -> String {
    let count = |kind: fn(&Standing) -> bool| picked.iter().filter(|r| kind(&r.standing)).count();
    let lines: Vec<String> = [
        (
            count(|s| s.dirty > 0),
            "uncommitted changes, which will be lost",
        ),
        (
            count(|s| s.dirty == 0 && !s.merged && s.branch.is_none()),
            "commits on no branch, which will be lost",
        ),
        (
            count(|s| s.dirty == 0 && !s.merged && s.branch.is_some()),
            "work that isn't merged: its branch is kept",
        ),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{n} {} {what}.", if n == 1 { "has" } else { "have" }))
    .collect();
    if lines.is_empty() {
        "Their folders go. Nothing in them exists only there.".into()
    } else {
        format!("Their folders go. {}", lines.join(" "))
    }
}

fn tidy_toggle(v: &mut TidyView, i: usize) {
    if let Some(r) = v
        .rows
        .as_mut()
        .and_then(|rows| rows.get_mut(i))
        .filter(|r| r.free())
    {
        r.ticked = !r.ticked;
    }
}

pub(in crate::client) fn draw_tidy(
    app: &mut App,
    f: &mut Frame,
    area: Rect,
    t: &Theme,
    v: &TidyView,
) {
    let buf = f.buffer_mut();
    dim_all(app, buf, area, t);
    let n = v.rows.as_ref().map(Vec::len).unwrap_or(1) as u16;
    let h = (n + 9).max(11).min(area.height.saturating_sub(4));
    let r = panel(app, buf, area, 112, h, "Clean up worktrees", &[], t);
    let c = Style::default().bg(t.card);
    put(
        buf,
        r.x + 3,
        r.y + 2,
        &[
            seg(v.name.clone(), c.fg(t.strong).add_modifier(Modifier::BOLD)),
            seg(
                "  a folder goes; its branch is kept unless it's already merged",
                c.fg(t.muted),
            ),
        ],
        r.right().saturating_sub(2),
    );
    let list = Rect {
        x: r.x + 1,
        y: r.y + 4,
        width: r.width.saturating_sub(2),
        height: r.height.saturating_sub(9),
    };
    let quiet = c.fg(t.muted).add_modifier(Modifier::ITALIC);
    match &v.rows {
        None => {
            put(
                buf,
                list.x + 2,
                list.y,
                &[seg("looking at each worktree…", quiet)],
                list.right(),
            );
        }
        Some(rows) if rows.is_empty() => {
            put(
                buf,
                list.x + 2,
                list.y,
                &[seg("no worktrees besides the main folder", quiet)],
                list.right(),
            );
        }
        Some(rows) => {
            let start = v.sel.saturating_sub(list.height.saturating_sub(1) as usize);
            for (i, row) in rows
                .iter()
                .enumerate()
                .skip(start)
                .take(list.height as usize)
            {
                let y = list.y + (i - start) as u16;
                let rr = Rect {
                    y,
                    height: 1,
                    ..list
                };
                let bg = if i == v.sel || hovered(app, rr) {
                    t.hov
                } else {
                    t.card
                };
                fill(buf, rr, bg);
                let st = Style::default().bg(bg);
                let (mark, mark_c) = match (row.free(), row.ticked) {
                    (false, _) => ("·", t.muted),
                    (true, true) => ("✓", t.accent),
                    (true, false) => ("○", t.muted),
                };
                let why_c = match (row.free(), row.standing.dirty, row.standing.merged) {
                    (false, ..) => t.muted,
                    (_, 1.., _) => t.sky(),
                    (_, _, true) => t.done,
                    _ => t.text,
                };
                put(
                    buf,
                    rr.x + 2,
                    y,
                    &[
                        seg(
                            format!("{mark} "),
                            st.fg(mark_c).add_modifier(Modifier::BOLD),
                        ),
                        seg(
                            format!("{:<28}", truncate(&row.name, 28)),
                            st.fg(if row.free() { t.strong } else { t.muted })
                                .add_modifier(Modifier::BOLD),
                        ),
                        seg(
                            format!("  {:<30}", truncate(&row.branch, 30)),
                            st.fg(t.muted),
                        ),
                        seg(format!("  {}", row.why()), st.fg(why_c)),
                    ],
                    rr.right().saturating_sub(1),
                );
                hit(app, rr, ScreenHit::TidyRow(i));
            }
        }
    }
    let picked = v.picked();
    let losing = picked.iter().any(|r| {
        r.standing.dirty > 0 || (!r.standing.merged && r.standing.branch.is_none())
    });
    let by = r.bottom().saturating_sub(3);
    let label = format!("Remove {}", picked.len());
    btn(
        app,
        buf,
        r.x + 3,
        by,
        &label,
        "Enter",
        if losing {
            BtnKind::Danger
        } else {
            BtnKind::Primary
        },
        ScreenHit::TidyGo,
        r.right(),
    );
    panel_bar(
        buf,
        r,
        t,
        &[
            ("Space", "tick"),
            ("a", "all the safe ones"),
            ("n", "none"),
            ("Esc", "close"),
        ],
    );
}

#[cfg(test)]
#[path = "tidy_tests.rs"]
mod tests;
