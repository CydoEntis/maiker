//! Bring in sessions. `AGENT_SHOW=1 cargo test import_sessions -- --nocapture` prints the window.

use super::*;
use crate::client::ids::Outgoing;
use crate::client::reference_fixture::{Stage, now, world};
use crate::protocol::{Reply, SavedConversation, ServerMsg};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use std::path::PathBuf;
use tokio::sync::mpsc;

fn chat(agent: &str, id: &str, folder: &str, ago: u64) -> ImportableChat {
    ImportableChat {
        agent: agent.into(),
        folder: PathBuf::from(folder),
        saved: SavedConversation { id: id.into(), first_message: format!("first in {id}"), title: None, last_active: now() - ago },
        running: None,
        project: None,
    }
}

fn running(mut chat: ImportableChat, host: Option<&str>) -> ImportableChat {
    chat.running = Some(RunningElsewhere { pid: 4242, started: 7, host: host.map(Into::into) });
    chat
}

/// One running in herdr, one from an hour ago in a worktree, one from last week, and one of an agent this app cannot
/// resume.
fn listing() -> Vec<ImportableChat> {
    let mut worktree = chat("codex", "codex-1", "/home/dev/shop-worktrees/fix-cart", 3600);
    worktree.project = Some(PathBuf::from("/home/dev/shop"));
    worktree.saved.title = Some("Fix the cart".into());
    vec![
        running(chat("claude", "claude-1", "/home/dev/shop", 30), Some("herdr")),
        worktree,
        chat("claude", "claude-2", "/home/dev/blog", 8 * 86_400),
        chat("gemini", "gemini-1", "/home/dev/blog", 60),
    ]
}

fn opened() -> (App, mpsc::UnboundedReceiver<Outgoing>, u64) {
    let mut app = world(Stage::None);
    let (tx, mut rx) = mpsc::unbounded_channel();
    app.out = tx;
    app.act(Action::BringInSessions);
    let tag = std::iter::from_fn(|| rx.try_recv().ok())
        .find_map(|o| match o.msg {
            ClientMsg::Query(Query::ImportableChats { tag }) => Some(tag),
            _ => None,
        })
        .expect("the list is asked for");
    (app, rx, tag)
}

fn answer(app: &mut App, tag: u64, chats: Vec<ImportableChat>) {
    app.on_server(ServerMsg::Reply(Reply::ImportableChats { tag, chats }));
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// The (folder, command) of each session started.
fn started(rx: &mut mpsc::UnboundedReceiver<Outgoing>) -> Vec<(Option<PathBuf>, Option<String>)> {
    std::iter::from_fn(|| rx.try_recv().ok())
        .filter_map(|o| match o.msg {
            ClientMsg::Command(Command::NewWorkspace { cwd, cmd, .. }) => Some((cwd, cmd)),
            _ => None,
        })
        .collect()
}

fn view(app: &App) -> &ImportView {
    match &app.mode {
        Mode::Import(v) => v,
        other => panic!("the window: {other:?}"),
    }
}

fn frame(app: &mut App, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).expect("a test terminal");
    term.draw(|f| crate::client::render::draw(app, f)).expect("a frame");
    let buf = term.backend().buffer().clone();
    let rows: Vec<String> = (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_string()).collect();
    if maitty_shared::brand::env_var("SHOW").is_ok() {
        println!("{}", rows.join("\n"));
    }
    rows.join("\n")
}

#[test]
fn the_parts_are_running_now_the_last_day_and_older() {
    let list = listing();
    assert_eq!(by_when(&list, now()), [vec![0], vec![1, 3], vec![2]]);
    assert_eq!(note_of(&list[0], now()).as_deref(), Some("Running in herdr: it stops there and continues here"));
    assert_eq!(note_of(&list[3], now()).as_deref(), Some("May be open elsewhere: close it there first"));
    assert_eq!(note_of(&list[1], now()), None);
    assert_eq!(host_of(&RunningElsewhere { pid: 1, started: 1, host: None }), "another terminal");
    assert_eq!(saved_name(&list[1]), "Fix the cart");
    assert_eq!(saved_name(&list[0]), "first in claude-1");
}

#[test]
fn the_question_names_every_session_and_where_it_runs() {
    let one = moving_question(&["fix it".into()], &["herdr".into()]);
    assert_eq!(one, ("Move “fix it” here?".into(), "“fix it” stops in herdr and continues in Maiker.".into()));
    let (title, body) = moving_question(&["a".into(), "b".into(), "c".into()], &["herdr".into(), "tmux".into()]);
    assert_eq!(title, "Move 3 sessions here?");
    assert_eq!(body, "“a”, “b” and “c” stop where they run and continue in Maiker.");
}

#[test]
fn the_note_after_counts_what_came_in() {
    assert_eq!(brought_line(1, 0), ("Brought in 1 session".into(), false));
    assert_eq!(brought_line(3, 0), ("Brought in 3 sessions".into(), false));
    assert_eq!(brought_line(2, 1), ("Brought in 2, but 1 could not start".into(), true));
    assert_eq!(brought_line(0, 2), ("Could not bring in the sessions".into(), true));
}

#[test]
fn the_list_comes_in_parts_with_what_runs_elsewhere_picked_and_the_rest_behind_show_older() {
    let (mut app, _rx, tag) = opened();
    assert!(frame(&mut app, 120, 34).contains("Looking for sessions on this computer…"));
    answer(&mut app, tag, listing());
    let v = view(&app);
    assert_eq!(v.chats.len(), 3, "an agent this app cannot resume is left out");
    assert_eq!(v.picker.picked(), [0], "only the running one is picked");
    let shown = frame(&mut app, 120, 34);
    for want in [
        "Bring in sessions",
        "1 of 3 selected",
        "Running now",
        "Running in herdr: it stops there and continues here",
        "Last 24 hours",
        "Fix the cart",
        "⎇ fix-cart",
        "Show older (1)",
        "Bring in 1 session",
        "Not now",
    ] {
        assert!(shown.contains(want), "{want}\n{shown}");
    }
    assert!(!shown.contains("blog"), "the older one waits behind Show older\n{shown}");
    // A small screen still holds the window.
    assert!(frame(&mut app, 50, 14).contains("Bring in"));
}

#[test]
fn an_answer_to_an_earlier_ask_is_not_this_windows() {
    let (mut app, _rx, tag) = opened();
    answer(&mut app, tag + 1, listing());
    assert_eq!(view(&app).read, ImportRead::Loading);
}

#[test]
fn a_refused_ask_and_an_empty_list_say_so_and_esc_closes() {
    let (mut app, _rx, _) = opened();
    app.on_server(ServerMsg::Error("no".into()));
    assert!(frame(&mut app, 120, 34).contains("Could not read the sessions on this computer."));
    let (mut app, _rx, tag) = opened();
    answer(&mut app, tag, Vec::new());
    let shown = frame(&mut app, 120, 34);
    assert!(shown.contains("Every one is already here.") && shown.contains("Close"), "{shown}");
    press(&mut app, KeyCode::Esc);
    assert!(app.mode == Mode::Normal);
}

#[test]
fn an_older_service_is_not_asked() {
    let mut app = world(Stage::None);
    app.local_protocol = 1;
    app.act(Action::BringInSessions);
    assert_eq!(view(&app).read, ImportRead::Older);
    assert!(frame(&mut app, 120, 34).contains("needs a restart to look for sessions"));
}

#[test]
fn enter_starts_each_pick_resumed_in_its_folder() {
    let (mut app, mut rx, tag) = opened();
    answer(&mut app, tag, listing().into_iter().skip(1).collect());
    // Nothing runs elsewhere, so nothing is picked: Enter does nothing until something is.
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Import(_)));
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Enter);
    assert!(app.mode == Mode::Normal);
    let mut got = started(&mut rx);
    got.sort();
    assert_eq!(
        got,
        [
            (Some(PathBuf::from("/home/dev/blog")), Some("claude --resume claude-2".to_string())),
            (Some(PathBuf::from("/home/dev/shop-worktrees/fix-cart")), Some("codex resume codex-1".to_string())),
        ]
    );
    assert_eq!(app.notice.as_ref().map(|n| n.0.as_str()), Some("Brought in 2 sessions"));
}

#[test]
fn one_running_elsewhere_is_asked_about_once_and_not_started_when_it_could_not_be_stopped() {
    let (mut app, mut rx, tag) = opened();
    answer(&mut app, tag, listing());
    press(&mut app, KeyCode::Enter);
    assert!(view(&app).asking);
    let shown = frame(&mut app, 120, 34);
    for want in ["Move “first in claude-1” here?", "stops in herdr and continues in Maiker", "Stop there and bring in", "Back"] {
        assert!(shown.contains(want), "{want}\n{shown}");
    }
    press(&mut app, KeyCode::Esc);
    assert!(!view(&app).asking, "Esc goes back to the list");
    press(&mut app, KeyCode::Enter);
    let (bg_tx, mut bg_rx) = mpsc::unbounded_channel();
    app.bg = bg_tx;
    app.run_background_jobs_inline = true;
    press(&mut app, KeyCode::Enter);
    assert!(app.mode == Mode::Normal);
    let done = bg_rx.try_recv().expect("the stop's result");
    app.on_bg(done);
    assert!(started(&mut rx).is_empty(), "a session still running elsewhere is never started a second time here");
    let (said, _, error) = app.notice.clone().expect("a toast");
    assert!(error && said.starts_with("Could not bring in the sessions"), "{said}");
}

#[test]
fn a_session_whose_stop_held_starts_here() {
    let mut app = world(Stage::None);
    let (tx, mut rx) = mpsc::unbounded_channel();
    app.out = tx;
    let list = listing();
    app.start_brought(vec![(list[0].clone(), Ok(())), (list[1].clone(), Err("it is still running".into()))]);
    assert_eq!(started(&mut rx), [(Some(PathBuf::from("/home/dev/shop")), Some("claude --resume claude-1".to_string()))]);
    let (said, _, error) = app.notice.clone().expect("a toast");
    assert!(error && said == "Brought in 1, but 1 could not start: it is still running", "{said}");
}
