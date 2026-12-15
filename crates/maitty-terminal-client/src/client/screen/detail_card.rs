//! A session's detail card: what the desktop app shows on hovering a sidebar row (its name, state and what it is doing,
//! who started it, where it works, its branch, machine, agent and model, when it last changed, why its status says
//! what it does, its helpers, and how full its context is). The terminal has no hover, so `d` in the sidebar shows the
//! card beside the row the cursor is on, and it follows the cursor until `d` or Esc puts it away. It only tells; its one
//! key, `h`, opens the session's status log (every status change with what set it, and the reports ignored). Every
//! line is something the daemon reported; nothing here decides a status.

use super::side::{Helpers as HelperCounts, SideModel, capitalised, helpers_word};
use super::status_mark::State;
use super::*;
use crate::protocol::{PermissionAsk, Status, WorktreePort};

/// The card's width, frame included.
const CARD_W: u16 = 44;
/// The most lines the activity takes before it is cut with `…`.
const ACTIVITY_LINES: usize = 2;
/// From this share of its context on, the bar is drawn in the needs-you colour.
const CONTEXT_HOT_FROM: u8 = 80;
const PERCENT_MAX: f32 = 100.0;
/// The cells of the context bar.
const BAR_CELLS: usize = 16;
const SECS_PER_MINUTE: u64 = 60;
const SECS_PER_HOUR: u64 = 3600;
const SECS_PER_DAY: u64 = 86_400;
/// What a helper the daemon holds for a free slot is doing.
const WAITING_FOR_SLOT: &str = "Waiting for a free slot";

/// What a row of the card is about; a dim label says so where its text does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RowKind {
    Starter,
    Place,
    Branch,
    /// The ports its worktree was given.
    Ports,
    Machine,
    Agent,
    Active,
    Why,
    Helpers,
}

impl RowKind {
    /// The label before a row whose text does not say what it is.
    fn label(self) -> Option<&'static str> {
        match self {
            RowKind::Place => Some("folder"),
            RowKind::Branch => Some("branch"),
            RowKind::Ports => Some("ports"),
            RowKind::Machine => Some("machine"),
            RowKind::Agent => Some("agent"),
            _ => None,
        }
    }
}

/// How a row's text is coloured: plainly, as another machine that is up, or in the needs colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Plain,
    Remote,
    Needs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CardRow {
    pub kind: RowKind,
    pub text: String,
    /// Dim, after the text: how many helpers need you.
    pub detail: Option<String>,
    pub tone: Tone,
}

impl CardRow {
    fn new(kind: RowKind, text: impl Into<String>) -> CardRow {
        CardRow { kind, text: text.into(), detail: None, tone: Tone::Plain }
    }
}

/// How full the agent's context is: a whole percent within 0 to 100, and whether that is high enough to warn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Context {
    pub percent: u8,
    pub hot: bool,
}

/// What the card says, top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DetailCard {
    pub title: String,
    pub state: State,
    /// The state in a word: `Needs you`, `Working`.
    pub word: &'static str,
    /// What it asks, works on, or what happened to it; none when it said nothing.
    pub activity: Option<String>,
    /// A row the session has nothing to say for is not in the list.
    pub rows: Vec<CardRow>,
    pub context: Option<Context>,
}

/// The session's machine, when the window knows more than this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MachineFact {
    ThisComputer,
    /// Another machine: its name, and what is wrong while it is not reachable (`offline`, `needs update`).
    Other { label: String, down: Option<String> },
}

/// What the card is built from, besides the session's own report.
pub(super) struct CardFacts {
    pub title: String,
    pub state: State,
    /// The project it works in, as the sidebar names it.
    pub project: String,
    /// The name of the session whose agent started this one, while that session is listed.
    pub starter: Option<String>,
    /// The helpers its agent started, while any is listed.
    pub helpers: Option<HelperCounts>,
    /// Left out when this computer is the only machine.
    pub machine: Option<MachineFact>,
    /// This computer's home folder, so a shell's folder under it is written with `~`.
    pub home: Option<PathBuf>,
    pub now: u64,
}

/// The state in a word, as the card's second line writes it.
fn state_word(state: State) -> &'static str {
    match state {
        State::Needs => "Needs you",
        State::Working => "Working",
        State::Done => "Done",
        State::Problem => "Stopped",
        State::Idle => "Idle",
        State::Unknown => "Not answering",
    }
}

/// `3m`, `2h`, `1d`, `now` in the first minute.
fn ago(secs: u64) -> String {
    match secs {
        0..SECS_PER_MINUTE => "now".into(),
        SECS_PER_MINUTE..SECS_PER_HOUR => format!("{}m", secs / SECS_PER_MINUTE),
        SECS_PER_HOUR..SECS_PER_DAY => format!("{}h", secs / SECS_PER_HOUR),
        _ => format!("{}d", secs / SECS_PER_DAY),
    }
}

/// `Last active 3m ago`, or `Last active just now` in the first minute.
pub(super) fn last_active_words(secs: u64) -> String {
    match ago(secs).as_str() {
        "now" => "Last active just now".into(),
        when => format!("Last active {when} ago"),
    }
}

/// Why the status says what it does. The daemon's reason names its source first (`hook: Stop`, `screen: idle
/// prompt`): the agent's own report is the surer of the two, so the card says which.
pub(super) fn why_words(reason: &str, agent: &str) -> String {
    match reason.split_once(": ") {
        Some(("hook", detail)) if !detail.is_empty() => format!("Why: {agent} reported “{detail}”"),
        Some(("screen", detail)) if !detail.is_empty() => format!("Why: read from its screen, {detail}"),
        Some(("process", detail)) if !detail.is_empty() => format!("Why: {detail}"),
        _ => format!("Why: {reason}"),
    }
}

/// A permission ask in plain words: "Wants to run npm test". A tool with no plain verb is named as the agent names it,
/// so nothing is hidden.
pub(super) fn ask_words(ask: &PermissionAsk) -> String {
    let verb = match ask.tool.as_str() {
        "Bash" => Some("run"),
        "Edit" | "MultiEdit" | "NotebookEdit" => Some("edit"),
        "Write" => Some("write"),
        "Read" => Some("read"),
        "WebFetch" => Some("open"),
        _ => None,
    };
    let detail = ask.detail.trim();
    match (verb, detail.is_empty()) {
        (Some(verb), true) => format!("Wants to {verb} something"),
        (Some(verb), false) => format!("Wants to {verb} {detail}"),
        (None, true) => format!("Wants to use {}", ask.tool),
        (None, false) => format!("Wants to use {}: {detail}", ask.tool),
    }
}

/// `Limited until 16:30`, with the weekday when that is not today: a weekly limit resets days away.
fn limited_words(resume_at: u64, now: u64) -> String {
    use crate::clock::{local_day, local_hm, local_weekday};
    let time = local_hm(resume_at);
    if local_day(resume_at) == local_day(now) {
        format!("Limited until {time}")
    } else {
        format!("Limited until {} {time}", local_weekday(resume_at))
    }
}

/// What happened to a session its mark alone does not say: it is held by its plan limit, out of reach, or stopped.
fn happened(info: &TermInfo, state: State, now: u64) -> Option<String> {
    if let Some(at) = info.resume_at.filter(|at| *at > now) {
        return Some(limited_words(at, now));
    }
    match state {
        State::Unknown => Some("Not answering".into()),
        State::Problem if info.agent.is_none() => Some("Exited".into()),
        State::Problem => Some(match info.exit.and_then(|exit| exit.code) {
            Some(code) => format!("Stopped (exit code {code})"),
            None => "Stopped".into(),
        }),
        _ => None,
    }
}

/// The card's activity line, the first that applies: a helper the daemon holds for a free slot says so; what happened
/// to a session that stopped; a lead that works while its helpers do says it waits on them; else what it asks or was
/// told.
fn activity(info: &TermInfo, facts: &CardFacts) -> Option<String> {
    if info.waiting_for_slot {
        return Some(WAITING_FOR_SLOT.into());
    }
    if let Some(line) = happened(info, facts.state, facts.now) {
        return Some(line);
    }
    let working_helpers = facts.helpers.map_or(0, |h| h.working);
    if info.status == Status::Working && working_helpers > 0 {
        return Some(format!("Waiting on {}", helpers_word(working_helpers)));
    }
    // A shell says nothing of its own.
    info.agent.as_ref()?;
    let said = match info.status {
        Status::Blocked => info.ask.as_ref().map_or_else(|| info.asking.clone(), ask_words),
        Status::Working => info.summary.clone(),
        _ => String::new(),
    };
    let line = crate::hidden::sanitize(said.trim(), false);
    (!line.trim().is_empty()).then(|| line.trim().to_string())
}

/// The last part of a path.
fn last_part(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// A folder with `home` written as `~`.
fn short_path(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
    }
}

/// `web 41000 · api 41001`. A name is the daemon's, which may be another machine's: nothing in it can move the cursor.
fn ports_words(ports: &[WorktreePort]) -> String {
    ports
        .iter()
        .map(|p| format!("{} {}", p.name.chars().filter(|c| !c.is_control()).collect::<String>(), p.port))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn machine_row(machine: &MachineFact) -> CardRow {
    match machine {
        MachineFact::ThisComputer => CardRow::new(RowKind::Machine, "This computer"),
        MachineFact::Other { label, down: Some(why) } => {
            CardRow { tone: Tone::Needs, ..CardRow::new(RowKind::Machine, format!("{label} · {why}")) }
        }
        MachineFact::Other { label, down: None } => CardRow { tone: Tone::Remote, ..CardRow::new(RowKind::Machine, label.clone()) },
    }
}

fn helpers_row(helpers: HelperCounts) -> CardRow {
    let detail = (helpers.needs > 0).then(|| format!("{} {} you", helpers.needs, if helpers.needs == 1 { "needs" } else { "need" }));
    CardRow { detail, ..CardRow::new(RowKind::Helpers, helpers_word(helpers.total)) }
}

/// What the card says of the session `info`: the name, the state and the activity, then one row each for who started
/// it, where it works, its branch, its machine, its agent and model, when it last changed, why its status says what it
/// does and its helpers, and how full its context is.
pub(super) fn detail_card(info: &TermInfo, facts: &CardFacts) -> DetailCard {
    let shell = info.agent.is_none();
    let agent = info.agent.as_deref().map_or_else(|| "Terminal".to_string(), capitalised);
    let place = if shell {
        short_path(&info.cwd, facts.home.as_deref())
    } else {
        match info.top.as_deref().filter(|_| info.linked) {
            Some(checkout) => format!("{} / {}", facts.project, last_part(checkout)),
            None => facts.project.clone(),
        }
    };
    let model = info.model.trim();
    let rows: Vec<Option<CardRow>> = vec![
        facts.starter.as_ref().map(|name| CardRow::new(RowKind::Starter, format!("Started by “{name}”"))),
        Some(CardRow::new(RowKind::Place, place)),
        info.branch.as_ref().filter(|_| !shell).map(|branch| CardRow::new(RowKind::Branch, branch.clone())),
        (!info.ports.is_empty()).then(|| CardRow::new(RowKind::Ports, ports_words(&info.ports))),
        facts.machine.as_ref().map(machine_row),
        Some(CardRow::new(RowKind::Agent, if model.is_empty() { agent.clone() } else { format!("{agent} · {model}") })),
        (info.since > 0).then(|| CardRow::new(RowKind::Active, last_active_words(facts.now.saturating_sub(info.since)))),
        (!info.status_why.trim().is_empty()).then(|| CardRow::new(RowKind::Why, why_words(info.status_why.trim(), &agent))),
        facts.helpers.filter(|h| h.total > 0).map(helpers_row),
    ];
    let context = info.usage.context.map(|used| {
        let percent = used.round().clamp(0.0, PERCENT_MAX) as u8;
        Context { percent, hot: percent >= CONTEXT_HOT_FROM }
    });
    DetailCard {
        title: facts.title.clone(),
        state: facts.state,
        word: state_word(facts.state),
        activity: activity(info, facts),
        rows: rows.into_iter().flatten().collect(),
        context,
    }
}

impl App {
    /// `d` in the sidebar: show the detail card beside the row the cursor is on, or put it away.
    pub(in crate::client) fn toggle_detail_card(&mut self) {
        self.screen.detail_card = !self.screen.detail_card;
        self.dirty = true;
    }

    /// The card for the sidebar row of `key`, when it has a terminal the daemon reports on.
    fn card_for(&self, key: ClientSession) -> Option<DetailCard> {
        let model = self.screen_model();
        let sm = SideModel::build(self, &model);
        let row = sm.machines.iter().flat_map(|m| &m.rows).find(|r| r.key == key)?;
        let info = self.term_info(row.term?)?;
        let machine = (self.machines().len() > 1).then(|| {
            if key.machine == MachineId::LOCAL {
                return MachineFact::ThisComputer;
            }
            let down = self
                .machine_fix(key.machine)
                .map(|fix| format!("needs {}", fix.verb()))
                .or_else(|| self.machine_down(key.machine).then(|| "offline".to_string()));
            MachineFact::Other { label: self.machine_label_of(key.machine), down }
        });
        let facts = CardFacts {
            title: row.name.clone(),
            state: row.state,
            project: row.project.clone(),
            starter: row.starter.clone(),
            helpers: (row.helpers.total > 0).then_some(row.helpers),
            machine,
            home: directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf()),
            now: now_secs(),
        };
        Some(detail_card(info, &facts))
    }
}

/// The card beside the sidebar row the cursor is on, while the sidebar has the keys and the card was asked for. The
/// screen is not dimmed: the card only tells, and the list stays in reach.
pub(in crate::client) fn draw_detail_card(app: &mut App, buf: &mut Buffer, screen: Rect, side: Rect, t: &Theme) {
    if !app.screen.detail_card || app.mode != Mode::Side || side.width == 0 {
        return;
    }
    let Some(key) = app.screen.cursor else {
        return;
    };
    let Some(card) = app.card_for(key) else {
        return;
    };
    let Some(anchor) = app.hits.iter().find_map(|(r, hit)| match hit {
        crate::client::Hit::Screen(ScreenHit::Session(k)) if *k == key && r.right() <= side.right() => Some(*r),
        _ => None,
    }) else {
        return;
    };
    let x0 = (side.right() + 1).min(screen.right().saturating_sub(CARD_W + 1));
    let w = CARD_W.min(screen.right().saturating_sub(x0 + 1));
    let inner = w.saturating_sub(4) as usize;
    if inner < 16 {
        return;
    }
    let activity = card.activity.as_deref().map(|a| super::popover::wrap_capped(a, inner, ACTIVITY_LINES)).unwrap_or_default();
    // The last two lines say how to open the whole status history (`h`).
    let h = 2 + 2 + activity.len() as u16 + 1 + card.rows.len() as u16 + card.context.map_or(0, |_| 2) + 2;
    if h > screen.height {
        return;
    }
    let r = super::popover::frame_quiet_beside(app, buf, screen, anchor, (x0, w, h), t);
    let c = Style::default().bg(t.card);
    let x = r.x + 2;
    let end = r.right().saturating_sub(2);
    let mut y = r.y + 1;
    put(buf, x, y, &[seg(truncate(&card.title, inner), c.fg(t.strong).add_modifier(Modifier::BOLD))], end);
    y += 1;
    let mark = app.state_mark(card.state, t);
    put(
        buf,
        x,
        y,
        &[seg(mark.glyph, c.fg(mark.color).add_modifier(Modifier::BOLD)), seg(format!(" {}", card.word), c.fg(mark.color).add_modifier(Modifier::BOLD))],
        end,
    );
    for line in &activity {
        y += 1;
        put(buf, x, y, &[seg(line.clone(), c.fg(t.text))], end);
    }
    y += 1;
    for row in &card.rows {
        y += 1;
        let colour = match row.tone {
            Tone::Plain => t.text,
            Tone::Remote => t.sky(),
            Tone::Needs => t.blocked,
        };
        let mut segs = Vec::new();
        if let Some(label) = row.kind.label() {
            segs.push(seg(format!("{label:<8}"), c.fg(t.muted)));
        }
        segs.push(seg(row.text.clone(), c.fg(colour)));
        if let Some(detail) = &row.detail {
            segs.push(seg(format!("  {detail}"), c.fg(t.blocked)));
        }
        super::side::put_cut(buf, x, y, segs, end);
    }
    if let Some(context) = card.context {
        y += 2;
        let filled = usize::from(context.percent) * BAR_CELLS / 100;
        let bar_colour = if context.hot { t.blocked } else { t.accent };
        put(
            buf,
            x,
            y,
            &[
                seg("context ", c.fg(t.muted)),
                seg("█".repeat(filled), c.fg(bar_colour)),
                seg("░".repeat(BAR_CELLS - filled), c.fg(t.faint())),
                seg(format!(" {}%", context.percent), c.fg(t.text)),
            ],
            end,
        );
    }
    y += 2;
    put(buf, x, y, &[seg("h", c.fg(t.text)), seg(" status history", c.fg(t.muted))], end);
}

#[cfg(test)]
#[path = "detail_card_tests.rs"]
mod tests;
