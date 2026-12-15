//! The Changes panel's drawing: the branch and what is to push, the changed files under their
//! folders with a box each, the selected file's diff, the commit message and the two actions.
//! Docs: UI.md, "Changes panel".

use super::*;
use crate::client::tasks::{Changed, Review};
use crate::client::views::{ChangesRow, ChangesView, wrap};
use crate::client::{Btn, Hit};
use crossterm::event::{KeyCode, KeyModifiers};

/// Rows the diff keeps when the files list is long: the list gives way first.
const DIFF_ROWS_MIN: u16 = 4;
/// Lines of the message the box shows before it cuts.
const MESSAGE_LINES_MAX: usize = 3;
/// How much of the green or the red a diff line's ground takes.
const DIFF_TINT: f32 = 0.09;
const PICKED: &str = "[x]";
const NOT_PICKED: &str = "[ ]";
/// A folder some of whose files are picked.
const SOME_PICKED: &str = "[-]";
/// Columns a file's letter and name sit right of its folder's name.
const FILE_INDENT: u16 = 2;
/// Columns the box and the checkbox take at the left of a file row.
const BOX_W: u16 = 4;
/// Columns the diff needs before old and new stand side by side, each half wide enough to read;
/// narrower, it stays unified.
const SPLIT_MIN_COLS: u16 = 70;

/// What the commit box holds and says under it.
struct MessageBox {
    text: String,
    caption: String,
    editing: bool,
}

/// `⑂ branch from main · ↑2 to push`: the branch and where it started and stands; `on build`
/// after the branch when the checkout is another machine's.
pub(super) fn branch_line(r: &Review, machine: Option<&str>) -> String {
    let t = &r.task;
    let from = if t.base == t.branch || t.base == "HEAD" { String::new() } else { format!(" from {}", t.base) };
    let push = match r.to_push {
        None => String::new(),
        Some(0) => " · nothing to push".to_string(),
        Some(n) => format!(" · ↑{n} to push"),
    };
    let on = machine.map(|m| format!(" on {m}")).unwrap_or_default();
    format!("⑂ {}{on}{from}{push}", t.branch)
}

/// `2 of 3 in the next commit`, and how many comments wait to go to the agent.
pub(super) fn picked_line(picked: usize, all: usize, comments: usize) -> String {
    let notes = if comments == 0 { String::new() } else { format!(" · ✎ {comments}") };
    format!("{picked} of {all} in the next commit{notes}")
}

/// Who wrote the message, as the line under the box says it.
fn author_caption(agent: &str) -> String {
    let mut name = agent.chars();
    let name: String = name.next().map(|c| c.to_uppercase().chain(name).collect()).unwrap_or_default();
    if name.is_empty() {
        "Message made from the changes. Click it to edit.".into()
    } else {
        format!("Message written by {name}. Click it to edit.")
    }
}

fn status_letter(f: &Changed) -> (&'static str, fn(&Theme) -> Color) {
    match (f.untracked, f.deleted) {
        (_, true) => ("D", |t| t.err),
        (true, _) => ("A", |t| t.done),
        _ => ("M", |t| t.warning),
    }
}

fn commit_box(v: &ChangesView, path: &str, who: &str) -> MessageBox {
    if let Some(comment) = &v.extra.commenting {
        let at = v
            .extra
            .line
            .and_then(|i| v.review.as_ref().and_then(|r| crate::client::changes_more::line_numbers(&r.diff).get(i).copied().flatten()))
            .map_or(String::new(), |(n, _)| format!(", line {n}"));
        return MessageBox { text: comment.clone(), caption: format!("Comment for {who} on {path}{at}. Enter keeps it, Esc leaves it."), editing: true };
    }
    MessageBox { text: v.message_text(), caption: author_caption(&v.agent), editing: v.extra.message.is_some() }
}

/// The lines of the box: the head of the message, or its tail while it is edited so the cursor stays in view.
fn box_lines(text: &str, width: usize, editing: bool) -> Vec<String> {
    let mut lines = wrap(text, width);
    if text.ends_with('\n') {
        lines.push(String::new());
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    if lines.len() > MESSAGE_LINES_MAX {
        if editing {
            lines.drain(..lines.len() - MESSAGE_LINES_MAX);
        } else {
            lines.truncate(MESSAGE_LINES_MAX);
            if let Some(last) = lines.last_mut() {
                last.push('…');
            }
        }
    }
    lines
}

pub(in crate::client) fn draw_changes(app: &mut App, buf: &mut Buffer, area: Rect, t: &Theme, v: &ChangesView) {
    fill(buf, area, t.bg);
    let turn = v.extra.turn.is_some();
    let Some(r) = &v.review else {
        let msg = v.error.clone().unwrap_or_else(|| match &v.extra.remote {
            _ if turn => "reading what the last turn changed…".into(),
            Some(remote) => format!("reading the changes on {}…", remote.machine),
            None => "reading changes…".into(),
        });
        put(buf, area.x + 1, area.y + 1, &[seg(msg, Style::default().fg(t.muted).bg(t.bg))], area.right());
        return;
    };
    let inner = Rect { x: area.x + 1, width: area.width.saturating_sub(2), ..area };
    let dim = Style::default().fg(t.muted).bg(t.bg);
    put(buf, inner.x, inner.y, &[seg(branch_line(r, v.extra.remote.as_ref().map(|m| m.machine.as_str())), Style::default().fg(t.strong).bg(t.bg))], inner.right());
    if turn {
        let scope = [seg("This turn's changes", Style::default().fg(t.accent).bg(t.bg).add_modifier(Modifier::BOLD)), seg(" · a all changes · R rewind to before it", dim)];
        put(buf, inner.x, inner.y + 1, &scope, inner.right());
    }
    if r.files.is_empty() {
        let none = if turn {
            vec![seg("This turn left the files as they were.", dim)]
        } else {
            vec![seg("No changes on ", dim), seg(r.task.branch.clone(), Style::default().fg(t.strong).bg(t.bg)), seg(".", dim)]
        };
        put(buf, inner.x, inner.y + 2, &none, inner.right());
        return;
    }
    if !turn {
        put(buf, inner.x, inner.y + 1, &[seg(picked_line(v.picked().len(), r.files.len(), v.extra.comments.len()), dim)], inner.right());
    }
    let who = if v.agent.is_empty() { "the agent".to_string() } else { v.agent.clone() };
    let path = r.files.get(r.sel).map(|f| f.path.as_str()).unwrap_or_default();
    let boxed = commit_box(v, path, &who);
    let lines = box_lines(&boxed.text, usize::from(inner.width.saturating_sub(4)), boxed.editing);
    // The rows under the diff: a rule, the box and its borders, the line under it, the actions;
    // under one turn's changes, which are not committed, a rule and the way back.
    let foot = if turn { 1 + 1 } else { 1 + 2 + lines.len() as u16 + 1 + 1 };
    let top = inner.y + 2;
    let room = inner.bottom().saturating_sub(top + foot);
    let rows = v.rows().len() as u16;
    let list = rows.min(room.saturating_sub(DIFF_ROWS_MIN + 1).max(1));
    draw_files(app, buf, Rect { y: top, height: list, ..inner }, t, v, r);
    let diff_top = top + list;
    draw_rule(buf, inner, diff_top, t);
    let split = app.screen.saved.changes_split;
    if split {
        let label = if split_fits(split, inner.width) { " old │ new " } else { " too narrow to split " };
        let x = inner.right().saturating_sub(label.chars().count() as u16 + 1);
        put(buf, x, diff_top, &[seg(label, Style::default().fg(t.muted).bg(t.bg))], inner.right());
    }
    let diff = Rect { y: diff_top + 1, height: room.saturating_sub(list + 1), ..inner };
    draw_diff(buf, diff, t, v, r, split);
    let foot_top = inner.bottom() - foot;
    draw_rule(buf, inner, foot_top, t);
    if turn {
        let back = [chip("a", Style::default().bg(t.btn).fg(t.accent).add_modifier(Modifier::BOLD)), vec![seg(" All changes", Style::default().fg(t.strong).bg(t.bg))]].concat();
        let y = inner.bottom() - 1;
        let end = put(buf, inner.x, y, &back, inner.right());
        app.hits.push((Rect { y, height: 1, width: end.saturating_sub(inner.x), ..inner }, Hit::Button(Btn::ViewKey('a'))));
        return;
    }
    draw_box(app, buf, Rect { y: foot_top + 1, height: lines.len() as u16 + 2, ..inner }, t, &boxed, &lines);
    put(buf, inner.x, inner.bottom() - 2, &[seg(boxed.caption, dim)], inner.right());
    draw_actions(app, buf, Rect { y: inner.bottom() - 1, height: 1, ..inner }, t, v, r);
}

fn draw_rule(buf: &mut Buffer, inner: Rect, y: u16, t: &Theme) {
    let line = "─".repeat(usize::from(inner.width));
    put(buf, inner.x, y, &[seg(line, Style::default().fg(t.line).bg(t.bg))], inner.right());
}

/// The rows that fit, the chosen file in view: each folder's heading with a box for all its files,
/// then its files by name. A click chooses, a click on a box picks.
fn draw_files(app: &mut App, buf: &mut Buffer, rect: Rect, t: &Theme, v: &ChangesView, r: &Review) {
    let rows = v.rows();
    let height = usize::from(rect.height);
    let at = rows.iter().position(|row| matches!(row, ChangesRow::File(fi, _) if *fi == r.sel)).unwrap_or(0);
    let start = at.saturating_sub(height.saturating_sub(1));
    for (offset, (i, row)) in rows.iter().enumerate().skip(start).take(height).enumerate() {
        let line = Rect { y: rect.y + offset as u16, height: 1, ..rect };
        match row {
            ChangesRow::Dir(folder, _) => draw_folder(app, buf, line, t, v, i, folder),
            ChangesRow::File(fi, _) => draw_file(app, buf, line, t, (v, r), i, *fi),
            ChangesRow::Reviewed(n) => {
                put(buf, line.x, line.y, &[seg(format!("reviewed · {n}"), Style::default().fg(t.muted).bg(t.bg))], line.right());
            }
        }
    }
}

/// `[-] src/ui/ … 3`: a folder's heading, its box full, partial or empty as its files are picked.
fn draw_folder(app: &mut App, buf: &mut Buffer, line: Rect, t: &Theme, v: &ChangesView, row: usize, folder: &str) {
    let base = Style::default().bg(t.bg);
    let files = v.folder_files(folder);
    let ticking = v.extra.turn.is_none();
    if ticking {
        let picked = files.iter().filter(|p| v.is_picked(p)).count();
        let (check, ink) = match picked {
            0 => (NOT_PICKED, t.muted),
            n if n == files.len() => (PICKED, t.accent),
            _ => (SOME_PICKED, t.accent),
        };
        put(buf, line.x, line.y, &[seg(check, base.fg(ink))], line.right());
        app.hits.push((Rect { width: BOX_W - 1, ..line }, Hit::Button(Btn::Tick(row))));
    }
    let count = files.len().to_string();
    let name = if folder.is_empty() { "/".to_string() } else { format!("{folder}/") };
    let name_x = line.x + BOX_W;
    let room = usize::from(line.right().saturating_sub(name_x + count.len() as u16 + 1));
    put(buf, name_x, line.y, &[seg(crate::client::render::truncate(&name, room), base.fg(t.fg).add_modifier(Modifier::BOLD))], line.right());
    put(buf, line.right().saturating_sub(count.len() as u16), line.y, &[seg(count, base.fg(t.muted))], line.right());
    app.hits.push((line, Hit::Button(Btn::Row(row))));
}

/// A changed file under its folder: its box, its letter, its name and its counts.
fn draw_file(app: &mut App, buf: &mut Buffer, line: Rect, t: &Theme, (v, r): (&ChangesView, &Review), row: usize, fi: usize) {
    let (f, on) = (&r.files[fi], fi == r.sel);
    let y = line.y;
    let bg = if on { t.sel_on(t.bg) } else { t.bg };
    if on {
        fill(buf, line, bg);
    }
    let base = Style::default().bg(bg);
    let reviewed = v.reviewed.contains(&f.path);
    let (letter, colour) = status_letter(f);
    let counts = vec![seg(format!("+{}", f.added), base.fg(t.done)), seg(format!(" −{}", f.removed), base.fg(t.err))];
    let cw = segs_width(&counts);
    // One turn's changes are read, not committed: no boxes.
    let ticking = v.extra.turn.is_none();
    if ticking {
        let check = if v.is_picked(&f.path) { PICKED } else { NOT_PICKED };
        put(buf, line.x, y, &[seg(check, base.fg(if v.is_picked(&f.path) { t.accent } else { t.muted }))], line.right());
        app.hits.push((Rect { width: BOX_W - 1, ..line }, Hit::Button(Btn::Tick(row))));
    }
    let letter_x = line.x + BOX_W + FILE_INDENT;
    put(buf, letter_x, y, &[seg(letter, base.fg(colour(t)).add_modifier(Modifier::BOLD))], line.right());
    let name_x = letter_x + 2;
    let room = usize::from(line.right().saturating_sub(name_x + cw + 1));
    let ink = if reviewed { t.muted } else if on { t.strong } else { t.fg };
    let name = f.path.rsplit('/').next().unwrap_or(&f.path);
    put(buf, name_x, y, &[seg(crate::client::render::truncate(name, room), base.fg(ink))], line.right());
    put(buf, line.right().saturating_sub(cw), y, &counts, line.right());
    app.hits.push((line, Hit::Button(Btn::Row(row))));
}

/// One diff line as the panel draws it: its text and the tint behind the whole row.
pub(super) fn panel_diff_line(t: &Theme, l: &str) -> (Vec<Seg>, Option<Color>) {
    let plus = l.strip_prefix('+');
    let minus = l.strip_prefix('-');
    match (plus, minus) {
        (Some(body), _) => (vec![seg(format!("+ {body}"), Style::default().fg(t.done))], Some(crate::theme::mix(t.bg, t.done, DIFF_TINT))),
        (_, Some(body)) => (vec![seg(format!("− {body}"), Style::default().fg(t.err))], Some(crate::theme::mix(t.bg, t.err, DIFF_TINT))),
        _ if l.starts_with("@@") => (vec![seg(l.to_string(), Style::default().fg(t.muted).add_modifier(Modifier::DIM))], None),
        _ => (vec![seg(format!("  {}", l.strip_prefix(' ').unwrap_or(l)), Style::default().fg(t.muted))], None),
    }
}

/// A row of the old-beside-new diff, as indices into the file's diff lines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum SplitRow {
    /// The old line at the left, the new at the right; an unchanged line is both.
    Pair(Option<usize>, Option<usize>),
    /// A line across both: a hunk's header, or a note of git's own.
    Across(usize),
}

impl SplitRow {
    /// The diff lines the row shows.
    fn lines(self) -> Vec<usize> {
        match self {
            SplitRow::Pair(old, new) if old == new => old.into_iter().collect(),
            SplitRow::Pair(old, new) => old.into_iter().chain(new).collect(),
            SplitRow::Across(i) => vec![i],
        }
    }
}

/// A diff's lines as rows of two columns. Each removed line of a run stands beside the added line
/// in the same place of the run that replaced it; the longer run's rest stands alone.
pub(super) fn split_rows(diff: &[String]) -> Vec<SplitRow> {
    let mut rows = Vec::new();
    let (mut removed, mut added): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    let end_run = |rows: &mut Vec<SplitRow>, removed: &mut Vec<usize>, added: &mut Vec<usize>| {
        for at in 0..removed.len().max(added.len()) {
            rows.push(SplitRow::Pair(removed.get(at).copied(), added.get(at).copied()));
        }
        removed.clear();
        added.clear();
    };
    for (i, line) in diff.iter().enumerate() {
        if line.starts_with('-') {
            // A removal after an addition starts another run: the two it follows are a pair already.
            if !added.is_empty() {
                end_run(&mut rows, &mut removed, &mut added);
            }
            removed.push(i);
        } else if line.starts_with('+') {
            added.push(i);
        } else {
            end_run(&mut rows, &mut removed, &mut added);
            if line.starts_with(' ') {
                rows.push(SplitRow::Pair(Some(i), Some(i)));
            } else if !line.is_empty() {
                rows.push(SplitRow::Across(i));
            }
        }
    }
    end_run(&mut rows, &mut removed, &mut added);
    rows
}

/// What a row of the drawn diff holds: diff lines, or a comment written under one.
enum DiffRow<'a> {
    Unified(usize),
    Split(SplitRow),
    Comment(&'a str),
}

impl DiffRow<'_> {
    fn lines(&self) -> Vec<usize> {
        match self {
            DiffRow::Unified(i) => vec![*i],
            DiffRow::Split(row) => row.lines(),
            DiffRow::Comment(_) => Vec::new(),
        }
    }
}

/// The first row to draw: the one at the diff's scroll, moved so the cursor's row is in view.
fn first_row(rows: &[DiffRow], scroll: usize, cursor: Option<usize>, height: usize) -> usize {
    let last_start = rows.len().saturating_sub(height);
    let mut start = rows
        .iter()
        .position(|row| row.lines().iter().any(|k| *k >= scroll))
        .unwrap_or(last_start)
        .min(last_start);
    if let Some(at) = cursor.and_then(|line| rows.iter().position(|row| row.lines().contains(&line))) {
        if at < start {
            start = at;
        } else if height > 0 && at >= start + height {
            start = at + 1 - height;
        }
    }
    start
}

/// Whether the diff stands old beside new: asked for, and wide enough for two readable halves.
fn split_fits(split: bool, width: u16) -> bool {
    split && width >= SPLIT_MIN_COLS
}

/// The selected file's diff from `r.scroll`, unified or old beside new, with the comments written
/// under their lines and the cursor's line marked while the diff has the keys.
fn draw_diff(buf: &mut Buffer, rect: Rect, t: &Theme, v: &ChangesView, r: &Review, split: bool) {
    let path = r.files.get(r.sel).map(|f| f.path.as_str()).unwrap_or("");
    let comments_on = |k: usize| v.extra.comments.iter().filter(move |c| c.path == path && c.index == k).map(|c| DiffRow::Comment(&c.comment));
    let mut rows: Vec<DiffRow> = Vec::new();
    if split_fits(split, rect.width) {
        for row in split_rows(&r.diff) {
            rows.push(DiffRow::Split(row));
            for k in row.lines() {
                rows.extend(comments_on(k));
            }
        }
    } else {
        for k in 0..r.diff.len() {
            rows.push(DiffRow::Unified(k));
            rows.extend(comments_on(k));
        }
    }
    let height = usize::from(rect.height);
    let start = first_row(&rows, usize::from(r.scroll), v.extra.line, height);
    let half = rect.width.saturating_sub(2) / 2;
    for (offset, row) in rows.iter().skip(start).take(height).enumerate() {
        let line = Rect { y: rect.y + offset as u16, height: 1, ..rect };
        match row {
            DiffRow::Unified(k) | DiffRow::Split(SplitRow::Across(k)) => draw_diff_line(buf, line, t, &r.diff[*k], v.extra.line == Some(*k)),
            DiffRow::Split(SplitRow::Pair(old, new)) => {
                // The rule, then a column apart from it, so the new side reads as its own.
                let left = Rect { width: half, ..line };
                let right = Rect { x: line.x + half + 2, width: line.width.saturating_sub(half + 2), ..line };
                for (side, k) in [(left, old), (right, new)] {
                    match k {
                        Some(k) => draw_diff_line(buf, side, t, &r.diff[*k], v.extra.line == Some(*k)),
                        None => fill(buf, side, t.bg),
                    }
                }
                put(buf, line.x + half, line.y, &[seg("│ ", Style::default().fg(t.line).bg(t.bg))], line.right());
            }
            DiffRow::Comment(text) => {
                fill(buf, line, t.bg);
                put(buf, line.x, line.y, &[seg(format!("  ✎ {text}"), Style::default().fg(t.accent).bg(t.bg))], line.right());
            }
        }
    }
}

/// One diff line across `line`, tinted by what it did, or marked as the cursor's.
fn draw_diff_line(buf: &mut Buffer, line: Rect, t: &Theme, text: &str, on: bool) {
    let (segs, tint) = panel_diff_line(t, text);
    let bg = if on { t.sel_on(t.bg) } else { tint.unwrap_or(t.bg) };
    fill(buf, line, bg);
    let segs: Vec<Seg> = segs.iter().map(|(s, st)| (s.clone(), st.bg(bg))).collect();
    put(buf, line.x, line.y, &segs, line.right());
}

/// The message in a bordered box; a click on it edits.
fn draw_box(app: &mut App, buf: &mut Buffer, rect: Rect, t: &Theme, boxed: &MessageBox, lines: &[String]) {
    let look = Look::of(&app.cfg.ui);
    let edge = Style::default().fg(if boxed.editing { t.accent } else { t.border }).bg(t.bg);
    panel_box(buf, rect, look, edge);
    let ink = Style::default().fg(t.strong).bg(t.bg);
    for (i, line) in lines.iter().enumerate() {
        let mut segs = vec![seg(line.clone(), ink)];
        if boxed.editing && i + 1 == lines.len() {
            segs.push(seg("▏", Style::default().fg(t.accent).bg(t.bg)));
        }
        put(buf, rect.x + 2, rect.y + 1 + i as u16, &segs, rect.right().saturating_sub(2));
    }
    if !boxed.editing {
        app.hits.push((rect, Hit::Button(Btn::ViewKey('m'))));
    }
}

/// `[ctrl+enter] Commit 2 of 3` and `p Create PR`; while a question waits, it and its two answers.
fn draw_actions(app: &mut App, buf: &mut Buffer, rect: Rect, t: &Theme, v: &ChangesView, r: &Review) {
    if let Some((question, _)) = &v.confirm {
        let q = vec![seg(question.clone(), Style::default().fg(t.strong).bg(t.bg).add_modifier(Modifier::BOLD))];
        let x = put(buf, rect.x, rect.y, &q, rect.right().saturating_sub(12));
        let mut x = x + 1;
        for (key, label) in [('y', "yes"), ('n', "no")] {
            let segs = [chip(&key.to_string(), Style::default().bg(t.btn).fg(t.accent).add_modifier(Modifier::BOLD)), vec![seg(format!(" {label} "), Style::default().fg(t.strong).bg(t.bg))]].concat();
            let end = put(buf, x, rect.y, &segs, rect.right());
            app.hits.push((Rect { x, width: end - x, ..rect }, Hit::Button(Btn::ViewKey(key))));
            x = end;
        }
        return;
    }
    let commit = format!(" Commit {} of {} ", v.picked().len(), r.files.len());
    let key = chip("ctrl+enter", Style::default().bg(t.strong).fg(t.bg).add_modifier(Modifier::BOLD));
    let label = vec![seg(commit, Style::default().fg(t.strong).bg(t.bg))];
    let x = put(buf, rect.x, rect.y, &[key, label].concat(), rect.right());
    app.hits.push((Rect { width: x - rect.x, ..rect }, Hit::Button(Btn::ViewChord(KeyCode::Enter, KeyModifiers::CONTROL))));
    let pr = [chip("p", Style::default().bg(t.btn).fg(t.accent).add_modifier(Modifier::BOLD)), vec![seg(" Create PR", Style::default().fg(t.strong).bg(t.bg))]].concat();
    let px = x + 2;
    let end = put(buf, px, rect.y, &pr, rect.right());
    app.hits.push((Rect { x: px, width: end.saturating_sub(px), ..rect }, Hit::Button(Btn::ViewKey('p'))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_message_is_cut_at_its_head_and_followed_at_its_tail_while_edited() {
        let text = "one\ntwo\nthree\nfour\nfive";
        assert_eq!(box_lines(text, 40, false), ["one", "two", "three…"]);
        assert_eq!(box_lines(text, 40, true), ["three", "four", "five"]);
        assert_eq!(box_lines("one\n", 40, true), ["one", ""], "a new line is a line to type on");
    }

    #[test]
    fn old_and_new_stand_side_by_side_each_removal_beside_the_addition_in_its_place() {
        let diff: Vec<String> =
            ["@@ -1,4 +1,4 @@", " same", "-old one", "-old two", "+new one", " tail", "-gone", "+a", "+b", "-later", "", "\\ No newline at end of file"]
                .iter()
                .map(|l| l.to_string())
                .collect();
        use SplitRow::{Across, Pair};
        assert_eq!(
            split_rows(&diff),
            [
                Across(0),
                Pair(Some(1), Some(1)),
                Pair(Some(2), Some(4)),
                Pair(Some(3), None),
                Pair(Some(5), Some(5)),
                Pair(Some(6), Some(7)),
                Pair(None, Some(8)),
                // A removal after an addition starts a run of its own.
                Pair(Some(9), None),
                Across(11),
            ]
        );
    }

    #[test]
    fn a_split_diff_falls_back_to_unified_when_the_panel_is_narrow() {
        assert!(split_fits(true, SPLIT_MIN_COLS));
        assert!(!split_fits(true, SPLIT_MIN_COLS - 1));
        assert!(!split_fits(false, 200), "only when asked for");
    }

    #[test]
    fn a_files_letter_is_a_for_new_m_for_changed_and_d_for_deleted() {
        let t = crate::theme::Theme::named("night");
        let file = |untracked, deleted| Changed { path: "f".into(), added: 0, removed: 0, untracked, deleted };
        let letter = |f: Changed| {
            let (l, colour) = status_letter(&f);
            (l, colour(&t))
        };
        assert_eq!(letter(file(true, false)), ("A", t.done));
        assert_eq!(letter(file(false, false)), ("M", t.warning));
        assert_eq!(letter(file(false, true)), ("D", t.err));
    }
}
