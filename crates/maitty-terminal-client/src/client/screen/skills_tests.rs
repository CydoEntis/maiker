//! The Skills view: what it asks this computer's daemon, how it groups and reads skills, and that
//! a removal asks first and Enter keeps the skill. `AGENT_SHOW=1 cargo test screen::skills_tests --
//! --nocapture` prints the frames.

use super::*;
use crate::client::Outgoing;
use crate::client::View;
use crate::client::reference_fixture::{Stage, world};
use crate::protocol::{ClientMsg, Query, Reply, ServerMsg};
use maitty_shared::extensions::{ExtAgent, ExtError, ExtItem, ExtKind, ExtReply, ExtRequest, ExtScope, ExtensionList};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tokio::sync::mpsc;

fn app() -> (App, mpsc::UnboundedReceiver<Outgoing>) {
    let mut app = world(Stage::None);
    let (tx, rx) = mpsc::unbounded_channel();
    app.out = tx;
    app.screen_fresh();
    (app, rx)
}

fn sent(rx: &mut mpsc::UnboundedReceiver<Outgoing>) -> Vec<Outgoing> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn frame(app: &mut App) -> String {
    let (w, h) = (140, 40);
    let mut term = Terminal::new(TestBackend::new(w, h)).expect("a test terminal");
    term.draw(|f| crate::client::render::draw(app, f)).expect("a frame");
    let buf = term.backend().buffer().clone();
    let rows: Vec<String> =
        (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_string()).collect();
    if maitty_shared::brand::env_var("SHOW").is_ok() {
        rows.iter().for_each(|r| println!("{r}"));
    }
    rows.join("\n")
}

fn skill(agent: ExtAgent, scope: ExtScope, name: &str, detail: &str) -> ExtItem {
    ExtItem { agent, kind: ExtKind::Skill, scope, id: name.into(), name: name.into(), detail: detail.into(), enabled: None }
}

/// The tag of the last `Query::Extensions` of this request kind sent to this computer.
fn extensions_tag(out: &[Outgoing], remove: bool) -> u64 {
    out.iter()
        .rev()
        .find_map(|o| match &o.msg {
            ClientMsg::Query(Query::Extensions { request: ExtRequest::Remove { .. }, tag }) if remove && o.machine == MachineId::LOCAL => Some(*tag),
            ClientMsg::Query(Query::Extensions { request: ExtRequest::List { project: Some(_) }, tag }) if !remove && o.machine == MachineId::LOCAL => Some(*tag),
            _ => None,
        })
        .expect("asked this computer's daemon")
}

fn listed(app: &mut App, tag: u64) {
    let list = ExtensionList {
        items: vec![
            skill(ExtAgent::Claude, ExtScope::User, "notes", "Keeps \u{1b}[31mnotes\u{1b}[0m"),
            skill(ExtAgent::Codex, ExtScope::Project, "release", "Cuts a release"),
            skill(ExtAgent::Claude, ExtScope::Project, "review", ""),
        ],
        problems: Vec::new(),
    };
    app.on_machine_server(MachineId::LOCAL, ServerMsg::Reply(Reply::Extensions { tag, answer: Ok(ExtReply::List(list)) }));
}

fn skills(app: &App) -> &SkillsSheet {
    match &app.view {
        Some(View::Skills(v)) => v,
        _ => panic!("the Skills view is open"),
    }
}

#[test]
fn skills_list_the_projects_first_and_one_reads_without_its_front_matter() {
    let (mut app, mut rx) = app();
    sent(&mut rx);
    app.on_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL));
    app.on_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    let tag = extensions_tag(&sent(&mut rx), false);
    assert!(frame(&mut app).contains("Reading the skills…"));
    listed(&mut app, tag);
    let shown = frame(&mut app);
    let (project, all) = (shown.find("IN ").expect("the project's group"), shown.find("ALL PROJECTS").expect("your own"));
    assert!(project < shown.find("release").expect("listed") && shown.find("release").expect("listed") < all, "{shown}");
    assert!(all < shown.find("notes").expect("listed") && shown.contains("No description"), "{shown}");
    assert!(shown.contains("Keeps [31mnotes[0m") && !shown.contains('\u{1b}'), "a description is drawn as plain text");

    press(&mut app, KeyCode::Enter);
    let (target, read) = sent(&mut rx)
        .into_iter()
        .find_map(|o| match o.msg {
            ClientMsg::Query(Query::SkillFile { target, tag }) => Some((target, tag)),
            _ => None,
        })
        .expect("its SKILL.md is asked for");
    assert_eq!((target.id.as_str(), target.scope, target.project.is_some()), ("release", ExtScope::Project, true));
    app.on_machine_server(MachineId::LOCAL, ServerMsg::Reply(Reply::SkillFile { tag: read, answer: Ok("---\nname: release\n---\n# Cutting a **release**".into()) }));
    let shown = frame(&mut app);
    assert!(shown.contains("Cutting a release") && !shown.contains("name: release"), "{shown}");
    press(&mut app, KeyCode::Esc);
    assert!(skills(&app).reader.is_none(), "Esc goes back to the list first");
    press(&mut app, KeyCode::Esc);
    assert!(app.view.is_none());
}

#[test]
fn removing_asks_first_enter_keeps_it_and_d_removes_then_lists_again() {
    let (mut app, mut rx) = app();
    app.act(Action::Skills);
    let tag = extensions_tag(&sent(&mut rx), false);
    listed(&mut app, tag);
    press(&mut app, KeyCode::Char('d'));
    assert!(matches!(app.mode, Mode::Confirm(_)), "removing asks first");
    assert!(frame(&mut app).contains("Remove skill"));
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Normal) && sent(&mut rx).is_empty(), "Enter keeps the skill");

    press(&mut app, KeyCode::Char('d'));
    press(&mut app, KeyCode::Char('d'));
    let out = sent(&mut rx);
    let remove = extensions_tag(&out, true);
    app.on_machine_server(MachineId::LOCAL, ServerMsg::Reply(Reply::Extensions { tag: remove, answer: Err(ExtError::NotFound) }));
    let out = sent(&mut rx);
    assert!(out.iter().any(|o| matches!(o.msg, ClientMsg::Query(Query::Extensions { request: ExtRequest::List { .. }, .. }))), "the list is read again: {out:?}");
    let (text, _, error) = app.notice.clone().expect("a toast says how it ended");
    assert!(error && text == "Could not remove release: That skill is not there any more.", "{text}");
}

