//! The sidebar: the sessions grouped by project (the default; `side_projects.rs`), by status (Needs you, Working,
//! Done, Idle) or by machine, agents and shells alike. A session is two lines (its status mark, name and age, then `project / branch`), and the open one has a
//! third saying what it is doing; an agent's subagents follow it, as a row of marks or, for the session you are on,
//! one row each. The helpers a session's agent started sit one step in under it, after a line that counts them and
//! folds them. `SideModel` is the one list the drawing, the arrow keys and Enter all read.

use super::chips::{Chip, chip};
use super::status_mark::State;
use super::*;
use crate::client::ids::ClientSession;
use crate::protocol::{PrTone, SubagentActivity, SubagentState, TurnKind};

/// Rows a session takes before its subagents: its name and age, the project and branch under it, and for the open
/// session a line saying what it is doing.
fn session_h(open: bool) -> u16 {
    2 + u16::from(open)
}
/// Columns from the sidebar's left edge: the selection bar, the status mark, the name, and the
/// subagents' tree.
const BAR_X: u16 = 1;
const MARK_X: u16 = 2;
const NAME_X: u16 = 4;
pub(super) const TREE_X: u16 = 6;
const ONLINE_DOT: &str = "●";
const RECONNECTING_MARK: &str = "┆";
/// The status groups in the order the list shows them, with the words on their headings.
const GROUPS: [&str; 4] = ["Needs you", "Working", "Done", "Idle"];
/// What the machine heading calls the computer the window runs on.
pub(super) const THIS_COMPUTER: &str = "This computer";
/// The sidebar's title chip, and the chips that hide it and bring it back.
const TITLE: &str = "Maiker";
pub(in crate::client) const HIDE: &str = "«";
pub(in crate::client) const SHOW: &str = "»";
/// The fold arrows of a heading: open (it folds), and folded (it opens).
pub(super) const OPEN: &str = "▾";
pub(super) const FOLDED: &str = "▸";

/// The collapsed sidebar's width: its frame and one mark between.
pub(in crate::client) const RAIL_W: u16 = 5;
/// The sidebar's footer: the menu, with the update dot beside it, and the keys help.
const MENU: &str = "menu";
const KEYS: &str = "? keys";
/// The sidebar's header buttons.
pub(in crate::client) const SEARCH: &str = "⌕";
const NEW: &str = "+";
const FILTER: &str = "≡";
/// The mark that says an update waits, on `menu` and the rail's `≡`: a square, or a dot when corners are round.
const UPDATE_SQUARE: &str = "▪";
const UPDATE_DOT: &str = "•";

/// The mark before the name of the session that started a helper, on the helper's place line.
const STARTED_BY: &str = "↳";
/// The most of a starter's name a helper's place line keeps, so the place after it stays readable.
const STARTER_NAME_MAX: usize = 14;
/// The least room a session's name keeps when its helpers are counted beside it; with less, the count is shortened
/// to `+2`, and then left out.
const NAME_MIN_BESIDE_HELPERS: usize = 10;
/// How far a helper's row is set in under the session that started it: a guide, then its own mark and name.
const NEST: u16 = 4;
/// The guide down the left of a session's helpers.
const GUIDE: &str = "│";
/// How far a helper's starters are followed up to the session at the top: a helper of a helper sits under the first.
const MAX_STARTER_DEPTH: usize = 8;

/// The helpers a session's agent started and that are still listed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Helpers {
    pub total: usize,
    /// How many of them wait on you.
    pub needs: usize,
    /// How many of them the daemon reports working, the ones waiting for a free slot among them.
    pub working: usize,
}

impl Helpers {
    /// The count as a row writes it in `room` columns: `2 helpers`, `+2` when that leaves the name too little, or
    /// nothing when even that does.
    fn note(self, room: usize) -> Option<String> {
        if self.total == 0 {
            return None;
        }
        let long = format!("{} helper{}", self.total, if self.total == 1 { "" } else { "s" });
        let short = format!("+{}", self.total);
        [long, short].into_iter().find(|note| room >= note.width() + 1 + NAME_MIN_BESIDE_HELPERS)
    }
}

/// `2 helpers`, as the line under a session and its detail card write the count.
pub(super) fn helpers_word(total: usize) -> String {
    format!("{total} helper{}", if total == 1 { "" } else { "s" })
}

/// The line under a session whose helpers are listed under it: how many, the most urgent state among them (needs
/// you, then a problem, working, done), how many need you, and whether they are folded away. A folded line still says
/// whether a helper wants you.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct HelperLine {
    pub count: usize,
    pub state: State,
    pub needs: usize,
    pub folded: bool,
}

impl HelperLine {
    fn of(helpers: &[SideRow], folded: bool) -> HelperLine {
        let state = helpers.iter().min_by_key(|h| h.group()).map_or(State::Idle, |h| h.state);
        // Among the most urgent group, needs you outranks a problem: it is the one waiting on a person.
        let state = if helpers.iter().any(|h| h.state == State::Needs) { State::Needs } else { state };
        HelperLine { count: helpers.len(), state, needs: helpers.iter().filter(|h| h.state == State::Needs).count(), folded }
    }
}

/// A subagent as its parent's row lists it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SubRow {
    pub id: String,
    pub name: String,
    pub state: State,
}

/// A session as the sidebar lists it.
#[derive(Debug, Clone)]
pub(super) struct SideRow {
    pub key: ClientSession,
    pub term: Option<ClientTerm>,
    /// Your name for it, else what runs in it.
    pub name: String,
    pub project: String,
    pub branch: String,
    /// Its pull request as `#45 merged`, with how it is going, when the branch has one.
    pub pr: Option<(String, PrTone)>,
    pub state: State,
    /// Seconds since its status last changed.
    pub age: Option<u64>,
    /// The agent's name (`Claude`), empty for a shell.
    pub agent_name: String,
    /// It works in a worktree of its own.
    pub linked: bool,
    /// It hit its plan limit: when the daemon continues it (unix seconds), while that is ahead.
    pub limited_until: Option<u64>,
    /// An agent (its name is bold while it has something going on), not a shell.
    pub agent: bool,
    pub process: String,
    pub machine: String,
    /// Its place line names its machine: off under a machine heading, which already does.
    pub place_machine: bool,
    /// The session whose agent started this one, by name, while that session is still in its machine's list.
    pub starter: Option<String>,
    /// The row of the session whose agent started this one, while that session has a row.
    starter_key: Option<ClientSession>,
    /// Listed under this session, the one at the top of its starters (`nest_helpers`): it is drawn one step in.
    pub lead: Option<ClientSession>,
    /// The line under a session that has helpers listed under it.
    pub helper_line: Option<HelperLine>,
    /// The helpers its own agent started.
    pub helpers: Helpers,
    pub subs: Vec<SubRow>,
    /// Its finished subagents not in `subs`, shown as one "N done" line under the open session.
    pub subs_done: usize,
    /// Its finished subagents are listed in `subs` (the "N done" line was opened).
    pub subs_open: bool,
    /// Folded away: its machine or its folder is closed, so it is not drawn and the cursor skips it.
    pub hidden: bool,
    /// Creation order: ids only count up.
    pub(super) order: (u64, MachineId),
}

impl SideRow {
    pub(super) fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        q.is_empty()
            || [&self.name, &self.project, &self.process, &self.machine, &self.branch]
                .iter()
                .any(|field| field.to_lowercase().contains(&q))
    }

    /// Bold, in the strong colour: a session that is working, needs you or failed.
    fn busy(&self) -> bool {
        matches!(self.state, State::Working | State::Needs | State::Problem)
    }

    /// Which group a status heading puts it under: Needs you (failed ones too), Working, Done, Idle.
    pub(super) fn group(&self) -> usize {
        match self.state {
            State::Needs | State::Problem => 0,
            State::Working => 1,
            State::Done => 2,
            State::Idle | State::Unknown => 3,
        }
    }

    /// What it is doing, for the open session's third line.
    fn doing(&self) -> String {
        let for_how_long = || self.age.map_or_else(String::new, |s| format!(" {}", span(s)));
        match self.state {
            State::Working => format!("working{}", for_how_long()),
            State::Needs => "waiting for you".into(),
            State::Done => format!("finished{}", for_how_long()),
            State::Problem => "stopped".into(),
            State::Idle => "idle".into(),
            State::Unknown => "not answering".into(),
        }
    }
}

/// A span as the third line says it: `12s`, `4m`, `2h`.
pub(super) fn span(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m", secs / 60),
        _ => format!("{}h", secs / 3600),
    }
}

/// A row's age at the right: `now`, `4m`, `2h`, `1d`.
fn age_label(secs: u64) -> String {
    match secs {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", secs / 60),
        3600..=86_399 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86_400),
    }
}

/// A machine and the sessions on it, or (grouped by status) one status group.
#[derive(Debug, Clone)]
pub(super) struct MachineSection {
    pub id: MachineId,
    /// A status group has a heading of its own and nothing of a machine's.
    pub status_group: bool,
    pub label: String,
    pub down: bool,
    /// The app there is missing or another version: the heading offers the fix.
    pub fix: Option<super::machine_group::AppFix>,
    /// Its heading is folded: the sessions under it are hidden.
    pub folded: bool,
    pub rows: Vec<SideRow>,
    /// Grouped by project: its projects, each heading a run of `rows`.
    pub projects: Vec<super::side_projects::ProjectHead>,
    /// Grouped by project with one machine: there is no machine heading to draw.
    pub headless: bool,
}

/// What a session is called: your name for it, else what runs in it, else `fallback`.
pub(in crate::client) fn display_name(info: Option<&TermInfo>, fallback: &str) -> String {
    let custom = info.map_or("", |i| i.label.trim());
    let process = info.map_or("", |i| i.process.trim());
    if !custom.is_empty() {
        custom.to_string()
    } else if !process.is_empty() {
        process.to_string()
    } else {
        fallback.to_string()
    }
}

/// A subagent's state as its mark draws it.
pub(super) fn sub_state(s: SubagentState) -> State {
    match s {
        SubagentState::Starting | SubagentState::Working => State::Working,
        SubagentState::WaitingForInput | SubagentState::AwaitingApproval => State::Needs,
        SubagentState::Completed => State::Done,
        SubagentState::Failed | SubagentState::ConnectionLost => State::Problem,
        SubagentState::Cancelled => State::Idle,
        SubagentState::Unknown => State::Unknown,
    }
}

/// When the agent's current turn began: the first `Working` after its last `Done` or `Idle`,
/// else when its status last changed.
fn turn_start(info: &TermInfo) -> u64 {
    let ended = info
        .timeline
        .iter()
        .rposition(|e| matches!(e.kind, TurnKind::Done | TurnKind::Idle));
    info.timeline
        .iter()
        .skip(ended.map_or(0, |i| i + 1))
        .find(|e| e.kind == TurnKind::Working)
        .map_or(info.since, |e| e.at)
}

/// How long a finished subagent stays listed before it clears, so a long turn does not pile up
/// rows that look stuck.
const FINISHED_LINGER_SECS: u64 = 15;

/// A session's subagents as the sidebar lists them, and how many finished ones are folded away.
/// One still running is listed for as long as it runs, after its parent's turn too (a background
/// helper). One that finished in the turn the agent is in stays for [`FINISHED_LINGER_SECS`]; every
/// other finished one is folded into the count, or listed too when `show_done`.
pub(super) fn session_subagents(info: &TermInfo, now: u64, show_done: bool) -> (Vec<&SubagentActivity>, usize) {
    let in_turn = matches!(info.status, Status::Working | Status::Blocked);
    let from = turn_start(info);
    let lingers = |a: &SubagentActivity| {
        in_turn
            && a.started_at.unwrap_or(a.updated_at) >= from
            && now.saturating_sub(a.updated_at) <= FINISHED_LINGER_SECS
    };
    let (listed, folded): (Vec<_>, Vec<_>) = info
        .subagent_activity
        .iter()
        .partition(|a| show_done || a.state.active() || lingers(a));
    (listed, folded.len())
}

/// Every session in creation order.
fn side_rows(app: &App, model: &[Proj]) -> Vec<SideRow> {
    let mut rows: Vec<SideRow> = model
        .iter()
        .flat_map(|p| p.sessions().map(move |s| (p, s)))
        .map(|(p, s)| {
            let info = s.native_term.and_then(|t| app.term_info(t));
            // A chat goes by its title, even once it has a terminal.
            let name = if matches!(s.key.key, SessionKey::Conversation(_)) {
                s.name.clone()
            } else {
                display_name(info, &s.name)
            };
            let failed = super::status_mark::failed(
                info.is_some_and(|i| i.exit.is_some()),
                s.status,
                s.check.as_ref(),
            );
            let subs_open = app.screen.subs_opened.contains(&s.key);
            let (subs, subs_done) = info
                .filter(|_| app.cfg.ui.subagent_count)
                .map(|i| {
                    let now = super::now_secs();
                    let done = session_subagents(i, now, false).1;
                    let rows = session_subagents(i, now, subs_open)
                        .0
                        .into_iter()
                        .map(|a| SubRow {
                            id: a.id.clone(),
                            name: a.name.clone(),
                            state: sub_state(a.state),
                        })
                        .collect();
                    (rows, done)
                })
                .unwrap_or_default();
            SideRow {
                key: s.key,
                term: s.native_term,
                name,
                project: p.name.clone(),
                branch: info.and_then(|i| i.branch.clone()).unwrap_or_default(),
                pr: info.and_then(|i| i.pr.as_ref()).map(|p| (p.headline(), p.tone())),
                state: State::of(s.status, failed, s.down),
                age: info.filter(|i| i.since > 0).map(|i| super::now_secs().saturating_sub(i.since)),
                agent_name: info.and_then(|i| i.agent.as_deref()).map(capitalised).unwrap_or_default(),
                linked: info.is_some_and(|i| i.linked),
                limited_until: info.and_then(|i| i.resume_at).filter(|at| *at > super::now_secs()),
                agent: s.is_agent,
                process: info.map_or(String::new(), |i| i.process.clone()),
                machine: app.machine_label_of(s.key.machine),
                place_machine: true,
                starter: None,
                starter_key: None,
                lead: None,
                helper_line: None,
                helpers: Helpers::default(),
                subs,
                subs_done,
                subs_open,
                hidden: false,
                order: (
                    s.native_term.map_or(u64::MAX, |t| u64::from(t.term)),
                    s.key.machine,
                ),
            }
        })
        .collect();
    rows.sort_by_key(|r| (!r.agent, r.order, r.key));
    mark_helpers(app, &mut rows);
    // A shell in another session's tab is that session's while the session is a row; otherwise it is a row of its own.
    let listed = super::project_tree::listed_in_sidebar(&rows.iter().map(|r| r.key).collect::<Vec<_>>(), &owned_shells(app, &rows));
    rows.retain(|r| listed.contains(&r.key));
    rows
}

/// The shells each session owns: a shell the daemon keeps in that session's tab (`TermInfo::tab_of`). An agent is never
/// owned, so it always has a row.
fn owned_shells(app: &App, rows: &[SideRow]) -> HashMap<ClientSession, Vec<ClientSession>> {
    let mut owned: HashMap<ClientSession, Vec<ClientSession>> = HashMap::new();
    for row in rows.iter().filter(|r| !r.agent) {
        let Some(owner) = row.term.and_then(|t| app.term_info(t)).and_then(|i| i.tab_of) else {
            continue;
        };
        let owner = app.session_key(ClientTerm::on(row.key.machine, owner));
        if owner != row.key {
            owned.entry(owner).or_default().push(row.key);
        }
    }
    owned
}

/// Who started whom: each helper's starter by name, and each starter's count of helpers. A session is a helper only
/// while the pane that started it is still in its machine's list, the rule `App::is_helper` alerts by.
fn mark_helpers(app: &App, rows: &mut [SideRow]) {
    /// A pane that started a helper, or the row of the chat that did (ADR 0016).
    enum By {
        Pane(ClientTerm),
        Chat(ClientSession),
    }
    let starters: Vec<Option<By>> = rows
        .iter()
        .map(|row| {
            let term = row.term?;
            let info = app.term_info(term)?;
            if let Some(chat) = info.started_by_chat {
                // A chat that is no longer listed started nothing that is still its.
                let key = ClientSession::on(term.machine, SessionKey::Conversation(chat));
                return rows.iter().any(|row| row.key == key).then_some(By::Chat(key));
            }
            let by = ClientTerm { machine: term.machine, term: info.started_by? };
            app.term_info(by).map(|_| By::Pane(by))
        })
        .collect();
    for (helper, by) in starters.into_iter().enumerate() {
        let Some(by) = by else { continue };
        let needs = rows[helper].state == State::Needs;
        let working = rows[helper].state == State::Working;
        let starter = rows.iter_mut().find(|row| match &by {
            By::Pane(term) => row.term == Some(*term),
            By::Chat(key) => row.key == *key,
        });
        let name = match (starter, &by) {
            (Some(starter), _) => {
                starter.helpers.total += 1;
                starter.helpers.needs += usize::from(needs);
                starter.helpers.working += usize::from(working);
                let (key, name) = (starter.key, starter.name.clone());
                rows[helper].starter_key = Some(key);
                name
            }
            // A starter that is put away has no row, and is still named.
            (None, By::Pane(term)) => display_name(app.term_info(*term), &format!("session {}", term.term)),
            (None, By::Chat(_)) => continue,
        };
        rows[helper].starter = Some(name);
    }
}

/// How the rows within a group are ordered (`Saved.side_sort`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SortBy {
    Recent,
    Oldest,
    Name,
}

impl SortBy {
    pub(super) fn of(saved: &str) -> SortBy {
        match saved {
            "oldest" => SortBy::Oldest,
            "az" => SortBy::Name,
            _ => SortBy::Recent,
        }
    }

    /// Orders sessions by their own rows; the helpers under each keep the order they were made in.
    fn sort(self, nodes: &mut [SideNode]) {
        match self {
            // Newest change first; a row with no age last.
            SortBy::Recent => nodes.sort_by_key(|n| (n.lead.age.is_none(), n.lead.age, n.lead.order, n.lead.key)),
            SortBy::Oldest => nodes.sort_by_key(|n| (n.lead.age.is_none(), std::cmp::Reverse(n.lead.age), n.lead.order, n.lead.key)),
            SortBy::Name => nodes.sort_by_key(|n| (n.lead.name.to_lowercase(), n.lead.order, n.lead.key)),
        }
    }
}

/// A session with the helpers listed under it.
#[derive(Debug, Clone)]
pub(super) struct SideNode {
    pub(super) lead: SideRow,
    helpers: Vec<SideRow>,
}

impl SideNode {
    /// The group the session and its helpers sit in: the most urgent of theirs, so a helper that needs you is never
    /// listed under Idle with the session that started it.
    fn group(&self) -> usize {
        self.helpers.iter().map(SideRow::group).fold(self.lead.group(), usize::min)
    }

    pub(super) fn into_rows(self) -> impl Iterator<Item = SideRow> {
        std::iter::once(self.lead).chain(self.helpers)
    }
}

/// `rows` (in the order they were made) as sessions with their helpers under them. A helper sits under the session at
/// the top of its starters, while that session is listed; otherwise it is a session of its own, so no row is ever lost.
/// `folded` are the sessions whose helpers are folded away.
pub(super) fn nest_helpers(rows: Vec<SideRow>, folded: &HashSet<ClientSession>) -> Vec<SideNode> {
    let starter_of: HashMap<ClientSession, ClientSession> =
        rows.iter().filter_map(|r| Some((r.key, r.starter_key?))).collect();
    let lead_of = |key: ClientSession| {
        let mut lead = None;
        let mut at = key;
        for _ in 0..MAX_STARTER_DEPTH {
            match starter_of.get(&at) {
                Some(starter) if *starter != key => {
                    lead = Some(*starter);
                    at = *starter;
                }
                _ => break,
            }
        }
        lead
    };
    let mut leads: Vec<SideRow> = Vec::new();
    let mut under: HashMap<ClientSession, Vec<SideRow>> = HashMap::new();
    for row in rows {
        match lead_of(row.key) {
            Some(lead) => under.entry(lead).or_default().push(row),
            None => leads.push(row),
        }
    }
    let mut nodes: Vec<SideNode> = leads
        .into_iter()
        .map(|mut lead| {
            let mut helpers = under.remove(&lead.key).unwrap_or_default();
            for helper in &mut helpers {
                helper.lead = Some(lead.key);
            }
            if !helpers.is_empty() {
                lead.helper_line = Some(HelperLine::of(&helpers, folded.contains(&lead.key)));
            }
            SideNode { lead, helpers }
        })
        .collect();
    // Starters that start each other have no session at the top: each is listed as its own.
    let mut orphans: Vec<SideRow> = under.into_values().flatten().collect();
    orphans.sort_by_key(|r| (!r.agent, r.order, r.key));
    nodes.extend(orphans.into_iter().map(|lead| SideNode { lead, helpers: Vec::new() }));
    nodes
}

/// What the sidebar shows once the filter has had its say.
pub(super) struct SideModel {
    pub machines: Vec<MachineSection>,
    pub filtering: bool,
}

impl SideModel {
    pub fn build(app: &App, model: &[Proj]) -> SideModel {
        let query = app.screen.filter.trim().to_lowercase();
        let sort = SortBy::of(&app.screen.saved.side_sort);
        let grouping = app.screen.saved.grouping();
        if grouping == Grouping::Project {
            let machines = super::side_projects::by_project(app, model, side_rows(app, model), &query);
            return SideModel { machines, filtering: !query.is_empty() || app.screen.side_filter.is_on() };
        }
        let rows: Vec<SideRow> = side_rows(app, model).into_iter().filter(|r| r.matches(&query)).collect();
        // A filter shows every match, whatever is folded.
        let none = HashSet::new();
        let folded = if query.is_empty() { &app.screen.helpers_folded } else { &none };
        let nodes = nest_helpers(rows, folded);
        let sections = if grouping == Grouping::Machine {
            Self::by_machine(app, nodes)
        } else {
            Self::by_status(nodes)
        };
        let machines = sections
            .into_iter()
            .filter(|(_, nodes)| query.is_empty() || !nodes.is_empty())
            .map(|(mut m, mut nodes)| {
                // Within a group the sessions follow the sort; by machine they are in status order first.
                nodes.sort_by_key(|n| if m.status_group { 0 } else { n.group() });
                for group in nodes.chunk_by_mut(|a, b| a.group() == b.group() || m.status_group) {
                    sort.sort(group);
                }
                m.rows = nodes.into_iter().flat_map(SideNode::into_rows).collect();
                // A closed heading hides its sessions, and a folded helper line its helpers; a filter shows every match.
                if query.is_empty() {
                    m.folded = app.screen.saved.closed.contains(&machine_fold_key(&m.label));
                    let folded: HashSet<ClientSession> =
                        m.rows.iter().filter(|r| r.helper_line.is_some_and(|l| l.folded)).map(|r| r.key).collect();
                    for r in &mut m.rows {
                        r.hidden = m.folded || r.lead.is_some_and(|lead| folded.contains(&lead));
                    }
                }
                m
            })
            .collect();
        SideModel { machines, filtering: !query.is_empty() }
    }

    fn by_status(nodes: Vec<SideNode>) -> Vec<(MachineSection, Vec<SideNode>)> {
        let mut groups: Vec<Vec<SideNode>> = GROUPS.iter().map(|_| Vec::new()).collect();
        for node in nodes {
            groups[node.group()].push(node);
        }
        GROUPS
            .iter()
            .zip(groups)
            .map(|(label, nodes)| {
                let section = MachineSection {
                    id: MachineId::LOCAL,
                    status_group: true,
                    label: (*label).to_string(),
                    down: false,
                    fix: None,
                    folded: false,
                    rows: Vec::new(),
                    projects: Vec::new(),
                    headless: false,
                };
                (section, nodes)
            })
            .filter(|(_, nodes)| !nodes.is_empty())
            .collect()
    }

    fn by_machine(app: &App, nodes: Vec<SideNode>) -> Vec<(MachineSection, Vec<SideNode>)> {
        let mut nodes = nodes;
        app.machines()
            .into_iter()
            .map(|m| {
                let (here, rest): (Vec<SideNode>, Vec<SideNode>) = nodes.drain(..).partition(|n| n.lead.key.machine == m.id);
                nodes = rest;
                let section = MachineSection {
                    id: m.id,
                    status_group: false,
                    label: if m.id == MachineId::LOCAL {
                        THIS_COMPUTER.to_string()
                    } else {
                        app.machine_label_of(m.id)
                    },
                    down: app.machine_down(m.id),
                    fix: app.machine_fix(m.id),
                    folded: false,
                    rows: Vec::new(),
                    projects: Vec::new(),
                    headless: false,
                };
                (section, here)
            })
            .collect()
    }

    /// Every row the cursor can rest on, top to bottom.
    pub fn items(&self) -> Vec<SideItem> {
        self.machines
            .iter()
            .flat_map(|m| m.rows.iter().filter(|r| !r.hidden))
            .map(|r| SideItem::Sess(r.key))
            .collect()
    }
}

impl App {
    /// `Space` on a sidebar row: fold the helpers under it, or bring them back. On a helper it folds the ones it sits
    /// among, and the cursor goes to the session they are under. False when the row has no helpers to fold.
    pub(in crate::client) fn fold_cursor_helpers(&mut self) -> bool {
        let Some(cursor) = self.screen.cursor else {
            return false;
        };
        let model = self.screen_model();
        let sm = SideModel::build(self, &model);
        let Some(row) = sm.machines.iter().flat_map(|m| &m.rows).find(|r| r.key == cursor) else {
            return false;
        };
        let lead = match (row.lead, row.helper_line) {
            (Some(lead), _) => lead,
            (None, Some(_)) => cursor,
            (None, None) => return false,
        };
        self.toggle_helpers(lead);
        if lead != cursor {
            self.screen_side_set(SideItem::Sess(lead));
        }
        true
    }

    /// Fold the helpers under `lead` in the sidebar, or bring them back.
    pub(in crate::client) fn toggle_helpers(&mut self, lead: ClientSession) {
        if !self.screen.helpers_folded.remove(&lead) {
            self.screen.helpers_folded.insert(lead);
        }
        self.dirty = true;
    }
}

/// The sessions as the sidebar lists them, top to bottom.
pub(in crate::client) fn side_keys(app: &App, model: &[Proj]) -> Vec<ClientSession> {
    SideModel::build(app, model)
        .machines
        .iter()
        .flat_map(|m| m.rows.iter().filter(|r| !r.hidden).map(|r| r.key))
        .collect()
}

/// `▲` at a list's top when rows are scrolled off above, `▼` at its bottom when more are below,
/// in column `x`.
pub(super) fn scroll_marks(buf: &mut Buffer, x: u16, (top, rows_h): (u16, u16), more: (bool, bool), st: Style) {
    if more.0 {
        put(buf, x, top, &[seg("▲", st)], x + 1);
    }
    if more.1 {
        put(
            buf,
            x,
            top + rows_h.saturating_sub(1),
            &[seg("▼", st)],
            x + 1,
        );
    }
}

/// Which rows of a list show: the first one, and how many fit. The row `want` is kept in view
/// when `follow` is set, otherwise the wheel's scroll stands.
pub(super) fn window(heights: &[u16], scroll: usize, want: Option<usize>, room: u16) -> (usize, usize) {
    let mut first = scroll.min(heights.len().saturating_sub(1));
    if let Some(w) = want.filter(|w| *w < heights.len()) {
        if w < first {
            first = w;
        }
        while first < w && heights[first..=w].iter().sum::<u16>() > room {
            first += 1;
        }
    }
    // Scrolled past the point where the end of the list is already in view.
    while first > 0 && heights[first - 1..].iter().sum::<u16>() <= room {
        first -= 1;
    }
    let mut used = 0;
    let mut shown = 0;
    for h in &heights[first..] {
        if used + h > room {
            break;
        }
        used += h;
        shown += 1;
    }
    (first, shown)
}

/// One block of the list: a heading (a machine's or a status group's), a session with its subagents, the line that
/// counts and folds the helpers of the session above it, or the blank line between two groups.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Block {
    Machine(usize),
    /// A project's heading: its machine's section, and its place among the section's projects.
    Project(usize, usize),
    Session(usize, usize),
    Helpers(usize, usize),
    Gap,
}

/// The session open in the workspace, which shows its subagents one per row.
fn open_session(app: &App) -> Option<ClientSession> {
    app.focused().map(|id| app.session_key(id))
}

fn block_h(sm: &SideModel, b: Block, open: Option<ClientSession>) -> u16 {
    match b {
        Block::Machine(_) | Block::Project(..) | Block::Helpers(..) | Block::Gap => 1,
        Block::Session(mi, ri) => {
            let r = &sm.machines[mi].rows[ri];
            let open = Some(r.key) == open;
            session_h(open) + subs_h(r, open)
        }
    }
}

/// The lines a session's subagents take under it.
fn subs_h(r: &SideRow, open: bool) -> u16 {
    let rows = match r.subs.len() {
        0 => 0,
        n if open => n as u16,
        _ => 1,
    };
    rows + u16::from(open && r.subs_done > 0)
}

/// `word` with its first letter in capitals, for a label.
pub(super) fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

fn blocks(sm: &SideModel) -> Vec<Block> {
    let mut out = Vec::new();
    let rows = |out: &mut Vec<Block>, mi: usize, range: std::ops::Range<usize>| {
        for ri in range {
            let row = &sm.machines[mi].rows[ri];
            if !row.hidden {
                out.push(Block::Session(mi, ri));
                if row.helper_line.is_some() {
                    out.push(Block::Helpers(mi, ri));
                }
            }
        }
    };
    for (mi, m) in sm.machines.iter().enumerate() {
        if !m.headless {
            if mi > 0 {
                out.push(Block::Gap);
            }
            out.push(Block::Machine(mi));
            if m.folded {
                continue;
            }
        }
        if m.projects.is_empty() {
            rows(&mut out, mi, 0..m.rows.len());
        }
        for (pi, head) in m.projects.iter().enumerate() {
            out.push(Block::Project(mi, pi));
            if !head.folded {
                rows(&mut out, mi, head.at..head.at + head.len);
            }
        }
    }
    out
}

/// The key a heading's fold is kept under in the saved state.
pub(super) fn machine_fold_key(label: &str) -> String {
    format!("m:{label}")
}

/// The sidebar: its frame, the header, the sessions by group and the footer.
pub(in crate::client) fn draw_side(
    app: &mut App,
    buf: &mut Buffer,
    r: Rect,
    model: &[Proj],
    t: &Theme,
) {
    let focused = side_focused(app);
    let mut c = Card::new(t, "");
    if focused {
        c = c.lit(t.text);
    }
    let inside = card(app, buf, r, &c, t);
    fill(buf, inside, t.bg);
    app.screen.side_rect = r;
    hit(app, r, ScreenHit::SideFocus);
    if r.width < 12 || r.height < 7 {
        return;
    }
    draw_header(app, buf, r, t);
    draw_foot(app, buf, r, t);
    let sm = SideModel::build(app, model);
    let open = open_session(app);
    app.screen.side_items = sm.items();
    app.screen.visible = sm
        .machines
        .iter()
        .flat_map(|m| m.rows.iter().filter(|x| !x.hidden).map(|x| x.key))
        .collect();
    app.screen.row_y.clear();
    app.screen.sub_rows.clear();
    app.screen.sub_ids.clear();
    app.screen.fold_keys.clear();
    app.screen.project_heads.clear();
    // Every session the panes of this view show, so a split's other panes are marked in the list as well as the focused one.
    app.screen.in_view = app.panes.iter().map(|(term, _)| app.session_key(*term)).collect();
    let top = r.y + 3;
    let bottom = r.bottom().saturating_sub(3);
    draw_list(app, buf, r, (top, bottom), &sm, open, t);
    app.screen.follow = false;
}

/// Whether an update is on offer or waits for a restart: the `menu` button and the rail carry a mark.
fn update_waits(app: &App) -> bool {
    app.update_available.is_some() || app.restart_needed()
}

/// The update mark: a square, or a dot when corners are round.
fn update_mark(app: &App) -> &'static str {
    if Look::of(&app.cfg.ui).caps { UPDATE_DOT } else { UPDATE_SQUARE }
}

/// The sidebar collapsed to a narrow column: `»` opens it again, then search and a new chat, one mark per session
/// with a short rule between groups, and `≡` (the menu, with the update mark) at the bottom.
pub(in crate::client) fn draw_rail(app: &mut App, buf: &mut Buffer, r: Rect, model: &[Proj], t: &Theme) {
    let inside = card(app, buf, r, &Card::new(t, ""), t);
    fill(buf, inside, t.bg);
    if r.width < 5 || r.height < 9 {
        return;
    }
    let right = app.cfg.ui.sidebar_position == "right";
    let x = r.x + r.width / 2;
    let button = |app: &mut App, buf: &mut Buffer, y: u16, text: &str, target: ScreenHit| {
        put(buf, x, y, &[seg(text, Style::default().fg(t.muted).bg(t.bg))], x + 1);
        hit(app, Rect { x: r.x + 1, y, width: r.width.saturating_sub(2), height: 1 }, target);
    };
    button(app, buf, r.y + 1, if right { HIDE } else { SHOW }, ScreenHit::ExpandSidebar);
    button(app, buf, r.y + 2, SEARCH, ScreenHit::SidebarSearch);
    button(app, buf, r.y + 3, NEW, ScreenHit::NewMenu);
    app.screen.new_at = (x, r.y + 4);
    let foot = r.bottom().saturating_sub(2);
    button(app, buf, foot, FILTER, ScreenHit::Actions);
    if update_waits(app) {
        put(buf, x + 1, foot, &[seg(update_mark(app), Style::default().fg(t.accent).bg(t.bg))], x + 2);
    }
    app.screen.release_in_side = update_waits(app);
    let open = open_session(app);
    let sm = SideModel::build(app, model);
    let mut y = r.y + 5;
    for (gi, m) in sm.machines.iter().enumerate() {
        if gi > 0 {
            put(buf, x, y, &[seg("─", Style::default().fg(t.line).bg(t.bg))], x + 1);
            y += 1;
        }
        for row in &m.rows {
            if y + 1 >= foot {
                return;
            }
            let ground = if Some(row.key) == open { t.sel_bg() } else { t.bg };
            let line = Rect { x: r.x + 1, y, width: r.width.saturating_sub(2), height: 1 };
            fill(buf, line, ground);
            let mark = app.state_mark(row.state, t);
            put(buf, x, y, &[seg(mark.glyph, Style::default().fg(mark.color).bg(ground).add_modifier(Modifier::BOLD))], x + 2);
            hit(app, line, ScreenHit::Session(row.key));
            y += 1;
        }
    }
}

/// The header, inside the frame's top: the name and how the list is grouped at the left, and the buttons for search,
/// a new chat, the group menu and collapse at the right.
fn draw_header(app: &mut App, buf: &mut Buffer, r: Rect, t: &Theme) {
    let y = r.y + 1;
    let base = Style::default().bg(t.bg);
    let end = r.right().saturating_sub(2);
    let grouping = app.screen.saved.grouping();
    let mut how = grouping.saved().to_string();
    let sort = if grouping == Grouping::Project { app.screen.saved.project_sort.as_str() } else { app.screen.saved.side_sort.as_str() };
    match sort {
        "oldest" => how.push_str(" · oldest"),
        "az" => how.push_str(" · a–z"),
        "name" => how.push_str(" · a–z"),
        "machine" => how.push_str(" · by machine"),
        _ => {}
    }
    // Narrowed, it says to what: the grouping is not news, and the header has little room.
    if let Some(only) = super::side_projects::filter_word(app) {
        how = format!("only {only}");
    }
    // Each button is a glyph with a cell either side to click.
    let buttons = [(HIDE, ScreenHit::CollapseSidebar), (FILTER, ScreenHit::GroupFolders), (NEW, ScreenHit::NewMenu), (SEARCH, ScreenHit::SidebarSearch)];
    // The grouping words give way to the buttons rather than run under them.
    let room = end.saturating_sub(3 * buttons.len() as u16);
    put(buf, r.x + 2, y, &[seg(TITLE, base.fg(t.strong).add_modifier(Modifier::BOLD)), seg(format!(" {how}"), base.fg(t.muted))], room);
    let mut x = end;
    for (text, target) in buttons {
        x = x.saturating_sub(3);
        put(buf, x + 1, y, &[seg(text, base.fg(t.muted))], x + 2);
        hit(app, Rect { x, y, width: 3, height: 1 }, target);
        match target {
            ScreenHit::NewMenu => app.screen.new_at = (x, y + 1),
            ScreenHit::GroupFolders => app.screen.group_at = (x, y + 1),
            _ => {}
        }
    }
}

/// The footer: a rule, then `menu` (with the update mark) at the left and `? keys` at the right.
fn draw_foot(app: &mut App, buf: &mut Buffer, r: Rect, t: &Theme) {
    let rule = r.bottom().saturating_sub(3);
    let y = r.bottom().saturating_sub(2);
    let base = Style::default().bg(t.bg);
    let end = r.right().saturating_sub(2);
    put(buf, r.x + 1, rule, &[seg("─".repeat(r.width.saturating_sub(2) as usize), base.fg(t.line))], r.right().saturating_sub(1));
    let x = r.x + 2;
    let mut menu = vec![seg(MENU, base.fg(t.text))];
    if update_waits(app) {
        menu.push(seg(update_mark(app), base.fg(t.accent)));
    }
    let after = put(buf, x, y, &menu, end);
    hit(app, Rect { x, y, width: after.saturating_sub(x).max(1), height: 1 }, ScreenHit::Actions);
    let kw = KEYS.chars().count() as u16;
    let kx = end.saturating_sub(kw);
    // A build that is not a clean release says which it is, between `menu` and `? keys`, so a stale one shows.
    let note = build_note();
    let note = note.trim();
    if !note.is_empty() {
        let nw = note.width() as u16;
        let nx = after + 2;
        if nx + nw < kx {
            put(buf, nx, y, &[seg(note, base.fg(t.muted))], kx);
        }
    }
    if kx > after + 1 {
        put(buf, kx, y, &[seg(KEYS, base.fg(t.muted))], end);
        hit(app, Rect { x: kx, y, width: kw, height: 1 }, ScreenHit::SidebarKeys);
    }
    app.screen.release_in_side = update_waits(app);
}

/// ` abc1234* 12m` for a build that is not a clean release: the commit, `*` for uncommitted
/// changes and how long ago it was built. Empty for a release, and in tests.
pub(in crate::client) fn build_note() -> String {
    let build = env!("APP_BUILD");
    if build.is_empty() || cfg!(test) {
        return String::new();
    }
    let built: u64 = env!("APP_BUILT_UNIX").parse().unwrap_or(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let minutes = now.saturating_sub(built) / 60;
    let age = if minutes < 60 { format!("{minutes}m") } else { format!("{}h", minutes / 60) };
    format!(" {build} {age}")
}

/// The block the cursor, or failing that the open session, sits in.
fn wanted_block(app: &App, sm: &SideModel, list: &[Block]) -> Option<usize> {
    let key = app
        .screen
        .cursor
        .filter(|_| side_focused(app))
        .or_else(|| open_session(app))?;
    list.iter().position(|b| {
        matches!(*b, Block::Session(mi, ri) if sm.machines[mi].rows[ri].key == key)
    })
}

#[allow(clippy::too_many_arguments)]
fn draw_list(
    app: &mut App,
    buf: &mut Buffer,
    r: Rect,
    (top, bottom): (u16, u16),
    sm: &SideModel,
    open: Option<ClientSession>,
    t: &Theme,
) {
    let room = bottom.saturating_sub(top);
    if room == 0 {
        return;
    }
    if sm.machines.is_empty() {
        let msg = if sm.filtering { "no match" } else { "no sessions yet" };
        put(
            buf,
            r.x + NAME_X,
            top,
            &[seg(msg, Style::default().fg(t.muted).bg(t.bg))],
            r.right().saturating_sub(1),
        );
        return;
    }
    let list = blocks(sm);
    let heights: Vec<u16> = list.iter().map(|b| block_h(sm, *b, open)).collect();
    let want = if app.screen.follow || side_focused(app) {
        wanted_block(app, sm, &list)
    } else {
        None
    };
    let (first, shown) = window(&heights, app.screen.side_scroll as usize, want, room);
    app.screen.side_scroll = first as u16;
    let mut y = top;
    for (b, h) in list.iter().zip(&heights).skip(first).take(shown) {
        match *b {
            Block::Machine(mi) => {
                let machine = &sm.machines[mi];
                if machine.status_group {
                    draw_status_head(app, buf, r, y, machine, t);
                } else {
                    draw_machine(app, buf, r, y, machine, t);
                }
            }
            Block::Session(mi, ri) => {
                let row = &sm.machines[mi].rows[ri];
                draw_session(app, buf, r, y, row, Some(row.key) == open, t);
            }
            Block::Project(mi, pi) => super::side_projects::draw_project_head(app, buf, r, y, &sm.machines[mi].projects[pi], t),
            Block::Helpers(mi, ri) => draw_helper_line(app, buf, r, y, &sm.machines[mi].rows[ri], t),
            Block::Gap => {}
        }
        y += h;
    }
    scroll_marks(
        buf,
        r.right().saturating_sub(2),
        (top, room),
        (first > 0, first + shown < list.len()),
        Style::default().bg(t.bg).fg(t.muted),
    );
}

/// A status group's heading: its name in bold and the number of sessions under it. A click folds the group.
fn draw_status_head(app: &mut App, buf: &mut Buffer, r: Rect, y: u16, m: &MachineSection, t: &Theme) {
    let x = r.x + 2;
    let end = r.right().saturating_sub(2);
    let base = Style::default().bg(t.bg);
    put(
        buf,
        x,
        y,
        &[
            seg(m.label.clone(), base.fg(t.muted).add_modifier(Modifier::BOLD)),
            seg(format!(" {}", m.rows.len()), base.fg(t.muted)),
        ],
        end,
    );
    app.screen.fold_keys.push(machine_fold_key(&m.label));
    let n = app.screen.fold_keys.len() - 1;
    hit(app, Rect { x: r.x + 1, y, width: r.width.saturating_sub(2), height: 1 }, ScreenHit::Fold(n));
}

/// A machine heading: its name chip with the number of sessions, a `+` chip that starts a shell
/// there at once (` install ` or ` update ` instead while the app there needs it), and the
/// connection dot at the right.
pub(super) fn draw_machine(app: &mut App, buf: &mut Buffer, r: Rect, y: u16, m: &MachineSection, t: &Theme) {
    let x = r.x + 1;
    let end = r.right().saturating_sub(1);
    hit(app, Rect { x, y, width: end.saturating_sub(x), height: 1 }, ScreenHit::MachineHead(m.id));
    let name = chip(app, &m.label, Chip::Title { focused: false }, t.bg, t);
    // The count sits inside the chip, quieter than the name.
    let mut segs = vec![seg(format!("{} ", if m.folded { FOLDED } else { OPEN }), Style::default().fg(t.accent).bg(t.bg))];
    segs.extend(name);
    let count = Style::default().fg(t.muted).bg(t.btn);
    if let Some(last) = segs.pop() {
        segs.push(seg(format!(" {}", m.rows.len()), count));
        segs.push(last);
    }
    let after = put(buf, x, y, &segs, end.saturating_sub(4));
    // The arrow and the name fold the machine; the rest of the row keeps what a click on it did.
    app.screen.fold_keys.push(machine_fold_key(&m.label));
    let n = app.screen.fold_keys.len() - 1;
    hit(app, Rect { x, y, width: after.saturating_sub(x), height: 1 }, ScreenHit::FoldMachine(n, m.id));
    let (text, act) = match m.fix {
        Some(fix) => (capitalised(fix.verb()), ScreenHit::MachineFix(m.id)),
        None => ("+".to_string(), ScreenHit::MachinePlus(m.id)),
    };
    let plus = chip(app, &text, Chip::Action, t.bg, t);
    let pw = segs_width(&plus);
    let px = after + 1;
    if px + pw < end.saturating_sub(2) {
        put(buf, px, y, &plus, end);
        hit(app, Rect { x: px, y, width: pw, height: 1 }, act);
    }
    let (dot, colour) = if m.down {
        (RECONNECTING_MARK, t.idle)
    } else {
        (ONLINE_DOT, t.done)
    };
    let dx = end.saturating_sub(2);
    put(buf, dx, y, &[seg(dot, Style::default().fg(colour).bg(t.bg))], dx + 1);
}

/// The colour a pull request's headline takes. Not `blocked`: that one means the agent needs you.
fn pr_colour(tone: PrTone, t: &Theme) -> Color {
    match tone {
        PrTone::Bad => t.err,
        PrTone::Good => t.done,
        PrTone::Waiting => t.working,
        PrTone::Plain => t.muted,
    }
}

/// `limited 16:30`: the session hit its plan limit, and the local time it goes on; with the
/// weekday (`limited Thu 16:30`) when that is not today, since a weekly limit resets days away.
fn limited_note(resume_at: u64, now: u64) -> String {
    use crate::clock::{local_day, local_hm, local_weekday};
    let time = local_hm(resume_at);
    if local_day(resume_at) == local_day(now) {
        format!("limited {time}")
    } else {
        format!("limited {} {time}", local_weekday(resume_at))
    }
}

/// One session: its mark, name and age, the project and branch under it, and for the open session a line saying
/// what it is doing; then its subagents.
/// The cursor in a name being typed.
const CURSOR: &str = "▏";

/// The last `max` columns of `text`, so what is being typed stays in view.
fn tail(text: &str, max: usize) -> String {
    let mut kept: Vec<char> = Vec::new();
    let mut width = 0;
    for c in text.chars().rev() {
        let w = c.to_string().width();
        if width + w > max {
            break;
        }
        width += w;
        kept.push(c);
    }
    kept.into_iter().rev().collect()
}

/// What is typed over this row's name while it is renamed in place (the row shows it with a cursor, `Enter` saves).
fn typing_name(app: &App, row: &SideRow) -> Option<String> {
    use crate::client::PromptKind;
    let Mode::Prompt { kind, input } = &app.mode else {
        return None;
    };
    let mine = match kind {
        PromptKind::RenamePane(t) => row.term == Some(*t),
        PromptKind::RenameConversation(id) => {
            let of_term = row.term.and_then(|t| app.term_info(t)).and_then(|i| i.conversation_id);
            matches!(row.key.key, SessionKey::Conversation(c) if c == *id) || of_term == Some(*id)
        }
        _ => false,
    };
    mine.then(|| input.clone())
}

/// A rename is typed on the sidebar's row, so it asks for no box of its own.
pub(in crate::client) fn renames_in_place(app: &App) -> bool {
    use crate::client::PromptKind;
    matches!(&app.mode, Mode::Prompt { kind: PromptKind::RenamePane(_) | PromptKind::RenameConversation(_), .. })
        && app.screen.side_rect.width > 0
}

fn draw_session(app: &mut App, buf: &mut Buffer, r: Rect, y: u16, row: &SideRow, open: bool, t: &Theme) {
    let height = session_h(open);
    let picked = side_focused(app) && app.screen.cursor == Some(row.key);
    let ground = if picked || open { t.sel_bg() } else { t.bg };
    let lines = Rect { x: r.x + 1, y, width: r.width.saturating_sub(2), height };
    fill(buf, lines, ground);
    let base = Style::default().bg(ground);
    let end = r.right().saturating_sub(2);
    if open {
        for dy in 0..height {
            put(buf, r.x + BAR_X, y + dy, &[seg("▎", base.fg(t.strong))], r.x + BAR_X + 1);
        }
    } else if app.screen.in_view.contains(&row.key) {
        // Shown in another pane of this view: the same bar, quieter, so every pane of a split is marked.
        for dy in 0..height {
            put(buf, r.x + BAR_X, y + dy, &[seg("▎", base.fg(t.muted))], r.x + BAR_X + 1);
        }
    }
    // A helper is set in under the session that started it.
    let indent = indent_of(row);
    let (mark_x, name_x) = (r.x + MARK_X + indent, r.x + NAME_X + indent);
    let mark = app.state_mark(row.state, t);
    put(
        buf,
        mark_x,
        y,
        &[seg(mark.glyph, base.fg(mark.color).add_modifier(Modifier::BOLD))],
        // The room before the name: a spinner may be two cells (the Bars frames), and clipping it to one showed two bars, not three.
        name_x,
    );
    let age = row.age.map(age_label).unwrap_or_default();
    let age_w = age.width() as u16;
    let name_style = if row.busy() {
        base.fg(t.strong).add_modifier(Modifier::BOLD)
    } else if row.state == State::Unknown {
        base.fg(t.idle)
    } else {
        base.fg(t.text)
    };
    let mut room = end.saturating_sub(name_x + age_w + 1) as usize;
    let typing = typing_name(app, row);
    // A name being typed keeps the whole line, and helpers listed under the row are counted on their own line.
    if let Some(note) = row.helpers.note(room).filter(|_| typing.is_none() && row.helper_line.is_none()) {
        let note_w = note.width() as u16;
        let colour = if row.helpers.needs > 0 { t.blocked } else { t.muted };
        let right = end.saturating_sub(if age_w > 0 { age_w + 1 } else { 0 });
        put(buf, right.saturating_sub(note_w), y, &[seg(note, base.fg(colour))], right);
        room = room.saturating_sub(note_w as usize + 1);
    }
    match typing {
        Some(typed) => {
            let shown = tail(&typed, room.saturating_sub(1));
            put(buf, name_x, y, &[seg(format!("{shown}{CURSOR}"), base.fg(t.strong).add_modifier(Modifier::BOLD))], end)
        }
        None => put(buf, name_x, y, &[seg(truncate(&row.name, room.max(1)), name_style)], end),
    };
    if age_w > 0 {
        put(buf, end.saturating_sub(age_w), y, &[seg(age, base.fg(t.muted))], end);
    }

    // `project / branch`, a `⑂` for a worktree of its own and the machine when it is not this one; then a plan limit and
    // the pull request, when there are any.
    let mut place = row.project.clone();
    if !row.branch.is_empty() {
        if !place.is_empty() {
            place.push_str(" / ");
        }
        place.push_str(&row.branch);
    }
    if row.linked {
        place.push_str(" ⑂");
    }
    if row.key.machine != MachineId::LOCAL && row.place_machine {
        place.push_str(" · ");
        place.push_str(&row.machine);
    }
    let mut line = Vec::new();
    // Under its starter the row's place says who started it; elsewhere (its starter put away) the line does.
    if let Some(starter) = row.starter.as_ref().filter(|_| row.lead.is_none()) {
        line.push(seg(format!("{STARTED_BY} {}  ", truncate(starter, STARTER_NAME_MAX)), base.fg(t.muted)));
    }
    line.push(seg(place, base.fg(t.muted)));
    let limited = row.limited_until.map(|at| seg(limited_note(at, super::now_secs()), base.fg(t.blocked)));
    let pr = row.pr.as_ref().map(|(text, tone)| seg(text.clone(), base.fg(pr_colour(*tone, t))));
    for note in limited.into_iter().chain(pr) {
        line.push(seg("  ", base));
        line.push(note);
    }
    put_cut(buf, name_x, y + 1, line, end);
    if open {
        let machine = if row.key.machine == MachineId::LOCAL { THIS_COMPUTER.to_lowercase() } else { row.machine.clone() };
        let who = if row.agent_name.is_empty() { machine } else { format!("{} · {machine}", row.agent_name) };
        put_cut(buf, name_x, y + 2, vec![seg(format!("{who} · {}", row.doing()), base.fg(t.muted))], end);
    }
    if let Some(term) = row.term {
        app.screen.row_y.insert(term, y);
    }
    hit(app, lines, ScreenHit::Session(row.key));
    draw_subs(app, buf, r, y + height, row, open, t);
    if indent > 0 {
        let guide = base.fg(t.faint());
        for dy in 0..height + subs_h(row, open) {
            let line_bg = buf[(r.x + NAME_X, y + dy)].bg;
            put(buf, r.x + NAME_X, y + dy, &[seg(GUIDE, guide.bg(line_bg))], r.x + NAME_X + 1);
        }
    }
}

/// The line under a session whose helpers are listed under it: a fold arrow and how many, then at the right the most
/// urgent state among them and, while any waits on you, how many do. A click folds them or brings them back.
fn draw_helper_line(app: &mut App, buf: &mut Buffer, r: Rect, y: u16, lead: &SideRow, t: &Theme) {
    let Some(line) = lead.helper_line else {
        return;
    };
    let base = Style::default().bg(t.bg);
    let end = r.right().saturating_sub(2);
    let caret = if line.folded { FOLDED } else { OPEN };
    put(
        buf,
        r.x + NAME_X,
        y,
        &[seg(format!("{caret} "), base.fg(t.accent)), seg(helpers_word(line.count), base.fg(t.muted))],
        end,
    );
    if !matches!(line.state, State::Idle | State::Unknown) {
        let mark = app.state_mark(line.state, t);
        let mut state = vec![seg(mark.glyph, base.fg(mark.color).add_modifier(Modifier::BOLD))];
        if line.needs > 0 {
            state.push(seg(format!(" {}", line.needs), base.fg(t.blocked).add_modifier(Modifier::BOLD)));
        }
        let w = segs_width(&state);
        put(buf, end.saturating_sub(w), y, &state, end);
    }
    hit(app, Rect { x: r.x + 1, y, width: r.width.saturating_sub(2), height: 1 }, ScreenHit::FoldHelpers(lead.key));
}

/// How far a row is set in: a helper sits one step in under the session that started it.
fn indent_of(row: &SideRow) -> u16 {
    if row.lead.is_some() { NEST } else { 0 }
}

/// `segs` from `x`, the last one cut with `…` where they would pass `end`.
pub(super) fn put_cut(buf: &mut Buffer, x: u16, y: u16, segs: Vec<Seg>, end: u16) {
    let room = end.saturating_sub(x) as usize;
    let mut used = 0;
    let mut out = Vec::new();
    for (text, style) in segs {
        let w = text.width();
        if used + w <= room {
            used += w;
            out.push((text, style));
        } else {
            let left = room.saturating_sub(used);
            if left > 1 {
                out.push(seg(truncate(&text, left), style));
            }
            break;
        }
    }
    put(buf, x, y, &out, end);
}

/// Under a session: `└` and a mark per subagent, or for the open session a row each with its
/// name, then an "N done" line for the finished ones folded away. A row opens the parent's pane:
/// the agent shows its subagents in its own terminal. The "N done" line lists or folds them.
fn draw_subs(app: &mut App, buf: &mut Buffer, r: Rect, y: u16, row: &SideRow, open: bool, t: &Theme) {
    if row.subs.is_empty() && !(open && row.subs_done > 0) {
        return;
    }
    let base = Style::default().bg(t.bg);
    let end = r.right().saturating_sub(2);
    let tree = base.fg(t.faint());
    if !open {
        let mut segs = vec![seg("└", tree)];
        for s in &row.subs {
            let m = app.state_mark(s.state, t);
            segs.push(seg(" ", base));
            segs.push(seg(m.glyph, base.fg(m.color)));
        }
        put(buf, r.x + TREE_X + indent_of(row), y, &segs, end);
        return;
    }
    let Some(term) = row.term else {
        return;
    };
    for (i, s) in row.subs.iter().enumerate() {
        let yy = y + i as u16;
        let ground = t.bg;
        let line = Rect {
            x: r.x + 1,
            y: yy,
            width: r.width.saturating_sub(2),
            height: 1,
        };
        fill(buf, line, ground);
        let st = Style::default().bg(ground);
        let m = app.state_mark(s.state, t);
        let last = i + 1 == row.subs.len() && row.subs_done == 0;
        let branch = if last { "└" } else { "├" };
        let segs = vec![
            seg(branch, st.fg(t.faint())),
            seg(" ", st),
            seg(m.glyph, st.fg(m.color)),
            seg(" ", st),
            seg(s.name.clone(), st.fg(t.text)),
        ];
        put_cut(buf, r.x + TREE_X + indent_of(row), yy, segs, end);
        app.screen.sub_rows.push(term);
        app.screen.sub_ids.push((s.id.clone(), s.name.clone()));
        hit(app, line, ScreenHit::Subagent(app.screen.sub_rows.len() - 1));
    }
    if row.subs_done > 0 {
        let yy = y + row.subs.len() as u16;
        let line = Rect {
            x: r.x + 1,
            y: yy,
            width: r.width.saturating_sub(2),
            height: 1,
        };
        fill(buf, line, t.bg);
        let word = if row.subs_open { "hide" } else { "show" };
        let segs = vec![
            seg("└", tree),
            seg(" ", base),
            seg(format!("{} done · {word}", row.subs_done), base.fg(t.muted)),
        ];
        put_cut(buf, r.x + TREE_X + indent_of(row), yy, segs, end);
        app.screen.done_rows.push(row.key);
        hit(app, line, ScreenHit::SubagentsDone(app.screen.done_rows.len() - 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::TurnEvent;

    fn row() -> SideRow {
        SideRow {
            key: ClientSession::local(SessionKey::Pane(1)),
            term: None,
            name: "Growth Tests".into(),
            project: "AeVoxGrowth".into(),
            branch: "agent/grow-025".into(),
            pr: None,
            state: State::Idle,
            age: None,
            agent_name: "Claude".into(),
            linked: false,
            limited_until: None,
            agent: true,
            process: "claude".into(),
            machine: "devbox".into(),
            place_machine: true,
            starter: None,
            starter_key: None,
            lead: None,
            helper_line: None,
            helpers: Helpers::default(),
            subs: Vec::new(),
            subs_done: 0,
            subs_open: false,
            hidden: false,
            order: (1, MachineId::LOCAL),
        }
    }

    #[test]
    fn the_filter_matches_name_project_process_machine_and_branch() {
        let row = row();
        for q in ["", "growth t", "AEVOX", "cla", "devbox", "  devbox ", "grow-025"] {
            assert!(row.matches(q), "{q:?}");
        }
        assert!(!row.matches("pacman"));
    }

    #[test]
    fn a_list_scrolls_to_keep_the_wanted_row_in_view_and_never_past_its_end() {
        let ones = [1u16; 10];
        assert_eq!(window(&ones, 0, None, 4), (0, 4));
        assert_eq!(window(&ones, 0, Some(6), 4), (3, 4), "the row lands at the bottom");
        assert_eq!(window(&ones, 8, None, 4), (6, 4), "no empty space under the end");
        let twos = [2u16; 5];
        assert_eq!(window(&twos, 0, Some(3), 5), (2, 2), "only whole rows are shown");
    }

    fn activity(id: &str, state: SubagentState, started: u64) -> SubagentActivity {
        SubagentActivity {
            id: id.into(),
            name: id.into(),
            parent: None,
            state,
            task: None,
            model: None,
            effort: None,
            started_at: Some(started),
            updated_at: started,
            latest_activity: None,
            result: None,
        }
    }

    #[test]
    fn running_subagents_stay_listed_and_finished_ones_fold_into_a_count() {
        let mut info: TermInfo = serde_json::from_value(serde_json::json!({
            "id": 3, "cols": 80, "rows": 24, "title": "", "process": "claude", "agent": "claude",
            "status": "Working", "cwd": "/code", "summary": "", "name": "", "model": "", "said": "",
            "branch": null, "linked": false, "subagents": [], "root": null, "top": null,
            "since": 100, "asleep": false, "win32_input": false,
        }))
        .unwrap();
        info.timeline = vec![
            TurnEvent { at: 10, kind: TurnKind::Working, detail: String::new(), files: None },
            TurnEvent { at: 20, kind: TurnKind::Done, detail: String::new(), files: None },
            TurnEvent { at: 50, kind: TurnKind::Working, detail: String::new(), files: None },
        ];
        info.subagent_activity = vec![
            activity("old", SubagentState::Completed, 12),
            activity("this turn", SubagentState::Completed, 60),
            activity("running", SubagentState::Working, 70),
        ];
        let names = |info: &TermInfo, now, show_done| {
            let (listed, done) = session_subagents(info, now, show_done);
            (listed.iter().map(|a| a.name.clone()).collect::<Vec<_>>(), done)
        };
        assert_eq!(names(&info, 60, false), (vec!["this turn".into(), "running".into()], 1));
        assert_eq!(
            names(&info, 60 + FINISHED_LINGER_SECS + 1, false),
            (vec!["running".into()], 2),
            "a finished one folds into the count after a while"
        );
        info.status = Status::Done;
        assert_eq!(
            names(&info, 60, false),
            (vec!["running".into()], 2),
            "one still running stays listed after the turn: a background helper"
        );
        assert_eq!(names(&info, 60, true).0, ["old", "this turn", "running"], "opened, the finished ones are listed too");
    }

    #[test]
    fn a_subagents_state_reads_as_a_status_mark() {
        assert_eq!(sub_state(SubagentState::Working), State::Working);
        assert_eq!(sub_state(SubagentState::AwaitingApproval), State::Needs);
        assert_eq!(sub_state(SubagentState::Completed), State::Done);
        assert_eq!(sub_state(SubagentState::Failed), State::Problem);
    }
}
