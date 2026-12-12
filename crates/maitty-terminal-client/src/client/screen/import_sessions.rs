//! Bring in sessions: the Claude and Codex conversations on this computer that its daemon does not run, whatever tool
//! started them (herdr, tmux, a plain terminal), as the desktop's `ImportSessionsDialog.tsx` lists them
//! (`Query::ImportableChats`), drawn as Resume sessions is. First what is running elsewhere now, picked: bringing one
//! in stops it there (`Command::StopElsewhere`, after one question naming them all, since two processes on one
//! conversation write one file) before its conversation resumes here. Then the last day's, and behind "Show older"
//! the rest, not picked. Each pick opens as a terminal in its folder running its agent's own resume command. Unlike
//! Resume sessions it can be put off: Esc closes it and starts nothing. Docs: UI.md, "Bring in sessions".

use super::session_picker::{PickGroup, PickKey, PickPart, PickRow, Picker, draw_pick_list, sessions_word};
use super::*;
use crate::client::Bg;
use crate::client::design::{BtnKind, tilde};
use crate::protocol::{ClientMsg, ImportableChat, Query, RunningElsewhere};
use std::collections::BTreeSet;

/// A conversation written to this lately may still be open in a tool the daemon could not see: it says so.
pub(in crate::client) const OPEN_ELSEWHERE_SECONDS: u64 = 120;
/// Conversations used within this long (a day) are listed under the running ones; older ones wait behind Show older.
pub(in crate::client) const RECENT_SECONDS: u64 = 86_400;

const TITLE: &str = "Bring in sessions";
const LEAD: &str = "Claude and Codex sessions Maiker is not running yet, from any tool or terminal. Each one you pick \
                    opens here and carries on where it left off.";
const RUNNING_NOW: &str = "Running now";
const LAST_DAY: &str = "Last 24 hours";
const OLDER: &str = "Older";
/// Why a session running elsewhere was not brought in when the service is too old to stop it.
const STOP_TOO_OLD: &str = "The Maiker service needs a restart to stop a session running elsewhere";
/// The window's widest, and its rows besides the list and the lead.
const IMPORT_W: u16 = 100;
const LIST_AROUND: u16 = 10;
/// The lead's lines at most: it is short enough for two at any width the window takes.
const LEAD_LINES: usize = 3;
const MIN_H: u16 = 12;

/// Where the list stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client) enum ImportRead {
    Loading,
    Listed,
    /// The service is older than the question.
    Older,
    Failed,
}

/// The window: the daemon's list, what is picked, and whether the question about stopping sessions elsewhere is up.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct ImportView {
    pub read: ImportRead,
    /// The tag the list was asked with: an answer to another ask is not this window's.
    pub tag: u64,
    /// `PickRow::item` indexes this.
    pub chats: Vec<ImportableChat>,
    pub picker: Picker,
    /// "Move them here?" is asked before anything running elsewhere is stopped.
    pub asking: bool,
}

impl ImportView {
    fn picked(&self) -> Vec<ImportableChat> {
        self.picker.picked().into_iter().filter_map(|i| self.chats.get(i).cloned()).collect()
    }
}

/// What a saved conversation is called: the name its agent gave it, else the first thing typed in it.
pub(in crate::client) fn saved_name(chat: &ImportableChat) -> &str {
    match &chat.saved.title {
        Some(title) if !title.trim().is_empty() => title,
        _ => &chat.saved.first_message,
    }
}

/// Written to so lately that its agent may still be running it in a tool the daemon could not see.
pub(in crate::client) fn maybe_open_elsewhere(chat: &ImportableChat, now: u64) -> bool {
    chat.running.is_none() && now.saturating_sub(chat.saved.last_active) < OPEN_ELSEWHERE_SECONDS
}

/// Where a running session runs, as the window says it.
pub(in crate::client) fn host_of(running: &RunningElsewhere) -> String {
    running.host.clone().unwrap_or_else(|| "another terminal".into())
}

/// What a row warns of: a running one moves here, and one written to a moment ago may be open where nothing could see it.
pub(in crate::client) fn note_of(chat: &ImportableChat, now: u64) -> Option<String> {
    if let Some(running) = &chat.running {
        return Some(format!("Running in {}: it stops there and continues here", host_of(running)));
    }
    maybe_open_elsewhere(chat, now).then(|| "May be open elsewhere: close it there first".into())
}

/// The list's places in its three parts: running elsewhere now, used within `RECENT_SECONDS`, and older.
pub(in crate::client) fn by_when(chats: &[ImportableChat], now: u64) -> [Vec<usize>; 3] {
    let mut parts: [Vec<usize>; 3] = Default::default();
    for (i, chat) in chats.iter().enumerate() {
        let part = if chat.running.is_some() {
            0
        } else if now.saturating_sub(chat.saved.last_active) < RECENT_SECONDS {
            1
        } else {
            2
        };
        parts[part].push(i);
    }
    parts
}

/// The question before stopping sessions running elsewhere: its title and body, naming them all and where they run.
pub(in crate::client) fn moving_question(names: &[String], hosts: &[String]) -> (String, String) {
    let many = names.len() != 1;
    let place = match hosts {
        [one] => format!("in {one}"),
        _ => "where they run".into(),
    };
    let title = if many { format!("Move {} sessions here?", names.len()) } else { format!("Move “{}” here?", names[0]) };
    let (stop, carry) = if many { ("stop", "continue") } else { ("stops", "continues") };
    (title, format!("{} {stop} {place} and {carry} in Maiker.", listed(names)))
}

/// `a`, `a and b`, `a, b and c`, each in quotes.
fn listed(names: &[String]) -> String {
    let quoted: Vec<String> = names.iter().map(|n| format!("“{n}”")).collect();
    match quoted.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The note after bringing sessions in, and whether it is a failure.
pub(in crate::client) fn brought_line(brought: usize, failed: usize) -> (String, bool) {
    match (brought, failed) {
        (_, 0) => (format!("Brought in {}", sessions_word(brought)), false),
        (0, _) => ("Could not bring in the sessions".into(), true),
        _ => (format!("Brought in {brought}, but {failed} could not start"), true),
    }
}

/// What the window says when there is no list to show.
fn status_words(read: ImportRead) -> &'static str {
    match read {
        ImportRead::Loading => "Looking for sessions on this computer…",
        ImportRead::Failed => "Could not read the sessions on this computer.",
        ImportRead::Older => "The Maiker service needs a restart to look for sessions to bring in.",
        ImportRead::Listed => "No Claude or Codex session on this computer to bring in. Every one is already here.",
    }
}

/// One process a bring-in stops before it resumes the conversation here, through its own connection so the answer is
/// this stop's. Run off the UI thread.
fn stop_elsewhere(machine: &crate::ipc::Machine, running: &RunningElsewhere) -> Result<(), String> {
    // Tests stop nothing on the machine running them.
    if cfg!(test) {
        return Err("tests stop no process".into());
    }
    let ask = ClientMsg::Command(Command::StopElsewhere { pid: running.pid, started: running.started });
    let target = crate::cli::target::Target::of(machine.clone());
    crate::cli::block_on(crate::cli::request_to(&target, ask)).map(|_| ()).map_err(|e| format!("{e:#}"))
}

impl App {
    /// Open the window and ask this computer's daemon for the list.
    pub(in crate::client) fn open_import(&mut self) {
        self.screen.import_tag += 1;
        let tag = self.screen.import_tag;
        let ask = ClientMsg::Query(Query::ImportableChats { tag });
        // An older daemon passes over a request it cannot read and never answers.
        let read = if ask.introduced_in() > self.local_protocol {
            ImportRead::Older
        } else {
            self.send(MachineId::LOCAL, ask);
            ImportRead::Loading
        };
        let picker = Picker::new(Vec::new(), BTreeSet::new());
        self.mode = Mode::Import(Box::new(ImportView { read, tag, chats: Vec::new(), picker, asking: false }));
    }

    /// The daemon's list: it fills the window that waits for it, and is dropped once that window closed. Only what
    /// can be resumed here is kept: an agent with a resume command and an id fit for a command line.
    pub(in crate::client) fn importable_chats_arrived(&mut self, tag: u64, chats: Vec<ImportableChat>) {
        let cfg = &self.cfg;
        let chats: Vec<ImportableChat> = chats
            .into_iter()
            .filter(|chat| crate::client::resume::resume_command(cfg, &chat.agent, &chat.saved.id).is_ok())
            .collect();
        let now = now_secs();
        let Mode::Import(v) = &mut self.mode else {
            return;
        };
        if v.tag != tag || v.read != ImportRead::Loading {
            return;
        }
        v.picker = import_picker(&chats, now);
        v.chats = chats;
        v.read = ImportRead::Listed;
        self.dirty = true;
    }

    /// The daemon refused a request: a window still waiting for its list would wait forever.
    pub(in crate::client) fn import_failed(&mut self) {
        if let Mode::Import(v) = &mut self.mode
            && v.read == ImportRead::Loading
        {
            v.read = ImportRead::Failed;
        }
    }

    pub(in crate::client) fn on_import_key(&mut self, mut v: ImportView, k: &KeyEvent) {
        if v.asking {
            match k.code {
                KeyCode::Enter => return self.bring_in(v.picked()),
                KeyCode::Esc => v.asking = false,
                _ => {}
            }
        } else if v.read != ImportRead::Listed || v.chats.is_empty() {
            if matches!(k.code, KeyCode::Esc | KeyCode::Enter) {
                self.mode = Mode::Normal;
                return;
            }
        } else {
            match v.picker.on_key(k) {
                PickKey::Commit => return self.import_go(v),
                PickKey::Cancel => {
                    self.mode = Mode::Normal;
                    return;
                }
                PickKey::Taken | PickKey::Other => {}
            }
        }
        self.mode = Mode::Import(Box::new(v));
    }

    /// A button of the window: Bring in (or, in the question, Stop there and bring in), and Not now (or Back).
    pub(in crate::client) fn import_button(&mut self, v: ImportView, button: ScreenHit) {
        let key = match button {
            ScreenHit::PickGo => KeyCode::Enter,
            ScreenHit::PickCancel => KeyCode::Esc,
            _ => return,
        };
        self.on_import_key(v, &KeyEvent::new(key, crossterm::event::KeyModifiers::NONE));
    }

    /// Enter, or Bring in: with one running elsewhere picked the question comes first; with none picked nothing happens.
    pub(in crate::client) fn import_go(&mut self, mut v: ImportView) {
        let picked = v.picked();
        if picked.is_empty() {
            self.mode = Mode::Import(Box::new(v));
        } else if picked.iter().any(|chat| chat.running.is_some()) {
            v.asking = true;
            self.mode = Mode::Import(Box::new(v));
        } else {
            self.bring_in(picked);
        }
    }

    /// Close the window and bring `chats` in. Those running elsewhere are stopped first, one after another off the UI
    /// thread; then every one whose stop held is started here.
    fn bring_in(&mut self, chats: Vec<ImportableChat>) {
        self.mode = Mode::Normal;
        if chats.iter().all(|chat| chat.running.is_none()) {
            let done = chats.into_iter().map(|chat| (chat, Ok(()))).collect();
            return self.start_brought(done);
        }
        // Only the message's kind is read here, to see whether the service knows it.
        let stop = ClientMsg::Command(Command::StopElsewhere { pid: 0, started: 0 });
        if stop.introduced_in() > self.local_protocol {
            let done = chats
                .into_iter()
                .map(|chat| {
                    let stopped = if chat.running.is_some() { Err(STOP_TOO_OLD.to_string()) } else { Ok(()) };
                    (chat, stopped)
                })
                .collect();
            return self.start_brought(done);
        }
        let machine = self.machine.clone();
        self.spawn_bg(move || {
            Bg::Stopped(
                chats
                    .into_iter()
                    .map(|chat| {
                        let stopped = chat.running.as_ref().map_or(Ok(()), |running| stop_elsewhere(&machine, running));
                        (chat, stopped)
                    })
                    .collect(),
            )
        });
    }

    /// Start each session whose stop held, resumed in its folder, and say how many came in.
    pub(in crate::client) fn start_brought(&mut self, done: Vec<(ImportableChat, Result<(), String>)>) {
        let (mut brought, mut failed, mut why) = (0, 0, None);
        // The stops answer later, maybe once another window is open: a start must not close it.
        let mode = std::mem::replace(&mut self.mode, Mode::Normal);
        for (chat, stopped) in done {
            let started = stopped.and_then(|()| crate::client::resume::resume_command(&self.cfg, &chat.agent, &chat.saved.id));
            match started {
                Ok(cmd) => {
                    self.screen_new_session_on(MachineId::LOCAL, chat.folder, Some(cmd), false);
                    brought += 1;
                }
                Err(e) => {
                    failed += 1;
                    why = Some(e);
                }
            }
        }
        self.mode = mode;
        let (line, error) = brought_line(brought, failed);
        // The last reason a session could not come in, after the count.
        let text = match why {
            Some(why) => format!("{line}: {why}"),
            None => line,
        };
        self.notify(text, error);
    }
}

/// The picker for `chats`: its three parts, each by project; what runs elsewhere picked.
fn import_picker(chats: &[ImportableChat], now: u64) -> Picker {
    let [running, recent, older] = by_when(chats, now);
    let ticked = running.iter().copied().collect();
    let part = |title, behind_more, items: &[usize]| PickPart { title: Some(title), behind_more, groups: by_project(chats, items, now, title) };
    Picker::new(vec![part(RUNNING_NOW, false, &running), part(LAST_DAY, false, &recent), part(OLDER, true, &older)], ticked)
}

/// `items` of `chats` by project, each project in the order first met (the daemon's newest first); a worktree's session
/// is listed under its project, with the worktree's name as its branch. A project in two parts folds in each apart.
fn by_project(chats: &[ImportableChat], items: &[usize], now: u64, part: &str) -> Vec<PickGroup> {
    let mut groups: Vec<PickGroup> = Vec::new();
    for &item in items {
        let chat = &chats[item];
        let project = chat.project.as_ref().unwrap_or(&chat.folder);
        let key = format!("{part}:{}", project.display());
        let name = crate::hidden::sanitize(saved_name(chat), false);
        let first = crate::hidden::sanitize(&chat.saved.first_message, false);
        let row = PickRow {
            item,
            agent: super::side::capitalised(&chat.agent),
            branch: chat.project.as_ref().map(|_| crate::hidden::sanitize(&folder_name(&chat.folder), false)),
            age: age(chat.saved.last_active),
            // The first thing typed, under a name its agent gave it; one with no name is called by it already.
            last: if name == first { String::new() } else { first },
            note: note_of(chat, now).map(|n| crate::hidden::sanitize(&n, false)),
            name,
        };
        match groups.iter_mut().find(|g| g.key == key) {
            Some(group) => group.rows.push(row),
            None => groups.push(PickGroup {
                key,
                name: crate::hidden::sanitize(&folder_name(project), false),
                path: crate::hidden::sanitize(&tilde(project), false),
                rows: vec![row],
            }),
        }
    }
    groups
}

/// The window: its title, the lead and how many are picked, the list in its parts, then Not now and Bring in; or, once
/// Bring in is pressed with sessions running elsewhere, the question about moving them.
pub(in crate::client) fn draw_import(app: &mut App, f: &mut Frame, area: Rect, t: &Theme, v: &mut ImportView) {
    let buf = f.buffer_mut();
    dim_all(app, buf, area, t);
    let full = v.read == ImportRead::Loading || !v.chats.is_empty();
    let w = IMPORT_W.min(area.width.saturating_sub(2));
    let lead: Vec<String> = super::service::wrap(LEAD, usize::from(w.saturating_sub(6)).max(1)).into_iter().take(LEAD_LINES).collect();
    let lead_h = lead.len() as u16;
    let want = if full { v.picker.height().max(MIN_H) + LIST_AROUND + lead_h } else { MIN_H };
    let h = want.min(area.height.saturating_sub(4)).max(MIN_H).min(area.height.saturating_sub(2));
    let r = Rect { x: area.x + (area.width - w) / 2, y: area.y + area.height.saturating_sub(h) / 2, width: w, height: h };
    let mut frame = Card::new(t, TITLE).lit(t.accent);
    frame.bg = t.card;
    app.screen.modal_rects.push(r);
    let inside = card(app, buf, r, &frame, t);
    hit(app, r, ScreenHit::Noop);
    let c = Style::default().bg(t.card);
    let x = inside.x + 2;
    let end = inside.right().saturating_sub(2);
    let by = inside.bottom().saturating_sub(3);
    if v.asking {
        return draw_question(app, buf, inside, t, v);
    }
    let picked = v.picker.picked().len();
    if !full || v.read != ImportRead::Listed {
        let words = status_words(v.read);
        put(buf, x, inside.y + 1, &[seg(words, c.fg(t.text))], end);
        let label = if full { "Not now" } else { "Close" };
        btn(app, buf, x, by, label, "Esc", BtnKind::Normal, ScreenHit::PickCancel, end);
        return;
    }
    put(buf, x, inside.y + 1, &[seg(format!("{picked} of {} selected", v.chats.len()), c.fg(t.muted))], end);
    for (i, line) in lead.into_iter().enumerate() {
        super::side::put_cut(buf, x, inside.y + 2 + i as u16, vec![seg(line, c.fg(t.text))], end);
    }
    let list = Rect {
        x: inside.x + 1,
        y: inside.y + 3 + lead_h,
        width: inside.width.saturating_sub(2),
        height: inside.height.saturating_sub(8 + lead_h),
    };
    draw_pick_list(app, buf, list, &mut v.picker, t);
    let go_x = btn(app, buf, x, by, "Not now", "Esc", BtnKind::Normal, ScreenHit::PickCancel, end) + 2;
    let kind = if picked == 0 { BtnKind::Ghost } else { BtnKind::Primary };
    btn(app, buf, go_x, by, &format!("Bring in {}", sessions_word(picked)), "Enter", kind, ScreenHit::PickGo, end);
    panel_bar(buf, r, t, &[("↑↓", "move"), ("Space", "tick"), ("←→", "fold"), ("a", "all or none")]);
}

/// "Move them here?": which sessions stop where they run, that nothing in them is lost, and the two ways on.
fn draw_question(app: &mut App, buf: &mut Buffer, inside: Rect, t: &Theme, v: &ImportView) {
    let picked = v.picked();
    let moving: Vec<&ImportableChat> = picked.iter().filter(|chat| chat.running.is_some()).collect();
    let names: Vec<String> = moving.iter().map(|chat| crate::hidden::sanitize(saved_name(chat), false)).collect();
    let mut hosts: Vec<String> = Vec::new();
    for host in moving.iter().filter_map(|chat| chat.running.as_ref()).map(|r| crate::hidden::sanitize(&host_of(r), false)) {
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    let (title, body) = moving_question(&names, &hosts);
    let c = Style::default().bg(t.card);
    let x = inside.x + 2;
    let end = inside.right().saturating_sub(2);
    put(buf, x, inside.y + 1, &[seg(title, c.fg(t.strong).add_modifier(Modifier::BOLD))], end);
    let width = usize::from(end.saturating_sub(x)).max(1);
    let mut y = inside.y + 3;
    for line in super::service::wrap(&body, width) {
        put(buf, x, y, &[seg(line, c.fg(t.text))], end);
        y += 1;
    }
    put(buf, x, y + 1, &[seg("Each conversation is saved by its agent, so nothing in it is lost.", c.fg(t.muted))], end);
    let by = inside.bottom().saturating_sub(3);
    let go_x = btn(app, buf, x, by, "Back", "Esc", BtnKind::Normal, ScreenHit::PickCancel, end) + 2;
    btn(app, buf, go_x, by, "Stop there and bring in", "Enter", BtnKind::Danger, ScreenHit::PickGo, end);
}

#[cfg(test)]
#[path = "import_sessions_tests.rs"]
mod tests;
