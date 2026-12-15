//! While you were away (MAITTY-691): when you come back to the terminal app after `away_after_minutes`
//! (its window unfocused, or no key pressed), a list of what each agent did meanwhile, on every
//! machine: turns finished, files those turns changed (counted from their snapshots), what they cost,
//! and whether it needs you now and why. Those that need you come first; a number or Enter jumps to
//! one. Everything is read from what the daemons already send; nothing here decides a status.

use super::*;
use crate::protocol::{Status, TurnKind};
use std::collections::HashMap;

/// A cost change under this, in US dollars, is not worth a line.
const COST_SHOWN_FROM: f64 = 0.005;

/// What one agent did while you were away.
#[derive(Debug, Clone, PartialEq)]
pub struct AwayRow {
    pub term: ClientTerm,
    /// Turns it finished since you left.
    pub turns: u32,
    /// Files those turns changed, summed from each turn's count; None when no count is known.
    pub files: Option<u32>,
    /// What it cost since you left, in US dollars; None when that is not known or nothing.
    pub cost: Option<f64>,
    /// Why it needs you now, when it does; empty when it gave no reason.
    pub needs: Option<String>,
    /// Its latest event since you left (unix seconds), for the order.
    pub last: u64,
}

/// When you left, and what each agent had cost by then.
#[derive(Debug, Clone, Default)]
pub struct Left {
    /// Unix seconds.
    pub at: u64,
    pub costs: HashMap<ClientTerm, f64>,
}

/// Why `info` needs you, in the daemon's words: what it asks, else the reason its status was set.
fn needs_you(info: &TermInfo) -> Option<String> {
    if info.status != Status::Blocked {
        return None;
    }
    let said = if info.asking.trim().is_empty() { &info.status_why } else { &info.asking };
    Some(crate::hidden::sanitize(said.trim(), false))
}

/// The agents that did something since `left.at`, or need you now: those that need you first, then
/// the most recent. An agent with nothing since and nothing asked is left out.
pub fn summarize(left: &Left, terms: &[(ClientTerm, &TermInfo)]) -> Vec<AwayRow> {
    let mut rows: Vec<AwayRow> = terms
        .iter()
        .filter(|(_, info)| info.agent.is_some())
        .filter_map(|(term, info)| {
            let since: Vec<_> = info.timeline.iter().filter(|e| e.at >= left.at).collect();
            let turns = since.iter().filter(|e| e.kind == TurnKind::Done).count() as u32;
            let counted: Vec<u32> = since
                .iter()
                .filter(|e| matches!(e.kind, TurnKind::Done | TurnKind::Idle))
                .filter_map(|e| e.files)
                .collect();
            let files = (!counted.is_empty()).then(|| counted.iter().sum());
            let cost = match (info.usage.cost, left.costs.get(term)) {
                (Some(now), Some(then)) if now - then >= COST_SHOWN_FROM => Some(now - then),
                _ => None,
            };
            let needs = needs_you(info);
            let last = since.iter().map(|e| e.at).max().unwrap_or(0);
            (turns > 0 || needs.is_some() || !since.is_empty()).then_some(AwayRow { term: *term, turns, files, cost, needs, last })
        })
        .collect();
    rows.sort_by(|a, b| b.needs.is_some().cmp(&a.needs.is_some()).then(b.last.cmp(&a.last)));
    rows
}

/// What a row says it did: `2 turns · 5 files · $0.42`, or that it did nothing new.
pub fn did(row: &AwayRow) -> String {
    let mut parts = Vec::new();
    if row.turns > 0 {
        parts.push(format!("{} turn{} finished", row.turns, if row.turns == 1 { "" } else { "s" }));
    }
    if let Some(files) = row.files.filter(|n| *n > 0) {
        parts.push(format!("{files} file{} changed", if files == 1 { "" } else { "s" }));
    }
    if let Some(cost) = row.cost {
        parts.push(format!("${cost:.2}"));
    }
    if parts.is_empty() { "no turn finished".to_string() } else { parts.join(" · ") }
}

/// `42m`, `3h 5m`.
pub fn away_for(seconds: u64) -> String {
    let minutes = seconds / 60;
    if minutes < 60 { format!("{minutes}m") } else { format!("{}h {}m", minutes / 60, minutes % 60) }
}

impl App {
    /// Every agent's cost now, kept as you leave, so coming back can say what it cost since.
    fn costs_now(&self) -> HashMap<ClientTerm, f64> {
        self.all_terms().into_iter().filter_map(|(term, info)| Some((term, info.usage.cost?))).collect()
    }

    /// You left: the window lost focus. Kept for when you come back.
    pub(super) fn left(&mut self) {
        self.away = Some(Left { at: crate::clock::unix_now(), costs: self.costs_now() });
    }

    /// A key while the window has focus: what it had cost so far is kept, in case this is the last
    /// key before you walk away without leaving the window.
    pub(super) fn still_here(&mut self) {
        if self.away.is_none() {
            self.last_costs = self.costs_now();
        }
    }

    /// You came back: the window got focus again, or a key came after `idle` without one. When you were
    /// away long enough and something happened, the summary opens; returns whether it did.
    pub(super) fn came_back(&mut self, idle: Option<Duration>) -> bool {
        let now = crate::clock::unix_now();
        let left = match (self.away.take(), idle) {
            (Some(left), _) => left,
            (None, Some(idle)) => Left { at: now.saturating_sub(idle.as_secs()), costs: std::mem::take(&mut self.last_costs) },
            (None, None) => return false,
        };
        let after = u64::from(self.cfg.away_after_minutes) * 60;
        let calm = matches!(self.mode, Mode::Normal | Mode::Side);
        if after == 0 || now.saturating_sub(left.at) < after || !calm {
            return false;
        }
        let rows = summarize(&left, &self.all_terms());
        if rows.is_empty() {
            return false;
        }
        self.mode = Mode::Away { rows, gone: now.saturating_sub(left.at), sel: 0 };
        true
    }

    pub(super) fn on_away_key(&mut self, k: &KeyEvent) {
        let Mode::Away { rows, sel, .. } = &mut self.mode else { return };
        let jump = match k.code {
            KeyCode::Esc | KeyCode::Char('q') => None,
            KeyCode::Down | KeyCode::Char('j') => {
                *sel = (*sel + 1).min(rows.len().saturating_sub(1));
                return;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                *sel = sel.saturating_sub(1);
                return;
            }
            KeyCode::Enter => rows.get(*sel).map(|row| row.term),
            KeyCode::Char(c @ '1'..='9') => match rows.get(c as usize - '1' as usize) {
                Some(row) => Some(row.term),
                None => return,
            },
            _ => return,
        };
        self.mode = Mode::Normal;
        if let Some(term) = jump {
            self.screen_focus(term);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{TurnEvent, Usage};

    fn event(at: u64, kind: TurnKind, files: Option<u32>) -> TurnEvent {
        TurnEvent { at, kind, detail: String::new(), files }
    }

    fn agent(status: Status, timeline: Vec<TurnEvent>, cost: Option<f64>) -> TermInfo {
        let mut info = super::super::reference_fixture::term(1, "agent", "claude", status, std::path::Path::new("/w"), 0);
        (info.timeline, info.usage) = (timeline, Usage { cost, ..Usage::default() });
        info
    }

    const HERE: MachineId = MachineId::LOCAL;

    #[test]
    fn what_each_agent_did_since_you_left_with_those_that_need_you_first() {
        let left = Left { at: 1_000, costs: HashMap::from([(ClientTerm::on(HERE, 1), 1.0), (ClientTerm::on(HERE, 2), 2.0)]) };
        let busy = agent(
            Status::Done,
            vec![
                event(900, TurnKind::Done, Some(9)),
                event(1_100, TurnKind::Working, None),
                event(1_200, TurnKind::Done, Some(2)),
                event(1_300, TurnKind::Working, None),
                event(1_400, TurnKind::Done, Some(3)),
            ],
            Some(1.42),
        );
        let mut asking = agent(Status::Blocked, vec![event(1_050, TurnKind::NeedsYou, None)], Some(2.001));
        asking.asking = "Allow Bash: cargo test?".into();
        let quiet = agent(Status::Idle, vec![event(500, TurnKind::Done, Some(1))], Some(9.0));
        let mut shell = agent(Status::Idle, vec![event(1_500, TurnKind::CommandFinished, None)], None);
        shell.agent = None;
        let terms = [
            (ClientTerm::on(HERE, 1), &busy),
            (ClientTerm::on(HERE, 2), &asking),
            (ClientTerm::on(HERE, 3), &quiet),
            (ClientTerm::on(HERE, 4), &shell),
        ];
        let rows = summarize(&left, &terms);
        assert_eq!(rows.iter().map(|r| r.term.term).collect::<Vec<_>>(), [2, 1], "needs you first; nothing new and no agent are left out");
        assert_eq!(rows[0].needs.as_deref(), Some("Allow Bash: cargo test?"));
        assert_eq!(rows[0].cost, None, "a tenth of a cent is not worth a line");
        assert_eq!((rows[1].turns, rows[1].files), (2, Some(5)), "only the turns since you left");
        assert!((rows[1].cost.unwrap() - 0.42).abs() < 1e-9);
        assert_eq!(did(&rows[1]), "2 turns finished · 5 files changed · $0.42");
        assert_eq!(did(&rows[0]), "no turn finished");
    }

    #[test]
    fn a_count_or_cost_not_known_is_left_out_not_shown_as_nothing() {
        let left = Left { at: 0, costs: HashMap::new() };
        let unknown = agent(Status::Done, vec![event(10, TurnKind::Done, None)], Some(5.0));
        let rows = summarize(&left, &[(ClientTerm::on(HERE, 1), &unknown)]);
        assert_eq!((rows[0].files, rows[0].cost), (None, None));
        assert_eq!(did(&rows[0]), "1 turn finished");
    }

    #[test]
    fn how_long_you_were_away() {
        assert_eq!(away_for(42 * 60 + 5), "42m");
        assert_eq!(away_for(3 * 3_600 + 5 * 60), "3h 5m");
    }

    use crate::client::reference_fixture::{self, Stage};
    use crossterm::event::{Event, KeyModifiers};

    fn frame(app: &mut App) -> String {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 36)).expect("a test terminal");
        term.draw(|f| crate::client::render::draw(app, f)).expect("a frame");
        let buf = term.backend().buffer().clone();
        let text = (0..36).map(|y| (0..140).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_string()).collect::<Vec<_>>().join("\n");
        if maitty_shared::brand::env_var("SHOW").is_ok() {
            println!("---- while you were away\n{text}");
        }
        text
    }

    /// The reference world with one of its agents having finished a turn a minute ago.
    fn world_with_a_finished_turn() -> (App, ClientTerm) {
        let mut app = reference_fixture::world(Stage::None);
        let now = crate::clock::unix_now();
        let (&id, info) = app.snap.terms.iter_mut().find(|(_, info)| info.agent.is_some()).expect("an agent");
        info.status = Status::Done;
        info.timeline = vec![event(now - 120, TurnKind::Working, None), event(now - 60, TurnKind::Done, Some(4))];
        (app, ClientTerm::on(MachineId::LOCAL, id))
    }

    #[test]
    fn coming_back_to_the_window_after_a_while_shows_the_list_and_a_number_jumps_to_an_agent() {
        let (mut app, term) = world_with_a_finished_turn();
        frame(&mut app);
        app.away = Some(Left { at: crate::clock::unix_now() - 3_600, costs: HashMap::new() });
        app.on_event(Event::FocusGained);
        let Mode::Away { rows, .. } = &app.mode else { panic!("the summary opens: {:?}", app.mode) };
        let at = rows.iter().position(|row| row.term == term).expect("the agent that finished is listed");
        assert!(rows[..at].iter().all(|row| row.needs.is_some()), "only those that need you come before it");
        let shown = frame(&mut app);
        assert!(shown.contains("while you were away · 1h 0m") && shown.contains("1 turn finished · 4 files changed"), "{shown}");
        let key = char::from_digit(at as u32 + 1, 10).expect("a numbered row");
        app.on_key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Normal));
        assert_eq!(app.screen.show_own, Some(term), "it jumped to that agent");
    }

    #[test]
    fn a_key_after_a_long_while_without_one_shows_it_and_does_nothing_else() {
        let (mut app, _) = world_with_a_finished_turn();
        frame(&mut app);
        app.last_input = crate::clock::ago(Duration::from_secs(20 * 60));
        app.on_event(Event::Key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE)));
        assert!(matches!(app.mode, Mode::Away { .. }), "{:?}", app.mode);
        app.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Normal));
    }

    #[test]
    fn under_the_setting_or_with_it_off_nothing_shows() {
        let (mut app, _) = world_with_a_finished_turn();
        frame(&mut app);
        let before = app.mode.clone();
        app.away = Some(Left { at: crate::clock::unix_now() - 60, costs: HashMap::new() });
        app.on_event(Event::FocusGained);
        assert_eq!(app.mode, before, "a minute away is not away");
        app.cfg.away_after_minutes = 0;
        app.away = Some(Left { at: crate::clock::unix_now() - 3_600, costs: HashMap::new() });
        app.on_event(Event::FocusGained);
        assert_eq!(app.mode, before, "0 is never");
    }
}
