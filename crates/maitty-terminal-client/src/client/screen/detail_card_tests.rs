//! The detail card's words, ported from the desktop's hover card (`model/hoverCard.test.ts`), and the card drawn beside
//! a sidebar row. `AGENT_SHOW=1 cargo test detail_card -- --nocapture` prints the frames.

use super::*;
use crate::client::reference_fixture::{self, Stage, term};
use crate::protocol::{ExitInfo, PermissionAsk};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

const NOW: u64 = 1_800_000_000;

fn info(status: Status) -> TermInfo {
    let mut info = term(1, "", "claude", status, Path::new("/home/me/app"), NOW - 180);
    info.summary = "Upgrade React".into();
    info.branch = Some("feat/x".into());
    info
}

fn facts() -> CardFacts {
    CardFacts {
        title: "x".into(),
        state: State::Working,
        project: "app".into(),
        starter: None,
        helpers: None,
        machine: Some(MachineFact::ThisComputer),
        home: Some(PathBuf::from("/home/me")),
        now: NOW,
    }
}

fn kinds(card: &DetailCard) -> Vec<RowKind> {
    card.rows.iter().map(|r| r.kind).collect()
}

fn row(card: &DetailCard, kind: RowKind) -> CardRow {
    card.rows.iter().find(|r| r.kind == kind).cloned().unwrap_or_else(|| panic!("{kind:?} in {card:?}"))
}

#[test]
fn says_what_happened_to_an_agent_that_stopped() {
    let mut stopped = info(Status::Idle);
    stopped.exit = Some(ExitInfo { code: Some(1), at: 1 });
    let card = detail_card(&stopped, &CardFacts { state: State::Problem, ..facts() });
    assert_eq!(card.activity.as_deref(), Some("Stopped (exit code 1)"));
    assert_eq!(card.word, "Stopped");
}

#[test]
fn says_when_an_agent_held_by_its_plan_limit_carries_on() {
    let mut held = info(Status::Idle);
    held.resume_at = Some(NOW + 600);
    let card = detail_card(&held, &CardFacts { state: State::Idle, ..facts() });
    let activity = card.activity.expect("the limit");
    assert!(activity.starts_with("Limited until ") && activity.ends_with(&crate::clock::local_hm(NOW + 600)), "{activity}");
    assert_eq!(card.word, "Idle");
}

#[test]
fn names_the_session_its_state_and_what_it_works_on_and_nothing_when_it_said_nothing() {
    let card = detail_card(&info(Status::Working), &CardFacts { title: "Upgrade to React 19".into(), ..facts() });
    assert_eq!((card.title.as_str(), card.word, card.activity.as_deref()), ("Upgrade to React 19", "Working", Some("Upgrade React")));
    let mut quiet = info(Status::Working);
    quiet.summary.clear();
    assert_eq!(detail_card(&quiet, &facts()).activity, None);
}

#[test]
fn says_what_a_session_that_needs_you_asks_in_plain_words() {
    let mut asks = info(Status::Blocked);
    asks.ask = Some(PermissionAsk { tool: "Bash".into(), detail: "npm test".into(), answerable: false, choices: Vec::new(), questions: Vec::new(), form: Vec::new() });
    assert_eq!(detail_card(&asks, &CardFacts { state: State::Needs, ..facts() }).activity.as_deref(), Some("Wants to run npm test"));
    asks.ask = None;
    asks.asking = "use pnpm or npm?".into();
    assert_eq!(detail_card(&asks, &CardFacts { state: State::Needs, ..facts() }).activity.as_deref(), Some("use pnpm or npm?"));
}

#[test]
fn a_held_helper_waits_for_a_slot_and_a_working_lead_waits_on_its_working_helpers() {
    let mut held = info(Status::Working);
    held.waiting_for_slot = true;
    assert_eq!(detail_card(&held, &facts()).activity.as_deref(), Some(WAITING_FOR_SLOT));
    let helpers = HelperCounts { total: 3, needs: 0, working: 2 };
    assert_eq!(detail_card(&info(Status::Working), &CardFacts { helpers: Some(helpers), ..facts() }).activity.as_deref(), Some("Waiting on 2 helpers"));
    let resting = HelperCounts { working: 0, ..helpers };
    assert_eq!(detail_card(&info(Status::Working), &CardFacts { helpers: Some(resting), ..facts() }).activity.as_deref(), Some("Upgrade React"));
    let done = detail_card(&info(Status::Done), &CardFacts { state: State::Done, helpers: Some(helpers), ..facts() });
    assert_ne!(done.activity.as_deref(), Some("Waiting on 2 helpers"));
}

#[test]
fn lists_starter_place_branch_machine_agent_active_why_and_helpers_in_that_order() {
    let mut helper = info(Status::Working);
    helper.model = "Sonnet 5".into();
    helper.status_why = "hook: UserPromptSubmit".into();
    let card = detail_card(
        &helper,
        &CardFacts {
            starter: Some("Add a toggle".into()),
            helpers: Some(HelperCounts { total: 2, needs: 1, working: 0 }),
            machine: Some(MachineFact::Other { label: "devbox".into(), down: None }),
            ..facts()
        },
    );
    use RowKind::*;
    assert_eq!(kinds(&card), [Starter, Place, Branch, Machine, Agent, Active, Why, Helpers]);
    assert_eq!(row(&card, Starter).text, "Started by “Add a toggle”");
    assert_eq!(row(&card, Place).text, "app");
    assert_eq!(row(&card, Branch).text, "feat/x");
    assert_eq!((row(&card, Machine).text.as_str(), row(&card, Machine).tone), ("devbox", Tone::Remote));
    assert_eq!(row(&card, Agent).text, "Claude · Sonnet 5");
    assert_eq!(row(&card, Active).text, "Last active 3m ago");
    assert_eq!(row(&card, Why).text, "Why: Claude reported “UserPromptSubmit”");
    assert_eq!((row(&card, Helpers).text.as_str(), row(&card, Helpers).detail.as_deref()), ("2 helpers", Some("1 needs you")));
}

#[test]
fn leaves_out_every_row_the_session_has_nothing_to_say_for() {
    let mut bare = info(Status::Working);
    bare.branch = None;
    bare.since = 0;
    let card = detail_card(&bare, &CardFacts { machine: None, ..facts() });
    assert_eq!(kinds(&card), [RowKind::Place, RowKind::Agent]);
    assert_eq!(row(&card, RowKind::Agent).text, "Claude");
    assert_eq!(card.context, None);
}

#[test]
fn names_the_worktree_a_session_has_to_itself_after_its_project() {
    let mut own = info(Status::Working);
    own.linked = true;
    own.top = Some(PathBuf::from("/home/me/app-worktrees/swift-heron"));
    assert_eq!(row(&detail_card(&own, &facts()), RowKind::Place).text, "app / swift-heron");
}

#[test]
fn shows_the_ports_its_worktree_was_given_after_its_branch() {
    let mut own = info(Status::Working);
    own.ports = vec![crate::protocol::WorktreePort { name: "web".into(), port: 41_000 }, crate::protocol::WorktreePort { name: "api\x1b[2J".into(), port: 41_001 }];
    let card = detail_card(&own, &facts());
    assert_eq!(row(&card, RowKind::Ports).text, "web 41000 · api[2J 41001");
    assert_eq!(kinds(&card)[1..3], [RowKind::Branch, RowKind::Ports]);
}

#[test]
fn says_this_computer_and_that_another_machine_is_offline_or_needs_an_update() {
    assert_eq!(row(&detail_card(&info(Status::Working), &facts()), RowKind::Machine).text, "This computer");
    let away = MachineFact::Other { label: "devbox".into(), down: Some("offline".into()) };
    let card = detail_card(&info(Status::Working), &CardFacts { machine: Some(away), ..facts() });
    assert_eq!((row(&card, RowKind::Machine).text.as_str(), row(&card, RowKind::Machine).tone), ("devbox · offline", Tone::Needs));
}

#[test]
fn shows_a_shell_by_its_folder_with_no_branch_and_no_activity() {
    let mut shell = info(Status::Idle);
    shell.agent = None;
    shell.process = "zsh".into();
    let card = detail_card(&shell, &CardFacts { state: State::Idle, ..facts() });
    assert_eq!(row(&card, RowKind::Place).text, format!("~{}app", std::path::MAIN_SEPARATOR));
    assert!(!kinds(&card).contains(&RowKind::Branch));
    assert_eq!(row(&card, RowKind::Agent).text, "Terminal");
    assert_eq!(card.activity, None);
}

#[test]
fn gives_the_context_as_a_whole_percent_within_0_to_100_hot_from_80() {
    let at = |context: f32| {
        let mut used = info(Status::Working);
        used.usage.context = Some(context);
        detail_card(&used, &facts()).context
    };
    assert_eq!(at(29.6), Some(Context { percent: 30, hot: false }));
    assert_eq!(at(80.0), Some(Context { percent: 80, hot: true }));
    assert_eq!(at(140.0), Some(Context { percent: 100, hot: true }));
}

#[test]
fn writes_how_long_ago_the_session_last_changed() {
    assert_eq!(last_active_words(20), "Last active just now");
    assert_eq!(last_active_words(3 * 60), "Last active 3m ago");
    assert_eq!(last_active_words(2 * 86_400), "Last active 2d ago");
}

#[test]
fn says_whether_the_agent_reported_its_status_or_it_was_read_from_the_screen() {
    assert_eq!(why_words("hook: Stop", "Claude Code"), "Why: Claude Code reported “Stop”");
    assert_eq!(why_words("screen: idle prompt", "Codex"), "Why: read from its screen, idle prompt");
    assert_eq!(why_words("process: an agent started", "Codex"), "Why: an agent started");
    assert_eq!(why_words("you answered it", "Codex"), "Why: you answered it");
}

/// The reference world drawn at `w`×`h`, as rows of text.
fn frame(app: &mut App, w: u16, h: u16) -> Vec<String> {
    let mut term = Terminal::new(TestBackend::new(w, h)).expect("a test terminal");
    term.draw(|f| crate::client::render::draw(app, f)).expect("a frame");
    let buf = term.backend().buffer().clone();
    (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_string()).collect()
}

fn show(rows: &[String], title: &str) {
    if maitty_shared::brand::env_var("SHOW").is_ok() {
        println!("---- {title}");
        for row in rows {
            println!("{row}");
        }
    }
}

#[test]
fn d_in_the_sidebar_shows_the_card_beside_the_row_and_it_follows_the_cursor_until_esc() {
    let mut app = reference_fixture::world(Stage::None);
    frame(&mut app, 140, 36);
    let first = app.screen.side_items.first().cloned().expect("a row");
    app.screen_side_set(first);
    let press = |app: &mut App, code| app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    press(&mut app, KeyCode::Char('d'));
    let rows = frame(&mut app, 140, 36);
    show(&rows, "the detail card 140x36");
    let all = rows.join("\n");
    for want in ["folder", "agent", "Last active", "◂"] {
        assert!(all.contains(want), "{want}\n{all}");
    }
    let before = all.clone();
    press(&mut app, KeyCode::Down);
    let after = frame(&mut app, 140, 36).join("\n");
    assert_ne!(before, after, "the card follows the cursor");
    assert!(after.contains("Last active"), "{after}");
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Side), "the first Esc only puts the card away");
    assert!(!frame(&mut app, 140, 36).join("\n").contains("Last active"));
}

#[test]
fn h_on_the_card_opens_the_status_history_with_the_ignored_reports_in_it() {
    let mut app = reference_fixture::world(Stage::None);
    frame(&mut app, 140, 36);
    let first = app.screen.side_items.first().cloned().expect("a row");
    app.screen_side_set(first);
    let key = app.screen.cursor.expect("the cursor is on a row");
    let term = app.session_term(key).expect("the row has a terminal");
    let info = app.snap.terms.get_mut(&term.term).expect("its pane");
    info.status_why = "hook: Stop".into();
    info.timeline = vec![
        crate::protocol::TurnEvent { at: 1_000, kind: crate::protocol::TurnKind::Working, detail: "hook: UserPromptSubmit".into(), files: None },
        crate::protocol::TurnEvent { at: 1_200, kind: crate::protocol::TurnKind::Done, detail: "hook: Stop".into(), files: None },
    ];
    info.ignored_reports = vec![crate::protocol::IgnoredReport { at: 1_100, why: "hook: Stop from an agent this one started".into() }];
    let press = |app: &mut App, code| app.on_key(KeyEvent::new(code, KeyModifiers::NONE));

    press(&mut app, KeyCode::Char('d'));
    let card = frame(&mut app, 140, 36);
    show(&card, "the card with its history key");
    assert!(card.join("\n").contains("h status history"), "the card says how to open it: {:?}\n{}", app.screen.detail_card, card.join("\n"));
    press(&mut app, KeyCode::Char('h'));
    assert!(matches!(app.mode, Mode::StatusLog { .. }));
    let rows = frame(&mut app, 140, 36);
    show(&rows, "the status history from the card");
    let at = |s: &str| rows.iter().position(|r| r.contains(s)).unwrap_or_else(|| panic!("{s}\n{}", rows.join("\n")));
    assert!(rows[at("Ignored")].contains("from an agent this one started"), "a refused report is shown, and as ignored");
    assert!(at("Finished the turn") < at("Ignored") && at("Ignored") < at("Started working"), "in time order, newest first");
}
