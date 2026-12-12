//! Resume sessions: the one window after a restart stopped agents mid-turn (`TermInfo.interrupted`), as the desktop's
//! `ResumeDialog.tsx`. Every paused session on every machine, grouped by project, all picked. It is answered, never
//! left half-way: Enter resumes the picked ones (their own resume command is typed into each) and closes the rest,
//! which the daemon keeps in Recent sessions; Esc is Start fresh, which closes every one; a click outside does nothing.
//! "Always resume after a restart" (`restore.resume_without_asking`) skips the window from then on. It opens only when
//! nothing else holds the keys, and waits for that. A session that joins while it is up (another machine coming
//! back) joins picked. Docs: UI.md, "Resume sessions".

use super::session_picker::{PickGroup, PickKey, PickPart, PickRow, Picker, draw_pick_list, sessions_word};
use super::*;
use crate::client::design::{BtnKind, tilde};
use std::collections::BTreeSet;

/// The setting "Always resume after a restart" turns on.
const ALWAYS_PATH: &str = "restore.resume_without_asking";
/// The window's widest.
const RESUME_W: u16 = 100;
/// The window's rows besides its list (frame, lead line, buttons, key bar), and its least height.
const LIST_AROUND: u16 = 10;
const MIN_H: u16 = 12;

/// The window: the paused sessions, which are picked, and the switch.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct ResumeView {
    /// `PickRow::item` indexes this.
    pub terms: Vec<ClientTerm>,
    pub picker: Picker,
    /// Always resume after a restart.
    pub always: bool,
}

impl ResumeView {
    /// The picked sessions and the rest.
    fn answer(&self) -> (Vec<ClientTerm>, Vec<ClientTerm>) {
        let picked: BTreeSet<usize> = self.picker.picked().into_iter().collect();
        let (mut resume, mut close) = (Vec::new(), Vec::new());
        for (i, term) in self.terms.iter().copied().enumerate() {
            if picked.contains(&i) {
                resume.push(term);
            } else {
                close.push(term);
            }
        }
        (resume, close)
    }
}

/// The note after the window: what came back and what closed, and where a closed one reopens.
pub(in crate::client) fn resumed_line(resumed: usize, closed: usize) -> String {
    if closed == 0 {
        return format!("{} resumed", sessions_word(resumed));
    }
    let closed_words = format!("{} closed, reopen from Recent sessions", sessions_word(closed));
    if resumed == 0 { closed_words } else { format!("{resumed} resumed, {closed_words}") }
}

/// What the header says is picked; once some are left out, that those close.
pub(in crate::client) fn selected_line(picked: usize, total: usize) -> String {
    if picked == total {
        format!("{picked} of {total} selected")
    } else {
        format!("{picked} of {total} selected, {} will close", total - picked)
    }
}

impl App {
    /// The agents a restart stopped that the window has not been answered for.
    fn paused(&self) -> Vec<ClientTerm> {
        self.stopped_agents()
            .into_iter()
            .map(|(term, ..)| term)
            .filter(|term| !self.resume_answered.contains(term))
            .collect()
    }

    /// Each pass of the loop: open the window when a restart left agents paused and nothing else holds the keys, or,
    /// with "Resume without asking" on, resume them at once. A session answered for and no longer paused is
    /// forgotten, so a later restart that stops it again asks again.
    pub(in crate::client) fn offer_resume(&mut self) {
        let still: HashSet<ClientTerm> = self.stopped_agents().into_iter().map(|(term, ..)| term).collect();
        self.resume_answered.retain(|term| still.contains(term));
        if self.service != super::service::Service::Up {
            return;
        }
        let paused = self.paused();
        if let Mode::Resume(view) = &self.mode {
            if paused.iter().any(|term| !view.terms.contains(term)) || view.terms.iter().any(|term| !still.contains(term)) {
                let left: HashSet<ClientTerm> = view.answer().1.into_iter().collect();
                let always = view.always;
                let mut fresh = self.resume_view(paused, &left);
                fresh.always = always;
                self.mode = Mode::Resume(Box::new(fresh));
                self.dirty = true;
            }
            return;
        }
        if paused.is_empty() || !matches!(self.mode, Mode::Normal | Mode::Side) {
            return;
        }
        if self.cfg.restore.resume_without_asking {
            return self.answer_resume(paused, Vec::new(), false);
        }
        self.mode = Mode::Resume(Box::new(self.resume_view(paused, &HashSet::new())));
        self.dirty = true;
    }

    /// The window for `terms`, every one picked but `left`: by project, each in the order first met; the same folder on
    /// two machines is two projects.
    fn resume_view(&self, terms: Vec<ClientTerm>, left: &HashSet<ClientTerm>) -> ResumeView {
        let mut groups: Vec<PickGroup> = Vec::new();
        for (item, term) in terms.iter().enumerate() {
            let Some(info) = self.term_info(*term) else {
                continue;
            };
            let root = info.root.clone().unwrap_or_else(|| info.cwd.clone());
            let key = format!("{:?}:{}", term.machine, root.display());
            let path = if term.machine == MachineId::LOCAL {
                tilde(&root)
            } else {
                format!("{} · {}", root.display(), self.machine_label_of(term.machine))
            };
            let row = PickRow {
                item,
                name: self.session_name(*term),
                agent: info.interrupted.as_ref().map_or_else(String::new, |i| super::side::capitalised(&i.agent)),
                branch: info.branch.clone(),
                age: if info.since > 0 { age(info.since) } else { String::new() },
                last: crate::hidden::sanitize(info.summary.trim(), false),
                note: None,
            };
            match groups.iter_mut().find(|g| g.key == key) {
                Some(group) => group.rows.push(row),
                None => groups.push(PickGroup { key, name: folder_name(&root), path, rows: vec![row] }),
            }
        }
        let ticked = terms.iter().enumerate().filter(|(_, t)| !left.contains(t)).map(|(i, _)| i).collect();
        let picker = Picker::new(vec![PickPart { title: None, behind_more: false, groups }], ticked);
        ResumeView { terms, picker, always: false }
    }

    pub(in crate::client) fn on_resume_key(&mut self, mut v: ResumeView, k: &KeyEvent) {
        match v.picker.on_key(k) {
            PickKey::Commit => return self.resume_go(v),
            PickKey::Cancel => return self.start_fresh(v),
            PickKey::Other if k.code == KeyCode::Char('w') => v.always = !v.always,
            PickKey::Taken | PickKey::Other => {}
        }
        self.mode = Mode::Resume(Box::new(v));
    }

    /// Enter, or the Resume button: nothing happens with nothing picked, so nothing is closed by a stray key.
    pub(in crate::client) fn resume_go(&mut self, v: ResumeView) {
        let (resume, close) = v.answer();
        if resume.is_empty() {
            self.mode = Mode::Resume(Box::new(v));
            return;
        }
        self.answer_resume(resume, close, v.always);
    }

    /// Esc, or Start fresh: none is resumed, every one closes.
    pub(in crate::client) fn start_fresh(&mut self, v: ResumeView) {
        self.answer_resume(Vec::new(), v.terms, false);
    }

    /// Type each picked session's resume command into it and close the rest; the daemon keeps a closed one in Recent
    /// sessions, where it reopens. `always`: don't ask again.
    fn answer_resume(&mut self, resume: Vec<ClientTerm>, close: Vec<ClientTerm>, always: bool) {
        self.resume_answered.extend(resume.iter().chain(&close).copied());
        let resumed = resume.into_iter().filter(|term| self.type_resume(*term)).count();
        for term in &close {
            self.screen_unshow(*term);
            self.cmd_on(term.machine, Command::CloseSession { term: term.term });
        }
        if matches!(self.mode, Mode::Resume(_)) {
            self.mode = Mode::Normal;
        }
        if always {
            self.save_setting(ALWAYS_PATH, true.into());
        }
        self.notify(resumed_line(resumed, close.len()), false);
        self.dirty = true;
    }

    /// The picker the open window holds, for a click.
    pub(in crate::client) fn picker_mut(&mut self) -> Option<&mut Picker> {
        match &mut self.mode {
            Mode::Resume(v) => Some(&mut v.picker),
            Mode::Import(v) if !v.asking => Some(&mut v.picker),
            _ => None,
        }
    }

    /// A button of the open picking window.
    pub(in crate::client) fn pick_button(&mut self, button: ScreenHit) {
        if let Mode::Import(v) = self.mode.clone() {
            return self.import_button(*v, button);
        }
        let Mode::Resume(v) = self.mode.clone() else {
            return;
        };
        match button {
            ScreenHit::PickGo => self.resume_go(*v),
            ScreenHit::PickCancel => self.start_fresh(*v),
            ScreenHit::PickAlways => {
                if let Mode::Resume(open) = &mut self.mode {
                    open.always = !open.always;
                }
            }
            _ => {}
        }
    }
}

/// The window: its title, how many are picked, the list, then the switch, Start fresh and Resume.
pub(in crate::client) fn draw_resume(app: &mut App, f: &mut Frame, area: Rect, t: &Theme, v: &mut ResumeView) {
    let buf = f.buffer_mut();
    dim_all(app, buf, area, t);
    let w = RESUME_W.min(area.width.saturating_sub(2));
    // As tall as the list, within the screen.
    let h = (v.picker.height() + LIST_AROUND).min(area.height.saturating_sub(4)).max(MIN_H).min(area.height.saturating_sub(2));
    let r = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height.saturating_sub(h)) / 2, width: w, height: h };
    // No cross: the window is answered, never put off.
    let mut frame = Card::new(t, "Resume sessions").lit(t.accent);
    frame.bg = t.card;
    app.screen.modal_rects.push(r);
    let inside = card(app, buf, r, &frame, t);
    hit(app, r, ScreenHit::Noop);
    let c = Style::default().bg(t.card);
    let x = inside.x + 2;
    let end = inside.right().saturating_sub(2);
    let total = v.terms.len();
    let picked = v.picker.picked().len();
    put(
        buf,
        x,
        inside.y + 1,
        &[
            seg("A restart stopped these agents mid-turn. ", c.fg(t.text)),
            seg(selected_line(picked, total), c.fg(if picked < total { t.blocked } else { t.muted })),
        ],
        end,
    );
    let list = Rect { x: inside.x + 1, y: inside.y + 3, width: inside.width.saturating_sub(2), height: inside.height.saturating_sub(8) };
    draw_pick_list(app, buf, list, &mut v.picker, t);
    let by = inside.bottom().saturating_sub(3);
    let switch = if v.always { "[x]" } else { "[ ]" };
    let after = btn(app, buf, x, by, &format!("{switch} Always resume after a restart"), "w", BtnKind::Ghost, ScreenHit::PickAlways, end);
    let fresh_x = after + 2;
    let go_label = if picked == 0 { "Resume".to_string() } else { format!("Resume {picked}") };
    let go_x = btn(app, buf, fresh_x, by, "Start fresh", "Esc", BtnKind::Normal, ScreenHit::PickCancel, end) + 2;
    btn(app, buf, go_x, by, &go_label, "Enter", if picked == 0 { BtnKind::Ghost } else { BtnKind::Primary }, ScreenHit::PickGo, end);
    panel_bar(buf, r, t, &[("↑↓", "move"), ("Space", "tick"), ("←→", "fold"), ("a", "all or none")]);
}

#[cfg(test)]
#[path = "resume_picker_tests.rs"]
mod tests;
