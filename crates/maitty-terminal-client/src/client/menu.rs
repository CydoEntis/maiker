//! Right-click menus for the app's layout: a pane, an agent row, a project, a branch or a
//! worktree. Short, hoverable, and every item does something.

use super::design::{BtnKind, button, put, seg, segs_width};
use super::render::truncate;
use super::screen::{ScreenHit, find, hit};
use super::{App, Mode};
use crate::client::ids::{ClientTerm, MachineId};
use crate::protocol::Command;
use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use std::path::PathBuf;
use unicode_width::UnicodeWidthStr;

/// The sidebar menu's width, so it opens with its right edge under the chip.
const SIDEBAR_MENU_W: u16 = 24;
/// How many snapshots the list offers (each has its number as its key).
const SNAPSHOTS_LISTED: usize = 9;
/// Why a snapshot is not restored while its session's agent works.
pub(super) const RESTORE_WHILE_WORKING: &str =
    "Its agent is working; stop it or wait for the turn to end.";

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Run a command, as its key would: an item of the Project menu.
    Tool(crate::keys::Action),
    /// Show this session in a split of the focused one, on that side.
    Beside(ClientTerm, crate::layout::Dir),
    /// Show this session in the workspace.
    Open(ClientTerm),
    /// Copy the session's folder to the clipboard.
    CopyPath(ClientTerm),
    /// Find in the session's output.
    FindIn(ClientTerm),
    /// The program in this pane is an agent: the app learns it.
    TeachAgent(ClientTerm),
    /// The tools and folder actions of the project this session is in.
    ProjectTools(ClientTerm),
    /// End these (stops what runs in them).
    End(Vec<ClientTerm>),
    Changes(PathBuf),
    RenamePane(ClientTerm),
    /// A chat's name, for every client.
    RenameConversation(crate::conversation::ConversationId),
    /// Put a chat away: it keeps running, and every client stops listing it.
    ArchiveConversation(crate::conversation::ConversationId),
    /// Drop the follow-ups waiting for this agent's turn to end.
    ClearQueue(ClientTerm),
    /// Put a finished or idle session away: it keeps running, out of the lists.
    PutAway(ClientTerm),
    /// List a put-away session again.
    BringBack(ClientTerm),
    /// List a checkout's snapshots (its folder, and whose row asked).
    Snapshots(PathBuf, ClientTerm),
    /// Put a checkout's files back as a snapshot has them: (folder, commit, when, whose row).
    Restore(PathBuf, String, String, ClientTerm),
    /// Rewind the checkout of the session's pane to the snapshot taken before one of its turns,
    /// through the pane's own machine, and tell its agent. `paths` and `total` are what changes.
    Rewind { term: ClientTerm, commit: String, agent: String, paths: Vec<String>, total: usize },
    Split(ClientTerm, crate::layout::Dir),
    RightClicks(ClientTerm),
    RenameProject(String, String),
    /// End everything in a project and forget it.
    CloseProject(usize),
    NewWorktree(usize),
    /// git init and a first commit, so agents there can get worktrees.
    GitInit(PathBuf),
    OpenWorktree(usize),
    /// The clean-up list for a project's worktrees.
    TidyOpen(usize),
    /// Remove these worktrees (each: its folder, and whether to lose uncommitted changes).
    Tidy(MachineId, Vec<(PathBuf, bool)>),
    /// Remove the folder of a worktree you just closed, which holds commits found nowhere
    /// else; its branch stays.
    RemoveKept(PathBuf),
    /// Merge this computer's worktree at this folder into its main checkout's branch.
    MergeWorktree(PathBuf),
    /// Install the newest the app without interrupting the running sessions.
    Update,
    /// Stop the daemon so the window reconnects to the installed version.
    RestartDaemon,
    InstallStatus(String),
    /// How the sidebar groups sessions: `project`, `status` or `machine`.
    GroupBy(&'static str),
    /// How the sidebar orders projects: `""` opened last first, `name` or `machine`.
    ProjectSort(&'static str),
    /// A project heading's menu.
    ProjectMenu(Box<super::screen::HeadRef>),
    /// A machine heading's menu.
    MachineMenu(MachineId),
    /// A shell in a project's folder at once.
    ProjectShell(MachineId, PathBuf),
    /// A new worktree of a project's repository.
    ProjectWorktree(MachineId, PathBuf),
    /// Copy a project's folder.
    CopyProjectPath(String),
    /// Close a project: its sessions stop and it leaves the sidebar.
    CloseOpened(MachineId, super::screen::OpenedProject),
    /// The Colour menu of a project or a machine, by its key in the saved colours.
    ColourMenu(String),
    /// Give a project or a machine a colour (`none` for none), or with `None` its automatic one.
    Colour(String, Option<String>),
    /// What colours a pane's edge: `""` nothing, `project` or `machine`.
    PaneColour(&'static str),
    /// The filter's projects (false) or machines (true).
    FilterMenu(bool),
    /// Show only this project, or (`None`) everything.
    FilterProject(Option<String>),
    /// Show only this machine (its `machine_key`), or every machine.
    FilterMachine(Option<String>),
    /// Every listed project, each opening its menu.
    ProjectsMenu,
    /// Every machine, each opening its menu.
    MachinesMenu,
    /// Order a sidebar group: `""` newest change first, `oldest` or `az`.
    SideSort(&'static str),
    /// Open a session's check output in the evidence sheet.
    CheckOutput(ClientTerm),
    RerunCheck(ClientTerm),
    /// Accept a failed checkpoint (None: the headline); the string is the reason typed in the
    /// confirm, possibly empty.
    OverrideCheck(ClientTerm, String, Option<String>),
    /// Take an override back: the check reads as failed again.
    UndoOverride(ClientTerm),
    /// Delete a reference: (the project root, the file, its name in the references).
    RemoveReference(PathBuf, PathBuf, String),
    /// Delete a skill's folder on this computer: (what names it, its name, where it applies).
    RemoveSkill(maitty_shared::extensions::ExtTarget, String, String),
    /// Type the agent's own `/compact` into the session.
    Compact(ClientTerm),
    /// Interrupt what the agent is doing (as Ctrl+C would); the session stays.
    StopAgent(ClientTerm),
    /// A shell on this machine at once.
    MachineShell(MachineId),
    /// Browse this machine's folders and open one.
    MachineFolder(MachineId),
    /// Clone a repository onto this machine.
    MachineClone(MachineId),
    /// `machine update` for this machine in a popup: install or update the app there.
    MachineUpdate(MachineId),
    MachineReconnect(MachineId),
    /// The Machines dialog with this machine chosen.
    MachineOpen(MachineId),
    /// A machine's details: its service, GitHub and git identity.
    MachineInfo(MachineId),
    /// Start an agent in a folder of this computer with a conversation it saved: (folder,
    /// agent, the agent's id for the conversation).
    Resume(PathBuf, String, String),
    /// Start a closed session again with its conversation: (agent, the agent's id for it).
    Reopen(String, String),
    /// Why this session's status changed.
    StatusLog(ClientTerm),
    /// A row saying the list is on its way; picking it only closes the menu.
    Waiting,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Confirm {
    /// The title bar ("Close pane", "changes").
    pub title: String,
    /// Dim next to the title ("dsa-tool").
    pub sub: String,
    /// What it's about (bold) and a dim detail after it.
    pub what: String,
    pub detail: String,
    /// A plain line of explanation.
    pub note: String,
    /// A short list under the note ("What's new"), or none.
    pub list: Vec<String>,
    /// The button that does it, and its key ("Close", "Enter").
    pub yes: String,
    pub key: char,
    /// Red (destructive) or the accent.
    pub danger: bool,
    pub act: Act,
}

/// Items a confirm's list shows before "…and N more".
const CONFIRM_LIST_MAX: usize = 8;

/// A modal like everything else: what it's about, a line of explanation, the action
/// (red when it destroys something) and Cancel.
pub(super) fn draw_confirm(
    app: &mut App,
    f: &mut ratatui::Frame,
    area: ratatui::layout::Rect,
    t: &crate::theme::Theme,
    c: &Confirm,
) {
    if matches!(c.act, Act::OverrideCheck(..)) {
        return super::screen::draw_override(app, f, area, t, c);
    }
    use super::design::{put, seg};
    use super::screen::{ScreenHit, dim_all, hit, panel};
    use ratatui::layout::Rect;
    use ratatui::style::{Modifier, Style};
    let buf = f.buffer_mut();
    let lit = closing_lines(app, buf, c, t);
    dim_all(app, buf, area, t);
    for (x, y, cell) in lit {
        buf[(x, y)] = cell;
    }
    let widest_item = c
        .list
        .iter()
        .map(|l| l.chars().count() + 10)
        .max()
        .unwrap_or(0);
    let w = (c.what.chars().count() + c.detail.chars().count() + 12)
        .max(c.note.chars().count() + 8)
        .max(widest_item)
        .clamp(58, 90) as u16;
    // The list (its heading, at most CONFIRM_LIST_MAX items and a "more" line), then a gap.
    let shown = c.list.len().min(CONFIRM_LIST_MAX);
    let more = c.list.len() - shown;
    let list_h = if c.list.is_empty() {
        0
    } else {
        2 + shown as u16 + u16::from(more > 0)
    };
    // The sub reads as part of the title, so it is cut first when the header runs out of room.
    let title = if c.sub.is_empty() {
        c.title.clone()
    } else {
        format!("{} · {}", c.title, c.sub)
    };
    let r = panel(app, buf, area, w, 9 + list_h, &title, &[], t);
    let card = Style::default().bg(t.card);
    put(
        buf,
        r.x + 3,
        r.y + 2,
        &[
            seg(
                c.what.clone(),
                card.fg(t.strong).add_modifier(Modifier::BOLD),
            ),
            seg(format!("   {}", c.detail), card.fg(t.muted)),
        ],
        r.right() - 2,
    );
    put(
        buf,
        r.x + 3,
        r.y + 3,
        &[seg(c.note.clone(), card.fg(t.text))],
        r.right() - 2,
    );
    if !c.list.is_empty() {
        put(
            buf,
            r.x + 3,
            r.y + 5,
            &[seg(
                "What's new".to_string(),
                card.fg(t.muted).add_modifier(Modifier::BOLD),
            )],
            r.right() - 2,
        );
        for (i, item) in c.list.iter().take(shown).enumerate() {
            put(
                buf,
                r.x + 3,
                r.y + 6 + i as u16,
                &[
                    seg("• ".to_string(), card.fg(t.accent)),
                    seg(item.clone(), card.fg(t.text)),
                ],
                r.right() - 2,
            );
        }
        if more > 0 {
            put(
                buf,
                r.x + 5,
                r.y + 6 + shown as u16,
                &[seg(format!("…and {more} more"), card.fg(t.muted))],
                r.right() - 2,
            );
        }
    }
    let buttons_y = r.y + 6 + list_h;
    let key = if c.key == '\n' {
        "Enter".to_string()
    } else {
        c.key.to_string()
    };
    let yes = button(
        t,
        &c.yes,
        &key,
        if c.danger {
            BtnKind::Danger
        } else {
            BtnKind::Primary
        },
    );
    let yw = segs_width(&yes);
    let yr = Rect {
        x: r.x + 3,
        y: buttons_y,
        width: yw,
        height: 1,
    };
    put(buf, yr.x, yr.y, &yes, r.right());
    let nr = Rect {
        x: yr.right() + 2,
        y: buttons_y,
        width: 12,
        height: 1,
    };
    put(
        buf,
        nr.x,
        nr.y,
        &button(t, "Cancel", "Esc", BtnKind::Normal),
        r.right(),
    );
    hit(app, yr, ScreenHit::ConfirmYes);
    hit(app, nr, ScreenHit::ConfirmNo);
}

/// The lit lines of the panes a close confirm asks about, kept as drawn so the screen's dimming
/// behind the confirm leaves them bright.
fn closing_lines(
    app: &App,
    buf: &ratatui::buffer::Buffer,
    c: &Confirm,
    t: &Theme,
) -> Vec<(u16, u16, ratatui::buffer::Cell)> {
    let Act::End(ts) = &c.act else {
        return Vec::new();
    };
    app.pane_frames
        .iter()
        .filter(|(term, _)| ts.contains(term))
        .flat_map(|(_, r)| r.intersection(buf.area).positions())
        .filter(|p| buf[(p.x, p.y)].fg == t.err)
        .map(|p| (p.x, p.y, buf[(p.x, p.y)].clone()))
        .collect()
}

/// An item that ends or interrupts something: red, last, and below a line.
fn is_danger(act: &Act) -> bool {
    matches!(
        act,
        Act::End(_) | Act::CloseProject(_) | Act::CloseOpened(..) | Act::ArchiveConversation(_) | Act::StopAgent(_)
    )
}

/// The key an item shows when it has no leader key: the sidebar's own bare keys.
fn sidebar_hint(act: &Act) -> Option<&'static str> {
    match act {
        Act::RenamePane(_) | Act::RenameConversation(_) => Some("F2"),
        Act::End(ts) if ts.len() == 1 => Some("del"),
        _ => None,
    }
}

/// What closing a chat says: the work around it stays.
const CLOSED_CHAT: &str = "Closed the session. Its branch and history are kept.";

/// The context use from which a chat's menu offers to compact it.
pub(in crate::client) const COMPACT_OFFERED_AT: f32 = 80.0;

#[derive(Debug, Clone, PartialEq)]
pub struct ScreenMenu {
    pub title: String,
    pub items: Vec<(String, Act)>,
    pub sel: usize,
    pub at: (u16, u16),
}

impl App {
    fn agent_working(&self, term: ClientTerm) -> bool {
        self.term_info(term)
            .is_some_and(|x| x.status == crate::protocol::Status::Working)
    }

    /// Ask the agent to compact its own context; Maiker summarises nothing itself.
    pub(super) fn send_compact(&self, term: ClientTerm) {
        self.send_input(term, b"/compact\r".to_vec());
    }

    pub(super) fn menu(&mut self, title: String, mut items: Vec<(String, Act)>, at: (u16, u16)) {
        // The destructive items last.
        items.sort_by_key(|(_, a)| is_danger(a));
        self.mode = Mode::ScreenMenu(Box::new(ScreenMenu {
            title,
            items,
            sel: 0,
            at,
        }));
    }

    /// The sidebar foot's ` menu ` chip: the sidebar's own few things, opening upward. The full
    /// Menu is the leader's `.`.
    pub(super) fn sidebar_menu(&mut self) {
        use crate::keys::Action;
        let mut items = Vec::new();
        // The update comes first, where the dot on `menu` points.
        if let Some(v) = self.update_available.clone() {
            items.push((format!("Install update {}", v.trim_start_matches('v')), Act::Tool(Action::Update)));
        } else if self.restart_needed() {
            items.push(("Restart to finish update".to_string(), Act::Tool(Action::Restart)));
        }
        items.extend(self.machine_fix_items());
        items.extend([
            ("Filter sessions".to_string(), Act::Tool(Action::FilterSessions)),
            ("Add machine…".to_string(), Act::Tool(Action::Machines)),
            ("Inbox".to_string(), Act::Tool(Action::Jump)),
            ("Put away…".to_string(), Act::Tool(Action::PutAway)),
            ("Usage and cost".to_string(), Act::Tool(Action::Usage)),
            ("Updates and release notes".to_string(), Act::Tool(Action::Updates)),
            ("Settings".to_string(), Act::Tool(Action::Settings)),
            ("Keys".to_string(), Act::Tool(Action::Help)),
        ]);
        let side = self.screen.side_rect;
        let x = side.right().saturating_sub(SIDEBAR_MENU_W + 1);
        self.menu("menu".into(), items, (x, side.bottom().saturating_sub(1)));
    }

    /// The sidebar's top `+`: start a session here, or add a remote machine.
    pub(super) fn new_menu(&mut self) {
        let items = vec![
            ("New session".to_string(), Act::Tool(crate::keys::Action::PickSession)),
            ("Add remote machine\u{2026}".to_string(), Act::Tool(crate::keys::Action::Machines)),
        ];
        let at = self.screen.new_at;
        self.menu("new".into(), items, at);
    }

    /// The sidebar's `≡`: how sessions are grouped and ordered, the current choices ticked.
    pub(super) fn group_menu(&mut self) {
        use super::screen::Grouping;
        let grouping = self.screen.saved.grouping();
        let sort = self.screen.saved.side_sort.clone();
        let tick = |on: bool| if on { "\u{2713} " } else { "  " };
        let mut items: Vec<(String, Act)> = [(Grouping::Project, "Group by project"), (Grouping::Status, "Group by status"), (Grouping::Machine, "Group by machine")]
            .into_iter()
            .map(|(g, label)| (format!("{}{label}", tick(grouping == g)), Act::GroupBy(g.saved())))
            .collect();
        if grouping == Grouping::Project {
            items.extend(self.project_group_items());
        } else {
            items.extend([
                (format!("{}Newest first", tick(sort.is_empty())), Act::SideSort("")),
                (format!("{}Oldest first", tick(sort == "oldest")), Act::SideSort("oldest")),
                (format!("{}A\u{2013}Z", tick(sort == "az")), Act::SideSort("az")),
            ]);
        }
        items.extend(self.pane_colour_items());
        let at = self.screen.group_at;
        self.menu("sidebar".into(), items, at);
    }

    /// Right-click on a machine heading in the sidebar. A machine whose app is missing or old
    /// has the fix first.
    pub(super) fn menu_for_machine(&mut self, machine: MachineId, at: (u16, u16)) {
        let mut items = Vec::new();
        if let Some(fix) = self.machine_fix(machine) {
            items.push((fix.label(), Act::MachineUpdate(machine)));
        }
        items.push(("New shell here".to_string(), Act::MachineShell(machine)));
        items.push(("Open a folder…".to_string(), Act::MachineFolder(machine)));
        items.push(("Clone a repository…".to_string(), Act::MachineClone(machine)));
        items.push(("Details…".to_string(), Act::MachineInfo(machine)));
        let title = match self.remotes.get(&machine) {
            Some(remote) => {
                items.push(("Colour…".to_string(), Act::ColourMenu(super::screen::machine_colour_key(&remote.name))));
                items.push(("Reconnect".to_string(), Act::MachineReconnect(machine)));
                items.push(("Machines…".to_string(), Act::MachineOpen(machine)));
                crate::hidden::sanitize(&remote.name, false)
            }
            None => "This computer".to_string(),
        };
        self.menu(title, items, at);
    }

    /// The machines whose app is missing or old, each as the item that fixes it.
    fn machine_fix_items(&self) -> Vec<(String, Act)> {
        self.remotes
            .iter()
            .filter_map(|(id, remote)| {
                let fix = self.machine_fix(*id)?;
                let name = crate::hidden::sanitize(&remote.name, false);
                Some((format!("{} on {name}", fix.label()), Act::MachineUpdate(*id)))
            })
            .collect()
    }

    /// Right-click on a pane's content.
    pub(super) fn menu_for_pane(&mut self, term: ClientTerm, at: (u16, u16)) {
        if Some(term) != self.focused() {
            self.cmd_on(term.machine, Command::FocusPane { term: term.term });
        }
        let model = self.screen_model();
        let agent = find(&model, term)
            .map(|(_, _, s)| s.agent.clone())
            .unwrap_or_default();
        use crate::layout::Dir;
        let mut items = vec![
            ("Rename".to_string(), Act::RenamePane(term)),
            ("Split right".to_string(), Act::Split(term, Dir::Right)),
            ("Split down".to_string(), Act::Split(term, Dir::Down)),
            ("Find".to_string(), Act::FindIn(term)),
            (
                if self.screen.right_clicks.contains(&term) {
                    "Stop sending right-clicks to pane"
                } else {
                    "Send right-clicks to pane"
                }
                .to_string(),
                Act::RightClicks(term),
            ),
        ];
        // A program the app doesn't know (an agent started by an alias, say): teach it.
        if let Some(t) = self.term_info(term).filter(|t| {
            t.agent.is_none() && !t.is_shell() && !t.process.is_empty() && t.remote.is_none()
        }) {
            items.push((format!("{} is an agent…", t.process), Act::TeachAgent(term)));
        }
        // What the folder offers that the design has no other place for: worktrees, snapshots,
        // the check.
        items.push(("Project…".to_string(), Act::ProjectTools(term)));
        items.push(("Close pane".to_string(), Act::End(vec![term])));
        self.menu(
            if agent.is_empty() {
                "pane".into()
            } else {
                agent
            },
            items,
            at,
        );
    }

    /// Right-click on a chat row that has no terminal.
    pub(super) fn menu_for_conversation(
        &mut self,
        id: crate::conversation::ConversationId,
        at: (u16, u16),
    ) {
        let Some(c) = self
            .snap_of(self.conversation_machine(id))
            .and_then(|snap| snap.conversations.iter().find(|c| c.id == id))
        else {
            return;
        };
        let title = c.title.clone().unwrap_or_else(|| format!("{} {}", c.agent_label(), id.0));
        let items = vec![
            ("Rename".to_string(), Act::RenameConversation(id)),
            ("Close".to_string(), Act::ArchiveConversation(id)),
        ];
        self.menu(title, items, at);
    }

    /// Right-click on an agent (or shell) row.
    pub(super) fn menu_for_session(&mut self, term: ClientTerm, at: (u16, u16)) {
        if let Some((title, items)) = self.session_items(term) {
            self.menu(title, items, at);
        }
    }

    /// A session's menu: its title and items, for right-click and for the sidebar's
    /// letter keys.
    pub(super) fn session_items(&self, term: ClientTerm) -> Option<(String, Vec<(String, Act)>)> {
        let model = self.screen_model();
        let (_, _, s) = find(&model, term)?;
        let agent = s.agent.clone();
        let dir = find(&model, term).map(|(_, w, _)| w.path.clone());
        let info = self.term_info(term);
        // A program the app doesn't know can be taught.
        let mut items = Vec::new();
        if let Some(t) = info.filter(|t| {
            t.agent.is_none() && !t.is_shell() && !t.process.is_empty() && t.remote.is_none()
        }) {
            items.push((format!("{} is an agent…", t.process), Act::TeachAgent(term)));
        }
        items.push(("Open".to_string(), Act::Open(term)));
        if self.focused() != Some(term) {
            items.push(("Open in split".into(), Act::Beside(term, crate::layout::Dir::Right)));
        }
        items.push(("Rename…".to_string(), Act::RenamePane(term)));
        if let Some(d) = dir
            .filter(|_| self.is_local_pane(term))
            .filter(|d| crate::gitfs::head(d).is_some())
        {
            items.push(("Show changes".to_string(), Act::Changes(d.clone())));
            if s.is_agent && self.cfg.snapshots.enabled {
                items.push(("Snapshots…".to_string(), Act::Snapshots(d, term)));
            }
        }
        items.push(("Copy folder path".to_string(), Act::CopyPath(term)));
        if s.is_agent && info.is_some_and(|t| t.usage.context.is_some_and(|c| c >= COMPACT_OFFERED_AT)) {
            items.push(("Compact the context".to_string(), Act::Compact(term)));
        }
        let queued = info.map_or(0, |t| t.queued.len());
        if queued > 0 {
            items.push((
                format!("Drop queued follow-ups ({queued})"),
                Act::ClearQueue(term),
            ));
        }
        if let Some(check) = info.and_then(|t| t.check()) {
            items.extend(super::screen::check_menu_items(term, check));
        }
        if info.is_some_and(|t| !t.timeline.is_empty()) {
            items.push(("Status log".to_string(), Act::StatusLog(term)));
        }
        if self.can_put_away(term) {
            items.push(("Put away".to_string(), Act::PutAway(term)));
        } else if self.can_bring_back(term) {
            items.push(("Bring back".to_string(), Act::BringBack(term)));
        }
        let interruptible = info.is_some_and(|t| matches!(t.status, crate::protocol::Status::Working | crate::protocol::Status::Blocked));
        if s.is_agent && interruptible {
            items.push(("Stop the agent".to_string(), Act::StopAgent(term)));
        }
        let close = if s.is_agent { "Close session" } else { "Close shell" };
        items.push((close.to_string(), Act::End(vec![term])));
        // Titled by what it is (an agent, or the program's name), never its window title.
        let what = if s.is_agent {
            agent
        } else {
            info.map(|t| t.process.clone())
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| "shell".into())
        };
        let title = if what == s.name {
            what
        } else {
            format!("{} · {}", s.name, truncate(&what, 30))
        };
        Some((title, items))
    }

    /// A checkout's snapshots as a numbered list, newest first; picking one asks, then
    /// restores it.
    pub(super) fn snapshots_menu(
        &mut self,
        dir: PathBuf,
        term: ClientTerm,
        kept: Vec<crate::snapshot::Snapshot>,
        at: (u16, u16),
    ) {
        if kept.is_empty() {
            return self.notify(
                "no snapshots here yet: one is kept each time an agent's turn begins".into(),
                false,
            );
        }
        let items = kept
            .iter()
            .take(SNAPSHOTS_LISTED)
            .enumerate()
            .map(|(i, s)| {
                let when = format!("{} ago · {}", super::screen::age(s.at), s.why);
                (
                    format!("{}  {when}", i + 1),
                    Act::Restore(dir.clone(), s.commit.clone(), when, term),
                )
            })
            .collect();
        self.menu(
            format!("snapshots · {}", super::screen::folder_name(&dir)),
            items,
            at,
        );
    }

    /// The `Project…` item of a pane's menu: the tools that look at the project the pane is in,
    /// then what else the project's folder offers (worktrees, its checks, snapshots, closing it).
    pub(super) fn menu_for_project_tools(&mut self, term: ClientTerm, at: (u16, u16)) {
        if Some(term) != self.focused() {
            self.cmd_on(term.machine, Command::FocusPane { term: term.term });
        }
        let items = self.project_items(term);
        self.menu("Project".into(), items, at);
    }

    /// The items of `term`'s Project menu, in order.
    pub(super) fn project_items(&self, term: ClientTerm) -> Vec<(String, Act)> {
        use crate::keys::Action;
        let mut items: Vec<(String, Act)> = [
            ("Files", Action::Files),
            ("Changes", Action::Changes),
            ("Branches", Action::Branches),
            ("History", Action::History),
            ("References", Action::References),
        ]
        .into_iter()
        .map(|(label, action)| (label.to_string(), Act::Tool(action)))
        .collect();
        let model = self.screen_model();
        if let Some(pi) = model
            .iter()
            .position(|p| p.sessions().any(|s| s.native_term == Some(term)))
        {
            let p = &model[pi];
            if p.git {
                items.push(("New worktree".to_string(), Act::NewWorktree(pi)));
                items.push(("Open worktree…".to_string(), Act::OpenWorktree(pi)));
                items.push(("Tidy worktrees…".to_string(), Act::TidyOpen(pi)));
            } else if self.files_are_here(p.machine) {
                items.push((
                    "Make it a git repo…".to_string(),
                    Act::GitInit(p.path.clone()),
                ));
            }
            items.push((
                "Rename project…".to_string(),
                Act::RenameProject(p.key.clone(), p.name.clone()),
            ));
            items.push(("Close project".to_string(), Act::CloseProject(pi)));
        }
        let dir = self
            .term_info(term)
            .map(|i| i.top.clone().unwrap_or_else(|| i.cwd.clone()));
        if let Some(d) = dir.filter(|d| {
            self.cfg.snapshots.enabled
                && self.is_local_pane(term)
                && crate::gitfs::head(d).is_some()
        }) {
            items.push(("Snapshots…".to_string(), Act::Snapshots(d, term)));
        }
        items.push(("Specialist agents…".to_string(), Act::Tool(Action::Specialists)));
        items.push(("Pull requests".to_string(), Act::Tool(Action::PullRequests)));
        items.push(("Skills".to_string(), Act::Tool(Action::Skills)));
        if let Some(check) = self.term_info(term).and_then(|t| t.check()) {
            items.extend(super::screen::check_menu_items(term, check));
        }
        items
    }

    pub(super) fn on_hy_menu_key(&mut self, mut m: ScreenMenu, k: &KeyEvent) {
        match k.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Down | KeyCode::Char('j') => {
                m.sel = (m.sel + 1) % m.items.len().max(1);
                self.mode = Mode::ScreenMenu(Box::new(m));
            }
            KeyCode::Up | KeyCode::Char('k') => {
                m.sel = (m.sel + m.items.len().max(1) - 1) % m.items.len().max(1);
                self.mode = Mode::ScreenMenu(Box::new(m));
            }
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                if let Some((_, a)) = m.items.get(m.sel).cloned() {
                    self.menu_act(a);
                }
            }
            // Delete: its close item, like x.
            KeyCode::Delete
                if m.items
                    .iter()
                    .any(|(_, a)| matches!(a, Act::End(_) | Act::CloseProject(_))) =>
            {
                self.mode = Mode::Normal;
                if let Some((_, a)) = m
                    .items
                    .iter()
                    .find(|(_, a)| matches!(a, Act::End(_) | Act::CloseProject(_)))
                    .cloned()
                {
                    self.menu_act(a);
                }
            }
            // F2: its rename item, as in the sidebar.
            KeyCode::F(2)
                if m.items
                    .iter()
                    .any(|(_, a)| matches!(a, Act::RenamePane(_) | Act::RenameConversation(_))) =>
            {
                self.mode = Mode::Normal;
                if let Some((_, a)) = m
                    .items
                    .iter()
                    .find(|(_, a)| matches!(a, Act::RenamePane(_) | Act::RenameConversation(_)))
                    .cloned()
                {
                    self.menu_act(a);
                }
            }
            // An item's key picks it: a bound key as the keymap has it, a letter as typed (O is
            // not o), else whatever the case.
            _ if pressed(&menu_keys(self, &m.items), k).is_some() => {
                let i = pressed(&menu_keys(self, &m.items), k).unwrap_or(0);
                self.mode = Mode::Normal;
                if let Some((_, a)) = m.items.get(i).cloned() {
                    self.menu_act(a);
                }
            }
            // A numbered list (presets): its number picks it.
            KeyCode::Char(c @ '1'..='9') if m.items.iter().any(|(l, _)| l.starts_with("1 ")) => {
                let i = c as usize - '1' as usize;
                if let Some((_, a)) = m.items.get(i).cloned() {
                    self.mode = Mode::Normal;
                    self.menu_act(a);
                } else {
                    self.mode = Mode::ScreenMenu(Box::new(m));
                }
            }
            _ => self.mode = Mode::ScreenMenu(Box::new(m)),
        }
    }

    pub(super) fn menu_pick(&mut self, i: usize) {
        let Mode::ScreenMenu(m) = std::mem::replace(&mut self.mode, Mode::Normal) else {
            return;
        };
        if let Some((_, a)) = m.items.get(i).cloned() {
            self.menu_act(a);
        }
    }

    /// The server kept a worktree you closed because it holds commits found nowhere else:
    /// ask whether its folder goes. Enter keeps it; only the button's key removes it.
    pub(super) fn ask_remove_worktree(&mut self, path: PathBuf, name: String, why: String) {
        if !matches!(self.mode, Mode::Normal) {
            self.notify(format!("kept worktree {name}: {why}"), false);
            return;
        }
        self.mode = Mode::Confirm(Box::new(Confirm {
            title: "Keep worktree?".into(),
            sub: String::new(),
            what: name,
            detail: path.display().to_string(),
            note: format!(
                "It's {why}. Its folder stays unless you remove it; its branch stays either way."
            ),
            list: Vec::new(),
            yes: "Remove folder".into(),
            key: 'r',
            danger: true,
            act: Act::RemoveKept(path),
        }));
    }

    /// A chat's title for a question about it, or a plain word when it has none.
    fn chat_title(&self, id: crate::conversation::ConversationId) -> String {
        self.snap_of(self.conversation_machine(id))
            .and_then(|snap| snap.conversations.iter().find(|c| c.id == id))
            .and_then(|c| c.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "this session".into())
    }

    /// What a menu item does; closing things asks first, a plain shell too.
    pub(super) fn menu_act(&mut self, a: Act) {
        let model = self.screen_model();
        let ask: Option<Confirm> = match &a {
            // Closing anything asks first, by whatever route it was asked for (a key, the pane's x, a menu, a click on the row).
            Act::End(ts) if let [term] = ts.as_slice() => {
                let name = super::screen::session_name(self, &model, *term);
                let running = self.agent_running(*term);
                Some(Confirm {
                    title: if running { "Stop session".into() } else { "Close".into() },
                    sub: String::new(),
                    what: name,
                    detail: String::new(),
                    note: if running {
                        "The agent is working: closing stops it. You can undo for a few seconds with the leader, then Ctrl+Z.".into()
                    } else {
                        "You can undo for a few seconds with the leader, then Ctrl+Z.".into()
                    },
                    list: Vec::new(),
                    yes: "Close".into(),
                    key: '\n',
                    danger: true,
                    act: a.clone(),
                })
            }
            Act::ArchiveConversation(id) => Some(Confirm {
                title: "Close".into(),
                sub: String::new(),
                what: self.chat_title(*id),
                detail: String::new(),
                note: "It keeps running in the background; every app stops listing it.".into(),
                list: Vec::new(),
                yes: "Close".into(),
                key: '\n',
                danger: true,
                act: a.clone(),
            }),
            Act::End(ts) => Some(Confirm {
                title: "Close panes".into(),
                sub: String::new(),
                what: format!("{} panes", ts.len()),
                detail: String::new(),
                note: "The programs running in them will stop.".into(),
                list: Vec::new(),
                yes: "Close".into(),
                key: '\n',
                danger: true,
                act: a.clone(),
            }),
            // Refused while it works (menu_do says so): nothing to ask.
            Act::Restore(_, _, _, term) if self.agent_working(*term) => None,
            Act::Restore(dir, _, when, _) => Some(Confirm {
                title: "Restore snapshot".into(),
                sub: String::new(),
                what: super::screen::folder_name(dir),
                detail: when.clone(),
                note: "The files go back to how they were then. What's there now is kept as a snapshot first, so this can be taken back.".into(),
                list: Vec::new(),
                yes: "Restore".into(),
                key: '\n',
                danger: false,
                act: a.clone(),
            }),
            Act::Rewind { term, .. } if self.agent_working(*term) => None,
            Act::Rewind { agent, paths, total, .. } => Some(Confirm {
                title: "Rewind to before this turn".into(),
                sub: String::new(),
                what: format!("{total} file{}", if *total == 1 { "" } else { "s" }),
                detail: "change back".into(),
                note: format!(
                    "The files go back to how they were before this turn; later turns' changes go too. What's there now is kept as a snapshot first, so Snapshots… can take it back. {agent} is told its files were rewound."
                ),
                list: paths.clone(),
                yes: "Rewind".into(),
                key: '\n',
                danger: true,
                act: a.clone(),
            }),
            Act::RemoveReference(_, _, name) => Some(Confirm {
                title: "Remove reference".into(),
                sub: String::new(),
                what: name.clone(),
                detail: String::new(),
                note: "The file is deleted from the project's references, and agents no longer see it.".into(),
                list: Vec::new(),
                yes: "Remove".into(),
                key: '\n',
                danger: true,
                act: a.clone(),
            }),
            // Enter keeps the skill (input.rs): only `d`, as you asked to remove it, deletes it.
            Act::RemoveSkill(_, name, place) => Some(Confirm {
                title: "Remove skill".into(),
                sub: String::new(),
                what: name.clone(),
                detail: place.clone(),
                note: "Deletes its folder and all in it for good. A linked one loses only the link.".into(),
                list: Vec::new(),
                yes: "Remove".into(),
                key: 'd',
                danger: true,
                act: a.clone(),
            }),
            Act::GitInit(p) => Some(Confirm {
                title: "Make it a git repo".into(),
                sub: String::new(),
                what: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                detail: p.display().to_string(),
                note: "git init, then what's there as the first commit. Agents then get worktrees.".into(),
                list: Vec::new(),
                yes: "Make it a git repo".into(),
                key: 'g',
                danger: false,
                act: a.clone(),
            }),
            Act::OverrideCheck(t, _, name) => match self.override_confirm(*t, name.clone()) {
                Some(c) => Some(c),
                None => return,
            },
            Act::CloseOpened(_, project) => Some(self.close_project_confirm(&a, project)),
            Act::CloseProject(pi) => model.get(*pi).map(|p| {
                let n = p.sessions().count();
                let away = self.put_away_in(&p.key);
                let mut detail = format!("{n} pane{}", if n == 1 { "" } else { "s" });
                let mut note = "Everything running in it stops; the folder stays where it is.".to_string();
                if away > 0 {
                    detail.push_str(&format!(", {away} put away"));
                    note = "Listed sessions stop; what is put away keeps running; the folder stays.".into();
                }
                Confirm {
                    title: "Close project".into(),
                    sub: String::new(),
                    what: p.name.clone(),
                    detail,
                    note,
                    list: Vec::new(),
                    yes: "Close".into(),
                    key: '\n',
                    danger: true,
                    act: a.clone(),
                }
            }),
            _ => None,
        };
        match ask {
            Some(c) => {
                // Asked from the sidebar: come back to it afterwards, on the next row (the
                // one asked about is going), or the same row when it stays.
                // The cursor is still on a row when the leader key or the actions list was
                // opened from the sidebar: that's the sidebar too.
                let from_side = self.mode == Mode::Side || self.screen.cursor.is_some();
                self.screen.side_return = match &c.act {
                    _ if !from_side => None,
                    Act::Restore(_, _, _, t) | Act::OverrideCheck(t, ..) => {
                        Some(super::screen::SideItem::Sess(self.session_key(*t)))
                    }
                    _ => self.side_after_close(),
                };
                self.mode = Mode::Confirm(Box::new(c));
            }
            None => self.menu_do(a),
        }
    }

    pub(super) fn menu_do(&mut self, a: Act) {
        // Tidy works on another machine too: its daemon says where each worktree stands.
        if let Act::NewWorktree(pi) | Act::OpenWorktree(pi) = a {
            let machine = self
                .screen_model()
                .get(pi)
                .map_or(MachineId::LOCAL, |p| p.machine);
            if !self.guard_local(machine, super::routing::Feature::Worktrees) {
                return;
            }
        }
        match a {
            Act::MachineShell(machine) => self.new_ship_on(machine),
            Act::MachineFolder(machine) => self.open_finder_on(machine),
            Act::MachineClone(machine) => self.open_clone_repo_on(machine),
            Act::MachineUpdate(machine) => self.machine_update_from_side(machine),
            Act::MachineReconnect(machine) => {
                if let Some(name) = self.remotes.get(&machine).map(|r| r.name.clone()) {
                    let said = self.machine_retry(&name);
                    self.notify(said.text, said.error);
                }
            }
            Act::MachineOpen(machine) => self.open_machines_on(machine),
            Act::MachineInfo(machine) => self.open_machine_info(machine),
            Act::Resume(dir, agent, id) => self.resume_saved(dir, &agent, &id),
            Act::Reopen(agent, session) => self.reopen_closed(agent, session),
            Act::StatusLog(term) => self.mode = Mode::StatusLog { term, top: 0 },
            Act::Waiting => {}
            // A terminal that belongs to a chat is named through the chat, so every client
            // shows the same name.
            Act::RenamePane(t)
                if let Some(id) = self.term_info(t).and_then(|x| x.conversation_id) =>
            {
                self.menu_do(Act::RenameConversation(id));
            }
            Act::RenamePane(t) => {
                let cur = self
                    .term_info(t)
                    .map(|x| x.label.clone())
                    .unwrap_or_default();
                self.mode = Mode::Prompt {
                    kind: super::PromptKind::RenamePane(t),
                    input: cur,
                };
            }
            Act::RenameConversation(id) => {
                let cur = self
                    .snap_of(self.conversation_machine(id))
                    .and_then(|snap| snap.conversations.iter().find(|c| c.id == id))
                    .and_then(|c| c.title.clone())
                    .unwrap_or_default();
                self.mode = Mode::Prompt {
                    kind: super::PromptKind::RenameConversation(id),
                    input: cur,
                };
            }
            Act::ArchiveConversation(id) => self.archive_conversation(id),
            Act::PutAway(t) => self.put_away(t),
            Act::BringBack(t) => self.bring_back(t),
            Act::Split(t, dir) => {
                let cwd = self
                    .term_info(t)
                    .map(|x| x.top.clone().unwrap_or_else(|| x.cwd.clone()))
                    .unwrap_or_else(|| self.here_dir());
                self.screen.split_dir = Some(dir);
                if self.focused() != Some(t) {
                    self.cmd_on(t.machine, Command::FocusPane { term: t.term });
                }
                self.begin_split(t);
                self.leave_shortcut_mode();
                self.cmd_on(
                    t.machine,
                    Command::NewWorkspace {
                        cwd: Some(cwd),
                        name: None,
                        cmd: None,
                    },
                );
            }
            Act::Update => self.start_update(),
            Act::ProjectSort(_)
            | Act::ProjectMenu(_)
            | Act::MachineMenu(_)
            | Act::ProjectShell(..)
            | Act::ProjectWorktree(..)
            | Act::CopyProjectPath(_)
            | Act::CloseOpened(..)
            | Act::ColourMenu(_)
            | Act::Colour(..)
            | Act::PaneColour(_)
            | Act::FilterMenu(_)
            | Act::FilterProject(_)
            | Act::FilterMachine(_)
            | Act::ProjectsMenu
            | Act::MachinesMenu => self.project_act(a),
            Act::SideSort(sort) => {
                self.screen.saved.side_sort = sort.to_string();
                self.screen.save();
                self.screen.side_scroll = 0;
                self.screen.follow = true;
            }
            Act::GroupBy(grouping) => {
                let grouping = match grouping {
                    "status" => super::screen::Grouping::Status,
                    "machine" => super::screen::Grouping::Machine,
                    _ => super::screen::Grouping::Project,
                };
                self.screen.saved.set_grouping(grouping);
                self.screen.save();
                self.screen.side_scroll = 0;
                self.screen.follow = true;
            }
            Act::RestartDaemon => self.restart_daemon_now(),
            Act::InstallStatus(agent) => {
                self.notify(format!("setting up {agent} status…"), false);
                self.spawn_bg(move || {
                    let result = crate::cli::integrations::install_status(&agent);
                    super::Bg::Then(Box::new(move |app: &mut App| match result {
                        Ok(_) => {
                            // Settings reads Claude's hook state once; a connect from here must not leave it saying "not installed".
                            if agent == "claude" {
                                app.claude_hooks = Some(true);
                            }
                            // Codex's trust is read again the next time Settings > Agents shows.
                            if agent == "codex" {
                                app.codex_hooks = None;
                                app.codex_hooks_asked = false;
                            }
                            let name = maitty_agent_integrations::STATUS_AGENTS.iter().find(|a| a.id == agent).map_or(agent.as_str(), |a| a.name);
                            app.notify(format!("{name} status installed; restart {name} to load it (Pi also supports /reload)"), false)
                        }
                        Err(e) => app.notify(format!("couldn't set up {agent} status: {e:#}"), true),
                    }))
                });
            }
            Act::GitInit(dir) => {
                self.notify("making it a git repo…".into(), false);
                self.spawn_bg(move || {
                    let result = git_init(&dir);
                    super::Bg::Then(Box::new(move |app: &mut App| {
                        match result {
                            Ok(()) => app.notify(
                                "it's a git repo now; new agents get their own worktree".into(),
                                false,
                            ),
                            Err(e) => app.notify(e, true),
                        }
                        app.screen_fresh();
                    }))
                });
            }
            Act::ProjectTools(term) => {
                let at = self.hover.map_or((0, 0), |p| (p.x, p.y + 1));
                self.menu_for_project_tools(term, at);
            }
            Act::TeachAgent(term) => {
                self.cmd_on(term.machine, Command::TeachAgent { term: term.term })
            }
            Act::TidyOpen(pi) => self.tidy_open(pi),
            Act::ClearQueue(term) => {
                self.cmd_on(term.machine, Command::ClearQueue { term: term.term })
            }
            Act::Snapshots(dir, term) => {
                let at = self
                    .screen
                    .row_y
                    .get(&term)
                    .map(|y| (self.screen.saved.side_w.unwrap_or(0), *y))
                    .unwrap_or((0, 0));
                self.spawn_bg(move || {
                    let kept = crate::snapshot::list(&dir);
                    super::Bg::Then(Box::new(move |app: &mut App| {
                        app.snapshots_menu(dir, term, kept, at)
                    }))
                });
            }
            // Its agent would keep writing into files being rolled back, even after you confirmed.
            Act::Restore(_, _, _, term) if self.agent_working(term) => {
                self.notify(RESTORE_WHILE_WORKING.into(), true)
            }
            Act::Rewind { term, .. } if self.agent_working(term) => self.notify(RESTORE_WHILE_WORKING.into(), true),
            Act::Rewind { term, commit, .. } => self.start_rewind(term, commit),
            Act::Restore(dir, commit, _, _) => {
                self.notify("restoring…".into(), false);
                self.spawn_bg(move || {
                    let result = crate::snapshot::restore(&dir, &commit);
                    super::Bg::Then(Box::new(move |app: &mut App| {
                        match result {
                            Ok(0) => {
                                app.notify("the files are already as they were then".into(), false)
                            }
                            Ok(n) => app.notify(
                                format!(
                                    "Restored {n} file{} · the newest snapshot takes it back",
                                    if n == 1 { "" } else { "s" }
                                ),
                                false,
                            ),
                            Err(e) => app.notify(format!("couldn't restore: {e}"), true),
                        }
                        app.branch_sheet_reload();
                        app.screen_fresh();
                    }))
                });
            }
            Act::RemoveReference(root, path, name) => self.remove_reference(root, path, name),
            Act::RemoveSkill(target, name, _) => self.remove_skill(target, name),
            Act::Tidy(machine, items) => {
                self.notify("Cleaning up worktrees…".into(), false);
                self.cmd_on(
                    machine,
                    Command::TidyWorktrees {
                        items,
                        answer_each: false,
                    },
                );
            }
            Act::MergeWorktree(folder) => self.kept_merge(folder),
            Act::RemoveKept(path) => {
                self.notify("Removing the worktree's folder…".into(), false);
                self.cmd(Command::TidyWorktrees {
                    items: vec![(path, false)],
                    answer_each: false,
                });
            }
            Act::RightClicks(t) => {
                if !self.screen.right_clicks.remove(&t) {
                    self.screen.right_clicks.insert(t);
                    self.notify(
                        concat!(
                            "right-clicks go to this pane now (Shift+right-click for ",
                            env!("APP_COMMAND"),
                            "'s menu)"
                        )
                        .into(),
                        false,
                    );
                }
            }
            Act::Tool(action) => self.act(action),
            Act::RenameProject(key, name) => {
                self.mode = Mode::Prompt {
                    kind: super::PromptKind::RenameProject(key),
                    input: name,
                }
            }
            Act::CloseProject(pi) => {
                let model = self.screen_model();
                if let Some(p) = model.get(pi) {
                    for s in p.sessions() {
                        let machine = s.key.machine;
                        match (s.native_term, s.key.key) {
                            (Some(term), key) => {
                                self.cmd_on(machine, Command::ClosePane { term: term.term });
                                if let crate::protocol::SessionKey::Conversation(id) = key {
                                    self.cmd_on(
                                        machine,
                                        Command::ConversationArchive { id, archived: true },
                                    );
                                }
                            }
                            (None, crate::protocol::SessionKey::Conversation(id)) => {
                                self.cmd_on(
                                    machine,
                                    Command::ConversationArchive { id, archived: true },
                                );
                            }
                            (None, crate::protocol::SessionKey::Pane(_)) => {}
                        }
                    }
                }
            }
            Act::NewWorktree(pi) => {
                self.screen_new(pi, false);
                if let Mode::ScreenPane(np) = &mut self.mode {
                    np.place = Some(0);
                }
            }
            Act::OpenWorktree(pi) => {
                let model = self.screen_model();
                let Some(p) = model.get(pi) else { return };
                let key = super::design::path_key(&p.path);
                let ws = self.snap_of(p.machine).and_then(|snap| {
                    snap.workspaces.iter().find(|w| {
                        w.tabs.iter().flat_map(|t| t.layout.leaves()).any(|id| {
                            snap.terms
                                .get(&id)
                                .and_then(|t| t.root.as_ref())
                                .is_some_and(|r| super::design::path_key(r) == key)
                        })
                    })
                });
                let dir = p.path.clone();
                match ws.map(|w| w.id) {
                    Some(ws) => {
                        self.send(
                            p.machine,
                            crate::protocol::ClientMsg::Query(crate::protocol::Query::Worktrees {
                                ws,
                            }),
                        );
                        self.mode = Mode::Worktrees {
                            ws,
                            cmd: None,
                            items: None,
                            branches: None,
                            query: String::new(),
                            sel: 0,
                        };
                        self.load_worktree_branches(ws, dir);
                    }
                    None => self.notify("start something in this project first".into(), true),
                }
            }
            Act::Open(t) => self.screen_focus(t),
            Act::CopyPath(t) => {
                let path = self.term_info(t).map(|x| x.cwd.display().to_string());
                match path {
                    Some(path) => {
                        super::copy::to_clipboard(&path);
                        self.notify(format!("Copied {path}"), false);
                    }
                    None => self.notify("no folder to copy".into(), true),
                }
            }
            Act::FindIn(t) => {
                if self.enter_copy(t)
                    && let Mode::Copy(c) = &mut self.mode
                {
                    c.input = Some(String::new());
                    c.backward = true;
                }
            }
            Act::Beside(t, dir) => {
                self.screen.split_dir = Some(dir);
                if let Some(f) = self.focused() {
                    self.screen_unshow(t);
                    self.screen.pending_split = Some((f, std::time::Instant::now()));
                    self.cmd_on(t.machine, Command::FocusPane { term: t.term });
                }
            }
            // One session closes with an Undo (the asking was done by `menu_act`).
            Act::End(ts) => {
                if let [term] = ts.as_slice() {
                    let chat = self.term_info(*term).is_some_and(|t| t.agent.is_some());
                    self.close_session(*term);
                    if chat {
                        self.notify(CLOSED_CHAT.into(), false);
                    }
                    return;
                }
                for t in ts {
                    // Out of its split first: the pane beside it takes the room (and the
                    // focus), so nothing else slides into its place.
                    self.screen_unshow(t);
                    // A chat's terminal closing puts the chat away too, so the desktop app
                    // doesn't keep listing a session you closed.
                    if let Some(id) = self.term_info(t).and_then(|x| x.conversation_id) {
                        self.cmd_on(
                            t.machine,
                            Command::ConversationArchive { id, archived: true },
                        );
                    }
                    self.cmd_on(t.machine, Command::ClosePane { term: t.term });
                }
            }
            Act::Changes(p) => self.open_changes(p),
            Act::Compact(t) => self.send_compact(t),
            Act::StopAgent(t) => self.send_input(t, vec![3]),
            Act::CheckOutput(t) => self.open_check_sheet(t),
            Act::RerunCheck(t) => self.rerun_check(t),
            Act::OverrideCheck(t, reason, name) => self.override_check(t, name, reason),
            Act::UndoOverride(t) => self.undo_override(t, None),
        }
    }
}

/// What a new repo ignores when it has no .gitignore of its own, so its first commit
/// doesn't take in dependencies, build output or secrets.
const DEFAULT_GITIGNORE: &str =
    "node_modules/\ntarget/\ndist/\nbuild/\n.venv/\n__pycache__/\n.env\n.env.*\n*.log\n.DS_Store\n";

/// `git init`, a .gitignore when there isn't one, and a first commit (worktrees need one).
fn git_init(dir: &std::path::Path) -> Result<(), String> {
    let run = |args: &[&str]| {
        let mut c = std::process::Command::new("git");
        c.arg("-C").arg(dir).args(args);
        crate::proc::quiet(&mut c);
        match c.output() {
            Ok(o) if o.status.success() => Ok(()),
            Ok(o) => Err(String::from_utf8_lossy(&o.stderr)
                .lines()
                .next()
                .unwrap_or("git failed")
                .to_string()),
            Err(e) => Err(format!("couldn't run git: {e}")),
        }
    };
    run(&["init", "-q"])?;
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        std::fs::write(&ignore, DEFAULT_GITIGNORE)
            .map_err(|e| format!("couldn't write .gitignore: {e}"))?;
    }
    run(&["add", "-A"])?;
    run(&["commit", "-q", "-m", "Initial commit"]).map_err(|e| {
        format!("the first commit failed ({e}); is git set up with your name and email?")
    })
}

/// A check's actions keep the keys they have on the row, in the evidence sheet and the Inbox.
fn check_key(a: &Act) -> Option<char> {
    match a {
        Act::CheckOutput(_) => Some('o'),
        Act::RerunCheck(_) => Some('r'),
        Act::OverrideCheck(..) => Some('O'),
        Act::UndoOverride(_) => Some('u'),
        _ => None,
    }
}

/// The key that runs a menu item: the leader key bound to the same action, from the live
/// keymap (pressed without the leader while the menu is open), else a letter of its own.
#[derive(Debug, Clone, PartialEq)]
pub enum MenuKey {
    Bound(crate::keys::KeySpec),
    Letter(char),
}

impl MenuKey {
    /// As a keycap would read: `v`, `Alt+←`.
    #[cfg(test)]
    pub fn label(&self) -> String {
        match self {
            MenuKey::Bound(k) => super::design::long_key(k),
            MenuKey::Letter(c) => c.to_string(),
        }
    }

    /// The character it is typed as, when it is one with no modifier.
    #[cfg(test)]
    pub fn as_char(&self) -> Option<char> {
        match self {
            MenuKey::Letter(c) => Some(*c),
            MenuKey::Bound(k) if k.mods.is_empty() => {
                if let KeyCode::Char(c) = k.code {
                    Some(c)
                } else {
                    None
                }
            }
            MenuKey::Bound(_) => None,
        }
    }
}

/// Which item `k` runs: a bound key as the keymap has it, else a letter as typed, else the
/// letter whatever its case.
fn pressed(keys: &[Option<MenuKey>], k: &KeyEvent) -> Option<usize> {
    let spec = crate::keys::KeySpec::from_event(k);
    if let Some(i) = keys
        .iter()
        .position(|key| *key == Some(MenuKey::Bound(spec)))
    {
        return Some(i);
    }
    let KeyCode::Char(c) = k.code else {
        return None;
    };
    if k.modifiers
        .intersects(crossterm::event::KeyModifiers::CONTROL | crossterm::event::KeyModifiers::ALT)
    {
        return None;
    }
    let letter = |c: char| keys.iter().position(|key| *key == Some(MenuKey::Letter(c)));
    letter(c).or_else(|| letter(c.to_ascii_lowercase()))
}

/// The leader action an item does the same as, whose key it then shows: splitting, moving the
/// pane to a side, closing one pane, a checkout's changes.
fn bound_action(act: &Act) -> Option<crate::keys::Action> {
    use crate::keys::Action;
    use crate::layout::Dir;
    match act {
        Act::Split(_, Dir::Right) => Some(Action::SplitRight),
        Act::Split(_, Dir::Down) => Some(Action::SplitDown),
        Act::End(ts) if ts.len() == 1 => Some(Action::ClosePane),
        Act::Changes(_) => Some(Action::Changes),
        Act::RenamePane(_) => Some(Action::RenameWorkspace),
        Act::Tool(a) => Some(a.clone()),
        _ => None,
    }
}

/// The first leader key bound to `action`, in the keymap's order.
fn bound_key(app: &App, action: &crate::keys::Action) -> Option<crate::keys::KeySpec> {
    app.keymap
        .prefixed_order
        .iter()
        .find(|k| app.keymap.prefixed.get(k) == Some(action))
        .copied()
}

/// A key for each item: the leader key of the action it does the same as, else the first letter
/// of its label not taken yet (j and k move). Numbered lists (presets) use their numbers. On a
/// session with a check, its keys are reserved whichever of its actions apply, so the other
/// items' letters never move.
pub(super) fn menu_keys(app: &App, items: &[(String, Act)]) -> Vec<Option<MenuKey>> {
    let bound: Vec<Option<crate::keys::KeySpec>> = items
        .iter()
        .map(|(_, a)| {
            bound_action(a)
                .and_then(|b| bound_key(app, &b))
                .filter(|k| !menu_owns(items, a, k))
        })
        .collect();
    let letters = menu_letters(items, &bound);
    bound
        .into_iter()
        .zip(letters)
        .map(|(b, l)| b.map(MenuKey::Bound).or(l.map(MenuKey::Letter)))
        .collect()
}

/// Whether the menu itself answers `k` before any item could: moving (j, k and the arrows),
/// picking, closing, a check's letters, or the x that closes when it is another item's. A bound
/// key it owns is not shown on `act`, which gets a letter instead, so every key shown runs its
/// item.
fn menu_owns(items: &[(String, Act)], act: &Act, k: &crate::keys::KeySpec) -> bool {
    if !k.mods.is_empty() && k.mods != crossterm::event::KeyModifiers::SHIFT {
        return false;
    }
    let KeyCode::Char(c) = k.code else {
        return matches!(
            k.code,
            KeyCode::Up | KeyCode::Down | KeyCode::Enter | KeyCode::Esc | KeyCode::Delete
        );
    };
    let checks = items.iter().any(|(_, a)| check_key(a).is_some());
    let closes = |a: &Act| matches!(a, Act::End(_) | Act::CloseProject(_));
    matches!(c, 'j' | 'k')
        || checks && matches!(c, 'r' | 'o' | 'O' | 'u')
        || c == 'x' && !closes(act) && items.iter().any(|(_, a)| closes(a))
}

/// Each item's key as the character typed for it (None for a key with a modifier, or none).
#[cfg(test)]
pub(super) fn menu_chars(app: &App, items: &[(String, Act)]) -> Vec<Option<char>> {
    menu_keys(app, items)
        .into_iter()
        .map(|k| k.and_then(|k| k.as_char()))
        .collect()
}

/// The letters of the items with no bound key, kept clear of the bound keys typed as letters.
fn menu_letters(
    items: &[(String, Act)],
    bound: &[Option<crate::keys::KeySpec>],
) -> Vec<Option<char>> {
    // Taken already where a row's letters work (the sidebar): moving, actions, follow-up, why.
    let mut used: Vec<char> = vec!['j', 'k', 'a', 'm', 'i'];
    used.extend(
        bound
            .iter()
            .flatten()
            .filter(|k| k.mods.is_empty())
            .filter_map(|k| {
                if let KeyCode::Char(c) = k.code {
                    Some(c)
                } else {
                    None
                }
            }),
    );
    // Closing is always x.
    let closes = |a: &Act| matches!(a, Act::End(_) | Act::CloseProject(_));
    if items.iter().any(|(_, a)| closes(a)) {
        used.push('x');
    }
    if items.iter().any(|(_, a)| check_key(a).is_some()) {
        used.extend(['r', 'o', 'u']);
    }
    items
        .iter()
        .zip(bound)
        .map(|((l, a), b)| {
            if b.is_some() {
                return None;
            }
            if closes(a) {
                return Some('x');
            }
            if let Some(key) = check_key(a) {
                return Some(key);
            }
            if l.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return None;
            }
            let c = l
                .chars()
                .filter(|c| c.is_ascii_alphabetic())
                .map(|c| c.to_ascii_lowercase())
                .find(|c| !used.contains(c))?;
            used.push(c);
            Some(c)
        })
        .collect()
}

/// A menu (right-click, a chip's): a box in the accent on the panel ground, one row per item with
/// its leader key at the right in the accent when it has one, a line before the item that ends
/// something, which is red. It opens under its point, or above it when there is no room below
/// (the sidebar foot's chips). Letters a menu gives items of its own (`menu_keys`) run them
/// while it is open but are not shown: a bare letter beside an item reads as a key that works
/// anywhere.
pub(super) fn draw_menu(app: &mut App, f: &mut Frame, area: Rect, t: &Theme, m: &ScreenMenu) {
    let danger = is_danger;
    let keys: Vec<String> = menu_keys(app, &m.items)
        .into_iter()
        .zip(&m.items)
        .map(|(k, (_, act))| match k {
            Some(MenuKey::Bound(k)) => super::screen::short_key(&k),
            _ => sidebar_hint(act).map(str::to_string).unwrap_or_default(),
        })
        .collect();
    // The destructive items sit last, after a line.
    let first_danger = m.items.iter().position(|(_, a)| danger(a)).filter(|i| *i > 0);
    let rule = first_danger.is_some();
    let key_w = keys.iter().map(|k| k.width() as u16).max().unwrap_or(0);
    let w = m
        .items
        .iter()
        .map(|(l, _)| l.width() as u16)
        .max()
        .unwrap_or(10)
        .clamp(14, 44)
        + key_w
        + 6;
    let h = m.items.len() as u16 + 2 + u16::from(rule);
    let x = m.at.0.min(area.right().saturating_sub(w + 1)).max(area.x);
    let y = if m.at.1 + h < area.bottom() {
        m.at.1 + 1
    } else {
        m.at.1.saturating_sub(h)
    }
    .max(area.y);
    let r = Rect { x, y, width: w, height: h };
    // Clicking anywhere else closes it.
    hit(app, area, ScreenHit::Close);
    let ground = t.sidebar_bg;
    let mut card = super::screen::Card::new(t, "").lit(t.accent);
    card.bg = ground;
    let inside = super::screen::card(app, f.buffer_mut(), r, &card, t);
    super::design::fill(f.buffer_mut(), inside, ground);
    hit(app, r, ScreenHit::Noop);
    let buf = f.buffer_mut();
    let mut yy = r.y + 1;
    for (i, ((label, act), key)) in m.items.iter().zip(&keys).enumerate() {
        if first_danger == Some(i) {
            let line = "─".repeat(usize::from(w).saturating_sub(2));
            put(buf, r.x + 1, yy, &[seg(line, Style::default().fg(t.line).bg(ground))], r.right() - 1);
            yy += 1;
        }
        let row = Rect { x: r.x + 1, y: yy, width: w - 2, height: 1 };
        let bg = if i == m.sel { t.hov } else { ground };
        super::design::fill(buf, row, bg);
        let st = Style::default().bg(bg);
        let ink = match act {
            _ if danger(act) => t.err,
            // What a release chip offers is the accent, as the chip is.
            Act::Tool(crate::keys::Action::Update | crate::keys::Action::Restart) => t.accent,
            _ => t.text,
        };
        put(buf, row.x + 2, yy, &[seg(label.clone(), st.fg(ink))], row.right().saturating_sub(key_w + 2));
        if !key.is_empty() {
            let kx = row.right().saturating_sub(key.width() as u16 + 2);
            put(buf, kx, yy, &[seg(key.clone(), st.fg(t.accent).add_modifier(Modifier::BOLD))], row.right());
        }
        hit(app, row, ScreenHit::MenuPick(i));
        yy += 1;
    }
}
