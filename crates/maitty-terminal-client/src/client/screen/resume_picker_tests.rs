//! Resume sessions after a restart. `AGENT_SHOW=1 cargo test resume_picker -- --nocapture` prints the window.

use super::*;
use crate::client::ids::Outgoing;
use crate::client::reference_fixture::{Stage, world};
use crate::protocol::{ClientMsg, Interrupted};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tokio::sync::mpsc;

/// The reference world after a restart stopped fix-footer (1) and add-payments (2) mid-turn, with what it sends caught.
fn after_restart() -> (App, mpsc::UnboundedReceiver<Outgoing>) {
    let mut app = world(Stage::None);
    for (id, agent) in [(1, "codex"), (2, "claude")] {
        app.snap.terms.get_mut(&id).expect("a session").interrupted =
            Some(Interrupted { agent: agent.into(), resume: format!("{agent} resume {id}") });
    }
    let (tx, rx) = mpsc::unbounded_channel();
    app.out = tx;
    (app, rx)
}

fn sent(rx: &mut mpsc::UnboundedReceiver<Outgoing>) -> Vec<ClientMsg> {
    std::iter::from_fn(|| rx.try_recv().ok()).map(|o| o.msg).collect()
}

fn typed(sent: &[ClientMsg], id: u32) -> Option<String> {
    sent.iter().find_map(|m| match m {
        ClientMsg::Input { term, data } if *term == id => Some(String::from_utf8_lossy(data).into_owned()),
        _ => None,
    })
}

fn closed(sent: &[ClientMsg]) -> Vec<u32> {
    sent.iter()
        .filter_map(|m| match m {
            ClientMsg::Command(Command::CloseSession { term }) => Some(*term),
            _ => None,
        })
        .collect()
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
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
fn the_note_says_what_came_back_what_closed_and_where_it_reopens() {
    assert_eq!(resumed_line(2, 0), "2 sessions resumed");
    assert_eq!(resumed_line(1, 2), "1 resumed, 2 sessions closed, reopen from Recent sessions");
    assert_eq!(resumed_line(0, 1), "1 session closed, reopen from Recent sessions");
    assert_eq!(selected_line(2, 2), "2 of 2 selected");
    assert_eq!(selected_line(1, 3), "1 of 3 selected, 2 will close");
}

#[test]
fn a_restart_that_stopped_agents_opens_one_window_with_every_one_picked_by_project() {
    let (mut app, _rx) = after_restart();
    app.offer_resume();
    let Mode::Resume(v) = &app.mode else { panic!("the window: {:?}", app.mode) };
    assert_eq!(v.picker.picked().len(), 2);
    assert_eq!(v.picker.parts[0].groups.len(), 1, "both work in affiliate-site");
    let shown = frame(&mut app, 120, 34);
    for want in ["Resume sessions", "2 of 2 selected", "affiliate-site", "Codex", "Claude", "Always resume after a restart", "Start fresh", "Resume 2"] {
        assert!(shown.contains(want), "{want}\n{shown}");
    }
}

#[test]
fn enter_resumes_the_picked_ones_and_closes_the_rest_into_recent_sessions() {
    let (mut app, mut rx) = after_restart();
    app.offer_resume();
    // The cursor starts on the project; down to fix-footer, and untick it.
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char(' '));
    assert!(frame(&mut app, 120, 34).contains("1 of 2 selected, 1 will close"));
    press(&mut app, KeyCode::Enter);
    let sent = sent(&mut rx);
    assert_eq!(typed(&sent, 2).as_deref(), Some("claude resume 2\r"));
    assert_eq!(typed(&sent, 1), None);
    assert_eq!(closed(&sent), [1]);
    assert!(app.mode == Mode::Normal);
    assert_eq!(app.notice.as_ref().map(|n| n.0.as_str()), Some("1 resumed, 1 session closed, reopen from Recent sessions"));
    app.offer_resume();
    assert!(app.mode == Mode::Normal, "answered once, not asked again while they are still stopped");
}

#[test]
fn esc_is_start_fresh_and_closes_every_one_and_enter_with_none_picked_does_nothing() {
    let (mut app, mut rx) = after_restart();
    app.offer_resume();
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Resume(_)), "nothing picked: Enter neither resumes nor closes");
    assert!(sent(&mut rx).is_empty());
    press(&mut app, KeyCode::Esc);
    let sent = sent(&mut rx);
    assert_eq!(closed(&sent), [1, 2]);
    assert!(typed(&sent, 1).is_none() && typed(&sent, 2).is_none());
}

#[test]
fn a_click_outside_does_nothing_since_the_window_has_no_way_to_put_it_off() {
    let (mut app, _rx) = after_restart();
    app.offer_resume();
    app.on_hy_hit(ScreenHit::Close, false);
    assert!(matches!(app.mode, Mode::Resume(_)));
}

#[test]
fn it_waits_while_something_else_holds_the_keys() {
    let (mut app, _rx) = after_restart();
    app.mode = Mode::Usage;
    app.offer_resume();
    assert!(app.mode == Mode::Usage);
    app.mode = Mode::Normal;
    app.offer_resume();
    assert!(matches!(app.mode, Mode::Resume(_)));
}

#[test]
fn a_session_that_joins_while_the_window_is_up_joins_picked_and_the_left_out_stay_left_out() {
    let (mut app, _rx) = after_restart();
    app.snap.terms.get_mut(&2).expect("a session").interrupted = None;
    app.offer_resume();
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char(' '));
    app.snap.terms.get_mut(&2).expect("a session").interrupted =
        Some(Interrupted { agent: "claude".into(), resume: "claude resume 2".into() });
    app.offer_resume();
    let Mode::Resume(v) = &app.mode else { panic!("the window") };
    let picked: Vec<ClientTerm> = v.picker.picked().into_iter().map(|i| v.terms[i]).collect();
    assert_eq!(picked, [ClientTerm::local(2)]);
    assert_eq!(v.terms.len(), 2);
}

#[test]
fn with_resume_without_asking_every_one_resumes_at_once_with_no_window() {
    let (mut app, mut rx) = after_restart();
    app.cfg.restore.resume_without_asking = true;
    app.offer_resume();
    assert!(app.mode == Mode::Normal);
    let sent = sent(&mut rx);
    assert_eq!(typed(&sent, 1).as_deref(), Some("codex resume 1\r"));
    assert_eq!(typed(&sent, 2).as_deref(), Some("claude resume 2\r"));
    assert!(closed(&sent).is_empty());
}

#[test]
fn a_session_stopped_again_by_a_later_restart_is_asked_about_again() {
    let (mut app, _rx) = after_restart();
    app.offer_resume();
    press(&mut app, KeyCode::Enter);
    // Its agent ran again, so the daemon cleared the mark; a later restart sets it again.
    for id in [1, 2] {
        app.snap.terms.get_mut(&id).expect("a session").interrupted = None;
    }
    app.offer_resume();
    app.snap.terms.get_mut(&1).expect("a session").interrupted =
        Some(Interrupted { agent: "codex".into(), resume: "codex resume 1".into() });
    app.offer_resume();
    assert!(matches!(&app.mode, Mode::Resume(v) if v.terms == [ClientTerm::local(1)]));
}

#[test]
fn w_turns_on_always_resume_and_the_switch_says_so() {
    let (mut app, _rx) = after_restart();
    app.offer_resume();
    press(&mut app, KeyCode::Char('w'));
    assert!(matches!(&app.mode, Mode::Resume(v) if v.always));
    assert!(frame(&mut app, 120, 34).contains("[x] Always resume after a restart"));
}
