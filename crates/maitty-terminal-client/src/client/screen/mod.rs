//! The app's layout: projects (git repos) in the sidebar, each
//! project's worktrees with the sessions running in them, and the focused session full size
//! (optionally split with a second). Most tools are centred overlays over a dimmed
//! screen: jump, new pane, talk and keys. Settings is a full window; review uses a right-hand sheet
//! beside the panes.
//!
//! Sidebar rows identify panes or durable conversations; terminal topology stays pane-owned.
//! Projects and worktrees come from daemon metadata, so a shell that changes its repository
//! moves to that project by itself.

use super::design::{
    BtnKind, SRow, Seg, SettingsView, button, cap_hints, cap_hints_fit, cap_hints_gap, fill, glyph,
    key_text, keycaps, path_key, put, question, seg, segs_width, tilde,
};
use super::render::{blend, render_screen, truncate};
use super::{App, Hit, Mode};
use crate::brand::APP_COMMAND;
use crate::client::ids::{ClientSession, ClientTerm, MachineId, MachineSnap};
use crate::keys::Action;
use crate::protocol::{
    CheckInfo, SecretText, SessionKey, Status, TermId, TermInfo,
};
use crate::theme::Theme;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;
use unicode_width::UnicodeWidthStr;

use super::design::SettingsView as SView;
use crate::keys::KeySpec;
use crate::protocol::Command;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

// ---- state ---------------------------------------------------------------------------------

/// What the user chose that the daemon doesn't track: the colour order, folded rows.
/// Saved to `<app>-ui.json` in the data folder.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Saved {
    /// Project keys in the order they were first seen; a project's colour is its index.
    pub order: Vec<String>,
    /// Paths a session was last started in from the New Session popup, newest first, as typed.
    pub recent_paths: Vec<String>,
    /// Claude Code's status hooks were offered once; the answer is not asked for again.
    pub hooks_offered: bool,
    /// Folded sidebar rows: `m:<machine>` and `c:<machine>/<fleet>`.
    pub closed: Vec<String>,
    /// Sessions in the order you dragged them to (within a group; what needs you still
    /// comes first).
    #[serde(deserialize_with = "read_session_order")]
    pub session_order: Vec<SessionKey>,
    /// Sessions you dragged into another group: the session, that group's folder, and
    /// whether it's a git repo. Kept while the session lives.
    #[serde(deserialize_with = "read_placed")]
    pub placed: Vec<(SessionKey, PathBuf, bool)>,
    /// Projects whose BRANCHES list is unfolded.
    pub open_branches: Vec<String>,
    /// Sidebar width you dragged it to, and the split's share for the left (or top) half.
    pub side_w: Option<u16>,
    /// The sidebar groups sessions by machine instead of by status. Read for a file written before `side_group`.
    pub group_machine: bool,
    /// How the sidebar groups sessions: `project`, `status` or `machine`; `""` is by project, or by machine in a file
    /// from before projects whose `group_machine` is set (`Saved::grouping`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub side_group: String,
    /// How a group's sessions are ordered: `""` newest change first, `oldest`, or `az`.
    pub side_sort: String,
    /// How the projects are ordered, grouped by project: `""` opened last first, `name`, or `machine`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub project_sort: String,
    /// Colours picked for projects (`project:<name>`) and machines (`machine:<name in lower case>`): a name of
    /// `theme::IDENTITY_COLOURS`, or `none` for one kept plain. Absent is automatic.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub colours: std::collections::BTreeMap<String, String>,
    /// What colours a pane's edge: `""` nothing, `project` or `machine`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pane_colour: String,
    pub split: Option<f32>,
    /// A task typed into + New and not started yet.
    pub draft: String,
    /// The agent last started from the app (what `sessions.agent = last used` starts).
    pub last_agent: String,
    /// Projects you renamed: key -> name.
    pub names: HashMap<String, String>,
    /// Files marked reviewed in Changes: folder key -> file -> what it was like then.
    pub reviewed: HashMap<String, HashMap<String, u64>>,
    /// Changes draws a file's diff old beside new (where the panel is wide enough), not unified.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub changes_split: bool,
    /// Commands run from the key overlay, latest first (config spelling), for its RECENT.
    pub recent: Vec<String>,
    /// The side sheet's width per kind of view (`SheetKind::key`), as you sized it.
    pub sheet_w: HashMap<String, u16>,
    /// `session_order` and `placed` of every other machine, by its configured name. The top-level
    /// ones are this machine's, so a file from before machines reads as it always did. A machine
    /// that is no longer configured keeps its entry.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub machines: std::collections::BTreeMap<String, MachineSaved>,
    /// The folder a clone last went in, by machine name ("" for this computer).
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub clone_into: HashMap<String, String>,
    /// The errors this window showed, newest first (Settings › Problems).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<crate::client::problems::Problem>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct MachineSaved {
    pub session_order: Vec<SessionKey>,
    pub placed: Vec<(SessionKey, PathBuf, bool)>,
}

/// How the sidebar groups sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Grouping {
    Project,
    Status,
    Machine,
}

impl Grouping {
    pub fn saved(self) -> &'static str {
        match self {
            Grouping::Project => "project",
            Grouping::Status => "status",
            Grouping::Machine => "machine",
        }
    }
}

impl Saved {
    pub fn grouping(&self) -> Grouping {
        match self.side_group.as_str() {
            "status" => Grouping::Status,
            "machine" => Grouping::Machine,
            "project" => Grouping::Project,
            _ if self.group_machine => Grouping::Machine,
            _ => Grouping::Project,
        }
    }

    pub fn set_grouping(&mut self, grouping: Grouping) {
        self.side_group = grouping.saved().to_string();
        self.group_machine = grouping == Grouping::Machine;
    }

    pub fn session_order_of(&self, machine: &str) -> &[SessionKey] {
        if machine.is_empty() {
            return &self.session_order;
        }
        self.machines.get(machine).map_or(&[], |m| &m.session_order)
    }

    pub fn session_order_mut(&mut self, machine: &str) -> &mut Vec<SessionKey> {
        if machine.is_empty() {
            return &mut self.session_order;
        }
        &mut self
            .machines
            .entry(machine.to_string())
            .or_default()
            .session_order
    }

    pub fn placed_of(&self, machine: &str) -> &[(SessionKey, PathBuf, bool)] {
        if machine.is_empty() {
            return &self.placed;
        }
        self.machines.get(machine).map_or(&[], |m| &m.placed)
    }

    pub fn placed_mut(&mut self, machine: &str) -> &mut Vec<(SessionKey, PathBuf, bool)> {
        if machine.is_empty() {
            return &mut self.placed;
        }
        &mut self.machines.entry(machine.to_string()).or_default().placed
    }
}

/// A project's key in the saved lists (order, folds, names): its folder on this machine, and
/// the machine's name in front of it on any other, since two machines can have the same folder.
pub(super) fn project_key(machine: &str, path: &Path) -> String {
    if machine.is_empty() {
        path_key(path)
    } else {
        format!("{machine}\u{1f}{}", path_key(path))
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedSessionKey {
    Legacy(TermId),
    Key(SessionKey),
}
impl SavedSessionKey {
    fn key(self) -> SessionKey {
        match self {
            Self::Legacy(id) => SessionKey::Pane(id),
            Self::Key(key) => key,
        }
    }
}
fn read_session_order<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<SessionKey>, D::Error> {
    Vec::<SavedSessionKey>::deserialize(d)
        .map(|keys| keys.into_iter().map(SavedSessionKey::key).collect())
}
fn read_placed<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<(SessionKey, PathBuf, bool)>, D::Error> {
    Vec::<(SavedSessionKey, PathBuf, bool)>::deserialize(d).map(|rows| {
        rows.into_iter()
            .map(|(key, path, git)| (key.key(), path, git))
            .collect()
    })
}

#[derive(Debug, Default)]
pub(super) struct Screen {
    /// A question asked from the sidebar: where its cursor goes after (the row below the
    /// one being closed), so the keys stay in the sidebar.
    pub side_return: Option<SideItem>,
    /// A question asked from Settings: the page to go back to once it is answered.
    pub settings_return: Option<Box<SView>>,
    pub saved: Saved,
    /// The project of what you're on (the default for + New).
    pub proj: Option<String>,
    /// Two sessions side by side: (left, right). One of them is the focused one.
    /// Tabs: each shows one session or any number side by side.
    pub tabs: Vec<ScreenTab>,
    /// Panes whose program gets right-clicks (no the app menu there; Shift+right-click for it).
    pub right_clicks: HashSet<ClientTerm>,
    /// Which way the next "split" goes.
    pub split_dir: Option<crate::layout::Dir>,
    /// Where the bottom bar's "where you are" starts (lined up with the panes).
    pub crumb_x: u16,
    /// Where the file preview was drawn (wheel scrolls it; paging uses its height).
    pub preview_rect: Rect,
    pub tab: usize,
    /// The tab whose focused pane fills it (`⤢`).
    pub zoom: Option<usize>,
    /// Where the toast is drawn this frame (empty: none). It sits over the panes, so a click
    /// there is the toast's, never the program's under it.
    pub toast_rect: Rect,
    /// Where the toast of `toasts` is drawn this frame (empty: none); a click there is the toast's.
    pub toast_box: Rect,
    /// A session picked from the sidebar, the go-to list or a sheet: it shows its own tab, not
    /// the one you were last on in it. Taken by the next focus change.
    pub show_own: Option<ClientTerm>,
    /// Counts frames, for `ScreenTab::used`.
    pub tick: u64,
    /// Where the sessions were drawn last frame, and the splits between them.
    pub leaf_rects: Vec<(ClientTerm, Rect)>,
    pub dividers: Vec<(Rect, bool, Vec<bool>)>,
    /// Sidebar cursor (keyboard browsing; bare keys work while it's set).
    pub cursor: Option<ClientSession>,
    /// The parent pane of each subagent row drawn this frame, for their clicks
    /// (`ScreenHit::Subagent`).
    pub sub_rows: Vec<ClientTerm>,
    /// The id and name of each subagent row drawn this frame, beside `sub_rows`.
    pub sub_ids: Vec<(String, String)>,
    /// The sessions whose finished subagents are listed instead of folded into a count.
    pub subs_opened: HashSet<ClientSession>,
    /// The detail card shows beside the sidebar row the cursor is on (`d`).
    pub detail_card: bool,
    /// The sessions whose helpers are folded away under them in the sidebar.
    pub helpers_folded: HashSet<ClientSession>,
    /// The tag of the last Bring in sessions ask, so a late answer to an earlier one is not taken for it.
    pub import_tag: u64,
    /// The session of each "N done" line drawn this frame (`ScreenHit::SubagentsDone`).
    pub done_rows: Vec<ClientSession>,
    /// The session you were last on in each fleet: what picking the fleet opens.
    pub fleet_active: HashMap<fleets::FleetId, ClientTerm>,
    /// What the sidebar cursor walks over, top to bottom.
    pub side_items: Vec<SideItem>,
    /// The fold keys of the headings drawn this frame (`ScreenHit::Fold`).
    pub fold_keys: Vec<String>,
    /// The sessions the panes of this view show, for the sidebar's markers.
    pub in_view: Vec<ClientSession>,
    /// Projects opened this run that haven't been looked at (NEW chip).
    pub fresh: HashSet<String>,
    /// A session about to open beside this one: pair them when it appears.
    pub pending_split: Option<(ClientTerm, Instant)>,
    /// The sessions there were when that split began: a new one the daemon lists before the client has placed it beside the
    /// other is kept off the sidebar until it is, so its row neither shows nor moves.
    pub split_known: HashSet<ClientTerm>,
    /// The focus last time the state came in.
    pub last_focus: Option<ClientTerm>,
    /// Modal frames drawn this frame, flattened onto the workspace ground afterward.
    pub modal_rects: Vec<Rect>,
    /// What was done about each stopped chat's box (`stopped.rs`), and the chat whose restart waits on the daemon's closed sessions.
    pub stopped_ui: HashMap<ClientTerm, stopped::StoppedUi>,
    pub restart_asked: Option<ClientTerm>,
    /// Sidebar scroll, and whether to bring the focused row into view on the next draw.
    pub side_scroll: u16,
    pub follow: bool,
    pub side_rect: Rect,
    /// Where the sidebar's group-by menu opens: under its chip.
    pub group_at: (u16, u16),
    /// Where the top `+`'s menu opens.
    pub new_at: (u16, u16),
    /// The sidebar's filter: what is typed, and whether the keys are going into it.
    pub filter: String,
    pub filtering: bool,
    /// The sidebar drew the Update or Restart chip this frame.
    pub release_in_side: bool,
    /// Where the side sheet was drawn, and the widest it could be there (its edge's drag and
    /// `[` `]` keep within it).
    pub sheet_rect: Rect,
    pub sheet_widest: u16,
    /// The screen's width when it was drawn (Changes starts at half of it).
    pub sheet_screen_w: u16,
    /// Drawn this frame: sidebar sessions in order, project keys, worktree and branch rows.
    pub visible: Vec<ClientSession>,
    pub wt_keys: Vec<(String, PathBuf)>,
    /// The keys the mode bar's suggestions press, drawn this frame.
    pub bar_keys: Vec<crate::keys::KeySpec>,
    pub branch_keys: Vec<(PathBuf, String)>,
    /// The sidebar model, built once per event / frame (see `screen_fresh`).
    pub model_cache: std::cell::RefCell<Option<Vec<Proj>>>,
    /// The projects you or a session opened, in the order they were opened (`opened_projects`), as saved.
    pub opened: Vec<opened_projects::OpenedProject>,
    /// Projects being closed: each leaves `opened` once no listed session is in it.
    pub closing: Vec<opened_projects::OpenedProject>,
    /// The sidebar's project and machine filter, for this run only.
    pub side_filter: project_tree::SidebarFilter,
    /// The project headings drawn this frame, which their clicks name by index.
    pub project_heads: Vec<side_projects::HeadRef>,
    /// A recipe's worktree being made: (branch, the commands to start there, since).
    pub pending_recipe: Option<(String, Vec<String>, Instant)>,
    /// Files changed in more than one checkout, per repo folder, and when each repo was
    /// last looked at.
    pub overlaps: HashMap<PathBuf, Vec<crate::client::overlap::Overlap>>,
    /// Heads-ups you dismissed: (repo, file). One comes back once it clears and recurs.
    pub dismissed: HashSet<(PathBuf, String)>,
    /// A merge (or throw-away) asked inside an Inbox row: (session, merge?, under way?).
    pub inbox_confirm: Option<(ClientTerm, bool, bool)>,
    /// Where the Inbox was (query, row) when the override or approval open over it came from
    /// it: Esc goes back there.
    pub inbox_return: Option<(String, usize)>,
    /// The Worktrees view a repository's clean-up was opened from: closing the clean-up, or
    /// answering what it asked, goes back there.
    pub kept_return: Option<Box<KeptView>>,
    pub overlap_at: HashMap<PathBuf, Instant>,
    /// Each checkout's lines added and removed and not committed (`+N −N` on its rows), and
    /// when they were last counted.
    pub lines_changed: HashMap<PathBuf, (i64, i64)>,
    pub lines_at: HashMap<PathBuf, Instant>,
    /// Dragging the sidebar edge or the split divider.
    pub drag: Option<Drag>,
    /// The splash's selected button.
    pub splash_sel: usize,
    /// The wide splash: the away box holds the keys, its chosen session, and whether the last
    /// frame drew it (the keys differ).
    pub splash_away: bool,
    pub splash_away_sel: usize,
    pub splash_wide: bool,
    /// The scrollbar being dragged: (pane, track, lines of history).
    pub bar: Option<(ClientTerm, Rect, usize)>,
    /// Where each agent row was drawn in the sidebar (for the follow-up box beside it).
    pub row_y: std::collections::HashMap<ClientTerm, u16>,
    /// Quiet agents you marked seen in the Inbox, by when they went quiet: listed again only
    /// once they go quiet anew.
    pub quiet_seen: std::collections::HashMap<ClientTerm, u64>,
    /// Exits you cleared in the Inbox, by when the command ended: listed again only once
    /// another command fails.
    pub exit_seen: std::collections::HashMap<ClientTerm, u64>,
    /// A follow-up left unsent with Esc, kept per session until it is sent or cleared.
    pub drafts: std::collections::HashMap<ClientTerm, String>,
    /// What you changed on Settings › Check and have not saved.
    pub check_page: Option<check_settings::CheckDraft>,
    /// A failed check waiting for its output before its message opens (`m`).
    pub failure_ask: Option<failure_note::FailureAsk>,
    pub secret_typed: SecretText,
    /// Requests already shown automatically, so a declined request does not reopen.
    pub secret_offered: HashSet<(MachineId, u64)>,
    /// Ignore keys briefly after an automatic prompt opens, to protect in-flight typing.
    pub secret_guard: Option<Instant>,
}

/// A row the sidebar cursor can rest on.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum SideItem {
    Sess(ClientSession),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct ScreenTab {
    pub layout: crate::layout::Node,
    /// The one you were on in it.
    pub focus: ClientTerm,
    /// How its panes are laid out.
    /// The session (sidebar row) it's a tab of. A session's tabs share its row; the tab
    /// bar shows the tabs of the session you're on, once it has more than one.
    pub owner: ClientTerm,
    /// When it was last on screen (higher is later): a session's row brings that tab back.
    pub used: u64,
    /// What you called it; empty: named after what runs in it.
    pub name: String,
    /// What is typed into its focused pane goes to every pane of it.
    pub broadcast: bool,
}

impl ScreenTab {
    /// A tab showing only `term`, as a tab of `owner`'s session.
    pub fn single(term: ClientTerm, owner: ClientTerm) -> ScreenTab {
        ScreenTab {
            layout: crate::layout::Node::Leaf(term.term),
            focus: term,
            owner,
            used: 0,
            name: String::new(),
            broadcast: false,
        }
    }
    /// Its panes are the daemon's, so they are on `owner`'s machine.
    pub fn leaves(&self) -> Vec<ClientTerm> {
        let machine = self.owner.machine;
        self.layout
            .leaves()
            .into_iter()
            .map(|term| ClientTerm::on(machine, term))
            .collect()
    }

    pub fn contains(&self, term: ClientTerm) -> bool {
        term.machine == self.owner.machine && self.layout.contains(term.term)
    }
}

/// A tab being renamed in its pill.

#[derive(Debug, Clone, PartialEq)]
pub(super) struct TabName {
    pub tab: usize,
    pub name: String,
}

/// The second step of a leader key that opens one (`w` worktrees).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Worktrees,
}

/// The one key overlay: the key map, the search over every command, or All keys.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct KeyMap {
    pub view: KeyView,
    pub query: String,
    pub step: Option<Step>,
    /// The selected row (in a step, or while searching).
    pub sel: usize,
    /// How far All keys is scrolled, in rows.
    pub scroll: usize,
}

impl KeyMap {
    pub(super) fn new(view: KeyView, step: Option<Step>) -> KeyMap {
        KeyMap {
            view,
            query: String::new(),
            step,
            sel: 0,
            scroll: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Drag {
    Side,
    /// The side sheet's left edge.
    Sheet,
    /// A divider between sessions (index into `dividers`).
    Divider(usize),
    /// A pane's scrollbar.
    Scroll(ClientTerm),
    /// A pane pressed by its title: the pane it would swap with if let go now, and where the
    /// pointer is (its name follows it).
    Pane {
        from: ClientTerm,
        over: Option<ClientTerm>,
        at: Position,
    },
}

/// The sidebar's width limits.
pub(super) const SIDE_MIN: u16 = 24;
pub(super) const SIDE_MAX: u16 = 60;

fn saved_path() -> PathBuf {
    // Per server, like the saved session: a test server (<APP>_SOCKET) keeps its own.
    let name = match maitty_shared::brand::env_var("SOCKET") {
        Ok(l) if l != "default" => format!("{APP_COMMAND}-ui-{l}.json"),
        _ => concat!(env!("APP_COMMAND"), "-ui.json").into(),
    };
    crate::config::data_dir().join(name)
}

fn opened_path() -> PathBuf {
    let socket = maitty_shared::brand::env_var("SOCKET").ok();
    opened_projects::opened_path(&crate::config::data_dir(), socket.as_deref())
}

impl Screen {
    pub fn load() -> Screen {
        if cfg!(test) {
            return Screen::default();
        }
        let saved = crate::config::read_state(&saved_path());
        Screen {
            saved,
            opened: opened_projects::read_opened(&opened_path()),
            ..Default::default()
        }
    }

    /// Save the opened projects, and forget the sidebar's model so it is built with them.
    pub fn save_opened(&self) {
        *self.model_cache.borrow_mut() = None;
        if cfg!(test) {
            return;
        }
        if let Err(e) = opened_projects::write_opened(&opened_path(), &self.opened) {
            tracing::warn!("couldn't save {APP_COMMAND}'s projects: {e}");
        }
    }

    pub fn save(&self) {
        *self.model_cache.borrow_mut() = None;
        if cfg!(test) {
            return;
        }
        if let Ok(s) = serde_json::to_string_pretty(&self.saved)
            && let Err(e) = crate::config::write_atomic(&saved_path(), s)
        {
            tracing::warn!("couldn't save {APP_COMMAND}'s state: {e}");
        }
    }
}

/// The overlays of this layout.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Finder {
    pub q: String,
    pub sel: usize,
    /// The folder being listed and its subfolders: (name, is a git repo).
    pub dir: PathBuf,
    pub list: Vec<(String, bool)>,
    /// Whether `dir` itself is a git repo.
    pub here_repo: bool,
    /// The folder typed into, not listed yet: it is listed off the UI thread and arrives later.
    pub wanted: Option<PathBuf>,
    /// Picking a folder for this setting (Settings → Start folder) instead of opening one.
    pub for_setting: Option<&'static str>,
    /// The machine whose folders these are. Another machine's are listed by its daemon
    /// (`Query::ListFolders`) and spelled with `/` whatever this computer uses.
    pub machine: MachineId,
    /// The listing asked of another machine, and whether its answer is still to come.
    pub tag: u64,
    pub waiting: bool,
    /// Another machine's `dir` as its daemon spelled it (absolute, `~` taken out).
    pub abs: Option<String>,
    /// That machine has no such folder, or could not read it.
    pub missing: bool,
    /// Its machine's daemon makes a new folder here (`Query::CreateFolder`): this computer's
    /// always does; another machine's says so in its listing.
    pub can_create: bool,
    /// The folder asked to be made: the question's tag and its name, until the machine answers.
    pub making: Option<(u64, String)>,
    /// Why the last folder was not made, until the next key.
    pub make_failed: Option<String>,
    /// The branch each listed checkout is on, by name, and the shown folder's own.
    pub branches: HashMap<String, String>,
    pub here_branch: Option<String>,
    /// Another machine was asked whether the shown folder is a checkout (`Query::FolderGit`).
    pub git_tag: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct NewPaneHy {
    /// Project index (== count means "other folder…"), run index, row, open beside.
    pub p: usize,
    pub a: usize,
    /// 0 task, 1 run, 2 model, 3 project, 4 where, 5 open.
    pub row: u8,
    pub beside: bool,
    /// Where, once chosen: 0 a new worktree, 1 a new branch, 2 this branch, 3.. one of the
    /// project's worktrees. None: the default for what runs (agents get a worktree, shells
    /// this branch).
    pub place: Option<u8>,
    /// What to ask the agent to do (its first prompt); empty starts it waiting.
    pub task: String,
    /// The model (0: the agent's default).
    pub model: usize,
}

pub(super) const NP_ROWS: u8 = 6;

impl NewPaneHy {
    pub fn new(p: usize, beside: bool) -> NewPaneHy {
        NewPaneHy {
            p,
            a: 0,
            row: 0,
            beside,
            place: None,
            task: String::new(),
            model: 0,
        }
    }

    pub fn place_for(&self, agent: &str, per_agent: bool) -> u8 {
        self.place
            .unwrap_or(if agent != "shell" && per_agent { 0 } else { 2 })
    }
}

// ---- model ---------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct Session {
    pub key: ClientSession,
    pub native_term: Option<ClientTerm>,
    /// What the row says: your name for it, else its worktree, else repo/branch on a
    /// feature branch, else the folder it's in.
    pub name: String,
    pub title: String,
    pub agent: String,
    pub status: Status,
    pub since: u64,
    /// Working with no output or report since then (unix seconds): it may be stuck.
    pub quiet_since: Option<u64>,
    /// You marked this quiet spell seen in the Inbox.
    pub quiet_seen: bool,
    /// How its last command ended, when it ended in failure (`TermInfo.exit`).
    pub exit: Option<crate::protocol::ExitInfo>,
    /// You cleared this exit from the Inbox.
    pub exit_seen: bool,
    pub question: Option<String>,
    pub is_agent: bool,
    /// The latest check the app ran after its turn: the headline of `checks`.
    pub check: Option<CheckInfo>,
    /// Every checkpoint, in the project's order.
    pub checks: Vec<CheckInfo>,
    /// Its machine's line is down: what the row says is the last report, not live.
    pub down: bool,
}

#[derive(Debug, Clone)]
pub(super) struct Wt {
    pub key: String,
    pub path: PathBuf,
    /// The worktree's folder name (or "main folder").
    pub name: String,
    /// The branch checked out there.
    pub branch: String,
    pub main: bool,
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone)]
pub(super) struct Proj {
    /// Which machine's daemon the folder is on.
    pub machine: MachineId,
    /// The folder's `project_key`.
    pub key: String,
    pub path: PathBuf,
    pub name: String,
    pub color: Color,
    pub wts: Vec<Wt>,
    /// A git repo (worktrees are possible).
    pub git: bool,
    /// Recent local branches not checked out anywhere.
    pub branches: Vec<String>,
}

impl Proj {
    pub fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.wts.iter().flat_map(|w| w.sessions.iter())
    }
}

/// Attention order: needs you, done, working, idle.
/// What an agent's row says before it has been given anything to do.
pub(super) const WAITING: &str = "waiting for you";

pub(super) fn rank(s: Status) -> u8 {
    match s {
        Status::Blocked => 0,
        Status::Done => 1,
        Status::Working => 2,
        _ => 3,
    }
}

/// The sidebar has the keys, or the why popover opened from one of its rows does (it
/// gives them back to the sidebar when it closes).
pub(super) fn side_focused(app: &App) -> bool {
    matches!(
        app.mode,
        Mode::Side | Mode::Helpers { side: true, .. } | Mode::ChatHelpers { side: true, .. }
    )
}

pub(super) fn folder_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

/// Unix seconds now, or the time a test pinned for this thread so its frames read the same
/// on every run.
pub(in crate::client) fn now_secs() -> u64 {
    #[cfg(test)]
    if let Some(now) = FIXED_NOW.with(std::cell::Cell::get) {
        return now;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
thread_local! {
    pub(in crate::client) static FIXED_NOW: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// "40s", "3m", "1h", "2d".
pub(super) fn age(since: u64) -> String {
    let s = now_secs().saturating_sub(since);
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m", s / 60),
        3600..=86_399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86_400),
    }
}

/// An agent's numbered choices on screen ("❯ 1. Yes", "  2. Yes, and always allow …"),
/// shortened for buttons. Falls back to Yes / Always / No.
pub(super) fn options(parser: Option<&vt100::Parser>) -> Vec<String> {
    let found = choices(parser);
    if found.is_empty() {
        return vec!["Yes".into(), "Always".into(), "No".into()];
    }
    found
}

/// The numbered choices on an agent's screen, shortened for buttons; none when it isn't
/// asking anything there.
pub(super) fn choices(parser: Option<&vt100::Parser>) -> Vec<String> {
    let mut out: Vec<(u8, String)> = Vec::new();
    if let Some(p) = parser {
        let screen = p.screen();
        let (_, cols) = screen.size();
        let lines: Vec<String> = screen.rows(0, cols).collect();
        for l in lines.iter().rev().filter(|l| !l.trim().is_empty()).take(16) {
            let t = l
                .trim()
                .trim_matches(|c: char| "│┃ ".contains(c))
                .trim_start_matches(['❯', '›', '>', ' '])
                .trim();
            let mut chars = t.chars();
            let (Some(d), Some('.')) = (chars.next(), chars.next()) else {
                continue;
            };
            let Some(n) = d.to_digit(10).filter(|n| (1..=9).contains(n)) else {
                continue;
            };
            let rest = chars.as_str().trim();
            if rest.is_empty() || out.iter().any(|(k, _)| *k == n as u8) {
                continue;
            }
            let label = if rest.starts_with("Yes, and") || rest.to_lowercase().contains("always") {
                "Always".to_string()
            } else {
                let cut = rest.find([',', '(']).unwrap_or(rest.len());
                truncate(rest[..cut].trim(), 18)
            };
            out.push((n as u8, label));
        }
    }
    out.sort();
    if out.first().is_none_or(|(n, _)| *n != 1) {
        return Vec::new();
    }
    out.into_iter().take(9).map(|(_, l)| l).collect()
}

impl App {
    pub(super) fn session_key(&self, term: ClientTerm) -> ClientSession {
        let key = self
            .snap_of(term.machine)
            .map_or(SessionKey::Pane(term.term), |snap| {
                snap.conversations
                    .iter()
                    .find(|c| c.native_term == Some(term.term))
                    .map(|c| SessionKey::Conversation(c.id))
                    .or_else(|| {
                        snap.terms
                            .get(&term.term)
                            .and_then(|t| t.conversation_id)
                            .map(SessionKey::Conversation)
                    })
                    .unwrap_or(SessionKey::Pane(term.term))
            });
        ClientSession::on(term.machine, key)
    }

    pub(super) fn session_term(&self, session: ClientSession) -> Option<ClientTerm> {
        let snap = self.snap_of(session.machine)?;
        let term = match session.key {
            SessionKey::Pane(id) => Some(id),
            SessionKey::Conversation(id) => snap
                .conversations
                .iter()
                .find(|c| c.id == id)
                .and_then(|c| c.native_term),
        };
        term.filter(|id| snap.terms.contains_key(id))
            .map(|id| ClientTerm::on(session.machine, id))
    }

    pub(super) fn selected_term(&self) -> Option<ClientTerm> {
        match self.screen.cursor {
            Some(key) => self.session_term(key),
            None => self.focused(),
        }
    }

    pub(super) fn require_session_term(&mut self, key: ClientSession) -> Option<ClientTerm> {
        let term = self.session_term(key);
        if term.is_none() {
            self.notify("This conversation has no native terminal.".into(), true);
        }
        term
    }

    /// The chat a row stands for when it has no terminal of its own to act on.
    pub(super) fn bare_conversation(
        &self,
        session: ClientSession,
    ) -> Option<crate::conversation::ConversationId> {
        match session.key {
            SessionKey::Conversation(id) if self.session_term(session).is_none() => Some(id),
            _ => None,
        }
    }

    /// The terminal to open a row in. A chat has none: it lives in the desktop app, so say so
    /// instead of showing an error.
    pub(super) fn open_session_term(&mut self, key: ClientSession) -> Option<ClientTerm> {
        if self.bare_conversation(key).is_some() {
            self.notify(
                "This is a chat: open it in the desktop app (terminal sessions open here)".into(),
                false,
            );
            return None;
        }
        self.require_session_term(key)
    }

    /// Put a chat away (it keeps running) and say so.
    pub(super) fn archive_conversation(&mut self, id: crate::conversation::ConversationId) {
        self.cmd_on(
            self.conversation_machine(id),
            Command::ConversationArchive { id, archived: true },
        );
        self.notify("Closed · it keeps running in the background".into(), false);
    }

    /// Every terminal, by project (repo) and worktree.
    /// Forget the cached model (things may have changed).
    pub(super) fn screen_fresh(&self) {
        *self.screen.model_cache.borrow_mut() = None;
    }

    /// Every terminal, by project (repo) and worktree. Cached until the next event.
    pub(super) fn screen_model(&self) -> Vec<Proj> {
        if let Some(m) = self.screen.model_cache.borrow().as_ref() {
            return m.clone();
        }
        let m = self.screen_model_build(false);
        *self.screen.model_cache.borrow_mut() = Some(m.clone());
        m
    }

    /// The listed sessions, or (`put_away`) only those put away and not needing you, which
    /// the lists leave out. A put-away session that needs you is listed while it does.
    fn screen_model_build(&self, put_away: bool) -> Vec<Proj> {
        let machines = self.machines();
        let mut projs: Vec<Proj> = Vec::new();
        let order = &self.screen.saved.order;
        let fallback: Vec<Color> = self
            .cfg
            .ui
            .workspace_colors
            .iter()
            .filter_map(|c| crate::theme::parse_color(c))
            .collect();
        let add_proj = |projs: &mut Vec<Proj>, m: &MachineSnap, path: &Path, git: bool| -> usize {
            let key = project_key(m.name, path);
            if let Some(i) = projs.iter().position(|p| p.key == key) {
                projs[i].git |= git;
                return i;
            }
            let ci = order
                .iter()
                .position(|k| *k == key)
                .unwrap_or(order.len() + projs.len());
            projs.push(Proj {
                machine: m.id,
                key: key.clone(),
                path: path.to_path_buf(),
                name: self
                    .screen
                    .saved
                    .names
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| folder_name(path)),
                color: self.theme.project(ci, &fallback),
                wts: Vec::new(),
                git,
                branches: Vec::new(),
            });
            projs.len() - 1
        };
        let add_wt = |p: &mut Proj, path: &Path, branch: String, main: bool| -> usize {
            let key = path_key(path);
            if let Some(i) = p.wts.iter().position(|w| w.key == key) {
                return i;
            }
            // The repo folder goes by the branch it's on; a worktree by its folder.
            let name = if !branch.is_empty() && (main || folder_name(path).starts_with("spare-")) {
                branch.clone()
            } else {
                folder_name(path)
            };
            p.wts.push(Wt {
                key,
                path: path.to_path_buf(),
                name,
                branch,
                main,
                sessions: Vec::new(),
            });
            p.wts.len() - 1
        };

        for (m, w) in machines
            .iter()
            .flat_map(|m| m.snap.workspaces.iter().map(move |w| (m, w)))
        {
            let snap = m.snap;
            let leaves: Vec<TermId> = w.tabs.iter().flat_map(|t| t.layout.leaves()).collect();
            for id in &leaves {
                let Some(t) = snap.terms.get(id) else {
                    continue;
                };
                let term = ClientTerm::on(m.id, *id);
                if self.screen.pending_split.is_some() && !self.screen.split_known.contains(&term) {
                    continue;
                }
                if put_away::hidden(t) != put_away {
                    continue;
                }
                let key = t
                    .conversation_id
                    .map(SessionKey::Conversation)
                    .unwrap_or(SessionKey::Pane(*id));
                if snap
                    .conversations
                    .iter()
                    .any(|c| key == SessionKey::Conversation(c.id) || c.native_term == Some(*id))
                {
                    continue;
                }
                let placed = self
                    .screen
                    .saved
                    .placed_of(m.name)
                    .iter()
                    .find(|(x, ..)| *x == key);
                let (root, top, branch, main, git) = match (&t.root, &t.top) {
                    // Dragged into another group: it stays there.
                    _ if let Some((_, p, g)) = placed => {
                        let branch = if t.root.as_ref().is_some_and(|r| path_key(r) == path_key(p))
                        {
                            t.branch.clone().unwrap_or_default()
                        } else {
                            String::new()
                        };
                        (p.clone(), p.clone(), branch, true, *g)
                    }
                    (Some(r), Some(tp)) => {
                        let main = path_key(r) == path_key(tp);
                        (
                            r.clone(),
                            tp.clone(),
                            t.branch.clone().unwrap_or_default(),
                            main,
                            true,
                        )
                    }
                    _ => {
                        let cwd = if t.cwd.as_os_str().is_empty() {
                            w.cwd.clone()
                        } else {
                            t.cwd.clone()
                        };
                        (cwd.clone(), cwd, String::new(), true, false)
                    }
                };
                // A session on another machine stays with the folder it was started from, named
                // by the machine unless you named it.
                let name = match &t.remote {
                    Some(host) if t.label.trim().is_empty() => host.clone(),
                    _ => row_name(t, &root, &top, main, git),
                };
                let pi = add_proj(&mut projs, m, &root, git);
                let wi = add_wt(&mut projs[pi], &top, branch, main);
                let title = session_title(t, if leaves.len() == 1 { &w.name } else { "" }, &top);
                // What it asks: its ask-human question, else what its screen asks.
                let secret = snap
                    .secret_requests
                    .iter()
                    .find(|r| r.term == *id)
                    .map(|r| r.label.clone());
                let question = if let Some(label) = &secret {
                    Some(secret_line(label))
                } else if t.helper_ask.is_empty() {
                    (t.status == Status::Blocked)
                        .then(|| {
                            snap.questions
                                .iter()
                                .find(|q| q.term == *id)
                                .map(|q| q.text.clone())
                                .or_else(|| self.parsers.get(&term).and_then(question))
                        })
                        .flatten()
                } else {
                    Some(helpers_line(t.helper_ask.len()))
                };
                projs[pi].wts[wi].sessions.push(Session {
                    key: ClientSession::on(m.id, key),
                    native_term: Some(term),
                    name,
                    title,
                    agent: match &t.agent {
                        Some(a) => a.clone(),
                        None if t.is_shell() => "shell".into(),
                        None => t.display_name(),
                    },
                    status: t.status,
                    since: t.since,
                    quiet_since: t.quiet_since,
                    quiet_seen: t
                        .quiet_since
                        .is_some_and(|at| self.screen.quiet_seen.get(&term) == Some(&at)),
                    exit: t.exit,
                    exit_seen: t
                        .exit
                        .is_some_and(|e| self.screen.exit_seen.get(&term) == Some(&e.at)),
                    question,
                    is_agent: t.agent.is_some(),
                    check: t.check().cloned(),
                    checks: t.checks.clone(),
                    down: self.machine_down(m.id),
                });
            }
            // The repo's other worktrees, even with nothing running in them.
            if let Some(g) = &w.git
                && let Some(p) = projs
                    .iter_mut()
                    .find(|p| p.key == project_key(m.name, &g.root))
            {
                for e in &g.worktrees {
                    add_wt(p, &e.path, e.branch.clone(), e.main);
                }
            }
        }
        // A chat is never put away: archiving one closes it.
        for (m, c) in machines.iter().filter(|_| !put_away).flat_map(|m| {
            m.snap
                .conversations
                .iter()
                .filter(|c| !c.archived)
                .map(move |c| (m, c))
        }) {
            let key = SessionKey::Conversation(c.id);
            let placed = self
                .screen
                .saved
                .placed_of(m.name)
                .iter()
                .find(|(id, ..)| *id == key);
            let path = placed.map(|(_, path, _)| path.as_path()).unwrap_or(&c.cwd);
            let git = placed.is_some_and(|(_, _, git)| *git);
            let pi = add_proj(&mut projs, m, path, git);
            let wt = if placed.is_some() {
                path
            } else {
                c.worktree.as_deref().unwrap_or(&c.cwd)
            };
            let wi = add_wt(&mut projs[pi], wt, String::new(), true);
            let provider = c.agent_label();
            let checks = c.checks.clone();
            let check = crate::protocol::headline(&checks).cloned();
            projs[pi].wts[wi].sessions.push(Session {
                key: ClientSession::on(m.id, key),
                native_term: c
                    .native_term
                    .filter(|id| m.snap.terms.contains_key(id))
                    .map(|id| ClientTerm::on(m.id, id)),
                name: c
                    .title
                    .clone()
                    .unwrap_or_else(|| format!("{provider} {}", c.id.0)),
                title: c
                    .title
                    .clone()
                    .unwrap_or_else(|| format!("{provider} conversation")),
                agent: provider.to_lowercase(),
                status: c.status,
                since: now_secs(),
                quiet_since: None,
                quiet_seen: false,
                exit: None,
                exit_seen: false,
                question: (!c.helper_ask.is_empty()).then(|| helpers_line(c.helper_ask.len())),
                is_agent: true,
                check,
                checks,
                down: self.machine_down(m.id),
            });
        }
        projs.retain(|p| p.sessions().next().is_some());
        for p in &mut projs {
            p.wts.sort_by_key(|w| (!w.main, w.name.clone()));
        }
        // Each machine's folders together, this computer first, whatever order they were dragged to.
        projs.sort_by_key(|p| {
            (
                p.machine,
                order.iter().position(|k| *k == p.key).unwrap_or(usize::MAX),
            )
        });
        projs
    }

    /// Keep the remembered bits in step with a new state: project order, the current
    /// project, the split pair, the branch lists.
    /// The tabs to show for the daemon's: a split, or a pane in another session's tab (its
    /// `tab_of`), with that session's own pane as a tab of its own first. Whose tab each is
    /// comes from the daemon, which keeps it across restarts; else from this view's tabs, else
    /// the split's first pane.
    fn restored_tabs(&self) -> Vec<ScreenTab> {
        let previous = &self.screen.tabs;
        let machines = self.machines();
        let owner_of = |m: &MachineSnap, leaves: &[TermId]| {
            let kept = leaves
                .iter()
                .find_map(|id| m.term(*id).and_then(|t| t.tab_of))
                .filter(|o| m.snap.terms.contains_key(o));
            let prior = previous
                .iter()
                .find(|tab| {
                    tab.owner.machine == m.id
                        && tab.leaves().iter().any(|t| leaves.contains(&t.term))
                })
                .map(|tab| tab.owner.term);
            ClientTerm::on(m.id, kept.or(prior).unwrap_or(leaves[0]))
        };
        let sources: Vec<(&MachineSnap, &crate::protocol::TabInfo)> = machines
            .iter()
            .flat_map(|m| {
                m.snap
                    .workspaces
                    .iter()
                    .flat_map(|w| &w.tabs)
                    .map(move |t| (m, t))
            })
            .collect();
        let owners: Vec<ClientTerm> = sources
            .iter()
            .map(|(m, s)| owner_of(m, &s.layout.leaves()))
            .collect();
        let shown = |i: usize| {
            let (m, source) = sources[i];
            let leaves = source.layout.leaves();
            let first = ClientTerm::on(m.id, leaves[0]);
            // A split, a tab of another session's, or a session's own pane that has other tabs.
            leaves.len() > 1
                || owners[i] != first
                || owners
                    .iter()
                    .enumerate()
                    .any(|(j, o)| j != i && *o == first)
        };
        let mut out: Vec<ScreenTab> = (0..sources.len())
            .filter(|&i| shown(i))
            .map(|i| {
                let (m, source) = sources[i];
                let leaves = source.layout.leaves();
                let prior = previous.iter().find(|tab| {
                    tab.owner.machine == m.id
                        && tab.leaves().iter().any(|t| leaves.contains(&t.term))
                });
                ScreenTab {
                    layout: source.layout.clone(),
                    focus: ClientTerm::on(
                        m.id,
                        if source.layout.contains(source.focus) {
                            source.focus
                        } else {
                            source.layout.first_leaf()
                        },
                    ),
                    owner: owners[i],
                    used: prior.map_or(0, |tab| tab.used),
                    name: prior.map_or_else(
                        || source.name.clone(),
                        |tab| {
                            if tab.name.is_empty() {
                                source.name.clone()
                            } else {
                                tab.name.clone()
                            }
                        },
                    ),
                    broadcast: prior.is_some_and(|tab| tab.broadcast),
                }
            })
            .collect();
        // Each session's own tab before its others, keeping the daemon's order otherwise.
        out.sort_by_key(|tab| !tab.contains(tab.owner));
        out
    }

    /// A pane that became a chat's terminal is saved under the chat from then on. Only machines
    /// that are connected are looked at: the others' entries stay as they are.
    fn settle_saved_keys(&mut self) {
        let logical_key = |machine: MachineId, key| match key {
            SessionKey::Pane(id) => self.session_key(ClientTerm::on(machine, id)).key,
            SessionKey::Conversation(_) => key,
        };
        let saved = &self.screen.saved;
        let settled: Vec<_> = self
            .machines()
            .iter()
            .filter_map(|m| {
                let order: Vec<_> = saved
                    .session_order_of(m.name)
                    .iter()
                    .map(|key| logical_key(m.id, *key))
                    .collect();
                let placed: Vec<_> = saved
                    .placed_of(m.name)
                    .iter()
                    .map(|(key, path, git)| (logical_key(m.id, *key), path.clone(), *git))
                    .collect();
                let same =
                    order == saved.session_order_of(m.name) && placed == saved.placed_of(m.name);
                (!same).then(|| (m.name.to_string(), order, placed))
            })
            .collect();
        let cursor = self
            .screen
            .cursor
            .map(|c| ClientSession::on(c.machine, logical_key(c.machine, c.key)));
        if !settled.is_empty() {
            for (name, order, placed) in settled {
                *self.screen.saved.session_order_mut(&name) = order;
                *self.screen.saved.placed_mut(&name) = placed;
            }
            self.screen.save();
        }
        self.screen.cursor = cursor;
    }

    pub(super) fn screen_sync(&mut self) {
        self.settle_saved_keys();
        self.settle_opened_projects();
        // The daemon owns pane topology and restores it across client restarts. Rebuild the
        // visible tabs from that snapshot before handling focus changes, which otherwise
        // turns the first focused restored pane into a one-leaf tab and strands its siblings.
        if self.screen.last_focus.is_none() && !self.snap.workspaces.is_empty() {
            let restored = self.restored_tabs();
            if !restored.is_empty() {
                self.screen.tabs = restored;
                self.screen.tab = self
                    .screen
                    .tabs
                    .iter()
                    .position(|tab| tab.contains(self.focused().unwrap_or(tab.focus)))
                    .unwrap_or(0);
            }
        }
        let focus = self.focused();
        let model = self.screen_model();
        let mut changed = false;
        for p in &model {
            if !self.screen.saved.order.contains(&p.key) {
                self.screen.saved.order.push(p.key.clone());
                changed = true;
            }
        }
        if changed {
            self.screen.save();
        }
        // You closed the last session: the workspace says no pane is open and offers a new
        // session; closing a project never closes the app.
        if focus.is_none() && self.screen.last_focus.is_some() && self.snap.terms.is_empty() {
            self.screen.last_focus = None;
            self.splash = false;
        }
        let proj_of = |t: ClientTerm| {
            model
                .iter()
                .find(|p| p.sessions().any(|s| s.native_term == Some(t)))
                .map(|p| p.key.clone())
        };
        if focus != self.screen.last_focus {
            self.screen.follow = true;
            if let Some(f) = focus {
                if let Some(k) = proj_of(f) {
                    self.screen.fresh.remove(&k);
                    self.screen.proj = Some(k);
                }
                let prev = self.screen.last_focus;
                self.screen_place(f, prev);
                self.note_fleet_active(f);
                // Which panes share a split may have changed, and the sidebar folds those.
                self.screen_fresh();
            }
            self.screen.last_focus = focus;
        }
        // Sessions that ended leave their tabs; empty tabs go.
        let alive = |t: ClientTerm| self.term_info(t).is_some();
        let mut tabs: Vec<ScreenTab> = self
            .screen
            .tabs
            .iter()
            .cloned()
            .filter_map(|tab| {
                let machine = tab.owner.machine;
                let layout = tab
                    .layout
                    .map_leaves(&mut |id| alive(ClientTerm::on(machine, id)).then_some(id))?;
                let focus = if layout.contains(tab.focus.term) {
                    tab.focus
                } else {
                    ClientTerm::on(machine, layout.first_leaf())
                };
                Some(ScreenTab {
                    layout,
                    focus,
                    ..tab
                })
            })
            .collect();
        tabs.dedup_by(|a, b| a.layout == b.layout);
        // Views get rebuilt as you move between sessions; the name you gave lives in the daemon.
        for tab in tabs.iter_mut() {
            let saved = self
                .snap_of(tab.focus.machine)
                .into_iter()
                .flat_map(|snap| &snap.workspaces)
                .flat_map(|w| &w.tabs)
                .find(|s| s.layout.contains(tab.focus.term))
                .map(|s| s.name.as_str());
            if let Some(name) = saved {
                tab.name = name.to_string();
            }
        }
        // A session that ended with other tabs left: the first of those becomes the session.
        let gone: Vec<ClientTerm> = tabs
            .iter()
            .map(|t| t.owner)
            .filter(|o| !alive(*o))
            .collect();
        for o in gone {
            if let Some(next) = tabs
                .iter()
                .find(|t| t.owner == o)
                .map(|t| ClientTerm::on(o.machine, t.layout.first_leaf()))
            {
                for t in tabs.iter_mut().filter(|t| t.owner == o) {
                    t.owner = next;
                }
            }
        }
        if tabs != self.screen.tabs {
            self.screen_fresh();
        }
        self.screen.tabs = tabs;
        self.screen.tab = self
            .screen
            .tab
            .min(self.screen.tabs.len().saturating_sub(1));
        if self
            .screen
            .proj
            .as_ref()
            .is_none_or(|k| !model.iter().any(|p| &p.key == k))
        {
            self.screen.proj = focus
                .and_then(proj_of)
                .or_else(|| model.first().map(|p| p.key.clone()));
        }
        self.recipe_followup();
        if !cfg!(test) {
            self.check_overlaps(&model);
            self.count_changed_lines(&model);
        }
    }

    /// Once a minute per repo with two or more checkouts in use: which files more than one
    /// of them changed (off the UI thread; the answer comes back as `Bg::Overlaps`).
    fn check_overlaps(&mut self, model: &[Proj]) {
        let mut repos: HashMap<PathBuf, Vec<Wt>> = HashMap::new();
        for p in self.local_git_projects(model) {
            repos
                .entry(p.path.clone())
                .or_default()
                .extend(p.wts.iter().filter(|w| !w.sessions.is_empty()).cloned());
        }
        for (repo, mut wts) in repos {
            wts.sort_by(|a, b| a.path.cmp(&b.path));
            wts.dedup_by(|a, b| a.path == b.path);
            if wts.len() < 2
                || self
                    .screen
                    .overlap_at
                    .get(&repo)
                    .is_some_and(|t| t.elapsed() < OVERLAP_EVERY)
            {
                continue;
            }
            self.screen.overlap_at.insert(repo.clone(), Instant::now());
            let tx = self.bg.clone();
            std::thread::spawn(move || {
                let checkouts: Vec<(String, PathBuf)> = wts
                    .iter()
                    .map(|w| (w.name.clone(), w.path.clone()))
                    .collect();
                let _ = tx.send(super::Bg::Overlaps(
                    repo,
                    crate::client::overlap::between(&checkouts),
                ));
            });
        }
    }

    /// Every few seconds per checkout with a session in it: its uncommitted lines, for the
    /// `+N −N` on its rows (off the UI thread; the answer comes back as `Bg::LinesChanged`).
    fn count_changed_lines(&mut self, model: &[Proj]) {
        let dirs: Vec<PathBuf> = self
            .local_git_projects(model)
            .flat_map(|p| p.wts.iter())
            .filter(|w| !w.sessions.is_empty())
            .map(|w| w.path.clone())
            .collect();
        for dir in dirs {
            if self
                .screen
                .lines_at
                .get(&dir)
                .is_some_and(|t| t.elapsed() < LINES_EVERY)
            {
                continue;
            }
            self.screen.lines_at.insert(dir.clone(), Instant::now());
            self.spawn_bg(move || {
                let counts = crate::client::tasks::uncommitted_lines(&dir).ok();
                super::Bg::LinesChanged(dir, counts)
            });
        }
    }
}

/// How often a checkout's uncommitted lines are counted again.
const LINES_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// How often a repo's checkouts are compared for files changed in more than one.
const OVERLAP_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// What to call a session: its name if renamed, else the agent's last prompt, else where a
/// shell is (inside its worktree), else the program.
/// A session's row name: what you renamed it to; else the worktree it's in; else the
/// folder under the project it's in; else (the project's own folder) its agent or "shell".
fn row_name(t: &TermInfo, root: &Path, top: &Path, main: bool, git: bool) -> String {
    if !t.label.trim().is_empty() {
        return t.label.trim().to_string();
    }
    if git && !main {
        return folder_name(top);
    }
    let cwd = if t.cwd.as_os_str().is_empty() {
        top
    } else {
        t.cwd.as_path()
    };
    // An agent by its name; a program (vim, a harness the app doesn't know) by its own.
    let kind = t.agent.clone().unwrap_or_else(|| {
        if t.is_shell() || t.process.is_empty() {
            "shell".into()
        } else {
            t.process.clone()
        }
    });
    match cwd.strip_prefix(root) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.display().to_string().replace('\\', "/"),
        // The project's own folder: the agent's (or shell's) name.
        Ok(_) => kind,
        Err(_) => folder_name(cwd),
    }
}

fn session_title(t: &TermInfo, name: &str, top: &Path) -> String {
    if !t.label.trim().is_empty() {
        return t.label.trim().to_string();
    }
    if !name.is_empty() {
        return name.to_string();
    }
    if t.agent.is_some() {
        // Its name (from /rename, else the first thing it was asked) stays put; the latest
        // prompt shows under it.
        let s = if t.name.trim().is_empty() {
            t.summary.trim()
        } else {
            t.name.trim()
        };
        return if s.is_empty() {
            WAITING.into()
        } else {
            s.to_string()
        };
    }
    if t.is_shell() {
        return match t.cwd.strip_prefix(top) {
            Ok(rel) if !rel.as_os_str().is_empty() => rel.display().to_string(),
            _ => folder_name(&t.cwd),
        };
    }
    t.display_name()
}

// ---- hits ----------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum ScreenHit {
    /// The toast's ✕.
    ToastClose,
    /// A toast's title or `go there`: open its chat (the update toast: the menu).
    ToastGo,
    /// A news toast's ✕ or `esc`.
    ToastDismiss,
    /// The update toast's `install now`.
    ToastInstall,
    /// A subagent row of the sidebar (its place in `Screen::sub_rows`): it opens its parent's
    /// pane, where the agent shows its subagents itself.
    Subagent(usize),
    /// A session's "N done" line under its subagents (its place in `Screen::done_rows`): lists or
    /// folds its finished subagents.
    SubagentsDone(usize),
    /// The line under a session that counts its helpers: fold them away or bring them back.
    FoldHelpers(ClientSession),
    /// The release chip on the sidebar's foot: its menu, opening upward.
    /// The `n new session` chip in a workspace with no pane open.
    NoPaneNew,
    /// A machine or folder heading's arrow and name: fold it or open it again (its key in `Screen::fold_keys`).
    Fold(usize),
    /// The same on a machine heading, which also keeps its right-click menu: the machine it is.
    FoldMachine(usize, MachineId),
    /// The sidebar's top `+`: a menu to start a session or add a remote machine.
    NewMenu,
    /// The `+` on a machine heading: a shell on that machine at once.
    MachinePlus(MachineId),
    /// A machine heading in the sidebar: a click opens Machines on it, a right-click its menu.
    MachineHead(MachineId),
    /// A project heading (its place in `Screen::project_heads`): a click folds it, a right-click opens its menu.
    ProjectHead(usize),
    /// The `+` on a project heading: a shell in its folder at once.
    ProjectPlus(usize),
    /// The `install` or `update` chip on a machine heading: `machine update` in a popup.
    MachineFix(MachineId),
    /// A pane's folder and branch on its bottom border: its Project menu (Files, Changes, Branches, …).
    PaneProject(ClientTerm),
    /// The context-almost-full bar on a pane: send its agent `/compact`.
    Compact(ClientTerm),
    /// The keys of a stopped chat's box and bar.
    StoppedRestart(ClientTerm),
    StoppedNotNow(ClientTerm),
    StoppedCopy(ClientTerm),
    StoppedReopen(ClientTerm),
    /// The service box's buttons, and the red chip that brings the box back.
    ServiceStart,
    ServiceNotNow,
    ServiceCopy,
    ServiceReopen,
    /// The sidebar's `⌕`: the search.
    SidebarSearch,
    /// The sidebar's `? keys`.
    SidebarKeys,
    /// `± changes N` on a pane's top border: focus the pane and open its Changes.
    PaneChanges(ClientTerm),
    /// A session row of the sidebar.
    Session(ClientSession),
    /// A button on the selected Inbox item: the key it stands for (`\n` Enter, `\x1b` Esc).
    InboxKey(char),
    CloseSplit(ClientTerm),
    Divider(usize),
    ConfirmYes,
    ConfirmNo,
    /// Outside an overlay: closes it.
    Close,
    /// Inside an overlay's panel: nothing.
    Noop,
    FinderPick(usize),
    NpProj(usize),
    NpRun(usize),
    NpBeside(usize),
    NpWhere(usize),
    NpGo,
    NpTask,
    NpModel(usize),
    SetTab(usize),
    SettingsBody,
    SetRow(usize),
    /// Settings row, value index.
    SetVal(usize, usize),
    ThemePick(usize),
    /// The theme browser's Dark (false) or Light (true) tab.
    ThemeTab(bool),
    SpinnerPick(usize),
    /// A button on the splash screen.
    SplashKey(char),
    /// A splash card: a click chooses it, a click on the chosen one opens it.
    SplashCard(usize),
    /// A recent project on the wide splash (its index among them).
    SplashProject(usize),
    /// A session in the wide splash's away list.
    SplashAway(usize),
    /// A click in one of the wide splash's boxes: true for the away box.
    SplashFocus(bool),
    /// A right-click menu item.
    MenuPick(usize),
    /// The ✕ of a view in the sheet (Changes): it closes.
    ViewClose,
    /// The sidebar's edge (drag to resize).
    SideEdge,
    /// The side sheet's left edge: drag it to resize the sheet.
    SheetEdge,
    /// The sidebar's empty space: the keys go to it.
    SideFocus,
    ExpandSidebar,
    /// The `«` chip on the sidebar's border: shrink it to the narrow column.
    CollapseSidebar,
    /// Install the newer the app (in Settings › General).
    Update,
    /// Restart the daemon onto the installed version (after an update).
    Restart,
    /// A line of a picking window (Resume sessions, Bring in sessions), by its place among the lines the cursor rests
    /// on; and a project's box on its line.
    PickLine(usize),
    PickBox(usize),
    /// The picking window's own buttons: its action, its way out, and its switch.
    PickGo,
    PickCancel,
    PickAlways,
    /// A row of the worktree clean-up list (tick or untick it), and its Remove button.
    TidyRow(usize),
    TidyGo,
    /// A worktree row of the Worktrees view: choose it.
    KeptRow(usize),
    /// The sidebar's "menu".
    Actions,
    /// The sidebar's group-by chip: a menu to list sessions by priority or by folder.
    GroupFolders,
    /// A row of your machines in the Machines dialog: choose it.
    MachineRow(usize),
    /// A button on a machine's row: the key that does it (`r` reconnect, `u` update, `e` edit,
    /// `x` remove) for the machine at that place in the list.
    MachineButton(usize, char),
    /// A row of the actions list.
    ActionRow(usize),
    /// The mode bar's SHORTCUT tag: the key map.
    Leader,
    /// The mode bar's TYPING: shortcut mode, as the leader starts it.
    ShortcutMode,
    /// A suggestion on the mode bar: its key in `Screen::bar_keys`, pressed in shortcut mode.
    BarKey(usize),
    /// A key in the key map (its row in the shown list).
    KeyRow(usize),
    /// A pane's scrollbar (click or drag).
    ScrollBar(ClientTerm),
    /// "Back to bottom" on a pane scrolled up.
    ToBottom(ClientTerm),
    FindTab(u8),
    FindRow(usize),
    /// A line found by Find in every session.
    SessionFindRow(usize),
    BranchRow(usize),
    GoPick(usize),
    HistRow(usize),
    BranchChoice(usize),
    /// A button of the repo-command approval.
    Approve(check_approve::ApproveHit),
    /// A choice in that question.
    HelperAnswer(ClientTerm, crate::protocol::HelperChoice),
    /// The same choice, for a chat with no terminal.
    ChatHelperAnswer(ClientSession, crate::protocol::HelperChoice),
    SecretGive(ClientTerm),
    SecretDecline(ClientTerm),
    /// A button or row of Settings › Check.
    CheckDraft(check_settings::DraftHit),
    /// A repository in the clone dialog's list, and its Clone button.
    ClonePick(usize),
    CloneGo,
    /// A file in the specialist agents list.
    SpecialistRow(usize),
}

pub(super) fn hit(app: &mut App, r: Rect, h: ScreenHit) {
    app.hits.push((r, Hit::Screen(h)));
}

pub(super) fn hovered(app: &App, r: Rect) -> bool {
    app.hover.is_some_and(|p| r.contains(p))
}

/// A design button (" Label key "); records its hit.
#[allow(clippy::too_many_arguments)]
pub(super) fn btn(
    app: &mut App,
    buf: &mut Buffer,
    x: u16,
    y: u16,
    label: &str,
    key: &str,
    kind: BtnKind,
    h: ScreenHit,
    max_x: u16,
) -> u16 {
    let t = app.theme.clone();
    let segs = button(&t, label, key, kind);
    let r = Rect {
        x,
        y,
        width: segs_width(&segs).min(max_x.saturating_sub(x)),
        height: 1,
    };
    let nx = put(buf, x, y, &segs, max_x);
    hit(app, r, h);
    nx
}

/// The key bound to an action after the leader, as the design shows it ("j", "Space").
pub(super) fn k(app: &App, a: &Action) -> String {
    let s = super::design::key_of(app, a);
    match s.as_str() {
        "Space" | " " => "Space".into(),
        _ => s,
    }
}

pub(in crate::client) mod agent_accounts;
mod behaviour;
mod branch_sheet;
mod card;
mod changes_panel;
mod check;
mod chips;
mod check_actions;
mod check_approve;
mod check_inbox;
#[cfg(test)]
mod check_modals_tests;
pub(in crate::client) mod check_settings;
mod check_sheet;
mod dialogs;
mod draw;
mod failure_note;
pub(in crate::client) mod fleets;
pub(in crate::client) mod glyphs;
pub(in crate::client) mod status_mark;
mod heads;
mod helpers_ask;
mod keyoverlay;
mod leader;
pub(in crate::client) mod machine_group;
pub(in crate::client) mod machines;
#[cfg(test)]
mod machines_tests;
mod service;
mod settings_page;
#[cfg(test)]
mod chat_menu_tests;
mod side_keys;
mod stopped;
mod toasts;
mod release;
pub(in crate::client) use release::release_chip;
pub(in crate::client) use behaviour::FocusBefore;
pub(in crate::client) use toasts::{Toast, draw_live_toast};
pub(in crate::client) use service::{Service, draw_service_down, service_chip};
pub(in crate::client) mod updates;
pub(in crate::client) use updates::draw_updates;
mod closing;
mod detail_card;
mod import_sessions;
mod resume_picker;
mod session_picker;
pub(in crate::client) use import_sessions::{ImportView, draw_import};
pub(in crate::client) use resume_picker::{ResumeView, draw_resume};
pub(in crate::client) use closing::{Closing, draw_banner};
mod put_away;
#[cfg(test)]
mod put_away_tests;
#[cfg(test)]
mod keys_tests;
mod fuzzy;
mod popover;
mod popups;
mod references_sheet;
mod pull_reader;
mod pulls_sheet;
#[cfg(test)]
mod pulls_tests;
mod skills_sheet;
#[cfg(test)]
mod skills_tests;
mod search;
mod secret_ask;
mod session_find;
#[cfg(test)]
mod flat_tests;
#[cfg(test)]
mod board_tests;
#[cfg(test)]
mod frame_tests;
mod inbox;
mod mode_bar;
#[cfg(test)]
mod panes_apart_tests;
#[cfg(test)]
mod reference;
mod sheet;
mod side;
mod opened_projects;
mod project_tree;
mod side_projects;
#[cfg(test)]
mod projects_tests;
pub(in crate::client) use side::renames_in_place;
pub(in crate::client) use opened_projects::OpenedProject;
pub(in crate::client) use side_projects::{HeadRef, machine_colour_key};
mod splash;
mod workspace;
mod splash_wide;
mod usage;
pub(in crate::client) mod machine_info;
pub(in crate::client) mod report;
mod tidy;
mod kept;
mod broadcast;
mod even_widths;
mod status_log;
mod away_view;
mod helper_view;
mod clone_repo;
mod specialists;
#[cfg(test)]
mod repos_tests;
pub(in crate::client) use self::{clone_repo::*, settings_page::draw_settings_screen, specialists::*};
pub(in crate::client) use self::{
    branch_sheet::*, card::*, check_actions::*, check_approve::*, check_sheet::*, dialogs::*,
    draw::*, heads::*, helpers_ask::*, keyoverlay::*, leader::*, mode_bar::*, popover::*,
    popups::*, pulls_sheet::*, references_sheet::*, skills_sheet::*, secret_ask::*, session_find::*, sheet::*, side::*, splash::*, tidy::*, kept::*, usage::*,
    helper_view::*, status_log::*, away_view::*, workspace::*,
};
