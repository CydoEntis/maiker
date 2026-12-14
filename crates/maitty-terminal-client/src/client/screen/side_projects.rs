//! The sidebar grouped by project, the default: each project a heading (a fold arrow, its two letters in its colour,
//! its name) with its sessions under it in the order they were made, under a heading per machine once there are two.
//! Where a session goes and what is kept are `opened_projects.rs`; the order is `project_tree.rs`. A project heading's
//! menu, the Colour menu and the filter are here too. Docs: UI.md, "the sidebar".

use super::opened_projects::{
    LooseFolders, OpenedProject, Placed, ProjectGrouping, SessionsRunning, close_project, group_by_project, kept_projects,
    open_project, same_project, sessions_placed_in,
};
use super::project_tree::{
    MachineHead, ProjectSort, filter_choices, machine_key, machine_sections, project_name, sidebar_order,
};
use super::side::{FOLDED, MachineSection, OPEN, SideRow, THIS_COMPUTER, machine_fold_key, nest_helpers};
use super::status_mark::State;
use super::*;
use crate::client::menu::Act;

/// The two letters on a project's heading.
const BADGE_LETTERS: usize = 2;
/// The No project group's mark, where a project has its letters.
const LOOSE_BADGE: &str = "··";
/// What a menu puts before the choice in force, and before the others.
const TICK: &str = "\u{2713} ";
const UNTICKED: &str = "  ";
/// The Colour menu's two choices before the colours: the one made from the name, and none.
const AUTOMATIC: &str = "Automatic";
const NO_COLOUR: &str = "none";

/// A project heading as drawn this frame, which a click on it names by its index in `Screen::project_heads`.
#[derive(Debug, Clone, PartialEq)]
pub struct HeadRef {
    pub machine: MachineId,
    pub project: OpenedProject,
    pub name: String,
    /// Its fold key (`project_tree::project_fold_key`).
    pub key: String,
    /// The No project group: there is no project to close.
    pub loose: bool,
}

/// A project heading in a machine's section: its rows are `rows[at..at + len]` of that section.
#[derive(Debug, Clone)]
pub(in crate::client) struct ProjectHead {
    pub r: HeadRef,
    pub at: usize,
    pub len: usize,
    pub folded: bool,
    /// Its most urgent session's state; `None` with no session in it.
    pub state: Option<State>,
}

/// `name`'s badge: the first letters of its first two words (`api-server` is AS), or the first two letters of a
/// one-word name (`chameleon` is CH).
pub(super) fn badge_letters(name: &str) -> String {
    let words: Vec<Vec<char>> = name.split(['-', '_', ' ']).filter(|w| !w.is_empty()).map(|w| w.chars().collect()).collect();
    let letters: Vec<char> = if words.len() > 1 { words.iter().filter_map(|w| w.first().copied()).collect() } else { words.first().cloned().unwrap_or_default() };
    letters.into_iter().take(BADGE_LETTERS).collect::<String>().to_uppercase()
}

/// The key a project's colour is kept under: its name, so the same project on two machines is one colour.
pub(in crate::client) fn project_colour_key(name: &str) -> String {
    format!("project:{name}")
}

/// The key a machine's colour is kept under: its configured name, whatever its case.
pub(in crate::client) fn machine_colour_key(name: &str) -> String {
    format!("machine:{}", name.to_lowercase())
}

const HASH_SEED: u32 = 5381;
const HASH_SHIFT: u32 = 5;

/// The colour given out to `hashed` on its own, so a project is always the same colour (the desktop's hash).
fn automatic_colour(hashed: &str) -> &'static str {
    let hash = hashed.encode_utf16().fold(HASH_SEED, |h, c| (h << HASH_SHIFT).wrapping_add(h).wrapping_add(u32::from(c)));
    let at = (hash as i32).unsigned_abs() as usize % crate::theme::AUTOMATIC_COLOURS.len();
    crate::theme::AUTOMATIC_COLOURS[at]
}

impl App {
    /// The other machine's configured name, `None` for this computer.
    pub(super) fn machine_config_name(&self, machine: MachineId) -> Option<String> {
        (machine != MachineId::LOCAL).then(|| self.machine_name(machine).to_string())
    }

    fn machine_of_name(&self, name: Option<&str>) -> MachineId {
        name.and_then(|n| self.remotes.iter().find(|(_, r)| r.name.eq_ignore_ascii_case(n)).map(|(id, _)| *id))
            .unwrap_or(MachineId::LOCAL)
    }

    /// The machines the sidebar heads: this computer, then the others by name.
    pub(super) fn machine_heads(&self) -> Vec<MachineHead> {
        let mut others: Vec<MachineHead> = self
            .remotes
            .keys()
            .map(|id| MachineHead {
                id: *id,
                name: self.machine_config_name(*id),
                label: self.machine_label_of(*id),
                down: self.machine_down(*id),
            })
            .collect();
        others.sort_by_key(|h| h.label.to_lowercase());
        let here = MachineHead { id: MachineId::LOCAL, name: None, label: THIS_COMPUTER.into(), down: self.machine_down(MachineId::LOCAL) };
        std::iter::once(here).chain(others).collect()
    }

    /// Every listed session as the projects place it: where it works and, in git, its repository's main checkout.
    pub(super) fn placed_sessions(&self, model: &[Proj]) -> Vec<Placed> {
        model
            .iter()
            .flat_map(|p| p.sessions().map(move |s| (p, s)))
            .map(|(p, s)| {
                let cwd = s.native_term.and_then(|t| self.term_info(t)).map_or_else(|| p.path.clone(), |i| i.cwd.clone());
                Placed {
                    id: s.key,
                    machine: self.machine_config_name(p.machine),
                    cwd: cwd.display().to_string(),
                    repo_root: p.git.then(|| p.path.display().to_string()),
                    created: s.native_term.map_or(u64::MAX, |t| u64::from(t.term)),
                    ended: false,
                }
            })
            .collect()
    }

    /// Where sessions start with no project: this computer's start folder (Settings), else the home folder. Another
    /// machine's home is not known here, so a session there is in a project of its own.
    pub(super) fn loose_folders(&self) -> LooseFolders {
        let home = || directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf());
        let raw = self.cfg.ui.start_dir.trim();
        let local = match raw.strip_prefix('~') {
            _ if raw.is_empty() => home(),
            Some(rest) => home().map(|h| h.join(rest.trim_start_matches(['/', '\\']))),
            None => Some(PathBuf::from(raw)),
        };
        LooseFolders { local: local.map(|p| p.display().to_string()).unwrap_or_default(), homes: Vec::new() }
    }

    /// The name you gave a project, kept by its folder's key on its machine.
    pub(super) fn project_renamed(&self, project: &OpenedProject) -> Option<String> {
        let key = project_key(project.machine.as_deref().unwrap_or(""), Path::new(&project.folder));
        self.screen.saved.names.get(&key).cloned()
    }

    /// Every listed session under its project.
    pub(super) fn project_grouping(&self, model: &[Proj]) -> ProjectGrouping {
        group_by_project(&self.placed_sessions(model), &self.screen.opened, &self.loose_folders())
    }

    /// Keep the saved list in step with the sessions: a git project a session opened is kept, and a project being closed
    /// leaves once nothing listed is in it. Saved only when it changed.
    pub(super) fn settle_opened_projects(&mut self) {
        let model = self.screen_model();
        let placed = self.placed_sessions(&model);
        let grouping = group_by_project(&placed, &self.screen.opened, &self.loose_folders());
        let mut kept = kept_projects(&grouping, &self.screen.opened, &placed);
        let (gone, closing): (Vec<OpenedProject>, Vec<OpenedProject>) = std::mem::take(&mut self.screen.closing)
            .into_iter()
            .partition(|p| sessions_placed_in(p, &placed, &grouping.opened).is_empty());
        kept.retain(|p| !gone.iter().any(|g| same_project(g, p)));
        self.screen.closing = closing;
        if kept != self.screen.opened {
            self.screen.opened = kept;
            self.screen.save_opened();
        }
    }

    /// You opened a folder on a machine: it is listed from now on, sessions or none.
    pub(in crate::client) fn open_by_person(&mut self, machine: MachineId, folder: &Path) {
        let project = OpenedProject { machine: self.machine_config_name(machine), folder: folder.display().to_string() };
        let before = self.screen.opened.len();
        open_project(&mut self.screen.opened, project);
        if self.screen.opened.len() != before {
            self.screen.save_opened();
        }
    }

    /// The colour picked for `key` (`project_colour_key`, `machine_colour_key`): `Some(None)` for one kept plain, `None`
    /// for the automatic one.
    fn colour_choice(&self, key: &str) -> Option<Option<Color>> {
        let choice = self.screen.saved.colours.get(key)?;
        if choice == NO_COLOUR {
            return Some(None);
        }
        self.theme.identity(choice).map(Some)
    }

    /// A project's colour, the one on its heading: picked, or made from its name; `None` when it is kept plain.
    pub(super) fn project_colour(&self, name: &str) -> Option<Color> {
        self.colour_choice(&project_colour_key(name)).unwrap_or_else(|| self.theme.identity(automatic_colour(name)))
    }

    /// Another machine's colour; `None` when it is kept plain.
    pub(super) fn machine_colour(&self, name: &str) -> Option<Color> {
        self.colour_choice(&machine_colour_key(name))
            .unwrap_or_else(|| self.theme.identity(automatic_colour(&format!("machine:{name}"))))
    }

    /// The colour a pane's edge takes when panes are coloured: its project's, or its machine's (this computer's stay
    /// plain, so only what runs elsewhere stands out). `None` for a plain edge.
    pub(super) fn pane_colour(&self, term: ClientTerm) -> Option<Color> {
        match self.screen.saved.pane_colour.as_str() {
            "project" => {
                let model = self.screen_model();
                let key = self.session_key(term);
                let grouping = self.project_grouping(&model);
                let entry = grouping.machines.iter().flat_map(|m| &m.projects).find(|p| p.sessions.contains(&key))?;
                if entry.loose {
                    return None;
                }
                self.project_colour(&project_name(entry, |p| self.project_renamed(p)))
            }
            "machine" => self.machine_config_name(term.machine).and_then(|name| self.machine_colour(&name)),
            _ => None,
        }
    }

    /// The project a sidebar row is under.
    fn head_of_session(&self, key: ClientSession) -> Option<HeadRef> {
        let model = self.screen_model();
        let grouping = self.project_grouping(&model);
        let entry = grouping.machines.iter().flat_map(|m| &m.projects).find(|p| p.sessions.contains(&key))?;
        Some(self.head_ref(entry))
    }

    fn head_ref(&self, entry: &super::opened_projects::ProjectSessions) -> HeadRef {
        HeadRef {
            machine: self.machine_of_name(entry.project.machine.as_deref()),
            project: entry.project.clone(),
            name: project_name(entry, |p| self.project_renamed(p)),
            key: super::project_tree::project_fold_key(&entry.project),
            loose: entry.loose,
        }
    }

    /// Every listed project, in the sidebar's order.
    fn listed_heads(&self) -> Vec<HeadRef> {
        let model = self.screen_model();
        let grouping = self.project_grouping(&model);
        let renamed = |p: &OpenedProject| self.project_renamed(p);
        let sort = ProjectSort::of(&self.screen.saved.project_sort);
        sidebar_order(&self.machine_heads(), &grouping.machines, &Default::default(), sort, &grouping.opened, &renamed)
            .into_iter()
            .filter_map(|g| grouping.machines.iter().flat_map(|m| &m.projects).find(|p| p.project == g.project && p.loose == g.loose))
            .map(|entry| self.head_ref(entry))
            .collect()
    }

    /// `p` on a sidebar row: the menu of the project it is under.
    pub(in crate::client) fn cursor_project_menu(&mut self) {
        let Some(head) = self.screen.cursor.and_then(|key| self.head_of_session(key)) else {
            return;
        };
        let at = self.screen.cursor.and_then(|c| self.session_term(c)).and_then(|t| self.screen.row_y.get(&t).copied());
        let side = self.screen.side_rect;
        self.menu_for_project(head, (side.x + 2, at.map_or(side.y + 3, |y| y + 1)));
    }

    /// A project heading's menu: what starts there, its path, its colour, and closing it.
    pub(in crate::client) fn menu_for_project(&mut self, head: HeadRef, at: (u16, u16)) {
        let folder = PathBuf::from(&head.project.folder);
        let model = self.screen_model();
        let pi = model.iter().position(|p| p.machine == head.machine && p.key == project_key(self.machine_name(head.machine), &folder));
        let mut items = vec![("New terminal".to_string(), Act::ProjectShell(head.machine, folder.clone()))];
        if !head.loose {
            let git = pi.map_or_else(|| self.project_is_git(&head), |pi| model[pi].git);
            if git {
                items.push(("New worktree".to_string(), Act::ProjectWorktree(head.machine, folder.clone())));
                if let Some(pi) = pi {
                    items.push(("Open worktree…".to_string(), Act::OpenWorktree(pi)));
                }
            }
        }
        items.push(("Copy path".to_string(), Act::CopyProjectPath(head.project.folder.clone())));
        if !head.loose {
            items.push(("Rename project…".to_string(), Act::RenameProject(project_key(self.machine_name(head.machine), &folder), head.name.clone())));
            items.push(("Colour…".to_string(), Act::ColourMenu(project_colour_key(&head.name))));
            items.push(("Close project…".to_string(), Act::CloseOpened(head.machine, head.project.clone())));
        }
        let title = match head.project.machine.as_deref() {
            Some(_) => format!("{} · {}", head.name, self.machine_label_of(head.machine)),
            None => head.name.clone(),
        };
        self.menu(title, items, at);
    }

    /// Whether a project with no session listed is a git repository: it was kept because one was, and this computer's
    /// folder still has one.
    fn project_is_git(&self, head: &HeadRef) -> bool {
        head.machine != MachineId::LOCAL || crate::gitfs::head(Path::new(&head.project.folder)).is_some()
    }

    /// The Colour menu of a project or a machine (`key`): automatic, none, or one of the theme's colours, the one in force
    /// ticked.
    fn colour_menu(&mut self, key: String) {
        let now = self.screen.saved.colours.get(&key).cloned();
        let tick = |on: bool| if on { TICK } else { UNTICKED };
        let mut items = vec![
            (format!("{}{AUTOMATIC}", tick(now.is_none())), Act::Colour(key.clone(), None)),
            (format!("{}None", tick(now.as_deref() == Some(NO_COLOUR))), Act::Colour(key.clone(), Some(NO_COLOUR.into()))),
        ];
        for (id, label) in crate::theme::IDENTITY_COLOURS {
            items.push((format!("{}{label}", tick(now.as_deref() == Some(*id))), Act::Colour(key.clone(), Some((*id).to_string()))));
        }
        let at = match &self.mode {
            Mode::ScreenMenu(m) => m.at,
            _ => self.screen.group_at,
        };
        self.menu("Colour".into(), items, at);
    }

    /// The filter's projects or machines, each with how many sessions it has; picking one shows only it.
    fn filter_menu(&mut self, machines: bool) {
        let model = self.screen_model();
        let grouping = self.project_grouping(&model);
        let renamed = |p: &OpenedProject| self.project_renamed(p);
        let (projects, choices) = filter_choices(&self.machine_heads(), &grouping.machines, &renamed);
        let filter = &self.screen.side_filter;
        let tick = |on: bool| if on { TICK } else { UNTICKED };
        let mut items = Vec::new();
        if machines {
            items.push((format!("{}Every machine", tick(filter.machine.is_none())), Act::FilterMachine(None)));
            for c in choices {
                let down = if c.down { " · offline" } else { "" };
                let on = filter.machine.as_deref() == Some(c.key.as_str());
                items.push((format!("{}{} ({}){down}", tick(on), c.label, c.count), Act::FilterMachine(Some(c.key))));
            }
        } else {
            items.push((format!("{}Every project", tick(filter.project.is_none())), Act::FilterProject(None)));
            for c in projects {
                let on = filter.project.as_deref() == Some(c.name.as_str());
                items.push((format!("{}{} ({})", tick(on), c.name, c.count), Act::FilterProject(Some(c.name))));
            }
        }
        let at = self.screen.group_at;
        self.menu(if machines { "Show machine" } else { "Show project" }.into(), items, at);
    }

    /// Every listed project, each opening its menu: how a project with no session is reached from the keys.
    fn projects_menu(&mut self) {
        let items = self.listed_heads().into_iter().map(|h| (h.name.clone(), Act::ProjectMenu(Box::new(h)))).collect();
        let at = self.screen.group_at;
        self.menu("Projects".into(), items, at);
    }

    /// Every machine, each opening its menu (with its Colour).
    fn machines_menu(&mut self) {
        let items = self.machine_heads().into_iter().map(|h| (h.label, Act::MachineMenu(h.id))).collect();
        let at = self.screen.group_at;
        self.menu("Machines".into(), items, at);
    }

    /// The `≡` menu's rows for grouping by project: the sort, the filter, the projects and the pane colours.
    pub(in crate::client) fn project_group_items(&self) -> Vec<(String, Act)> {
        let sort = ProjectSort::of(&self.screen.saved.project_sort);
        let tick = |on: bool| if on { TICK } else { UNTICKED };
        let mut items: Vec<(String, Act)> = [
            (ProjectSort::Recent, "Opened last first"),
            (ProjectSort::Name, "A\u{2013}Z"),
            (ProjectSort::Machine, "By machine"),
        ]
        .into_iter()
        .map(|(s, label)| (format!("{}{label}", tick(sort == s)), Act::ProjectSort(s.saved())))
        .collect();
        items.push((format!("{UNTICKED}Show project\u{2026}"), Act::FilterMenu(false)));
        if self.remotes.is_empty() {
            // One machine: nothing to choose between.
        } else {
            items.push((format!("{UNTICKED}Show machine\u{2026}"), Act::FilterMenu(true)));
        }
        if self.screen.side_filter.is_on() {
            items.push((format!("{UNTICKED}Show everything"), Act::FilterProject(None)));
        }
        items.push((format!("{UNTICKED}Projects\u{2026}"), Act::ProjectsMenu));
        if !self.remotes.is_empty() {
            items.push((format!("{UNTICKED}Machines\u{2026}"), Act::MachinesMenu));
        }
        items
    }

    /// The `≡` menu's rows that colour panes.
    pub(in crate::client) fn pane_colour_items(&self) -> Vec<(String, Act)> {
        let now = self.screen.saved.pane_colour.as_str();
        let tick = |on: bool| if on { TICK } else { UNTICKED };
        [("", "Plain panes"), ("project", "Colour panes by project"), ("machine", "Colour panes by machine")]
            .into_iter()
            .map(|(by, label)| (format!("{}{label}", tick(now == by)), Act::PaneColour(by)))
            .collect()
    }

    /// The project heading at `n` of this frame, clicked: fold it or open it again.
    pub(in crate::client) fn fold_project(&mut self, n: usize) {
        let Some(key) = self.screen.project_heads.get(n).map(|h| h.key.clone()) else {
            return;
        };
        let closed = &mut self.screen.saved.closed;
        match closed.iter().position(|k| *k == key) {
            Some(at) => {
                closed.remove(at);
            }
            None => closed.push(key),
        }
        self.screen.save();
        self.dirty = true;
    }

    /// The sessions placed in `project`, every listed one.
    fn project_sessions(&self, project: &OpenedProject) -> Vec<ClientSession> {
        let model = self.screen_model();
        let placed = self.placed_sessions(&model);
        let grouping = group_by_project(&placed, &self.screen.opened, &self.loose_folders());
        sessions_placed_in(project, &placed, &grouping.opened).into_iter().map(|s| s.id).collect()
    }

    /// Close project's question: what stops with it.
    pub(in crate::client) fn close_project_confirm(&self, a: &Act, project: &OpenedProject) -> crate::client::menu::Confirm {
        let n = self.project_sessions(project).len();
        let name = self.screen.opened.iter().find(|p| same_project(p, project)).map_or_else(
            || super::project_tree::base_name(&project.folder),
            |p| self.project_renamed(p).unwrap_or_else(|| super::project_tree::base_name(&p.folder)),
        );
        crate::client::menu::Confirm {
            title: "Close project".into(),
            sub: String::new(),
            what: name,
            detail: format!("{n} session{}", if n == 1 { "" } else { "s" }),
            note: if n == 0 {
                "It leaves the sidebar; the folder stays where it is.".into()
            } else {
                "Its sessions stop and it leaves the sidebar; the folder stays where it is.".into()
            },
            list: Vec::new(),
            yes: "Close".into(),
            key: '\n',
            danger: true,
            act: a.clone(),
        }
    }

    /// What the project acts of a menu do.
    pub(in crate::client) fn project_act(&mut self, a: Act) {
        match a {
            Act::ProjectMenu(head) => {
                let at = self.screen.group_at;
                self.menu_for_project(*head, at);
            }
            Act::MachineMenu(machine) => {
                let at = self.screen.group_at;
                self.menu_for_machine(machine, at);
            }
            Act::ProjectShell(machine, folder) => {
                if self.machine_down(machine) {
                    self.notify("that machine is offline; a shell can't start there".into(), true);
                    return;
                }
                self.leave_shortcut_mode();
                let name = folder_name(&folder);
                self.screen_start_pane_on(machine, folder, None, false);
                self.notify(format!("New shell · {name}"), false);
            }
            Act::ProjectWorktree(machine, folder) => self.project_worktree(machine, folder),
            Act::CopyProjectPath(folder) => {
                super::super::copy::to_clipboard(&folder);
                self.notify(format!("Copied {folder}"), false);
            }
            Act::CloseOpened(machine, project) => self.close_opened(machine, project),
            Act::ColourMenu(key) => self.colour_menu(key),
            Act::Colour(key, choice) => {
                match choice {
                    Some(choice) => self.screen.saved.colours.insert(key, choice),
                    None => self.screen.saved.colours.remove(&key),
                };
                self.screen.save();
                self.dirty = true;
            }
            Act::PaneColour(by) => {
                self.screen.saved.pane_colour = by.to_string();
                self.screen.save();
                self.dirty = true;
            }
            Act::ProjectSort(sort) => {
                self.screen.saved.project_sort = sort.to_string();
                self.screen.save();
                self.screen.side_scroll = 0;
                self.screen.follow = true;
            }
            Act::FilterMenu(machines) => self.filter_menu(machines),
            Act::FilterProject(name) => {
                // Show everything clears both.
                if name.is_none() {
                    self.screen.side_filter.machine = None;
                }
                self.screen.side_filter.project = name;
                self.screen.side_scroll = 0;
                self.screen_fresh();
            }
            Act::FilterMachine(key) => {
                self.screen.side_filter.machine = key;
                self.screen.side_scroll = 0;
                self.screen_fresh();
            }
            Act::ProjectsMenu => self.projects_menu(),
            Act::MachinesMenu => self.machines_menu(),
            _ => {}
        }
    }

    /// New worktree from a project's menu: off a listed session's project as + New does, or with none listed, on a new
    /// branch of this computer's repository.
    fn project_worktree(&mut self, machine: MachineId, folder: PathBuf) {
        let model = self.screen_model();
        let key = project_key(self.machine_name(machine), &folder);
        if let Some(pi) = model.iter().position(|p| p.machine == machine && p.key == key) {
            self.menu_do(Act::NewWorktree(pi));
            return;
        }
        let proj = Proj {
            machine,
            key,
            name: folder_name(&folder),
            path: folder,
            color: self.theme.accent,
            wts: Vec::new(),
            git: true,
            branches: Vec::new(),
        };
        self.screen_new_worktree(&proj, None, false, None);
    }

    /// Close project, once asked: with nothing running in it, it leaves the sidebar now; otherwise its sessions stop and
    /// it leaves once none of them is listed (a listed session would open it again).
    fn close_opened(&mut self, machine: MachineId, project: OpenedProject) {
        let model = self.screen_model();
        let placed = self.placed_sessions(&model);
        let running = match close_project(&self.screen.opened, &project, &placed) {
            Ok(rest) => {
                self.screen.opened = rest;
                self.screen.save_opened();
                Vec::new()
            }
            Err(SessionsRunning(running)) => running,
        };
        for key in &running {
            match (self.session_term(*key), key.key) {
                (Some(term), SessionKey::Conversation(id)) => {
                    self.cmd_on(machine, Command::ClosePane { term: term.term });
                    self.cmd_on(machine, Command::ConversationArchive { id, archived: true });
                }
                (Some(term), SessionKey::Pane(_)) => self.cmd_on(machine, Command::ClosePane { term: term.term }),
                (None, SessionKey::Conversation(id)) => self.cmd_on(machine, Command::ConversationArchive { id, archived: true }),
                (None, SessionKey::Pane(_)) => {}
            }
        }
        if !running.is_empty() {
            self.screen.closing.push(project);
        }
        self.screen.side_filter = Default::default();
        self.dirty = true;
    }
}

/// What the header says the sidebar shows when it is narrowed: a project's name, or a machine's.
pub(super) fn filter_word(app: &App) -> Option<String> {
    let filter = &app.screen.side_filter;
    if let Some(project) = &filter.project {
        return Some(project.clone());
    }
    let key = filter.machine.as_ref()?;
    app.machine_heads().into_iter().find(|h| machine_key(h.name.as_deref()) == *key).map(|h| h.label)
}

/// The sidebar grouped by project: each machine's section (one with no heading when there is one machine) holds its
/// projects in the sort's order, each project its sessions in the order they were made with their helpers under them.
/// A text filter shows only the projects with a match, whatever is folded.
pub(super) fn by_project(app: &App, model: &[Proj], rows: Vec<SideRow>, query: &str) -> Vec<MachineSection> {
    let listed: HashSet<ClientSession> = rows.iter().map(|r| r.key).collect();
    let placed: Vec<Placed> = app.placed_sessions(model).into_iter().filter(|p| listed.contains(&p.id)).collect();
    let grouping = group_by_project(&placed, &app.screen.opened, &app.loose_folders());
    let heads = app.machine_heads();
    let renamed = |p: &OpenedProject| app.project_renamed(p);
    let sort = ProjectSort::of(&app.screen.saved.project_sort);
    let order = sidebar_order(&heads, &grouping.machines, &app.screen.side_filter, sort, &grouping.opened, &renamed);
    let searching = !query.is_empty();
    let none = HashSet::new();
    let helpers_folded = if searching { &none } else { &app.screen.helpers_folded };
    let closed = &app.screen.saved.closed;
    let mut by_key: HashMap<ClientSession, SideRow> = rows.into_iter().filter(|r| r.matches(query)).map(|r| (r.key, r)).collect();
    let sections: Vec<(Option<usize>, Vec<usize>)> = match machine_sections(&heads, &order) {
        None => vec![(None, (0..order.len()).collect())],
        Some(sections) => sections.into_iter().map(|s| (Some(s.head), s.projects)).collect(),
    };
    let mut out = Vec::new();
    for (head, projects) in sections {
        let label = head.map_or_else(String::new, |h| heads[h].label.clone());
        let id = head.map_or(MachineId::LOCAL, |h| heads[h].id);
        let folded = !searching && head.is_some() && closed.contains(&machine_fold_key(&label));
        let mut section = MachineSection {
            id,
            status_group: false,
            down: app.machine_down(id),
            fix: head.and_then(|_| app.machine_fix(id)),
            label,
            folded,
            rows: Vec::new(),
            projects: Vec::new(),
            headless: head.is_none(),
        };
        for pi in projects {
            let group = &order[pi];
            let rows: Vec<SideRow> = group.sessions.iter().filter_map(|key| by_key.remove(key)).collect();
            if searching && rows.is_empty() {
                continue;
            }
            let mut nodes = nest_helpers(rows, helpers_folded);
            nodes.sort_by_key(|n| (n.lead.order, n.lead.key));
            let mut rows: Vec<SideRow> = nodes.into_iter().flat_map(|n| n.into_rows()).collect();
            // The heading names the project, so a row on a branch says only the branch.
            for r in &mut rows {
                if !r.branch.is_empty() {
                    r.project.clear();
                }
                r.place_machine = head.is_none();
            }
            let state = rows.iter().min_by_key(|r| r.group()).map(|r| r.state);
            let state = if rows.iter().any(|r| r.state == State::Needs) { Some(State::Needs) } else { state };
            let project_folded = !searching && closed.contains(&group.key);
            let helpers_shut: HashSet<ClientSession> = rows.iter().filter(|r| r.helper_line.is_some_and(|l| l.folded)).map(|r| r.key).collect();
            for r in &mut rows {
                r.hidden = section.folded || project_folded || r.lead.is_some_and(|lead| helpers_shut.contains(&lead));
            }
            let entry = grouping
                .machines
                .iter()
                .flat_map(|m| &m.projects)
                .find(|p| p.project == group.project && p.loose == group.loose);
            let r = match entry {
                Some(entry) => app.head_ref(entry),
                None => continue,
            };
            section.projects.push(ProjectHead { r, at: section.rows.len(), len: rows.len(), folded: project_folded, state });
            section.rows.extend(rows);
        }
        if section.headless && section.projects.is_empty() || searching && section.rows.is_empty() {
            continue;
        }
        out.push(section);
    }
    out
}

/// A project heading: a fold arrow, its two letters in its colour, its name, and at the right while folded its most
/// urgent mark and how many sessions are in it, then a `+` that starts a shell there. A project with no session is drawn
/// faint. A click folds it, a right-click (or `p` on a row) opens its menu.
pub(super) fn draw_project_head(app: &mut App, buf: &mut Buffer, r: Rect, y: u16, head: &ProjectHead, t: &Theme) {
    let base = Style::default().bg(t.bg);
    let end = r.right().saturating_sub(2);
    let empty = head.len == 0;
    let colour = if head.r.loose { None } else { app.project_colour(&head.r.name) };
    let badge = if head.r.loose { LOOSE_BADGE.to_string() } else { format!("{:<2}", badge_letters(&head.r.name)) };
    let name_style = if empty { base.fg(t.faint()) } else if head.state.is_some_and(|s| s != State::Idle && s != State::Unknown) {
        base.fg(t.strong).add_modifier(Modifier::BOLD)
    } else {
        base.fg(t.text).add_modifier(Modifier::BOLD)
    };
    let caret = if head.folded { FOLDED } else { OPEN };
    let segs = vec![
        seg(format!("{caret} "), base.fg(if empty { t.faint() } else { t.accent })),
        seg(badge, base.fg(colour.unwrap_or(t.muted)).add_modifier(Modifier::BOLD)),
        seg(" ", base),
        seg(head.r.name.clone(), name_style),
    ];
    app.screen.project_heads.push(head.r.clone());
    let n = app.screen.project_heads.len() - 1;
    // The `+` at the right, then (folded) the state and count before it.
    let plus = "+";
    let plus_x = end.saturating_sub(1);
    let mut right = plus_x.saturating_sub(1);
    if head.folded && !empty {
        let mut tail = Vec::new();
        if let Some(state) = head.state.filter(|s| !matches!(s, State::Idle | State::Unknown)) {
            let mark = app.state_mark(state, t);
            tail.push(seg(mark.glyph, base.fg(mark.color).add_modifier(Modifier::BOLD)));
            tail.push(seg(" ", base));
        }
        tail.push(seg(head.len.to_string(), base.fg(t.muted)));
        let w = segs_width(&tail);
        right = right.saturating_sub(w + 1);
        put(buf, right + 1, y, &tail, plus_x);
    }
    put(buf, r.x + 2, y, &segs, right);
    hit(app, Rect { x: r.x + 1, y, width: right.saturating_sub(r.x + 1), height: 1 }, ScreenHit::ProjectHead(n));
    if !app.machine_down(head.r.machine) {
        put(buf, plus_x, y, &[seg(plus, base.fg(t.muted))], plus_x + 1);
        hit(app, Rect { x: plus_x.saturating_sub(1), y, width: 3, height: 1 }, ScreenHit::ProjectPlus(n));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_badge_takes_its_letters_from_the_words_of_the_name_or_from_its_start() {
        assert_eq!(badge_letters("chameleon"), "CH");
        assert_eq!(badge_letters("api-server"), "AS");
        assert_eq!(badge_letters("my_big project"), "MB");
        assert_eq!(badge_letters("x"), "X");
        assert_eq!(badge_letters(""), "");
    }

    #[test]
    fn a_name_is_always_given_the_same_colour_and_only_one_given_out_on_its_own() {
        assert_eq!(automatic_colour("shop"), automatic_colour("shop"));
        for name in ["shop", "api", "docs", "a-very-long-project-name", "машина"] {
            assert!(crate::theme::AUTOMATIC_COLOURS.contains(&automatic_colour(name)), "{name}");
        }
        assert_eq!(machine_colour_key("DevBox"), machine_colour_key("devbox"));
    }
}
