//! The Worktrees view: every worktree each machine keeps in its worktrees folder (ADR 0015),
//! whether or not a session is open in it, by repository under its machine. A repository's
//! Clean up is the clean-up list (`tidy.rs`) for it, and closing that comes back here.
//! Each machine's own daemon lists its worktrees (`Query::KeptWorktrees`); another machine's
//! answer is vetted on the way in (`remote_worktrees`). Merge and Recreate run this computer's
//! git (`worktree_ops`), so another machine's rows refuse them in words.

use super::*;
use crate::client::menu::{Act, Confirm};
use crate::client::worktree_ops;
use crate::client::{Bg, link::ConnectionState};
use crate::protocol::{ClientMsg, Query, WorktreeEntry};

/// What Merge and Recreate say on another machine's worktree.
const HERE_ONLY: &str = "runs git on this computer, so it is not offered for another machine";

/// One repository that keeps worktrees on a machine.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptRepo {
    pub name: String,
    /// Its main checkout; none when git listed none (a bare repository).
    pub main: Option<PathBuf>,
    /// Its other worktrees, as git lists them.
    pub linked: Vec<WorktreeEntry>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum KeptList {
    Asking,
    /// Why this machine has no list: not connected, too old, or its answer refused.
    Missing(String),
    Listed(Vec<KeptRepo>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeptMachine {
    pub machine: MachineId,
    pub label: String,
    pub list: KeptList,
    /// This computer's worktrees git still lists whose folder was deleted.
    pub gone: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeptView {
    /// This computer first, then each machine you added.
    pub machines: Vec<KeptMachine>,
    /// The chosen worktree, counted over every machine's rows in order.
    pub sel: usize,
    /// A machine removing worktrees: its list is read again once it says it is done.
    pub removing: Option<MachineId>,
}

/// A worktree row: its machine, repository and place in that repository, as indexes.
type Pick = (usize, usize, usize);

impl KeptView {
    fn picks(&self) -> Vec<Pick> {
        let mut picks = Vec::new();
        for (mi, m) in self.machines.iter().enumerate() {
            if let KeptList::Listed(repos) = &m.list {
                for (ri, repo) in repos.iter().enumerate() {
                    picks.extend((0..repo.linked.len()).map(|wi| (mi, ri, wi)));
                }
            }
        }
        picks
    }

    fn picked(&self) -> Option<(&KeptMachine, &KeptRepo, &WorktreeEntry)> {
        let (mi, ri, wi) = *self.picks().get(self.sel)?;
        let m = &self.machines[mi];
        let KeptList::Listed(repos) = &m.list else {
            return None;
        };
        let repo = &repos[ri];
        Some((m, repo, &repo.linked[wi]))
    }

    fn machine_mut(&mut self, machine: MachineId) -> Option<&mut KeptMachine> {
        self.machines.iter_mut().find(|m| m.machine == machine)
    }
}

/// The repositories in a machine's answer, in its order, each with the worktrees it keeps; one
/// with only its main checkout is left out. Each repository's list starts with its main
/// checkout, so a main entry begins the next one; a linked worktree before any main entry (a bare
/// repository's) begins one of its own.
pub(in crate::client) fn by_repository(list: Vec<WorktreeEntry>) -> Vec<KeptRepo> {
    let mut repos: Vec<KeptRepo> = Vec::new();
    for entry in list {
        let starts = entry.main || repos.last().is_none_or(|r| r.name != entry.repo);
        if starts {
            repos.push(KeptRepo {
                name: entry.repo.clone(),
                main: entry.main.then(|| entry.path.clone()),
                linked: Vec::new(),
            });
        }
        if !entry.main
            && let Some(repo) = repos.last_mut()
        {
            repo.linked.push(entry);
        }
    }
    repos.retain(|r| !r.linked.is_empty());
    repos
}

/// A worktree's folder name, as its row shows it.
fn leaf(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

impl App {
    /// The Worktrees view, asking this computer and every connected machine for its list.
    pub(in crate::client) fn open_kept_worktrees(&mut self) {
        let mut machines = vec![KeptMachine {
            machine: MachineId::LOCAL,
            label: "This computer".into(),
            list: KeptList::Asking,
            gone: Vec::new(),
        }];
        machines.extend(self.remotes.iter().map(|(id, r)| KeptMachine {
            machine: *id,
            label: crate::hidden::sanitize(&r.name, false),
            list: KeptList::Asking,
            gone: Vec::new(),
        }));
        self.kept_show(KeptView {
            machines,
            sel: 0,
            removing: None,
        });
    }

    /// Why `machine` cannot be asked for its list, or None when it can.
    fn kept_unaskable(&self, machine: MachineId) -> Option<String> {
        if machine == MachineId::LOCAL {
            // An older daemon passes over a question it cannot read and never answers.
            return (ClientMsg::Query(Query::KeptWorktrees).introduced_in() > self.local_protocol)
                .then(|| {
                    "The service is older than this window. Restart it to list every worktree."
                        .into()
                });
        }
        // A connected machine's daemon is never older than this build: the window dials newest-only.
        let connected = self
            .remotes
            .get(&machine)
            .is_some_and(|r| matches!(r.state, ConnectionState::Connected));
        (!connected).then(|| format!("{} is not connected.", self.machine_name(machine)))
    }

    /// Shows `v`, every machine's list read again.
    fn kept_show(&mut self, mut v: KeptView) {
        for i in 0..v.machines.len() {
            let machine = v.machines[i].machine;
            v.machines[i].list = match self.kept_unaskable(machine) {
                Some(why) => KeptList::Missing(why),
                None => {
                    self.send(machine, ClientMsg::Query(Query::KeptWorktrees));
                    KeptList::Asking
                }
            };
        }
        self.mode = Mode::Kept(Box::new(v));
    }

    /// Reads `machine`'s list again while the view is open.
    fn kept_reask(&mut self, machine: MachineId) {
        let unaskable = self.kept_unaskable(machine);
        let Mode::Kept(v) = &mut self.mode else {
            return;
        };
        let Some(m) = v.machine_mut(machine) else {
            return;
        };
        m.list = match unaskable {
            Some(why) => KeptList::Missing(why),
            None => KeptList::Asking,
        };
        if matches!(m.list, KeptList::Asking) {
            self.send(machine, ClientMsg::Query(Query::KeptWorktrees));
        }
    }

    /// Back to the Worktrees view a clean-up was opened from, if it was; `removing` names the
    /// machine just asked to remove some, whose list is read again once it is done.
    pub(in crate::client) fn kept_back(&mut self, removing: Option<MachineId>) {
        if let Some(mut v) = self.screen.kept_return.take() {
            v.removing = removing;
            self.kept_show(*v);
        }
    }

    /// Whether the view is waiting for `machine`'s list.
    pub(in crate::client) fn kept_waits(&self, machine: MachineId) -> bool {
        matches!(&self.mode, Mode::Kept(v)
            if v.machines.iter().any(|m| m.machine == machine && m.list == KeptList::Asking))
    }

    /// `machine`'s list arrived. This computer's folders are looked at off the UI thread for
    /// the ones that were deleted, which only Recreate can help.
    pub(in crate::client) fn kept_listed(&mut self, machine: MachineId, list: Vec<WorktreeEntry>) {
        let Mode::Kept(v) = &mut self.mode else {
            return;
        };
        let Some(m) = v.machine_mut(machine) else {
            return;
        };
        let repos = by_repository(list);
        let folders: Vec<PathBuf> = repos
            .iter()
            .flat_map(|r| r.linked.iter().map(|w| w.path.clone()))
            .collect();
        m.list = KeptList::Listed(repos);
        let rows = v.picks().len();
        v.sel = v.sel.min(rows.saturating_sub(1));
        if machine != MachineId::LOCAL {
            return;
        }
        self.spawn_bg(move || {
            let gone: Vec<PathBuf> = folders.into_iter().filter(|f| !f.exists()).collect();
            Bg::Then(Box::new(move |app: &mut App| {
                if let Mode::Kept(v) = &mut app.mode
                    && let Some(m) = v.machine_mut(MachineId::LOCAL)
                {
                    m.gone = gone;
                }
            }))
        });
    }

    /// `machine` refused to list its worktrees: its section says why.
    pub(in crate::client) fn kept_failed(&mut self, machine: MachineId, why: &str) {
        if !self.kept_waits(machine) {
            return;
        }
        if let Mode::Kept(v) = &mut self.mode
            && let Some(m) = v.machine_mut(machine)
        {
            m.list = KeptList::Missing(why.to_string());
        }
    }

    /// `machine` said a removal is done: its list is read again.
    pub(in crate::client) fn kept_removed(&mut self, machine: MachineId) {
        if let Mode::Kept(v) = &mut self.mode
            && v.removing == Some(machine)
        {
            v.removing = None;
            self.kept_reask(machine);
        }
    }

    pub(in crate::client) fn on_kept_key(&mut self, mut v: KeptView, k: &KeyEvent) {
        let n = v.picks().len();
        match k.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                return;
            }
            KeyCode::Up | KeyCode::Char('k') => v.sel = v.sel.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => v.sel = (v.sel + 1).min(n.saturating_sub(1)),
            KeyCode::Enter | KeyCode::Char('c') => return self.kept_clean_up(v),
            KeyCode::Char('m') => return self.kept_ask_merge(v),
            KeyCode::Char('r') => self.kept_recreate(&v),
            _ => {}
        }
        self.mode = Mode::Kept(Box::new(v));
    }

    /// A click on row `i` chooses it.
    pub(in crate::client) fn kept_click(&mut self, i: usize) {
        if let Mode::Kept(v) = &mut self.mode {
            v.sel = i;
        }
    }

    /// The chosen worktree's repository, in the clean-up list; closing that comes back here.
    fn kept_clean_up(&mut self, v: KeptView) {
        let Some((m, repo, _)) = v.picked() else {
            self.mode = Mode::Kept(Box::new(v));
            return;
        };
        let machine = m.machine;
        let found: Vec<(PathBuf, String, String, usize)> = repo
            .linked
            .iter()
            .map(|w| {
                (
                    w.path.clone(),
                    leaf(&w.path),
                    w.branch.clone(),
                    self.sessions_in(machine, &w.path),
                )
            })
            .collect();
        // Another machine's daemon checks a worktree against a folder of its repository: a bare
        // one has no main checkout, so one of its worktrees stands in.
        let Some(repo_dir) = repo
            .main
            .clone()
            .or_else(|| repo.linked.first().map(|w| w.path.clone()))
        else {
            self.mode = Mode::Kept(Box::new(v));
            return;
        };
        let name = repo.name.clone();
        self.tidy_start(repo_dir, name, machine, found);
        self.screen.kept_return = Some(Box::new(v));
    }

    /// Asks before merging the chosen worktree: the main checkout's branch gets a merge commit.
    fn kept_ask_merge(&mut self, v: KeptView) {
        let Some((m, _, w)) = v.picked() else {
            self.mode = Mode::Kept(Box::new(v));
            return;
        };
        let refusal = if m.machine != MachineId::LOCAL {
            Some(format!("Merge {HERE_ONLY}"))
        } else if m.gone.contains(&w.path) {
            Some("Its folder is gone: r makes it again".into())
        } else if w.branch.starts_with('(') {
            Some("It is on no branch, so there is nothing to merge".into())
        } else {
            None
        };
        if let Some(why) = refusal {
            self.notify(why, true);
            self.mode = Mode::Kept(Box::new(v));
            return;
        }
        let (branch, folder) = (w.branch.clone(), w.path.clone());
        self.screen.kept_return = Some(Box::new(v));
        self.mode = Mode::Confirm(Box::new(Confirm {
            title: "Merge worktree".into(),
            sub: String::new(),
            what: branch,
            detail: leaf(&folder),
            note: "Its committed work is merged into the branch the main checkout has out, as one merge commit. A worktree or main checkout with uncommitted changes is refused.".into(),
            list: Vec::new(),
            yes: "Merge".into(),
            key: 'm',
            danger: false,
            act: Act::MergeWorktree(folder),
        }));
    }

    /// Merges this computer's worktree at `folder`, off the UI thread.
    pub(in crate::client) fn kept_merge(&mut self, folder: PathBuf) {
        self.notify("Merging…".into(), false);
        self.spawn_bg(move || {
            let merged = worktree_ops::merge_into_main(&folder);
            Bg::Then(Box::new(move |app: &mut App| match merged {
                Ok(said) => app.notify(said, false),
                Err(why) => app.notify(format!("Could not merge. {why}"), true),
            }))
        });
    }

    /// Makes the chosen worktree's deleted folder again, off the UI thread.
    fn kept_recreate(&mut self, v: &KeptView) {
        let Some((m, repo, w)) = v.picked() else {
            return;
        };
        if m.machine != MachineId::LOCAL {
            return self.notify(format!("Recreate {HERE_ONLY}"), true);
        }
        if !m.gone.contains(&w.path) {
            return self.notify(
                "Its folder is there: only a deleted one is made again".into(),
                true,
            );
        }
        let Some(main) = repo.main.clone() else {
            return self.notify(
                "Its repository has no main checkout to make it from".into(),
                true,
            );
        };
        let (folder, branch) = (w.path.clone(), w.branch.clone());
        self.notify(format!("Making {branch} again…"), false);
        self.spawn_bg(move || {
            let made = worktree_ops::recreate(&main, &folder, &branch);
            Bg::Then(Box::new(move |app: &mut App| {
                match made {
                    Ok(said) => app.notify(said, false),
                    Err(why) => app.notify(format!("Could not make it again. {why}"), true),
                }
                app.kept_reask(MachineId::LOCAL);
            }))
        });
    }
}

/// One line of the view, top to bottom.
enum KeptLine<'a> {
    Machine(&'a KeptMachine),
    Note(String),
    Repo(&'a KeptRepo),
    Row(usize, &'a KeptMachine, &'a WorktreeEntry),
    Gap,
}

fn kept_lines(v: &KeptView) -> Vec<KeptLine<'_>> {
    let mut lines = Vec::new();
    let mut row = 0;
    for (i, m) in v.machines.iter().enumerate() {
        if i > 0 {
            lines.push(KeptLine::Gap);
        }
        lines.push(KeptLine::Machine(m));
        match &m.list {
            KeptList::Asking => lines.push(KeptLine::Note(format!(
                "reading the worktrees on {}…",
                m.label.to_lowercase()
            ))),
            KeptList::Missing(why) => lines.push(KeptLine::Note(why.clone())),
            KeptList::Listed(repos) if repos.is_empty() => {
                lines.push(KeptLine::Note("no worktrees kept here".into()))
            }
            KeptList::Listed(repos) => {
                for repo in repos {
                    lines.push(KeptLine::Repo(repo));
                    for w in &repo.linked {
                        lines.push(KeptLine::Row(row, m, w));
                        row += 1;
                    }
                }
            }
        }
    }
    lines
}

pub(in crate::client) fn draw_kept(
    app: &mut App,
    f: &mut Frame,
    area: Rect,
    t: &Theme,
    v: &KeptView,
) {
    let buf = f.buffer_mut();
    dim_all(app, buf, area, t);
    let lines = kept_lines(v);
    let h = (lines.len() as u16 + 8)
        .max(12)
        .min(area.height.saturating_sub(4));
    let r = panel(app, buf, area, 112, h, "Worktrees", &[], t);
    let c = Style::default().bg(t.card);
    put(
        buf,
        r.x + 3,
        r.y + 2,
        &[seg(
            "every worktree kept in each machine's worktrees folder, open here or not",
            c.fg(t.muted),
        )],
        r.right().saturating_sub(2),
    );
    let list = Rect {
        x: r.x + 1,
        y: r.y + 4,
        width: r.width.saturating_sub(2),
        height: r.height.saturating_sub(7),
    };
    let at = lines
        .iter()
        .position(|l| matches!(l, KeptLine::Row(i, ..) if *i == v.sel))
        .unwrap_or(0);
    let start = at.saturating_sub(list.height.saturating_sub(1) as usize);
    let quiet = c.fg(t.muted).add_modifier(Modifier::ITALIC);
    for (n, line) in lines
        .iter()
        .enumerate()
        .skip(start)
        .take(list.height as usize)
    {
        let y = list.y + (n - start) as u16;
        let rr = Rect {
            y,
            height: 1,
            ..list
        };
        match line {
            KeptLine::Gap => {}
            KeptLine::Machine(m) => {
                put(
                    buf,
                    rr.x + 2,
                    y,
                    &[seg(
                        m.label.clone(),
                        c.fg(t.accent).add_modifier(Modifier::BOLD),
                    )],
                    rr.right(),
                );
            }
            KeptLine::Note(text) => {
                put(buf, rr.x + 4, y, &[seg(text.clone(), quiet)], rr.right());
            }
            KeptLine::Repo(repo) => {
                let main = repo
                    .main
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                put(
                    buf,
                    rr.x + 4,
                    y,
                    &[
                        seg(
                            truncate(&repo.name, 40),
                            c.fg(t.strong).add_modifier(Modifier::BOLD),
                        ),
                        seg(format!("  {main}"), c.fg(t.muted)),
                    ],
                    rr.right().saturating_sub(1),
                );
            }
            KeptLine::Row(i, m, w) => {
                let st = list_row(app, buf, rr, *i == v.sel || hovered(app, rr), t);
                let sessions = app.sessions_in(m.machine, &w.path);
                let (why, why_c) = if m.gone.contains(&w.path) {
                    ("folder gone".to_string(), t.sky())
                } else {
                    match sessions {
                        0 => (String::new(), t.muted),
                        1 => ("in use: 1 session".into(), t.muted),
                        n => (format!("in use: {n} sessions"), t.muted),
                    }
                };
                put(
                    buf,
                    rr.x + 6,
                    y,
                    &[
                        seg(
                            format!("{:<30}", truncate(&w.branch, 30)),
                            st.fg(t.text).add_modifier(Modifier::BOLD),
                        ),
                        seg(
                            format!("  {:<34}", truncate(&leaf(&w.path), 34)),
                            st.fg(t.muted),
                        ),
                        seg(format!("  {why}"), st.fg(why_c)),
                    ],
                    rr.right().saturating_sub(1),
                );
                hit(app, rr, ScreenHit::KeptRow(*i));
            }
        }
    }
    let local = v
        .picked()
        .is_some_and(|(m, ..)| m.machine == MachineId::LOCAL);
    let mut keys = vec![("↑↓", "move"), ("Enter", "clean up")];
    if local {
        keys.extend([("m", "merge"), ("r", "recreate")]);
    }
    keys.push(("Esc", "close"));
    panel_bar(buf, r, t, &keys);
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;
