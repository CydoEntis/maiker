//! The picking window shared by Resume sessions (after a restart) and Bring in sessions, as the desktop's
//! `SessionPicker.tsx` draws both: sessions grouped by project, each project a row with its box, name, folder and
//! count that folds its sessions, and each session a row with its box, name, agent, branch, age, a warning when it
//! needs one and the last thing typed into it. A list may come in parts (Running now, Last 24 hours) and keep one
//! behind "Show older". `Picker` is the one model the drawing, the keys and the clicks read; what a row stands for is
//! its owner's (`PickRow::item` indexes the owner's own list).

use super::*;
use std::collections::BTreeSet;

/// One session of a picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client) struct PickRow {
    /// Its place in the owner's list.
    pub item: usize,
    pub name: String,
    /// The agent as a person writes it (`Claude`).
    pub agent: String,
    pub branch: Option<String>,
    /// How long ago it was last used (`3h`); empty when not known.
    pub age: String,
    /// The last thing typed into it, as one line; empty when not known.
    pub last: String,
    /// A warning in the needs colour, when picking it needs a word of care.
    pub note: Option<String>,
}

/// One project of a picker: its name, where it is, and its sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client) struct PickGroup {
    pub key: String,
    pub name: String,
    pub path: String,
    pub rows: Vec<PickRow>,
}

/// One part of a picker, under its own heading; a part `behind_more` waits behind "Show older".
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client) struct PickPart {
    pub title: Option<&'static str>,
    pub behind_more: bool,
    pub groups: Vec<PickGroup>,
}

/// One line of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client) enum Line {
    /// A part's heading.
    Part(usize),
    /// A project's row: part, group.
    Group(usize, usize),
    /// A session's row: part, group, row.
    Row(usize, usize, usize),
    /// "Show older", with how many wait behind it.
    More(usize),
}

/// What a key did to the picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client) enum PickKey {
    /// Enter: the window's own action with what is picked.
    Commit,
    /// Esc.
    Cancel,
    /// The picker took it.
    Taken,
    /// Not a picker key: the window's own (its switch, say).
    Other,
}

/// The sessions, what is ticked and folded, and the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client) struct Picker {
    pub parts: Vec<PickPart>,
    pub ticked: BTreeSet<usize>,
    folded: BTreeSet<String>,
    more_shown: bool,
    /// The cursor, among the lines it can rest on.
    pub sel: usize,
    /// The first line drawn.
    pub scroll: usize,
}

impl Picker {
    pub fn new(parts: Vec<PickPart>, ticked: BTreeSet<usize>) -> Picker {
        Picker { parts, ticked, folded: BTreeSet::new(), more_shown: false, sel: 0, scroll: 0 }
    }

    /// Every session's item, the ones behind "Show older" too, in list order.
    pub fn items(&self) -> Vec<usize> {
        self.parts.iter().flat_map(|p| &p.groups).flat_map(|g| &g.rows).map(|r| r.item).collect()
    }

    /// The ticked items, in list order.
    pub fn picked(&self) -> Vec<usize> {
        self.items().into_iter().filter(|i| self.ticked.contains(i)).collect()
    }

    fn shown(&self, part: &PickPart) -> bool {
        !part.behind_more || self.more_shown
    }

    /// The lines as they are drawn, top to bottom.
    pub fn lines(&self) -> Vec<Line> {
        let mut out = Vec::new();
        let waiting: usize = self.parts.iter().filter(|p| !self.shown(p)).flat_map(|p| &p.groups).map(|g| g.rows.len()).sum();
        for (pi, part) in self.parts.iter().enumerate() {
            if !self.shown(part) || part.groups.is_empty() {
                continue;
            }
            if part.title.is_some() {
                out.push(Line::Part(pi));
            }
            for (gi, group) in part.groups.iter().enumerate() {
                out.push(Line::Group(pi, gi));
                if self.folded.contains(&group.key) {
                    continue;
                }
                out.extend((0..group.rows.len()).map(|ri| Line::Row(pi, gi, ri)));
            }
        }
        if waiting > 0 {
            out.push(Line::More(waiting));
        }
        out
    }

    /// The rows the whole list takes, every line drawn.
    pub fn height(&self) -> u16 {
        self.lines().into_iter().map(|l| line_h(self, l)).sum()
    }

    /// The lines the cursor rests on: every one but a part's heading.
    pub fn stops(&self) -> Vec<Line> {
        self.lines().into_iter().filter(|l| !matches!(l, Line::Part(_))).collect()
    }

    pub fn current(&self) -> Option<Line> {
        self.stops().get(self.sel).copied()
    }

    fn group(&self, pi: usize, gi: usize) -> Option<&PickGroup> {
        self.parts.get(pi)?.groups.get(gi)
    }

    pub fn row(&self, pi: usize, gi: usize, ri: usize) -> Option<&PickRow> {
        self.group(pi, gi)?.rows.get(ri)
    }

    /// How many of a project's sessions are ticked, and how many it has.
    pub fn group_ticks(&self, pi: usize, gi: usize) -> (usize, usize) {
        let rows = self.group(pi, gi).map_or(&[][..], |g| &g.rows[..]);
        (rows.iter().filter(|r| self.ticked.contains(&r.item)).count(), rows.len())
    }

    pub fn is_folded(&self, pi: usize, gi: usize) -> bool {
        self.group(pi, gi).is_some_and(|g| self.folded.contains(&g.key))
    }

    fn set(&mut self, items: Vec<usize>, on: bool) {
        for item in items {
            if on {
                self.ticked.insert(item);
            } else {
                self.ticked.remove(&item);
            }
        }
    }

    /// Space on `line`: a session's box flips; a project's ticks all of it, or none once all are; "Show older" shows
    /// the rest.
    pub fn tick(&mut self, line: Line) {
        match line {
            Line::Row(pi, gi, ri) => {
                if let Some(item) = self.row(pi, gi, ri).map(|r| r.item) {
                    let on = !self.ticked.contains(&item);
                    self.set(vec![item], on);
                }
            }
            Line::Group(pi, gi) => {
                let (ticked, all) = self.group_ticks(pi, gi);
                let items = self.group(pi, gi).map(|g| g.rows.iter().map(|r| r.item).collect()).unwrap_or_default();
                self.set(items, ticked < all);
            }
            Line::More(_) => self.more_shown = true,
            Line::Part(_) => {}
        }
    }

    /// Fold the project `line` is in, or open it; folding from a session leaves the cursor on its project.
    pub fn fold(&mut self, line: Line, folded: bool) {
        let (Line::Group(pi, gi) | Line::Row(pi, gi, _)) = line else {
            return;
        };
        let Some(key) = self.group(pi, gi).map(|g| g.key.clone()) else {
            return;
        };
        if folded {
            self.folded.insert(key);
        } else {
            self.folded.remove(&key);
        }
        if let Some(at) = self.stops().iter().position(|l| *l == Line::Group(pi, gi)) {
            self.sel = at;
        }
    }

    /// Select all, or none once all are.
    pub fn tick_all(&mut self) {
        let items = self.items();
        let all = items.iter().all(|i| self.ticked.contains(i));
        self.set(items, !all);
    }

    pub fn on_key(&mut self, k: &KeyEvent) -> PickKey {
        let stops = self.stops().len();
        match k.code {
            KeyCode::Enter => return PickKey::Commit,
            KeyCode::Esc => return PickKey::Cancel,
            KeyCode::Up | KeyCode::Char('k') => self.sel = self.sel.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.sel = (self.sel + 1).min(stops.saturating_sub(1)),
            KeyCode::Home => self.sel = 0,
            KeyCode::End => self.sel = stops.saturating_sub(1),
            KeyCode::Char(' ') => {
                if let Some(line) = self.current() {
                    self.tick(line);
                }
            }
            KeyCode::Left | KeyCode::Char('h') => {
                if let Some(line) = self.current() {
                    self.fold(line, true);
                }
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if let Some(line) = self.current() {
                    self.fold(line, false);
                }
            }
            KeyCode::Char('a') => self.tick_all(),
            _ => return PickKey::Other,
        }
        PickKey::Taken
    }

    /// A click on stop `i`: the cursor goes there; on a project's box (`on_box`) it ticks the project, elsewhere on a
    /// project's row it folds it; a session's row ticks; "Show older" shows.
    pub fn click(&mut self, i: usize, on_box: bool) {
        let Some(line) = self.stops().get(i).copied() else {
            return;
        };
        self.sel = i;
        match line {
            Line::Group(pi, gi) if !on_box => {
                let folded = self.is_folded(pi, gi);
                self.fold(line, !folded);
            }
            _ => self.tick(line),
        }
    }
}

/// `3 sessions`.
pub(in crate::client) fn sessions_word(count: usize) -> String {
    format!("{count} session{}", if count == 1 { "" } else { "s" })
}

/// The rows a line takes: a session one more for its warning and one more for its last prompt.
fn line_h(p: &Picker, line: Line) -> u16 {
    match line {
        Line::Row(pi, gi, ri) => p.row(pi, gi, ri).map_or(1, |r| 1 + u16::from(r.note.is_some()) + u16::from(!r.last.is_empty())),
        _ => 1,
    }
}

/// A box: ticked, part ticked, or not.
fn tick_box(on: bool, partial: bool) -> &'static str {
    match (on, partial) {
        (true, _) => "[x]",
        (false, true) => "[-]",
        (false, false) => "[ ]",
    }
}

/// Columns a session row is set in under its project.
const ROW_IN: u16 = 4;
/// Columns past a session's box where its second and third lines start.
const UNDER_NAME: u16 = 4;

/// The list at `list`, scrolled to keep the cursor in view. Each stop records its click (`ScreenHit::PickLine`), and a
/// project's box its own (`ScreenHit::PickBox`).
pub(in crate::client) fn draw_pick_list(app: &mut App, buf: &mut Buffer, list: Rect, p: &mut Picker, t: &Theme) {
    let lines = p.lines();
    let heights: Vec<u16> = lines.iter().map(|l| line_h(p, *l)).collect();
    let want = p.current().and_then(|c| lines.iter().position(|l| *l == c));
    let (first, shown) = super::side::window(&heights, p.scroll, want, list.height);
    p.scroll = first;
    let stops = p.stops();
    let c = Style::default().bg(t.card);
    let end = list.right();
    let mut y = list.y;
    for (line, h) in lines.iter().zip(&heights).skip(first).take(shown) {
        let stop = stops.iter().position(|s| s == line);
        let picked = stop.is_some_and(|s| s == p.sel);
        let row = Rect { x: list.x, y, width: list.width, height: *h };
        let bg = if picked || hovered(app, row) { t.hov } else { t.card };
        fill(buf, row, bg);
        let st = Style::default().bg(bg);
        if picked {
            put(buf, list.x, y, &[seg("▎", st.fg(t.accent))], list.x + 1);
        }
        match *line {
            Line::Part(pi) => {
                let title = p.parts[pi].title.unwrap_or_default();
                put(buf, list.x + 2, y, &[seg(title, c.fg(t.muted).add_modifier(Modifier::BOLD))], end);
            }
            Line::Group(pi, gi) => {
                let group = &p.parts[pi].groups[gi];
                let (ticked, all) = p.group_ticks(pi, gi);
                let caret = if p.is_folded(pi, gi) { "▸" } else { "▾" };
                let segs = vec![
                    seg(tick_box(ticked == all, ticked > 0), st.fg(t.accent).add_modifier(Modifier::BOLD)),
                    seg(format!(" {caret} "), st.fg(t.accent)),
                    seg(group.name.clone(), st.fg(t.strong).add_modifier(Modifier::BOLD)),
                    seg(format!("  {}", group.path), st.fg(t.muted)),
                    seg(format!("  {}", sessions_word(all)), st.fg(t.muted)),
                ];
                super::side::put_cut(buf, list.x + 2, y, segs, end);
                if let Some(i) = stop {
                    hit(app, row, ScreenHit::PickLine(i));
                    hit(app, Rect { x: list.x + 2, y, width: 3, height: 1 }, ScreenHit::PickBox(i));
                }
            }
            Line::Row(pi, gi, ri) => {
                let r = &p.parts[pi].groups[gi].rows[ri];
                let on = p.ticked.contains(&r.item);
                let x = list.x + 2 + ROW_IN;
                let mut segs = vec![
                    seg(tick_box(on, false), st.fg(if on { t.accent } else { t.muted }).add_modifier(Modifier::BOLD)),
                    seg(format!(" {}", r.name), st.fg(if on { t.strong } else { t.text })),
                    seg(format!("  {}", r.agent), st.fg(t.sky())),
                ];
                if let Some(branch) = &r.branch {
                    segs.push(seg(format!("  ⎇ {branch}"), st.fg(t.muted)));
                }
                if !r.age.is_empty() {
                    segs.push(seg(format!("  {} ago", r.age), st.fg(t.muted)));
                }
                super::side::put_cut(buf, x, y, segs, end);
                let mut under = y;
                if let Some(note) = &r.note {
                    under += 1;
                    super::side::put_cut(buf, x + UNDER_NAME, under, vec![seg(note.clone(), st.fg(t.blocked))], end);
                }
                if !r.last.is_empty() {
                    under += 1;
                    super::side::put_cut(buf, x + UNDER_NAME, under, vec![seg(format!("› {}", r.last), st.fg(t.muted))], end);
                }
                if let Some(i) = stop {
                    hit(app, row, ScreenHit::PickLine(i));
                }
            }
            Line::More(count) => {
                put(buf, list.x + 2, y, &[seg(format!("Show older ({count})"), st.fg(t.accent).add_modifier(Modifier::BOLD))], end);
                if let Some(i) = stop {
                    hit(app, row, ScreenHit::PickLine(i));
                }
            }
        }
        y += h;
    }
    super::side::scroll_marks(buf, list.right().saturating_sub(1), (list.y, list.height), (first > 0, first + shown < lines.len()), c.fg(t.muted));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(item: usize, name: &str) -> PickRow {
        PickRow { item, name: name.into(), agent: "Claude".into(), branch: None, age: String::new(), last: String::new(), note: None }
    }

    fn picker() -> Picker {
        let group = |key: &str, rows: Vec<PickRow>| PickGroup { key: key.into(), name: key.into(), path: String::new(), rows };
        Picker::new(
            vec![
                PickPart { title: Some("Running now"), behind_more: false, groups: vec![group("app", vec![row(0, "a"), row(1, "b")])] },
                PickPart { title: Some("Older"), behind_more: true, groups: vec![group("api", vec![row(2, "c")])] },
            ],
            BTreeSet::from([0]),
        )
    }

    #[test]
    fn a_part_behind_show_older_waits_until_it_is_shown() {
        let mut p = picker();
        assert_eq!(p.lines(), [Line::Part(0), Line::Group(0, 0), Line::Row(0, 0, 0), Line::Row(0, 0, 1), Line::More(1)]);
        p.tick(Line::More(1));
        assert_eq!(p.lines()[4..], [Line::Part(1), Line::Group(1, 0), Line::Row(1, 0, 0)]);
    }

    #[test]
    fn a_projects_box_ticks_all_of_it_then_none() {
        let mut p = picker();
        assert_eq!(p.group_ticks(0, 0), (1, 2));
        p.tick(Line::Group(0, 0));
        assert_eq!(p.picked(), [0, 1]);
        p.tick(Line::Group(0, 0));
        assert!(p.picked().is_empty());
    }

    #[test]
    fn folding_from_a_session_hides_its_project_and_leaves_the_cursor_on_it() {
        let mut p = picker();
        p.sel = 2;
        assert_eq!(p.current(), Some(Line::Row(0, 0, 1)));
        p.on_key(&KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_eq!(p.current(), Some(Line::Group(0, 0)));
        assert!(!p.lines().contains(&Line::Row(0, 0, 0)));
        p.on_key(&KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert!(p.lines().contains(&Line::Row(0, 0, 0)));
    }

    #[test]
    fn a_selects_all_and_then_none_and_hidden_rows_count() {
        let mut p = picker();
        p.on_key(&KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
        assert_eq!(p.picked(), [0, 1, 2], "the older ones too");
        p.on_key(&KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
        assert!(p.picked().is_empty());
    }

    #[test]
    fn enter_and_esc_are_the_windows_and_other_keys_pass() {
        let mut p = picker();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(p.on_key(&key(KeyCode::Enter)), PickKey::Commit);
        assert_eq!(p.on_key(&key(KeyCode::Esc)), PickKey::Cancel);
        assert_eq!(p.on_key(&key(KeyCode::Char('w'))), PickKey::Other);
    }
}
